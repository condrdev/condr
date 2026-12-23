use super::*;
use condr_core::protocol::{Answer, Failure, RefreshWorkspace, kind};

/// The Changes view lists the real Server's status for a repository Workspace, a click
/// opens the Diff Pane through the Server, and the Diff Pane shows the file's hunks once the
/// Server answers (ADR 0017).
#[test]
fn changes_sidebar_lists_the_repository_and_opens_one_diff_pane() {
    let _serial_guard = acquire_visual_test_lock();
    let directory = TestDirectory::new("gui-changes");
    let repository = directory.0.clone();
    run_git(&repository, ["init", "-q", "-b", "main"]);
    run_git(&repository, ["config", "user.email", "condr@example.com"]);
    run_git(&repository, ["config", "user.name", "Condr"]);
    run_git(&repository, ["config", "commit.gpgsign", "false"]);
    std::fs::write(repository.join("notes.txt"), "alpha\nbeta\n").unwrap();
    run_git(&repository, ["add", "notes.txt"]);
    run_git(&repository, ["commit", "-q", "-m", "notes"]);
    std::fs::write(repository.join("notes.txt"), "alpha\nBETA\ngamma\n").unwrap();
    std::fs::write(repository.join("fresh.txt"), "new\n").unwrap();

    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|window, cx| _ = window.draw(cx));
    assert!(
        window.debug_bounds("condr-right-sidebar").is_none(),
        "the right sidebar starts closed on a fresh config"
    );
    // Without a Workspace there is nothing to review: no strip of views either.
    assert!(window.debug_bounds("right-sidebar-strip").is_none());

    let button = window
        .debug_bounds("open-project")
        .expect("new workspace button should be rendered");
    window.simulate_click(button.center(), Modifiers::default());
    assert!(window.did_prompt_for_paths());
    let selected_root = repository.clone();
    window.simulate_path_prompt_response(move |_| Some(vec![selected_root]));
    assert!(wait_until(window, |window| {
        window.read(|app| {
            view.read(app)
                .active_session()
                .is_some_and(|session| !session.workspaces().is_empty())
        })
    }));
    // A Workspace brings the strip of views to the window's right edge but does not open
    // the sidebar; the user does, and the column then sits beside the strip with its
    // header in the title bar above it, edge on edge (ADR 0076).
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.debug_bounds("condr-right-sidebar").is_none());
    assert!(window.debug_bounds("right-sidebar-header").is_none());
    let strip = window.debug_bounds("right-sidebar-strip").unwrap();
    let window_width = window.update(|window, _| window.viewport_size().width);
    assert_eq!(strip.right(), window_width);
    let open_changes = |window: &mut VisualTestContext| {
        let button = window.debug_bounds("right-sidebar-changes").unwrap();
        window.simulate_click(button.center(), Modifiers::default());
        window.run_until_parked();
        settle_sidebars(window, &view);
    };
    open_changes(window);
    assert!(window.debug_bounds("condr-right-sidebar").is_some());
    let column = window.debug_bounds("condr-right-sidebar-column").unwrap();
    let header = window.debug_bounds("right-sidebar-header").unwrap();
    assert_eq!(column.right(), strip.left());
    assert_eq!(
        header.left(),
        column.left(),
        "the header {header:?} tops the column"
    );
    assert!(header.bottom() <= column.top());
    // The button of the view shown closes the sidebar, and opens it again.
    open_changes(window);
    assert!(window.debug_bounds("condr-right-sidebar").is_none());
    assert!(window.debug_bounds("right-sidebar-header").is_none());
    open_changes(window);
    assert!(window.debug_bounds("condr-right-sidebar").is_some());

    // The Server scans the repository off its own lock and publishes the list.
    assert!(
        wait_until(window, |window| {
            window.update(|window, cx| _ = window.draw(cx));
            window.debug_bounds("change-notes.txt").is_some()
                && window.debug_bounds("change-fresh.txt").is_some()
        }),
        "both the modified and the untracked file should be listed"
    );
    assert!(window.debug_bounds("changes-tracked").is_some());
    assert!(window.debug_bounds("changes-untracked").is_some());

    // Refresh asks the Server to rescan, and spins until its `WorkspaceFilesChanged`
    // arrives (ADR 0046).
    let refresh = window
        .debug_bounds("right-sidebar-refresh")
        .expect("the sidebar header should offer Refresh");
    assert!(header.contains(&refresh.center()));
    assert!(
        window.debug_bounds("right-sidebar-git-history").is_some(),
        "a repository with a commit has Git History"
    );
    let diffs_generation = |window: &mut VisualTestContext| {
        window.read(|app| view.read(app).connection(1).unwrap().diffs.generation())
    };
    let before = diffs_generation(window);
    window.simulate_click(refresh.center(), Modifiers::default());
    // The click runs the window until idle, and the Server can answer within that, so
    // the spinner may already be gone here. What only an asked-for rescan does is end
    // the refresh and drop the shown diffs; the five-second timeout drops nothing.
    assert!(
        wait_until(window, |window| {
            window.read(|app| view.read(app).right_sidebar.refreshing.is_empty())
                && diffs_generation(window) > before
        }),
        "the click should start a refresh that the Server's rescan ends"
    );

    let changes = window.debug_bounds("condr-right-sidebar-column").unwrap();
    let row = window.debug_bounds("change-notes.txt").unwrap();
    assert!(
        row.left() >= changes.left() && row.right() <= changes.right() + px(1.),
        "rows live inside the sidebar column: {row:?} vs {changes:?}"
    );

    // Clicking a file opens the Workspace's Diff Pane on the Server and presents it.
    window.simulate_click(row.center(), Modifiers::default());
    assert!(
        wait_until(window, |window| {
            window.read(|app| {
                view.read(app)
                    .presented()
                    .is_some_and(|(_, session, _, tab_id)| {
                        tab_viewer(session, tab_id)
                            .and_then(|viewer| viewer.path().map(ToString::to_string))
                            .as_deref()
                            == Some("notes.txt")
                            && tab_viewer(session, tab_id)
                                .is_some_and(|viewer| viewer.kind() == ViewerKind::Diff)
                    })
            })
        }),
        "the Diff Pane should become the shown Tab"
    );
    assert!(
        wait_until(window, |window| {
            window.update(|window, cx| _ = window.draw(cx));
            window.debug_bounds("diff-body").is_some()
        }),
        "the Server's diff should reach the Diff Pane"
    );
    let workspace_id = window.read(|app| {
        view.read(app)
            .active_session()
            .unwrap()
            .workspaces()
            .first()
            .unwrap()
            .id()
    });
    let tab_count = window.read(|app| {
        view.read(app)
            .active_session()
            .unwrap()
            .workspaces()
            .first()
            .unwrap()
            .tabs()
            .len()
    });
    assert_eq!(tab_count, 2, "one terminal Tab and one Diff Pane");

    // "Show File" opens the Preview Pane at the new-file line last clicked in the diff:
    // the hunk is " alpha", "-beta", "+BETA", "+gamma", so a click on the old side's
    // "beta" lands on "BETA", the second line of the file.
    window.update(|_, cx| {
        view.update(cx, |view, _| {
            let viewer = view
                .diff_pane
                .viewers
                .values_mut()
                .next()
                .expect("one Diff Pane viewer");
            viewer.clicked = Some(gpui_kit::component::diff::DiffLinePosition::new(
                crate::app::diff_pane::PATCH_PATH,
                gpui_kit::component::diff::DiffSide::Original,
                2,
            ));
        });
    });
    let show_file = window
        .debug_bounds("diff-show-file")
        .expect("the Diff Pane header should offer Show File");
    window.simulate_click(show_file.center(), Modifiers::default());
    assert!(
        wait_until(window, |window| {
            window.update(|window, cx| _ = window.draw(cx));
            window.update(|_, cx| {
                let view = view.read(cx);
                view.presented().is_some_and(|(_, session, _, tab_id)| {
                    tab_viewer(session, tab_id)
                        .and_then(|viewer| viewer.path().map(ToString::to_string))
                        .as_deref()
                        == Some("notes.txt")
                        && tab_viewer(session, tab_id)
                            .is_some_and(|viewer| viewer.kind() == ViewerKind::File)
                }) && view.preview_pane.editors.values().any(|editor| {
                    let state = editor.state.read(cx);
                    state.value().contains("BETA") && state.cursor_position().line == 1
                })
            })
        }),
        "the Preview Pane should show notes.txt with its cursor on BETA"
    );
    let tab_count = window.read(|app| {
        view.read(app)
            .active_session()
            .unwrap()
            .workspace(workspace_id)
            .unwrap()
            .tabs()
            .len()
    });
    assert_eq!(tab_count, 3, "the Preview Pane sits beside the Diff Pane");
    // Back to the Diff Pane for the rest.
    let row = window.debug_bounds("change-notes.txt").unwrap();
    window.simulate_click(row.center(), Modifiers::default());
    assert!(wait_until(window, |window| {
        window.read(|app| {
            view.read(app)
                .presented()
                .is_some_and(|(_, session, _, tab_id)| {
                    tab_viewer(session, tab_id)
                        .is_some_and(|viewer| viewer.kind() == ViewerKind::Diff)
                })
        })
    }));

    // A second file retargets the same Tab rather than adding one.
    let fresh = window.debug_bounds("change-fresh.txt").unwrap();
    window.simulate_click(fresh.center(), Modifiers::default());
    assert!(wait_until(window, |window| {
        window.read(|app| {
            view.read(app).active_session().is_some_and(|session| {
                viewer_path(session, workspace_id, ViewerKind::Diff).as_deref() == Some("fresh.txt")
                    && session.workspace(workspace_id).unwrap().tabs().len() == 3
            })
        })
    }));
    // And its diff replaces the first one's after that single click.
    assert!(
        wait_until(window, |window| {
            window.update(|window, cx| _ = window.draw(cx));
            window.update(|_, cx| {
                view.read(cx)
                    .diff_pane
                    .viewers
                    .values()
                    .any(|viewer| viewer.patch.contains("+new") && !viewer.patch.contains("BETA"))
            })
        }),
        "the retargeted Diff Pane should show the second file's hunks"
    );
    // It is coloured by the file's language, and by the code theme Settings picks.
    let painted = window.update(|_, cx| {
        let view = view.read(cx);
        let viewer = view.diff_pane.viewers.values().next().unwrap();
        assert_eq!(viewer.state.read(cx).files()[0].language().as_ref(), "txt");
        viewer.highlighter.clone()
    });
    window.update(|_, cx| crate::app::syntax::set_code_theme("Solarized Light".into(), cx));
    window.update(|_, cx| {
        let view = view.read(cx);
        let viewer = view.diff_pane.viewers.values().next().unwrap();
        assert!(!std::sync::Arc::ptr_eq(&viewer.highlighter, &painted));
        assert!(std::sync::Arc::ptr_eq(
            &viewer.highlighter,
            &crate::app::syntax::diff_highlighter(cx)
        ));
    });

    // The shown view's button hides the sidebar.
    let toggle = window.debug_bounds("right-sidebar-changes").unwrap();
    window.simulate_click(toggle.center(), Modifiers::default());
    window.run_until_parked();
    settle_sidebars(window, &view);
    assert!(window.debug_bounds("condr-right-sidebar").is_none());

    // A refresh that fails ends its spinner with its answer and says why; one whose
    // Workspace was closed meanwhile says nothing. Last, as the toast covers the buttons.
    for (kind, reported) in [
        (kind::WORKSPACE_NOT_FOUND, None),
        (kind::GIT_FAILED, Some("no scan")),
    ] {
        window.update(|_, cx| {
            view.update(cx, |this, cx| {
                let spinner = gpui_kit::Task::ready(());
                let refreshing = &mut this.right_sidebar.refreshing;
                refreshing.insert((1, workspace_id), spinner);
                let answer = Answer::RefreshWorkspace {
                    id: 1,
                    request: RefreshWorkspace { workspace_id },
                    outcome: Err(Failure::new(kind, "no scan")),
                };
                let generation = this.connection(1).unwrap().connect_generation;
                this.handle_incoming(1, generation, Incoming::Answer(answer), cx);
                assert!(this.right_sidebar.refreshing.is_empty());
                assert_eq!(this.last_error.as_deref(), reported);
            });
        });
    }
}

/// Changes' toolbar folds and unfolds the whole tree, and Locate in Files opens Files on the
/// file the Diff Pane shows: its directories unfolded, its row selected and scrolled into
/// view until a click in Files lets it go (ADR 0102).
#[test]
fn the_changes_toolbar_folds_the_tree_and_locates_a_file_in_files() {
    let _serial_guard = acquire_visual_test_lock();
    let directory = TestDirectory::new("gui-changes-locate");
    let repository = directory.0.clone();
    run_git(&repository, ["init", "-q", "-b", "main"]);
    run_git(&repository, ["config", "user.email", "condr@example.com"]);
    run_git(&repository, ["config", "user.name", "Condr"]);
    run_git(&repository, ["config", "commit.gpgsign", "false"]);
    // Enough files sorting before it that the located row starts below the sidebar's fold.
    std::fs::create_dir_all(repository.join("zz/deep")).unwrap();
    for index in 0..80 {
        std::fs::write(repository.join(format!("zz/deep/a{index:02}.txt")), "x\n").unwrap();
    }
    std::fs::write(repository.join("zz/deep/notes.txt"), "alpha\n").unwrap();
    run_git(&repository, ["add", "-A"]);
    run_git(&repository, ["commit", "-q", "-m", "files"]);
    std::fs::write(repository.join("zz/deep/notes.txt"), "alpha\nbeta\n").unwrap();

    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|window, cx| _ = window.draw(cx));
    let button = window.debug_bounds("open-project").unwrap();
    window.simulate_click(button.center(), Modifiers::default());
    let selected_root = repository.clone();
    window.simulate_path_prompt_response(move |_| Some(vec![selected_root]));
    assert!(wait_until(window, |window| {
        window.read(|app| {
            view.read(app)
                .active_session()
                .is_some_and(|session| !session.workspaces().is_empty())
        })
    }));
    window.update(|window, cx| _ = window.draw(cx));
    let toggle = window.debug_bounds("right-sidebar-changes").unwrap();
    window.simulate_click(toggle.center(), Modifiers::default());
    settle_sidebars(window, &view);
    let change = "change-zz/deep/notes.txt";
    assert!(wait_until(window, |window| {
        window.update(|window, cx| _ = window.draw(cx));
        window.debug_bounds(change).is_some()
    }));

    // Collapse All folds the lone chain's row; Expand All unfolds it again.
    let collapse = window.debug_bounds("changes-collapse-all").unwrap();
    window.simulate_click(collapse.center(), Modifiers::default());
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.debug_bounds(change).is_none());
    assert!(window.debug_bounds("changes-tracked-dir-zz/deep").is_some());
    let expand = window.debug_bounds("changes-expand-all").unwrap();
    window.simulate_click(expand.center(), Modifiers::default());
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.debug_bounds(change).is_some());

    // Locate in Files waits for a file the Diff Pane shows.
    let locate = window.debug_bounds("changes-locate").unwrap();
    window.simulate_click(locate.center(), Modifiers::default());
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.debug_bounds("condr-files-list").is_none());
    let row = window.debug_bounds(change).unwrap();
    window.simulate_click(row.center(), Modifiers::default());
    assert!(wait_until(window, |window| {
        window.read(|app| !view.read(app).diff_pane.viewers.is_empty())
    }));
    window.update(|window, cx| _ = window.draw(cx));
    let locate = window.debug_bounds("changes-locate").unwrap();
    window.simulate_click(locate.center(), Modifiers::default());

    let file = "file-zz/deep/notes.txt";
    assert!(
        wait_until(window, |window| {
            window.update(|window, cx| _ = window.draw(cx));
            let sidebar = window.debug_bounds("condr-right-sidebar");
            let row = window.debug_bounds(file);
            sidebar.zip(row).is_some_and(|(sidebar, row)| {
                row.top() >= sidebar.top() && row.bottom() <= sidebar.bottom()
            })
        }),
        "Files unfolds to the file and scrolls it into view"
    );
    let (key, workspace_id) = window.read(|app| {
        let view = view.read(app);
        (
            view.active_connection().unwrap().key,
            view.active_session().unwrap().workspaces()[0].id(),
        )
    });
    window.read(|app| {
        let files = &view.read(app).right_sidebar.files;
        assert!(
            files
                .expanded_dirs
                .contains(&(key, workspace_id, "zz/deep".into()))
        );
        assert_eq!(
            files
                .located
                .get(&(key, workspace_id))
                .map(|located| located.path.as_str()),
            Some("zz/deep/notes.txt")
        );
    });

    // A click in Files lets the located file go.
    let row = window.debug_bounds("file-zz/deep/a79.txt").unwrap();
    window.simulate_click(row.center(), Modifiers::default());
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.read(|app| {
        !view
            .read(app)
            .right_sidebar
            .files
            .located
            .contains_key(&(key, workspace_id))
    }));
}

/// The Changes header switches a Workspace between `HEAD` and its base, and the Diff Pane
/// follows: a committed file is only in the base list (ADR 0034).
#[test]
fn the_changes_comparison_switches_between_head_and_the_base_branch() {
    let _serial_guard = acquire_visual_test_lock();
    let directory = TestDirectory::new("gui-changes-base");
    let repository = directory.0.clone();
    run_git(&repository, ["init", "-q", "-b", "main"]);
    run_git(&repository, ["config", "user.email", "condr@example.com"]);
    run_git(&repository, ["config", "user.name", "Condr"]);
    run_git(&repository, ["config", "commit.gpgsign", "false"]);
    std::fs::write(repository.join("notes.txt"), "alpha\n").unwrap();
    run_git(&repository, ["add", "notes.txt"]);
    run_git(&repository, ["commit", "-q", "-m", "notes"]);
    run_git(&repository, ["switch", "-q", "-c", "feature"]);
    std::fs::write(repository.join("committed.txt"), "agent\n").unwrap();
    run_git(&repository, ["add", "committed.txt"]);
    run_git(&repository, ["commit", "-q", "-m", "agent work"]);

    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|window, cx| _ = window.draw(cx));
    let button = window.debug_bounds("open-project").unwrap();
    window.simulate_click(button.center(), Modifiers::default());
    let selected_root = repository.clone();
    window.simulate_path_prompt_response(move |_| Some(vec![selected_root]));
    assert!(wait_until(window, |window| {
        window.read(|app| {
            view.read(app)
                .active_session()
                .is_some_and(|session| !session.workspaces().is_empty())
        })
    }));
    window.update(|window, cx| _ = window.draw(cx));
    let toggle = window.debug_bounds("right-sidebar-changes").unwrap();
    window.simulate_click(toggle.center(), Modifiers::default());
    settle_sidebars(window, &view);

    // Against HEAD the commit left nothing; the base the Server found is local `main`.
    assert!(
        wait_until(window, |window| {
            window.update(|window, cx| _ = window.draw(cx));
            window.read(|app| {
                view.read(app)
                    .active_connection()
                    .and_then(|connection| connection.model.workspace_git().values().next())
                    .and_then(|git| git.root_repository()?.base.as_ref())
                    .is_some_and(|base| base.branch == "main")
            })
        }),
        "the Server should report the base branch"
    );
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.debug_bounds("changes-comparison").is_some());
    assert!(window.debug_bounds("change-committed.txt").is_none());

    // The menu item calls this; GPUI's test window cannot address a popup menu's rows.
    let (key, workspace_id) = window.read(|app| {
        let view = view.read(app);
        let session = view.active_session().unwrap();
        (
            view.active_connection().unwrap().key,
            session.workspaces()[0].id(),
        )
    });
    let compare_view = view.clone();
    let compare = move |window: &mut gpui_kit::Window, against, cx: &mut gpui_kit::App| {
        compare_view.update(cx, |view, cx| {
            view.compare_changes_against(key, workspace_id, against, window, cx);
        });
    };
    window.update(|window, cx| compare(window, condr_core::protocol::DiffBase::MergeBase, cx));
    assert!(
        wait_until(window, |window| {
            window.update(|window, cx| _ = window.draw(cx));
            window.debug_bounds("change-committed.txt").is_some()
        }),
        "the committed file should be listed against the base"
    );

    // The Diff Pane asks for the same side.
    let row = window.debug_bounds("change-committed.txt").unwrap();
    window.simulate_click(row.center(), Modifiers::default());
    assert!(
        wait_until(window, |window| {
            window.update(|window, cx| _ = window.draw(cx));
            window.update(|_, cx| {
                view.read(cx)
                    .diff_pane
                    .viewers
                    .values()
                    .any(|viewer| viewer.patch.contains("+agent"))
            })
        }),
        "the Diff Pane should show the committed file against the base"
    );
    assert!(window.debug_bounds("diff-comparison").is_some());

    // Back to HEAD: the file has no changes there.
    window.update(|window, cx| compare(window, condr_core::protocol::DiffBase::Head, cx));
    assert!(
        wait_until(window, |window| {
            window.update(|window, cx| _ = window.draw(cx));
            window.debug_bounds("change-committed.txt").is_none()
                && window.read(|app| {
                    view.read(app).diff_pane.viewers.values().all(|viewer| {
                        viewer.content == crate::app::diff_pane::DiffContent::Unchanged
                    })
                })
        }),
        "against HEAD the committed file is unchanged"
    );
}

/// A directory with a tracked change and an untracked file is a row in two sections.
/// Each row folds on its own.
#[test]
fn a_directory_listed_in_two_sections_folds_from_either_row() {
    let _serial_guard = acquire_visual_test_lock();
    let directory = TestDirectory::new("gui-changes-dup");
    let repository = directory.0.clone();
    std::fs::create_dir_all(repository.join("src/app")).unwrap();
    run_git(&repository, ["init", "-q", "-b", "main"]);
    run_git(&repository, ["config", "user.email", "condr@example.com"]);
    run_git(&repository, ["config", "user.name", "Condr"]);
    run_git(&repository, ["config", "commit.gpgsign", "false"]);
    std::fs::write(repository.join("src/app/a.txt"), "alpha\n").unwrap();
    run_git(&repository, ["add", "src/app/a.txt"]);
    run_git(&repository, ["commit", "-q", "-m", "a"]);
    std::fs::write(repository.join("src/app/a.txt"), "ALPHA\n").unwrap();
    std::fs::write(repository.join("src/app/b.txt"), "new\n").unwrap();

    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|window, cx| _ = window.draw(cx));
    let button = window.debug_bounds("open-project").unwrap();
    window.simulate_click(button.center(), Modifiers::default());
    let selected_root = repository.clone();
    window.simulate_path_prompt_response(move |_| Some(vec![selected_root]));
    assert!(wait_until(window, |window| {
        window.read(|app| {
            view.read(app)
                .active_session()
                .is_some_and(|session| !session.workspaces().is_empty())
        })
    }));
    window.update(|window, cx| _ = window.draw(cx));
    let toggle = window.debug_bounds("right-sidebar-changes").unwrap();
    window.simulate_click(toggle.center(), Modifiers::default());
    window.run_until_parked();
    settle_sidebars(window, &view);
    assert!(wait_until(window, |window| {
        window.update(|window, cx| _ = window.draw(cx));
        window.debug_bounds("change-src/app/a.txt").is_some()
            && window.debug_bounds("change-src/app/b.txt").is_some()
    }));

    let row = window
        .debug_bounds("changes-untracked-dir-src/app")
        .unwrap();
    window.simulate_click(row.center(), Modifiers::default());
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    assert!(
        window.debug_bounds("change-src/app/b.txt").is_none(),
        "clicking the Untracked src/app row should fold it"
    );
    assert!(
        window.debug_bounds("change-src/app/a.txt").is_some(),
        "the Tracked src/app row stays open"
    );
}

/// A diff that changes under the Diff Pane, as when an Agent edits the file, keeps the
/// line at its top instead of returning to the start.
#[test]
fn a_changed_diff_keeps_the_line_at_its_top() {
    use crate::app::diff_pane::PATCH_PATH;
    use gpui_kit::component::diff::{DiffLinePosition, DiffSide};

    let _serial_guard = acquire_visual_test_lock();
    let directory = TestDirectory::new("gui-diff-top-line");
    let repository = directory.0.clone();
    run_git(&repository, ["init", "-q", "-b", "main"]);
    let lines = |count: u32| {
        (1..=count)
            .map(|n| format!("line {n}\n"))
            .collect::<String>()
    };
    std::fs::write(repository.join("long.txt"), lines(200)).unwrap();

    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|window, cx| _ = window.draw(cx));
    let button = window.debug_bounds("open-project").unwrap();
    window.simulate_click(button.center(), Modifiers::default());
    let selected_root = repository.clone();
    window.simulate_path_prompt_response(move |_| Some(vec![selected_root]));
    assert!(wait_until(window, |window| {
        window.read(|app| {
            view.read(app)
                .active_session()
                .is_some_and(|session| !session.workspaces().is_empty())
        })
    }));
    window.update(|window, cx| _ = window.draw(cx));
    let toggle = window.debug_bounds("right-sidebar-changes").unwrap();
    window.simulate_click(toggle.center(), Modifiers::default());
    window.run_until_parked();
    settle_sidebars(window, &view);
    assert!(wait_until(window, |window| {
        window.update(|window, cx| _ = window.draw(cx));
        window.debug_bounds("change-long.txt").is_some()
    }));
    let row = window.debug_bounds("change-long.txt").unwrap();
    window.simulate_click(row.center(), Modifiers::default());
    let shows = |window: &mut VisualTestContext, added: &str| {
        wait_until(window, |window| {
            window.update(|window, cx| _ = window.draw(cx));
            window.read(|app| {
                let viewers = &view.read(app).diff_pane.viewers;
                viewers.values().any(|viewer| viewer.patch.contains(added))
            })
        })
    };
    assert!(shows(window, "+line 200\n"), "the Diff Pane shows the file");

    let line = |number| DiffLinePosition::new(PATCH_PATH, DiffSide::Modified, number);
    let state = window.read(|app| {
        let viewers = &view.read(app).diff_pane.viewers;
        viewers.values().next().unwrap().state.clone()
    });
    window.update(|_, cx| state.update(cx, |state, cx| state.scroll_to_line(line(120), cx)));
    window.update(|window, cx| _ = window.draw(cx));
    let top = |window: &mut VisualTestContext| {
        window.read(|app| state.read(app).top_visible_line(DiffSide::Modified))
    };
    assert_eq!(top(window), Some(line(120)));

    std::fs::write(repository.join("long.txt"), lines(201)).unwrap();
    assert!(
        shows(window, "+line 201\n"),
        "the Diff Pane follows the file"
    );
    assert_eq!(top(window), Some(line(120)), "the diff kept its place");
}

/// Clicking another file while the Diff Pane shows one folds the new file's unchanged lines
/// too: the line the old file was at is no place in the new one.
#[test]
fn another_file_in_the_diff_pane_keeps_its_unchanged_lines_folded() {
    use gpui_kit::component::diff::DiffSide;

    let _serial_guard = acquire_visual_test_lock();
    let directory = TestDirectory::new("gui-diff-retarget");
    let repository = directory.0.clone();
    run_git(&repository, ["init", "-q", "-b", "main"]);
    run_git(&repository, ["config", "user.email", "condr@example.com"]);
    run_git(&repository, ["config", "user.name", "Condr"]);
    run_git(&repository, ["config", "commit.gpgsign", "false"]);
    let lines = |changed: u32| {
        (1..=200)
            .map(|n| match n == changed {
                true => format!("CHANGED {n}\n"),
                false => format!("line {n}\n"),
            })
            .collect::<String>()
    };
    std::fs::write(repository.join("a.txt"), lines(0)).unwrap();
    std::fs::write(repository.join("b.txt"), lines(0)).unwrap();
    run_git(&repository, ["add", "."]);
    run_git(&repository, ["commit", "-q", "-m", "files"]);
    // a.txt's diff opens at line 1; b.txt's first change is far below it.
    std::fs::write(repository.join("a.txt"), lines(1)).unwrap();
    std::fs::write(repository.join("b.txt"), lines(150)).unwrap();

    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|window, cx| _ = window.draw(cx));
    let button = window.debug_bounds("open-project").unwrap();
    window.simulate_click(button.center(), Modifiers::default());
    let selected_root = repository.clone();
    window.simulate_path_prompt_response(move |_| Some(vec![selected_root]));
    assert!(wait_until(window, |window| {
        window.read(|app| {
            view.read(app)
                .active_session()
                .is_some_and(|session| !session.workspaces().is_empty())
        })
    }));
    window.update(|window, cx| _ = window.draw(cx));
    let toggle = window.debug_bounds("right-sidebar-changes").unwrap();
    window.simulate_click(toggle.center(), Modifiers::default());
    window.run_until_parked();
    settle_sidebars(window, &view);
    assert!(wait_until(window, |window| {
        window.update(|window, cx| _ = window.draw(cx));
        window.debug_bounds("change-a.txt").is_some()
            && window.debug_bounds("change-b.txt").is_some()
    }));
    let shows = |window: &mut VisualTestContext, added: &str| {
        wait_until(window, |window| {
            window.update(|window, cx| _ = window.draw(cx));
            window.read(|app| {
                let viewers = &view.read(app).diff_pane.viewers;
                viewers.values().any(|viewer| viewer.patch.contains(added))
            })
        })
    };
    let top = |window: &mut VisualTestContext| {
        window.read(|app| {
            let viewers = &view.read(app).diff_pane.viewers;
            let state = &viewers.values().next().unwrap().state;
            state
                .read(app)
                .top_visible_line(DiffSide::Modified)
                .map(|line| line.line())
        })
    };

    let row = window.debug_bounds("change-a.txt").unwrap();
    window.simulate_click(row.center(), Modifiers::default());
    assert!(shows(window, "+CHANGED 1\n"), "the Diff Pane shows a.txt");
    assert_eq!(top(window), Some(1));

    let row = window.debug_bounds("change-b.txt").unwrap();
    window.simulate_click(row.center(), Modifiers::default());
    assert!(shows(window, "+CHANGED 150\n"), "the Diff Pane shows b.txt");
    window.update(|window, cx| _ = window.draw(cx));
    assert!(
        top(window).is_some_and(|line| line > 100),
        "b.txt's lines above its change stay folded, not unfolded at line 1: {:?}",
        top(window)
    );
}

/// Git History lists the real Server's commits, a commit unfolds into its files, a file opens
/// in the Diff Pane as that commit changed it, and a new commit appears on its own (ADR 0046).
#[test]
fn git_history_lists_commits_and_shows_one_commits_file_in_the_diff_pane() {
    let _serial_guard = acquire_visual_test_lock();
    let directory = TestDirectory::new("gui-git-history");
    let repository = directory.0.clone();
    run_git(&repository, ["init", "-q", "-b", "main"]);
    run_git(&repository, ["config", "user.email", "condr@example.com"]);
    run_git(&repository, ["config", "user.name", "Condr"]);
    run_git(&repository, ["config", "commit.gpgsign", "false"]);
    std::fs::write(repository.join("notes.txt"), "alpha\nbeta\n").unwrap();
    run_git(&repository, ["add", "notes.txt"]);
    run_git(&repository, ["commit", "-q", "-m", "first"]);
    std::fs::write(repository.join("notes.txt"), "alpha\nBETA\n").unwrap();
    run_git(
        &repository,
        ["commit", "-q", "-am", "second\n\nUppercase the beta."],
    );
    let short_head = |repository: &std::path::Path| {
        let output = std::process::Command::new("git")
            .arg("-C")
            .arg(repository)
            .args(["rev-parse", "--short=7", "HEAD"])
            .output()
            .unwrap();
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    let second = short_head(&repository);
    // `main` tracks an `origin/main` one commit behind it, so Git History shows `↑1`.
    run_git(&repository, ["remote", "add", "origin", "."]);
    run_git(
        &repository,
        ["update-ref", "refs/remotes/origin/main", "HEAD~1"],
    );
    run_git(&repository, ["branch", "-q", "-u", "origin/main"]);
    // Uncommitted, so the Diff Pane first shows notes.txt from the working tree.
    std::fs::write(repository.join("notes.txt"), "alpha\nBETA\ngamma\n").unwrap();

    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|window, cx| _ = window.draw(cx));
    let button = window.debug_bounds("open-project").unwrap();
    window.simulate_click(button.center(), Modifiers::default());
    let selected_root = repository.clone();
    window.simulate_path_prompt_response(move |_| Some(vec![selected_root]));
    assert!(wait_until(window, |window| {
        window.read(|app| {
            view.read(app)
                .active_session()
                .is_some_and(|session| !session.workspaces().is_empty())
        })
    }));
    window.update(|window, cx| _ = window.draw(cx));
    let toggle = window.debug_bounds("right-sidebar-changes").unwrap();
    window.simulate_click(toggle.center(), Modifiers::default());
    settle_sidebars(window, &view);
    assert!(wait_until(window, |window| {
        window.update(|window, cx| _ = window.draw(cx));
        window.debug_bounds("change-notes.txt").is_some()
    }));
    let change = window.debug_bounds("change-notes.txt").unwrap();
    window.simulate_click(change.center(), Modifiers::default());
    assert!(
        wait_until(window, |window| {
            window.read(|app| {
                view.read(app)
                    .diff_pane
                    .viewers
                    .values()
                    .any(|viewer| viewer.patch.contains("+gamma"))
            })
        }),
        "the Diff Pane first shows the working tree"
    );

    // The button appears once the Server's Git snapshot names `HEAD`.
    assert!(
        wait_until(window, |window| {
            window.update(|window, cx| _ = window.draw(cx));
            window.debug_bounds("right-sidebar-git-history").is_some()
        }),
        "a Server that sends HEAD offers Git History"
    );
    let tab = window.debug_bounds("right-sidebar-git-history").unwrap();
    window.simulate_click(tab.center(), Modifiers::default());
    // `debug_bounds` takes a static name.
    let commit_row: &'static str = format!("commit-{second}").leak();
    assert!(
        wait_until(window, |window| {
            window.update(|window, cx| _ = window.draw(cx));
            window.debug_bounds(commit_row).is_some()
        }),
        "Git History lists the latest commit"
    );
    assert!(
        window.debug_bounds("git-history-upstream").is_some(),
        "Git History shows how far the branch is ahead of its upstream"
    );

    // Selecting asks for the commit's files, listed below; one of them opens in the Diff Pane.
    let row = window.debug_bounds(commit_row).unwrap();
    window.simulate_click(row.center(), Modifiers::default());
    let file_row: &'static str = format!("commit-file-{second}-notes.txt").leak();
    assert!(
        wait_until(window, |window| {
            window.update(|window, cx| _ = window.draw(cx));
            window.debug_bounds(file_row).is_some()
        }),
        "a selected commit lists its files"
    );
    let file = window.debug_bounds(file_row).unwrap();
    window.simulate_click(file.center(), Modifiers::default());
    assert!(
        wait_until(window, |window| {
            window.update(|window, cx| _ = window.draw(cx));
            window.debug_bounds("diff-commit-header").is_some()
                && window.read(|app| {
                    view.read(app).diff_pane.viewers.values().any(|viewer| {
                        viewer.patch.contains("-beta") && viewer.patch.contains("+BETA")
                    })
                })
        }),
        "the same path's Diff Pane switches to the file as the commit changed it"
    );
    assert!(window.read(|app| {
        view.read(app)
            .diff_pane
            .viewers
            .values()
            .all(|viewer| !viewer.patch.contains("gamma"))
    }));
    assert!(window.debug_bounds("diff-copy-commit").is_some());
    let message = window.debug_bounds("diff-commit-message").unwrap();
    window.simulate_click(message.center(), Modifiers::default());
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.debug_bounds("diff-commit-body").is_some());

    // Locate in Files finds the file the Diff Pane shows; Git History is a click away again.
    let locate = window.debug_bounds("git-history-locate").unwrap();
    window.simulate_click(locate.center(), Modifiers::default());
    assert!(
        wait_until(window, |window| {
            window.update(|window, cx| _ = window.draw(cx));
            window.debug_bounds("file-notes.txt").is_some()
        }),
        "Locate in Files opens Files on the commit's file"
    );
    let tab = window.debug_bounds("right-sidebar-git-history").unwrap();
    window.simulate_click(tab.center(), Modifiers::default());
    window.update(|window, cx| _ = window.draw(cx));

    // Another click on the commit lets it go, and its files go with it.
    let row = window.debug_bounds(commit_row).unwrap();
    window.simulate_click(row.center(), Modifiers::default());
    window.update(|window, cx| _ = window.draw(cx));
    assert!(
        window.debug_bounds(file_row).is_none(),
        "a second click hides the commit's files"
    );

    // A commit made elsewhere moves HEAD, and Git History lists it without a refresh.
    run_git(&repository, ["commit", "-q", "-am", "third"]);
    let third: &'static str = format!("commit-{}", short_head(&repository)).leak();
    assert!(
        wait_until(window, |window| {
            window.update(|window, cx| _ = window.draw(cx));
            window.debug_bounds(third).is_some() && window.debug_bounds(commit_row).is_some()
        }),
        "a new commit should appear above the others"
    );
}

/// A Workspace above several repositories lists each one's changes under a node of its own,
/// and Git History shows the repository its menu picks (ADR 0073).
#[test]
fn a_workspace_above_several_repositories_shows_each_one() {
    let _serial_guard = acquire_visual_test_lock();
    let directory = TestDirectory::new("gui-several");
    let root = directory.0.clone();
    let mut heads = Vec::new();
    for name in ["api", "web"] {
        let repository = root.join(name);
        std::fs::create_dir_all(&repository).unwrap();
        run_git(&repository, ["init", "-q", "-b", "main"]);
        run_git(&repository, ["config", "user.email", "condr@example.com"]);
        run_git(&repository, ["config", "user.name", "Condr"]);
        run_git(&repository, ["config", "commit.gpgsign", "false"]);
        std::fs::write(repository.join("notes.txt"), "alpha\n").unwrap();
        run_git(&repository, ["add", "notes.txt"]);
        // Its own message, so the two commits differ even within one second.
        run_git(&repository, ["commit", "-q", "-m", name]);
        std::fs::write(repository.join("notes.txt"), "beta\n").unwrap();
        let output = std::process::Command::new("git")
            .arg("-C")
            .arg(&repository)
            .args(["rev-parse", "--short=7", "HEAD"])
            .output()
            .unwrap();
        let head = String::from_utf8(output.stdout).unwrap().trim().to_owned();
        // `debug_bounds` takes a static name.
        heads.push(&*format!("commit-{head}").leak());
    }

    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|window, cx| _ = window.draw(cx));
    let button = window.debug_bounds("open-project").unwrap();
    window.simulate_click(button.center(), Modifiers::default());
    let selected_root = root.clone();
    window.simulate_path_prompt_response(move |_| Some(vec![selected_root]));
    assert!(wait_until(window, |window| {
        window.read(|app| {
            view.read(app)
                .active_session()
                .is_some_and(|session| !session.workspaces().is_empty())
        })
    }));
    window.update(|window, cx| _ = window.draw(cx));
    let toggle = window.debug_bounds("right-sidebar-changes").unwrap();
    window.simulate_click(toggle.center(), Modifiers::default());
    assert!(
        wait_until(window, |window| {
            window.update(|window, cx| _ = window.draw(cx));
            window.debug_bounds("change-api/notes.txt").is_some()
                && window.debug_bounds("change-web/notes.txt").is_some()
        }),
        "each repository's change is listed, named from the Root"
    );
    // A click while the sidebar still slides lands where the node no longer is.
    settle_sidebars(window, &view);
    assert!(window.debug_bounds("changes-tracked-dir-web").is_some());

    // A node folds its repository's tree and no other.
    let node = window.debug_bounds("changes-tracked-dir-api").unwrap();
    window.simulate_click(node.center(), Modifiers::default());
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.debug_bounds("change-api/notes.txt").is_none());
    assert!(window.debug_bounds("change-web/notes.txt").is_some());

    // Git History opens on the first repository; its menu shows another's commits.
    let tab = window.debug_bounds("right-sidebar-git-history").unwrap();
    window.simulate_click(tab.center(), Modifiers::default());
    assert!(
        wait_until(window, |window| {
            window.update(|window, cx| _ = window.draw(cx));
            window.debug_bounds(heads[0]).is_some()
        }),
        "Git History lists api's commit"
    );
    assert!(window.debug_bounds("git-history-repository").is_some());
    let (key, workspace_id) = window.read(|app| {
        let view = view.read(app);
        let session = view.active_session().unwrap();
        (
            view.active_connection().unwrap().key,
            session.workspaces()[0].id(),
        )
    });
    // The menu item calls this; GPUI's test window cannot address a popup menu's rows.
    window.update(|_, cx| {
        view.update(cx, |view, cx| {
            view.choose_git_history_repository(key, workspace_id, "web".into(), cx);
        });
    });
    assert!(
        wait_until(window, |window| {
            window.update(|window, cx| _ = window.draw(cx));
            window.debug_bounds(heads[1]).is_some() && window.debug_bounds(heads[0]).is_none()
        }),
        "Git History lists web's commit instead"
    );

    // A Root that is a repository itself shows its own changes beside the ones under it,
    // and Git History's menu offers each.
    run_git(&root, ["init", "-q", "-b", "main"]);
    std::fs::write(root.join("root.txt"), "root\n").unwrap();
    let tab = window.debug_bounds("right-sidebar-changes").unwrap();
    window.simulate_click(tab.center(), Modifiers::default());
    window.update(|window, cx| _ = window.draw(cx));
    let refresh = window.debug_bounds("right-sidebar-refresh").unwrap();
    window.simulate_click(refresh.center(), Modifiers::default());
    assert!(
        wait_until(window, |window| {
            window.update(|window, cx| _ = window.draw(cx));
            window.debug_bounds("change-root.txt").is_some()
                && window.debug_bounds("change-web/notes.txt").is_some()
        }),
        "the Root's own change is listed beside the ones under it"
    );
    assert!(window.debug_bounds("changes-tracked-dir-web").is_some());
    // As IntelliJ does, the Root's own is a node too, which folds its files alone.
    let node = window.debug_bounds("changes-untracked-dir-").unwrap();
    window.simulate_click(node.center(), Modifiers::default());
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.debug_bounds("change-root.txt").is_none());
    assert!(window.debug_bounds("change-web/notes.txt").is_some());
    let tab = window.debug_bounds("right-sidebar-git-history").unwrap();
    window.simulate_click(tab.center(), Modifiers::default());
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.debug_bounds("git-history-repository").is_some());
}
