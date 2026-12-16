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
    assert_eq!(
        connection
            .workspace_views
            .get(&workspace_id)
            .and_then(|view| view.tab),
        Some(tab_id)
    );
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
    let authoritative_layout = connection.viewed_layout();
    let mut local = model.clone();
    assert!(local.set_tab_split_ratios(tab_id, &[0.72]));
    assert_eq!(connection.viewed_layout(), authoritative_layout);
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
        connection.viewed_layout(),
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

/// ADR 0023: a Device's view as its connection holds it goes through the state file and
/// comes back onto the next run's connection to that Session; a Tab that closed in between
/// leaves its Workspace showing what the Session falls back to.
#[test]
fn a_devices_view_comes_back_from_the_state_file() {
    use crate::app::gui_state::{GuiState, ServerState};
    use crate::app::right_sidebar::RightSidebarView;
    use crate::app::server_connection::WorkspaceView;
    use std::collections::HashMap;

    let mut session = Session::new();
    let first = session.create_workspace(std::env::temp_dir()).unwrap();
    let second = session.create_workspace(std::env::temp_dir()).unwrap();
    let second_tab = session.create_tab(second, None).unwrap();
    let mut shown = connection_with_io();
    shown.apply_bootstrap(bootstrap(&session)).unwrap();
    shown.set_view(second, Some(second_tab));
    shown.folded = true;
    *shown.workspace_views.get_mut(&first).unwrap() = WorkspaceView {
        tab: None,
        sidebar_open: true,
        right_sidebar_open: true,
        right_sidebar_view: Some(RightSidebarView::Files),
        against_base: true,
    };
    let file = std::env::temp_dir().join(format!("condr-view-state-{}", std::process::id()));
    GuiState {
        servers: HashMap::from([(ServerId(1), ServerState::of(&shown, None))]),
        ..GuiState::default()
    }
    .write(&file)
    .unwrap();
    let read = GuiState::read(Some(&file));
    std::fs::remove_file(&file).unwrap();

    let mut next = connection_with_io();
    next.apply_bootstrap(bootstrap(&session)).unwrap();
    read.servers[&ServerId(1)].restore(&mut next);
    assert_eq!(next.folded, shown.folded);
    assert_eq!(next.view_workspace, Some(second));
    assert_eq!(next.workspace_views, shown.workspace_views);

    session.close_tab(second_tab).unwrap();
    let mut after_close = connection_with_io();
    after_close.apply_bootstrap(bootstrap(&session)).unwrap();
    read.servers[&ServerId(1)].restore(&mut after_close);
    assert_eq!(after_close.workspace_views[&second].tab, None);
    assert_eq!(
        after_close.workspace_views[&first],
        shown.workspace_views[&first]
    );
}
