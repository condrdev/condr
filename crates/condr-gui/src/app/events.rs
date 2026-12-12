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
                let first_bootstrap = self.connections[index].model.server_id.is_none();
                let application = match self.connections[index].apply_bootstrap(bootstrap) {
                    Ok(application) => application,
                    // Retrying would fetch the same invalid model; reconnect by hand.
                    Err(error) => return self.mark_protocol_error(key, index, error),
                };
                // The Pane in front of the user is being looked at: its Done is seen.
                if let Some((focused_key, pane_id)) = self.terminal_input.focused
                    && focused_key == key
                {
                    self.connections[index].model.mark_seen(pane_id);
                }
                if self
                    .terminal_input
                    .hovered_link
                    .as_ref()
                    .is_some_and(|(hover_key, _, _)| *hover_key == key)
                {
                    self.terminal_input.hovered_link = None;
                }
                if self
                    .terminal_input
                    .pressed_link
                    .as_ref()
                    .is_some_and(|(press_key, _, _)| *press_key == key)
                {
                    self.terminal_input.pressed_link = None;
                }
                clear_pending_sizes_for_bootstrap(&mut self.pending_sizes, key);
                if application.authority_changed {
                    self.clear_connection_gui_state(key, cx);
                } else {
                    self.prune_dock_cache(key, cx);
                }
                // The Bootstrap replaced every listing, file and diff cache; answers to
                // requests sent before it were dropped with the old connection.
                self.clear_pending_requests(key);
                // A ■ sent before it is not known to have landed: the next one asks again.
                self.run_stopping
                    .retain(|(stopping_key, _)| *stopping_key != key);
                self.sync_local_settings(key, cx);
                // A recovery Bootstrap from the same Server keeps the colours this Client
                // sent; repeating them would take them back from another desktop.
                if application.authority_changed {
                    self.send_terminal_colors(Some(key), cx);
                }
                self.sync_sidebar_workspace_open(cx);
                if first_bootstrap {
                    // Now that the Session is known, the file's memory of it applies.
                    self.restore_server_state(key, cx);
                }
                if application.recovery {
                    // Layout responses may have been lost to writer lag; this Bootstrap is
                    // the authoritative layout, so nothing stays pending against it.
                    _ = self.clear_pending_projections_for(key);
                    // Task and Agent answers too: `tasks_bootstrapped` asks again.
                    self.connections[index].device_tasks.connection_closed();
                }
                // The Team logs watched belong to the connection: watch them again, which
                // resends each whole (ADR 0082).
                let teams = &mut self.connections[index].device_teams;
                if application.recovery {
                    teams.connection_closed();
                } else {
                    teams.watched = None;
                }
                self.connections[index].sync_team_log_watch();

                let bootstrap_sequence = self.connections[index].model.sequence;
                let active_projection_resolved =
                    self.resolve_projections_at(key, bootstrap_sequence);
                let target_before_refresh = self.terminal_input.target;
                if application.recovery || application.resubscribe {
                    self.connections[index].subscribe();
                }
                self.refresh_target_pane(key);
                self.fetch_terminal_images(key, cx);
                self.tasks_bootstrapped(key, cx);
                let target_changed = self.terminal_input.target != target_before_refresh;
                return IncomingEffect {
                    rebuild: application.rebuild
                        || application.recovery
                        || active_projection_resolved
                        || target_changed
                        || first_bootstrap,
                    rebuild_active: false,
                    notify: true,
                };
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
            Incoming::Disconnected(error) => {
                let effect = self.mark_disconnected(key, index, error);
                self.begin_reconnect(key, cx);
                return effect;
            }
        };

        match message {
            ServerMessage::Unknown(unknown) => {
                match self.connections[index].receive_unknown(unknown, Instant::now()) {
                    Some(notify) => IncomingEffect {
                        notify,
                        ..IncomingEffect::default()
                    },
                    // No automatic reconnect: it would only fetch the same messages again.
                    // Connecting by hand retries (ADR 0028).
                    None => self.mark_protocol_error(
                        key,
                        index,
                        "this Device sends messages this build cannot read; update it".into(),
                    ),
                }
            }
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
            } => {
                let connection = &mut self.connections[index];
                if connection.model.server_id != Some(server_id)
                    || connection.model.session_id != Some(session_id)
                {
                    return IncomingEffect::default();
                }
                if sequence != connection.model.sequence.saturating_add(1) {
                    if sequence > connection.model.sequence {
                        connection.subscribed = false;
                        connection.subscription_pending = false;
                        connection.request_snapshot();
                        return IncomingEffect {
                            notify: true,
                            ..IncomingEffect::default()
                        };
                    }
                    return IncomingEffect::default();
                }
                // A malformed layout must not advance the last validated model cursor.
                if !matches!(event, SessionEvent::LayoutChanged { .. }) {
                    self.connections[index].model.sequence = sequence;
                }
                let notify;
                let mut git_changed = false;
                match event {
                    SessionEvent::LayoutChanged {
                        snapshot,
                        zoomed_panes,
                    } => {
                        // The event is the new structure; apply it in place. No Bootstrap
                        // round trip, so the UI never enters the "not synchronized" state
                        // and terminal views are untouched.
                        let detached_before = self.detached_presentations(key);
                        let connection = &mut self.connections[index];
                        let layout_changed = match connection.apply_layout(snapshot, zoomed_panes) {
                            Ok(changed) => changed,
                            Err(error) => return self.mark_protocol_error(key, index, error),
                        };
                        // The connection compares only the Tab it shows itself; a Tab in a
                        // window of its own changes as much (ADR 0043).
                        connection.model.sequence = sequence;
                        let layout_changed =
                            layout_changed || self.detached_presentations(key) != detached_before;
                        self.prune_dock_cache(key, cx);
                        self.sync_sidebar_workspace_open(cx);
                        self.sync_task_worktree(cx);
                        return self.settle_layout(key, sequence, layout_changed);
                    }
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
                        // Someone (the CLI, an agent) asked every viewer to look here; the
                        // window drawing it comes forward among this Client's windows.
                        let changed = self.show_and_bring_forward(key, workspace_id, tab_id, cx);
                        return IncomingEffect {
                            rebuild: false,
                            rebuild_active: changed,
                            notify: true,
                        };
                    }
                    SessionEvent::TerminalExited { pane_id } => {
                        let model = &mut self.connections[index].model;
                        if model.terminals.contains_key(&pane_id) {
                            model.exited.insert(pane_id);
                            notify = true;
                        } else {
                            notify = self.connections[index].request_snapshot();
                        }
                    }
                    SessionEvent::AgentChanged { pane_id, agent } => {
                        // Terminal focus is None while the window is inactive, so a
                        // completion behind another window still shows as done.
                        let visible = self.terminal_input.focused == Some((key, pane_id));
                        let change = self.connections[index]
                            .model
                            .apply_agent(pane_id, agent.clone());
                        if agent.is_none() {
                            self.agent_left_task(key, pane_id);
                        }
                        if let Some(agent) = agent {
                            // A new process reopens the Workspace row; a repeat does not
                            // undo a manual collapse.
                            if change.started
                                && let Some(workspace_id) =
                                    self.connections[index].session().and_then(|session| {
                                        session
                                            .workspace_for_pane(pane_id)
                                            .map(|workspace| workspace.id())
                                    })
                            {
                                self.sidebar_workspace_open
                                    .entry((key, workspace_id))
                                    .or_insert_with(|| cx.new(|_| true))
                                    .update(cx, |open, cx| {
                                        *open = true;
                                        cx.notify();
                                    });
                            }
                            if !visible {
                                self.notify_agent_change(
                                    key,
                                    pane_id,
                                    change.previous.as_ref(),
                                    &agent,
                                    cx,
                                );
                            }
                        }
                        notify = true;
                    }
                    SessionEvent::WorkspaceGitChanged { workspace_id, git } => {
                        // `HEAD` moved in the repository Git History shows: it shows the new
                        // commits (ADR 0046, ADR 0073).
                        let head = git
                            .as_ref()
                            .and_then(|git| self.git_history_repository(key, workspace_id, git))
                            .and_then(|repository| repository.head.clone());
                        // Git Graph walks every ref: `HEAD` or its upstream moving asks again
                        // (ADR 0079).
                        let tips = |git: Option<&WorkspaceGitSnapshot>| {
                            git.and_then(|git| self.git_history_repository(key, workspace_id, git))
                                .map(|repository| (repository.head.clone(), repository.upstream))
                        };
                        let graph_moved = tips(
                            self.connections[index]
                                .model
                                .workspace_git
                                .get(&workspace_id),
                        ) != tips(git.as_ref());
                        let connection = &mut self.connections[index];
                        let head_moved =
                            connection
                                .resources
                                .logs
                                .get(&workspace_id)
                                .is_some_and(|log| {
                                    head.is_some_and(|head| {
                                        log.from.first() != head.commit.as_ref()
                                    })
                                });
                        if let Some(git) = git {
                            connection.model.workspace_git.insert(workspace_id, git);
                        } else {
                            connection.model.workspace_git.remove(&workspace_id);
                        }
                        // The working tree moved: every diff of it is stale.
                        self.forget_workspace_diffs(key, workspace_id);
                        if head_moved {
                            self.reload_git_history(key, workspace_id);
                        }
                        if graph_moved {
                            self.reload_git_graph(key, workspace_id);
                        }
                        git_changed = true;
                        notify = true;
                    }
                    SessionEvent::WorkspaceFilesChanged { workspace_id } => {
                        // Listings and previews keep showing while fresh ones are fetched.
                        self.refresh_workspace_files(key, workspace_id);
                        self.refresh_run_settings(key, workspace_id);
                        // A refresh the user asked for has landed; it refetches the shown
                        // diff too, which a scan that found no change would leave (ADR 0046).
                        if self
                            .right_sidebar
                            .refreshing
                            .remove(&(key, workspace_id))
                            .is_some()
                        {
                            self.forget_workspace_diffs(key, workspace_id);
                            git_changed = true;
                        }
                        notify = true;
                    }
                    SessionEvent::TerminalTitleChanged { pane_id, title } => {
                        // Reliable metadata can precede a new Pane's first visual frame.
                        let titles = &mut self.connections[index].model.terminal_titles;
                        match title {
                            Some(title) => {
                                titles.insert(pane_id, title);
                            }
                            None => {
                                titles.remove(&pane_id);
                            }
                        }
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
                        self.run_seen(key, pane_id, cx);
                        self.notify_command(key, pane_id, exit_code, duration_secs, cx);
                        notify = false;
                    }
                    SessionEvent::TerminalProgressChanged { pane_id, progress } => {
                        self.connections[index]
                            .model
                            .apply_progress(pane_id, progress);
                        notify = true;
                    }
                    SessionEvent::CommandRunningChanged { pane_id, running } => {
                        self.connections[index]
                            .model
                            .apply_command_running(pane_id, running);
                        if running {
                            self.run_seen(key, pane_id, cx);
                        } else {
                            self.run_stopping.remove(&(key, pane_id));
                        }
                        notify = true;
                    }
                    SessionEvent::TerminalAttentionChanged { pane_id, attention } => {
                        let focused = self.terminal_input.focused == Some((key, pane_id));
                        notify = if attention {
                            !focused && self.connections[index].model.attention.insert(pane_id)
                        } else {
                            self.connections[index].model.attention.remove(&pane_id)
                        };
                    }
                    SessionEvent::AgentUnseenChanged { pane_id, unseen } => {
                        let focused = self.terminal_input.focused == Some((key, pane_id));
                        notify = self.connections[index]
                            .model
                            .apply_agent_unseen(pane_id, unseen, focused);
                    }
                    SessionEvent::ServerSettingsChanged { settings } => {
                        self.connections[index].model.settings = settings;
                        self.sync_local_settings(key, cx);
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
            } => {
                let connection = &mut self.connections[index];
                if !connection.recover_rejected_subscription(server_id, session_id) {
                    return IncomingEffect::default();
                }
                tracing::warn!(
                    reason,
                    "the Server rejected the subscription; resynchronizing"
                );
                IncomingEffect {
                    notify: true,
                    ..IncomingEffect::default()
                }
            }
            ServerMessage::LayoutApplied {
                server_id,
                session_id,
                request_id,
                sequence,
                result,
            } => {
                if self.connections[index].model.server_id != Some(server_id)
                    || self.connections[index].model.session_id != Some(session_id)
                {
                    return IncomingEffect::default();
                }
                // What this Client asked for, it shows (ADR 0021); the structure already
                // arrived in the LayoutChanged event that precedes this reply.
                let session = self.connections[index].session();
                let added = matches!(
                    result,
                    LayoutResult::WorkspaceCreated { .. } | LayoutResult::WorkspaceOpened { .. }
                );
                let shown = match result {
                    LayoutResult::WorkspaceCreated {
                        workspace_id,
                        tab_id,
                        ..
                    } => Some((workspace_id, Some(tab_id))),
                    LayoutResult::WorkspaceOpened { workspace_id } => Some((workspace_id, None)),
                    LayoutResult::TabCreated { tab_id, .. }
                    | LayoutResult::ViewerShown { tab_id, .. } => session.and_then(|session| {
                        session
                            .workspaces()
                            .iter()
                            .find(|workspace| workspace.tab(tab_id).is_some())
                            .map(|workspace| (workspace.id(), Some(tab_id)))
                    }),
                    LayoutResult::PaneCreated { .. } | LayoutResult::Changed => None,
                };
                let view_changed = shown.is_some_and(|(workspace_id, tab_id)| {
                    self.show_view(key, workspace_id, tab_id)
                });
                // A Workspace this Client added shows in the sidebar too: its Device unfolds.
                let unfolded = added && self.sidebar_folded_devices.remove(&key);
                self.state_dirty |= unfolded;
                let view_changed = view_changed || unfolded;
                for (surface_key, surface) in &mut self.dock_surfaces {
                    if surface_key.connection_key == key
                        && surface.pending_projection_request == Some(request_id)
                    {
                        surface.pending_projection_applied_sequence = Some(sequence);
                    }
                }
                // The origin client gets the LayoutChanged event before this reply, so the
                // structure is usually already in; settle against it now rather than waiting
                // for a Bootstrap that no longer comes.
                let applied = self.connections[index].model.sequence;
                if applied >= sequence {
                    let mut effect = self.settle_layout(key, applied, false);
                    effect.rebuild_active |= view_changed;
                    return effect;
                }
                IncomingEffect {
                    rebuild_active: view_changed,
                    notify: view_changed,
                    ..IncomingEffect::default()
                }
            }
            ServerMessage::LayoutRejected {
                server_id,
                session_id,
                request_id,
                reason,
                kind,
            } => {
                if self.connections[index].model.server_id != Some(server_id)
                    || self.connections[index].model.session_id != Some(session_id)
                {
                    return IncomingEffect::default();
                }
                self.run_refused(key, request_id);
                // One refused request, not a state of the connection: a toast, unless a
                // removal's teardown failed, which offers to go on without it (ADR 0085).
                if !self.removal_refused(key, request_id, &reason, kind, cx) {
                    self.report_error(reason, cx);
                }
                let mut active_projection_rejected = false;
                for (surface_key, surface) in &mut self.dock_surfaces {
                    if surface_key.connection_key == key
                        && surface.pending_projection_request == Some(request_id)
                    {
                        surface.pending_projection_request = None;
                        surface.pending_projection_applied_sequence = None;
                        surface.projection = None;
                        active_projection_rejected |= self
                            .windows
                            .iter()
                            .any(|view| view.dock_surface == Some(*surface_key));
                    }
                }
                IncomingEffect {
                    rebuild: self.presents(key) && active_projection_rejected,
                    rebuild_active: false,
                    notify: true,
                }
            }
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
                // A refused or failed command; a pending restart or invite is not happening.
                self.connections[index].reconnect_deadline = None;
                self.connections[index].invite_requested = false;
                self.report_error(message, cx);
                IncomingEffect {
                    notify: true,
                    ..IncomingEffect::default()
                }
            }
            ServerMessage::ServerAdmin(response) => {
                let connection = &mut self.connections[index];
                connection.admin_error = None;
                match response {
                    ServerAdminResponse::Status {
                        listen,
                        p2p,
                        connected,
                        version,
                        uptime_secs,
                        workspaces,
                        tabs,
                        panes,
                        agents,
                        clients,
                        // The Ports page shows this Client's own; the count is for the CLI.
                        streams: _,
                        recent_errors,
                        running_listen,
                        running_p2p,
                        // The saved proxy arrives with every change as `ServerSettingsChanged`.
                        proxy: _,
                        running_proxy,
                    } => {
                        connection.listen = listen;
                        connection.p2p = p2p;
                        connection.running_listen = running_listen;
                        connection.running_p2p = running_p2p;
                        connection.running_proxy = Some(running_proxy);
                        // A connected device the list does not know has just paired: fetch
                        // the list for its name.
                        if connected.iter().any(|fingerprint| {
                            !connection
                                .clients
                                .iter()
                                .any(|client| client.fingerprint == *fingerprint)
                        }) {
                            connection.send(ClientMessage::ServerAdmin {
                                server_id: connection.model.server_id.unwrap_or(ServerId(0)),
                                command: ServerAdminCommand::Clients,
                            });
                        }
                        connection.connected_devices = connected;
                        connection.health = Some(ServerHealth {
                            version,
                            uptime_secs,
                            workspaces,
                            tabs,
                            panes,
                            agents,
                            clients,
                            recent_errors,
                        });
                    }
                    ServerAdminResponse::Clients { clients, connected } => {
                        // A device that was not listed while an invite showed paired with
                        // it: the card says so, and the invite is spent (ADR 0040).
                        if connection.invite.is_some()
                            && let Some(paired) = clients.iter().find(|client| {
                                !connection
                                    .clients
                                    .iter()
                                    .any(|known| known.fingerprint == client.fingerprint)
                            })
                        {
                            connection.just_paired = Some(paired.name.clone());
                            connection.invite = None;
                        }
                        connection.clients = clients;
                        connection.connected_devices = connected;
                    }
                    ServerAdminResponse::Invite {
                        tcp,
                        p2p,
                        expires_in_secs,
                        hosts,
                        code,
                        code_registered,
                    } => {
                        connection.invite = Some(ServerInvite::new(
                            tcp,
                            p2p,
                            expires_in_secs,
                            hosts,
                            code,
                            code_registered,
                        ));
                        connection.invite_requested = false;
                        connection.just_paired = None;
                    }
                    // The stored listen address changed: a pending invite still points at
                    // the old port, and none can be issued without a listener.
                    ServerAdminResponse::ListenSaved { listen } => {
                        connection.listen = listen;
                        connection.invite = None;
                    }
                    // Likewise: an invite's p2p link is only good while p2p is enabled.
                    ServerAdminResponse::P2pSaved { enabled } => {
                        connection.p2p = enabled;
                        connection.invite = None;
                    }
                    ServerAdminResponse::Revoked { .. } => {
                        connection.send(ClientMessage::ServerAdmin {
                            server_id: connection.model.server_id.unwrap_or(ServerId(0)),
                            command: ServerAdminCommand::Clients,
                        });
                    }
                }
                if let Some(settings) = &self.settings {
                    settings.update(cx, |_, cx| cx.notify());
                }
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
            } => {
                let resources = &mut self.connections[index].resources;
                // Git History's page, or else a Git Graph Pane's (ADR 0079).
                let notify = if resources
                    .pending_logs
                    .get(&workspace_id)
                    .is_some_and(|(pending, _)| *pending == request_id)
                {
                    resources.accept_log(workspace_id, request_id, result)
                } else {
                    resources.accept_graph_log(request_id, result).is_some()
                };
                IncomingEffect {
                    notify,
                    ..IncomingEffect::default()
                }
            }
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
            } => {
                let notify =
                    self.land_repository_settings(key, request_id, workspace_id, result, cx);
                self.follow_worktree_location(key, workspace_id);
                // A form opened from a worktree keys its settings by that Workspace, which a
                // save in Settings under the repository's own does not replace.
                if let Some(parent) = self
                    .new_worktree
                    .as_ref()
                    .map(|form| (form.borrow().key, form.borrow().parent))
                    .filter(|&(form_key, parent)| form_key == key && parent != workspace_id)
                    .map(|(_, parent)| parent)
                {
                    self.request_repository_settings(key, parent);
                }
                IncomingEffect {
                    notify,
                    ..IncomingEffect::default()
                }
            }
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
                if !self.apply_new_workspace_lookup(key, request_id, &result, cx)
                    && !self.apply_worktree_location_lookup(key, request_id, &result)
                {
                    self.apply_browsed_directory(key, request_id, result, cx);
                }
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
            ServerMessage::AgentResult { result } => {
                let connection = &mut self.connections[index];
                let request = connection.device_tasks.agent_requests.pop_front();
                match result {
                    Ok(AgentResponse::Available(installations)) => {
                        connection.device_tasks.agents_available(installations);
                    }
                    Err(error) if request == Some(super::tasks::AgentRequest::Available) => {
                        connection.device_tasks.available = Some(Vec::new());
                        self.report_error(error.message, cx);
                    }
                    // Installed from a Task's Start, which has no place for it but a toast.
                    Err(error) if request == Some(super::tasks::AgentRequest::InstallHooks) => {
                        self.report_error(
                            rust_i18n::t!("tasks.start.install_failed", error = error.message),
                            cx,
                        );
                    }
                    Ok(AgentResponse::Hooks(report)) => {
                        connection.hooks_error = None;
                        match connection
                            .hooks
                            .iter_mut()
                            .find(|known| known.agent == report.agent)
                        {
                            Some(known) => *known = report,
                            None => connection.hooks.push(report),
                        }
                    }
                    Ok(_) => return IncomingEffect::default(),
                    Err(error) => connection.hooks_error = Some(error.message),
                }
                // Settings is a view of its own; notifying this entity does not repaint it.
                if let Some(settings) = &self.settings {
                    settings.update(cx, |_, cx| cx.notify());
                }
                IncomingEffect {
                    notify: true,
                    ..IncomingEffect::default()
                }
            }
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
            ServerMessage::ServerStopping => {
                let connection = &mut self.connections[index];
                connection.stopping_runtime = connection.model.runtime_epoch;
                let effect = self.mark_disconnected(key, index, "Condr stopped".into());
                self.begin_reconnect(key, cx);
                effect
            }
            ServerMessage::Subscribed {
                server_id,
                session_id,
                sequence,
            } => {
                let connection = &mut self.connections[index];
                if !connection.subscription_pending {
                    return IncomingEffect::default();
                }
                connection.subscription_pending = false;
                if connection.model.server_id == Some(server_id)
                    && connection.model.session_id == Some(session_id)
                    && connection.model.sequence == sequence
                {
                    connection.subscribed = true;
                } else {
                    connection.subscribed = false;
                    tracing::warn!(
                        "subscription cursor did not match client state; resynchronizing"
                    );
                    connection.request_snapshot();
                }
                IncomingEffect {
                    notify: true,
                    ..IncomingEffect::default()
                }
            }
            ServerMessage::Pong { .. } => {
                self.connections[index].wake_probe = None;
                IncomingEffect::default()
            }
        }
    }
}
