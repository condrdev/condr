use super::*;

/// Queues a direct response. `Err(Lagged)` means the response was dropped in favour of the
/// lag notice: the client will re-Bootstrap, so callers must not commit state that only this
/// response would have told the client about.
pub(super) fn queue_response(
    outbound: &ClientWriter,
    message: ServerMessage,
) -> Result<(), ReliableSendError> {
    let data = frame_message(&message).map_err(|_| ReliableSendError::Disconnected)?;
    outbound.send_reliable(data)
}

/// Queues a direct response and reports whether the connection must close. A lagged writer
/// keeps its connection: the queued lag notice drives recovery.
pub(super) fn queue_message(outbound: &ClientWriter, message: ServerMessage) -> bool {
    queue_response(outbound, message) == Err(ReliableSendError::Disconnected)
}

/// Work a request does off the Client's loop. A panic in it answers the request with an
/// error, never with silence the Client would wait on forever (ADR 0053).
pub(super) fn answer_or_fail<T>(work: impl FnOnce() -> T, failed: impl FnOnce(String) -> T) -> T {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).unwrap_or_else(|_| {
        tracing::error!("a request panicked; answering it with an error");
        failed("the Server hit an internal error; its log has the details".to_owned())
    })
}

pub(super) fn frame_overview_messages(mut overview: SessionOverview) -> io::Result<Vec<Vec<u8>>> {
    // A near-limit structural snapshot and 1024 titles need separate frames. Neither
    // frame contains VT cells, and the writer keeps the pair contiguous.
    let terminals = ServerMessage::OverviewTerminals {
        server_id: overview.server_id,
        session_id: overview.session_id,
        terminals: std::mem::take(&mut overview.terminals),
    };
    Ok(vec![
        frame_message(&ServerMessage::Overview(overview))?,
        frame_message(&terminals)?,
    ])
}

pub(super) fn queue_runtime_bootstrap(
    state: &Arc<Mutex<RuntimeState>>,
    client_id: u64,
    session_id: SessionId,
    outbound: &ClientWriter,
) -> bool {
    // Fence order for a lagged writer: the lag notice already sits in the reliable queue and
    // the writer refuses everything else. Only reopen it (`resume_after_lag`) once this client
    // is fenced by `begin_bootstrap`, so background events land in `deferred_reliable` instead
    // of slipping between the notice and the Bootstrap. Rejections reopen it just before they
    // are queued, which still keeps them behind the notice.
    let reject = |message: ServerMessage| {
        outbound.resume_after_lag();
        queue_message(outbound, message)
    };
    let probes = {
        let state = state.lock().or_abort();
        if session_id != state.session_id {
            return reject(ServerMessage::SnapshotRejected {
                server_id: state.server_id,
                session_id: state.session_id,
                reason: "unknown Session".into(),
            });
        }
        state.terminal_cwd_probes()
    };
    let observations = observe_terminal_cwds(probes);
    let (capture, fenced) = {
        let mut state = state.lock().or_abort();
        if session_id != state.session_id {
            return reject(ServerMessage::SnapshotRejected {
                server_id: state.server_id,
                session_id: state.session_id,
                reason: "unknown Session".into(),
            });
        }
        state.record_terminal_cwd_observations(observations);
        let capture = state.capture_bootstrap(
            state.watched_terminals.get(&client_id),
            state.task_clients.contains(&client_id),
        );
        let fenced = state.subscribers.contains_key(&client_id);
        if fenced {
            state.begin_bootstrap(client_id);
        }
        (capture, fenced)
    };

    let bootstrap_server_id = capture.server_id;
    let bootstrap_session_id = capture.session_id;
    let framed = match frame_bootstrap_messages(capture.materialize()) {
        Ok(framed) => framed,
        Err(error) => {
            if fenced {
                state.lock().or_abort().abort_bootstrap(client_id);
            }
            let _ = reject(ServerMessage::SnapshotRejected {
                server_id: bootstrap_server_id,
                session_id: bootstrap_session_id,
                reason: format!("cannot encode Session Bootstrap: {error}"),
            });
            return true;
        }
    };

    let result = if fenced {
        let mut state = state.lock().or_abort();
        // Fenced and encoded: reopening now puts the Bootstrap right behind the lag notice.
        outbound.resume_after_lag();
        let result = state.finish_bootstrap(client_id, framed);
        if result.is_err() {
            state.subscribers.remove(&client_id);
        }
        result
    } else {
        outbound.resume_after_lag();
        outbound.send_reliable_batch(framed.frames)
    };
    if result.is_ok() && fenced {
        flush_terminal_render(state, client_id);
    }
    result == Err(ReliableSendError::Disconnected)
}

/// The Server's one answer to a handshake; with a `refusal` the caller closes the stream.
pub(super) fn send_welcome(
    stream: &mut EndpointStream,
    state: &Arc<Mutex<RuntimeState>>,
    refusal: Option<Refusal>,
) -> io::Result<()> {
    let (server_id, session_id, keeps_tasks, keeps_teams) = {
        let state = state.lock().or_abort();
        (
            state.server_id,
            state.session_id,
            state.tasks.is_some(),
            state.teams.is_some(),
        )
    };
    let mut welcome = Welcome::new(server_id, session_id, refusal, condr_host::device_name());
    // A build without the store serves no Tasks (ADR 0068), no Teams (ADR 0082) and no group
    // chats (ADR 0120).
    welcome.methods.retain(|method| {
        (keeps_tasks || !method.starts_with("/condr.v1.TaskService/"))
            && (keeps_teams
                || !method.starts_with("/condr.v1.TeamService/")
                    && !method.starts_with("/condr.v1.GroupService/"))
    });
    condr_core::protocol::write_message(stream, &welcome)
        .map_err(|error| io::Error::other(error.to_string()))
}

pub(super) fn frame_message(message: &ServerMessage) -> io::Result<Vec<u8>> {
    condr_core::protocol::encode_frame(message, MAX_FRAME_SIZE)
        .map_err(|error| io::Error::other(error.to_string()))
}

pub(super) fn validate_persistable_snapshot(
    snapshot: &condr_core::SessionSnapshot,
) -> Result<(), String> {
    let bytes = snapshot
        .to_bytes()
        .map_err(|error| format!("Session Snapshot cannot be encoded: {error}"))?;
    if bytes.len() > MAX_PERSISTED_SNAPSHOT_BYTES {
        return Err(format!(
            "Session Snapshot is {} bytes; Server limit is {MAX_PERSISTED_SNAPSHOT_BYTES} bytes",
            bytes.len()
        ));
    }
    Ok(())
}

pub(super) fn validate_snapshot_root_paths(
    snapshot: &condr_core::SessionSnapshot,
) -> Result<(), String> {
    if let Some(root) = snapshot.root_paths().find(|root| !root.is_absolute()) {
        return Err(format!(
            "Workspace root is not absolute on this Server: {}",
            root.display()
        ));
    }
    Ok(())
}

pub(super) struct FramedBootstrap {
    pub(super) frames: Vec<Vec<u8>>,
    pub(super) baselines: TerminalBaselines,
}

pub(super) fn frame_bootstrap_messages(bootstrap: SessionBootstrap) -> io::Result<FramedBootstrap> {
    let SessionBootstrap {
        server_id,
        runtime_epoch,
        session_id,
        sequence,
        snapshot,
        settings,
        terminals,
        agents,
        workspace_git,
        zoomed_panes,
        tasks,
    } = bootstrap;
    let mut records = Vec::with_capacity(
        terminals.len() + agents.len() + workspace_git.len() + zoomed_panes.len(),
    );
    records.extend(terminals.into_iter().map(BootstrapRecord::Terminal));
    records.extend(agents.into_iter().map(BootstrapRecord::Agent));
    records.extend(workspace_git.into_iter().map(BootstrapRecord::WorkspaceGit));
    records.extend(zoomed_panes.into_iter().map(BootstrapRecord::ZoomedPane));
    records.extend(tasks.map(BootstrapRecord::Tasks));
    let (batches, baselines) = split_bootstrap_records(server_id, session_id, records)?;
    let batch_count =
        u32::try_from(batches.len()).map_err(|_| io::Error::other("too many Bootstrap batches"))?;
    let header = BootstrapHeader {
        server_id,
        runtime_epoch,
        session_id,
        sequence,
        snapshot,
        settings,
        batch_count,
    };

    let mut frames = Vec::with_capacity(batches.len() + 1);
    frames.push(frame_message(&ServerMessage::Bootstrap(header))?);
    for batch in batches {
        frames.push(frame_message(&ServerMessage::BootstrapBatch(batch))?);
    }
    Ok(FramedBootstrap { frames, baselines })
}

pub(super) fn split_bootstrap_records(
    server_id: ServerId,
    session_id: SessionId,
    records: Vec<BootstrapRecord>,
) -> io::Result<(Vec<BootstrapBatch>, TerminalBaselines)> {
    let mut batches = Vec::new();
    let mut baselines = Vec::new();
    let mut total_payload_size = 0usize;
    for (record_index, mut record) in records.into_iter().enumerate() {
        let record_index = u32::try_from(record_index)
            .map_err(|_| io::Error::other("too many Bootstrap records"))?;
        if let BootstrapRecord::Terminal(PaneTerminalSnapshot {
            view: Some(view), ..
        }) = &mut record
        {
            let _ = view.normalize_hyperlinks_for_wire();
        }
        let payload = encode_bootstrap_record(&record).map_err(io::Error::other)?;
        total_payload_size = total_payload_size
            .checked_add(payload.len())
            .ok_or_else(|| io::Error::other("Bootstrap aggregate size overflowed usize"))?;
        if total_payload_size > MAX_BOOTSTRAP_TOTAL_SIZE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("Bootstrap exceeds the {MAX_BOOTSTRAP_TOTAL_SIZE}-byte aggregate limit"),
            ));
        }
        let chunk_count = u32::try_from(payload.len().div_ceil(MAX_CHUNK_PAYLOAD_SIZE))
            .map_err(|_| io::Error::other("too many Bootstrap record chunks"))?;
        for (chunk_index, payload) in payload.chunks(MAX_CHUNK_PAYLOAD_SIZE).enumerate() {
            if batches.len() >= MAX_BOOTSTRAP_BATCHES as usize {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("Bootstrap exceeds the {MAX_BOOTSTRAP_BATCHES}-batch limit"),
                ));
            }
            let batch_index = u32::try_from(batches.len())
                .map_err(|_| io::Error::other("too many Bootstrap batches"))?;
            let chunk_index = u32::try_from(chunk_index)
                .map_err(|_| io::Error::other("too many Bootstrap record chunks"))?;
            let batch = BootstrapBatch {
                server_id,
                session_id,
                batch_index,
                record_index,
                chunk_index,
                chunk_count,
                payload: payload.to_vec(),
            };
            batches.push(batch);
        }
        if chunk_count == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "Bootstrap record encoded to an empty payload",
            ));
        }
        if let BootstrapRecord::Terminal(PaneTerminalSnapshot {
            pane_id,
            view: Some(view),
            ..
        }) = record
        {
            baselines.push((pane_id, Arc::new(view)));
        }
    }
    Ok((batches, baselines))
}

pub(super) fn send_framed(stream: &mut EndpointStream, data: &[u8]) -> io::Result<()> {
    stream.write_all(data)?;
    stream.flush()
}

impl RuntimeState {
    /// Every Pane's record, with a view only for the Panes in `watched` when a Client
    /// limited its frames to them (ADR 0041).
    /// The Tasks go only to a Client that said `tasks` (ADR 0068).
    pub(super) fn capture_bootstrap(
        &self,
        watched: Option<&std::collections::HashSet<PaneId>>,
        takes_tasks: bool,
    ) -> BootstrapCapture {
        #[cfg(test)]
        self.bootstrap_captures.fetch_add(1, Ordering::Relaxed);
        let mut terminals = Vec::new();
        for workspace in self.session.workspaces() {
            for tab in workspace.tabs() {
                for pane in tab.panes() {
                    let pane_id = pane.id();
                    if let Some(phase) = self.terminals.phase(pane_id)
                        && let Some(latest) = self.terminals.view(pane_id)
                    {
                        terminals.push(BootstrapTerminalCapture {
                            pane_id,
                            view: watched
                                .is_none_or(|watched| watched.contains(&pane_id))
                                .then(|| Arc::clone(&latest.view)),
                            exited: phase == TerminalPhase::Exited,
                            title: self.terminals.title(pane_id).map(str::to_owned),
                            attention: self.terminals.attention(pane_id),
                            progress: self.terminals.progress(pane_id),
                            command_running: self.terminals.command_running(pane_id),
                        });
                    }
                }
            }
        }
        BootstrapCapture {
            settings: self.settings.clone(),
            server_id: self.server_id,
            runtime_epoch: self.runtime_epoch,
            session_id: self.session_id,
            sequence: self.sequence,
            snapshot: self.session.snapshot(),
            terminals,
            agents: self.pane_agent_snapshots(),
            workspace_git: self
                .workspace_git
                .iter()
                .map(|(&workspace_id, repository)| workspace_git_snapshot(workspace_id, repository))
                .collect(),
            zoomed_panes: self.zoomed_panes(),
            tasks: self.bootstrap_tasks(takes_tasks),
        }
    }

    /// The Agents of the Panes whose Terminal still runs, with whether each one's `Done`
    /// waits to be looked at (ADR 0052). A Member's is told to who watches its group chat.
    pub(super) fn pane_agent_snapshots(&self) -> Vec<PaneAgentSnapshot> {
        self.agents
            .iter()
            .filter(|(pane_id, _)| {
                !self.terminals.ended(**pane_id) && self.groups.of(**pane_id).is_none()
            })
            .map(|(&pane_id, agent)| PaneAgentSnapshot {
                pane_id,
                agent: agent.clone(),
                unseen: self.agent_unseen.contains(&pane_id),
            })
            .collect()
    }

    #[cfg(test)]
    pub(super) fn bootstrap(&self) -> SessionBootstrap {
        self.capture_bootstrap(None, true).materialize()
    }
}

/// `OverviewRequest`: the Session's structure and Pane titles without terminal content, for
/// a Client that only lists (the CLI, the Companion).
pub(super) fn overview(requester: &Requester, session_id: SessionId) -> bool {
    let (state, outbound) = (&requester.state, &requester.outbound);
    let response = {
        let state = state.lock().or_abort();
        if session_id == state.session_id {
            ServerMessage::Overview(SessionOverview {
                server_id: state.server_id,
                runtime_epoch: state.runtime_epoch,
                session_id: state.session_id,
                sequence: state.sequence,
                snapshot: state.session.snapshot(),
                terminals: state
                    .terminals
                    .iter()
                    .map(|(pane_id, _)| PaneTerminalMetadata {
                        pane_id,
                        title: state.terminals.title(pane_id).map(str::to_owned),
                        exited: state.terminals.phase(pane_id) == Some(TerminalPhase::Exited),
                    })
                    .collect(),
                agents: state.pane_agent_snapshots(),
                zoomed_panes: state.zoomed_panes(),
            })
        } else {
            ServerMessage::Error {
                message: "unknown Session".into(),
            }
        }
    };
    match response {
        ServerMessage::Overview(overview) => match frame_overview_messages(overview) {
            Ok(frames) => {
                outbound.send_reliable_batch(frames) == Err(ReliableSendError::Disconnected)
            }
            Err(error) => queue_message(
                outbound,
                ServerMessage::Error {
                    message: format!("cannot encode Session overview: {error}"),
                },
            ),
        },
        response => queue_message(outbound, response),
    }
}
