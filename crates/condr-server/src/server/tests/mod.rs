#[cfg(target_os = "linux")]
mod clipboard_image;
mod clones;
mod files;
mod hooks;
// Layout tests run only where CI exercises the Server's worktree and PTY paths.
#[cfg(any(target_os = "linux", target_os = "windows"))]
mod layout;
#[cfg(windows)]
mod local;
mod pairing;
mod panics;
mod persistence;
mod protocol;
mod push;
mod shutdown;
mod streams;
mod subscriptions;
// The Tasks a build without the task store does not keep.
#[cfg(feature = "store")]
mod tasks;
mod teams;
mod unit;
mod viewers;
mod watch;

use super::*;
use crate::test_support::{empty_root, unique_suffix};

fn test_endpoint() -> Endpoint {
    Endpoint::local(std::env::temp_dir().join(format!(
        "condr-server-{}-{}.sock",
        std::process::id(),
        unique_suffix()
    )))
}

fn run_git(cwd: &std::path::Path, args: &[&str]) {
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(cwd)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "Git failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn start() -> (ServerHandle, Endpoint, thread::JoinHandle<io::Result<()>>) {
    let endpoint = test_endpoint();
    let server =
        BoundServer::bind(ServerConfig::ephemeral(endpoint.as_local_path().unwrap())).unwrap();
    let handle = server.handle();
    let thread = thread::spawn(move || server.run());
    for _ in 0..100 {
        if endpoint.connect().is_ok() {
            return (handle, endpoint, thread);
        }
        thread::sleep(Duration::from_millis(5));
    }
    panic!("server did not start");
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
fn write_snapshot_fixture(path: PathBuf, snapshot: condr_core::SessionSnapshot) {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, snapshot.to_bytes().unwrap()).unwrap();
}

/// A Snapshot that decodes but cannot be restored: its layout names a root node that
/// does not exist. Built from `session.proto`'s field numbers, since `Session` never
/// produces one.
fn structurally_invalid_snapshot(root: PathBuf) -> Vec<u8> {
    #[derive(Clone, PartialEq, prost::Message)]
    struct Snapshot {
        #[prost(message, repeated, tag = "1")]
        workspaces: Vec<Workspace>,
    }
    #[derive(Clone, PartialEq, prost::Message)]
    struct Workspace {
        #[prost(uint64, tag = "1")]
        id: u64,
        #[prost(string, tag = "2")]
        name: String,
        #[prost(string, tag = "3")]
        root_directory: String,
        #[prost(message, repeated, tag = "5")]
        tabs: Vec<Tab>,
    }
    #[derive(Clone, PartialEq, prost::Message)]
    struct Tab {
        #[prost(uint64, tag = "1")]
        id: u64,
        #[prost(message, optional, tag = "3")]
        terminals: Option<Terminals>,
    }
    #[derive(Clone, PartialEq, prost::Message)]
    struct Terminals {
        #[prost(message, repeated, tag = "1")]
        panes: Vec<Pane>,
        #[prost(uint64, tag = "2")]
        focused_pane: u64,
        #[prost(message, optional, tag = "4")]
        layout: Option<Layout>,
    }
    #[derive(Clone, PartialEq, prost::Message)]
    struct Pane {
        #[prost(uint64, tag = "1")]
        id: u64,
    }
    #[derive(Clone, PartialEq, prost::Message)]
    struct Layout {
        #[prost(uint32, tag = "1")]
        root: u32,
        #[prost(message, repeated, tag = "2")]
        nodes: Vec<LayoutNode>,
    }
    #[derive(Clone, PartialEq, prost::Message)]
    struct LayoutNode {
        #[prost(uint64, optional, tag = "1")]
        pane: Option<u64>,
    }

    use prost::Message as _;
    Snapshot {
        workspaces: vec![Workspace {
            id: 1,
            name: "invalid".into(),
            root_directory: root.to_str().unwrap().into(),
            tabs: vec![Tab {
                id: 2,
                terminals: Some(Terminals {
                    panes: vec![Pane { id: 3 }],
                    focused_pane: 3,
                    layout: Some(Layout {
                        root: u32::MAX,
                        nodes: vec![LayoutNode { pane: Some(3) }],
                    }),
                }),
            }],
        }],
    }
    .encode_to_vec()
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
fn wait_for_connection(endpoint: &Endpoint) {
    for _ in 0..100 {
        if endpoint.connect().is_ok() {
            return;
        }
        thread::sleep(Duration::from_millis(5));
    }
    panic!("server did not start");
}

fn connect_and_bootstrap(endpoint: &Endpoint) -> EndpointStream {
    ClientConnection::connect(endpoint, "test")
        .unwrap()
        .into_stream()
}

fn subscribe(stream: &mut EndpointStream, session_id: SessionId, after_sequence: u64) {
    condr_core::protocol::write_message(
        stream,
        &ClientMessage::Subscribe {
            session_id,
            after_sequence,
        },
    )
    .unwrap();
    // The Server replays the events since `after_sequence` ahead of `Subscribed`, and a
    // Pane that is live between Bootstrap and Subscribe, as on Windows, has some.
    let reply = wait_for_message(stream, |message| match message {
        ServerMessage::Event { sequence, .. } => {
            assert!(
                *sequence > after_sequence,
                "replayed event {sequence} is not new"
            );
            false
        }
        _ => true,
    });
    assert!(
        matches!(reply, ServerMessage::Subscribed { .. }),
        "{reply:?}"
    );
}

fn send_terminal(
    stream: &mut EndpointStream,
    server_id: ServerId,
    session_id: SessionId,
    pane_id: PaneId,
    command: TerminalCommand,
) {
    condr_core::protocol::write_message(
        stream,
        &ClientMessage::Terminal {
            server_id,
            session_id,
            pane_id,
            command,
        },
    )
    .unwrap();
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
fn wait_for_terminal_text(
    stream: &mut EndpointStream,
    views: &mut std::collections::HashMap<PaneId, condr_core::TerminalView>,
    pane_id: PaneId,
    needle: &str,
) -> condr_core::TerminalView {
    wait_for_terminal(stream, views, pane_id, |view| {
        view_text(view).contains(needle)
    })
}

fn wait_for_terminal(
    stream: &mut EndpointStream,
    views: &mut std::collections::HashMap<PaneId, condr_core::TerminalView>,
    pane_id: PaneId,
    predicate: impl Fn(&condr_core::TerminalView) -> bool,
) -> condr_core::TerminalView {
    loop {
        let message = read_server(stream);
        if let ServerMessage::Error { message } = &message {
            panic!("server returned an error: {message}");
        }
        let ServerMessage::TerminalFrame(batch) = message else {
            continue;
        };
        for pane in batch.panes {
            if let Some(view) = views.get_mut(&pane.pane_id) {
                view.apply_frame(pane.frame).unwrap();
            } else if let condr_core::TerminalViewFrame::Full(view) = pane.frame {
                views.insert(pane.pane_id, view);
            } else {
                panic!("first terminal frame for a Pane must be full");
            }
            let view = &views[&pane.pane_id];
            if pane.pane_id == pane_id && predicate(view) {
                return view.clone();
            }
        }
    }
}

fn wait_for_message(
    stream: &mut EndpointStream,
    predicate: impl Fn(&ServerMessage) -> bool,
) -> ServerMessage {
    loop {
        let message = read_server(stream);
        if let ServerMessage::Error { message } = &message {
            panic!("server returned an error: {message}");
        }
        if predicate(&message) {
            return message;
        }
    }
}

fn read_server(stream: &mut EndpointStream) -> ServerMessage {
    condr_core::protocol::read_message(stream).unwrap()
}

/// LayoutChanged is published at commit; monitor startup and terminal cleanup finish
/// before LayoutApplied. Visual frames and unrelated events may arrive between them.
fn read_layout_response(stream: &mut EndpointStream) -> ServerMessage {
    loop {
        let message = read_server(stream);
        if !matches!(
            message,
            ServerMessage::Event { .. } | ServerMessage::TerminalFrame(_)
        ) {
            return message;
        }
    }
}

fn assert_layout_applied(
    stream: &mut EndpointStream,
    server_id: ServerId,
    session_id: SessionId,
    request_id: u64,
    sequence: u64,
) {
    assert!(matches!(
        read_layout_response(stream),
        ServerMessage::LayoutApplied {
            server_id: applied_server,
            session_id: applied_session,
            request_id: applied_request,
            sequence: applied_sequence,
            ..
        } if applied_server == server_id
            && applied_session == session_id
            && applied_request == request_id
            && applied_sequence == sequence
    ));
}

fn terminal_test_view(revision: u64, text: &str) -> TerminalView {
    let cells = text
        .chars()
        .map(|character| condr_core::TerminalCell {
            text: character.to_string().into(),
            foreground: condr_core::TerminalColor::Default,
            background: condr_core::TerminalColor::Default,
            underline_color: condr_core::TerminalColor::Default,
            flags: 0,
            hyperlink: None,
        })
        .collect::<Vec<_>>();
    TerminalView {
        selection: None,
        revision,
        size: TerminalSize::new(1, u16::try_from(cells.len()).unwrap()),
        display_offset: 0,
        history_rows: 0,
        search: Default::default(),
        mouse_tracking: condr_core::TerminalMouseTracking::None,
        cells,
        cursor: None,
        images: Vec::new(),
    }
}

fn latest_terminal_view(mut view: TerminalView) -> LatestTerminalView {
    let hyperlinks = TerminalHyperlinkBudget::new(&mut view);
    LatestTerminalView {
        view: Arc::new(view),
        hyperlinks,
        producer_frame: None,
    }
}

fn view_text(view: &condr_core::TerminalView) -> String {
    (0..view.size.rows)
        .map(|row| {
            (0..view.size.columns)
                .filter_map(|column| view.cell(row, column))
                .map(|cell| cell.text.as_str())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
fn marker_value(text: &str, marker: &str) -> String {
    text.split(marker)
        .nth(1)
        .and_then(|tail| tail.split_whitespace().next())
        .expect("terminal marker has a value")
        .to_owned()
}
