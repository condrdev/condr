use super::*;

#[test]
fn an_observed_terminal_exit_cannot_be_undone_by_its_final_hook_drain() {
    let mut state = RuntimeState::new(test_endpoint().as_local_path().unwrap());
    state.session.create_workspace(empty_root()).unwrap();
    let pane_id = state.session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    let resume = condr_core::AgentResume {
        kind: condr_core::AgentKind::Codex,
        session_id: "saved".into(),
    };
    state.record_agent_resume(pane_id, Some(resume.clone()));
    assert_eq!(
        state.session.pane(pane_id).unwrap().agent_resume(),
        Some(&resume)
    );
    state.terminals.mark(pane_id, Some(TerminalPhase::Exited));
    state.record_agent_resume(pane_id, None);
    state.record_agent_resume(pane_id, Some(resume));
    assert_eq!(state.session.pane(pane_id).unwrap().agent_resume(), None);
}

/// The TCP listener is an extra door to the same Server: its address plays no part in
/// the Server identity or where the Snapshot lives.
#[test]
fn a_tcp_listener_does_not_change_the_server_identity_or_snapshot() {
    let socket = std::path::Path::new("condr.sock");
    let plain = ServerConfig::at_socket(socket);
    let listening = ServerConfig::at_socket(socket).with_listen("127.0.0.1:4242".parse().unwrap());

    assert_eq!(plain.snapshot_path(), listening.snapshot_path());
    assert!(
        ServerConfig::ephemeral_tcp("127.0.0.1:0".parse().unwrap())
            .unwrap()
            .snapshot_path()
            .is_none()
    );
    assert_eq!(
        ServerConfig::ephemeral(socket)
            .with_snapshot_path("explicit.snapshot")
            .snapshot_path(),
        Some(std::path::Path::new("explicit.snapshot"))
    );
}

/// A taken listen address costs Direct only: the Server still starts and answers on its
/// local socket, and reports nothing running on TCP.
#[test]
fn a_taken_listen_address_starts_the_server_without_direct() {
    let taken = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let config = ServerConfig::ephemeral_tcp(taken.local_addr().unwrap()).unwrap();
    let server = BoundServer::bind(config).unwrap();
    assert!(server.local_addr().unwrap().is_none());
    let endpoint = server.endpoint().clone();
    let handle = server.handle();
    assert_eq!(handle.state.lock().unwrap().running_listen, None);
    let thread = thread::spawn(move || server.run());
    condr_host::probe_server(&endpoint).unwrap();
    handle.stop();
    thread.join().unwrap().unwrap();
}

#[test]
fn only_cwd_inheriting_layout_commands_require_process_observation() {
    let mut session = Session::new();
    let workspace_id = session
        .create_workspace(empty_root())
        .expect("Workspace capacity");
    let tab_id = session.workspaces()[0].tabs()[0].id();
    let pane_id = session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();

    assert_eq!(
        layout_cwd_source(&LayoutCommand::CreateTab {
            workspace_id,
            name: None,
            cwd_from: Some(pane_id),
        }),
        Some((pane_id, Some(workspace_id)))
    );
    assert_eq!(
        layout_cwd_source(&LayoutCommand::CreateTab {
            workspace_id,
            name: None,
            cwd_from: None,
        }),
        None
    );
    assert_eq!(
        layout_cwd_source(&LayoutCommand::SplitPane {
            focus: true,
            pane_id,
            direction: condr_core::SplitDirection::Horizontal,
        }),
        Some((pane_id, None))
    );
    assert_eq!(
        layout_cwd_source(&LayoutCommand::SetSplitRatios {
            tab_id,
            ratios: Vec::new(),
        }),
        None
    );
    assert_eq!(
        layout_cwd_source(&LayoutCommand::FocusPane { pane_id }),
        None
    );
}

#[test]
fn shutdown_cwd_uses_a_report_committed_while_the_reader_is_joining() {
    let before = PathBuf::from("before");
    let after = PathBuf::from("after");

    assert_eq!(
        shutdown_cwd((Some(before), 4), (Some(after.clone()), 5)),
        Some(after)
    );
}

#[test]
fn shutdown_cwd_keeps_the_platform_probe_priority_without_a_new_report() {
    let before = PathBuf::from("before");
    let after = PathBuf::from("after");
    let selected = shutdown_cwd((Some(before.clone()), 4), (Some(after.clone()), 4));

    #[cfg(windows)]
    assert_eq!(selected, Some(after));
    #[cfg(not(windows))]
    assert_eq!(selected, Some(before));
}

#[cfg(unix)]
#[test]
fn shutdown_cwd_rejects_a_non_utf8_tail_report() {
    use std::os::unix::ffi::OsStringExt as _;

    let before = PathBuf::from("before");
    let invalid = PathBuf::from(std::ffi::OsString::from_vec(vec![0xff]));

    assert_eq!(
        shutdown_cwd((Some(before.clone()), 4), (Some(invalid), 5)),
        Some(before)
    );
}

#[test]
fn bootstrap_retains_a_closing_terminal_without_inventing_an_exit() {
    let mut state = RuntimeState::new(test_endpoint().as_local_path().unwrap());
    state
        .session
        .create_workspace(empty_root())
        .expect("Workspace capacity");
    let pane_id = state.session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    state
        .terminals
        .set_view(pane_id, latest_terminal_view(terminal_test_view(1, "tail")));
    state.terminals.mark(pane_id, Some(TerminalPhase::Closing));
    state
        .terminals
        .set_title(pane_id, Some("still closing".into()));
    state.terminals.set_attention(pane_id, true);

    let bootstrap = state.bootstrap();
    assert_eq!(bootstrap.terminals.len(), 1);
    assert!(!bootstrap.terminals[0].exited);
    assert_eq!(
        view_text(bootstrap.terminals[0].view.as_ref().unwrap()),
        "tail"
    );
    assert_eq!(
        bootstrap.terminals[0].title.as_deref(),
        Some("still closing")
    );
    assert!(bootstrap.terminals[0].attention);

    state.terminals.mark(pane_id, Some(TerminalPhase::Exited));
    assert!(state.bootstrap().terminals[0].exited);
}

/// ADR 0052: a Done no Client is looking at waits for a focus from any Client, and a
/// Client that connects later learns it from the Bootstrap.
#[test]
fn a_done_nobody_looked_at_waits_for_a_focus_from_any_client() {
    let mut state = RuntimeState::new(test_endpoint().as_local_path().unwrap());
    state
        .session
        .create_workspace(empty_root())
        .expect("Workspace capacity");
    let pane_id = state.session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    let agent = |state| {
        Some(AgentSnapshot {
            session_id: None,
            kind: condr_core::AgentKind::Claude,
            state,
            detail: None,
        })
    };
    let unseen_events = |state: &RuntimeState| {
        state
            .events
            .iter()
            .filter_map(|event| match event.event {
                SessionEvent::AgentUnseenChanged { unseen, .. } => Some(unseen),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let finish = |state: &mut RuntimeState| {
        apply_agent_refresh(state, pane_id, agent(condr_core::AgentState::Working));
        apply_agent_refresh(state, pane_id, agent(condr_core::AgentState::Done));
    };

    finish(&mut state);
    assert_eq!(unseen_events(&state), [true]);
    assert!(state.bootstrap().agents[0].unseen);
    state.record_terminal_focus(pane_id, 2, true);
    assert_eq!(
        unseen_events(&state),
        [true, false],
        "any Client's look counts"
    );
    assert!(!state.bootstrap().agents[0].unseen);

    finish(&mut state);
    assert_eq!(
        unseen_events(&state),
        [true, false],
        "a Done arriving in the focused Pane is seen"
    );

    state.record_terminal_focus(pane_id, 2, false);
    finish(&mut state);
    apply_agent_refresh(&mut state, pane_id, agent(condr_core::AgentState::Idle));
    assert_eq!(
        unseen_events(&state),
        [true, false, true, false],
        "the Agent moving on needs no look"
    );

    finish(&mut state);
    state.forget_agent(pane_id);
    assert_eq!(
        unseen_events(&state),
        [true, false, true, false, true, false],
        "the Terminal ending takes its Agent's Done with it"
    );
}

/// ADR 0115: a Client looking at a Pane of any kind sees what waits there and what comes
/// while it looks, as a focus on its terminal does; it looks at one Pane at a time.
#[test]
fn a_pane_a_client_looks_at_has_nothing_waiting_to_be_seen() {
    let mut state = RuntimeState::new(test_endpoint().as_local_path().unwrap());
    let (looked_at, other) = (PaneId::from_u64(1), PaneId::from_u64(2));
    // An Agent finishes in the Pane and its terminal rings.
    let news = |state: &mut RuntimeState, pane_id| {
        for agent_state in [
            condr_core::AgentState::Working,
            condr_core::AgentState::Done,
        ] {
            let agent = AgentSnapshot {
                session_id: None,
                kind: condr_core::AgentKind::Claude,
                state: agent_state,
                detail: None,
            };
            apply_agent_refresh(state, pane_id, Some(agent));
        }
        let bell = TerminalNoticeBatch {
            bells: 1,
            ..TerminalNoticeBatch::default()
        };
        apply_terminal_notices(state, pane_id, bell);
    };
    let waits = |state: &RuntimeState, pane_id| {
        let (done, bell) = (
            state.agent_unseen.contains(&pane_id),
            state.terminals.attention(pane_id),
        );
        assert_eq!(done, bell, "both wait or neither does");
        done
    };

    news(&mut state, looked_at);
    news(&mut state, other);
    state.record_looking(7, Some(looked_at));
    assert!(!waits(&state, looked_at), "looking sees what waited");
    assert!(waits(&state, other));
    news(&mut state, looked_at);
    assert!(!waits(&state, looked_at), "what comes meanwhile is seen");

    state.record_looking(8, Some(looked_at));
    state.record_looking(7, Some(other));
    assert!(!waits(&state, other));
    news(&mut state, looked_at);
    assert!(!waits(&state, looked_at), "another Client still looks");
    state.record_looking(8, None);
    news(&mut state, looked_at);
    assert!(waits(&state, looked_at), "nobody looks any more");
}

/// ADR 0054: the last colours any Client sent are the ones every Pane answers with.
#[test]
fn the_last_client_to_send_terminal_colours_wins() {
    let mut state = RuntimeState::new(test_endpoint().as_local_path().unwrap());
    let colours = |background| condr_core::TerminalColors {
        background,
        ..condr_core::TerminalColors::default()
    };
    assert_eq!(
        state.terminal_colors, None,
        "Condr's own until a Client speaks"
    );
    state.set_terminal_colors(colours(0x101010));
    state.set_terminal_colors(colours(0xfafafa));
    assert_eq!(state.terminal_colors, Some(colours(0xfafafa)));
}

#[test]
fn new_shells_get_the_shell_integration_only_while_the_setting_has_it_on() {
    let mut state = RuntimeState::new(test_endpoint().as_local_path().unwrap());
    let directory = std::env::temp_dir().join("condr-shell-integration-setting");
    state.shell_integration_dir = Some(directory.clone());
    let pane_id = PaneId::from_u64(7);
    state.settings.shell_integration = true;
    assert_eq!(
        state
            .shell_launch()
            .pane_environment(pane_id, (None, None))
            .shell_integration,
        Some(directory)
    );
    state.settings.shell_integration = false;
    assert_eq!(
        state
            .shell_launch()
            .pane_environment(pane_id, (None, None))
            .shell_integration,
        None
    );
}

#[test]
fn terminal_progress_is_published_per_change_and_cleared_with_the_terminals_reports() {
    let mut state = RuntimeState::new(test_endpoint().as_local_path().unwrap());
    state
        .session
        .create_workspace(empty_root())
        .expect("Workspace capacity");
    let pane_id = state.session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    let progress = condr_core::TerminalProgress {
        state: condr_core::TerminalProgressState::Normal,
        percent: Some(30),
    };
    let report = |state: &mut RuntimeState, progress| {
        apply_terminal_notices(
            state,
            pane_id,
            TerminalNoticeBatch {
                progress: Some(progress),
                ..TerminalNoticeBatch::default()
            },
        );
    };
    let changes = |state: &RuntimeState| {
        state
            .events
            .iter()
            .filter_map(|event| match &event.event {
                SessionEvent::TerminalProgressChanged { progress, .. } => Some(*progress),
                _ => None,
            })
            .collect::<Vec<_>>()
    };

    report(&mut state, Some(progress));
    report(&mut state, Some(progress));
    assert_eq!(changes(&state), [Some(progress)], "a repeat is no change");
    assert_eq!(state.terminals.progress(pane_id), Some(progress));
    report(&mut state, None);
    report(&mut state, Some(progress));
    state.clear_terminal_reports(pane_id);
    assert_eq!(
        changes(&state),
        [Some(progress), None, Some(progress), None],
        "a Terminal ending takes its progress with it"
    );
    assert!(state.terminals.progress(pane_id).is_none());
}

#[test]
fn program_notifications_reach_clients_unless_the_panes_agent_reports_its_state() {
    let mut state = RuntimeState::new(test_endpoint().as_local_path().unwrap());
    state
        .session
        .create_workspace(empty_root())
        .expect("Workspace capacity");
    let pane_id = state.session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    let notify = |state: &mut RuntimeState, body: &str| {
        apply_terminal_notices(
            state,
            pane_id,
            TerminalNoticeBatch {
                notifications: vec![condr_core::TerminalNotification {
                    title: None,
                    body: body.into(),
                }],
                ..TerminalNoticeBatch::default()
            },
        );
    };
    let bodies = |state: &RuntimeState| {
        state
            .events
            .iter()
            .filter_map(|event| match &event.event {
                SessionEvent::TerminalNotification { body, .. } => Some(body.clone()),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let agent = |agent_state| AgentSnapshot {
        session_id: None,
        kind: condr_core::AgentKind::Codex,
        state: agent_state,
        detail: None,
    };

    notify(&mut state, "plain shell");
    state
        .agents
        .insert(pane_id, agent(condr_core::AgentState::Unknown));
    notify(&mut state, "silent agent");
    state
        .agents
        .insert(pane_id, agent(condr_core::AgentState::Working));
    notify(&mut state, "turn complete");
    assert_eq!(
        bodies(&state),
        ["plain shell", "silent agent"],
        "a reporting Agent is notified of by Condr itself"
    );

    // A long command's end the shell marked (ADR 0055); the reader already left out
    // commands an Agent ran in.
    apply_terminal_notices(
        &mut state,
        pane_id,
        TerminalNoticeBatch {
            finished_commands: vec![condr_core::FinishedCommand {
                exit_code: Some(1),
                duration: Duration::from_secs(42),
            }],
            ..TerminalNoticeBatch::default()
        },
    );
    assert_eq!(
        state.events.back().map(|event| &event.event),
        Some(&SessionEvent::CommandFinished {
            pane_id,
            exit_code: Some(1),
            duration_secs: 42,
        })
    );
}

#[test]
fn terminal_notices_publish_title_changes_once_and_collapse_bells() {
    let mut state = RuntimeState::new(test_endpoint().as_local_path().unwrap());
    state
        .session
        .create_workspace(empty_root())
        .expect("Workspace capacity");
    let pane_id = state.session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    let events = |state: &RuntimeState| {
        state
            .events
            .iter()
            .map(|event| event.event.clone())
            .collect::<Vec<_>>()
    };

    apply_terminal_notices(
        &mut state,
        pane_id,
        TerminalNoticeBatch {
            title: Some(Some("build".into())),
            bells: 7,
            ..TerminalNoticeBatch::default()
        },
    );
    assert_eq!(
        events(&state),
        vec![
            SessionEvent::TerminalTitleChanged {
                pane_id,
                title: Some("build".into()),
            },
            SessionEvent::TerminalAttentionChanged {
                pane_id,
                attention: true,
            },
        ]
    );
    assert_eq!(
        state.bootstrap().terminals.len(),
        0,
        "no runtime, so no terminal record"
    );

    // Re-reporting the same title is not a change; a reset is.
    apply_terminal_notices(
        &mut state,
        pane_id,
        TerminalNoticeBatch {
            title: Some(Some("build".into())),
            ..TerminalNoticeBatch::default()
        },
    );
    assert_eq!(events(&state).len(), 2);

    apply_terminal_notices(
        &mut state,
        pane_id,
        TerminalNoticeBatch {
            bells: 1_000,
            ..TerminalNoticeBatch::default()
        },
    );
    assert_eq!(events(&state).len(), 2, "pending bells stay coalesced");

    state.terminals.mark(pane_id, Some(TerminalPhase::Exited));
    state.record_terminal_focus(pane_id, 1, true);
    assert_eq!(
        events(&state).last(),
        Some(&SessionEvent::TerminalAttentionChanged {
            pane_id,
            attention: false,
        }),
        "focusing an exited Pane still acknowledges its final bell"
    );
    state.terminals.mark(pane_id, None);
    apply_terminal_notices(
        &mut state,
        pane_id,
        TerminalNoticeBatch {
            bells: 1,
            ..TerminalNoticeBatch::default()
        },
    );
    assert_eq!(events(&state).len(), 3, "focused panes need no attention");
    state.record_terminal_focus(pane_id, 1, false);
    apply_terminal_notices(
        &mut state,
        pane_id,
        TerminalNoticeBatch {
            bells: 1,
            ..TerminalNoticeBatch::default()
        },
    );
    assert_eq!(events(&state).len(), 4, "focus rearms the bell marker");

    // A leaving Client takes nothing from the others: the bell waits for a focus.
    state.release_client_terminal_state(1);
    assert_eq!(events(&state).len(), 4, "leaving acknowledges no bell");
    state.record_terminal_focus(pane_id, 1, true);
    assert_eq!(
        events(&state).last(),
        Some(&SessionEvent::TerminalAttentionChanged {
            pane_id,
            attention: false,
        })
    );

    // Focus goes to whoever reports it last; the previous holder's unfocus is stale.
    assert!(state.record_terminal_focus(pane_id, 2, true));
    assert!(!state.record_terminal_focus(pane_id, 1, false));
    assert_eq!(state.focused_terminal, Some((pane_id, 2)));
    state.release_client_terminal_state(1);
    assert_eq!(state.focused_terminal, Some((pane_id, 2)));
    state.release_client_terminal_state(2);
    assert_eq!(state.focused_terminal, None);
    assert_eq!(events(&state).len(), 5);

    state.clear_terminal_reports(pane_id);
    assert_eq!(
        events(&state).last(),
        Some(&SessionEvent::TerminalTitleChanged {
            pane_id,
            title: None,
        })
    );
    state.clear_terminal_reports(pane_id);
    assert_eq!(events(&state).len(), 6);

    // OSC 52 copies fan out to subscribed clients without entering the event history.
    let (writer, receiver) = ClientWriter::channel();
    state.subscribers.insert(
        1,
        ClientSubscriber {
            writer,
            terminal_baselines: std::collections::HashMap::new(),
            pending_terminals: std::collections::HashSet::new(),
            render_generation: 0,
            bootstrap_pending: false,
            deferred_reliable: std::collections::VecDeque::new(),
            deferred_clipboard: None,
        },
    );
    apply_terminal_notices(
        &mut state,
        pane_id,
        TerminalNoticeBatch {
            clipboard: Some("copied".into()),
            ..TerminalNoticeBatch::default()
        },
    );
    assert_eq!(events(&state).len(), 6);
    let Some(ClientWriteItem::Reliable(data)) = receiver.recv() else {
        panic!("clipboard broadcast must be a reliable frame");
    };
    assert_eq!(
        condr_core::protocol::read_message::<_, ServerMessage>(&mut data.as_slice()).unwrap(),
        ServerMessage::TerminalClipboard {
            pane_id,
            text: "copied".into(),
        }
    );
}

#[test]
fn terminal_frame_coalescing_keeps_the_latest_revision() {
    let (sender, updates) = mpsc::channel();
    sender.send(TerminalUpdate::View(2)).unwrap();
    sender.send(TerminalUpdate::View(3)).unwrap();

    assert_eq!(
        coalesce_terminal_update(TerminalUpdate::View(1), &updates, Instant::now()),
        TerminalUpdate::View(3)
    );
}

#[test]
fn terminal_exit_supersedes_queued_view_updates() {
    let (sender, updates) = mpsc::channel();
    sender.send(TerminalUpdate::View(2)).unwrap();
    sender.send(TerminalUpdate::Exited).unwrap();

    assert_eq!(
        coalesce_terminal_update(TerminalUpdate::View(1), &updates, Instant::now()),
        TerminalUpdate::Exited
    );
}

/// The burst benchmark AGENTS.md asks for, monitor side: a producer streams wakeups for about
/// a tenth of a second, far faster than any display, and the consumer loops exactly as
/// `monitor_terminal` does. Publications keep coming while output streams, stay bounded by
/// the display cadence, never reorder, and the exit always arrives. `--nocapture` prints the
/// timing.
#[test]
fn a_burst_of_wakeups_publishes_at_display_cadence_and_ends_with_exit() {
    const WAKEUPS: u64 = 20_000;
    /// 200 wakeups, then a millisecond: 100 000 wakeups per second over ~100 ms.
    const WAKEUPS_PER_PAUSE: u64 = 200;
    let (sender, updates) = mpsc::channel();
    let producer = std::thread::spawn(move || {
        for revision in 1..=WAKEUPS {
            sender.send(TerminalUpdate::View(revision)).unwrap();
            if revision % WAKEUPS_PER_PAUSE == 0 {
                std::thread::sleep(Duration::from_millis(1));
            }
        }
        sender.send(TerminalUpdate::Exited).unwrap();
    });

    let mut published = Vec::new();
    let mut last_publish = Instant::now() - TERMINAL_FRAME_INTERVAL;
    let started = Instant::now();
    loop {
        let first = updates
            .recv()
            .expect("the producer closes only after Exited");
        match coalesce_terminal_update(first, &updates, last_publish + TERMINAL_FRAME_INTERVAL) {
            TerminalUpdate::View(revision) => {
                published.push(revision);
                last_publish = Instant::now();
            }
            TerminalUpdate::Exited => break,
        }
    }
    let elapsed = started.elapsed();
    producer.join().unwrap();

    assert!(
        published.windows(2).all(|pair| pair[0] < pair[1]),
        "revisions only move forward: {published:?}"
    );
    // At most one publication per frame interval, plus the first and the tail; and more than
    // one, since output streamed for several intervals.
    let frame_budget = elapsed.as_micros() / TERMINAL_FRAME_INTERVAL.as_micros() + 2;
    assert!(
        published.len() >= 2 && u128::try_from(published.len()).unwrap() <= frame_budget,
        "{} publications for {WAKEUPS} wakeups in {elapsed:?}",
        published.len()
    );
    eprintln!(
        "burst: {WAKEUPS} wakeups -> {} publications in {elapsed:.2?}",
        published.len()
    );
}

#[test]
fn client_terminal_baseline_advances_only_for_an_accepted_render() {
    let mut session = Session::new();
    session
        .create_workspace(empty_root())
        .expect("Workspace capacity");
    let pane_id = session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    let view = |revision| TerminalView {
        selection: None,
        revision,
        size: TerminalSize::new(1, 1),
        display_offset: 0,
        history_rows: 0,
        search: Default::default(),
        mouse_tracking: condr_core::TerminalMouseTracking::None,
        cells: Vec::new(),
        cursor: None,
        images: Vec::new(),
    };
    let (writer, receiver) = ClientWriter::channel();
    let mut subscriber = ClientSubscriber {
        writer,
        terminal_baselines: std::collections::HashMap::new(),
        pending_terminals: std::collections::HashSet::new(),
        render_generation: 0,
        bootstrap_pending: false,
        deferred_reliable: std::collections::VecDeque::new(),
        deferred_clipboard: None,
    };

    subscriber
        .try_send_terminal_render(vec![vec![1]], vec![(pane_id, Arc::new(view(1)))])
        .unwrap();
    assert_eq!(subscriber.terminal_baselines[&pane_id].revision, 1);
    assert!(matches!(
        subscriber.try_send_terminal_render(vec![vec![2]], vec![(pane_id, Arc::new(view(2)))]),
        Err(mpsc::TrySendError::Full(_))
    ));
    assert_eq!(subscriber.terminal_baselines[&pane_id].revision, 1);

    assert_eq!(
        receiver.recv(),
        Some(ClientWriteItem::Render {
            data: vec![1],
            slot_drained: true,
        })
    );
    subscriber
        .try_send_terminal_render(vec![vec![3]], vec![(pane_id, Arc::new(view(3)))])
        .unwrap();
    assert_eq!(subscriber.terminal_baselines[&pane_id].revision, 3);
}

#[test]
fn wire_projected_hyperlinks_are_committed_as_the_client_baseline() {
    let mut session = Session::new();
    session
        .create_workspace(empty_root())
        .expect("Workspace capacity");
    let pane_id = session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    let mut current = terminal_test_view(1, "x");
    current.cells[0].hyperlink = Some("x".repeat(8 * 1024 + 1).into());

    let prepared = prepare_terminal_render(TerminalRenderSnapshot {
        client_id: 7,
        generation: 1,
        server_id: ServerId(1),
        session_id: SessionId(1),
        panes: vec![TerminalRenderPaneSnapshot {
            pane_id,
            baseline: None,
            current: Arc::new(current.clone()),
            producer_frame: None,
        }],
    });
    let TerminalViewFrame::Full(projected) = &prepared.frames[0].frame else {
        panic!("a missing client baseline requires a full frame");
    };
    assert!(projected.cells[0].hyperlink.is_none());
    assert_eq!(prepared.baselines[0].1.as_ref(), projected);

    let (batches, baselines) = split_bootstrap_records(
        ServerId(1),
        SessionId(1),
        vec![BootstrapRecord::Terminal(PaneTerminalSnapshot {
            pane_id,
            view: Some(current),
            exited: false,
            title: None,
            attention: false,
            progress: None,
            command_running: false,
        })],
    )
    .unwrap();
    let payload = batches
        .into_iter()
        .flat_map(|batch| batch.payload)
        .collect::<Vec<_>>();
    let Some(BootstrapRecord::Terminal(projected)) =
        condr_core::protocol::decode_bootstrap_record(&payload).unwrap()
    else {
        panic!("the Bootstrap record must remain a Terminal");
    };
    let projected = projected.view.unwrap();
    assert!(projected.cells[0].hyperlink.is_none());
    assert_eq!(baselines[0].1.as_ref(), &projected);
}

#[test]
fn retained_terminal_hyperlinks_stay_bounded_across_deltas() {
    const URI_BYTES: usize = 8 * 1024;
    const LINK_COUNT: usize = 512;

    let mut session = Session::new();
    session
        .create_workspace(empty_root())
        .expect("Workspace capacity");
    let pane_id = session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    let linked_cell = |index: usize| {
        let mut cell = terminal_test_view(0, "x").cells.remove(0);
        cell.hyperlink = Some(format!("{index:04}:{}", "x".repeat(URI_BYTES - 5)).into());
        cell
    };
    let initial = terminal_test_view(0, &"x".repeat(LINK_COUNT + 1));
    let mut state = RuntimeState::new(test_endpoint().as_local_path().unwrap());
    state.publish_terminal(pane_id, TerminalViewFrame::Full(initial));
    state.publish_terminal(
        pane_id,
        TerminalViewFrame::Delta(condr_core::TerminalViewDelta {
            selection: None,
            base_revision: 0,
            revision: 1,
            display_offset: 0,
            history_rows: 0,
            search: None,
            mouse_tracking: condr_core::TerminalMouseTracking::None,
            cursor: None,
            runs: vec![condr_core::TerminalCellRun {
                start: 1,
                cells: (1..=LINK_COUNT).map(linked_cell).collect(),
            }],
            images: None,
        }),
    );
    state.publish_terminal(
        pane_id,
        TerminalViewFrame::Delta(condr_core::TerminalViewDelta {
            selection: None,
            base_revision: 1,
            revision: 2,
            display_offset: 0,
            history_rows: 0,
            search: None,
            mouse_tracking: condr_core::TerminalMouseTracking::None,
            cursor: None,
            runs: vec![condr_core::TerminalCellRun {
                start: 0,
                cells: vec![linked_cell(0)],
            }],
            images: None,
        }),
    );

    let latest = state.terminals.view(pane_id).unwrap();
    let hyperlinks = latest
        .view
        .cells
        .iter()
        .filter_map(|cell| cell.hyperlink.as_ref())
        .collect::<std::collections::HashSet<_>>();
    assert_eq!(
        hyperlinks.iter().map(|uri| uri.len()).sum::<usize>(),
        4 * 1024 * 1024
    );
    assert!(latest.view.cells[0].hyperlink.is_none());
    assert!(latest.view.cells[LINK_COUNT].hyperlink.is_some());
    assert!(matches!(
        &latest.producer_frame,
        Some(TerminalViewFrame::Delta(delta))
            if delta.runs.iter().any(|run| {
                run.start == 0
                    && run.cells.len() == 1
                    && run.cells[0].hyperlink.is_none()
            })
    ));

    state.publish_terminal(
        pane_id,
        TerminalViewFrame::Delta(condr_core::TerminalViewDelta {
            selection: None,
            base_revision: 2,
            revision: 3,
            display_offset: 0,
            history_rows: 0,
            search: None,
            mouse_tracking: condr_core::TerminalMouseTracking::None,
            cursor: None,
            runs: vec![
                condr_core::TerminalCellRun {
                    start: 0,
                    cells: vec![linked_cell(0)],
                },
                condr_core::TerminalCellRun {
                    start: LINK_COUNT as u32,
                    cells: vec![terminal_test_view(0, "x").cells.remove(0)],
                },
            ],
            images: None,
        }),
    );
    let latest = state.terminals.view(pane_id).unwrap();
    assert!(latest.view.cells[0].hyperlink.is_some());
    assert!(latest.view.cells[LINK_COUNT].hyperlink.is_none());
}

#[test]
fn bootstrap_fence_keeps_an_unsent_clipboard_copy_and_lets_newer_copies_replace_it() {
    let endpoint = test_endpoint();
    let mut state = RuntimeState::new(endpoint.as_local_path().unwrap());
    state
        .session
        .create_workspace(empty_root())
        .expect("Workspace capacity");
    let pane_id = state.session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    let clipboard_text = |item| {
        let Some(ClientWriteItem::Reliable(frame)) = item else {
            panic!("clipboard must be a reliable frame");
        };
        match condr_core::protocol::read_message::<_, ServerMessage>(&mut frame.as_slice()).unwrap()
        {
            ServerMessage::TerminalClipboard { text, .. } => text,
            other => panic!("expected clipboard, got {other:?}"),
        }
    };
    let subscriber = |writer| ClientSubscriber {
        writer,
        terminal_baselines: std::collections::HashMap::new(),
        pending_terminals: std::collections::HashSet::new(),
        render_generation: 0,
        bootstrap_pending: false,
        deferred_reliable: std::collections::VecDeque::new(),
        deferred_clipboard: None,
    };

    // A copy queued before the fence, with no newer copy: it follows the Bootstrap intact.
    let (writer, receiver) = ClientWriter::channel();
    state.subscribers.insert(7, subscriber(writer));
    state.broadcast_clipboard(pane_id, "before".into());
    state.begin_bootstrap(7);
    let framed =
        frame_bootstrap_messages(state.capture_bootstrap(None, false).materialize()).unwrap();
    assert!(state.finish_bootstrap(7, framed).is_ok());
    assert!(matches!(
        receiver.recv(),
        Some(ClientWriteItem::ReliableBatch(_))
    ));
    assert_eq!(clipboard_text(receiver.recv()), "before");

    // A copy during the fence replaces the older unsent one; only the latest goes out.
    let (writer, receiver) = ClientWriter::channel();
    state.subscribers.insert(8, subscriber(writer));
    state.broadcast_clipboard(pane_id, "old".into());
    state.begin_bootstrap(8);
    state.broadcast_clipboard(pane_id, "newer".into());
    let framed =
        frame_bootstrap_messages(state.capture_bootstrap(None, false).materialize()).unwrap();
    assert!(state.finish_bootstrap(8, framed).is_ok());
    assert!(matches!(
        receiver.recv(),
        Some(ClientWriteItem::ReliableBatch(_))
    ));
    assert_eq!(clipboard_text(receiver.recv()), "newer");
    drop(state);
    assert!(receiver.recv().is_none());
}

#[test]
fn bootstrap_fence_queues_concurrent_events_after_the_complete_bootstrap() {
    let endpoint = test_endpoint();
    let mut state = RuntimeState::new(endpoint.as_local_path().unwrap());
    state
        .session
        .create_workspace(empty_root())
        .expect("Workspace capacity");
    let pane_id = state.session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    let capture = state.capture_bootstrap(None, false);
    let (writer, receiver) = ClientWriter::channel();
    state.subscribers.insert(
        7,
        ClientSubscriber {
            writer,
            terminal_baselines: std::collections::HashMap::new(),
            pending_terminals: std::collections::HashSet::new(),
            render_generation: 0,
            bootstrap_pending: false,
            deferred_reliable: std::collections::VecDeque::new(),
            deferred_clipboard: None,
        },
    );

    state.begin_bootstrap(7);
    let event = state.layout_changed_event();
    state.publish_background(event);
    state.broadcast_clipboard(pane_id, "during bootstrap".into());
    assert!(state.terminal_render_snapshot(7).is_none());
    assert_eq!(state.subscribers[&7].deferred_reliable.len(), 1);
    assert!(state.subscribers[&7].deferred_clipboard.is_some());

    let framed = frame_bootstrap_messages(capture.materialize()).unwrap();
    assert!(state.finish_bootstrap(7, framed).is_ok());
    let Some(ClientWriteItem::ReliableBatch(bootstrap_frames)) = receiver.recv() else {
        panic!("complete Bootstrap must be the first reliable item");
    };
    assert!(!bootstrap_frames.is_empty());
    let Some(ClientWriteItem::Reliable(event_frame)) = receiver.recv() else {
        panic!("event raised during Bootstrap must follow its batch");
    };
    let event = condr_core::protocol::read_message::<_, ServerMessage>(&mut event_frame.as_slice())
        .unwrap();
    assert!(matches!(
        event,
        ServerMessage::Event {
            event: SessionEvent::LayoutChanged { .. },
            ..
        }
    ));
    let Some(ClientWriteItem::Reliable(clipboard_frame)) = receiver.recv() else {
        panic!("live clipboard state must follow the replacement Bootstrap");
    };
    assert_eq!(
        condr_core::protocol::read_message::<_, ServerMessage>(&mut clipboard_frame.as_slice())
            .unwrap(),
        ServerMessage::TerminalClipboard {
            pane_id,
            text: "during bootstrap".into(),
        }
    );
    assert!(!state.subscribers[&7].bootstrap_pending);
}

#[test]
fn successful_resubscribe_preserves_the_committed_terminal_baseline() {
    let endpoint = test_endpoint();
    let mut state = RuntimeState::new(endpoint.as_local_path().unwrap());
    state
        .session
        .create_workspace(empty_root())
        .expect("Workspace capacity");
    let pane_id = state.session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    let baseline = Arc::new(terminal_test_view(7, "baseline"));
    let (writer, _receiver) = ClientWriter::channel();
    state.subscribers.insert(
        7,
        ClientSubscriber {
            writer,
            terminal_baselines: std::collections::HashMap::from([(pane_id, Arc::clone(&baseline))]),
            pending_terminals: std::collections::HashSet::new(),
            render_generation: 11,
            bootstrap_pending: false,
            deferred_reliable: std::collections::VecDeque::new(),
            deferred_clipboard: None,
        },
    );
    let (replacement_writer, _replacement_receiver) = ClientWriter::channel();

    assert!(!state.ensure_subscriber(7, replacement_writer));

    let subscriber = &state.subscribers[&7];
    assert_eq!(subscriber.terminal_baselines[&pane_id].revision, 7);
    assert!(subscriber.pending_terminals.is_empty());
    assert_eq!(subscriber.render_generation, 11);
}

#[test]
fn full_render_slot_regenerates_the_latest_tail_after_drain() {
    let endpoint = test_endpoint();
    let mut state = RuntimeState::new(endpoint.as_local_path().unwrap());
    state
        .session
        .create_workspace(empty_root())
        .expect("Workspace capacity");
    let pane_id = state.session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    let initial = Arc::new(terminal_test_view(1, "old"));
    let latest = terminal_test_view(3, "oXd");
    state
        .terminals
        .set_view(pane_id, latest_terminal_view(latest.clone()));
    let latest = Arc::clone(&state.terminals.view(pane_id).unwrap().view);
    let (writer, receiver) = ClientWriter::channel();
    writer.try_send_render(vec![vec![0]]).unwrap();
    state.subscribers.insert(
        7,
        ClientSubscriber {
            writer,
            terminal_baselines: std::collections::HashMap::from([(pane_id, Arc::clone(&initial))]),
            pending_terminals: std::collections::HashSet::from([pane_id]),
            render_generation: 1,
            bootstrap_pending: false,
            deferred_reliable: std::collections::VecDeque::new(),
            deferred_clipboard: None,
        },
    );
    let state = Arc::new(Mutex::new(state));

    flush_terminal_render(&state, 7);
    {
        let state = state.lock().unwrap();
        let subscriber = &state.subscribers[&7];
        assert_eq!(subscriber.terminal_baselines[&pane_id].revision, 1);
        assert!(subscriber.pending_terminals.contains(&pane_id));
    }

    assert_eq!(
        receiver.recv(),
        Some(ClientWriteItem::Render {
            data: vec![0],
            slot_drained: true,
        })
    );
    flush_terminal_render(&state, 7);
    let Some(ClientWriteItem::Render { data, .. }) = receiver.recv() else {
        panic!("latest terminal tail was not regenerated");
    };
    let message: ServerMessage = condr_core::protocol::read_message(&mut data.as_slice()).unwrap();
    assert!(matches!(
        message,
        ServerMessage::TerminalFrame(condr_core::protocol::TerminalFrameBatch { panes, .. })
            if panes.len() == 1
                && matches!(
                    &panes[0].frame,
                    TerminalViewFrame::Delta(delta)
                        if delta.base_revision == 1 && delta.revision == 3
                )
    ));
    let state = state.lock().unwrap();
    let subscriber = &state.subscribers[&7];
    assert_eq!(subscriber.terminal_baselines[&pane_id].revision, 3);
    assert!(Arc::ptr_eq(
        &subscriber.terminal_baselines[&pane_id],
        &latest
    ));
    assert!(!subscriber.pending_terminals.contains(&pane_id));
}

#[test]
fn terminal_batches_are_split_before_the_protocol_limit() {
    let mut session = Session::new();
    session
        .create_workspace(empty_root())
        .expect("Workspace capacity");
    let pane_id = session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    let large_view = |revision| wide_view(revision, MAX_FRAME_SIZE / 2 + 1024);
    let frames = frame_terminal_batches(
        ServerId(1),
        SessionId(1),
        vec![
            PaneTerminalFrame {
                pane_id,
                frame: TerminalViewFrame::Full(large_view(1)),
            },
            PaneTerminalFrame {
                pane_id,
                frame: TerminalViewFrame::Full(large_view(2)),
            },
        ],
    )
    .unwrap();
    assert_eq!(frames.len(), 2);
    for (revision, frame) in [1, 2].into_iter().zip(frames) {
        assert!(frame.len() <= MAX_FRAME_SIZE + size_of::<u32>());
        let mut frame = frame.as_slice();
        let message: ServerMessage = condr_core::protocol::read_message(&mut frame).unwrap();
        assert!(matches!(
            message,
            ServerMessage::TerminalFrame(condr_core::protocol::TerminalFrameBatch { panes, .. })
                if panes.len() == 1
                    && matches!(
                        &panes[0].frame,
                        TerminalViewFrame::Full(view) if view.revision == revision
                    )
        ));
        assert!(frame.is_empty());
    }
}

#[test]
fn oversized_terminal_frame_is_transported_as_ordered_chunks() {
    let mut session = Session::new();
    session
        .create_workspace(empty_root())
        .expect("Workspace capacity");
    let pane_id = session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    let expected = PaneTerminalFrame {
        pane_id,
        frame: TerminalViewFrame::Full(wide_view(9, MAX_CHUNK_PAYLOAD_SIZE + 1_024)),
    };
    let frames = frame_terminal_batches(ServerId(1), SessionId(1), vec![expected.clone()])
        .expect("oversized terminal frame should be chunked");
    let mut payload = Vec::new();
    let mut chunks = 0;
    for frame in frames {
        assert!(frame.len() <= MAX_FRAME_SIZE + size_of::<u32>());
        let mut frame = frame.as_slice();
        let message: ServerMessage = condr_core::protocol::read_message(&mut frame).unwrap();
        let ServerMessage::TerminalFrameChunk(chunk) = message else {
            panic!("oversized terminal frame should use chunk messages");
        };
        assert_eq!(chunk.pane_id, pane_id);
        assert_eq!(chunk.revision, 9);
        assert_eq!(chunk.chunk_index, chunks);
        chunks += 1;
        assert_eq!(chunk.chunk_count, 2);
        payload.extend(chunk.payload);
        assert!(frame.is_empty());
    }
    assert_eq!(chunks, 2);
    assert_eq!(
        condr_core::protocol::decode_pane_terminal_frame(&payload).unwrap(),
        Some(expected)
    );
}

#[test]
fn bootstrap_dynamic_records_are_split_and_reassembled() {
    let mut session = Session::new();
    session
        .create_workspace(empty_root())
        .expect("Workspace capacity");
    let first_pane = session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    let second_pane = session
        .split_pane(first_pane, condr_core::SplitDirection::Horizontal, 0.5)
        .unwrap();
    let large_view = |revision| wide_view(revision, MAX_CHUNK_PAYLOAD_SIZE + 1_024);
    let expected = SessionBootstrap {
        settings: Default::default(),
        server_id: ServerId(1),
        runtime_epoch: RuntimeEpoch(2),
        session_id: SessionId(1),
        sequence: 0,
        snapshot: session.snapshot(),
        terminals: vec![
            PaneTerminalSnapshot {
                pane_id: first_pane,
                view: Some(large_view(1)),
                exited: false,
                title: None,
                attention: false,
                progress: None,
                command_running: false,
            },
            PaneTerminalSnapshot {
                pane_id: second_pane,
                view: Some(large_view(2)),
                exited: true,
                title: None,
                attention: false,
                progress: None,
                command_running: false,
            },
        ],
        agents: Vec::new(),
        workspace_git: vec![WorkspaceGitSnapshot {
            workspace_id: session.workspaces()[0].id(),
            repositories: vec![condr_core::protocol::RepositoryGitSnapshot {
                directory: Default::default(),
                branch: Some("b".repeat(MAX_CHUNK_PAYLOAD_SIZE + 1_024)),
                linked_worktree: false,
                upstream: None,
                changes: Default::default(),
                base: None,
                head: None,
            }],
        }],
        zoomed_panes: vec![first_pane],
        tasks: Some(Vec::new()),
    };
    let frames = frame_bootstrap_messages(expected.clone()).unwrap().frames;

    assert!(frames.len() >= 7, "three large records should be chunked");
    assert!(frames.iter().all(|frame| frame.len() <= MAX_FRAME_SIZE + 4));
    let header: ServerMessage =
        condr_core::protocol::read_message(&mut frames[0].as_slice()).unwrap();
    let ServerMessage::Bootstrap(header) = header else {
        panic!("first frame should be a Bootstrap header");
    };
    assert_eq!(header.batch_count as usize, frames.len() - 1);
    assert_eq!(header.snapshot, expected.snapshot);
    let mut assembler = BootstrapAssembler::new(header).unwrap();
    for frame in &frames[1..] {
        let message: ServerMessage =
            condr_core::protocol::read_message(&mut frame.as_slice()).unwrap();
        let ServerMessage::BootstrapBatch(batch) = message else {
            panic!("Bootstrap payload should contain only batch frames");
        };
        assembler.push(batch).unwrap();
    }
    assert_eq!(assembler.finish().unwrap(), expected);
}

#[test]
fn untransportable_durable_mutations_leave_the_session_unchanged() {
    let endpoint = test_endpoint();
    let mut state = RuntimeState::new(endpoint.as_local_path().unwrap());
    let workspace_id = state
        .session
        .create_workspace(empty_root())
        .expect("Workspace capacity");
    let pane_id = state.session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    let before = state.session.snapshot();

    let error = apply_layout_command(
        &mut state,
        LayoutCommand::RenameWorkspace {
            workspace_id,
            name: "x".repeat(MAX_PERSISTED_SNAPSHOT_BYTES),
        },
    )
    .err()
    .expect("oversized durable mutation should fail");
    assert!(error.contains("Server limit"));
    assert_eq!(state.session.snapshot(), before);

    assert!(!state.record_terminal_cwds([(
        pane_id,
        PathBuf::from("x".repeat(MAX_PERSISTED_SNAPSHOT_BYTES))
    )]));
    assert_eq!(state.session.snapshot(), before);
}

#[cfg(unix)]
#[test]
fn non_utf8_terminal_cwd_does_not_poison_the_durable_snapshot() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt as _;

    let endpoint = test_endpoint();
    let mut state = RuntimeState::new(endpoint.as_local_path().unwrap());
    state
        .session
        .create_workspace(empty_root())
        .expect("Workspace capacity");
    let pane_id = state.session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    let before = state.session.snapshot();
    let cwd = PathBuf::from(OsString::from_vec(vec![b'/', b't', b'm', b'p', b'/', 0xff]));

    assert!(!state.record_terminal_cwds([(pane_id, cwd)]));
    assert_eq!(state.session.snapshot(), before);
    assert!(state.session.snapshot().to_bytes().is_ok());
}

#[cfg(unix)]
#[test]
fn invalid_terminal_cwd_does_not_discard_valid_sibling_observations() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt as _;

    let endpoint = test_endpoint();
    let mut state = RuntimeState::new(endpoint.as_local_path().unwrap());
    state
        .session
        .create_workspace(empty_root())
        .expect("Workspace capacity");
    let first_pane = state.session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    let second_pane = state
        .session
        .split_pane(first_pane, condr_core::SplitDirection::Horizontal, 0.5)
        .unwrap();
    let first_before = state
        .session
        .pane(first_pane)
        .and_then(|pane| pane.cwd())
        .map(PathBuf::from);
    let valid = std::env::temp_dir().join("condr-valid-cwd");
    let invalid = PathBuf::from(OsString::from_vec(vec![b'/', b't', b'm', b'p', b'/', 0xff]));

    assert!(state.record_terminal_cwds([(first_pane, invalid), (second_pane, valid.clone()),]));
    assert_eq!(
        state
            .session
            .pane(first_pane)
            .and_then(|pane| pane.cwd())
            .map(PathBuf::from),
        first_before
    );
    assert_eq!(
        state.session.pane(second_pane).and_then(|pane| pane.cwd()),
        Some(valid.as_path())
    );
    assert!(state.session.snapshot().to_bytes().is_ok());
}

#[cfg(any(target_os = "linux", target_os = "windows"))]
#[test]
fn stale_cwd_observation_cannot_update_a_replaced_terminal() {
    let directory = std::env::temp_dir().join(format!(
        "condr-server-stale-cwd-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    let initial = directory.join("initial");
    let stale = directory.join("stale");
    std::fs::create_dir_all(&initial).unwrap();
    std::fs::create_dir_all(&stale).unwrap();

    let endpoint = test_endpoint();
    let mut state = RuntimeState::new(endpoint.as_local_path().unwrap());
    state
        .session
        .create_workspace(initial.clone())
        .expect("Workspace capacity");
    let pane_id = state.session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    let mut runtime =
        TerminalRuntime::spawn_shell(&initial, TerminalSize::new(24, 80), None, None).unwrap();
    let updates = runtime.take_updates().unwrap();
    let (_, stale_instance, ..) = state.install_terminal(pane_id, runtime, updates);
    state
        .terminals
        .set_instance(pane_id, stale_instance.wrapping_add(1));

    assert!(!state.record_terminal_cwd_observations(vec![(pane_id, stale_instance, Some(stale),)]));
    assert_eq!(
        state.session.pane(pane_id).and_then(|pane| pane.cwd()),
        Some(initial.as_path())
    );

    state.terminals.set_instance(pane_id, stale_instance);
    state.terminals.mark(pane_id, Some(TerminalPhase::Exited));
    assert!(!state.record_terminal_cwd_observations(vec![(
        pane_id,
        stale_instance,
        Some(directory.join("exited-stale")),
    )]));
    assert_eq!(
        state.session.pane(pane_id).and_then(|pane| pane.cwd()),
        Some(initial.as_path())
    );

    drop(state);
    let _ = std::fs::remove_dir_all(directory);
}

#[test]
fn load_shell_reads_the_nested_table() {
    let path = std::env::temp_dir().join(format!(
        "condr-load-shell-{}-{}.toml",
        std::process::id(),
        unique_suffix()
    ));
    std::fs::write(
        &path,
        "# keep me\n[client]\nappearance = \"dark\"\n\n[server]\n\n[server.terminal]\nshell = \"nu\"\n",
    )
    .unwrap();
    assert_eq!(load_shell(Some(&path)), "nu");
    assert_eq!(load_shell(None), "");
    assert!(load_shell_integration(Some(&path)), "on unless turned off");
    assert!(load_shell_integration(None));
    save_shell_integration(&path, false).unwrap();
    assert!(!load_shell_integration(Some(&path)));
    assert_eq!(
        load_chat_idle_minutes(Some(&path)),
        180,
        "three hours unless set"
    );
    for minutes in [0, 60] {
        save_chat_idle_minutes(&path, minutes).unwrap();
        assert_eq!(load_chat_idle_minutes(Some(&path)), minutes);
    }
    assert_eq!(load_shell(Some(&path)), "nu", "the rest stays");
    std::fs::write(&path, "[server.chat]\nidle_minutes = -5\n").unwrap();
    assert_eq!(load_chat_idle_minutes(Some(&path)), 180);
    let _ = std::fs::remove_file(path);
}

/// One row of cells at 200 bytes each, `bytes` in all: a view larger than a frame, with
/// every cell inside the per-cell text limit.
fn wide_view(revision: u64, bytes: usize) -> TerminalView {
    let columns = bytes.div_ceil(200);
    TerminalView {
        selection: None,
        revision,
        size: TerminalSize::new(1, u16::try_from(columns).unwrap()),
        display_offset: 0,
        history_rows: 0,
        search: Default::default(),
        mouse_tracking: condr_core::TerminalMouseTracking::None,
        cells: vec![
            condr_core::TerminalCell {
                text: "x".repeat(200).into(),
                foreground: condr_core::TerminalColor::Default,
                background: condr_core::TerminalColor::Default,
                underline_color: condr_core::TerminalColor::Default,
                flags: 0,
                hyperlink: None,
            };
            columns
        ],
        cursor: None,
        images: Vec::new(),
    }
}
