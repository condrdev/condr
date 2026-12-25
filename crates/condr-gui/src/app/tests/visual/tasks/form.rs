//! The Task form: saving, leaving with changes, another Client's changes, the
//! description it loads, and moving a To do Task to another Device.

use super::*;

#[test]
fn a_new_task_saves_with_the_shortcut_and_unsaved_changes_ask_before_they_go() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, mut cli) = tasks_gui(&mut cx);
    // A Workspace to start in, so Start waits only for the changes.
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::CreateWorkspace {
                name: None,
                root_directory: empty_root(),
            });
        });
    });
    assert!(wait_until(window, |window| presented(window, &view).is_some()));
    window.update(|window, cx| view.update(cx, |this, cx| this.toggle_tasks(window, cx)));
    draw(window);

    // A new Task has no card and no Start until it is saved.
    click(window, "tasks-new-task");
    assert!(window.debug_bounds("task-form").is_some());
    assert!(window.debug_bounds("task-start-unsaved").is_some());
    assert!(window.debug_bounds("task-start").is_none());
    assert!(gui_tasks(window, &view).is_empty());
    window.simulate_input("Write the release notes");
    click(window, "task-form-save");
    assert!(wait_until(window, |window| form_home(window, &view).is_some()));
    draw(window);
    let (_, saved) = form_home(window, &view).unwrap();
    assert_eq!(
        gui_tasks(window, &view)[&saved].title,
        "Write the release notes"
    );
    assert!(inside(window, todo_card(saved), "tasks-column-to-do"));
    assert!(window.debug_bounds("task-start").is_some());
    assert!(window.debug_bounds("task-start-blocked").is_none());

    // A change disables Start until it is saved.
    click(window, "task-form-title");
    window.simulate_input(" now");
    draw(window);
    assert!(window.debug_bounds("task-start-blocked").is_some());

    // Leaving asks: Cancel stays, Discard goes and keeps the Task as it was.
    let other = create_task(&mut cli, "Fix the login redirect", None);
    assert!(wait_until(window, |window| gui_tasks(window, &view).len() == 2));
    draw(window);
    click(window, todo_card(other));
    assert!(window.update(|window, cx| window.has_active_dialog(cx)));
    click(window, "file-choice-cancel");
    assert_eq!(form_home(window, &view), Some((1, saved)));
    click(window, todo_card(other));
    click(window, "file-choice-discard");
    assert_eq!(form_home(window, &view), Some((1, other)));
    assert_eq!(
        gui_tasks(window, &view)[&saved].title,
        "Write the release notes"
    );

    // The form fetched the description; Save from the dialog keeps a change on the way out.
    assert!(wait_until(window, |window| window.read(|app| {
        view.read(app)
            .tasks
            .form
            .as_ref()
            .and_then(|form| form.saved.as_ref())
            .is_some_and(|saved| saved.description.is_some())
    })));
    click(window, "task-form-title");
    window.simulate_input("!");
    click(window, "tasks-area-close");
    click(window, "file-choice-save");
    // The form goes once its save is in.
    assert!(wait_until(window, |window| window.read(|app| view
        .read(app)
        .tasks
        .form
        .is_none())));
    assert!(wait_until(window, |window| gui_tasks(window, &view)
        [&other]
        .title
        .ends_with('!')));
    let Ok(Ok(TaskResponse::GetTask(task))) = cli.task(TaskRequest::GetTask(other)) else {
        panic!("the Task is there");
    };
    assert_eq!(
        task.description.as_deref(),
        Some("Fix the login redirect, described"),
        "saving a title leaves the description as it was"
    );

    // Archive asks nothing; Delete asks first.
    click(window, todo_card(saved));
    click(window, "task-form-delete");
    assert!(window.update(|window, cx| window.has_active_dialog(cx)));
    window.update(|window, cx| window.dispatch_action(Box::new(Confirm { secondary: false }), cx));
    assert!(wait_until(window, |window| !gui_tasks(window, &view)
        .contains_key(&saved)));
    click(window, todo_card(other));
    click(window, "task-form-archive");
    assert!(wait_until(window, |window| gui_tasks(window, &view).is_empty()));
    assert!(window.read(|app| view.read(app).tasks.form.is_none()));

    // The Archived list unfolds with it, to restore.
    click(window, "tasks-archived");
    let restore = leaked_selector(format!("tasks-restore-1-{}", other));
    assert!(wait_until(window, |window| {
        draw(window);
        window.debug_bounds(restore).is_some()
    }));
    click(window, restore);
    assert!(wait_until(window, |window| gui_tasks(window, &view)
        .contains_key(&other)));
}

#[test]
fn a_click_on_the_cards_background_closes_a_to_do_form_and_keeps_a_new_one() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, mut cli) = tasks_gui(&mut cx);
    let task = create_task(&mut cli, "Fix the login redirect", None);
    assert!(wait_until(window, |window| gui_tasks(window, &view).len() == 1));
    window.update(|window, cx| view.update(cx, |this, cx| this.toggle_tasks(window, cx)));
    draw(window);
    // Inside the Board's padding, beside every card and heading.
    let blank = |window: &mut VisualTestContext| {
        let board = window.debug_bounds("tasks-board").unwrap();
        window.simulate_click(board.origin + point(px(4.), px(4.)), Modifiers::default());
        window.run_until_parked();
        draw(window);
    };

    click(window, todo_card(task));
    assert_eq!(form_home(window, &view), Some((1, task)));
    blank(window);
    assert!(form_home(window, &view).is_none());
    assert!(window.debug_bounds("task-form").is_none());

    // An edited one asks first, as a second click on its card does.
    click(window, todo_card(task));
    click(window, "task-form-title");
    window.simulate_input(" now");
    blank(window);
    assert!(window.update(|window, cx| window.has_active_dialog(cx)));
    click(window, "file-choice-discard");
    assert!(window.debug_bounds("task-form").is_none());

    click(window, "tasks-new-task");
    blank(window);
    assert!(
        window.debug_bounds("task-form").is_some(),
        "a new Task's form stays"
    );
}

#[test]
fn a_form_closes_when_another_client_deletes_its_task_and_follows_one_that_starts() {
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
    let deleted = create_task(&mut cli, "Fix the login redirect", None);
    let started = create_task(&mut cli, "Write the release notes", None);
    assert!(wait_until(window, |window| gui_tasks(window, &view).len() == 2));
    window.update(|window, cx| view.update(cx, |this, cx| this.toggle_tasks(window, cx)));
    draw(window);

    click(window, todo_card(deleted));
    assert_eq!(form_home(window, &view), Some((1, deleted)));
    let Ok(Ok(_)) = cli.task(TaskRequest::DeleteTask(deleted)) else {
        panic!("the other Client deletes it");
    };
    assert!(wait_until(window, |window| form_home(window, &view).is_none()));

    // Another Client starts it: the selection follows to its card, which reads
    // "Starting…" in Working until an Agent comes, and then "No agent running".
    click(window, todo_card(started));
    let mut task = gui_tasks(window, &view)[&started].clone();
    task.workspace = Some(workspace_id);
    event(window, &view, SessionEvent::TaskChanged(task));
    let card = leaked_selector(format!("tasks-task-1-{}", started));
    assert!(window.read(|app| view.read(app).tasks.form.is_none()));
    assert_eq!(
        window.read(|app| view.read(app).main_view().tasks.selection.unwrap().task),
        Some(started)
    );
    assert!(inside(window, card, "tasks-column-working"));
    assert!(window.debug_bounds("tasks-archive-task").is_some());
    assert!(window.debug_bounds("tasks-area-dock").is_some());

    window.update(|_, cx| view.update(cx, |this, cx| this.task_start_settled(1, started, cx)));
    draw(window);
    assert!(inside(window, card, "tasks-column-idle"));
    assert!(
        window.read(|app| view.read(app).last_error.is_none()),
        "only the Client that started it says the Agent did not come"
    );
}

#[test]
fn a_new_device_for_a_to_do_task_creates_it_there_and_deletes_it_here() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, mut cli) = tasks_gui(&mut cx);
    let task_id = create_task(&mut cli, "Fix the login redirect", None);
    assert!(wait_until(window, |window| gui_tasks(window, &view).len() == 1));
    // A second Device that keeps Tasks, whose messages the test answers.
    let (outgoing, box_sent) = std::sync::mpsc::channel();
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            let mut device =
                ServerConnection::new(2, "box".into(), crate::app::tests::tcp("127.0.0.1:9"));
            device
                .apply_bootstrap(SessionBootstrap {
                    settings: Default::default(),
                    server_id: condr_core::protocol::ServerId(77),
                    runtime_epoch: condr_core::protocol::RuntimeEpoch(1),
                    session_id: condr_core::protocol::SessionId(1),
                    sequence: 0,
                    snapshot: Session::new().snapshot(),
                    terminals: Vec::new(),
                    agents: Vec::new(),
                    workspace_git: Vec::new(),
                    zoomed_panes: Vec::new(),
                    tasks: Some(Vec::new()),
                })
                .unwrap();
            device.outbox.queue = Some(outgoing);
            this.connections.push(device);
            this.toggle_tasks(window, cx);
        })
    });
    draw(window);
    click(window, todo_card(task_id));
    assert!(wait_until(window, |window| window.read(|app| {
        view.read(app)
            .tasks
            .form
            .as_ref()
            .and_then(|form| form.saved.as_ref())
            .is_some_and(|saved| saved.description.is_some())
    })));
    window.update(|_, cx| view.update(cx, |this, cx| this.choose_task_device(2, cx)));
    draw(window);
    assert!(
        window.debug_bounds("task-start-blocked").is_some(),
        "a move is a change to save before Start"
    );
    click(window, "task-form-save");
    let to_box: Vec<ClientMessage> = box_sent.try_iter().collect();
    assert!(
        to_box.iter().any(|message| matches!(
            message,
            ClientMessage::Call(Call {
                request: Request::Agent(
                    condr_core::protocol::AgentRequest::ListAvailableAgents(())
                ),
                ..
            })
        )),
        "the Device the Task moves to is asked for its Agents"
    );
    let (request_id, create) = to_box
        .into_iter()
        .find_map(|message| match message {
            ClientMessage::Call(Call {
                id: request_id,
                request:
                    Request::Task(TaskRequest::CreateTask(
                        create @ TaskCreate {
                            repository: None, ..
                        },
                    )),
                ..
            }) => Some((request_id, create)),
            _ => None,
        })
        .expect("the new Device is asked to create it");
    assert_eq!(create.description, "Fix the login redirect, described");
    let moved = condr_core::Task {
        id: TaskId::from_u128(5),
        title: create.title.clone(),
        description: Some(create.description.clone()),
        repository: None,
        order: 0,
        archived: false,
        workspace: None,
        made_workspace: false,
        starting: false,
        last: None,
    };
    let answer = |window: &mut VisualTestContext, answer: Answer| {
        window.update(|_, cx| {
            view.update(cx, |this, cx| {
                this.handle_incoming(2, 0, Incoming::Answer(answer), cx);
            })
        });
        window.run_until_parked();
    };
    // Its event comes before its answer, as the Server sends them.
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.connection_mut(2)
                .unwrap()
                .put_event(SessionEvent::TaskChanged(moved.clone()))
                .unwrap();
        })
    });
    answer(
        window,
        Answer::CreateTask {
            id: request_id,
            request: create,
            outcome: Ok(moved),
        },
    );
    assert_eq!(form_home(window, &view), Some((2, TaskId::from_u128(5))));
    assert!(
        wait_until(window, |window| gui_tasks(window, &view).is_empty()),
        "then the old Device deletes its copy"
    );

    // From a Device whose delete fails: both copies stay, and a toast says so.
    let stay = |window: &mut VisualTestContext, id: u128| {
        let mut task = moved_task(id);
        task.description = None;
        window.update(|_, cx| {
            view.update(cx, |this, _| {
                this.connection_mut(2)
                    .unwrap()
                    .put_event(SessionEvent::TaskChanged(task))
                    .unwrap();
            })
        });
        window.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.open_task_form(2, TaskId::from_u128(id), window, cx)
            })
        });
        let get = box_sent
            .try_iter()
            .find_map(|message| match message {
                ClientMessage::Call(Call {
                    id: request_id,
                    request: Request::Task(TaskRequest::GetTask(..)),
                    ..
                }) => Some(request_id),
                _ => None,
            })
            .expect("the form fetches its description");
        answer(
            window,
            Answer::GetTask {
                id: get,
                request: TaskId::from_u128(id),
                outcome: Ok(moved_task(id)),
            },
        );
        window.update(|_, cx| view.update(cx, |this, cx| this.choose_task_device(1, cx)));
    };
    stay(window, 7);
    click(window, "task-form-save");
    assert!(wait_until(window, |window| gui_tasks(window, &view).len() == 1));
    let delete = box_sent
        .try_iter()
        .find_map(|message| match message {
            ClientMessage::Call(Call {
                id: request_id,
                request: Request::Task(TaskRequest::DeleteTask(task)),
                ..
            }) if task == TaskId::from_u128(7) => Some(request_id),
            _ => None,
        })
        .expect("the old Device is asked to delete its copy");
    answer(
        window,
        Answer::DeleteTask {
            id: delete,
            request: TaskId::from_u128(7),
            outcome: Err(Failure::new(
                kind::TASK_STARTED,
                "Task 7 is started; archive it first",
            )),
        },
    );
    assert!(window.read(|app| view.read(app).last_error.is_some()));
    let both = window.read(|app| {
        view.read(app)
            .connection(2)
            .unwrap()
            .model
            .tasks()
            .unwrap()
            .contains_key(&TaskId::from_u128(7))
    });
    assert!(both, "the old copy stays beside the new one");

    // An old Device gone before the new copy exists: nothing to delete it on, said so.
    window.update(|_, cx| view.update(cx, |this, _| this.last_error = None));
    stay(window, 8);
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            let connection = this.connection_mut(2).unwrap();
            connection.status = ConnectionStatus::Disconnected;
            connection.end_transport();
        })
    });
    click(window, "task-form-save");
    assert!(wait_until(window, |window| gui_tasks(window, &view).len() == 2));
    window.run_until_parked();
    assert!(window.read(|app| view.read(app).last_error.is_some()));
}

#[test]
fn a_start_answer_never_takes_a_form_that_would_lose_text() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, mut cli) = tasks_gui(&mut cx);
    // Two Workspaces, one for each Start.
    for index in 0..2 {
        let root_directory = std::env::temp_dir().join(format!("condr-tasks-answer-{index}"));
        std::fs::create_dir_all(&root_directory).unwrap();
        window.update(|_, cx| {
            view.update(cx, |this, _| {
                this.send_layout(LayoutCommand::CreateWorkspace {
                    name: None,
                    root_directory,
                });
            });
        });
        assert!(wait_until(window, |window| window.read(|app| {
            view.read(app)
                .active_session()
                .is_some_and(|session| session.workspaces().len() > index)
        })));
    }
    let workspaces = window.read(|app| {
        view.read(app)
            .active_session()
            .unwrap()
            .workspaces()
            .iter()
            .map(|workspace| workspace.id())
            .collect::<Vec<_>>()
    });
    let started = create_task(&mut cli, "Fix the login redirect", None);
    let other = create_task(&mut cli, "Write the release notes", None);
    let own = create_task(&mut cli, "Update the changelog", None);
    assert!(wait_until(window, |window| gui_tasks(window, &view).len() == 3));
    window.update(|window, cx| view.update(cx, |this, cx| this.toggle_tasks(window, cx)));
    draw(window);
    let sent = capture(window, &view);
    // The form's description, answered by hand since the Server no longer hears it.
    let open = |window: &mut VisualTestContext, task: TaskId| {
        click(window, todo_card(task));
        let request_id = sent
            .try_iter()
            .find_map(|message| match message {
                ClientMessage::Call(Call {
                    id: request_id,
                    request: Request::Task(TaskRequest::GetTask(..)),
                    ..
                }) => Some(request_id),
                _ => None,
            })
            .expect("the form fetches its description");
        let mut full = gui_tasks(window, &view)[&task].clone();
        full.description = Some(String::new());
        answered(
            window,
            &view,
            Answer::GetTask {
                id: request_id,
                request: task,
                outcome: Ok(full),
            },
        );
    };
    let start = |window: &mut VisualTestContext, task: TaskId| {
        open(window, task);
        window.update(|_, cx| {
            view.update(cx, |this, cx| {
                this.connection_mut(1).unwrap().agents.available = Some(vec![AgentKind::Claude]);
                cx.notify();
            })
        });
        draw(window);
        click(window, "task-start-button");
        sent.try_iter()
            .find_map(|message| match message {
                ClientMessage::Call(Call {
                    id: request_id,
                    request: Request::Task(TaskRequest::StartTask(start)),
                    ..
                }) => Some((request_id, start)),
                _ => None,
            })
            .expect("Start is sent")
    };
    let started_answer = |window: &mut VisualTestContext,
                          task: TaskId,
                          workspace_id: WorkspaceId,
                          (request_id, request): (u64, TaskStart)| {
        let mut record = gui_tasks(window, &view)[&task].clone();
        record.workspace = Some(workspace_id);
        event(window, &view, SessionEvent::TaskChanged(record));
        let (tab_id, pane_id) = window.read(|app| {
            let tab = &view
                .read(app)
                .active_session()
                .unwrap()
                .workspace(workspace_id)
                .unwrap()
                .tabs()[0];
            (tab.id(), tab.panes()[0].id())
        });
        answered(
            window,
            &view,
            Answer::StartTask {
                id: request_id,
                request,
                outcome: Ok(TaskStarted {
                    workspace_id,
                    tab_id,
                    pane_id,
                }),
            },
        );
    };

    // Another Task's form, with text typed, outlives the Start's answer.
    let request = start(window, started);
    open(window, other);
    set_title(window, &view, "Write the release notes today");
    started_answer(window, started, workspaces[0], request);
    assert_eq!(form_home(window, &view), Some((1, other)));
    assert_eq!(form_text(window, &view).0, "Write the release notes today");
    assert!(window.read(|app| view.read(app).main_view().tasks.selection.is_none()));
    assert!(window.read(|app| view.read(app).task_starting(1, started)));

    // As does the started Task's own form with a change: it stays to be saved, and
    // Start says it is under way.
    set_title(window, &view, "Write the release notes");
    let request = start(window, own);
    set_title(window, &view, "Update the changelog for 0.3");
    started_answer(window, own, workspaces[1], request);
    assert_eq!(form_home(window, &view), Some((1, own)));
    assert_eq!(form_text(window, &view).0, "Update the changelog for 0.3");
    assert!(window.debug_bounds("task-start-blocked").is_some());
}

#[test]
fn the_leave_dialogs_save_keeps_the_form_until_its_save_is_in() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, mut cli) = tasks_gui(&mut cx);
    let task = create_task(&mut cli, "Fix the login redirect", None);
    assert!(wait_until(window, |window| gui_tasks(window, &view).len() == 1));
    window.update(|window, cx| view.update(cx, |this, cx| this.toggle_tasks(window, cx)));
    draw(window);
    open_form(window, &view, task);
    let sent = capture(window, &view);
    use crate::app::tasks::FormField;

    // Saved on the way out and refused: the form stays, with the refusal, where it was.
    set_title(window, &view, "Fix the login redirect!");
    click(window, "tasks-area-close");
    click(window, "file-choice-save");
    assert_eq!(
        form_home(window, &view),
        Some((1, task)),
        "waiting for the answer"
    );
    let (request_id, edit) = sent
        .try_iter()
        .find_map(|message| match message {
            ClientMessage::Call(Call {
                id: request_id,
                request: Request::Task(TaskRequest::EditTask(edit)),
                ..
            }) => Some((request_id, edit)),
            _ => None,
        })
        .expect("the save is sent");
    answered(
        window,
        &view,
        Answer::EditTask {
            id: request_id,
            request: edit.clone(),
            outcome: Err(Failure::new(
                kind::INVALID_TASK,
                "no repository Workspace is open at /src/api",
            )),
        },
    );
    assert_eq!(form_home(window, &view), Some((1, task)));
    assert_eq!(form_text(window, &view).0, "Fix the login redirect!");
    assert_eq!(form_error(window, &view), Some(FormField::Form));
    assert!(inside(window, "field-error", "task-form"));
    assert!(window.read(|app| view.read(app).last_error.is_none()));

    // What the Server would refuse in a title shows under it, and nothing is sent.
    set_title(window, &view, "Fix the\u{7}login redirect");
    click(window, "task-form-save");
    assert_eq!(form_error(window, &view), Some(FormField::Title));
    assert!(sent.try_iter().next().is_none());

    // A Device that is not connected keeps the form too.
    set_title(window, &view, "Fix the login redirect!");
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            let connection = this.connection_mut(1).unwrap();
            connection.status = ConnectionStatus::Disconnected;
            connection.end_transport();
        })
    });
    click(window, "task-form-save");
    assert_eq!(form_error(window, &view), Some(FormField::Form));
    assert_eq!(form_home(window, &view), Some((1, task)));

    // With the form gone, a refusal is a toast that names the Task.
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.tasks.form = None;
            this.connection_mut(1).unwrap().device_tasks.pending.insert(
                900,
                crate::app::tasks::TaskPurpose::Edit {
                    title: "Fix the login redirect".into(),
                },
            );
            cx.notify();
        })
    });
    answered(
        window,
        &view,
        Answer::EditTask {
            id: 900,
            request: edit,
            outcome: Err(Failure::new(kind::TASK_NOT_FOUND, "no Task 1")),
        },
    );
    assert!(
        window
            .read(|app| view.read(app).last_error.clone())
            .is_some_and(|error| error.contains("Fix the login redirect"))
    );
}

#[test]
fn a_form_loads_its_description_before_typing_and_follows_the_server_where_untouched() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, mut cli) = tasks_gui(&mut cx);
    let task = create_task(&mut cli, "Fix the login redirect", None);
    assert!(wait_until(window, |window| gui_tasks(window, &view).len() == 1));
    window.update(|window, cx| view.update(cx, |this, cx| this.toggle_tasks(window, cx)));
    draw(window);

    // A fetch that fails says so and can be asked again; till then nothing is typed.
    let sent = capture(window, &view);
    click(window, todo_card(task));
    let get = |sent: &std::sync::mpsc::Receiver<ClientMessage>| {
        sent.try_iter()
            .find_map(|message| match message {
                ClientMessage::Call(Call {
                    id: request_id,
                    request: Request::Task(TaskRequest::GetTask(..)),
                    ..
                }) => Some(request_id),
                _ => None,
            })
            .expect("the form fetches its description")
    };
    let request_id = get(&sent);
    let loaded = |window: &mut VisualTestContext| {
        window.read(|app| {
            view.read(app)
                .tasks
                .form
                .as_ref()
                .unwrap()
                .description_loaded()
        })
    };
    assert!(!loaded(window), "the description waits disabled");
    answered(
        window,
        &view,
        Answer::GetTask {
            id: request_id,
            request: task,
            outcome: Err(Failure::new(kind::INTERNAL_ERROR, "the store is busy")),
        },
    );
    assert!(window.debug_bounds("task-form-description-error").is_some());
    click(window, "task-form-retry");
    let request_id = get(&sent);
    let mut full = gui_tasks(window, &view)[&task].clone();
    full.description = Some("Users land on /home.".into());
    answered(
        window,
        &view,
        Answer::GetTask {
            id: request_id,
            request: task,
            outcome: Ok(full.clone()),
        },
    );
    assert!(loaded(window));
    assert!(window.debug_bounds("task-form-description-error").is_none());
    assert_eq!(form_text(window, &view).1, "Users land on /home.");

    // Another Client's change follows into the untouched description, and a title
    // saved after it leaves that change alone.
    full.description = Some("Users land on /home after signing in.".into());
    event(window, &view, SessionEvent::TaskChanged(full.clone()));
    let request_id = get(&sent);
    answered(
        window,
        &view,
        Answer::GetTask {
            id: request_id,
            request: task,
            outcome: Ok(full.clone()),
        },
    );
    assert_eq!(
        form_text(window, &view).1,
        "Users land on /home after signing in."
    );
    set_title(window, &view, "Fix the login redirect on Safari");
    click(window, "task-form-save");
    let edit = sent.try_iter().find_map(|message| match message {
        ClientMessage::Call(Call {
            request:
                Request::Task(TaskRequest::EditTask(TaskEdit {
                    title, description, ..
                })),
            ..
        }) => Some((title, description)),
        _ => None,
    });
    assert_eq!(
        edit,
        Some((Some("Fix the login redirect on Safari".into()), None)),
        "only the title is sent"
    );

    // A repository chosen on one Device comes back with it.
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.choose_task_repository(Some("/src/api".into()), cx);
            this.choose_task_device(99, cx);
        })
    });
    let repository = |window: &mut VisualTestContext| {
        window.read(|app| {
            view.read(app)
                .tasks
                .form
                .as_ref()
                .unwrap()
                .repository
                .clone()
        })
    };
    assert_eq!(repository(window), None);
    window.update(|_, cx| view.update(cx, |this, cx| this.choose_task_device(1, cx)));
    assert_eq!(repository(window), Some("/src/api".into()));
}

/// Opens a Workspace on `root` and waits for its row's Git state.
fn open_workspace(
    window: &mut VisualTestContext,
    view: &Entity<Condr>,
    root: &std::path::Path,
) -> WorkspaceId {
    let root_directory = root.to_path_buf();
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::CreateWorkspace {
                name: None,
                root_directory,
            });
        });
    });
    let mut opened = None;
    assert!(wait_until(window, |window| {
        opened = window.read(|app| {
            let session = view.read(app).active_session()?;
            session
                .workspace_by_root(root)
                .map(|workspace| workspace.id())
        });
        opened.is_some()
    }));
    opened.unwrap()
}

/// Chooses the menu item `keys` step to on a Workspace's row in `window`'s sidebar.
fn choose_in_menu(window: &mut VisualTestContext, workspace_id: WorkspaceId, keys: &str) {
    draw(window);
    let row = window
        .debug_bounds(sidebar_workspace_selector(workspace_id))
        .expect("the sidebar lists the Workspace");
    window.simulate_mouse_down(row.center(), MouseButton::Right, Modifiers::default());
    window.run_until_parked();
    draw(window);
    window.simulate_keystrokes(keys);
    window.run_until_parked();
}

/// Where the open form would start its Task.
fn start_place(
    window: &mut VisualTestContext,
    view: &Entity<Condr>,
) -> (crate::app::tasks::Where, Option<WorkspaceId>) {
    window.read(|app| {
        let view = view.read(app);
        let plan = view
            .start_plan(view.tasks.form.as_ref().unwrap(), app)
            .unwrap();
        (plan.place, plan.workspace)
    })
}

fn form_repository(
    window: &mut VisualTestContext,
    view: &Entity<Condr>,
) -> Option<std::path::PathBuf> {
    window.read(|app| view.read(app).tasks.form.as_ref()?.repository.clone())
}

#[test]
fn a_worktrees_menu_writes_a_task_of_its_repository_that_starts_in_the_worktree() {
    use crate::app::tasks::Where;
    let _serial_guard = acquire_visual_test_lock();
    let directory = TestDirectory::new("tasks-menu-worktree");
    let repository = directory.0.join("api");
    std::fs::create_dir_all(&repository).unwrap();
    run_git(&repository, ["init", "--initial-branch", "main"]);
    run_git(&repository, ["config", "user.name", "Condr Tests"]);
    run_git(
        &repository,
        ["config", "user.email", "condr@example.invalid"],
    );
    run_git(&repository, ["commit", "--allow-empty", "-m", "initial"]);
    let mut cx = TestAppContext::single();
    let (view, window, _server, _cli) = tasks_gui(&mut cx);
    let parent = open_workspace(window, &view, &repository);
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::CreateWorktree {
                parent_workspace_id: parent,
                branch: "feat/menu".into(),
                start: None,
                setup: condr_core::WorktreeSetup::IfApproved,
                folder: None,
                copy_include: true,
                chat: None,
            });
        });
    });
    let mut made = None;
    assert!(wait_until(window, |window| {
        made = window.read(|app| {
            let connection = view.read(app).connection(1)?;
            let git = connection.model.workspace_git();
            connection
                .session()?
                .workspaces()
                .iter()
                .find(|workspace| workspace.worktree().is_some())
                .map(|workspace| workspace.id())
                .filter(|worktree| git.contains_key(worktree) && git.contains_key(&parent))
        });
        made.is_some()
    }));
    let worktree = made.unwrap();

    // Rename, Pin, Open Settings, New Task.
    choose_in_menu(window, worktree, "down down down down enter");
    draw(window);
    assert!(window.debug_bounds("tasks-mode").is_some());
    assert_eq!(form_repository(window, &view), Some(repository.clone()));
    window.simulate_input("Fix the login redirect");
    click(window, "task-form-save");
    assert!(wait_until(window, |window| form_home(window, &view).is_some()));
    assert_eq!(
        start_place(window, &view),
        (Where::Existing, Some(worktree)),
        "the worktree the menu was on, not the repository's own Workspace"
    );

    // Another Task takes the worktree: the ordinary default. It gives it back: the
    // worktree again, until another repository is chosen.
    let mut holder = moved_task(99);
    holder.workspace = Some(worktree);
    put_task(window, &view, holder.clone());
    assert_eq!(start_place(window, &view), (Where::Existing, Some(parent)));
    holder.workspace = None;
    put_task(window, &view, holder);
    assert_eq!(
        start_place(window, &view),
        (Where::Existing, Some(worktree))
    );
    window.update(|_, cx| view.update(cx, |this, cx| this.choose_task_repository(None, cx)));
    assert_eq!(start_place(window, &view), (Where::Existing, Some(parent)));
}

#[test]
fn a_detached_windows_menu_writes_a_task_in_the_main_window_whose_scope_then_shows_it() {
    use crate::app::tasks::{TasksScope, Where};
    use crate::app::window_view::WindowScope;
    let _serial_guard = acquire_visual_test_lock();
    let (first_root, second_root) = (
        TestDirectory::new("tasks-menu-first"),
        TestDirectory::new("tasks-menu-second"),
    );
    let mut cx = TestAppContext::single();
    let (view, window, _server, _cli) = tasks_gui(&mut cx);
    let first = open_workspace(window, &view, &first_root.0);
    let second = open_workspace(window, &view, &second_root.0);
    let scope = window.read(|app| {
        let server = view.read(app).connection(1).unwrap().model.server_id();
        TasksScope::Workspace(server.unwrap(), first)
    });
    let shown_scope = |window: &mut VisualTestContext| {
        window.read(|app| view.read(app).tasks_view().tasks.prefs.scope)
    };
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.set_tasks_scope(scope, cx);
            this.open_in_new_window(WindowScope::Workspace(1, second), window, cx);
        })
    });
    window.run_until_parked();
    let handle = window
        .read(|app| view.read(app).window_for(WindowScope::Workspace(1, second)))
        .expect("the Workspace opens in a window");
    let mut detached = VisualTestContext::from_window(handle, window);

    // Outside a repository: Rename, Pin, New Task.
    choose_in_menu(&mut detached, second, "down down down enter");
    draw(window);
    draw(&mut detached);
    assert!(window.debug_bounds("task-form").is_some());
    assert!(detached.debug_bounds("task-form").is_none());
    assert_eq!(form_repository(window, &view), None);
    assert_eq!(shown_scope(window), scope, "nothing is written yet");

    window.simulate_input("Write the release notes");
    click(window, "task-form-save");
    assert!(wait_until(window, |window| form_home(window, &view).is_some()));
    draw(window);
    assert_eq!(shown_scope(window), TasksScope::All);
    let (_, task) = form_home(window, &view).unwrap();
    assert!(window.debug_bounds(todo_card(task)).is_some());
    assert_eq!(
        start_place(window, &view),
        (Where::Existing, Some(second)),
        "not the Device's first free Workspace"
    );
}

#[test]
fn duplicate_writes_a_new_task_from_the_one_its_form_leaves() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, mut cli) = tasks_gui(&mut cx);
    window.update(|window, cx| view.update(cx, |this, cx| this.toggle_tasks(window, cx)));
    let original = create_task(&mut cli, "Fix the login redirect", None);
    assert!(wait_until(window, |window| gui_tasks(window, &view).len() == 1));
    draw(window);
    let text = |title: &str| {
        (
            title.to_owned(),
            "Fix the login redirect, described".to_owned(),
        )
    };

    // The copy is a new Task's form: nothing is kept until Save, and typing replaces its
    // title.
    open_form(window, &view, original);
    click(window, "task-form-duplicate");
    assert_eq!(form_home(window, &view), None);
    assert_eq!(form_text(window, &view), text("Fix the login redirect"));
    assert_eq!(gui_tasks(window, &view).len(), 1);
    window.simulate_input("Fix it another way");
    assert_eq!(form_text(window, &view), text("Fix it another way"));
    click(window, "task-form-save");
    assert!(wait_until(window, |window| form_home(window, &view).is_some()));
    let (_, copy) = form_home(window, &view).unwrap();
    assert_ne!(copy, original);
    let Ok(Ok(TaskResponse::GetTask(saved))) = cli.task(TaskRequest::GetTask(copy)) else {
        panic!("the copy is there");
    };
    assert_eq!(
        (saved.title, saved.description.unwrap()),
        text("Fix it another way")
    );
    assert_eq!(
        gui_tasks(window, &view)[&original].title,
        "Fix the login redirect"
    );

    // Unsaved changes ask first. Discarded, the copy goes without them; saved, with them.
    open_form(window, &view, original);
    set_title(window, &view, "Changed");
    click(window, "task-form-duplicate");
    click(window, "file-choice-discard");
    assert_eq!(form_home(window, &view), None);
    assert_eq!(form_text(window, &view), text("Fix the login redirect"));
    click(window, "task-form-cancel");
    open_form(window, &view, original);
    set_title(window, &view, "Changed");
    click(window, "task-form-duplicate");
    click(window, "file-choice-save");
    assert!(wait_until(window, |window| {
        form_home(window, &view).is_none() && form_text(window, &view) == text("Changed")
    }));
    assert_eq!(gui_tasks(window, &view)[&original].title, "Changed");
    assert_eq!(gui_tasks(window, &view).len(), 2);
}
