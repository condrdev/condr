//! The rules ADR 0028 sets for values a newer peer sends, and for peer input that is
//! wrong on any protocol.

use super::*;
use crate::protocol::{
    BootstrapRecord, ClientMessage, ServerId, ServerMessage, SessionEvent, SessionId,
    UnknownMessage, WorkspaceRequest,
};
use crate::{AgentKind, TerminalMouseTracking, TerminalView};

fn view(cells: TerminalCells, rows: u32, columns: u32) -> super::TerminalView {
    super::TerminalView {
        revision: 1,
        size: Some(TerminalSize {
            rows,
            columns,
            cell_width: 0,
            cell_height: 0,
        }),
        display_offset: 0,
        history_rows: 0,
        search: None,
        mouse_tracking: super::TerminalMouseTracking::None as i32,
        hyperlinks: vec!["https://example.com".into()],
        cells: Some(cells),
        cursor: None,
        selection: None,
        images: None,
    }
}

/// Two cells, "a" and "bc", default colors, no flags, the first linked.
fn cells() -> TerminalCells {
    TerminalCells {
        text: "abc".into(),
        text_len: vec![1, 2],
        foreground: vec![0, 0],
        background: vec![0, 0],
        flags: Vec::new(),
        hyperlink: vec![1, 0],
        underline: Vec::new(),
    }
}

#[test]
fn a_valid_columnar_view_decodes() {
    let decoded = TerminalView::try_from(view(cells(), 1, 2)).unwrap();
    assert_eq!(decoded.cells[1].text, "bc");
    assert_eq!(
        decoded.cells[0].hyperlink.as_deref(),
        Some("https://example.com")
    );
    assert_eq!(decoded.cells[1].hyperlink, None);
}

#[test]
fn malformed_columnar_views_are_refused_without_a_panic() {
    type Corrupt = fn(&mut TerminalCells);
    let cases: [(&str, Corrupt, (u32, u32)); 9] = [
        (
            "unequal columns",
            |cells| {
                cells.foreground.pop();
            },
            (1, 2),
        ),
        ("length sum short", |cells| cells.text_len[1] = 1, (1, 2)),
        ("length sum long", |cells| cells.text_len[1] = 3, (1, 2)),
        (
            "off a character boundary",
            |cells| {
                cells.text = "aé".into();
                cells.text_len = vec![2, 1];
            },
            (1, 2),
        ),
        (
            "hyperlink out of range",
            |cells| cells.hyperlink[0] = 2,
            (1, 2),
        ),
        (
            "undefined color kind",
            |cells| cells.background[0] = 7 << 2,
            (1, 2),
        ),
        (
            "a 0.1 peer's named color",
            |cells| cells.foreground[0] = 256 << 2 | 1,
            (1, 2),
        ),
        (
            "cell over the byte limit",
            |cells| {
                cells.text = "x".repeat(258);
                cells.text_len = vec![1, 257];
            },
            (1, 2),
        ),
        ("cell count against size", |_| {}, (2, 2)),
    ];
    for (name, corrupt, (rows, columns)) in cases {
        let mut columns_value = cells();
        corrupt(&mut columns_value);
        assert!(
            matches!(
                TerminalView::try_from(view(columns_value, rows, columns)),
                Err(WireError::Malformed(_))
            ),
            "{name}"
        );
    }
}

#[test]
fn unknown_enum_values_decode_to_their_fallback() {
    let mut terminal = view(cells(), 1, 2);
    terminal.mouse_tracking = 99;
    let record = super::BootstrapRecord {
        record: Some(bootstrap_record::Record::Terminal(
            super::PaneTerminalSnapshot {
                pane_id: 1,
                view: Some(terminal),
                exited: false,
                title: None,
                attention: false,
                progress: None,
                command_running: false,
            },
        )),
    };
    let Some(BootstrapRecord::Terminal(terminal)) = decode_bootstrap_record(record).unwrap() else {
        panic!("a Terminal record with a newer mouse mode is still applied");
    };
    assert_eq!(
        terminal.view.unwrap().mouse_tracking,
        TerminalMouseTracking::None
    );

    let event = super::SessionEvent {
        event: Some(session_event::Event::AgentChanged(super::AgentChanged {
            pane_id: 1,
            agent: Some(super::AgentSnapshot {
                session_id: None,
                kind: 99,
                state: 99,
                detail: None,
            }),
        })),
    };
    let SessionEvent::AgentChanged {
        agent: Some(agent), ..
    } = SessionEvent::try_from(event).unwrap()
    else {
        panic!("an agent of a newer kind is still reported");
    };
    assert_eq!(agent.kind, AgentKind::Other);
    assert_eq!(agent.state, crate::AgentState::Unknown);

    // A newer Skill state reads as one an install brings up to date.
    use crate::protocol::calls::CallPayload as _;
    let skill = crate::agent_skill::SkillReport::from_wire(super::SkillReport {
        state: 99,
        agents: vec![super::AgentSkillState {
            agent: 99,
            path: "/home/me/.agents/skills/condr/SKILL.md".into(),
            state: 99,
        }],
    })
    .unwrap();
    assert_eq!(skill.state, crate::agent_skill::SkillState::Outdated);
    assert_eq!(skill.agents[0].agent, AgentKind::Other);
    assert_eq!(
        skill.agents[0].state,
        crate::agent_skill::SkillState::Outdated
    );

    // A key from a peer that predates event kinds, or that names a newer one, is a press.
    for kind in [0, 99] {
        let key = super::TerminalCommand {
            command: Some(terminal_command::Command::Key(TerminalKeyCommand {
                key: Some(super::TerminalKey {
                    key: Some(terminal_key::Key::Function(5)),
                }),
                modifiers: None,
                kind,
            })),
        };
        assert!(
            matches!(
                crate::TerminalCommand::try_from(key).unwrap(),
                crate::TerminalCommand::Key {
                    kind: crate::TerminalKeyEventKind::Press,
                    ..
                }
            ),
            "{kind}"
        );
    }
}

#[test]
fn an_unset_enum_is_malformed() {
    let agent = super::AgentSnapshot {
        session_id: None,
        kind: 0,
        state: 1,
        detail: None,
    };
    assert!(matches!(
        crate::AgentSnapshot::try_from(agent),
        Err(WireError::Malformed(_))
    ));
}

#[test]
fn an_unknown_oneof_makes_the_enclosing_message_unknown() {
    use server_message::Message;
    let server = |message| {
        ServerMessage::try_from(super::ServerMessage {
            message: Some(message),
        })
        .unwrap()
    };

    assert_eq!(
        ServerMessage::try_from(super::ServerMessage { message: None }).unwrap(),
        ServerMessage::Unknown(UnknownMessage::Reply)
    );
    assert_eq!(
        server(Message::Event(SessionEventMessage {
            server_id: 1,
            session_id: 1,
            sequence: 7,
            event: Some(super::SessionEvent { event: None }),
        })),
        ServerMessage::Unknown(UnknownMessage::Event { sequence: 7 })
    );
    assert_eq!(
        server(Message::TerminalFrame(super::TerminalFrameBatch {
            server_id: 1,
            session_id: 1,
            panes: vec![super::PaneTerminalFrame {
                pane_id: 1,
                frame: Some(super::TerminalViewFrame { frame: None }),
            }],
        })),
        ServerMessage::Unknown(UnknownMessage::TerminalFrame)
    );
    assert_eq!(
        server(Message::LayoutApplied(super::LayoutApplied {
            server_id: 1,
            session_id: 1,
            request_id: 2,
            sequence: 3,
            result: Some(super::LayoutResult { result: None }),
        })),
        ServerMessage::Unknown(UnknownMessage::Reply)
    );

    // A command naming a mouse button this build does not know is not run.
    let click = super::ClientMessage {
        message: Some(client_message::Message::Terminal(TerminalRequest {
            server_id: 1,
            session_id: 1,
            pane_id: 1,
            command: Some(super::TerminalCommand {
                command: Some(terminal_command::Command::Mouse(
                    super::TerminalMouseEvent {
                        event: Some(terminal_mouse_event::Event::Button(
                            TerminalMouseButtonEvent {
                                button: 99,
                                pressed: true,
                                position: Some(TerminalMousePosition { row: 0, column: 0 }),
                                modifiers: None,
                            },
                        )),
                    },
                )),
            }),
        })),
    };
    assert_eq!(
        ClientMessage::try_from(click).unwrap(),
        ClientMessage::Unknown
    );
    assert_eq!(
        ClientMessage::try_from(super::ClientMessage { message: None }).unwrap(),
        ClientMessage::Unknown
    );
}

#[test]
fn an_unknown_bootstrap_record_is_skipped_and_an_omitted_event_round_trips() {
    assert_eq!(
        decode_bootstrap_record(super::BootstrapRecord { record: None }).unwrap(),
        None
    );
    for event in [
        SessionEvent::Omitted,
        SessionEvent::AgentUnseenChanged {
            pane_id: crate::PaneId::from_u64(3),
            unseen: true,
        },
        SessionEvent::TerminalProgressChanged {
            pane_id: crate::PaneId::from_u64(3),
            progress: Some(crate::TerminalProgress {
                state: crate::TerminalProgressState::Error,
                percent: None,
            }),
        },
        SessionEvent::TerminalProgressChanged {
            pane_id: crate::PaneId::from_u64(3),
            progress: None,
        },
        SessionEvent::TerminalNotification {
            pane_id: crate::PaneId::from_u64(3),
            title: None,
            body: "Build finished".into(),
        },
        SessionEvent::CommandFinished {
            pane_id: crate::PaneId::from_u64(3),
            exit_code: Some(-1),
            duration_secs: 42,
        },
        SessionEvent::CommandRunningChanged {
            pane_id: crate::PaneId::from_u64(3),
            running: true,
        },
    ] {
        let encoded = super::SessionEvent::try_from(&event).unwrap();
        assert_eq!(SessionEvent::try_from(encoded).unwrap(), event);
    }
}

#[test]
fn the_proxy_setting_round_trips_and_an_older_or_newer_peer_reads_as_system() {
    use crate::protocol::{ServerSetting, ServerSettings};
    use crate::{ProxyMode, ProxySetting};
    let settings = ServerSettings {
        shell: "nu".into(),
        default_shell: "sh".into(),
        proxy: ProxySetting {
            mode: ProxyMode::Manual,
            url: "http://proxy:8080".into(),
        },
        shell_integration: true,
        chat_idle_minutes: Some(0),
    };
    let changed = SessionEvent::ServerSettingsChanged {
        settings: settings.clone(),
    };
    let encoded = super::SessionEvent::try_from(&changed).unwrap();
    assert_eq!(SessionEvent::try_from(encoded).unwrap(), changed);

    let event = |proxy| super::SessionEvent {
        event: Some(session_event::Event::ServerSettingsChanged(
            super::ServerSettings {
                shell: String::new(),
                default_shell: String::new(),
                proxy,
                shell_integration: false,
                chat_idle_minutes: None,
            },
        )),
    };
    for proxy in [
        None,
        Some(super::ProxySetting {
            mode: 99,
            url: String::new(),
        }),
    ] {
        let SessionEvent::ServerSettingsChanged { settings } =
            SessionEvent::try_from(event(proxy)).unwrap()
        else {
            panic!("settings stay settings");
        };
        assert_eq!(settings.proxy, ProxySetting::default());
        assert_eq!(settings.chat_idle_minutes, None, "it has no such setting");
    }

    for setting in [
        ServerSetting::Shell("fish".into()),
        ServerSetting::ProxyMode(ProxyMode::None),
        ServerSetting::ProxyUrl("https://proxy".into()),
        ServerSetting::ChatIdleMinutes(180),
    ] {
        let message = ClientMessage::SetServerSettings {
            server_id: crate::protocol::ServerId(1),
            setting,
        };
        let encoded = super::ClientMessage::try_from(&message).unwrap();
        assert_eq!(ClientMessage::try_from(encoded).unwrap(), message);
    }
    // Setting a mode this build does not know is not run as System.
    let newer = super::ClientMessage {
        message: Some(client_message::Message::SetServerSettings(
            super::SetServerSettings {
                server_id: 1,
                setting: Some(set_server_settings::Setting::ProxyMode(99)),
            },
        )),
    };
    assert_eq!(
        ClientMessage::try_from(newer).unwrap(),
        ClientMessage::Unknown
    );
}

#[test]
fn terminal_colors_round_trip_and_need_at_least_sixteen_ansi_colours() {
    let colors = crate::TerminalColors {
        background: 0xfafafa,
        ..crate::TerminalColors::default()
    };
    let message = ClientMessage::TerminalColors(colors);
    let mut encoded = super::ClientMessage::try_from(&message).unwrap();
    assert_eq!(ClientMessage::try_from(encoded.clone()).unwrap(), message);

    let Some(super::client_message::Message::TerminalColors(wire)) = encoded.message.as_mut()
    else {
        unreachable!()
    };
    wire.foreground = 0xff12_3456;
    wire.ansi.pop();
    assert!(ClientMessage::try_from(encoded.clone()).is_err());
    let Some(super::client_message::Message::TerminalColors(wire)) = encoded.message.as_mut()
    else {
        unreachable!()
    };
    wire.ansi.extend([0, 0x00ff_00ff]);
    let ClientMessage::TerminalColors(decoded) = ClientMessage::try_from(encoded).unwrap() else {
        unreachable!()
    };
    assert_eq!(decoded.foreground, 0x12_3456, "only RGB is kept");
    assert_eq!(
        decoded.ansi[15], 0,
        "a newer peer's extra colours are ignored"
    );
}

#[test]
fn the_pane_a_client_looks_at_and_none_round_trip() {
    for pane in [Some(crate::PaneId::from_u64(3)), None] {
        let message = ClientMessage::Looking {
            server_id: ServerId(7),
            session_id: SessionId(1),
            pane,
        };
        let encoded = super::ClientMessage::try_from(&message).unwrap();
        assert_eq!(ClientMessage::try_from(encoded).unwrap(), message);
    }
}

#[test]
fn a_watched_set_and_a_terminal_record_without_a_view_round_trip() {
    let message = ClientMessage::WatchTerminals {
        panes: [crate::PaneId::from_u64(3), crate::PaneId::from_u64(5)].into(),
    };
    let encoded = super::ClientMessage::try_from(&message).unwrap();
    assert_eq!(ClientMessage::try_from(encoded).unwrap(), message);

    // ADR 0041: a Pane outside the set still has its record, without a view.
    let record = BootstrapRecord::Terminal(crate::protocol::PaneTerminalSnapshot {
        pane_id: crate::PaneId::from_u64(3),
        view: None,
        exited: true,
        title: Some("build".into()),
        attention: true,
        progress: Some(crate::TerminalProgress {
            state: crate::TerminalProgressState::Paused,
            percent: Some(40),
        }),
        command_running: true,
    });
    assert_eq!(
        decode_bootstrap_record((&record).try_into().unwrap()).unwrap(),
        Some(record)
    );
}

fn task(id: u128, description: Option<&str>) -> crate::Task {
    crate::Task {
        id: crate::TaskId::from_u128(id),
        title: "Fix the login bug".into(),
        description: description.map(str::to_owned),
        repository: Some("/src/api".into()),
        order: -2,
        archived: false,
        workspace: Some(crate::WorkspaceId::from_u64(9)),
        made_workspace: true,
        starting: true,
        last: Some(crate::LastPlace {
            path: "/src/api-fix".into(),
            branch: Some("worktree/fix".into()),
            base_branch: Some("main".into()),
            managed: true,
            repository: Some("/src/api".into()),
        }),
    }
}

/// ADR 0068: the Tasks record, its events, every request and every reply round trip.
#[test]
fn tasks_round_trip_in_records_events_requests_and_replies() {
    let record = BootstrapRecord::Tasks(vec![task(1, None), task(2, None)]);
    assert_eq!(
        decode_bootstrap_record((&record).try_into().unwrap()).unwrap(),
        Some(record)
    );
    let empty = BootstrapRecord::Tasks(Vec::new());
    assert_eq!(
        decode_bootstrap_record((&empty).try_into().unwrap()).unwrap(),
        Some(empty),
        "an empty record still says the Server keeps Tasks"
    );
    for event in [
        SessionEvent::TaskChanged(task(3, None)),
        SessionEvent::TaskRemoved {
            task: crate::TaskId::from_u128(3),
        },
    ] {
        let wire = super::SessionEvent::try_from(&event).unwrap();
        assert_eq!(SessionEvent::try_from(wire).unwrap(), event);
    }
    let id = crate::TaskId::from_u128(4);
    use crate::protocol::{
        Failure, TaskArchive, TaskCreate, TaskEdit, TaskList, TaskReorder, TaskReply, TaskRequest,
        TaskStart, TaskStarted, kind,
    };
    for command in [
        TaskRequest::CreateTask(TaskCreate {
            title: "t".into(),
            description: "d".into(),
            repository: None,
        }),
        TaskRequest::EditTask(TaskEdit {
            task: id,
            title: None,
            description: Some("d".into()),
            repository: Some(None),
        }),
        TaskRequest::EditTask(TaskEdit {
            task: id,
            title: Some("t".into()),
            description: None,
            repository: Some(Some("/src/api".into())),
        }),
        TaskRequest::EditTask(TaskEdit {
            task: id,
            title: None,
            description: None,
            repository: None,
        }),
        TaskRequest::DeleteTask(id),
        TaskRequest::ArchiveTask(TaskArchive {
            task: id,
            close_workspace: true,
            remove_worktree: false,
        }),
        TaskRequest::RestoreTask(id),
        TaskRequest::ReorderTask(TaskReorder { task: id, index: 3 }),
        TaskRequest::GetTask(id),
        TaskRequest::ListTasks(TaskList { archived: true }),
        TaskRequest::StartTask(TaskStart {
            task: id,
            place: None,
            agent: crate::AgentKind::Codex,
            setup: crate::WorktreeSetup::Skip,
            chat: true,
        }),
        TaskRequest::StartTask(TaskStart {
            task: id,
            place: Some(crate::StartPlace::Continue),
            agent: crate::AgentKind::Claude,
            setup: crate::WorktreeSetup::IfApproved,
            chat: false,
        }),
        TaskRequest::StartTask(TaskStart {
            task: id,
            place: Some(crate::StartPlace::Workspace(crate::WorkspaceId::from_u64(
                2,
            ))),
            agent: crate::AgentKind::OpenCode,
            setup: crate::WorktreeSetup::Run(None),
            chat: false,
        }),
        TaskRequest::StartTask(TaskStart {
            task: id,
            place: Some(crate::StartPlace::NewWorktree {
                branch: Some("worktree/x".into()),
                start: Some("origin/main".into()),
                folder: Some(crate::WorktreeFolder {
                    location: "/src/api.worktrees".into(),
                    name: "x".into(),
                }),
                copy_include: false,
            }),
            agent: crate::AgentKind::Copilot,
            setup: crate::WorktreeSetup::Skip,
            chat: false,
        }),
        TaskRequest::StartTask(TaskStart {
            task: id,
            place: Some(crate::StartPlace::NewWorktree {
                branch: None,
                start: None,
                folder: None,
                copy_include: true,
            }),
            agent: crate::AgentKind::Copilot,
            setup: crate::WorktreeSetup::Run(Some("pnpm install\nmake".into())),
            chat: false,
        }),
    ] {
        let message = ClientMessage::Task {
            server_id: ServerId(1),
            request_id: 5,
            command,
        };
        let wire = super::ClientMessage::try_from(&message).unwrap();
        assert_eq!(ClientMessage::try_from(wire).unwrap(), message);
    }
    for result in [
        Ok(TaskReply::Task(task(1, Some("body")))),
        Ok(TaskReply::Tasks(vec![task(1, None)])),
        Ok(TaskReply::Started(TaskStarted {
            workspace_id: crate::WorkspaceId::from_u64(1),
            tab_id: crate::TabId::from_u64(2),
            pane_id: crate::PaneId::from_u64(3),
        })),
        Ok(TaskReply::Done),
        Err(Failure::new(kind::TASK_STARTING, "busy").with_detail("step", "workspace")),
        Err(Failure::new(
            kind::TASK_NOT_FOUND,
            "no Task 4 on this Device",
        )),
    ] {
        let message = ServerMessage::Task {
            request_id: 7,
            result,
        };
        let wire = super::ServerMessage::try_from(&message).unwrap();
        assert_eq!(ServerMessage::try_from(wire).unwrap(), message);
    }
}

/// A Start naming an agent this build does not know is a request it cannot answer,
/// not a malformed one (ADR 0028).
#[test]
fn a_start_with_an_unknown_agent_is_an_unknown_request() {
    let message = super::ClientMessage {
        message: Some(client_message::Message::Task(TaskRequest {
            server_id: 1,
            request_id: 1,
            command: Some(super::TaskCommand {
                command: Some(task_command::Command::Start(TaskStart {
                    task: vec![1; 16],
                    place: None,
                    agent: 99,
                    setup: 0,
                    setup_command: None,
                    chat: false,
                })),
            }),
        })),
    };
    assert_eq!(
        ClientMessage::try_from(message).unwrap(),
        ClientMessage::Unknown
    );
}

#[test]
fn a_submitted_draft_round_trips() {
    let command = crate::TerminalCommand::Submit("echo one\necho two".into());
    let wire = super::TerminalCommand::from(&command);
    assert_eq!(crate::TerminalCommand::try_from(wire).unwrap(), command);
}

#[test]
fn file_mutations_and_their_replies_round_trip() {
    use crate::{FileKind, FileMutation, FileMutationResult, WorkspaceId};
    let mutations = [
        FileMutation::Write {
            path: "plan.md".into(),
            text: "one\r\n".into(),
            base: Some(0),
        },
        FileMutation::Write {
            path: "plan.md".into(),
            text: String::new(),
            base: None,
        },
        FileMutation::Create {
            path: "docs".into(),
            kind: FileKind::Directory,
        },
        FileMutation::Rename {
            from: "a.txt".into(),
            to: "A.txt".into(),
        },
        FileMutation::Delete {
            path: "build".into(),
        },
    ];
    for mutation in mutations {
        let message = ClientMessage::Workspace {
            server_id: crate::protocol::ServerId(1),
            session_id: crate::protocol::SessionId(2),
            request_id: 3,
            workspace_id: WorkspaceId::from_u64(4),
            request: WorkspaceRequest::MutateFile { mutation },
        };
        let encoded = super::ClientMessage::try_from(&message).unwrap();
        assert_eq!(ClientMessage::try_from(encoded).unwrap(), message);
    }
    // A version of zero is a version, not its absence.
    for result in [
        FileMutationResult::Done { version: Some(0) },
        FileMutationResult::Done { version: None },
        FileMutationResult::Conflict,
        FileMutationResult::Invalid("already exists".into()),
        FileMutationResult::Failed("disk full".into()),
    ] {
        let message = ServerMessage::FileMutated {
            request_id: 3,
            workspace_id: WorkspaceId::from_u64(4),
            result,
        };
        let encoded = super::ServerMessage::try_from(&message).unwrap();
        assert_eq!(ServerMessage::try_from(encoded).unwrap(), message);
    }
    let text = crate::FileContent::Text {
        text: "x".into(),
        version: Some(0),
        lossy: false,
    };
    assert_eq!(
        crate::FileContent::try_from(super::FileContent::from(&text)).unwrap(),
        text
    );
}

#[test]
fn the_largest_legal_write_fits_one_frame() {
    // Three-byte characters up to the limit, under a long path.
    let text = "€".repeat(crate::MAX_FILE_BYTES as usize / 3);
    let message = ClientMessage::Workspace {
        server_id: crate::protocol::ServerId(u64::MAX),
        session_id: crate::protocol::SessionId(u64::MAX),
        request_id: u64::MAX,
        workspace_id: crate::WorkspaceId::from_u64(u64::MAX),
        request: WorkspaceRequest::MutateFile {
            mutation: crate::FileMutation::Write {
                path: "a/".repeat(2000).into(),
                text,
                base: Some(u64::MAX),
            },
        },
    };
    assert!(crate::protocol::encode_frame(&message, message.frame_limit()).is_ok());
}

#[test]
fn a_refresh_and_a_full_context_diff_round_trip() {
    for message in [
        ClientMessage::RefreshWorkspace {
            server_id: crate::protocol::ServerId(1),
            session_id: crate::protocol::SessionId(2),
            workspace_id: crate::WorkspaceId::from_u64(3),
        },
        ClientMessage::Workspace {
            server_id: crate::protocol::ServerId(1),
            session_id: crate::protocol::SessionId(2),
            request_id: 4,
            workspace_id: crate::WorkspaceId::from_u64(3),
            request: WorkspaceRequest::GitDiff {
                path: "src/lib.rs".into(),
                against: crate::protocol::DiffBase::MergeBase,
                full_context: true,
                commit: Some("8f3c".into()),
            },
        },
        ClientMessage::Workspace {
            server_id: crate::protocol::ServerId(1),
            session_id: crate::protocol::SessionId(2),
            request_id: 7,
            workspace_id: crate::WorkspaceId::from_u64(3),
            request: WorkspaceRequest::GitOldFile {
                path: "src/lib.rs".into(),
                against: crate::protocol::DiffBase::MergeBase,
            },
        },
        ClientMessage::Workspace {
            server_id: crate::protocol::ServerId(1),
            session_id: crate::protocol::SessionId(2),
            request_id: 5,
            workspace_id: crate::WorkspaceId::from_u64(3),
            request: WorkspaceRequest::GitLog {
                from: vec!["8f3c".into(), "77aa".into()],
                start: crate::LogStart::All,
                filter: crate::LogFilter {
                    text: Some("parser 8f3c1d2".into()),
                    author: Some("ada@example.com".into()),
                    since: Some(1_700_000_000),
                    until: Some(-1),
                },
                skip: 100,
                limit: 100,
                repository: "api".into(),
            },
        },
        ClientMessage::Workspace {
            server_id: crate::protocol::ServerId(1),
            session_id: crate::protocol::SessionId(2),
            request_id: 5,
            workspace_id: crate::WorkspaceId::from_u64(3),
            request: WorkspaceRequest::GitLog {
                from: Vec::new(),
                start: crate::LogStart::Ref("refs/remotes/origin/main".into()),
                filter: crate::LogFilter::default(),
                skip: 0,
                limit: 100,
                repository: "".into(),
            },
        },
        ClientMessage::Workspace {
            server_id: crate::protocol::ServerId(1),
            session_id: crate::protocol::SessionId(2),
            request_id: 5,
            workspace_id: crate::WorkspaceId::from_u64(3),
            request: WorkspaceRequest::GitLog {
                from: Vec::new(),
                start: crate::LogStart::Head,
                filter: crate::LogFilter::default(),
                skip: 0,
                limit: 100,
                repository: "".into(),
            },
        },
        ClientMessage::Workspace {
            server_id: crate::protocol::ServerId(1),
            session_id: crate::protocol::SessionId(2),
            request_id: 11,
            workspace_id: crate::WorkspaceId::from_u64(3),
            request: WorkspaceRequest::WorktreeSetupStatus,
        },
        ClientMessage::Workspace {
            server_id: crate::protocol::ServerId(1),
            session_id: crate::protocol::SessionId(2),
            request_id: 12,
            workspace_id: crate::WorkspaceId::from_u64(3),
            request: WorkspaceRequest::RepositorySettings,
        },
        ClientMessage::Workspace {
            server_id: crate::protocol::ServerId(1),
            session_id: crate::protocol::SessionId(2),
            request_id: 13,
            workspace_id: crate::WorkspaceId::from_u64(3),
            request: WorkspaceRequest::SaveRepositorySettings {
                setup: Some("pnpm install".into()),
                teardown: None,
                include: Some(".env\n".into()),
            },
        },
        ClientMessage::Workspace {
            server_id: crate::protocol::ServerId(1),
            session_id: crate::protocol::SessionId(2),
            request_id: 13,
            workspace_id: crate::WorkspaceId::from_u64(3),
            request: WorkspaceRequest::SaveRunConfigurations {
                configurations: vec![crate::RunConfiguration {
                    name: "web".into(),
                    command: "pnpm dev".into(),
                    parallel: true,
                }],
                renamed: vec![("dev".into(), "web".into())],
            },
        },
        ClientMessage::Workspace {
            server_id: crate::protocol::ServerId(1),
            session_id: crate::protocol::SessionId(2),
            request_id: 14,
            workspace_id: crate::WorkspaceId::from_u64(3),
            request: WorkspaceRequest::WorktreeRemoval,
        },
        ClientMessage::Layout {
            server_id: crate::protocol::ServerId(1),
            session_id: crate::protocol::SessionId(2),
            request_id: 15,
            command: crate::protocol::LayoutCommand::RemoveWorktree {
                workspace_id: crate::WorkspaceId::from_u64(3),
                force: true,
                delete_branch: true,
                teardown: crate::protocol::WorktreeTeardown::Skip,
            },
        },
        ClientMessage::Layout {
            server_id: crate::protocol::ServerId(1),
            session_id: crate::protocol::SessionId(2),
            request_id: 16,
            command: crate::protocol::LayoutCommand::RemoveWorktree {
                workspace_id: crate::WorkspaceId::from_u64(3),
                force: false,
                delete_branch: false,
                teardown: crate::protocol::WorktreeTeardown::IfApproved,
            },
        },
        ClientMessage::Layout {
            server_id: crate::protocol::ServerId(1),
            session_id: crate::protocol::SessionId(2),
            request_id: 17,
            command: crate::protocol::LayoutCommand::RemoveWorktree {
                workspace_id: crate::WorkspaceId::from_u64(3),
                force: false,
                delete_branch: false,
                teardown: crate::protocol::WorktreeTeardown::Run(Some(
                    "docker compose down".into(),
                )),
            },
        },
        ClientMessage::Layout {
            server_id: crate::protocol::ServerId(1),
            session_id: crate::protocol::SessionId(2),
            request_id: 13,
            command: crate::protocol::LayoutCommand::RunCommand {
                workspace_id: crate::WorkspaceId::from_u64(3),
                name: "dev".into(),
                command: "pnpm dev".into(),
                approve: true,
                restart: true,
            },
        },
        ClientMessage::Workspace {
            server_id: crate::protocol::ServerId(1),
            session_id: crate::protocol::SessionId(2),
            request_id: 10,
            workspace_id: crate::WorkspaceId::from_u64(3),
            request: WorkspaceRequest::GitBranches {
                fetch: true,
                start: Some("upstream/main".into()),
            },
        },
        ClientMessage::Workspace {
            server_id: crate::protocol::ServerId(1),
            session_id: crate::protocol::SessionId(2),
            request_id: 9,
            workspace_id: crate::WorkspaceId::from_u64(3),
            request: WorkspaceRequest::GitCommitBranches {
                commit: "8f3c".into(),
                repository: "api".into(),
            },
        },
        ClientMessage::Workspace {
            server_id: crate::protocol::ServerId(1),
            session_id: crate::protocol::SessionId(2),
            request_id: 6,
            workspace_id: crate::WorkspaceId::from_u64(3),
            request: WorkspaceRequest::GitCommit {
                commit: "8f3c".into(),
                repository: "api".into(),
            },
        },
    ] {
        let encoded = super::ClientMessage::try_from(&message).unwrap();
        assert_eq!(ClientMessage::try_from(encoded).unwrap(), message);
    }
}

#[test]
fn repositories_under_the_root_ride_beside_the_fields_an_older_peer_reads() {
    use crate::protocol::{RepositoryGitSnapshot, WorkspaceGitSnapshot};
    let repository = |directory: &str, branch: &str| RepositoryGitSnapshot {
        directory: directory.into(),
        branch: Some(branch.into()),
        linked_worktree: false,
        upstream: Some(crate::GitUpstream {
            ahead: 1,
            behind: 0,
        }),
        changes: crate::GitChanges {
            entries: vec![crate::GitChangeEntry {
                path: relative_path::RelativePath::new(directory).join("lib.rs"),
                old_path: None,
                status: crate::GitChangeStatus::Modified,
                stat: None,
            }],
            truncated: false,
        },
        base: None,
        head: Some(crate::protocol::GitHead {
            commit: Some("8f3c".into()),
        }),
    };
    let workspace_git = |repositories| {
        BootstrapRecord::WorkspaceGit(WorkspaceGitSnapshot {
            workspace_id: crate::WorkspaceId::from_u64(3),
            repositories,
        })
    };
    let wire = |record: &BootstrapRecord| {
        let encoded = super::BootstrapRecord::try_from(record).unwrap();
        let Some(bootstrap_record::Record::WorkspaceGit(git)) = encoded.record else {
            panic!("a Git record");
        };
        git
    };
    let decoded = |git: super::WorkspaceGitSnapshot| {
        decode_bootstrap_record(super::BootstrapRecord {
            record: Some(bootstrap_record::Record::WorkspaceGit(git)),
        })
    };

    let several = workspace_git(vec![repository("api", "main"), repository("web", "login")]);
    let git = wire(&several);
    // A 0.2 peer reads these: no branch, no Git History, and the `changes` it requires, empty.
    assert_eq!(git.branch, None);
    assert_eq!(git.head, None);
    assert_eq!(git.changes, Some(Default::default()));
    assert_eq!(git.repositories.len(), 2);
    assert_eq!(decoded(git).unwrap(), Some(several));

    // The Root's own repository rides the old fields alone, as an older Server sends it.
    let own = workspace_git(vec![repository("", "main")]);
    let git = wire(&own);
    assert_eq!(git.branch.as_deref(), Some("main"));
    assert!(git.repositories.is_empty());
    assert_eq!(decoded(git).unwrap(), Some(own));

    // Beside the ones under the Root, which a 0.2 peer leaves unread.
    let nested = workspace_git(vec![repository("", "main"), repository("sub", "login")]);
    let git = wire(&nested);
    assert_eq!(git.branch.as_deref(), Some("main"));
    assert_eq!(git.changes.as_ref().unwrap().entries.len(), 1);
    assert_eq!(git.repositories.len(), 1);
    assert_eq!(decoded(git).unwrap(), Some(nested));

    // A repository is one directory right under the Root.
    for directory in ["api/src", "..", ""] {
        let mut git = wire(&workspace_git(vec![repository("api", "main")]));
        git.repositories[0].directory = directory.into();
        assert!(decoded(git).is_err(), "{directory:?}");
    }
}

#[test]
fn git_log_replies_round_trip() {
    let changes = crate::GitChanges {
        entries: vec![crate::GitChangeEntry {
            path: "src/new.rs".into(),
            old_path: Some("src/old.rs".into()),
            status: crate::GitChangeStatus::Renamed,
            stat: Some(crate::GitDiffStat {
                added: 2,
                deleted: 1,
            }),
        }],
        truncated: false,
    };
    for message in [
        crate::protocol::ServerMessage::GitLog {
            request_id: 5,
            workspace_id: crate::WorkspaceId::from_u64(3),
            result: Ok(crate::GitLog {
                from: vec!["8f3c".into()],
                commits: vec![crate::CommitSummary {
                    id: "8f3c".into(),
                    subject: "Fix the parser".into(),
                    author: "Ada".into(),
                    time: 1_700_000_000,
                    parents: vec!["1a2b".into(), "3c4d".into()],
                    author_email: "ada@example.com".into(),
                    committer_differs: true,
                }],
                more: true,
                refs: vec![crate::GitRef {
                    name: "refs/heads/main".into(),
                    commit: "8f3c".into(),
                }],
                user_email: Some("ada@example.com".into()),
            }),
        },
        crate::protocol::ServerMessage::WorktreeReady {
            workspace_id: crate::WorkspaceId::from_u64(3),
            copy_failures: vec![".env: permission denied".into()],
        },
        crate::protocol::ServerMessage::WorktreeSetupStatus {
            request_id: 11,
            workspace_id: crate::WorkspaceId::from_u64(3),
            status: Some("failed with exit code 1".into()),
        },
        crate::protocol::ServerMessage::Notice {
            message: "The archived Task's worktree stays".into(),
        },
        crate::protocol::ServerMessage::WorktreeRemoval {
            request_id: 14,
            workspace_id: crate::WorkspaceId::from_u64(3),
            result: Ok(crate::protocol::RemovalPreview {
                root_directory: "/src/api.worktrees/fix".into(),
                branch: Some("worktree/fix".into()),
                unmerged: Some(2),
                changes: vec!["src/lib.rs".into()],
                change_count: 1,
                teardown: Some("docker compose down".into()),
                teardown_approved: false,
            }),
        },
        crate::protocol::ServerMessage::RepositorySettings {
            request_id: 12,
            workspace_id: crate::WorkspaceId::from_u64(3),
            result: Ok(crate::protocol::RepositorySettings {
                repository: "/src/api".into(),
                setup: Some("pnpm install".into()),
                teardown: None,
                include: Some(".env\n".into()),
                run: vec![crate::protocol::RunEntry {
                    name: "dev".into(),
                    command: "pnpm dev".into(),
                    parallel: true,
                    runs: "pnpm dev:win".into(),
                    approved: false,
                }],
                windows_overrides: true,
                setup_approved: false,
                worktree_location: "/src/api.worktrees".into(),
                runs_setup: Some("pnpm install --frozen-lockfile".into()),
            }),
        },
        crate::protocol::ServerMessage::GitBranches {
            request_id: 10,
            workspace_id: crate::WorkspaceId::from_u64(3),
            result: Ok(crate::GitBranches {
                local: vec!["main".into()],
                remote: vec!["origin/main".into()],
                worktrees: vec![crate::LinkedWorktree {
                    root: "/src/api.worktrees/fix".into(),
                    branch: Some("worktree/fix".into()),
                }],
                fetch_error: Some("git fetch origin failed: offline".into()),
            }),
        },
        crate::protocol::ServerMessage::GitBranches {
            request_id: 11,
            workspace_id: crate::WorkspaceId::from_u64(3),
            result: Err("not a repository".into()),
        },
        crate::protocol::ServerMessage::GitCommitBranches {
            request_id: 9,
            workspace_id: crate::WorkspaceId::from_u64(3),
            commit: "8f3c".into(),
            result: Ok(vec![
                "refs/heads/main".into(),
                "refs/remotes/origin/main".into(),
            ]),
        },
        crate::protocol::ServerMessage::GitCommit {
            request_id: 6,
            workspace_id: crate::WorkspaceId::from_u64(3),
            commit: "8f3c".into(),
            result: Ok(crate::CommitDetails {
                id: "8f3c".into(),
                parents: vec!["1a2b".into()],
                author: "Ada".into(),
                time: 1_700_000_000,
                message: "Fix the parser\n\nIt dropped the last token.\n".into(),
                changes,
                author_email: "ada@example.com".into(),
                committer: Some(crate::CommitPerson {
                    name: "Grace".into(),
                    email: "grace@example.com".into(),
                    time: 1_700_000_100,
                }),
            }),
        },
        crate::protocol::ServerMessage::GitCommit {
            request_id: 7,
            workspace_id: crate::WorkspaceId::from_u64(3),
            commit: "dead".into(),
            result: Err("not a commit".into()),
        },
    ] {
        let encoded = super::ServerMessage::try_from(&message).unwrap();
        assert_eq!(
            crate::protocol::ServerMessage::try_from(encoded).unwrap(),
            message
        );
    }
}

#[test]
fn old_file_replies_round_trip() {
    for result in [
        Ok(crate::OldFile::Text("one\r\ntwo\r\n".into())),
        Ok(crate::OldFile::Text(String::new())),
        Ok(crate::OldFile::Added),
        Ok(crate::OldFile::None),
        Err("the Workspace has no base branch".into()),
    ] {
        let message = ServerMessage::GitOldFile {
            request_id: 8,
            workspace_id: crate::WorkspaceId::from_u64(3),
            path: "src/lib.rs".into(),
            result,
        };
        let encoded = super::ServerMessage::try_from(&message).unwrap();
        assert_eq!(ServerMessage::try_from(encoded).unwrap(), message);
    }
}

/// ADR 0051: every cell column round-trips: widths, underline styles, the other style
/// bits, the soft wrap, and default, indexed and RGB colours in all three colour columns.
#[test]
fn the_cell_columns_round_trip() {
    use crate::{
        CELL_FAINT, CELL_OVERLINE, CELL_SPACER_HEAD, CELL_SPACER_TAIL, CELL_UNDERLINE_CURLY,
        CELL_UNDERLINE_DASHED, CELL_WIDE, CELL_WRAPPED, TerminalCell, TerminalColor, TerminalSize,
    };
    let rgb = TerminalColor::Rgb {
        red: 1,
        green: 2,
        blue: 3,
    };
    let cell = |text: &str, flags, underline_color| TerminalCell {
        text: text.into(),
        foreground: TerminalColor::Indexed(196),
        background: rgb,
        underline_color,
        flags,
        hyperlink: None,
    };
    let view = TerminalView {
        revision: 7,
        size: TerminalSize::new(1, 4),
        display_offset: 0,
        history_rows: 0,
        search: Default::default(),
        mouse_tracking: TerminalMouseTracking::None,
        cells: vec![
            cell("中", CELL_WIDE | CELL_UNDERLINE_CURLY, rgb),
            cell("", CELL_SPACER_TAIL, TerminalColor::Default),
            cell(
                "a",
                CELL_FAINT | CELL_OVERLINE | CELL_UNDERLINE_DASHED,
                TerminalColor::Indexed(4),
            ),
            cell("", CELL_SPACER_HEAD | CELL_WRAPPED, TerminalColor::Default),
        ],
        cursor: None,
        selection: None,
        images: Vec::new(),
    };
    let encoded = super::TerminalView::from(&view);
    assert_eq!(TerminalView::try_from(encoded).unwrap(), view);
}

/// A progress state from a newer peer reads as indeterminate (ADR 0054).
#[test]
fn an_unknown_progress_state_reads_as_indeterminate() {
    let event = super::SessionEvent {
        event: Some(session_event::Event::TerminalProgressChanged(
            super::TerminalProgressChanged {
                pane_id: 3,
                progress: Some(super::TerminalProgress {
                    state: 99,
                    percent: Some(40),
                }),
            },
        )),
    };
    let SessionEvent::TerminalProgressChanged {
        progress: Some(progress),
        ..
    } = SessionEvent::try_from(event).unwrap()
    else {
        unreachable!()
    };
    assert_eq!(progress.state, crate::TerminalProgressState::Indeterminate);
    assert_eq!(progress.percent, Some(40));
}

mod streams {
    use crate::WorkspaceId;
    use crate::protocol::{
        ClientHandshake, Hello, MAX_STREAM_FRAME_SIZE, StreamClientMessage, StreamError,
        StreamFile, StreamMessage, StreamServerMessage, StreamTarget, encode_frame,
        read_message_with_limit,
    };
    use prost::Message as _;

    fn round_trip<M: crate::protocol::WireMessage + PartialEq + std::fmt::Debug>(message: &M) -> M {
        let frame = encode_frame(message, MAX_STREAM_FRAME_SIZE).unwrap();
        read_message_with_limit(&mut frame.as_slice(), MAX_STREAM_FRAME_SIZE)
            .unwrap()
            .0
    }

    fn file() -> StreamFile {
        StreamFile {
            workspace: WorkspaceId::from_u64(7),
            path: "src/main.rs".into(),
        }
    }

    #[test]
    fn every_stream_message_survives_a_round_trip_in_its_direction() {
        let client = [
            StreamMessage::Open {
                stream: 1,
                target: StreamTarget::Forward { port: 5173 },
            },
            StreamMessage::Open {
                stream: 2,
                target: StreamTarget::Download(file()),
            },
            StreamMessage::Open {
                stream: 3,
                target: StreamTarget::Upload {
                    file: file(),
                    replace: true,
                },
            },
            StreamMessage::Open {
                stream: 4,
                target: StreamTarget::Drop {
                    workspace: WorkspaceId::from_u64(7),
                    name: "Screenshot 1.png".into(),
                },
            },
            StreamMessage::Data {
                stream: 1,
                data: vec![1, 2, 3],
            },
            StreamMessage::Credit {
                stream: 1,
                max_offset: 1 << 21,
            },
            StreamMessage::Finish { stream: 1 },
            StreamMessage::Reset {
                stream: 2,
                error: StreamError::Cancelled,
                detail: "by hand".into(),
            },
            StreamMessage::Ping,
            StreamMessage::Close,
        ];
        for message in client {
            let message = StreamClientMessage(message);
            assert_eq!(round_trip(&message), message);
        }
        let server = [
            StreamMessage::Opened {
                stream: 2,
                size: Some(42),
            },
            StreamMessage::Opened {
                stream: 1,
                size: None,
            },
            StreamMessage::OpenFailed {
                stream: 3,
                error: StreamError::AlreadyExists,
                detail: String::new(),
            },
            StreamMessage::Data {
                stream: 1,
                data: Vec::new(),
            },
            StreamMessage::Pong,
            StreamMessage::Close,
        ];
        for message in server {
            let message = StreamServerMessage(message);
            assert_eq!(round_trip(&message), message);
        }
    }

    #[test]
    fn a_member_of_the_other_direction_is_refused_when_encoded() {
        let opened = StreamClientMessage(StreamMessage::Opened {
            stream: 1,
            size: None,
        });
        assert!(encode_frame(&opened, MAX_STREAM_FRAME_SIZE).is_err());
        let open = StreamServerMessage(StreamMessage::Open {
            stream: 1,
            target: StreamTarget::Forward { port: 1 },
        });
        assert!(encode_frame(&open, MAX_STREAM_FRAME_SIZE).is_err());
    }

    #[test]
    fn unknown_input_is_kept_apart_rather_than_refused() {
        // An unset top-level member is one a newer peer added.
        let decoded =
            StreamClientMessage::try_from(super::super::StreamClientMessage { message: None })
                .unwrap();
        assert_eq!(decoded.0, StreamMessage::Unknown);
        let decoded =
            StreamServerMessage::try_from(super::super::StreamServerMessage { message: None })
                .unwrap();
        assert_eq!(decoded.0, StreamMessage::Unknown);
        // An `Open` whose target this build does not know is answered, not dropped.
        let open = super::super::StreamClientMessage {
            message: Some(super::super::stream_client_message::Message::Open(
                super::super::StreamOpen {
                    stream: 4,
                    target: None,
                },
            )),
        };
        assert_eq!(
            StreamClientMessage::try_from(open).unwrap().0,
            StreamMessage::Open {
                stream: 4,
                target: StreamTarget::Unknown,
            }
        );
        // An error code from a newer peer reads as `Other`.
        let reset = super::super::StreamServerMessage {
            message: Some(super::super::stream_server_message::Message::Reset(
                super::super::StreamReset {
                    stream: 1,
                    error: 999,
                    detail: String::new(),
                },
            )),
        };
        let StreamMessage::Reset { error, .. } = StreamServerMessage::try_from(reset).unwrap().0
        else {
            panic!("a reset decodes as one");
        };
        assert_eq!(error, StreamError::Other);
    }

    #[test]
    fn the_streams_handshake_round_trips_and_an_unknown_kind_stays_unknown() {
        let handshake = ClientHandshake::Streams(Hello::new("gui"));
        let frame = encode_frame(&handshake, MAX_STREAM_FRAME_SIZE).unwrap();
        let decoded: ClientHandshake = read_message_with_limit(&mut frame.as_slice(), 1024)
            .unwrap()
            .0;
        assert_eq!(decoded, handshake);
        // What a Server from before this kind sees: an unset `oneof`, which it refuses.
        let empty = super::super::ClientHandshake { kind: None }.encode_to_vec();
        assert_eq!(
            ClientHandshake::try_from(
                super::super::ClientHandshake::decode(empty.as_slice()).unwrap()
            ),
            Err(super::WireError::Unknown)
        );
    }
}

/// A viewer Pane says it is none of a terminal, so a build that does not know its kind
/// shows an Unsupported Pane, never a shell; one viewer of each kind per Workspace
/// (ADR 0078).
#[test]
fn a_viewer_pane_of_a_newer_kind_is_unsupported_and_never_a_terminal() {
    let mut session = crate::Session::new();
    let workspace_id = session.create_workspace(std::env::temp_dir()).unwrap();
    let terminal = session.workspaces()[0].tabs()[0].panes()[0].id();
    let (_, diff) = session
        .show_viewer(
            workspace_id,
            crate::Viewer::Diff {
                path: "src/lib.rs".into(),
            },
        )
        .unwrap();
    assert!(session.move_pane(diff, terminal, crate::PaneDirection::Right));
    let (_, graph) = session
        .show_viewer(workspace_id, crate::Viewer::GitGraph)
        .unwrap();
    let encoded = super::SessionSnapshot::try_from(&session.snapshot()).unwrap();
    let panes = |snapshot: &super::SessionSnapshot, tab: usize| {
        snapshot.workspaces[0].tabs[tab]
            .layout
            .as_ref()
            .unwrap()
            .panes
            .clone()
    };
    let first = panes(&encoded, 0);
    assert!(!first[0].viewer && first[0].cwd.is_some(), "a terminal");
    assert!(first[1].viewer && first[1].cwd.is_none(), "a viewer");
    let restored = crate::Session::restore(encoded.clone().try_into().unwrap()).unwrap();
    assert_eq!(
        restored.pane(graph).unwrap().viewer(),
        Some(&crate::Viewer::GitGraph)
    );

    // A Chat (ADR 0115) says `viewer`, so a build without one starts no shell for it.
    let mut chats = crate::Session::restore(encoded.clone().try_into().unwrap()).unwrap();
    let content = crate::ChatContent {
        session_id: Some("0198f0c0-1".into()),
        title: Some("fix it".into()),
        mode: Some("plan".into()),
        model: Some("opus".into()),
        effort: Some("high".into()),
        speed: Some("fast".into()),
        ultracode: Some(true),
        fork_of: Some(crate::ForkPoint {
            session_id: "0198f0c0-0".into(),
            until: crate::chat::Until {
                last: crate::chat::TurnId::new("turn-1"),
                next: Some(crate::chat::TurnId::new("turn-2")),
            },
        }),
        ..crate::ChatContent::new(crate::AgentKind::Claude, "/work/a".into())
    };
    let terminal = chats.workspaces()[0].tabs()[0].panes()[0].id();
    assert!(!chats.set_pane_content(diff, crate::PaneContent::Chat(content.clone())));
    let bad = crate::ChatContent {
        session_id: Some("--resume".into()),
        ..content.clone()
    };
    assert!(!chats.set_pane_content(terminal, crate::PaneContent::Chat(bad)));
    assert!(chats.set_pane_content(terminal, crate::PaneContent::Chat(content.clone())));
    let wire = super::SessionSnapshot::try_from(&chats.snapshot()).unwrap();
    assert!(panes(&wire, 0)[0].viewer);
    let mut chats = crate::Session::restore(wire.try_into().unwrap()).unwrap();
    assert_eq!(chats.pane(terminal).unwrap().chat(), Some(&content));
    assert_eq!(chats.drop_unsupported_panes(), 0);

    // A kind added after this build: kept where it is, and dropped by a Server.
    let mut newer = encoded.clone();
    let layout = newer.workspaces[0].tabs[0].layout.as_mut().unwrap();
    layout.panes[1].kind = None;
    let mut restored = crate::Session::restore(newer.try_into().unwrap()).unwrap();
    let unsupported = restored.pane(diff).unwrap();
    assert_eq!(unsupported.content(), &crate::PaneContent::Unsupported);
    assert_eq!(unsupported.cwd(), None);
    let again = super::SessionSnapshot::try_from(&restored.snapshot()).unwrap();
    let pane = &panes(&again, 0)[1];
    assert!(pane.viewer && pane.kind.is_none());
    assert_eq!(restored.drop_unsupported_panes(), 1);
    assert_eq!(restored.workspaces()[0].tabs()[0].panes().len(), 1);

    // Two Diff Panes in one Workspace, or one that leaves the root, are refused.
    let mut two = encoded.clone();
    let mut second = panes(&encoded, 0)[1].clone();
    second.id = 999_999;
    let tab = two.workspaces[0].tabs[1].layout.as_mut().unwrap();
    tab.panes.push(second);
    tab.layout = Some(super::LayoutSnapshot {
        root: 0,
        nodes: vec![
            super::LayoutNodeSnapshot {
                node: Some(layout_node_snapshot::Node::Split(
                    super::LayoutSplitSnapshot {
                        direction: super::SplitDirection::Horizontal as i32,
                        ratio: 0.5,
                        first: 1,
                        second: 2,
                    },
                )),
            },
            super::LayoutNodeSnapshot {
                node: Some(layout_node_snapshot::Node::Pane(graph.as_u64())),
            },
            super::LayoutNodeSnapshot {
                node: Some(layout_node_snapshot::Node::Pane(999_999)),
            },
        ],
    });
    assert!(crate::Session::restore(two.try_into().unwrap()).is_err());
    let mut escaping = encoded;
    let layout = escaping.workspaces[0].tabs[0].layout.as_mut().unwrap();
    layout.panes[1].kind = Some(pane_snapshot::Kind::Diff(super::ViewerPath {
        path: "../secret".into(),
    }));
    assert!(
        crate::SessionSnapshot::try_from(escaping)
            .map_or(true, |snapshot| crate::Session::restore(snapshot).is_err())
    );
}

/// The layout commands ADR 0078 adds round-trip, and `ShowViewer`'s answer names its Pane.
#[test]
fn viewer_and_cross_tab_layout_commands_round_trip() {
    use crate::protocol::{LayoutCommand, LayoutResult};
    let workspace_id = crate::WorkspaceId::from_u64(3);
    for command in [
        LayoutCommand::ShowViewer {
            workspace_id,
            viewer: crate::Viewer::Diff {
                path: "src/lib.rs".into(),
            },
        },
        LayoutCommand::ShowViewer {
            workspace_id,
            viewer: crate::Viewer::File {
                path: "README.md".into(),
            },
        },
        LayoutCommand::ShowViewer {
            workspace_id,
            viewer: crate::Viewer::GitGraph,
        },
        LayoutCommand::MoveTabInto {
            tab_id: crate::TabId::from_u64(4),
            target_pane_id: crate::PaneId::from_u64(5),
            side: crate::PaneDirection::Left,
        },
        LayoutCommand::MovePaneToNewTab {
            pane_id: crate::PaneId::from_u64(6),
        },
        LayoutCommand::MoveTabBeside {
            tab_id: crate::TabId::from_u64(7),
            other_tab_id: crate::TabId::from_u64(8),
            side: crate::PaneDirection::Right,
        },
        // ADR 0103's pins, and a move that pins on the way.
        LayoutCommand::PinWorkspace {
            workspace_id,
            pinned: true,
        },
        LayoutCommand::PinPane {
            pane_id: crate::PaneId::from_u64(11),
            pinned: false,
        },
        LayoutCommand::RenamePane {
            pane_id: crate::PaneId::from_u64(12),
            name: "review".into(),
        },
        LayoutCommand::MoveWorkspace {
            workspace_id,
            target_index: 2,
            pinned: Some(true),
        },
        LayoutCommand::MoveWorkspace {
            workspace_id,
            target_index: 0,
            pinned: None,
        },
    ] {
        let encoded = super::LayoutCommand::try_from(&command).unwrap();
        assert_eq!(LayoutCommand::try_from(encoded).unwrap(), command);
    }
    let shown = LayoutResult::ViewerShown {
        tab_id: crate::TabId::from_u64(9),
        pane_id: crate::PaneId::from_u64(10),
    };
    assert_eq!(
        LayoutResult::try_from(super::LayoutResult::from(&shown)).unwrap(),
        shown
    );
}

#[test]
fn a_snapshot_with_a_pinned_workspace_after_others_restores_it_first() {
    let mut session = crate::Session::new();
    let first = session.create_workspace("/first".into()).unwrap();
    let second = session.create_workspace("/second".into()).unwrap();
    // A writer that kept no order: the pinned one comes second on the wire.
    let mut encoded = super::SessionSnapshot::try_from(&session.snapshot()).unwrap();
    encoded.workspaces[1].pinned = true;
    let restored = crate::Session::restore(encoded.try_into().unwrap()).unwrap();
    let order: Vec<_> = restored.workspaces().iter().map(|w| w.id()).collect();
    assert_eq!(order, [second, first], "the pinned come first (ADR 0103)");
}
