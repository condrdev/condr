mod add_device;
mod dialogs;

pub(in crate::app) use add_device::AddDeviceDialog;
#[cfg(any(test, all(feature = "test-support", target_os = "macos")))]
pub(in crate::app) use add_device::AddDeviceWay;

#[cfg(test)]
pub(in crate::app) use dialogs::EditField;

use super::*;
use condr_core::AgentState;

pub(super) enum ConnectionInstallError {
    Unavailable(String),
    InvalidSession(String),
}

impl ConnectionInstallError {
    pub(super) fn into_message(self) -> String {
        match self {
            Self::Unavailable(message) | Self::InvalidSession(message) => message,
        }
    }
}

impl Condr {
    /// Asks the Server to restart and reconnects once it has stopped. The Server answers
    /// and says `ServerStopping`, or refuses; either way the Pair device page shows the
    /// outcome.
    pub(in crate::app) fn restart_server(&mut self, key: ConnectionKey, cx: &mut Context<Self>) {
        let Some(connection) = self.connection_mut(key) else {
            return;
        };
        connection.reconnect_deadline = Some(Instant::now() + RESTART_RECONNECT_TIMEOUT);
        self.server_admin(key, AdminRequest::RestartServer(()));
        cx.notify();
    }

    pub(in crate::app) fn set_keep_running_after_quit(
        &mut self,
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        if self.keep_running_after_quit != enabled {
            self.keep_running_after_quit = enabled;
            self.save_keep_running_after_quit(cx);
            cx.notify();
        }
    }

    /// This machine's Agents that are working or wait for their person.
    pub(super) fn local_agents_at_work(&self) -> usize {
        self.connections
            .iter()
            .filter(|connection| matches!(connection.endpoint, Endpoint::Local(_)))
            .flat_map(|connection| connection.model.agents().values())
            .filter(|agent| matches!(agent.state, AgentState::Working | AgentState::Blocked))
            .count()
    }

    /// The Agents at work that quitting stops, which it asks about.
    pub(super) fn agents_quitting_interrupts(&self) -> usize {
        if self.keep_running_after_quit {
            0
        } else {
            self.local_agents_at_work()
        }
    }

    /// Stops this machine's Server, whoever started it, unless Settings keeps it running
    /// (ADR 0111). Waits up to two seconds for it to agree; it shuts down on its own.
    pub(super) fn stop_server_before_quit(&self) {
        if self.keep_running_after_quit {
            return;
        }
        let Some(endpoint) = self
            .connections
            .iter()
            .map(|connection| &connection.endpoint)
            .find(|endpoint| matches!(endpoint, Endpoint::Local(_)))
            .cloned()
        else {
            return;
        };
        let (answer, answered) = std::sync::mpsc::channel();
        thread::spawn(move || answer.send(condr_host::stop_server(&endpoint)));
        match answered.recv_timeout(Duration::from_secs(2)) {
            Ok(Ok(())) => {}
            Ok(Err(error)) => tracing::warn!("the Server was not stopped on quit: {error}"),
            Err(_) => tracing::warn!("the Server did not answer the stop on quit"),
        }
    }

    pub(super) fn clear_restart(&mut self, key: ConnectionKey) {
        if let Some(connection) = self.connection_mut(key) {
            connection.reconnect_deadline = None;
        }
    }

    /// The connection ended without this Client asking: the Server restarted, crashed or
    /// the link dropped. Keep trying for a while before leaving the error to the user.
    pub(super) fn begin_reconnect(&mut self, key: ConnectionKey, cx: &mut Context<Self>) {
        if let Some(connection) = self.connection_mut(key)
            && connection.reconnect_deadline.is_none()
        {
            connection.reconnect_deadline = Some(Instant::now() + RESTART_RECONNECT_TIMEOUT);
        }
        self.schedule_reconnect(key, cx);
        // The banner waits out the grace; nothing else would repaint when it ends.
        cx.spawn(async move |owner, cx| {
            cx.background_executor().timer(RECONNECT_GRACE).await;
            let _ = owner.update(cx, |_, cx| cx.notify());
        })
        .detach();
    }

    /// The user asked for this device: connect now and show it.
    pub(super) fn connect_server(
        &mut self,
        key: ConnectionKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_auto_connect(key, true, cx);
        if self.start_connect(key) {
            self.refresh_target_pane(self.input_connection());
            self.rebuild_dock(window, cx);
        }
        cx.notify();
    }

    /// The user's Connect and Disconnect decide whether the next launch connects the
    /// Device too; this machine's Device is not saved and always connects.
    pub(super) fn set_auto_connect(
        &mut self,
        key: ConnectionKey,
        auto_connect: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(connection) = self.connection_mut(key) else {
            return;
        };
        if connection.auto_connect != auto_connect {
            connection.auto_connect = auto_connect;
            self.save_servers(cx);
        }
    }

    /// While a reconnect deadline stands, retry until the device is back or the deadline
    /// passes, then leave the last error showing.
    pub(super) fn schedule_reconnect(&mut self, key: ConnectionKey, cx: &mut Context<Self>) {
        let Some(deadline) = self
            .connection(key)
            .and_then(|connection| connection.reconnect_deadline)
        else {
            return;
        };
        if Instant::now() >= deadline {
            self.clear_restart(key);
            return;
        }
        let window = self.main_window();
        cx.spawn(async move |owner, cx| {
            cx.background_executor()
                .timer(RESTART_RECONNECT_DELAY)
                .await;
            let _ = cx.update_window(window, |_, window, cx| {
                let _ = owner.update(cx, |this, cx| {
                    let reconnect = this.connection(key).is_some_and(|connection| {
                        connection.reconnect_deadline.is_some()
                            && connection.status == ConnectionStatus::Disconnected
                    });
                    if reconnect && this.start_connect(key) {
                        this.refresh_target_pane(key);
                        this.rebuild_dock(window, cx);
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }

    /// After the machine sleeps, a connection whose device went away still looks up
    /// until TCP keepalive or SSH gives up, up to a minute on. A Ping each connection
    /// leaves unanswered for `WAKE_PROBE_TIMEOUT` ends it now, and the reconnect follows.
    pub(super) fn probe_connections(&mut self, cx: &mut Context<Self>) {
        let sent_at = Instant::now();
        for connection in &mut self.connections {
            if connection.status != ConnectionStatus::Connected {
                continue;
            }
            let Some(server_id) = connection.model.server_id() else {
                continue;
            };
            if connection.outbox.send(ClientMessage::Ping {
                server_id,
                nonce: 0,
            }) {
                connection.wake_probe = Some(sent_at);
            }
        }
        let window = self.main_window();
        cx.spawn(async move |owner, cx| {
            cx.background_executor().timer(WAKE_PROBE_TIMEOUT).await;
            let _ = cx.update_window(window, |_, window, cx| {
                let _ = owner.update(cx, |this, cx| {
                    let mut rebuild = false;
                    for index in 0..this.connections.len() {
                        if this.connections[index].wake_probe != Some(sent_at) {
                            continue;
                        }
                        let key = this.connections[index].key;
                        let effect = this.mark_disconnected(
                            key,
                            index,
                            "the device stopped answering".into(),
                        );
                        rebuild |= effect.rebuild;
                        this.begin_reconnect(key, cx);
                    }
                    if rebuild {
                        this.rebuild_dock(window, cx);
                    }
                    cx.notify();
                });
            });
        })
        .detach();
    }

    pub(super) fn install_connection(
        connection: &mut ServerConnection,
        result: Result<ClientConnection, String>,
        window: &Window,
        cx: &Context<Self>,
    ) -> Result<BootstrapApplication, ConnectionInstallError> {
        let client = result.map_err(ConnectionInstallError::Unavailable)?;
        let bootstrap = client.bootstrap().unwrap().clone();
        if connection.stopping_runtime == Some(bootstrap.runtime_epoch) {
            return Err(ConnectionInstallError::Unavailable("Condr stopped".into()));
        }
        let server_id = bootstrap.server_id;
        let session_id = bootstrap.session_id;
        // Nothing from before carries over; what the Bootstrap brings, bells among it, does.
        connection.connection_closed();
        let application = connection
            .apply_bootstrap(bootstrap)
            .map_err(ConnectionInstallError::InvalidSession)?;
        connection.device_name = client.server_device_name().to_owned();
        if connection.server_build.as_deref() != Some(client.server_build()) {
            connection.server_build = Some(client.server_build().to_owned());
            connection.build_notice_dismissed = false;
        }
        connection.chats.supported = client.has_chats();
        connection.groups.supported = client.has_groups();
        connection.cancellation = client.cancellation();
        let io = ClientIo::start(
            client,
            connection.key,
            connection.connect_generation,
            server_id,
            session_id,
            window,
            cx,
        )
        .map_err(|error| ConnectionInstallError::Unavailable(error.to_string()))?;
        connection.attach(io);
        Ok(application)
    }

    pub(super) fn connection(&self, key: ConnectionKey) -> Option<&ServerConnection> {
        self.connections
            .iter()
            .find(|connection| connection.key == key)
    }

    pub(super) fn connection_mut(&mut self, key: ConnectionKey) -> Option<&mut ServerConnection> {
        self.connections
            .iter_mut()
            .find(|connection| connection.key == key)
    }

    /// This Client's view of `key`'s Workspace `workspace_id`, once the sync has given it one.
    pub(super) fn workspace_view(
        &self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
    ) -> Option<&WorkspaceView> {
        self.connection(key)?.workspace_views.get(&workspace_id)
    }

    pub(super) fn workspace_view_mut(
        &mut self,
        key: ConnectionKey,
        workspace_id: WorkspaceId,
    ) -> Option<&mut WorkspaceView> {
        self.connection_mut(key)?
            .workspace_views
            .get_mut(&workspace_id)
    }

    pub(super) fn active_connection(&self) -> Option<&ServerConnection> {
        self.connection(self.active_connection)
    }

    /// The Session the active window's actions apply to.
    #[cfg(test)]
    pub(super) fn active_session(&self) -> Option<&Session> {
        self.connection(self.input_connection())?.session()
    }

    pub(crate) fn terminal(
        &self,
        connection_key: ConnectionKey,
        pane_id: PaneId,
    ) -> Option<&ClientTerminal> {
        self.connection(connection_key)?
            .model
            .terminals()
            .get(&pane_id)
    }

    pub(super) fn start_connect(&mut self, key: ConnectionKey) -> bool {
        if self
            .connection(key)
            .is_none_or(|connection| connection.status == ConnectionStatus::Connecting)
        {
            return self.drop_pending_layouts(key);
        }
        let needs_active_rebuild = self.device_closed(key);
        let Some(connection) = self.connection_mut(key) else {
            return needs_active_rebuild;
        };
        connection.cancellation.cancel();
        // Forwards wait for the new connection; running transfers fail with the Stream
        // connection (ADR 0061).
        connection.forwards.terminal_connected(false);
        connection.detach();
        connection.connect_generation = connection.connect_generation.wrapping_add(1);
        let generation = connection.connect_generation;
        connection.status = ConnectionStatus::Connecting;
        connection.error = None;
        let endpoint = connection.endpoint.clone();
        let cancellation = ConnectionCancellation::default();
        connection.cancellation = cancellation.clone();
        let sender = self.connect_results_tx.clone();
        thread::spawn(move || {
            let refusal = std::cell::Cell::new(None);
            let (connected_endpoint, result) = connect_to_server(endpoint, cancellation, &refusal);
            let _ = sender.send_blocking(ConnectionResult {
                refusal: refusal.into_inner(),
                key,
                generation,
                endpoint: connected_endpoint,
                result,
            });
        });
        needs_active_rebuild
    }

    pub(super) fn disconnect_server(&mut self, key: ConnectionKey) -> bool {
        let dropped = self.device_closed(key);
        let Some(connection) = self.connection_mut(key) else {
            return dropped;
        };
        connection.cancellation.cancel();
        // Disconnect and Remove end the Device's forwards; nothing restores them (ADR 0061).
        connection.forwards.end();
        connection.detach();
        connection.connect_generation = connection.connect_generation.wrapping_add(1);
        connection.status = ConnectionStatus::Disconnected;
        connection.error = None;
        // The user chose this: no timer is running to reach the deadline, so an old
        // restart or reconnect must not keep reporting itself.
        connection.reconnect_deadline = None;
        dropped
    }

    /// The connection to `key` ended, dropped, closed by hand or replaced by a new attempt:
    /// nothing it waited on is answered. The one list of what each feature drops with a
    /// Device's connection. Says whether a drawn Dock showed a dragged layout it dropped.
    pub(super) fn device_closed(&mut self, key: ConnectionKey) -> bool {
        if let Some(connection) = self.connection_mut(key) {
            connection.connection_closed();
        }
        let dropped = self.drop_pending_layouts(key);
        clear_pending_sizes_for_bootstrap(&mut self.pending_sizes, key);
        self.forget_file_saves(key);
        self.forget_repository_saves(key);
        self.start_lost(key);
        dropped
    }

    /// The Device `key` is gone from this Client, its connection already closed: what each
    /// feature kept of it goes too.
    fn device_removed(&mut self, key: ConnectionKey, cx: &mut Context<Self>) {
        self.forget_experts_device(key);
        self.forget_chats(key);
        self.clear_connection_gui_state(key, cx);
    }

    pub(super) fn remove_server(
        &mut self,
        key: ConnectionKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(error) = self.servers_error.clone() {
            self.report_error(error, cx);
            return;
        }
        let released_presentation = self.disconnect_server(key);
        let Some(index) = self
            .connections
            .iter()
            .position(|connection| connection.key == key)
        else {
            return;
        };
        let was_active = self.active_connection == key;
        // Its windows go with it (ADR 0043).
        let windows: Vec<_> = self
            .windows
            .iter()
            .filter(|view| view.scope.connection() == Some(key))
            .map(|view| view.handle)
            .collect();
        self.close_windows(&windows, cx);
        self.connections.remove(index);
        self.save_servers(cx);
        self.device_removed(key, cx);
        if was_active {
            self.active_connection = self
                .connections
                .get(index)
                .or_else(|| self.connections.last())
                .map_or(0, |connection| connection.key);
            self.refresh_target_pane(self.input_connection());
            self.rebuild_dock(window, cx);
        } else if released_presentation {
            self.refresh_target_pane(self.input_connection());
            self.rebuild_dock(window, cx);
        }
        cx.notify();
    }

    /// A Device still named by its address takes the name its Server reports (ADR 0040),
    /// unless another Device already goes by it; Edit can rename it from there.
    fn take_reported_name(&mut self, key: ConnectionKey) -> bool {
        let reported = match self.connection(key) {
            Some(connection)
                if ServerConnection::default_label(&connection.endpoint).as_deref()
                    == Some(connection.label.as_str()) =>
            {
                connection.device_name.trim().to_owned()
            }
            _ => return false,
        };
        if reported.is_empty() || self.connections.iter().any(|other| other.label == reported) {
            return false;
        }
        match self.connection_mut(key) {
            Some(connection) => {
                connection.label = reported;
                true
            }
            None => false,
        }
    }

    pub(super) fn handle_connection_result(
        &mut self,
        result: ConnectionResult,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ConnectionResult {
            key,
            generation,
            endpoint,
            result,
            refusal,
        } = result;
        if !self.connection(key).is_some_and(|connection| {
            connection.status == ConnectionStatus::Connecting
                && connection.connect_generation == generation
        }) {
            return;
        }
        let mut paired = false;
        let first_bootstrap = self
            .connection(key)
            .is_some_and(|connection| connection.model.server_id().is_none());
        let application = if let Some(connection) = self.connection_mut(key) {
            connection.endpoint = endpoint;
            connection.refusal = refusal;
            match Self::install_connection(connection, result, window, cx) {
                Ok(application) => {
                    // The Server accepted the invite and recorded this device; from now on
                    // the device key alone is the credential.
                    let invite = match &mut connection.endpoint {
                        Endpoint::Tcp(tcp) => tcp.invite.take(),
                        Endpoint::P2p(p2p) => p2p.invite.take(),
                        Endpoint::Local(_) | Endpoint::Ssh(_) => None,
                    };
                    if invite.is_some() {
                        paired = true;
                    }
                    Some(application)
                }
                Err(error) => {
                    connection.status = ConnectionStatus::Disconnected;
                    if matches!(error, ConnectionInstallError::InvalidSession(_)) {
                        connection.reconnect_deadline = None;
                    }
                    connection.error = Some(error.into_message());
                    None
                }
            }
        } else {
            None
        };
        let renamed = application.is_some() && self.take_reported_name(key);
        if paired || renamed {
            self.save_servers(cx);
        }
        if application.is_some() {
            self.clear_restart(key);
        } else {
            self.schedule_reconnect(key, cx);
        }
        if let Some(application) = application {
            // The usual way a Server first bootstraps: the connect task, not the event loop.
            self.device_bootstrapped(key, application, first_bootstrap, true, cx);
            if self.presents(key) {
                self.rebuild_dock(window, cx);
            }
            if self
                .connection(key)
                .is_some_and(ServerConnection::offers_update_restart)
            {
                self.offer_update_restart(key, window, cx);
            }
        }
    }

    /// What follows a Bootstrap, from a new connection (`fresh_connection`) or on the one
    /// already open: the one place the GUI catches up with a Device's Session. Says whether
    /// the Dock needs rebuilding.
    pub(super) fn device_bootstrapped(
        &mut self,
        key: ConnectionKey,
        application: BootstrapApplication,
        first_bootstrap: bool,
        fresh_connection: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        // The Pane in front of the user is being looked at: its Done is seen.
        if let Some((focused_key, pane_id)) = self.terminal_input.focused
            && focused_key == key
        {
            self.mark_pane_seen(key, pane_id);
        }
        // The Server kept that it is unread, but not for whom: this Client's focus, reported
        // next, would read it (ADR 0118).
        if fresh_connection
            && let Some((kept_key, pane_id)) = self.terminal_input.kept_unread
            && kept_key == key
        {
            let unread = self
                .connection(key)
                .is_some_and(|connection| connection.model.agent_unseen().contains(&pane_id));
            self.terminal_input.kept_unread = None;
            if unread {
                self.mark_agent_unread(key, pane_id);
            }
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
        // A Server that started again has the same Chats, whose drafts and place stay.
        if application.other_server {
            self.forget_chats(key);
        } else {
            self.prune_chats(key);
        }
        // Answers to saves sent before the Bootstrap went with the caches it replaced.
        self.forget_repository_saves(key);
        self.sync_local_settings(key, cx);
        self.conversations_reconnected(key, cx);
        // A recovery Bootstrap from the same Server keeps the colours this Client sent;
        // repeating them would take them back from another desktop.
        if fresh_connection || application.authority_changed {
            self.send_terminal_colors(Some(key), cx);
        }
        self.sync_workspace_views();
        if first_bootstrap {
            // Now that the Session is known, the state file's memory of it applies (ADR
            // 0023).
            self.restore_server_state(key, cx);
        }
        self.decide_first_run(key, cx);
        if fresh_connection || application.recovery {
            // Layout responses may have been lost with the connection or to writer lag;
            // this Bootstrap is the authoritative layout, so nothing stays pending against
            // it.
            _ = self.drop_pending_layouts(key);
        }
        let Some(connection) = self.connection_mut(key) else {
            return false;
        };
        connection.bootstrapped(application.recovery);
        let bootstrap_sequence = connection.model.sequence();
        let settled = self.settle_pending_layouts(key, bootstrap_sequence);
        let target_before_refresh = self.terminal_input.target;
        // A new connection, a new authority and a dropped subscription subscribe again; one
        // still up stays.
        if let Some(connection) = self.connection_mut(key) {
            connection.subscribe();
        }
        if matches!(&self.experts.form, Some(form) if form.key == key) {
            self.ask_role_offers();
        }
        self.refresh_target_pane(key);
        self.fetch_terminal_images(key, cx);
        self.tasks_bootstrapped(key, cx);
        let target_changed = self.terminal_input.target != target_before_refresh;
        application.rebuild || application.recovery || settled || target_changed || first_bootstrap
    }

    /// A Bootstrap on the open connection; one the model cannot take ends it.
    pub(super) fn bootstrap_received(
        &mut self,
        key: ConnectionKey,
        index: usize,
        bootstrap: SessionBootstrap,
        cx: &mut Context<Self>,
    ) -> IncomingEffect {
        let first_bootstrap = self.connections[index].model.server_id().is_none();
        let application = match self.connections[index].apply_bootstrap(bootstrap) {
            Ok(application) => application,
            // Retrying would fetch the same invalid model; reconnect by hand.
            Err(error) => return self.mark_protocol_error(key, index, error),
        };
        IncomingEffect {
            rebuild: self.device_bootstrapped(key, application, first_bootstrap, false, cx),
            rebuild_active: false,
            notify: true,
        }
    }

    /// A message from a newer protocol (ADR 0028); a second in a row ends the connection.
    pub(super) fn unknown_received(
        &mut self,
        key: ConnectionKey,
        index: usize,
        unknown: UnknownMessage,
    ) -> IncomingEffect {
        let connection = &mut self.connections[index];
        match connection
            .model
            .receive_unknown(unknown, Instant::now(), |message| {
                connection.outbox.send(message)
            }) {
            Some(notify) => IncomingEffect {
                notify,
                ..IncomingEffect::default()
            },
            // No automatic reconnect: it would only fetch the same messages again.
            // Connecting by hand retries (ADR 0028).
            None => self.mark_protocol_error(key, index, condr_client::UNREADABLE.into()),
        }
    }

    /// The Server said it stops: the runtime that said so is remembered, since it keeps
    /// accepting until it exits, and the connection retries.
    pub(super) fn server_stopping(
        &mut self,
        key: ConnectionKey,
        index: usize,
        cx: &mut Context<Self>,
    ) -> IncomingEffect {
        let connection = &mut self.connections[index];
        connection.stopping_runtime = connection.model.runtime_epoch();
        self.connection_lost(key, index, "Condr stopped".into(), cx)
    }

    /// The connection ended; it retries.
    pub(super) fn connection_lost(
        &mut self,
        key: ConnectionKey,
        index: usize,
        error: String,
        cx: &mut Context<Self>,
    ) -> IncomingEffect {
        let effect = self.mark_disconnected(key, index, error);
        self.begin_reconnect(key, cx);
        effect
    }

    /// A protocol failure cannot recover by fetching the same state again. Also cancel
    /// any reconnect timer already scheduled before this message arrived.
    pub(super) fn mark_protocol_error(
        &mut self,
        key: ConnectionKey,
        index: usize,
        message: String,
    ) -> IncomingEffect {
        self.connections[index].reconnect_deadline = None;
        self.mark_disconnected(key, index, message)
    }

    pub(super) fn mark_disconnected(
        &mut self,
        key: ConnectionKey,
        index: usize,
        message: String,
    ) -> IncomingEffect {
        let connection = &mut self.connections[index];
        // Retire all remaining messages in the reader/writer batch, including a
        // Bootstrap already decoded when the writer reported its failure.
        connection.connect_generation = connection.connect_generation.wrapping_add(1);
        connection.status = ConnectionStatus::Disconnected;
        connection.forwards.terminal_connected(false);
        connection.error = Some(message);
        connection.disconnected_at = Some(Instant::now());
        connection.cancellation.cancel();
        connection.end_transport();
        let dropped = self.device_closed(key);
        IncomingEffect {
            rebuild: self.presents(key) && dropped,
            rebuild_active: false,
            notify: true,
        }
    }
}
