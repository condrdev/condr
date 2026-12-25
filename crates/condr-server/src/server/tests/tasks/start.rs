//! `StartTask` against a real Server, shells and Git (ADR 0068). The Agent is a script
//! that writes the arguments it was started with.

use super::super::launch::{Fixture, agent_args, wait_for_session};
use super::*;
use condr_core::StartPlace;
use condr_core::agent_discovery::AgentInstallation;
use condr_core::protocol::{TaskArchive, TaskStart, TaskStarted};

impl Fixture {
    fn file(&self, task: TaskId) -> PathBuf {
        self.handle
            .state
            .lock()
            .unwrap()
            .tasks
            .as_ref()
            .unwrap()
            .file(task)
    }
}

fn new_task(
    connection: &mut ClientConnection,
    title: &str,
    repository: Option<&std::path::Path>,
) -> TaskId {
    task_of(
        connection,
        TaskRequest::CreateTask(TaskCreate {
            title: title.into(),
            description: "Make it work.\nThen test it.".into(),
            repository: repository.map(std::path::Path::to_path_buf),
        }),
    )
    .id
}

fn start_task(
    connection: &mut ClientConnection,
    task: TaskId,
    place: Option<StartPlace>,
) -> Result<(WorkspaceId, condr_core::TabId, PaneId), Failure> {
    connection
        .task(TaskRequest::StartTask(TaskStart {
            task,
            place,
            agent: AgentKind::Claude,
            setup: condr_core::WorktreeSetup::IfApproved,
            chat: false,
        }))
        .unwrap()
        .map(|response| match response {
            TaskResponse::StartTask(TaskStarted {
                workspace_id,
                tab_id,
                pane_id,
            }) => (workspace_id, tab_id, pane_id),
            other => panic!("{other:?}"),
        })
}

fn get(connection: &mut ClientConnection, task: TaskId) -> Task {
    task_of(connection, TaskRequest::GetTask(task))
}

fn branch_exists(repository: &std::path::Path, branch: &str) -> bool {
    std::process::Command::new("git")
        .arg("-C")
        .arg(repository)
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
}

/// ADR 0068: a Task without a repository starts in the Device's first Workspace by
/// default, in a new Tab named after it; its file is written once, the Agent is typed
/// with one sentence naming it, and archiving removes the file.
#[test]
fn a_task_starts_in_a_new_tab_with_its_file_and_one_sentence() {
    let fixture = Fixture::new("existing");
    let args = fixture.agent(AgentKind::Claude, "claude");
    let mut connection = fixture.connect();
    let folder = fixture.root.join("notes");
    std::fs::create_dir_all(&folder).unwrap();
    let workspace = fixture.workspace(&mut connection, &folder);
    let task = new_task(&mut connection, "Write the notes", None);

    let (started_in, tab, pane) = start_task(&mut connection, task, None).unwrap();
    assert_eq!(started_in, workspace);
    let file = fixture.file(task);
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "Write the notes\n\nMake it work.\nThen test it."
    );
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode =
            |path: &std::path::Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&file), 0o600, "the task file is the person's alone");
        assert_eq!(mode(file.parent().unwrap()), 0o700);
    }
    assert_eq!(
        agent_args(&args),
        [format!(
            "Read {} and do the task it describes.",
            file.display()
        )]
    );
    let session = fixture.session();
    let workspace_tabs = session.workspace(workspace).unwrap().tabs();
    assert_eq!(workspace_tabs.len(), 2);
    assert_eq!(session.tab(tab).unwrap().name(), "Write the notes");
    assert!(
        session
            .tab(tab)
            .unwrap()
            .panes()
            .iter()
            .any(|p| p.id() == pane)
    );
    let started = get(&mut connection, task);
    assert_eq!(started.workspace, Some(workspace));
    assert!(!started.made_workspace, "an open Workspace is borrowed");
    assert!(!started.starting);
    assert_eq!(started.last.unwrap().path, folder);

    // Started: it holds the Workspace, which no other Task may take.
    let other = new_task(&mut connection, "Another", None);
    assert_eq!(
        start_task(
            &mut connection,
            other,
            Some(StartPlace::Workspace(workspace))
        )
        .unwrap_err()
        .kind,
        kind::WORKSPACE_HAS_TASK
    );
    assert_eq!(
        start_task(&mut connection, other, None).unwrap_err().kind,
        kind::WHERE_REQUIRED,
        "no Workspace is free"
    );
    assert_eq!(
        start_task(&mut connection, task, None).unwrap_err().kind,
        kind::TASK_STARTED
    );

    let archived = task_of(
        &mut connection,
        TaskRequest::ArchiveTask(TaskArchive {
            task,
            close_workspace: false,
            remove_worktree: false,
        }),
    );
    assert!(archived.archived && archived.workspace.is_none() && !archived.made_workspace);
    assert!(!file.exists(), "archiving removes the task file");
    assert!(
        fixture.session().workspace(workspace).is_some(),
        "left open"
    );
    assert_eq!(
        connection.task(TaskRequest::DeleteTask(task)).unwrap(),
        Ok(TaskResponse::DeleteTask(()))
    );
}

/// ADR 0084: a Start in a new worktree runs its trusted setup before the Agent and answers
/// once the Agent is typed; a failed setup keeps the worktree and the Task, without an Agent.
#[test]
fn a_new_worktree_runs_its_setup_before_the_agent_and_a_failed_one_keeps_it() {
    let fixture = Fixture::marking_commands("setup");
    let args = fixture.agent(AgentKind::Claude, "claude");
    let mut connection = fixture.connect();
    let (repository, _) = fixture.repository(&mut connection);
    std::fs::write(
        repository.join("condr.toml"),
        "[worktree]\nsetup = \"sleep 1; printf ok > setup-done\"\n",
    )
    .unwrap();
    run_git(&repository, &["add", "condr.toml"]);
    run_git(&repository, &["commit", "-q", "-m", "setup"]);
    let start = |connection: &mut ClientConnection, task: TaskId| {
        connection
            .task(TaskRequest::StartTask(TaskStart {
                task,
                place: Some(StartPlace::NewWorktree {
                    branch: None,
                    start: None,
                    folder: None,
                    copy_include: true,
                }),
                agent: AgentKind::Claude,
                setup: condr_core::WorktreeSetup::Run(None),
                chat: false,
            }))
            .unwrap()
    };

    let task = new_task(&mut connection, "Fix the login bug", Some(&repository));
    let Ok(TaskResponse::StartTask(TaskStarted { workspace_id, .. })) =
        start(&mut connection, task)
    else {
        panic!("the Task starts");
    };
    let folder = fixture
        .session()
        .workspace(workspace_id)
        .unwrap()
        .root_directory()
        .to_path_buf();
    assert_eq!(
        std::fs::read_to_string(folder.join("setup-done")).unwrap(),
        "ok",
        "the setup ran before the answer"
    );
    agent_args(&args);
    assert_eq!(get(&mut connection, task).workspace, Some(workspace_id));

    // A setup that fails: the Task holds its worktree, and no Agent starts.
    std::fs::write(
        repository.join("condr.toml"),
        "[worktree]\nsetup = \"exit 4\"\n",
    )
    .unwrap();
    run_git(&repository, &["commit", "-q", "-am", "failing"]);
    std::fs::remove_file(&args).unwrap();
    let failing = new_task(&mut connection, "Fix the logout bug", Some(&repository));
    let Ok(TaskResponse::StartTask(TaskStarted { workspace_id, .. })) =
        start(&mut connection, failing)
    else {
        panic!("a failed setup still starts the Task");
    };
    assert!(fixture.session().workspace(workspace_id).is_some());
    assert_eq!(get(&mut connection, failing).workspace, Some(workspace_id));
    thread::sleep(Duration::from_millis(500));
    assert!(!args.exists(), "no Agent after a failed setup");
}

/// ADR 0068: before the commit point a failed Start closes what it opened, removes the
/// worktree it created and deletes the branch it made, and the Task stays in To do.
#[test]
fn a_start_that_fails_before_typing_undoes_what_it_made() {
    let fixture = Fixture::new("rollback");
    fixture.agents(Vec::new());
    let mut connection = fixture.connect();
    let (repository, repository_workspace) = fixture.repository(&mut connection);
    let task = new_task(&mut connection, "Fix the login bug", Some(&repository));

    let failed = start_task(
        &mut connection,
        task,
        Some(StartPlace::NewWorktree {
            branch: None,
            start: None,
            folder: None,
            copy_include: true,
        }),
    )
    .unwrap_err();
    assert_eq!(failed.kind, kind::AGENT_UNAVAILABLE);
    assert_eq!(
        failed.details.get("step").map(String::as_str),
        Some("agent")
    );
    let session = fixture.session();
    assert_eq!(session.workspaces().len(), 1, "the new Workspace closed");
    assert!(!branch_exists(&repository, "worktree/fix-the-login-bug"));
    assert!(
        !condr_core::worktree_destination(&repository, "worktree/fix-the-login-bug", None).exists(),
        "the worktree is removed"
    );
    let todo = get(&mut connection, task);
    assert!(!todo.starting && todo.workspace.is_none());

    // A branch that existed before the Start stays.
    run_git(&repository, &["branch", "worktree/kept"]);
    start_task(
        &mut connection,
        task,
        Some(StartPlace::NewWorktree {
            branch: Some("worktree/kept".into()),
            start: None,
            folder: None,
            copy_include: true,
        }),
    )
    .unwrap_err();
    assert!(branch_exists(&repository, "worktree/kept"));

    // In an existing Workspace, the Tab it opened closes.
    let failed = start_task(
        &mut connection,
        task,
        Some(StartPlace::Workspace(repository_workspace)),
    )
    .unwrap_err();
    assert_eq!(
        failed.details.get("step").map(String::as_str),
        Some("agent")
    );
    assert_eq!(
        fixture
            .session()
            .workspace(repository_workspace)
            .unwrap()
            .tabs()
            .len(),
        1
    );
    assert_eq!(
        start_task(
            &mut connection,
            task,
            Some(StartPlace::NewWorktree {
                branch: Some("main".into()),
                start: None,
                folder: None,
                copy_include: true,
            })
        )
        .unwrap_err()
        .kind,
        kind::BRANCH_CHECKED_OUT
    );
    assert!(!get(&mut connection, task).starting);
}

/// ADR 0068: a new worktree's Start commits once the command is typed; an Agent that
/// exits at once undoes nothing. Continue reopens the folder as a Managed Worktree only
/// while the repository's Workspace is open, uses a Workspace open on it, and refuses a
/// folder that is gone.
#[test]
fn a_new_worktree_start_commits_and_continue_follows_the_record() {
    let fixture = Fixture::new("worktree");
    let args = fixture.agent(AgentKind::Claude, "claude");
    let mut connection = fixture.connect();
    let (repository, repository_workspace) = fixture.repository(&mut connection);
    let task = new_task(&mut connection, "修复输入法", Some(&repository));
    let branch = condr_core::default_task_branch("修复输入法", &repository);
    assert!(branch.starts_with("worktree/api-"), "{branch}");
    // A start point the person picked is where the branch forks and its base (ADR 0083).
    run_git(&repository, &["branch", "release"]);

    let (workspace, tab, _) = start_task(
        &mut connection,
        task,
        Some(StartPlace::NewWorktree {
            branch: None,
            start: Some("release".into()),
            folder: None,
            copy_include: true,
        }),
    )
    .unwrap();
    agent_args(&args);
    thread::sleep(Duration::from_millis(300));
    let session = fixture.session();
    let created = session.workspace(workspace).expect("nothing is undone");
    assert_eq!(
        session.tab(tab).unwrap().name(),
        "修复输入法",
        "named after the Task, not the Agent's terminal title"
    );
    let association = created.worktree().unwrap();
    assert!(association.is_managed());
    assert_eq!(association.parent_workspace_id(), repository_workspace);
    assert_eq!(association.base_branch(), Some("release"));
    let folder = created.root_directory().to_path_buf();
    assert!(branch_exists(&repository, &branch));
    let started = get(&mut connection, task);
    assert_eq!(started.workspace, Some(workspace));
    assert!(started.made_workspace, "a new worktree is this Start's own");
    let last = started.last.unwrap();
    assert!(last.managed);
    assert_eq!(last.branch.as_deref(), Some(branch.as_str()));
    assert_eq!(last.repository.as_deref(), Some(repository.as_path()));

    // Closed, it is back in To do; Continue is the default and re-associates it.
    let close = |connection: &mut ClientConnection, workspace_id| {
        connection
            .layout(LayoutCommand::CloseWorkspace { workspace_id })
            .unwrap()
            .unwrap();
    };
    close(&mut connection, workspace);
    let closed = get(&mut connection, task);
    assert!(closed.workspace.is_none() && !closed.made_workspace);
    let (reopened, _, _) = start_task(&mut connection, task, None).unwrap();
    assert!(
        get(&mut connection, task).made_workspace,
        "reopened by this Start"
    );
    let association = fixture
        .session()
        .workspace(reopened)
        .unwrap()
        .worktree()
        .cloned()
        .expect("a Managed Worktree again");
    assert!(association.is_managed());

    // Without the repository's Workspace, it opens as a plain Workspace.
    close(&mut connection, reopened);
    close(&mut connection, repository_workspace);
    let (plain, plain_tab, _) =
        start_task(&mut connection, task, Some(StartPlace::Continue)).unwrap();
    assert_eq!(
        fixture.session().tab(plain_tab).unwrap().name(),
        "修复输入法"
    );
    assert!(
        get(&mut connection, task).made_workspace,
        "a plain folder opened again"
    );
    assert!(
        fixture
            .session()
            .workspace(plain)
            .unwrap()
            .worktree()
            .is_none()
    );

    // A Workspace already open on the folder is used, in a new Tab.
    close(&mut connection, plain);
    let open = fixture.workspace(&mut connection, &folder);
    let (used, _, _) = start_task(&mut connection, task, Some(StartPlace::Continue)).unwrap();
    assert_eq!(used, open);
    assert_eq!(fixture.session().workspace(open).unwrap().tabs().len(), 2);
    assert!(
        !get(&mut connection, task).made_workspace,
        "Continue onto an open Workspace borrows it"
    );

    // A folder that is gone cannot be continued.
    close(&mut connection, open);
    std::fs::remove_dir_all(&folder).unwrap();
    assert_eq!(
        start_task(&mut connection, task, Some(StartPlace::Continue))
            .unwrap_err()
            .kind,
        kind::FOLDER_MISSING
    );

    // Back in To do, its file stays until it is deleted.
    let file = fixture.file(task);
    assert!(file.exists());
    assert_eq!(
        connection.task(TaskRequest::DeleteTask(task)).unwrap(),
        Ok(TaskResponse::DeleteTask(()))
    );
    assert!(!file.exists(), "deleting removes the task file");
}

/// ADR 0068: a second Start of a Task under way is refused with `task_starting`, and a
/// Start whose requester leaves still finishes on the Server.
#[test]
fn a_second_start_is_refused_and_a_start_outlives_its_requester() {
    let fixture = Fixture::new("concurrent");
    let args = fixture.agent(AgentKind::Claude, "claude");
    let mut connection = fixture.connect();
    let folder = fixture.root.join("notes");
    std::fs::create_dir_all(&folder).unwrap();
    fixture.workspace(&mut connection, &folder);
    let task = new_task(&mut connection, "Twice", None);
    let server_id = connection.overview().server_id;
    let shells_busy = |busy| {
        let mut state = fixture.handle.state.lock().unwrap();
        state.launch_hooks.shells_busy = busy;
    };

    // The first Start waits for its shell until the second is refused.
    shells_busy(true);
    let mut stream = connection.into_stream();
    for request_id in [100, 101] {
        condr_core::protocol::write_message(
            &mut stream,
            &ClientMessage::Task {
                server_id,
                request_id,
                command: TaskRequest::StartTask(TaskStart {
                    task,
                    place: None,
                    agent: AgentKind::Claude,
                    setup: condr_core::WorktreeSetup::IfApproved,
                    chat: false,
                }),
            },
        )
        .unwrap();
    }
    let mut answer = || loop {
        if let ServerMessage::Task { result, .. } = read_server(&mut stream) {
            break result;
        }
    };
    assert_eq!(answer().unwrap_err().kind, kind::TASK_STARTING);
    shells_busy(false);
    answer().unwrap();
    agent_args(&args);
    drop(stream);

    // The requester leaves right after asking; the Start goes on.
    let mut connection = fixture.connect();
    let second_folder = fixture.root.join("second");
    std::fs::create_dir_all(&second_folder).unwrap();
    fixture.workspace(&mut connection, &second_folder);
    let later = new_task(&mut connection, "Later", None);
    let mut leaving = fixture.connect().into_stream();
    condr_core::protocol::write_message(
        &mut leaving,
        &ClientMessage::Task {
            server_id,
            request_id: 1,
            command: TaskRequest::StartTask(TaskStart {
                task: later,
                place: None,
                agent: AgentKind::Claude,
                setup: condr_core::WorktreeSetup::IfApproved,
                chat: false,
            }),
        },
    )
    .unwrap();
    drop(leaving);
    for _ in 0..600 {
        if get(&mut connection, later).workspace.is_some() {
            return;
        }
        thread::sleep(Duration::from_millis(50));
    }
    panic!("the Start did not finish without its requester");
}

/// ADR 0068: a data directory whose path an npm `.cmd` shim refuses fails the agent step
/// with a message saying so, and the Tab it opened closes.
#[test]
fn a_data_directory_a_cmd_shim_refuses_fails_the_agent_step() {
    let fixture = Fixture::in_data("shim", "R&D (100%)");
    fixture.agents(vec![AgentInstallation {
        kind: AgentKind::Claude,
        executable: fixture.root.join("claude.cmd"),
    }]);
    let mut connection = fixture.connect();
    let folder = fixture.root.join("notes");
    std::fs::create_dir_all(&folder).unwrap();
    let workspace = fixture.workspace(&mut connection, &folder);
    let task = new_task(&mut connection, "Shim", None);
    let failed = start_task(&mut connection, task, None).unwrap_err();
    assert_eq!(failed.kind, kind::UNSUPPORTED_PATH);
    assert_eq!(
        failed.details.get("step").map(String::as_str),
        Some("agent")
    );
    assert!(failed.message.contains(".cmd shim"));
    assert_eq!(
        fixture.session().workspace(workspace).unwrap().tabs().len(),
        1
    );
    assert_eq!(get(&mut connection, task).workspace, None);
}

/// ADR 0053, ADR 0068: a Start that panics before the Agent is typed is answered with an
/// error and undoes what it made, as a failure does.
#[test]
fn a_start_that_panics_undoes_what_it_made() {
    let fixture = Fixture::new("panic");
    fixture.agent(AgentKind::Claude, "claude");
    let mut connection = fixture.connect();
    let folder = fixture.root.join("notes");
    std::fs::create_dir_all(&folder).unwrap();
    let workspace = fixture.workspace(&mut connection, &folder);
    let task = new_task(&mut connection, "Panic", None);
    fixture
        .handle
        .state
        .lock()
        .unwrap()
        .injected_panics
        .insert(("task-start", workspace.as_u64()));

    let failed = start_task(
        &mut connection,
        task,
        Some(StartPlace::Workspace(workspace)),
    )
    .unwrap_err();
    assert_eq!(failed.kind, kind::INTERNAL_ERROR);
    assert_eq!(
        fixture.session().workspace(workspace).unwrap().tabs().len(),
        1,
        "the Tab it opened closed"
    );
    let todo = get(&mut connection, task);
    assert!(!todo.starting && todo.workspace.is_none());
}

fn archive(
    connection: &mut ClientConnection,
    task: TaskId,
    remove_worktree: bool,
) -> Result<TaskResponse, Failure> {
    connection
        .task(TaskRequest::ArchiveTask(TaskArchive {
            task,
            close_workspace: true,
            remove_worktree,
        }))
        .unwrap()
}

/// ADR 0068: archiving a started Task closes its Workspace when asked and, for a clean
/// Managed Worktree, removes it while its branch stays; a worktree with changes, or a
/// Workspace that is no Managed Worktree, refuses the removal and keeps the Task started.
#[test]
fn archiving_closes_the_workspace_and_removes_a_clean_managed_worktree() {
    let fixture = Fixture::new("archive");
    let args = fixture.agent(AgentKind::Claude, "claude");
    let mut connection = fixture.connect();
    let (repository, _) = fixture.repository(&mut connection);
    let task = new_task(&mut connection, "Fix the login bug", Some(&repository));
    let (workspace, _, _) = start_task(
        &mut connection,
        task,
        Some(StartPlace::NewWorktree {
            branch: None,
            start: None,
            folder: None,
            copy_include: true,
        }),
    )
    .unwrap();
    agent_args(&args);
    let folder = fixture
        .session()
        .workspace(workspace)
        .unwrap()
        .root_directory()
        .to_path_buf();

    // A worktree with changes stays and its Workspace closes; the Task is archived all the
    // same (ADR 0085).
    let kept = new_task(&mut connection, "Fix the logout bug", Some(&repository));
    let (kept_workspace, _, _) = start_task(
        &mut connection,
        kept,
        Some(StartPlace::NewWorktree {
            branch: None,
            start: None,
            folder: None,
            copy_include: true,
        }),
    )
    .unwrap();
    let kept_folder = fixture
        .session()
        .workspace(kept_workspace)
        .unwrap()
        .root_directory()
        .to_path_buf();
    std::fs::write(kept_folder.join("notes.txt"), "keep me\n").unwrap();
    let Ok(TaskResponse::ArchiveTask(archived)) = archive(&mut connection, kept, true) else {
        panic!("archived with its worktree kept")
    };
    assert!(archived.archived);
    wait_for_session(&fixture, |session| {
        session.workspace(kept_workspace).is_none()
    });
    assert!(kept_folder.join("notes.txt").is_file(), "the changes stay");

    let Ok(TaskResponse::ArchiveTask(archived)) = archive(&mut connection, task, true) else {
        panic!("archived")
    };
    assert!(archived.archived && archived.workspace.is_none());
    assert!(!fixture.file(task).exists());
    wait_for_session(&fixture, |session| session.workspace(workspace).is_none());
    for _ in 0..200 {
        if !folder.exists() {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    assert!(!folder.exists(), "the worktree is removed");
    assert!(branch_exists(&repository, "worktree/fix-the-login-bug"));

    // A plain Workspace closes, and its folder stays.
    let notes = fixture.root.join("notes");
    std::fs::create_dir_all(&notes).unwrap();
    let plain = fixture.workspace(&mut connection, &notes);
    let other = new_task(&mut connection, "Write the notes", None);
    start_task(&mut connection, other, Some(StartPlace::Workspace(plain))).unwrap();
    assert_eq!(
        archive(&mut connection, other, true).unwrap_err().kind,
        kind::WORKTREE_NOT_REMOVABLE,
        "only a Managed Worktree is removed"
    );
    assert!(matches!(
        archive(&mut connection, other, false),
        Ok(TaskResponse::ArchiveTask(task)) if task.archived
    ));
    wait_for_session(&fixture, |session| session.workspace(plain).is_none());
    assert!(notes.is_dir());
}

/// ADR 0068: a Server that stops in the middle of a Start loses the reservation, and the
/// Workspace it had made stays, without a Task.
#[test]
fn a_server_stopped_mid_start_keeps_the_workspace_without_a_task() {
    let mut fixture = Fixture::new("stopped");
    fixture.agent(AgentKind::Claude, "claude");
    let mut connection = fixture.connect();
    let (repository, _) = fixture.repository(&mut connection);
    let task = new_task(&mut connection, "Never typed", Some(&repository));
    // The new shell never looks ready, so the Start waits until the Server stops.
    fixture
        .handle
        .state
        .lock()
        .unwrap()
        .launch_hooks
        .shells_busy = true;

    let server_id = connection.overview().server_id;
    let mut stream = connection.into_stream();
    condr_core::protocol::write_message(
        &mut stream,
        &ClientMessage::Task {
            server_id,
            request_id: 1,
            command: TaskRequest::StartTask(TaskStart {
                task,
                place: Some(StartPlace::NewWorktree {
                    branch: None,
                    start: None,
                    folder: None,
                    copy_include: true,
                }),
                agent: AgentKind::Claude,
                setup: condr_core::WorktreeSetup::IfApproved,
                chat: false,
            }),
        },
    )
    .unwrap();
    wait_for_session(&fixture, |session| session.workspaces().len() == 2);
    let folder = fixture.session().workspaces()[1]
        .root_directory()
        .to_path_buf();

    fixture.handle.stop();
    fixture.thread.take().unwrap().join().unwrap().unwrap();
    let answer = loop {
        match read_server(&mut stream) {
            ServerMessage::Task { result, .. } => break result,
            _ => continue,
        }
    };
    assert_eq!(answer.unwrap_err().kind, kind::SERVER_STOPPING);
    assert!(folder.is_dir(), "the Workspace it made stays");
    assert!(branch_exists(&repository, "worktree/never-typed"));
    let stored = crate::store_writer::StoreWriter::open(&fixture.root.join("data/server.sqlite"))
        .unwrap()
        .tasks;
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].workspace, None, "no Task holds it");
}
