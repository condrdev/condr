use super::*;
#[cfg(target_os = "linux")]
use condr_core::{
    TerminalModifiers, TerminalMouseButton, TerminalMouseEvent, TerminalMousePosition,
};

#[cfg(any(target_os = "linux", target_os = "windows"))]
#[test]
fn a_client_can_acknowledge_attention_while_terminal_is_closing() {
    let (handle, endpoint, thread) = start();
    let mut stream = connect_and_bootstrap(&endpoint);
    let (server_id, session_id, pane_id) = {
        let mut state = handle.state.lock().unwrap();
        state
            .session
            .create_workspace(empty_root())
            .expect("Workspace capacity");
        let pane_id = state.session.workspaces()[0].tabs()[0]
            .focused_pane()
            .unwrap()
            .id();
        state.terminals.mark(pane_id, Some(TerminalPhase::Closing));
        state.terminals.set_attention(pane_id, true);
        (state.server_id, state.session_id, pane_id)
    };

    send_terminal(
        &mut stream,
        server_id,
        session_id,
        pane_id,
        TerminalCommand::Focus(true),
    );
    condr_core::protocol::write_message(
        &mut stream,
        &ClientMessage::Ping {
            server_id,
            nonce: 7,
        },
    )
    .unwrap();
    assert!(matches!(
        condr_core::protocol::read_message::<_, ServerMessage>(&mut stream).unwrap(),
        ServerMessage::Pong { nonce: 7, .. }
    ));
    {
        let state = handle.state.lock().unwrap();
        assert_eq!(state.focused_terminal.map(|(pane, _)| pane), Some(pane_id));
        assert!(!state.terminals.attention(pane_id));
    }

    handle.stop();
    drop(stream);
    thread.join().unwrap().unwrap();
}

/// A mark holds against the look of the Client that made it, which may have the Pane in
/// front of it, until that Client says it is read; anyone else's look reads it, and only a
/// finished Agent takes one (ADR 0118).
#[test]
fn a_done_marked_unread_is_read_by_another_client_or_by_saying_so() {
    let (handle, endpoint, thread) = start();
    let mut marker = ClientConnection::connect(&endpoint, "desktop").unwrap();
    let mut phone = ClientConnection::connect(&endpoint, "phone").unwrap();
    let pane_id = PaneId::from_u64(3);
    let agent = |state| condr_core::AgentSnapshot {
        session_id: None,
        kind: condr_core::AgentKind::Codex,
        state,
        detail: None,
    };
    let set = |state| {
        let mut server = handle.state.lock().unwrap();
        server.agents.insert(pane_id, agent(state));
    };
    let unseen = || handle.state.lock().unwrap().agent_unseen.contains(&pane_id);
    let mark = |client: &mut ClientConnection, unread| {
        let request = condr_core::protocol::AgentUnread { pane_id, unread };
        client
            .agent(condr_core::protocol::AgentRequest::SetAgentUnread(request))
            .unwrap()
            .map(|_| ())
    };
    let look = |client: &mut ClientConnection| {
        client.looking(Some(pane_id)).unwrap();
        // Answered on the same loop, so the Server has read what came before it.
        let _ = client.read_pane(pane_id, 1).unwrap();
    };

    set(condr_core::AgentState::Working);
    assert_eq!(
        mark(&mut marker, true).unwrap_err().kind,
        condr_core::protocol::kind::INVALID_AGENT_STATE
    );
    set(condr_core::AgentState::Done);
    look(&mut marker);
    mark(&mut marker, true).unwrap();
    look(&mut marker);
    assert!(unseen(), "its own look, which it may never have left");
    mark(&mut marker, false).unwrap();
    assert!(!unseen());

    mark(&mut marker, true).unwrap();
    look(&mut phone);
    assert!(!unseen(), "read on another Client");
    // Nothing of the mark is left to hold a later Done.
    handle.state.lock().unwrap().set_agent_unseen(pane_id, true);
    look(&mut marker);
    assert!(!unseen());

    // The mark outlives its connection, whose next look is a new one.
    mark(&mut marker, true).unwrap();
    drop(marker);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !handle.state.lock().unwrap().marked_unread.is_empty() {
        assert!(Instant::now() < deadline, "the mark's maker is let go");
        thread::sleep(Duration::from_millis(5));
    }
    assert!(unseen());

    handle.stop();
    drop(phone);
    thread.join().unwrap().unwrap();
}

/// A Pane that closes or exits races what the Client is still sending it: its focus
/// bookkeeping, the pointer over it, the release of the key that ended it. The event saying
/// so has not reached the Client yet, so none of that is an error to show; `SendInput`,
/// which the CLI types with, still says why it was refused.
#[test]
fn input_racing_a_pane_that_closed_or_exited_is_no_error() {
    let (handle, endpoint, thread) = start();
    let mut stream = connect_and_bootstrap(&endpoint);
    let (server_id, session_id, exited) = {
        let mut state = handle.state.lock().unwrap();
        state
            .session
            .create_workspace(empty_root())
            .expect("Workspace capacity");
        let exited = state.session.workspaces()[0].tabs()[0]
            .focused_pane()
            .unwrap()
            .id();
        state.terminals.mark(exited, Some(TerminalPhase::Exited));
        (state.server_id, state.session_id, exited)
    };
    let closed = PaneId::from_u64(424_242);

    for pane_id in [closed, exited] {
        for command in [
            TerminalCommand::Focus(false),
            TerminalCommand::Focus(true),
            TerminalCommand::Resize(TerminalSize::new(8, 120)),
            TerminalCommand::Text("ls".into()),
        ] {
            send_terminal(&mut stream, server_id, session_id, pane_id, command);
        }
    }
    condr_core::protocol::write_message(
        &mut stream,
        &ClientMessage::Ping {
            server_id,
            nonce: 9,
        },
    )
    .unwrap();
    let answered = read_server(&mut stream);
    assert!(
        matches!(answered, ServerMessage::Pong { nonce: 9, .. }),
        "{answered:?}"
    );

    handle.stop();
    drop(stream);
    thread.join().unwrap().unwrap();
}

/// Without Session control every Client may focus a Pane: the last report wins, the
/// previous holder's late unfocus cannot take it back, and leaving gives it up (ADR 0036).
#[test]
fn focus_follows_the_last_client_and_ends_when_it_leaves() {
    let (handle, endpoint, thread) = start();
    let mut first = connect_and_bootstrap(&endpoint);
    let mut second = connect_and_bootstrap(&endpoint);
    let (server_id, session_id, pane_id) = {
        let mut state = handle.state.lock().unwrap();
        state
            .session
            .create_workspace(empty_root())
            .expect("Workspace capacity");
        let pane_id = state.session.workspaces()[0].tabs()[0]
            .focused_pane()
            .unwrap()
            .id();
        // Focus is recorded for a closing Pane without a PTY behind it.
        state.terminals.mark(pane_id, Some(TerminalPhase::Closing));
        (state.server_id, state.session_id, pane_id)
    };
    let focus = |stream: &mut EndpointStream, focused: bool, nonce: u64| {
        send_terminal(
            stream,
            server_id,
            session_id,
            pane_id,
            TerminalCommand::Focus(focused),
        );
        condr_core::protocol::write_message(stream, &ClientMessage::Ping { server_id, nonce })
            .unwrap();
        assert!(matches!(
            read_server(stream),
            ServerMessage::Pong { nonce: answered, .. } if answered == nonce
        ));
    };
    let focused = || {
        handle
            .state
            .lock()
            .unwrap()
            .focused_terminal
            .map(|(pane, _)| pane)
    };

    focus(&mut first, true, 1);
    focus(&mut second, true, 2);
    focus(&mut first, false, 3);
    assert_eq!(focused(), Some(pane_id), "a stale unfocus is ignored");
    {
        let state = handle.state.lock().unwrap();
        assert_eq!(
            state.sizing_client,
            state.focused_terminal.map(|(_, client)| client),
            "the last Client to focus sizes the terminals"
        );
    }

    drop(second);
    let deadline = Instant::now() + Duration::from_secs(5);
    while focused().is_some() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(
        focused(),
        None,
        "the holder's focus ends with its connection"
    );
    assert_eq!(handle.state.lock().unwrap().sizing_client, None);

    handle.stop();
    drop(first);
    thread.join().unwrap().unwrap();
}

/// ADR 0115: the Pane a Client looks at is its connection's: one naming another Session is
/// refused, and leaving ends it.
#[test]
fn looking_at_a_pane_ends_when_the_client_leaves() {
    let (handle, endpoint, thread) = start();
    let mut client = ClientConnection::connect(&endpoint, "phone").unwrap();
    let pane_id = PaneId::from_u64(3);
    handle.state.lock().unwrap().set_agent_unseen(pane_id, true);
    client.looking(Some(pane_id)).unwrap();
    // Answered on the same loop, so the Server has read what came before it.
    let _ = client.read_pane(pane_id, 1).unwrap();
    {
        let state = handle.state.lock().unwrap();
        assert!(state.is_looked_at(pane_id));
        assert!(!state.agent_unseen.contains(&pane_id));
    }

    let mut stream = connect_and_bootstrap(&endpoint);
    let stale = ClientMessage::Looking {
        server_id: handle.server_id(),
        session_id: SessionId(99),
        pane: Some(PaneId::from_u64(4)),
    };
    condr_core::protocol::write_message(&mut stream, &stale).unwrap();
    assert!(matches!(
        read_server(&mut stream),
        ServerMessage::Error { message } if message == "unknown Session"
    ));
    assert_eq!(handle.state.lock().unwrap().looking.len(), 1);

    drop(client);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !handle.state.lock().unwrap().looking.is_empty() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
    assert!(!handle.state.lock().unwrap().is_looked_at(pane_id));

    handle.stop();
    drop(stream);
    thread.join().unwrap().unwrap();
}

#[test]
fn a_phone_looking_away_lets_any_client_resize() {
    let (handle, endpoint, thread) = start();
    let mut stream = connect_and_bootstrap(&endpoint);
    let mut observer = connect_and_bootstrap(&endpoint);
    let server_id = handle.server_id();
    let session_id = handle.state.lock().unwrap().session_id;
    subscribe(&mut stream, session_id, 0);
    subscribe(&mut observer, session_id, 0);

    condr_core::protocol::write_message(
        &mut stream,
        &ClientMessage::Layout {
            server_id,
            session_id,
            request_id: 1,
            command: LayoutCommand::CreateWorkspace {
                name: None,
                root_directory: empty_root(),
            },
        },
    )
    .unwrap();
    let message = wait_for_message(&mut stream, |message| {
        matches!(
            message,
            ServerMessage::Event {
                event: SessionEvent::LayoutChanged { .. },
                ..
            }
        )
    });
    let ServerMessage::Event { sequence, .. } = message else {
        unreachable!("predicate only accepts LayoutChanged events");
    };
    assert_layout_applied(&mut stream, server_id, session_id, 1, sequence);
    let pane_id = handle.state.lock().unwrap().session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();

    // The phone's part: it asks for the Pane's frames, focuses and sizes it, then goes
    // back to its list.
    super::watch::watch(&mut stream, &[pane_id]);
    send_terminal(
        &mut stream,
        server_id,
        session_id,
        pane_id,
        TerminalCommand::Focus(true),
    );
    send_terminal(
        &mut stream,
        server_id,
        session_id,
        pane_id,
        TerminalCommand::Resize(TerminalSize::new(8, 50)),
    );
    let mut views = std::collections::HashMap::new();
    wait_for_terminal(&mut stream, &mut views, pane_id, |view| {
        view.size.columns == 50
    });
    send_terminal(
        &mut stream,
        server_id,
        session_id,
        pane_id,
        TerminalCommand::Focus(false),
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while handle.state.lock().unwrap().sizing_client.is_some() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(handle.state.lock().unwrap().sizing_client, None);

    // A desktop window that never reported focus again still sizes the terminal.
    send_terminal(
        &mut observer,
        server_id,
        session_id,
        pane_id,
        TerminalCommand::Resize(TerminalSize::new(8, 140)),
    );
    let mut observer_views = std::collections::HashMap::new();
    wait_for_terminal(&mut observer, &mut observer_views, pane_id, |view| {
        view.size.columns == 140
    });

    handle.stop();
    drop(stream);
    drop(observer);
    thread.join().unwrap().unwrap();
}

/// ADR 0107: two windows show one Pane. The one holding the sizing keeps it, whether or not
/// its keyboard stays in the terminal, until the other is used or it leaves; the other's
/// sizes are dropped, so the two never answer each other's.
#[test]
fn two_windows_never_trade_the_terminals_size() {
    let (handle, endpoint, thread) = start();
    let mut first = ClientConnection::connect(&endpoint, "first").unwrap();
    let created = first
        .layout(LayoutCommand::CreateWorkspace {
            name: None,
            root_directory: empty_root(),
        })
        .unwrap();
    assert!(created.is_ok());
    let mut second = ClientConnection::connect(&endpoint, "second").unwrap();
    let pane_id = handle.state.lock().unwrap().session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    let send = |client: &mut ClientConnection, command| {
        client.send_input(pane_id, vec![command]).unwrap().unwrap();
        handle.state.lock().unwrap().sizing_client
    };
    let resize = |columns| TerminalCommand::Resize(TerminalSize::new(8, columns));
    let sized = |columns| {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let size = handle
                .state
                .lock()
                .unwrap()
                .terminals
                .get(pane_id)
                .unwrap()
                .size();
            if size.columns == columns {
                return;
            }
            assert!(Instant::now() < deadline, "{size:?}, not {columns} columns");
            thread::sleep(Duration::from_millis(10));
        }
    };

    // Nobody has used a terminal yet: the first to size it holds the sizing.
    let holder = send(&mut first, resize(160));
    assert!(holder.is_some());
    sized(160);
    assert_eq!(send(&mut second, resize(120)), holder);

    // The holder's keyboard goes to its sidebar, or its window to the background.
    assert_eq!(send(&mut first, TerminalCommand::Focus(true)), holder);
    assert_eq!(send(&mut first, TerminalCommand::Focus(false)), holder);
    assert_eq!(send(&mut second, resize(120)), holder);
    assert_eq!(send(&mut first, resize(150)), holder);
    sized(150);

    // The other window is used, and then the first one's sizes are dropped.
    let other = send(&mut second, TerminalCommand::Focus(true));
    assert_ne!(other, holder);
    assert_eq!(send(&mut second, resize(120)), other);
    sized(120);
    assert_eq!(send(&mut first, resize(150)), other);

    // It leaves, and the first window's next size takes the sizing again.
    drop(second);
    let deadline = Instant::now() + Duration::from_secs(5);
    while handle.state.lock().unwrap().sizing_client.is_some() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(send(&mut first, resize(150)), holder);
    sized(150);

    handle.stop();
    drop(first);
    thread.join().unwrap().unwrap();
}

#[cfg(target_os = "linux")]
#[test]
fn the_focused_client_sizes_and_leaving_releases_its_mouse_before_its_focus() {
    let (handle, endpoint, thread) = start();
    let mut stream = connect_and_bootstrap(&endpoint);
    let mut observer = connect_and_bootstrap(&endpoint);
    let server_id = handle.server_id();
    let session_id = handle.state.lock().unwrap().session_id;
    subscribe(&mut stream, session_id, 0);
    subscribe(&mut observer, session_id, 0);

    condr_core::protocol::write_message(
        &mut stream,
        &ClientMessage::Layout {
            server_id,
            session_id,
            request_id: 1,
            command: LayoutCommand::CreateWorkspace {
                name: None,
                root_directory: empty_root(),
            },
        },
    )
    .unwrap();
    let message = wait_for_message(&mut stream, |message| {
        matches!(
            message,
            ServerMessage::Event {
                event: SessionEvent::LayoutChanged { .. },
                ..
            }
        )
    });
    let ServerMessage::Event { sequence, .. } = message else {
        unreachable!("predicate only accepts LayoutChanged events");
    };
    assert_layout_applied(&mut stream, server_id, session_id, 1, sequence);
    let pane_id = handle.state.lock().unwrap().session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    let mut views = std::collections::HashMap::new();
    send_terminal(
        &mut stream,
        server_id,
        session_id,
        pane_id,
        TerminalCommand::Resize(TerminalSize::new(8, 160)),
    );
    wait_for_terminal(&mut stream, &mut views, pane_id, |view| {
        view.size.columns == 160
    });

    // The focused Client sizes the terminal: another Client's resize is dropped. The
    // observer's echo is handled after its resize on the same connection.
    send_terminal(
        &mut stream,
        server_id,
        session_id,
        pane_id,
        TerminalCommand::Focus(true),
    );
    let deadline = Instant::now() + Duration::from_secs(5);
    while handle.state.lock().unwrap().sizing_client.is_none() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(10));
    }
    send_terminal(
        &mut observer,
        server_id,
        session_id,
        pane_id,
        TerminalCommand::Resize(TerminalSize::new(8, 120)),
    );
    send_terminal(
        &mut observer,
        server_id,
        session_id,
        pane_id,
        TerminalCommand::Text("echo sizing-held\r".into()),
    );
    let mut observer_views = std::collections::HashMap::new();
    let view = wait_for_terminal_text(&mut observer, &mut observer_views, pane_id, "sizing-held");
    assert_eq!(view.size.columns, 160);

    send_terminal(
        &mut stream,
        server_id,
        session_id,
        pane_id,
        TerminalCommand::Text(
            "stty raw -echo; printf 'viewer-cleanup-ready\\r\\n\\033[?1002h\\033[?1006h\\033[?1004h'; bytes=$(dd bs=1 count=36 2>/dev/null | od -An -tx1 | tr -d ' \\n'); printf '\\033[?1002l\\033[?1006l\\033[?1004l'; stty sane; printf '\\r\\nviewer-cleanup-bytes_%s\\r\\n' \"$bytes\"\r"
                .into(),
        ),
    );
    wait_for_terminal(&mut stream, &mut views, pane_id, |view| {
        view.mouse_tracking == condr_core::TerminalMouseTracking::Drag
            && view_text(view).contains("viewer-cleanup-ready")
    });

    let press_position = TerminalMousePosition { row: 3, column: 7 };
    let motion_position = TerminalMousePosition { row: 4, column: 9 };
    send_terminal(
        &mut stream,
        server_id,
        session_id,
        pane_id,
        TerminalCommand::Focus(true),
    );
    send_terminal(
        &mut stream,
        server_id,
        session_id,
        pane_id,
        TerminalCommand::Mouse(TerminalMouseEvent::Button {
            button: TerminalMouseButton::Left,
            pressed: true,
            position: press_position,
            modifiers: TerminalModifiers::default(),
        }),
    );
    send_terminal(
        &mut stream,
        server_id,
        session_id,
        pane_id,
        TerminalCommand::Mouse(TerminalMouseEvent::Motion {
            button: Some(TerminalMouseButton::Left),
            position: motion_position,
            modifiers: TerminalModifiers {
                alt: true,
                ..TerminalModifiers::default()
            },
        }),
    );
    // Leaving gives all of it up; the other Client sees the Pane hear it, then sizes it.
    drop(stream);
    let expected = "viewer-cleanup-bytes_1b5b491b5b3c303b383b344d1b5b3c34303b31303b354d1b5b3c383b31303b356d1b5b4f";
    wait_for_terminal_text(&mut observer, &mut observer_views, pane_id, expected);
    send_terminal(
        &mut observer,
        server_id,
        session_id,
        pane_id,
        TerminalCommand::Resize(TerminalSize::new(8, 120)),
    );
    wait_for_terminal(&mut observer, &mut observer_views, pane_id, |view| {
        view.size.columns == 120
    });

    handle.stop();
    drop(observer);
    thread.join().unwrap().unwrap();
}

/// A viewer Pane runs nothing, here or after it merges beside a terminal (ADR 0078).
#[test]
fn a_viewer_pane_starts_no_terminal_and_merges_beside_one() {
    let mut state = RuntimeState::new(test_endpoint().as_local_path().unwrap());
    // Built straight in the Session, so no terminal runs here at all.
    state.session.create_workspace(empty_root()).unwrap();
    let workspace_id = state.session.workspaces()[0].id();
    let terminal_tab = state.session.workspaces()[0].tabs()[0].id();
    let terminal = state.session.workspaces()[0].tabs()[0].panes()[0].id();
    let terminals_before = state.terminals.len();
    let show = |path: &str| LayoutCommand::ShowViewer {
        workspace_id,
        viewer: condr_core::Viewer::Diff {
            path: RelativePathBuf::from(path),
        },
    };

    let effect = apply_layout_command(&mut state, show("src/lib.rs")).unwrap();
    let LayoutResult::ViewerShown { tab_id, pane_id } = effect.result else {
        panic!("ShowViewer reports the Diff Pane: {:?}", effect.result);
    };
    assert!(effect.started_terminals.is_empty());
    assert_eq!(state.terminals.len(), terminals_before);
    assert_ne!(tab_id, terminal_tab);
    assert!(!state.session.pane(pane_id).unwrap().is_terminal());

    let again = apply_layout_command(&mut state, show("README.md")).unwrap();
    assert_eq!(again.result, LayoutResult::ViewerShown { tab_id, pane_id });
    assert_eq!(state.session.workspaces()[0].tabs().len(), 2);
    assert!(apply_layout_command(&mut state, show("../outside")).is_err());

    // Its Tab merges beside the terminal and closes; the terminal keeps running.
    let merged = apply_layout_command(
        &mut state,
        LayoutCommand::MoveTabInto {
            tab_id,
            target_pane_id: terminal,
            side: condr_core::PaneDirection::Right,
        },
    )
    .unwrap();
    assert!(merged.started_terminals.is_empty() && merged.removed_terminals.is_empty());
    assert_eq!(state.session.workspaces()[0].tabs().len(), 1);
    assert_eq!(state.terminals.len(), terminals_before);

    // Out again as a Tab of its own, then closed, which ends no terminal.
    let moved =
        apply_layout_command(&mut state, LayoutCommand::MovePaneToNewTab { pane_id }).unwrap();
    let LayoutResult::TabCreated { tab_id, .. } = moved.result else {
        panic!("MovePaneToNewTab reports its Tab: {:?}", moved.result);
    };
    let closed = apply_layout_command(&mut state, LayoutCommand::CloseTab { tab_id }).unwrap();
    assert!(closed.removed_terminals.is_empty());
    assert_eq!(state.session.workspaces()[0].tabs()[0].id(), terminal_tab);
}
