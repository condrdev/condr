//! How a remote Device is reached and how busy its machine is, beside its heading in the
//! sidebar and under Settings > General (ADR 0113).

use super::*;
use crate::app::device_details::{LinkText, MachineText};
use crate::app::settings::SettingsPageId;
use condr_core::protocol::{AdminRequest, PeerRoute, Request};

const CARD: &str = "device-card-1";

fn machine(window: &mut VisualTestContext, view: &Entity<Condr>) -> Option<MachineText> {
    window.read(|app| {
        let connection = view.read(app).connection(1).unwrap();
        MachineText::of(&connection.details.machine, Instant::now())
    })
}

fn link(window: &mut VisualTestContext, view: &Entity<Condr>) -> Option<LinkText> {
    window.read(|app| {
        let connection = view.read(app).connection(1).unwrap();
        LinkText::of(
            &connection.endpoint,
            &connection.details.link,
            Instant::now(),
        )
    })
}

fn card_after(window: &mut VisualTestContext, millis: u64) -> bool {
    window
        .executor()
        .advance_clock(Duration::from_millis(millis));
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    window.debug_bounds(CARD).is_some()
}

#[test]
fn a_remote_devices_card_opens_beside_its_whole_heading_and_stays_under_the_pointer() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (server, endpoint) = start_tcp_server();
    let (view, window, _server) = connected_condr_with(&mut cx, server, endpoint);
    settle_sidebars(window, &view);
    let heading = window.debug_bounds("server-heading-1-row").unwrap();
    let name = window.debug_bounds("server-heading-1").unwrap();
    // On the row but past the name, which is too small a target alone.
    let beside_name = point(name.right() + px(20.), heading.center().y);
    let away = point(heading.right() + px(300.), px(400.));
    let to = |window: &mut VisualTestContext, at| {
        window.simulate_mouse_move(at, None, Modifiers::default());
        window.run_until_parked();
    };

    to(window, beside_name);
    assert!(
        !card_after(window, 300),
        "it opened before the pointer rested"
    );
    assert!(card_after(window, 400));
    let card = window.debug_bounds(CARD).unwrap();
    assert!(
        card.left() >= heading.right(),
        "{card:?} beside {heading:?}"
    );
    assert!(
        wait_until(window, |window| link(window, &view)
            .is_some_and(|link| link.method == "Direct" && link.latency != "—")),
        "the Device answered no Ping"
    );
    assert!(
        wait_until(window, |window| machine(window, &view)
            .is_some_and(|machine| !machine.system.is_empty())),
        "the Device did not say what its machine is"
    );
    assert!(card_after(window, 0));
    let with_machine = window.debug_bounds(CARD).unwrap().size.height;
    // Drawn at once, before another answer can arrive.
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.connection_mut(1).unwrap().details.machine = Default::default();
            cx.notify();
        });
        _ = window.draw(cx);
    });
    assert!(
        with_machine > window.debug_bounds(CARD).unwrap().size.height,
        "the machine's rows are missing"
    );

    window.simulate_mouse_down(beside_name, MouseButton::Left, Modifiers::default());
    assert!(!card_after(window, 0));
    window.simulate_mouse_up(beside_name, MouseButton::Left, Modifiers::default());
    assert!(
        !card_after(window, 5_000),
        "it waits for the pointer to come back"
    );
    to(window, away);
    to(window, beside_name);
    assert!(card_after(window, 700));

    // Crossing the gap to the card keeps it, for as long as the pointer rests on it.
    let on_card = window.debug_bounds(CARD).unwrap().center();
    let gap = point(heading.right() + px(4.), heading.center().y);
    to(window, gap);
    assert!(card_after(window, 200), "it closed on the way to it");
    to(window, on_card);
    assert!(card_after(window, 5_000), "it closed under the pointer");
    // So does going back, and one move from the heading straight onto it.
    to(window, beside_name);
    assert!(card_after(window, 5_000));
    to(window, on_card);
    assert!(card_after(window, 5_000));
    window.simulate_click(on_card, Modifiers::default());
    assert!(card_after(window, 0), "a press on the card closed it");
    to(window, away);
    assert!(!card_after(window, 400));

    // Passing over the heading opens nothing later.
    to(window, beside_name);
    assert!(!card_after(window, 300));
    to(window, away);
    assert!(!card_after(window, 5_000));

    // A lost connection has no link to show, nor has this machine's own Server.
    let changes: [fn(&mut ServerConnection); 2] = [
        |connection| connection.status = ConnectionStatus::Disconnected,
        |connection| {
            connection.status = ConnectionStatus::Connected;
            connection.endpoint = Endpoint::local("/tmp/condr.sock");
        },
    ];
    for change in changes {
        window.update(|_, cx| {
            view.update(cx, |this, cx| {
                change(this.connection_mut(1).unwrap());
                cx.notify();
            })
        });
        to(window, beside_name);
        assert!(!card_after(window, 700));
        to(window, away);
    }
}

#[test]
fn a_peer_to_peer_devices_path_comes_from_this_machines_server() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let peer = condr_client::DeviceKey::generate().unwrap().public();
    // Connection 1 answers as this machine's Server; 2 is the Device it dialled.
    let sent = capture_outgoing(window, &view);
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            let endpoint = Endpoint::parse(&format!("p2p://{peer}"), None).unwrap();
            let mut remote = ServerConnection::new(2, "studio".into(), endpoint);
            remote.status = ConnectionStatus::Connected;
            this.connections.push(remote);
            this.refresh_details(2, cx);
        })
    });
    let asked = sent.try_iter().find_map(|message| match message {
        ClientMessage::Call(call) => match call.request {
            Request::Admin(AdminRequest::GetPeerPath(request)) => Some(request.device),
            _ => None,
        },
        _ => None,
    });
    assert_eq!(asked, Some(*peer.as_bytes()));

    let path = window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.peer_path_answered(
                *peer.as_bytes(),
                Some(PeerRoute::Relay("la.relay.condr.dev".into())),
            );
            let connection = this.connection(2).unwrap();
            LinkText::of(
                &connection.endpoint,
                &connection.details.link,
                Instant::now(),
            )
            .unwrap()
            .path()
        })
    });
    assert_eq!(path, "Relay · la.relay.condr.dev");
}

#[test]
fn settings_general_shows_a_remote_devices_link_and_none_for_this_machine() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (server, endpoint) = start_tcp_server();
    let (view, window, _server) = connected_condr_with(&mut cx, server, endpoint);
    window.update(|window, cx| view.update(cx, |this, cx| this.open_settings(window, cx)));
    window.run_until_parked();
    let settings = window.read(|app| view.read(app).settings.clone().unwrap());
    let found = |window: &mut VisualTestContext| {
        window.update(|window, cx| {
            let latency = rust_i18n::t!("connection.link.latency");
            settings.update(cx, |this, cx| {
                this.find_settings(&latency, window, cx)
                    .iter()
                    .any(|found| found.title().shown == latency.as_ref())
            })
        })
    };
    assert!(found(window));

    window.update(|_, cx| select_settings_page(&settings, SettingsPageId::General, cx));
    assert!(
        wait_until(window, |window| link(window, &view)
            .is_some_and(|link| link.latency != "—")),
        "the page measured nothing"
    );

    // This machine's own page says how busy it is, and nothing of a link.
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            let connection = this.connection_mut(1).unwrap();
            connection.endpoint = Endpoint::local("/tmp/condr.sock");
            connection.details = Default::default();
            this.refresh_details(1, cx);
        })
    });
    assert!(!found(window));
    assert!(wait_until(window, |window| machine(window, &view).is_some()));
}
