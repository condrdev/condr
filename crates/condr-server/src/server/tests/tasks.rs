//! The Server's Tasks (ADR 0068): the requests, the link to a Workspace, who receives
//! them, and `StartTask`.

use super::*;
use condr_core::protocol::{
    Failure, Hello, TaskCreate, TaskEdit, TaskList, TaskReorder, TaskRequest, TaskResponse, kind,
};
use condr_core::{AgentKind, LastPlace, Task, TaskId};

pub(super) fn temp(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("condr-tasks-{name}-{}", unique_suffix()));
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn create(state: &mut RuntimeState, title: &str) -> Task {
    state
        .create_task(TaskCreate {
            title: title.into(),
            description: format!("{title}: the details"),
            repository: None,
        })
        .unwrap()
}

fn listed(state: &mut RuntimeState, archived: bool) -> Vec<TaskId> {
    let tasks = state.list_tasks(archived).unwrap();
    assert!(tasks.iter().all(|task| task.description.is_none()));
    tasks.into_iter().map(|task| task.id).collect()
}

fn code<T: std::fmt::Debug>(result: Result<T, Failure>) -> String {
    result.expect_err("refused").kind
}

/// ADR 0068: create, edit, order, archive, restore and delete, each told to Clients as
/// one event for that Task, without its description.
#[test]
fn task_requests_create_edit_order_archive_restore_and_delete() {
    let mut state = RuntimeState::new(test_endpoint().as_local_path().unwrap());
    let a = create(&mut state, "A").id;
    let b = create(&mut state, "B").id;
    let c = create(&mut state, "C").id;
    assert_eq!(listed(&mut state, false), [c, b, a], "new ones on top");

    for refused in [
        TaskCreate {
            title: "  ".into(),
            description: String::new(),
            repository: None,
        },
        TaskCreate {
            title: "two\nlines".into(),
            description: String::new(),
            repository: None,
        },
        TaskCreate {
            title: "t".into(),
            description: "x".repeat(condr_core::MAX_TASK_DESCRIPTION_BYTES + 1),
            repository: None,
        },
        TaskCreate {
            title: "t".into(),
            description: String::new(),
            repository: Some("/nowhere/open".into()),
        },
    ] {
        assert_eq!(code(state.create_task(refused)), kind::INVALID_TASK);
    }

    let edited = state.edit_task(TaskEdit {
        task: a,
        title: Some(" A, renamed ".into()),
        description: None,
        repository: None,
    });
    let Ok(edited) = edited else {
        panic!("{edited:?}")
    };
    assert_eq!(edited.title, "A, renamed");
    assert_eq!(edited.description.as_deref(), Some("A: the details"));

    state
        .reorder_task(TaskReorder { task: a, index: 0 })
        .unwrap();
    assert_eq!(listed(&mut state, false), [a, c, b]);
    state
        .reorder_task(TaskReorder { task: a, index: 9 })
        .unwrap();
    assert_eq!(listed(&mut state, false), [c, b, a]);

    state.archive_task(b).unwrap();
    assert_eq!(listed(&mut state, false), [c, a]);
    assert_eq!(listed(&mut state, true), [b]);
    assert_eq!(
        code(state.reorder_task(TaskReorder { task: b, index: 0 })),
        kind::TASK_ARCHIVED
    );
    state.restore_task(b).unwrap();
    assert_eq!(listed(&mut state, false), [b, c, a], "restored on top");

    // A started Task is deleted only once archived.
    let workspace = state.session.create_workspace(empty_root()).unwrap();
    state.task_mut(c).unwrap().workspace = Some(workspace);
    assert_eq!(code(state.delete_task(c)), kind::TASK_STARTED);
    assert_eq!(
        code(state.reorder_task(TaskReorder { task: c, index: 0 })),
        kind::TASK_STARTED
    );
    state.task_mut(a).unwrap().starting = true;
    assert_eq!(code(state.delete_task(a)), kind::TASK_STARTING);
    state.task_mut(a).unwrap().starting = false;

    let events_before = state.events.len();
    assert_eq!(state.delete_task(a), Ok(()));
    assert_eq!(code(state.get_task(a)), kind::TASK_NOT_FOUND);
    assert!(matches!(
        state.events.back().map(|event| &event.event),
        Some(SessionEvent::TaskRemoved { task }) if *task == a
    ));
    assert_eq!(state.events.len(), events_before + 1);
    let Ok(full) = state.get_task(b) else {
        panic!("Get answers with the Task")
    };
    assert_eq!(full.description.as_deref(), Some("B: the details"));
    assert!(state.events.iter().all(|event| match &event.event {
        SessionEvent::TaskChanged(task) => task.description.is_none(),
        _ => true,
    }));
}

/// ADR 0068: a Workspace that closes lets go of its Task in the same step, which keeps
/// the place it was worked.
#[test]
fn a_closing_workspace_clears_its_tasks_link_and_records_the_last_place() {
    let mut state = RuntimeState::new(test_endpoint().as_local_path().unwrap());
    let root = empty_root();
    let parent = state.session.create_workspace(root.join("parent")).unwrap();
    let workspace = state.session.create_workspace(root.join("child")).unwrap();
    assert!(state.session.associate_worktree(
        workspace,
        parent,
        root.join("parent"),
        true,
        Some("main".into()),
    ));
    let task = create(&mut state, "Fix it").id;
    state.task_mut(task).unwrap().workspace = Some(workspace);

    let effect = apply_layout_command(
        &mut state,
        LayoutCommand::CloseWorkspace {
            workspace_id: workspace,
        },
    )
    .unwrap();
    let Ok(task) = state.get_task(task) else {
        panic!("the Task stays")
    };
    assert_eq!(task.workspace, None);
    assert_eq!(
        task.last,
        Some(LastPlace {
            path: root.join("child"),
            branch: None,
            base_branch: Some("main".into()),
            managed: true,
            repository: Some(root.join("parent")),
        })
    );
    assert!(matches!(
        state.events.back().map(|event| &event.event),
        Some(SessionEvent::TaskChanged(changed)) if changed.workspace.is_none()
    ));
    assert!(matches!(effect.event, SessionEvent::LayoutChanged { .. }));
}

/// ADR 0068: Tasks come back after a restart, and one whose Workspace did not keeps the
/// last place its Start recorded.
#[test]
fn tasks_survive_a_restart_and_one_whose_workspace_did_not_returns_to_todo() {
    let data = temp("restart");
    let socket = test_endpoint();
    let recover = || {
        RuntimeState::recover(
            socket.as_local_path().unwrap(),
            None,
            None,
            Some(data.clone()),
        )
        .unwrap()
        .0
    };
    let last = LastPlace {
        path: data.join("worktree"),
        branch: Some("worktree/fix-it".into()),
        base_branch: None,
        managed: false,
        repository: None,
    };
    let (kept, linked) = {
        let mut state = recover();
        let kept = create(&mut state, "Kept").id;
        let linked = create(&mut state, "Linked").id;
        let task = state.task_mut(linked).unwrap();
        task.workspace = Some(WorkspaceId::from_u64(987_654));
        task.last = Some(last.clone());
        state.task_changed(linked);
        state.tasks.as_mut().unwrap().shutdown().unwrap();
        (kept, linked)
    };
    let mut state = recover();
    assert_eq!(listed(&mut state, false), [linked, kept]);
    let Ok(task) = state.get_task(linked) else {
        panic!("the Task came back")
    };
    assert_eq!(task.workspace, None, "its Workspace did not come back");
    assert_eq!(task.last, Some(last));
    assert_eq!(task.description.as_deref(), Some("Linked: the details"));
    drop(state);
    let _ = std::fs::remove_dir_all(data);
}

/// Each endpoint keeps its own task store, as it keeps its own Snapshot; only the host's
/// Server uses the data directory itself.
#[test]
fn each_endpoint_keeps_its_own_task_store() {
    let host = ServerConfig::at_socket(default_socket_path());
    assert_eq!(host.data_directory, condr_core::data_directory());
    let other = ServerConfig::at_socket(std::env::temp_dir().join("condr-other.sock"))
        .data_directory
        .unwrap();
    assert_eq!(other.parent(), condr_core::data_directory().as_deref());
    assert_ne!(
        Some(other),
        ServerConfig::at_socket(std::env::temp_dir().join("condr-another.sock")).data_directory
    );
}

/// A second Server on a task store another one holds keeps its Tasks in memory and
/// leaves the store, and the first one's Tasks, as they are.
#[test]
fn a_second_server_on_a_held_task_store_keeps_its_tasks_in_memory() {
    let data = temp("shared");
    let recover = || {
        RuntimeState::recover(
            test_endpoint().as_local_path().unwrap(),
            None,
            None,
            Some(data.clone()),
        )
        .unwrap()
        .0
    };
    let mut first = recover();
    let kept = create(&mut first, "First").id;
    let mut second = recover();
    assert!(listed(&mut second, false).is_empty());
    create(&mut second, "Second");
    assert!(
        std::fs::read_dir(&data).unwrap().all(|entry| !entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .contains("unreadable")),
        "nothing is set aside"
    );
    first.tasks.as_mut().unwrap().shutdown().unwrap();
    drop((first, second));
    let mut third = recover();
    assert_eq!(listed(&mut third, false), [kept]);
    drop(third);
    let _ = std::fs::remove_dir_all(data);
}

/// What a Start or a Team request opened closes again only while its Workspace keeps
/// something else: closing a last Tab, or a last Pane, would close a Workspace it did not
/// make.
#[test]
fn what_a_request_opened_never_closes_a_workspace_by_its_last_tab_or_pane() {
    use crate::server::launch::{Opened, Placed};
    let mut state = RuntimeState::new(test_endpoint().as_local_path().unwrap());
    let workspace = state.session.create_workspace(empty_root()).unwrap();
    let only = state.session.workspace(workspace).unwrap().tabs()[0].id();
    let alone = state.session.workspace(workspace).unwrap().tabs()[0].panes()[0].id();
    let opened = state.session.create_tab(workspace, None).unwrap();
    let split = state
        .session
        .split_pane(alone, condr_core::SplitDirection::Horizontal, 0.5)
        .unwrap();
    let state = Arc::new(Mutex::new(state));
    let undo = |opened| drop(Placed::with(&state, opened));
    let tabs = |state: &Arc<Mutex<RuntimeState>>| {
        state
            .lock()
            .unwrap()
            .session
            .workspace(workspace)
            .map(|workspace| (workspace.tabs().len(), workspace.tabs()[0].panes().len()))
    };
    undo(Opened::Tab(opened));
    assert_eq!(tabs(&state), Some((1, 2)), "the Tab it opened closed");
    undo(Opened::Pane(split));
    assert_eq!(tabs(&state), Some((1, 1)), "the Pane it split off closed");
    undo(Opened::Pane(alone));
    undo(Opened::Tab(only));
    assert_eq!(
        tabs(&state),
        Some((1, 1)),
        "the last Pane, the last Tab and their Workspace stay"
    );
}

/// A Server stopping during a Start keeps a Workspace the Start made, which comes back
/// without a Task, but takes back a worktree and branch no Workspace was made for.
#[test]
fn a_stopping_server_undoes_only_a_worktree_no_workspace_was_made_for() {
    use crate::server::launch::{Opened, Placed};
    let root = temp("stopping-undo");
    let repository = root.join("api");
    std::fs::create_dir_all(&repository).unwrap();
    run_git(&repository, &["init", "-q", "-b", "main"]);
    run_git(&repository, &["config", "user.name", "Condr Tests"]);
    run_git(
        &repository,
        &["config", "user.email", "condr@example.invalid"],
    );
    run_git(&repository, &["config", "commit.gpgsign", "false"]);
    std::fs::write(repository.join("README.md"), "api\n").unwrap();
    run_git(&repository, &["add", "README.md"]);
    run_git(&repository, &["commit", "-q", "-m", "initial"]);
    let parent = discover_repository(&repository).unwrap().unwrap();
    let branch_exists = |branch: &str| {
        std::process::Command::new("git")
            .arg("-C")
            .arg(&repository)
            .args([
                "rev-parse",
                "--verify",
                "--quiet",
                &format!("refs/heads/{branch}"),
            ])
            .output()
            .unwrap()
            .status
            .success()
    };
    let state = Arc::new(Mutex::new(RuntimeState::new(
        test_endpoint().as_local_path().unwrap(),
    )));
    let made = |branch: &str, workspace: bool| {
        let (child, _, created) =
            condr_core::create_worktree(&parent, branch, None, Some(&root.join("worktrees")))
                .unwrap();
        assert!(created);
        let workspace = workspace.then(|| {
            state
                .lock()
                .unwrap()
                .session
                .create_workspace(child.root().to_path_buf())
                .unwrap()
        });
        let commit = child.head().unwrap().to_owned();
        (
            child.root().to_path_buf(),
            crate::server::tasks::start::Made {
                placed: workspace.map_or_else(
                    || Placed::new(&state),
                    |workspace| Placed::with(&state, Opened::Workspace(workspace)),
                ),
                worktree: Some(crate::server::worktrees::Rollback::new(
                    parent.clone(),
                    child,
                    Some((branch.to_owned(), commit)),
                )),
            },
        )
    };

    let (folder, without_workspace) = made("worktree/refused", false);
    crate::server::tasks::start::undo_failed(without_workspace, true);
    assert!(!folder.exists());
    assert!(!branch_exists("worktree/refused"));

    let (folder, with_workspace) = made("worktree/kept", true);
    crate::server::tasks::start::undo_failed(with_workspace, true);
    assert!(
        folder.exists(),
        "it comes back as a Workspace without a Task"
    );
    assert!(branch_exists("worktree/kept"));
    assert_eq!(state.lock().unwrap().session.workspaces().len(), 1);
    let _ = std::fs::remove_dir_all(root);
}

/// ADR 0068: a task store the Server cannot read is set aside, and it starts with no
/// Tasks and keeps new ones.
#[test]
fn a_server_with_an_unreadable_task_store_starts_with_no_tasks() {
    let data = temp("unreadable");
    std::fs::write(data.join("server.sqlite"), "not a database").unwrap();
    let mut state = RuntimeState::recover(
        test_endpoint().as_local_path().unwrap(),
        None,
        None,
        Some(data.clone()),
    )
    .unwrap()
    .0;
    assert!(listed(&mut state, false).is_empty());
    assert!(
        std::fs::read_dir(&data).unwrap().any(|entry| entry
            .unwrap()
            .file_name()
            .to_string_lossy()
            .starts_with("server.sqlite.unreadable-")),
        "the old file is left for the person"
    );
    let task = create(&mut state, "New").id;
    assert_eq!(listed(&mut state, false), [task]);
    drop(state);
    let _ = std::fs::remove_dir_all(data);
}

pub(super) fn start_with(
    config: ServerConfig,
) -> (ServerHandle, Endpoint, thread::JoinHandle<io::Result<()>>) {
    let endpoint = config.local_endpoint();
    let server = BoundServer::bind(config).unwrap();
    let handle = server.handle();
    let thread = thread::spawn(move || server.run());
    wait_for(&endpoint);
    (handle, endpoint, thread)
}

fn wait_for(endpoint: &Endpoint) {
    for _ in 0..200 {
        if endpoint.connect().is_ok() {
            return;
        }
        thread::sleep(Duration::from_millis(5));
    }
    panic!("server did not start");
}

pub(super) fn tasks_server(
    data: &std::path::Path,
) -> (ServerHandle, Endpoint, thread::JoinHandle<io::Result<()>>) {
    start_with(
        ServerConfig::ephemeral(test_endpoint().as_local_path().unwrap()).with_data_directory(data),
    )
}

fn stop(handle: ServerHandle, thread: thread::JoinHandle<io::Result<()>>) {
    handle.stop();
    thread.join().unwrap().unwrap();
}

pub(super) fn hinted() -> Hello {
    Hello {
        tasks: true,
        ..Hello::new("test")
    }
}

fn task_of(connection: &mut ClientConnection, request: TaskRequest) -> Task {
    match connection.task(request).unwrap() {
        Ok(
            TaskResponse::CreateTask(task)
            | TaskResponse::EditTask(task)
            | TaskResponse::GetTask(task)
            | TaskResponse::ArchiveTask(task)
            | TaskResponse::RestoreTask(task),
        ) => task,
        other => panic!("{other:?}"),
    }
}

/// Reads up to the Event with `sequence`, skipping terminal frames.
fn event_at(stream: &mut EndpointStream, sequence: u64) -> SessionEvent {
    match wait_for_message(
        stream,
        |message| matches!(message, ServerMessage::Event { sequence: at, .. } if *at == sequence),
    ) {
        ServerMessage::Event { event, .. } => event,
        _ => unreachable!(),
    }
}

/// ADR 0068: Clients that said `tasks` receive the same Tasks through the Bootstrap and
/// per-Task events, without descriptions; one that did not receives none, only `Omitted`
/// under the same sequence. Every Client edits, and the last save wins.
#[test]
fn only_clients_that_said_tasks_receive_them_and_the_last_save_wins() {
    let data = temp("hint");
    let (handle, endpoint, thread) = tasks_server(&data);
    let mut writer = ClientConnection::connect(&endpoint, "writer").unwrap();
    let first = task_of(
        &mut writer,
        TaskRequest::CreateTask(TaskCreate {
            title: "First".into(),
            description: "secret details".into(),
            repository: None,
        }),
    );

    let mut subscribed = Vec::new();
    for hello in [hinted(), hinted(), Hello::new("old")] {
        let takes_tasks = hello.tasks;
        let connection = ClientConnection::connect(&endpoint, hello).unwrap();
        let bootstrap = connection.bootstrap().unwrap().clone();
        if takes_tasks {
            assert_eq!(bootstrap.tasks, Some(vec![first.summary()]));
        } else {
            assert_eq!(bootstrap.tasks, None);
        }
        let mut stream = connection.into_stream();
        subscribe(&mut stream, bootstrap.session_id, bootstrap.sequence);
        subscribed.push((stream, bootstrap.sequence));
    }
    let second = task_of(
        &mut writer,
        TaskRequest::CreateTask(TaskCreate {
            title: "Second".into(),
            description: "more".into(),
            repository: None,
        }),
    );
    task_of(
        &mut writer,
        TaskRequest::EditTask(TaskEdit {
            task: second.id,
            title: Some("Second, by one".into()),
            description: None,
            repository: None,
        }),
    );
    task_of(
        &mut writer,
        TaskRequest::EditTask(TaskEdit {
            task: second.id,
            title: Some("Second, by another".into()),
            description: None,
            repository: None,
        }),
    );
    for (index, (stream, sequence)) in subscribed.iter_mut().enumerate() {
        let events = (1..=3)
            .map(|offset| event_at(stream, *sequence + offset))
            .collect::<Vec<_>>();
        if index < 2 {
            let titles = events
                .iter()
                .map(|event| match event {
                    SessionEvent::TaskChanged(task) => {
                        assert_eq!(task.description, None);
                        task.title.clone()
                    }
                    other => panic!("{other:?}"),
                })
                .collect::<Vec<_>>();
            assert_eq!(titles, ["Second", "Second, by one", "Second, by another"]);
        } else {
            assert!(events.iter().all(|event| *event == SessionEvent::Omitted));
        }
    }
    let last = task_of(&mut writer, TaskRequest::GetTask(second.id));
    assert_eq!(last.title, "Second, by another");
    assert_eq!(last.description.as_deref(), Some("more"));
    drop(subscribed);
    stop(handle, thread);
    let _ = std::fs::remove_dir_all(data);
}

/// ADR 0068: a Server without Tasks, as an older one, sends no Tasks record to a Client
/// that asks, leaves `TaskService` out of its Welcome and fails a Task Call as
/// `unsupported`, which the CLI turns into `feature_unavailable`; a 0.3.3 Client's flat
/// request still hears the frozen `UNSUPPORTED_REQUEST`.
#[test]
fn a_server_without_tasks_answers_as_an_older_one() {
    let (handle, endpoint, thread) = start();
    handle.state.lock().unwrap().tasks = None;
    let (_, welcome) = ClientConnection::welcome(endpoint.connect().unwrap(), "old").unwrap();
    assert!(!welcome.methods.is_empty());
    assert!(
        welcome
            .methods
            .iter()
            .all(|method| !method.contains("TaskService"))
    );
    let mut connection = ClientConnection::connect(&endpoint, hinted()).unwrap();
    assert_eq!(connection.bootstrap().unwrap().tasks, None);
    let refused = connection
        .task(TaskRequest::ListTasks(TaskList { archived: false }))
        .unwrap();
    assert_eq!(refused, Err(Failure::unsupported()));

    let server_id = connection.overview().server_id;
    let mut stream = connection.into_stream();
    condr_core::protocol::write_message(
        &mut stream,
        &ClientMessage::Task {
            server_id,
            request_id: 1,
            command: TaskRequest::ListTasks(TaskList { archived: false }),
        },
    )
    .unwrap();
    let refused = loop {
        if let ServerMessage::Error { message } = read_server(&mut stream) {
            break message;
        }
    };
    assert_eq!(refused, condr_core::protocol::UNSUPPORTED_REQUEST);
    stop(handle, thread);
}

#[test]
fn a_cmd_shim_refuses_a_task_file_path_with_its_metacharacters() {
    let shim = condr_core::agent_discovery::AgentInstallation {
        kind: AgentKind::Codex,
        executable: PathBuf::from(r"C:\Users\me\AppData\Roaming\npm\codex.cmd"),
    };
    let exe = condr_core::agent_discovery::AgentInstallation {
        executable: PathBuf::from(r"C:\Tools\codex.exe"),
        ..shim.clone()
    };
    let odd = std::path::Path::new(r"C:\Users\R&D (100%)\condr\tasks\1.md");
    let plain = std::path::Path::new(r"C:\Users\me\condr\tasks\1.md");
    let refused = crate::server::launch::shim_refusal(&shim, odd).unwrap();
    assert!(refused.contains(".cmd shim"), "{refused}");
    assert!(crate::server::launch::shim_refusal(&shim, plain).is_none());
    assert!(crate::server::launch::shim_refusal(&exe, odd).is_none());
    assert_eq!(
        crate::server::tasks::start::initial_prompt(plain),
        r"Read C:\Users\me\condr\tasks\1.md and do the task it describes."
    );
}

#[cfg(unix)]
mod start;

/// ADR 0104: a Tasks watch sends the To do and started Tasks whole, then each change and
/// removal, until its Client cancels it.
#[test]
fn a_tasks_watch_sends_its_tasks_whole_then_each_change_until_cancelled() {
    use condr_core::protocol::{Answer, Call, EncodedPayload, Reply, Request, TaskUpdate};
    let data = temp("watch");
    let (handle, endpoint, thread) = tasks_server(&data);
    let mut writer = ClientConnection::connect(&endpoint, "writer").unwrap();
    let create = |title: &str| {
        TaskRequest::CreateTask(TaskCreate {
            title: title.into(),
            description: "details".into(),
            repository: None,
        })
    };
    let first = task_of(&mut writer, create("First"));
    let watcher = ClientConnection::connect(&endpoint, "watcher").unwrap();
    let bootstrap = watcher.bootstrap().unwrap().clone();
    let mut stream = watcher.into_stream();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let watch: Request = TaskRequest::WatchTasks(()).into();
    condr_core::protocol::write_message(
        &mut stream,
        &ClientMessage::Call(Call {
            id: 3,
            server_id: bootstrap.server_id,
            session_id: bootstrap.session_id,
            request: watch.clone(),
        }),
    )
    .unwrap();
    let reply = |stream: &mut EndpointStream| loop {
        if let ServerMessage::Reply(reply) = read_server(stream) {
            break reply;
        }
    };
    let update = |reply: Reply| {
        assert!(reply.more, "an update says more follow");
        let Answer::WatchTasks {
            outcome: Ok(update),
            ..
        } = watch.clone().answer(reply.id, reply.outcome)
        else {
            panic!("an update reads as the watch's");
        };
        update
    };

    assert_eq!(
        update(reply(&mut stream)),
        TaskUpdate::Reset(vec![first.summary()])
    );
    let second = task_of(&mut writer, create("Second"));
    assert_eq!(
        update(reply(&mut stream)),
        TaskUpdate::Changed(Box::new(second.summary()))
    );
    writer
        .task(TaskRequest::DeleteTask(first.id))
        .unwrap()
        .unwrap();
    assert_eq!(update(reply(&mut stream)), TaskUpdate::Removed(first.id));

    condr_core::protocol::write_message(&mut stream, &ClientMessage::Cancel { id: 3 }).unwrap();
    assert_eq!(
        reply(&mut stream),
        Reply::last(3, Ok(EncodedPayload::default())),
        "a cancelled watch ends with an empty final Reply"
    );
    drop(stream);
    stop(handle, thread);
}
