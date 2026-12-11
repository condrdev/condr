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
    /// The last `lines` rows of a Pane as plain text, scrollback included: how the CLI
    /// and agents read a terminal.
    ReadPane {
        server_id: ServerId,
        session_id: SessionId,
        pane_id: PaneId,
        lines: u32,
    },
    /// One file's working-tree diff against `HEAD` or the base (ADR 0017, ADR 0034),
    /// answered with [`ServerMessage::GitDiff`].
    GitDiff {
        server_id: ServerId,
        session_id: SessionId,
        request_id: u64,
        workspace_id: WorkspaceId,
        /// Relative to the Workspace root.
        path: RelativePathBuf,
        against: DiffBase,
        /// Every line as context rather than three (ADR 0046).
        full_context: bool,
        /// The path as this commit changed it, against its first parent, instead of the
        /// working tree; `against` is then ignored (ADR 0046).
        commit: Option<String>,
    },
    /// The side `GitDiff` compares one file with, as a checkout would write it, for the
    /// Preview Pane's change marks (ADR 0050); answered with [`ServerMessage::GitOldFile`].
    GitOldFile {
        server_id: ServerId,
        session_id: SessionId,
        request_id: u64,
        workspace_id: WorkspaceId,
        /// Relative to the Workspace root.
        path: RelativePathBuf,
        against: DiffBase,
    },
    /// A page of a Workspace's log (ADR 0046, ADR 0079): up to `limit` commits after skipping
    /// `skip`, walking from `from` once a first page named it, else from `start`, only those
    /// `filter` keeps. Answered with [`ServerMessage::GitLog`]. Only a Server that reports
    /// [`WorkspaceGitSnapshot::head`] knows it, and one older than ADR 0079 walks from
    /// `HEAD` whatever `start` and `filter` say.
    GitLog {
        server_id: ServerId,
        session_id: SessionId,
        request_id: u64,
        workspace_id: WorkspaceId,
        from: Vec<String>,
        start: crate::LogStart,
        filter: crate::LogFilter,
        skip: u32,
        limit: u32,
        /// [`RepositoryGitSnapshot::directory`]: which repository (ADR 0073).
        repository: RelativePathBuf,
    },
    /// Where a worktree's setup stands, answered with [`ServerMessage::WorktreeSetupStatus`].
    WorktreeSetupStatus {
        server_id: ServerId,
        session_id: SessionId,
        request_id: u64,
        workspace_id: WorkspaceId,
    },
    /// What removing the Managed Worktree would do, answered with
    /// [`ServerMessage::WorktreeRemoval`].
    WorktreeRemoval {
        server_id: ServerId,
        session_id: SessionId,
        request_id: u64,
        workspace_id: WorkspaceId,
    },
    /// What Repository Settings shows for the repository the Workspace follows (ADR
    /// 0086), answered with [`ServerMessage::RepositorySettings`].
    RepositorySettings {
        server_id: ServerId,
        session_id: SessionId,
        request_id: u64,
        workspace_id: WorkspaceId,
    },
    /// Writes Repository Settings' fields into that repository and approves the commands
    /// (ADR 0086); a blank field removes its key or file. Answered with
    /// [`ServerMessage::RepositorySettings`].
    SaveRepositorySettings {
        server_id: ServerId,
        session_id: SessionId,
        request_id: u64,
        workspace_id: WorkspaceId,
        setup: Option<String>,
        teardown: Option<String>,
        include: Option<String>,
    },
    /// Writes the run configurations into that repository's `condr.toml` in this order and
    /// approves them (ADR 0088); `renamed` is each (old, new) name. Answered with
    /// [`ServerMessage::RepositorySettings`].
    SaveRunConfigurations {
        server_id: ServerId,
        session_id: SessionId,
        request_id: u64,
        workspace_id: WorkspaceId,
        configurations: Vec<crate::RunConfiguration>,
        renamed: Vec<(String, String)>,
    },
    /// What Create Worktree and Open Existing Worktree offer (ADR 0083); with `fetch`, after
    /// the person's own `git fetch` of the remote `start` names, else of the default one.
    /// Answered with [`ServerMessage::GitBranches`].
    GitBranches {
        server_id: ServerId,
        session_id: SessionId,
        request_id: u64,
        workspace_id: WorkspaceId,
        fetch: bool,
        start: Option<String>,
    },
    /// The local and remote branches whose tips reach `commit` (ADR 0079), answered with
    /// [`ServerMessage::GitCommitBranches`].
    GitCommitBranches {
        server_id: ServerId,
        session_id: SessionId,
        request_id: u64,
        workspace_id: WorkspaceId,
        commit: String,
        /// [`RepositoryGitSnapshot::directory`]: which repository (ADR 0073).
        repository: RelativePathBuf,
    },
    /// One commit's message and files (ADR 0046), answered with [`ServerMessage::GitCommit`].
    GitCommit {
        server_id: ServerId,
        session_id: SessionId,
        request_id: u64,
        workspace_id: WorkspaceId,
        commit: String,
        /// [`RepositoryGitSnapshot::directory`]: which repository (ADR 0073).
        repository: RelativePathBuf,
    },
    /// One level of a Workspace's directory tree for the Files sidebar (ADR 0018),
    /// answered with [`ServerMessage::Directory`].
    ListDirectory {
        server_id: ServerId,
        session_id: SessionId,
        request_id: u64,
        workspace_id: WorkspaceId,
        /// Relative to the Workspace root; empty for the root itself.
        path: RelativePathBuf,
    },
    /// One file's content for the Preview Pane (ADR 0018), answered with
    /// [`ServerMessage::FileContent`].
    ReadFile {
        server_id: ServerId,
        session_id: SessionId,
        request_id: u64,
        workspace_id: WorkspaceId,
        /// Relative to the Workspace root.
        path: RelativePathBuf,
    },
    /// Writes a file, or creates, renames or deletes an entry (ADR 0045); answered with
    /// [`ServerMessage::FileMutated`].
    MutateFile {
        server_id: ServerId,
        session_id: SessionId,
        request_id: u64,
        workspace_id: WorkspaceId,
        mutation: crate::FileMutation,
    },
    /// The subdirectories of an absolute path on the Server's machine, or of its home
    /// directory when `path` is empty, for choosing a Root Directory; answered with
    /// [`ServerMessage::BrowsedDirectory`].
    BrowseDirectory {
        request_id: u64,
        path: PathBuf,
    },
    /// Agent orchestration is owned by the Server, including name resolution and waits.
    Agent {
        server_id: ServerId,
        session_id: SessionId,
        command: AgentCommand,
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
    /// The colours this Client draws terminals with, which the Server answers every
    /// Pane's colour queries with until another Client sends its own (ADR 0054). It
    /// belongs to the connection and has no reply.
    TerminalColors(TerminalColors),
    /// Rescans a Workspace's files and Git status now, as its watcher would (ADR 0046).
    /// There is no reply: [`SessionEvent::WorkspaceFilesChanged`] follows the scan, and
    /// [`SessionEvent::WorkspaceGitChanged`] when something moved.
    RefreshWorkspace {
        server_id: ServerId,
        session_id: SessionId,
        workspace_id: WorkspaceId,
    },
    /// A request about the Server's Tasks (ADR 0068), answered with [`ServerMessage::Task`].
    Task {
        server_id: ServerId,
        request_id: u64,
        command: crate::TaskCommand,
    },
    /// A request about the Device's Teams or a Team run (ADR 0082), answered with
    /// [`ServerMessage::Team`].
    Team {
        server_id: ServerId,
        request_id: u64,
        command: crate::TeamCommand,
    },
    /// The Workspaces whose Team log this connection wants, replacing any earlier set
    /// (ADR 0082); each gets [`ServerMessage::TeamLog`] now and on every change.
    WatchTeamLog {
        workspaces: Vec<WorkspaceId>,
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
pub enum AgentCommand {
    Available,
    List,
    Start {
        name: String,
        kind: crate::AgentKind,
        pane_id: PaneId,
        args: Vec<String>,
        timeout_ms: u64,
    },
    Prompt {
        target: String,
        text: String,
        until: Option<Vec<crate::AgentState>>,
        timeout_ms: u64,
    },
    Wait {
        target: String,
        until: Vec<crate::AgentState>,
        timeout_ms: u64,
    },
    /// Installs, removes or inspects an agent's status hooks on the Server's machine,
    /// where the agents run and their configuration lives.
    Hooks {
        agent: crate::AgentKind,
        action: crate::agent_hooks::HooksAction,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AgentInfo {
    pub pane_id: PaneId,
    pub name: Option<String>,
    pub agent: AgentSnapshot,
    pub launch_pending: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum AgentResponse {
    Available(Vec<crate::agent_discovery::AgentInstallation>),
    List(Vec<AgentInfo>),
    Ready(AgentInfo),
    Hooks(crate::agent_hooks::HooksReport),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AgentError {
    pub code: String,
    pub message: String,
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
    /// names (ADR 0087).
    CreateWorktree {
        parent_workspace_id: WorkspaceId,
        branch: String,
        start: Option<String>,
        setup: WorktreeSetup,
        folder: Option<WorktreeFolder>,
        copy_include: bool,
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
    MoveWorkspace {
        workspace_id: WorkspaceId,
        target_index: u32,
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
/// Server's own `config.toml`. Clients change them through
/// [`ClientMessage::SetServerSettings`] and learn the current values from the Bootstrap
/// and [`SessionEvent::ServerSettingsChanged`].
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ServerSettings {
    /// Program started in new terminals; empty means `default_shell`.
    pub shell: String,
    /// The system default shell this Server resolved, for display only.
    pub default_shell: String,
    /// `[network.proxy]`, saved; Peer-to-peer takes it when the Server starts.
    pub proxy: crate::ProxySetting,
    /// Whether new shells get Condr's shell integration (ADR 0055).
    pub shell_integration: bool,
}

/// One field of [`ServerSettings`] a Client sets.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ServerSetting {
    /// Blank restores the system default.
    Shell(String),
    /// Decides Peer-to-peer reachability: only a local or SSH connection may change it.
    ProxyMode(crate::ProxyMode),
    /// Like `ProxyMode`.
    ProxyUrl(String),
    /// Applies to shells started from now on.
    ShellIntegration(bool),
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

/// A new worktree's folder, `name` in `location`: the Server joins them, since a Client on
/// another platform would join them with its own separator (ADR 0087).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorktreeFolder {
    pub location: PathBuf,
    pub name: String,
}

/// What a new worktree's declared setup does (ADR 0084, ADR 0087).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum WorktreeSetup {
    /// Run it when approved as it reads now; else say why not.
    #[default]
    IfApproved,
    /// Approve and run it: Run setup ticked, with the setup the dialog showed, which the
    /// file must still say; or `--trust`, `None`, whatever the file says.
    Run(Option<String>),
    /// Do not run it, approved or not: Run setup left unticked.
    Skip,
}

/// What a Client may do about a refused Layout request beyond showing its reason.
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
    /// when it arrives while no Client has the Pane focused, cleared when one focuses it
    /// or the Agent moves on.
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
    LayoutRejected {
        server_id: ServerId,
        session_id: SessionId,
        request_id: u64,
        reason: String,
        kind: LayoutRejection,
    },
    LayoutApplied {
        server_id: ServerId,
        session_id: SessionId,
        request_id: u64,
        sequence: u64,
        result: LayoutResult,
    },
    TerminalCopied {
        pane_id: PaneId,
        text: Option<String>,
    },
    /// The reply to [`ClientMessage::ReadPane`]: rows joined by newline, trailing blank
    /// rows dropped.
    PaneText {
        pane_id: PaneId,
        text: String,
    },
    /// The reply to [`ClientMessage::GitDiff`].
    GitDiff {
        request_id: u64,
        workspace_id: WorkspaceId,
        /// Relative to the Workspace root, as requested.
        path: RelativePathBuf,
        result: Result<crate::FileDiff, String>,
    },
    /// The reply to [`ClientMessage::GitOldFile`].
    GitOldFile {
        request_id: u64,
        workspace_id: WorkspaceId,
        /// Relative to the Workspace root, as requested.
        path: RelativePathBuf,
        result: Result<crate::OldFile, String>,
    },
    /// The reply to [`ClientMessage::GitLog`].
    GitLog {
        request_id: u64,
        workspace_id: WorkspaceId,
        result: Result<crate::GitLog, String>,
    },
    /// The reply to [`ClientMessage::GitCommit`].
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
    /// The reply to [`ClientMessage::WorktreeSetupStatus`]: `running`, `succeeded`,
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
    /// The reply to [`ClientMessage::WorktreeRemoval`].
    WorktreeRemoval {
        request_id: u64,
        workspace_id: WorkspaceId,
        result: Result<RemovalPreview, String>,
    },
    /// The reply to [`ClientMessage::RepositorySettings`] and
    /// [`ClientMessage::SaveRepositorySettings`].
    RepositorySettings {
        request_id: u64,
        workspace_id: WorkspaceId,
        result: Result<RepositorySettings, String>,
    },
    /// The reply to [`ClientMessage::GitBranches`].
    GitBranches {
        request_id: u64,
        workspace_id: WorkspaceId,
        result: Result<crate::GitBranches, String>,
    },
    /// The reply to [`ClientMessage::GitCommitBranches`]: full ref names.
    GitCommitBranches {
        request_id: u64,
        workspace_id: WorkspaceId,
        commit: String,
        result: Result<Vec<String>, String>,
    },
    /// The reply to [`ClientMessage::ListDirectory`].
    Directory {
        request_id: u64,
        workspace_id: WorkspaceId,
        /// Relative to the Workspace root, as requested.
        path: RelativePathBuf,
        result: Result<crate::DirectoryListing, String>,
    },
    /// The reply to [`ClientMessage::ReadFile`].
    FileContent {
        request_id: u64,
        workspace_id: WorkspaceId,
        /// Relative to the Workspace root, as requested.
        path: RelativePathBuf,
        result: Result<crate::FileContent, String>,
    },
    /// The reply to [`ClientMessage::MutateFile`].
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
    AgentResult {
        result: Result<AgentResponse, AgentError>,
    },
    /// The reply to [`ClientMessage::Task`].
    Task {
        request_id: u64,
        result: Result<crate::TaskResponse, crate::TaskError>,
    },
    /// The reply to [`ClientMessage::Team`].
    Team {
        request_id: u64,
        result: Result<crate::TeamResponse, crate::TeamError>,
    },
    /// A watched Workspace's Team log changed (ADR 0082).
    TeamLog(crate::TeamLogUpdate),
    /// A program in the Pane copied text with OSC 52; every subscribed client receives it.
    TerminalClipboard {
        pane_id: PaneId,
        text: String,
    },
    ServerStopping,
    ServerAdmin(ServerAdminResponse),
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

#[derive(Clone, Debug, PartialEq)]
pub enum ServerAdminResponse {
    Status {
        listen: Option<String>,
        /// `[server.p2p] enabled` as saved, like `listen`; a bind that failed is one of
        /// `recent_errors`.
        p2p: bool,
        connected: Vec<String>,
        /// The Server's [`crate::build_identity`].
        version: String,
        uptime_secs: u64,
        workspaces: u32,
        tabs: u32,
        panes: u32,
        agents: u32,
        /// Subscribed clients (GUIs and CLIs holding a live subscription).
        clients: u32,
        /// Streams open now (ADR 0061); Stream connections are not clients.
        streams: u32,
        /// Newest last; `warn` and `error` records the Server kept in memory.
        recent_errors: Vec<ServerLogRecord>,
        /// What this Server process bound at startup; differs from `listen` and `p2p`
        /// until a restart applies the saved values.
        running_listen: Option<String>,
        running_p2p: bool,
        /// Saved and running `[network.proxy]`, like `listen`.
        proxy: crate::ProxySetting,
        running_proxy: crate::ProxySetting,
    },
    ListenSaved {
        listen: Option<String>,
    },
    P2pSaved {
        enabled: bool,
    },
    Clients {
        clients: Vec<ServerClientInfo>,
        connected: Vec<String>,
    },
    /// One invite, printed for every enabled transport (ADR 0026).
    Invite {
        /// `tcp://<id>.<invite>@<host>:<port>` when a TCP listener is configured.
        tcp: Option<String>,
        /// `p2p://<id>.<invite>` when Peer-to-peer is enabled.
        p2p: Option<String>,
        expires_in_secs: u64,
        /// What a new device might dial for the TCP link's `<host>`, most likely first
        /// (ADR 0040): this machine's addresses, since a Server listening on `0.0.0.0`
        /// cannot know which one another device reaches. Empty without a TCP link.
        hosts: Vec<String>,
        /// The Invite's pairing code (ADR 0098), `K7QF-2M9X`; `None` from a Server that
        /// predates it, or once five wrong tries retired it.
        code: Option<String>,
        /// Whether Condr Cloud holds the code's slot, so a code without an address is found.
        code_registered: bool,
    },
    Revoked {
        disconnected: u32,
    },
}
