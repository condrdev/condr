use super::*;
use condr_core::{TerminalProgress, TerminalProgressState};

/// Opens a Workspace on the test Server and waits until its first Pane draws.
pub(super) fn workspace_with_a_pane(
    window: &mut VisualTestContext,
    view: &Entity<Condr>,
) -> PaneId {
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
            view.read(app)
                .active_session()?
                .workspaces()
                .first()
                .and_then(|workspace| workspace.tabs().first()?.focused_pane())
                .map(|pane| pane.id())
        });
        pane_id.is_some_and(|pane_id| {
            window.debug_bounds(terminal_selector(pane_id)).is_some()
                && window.read(|app| view.read(app).terminal(1, pane_id).is_some())
        })
    }));
    pane_id.unwrap()
}

/// Hands the Client a full frame of the Pane's current view, one revision on.
pub(super) fn deliver_frame(window: &mut VisualTestContext, view: &Entity<Condr>, pane_id: PaneId) {
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            let (generation, server_id, session_id, mut terminal_view) = {
                let connection = this.connection(1).unwrap();
                (
                    connection.connect_generation,
                    connection.model.server_id().unwrap(),
                    connection.model.session_id().unwrap(),
                    connection.model.terminals()[&pane_id].view.as_ref().clone(),
                )
            };
            terminal_view.revision += 1;
            this.handle_incoming(
                1,
                generation,
                Incoming::Message(ServerMessage::TerminalFrame(TerminalFrameBatch {
                    server_id,
                    session_id,
                    panes: vec![PaneTerminalFrame {
                        pane_id,
                        frame: TerminalViewFrame::Full(terminal_view),
                    }],
                })),
                cx,
            );
        });
    });
}

pub(super) fn sidebar_renders(window: &mut VisualTestContext, view: &Entity<Condr>) -> usize {
    window.read(|app| view.read(app).sidebar_render_count.get())
}

/// ADR 0068: a terminal frame redraws its Panel and never the sidebar, which is
/// rendered again only when `Condr` itself changes.
#[test]
fn terminal_frames_leave_the_sidebar_alone() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane_id = workspace_with_a_pane(window, &view);
    // The new shell still has a title and a folder to tell.
    let _sent = capture_outgoing(window, &view);
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));

    let before = sidebar_renders(window, &view);
    for _ in 0..5 {
        deliver_frame(window, &view, pane_id);
        window.update(|window, cx| _ = window.draw(cx));
    }
    assert_eq!(
        sidebar_renders(window, &view),
        before,
        "terminal frames rebuilt the sidebar"
    );

    window.update(|_, cx| view.update(cx, |_, cx| cx.notify()));
    window.update(|window, cx| _ = window.draw(cx));
    assert_eq!(
        sidebar_renders(window, &view),
        before + 1,
        "a change to Condr renders the sidebar once"
    );
}

/// A working Agent's dot fades in the scene the window already drew: a second of it renders
/// the sidebar it sits in not once.
#[test]
fn a_working_agents_fade_renders_no_view_again() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane_id = workspace_with_a_pane(window, &view);
    super::layout::agent_changed(
        window,
        &view,
        pane_id,
        Some(AgentSnapshot {
            session_id: None,
            kind: AgentKind::Codex,
            state: AgentState::Working,
            detail: None,
        }),
    );
    // The new shell still has a title and a folder to tell.
    let _sent = capture_outgoing(window, &view);
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));

    let before = sidebar_renders(window, &view);
    for _ in 0..60 {
        window
            .executor()
            .advance_clock(Duration::from_millis(1000 / 60));
        window.run_until_parked();
        window.update(|window, cx| {
            window.simulate_next_frame(cx);
            _ = window.draw(cx);
        });
    }
    assert_eq!(
        sidebar_renders(window, &view),
        before,
        "the fade rendered the sidebar again"
    );
}

pub(super) fn panel_renders(
    window: &mut VisualTestContext,
    view: &Entity<Condr>,
    pane_id: PaneId,
) -> usize {
    window.read(|app| view.read(app).panels[&(1, pane_id)].read(app).renders)
}

/// A terminal frame renders only the Pane it belongs to: the one beside it draws from the
/// window's last frame until it or `Condr` changes.
#[test]
fn a_terminal_frame_leaves_the_pane_beside_it_alone() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let first = workspace_with_a_pane(window, &view);
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::SplitPane {
                focus: false,
                pane_id: first,
                direction: SplitDirection::Horizontal,
            });
        });
    });
    let mut second = None;
    assert!(wait_until(window, |window| {
        second = window.read(|app| {
            let session = view.read(app).active_session()?;
            let tab = session.workspaces().first()?.tabs().first()?;
            tab.panes()
                .iter()
                .map(|pane| pane.id())
                .find(|id| *id != first)
        });
        second.is_some_and(|second| {
            window.debug_bounds(terminal_selector(second)).is_some()
                && window.read(|app| view.read(app).terminal(1, second).is_some())
        })
    }));
    let second = second.unwrap();
    // The new shell still has a title and a folder to tell.
    let _sent = capture_outgoing(window, &view);
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));

    let first_before = panel_renders(window, &view, first);
    let second_before = panel_renders(window, &view, second);
    for _ in 0..5 {
        deliver_frame(window, &view, first);
        window.update(|window, cx| _ = window.draw(cx));
    }
    assert!(panel_renders(window, &view, first) > first_before);
    assert_eq!(
        panel_renders(window, &view, second),
        second_before,
        "a frame of one Pane rendered the other"
    );

    window.update(|_, cx| view.update(cx, |_, cx| cx.notify()));
    window.update(|window, cx| _ = window.draw(cx));
    assert_eq!(
        panel_renders(window, &view, second),
        second_before + 1,
        "a change to Condr renders every Pane once"
    );
}

/// Draws every frame of a second, as a display asked for them, and answers how many times
/// the Pane rendered. What the test Server still sends, such as its shell's prompt, is
/// dropped meanwhile: any of it may render the Pane once.
fn renders_over_a_second(
    window: &mut VisualTestContext,
    view: &Entity<Condr>,
    pane_id: PaneId,
) -> usize {
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            let connection = this.connection_mut(1).unwrap();
            connection.connect_generation = connection.connect_generation.wrapping_add(1);
        });
    });
    let renders = panel_renders(window, view, pane_id);
    for _ in 0..60 {
        window
            .executor()
            .advance_clock(Duration::from_millis(1000 / 60));
        window.run_until_parked();
        window.update(|window, cx| {
            window.simulate_next_frame(cx);
            _ = window.draw(cx);
        });
    }
    panel_renders(window, view, pane_id) - renders
}

/// An indeterminate progress sweeps in the scene the window already drew: a second of it
/// renders its Pane not once.
#[test]
fn an_indeterminate_progress_renders_its_pane_no_more() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane_id = workspace_with_a_pane(window, &view);
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            let connection = this.connection(1).unwrap();
            let generation = connection.connect_generation;
            let message = ServerMessage::Event {
                server_id: connection.model.server_id().unwrap(),
                session_id: connection.model.session_id().unwrap(),
                sequence: connection.model.sequence() + 1,
                event: SessionEvent::TerminalProgressChanged {
                    pane_id,
                    progress: Some(TerminalProgress {
                        state: TerminalProgressState::Indeterminate,
                        percent: None,
                    }),
                },
            };
            if this
                .handle_incoming(1, generation, Incoming::Message(message), cx)
                .notify
            {
                cx.notify();
            }
        });
    });
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    let selector = format!("terminal-progress-{}", pane_id.as_u64());
    assert!(window.debug_bounds(leaked_selector(selector)).is_some());

    assert_eq!(
        renders_over_a_second(window, &view, pane_id),
        0,
        "the sweep rendered its Pane again"
    );
}

/// A Pane's "Pasting image" spinner turns in the scene the window already drew.
#[test]
fn a_pasting_spinner_renders_its_pane_no_more() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane_id = workspace_with_a_pane(window, &view);
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.connection_mut(1)
                .unwrap()
                .pasting_images
                .insert(pane_id);
            cx.notify();
        });
    });
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    let selector = format!("terminal-pane-pasting-{}", pane_id.as_u64());
    assert!(window.debug_bounds(leaked_selector(selector)).is_some());

    assert_eq!(
        renders_over_a_second(window, &view, pane_id),
        0,
        "the spinner rendered its Pane again"
    );
}

fn right_sidebar_renders(window: &mut VisualTestContext, view: &Entity<Condr>) -> usize {
    window.read(|app| view.read(app).right_sidebar_render_count.get())
}

/// A terminal frame leaves the open right sidebar alone, as it does the left one: its
/// lists are built again only when `Condr` itself changes.
#[test]
fn terminal_frames_leave_the_right_sidebar_alone() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane_id = workspace_with_a_pane(window, &view);
    window.update(|_, cx| view.update(cx, |this, cx| this.toggle_right_sidebar(cx)));
    settle_sidebars(window, &view);
    // The new shell still has a title and a folder to tell.
    let _sent = capture_outgoing(window, &view);
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));

    let before = right_sidebar_renders(window, &view);
    assert!(before > 0, "the right sidebar is drawn");
    for _ in 0..5 {
        deliver_frame(window, &view, pane_id);
        window.update(|window, cx| _ = window.draw(cx));
    }
    assert_eq!(
        right_sidebar_renders(window, &view),
        before,
        "terminal frames rebuilt the right sidebar"
    );

    window.update(|_, cx| view.update(cx, |_, cx| cx.notify()));
    window.update(|window, cx| _ = window.draw(cx));
    assert_eq!(
        right_sidebar_renders(window, &view),
        before + 1,
        "a change to Condr renders the right sidebar once"
    );
}

fn task_card_renders(window: &mut VisualTestContext, view: &Entity<Condr>) -> usize {
    window.read(|app| view.read(app).tasks.board_render_count.get())
}

/// ADR 0068: in Tasks mode, frames of the Agent the interaction area shows redraw its
/// Panel and never the card area, which renders again once per change to `Condr`, the
/// first one after entering included.
#[test]
fn terminal_frames_leave_the_task_cards_alone() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane_id = workspace_with_a_pane(window, &view);
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            let connection = this.connection(1).unwrap();
            let message = ServerMessage::Event {
                server_id: connection.model.server_id().unwrap(),
                session_id: connection.model.session_id().unwrap(),
                sequence: connection.model.sequence() + 1,
                event: SessionEvent::AgentChanged {
                    pane_id,
                    agent: Some(AgentSnapshot {
                        session_id: None,
                        kind: AgentKind::Codex,
                        state: AgentState::Working,
                        detail: None,
                    }),
                },
            };
            let generation = connection.connect_generation;
            this.handle_incoming(1, generation, Incoming::Message(message), cx);
        });
    });
    window.update(|window, cx| view.update(cx, |this, cx| this.toggle_tasks(window, cx)));
    window.update(|window, cx| _ = window.draw(cx));

    // The first change after entering reaches the cards.
    let entered = task_card_renders(window, &view);
    window.update(|_, cx| view.update(cx, |_, cx| cx.notify()));
    window.update(|window, cx| _ = window.draw(cx));
    assert_eq!(task_card_renders(window, &view), entered + 1);

    // With the Agent's terminal open beside them, its frames leave the cards alone.
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.select_task_card(1, pane_id, true, window, cx)
        })
    });
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    let before = task_card_renders(window, &view);
    for _ in 0..5 {
        deliver_frame(window, &view, pane_id);
        window.update(|window, cx| _ = window.draw(cx));
    }
    assert_eq!(
        task_card_renders(window, &view),
        before,
        "terminal frames rebuilt the task cards"
    );
    window.update(|_, cx| view.update(cx, |_, cx| cx.notify()));
    window.update(|window, cx| _ = window.draw(cx));
    assert_eq!(task_card_renders(window, &view), before + 1);
}
