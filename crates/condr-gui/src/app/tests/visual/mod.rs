mod agent_menu;
mod agents;
mod back_forward;
mod changes;
mod chat;
mod connection;
mod connection_lifecycle;
mod device_details;
mod dialogs;
mod dock;
mod experts;
mod files;
mod first_run;
mod git_graph;
mod groups;
mod handover;
mod layout;
mod new_chat;
mod pane_drop;
mod past_conversations;
mod pins;
mod ports;
mod rendering;
mod search;
mod session_model;
mod settings;
mod stand_in;
mod switch;
mod tasks;
mod terminal;
mod transfers;
mod viewers;
mod windows;
mod workflows;

use super::super::{
    Appearance, Condr, ConnectionResult, ConnectionStatus, ContentPage, DEFAULT_WINDOW_SIZE,
    DockSurfaceKey, FontSetting, Incoming, ServerConnection, TAB_MODIFIER, TerminalPalette,
    code_theme_is_dirty, color_scheme_is_dirty, default_window_options, font_family,
    font_family_is_dirty, font_size, reset_code_theme, select_appearance, select_code_theme,
    select_font_family, select_font_size, select_server_shell, select_settings_device,
    select_settings_page, selected_appearance, selected_code_theme, server_listen, server_shell,
    set_chat_idle, set_proxy_mode, set_proxy_url, set_server_listen, step_font_size,
};
use crate::app::config;
use crate::app::gui_state;
use crate::app::open_in::{CustomEditor, OpenCommand, OpenTarget, OpenTargetIcon};
use crate::app::terminal_input::{LocalTerminalSelection, PendingSize};
use crate::fonts::FontUse;
use crate::terminal_element::{TerminalElement, TerminalElementProps, TerminalRenderCache};
use condr_core::SplitDirection;
use condr_core::protocol::{
    ClientMessage, LayoutCommand, PaneTerminalFrame, ServerMessage, ServerSetting,
    SessionBootstrap, SessionEvent, TerminalFrameBatch,
};
use condr_core::{
    AgentKind, AgentSnapshot, AgentState, PaneId, ProxyMode, ProxySetting, Session, TabId,
    TerminalCell, TerminalColor, TerminalCommand, TerminalMousePosition, TerminalMouseTracking,
    TerminalPosition, TerminalSelection, TerminalSide, TerminalSize, TerminalView,
    TerminalViewFrame, ViewerKind, WorkspaceId,
};
use condr_host::{ClientConnection, Endpoint};
use condr_server::{BoundServer, ServerConfig, ServerHandle};
use gpui_kit::component::dialog::Confirm;
use gpui_kit::component::{ActiveTheme as _, Root, WindowExt as _};
use gpui_kit::{
    AppContext as _, Background, ClipboardItem, Entity, Modifiers, MouseButton, MouseDownEvent,
    MouseUpEvent, TestAppContext, VisualTestContext, point, px, size,
};
use std::cell::RefCell;
use std::ops::Deref;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// A ceiling, not an expected wait: the loops return as soon as the condition holds.
/// Five seconds was not enough on Linux when the whole workspace runs in parallel.
const TEST_TIMEOUT: Duration = Duration::from_secs(15);
const TEST_POLL_INTERVAL: Duration = Duration::from_millis(2);
static NEXT_TEST_SERVER_ID: AtomicU64 = AtomicU64::new(1);
static VISUAL_TEST_LOCK: Mutex<()> = Mutex::new(());

struct TestServer {
    handle: ServerHandle,
    thread: Option<JoinHandle<std::io::Result<()>>>,
}

impl TestServer {
    fn stop(&mut self) {
        self.handle.stop();
        if let Some(thread) = self.thread.take() {
            thread.join().unwrap().unwrap();
        }
    }
}

impl Drop for TestServer {
    fn drop(&mut self) {
        self.handle.stop();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// The modifier window shortcuts take: Command on macOS, Control elsewhere.
const SECONDARY: &str = if cfg!(target_os = "macos") {
    "cmd"
} else {
    "ctrl"
};

fn acquire_visual_test_lock() -> MutexGuard<'static, ()> {
    VISUAL_TEST_LOCK
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

fn start_server() -> (TestServer, Endpoint) {
    let endpoint = Endpoint::local(std::env::temp_dir().join(format!(
        "condr-{}-{}.sock",
        std::process::id(),
        NEXT_TEST_SERVER_ID.fetch_add(1, Ordering::Relaxed),
    )));
    let server =
        start_server_with_config(ServerConfig::ephemeral(endpoint.as_local_path().unwrap()));
    (server, endpoint)
}

fn start_tcp_server() -> (TestServer, Endpoint) {
    let server =
        BoundServer::bind(ServerConfig::ephemeral_tcp("127.0.0.1:0".parse().unwrap()).unwrap())
            .unwrap();
    let endpoint = server.endpoint().clone();
    let handle = server.handle();
    let thread = std::thread::spawn(move || server.run());
    (
        TestServer {
            handle,
            thread: Some(thread),
        },
        endpoint,
    )
}

fn start_server_with_config(config: ServerConfig) -> TestServer {
    let server = BoundServer::bind(config).unwrap();
    let handle = server.handle();
    let thread = std::thread::spawn(move || server.run());
    TestServer {
        handle,
        thread: Some(thread),
    }
}

/// Sends the GUI's messages to the returned receiver instead of the Server.
fn capture_outgoing(
    window: &mut VisualTestContext,
    view: &Entity<Condr>,
) -> std::sync::mpsc::Receiver<ClientMessage> {
    let (outgoing, received) = std::sync::mpsc::channel();
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.connection_mut(1).unwrap().capture_outgoing(outgoing);
        });
    });
    received
}

fn connected_condr(cx: &mut TestAppContext) -> (Entity<Condr>, &mut VisualTestContext, TestServer) {
    let (server, endpoint) = start_server();
    connected_condr_with(cx, server, endpoint)
}

fn connected_condr_with(
    cx: &mut TestAppContext,
    server: TestServer,
    endpoint: Endpoint,
) -> (Entity<Condr>, &mut VisualTestContext, TestServer) {
    let (view, window) = connected_condr_at(cx, endpoint, gui_state::LoadedState::default());
    assert!(
        wait_until(window, |window| {
            window.read(|app| {
                view.read(app)
                    .connection(1)
                    .is_some_and(ServerConnection::can_mutate)
            })
        }),
        "GUI did not acquire control from the test server"
    );
    (view, window, server)
}

/// Attaches a separate GUI, including a viewing-only client of an occupied Server.
fn connected_condr_at(
    cx: &mut TestAppContext,
    endpoint: Endpoint,
    state: gui_state::LoadedState,
) -> (Entity<Condr>, &mut VisualTestContext) {
    let mut initial = None;
    let deadline = Instant::now() + TEST_TIMEOUT;
    while Instant::now() < deadline {
        if let Ok(connection) =
            ClientConnection::connect(&endpoint, super::super::startup::gui_hello("condr-test"))
        {
            initial = Some(connection);
            break;
        }
        std::thread::sleep(TEST_POLL_INTERVAL);
    }
    let initial = initial.map_or_else(
        || Err("test server did not accept a client connection".into()),
        Ok,
    );
    let view_holder = Rc::new(RefCell::new(None));
    let view_holder_for_window = view_holder.clone();
    let (_root, window) = cx.add_window_view(move |window, cx| {
        let view = cx.new(|cx| {
            Condr::new(
                endpoint,
                Some(initial),
                config::LoadedConfig::read(None),
                state,
                window,
                cx,
            )
        });
        view_holder_for_window.borrow_mut().replace(view.clone());
        Root::new(view, window, cx)
    });
    let view = view_holder
        .borrow_mut()
        .take()
        .expect("Condr view should be created with the Root");
    assert!(
        wait_until(window, |window| {
            window.read(|app| {
                view.read(app)
                    .connection(1)
                    .is_some_and(ServerConnection::is_synchronized)
            })
        }),
        "GUI did not synchronize with the test server"
    );
    (view, window)
}

fn terminal_selector(pane_id: PaneId) -> &'static str {
    Box::leak(format!("terminal-pane-{}", pane_id.as_u64()).into_boxed_str())
}

fn terminal_contains(
    window: &mut VisualTestContext,
    view: &Entity<Condr>,
    connection_key: u64,
    pane_id: PaneId,
    expected: &str,
) -> bool {
    window.read(|app| {
        view.read(app)
            .connection(connection_key)
            .and_then(|connection| connection.model.terminals().get(&pane_id))
            .is_some_and(|terminal| {
                terminal
                    .view
                    .cells
                    .iter()
                    .map(|cell| cell.text.as_str())
                    .collect::<String>()
                    .contains(expected)
            })
    })
}

/// Every screen the first Device's Panes show, row by row, for a failure message.
fn terminal_screens(window: &mut VisualTestContext, view: &Entity<Condr>) -> String {
    window.read(|app| {
        let Some(connection) = view.read(app).connection(1) else {
            return "no connection".to_owned();
        };
        connection
            .model
            .terminals()
            .iter()
            .map(|(pane_id, terminal)| {
                let screen = &terminal.view;
                let rows = (0..screen.size.rows)
                    .map(|row| {
                        (0..screen.size.columns)
                            .filter_map(|column| screen.cell(row, column))
                            .map(|cell| cell.text.as_str())
                            .collect::<String>()
                            .trim_end()
                            .to_owned()
                    })
                    .collect::<Vec<_>>();
                format!(
                    "--- Pane {}\n{}",
                    pane_id.as_u64(),
                    rows.join("\n").trim_end()
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    })
}

/// Titles every Pane of the first Device the way a shell titles itself at its first prompt
/// (bash does on Ubuntu, PowerShell on Windows), so each unnamed Tab is already as wide as
/// it gets when a test measures it: a real title landing later cannot move what was measured.
fn title_every_pane(window: &mut VisualTestContext, view: &Entity<Condr>, title: &str) {
    let title = title.to_owned();
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            let connection = this.connection_mut(1).unwrap();
            let panes: Vec<_> = connection
                .session()
                .map(|session| {
                    session
                        .workspaces()
                        .iter()
                        .flat_map(|workspace| workspace.tabs())
                        .flat_map(|tab| tab.panes().iter().map(|pane| pane.id()))
                        .collect()
                })
                .unwrap_or_default();
            for pane_id in panes {
                connection
                    .put_event(SessionEvent::TerminalTitleChanged {
                        pane_id,
                        title: Some(title.clone()),
                    })
                    .unwrap();
            }
        });
    });
    window.update(|window, cx| _ = window.draw(cx));
}

fn tab_selector(tab_id: TabId) -> &'static str {
    Box::leak(format!("tab-{}", tab_id.as_u64()).into_boxed_str())
}

fn leaked_selector(selector: String) -> &'static str {
    Box::leak(selector.into_boxed_str())
}

fn sidebar_workspace_selector(workspace_id: WorkspaceId) -> &'static str {
    leaked_selector(format!("workspace-1-{}", workspace_id.as_u64()))
}

#[cfg(target_os = "linux")]
fn sidebar_agent_selector(pane_id: PaneId) -> &'static str {
    leaked_selector(format!("agent-1-{}", pane_id.as_u64()))
}

/// An empty directory every test may make a Workspace's Root. The system's temp directory
/// itself would do, but a Server looks for a repository in every directory right under a
/// Root (ADR 0073), and one full of other programs' leftovers made that slow. Nothing
/// writes into it, so every test and every run shares it.
fn empty_root() -> std::path::PathBuf {
    let root = std::env::temp_dir().join("condr-empty-root");
    std::fs::create_dir_all(&root).unwrap();
    root
}

struct TestDirectory(std::path::PathBuf);

impl TestDirectory {
    fn new(label: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "condr-{label}-{}-{}",
            std::process::id(),
            NEXT_TEST_SERVER_ID.fetch_add(1, Ordering::Relaxed),
        ));
        std::fs::create_dir_all(&path).unwrap();
        // The Server reports Pane cwds and worktree roots resolved, and macOS's temp
        // directory sits behind `/var` -> `/private/var`. Windows' canonical form is `\\?\`,
        // which git cannot open, so it keeps the spelling it has.
        #[cfg(unix)]
        let path = std::fs::canonicalize(&path).unwrap();
        Self(path)
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        remove_test_directory(&self.0);
    }
}

/// Removes a test's directory, a repository's included. Windows refuses to delete a file
/// that is open or read-only, as Git makes every object, where the file system cannot
/// delete the POSIX way, so it clears read-only and tries again before saying what stays.
/// A test makes its directory before its Server, so the Server has let go of it by then.
fn remove_test_directory(path: &std::path::Path) {
    for attempt in 1..=5 {
        match std::fs::remove_dir_all(path) {
            Ok(()) => return,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
            Err(error) if attempt == 5 => {
                eprintln!("could not remove {}: {error}", path.display());
            }
            Err(_) => {
                clear_read_only(path);
                std::thread::sleep(Duration::from_millis(100));
            }
        }
    }
}

#[cfg(windows)]
fn clear_read_only(directory: &std::path::Path) {
    for entry in std::fs::read_dir(directory).into_iter().flatten().flatten() {
        let path = entry.path();
        let Ok(metadata) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        if metadata.is_dir() {
            clear_read_only(&path);
        } else if metadata.is_file() && metadata.permissions().readonly() {
            let mut permissions = metadata.permissions();
            // Windows clears the attribute; Unix, where this would open the file to all, never runs it.
            #[allow(clippy::permissions_set_readonly_false)]
            permissions.set_readonly(false);
            let _ = std::fs::set_permissions(&path, permissions);
        }
    }
}

#[cfg(not(windows))]
fn clear_read_only(_: &std::path::Path) {}

fn run_git<I, S>(cwd: &std::path::Path, args: I)
where
    I: IntoIterator<Item = S>,
    S: AsRef<std::ffi::OsStr>,
{
    let args = args
        .into_iter()
        .map(|argument| argument.as_ref().to_os_string())
        .collect::<Vec<_>>();
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(cwd)
        .args(&args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "Git {args:?} failed with {}\nstdout: {}\nstderr: {}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

fn submit_text_dialog(window: &mut VisualTestContext, value: &str) {
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.update(|window, cx| window.has_active_dialog(cx)));
    assert!(window.update(|window, cx| window.has_focused_input(cx)));
    window.simulate_input(value);
    window.update(|window, cx| _ = window.draw(cx));
    let cancel = window
        .debug_bounds("dialog-cancel")
        .expect("text dialog should render Cancel");
    let primary = window
        .debug_bounds("dialog-primary-action")
        .expect("text dialog should render its primary action");
    assert!(
        cancel.left() < primary.left(),
        "use the default button order"
    );
    assert!(
        primary.left() - cancel.right() <= px(12.),
        "keep text dialog actions compact"
    );
    window.simulate_click(primary.center(), Modifiers::default());
}

/// Types `value` into the open add-device palette and takes its first row with Enter.
fn submit_add_device(window: &mut VisualTestContext, value: &str) {
    window.run_until_parked();
    assert!(window.update(|window, cx| window.has_active_dialog(cx)));
    window.simulate_input(value);
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    window.simulate_keystrokes("enter");
    window.run_until_parked();
}

/// Types a new branch into the open New Worktree dialog, whose branch field takes the
/// typing, and creates it once the form holds: its location arrives from the Server.
fn submit_new_worktree(window: &mut VisualTestContext, view: &Entity<Condr>, branch: &str) {
    window.run_until_parked();
    assert!(window.update(|window, cx| window.has_active_dialog(cx)));
    assert!(window.update(|window, cx| window.has_focused_input(cx)));
    window.simulate_input(branch);
    assert!(
        wait_until(window, |window| window.read(|app| {
            let view = view.read(app);
            view.new_worktree
                .as_ref()
                .is_some_and(|form| view.check_new_worktree(&form.borrow(), app).is_ok())
        })),
        "the New Worktree form holds"
    );
    window.update(|window, cx| _ = window.draw(cx));
    let create = window
        .debug_bounds("dialog-primary-action")
        .expect("New Worktree renders Create");
    window.simulate_click(create.center(), Modifiers::default());
}

/// Presses `key` as a person does, down and up: a focused button is pressed as it comes up.
fn press_key(window: &mut VisualTestContext, key: &'static str) {
    use gpui_kit::{KeyDownEvent, KeyUpEvent, Keystroke};
    let keystroke = Keystroke::parse(key).unwrap();
    window.simulate_event(KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    window.simulate_event(KeyUpEvent { keystroke });
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
}

fn confirm_alert_dialog(window: &mut VisualTestContext) {
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.update(|window, cx| window.has_active_dialog(cx)));
    let deadline = Instant::now() + TEST_TIMEOUT;
    loop {
        window.update(|window, cx| {
            window.dispatch_action(Box::new(Confirm { secondary: false }), cx);
        });
        window.run_until_parked();
        if !window.update(|window, cx| window.has_active_dialog(cx)) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "confirming the alert should eventually close it"
        );
        window.executor().advance_clock(Duration::from_millis(20));
        std::thread::sleep(TEST_POLL_INTERVAL);
    }
}

fn wait_until(
    window: &mut VisualTestContext,
    mut predicate: impl FnMut(&mut VisualTestContext) -> bool,
) -> bool {
    let deadline = Instant::now() + TEST_TIMEOUT;
    while Instant::now() < deadline {
        window.executor().advance_clock(Duration::from_millis(20));
        window.run_until_parked();
        if predicate(window) {
            return true;
        }
        std::thread::sleep(TEST_POLL_INTERVAL);
    }
    false
}

/// Draws until `window`'s sidebars have sprung to their widths, which they do in real
/// time, frame by frame.
fn settle_sidebars(window: &mut VisualTestContext, view: &Entity<Condr>) {
    assert!(
        wait_until(window, |window| window.update(|window, cx| {
            _ = window.draw(cx);
            !view.read(cx).sidebars_moving(window)
        })),
        "the sidebars settle"
    );
}

/// Whether the Device menu drawn as `menu` marks Device 1 not connected while its
/// connection is `status`: sets it, opens the menu, reads the mark and closes the menu.
fn device_menu_marks_not_connected(
    window: &mut VisualTestContext,
    view: &Entity<Condr>,
    menu: &'static str,
    status: ConnectionStatus,
) -> bool {
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.connection_mut(1).unwrap().status = status;
            cx.notify();
        })
    });
    window.update(|window, cx| _ = window.draw(cx));
    let bounds = window
        .debug_bounds(menu)
        .unwrap_or_else(|| panic!("{menu} is drawn"));
    window.simulate_click(bounds.center(), Modifiers::default());
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    let marked = window.debug_bounds("device-menu-disconnected").is_some();
    window.simulate_keystrokes("escape");
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    marked
}

fn wait_until_event_driven(
    window: &mut VisualTestContext,
    mut predicate: impl FnMut(&mut VisualTestContext) -> bool,
) -> bool {
    let deadline = Instant::now() + TEST_TIMEOUT;
    while Instant::now() < deadline {
        window.run_until_parked();
        if predicate(window) {
            return true;
        }
        std::thread::sleep(TEST_POLL_INTERVAL);
    }
    false
}

/// What the Tab's focused Pane shows, when it is a viewer (ADR 0078).
fn tab_viewer(
    session: &condr_core::Session,
    tab_id: condr_core::TabId,
) -> Option<condr_core::Viewer> {
    session.tab(tab_id)?.focused_pane()?.viewer().cloned()
}

/// The file the Workspace's viewer Pane of `kind` shows.
fn viewer_path(
    session: &condr_core::Session,
    workspace_id: condr_core::WorkspaceId,
    kind: condr_core::ViewerKind,
) -> Option<String> {
    let (_, pane) = session.viewer_pane(workspace_id, kind)?;
    Some(pane.viewer()?.path()?.to_string())
}
