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
            this.server_admin(1, condr_core::protocol::AdminRequest::GetServerStatus(()));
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
                    .files
                    .listings_pending()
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

/// A repository save in flight when the connection drops is never answered: leaving
/// Settings waits on it no more, as after a refused save, and the GUI reconnects.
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
                .repositories
                .saving(43, WorkspaceId::from_u64(1));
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

/// OK's save in Run Configurations is lost with the connection that sent it: OK takes a
/// click again as soon as the connection drops, as after a refused save, rather than
/// spinning until the GUI reconnects.
#[test]
fn a_dropped_connection_stops_run_configurations_waiting_on_its_save() {
    let _serial_guard = acquire_visual_test_lock();
    let temp = TestDirectory::new("run-save-dropped");
    let repository = temp.0.join("repository");
    std::fs::create_dir_all(&repository).unwrap();
    run_git(&repository, ["init", "--initial-branch", "main"]);
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::CreateWorkspace {
                name: None,
                root_directory: repository.clone(),
            });
        });
    });
    let mut workspace = None;
    assert!(wait_until(window, |window| {
        window.read(|app| {
            workspace = view
                .read(app)
                .presented()
                .map(|(_, _, workspace_id, _)| workspace_id);
            workspace.is_some()
        })
    }));
    let workspace = workspace.unwrap();
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.open_run_configurations(1, workspace, window, cx)
        })
    });
    let shown = |window: &mut VisualTestContext, selector: &'static str| {
        window.update(|window, cx| _ = window.draw(cx));
        window.debug_bounds(selector)
    };
    assert!(wait_until(window, |window| {
        shown(window, "run-configurations-add").is_some()
    }));
    let add = shown(window, "run-configurations-add").unwrap();
    window.simulate_click(add.center(), Modifiers::default());
    window.simulate_input("dev");
    let command = shown(window, "run-configuration-command").unwrap();
    window.simulate_click(command.center(), Modifiers::default());
    window.simulate_input("echo dev");

    // The Server never sees the save, so only the dropped connection can end the wait.
    let outgoing = capture_outgoing(window, &view);
    window.update(|window, cx| window.dispatch_action(Box::new(Confirm { secondary: false }), cx));
    let request_id = outgoing
        .try_iter()
        .find_map(|message| match message {
            ClientMessage::Call(condr_core::protocol::Call {
                id,
                request:
                    condr_core::protocol::Request::Repository(
                        condr_core::protocol::RepositoryRequest::SaveRunConfigurations(_),
                    ),
                ..
            }) => Some(id),
            _ => None,
        })
        .expect("OK sent the save");
    let waiting = |window: &mut VisualTestContext| {
        window.read(|app| {
            view.read(app)
                .run
                .configurations
                .as_ref()
                .is_some_and(|dialog| dialog.waits_for(1, request_id))
        })
    };
    assert!(waiting(window), "OK waits on its save");
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            _ = this.mark_disconnected(1, 0, "the network dropped".into());
        });
    });
    assert!(!waiting(window), "the save went with the connection");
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
