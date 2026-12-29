use super::*;
use condr_core::{
    TerminalCell, TerminalCellRun, TerminalColor, TerminalMouseTracking, TerminalSize,
    TerminalView, TerminalViewDelta,
};

fn full(pane_id: PaneId, revision: u64) -> PaneTerminalFrame {
    PaneTerminalFrame {
        pane_id,
        frame: TerminalViewFrame::Full(TerminalView {
            selection: None,
            revision,
            size: TerminalSize::new(1, 1),
            display_offset: 0,
            history_rows: 0,
            search: Default::default(),
            mouse_tracking: TerminalMouseTracking::None,
            cells: vec![cell()],
            cursor: None,
            images: Vec::new(),
        }),
    }
}

fn delta(pane_id: PaneId, base_revision: u64, revision: u64) -> PaneTerminalFrame {
    PaneTerminalFrame {
        pane_id,
        frame: TerminalViewFrame::Delta(TerminalViewDelta {
            selection: None,
            base_revision,
            revision,
            display_offset: 0,
            history_rows: 0,
            search: None,
            mouse_tracking: TerminalMouseTracking::None,
            cursor: None,
            runs: vec![TerminalCellRun {
                start: 0,
                cells: vec![cell()],
            }],
            images: None,
        }),
    }
}

fn cell() -> TerminalCell {
    TerminalCell {
        text: "x".into(),
        foreground: TerminalColor::Default,
        background: TerminalColor::Default,
        underline_color: TerminalColor::Default,
        flags: 0,
        hyperlink: None,
    }
}

/// ADR 0041: after a change of set, frames for other Panes and a delta for a Pane
/// whose full frame has not come are old frames in flight, not a gap.
#[test]
fn frames_outside_the_set_and_an_old_delta_for_a_newly_watched_pane_are_ignored() {
    let (first, second) = (PaneId::from_u64(1), PaneId::from_u64(2));
    let mut model = SessionModel::default();
    model.watch_terminals([first].into());
    assert_eq!(
        model.apply_frames(vec![full(first, 1), full(second, 1)]),
        Ok(vec![first])
    );
    assert!(!model.terminals.contains_key(&second));

    model.watch_terminals([first, second].into());
    assert_eq!(
        model.apply_frames(vec![delta(second, 1, 2)]),
        Ok(Vec::new()),
        "no Bootstrap for an old delta"
    );
    assert_eq!(model.apply_frames(vec![full(second, 3)]), Ok(vec![second]));
    assert_eq!(
        model.apply_frames(vec![delta(second, 3, 4)]),
        Ok(vec![second])
    );

    model.watch_terminals([second].into());
    assert!(
        !model.terminals.contains_key(&first),
        "a Pane that left the set loses its view"
    );
    assert_eq!(model.apply_frames(vec![delta(first, 1, 2)]), Ok(Vec::new()));
}

#[test]
fn a_gap_on_a_watched_pane_with_a_view_still_asks_for_a_bootstrap() {
    let pane_id = PaneId::from_u64(1);
    let mut model = SessionModel::default();
    model.watch_terminals([pane_id].into());
    model.apply_frames(vec![full(pane_id, 1)]).unwrap();
    assert_eq!(model.apply_frames(vec![delta(pane_id, 5, 6)]), Err(()));
}

/// A record without a view still gives the Pane its title, exit and bell, and a view
/// for a Pane the set dropped while the Bootstrap was on its way is not kept.
#[test]
fn a_bootstrap_keeps_every_record_and_only_the_watched_views() {
    let (first, second) = (PaneId::from_u64(1), PaneId::from_u64(2));
    let TerminalViewFrame::Full(view) = full(first, 1).frame else {
        unreachable!()
    };
    let record = |pane_id, view| condr_core::protocol::PaneTerminalSnapshot {
        pane_id,
        view,
        exited: true,
        title: Some("build".into()),
        attention: true,
        progress: None,
        command_running: false,
    };
    let mut model = SessionModel::default();
    model.watch_terminals(HashSet::new());
    model
        .apply_bootstrap(SessionBootstrap {
            server_id: ServerId(1),
            runtime_epoch: RuntimeEpoch(1),
            session_id: SessionId(1),
            sequence: 0,
            snapshot: Session::new().snapshot(),
            settings: ServerSettings::default(),
            terminals: vec![record(first, Some(view)), record(second, None)],
            agents: Vec::new(),
            workspace_git: Vec::new(),
            zoomed_panes: Vec::new(),
            tasks: None,
        })
        .unwrap();
    assert!(model.terminals.is_empty());
    for pane_id in [first, second] {
        assert!(model.exited.contains(&pane_id));
        assert!(model.attention.contains(&pane_id));
        assert_eq!(model.pane_title(pane_id).as_deref(), Some("build"));
    }
}

/// ADR 0115: a Chat has no terminal record, so its title comes with the Session, on a
/// Bootstrap and on a structure change alike.
#[test]
fn a_chats_title_comes_with_the_session() {
    let mut session = Session::new();
    let workspace = session.create_workspace("/tmp".into()).unwrap();
    let pane_id = session.workspace(workspace).unwrap().tabs()[0].panes()[0].id();
    let mut chat = |title: Option<&str>| {
        let content = ChatContent {
            title: title.map(str::to_owned),
            ..ChatContent::new(condr_core::AgentKind::Claude, "/tmp".into())
        };
        assert!(session.set_pane_content(pane_id, PaneContent::Chat(content)));
        session.snapshot()
    };
    let mut model = SessionModel::default();
    let bootstrap = SessionBootstrap {
        server_id: ServerId(1),
        runtime_epoch: RuntimeEpoch(1),
        session_id: SessionId(1),
        sequence: 0,
        snapshot: chat(Some("Login redirect")),
        settings: ServerSettings::default(),
        terminals: Vec::new(),
        agents: Vec::new(),
        workspace_git: Vec::new(),
        zoomed_panes: Vec::new(),
        tasks: None,
    };
    model.apply_bootstrap(bootstrap).unwrap();
    assert_eq!(model.pane_title(pane_id).as_deref(), Some("Login redirect"));

    model
        .apply_layout(chat(Some("Another")), Vec::new())
        .unwrap();
    assert_eq!(model.pane_title(pane_id).as_deref(), Some("Another"));
    model.apply_layout(chat(None), Vec::new()).unwrap();
    assert_eq!(model.pane_title(pane_id), None);

    // What the person calls it comes before any title (ADR 0118).
    let mut named = Session::restore(chat(Some("Another"))).unwrap();
    assert!(named.rename_pane(pane_id, "review"));
    model.apply_layout(named.snapshot(), Vec::new()).unwrap();
    assert_eq!(model.pane_title(pane_id).as_deref(), Some("review"));
}

/// ADR 0044: an agent that cleared its record is the same process with nothing to
/// show, not a new one; only a `Cleared` or another kind starts one.
#[test]
fn losing_a_record_is_not_a_new_process() {
    let mut model = SessionModel::default();
    let pane_id = PaneId::from_u64(7);
    let snapshot = |state| {
        Some(AgentSnapshot {
            session_id: None,
            kind: condr_core::AgentKind::Codex,
            state,
            detail: None,
        })
    };
    assert!(
        model
            .apply_agent(pane_id, snapshot(AgentState::Unknown))
            .started
    );
    assert!(
        !model
            .apply_agent(pane_id, snapshot(AgentState::Done))
            .started
    );
    // The Server says whether anyone looked at the Done; this Client's own look
    // clears it ahead of the Server's answer.
    assert_eq!(
        model.agent_display_state(pane_id),
        Some(AgentDisplayState::Idle)
    );
    model.agent_unseen.insert(pane_id);
    assert_eq!(
        model.agent_display_state(pane_id),
        Some(AgentDisplayState::Done)
    );
    model.mark_seen(pane_id);
    assert_eq!(
        model.agent_display_state(pane_id),
        Some(AgentDisplayState::Idle)
    );
    assert!(
        !model
            .apply_agent(pane_id, snapshot(AgentState::Unknown))
            .started
    );
    assert_eq!(
        model.agent_display_state(pane_id),
        Some(AgentDisplayState::Unknown)
    );
    assert!(!model.apply_agent(pane_id, None).started);
    assert!(
        model
            .apply_agent(pane_id, snapshot(AgentState::Unknown))
            .started
    );
}

/// ADR 0068: the Bootstrap's Tasks, kept current by events; an archived Task leaves
/// as it would leave the next Bootstrap, and a Server without Tasks leaves `None`.
#[test]
fn tasks_follow_the_bootstrap_and_their_events() {
    let task = |id, archived| Task {
        id: TaskId::from_u128(id),
        title: "t".into(),
        description: None,
        repository: None,
        order: 0,
        archived,
        workspace: (id == 2).then(|| WorkspaceId::from_u64(9)),
        made_workspace: false,
        starting: false,
        last: None,
    };
    let bootstrap = |tasks| SessionBootstrap {
        server_id: ServerId(1),
        runtime_epoch: RuntimeEpoch(1),
        session_id: SessionId(1),
        sequence: 0,
        snapshot: Session::new().snapshot(),
        settings: ServerSettings::default(),
        terminals: Vec::new(),
        agents: Vec::new(),
        workspace_git: Vec::new(),
        zoomed_panes: Vec::new(),
        tasks,
    };
    let mut model = SessionModel::default();
    model.apply_bootstrap(bootstrap(None)).unwrap();
    model.changed_task(task(1, false));
    assert!(model.tasks.is_none(), "no Tasks from a Server without them");

    model
        .apply_bootstrap(bootstrap(Some(vec![task(1, false)])))
        .unwrap();
    model.changed_task(task(2, false));
    assert_eq!(
        model
            .workspace_task(WorkspaceId::from_u64(9))
            .map(|task| task.id),
        Some(TaskId::from_u128(2))
    );
    model.changed_task(task(2, true));
    model.remove_task(TaskId::from_u128(1));
    assert_eq!(model.tasks, Some(BTreeMap::new()));
}

/// ADR 0104: a Tasks watch's reset stands in for the Tasks the model held, and reads as
/// each Task it changed and each it removed; one that changes nothing reads as nothing.
#[test]
fn a_tasks_reset_reads_as_the_changes_it_makes() {
    let task = |id, title: &str| Task {
        id: TaskId::from_u128(id),
        title: title.into(),
        description: None,
        repository: None,
        order: 0,
        archived: false,
        workspace: None,
        made_workspace: false,
        starting: false,
        last: None,
    };
    let mut model = SessionModel {
        tasks: Some(BTreeMap::from([
            (TaskId::from_u128(1), task(1, "gone")),
            (TaskId::from_u128(2), task(2, "old")),
            (TaskId::from_u128(3), task(3, "same")),
        ])),
        ..SessionModel::default()
    };
    let reset = || TaskUpdate::Reset(vec![task(2, "new"), task(3, "same"), task(4, "added")]);
    let applied = model
        .apply_task_update(reset())
        .into_iter()
        .map(|event| match event {
            AppliedEvent::Task { task, previous } => (
                task.id,
                Some(task.title),
                previous.map(|previous| previous.title),
            ),
            AppliedEvent::TaskRemoved { task } => (task, None, None),
            _ => panic!("a reset reads as Task events"),
        })
        .collect::<Vec<_>>();
    assert_eq!(
        applied,
        [
            (TaskId::from_u128(2), Some("new".into()), Some("old".into())),
            (TaskId::from_u128(4), Some("added".into()), None),
            (TaskId::from_u128(1), None, None),
        ]
    );
    assert!(model.apply_task_update(reset()).is_empty());
    assert_eq!(
        model
            .tasks
            .map(|tasks| tasks.into_keys().collect::<Vec<_>>()),
        Some([2, 3, 4].map(TaskId::from_u128).to_vec())
    );
}

mod stream;
