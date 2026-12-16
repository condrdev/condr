use super::*;

/// A connection admits one external Layout operation at a time. The operation owns its
/// lifecycle guard and finishes even if the requesting connection leaves.
#[derive(Clone)]
pub(in crate::server) struct ClientLayouts {
    client_id: u64,
    state: Arc<Mutex<RuntimeState>>,
    lifecycle: Arc<ServerLifecycle>,
    outbound: ClientWriter,
    external_running: Arc<Mutex<bool>>,
}

/// Where every layout change commits, a Client's Layout request and a change the Server
/// makes for its own reasons alike: refused once the Server stops, the cwd a new Pane
/// inherits observed first (ADR 0005), then committed and published, and the new shells'
/// monitors started. A change for a connection waits behind the Bootstrap that connection
/// is being sent and reaches it first; the Server's own goes to every subscriber.
///
/// Only undoing what a failed Start opened, which must happen even as the Server stops,
/// and a rename in the Files view, which only follows a moved file, commit without it.
pub(in crate::server) struct Layouts<'a> {
    state: &'a Arc<Mutex<RuntimeState>>,
    lifecycle: &'a Arc<ServerLifecycle>,
    origin: Option<&'a ClientLayouts>,
}

#[derive(Clone, Copy)]
struct LayoutRequest {
    server_id: ServerId,
    session_id: SessionId,
    request_id: u64,
}

/// A committed change: its event's sequence and its result.
struct Applied {
    sequence: u64,
    result: LayoutResult,
}

impl LayoutRequest {
    /// A change no Client asked for by id.
    fn own(state: &RuntimeState) -> Self {
        Self {
            server_id: state.server_id,
            session_id: state.session_id,
            request_id: 0,
        }
    }

    fn reject(self, refusal: impl Into<Refusal>) -> ServerMessage {
        let Refusal { reason, kind } = refusal.into();
        ServerMessage::LayoutRejected {
            server_id: self.server_id,
            session_id: self.session_id,
            request_id: self.request_id,
            reason,
            kind,
        }
    }

    fn applied(self, Applied { sequence, result }: Applied) -> ServerMessage {
        ServerMessage::LayoutApplied {
            server_id: self.server_id,
            session_id: self.session_id,
            request_id: self.request_id,
            sequence,
            result,
        }
    }

    fn validate(self, state: &RuntimeState, stopping: bool) -> Result<(), String> {
        layout_authority_error(state, self.server_id, self.session_id, stopping)
            .map_or(Ok(()), |reason| Err(reason.into()))
    }
}

impl ClientLayouts {
    pub(in crate::server) fn new(
        client_id: u64,
        state: Arc<Mutex<RuntimeState>>,
        lifecycle: Arc<ServerLifecycle>,
        outbound: ClientWriter,
    ) -> Self {
        Self {
            client_id,
            state,
            lifecycle,
            outbound,
            external_running: Arc::new(Mutex::new(false)),
        }
    }

    pub(in crate::server) fn handle(
        &self,
        server_id: ServerId,
        session_id: SessionId,
        request_id: u64,
        command: LayoutCommand,
    ) -> bool {
        let mut running = self.external_running.lock().or_abort();
        let state = self.state.lock().or_abort();
        let request = LayoutRequest {
            server_id: state.server_id,
            session_id: state.session_id,
            request_id,
        };
        if let Some(reason) =
            layout_authority_error(&state, server_id, session_id, self.lifecycle.is_stopping())
        {
            return queue_message(&self.outbound, request.reject(reason));
        }
        if *running {
            return queue_message(
                &self.outbound,
                request.reject("another layout operation is in progress on this connection"),
            );
        }
        let plan = match self.layouts().plan(&state, &command) {
            Ok(plan) => plan,
            Err(reason) => return queue_message(&self.outbound, request.reject(reason)),
        };
        let launch = state.shell_launch();
        drop(state);
        if let Some(plan) = plan {
            let Some(operation) = self.lifecycle.begin_operation() else {
                return queue_message(&self.outbound, request.reject("Server is stopping"));
            };
            *running = true;
            let client = self.clone();
            let span = tracing::Span::current();
            thread::spawn(move || {
                let _span = span.enter();
                let _operation = operation;
                let response = answer_or_fail(
                    || client.layouts().execute_external(request, plan, &launch),
                    |reason| Err(reason.into()),
                )
                .map_or_else(
                    |reason| request.reject(reason),
                    |applied| request.applied(applied),
                );
                // A Client may send its next Layout as soon as it reads this response.
                // Queue it and release the slot under one lock, after all resource work.
                let mut running = client.external_running.lock().or_abort();
                queue_message(&client.outbound, response);
                *running = false;
            });
            false
        } else {
            drop(running);
            let response = self.layouts().execute_local(request, command).map_or_else(
                |reason| request.reject(reason),
                |applied| request.applied(applied),
            );
            queue_message(&self.outbound, response)
        }
    }

    /// Runs `command` for the Server's own reasons on this connection's behalf, such as
    /// archiving a Task (ADR 0068): it reaches this connection as its own Layout request
    /// would, and the result comes back instead of a `LayoutApplied`.
    pub(in crate::server) fn apply(&self, command: LayoutCommand) -> Result<LayoutResult, String> {
        self.layouts().apply(command)
    }

    pub(in crate::server) fn snapshot(&self, session_id: SessionId) -> bool {
        // A capture may materialize outside the Session lock. Do not let this
        // connection's Layout commit overtake its older Bootstrap, even when the
        // requester has not subscribed. Git preparation never holds this fence.
        let _fence = self.external_running.lock().or_abort();
        queue_runtime_bootstrap(&self.state, self.client_id, session_id, &self.outbound)
    }

    fn layouts(&self) -> Layouts<'_> {
        Layouts {
            state: &self.state,
            lifecycle: &self.lifecycle,
            origin: Some(self),
        }
    }
}

impl<'a> Layouts<'a> {
    /// The Server's own changes, which no connection asked for: a Task's Start, a Team's
    /// run, a run configuration's restart.
    pub(in crate::server) fn own(
        state: &'a Arc<Mutex<RuntimeState>>,
        lifecycle: &'a Arc<ServerLifecycle>,
    ) -> Self {
        Self {
            state,
            lifecycle,
            origin: None,
        }
    }

    /// Commits `command` as an operation the Server's shutdown waits for.
    pub(in crate::server) fn apply(&self, command: LayoutCommand) -> Result<LayoutResult, String> {
        let _operation = self.begin_operation()?;
        let (request, plan, launch) = {
            let state = self.state.lock().or_abort();
            let plan = self.plan(&state, &command)?;
            (LayoutRequest::own(&state), plan, state.shell_launch())
        };
        let applied = match plan {
            Some(plan) => self.execute_external(request, plan, &launch)?,
            None => self.execute_local(request, command)?,
        };
        Ok(applied.result)
    }

    /// Commits a change that is no one `LayoutCommand` and lands with other state in one
    /// step: the Workspace a Task's Start prepared, claimed for it as it is made, or a run
    /// configuration's new Tab. Nothing in it inherits a Pane's cwd.
    pub(in crate::server) fn commit(
        &self,
        change: impl FnOnce(&mut RuntimeState) -> Result<LayoutEffect, String>,
    ) -> Result<LayoutResult, String> {
        let _operation = self.begin_operation()?;
        let _fence = self.fence();
        let mut state = self.state.lock().or_abort();
        LayoutRequest::own(&state).validate(&state, self.lifecycle.is_stopping())?;
        let effect = change(&mut state)?;
        Ok(self.publish(state, effect).result)
    }

    fn begin_operation(&self) -> Result<OperationGuard, String> {
        self.lifecycle
            .begin_operation()
            .ok_or_else(|| "Server is stopping".to_string())
    }

    /// Holds a commit back while the connection it is for is sent a Bootstrap.
    fn fence(&self) -> Option<std::sync::MutexGuard<'a, bool>> {
        self.origin
            .map(|origin| origin.external_running.lock().or_abort())
    }

    fn plan(
        &self,
        state: &RuntimeState,
        command: &LayoutCommand,
    ) -> Result<Option<ExternalLayoutPlan>, String> {
        let mut plan = external_layout_plan(state, command)?;
        // A setup that asks asks the connection the change is for (ADR 0084).
        if let Some(ExternalLayoutPlan::CreateWorktree { requester, .. }) = &mut plan {
            *requester = self.origin.map(|origin| origin.outbound.clone());
        }
        Ok(plan)
    }

    fn execute_local(
        &self,
        request: LayoutRequest,
        command: LayoutCommand,
    ) -> Result<Applied, String> {
        let probes = {
            let state = self.state.lock().or_abort();
            request.validate(&state, self.lifecycle.is_stopping())?;
            state.terminal_cwd_probes_for_layout(&command)
        };
        let observations = observe_terminal_cwds(probes);
        let _fence = self.fence();
        let mut state = self.state.lock().or_abort();
        request.validate(&state, self.lifecycle.is_stopping())?;
        state.record_terminal_cwd_observations(observations);
        let effect = apply_layout_command(&mut state, command)?;
        Ok(self.publish(state, effect))
    }

    fn execute_external(
        &self,
        request: LayoutRequest,
        plan: ExternalLayoutPlan,
        launch: &ShellLaunch,
    ) -> Result<Applied, Refusal> {
        let mut prepared = prepare_external_layout(plan)?;
        if let Err(reason) = self.approve_prepared(request, &mut prepared) {
            return Err(cancel_with_reason(prepared, reason).into());
        }
        let prepared = match finish_external_layout(prepared, launch) {
            Ok(prepared) => prepared,
            Err(failure) => return Err(self.restore_failed_removal(failure).into()),
        };
        let kept_branch = match &prepared {
            PreparedExternalLayout::RemoveWorktree { kept_branch, .. } => kept_branch.clone(),
            _ => None,
        };
        let applied = self.commit_prepared(request, prepared)?;
        // Ahead of the answer, which a CLI stops reading at.
        if let (Some(message), Some(origin)) = (kept_branch, self.origin) {
            queue_message(&origin.outbound, ServerMessage::Notice { message });
        }
        Ok(applied)
    }

    fn commit_prepared(
        &self,
        request: LayoutRequest,
        prepared: PreparedExternalLayout,
    ) -> Result<Applied, String> {
        let fence = self.fence();
        let mut state = self.state.lock().or_abort();
        // Git removal cannot be rolled back. Its corresponding Session close must
        // commit even when shutdown began while the terminals and worktree were closing.
        let stopping = self.lifecycle.is_stopping()
            && !matches!(&prepared, PreparedExternalLayout::RemoveWorktree { .. });
        if let Err(reason) = request.validate(&state, stopping) {
            drop(state);
            drop(fence);
            return Err(cancel_with_reason(prepared, reason));
        }
        let created_worktree = match &prepared {
            PreparedExternalLayout::CreateWorktree {
                parent,
                child,
                created_branch,
                ..
            } => Some((parent.clone(), child.clone(), created_branch.clone())),
            _ => None,
        };
        let made_directory = match &prepared {
            PreparedExternalLayout::CreateWorkspace {
                root,
                made_directory: true,
                ..
            } => Some(root.clone()),
            _ => None,
        };
        let effect = match apply_prepared_external_layout(&mut state, prepared) {
            Ok(effect) => effect,
            Err(reason) => {
                drop(state);
                drop(fence);
                if let Some(root) = made_directory {
                    remove_made_directory(&root);
                }
                return Err(match created_worktree {
                    Some((parent, child, created_branch)) => {
                        prepared_worktree_failure(&parent, &child, created_branch, reason)
                    }
                    None => reason,
                });
            }
        };
        Ok(self.publish(state, effect))
    }

    fn approve_prepared(
        &self,
        request: LayoutRequest,
        prepared: &mut PreparedExternalLayout,
    ) -> Result<(), String> {
        let probes = {
            let state = self.state.lock().or_abort();
            request.validate(&state, self.lifecycle.is_stopping())?;
            match prepared {
                PreparedExternalLayout::RemoveWorktreeReady { workspace_id, .. } => {
                    state.terminal_cwd_probes_for_workspace(*workspace_id)
                }
                PreparedExternalLayout::RunCommand { .. }
                | PreparedExternalLayout::CreateWorkspace { .. }
                | PreparedExternalLayout::CreateWorktree { .. }
                | PreparedExternalLayout::OpenWorktree { .. }
                | PreparedExternalLayout::RemoveWorktree { .. } => Vec::new(),
            }
        };
        let observations = observe_terminal_cwds(probes);
        let mut state = self.state.lock().or_abort();
        request.validate(&state, self.lifecycle.is_stopping())?;
        state.record_terminal_cwd_observations(observations);
        approve_external_layout(&mut state, prepared)
    }

    fn publish(
        &self,
        mut state: std::sync::MutexGuard<'_, RuntimeState>,
        effect: LayoutEffect,
    ) -> Applied {
        let LayoutEffect {
            result,
            event,
            started_terminals,
            removed_terminals,
        } = effect;
        state.publish_event(
            event,
            self.origin
                .map(|origin| (origin.client_id, &origin.outbound)),
        );
        let sequence = state.sequence;
        drop(state);
        start_monitors(self.state, self.lifecycle, started_terminals);
        drop(removed_terminals);
        Applied { sequence, result }
    }

    fn restore_failed_removal(&self, failure: ExternalLayoutFinishError) -> String {
        let ExternalLayoutFinishError {
            message,
            restarted,
            exited,
            cwds,
        } = failure;
        let mut started = Vec::new();
        let mut discarded = Vec::new();
        let mut state = self.state.lock().or_abort();
        state.record_terminal_cwds(cwds);
        if self.lifecycle.is_stopping() {
            drop(state);
            // Shutdown owns the final Snapshot; it must not acquire fresh terminals.
            drop(restarted);
            drop(exited);
            return message;
        }
        let mut cleared_agents = Vec::new();
        for (pane_id, runtime, updates) in restarted {
            if state.session.pane(pane_id).is_none() || state.terminals.get(pane_id).is_some() {
                discarded.push(runtime);
                continue;
            }
            if state.agents.remove(&pane_id).is_some() {
                cleared_agents.push(pane_id);
            }
            started.push(state.install_terminal(pane_id, runtime, updates));
        }
        for pane_id in cleared_agents {
            state.publish_background(SessionEvent::AgentChanged {
                pane_id,
                agent: None,
            });
        }
        for (pane_id, runtime) in exited {
            state.restore_exited_terminal(pane_id, runtime);
        }
        let clients = state.subscribers.keys().copied().collect::<Vec<_>>();
        drop(state);
        start_monitors(self.state, self.lifecycle, started);
        drop(discarded);
        for client_id in clients {
            flush_terminal_render(self.state, client_id);
        }
        message
    }
}

fn cancel_with_reason(prepared: PreparedExternalLayout, reason: String) -> String {
    match cancel_prepared_external_layout(prepared) {
        Ok(()) => reason,
        Err(cleanup) => {
            tracing::warn!("{cleanup}");
            format!("{reason}; {cleanup}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layout_commit_cannot_overtake_its_connections_bootstrap() {
        for subscribed in [false, true] {
            let root = crate::test_support::empty_root();
            let mut state = RuntimeState::new(&root.join("condr-layout-fence.sock"));
            let parent = state.session.create_workspace(root.clone()).unwrap();
            let child = state.session.create_workspace(root.join("child")).unwrap();
            assert!(
                state
                    .session
                    .associate_worktree(child, parent, root, true, None)
            );
            let request = LayoutRequest {
                server_id: state.server_id,
                session_id: state.session_id,
                request_id: 1,
            };
            let (outbound, receiver) = ClientWriter::channel();
            if subscribed {
                state.ensure_subscriber(1, outbound.clone());
            }
            let state = Arc::new(Mutex::new(state));
            let client = ClientLayouts::new(
                1,
                Arc::clone(&state),
                Arc::new(ServerLifecycle::default()),
                outbound,
            );

            // Hold the same fence snapshot() holds while it captures and encodes.
            // A removal's final commit has no filesystem work left to delay the test.
            let fence = client.external_running.lock().unwrap();
            let worker = client.clone();
            let (started_tx, started_rx) = mpsc::channel();
            let (finished_tx, finished_rx) = mpsc::channel();
            let operation = thread::spawn(move || {
                started_tx.send(()).unwrap();
                let applied = worker
                    .layouts()
                    .commit_prepared(
                        request,
                        PreparedExternalLayout::RemoveWorktree {
                            workspace_id: child,
                            approve: None,
                            kept_branch: None,
                        },
                    )
                    .unwrap();
                queue_message(&worker.outbound, request.applied(applied));
                finished_tx.send(()).unwrap();
            });
            started_rx.recv().unwrap();
            assert!(matches!(
                finished_rx.recv_timeout(Duration::from_millis(50)),
                Err(mpsc::RecvTimeoutError::Timeout)
            ));
            assert_eq!(state.lock().unwrap().session.workspaces().len(), 2);
            assert!(!queue_runtime_bootstrap(
                &state,
                1,
                request.session_id,
                &client.outbound,
            ));
            drop(fence);
            operation.join().unwrap();

            let Some(ClientWriteItem::ReliableBatch(bootstrap)) = receiver.recv() else {
                panic!("Bootstrap must be queued before this connection's Layout event");
            };
            let ServerMessage::Bootstrap(header) =
                condr_core::protocol::read_message(&mut std::io::Cursor::new(&bootstrap[0]))
                    .unwrap()
            else {
                panic!("Bootstrap begins with its header");
            };
            assert_eq!(
                Session::restore(header.snapshot)
                    .unwrap()
                    .workspaces()
                    .len(),
                2
            );
            let Some(ClientWriteItem::Reliable(event)) = receiver.recv() else {
                panic!("Layout event follows Bootstrap");
            };
            assert!(matches!(
                condr_core::protocol::read_message(&mut std::io::Cursor::new(event)).unwrap(),
                ServerMessage::Event {
                    sequence: 1,
                    event: SessionEvent::LayoutChanged { .. },
                    ..
                }
            ));
            let Some(ClientWriteItem::Reliable(applied)) = receiver.recv() else {
                panic!("LayoutApplied follows its event");
            };
            assert!(matches!(
                condr_core::protocol::read_message(&mut std::io::Cursor::new(applied)).unwrap(),
                ServerMessage::LayoutApplied {
                    request_id: 1,
                    sequence: 1,
                    ..
                }
            ));
        }
    }

    /// A change the Server makes for a connection, as archiving a Task closes its Workspace
    /// (ADR 0068), waits behind that connection's Bootstrap as its own Layout request does.
    #[test]
    fn a_change_made_for_a_connection_cannot_overtake_its_bootstrap() {
        let root = crate::test_support::empty_root();
        let mut state = RuntimeState::new(&root.join("condr-apply-fence.sock"));
        state.session.create_workspace(root.clone()).unwrap();
        let closing = state.session.create_workspace(root.join("b")).unwrap();
        let session_id = state.session_id;
        let (outbound, receiver) = ClientWriter::channel();
        state.ensure_subscriber(1, outbound.clone());
        let state = Arc::new(Mutex::new(state));
        let client = ClientLayouts::new(
            1,
            Arc::clone(&state),
            Arc::new(ServerLifecycle::default()),
            outbound,
        );

        let fence = client.external_running.lock().unwrap();
        let worker = client.clone();
        let (finished_tx, finished_rx) = mpsc::channel();
        let operation = thread::spawn(move || {
            worker
                .apply(LayoutCommand::CloseWorkspace {
                    workspace_id: closing,
                })
                .unwrap();
            finished_tx.send(()).unwrap();
        });
        assert!(matches!(
            finished_rx.recv_timeout(Duration::from_millis(50)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ));
        assert!(!queue_runtime_bootstrap(
            &state,
            1,
            session_id,
            &client.outbound
        ));
        drop(fence);
        operation.join().unwrap();

        assert!(
            matches!(receiver.recv(), Some(ClientWriteItem::ReliableBatch(_))),
            "Bootstrap goes first"
        );
        let Some(ClientWriteItem::Reliable(event)) = receiver.recv() else {
            panic!("the Layout event follows Bootstrap");
        };
        assert!(matches!(
            condr_core::protocol::read_message(&mut std::io::Cursor::new(event)).unwrap(),
            ServerMessage::Event {
                sequence: 1,
                event: SessionEvent::LayoutChanged { .. },
                ..
            }
        ));
    }
}
