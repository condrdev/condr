use super::*;
use condr_core::protocol::{
    Answer, Call, CopySelection, Failure, PaneRequest, Request, TerminalCopied, kind,
};

fn apply_for_test(
    state: &mut RuntimeState,
    updates: &mut Vec<mpsc::Receiver<TerminalUpdate>>,
    command: LayoutCommand,
) -> usize {
    let terminal_count_before = state.terminals.len();
    let plan = external_layout_plan(state, &command).unwrap();
    let effect = match plan {
        Some(plan) => {
            let mut prepared = prepare_external_layout(plan).unwrap();
            approve_external_layout(state, &mut prepared).unwrap();
            let prepared = finish_external_layout(prepared, &ShellLaunch::default())
                .unwrap_or_else(|failure| panic!("{}", failure.message));
            apply_prepared_external_layout(state, prepared).unwrap()
        }
        None => apply_layout_command(state, command).unwrap(),
    };
    for (_, _, receiver, _, _, _, _) in effect.started_terminals {
        updates.push(receiver);
    }
    let removed_count = terminal_count_before.saturating_sub(state.terminals.len());
    drop(effect.removed_terminals);
    removed_count
}

#[test]
fn layout_commands_keep_structure_zoom_and_terminals_in_sync() {
    use condr_core::{PaneDirection, PaneLayout, SplitDirection};

    let mut state = RuntimeState::new(test_endpoint().as_local_path().unwrap());
    let mut updates = Vec::new();
    let root = empty_root();

    assert_eq!(
        apply_for_test(
            &mut state,
            &mut updates,
            LayoutCommand::CreateWorkspace {
                name: None,
                root_directory: root.clone(),
            },
        ),
        0
    );
    let workspace_id = state.session.workspaces()[0].id();
    let tab_one = state.session.workspaces()[0].tabs()[0].id();
    let pane_one = state.session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();

    apply_for_test(
        &mut state,
        &mut updates,
        LayoutCommand::CreateTab {
            workspace_id,
            name: None,
            cwd_from: None,
        },
    );
    let tab_two = state.session.workspaces()[0].tabs()[1].id();
    let pane_two = state.session.workspaces()[0].tabs()[1]
        .focused_pane()
        .unwrap()
        .id();
    assert_ne!(tab_one, tab_two);
    assert_ne!(pane_one, pane_two);
    apply_for_test(
        &mut state,
        &mut updates,
        LayoutCommand::RenameWorkspace {
            workspace_id,
            name: "renamed workspace".into(),
        },
    );
    apply_for_test(
        &mut state,
        &mut updates,
        LayoutCommand::RenameTab {
            tab_id: tab_two,
            name: "renamed tab".into(),
        },
    );
    apply_for_test(
        &mut state,
        &mut updates,
        LayoutCommand::SplitPane {
            focus: true,
            pane_id: pane_two,
            direction: SplitDirection::Horizontal,
        },
    );
    let pane_three = state
        .session
        .tab(tab_two)
        .unwrap()
        .focused_pane()
        .unwrap()
        .id();
    apply_for_test(
        &mut state,
        &mut updates,
        LayoutCommand::FocusPane { pane_id: pane_two },
    );
    apply_for_test(
        &mut state,
        &mut updates,
        LayoutCommand::FocusPaneDirection {
            pane_id: pane_two,
            direction: PaneDirection::Right,
        },
    );
    assert_eq!(
        state
            .session
            .tab(tab_two)
            .unwrap()
            .focused_pane()
            .unwrap()
            .id(),
        pane_three
    );
    apply_for_test(
        &mut state,
        &mut updates,
        LayoutCommand::ResizePane {
            pane_id: pane_three,
            direction: PaneDirection::Left,
            amount: 0.05,
        },
    );

    let before_invalid_ratio = state.session.snapshot();
    assert!(
        apply_layout_command(
            &mut state,
            LayoutCommand::SetSplitRatios {
                tab_id: tab_two,
                ratios: Vec::new(),
            },
        )
        .is_err()
    );
    assert_eq!(state.session.snapshot(), before_invalid_ratio);
    apply_for_test(
        &mut state,
        &mut updates,
        LayoutCommand::SetSplitRatios {
            tab_id: tab_two,
            ratios: vec![0.6],
        },
    );
    assert!(matches!(
        state.session.tab(tab_two).unwrap().layout().unwrap(),
        PaneLayout::Split { ratio, .. } if (*ratio - 0.6).abs() < f32::EPSILON
    ));
    apply_for_test(
        &mut state,
        &mut updates,
        LayoutCommand::SwapPane {
            pane_id: pane_three,
            direction: PaneDirection::Left,
        },
    );
    assert!(
        apply_layout_command(
            &mut state,
            LayoutCommand::MovePane {
                pane_id: pane_three,
                target_pane_id: pane_three,
                side: PaneDirection::Down,
            },
        )
        .is_err()
    );
    apply_for_test(
        &mut state,
        &mut updates,
        LayoutCommand::MovePane {
            pane_id: pane_three,
            target_pane_id: pane_two,
            side: PaneDirection::Up,
        },
    );
    assert!(matches!(
        state.session.tab(tab_two).unwrap().layout().unwrap(),
        PaneLayout::Split { direction: SplitDirection::Vertical, first, .. }
            if **first == PaneLayout::Pane(pane_three)
    ));
    apply_for_test(
        &mut state,
        &mut updates,
        LayoutCommand::TogglePaneZoom {
            pane_id: pane_three,
        },
    );
    assert_eq!(state.bootstrap().zoomed_panes, vec![pane_three]);

    apply_for_test(
        &mut state,
        &mut updates,
        LayoutCommand::CreateWorkspace {
            name: None,
            root_directory: root,
        },
    );
    let workspace_two = state.session.workspaces()[1].id();
    apply_for_test(
        &mut state,
        &mut updates,
        LayoutCommand::MoveWorkspace {
            workspace_id: workspace_two,
            target_index: 0,
            pinned: None,
        },
    );
    // Pinning puts the first Workspace back ahead of the second (ADR 0103), and an
    // unpinned one dragged ahead of it stays behind.
    apply_for_test(
        &mut state,
        &mut updates,
        LayoutCommand::PinWorkspace {
            workspace_id,
            pinned: true,
        },
    );
    apply_for_test(
        &mut state,
        &mut updates,
        LayoutCommand::MoveWorkspace {
            workspace_id: workspace_two,
            target_index: 0,
            pinned: None,
        },
    );
    assert_eq!(state.session.workspaces()[0].id(), workspace_id);
    apply_for_test(
        &mut state,
        &mut updates,
        LayoutCommand::PinPane {
            pane_id: pane_three,
            pinned: true,
        },
    );
    assert!(state.session.pane(pane_three).unwrap().pinned());
    let rename = |pane_id| LayoutCommand::RenamePane {
        pane_id,
        name: "review".into(),
    };
    apply_for_test(&mut state, &mut updates, rename(pane_three));
    assert_eq!(
        state.session.pane(pane_three).unwrap().name(),
        Some("review")
    );
    assert!(apply_layout_command(&mut state, rename(PaneId::from_u64(u64::MAX))).is_err());
    assert!(
        apply_layout_command(
            &mut state,
            LayoutCommand::PinPane {
                pane_id: PaneId::from_u64(u64::MAX),
                pinned: true,
            },
        )
        .is_err()
    );
    apply_for_test(
        &mut state,
        &mut updates,
        LayoutCommand::ActivateWorkspace { workspace_id },
    );
    apply_for_test(
        &mut state,
        &mut updates,
        LayoutCommand::MoveTab {
            tab_id: tab_two,
            target_index: 0,
        },
    );
    apply_for_test(
        &mut state,
        &mut updates,
        LayoutCommand::ActivateTab { tab_id: tab_two },
    );

    assert_eq!(state.terminals.len(), 4);
    assert_eq!(
        apply_for_test(
            &mut state,
            &mut updates,
            LayoutCommand::ClosePane {
                pane_id: pane_three,
            },
        ),
        1
    );
    assert_eq!(
        apply_for_test(
            &mut state,
            &mut updates,
            LayoutCommand::CloseTab { tab_id: tab_two },
        ),
        1
    );
    assert_eq!(
        apply_for_test(
            &mut state,
            &mut updates,
            LayoutCommand::CloseWorkspace { workspace_id },
        ),
        1
    );
    assert!(state.session.pane(pane_one).is_none());
    assert_eq!(state.terminals.len(), 1);
    assert_eq!(
        apply_for_test(
            &mut state,
            &mut updates,
            LayoutCommand::CloseWorkspace {
                workspace_id: workspace_two,
            },
        ),
        1
    );
    assert!(state.session.is_empty());
    assert!(state.terminals.is_empty());
    assert!(state.bootstrap().zoomed_panes.is_empty());
    assert!(state.session.tab(tab_one).is_none());
}

/// ADR 0087: a worktree goes in the folder the person chose, and the include file's
/// copies come only when asked for.
#[test]
fn a_worktree_goes_where_it_was_told_and_copies_ignored_files_only_when_asked() {
    let temp = std::env::temp_dir().join(format!(
        "condr-server-worktree-place-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    let repository = temp.join("repository");
    std::fs::create_dir_all(&repository).unwrap();
    run_git(&repository, &["init"]);
    run_git(&repository, &["config", "user.name", "Condr Tests"]);
    run_git(
        &repository,
        &["config", "user.email", "condr@example.invalid"],
    );
    std::fs::write(repository.join(".gitignore"), ".env\n").unwrap();
    run_git(&repository, &["add", ".gitignore"]);
    run_git(&repository, &["commit", "-m", "initial"]);
    std::fs::write(repository.join(".worktreeinclude"), ".env\n").unwrap();
    std::fs::write(repository.join(".env"), "SECRET=1\n").unwrap();

    let mut state = RuntimeState::new(test_endpoint().as_local_path().unwrap());
    state.worktree_root = Some(temp.join("worktrees"));
    let mut updates = Vec::new();
    apply_for_test(
        &mut state,
        &mut updates,
        LayoutCommand::CreateWorkspace {
            name: None,
            root_directory: repository.clone(),
        },
    );
    let parent_workspace_id = state.session.workspaces()[0].id();
    let folder = |name: &str| condr_core::WorktreeFolder {
        location: temp.join("elsewhere"),
        name: name.into(),
    };
    let create = |branch: &str, folder, copy_include| LayoutCommand::CreateWorktree {
        parent_workspace_id,
        branch: branch.into(),
        start: None,
        setup: condr_core::WorktreeSetup::Skip,
        folder,
        copy_include,
        chat: None,
    };
    // The Server joins the name, one plain component, to the location.
    for refused in ["", "..", "a/b", r"a\b", "C:foo"] {
        assert!(
            external_layout_plan(&state, &create("refused", Some(folder(refused)), false)).is_err(),
            "{refused:?}"
        );
    }
    let chosen = temp.join("elsewhere").join("my-folder");
    apply_for_test(
        &mut state,
        &mut updates,
        create("chosen", Some(folder("my-folder")), false),
    );
    let root = state.session.workspaces()[1].root_directory().to_path_buf();
    assert_eq!(root.canonicalize().unwrap(), chosen.canonicalize().unwrap());
    assert!(!root.join(".env").exists(), "nothing copied when not asked");

    apply_for_test(&mut state, &mut updates, create("copied", None, true));
    let root = state.session.workspaces()[2].root_directory().to_path_buf();
    assert!(
        root.canonicalize()
            .unwrap()
            .starts_with(temp.join("worktrees").canonicalize().unwrap()),
        "the Server's rule places one the person did not"
    );
    assert_eq!(
        std::fs::read_to_string(root.join(".env")).unwrap(),
        "SECRET=1\n"
    );
    drop(state);
    drop(updates);
    let _ = std::fs::remove_dir_all(temp);
}

#[test]
fn layout_commands_create_and_remove_a_managed_worktree_without_deleting_its_branch() {
    let temp = std::env::temp_dir().join(format!(
        "condr-server-worktree-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    let repository = temp.join("repository");
    std::fs::create_dir_all(&repository).unwrap();
    run_git(&repository, &["init"]);
    run_git(&repository, &["config", "user.name", "Condr Tests"]);
    run_git(
        &repository,
        &["config", "user.email", "condr@example.invalid"],
    );
    std::fs::write(repository.join("README.md"), "condr\n").unwrap();
    run_git(&repository, &["add", "README.md"]);
    run_git(&repository, &["commit", "-m", "initial"]);

    let mut state = RuntimeState::new(test_endpoint().as_local_path().unwrap());
    state.worktree_root = Some(temp.join("worktrees"));
    let mut updates = Vec::new();
    apply_for_test(
        &mut state,
        &mut updates,
        LayoutCommand::CreateWorkspace {
            name: None,
            root_directory: repository.clone(),
        },
    );
    let parent_workspace_id = state.session.workspaces()[0].id();
    apply_for_test(
        &mut state,
        &mut updates,
        LayoutCommand::CreateWorktree {
            parent_workspace_id,
            branch: "feature/server-flow".into(),
            start: None,
            setup: condr_core::WorktreeSetup::IfApproved,
            folder: None,
            copy_include: true,
            chat: None,
        },
    );

    let child_workspace_id = state.session.workspaces()[1].id();
    let child = state.session.workspace(child_workspace_id).unwrap();
    let child_root = child.root_directory().to_path_buf();
    assert!(child.worktree().unwrap().is_managed());
    assert_eq!(
        state
            .root_repository(child_workspace_id)
            .and_then(|git| git.repository.branch()),
        Some("feature/server-flow")
    );
    // The worktree remembers the branch it forked from, and its commits stay in the base
    // view after they leave the HEAD one (ADR 0034).
    let parent_branch = discover_repository(&repository)
        .unwrap()
        .unwrap()
        .branch()
        .map(str::to_owned);
    assert!(parent_branch.is_some());
    assert_eq!(
        child.worktree().unwrap().base_branch(),
        parent_branch.as_deref()
    );
    std::fs::write(child_root.join("agent.txt"), "work\n").unwrap();
    run_git(&child_root, &["add", "agent.txt"]);
    run_git(&child_root, &["commit", "-m", "agent work"]);
    let recorded = state.recorded_base(child_workspace_id);
    let next = workspace_repositories(&child_root)
        .unwrap()
        .into_iter()
        .map(|repository| RepositoryGit::from_repository(repository, recorded.as_deref()).unwrap())
        .collect();
    apply_workspace_git_refresh(&mut state, child_workspace_id, &child_root, next);
    let snapshot = workspace_git_snapshot(
        child_workspace_id,
        &state.workspace_git[&child_workspace_id],
    );
    let snapshot = snapshot.root_repository().unwrap().clone();
    assert!(snapshot.changes.entries.is_empty());
    let base = snapshot.base.expect("a forked worktree has a base");
    assert_eq!(Some(base.branch.as_str()), parent_branch.as_deref());
    assert_eq!(
        base.changes
            .entries
            .iter()
            .map(|entry| entry.path.as_str())
            .collect::<Vec<_>>(),
        ["agent.txt"]
    );

    assert_eq!(
        apply_for_test(
            &mut state,
            &mut updates,
            LayoutCommand::RemoveWorktree {
                workspace_id: child_workspace_id,
                force: false,
                delete_branch: false,
                teardown: condr_core::protocol::WorktreeTeardown::IfApproved,
            },
        ),
        1
    );
    assert!(!child_root.exists());
    run_git(
        &repository,
        &["show-ref", "--verify", "refs/heads/feature/server-flow"],
    );

    apply_for_test(
        &mut state,
        &mut updates,
        LayoutCommand::CloseWorkspace {
            workspace_id: parent_workspace_id,
        },
    );
    drop(state);
    drop(updates);
    let _ = std::fs::remove_dir_all(temp);
}

#[test]
fn failed_managed_worktree_removal_restarts_its_live_terminals() {
    let temp = std::env::temp_dir().join(format!(
        "condr-server-worktree-recovery-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    let repository = temp.join("repository");
    std::fs::create_dir_all(&repository).unwrap();
    run_git(&repository, &["init"]);
    run_git(&repository, &["config", "user.name", "Condr Tests"]);
    run_git(
        &repository,
        &["config", "user.email", "condr@example.invalid"],
    );
    std::fs::write(repository.join("README.md"), "condr\n").unwrap();
    run_git(&repository, &["add", "README.md"]);
    run_git(&repository, &["commit", "-m", "initial"]);

    let mut state = RuntimeState::new(test_endpoint().as_local_path().unwrap());
    state.worktree_root = Some(temp.join("worktrees"));
    let mut updates = Vec::new();
    apply_for_test(
        &mut state,
        &mut updates,
        LayoutCommand::CreateWorkspace {
            name: None,
            root_directory: repository.clone(),
        },
    );
    let parent_workspace_id = state.session.workspaces()[0].id();
    apply_for_test(
        &mut state,
        &mut updates,
        LayoutCommand::CreateWorktree {
            parent_workspace_id,
            branch: "feature/removal-recovery".into(),
            start: None,
            setup: condr_core::WorktreeSetup::IfApproved,
            folder: None,
            copy_include: true,
            chat: None,
        },
    );
    let child_workspace_id = state.session.workspaces()[1].id();
    let child = state.session.workspace(child_workspace_id).unwrap();
    let child_root = child.root_directory().to_path_buf();
    let pane_id = child.tabs().first().unwrap().focused_pane().unwrap().id();
    let previous_instance = state.terminals.running(pane_id).unwrap().0;

    let command = LayoutCommand::RemoveWorktree {
        workspace_id: child_workspace_id,
        force: false,
        delete_branch: false,
        teardown: condr_core::protocol::WorktreeTeardown::IfApproved,
    };
    let plan = external_layout_plan(&state, &command).unwrap().unwrap();
    let mut prepared = prepare_external_layout(plan).unwrap();
    std::fs::write(child_root.join("became-dirty.txt"), "dirty\n").unwrap();
    approve_external_layout(&mut state, &mut prepared).unwrap();
    assert!(state.terminals.get(pane_id).is_none());
    assert!(state.terminals.running(pane_id).is_none());
    apply_terminal_notices(
        &mut state,
        pane_id,
        TerminalNoticeBatch {
            bells: 1,
            ..TerminalNoticeBatch::default()
        },
    );
    assert!(state.terminals.attention(pane_id));

    let failure = match finish_external_layout(prepared, &ShellLaunch::default()) {
        Ok(_) => panic!("dirty worktree removal unexpectedly succeeded"),
        Err(failure) => failure,
    };
    assert!(failure.message.contains("modified or untracked files"));
    assert_eq!(failure.restarted.len(), 1);
    for (pane_id, runtime, receiver) in failure.restarted {
        let started = state.install_terminal(pane_id, runtime, receiver);
        updates.push(started.2);
    }
    assert!(state.terminals.get(pane_id).is_some());
    assert_ne!(
        state.terminals.running(pane_id).unwrap().0,
        previous_instance
    );
    assert!(state.session.workspace(child_workspace_id).is_some());
    assert!(!state.terminals.attention(pane_id));
    assert!(matches!(
        state.events.back().map(|event| &event.event),
        Some(SessionEvent::TerminalAttentionChanged {
            pane_id: event_pane_id,
            attention: false,
        }) if *event_pane_id == pane_id
    ));

    std::fs::remove_file(child_root.join("became-dirty.txt")).unwrap();
    apply_for_test(
        &mut state,
        &mut updates,
        LayoutCommand::RemoveWorktree {
            workspace_id: child_workspace_id,
            force: false,
            delete_branch: false,
            teardown: condr_core::protocol::WorktreeTeardown::IfApproved,
        },
    );
    apply_for_test(
        &mut state,
        &mut updates,
        LayoutCommand::CloseWorkspace {
            workspace_id: parent_workspace_id,
        },
    );
    drop(state);
    drop(updates);
    let _ = std::fs::remove_dir_all(temp);
}

#[test]
fn stopping_server_rolls_back_a_prepared_worktree() {
    let temp = std::env::temp_dir().join(format!(
        "condr-server-worktree-cancel-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    let repository = temp.join("repository");
    std::fs::create_dir_all(&repository).unwrap();
    run_git(&repository, &["init"]);
    run_git(&repository, &["config", "user.name", "Condr Tests"]);
    run_git(
        &repository,
        &["config", "user.email", "condr@example.invalid"],
    );
    std::fs::write(repository.join("README.md"), "condr\n").unwrap();
    run_git(&repository, &["add", "README.md"]);
    run_git(&repository, &["commit", "-m", "initial"]);

    // A branch that was there already stays; one the creation made goes with its worktree.
    run_git(&repository, &["branch", "feature/kept"]);

    let mut state = RuntimeState::new(test_endpoint().as_local_path().unwrap());
    state.worktree_root = Some(temp.join("worktrees"));
    let parent_workspace_id = state
        .session
        .create_workspace(repository.clone())
        .expect("Workspace capacity");
    for (branch, kept) in [("feature/cancelled", false), ("feature/kept", true)] {
        let command = LayoutCommand::CreateWorktree {
            parent_workspace_id,
            branch: branch.into(),
            start: None,
            setup: condr_core::WorktreeSetup::IfApproved,
            folder: None,
            copy_include: true,
            chat: None,
        };
        let plan = external_layout_plan(&state, &command).unwrap().unwrap();
        let prepared = prepare_external_layout(plan).unwrap();
        let child_root = prepared
            .rollback()
            .expect("expected a prepared worktree")
            .root()
            .to_path_buf();
        assert!(child_root.exists());
        assert_eq!(
            layout_authority_error(&state, state.server_id, state.session_id, true),
            Some("Server is stopping")
        );

        cancel_prepared_external_layout(prepared).unwrap();
        assert!(!child_root.exists());
        let branch_exists = std::process::Command::new("git")
            .arg("-C")
            .arg(&repository)
            .args([
                "show-ref",
                "--verify",
                "--quiet",
                &format!("refs/heads/{branch}"),
            ])
            .status()
            .unwrap()
            .success();
        assert_eq!(branch_exists, kept, "{branch}");
    }

    let _ = std::fs::remove_dir_all(temp);
}

#[test]
fn git_branch_refresh_accepts_activity_from_any_workspace_pane_without_notify() {
    let temp = std::env::temp_dir().join(format!(
        "condr-server-branch-refresh-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    let repository = temp.join("repository");
    std::fs::create_dir_all(&repository).unwrap();
    run_git(&repository, &["init"]);
    run_git(&repository, &["config", "user.name", "Condr Tests"]);
    run_git(
        &repository,
        &["config", "user.email", "condr@example.invalid"],
    );
    std::fs::write(repository.join("README.md"), "condr\n").unwrap();
    run_git(&repository, &["add", "README.md"]);
    run_git(&repository, &["commit", "-m", "initial"]);

    let mut state = RuntimeState::new(test_endpoint().as_local_path().unwrap());
    let workspace_id = state
        .session
        .create_workspace(repository.clone())
        .expect("Workspace capacity");
    let first_pane = state
        .session
        .workspace(workspace_id)
        .unwrap()
        .tabs()
        .first()
        .unwrap()
        .focused_pane()
        .unwrap()
        .id();
    let second_pane = state
        .session
        .split_pane(first_pane, condr_core::SplitDirection::Horizontal, 0.5)
        .unwrap();
    let git = workspace_repositories(&repository).unwrap();
    set_workspace_git(&mut state, workspace_id, git);

    let state = Arc::new(Mutex::new(state));
    {
        let mut locked = state.lock().unwrap();
        let watcher = GitWatcher::without_filesystem(Arc::downgrade(&state));
        watcher.watch(workspace_id, repository.clone(), Vec::new());
        locked.git_watcher = Some(watcher);
    }
    run_git(&repository, &["checkout", "-b", "feature/second-pane"]);
    {
        let locked = state.lock().unwrap();
        let activity = Instant::now();
        locked.request_terminal_git_refresh(second_pane, activity);
        locked.request_terminal_git_refresh(first_pane, activity);
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let refreshed = state
            .lock()
            .unwrap()
            .root_repository(workspace_id)
            .and_then(|git| git.repository.branch())
            == Some("feature/second-pane");
        if refreshed {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "terminal activity must refresh without notify"
        );
        thread::sleep(Duration::from_millis(5));
    }
    let watcher = state.lock().unwrap().git_watcher.take().unwrap();
    watcher.shutdown();
    assert!(
        !state
            .lock()
            .unwrap()
            .events
            .iter()
            .any(|event| { matches!(event.event, SessionEvent::WorkspaceFilesChanged { .. }) }),
        "terminal output alone must not invalidate Files/Preview"
    );
    drop(state);
    let _ = std::fs::remove_dir_all(temp);
}

#[test]
fn opening_an_already_open_worktree_records_parent_membership() {
    let temp = std::env::temp_dir().join(format!(
        "condr-server-open-worktree-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    let repository = temp.join("repository");
    let worktree = temp.join("worktree");
    std::fs::create_dir_all(&repository).unwrap();
    run_git(&repository, &["init"]);
    run_git(&repository, &["config", "user.name", "Condr Tests"]);
    run_git(
        &repository,
        &["config", "user.email", "condr@example.invalid"],
    );
    std::fs::write(repository.join("README.md"), "condr\n").unwrap();
    run_git(&repository, &["add", "README.md"]);
    run_git(&repository, &["commit", "-m", "initial"]);
    run_git(
        &repository,
        &[
            "worktree",
            "add",
            "-b",
            "feature/existing",
            worktree.to_str().unwrap(),
        ],
    );

    let mut state = RuntimeState::new(test_endpoint().as_local_path().unwrap());
    let parent_workspace_id = state
        .session
        .create_workspace(repository.clone())
        .expect("Workspace capacity");
    // The worktree is opened as a folder first, through a link to it where there are links,
    // as macOS's temporary directory is one.
    #[cfg(unix)]
    let opened = {
        let link = temp.join("link");
        std::os::unix::fs::symlink(&worktree, &link).unwrap();
        link
    };
    #[cfg(not(unix))]
    let opened = worktree.clone();
    let mut updates = Vec::new();
    apply_for_test(
        &mut state,
        &mut updates,
        LayoutCommand::CreateWorkspace {
            root_directory: opened.clone(),
            name: None,
        },
    );
    let child_workspace_id = state.session.workspaces()[1].id();
    assert_eq!(
        state.session.workspaces()[1].root_directory(),
        opened,
        "a Workspace keeps the path it was opened at"
    );
    assert!(
        state
            .session
            .workspace(child_workspace_id)
            .unwrap()
            .worktree()
            .is_none()
    );

    apply_for_test(
        &mut state,
        &mut updates,
        LayoutCommand::OpenWorktree {
            parent_workspace_id,
            root_directory: worktree,
        },
    );
    let association = state
        .session
        .workspace(child_workspace_id)
        .unwrap()
        .worktree()
        .unwrap();
    assert_eq!(association.parent_workspace_id(), parent_workspace_id);
    assert_eq!(association.parent_root_directory(), repository);
    assert!(!association.is_managed());
    assert_eq!(
        state.session.workspaces().len(),
        2,
        "the open folder is the worktree's Workspace, not one more"
    );
    assert_eq!(
        state
            .session
            .workspace(child_workspace_id)
            .unwrap()
            .root_directory(),
        opened
    );

    drop(state);
    let _ = std::fs::remove_dir_all(temp);
}

#[test]
fn pane_terminal_survives_disconnect_and_reconnects_with_live_state() {
    use condr_core::{TerminalPosition, TerminalScroll, TerminalSide};

    let (handle, endpoint, thread) = start();
    let first_connection = ClientConnection::connect(&endpoint, "first-terminal").unwrap();
    let first_bootstrap = first_connection.bootstrap().unwrap().clone();
    let server_id = first_bootstrap.server_id;
    let session_id = first_bootstrap.session_id;
    let mut first = first_connection.into_stream();
    first
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    subscribe(&mut first, session_id, first_bootstrap.sequence);
    condr_core::protocol::write_message(
        &mut first,
        &ClientMessage::Layout {
            server_id,
            session_id,
            request_id: 1,
            command: LayoutCommand::CreateWorkspace {
                name: None,
                root_directory: empty_root(),
            },
        },
    )
    .unwrap();
    let message = wait_for_message(&mut first, |message| {
        matches!(
            message,
            ServerMessage::Event {
                event: SessionEvent::LayoutChanged { .. },
                ..
            }
        )
    });
    let ServerMessage::Event { sequence, .. } = message else {
        unreachable!("predicate only accepts LayoutChanged events");
    };
    assert_layout_applied(&mut first, server_id, session_id, 1, sequence);
    let pane_id = handle.state.lock().unwrap().session.workspaces()[0].tabs()[0]
        .focused_pane()
        .unwrap()
        .id();
    let pid_command = if cfg!(windows) {
        "Write-Output ('condr-' + 'pid=' + $PID)\r"
    } else {
        "printf 'condr-%s=%s\\n' pid $$\r"
    };
    send_terminal(
        &mut first,
        server_id,
        session_id,
        pane_id,
        TerminalCommand::Text(pid_command.into()),
    );
    // Read from the Server: a full frame that arrived before LayoutApplied was skipped
    // with it, and the deltas after it have no base here. The view it last published,
    // which a reconnect's bootstrap carries: the VT's own text can be ahead of it.
    let deadline = Instant::now() + Duration::from_secs(10);
    let first_text = loop {
        let text = handle
            .state
            .lock()
            .unwrap()
            .terminals
            .view(pane_id)
            .map(|latest| view_text(&latest.view))
            .unwrap_or_default();
        if text.contains("condr-pid=") {
            break text;
        }
        assert!(Instant::now() < deadline, "the shell never printed its pid");
        thread::sleep(Duration::from_millis(20));
    };
    let first_pid = marker_value(&first_text, "condr-pid=");
    let snapshot_before_disconnect = handle.snapshot();
    drop(first);
    thread::sleep(Duration::from_millis(30));

    let second_connection = ClientConnection::connect(&endpoint, "second-terminal").unwrap();
    let second_bootstrap = second_connection.bootstrap().unwrap().clone();
    assert_eq!(second_bootstrap.snapshot, snapshot_before_disconnect);
    let terminal = second_bootstrap
        .terminals
        .iter()
        .find(|terminal| terminal.pane_id == pane_id)
        .expect("reconnect bootstrap contains the live Pane");
    assert!(!terminal.exited);
    assert!(view_text(terminal.view.as_ref().unwrap()).contains("condr-pid="));

    let mut second = second_connection.into_stream();
    second
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    condr_core::protocol::write_message(
        &mut second,
        &ClientMessage::Subscribe {
            session_id,
            after_sequence: second_bootstrap.sequence,
        },
    )
    .unwrap();
    wait_for_message(&mut second, |message| {
        matches!(message, ServerMessage::Subscribed { .. })
    });
    let mut second_terminal_views = second_bootstrap
        .terminals
        .iter()
        .map(|terminal| (terminal.pane_id, terminal.view.clone().unwrap()))
        .collect();

    let reconnect_command = if cfg!(windows) {
        "Write-Output ('reconnect-' + 'pid=' + $PID)\r"
    } else {
        "printf 'reconnect-%s=%s\\n' pid $$\r"
    };
    send_terminal(
        &mut second,
        server_id,
        session_id,
        pane_id,
        TerminalCommand::Text(reconnect_command.into()),
    );
    let reconnect_view = wait_for_terminal_text(
        &mut second,
        &mut second_terminal_views,
        pane_id,
        "reconnect-pid=",
    );
    assert_eq!(
        marker_value(&view_text(&reconnect_view), "reconnect-pid="),
        first_pid
    );

    if cfg!(windows) {
        handle.stop();
        drop(second);
        thread.join().unwrap().unwrap();
        return;
    }

    send_terminal(
        &mut second,
        server_id,
        session_id,
        pane_id,
        TerminalCommand::Paste("printf reconnect-ok\n".into()),
    );
    wait_for_terminal_text(
        &mut second,
        &mut second_terminal_views,
        pane_id,
        "reconnect-ok",
    );
    send_terminal(
        &mut second,
        server_id,
        session_id,
        pane_id,
        TerminalCommand::Resize(TerminalSize::new(10, 40)),
    );
    // A resize reaches the PTY on its own thread, so typed text can overtake it. The
    // frame at the new size is published only after the PTY has it.
    wait_for_terminal(&mut second, &mut second_terminal_views, pane_id, |view| {
        (view.size.rows, view.size.columns) == (10, 40)
    });
    send_terminal(
        &mut second,
        server_id,
        session_id,
        pane_id,
        TerminalCommand::Text("stty size\r".into()),
    );
    wait_for_terminal_text(&mut second, &mut second_terminal_views, pane_id, "10 40");
    send_terminal(
        &mut second,
        server_id,
        session_id,
        pane_id,
        TerminalCommand::Text(
            "i=1; while [ $i -le 20 ]; do echo line-$i; i=$((i+1)); done\r".into(),
        ),
    );
    wait_for_terminal_text(&mut second, &mut second_terminal_views, pane_id, "line-20");
    thread::sleep(Duration::from_millis(50));
    send_terminal(
        &mut second,
        server_id,
        session_id,
        pane_id,
        TerminalCommand::Scroll(TerminalScroll::Top),
    );
    let scrolled = wait_for_terminal(&mut second, &mut second_terminal_views, pane_id, |view| {
        view.display_offset > 0
    });
    // The first row with text: a copy drops trailing spaces, and bash 3.2 on macOS
    // starts with a blank line.
    let first_four = |row| {
        (0..4)
            .filter_map(|column| scrolled.cell(row, column))
            .map(|cell| cell.text.as_str())
            .collect::<String>()
    };
    let row = (0..scrolled.size.rows)
        .find(|row| !first_four(*row).trim().is_empty())
        .expect("the scrolled view shows text");
    let expected = first_four(row).trim_end().to_owned();
    let selection = Some(condr_core::TerminalSelection {
        start: TerminalPosition {
            row,
            column: 0,
            side: TerminalSide::Left,
        },
        end: TerminalPosition {
            row,
            column: 3,
            side: TerminalSide::Right,
        },
        display_offset: scrolled.display_offset,
    });
    let mut copy = |id, pane_id| {
        let request = Request::from(PaneRequest::CopySelection(CopySelection {
            pane_id,
            selection,
        }));
        condr_core::protocol::write_message(
            &mut second,
            &ClientMessage::Call(Call {
                id,
                server_id,
                session_id,
                request: request.clone(),
            }),
        )
        .unwrap();
        let ServerMessage::Reply(reply) = wait_for_message(
            &mut second,
            |message| matches!(message, ServerMessage::Reply(reply) if reply.id == id),
        ) else {
            unreachable!("the predicate takes only a Reply");
        };
        let Answer::CopySelection { outcome, .. } = request.answer(id, reply.outcome) else {
            unreachable!("a request is answered by its own method");
        };
        outcome
    };
    assert_eq!(
        copy(1, pane_id),
        Ok(TerminalCopied {
            pane_id,
            text: Some(expected.clone()),
        })
    );
    assert_eq!(
        copy(2, PaneId::from_u64(999)),
        Err(Failure::new(kind::PANE_NOT_FOUND, "unknown Pane"))
    );
    // A 0.3.5 Client asks with a terminal command and hears its own reply, compat(0.3.5).
    send_terminal(
        &mut second,
        server_id,
        session_id,
        pane_id,
        TerminalCommand::Copy { selection },
    );
    let copied = wait_for_message(
        &mut second,
        |message| matches!(message, ServerMessage::TerminalCopied { pane_id: copied_pane, .. } if *copied_pane == pane_id),
    );
    assert!(matches!(
        copied,
        ServerMessage::TerminalCopied { text: Some(text), .. } if text == expected
    ));

    // Input as a Call is answered once the terminal took it, or with why it did not.
    let mut admin = ClientConnection::connect_overview(&endpoint, "input").unwrap();
    let typed = |text: &str| TerminalCommand::Text(text.into());
    let commands = vec![typed("echo in-"), typed("order\r")];
    assert_eq!(admin.send_input(pane_id, commands).unwrap(), Ok(()));
    // The output's row: a long prompt wraps the echoed command.
    wait_for_terminal_text(
        &mut second,
        &mut second_terminal_views,
        pane_id,
        "\nin-order",
    );
    assert_eq!(
        admin
            .send_input(PaneId::from_u64(999), vec![typed("ls")])
            .unwrap(),
        Err(Failure::new(kind::PANE_NOT_FOUND, "unknown Pane"))
    );
    drop(admin);

    handle.stop();
    drop(second);
    thread.join().unwrap().unwrap();
}

/// A run configuration's command typed into its Tab runs there until its shell says it
/// ended, though the shell tells its start a moment later: another start of one that may
/// run several times takes a Tab of its own (ADR 0088).
#[cfg(unix)]
#[test]
fn a_typed_run_keeps_its_tab_until_its_shell_says_it_ended() {
    use crate::server::pane_input::InputKind;

    let root = std::env::temp_dir().join(format!(
        "condr-server-run-typed-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(
        root.join("condr.toml"),
        "[run]\ntick = { command = \"sleep 60\", parallel = true }\n",
    )
    .unwrap();
    let mut state = RuntimeState::new(test_endpoint().as_local_path().unwrap());
    let mut updates = Vec::new();
    apply_for_test(
        &mut state,
        &mut updates,
        LayoutCommand::CreateWorkspace {
            name: None,
            root_directory: root.clone(),
        },
    );
    let workspace_id = state.session.workspaces()[0].id();
    let run = LayoutCommand::RunCommand {
        workspace_id,
        name: "tick".into(),
        command: "sleep 60".into(),
        approve: true,
        restart: false,
    };
    let run_panes = |state: &RuntimeState| -> Vec<PaneId> {
        state.session.workspaces()[0]
            .tabs()
            .iter()
            .filter(|tab| tab.run() == Some("tick"))
            .filter_map(|tab| Some(tab.focused_pane()?.id()))
            .collect()
    };
    apply_for_test(&mut state, &mut updates, run.clone());
    let [pane_id] = run_panes(&state)[..] else {
        panic!("one run Tab")
    };
    // Its shell took the command; the start it tells a moment later has not come.
    state.terminals.remove_input(pane_id, InputKind::Run);
    state.terminals.run_typed(pane_id, 0);
    apply_for_test(&mut state, &mut updates, run.clone());
    assert_eq!(run_panes(&state).len(), 2, "several may run at once");

    state
        .terminals
        .get(pane_id)
        .unwrap()
        .execute(TerminalCommand::Text(
            "printf '\\033]133;C\\007\\033]133;D;0\\007'\r".into(),
        ))
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while state.terminals.runs_command(pane_id) {
        assert!(Instant::now() < deadline, "the shell never said it ended");
        thread::sleep(Duration::from_millis(20));
    }
    apply_for_test(&mut state, &mut updates, run);
    assert_eq!(run_panes(&state).len(), 2, "the ended one runs it again");
    assert!(state.terminals.has_input(pane_id, InputKind::Run));
    let _ = std::fs::remove_dir_all(root);
}
