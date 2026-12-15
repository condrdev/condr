use super::*;
use crate::app::ports::PortsScope;
use crate::app::window_view::WindowScope;
use std::io::{Read as _, Write as _};

/// A loopback service on "the Device" that echoes each connection.
fn echo_service() -> u16 {
    let service = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = service.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for mut socket in service.incoming().flatten() {
            std::thread::spawn(move || {
                let mut buffer = [0; 64];
                while let Ok(read) = socket.read(&mut buffer) {
                    if read == 0 || socket.write_all(&buffer[..read]).is_err() {
                        break;
                    }
                }
            });
        }
    });
    port
}

/// Whether a connection to `local` reaches the echo service and back.
fn echoes(local: u16) -> bool {
    let Ok(mut socket) = std::net::TcpStream::connect(("127.0.0.1", local)) else {
        return false;
    };
    let _ = socket.set_read_timeout(Some(Duration::from_secs(2)));
    let mut echoed = [0; 4];
    socket.write_all(b"ping").is_ok()
        && socket.read_exact(&mut echoed).is_ok()
        && &echoed == b"ping"
}

fn draw(window: &mut VisualTestContext) {
    window.update(|window, cx| _ = window.draw(cx));
}

fn click(window: &mut VisualTestContext, selector: &'static str) {
    draw(window);
    let bounds = window
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is drawn"));
    window.simulate_click(bounds.center(), Modifiers::default());
    window.run_until_parked();
    draw(window);
}

fn page(window: &mut VisualTestContext, view: &Entity<Condr>) -> ContentPage {
    window.read(|app| view.read(app).main_view().page)
}

fn has_dialog(window: &mut VisualTestContext) -> bool {
    window.update(|window, cx| window.has_active_dialog(cx))
}

/// The Forward Ports page end to end (ADR 0061, ADR 0094): the sidebar's row opens it over
/// the content area and leaves it, Forward a Port's dialog forwards a port of a TCP Device
/// and refuses what is not a port under its field, a connection to the local port reaches
/// the Device's loopback, Stop ends it, and choosing a Device or a Pane leaves the page.
#[test]
fn the_ports_page_forwards_a_devices_port_and_stops_it() {
    let _serial_guard = acquire_visual_test_lock();
    let remote = echo_service();

    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (server, endpoint) = start_tcp_server();
    let (view, window, _server) = connected_condr_with(&mut cx, server, endpoint);
    draw(window);
    assert!(window.debug_bounds("ports-page").is_none());

    // The row opens the page, and leaves it.
    click(window, "sidebar-ports");
    assert_eq!(page(window, &view), ContentPage::Ports(PortsScope::All));
    assert!(window.debug_bounds("ports-page").is_some());
    assert!(window.debug_bounds("condr-right-sidebar").is_none());
    click(window, "sidebar-ports");
    assert_eq!(page(window, &view), ContentPage::Workspace);
    click(window, "sidebar-ports");

    // Even the only remote Device has the Device menu, and nothing forwarded says how to
    // start.
    assert!(window.debug_bounds("ports-scope").is_some());
    assert!(window.debug_bounds("ports-empty").is_some());
    assert!(window.debug_bounds("sidebar-ports-count").is_none());

    // A port that is not one is refused under its field, in the dialog.
    click(window, "forward-port");
    assert!(has_dialog(window));
    assert!(window.debug_bounds("ports-device").is_some());
    window
        .update(|window, cx| view.update(cx, |this, cx| this.fill_ports_form("0", "", window, cx)));
    click(window, "dialog-primary-action");
    assert!(
        window
            .read(|app| view.read(app).ports_form_error())
            .is_some()
    );
    assert!(window.debug_bounds("field-error").is_some());
    assert!(has_dialog(window));

    // A port forwards, and the dialog closes on its card.
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.fill_ports_form(&remote.to_string(), "", window, cx)
        })
    });
    click(window, "dialog-primary-action");
    assert!(
        wait_until(window, |window| {
            window.read(|app| !view.read(app).forward_local_ports(1).is_empty())
        }),
        "the forward did not start: {:?}",
        window.read(|app| view.read(app).ports_form_error())
    );
    window.run_until_parked();
    assert!(!has_dialog(window));
    assert!(
        window
            .read(|app| view.read(app).ports_form_device())
            .is_none()
    );
    draw(window);
    assert!(window.debug_bounds("ports-empty").is_none());
    assert!(window.debug_bounds("sidebar-ports-count").is_some());
    assert!(
        window
            .debug_bounds(leaked_selector(format!("forward-more-1-{remote}")))
            .is_some(),
        "the forward's card has ⋯"
    );

    let local = window.read(|app| view.read(app).forward_local_ports(1))[0];
    let mut socket = std::net::TcpStream::connect(("127.0.0.1", local)).unwrap();
    socket.set_read_timeout(Some(TEST_TIMEOUT)).unwrap();
    socket.write_all(b"through the GUI").unwrap();
    let mut echoed = [0; 15];
    socket.read_exact(&mut echoed).unwrap();
    assert_eq!(&echoed, b"through the GUI");
    drop(socket);

    // Stop, under the card's ⋯, ends it.
    window.update(|_, cx| view.update(cx, |this, cx| this.stop_forward_now(1, remote, cx)));
    window.run_until_parked();
    assert!(window.read(|app| view.read(app).forward_local_ports(1).is_empty()));
    assert!(std::net::TcpStream::connect(("127.0.0.1", local)).is_err());

    // A Device removed since shows as All Devices, whose Forward a Port picks one there is.
    window.update(|window, cx| {
        view.update(cx, |this, _| {
            this.window_view_mut(window).page = ContentPage::Ports(PortsScope::Device(42));
        })
    });
    click(window, "forward-port");
    assert_eq!(
        window.read(|app| view.read(app).ports_form_device()),
        Some(1)
    );
    click(window, "dialog-cancel");
    assert!(!has_dialog(window));

    // Choosing a Device in the sidebar leaves the page.
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.window_view_mut(window).page = ContentPage::Ports(PortsScope::Device(1));
            this.select_server(1, window, cx);
        })
    });
    window.read(|app| {
        assert!(
            view.read(app)
                .windows
                .iter()
                .all(|v| v.page == ContentPage::Workspace)
        );
    });

    // So does choosing an Agent's Pane.
    let root = TestDirectory::new("ports-leave-by-pane");
    let (_, _, pane_id) = super::dock::create_workspace(window, &view, &root);
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.open_ports(PortsScope::All, window, cx);
            assert!(this.select_pane(1, pane_id, window, cx));
        })
    });
    window.read(|app| {
        assert!(
            view.read(app)
                .windows
                .iter()
                .all(|v| v.page == ContentPage::Workspace)
        );
    });
}

/// Without a remote Device the page says so and offers to connect one, rather than a
/// form with nothing to forward from; a local Device's own window has no row (ADR 0094).
#[test]
fn without_a_remote_device_the_ports_page_offers_to_connect_one() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    click(window, "sidebar-ports");
    assert_eq!(page(window, &view), ContentPage::Ports(PortsScope::All));
    assert!(window.debug_bounds("ports-empty").is_some());
    assert!(window.debug_bounds("ports-connect").is_some());
    assert!(window.debug_bounds("forward-port").is_none());
    assert!(window.debug_bounds("ports-scope").is_none());

    let scope = WindowScope::Device(1);
    window.update(|window, cx| {
        view.update(cx, |this, cx| this.open_in_new_window(scope, window, cx))
    });
    window.run_until_parked();
    let handle = window
        .read(|app| view.read(app).window_for(scope))
        .expect("the Device has its own window");
    let mut detached = VisualTestContext::from_window(handle, window);
    draw(&mut detached);
    assert!(detached.debug_bounds("sidebar-search").is_some());
    assert!(detached.debug_bounds("sidebar-ports").is_none());
}

/// The Device menu marks a Device not connected once it is disconnected, not while it
/// connects or reconnects, as the sidebar and Tasks' scope menu do (ADR 0094).
#[test]
fn the_device_menu_marks_a_device_not_connected_only_once_it_is_disconnected() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (server, endpoint) = start_tcp_server();
    let (view, window, _server) = connected_condr_with(&mut cx, server, endpoint);
    window.update(|window, cx| {
        view.update(cx, |this, cx| this.open_ports(PortsScope::All, window, cx))
    });
    assert!(!device_menu_marks_not_connected(
        window,
        &view,
        "ports-scope",
        ConnectionStatus::Connecting
    ));
    assert!(device_menu_marks_not_connected(
        window,
        &view,
        "ports-scope",
        ConnectionStatus::Disconnected
    ));
}

/// While the Forward Ports page shows, the sidebar lights no Device or Workspace: a click on the
/// Device shown goes back to its Workspace rather than folding the Device.
#[test]
fn beside_the_ports_page_the_shown_device_leads_back_rather_than_folding() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let root = TestDirectory::new("ports-device-heading");
    let (workspace_id, _, _) = super::dock::create_workspace(window, &view, &root);
    window.update(|window, cx| {
        view.update(cx, |this, cx| this.open_ports(PortsScope::All, window, cx))
    });
    window.update(|window, cx| _ = window.draw(cx));
    let heading = window.debug_bounds("server-heading-1-row").unwrap();
    window.simulate_click(heading.center(), Modifiers::default());
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    assert_eq!(
        window.read(|app| view.read(app).main_view().page),
        ContentPage::Workspace
    );
    assert!(
        window
            .debug_bounds(sidebar_workspace_selector(workspace_id))
            .is_some(),
        "the Device stays unfolded"
    );
}

/// A forward outlives the terminal connection's reconnect and carries connections again
/// once it is back; Disconnect ends it and frees the port (ADR 0061).
#[test]
fn a_forward_survives_a_reconnect_and_disconnect_ends_it() {
    let _serial_guard = acquire_visual_test_lock();
    let remote = echo_service();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (server, endpoint) = start_tcp_server();
    let (view, window, _server) = connected_condr_with(&mut cx, server, endpoint);
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.open_ports(PortsScope::Device(1), window, cx);
            this.open_forward_dialog(PortsScope::Device(1), window, cx);
            this.fill_ports_form(&remote.to_string(), "", window, cx);
        })
    });
    window.update(|window, cx| view.update(cx, |this, cx| this.submit_forward(window, cx)));
    assert!(wait_until(window, |window| {
        window.read(|app| !view.read(app).forward_local_ports(1).is_empty())
    }));
    let local = window.read(|app| view.read(app).forward_local_ports(1))[0];
    assert!(echoes(local));

    // The network drops and the GUI reconnects by itself.
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            let _ = this.mark_disconnected(1, 0, "the network dropped".into());
            this.start_connect(1);
        })
    });
    assert!(wait_until(window, |window| {
        window.read(|app| {
            view.read(app)
                .connection(1)
                .is_some_and(ServerConnection::is_synchronized)
        })
    }));
    assert_eq!(
        window.read(|app| view.read(app).forward_local_ports(1)),
        vec![local]
    );
    assert!(
        wait_until(window, |_| echoes(local)),
        "the forward carries connections again after the reconnect"
    );

    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.disconnect_server(1);
        })
    });
    assert!(window.read(|app| view.read(app).forward_local_ports(1).is_empty()));
    assert!(std::net::TcpStream::connect(("127.0.0.1", local)).is_err());
}
