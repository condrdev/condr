//! An Agent row's menu (ADR 0118): Rename names its Pane, Mark as Unread holds while its
//! Pane stays in front, and Close closes the Pane once confirmed.

use super::*;
use crate::app::outbox::Outbox;
use crate::app::server_connection::BootstrapApplication;
use condr_core::protocol::{AgentRequest, AgentUnread, Request};

fn agent(state: AgentState) -> AgentSnapshot {
    AgentSnapshot {
        session_id: None,
        kind: AgentKind::Codex,
        state,
        detail: None,
    }
}

/// Draws the Agents section with its rows where they slide to.
fn settle(window: &mut VisualTestContext) {
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    window.executor().advance_clock(Duration::from_millis(500));
    window.update(|window, cx| {
        window.simulate_next_frame(cx);
        _ = window.draw(cx);
    });
}

fn row(pane_id: PaneId) -> &'static str {
    leaked_selector(format!("agents-row-1-{}", pane_id.as_u64()))
}

/// Opens the Agent's menu and picks from it with `keys`.
fn choose(window: &mut VisualTestContext, pane_id: PaneId, keys: &str) {
    settle(window);
    let at = window
        .debug_bounds(row(pane_id))
        .expect("the Agent has a row")
        .center();
    window.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
    window.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
    settle(window);
    window.simulate_keystrokes(keys);
    settle(window);
}

/// A Client on a Server with two Workspaces of one Pane each.
fn two_panes<'a>(
    cx: &'a mut TestAppContext,
    directory: &TestDirectory,
) -> (
    Entity<Condr>,
    &'a mut VisualTestContext,
    TestServer,
    [PaneId; 2],
) {
    let mut session = Session::new();
    let panes = [(); 2].map(|_| {
        let workspace = session.create_workspace(directory.0.clone()).unwrap();
        session.workspace(workspace).unwrap().tabs()[0].panes()[0].id()
    });
    let snapshot_path = directory.0.join("session.snapshot");
    std::fs::write(&snapshot_path, session.snapshot().to_bytes().unwrap()).unwrap();
    let endpoint = Endpoint::local(directory.0.join("server.sock"));
    let server = start_server_with_config(
        ServerConfig::ephemeral(endpoint.as_local_path().unwrap())
            .with_snapshot_path(snapshot_path),
    );
    cx.update(gpui_kit::init);
    let (view, window, server) = connected_condr_with(cx, server, endpoint);
    assert!(wait_until(window, |window| window.read(|app| {
        view.read(app)
            .active_session()
            .is_some_and(|session| session.workspaces().len() == 2)
    })));
    window.update(|window, _| window.activate_window());
    (view, window, server, panes)
}

#[test]
fn an_agent_is_renamed_and_closed_from_its_menu() {
    let _serial_guard = acquire_visual_test_lock();
    let directory = TestDirectory::new("agent-menu");
    let mut cx = TestAppContext::single();
    let (view, window, _server, [pane_id, other]) = two_panes(&mut cx, &directory);
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            let connection = this.connection_mut(1).unwrap();
            for event in [
                SessionEvent::AgentChanged {
                    pane_id,
                    agent: Some(agent(AgentState::Idle)),
                },
                SessionEvent::TerminalTitleChanged {
                    pane_id,
                    title: Some("Fix login".into()),
                },
            ] {
                connection.put_event(event).unwrap();
            }
            cx.notify();
        });
    });
    let name = |window: &mut VisualTestContext| {
        window.read(|app| {
            let session = view.read(app).active_session().unwrap();
            session.pane(pane_id).unwrap().name().map(str::to_owned)
        })
    };

    choose(window, pane_id, "down enter");
    submit_text_dialog(window, "review");
    assert!(wait_until(window, |window| name(window).as_deref() == Some("review")));

    // Saved as it is, the name stays; cleared, the Agent's own title is back.
    choose(window, pane_id, "down enter");
    window.simulate_keystrokes("enter");
    window.run_until_parked();
    assert_eq!(name(window).as_deref(), Some("review"));
    choose(window, pane_id, "down enter");
    window.simulate_keystrokes("backspace enter");
    assert!(wait_until(window, |window| name(window).is_none()));
    assert!(!window.update(|window, cx| window.has_active_dialog(cx)));

    // A title saved unchanged is no name, so the row goes on following the Agent.
    let sent = |window: &mut VisualTestContext| {
        window.read(|app| view.read(app).connection(1).unwrap().layout_commands_sent)
    };
    let before = sent(window);
    choose(window, pane_id, "down enter");
    assert!(window.update(|window, cx| window.has_active_dialog(cx)));
    window.simulate_keystrokes("enter");
    window.run_until_parked();
    assert_eq!(sent(window), before);

    choose(window, pane_id, "up enter");
    assert!(
        window.update(|window, cx| window.has_active_dialog(cx)),
        "closing an Agent asks first"
    );
    // Cancel has the focus.
    press_key(window, "tab");
    press_key(window, "enter");
    assert!(wait_until(window, |window| window.read(|app| {
        let session = view.read(app).active_session().unwrap();
        session.pane(pane_id).is_none() && session.pane(other).is_some()
    })));
}

#[test]
fn a_done_marked_unread_in_front_stays_so_until_the_person_comes_back_to_it() {
    let _serial_guard = acquire_visual_test_lock();
    let directory = TestDirectory::new("agent-unread");
    let mut cx = TestAppContext::single();
    let (view, window, _server, [pane_id, other]) = two_panes(&mut cx, &directory);
    let event = |window: &mut VisualTestContext, event: SessionEvent| {
        window.update(|_, cx| {
            view.update(cx, |this, cx| {
                let connection = this.connection(1).unwrap();
                let generation = connection.connect_generation;
                let message = ServerMessage::Event {
                    server_id: connection.model.server_id().unwrap(),
                    session_id: connection.model.session_id().unwrap(),
                    sequence: connection.model.sequence() + 1,
                    event,
                };
                this.handle_incoming(1, generation, Incoming::Message(message), cx);
                cx.notify();
            });
        });
        settle(window);
    };
    let select = |window: &mut VisualTestContext, pane_id| {
        window.update(|window, cx| {
            view.update(cx, |this, cx| this.select_pane(1, pane_id, window, cx))
        });
        settle(window);
    };
    select(window, pane_id);
    // The Server has no Agent here, so this test answers in its place.
    let (outbox, sent) = Outbox::connected();
    let _server_outbox = window.update(|_, cx| {
        view.update(cx, |this, _| {
            std::mem::replace(&mut this.connection_mut(1).unwrap().outbox, outbox)
        })
    });
    event(
        window,
        SessionEvent::AgentChanged {
            pane_id,
            agent: Some(agent(AgentState::Done)),
        },
    );
    let marks = || {
        sent.try_iter()
            .filter_map(|message| match message {
                ClientMessage::Call(call) => match call.request {
                    Request::Agent(AgentRequest::SetAgentUnread(AgentUnread {
                        pane_id: marked,
                        unread,
                    })) if marked == pane_id => Some(unread),
                    _ => None,
                },
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let shows = |window: &mut VisualTestContext| {
        window.read(|app| {
            let model = &view.read(app).connection(1).unwrap().model;
            model.agent_display_state(pane_id).unwrap().label()
        })
    };
    let mark = |window: &mut VisualTestContext| {
        choose(window, pane_id, "down down down enter");
        event(
            window,
            SessionEvent::AgentUnseenChanged {
                pane_id,
                unseen: true,
            },
        );
    };
    assert_eq!(shows(window), "idle");

    mark(window);
    assert_eq!(marks(), [true]);
    assert_eq!(shows(window), "done", "its Pane is in front, and it shows");
    window.deactivate_window();
    settle(window);
    window.update(|window, _| window.activate_window());
    settle(window);
    assert_eq!(shows(window), "done", "back from another app");

    // The connection is new, and the Server keeps no mark for it yet.
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            let application = BootstrapApplication {
                rebuild: false,
                recovery: false,
                authority_changed: false,
                other_server: false,
            };
            this.device_bootstrapped(1, application, false, true, cx)
        })
    });
    assert_eq!(marks(), [true]);

    // Its row, clicked, reads it.
    let at = window.debug_bounds(row(pane_id)).unwrap().center();
    window.simulate_click(at, Modifiers::default());
    settle(window);
    assert_eq!((shows(window), marks()), ("idle", vec![false]));

    // So does coming back from another Pane.
    mark(window);
    select(window, other);
    assert_eq!((shows(window), marks()), ("done", vec![true]));
    let tab = window.read(|app| {
        let session = view.read(app).active_session().unwrap();
        session.workspace_for_pane(pane_id).unwrap().tabs()[0].id()
    });
    window
        .update(|window, cx| view.update(cx, |this, cx| this.activate_tab_on(1, tab, window, cx)));
    settle(window);
    assert_eq!((shows(window), marks()), ("idle", vec![false]));
}
