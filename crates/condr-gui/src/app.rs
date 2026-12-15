mod actions;
mod back_forward;
mod chooser;
mod config;
mod connection;
mod connection_status;
mod dialogs;
mod diff_pane;
mod directory_browser;
mod dock;
mod events;
mod experts;
pub(crate) mod file_icons;
mod format;
mod git_graph;
mod git_marks;
mod gui_state;
mod icons;
mod ime;
mod keymap;
mod left_sidebar;
mod list_row;
#[cfg(unix)]
mod login_environment;
mod navigation;
mod new_workspace;
mod new_worktree;
mod notifications;
mod open_in;
mod outbox;
mod pages;
mod pane_drop;
mod placeholders;
mod ports;
mod power;
mod presentation;
mod preview_pane;
mod right_sidebar;
mod run;
mod search;
mod worktree_dialogs;
mod worktree_removal;
// GPUI renders offscreen on macOS alone.
#[cfg(all(feature = "test-support", target_os = "macos"))]
pub(crate) mod screenshots;
mod server_admin;
mod server_connection;
mod server_management;
mod settings;
mod sidebar_motion;
mod slide;
mod startup;
mod syntax;
mod tasks;
mod team_log;
mod teams;
mod terminal_images;
mod terminal_input;
mod terminal_panel;
mod transfers;
mod updates;
mod viewer_header;
mod viewer_panel;
mod window_view;
mod workspace;
mod workspace_resources;

use crate::assets::{APP_LOGO, CondrAssets};

/// Where the source lives and where the docs start; the About page and the Welcome
/// page both point there.
const REPOSITORY_URL: &str = "https://github.com/condrdev/condr";
const DOCS_URL: &str = "https://condr.dev/docs/start/getting-started";
use crate::terminal_element::{
    HoveredTerminalLink, MarkedText, PreeditLayout, TerminalElement, TerminalElementProps,
    TerminalPalette, TerminalRenderCache, link_at,
};
use condr_client::SessionModel;
use condr_client::frames::ClientTerminal;
use condr_core::agent_hooks::{HooksAction, HooksReport, HooksState};
use condr_core::protocol::{
    AgentCommand, AgentResponse, ClientMessage, LayoutCommand, LayoutResult, RepositoryGitSnapshot,
    RuntimeEpoch, ServerAdminCommand, ServerClientInfo, ServerId, ServerLogRecord, ServerMessage,
    ServerSetting, SessionBootstrap, SessionEvent, SessionId, UnknownMessage, WorkspaceGitSnapshot,
};
use condr_core::{
    AgentAlert, AgentDisplayState, AgentKind, AgentSnapshot, BrowsedDirectory, CommitDetails,
    CommitSummary, DirectoryListing, FileContent, FileDiff, GitLog, PaneDirection, PaneId,
    PaneLayout, ProxyMode, Session, SessionSnapshot, SplitDirection, Tab, TabId, TerminalCommand,
    TerminalKey, TerminalKeyEventKind, TerminalModifiers, TerminalMouseButton, TerminalMouseEvent,
    TerminalMouseTracking, TerminalPosition, TerminalSelection, TerminalSelectionUnit,
    TerminalSize, Viewer, ViewerKind, Workspace, WorkspaceId,
};

/// What a detached window shows of its Tab: the Tab, its Dock projection, and its viewer
/// Panes with what each shows.
type DetachedPresentation = (TabId, Option<PaneLayout>, Vec<(PaneId, Viewer)>);

/// A Tab's viewer Panes and what each shows (ADR 0078).
fn tab_viewers(tab: &Tab) -> Vec<(PaneId, Viewer)> {
    tab.panes()
        .iter()
        .filter_map(|pane| Some((pane.id(), pane.viewer()?.clone())))
        .collect()
}

/// Whether `session` still has Pane `pane_id` and it is a viewer of `kind` (ADR 0078): what
/// a viewer's state outlives only as long as its Pane does.
fn viewer_is(session: Option<&Session>, pane_id: PaneId, kind: ViewerKind) -> bool {
    session
        .and_then(|session| session.pane(pane_id))
        .and_then(condr_core::Pane::viewer)
        .is_some_and(|viewer| viewer.kind() == kind)
}
use condr_server::{
    ClientConnection, ConnectionCancellation, DeviceKey, Endpoint, ServerConfig, TcpEndpoint,
};
use connection::*;
use dialogs::ModalDialogs as _;
#[cfg(test)]
use dialogs::accepted_text_input;
use diff_pane::*;
use directory_browser::{DirectoryBrowser, browser_field, render_directory_browser};
use dock::*;
use git_graph::*;
use gpui_kit::assets::IconName as Glyph;
use gpui_kit::component::badge::Badge;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::dialog::{Cancel, Confirm, DialogFooter};
use gpui_kit::component::dock::{
    AnyDrag, BasePanel, DockArea, DockAreaRenderer, DockEvent, DockLayout, DockPlacement,
    DropTarget as DockDropTarget, PaneRef, PanelEvent, PanelId, PanelInfo, PanelState,
    TabGroupRenderer,
};
use gpui_kit::component::input::{Editor, EditorState, Input, InputEvent, InputState};
use gpui_kit::component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem};
use gpui_kit::component::notification::Notification;
use gpui_kit::component::select::{SearchableVec, Select, SelectEvent, SelectState};
use gpui_kit::component::separator::Separator;
use gpui_kit::component::sidebar::{Sidebar, SidebarCollapsible, SidebarItem};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::theme::{Theme, ThemeMode};
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{
    ActiveTheme as _, Collapsible, Disableable as _, ElementExt as _, Icon, IconName, IconNamed,
    IndexPath, Root, Selectable as _, Sizable as _, StyledExt as _, TitleBar, WindowExt as _,
    h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use ime::TerminalComposition;
use keymap::SHORTCUT_CONTEXT;
#[cfg(test)]
use keymap::TAB_MODIFIER;
use left_sidebar::SidebarEntries;
#[cfg(test)]
use left_sidebar::*;
use new_workspace::{NewWorkspaceDialog, NewWorkspaceWay};
use preview_pane::*;
use relative_path::{RelativePath, RelativePathBuf};
use right_sidebar::*;
use server_admin::{ServerHealth, ServerInvite};
use server_connection::*;
use server_management::AddDeviceDialog;
use settings::{
    Appearance, SettingsView, TerminalFont, apply_appearance, apply_color_schemes,
    apply_terminal_font, sync_theme_with_system,
};
#[cfg(all(test, feature = "test-support"))]
use settings::{
    code_font_size, code_theme_is_dirty, color_scheme_is_dirty, reset_code_theme,
    select_appearance, select_code_theme, select_server_shell, select_settings_device,
    select_settings_page, select_terminal_font_family, select_terminal_font_size,
    selected_appearance, selected_code_theme, server_listen, server_shell, set_proxy_mode,
    set_proxy_url, set_server_listen, step_code_font_size, step_terminal_font_size,
    terminal_font_family, terminal_font_size,
};
use startup::connect_to_server;
#[cfg(test)]
use startup::{connect_to_server_with, lock_exclusively, single_instance_lock_path};
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant};
use terminal_input::{OptionAsMeta, PendingSize, TerminalGeometry};
#[cfg(test)]
use terminal_input::{
    TerminalClipboardShortcut, should_defer_to_character_input, terminal_clipboard_shortcut,
};
use terminal_panel::TerminalPanel;
use updates::{PackageState, UpdateChannel, UpdateCheck, UpdateState, channel_label};
use window_view::{ContentPage, WindowScope, WindowView, workspace_of_tab};
use workspace_resources::WorkspaceResources;

pub(crate) use startup::run;

actions!(
    condr,
    [
        AddServer,
        ReconnectServer,
        NewWorkspace,
        NewTab,
        OpenSettings,
        RenameWorkspace,
        Run,
        EditRunConfigurations,
        RenameTab,
        ClosePane,
        CloseTab,
        CloseWorkspace,
        NextTab,
        PreviousTab,
        SplitRight,
        SplitDown,
        FocusLeft,
        FocusRight,
        FocusUp,
        FocusDown,
        ResizeLeft,
        ResizeRight,
        ResizeUp,
        ResizeDown,
        SwapLeft,
        SwapRight,
        SwapUp,
        SwapDown,
        ToggleZoom,
        Find,
        ToggleSidebar,
        ToggleRightSidebar,
        OpenGitGraph,
        ToggleTasks,
        ToggleExperts,
        TogglePorts,
        NewTask,
        NextWorkspace,
        PreviousWorkspace,
        NextAgent,
        PreviousAgent,
        GoBack,
        GoForward,
        TerminalTab,
        TerminalBackTab,
        QuitApp,
        HideApp,
        HideOtherApps,
        ShowAllApps,
        MinimizeWindow,
        ZoomWindow,
        ToggleFullScreen,
        SaveFile
    ]
);

#[derive(Clone, Debug, PartialEq, Action)]
#[action(namespace = condr, no_json)]
struct ActivateTab {
    index: usize,
}

pub(crate) type ConnectionKey = u64;

const DEFAULT_WINDOW_SIZE: Size<Pixels> = size(px(1280.0), px(720.0));
const CONNECTION_RESULT_BUFFER_CAPACITY: usize = 16;
const SERVER_EVENT_BUFFER_CAPACITY: usize = 256;
/// How often the GUI retries the Server after asking it to restart, and for how long;
/// `condr server restart` itself waits up to 30 s for the old process to let go.
const RESTART_RECONNECT_DELAY: Duration = Duration::from_millis(500);
/// How long an unexpected drop may take to heal before the Workspace says "Reconnecting";
/// a blip that comes back inside this never shows.
const RECONNECT_GRACE: Duration = Duration::from_secs(2);
const RESTART_RECONNECT_TIMEOUT: Duration = Duration::from_secs(45);
/// How long a Ping sent after the machine wakes may go unanswered before the connection
/// counts as gone. Wi-Fi takes a few seconds to come back, so not less.
const WAKE_PROBE_TIMEOUT: Duration = Duration::from_secs(10);
/// Two messages from a newer protocol this close together mean the Server keeps sending
/// what this build cannot read: stop resynchronizing and say to update (ADR 0028).
const UNKNOWN_MESSAGE_WINDOW: Duration = Duration::from_secs(10);
const INITIAL_SIDEBAR_WIDTH: Pixels = px(240.);
const MIN_SIDEBAR_WIDTH: Pixels = px(150.);
const MAX_SIDEBAR_WIDTH: Pixels = px(360.);
const COLLAPSED_SIDEBAR_WIDTH: Pixels = px(48.);
/// The Agents section's heading and one row, the least its handle leaves it (ADR 0067).
const MIN_AGENTS_HEIGHT: Pixels = px(80.);
/// The main window's title bar hosts the Tab strip, so it takes the strip's old height
/// rather than the Kit's default; the Tabs keep the same room above and below.
const WORKSPACE_TITLE_BAR_HEIGHT: Pixels = px(36.);

/// A menu item's icon. The Kit centres it on the label's cap height, which leaves it a
/// pixel above the lowercase most labels are made of; it moves down to meet them.
fn menu_icon(icon: impl Into<Icon>) -> Icon {
    icon.into().relative().top(px(1.))
}

/// The drag payload of the sidebar resize handle; the shell tracks its moves.
#[derive(Clone)]
struct DraggedSidebar;

fn default_window_options(state: Option<gui_state::WindowState>, cx: &App) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(state.map_or_else(
            || WindowBounds::centered(None, DEFAULT_WINDOW_SIZE, cx),
            |state| state.window_bounds(DEFAULT_WINDOW_SIZE, cx),
        )),
        // The window draws its own title bar and owns dragging.
        ..crate::assets::window_options()
    }
}

pub(crate) struct Condr {
    client_config_path: Option<PathBuf>,
    config_save: Option<Task<()>>,
    /// This machine's Device key for TCP Servers, kept in the data directory. `None` when
    /// it could not be loaded or created; TCP Servers are then unavailable rather than
    /// reached with a key an attacker could predict.
    device_key: Option<DeviceKey>,
    /// A failed load must never turn the missing saved list into an empty writeback.
    servers_error: Option<String>,
    /// Whose `~/.ssh/config` the add-device prompts list hosts from.
    ssh_config_home: Option<PathBuf>,
    connections: Vec<ServerConnection>,
    active_connection: ConnectionKey,
    next_connection_key: ConnectionKey,
    connect_results_tx: async_channel::Sender<ConnectionResult>,
    _connect_results_task: Task<()>,
    _size_retry_task: Task<()>,
    dock_surfaces: HashMap<DockSurfaceKey, DockSurface>,
    #[cfg(feature = "test-support")]
    dock_rebuild_count: usize,
    /// How many times the sidebar was built, for the test that frames leave it alone.
    #[cfg(feature = "test-support")]
    sidebar_render_count: std::cell::Cell<usize>,
    /// The Agents that needed the person when last looked, so a folded Needs you unfolds
    /// for one that arrives (ADR 0068).
    tasks_needs_you: HashSet<(ConnectionKey, PaneId)>,
    /// How many times Tasks mode's card area was built (ADR 0068).
    #[cfg(feature = "test-support")]
    tasks_board_render_count: std::cell::Cell<usize>,
    /// The form of a To do Task, or of a new one, which the interaction area shows in
    /// place of a terminal (ADR 0068).
    task_form: Option<tasks::TaskForm>,
    /// Whether To do's Archived list is unfolded; it is fetched each time it unfolds.
    tasks_archived_open: bool,
    /// The Agent a Task was last started with, which Start offers first.
    last_task_agent: Option<AgentKind>,
    panels: HashMap<(ConnectionKey, PaneId), Entity<TerminalPanel>>,
    /// The viewer Panes' panels (ADR 0078), beside the terminals'.
    viewer_panels: HashMap<(ConnectionKey, PaneId), Entity<viewer_panel::ViewerPanel>>,
    /// Every window this Client draws in, the main window first (ADR 0043).
    windows: Vec<WindowView>,
    /// The window last activated, which the keyboard and the reported focus follow.
    last_active: AnyWindowHandle,
    terminal_input: terminal_input::TerminalInputState,
    pending_sizes: HashMap<(ConnectionKey, PaneId), PendingSize>,
    terminal_geometry: HashMap<(ConnectionKey, PaneId), TerminalGeometry>,
    appearance: Appearance,
    fps_monitor: bool,
    /// Whether agent completions in unwatched Panes go to the OS notification center.
    notifications: bool,
    /// Whether the machine is kept from sleeping and blanking while Condr runs.
    keep_awake: bool,
    /// Which rows top the sidebar (ADR 0091).
    sidebar_entries: SidebarEntries,
    updates: UpdateCheck,
    /// The OS request behind `keep_awake`; dropping it lets the machine sleep again.
    /// Windows implements it with `SetThreadExecutionState`, which is per thread: it must
    /// be created and dropped on the GPUI main thread, never from a background task.
    _keep_awake: Option<keepawake::KeepAwake>,
    right_sidebar: RightSidebarState,
    diff_pane: DiffPaneState,
    git_graph: GitGraphState,
    preview_pane: PreviewPaneState,
    /// What the open Root Directory dialog lists for a remote Device; replaced by the
    /// next such dialog, so a closed one is harmless.
    directory_browser: Option<DirectoryBrowser>,
    /// What the open worktree dialog or Task form lists (ADR 0083).
    branch_source: Option<worktree_dialogs::BranchSource>,
    /// The New Worktree form open in its dialog or a Task's Start (ADR 0087).
    new_worktree: Option<Rc<RefCell<new_worktree::NewWorktreeForm>>>,
    /// The Workspace whose Run widget shows its dropdown (ADR 0088).
    run_menu: Option<(ConnectionKey, WorkspaceId)>,
    /// Run Tabs ■ sent Ctrl+C to, whose next ■ closes them while they still run.
    run_stopping: HashSet<(ConnectionKey, PaneId)>,
    /// Configurations ▶ sent that have not been seen running or ending yet, with the
    /// request that sent each: the widget's ▶ spins meanwhile.
    run_starting: HashMap<(ConnectionKey, WorkspaceId, String), u64>,
    /// The open Run Configurations dialog.
    run_configurations: Option<run::RunConfigurationsDialog>,
    /// The open Remove Worktree dialog, and a removal sent from it (ADR 0085).
    worktree_removal: Option<worktree_removal::RemovalDialog>,
    pending_removal: Option<worktree_removal::PendingRemoval>,
    /// The open New Workspace chooser or form (ADR 0059); replaced by the next one.
    new_workspace: Option<NewWorkspaceDialog>,
    add_device: Option<AddDeviceDialog>,
    /// The Ports page's form, made the first time a window opens the page (ADR 0061).
    ports_form: Option<ports::PortsForm>,
    /// The Experts page's Device, selection and form, kept between visits (ADR 0082).
    experts: experts::ExpertsPage,
    /// The Team log messages unfolded past their first lines.
    team_log_unfolded: HashSet<(ConnectionKey, WorkspaceId, u64)>,
    /// Each Team log's scroll, which follows new messages while it is at the bottom.
    team_log_scroll: HashMap<(ConnectionKey, WorkspaceId), ScrollHandle>,
    /// Wakes the GUI when a forward or a Stream connection changes.
    ports_events: Option<async_channel::Sender<()>>,
    /// Where the last download was saved this run; the save dialog opens there.
    last_download_directory: Option<PathBuf>,
    next_transfer_id: u64,
    /// Files dropped onto remote Panes still on their way, by batch (ADR 0096).
    drop_batches: HashMap<u64, transfers::DropBatch>,
    /// Whether the transfer strip lists each file.
    transfer_strip_open: bool,
    sidebar_workspace_open: HashMap<(ConnectionKey, WorkspaceId), Entity<bool>>,
    /// Devices folded in the left sidebar, their Workspaces hidden under the heading.
    sidebar_folded_devices: HashSet<ConnectionKey>,
    terminal_font: TerminalFont,
    /// `[client.keybindings]` as last read or written; `keymap` is what it comes to.
    keybindings: toml::Table,
    keymap: keymap::Keymap,
    /// The window actions last chosen in Search, latest first, by their place
    /// in `keymap::all()`; kept until the GUI quits (ADR 0064).
    recent_actions: Vec<usize>,
    option_as_meta: OptionAsMeta,
    /// `[client] language`, `None` following the system (ADR 0066).
    language: Option<String>,
    /// Each mode's terminal colour scheme, empty for its default (ADR 0062).
    dark_color_scheme: SharedString,
    light_color_scheme: SharedString,
    /// The Preview Pane's font size; it shares the terminal's font family.
    code_font_size: f32,
    /// What "Open in" offers, once the startup scan has reported; `None` hides the button.
    open_targets: Option<Vec<open_in::OpenTarget>>,
    /// The Workspace whose "Open in" launch is in flight; its button shows a spinner.
    opening_workspace: Option<(ConnectionKey, WorkspaceId)>,
    /// The "Open in" target used last: the default for a project without its own choice.
    default_editor: Option<String>,
    custom_editors: Vec<open_in::CustomEditor>,
    /// Each project's "Open in" choice, keyed by its repository root.
    workspace_editors: BTreeMap<PathBuf, String>,
    /// Settings while the main window shows it (ADR 0089), and what it showed before.
    settings: Option<Entity<SettingsView>>,
    settings_return: ContentPage,
    /// Where Settings goes once the repository saves its leave prompt sent come back saved.
    settings_leave: Option<settings::SettingsLeave>,
    /// The pending debounced font save; replacing it cancels the previous one.
    _font_save: Option<Task<()>>,
    /// The same for the Preview and Diff font size.
    _code_font_save: Option<Task<()>>,
    /// Where the Tab, Workspace or Server being dragged would land; drawn as a line.
    drop_target: Option<left_sidebar::DropTarget>,
    /// What the drag in flight would open in a window of its own if released outside its
    /// window; cleared by the next press in case the release never came.
    drag_out: Option<WindowScope>,
    /// Flushes a pending font save when the app quits before the debounce elapses.
    _quit_subscription: Subscription,
    /// Closing the main window quits, taking the detached windows with it (ADR 0043).
    _main_window_closed: Subscription,
    /// The most recent failure given to `report_error`, kept so tests can check it.
    pub(super) last_error: Option<String>,
    _window_appearance_subscription: Subscription,
    /// `syntax::apply_code_theme` writes Kit's theme whenever the code theme can change.
    _theme_subscription: Subscription,
    _system_wake_subscription: Subscription,
    /// The GUI state file (ADR 0023); `None` in tests that want no file.
    state_path: Option<PathBuf>,
    /// The state as read at startup: Servers not yet connected are restored from it when
    /// they bootstrap, and Servers never connected are written back from it unchanged.
    restored_state: gui_state::GuiState,
    /// A view change noticed where no context could schedule the save; `rebuild_dock`
    /// picks it up.
    state_dirty: bool,
    /// The debounce, then the write; awaited on quit like `config_save`.
    state_save: Option<Task<()>>,
}

impl Condr {
    fn new(
        endpoint: Endpoint,
        initial: Option<Result<ClientConnection, String>>,
        config: config::LoadedConfig,
        state: gui_state::LoadedState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let gui_state::LoadedState {
            path: state_path,
            state: restored_state,
        } = state;
        let (connect_results_tx, connect_results_rx) =
            async_channel::bounded(CONNECTION_RESULT_BUFFER_CAPACITY);
        // Closing the main window quits, so it asks what quitting asks (ADR 0045, ADR 0061).
        let owner = cx.weak_entity();
        window.on_window_should_close(cx, move |window, cx| {
            owner
                .update(cx, |this, cx| {
                    if !this.preview_pane.has_unsaved() && this.live_transfers() == 0 {
                        return true;
                    }
                    this.confirm_quit(Box::new(|_, window, _| window.remove_window()), window, cx);
                    false
                })
                .unwrap_or(true)
        });
        let mut connection = ServerConnection::new(1, "Local".into(), endpoint);
        // Without a ready connection the window opens first and connects like any
        // other device, so a slow or absent local Server never holds it back.
        let connect_local = initial.is_none();
        if let Some(initial) = initial
            && let Err(error) = Self::install_connection(&mut connection, initial, window, cx)
        {
            connection.status = ConnectionStatus::Disconnected;
            connection.error = Some(error.into_message());
        }

        let config::LoadedConfig {
            path: client_config_path,
            device_key,
            servers: saved_servers,
            servers_error,
            error: config_error,
            appearance,
            fps_monitor,
            notifications,
            keep_awake,
            sidebar_entries,
            auto_check_updates,
            update_channel,
            terminal_font,
            dark_color_scheme,
            light_color_scheme,
            code_theme,
            code_font_size,
            default_editor,
            custom_editors,
            workspace_editors,
            keybindings,
            option_as_meta,
            language,
        } = config;
        let mut connections = vec![connection];
        for (index, (name, endpoint, auto_connect)) in saved_servers.into_iter().enumerate() {
            let mut connection = ServerConnection::new(index as u64 + 2, name, endpoint);
            connection.auto_connect = auto_connect;
            connections.push(connection);
        }
        let next_connection_key = connections.len() as u64 + 1;

        let mut main_view = WindowView::new(window, WindowScope::Main, cx);
        if let Some(width) = restored_state.sidebar_width {
            main_view.sidebar_width = px(width).max(MIN_SIDEBAR_WIDTH).min(MAX_SIDEBAR_WIDTH);
        }
        main_view.sidebar_collapsed = restored_state.sidebar_collapsed;
        main_view.tasks = restored_state.tasks;
        if restored_state.tasks_open {
            main_view.page = ContentPage::Tasks;
        }
        main_view.agents_height = restored_state
            .agents_height
            .map(|height| px(height).max(MIN_AGENTS_HEIGHT));
        main_view.agents_collapsed = restored_state.agents_collapsed;
        main_view.agents_order = restored_state.agents_order;
        if let Some(width) = restored_state.right_sidebar_width {
            main_view.right_sidebar_width = px(width)
                .max(MIN_RIGHT_SIDEBAR_WIDTH)
                .min(MAX_RIGHT_SIDEBAR_WIDTH);
        }
        let window_appearance_subscription =
            cx.observe_window_appearance(window, |this, window, cx| {
                if this.appearance == Appearance::System {
                    sync_theme_with_system(window, cx);
                    this.send_terminal_colors(None, cx);
                    // The Settings window follows the system too.
                    cx.refresh_windows();
                }
            });
        apply_appearance(appearance, Some(window), cx);
        apply_terminal_font(&terminal_font, cx);
        apply_color_schemes(&dark_color_scheme, &light_color_scheme, cx);
        syntax::set_code_theme(code_theme, cx);
        let theme_subscription = cx.observe_global::<Theme>(|this, cx| {
            this.sync_diff_highlighters(cx);
            this.recolor_change_marks(cx);
        });
        let owner = cx.weak_entity();
        let system_wake_subscription = cx.on_system_wake(move |cx| {
            let _ = owner.update(cx, |this, cx| this.probe_connections(cx));
        });
        let quit_subscription = cx.on_app_quit(|this, cx| {
            this.cancel_transfers_before_quit();
            // A change made less than a debounce before quitting is still saved.
            if this._font_save.is_some() {
                this.save_terminal_font(cx);
            }
            if this._code_font_save.is_some() {
                this.save_code_font_size(cx);
            }
            let pending = this.config_save.take();
            this.save_state_now(cx);
            let pending_state = this.state_save.take();
            async move {
                if let Some(pending) = pending {
                    pending.await;
                }
                if let Some(pending) = pending_state {
                    pending.await;
                }
            }
        });
        let main_window = window.window_handle();
        let main_window_closed = cx.on_window_closed(move |cx, _| {
            if !cx.windows().contains(&main_window) {
                cx.quit();
            }
        });
        let mut this = Self {
            client_config_path,
            config_save: None,
            device_key,
            servers_error,
            // Tests never list the developer's own hosts.
            ssh_config_home: if cfg!(test) {
                None
            } else {
                std::env::home_dir()
            },
            connections,
            active_connection: 1,
            next_connection_key,
            connect_results_tx,
            _connect_results_task: Task::ready(()),
            _size_retry_task: Task::ready(()),
            dock_surfaces: HashMap::new(),
            #[cfg(feature = "test-support")]
            dock_rebuild_count: 0,
            #[cfg(feature = "test-support")]
            sidebar_render_count: std::cell::Cell::new(0),
            tasks_needs_you: HashSet::new(),
            #[cfg(feature = "test-support")]
            tasks_board_render_count: std::cell::Cell::new(0),
            task_form: None,
            tasks_archived_open: false,
            last_task_agent: None,
            panels: HashMap::new(),
            viewer_panels: HashMap::new(),
            windows: vec![main_view],
            last_active: window.window_handle(),
            terminal_input: terminal_input::TerminalInputState::default(),
            pending_sizes: HashMap::new(),
            terminal_geometry: HashMap::new(),
            appearance,
            fps_monitor,
            notifications,
            keep_awake,
            sidebar_entries,
            updates: UpdateCheck::new(auto_check_updates, update_channel),
            _keep_awake: None,
            right_sidebar: RightSidebarState::default(),
            diff_pane: DiffPaneState {
                unified: restored_state.diff_unified,
                ..DiffPaneState::default()
            },
            preview_pane: PreviewPaneState::default(),
            git_graph: GitGraphState::new(restored_state.git_graph),
            directory_browser: None,
            branch_source: None,
            new_worktree: None,
            run_menu: None,
            run_stopping: HashSet::new(),
            run_starting: HashMap::new(),
            run_configurations: None,
            worktree_removal: None,
            pending_removal: None,
            new_workspace: None,
            add_device: None,
            ports_form: None,
            experts: Default::default(),
            team_log_unfolded: HashSet::new(),
            team_log_scroll: HashMap::new(),
            ports_events: None,
            last_download_directory: None,
            next_transfer_id: 0,
            drop_batches: HashMap::new(),
            transfer_strip_open: false,
            sidebar_workspace_open: HashMap::new(),
            sidebar_folded_devices: HashSet::new(),
            terminal_font,
            keybindings,
            keymap: keymap::Keymap::default(),
            recent_actions: Vec::new(),
            option_as_meta,
            language,
            dark_color_scheme,
            light_color_scheme,
            code_font_size,
            open_targets: None,
            opening_workspace: None,
            default_editor,
            custom_editors,
            workspace_editors,
            settings: None,
            settings_return: ContentPage::Workspace,
            settings_leave: None,
            _font_save: None,
            _code_font_save: None,
            drop_target: None,
            drag_out: None,
            _quit_subscription: quit_subscription,
            _main_window_closed: main_window_closed,
            last_error: None,
            _window_appearance_subscription: window_appearance_subscription,
            _theme_subscription: theme_subscription,
            _system_wake_subscription: system_wake_subscription,
            state_path,
            restored_state,
            state_dirty: false,
            state_save: None,
        };
        this.sync_sidebar_workspace_open(cx);
        // Before the first frame, which must not be the one that makes them.
        let owner = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = owner.update(cx, |this, cx| this.prepare_cached_views(cx));
        });
        // A connection handed in ready has bootstrapped already, so restore it here.
        if this.connections[0].model.server_id.is_some() {
            this.restore_server_state(1, cx);
        }
        this.refresh_target_pane(1);
        // The Tasks window after the main window, which then comes forward (ADR 0069).
        if let Some(saved) = this.restored_state.tasks_window {
            let bounds = saved.window.window_bounds(DEFAULT_WINDOW_SIZE, cx);
            this.open_window(
                WindowScope::Tasks,
                bounds,
                saved.display.map(DisplayId::from),
                cx,
            );
            let main = this.main_window();
            cx.defer(move |cx| {
                let _ = main.update(cx, |_, window, _| window.activate_window());
            });
        }
        this.connections[0].subscribe();
        if let Some(error) = config_error {
            this.report_error(error, cx);
        }
        this.apply_keymap(cx);
        for (shortcut, errors) in keymap::all().zip(&this.keymap.errors) {
            for error in errors {
                tracing::warn!("[client.keybindings] {}: {error}", shortcut.name);
            }
        }
        for name in &this.keymap.unknown {
            tracing::warn!("[client.keybindings] names no shortcut {name}");
        }
        this.apply_keep_awake(cx);
        this.scan_open_targets(cx);
        this.updates.start_automatic(updates::FIRST_CHECK_DELAY, cx);

        // In the main window by its handle, like each connection's incoming task.
        this._connect_results_task = cx.spawn_in(window, async move |owner, cx| {
            while let Ok(result) = connect_results_rx.recv().await {
                let handled = cx.update(|window, cx| {
                    owner.update(cx, |this, cx| {
                        this.handle_connection_result(result, window, cx);
                        cx.notify();
                    })
                });
                if let Err(error) = handled.and_then(|handled| handled) {
                    tracing::warn!("stopped taking connection results: {error:#}");
                    break;
                }
            }
        });

        // Once a heartbeat an active window sends again the sizes another Client's
        // sizing dropped, so a Pane a phone let go returns to it unclicked (ADR 0041).
        this._size_retry_task = cx.spawn_in(window, async move |owner, cx| {
            loop {
                cx.background_executor()
                    .timer(condr_core::protocol::HEARTBEAT_INTERVAL)
                    .await;
                let retried =
                    cx.update(|_, cx| owner.update(cx, |this, cx| this.retry_dropped_sizes(cx)));
                if retried.and_then(|retried| retried).is_err() {
                    break;
                }
            }
        });

        if connect_local {
            _ = this.start_connect(1);
        }
        // A Device the person disconnected waits on its page for Connect.
        for key in 2..this.next_connection_key {
            if this
                .connection(key)
                .is_some_and(|connection| connection.auto_connect)
            {
                _ = this.start_connect(key);
            }
        }

        let owner = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            let _ = owner.update(cx, |this, cx| this.rebuild_dock(window, cx));
        });
        this
    }
}

#[cfg(test)]
mod tests;
