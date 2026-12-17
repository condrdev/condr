use condr_core::protocol::*;
use condr_core::{
    AgentSnapshot, PaneId, SplitDirection, TabId, TerminalView, TerminalViewFrame, WorkspaceId,
};
use std::path::PathBuf;

/// A frame's varint length prefix (ADR 0028).
fn varint(mut value: u64) -> Vec<u8> {
    let mut bytes = Vec::new();
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            bytes.push(byte);
            return bytes;
        }
        bytes.push(byte | 0x80);
    }
}

#[test]
fn hello_round_trip_uses_a_varint_length_prefix() {
    let message = ClientHandshake::Hello(Hello::new("test"));
    let mut bytes = Vec::new();
    write_message(&mut bytes, &message).unwrap();
    assert_eq!(usize::from(bytes[0]), bytes.len() - 1);
    assert_eq!(
        read_message::<_, ClientHandshake>(&mut bytes.as_slice()).unwrap(),
        message
    );
}

/// The Companion's `push` hint (ADR 0047) survives the wire.
#[test]
fn hello_push_round_trips() {
    let message = ClientHandshake::Hello(Hello {
        push: true,
        ..Hello::new("phone")
    });
    let mut bytes = Vec::new();
    write_message(&mut bytes, &message).unwrap();
    assert_eq!(
        read_message::<_, ClientHandshake>(&mut bytes.as_slice()).unwrap(),
        message
    );
}

/// The handshake is frozen (ADR 0027, 0028): these are protocol 1's first frames, and
/// every later build must keep reading them, with or without fields added since.
#[test]
fn handshake_frames_from_protocol_1_keep_decoding() {
    let hello = [
        &[24, 0x0a, 22][..], // frame length, ClientHandshake.hello
        &[0x08, 7],          // protocol
        &[0x12, 9],          // build
        b"1.2.3+abc",
        &[0x1a, 3], // client_name
        b"gui",
        &[0x20, 1],  // min_server_protocol
        &[0x78, 42], // field 15, unknown to this build
    ]
    .concat();
    assert_eq!(
        read_message::<_, ClientHandshake>(&mut hello.as_slice()).unwrap(),
        ClientHandshake::Hello(Hello {
            protocol: 7,
            build: "1.2.3+abc".into(),
            client_name: "gui".into(),
            min_server_protocol: 1,
            // Absent on the wire from a Client that predates it.
            push: false,
            tasks: false,
        })
    );

    let welcome = [
        &[20][..],  // frame length
        &[0x08, 7], // protocol
        &[0x12, 5], // build
        b"1.2.3",
        &[0x18, 0x82, 0x02], // server_id
        &[0x20, 1],          // session_id
        &[0x2a, 2, 0x0a, 0], // refusal: incompatible_protocol
        &[0x30, 1],          // min_client_protocol
    ]
    .concat();
    let decoded = read_message::<_, Welcome>(&mut welcome.as_slice()).unwrap();
    assert_eq!(
        decoded,
        Welcome {
            protocol: 7,
            build: "1.2.3".into(),
            server_id: ServerId(0x0102),
            session_id: SessionId(1),
            refusal: Some(Refusal::IncompatibleProtocol),
            min_client_protocol: 1,
            // Absent on the wire from a Server that predates them.
            device_name: String::new(),
            pairing: None,
            methods: Vec::new(),
        }
    );
    let mut encoded = Vec::new();
    write_message(&mut encoded, &decoded).unwrap();
    assert_eq!(
        encoded, welcome,
        "and this build still writes them the same way"
    );

    // A refusal reason from a newer Server reads as one this build does not know.
    // Field 15, which no reason uses yet.
    let newer = [&[8][..], &[0x2a, 2, 0x7a, 0], &[0x30, 1, 0x08, 1]].concat();
    assert_eq!(
        read_message::<_, Welcome>(&mut newer.as_slice())
            .unwrap()
            .refusal,
        Some(Refusal::Unknown)
    );
}

#[test]
fn layout_command_round_trip_preserves_creation_options() {
    for command in [
        LayoutCommand::CreateWorkspace {
            name: Some("worker".into()),
            root_directory: PathBuf::from("projects/condr"),
        },
        LayoutCommand::CreateWorkspaceDirectory {
            parent_directory: PathBuf::from("/home/me/src"),
            directory_name: "condr".into(),
            name: Some("worker".into()),
            clone_url: Some("git@github.com:condrdev/condr.git".into()),
        },
        LayoutCommand::CreateWorkspaceDirectory {
            parent_directory: PathBuf::from("/home/me/src"),
            directory_name: "scratch".into(),
            name: None,
            clone_url: None,
        },
    ] {
        let message = ClientMessage::Layout {
            server_id: ServerId(4),
            session_id: SessionId(1),
            request_id: 9,
            command,
        };
        let mut bytes = Vec::new();
        write_message(&mut bytes, &message).unwrap();
        assert_eq!(
            read_message::<_, ClientMessage>(&mut bytes.as_slice()).unwrap(),
            message
        );
    }
}

#[test]
fn terminal_key_round_trip_preserves_its_event_kind() {
    for kind in [
        condr_core::TerminalKeyEventKind::Press,
        condr_core::TerminalKeyEventKind::Repeat,
        condr_core::TerminalKeyEventKind::Release,
    ] {
        let message = ClientMessage::Terminal {
            server_id: ServerId(4),
            session_id: SessionId(1),
            pane_id: PaneId::from_u64(3),
            command: condr_core::TerminalCommand::Key {
                key: condr_core::TerminalKey::Character("c".into()),
                modifiers: condr_core::TerminalModifiers {
                    control: true,
                    ..condr_core::TerminalModifiers::default()
                },
                kind,
            },
        };
        let mut bytes = Vec::new();
        write_message(&mut bytes, &message).unwrap();
        assert_eq!(
            read_message::<_, ClientMessage>(&mut bytes.as_slice()).unwrap(),
            message
        );
    }
}

#[test]
fn scrolling_to_a_row_and_searching_round_trip() {
    use condr_core::{TerminalCommand, TerminalScroll, TerminalSearchStep};
    for command in [
        TerminalCommand::Scroll(TerminalScroll::Row(70_000)),
        TerminalCommand::Search("error[E".into()),
        TerminalCommand::Search(String::new()),
        TerminalCommand::SearchStep(TerminalSearchStep::Older),
        TerminalCommand::SearchStep(TerminalSearchStep::Newer),
    ] {
        let message = ClientMessage::Terminal {
            server_id: ServerId(4),
            session_id: SessionId(1),
            pane_id: PaneId::from_u64(3),
            command,
        };
        let mut bytes = Vec::new();
        write_message(&mut bytes, &message).unwrap();
        assert_eq!(
            read_message::<_, ClientMessage>(&mut bytes.as_slice()).unwrap(),
            message
        );
    }
}

#[test]
fn worktree_command_round_trip_preserves_its_target() {
    let mut session = condr_core::Session::new();
    let parent_workspace_id = session
        .create_workspace(PathBuf::from("projects/condr"))
        .expect("Workspace capacity");
    let message = ClientMessage::Layout {
        server_id: ServerId(4),
        session_id: SessionId(1),
        request_id: 10,
        command: LayoutCommand::CreateWorktree {
            parent_workspace_id,
            branch: "feature/phase-five".into(),
            start: Some("origin/main".into()),
            setup: condr_core::WorktreeSetup::Run(Some("pnpm install".into())),
            folder: Some(condr_core::WorktreeFolder {
                location: "C:\\src\\condr.worktrees".into(),
                name: "phase-five".into(),
            }),
            copy_include: true,
        },
    };
    let mut bytes = Vec::new();
    write_message(&mut bytes, &message).unwrap();
    assert_eq!(
        read_message::<_, ClientMessage>(&mut bytes.as_slice()).unwrap(),
        message
    );
}

#[test]
fn subscription_rejection_round_trip_preserves_identity() {
    let message = ServerMessage::SubscriptionRejected {
        server_id: ServerId(4),
        session_id: SessionId(7),
        reason: "event cursor expired".into(),
    };
    let mut bytes = Vec::new();
    write_message(&mut bytes, &message).unwrap();
    assert_eq!(
        read_message::<_, ServerMessage>(&mut bytes.as_slice()).unwrap(),
        message
    );
}

#[test]
fn snapshot_rejection_round_trip_preserves_identity() {
    let message = ServerMessage::SnapshotRejected {
        server_id: ServerId(4),
        session_id: SessionId(7),
        reason: "unknown Session".into(),
    };
    let mut bytes = Vec::new();
    write_message(&mut bytes, &message).unwrap();
    assert_eq!(
        read_message::<_, ServerMessage>(&mut bytes.as_slice()).unwrap(),
        message
    );
}

#[test]
fn layout_rejection_round_trip_keeps_request_correlation() {
    let message = ServerMessage::LayoutRejected {
        server_id: ServerId(4),
        session_id: SessionId(7),
        request_id: 11,
        reason: "unknown Workspace".into(),
        kind: condr_core::protocol::LayoutRejection::TeardownFailed,
    };
    let mut bytes = Vec::new();
    write_message(&mut bytes, &message).unwrap();
    assert_eq!(
        read_message::<_, ServerMessage>(&mut bytes.as_slice()).unwrap(),
        message
    );
}

#[test]
fn layout_applied_round_trip_keeps_request_and_sequence_correlation() {
    let message = ServerMessage::LayoutApplied {
        server_id: ServerId(4),
        session_id: SessionId(7),
        request_id: 12,
        sequence: 31,
        result: LayoutResult::WorkspaceCreated {
            workspace_id: WorkspaceId::from_u64(21),
            tab_id: TabId::from_u64(22),
            pane_id: PaneId::from_u64(23),
        },
    };
    let mut bytes = Vec::new();
    write_message(&mut bytes, &message).unwrap();
    assert_eq!(
        read_message::<_, ServerMessage>(&mut bytes.as_slice()).unwrap(),
        message
    );
}

#[test]
fn bootstrap_header_round_trip_uses_the_flat_snapshot_schema() {
    let mut session = condr_core::Session::new();
    session
        .create_workspace(PathBuf::from("projects/condr"))
        .expect("Workspace capacity");
    let pane_id = session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    session
        .split_pane(pane_id, SplitDirection::Horizontal, 0.5)
        .expect("Pane exists");
    let message = ServerMessage::Bootstrap(BootstrapHeader {
        settings: Default::default(),
        server_id: ServerId(4),
        runtime_epoch: RuntimeEpoch(5),
        session_id: SessionId(1),
        sequence: 0,
        snapshot: session.snapshot(),
        batch_count: 0,
    });

    let mut bytes = Vec::new();
    write_message(&mut bytes, &message).unwrap();
    assert_eq!(
        read_message::<_, ServerMessage>(&mut bytes.as_slice()).unwrap(),
        message
    );
}

#[test]
fn oversized_frame_is_rejected_before_allocation() {
    let bytes = varint(MAX_FRAME_SIZE as u64 + 1);
    assert!(matches!(
        read_message::<_, ClientMessage>(&mut bytes.as_slice()),
        Err(FramingError::Oversized { .. })
    ));
}

#[test]
fn forged_collection_length_is_rejected_without_allocating_it() {
    // A `snapshot_request` claiming four gigabytes inside a six-byte frame.
    let payload = [0x0a, 0xff, 0xff, 0xff, 0xff, 0x0f];
    let mut frame = varint(payload.len() as u64);
    frame.extend_from_slice(&payload);

    assert!(matches!(
        read_message::<_, ClientMessage>(&mut frame.as_slice()),
        Err(FramingError::Codec(_))
    ));
}

#[test]
fn bootstrap_assembler_reassembles_multiple_record_chunks() {
    let (mut header, pane_id, workspace_id) = bootstrap_header(0);
    let records = vec![
        BootstrapRecord::Terminal(large_terminal_snapshot(pane_id)),
        BootstrapRecord::Agent(PaneAgentSnapshot {
            pane_id,
            agent: AgentSnapshot {
                session_id: None,
                kind: condr_core::AgentKind::Codex,
                state: condr_core::AgentState::Done,
                detail: None,
            },
            unseen: true,
        }),
        BootstrapRecord::WorkspaceGit(WorkspaceGitSnapshot {
            workspace_id,
            repositories: vec![RepositoryGitSnapshot {
                directory: Default::default(),
                branch: Some("feature/wire-chunks".into()),
                linked_worktree: true,
                upstream: Some(condr_core::GitUpstream {
                    ahead: 2,
                    behind: 1,
                }),
                changes: Default::default(),
                base: Some(condr_core::protocol::GitBaseChanges {
                    branch: "origin/main".into(),
                    changes: Default::default(),
                    ahead: 3,
                    behind: 12,
                }),
                head: Some(condr_core::protocol::GitHead {
                    commit: Some("8f3c".into()),
                }),
            }],
        }),
        BootstrapRecord::ZoomedPane(pane_id),
    ];
    let batches = bootstrap_batches(header.server_id, header.session_id, &records);
    assert!(batches.len() > records.len());
    header.batch_count = batches.len() as u32;

    let mut assembler = BootstrapAssembler::new(header).unwrap();
    for batch in batches {
        assembler.push(batch).unwrap();
    }
    let assembled = assembler.finish().unwrap();

    assert_eq!(
        assembled.terminals,
        vec![match records[0].clone() {
            BootstrapRecord::Terminal(terminal) => terminal,
            _ => unreachable!(),
        }]
    );
    assert_eq!(
        assembled.agents,
        vec![match records[1].clone() {
            BootstrapRecord::Agent(agent) => agent,
            _ => unreachable!(),
        }]
    );
    assert_eq!(
        assembled.workspace_git,
        vec![match records[2].clone() {
            BootstrapRecord::WorkspaceGit(git) => git,
            _ => unreachable!(),
        }]
    );
    assert_eq!(assembled.zoomed_panes, vec![pane_id]);
}

#[test]
fn bootstrap_assembler_rejects_order_identity_and_chunk_errors() {
    let (header, pane_id, _) = bootstrap_header(1);
    let payload = encode_bootstrap_record(&BootstrapRecord::ZoomedPane(pane_id)).unwrap();

    let mut assembler = BootstrapAssembler::new(header.clone()).unwrap();
    let mut out_of_order = bootstrap_batch(&header, 1, 0, 0, 1, payload.clone());
    assert!(assembler.push(out_of_order.clone()).is_err());

    out_of_order.batch_index = 0;
    out_of_order.server_id = ServerId(header.server_id.0 + 1);
    let mut assembler = BootstrapAssembler::new(header.clone()).unwrap();
    assert!(assembler.push(out_of_order).is_err());

    let mut assembler = BootstrapAssembler::new(header.clone()).unwrap();
    assert!(
        assembler
            .push(bootstrap_batch(&header, 0, 0, 1, 2, payload.clone()))
            .is_err()
    );

    let mut assembler = BootstrapAssembler::new(header).unwrap();
    assert!(
        assembler
            .push(BootstrapBatch {
                server_id: ServerId(4),
                session_id: SessionId(1),
                batch_index: 0,
                record_index: 0,
                chunk_index: 0,
                chunk_count: 1,
                payload: vec![0; MAX_CHUNK_PAYLOAD_SIZE + 1],
            })
            .is_err()
    );
}

#[test]
fn maximum_chunk_payloads_fit_the_outer_protocol_frame() {
    let (header, pane_id, _) = bootstrap_header(1);
    let messages = [
        ServerMessage::BootstrapBatch(bootstrap_batch(
            &header,
            0,
            0,
            0,
            1,
            vec![0; MAX_CHUNK_PAYLOAD_SIZE],
        )),
        ServerMessage::TerminalFrameChunk(TerminalFrameChunk {
            server_id: header.server_id,
            session_id: header.session_id,
            pane_id,
            revision: 1,
            chunk_index: 0,
            chunk_count: 1,
            payload: vec![0; MAX_CHUNK_PAYLOAD_SIZE],
        }),
    ];

    for message in messages {
        let mut frame = Vec::new();
        write_message(&mut frame, &message).unwrap();
        assert!(frame.len() <= MAX_FRAME_SIZE + 4);
    }
}

#[test]
fn bootstrap_assembler_rejects_oversized_records_before_decode() {
    let full_chunks = MAX_CHUNKED_RECORD_SIZE / MAX_CHUNK_PAYLOAD_SIZE;
    let tail = MAX_CHUNKED_RECORD_SIZE % MAX_CHUNK_PAYLOAD_SIZE;
    assert!(tail > 0, "the limit is not a whole number of chunks");
    let (header, _, _) = bootstrap_header(full_chunks as u32 + 1);
    let mut assembler = BootstrapAssembler::new(header.clone()).unwrap();
    for chunk_index in 0..full_chunks {
        assembler
            .push(bootstrap_batch(
                &header,
                chunk_index as u32,
                0,
                chunk_index as u32,
                full_chunks as u32 + 1,
                vec![0; MAX_CHUNK_PAYLOAD_SIZE],
            ))
            .unwrap();
    }
    assert!(
        assembler
            .push(bootstrap_batch(
                &header,
                full_chunks as u32,
                0,
                full_chunks as u32,
                full_chunks as u32 + 1,
                vec![0; tail + 1],
            ))
            .is_err()
    );
}

#[test]
fn chunked_record_codecs_reject_trailing_and_oversized_payloads() {
    let (_, pane_id, _) = bootstrap_header(0);
    let record = BootstrapRecord::ZoomedPane(pane_id);
    let mut encoded = encode_bootstrap_record(&record).unwrap();
    assert_eq!(decode_bootstrap_record(&encoded).unwrap(), Some(record));
    encoded.push(0);
    assert!(decode_bootstrap_record(&encoded).is_err());

    let frame = PaneTerminalFrame {
        pane_id,
        frame: TerminalViewFrame::Full(terminal_snapshot(pane_id, "frame".into()).view.unwrap()),
    };
    let encoded = encode_pane_terminal_frame(&frame).unwrap();
    assert_eq!(decode_pane_terminal_frame(&encoded).unwrap(), Some(frame));
    assert!(decode_pane_terminal_frame(&vec![0; MAX_CHUNKED_RECORD_SIZE + 1]).is_err());
}

#[test]
fn bootstrap_assembler_rejects_duplicate_ids_per_record_kind() {
    let (header, pane_id, workspace_id) = bootstrap_header(2);
    let duplicate_records = [
        BootstrapRecord::Terminal(terminal_snapshot(pane_id, "terminal".into())),
        BootstrapRecord::Agent(PaneAgentSnapshot {
            pane_id,
            agent: AgentSnapshot {
                session_id: None,
                kind: condr_core::AgentKind::Claude,
                state: condr_core::AgentState::Idle,
                detail: None,
            },
            unseen: false,
        }),
        BootstrapRecord::WorkspaceGit(WorkspaceGitSnapshot {
            workspace_id,
            repositories: vec![RepositoryGitSnapshot {
                directory: Default::default(),
                branch: None,
                linked_worktree: false,
                upstream: None,
                changes: Default::default(),
                base: None,
                head: None,
            }],
        }),
        BootstrapRecord::ZoomedPane(pane_id),
    ];

    for record in duplicate_records {
        let payload = encode_bootstrap_record(&record).unwrap();
        let mut assembler = BootstrapAssembler::new(header.clone()).unwrap();
        assembler
            .push(bootstrap_batch(&header, 0, 0, 0, 1, payload.clone()))
            .unwrap();
        assert!(
            assembler
                .push(bootstrap_batch(&header, 1, 1, 0, 1, payload))
                .is_err()
        );
    }
}

#[test]
fn bootstrap_assembler_finishes_an_empty_bootstrap() {
    let (header, _, _) = bootstrap_header(0);
    let expected = SessionBootstrap {
        settings: Default::default(),
        server_id: header.server_id,
        runtime_epoch: header.runtime_epoch,
        session_id: header.session_id,
        sequence: header.sequence,
        snapshot: header.snapshot.clone(),
        terminals: Vec::new(),
        agents: Vec::new(),
        workspace_git: Vec::new(),
        zoomed_panes: Vec::new(),
        tasks: None,
    };
    assert_eq!(
        BootstrapAssembler::new(header).unwrap().finish().unwrap(),
        expected
    );
}

fn bootstrap_header(batch_count: u32) -> (BootstrapHeader, PaneId, WorkspaceId) {
    let mut session = condr_core::Session::new();
    let workspace_id = session
        .create_workspace(PathBuf::from("projects/condr"))
        .expect("Workspace capacity");
    let pane_id = session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    (
        BootstrapHeader {
            settings: Default::default(),
            server_id: ServerId(4),
            runtime_epoch: RuntimeEpoch(5),
            session_id: SessionId(1),
            sequence: 7,
            snapshot: session.snapshot(),
            batch_count,
        },
        pane_id,
        workspace_id,
    )
}

fn terminal_snapshot(pane_id: PaneId, text: String) -> PaneTerminalSnapshot {
    PaneTerminalSnapshot {
        pane_id,
        view: Some(TerminalView {
            selection: None,
            revision: 11,
            size: condr_core::TerminalSize::new(1, 1),
            display_offset: 0,
            history_rows: 1_000,
            search: Default::default(),
            mouse_tracking: condr_core::TerminalMouseTracking::None,
            cells: vec![condr_core::TerminalCell {
                text: text.into(),
                foreground: condr_core::TerminalColor::Default,
                background: condr_core::TerminalColor::Default,
                underline_color: condr_core::TerminalColor::Default,
                flags: 0,
                hyperlink: None,
            }],
            cursor: None,
            images: Vec::new(),
        }),
        exited: false,
        title: None,
        attention: false,
        progress: None,
        command_running: false,
    }
}

/// A full screen of cells at the per-cell text limit's neighbourhood: larger than one
/// chunk, so its record spans several.
fn large_terminal_snapshot(pane_id: PaneId) -> PaneTerminalSnapshot {
    let mut snapshot = terminal_snapshot(pane_id, String::new());
    let view = snapshot.view.as_mut().unwrap();
    view.size = condr_core::TerminalSize::new(64, 1024);
    view.cells = vec![
        condr_core::TerminalCell {
            text: "x".repeat(40).into(),
            foreground: condr_core::TerminalColor::Default,
            background: condr_core::TerminalColor::Default,
            underline_color: condr_core::TerminalColor::Default,
            flags: 0,
            hyperlink: None,
        };
        64 * 1024
    ];
    snapshot
}

fn bootstrap_batches(
    server_id: ServerId,
    session_id: SessionId,
    records: &[BootstrapRecord],
) -> Vec<BootstrapBatch> {
    let mut batches = Vec::new();
    for (record_index, record) in records.iter().enumerate() {
        let payload = encode_bootstrap_record(record).unwrap();
        let chunk_count = payload.len().div_ceil(MAX_CHUNK_PAYLOAD_SIZE) as u32;
        for (chunk_index, payload) in payload.chunks(MAX_CHUNK_PAYLOAD_SIZE).enumerate() {
            batches.push(BootstrapBatch {
                server_id,
                session_id,
                batch_index: batches.len() as u32,
                record_index: record_index as u32,
                chunk_index: chunk_index as u32,
                chunk_count,
                payload: payload.to_vec(),
            });
        }
    }
    batches
}

fn bootstrap_batch(
    header: &BootstrapHeader,
    batch_index: u32,
    record_index: u32,
    chunk_index: u32,
    chunk_count: u32,
    payload: Vec<u8>,
) -> BootstrapBatch {
    BootstrapBatch {
        server_id: header.server_id,
        session_id: header.session_id,
        batch_index,
        record_index,
        chunk_index,
        chunk_count,
        payload,
    }
}

#[test]
fn bootstrap_batch_frame_overhead_covers_the_envelope_and_framing() {
    let mut bytes = Vec::new();
    write_message(
        &mut bytes,
        &ServerMessage::BootstrapBatch(BootstrapBatch {
            server_id: ServerId(u64::MAX),
            session_id: SessionId(u64::MAX),
            batch_index: u32::MAX,
            record_index: u32::MAX,
            chunk_index: u32::MAX,
            chunk_count: u32::MAX,
            payload: Vec::new(),
        }),
    )
    .unwrap();
    assert!(bytes.len() <= BOOTSTRAP_BATCH_FRAME_OVERHEAD);
}

#[test]
fn a_pasted_image_gets_its_own_frame_allowance_and_nothing_else_does() {
    let image = ClientMessage::PasteImage {
        server_id: ServerId(1),
        session_id: SessionId(2),
        pane_id: PaneId::from_u64(3),
        format: ClipboardImageFormat::Png,
        bytes: vec![7; 3 * 1024 * 1024],
    };
    let mut frame = Vec::new();
    assert!(
        write_message(&mut frame, &image).is_err(),
        "over the normal limit"
    );
    write_client_message(&mut frame, &image).unwrap();
    assert!(matches!(
        read_message::<_, ClientMessage>(&mut frame.as_slice()),
        Err(FramingError::Oversized { .. })
    ));
    let (decoded, size) =
        read_message_with_limit::<_, ClientMessage>(&mut frame.as_slice(), MAX_IMAGE_FRAME_SIZE)
            .unwrap();
    assert_eq!(decoded, image);
    assert!(size > MAX_FRAME_SIZE);

    let ping = ClientMessage::Ping {
        server_id: ServerId(1),
        nonce: 9,
    };
    assert_eq!(ping.frame_limit(), MAX_FRAME_SIZE);
    assert_eq!(ClipboardImageFormat::Jpeg.extension(), "jpg");
}

#[test]
fn the_largest_image_reply_fits_one_frame() {
    let message = ServerMessage::FileContent {
        request_id: u64::MAX,
        workspace_id: WorkspaceId::from_u64(u64::MAX),
        path: "a/".repeat(2048).into(),
        result: Ok(condr_core::FileContent::Image {
            bytes: vec![7; condr_core::protocol::MAX_IMAGE_BYTES as usize],
        }),
    };
    let mut frame = Vec::new();
    write_message(&mut frame, &message).unwrap();
    assert_eq!(
        read_message::<_, ServerMessage>(&mut frame.as_slice()).unwrap(),
        message
    );
}

#[test]
fn server_admin_commands_round_trip() {
    let message = ClientMessage::ServerAdmin {
        server_id: ServerId(7),
        command: ServerAdminCommand::SaveListen {
            address: Some("127.0.0.1:4242".into()),
        },
    };
    let mut frame = Vec::new();
    write_client_message(&mut frame, &message).unwrap();
    assert_eq!(
        read_message::<_, ClientMessage>(&mut frame.as_slice()).unwrap(),
        message
    );
}

/// The record limit is the largest legitimate record plus a margin (ADR 0028): every
/// cell of the largest grid at the per-cell text limit, every cell linked, the hyperlink
/// table full, and the widest colors.
#[test]
fn the_largest_terminal_record_fits_the_record_limit() {
    const CELLS: usize = 65_536;
    const CELL_TEXT: usize = 256;
    const URI: usize = 8 * 1024;
    let links = 4 * 1024 * 1024 / URI;
    let cells = (0..CELLS)
        .map(|index| condr_core::TerminalCell {
            text: "x".repeat(CELL_TEXT).into(),
            foreground: condr_core::TerminalColor::Rgb {
                red: 255,
                green: 255,
                blue: 255,
            },
            background: condr_core::TerminalColor::Rgb {
                red: 255,
                green: 255,
                blue: 255,
            },
            underline_color: condr_core::TerminalColor::Rgb {
                red: 255,
                green: 255,
                blue: 255,
            },
            flags: u32::MAX,
            hyperlink: Some(format!("{:08}{}", index % links, "x".repeat(URI - 8)).into()),
        })
        .collect();
    let mut snapshot = terminal_snapshot(PaneId::from_u64(u64::MAX), "x".into());
    let view = snapshot.view.as_mut().unwrap();
    view.size = condr_core::TerminalSize::new(256, 256);
    view.cells = cells;
    snapshot.title = Some("t".repeat(4096));
    let encoded = encode_bootstrap_record(&BootstrapRecord::Terminal(snapshot)).unwrap();
    assert!(
        encoded.len() + encoded.len() / 8 <= MAX_CHUNKED_RECORD_SIZE,
        "{} bytes leave under an eighth of the limit spare",
        encoded.len()
    );
}

/// A frame over the normal limit that is not exactly one pasted image is refused before
/// it is decoded (ADR 0028).
#[test]
fn only_a_pasted_image_may_arrive_over_the_normal_frame_limit() {
    let layout = ClientMessage::Layout {
        server_id: ServerId(1),
        session_id: SessionId(1),
        request_id: 1,
        command: LayoutCommand::SetSplitRatios {
            tab_id: TabId::from_u64(1),
            ratios: vec![0.5; MAX_FRAME_SIZE / 4],
        },
    };
    let mut frame = Vec::new();
    write_message_with_limit(&mut frame, &layout, MAX_IMAGE_FRAME_SIZE).unwrap();
    let read =
        read_message_with_limit::<_, ClientMessage>(&mut frame.as_slice(), MAX_IMAGE_FRAME_SIZE);
    assert!(
        matches!(read, Err(FramingError::Oversized { .. })),
        "{} bytes: {read:?}",
        frame.len()
    );
}

/// A Workspace request that fails as a whole is answered in the reply that answers it,
/// with its request id, Workspace and what that reply repeats back.
#[test]
fn a_refused_workspace_request_is_answered_in_its_own_reply() {
    let workspace_id = WorkspaceId::from_u64(4);
    let path = RelativePathBuf::from("src/lib.rs");
    let repository = RelativePathBuf::new();
    fn reason<T>() -> Result<T, String> {
        Err("unknown Server".into())
    }
    let cases = [
        (
            WorkspaceRequest::GitDiff {
                path: path.clone(),
                against: DiffBase::Head,
                full_context: false,
                commit: None,
            },
            ServerMessage::GitDiff {
                request_id: 7,
                workspace_id,
                path: path.clone(),
                result: reason(),
            },
        ),
        (
            WorkspaceRequest::GitOldFile {
                path: path.clone(),
                against: DiffBase::MergeBase,
            },
            ServerMessage::GitOldFile {
                request_id: 7,
                workspace_id,
                path: path.clone(),
                result: reason(),
            },
        ),
        (
            WorkspaceRequest::GitLog {
                from: Vec::new(),
                start: condr_core::LogStart::Head,
                filter: condr_core::LogFilter::default(),
                skip: 0,
                limit: 10,
                repository: repository.clone(),
            },
            ServerMessage::GitLog {
                request_id: 7,
                workspace_id,
                result: reason(),
            },
        ),
        (
            WorkspaceRequest::GitBranches {
                fetch: true,
                start: None,
            },
            ServerMessage::GitBranches {
                request_id: 7,
                workspace_id,
                result: reason(),
            },
        ),
        (
            WorkspaceRequest::GitCommitBranches {
                commit: "abc".into(),
                repository: repository.clone(),
            },
            ServerMessage::GitCommitBranches {
                request_id: 7,
                workspace_id,
                commit: "abc".into(),
                result: reason(),
            },
        ),
        (
            WorkspaceRequest::GitCommit {
                commit: "abc".into(),
                repository,
            },
            ServerMessage::GitCommit {
                request_id: 7,
                workspace_id,
                commit: "abc".into(),
                result: reason(),
            },
        ),
        (
            WorkspaceRequest::WorktreeSetupStatus,
            ServerMessage::WorktreeSetupStatus {
                request_id: 7,
                workspace_id,
                status: None,
            },
        ),
        (
            WorkspaceRequest::WorktreeRemoval,
            ServerMessage::WorktreeRemoval {
                request_id: 7,
                workspace_id,
                result: reason(),
            },
        ),
        (
            WorkspaceRequest::RepositorySettings,
            ServerMessage::RepositorySettings {
                request_id: 7,
                workspace_id,
                result: reason(),
            },
        ),
        (
            WorkspaceRequest::SaveRepositorySettings {
                setup: Some("make".into()),
                teardown: None,
                include: None,
            },
            ServerMessage::RepositorySettings {
                request_id: 7,
                workspace_id,
                result: reason(),
            },
        ),
        (
            WorkspaceRequest::SaveRunConfigurations {
                configurations: Vec::new(),
                renamed: Vec::new(),
            },
            ServerMessage::RepositorySettings {
                request_id: 7,
                workspace_id,
                result: reason(),
            },
        ),
        (
            WorkspaceRequest::ListDirectory { path: path.clone() },
            ServerMessage::Directory {
                request_id: 7,
                workspace_id,
                path: path.clone(),
                result: reason(),
            },
        ),
        (
            WorkspaceRequest::ReadFile { path: path.clone() },
            ServerMessage::FileContent {
                request_id: 7,
                workspace_id,
                path: path.clone(),
                result: reason(),
            },
        ),
        (
            WorkspaceRequest::MutateFile {
                mutation: condr_core::FileMutation::Delete { path },
            },
            ServerMessage::FileMutated {
                request_id: 7,
                workspace_id,
                result: condr_core::FileMutationResult::Failed("unknown Server".into()),
            },
        ),
    ];
    for (request, reply) in cases {
        let refused = request
            .refusal(7, workspace_id)
            .answer("unknown Server".into());
        assert_eq!(refused, reply, "{request:?}");
    }
}
