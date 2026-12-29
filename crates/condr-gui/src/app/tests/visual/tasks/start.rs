//! Starting a Task: its defaults, waiting for its Agent, and answers across a recovery.

use super::*;

#[test]
fn start_takes_its_defaults_and_a_successful_start_selects_the_agent() {
    let _serial_guard = acquire_visual_test_lock();
    let repository = TestDirectory::new("tasks-start");
    run_git(&repository.0, ["init", "--initial-branch", "main"]);
    run_git(&repository.0, ["config", "user.name", "Condr Tests"]);
    run_git(
        &repository.0,
        ["config", "user.email", "condr@example.invalid"],
    );
    run_git(&repository.0, ["commit", "--allow-empty", "-m", "initial"]);
    let mut cx = TestAppContext::single();
    let (view, window, _server, mut cli) = tasks_gui(&mut cx);
    let other_root = std::env::temp_dir().join("condr-tasks-start-other");
    std::fs::create_dir_all(&other_root).unwrap();
    for root in [repository.0.clone(), other_root] {
        window.update(|_, cx| {
            view.update(cx, |this, _| {
                this.send_layout(LayoutCommand::CreateWorkspace {
                    name: None,
                    root_directory: root.clone(),
                });
            });
        });
        let root = root.clone();
        assert!(wait_until(window, |window| window.read(|app| {
            view.read(app)
                .active_session()
                .is_some_and(|session| session.workspace_by_root(&root).is_some())
        })));
    }
    // A repository Workspace is one whose Git state the Server reported.
    assert!(wait_until(window, |window| window.read(|app| {
        view.read(app)
            .connection(1)
            .is_some_and(|connection| !connection.model.workspace_git().is_empty())
    })));
    let (repository_workspace, other_workspace) = window.read(|app| {
        let session = view.read(app).active_session().unwrap();
        (
            session.workspace_by_root(&repository.0).unwrap().id(),
            session.workspaces()[1].id(),
        )
    });
    let title = "Fix the login redirect";
    let task_id = create_task(&mut cli, title, Some(repository.0.clone()));
    assert!(wait_until(window, |window| gui_tasks(window, &view).len() == 1));
    window.update(|window, cx| view.update(cx, |this, cx| this.toggle_tasks(window, cx)));
    draw(window);
    click(window, todo_card(task_id));
    assert!(wait_until(window, |window| window.read(|app| {
        view.read(app)
            .connection(1)
            .unwrap()
            .agents
            .available
            .is_some()
    })));
    // Whatever this machine has on PATH, the Device offers one Agent here.
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.connection_mut(1).unwrap().agents.available = Some(vec![AgentKind::Claude]);
            cx.notify();
        })
    });
    draw(window);
    let plan = |window: &mut VisualTestContext| {
        window.read(|app| {
            let view = view.read(app);
            let plan = view
                .start_plan(view.tasks.form.as_ref().unwrap(), app)
                .unwrap();
            (plan.place, plan.workspace, plan.blocked.is_some())
        })
    };
    use crate::app::tasks::Where;
    assert_eq!(
        plan(window),
        (Where::Existing, Some(repository_workspace), false),
        "the repository's own Workspace, which no Task holds"
    );

    // Another Task holds it: greyed with that Task's title, and a new worktree on the
    // Server's branch is the default.
    let mut holder = gui_tasks(window, &view)[&task_id].clone();
    holder.id = TaskId::from_u128(99);
    holder.title = "Another task".into();
    holder.workspace = Some(repository_workspace);
    put_task(window, &view, holder.clone());
    assert_eq!(plan(window).0, Where::NewWorktree);
    assert!(window.debug_bounds("task-start-branch").is_some());
    let branch = window.read(|app| {
        view.read(app)
            .tasks
            .form
            .as_ref()
            .unwrap()
            .start
            .worktree
            .as_ref()
            .unwrap()
            .borrow()
            .branch
            .read(app)
            .value()
            .to_string()
    });
    assert_eq!(branch, "worktree/fix-the-login-redirect");
    let held = window.read(|app| {
        let view = view.read(app);
        view.start_plan(view.tasks.form.as_ref().unwrap(), app)
            .unwrap()
            .options
            .workspaces
    });
    assert_eq!(held[0].holder.as_deref(), Some("Another task"));
    assert_eq!(held[1].holder, None);

    // A branch checked out elsewhere is refused under its field, once the form has its
    // branches and location.
    assert!(wait_until(window, |window| window.read(|app| {
        let view = view.read(app);
        let form = view
            .tasks
            .form
            .as_ref()
            .unwrap()
            .start
            .worktree
            .clone()
            .unwrap();
        view.check_new_worktree(&form.borrow(), app).is_ok()
    })));
    let sent = capture(window, &view);
    click(window, "task-start-button");
    let request_id = sent
        .try_iter()
        .find_map(|message| match message {
            ClientMessage::Call(Call {
                id: request_id,
                request:
                    Request::Task(TaskRequest::StartTask(TaskStart {
                        task,
                        place:
                            Some(StartPlace::NewWorktree {
                                branch,
                                start,
                                folder: Some(_),
                                copy_include: false,
                            }),
                        agent: AgentKind::Claude,
                        setup: condr_core::WorktreeSetup::Skip,
                        chat: false,
                    })),
                ..
            }) if task == task_id
                && branch.as_deref() == Some("worktree/fix-the-login-redirect")
                && start.as_deref() == Some("main") =>
            {
                Some(request_id)
            }
            _ => None,
        })
        .expect("Start sends the place and the Agent");
    answered(
        window,
        &view,
        Answer::StartTask {
            id: request_id,
            request: claude_start(task_id),
            outcome: Err(Failure::new(
                kind::BRANCH_CHECKED_OUT,
                "worktree/fix-the-login-redirect is checked out elsewhere",
            )),
        },
    );
    assert!(inside(window, "field-error", "task-start"));
    assert!(window.read(|app| view.read(app).last_error.is_none()));

    // Create Worktree opened and closed beside it leaves the Task's form its own: typing
    // its branch still names its folder, and Start waits while a field does not hold.
    let task_worktree = window.read(|app| {
        view.read(app)
            .tasks
            .form
            .as_ref()
            .unwrap()
            .start
            .worktree
            .clone()
            .unwrap()
    });
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.prompt_create_worktree_on(1, repository_workspace, None, window, cx)
        })
    });
    window.run_until_parked();
    assert!(window.read(|app| {
        view.read(app)
            .new_worktree
            .as_ref()
            .is_some_and(|dialog| !std::rc::Rc::ptr_eq(dialog, &task_worktree))
    }));
    window.update(|window, cx| {
        window.dispatch_action(Box::new(gpui_kit::component::dialog::Cancel), cx)
    });
    window.run_until_parked();
    let task_branch = task_worktree.borrow().branch.clone();
    window.update(|window, cx| task_branch.update(cx, |input, cx| input.focus(window, cx)));
    let retype = |window: &mut VisualTestContext, branch: &str| {
        window.simulate_keystrokes(&format!("{SECONDARY}-a backspace"));
        window.simulate_input(branch);
        draw(window);
    };
    // Clearing the branch to retype it keeps New branch, and so the field, on.
    retype(window, "");
    assert!(window.read(|app| {
        let view = view.read(app);
        view.start_plan(view.tasks.form.as_ref().unwrap(), app)
            .unwrap()
            .unready
    }));
    retype(window, "fix/again");
    let created = window.read(|app| {
        view.read(app)
            .check_new_worktree(&task_worktree.borrow(), app)
            .unwrap()
    });
    assert_eq!(
        (created.branch.as_str(), created.folder.name.as_str()),
        ("fix/again", "fix-again")
    );
    retype(window, "worktree/fix-the-login-redirect");

    // The other Workspace instead; with nothing free, Start says where to open one.
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.choose_task_workspace(other_workspace, cx)
        })
    });
    assert_eq!(
        plan(window),
        (Where::Existing, Some(other_workspace), false)
    );
    let mut second = holder.clone();
    second.id = TaskId::from_u128(98);
    second.workspace = Some(other_workspace);
    put_task(window, &view, second.clone());
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            let connection = this.connection_mut(1).unwrap();
            let mut task = connection.model.tasks().unwrap()[&task_id].clone();
            task.repository = Some("/nowhere/cli".into());
            connection
                .put_event(SessionEvent::TaskChanged(task))
                .unwrap();
            cx.notify();
        })
    });
    draw(window);
    assert!(window.debug_bounds("task-start-open-first").is_some());
    assert!(plan(window).2, "nothing to offer disables Start");
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            let connection = this.connection_mut(1).unwrap();
            for task in [holder.id, second.id] {
                connection
                    .put_event(SessionEvent::TaskRemoved { task })
                    .unwrap();
            }
            let mut task = connection.model.tasks().unwrap()[&task_id].clone();
            task.repository = Some(repository.0.clone());
            connection
                .put_event(SessionEvent::TaskChanged(task))
                .unwrap();
            cx.notify();
        })
    });
    draw(window);

    // Start again, in the repository's Workspace: a Start under way reads "Starting…"
    // in To do.
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.choose_task_workspace(repository_workspace, cx)
        })
    });
    draw(window);
    click(window, "task-start-button");
    let request_id = sent
        .try_iter()
        .find_map(|message| match message {
            ClientMessage::Call(Call {
                id: request_id,
                request:
                    Request::Task(TaskRequest::StartTask(TaskStart {
                        place: Some(StartPlace::Workspace(workspace)),
                        ..
                    })),
                ..
            }) if workspace == repository_workspace => Some(request_id),
            _ => None,
        })
        .expect("Start sends the Workspace chosen");
    let mut starting = gui_tasks(window, &view)[&task_id].clone();
    starting.starting = true;
    event(window, &view, SessionEvent::TaskChanged(starting.clone()));
    assert!(
        window
            .debug_bounds(leaked_selector(format!(
                "tasks-todo-starting-1-{}",
                task_id
            )))
            .is_some()
    );
    assert!(window.debug_bounds("task-start-blocked").is_some());

    // It started: the card is selected with the keyboard in the new Pane, and the
    // Agent's card carries the Task's title once it comes.
    let (tab_id, pane_id) = window.read(|app| {
        let tab = &view
            .read(app)
            .active_session()
            .unwrap()
            .workspace(repository_workspace)
            .unwrap()
            .tabs()[0];
        (tab.id(), tab.panes()[0].id())
    });
    let mut started = starting;
    started.starting = false;
    started.workspace = Some(repository_workspace);
    event(window, &view, SessionEvent::TaskChanged(started));
    answered(
        window,
        &view,
        Answer::StartTask {
            id: request_id,
            request: claude_start(task_id),
            outcome: Ok(TaskStarted {
                workspace_id: repository_workspace,
                tab_id,
                pane_id,
            }),
        },
    );
    assert!(window.read(|app| view.read(app).tasks.form.is_none()));
    let task_card = leaked_selector(format!("tasks-task-1-{}", task_id));
    assert!(inside(window, task_card, "tasks-column-working"));
    assert_eq!(target(window, &view), Some((1, pane_id)));
    // No Agent within the wait: "No agent running", and one toast for this Start.
    assert!(window.read(|app| view.read(app).last_error.is_none()));
    window
        .executor()
        .advance_clock(crate::app::tasks::AGENT_WAIT);
    window.run_until_parked();
    draw(window);
    assert!(inside(window, task_card, "tasks-column-idle"));
    assert!(window.read(|app| view.read(app).last_error.is_some()));
    agent_changed(
        window,
        &view,
        pane_id,
        Some(AgentSnapshot {
            session_id: None,
            kind: AgentKind::Claude,
            state: AgentState::Working,
            detail: None,
        }),
    );
    let agent_card = leaked_selector(format!("tasks-card-1-{}", pane_id.as_u64()));
    assert!(window.debug_bounds(task_card).is_none());
    assert!(inside(window, agent_card, "tasks-column-working"));
    assert_eq!(
        window.read(|app| view.read(app).main_view().tasks.selection.unwrap().pane_id),
        pane_id
    );
    assert!(window.debug_bounds("tasks-archive-task").is_some());
}

#[test]
fn a_new_task_saved_offers_the_new_worktree_form() {
    let _serial_guard = acquire_visual_test_lock();
    let repository = TestDirectory::new("tasks-start-new");
    run_git(&repository.0, ["init", "--initial-branch", "main"]);
    let mut cx = TestAppContext::single();
    let (view, window, _server, _cli) = tasks_gui(&mut cx);
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::CreateWorkspace {
                name: None,
                root_directory: repository.0.clone(),
            });
        });
    });
    assert!(wait_until(window, |window| presented(window, &view).is_some()));
    let (repository_workspace, _) = presented(window, &view).unwrap();
    window.update(|window, cx| view.update(cx, |this, cx| this.toggle_tasks(window, cx)));
    draw(window);
    click(window, "tasks-new-task");
    window.simulate_input("Fix the login redirect");
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.choose_task_repository(Some(repository.0.clone()), cx)
        })
    });
    click(window, "task-form-save");
    assert!(wait_until(window, |window| form_home(window, &view).is_some()));
    // Without closing the form first, as opening a saved Task's would.
    assert!(wait_until(window, |window| window.read(|app| {
        view.read(app)
            .tasks
            .form
            .as_ref()
            .and_then(|form| form.start.worktree.clone())
            .is_some_and(|worktree| worktree.borrow().parent == repository_workspace)
    })));
}

#[test]
fn a_task_started_again_waits_afresh_for_its_agent() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, mut cli) = tasks_gui(&mut cx);
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::CreateWorkspace {
                name: None,
                root_directory: empty_root(),
            });
        });
    });
    assert!(wait_until(window, |window| presented(window, &view).is_some()));
    let (workspace_id, _) = presented(window, &view).unwrap();
    let task = create_task(&mut cli, "Fix the login redirect", None);
    assert!(wait_until(window, |window| gui_tasks(window, &view).len() == 1));
    let _sent = capture(window, &view);
    let mut record = gui_tasks(window, &view)[&task].clone();
    let waiting = |window: &mut VisualTestContext| {
        window.read(|app| {
            view.read(app)
                .connection(1)
                .unwrap()
                .device_tasks
                .waiting
                .contains_key(&task)
        })
    };
    record.workspace = Some(workspace_id);
    event(window, &view, SessionEvent::TaskChanged(record.clone()));
    assert!(waiting(window));
    // Its Workspace closed: back in To do, and the wait is over.
    record.workspace = None;
    event(window, &view, SessionEvent::TaskChanged(record.clone()));
    assert!(!waiting(window));
    window.executor().advance_clock(Duration::from_secs(20));
    record.workspace = Some(workspace_id);
    event(window, &view, SessionEvent::TaskChanged(record));
    // The first Start's thirty seconds pass; the second's have not.
    window.executor().advance_clock(Duration::from_secs(15));
    window.run_until_parked();
    assert!(
        waiting(window),
        "the first Start's timer leaves the second's wait"
    );
    window.executor().advance_clock(Duration::from_secs(20));
    window.run_until_parked();
    assert!(!waiting(window));
}

#[test]
fn a_recovery_bootstrap_forgets_answers_it_dropped_and_asks_again() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, mut cli) = tasks_gui(&mut cx);
    let task = create_task(&mut cli, "Fix the login redirect", None);
    assert!(wait_until(window, |window| gui_tasks(window, &view).len() == 1));
    window.update(|window, cx| view.update(cx, |this, cx| this.toggle_tasks(window, cx)));
    draw(window);
    open_form(window, &view, task);
    set_title(window, &view, "Fix the login redirect!");
    // A save whose answer, and an Agent request whose answer, writer lag dropped.
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            let connection = this.connection_mut(1).unwrap();
            connection.device_tasks.pending.insert(
                900,
                crate::app::tasks::TaskPurpose::Edit {
                    title: "Fix the login redirect!".into(),
                },
            );
            connection
                .agents
                .pending
                .insert(901, crate::app::agents::AgentPurpose::Hooks);
            // Writer lag dropped the subscription, and the answers with it.
            let (server_id, session_id) = (
                connection.model.server_id().unwrap(),
                connection.model.session_id().unwrap(),
            );
            connection
                .model
                .subscription_rejected(server_id, session_id, "lag", |message| {
                    connection.outbox.send(message)
                });
            this.tasks.form.as_mut().unwrap().saving = Some((1, 900));
        })
    });
    assert!(wait_until(window, |window| window.read(|app| {
        !view
            .read(app)
            .connection(1)
            .unwrap()
            .device_tasks
            .pending
            .contains_key(&900)
    })));
    assert!(window.read(|app| {
        let view = view.read(app);
        view.tasks.form.as_ref().unwrap().saving.is_none()
            && !view
                .connection(1)
                .unwrap()
                .agents
                .pending
                .contains_key(&901)
    }));
    // Save works again, and the Agents are asked for again.
    click(window, "task-form-save");
    assert!(wait_until(window, |window| gui_tasks(window, &view)[&task]
        .title
        .ends_with('!')));
    assert!(wait_until(window, |window| window.read(|app| {
        view.read(app)
            .connection(1)
            .unwrap()
            .agents
            .available
            .is_some()
    })));
}

#[test]
fn agent_answers_land_where_they_were_asked() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, _cli) = tasks_gui(&mut cx);
    let _sent = capture(window, &view);
    use crate::app::agents::AgentPurpose;
    use condr_core::protocol::{AgentHooks, Failure};
    let answer = |window: &mut VisualTestContext, purpose: AgentPurpose| {
        window.update(|_, cx| {
            view.update(cx, |this, cx| {
                let connection = this.connection_mut(1).unwrap();
                connection.agents.pending.clear();
                connection.agents.pending.insert(900, purpose);
                connection.agents.hooks_error = None;
                this.last_error = None;
                cx.notify();
            })
        });
        let failure = || Failure::new("io", "permission denied");
        answered(
            window,
            &view,
            match purpose {
                AgentPurpose::Available | AgentPurpose::ForChats => Answer::ListAvailableAgents {
                    id: 900,
                    request: (),
                    outcome: Err(failure()),
                },
                AgentPurpose::Skill | AgentPurpose::Unread(_) => {
                    unreachable!("Start asks nothing of the Skill and marks nothing unread")
                }
                AgentPurpose::Hooks | AgentPurpose::InstallHooks => Answer::AgentHooks {
                    id: 900,
                    request: AgentHooks {
                        agent: AgentKind::Claude,
                        action: condr_core::agent_hooks::HooksAction::Install,
                    },
                    outcome: Err(failure()),
                },
            },
        );
        window.read(|app| {
            let view = view.read(app);
            (
                view.last_error.is_some(),
                view.connection(1).unwrap().agents.hooks_error.is_some(),
            )
        })
    };
    assert_eq!(
        answer(window, AgentPurpose::Available),
        (true, false),
        "the Agents on PATH: a toast"
    );
    assert_eq!(
        answer(window, AgentPurpose::ForChats),
        (false, false),
        "which of them can have a Chat: nobody asked, so nothing is said"
    );
    assert_eq!(
        answer(window, AgentPurpose::Hooks),
        (false, true),
        "Settings' hooks: its page"
    );
    assert_eq!(
        answer(window, AgentPurpose::InstallHooks),
        (true, false),
        "Start's Install: a toast"
    );
}

#[test]
fn a_task_starts_as_a_chat_only_when_chosen_and_the_agent_can_have_one() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, mut cli) = tasks_gui(&mut cx);
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.set_new_tab_opens(OpensAs::Chat, cx);
            this.send_layout(LayoutCommand::CreateWorkspace {
                name: None,
                root_directory: empty_root(),
            });
        });
    });
    assert!(wait_until(window, |window| presented(window, &view).is_some()));
    let task = create_task(&mut cli, "Fix the login redirect", None);
    assert!(wait_until(window, |window| gui_tasks(window, &view).len() == 1));
    window.update(|window, cx| view.update(cx, |this, cx| this.toggle_tasks(window, cx)));
    draw(window);
    open_form(window, &view, task);
    assert!(wait_until(window, |window| window.read(|app| {
        let connection = view.read(app).connection(1).unwrap();
        connection.agents.available.is_some()
    })));
    let sent = capture(window, &view);
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.connection_mut(1).unwrap().agents.available =
                Some(vec![AgentKind::Claude, AgentKind::Pi]);
            cx.notify();
        })
    });
    draw(window);
    use crate::app::new_chat::OpensAs;
    let start = |window: &mut VisualTestContext| {
        // As after a Start that was refused.
        window.update(|_, cx| {
            view.update(cx, |this, cx| {
                this.tasks.form.as_mut().unwrap().start.request = None;
                cx.notify();
            })
        });
        draw(window);
        click(window, "task-start-button");
        sent.try_iter()
            .find_map(|message| match message {
                ClientMessage::Call(Call {
                    request: Request::Task(TaskRequest::StartTask(start)),
                    ..
                }) => Some((start.agent, start.chat)),
                _ => None,
            })
            .expect("Start sends the Task")
    };
    assert_eq!(
        start(window),
        (AgentKind::Claude, false),
        "a terminal, whatever a new Tab opens as"
    );
    click(window, "task-start-opens-chat");
    assert_eq!(start(window), (AgentKind::Claude, true));
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.tasks.form.as_mut().unwrap().start.agent = Some(AgentKind::Pi);
            cx.notify();
        })
    });
    assert_eq!(
        start(window),
        (AgentKind::Pi, false),
        "that Agent has no Chat"
    );
}

/// The request a hand-made Start answer carries; the GUI reads only its id.
fn claude_start(task: TaskId) -> TaskStart {
    TaskStart {
        task,
        place: None,
        agent: AgentKind::Claude,
        setup: condr_core::WorktreeSetup::Skip,
        chat: false,
    }
}
