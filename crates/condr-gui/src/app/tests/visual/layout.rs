use super::*;

pub(super) fn agent_changed(
    window: &mut VisualTestContext,
    view: &Entity<Condr>,
    pane_id: PaneId,
    agent: Option<AgentSnapshot>,
) {
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            let connection = this.connection(1).unwrap();
            let generation = connection.connect_generation;
            let message = ServerMessage::Event {
                server_id: connection.model.server_id().unwrap(),
                session_id: connection.model.session_id().unwrap(),
                sequence: connection.model.sequence() + 1,
                event: SessionEvent::AgentChanged { pane_id, agent },
            };
            this.handle_incoming(1, generation, Incoming::Message(message), cx);
            cx.notify();
        });
    });
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
}

#[test]
fn default_window_options_create_1280_by_720_window() {
    let _serial_guard = acquire_visual_test_lock();
    let app = TestAppContext::single();
    let opening = app.update(|cx| {
        cx.open_window(default_window_options(None, cx), |_, cx| {
            cx.new(|_| gpui_kit::Empty)
        })
    });
    let handle = app.foreground_executor().block_test(opening).unwrap();
    let window = VisualTestContext::from_window(*handle.deref(), &app).into_mut();
    let bounds = window.update(|window, _| window.bounds());

    assert_eq!(bounds.size, DEFAULT_WINDOW_SIZE);
}

#[test]
fn cold_split_workspace_uses_the_real_dock_size_before_first_paint() {
    let _serial_guard = acquire_visual_test_lock();
    let workspace_root = TestDirectory::new("cold-split-workspace");
    let snapshot_root = TestDirectory::new("cold-split");
    let mut session = Session::new();
    let workspace_id = session
        .create_workspace(workspace_root.0.clone())
        .expect("test Workspace capacity");
    let workspace = session.workspace(workspace_id).unwrap();
    let tab_id = workspace.tabs().first().unwrap().id();
    let first_pane = workspace
        .tabs()
        .first()
        .unwrap()
        .focused_pane()
        .unwrap()
        .id();
    let second_pane = session
        .split_pane(first_pane, SplitDirection::Horizontal, 0.3)
        .expect("test Pane capacity");
    let snapshot_path = snapshot_root.0.join("session.bin");
    std::fs::write(&snapshot_path, session.snapshot().to_bytes().unwrap()).unwrap();

    let endpoint = Endpoint::local(snapshot_root.0.join("server.sock"));
    let server = start_server_with_config(
        ServerConfig::at_socket(endpoint.as_local_path().unwrap())
            .with_snapshot_path(snapshot_path)
            .with_data_directory(snapshot_root.0.join("data")),
    );
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr_with(&mut cx, server, endpoint);
    window.update(|window, cx| _ = window.draw(cx));

    let surface_key = DockSurfaceKey {
        connection_key: 1,
        tab_id,
    };
    let (layout_size, dock_bounds, rebuilds) = window.read(|app| {
        let condr = view.read(app);
        let surface = condr
            .dock_surfaces
            .get(&surface_key)
            .expect("cold Bootstrap should build its Dock surface");
        (
            surface
                .layout_size
                .expect("initial layout size is recorded"),
            surface.area.read(app).bounds(),
            condr.dock_rebuild_count,
        )
    });
    assert!((layout_size.width - dock_bounds.size.width).abs() <= px(1.));
    assert!((layout_size.height - dock_bounds.size.height).abs() <= px(1.));
    assert_eq!(rebuilds, 1, "cold startup must install the Dock once");

    let first = window
        .debug_bounds(terminal_selector(first_pane))
        .expect("first cold Pane should be visible");
    let second = window
        .debug_bounds(terminal_selector(second_pane))
        .expect("second cold Pane should be visible");
    let pane_width = first.size.width + second.size.width;
    assert!((first.size.width / pane_width - 0.3).abs() < 0.03);
    assert!(first.right() <= second.left());
    // Between them only the gap between two Pane cards and the cards' borders.
    assert!(second.left() - first.right() <= px(10.));
    // The split handle sits in the middle of that gap, not against either card.
    let handle = window.debug_bounds("pane-split-handle").unwrap();
    let middle = (first.right() + second.left()) / 2.;
    assert!(
        (handle.center().x - middle).abs() <= px(1.),
        "the split handle at {handle:?} should sit midway between {first:?} and {second:?}"
    );
    window.run_until_parked();
    assert_eq!(
        window.read(|app| view.read(app).dock_rebuild_count),
        1,
        "the first paint must not trigger a corrective Dock replacement"
    );
}

#[test]
fn unsynchronized_dock_resize_restores_the_authoritative_projection() {
    let _serial_guard = acquire_visual_test_lock();
    let workspace_root = TestDirectory::new("readonly-dock-resize");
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
    let mut initial = None;
    assert!(wait_until_event_driven(window, |window| {
        initial = window.read(|app| {
            let condr = view.read(app);
            let session = condr.active_session()?;
            let tab = session.workspaces().first()?.tabs().first().unwrap();
            let surface_key = DockSurfaceKey {
                connection_key: 1,
                tab_id: tab.id(),
            };
            condr.dock_surfaces.contains_key(&surface_key).then_some((
                tab.id(),
                tab.focused_pane().unwrap().id(),
                surface_key,
            ))
        });
        initial.is_some()
    }));
    let (tab_id, pane_id, surface_key) = initial.unwrap();
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::SplitPane {
                focus: true,
                pane_id,
                direction: SplitDirection::Horizontal,
            });
        });
    });
    assert!(wait_until(window, |window| {
        window.read(|app| {
            let condr = view.read(app);
            let session = condr.active_session().unwrap();
            session.tab(tab_id).is_some_and(|tab| {
                tab.panes().len() == 2
                    && condr.dock_surfaces[&surface_key].installed.as_ref()
                        == Some(tab.layout().unwrap())
            })
        })
    }));
    window.update(|window, cx| _ = window.draw(cx));
    window.run_until_parked();

    let (layout_commands, rebuilds) = window.read(|app| {
        let condr = view.read(app);
        (
            condr.connection(1).unwrap().layout_commands_sent,
            condr.dock_rebuild_count,
        )
    });
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            let mut local = this.connection(1).unwrap().session().unwrap().clone();
            assert!(local.set_tab_split_ratios(tab_id, &[0.72]));
            let local_layout = local.tab(tab_id).unwrap().layout().unwrap().clone();
            let surface = this.dock_surfaces.get(&surface_key).unwrap();
            assert_eq!(surface.programmatic_layout_events, 0);
            let available_size = surface.area.read(cx).bounds().size;
            let area = surface.area.clone();
            let dock_layout = this.build_dock_layout(1, &local_layout, available_size, cx);
            // Mid-resync: nothing may be sent against a Session the GUI is re-reading.
            this.connection_mut(1)
                .unwrap()
                .model
                .force_stream(false, false);
            area.update(cx, |dock, cx| {
                dock.set_center(dock_layout, window, cx);
            });
        });
    });
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));

    // Agent metadata can advance the reliable cursor during a purely local resize.
    agent_changed(window, &view, pane_id, None);

    let (authoritative_layout, panes) = window.read(|app| {
        let condr = view.read(app);
        let session = condr.active_session().unwrap();
        let tab = session.tab(tab_id).unwrap();
        (
            tab.layout().unwrap().clone(),
            tab.panes().iter().map(|pane| pane.id()).collect::<Vec<_>>(),
        )
    });
    assert_eq!(
        window.read(|app| view.read(app).connection(1).unwrap().layout_commands_sent),
        layout_commands,
        "an unsynchronized Dock resize must not send a Layout command"
    );
    assert_eq!(
        window.read(|app| view.read(app).dock_rebuild_count),
        rebuilds + 1,
        "the rejected local resize should be restored once"
    );
    assert!(window.read(|app| {
        let condr = view.read(app);
        !condr.connection(1).unwrap().pending_layouts.any()
            && condr.dock_surfaces[&surface_key].installed.as_ref() == Some(&authoritative_layout)
    }));
    let first = window.debug_bounds(terminal_selector(panes[0])).unwrap();
    let second = window.debug_bounds(terminal_selector(panes[1])).unwrap();
    let width = first.size.width + second.size.width;
    assert!((first.size.width / width - 0.5).abs() < 0.03);
}

#[test]
fn sidebar_header_and_tree_controls_match_the_prototype() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|window, cx| _ = window.draw(cx));

    let heading_row = window
        .debug_bounds("server-heading-1-row")
        .expect("the Server heading row should render");
    let heading = window
        .debug_bounds("server-heading-1")
        .expect("the Server heading should render");
    let new_workspace = window
        .debug_bounds("new-workspace-server-1")
        .expect("New Workspace should render in the Server heading");
    assert!(
        (heading.center().y - new_workspace.center().y).abs() <= px(1.),
        "the Server name and New Workspace should share a row"
    );
    assert!(
        heading.right() <= new_workspace.left(),
        "New Workspace should sit to the right of the Server name"
    );
    // The heading is padded as a Workspace row is, so its last button lines up with the
    // rows' trailing counts.
    assert!(
        (heading_row.right() - px(4.) - new_workspace.right()).abs() <= px(1.),
        "New Workspace should align with the heading's right padding"
    );
    window
        .debug_bounds("add-server")
        .expect("Connect Remote Device should render in the sidebar header");

    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::CreateWorkspace {
                name: None,
                root_directory: empty_root(),
            });
        });
    });

    let mut tree_ids = None;
    assert!(wait_until(window, |window| {
        tree_ids = window.read(|app| {
            let session = view.read(app).active_session()?;
            let workspace = session.workspaces().first()?;
            Some((
                workspace.id(),
                workspace
                    .tabs()
                    .first()
                    .unwrap()
                    .focused_pane()
                    .unwrap()
                    .id(),
            ))
        });
        tree_ids.is_some()
    }));
    let (workspace_id, pane_id) = tree_ids.unwrap();
    window.update(|window, cx| _ = window.draw(cx));

    let workspace_toggle_selector =
        leaked_selector(format!("workspace-toggle-1-{}", workspace_id.as_u64()));
    let workspace_icon_selector =
        leaked_selector(format!("workspace-icon-1-{}", workspace_id.as_u64()));
    let workspace_label_selector =
        leaked_selector(format!("workspace-label-1-{}", workspace_id.as_u64()));
    let workspace_selector = sidebar_workspace_selector(workspace_id);
    assert!(
        window.debug_bounds(workspace_selector).is_some(),
        "a Server group should always show its Workspaces"
    );

    let empty_workspace_toggle = window
        .debug_bounds(workspace_toggle_selector)
        .expect("a Workspace without Agents should retain its disclosure control");
    let empty_workspace_icon = window.debug_bounds(workspace_icon_selector).unwrap();
    assert!(
        empty_workspace_toggle.contains(&empty_workspace_icon.center()),
        "the disclosure control shares the icon's slot and shows on hover"
    );
    window.simulate_click(empty_workspace_toggle.center(), Modifiers::default());
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));

    window.update(|window, cx| {
        let focus = view.read(cx).panels[&(1, pane_id)]
            .read(cx)
            .focus_handle
            .clone();
        focus.focus(window, cx);
    });
    let focus_before = window.update(|window, cx| window.focused(cx));
    agent_changed(
        window,
        &view,
        pane_id,
        Some(AgentSnapshot {
            session_id: None,
            kind: AgentKind::Codex,
            state: AgentState::Idle,
            detail: None,
        }),
    );
    assert_eq!(window.update(|window, cx| window.focused(cx)), focus_before);
    let agent_selector = leaked_selector(format!("agent-1-{}", pane_id.as_u64()));
    assert!(
        window.debug_bounds(agent_selector).is_some(),
        "a newly detected Agent should expand its collapsed Workspace"
    );

    let workspace_toggle = window.debug_bounds(workspace_toggle_selector).unwrap();
    let workspace_icon = window.debug_bounds(workspace_icon_selector).unwrap();
    let workspace_label = window.debug_bounds(workspace_label_selector).unwrap();
    assert!(workspace_toggle.contains(&workspace_icon.center()));
    assert!(workspace_icon.right() <= workspace_label.left());
    assert!(
        (workspace_icon.left() - empty_workspace_icon.left()).abs() <= px(1.),
        "the Workspace icon must not move when the first Agent appears"
    );

    let agent_status_selector =
        leaked_selector(format!("agent-status-1-{}-idle", pane_id.as_u64()));
    let agent_label_selector = leaked_selector(format!("agent-label-1-{}", pane_id.as_u64()));
    let agent_status = window.debug_bounds(agent_status_selector).unwrap();
    let agent_label = window.debug_bounds(agent_label_selector).unwrap();
    assert!(agent_status.right() <= agent_label.left());
    // The Pane's header and its Tab lead with the same state.
    let tab_id = window.read(|app| {
        let session = view.read(app).active_session().unwrap();
        session
            .workspaces()
            .first()
            .unwrap()
            .tabs()
            .first()
            .unwrap()
            .id()
    });
    for selector in [
        format!("terminal-pane-status-{}", pane_id.as_u64()),
        format!("tab-status-{}", tab_id.as_u64()),
    ] {
        assert!(
            window.debug_bounds(leaked_selector(selector)).is_some(),
            "an Agent's state should show on its Pane and its Tab"
        );
    }

    let selection_before = window.read(|app| {
        let condr = view.read(app);
        (
            condr.active_connection,
            condr
                .presented()
                .map(|(_, _, workspace_id, _)| workspace_id),
            condr.terminal_input.target,
        )
    });
    window.simulate_click(workspace_toggle.center(), Modifiers::default());
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.debug_bounds(workspace_selector).is_some());
    assert!(
        window.debug_bounds(agent_selector).is_none(),
        "collapsing a Workspace should hide its Agents"
    );
    assert_eq!(
        window.read(|app| {
            let condr = view.read(app);
            (
                condr.active_connection,
                condr
                    .presented()
                    .map(|(_, _, workspace_id, _)| workspace_id),
                condr.terminal_input.target,
            )
        }),
        selection_before,
        "the Workspace disclosure button must not change selection"
    );

    for state in [AgentState::Working, AgentState::Idle] {
        agent_changed(
            window,
            &view,
            pane_id,
            Some(AgentSnapshot {
                session_id: None,
                kind: AgentKind::Codex,
                state,
                detail: None,
            }),
        );
        assert!(
            window.debug_bounds(agent_selector).is_none(),
            "status changes must respect a manual collapse"
        );
    }
    // An agent that lost its record (ADR 0044) is the same process: the fold stays.
    agent_changed(
        window,
        &view,
        pane_id,
        Some(AgentSnapshot {
            session_id: None,
            kind: AgentKind::Codex,
            state: AgentState::Unknown,
            detail: None,
        }),
    );
    assert!(
        window.debug_bounds(agent_selector).is_none(),
        "a cleared record must respect a manual collapse"
    );
    // A new process, after the old one left, reopens the row.
    agent_changed(window, &view, pane_id, None);
    agent_changed(
        window,
        &view,
        pane_id,
        Some(AgentSnapshot {
            session_id: None,
            kind: AgentKind::Codex,
            state: AgentState::Unknown,
            detail: None,
        }),
    );
    assert!(window.debug_bounds(agent_selector).is_some());
}

#[test]
fn server_workspace_button_and_only_tab_close_round_trip() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);

    let add_server = window
        .debug_bounds("add-server")
        .expect("Connect Remote Device button should be rendered");
    window.simulate_click(add_server.center(), Modifiers::default());
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.debug_bounds("add-device-chooser").is_some());
    window.update(|window, cx| window.close_dialog(cx));
    window.run_until_parked();
    assert!(!window.update(|window, cx| window.has_active_dialog(cx)));

    let welcome_connect = window
        .debug_bounds("connect-remote-device")
        .expect("the welcome page should expose Connect Remote Device");
    window.simulate_click(welcome_connect.center(), Modifiers::default());
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.debug_bounds("add-device-chooser").is_some());
    window.update(|window, cx| window.close_dialog(cx));
    window.run_until_parked();
    assert!(!window.update(|window, cx| window.has_active_dialog(cx)));

    let new_workspace = window
        .debug_bounds("new-workspace-server-1")
        .expect("Local server should expose New Workspace");
    window.simulate_click(new_workspace.center(), Modifiers::default());
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    let open_project = window
        .debug_bounds("new-workspace-open-project")
        .expect("New Workspace should offer Open Project first");
    window.simulate_click(open_project.center(), Modifiers::default());
    window.run_until_parked();
    assert!(window.did_prompt_for_paths());
    window.simulate_path_prompt_response(|options| {
        assert!(!options.files);
        assert!(options.directories);
        assert!(!options.multiple);
        assert_eq!(options.prompt.as_deref(), Some("New Workspace on Local"));
        Some(vec![empty_root()])
    });

    let mut tab_id = None;
    assert!(
        wait_until(window, |window| {
            tab_id = window.read(|app| {
                view.read(app).active_session().and_then(|session| {
                    Some(session.workspaces().first()?.tabs().first().unwrap().id())
                })
            });
            tab_id.is_some()
        }),
        "server-scoped button should create a Workspace"
    );
    let tab_id = tab_id.unwrap();

    let tab = window
        .debug_bounds(tab_selector(tab_id))
        .expect("the only Tab should be rendered");
    window.simulate_mouse_down(tab.center(), MouseButton::Right, Modifiers::default());
    window.run_until_parked();
    window.update(|window, cx| {
        _ = window.draw(cx);
    });
    window.simulate_keystrokes("down enter");
    window.run_until_parked();
    assert!(window.update(|window, cx| window.has_active_dialog(cx)));
    window.update(|window, cx| window.close_dialog(cx));
    window.run_until_parked();
    // The close button moves when the Tab widens for its shell's title.
    title_every_pane(window, &view, "runner@ci-host: ~/projects/condr");
    let tab = window
        .debug_bounds(tab_selector(tab_id))
        .expect("the only Tab should be rendered");

    // Hovering the Tab reveals its close button; closing the only Tab asks first, since
    // it takes the Workspace with it.
    let close = window
        .debug_bounds(leaked_selector(format!("close-tab-{}", tab_id.as_u64())))
        .expect("the Tab row should carry a hover close button");
    assert!(
        close.right() <= tab.right() + px(2.) && close.left() >= tab.left(),
        "the close button overlays the Tab's trailing end: {close:?} vs {tab:?}"
    );
    window.simulate_mouse_move(tab.center(), MouseButton::Left, Modifiers::default());
    window.simulate_click(close.center(), Modifiers::default());
    confirm_alert_dialog(window);

    let empty = wait_until(window, |window| {
        window.read(|app| {
            view.read(app)
                .active_session()
                .is_some_and(|session| session.workspaces().is_empty())
        })
    });
    assert!(empty, "closing the only Tab should close its Workspace");
}

#[test]
fn the_sidebar_keeps_its_dragged_width_across_window_resizes() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|window, cx| _ = window.draw(cx));

    let initial = window.read(|app| view.read(app).main_view().sidebars.width);
    let sidebar = window.debug_bounds("condr-sidebar").unwrap();
    assert_eq!(sidebar.size.width, initial);

    let toggle = window
        .debug_bounds("toggle-sidebar")
        .expect("the title bar should expose the sidebar toggle");
    window.simulate_click(toggle.center(), Modifiers::default());
    window.run_until_parked();
    settle_sidebars(window, &view);
    assert_eq!(
        window.debug_bounds("condr-sidebar").unwrap().size.width,
        px(48.),
        "collapsing keeps the workspace avatar rail"
    );
    // The collapsed rail is narrower than the macOS traffic-light inset; the toggle must
    // still sit inside its title segment rather than run under the Tab strip.
    let toggle = window.debug_bounds("toggle-sidebar").unwrap();
    let segment = window.debug_bounds("title-sidebar").unwrap();
    assert!(
        toggle.left() >= segment.left() && toggle.right() <= segment.right() + px(1.),
        "the sidebar toggle overflows its title segment: {toggle:?} vs {segment:?}"
    );
    window.simulate_click(toggle.center(), Modifiers::default());
    window.run_until_parked();
    settle_sidebars(window, &view);
    assert_eq!(
        window.debug_bounds("condr-sidebar").unwrap().size.width,
        initial,
        "expanding restores the previous sidebar width"
    );

    // Drag the handle 80px to the right. It sits inside the sidebar's edge and the edge
    // follows the pointer, so the press is on the edge itself.
    let handle = window
        .debug_bounds("condr-sidebar-resize")
        .expect("the sidebar renders its resize handle");
    assert!(
        handle.size.width > px(4.),
        "a band, not a hairline: {handle:?}"
    );
    let start = point(handle.right() - px(0.5), handle.center().y);
    window.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    window.simulate_mouse_move(
        point(start.x + px(40.), start.y),
        MouseButton::Left,
        Modifiers::default(),
    );
    window.simulate_mouse_move(
        point(start.x + px(80.), start.y),
        MouseButton::Left,
        Modifiers::default(),
    );
    window.simulate_mouse_up(
        point(start.x + px(80.), start.y),
        MouseButton::Left,
        Modifiers::default(),
    );
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    let dragged = window.read(|app| view.read(app).main_view().sidebars.width);
    assert_eq!(
        dragged,
        initial + px(80.),
        "dragging the handle resizes the sidebar"
    );
    assert_eq!(
        window.debug_bounds("condr-sidebar").unwrap().size.width,
        dragged
    );

    // A much wider window must not scale the sidebar along with it.
    window.simulate_resize(size(px(1920.), px(1080.)));
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    window.update(|window, cx| _ = window.draw(cx));
    assert_eq!(
        window.debug_bounds("condr-sidebar").unwrap().size.width,
        dragged,
        "the sidebar width is absolute, not a share of the window"
    );
}

#[test]
fn the_sidebar_coffee_button_toggles_keep_awake() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|window, cx| _ = window.draw(cx));
    assert!(!window.read(|app| view.read(app).keep_awake));
    let toggle = window
        .debug_bounds("toggle-keep-awake")
        .expect("the sidebar footer shows the keep-awake toggle");
    window.simulate_click(toggle.center(), Modifiers::default());
    // A headless test box has no session bus to inhibit, so the request may fail; the
    // switch then reports the failure instead of claiming a hold that is not there.
    let held = window.read(|app| {
        let this = view.read(app);
        assert_eq!(this.keep_awake, this._keep_awake.is_some());
        assert!(
            this.keep_awake
                || this
                    .last_error
                    .as_deref()
                    .is_some_and(|e| e.contains("awake"))
        );
        this.keep_awake
    });
    if held {
        window.simulate_click(toggle.center(), Modifiers::default());
        assert!(!window.read(|app| {
            let this = view.read(app);
            this.keep_awake || this._keep_awake.is_some()
        }));
    }
}

/// The title bar's "Open in" split button: hidden without a Workspace, placed after the
/// Tab strip, failing loudly when the program is gone, and remembering the editor a
/// launch succeeded with.
#[test]
fn the_title_bar_open_in_button_launches_and_remembers_the_editor() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|window, cx| _ = window.draw(cx));
    assert!(
        window.debug_bounds("open-in").is_none(),
        "without a Workspace there is nothing to open"
    );

    assert!(
        window.debug_bounds("welcome-github").is_some()
            && window.debug_bounds("welcome-docs").is_some(),
        "the Welcome page links to the repository and the docs"
    );
    let button = window
        .debug_bounds("open-project")
        .expect("new workspace button should be rendered");
    window.simulate_click(button.center(), Modifiers::default());
    assert!(window.did_prompt_for_paths());
    let workspace_root = empty_root();
    let selected_root = workspace_root.clone();
    window.simulate_path_prompt_response(move |_| Some(vec![selected_root]));
    assert!(wait_until(window, |window| {
        window.read(|app| {
            view.read(app)
                .active_session()
                .is_some_and(|session| !session.workspaces().is_empty())
        })
    }));

    // Stand in for the machine's scan: one program that does not exist, one that exits
    // at once, so the test opens no real editor.
    let (program, args) = if cfg!(windows) {
        ("cmd.exe", vec!["/c".into(), "exit".into()])
    } else {
        ("true", Vec::new())
    };
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.open_targets = Some(vec![
                OpenTarget::new(
                    "missing",
                    "Missing",
                    OpenTargetIcon::Custom,
                    OpenCommand::Program("condr-no-such-editor".into(), Vec::new()),
                ),
                OpenTarget::new(
                    "ok",
                    "OK",
                    OpenTargetIcon::Custom,
                    OpenCommand::Program(program.into(), args),
                ),
            ]);
            cx.notify();
        });
    });
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));

    let open_in = window
        .debug_bounds("open-in")
        .expect("the title bar should show Open in once the Workspace is presented");
    let tabs = window
        .debug_bounds("workspace-tabs")
        .expect("the Tab strip should be rendered");
    assert!(
        open_in.left() >= tabs.right(),
        "Open in sits after the Tab strip: {open_in:?} vs {tabs:?}"
    );
    assert!(
        open_in.bottom() <= tabs.bottom() + px(1.),
        "Open in stays inside the title bar: {open_in:?} vs {tabs:?}"
    );

    // The primary half opens with the first target, whose program is missing.
    window.simulate_click(open_in.center(), Modifiers::default());
    assert!(
        wait_until(window, |window| {
            window.update(|window, cx| !window.notifications(cx).is_empty())
        }),
        "a failed launch should show a notification"
    );
    assert_eq!(
        window.read(|app| view.read(app).default_editor.clone()),
        None,
        "a failed launch must not become the default"
    );
    assert!(
        window.read(|app| view.read(app).opening_workspace.is_none()),
        "the notification replaces the spinner after a failed launch"
    );

    // The caret half lists every target from the one a click opens, the first; the second
    // one launches and is remembered.
    // The failure toast is still sliding in from above the title bar and would swallow
    // the click on the caret, so it goes first.
    window.update(|window, cx| window.clear_notifications(cx));
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    let control = window.debug_bounds("open-in-control").unwrap();
    window.simulate_click(
        point(control.right() - px(12.), control.center().y),
        Modifiers::default(),
    );
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    window.simulate_keystrokes("down enter");
    assert!(
        wait_until(window, |window| {
            window.read(|app| view.read(app).default_editor.as_deref() == Some("ok"))
        }),
        "a successful launch becomes the last-used editor"
    );
    // The editor's window takes a while to show up, so the button keeps spinning for a
    // moment after the spawn returned, then settles.
    assert!(
        window.read(|app| view.read(app).opening_workspace.is_some()),
        "a successful launch keeps the button loading while the editor starts"
    );
    assert!(
        wait_until(window, |window| {
            window.read(|app| view.read(app).opening_workspace.is_none())
        }),
        "the loading state ends on its own"
    );
    assert_eq!(
        window.read(|app| view
            .read(app)
            .workspace_editors
            .get(&workspace_root)
            .cloned()),
        Some("ok".to_owned()),
        "and the project's own choice"
    );
}

#[test]
fn a_blocked_agent_is_listed_under_needs_you_with_what_it_waits_for() {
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
            let session = view.read(app).active_session()?;
            let workspace = session.workspaces().first()?;
            Some(workspace.tabs().first()?.focused_pane()?.id())
        });
        pane_id.is_some()
    }));
    let pane_id = pane_id.unwrap();
    window.update(|window, cx| _ = window.draw(cx));
    assert!(
        window.debug_bounds("needs-you-heading").is_none(),
        "nothing blocked, no section"
    );

    let snapshot = |state, detail: Option<&str>| {
        Some(AgentSnapshot {
            session_id: None,
            kind: AgentKind::Claude,
            state,
            detail: detail.map(str::to_owned),
        })
    };
    agent_changed(window, &view, pane_id, snapshot(AgentState::Working, None));
    assert!(window.debug_bounds("needs-you-heading").is_none());
    agent_changed(
        window,
        &view,
        pane_id,
        snapshot(AgentState::Blocked, Some("Bash: cargo test")),
    );
    let row_selector = leaked_selector(format!("needs-you-1-{}", pane_id.as_u64()));
    let row = window
        .debug_bounds(row_selector)
        .expect("a Blocked agent should be listed under Needs you");
    let heading = window.debug_bounds("needs-you-heading").unwrap();
    assert!(
        heading.bottom() <= row.top(),
        "the row sits under its heading"
    );
    let agent_row = window
        .debug_bounds(leaked_selector(format!("agent-1-{}", pane_id.as_u64())))
        .unwrap();
    assert!(
        row.bottom() <= agent_row.top(),
        "Needs you comes before the Devices"
    );

    // Selecting another target first, so the click has something to change.
    window.update(|_, cx| {
        view.update(cx, |this, _| this.terminal_input.target = None);
    });
    window.simulate_click(row.center(), Modifiers::default());
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    assert_eq!(
        window.read(|app| view.read(app).terminal_input.target),
        Some((1, pane_id)),
        "clicking the row lands in the Pane"
    );

    agent_changed(window, &view, pane_id, snapshot(AgentState::Working, None));
    assert!(
        window.debug_bounds(row_selector).is_none()
            && window.debug_bounds("needs-you-heading").is_none(),
        "a Working agent leaves the list"
    );

    // A failed agent needs the person too, and its row says why (ADR 0044).
    agent_changed(
        window,
        &view,
        pane_id,
        snapshot(AgentState::Error, Some("Rate limited")),
    );
    assert!(
        window.debug_bounds(row_selector).is_some(),
        "an Error agent is listed under Needs you"
    );
    assert!(
        window
            .debug_bounds(leaked_selector(format!(
                "needs-you-status-1-{}",
                pane_id.as_u64()
            )))
            .is_some()
    );
    agent_changed(window, &view, pane_id, snapshot(AgentState::Done, None));
    assert!(
        window.debug_bounds(row_selector).is_none(),
        "a Done agent leaves the list"
    );
}

/// Twelve Tabs are wider than the title bar: the strip scrolls them, keeps "Open in" in
/// place, and shows the newest, active Tab rather than the first, even as each Tab widens
/// once its shell titles it.
#[test]
fn a_tab_strip_wider_than_its_slot_scrolls_and_keeps_open_in_in_place() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    // Narrow enough that a dozen Tabs outgrow the title bar.
    window.simulate_resize(size(px(900.), px(700.)));
    window.update(|window, cx| _ = window.draw(cx));
    let button = window
        .debug_bounds("open-project")
        .expect("new workspace button should be rendered");
    window.simulate_click(button.center(), Modifiers::default());
    let selected_root = empty_root();
    window.simulate_path_prompt_response(move |_| Some(vec![selected_root]));
    assert!(wait_until(window, |window| {
        window.read(|app| {
            let this = view.read(app);
            this.active_connection().is_some_and(|connection| {
                connection.session().is_some_and(|session| {
                    session.workspaces().first().is_some_and(|workspace| {
                        connection.view_workspace == Some(workspace.id())
                            && connection
                                .workspace_views
                                .get(&workspace.id())
                                .and_then(|view| view.tab)
                                == workspace.tabs().first().map(|tab| tab.id())
                    })
                })
            })
        })
    }));
    for expected in 2..=12 {
        // Each new Tab widens after the row scrolled to it, as a Windows shell's title makes
        // it do there.
        title_every_pane(
            window,
            &view,
            r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe",
        );
        let new_tab = window.debug_bounds("new-tab").expect("New Tab is rendered");
        let strip = window.debug_bounds("workspace-tabs").unwrap();
        assert!(
            strip.contains(&new_tab.center()),
            "New Tab must be visible before clicking it: {new_tab:?} in {strip:?}"
        );
        window.simulate_click(new_tab.center(), Modifiers::default());
        assert!(
            wait_until(window, |window| {
                window.read(|app| {
                    let this = view.read(app);
                    let Some(connection) = this.active_connection() else {
                        return false;
                    };
                    let Some(session) = connection.session() else {
                        return false;
                    };
                    let workspace = &session.workspaces()[0];
                    // LayoutChanged adds the Tab; LayoutApplied then selects it and
                    // scrolls its New Tab button into view. Wait for both before clicking.
                    workspace.tabs().len() == expected
                        && connection.viewed_tab_id(session, workspace.id())
                            == workspace.tabs().last().map(|tab| tab.id())
                })
            }),
            "Tab {expected} was not created"
        );
    }
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    window.update(|window, cx| _ = window.draw(cx));

    let (first_tab, last_tab) = window.read(|app| {
        let session = view.read(app).active_session().unwrap();
        let tabs = session.workspaces()[0].tabs();
        (tabs[0].id(), tabs[11].id())
    });
    let viewport = window.update(|window, _| window.viewport_size());
    let tabs = window.debug_bounds("workspace-tabs").unwrap();
    let open_in = window.debug_bounds("open-in").unwrap();
    let first = window.debug_bounds(tab_selector(first_tab)).unwrap();
    let last = window.debug_bounds(tab_selector(last_tab)).unwrap();
    assert!(
        open_in.right() <= viewport.width && open_in.left() >= tabs.right(),
        "Open in stays in the title bar after the strip: {open_in:?} vs {tabs:?} in {viewport:?}"
    );
    assert!(
        last.right() <= tabs.right() + px(1.) && last.left() >= tabs.left(),
        "the active Tab is scrolled into view: {last:?} in {tabs:?}"
    );
    assert!(
        first.left() < tabs.left(),
        "the first Tab has scrolled out on the left: {first:?} in {tabs:?}"
    );
}

#[test]
fn closing_a_pane_with_a_running_agent_asks_first() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(|cx| {
        gpui_kit::init(cx);
        super::super::super::startup::bind_keys(cx);
    });
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::CreateWorkspace {
                name: None,
                root_directory: empty_root(),
            });
        });
    });
    let mut first = None;
    assert!(wait_until(window, |window| {
        first = window.read(|app| {
            let tab = view
                .read(app)
                .active_session()?
                .workspaces()
                .first()?
                .tabs()
                .first()?;
            Some((tab.id(), tab.focused_pane()?.id()))
        });
        first.is_some()
    }));
    let (tab_id, first_pane) = first.unwrap();
    // A second Pane, so closing one does not take the Workspace (which always asks).
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::SplitPane {
                focus: true,
                pane_id: first_pane,
                direction: SplitDirection::Horizontal,
            });
        });
    });
    let pane_count = |window: &mut VisualTestContext| {
        window.read(|app| {
            view.read(app)
                .active_session()
                .and_then(|session| session.tab(tab_id))
                .map_or(0, |tab| tab.panes().len())
        })
    };
    assert!(wait_until(window, |window| pane_count(window) == 2));
    let agent_pane = window.read(|app| {
        let tab = view
            .read(app)
            .active_session()
            .unwrap()
            .tab(tab_id)
            .unwrap();
        tab.focused_pane().unwrap().id()
    });
    let close_focused = |window: &mut VisualTestContext| {
        window.update(|window, cx| view.update(cx, |this, cx| this.close_pane(window, cx)));
        window.run_until_parked();
        window.update(|window, cx| _ = window.draw(cx));
    };

    // Put in place without moving the cursor: a forged AgentChanged at the next sequence
    // would advance it past the Server's, and the close that follows would then be dropped.
    let set_agent = |window: &mut VisualTestContext, agent: Option<AgentSnapshot>| {
        window.update(|_, cx| {
            view.update(cx, |this, _| {
                this.connection_mut(1)
                    .unwrap()
                    .put_event(SessionEvent::AgentChanged {
                        pane_id: agent_pane,
                        agent,
                    })
                    .unwrap();
            })
        });
    };
    set_agent(
        window,
        Some(AgentSnapshot {
            session_id: None,
            kind: AgentKind::Codex,
            state: AgentState::Working,
            detail: None,
        }),
    );
    close_focused(window);
    assert!(
        window.update(|window, cx| window.has_active_dialog(cx)),
        "closing a Pane with a running agent must ask first"
    );
    // Cancel has the focus, so Enter is Cancel.
    press_key(window, "enter");
    assert!(!window.update(|window, cx| window.has_active_dialog(cx)));
    assert_eq!(pane_count(window), 2, "cancelling keeps the Pane");

    set_agent(window, None);
    close_focused(window);
    assert!(!window.update(|window, cx| window.has_active_dialog(cx)));
    assert!(
        wait_until(window, |window| pane_count(window) == 1),
        "a Pane without an agent closes at once"
    );
}

/// A Device's heading folds its Workspaces away from the chevron that hovering swaps in for
/// its status, or from a click on the selected Device, and the GUI state remembers the fold.
#[test]
fn a_device_folds_its_workspaces_away_and_remembers_it() {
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
    let mut workspace_id = None;
    assert!(wait_until(window, |window| {
        workspace_id = window.read(|app| {
            let session = view.read(app).active_session()?;
            session.workspaces().first().map(|workspace| workspace.id())
        });
        workspace_id.is_some()
    }));
    let row = sidebar_workspace_selector(workspace_id.unwrap());
    let fold = |window: &mut VisualTestContext| {
        window.update(|window, cx| _ = window.draw(cx));
        let chevron = window
            .debug_bounds("device-fold-1")
            .expect("the Device heading has a fold chevron");
        window.simulate_click(chevron.center(), Modifiers::default());
        window.run_until_parked();
        window.update(|window, cx| _ = window.draw(cx));
    };
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.debug_bounds(row).is_some());
    assert!(
        window.debug_bounds("device-status-1").is_some(),
        "the Device's status leads its heading"
    );

    fold(window);
    assert!(
        window.debug_bounds(row).is_none(),
        "folded, its Workspaces hide"
    );
    assert!(window.debug_bounds("device-fold-1").is_some());
    window.read(|app| {
        let state = view.read(app).collect_state();
        assert!(!state.servers.is_empty());
        assert!(state.servers.values().all(|server| server.folded));
    });

    // The Device is the selected one, so a click on its name unfolds it, as on a Workspace.
    let name = window.debug_bounds("server-heading-1").unwrap();
    window.simulate_click(name.center(), Modifiers::default());
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    assert!(
        window.debug_bounds(row).is_some(),
        "unfolded, they are back"
    );
    window.read(|app| {
        let state = view.read(app).collect_state();
        assert!(state.servers.values().all(|server| !server.folded));
    });

    // A Workspace added to the folded Device unfolds it, so the new one shows.
    fold(window);
    assert!(window.debug_bounds(row).is_none());
    let root = TestDirectory::new("fold-add");
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::CreateWorkspace {
                name: None,
                root_directory: root.0.clone(),
            });
        });
    });
    let mut added = None;
    assert!(
        wait_until(window, |window| {
            window.update(|window, cx| _ = window.draw(cx));
            added = window.read(|app| {
                let session = view.read(app).active_session()?;
                let id = session.workspaces().last()?.id();
                (Some(id) != workspace_id).then_some(id)
            });
            added.is_some_and(|id| {
                window
                    .debug_bounds(sidebar_workspace_selector(id))
                    .is_some()
            })
        }),
        "the added Workspace shows under its unfolded Device"
    );
    window.read(|app| {
        let state = view.read(app).collect_state();
        assert!(state.servers.values().all(|server| !server.folded));
    });
}

/// Each Workspace keeps its right sidebar open or shut: going to one whose sidebar differs
/// from the one shown lays its split out at its own width at once, so neither terminal is
/// resized off its share and back.
#[test]
fn switching_workspaces_leaves_split_panes_their_size_whichever_right_sidebar_is_open() {
    let _serial_guard = acquire_visual_test_lock();
    let root_a = TestDirectory::new("switch-sidebar-a");
    let root_b = TestDirectory::new("switch-sidebar-b");
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    // The sidebar lands at once, so only the switch can move a terminal.
    window.update(|_, cx| cx.set_reduce_motion(true));
    let split = |window: &mut VisualTestContext, tab: TabId, pane: PaneId| {
        window.update(|_, cx| {
            view.update(cx, |this, _| {
                this.send_layout(LayoutCommand::SplitPane {
                    focus: true,
                    pane_id: pane,
                    direction: SplitDirection::Horizontal,
                });
            });
        });
        let panes = |window: &mut VisualTestContext| {
            window.read(|app| {
                view.read(app)
                    .active_session()
                    .and_then(|session| session.tab(tab))
                    .map_or(Vec::new(), |tab| {
                        tab.panes().iter().map(|pane| pane.id()).collect::<Vec<_>>()
                    })
            })
        };
        assert!(wait_until(window, |window| panes(window).len() == 2));
        panes(window)
    };
    let (a, tab_a, pane_a) = super::dock::create_workspace(window, &view, &root_a);
    let panes_a = split(window, tab_a, pane_a);
    let (b, tab_b, pane_b) = super::dock::create_workspace(window, &view, &root_b);
    let panes_b = split(window, tab_b, pane_b);
    // What each terminal last asked the Server for, and its columns there.
    let sizes = |window: &mut VisualTestContext, panes: &[PaneId]| {
        window.read(|app| {
            let condr = view.read(app);
            panes
                .iter()
                .map(|&pane| {
                    (
                        condr.pending_sizes.get(&(1, pane)).map(|p| p.size.columns),
                        condr.terminal(1, pane).map(|t| t.view.size.columns),
                    )
                })
                .collect::<Vec<_>>()
        })
    };
    let settled = |window: &mut VisualTestContext, panes: &[PaneId]| {
        assert!(wait_until(window, |window| {
            window.update(|window, cx| _ = window.draw(cx));
            sizes(window, panes)
                .iter()
                .all(|size| matches!(size, (None, Some(columns)) if *columns > 0))
        }));
        sizes(window, panes)
    };
    let shut_b = settled(window, &panes_b);
    let select = |window: &mut VisualTestContext, workspace| {
        window.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.select_workspace(1, workspace, window, cx)
            })
        });
    };
    select(window, a);
    window.update(|_, cx| view.update(cx, |this, cx| this.toggle_right_sidebar(cx)));
    let open_a = settled(window, &panes_a);
    assert!(
        open_a[0].1 < shut_b[0].1,
        "A's open sidebar narrows its Panes"
    );

    for (workspace, panes, expected) in [(b, &panes_b, &shut_b), (a, &panes_a, &open_a)] {
        select(window, workspace);
        for _ in 0..10 {
            window.update(|window, cx| _ = window.draw(cx));
            window.run_until_parked();
            assert_eq!(
                &sizes(window, panes),
                expected,
                "no terminal is resized on the way"
            );
        }
    }
}

/// The right sidebar's header shrinks in the title bar as the sidebar shuts, in step with
/// the column below, so the two settle together; and nothing pushes the window controls
/// past the window's edge.
#[test]
fn the_right_sidebar_shuts_in_one_motion_inside_the_window() {
    let _serial_guard = acquire_visual_test_lock();
    let root = TestDirectory::new("shut-right-sidebar");
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    super::dock::create_workspace(window, &view, &root);
    window.update(|_, cx| view.update(cx, |this, cx| this.toggle_right_sidebar(cx)));
    settle_sidebars(window, &view);
    let header = window.debug_bounds("right-sidebar-header").unwrap();
    let column = window.debug_bounds("condr-right-sidebar-column").unwrap();
    // Where the title bar's content ends: the window controls begin there.
    let end = header.right();

    window.update(|_, cx| view.update(cx, |this, cx| this.toggle_right_sidebar(cx)));
    let mut frames = 0;
    while window.update(|window, cx| {
        _ = window.draw(cx);
        view.read(cx).sidebars_moving(window)
    }) {
        if let (Some(shown), Some(below)) = (
            window.debug_bounds("right-sidebar-header"),
            window.debug_bounds("condr-right-sidebar-column"),
        ) {
            frames += 1;
            assert!(
                shown.right() <= end,
                "the header {shown:?} stays left of {end:?}"
            );
            let header_open = f32::from(shown.size.width) / f32::from(header.size.width);
            let column_open = f32::from(below.size.width) / f32::from(column.size.width);
            assert!(
                (header_open - column_open).abs() < 0.02,
                "the header is {header_open} open, the column {column_open}"
            );
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    assert!(frames > 0, "the header was drawn shutting");
}

/// A split dragged and dragged back before the Server answers goes back to the Server too:
/// the drag is compared with what the Dock shows, the first drag's layout, not with the
/// Server's layout it happens to equal again, which would leave the Session at the first.
#[test]
fn a_split_dragged_back_before_the_server_answers_is_sent_back() {
    let _serial_guard = acquire_visual_test_lock();
    let workspace_root = TestDirectory::new("dock-drag-back");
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
    let mut initial = None;
    assert!(wait_until_event_driven(window, |window| {
        initial = window.read(|app| {
            let condr = view.read(app);
            let tab = condr
                .active_session()?
                .workspaces()
                .first()?
                .tabs()
                .first()?;
            let surface_key = DockSurfaceKey {
                connection_key: 1,
                tab_id: tab.id(),
            };
            condr.dock_surfaces.contains_key(&surface_key).then_some((
                tab.id(),
                tab.focused_pane().unwrap().id(),
                surface_key,
            ))
        });
        initial.is_some()
    }));
    let (tab_id, pane_id, surface_key) = initial.unwrap();
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::SplitPane {
                focus: true,
                pane_id,
                direction: SplitDirection::Horizontal,
            });
        });
    });
    assert!(wait_until(window, |window| {
        window.read(|app| {
            let condr = view.read(app);
            condr
                .active_session()
                .unwrap()
                .tab(tab_id)
                .is_some_and(|tab| {
                    tab.panes().len() == 2
                        && condr.dock_surfaces[&surface_key].installed.as_ref()
                            == Some(tab.layout().unwrap())
                })
        })
    }));
    window.update(|window, cx| _ = window.draw(cx));
    window.run_until_parked();

    // From here the Server answers nothing: both drags land before any answer could.
    let (outgoing, sent) = std::sync::mpsc::channel();
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.connection_mut(1).unwrap().capture_outgoing(outgoing);
        });
    });
    let drag = |window: &mut VisualTestContext, ratio: f32| {
        window.update(|window, cx| {
            view.update(cx, |this, cx| {
                let mut local = this.connection(1).unwrap().session().unwrap().clone();
                local.set_tab_split_ratios(tab_id, &[ratio]);
                let layout = local.tab(tab_id).unwrap().layout().unwrap().clone();
                let surface = &this.dock_surfaces[&surface_key];
                let size = surface.area.read(cx).bounds().size;
                let area = surface.area.clone();
                let dock_layout = this.build_dock_layout(1, &layout, size, cx);
                // As the person's drag: no echo counted.
                area.update(cx, |dock, cx| dock.set_center(dock_layout, window, cx));
            });
        });
        window.run_until_parked();
    };
    let sent_ratios = |sent: &std::sync::mpsc::Receiver<ClientMessage>| -> Vec<Vec<f32>> {
        sent.try_iter()
            .filter_map(|message| match message {
                ClientMessage::Call(condr_core::protocol::Call {
                    request:
                        condr_core::protocol::Request::Layout(
                            condr_core::protocol::LayoutRequest::ApplyLayout(
                                LayoutCommand::SetSplitRatios { ratios, .. },
                            ),
                        ),
                    ..
                }) => Some(ratios),
                _ => None,
            })
            .collect()
    };
    let server_ratio = window.read(|app| {
        match view
            .read(app)
            .active_session()
            .unwrap()
            .tab(tab_id)
            .unwrap()
            .layout()
        {
            Some(condr_core::PaneLayout::Split { ratio, .. }) => *ratio,
            other => panic!("{other:?}"),
        }
    });
    drag(window, 0.72);
    let first = sent_ratios(&sent);
    assert!(
        matches!(first.as_slice(), [ratios] if (ratios[0] - 0.72).abs() < 0.01),
        "{first:?}"
    );
    drag(window, server_ratio);
    let back = sent_ratios(&sent);
    assert!(
        matches!(back.as_slice(), [ratios] if (ratios[0] - server_ratio).abs() < 0.01),
        "the drag back never reached the Server: {back:?}"
    );
}

/// On a slow connection a second close, or a click on a Pane that just closed, goes out
/// before the first one's `LayoutChanged` is back. The Server refuses it, and there is
/// nothing to tell the person: what they closed is closed.
#[test]
fn closing_or_focusing_what_has_already_closed_shows_no_error() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane_id = super::terminal::focused_pane(&view, window);
    let send = |window: &mut VisualTestContext, command: LayoutCommand| {
        window.update(|_, cx| {
            view.update(cx, |this, _| {
                assert!(this.send_layout_to(1, command).is_some())
            })
        });
    };
    let shown = |window: &mut VisualTestContext| {
        window.read(|app| {
            let session = view.read(app).connection(1).unwrap().session().unwrap();
            let workspace = &session.workspaces()[0];
            let tabs: Vec<_> = workspace.tabs().iter().map(|tab| tab.id()).collect();
            let panes: Vec<_> = workspace
                .tabs()
                .iter()
                .flat_map(|tab| tab.panes())
                .collect();
            (workspace.id(), tabs, panes.len())
        })
    };
    let (workspace_id, tabs, _) = shown(window);
    send(
        window,
        LayoutCommand::SplitPane {
            focus: true,
            pane_id,
            direction: SplitDirection::Horizontal,
        },
    );
    send(
        window,
        LayoutCommand::CreateTab {
            workspace_id,
            name: None,
            cwd_from: None,
        },
    );
    assert!(wait_until(window, |window| shown(window).2 == 3));
    let tab_id = *shown(window).1.last().unwrap();
    assert_ne!(tab_id, tabs[0]);

    for command in [
        LayoutCommand::ClosePane { pane_id },
        LayoutCommand::ClosePane { pane_id },
        LayoutCommand::FocusPane { pane_id },
        LayoutCommand::CloseTab { tab_id },
        LayoutCommand::CloseTab { tab_id },
    ] {
        send(window, command);
    }
    assert!(
        wait_until(window, |window| window.read(|app| view
            .read(app)
            .connection(1)
            .unwrap()
            .targeted
            .is_empty())),
        "every request is answered"
    );
    assert_eq!(shown(window).2, 1);
    assert_eq!(window.read(|app| view.read(app).last_error.clone()), None);
}
