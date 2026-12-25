use super::*;
use condr_core::protocol::{EncodedPayload, Reply, encode_pane_terminal_frame};
use condr_core::{Session, TerminalCell, TerminalColor, TerminalMouseTracking, TerminalSize};

fn terminal_cell(text: &str) -> TerminalCell {
    TerminalCell {
        text: text.into(),
        foreground: TerminalColor::Default,
        background: TerminalColor::Default,
        underline_color: TerminalColor::Default,
        flags: 0,
        hyperlink: None,
    }
}

fn terminal_hyperlink_budgets(
    terminals: &mut std::collections::HashMap<condr_core::PaneId, ClientTerminal>,
) -> std::collections::HashMap<condr_core::PaneId, TerminalHyperlinkBudget> {
    terminals
        .iter_mut()
        .map(|(&pane_id, terminal)| {
            (
                pane_id,
                TerminalHyperlinkBudget::new(std::sync::Arc::make_mut(&mut terminal.view)),
            )
        })
        .collect()
}

fn terminal_view(revision: u64, text: &str) -> TerminalView {
    let cells = text
        .chars()
        .map(|character| terminal_cell(&character.to_string()))
        .collect::<Vec<_>>();
    TerminalView {
        selection: None,
        revision,
        size: TerminalSize::new(1, u16::try_from(cells.len()).unwrap()),
        display_offset: 0,
        history_rows: 0,
        search: Default::default(),
        mouse_tracking: TerminalMouseTracking::None,
        cells,
        cursor: None,
        images: Vec::new(),
    }
}

fn pane_id() -> condr_core::PaneId {
    let mut session = Session::new();
    session
        .create_workspace(std::env::temp_dir())
        .expect("Workspace capacity");
    session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id()
}

#[test]
fn terminal_frame_chunks_survive_metadata_and_activation_interleaving_until_complete() {
    let mut session = Session::new();
    let workspace_id = session.create_workspace(std::env::temp_dir()).unwrap();
    let tab_id = session.workspace(workspace_id).unwrap().tabs()[0].id();
    let pane_id = pane_id();
    let expected = PaneTerminalFrame {
        pane_id,
        frame: TerminalViewFrame::Full(terminal_view(7, "chunked")),
    };
    let payload = encode_pane_terminal_frame(&expected).unwrap();
    let midpoint = payload.len() / 2;
    let chunks = [&payload[..midpoint], &payload[midpoint..]];
    for interleaved in [
        ServerMessage::TerminalClipboard {
            pane_id,
            text: "copied between chunks".into(),
        },
        ServerMessage::Reply(Reply {
            id: 3,
            outcome: Ok(EncodedPayload::default()),
            more: true,
        }),
        ServerMessage::Event {
            server_id: ServerId(1),
            session_id: SessionId(1),
            sequence: 1,
            event: SessionEvent::TerminalTitleChanged {
                pane_id,
                title: Some("title between chunks".into()),
            },
        },
        ServerMessage::Event {
            server_id: ServerId(1),
            session_id: SessionId(1),
            sequence: 1,
            event: SessionEvent::CommandRunningChanged {
                pane_id,
                running: true,
            },
        },
        ServerMessage::Event {
            server_id: ServerId(1),
            session_id: SessionId(1),
            sequence: 1,
            event: SessionEvent::Activated {
                workspace_id,
                tab_id: Some(tab_id),
            },
        },
        ServerMessage::Event {
            server_id: ServerId(1),
            session_id: SessionId(1),
            sequence: 1,
            event: SessionEvent::Activated {
                workspace_id,
                tab_id: None,
            },
        },
    ] {
        let mut assembly = None;
        for (chunk_index, payload) in chunks.iter().enumerate() {
            let assembled = assemble_terminal_frame_chunk(
                &mut assembly,
                TerminalFrameChunk {
                    server_id: ServerId(1),
                    session_id: SessionId(1),
                    pane_id,
                    revision: 7,
                    chunk_index: chunk_index as u32,
                    chunk_count: 2,
                    payload: payload.to_vec(),
                },
                None,
            )
            .unwrap();
            if chunk_index == 0 {
                assert!(assembled.is_none());
                assert!(enforce_terminal_chunk_reliable_fence(&mut assembly, &interleaved).is_ok());
                assert!(assembly.is_some());
            } else {
                assert_eq!(assembled, Some(expected.clone()));
            }
        }
        assert!(assembly.is_none());
    }
}

#[test]
fn terminal_chunk_identity_mismatch_aborts_the_in_progress_record() {
    let pane_id = pane_id();
    let mut assembly = None;
    assemble_terminal_frame_chunk(
        &mut assembly,
        TerminalFrameChunk {
            server_id: ServerId(1),
            session_id: SessionId(2),
            pane_id,
            revision: 7,
            chunk_index: 0,
            chunk_count: 2,
            payload: vec![1],
        },
        None,
    )
    .unwrap();

    let mismatched = TerminalFrameChunk {
        server_id: ServerId(9),
        session_id: SessionId(2),
        pane_id,
        revision: 7,
        chunk_index: 1,
        chunk_count: 2,
        payload: vec![2],
    };
    assert!(
        terminal_chunk_identity_matches(&mut assembly, &mismatched, ServerId(1), SessionId(2))
            .is_err()
    );
    assert!(assembly.is_none());
}

#[test]
fn reliable_message_is_a_terminal_chunk_protocol_fence() {
    let pane_id = pane_id();
    for reliable in [
        ServerMessage::Subscribed {
            server_id: ServerId(1),
            session_id: SessionId(2),
            sequence: 1,
        },
        ServerMessage::Event {
            server_id: ServerId(1),
            session_id: SessionId(2),
            sequence: 1,
            event: SessionEvent::LayoutChanged {
                snapshot: Session::new().snapshot(),
                zoomed_panes: Vec::new(),
            },
        },
    ] {
        let mut assembly = None;
        assemble_terminal_frame_chunk(
            &mut assembly,
            TerminalFrameChunk {
                server_id: ServerId(1),
                session_id: SessionId(2),
                pane_id,
                revision: 7,
                chunk_index: 0,
                chunk_count: 2,
                payload: vec![1],
            },
            None,
        )
        .unwrap();

        assert!(enforce_terminal_chunk_reliable_fence(&mut assembly, &reliable).is_err());
        assert!(assembly.is_none());
    }
}

#[test]
fn terminal_frame_batch_is_atomic_when_a_later_pane_has_a_gap() {
    let first_pane = pane_id();
    let second_pane = pane_id();
    let first_view = terminal_view(1, "a");
    let second_view = terminal_view(1, "b");
    let mut terminals = std::collections::HashMap::from([
        (
            first_pane,
            ClientTerminal {
                view: std::sync::Arc::new(first_view.clone()),
            },
        ),
        (
            second_pane,
            ClientTerminal {
                view: std::sync::Arc::new(second_view.clone()),
            },
        ),
    ]);
    let batch = vec![
        PaneTerminalFrame {
            pane_id: first_pane,
            frame: TerminalViewFrame::Delta(TerminalViewDelta {
                selection: None,
                base_revision: 1,
                revision: 2,
                display_offset: 0,
                history_rows: 0,
                search: None,
                mouse_tracking: TerminalMouseTracking::None,
                cursor: None,
                runs: vec![TerminalCellRun {
                    start: 0,
                    cells: vec![terminal_cell("x")],
                }],
                images: None,
            }),
        },
        PaneTerminalFrame {
            pane_id: second_pane,
            frame: TerminalViewFrame::Delta(TerminalViewDelta {
                selection: None,
                base_revision: 99,
                revision: 100,
                display_offset: 0,
                history_rows: 0,
                search: None,
                mouse_tracking: TerminalMouseTracking::None,
                cursor: None,
                runs: vec![TerminalCellRun {
                    start: 0,
                    cells: vec![terminal_cell("y")],
                }],
                images: None,
            }),
        },
    ];
    let mut terminal_hyperlinks = terminal_hyperlink_budgets(&mut terminals);

    assert!(apply_terminal_frame_batch(&mut terminals, &mut terminal_hyperlinks, batch).is_err());
    assert_eq!(*terminals[&first_pane].view, first_view);
    assert_eq!(*terminals[&second_pane].view, second_view);
}

#[test]
fn terminal_frame_batch_bounds_hyperlinks_across_retained_deltas() {
    let pane_id = pane_id();
    let mut terminals = std::collections::HashMap::from([(
        pane_id,
        ClientTerminal {
            view: std::sync::Arc::new(terminal_view(1, "x")),
        },
    )]);
    let mut terminal_hyperlinks = terminal_hyperlink_budgets(&mut terminals);
    let mut linked = terminal_cell("x");
    linked.hyperlink = Some("x".repeat(8 * 1024 + 1).into());

    apply_terminal_frame_batch(
        &mut terminals,
        &mut terminal_hyperlinks,
        vec![PaneTerminalFrame {
            pane_id,
            frame: TerminalViewFrame::Delta(TerminalViewDelta {
                selection: None,
                base_revision: 1,
                revision: 2,
                display_offset: 0,
                history_rows: 0,
                search: None,
                mouse_tracking: TerminalMouseTracking::None,
                cursor: None,
                runs: vec![TerminalCellRun {
                    start: 0,
                    cells: vec![linked],
                }],
                images: None,
            }),
        }],
    )
    .unwrap();

    assert!(terminals[&pane_id].view.cells[0].hyperlink.is_none());
}

#[test]
fn terminal_frame_batch_canonicalizes_links_across_retained_deltas() {
    let pane_id = pane_id();
    let uri = "https://example.com/a-long-target-shared-across-deltas";
    let mut view = terminal_view(1, "ab");
    view.cells[0].hyperlink = Some(uri.into());
    let mut terminals = std::collections::HashMap::from([(
        pane_id,
        ClientTerminal {
            view: std::sync::Arc::new(view),
        },
    )]);
    let mut terminal_hyperlinks = terminal_hyperlink_budgets(&mut terminals);
    let mut linked = terminal_cell("b");
    linked.hyperlink = Some(uri.into());

    apply_terminal_frame_batch(
        &mut terminals,
        &mut terminal_hyperlinks,
        vec![PaneTerminalFrame {
            pane_id,
            frame: TerminalViewFrame::Delta(TerminalViewDelta {
                selection: None,
                base_revision: 1,
                revision: 2,
                display_offset: 0,
                history_rows: 0,
                search: None,
                mouse_tracking: TerminalMouseTracking::None,
                cursor: None,
                runs: vec![TerminalCellRun {
                    start: 1,
                    cells: vec![linked],
                }],
                images: None,
            }),
        }],
    )
    .unwrap();

    let view = &terminals[&pane_id].view;
    assert_eq!(
        view.cells[0].hyperlink.as_ref().unwrap().as_ptr(),
        view.cells[1].hyperlink.as_ref().unwrap().as_ptr()
    );
}

#[test]
fn visual_slot_composes_pending_deltas_into_one_signal() {
    let pane_id = pane_id();
    let slot = TerminalVisualSlot::default();
    let batch = |frame| TerminalFrameBatch {
        server_id: ServerId(1),
        session_id: SessionId(2),
        panes: vec![PaneTerminalFrame { pane_id, frame }],
    };
    let uri = "https://example.com/a-long-target-shared-across-pending-deltas";
    let mut first_cell = terminal_cell("X");
    first_cell.hyperlink = Some(uri.into());
    let mut second_cell = terminal_cell("Y");
    second_cell.hyperlink = Some(uri.into());
    let first = TerminalViewDelta {
        selection: None,
        base_revision: 1,
        revision: 2,
        display_offset: 0,
        history_rows: 0,
        search: None,
        mouse_tracking: TerminalMouseTracking::None,
        cursor: None,
        runs: vec![TerminalCellRun {
            start: 1,
            cells: vec![first_cell],
        }],
        images: None,
    };
    let second = TerminalViewDelta {
        selection: None,
        base_revision: 2,
        revision: 3,
        display_offset: 0,
        history_rows: 0,
        search: None,
        mouse_tracking: TerminalMouseTracking::None,
        cursor: None,
        runs: vec![TerminalCellRun {
            start: 2,
            cells: vec![second_cell],
        }],
        images: None,
    };

    assert_eq!(
        slot.publish(batch(TerminalViewFrame::Delta(first)))
            .unwrap(),
        Some(0)
    );
    assert_eq!(
        slot.publish(batch(TerminalViewFrame::Delta(second)))
            .unwrap(),
        None
    );
    let mut view = terminal_view(1, "abcd");
    let pending = slot.take(0).unwrap();
    assert_eq!(pending.panes.len(), 1);
    view.apply_frame(pending.panes.into_iter().next().unwrap().frame)
        .unwrap();
    assert_eq!(view.revision, 3);
    assert_eq!(view.cells[1].text.as_str(), "X");
    assert_eq!(view.cells[2].text.as_str(), "Y");
    assert_eq!(
        view.cells[1].hyperlink.as_ref().unwrap().as_ptr(),
        view.cells[2].hyperlink.as_ref().unwrap().as_ptr()
    );
}

#[test]
fn visual_slot_publish_is_atomic_across_panes() {
    let first_pane = pane_id();
    let second_pane = pane_id();
    let slot = TerminalVisualSlot::default();
    let batch = |panes| TerminalFrameBatch {
        server_id: ServerId(1),
        session_id: SessionId(2),
        panes,
    };
    let delta = |base_revision, text| {
        TerminalViewFrame::Delta(TerminalViewDelta {
            selection: None,
            base_revision,
            revision: base_revision + 1,
            display_offset: 0,
            history_rows: 0,
            search: None,
            mouse_tracking: TerminalMouseTracking::None,
            cursor: None,
            runs: vec![TerminalCellRun {
                start: 0,
                cells: vec![terminal_cell(text)],
            }],
            images: None,
        })
    };

    assert_eq!(
        slot.publish(batch(vec![
            PaneTerminalFrame {
                pane_id: first_pane,
                frame: TerminalViewFrame::Full(terminal_view(1, "a")),
            },
            PaneTerminalFrame {
                pane_id: second_pane,
                frame: TerminalViewFrame::Full(terminal_view(1, "b")),
            },
        ]))
        .unwrap(),
        Some(0)
    );

    // The first pane merges cleanly; the second pane's delta does not match its base.
    assert!(
        slot.publish(batch(vec![
            PaneTerminalFrame {
                pane_id: first_pane,
                frame: delta(1, "x"),
            },
            PaneTerminalFrame {
                pane_id: second_pane,
                frame: delta(5, "y"),
            },
        ]))
        .is_err()
    );
    {
        let state = slot.state.lock().unwrap();
        assert_eq!(state.generation, 0);
        assert!(state.signaled);
        let pending = state.pending.as_ref().unwrap();
        assert_eq!(pending.panes.len(), 2);
        assert!(matches!(
            &pending.panes[&first_pane],
            TerminalViewFrame::Full(view) if view.revision == 1 && view.cells[0].text == "a"
        ));
        assert!(matches!(
            &pending.panes[&second_pane],
            TerminalViewFrame::Full(view) if view.revision == 1 && view.cells[0].text == "b"
        ));
    }
    let taken = slot.take(0).unwrap();
    assert_eq!(taken.panes.len(), 2);
    assert!(taken.panes.iter().all(|pane| matches!(
        &pane.frame,
        TerminalViewFrame::Full(view) if view.revision == 1
    )));
}

#[test]
fn bootstrap_generation_discards_an_old_visual_signal() {
    let pane_id = pane_id();
    let slot = TerminalVisualSlot::default();
    let batch = |revision, text| TerminalFrameBatch {
        server_id: ServerId(1),
        session_id: SessionId(2),
        panes: vec![PaneTerminalFrame {
            pane_id,
            frame: TerminalViewFrame::Full(terminal_view(revision, text)),
        }],
    };

    assert_eq!(slot.publish(batch(1, "old")).unwrap(), Some(0));
    slot.advance();
    assert_eq!(slot.publish(batch(2, "new")).unwrap(), Some(1));
    assert!(slot.take(0).is_none());
    let current = slot.take(1).unwrap();
    assert!(matches!(
        &current.panes[0].frame,
        TerminalViewFrame::Full(view) if view.revision == 2
    ));
}

#[test]
fn delta_composition_keeps_later_cell_values_and_latest_metadata() {
    let previous = TerminalViewDelta {
        selection: None,
        base_revision: 4,
        revision: 5,
        display_offset: 0,
        history_rows: 0,
        search: None,
        mouse_tracking: TerminalMouseTracking::None,
        cursor: None,
        runs: vec![TerminalCellRun {
            start: 1,
            cells: vec![terminal_cell("A"), terminal_cell("B")],
        }],
        images: None,
    };
    let next = TerminalViewDelta {
        selection: None,
        base_revision: 5,
        revision: 6,
        display_offset: 3,
        history_rows: 0,
        search: None,
        mouse_tracking: TerminalMouseTracking::None,
        cursor: None,
        runs: vec![TerminalCellRun {
            start: 2,
            cells: vec![terminal_cell("C")],
        }],
        images: None,
    };

    let merged = merge_terminal_deltas(previous, next).unwrap();
    assert_eq!((merged.base_revision, merged.revision), (4, 6));
    assert_eq!(merged.display_offset, 3);
    assert_eq!(merged.runs.len(), 1);
    assert_eq!(merged.runs[0].start, 1);
    assert_eq!(merged.runs[0].cells[0].text.as_str(), "A");
    assert_eq!(merged.runs[0].cells[1].text.as_str(), "C");
}

/// ADR 0041: a record for a Pane outside the watched set is checked for order and dropped,
/// and so is the rest of one whose Pane left the set, even if it returns before the end.
#[test]
fn a_record_for_an_unwatched_pane_is_read_to_its_end_and_dropped() {
    let pane_id = pane_id();
    let payload = encode_pane_terminal_frame(&PaneTerminalFrame {
        pane_id,
        frame: TerminalViewFrame::Full(terminal_view(7, "chunked")),
    })
    .unwrap();
    let third = payload.len().div_ceil(3);
    let chunks = payload.chunks(third).collect::<Vec<_>>();
    let chunk = |chunk_index: usize| TerminalFrameChunk {
        server_id: ServerId(1),
        session_id: SessionId(1),
        pane_id,
        revision: 7,
        chunk_index: chunk_index as u32,
        chunk_count: chunks.len() as u32,
        payload: chunks[chunk_index].to_vec(),
    };
    let nothing = std::collections::HashSet::new();
    let only = std::collections::HashSet::from([pane_id]);

    let mut assembly = None;
    for index in 0..chunks.len() {
        let assembled = assemble_terminal_frame_chunk(&mut assembly, chunk(index), Some(&nothing));
        assert_eq!(assembled, Ok(None));
    }
    assert!(
        assembly.is_none(),
        "the dropped record ends with its last chunk"
    );

    let watched = [Some(&only), Some(&nothing), Some(&only)];
    for (index, watched) in watched.into_iter().enumerate() {
        let assembled = assemble_terminal_frame_chunk(&mut assembly, chunk(index), watched);
        assert_eq!(assembled, Ok(None), "chunk {index}");
    }
    assert!(assembly.is_none());

    // Out of order is still out of order.
    assert!(assemble_terminal_frame_chunk(&mut assembly, chunk(1), Some(&nothing)).is_err());
}
