use super::*;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ServerId(pub u64);

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct SessionId(pub u64);

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct RuntimeEpoch(pub u128);

#[derive(Clone, Debug, PartialEq)]
pub enum ClientMessage {
    SnapshotRequest {
        session_id: SessionId,
    },
    /// Structural and lifecycle metadata, without capturing terminal views or subscribing.
    OverviewRequest {
        session_id: SessionId,
    },
    Subscribe {
        session_id: SessionId,
        after_sequence: u64,
    },
    Ping {
        server_id: ServerId,
        nonce: u64,
    },
    /// A 0.3.3 Client's `LayoutService` Call (ADR 0104), answered with
    /// [`ServerMessage::LayoutApplied`] or [`ServerMessage::LayoutRejected`], compat(0.3.3).
    Layout {
        server_id: ServerId,
        session_id: SessionId,
        request_id: u64,
        command: LayoutCommand,
    },
    Terminal {
        server_id: ServerId,
        session_id: SessionId,
        pane_id: PaneId,
        command: TerminalCommand,
    },
    /// A clipboard image from the Client's machine for an Agent in a remote Pane (ADR
    /// 0012). The Server stages it in a private file and pastes that path into the Pane;
    /// nothing of it enters Session state. The only message allowed `MAX_IMAGE_FRAME_SIZE`.
    PasteImage {
        server_id: ServerId,
        session_id: SessionId,
        pane_id: PaneId,
        format: ClipboardImageFormat,
        bytes: Vec<u8>,
    },
    /// A 0.3.3 Client's `PaneService` Call (ADR 0104), answered with
    /// [`ServerMessage::PaneText`] or refused with a bare [`ServerMessage::Error`],
    /// compat(0.3.3).
    ReadPane {
        server_id: ServerId,
        session_id: SessionId,
        pane_id: PaneId,
        lines: u32,
    },
    /// A request about one Workspace's repositories, files, worktree or Repository
    /// Settings; each is answered with its own reply.
    Workspace {
        server_id: ServerId,
        session_id: SessionId,
        request_id: u64,
        workspace_id: WorkspaceId,
        request: WorkspaceRequest,
    },
    /// The subdirectories of an absolute path on the Server's machine, or of its home
    /// directory when `path` is empty, for choosing a Root Directory; answered with
    /// [`ServerMessage::BrowsedDirectory`].
    BrowseDirectory {
        request_id: u64,
        path: PathBuf,
    },
    /// A 0.3.3 Client's `AgentService` Call, answered with [`ServerMessage::AgentResult`],
    /// compat(0.3.3).
    Agent {
        server_id: ServerId,
        session_id: SessionId,
        command: crate::protocol::AgentRequest,
    },
    /// Replaces one of the Server's settings (ADR 0038).
    SetServerSettings {
        server_id: ServerId,
        setting: ServerSetting,
    },
    StopServer {
        server_id: ServerId,
    },
    /// Server management commands. Only local/SSH connections may change how other devices
    /// reach the Server or restart it, and no device may revoke itself (ADR 0038).
    ServerAdmin {
        server_id: ServerId,
        command: ServerAdminCommand,
    },
    Detach,
    /// The Panes whose terminal frames this connection wants, replacing any earlier set
    /// (ADR 0041). Without it a Client gets every Pane. It belongs to the connection: it
    /// may precede `SnapshotRequest` and survives a `SubscriptionRejected`.
    WatchTerminals {
        panes: HashSet<PaneId>,
    },
    /// The Pane this Client looks at, of any kind, until it sends another or `None`: what
    /// waits to be seen there is seen, and this Device gets no push about it (ADR 0115). It
    /// belongs to the connection and has no reply, though a Server that predates it
    /// answers with an `Error`. A terminal's focus stays [`TerminalCommand::Focus`].
    Looking {
        server_id: ServerId,
        session_id: SessionId,
        pane: Option<PaneId>,
    },
    /// The colours this Client draws terminals with, which the Server answers every
    /// Pane's colour queries with until another Client sends its own (ADR 0054). It
    /// belongs to the connection and has no reply.
    TerminalColors(TerminalColors),
    /// Rescans a Workspace's files and Git status now, as its watcher would (ADR 0046).
    /// Only a failure is answered, with an `Error`: [`SessionEvent::WorkspaceFilesChanged`]
    /// follows the scan, and [`SessionEvent::WorkspaceGitChanged`] when something moved.
    RefreshWorkspace {
        server_id: ServerId,
        session_id: SessionId,
        workspace_id: WorkspaceId,
    },
    /// A 0.3.3 Client's `TaskService` Call (ADR 0068), answered with
    /// [`ServerMessage::Task`], compat(0.3.3).
    Task {
        server_id: ServerId,
        request_id: u64,
        command: crate::protocol::TaskRequest,
    },
    /// A 0.3.3 Client's `TeamService` Call (ADR 0082), answered with
    /// [`ServerMessage::Team`], compat(0.3.3).
    Team {
        server_id: ServerId,
        request_id: u64,
        command: crate::protocol::TeamRequest,
    },
    /// A 0.3.3 Client's Team log watches, the Workspaces it wants, replacing any earlier
    /// set (ADR 0082); each gets [`ServerMessage::TeamLog`] now and on every change,
    /// compat(0.3.3).
    WatchTeamLog {
        workspaces: Vec<WorkspaceId>,
    },
    /// A request by method (ADR 0104), answered with one [`ServerMessage::Reply`], or a
    /// watch's Replies until the final one.
    Call(crate::protocol::Call),
    /// Ends the watch [`Self::Call`] `id`, which its final Reply then answers.
    Cancel {
        id: u64,
    },
    /// A [`Self::Call`] whose method or request this build does not know, answered with
    /// [`crate::protocol::Failure::unsupported`]. Never sent.
    UnknownCall {
        id: u64,
    },
    /// A message from a newer Client that this Server does not know. It is answered with
    /// an error and the connection goes on (ADR 0028). Never sent.
    Unknown,
}

/// What a diff compares the working tree against.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum DiffBase {
    #[default]
    Head,
    /// The merge base of `HEAD` and the Workspace's base branch (ADR 0034). Only a Server
    /// that reports [`WorkspaceGitSnapshot::base`] knows it.
    MergeBase,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ServerAdminCommand {
    Status,
    SaveListen {
        address: Option<String>,
    },
    /// `[server.p2p] enabled` (ADR 0026); like `SaveListen`, it applies on the next start.
    SaveP2p {
        enabled: bool,
    },
    Restart,
    Clients,
    Invite,
    Revoke {
        key: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct ServerClientInfo {
    pub name: String,
    pub fingerprint: String,
    pub last_seen: u64,
}

/// One `warn` or `error` log record the Server keeps for `condr server status`.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct ServerLogRecord {
    /// Unix seconds.
    pub at: u64,
    pub level: String,
    pub message: String,
}

/// A duration in the units `uptime_text` shows: seconds alone under a minute, otherwise
/// minutes with the larger units that are not zero in front.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Uptime {
    Seconds(u64),
    Minutes(u64),
    Hours { hours: u64, minutes: u64 },
    Days { days: u64, hours: u64, minutes: u64 },
}

impl Uptime {
    pub fn of(secs: u64) -> Self {
        let (days, hours, minutes) = (secs / 86_400, secs / 3_600 % 24, secs / 60 % 60);
        match (days, hours, minutes) {
            (0, 0, 0) => Self::Seconds(secs),
            (0, 0, minutes) => Self::Minutes(minutes),
            (0, hours, minutes) => Self::Hours { hours, minutes },
            (days, hours, minutes) => Self::Days {
                days,
                hours,
                minutes,
            },
        }
    }
}

/// A duration as `1d 2h 3m`, dropping leading zero units; seconds only under a minute.
pub fn uptime_text(secs: u64) -> String {
    match Uptime::of(secs) {
        Uptime::Seconds(seconds) => format!("{seconds}s"),
        Uptime::Minutes(minutes) => format!("{minutes}m"),
        Uptime::Hours { hours, minutes } => format!("{hours}h {minutes}m"),
        Uptime::Days {
            days,
            hours,
            minutes,
        } => format!("{days}d {hours}h {minutes}m"),
    }
}

/// How long ago a unix timestamp was, in the coarse steps the CLI and GUI both show.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RelativeAge {
    JustNow,
    Minutes(u64),
    Hours(u64),
    Days(u64),
}

impl RelativeAge {
    /// A time in the future, from a clock skew, is now.
    pub fn since(unix_seconds: u64) -> Self {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());
        let elapsed = now.saturating_sub(unix_seconds);
        match elapsed {
            0..60 => Self::JustNow,
            60..3_600 => Self::Minutes(elapsed / 60),
            3_600..86_400 => Self::Hours(elapsed / 3_600),
            _ => Self::Days(elapsed / 86_400),
        }
    }
}

/// How long ago a unix timestamp was, as the CLI prints it.
pub fn relative_age(unix_seconds: u64) -> String {
    let (amount, unit) = match RelativeAge::since(unix_seconds) {
        RelativeAge::JustNow => return "just now".into(),
        RelativeAge::Minutes(amount) => (amount, "minute"),
        RelativeAge::Hours(amount) => (amount, "hour"),
        RelativeAge::Days(amount) => (amount, "day"),
    };
    format!("{amount} {unit}{} ago", if amount == 1 { "" } else { "s" })
}

#[cfg(test)]
mod relative_age_tests {
    use super::relative_age;

    #[test]
    fn reads_as_a_coarse_relative_time() {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        assert_eq!(relative_age(now), "just now");
        assert_eq!(relative_age(now - 60), "1 minute ago");
        assert_eq!(relative_age(now - 5 * 60), "5 minutes ago");
        assert_eq!(relative_age(now - 3 * 3_600), "3 hours ago");
        assert_eq!(relative_age(now - 86_400), "1 day ago");
        assert_eq!(relative_age(now - 40 * 86_400), "40 days ago");
        assert_eq!(
            relative_age(now + 100),
            "just now",
            "a clock skew is not the future"
        );
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AgentInfo {
    pub pane_id: PaneId,
    pub name: Option<String>,
    pub agent: AgentSnapshot,
    pub launch_pending: bool,
    /// Set for the Agent of a Chat (ADR 0115).
    pub chat: Option<AgentChat>,
}

/// What an Agent in a Chat has waiting.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct AgentChat {
    /// The messages in its queue.
    pub queued: u32,
    pub paused: Option<crate::chat::PauseReason>,
}

#[derive(Clone, Debug, PartialEq)]
/// Structural changes to the shared Session. None of them says which Workspace or Tab a
/// client shows: that is each client's own view (ADR 0021). `ActivateWorkspace` and
/// `ActivateTab` are the one exception, and they change no Session state either: they ask
/// every viewer to show the target, and arrive as [`SessionEvent::Activated`].
pub enum LayoutCommand {
    CreateWorkspace {
        root_directory: PathBuf,
        name: Option<String>,
    },
    /// A Workspace on `directory_name`, one directory the Server makes under
    /// `parent_directory`, and with `clone_url` a `git clone` it types into the
    /// Workspace's first Pane (ADR 0059).
    CreateWorkspaceDirectory {
        parent_directory: PathBuf,
        directory_name: String,
        name: Option<String>,
        clone_url: Option<String>,
    },
    /// `start`, a local or remote-tracking branch, is where a new branch starts (ADR 0083);
    /// `setup` is what its declared setup does (ADR 0084). `folder` is the new worktree's
    /// folder, else the Server's rule, and `copy_include` copies what `.worktreeinclude`
    /// names (ADR 0087). `chat` makes its first Pane a Chat with that Agent once the setup
    /// has ended, unless it failed; asked only of a Server that names `ChatService`'s
    /// methods (ADR 0115).
    CreateWorktree {
        parent_workspace_id: WorkspaceId,
        branch: String,
        start: Option<String>,
        setup: WorktreeSetup,
        folder: Option<WorktreeFolder>,
        copy_include: bool,
        chat: Option<crate::AgentKind>,
    },
    /// The run configuration `name` of the Workspace's `condr.toml` in its Tab (ADR 0084,
    /// ADR 0088): again at that Tab's prompt, else in a new Tab; one that only runs alone
    /// and runs shows its Tab, or with `restart` is stopped and run again. `approve`
    /// approves `command`, the text shown.
    RunCommand {
        workspace_id: WorkspaceId,
        name: String,
        command: String,
        approve: bool,
        restart: bool,
    },
    OpenWorktree {
        parent_workspace_id: WorkspaceId,
        root_directory: PathBuf,
    },
    /// ADR 0085: `force` takes uncommitted and untracked files too, `delete_branch` the
    /// branch, and `teardown` says what the declared teardown does.
    RemoveWorktree {
        workspace_id: WorkspaceId,
        force: bool,
        delete_branch: bool,
        teardown: WorktreeTeardown,
    },
    /// The new Tab's shell starts in `cwd_from`'s directory when that Pane belongs to the
    /// Workspace (the caller's Pane, or the one the client shows), else in the root.
    CreateTab {
        workspace_id: WorkspaceId,
        name: Option<String>,
        cwd_from: Option<PaneId>,
    },
    RenameWorkspace {
        workspace_id: WorkspaceId,
        name: String,
    },
    RenameTab {
        tab_id: TabId,
        name: String,
    },
    /// Ask every viewer to show this Workspace; the Session does not change.
    ActivateWorkspace {
        workspace_id: WorkspaceId,
    },
    /// Ask every viewer to show this Tab and its Workspace; the Session does not change.
    ActivateTab {
        tab_id: TabId,
    },
    /// `pinned` pins or unpins it on the way, as a drag across the pinned ones' edge does;
    /// the index stays within its part of the list, the pinned first (ADR 0103).
    MoveWorkspace {
        workspace_id: WorkspaceId,
        target_index: u32,
        pinned: Option<bool>,
    },
    /// Pinning puts it last among the pinned, unpinning first among the rest (ADR 0103).
    PinWorkspace {
        workspace_id: WorkspaceId,
        pinned: bool,
    },
    /// Its Agent heads the Agents section's Pinned group while one runs (ADR 0103).
    PinPane {
        pane_id: PaneId,
        pinned: bool,
    },
    /// What the person calls it, in place of its program's title; blank gives the title
    /// back (ADR 0118).
    RenamePane {
        pane_id: PaneId,
        name: String,
    },
    MoveTab {
        tab_id: TabId,
        target_index: u32,
    },
    SplitPane {
        pane_id: PaneId,
        direction: SplitDirection,
        focus: bool,
    },
    FocusPane {
        pane_id: PaneId,
    },
    FocusPaneDirection {
        pane_id: PaneId,
        direction: PaneDirection,
    },
    ResizePane {
        pane_id: PaneId,
        direction: PaneDirection,
        amount: f32,
    },
    SetSplitRatios {
        tab_id: TabId,
        ratios: Vec<f32>,
    },
    SwapPane {
        pane_id: PaneId,
        direction: PaneDirection,
    },
    /// Exchange two Panes' places in the same Tab; the splits stay as they are.
    SwapPanes {
        pane_id: PaneId,
        other: PaneId,
    },
    /// Detach a Pane and reattach it beside `target_pane_id` on `side`, in the same Tab.
    MovePane {
        pane_id: PaneId,
        target_pane_id: PaneId,
        side: PaneDirection,
    },
    TogglePaneZoom {
        pane_id: PaneId,
    },
    ClosePane {
        pane_id: PaneId,
    },
    CloseTab {
        tab_id: TabId,
    },
    CloseWorkspace {
        workspace_id: WorkspaceId,
    },
    /// Shows `viewer` in the Workspace's single Pane of its kind, retargeted where it is or
    /// opened in a Tab of its own (ADR 0078). The requester learns the Pane from
    /// `ViewerShown` and shows its Tab; other Clients stay where they are.
    ShowViewer {
        workspace_id: WorkspaceId,
        viewer: Viewer,
    },
    /// Puts all of Tab `tab_id` beside `target_pane_id`, a Pane of another Tab of its
    /// Workspace, and closes it (ADR 0078).
    MoveTabInto {
        tab_id: TabId,
        target_pane_id: PaneId,
        side: PaneDirection,
    },
    /// Makes a Pane a Tab of its own, after the one it leaves; answered with `TabCreated`.
    MovePaneToNewTab {
        pane_id: PaneId,
    },
    /// Puts all of Tab `tab_id` beside all of Tab `other_tab_id` of its Workspace, and
    /// closes it (ADR 0078).
    MoveTabBeside {
        tab_id: TabId,
        other_tab_id: TabId,
        side: PaneDirection,
    },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub enum LayoutResult {
    #[default]
    Changed,
    WorkspaceCreated {
        workspace_id: WorkspaceId,
        tab_id: TabId,
        pane_id: PaneId,
    },
    TabCreated {
        tab_id: TabId,
        pane_id: PaneId,
    },
    PaneCreated {
        pane_id: PaneId,
    },
    /// `OpenWorktree` found the worktree already open as this Workspace.
    WorkspaceOpened {
        workspace_id: WorkspaceId,
    },
    ViewerShown {
        tab_id: TabId,
        pane_id: PaneId,
    },
}

/// A lightweight authoritative Session query for CLI inspection and orchestration.
#[derive(Clone, Debug, PartialEq)]
pub struct SessionOverview {
    pub server_id: ServerId,
    pub runtime_epoch: RuntimeEpoch,
    pub session_id: SessionId,
    pub sequence: u64,
    pub snapshot: SessionSnapshot,
    pub terminals: Vec<PaneTerminalMetadata>,
    pub agents: Vec<PaneAgentSnapshot>,
    pub zoomed_panes: Vec<PaneId>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PaneTerminalMetadata {
    pub pane_id: PaneId,
    pub title: Option<String>,
    pub exited: bool,
}

impl From<&SessionBootstrap> for SessionOverview {
    fn from(bootstrap: &SessionBootstrap) -> Self {
        Self {
            server_id: bootstrap.server_id,
            runtime_epoch: bootstrap.runtime_epoch,
            session_id: bootstrap.session_id,
            sequence: bootstrap.sequence,
            snapshot: bootstrap.snapshot.clone(),
            terminals: bootstrap
                .terminals
                .iter()
                .map(|terminal| PaneTerminalMetadata {
                    pane_id: terminal.pane_id,
                    title: terminal.title.clone(),
                    exited: terminal.exited,
                })
                .collect(),
            agents: bootstrap.agents.clone(),
            zoomed_panes: bootstrap.zoomed_panes.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct BootstrapHeader {
    pub server_id: ServerId,
    pub runtime_epoch: RuntimeEpoch,
    pub session_id: SessionId,
    pub sequence: u64,
    pub snapshot: SessionSnapshot,
    pub settings: ServerSettings,
    pub batch_count: u32,
}

/// Server-owned preferences and this machine's machine-wide settings, persisted in the
/// Server's own `config.toml`. Clients change them with `AdminService`'s
/// `SetServerSetting` and learn the current values from the Bootstrap and
/// [`SessionEvent::ServerSettingsChanged`].
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ServerSettings {
    /// Command line new terminals start (ADR 0109); empty means `default_shell`.
    pub shell: String,
    /// The system default shell this Server resolved, for display only.
    pub default_shell: String,
    /// `[network.proxy]`, saved; Peer-to-peer takes it when the Server starts.
    pub proxy: crate::ProxySetting,
    /// Whether new shells get Condr's shell integration (ADR 0055).
    pub shell_integration: bool,
    /// How many minutes the Agent of a Chat may be idle before its process ends (ADR 0115);
    /// 0 is for ever. `None` from a Server that has no such setting.
    pub chat_idle_minutes: Option<u32>,
}

/// [`ServerSettings::chat_idle_minutes`] unless someone changed it.
pub const DEFAULT_CHAT_IDLE_MINUTES: u32 = 180;

/// One field of [`ServerSettings`] a Client sets.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ServerSetting {
    /// A command line (ADR 0109), refused when it names no program; blank restores the
    /// system default.
    Shell(String),
    /// Decides Peer-to-peer reachability: only a local or SSH connection may change it.
    ProxyMode(crate::ProxyMode),
    /// Like `ProxyMode`.
    ProxyUrl(String),
    /// Applies to shells started from now on.
    ShellIntegration(bool),
    /// Applies at once, to Agents that are idle already too.
    ChatIdleMinutes(u32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct SessionBootstrap {
    pub server_id: ServerId,
    pub runtime_epoch: RuntimeEpoch,
    pub session_id: SessionId,
    pub sequence: u64,
    pub snapshot: SessionSnapshot,
    pub settings: ServerSettings,
    pub terminals: Vec<PaneTerminalSnapshot>,
    pub agents: Vec<PaneAgentSnapshot>,
    pub workspace_git: Vec<WorkspaceGitSnapshot>,
    pub zoomed_panes: Vec<PaneId>,
    /// The To do and started Tasks without descriptions (ADR 0068); `None` for a Client
    /// that did not say `tasks` in `Hello`, or from a Server that keeps none.
    pub tasks: Option<Vec<crate::Task>>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BootstrapBatch {
    pub server_id: ServerId,
    pub session_id: SessionId,
    pub batch_index: u32,
    pub record_index: u32,
    pub chunk_index: u32,
    pub chunk_count: u32,
    pub payload: Vec<u8>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PaneTerminalSnapshot {
    pub pane_id: PaneId,
    /// `None` for a Pane outside the Client's `WatchTerminals` (ADR 0041).
    pub view: Option<TerminalView>,
    pub exited: bool,
    /// The OSC 0/2 title the Terminal last reported, already sanitized by the Server.
    pub title: Option<String>,
    /// Whether a BEL from this Pane still waits for a Client to focus the Pane.
    pub attention: bool,
    /// The program's progress, from OSC 9;4 or an OSC 7501 percentage (ADR 0054).
    pub progress: Option<TerminalProgress>,
    /// A shell command runs, as its shell marked it (ADR 0088).
    pub command_running: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PaneAgentSnapshot {
    pub pane_id: PaneId,
    pub agent: AgentSnapshot,
    /// A `Done` no Client has looked at yet (ADR 0052).
    pub unseen: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorkspaceGitSnapshot {
    pub workspace_id: WorkspaceId,
    /// The one the Root is in, if any, first, then each one right under the Root, by name
    /// (ADR 0073); never empty.
    pub repositories: Vec<RepositoryGitSnapshot>,
}

impl WorkspaceGitSnapshot {
    /// The repository the Root is in, which alone has worktrees, a base and Tasks.
    pub fn root_repository(&self) -> Option<&RepositoryGitSnapshot> {
        self.repositories
            .first()
            .filter(|repository| repository.directory.as_str().is_empty())
    }

    /// Every repository's working-tree changes against `HEAD`.
    pub fn change_entries(&self) -> impl Iterator<Item = &crate::GitChangeEntry> {
        self.repositories
            .iter()
            .flat_map(|repository| &repository.changes.entries)
    }
}

/// One repository a Workspace shows, every path in it relative to the Root (ADR 0073).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RepositoryGitSnapshot {
    /// Its work tree's directory under the Root, `api`; empty when the Root is inside it.
    pub directory: RelativePathBuf,
    pub branch: Option<String>,
    pub linked_worktree: bool,
    pub upstream: Option<crate::GitUpstream>,
    /// The working tree against `HEAD` (ADR 0017), computed in the same pass as the rest.
    pub changes: crate::GitChanges,
    /// The working tree against the base (ADR 0034), from the same pass; `None` when the
    /// Workspace has no base or the Server predates it.
    pub base: Option<GitBaseChanges>,
    /// Where `HEAD` points (ADR 0046); `None` only from a Server without Git History.
    pub head: Option<GitHead>,
}

/// Where a Workspace's `HEAD` points (ADR 0046).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GitHead {
    /// The commit as hex; `None` while `HEAD` is unborn.
    pub commit: Option<String>,
}

/// The base view of a Workspace's changes (ADR 0034).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GitBaseChanges {
    /// The base branch as a person reads it: `main`, `origin/main`.
    pub branch: String,
    pub changes: crate::GitChanges,
    /// Commits on `HEAD` the base lacks, and on the base `HEAD` lacks (ADR 0083).
    pub ahead: u32,
    pub behind: u32,
}

/// What a Client may do about a refused Layout request beyond showing its reason: the
/// kind of a 0.3.3 peer's Layout Failure, compat(0.3.3).
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum LayoutRejection {
    #[default]
    Other,
    /// A Managed Worktree's teardown ran and failed or ran out of time, so a removal
    /// may go on without it (ADR 0085).
    TeardownFailed,
}

/// What a removal does with a declared teardown (ADR 0085).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum WorktreeTeardown {
    /// Run it when approved; else refuse the removal.
    #[default]
    IfApproved,
    /// Approve and run it: Remove with the teardown the dialog showed, which the file must
    /// still say; or `--trust`, `None`, whatever the file says.
    Run(Option<String>),
    Skip,
}

/// What removing a Managed Worktree would do (ADR 0085).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RemovalPreview {
    pub root_directory: PathBuf,
    pub branch: Option<String>,
    /// Commits only the branch has; `None` without a base to compare with.
    pub unmerged: Option<u32>,
    /// The first uncommitted or untracked paths, and how many there are.
    pub changes: Vec<String>,
    pub change_count: u32,
    pub teardown: Option<String>,
    pub teardown_approved: bool,
}

/// A repository's `condr.toml` and `.worktreeinclude` as written (ADR 0086).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RepositorySettings {
    /// The repository's root, where the files are.
    pub repository: PathBuf,
    /// `[worktree]` without its Windows overrides.
    pub setup: Option<String>,
    pub teardown: Option<String>,
    /// The include file's text; `None` without the file.
    pub include: Option<String>,
    pub run: Vec<RunEntry>,
    /// The file has a `[windows]` table, whose commands stand in for these on Windows.
    pub windows_overrides: bool,
    /// The setup this Server would run is approved; a teardown is approved when a removal
    /// shows it (ADR 0085).
    pub setup_approved: bool,
    /// Where a new worktree's folder goes by the Server's rule (ADR 0087).
    pub worktree_location: PathBuf,
    /// The setup a new worktree runs on this Server, the Windows override standing in on
    /// Windows: what New Worktree shows (ADR 0087).
    pub runs_setup: Option<String>,
}

/// One run configuration (ADR 0088): `dev = "pnpm dev"`, or
/// `dev = { command = "pnpm dev", parallel = true }` when several may run at once.
#[derive(Clone, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RunConfiguration {
    pub name: String,
    pub command: String,
    /// Allow multiple instances: running it again opens another Tab rather than
    /// stopping the one that runs.
    pub parallel: bool,
}

/// One run configuration (ADR 0088) as written, with what runs on the Server.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RunEntry {
    pub name: String,
    /// As written, without its Windows override.
    pub command: String,
    pub parallel: bool,
    /// What runs on the Server, its Windows override standing in on Windows.
    pub runs: String,
    /// `runs` is approved as it reads now.
    pub approved: bool,
}

impl RunEntry {
    /// The configuration as written, which Run Configurations edits.
    pub fn configuration(&self) -> crate::RunConfiguration {
        crate::RunConfiguration {
            name: self.name.clone(),
            command: self.command.clone(),
            parallel: self.parallel,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum BootstrapRecord {
    Terminal(PaneTerminalSnapshot),
    Agent(PaneAgentSnapshot),
    WorkspaceGit(WorkspaceGitSnapshot),
    ZoomedPane(PaneId),
    /// Every To do and started Task, sent only to a Client that said `tasks` (ADR 0068).
    Tasks(Vec<crate::Task>),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PaneTerminalFrame {
    pub pane_id: PaneId,
    pub frame: TerminalViewFrame,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TerminalFrameBatch {
    pub server_id: ServerId,
    pub session_id: SessionId,
    pub panes: Vec<PaneTerminalFrame>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TerminalFrameChunk {
    pub server_id: ServerId,
    pub session_id: SessionId,
    pub pane_id: PaneId,
    pub revision: u64,
    pub chunk_index: u32,
    pub chunk_count: u32,
    pub payload: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum SessionEvent {
    /// The Session structure after a layout change. It carries the new structural
    /// Snapshot (a few KB: ids, names, split trees) and the live zoom state, so a client
    /// applies it in place instead of requesting a full Bootstrap and going dark until
    /// that arrives.
    LayoutChanged {
        snapshot: SessionSnapshot,
        zoomed_panes: Vec<PaneId>,
    },
    TerminalExited {
        pane_id: PaneId,
    },
    AgentChanged {
        pane_id: PaneId,
        agent: Option<AgentSnapshot>,
    },
    WorkspaceGitChanged {
        workspace_id: WorkspaceId,
        git: Option<WorkspaceGitSnapshot>,
    },
    /// Something under the Workspace root changed on disk (ADR 0018): one debounced
    /// batch of watcher events, repository or not. Which paths is not said; a client
    /// asks again for the listings and files it holds. Batches that touch only ignored
    /// paths are not reported.
    WorkspaceFilesChanged {
        workspace_id: WorkspaceId,
    },
    TerminalTitleChanged {
        pane_id: PaneId,
        title: Option<String>,
    },
    /// The Pane's progress changed or ended (ADR 0054).
    TerminalProgressChanged {
        pane_id: PaneId,
        progress: Option<TerminalProgress>,
    },
    /// A desktop notification a program asked for with OSC 9 or 777. The Server sends none
    /// from a Pane whose Agent reports its state, which Condr notifies of itself
    /// (ADR 0054).
    TerminalNotification {
        pane_id: PaneId,
        title: Option<String>,
        body: String,
    },
    /// A shell command that ran for [`crate::LONG_COMMAND`] or longer ended, with no
    /// Agent in it, as its shell marked it (ADR 0055).
    CommandFinished {
        pane_id: PaneId,
        exit_code: Option<i32>,
        duration_secs: u64,
    },
    /// A shell command started or ended, as the Pane's shell marked it (ADR 0088).
    CommandRunningChanged {
        pane_id: PaneId,
        running: bool,
    },
    /// The ordered, coalesced BEL attention state for this Pane (ADR 0036).
    TerminalAttentionChanged {
        pane_id: PaneId,
        attention: bool,
    },
    /// Whether the Pane's `Done` still waits for a Client to look at it (ADR 0052): set
    /// when it arrives while no Client has the Pane focused or a person marks it unread
    /// (ADR 0118), cleared when one focuses it or the Agent moves on.
    AgentUnseenChanged {
        pane_id: PaneId,
        unseen: bool,
    },
    ServerSettingsChanged {
        settings: ServerSettings,
    },
    /// A client asked every viewer to show this Workspace, and this Tab of it when given
    /// (ADR 0021). Nothing in the Session changed; a viewer switches its own view.
    Activated {
        workspace_id: WorkspaceId,
        tab_id: Option<TabId>,
    },
    /// A Task was created or changed, without its description (ADR 0068). Only a Client
    /// that said `tasks` receives it; any other receives [`Self::Omitted`] instead.
    TaskChanged(crate::Task),
    /// A Task was deleted. Sent like [`Self::TaskChanged`].
    TaskRemoved {
        task: crate::TaskId,
    },
    /// An event this Client's protocol does not include, sent under its sequence so the
    /// cursor stays contiguous (ADR 0028). Nothing to apply.
    Omitted,
}

impl SessionEvent {
    /// Whether only a Client that said `tasks` in `Hello` receives it (ADR 0068).
    pub fn is_task(&self) -> bool {
        matches!(self, Self::TaskChanged(_) | Self::TaskRemoved { .. })
    }
}

/// The image encodings a pasted clipboard image may arrive in. The Server names the
/// staged file after the format; the Client never supplies a name.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClipboardImageFormat {
    Png,
    Jpeg,
    Gif,
    Webp,
    Bmp,
}

impl ClipboardImageFormat {
    pub const fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Gif => "gif",
            Self::Webp => "webp",
            Self::Bmp => "bmp",
        }
    }
}

impl ClientMessage {
    /// How large this message's frame may be: images get their own allowance.
    pub fn frame_limit(&self) -> usize {
        match self {
            Self::PasteImage { .. } => MAX_IMAGE_FRAME_SIZE,
            _ => MAX_FRAME_SIZE,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ServerMessage {
    Bootstrap(BootstrapHeader),
    /// Overview header with an empty terminal list; exactly one OverviewTerminals follows.
    Overview(SessionOverview),
    OverviewTerminals {
        server_id: ServerId,
        session_id: SessionId,
        terminals: Vec<PaneTerminalMetadata>,
    },
    BootstrapBatch(BootstrapBatch),
    Subscribed {
        server_id: ServerId,
        session_id: SessionId,
        sequence: u64,
    },
    SnapshotRejected {
        server_id: ServerId,
        session_id: SessionId,
        reason: String,
    },
    SubscriptionRejected {
        server_id: ServerId,
        session_id: SessionId,
        reason: String,
    },
    Event {
        server_id: ServerId,
        session_id: SessionId,
        sequence: u64,
        event: SessionEvent,
    },
    TerminalFrame(TerminalFrameBatch),
    TerminalFrameChunk(TerminalFrameChunk),
    Pong {
        server_id: ServerId,
        nonce: u64,
        sequence: u64,
    },
    /// The refusal of [`ClientMessage::Layout`], compat(0.3.3).
    LayoutRejected {
        server_id: ServerId,
        session_id: SessionId,
        request_id: u64,
        reason: String,
        kind: LayoutRejection,
    },
    /// The reply to [`ClientMessage::Layout`], after its `LayoutChanged` event (ADR 0010),
    /// compat(0.3.3).
    LayoutApplied {
        server_id: ServerId,
        session_id: SessionId,
        request_id: u64,
        sequence: u64,
        result: LayoutResult,
    },
    /// The reply to a 0.3.5 Client's [`TerminalCommand::Copy`], compat(0.3.5).
    TerminalCopied {
        pane_id: PaneId,
        text: Option<String>,
    },
    /// The reply to [`ClientMessage::ReadPane`]: rows joined by newline, trailing blank
    /// rows dropped, compat(0.3.3).
    PaneText {
        pane_id: PaneId,
        text: String,
    },
    /// The reply to [`WorkspaceRequest::GitDiff`].
    GitDiff {
        request_id: u64,
        workspace_id: WorkspaceId,
        /// Relative to the Workspace root, as requested.
        path: RelativePathBuf,
        result: Result<crate::FileDiff, String>,
    },
    /// The reply to [`WorkspaceRequest::GitOldFile`].
    GitOldFile {
        request_id: u64,
        workspace_id: WorkspaceId,
        /// Relative to the Workspace root, as requested.
        path: RelativePathBuf,
        result: Result<crate::OldFile, String>,
    },
    /// The reply to [`WorkspaceRequest::GitLog`].
    GitLog {
        request_id: u64,
        workspace_id: WorkspaceId,
        result: Result<crate::GitLog, String>,
    },
    /// The reply to [`WorkspaceRequest::GitCommit`].
    GitCommit {
        request_id: u64,
        workspace_id: WorkspaceId,
        commit: String,
        result: Result<crate::CommitDetails, String>,
    },
    /// To the Client that asked for a new worktree (ADR 0084): what its include file failed
    /// to copy.
    WorktreeReady {
        workspace_id: WorkspaceId,
        copy_failures: Vec<String>,
    },
    /// The reply to [`WorkspaceRequest::WorktreeSetupStatus`]: `running`, `succeeded`,
    /// `failed …` or `skipped …`; `None` without a setup.
    WorktreeSetupStatus {
        request_id: u64,
        workspace_id: WorkspaceId,
        status: Option<String>,
    },
    /// What the Client that asked should hear after its answer (ADR 0085).
    Notice {
        message: String,
    },
    /// The reply to [`WorkspaceRequest::WorktreeRemoval`].
    WorktreeRemoval {
        request_id: u64,
        workspace_id: WorkspaceId,
        result: Result<RemovalPreview, String>,
    },
    /// The reply to [`WorkspaceRequest::RepositorySettings`] and
    /// [`WorkspaceRequest::SaveRepositorySettings`].
    RepositorySettings {
        request_id: u64,
        workspace_id: WorkspaceId,
        result: Result<RepositorySettings, String>,
    },
    /// The reply to [`WorkspaceRequest::GitBranches`].
    GitBranches {
        request_id: u64,
        workspace_id: WorkspaceId,
        result: Result<crate::GitBranches, String>,
    },
    /// The reply to [`WorkspaceRequest::GitCommitBranches`]: full ref names.
    GitCommitBranches {
        request_id: u64,
        workspace_id: WorkspaceId,
        commit: String,
        result: Result<Vec<String>, String>,
    },
    /// The reply to [`WorkspaceRequest::ListDirectory`].
    Directory {
        request_id: u64,
        workspace_id: WorkspaceId,
        /// Relative to the Workspace root, as requested.
        path: RelativePathBuf,
        result: Result<crate::DirectoryListing, String>,
    },
    /// The reply to [`WorkspaceRequest::ReadFile`].
    FileContent {
        request_id: u64,
        workspace_id: WorkspaceId,
        /// Relative to the Workspace root, as requested.
        path: RelativePathBuf,
        result: Result<crate::FileContent, String>,
    },
    /// The reply to [`WorkspaceRequest::MutateFile`].
    FileMutated {
        request_id: u64,
        workspace_id: WorkspaceId,
        result: crate::FileMutationResult,
    },
    /// The reply to [`ClientMessage::BrowseDirectory`].
    BrowsedDirectory {
        request_id: u64,
        result: Result<crate::BrowsedDirectory, String>,
    },
    /// The reply to [`ClientMessage::Agent`], compat(0.3.3): it carries no request id, and
    /// its error is an Agent's code and message.
    AgentResult {
        result: Result<AgentReply, crate::protocol::Failure>,
    },
    /// The reply to [`ClientMessage::Task`], compat(0.3.3): its error is a Task's code,
    /// message and Start's `step`.
    Task {
        request_id: u64,
        result: Result<TaskReply, crate::protocol::Failure>,
    },
    /// The reply to [`ClientMessage::Team`], compat(0.3.3): its error is a Team's code and
    /// message.
    Team {
        request_id: u64,
        result: Result<TeamReply, crate::protocol::Failure>,
    },
    /// A watched Workspace's Team log changed (ADR 0082), to a 0.3.3 Client,
    /// compat(0.3.3).
    TeamLog(crate::TeamLogUpdate),
    /// A program in the Pane copied text with OSC 52; every subscribed client receives it.
    TerminalClipboard {
        pane_id: PaneId,
        text: String,
    },
    ServerStopping,
    ServerAdmin(ServerAdminResponse),
    /// The answer to a [`ClientMessage::Call`] (ADR 0104).
    Reply(crate::protocol::Reply),
    Error {
        message: String,
    },
    /// A message from a newer Server that this Client does not know (ADR 0028). Never
    /// sent; it says only which stream it was on, which decides the recovery.
    Unknown(UnknownMessage),
}

/// Where a [`ServerMessage::Unknown`] arrived.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum UnknownMessage {
    /// A reliable Session event: the Client requests one Bootstrap.
    Event { sequence: u64 },
    /// A terminal frame or chunk: the visual baseline is lost; one Bootstrap restores it.
    TerminalFrame,
    /// Anything else, possibly the reply something is waiting on: the stronger recovery
    /// that also clears pending requests.
    Reply,
}

/// A 0.3.3 peer's answer to [`ClientMessage::Task`], each `TaskService` response (ADR
/// 0104), compat(0.3.3).
// A one-off reply, never stored in bulk; Windows' larger `PathBuf` is what trips the lint.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TaskReply {
    Task(crate::Task),
    Tasks(Vec<crate::Task>),
    Started(crate::protocol::TaskStarted),
    Done,
}

/// A 0.3.3 peer's answer to [`ClientMessage::Agent`], each `AgentService` response (ADR
/// 0104), compat(0.3.3): a start, a prompt and a wait each answer with the Agent.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AgentReply {
    Available(Vec<crate::agent::discovery::AgentInstallation>),
    List(Vec<AgentInfo>),
    Ready(AgentInfo),
    Hooks(crate::agent_hooks::HooksReport),
}

/// A 0.3.3 peer's answer to [`ClientMessage::Team`], each `TeamService` response (ADR
/// 0104), compat(0.3.3): a Done or a Member answers a run's action and another method alike.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TeamReply {
    Teams(Vec<crate::Team>),
    Team(crate::Team),
    Done,
    Run(crate::TeamRunStatus),
    Member(crate::protocol::TeamMemberStarted),
    Sent(crate::protocol::TeamSent),
    Log(crate::protocol::TeamLog),
}

/// A 0.3.3 peer's answer to [`ClientMessage::ServerAdmin`], each `AdminService`
/// response (ADR 0104), compat(0.3.3).
#[derive(Clone, Debug, PartialEq)]
pub enum ServerAdminResponse {
    Status(crate::protocol::ServerStatus),
    ListenSaved(crate::protocol::SaveListen),
    P2pSaved(crate::protocol::SaveP2p),
    Clients(crate::protocol::ServerClients),
    Invite(crate::protocol::ServerInvite),
    Revoked(crate::protocol::DeviceRevoked),
}
