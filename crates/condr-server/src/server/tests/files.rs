use super::*;
use condr_core::protocol::kind;

/// ADR 0045: a rename moves the Preview Pane with its file, and a mutation refreshes Files
/// for every Client itself, since the watcher skips ignored paths or may not run at all.
#[test]
fn a_rename_moves_the_preview_tab_and_refreshes_files_without_notify() {
    let root = std::env::temp_dir().join(format!(
        "condr-server-files-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    std::fs::create_dir_all(root.join("dir")).unwrap();
    std::fs::write(root.join("dir/a.md"), "a").unwrap();
    let mut state = RuntimeState::new(test_endpoint().as_local_path().unwrap());
    let workspace_id = state.session.create_workspace(root.clone()).unwrap();
    let (_, pane_id) = state
        .session
        .show_viewer(
            workspace_id,
            condr_core::Viewer::File {
                path: RelativePathBuf::from("dir/a.md"),
            },
        )
        .unwrap();
    let state = Arc::new(Mutex::new(state));
    {
        let mut locked = state.lock().unwrap();
        let watcher = GitWatcher::without_filesystem(Arc::downgrade(&state));
        watcher.watch(workspace_id, root.clone(), Vec::new());
        locked.git_watcher = Some(watcher);
    }

    let rename = FileMutation::Rename {
        from: "dir".into(),
        to: "docs".into(),
    };
    let result = condr_core::mutate_file(&root, &rename);
    assert_eq!(result, FileMutationResult::Done { version: None });
    files_mutated(&state, workspace_id, &rename, &result);
    {
        let locked = state.lock().unwrap();
        assert_eq!(
            locked.session.pane(pane_id).unwrap().viewer(),
            Some(&condr_core::Viewer::File {
                path: RelativePathBuf::from("docs/a.md")
            })
        );
        assert!(
            locked
                .events
                .iter()
                .any(|event| matches!(event.event, SessionEvent::LayoutChanged { .. }))
        );
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    while !state
        .lock()
        .unwrap()
        .events
        .iter()
        .any(|event| matches!(event.event, SessionEvent::WorkspaceFilesChanged { .. }))
    {
        assert!(
            Instant::now() < deadline,
            "a mutation must refresh Files without notify"
        );
        thread::sleep(Duration::from_millis(5));
    }

    let watcher = state.lock().unwrap().git_watcher.take().unwrap();
    watcher.shutdown();
    drop(state);
    let _ = std::fs::remove_dir_all(root);
}

/// ADR 0046: the sidebar's refresh button asks for the same forced scan, which publishes
/// `WorkspaceFilesChanged` even when nothing moved and the Workspace is no repository, and
/// tells everyone who asked how it ended: well, with why it failed, or not at all when the
/// Workspace is not watched.
#[test]
fn a_refresh_rescans_the_workspace_and_tells_how_the_scan_ended() {
    let root = std::env::temp_dir().join(format!(
        "condr-server-refresh-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    std::fs::create_dir_all(&root).unwrap();
    let mut state = RuntimeState::new(test_endpoint().as_local_path().unwrap());
    let workspace_id = state.session.create_workspace(root.clone()).unwrap();
    let state = Arc::new(Mutex::new(state));
    let watcher = GitWatcher::without_filesystem(Arc::downgrade(&state));
    watcher.watch(workspace_id, root.clone(), Vec::new());
    let files_changed = || {
        let events = &state.lock().unwrap().events;
        events
            .iter()
            .filter(|event| matches!(event.event, SessionEvent::WorkspaceFilesChanged { .. }))
            .count()
    };
    let patience = Duration::from_secs(5);
    let asked = [(); 2].map(|_| watcher.refresh_and_tell(workspace_id));
    for outcome in asked {
        assert_eq!(outcome.recv_timeout(patience), Ok(Ok(())));
        assert!(
            files_changed() > 0,
            "WorkspaceFilesChanged comes before the answer"
        );
    }

    std::fs::remove_dir_all(&root).unwrap();
    let before = files_changed();
    let failed = watcher.refresh_and_tell(workspace_id);
    let failure = failed.recv_timeout(patience).unwrap().unwrap_err();
    assert!(failure.is(kind::GIT_FAILED), "{failure:?}");
    assert!(failure.message.contains(root.to_str().unwrap()));
    assert_eq!(files_changed(), before);

    let unwatched = watcher.refresh_and_tell(WorkspaceId::from_u64(999));
    assert_eq!(
        unwatched.recv_timeout(patience),
        Err(mpsc::RecvTimeoutError::Disconnected)
    );
    watcher.shutdown();
}

/// ADR 0050: `GitOldFile` answers with the side `GitDiff` compares with, and refuses what
/// `GitDiff` refuses.
#[test]
fn the_old_side_is_heads_text_and_refuses_an_unknown_workspace_or_a_missing_base() {
    let root = std::env::temp_dir().join(format!(
        "condr-server-old-file-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    std::fs::create_dir_all(&root).unwrap();
    run_git(&root, &["init", "-q", "-b", "main"]);
    run_git(&root, &["config", "user.email", "condr@example.com"]);
    run_git(&root, &["config", "user.name", "Condr"]);
    run_git(&root, &["config", "commit.gpgsign", "false"]);
    // Git for Windows turns this on system-wide; the old side's line breaks are the test's.
    run_git(&root, &["config", "core.autocrlf", "false"]);
    std::fs::write(root.join("notes.txt"), "one\n").unwrap();
    run_git(&root, &["add", "notes.txt"]);
    run_git(&root, &["commit", "-q", "-m", "notes"]);
    std::fs::write(root.join("notes.txt"), "two\n").unwrap();

    let (handle, endpoint, thread) = start();
    let connection = ClientConnection::connect(&endpoint, "old-file").unwrap();
    let bootstrap = connection.bootstrap().unwrap().clone();
    let mut stream = connection.into_stream();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let workspace_id = {
        let mut state = handle.state.lock().unwrap();
        let workspace_id = state.session.create_workspace(root.clone()).unwrap();
        let git = discover_repository(&root).unwrap().unwrap();
        state
            .workspace_git
            .insert(workspace_id, vec![RepositoryGit::discovered(git)]);
        workspace_id
    };
    let mut old_file = |request_id, workspace_id, against| {
        condr_core::protocol::write_message(
            &mut stream,
            &ClientMessage::Workspace {
                server_id: bootstrap.server_id,
                session_id: bootstrap.session_id,
                request_id,
                workspace_id,
                request: WorkspaceRequest::GitOldFile {
                    path: "notes.txt".into(),
                    against,
                },
            },
        )
        .unwrap();
        let reply = wait_for_message(
            &mut stream,
            |message| matches!(message, ServerMessage::GitOldFile { request_id: id, .. } if *id == request_id),
        );
        let ServerMessage::GitOldFile { result, .. } = reply else {
            unreachable!("the predicate only accepts GitOldFile");
        };
        result
    };

    assert_eq!(
        old_file(1, workspace_id, DiffBase::Head),
        Ok(condr_core::OldFile::Text("one\n".into()))
    );
    assert_eq!(
        old_file(2, WorkspaceId::from_u64(999), DiffBase::Head),
        Err("unknown Workspace".into())
    );
    assert_eq!(
        old_file(3, workspace_id, DiffBase::MergeBase),
        Err("the Workspace has no base branch".into())
    );

    handle.stop();
    drop(stream);
    thread.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(root);
}

/// ADR 0073: above several repositories, a diff's path picks the repository it lies in,
/// Git History names its repository, and Files dims by the right one's rules.
#[test]
fn the_repository_a_path_or_a_git_history_request_names_answers() {
    let root = std::env::temp_dir().join(format!(
        "condr-server-several-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    for name in ["api", "web"] {
        let repository = root.join(name);
        std::fs::create_dir_all(&repository).unwrap();
        run_git(&repository, &["init", "-q", "-b", "main"]);
        run_git(&repository, &["config", "user.email", "condr@example.com"]);
        run_git(&repository, &["config", "user.name", "Condr"]);
        run_git(&repository, &["config", "commit.gpgsign", "false"]);
        run_git(&repository, &["config", "core.autocrlf", "false"]);
        std::fs::write(repository.join(".gitignore"), format!("{name}.log\n")).unwrap();
        std::fs::write(repository.join("notes.txt"), format!("{name}\n")).unwrap();
        run_git(&repository, &["add", "."]);
        run_git(
            &repository,
            &["commit", "-q", "-m", &format!("{name} notes")],
        );
        std::fs::write(repository.join("notes.txt"), "changed\n").unwrap();
        std::fs::write(repository.join("api.log"), "log\n").unwrap();
    }

    let (handle, endpoint, thread) = start();
    let connection = ClientConnection::connect(&endpoint, "several").unwrap();
    let bootstrap = connection.bootstrap().unwrap().clone();
    let mut stream = connection.into_stream();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let (workspace_id, api_head) = {
        let mut state = handle.state.lock().unwrap();
        let workspace_id = state.session.create_workspace(root.clone()).unwrap();
        let repositories: Vec<RepositoryGit> = workspace_repositories(&root)
            .unwrap()
            .into_iter()
            .map(|repository| RepositoryGit::from_repository(repository, None).unwrap())
            .collect();
        let api_head = repositories[0].repository.head().unwrap().to_owned();
        state.workspace_git.insert(workspace_id, repositories);
        (workspace_id, api_head)
    };
    let (server_id, session_id) = (bootstrap.server_id, bootstrap.session_id);
    let mut ask = |message: ClientMessage| {
        condr_core::protocol::write_message(&mut stream, &message).unwrap();
        wait_for_message(&mut stream, |reply| {
            matches!(
                reply,
                ServerMessage::GitOldFile { request_id: 1, .. }
                    | ServerMessage::GitLog { request_id: 2, .. }
                    | ServerMessage::GitCommit { request_id: 3, .. }
                    | ServerMessage::Directory { request_id: 4, .. }
                    | ServerMessage::GitCommitBranches { request_id: 5, .. }
            )
        })
    };
    let old_file = |ask: &mut dyn FnMut(ClientMessage) -> ServerMessage, path: &str| {
        let ServerMessage::GitOldFile { result, .. } = ask(ClientMessage::Workspace {
            server_id,
            session_id,
            request_id: 1,
            workspace_id,
            request: WorkspaceRequest::GitOldFile {
                path: path.into(),
                against: DiffBase::Head,
            },
        }) else {
            unreachable!("the predicate only accepts replies");
        };
        result
    };
    assert_eq!(
        old_file(&mut ask, "web/notes.txt"),
        Ok(condr_core::OldFile::Text("web\n".into()))
    );
    assert_eq!(
        old_file(&mut ask, "api/notes.txt"),
        Ok(condr_core::OldFile::Text("api\n".into()))
    );
    assert!(old_file(&mut ask, "notes.txt").is_err());

    let log = |ask: &mut dyn FnMut(ClientMessage) -> ServerMessage, repository: &str| {
        let ServerMessage::GitLog { result, .. } = ask(ClientMessage::Workspace {
            server_id,
            session_id,
            request_id: 2,
            workspace_id,
            request: WorkspaceRequest::GitLog {
                from: Vec::new(),
                start: condr_core::LogStart::All,
                filter: condr_core::LogFilter::default(),
                skip: 0,
                limit: 10,
                repository: repository.into(),
            },
        }) else {
            unreachable!("the predicate only accepts replies");
        };
        result
    };
    assert_eq!(
        log(&mut ask, "web").unwrap().commits[0].subject,
        "web notes"
    );
    assert!(log(&mut ask, "").is_err(), "the Root is in no repository");

    let ServerMessage::GitCommitBranches { result, .. } = ask(ClientMessage::Workspace {
        server_id,
        session_id,
        request_id: 5,
        workspace_id,
        request: WorkspaceRequest::GitCommitBranches {
            commit: api_head.clone(),
            repository: "api".into(),
        },
    }) else {
        unreachable!("the predicate only accepts replies");
    };
    assert_eq!(result.unwrap(), ["refs/heads/main"]);

    let ServerMessage::GitCommit { result, .. } = ask(ClientMessage::Workspace {
        server_id,
        session_id,
        request_id: 3,
        workspace_id,
        request: WorkspaceRequest::GitCommit {
            commit: api_head,
            repository: "api".into(),
        },
    }) else {
        unreachable!("the predicate only accepts replies");
    };
    let paths: Vec<String> = result
        .unwrap()
        .changes
        .entries
        .iter()
        .map(|entry| entry.path.to_string())
        .collect();
    assert_eq!(paths, ["api/.gitignore", "api/notes.txt"]);

    let mut api_log_ignored = |directory: &str| {
        let ServerMessage::Directory { result, .. } = ask(ClientMessage::Workspace {
            server_id,
            session_id,
            request_id: 4,
            workspace_id,
            request: WorkspaceRequest::ListDirectory {
                path: directory.into(),
            },
        }) else {
            unreachable!("the predicate only accepts replies");
        };
        let listing = result.unwrap();
        let entry = listing.entries.iter().find(|entry| entry.name == "api.log");
        entry.unwrap().ignored
    };
    assert!(api_log_ignored("api"));
    assert!(!api_log_ignored("web"), "web ignores only web.log");

    handle.stop();
    thread.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(root);
}

/// The Preview Pane's reads and writes (ADR 0018, ADR 0045) and the Root Directory chooser
/// answer through the connection, and a Workspace the Server does not know is refused.
#[test]
fn files_are_read_written_and_browsed_through_the_connection() {
    let root = std::env::temp_dir().join(format!(
        "condr-server-file-requests-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    std::fs::create_dir_all(root.join("dir")).unwrap();
    std::fs::write(root.join("notes.txt"), "one\n").unwrap();

    let (handle, endpoint, thread) = start();
    let connection = ClientConnection::connect(&endpoint, "file-requests").unwrap();
    let bootstrap = connection.bootstrap().unwrap().clone();
    let mut stream = connection.into_stream();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let workspace_id = handle
        .state
        .lock()
        .unwrap()
        .session
        .create_workspace(root.clone())
        .unwrap();
    let (server_id, session_id) = (bootstrap.server_id, bootstrap.session_id);
    let unknown = WorkspaceId::from_u64(999);
    let mut ask = |message: ClientMessage| {
        condr_core::protocol::write_message(&mut stream, &message).unwrap();
        wait_for_message(&mut stream, |reply| {
            matches!(
                reply,
                ServerMessage::FileContent { .. }
                    | ServerMessage::FileMutated { .. }
                    | ServerMessage::BrowsedDirectory { .. }
            )
        })
    };
    let read = |ask: &mut dyn FnMut(ClientMessage) -> ServerMessage, workspace_id| {
        let ServerMessage::FileContent { result, .. } = ask(ClientMessage::Workspace {
            server_id,
            session_id,
            request_id: 1,
            workspace_id,
            request: WorkspaceRequest::ReadFile {
                path: "notes.txt".into(),
            },
        }) else {
            unreachable!("ReadFile is answered with FileContent");
        };
        result
    };
    let Ok(condr_core::FileContent::Text {
        text,
        version: Some(version),
        ..
    }) = read(&mut ask, workspace_id)
    else {
        panic!("notes.txt reads as text that can be saved back");
    };
    assert_eq!(text, "one\n");
    assert_eq!(read(&mut ask, unknown), Err("unknown Workspace".into()));

    let mutate = |ask: &mut dyn FnMut(ClientMessage) -> ServerMessage, workspace_id, base| {
        let ServerMessage::FileMutated { result, .. } = ask(ClientMessage::Workspace {
            server_id,
            session_id,
            request_id: 2,
            workspace_id,
            request: WorkspaceRequest::MutateFile {
                mutation: FileMutation::Write {
                    path: "notes.txt".into(),
                    text: "two\n".into(),
                    base: Some(base),
                },
            },
        }) else {
            unreachable!("MutateFile is answered with FileMutated");
        };
        result
    };
    assert_eq!(
        mutate(&mut ask, workspace_id, version),
        FileMutationResult::Done {
            version: Some(condr_core::file_version(b"two\n"))
        }
    );
    assert_eq!(
        std::fs::read_to_string(root.join("notes.txt")).unwrap(),
        "two\n"
    );
    assert_eq!(
        mutate(&mut ask, workspace_id, version),
        FileMutationResult::Conflict,
        "a write from a version the file no longer has"
    );
    assert_eq!(
        mutate(&mut ask, unknown, version),
        FileMutationResult::Failed("unknown Workspace".into())
    );

    let ServerMessage::BrowsedDirectory { result, .. } = ask(ClientMessage::BrowseDirectory {
        request_id: 3,
        path: root.clone(),
    }) else {
        unreachable!("BrowseDirectory is answered with BrowsedDirectory");
    };
    let names: Vec<String> = result
        .unwrap()
        .listing
        .entries
        .into_iter()
        .map(|entry| entry.name)
        .collect();
    assert_eq!(names, ["dir"], "the chooser lists directories only");

    handle.stop();
    thread.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(root);
}

/// Changes' diffs (ADR 0017, ADR 0046), Create Worktree's branches (ADR 0083) and Remove
/// Worktree's preview (ADR 0085) answer through the connection, and a Workspace the Server
/// does not know is refused.
#[test]
fn diffs_branches_and_a_removal_preview_answer_through_the_connection() {
    let root = std::env::temp_dir().join(format!(
        "condr-server-git-requests-{}-{}",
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
    std::fs::write(root.join("notes.txt"), "two\n").unwrap();

    let (handle, endpoint, thread) = start();
    let connection = ClientConnection::connect(&endpoint, "git-requests").unwrap();
    let bootstrap = connection.bootstrap().unwrap().clone();
    let mut stream = connection.into_stream();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let (workspace_id, head) = {
        let mut state = handle.state.lock().unwrap();
        let workspace_id = state.session.create_workspace(root.clone()).unwrap();
        let git = discover_repository(&root).unwrap().unwrap();
        let head = git.head().unwrap().to_owned();
        state
            .workspace_git
            .insert(workspace_id, vec![RepositoryGit::discovered(git)]);
        (workspace_id, head)
    };
    let (server_id, session_id) = (bootstrap.server_id, bootstrap.session_id);
    let unknown = WorkspaceId::from_u64(999);
    let mut ask = |message: ClientMessage| {
        condr_core::protocol::write_message(&mut stream, &message).unwrap();
        wait_for_message(&mut stream, |reply| {
            matches!(
                reply,
                ServerMessage::GitDiff { .. }
                    | ServerMessage::GitBranches { .. }
                    | ServerMessage::WorktreeRemoval { .. }
            )
        })
    };
    let diff = |ask: &mut dyn FnMut(ClientMessage) -> ServerMessage,
                workspace_id,
                commit: Option<String>| {
        let ServerMessage::GitDiff { result, .. } = ask(ClientMessage::Workspace {
            server_id,
            session_id,
            request_id: 1,
            workspace_id,
            request: WorkspaceRequest::GitDiff {
                path: "notes.txt".into(),
                against: DiffBase::Head,
                full_context: false,
                commit,
            },
        }) else {
            unreachable!("GitDiff is answered with GitDiff");
        };
        result
    };
    let has_hunks = |diff: condr_core::FileDiff| matches!(diff.content, condr_core::FileDiffContent::Text { hunks } if !hunks.is_empty());
    assert!(has_hunks(diff(&mut ask, workspace_id, None).unwrap()));
    assert!(has_hunks(diff(&mut ask, workspace_id, Some(head)).unwrap()));
    assert_eq!(
        diff(&mut ask, unknown, None),
        Err("unknown Workspace".into())
    );

    let branches = |ask: &mut dyn FnMut(ClientMessage) -> ServerMessage, workspace_id| {
        let ServerMessage::GitBranches { result, .. } = ask(ClientMessage::Workspace {
            server_id,
            session_id,
            request_id: 2,
            workspace_id,
            request: WorkspaceRequest::GitBranches {
                fetch: false,
                start: None,
            },
        }) else {
            unreachable!("GitBranches is answered with GitBranches");
        };
        result
    };
    let listed = branches(&mut ask, workspace_id).unwrap();
    assert_eq!(listed.local, ["main"]);
    assert!(listed.remote.is_empty());
    assert_eq!(branches(&mut ask, unknown), Err("unknown Workspace".into()));

    let removal = |ask: &mut dyn FnMut(ClientMessage) -> ServerMessage, workspace_id| {
        let ServerMessage::WorktreeRemoval { result, .. } = ask(ClientMessage::Workspace {
            server_id,
            session_id,
            request_id: 3,
            workspace_id,
            request: WorkspaceRequest::WorktreeRemoval,
        }) else {
            unreachable!("WorktreeRemoval is answered with WorktreeRemoval");
        };
        result
    };
    assert_eq!(
        removal(&mut ask, workspace_id),
        Err("Condr can only remove worktrees it created".into())
    );
    assert_eq!(removal(&mut ask, unknown), Err("unknown Workspace".into()));

    handle.stop();
    thread.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(root);
}

/// A listing that waits on a slow or hung disk leaves the connection free: terminal input
/// and every other request still go through.
#[test]
fn a_listing_held_by_a_slow_disk_leaves_the_connection_free() {
    let root = std::env::temp_dir().join(format!(
        "condr-server-held-listing-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("notes.txt"), "notes\n").unwrap();
    let (handle, endpoint, thread) = start();
    let connection = ClientConnection::connect(&endpoint, "held-listing").unwrap();
    let bootstrap = connection.bootstrap().unwrap().clone();
    let mut stream = connection.into_stream();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let (release, held) = std::sync::mpsc::channel();
    let workspace_id = {
        let mut state = handle.state.lock().unwrap();
        let workspace_id = state.session.create_workspace(root.clone()).unwrap();
        state
            .injected_holds
            .insert(("list-directory", workspace_id.as_u64()), held);
        workspace_id
    };
    let (server_id, session_id) = (bootstrap.server_id, bootstrap.session_id);
    for message in [
        ClientMessage::Workspace {
            server_id,
            session_id,
            request_id: 1,
            workspace_id,
            request: WorkspaceRequest::ListDirectory {
                path: RelativePathBuf::new(),
            },
        },
        ClientMessage::Ping {
            server_id,
            nonce: 7,
        },
    ] {
        condr_core::protocol::write_message(&mut stream, &message).unwrap();
    }
    let first = wait_for_message(&mut stream, |reply| {
        matches!(
            reply,
            ServerMessage::Directory { .. } | ServerMessage::Pong { .. }
        )
    });
    assert!(
        matches!(first, ServerMessage::Pong { nonce: 7, .. }),
        "{first:?}"
    );

    drop(release);
    let ServerMessage::Directory { result, .. } = wait_for_message(&mut stream, |reply| {
        matches!(reply, ServerMessage::Directory { .. })
    }) else {
        unreachable!("ListDirectory is answered with Directory");
    };
    assert_eq!(result.unwrap().entries[0].name, "notes.txt");

    handle.stop();
    thread.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(root);
}
