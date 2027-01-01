use super::*;
use crate::widgets::device_menu::ScopeRow;
use rust_i18n::t;

pub(super) struct ConnectionResult {
    pub(super) key: ConnectionKey,
    pub(super) generation: u64,
    pub(super) endpoint: Endpoint,
    pub(super) result: Result<ClientConnection, String>,
    /// Set when the Server read this Client's `Hello` and closed the connection.
    pub(super) refusal: Option<condr_core::protocol::Refusal>,
}

/// This Client's view of one Workspace (ADR 0021): the Tab it shows and how the sidebars
/// show it. Remembered whole in the GUI state file (ADR 0023).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct WorkspaceView {
    pub(super) tab: Option<TabId>,
    /// Unfolded in the left sidebar.
    pub(super) sidebar_open: bool,
    /// The right sidebar is open, and which view it shows when the person chose one.
    pub(super) right_sidebar_open: bool,
    pub(super) right_sidebar_view: Option<super::right_sidebar::RightSidebarView>,
    /// Changes compare against the base rather than `HEAD` (ADR 0034).
    pub(super) against_base: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ConnectionStatus {
    Connecting,
    Connected,
    Disconnected,
}

pub(super) struct ServerConnection {
    pub(super) key: ConnectionKey,
    pub(super) label: String,
    pub(super) endpoint: Endpoint,
    pub(super) status: ConnectionStatus,
    /// Whether the GUI connects this Device at launch: Disconnect turns it off and
    /// Connect back on, and `[[client.servers]]` keeps it (ADR 0020).
    pub(super) auto_connect: bool,
    /// This Device's forwards and their Stream connection (ADR 0061).
    pub(super) forwards: super::ports::DeviceForwards,
    /// This Client's downloads and uploads to this Device (ADR 0061).
    pub(super) transfers: Vec<super::transfers::Transfer>,
    /// Terminal images being fetched from this Device (ADR 0065).
    pub(super) image_fetches: usize,
    /// The Server's build identity from its last `Welcome` (ADR 0027).
    pub(super) server_build: Option<String>,
    /// The machine's name the Server gave in `Welcome` (ADR 0040); empty until it
    /// connects, or from a Server that predates it.
    pub(super) device_name: String,
    /// The person closed the "different build" mark for the current `server_build`.
    pub(super) build_notice_dismissed: bool,
    /// This window already asked whether to restart a stale local Server; asked once.
    pub(super) update_restart_offered: bool,
    /// The Session, terminals and Agents this connection holds (ADR 0039).
    pub(super) model: SessionModel,
    /// The Server process that said `ServerStopping`. It keeps accepting until it exits,
    /// so a reconnect can reach it again; its Bootstrap is refused.
    pub(super) stopping_runtime: Option<RuntimeEpoch>,
    /// This Client's own view of the Session (ADR 0021): the Workspace it shows, whether
    /// the Device is folded in the left sidebar, and how it shows each Workspace. Never
    /// sent to the Server; remembered in the GUI state file (ADR 0023). A choice that no
    /// longer exists falls back to the first Workspace or Tab; `reconcile_view` moves it to
    /// a neighbour first.
    pub(super) view_workspace: Option<WorkspaceId>,
    pub(super) folded: bool,
    /// One per Workspace of the Session, kept so on every structure change.
    pub(super) workspace_views: HashMap<WorkspaceId, WorkspaceView>,
    /// The Workspaces given a view since `Condr::sync_workspace_views` last looked, which
    /// unfolds the one the active Device shows.
    pub(super) first_seen: Vec<WorkspaceId>,
    /// Panes with a clipboard image still on its way to the Server; the header says so.
    pub(super) pasting_images: HashSet<PaneId>,
    /// The copies copy on select asked for, by Call id, which say nothing once done.
    pub(super) quiet_copies: HashSet<u64>,
    /// The Workspaces' listings and files the Server answered with (`workspace_resources`).
    pub(super) files: DeviceFiles,
    /// Their diffs and the sides change marks compare with.
    pub(super) diffs: DeviceDiffs,
    /// Git History's and Git Graph's logs and the commits they unfold.
    pub(super) git_log: DeviceGitLog,
    /// What their repositories' settings declare, and the saves on their way.
    pub(super) repositories: DeviceRepositories,
    /// What its Run widgets wait on: ▶ not seen running yet, ■ sent once (ADR 0088).
    pub(super) runs: super::run::DeviceRuns,
    /// The split ratios this Client dragged, shown until the Server's structure has them.
    pub(super) pending_layouts: super::pending_layouts::PendingLayouts,
    /// The closes and focus moves not answered yet, by request id: one refused because its
    /// target has gone meanwhile is no error (`target_gone`).
    pub(super) targeted: HashMap<u64, LayoutCommand>,
    /// What the Device says about its Agent CLIs: their hooks, and which are on its PATH.
    pub(super) agents: super::agents::DeviceAgents,
    /// The new Workspaces that wait for a Chat (ADR 0115).
    pub(super) new_chats: super::new_chat::DeviceNewChats,
    /// The Panes this Client hands over between a terminal and a Chat (ADR 0115).
    pub(super) handovers: super::handover::DeviceHandovers,
    pub(super) switches: super::switch::DeviceSwitches,
    /// What this Client asked about the Device's Tasks and Agents, and what came back
    /// beyond the Session model (ADR 0068).
    pub(super) device_tasks: super::tasks::DeviceTasks,
    /// The `WatchTasks` Call that keeps the Session model's Tasks (ADR 0104); `None` before
    /// a Bootstrap or once the Server ended it, as one without the watch does.
    pub(super) tasks_watch: Option<u64>,
    /// What this Client asked about the Device's Teams (ADR 0082).
    pub(super) device_teams: super::teams::DeviceTeams,
    /// The Chats this Client watches there, and what it has sent them (ADR 0115).
    pub(super) chats: super::chat::DeviceChats,
    pub(super) groups: super::chat::DeviceGroups,
    /// The Device's own Condr as Settings shows it: listener, health, pairing.
    pub(super) admin: super::server_admin::DeviceAdmin,
    /// How this Client reaches the Device and how busy its machine is (ADR 0113).
    pub(super) details: super::device_details::DeviceDetails,
    /// Everything sent to the Server goes through here.
    pub(super) outbox: super::outbox::Outbox,
    /// Reads the Server's messages while the connection is up.
    incoming: Option<Task<()>>,
    pub(super) cancellation: ConnectionCancellation,
    pub(super) connect_generation: u64,
    /// Why the connection is not up: the connect attempt's or the disconnect's reason.
    /// Only that; a refused command is a toast.
    pub(super) error: Option<String>,
    /// The typed reason behind `error` when the Server refused the handshake.
    pub(super) refusal: Option<condr_core::protocol::Refusal>,
    /// Set while the GUI reconnects on its own, after a restart it asked for or a
    /// connection that ended without it; cleared on success or at the deadline.
    pub(super) reconnect_deadline: Option<Instant>,
    /// When an established connection last went down, for `RECONNECT_GRACE`.
    pub(super) disconnected_at: Option<Instant>,
    /// When the Ping sent after the machine woke left, until a Pong answers it.
    pub(super) wake_probe: Option<Instant>,
    /// The Layout commands sent; the request id counts reads too.
    #[cfg(feature = "test-support")]
    pub(super) layout_commands_sent: usize,
}

pub(super) struct BootstrapApplication {
    pub(super) rebuild: bool,
    /// A new authority or a rejected subscription: drop the dragged layouts waiting and
    /// the answers other features wait on.
    pub(super) recovery: bool,
    /// A different Server/runtime/Session: cached GUI state for the connection is stale.
    pub(super) authority_changed: bool,
    /// Not the Server this connection had before: its Panes are others, whatever their ids.
    pub(super) other_server: bool,
}

impl Drop for ServerConnection {
    fn drop(&mut self) {
        self.cancellation.cancel();
    }
}

impl ServerConnection {
    /// This Device's row in a Device menu, marked only once it is disconnected, as the
    /// sidebar marks it, not while it connects or reconnects (ADR 0094).
    pub(super) fn menu_row(&self) -> ScopeRow {
        ScopeRow::Device {
            local: self.endpoint.as_local_path().is_some(),
            disconnected: self.status == ConnectionStatus::Disconnected,
        }
    }

    /// One sentence when the Server is another build than this window, with the side to
    /// update when the versions say which is older; `None` when they match or it was
    /// dismissed.
    pub(super) fn build_notice(&self) -> Option<String> {
        if self.build_notice_dismissed {
            return None;
        }
        let server = self.server_build.as_deref()?;
        let this = condr_core::build_identity();
        let device = &self.label;
        if local_server_is_stale(&self.endpoint, this, server) {
            return Some(
                t!(
                    "devices.build_notice.stale",
                    device = device,
                    server = server,
                    this = this
                )
                .into_owned(),
            );
        }
        let notice = match condr_core::compare_builds(this, server) {
            condr_core::BuildComparison::Same => return None,
            condr_core::BuildComparison::OtherOlder => t!(
                "devices.build_notice.other_older",
                device = device,
                server = server,
                this = this
            ),
            condr_core::BuildComparison::OtherNewer => t!(
                "devices.build_notice.other_newer",
                device = device,
                server = server,
                this = this
            ),
            condr_core::BuildComparison::DifferentCommit => t!(
                "devices.build_notice.different_commit",
                device = device,
                server = server,
                this = this
            ),
        };
        Some(notice.into_owned())
    }

    /// Whether to ask, once, to restart this machine's Server into this window's build.
    pub(super) fn offers_update_restart(&self) -> bool {
        !self.update_restart_offered
            && self.server_build.as_deref().is_some_and(|server| {
                local_server_is_stale(&self.endpoint, condr_core::build_identity(), server)
            })
    }

    /// The name a remote Device goes by until its Server says its own or Edit renames
    /// it: its address, so it is recognizably provisional. SSH keeps its destination,
    /// which the person chose.
    pub(super) fn default_label(endpoint: &Endpoint) -> Option<String> {
        match endpoint {
            Endpoint::Tcp(tcp) => Some(tcp.authority()),
            Endpoint::P2p(p2p) => Some(format!("p2p {}", &p2p.device.to_string()[..8])),
            Endpoint::Local(_) | Endpoint::Ssh(_) => None,
        }
    }

    pub(super) fn new(key: ConnectionKey, label: String, endpoint: Endpoint) -> Self {
        Self {
            key,
            label,
            endpoint,
            status: ConnectionStatus::Disconnected,
            auto_connect: true,
            forwards: super::ports::DeviceForwards::default(),
            transfers: Vec::new(),
            image_fetches: 0,
            server_build: None,
            device_name: String::new(),
            build_notice_dismissed: false,
            update_restart_offered: false,
            model: SessionModel::default(),
            stopping_runtime: None,
            view_workspace: None,
            folded: false,
            workspace_views: HashMap::new(),
            first_seen: Vec::new(),
            pasting_images: HashSet::new(),
            quiet_copies: HashSet::new(),
            files: DeviceFiles::default(),
            diffs: DeviceDiffs::default(),
            git_log: DeviceGitLog::default(),
            repositories: DeviceRepositories::default(),
            runs: Default::default(),
            pending_layouts: Default::default(),
            targeted: HashMap::new(),
            agents: Default::default(),
            new_chats: Default::default(),
            handovers: Default::default(),
            switches: Default::default(),
            device_tasks: Default::default(),
            tasks_watch: None,
            device_teams: Default::default(),
            chats: Default::default(),
            groups: Default::default(),
            admin: Default::default(),
            details: Default::default(),
            reconnect_deadline: None,
            outbox: super::outbox::Outbox::default(),
            incoming: None,
            cancellation: ConnectionCancellation::default(),
            connect_generation: 0,
            error: None,
            refusal: None,
            disconnected_at: None,
            wake_probe: None,
            #[cfg(feature = "test-support")]
            layout_commands_sent: 0,
        }
    }

    pub(super) fn can_mutate(&self) -> bool {
        self.is_synchronized()
    }

    /// The transport closed or was replaced: nothing sent on it is answered any more, and
    /// what it asked the Server to keep, its subscription and watches, is asked anew. The
    /// one list of what each of the Device's features drops with its connection.
    pub(super) fn connection_closed(&mut self) {
        self.reset_sync_state();
        self.files.connection_closed();
        self.diffs.connection_closed();
        self.git_log.connection_closed();
        self.repositories.connection_closed();
        self.device_tasks.connection_closed();
        self.tasks_watch = None;
        self.device_teams.connection_closed();
        self.agents.connection_closed();
        self.new_chats.connection_closed();
        self.handovers.connection_closed();
        self.switches.connection_closed();
        self.chats.connection_closed();
        self.groups.connection_closed();
        // An answer lost with the connection never comes.
        self.admin.abandon_requests();
        self.details = Default::default();
    }

    /// A Bootstrap arrived on this connection: the one list of what each of the Device's
    /// features does with it. A recovery one, asked for after a gap, also drops the Task,
    /// Agent and Team answers in flight, which `tasks_bootstrapped` asks again; every one
    /// has the Tasks and the group chats on screen watched again, which resends each whole
    /// (ADR 0104, ADR 0120), and the Chats on screen, from where this Client stands (ADR 0115).
    pub(super) fn bootstrapped(&mut self, recovery: bool) {
        self.runs.bootstrapped();
        if let Some(id) = self.tasks_watch.take() {
            self.outbox.send(ClientMessage::Cancel { id });
        }
        self.tasks_watch = self
            .outbox
            .call(condr_core::protocol::TaskRequest::WatchTasks(()));
        if recovery {
            self.device_tasks.connection_closed();
            self.agents.connection_closed();
            self.device_teams.pending.clear();
        }
        if self.chats.supported {
            self.agents.ask_for_chats(&mut self.outbox);
        }
        self.chats.bootstrapped(&mut self.outbox);
        self.groups.bootstrapped(&mut self.outbox);
        if self.groups.supported {
            // For the menu that starts one.
            self.device_teams.list(&mut self.outbox);
        }
    }

    fn reset_sync_state(&mut self) {
        self.model.connection_closed();
        self.pasting_images.clear();
        self.quiet_copies.clear();
        self.targeted.clear();
        self.wake_probe = None;
    }

    /// Whether the answered `request_id` closed or focused something the Session no longer
    /// has: a second close sent before the first came back, or a Pane another Client closed.
    /// The Server's `LayoutChanged` saying so arrives before the refusal.
    pub(super) fn target_gone(&mut self, request_id: u64) -> bool {
        let Some(command) = self.targeted.remove(&request_id) else {
            return false;
        };
        self.session().is_some_and(|session| match command {
            LayoutCommand::FocusPane { pane_id } | LayoutCommand::ClosePane { pane_id } => {
                session.pane(pane_id).is_none()
            }
            LayoutCommand::CloseTab { tab_id } => session.tab(tab_id).is_none(),
            LayoutCommand::CloseWorkspace { workspace_id } => {
                session.workspace(workspace_id).is_none()
            }
            _ => false,
        })
    }

    pub(super) fn is_synchronized(&self) -> bool {
        self.status == ConnectionStatus::Connected && self.model.synchronized()
    }

    pub(super) fn session(&self) -> Option<&Session> {
        self.model.session()
    }

    /// The Session the window shows: kept while connected or retrying on its own, the
    /// frozen Panes then behind a veil. A device that gave up or was disconnected shows
    /// none, so its Workspaces leave the sidebar and its body is the disconnected page
    /// (ADR 0020); `session` still holds it for the reconnect to land where it was.
    pub(super) fn presented_session(&self) -> Option<&Session> {
        (self.status == ConnectionStatus::Connected || self.reconnect_deadline.is_some())
            .then_some(self.model.session())
            .flatten()
    }

    /// Carries this Client's view across a structure the model just replaced: each
    /// Workspace that went takes its view along, and each new one gets one.
    fn carry_view(&mut self, previous: Option<&Session>) {
        if let Some(before) = previous
            && let Some(after) = self.model.session().cloned()
        {
            self.reconcile_view(before, &after);
        }
        let Some(session) = self.model.session() else {
            return;
        };
        self.workspace_views
            .retain(|workspace_id, _| session.workspace(*workspace_id).is_some());
        for workspace in session.workspaces() {
            if let std::collections::hash_map::Entry::Vacant(view) =
                self.workspace_views.entry(workspace.id())
            {
                view.insert(WorkspaceView::default());
                self.first_seen.push(workspace.id());
            }
        }
    }

    /// Whether `pane`'s Chat has a conversation. Its Agent says so as it begins; the layout
    /// has it as of the last change of its own.
    pub(super) fn chat_begun(&self, pane: PaneId, chat: &condr_core::ChatContent) -> bool {
        match self.model.agents().get(&pane) {
            Some(agent) => agent.session_id.is_some(),
            None => chat.session_id.is_some(),
        }
    }

    /// Whether nobody has used `pane`'s Chat: it has no conversation, and no message on its
    /// way to begin one.
    pub(super) fn chat_unused(&self, pane: PaneId, chat: &condr_core::ChatContent) -> bool {
        let at_work = (self.model.agents().get(&pane))
            .is_some_and(|agent| agent.state == condr_core::AgentState::Working);
        !at_work && !self.chat_begun(pane, chat)
    }

    /// What a Pane is called: the title its program or its conversation has, else its
    /// agent's name.
    pub(super) fn pane_title(&self, pane_id: PaneId) -> Option<String> {
        self.model.pane_title(pane_id).or_else(|| {
            let chat = self.session()?.pane(pane_id)?.chat()?;
            Some(chat.agent.label().to_owned())
        })
    }

    /// The Workspace this Client shows: its choice while that exists, else the first.
    pub(super) fn viewed_workspace_id(&self, session: &Session) -> Option<WorkspaceId> {
        self.view_workspace
            .filter(|id| session.workspace(*id).is_some())
            .or_else(|| session.workspaces().first().map(Workspace::id))
    }

    /// The Tab this Client shows in `workspace_id`: its choice while that exists, else the
    /// first.
    pub(super) fn viewed_tab_id(
        &self,
        session: &Session,
        workspace_id: WorkspaceId,
    ) -> Option<TabId> {
        let workspace = session.workspace(workspace_id)?;
        self.workspace_views
            .get(&workspace_id)
            .and_then(|view| view.tab)
            .filter(|id| workspace.tab(*id).is_some())
            .or_else(|| workspace.tabs().first().map(Tab::id))
    }

    pub(super) fn viewed(&self, session: &Session) -> Option<(WorkspaceId, TabId)> {
        let workspace_id = self.viewed_workspace_id(session)?;
        Some((workspace_id, self.viewed_tab_id(session, workspace_id)?))
    }

    /// Shows `workspace_id`, and `tab_id` in it when given; an unknown id is ignored.
    /// Returns whether the view changed.
    pub(super) fn set_view(&mut self, workspace_id: WorkspaceId, tab_id: Option<TabId>) -> bool {
        let Some(session) = self.model.session() else {
            return false;
        };
        let before = self.viewed(session);
        if session.workspace(workspace_id).is_none() {
            return false;
        }
        self.view_workspace = Some(workspace_id);
        if let Some(tab_id) = tab_id
            && session
                .workspace(workspace_id)
                .is_some_and(|workspace| workspace.tab(tab_id).is_some())
            && let Some(view) = self.workspace_views.get_mut(&workspace_id)
        {
            view.tab = Some(tab_id);
        }
        self.viewed(session) != before
    }

    /// The structure changed: a shown Workspace or Tab that closed gives way to the one
    /// that took its place, else the last, as browser tabs do; other choices stay.
    pub(super) fn reconcile_view(&mut self, before: &Session, after: &Session) {
        if let Some(workspace_id) = self.view_workspace
            && after.workspace(workspace_id).is_none()
        {
            self.view_workspace = before
                .workspaces()
                .iter()
                .position(|workspace| workspace.id() == workspace_id)
                .and_then(|ix| after.workspaces().get(ix).or(after.workspaces().last()))
                .map(Workspace::id);
        }
        for (workspace_id, tab_id) in self
            .workspace_views
            .iter_mut()
            .filter_map(|(workspace_id, view)| Some((workspace_id, view.tab.as_mut()?)))
        {
            let Some(workspace) = after.workspace(*workspace_id) else {
                continue;
            };
            if workspace.tab(*tab_id).is_some() {
                continue;
            }
            if let Some(next) = before
                .workspace(*workspace_id)
                .and_then(|old| old.tabs().iter().position(|tab| tab.id() == *tab_id))
                .and_then(|ix| workspace.tabs().get(ix).or(workspace.tabs().last()))
            {
                *tab_id = next.id();
            }
        }
    }

    pub(super) fn apply_bootstrap(
        &mut self,
        bootstrap: SessionBootstrap,
    ) -> Result<BootstrapApplication, String> {
        let previous_layout = self.viewed_layout();
        let known = self.model.server_id();
        // Validated before any identity, cursor, terminal or view state changes.
        let change = self.model.apply_bootstrap(bootstrap)?;
        if let (Some(server_id), Some(session_id)) =
            (self.model.server_id(), self.model.session_id())
        {
            self.outbox.address(server_id, session_id);
        }
        self.carry_view(change.previous.as_ref());
        // Every answer about the Workspaces goes with the structure it was about; what shows
        // one asks again, the views this Client restores among them.
        self.files.bootstrapped();
        self.diffs.bootstrapped();
        self.git_log.bootstrapped();
        self.repositories.bootstrapped();
        self.status = ConnectionStatus::Connected;
        self.forwards.terminal_connected(true);
        self.error = None;
        self.disconnected_at = None;
        Ok(BootstrapApplication {
            rebuild: previous_layout != self.viewed_layout(),
            recovery: change.recovery,
            authority_changed: change.authority_changed,
            other_server: known.is_some() && known != self.model.server_id(),
        })
    }

    /// Applies the Session event after the cursor, carrying this Client's view across a
    /// structure it replaces. `in_front` is the Pane in front of the person on this
    /// Device.
    pub(super) fn apply_event(
        &mut self,
        next: NextEvent,
        in_front: Option<PaneId>,
    ) -> Result<AppliedEvent, String> {
        let applied = self
            .model
            .apply_event(next, in_front, |message| self.outbox.send(message))?;
        if let AppliedEvent::Layout { previous } = &applied {
            self.carry_view(previous.as_ref());
        }
        Ok(applied)
    }

    /// Applies `event` as if the Server had sent it, without moving the cursor, so the
    /// Server's own events still follow it.
    #[cfg(any(test, all(feature = "test-support", target_os = "macos")))]
    pub(super) fn put_event(&mut self, event: SessionEvent) -> Result<AppliedEvent, String> {
        let applied = self.model.put_event(event, None)?;
        if let AppliedEvent::Layout { previous } = &applied {
            self.carry_view(previous.as_ref());
        }
        Ok(applied)
    }

    /// What this connection shows of the structure: the Dock's layout and the viewers. A
    /// retarget changes the viewers and nothing the Dock's layout has.
    pub(super) fn shown(&self) -> (Option<PaneLayout>, Vec<(PaneId, Option<Viewer>)>) {
        (self.viewed_layout(), self.presented_viewer())
    }

    /// The viewer Panes of the Tab this Client shows, and what each shows (ADR 0078). A
    /// retarget changes them and nothing the Dock's layout has.
    pub(super) fn presented_viewer(&self) -> Vec<(PaneId, Option<Viewer>)> {
        let Some(session) = self.session() else {
            return Vec::new();
        };
        self.viewed(session)
            .and_then(|(_, tab_id)| session.tab(tab_id))
            .map(tab_viewers)
            .unwrap_or_default()
    }

    /// The Server's layout of the Tab this Client shows, or the Pane it shows zoomed.
    pub(super) fn viewed_layout(&self) -> Option<PaneLayout> {
        let session = self.session()?;
        let (_, tab_id) = self.viewed(session)?;
        let tab = session.tab(tab_id)?;
        self.zoomed_pane(tab)
            .map(PaneLayout::Pane)
            .or_else(|| tab.layout().cloned())
    }

    /// The Pane of `tab` this Client shows zoomed, if any.
    pub(super) fn zoomed_pane(&self, tab: &Tab) -> Option<PaneId> {
        self.model
            .zoomed_panes()
            .iter()
            .copied()
            .find(|pane_id| tab.panes().iter().any(|pane| pane.id() == *pane_id))
    }

    /// The connection is up on `io`: the Outbox sends on it and its messages come in. The
    /// incoming task owns disconnect delivery, including when its writer has already
    /// closed the Outbox's queue.
    pub(super) fn attach(&mut self, io: ClientIo) {
        let ClientIo {
            outgoing,
            _incoming_task,
        } = io;
        self.outbox.queue = Some(outgoing);
        self.incoming = Some(_incoming_task);
    }

    /// Leaves the connection, telling the Server this Client goes rather than dropped.
    pub(super) fn detach(&mut self) {
        self.outbox.detach();
        self.incoming = None;
    }

    /// Sends to `queue` instead of the Server and stops reading the Server, for a test
    /// that answers in its place. The writer the old queue fed ends, and no disconnect
    /// comes of it.
    #[cfg(any(test, all(feature = "test-support", target_os = "macos")))]
    pub(super) fn capture_outgoing(&mut self, queue: std::sync::mpsc::Sender<ClientMessage>) {
        self.outbox.queue = Some(queue);
        self.incoming = None;
    }

    /// The transport is gone: nothing goes out or comes in on it.
    pub(super) fn end_transport(&mut self) {
        self.outbox.queue = None;
        self.incoming = None;
    }

    pub(super) fn subscribe(&mut self) {
        self.model.subscribe(|message| self.outbox.send(message));
    }

    /// Asks for one Bootstrap; says whether one went now.
    pub(super) fn request_snapshot(&mut self) -> bool {
        self.model
            .request_snapshot(|message| self.outbox.send(message))
    }
}

/// This machine's Server runs an older or a different build than this window: what an
/// update leaves behind, since installing never stops a running Server (ADR 0016). A
/// restart starts the `condr` that came with this window. A newer Server is left alone,
/// because restarting it would downgrade.
fn local_server_is_stale(endpoint: &Endpoint, this: &str, server: &str) -> bool {
    matches!(endpoint, Endpoint::Local(_))
        && matches!(
            condr_core::compare_builds(this, server),
            condr_core::BuildComparison::OtherOlder | condr_core::BuildComparison::DifferentCommit
        )
}

impl Condr {
    /// This machine's proxy reaches the GUI's own HTTP client; a remote Device's does not.
    pub(super) fn sync_local_settings(&self, key: ConnectionKey, cx: &mut App) {
        if let Some(connection) = self
            .connections
            .iter()
            .find(|c| c.key == key && matches!(c.endpoint, Endpoint::Local(_)))
        {
            crate::http_client::sync_proxy(&connection.model.settings().proxy, cx);
        }
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: the app module's glob brings in GPUI's `#[test]` macro.
    use super::local_server_is_stale;
    use condr_host::{Endpoint, SshEndpoint};

    #[test]
    fn only_an_older_or_other_local_server_is_stale() {
        let local = Endpoint::local("/tmp/condr.sock");
        assert!(local_server_is_stale(&local, "0.2.0", "0.1.9"));
        assert!(local_server_is_stale(&local, "0.2.0+b", "0.2.0+a"));
        assert!(!local_server_is_stale(&local, "0.2.0", "0.2.0"));
        assert!(!local_server_is_stale(&local, "0.2.0", "0.3.0"));
        let ssh = Endpoint::Ssh(SshEndpoint::parse("ssh://host").unwrap());
        assert!(!local_server_is_stale(&ssh, "0.2.0", "0.1.9"));
    }
}
