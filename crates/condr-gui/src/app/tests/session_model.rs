use super::*;
use condr_core::protocol::SessionEvent;
use std::hint::black_box;
use std::time::Instant;

pub(super) fn duplicate_workspaces(
    snapshot: &condr_core::SessionSnapshot,
) -> condr_core::SessionSnapshot {
    let bytes = snapshot.to_bytes().unwrap();
    // Concatenating protobuf messages appends their repeated Workspace fields.
    condr_core::SessionSnapshot::from_bytes(&[bytes.as_slice(), bytes.as_slice()].concat()).unwrap()
}

fn bootstrap(session: &Session) -> SessionBootstrap {
    SessionBootstrap {
        settings: Default::default(),
        server_id: ServerId(1),
        runtime_epoch: RuntimeEpoch(2),
        session_id: SessionId(3),
        sequence: 7,
        snapshot: session.snapshot(),
        terminals: Vec::new(),
        agents: Vec::new(),
        workspace_git: Vec::new(),
        zoomed_panes: Vec::new(),
        tasks: None,
    }
}

#[test]
fn invalid_models_preserve_the_last_valid_structure_and_terminal_state() {
    let mut session = Session::new();
    session.create_workspace(std::env::temp_dir()).unwrap();
    let workspace = &session.workspaces()[0];
    let workspace_id = workspace.id();
    let tab_id = workspace.tabs()[0].id();
    let pane_id = workspace.tabs()[0].focused_pane().unwrap().id();
    let mut connection = connection_with_io();
    assert!(connection.session().is_none());
    let mut valid = bootstrap(&session);
    valid.terminals = vec![PaneTerminalSnapshot {
        view: Some(terminal_view(11, "keep terminal")),
        title: Some("keep title".into()),
        ..terminal_record(pane_id)
    }];
    valid.zoomed_panes = vec![pane_id];
    connection.apply_bootstrap(valid).unwrap();
    connection.set_view(workspace_id, Some(tab_id));
    let terminal = connection.model.terminals()[&pane_id].view.clone();
    let mut invalid = bootstrap(&session);
    invalid.server_id = ServerId(100);
    invalid.runtime_epoch = RuntimeEpoch(200);
    invalid.session_id = SessionId(300);
    invalid.sequence = 99;
    invalid.snapshot = duplicate_workspaces(&invalid.snapshot);
    let invalid_layout = invalid.snapshot.clone();

    assert!(connection.apply_bootstrap(invalid).is_err());
    assert!(
        receive(
            &mut connection,
            SessionEvent::LayoutChanged {
                snapshot: invalid_layout,
                zoomed_panes: Vec::new(),
            },
        )
        .is_err()
    );
    assert_eq!(connection.session().unwrap().snapshot(), session.snapshot());
    assert_eq!(connection.model.server_id(), Some(ServerId(1)));
    assert_eq!(connection.model.runtime_epoch(), Some(RuntimeEpoch(2)));
    assert_eq!(connection.model.session_id(), Some(SessionId(3)));
    assert_eq!(connection.model.sequence(), 7);
    assert_eq!(connection.view_workspace, Some(workspace_id));
    assert_eq!(connection.view_tabs.get(&workspace_id), Some(&tab_id));
    assert!(connection.model.zoomed_panes().contains(&pane_id));
    assert_eq!(connection.model.terminal_titles()[&pane_id], "keep title");
    assert!(std::sync::Arc::ptr_eq(
        &connection.model.terminals()[&pane_id].view,
        &terminal
    ));
}

#[test]
fn borrowed_models_keep_local_dock_edits_out_of_the_authoritative_structure() {
    let mut session = Session::new();
    session.create_workspace(std::env::temp_dir()).unwrap();
    let workspace_id = session.workspaces()[0].id();
    let tab_id = session.workspaces()[0].tabs()[0].id();
    let pane_id = session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    session
        .split_pane(pane_id, condr_core::SplitDirection::Horizontal, 0.5)
        .unwrap();
    let mut connection = connection_with_io();
    connection.apply_bootstrap(bootstrap(&session)).unwrap();
    connection.set_view(workspace_id, Some(tab_id));

    let model = connection.session().unwrap();
    assert!(std::ptr::eq(model, connection.session().unwrap()));
    let authoritative_layout = connection.dock_projection();
    let mut local = model.clone();
    assert!(local.set_tab_split_ratios(tab_id, &[0.72]));
    assert_eq!(connection.dock_projection(), authoritative_layout);
    receive(
        &mut connection,
        SessionEvent::LayoutChanged {
            snapshot: local.snapshot(),
            zoomed_panes: Vec::new(),
        },
    )
    .unwrap();
    assert_eq!(
        connection.viewed(connection.session().unwrap()),
        Some((workspace_id, tab_id))
    );
    assert_eq!(
        connection.dock_projection(),
        local.tab(tab_id).unwrap().layout().cloned()
    );
}

#[test]
fn a_closed_pane_leaves_no_attention_behind() {
    let mut session = Session::new();
    session.create_workspace(std::env::temp_dir()).unwrap();
    let pane_id = session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    let split = session
        .split_pane(pane_id, condr_core::SplitDirection::Horizontal, 0.5)
        .unwrap();
    let mut connection = connection_with_io();
    let mut rang = bootstrap(&session);
    rang.terminals = [pane_id, split]
        .map(|pane_id| PaneTerminalSnapshot {
            attention: true,
            ..terminal_record(pane_id)
        })
        .into();
    connection.apply_bootstrap(rang).unwrap();

    session.close_pane(split).unwrap();
    receive(
        &mut connection,
        SessionEvent::LayoutChanged {
            snapshot: session.snapshot(),
            zoomed_panes: Vec::new(),
        },
    )
    .unwrap();
    assert_eq!(connection.model.attention(), &[pane_id].into());
}

/// Run manually with `cargo test -p condr-gui session_model_read_cost -- --ignored --nocapture`.
#[test]
#[ignore = "reports model-query cost; timings are not a correctness assertion"]
fn session_model_read_cost() {
    let mut session = Session::new();
    for _ in 0..64 {
        session.create_workspace(std::env::temp_dir()).unwrap();
    }
    let snapshot = session.snapshot();
    let mut connection = connection_with_io();
    connection.apply_bootstrap(bootstrap(&session)).unwrap();
    let queries = 2_000;
    let start = Instant::now();
    for _ in 0..queries {
        black_box(
            Session::restore(black_box(&snapshot).clone())
                .unwrap()
                .workspaces()
                .len(),
        );
    }
    let restore_elapsed = start.elapsed();
    let start = Instant::now();
    for _ in 0..queries {
        black_box(black_box(&connection).session().unwrap().workspaces().len());
    }
    println!(
        "64 Workspaces / {queries} reads: snapshot restore {restore_elapsed:?}; borrowed model {:?}",
        start.elapsed()
    );
}
