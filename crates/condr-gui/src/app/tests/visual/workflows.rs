use super::*;

#[test]
fn numbered_tab_shortcuts_follow_order_and_stay_out_of_terminal_input() {
    let _serial_guard = acquire_visual_test_lock();
    let directory = TestDirectory::new("numbered-tabs");
    let mut session = Session::new();
    session.create_workspace(empty_root()).unwrap();
    let workspace_id = session.create_workspace(directory.0.clone()).unwrap();
    let first_tab = session.workspace(workspace_id).unwrap().tabs()[0].id();
    let second_tab = session.create_tab(workspace_id, None).unwrap();
    assert!(session.rename_tab(first_tab, "Named Tab"));
    let snapshot_path = directory.0.join("session.snapshot");
    std::fs::write(&snapshot_path, session.snapshot().to_bytes().unwrap()).unwrap();
    let endpoint = Endpoint::local(directory.0.join("server.sock"));
    let server = start_server_with_config(
        ServerConfig::ephemeral(endpoint.as_local_path().unwrap())
            .with_snapshot_path(snapshot_path),
    );
    let mut cx = TestAppContext::single();
    cx.update(|cx| {
        gpui_kit::init(cx);
        super::super::super::startup::bind_keys(cx);
    });
    let (view, window, server) = connected_condr_with(&mut cx, server, endpoint);
    let selected = |window: &mut VisualTestContext, tab_id| {
        window.read(|app| {
            let condr = view.read(app);
            condr
                .main_view()
                .dock_surface
                .is_some_and(|surface| surface.tab_id == tab_id)
                && condr
                    .presented()
                    .is_some_and(|(_, _, presented_workspace, presented_tab)| {
                        presented_workspace == workspace_id && presented_tab == tab_id
                    })
        })
    };
    // The view is this Client's own (ADR 0021): it opens on the first Workspace and Tab.
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.select_workspace(1, workspace_id, window, cx)
        });
    });
    assert!(wait_until(window, |window| selected(window, first_tab)));
    let structure = server.handle.snapshot();

    for (number, tab_id) in [(2, second_tab), (1, first_tab)] {
        window.simulate_keystrokes(&format!("{TAB_MODIFIER}-{number}"));
        assert!(wait_until(window, |window| selected(window, tab_id)));
    }
    assert_eq!(
        server.handle.snapshot(),
        structure,
        "switching Tabs changes nothing on the Server"
    );

    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::MoveTab {
                tab_id: second_tab,
                target_index: 0,
            });
        });
    });
    assert!(wait_until(window, |window| {
        window.read(|app| {
            view.read(app)
                .active_session()
                .unwrap()
                .workspace(workspace_id)
                .unwrap()
                .tabs()[0]
                .id()
                == second_tab
        })
    }));
    for (number, tab_id) in [(2, first_tab), (1, second_tab)] {
        window.simulate_keystrokes(&format!("{TAB_MODIFIER}-{number}"));
        assert!(wait_until(window, |window| selected(window, tab_id)));
    }
    let pane_id = window.read(|app| view.read(app).terminal_input.target.unwrap().1);
    let terminal = window.debug_bounds(terminal_selector(pane_id)).unwrap();
    window.simulate_click(terminal.center(), Modifiers::default());
    window.run_until_parked();

    // Capture requests to prove that even missing numbers never become PTY input.
    let (outgoing, received) = std::sync::mpsc::channel();
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.connection_mut(1).unwrap().capture_outgoing(outgoing);
        });
    });
    window.simulate_keystrokes(&format!("{TAB_MODIFIER}-9"));
    window.run_until_parked();
    assert!(selected(window, second_tab));
    assert!(received.try_iter().next().is_none());

    window.update(|window, cx| {
        view.update(cx, |this, cx| this.prompt_rename_tab(window, cx));
    });
    window.run_until_parked();
    assert!(window.update(|window, cx| window.has_active_dialog(cx)));
    window.simulate_keystrokes(&format!("{TAB_MODIFIER}-2"));
    window.run_until_parked();
    assert!(selected(window, second_tab));
    assert!(received.try_iter().next().is_none());
    window.simulate_keystrokes("escape");
    window.run_until_parked();
    assert!(!window.update(|window, cx| window.has_active_dialog(cx)));

    window.simulate_keystrokes(&format!("{TAB_MODIFIER}-2"));
    window.run_until_parked();
    assert!(selected(window, first_tab));
    let messages = received.try_iter().collect::<Vec<_>>();
    assert!(
        messages.is_empty(),
        "the shortcut switches the view locally and sends nothing: {messages:?}"
    );
}

#[test]
fn rename_dialogs_commit_server_workspace_and_tab_names() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);

    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.prompt_text(
                "Rename Server",
                "Save",
                "Local".into(),
                |this, name, _, _| {
                    this.connection_mut(1).unwrap().label = name;
                    Ok(())
                },
                window,
                cx,
            )
        });
    });
    // A blank name keeps the dialog and says why under the field.
    submit_text_dialog(window, "   ");
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.update(|window, cx| window.has_active_dialog(cx)));
    assert!(window.debug_bounds("field-error").is_some());
    window.update(|window, cx| {
        window.dispatch_action(Box::new(gpui_kit::component::dialog::Cancel), cx)
    });
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.prompt_text(
                "Rename Server",
                "Save",
                "Local".into(),
                |this, name, _, _| {
                    this.connection_mut(1).unwrap().label = name;
                    Ok(())
                },
                window,
                cx,
            )
        });
    });
    submit_text_dialog(window, "Build Server");
    assert_eq!(
        window.read(|app| view.read(app).connection(1).unwrap().label.clone()),
        "Build Server"
    );

    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::CreateWorkspace {
                name: None,
                root_directory: empty_root(),
            });
        });
    });
    assert!(wait_until(window, |window| {
        window
            .read(|app| {
                let session = view.read(app).active_session()?;
                let workspace = session.workspaces().first()?;
                Some((workspace.id(), workspace.tabs().first().unwrap().id()))
            })
            .is_some()
    }));
    let (workspace_id, tab_id) = window
        .read(|app| {
            let session = view.read(app).active_session()?;
            let workspace = session.workspaces().first()?;
            Some((workspace.id(), workspace.tabs().first().unwrap().id()))
        })
        .unwrap();

    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.prompt_rename_workspace_on(1, workspace_id, "Workspace 1".into(), window, cx)
        });
    });
    submit_text_dialog(window, "Build Workspace");
    let workspace_renamed = wait_until(window, |window| {
        window.read(|app| {
            view.read(app).active_session().is_some_and(|session| {
                session
                    .workspace(workspace_id)
                    .is_some_and(|workspace| workspace.name() == "Build Workspace")
            })
        })
    });
    assert!(
        workspace_renamed,
        "Workspace rename did not reach the server"
    );

    // An unnamed Tab's rename starts from the Pane title it shows, selected: Enter alone
    // keeps it unnamed, and typing replaces the title.
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            let pane_id = this.active_session().unwrap().tab(tab_id).unwrap().panes()[0].id();
            this.connection_mut(1)
                .unwrap()
                .put_event(SessionEvent::TerminalTitleChanged {
                    pane_id,
                    title: Some("zsh".into()),
                })
                .unwrap();
            this.prompt_rename_tab(window, cx);
        });
    });
    window.run_until_parked();
    window.simulate_keystrokes("enter");
    window.run_until_parked();
    assert!(!window.update(|window, cx| window.has_active_dialog(cx)));
    assert!(window.read(|app| {
        let session = view.read(app).active_session().unwrap();
        session.tab(tab_id).unwrap().name().is_empty()
    }));
    window.update(|window, cx| {
        view.update(cx, |this, cx| this.prompt_rename_tab(window, cx));
    });
    submit_text_dialog(window, "Build Tab");
    let tab_renamed = wait_until(window, |window| {
        window.read(|app| {
            view.read(app).active_session().is_some_and(|session| {
                session
                    .tab(tab_id)
                    .is_some_and(|tab| tab.name() == "Build Tab")
            })
        })
    });
    assert!(tab_renamed, "Tab rename did not reach the server");
}

/// A rebuild that does not move the terminal target, such as the one a Git refresh
/// triggers, leaves the keyboard with an open context menu. GPUI Kit focuses a menu once,
/// when it opens, so a rebuild that refocused the terminal took its keys away.
#[test]
fn a_rebuild_leaves_an_open_context_menu_the_keyboard() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::CreateWorkspace {
                name: None,
                root_directory: empty_root(),
            });
        });
    });
    let mut workspace_id = None;
    assert!(wait_until(window, |window| {
        window.read(|app| {
            workspace_id = view
                .read(app)
                .presented()
                .map(|(_, _, workspace_id, _)| workspace_id);
            workspace_id.is_some()
        })
    }));
    window.update(|window, cx| _ = window.draw(cx));
    let row = window
        .debug_bounds(sidebar_workspace_selector(workspace_id.unwrap()))
        .expect("the Workspace should render in the sidebar");
    window.simulate_mouse_down(row.center(), MouseButton::Right, Modifiers::default());
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));

    window.update(|window, cx| view.update(cx, |this, cx| this.rebuild_dock(window, cx)));
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    window.simulate_keystrokes("down enter");
    window.run_until_parked();
    assert!(
        window.update(|window, cx| window.has_active_dialog(cx)),
        "Rename Workspace should open its dialog from the keyboard after a rebuild"
    );
}

#[test]
fn worktree_actions_use_the_workspace_context_and_real_server() {
    let _serial_guard = acquire_visual_test_lock();
    let temp = TestDirectory::new("worktree-ui");
    let repository = temp.0.join("repository");
    let worktree = temp.0.join("existing-worktree");
    let created_branch = format!(
        "feature/ui-created-{}-{}",
        std::process::id(),
        NEXT_TEST_SERVER_ID.fetch_add(1, Ordering::Relaxed)
    );
    std::fs::create_dir_all(&repository).unwrap();
    run_git(&repository, ["init"]);
    run_git(&repository, ["config", "user.name", "Condr Tests"]);
    run_git(
        &repository,
        ["config", "user.email", "condr@example.invalid"],
    );
    std::fs::write(repository.join("README.md"), "condr\n").unwrap();
    run_git(&repository, ["add", "README.md"]);
    run_git(&repository, ["commit", "-m", "initial"]);
    run_git(
        &repository,
        [
            std::ffi::OsString::from("worktree"),
            std::ffi::OsString::from("add"),
            std::ffi::OsString::from("-b"),
            std::ffi::OsString::from("feature/ui"),
            worktree.as_os_str().to_os_string(),
        ],
    );

    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, server) = connected_condr(&mut cx);
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::CreateWorkspace {
                name: None,
                root_directory: repository.clone(),
            });
        });
    });
    let mut parent_workspace_id = None;
    assert!(wait_until(window, |window| {
        window.read(|app| {
            let condr = view.read(app);
            parent_workspace_id = condr
                .presented()
                .map(|(_, _, workspace_id, _)| workspace_id);
            parent_workspace_id.is_some()
                && condr
                    .connection(1)
                    .is_some_and(|connection| !connection.model.workspace_git().is_empty())
        })
    }));
    window.update(|window, cx| _ = window.draw(cx));

    let workspace = window
        .debug_bounds(sidebar_workspace_selector(parent_workspace_id.unwrap()))
        .expect("Git Workspace should render in the sidebar");
    window.simulate_mouse_down(workspace.center(), MouseButton::Right, Modifiers::default());
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    assert_eq!(
        window.debug_bounds("row-menu-ring"),
        Some(workspace),
        "the row a menu acts on keeps a ring while the menu is open"
    );
    window.simulate_keystrokes("down down down down down enter");
    window.run_until_parked();
    assert!(
        window.update(|window, cx| window.has_active_dialog(cx)),
        "Create Worktree should open its branch dialog"
    );
    window.update(|window, cx| _ = window.draw(cx));
    assert!(
        window.debug_bounds("row-menu-ring").is_none(),
        "the ring goes with the menu"
    );
    submit_new_worktree(window, &view, &created_branch);

    let mut managed_workspace = None;
    assert!(wait_until(window, |window| {
        window.read(|app| {
            let condr = view.read(app);
            managed_workspace = condr.active_session().and_then(|session| {
                session.workspaces().iter().find_map(|workspace| {
                    workspace
                        .worktree()
                        .is_some_and(|association| association.is_managed())
                        .then(|| (workspace.id(), workspace.root_directory().to_path_buf()))
                })
            });
            managed_workspace.as_ref().is_some_and(|(workspace_id, _)| {
                condr
                    .connection(1)
                    .and_then(|connection| connection.model.workspace_git().get(workspace_id))
                    .and_then(|git| git.root_repository()?.branch.as_deref())
                    == Some(created_branch.as_str())
            })
        })
    }));
    let (managed_workspace_id, managed_root) = managed_workspace.unwrap();
    std::fs::write(managed_root.join("untracked.txt"), "keep me\n").unwrap();

    window.update(|window, cx| _ = window.draw(cx));
    let managed = window
        .debug_bounds(sidebar_workspace_selector(managed_workspace_id))
        .expect("managed worktree branch should render in the sidebar");
    window.simulate_mouse_down(managed.center(), MouseButton::Right, Modifiers::default());
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    window.simulate_keystrokes("down down down down down enter");
    window.run_until_parked();
    // The dialog names what would be lost before anything goes (ADR 0085); Cancel keeps it.
    assert!(
        wait_until(window, |window| {
            window.update(|window, cx| _ = window.draw(cx));
            window.debug_bounds("worktree-removal-changes").is_some()
        }),
        "the untracked file is named before removal"
    );
    window.update(|window, cx| {
        window.dispatch_action(Box::new(gpui_kit::component::dialog::Cancel), cx)
    });
    window.run_until_parked();
    assert!(managed_root.exists());

    std::fs::remove_file(managed_root.join("untracked.txt")).unwrap();
    let managed_name = window.read(|app| {
        view.read(app)
            .active_session()
            .and_then(|session| {
                session
                    .workspace(managed_workspace_id)
                    .map(|workspace| workspace.name().to_owned())
            })
            .unwrap()
    });
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.confirm_remove_worktree_on(
                1,
                managed_workspace_id,
                managed_name.clone(),
                window,
                cx,
            );
        });
    });
    // Clean, and its branch has nothing of its own: the branch goes with it by default.
    assert!(wait_until(window, |window| {
        window.update(|window, cx| _ = window.draw(cx));
        window.debug_bounds("worktree-removal-branch").is_some()
    }));
    assert!(window.debug_bounds("worktree-removal-changes").is_none());
    let remove = window.debug_bounds("dialog-primary-action").unwrap();
    window.simulate_click(remove.center(), Modifiers::default());
    let removed = wait_until(window, |window| {
        window.read(|app| {
            view.read(app)
                .active_session()
                .is_some_and(|session| session.workspace(managed_workspace_id).is_none())
        })
    });
    let (client_has_workspace, sequence, error) = window.read(|app| {
        let condr = view.read(app);
        let connection = condr.connection(1).unwrap();
        (
            condr
                .active_session()
                .is_some_and(|session| session.workspace(managed_workspace_id).is_some()),
            connection.model.sequence(),
            condr.last_error.clone(),
        )
    });
    let server_has_workspace = Session::restore(server.handle.snapshot())
        .unwrap()
        .workspace(managed_workspace_id)
        .is_some();
    assert!(
        removed,
        "clean worktree removal did not complete; checkout exists: {}, client Workspace exists: {client_has_workspace}, Server Workspace exists: {server_has_workspace}, client sequence: {sequence}, client error: {error:?}",
        managed_root.exists(),
    );
    assert!(!managed_root.exists());
    assert!(
        wait_until(window, |_| {
            !std::process::Command::new("git")
                .arg("-C")
                .arg(&repository)
                .args(["show-ref", "--verify", "--quiet"])
                .arg(format!("refs/heads/{created_branch}"))
                .status()
                .unwrap()
                .success()
        }),
        "the merged branch went with its worktree"
    );

    window.update(|window, cx| _ = window.draw(cx));
    let workspace = window
        .debug_bounds(sidebar_workspace_selector(parent_workspace_id.unwrap()))
        .unwrap();
    window.simulate_mouse_down(workspace.center(), MouseButton::Right, Modifiers::default());
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    window.simulate_keystrokes("down down down down down down enter");
    window.run_until_parked();
    // The repository's linked worktrees are listed, git's own among them (ADR 0083), as the
    // Server spells the folder.
    let mut listed = None;
    assert!(wait_until(window, |window| {
        listed = window.read(|app| {
            view.read(app)
                .listed_branches(1, parent_workspace_id.unwrap())?
                .worktrees
                .iter()
                .find(|listed| listed.branch.as_deref() == Some("feature/ui"))
                .map(|listed| listed.root.clone())
        });
        listed.is_some()
    }));
    let worktree = listed.unwrap();
    let row = leaked_selector(format!("worktree-row-{}", worktree.display()));
    assert!(wait_until(window, |window| {
        window.update(|window, cx| _ = window.draw(cx));
        window.debug_bounds(row).is_some()
    }));
    assert!(!window.did_prompt_for_paths());
    let row = window.debug_bounds(row).unwrap();
    window.simulate_click(row.center(), Modifiers::default());

    assert!(wait_until(window, |window| {
        window.read(|app| {
            view.read(app).active_session().is_some_and(|session| {
                session.workspaces().iter().any(|workspace| {
                    workspace.root_directory() == worktree
                        && workspace
                            .worktree()
                            .is_some_and(|association| !association.is_managed())
                })
            })
        })
    }));
    assert!(window.read(|app| {
        view.read(app)
            .connection(1)
            .unwrap()
            .model
            .workspace_git()
            .values()
            .any(|git| git.repositories[0].branch.as_deref() == Some("feature/ui"))
    }));
}

#[cfg(target_os = "linux")]
#[test]
fn detected_agent_sidebar_item_activates_its_real_pty_pane() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::CreateWorkspace {
                name: None,
                root_directory: empty_root(),
            });
        });
    });
    let mut agent_pane = None;
    assert!(wait_until(window, |window| {
        agent_pane = window.read(|app| {
            view.read(app)
                .active_session()?
                .workspaces()
                .first()
                .map(|workspace| {
                    workspace
                        .tabs()
                        .first()
                        .unwrap()
                        .focused_pane()
                        .unwrap()
                        .id()
                })
        });
        agent_pane.is_some()
    }));
    let agent_pane = agent_pane.unwrap();
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::SplitPane {
                focus: true,
                pane_id: agent_pane,
                direction: SplitDirection::Horizontal,
            });
        });
    });
    let mut other_pane = None;
    assert!(wait_until(window, |window| {
        other_pane = window.read(|app| {
            let session = view.read(app).active_session()?;
            let tab = session.workspaces().first()?.tabs().first().unwrap();
            (tab.panes().len() == 2).then(|| tab.focused_pane().unwrap().id())
        });
        other_pane.is_some_and(|pane_id| pane_id != agent_pane)
    }));

    let event = |kind| {
        condr_core::AgentEvent::new(AgentKind::Codex, kind, None, None)
            .encode()
            .iter()
            .map(|byte| format!("\\{byte:03o}"))
            .collect::<String>()
    };
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.terminal_command(
                1,
                agent_pane,
                // ADR 0014: state comes from hooks, while the process supplies identity.
                TerminalCommand::Text(format!(
                    "exec -a codex /bin/bash -c \"printf '{}'; sleep 2; printf '{}'; sleep 30 & wait\"\r",
                    event(condr_core::AgentEventKind::PromptSubmit),
                    event(condr_core::AgentEventKind::Stop),
                )),
            );
        });
    });
    let working = wait_until(window, |window| {
        window.read(|app| {
            view.read(app)
                .connection(1)
                .and_then(|connection| connection.model.agents().get(&agent_pane))
                .is_some_and(|agent| agent.state == condr_core::AgentState::Working)
        })
    });
    assert!(
        working,
        "working Agent was not detected; terminal={:?}; error={:?}",
        window.read(|app| {
            view.read(app).terminal(1, agent_pane).map(|terminal| {
                terminal
                    .view
                    .cells
                    .iter()
                    .map(|cell| cell.text.as_str())
                    .collect::<String>()
            })
        }),
        window.read(|app| view.read(app).last_error.clone()),
    );
    assert!(wait_until(window, |window| {
        window.read(|app| {
            view.read(app)
                .connection(1)
                .and_then(|connection| connection.model.agent_display_state(agent_pane))
                .is_some_and(|state| state.label() == "done")
        })
    }));
    window.update(|window, cx| _ = window.draw(cx));
    let done_status = leaked_selector(format!("agent-status-1-{}-done", agent_pane.as_u64()));
    assert!(
        window.debug_bounds(done_status).is_some(),
        "an unseen completion should render the done status icon"
    );
    let agent = window
        .debug_bounds(sidebar_agent_selector(agent_pane))
        .expect("detected Agent should render below its Workspace");
    window.simulate_click(agent.center(), Modifiers::default());

    assert!(wait_until(window, |window| {
        window.read(|app| {
            view.read(app).active_session().is_some_and(|session| {
                session.workspaces().first().is_some_and(|workspace| {
                    workspace
                        .tabs()
                        .first()
                        .unwrap()
                        .focused_pane()
                        .unwrap()
                        .id()
                        == agent_pane
                })
            })
        })
    }));
    assert_eq!(
        window.read(|app| {
            view.read(app)
                .connection(1)
                .unwrap()
                .model
                .agent_display_state(agent_pane)
                .unwrap()
                .label()
        }),
        "idle"
    );
    window.update(|window, cx| _ = window.draw(cx));
    let idle_status = leaked_selector(format!("agent-status-1-{}-idle", agent_pane.as_u64()));
    assert!(window.debug_bounds(done_status).is_none());
    assert!(window.debug_bounds(idle_status).is_some());
}

#[test]
fn tcp_paths_use_server_side_text_dialogs() {
    let _serial_guard = acquire_visual_test_lock();
    let temp = TestDirectory::new("tcp-path-dialogs");
    let repository = temp.0.join("repository");
    let worktree = temp.0.join("existing-worktree");
    std::fs::create_dir_all(&repository).unwrap();
    run_git(&repository, ["init"]);
    run_git(&repository, ["config", "user.name", "Condr Tests"]);
    run_git(
        &repository,
        ["config", "user.email", "condr@example.invalid"],
    );
    std::fs::write(repository.join("README.md"), "condr\n").unwrap();
    run_git(&repository, ["add", "README.md"]);
    run_git(&repository, ["commit", "-m", "initial"]);
    run_git(
        &repository,
        [
            std::ffi::OsString::from("worktree"),
            std::ffi::OsString::from("add"),
            std::ffi::OsString::from("-b"),
            std::ffi::OsString::from("feature/tcp-path"),
            worktree.as_os_str().to_os_string(),
        ],
    );

    let (server, endpoint) = start_tcp_server();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr_with(&mut cx, server, endpoint);
    window.update(|window, cx| _ = window.draw(cx));
    let new_workspace = window
        .debug_bounds("open-project")
        .expect("TCP Start Page should offer New Workspace");
    window.simulate_click(new_workspace.center(), Modifiers::default());
    window.run_until_parked();
    assert!(window.update(|window, cx| window.has_active_dialog(cx)));
    assert!(
        !window.did_prompt_for_paths(),
        "a TCP Server path must not use the client filesystem picker"
    );
    submit_text_dialog(window, &repository.to_string_lossy());

    let mut parent_workspace_id = None;
    assert!(wait_until(window, |window| {
        window.read(|app| {
            let condr = view.read(app);
            parent_workspace_id = condr
                .presented()
                .map(|(_, _, workspace_id, _)| workspace_id);
            parent_workspace_id.is_some()
                && condr
                    .connection(1)
                    .is_some_and(|connection| !connection.model.workspace_git().is_empty())
        })
    }));

    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.choose_worktree_directory_on(
                1,
                parent_workspace_id.unwrap(),
                "repository".into(),
                window,
                cx,
            )
        });
    });
    window.run_until_parked();
    assert!(window.update(|window, cx| window.has_active_dialog(cx)));
    assert!(
        !window.did_prompt_for_paths(),
        "a TCP worktree path must not use the client filesystem picker"
    );
    submit_text_dialog(window, &worktree.to_string_lossy());

    assert!(wait_until(window, |window| {
        window.read(|app| {
            view.read(app).active_session().is_some_and(|session| {
                session.workspaces().iter().any(|workspace| {
                    workspace.root_directory() == worktree
                        && workspace
                            .worktree()
                            .is_some_and(|association| !association.is_managed())
                })
            })
        })
    }));
}

/// ADR 0087: New Worktree starts a new branch from the repository's own or checks out a
/// free one, named and placed as IDEA's dialog does; ADR 0083: Open Existing Worktree lists
/// the repository's checkouts.
#[test]
fn worktree_dialogs_offer_what_the_repository_has() {
    let _serial_guard = acquire_visual_test_lock();
    let temp = TestDirectory::new("worktree-dialogs");
    let repository = temp.0.join("repository");
    let outside = temp.0.join("outside");
    std::fs::create_dir_all(&repository).unwrap();
    run_git(&repository, ["init", "--initial-branch", "main"]);
    run_git(&repository, ["config", "user.name", "Condr Tests"]);
    run_git(
        &repository,
        ["config", "user.email", "condr@example.invalid"],
    );
    std::fs::write(repository.join("README.md"), "condr\n").unwrap();
    run_git(&repository, ["add", "README.md"]);
    run_git(&repository, ["commit", "-m", "initial"]);
    run_git(&repository, ["branch", "existing"]);
    run_git(
        &repository,
        [
            std::ffi::OsString::from("worktree"),
            std::ffi::OsString::from("add"),
            std::ffi::OsString::from("-b"),
            std::ffi::OsString::from("outside"),
            outside.as_os_str().to_os_string(),
        ],
    );

    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::CreateWorkspace {
                name: None,
                root_directory: repository.clone(),
            });
        });
    });
    let mut parent = None;
    assert!(wait_until(window, |window| {
        window.read(|app| {
            let condr = view.read(app);
            parent = condr
                .presented()
                .map(|(_, _, workspace_id, _)| workspace_id);
            parent.is_some()
                && condr
                    .connection(1)
                    .is_some_and(|connection| !connection.model.workspace_git().is_empty())
        })
    }));
    let parent = parent.unwrap();

    // Create Worktree opens From on the repository's branch, which its Root has checked
    // out: New branch is ticked and takes the typing, and a blank one only keeps Create off.
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.prompt_create_worktree_on(1, parent, None, window, cx)
        });
    });
    window.run_until_parked();
    let form = window.read(|app| view.read(app).new_worktree.clone().unwrap());
    let created = |window: &mut VisualTestContext, form: &Rc<RefCell<_>>| {
        window.read(|app| {
            let view = view.read(app);
            view.check_new_worktree(&form.borrow(), app).ok()
        })
    };
    assert!(form.borrow().new_branch);
    assert!(created(window, &form).is_none());
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.debug_bounds("field-error").is_none());
    assert!(window.update(|window, cx| window.has_focused_input(cx)));
    // The name follows the branch; the location is where the Server puts worktrees.
    window.simulate_input("feature/new");
    assert!(wait_until(window, |window| created(window, &form).is_some()));
    let new = created(window, &form).unwrap();
    assert_eq!(
        (new.branch.as_str(), new.start.as_deref()),
        ("feature/new", Some("main"))
    );
    assert_eq!(new.folder.name, "feature-new");
    window.update(|window, cx| window.dispatch_action(Box::new(Confirm { secondary: false }), cx));
    assert!(wait_until(window, |window| {
        window.read(|app| {
            view.read(app).active_session().is_some_and(|session| {
                session.workspaces().iter().any(|workspace| {
                    workspace.root_directory().ends_with("feature-new")
                        && workspace.worktree().is_some_and(|worktree| {
                            worktree.is_managed() && worktree.base_branch() == Some("main")
                        })
                })
            })
        })
    }));
    // Where it went is where the repository's next one goes.
    let remembered = window.read(|app| {
        view.read(app)
            .remembered
            .servers
            .values()
            .find_map(|server| server.worktree_locations.get(&repository).cloned())
    });
    assert_eq!(remembered, Some(new.folder.location.clone()));

    // Git Graph's New Worktree from a branch opens on it: one another worktree has checked
    // out is refused under From, a free one is checked out as it is.
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.prompt_create_worktree_on(1, parent, Some("outside".into()), window, cx)
        });
    });
    window.run_until_parked();
    fetched(window, &view, parent);
    let form = window.read(|app| view.read(app).new_worktree.clone().unwrap());
    assert!(!form.borrow().new_branch);
    assert!(
        wait_until(window, |window| {
            window.update(|window, cx| _ = window.draw(cx));
            window.debug_bounds("field-error").is_some()
        }),
        "a branch checked out elsewhere says where"
    );
    assert!(created(window, &form).is_none());
    // Ticking New branch takes a name for it, which Name follows; unticking it goes back
    // to the branch From names.
    let click = |window: &mut VisualTestContext, selector| {
        window.update(|window, cx| _ = window.draw(cx));
        let bounds = window.debug_bounds(selector).unwrap();
        window.simulate_click(bounds.center(), Modifiers::default());
        window.run_until_parked();
    };
    click(window, "new-worktree-new-branch");
    click(window, "new-worktree-branch");
    window.simulate_input("spin/off");
    assert!(wait_until(window, |window| created(window, &form).is_some()));
    assert_eq!(created(window, &form).unwrap().folder.name, "spin-off");
    click(window, "new-worktree-new-branch");
    let name = form.borrow().name.clone();
    assert_eq!(
        window.read(|app| name.read(app).value().to_string()),
        "outside"
    );
    assert!(created(window, &form).is_none());
    window.update(|window, cx| {
        window.dispatch_action(Box::new(gpui_kit::component::dialog::Cancel), cx)
    });
    window.run_until_parked();
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.prompt_create_worktree_on(1, parent, Some("existing".into()), window, cx)
        });
    });
    window.run_until_parked();
    let form = window.read(|app| view.read(app).new_worktree.clone().unwrap());
    assert!(wait_until(window, |window| created(window, &form).is_some()));
    let existing = created(window, &form).unwrap();
    assert_eq!(
        (existing.branch.as_str(), existing.start.as_deref()),
        ("existing", None)
    );
    assert_eq!(existing.folder.name, "existing");
    window.update(|window, cx| window.dispatch_action(Box::new(Confirm { secondary: false }), cx));
    assert!(wait_until(window, |window| {
        window.read(|app| {
            view.read(app).active_session().is_some_and(|session| {
                session.workspaces().iter().any(|workspace| {
                    workspace.root_directory().ends_with("existing")
                        && workspace
                            .worktree()
                            .is_some_and(|worktree| worktree.is_managed())
                })
            })
        })
    }));

    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.choose_worktree_on(1, parent, "repository".into(), window, cx)
        });
    });
    assert!(wait_until(window, |window| {
        window.update(|window, cx| _ = window.draw(cx));
        window.debug_bounds("worktree-list").is_some()
    }));
    // As the Server spells it, symlinks resolved.
    let outside = window.read(|app| {
        let condr = view.read(app);
        let listed = condr.listed_branches(1, parent).unwrap();
        listed
            .worktrees
            .iter()
            .find(|worktree| worktree.branch.as_deref() == Some("outside"))
            .unwrap()
            .root
            .clone()
    });
    let row = leaked_selector(format!("worktree-row-{}", outside.display()));
    let row = window
        .debug_bounds(row)
        .expect("the checkout git made is listed");
    window.simulate_click(row.center(), Modifiers::default());
    assert!(wait_until(window, |window| {
        window.read(|app| {
            view.read(app).active_session().is_some_and(|session| {
                session.workspaces().iter().any(|workspace| {
                    workspace.root_directory() == outside
                        && workspace
                            .worktree()
                            .is_some_and(|association| !association.is_managed())
                })
            })
        })
    }));
}

/// ADR 0087: New Worktree shows a setup not yet approved unticked, and ticking it runs it;
/// ADR 0088: the Run widget runs the picked configuration in its own Tab once its text is
/// approved, and Run Configurations adds one that it then runs.
#[test]
fn a_worktree_setup_runs_when_ticked_and_the_run_widget_runs_a_configuration() {
    let _serial_guard = acquire_visual_test_lock();
    let temp = TestDirectory::new("worktree-setup");
    let repository = temp.0.join("repository");
    std::fs::create_dir_all(&repository).unwrap();
    run_git(&repository, ["init", "--initial-branch", "main"]);
    run_git(&repository, ["config", "user.name", "Condr Tests"]);
    run_git(
        &repository,
        ["config", "user.email", "condr@example.invalid"],
    );
    std::fs::write(
        repository.join(".gitignore"),
        "setup-ran\nrun-ran\ntwo-ran\n",
    )
    .unwrap();
    std::fs::write(
        repository.join("condr.toml"),
        "[worktree]\nsetup = \"printf ok > setup-ran\"\n\n[run]\nhello = \"printf hi > run-ran\"\n\n\
         [windows.worktree]\nsetup = \"Set-Content -Path setup-ran -Value ok -NoNewline\"\n\n\
         [windows.run]\nhello = \"Set-Content -Path run-ran -Value hi -NoNewline\"\n",
    )
    .unwrap();
    run_git(&repository, ["add", "."]);
    run_git(&repository, ["commit", "-m", "initial"]);

    // A shell that marks each command's end, which the setup waits on: zsh on macOS, whose
    // bash 3.2 marks none, bash on Linux; Windows keeps its PowerShell.
    let config = temp.0.join("config.toml");
    let shell = if cfg!(target_os = "macos") {
        Some("/bin/zsh")
    } else if cfg!(windows) {
        None
    } else {
        Some("/bin/bash")
    };
    std::fs::write(
        &config,
        shell.map_or_else(String::new, |shell| {
            format!("[server.terminal]\nshell = '{shell}'\n")
        }),
    )
    .unwrap();
    let endpoint = Endpoint::local(std::env::temp_dir().join(format!(
        "condr-{}-{}.sock",
        std::process::id(),
        NEXT_TEST_SERVER_ID.fetch_add(1, Ordering::Relaxed),
    )));
    let server = start_server_with_config(
        ServerConfig::ephemeral(endpoint.as_local_path().unwrap()).with_config_path(config),
    );
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr_with(&mut cx, server, endpoint);
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::CreateWorkspace {
                name: None,
                root_directory: repository.clone(),
            });
        });
    });
    let mut parent = None;
    assert!(wait_until(window, |window| {
        window.read(|app| {
            let condr = view.read(app);
            parent = condr
                .presented()
                .map(|(_, _, workspace_id, _)| workspace_id);
            parent.is_some()
                && condr
                    .connection(1)
                    .is_some_and(|connection| !connection.model.workspace_git().is_empty())
        })
    }));
    let parent = parent.unwrap();

    // New Worktree shows the setup it would run, off until approved; ticking it runs it.
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.prompt_create_worktree_on(1, parent, None, window, cx)
        });
    });
    window.run_until_parked();
    fetched(window, &view, parent);
    let form = window.read(|app| view.read(app).new_worktree.clone().unwrap());
    let created = |window: &mut VisualTestContext| {
        window.read(|app| {
            let view = view.read(app);
            view.check_new_worktree(&form.borrow(), app).ok()
        })
    };
    window.simulate_input("feat/setup");
    assert!(wait_until(window, |window| created(window).is_some()));
    assert_eq!(
        created(window).unwrap().setup,
        condr_core::WorktreeSetup::Skip,
        "a setup not yet approved is off"
    );
    window.update(|window, cx| _ = window.draw(cx));
    let toggle = window.debug_bounds("new-worktree-setup-toggle").unwrap();
    window.simulate_click(toggle.center(), Modifiers::default());
    assert!(wait_until(window, |window| {
        window.update(|window, cx| _ = window.draw(cx));
        window.debug_bounds("new-worktree-run-setup").is_some()
    }));
    let run = window.debug_bounds("new-worktree-run-setup").unwrap();
    window.simulate_click(run.origin + point(px(8.), px(8.)), Modifiers::default());
    assert!(
        matches!(
            created(window).unwrap().setup,
            condr_core::WorktreeSetup::Run(Some(shown)) if shown.contains("setup-ran"),
        ),
        "Create carries the setup it showed"
    );
    window.update(|window, cx| window.dispatch_action(Box::new(Confirm { secondary: false }), cx));
    // A PowerShell started twice on a Windows runner can outlast one wait; a setup the
    // Server gives up on says why in its Pane, after 30 seconds at the latest.
    let ran = repository
        .with_extension("worktrees")
        .join("feat-setup")
        .join("setup-ran");
    let mut settled = |window: &mut VisualTestContext| {
        ran.is_file() || terminal_screens(window, &view).contains("Condr did not run")
    };
    let _ = (0..3).any(|_| wait_until(window, &mut settled));
    assert!(
        ran.is_file(),
        "the approved setup ran; the Panes show:\n{}",
        terminal_screens(window, &view)
    );

    // The widget shows on the repository's Workspace; its first run asks, then runs.
    window.update(|window, cx| {
        view.update(cx, |this, cx| this.select_workspace(1, parent, window, cx))
    });
    let shown = |window: &mut VisualTestContext, selector: &'static str| {
        window.update(|window, cx| _ = window.draw(cx));
        window.debug_bounds(selector)
    };
    assert!(wait_until(window, |window| shown(window, "run-start").is_some()));
    let start = shown(window, "run-start").unwrap();
    window.simulate_click(start.center(), Modifiers::default());
    assert!(wait_until(window, |window| {
        window.update(|window, cx| window.has_active_dialog(cx))
    }));
    confirm_alert_dialog(window);
    let ran = repository.join("run-ran");
    let mut settled = |window: &mut VisualTestContext| {
        ran.is_file() || terminal_screens(window, &view).contains("Condr did not run")
    };
    let _ = (0..3).any(|_| wait_until(window, &mut settled));
    assert!(
        ran.is_file(),
        "the configuration ran in its Tab; the Panes show:\n{}",
        terminal_screens(window, &view)
    );
    assert!(window.read(|app| {
        view.read(app)
            .active_session()
            .and_then(|session| session.workspace(parent))
            .is_some_and(|workspace| {
                workspace
                    .tabs()
                    .iter()
                    .any(|tab| tab.name() == "hello" && tab.run() == Some("hello"))
            })
    }));
    // ▶ spins from the click until its command is seen; one that ended stops it too.
    let starting = |window: &mut VisualTestContext, name: &str| {
        window.read(|app| view.read(app).run_is_starting(1, parent, name))
    };
    assert!(wait_until(window, |window| !starting(window, "hello")));

    // Run Configurations: + adds one, OK writes it approved and picks it, and ▶ runs it.
    window.update(|window, cx| {
        view.update(cx, |this, cx| this.prompt_run_configurations(window, cx))
    });
    assert!(wait_until(window, |window| {
        shown(window, "run-configurations-add").is_some()
    }));
    let add = shown(window, "run-configurations-add").unwrap();
    window.simulate_click(add.center(), Modifiers::default());
    window.simulate_input("second");
    assert!(
        window.read(|app| {
            let editor = view
                .read(app)
                .run
                .configurations
                .as_ref()
                .unwrap()
                .editor
                .clone();
            editor.read(app).error(app).is_some()
        }),
        "a configuration without a command keeps OK off"
    );
    let command = shown(window, "run-configuration-command").unwrap();
    window.simulate_click(command.center(), Modifiers::default());
    window.simulate_input("echo two > two-ran; sleep 30");
    window.update(|window, cx| window.dispatch_action(Box::new(Confirm { secondary: false }), cx));
    let saved = |window: &mut VisualTestContext| {
        window.read(|app| {
            let condr = view.read(app);
            condr.run.configurations.is_none()
                && condr.run_settings(1, parent).is_some_and(|settings| {
                    settings
                        .run
                        .iter()
                        .any(|entry| entry.name == "second" && entry.approved)
                })
        })
    };
    assert!(wait_until(window, saved), "OK saved and closed");
    let written = std::fs::read_to_string(repository.join("condr.toml")).unwrap();
    assert!(
        written.contains("second = \"echo two > two-ran; sleep 30\""),
        "{written}"
    );
    assert!(
        written.contains("[windows.run]\nhello = "),
        "the Windows override stays: {written}"
    );
    let start = shown(window, "run-start").unwrap();
    window.simulate_click(start.center(), Modifiers::default());
    assert!(starting(window, "second"), "▶ spins once sent");
    let ran = repository.join("two-ran");
    let mut settled = |window: &mut VisualTestContext| {
        ran.is_file() || terminal_screens(window, &view).contains("Condr did not run")
    };
    let _ = (0..3).any(|_| wait_until(window, &mut settled));
    assert!(
        ran.is_file(),
        "the configuration OK picked ran; the Panes show:\n{}",
        terminal_screens(window, &view)
    );

    // While it runs, ■ shows; it sends Ctrl+C, which ends the command and keeps its Tab.
    assert!(wait_until(window, |window| shown(window, "run-stop").is_some()));
    assert!(!starting(window, "second"), "running, ▶ spins no more");
    // ⟳ asks as ▶ does, IDEA's Process Is Running, and Cancel leaves it running.
    let rerun = shown(window, "run-start").unwrap();
    window.simulate_click(rerun.center(), Modifiers::default());
    assert!(wait_until(window, |window| {
        window.update(|window, cx| window.has_active_dialog(cx))
    }));
    window.update(|window, cx| {
        window.dispatch_action(Box::new(gpui_kit::component::dialog::Cancel), cx)
    });
    window.run_until_parked();
    assert!(!window.update(|window, cx| window.has_active_dialog(cx)));
    assert!(
        shown(window, "run-stop").is_some(),
        "Cancel leaves it running"
    );
    let stop = shown(window, "run-stop").unwrap();
    window.simulate_click(stop.center(), Modifiers::default());
    assert!(
        wait_until(window, |window| shown(window, "run-stop").is_none()),
        "Ctrl+C ended it; the Panes show:\n{}",
        terminal_screens(window, &view)
    );
    assert!(window.read(|app| {
        view.read(app)
            .run_tabs(1, parent)
            .iter()
            .any(|(name, tab)| name == "second" && !tab.running)
    }));

    // The dialog's link to Settings closes the dialog, which Settings' focus would leave
    // unable to cancel.
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.prompt_create_worktree_on(1, parent, None, window, cx)
        });
    });
    window.run_until_parked();
    fetched(window, &view, parent);
    let toggle = shown(window, "new-worktree-setup-toggle").unwrap();
    window.simulate_click(toggle.center(), Modifiers::default());
    assert!(wait_until(window, |window| {
        shown(window, "new-worktree-include-create").is_some()
    }));
    let create = shown(window, "new-worktree-include-create").unwrap();
    window.simulate_click(create.center(), Modifiers::default());
    window.run_until_parked();
    assert!(!window.update(|window, cx| window.has_active_dialog(cx)));
    assert!(window.read(|app| {
        let condr = view.read(app);
        condr.new_worktree.is_none()
            && condr
                .settings
                .as_ref()
                .is_some_and(|settings| settings.read(app).repository == Some(parent))
    }));
}

/// ADR 0086: a Workspace's Repository Settings opens Settings on its repository, whose
/// fields show the repository's files; Save writes them, keeping the rest of condr.toml,
/// and approves the setup. That is the repository's editor, which Save keeps and Cancel
/// leaves for the list; leaving it otherwise with an edit asks first: Cancel
/// stays, Don't Save drops it, Save saves and goes.
#[test]
fn repository_settings_edits_one_repository_from_the_list_and_asks_before_leaving_an_edit() {
    let _serial_guard = acquire_visual_test_lock();
    let temp = TestDirectory::new("repository-settings");
    let repository = temp.0.join("repository");
    std::fs::create_dir_all(&repository).unwrap();
    run_git(&repository, ["init", "--initial-branch", "main"]);
    std::fs::write(
        repository.join("condr.toml"),
        "# Ours.\n[run]\nhello = \"printf hi\"\n",
    )
    .unwrap();

    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::CreateWorkspace {
                name: None,
                root_directory: repository.clone(),
            });
        });
    });
    let mut parent = None;
    assert!(wait_until(window, |window| {
        window.read(|app| {
            let condr = view.read(app);
            parent = condr
                .presented()
                .map(|(_, _, workspace_id, _)| workspace_id);
            parent.is_some_and(|parent| {
                condr.connection(1).is_some_and(|connection| {
                    connection.model.workspace_git().contains_key(&parent)
                })
            })
        })
    }));
    let parent = parent.unwrap();
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.open_repository_settings(1, parent, window, cx)
        })
    });
    window.run_until_parked();
    let settings_view = window.read(|app| view.read(app).settings.clone().unwrap());
    assert!(
        wait_until(window, |window| {
            window.update(|window, cx| _ = window.draw(cx));
            window.debug_bounds("repository-setup").is_some()
        }),
        "Settings opened on the repository's editor"
    );
    let form = |window: &mut VisualTestContext| {
        window.read(|app| {
            let settings = view.read(app).settings.clone().unwrap();
            let settings = settings.read(app);
            let form = settings.repository_form.as_ref().expect("the editor shows");
            (form.setup.clone(), form.run.clone())
        })
    };
    let (setup, run) = form(window);
    window.update(|window, cx| {
        setup.update(cx, |state, cx| {
            state.set_value("printf ok > setup-ran", window, cx)
        });
        // Typing notifies the page through the field's change; setting the text does not.
        settings_view.update(cx, |_, cx| cx.notify());
    });
    // ADR 0088: the run configurations are the dialog's editor.
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.debug_bounds("repository-run").is_some());
    let hello = window.read(|app| run.read(app).command_input(0));
    window.update(|window, cx| {
        hello.update(cx, |state, cx| state.set_value("printf hello", window, cx));
        settings_view.update(cx, |_, cx| cx.notify());
    });
    window.update(|window, cx| _ = window.draw(cx));
    for selector in ["settings-page-back", "repository-cancel", "repository-save"] {
        assert!(
            window.debug_bounds(selector).is_some(),
            "{selector}: the editor has a way back to the list, Cancel and Save below"
        );
    }
    // Cmd/Ctrl+S from the field saves, as Save does, and the editor stays (ADR 0086).
    window.update(|window, cx| setup.update(cx, |state, cx| state.focus(window, cx)));
    window.update(|_, cx| crate::app::startup::bind_keys(cx));
    window.simulate_keystrokes(&format!("{SECONDARY}-s"));
    assert!(
        wait_until(window, |window| {
            window.read(|app| {
                view.read(app)
                    .connection(1)
                    .and_then(|connection| connection.repositories.settings(parent))
                    .is_some_and(|answer| {
                        answer.as_ref().is_ok_and(|settings| {
                            settings.setup_approved
                                && settings.run[0].command == "printf hello"
                                && settings.run[0].approved
                        })
                    })
            })
        }),
        "both saves came back approved"
    );
    assert_eq!(
        std::fs::read_to_string(repository.join("condr.toml")).unwrap(),
        "# Ours.\n[run]\nhello = \"printf hello\"\n\n[worktree]\nsetup = \"printf ok > setup-ran\"\n"
    );
    // Blanks around a command are no edit, as a save would write it the same.
    let blanks = |window: &mut VisualTestContext, command: &'static str| {
        window.update(|window, cx| {
            hello.update(cx, |state, cx| state.set_value(command, window, cx))
        });
        window.read(|app| run.read(app).dirty(app))
    };
    assert!(!blanks(window, "printf hello  "));
    assert!(!blanks(window, "printf hello"));
    assert!(
        !repository.join(".worktreeinclude").exists(),
        "an empty field makes no file"
    );
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.debug_bounds("repository-setup").is_some());
    let saved = std::fs::read_to_string(repository.join("condr.toml")).unwrap();

    let edit = |window: &mut VisualTestContext, text: &'static str| {
        let (setup, _) = form(window);
        window.update(|window, cx| {
            setup.update(cx, |state, cx| state.set_value(text, window, cx));
        });
        window.run_until_parked();
    };
    let setup_text = |window: &mut VisualTestContext| {
        let (setup, _) = form(window);
        window.read(|app| setup.read(app).value().to_string())
    };
    let click = |window: &mut VisualTestContext, selector: &'static str| {
        window.update(|window, cx| _ = window.draw(cx));
        let bounds = window
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is drawn"));
        window.simulate_click(bounds.center(), Modifiers::default());
        window.run_until_parked();
    };
    // Debug selectors are looked up by `&'static str`.
    let row: &'static str = format!("settings-repository-{}", parent.as_u64()).leak();
    let listed = |window: &mut VisualTestContext| {
        window.update(|window, cx| _ = window.draw(cx));
        window.read(|app| {
            let settings = view.read(app).settings.clone().unwrap();
            settings.read(app).repository.is_none()
        }) && window.debug_bounds(row).is_some()
    };
    let showing =
        |window: &mut VisualTestContext| window.read(|app| view.read(app).settings.is_some());

    // Leaving the editor with an edit asks; Cancel stays, edit and all.
    edit(window, "printf dropped");
    click(window, "settings-page-back");
    assert!(window.update(|window, cx| window.has_active_dialog(cx)));
    click(window, "file-choice-cancel");
    assert_eq!(setup_text(window), "printf dropped");

    // Escape leaves the field, then the editor; Don't Save drops the edit for the list.
    let (setup, _) = form(window);
    window.update(|window, cx| setup.update(cx, |state, cx| state.focus(window, cx)));
    window.simulate_keystrokes("escape escape");
    window.run_until_parked();
    click(window, "file-choice-dont-save");
    assert!(listed(window), "Don't Save went to the list");
    assert_eq!(
        std::fs::read_to_string(repository.join("condr.toml")).unwrap(),
        saved
    );

    // The list's row opens the editor again; its Cancel drops an edit without asking.
    click(window, row);
    assert!(wait_until(window, |window| {
        window.update(|window, cx| _ = window.draw(cx));
        window.debug_bounds("repository-setup").is_some()
    }));
    assert_eq!(setup_text(window), "printf ok > setup-ran");
    edit(window, "printf cancelled");
    click(window, "repository-cancel");
    assert!(!window.update(|window, cx| window.has_active_dialog(cx)));
    assert!(listed(window), "Cancel went to the list");

    // Leaving Settings with an edit asks too; Save saves, then leaves.
    click(window, row);
    assert!(wait_until(window, |window| {
        window.update(|window, cx| _ = window.draw(cx));
        window.debug_bounds("repository-setup").is_some()
    }));
    edit(window, "printf kept");
    click(window, "settings-back");
    click(window, "file-choice-save");
    assert!(
        wait_until(window, |window| !showing(window)),
        "Settings left once the save came back"
    );
    assert!(
        std::fs::read_to_string(repository.join("condr.toml"))
            .unwrap()
            .contains("setup = \"printf kept\"")
    );
}

/// ADR 0085: Remove Worktree names the files it would lose and forces past them, runs the
/// teardown first, and when that fails offers to remove the worktree without it.
#[test]
fn removing_a_worktree_forces_past_its_changes_and_can_skip_a_failing_teardown() {
    let _serial_guard = acquire_visual_test_lock();
    let temp = TestDirectory::new("worktree-removal");
    let repository = temp.0.join("repository");
    std::fs::create_dir_all(&repository).unwrap();
    run_git(&repository, ["init", "--initial-branch", "main"]);
    run_git(&repository, ["config", "user.name", "Condr Tests"]);
    run_git(
        &repository,
        ["config", "user.email", "condr@example.invalid"],
    );
    std::fs::write(
        repository.join("condr.toml"),
        "[worktree]\nteardown = \"echo still running; exit 7\"\n",
    )
    .unwrap();
    run_git(&repository, ["add", "."]);
    run_git(&repository, ["commit", "-m", "initial"]);

    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::CreateWorkspace {
                name: None,
                root_directory: repository.clone(),
            });
        });
    });
    assert!(wait_until(window, |window| {
        window.read(|app| view.read(app).presented().is_some())
    }));
    let parent = window.read(|app| view.read(app).presented().unwrap().2);
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::CreateWorktree {
                parent_workspace_id: parent,
                branch: "feat/gone".into(),
                start: None,
                setup: condr_core::WorktreeSetup::IfApproved,
                folder: None,
                copy_include: true,
                chat: None,
            });
        });
    });
    let mut worktree = None;
    assert!(wait_until(window, |window| {
        worktree = window.read(|app| {
            view.read(app).active_session().and_then(|session| {
                session
                    .workspaces()
                    .iter()
                    .find(|workspace| workspace.worktree().is_some())
                    .map(|workspace| (workspace.id(), workspace.root_directory().to_path_buf()))
            })
        });
        worktree.is_some()
    }));
    let (workspace_id, folder) = worktree.unwrap();

    // A file written after the preview refuses the removal before the teardown runs: a
    // toast, and nothing offers to go on without a teardown that never ran.
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.confirm_remove_worktree_on(1, workspace_id, "feat-gone".into(), window, cx)
        })
    });
    assert!(wait_until(window, |window| {
        window.update(|window, cx| _ = window.draw(cx));
        window.debug_bounds("worktree-removal-teardown").is_some()
    }));
    std::fs::write(folder.join("unsaved.txt"), "unsaved\n").unwrap();
    let remove = window.debug_bounds("dialog-primary-action").unwrap();
    window.simulate_click(remove.center(), Modifiers::default());
    assert!(wait_until(window, |window| {
        window.read(|app| view.read(app).last_error.is_some())
    }));
    assert!(!window.update(|window, cx| window.has_active_dialog(cx)));
    assert!(folder.is_dir());

    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.confirm_remove_worktree_on(1, workspace_id, "feat-gone".into(), window, cx)
        })
    });
    assert!(wait_until(window, |window| {
        window.update(|window, cx| _ = window.draw(cx));
        window.debug_bounds("worktree-removal-changes").is_some()
            && window.debug_bounds("worktree-removal-teardown").is_some()
    }));
    let remove = window.debug_bounds("dialog-primary-action").unwrap();
    window.simulate_click(remove.center(), Modifiers::default());
    // The teardown fails: its reason, and removing without it.
    assert!(wait_until(window, |window| {
        window.update(|window, cx| window.has_active_dialog(cx))
    }));
    assert!(folder.is_dir(), "a failed teardown keeps the worktree");
    confirm_alert_dialog(window);
    assert!(wait_until(window, |window| {
        window.read(|app| {
            view.read(app)
                .active_session()
                .is_some_and(|session| session.workspace(workspace_id).is_none())
        })
    }));
    assert!(
        !folder.exists(),
        "forced past the unsaved file, without the teardown"
    );
}

#[test]
fn dragging_workspaces_and_tabs_reorders_them_without_changing_focus() {
    let _serial_guard = acquire_visual_test_lock();
    let first_root = TestDirectory::new("reorder-first");
    let second_root = TestDirectory::new("reorder-second");
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, server) = connected_condr(&mut cx);

    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::CreateWorkspace {
                name: None,
                root_directory: first_root.0.clone(),
            });
        });
    });
    assert!(wait_until(window, |window| {
        window.read(|app| {
            view.read(app)
                .active_session()
                .is_some_and(|session| session.workspaces().len() == 1)
        })
    }));
    let first_workspace =
        window.read(|app| view.read(app).active_session().unwrap().workspaces()[0].id());

    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::CreateWorkspace {
                name: None,
                root_directory: second_root.0.clone(),
            });
        });
    });
    // The Session grows with the LayoutChanged event; the view switches on the
    // LayoutApplied reply behind it, so wait for both.
    assert!(
        wait_until(window, |window| {
            window.read(|app| {
                let view = view.read(app);
                view.active_session()
                    .is_some_and(|session| session.workspaces().len() == 2)
                    && view
                        .presented()
                        .is_some_and(|(_, _, workspace_id, _)| workspace_id != first_workspace)
            })
        }),
        "the created Workspace is shown"
    );
    let second_workspace = window.read(|app| {
        view.read(app)
            .presented()
            .map(|(_, _, workspace_id, _)| workspace_id)
            .unwrap()
    });

    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::CreateTab {
                name: None,
                cwd_from: None,
                workspace_id: second_workspace,
            });
        });
    });
    let mut tab_state = None;
    assert!(wait_until(window, |window| {
        tab_state = window.read(|app| {
            let session = view.read(app).active_session()?;
            let workspace = session.workspace(second_workspace)?;
            (workspace.tabs().len() == 2).then(|| {
                (
                    workspace.tabs()[0].id(),
                    workspace.tabs()[1].id(),
                    workspace.tabs()[1].focused_pane().unwrap().id(),
                )
            })
        });
        tab_state.is_some()
    }));
    let (first_tab, active_tab, focused_pane) = tab_state.unwrap();

    window.update(|window, cx| _ = window.draw(cx));
    let workspace = window
        .debug_bounds(sidebar_workspace_selector(first_workspace))
        .expect("the non-active Workspace should render in the sidebar");
    let drop_target = window
        .debug_bounds(sidebar_workspace_selector(second_workspace))
        .expect("the drop target Workspace should render in the sidebar");
    window.simulate_mouse_down(workspace.center(), MouseButton::Left, Modifiers::default());
    window.simulate_mouse_move(
        drop_target.center(),
        MouseButton::Left,
        Modifiers::default(),
    );
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    window.simulate_mouse_move(
        drop_target.center(),
        MouseButton::Left,
        Modifiers::default(),
    );
    window.simulate_mouse_up(
        drop_target.center(),
        MouseButton::Left,
        Modifiers::default(),
    );
    assert!(wait_until(window, |window| {
        window.read(|app| {
            view.read(app).active_session().is_some_and(|session| {
                session.workspaces()[0].id() == second_workspace
                    && session.workspaces()[1].id() == first_workspace
            })
        })
    }));

    // Each Tab widens for its shell's title, which would move the drop target.
    title_every_pane(window, &view, "runner@ci-host: ~/projects/condr");
    let tab = window
        .debug_bounds(tab_selector(first_tab))
        .expect("the non-active Tab should render");
    let tab_target = window
        .debug_bounds(tab_selector(active_tab))
        .expect("the drop target Tab should render");
    let hover = |window: &mut VisualTestContext, at: gpui_kit::Point<gpui_kit::Pixels>| {
        // The first move starts the drag; the next one reaches the target.
        for _ in 0..2 {
            window.simulate_mouse_move(at, MouseButton::Left, Modifiers::default());
            window.run_until_parked();
            window.update(|window, cx| _ = window.draw(cx));
        }
        window
            .debug_bounds("drop-indicator")
            .map(|line| line.center().x)
    };
    window.simulate_mouse_down(tab.center(), MouseButton::Left, Modifiers::default());
    // After the first Tab and before the second is one slot: one line, in the middle of
    // the gap between them, whichever Tab the pointer is over.
    let middle = (tab.right() + tab_target.left()) / 2.;
    let near = |x: Option<gpui_kit::Pixels>| x.is_some_and(|x| (x - middle).abs() <= px(1.));
    let before_second = hover(window, point(tab_target.left() + px(4.), tab.center().y));
    let after_first = hover(window, point(tab.right() - px(4.), tab.center().y));
    assert!(
        near(before_second) && near(after_first),
        "the line at {before_second:?} and {after_first:?} should sit at {middle:?}"
    );
    // Let go in the gap past the last Tab, where the line shows, the Tab still lands.
    let past_last = point(tab_target.right() + px(2.), tab.center().y);
    assert!(hover(window, past_last).is_some(), "the gap keeps the line");
    window.simulate_mouse_up(past_last, MouseButton::Left, Modifiers::default());
    assert!(wait_until(window, |window| {
        window.read(|app| {
            view.read(app).active_session().is_some_and(|session| {
                let workspace = session.workspace(second_workspace).unwrap();
                workspace.tabs()[0].id() == active_tab && workspace.tabs()[1].id() == first_tab
            })
        })
    }));

    let assert_identity = |session: &Session| {
        assert_eq!(
            session
                .tab(active_tab)
                .unwrap()
                .focused_pane()
                .unwrap()
                .id(),
            focused_pane
        );
    };
    window.read(|app| {
        let condr = view.read(app);
        assert_eq!(
            condr
                .presented()
                .map(|(_, _, workspace_id, tab_id)| (workspace_id, tab_id)),
            Some((second_workspace, active_tab)),
            "reordering leaves the view where it was"
        );
        assert_identity(condr.active_session().unwrap());
    });
    let authoritative = Session::restore(server.handle.snapshot()).unwrap();
    assert_eq!(authoritative.workspaces()[0].id(), second_workspace);
    assert_eq!(authoritative.workspaces()[1].id(), first_workspace);
    assert_eq!(
        authoritative.workspace(second_workspace).unwrap().tabs()[0].id(),
        active_tab
    );
    assert_eq!(
        authoritative.workspace(second_workspace).unwrap().tabs()[1].id(),
        first_tab
    );
    assert_identity(&authoritative);
}

#[test]
fn new_workspace_round_trip_updates_gui_from_real_server() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, server) = connected_condr(&mut cx);
    let button = window
        .debug_bounds("open-project")
        .expect("new workspace button should be rendered");
    window.simulate_click(button.center(), Modifiers::default());
    assert!(window.did_prompt_for_paths());
    let workspace_root = empty_root();
    let selected_root = workspace_root.clone();
    window.simulate_path_prompt_response(move |_| Some(vec![selected_root]));

    let received = wait_until(window, |window| {
        window.read(|app| {
            view.read(app)
                .active_session()
                .is_some_and(|session| !session.workspaces().is_empty())
        })
    });
    assert!(
        received,
        "GUI did not render the workspace created by the real server; server workspaces: {}, client workspaces: {}, client sequence: {}, connection error: {:?}",
        condr_core::Session::restore(server.handle.snapshot())
            .unwrap()
            .workspaces()
            .len(),
        window.read(|app| view
            .read(app)
            .connection(1)
            .unwrap()
            .session()
            .unwrap()
            .workspaces()
            .len()),
        window.read(|app| view.read(app).connection(1).unwrap().model.sequence()),
        window.read(|app| view.read(app).last_error.clone()),
    );
    assert_eq!(
        window.read(|app| {
            view.read(app)
                .active_session()
                .unwrap()
                .workspaces()
                .first()
                .unwrap()
                .root_directory()
                .to_path_buf()
        }),
        workspace_root
    );

    let new_tab = window
        .debug_bounds("new-tab")
        .expect("new tab button should be rendered after workspace creation");
    window.simulate_click(new_tab.center(), Modifiers::default());
    // The Tab arrives in LayoutChanged, and the reply that shows it after; wait for both.
    let tab_created = wait_until(window, |window| {
        window.read(|app| {
            view.read(app)
                .presented()
                .is_some_and(|(_, session, _, tab_id)| {
                    session.workspaces().first().is_some_and(|workspace| {
                        workspace.tabs().len() == 2 && workspace.tabs()[1].id() == tab_id
                    })
                })
        })
    });
    assert!(
        tab_created,
        "GUI did not render and show the tab created by the real server"
    );

    // The Client that created the Tab shows it (ADR 0021).
    let new_pane = window
        .read(|app| {
            let (_, session, _, tab_id) = view.read(app).presented()?;
            let workspace = session.workspaces().first()?;
            assert_eq!(tab_id, workspace.tabs()[1].id(), "the new Tab is shown");
            Some(session.tab(tab_id)?.focused_pane()?.id())
        })
        .unwrap();
    let new_tab_focused = wait_until(window, |window| {
        let (terminal_ready, focus) = window.read(|app| {
            let condr = view.read(app);
            (
                condr.connection(1).is_some_and(|connection| {
                    connection.model.terminals().contains_key(&new_pane)
                        && !connection.model.exited().contains(&new_pane)
                }),
                condr
                    .panels
                    .get(&(1, new_pane))
                    .map(|panel| panel.read(app).focus_handle.clone()),
            )
        });
        terminal_ready
            && focus.is_some_and(|focus| window.update(|window, _| focus.is_focused(window)))
    });
    assert!(
        new_tab_focused,
        "the terminal in a newly created Tab did not receive keyboard focus"
    );
    window.update(|window, cx| _ = window.draw(cx));
    assert!(
        window.debug_bounds(terminal_selector(new_pane)).is_some(),
        "the terminal in a newly created Tab was not painted before text input"
    );
    window.simulate_input("CONDR_NEW_TAB_FOCUS");
    let new_tab_received_input = wait_until(window, |window| {
        window.read(|app| {
            view.read(app)
                .connection(1)
                .and_then(|connection| connection.model.terminals().get(&new_pane))
                .is_some_and(|terminal| {
                    terminal
                        .view
                        .cells
                        .iter()
                        .map(|cell| cell.text.as_str())
                        .collect::<String>()
                        .contains("CONDR_NEW_TAB_FOCUS")
                })
        })
    });
    assert!(
        new_tab_received_input,
        "the terminal in a newly created Tab did not receive text input"
    );

    let active_tab = window
        .read(|app| view.read(app).presented().map(|(_, _, _, tab_id)| tab_id))
        .unwrap();
    let tab = window
        .debug_bounds(tab_selector(active_tab))
        .expect("active Tab should be rendered");
    window.simulate_mouse_down(tab.center(), MouseButton::Right, Modifiers::default());
    window.run_until_parked();
    window.update(|window, cx| {
        _ = window.draw(cx);
    });
    window.simulate_keystrokes("down enter");
    window.run_until_parked();
    assert!(
        window.update(|window, cx| window.has_active_dialog(cx)),
        "Rename Tab should open from its context menu"
    );
    window.update(|window, cx| window.close_dialog(cx));
    window.run_until_parked();

    let initial_pane = window
        .read(|app| {
            let (_, session, _, tab_id) = view.read(app).presented()?;
            Some(session.tab(tab_id)?.focused_pane()?.id())
        })
        .unwrap();
    let initial_terminal = terminal_selector(initial_pane);
    let terminal_ready = wait_until(window, |window| {
        window.read(|app| {
            view.read(app).connection(1).is_some_and(|connection| {
                connection
                    .model
                    .terminals()
                    .keys()
                    .any(|pane_id| !connection.model.exited().contains(pane_id))
            })
        }) && window.debug_bounds(initial_terminal).is_some()
    });
    assert!(terminal_ready, "GUI did not render the server PTY");

    let terminal = window.debug_bounds(initial_terminal).unwrap();
    window.simulate_mouse_down(terminal.center(), MouseButton::Right, Modifiers::default());
    window.simulate_mouse_up(terminal.center(), MouseButton::Right, Modifiers::default());
    window.run_until_parked();
    window.update(|window, cx| {
        _ = window.draw(cx);
    });
    let terminal_focus = window.read(|app| {
        view.read(app).panels[&(1, initial_pane)]
            .read(app)
            .focus_handle
            .clone()
    });
    assert!(
        window.update(|window, _| terminal_focus.is_focused(window)),
        "right-clicking a Pane must keep focus in the terminal"
    );
    let pane_menu = window
        .debug_bounds(leaked_selector(format!(
            "terminal-pane-menu-{}",
            initial_pane.as_u64()
        )))
        .expect("Pane actions button should be rendered");
    window.simulate_mouse_down(pane_menu.center(), MouseButton::Left, Modifiers::default());
    window.simulate_mouse_up(pane_menu.center(), MouseButton::Left, Modifiers::default());
    window.run_until_parked();
    window.update(|window, cx| {
        _ = window.draw(cx);
    });
    // Find leads the menu, in a group of its own (ADR 0077).
    window.simulate_keystrokes("down down enter");
    let split_right = wait_until(window, |window| {
        window.read(|app| {
            view.read(app)
                .presented()
                .is_some_and(|(_, session, _, tab_id)| {
                    session.tab(tab_id).unwrap().panes().len() == 2
                })
        })
    });
    assert!(split_right, "Pane actions menu did not split right");
    assert!(
        wait_until_event_driven(window, |window| {
            window.read(|app| {
                view.read(app)
                    .connection(1)
                    .is_some_and(ServerConnection::can_mutate)
            })
        }),
        "GUI did not finish synchronizing the split"
    );

    let (pane_to_focus, rebuilds_before_focus) = window.read(|app| {
        let condr = view.read(app);
        let (_, session, _, tab_id) = condr.presented().unwrap();
        let tab = session.tab(tab_id).unwrap();
        let focused = tab.focused_pane().unwrap().id();
        let other = tab
            .panes()
            .iter()
            .find(|pane| pane.id() != focused)
            .unwrap()
            .id();
        (other, condr.dock_rebuild_count)
    });
    let other_terminal = window
        .debug_bounds(terminal_selector(pane_to_focus))
        .expect("the other Pane should be rendered");
    window.simulate_click(other_terminal.center(), Modifiers::default());
    let pane_focused = wait_until(window, |window| {
        window.read(|app| {
            view.read(app)
                .presented()
                .is_some_and(|(_, session, _, tab_id)| {
                    session.tab(tab_id).unwrap().focused_pane().unwrap().id() == pane_to_focus
                })
        })
    });
    assert!(pane_focused, "clicking a Pane did not focus it");
    assert_eq!(
        window.read(|app| view.read(app).dock_rebuild_count),
        rebuilds_before_focus,
        "focus-only updates must not rebuild Dock"
    );

    let split_down_shortcut = if cfg!(target_os = "macos") {
        "cmd-shift-d"
    } else {
        "alt-shift--"
    };
    window.simulate_keystrokes(split_down_shortcut);
    let split_down = wait_until(window, |window| {
        window.read(|app| {
            view.read(app)
                .presented()
                .is_some_and(|(_, session, _, tab_id)| {
                    session.tab(tab_id).unwrap().panes().len() == 3
                })
        })
    });
    assert!(split_down, "Alt+Shift+- did not split down");

    // The new Pane's shell must show its prompt before anything is typed: input that
    // arrives while bash is still setting up the terminal is discarded, which is what
    // happens on a slow CI runner.
    let new_pane = window
        .read(|app| {
            let (_, session, _, tab_id) = view.read(app).presented()?;
            Some(session.tab(tab_id)?.focused_pane()?.id())
        })
        .unwrap();
    let prompt_ready = wait_until(window, |window| {
        let (prompt, focus) = window.read(|app| {
            let condr = view.read(app);
            (
                condr
                    .connection(1)
                    .and_then(|connection| connection.model.terminals().get(&new_pane))
                    .is_some_and(|terminal| {
                        terminal
                            .view
                            .cells
                            .iter()
                            .any(|cell| !cell.text.trim().is_empty())
                    }),
                condr
                    .panels
                    .get(&(1, new_pane))
                    .map(|panel| panel.read(app).focus_handle.clone()),
            )
        });
        prompt && focus.is_some_and(|focus| window.update(|window, _| focus.is_focused(window)))
    });
    assert!(
        prompt_ready,
        "the split Pane's shell did not show a prompt with keyboard focus"
    );

    window.simulate_input("printf CONDR_E2E");
    window.simulate_keystrokes("enter");

    let output_received = wait_until(window, |window| {
        window.read(|app| {
            view.read(app).connection(1).is_some_and(|connection| {
                connection.model.terminals().values().any(|terminal| {
                    terminal
                        .view
                        .cells
                        .iter()
                        .map(|cell| cell.text.as_str())
                        .collect::<String>()
                        .contains("CONDR_E2E")
                })
            })
        })
    });
    assert!(
        output_received,
        "GUI did not receive output from the server PTY"
    );

    let active_tab = window.read(|app| view.read(app).presented().map(|(_, _, _, tab_id)| tab_id));
    window.simulate_keystrokes("ctrl-tab");
    let tab_switched = wait_until(window, |window| {
        let next_tab =
            window.read(|app| view.read(app).presented().map(|(_, _, _, tab_id)| tab_id));
        next_tab.is_some() && next_tab != active_tab
    });
    assert!(
        tab_switched,
        "Ctrl+Tab did not switch tabs through the real server"
    );
}

#[test]
fn visual_context_can_resize_condr_window() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (_, window, _server) = connected_condr(&mut cx);
    window.simulate_resize(size(px(1280.), px(720.)));
    let bounds = window
        .debug_bounds("condr-sidebar")
        .expect("sidebar should remain rendered");
    assert!(bounds.size.width > px(0.));
    assert!(bounds.size.height > px(0.));
}

#[test]
fn a_program_that_fails_to_start_is_one_copyable_toast() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.spawn_launch(
                "Couldn't open notes in Nothing".into(),
                || Err(std::io::Error::other("not installed")),
                cx,
            )
            .detach()
        })
    });
    assert!(wait_until(window, |window| {
        window
            .read(|app| view.read(app).last_error.clone())
            .as_deref()
            == Some("Couldn't open notes in Nothing: not installed")
    }));
}

/// New Workspace's chooser and its forms, against a real Server (ADR 0059).
#[test]
fn new_workspace_chooses_a_way_and_makes_a_directory_on_the_server() {
    use crate::app::NewWorkspaceWay;
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(|cx| {
        gpui_kit::init(cx);
        super::super::super::startup::bind_keys(cx);
    });
    let (view, window, _server) = connected_condr(&mut cx);
    let draw = |window: &mut VisualTestContext| {
        window.run_until_parked();
        window.update(|window, cx| _ = window.draw(cx));
    };
    let form = |window: &mut VisualTestContext| {
        window.read(|app| {
            view.read(app)
                .new_workspace
                .as_ref()
                .map(|dialog| dialog.chooser.form)
        })
    };

    // The chooser moves with Up and Down, and Esc in a form goes back to it.
    window.update(|window, cx| {
        view.update(cx, |this, cx| this.open_new_workspace(1, None, window, cx))
    });
    draw(window);
    assert!(window.debug_bounds("new-workspace-chooser").is_some());
    assert_eq!(form(window), Some(None));
    window.simulate_keystrokes("down enter");
    draw(window);
    assert_eq!(form(window), Some(Some(NewWorkspaceWay::CloneRepository)));
    assert!(window.debug_bounds("new-workspace-url").is_some());
    window.simulate_input("git@github.com:condrdev/condr.git");
    draw(window);
    let name = window.read(|app| {
        let dialog = view.read(app).new_workspace.as_ref().unwrap();
        dialog.name.read(app).value().to_string()
    });
    assert_eq!(name, "condr", "the name follows the URL");
    window.simulate_keystrokes("escape");
    draw(window);
    assert_eq!(form(window), Some(None));
    assert!(window.update(|window, cx| window.has_active_dialog(cx)));
    window.simulate_keystrokes("escape");
    draw(window);
    assert!(!window.update(|window, cx| window.has_active_dialog(cx)));
    assert!(window.read(|app| view.read(app).new_workspace.is_none()));

    // New Directory from the Welcome page, under a parent the native picker chose.
    let parent = std::env::temp_dir().join(format!(
        "condr-gui-new-directory-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(parent.join("taken")).unwrap();
    let parent = std::fs::canonicalize(parent).unwrap();
    let row = window
        .debug_bounds("new-directory")
        .expect("the Welcome page lists New Directory");
    window.simulate_click(row.center(), Modifiers::default());
    draw(window);
    assert_eq!(form(window), Some(Some(NewWorkspaceWay::NewDirectory)));
    let change = window
        .debug_bounds("new-workspace-change-parent")
        .expect("the form offers Change…");
    window.simulate_click(change.center(), Modifiers::default());
    window.run_until_parked();
    assert!(window.did_prompt_for_paths());
    let chosen = parent.clone();
    window.simulate_path_prompt_response(move |_| Some(vec![chosen]));
    assert!(wait_until(window, |window| {
        window.read(|app| {
            view.read(app)
                .new_workspace
                .as_ref()
                .is_some_and(|dialog| dialog.taken.is_some() && dialog.parent.is_some())
        })
    }));
    assert_eq!(
        window.read(|app| view
            .read(app)
            .new_workspace
            .as_ref()
            .unwrap()
            .parent
            .clone()),
        Some(parent.clone())
    );

    // A name the parent already holds is marked before anything is sent.
    window.simulate_input("taken");
    draw(window);
    assert!(window.debug_bounds("field-error").is_some());
    window.update(|window, cx| window.dispatch_action(Box::new(Confirm { secondary: false }), cx));
    draw(window);
    assert!(window.update(|window, cx| window.has_active_dialog(cx)));

    window.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-a"
    } else {
        "ctrl-a"
    });
    window.simulate_input("fresh");
    draw(window);
    assert!(window.debug_bounds("field-error").is_none());
    window.update(|window, cx| window.dispatch_action(Box::new(Confirm { secondary: false }), cx));
    let fresh = parent.join("fresh");
    assert!(
        wait_until(window, |window| {
            window.read(|app| {
                view.read(app).active_session().is_some_and(|session| {
                    session
                        .workspaces()
                        .iter()
                        .any(|workspace| workspace.root_directory() == fresh)
                })
            })
        }),
        "the Server never opened the new directory: {:?}",
        window.read(|app| view.read(app).last_error.clone())
    );
    assert!(fresh.is_dir());
    let _ = std::fs::remove_dir_all(parent);
}

/// Waits out New Worktree's fetch, whose note under From moves every row below it as the
/// fetch ends, so a click aimed before it lands elsewhere.
fn fetched(window: &mut VisualTestContext, view: &Entity<Condr>, parent: WorkspaceId) {
    assert!(wait_until(window, |window| window.read(|app| {
        view.read(app)
            .branch_source_for(1, parent)
            .is_some_and(|source| source.fetching.is_none() && source.listed.is_some())
    })));
}
