//! The Companion's library against a real Server over TCP (ADR 0039).

use condr_core::protocol::{LayoutCommand, LayoutResult};
use condr_core::{
    PaneId, TerminalCommand, TerminalKey, TerminalKeyEventKind, TerminalModifiers, TerminalSize,
};
use condr_host::{ClientConnection, Endpoint};
use condr_mobile::{
    Change, Companion, DeviceStatus, Event, Key, Listener, MobileError, NewWorkspace, SavedDevice,
    TerminalScreen, WorkspaceView, generate_seed,
};
use condr_server::{BoundServer, ServerConfig};
use std::io::Read as _;
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Counter(AtomicUsize);

impl Listener for Counter {
    fn changed(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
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

fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// The app does not take the changes while a shell echoes a burst of input: the library
/// calls `changed` once for all of it, and the terminal it reads is the latest revision.
#[test]
fn a_burst_of_frames_costs_one_changed_until_the_app_takes_it() {
    let server =
        BoundServer::bind(ServerConfig::ephemeral_tcp("127.0.0.1:0".parse().unwrap()).unwrap())
            .unwrap();
    let handle = server.handle();
    let endpoint = server.endpoint().clone();
    let Endpoint::Tcp(tcp) = &endpoint else {
        panic!("an ephemeral TCP Server answers over TCP");
    };
    let address = format!("tcp://{}@{}", tcp.server_key, tcp.authority());
    let seed = tcp.client_key.seed().to_vec();
    let server_thread = std::thread::spawn(move || server.run());

    let mut desktop = ClientConnection::connect_overview(&endpoint, "desktop").unwrap();
    let Ok(LayoutResult::WorkspaceCreated { pane_id, .. }) = desktop
        .layout(LayoutCommand::CreateWorkspace {
            root_directory: empty_root(),
            name: None,
        })
        .unwrap()
    else {
        panic!("the Workspace is created");
    };
    let pane = pane_id.as_u64();

    let counter = Arc::new(Counter::default());
    let companion = Companion::new(
        seed,
        "phone".into(),
        vec![SavedDevice {
            address: address.clone(),
            label: "desk".into(),
        }],
        counter.clone(),
    )
    .unwrap();
    companion.resume();
    wait_until("the connection", || {
        companion.devices()[0].status == DeviceStatus::Connected
    });
    // Only the Pane on screen gets frames (ADR 0041).
    companion.show_pane(Some(address.clone()), pane, 0, 0, 0, 0);
    wait_until("the Pane's terminal", || {
        companion.terminal(address.clone(), pane).is_some()
    });
    assert_eq!(companion.workspaces(address.clone()).len(), 1);

    companion.take_changes();
    let before = counter.0.load(Ordering::SeqCst);
    let revision = companion.terminal(address.clone(), pane).unwrap().revision;
    for _ in 0..20 {
        desktop
            .send_input(pane_id, vec![TerminalCommand::Text("x".into())])
            .unwrap()
            .unwrap();
        std::thread::sleep(Duration::from_millis(15));
    }
    wait_until("the echoed burst", || {
        companion
            .terminal(address.clone(), pane)
            .is_some_and(|screen| screen.revision >= revision + 5)
    });
    assert_eq!(
        counter.0.load(Ordering::SeqCst),
        before + 1,
        "one `changed` for the whole burst"
    );
    let changes = companion.take_changes();
    assert!(
        changes.contains(&Change::Terminal {
            address: address.clone(),
            pane
        }),
        "{changes:?}"
    );

    desktop
        .send_input(pane_id, vec![TerminalCommand::Text("y".into())])
        .unwrap()
        .unwrap();
    wait_until("the next change after the take", || {
        counter.0.load(Ordering::SeqCst) > before + 1
    });

    companion.shutdown();
    handle.stop();
    drop(desktop);
    server_thread.join().unwrap().unwrap();
}

/// Outside a Pane the phone watches no terminal (ADR 0041): Session events still arrive,
/// frames do not, though the shell behind the Pane echoes input.
#[test]
fn outside_a_pane_the_companion_gets_events_but_no_terminal() {
    let server =
        BoundServer::bind(ServerConfig::ephemeral_tcp("127.0.0.1:0".parse().unwrap()).unwrap())
            .unwrap();
    let handle = server.handle();
    let endpoint = server.endpoint().clone();
    let Endpoint::Tcp(tcp) = &endpoint else {
        panic!("an ephemeral TCP Server answers over TCP");
    };
    let address = format!("tcp://{}@{}", tcp.server_key, tcp.authority());
    let seed = tcp.client_key.seed().to_vec();
    let server_thread = std::thread::spawn(move || server.run());

    let mut desktop = ClientConnection::connect_overview(&endpoint, "desktop").unwrap();
    let create = |desktop: &mut ClientConnection| {
        let Ok(LayoutResult::WorkspaceCreated { pane_id, .. }) = desktop
            .layout(LayoutCommand::CreateWorkspace {
                root_directory: empty_root(),
                name: None,
            })
            .unwrap()
        else {
            panic!("the Workspace is created");
        };
        pane_id
    };
    let pane_id = create(&mut desktop);
    let pane = pane_id.as_u64();

    let companion = Companion::new(
        seed,
        "phone".into(),
        vec![SavedDevice {
            address: address.clone(),
            label: "desk".into(),
        }],
        Arc::new(Counter::default()),
    )
    .unwrap();
    companion.resume();
    wait_until("the connection", || {
        companion.devices()[0].status == DeviceStatus::Connected
            && companion.workspaces(address.clone()).len() == 1
    });

    desktop
        .send_input(pane_id, vec![TerminalCommand::Text("echo hi".into())])
        .unwrap()
        .unwrap();
    let second = create(&mut desktop).as_u64();
    wait_until("the second Workspace's event", || {
        companion.workspaces(address.clone()).len() == 2
    });
    // Frames take the droppable slot, behind reliable events; give any a moment.
    std::thread::sleep(Duration::from_millis(300));
    assert!(companion.terminal(address.clone(), pane).is_none());
    assert!(companion.terminal(address.clone(), second).is_none());
    assert!(
        !companion
            .take_changes()
            .iter()
            .any(|change| matches!(change, Change::Terminal { .. })),
        "no terminal changed on the phone"
    );

    companion.shutdown();
    handle.stop();
    drop(desktop);
    server_thread.join().unwrap().unwrap();
}

/// The app's `push` reaches every Server in `Hello` (ADR 0047): a change reconnects the
/// open connections at once, the same answer again costs nothing.
#[test]
fn changing_push_reconnects_open_connections() {
    let server =
        BoundServer::bind(ServerConfig::ephemeral_tcp("127.0.0.1:0".parse().unwrap()).unwrap())
            .unwrap();
    let handle = server.handle();
    let Endpoint::Tcp(tcp) = server.endpoint().clone() else {
        panic!("an ephemeral TCP Server answers over TCP");
    };
    let address = format!("tcp://{}@{}", tcp.server_key, tcp.authority());
    let server_thread = std::thread::spawn(move || server.run());

    let companion = Companion::new(
        tcp.client_key.seed().to_vec(),
        "phone".into(),
        vec![SavedDevice {
            address,
            label: "desk".into(),
        }],
        Arc::new(Counter::default()),
    )
    .unwrap();
    let status = || companion.devices()[0].status.clone();
    // Before `resume` nothing is open, so nothing reconnects.
    companion.set_push(true);
    assert_eq!(status(), DeviceStatus::Suspended);
    companion.resume();
    wait_until("the connection", || status() == DeviceStatus::Connected);

    companion.set_push(true);
    assert_eq!(status(), DeviceStatus::Connected, "the same answer");
    companion.set_push(false);
    assert_eq!(status(), DeviceStatus::Connecting, "a new answer");
    wait_until("the new connection", || status() == DeviceStatus::Connected);

    companion.shutdown();
    handle.stop();
    server_thread.join().unwrap().unwrap();
}

/// A Device is listed with the id Condr Cloud and a push name it by (ADR 0047): the
/// Peer-to-peer id or the TCP Server's key.
#[test]
fn a_device_is_listed_with_its_device_id() {
    let p2p = condr_client::DeviceKey::generate()
        .unwrap()
        .public()
        .to_string();
    let tcp = condr_client::DeviceKey::generate()
        .unwrap()
        .public()
        .to_string();
    let saved = |address: String| SavedDevice {
        address,
        label: "desk".into(),
    };
    let companion = Companion::new(
        generate_seed().unwrap(),
        "phone".into(),
        vec![
            saved(format!("p2p://{p2p}")),
            saved(format!("tcp://{tcp}@studio.local:7417")),
            saved("tcp://not-a-key@studio.local:7417".into()),
        ],
        Arc::new(Counter::default()),
    )
    .unwrap();
    let ids = |address: &str| {
        companion
            .devices()
            .into_iter()
            .find(|device| device.address == address)
            .unwrap()
            .device_id
    };
    assert_eq!(p2p.len(), 43);
    assert_eq!(ids(&format!("p2p://{p2p}")), Some(p2p));
    assert_eq!(ids(&format!("tcp://{tcp}@studio.local:7417")), Some(tcp));
    assert_eq!(ids("tcp://not-a-key@studio.local:7417"), None);
    companion.shutdown();
}

/// Scrolling is the Pane's, shared by every viewer (ADR 0036): a swipe over a shell scrolls
/// it, the screen says how far, and "back to the newest" brings the offset to zero.
#[test]
fn scrolling_up_shows_in_the_screen_and_bottom_brings_it_back() {
    let server =
        BoundServer::bind(ServerConfig::ephemeral_tcp("127.0.0.1:0".parse().unwrap()).unwrap())
            .unwrap();
    let handle = server.handle();
    let endpoint = server.endpoint().clone();
    let Endpoint::Tcp(tcp) = &endpoint else {
        panic!("an ephemeral TCP Server answers over TCP");
    };
    let address = format!("tcp://{}@{}", tcp.server_key, tcp.authority());
    let seed = tcp.client_key.seed().to_vec();
    let server_thread = std::thread::spawn(move || server.run());

    let mut desktop = ClientConnection::connect_overview(&endpoint, "desktop").unwrap();
    let Ok(LayoutResult::WorkspaceCreated { pane_id, .. }) = desktop
        .layout(LayoutCommand::CreateWorkspace {
            root_directory: empty_root(),
            name: None,
        })
        .unwrap()
    else {
        panic!("the Workspace is created");
    };
    let pane = pane_id.as_u64();

    let companion = Companion::new(
        seed,
        "phone".into(),
        vec![SavedDevice {
            address: address.clone(),
            label: "desk".into(),
        }],
        Arc::new(Counter::default()),
    )
    .unwrap();
    companion.resume();
    wait_until("the connection", || {
        companion.devices()[0].status == DeviceStatus::Connected
    });
    companion.show_pane(Some(address.clone()), pane, 12, 40, 16, 32);
    wait_until("the Pane's terminal at the phone's size", || {
        companion
            .terminal(address.clone(), pane)
            .is_some_and(|screen| screen.rows == 12)
    });
    assert_eq!(
        companion
            .terminal(address.clone(), pane)
            .unwrap()
            .scrolled_lines,
        0
    );

    // Any shell prints a prompt per Enter, so forty of them leave history behind twelve rows.
    for _ in 0..40 {
        desktop
            .send_input(
                pane_id,
                vec![TerminalCommand::Key {
                    key: TerminalKey::Enter,
                    modifiers: TerminalModifiers::default(),
                    kind: TerminalKeyEventKind::Press,
                }],
            )
            .unwrap()
            .unwrap();
        std::thread::sleep(Duration::from_millis(10));
    }
    // A swipe is wheel motion; a shell does not track the mouse, so it scrolls.
    wait_until("the prompts to scroll the screen", || {
        companion.wheel(address.clone(), pane, 4, 4, 5);
        std::thread::sleep(Duration::from_millis(50));
        companion
            .terminal(address.clone(), pane)
            .is_some_and(|screen| screen.scrolled_lines >= 5)
    });

    companion.scroll_to_bottom(address.clone(), pane);
    wait_until("the viewport back at the bottom", || {
        companion
            .terminal(address.clone(), pane)
            .is_some_and(|screen| screen.scrolled_lines == 0)
    });

    companion.shutdown();
    handle.stop();
    drop(desktop);
    server_thread.join().unwrap().unwrap();
}

/// A phone the Server does not know is told so, not "can't connect" (ADR 0040): the app
/// offers pairing again instead of a retry.
#[test]
fn a_server_that_does_not_know_the_phone_marks_it_revoked() {
    let server =
        BoundServer::bind(ServerConfig::ephemeral_tcp("127.0.0.1:0".parse().unwrap()).unwrap())
            .unwrap();
    let handle = server.handle();
    let endpoint = server.endpoint().clone();
    let Endpoint::Tcp(tcp) = &endpoint else {
        panic!("an ephemeral TCP Server answers over TCP");
    };
    let address = format!("tcp://{}@{}", tcp.server_key, tcp.authority());
    let server_thread = std::thread::spawn(move || server.run());

    let stranger = condr_mobile::generate_seed().unwrap();
    let companion = Companion::new(
        stranger,
        "phone".into(),
        vec![SavedDevice {
            address: address.clone(),
            label: "desk".into(),
        }],
        Arc::new(Counter::default()),
    )
    .unwrap();
    companion.resume();
    wait_until("the refusal", || {
        matches!(
            companion.devices()[0].status,
            DeviceStatus::Revoked | DeviceStatus::Failed { .. }
        )
    });
    assert_eq!(companion.devices()[0].status, DeviceStatus::Revoked);

    companion.shutdown();
    handle.stop();
    server_thread.join().unwrap().unwrap();
}

/// A network between the phone and a Server that can be cut.
struct Link {
    address: std::net::SocketAddr,
    up: AtomicBool,
    dials: AtomicUsize,
    sockets: Mutex<Vec<TcpStream>>,
}

impl Link {
    fn to(server: String) -> Arc<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let link = Arc::new(Self {
            address: listener.local_addr().unwrap(),
            up: AtomicBool::new(true),
            dials: AtomicUsize::new(0),
            sockets: Mutex::default(),
        });
        let this = Arc::clone(&link);
        std::thread::spawn(move || {
            for phone in listener.incoming() {
                let phone = phone.unwrap();
                this.dials.fetch_add(1, Ordering::SeqCst);
                if !this.up.load(Ordering::SeqCst) {
                    continue;
                }
                let server = TcpStream::connect(&server).unwrap();
                for (from, to) in [(&phone, &server), (&server, &phone)] {
                    let (mut from, mut to) = (from.try_clone().unwrap(), to.try_clone().unwrap());
                    std::thread::spawn(move || std::io::copy(&mut from, &mut to));
                }
                this.sockets.lock().unwrap().extend([phone, server]);
            }
        });
        link
    }

    fn cut(&self) {
        self.up.store(false, Ordering::SeqCst);
        for socket in self.sockets.lock().unwrap().drain(..) {
            let _ = socket.shutdown(std::net::Shutdown::Both);
        }
    }

    fn mend(&self) {
        self.up.store(true, Ordering::SeqCst);
    }
}

/// A connection that drops with the app on screen is made again by itself, as the desktop's
/// is, but never from the background; one never made waits for the network or the person.
#[test]
fn a_dropped_connection_is_made_again_while_the_app_is_on_screen() {
    let server =
        BoundServer::bind(ServerConfig::ephemeral_tcp("127.0.0.1:0".parse().unwrap()).unwrap())
            .unwrap();
    let handle = server.handle();
    let Endpoint::Tcp(tcp) = server.endpoint().clone() else {
        panic!("an ephemeral TCP Server answers over TCP");
    };
    let link = Link::to(tcp.authority());
    let server_thread = std::thread::spawn(move || server.run());
    let companion = Companion::new(
        tcp.client_key.seed().to_vec(),
        "phone".into(),
        vec![SavedDevice {
            address: format!("tcp://{}@{}", tcp.server_key, link.address),
            label: "desk".into(),
        }],
        Arc::new(Counter::default()),
    )
    .unwrap();
    let status = || companion.devices()[0].status.clone();
    let connected = || status() == DeviceStatus::Connected;

    link.cut();
    companion.resume();
    wait_until("the first try to fail", || {
        !matches!(status(), DeviceStatus::Suspended | DeviceStatus::Connecting)
    });
    link.mend();
    companion.network_changed();
    wait_until("the network to bring it back", connected);

    link.cut();
    wait_until("the drop", || !connected());
    let dials = link.dials.load(Ordering::SeqCst);
    wait_until("two more tries", || {
        assert_eq!(status(), DeviceStatus::Connecting);
        link.dials.load(Ordering::SeqCst) >= dials + 2
    });
    link.mend();
    wait_until("the Device to be back by itself", connected);

    link.cut();
    wait_until("the drop", || !connected());
    companion.suspend();
    let dials = link.dials.load(Ordering::SeqCst);
    companion.network_changed();
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(status(), DeviceStatus::Suspended);
    assert_eq!(link.dials.load(Ordering::SeqCst), dials);

    companion.shutdown();
    handle.stop();
    server_thread.join().unwrap().unwrap();
}

/// One Server with one shell Pane, and a phone showing it at `rows` × `columns`.
struct Shown {
    companion: Arc<Companion>,
    address: String,
    pane: u64,
    endpoint: Endpoint,
    handle: condr_server::ServerHandle,
    thread: std::thread::JoinHandle<std::io::Result<()>>,
}

impl Shown {
    fn start(rows: u16, columns: u16) -> Self {
        Self::start_with(rows, columns, |config| config)
    }

    fn start_with(
        rows: u16,
        columns: u16,
        configure: impl FnOnce(ServerConfig) -> ServerConfig,
    ) -> Self {
        let config = ServerConfig::ephemeral_tcp("127.0.0.1:0".parse().unwrap()).unwrap();
        let server = BoundServer::bind(configure(config)).unwrap();
        let handle = server.handle();
        let endpoint = server.endpoint().clone();
        let Endpoint::Tcp(tcp) = &endpoint else {
            panic!("an ephemeral TCP Server answers over TCP");
        };
        let address = format!("tcp://{}@{}", tcp.server_key, tcp.authority());
        let seed = tcp.client_key.seed().to_vec();
        let thread = std::thread::spawn(move || server.run());
        let mut desktop = ClientConnection::connect_overview(&endpoint, "desktop").unwrap();
        let Ok(LayoutResult::WorkspaceCreated { pane_id, .. }) = desktop
            .layout(LayoutCommand::CreateWorkspace {
                root_directory: empty_root(),
                name: None,
            })
            .unwrap()
        else {
            panic!("the Workspace is created");
        };
        drop(desktop);
        let companion = Companion::new(
            seed,
            "phone".into(),
            vec![SavedDevice {
                address: address.clone(),
                label: "desk".into(),
            }],
            Arc::new(Counter::default()),
        )
        .unwrap();
        companion.resume();
        wait_until("the connection", || {
            companion.devices()[0].status == DeviceStatus::Connected
        });
        let pane = pane_id.as_u64();
        companion.show_pane(Some(address.clone()), pane, rows, columns, 16, 32);
        wait_until("the Pane at the phone's size", || {
            companion
                .terminal(address.clone(), pane)
                .is_some_and(|screen| screen.rows == rows && screen.columns == columns)
        });
        Self {
            companion,
            address,
            pane,
            endpoint,
            handle,
            thread,
        }
    }

    fn screen(&self) -> Option<TerminalScreen> {
        self.companion.terminal(self.address.clone(), self.pane)
    }

    fn status(&self) -> DeviceStatus {
        self.companion.devices()[0].status.clone()
    }

    /// The Pane's size as a fresh Bootstrap tells it.
    fn server_size(&self) -> Option<TerminalSize> {
        let desktop = ClientConnection::connect(&self.endpoint, "check").unwrap();
        let bootstrap = desktop.bootstrap().unwrap();
        let terminal = bootstrap
            .terminals
            .iter()
            .find(|terminal| terminal.pane_id.as_u64() == self.pane)?;
        terminal.view.as_ref().map(|view| view.size)
    }

    /// A desktop window that never reported focus sizes the Pane, which it can only once
    /// the phone has given the size back (ADR 0036).
    fn desktop_resizes(&self, rows: u16, columns: u16) {
        let size = TerminalSize::new(rows, columns);
        let mut desktop = ClientConnection::connect_overview(&self.endpoint, "desktop").unwrap();
        wait_until("the phone to give the size back", || {
            desktop
                .send_input(
                    PaneId::from_u64(self.pane),
                    vec![TerminalCommand::Resize(size)],
                )
                .unwrap()
                .unwrap();
            self.server_size() == Some(size)
        });
    }

    fn desktop_types(&self, text: &str) {
        let mut desktop = ClientConnection::connect_overview(&self.endpoint, "desktop").unwrap();
        desktop
            .send_input(
                PaneId::from_u64(self.pane),
                vec![TerminalCommand::Text(text.into())],
            )
            .unwrap()
            .unwrap();
    }

    fn stop(self) {
        self.companion.shutdown();
        self.handle.stop();
        self.thread.join().unwrap().unwrap();
    }
}

fn row_text(screen: &TerminalScreen, row: u16) -> String {
    let columns = usize::from(screen.columns);
    screen.cells[usize::from(row) * columns..][..columns]
        .iter()
        .map(|cell| {
            if cell.text.is_empty() {
                " "
            } else {
                cell.text.as_str()
            }
        })
        .collect()
}

/// Where `word` is on the screen, as (row, column).
fn find(screen: &TerminalScreen, word: &str) -> Option<(u16, u16)> {
    (0..screen.rows).find_map(|row| {
        row_text(screen, row)
            .find(word)
            .map(|column| (row, column as u16))
    })
}

/// A long press selects a word in the Pane's shared selection, shown in the selection's
/// colours, and Copy brings its text back (ADR 0008, ADR 0041).
#[test]
fn a_long_press_selects_a_word_and_copy_returns_it() {
    let shown = Shown::start(12, 60);
    shown
        .companion
        .send_text(shown.address.clone(), shown.pane, "echo CONDRWORD".into());
    shown
        .companion
        .send_key(shown.address.clone(), shown.pane, Key::Enter, false);
    // The word is printed under the command line that typed it.
    wait_until("the echoed word", || {
        shown.screen().is_some_and(|screen| {
            (0..screen.rows)
                .filter(|row| row_text(&screen, *row).trim() == "CONDRWORD")
                .count()
                == 1
        })
    });
    let screen = shown.screen().unwrap();
    let row = (0..screen.rows)
        .find(|row| row_text(&screen, *row).trim() == "CONDRWORD")
        .unwrap();
    let (_, column) = find(&screen, "CONDRWORD")
        .filter(|(found, _)| *found == row)
        .unwrap_or((row, 0));

    shown
        .companion
        .select_word(shown.address.clone(), shown.pane, row, column + 2);
    wait_until("the selection on screen", || {
        shown.screen().is_some_and(|screen| {
            screen.has_selection
                && screen.cells
                    [usize::from(row) * usize::from(screen.columns) + usize::from(column)]
                .background
                    != screen.background
        })
    });
    shown.companion.take_events();
    shown
        .companion
        .copy_selection(shown.address.clone(), shown.pane);
    let mut copied = None;
    wait_until("the copied text", || {
        copied = shown
            .companion
            .take_events()
            .into_iter()
            .find_map(|event| match event {
                Event::Copied { text } => Some(text),
                _ => None,
            });
        copied.is_some()
    });
    assert_eq!(copied.as_deref(), Some("CONDRWORD"));

    shown
        .companion
        .clear_selection(shown.address.clone(), shown.pane);
    wait_until("the selection gone", || {
        shown.screen().is_some_and(|screen| !screen.has_selection)
    });
    shown.stop();
}

/// Pasted text reaches the program as a paste, then Return runs it (ADR 0041).
#[test]
fn pasted_text_runs_once_return_is_pressed() {
    let shown = Shown::start(12, 60);
    shown.companion.paste(
        shown.address.clone(),
        shown.pane,
        "echo CONDR_PASTED".into(),
    );
    shown
        .companion
        .send_key(shown.address.clone(), shown.pane, Key::Enter, false);
    wait_until("the pasted command's output", || {
        shown.screen().is_some_and(|screen| {
            (0..screen.rows).any(|row| row_text(&screen, row).trim() == "CONDR_PASTED")
        })
    });
    shown.stop();
}

/// A Device goes by the name the person gives it on the phone; a blank name changes nothing.
#[test]
fn a_device_is_renamed_on_the_phone() {
    let shown = Shown::start(12, 60);
    let label = |companion: &Companion| {
        companion
            .devices()
            .into_iter()
            .find(|device| device.address == shown.address)
            .map(|device| device.label)
    };
    shown
        .companion
        .rename(shown.address.clone(), "  studio  ".into());
    assert_eq!(label(&shown.companion).as_deref(), Some("studio"));
    shown.companion.rename(shown.address.clone(), "   ".into());
    assert_eq!(label(&shown.companion).as_deref(), Some("studio"));
    shown.stop();
}

/// Send is a paste and a Return the program has had time to take, in one command
/// (ADR 0041).
#[test]
fn a_submitted_draft_runs_without_a_separate_return() {
    let shown = Shown::start(12, 60);
    shown.companion.submit(
        shown.address.clone(),
        shown.pane,
        "echo CONDR_SUBMITTED".into(),
    );
    wait_until("the submitted command's output", || {
        shown.screen().is_some_and(|screen| {
            (0..screen.rows).any(|row| row_text(&screen, row).trim() == "CONDR_SUBMITTED")
        })
    });
    shown.stop();
}

/// Leaving the screen gives the shown Pane's size back at once, and coming back takes it
/// again with a fresh Bootstrap, even when the two follow each other at once (ADR 0040).
#[test]
fn suspend_gives_the_size_back_and_resume_takes_it_again() {
    let shown = Shown::start(12, 60);
    shown.companion.suspend();
    assert_eq!(shown.status(), DeviceStatus::Suspended);
    shown.desktop_resizes(30, 100);
    shown.desktop_types("echo while-away\r");

    shown.companion.resume();
    wait_until("the phone's size again", || {
        shown.server_size() == Some(TerminalSize::new(12, 60).with_cell_size(16, 32))
    });
    wait_until("what happened while away", || {
        shown.screen().is_some_and(|screen| {
            (screen.rows, screen.columns) == (12, 60) && find(&screen, "while-away").is_some()
        })
    });

    shown.companion.suspend();
    shown.companion.resume();
    wait_until("the connection again", || {
        shown.status() == DeviceStatus::Connected
    });
    wait_until("the phone's size again", || {
        shown.server_size() == Some(TerminalSize::new(12, 60).with_cell_size(16, 32))
    });
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        shown.status(),
        DeviceStatus::Connected,
        "the closed connection does not mark the new one"
    );
    shown.stop();
}

/// Under Control Center or the app switcher the phone stays connected but gives the shown
/// Pane's size back, and takes it again, at the size it measured meanwhile, once the app
/// is active (ADR 0041).
#[test]
fn an_inactive_app_gives_the_size_back_until_it_is_active_again() {
    let shown = Shown::start(12, 60);
    shown.companion.set_active(false);
    shown.desktop_resizes(30, 100);
    wait_until("the phone to follow the desktop's size", || {
        shown.screen().is_some_and(|screen| screen.columns == 100)
    });
    shown
        .companion
        .show_pane(Some(shown.address.clone()), shown.pane, 14, 60, 16, 32);

    shown.companion.set_active(true);
    wait_until("the phone's size again", || {
        shown.server_size() == Some(TerminalSize::new(14, 60).with_cell_size(16, 32))
    });
    shown.stop();
}

/// Leaving the screen breaks off a dial still in its handshake: the socket closes at once
/// rather than when the handshake times out, and no failure turns up later (ADR 0040).
#[test]
fn suspend_breaks_off_a_dial_in_progress() {
    // A Server that takes the connection and never answers the handshake.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let server_key = condr_mobile::fingerprint(condr_mobile::generate_seed().unwrap()).unwrap();
    let address = format!("tcp://{server_key}@{}", listener.local_addr().unwrap());
    let companion = Companion::new(
        condr_mobile::generate_seed().unwrap(),
        "phone".into(),
        vec![SavedDevice {
            address,
            label: "desk".into(),
        }],
        Arc::new(Counter::default()),
    )
    .unwrap();
    companion.resume();
    let (mut socket, _) = listener.accept().unwrap();
    let mut first = [0; 1];
    socket.read_exact(&mut first).unwrap();

    let started = Instant::now();
    companion.suspend();
    assert_eq!(companion.devices()[0].status, DeviceStatus::Suspended);
    socket
        .set_read_timeout(Some(Duration::from_secs(2)))
        .unwrap();
    let mut rest = Vec::new();
    socket
        .read_to_end(&mut rest)
        .expect("the phone closes the socket");
    assert!(
        started.elapsed() < Duration::from_secs(1),
        "closed at once, not when the handshake timed out: {:?}",
        started.elapsed()
    );
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        companion.devices()[0].status,
        DeviceStatus::Suspended,
        "no failure turns up later"
    );
    companion.shutdown();
}

/// ADR 0065: an image a program in the shown Pane draws reaches the phone as a placement
/// in its cells, and its PNG arrives over the Device's Stream connection.
#[test]
fn an_image_in_the_shown_pane_is_placed_and_fetched() {
    let server =
        BoundServer::bind(ServerConfig::ephemeral_tcp("127.0.0.1:0".parse().unwrap()).unwrap())
            .unwrap();
    let handle = server.handle();
    let endpoint = server.endpoint().clone();
    let Endpoint::Tcp(tcp) = &endpoint else {
        panic!("an ephemeral TCP Server answers over TCP");
    };
    let address = format!("tcp://{}@{}", tcp.server_key, tcp.authority());
    let seed = tcp.client_key.seed().to_vec();
    let server_thread = std::thread::spawn(move || server.run());

    let mut desktop = ClientConnection::connect_overview(&endpoint, "desktop").unwrap();
    let Ok(LayoutResult::WorkspaceCreated { pane_id, .. }) = desktop
        .layout(LayoutCommand::CreateWorkspace {
            root_directory: empty_root(),
            name: None,
        })
        .unwrap()
    else {
        panic!("the Workspace is created");
    };
    let pane = pane_id.as_u64();
    let companion = Companion::new(
        seed,
        "phone".into(),
        vec![SavedDevice {
            address: address.clone(),
            label: "desk".into(),
        }],
        Arc::new(Counter::default()),
    )
    .unwrap();
    companion.resume();
    wait_until("the connection", || {
        companion.devices()[0].status == DeviceStatus::Connected
    });
    companion.show_pane(Some(address.clone()), pane, 12, 40, 16, 32);
    wait_until("the phone's cells to size the Pane", || {
        companion
            .terminal(address.clone(), pane)
            .is_some_and(|screen| screen.rows == 12)
    });
    // A red 48×64 RGBA image, three cells wide and two tall at the phone's 16×32 cells:
    // three pixels are twelve bytes, sixteen characters of base64. Typed out, the line
    // editor would echo all of it; `cat` prints it at once.
    let pixels = "/wAA//8AAP//AAD/".repeat(48 * 64 / 3);
    let sequence = std::env::temp_dir().join(format!("condr-image-{}.txt", std::process::id()));
    std::fs::write(
        &sequence,
        format!("\x1b_Ga=T,q=2,f=32,s=48,v=64,i=9;{pixels}\x1b\\"),
    )
    .unwrap();
    desktop
        .send_input(
            pane_id,
            vec![TerminalCommand::Text(format!(
                "cat '{}'; echo\r",
                sequence.display()
            ))],
        )
        .unwrap()
        .unwrap();
    let mut placed = None;
    wait_until("the image to be placed and fetched", || {
        let Some(screen) = companion.terminal(address.clone(), pane) else {
            return false;
        };
        placed = screen.images.first().cloned();
        placed
            .as_ref()
            .is_some_and(|image| companion.terminal_image(image.key.clone()).is_some())
    });
    let image = placed.unwrap();
    assert_eq!((image.width, image.height), (3., 2.));
    assert_eq!((image.source_width, image.source_height), (1., 1.));
    let png = companion.terminal_image(image.key).unwrap();
    assert!(png.starts_with(b"\x89PNG"));
    let _ = std::fs::remove_file(sequence);

    companion.shutdown();
    drop(desktop);
    handle.stop();
    server_thread.join().unwrap().unwrap();
}

/// A directory of the test's own, gone with it.
struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("condr-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        // The Server names folders by their real path; macOS's temp directory is a link.
        Self(root.canonicalize().unwrap())
    }

    fn path(&self, name: &str) -> String {
        self.0.join(name).to_string_lossy().into_owned()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Shown {
    fn workspaces(&self) -> Vec<WorkspaceView> {
        self.companion.workspaces(self.address.clone())
    }

    fn names(&self) -> Vec<String> {
        self.workspaces()
            .into_iter()
            .map(|workspace| workspace.name)
            .collect()
    }

    fn workspace_of(&self, pane: u64) -> WorkspaceView {
        self.workspaces()
            .into_iter()
            .find(|workspace| workspace.panes.iter().any(|each| each.id == pane))
            .expect("a new Pane is listed once its Call is answered")
    }

    fn create(&self, place: NewWorkspace) -> Result<u64, MobileError> {
        self.companion
            .create_workspace(self.address.clone(), place, None, false)
    }
}

/// A Workspace is found, made, renamed, pinned, moved and closed from the phone (ADR 0112).
#[test]
fn the_phone_manages_a_devices_workspaces() {
    let shown = Shown::start(12, 60);
    let (companion, address) = (&shown.companion, &shown.address);
    let scratch = Scratch::new("phone-workspaces");
    std::fs::create_dir(scratch.0.join("api")).unwrap();

    let listed = companion
        .browse(address.clone(), scratch.0.to_string_lossy().into_owned())
        .unwrap();
    assert_eq!(listed.folders.len(), 1);
    assert_eq!(listed.folders[0].name, "api");
    assert_eq!(listed.folders[0].path, scratch.path("api"));

    let api = shown
        .create(NewWorkspace::Open {
            path: listed.folders[0].path.clone(),
        })
        .unwrap();
    let web = shown
        .create(NewWorkspace::Directory {
            parent: listed.path.clone(),
            name: "web".into(),
        })
        .unwrap();
    assert!(scratch.0.join("web").is_dir());
    let (api, web) = (shown.workspace_of(api), shown.workspace_of(web));
    assert!(!api.takes_worktrees && !api.managed_worktree);
    assert!(
        companion
            .places(address.clone())
            .iter()
            .any(|place| place.path == listed.path),
        "the folder that holds an open Workspace is offered"
    );

    let refused = shown.create(NewWorkspace::Directory {
        parent: listed.path.clone(),
        name: "web".into(),
    });
    assert!(
        matches!(refused, Err(MobileError::Refused(_))),
        "{refused:?}"
    );

    companion.rename_workspace(address.clone(), web.id, " shop ".into());
    companion.pin_workspace(address.clone(), web.id, true);
    wait_until("the renamed Workspace at the top", || {
        shown.names().first().map(String::as_str) == Some("shop") && shown.workspaces()[0].pinned
    });
    companion.move_workspace(address.clone(), api.id, 1);
    wait_until("the moved Workspace after the pinned one", || {
        shown.names()[1] == "api"
    });

    let terminal = companion
        .create_terminal(address.clone(), api.id, None)
        .unwrap();
    assert_eq!(shown.workspace_of(terminal).id, api.id);
    companion.close_terminal(address.clone(), terminal);
    wait_until("the terminal to close", || {
        shown.workspaces()[1].panes.len() == 1
    });
    companion.close_workspace(address.clone(), api.id);
    wait_until("the Workspace to close", || {
        !shown.names().contains(&"api".to_owned())
    });
    assert!(scratch.0.join("api").is_dir(), "closing keeps the files");

    // What nobody waits for says so when it is refused.
    companion.take_events();
    companion.close_workspace(address.clone(), api.id);
    wait_until("the refusal", || {
        companion
            .take_events()
            .iter()
            .any(|event| matches!(event, Event::Error { .. }))
    });
    shown.stop();
}

#[cfg(unix)]
fn git(root: &std::path::Path, arguments: &[&str]) {
    let output = std::process::Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args(arguments)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
}

/// New Worktree runs the setup it showed, Remove Worktree names what goes and offers to
/// skip a teardown that failed, and an answer the connection ended before is
/// `Interrupted` at once (ADR 0084, ADR 0085, ADR 0112).
#[cfg(unix)]
#[test]
fn the_phone_makes_and_removes_a_worktree() {
    let scratch = Scratch::new("phone-worktrees");
    // A setup runs in a shell that marks each command's end, which macOS's bash 3.2 does not.
    let shell = if cfg!(target_os = "macos") {
        "/bin/zsh"
    } else {
        "/bin/bash"
    };
    let config = scratch.0.join("config.toml");
    std::fs::write(&config, format!("[server.terminal]\nshell = '{shell}'\n")).unwrap();
    let shown = Shown::start_with(12, 60, |server| server.with_config_path(config));
    let (companion, address) = (&shown.companion, &shown.address);
    let root = scratch.0.join("api");
    std::fs::create_dir(&root).unwrap();
    git(&root, &["init", "-q", "-b", "main"]);
    std::fs::write(
        root.join("condr.toml"),
        "[worktree]\nsetup = \"touch ready\"\nteardown = \"sleep 1; exit 3\"\n",
    )
    .unwrap();
    git(&root, &["add", "."]);
    git(&root, &["commit", "-q", "-m", "first"]);

    let pane = shown
        .create(NewWorkspace::Open {
            path: scratch.path("api"),
        })
        .unwrap();
    wait_until("the repository to be noticed", || {
        shown.workspace_of(pane).takes_worktrees
    });
    let repository = shown.workspace_of(pane).id;
    let options = companion
        .worktree_options(address.clone(), repository)
        .unwrap();
    assert_eq!(options.branches, ["main"]);
    assert_eq!(options.current.as_deref(), Some("main"));
    assert_eq!(options.setup.as_deref(), Some("touch ready"));
    assert!(!options.setup_approved);

    let pane = shown
        .create(NewWorkspace::Worktree {
            workspace: repository,
            branch: "feat/login".into(),
            start: options.current,
            setup: options.setup,
        })
        .unwrap();
    let worktree = shown.workspace_of(pane);
    assert!(worktree.managed_worktree && !worktree.takes_worktrees);
    let folder = std::path::PathBuf::from(&worktree.root);
    wait_until("the setup to run", || folder.join("ready").exists());

    let removal = companion
        .worktree_removal(address.clone(), worktree.id)
        .unwrap();
    assert_eq!(removal.changes, ["ready"]);
    assert_eq!(removal.change_count, 1);
    assert_eq!(removal.branch.as_deref(), Some("feat/login"));
    let remove = |skip_teardown| {
        companion.remove_worktree(
            address.clone(),
            worktree.id,
            removal.clone(),
            true,
            skip_teardown,
        )
    };

    // The phone leaves while the teardown runs: nothing waits for an answer that is lost.
    let left = std::thread::scope(|scope| {
        let removing = scope.spawn(|| remove(false));
        std::thread::sleep(Duration::from_millis(300));
        let left = Instant::now();
        companion.suspend();
        assert!(matches!(
            removing.join().unwrap(),
            Err(MobileError::Interrupted(_))
        ));
        left.elapsed()
    });
    assert!(left < Duration::from_millis(600), "{left:?}");
    companion.resume();
    wait_until("the connection", || {
        shown.status() == DeviceStatus::Connected
    });

    let failed = remove(false);
    assert!(
        matches!(failed, Err(MobileError::TeardownFailed(_))),
        "{failed:?}"
    );
    assert!(folder.is_dir());
    remove(true).unwrap();
    assert!(!folder.exists());
    assert!(!shown.workspaces().iter().any(|each| each.id == worktree.id));
    shown.stop();
}
