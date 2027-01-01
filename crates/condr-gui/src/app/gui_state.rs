//! The GUI's own window state (ADR 0023): what this Client showed when it last ran, so the
//! next run opens the same way. Everything here is Client presentation; the Server never
//! sees it and `config.toml` never carries it. Stored as one protobuf message (ADR 0028), in
//! the platform state directory, rewritten whole after every change with a debounce.

use super::*;
use condr_core::chat::MessagePart;
use prost::Message as _;
use std::fs;
use std::path::Path;

pub(super) const STATE_FILE_NAME: &str = "condr-gui.state";
pub(super) const STATE_SAVE_DEBOUNCE: Duration = Duration::from_millis(500);
/// Far above any real state, the Chats' drafts included; a file past it is someone else's.
const MAX_STATE_BYTES: usize = 8 * 1024 * 1024;

/// What startup read: where the file is, and what it said. A `None` path never writes.
#[derive(Clone, Debug, Default)]
pub(super) struct LoadedState {
    pub path: Option<PathBuf>,
    pub state: GuiState,
}

impl LoadedState {
    pub(super) fn read(path: Option<PathBuf>) -> Self {
        let state = GuiState::read(path.as_deref());
        Self { path, state }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct GuiState {
    pub window: Option<WindowState>,
    /// The main window's sidebars, the Agents section's height, fold and order among
    /// them (ADR 0067, ADR 0074).
    pub sidebars: Sidebars,
    /// Diff Panes show one column rather than two (ADR 0046).
    pub diff_unified: bool,
    /// Where Git Graph's dividers were last dragged (ADR 0081).
    pub git_graph: super::git_graph::GitGraphLayout,
    /// The Device whose Workspace the window showed.
    pub active_server: Option<ServerId>,
    /// Keyed by the Server's own id, which outlives connection order, Device renames
    /// and Server restarts; a Server never seen again keeps its entry.
    pub servers: HashMap<ServerId, ServerState>,
    /// The detached windows (ADR 0043), each opened again once its Server bootstraps.
    pub detached: Vec<DetachedWindowState>,
    /// Whether the main window showed Tasks mode, and how Tasks shows, wherever it does
    /// (ADR 0068, ADR 0069).
    pub tasks_open: bool,
    pub tasks: super::tasks::TasksPrefs,
    /// The Tasks window, opened again after the main window (ADR 0069).
    pub tasks_window: Option<TasksWindowState>,
    /// "Process Is Running" said not to ask again: running a configuration that runs
    /// stops it first (ADR 0088).
    pub rerun_without_asking: bool,
    /// First-run setup opened on this computer, or was found not needed (ADR 0105).
    pub first_run_shown: bool,
    /// The Agent last chosen for a Chat, which a new one gets where it is installed
    /// (ADR 0115).
    pub chat_agent: Option<AgentKind>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct TasksWindowState {
    pub window: WindowState,
    /// macOS places a window relative to its display, so the display comes back too.
    pub display: Option<u64>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct DetachedWindowState {
    pub server: ServerId,
    pub scope: SavedScope,
    pub window: WindowState,
    /// macOS places a window relative to its display, so the display comes back too.
    pub display: Option<u64>,
}

/// A detached window's unit, by the ids the Snapshot persists, never by `ConnectionKey`,
/// which is numbered by load order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum SavedScope {
    Device,
    Workspace(WorkspaceId),
    Tab(TabId),
}

/// A Device's view as its connection holds it (`ServerConnection`), and the choices the
/// file keeps for its Server.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct ServerState {
    pub view_workspace: Option<WorkspaceId>,
    pub workspaces: HashMap<WorkspaceId, WorkspaceView>,
    /// Folded in the left sidebar, its Workspaces hidden.
    pub folded: bool,
    /// Where New Worktree last put a repository's worktree, by the repository's Root
    /// (ADR 0087).
    pub worktree_locations: HashMap<PathBuf, PathBuf>,
    /// The run configuration the Run widget last picked, by the repository's Root
    /// (ADR 0088).
    pub run_selections: HashMap<PathBuf, String>,
    /// What is written in each Chat and not sent yet (ADR 0115).
    pub drafts: HashMap<PaneId, Vec<MessagePart>>,
}

impl ServerState {
    /// What `connection` shows now, beside the choices `remembered` keeps for its Server.
    pub(super) fn of(connection: &ServerConnection, remembered: Option<&ServerState>) -> Self {
        Self {
            view_workspace: connection.view_workspace,
            workspaces: connection.workspace_views.clone(),
            folded: connection.folded,
            drafts: connection.chats.drafts.clone(),
            ..remembered.cloned().unwrap_or_default()
        }
    }

    /// Puts this back on `connection`, which just bootstrapped for the first time this run:
    /// what its Session no longer has is skipped, a fold already made stays, and a Tab
    /// that closed leaves the Workspace's view on its own.
    pub(super) fn restore(&self, connection: &mut ServerConnection) {
        connection.folded |= self.folded;
        let Some(session) = connection.model.session() else {
            return;
        };
        for (workspace_id, saved) in &self.workspaces {
            let Some(workspace) = session.workspace(*workspace_id) else {
                continue;
            };
            let Some(view) = connection.workspace_views.get_mut(workspace_id) else {
                continue;
            };
            *view = WorkspaceView {
                tab: saved
                    .tab
                    .filter(|tab_id| workspace.tab(*tab_id).is_some())
                    .or(view.tab),
                right_sidebar_view: saved.right_sidebar_view.or(view.right_sidebar_view),
                against_base: saved.against_base || view.against_base,
                ..*saved
            };
        }
        for (pane_id, draft) in &self.drafts {
            if session
                .pane(*pane_id)
                .is_some_and(|pane| pane.chat().is_some() || pane.group().is_some())
            {
                connection
                    .chats
                    .drafts
                    .entry(*pane_id)
                    .or_insert_with(|| draft.clone());
            }
        }
        if let Some(workspace_id) = self.view_workspace {
            connection.set_view(workspace_id, None);
        }
    }
}

/// GPUI's `WindowBounds` with plain numbers, since it has no serde of its own.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum WindowState {
    Windowed(WindowRect),
    /// The rectangle is the restore size, as GPUI keeps it.
    Maximized(WindowRect),
    Fullscreen(WindowRect),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct WindowRect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl From<Bounds<Pixels>> for WindowRect {
    fn from(bounds: Bounds<Pixels>) -> Self {
        Self {
            x: bounds.origin.x.into(),
            y: bounds.origin.y.into(),
            width: bounds.size.width.into(),
            height: bounds.size.height.into(),
        }
    }
}

impl From<WindowRect> for Bounds<Pixels> {
    fn from(rect: WindowRect) -> Self {
        Bounds::new(
            point(px(rect.x), px(rect.y)),
            size(px(rect.width), px(rect.height)),
        )
    }
}

impl From<WindowBounds> for WindowState {
    fn from(bounds: WindowBounds) -> Self {
        match bounds {
            WindowBounds::Windowed(bounds) => Self::Windowed(bounds.into()),
            WindowBounds::Maximized(bounds) => Self::Maximized(bounds.into()),
            WindowBounds::Fullscreen(bounds) => Self::Fullscreen(bounds.into()),
        }
    }
}

impl WindowState {
    pub(super) fn rect(self) -> WindowRect {
        match self {
            Self::Windowed(rect) | Self::Maximized(rect) | Self::Fullscreen(rect) => rect,
        }
    }

    /// The bounds to open with: the saved ones when their centre is still on a display,
    /// else the default centred window (a monitor was unplugged, or the state came from
    /// another machine). A maximized or fullscreen window stays so either way.
    pub(super) fn window_bounds(self, default_size: Size<Pixels>, cx: &App) -> WindowBounds {
        let displays: Vec<Bounds<Pixels>> = cx
            .displays()
            .iter()
            .map(|display| display.bounds())
            .collect();
        let rect: Bounds<Pixels> = if on_a_display(self.rect(), &displays) {
            self.rect().into()
        } else {
            match WindowBounds::centered(None, default_size, cx) {
                WindowBounds::Windowed(bounds)
                | WindowBounds::Maximized(bounds)
                | WindowBounds::Fullscreen(bounds) => bounds,
            }
        };
        match self {
            Self::Windowed(_) => WindowBounds::Windowed(rect),
            Self::Maximized(_) => WindowBounds::Maximized(rect),
            Self::Fullscreen(_) => WindowBounds::Fullscreen(rect),
        }
    }
}

/// Whether a window at `rect` would have its centre on one of `displays`; a rect with no
/// size counts as off-screen. No displays at all (a headless test) keeps the rect.
fn on_a_display(rect: WindowRect, displays: &[Bounds<Pixels>]) -> bool {
    if rect.width <= 0. || rect.height <= 0. {
        return false;
    }
    if displays.is_empty() {
        return true;
    }
    let centre = point(px(rect.x + rect.width / 2.), px(rect.y + rect.height / 2.));
    displays.iter().any(|display| display.contains(&centre))
}

impl GuiState {
    pub(super) fn default_path() -> Option<PathBuf> {
        condr_core::state_directory().map(|directory| directory.join(STATE_FILE_NAME))
    }

    /// A missing or unreadable file is an empty state: this is a convenience, never a
    /// reason to refuse to start.
    pub(super) fn read(path: Option<&Path>) -> Self {
        let Some(path) = path else {
            return Self::default();
        };
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Self::default();
            }
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "GUI state unreadable; starting fresh");
                return Self::default();
            }
        };
        match Self::from_bytes(&bytes) {
            Ok(state) => state,
            Err(error) => {
                tracing::warn!(path = %path.display(), %error, "GUI state undecodable; starting fresh");
                Self::default()
            }
        }
    }

    /// Writes the whole state through a sibling temporary file and a rename, so a crash
    /// mid-write leaves the previous state, not a torn one.
    pub(super) fn write(&self, path: &Path) -> std::io::Result<()> {
        let bytes = self
            .to_bytes()
            .map_err(|error| std::io::Error::other(error.to_string()))?;
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            fs::create_dir_all(parent)?;
        }
        let temporary = path.with_extension("state.tmp");
        fs::write(&temporary, bytes)?;
        fs::rename(&temporary, path)
    }

    fn to_bytes(&self) -> Result<Vec<u8>, String> {
        let wire = wire::GuiState::from(self);
        if wire.encoded_len() > MAX_STATE_BYTES {
            return Err(format!("GUI state exceeds {MAX_STATE_BYTES} bytes"));
        }
        Ok(wire.encode_to_vec())
    }

    fn from_bytes(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_STATE_BYTES {
            return Err(format!("GUI state exceeds {MAX_STATE_BYTES} bytes"));
        }
        wire::GuiState::decode(bytes)
            .map(Self::from)
            .map_err(|error| error.to_string())
    }
}

/// The file's protobuf shape. Private to the GUI, so it is declared here rather than in
/// `proto/`: nothing else reads it. A value this build does not know is dropped, which
/// costs a window position or a sidebar choice at most.
mod wire {
    use super::super::git_graph::GitGraphLayout;
    use super::super::left_sidebar::AgentsOrder;
    use super::super::tasks::{TasksDensity, TasksLayout, TasksPrefs, TasksScope};
    use super::{
        DetachedWindowState, RightSidebarView, SavedScope, Sidebars, TasksWindowState, WindowRect,
        WindowState,
    };
    use condr_core::chat::{ChatImage, MessagePart};
    use condr_core::protocol::ServerId;
    use condr_core::{AgentKind, PaneId, TabId, WorkspaceId};
    use gpui_kit::px;
    use std::collections::HashMap;

    #[derive(Clone, PartialEq, prost::Message)]
    pub(super) struct GuiState {
        #[prost(message, optional, tag = "1")]
        window: Option<Window>,
        #[prost(float, optional, tag = "2")]
        sidebar_width: Option<f32>,
        #[prost(bool, tag = "3")]
        sidebar_collapsed: bool,
        #[prost(float, optional, tag = "4")]
        right_sidebar_width: Option<f32>,
        #[prost(uint64, optional, tag = "5")]
        active_server: Option<u64>,
        #[prost(map = "uint64, message", tag = "6")]
        servers: HashMap<u64, Server>,
        #[prost(bool, tag = "7")]
        diff_unified: bool,
        #[prost(message, repeated, tag = "8")]
        detached: Vec<Detached>,
        #[prost(float, optional, tag = "9")]
        agents_height: Option<f32>,
        #[prost(bool, tag = "10")]
        agents_collapsed: bool,
        #[prost(message, optional, tag = "11")]
        tasks: Option<Tasks>,
        #[prost(message, optional, tag = "12")]
        tasks_window: Option<TasksWindow>,
        /// The Agents section by state, and in the tree's order (ADR 0074).
        #[prost(bool, tag = "13")]
        agents_by_state: bool,
        #[prost(bool, tag = "14")]
        agents_tree_order: bool,
        #[prost(message, optional, tag = "15")]
        git_graph: Option<GitGraph>,
        #[prost(bool, tag = "16")]
        rerun_without_asking: bool,
        #[prost(bool, tag = "17")]
        first_run_shown: bool,
        #[prost(string, optional, tag = "18")]
        chat_agent: Option<String>,
    }

    /// Git Graph's dividers (ADR 0081), in logical pixels.
    #[derive(Clone, PartialEq, prost::Message)]
    struct GitGraph {
        #[prost(float, optional, tag = "1")]
        branches_width: Option<f32>,
        #[prost(float, optional, tag = "2")]
        commit_width: Option<f32>,
        #[prost(float, optional, tag = "3")]
        details_height: Option<f32>,
    }

    /// The Tasks window (ADR 0069).
    #[derive(Clone, PartialEq, prost::Message)]
    struct TasksWindow {
        #[prost(message, optional, tag = "1")]
        window: Option<Window>,
        #[prost(uint64, optional, tag = "2")]
        display: Option<u64>,
    }

    /// Tasks mode (ADR 0068); every field's zero is its default.
    #[derive(Clone, PartialEq, prost::Message)]
    struct Tasks {
        #[prost(bool, tag = "1")]
        on: bool,
        #[prost(bool, tag = "2")]
        list: bool,
        #[prost(bool, tag = "3")]
        compact: bool,
        /// One bit per column, in Tasks mode's column order.
        #[prost(uint32, tag = "4")]
        folded: u32,
        /// A Device's or a Workspace's scope; neither is All.
        #[prost(uint64, optional, tag = "5")]
        scope_server: Option<u64>,
        #[prost(uint64, optional, tag = "6")]
        scope_workspace: Option<u64>,
        /// Thousandths of the Board's height and of the List's width.
        #[prost(uint32, optional, tag = "7")]
        split_board: Option<u32>,
        #[prost(uint32, optional, tag = "8")]
        split_list: Option<u32>,
    }

    /// `kind` 1 Device, 2 Workspace, 3 Tab; `id` names the Workspace or the Tab.
    #[derive(Clone, PartialEq, prost::Message)]
    struct Detached {
        #[prost(uint64, tag = "1")]
        server: u64,
        #[prost(uint32, tag = "2")]
        kind: u32,
        #[prost(uint64, optional, tag = "3")]
        id: Option<u64>,
        #[prost(message, optional, tag = "4")]
        window: Option<Window>,
        #[prost(uint64, optional, tag = "5")]
        display: Option<u64>,
    }

    fn window_to_wire(window: WindowState) -> Window {
        let (mode, rect) = match window {
            WindowState::Windowed(rect) => (1, rect),
            WindowState::Maximized(rect) => (2, rect),
            WindowState::Fullscreen(rect) => (3, rect),
        };
        Window {
            mode,
            x: rect.x,
            y: rect.y,
            width: rect.width,
            height: rect.height,
        }
    }

    fn window_from_wire(window: Window) -> Option<WindowState> {
        let rect = WindowRect {
            x: window.x,
            y: window.y,
            width: window.width,
            height: window.height,
        };
        match window.mode {
            1 => Some(WindowState::Windowed(rect)),
            2 => Some(WindowState::Maximized(rect)),
            3 => Some(WindowState::Fullscreen(rect)),
            _ => None,
        }
    }

    /// `mode` 1 windowed, 2 maximized, 3 fullscreen.
    #[derive(Clone, PartialEq, prost::Message)]
    struct Window {
        #[prost(uint32, tag = "1")]
        mode: u32,
        #[prost(float, tag = "2")]
        x: f32,
        #[prost(float, tag = "3")]
        y: f32,
        #[prost(float, tag = "4")]
        width: f32,
        #[prost(float, tag = "5")]
        height: f32,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    struct Server {
        #[prost(uint64, optional, tag = "1")]
        view_workspace: Option<u64>,
        #[prost(map = "uint64, message", tag = "2")]
        workspaces: HashMap<u64, Workspace>,
        #[prost(bool, tag = "3")]
        folded: bool,
        #[prost(map = "string, string", tag = "4")]
        worktree_locations: HashMap<String, String>,
        #[prost(map = "string, string", tag = "5")]
        run_selections: HashMap<String, String>,
        /// By Pane.
        #[prost(map = "uint64, message", tag = "6")]
        drafts: HashMap<u64, Draft>,
    }

    /// A message being written in a Chat (ADR 0115).
    #[derive(Clone, PartialEq, prost::Message)]
    struct Draft {
        #[prost(message, repeated, tag = "1")]
        parts: Vec<DraftPart>,
    }

    /// `kind` 1 text, 2 a file and 3 a folder of the Workspace, 4 a file of the Device, 5 an
    /// image by its id; `text` is what it says or names.
    #[derive(Clone, PartialEq, prost::Message)]
    struct DraftPart {
        #[prost(uint32, tag = "1")]
        kind: u32,
        #[prost(string, tag = "2")]
        text: String,
        #[prost(string, optional, tag = "3")]
        image_mime: Option<String>,
        #[prost(string, optional, tag = "4")]
        image_name: Option<String>,
        #[prost(uint64, optional, tag = "5")]
        image_bytes: Option<u64>,
    }

    fn part_to_wire(part: &MessagePart) -> DraftPart {
        let (kind, text) = match part {
            MessagePart::Text(text) => (1, text.clone()),
            MessagePart::Reference { path, folder } => {
                (if *folder { 3 } else { 2 }, path.to_string())
            }
            MessagePart::File(path) => (4, path.clone()),
            MessagePart::Image(image) => {
                return DraftPart {
                    kind: 5,
                    text: image.id.clone(),
                    image_mime: Some(image.mime.clone()),
                    image_name: image.name.clone(),
                    image_bytes: Some(image.bytes),
                };
            }
        };
        DraftPart {
            kind,
            text,
            ..DraftPart::default()
        }
    }

    fn part_from_wire(part: DraftPart) -> Option<MessagePart> {
        Some(match part.kind {
            1 => MessagePart::Text(part.text),
            2 | 3 => MessagePart::Reference {
                path: part.text.into(),
                folder: part.kind == 3,
            },
            4 => MessagePart::File(part.text),
            5 => MessagePart::Image(ChatImage {
                id: part.text,
                mime: part.image_mime?,
                name: part.image_name,
                bytes: part.image_bytes.unwrap_or_default(),
            }),
            _ => return None,
        })
    }

    /// `right_sidebar_view` 1 Changes, 2 Files, 3 Git History.
    #[derive(Clone, PartialEq, prost::Message)]
    struct Workspace {
        #[prost(uint64, optional, tag = "1")]
        view_tab: Option<u64>,
        #[prost(bool, tag = "2")]
        sidebar_open: bool,
        #[prost(bool, tag = "3")]
        right_sidebar_open: bool,
        #[prost(uint32, optional, tag = "4")]
        right_sidebar_view: Option<u32>,
        #[prost(bool, tag = "5")]
        against_base: bool,
    }

    impl From<&super::GuiState> for GuiState {
        fn from(state: &super::GuiState) -> Self {
            Self {
                window: state.window.map(window_to_wire),
                detached: state
                    .detached
                    .iter()
                    .map(|detached| {
                        let (kind, id) = match detached.scope {
                            SavedScope::Device => (1, None),
                            SavedScope::Workspace(workspace_id) => (2, Some(workspace_id.as_u64())),
                            SavedScope::Tab(tab_id) => (3, Some(tab_id.as_u64())),
                        };
                        Detached {
                            server: detached.server.0,
                            kind,
                            id,
                            window: Some(window_to_wire(detached.window)),
                            display: detached.display,
                        }
                    })
                    .collect(),
                sidebar_width: Some(state.sidebars.width.into()),
                sidebar_collapsed: state.sidebars.collapsed,
                agents_height: state.sidebars.agents_height.map(Into::into),
                agents_collapsed: state.sidebars.agents_collapsed,
                agents_by_state: state.sidebars.agents_order.by_state,
                agents_tree_order: state.sidebars.agents_order.tree_order,
                tasks: Some({
                    let (scope_server, scope_workspace) = match state.tasks.scope {
                        TasksScope::All => (None, None),
                        TasksScope::Device(server) => (Some(server.0), None),
                        TasksScope::Workspace(server, workspace_id) => {
                            (Some(server.0), Some(workspace_id.as_u64()))
                        }
                    };
                    Tasks {
                        on: state.tasks_open,
                        list: state.tasks.layout == TasksLayout::List,
                        compact: state.tasks.density == TasksDensity::Compact,
                        folded: state.tasks.folded.into(),
                        scope_server,
                        scope_workspace,
                        split_board: state.tasks.split_board.map(u32::from),
                        split_list: state.tasks.split_list.map(u32::from),
                    }
                }),
                tasks_window: state.tasks_window.map(|tasks| TasksWindow {
                    window: Some(window_to_wire(tasks.window)),
                    display: tasks.display,
                }),
                right_sidebar_width: Some(state.sidebars.right_width.into()),
                diff_unified: state.diff_unified,
                git_graph: Some(GitGraph {
                    branches_width: state.git_graph.branches_width,
                    commit_width: state.git_graph.commit_width,
                    details_height: state.git_graph.details_height,
                }),
                active_server: state.active_server.map(|server| server.0),
                rerun_without_asking: state.rerun_without_asking,
                first_run_shown: state.first_run_shown,
                chat_agent: state.chat_agent.map(|agent| agent.id().to_owned()),
                servers: state
                    .servers
                    .iter()
                    .map(|(server, state)| {
                        let workspaces = state
                            .workspaces
                            .iter()
                            .map(|(workspace, state)| {
                                let workspace_state = Workspace {
                                    view_tab: state.tab.map(TabId::as_u64),
                                    sidebar_open: state.sidebar_open,
                                    right_sidebar_open: state.right_sidebar_open,
                                    right_sidebar_view: state.right_sidebar_view.map(|view| {
                                        match view {
                                            RightSidebarView::Changes => 1,
                                            RightSidebarView::Files => 2,
                                            RightSidebarView::GitHistory => 3,
                                        }
                                    }),
                                    against_base: state.against_base,
                                };
                                (workspace.as_u64(), workspace_state)
                            })
                            .collect();
                        let server_state = Server {
                            view_workspace: state.view_workspace.map(WorkspaceId::as_u64),
                            workspaces,
                            folded: state.folded,
                            worktree_locations: state
                                .worktree_locations
                                .iter()
                                .map(|(repository, location)| {
                                    (
                                        repository.to_string_lossy().into_owned(),
                                        location.to_string_lossy().into_owned(),
                                    )
                                })
                                .collect(),
                            run_selections: state
                                .run_selections
                                .iter()
                                .map(|(repository, name)| {
                                    (repository.to_string_lossy().into_owned(), name.clone())
                                })
                                .collect(),
                            drafts: state
                                .drafts
                                .iter()
                                .map(|(pane, parts)| {
                                    let parts = parts.iter().map(part_to_wire).collect();
                                    (pane.as_u64(), Draft { parts })
                                })
                                .collect(),
                        };
                        (server.0, server_state)
                    })
                    .collect(),
            }
        }
    }

    impl From<GuiState> for super::GuiState {
        fn from(state: GuiState) -> Self {
            Self {
                window: state.window.and_then(window_from_wire),
                detached: state
                    .detached
                    .into_iter()
                    .filter_map(|detached| {
                        let scope = match (detached.kind, detached.id) {
                            (1, _) => SavedScope::Device,
                            (2, Some(id)) => SavedScope::Workspace(WorkspaceId::from_u64(id)),
                            (3, Some(id)) => SavedScope::Tab(TabId::from_u64(id)),
                            _ => return None,
                        };
                        Some(DetachedWindowState {
                            server: ServerId(detached.server),
                            scope,
                            window: window_from_wire(detached.window?)?,
                            display: detached.display,
                        })
                    })
                    .collect(),
                sidebars: {
                    let defaults = Sidebars::default();
                    Sidebars {
                        width: state.sidebar_width.map_or(defaults.width, px),
                        collapsed: state.sidebar_collapsed,
                        agents_height: state.agents_height.map(px),
                        agents_collapsed: state.agents_collapsed,
                        agents_order: AgentsOrder {
                            by_state: state.agents_by_state,
                            tree_order: state.agents_tree_order,
                        },
                        right_width: state.right_sidebar_width.map_or(defaults.right_width, px),
                    }
                },
                tasks_open: state.tasks.as_ref().is_some_and(|tasks| tasks.on),
                tasks: state
                    .tasks
                    .map_or_else(TasksPrefs::default, |tasks| TasksPrefs {
                        layout: if tasks.list {
                            TasksLayout::List
                        } else {
                            TasksLayout::Board
                        },
                        density: if tasks.compact {
                            TasksDensity::Compact
                        } else {
                            TasksDensity::Cards
                        },
                        scope: match (tasks.scope_server, tasks.scope_workspace) {
                            (Some(server), Some(workspace_id)) => TasksScope::Workspace(
                                ServerId(server),
                                WorkspaceId::from_u64(workspace_id),
                            ),
                            (Some(server), None) => TasksScope::Device(ServerId(server)),
                            _ => TasksScope::All,
                        },
                        folded: u8::try_from(tasks.folded).unwrap_or_default(),
                        split_board: tasks
                            .split_board
                            .and_then(|split| u16::try_from(split).ok()),
                        split_list: tasks.split_list.and_then(|split| u16::try_from(split).ok()),
                    }),
                tasks_window: state.tasks_window.and_then(|tasks| {
                    Some(TasksWindowState {
                        window: window_from_wire(tasks.window?)?,
                        display: tasks.display,
                    })
                }),
                diff_unified: state.diff_unified,
                git_graph: state
                    .git_graph
                    .map_or_else(GitGraphLayout::default, |layout| GitGraphLayout {
                        branches_width: layout.branches_width,
                        commit_width: layout.commit_width,
                        details_height: layout.details_height,
                    }),
                active_server: state.active_server.map(ServerId),
                rerun_without_asking: state.rerun_without_asking,
                first_run_shown: state.first_run_shown,
                chat_agent: state
                    .chat_agent
                    .and_then(|id| AgentKind::ALL.into_iter().find(|agent| agent.id() == id)),
                servers: state
                    .servers
                    .into_iter()
                    .map(|(server, state)| {
                        let workspaces = state
                            .workspaces
                            .into_iter()
                            .map(|(workspace, state)| {
                                let workspace_state = super::WorkspaceView {
                                    tab: state.view_tab.map(TabId::from_u64),
                                    sidebar_open: state.sidebar_open,
                                    right_sidebar_open: state.right_sidebar_open,
                                    right_sidebar_view: state.right_sidebar_view.and_then(|view| {
                                        match view {
                                            1 => Some(RightSidebarView::Changes),
                                            2 => Some(RightSidebarView::Files),
                                            3 => Some(RightSidebarView::GitHistory),
                                            _ => None,
                                        }
                                    }),
                                    against_base: state.against_base,
                                };
                                (WorkspaceId::from_u64(workspace), workspace_state)
                            })
                            .collect();
                        let server_state = super::ServerState {
                            view_workspace: state.view_workspace.map(WorkspaceId::from_u64),
                            workspaces,
                            folded: state.folded,
                            worktree_locations: state
                                .worktree_locations
                                .into_iter()
                                .map(|(repository, location)| {
                                    (
                                        std::path::PathBuf::from(repository),
                                        std::path::PathBuf::from(location),
                                    )
                                })
                                .collect(),
                            run_selections: state
                                .run_selections
                                .into_iter()
                                .map(|(repository, name)| {
                                    (std::path::PathBuf::from(repository), name)
                                })
                                .collect(),
                            drafts: state
                                .drafts
                                .into_iter()
                                .map(|(pane, draft)| {
                                    let parts = draft.parts.into_iter().filter_map(part_from_wire);
                                    (PaneId::from_u64(pane), parts.collect())
                                })
                                .collect(),
                        };
                        (ServerId(server), server_state)
                    })
                    .collect(),
            }
        }
    }
}

impl Condr {
    /// Changes a choice the state file keeps and nothing else holds live (ADR 0023), and
    /// has it written.
    pub(super) fn remember(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut GuiState)) {
        change(&mut self.remembered);
        self.schedule_state_save(cx);
    }

    /// Something the state file records changed: rewrite it after a quiet half second.
    /// Cheap to call from every presentation change, so callers need not be selective.
    pub(super) fn schedule_state_save(&mut self, cx: &mut Context<Self>) {
        if self.state_path.is_none() {
            return;
        }
        self.state_save = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(STATE_SAVE_DEBOUNCE).await;
            let _ = this.update(cx, |this, cx| this.save_state_now(cx));
        }));
    }

    /// Writes the current state without waiting; the write itself runs off the main
    /// thread and is awaited on quit.
    pub(super) fn save_state_now(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.state_path.clone() else {
            return;
        };
        let state = self.collect_state();
        self.state_save = Some(cx.background_spawn(async move {
            if let Err(error) = state.write(&path) {
                tracing::warn!(path = %path.display(), %error, "failed to save GUI state");
            }
        }));
    }

    /// Servers with a validated model are written from this Client's current view;
    /// Servers not yet bootstrapped keep what the file had.
    pub(super) fn collect_state(&self) -> GuiState {
        let mut servers = self.remembered.servers.clone();
        let bootstrapped: HashSet<ServerId> = self
            .connections
            .iter()
            .filter(|connection| connection.session().is_some())
            .filter_map(|connection| connection.model.server_id())
            .collect();
        // The detached windows open now, then those of Servers not bootstrapped yet as the
        // file had them.
        let mut detached: Vec<DetachedWindowState> = self.windows[1..]
            .iter()
            .filter_map(|view| {
                let (key, scope) = match view.scope {
                    WindowScope::Main | WindowScope::Tasks => return None,
                    WindowScope::Device(key) => (key, SavedScope::Device),
                    WindowScope::Workspace(key, workspace_id) => {
                        (key, SavedScope::Workspace(workspace_id))
                    }
                    WindowScope::Tab(key, tab_id) => (key, SavedScope::Tab(tab_id)),
                };
                Some(DetachedWindowState {
                    server: self.connection(key)?.model.server_id()?,
                    scope,
                    window: view.bounds,
                    display: view.display.map(u64::from),
                })
            })
            .collect();
        detached.extend(
            self.remembered
                .detached
                .iter()
                .filter(|saved| !bootstrapped.contains(&saved.server))
                .cloned(),
        );
        for connection in &self.connections {
            let (Some(server_id), Some(_)) = (connection.model.server_id(), connection.session())
            else {
                continue;
            };
            let state = ServerState::of(connection, self.remembered.servers.get(&server_id));
            servers.insert(server_id, state);
        }
        GuiState {
            window: Some(self.main_view().bounds),
            sidebars: self.main_view().sidebars,
            // Settings is not kept, but Tasks under it is (ADR 0089).
            tasks_open: match self.main_view().page {
                ContentPage::Settings => self.settings_return == ContentPage::Tasks,
                page => page == ContentPage::Tasks,
            },
            tasks: self.tasks_view().tasks.prefs,
            tasks_window: self
                .windows
                .iter()
                .find(|view| view.scope == WindowScope::Tasks)
                .map(|view| TasksWindowState {
                    window: view.bounds,
                    display: view.display.map(u64::from),
                }),
            diff_unified: self.diff_pane.unified,
            git_graph: self.git_graph.layout,
            // Until the active connection has bootstrapped (a slow first start), the
            // file's answer stands rather than `None`.
            active_server: self
                .active_connection()
                .and_then(|connection| connection.model.server_id())
                .or(self.remembered.active_server),
            servers,
            detached,
            rerun_without_asking: self.remembered.rerun_without_asking,
            first_run_shown: self.remembered.first_run_shown,
            chat_agent: self.remembered.chat_agent,
        }
    }

    /// What the file remembers of this Client as a whole, put back before the first frame:
    /// the main window's sidebars and page, Tasks, the Diff Panes' columns and Git Graph's
    /// dividers.
    pub(super) fn restore_app_state(&mut self) {
        let remembered = &self.remembered;
        let (sidebars, tasks, tasks_open) = (
            remembered.sidebars.restored(),
            remembered.tasks,
            remembered.tasks_open,
        );
        self.diff_pane.unified = remembered.diff_unified;
        self.git_graph.layout = remembered.git_graph;
        let main = self.main_view_mut();
        main.sidebars = sidebars;
        main.tasks.prefs = tasks;
        if tasks_open {
            main.page = ContentPage::Tasks;
        }
    }

    /// The Tasks window, opened after the main window, which then comes forward (ADR 0069).
    pub(super) fn restore_tasks_window(&mut self, cx: &mut Context<Self>) {
        let Some(saved) = self.remembered.tasks_window else {
            return;
        };
        let bounds = saved.window.window_bounds(DEFAULT_WINDOW_SIZE, cx);
        self.open_window(
            WindowScope::Tasks,
            bounds,
            saved.display.map(DisplayId::from),
            cx,
        );
        let main = self.main_window();
        cx.defer(move |cx| {
            let _ = main.update(cx, |_, window, _| window.activate_window());
        });
    }

    /// A Server's first Bootstrap on this run: put its Workspaces back the way the file
    /// remembers them. Ids the Session no longer has are skipped; `set_view` and the
    /// sidebar sync already run before this, so entries exist for every live Workspace.
    pub(super) fn restore_server_state(&mut self, key: ConnectionKey, cx: &mut Context<Self>) {
        let Some(server_id) = self
            .connection(key)
            .filter(|connection| connection.session().is_some())
            .and_then(|connection| connection.model.server_id())
        else {
            return;
        };
        let Some(saved) = self.remembered.servers.get(&server_id).cloned() else {
            return;
        };
        if let Some(connection) = self.connection_mut(key) {
            saved.restore(connection);
        }
        if self.remembered.active_server == Some(server_id) {
            self.active_connection = key;
        }
        self.refresh_target_pane(key);
        self.restore_detached_windows(key, server_id, cx);
    }

    /// After the main window, the detached windows of a Server that just bootstrapped,
    /// whose units it still has; the main window is activated last (ADR 0043).
    fn restore_detached_windows(
        &mut self,
        key: ConnectionKey,
        server_id: ServerId,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = self.connection(key).and_then(ServerConnection::session) else {
            return;
        };
        let scopes: Vec<_> = self
            .remembered
            .detached
            .iter()
            .filter(|saved| saved.server == server_id)
            .filter_map(|saved| {
                let scope = match saved.scope {
                    SavedScope::Device => WindowScope::Device(key),
                    SavedScope::Workspace(workspace_id) => {
                        session.workspace(workspace_id)?;
                        WindowScope::Workspace(key, workspace_id)
                    }
                    SavedScope::Tab(tab_id) => {
                        session.tab(tab_id)?;
                        WindowScope::Tab(key, tab_id)
                    }
                };
                Some((scope, saved.window, saved.display))
            })
            .filter(|(scope, _, _)| self.window_for(*scope).is_none())
            .collect();
        if scopes.is_empty() {
            return;
        }
        for (scope, window, display) in scopes {
            let bounds = window.window_bounds(DEFAULT_WINDOW_SIZE, cx);
            self.open_window(scope, bounds, display.map(DisplayId::from), cx);
        }
        let main = self.main_window();
        cx.defer(move |cx| {
            let _ = main.update(cx, |_, window, _| window.activate_window());
        });
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: the app module's glob brings in GPUI's `#[test]` macro.
    use super::super::left_sidebar::AgentsOrder;
    use super::{
        DetachedWindowState, GuiState, STATE_FILE_NAME, SavedScope, ServerState, Sidebars,
        TasksWindowState, WindowRect, WindowState, on_a_display,
    };
    use crate::app::right_sidebar::RightSidebarView;
    use condr_core::chat::{ChatImage, MessagePart};
    use condr_core::protocol::ServerId;
    use condr_core::{PaneId, TabId, WorkspaceId};
    use gpui_kit::{Bounds, point, px, size};
    use std::collections::HashMap;
    use std::fs;

    #[test]
    fn the_state_survives_a_round_trip_and_an_empty_file_is_the_default() {
        let mut state = GuiState {
            window: Some(WindowState::Maximized(WindowRect {
                x: 10.,
                y: 20.,
                width: 1280.,
                height: 720.,
            })),
            sidebars: Sidebars {
                width: px(250.),
                collapsed: true,
                agents_height: Some(px(180.)),
                agents_collapsed: true,
                agents_order: AgentsOrder {
                    by_state: true,
                    tree_order: true,
                },
                right_width: px(300.),
            },
            rerun_without_asking: true,
            first_run_shown: true,
            tasks_open: true,
            tasks: super::super::tasks::TasksPrefs {
                layout: super::super::tasks::TasksLayout::List,
                density: super::super::tasks::TasksDensity::Compact,
                scope: super::super::tasks::TasksScope::Workspace(
                    ServerId(7),
                    WorkspaceId::from_u64(3),
                ),
                folded: 0b0101,
                split_board: Some(600),
                split_list: None,
            },
            tasks_window: Some(TasksWindowState {
                window: WindowState::Windowed(WindowRect {
                    x: 1920.,
                    y: 0.,
                    width: 1200.,
                    height: 800.,
                }),
                display: Some(2),
            }),
            diff_unified: true,
            git_graph: crate::app::git_graph::GitGraphLayout {
                branches_width: Some(220.),
                commit_width: None,
                details_height: Some(320.),
            },
            active_server: Some(ServerId(7)),
            chat_agent: Some(condr_core::AgentKind::Codex),
            servers: HashMap::new(),
            detached: [
                SavedScope::Device,
                SavedScope::Workspace(WorkspaceId::from_u64(3)),
                SavedScope::Tab(TabId::from_u64(9)),
            ]
            .into_iter()
            .enumerate()
            .map(|(index, scope)| DetachedWindowState {
                server: ServerId(7),
                scope,
                window: WindowState::Windowed(WindowRect {
                    x: 40. * index as f32,
                    y: 30.,
                    width: 900.,
                    height: 600.,
                }),
                display: (index > 0).then_some(index as u64),
            })
            .collect(),
        };
        let mut workspaces = HashMap::new();
        workspaces.insert(
            WorkspaceId::from_u64(3),
            crate::app::server_connection::WorkspaceView {
                tab: Some(TabId::from_u64(9)),
                sidebar_open: true,
                right_sidebar_open: true,
                right_sidebar_view: Some(RightSidebarView::Files),
                against_base: true,
            },
        );
        state.servers.insert(
            ServerId(7),
            ServerState {
                view_workspace: Some(WorkspaceId::from_u64(3)),
                workspaces,
                folded: true,
                worktree_locations: HashMap::from([(
                    std::path::PathBuf::from("/src/api"),
                    std::path::PathBuf::from("/src/worktrees"),
                )]),
                run_selections: HashMap::from([(
                    std::path::PathBuf::from("/src/api"),
                    "dev".to_owned(),
                )]),
                drafts: HashMap::from([(
                    PaneId::from_u64(12),
                    vec![
                        MessagePart::Image(ChatImage {
                            id: "0197".into(),
                            mime: "image/png".into(),
                            name: Some("a.png".into()),
                            bytes: 9,
                        }),
                        MessagePart::Text("see ".into()),
                        MessagePart::Reference {
                            path: "docs".into(),
                            folder: true,
                        },
                        MessagePart::Reference {
                            path: "src/a.rs".into(),
                            folder: false,
                        },
                        MessagePart::File("/tmp/a.txt".into()),
                    ],
                )]),
            },
        );
        let bytes = state.to_bytes().unwrap();
        assert_eq!(GuiState::from_bytes(&bytes).unwrap(), state);
        assert_eq!(GuiState::read(None), GuiState::default());
        assert!(GuiState::from_bytes(b"not a state").is_err());

        let directory = std::env::temp_dir().join(format!(
            "condr-gui-state-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let _ = fs::remove_dir_all(&directory);
        let path = directory.join("nested").join(STATE_FILE_NAME);
        assert_eq!(GuiState::read(Some(&path)), GuiState::default());
        state.write(&path).unwrap();
        assert_eq!(GuiState::read(Some(&path)), state);
        assert!(!path.with_extension("state.tmp").exists());
        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn a_window_off_every_display_falls_back() {
        let displays = [
            Bounds::new(point(px(0.), px(0.)), size(px(1920.), px(1080.))),
            Bounds::new(point(px(1920.), px(0.)), size(px(2560.), px(1440.))),
        ];
        let on_second = WindowRect {
            x: 2000.,
            y: 100.,
            width: 1280.,
            height: 720.,
        };
        let unplugged = WindowRect {
            x: -3000.,
            y: 100.,
            width: 1280.,
            height: 720.,
        };
        let hanging_off = WindowRect {
            x: 1600.,
            y: 900.,
            width: 1280.,
            height: 720.,
        };
        let empty = WindowRect {
            x: 10.,
            y: 10.,
            width: 0.,
            height: 0.,
        };
        assert!(on_a_display(on_second, &displays));
        assert!(!on_a_display(unplugged, &displays));
        // Its centre is on the second display even though its corner is on the first.
        assert!(on_a_display(hanging_off, &displays));
        assert!(!on_a_display(empty, &displays));
        assert!(on_a_display(on_second, &[]));
    }
}
