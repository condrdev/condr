mod connection;
mod input;
mod session_model;
mod sidebar;
mod startup;
#[cfg(feature = "test-support")]
mod visual;

use super::terminal_input::{
    OptionAsMeta, PendingSize, clipboard_image_format, is_image_paste_gesture, next_hovered_link,
    prepare_clipboard_image, terminal_key_for,
};
use super::{
    ActivateTab, BELL_SIDEBAR_STATUS, ClosePane, CondrAssets, ConnectionStatus, FocusLeft, NewChat,
    NewTab, NextTab, NextWorkspace, OpenSettings, PreviousTab, PreviousWorkspace, ServerConnection,
    SidebarGlyph, SidebarIconTone, SplitDown, SplitRight, TAB_MODIFIER, TerminalClipboardShortcut,
    ToggleRightSidebar, ToggleSidebar, ToggleZoom, accepted_text_input, agent_sidebar_status,
    agent_status_summary, clear_pending_sizes_for_bootstrap, connect_to_server_with,
    lock_exclusively, reorder_connection, should_defer_to_character_input,
    single_instance_lock_path, terminal_clipboard_shortcut, upstream_counts,
};
use crate::terminal_element::HoveredTerminalLink;
use condr_client::read_bootstrap_batches;
use condr_client::{AppliedEvent, DeviceKey, EventOrder, TcpEndpoint};
use condr_core::TerminalKey;
use condr_core::protocol::{
    BootstrapBatch, BootstrapHeader, BootstrapRecord, ClientMessage, PaneTerminalSnapshot,
    RuntimeEpoch, ServerId, ServerMessage, SessionBootstrap, SessionId, encode_bootstrap_record,
};
use condr_core::{
    AgentDisplayState, Session, TerminalCell, TerminalColor, TerminalMouseTracking, TerminalSize,
    TerminalView,
};
use condr_host::Endpoint;
use gpui_kit::{AssetSource as _, KeyDownEvent, Keystroke};

/// The window action a terminal takes `stroke` for, with every shortcut at its default.
fn default_shortcut(stroke: &Keystroke) -> Option<Box<dyn gpui_kit::Action>> {
    super::keymap::Keymap::default().action_for(stroke)
}

/// Parses `keys` as this platform's keymap does, `secondary-` included.
pub(super) fn keystroke(keys: &str) -> Keystroke {
    let os = if cfg!(target_os = "macos") {
        gpui_kit::OperatingSystem::Mac
    } else if cfg!(windows) {
        gpui_kit::OperatingSystem::Windows
    } else {
        gpui_kit::OperatingSystem::Linux
    };
    Keystroke::parse_with_os(keys, os).unwrap()
}

fn terminal_cell(text: &str) -> TerminalCell {
    TerminalCell {
        text: text.into(),
        foreground: TerminalColor::Default,
        background: TerminalColor::Default,
        underline_color: TerminalColor::Default,
        flags: 0,
        hyperlink: None,
    }
}

/// A TCP endpoint with fixed keys, so two calls with one address compare equal.
pub(super) fn tcp(address: &str) -> Endpoint {
    Endpoint::tcp(TcpEndpoint::at(
        address.parse().unwrap(),
        DeviceKey::from_seed([7; 32]).public(),
        DeviceKey::from_seed([9; 32]),
    ))
}

fn connection_with_io() -> ServerConnection {
    let mut connection = ServerConnection::new(1, "test".into(), tcp("127.0.0.1:9"));
    connection.status = ConnectionStatus::Connected;
    connection.outbox.address(ServerId(1), SessionId(3));
    let (outgoing, outgoing_rx) = std::sync::mpsc::channel();
    std::mem::forget(outgoing_rx);
    connection.outbox.queue = Some(outgoing);
    connection
}

/// Hands `event` to `connection` as its Session's next one.
fn receive(
    connection: &mut ServerConnection,
    event: condr_core::protocol::SessionEvent,
) -> Result<AppliedEvent, String> {
    let model = &connection.model;
    let (server_id, session_id) = (model.server_id().unwrap(), model.session_id().unwrap());
    let sequence = model.sequence() + 1;
    let EventOrder::Next(next) =
        connection
            .model
            .order_event(server_id, session_id, sequence, event, |_| true)
    else {
        panic!("the next event");
    };
    connection.apply_event(next, None)
}

/// A Bootstrap's record of `pane_id`'s terminal, with nothing in it.
fn terminal_record(pane_id: condr_core::PaneId) -> PaneTerminalSnapshot {
    PaneTerminalSnapshot {
        pane_id,
        view: None,
        exited: false,
        title: None,
        attention: false,
        progress: None,
        command_running: false,
    }
}

fn terminal_view(revision: u64, text: &str) -> TerminalView {
    let cells = text
        .chars()
        .map(|character| terminal_cell(&character.to_string()))
        .collect::<Vec<_>>();
    TerminalView {
        selection: None,
        revision,
        size: TerminalSize::new(1, u16::try_from(cells.len()).unwrap()),
        display_offset: 0,
        history_rows: 0,
        search: Default::default(),
        mouse_tracking: TerminalMouseTracking::None,
        cells,
        cursor: None,
        images: Vec::new(),
    }
}

fn pane_id() -> condr_core::PaneId {
    let mut session = Session::new();
    session
        .create_workspace(std::env::temp_dir())
        .expect("Workspace capacity");
    session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id()
}
