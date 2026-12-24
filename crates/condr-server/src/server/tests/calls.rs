use super::*;
use condr_core::protocol::{
    AdminRequest, AgentRequest, AgentWait, Answer, BrowseDirectory, Call, EncodedPayload, Failure,
    FileMutationRequest, FilesRequest, GitOldFileRequest, GitRequest, LayoutApplied, LayoutRequest,
    PathRequest, RefreshWorkspace, Reply, RepositoryRequest, Request, SaveRunConfigurations,
    TaskCreate, TaskList, TaskRequest, TeamRequest, WorkspaceQuery, WorktreeRequest, kind,
};

/// ADR 0104: a Call is answered once, with its method's response or a Failure whose kind
/// says why: an unknown Workspace, a Call naming another Session, a method this Server
/// does not serve.
#[test]
fn a_call_is_answered_once_with_its_response_or_a_failure_of_a_kind() {
    let root = std::env::temp_dir().join(format!(
        "condr-server-calls-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    std::fs::create_dir_all(&root).unwrap();
    run_git(&root, &["init", "-q", "-b", "main"]);
    run_git(&root, &["config", "user.email", "condr@example.com"]);
    run_git(&root, &["config", "user.name", "Condr"]);
    run_git(&root, &["config", "commit.gpgsign", "false"]);
    run_git(&root, &["config", "core.autocrlf", "false"]);
    std::fs::write(root.join("notes.txt"), "one\n").unwrap();
    run_git(&root, &["add", "notes.txt"]);
    run_git(&root, &["commit", "-q", "-m", "notes"]);

    let (handle, endpoint, thread) = start();
    let mut connection = ClientConnection::connect(&endpoint, "calls").unwrap();
    let workspace_id = {
        let mut state = handle.state.lock().unwrap();
        let workspace_id = state.session.create_workspace(root.clone()).unwrap();
        let git = discover_repository(&root).unwrap().unwrap();
        state
            .workspace_git
            .insert(workspace_id, vec![RepositoryGit::discovered(git)]);
        workspace_id
    };
    let request = |workspace_id| GitOldFileRequest {
        workspace_id,
        path: "notes.txt".into(),
        against: DiffBase::Head,
    };
    assert_eq!(
        connection
            .call(GitRequest::GetGitOldFile(request(workspace_id)))
            .unwrap(),
        Answer::GetGitOldFile {
            id: 1,
            request: request(workspace_id),
            outcome: Ok(condr_core::OldFile::Text("one\n".into())),
        }
    );
    let unknown = connection
        .call(GitRequest::GetGitOldFile(request(WorkspaceId::from_u64(
            999,
        ))))
        .unwrap();
    assert_eq!(
        unknown.failure(),
        Some(&Failure::new(
            kind::WORKSPACE_NOT_FOUND,
            "unknown Workspace"
        ))
    );

    let bootstrap = connection.bootstrap().unwrap().clone();
    let mut stream = connection.into_stream();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    condr_core::protocol::write_message(
        &mut stream,
        &ClientMessage::Call(Call {
            id: 3,
            server_id: bootstrap.server_id,
            session_id: SessionId(bootstrap.session_id.0.wrapping_add(1)),
            request: GitRequest::GetGitOldFile(request(workspace_id)).into(),
        }),
    )
    .unwrap();
    assert_eq!(
        read_server(&mut stream),
        ServerMessage::Reply(Reply {
            id: 3,
            outcome: Err(Failure::new(kind::STALE_SESSION, "unknown Session")),
            more: false,
        })
    );

    // `ClientMessage.call` (field 40) with id 4, naming a method from a newer Client.
    let method = b"/condr.v1.NewService/New";
    let mut call = vec![0x08, 4, 0x22, method.len() as u8];
    call.extend(method);
    let mut message = vec![0xc2, 0x02, call.len() as u8];
    message.extend(call);
    let mut frame = vec![message.len() as u8];
    frame.extend(message);
    stream.write_all(&frame).unwrap();
    assert_eq!(
        read_server(&mut stream),
        ServerMessage::Reply(Reply {
            id: 4,
            outcome: Err(Failure::unsupported()),
            more: false,
        })
    );

    handle.stop();
    drop(stream);
    thread.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(root);
}

/// ADR 0104: a Files Call reads a Workspace's file, a write that started from another
/// version fails with `conflict` and leaves the file as it was, and the Root Directory
/// chooser's look at the Server's machine is a Call too.
#[test]
fn a_files_call_reads_a_file_and_a_stale_write_fails_with_a_conflict() {
    let root = std::env::temp_dir().join(format!(
        "condr-server-files-calls-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("notes.txt"), "one\n").unwrap();

    let (handle, endpoint, thread) = start();
    let mut connection = ClientConnection::connect(&endpoint, "files-calls").unwrap();
    let workspace_id = handle
        .state
        .lock()
        .unwrap()
        .session
        .create_workspace(root.clone())
        .unwrap();
    let Answer::ReadFile {
        outcome: Ok(condr_core::FileContent::Text { text, .. }),
        ..
    } = connection
        .call(FilesRequest::ReadFile(PathRequest {
            workspace_id,
            path: "notes.txt".into(),
        }))
        .unwrap()
    else {
        panic!("the file is read");
    };
    assert_eq!(text, "one\n");

    let stale = FileMutationRequest {
        workspace_id,
        mutation: condr_core::FileMutation::Write {
            path: "notes.txt".into(),
            text: "two\n".into(),
            base: Some(condr_core::file_version(b"zero\n")),
        },
    };
    let answer = connection.call(FilesRequest::MutateFile(stale)).unwrap();
    assert!(answer.failure().unwrap().is(kind::CONFLICT));
    assert_eq!(
        std::fs::read_to_string(root.join("notes.txt")).unwrap(),
        "one\n"
    );

    let Answer::BrowseDirectory {
        outcome: Ok(browsed),
        ..
    } = connection
        .call(FilesRequest::BrowseDirectory(BrowseDirectory {
            path: root.clone(),
        }))
        .unwrap()
    else {
        panic!("the directory is browsed");
    };
    assert_eq!(browsed.path, root);

    handle.stop();
    drop(connection);
    thread.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(root);
}

/// ADR 0104: a Workspace's Repository Settings, its worktree's setup and removal, and a
/// refresh are Calls: a run configuration without a command is `invalid`, a Workspace
/// Condr did not make is no removal's, and a setup's status is only ever an answer.
#[test]
fn worktree_and_repository_calls_answer_with_their_response_or_a_failure_of_a_kind() {
    let root = std::env::temp_dir().join(format!(
        "condr-server-worktree-calls-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    std::fs::create_dir_all(&root).unwrap();

    let (handle, endpoint, thread) = start();
    let mut connection = ClientConnection::connect(&endpoint, "worktree-calls").unwrap();
    let workspace_id = handle
        .state
        .lock()
        .unwrap()
        .session
        .create_workspace(root.clone())
        .unwrap();
    let query = WorkspaceQuery { workspace_id };
    let Answer::GetRepositorySettings {
        outcome: Ok(settings),
        ..
    } = connection
        .call(RepositoryRequest::GetRepositorySettings(query))
        .unwrap()
    else {
        panic!("the settings are read");
    };
    assert!(settings.run.is_empty(), "{settings:?}");

    let commandless = SaveRunConfigurations {
        workspace_id,
        configurations: vec![condr_core::RunConfiguration {
            name: "dev".into(),
            command: " ".into(),
            parallel: false,
        }],
        renamed: Vec::new(),
    };
    let answer = connection
        .call(RepositoryRequest::SaveRunConfigurations(commandless))
        .unwrap();
    assert_eq!(
        answer.failure(),
        Some(&Failure::new(
            kind::INVALID,
            "a run configuration needs a name and a command"
        ))
    );
    assert!(!root.join("condr.toml").exists());

    assert!(matches!(
        connection
            .call(WorktreeRequest::GetWorktreeSetupStatus(query))
            .unwrap(),
        Answer::GetWorktreeSetupStatus {
            outcome: Ok(None),
            ..
        }
    ));
    let answer = connection
        .call(WorktreeRequest::PreviewWorktreeRemoval(query))
        .unwrap();
    assert_eq!(
        answer.failure(),
        Some(&Failure::new(
            kind::REJECTED,
            "Condr can only remove worktrees it created"
        ))
    );
    let mut refresh = |workspace_id| {
        let request = FilesRequest::RefreshWorkspace(RefreshWorkspace { workspace_id });
        connection.call(request).unwrap()
    };
    // Put in the Session by hand above, so nothing watches it yet.
    let answer = refresh(workspace_id);
    assert!(answer.failure().unwrap().is(kind::UNAVAILABLE));
    set_workspace_git(&mut handle.state.lock().unwrap(), workspace_id, Vec::new());
    assert_eq!(refresh(workspace_id).failure(), None);
    let answer = refresh(WorkspaceId::from_u64(999));
    assert!(answer.failure().unwrap().is(kind::WORKSPACE_NOT_FOUND));

    handle.stop();
    drop(connection);
    thread.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(root);
}

/// ADR 0104: the Server's own requests are Calls too. A paired Device is denied what only
/// the host may ask, in the words it always had, and a stop is answered before the
/// `ServerStopping` that closes the connection.
#[test]
fn an_admin_call_is_answered_and_a_paired_device_is_denied_a_stop() {
    let config = ServerConfig::ephemeral_tcp("127.0.0.1:0".parse().unwrap()).unwrap();
    let local = config.local_endpoint();
    let server = BoundServer::bind(config).unwrap();
    let tcp = server.endpoint().clone();
    let thread = thread::spawn(move || server.run());

    let mut host = ClientConnection::connect_overview(&local, "admin").unwrap();
    let Answer::GetServerStatus {
        outcome: Ok(status),
        ..
    } = host.call(AdminRequest::GetServerStatus(())).unwrap()
    else {
        panic!("the host is told the Server's status");
    };
    assert_eq!(status.version, condr_core::build_identity());

    let mut paired = ClientConnection::connect_overview(&tcp, "paired").unwrap();
    assert_eq!(
        paired.call(AdminRequest::StopServer(())).unwrap().failure(),
        Some(&Failure::new(
            kind::DENIED,
            "only a local or SSH connection may stop the Server"
        ))
    );
    // Whom this machine reaches, and at which address, is the host's to ask (ADR 0113).
    let path =
        || AdminRequest::GetPeerPath(condr_core::protocol::PeerPathRequest { device: [7; 32] });
    assert_eq!(
        paired.call(path()).unwrap().failure().map(|f| &*f.kind),
        Some(kind::DENIED)
    );
    assert!(matches!(
        host.call(path()).unwrap(),
        Answer::GetPeerPath {
            outcome: Ok(None),
            ..
        }
    ));
    // How busy it is, any Device that works on it may ask, as it may the Server's status.
    let Answer::GetMachineStatus {
        outcome: Ok(machine),
        ..
    } = paired.call(AdminRequest::GetMachineStatus(())).unwrap()
    else {
        panic!("the machine's status is answered");
    };
    assert!(machine.memory.total > 0, "{machine:?}");

    let overview = host.overview().clone();
    let mut stream = host.into_stream();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    condr_core::protocol::write_message(
        &mut stream,
        &ClientMessage::Call(Call {
            id: 9,
            server_id: overview.server_id,
            session_id: overview.session_id,
            request: AdminRequest::StopServer(()).into(),
        }),
    )
    .unwrap();
    assert_eq!(
        read_server(&mut stream),
        ServerMessage::Reply(Reply {
            id: 9,
            outcome: Ok(EncodedPayload::default()),
            more: false,
        })
    );
    assert_eq!(read_server(&mut stream), ServerMessage::ServerStopping);
    assert!(condr_core::protocol::read_message::<_, ServerMessage>(&mut stream).is_err());
    drop(paired);
    thread.join().unwrap().unwrap();
}

/// compat(0.3.3): a 0.3.3 Client's `StopServer` hears `ServerStopping` once, its answer
/// as it always was, and the connection closes.
#[test]
fn a_0_3_3_clients_stop_hears_server_stopping_once() {
    let (_handle, endpoint, thread) = start();
    let (mut stream, welcome) =
        ClientConnection::welcome(endpoint.connect().unwrap(), "flat-stop").unwrap();
    condr_core::protocol::write_message(
        &mut stream,
        &ClientMessage::StopServer {
            server_id: welcome.server_id,
        },
    )
    .unwrap();
    assert_eq!(read_server(&mut stream), ServerMessage::ServerStopping);
    assert!(condr_core::protocol::read_message::<_, ServerMessage>(&mut stream).is_err());
    thread.join().unwrap().unwrap();
}

/// ADR 0104: a Task Call is answered with its method's response, and a refused one with
/// a Failure whose kind is the Task's code (ADR 0068).
#[test]
fn a_task_call_is_answered_with_its_response_or_its_code() {
    let (handle, endpoint, thread) = start();
    let mut connection = ClientConnection::connect_overview(&endpoint, "tasks").unwrap();
    let create = TaskCreate {
        title: "Write it".into(),
        description: "the details".into(),
        repository: None,
    };
    let Answer::CreateTask {
        request,
        outcome: Ok(task),
        ..
    } = connection
        .call(TaskRequest::CreateTask(create.clone()))
        .unwrap()
    else {
        panic!("the Task is created");
    };
    assert_eq!(request, create);
    assert_eq!(task.description.as_deref(), Some("the details"));
    assert_eq!(
        connection
            .call(TaskRequest::ListTasks(TaskList { archived: false }))
            .unwrap(),
        Answer::ListTasks {
            id: 2,
            request: TaskList { archived: false },
            outcome: Ok(vec![task.summary()]),
        }
    );
    let missing = condr_core::TaskId::from_u128(9);
    assert_eq!(
        connection
            .call(TaskRequest::GetTask(missing))
            .unwrap()
            .failure(),
        Some(&Failure::new(
            kind::TASK_NOT_FOUND,
            format!("no Task {missing} on this Device")
        ))
    );
    drop(connection);
    handle.stop();
    thread.join().unwrap().unwrap();
}

/// ADR 0104: a Team Call is answered with its method's response, and a refused one with
/// a Failure whose kind is the Team's code (ADR 0082).
#[test]
fn a_team_call_is_answered_with_its_response_or_its_code() {
    let (handle, endpoint, thread) = start();
    let mut connection = ClientConnection::connect_overview(&endpoint, "teams").unwrap();
    let pair = condr_core::Team {
        id: None,
        name: "pair".into(),
        description: String::new(),
        max_members: 2,
        roles: vec![condr_core::Role {
            name: "lead".into(),
            agent: condr_core::AgentKind::Claude,
            description: String::new(),
            prompt: "You lead.".into(),
            leader: true,
        }],
    };
    let Answer::SetTeam {
        outcome: Ok(kept), ..
    } = connection.call(TeamRequest::SetTeam(pair)).unwrap()
    else {
        panic!("the Team is kept");
    };
    assert!(kept.id.is_some());
    assert_eq!(
        connection.call(TeamRequest::ListTeams(())).unwrap(),
        Answer::ListTeams {
            id: 2,
            request: (),
            outcome: Ok(vec![kept.summary()]),
        }
    );
    assert_eq!(
        connection
            .call(TeamRequest::GetTeam("trio".into()))
            .unwrap()
            .failure(),
        Some(&Failure::new(kind::TEAM_NOT_FOUND, "no Team is named trio"))
    );
    drop(connection);
    handle.stop();
    thread.join().unwrap().unwrap();
}

/// ADR 0104: an Agent Call is answered with its method's response, and a refused one with
/// a Failure whose kind is the Agent's code.
#[test]
fn an_agent_call_is_answered_with_its_response_or_its_code() {
    let (handle, endpoint, thread) = start();
    let mut connection = ClientConnection::connect_overview(&endpoint, "agents").unwrap();
    assert_eq!(
        connection.call(AgentRequest::ListAgents(())).unwrap(),
        Answer::ListAgents {
            id: 1,
            request: (),
            outcome: Ok(Vec::new()),
        }
    );
    let wait = AgentWait {
        target: "nobody".into(),
        until: vec![condr_core::AgentState::Idle],
        timeout_ms: 1_000,
    };
    assert_eq!(
        connection
            .call(AgentRequest::WaitAgent(wait))
            .unwrap()
            .failure(),
        Some(&Failure::new(
            kind::AGENT_NOT_FOUND,
            "no agent named nobody or in that Pane"
        ))
    );
    drop(connection);
    handle.stop();
    thread.join().unwrap().unwrap();
}

/// ADR 0104: a Layout Call is answered after the `LayoutChanged` event its commit
/// published (ADR 0010), a refused one with a Failure, and a Pane's text is a Call whose
/// unknown Pane is `pane_not_found`.
#[test]
fn a_layout_call_is_answered_after_its_event_and_a_pane_is_read_by_a_call() {
    let (handle, endpoint, thread) = start();
    let mut connection = ClientConnection::connect_overview(&endpoint, "layout-calls").unwrap();
    let Ok(LayoutResult::WorkspaceCreated { pane_id, .. }) = connection
        .layout(LayoutCommand::CreateWorkspace {
            root_directory: empty_root(),
            name: None,
        })
        .unwrap()
    else {
        panic!("the Workspace is created");
    };
    assert_eq!(connection.session().unwrap().workspaces().len(), 1);
    assert!(connection.read_pane(pane_id, 5).unwrap().is_ok());
    assert_eq!(
        connection
            .read_pane(PaneId::from_u64(999), 5)
            .unwrap()
            .unwrap_err(),
        Failure::new(kind::PANE_NOT_FOUND, "unknown Pane")
    );
    let refused = connection
        .layout(LayoutCommand::CloseWorkspace {
            workspace_id: WorkspaceId::from_u64(999),
        })
        .unwrap()
        .unwrap_err();
    assert!(refused.is(kind::REJECTED), "{refused:?}");

    let overview = connection.overview().clone();
    let workspace_id = connection.session().unwrap().workspaces()[0].id();
    let mut stream = connection.into_stream();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let rename = LayoutCommand::RenameWorkspace {
        workspace_id,
        name: "renamed".into(),
    };
    condr_core::protocol::write_message(
        &mut stream,
        &ClientMessage::Call(Call {
            id: 9,
            server_id: overview.server_id,
            session_id: overview.session_id,
            request: LayoutRequest::ApplyLayout(rename.clone()).into(),
        }),
    )
    .unwrap();
    let sequence = loop {
        match read_server(&mut stream) {
            ServerMessage::Event {
                sequence,
                event: SessionEvent::LayoutChanged { .. },
                ..
            } => break sequence,
            ServerMessage::Reply(reply) => panic!("the answer came before its event: {reply:?}"),
            _ => {}
        }
    };
    let reply = loop {
        if let ServerMessage::Reply(reply) = read_server(&mut stream) {
            break reply;
        }
    };
    assert_eq!(
        condr_core::protocol::Request::from(LayoutRequest::ApplyLayout(rename.clone()))
            .answer(reply.id, reply.outcome),
        Answer::ApplyLayout {
            id: 9,
            request: rename,
            outcome: Ok(LayoutApplied {
                sequence,
                result: LayoutResult::Changed,
            }),
        }
    );

    handle.stop();
    drop(stream);
    thread.join().unwrap().unwrap();
}

/// ADR 0104, ADR 0082: a Team log watch answers with the Workspace's run whole, then with
/// each change, until its Client cancels it, which its final Reply answers; an unknown or
/// closed Workspace ends it with `workspace_not_found`. A 0.3.3 Client's set still hears
/// `TeamLog`, compat(0.3.3).
#[test]
fn a_team_log_watch_sends_its_run_whole_then_each_change_until_cancelled() {
    let root = std::env::temp_dir().join(format!(
        "condr-server-team-log-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    std::fs::create_dir_all(&root).unwrap();
    let (handle, endpoint, thread) = start();
    let connection = ClientConnection::connect_overview(&endpoint, "team-log").unwrap();
    let (server_id, session_id, workspace, other) = {
        let mut state = handle.state.lock().unwrap();
        let workspace = state.session.create_workspace(root.clone()).unwrap();
        let other = state.session.create_workspace(root.clone()).unwrap();
        (state.server_id, state.session_id, workspace, other)
    };
    let mut stream = connection.into_stream();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let watch_of = |workspace_id| -> Request {
        TeamRequest::WatchTeamLog(WorkspaceQuery { workspace_id }).into()
    };
    let watch = |stream: &mut EndpointStream, id, workspace_id| {
        condr_core::protocol::write_message(
            stream,
            &ClientMessage::Call(Call {
                id,
                server_id,
                session_id,
                request: watch_of(workspace_id),
            }),
        )
        .unwrap();
    };
    let reply = |stream: &mut EndpointStream| loop {
        if let ServerMessage::Reply(reply) = read_server(stream) {
            break reply;
        }
    };
    let update = |reply: Reply, workspace_id| {
        assert!(reply.more, "an update says more follow");
        let Answer::WatchTeamLog {
            outcome: Ok(update),
            ..
        } = watch_of(workspace_id).answer(reply.id, reply.outcome)
        else {
            panic!("an update reads as the watch's");
        };
        update
    };

    watch(&mut stream, 5, workspace);
    let first = update(reply(&mut stream), workspace);
    assert!(first.reset && first.run.is_none() && first.entries.is_empty());

    let run = condr_core::TeamRunId::from_u128(9);
    handle
        .state
        .lock()
        .unwrap()
        .begin_team_run(condr_core::TeamRunRecord {
            id: run,
            team: condr_core::Team {
                id: Some(condr_core::TeamId::from_u128(1)),
                name: "pair".into(),
                description: String::new(),
                max_members: 2,
                roles: Vec::new(),
            },
            workspace,
            task: None,
            requester: None,
            members: Vec::new(),
            log: Vec::new(),
            ended: false,
            numbers: Default::default(),
            requester_queue: Vec::new(),
            tabs: Vec::new(),
        });
    let started = update(reply(&mut stream), workspace);
    assert!(started.reset);
    assert_eq!(started.run.map(|status| status.id), Some(run));

    watch(&mut stream, 6, WorkspaceId::from_u64(999));
    let unknown = reply(&mut stream);
    assert_eq!((unknown.id, unknown.more), (6, false));
    assert!(unknown.outcome.unwrap_err().is(kind::WORKSPACE_NOT_FOUND));

    condr_core::protocol::write_message(&mut stream, &ClientMessage::Cancel { id: 5 }).unwrap();
    assert_eq!(
        reply(&mut stream),
        Reply::last(5, Ok(EncodedPayload::default())),
        "a cancelled watch ends with an empty final Reply"
    );

    watch(&mut stream, 7, other);
    update(reply(&mut stream), other);
    {
        let mut state = handle.state.lock().unwrap();
        state.session.close_workspace(other).unwrap();
        state.team_workspaces_closed();
    }
    let closed = reply(&mut stream);
    assert_eq!((closed.id, closed.more), (7, false));
    assert!(closed.outcome.unwrap_err().is(kind::WORKSPACE_NOT_FOUND));

    condr_core::protocol::write_message(
        &mut stream,
        &ClientMessage::WatchTeamLog {
            workspaces: vec![workspace],
        },
    )
    .unwrap();
    let flat = loop {
        if let ServerMessage::TeamLog(update) = read_server(&mut stream) {
            break update;
        }
    };
    assert_eq!(flat.workspace, workspace);
    assert_eq!(flat.run.map(|status| status.id), Some(run));

    handle.stop();
    drop(stream);
    thread.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(root);
}
