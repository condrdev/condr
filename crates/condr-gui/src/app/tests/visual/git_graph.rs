use super::*;
use gpui_kit::{Bounds, Focusable as _, Pixels};

fn double_click(window: &mut VisualTestContext, bounds: Bounds<Pixels>) {
    let position = bounds.center();
    for click_count in [1, 2] {
        window.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position,
            modifiers: Modifiers::default(),
            click_count,
            first_mouse: false,
        });
        window.simulate_event(MouseUpEvent {
            button: MouseButton::Left,
            position,
            modifiers: Modifiers::default(),
            click_count,
        });
    }
}

/// A window that read `state` at start, on a fresh Server, showing Git Graph for
/// `repository` as Git History's header opens it, with its Workspace, Tab and Pane.
fn open_git_graph<'a>(
    cx: &'a mut TestAppContext,
    repository: &std::path::Path,
    state: gui_state::LoadedState,
) -> (
    Entity<Condr>,
    &'a mut VisualTestContext,
    TestServer,
    (WorkspaceId, TabId, PaneId),
) {
    cx.update(gpui_kit::init);
    cx.update(crate::app::startup::bind_keys);
    let (server, endpoint) = start_server();
    let (view, window) = connected_condr_at(cx, endpoint, state);
    assert!(wait_until(window, |window| {
        window.read(|app| {
            view.read(app)
                .connection(1)
                .is_some_and(ServerConnection::can_mutate)
        })
    }));
    window.update(|window, cx| _ = window.draw(cx));
    let button = window.debug_bounds("open-project").unwrap();
    window.simulate_click(button.center(), Modifiers::default());
    let selected_root = repository.to_path_buf();
    window.simulate_path_prompt_response(move |_| Some(vec![selected_root]));
    assert!(wait_until(window, |window| {
        window.update(|window, cx| _ = window.draw(cx));
        window.debug_bounds("right-sidebar-git-history").is_some()
    }));
    let history = window.debug_bounds("right-sidebar-git-history").unwrap();
    window.simulate_click(history.center(), Modifiers::default());
    settle_sidebars(window, &view);
    let open = window
        .debug_bounds("right-sidebar-git-graph")
        .expect("Git History's header opens Git Graph");
    window.simulate_click(open.center(), Modifiers::default());

    // The Server makes the Pane, in a Tab of its own, and this window shows it.
    let graph = |window: &mut VisualTestContext| {
        window.read(|app| {
            view.read(app).active_session().and_then(|session| {
                let workspace_id = session.workspaces()[0].id();
                let (tab, pane) = session.viewer_pane(workspace_id, ViewerKind::GitGraph)?;
                Some((workspace_id, tab.id(), pane.id()))
            })
        })
    };
    assert!(wait_until(window, |window| graph(window).is_some()));
    let graph = graph(window).unwrap();
    (view, window, server, graph)
}

/// The side columns open as wide as the GUI state file says, keep their widths as the
/// window resizes while the commits take the difference, and a drag is what the file
/// keeps next; the details keep their height under the files (ADR 0081).
#[test]
fn git_graph_columns_keep_their_widths_and_remember_a_drag() {
    let _serial_guard = acquire_visual_test_lock();
    let directory = TestDirectory::new("gui-git-graph-columns");
    let repository = directory.0.clone();
    run_git(&repository, ["init", "-q", "-b", "main"]);
    run_git(&repository, ["config", "user.email", "condr@example.com"]);
    run_git(&repository, ["config", "user.name", "Condr"]);
    run_git(&repository, ["config", "commit.gpgsign", "false"]);
    std::fs::write(repository.join("notes.txt"), "alpha\n").unwrap();
    run_git(&repository, ["add", "notes.txt"]);
    run_git(&repository, ["commit", "-q", "-m", "first"]);
    let state = gui_state::LoadedState {
        path: None,
        state: gui_state::GuiState {
            git_graph: crate::app::git_graph::GitGraphLayout {
                branches_width: Some(240.),
                commit_width: Some(360.),
                details_height: Some(200.),
            },
            ..gui_state::GuiState::default()
        },
    };

    let mut cx = TestAppContext::single();
    let (view, window, _server, (_, _, pane_id)) = open_git_graph(&mut cx, &repository, state);
    let widths = |window: &mut VisualTestContext| {
        window.update(|window, cx| _ = window.draw(cx));
        let graph = window.debug_bounds("git-graph").unwrap();
        let branches = window.debug_bounds("git-graph-branches").unwrap();
        let commit = window.debug_bounds("git-graph-commit").unwrap();
        (
            f32::from(branches.size.width),
            f32::from(commit.left() - branches.right()),
            f32::from(commit.size.width),
            f32::from(graph.size.width),
        )
    };
    let near = |actual: f32, expected: f32| (actual - expected).abs() <= 2.;
    assert!(wait_until(window, |window| {
        let (branches, _, commit, _) = widths(window);
        near(branches, 240.) && near(commit, 360.)
    }));
    let (_, commits, _, graph) = widths(window);
    assert!(near(commits, graph - 600.), "the commits take the rest");

    let viewport = window.update(|window, _| window.viewport_size());
    window.simulate_resize(size(viewport.width + px(400.), viewport.height));
    // The Dock lays out from the frame before, so the Pane takes a few frames to reach
    // its width; a drag pressed before then would count the rest of that move.
    let mut last = None;
    assert!(wait_until(window, |window| {
        let now = widths(window);
        let settled = now.3 > graph + 100. && last == Some(now);
        last = Some(now);
        settled
    }));
    let (branches, commits_wider, commit, graph_wider) = widths(window);
    assert!(
        near(branches, 240.) && near(commit, 360.),
        "{branches} {commit}"
    );
    assert!(near(commits_wider - commits, graph_wider - graph));

    // Dragging the right column's edge 100 px to the left widens it, for the next Git Graph.
    let edge = window.debug_bounds("git-graph-commit").unwrap();
    let press = point(edge.left(), edge.center().y);
    let to = point(press.x - px(100.), press.y);
    window.simulate_mouse_down(press, MouseButton::Left, Modifiers::default());
    for _ in 0..2 {
        window.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
        window.run_until_parked();
        window.update(|window, cx| _ = window.draw(cx));
    }
    window.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    let saved = window.read(|app| view.read(app).collect_state().git_graph);
    assert!(
        saved.commit_width.is_some_and(|width| near(width, 460.)),
        "{saved:?}"
    );
    assert!(saved.branches_width.is_some_and(|width| near(width, 240.)));

    // A selected commit shows its details as high as the file said.
    let table = window
        .read(|app| view.read(app).git_graph_table(1, pane_id))
        .unwrap();
    window.update(|_, cx| table.update(cx, |table, cx| table.set_selected_row(0, cx)));
    assert!(wait_until(window, |window| {
        window.update(|window, cx| _ = window.draw(cx));
        window
            .debug_bounds("git-graph-details")
            .is_some_and(|details| near(details.size.height.into(), 200.))
    }));
}

/// Git Graph opens from Git History's header as a Tab of its own on `HEAD`'s commits,
/// filters by a branch double-clicked in its tree or picked from its menu, by every branch
/// once that filter is cleared, and by text on Enter, steps to a parent with Right, shows a
/// selected commit's files and details, a double-clicked file in the Diff Pane beside it,
/// and copies the selected commit's id with Copy (ADR 0078, ADR 0079).
#[test]
fn git_graph_lists_every_branch_filters_and_opens_a_commits_file() {
    let _serial_guard = acquire_visual_test_lock();
    let directory = TestDirectory::new("gui-git-graph");
    let repository = directory.0.clone();
    run_git(&repository, ["init", "-q", "-b", "main"]);
    run_git(&repository, ["config", "user.email", "condr@example.com"]);
    run_git(&repository, ["config", "user.name", "Condr"]);
    run_git(&repository, ["config", "commit.gpgsign", "false"]);
    std::fs::write(repository.join("notes.txt"), "alpha\n").unwrap();
    run_git(&repository, ["add", "notes.txt"]);
    run_git(&repository, ["commit", "-q", "-m", "first"]);
    run_git(&repository, ["checkout", "-q", "-b", "feature"]);
    std::fs::write(repository.join("feature.txt"), "work\n").unwrap();
    run_git(&repository, ["add", "feature.txt"]);
    run_git(&repository, ["commit", "-q", "-m", "feature work"]);
    run_git(&repository, ["checkout", "-q", "main"]);
    std::fs::write(repository.join("notes.txt"), "alpha\nbeta\n").unwrap();
    run_git(&repository, ["commit", "-q", "-am", "second"]);
    run_git(
        &repository,
        [
            "merge",
            "-q",
            "--no-ff",
            "--no-edit",
            "-m",
            "merge",
            "feature",
        ],
    );
    run_git(&repository, ["tag", "v1"]);

    let mut cx = TestAppContext::single();
    let (view, window, _server, (workspace_id, graph_tab, pane_id)) =
        open_git_graph(&mut cx, &repository, gui_state::LoadedState::default());
    let presented_tab = |window: &mut VisualTestContext| {
        window.read(|app| view.read(app).presented().map(|(_, _, _, tab_id)| tab_id))
    };
    assert_eq!(presented_tab(window), Some(graph_tab));
    assert!(
        window.read(|app| {
            view.read(app)
                .connection(1)
                .unwrap()
                .workspace_views
                .values()
                .all(|view| !view.right_sidebar_open)
        }),
        "Git Graph closes the right sidebar it was opened from"
    );
    let subjects = |window: &mut VisualTestContext| {
        window.update(|window, cx| _ = window.draw(cx));
        window.read(|app| view.read(app).git_graph_subjects(1, pane_id, app))
    };
    assert!(
        wait_until(window, |window| subjects(window).len() == 4),
        "HEAD reaches every commit through the merge: {:?}",
        subjects(window)
    );
    assert_eq!(
        subjects(window),
        ["merge", "second", "feature work", "first"]
    );
    assert!(window.debug_bounds("git-graph").is_some());
    // `HEAD` is the Branch filter it opens with, beside User, Date and Refresh.
    for control in [
        "git-graph-branch-filter-clear",
        "git-graph-user-filter",
        "git-graph-date-filter",
        "git-graph-refresh",
    ] {
        assert!(window.debug_bounds(control).is_some(), "{control} renders");
    }

    // A double-click in the tree filters by that branch; the clear button shows them all.
    let feature = window
        .debug_bounds("git-graph-ref-refs/heads/feature")
        .expect("the tree lists the local branch");
    double_click(window, feature);
    assert!(wait_until(window, |window| {
        subjects(window) == ["feature work", "first"]
    }));
    assert!(window.debug_bounds("git-graph-branch-filter").is_some());
    let clear = window
        .debug_bounds("git-graph-branch-filter-clear")
        .unwrap();
    window.simulate_click(clear.center(), Modifiers::default());
    assert!(wait_until(window, |window| subjects(window).len() == 4));

    // The branch's menu opens on its filter, as the double-click sets it.
    let feature = window
        .debug_bounds("git-graph-ref-refs/heads/feature")
        .unwrap();
    window.simulate_mouse_down(feature.center(), MouseButton::Right, Modifiers::default());
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    window.simulate_keystrokes("down enter");
    assert!(wait_until(window, |window| {
        subjects(window) == ["feature work", "first"]
    }));
    let clear = window
        .debug_bounds("git-graph-branch-filter-clear")
        .unwrap();
    window.simulate_click(clear.center(), Modifiers::default());
    assert!(wait_until(window, |window| subjects(window).len() == 4));

    // Right goes from the merge to its first parent.
    let table = window
        .read(|app| view.read(app).git_graph_table(1, pane_id))
        .unwrap();
    window.update(|window, cx| {
        table.update(cx, |table, cx| table.set_selected_row(0, cx));
        window.focus(&table.read(cx).focus_handle(cx), cx);
    });
    window.simulate_keystrokes("right");
    assert_eq!(
        window.read(|app| table.read(app).selected_row()),
        Some(1),
        "Right selects the merge's first parent"
    );

    // A double-clicked file opens the Diff in a Tab of its own the first time.
    let open_file = |window: &mut VisualTestContext, row: usize, file: &'static str| {
        window.update(|_, cx| table.update(cx, |table, cx| table.set_selected_row(row, cx)));
        assert!(wait_until(window, |window| {
            window.update(|window, cx| _ = window.draw(cx));
            window.debug_bounds(file).is_some()
        }));
        let bounds = window.debug_bounds(file).unwrap();
        double_click(window, bounds);
    };
    let diff_shows = |window: &mut VisualTestContext, line: &'static str| {
        wait_until(window, |window| {
            window.update(|window, cx| _ = window.draw(cx));
            window.debug_bounds("diff-commit-header").is_some()
                && window.read(|app| {
                    view.read(app)
                        .diff_pane
                        .viewers
                        .values()
                        .any(|viewer| viewer.patch.contains(line))
                })
        })
    };
    open_file(window, 1, "git-graph-file-notes.txt");
    assert!(
        diff_shows(window, "+beta"),
        "the Diff shows the commit's change"
    );
    let diff_tab = window
        .read(|app| {
            let session = view.read(app).active_session()?;
            Some(session.viewer_pane(workspace_id, ViewerKind::Diff)?.0.id())
        })
        .unwrap();
    assert_ne!(diff_tab, graph_tab);
    assert_eq!(presented_tab(window), Some(diff_tab));

    // Merged beside Git Graph once, the Diff is retargeted there without leaving its Tab.
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::MoveTabInto {
                tab_id: diff_tab,
                target_pane_id: pane_id,
                side: condr_core::PaneDirection::Right,
            });
        });
    });
    assert!(wait_until(window, |window| {
        window.read(|app| {
            view.read(app).active_session().is_some_and(|session| {
                session.tab(diff_tab).is_none()
                    && session
                        .tab(graph_tab)
                        .is_some_and(|tab| tab.panes().len() == 2)
            })
        })
    }));
    let graph_tab_button = {
        window.update(|window, cx| _ = window.draw(cx));
        window
            .debug_bounds(leaked_selector(format!("tab-{}", graph_tab.as_u64())))
            .unwrap()
    };
    window.simulate_click(graph_tab_button.center(), Modifiers::default());
    assert!(wait_until(window, |window| presented_tab(window) == Some(graph_tab)));
    open_file(window, 2, "git-graph-file-feature.txt");
    assert!(
        diff_shows(window, "+work"),
        "the Diff beside Git Graph follows it"
    );
    assert_eq!(
        presented_tab(window),
        Some(graph_tab),
        "nothing left the Tab"
    );

    // The text filter applies on Enter, and matches the message; its key works while Git
    // Graph has the keyboard.
    window.update(|window, cx| window.focus(&table.read(cx).focus_handle(cx), cx));
    let find = if cfg!(target_os = "macos") {
        "cmd-l"
    } else {
        "ctrl-l"
    };
    window.simulate_keystrokes(find);
    window.simulate_input("feature");
    window.simulate_keystrokes("enter");
    assert!(wait_until(window, |window| subjects(window) == ["feature work"]));

    // The selected commit lists its files, details and the branches it is on.
    window.update(|_, cx| table.update(cx, |table, cx| table.set_selected_row(0, cx)));
    assert!(wait_until(window, |window| {
        window.update(|window, cx| _ = window.draw(cx));
        window.debug_bounds("git-graph-file-feature.txt").is_some()
            && window.debug_bounds("git-graph-details").is_some()
    }));
    let feature_work = window.read(|app| view.read(app).git_graph_ids(1, pane_id, app)[0].clone());
    assert!(
        wait_until(window, |window| {
            window.read(|app| {
                view.read(app)
                    .connection(1)
                    .unwrap()
                    .git_log
                    .commit_branches(&(workspace_id, feature_work.clone()))
                    .is_some_and(|branches| {
                        branches.as_ref().is_ok_and(|names| {
                            names.contains(&"refs/heads/feature".to_owned())
                                && names.contains(&"refs/heads/main".to_owned())
                        })
                    })
            })
        }),
        "the details ask which branches the commit is on"
    );

    // Copy in the table copies the selected commit's full id.
    window.update(|window, cx| window.focus(&table.read(cx).focus_handle(cx), cx));
    window.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-c"
    } else {
        "ctrl-c"
    });
    assert_eq!(
        window.read_from_clipboard().and_then(|item| item.text()),
        Some(feature_work)
    );
}
