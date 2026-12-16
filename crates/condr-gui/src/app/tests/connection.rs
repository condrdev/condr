use super::*;

#[test]
fn sending_without_io_preserves_the_connection_attempt_and_its_error() {
    let mut connection = ServerConnection::new(1, "test".into(), tcp("127.0.0.1:9"));
    connection.status = ConnectionStatus::Connecting;
    connection.connect_generation = 9;
    connection.outbox.send(ClientMessage::ServerAdmin {
        server_id: ServerId(1),
        command: condr_core::protocol::ServerAdminCommand::Status,
    });
    assert!(connection.status == ConnectionStatus::Connecting);
    assert_eq!(connection.connect_generation, 9);
    assert!(connection.error.is_none());

    connection.status = ConnectionStatus::Disconnected;
    connection.error = Some("update this Device".into());
    connection.outbox.send(ClientMessage::SnapshotRequest {
        session_id: SessionId(3),
    });
    assert_eq!(connection.error.as_deref(), Some("update this Device"));
}

#[test]
fn a_closed_send_queue_preserves_the_task_that_receives_disconnection() {
    let mut connection = connection_with_io();
    connection
        .apply_bootstrap(SessionBootstrap {
            settings: Default::default(),
            server_id: ServerId(1),
            runtime_epoch: RuntimeEpoch(2),
            session_id: SessionId(3),
            sequence: 7,
            snapshot: Session::new().snapshot(),
            terminals: Vec::new(),
            agents: Vec::new(),
            workspace_git: Vec::new(),
            zoomed_panes: Vec::new(),
            tasks: None,
        })
        .unwrap();
    connection.subscribe();
    assert!(
        connection
            .model
            .subscribed(ServerId(1), SessionId(3), 7, |_| true)
    );
    let (outgoing, receiver) = std::sync::mpsc::channel();
    drop(receiver);
    connection.outbox.queue = Some(outgoing);
    connection.outbox.send(ClientMessage::SnapshotRequest {
        session_id: SessionId(3),
    });
    assert!(
        connection.outbox.queue.is_some(),
        "the queued Disconnected event must still be consumed"
    );
    assert!(connection.status == ConnectionStatus::Connected);
    assert!(connection.model.synchronized());
}

#[test]
fn edit_server_fields_only_accept_host_and_port_shaped_text() {
    use crate::app::dialogs::{host_text_is_plausible, port_text_is_plausible};

    for host in [
        "",
        "jpdev",
        "lab.local",
        "10.0.0.5",
        "[fe80::1]",
        "my-box-2",
    ] {
        assert!(host_text_is_plausible(host), "{host:?}");
    }
    for host in ["lab local", "jpdev/", "h@st", "ab_c", &"x".repeat(254)] {
        assert!(!host_text_is_plausible(host), "{host:?}");
    }
    for port in ["", "1", "4242", "65535"] {
        assert!(port_text_is_plausible(port), "{port:?}");
    }
    for port in ["65536", "123456", "-1", "42a", " 1"] {
        assert!(!port_text_is_plausible(port), "{port:?}");
    }
}

#[test]
fn server_path_input_preserves_valid_whitespace() {
    assert_eq!(
        accepted_text_input("/srv/worktree ".into(), false),
        Some("/srv/worktree ".into())
    );
    assert_eq!(
        accepted_text_input("  branch-name  ".into(), true),
        Some("branch-name".into())
    );
    assert_eq!(accepted_text_input(" \t ".into(), false), None);
}

#[test]
fn authoritative_bootstrap_releases_pending_resize_for_retry() {
    let pane_id = pane_id();
    let mut pending_sizes = std::collections::HashMap::from([
        ((1, pane_id), PendingSize::new(TerminalSize::new(40, 100))),
        ((2, pane_id), PendingSize::new(TerminalSize::new(20, 80))),
    ]);

    clear_pending_sizes_for_bootstrap(&mut pending_sizes, 1);

    assert!(!pending_sizes.contains_key(&(1, pane_id)));
    assert_eq!(
        pending_sizes.get(&(2, pane_id)).map(|pending| pending.size),
        Some(TerminalSize::new(20, 80))
    );
}

#[test]
fn incomplete_bootstrap_batches_never_produce_a_partial_snapshot() {
    let mut session = Session::new();
    session
        .create_workspace(std::env::temp_dir())
        .expect("Workspace capacity");
    let pane_id = session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    let terminal = PaneTerminalSnapshot {
        pane_id,
        view: Some(terminal_view(3, "restore")),
        exited: false,
        title: None,
        attention: false,
        progress: None,
        command_running: false,
    };
    let payload = encode_bootstrap_record(&BootstrapRecord::Terminal(terminal.clone())).unwrap();
    let midpoint = payload.len() / 2;
    let header = BootstrapHeader {
        settings: Default::default(),
        server_id: ServerId(1),
        runtime_epoch: RuntimeEpoch(2),
        session_id: SessionId(1),
        sequence: 4,
        snapshot: session.snapshot(),
        batch_count: 2,
    };
    let batches = [
        BootstrapBatch {
            server_id: ServerId(1),
            session_id: SessionId(1),
            batch_index: 0,
            record_index: 0,
            chunk_index: 0,
            chunk_count: 2,
            payload: payload[..midpoint].to_vec(),
        },
        BootstrapBatch {
            server_id: ServerId(1),
            session_id: SessionId(1),
            batch_index: 1,
            record_index: 0,
            chunk_index: 1,
            chunk_count: 2,
            payload: payload[midpoint..].to_vec(),
        },
    ];
    let mut complete = Vec::new();
    for batch in &batches {
        condr_core::protocol::write_message(
            &mut complete,
            &ServerMessage::BootstrapBatch(batch.clone()),
        )
        .unwrap();
    }
    let assembled = read_bootstrap_batches(&mut complete.as_slice(), header.clone()).unwrap();
    assert_eq!(assembled.terminals, vec![terminal]);

    let mut incomplete = Vec::new();
    condr_core::protocol::write_message(
        &mut incomplete,
        &ServerMessage::BootstrapBatch(batches[0].clone()),
    )
    .unwrap();
    assert!(read_bootstrap_batches(&mut incomplete.as_slice(), header).is_err());
}
