use super::*;
// Only the unix-only right-click test builds a reported motion by hand.
use crate::app::terminal_input::IMAGE_PASTE_KEY;
#[cfg(unix)]
use crate::app::terminal_input::ReportedTerminalMouseMotion;
use condr_core::DETECTED_LINK_FLAG;
use condr_core::protocol::{Answer, CopySelection, PaneRequest, Request, TerminalCopied};
#[cfg(unix)]
use condr_core::{TerminalMouseButton, TerminalMouseEvent, TerminalScroll};
#[cfg(unix)]
use gpui_kit::{KeyDownEvent, Keystroke, PlatformInput};
use gpui_kit::{Pixels, Point};

#[cfg(unix)]
#[test]
fn terminal_shift_enter_tab_backtab_and_ctrl_c_reach_the_pty() {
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

    let mut pane_id = None;
    assert!(wait_until(window, |window| {
        pane_id = window.read(|app| {
            view.read(app)
                .active_session()?
                .workspaces()
                .first()
                .map(|workspace| {
                    workspace
                        .tabs()
                        .first()
                        .unwrap()
                        .focused_pane()
                        .unwrap()
                        .id()
                })
        });
        let Some(pane_id) = pane_id else {
            return false;
        };
        let focus = window.read(|app| {
            view.read(app)
                .panels
                .get(&(1, pane_id))
                .map(|panel| panel.read(app).focus_handle.clone())
        });
        window.debug_bounds(terminal_selector(pane_id)).is_some()
            && focus.is_some_and(|focus| window.update(|window, _| focus.is_focused(window)))
    }));
    let pane_id = pane_id.unwrap();

    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.terminal_command(
                1,
                pane_id,
                TerminalCommand::Text(
                    "stty -echo -icanon -isig min 1 time 0; printf 'CONDR_TAB_%s\\n' READY; bytes=$(dd bs=1 count=6 2>/dev/null | od -An -tx1 | tr -d '[:space:]'); stty sane; printf 'CONDR_TAB_BYTES_%s\\n' \"$bytes\"\r"
                        .into(),
                ),
            );
        });
    });
    assert!(wait_until_event_driven(window, |window| {
        terminal_contains(window, &view, 1, pane_id, "CONDR_TAB_READY")
    }));
    let focus = window.read(|app| {
        view.read(app)
            .panels
            .get(&(1, pane_id))
            .map(|panel| panel.read(app).focus_handle.clone())
    });
    assert!(focus.is_some_and(|focus| window.update(|window, _| focus.is_focused(window))));

    // Dispatched by hand: the test window would type an unhandled key's text, where macOS's
    // input method turns Shift+Enter into a command GPUI drops.
    let shift_enter = window.update(|window, cx| {
        window.dispatch_event(
            PlatformInput::KeyDown(KeyDownEvent {
                keystroke: Keystroke::parse("shift-enter").unwrap(),
                is_held: false,
                prefer_character_input: false,
            }),
            cx,
        )
    });
    assert_eq!(
        shift_enter.propagate,
        cfg!(target_os = "macos"),
        "on macOS Shift+Enter goes on to the input method, so a Shift tap is not seen alone"
    );
    // Kit binds each of these in its Root: Tab to focus navigation, Ctrl+C (off macOS) to Copy.
    window.simulate_keystrokes("tab shift-tab ctrl-c");

    assert!(
        wait_until_event_driven(window, |window| {
            terminal_contains(window, &view, 1, pane_id, "CONDR_TAB_BYTES_0a091b5b5a03")
        }),
        "Shift+Enter, Tab, BackTab or Ctrl+C was handled as a GUI action instead of terminal input"
    );
}

#[cfg(unix)]
#[test]
fn terminal_pageup_reaches_the_pty_while_shift_pageup_scrolls_history() {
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
            view.read(app)
                .active_session()?
                .workspaces()
                .first()
                .map(|workspace| {
                    workspace
                        .tabs()
                        .first()
                        .unwrap()
                        .focused_pane()
                        .unwrap()
                        .id()
                })
        });
        let Some(pane_id) = pane_id else {
            return false;
        };
        let focus = window.read(|app| {
            view.read(app)
                .panels
                .get(&(1, pane_id))
                .map(|panel| panel.read(app).focus_handle.clone())
        });
        window.debug_bounds(terminal_selector(pane_id)).is_some()
            && focus.is_some_and(|focus| window.update(|window, _| focus.is_focused(window)))
    }));
    let pane_id = pane_id.unwrap();

    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.terminal_command(
                1,
                pane_id,
                TerminalCommand::Text(
                    "i=0; while [ $i -lt 80 ]; do printf 'CONDR_SCROLL_%03d\\n' \"$i\"; i=$((i+1)); done; stty -echo -icanon min 1 time 0; printf 'CONDR_PAGEUP_READY\\n'; bytes=$(dd bs=1 count=4 2>/dev/null | od -An -tx1 | tr -d '[:space:]'); stty sane; printf 'CONDR_PAGEUP_BYTES_%s\\n' \"$bytes\"\r"
                        .into(),
                ),
            );
        });
    });
    assert!(wait_until_event_driven(window, |window| {
        terminal_contains(window, &view, 1, pane_id, "CONDR_PAGEUP_READY")
    }));

    window.simulate_keystrokes("pageup");
    assert!(wait_until_event_driven(window, |window| {
        terminal_contains(window, &view, 1, pane_id, "CONDR_PAGEUP_BYTES_1b5b357e")
    }));

    window.simulate_keystrokes("shift-pageup");
    assert!(wait_until_event_driven(window, |window| {
        window.read(|app| {
            view.read(app)
                .terminal(1, pane_id)
                .is_some_and(|terminal| terminal.view.display_offset > 0)
        })
    }));
}

/// ADR 0077: off the bottom the scrollbar stays, and dragging its thumb asks the Server
/// for a row, which moves the viewport every Client shares.
#[cfg(unix)]
#[test]
fn dragging_the_scrollbar_moves_the_viewport_through_history() {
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
            let tab = session.workspaces().first()?.tabs().first()?;
            Some(tab.focused_pane()?.id())
        });
        pane_id.is_some_and(|pane_id| {
            window.debug_bounds(terminal_selector(pane_id)).is_some()
                && window.read(|app| view.read(app).terminal(1, pane_id).is_some())
        })
    }));
    let pane_id = pane_id.unwrap();
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.terminal_command(
                1,
                pane_id,
                TerminalCommand::Text(
                    "i=0; while [ $i -lt 300 ]; do echo CONDR_LINE_$i; i=$((i+1)); done\r".into(),
                ),
            );
        });
    });
    let history_rows = |window: &mut VisualTestContext| {
        window.read(|app| {
            let view = &view.read(app).terminal(1, pane_id).unwrap().view;
            (view.history_rows, view.display_offset)
        })
    };
    assert!(wait_until_event_driven(window, |window| {
        terminal_contains(window, &view, 1, pane_id, "CONDR_LINE_299")
            && history_rows(window).0 >= 200
    }));

    // At the bottom there is no bar until the pointer reaches the Pane's edge.
    let bar = Box::leak(format!("terminal-scrollbar-{}", pane_id.as_u64()).into_boxed_str());
    let pane = window.debug_bounds(terminal_selector(pane_id)).unwrap();
    let pointer_at = |window: &mut VisualTestContext, position| {
        window.simulate_mouse_move(position, None, Modifiers::default());
        window.update(|window, cx| _ = window.draw(cx));
        window.debug_bounds(bar).is_some()
    };
    assert!(!pointer_at(window, pane.center()), "no bar at the bottom");
    assert!(
        pointer_at(window, point(pane.right() - px(4.), pane.center().y)),
        "the edge under the pointer shows it"
    );
    assert!(
        !pointer_at(window, pane.center()),
        "and it goes with the pointer"
    );

    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.terminal_command(1, pane_id, TerminalCommand::Scroll(TerminalScroll::Top));
        });
    });
    let (history, _) = history_rows(window);
    assert!(wait_until_event_driven(window, |window| {
        history_rows(window).1 == history
    }));
    window.update(|window, cx| _ = window.draw(cx));
    assert!(
        window.debug_bounds(bar).is_some(),
        "off the bottom it stays"
    );

    // The thumb sits at the top of the track, at the Pane's right edge.
    let pane = window.debug_bounds(terminal_selector(pane_id)).unwrap();
    let grab = point(pane.right() - px(7.), pane.top() + px(30.));
    let drop = point(grab.x, pane.top() + pane.size.height * 0.6);
    window.simulate_mouse_move(grab, None, Modifiers::default());
    window.update(|window, cx| _ = window.draw(cx));
    window.simulate_mouse_down(grab, MouseButton::Left, Modifiers::default());
    window.simulate_mouse_move(drop, MouseButton::Left, Modifiers::default());
    window.update(|window, cx| _ = window.draw(cx));
    window.simulate_mouse_up(drop, MouseButton::Left, Modifiers::default());
    assert!(wait_until_event_driven(window, |window| {
        let (history, offset) = history_rows(window);
        offset > 0 && offset < history
    }));
    assert!(
        window.read(|app| view.read(app).terminal_input.selection.is_none()),
        "the drag went to the scrollbar, not to a selection"
    );
}

/// ADR 0077: `find` opens a bar over the Pane without resizing it, the needle typed there
/// searches the Pane's history on the Server, Enter steps to a match and scrolls to it,
/// and Escape ends the search and gives the keyboard back to the terminal.
#[cfg(unix)]
#[test]
fn find_searches_the_panes_history_from_a_bar_over_it() {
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
    let mut pane_id = None;
    assert!(wait_until(window, |window| {
        pane_id = window.read(|app| {
            let session = view.read(app).active_session()?;
            let tab = session.workspaces().first()?.tabs().first()?;
            Some(tab.focused_pane()?.id())
        });
        let Some(pane_id) = pane_id else {
            return false;
        };
        let focus = window.read(|app| {
            view.read(app)
                .panels
                .get(&(1, pane_id))
                .map(|panel| panel.read(app).focus_handle.clone())
        });
        window.read(|app| view.read(app).terminal(1, pane_id).is_some())
            && focus.is_some_and(|focus| window.update(|window, _| focus.is_focused(window)))
    }));
    let pane_id = pane_id.unwrap();
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.terminal_command(
                1,
                pane_id,
                // `read` holds the shell: its next prompt would add cells to shape whenever
                // it happened to land, before the count below or after it.
                TerminalCommand::Text(
                    "printf 'FOUND_%s\\n' ME; i=0; while [ $i -lt 200 ]; do echo CONDR_ROW_$i; i=$((i+1)); done; read _\r"
                        .into(),
                ),
            );
        });
    });
    assert!(wait_until_event_driven(window, |window| {
        terminal_contains(window, &view, 1, pane_id, "CONDR_ROW_199")
    }));
    let terminal_view = |window: &mut VisualTestContext| {
        window.read(|app| view.read(app).terminal(1, pane_id).unwrap().view.clone())
    };
    let size = terminal_view(window).size;
    let terminal_focused = |window: &mut VisualTestContext| {
        let focus = window.read(|app| {
            view.read(app).panels[&(1, pane_id)]
                .read(app)
                .focus_handle
                .clone()
        });
        window.update(|window, _| focus.is_focused(window))
    };

    let render_cache = window.read(|app| {
        view.read(app).panels[&(1, pane_id)]
            .read(app)
            .render_cache
            .clone()
    });
    window.update(|window, cx| _ = window.draw(cx));
    let shaped = render_cache.borrow().shaped_cells();

    window.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-f"
    } else {
        "ctrl-shift-f"
    });
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    let bar = Box::leak(format!("terminal-find-{}", pane_id.as_u64()).into_boxed_str());
    assert!(
        window.debug_bounds(bar).is_some(),
        "the find shortcut opens the bar"
    );
    assert!(
        !terminal_focused(window),
        "the keyboard is in the bar's field"
    );

    window.simulate_input("found_me");
    // Only the output matches: the command line printed `FOUND_%s`.
    assert!(wait_until_event_driven(window, |window| {
        let search = terminal_view(window).search.clone();
        search.needle == "found_me" && search.complete && search.total == 1
    }));
    assert_eq!(
        terminal_view(window).display_offset,
        0,
        "typing does not scroll"
    );
    window.update(|window, cx| _ = window.draw(cx));
    assert_eq!(
        render_cache.borrow().shaped_cells(),
        shaped,
        "frames that only highlight matches reuse the shaped cells"
    );

    window.simulate_keystrokes("enter");
    assert!(wait_until_event_driven(window, |window| {
        let view = terminal_view(window);
        view.search.selected == Some(0)
            && view.display_offset > 0
            && view.search.selected_match.is_some()
    }));

    window.simulate_keystrokes("escape");
    assert!(wait_until_event_driven(window, |window| {
        !terminal_view(window).search.is_active()
    }));
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.debug_bounds(bar).is_none(), "Escape closes the bar");
    assert!(terminal_focused(window), "and gives the keyboard back");
    assert_eq!(
        terminal_view(window).size,
        size,
        "the bar never resized the Pane"
    );

    // The Pane menu's first item opens it too.
    let menu = window
        .debug_bounds(Box::leak(
            format!("terminal-pane-menu-{}", pane_id.as_u64()).into_boxed_str(),
        ))
        .unwrap();
    window.simulate_mouse_down(menu.center(), MouseButton::Left, Modifiers::default());
    window.simulate_mouse_up(menu.center(), MouseButton::Left, Modifiers::default());
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    window.simulate_keystrokes("down enter");
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    assert!(
        window.debug_bounds(bar).is_some(),
        "Find from the Pane menu"
    );
    assert!(!terminal_focused(window));
}

#[test]
fn terminal_drag_selection_updates_locally() {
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
            view.read(app)
                .active_session()?
                .workspaces()
                .first()
                .map(|workspace| {
                    workspace
                        .tabs()
                        .first()
                        .unwrap()
                        .focused_pane()
                        .unwrap()
                        .id()
                })
        });
        pane_id.is_some_and(|pane_id| {
            // The terminal view arrives with its first frame, after the structure.
            window.debug_bounds(terminal_selector(pane_id)).is_some()
                && window.read(|app| view.read(app).terminal(1, pane_id).is_some())
        })
    }));
    let pane_id = pane_id.unwrap();
    let render_cache = window.read(|app| {
        view.read(app)
            .panels
            .get(&(1, pane_id))
            .unwrap()
            .read(app)
            .render_cache
            .clone()
    });
    let mut last_revision = None;
    let mut stable_since = Instant::now();
    assert!(wait_until(window, |window| {
        window.update(|window, cx| _ = window.draw(cx));
        let (revision, resize_pending) = window.read(|app| {
            let condr = view.read(app);
            (
                condr.terminal(1, pane_id).unwrap().view.revision,
                condr.pending_sizes.contains_key(&(1, pane_id)),
            )
        });
        if last_revision != Some(revision) {
            last_revision = Some(revision);
            stable_since = Instant::now();
        }
        !resize_pending
            && render_cache.borrow().shaped_cells() > 0
            && stable_since.elapsed() >= Duration::from_millis(50)
    }));
    let shaped_before_drag = render_cache.borrow().shaped_cells();
    let terminal = window.debug_bounds(terminal_selector(pane_id)).unwrap();
    let start = point(
        terminal.left() + terminal.size.width * 0.25,
        terminal.top() + terminal.size.height * 0.35,
    );
    let end = point(
        terminal.left() + terminal.size.width * 0.75,
        terminal.top() + terminal.size.height * 0.65,
    );

    window.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    window.simulate_mouse_move(end, MouseButton::Left, Modifiers::default());
    // Every Server event re-syncs terminal focus, and this window never activated, as a
    // window whose activating click is still in flight has not: neither ends the drag.
    window.update(|window, cx| view.update(cx, |this, cx| this.sync_terminal_focus(window, cx)));
    let dragging = window.read(|app| view.read(app).terminal_input.selection.unwrap());
    assert!(dragging.dragging);
    assert_eq!((dragging.connection_key, dragging.pane_id), (1, pane_id));
    assert_ne!(dragging.range.start, dragging.range.end);
    window.update(|window, cx| _ = window.draw(cx));
    assert_eq!(
        render_cache.borrow().shaped_cells(),
        shaped_before_drag,
        "selection-only frames must reuse shaped terminal cells"
    );

    window.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    // The finished drag goes to the Server (ADR 0008); the local copy stands in until the
    // Server's frame carries it, and the effective selection covers the same cells.
    let columns = window.read(|app| {
        view.read(app)
            .terminal(1, pane_id)
            .unwrap()
            .view
            .size
            .columns
    });
    let dragged_cells = dragging.range.selected_cell_range(columns);
    assert!(dragged_cells.is_some());
    assert!(wait_until_event_driven(window, |window| {
        window.read(|app| {
            let condr = view.read(app);
            condr.terminal(1, pane_id).unwrap().view.selection.is_some()
                && condr
                    .selection_for(1, pane_id)
                    .and_then(|selection| selection.selected_cell_range(columns))
                    == dragged_cells
        })
    }));
    assert!(
        window.read(|app| view.read(app).terminal_input.selection.is_none()),
        "the local bridge is released once the Server's frame carries the selection"
    );

    // Keyboard input clears the selection, as Alacritty's frontend does.
    let revision = window.read(|app| view.read(app).terminal(1, pane_id).unwrap().view.revision);
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.terminal_command(
                1,
                pane_id,
                TerminalCommand::Text("printf 'CONDR_SELECTION_OUTPUT\\n'\r".into()),
            );
        });
    });
    assert!(wait_until_event_driven(window, |window| {
        window.read(|app| {
            view.read(app)
                .terminal(1, pane_id)
                .is_some_and(|terminal| terminal.view.revision > revision)
        })
    }));
    assert!(wait_until_event_driven(window, |window| {
        window.read(|app| view.read(app).selection_for(1, pane_id).is_none())
    }));

    // Losing activation mid-drag ends it: the button release goes to another window.
    window.update(|window, _| window.activate_window());
    window.run_until_parked();
    window.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    window.simulate_mouse_move(end, MouseButton::Left, Modifiers::default());
    window.deactivate_window();
    assert!(
        window.read(|app| !view.read(app).is_selecting(1, pane_id)),
        "a drag outlived its window's activation"
    );
}

#[test]
fn scrollback_selection_tracks_authoritative_view_offset_for_copy() {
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
            view.read(app)
                .active_session()?
                .workspaces()
                .first()
                .map(|workspace| {
                    workspace
                        .tabs()
                        .first()
                        .unwrap()
                        .focused_pane()
                        .unwrap()
                        .id()
                })
        });
        pane_id.is_some_and(|pane_id| {
            window.read(|app| {
                view.read(app)
                    .connection(1)
                    .unwrap()
                    .model
                    .terminals()
                    .contains_key(&pane_id)
            })
        })
    }));
    let pane_id = pane_id.unwrap();
    let (outgoing, outgoing_rx) = std::sync::mpsc::channel();

    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            let range = TerminalSelection {
                start: TerminalPosition {
                    row: 1,
                    column: 1,
                    side: TerminalSide::Left,
                },
                end: TerminalPosition {
                    row: 1,
                    column: 3,
                    side: TerminalSide::Right,
                },
                display_offset: 3,
            };
            this.terminal_input.selection = Some(LocalTerminalSelection {
                connection_key: 1,
                pane_id,
                range,
                dragging: false,
                committed: false,
            });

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
            terminal_view.display_offset = 7;
            this.connection_mut(1).unwrap().capture_outgoing(outgoing);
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

            let updated = this.terminal_input.selection.unwrap().range;
            assert_eq!((updated.start, updated.end), (range.start, range.end));
            assert_eq!(updated.display_offset, 7);
            assert!(this.copy_terminal_selection(1, pane_id, cx));
            assert!(this.terminal_input.selection.is_none());
        });
    });

    let ClientMessage::Call(call) = outgoing_rx.recv().unwrap() else {
        panic!("a copy is a Call");
    };
    assert!(matches!(
        &call.request,
        Request::Pane(PaneRequest::CopySelection(copy))
            if copy.pane_id == pane_id
                && copy.selection.is_some_and(|selection| selection.display_offset == 7)
    ));

    // Its answer's text goes to the clipboard; nothing selected leaves the clipboard alone.
    for text in [Some("copied"), None] {
        let answer = Answer::CopySelection {
            id: call.id,
            request: CopySelection {
                pane_id,
                selection: None,
            },
            outcome: Ok(TerminalCopied {
                pane_id,
                text: text.map(Into::into),
            }),
        };
        window.update(|_, cx| {
            view.update(cx, |this, cx| {
                let generation = this.connection(1).unwrap().connect_generation;
                this.handle_incoming(1, generation, Incoming::Answer(answer), cx);
            });
        });
        window.run_until_parked();
        assert_eq!(
            window.read_from_clipboard().and_then(|item| item.text()),
            Some("copied".into())
        );
    }
}

#[cfg(unix)]
#[test]
fn terminal_right_click_reports_to_the_pty_and_shift_left_drag_selects_locally() {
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
            view.read(app)
                .active_session()?
                .workspaces()
                .first()
                .map(|workspace| {
                    workspace
                        .tabs()
                        .first()
                        .unwrap()
                        .focused_pane()
                        .unwrap()
                        .id()
                })
        });
        pane_id.is_some_and(|pane_id| {
            // The terminal view arrives with its first frame, after the structure.
            window.debug_bounds(terminal_selector(pane_id)).is_some()
                && window.read(|app| view.read(app).terminal(1, pane_id).is_some())
        })
    }));
    let pane_id = pane_id.unwrap();
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            // Only the output can contain the full marker, and it follows both modes.
            // Waiting for Drag alone can still observe the VT before SGR is enabled.
            this.terminal_command(
                1,
                pane_id,
                TerminalCommand::Text(
                    "stty raw -echo; printf '\\033[?1002h\\033[?1006hCONDR_MOUSE_%s\\r\\n' READY; bytes=$(dd bs=1 count=18 2>/dev/null | od -An -tx1 | tr -d ' \\n'); stty sane; printf '\\r\\nCONDR_MOUSE_BYTES_%s\\r\\n' \"$bytes\"\r"
                        .into(),
                ),
            );
        });
    });
    assert!(wait_until_event_driven(window, |window| {
        terminal_contains(window, &view, 1, pane_id, "CONDR_MOUSE_READY")
            && window.read(|app| {
                view.read(app).terminal(1, pane_id).is_some_and(|terminal| {
                    terminal.view.mouse_tracking == TerminalMouseTracking::Drag
                })
            })
    }));
    window.update(|window, cx| _ = window.draw(cx));

    let geometry = window.read(|app| {
        view.read(app)
            .terminal_geometry
            .get(&(1, pane_id))
            .copied()
            .unwrap()
    });
    let click = point(
        geometry.bounds.left() + geometry.cell_size.width * 2.5,
        geometry.bounds.top() + geometry.cell_size.height * 2.5,
    );
    window.simulate_mouse_down(click, MouseButton::Right, Modifiers::default());
    window.simulate_mouse_up(click, MouseButton::Right, Modifiers::default());
    assert!(
        wait_until_event_driven(window, |window| {
            terminal_contains(
                window,
                &view,
                1,
                pane_id,
                "CONDR_MOUSE_BYTES_1b5b3c323b333b334d1b5b3c323b333b336d",
            )
        }),
        "expected the SGR right-click bytes; terminal contents: {:?}",
        window.read(|app| {
            view.read(app).terminal(1, pane_id).map(|terminal| {
                terminal
                    .view
                    .cells
                    .iter()
                    .map(|cell| cell.text.as_str())
                    .collect::<String>()
            })
        })
    );
    assert!(window.read(|app| view.read(app).terminal_input.selection.is_none()));

    let end = point(
        click.x + geometry.cell_size.width * 4.,
        click.y + geometry.cell_size.height,
    );
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    window.simulate_mouse_down(click, MouseButton::Left, shift);
    window.simulate_mouse_move(end, MouseButton::Left, shift);
    window.simulate_mouse_up(end, MouseButton::Left, shift);
    let selection = window.read(|app| {
        view.read(app)
            .selection_for(1, pane_id)
            .expect("selection should be available after a drag")
    });
    assert_ne!(selection.start, selection.end);
    assert!(window.read(|app| !view.read(app).is_selecting(1, pane_id)));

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
            this.terminal_input.mouse_motion = Some(ReportedTerminalMouseMotion {
                connection_key: 1,
                pane_id,
                mouse_tracking: terminal_view.mouse_tracking,
                event: TerminalMouseEvent::Motion {
                    button: Some(TerminalMouseButton::Left),
                    position: TerminalMousePosition { row: 0, column: 0 },
                    modifiers: Default::default(),
                },
            });
            terminal_view.revision += 1;
            terminal_view.mouse_tracking = TerminalMouseTracking::None;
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
            assert!(this.terminal_input.mouse_motion.is_none());
        });
    });
}

#[test]
fn terminal_double_click_and_clipboard_shortcut_copy_a_word() {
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
            view.read(app)
                .active_session()?
                .workspaces()
                .first()
                .map(|workspace| {
                    workspace
                        .tabs()
                        .first()
                        .unwrap()
                        .focused_pane()
                        .unwrap()
                        .id()
                })
        });
        pane_id.is_some_and(|pane_id| {
            // The terminal view arrives with its first frame, after the structure.
            window.debug_bounds(terminal_selector(pane_id)).is_some()
                && window.read(|app| view.read(app).terminal(1, pane_id).is_some())
        })
    }));
    let pane_id = pane_id.unwrap();

    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.terminal_command(
                1,
                pane_id,
                TerminalCommand::Text("echo CONDR_COPY_WORD\r".into()),
            );
        });
    });

    let word = "CONDR_COPY_WORD";
    let row = wait_for_output(&view, window, pane_id, word);
    let click = point_in_row(&view, window, pane_id, row, 0.5);
    double_click(window, click);

    assert!(!window.read(|app| view.read(app).is_selecting(1, pane_id)));
    // The Server expands the word and the next frame carries it back.
    let word_end = u16::try_from(word.len()).unwrap() - 1;
    assert!(wait_until_event_driven(window, |window| {
        window.read(|app| {
            view.read(app)
                .selection_for(1, pane_id)
                .is_some_and(|selection| {
                    (selection.start.row, selection.start.column) == (row, 0)
                        && (selection.end.row, selection.end.column) == (row, word_end)
                })
        })
    }));

    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.connection_mut(1)
                .unwrap()
                .model
                .force_stream(false, true);
        });
    });
    // Windows copies a selection with plain Ctrl+C, which Kit's Root also binds.
    let copy_shortcut = if cfg!(target_os = "macos") {
        "cmd-c"
    } else if cfg!(windows) {
        "ctrl-c"
    } else {
        "ctrl-shift-c"
    };
    window.simulate_keystrokes(copy_shortcut);
    assert!(
        window.read(|app| view.read(app).selection_for(1, pane_id).is_some()),
        "a rejected Copy must preserve the selection"
    );
    assert!(
        window.update(|window, cx| window.notifications(cx).is_empty()),
        "a rejected Copy must not claim to have copied"
    );
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.connection_mut(1)
                .unwrap()
                .model
                .force_stream(true, false);
        });
    });
    window.simulate_keystrokes(copy_shortcut);
    assert!(wait_until_event_driven(window, |window| {
        window
            .read_from_clipboard()
            .and_then(|item| item.text())
            .is_some_and(|text| text == word)
    }));
    assert!(
        wait_until_event_driven(window, |window| {
            window.update(|window, cx| !window.notifications(cx).is_empty())
        }),
        "a copy that reached the clipboard says so"
    );
    // A successful copy ends the selection, the Server-tracked one included.
    assert!(wait_until_event_driven(window, |window| {
        window.read(|app| view.read(app).selection_for(1, pane_id).is_none())
    }));
}

/// Waits for `pane_id` to print `text` at the start of a row, which the typed command never
/// is, and returns the row.
fn wait_for_output(
    view: &Entity<Condr>,
    window: &mut VisualTestContext,
    pane_id: PaneId,
    text: &str,
) -> u16 {
    let mut found = None;
    assert!(wait_until_event_driven(window, |window| {
        found = window.read(|app| {
            let terminal = &view.read(app).terminal(1, pane_id)?.view;
            (0..terminal.size.rows).find(|row| {
                (0..).zip(text.chars()).all(|(column, expected)| {
                    terminal
                        .cell(*row, column)
                        .and_then(|cell| cell.text.chars().next())
                        == Some(expected)
                })
            })
        });
        found.is_some()
    }));
    found.unwrap()
}

/// The point halfway down `row` and `columns` cells from its left edge.
fn point_in_row(
    view: &Entity<Condr>,
    window: &mut VisualTestContext,
    pane_id: PaneId,
    row: u16,
    columns: f32,
) -> Point<Pixels> {
    let geometry = window.read(|app| view.read(app).terminal_geometry[&(1, pane_id)]);
    point(
        geometry.bounds.left() + geometry.cell_size.width * columns,
        geometry.bounds.top() + geometry.cell_size.height * (f32::from(row) + 0.5),
    )
}

pub(super) fn double_click(window: &mut VisualTestContext, position: Point<Pixels>) {
    window.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position,
        modifiers: Modifiers::default(),
        click_count: 2,
        first_mouse: false,
    });
    window.simulate_event(MouseUpEvent {
        button: MouseButton::Left,
        position,
        modifiers: Modifiers::default(),
        click_count: 2,
    });
}

#[test]
fn copy_on_select_copies_what_was_selected_and_leaves_it_selected() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane_id = focused_pane(&view, window);
    let word = "CONDR_COPY_ON_SELECT";
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.terminal_command(1, pane_id, TerminalCommand::Text(format!("echo {word}\r")));
        });
    });
    let row = wait_for_output(&view, window, pane_id, word);
    // A quarter into a cell takes it whole; its middle is where the two halves meet.
    let start = point_in_row(&view, window, pane_id, row, 0.25);
    let clipboard = |window: &mut VisualTestContext| {
        window
            .read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap_or_default()
    };
    let selected =
        |window: &VisualTestContext| window.read(|app| view.read(app).selection_for(1, pane_id));
    let copying = |window: &VisualTestContext| {
        window.read(|app| {
            !view
                .read(app)
                .connection(1)
                .unwrap()
                .quiet_copies
                .is_empty()
        })
    };
    let drag = |window: &mut VisualTestContext, from: Point<Pixels>, to: Point<Pixels>| {
        window.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        window.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
        window.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    };

    window.write_to_clipboard(ClipboardItem::new_string("before".into()));
    double_click(window, start);
    // A copy is either still on its way or on the clipboard.
    assert!(!copying(window), "it is off by default");
    assert_eq!(clipboard(window), "before");

    window.update(|_, cx| view.update(cx, |this, cx| this.set_copy_on_select(true, cx)));
    double_click(window, start);
    assert!(wait_until_event_driven(window, |window| clipboard(window) == word));

    let last = point_in_row(&view, window, pane_id, row, 4.75);
    drag(window, start, last);
    assert!(wait_until_event_driven(window, |window| clipboard(window) == "CONDR"));
    assert!(
        selected(window).is_some(),
        "the selection shows what was copied"
    );
    assert!(
        window.update(|window, cx| window.notifications(cx).is_empty()),
        "nobody asked for this copy, so it says nothing"
    );

    // Blanks and a plain click copy nothing.
    let [blank, blank_end] =
        [30.25, 35.75].map(|columns| point_in_row(&view, window, pane_id, row, columns));
    drag(window, blank, blank_end);
    assert!(wait_until_event_driven(window, |window| !copying(window)));
    assert_eq!(clipboard(window), "CONDR");
    drag(window, start, start);
    assert!(!copying(window));
    assert_eq!(clipboard(window), "CONDR");

    // A copy the person asks for still says so and ends the selection.
    double_click(window, start);
    assert!(wait_until_event_driven(window, |window| {
        // The Server's frame has the whole word; until it comes only the clicked cell is.
        clipboard(window) == word
            && selected(window).is_some_and(|selection| selection.start != selection.end)
    }));
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            assert!(this.copy_terminal_selection(1, pane_id, cx));
        });
    });
    assert!(wait_until_event_driven(window, |window| {
        window.update(|window, cx| !window.notifications(cx).is_empty())
    }));
    assert!(wait_until_event_driven(window, |window| selected(window).is_none()));
}

#[test]
fn a_program_copying_says_so_and_clearing_the_clipboard_does_not() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane_id = crate::app::tests::pane_id();
    let osc52 = |text: &str, window: &mut VisualTestContext| {
        window.update(|_, cx| {
            view.update(cx, |this, cx| {
                let generation = this.connection(1).unwrap().connect_generation;
                this.handle_incoming(
                    1,
                    generation,
                    Incoming::Message(ServerMessage::TerminalClipboard {
                        pane_id,
                        text: text.into(),
                    }),
                    cx,
                );
            });
        });
        window.run_until_parked();
    };
    let notes =
        |window: &mut VisualTestContext| window.update(|window, cx| window.notifications(cx).len());

    window.write_to_clipboard(ClipboardItem::new_string("before".into()));
    osc52("", window);
    assert_ne!(
        window.read_from_clipboard().and_then(|item| item.text()),
        Some("before".into()),
        "a clear still reaches the clipboard"
    );
    assert_eq!(notes(window), 0, "a clear is not a copy");

    osc52("from a program", window);
    assert_eq!(
        window.read_from_clipboard().and_then(|item| item.text()),
        Some("from a program".into())
    );
    assert_eq!(notes(window), 1);
    osc52("again", window);
    assert_eq!(notes(window), 1, "repeated copies replace one note");
}

#[cfg(unix)]
#[test]
fn a_programs_progress_shows_along_the_top_of_its_pane_until_it_removes_it() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane_id = focused_pane(&view, window);
    let selector = leaked_selector(format!("terminal-progress-{}", pane_id.as_u64()));
    let run = |command: &str, window: &mut VisualTestContext| {
        window.update(|_, cx| {
            view.update(cx, |this, _| {
                this.terminal_command(1, pane_id, TerminalCommand::Text(command.into()));
            });
        });
    };
    assert!(window.debug_bounds(selector).is_none());

    run("printf '\\033]9;4;1;50\\007'\r", window);
    assert!(wait_until_event_driven(window, |window| {
        window.debug_bounds(selector).is_some()
    }));
    let bar = window.debug_bounds(selector).unwrap();
    let terminal = window.debug_bounds(terminal_selector(pane_id)).unwrap();
    assert!(bar.size.height <= px(2.), "a hairline: {bar:?}");
    assert!(
        bar.origin.y <= terminal.origin.y,
        "above the grid: {bar:?} {terminal:?}"
    );

    run("printf '\\033]9;4;0\\007'\r", window);
    assert!(wait_until_event_driven(window, |window| {
        window.debug_bounds(selector).is_none()
    }));
}

#[test]
fn terminal_clipboard_shortcuts_paste_through_tcp_server() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (server, endpoint) = start_tcp_server();
    let (view, window, _server) = connected_condr_with(&mut cx, server, endpoint);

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
                .map(|workspace| {
                    workspace
                        .tabs()
                        .first()
                        .unwrap()
                        .focused_pane()
                        .unwrap()
                        .id()
                })
        });
        let Some(pane_id) = pane_id else {
            return false;
        };
        let (terminal_ready, focus) = window.read(|app| {
            let condr = view.read(app);
            (
                condr.connection(1).is_some_and(|connection| {
                    connection.model.terminals().contains_key(&pane_id)
                        && !connection.model.exited().contains(&pane_id)
                }),
                condr
                    .panels
                    .get(&(1, pane_id))
                    .map(|panel| panel.read(app).focus_handle.clone()),
            )
        });
        terminal_ready
            && window.debug_bounds(terminal_selector(pane_id)).is_some()
            && focus.is_some_and(|focus| window.update(|window, _| focus.is_focused(window)))
    }));
    let pane_id = pane_id.unwrap();

    let shift_insert_marker = "CONDR_SHIFT_INSERT_PASTE";
    window.write_to_clipboard(ClipboardItem::new_string(shift_insert_marker.into()));
    window.simulate_keystrokes("shift-insert");
    assert!(wait_until_event_driven(window, |window| {
        terminal_contains(window, &view, 1, pane_id, shift_insert_marker)
    }));

    #[cfg(windows)]
    {
        let ctrl_v_marker = "CONDR_CTRL_V_PASTE";
        window.write_to_clipboard(ClipboardItem::new_string(ctrl_v_marker.into()));
        window.simulate_keystrokes("ctrl-v");
        assert!(wait_until_event_driven(window, |window| {
            terminal_contains(window, &view, 1, pane_id, ctrl_v_marker)
        }));
    }

    // Submit the pasted markers rather than erase them: stock PSReadLine binds no
    // Ctrl+U, so the next command would be appended to them.
    window.simulate_keystrokes("enter");
    // Read the pasted path inside the Pane: screen cells include wide-character
    // spacers, and shell echo/wrapping is not a lossless representation of input.
    #[cfg(not(windows))]
    let image_reader = r#"printf 'CONDR_IMAGE_%s\n' READY; IFS= read -r image; if [ "${image##*.}" = png ] && [ "$(od -An -tx1 -N8 "$image" | tr -d ' \n')" = 89504e470d0a1a0a ]; then printf '\nCONDR_IMAGE_%s\n' OK; fi"#;
    #[cfg(windows)]
    let image_reader = r#"Write-Host ('CONDR_IMAGE_' + 'READY'); $image = Read-Host; if ([IO.Path]::GetExtension($image) -eq '.png' -and [BitConverter]::ToString([IO.File]::ReadAllBytes($image), 0, 8) -eq '89-50-4E-47-0D-0A-1A-0A') { Write-Host ('CONDR_IMAGE_' + 'OK') }"#;
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.terminal_command(
                1,
                pane_id,
                TerminalCommand::Text(format!("{image_reader}\r")),
            );
        });
    });
    assert!(wait_until_event_driven(window, |window| {
        terminal_contains(window, &view, 1, pane_id, "CONDR_IMAGE_READY")
    }));
    window.write_to_clipboard(ClipboardItem::new_image(&gpui_kit::Image::from_bytes(
        gpui_kit::ImageFormat::Bmp,
        vec![0],
    )));
    window.simulate_keystrokes(IMAGE_PASTE_KEY);
    assert!(wait_until_event_driven(window, |window| {
        window.read(|app| {
            let condr = view.read(app);
            condr.connection(1).unwrap().status == ConnectionStatus::Connected
                && condr
                    .last_error
                    .as_ref()
                    .is_some_and(|error| error.contains("Could not convert clipboard image"))
        })
    }));
    let mut bmp = Vec::new();
    image::RgbImage::from_pixel(2, 1, image::Rgb([12, 34, 56]))
        .write_to(&mut std::io::Cursor::new(&mut bmp), image::ImageFormat::Bmp)
        .unwrap();
    let image = gpui_kit::Image::from_bytes(gpui_kit::ImageFormat::Bmp, bmp);
    window.write_to_clipboard(ClipboardItem::new_image(&image));
    window.simulate_keystrokes(IMAGE_PASTE_KEY);
    window.simulate_keystrokes("enter");
    assert!(wait_until_event_driven(window, |window| {
        terminal_contains(window, &view, 1, pane_id, "CONDR_IMAGE_OK")
    }));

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
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.update(|window, cx| window.has_focused_input(cx)));

    let dialog_marker = "CONDR_DIALOG_MUST_NOT_PASTE_INTO_TERMINAL";
    window.write_to_clipboard(ClipboardItem::new_string(dialog_marker.into()));
    window.simulate_keystrokes("shift-insert");
    window.run_until_parked();
    assert!(!terminal_contains(window, &view, 1, pane_id, dialog_marker));
}

#[test]
fn terminal_clipboard_image_gesture_preserves_fallback_and_captures_the_target() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (server, remote) = start_tcp_server();
    let (view, window, _server) = connected_condr_with(&mut cx, server, remote.clone());
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::CreateWorkspace {
                name: None,
                root_directory: empty_root(),
            });
        })
    });
    let mut target = None;
    assert!(wait_until(window, |window| {
        target = window.read(|app| view.read(app).terminal_input.target);
        let Some((key, pane_id)) = target else {
            return false;
        };
        window.read(|app| {
            view.read(app)
                .connection(key)
                .unwrap()
                .model
                .terminals()
                .contains_key(&pane_id)
        }) && window.debug_bounds(terminal_selector(pane_id)).is_some()
            && window.update(|window, cx| {
                view.read(cx)
                    .panels
                    .get(&(key, pane_id))
                    .is_some_and(|panel| panel.read(cx).focus_handle.is_focused(window))
            })
    }));
    let (key, pane_id) = target.unwrap();
    let (outgoing, received) = std::sync::mpsc::channel();
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.connection_mut(key).unwrap().capture_outgoing(outgoing);
        })
    });
    // Alt+F4 is the OS's close chord: it must reach the platform, never the PTY.
    window.simulate_keystrokes("alt-f4");
    assert!(
        !received.try_iter().any(|message| matches!(
            message,
            ClientMessage::Terminal {
                command: TerminalCommand::Key { .. },
                ..
            }
        )),
        "Alt+F4 must not be sent to the terminal"
    );
    let image = gpui_kit::Image::from_bytes(gpui_kit::ImageFormat::Png, vec![1, 2, 3]);
    for clipboard in [
        ClipboardItem::new_string("text".into()),
        ClipboardItem::new_image(&gpui_kit::Image::from_bytes(
            gpui_kit::ImageFormat::Svg,
            vec![0],
        )),
        ClipboardItem::new_image(&image),
    ] {
        // The supported image case uses a Local endpoint, which must never intercept.
        if clipboard.entries().iter().any(|entry| {
            matches!(entry,
            gpui_kit::ClipboardEntry::Image(image) if image.format == gpui_kit::ImageFormat::Png)
        }) {
            window.update(|_, cx| {
                view.update(cx, |this, _| {
                    this.connection_mut(key).unwrap().endpoint =
                        Endpoint::local(std::env::temp_dir().join("image-test.sock"));
                })
            });
        }
        window.write_to_clipboard(clipboard);
        window.simulate_keystrokes(IMAGE_PASTE_KEY);
        assert!(received.try_iter().any(|message| matches!(message,
            ClientMessage::Terminal { pane_id: target, command: TerminalCommand::Key { key: condr_core::TerminalKey::Character(text), modifiers, .. }, .. }
                if target == pane_id && text == "v"
                    && if cfg!(windows) { modifiers.alt } else { modifiers.control })));
    }
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.connection_mut(key).unwrap().endpoint = remote;
        })
    });
    window.simulate_keystrokes(IMAGE_PASTE_KEY);
    // The header says the image is on its way until the writer reports it sent.
    let pasting = leaked_selector(format!("terminal-pane-pasting-{}", pane_id.as_u64()));
    window.update(|window, cx| _ = window.draw(cx));
    assert!(
        window.debug_bounds(pasting).is_some(),
        "a remote image paste shows a pasting indicator"
    );
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            let generation = this.connection(key).unwrap().connect_generation;
            // As the connection's loop does with what it answers.
            if this
                .handle_incoming(key, generation, Incoming::ImageSent(pane_id), cx)
                .notify
            {
                cx.notify();
            }
        })
    });
    window.update(|window, cx| _ = window.draw(cx));
    assert!(
        window.debug_bounds(pasting).is_none(),
        "the indicator comes down once the image left the writer"
    );
    window.update(|_, cx| view.update(cx, |this, _| this.terminal_input.target = None));
    let messages: Vec<_> = received.try_iter().collect();
    assert!(matches!(messages.as_slice(), [ClientMessage::PasteImage {
        server_id, session_id, pane_id: target, bytes, ..
    }] if *target == pane_id && *bytes == image.bytes && window.read(|app| {
        let connection = view.read(app).connection(key).unwrap();
        Some(*server_id) == connection.model.server_id() && Some(*session_id) == connection.model.session_id()
    })));

    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.terminal_input.target = Some((key, pane_id))
        })
    });
    let oversized = gpui_kit::Image::from_bytes(
        gpui_kit::ImageFormat::Png,
        vec![0; condr_core::protocol::MAX_CLIPBOARD_IMAGE_BYTES + 1],
    );
    window.write_to_clipboard(ClipboardItem::new_image(&oversized));
    window.simulate_keystrokes(IMAGE_PASTE_KEY);
    assert!(!received.try_iter().any(|message| matches!(
        message,
        ClientMessage::PasteImage { .. }
            | ClientMessage::Terminal {
                command: TerminalCommand::Key { .. },
                ..
            }
    )));
    assert!(window.read(|app| {
        view.read(app)
            .last_error
            .as_ref()
            .is_some_and(|error| error.contains("16 MiB"))
    }));
}

#[test]
fn terminal_link_hover_and_modified_click_open_the_url() {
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
            view.read(app)
                .active_session()?
                .workspaces()
                .first()
                .map(|workspace| {
                    workspace
                        .tabs()
                        .first()
                        .unwrap()
                        .focused_pane()
                        .unwrap()
                        .id()
                })
        });
        pane_id.is_some_and(|pane_id| {
            // The terminal view arrives with its first frame, after the structure.
            window.debug_bounds(terminal_selector(pane_id)).is_some()
                && window.read(|app| view.read(app).terminal(1, pane_id).is_some())
        })
    }));
    let pane_id = pane_id.unwrap();
    let uri = "https://example.com/path";
    let row = 0;
    let hover_column = 10;

    window.update(|_, cx| {
        view.update(cx, |this, _| {
            let connection = this.connection_mut(1).unwrap();
            connection.outbox.queue = None;
            connection.connect_generation = connection.connect_generation.wrapping_add(1);
        });
    });
    window.run_until_parked();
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
            assert!(usize::from(terminal_view.size.columns) >= uri.len());
            for column in 0..terminal_view.size.columns {
                let cell = &mut terminal_view.cells[usize::from(row)
                    * usize::from(terminal_view.size.columns)
                    + usize::from(column)];
                cell.text = " ".into();
                cell.flags = 0;
                cell.hyperlink = None;
            }
            // As the Server publishes a plain-text URL: linked, but flagged as detected so
            // it underlines only on hover.
            for (column, text) in uri.chars().enumerate() {
                let cell = &mut terminal_view.cells
                    [usize::from(row) * usize::from(terminal_view.size.columns) + column];
                cell.text = text.to_string().into();
                cell.hyperlink = Some(uri.into());
                cell.flags = DETECTED_LINK_FLAG;
            }
            terminal_view.cursor = None;
            terminal_view.revision += 1;
            let effect = this.handle_incoming(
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
            if effect.notify {
                cx.notify();
            }
        });
    });
    window.update(|window, cx| _ = window.draw(cx));

    let (geometry, render_cache, terminal_size) = window.read(|app| {
        let condr = view.read(app);
        (
            condr.terminal_geometry[&(1, pane_id)],
            condr.panels[&(1, pane_id)].read(app).render_cache.clone(),
            condr.terminal(1, pane_id).unwrap().view.size,
        )
    });
    let link_cell = point(
        geometry.bounds.left() + geometry.cell_size.width * (f32::from(hover_column) + 0.5),
        geometry.bounds.top() + geometry.cell_size.height * (f32::from(row) + 0.5),
    );
    let off_link_column = u16::try_from(uri.len()).unwrap();
    assert!(terminal_size.columns > off_link_column);
    let off_link_cell = point(
        geometry.bounds.left() + geometry.cell_size.width * (f32::from(off_link_column) + 0.5),
        geometry.bounds.top() + geometry.cell_size.height * (f32::from(row) + 0.5),
    );
    let shaped_before_hover = render_cache.borrow().shaped_cells();
    window.simulate_mouse_move(link_cell, None, Modifiers::default());
    window.update(|window, cx| _ = window.draw(cx));
    assert_eq!(
        window.read(|app| {
            view.read(app)
                .terminal_input
                .hovered_link
                .as_ref()
                .map(|(_, _, link)| (link.uri.to_string(), link.position))
        }),
        Some((
            uri.to_owned(),
            TerminalMousePosition {
                row,
                column: hover_column,
            },
        )),
        "moving over a URL must cache it without Ctrl/Cmd"
    );
    assert_eq!(
        render_cache.borrow().shaped_cells(),
        shaped_before_hover,
        "hovering a URL underlines it without shaping it again"
    );

    window.simulate_mouse_down(link_cell, MouseButton::Left, Modifiers::default());
    window.simulate_mouse_up(link_cell, MouseButton::Left, Modifiers::default());
    assert_eq!(
        window.opened_url(),
        None,
        "a plain click must not activate a terminal link"
    );

    let secondary = window.update(|_, cx| Modifiers::secondary_key(cx));
    window.simulate_mouse_down(link_cell, MouseButton::Left, secondary);
    assert_eq!(
        window.opened_url(),
        None,
        "pressing a link must wait for a matching release"
    );
    assert!(window.read(|app| view.read(app).terminal_input.pressed_link.is_some()));
    window.simulate_mouse_move(off_link_cell, MouseButton::Left, secondary);
    window.simulate_mouse_up(off_link_cell, MouseButton::Left, secondary);
    assert_eq!(
        window.opened_url(),
        None,
        "releasing away from the pressed link must cancel activation"
    );
    assert!(window.read(|app| view.read(app).terminal_input.pressed_link.is_none()));

    window.simulate_mouse_move(link_cell, None, secondary);
    window.simulate_mouse_down(link_cell, MouseButton::Left, secondary);
    assert_eq!(window.opened_url(), None);
    window.simulate_mouse_up(link_cell, MouseButton::Left, secondary);
    assert_eq!(window.opened_url().as_deref(), Some(uri));

    assert!(window.read(|app| view.read(app).terminal_input.hovered_link.is_some()));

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
            // The Server re-detects links per frame, so the blanked cell loses its link too.
            let cell = &mut terminal_view.cells[usize::from(row)
                * usize::from(terminal_view.size.columns)
                + usize::from(hover_column)];
            cell.text = " ".into();
            cell.hyperlink = None;
            cell.flags = 0;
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
    assert!(
        window.read(|app| view.read(app).terminal_input.hovered_link.is_none()),
        "a terminal frame must invalidate a link no longer under the pointer"
    );
}

#[test]
fn terminal_focus_changes_report_to_the_pty_without_leasing_the_focused_panel() {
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
            view.read(app)
                .active_session()?
                .workspaces()
                .first()
                .map(|workspace| {
                    workspace
                        .tabs()
                        .first()
                        .unwrap()
                        .focused_pane()
                        .unwrap()
                        .id()
                })
        });
        let Some(pane_id) = pane_id else {
            return false;
        };
        let focus = window.read(|app| {
            view.read(app)
                .panels
                .get(&(1, pane_id))
                .map(|panel| panel.read(app).focus_handle.clone())
        });
        window.debug_bounds(terminal_selector(pane_id)).is_some()
            && focus.is_some_and(|focus| window.update(|window, _| focus.is_focused(window)))
    }));
    let pane_id = pane_id.unwrap();

    window.update(|window, _| window.activate_window());
    window.run_until_parked();
    assert!(
        window.update(|window, _| window.is_window_active()),
        "the test window must be active for terminal focus to be reported"
    );
    assert_eq!(
        window.read(|app| view.read(app).terminal_input.reported_focus),
        Some((1, pane_id)),
        "activating the window should report terminal focus to the PTY"
    );

    let app_focus = window.read(|app| view.read(app).main_view().focus_handle.clone());
    let terminal_focus = window.read(|app| {
        view.read(app).panels[&(1, pane_id)]
            .read(app)
            .focus_handle
            .clone()
    });
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.connection_mut(1)
                .unwrap()
                .model
                .force_stream(true, true);
            this.sync_terminal_focus(window, cx);
        });
    });
    assert_eq!(
        window.read(|app| view.read(app).terminal_input.reported_focus),
        Some((1, pane_id)),
        "Bootstrap resync alone must not report a focused terminal as unfocused"
    );
    window.update(|window, cx| app_focus.focus(window, cx));
    window.update(|window, cx| _ = window.draw(cx));
    window.run_until_parked();
    assert_eq!(
        window.read(|app| view.read(app).terminal_input.reported_focus),
        None,
        "a blur during Bootstrap resync must still be reported"
    );
    assert_eq!(
        window.read(|app| view.read(app).terminal_input.focused),
        None,
        "the GUI must also consider the terminal locally unfocused"
    );
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            let connection = this.connection_mut(1).unwrap();
            connection.outbox.send(ClientMessage::Terminal {
                server_id: connection.model.server_id().unwrap(),
                session_id: connection.model.session_id().unwrap(),
                pane_id,
                // BEL first, then a marker split so the echoed command line never
                // matches it. The shell is pwsh on Windows and a POSIX shell elsewhere.
                #[cfg(windows)]
                command: TerminalCommand::Text(
                    "[Console]::Write([char]7); Write-Host ('focus-blur-command-' + 'finished')\r"
                        .into(),
                ),
                #[cfg(not(windows))]
                command: TerminalCommand::Text(
                    "printf '\\a'; printf 'focus-blur-command-'; printf 'finished\\n'\r".into(),
                ),
            });
        });
    });
    assert!(
        wait_until(window, |window| terminal_contains(
            window,
            &view,
            1,
            pane_id,
            "focus-blur-command-finished"
        )),
        "the shell must execute the BEL command before attention is asserted"
    );
    assert!(wait_until(window, |window| {
        window.read(|app| {
            view.read(app)
                .connection(1)
                .unwrap()
                .model
                .attention()
                .contains(&pane_id)
        })
    }));
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.connection_mut(1)
                .unwrap()
                .model
                .force_stream(true, false);
        });
    });
    window.update(|window, cx| terminal_focus.focus(window, cx));
    window.update(|window, cx| _ = window.draw(cx));
    window.run_until_parked();

    let send_attention = |window: &mut VisualTestContext, attention| {
        window.update(|_, cx| {
            view.update(cx, |this, cx| {
                let (generation, server_id, session_id, sequence) = {
                    let connection = this.connection(1).unwrap();
                    (
                        connection.connect_generation,
                        connection.model.server_id().unwrap(),
                        connection.model.session_id().unwrap(),
                        connection.model.sequence() + 1,
                    )
                };
                let effect = this.handle_incoming(
                    1,
                    generation,
                    Incoming::Message(ServerMessage::Event {
                        server_id,
                        session_id,
                        sequence,
                        event: SessionEvent::TerminalAttentionChanged { pane_id, attention },
                    }),
                    cx,
                );
                if effect.notify {
                    cx.notify();
                }
            });
        });
    };
    send_attention(window, true);
    assert!(
        !window.read(|app| view
            .read(app)
            .connection(1)
            .unwrap()
            .model
            .attention()
            .contains(&pane_id)),
        "a bell from the actually focused terminal must not create attention"
    );

    // Blurring a Pane runs the Panel's focus callback while GPUI holds its lease.
    window.update(|window, cx| app_focus.focus(window, cx));
    window.update(|window, cx| _ = window.draw(cx));
    window.run_until_parked();
    assert_eq!(
        window.read(|app| view.read(app).terminal_input.reported_focus),
        None,
        "moving focus out of a Pane should report the terminal as unfocused"
    );
    assert_eq!(
        window.read(|app| view.read(app).terminal_input.target),
        Some((1, pane_id)),
        "blurring the terminal does not change the selected Pane"
    );

    send_attention(window, true);
    assert!(
        window.read(|app| view
            .read(app)
            .connection(1)
            .unwrap()
            .model
            .attention()
            .contains(&pane_id)),
        "a selected but unfocused terminal must retain bell attention"
    );

    // A size sent while another window sized the terminals was dropped by the Server.
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.pending_sizes
                .insert((1, pane_id), PendingSize::new(TerminalSize::new(1, 2)));
        });
    });
    window.update(|window, cx| terminal_focus.focus(window, cx));
    window.update(|window, cx| _ = window.draw(cx));
    window.run_until_parked();
    assert_eq!(
        window.read(|app| view.read(app).terminal_input.reported_focus),
        Some((1, pane_id))
    );
    assert!(
        !window.read(|app| view
            .read(app)
            .connection(1)
            .unwrap()
            .model
            .attention()
            .contains(&pane_id)),
        "successfully reporting terminal focus must clear bell attention"
    );
    assert_ne!(
        window.read(|app| view
            .read(app)
            .pending_sizes
            .get(&(1, pane_id))
            .map(|pending| pending.size)),
        Some(TerminalSize::new(1, 2)),
        "reporting focus makes this window size the terminals, so it measures again"
    );

    window.update(|window, cx| app_focus.focus(window, cx));
    window.update(|window, cx| _ = window.draw(cx));
    window.run_until_parked();
    send_attention(window, true);
    send_attention(window, false);
    assert!(
        !window.read(|app| view
            .read(app)
            .connection(1)
            .unwrap()
            .model
            .attention()
            .contains(&pane_id)),
        "the ordered focus clear must cancel a delayed pre-focus bell"
    );
}

/// Creates a Workspace in a connected GUI and waits for its Pane's Panel to hold focus
/// in the active window.
/// ADR 0055: Cmd+Up and Cmd+Down reach the Server, which decides whether they jump between
/// prompts; other Cmd chords without a binding still go nowhere.
#[test]
fn cmd_up_and_down_reach_the_server_for_prompt_jumps() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(|cx| {
        gpui_kit::init(cx);
        super::super::super::startup::bind_keys(cx);
    });
    let (view, window, _server) = connected_condr(&mut cx);
    let pane_id = focused_pane(&view, window);
    let (outgoing, receiver) = std::sync::mpsc::channel();
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.connection_mut(1).unwrap().outbox.queue = Some(outgoing);
        });
    });
    let keys_sent = |receiver: &std::sync::mpsc::Receiver<ClientMessage>| {
        receiver
            .try_iter()
            .filter_map(|message| match message {
                ClientMessage::Terminal {
                    pane_id: sent_to,
                    command: TerminalCommand::Key { key, modifiers, .. },
                    ..
                } if sent_to == pane_id => Some((key, modifiers.platform)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };

    window.simulate_keystrokes("cmd-up cmd-down");
    assert_eq!(
        keys_sent(&receiver),
        [
            (condr_core::TerminalKey::Up, true),
            (condr_core::TerminalKey::Down, true)
        ]
    );
    window.simulate_keystrokes("cmd-left cmd-shift-up");
    assert_eq!(
        keys_sent(&receiver),
        [],
        "other Cmd chords stay in the window"
    );
}

/// A focus shortcut moves the keyboard with the Session's focus: the Pane it lands on
/// takes the keys only a focused terminal answers, Ctrl+U among them, and not just text.
#[test]
fn a_focus_shortcut_moves_the_keyboard_to_the_pane_it_lands_on() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(|cx| {
        gpui_kit::init(cx);
        super::super::super::startup::bind_keys(cx);
    });
    let (view, window, _server) = connected_condr(&mut cx);
    let first = focused_pane(&view, window);
    let default_key = |name: &str| {
        let index = crate::app::keymap::all()
            .position(|shortcut| shortcut.name == name)
            .unwrap();
        crate::app::keymap::written(&crate::app::keymap::Keymap::default().keys[index][0])
    };
    let panel_focused = |window: &mut VisualTestContext, pane_id: PaneId| {
        let focus = window.read(|app| {
            view.read(app)
                .panels
                .get(&(1, pane_id))
                .map(|panel| panel.read(app).focus_handle.clone())
        });
        focus.is_some_and(|focus| window.update(|window, _| focus.is_focused(window)))
    };

    window.simulate_keystrokes(&default_key("split-right"));
    assert!(
        wait_until(window, |window| {
            let second = window.read(|app| {
                let tab = view
                    .read(app)
                    .active_session()?
                    .workspaces()
                    .first()?
                    .tabs()
                    .first()?;
                let focused = tab.focused_pane()?.id();
                (tab.panes().len() == 2 && focused != first).then_some(focused)
            });
            second.is_some_and(|second| panel_focused(window, second))
        }),
        "the new Pane takes the keyboard"
    );

    window.simulate_keystrokes(&default_key("focus-left"));
    assert!(
        wait_until(window, |window| panel_focused(window, first)),
        "the Pane focus-left lands on takes the keyboard"
    );
    let (outgoing, receiver) = std::sync::mpsc::channel();
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.connection_mut(1).unwrap().outbox.queue = Some(outgoing);
        });
    });
    window.simulate_keystrokes("ctrl-u");
    assert!(
        receiver.try_iter().any(|message| matches!(
            message,
            ClientMessage::Terminal {
                pane_id,
                command: TerminalCommand::Key { .. },
                ..
            } if pane_id == first
        )),
        "Ctrl+U reaches the Pane focus-left landed on"
    );
}

pub(super) fn focused_pane(view: &Entity<Condr>, window: &mut VisualTestContext) -> PaneId {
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
            Some(
                view.read(app)
                    .active_session()?
                    .workspaces()
                    .first()?
                    .tabs()
                    .first()?
                    .focused_pane()?
                    .id(),
            )
        });
        let Some(pane_id) = pane_id else {
            return false;
        };
        let focus = window.read(|app| {
            view.read(app)
                .panels
                .get(&(1, pane_id))
                .map(|panel| panel.read(app).focus_handle.clone())
        });
        window.debug_bounds(terminal_selector(pane_id)).is_some()
            && focus.is_some_and(|focus| window.update(|window, _| focus.is_focused(window)))
            && window.read(|app| view.read(app).terminal(1, pane_id).is_some())
    }));
    let pane_id = pane_id.unwrap();
    window.update(|window, _| window.activate_window());
    window.run_until_parked();
    assert_eq!(
        window.read(|app| view.read(app).terminal_input.reported_focus),
        Some((1, pane_id))
    );
    pane_id
}

/// A terminal's cursor blinks only in the window that has the keyboard: in a window behind
/// another app's its focused Pane's cursor stands still, hollow, as in other terminals.
#[test]
fn an_inactive_windows_cursor_stops_blinking() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane_id = focused_pane(&view, window);
    let blinks = |window: &mut VisualTestContext| {
        window.update(|window, cx| _ = window.draw(cx));
        window.read(|app| {
            view.read(app).panels[&(1, pane_id)]
                .read(app)
                .cursor_blinks()
        })
    };
    assert!(
        blinks(window),
        "the focused Pane of the active window blinks"
    );

    window.deactivate_window();
    assert!(
        !blinks(window),
        "a window behind another app's stops blinking"
    );

    window.update(|window, _| window.activate_window());
    window.run_until_parked();
    assert!(blinks(window), "coming back to the front blinks again");
}

/// The size this window measured for the Pane, once the Server carries it: no size of the
/// window's is pending and two draws in a row see the same grid.
fn settled_size(
    view: &Entity<Condr>,
    window: &mut VisualTestContext,
    pane_id: PaneId,
) -> TerminalSize {
    let mut last = None;
    assert!(wait_until(window, |window| {
        window.update(|window, cx| _ = window.draw(cx));
        let (size, pending) = window.read(|app| {
            let this = view.read(app);
            (
                this.terminal(1, pane_id).map(|terminal| terminal.view.size),
                this.pending_sizes.contains_key(&(1, pane_id)),
            )
        });
        let settled = !pending && size.is_some() && size == last;
        last = size;
        settled
    }));
    last.unwrap()
}

fn terminal_size(
    view: &Entity<Condr>,
    window: &mut VisualTestContext,
    pane_id: PaneId,
) -> TerminalSize {
    window.read(|app| {
        view.read(app)
            .terminal(1, pane_id)
            .map(|terminal| terminal.view.size)
            .unwrap()
    })
}

/// ADR 0041: another Client (a phone) sizes the terminal and the Server drops this
/// window's sizes; a key in the window's focused Pane takes the sizing back.
#[test]
fn a_key_takes_back_the_sizing_another_client_holds() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (server, endpoint) = start_server();
    let (view, window, _server) = connected_condr_with(&mut cx, server, endpoint.clone());
    let pane_id = focused_pane(&view, window);
    let measured = settled_size(&view, window, pane_id);

    let mut phone = ClientConnection::connect(&endpoint, "phone").unwrap();
    phone
        .send_input(pane_id, vec![TerminalCommand::Focus(true)])
        .unwrap()
        .unwrap();
    phone
        .send_input(
            pane_id,
            vec![TerminalCommand::Resize(TerminalSize::new(12, 50))],
        )
        .unwrap()
        .unwrap();
    assert!(
        wait_until(window, |window| {
            window.update(|window, cx| _ = window.draw(cx));
            terminal_size(&view, window, pane_id).columns == 50
        }),
        "the phone sizes the terminal"
    );
    for _ in 0..10 {
        window.update(|window, cx| _ = window.draw(cx));
        window.executor().advance_clock(Duration::from_millis(20));
        window.run_until_parked();
    }
    assert_eq!(
        terminal_size(&view, window, pane_id).columns,
        50,
        "while the phone holds the sizing, this window's size is dropped"
    );

    window.simulate_keystrokes("a");
    assert!(
        wait_until(window, |window| {
            window.update(|window, cx| _ = window.draw(cx));
            terminal_size(&view, window, pane_id) == measured
        }),
        "a key in the focused Pane takes the sizing back"
    );
    drop(phone);
}

/// ADR 0041: a size the Server has not carried for a heartbeat is sent again by an active
/// window, never by one in the background, and the heartbeat's retry repaints only the
/// Panels that need it.
#[test]
fn an_active_window_resends_a_size_dropped_for_a_heartbeat() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane_id = focused_pane(&view, window);
    let measured = settled_size(&view, window, pane_id);
    let stale = Instant::now()
        .checked_sub(condr_core::protocol::HEARTBEAT_INTERVAL + Duration::from_secs(1))
        .unwrap();
    // Another Client sized the terminal and the Server dropped this window's size.
    let set_aside = |window: &mut VisualTestContext, sent: Instant| {
        window.update(|_, cx| {
            view.update(cx, |this, _| {
                let connection = this.connection_mut(1).unwrap();
                let mut view = (*connection.model.terminals()[&pane_id].view).clone();
                view.size = TerminalSize::new(8, 50);
                let batch = condr_core::protocol::TerminalFrameBatch {
                    server_id: connection.model.server_id().unwrap(),
                    session_id: connection.model.session_id().unwrap(),
                    panes: vec![condr_core::protocol::PaneTerminalFrame {
                        pane_id,
                        frame: condr_core::TerminalViewFrame::Full(view),
                    }],
                };
                assert!(
                    connection
                        .model
                        .apply_terminal_frames(batch, |_| false)
                        .is_some()
                );
                this.pending_sizes
                    .insert((1, pane_id), PendingSize::sent_at(measured, sent));
            });
        });
    };
    let sent = |window: &mut VisualTestContext| {
        window.read(|app| {
            view.read(app)
                .pending_sizes
                .get(&(1, pane_id))
                .map(PendingSize::sent)
        })
    };
    let panel = window.read(|app| view.read(app).panels.get(&(1, pane_id)).cloned().unwrap());
    let notified = Rc::new(std::cell::Cell::new(0));
    let _observer = window.update(|_, cx| {
        let notified = notified.clone();
        cx.observe(&panel, move |_, _| notified.set(notified.get() + 1))
    });
    let retry = |window: &mut VisualTestContext| {
        let before = notified.get();
        window.update(|_, cx| view.update(cx, |this, cx| this.retry_dropped_sizes(cx)));
        window.run_until_parked();
        notified.get() > before
    };

    // A size sent within the heartbeat still stands: nothing is retried.
    set_aside(window, Instant::now());
    assert!(!retry(window), "a size sent this heartbeat is not retried");

    // In the background the window sends nothing again, on a retry or a repaint.
    window.deactivate_window();
    window.run_until_parked();
    set_aside(window, stale);
    assert!(!retry(window), "a background window does not retry");
    window.update(|window, cx| _ = window.draw(cx));
    window.run_until_parked();
    // A frame may confirm the size meanwhile; it must not have been sent anew.
    assert!(
        sent(window).is_none_or(|sent| sent == stale),
        "a background window must not resend"
    );

    // Active again, the heartbeat's retry repaints the Panel and it sends anew.
    window.update(|window, _| window.activate_window());
    window.run_until_parked();
    set_aside(window, stale);
    assert!(
        retry(window),
        "an active window retries a size dropped for a heartbeat"
    );
    window.update(|window, cx| _ = window.draw(cx));
    window.run_until_parked();
    assert!(
        sent(window).is_none_or(|sent| sent > stale),
        "the repainted Panel sends its size again"
    );
}

/// SGR 4 styles, 53 and 58 (ADR 0051): each underline gets its own style and colour, runs
/// merge, an overline takes the text's colour, and none of it reshapes the text.
#[test]
fn underlines_and_overlines_are_drawn_apart_from_the_text_in_their_own_colour() {
    use crate::terminal_element::{Decoration, LineStyle};
    use condr_core::{
        CELL_OVERLINE, CELL_UNDERLINE_CURLY, CELL_UNDERLINE_DOTTED, CELL_UNDERLINE_DOUBLE,
        CELL_WRAPPED,
    };
    let _serial_guard = acquire_visual_test_lock();
    let workspace_root = TestDirectory::new("terminal-decorations");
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
    let mut pane_id = None;
    assert!(wait_until_event_driven(window, |window| {
        pane_id = window.read(|app| {
            let session = view.read(app).active_session()?;
            Some(
                session
                    .workspaces()
                    .first()?
                    .tabs()
                    .first()?
                    .focused_pane()?
                    .id(),
            )
        });
        pane_id.is_some()
    }));
    let pane_id = pane_id.unwrap();

    let red = TerminalColor::Rgb {
        red: 0xff,
        green: 0,
        blue: 0,
    };
    let cell = |text: &str, flags, underline_color| TerminalCell {
        text: text.into(),
        foreground: TerminalColor::Default,
        background: TerminalColor::Default,
        underline_color,
        flags,
        hyperlink: None,
    };
    let terminal = TerminalView {
        selection: None,
        revision: 1,
        size: TerminalSize::new(2, 4),
        display_offset: 0,
        history_rows: 0,
        search: Default::default(),
        mouse_tracking: TerminalMouseTracking::None,
        cells: vec![
            cell("a", CELL_UNDERLINE_CURLY, red),
            cell("b", CELL_UNDERLINE_CURLY, red),
            cell(" ", CELL_UNDERLINE_CURLY, red),
            cell(
                "c",
                CELL_UNDERLINE_DOTTED | CELL_OVERLINE,
                TerminalColor::Default,
            ),
            cell("a", 0, TerminalColor::Default),
            cell("b", CELL_UNDERLINE_DOUBLE, TerminalColor::Default),
            cell(" ", 0, TerminalColor::Default),
            cell("c", CELL_WRAPPED, TerminalColor::Default),
        ],
        cursor: None,
        images: Vec::new(),
    };
    let cache = Rc::new(RefCell::new(TerminalRenderCache::default()));
    let (_, prepaint) = window.draw(point(px(0.), px(0.)), size(px(200.), px(60.)), |_, cx| {
        TerminalElement::new(
            view.clone(),
            TerminalElementProps {
                focus_handle: cx.focus_handle(),
                connection_key: 1,
                pane_id,
                terminal: std::sync::Arc::new(terminal),
                marked_text: None,
                selection: None,
                // The plain `a` on the second row is a hovered URL.
                hovered_link: Some(crate::terminal_element::HoveredTerminalLink {
                    range: 4..5,
                    uri: "https://example.com".into(),
                    position: TerminalMousePosition { row: 1, column: 0 },
                }),
                runtime_epoch: None,
                cursor_blink_hidden: false,
                render_cache: cache.clone(),
                scroll_remainder: Rc::new(RefCell::new(point(0., 0.))),
                scrollbar: crate::terminal_element::TerminalScrollbar::new(px(5.)),
            },
        )
    });

    let red: gpui_kit::Hsla = gpui_kit::rgb(0xff0000).into();
    let runs = &prepaint.decorations.0;
    assert_eq!(
        runs.iter()
            .map(|run| (run.row, run.start, run.end, run.style))
            .collect::<Vec<_>>(),
        [
            (0, 0, 3, LineStyle::Curly),
            (0, 3, 4, LineStyle::Dotted),
            (0, 3, 4, LineStyle::Over),
            (1, 0, 1, LineStyle::Single),
            (1, 1, 2, LineStyle::Double),
        ],
        "an underlined space continues its run; a hovered URL is underlined"
    );
    let Decoration { color, .. } = &runs[0];
    assert_eq!(*color, red, "SGR 58 colours the underline, not the text");
    assert_ne!(runs[2].color, red, "an overline takes the text's colour");
    assert_eq!(
        cache.borrow().shaped_cells(),
        3,
        "a, b and c shape once each, underlined, overlined or soft-wrapped"
    );
}

/// The composition takes the cells from the cursor, and the cursor shows at the IME's
/// insertion point within it rather than where the terminal put it.
#[test]
fn the_cursor_follows_the_ime_insertion_point_inside_the_composition() {
    let _serial_guard = acquire_visual_test_lock();
    let workspace_root = TestDirectory::new("terminal-preedit");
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
    let mut pane_id = None;
    assert!(wait_until_event_driven(window, |window| {
        pane_id = window.read(|app| {
            let session = view.read(app).active_session()?;
            Some(
                session
                    .workspaces()
                    .first()?
                    .tabs()
                    .first()?
                    .focused_pane()?
                    .id(),
            )
        });
        pane_id.is_some()
    }));
    let pane_id = pane_id.unwrap();

    let cell = |text: &str| TerminalCell {
        text: text.into(),
        foreground: TerminalColor::Default,
        background: TerminalColor::Default,
        underline_color: TerminalColor::Default,
        flags: 0,
        hyperlink: None,
    };
    let mut cells = vec![cell("a"), cell("b")];
    cells.resize_with(10, || cell(" "));
    let terminal = TerminalView {
        selection: None,
        revision: 1,
        size: TerminalSize::new(1, 10),
        display_offset: 0,
        history_rows: 0,
        search: Default::default(),
        mouse_tracking: TerminalMouseTracking::None,
        cells,
        cursor: Some(condr_core::TerminalCursor {
            row: 0,
            column: 2,
            shape: condr_core::TerminalCursorShape::Beam,
            blinking: false,
        }),
        images: Vec::new(),
    };
    let (_, prepaint) = window.draw(point(px(0.), px(0.)), size(px(400.), px(40.)), |_, cx| {
        TerminalElement::new(
            view.clone(),
            TerminalElementProps {
                focus_handle: cx.focus_handle(),
                connection_key: 1,
                pane_id,
                terminal: std::sync::Arc::new(terminal),
                // The IME's insertion point sits before 你.
                marked_text: Some(crate::terminal_element::MarkedText {
                    text: "ni你".into(),
                    caret: 2,
                }),
                selection: None,
                hovered_link: None,
                runtime_epoch: None,
                cursor_blink_hidden: false,
                render_cache: Rc::new(RefCell::new(TerminalRenderCache::default())),
                scroll_remainder: Rc::new(RefCell::new(point(0., 0.))),
                scrollbar: crate::terminal_element::TerminalScrollbar::new(px(5.)),
            },
        )
    });

    let cell_width = prepaint.cell_size.width;
    let spans = prepaint
        .overlay_quads
        .iter()
        .map(|quad| {
            (
                quad.bounds.origin.x / cell_width,
                quad.bounds.size.width / cell_width,
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(spans[0], (2., 4.), "n, i and the wide 你 cover their cells");
    assert_eq!(spans[1], (2., 4.), "underlined");
    // Unfocused, the cursor is a hollow block, as wide as the character it sits on.
    assert_eq!(spans[2], (4., 2.), "the cursor sits on 你");
}

#[test]
fn selected_block_elements_stay_visible_in_the_selection_text_color() {
    let _serial_guard = acquire_visual_test_lock();
    let workspace_root = TestDirectory::new("selected-block-elements");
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
    let mut pane_id = None;
    assert!(wait_until_event_driven(window, |window| {
        pane_id = window.read(|app| {
            let session = view.read(app).active_session()?;
            Some(
                session
                    .workspaces()
                    .first()?
                    .tabs()
                    .first()
                    .unwrap()
                    .focused_pane()
                    .unwrap()
                    .id(),
            )
        });
        pane_id.is_some()
    }));
    let pane_id = pane_id.unwrap();

    // A scheme with a selection text color, as Gruvbox and most of the collection have.
    let selection_text: gpui_kit::Hsla = gpui_kit::rgb(0x123456).into();
    let palette = TerminalPalette {
        selection_text: Some(selection_text),
        ..TerminalPalette::default()
    };
    let selection_background: Background = palette.selection.into();
    let block_foreground: Background = selection_text.into();
    window.update(|_, cx| cx.set_global(palette));

    let cell = |text: &str| TerminalCell {
        text: text.into(),
        foreground: TerminalColor::Default,
        background: TerminalColor::Default,
        underline_color: TerminalColor::Default,
        flags: 0,
        hyperlink: None,
    };
    let terminal = TerminalView {
        selection: None,
        revision: 1,
        size: TerminalSize::new(1, 2),
        display_offset: 0,
        history_rows: 0,
        search: Default::default(),
        mouse_tracking: TerminalMouseTracking::None,
        cells: vec![cell("█"), cell("x")],
        cursor: None,
        images: Vec::new(),
    };
    let selection = TerminalSelection {
        start: TerminalPosition {
            row: 0,
            column: 0,
            side: TerminalSide::Left,
        },
        end: TerminalPosition {
            row: 0,
            column: 0,
            side: TerminalSide::Right,
        },
        display_offset: 0,
    };
    let (_, prepaint) = window.draw(point(px(0.), px(0.)), size(px(200.), px(40.)), |_, cx| {
        TerminalElement::new(
            view.clone(),
            TerminalElementProps {
                focus_handle: cx.focus_handle(),
                connection_key: 1,
                pane_id,
                terminal: std::sync::Arc::new(terminal),
                marked_text: None,
                selection: Some(selection),
                hovered_link: None,
                runtime_epoch: None,
                cursor_blink_hidden: false,
                render_cache: Rc::new(RefCell::new(TerminalRenderCache::default())),
                scroll_remainder: Rc::new(RefCell::new(point(0., 0.))),
                scrollbar: crate::terminal_element::TerminalScrollbar::new(px(5.)),
            },
        )
    });

    let selection_index = prepaint
        .quads
        .iter()
        .position(|quad| quad.background == selection_background)
        .expect("the selection background is painted");
    let block_index = prepaint
        .quads
        .iter()
        .position(|quad| quad.background == block_foreground)
        .expect("the selected █ is painted as a quad in the selection text color");
    assert!(
        block_index > selection_index,
        "the block element must paint above the selection: block at {block_index}, selection at {selection_index}"
    );

    let linked_cache = Rc::new(RefCell::new(TerminalRenderCache::default()));
    let linked_block = TerminalView {
        selection: None,
        revision: 2,
        size: TerminalSize::new(1, 1),
        display_offset: 0,
        history_rows: 0,
        search: Default::default(),
        mouse_tracking: TerminalMouseTracking::None,
        cells: vec![TerminalCell {
            hyperlink: Some("https://example.com".into()),
            ..cell("█")
        }],
        cursor: None,
        images: Vec::new(),
    };
    window.draw(point(px(0.), px(0.)), size(px(100.), px(40.)), |_, cx| {
        TerminalElement::new(
            view.clone(),
            TerminalElementProps {
                focus_handle: cx.focus_handle(),
                connection_key: 1,
                pane_id,
                terminal: std::sync::Arc::new(linked_block),
                marked_text: None,
                selection: None,
                hovered_link: None,
                runtime_epoch: None,
                cursor_blink_hidden: false,
                render_cache: linked_cache.clone(),
                scroll_remainder: Rc::new(RefCell::new(point(0., 0.))),
                scrollbar: crate::terminal_element::TerminalScrollbar::new(px(5.)),
            },
        )
    });
    assert_eq!(
        linked_cache.borrow().shaped_cells(),
        1,
        "a linked block glyph must be shaped so its underline is visible"
    );
}

#[cfg(target_os = "macos")]
#[test]
fn cmd_c_without_a_selection_reaches_a_kitty_program_as_itself_and_others_not_at_all() {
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
    let mut pane_id = None;
    assert!(wait_until(window, |window| {
        pane_id = window.read(|app| {
            view.read(app)
                .active_session()?
                .workspaces()
                .first()
                .map(|workspace| {
                    workspace
                        .tabs()
                        .first()
                        .unwrap()
                        .focused_pane()
                        .unwrap()
                        .id()
                })
        });
        let Some(pane_id) = pane_id else {
            return false;
        };
        let focus = window.read(|app| {
            view.read(app)
                .panels
                .get(&(1, pane_id))
                .map(|panel| panel.read(app).focus_handle.clone())
        });
        window.debug_bounds(terminal_selector(pane_id)).is_some()
            && focus.is_some_and(|focus| window.update(|window, _| focus.is_focused(window)))
    }));
    let pane_id = pane_id.unwrap();
    assert!(window.read(|app| view.read(app).selection_for(1, pane_id).is_none()));

    // Without the kitty keyboard protocol the program gets nothing from Cmd+C: the
    // Ctrl+C that follows is the first byte it reads.
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.terminal_command(
                1,
                pane_id,
                TerminalCommand::Text(
                    "stty -echo -icanon -isig min 1 time 0; printf 'CONDR_LEGACY_%s\\n' READY; bytes=$(dd bs=1 count=1 2>/dev/null | od -An -tx1 | tr -d '[:space:]'); stty sane; printf 'CONDR_LEGACY_BYTES_%s\\n' \"$bytes\"\r"
                        .into(),
                ),
            );
        });
    });
    assert!(wait_until_event_driven(window, |window| {
        terminal_contains(window, &view, 1, pane_id, "CONDR_LEGACY_READY")
    }));
    window.simulate_keystrokes("cmd-c ctrl-c");
    assert!(
        wait_until_event_driven(window, |window| {
            terminal_contains(window, &view, 1, pane_id, "CONDR_LEGACY_BYTES_03")
        }),
        "Cmd+C must type nothing into a program without the kitty keyboard protocol"
    );

    // A program that pushed kitty flags receives Cmd+C as super+c, CSI 99;9u.
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.terminal_command(
                1,
                pane_id,
                TerminalCommand::Text(
                    "stty -echo -icanon -isig min 1 time 0; printf '\\033[>1uCONDR_KITTY_%s\\n' READY; bytes=$(dd bs=1 count=7 2>/dev/null | od -An -tx1 | tr -d '[:space:]'); printf '\\033[<u'; stty sane; printf 'CONDR_KITTY_BYTES_%s\\n' \"$bytes\"\r"
                        .into(),
                ),
            );
        });
    });
    assert!(wait_until_event_driven(window, |window| {
        terminal_contains(window, &view, 1, pane_id, "CONDR_KITTY_READY")
    }));
    window.simulate_keystrokes("cmd-c");
    assert!(
        wait_until_event_driven(window, |window| {
            terminal_contains(
                window,
                &view,
                1,
                pane_id,
                "CONDR_KITTY_BYTES_1b5b39393b3975",
            )
        }),
        "Cmd+C with nothing selected must reach a kitty program as super+c"
    );
}

/// Has the shell push kitty flags, read `count` raw bytes and print them as hex after
/// `{marker}_BYTES_`.
#[cfg(unix)]
fn read_key_bytes(
    window: &mut VisualTestContext,
    view: &Entity<Condr>,
    pane_id: PaneId,
    marker: &str,
    flags: u8,
    count: usize,
) {
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.terminal_command(
                1,
                pane_id,
                TerminalCommand::Text(format!(
                    "stty -echo -icanon -isig min 1 time 0; printf '\\033[>{flags}u{marker}_%s\\n' READY; bytes=$(dd bs=1 count={count} 2>/dev/null | od -An -tx1 | tr -d '[:space:]'); printf '\\033[<u'; stty sane; printf '{marker}_BYTES_%s\\n' \"$bytes\"\r"
                )),
            );
        });
    });
    assert!(wait_until_event_driven(window, |window| {
        terminal_contains(window, view, 1, pane_id, &format!("{marker}_READY"))
    }));
}

#[cfg(unix)]
#[test]
fn a_program_that_asks_for_key_event_types_receives_repeats_and_releases() {
    use crate::app::tests::keystroke;
    use gpui_kit::{KeyDownEvent, KeyUpEvent};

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
    let mut pane_id = None;
    assert!(wait_until(window, |window| {
        pane_id = window.read(|app| {
            view.read(app)
                .active_session()?
                .workspaces()
                .first()
                .map(|workspace| {
                    workspace
                        .tabs()
                        .first()
                        .unwrap()
                        .focused_pane()
                        .unwrap()
                        .id()
                })
        });
        let Some(pane_id) = pane_id else {
            return false;
        };
        let focus = window.read(|app| {
            view.read(app)
                .panels
                .get(&(1, pane_id))
                .map(|panel| panel.read(app).focus_handle.clone())
        });
        window.debug_bounds(terminal_selector(pane_id)).is_some()
            && focus.is_some_and(|focus| window.update(|window, _| focus.is_focused(window)))
    }));
    let pane_id = pane_id.unwrap();
    let stroke = keystroke;

    // Disambiguation and event types (3): Ctrl+C pressed, held and let go is
    // CSI 99;5u, CSI 99;5:2u, CSI 99;5:3u, a press left unnumbered.
    read_key_bytes(window, &view, pane_id, "CONDR_EVENTS", 3, 25);
    window.simulate_keystrokes("ctrl-c");
    window.simulate_event(KeyDownEvent {
        keystroke: stroke("ctrl-c"),
        is_held: true,
        prefer_character_input: false,
    });
    window.simulate_event(KeyUpEvent {
        keystroke: stroke("ctrl-c"),
    });
    assert!(
        wait_until_event_driven(window, |window| {
            terminal_contains(
                window,
                &view,
                1,
                pane_id,
                "CONDR_EVENTS_BYTES_1b5b39393b35751b5b39393b353a32751b5b39393b353a3375",
            )
        }),
        "a program with kitty event types must receive the press, the repeat and the release"
    );

    // Disambiguation alone (1): the release adds nothing between Ctrl+C, CSI 99;5u, and
    // the Ctrl+Left that follows, CSI 1;5D.
    read_key_bytes(window, &view, pane_id, "CONDR_PRESSES", 1, 13);
    window.simulate_keystrokes("ctrl-c");
    window.simulate_event(KeyUpEvent {
        keystroke: stroke("ctrl-c"),
    });
    window.simulate_keystrokes("ctrl-left");
    assert!(
        wait_until_event_driven(window, |window| {
            terminal_contains(
                window,
                &view,
                1,
                pane_id,
                "CONDR_PRESSES_BYTES_1b5b39393b35751b5b313b3544",
            )
        }),
        "without kitty event types a release must reach the program as nothing"
    );

    // Cmd+C forwarded with nothing selected is released through the same record, and a
    // release whose press Condr kept (Cmd+1 picks the first Tab) reaches nothing: the
    // Ctrl+Left after it is the next byte.
    #[cfg(target_os = "macos")]
    {
        read_key_bytes(window, &view, pane_id, "CONDR_CMD", 3, 24);
        window.simulate_keystrokes("cmd-c");
        window.simulate_event(KeyUpEvent {
            keystroke: stroke("cmd-c"),
        });
        window.simulate_keystrokes("cmd-1");
        window.simulate_event(KeyUpEvent {
            keystroke: stroke("cmd-1"),
        });
        window.simulate_keystrokes("ctrl-left");
        assert!(
            wait_until_event_driven(window, |window| {
                terminal_contains(
                    window,
                    &view,
                    1,
                    pane_id,
                    "CONDR_CMD_BYTES_1b5b39393b39751b5b39393b393a33751b5b313b353a3144",
                )
            }),
            "Cmd+C's release must follow its press, and a kept press must have no release"
        );
    }
}

#[test]
fn closing_a_preedit_owner_discards_its_late_commit_before_accepting_new_input() {
    use gpui_kit::EntityInputHandler as _;
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            let mut session = Session::new();
            session.create_workspace(empty_root()).unwrap();
            let old_pane = session.workspaces()[0].tabs()[0]
                .focused_pane()
                .unwrap()
                .id();
            let next_pane = session
                .split_pane(old_pane, SplitDirection::Horizontal, 0.5)
                .unwrap();
            let connection = this.connection_mut(1).unwrap();
            connection
                .put_event(SessionEvent::LayoutChanged {
                    snapshot: session.snapshot(),
                    zoomed_panes: Vec::new(),
                })
                .unwrap();
            let (outgoing, received) = std::sync::mpsc::channel();
            connection.outbox.queue = Some(outgoing);
            this.sync_workspace_views();
            this.terminal_input.target = Some((1, old_pane));
            this.replace_and_mark_text_in_range(None, "old preedit", None, window, cx);
            assert_eq!(
                this.marked_text_for(1, old_pane)
                    .map(|marked| marked.text)
                    .as_deref(),
                Some("old preedit")
            );

            session.close_pane(old_pane).unwrap();
            this.connection_mut(1)
                .unwrap()
                .put_event(SessionEvent::LayoutChanged {
                    snapshot: session.snapshot(),
                    zoomed_panes: Vec::new(),
                })
                .unwrap();
            this.prune_dock_cache(1, cx);
            this.refresh_target_pane(1);
            assert_eq!(this.terminal_input.target, Some((1, next_pane)));
            assert!(
                this.terminal_input.composition.is_none(),
                "preedit text is released"
            );
            this.replace_text_in_range(None, "late old commit", window, cx);
            assert!(
                received.try_recv().is_err(),
                "the old IME must not write to the new Pane"
            );
            this.replace_text_in_range(None, "fresh input", window, cx);
            assert!(
                matches!(received.try_recv().unwrap(), ClientMessage::Terminal {
                pane_id, command: TerminalCommand::Text(text), ..
            } if pane_id == next_pane && text == "fresh input")
            );

            // A fresh preedit or an OS unmark also ends cancellation, including when
            // a replacement Device reuses the same Pane ID.
            for starts_preedit in [true, false] {
                this.replace_and_mark_text_in_range(None, "old device preedit", None, window, cx);
                this.clear_connection_gui_state(1, cx);
                this.terminal_input.target = Some((1, next_pane));
                if starts_preedit {
                    this.replace_and_mark_text_in_range(None, "new preedit", None, window, cx);
                } else {
                    this.unmark_text(window, cx);
                }
                this.replace_text_in_range(None, "new commit", window, cx);
                assert!(
                    matches!(received.try_recv().unwrap(), ClientMessage::Terminal {
                    pane_id, command: TerminalCommand::Text(text), ..
                } if pane_id == next_pane && text == "new commit")
                );
            }
        });
    });
}

/// ADR 0065: a Pane draws the images its view places, in their layers and at this window's
/// cells, and nothing for one not yet fetched.
#[test]
fn placed_images_are_prepared_in_their_layers_at_the_windows_cells() {
    use crate::terminal_element::TerminalImages;
    use condr_core::{TerminalImageKey, TerminalImageLayer, TerminalImagePlacement};
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let (fetched, missing) = (TerminalImageKey([1; 32]), TerminalImageKey([2; 32]));
    window.update(|_, cx| {
        let images = cx.default_global::<TerminalImages>();
        images.claim([fetched], 1);
        let pixels = image::RgbaImage::new(4, 4);
        images.finish(
            fetched,
            Some(std::sync::Arc::new(gpui_kit::RenderImage::new([
                image::Frame::new(pixels),
            ]))),
        );
    });
    let placement = |image, layer, column| TerminalImagePlacement {
        image,
        image_width: 4,
        image_height: 4,
        layer,
        z: 0,
        row: 0,
        column,
        offset_x: 0,
        offset_y: 0,
        width: 4,
        height: 4,
        source_x: 0,
        source_y: 0,
        source_width: 4,
        source_height: 4,
    };
    let blank = TerminalCell {
        text: " ".into(),
        foreground: TerminalColor::Default,
        background: TerminalColor::Default,
        underline_color: TerminalColor::Default,
        flags: 0,
        hyperlink: None,
    };
    // The VT's cells are twice this window's, as a 2× sizing window reports them.
    let terminal = TerminalView {
        selection: None,
        revision: 1,
        size: TerminalSize::new(2, 4),
        display_offset: 0,
        history_rows: 0,
        search: Default::default(),
        mouse_tracking: TerminalMouseTracking::None,
        cells: vec![blank; 8],
        cursor: None,
        images: vec![
            placement(fetched, TerminalImageLayer::BelowText, 0),
            placement(fetched, TerminalImageLayer::AboveText, 2),
            placement(missing, TerminalImageLayer::AboveText, 3),
        ],
    };
    let cell_width = std::cell::Cell::new(px(0.));
    let render_cache = Rc::new(RefCell::new(TerminalRenderCache::default()));
    let mut draw = |terminal: &TerminalView| {
        window
            .draw(
                point(px(0.), px(0.)),
                size(px(200.), px(40.)),
                |window, cx| {
                    let style = window.text_style();
                    let font_size = style.font_size.to_pixels(window.rem_size());
                    cell_width.set(
                        window
                            .text_system()
                            .shape_line(
                                "M".into(),
                                font_size,
                                &[gpui_kit::TextRun {
                                    len: 1,
                                    font: style.font(),
                                    color: style.color,
                                    background_color: None,
                                    underline: None,
                                    strikethrough: None,
                                }],
                                None,
                            )
                            .width()
                            .max(px(1.)),
                    );
                    let mut terminal = terminal.clone();
                    terminal.size.cell_width = (cell_width.get().as_f32() * 2.).round() as u16;
                    terminal.size.cell_height = 2;
                    TerminalElement::new(
                        view.clone(),
                        TerminalElementProps {
                            focus_handle: cx.focus_handle(),
                            connection_key: 1,
                            pane_id: condr_core::PaneId::from_u64(1),
                            terminal: std::sync::Arc::new(terminal),
                            marked_text: None,
                            selection: None,
                            hovered_link: None,
                            runtime_epoch: None,
                            cursor_blink_hidden: false,
                            render_cache: Rc::clone(&render_cache),
                            scroll_remainder: Rc::new(RefCell::new(point(0., 0.))),
                            scrollbar: crate::terminal_element::TerminalScrollbar::new(px(5.)),
                        },
                    )
                },
            )
            .1
    };
    let prepaint = draw(&terminal);
    let layers: Vec<_> = prepaint.images.iter().map(|image| image.layer).collect();
    assert_eq!(
        layers,
        [TerminalImageLayer::BelowText, TerminalImageLayer::AboveText],
        "the unfetched image draws nothing"
    );
    let above = &prepaint.images[1];
    assert_eq!(above.destination.origin.x, cell_width.get() * 2.);
    let expected = 4. * cell_width.get().as_f32() / (cell_width.get().as_f32() * 2.).round();
    assert!((above.destination.size.width.as_f32() - expected).abs() < 0.01);

    // An animation's next frame, not fetched yet, keeps the last one on screen.
    let mut next = terminal.clone();
    next.images[1].image = TerminalImageKey([3; 32]);
    let prepaint = draw(&next);
    assert_eq!(prepaint.images.len(), 2, "the last frame stays");
}

/// A terminal Pane's header splits it right and down, and its split and zoom buttons
/// step aside only when they would squeeze the title: a long title in a narrow Pane, not
/// a short one there, nor a long one in a wide Pane.
#[cfg(unix)]
#[test]
fn pane_header_buttons_split_and_step_aside_for_the_title() {
    let _serial_guard = acquire_visual_test_lock();
    let root = TestDirectory::new("pane-header-buttons");
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let (_, tab_id, pane) = super::dock::create_workspace(window, &view, &root);
    let button = |name: &str| leaked_selector(format!("terminal-pane-{name}-{}", pane.as_u64()));
    let panes = |window: &mut VisualTestContext| {
        window.read(|app| {
            let session = view.read(app).active_session()?;
            Some(session.tab(tab_id)?.panes().len())
        })
    };
    for (name, count) in [("split-right", 2), ("split-down", 3)] {
        window.update(|window, cx| _ = window.draw(cx));
        let bounds = window
            .debug_bounds(button(name))
            .expect("the header shows it");
        window.simulate_click(bounds.center(), Modifiers::default());
        assert!(
            wait_until(window, |window| panes(window) == Some(count)),
            "{name} splits the Pane"
        );
    }

    assert!(wait_until(window, |window| {
        window.read(|app| {
            view.read(app)
                .connection(1)
                .and_then(|connection| connection.model.terminals().get(&pane))
                .is_some_and(|terminal| {
                    terminal
                        .view
                        .cells
                        .iter()
                        .any(|cell| !cell.text.trim().is_empty())
                })
        })
    }));
    let type_text = |window: &mut VisualTestContext, text: String| {
        window.update(|_, cx| {
            view.update(cx, |this, _| {
                this.terminal_command(1, pane, TerminalCommand::Text(text));
            });
        });
    };
    let titled = |window: &mut VisualTestContext, title: &str| {
        assert!(
            wait_until(window, |window| {
                window.read(|app| {
                    view.read(app)
                        .connection(1)
                        .and_then(|connection| connection.pane_title(pane))
                        .is_some_and(|shown| shown == title)
                })
            }),
            "the Pane is titled {title}"
        );
    };
    let shown = |window: &mut VisualTestContext, expected: bool| {
        wait_until(window, |window| {
            window.update(|window, cx| _ = window.draw(cx));
            window.debug_bounds(button("menu")).is_some()
                && ["split-right", "split-down", "zoom"]
                    .iter()
                    .all(|name| window.debug_bounds(button(name)).is_some() == expected)
        })
    };
    // One command sets both titles, the second once it reads a line: no prompt comes
    // between for the shell to retitle the Pane, and no Ctrl-C for bash to drop the
    // rest of the line after.
    let long = "a_title_long_enough_that_a_narrow_pane_cannot_show_it_beside_its_buttons";
    type_text(
        window,
        format!("printf '\\033]2;%s\\007' {long}; read line; printf '\\033]2;x\\007'; cat\r"),
    );
    titled(window, long);
    let viewport = window.update(|window, _| window.viewport_size());
    let header = leaked_selector(format!("terminal-pane-header-{}", pane.as_u64()));
    let resize = |window: &mut VisualTestContext, width: f32| {
        window.simulate_resize(size(px(width), viewport.height));
        // The Dock lays out from the frame before, and the buttons follow a frame later.
        let mut last = None;
        assert!(wait_until(window, |window| {
            window.update(|window, cx| _ = window.draw(cx));
            let now = window.debug_bounds(header).map(|bounds| bounds.size.width);
            std::mem::replace(&mut last, now) == now
        }));
        window.update(|window, cx| _ = window.draw(cx));
    };
    assert!(
        shown(window, true),
        "a wide Pane keeps its buttons beside a long title"
    );
    // The Pane about 300px wide: the title cut short, but left more than 8rem.
    resize(window, 900.);
    assert!(
        shown(window, true),
        "and a Pane that only cuts the title short"
    );
    // About 200px: they would leave it less.
    resize(window, 700.);
    assert!(
        shown(window, false),
        "a narrow Pane gives a long title their room"
    );
    type_text(window, "\r".into());
    titled(window, "x");
    assert!(shown(window, true), "and keeps them beside a short one");
}
