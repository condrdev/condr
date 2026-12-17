//! Pinning (ADR 0103): a drag across the pinned Workspaces' edge pins or unpins the one
//! dragged, and a pinned Agent heads the Agents section in a group of its own.

use super::layout::agent_changed;
use super::*;

#[test]
fn a_drag_across_the_pinned_edge_pins_and_a_pinned_agent_heads_the_section() {
    let _serial_guard = acquire_visual_test_lock();
    let directory = TestDirectory::new("pins");
    let mut session = Session::new();
    let [a, b, c] = [(); 3].map(|_| session.create_workspace(directory.0.clone()).unwrap());
    assert!(session.pin_workspace(a, true));
    let snapshot_path = directory.0.join("session.snapshot");
    std::fs::write(&snapshot_path, session.snapshot().to_bytes().unwrap()).unwrap();
    let endpoint = Endpoint::local(directory.0.join("server.sock"));
    let server = start_server_with_config(
        ServerConfig::ephemeral(endpoint.as_local_path().unwrap())
            .with_snapshot_path(snapshot_path),
    );
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr_with(&mut cx, server, endpoint);
    let order = |window: &mut VisualTestContext| {
        window.read(|app| {
            let session = view.read(app).connection(1)?.session()?;
            Some(
                session
                    .workspaces()
                    .iter()
                    .map(|w| (w.id(), w.pinned()))
                    .collect::<Vec<_>>(),
            )
        })
    };
    assert!(wait_until(window, |window| order(window)
        == Some(vec![(a, true), (b, false), (c, false)])));
    window.update(|window, cx| _ = window.draw(cx));
    let pin_mark = |window: &mut VisualTestContext, id: WorkspaceId| {
        window
            .debug_bounds(leaked_selector(format!(
                "workspace-1-{}-pinned",
                id.as_u64()
            )))
            .is_some()
    };
    assert!(
        pin_mark(window, a) && !pin_mark(window, b),
        "a pinned Workspace shows its pin"
    );

    // Let go over the bottom half of a row: after it.
    let drag = |window: &mut VisualTestContext, from: WorkspaceId, onto: WorkspaceId| {
        window.update(|window, cx| _ = window.draw(cx));
        let source = window
            .debug_bounds(sidebar_workspace_selector(from))
            .unwrap();
        let target = window
            .debug_bounds(sidebar_workspace_selector(onto))
            .unwrap();
        let to = point(target.center().x, target.bottom() - px(3.));
        window.simulate_mouse_down(source.center(), MouseButton::Left, Modifiers::default());
        window.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
        window.run_until_parked();
        window.update(|window, cx| _ = window.draw(cx));
        window.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
        window.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
        window.run_until_parked();
    };
    drag(window, c, a);
    assert!(
        wait_until(window, |window| order(window)
            == Some(vec![(a, true), (c, true), (b, false)])),
        "let go after the pinned one, it is pinned there"
    );
    drag(window, a, b);
    assert!(
        wait_until(window, |window| order(window)
            == Some(vec![(c, true), (b, false), (a, false)])),
        "let go after an unpinned one, it is unpinned there"
    );

    let pane = |window: &mut VisualTestContext, id: WorkspaceId| {
        window.read(|app| {
            let session = view.read(app).connection(1).unwrap().session().unwrap();
            session.workspace(id).unwrap().tabs()[0].panes()[0].id()
        })
    };
    let (working, pinned) = (pane(window, c), pane(window, a));
    // Pinned before the Agents arrive: the events this test injects take the Server's
    // next sequence numbers.
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout_to(
                1,
                LayoutCommand::PinPane {
                    pane_id: pinned,
                    pinned: true,
                },
            )
        });
    });
    assert!(wait_until(window, |window| window.read(|app| {
        let session = view.read(app).connection(1).unwrap().session().unwrap();
        session.pane(pinned).unwrap().pinned()
    })));
    for pane_id in [working, pinned] {
        agent_changed(
            window,
            &view,
            pane_id,
            Some(AgentSnapshot {
                session_id: None,
                kind: AgentKind::Codex,
                state: if pane_id == working {
                    AgentState::Working
                } else {
                    AgentState::Idle
                },
                detail: None,
            }),
        );
    }
    window.update(|window, cx| _ = window.draw(cx));
    window.executor().advance_clock(Duration::from_millis(500));
    window.update(|window, cx| {
        window.simulate_next_frame(cx);
        _ = window.draw(cx);
    });
    let heading = window
        .debug_bounds("agents-pinned")
        .expect("the pinned Agent heads a group of its own");
    let row = |window: &mut VisualTestContext, pane_id: PaneId| {
        window
            .debug_bounds(leaked_selector(format!(
                "agents-row-1-{}",
                pane_id.as_u64()
            )))
            .unwrap()
    };
    assert!(
        heading.bottom() <= row(window, pinned).top()
            && row(window, pinned).bottom() <= row(window, working).top(),
        "the idle pinned Agent comes before the working one"
    );
}
