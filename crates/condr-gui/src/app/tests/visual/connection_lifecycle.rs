use super::*;

#[test]
fn status_refresh_during_reconnect_does_not_discard_the_new_connection() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.start_connect(1);
            // Settings performs this poll while its selected Device is reconnecting.
            this.server_admin(1, condr_core::protocol::ServerAdminCommand::Status);
            let connection = this.connection(1).unwrap();
            assert!(connection.status == ConnectionStatus::Connecting);
            assert!(connection.outbox.queue.is_none());
        });
    });
    assert!(
        wait_until(window, |window| {
            window.read(|app| {
                view.read(app)
                    .connection(1)
                    .is_some_and(ServerConnection::can_mutate)
            })
        }),
        "the replacement connection must be installed and acquire control"
    );
}

#[test]
fn failed_enqueue_does_not_register_layout_or_resource_work() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            let connection = this.connection_mut(1).unwrap();
            let (outgoing, receiver) = std::sync::mpsc::channel();
            drop(receiver);
            connection.outbox.queue = Some(outgoing);
            this.request_directory(1, WorkspaceId::from_u64(1), "src".into());
            assert!(
                this.connection(1)
                    .unwrap()
                    .resources
                    .directories
                    .pending_keys()
                    .next()
                    .is_none()
            );
            assert!(
                this.send_layout_to(
                    1,
                    LayoutCommand::CreateWorkspace {
                        root_directory: empty_root(),
                        name: None
                    }
                )
                .is_none()
            );
            let connection = this.connection_mut(1).unwrap();
            connection.model.force_stream(false, false);
            connection.subscribe();
            assert!(!connection.request_snapshot());
            assert!(!connection.model.resynchronizing());
            assert!(connection.status == ConnectionStatus::Connected);
            assert!(connection.outbox.queue.is_some());
        })
    });
}

#[test]
fn disconnect_retires_a_bootstrap_already_in_the_batch() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            let connection = this.connection(1).unwrap();
            let generation = connection.connect_generation;
            let server_id = connection.model.server_id().unwrap();
            let session_id = connection.model.session_id().unwrap();
            let bootstrap = SessionBootstrap {
                settings: connection.model.settings().clone(),
                server_id,
                runtime_epoch: connection.model.runtime_epoch().unwrap(),
                session_id,
                sequence: connection.model.sequence(),
                snapshot: connection.session().unwrap().snapshot(),
                terminals: Vec::new(),
                agents: Vec::new(),
                workspace_git: Vec::new(),
                zoomed_panes: Vec::new(),
                tasks: None,
            };
            this.mark_disconnected(1, 0, "writer closed".into());
            this.handle_incoming(1, generation, Incoming::Bootstrap(bootstrap), cx);
            let connection = this.connection(1).unwrap();
            assert!(connection.status == ConnectionStatus::Disconnected);
            assert!(!connection.can_mutate());
            assert!(connection.outbox.queue.is_none());
            assert_eq!(connection.error.as_deref(), Some("writer closed"));
        })
    });
}

/// A ■ sent before the connection dropped is not known to have landed: after the GUI
/// reconnects, the next ■ sends Ctrl+C again rather than closing the Tab.
#[test]
fn a_reconnect_forgets_the_stops_sent_before_it() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane_id = PaneId::from_u64(7);
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.connection_mut(1).unwrap().runs.stop(pane_id);
            _ = this.mark_disconnected(1, 0, "the network dropped".into());
            this.start_connect(1);
        });
    });
    assert!(
        wait_until(window, |window| {
            window.read(|app| {
                view.read(app)
                    .connection(1)
                    .is_some_and(ServerConnection::can_mutate)
            })
        }),
        "the GUI did not reconnect"
    );
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            assert!(
                this.connection_mut(1).unwrap().runs.stop(pane_id),
                "the next ■ sends Ctrl+C again"
            );
        })
    });
}

/// A bell nobody has looked at is the Server's: the Bootstrap a reconnect brings carries it
/// back, and the new connection keeps it.
#[test]
fn a_reconnect_keeps_the_bells_its_bootstrap_carries() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::CreateWorkspace {
                name: None,
                root_directory: empty_root(),
            });
        });
    });
    let mut pane_id = None;
    assert!(wait_until(window, |window| {
        pane_id = window.read(|app| {
            let workspace = view.read(app).active_session()?.workspaces().first()?;
            Some(workspace.tabs().first()?.focused_pane()?.id())
        });
        pane_id.is_some()
    }));
    let pane_id = pane_id.unwrap();
    let has_bell = |window: &mut VisualTestContext| {
        window.read(|app| {
            view.read(app)
                .connection(1)
                .is_some_and(|connection| connection.model.attention().contains(&pane_id))
        })
    };
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            let connection = this.connection_mut(1).unwrap();
            connection.outbox.send(ClientMessage::Terminal {
                server_id: connection.model.server_id().unwrap(),
                session_id: connection.model.session_id().unwrap(),
                pane_id,
                #[cfg(windows)]
                command: TerminalCommand::Text("[Console]::Write([char]7)\r".into()),
                #[cfg(not(windows))]
                command: TerminalCommand::Text("printf '\\a'\r".into()),
            });
        });
    });
    assert!(wait_until(window, has_bell), "the bell never rang");

    window.update(|_, cx| {
        view.update(cx, |this, _| {
            _ = this.mark_disconnected(1, 0, "the network dropped".into());
            this.start_connect(1);
        });
    });
    assert!(
        wait_until(window, |window| {
            window.read(|app| {
                view.read(app)
                    .connection(1)
                    .is_some_and(ServerConnection::can_mutate)
            })
        }),
        "the GUI did not reconnect"
    );
    assert!(has_bell(window), "the Bootstrap's bell was dropped");
}

/// A reconnect brings the terminals anew, so a link hovered or pressed before it no longer
/// names what the terminal shows.
#[test]
fn a_reconnect_forgets_the_link_under_the_mouse() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::CreateWorkspace {
                name: None,
                root_directory: empty_root(),
            });
        });
    });
    let mut pane_id = None;
    assert!(wait_until_event_driven(window, |window| {
        pane_id = window.read(|app| {
            let session = view.read(app).active_session()?;
            let tab = session.workspaces().first()?.tabs().first()?;
            Some(tab.panes().first()?.id())
        });
        pane_id.is_some()
    }));
    let pane_id = pane_id.unwrap();
    let link = crate::terminal_element::HoveredTerminalLink {
        range: 0..5,
        uri: "https://example.com".into(),
        position: TerminalMousePosition { row: 0, column: 0 },
    };
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.terminal_input.hovered_link = Some((1, pane_id, link.clone()));
            this.terminal_input.pressed_link = Some((1, pane_id, link));
            _ = this.mark_disconnected(1, 0, "the network dropped".into());
            this.start_connect(1);
        });
    });
    assert!(
        wait_until(window, |window| {
            window.read(|app| {
                view.read(app)
                    .connection(1)
                    .is_some_and(ServerConnection::can_mutate)
            })
        }),
        "the GUI did not reconnect"
    );
    window.read(|app| {
        let input = &view.read(app).terminal_input;
        assert!(input.hovered_link.is_none());
        assert!(input.pressed_link.is_none());
    });
}

/// A repository save in flight when the connection drops is never answered: once the GUI
/// reconnects, leaving Settings waits on it no more, as after a refused save.
#[test]
fn a_reconnect_forgets_the_saves_it_was_waiting_on() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.connection_mut(1)
                .unwrap()
                .resources
                .repository_saves
                .insert(43, WorkspaceId::from_u64(1));
            this.settings_leave = Some(crate::app::settings::SettingsLeave::Page(
                crate::app::window_view::ContentPage::Tasks,
            ));
            _ = this.mark_disconnected(1, 0, "the network dropped".into());
            this.start_connect(1);
        });
    });
    assert!(
        wait_until(window, |window| {
            window.read(|app| {
                view.read(app)
                    .connection(1)
                    .is_some_and(ServerConnection::can_mutate)
            })
        }),
        "the GUI did not reconnect"
    );
    window.read(|app| assert!(view.read(app).settings_leave.is_none()));
}

/// Disconnecting by hand loses the answers to the saves in flight as a dropped connection
/// does: once connected again, the Preview Pane no longer waits on them.
#[test]
fn disconnecting_by_hand_forgets_the_saves_in_flight() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.preview_pane.saves.insert(
                (1, 42),
                crate::app::preview_pane::PendingSave {
                    workspace_id: WorkspaceId::from_u64(1),
                    path: "notes.md".into(),
                    text: "notes\n".into(),
                    owner: crate::app::preview_pane::SaveOwner::Pane(PaneId::from_u64(7)),
                },
            );
            this.disconnect_server(1);
            this.start_connect(1);
        });
    });
    assert!(
        wait_until(window, |window| {
            window.read(|app| {
                view.read(app)
                    .connection(1)
                    .is_some_and(ServerConnection::can_mutate)
            })
        }),
        "the GUI did not reconnect"
    );
    window.read(|app| assert!(view.read(app).preview_pane.saves.is_empty()));
}
