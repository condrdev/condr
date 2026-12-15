use super::*;

impl Condr {
    pub(super) fn handle_incoming(
        &mut self,
        key: ConnectionKey,
        generation: u64,
        incoming: Incoming,
        cx: &mut Context<Self>,
    ) -> IncomingEffect {
        let effect = self.apply_incoming(key, generation, incoming, cx);
        if effect.notify || effect.rebuild || effect.rebuild_active {
            self.unfold_needs_you_for_arrivals(cx);
        }
        effect
    }

    fn apply_incoming(
        &mut self,
        key: ConnectionKey,
        generation: u64,
        incoming: Incoming,
        cx: &mut Context<Self>,
    ) -> IncomingEffect {
        let Some(index) = self
            .connections
            .iter()
            .position(|connection| connection.key == key)
        else {
            return IncomingEffect::default();
        };
        if self.connections[index].connect_generation != generation {
            return IncomingEffect::default();
        }
        let message = match incoming {
            Incoming::Bootstrap(bootstrap) => {
                return self.bootstrap_received(key, index, bootstrap, cx);
            }
            Incoming::Message(message) => message,
            Incoming::TerminalResync => {
                let notify = self.connections[index].request_snapshot();
                return IncomingEffect {
                    notify,
                    ..IncomingEffect::default()
                };
            }
            Incoming::VisualReady(_) => return IncomingEffect::default(),
            Incoming::ImageSent(pane_id) => {
                return IncomingEffect {
                    notify: self.connections[index].pasting_images.remove(&pane_id),
                    ..IncomingEffect::default()
                };
            }
            Incoming::Disconnected(error) => return self.connection_lost(key, index, error, cx),
        };

        match message {
            ServerMessage::Unknown(unknown) => self.unknown_received(key, index, unknown),
            ServerMessage::Bootstrap(_)
            | ServerMessage::BootstrapBatch(_)
            | ServerMessage::TerminalFrameChunk(_) => {
                let notify = self.connections[index].request_snapshot();
                IncomingEffect {
                    notify,
                    ..IncomingEffect::default()
                }
            }
            ServerMessage::SnapshotRejected {
                server_id,
                session_id,
                reason,
            } => {
                let notify = self.connections[index]
                    .recover_rejected_snapshot(server_id, session_id, reason);
                IncomingEffect {
                    notify,
                    ..IncomingEffect::default()
                }
            }
            ServerMessage::Event {
                server_id,
                session_id,
                sequence,
                event,
            } => self.session_event(index, (server_id, session_id), sequence, event, cx),
            ServerMessage::TerminalFrame(batch) => {
                if self.connections[index].model.server_id != Some(batch.server_id)
                    || self.connections[index].model.session_id != Some(batch.session_id)
                {
                    return IncomingEffect::default();
                }

                let pane_ids = match self.connections[index]
                    .model
                    .apply_terminal_frames(batch.panes)
                {
                    Ok(pane_ids) => pane_ids,
                    Err(()) => {
                        let notify = self.connections[index].request_snapshot();
                        return IncomingEffect {
                            notify,
                            ..IncomingEffect::default()
                        };
                    }
                };
                if pane_ids.iter().any(|pane_id| {
                    self.connections[index]
                        .model
                        .terminals
                        .get(pane_id)
                        .is_some_and(|terminal| !terminal.view.images.is_empty())
                }) {
                    self.fetch_terminal_images(key, cx);
                }
                if let Some(selection) = &mut self.terminal_input.selection
                    && selection.connection_key == key
                    && pane_ids.contains(&selection.pane_id)
                {
                    let server_selection = self.connections[index].model.terminals
                        [&selection.pane_id]
                        .view
                        .selection;
                    if selection.committed && server_selection.is_some() {
                        // The Server's frame now carries this selection; a frame that was
                        // already in flight before the Select keeps the local bridge.
                        self.terminal_input.selection = None;
                    } else if !selection.committed {
                        selection.range.display_offset = self.connections[index].model.terminals
                            [&selection.pane_id]
                            .view
                            .display_offset;
                    }
                }
                if self.terminal_input.mouse_motion.is_some_and(|motion| {
                    motion.connection_key == key
                        && pane_ids.contains(&motion.pane_id)
                        && self.connections[index]
                            .model
                            .terminals
                            .get(&motion.pane_id)
                            .is_some_and(|terminal| {
                                terminal.view.mouse_tracking != motion.mouse_tracking
                            })
                }) {
                    self.terminal_input.mouse_motion = None;
                }
                if let Some((hover_key, hover_pane, hovered)) =
                    self.terminal_input.hovered_link.take()
                {
                    self.terminal_input.hovered_link =
                        if hover_key == key && pane_ids.contains(&hover_pane) {
                            self.connections[index]
                                .model
                                .terminals
                                .get(&hover_pane)
                                .and_then(|terminal| {
                                    link_at(
                                        &terminal.view,
                                        hovered.position.row,
                                        hovered.position.column,
                                    )
                                })
                                .map(|link| (hover_key, hover_pane, link))
                        } else {
                            Some((hover_key, hover_pane, hovered))
                        };
                }
                for pane_id in &pane_ids {
                    let terminal_size = self.connections[index]
                        .model
                        .terminals
                        .get(pane_id)
                        .expect("applied terminal still exists")
                        .view
                        .size;
                    let pending_key = (key, *pane_id);
                    if self
                        .pending_sizes
                        .get(&pending_key)
                        .is_some_and(|pending| pending.size == terminal_size)
                    {
                        self.pending_sizes.remove(&pending_key);
                    }
                }
                // A visual frame notifies only the Panels it touched. GPUI still renders
                // their ancestors up to `Condr` again, so what `Condr` builds must not be
                // rebuilt per frame: the sidebar is a cached view (ADR 0068).
                for pane_id in &pane_ids {
                    if let Some(panel) = self.panels.get(&(key, *pane_id)) {
                        panel.update(cx, |_, cx| cx.notify());
                    }
                }
                IncomingEffect::default()
            }
            ServerMessage::SubscriptionRejected {
                server_id,
                session_id,
                reason,
            } => IncomingEffect {
                notify: self.connections[index]
                    .subscription_rejected(server_id, session_id, reason),
                ..IncomingEffect::default()
            },
            ServerMessage::LayoutApplied {
                server_id,
                session_id,
                request_id,
                sequence,
                result,
            } => self.layout_applied(index, (server_id, session_id), request_id, sequence, result),
            ServerMessage::LayoutRejected {
                server_id,
                session_id,
                request_id,
                reason,
                kind,
            } => self.layout_rejected(index, (server_id, session_id), request_id, reason, kind, cx),
            // An older Server refusing the change marks' request: nobody asked for the marks,
            // so nothing is reported, and the strip they kept goes (ADR 0050).
            ServerMessage::Error { message }
                if message == condr_core::protocol::UNSUPPORTED_REQUEST
                    && self.connections[index].resources.refused_old_file() =>
            {
                IncomingEffect {
                    rebuild: self.presents(key),
                    ..IncomingEffect::default()
                }
            }
            // A Server that predates Teams refusing a Team request: the Experts page says so
            // on that Device (ADR 0082).
            ServerMessage::Error { message }
                if message == condr_core::protocol::UNSUPPORTED_REQUEST
                    && self.connections[index].device_teams.refused() =>
            {
                IncomingEffect {
                    notify: true,
                    ..IncomingEffect::default()
                }
            }
            ServerMessage::Error { message } => {
                self.command_refused(index, message, cx);
                IncomingEffect {
                    notify: true,
                    ..IncomingEffect::default()
                }
            }
            ServerMessage::ServerAdmin(response) => {
                self.server_admin_received(index, response, cx);
                IncomingEffect {
                    notify: true,
                    ..IncomingEffect::default()
                }
            }
            ServerMessage::GitDiff {
                request_id,
                workspace_id,
                path,
                result,
            } => {
                if !self.connections[index].resources.accept_git_diff(
                    request_id,
                    workspace_id,
                    path,
                    result,
                ) {
                    return IncomingEffect::default();
                }
                IncomingEffect {
                    rebuild: self.presents(key),
                    notify: true,
                    ..IncomingEffect::default()
                }
            }
            ServerMessage::GitOldFile {
                request_id,
                workspace_id,
                path,
                result,
            } => {
                if !self.connections[index].resources.accept_old_file(
                    workspace_id,
                    &path,
                    request_id,
                    result,
                ) {
                    return IncomingEffect::default();
                }
                IncomingEffect {
                    rebuild: self.presents(key),
                    ..IncomingEffect::default()
                }
            }
            ServerMessage::GitLog {
                request_id,
                workspace_id,
                result,
            } => IncomingEffect {
                notify: self.connections[index].resources.accept_any_log(
                    workspace_id,
                    request_id,
                    result,
                ),
                ..IncomingEffect::default()
            },
            ServerMessage::WorktreeReady { copy_failures, .. } => {
                self.worktree_ready(copy_failures, cx);
                IncomingEffect::default()
            }
            ServerMessage::WorktreeRemoval {
                request_id, result, ..
            } => IncomingEffect {
                notify: self.land_worktree_removal(key, request_id, result),
                ..IncomingEffect::default()
            },
            ServerMessage::Notice { message } => {
                self.report_error(message, cx);
                IncomingEffect::default()
            }
            // The CLI asks how a setup stands; the GUI never does.
            ServerMessage::WorktreeSetupStatus { .. } => IncomingEffect::default(),
            ServerMessage::RepositorySettings {
                request_id,
                workspace_id,
                result,
            } => IncomingEffect {
                notify: self.repository_settings_answered(
                    key,
                    request_id,
                    workspace_id,
                    result,
                    cx,
                ),
                ..IncomingEffect::default()
            },
            ServerMessage::GitBranches {
                request_id, result, ..
            } => IncomingEffect {
                notify: self.land_branches(key, request_id, result, cx),
                ..IncomingEffect::default()
            },
            ServerMessage::GitCommitBranches {
                request_id,
                workspace_id,
                commit,
                result,
            } => IncomingEffect {
                notify: self.connections[index].resources.commit_branches.land(
                    (workspace_id, commit),
                    request_id,
                    result,
                ),
                ..IncomingEffect::default()
            },
            ServerMessage::GitCommit {
                request_id,
                workspace_id,
                commit,
                result,
            } => {
                if !self.connections[index].resources.accept_commit(
                    (workspace_id, commit),
                    request_id,
                    result,
                ) {
                    return IncomingEffect::default();
                }
                // A Diff Pane on this commit takes its status and message from it.
                IncomingEffect {
                    rebuild: self.presents(key),
                    notify: true,
                    ..IncomingEffect::default()
                }
            }
            ServerMessage::Directory {
                request_id,
                workspace_id,
                path,
                result,
            } => {
                if !self.connections[index].resources.accept_directory(
                    (workspace_id, path),
                    request_id,
                    result,
                ) {
                    return IncomingEffect::default();
                }
                IncomingEffect {
                    notify: true,
                    ..IncomingEffect::default()
                }
            }
            ServerMessage::FileContent {
                request_id,
                workspace_id,
                path,
                result,
            } => {
                if !self.connections[index].resources.accept_file(
                    (workspace_id, path),
                    request_id,
                    result,
                ) {
                    return IncomingEffect::default();
                }
                IncomingEffect {
                    rebuild: self.presents(key),
                    notify: true,
                    ..IncomingEffect::default()
                }
            }
            ServerMessage::FileMutated {
                request_id, result, ..
            } => {
                self.file_mutated(key, request_id, result, cx);
                IncomingEffect {
                    notify: true,
                    ..IncomingEffect::default()
                }
            }
            ServerMessage::BrowsedDirectory { request_id, result } => {
                self.browsed_directory_answered(key, request_id, result, cx);
                IncomingEffect {
                    notify: true,
                    ..IncomingEffect::default()
                }
            }
            ServerMessage::TerminalCopied { text, .. } => {
                if let Some(text) = text {
                    self.write_terminal_copy(text, cx);
                }
                IncomingEffect::default()
            }
            ServerMessage::TerminalClipboard { text, .. } => {
                self.write_terminal_copy(text, cx);
                IncomingEffect::default()
            }
            // The GUI asks about hooks and, for a Task's Start, the Agents on PATH; the
            // Server answers both in the order asked (ADR 0068).
            ServerMessage::AgentResult { result } => IncomingEffect {
                notify: self.agent_answered(index, result, cx),
                ..IncomingEffect::default()
            },
            ServerMessage::Task { request_id, result } => {
                self.task_answered(key, request_id, result, cx);
                IncomingEffect {
                    notify: true,
                    ..IncomingEffect::default()
                }
            }
            ServerMessage::Team { request_id, result } => {
                self.team_answered(key, request_id, result, cx);
                IncomingEffect {
                    notify: true,
                    ..IncomingEffect::default()
                }
            }
            ServerMessage::TeamLog(update) => {
                self.team_log_updated(key, update);
                IncomingEffect {
                    notify: true,
                    ..IncomingEffect::default()
                }
            }
            // Only the CLI asks for Pane text.
            ServerMessage::Overview(_)
            | ServerMessage::OverviewTerminals { .. }
            | ServerMessage::PaneText { .. } => IncomingEffect::default(),
            ServerMessage::ServerStopping => self.server_stopping(key, index, cx),
            ServerMessage::Subscribed {
                server_id,
                session_id,
                sequence,
            } => IncomingEffect {
                notify: self.connections[index].subscribed_at(server_id, session_id, sequence),
                ..IncomingEffect::default()
            },
            ServerMessage::Pong { .. } => {
                self.connections[index].wake_probe = None;
                IncomingEffect::default()
            }
        }
    }

    /// One Session event, in order: each goes to the feature it changes.
    fn session_event(
        &mut self,
        index: usize,
        (server_id, session_id): (ServerId, SessionId),
        sequence: u64,
        event: SessionEvent,
        cx: &mut Context<Self>,
    ) -> IncomingEffect {
        match self.connections[index].order_event(server_id, session_id, sequence, &event) {
            EventOrder::Next => {}
            EventOrder::Stale => return IncomingEffect::default(),
            EventOrder::Gap => {
                return IncomingEffect {
                    notify: true,
                    ..IncomingEffect::default()
                };
            }
        }
        let key = self.connections[index].key;
        let notify;
        let mut git_changed = false;
        match event {
            SessionEvent::LayoutChanged {
                snapshot,
                zoomed_panes,
            } => return self.layout_changed(index, sequence, snapshot, zoomed_panes, cx),
            // Stands in for an event this build's protocol does not include.
            SessionEvent::Omitted => return IncomingEffect::default(),
            SessionEvent::TaskChanged(task) => {
                self.task_changed(key, task, cx);
                notify = true;
            }
            SessionEvent::TaskRemoved { task } => {
                self.task_removed(key, task, cx);
                notify = true;
            }
            SessionEvent::Activated {
                workspace_id,
                tab_id,
            } => {
                // Someone (the CLI, an agent) asked every viewer to look here; the window
                // drawing it comes forward among this Client's windows.
                let changed = self.show_and_bring_forward(key, workspace_id, tab_id, cx);
                return IncomingEffect {
                    rebuild: false,
                    rebuild_active: changed,
                    notify: true,
                };
            }
            SessionEvent::TerminalExited { pane_id } => {
                notify = self.connections[index].terminal_exited(pane_id);
            }
            SessionEvent::AgentChanged { pane_id, agent } => {
                self.agent_changed(key, pane_id, agent, cx);
                notify = true;
            }
            SessionEvent::WorkspaceGitChanged { workspace_id, git } => {
                self.workspace_git_changed(key, workspace_id, git);
                git_changed = true;
                notify = true;
            }
            SessionEvent::WorkspaceFilesChanged { workspace_id } => {
                git_changed = self.workspace_files_changed(key, workspace_id);
                notify = true;
            }
            SessionEvent::TerminalTitleChanged { pane_id, title } => {
                self.connections[index].terminal_title_changed(pane_id, title);
                notify = true;
            }
            SessionEvent::TerminalNotification {
                pane_id,
                title,
                body,
            } => {
                self.notify_program(key, pane_id, title, body, cx);
                notify = false;
            }
            SessionEvent::CommandFinished {
                pane_id,
                exit_code,
                duration_secs,
            } => {
                self.command_finished(key, pane_id, exit_code, duration_secs, cx);
                notify = false;
            }
            SessionEvent::TerminalProgressChanged { pane_id, progress } => {
                self.connections[index]
                    .model
                    .apply_progress(pane_id, progress);
                notify = true;
            }
            SessionEvent::CommandRunningChanged { pane_id, running } => {
                self.command_running_changed(key, pane_id, running, cx);
                notify = true;
            }
            SessionEvent::TerminalAttentionChanged { pane_id, attention } => {
                notify = self.terminal_attention_changed(key, pane_id, attention);
            }
            SessionEvent::AgentUnseenChanged { pane_id, unseen } => {
                notify = self.agent_unseen_changed(key, pane_id, unseen);
            }
            SessionEvent::ServerSettingsChanged { settings } => {
                self.server_settings_changed(key, settings, cx);
                notify = true;
            }
        }
        IncomingEffect {
            // A presented Diff Pane refetches its file on the rebuild.
            rebuild: git_changed && self.presents(key),
            notify,
            ..IncomingEffect::default()
        }
    }
}
