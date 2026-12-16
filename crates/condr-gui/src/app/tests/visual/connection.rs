use super::*;
use crate::app::server_management::AddDeviceWay;
use crate::app::tests::tcp;
use crate::app::{RECONNECT_GRACE, RESTART_RECONNECT_TIMEOUT, WAKE_PROBE_TIMEOUT};
use condr_client::DeviceKey;
use rust_i18n::t;
use std::sync::mpsc;

#[test]
fn a_new_panes_title_survives_its_first_visual_frame_and_is_pruned_on_close() {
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
            let sequence = connection.model.sequence();
            let original = connection.session().unwrap().snapshot();
            let mut session = connection.session().unwrap().clone();
            session.create_workspace(empty_root()).unwrap();
            let pane_id = session.workspaces()[0].tabs()[0]
                .focused_pane()
                .unwrap()
                .id();
            for (offset, event) in [
                SessionEvent::LayoutChanged {
                    snapshot: session.snapshot(),
                    zoomed_panes: Vec::new(),
                },
                SessionEvent::TerminalTitleChanged {
                    pane_id,
                    title: Some("agent title".into()),
                },
            ]
            .into_iter()
            .enumerate()
            {
                this.handle_incoming(
                    1,
                    generation,
                    Incoming::Message(ServerMessage::Event {
                        server_id,
                        session_id,
                        sequence: sequence + offset as u64 + 1,
                        event,
                    }),
                    cx,
                );
            }
            assert!(
                !this
                    .connection(1)
                    .unwrap()
                    .model
                    .terminals()
                    .contains_key(&pane_id)
            );
            this.handle_incoming(
                1,
                generation,
                Incoming::Message(ServerMessage::TerminalFrame(TerminalFrameBatch {
                    server_id,
                    session_id,
                    panes: vec![PaneTerminalFrame {
                        pane_id,
                        frame: TerminalViewFrame::Full(crate::app::tests::terminal_view(
                            1, "first",
                        )),
                    }],
                })),
                cx,
            );
            let connection = this.connection(1).unwrap();
            assert_eq!(
                connection
                    .model
                    .terminal_titles()
                    .get(&pane_id)
                    .map(String::as_str),
                Some("agent title")
            );
            assert!(connection.model.terminals().contains_key(&pane_id));
            assert!(!connection.model.resynchronizing());
            this.handle_incoming(
                1,
                generation,
                Incoming::Message(ServerMessage::Event {
                    server_id,
                    session_id,
                    sequence: sequence + 3,
                    event: SessionEvent::LayoutChanged {
                        snapshot: original,
                        zoomed_panes: Vec::new(),
                    },
                }),
                cx,
            );
            assert!(
                !this
                    .connection(1)
                    .unwrap()
                    .model
                    .terminal_titles()
                    .contains_key(&pane_id)
            );
        });
    });
}

#[test]
fn stale_connection_result_cannot_replace_the_current_attempt() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);

    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            let connection = this.connection_mut(1).unwrap();
            let original_endpoint = connection.endpoint.clone();
            let original_generation = connection.connect_generation;
            connection.connect_generation = original_generation.wrapping_add(1);
            connection.status = ConnectionStatus::Connecting;

            this.handle_connection_result(
                ConnectionResult {
                    key: 1,
                    generation: original_generation,
                    endpoint: tcp("127.0.0.1:9"),
                    result: Err("stale failure".into()),
                    refusal: None,
                },
                window,
                cx,
            );

            let connection = this.connection_mut(1).unwrap();
            assert_eq!(connection.endpoint, original_endpoint);
            assert!(connection.status == ConnectionStatus::Connecting);
            assert!(connection.error.is_none());
            connection.connect_generation = original_generation;
            connection.status = ConnectionStatus::Connected;
        });
    });
}

#[test]
fn reliable_sequence_gap_bootstraps_and_restores_subscription() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);

    let original_sequence =
        window.read(|app| view.read(app).connection(1).unwrap().model.sequence());
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            let connection = this.connection(1).unwrap();
            let generation = connection.connect_generation;
            let server_id = connection.model.server_id().unwrap();
            let session_id = connection.model.session_id().unwrap();
            let snapshot = connection.session().unwrap().snapshot();
            assert!(connection.model.synchronized());

            for sequence in [
                original_sequence.saturating_add(2),
                original_sequence.saturating_add(3),
            ] {
                this.handle_incoming(
                    1,
                    generation,
                    Incoming::Message(ServerMessage::Event {
                        server_id,
                        session_id,
                        sequence,
                        event: SessionEvent::LayoutChanged {
                            snapshot: snapshot.clone(),
                            zoomed_panes: Vec::new(),
                        },
                    }),
                    cx,
                );
            }

            let connection = this.connection(1).unwrap();
            assert!(connection.model.resynchronizing());
            assert!(!connection.model.synchronized());
            assert!(!connection.can_mutate());
        });
    });

    assert!(
        wait_until_event_driven(window, |window| {
            window.read(|app| {
                view.read(app).connection(1).is_some_and(|connection| {
                    connection.model.synchronized() && connection.can_mutate()
                })
            })
        }),
        "GUI did not restore its reliable subscription after a sequence gap"
    );
}

/// A layout change is applied from the event itself: no Bootstrap round trip, so the
/// GUI never drops into the "not synchronized" state that dims every control.
#[test]
fn in_sequence_layout_change_applies_without_a_bootstrap_resync() {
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
            let sequence = connection.model.sequence() + 1;
            // The test Server starts empty; the event may announce a Workspace the GUI
            // has never seen, exactly like a `condr workspace create` from a Pane.
            let mut session = connection.session().unwrap().clone();
            if session.workspaces().is_empty() {
                session.create_workspace(empty_root()).unwrap();
            }
            let tab_id = session.workspaces()[0].tabs()[0].id();
            assert!(session.rename_tab(tab_id, "renamed by event"));
            let snapshot = session.snapshot();
            assert!(connection.can_mutate());

            this.handle_incoming(
                1,
                generation,
                Incoming::Message(ServerMessage::Event {
                    server_id,
                    session_id,
                    sequence,
                    event: SessionEvent::LayoutChanged {
                        snapshot: snapshot.clone(),
                        zoomed_panes: Vec::new(),
                    },
                }),
                cx,
            );

            let connection = this.connection(1).unwrap();
            assert_eq!(
                connection.session().unwrap().snapshot(),
                snapshot,
                "the event's structure is applied"
            );
            assert_eq!(connection.model.sequence(), sequence);
            assert!(
                !connection.model.resynchronizing(),
                "an in-sequence layout change must not request a Bootstrap"
            );
            assert!(connection.can_mutate(), "the UI stays enabled throughout");
        });
    });
}

/// Another Client on the Session, a second window or a connection whose device went away
/// unnoticed, never holds this one back: there is no Session control to wait for
/// (ADR 0036).
#[test]
fn another_client_on_the_session_never_blocks_the_gui() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let endpoint = window.read(|app| {
        view.read(app)
            .connection(1)
            .expect("local connection exists")
            .endpoint
            .clone()
    });
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.disconnect_server(1);
            cx.notify();
        });
    });

    let other = ClientConnection::connect(&endpoint, "other-window").unwrap();
    let bootstrap = other.bootstrap().unwrap();
    let (session_id, sequence) = (bootstrap.session_id, bootstrap.sequence);
    let mut other_stream = other.into_stream();
    condr_core::protocol::write_message(
        &mut other_stream,
        &ClientMessage::Subscribe {
            session_id,
            after_sequence: sequence,
        },
    )
    .unwrap();

    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.start_connect(1);
            cx.notify();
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
        "the GUI must be usable while another Client stays subscribed"
    );
    drop(other_stream);
}

#[test]
fn server_disconnect_reconnect_and_remove_preserve_runtime() {
    let _serial_guard = acquire_visual_test_lock();
    let workspace_root = TestDirectory::new("reconnect-cached-dock");
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::CreateWorkspace {
                name: None,
                root_directory: workspace_root.0.clone(),
            });
        });
    });
    let mut active_surface = None;
    assert!(wait_until_event_driven(window, |window| {
        active_surface = window.read(|app| {
            let condr = view.read(app);
            let session = condr.active_session()?;
            let tab = session.workspaces().first()?.tabs().first().unwrap();
            let surface_key = DockSurfaceKey {
                connection_key: 1,
                tab_id: tab.id(),
            };
            condr
                .dock_surfaces
                .contains_key(&surface_key)
                .then_some((surface_key, tab.focused_pane().unwrap().id()))
        });
        active_surface.is_some()
    }));
    let (surface_key, pane_id) = active_surface.unwrap();
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::SplitPane {
                focus: true,
                pane_id,
                direction: SplitDirection::Horizontal,
            });
        });
    });
    let mut pane_ids = Vec::new();
    assert!(wait_until(window, |window| {
        pane_ids = window.read(|app| {
            let condr = view.read(app);
            condr
                .active_session()
                .and_then(|session| session.tab(surface_key.tab_id).cloned())
                .map(|tab| tab.panes().iter().map(|pane| pane.id()).collect())
                .unwrap_or_default()
        });
        pane_ids.len() == 2
    }));
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            let mut local = this.connection(1).unwrap().session().unwrap().clone();
            assert!(local.set_tab_split_ratios(surface_key.tab_id, &[0.72]));
            let local_layout = local
                .tab(surface_key.tab_id)
                .unwrap()
                .layout()
                .unwrap()
                .clone();
            let surface = this.dock_surfaces.get(&surface_key).unwrap();
            let available_size = surface.area.read(cx).bounds().size;
            let area = surface.area.clone();
            let dock_layout = this.build_dock_layout(1, &local_layout, available_size, cx);
            let surface = this.dock_surfaces.get_mut(&surface_key).unwrap();
            surface.programmatic_layout_events =
                surface.programmatic_layout_events.saturating_add(1);
            surface.installed = Some(local_layout.clone());
            this.connection_mut(1).unwrap().pending_layouts.sent(
                surface_key.tab_id,
                u64::MAX,
                local_layout,
            );
            area.update(cx, |dock, cx| {
                dock.set_center(dock_layout, window, cx);
            });
        });
    });
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    let optimistic_first = window.debug_bounds(terminal_selector(pane_ids[0])).unwrap();
    let optimistic_second = window.debug_bounds(terminal_selector(pane_ids[1])).unwrap();
    let optimistic_width = optimistic_first.size.width + optimistic_second.size.width;
    assert!((optimistic_first.size.width / optimistic_width - 0.72).abs() < 0.03);

    let identity = window.read(|app| {
        let connection = view.read(app).connection(1).unwrap();
        (
            connection.model.server_id(),
            connection.model.runtime_epoch(),
            connection.model.session_id(),
        )
    });

    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            let authoritative = this
                .connection(1)
                .unwrap()
                .session()
                .unwrap()
                .tab(surface_key.tab_id)
                .unwrap()
                .layout()
                .unwrap()
                .clone();
            let rebuilds = this.dock_rebuild_count;
            this.pending_sizes.insert(
                (1, pane_id),
                PendingSize::new(condr_core::TerminalSize::new(99, 199)),
            );
            assert!(this.disconnect_server(1));
            this.refresh_target_pane(1);
            this.rebuild_dock(window, cx);
            assert!(!this.pending_sizes.contains_key(&(1, pane_id)));
            assert!(!this.connection(1).unwrap().pending_layouts.any());
            let surface = this.dock_surfaces.get(&surface_key).unwrap();
            assert_eq!(surface.installed.as_ref(), Some(&authoritative));
            assert_eq!(this.dock_rebuild_count, rebuilds + 1);
            cx.notify();
        });
    });
    // Disconnecting on purpose shows the device's page instead of its Panes (ADR 0020);
    // the projection above is what they come back with.
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.debug_bounds("disconnected-page-1").is_some());
    assert!(
        window
            .debug_bounds(terminal_selector(pane_ids[0]))
            .is_none()
    );
    assert!(window.read(|app| {
        view.read(app).connection(1).is_some_and(|connection| {
            connection.status == ConnectionStatus::Disconnected && !connection.can_mutate()
        })
    }));

    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.start_connect(1);
            let generation = this.connection(1).unwrap().connect_generation;
            this.start_connect(1);
            assert_eq!(
                this.connection(1).unwrap().connect_generation,
                generation,
                "a duplicate reconnect must share the in-flight attempt"
            );
            cx.notify();
        });
    });
    let reconnected = wait_until_event_driven(window, |window| {
        window.read(|app| {
            view.read(app)
                .connection(1)
                .is_some_and(ServerConnection::can_mutate)
        })
    });
    assert!(reconnected, "Server did not reconnect");
    assert_eq!(
        window.read(|app| {
            let connection = view.read(app).connection(1).unwrap();
            (
                connection.model.server_id(),
                connection.model.runtime_epoch(),
                connection.model.session_id(),
            )
        }),
        identity,
        "reconnect should retain the Server runtime"
    );
    assert!(window.read(|app| {
        let condr = view.read(app);
        let session = condr.active_session().unwrap();
        let surface = condr.dock_surfaces.get(&surface_key).unwrap();
        !condr.connection(1).unwrap().pending_layouts.any()
            && surface.installed.as_ref()
                == Some(session.tab(surface_key.tab_id).unwrap().layout().unwrap())
    }));
    window.update(|window, cx| _ = window.draw(cx));
    let restored_first = window.debug_bounds(terminal_selector(pane_ids[0])).unwrap();
    let restored_second = window.debug_bounds(terminal_selector(pane_ids[1])).unwrap();
    let restored_width = restored_first.size.width + restored_second.size.width;
    assert!(
        (restored_first.size.width / restored_width - 0.5).abs() < 0.03,
        "the Panes come back in the authoritative split, not the unsent drag"
    );

    window.update(|window, cx| {
        view.update(cx, |this, cx| this.remove_server(1, window, cx));
    });
    assert!(window.read(|app| view.read(app).connections.is_empty()));
}

#[test]
fn replacement_server_restores_structure_with_fresh_terminal_state() {
    let _serial_guard = acquire_visual_test_lock();
    let directory = TestDirectory::new("persistent-restart");
    let workspace_root = directory.0.join("workspace");
    std::fs::create_dir_all(&workspace_root).unwrap();
    let endpoint = Endpoint::local(directory.0.join("server.sock"));
    let snapshot_path = directory.0.join("session.snapshot");
    let server = start_server_with_config(
        ServerConfig::at_socket(endpoint.as_local_path().unwrap())
            .with_snapshot_path(snapshot_path.clone())
            .with_data_directory(directory.0.join("data")),
    );

    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, mut server) = connected_condr_with(&mut cx, server, endpoint.clone());
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::CreateWorkspace {
                name: None,
                root_directory: workspace_root.clone(),
            });
        });
    });
    assert!(wait_until_event_driven(window, |window| {
        window.read(|app| {
            view.read(app).active_session().is_some_and(|session| {
                session
                    .workspaces()
                    .first()
                    .is_some_and(|workspace| workspace.root_directory() == workspace_root.as_path())
            })
        })
    }));

    let (server_id, runtime_epoch, expected_snapshot, pane_id) = window.read(|app| {
        let condr = view.read(app);
        let connection = condr.connection(1).unwrap();
        let pane_id = condr.active_session().unwrap().workspaces()[0].tabs()[0]
            .focused_pane()
            .unwrap()
            .id();
        (
            connection.model.server_id(),
            connection.model.runtime_epoch(),
            connection.session().unwrap().snapshot(),
            pane_id,
        )
    });
    let old_terminal_marker = "CONDR_PH6_OLD_TERMINAL_STATE";
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.terminal_command(
                1,
                pane_id,
                TerminalCommand::Text(old_terminal_marker.into()),
            );
        });
    });
    assert!(wait_until_event_driven(window, |window| {
        window.read(|app| {
            view.read(app)
                .connection(1)
                .and_then(|connection| connection.model.terminals().get(&pane_id))
                .is_some_and(|terminal| {
                    terminal
                        .view
                        .cells
                        .iter()
                        .map(|cell| cell.text.as_str())
                        .collect::<String>()
                        .contains(old_terminal_marker)
                })
        })
    }));

    // How this Client shows the Device is its own, and outlives the Server's restart
    // (ADR 0023).
    let workspace_id =
        window.read(|app| view.read(app).active_session().unwrap().workspaces()[0].id());
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            let shown = this.workspace_view_mut(1, workspace_id).unwrap();
            shown.right_sidebar_open = true;
            shown.right_sidebar_view = Some(crate::app::right_sidebar::RightSidebarView::Files);
            shown.against_base = true;
            this.connection_mut(1).unwrap().folded = true;
        });
    });
    let shown_before = window.read(|app| *view.read(app).workspace_view(1, workspace_id).unwrap());
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            let connection = this.connection_mut(1).unwrap();
            connection.outbox.send(ClientMessage::StopServer {
                server_id: connection.model.server_id().unwrap(),
            });
        });
    });
    assert!(wait_until_event_driven(window, |window| {
        window.read(|app| {
            view.read(app)
                .connection(1)
                .is_some_and(|connection| connection.status == ConnectionStatus::Disconnected)
        })
    }));
    server.stop();

    let mut replacement = start_server_with_config(
        ServerConfig::at_socket(endpoint.as_local_path().unwrap())
            .with_snapshot_path(snapshot_path)
            .with_data_directory(directory.0.join("data")),
    );
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.start_connect(1);
            cx.notify();
        });
    });
    assert!(wait_until_event_driven(window, |window| {
        window.read(|app| {
            view.read(app)
                .connection(1)
                .is_some_and(ServerConnection::can_mutate)
        })
    }));

    window.read(|app| {
        let condr = view.read(app);
        let connection = condr.connection(1).unwrap();
        assert_eq!(connection.model.server_id(), server_id);
        assert_ne!(connection.model.runtime_epoch(), runtime_epoch);
        assert_eq!(connection.session().unwrap().snapshot(), expected_snapshot);
        assert_eq!(connection.model.terminals().len(), 1);
        assert!(connection.model.agents().is_empty());
        assert!(
            !connection.model.terminals()[&pane_id]
                .view
                .cells
                .iter()
                .map(|cell| cell.text.as_str())
                .collect::<String>()
                .contains(old_terminal_marker)
        );
        assert_eq!(
            condr
                .active_session()
                .unwrap()
                .workspaces()
                .first()
                .unwrap()
                .root_directory(),
            workspace_root.as_path()
        );
        assert_eq!(
            condr.workspace_view(1, workspace_id),
            Some(&shown_before),
            "the right sidebar, its view and the Changes base stay"
        );
        assert!(connection.folded, "the Device stays folded");
    });
    window.update(|window, cx| _ = window.draw(cx));
    assert!(
        window.debug_bounds(terminal_selector(pane_id)).is_some(),
        "restored Pane should remain visible after reconnecting to the replacement Server"
    );
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            let connection = this.connection_mut(1).unwrap();
            connection.outbox.send(ClientMessage::StopServer {
                server_id: connection.model.server_id().unwrap(),
            });
        });
    });
    assert!(wait_until_event_driven(window, |window| {
        window.read(|app| {
            view.read(app)
                .connection(1)
                .is_some_and(|connection| connection.status == ConnectionStatus::Disconnected)
        })
    }));
    replacement.stop();
}

#[test]
fn unreadable_saved_server_is_skipped_reported_and_kept_on_disk() {
    let _serial_guard = acquire_visual_test_lock();
    let directory = TestDirectory::new("invalid-client-config");
    let config_path = directory.0.join("config.toml");
    let original = "[[client.servers]]\nname = 'Old TCP'\naddress = '127.0.0.1:4242'\n[[client.servers]]\nname = 'Valid SSH'\naddress = 'ssh://build-box'\n";
    std::fs::write(&config_path, original).unwrap();
    let config = config::LoadedConfig::read(Some(config_path.clone()));
    // One bad address must not take the list down with it: the rest loads, adding works,
    // and the startup toast names the entry so the user can re-add or remove it.
    assert!(config.servers_error.is_none());
    assert_eq!(config.servers.len(), 1);
    assert!(
        config
            .error
            .as_ref()
            .unwrap()
            .contains("Old TCP (127.0.0.1:4242)")
    );
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let view_holder = Rc::new(RefCell::new(None));
    let holder = view_holder.clone();
    let (_root, window) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| {
            Condr::new(
                Endpoint::local(directory.0.join("unused.sock")),
                Some(Err("offline for config test".into())),
                config,
                gui_state::LoadedState::default(),
                window,
                cx,
            )
        });
        holder.borrow_mut().replace(view.clone());
        Root::new(view, window, cx)
    });
    let view = view_holder.borrow_mut().take().unwrap();
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.open_add_device(Some(AddDeviceWay::Ssh), window, cx)
        });
    });
    submit_add_device(window, "ssh://new-box");
    window.run_until_parked();
    let saved = std::fs::read_to_string(&config_path).unwrap();
    assert!(saved.contains("ssh://new-box"));
    assert!(saved.contains("ssh://build-box"));
    assert!(
        saved.contains("127.0.0.1:4242"),
        "an entry that did not load stays on disk: {saved}"
    );
}

#[test]
fn connect_remote_device_chooses_ssh_direct_or_peer_to_peer_and_esc_goes_back() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    cx.update(crate::app::startup::bind_keys);
    let (view, window, _server) = connected_condr(&mut cx);
    let form = |window: &mut VisualTestContext| {
        window.read(|app| {
            view.read(app)
                .add_device
                .as_ref()
                .map(|dialog| dialog.chooser.form)
        })
    };
    let press = |window: &mut VisualTestContext, keys: &str| {
        window.simulate_keystrokes(keys);
        window.run_until_parked();
        window.update(|window, cx| _ = window.draw(cx));
    };

    window.update(|window, cx| view.update(cx, |this, cx| this.open_add_device(None, window, cx)));
    press(window, "");
    assert!(window.debug_bounds("add-device-chooser").is_some());
    assert_eq!(form(window), Some(None));
    press(window, "enter");
    assert_eq!(form(window), Some(Some(AddDeviceWay::Ssh)));
    press(window, "escape");
    assert_eq!(form(window), Some(None), "Esc goes back to the list");
    press(window, "down enter");
    assert_eq!(form(window), Some(Some(AddDeviceWay::Direct)));
    let code = window
        .debug_bounds("add-device-code")
        .expect("Direct asks for the code");
    let host = window
        .debug_bounds("add-device-host")
        .expect("and for the address");
    assert!(code.bottom() <= host.top(), "the code comes first");
    press(window, "escape");
    assert_eq!(form(window), Some(None));
    press(window, "down down enter");
    assert_eq!(form(window), Some(Some(AddDeviceWay::PeerToPeer)));
    assert!(window.debug_bounds("add-device-code").is_some());
    assert!(
        window.debug_bounds("add-device-host").is_none(),
        "Peer-to-peer needs only the code"
    );
    let switch = window.debug_bounds("add-device-switch").unwrap();
    window.simulate_click(switch.center(), Modifiers::default());
    press(window, "");
    assert!(window.debug_bounds("add-device-link").is_some());
    assert!(window.debug_bounds("add-device-code").is_none());
    let switch = window.debug_bounds("add-device-switch").unwrap();
    window.simulate_click(switch.center(), Modifiers::default());
    press(window, "");
    assert!(window.debug_bounds("add-device-code").is_some(), "and back");
    let switch = window.debug_bounds("add-device-switch").unwrap();
    window.simulate_click(switch.center(), Modifiers::default());
    press(window, "");
    assert!(window.debug_bounds("add-device-link").is_some());
    press(window, "escape");
    press(window, "enter");
    assert!(
        window.debug_bounds("add-device-code").is_some(),
        "a form chosen again starts on the code"
    );
    press(window, "escape");
    assert_eq!(form(window), Some(None));
    press(window, "escape");
    assert!(!window.update(|window, cx| window.has_active_dialog(cx)));
    assert_eq!(form(window), None);
}

#[test]
fn the_ssh_prompt_lists_configured_hosts_as_it_opens_and_a_pick_adds_one() {
    let _serial_guard = acquire_visual_test_lock();
    let directory = TestDirectory::new("ssh-config-hosts");
    let config_path = directory.0.join("config.toml");
    std::fs::write(
        &config_path,
        "[[client.servers]]\nname = 'Build'\naddress = 'ssh://build-box'\n",
    )
    .unwrap();
    std::fs::create_dir(directory.0.join(".ssh")).unwrap();
    std::fs::write(
        directory.0.join(".ssh").join("config"),
        "Host build-box\nHost new-box\n  User rocky\n  HostName 10.0.0.7\n",
    )
    .unwrap();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    cx.update(crate::app::startup::bind_keys);
    let view_holder = Rc::new(RefCell::new(None));
    let holder = view_holder.clone();
    let (_root, window) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| {
            Condr::new(
                Endpoint::local(directory.0.join("unused.sock")),
                Some(Err("offline for config test".into())),
                config::LoadedConfig::read(Some(config_path.clone())),
                gui_state::LoadedState::default(),
                window,
                cx,
            )
        });
        holder.borrow_mut().replace(view.clone());
        Root::new(view, window, cx)
    });
    let view = view_holder.borrow_mut().take().unwrap();
    let shown = |window: &mut VisualTestContext, selector: &'static str| {
        wait_until(window, |window| {
            window.update(|window, cx| _ = window.draw(cx));
            window.debug_bounds(selector).is_some()
        })
    };
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.ssh_config_home = Some(directory.0.clone());
            this.open_add_device(Some(AddDeviceWay::Ssh), window, cx);
        });
    });

    let open = |window: &mut VisualTestContext| {
        window.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.open_add_device(Some(AddDeviceWay::Ssh), window, cx)
            });
        });
    };
    let typed = |window: &mut VisualTestContext, text: &str| {
        window.simulate_input(text);
        window.run_until_parked();
        window.update(|window, cx| _ = window.draw(cx));
    };
    let is_open =
        |window: &mut VisualTestContext| window.update(|window, cx| window.has_active_dialog(cx));

    // Listed before anything is typed; the saved one is there but cannot be picked.
    assert!(shown(window, "add-device-host-new-box"));
    assert!(shown(window, "add-device-host-build-box"));
    assert!(window.debug_bounds("add-device-typed").is_none());
    let bounds = window.debug_bounds("add-device-host-build-box").unwrap();
    window.simulate_click(bounds.center(), Modifiers::default());
    window.run_until_parked();
    assert!(is_open(window));
    assert!(window.update(|window, cx| window.has_focused_input(cx)));

    // An address that does not hold is refused in its own row, and Enter takes nothing.
    typed(window, "box:port");
    assert!(shown(window, "add-device-typed"));
    assert!(window.debug_bounds("add-device-host-new-box").is_none());
    window.simulate_keystrokes("enter");
    window.run_until_parked();
    assert!(is_open(window));
    window.update(|window, cx| window.close_dialog(cx));
    window.run_until_parked();

    // Part of a name filters, and Enter takes the first host, ahead of the typed row.
    open(window);
    typed(window, "new");
    assert!(shown(window, "add-device-typed"));
    assert!(window.debug_bounds("add-device-host-build-box").is_none());
    window.simulate_keystrokes("enter");
    window.run_until_parked();
    assert!(!is_open(window));
    assert!(
        std::fs::read_to_string(&config_path)
            .unwrap()
            .contains("ssh://new-box")
    );
    assert!(window.read(|app| {
        view.read(app)
            .connections
            .iter()
            .any(|connection| connection.label == "new-box")
    }));
}

#[test]
fn a_device_left_disconnected_stays_so_at_launch_until_connected() {
    let _serial_guard = acquire_visual_test_lock();
    let directory = TestDirectory::new("auto-connect-config");
    let config_path = directory.0.join("config.toml");
    std::fs::write(
        &config_path,
        "[[client.servers]]\nname = 'Parked'\naddress = 'ssh://parked-box'\nauto_connect = false\n",
    )
    .unwrap();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let view_holder = Rc::new(RefCell::new(None));
    let holder = view_holder.clone();
    let (_root, window) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| {
            Condr::new(
                Endpoint::local(directory.0.join("unused.sock")),
                Some(Err("offline for config test".into())),
                config::LoadedConfig::read(Some(config_path.clone())),
                gui_state::LoadedState::default(),
                window,
                cx,
            )
        });
        holder.borrow_mut().replace(view.clone());
        Root::new(view, window, cx)
    });
    let view = view_holder.borrow_mut().take().unwrap();
    window.read(|app| {
        let connection = view.read(app).connection(2).unwrap();
        assert!(connection.status == ConnectionStatus::Disconnected);
        assert!(
            connection.error.is_none(),
            "nothing failed: it was never started"
        );
    });

    let saved = |window: &mut VisualTestContext, auto_connect| {
        window.update(|_, cx| {
            view.update(cx, |this, cx| this.set_auto_connect(2, auto_connect, cx));
        });
        window.run_until_parked();
        std::fs::read_to_string(&config_path).unwrap()
    };
    let connected = saved(window, true);
    assert!(
        !connected.contains("auto_connect") && connected.contains("ssh://parked-box"),
        "Connect drops the mark and keeps the Device: {connected}"
    );
    assert!(saved(window, false).contains("auto_connect = false"));
}

#[test]
fn disconnect_and_drop_cancel_pending_connection_attempts() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|_, cx| view.update(cx, |this, _| {
        let connection = this.connection_mut(1).unwrap();
        let endpoint = connection.endpoint.clone();
        let cancellation = connection.cancellation.clone();
        connection.status = ConnectionStatus::Connecting;
        this.disconnect_server(1);
        assert!(matches!(ClientConnection::connect_cancellable(&endpoint, "cancelled", cancellation), Err(error) if error.kind() == std::io::ErrorKind::Interrupted));
        let connection = ServerConnection::new(2, "Dropped".into(), endpoint.clone());
        let cancellation = connection.cancellation.clone();
        drop(connection);
        assert!(matches!(ClientConnection::connect_cancellable(&endpoint, "dropped", cancellation), Err(error) if error.kind() == std::io::ErrorKind::Interrupted));
    }));
}

#[test]
fn added_server_survives_gui_restart() {
    let _serial_guard = acquire_visual_test_lock();
    let directory = TestDirectory::new("client-config");
    let config_path = directory.0.join("config.toml");
    let (server, endpoint) = start_server();

    {
        let mut cx = TestAppContext::single();
        cx.update(gpui_kit::init);
        let initial = ClientConnection::connect(&endpoint, "condr-test").unwrap();
        let bootstrap = initial.bootstrap().unwrap().clone();
        assert_eq!(bootstrap.server_id, server.handle.server_id());
        let view_holder = Rc::new(RefCell::new(None));
        let view_holder_for_window = view_holder.clone();
        let (_root, window) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| {
                Condr::new(
                    endpoint.clone(),
                    Some(Ok(initial)),
                    config::LoadedConfig::read(Some(config_path.clone())),
                    gui_state::LoadedState::default(),
                    window,
                    cx,
                )
            });
            view_holder_for_window.borrow_mut().replace(view.clone());
            Root::new(view, window, cx)
        });
        let view = view_holder.borrow_mut().take().unwrap();
        open_link_form(window, &view, AddDeviceWay::Direct);
        submit_text_dialog(
            window,
            &format!(
                "tcp://{}@127.0.0.1:4242",
                DeviceKey::from_seed([7; 32]).public()
            ),
        );
        assert!(window.read(|app| {
            view.read(app)
                .connections
                .iter()
                .any(|connection| connection.endpoint.tcp_host_port() == Some(("127.0.0.1", 4242)))
        }));
    }

    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let initial = ClientConnection::connect(&endpoint, "condr-test").unwrap();
    let view_holder = Rc::new(RefCell::new(None));
    let view_holder_for_window = view_holder.clone();
    let (_root, window) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| {
            Condr::new(
                endpoint,
                Some(Ok(initial)),
                config::LoadedConfig::read(Some(config_path)),
                gui_state::LoadedState::default(),
                window,
                cx,
            )
        });
        view_holder_for_window.borrow_mut().replace(view.clone());
        Root::new(view, window, cx)
    });
    let view = view_holder.borrow_mut().take().unwrap();
    assert!(window.read(|app| {
        view.read(app)
            .connections
            .iter()
            .any(|connection| connection.endpoint.tcp_host_port() == Some(("127.0.0.1", 4242)))
    }));
}

#[test]
fn corrupt_snapshot_connects_to_an_operable_start_page() {
    let _serial_guard = acquire_visual_test_lock();
    let directory = TestDirectory::new("corrupt-snapshot");
    let endpoint = Endpoint::local(directory.0.join("server.sock"));
    let snapshot_path = directory.0.join("session.snapshot");
    std::fs::write(&snapshot_path, b"not a Condr snapshot").unwrap();
    let server = start_server_with_config(
        ServerConfig::at_socket(endpoint.as_local_path().unwrap())
            .with_snapshot_path(snapshot_path)
            .with_data_directory(directory.0.join("data")),
    );

    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr_with(&mut cx, server, endpoint);
    assert!(window.read(|app| {
        view.read(app)
            .active_session()
            .is_some_and(|session| session.workspaces().is_empty())
    }));
    assert!(window.read(|app| {
        view.read(app)
            .connection(1)
            .is_some_and(|connection| connection.model.terminals().is_empty())
    }));
    window.update(|window, cx| _ = window.draw(cx));
    let new_workspace = window
        .debug_bounds("open-project")
        .expect("Start Page should offer New Workspace after a corrupt snapshot");
    window.simulate_click(new_workspace.center(), Modifiers::default());
    assert!(window.did_prompt_for_paths());
    window.simulate_path_prompt_response(|_| None);
}

#[test]
fn text_dialog_actions_are_compact_and_submit() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);

    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.prompt_text(
                "Rename Server",
                "Save",
                "Local".into(),
                |this, name, _, _| {
                    this.connection_mut(1).unwrap().label = name;
                    Ok(())
                },
                window,
                cx,
            )
        });
    });
    submit_text_dialog(window, "Build Server");

    assert_eq!(
        window.read(|app| view.read(app).connection(1).unwrap().label.clone()),
        "Build Server"
    );
}

#[test]
fn a_device_path_dialog_filters_as_typed_and_steps_in_by_tab_or_click() {
    let _serial_guard = acquire_visual_test_lock();
    let root = TestDirectory::new("browse");
    for name in ["alpha", "beta", "Project"] {
        std::fs::create_dir(root.0.join(name)).unwrap();
    }
    std::fs::write(root.0.join("notes.txt"), "n").unwrap();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    cx.update(crate::app::startup::bind_keys);
    let (view, window, _server) = connected_condr(&mut cx);
    let home = std::env::home_dir().expect("the test needs a home directory");
    let chosen = Rc::new(RefCell::new(None::<String>));
    let under_root =
        |name: &str| format!("{}{}{name}", root.0.display(), std::path::MAIN_SEPARATOR);

    let open = |window: &mut VisualTestContext| {
        let chosen = chosen.clone();
        window.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.prompt_server_path(
                    1,
                    "New Workspace on Local".into(),
                    "Create",
                    move |_, path, _, _| {
                        *chosen.borrow_mut() = Some(path);
                        Ok(())
                    },
                    window,
                    cx,
                )
            });
        });
    };
    let shown = |window: &mut VisualTestContext, selector: &'static str| {
        window.update(|window, cx| _ = window.draw(cx));
        window.debug_bounds(selector)
    };
    let wait_shown = |window: &mut VisualTestContext, selector: &'static str| {
        let mut bounds = None;
        assert!(
            wait_until(window, |window| {
                bounds = shown(window, selector);
                bounds.is_some()
            }),
            "{selector} should be listed"
        );
        bounds.unwrap()
    };
    let wait_gone = |window: &mut VisualTestContext, selector: &'static str| {
        assert!(
            wait_until(window, |window| shown(window, selector).is_none()),
            "{selector} should no longer be listed"
        );
    };
    let click = |window: &mut VisualTestContext, selector: &'static str| {
        let bounds = wait_shown(window, selector);
        window.simulate_click(bounds.center(), Modifiers::default());
    };
    let take_chosen = |window: &mut VisualTestContext| {
        window.run_until_parked();
        chosen.borrow_mut().take().map(std::path::PathBuf::from)
    };

    // The field opens on the Server's home directory, which Enter takes as it is.
    open(window);
    wait_shown(window, "directory-browser-current");
    window.simulate_keystrokes("enter");
    assert_eq!(take_chosen(window), Some(home));

    // Typing filters the directory the field names; Enter takes the first match.
    open(window);
    wait_shown(window, "directory-browser-current");
    window.simulate_input(&under_root("pro"));
    wait_shown(window, "directory-browser-Project");
    wait_gone(window, "directory-browser-alpha");
    assert!(shown(window, "directory-browser-current").is_none());
    window.simulate_keystrokes("enter");
    assert_eq!(take_chosen(window), Some(root.0.join("Project")));

    // Down moves past "This directory" and "..", Tab steps into the highlighted one.
    open(window);
    wait_shown(window, "directory-browser-current");
    window.simulate_input(&under_root(""));
    wait_shown(window, "directory-browser-alpha");
    window.simulate_keystrokes("down down tab");
    wait_gone(window, "directory-browser-beta");
    wait_shown(window, "directory-browser-current");
    window.simulate_keystrokes("enter");
    assert_eq!(take_chosen(window), Some(root.0.join("alpha")));

    // A click steps in too, ".." steps out, and Create takes what is highlighted.
    open(window);
    wait_shown(window, "directory-browser-current");
    window.simulate_input(&under_root(""));
    click(window, "directory-browser-beta");
    wait_gone(window, "directory-browser-alpha");
    click(window, "directory-browser-parent");
    click(window, "directory-browser-Project");
    wait_gone(window, "directory-browser-alpha");
    click(window, "dialog-primary-action");
    assert_eq!(take_chosen(window), Some(root.0.join("Project")));
}

#[test]
fn editing_a_server_changes_its_name_and_address_but_never_the_local_one() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);

    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.connections
                .push(ServerConnection::new(2, "lab".into(), tcp("10.0.0.5:4242")));
            assert!(
                this.apply_server_edit(2, "Lab box", "lab.local", "5555", window, cx)
                    .is_ok()
            );
            let connection = this.connection(2).unwrap();
            assert_eq!(connection.label, "Lab box");
            assert_eq!(
                connection.endpoint.tcp_host_port(),
                Some(("lab.local", 5555))
            );
            use crate::app::server_management::EditField;
            assert!(
                matches!(
                    this.apply_server_edit(2, "", "lab.local", "5555", window, cx),
                    Err((EditField::Name, _))
                ),
                "a blank name is refused under Name"
            );
            assert!(
                matches!(
                    this.apply_server_edit(2, "Lab box", "lab.local", "0", window, cx),
                    Err((EditField::Address, _))
                ),
                "port 0 is refused under the address"
            );
            // The Local Server has no edit dialog at all.
            this.prompt_edit_server_on(1, window, cx);
        });
    });
    window.run_until_parked();
    assert!(!window.update(|window, cx| window.has_active_dialog(cx)));

    window.update(|window, cx| {
        view.update(cx, |this, cx| this.prompt_edit_server_on(2, window, cx));
    });
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.update(|window, cx| window.has_active_dialog(cx)));
    assert!(window.update(|window, cx| window.has_focused_input(cx)));
}

#[test]
fn ssh_prompt_supplies_the_scheme_and_tolerates_a_typed_one() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    for typed in ["builder@127.0.0.1:1", "ssh://builder@127.0.0.1:2"] {
        window.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.open_add_device(Some(AddDeviceWay::Ssh), window, cx)
            });
        });
        submit_add_device(window, typed);
    }
    let destinations = window.read(|app| {
        view.read(app)
            .connections
            .iter()
            .filter_map(|connection| match &connection.endpoint {
                Endpoint::Ssh(ssh) => Some(ssh.to_string()),
                _ => None,
            })
            .collect::<Vec<_>>()
    });
    assert_eq!(
        destinations,
        ["ssh://builder@127.0.0.1:1", "ssh://builder@127.0.0.1:2"]
    );
}

#[test]
fn a_pasted_link_is_a_tcp_or_p2p_link_but_not_ssh() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let count =
        |window: &mut VisualTestContext| window.read(|app| view.read(app).connections.len());
    let before = count(window);
    open_link_form(window, &view, AddDeviceWay::Direct);
    submit_text_dialog(window, "ssh://builder@127.0.0.1:1");
    window.run_until_parked();
    assert!(window.update(|window, cx| window.has_active_dialog(cx)));
    assert_eq!(count(window), before);
    window.update(|window, cx| window.close_dialog(cx));

    // Peer-to-peer's form takes a Direct link too: the link says how to connect.
    open_link_form(window, &view, AddDeviceWay::PeerToPeer);
    submit_text_dialog(
        window,
        &format!(
            "tcp://{}@127.0.0.1:4242",
            DeviceKey::from_seed([7; 32]).public()
        ),
    );
    window.run_until_parked();
    assert!(!window.update(|window, cx| window.has_active_dialog(cx)));
    assert_eq!(count(window), before + 1);
}

/// Opens Direct's or Peer-to-peer's form with its link field showing.
fn open_link_form(window: &mut VisualTestContext, view: &Entity<Condr>, way: AddDeviceWay) {
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.open_add_device(Some(way), window, cx);
            this.switch_pair_mode(window, cx);
        });
    });
}

#[test]
fn a_pairing_code_is_refused_under_the_field_at_fault() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    cx.update(crate::app::startup::bind_keys);
    let (view, window, _server) = connected_condr(&mut cx);
    let errors = |window: &mut VisualTestContext| {
        window.read(|app| {
            let pair = &view.read(app).add_device.as_ref().unwrap().pair;
            (pair.code_error.clone(), pair.address_error.clone())
        })
    };
    let press = |window: &mut VisualTestContext, keys: &str| {
        window.simulate_keystrokes(keys);
        window.run_until_parked();
        window.update(|window, cx| _ = window.draw(cx));
    };
    let before = window.read(|app| view.read(app).connections.len());
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.open_add_device(Some(AddDeviceWay::Direct), window, cx)
        });
    });
    press(window, "enter");
    assert_eq!(
        errors(window),
        (
            Some(t!("devices.add.code_empty").into_owned()),
            Some(t!("devices.add.address_empty").into_owned())
        )
    );
    window.simulate_input("k7qf");
    assert_eq!(errors(window).0, None, "typing clears its own error");
    press(window, "enter");
    assert_eq!(
        errors(window).0,
        Some(t!("devices.add.code_malformed").into_owned())
    );

    // A well-formed code to an address nothing listens at: the address is at fault.
    let code = |window: &mut VisualTestContext| {
        window.read(|app| {
            let pair = &view.read(app).add_device.as_ref().unwrap().pair;
            pair.code.read(app).value().clone()
        })
    };
    window.simulate_input("02m9xk");
    assert_eq!(code(window), "K7QF2M9X", "either case, its symbols alone");
    press(window, "backspace");
    assert_eq!(code(window), "K7QF2M9");
    window.write_to_clipboard(ClipboardItem::new_string("k7qf-2m9x".into()));
    press(window, "secondary-v");
    assert_eq!(code(window), "K7QF2M9X", "a pasted code fills the cells");
    let host = window.debug_bounds("add-device-host").unwrap();
    window.simulate_click(host.center(), Modifiers::default());
    window.simulate_input("127.0.0.1");
    let port = window.debug_bounds("add-device-port").unwrap();
    window.simulate_click(port.center(), Modifiers::default());
    window.simulate_keystrokes("secondary-a");
    window.simulate_input("1");
    press(window, "enter");
    assert!(wait_until(window, |window| errors(window).1.is_some()));
    let (code_error, address_error) = errors(window);
    assert_eq!(code_error, None);
    assert!(
        address_error
            .as_deref()
            .is_some_and(|error| error.contains("127.0.0.1:1")),
        "{address_error:?}"
    );
    assert!(window.update(|window, cx| window.has_active_dialog(cx)));
    assert_eq!(window.read(|app| view.read(app).connections.len()), before);
}

#[test]
fn ssh_addresses_add_edit_and_use_remote_paths() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.open_add_device(Some(AddDeviceWay::Ssh), window, cx)
        });
    });
    submit_add_device(window, "ssh://user@127.0.0.1:1?bin=/opt/a%20b/condr");
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            let key = this.active_connection;
            let Endpoint::Ssh(ssh) = &this.connection(key).unwrap().endpoint else {
                panic!("expected SSH");
            };
            assert_eq!(ssh.binary(), "/opt/a b/condr");
            this.disconnect_server(key);
            assert!(
                this.apply_server_edit(
                    key,
                    "Build",
                    "ssh://builder@127.0.0.1:1?bin=/opt/condr",
                    "",
                    window,
                    cx
                )
                .is_ok()
            );
            assert_eq!(
                this.connection(key).unwrap().endpoint.to_string(),
                "ssh://builder@127.0.0.1:1?bin=/opt/condr"
            );
            this.prompt_edit_server_on(key, window, cx);
        });
    });
    window.run_until_parked();
    assert!(window.update(|window, cx| window.has_active_dialog(cx)));
    assert!(window.update(|window, cx| window.has_focused_input(cx)));
    window.simulate_keystrokes("escape");
    window.run_until_parked();
    assert!(!window.update(|window, cx| window.has_active_dialog(cx)));
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.prompt_directory_on(
                this.active_connection,
                "New Workspace".into(),
                "Create",
                |_, _, _, _| {},
                window,
                cx,
            )
        });
    });
    window.run_until_parked();
    assert!(!window.did_prompt_for_paths());
    assert!(window.update(|window, cx| window.has_active_dialog(cx)));
}

#[test]
fn server_events_wake_gui_without_polling_clock() {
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

    assert!(
        wait_until_event_driven(window, |window| {
            window.read(|app| {
                view.read(app)
                    .active_session()
                    .is_some_and(|session| !session.workspaces().is_empty())
            })
        }),
        "server events should wake GPUI without a timer tick"
    );
}

#[test]
fn an_unwatched_agent_completion_posts_a_system_notification_for_its_pane() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    cx.update(|cx| cx.set_app_identity("dev.condr.gui", "Condr"));
    let (view, window, _server) = connected_condr(&mut cx);
    let pane_id = window.update(|_, cx| {
        view.update(cx, |this, cx| {
            let connection = this.connection(1).unwrap();
            let generation = connection.connect_generation;
            let server_id = connection.model.server_id().unwrap();
            let session_id = connection.model.session_id().unwrap();
            let sequence = connection.model.sequence();
            let mut session = connection.session().unwrap().clone();
            session.create_workspace(empty_root()).unwrap();
            let pane_id = session.workspaces()[0].tabs()[0]
                .focused_pane()
                .unwrap()
                .id();
            let agent = |state| {
                Some(AgentSnapshot {
                    session_id: None,
                    kind: AgentKind::Claude,
                    state,
                    detail: None,
                })
            };
            for (offset, event) in [
                SessionEvent::LayoutChanged {
                    snapshot: session.snapshot(),
                    zoomed_panes: Vec::new(),
                },
                SessionEvent::AgentChanged {
                    pane_id,
                    agent: agent(AgentState::Working),
                },
                SessionEvent::AgentChanged {
                    pane_id,
                    agent: agent(AgentState::Idle),
                },
            ]
            .into_iter()
            .enumerate()
            {
                this.handle_incoming(
                    1,
                    generation,
                    Incoming::Message(ServerMessage::Event {
                        server_id,
                        session_id,
                        sequence: sequence + offset as u64 + 1,
                        event,
                    }),
                    cx,
                );
            }
            pane_id
        })
    });
    let shown = cx.shown_system_notifications();
    assert_eq!(
        shown.len(),
        1,
        "only the Working -> Idle transition notifies"
    );
    assert_eq!(shown[0].title.as_ref(), "Claude finished");
    assert_eq!(
        shown[0].tag,
        crate::app::notifications::pane_notification_tag(1, pane_id)
    );
}

#[test]
fn programs_and_long_commands_notify_for_their_pane_unless_the_pane_is_in_front() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    cx.update(|cx| cx.set_app_identity("dev.condr.gui", "Condr"));
    let (view, window, _server) = connected_condr(&mut cx);
    let pane_id = crate::app::tests::pane_id();
    let send = |event: SessionEvent, focused: bool, window: &mut VisualTestContext| {
        window.update(|_, cx| {
            view.update(cx, |this, cx| {
                this.terminal_input.focused = focused.then_some((1, pane_id));
                let connection = this.connection(1).unwrap();
                let generation = connection.connect_generation;
                let event = ServerMessage::Event {
                    server_id: connection.model.server_id().unwrap(),
                    session_id: connection.model.session_id().unwrap(),
                    sequence: connection.model.sequence() + 1,
                    event,
                };
                this.handle_incoming(1, generation, Incoming::Message(event), cx);
            });
        });
    };
    let notify = |title: Option<&str>, focused: bool, window: &mut VisualTestContext| {
        let event = SessionEvent::TerminalNotification {
            pane_id,
            title: title.map(Into::into),
            body: "Build finished".into(),
        };
        send(event, focused, window);
    };
    let finished = |exit_code, window: &mut VisualTestContext| {
        let event = SessionEvent::CommandFinished {
            pane_id,
            exit_code,
            duration_secs: 75,
        };
        send(event, false, window);
    };

    notify(Some("in front"), true, window);
    notify(Some("cargo"), false, window);
    notify(None, false, window);
    finished(Some(2), window);
    finished(None, window);
    // With a second Device saved, each notification ends with its Device's name (ADR 0060).
    let label = window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.connections
                .push(ServerConnection::new(2, "box".into(), tcp("127.0.0.1:9")));
            this.connection(1).unwrap().label.clone()
        })
    });
    notify(Some("cargo"), false, window);
    finished(None, window);
    let shown = cx.shown_system_notifications();
    assert_eq!(shown.len(), 6, "none for the Pane in front: {shown:?}");
    assert_eq!(shown[2].title.as_ref(), "Command failed with exit code 2");
    assert!(
        shown[2].body.starts_with("after 1m 15s"),
        "{:?}",
        shown[2].body
    );
    assert_eq!(shown[3].title.as_ref(), "Command finished");
    assert_eq!(shown[0].title.as_ref(), "cargo");
    assert!(shown[0].body.starts_with("Build finished"));
    assert_eq!(
        shown[1].title.as_ref(),
        "Terminal",
        "no title and no Pane title"
    );
    assert_eq!(
        shown[1].tag,
        crate::app::notifications::pane_notification_tag(1, pane_id)
    );
    let named = |index: usize| shown[index].body.ends_with(&format!(" · {label}"));
    assert!(!named(0) && !named(3), "one Device saved: {shown:?}");
    assert!(named(4) && named(5), "two Devices saved: {shown:?}");
}

#[test]
fn an_unexpected_disconnect_reconnects_on_its_own_and_says_so() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            let generation = this.connection(1).unwrap().connect_generation;
            this.handle_incoming(
                1,
                generation,
                Incoming::Disconnected("the device closed the connection".into()),
                cx,
            );
            let connection = this.connection(1).unwrap();
            assert!(connection.status == ConnectionStatus::Disconnected);
            assert!(connection.reconnect_deadline.is_some());
            assert_eq!(
                connection.error.as_deref(),
                Some("the device closed the connection")
            );
            cx.notify();
        });
    });
    window.update(|window, cx| _ = window.draw(cx));
    assert!(
        window.debug_bounds("disconnected-page-1").is_some(),
        "a device with nothing open shows the disconnected page, not Welcome"
    );
    assert!(
        window.debug_bounds("connect-server-1").is_none(),
        "no Connect button while the GUI reconnects on its own"
    );
    // The faked disconnect leaves the old socket open, so the Server may keep control
    // with it for a while; the connection itself must come back and settle.
    assert!(
        wait_until(window, |window| {
            window.read(|app| {
                view.read(app).connection(1).is_some_and(|connection| {
                    connection.status == ConnectionStatus::Connected
                        && connection.reconnect_deadline.is_none()
                })
            })
        }),
        "the GUI did not reconnect on its own"
    );
}

/// A Server that said `ServerStopping` keeps accepting until it exits. Taking its
/// Bootstrap would aim every command at a Session that refuses them all, one red toast
/// each; the GUI waits for the next Server instead.
#[test]
fn a_reconnect_does_not_take_the_session_of_a_server_that_is_stopping() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            let connection = this.connection(1).unwrap();
            let generation = connection.connect_generation;
            let endpoint = connection.endpoint.clone();
            this.handle_incoming(
                1,
                generation,
                Incoming::Message(ServerMessage::ServerStopping),
                cx,
            );
            // Set by hand: the scheduled reconnect would race the assertions.
            let connection = this.connection_mut(1).unwrap();
            connection.connect_generation = connection.connect_generation.wrapping_add(1);
            connection.status = ConnectionStatus::Connecting;
            let generation = connection.connect_generation;
            this.handle_connection_result(
                ConnectionResult {
                    key: 1,
                    generation,
                    endpoint: endpoint.clone(),
                    result: ClientConnection::connect(&endpoint, "condr-test")
                        .map_err(|error| error.to_string()),
                    refusal: None,
                },
                window,
                cx,
            );
            let connection = this.connection(1).unwrap();
            assert!(connection.status == ConnectionStatus::Disconnected);
            assert!(connection.outbox.queue.is_none());
            assert!(
                connection.reconnect_deadline.is_some(),
                "the GUI keeps waiting for the restarted Server"
            );
        });
    });
}

/// ADR 0020: a drop that heals inside the grace is never seen; past it the frozen Panes
/// sit behind a veil while the GUI retries; once it gives up the device shows only its
/// page, and its Workspaces leave the sidebar.
#[test]
fn a_dropped_device_veils_its_panes_while_retrying_and_hides_them_once_it_gives_up() {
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
    assert!(wait_until_event_driven(window, |window| {
        window.read(|app| {
            view.read(app)
                .active_session()
                .is_some_and(|session| !session.workspaces().is_empty())
        })
    }));
    let workspace = view.read_with(window, |this, _| {
        this.active_session().unwrap().workspaces()[0].id()
    });
    // Set by hand: a real drop would start a reconnect that races the assertions.
    let drop_since = |window: &mut VisualTestContext, ago: Duration, retrying: bool| {
        window.update(|window, cx| {
            view.update(cx, |this, cx| {
                let connection = this.connection_mut(1).unwrap();
                connection.status = ConnectionStatus::Disconnected;
                connection.error = Some("the device closed the connection".into());
                connection.disconnected_at = Some(Instant::now() - ago);
                connection.reconnect_deadline =
                    retrying.then(|| Instant::now() + RESTART_RECONNECT_TIMEOUT);
                cx.notify();
            });
            _ = window.draw(cx);
        });
    };

    drop_since(window, Duration::ZERO, true);
    assert!(window.debug_bounds("reconnect-veil-1").is_none());
    assert!(window.debug_bounds("disconnected-page-1").is_none());

    drop_since(window, RECONNECT_GRACE, true);
    assert!(window.debug_bounds("reconnect-veil-1").is_some());
    assert!(
        window
            .debug_bounds(sidebar_workspace_selector(workspace))
            .is_some(),
        "the sidebar keeps the Workspace whose Panes are under the veil"
    );

    drop_since(window, RECONNECT_GRACE, false);
    assert!(window.debug_bounds("reconnect-veil-1").is_none());
    assert!(window.debug_bounds("disconnected-page-1").is_some());
    assert!(window.debug_bounds("connect-server-1").is_some());
    assert!(
        window
            .debug_bounds(sidebar_workspace_selector(workspace))
            .is_none(),
        "a device that gave up lists no Workspaces"
    );
}

#[test]
fn a_wake_probe_keeps_an_answering_device_and_reconnects_a_silent_one() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|_, cx| view.update(cx, |this, cx| this.probe_connections(cx)));
    assert!(
        wait_until(window, |window| {
            window.read(|app| {
                view.read(app)
                    .connection(1)
                    .is_some_and(|connection| connection.wake_probe.is_none())
            })
        }),
        "the Server's Pong did not answer the probe"
    );
    window.executor().advance_clock(WAKE_PROBE_TIMEOUT);
    window.run_until_parked();
    assert!(view.read_with(window, |this, _| {
        this.connection(1).unwrap().status == ConnectionStatus::Connected
    }));

    // The device went away during sleep: the Ping goes nowhere and nothing answers.
    let _silent = window.update(|_, cx| {
        view.update(cx, |this, cx| {
            let (outgoing, silent) = mpsc::channel();
            this.connection_mut(1).unwrap().capture_outgoing(outgoing);
            this.probe_connections(cx);
            silent
        })
    });
    window.executor().advance_clock(WAKE_PROBE_TIMEOUT);
    window.run_until_parked();
    view.read_with(window, |this, _| {
        let connection = this.connection(1).unwrap();
        assert!(connection.status != ConnectionStatus::Connected);
        assert!(connection.reconnect_deadline.is_some());
        assert_eq!(
            connection.error.as_deref(),
            Some("the device stopped answering")
        );
    });
    assert!(
        wait_until(window, |window| {
            window.read(|app| {
                view.read(app).connection(1).is_some_and(|connection| {
                    connection.status == ConnectionStatus::Connected
                        && connection.reconnect_deadline.is_none()
                })
            })
        }),
        "the GUI did not reconnect after the probe went unanswered"
    );
}

#[test]
fn a_device_that_cannot_be_reached_gets_its_own_page_with_connect_and_edit() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            let mut lab = ServerConnection::new(2, "lab".into(), tcp("10.0.0.5:4242"));
            lab.error = Some("nothing is listening at tcp://10.0.0.5:4242".into());
            this.connections.push(lab);
            this.active_connection = 2;
            cx.notify();
        });
    });
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.debug_bounds("disconnected-page-2").is_some());
    assert!(
        window.debug_bounds("connect-remote-device").is_none(),
        "the Welcome page must not appear for a device that is not connected"
    );
    assert!(window.debug_bounds("connect-server-2").is_some());
}

#[test]
fn a_device_named_by_its_address_takes_the_name_its_server_reports() {
    let _serial_guard = acquire_visual_test_lock();
    let directory = TestDirectory::new("reported-name");
    let config_path = directory.0.join("config.toml");
    let (_local, endpoint) = start_server();
    let (remote_server, remote) = start_tcp_server();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let initial = ClientConnection::connect(&endpoint, "condr-test").unwrap();
    let view_holder = Rc::new(RefCell::new(None));
    let holder = view_holder.clone();
    let (_root, window) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| {
            Condr::new(
                endpoint.clone(),
                Some(Ok(initial)),
                config::LoadedConfig::read(Some(config_path.clone())),
                gui_state::LoadedState::default(),
                window,
                cx,
            )
        });
        holder.borrow_mut().replace(view.clone());
        Root::new(view, window, cx)
    });
    let view = view_holder.borrow_mut().take().unwrap();
    let address = ServerConnection::default_label(&remote).unwrap();
    let key = window.update(|_, cx| {
        view.update(cx, |this, _| {
            let key = this.next_connection_key;
            this.next_connection_key += 1;
            this.connections
                .push(ServerConnection::new(key, address.clone(), remote.clone()));
            this.start_connect(key);
            key
        })
    });
    assert!(wait_until(window, |window| {
        window.read(|app| {
            view.read(app)
                .connection(key)
                .is_some_and(|connection| connection.status == ConnectionStatus::Connected)
        })
    }));
    window.run_until_parked();
    let label = window.read(|app| view.read(app).connection(key).unwrap().label.clone());
    assert_eq!(
        label,
        condr_host::device_name(),
        "the address {address} gives way to the machine's name"
    );
    assert!(
        std::fs::read_to_string(&config_path)
            .unwrap()
            .contains(&format!("name = \"{label}\"")),
        "saved under the new name"
    );
    drop(remote_server);
}
