//! A Device's Task requests and what their answers bring: requests in flight, the
//! Server's replies, and the Task events and Bootstrap that keep the model (ADR 0068).

use super::*;
use crate::app::outbox::Outbox;
use condr_client::AppliedEvent;
use condr_core::TaskId;
use condr_core::protocol::{Failure, TaskList, TaskRequest, TaskResponse, TaskUpdate};
use rust_i18n::t;

/// How long a started Task's card reads "Starting…" before, with still no Agent in its
/// Workspace, it reads "No agent running" (ADR 0068).
pub(in crate::app) const AGENT_WAIT: Duration = Duration::from_secs(30);

/// What a Task request was for, so its answer lands where it belongs.
pub(in crate::app) enum TaskPurpose {
    /// The description an open form fetches.
    Get(TaskId),
    ListArchived,
    /// The form's save of a new Task; `moved_from` is the copy a Device change leaves
    /// behind, deleted once this one exists.
    Create {
        moved_from: Option<(ConnectionKey, TaskId)>,
        title: String,
    },
    Edit {
        title: String,
    },
    /// The old copy of a Task the form moved to another Device.
    DeleteMoved {
        title: String,
        device: String,
    },
    Start(TaskId),
    /// Delete, archive, restore and reorder, whose results arrive as events.
    Change,
}

/// A Device's Task requests in flight and what their answers brought beyond the
/// Session model.
#[derive(Default)]
pub(in crate::app) struct DeviceTasks {
    pub(in crate::app) pending: HashMap<u64, TaskPurpose>,
    /// The archived Tasks, fetched each time To do's Archived list unfolds.
    pub(in crate::app) archived: Option<Vec<TaskRecord>>,
    /// Started Tasks whose Agent may still be coming: when each was seen to start, and
    /// whether this Client started it.
    pub(in crate::app) waiting: HashMap<TaskId, (Instant, bool)>,
}

impl DeviceTasks {
    /// Sends one Task Call and remembers what it was for; its id once it is on its way.
    pub(in crate::app) fn send(
        &mut self,
        outbox: &mut Outbox,
        request: TaskRequest,
        purpose: TaskPurpose,
    ) -> Option<u64> {
        let id = outbox.call(request)?;
        self.pending.insert(id, purpose);
        Some(id)
    }

    /// Takes the answer to the Call `id`. The Archived list keeps its own; any other goes
    /// back with what it was for. An answer nothing waits on is dropped.
    pub(in crate::app) fn receive(
        &mut self,
        id: u64,
        result: Result<TaskResponse, Failure>,
    ) -> Option<(TaskPurpose, Result<TaskResponse, Failure>)> {
        match (self.pending.remove(&id)?, result) {
            (TaskPurpose::ListArchived, Ok(TaskResponse::ListTasks(tasks))) => {
                self.archived = Some(tasks);
                None
            }
            answer => Some(answer),
        }
    }

    /// A Task changed from `previous`: the Archived list and a Start's wait follow it.
    /// Says whether it has just started.
    pub(in crate::app) fn changed(
        &mut self,
        task: TaskRecord,
        previous: Option<&TaskRecord>,
    ) -> bool {
        let was_started = previous.is_some_and(|before| before.workspace.is_some());
        if let Some(archived) = &mut self.archived {
            archived.retain(|each| each.id != task.id);
            if task.archived {
                archived.insert(0, task.clone());
            }
        }
        let (id, started) = (task.id, task.workspace.is_some() && !task.archived);
        if !started {
            // Back in To do: a later Start waits afresh.
            self.waiting.remove(&id);
        }
        started && !was_started
    }

    pub(in crate::app) fn removed(&mut self, task: TaskId) {
        if let Some(archived) = &mut self.archived {
            archived.retain(|each| each.id != task);
        }
    }

    /// Notes that `task` was seen to start at `now`, by this Client when `own`. Returns
    /// `now` when a new wait for its Agent begins, which the timer that ends it carries.
    pub(in crate::app) fn watch_start(
        &mut self,
        task: TaskId,
        own: bool,
        now: Instant,
    ) -> Option<Instant> {
        if let Some((_, mine)) = self.waiting.get_mut(&task) {
            *mine |= own;
            return None;
        }
        self.waiting.insert(task, (now, own));
        Some(now)
    }

    /// When the current wait for `task`'s Agent began.
    pub(in crate::app) fn waiting_since(&self, task: TaskId) -> Option<Instant> {
        self.waiting.get(&task).map(|(at, _)| *at)
    }

    /// Ends the wait for `task`'s Agent; whether this Client's own Start began it, or
    /// `None` without one.
    pub(in crate::app) fn settle_start(&mut self, task: TaskId) -> Option<bool> {
        self.waiting.remove(&task).map(|(_, own)| own)
    }

    /// Whether `task`'s card still reads "Starting…" at `now`.
    pub(in crate::app) fn starting(&self, task: TaskId, now: Instant) -> bool {
        self.waiting_since(task)
            .is_some_and(|at| now.duration_since(at) < AGENT_WAIT)
    }

    /// The stream is gone, and every answer it owed with it.
    pub(in crate::app) fn connection_closed(&mut self) {
        self.pending.clear();
    }

    pub(in crate::app) fn asked(&self, request: Option<u64>) -> bool {
        request.is_some_and(|request| self.pending.contains_key(&request))
    }
}

impl Condr {
    /// The connected Devices that keep Tasks: a Server that sent no Tasks record, older
    /// or built without them, offers no To do and takes no new Task (ADR 0068).
    pub(in crate::app) fn task_devices(&self) -> impl Iterator<Item = &ServerConnection> {
        self.connections.iter().filter(|connection| {
            connection.status == ConnectionStatus::Connected && connection.model.tasks().is_some()
        })
    }

    /// How many Tasks wait in To do across the connected Devices, for the sidebar's row.
    pub(in crate::app) fn todo_count(&self) -> usize {
        self.task_devices()
            .flat_map(|connection| {
                connection
                    .model
                    .tasks()
                    .into_iter()
                    .flat_map(|tasks| tasks.values())
            })
            .filter(|task| task.workspace.is_none())
            .count()
    }

    /// A Task Call's answer.
    pub(in crate::app) fn task_answered(
        &mut self,
        key: ConnectionKey,
        request_id: u64,
        result: Result<TaskResponse, Failure>,
        cx: &mut Context<Self>,
    ) {
        let Some(connection) = self.connection_mut(key) else {
            return;
        };
        let Some(answer) = connection.device_tasks.receive(request_id, result) else {
            cx.notify();
            return;
        };
        let label = connection.label.clone();
        match answer {
            (TaskPurpose::Get(task_id), Ok(TaskResponse::GetTask(task))) => {
                if let Some(form) = self
                    .tasks
                    .form
                    .as_mut()
                    .filter(|form| form.home == Some((key, task_id)))
                {
                    form.description_error = None;
                }
                self.resync_task_form(key, task, cx);
            }
            (TaskPurpose::Get(task_id), Err(error)) => {
                if let Some(form) = self
                    .tasks
                    .form
                    .as_mut()
                    .filter(|form| form.home == Some((key, task_id)))
                {
                    form.description_error = Some(error.message);
                }
            }
            (TaskPurpose::Create { moved_from, .. }, Ok(TaskResponse::CreateTask(task))) => {
                if let Some((old_key, old_task)) = moved_from {
                    let device = label;
                    let title = task.title.clone();
                    let request = TaskPurpose::DeleteMoved {
                        title: title.clone(),
                        device: device.clone(),
                    };
                    let sent = self.connection_mut(old_key).and_then(|old| {
                        old.device_tasks.send(
                            &mut old.outbox,
                            TaskRequest::DeleteTask(old_task),
                            request,
                        )
                    });
                    // Both copies stay; the person is told (ADR 0068).
                    if sent.is_none() {
                        let old = self
                            .connection(old_key)
                            .map(|old| old.label.clone())
                            .unwrap_or_default();
                        let error = t!("tasks.not_connected", device = old);
                        self.report_error(
                            t!(
                                "tasks.form.move_failed",
                                title = title,
                                device = device,
                                old = old,
                                error = error
                            ),
                            cx,
                        );
                    }
                }
                let ours = self
                    .tasks
                    .form
                    .as_ref()
                    .is_some_and(|form| form.saving == Some((key, request_id)));
                if ours && let Some(form) = &mut self.tasks.form {
                    form.saving = None;
                    form.error = None;
                    form.home = Some((key, task.id));
                    form.device = key;
                    form.saved = Some(saved_task(&task));
                    form.start.place = None;
                    form.start.workspace = None;
                    // The new card shows: a scope without it widens to All, as an Agent's
                    // selection does.
                    let scope = self.effective_tasks_scope(self.tasks_view().tasks.prefs.scope);
                    if self
                        .connection(key)
                        .is_some_and(|connection| !Self::todo_scope_shows(scope, connection, &task))
                    {
                        self.set_tasks_scope(TasksScope::All, cx);
                    }
                    self.sync_task_worktree(cx);
                    self.ask_task_agents(key);
                    self.leave_after_save(cx);
                }
            }
            (TaskPurpose::Edit { .. }, Ok(TaskResponse::EditTask(task))) => {
                let ours = self.tasks.form.as_mut().and_then(|form| {
                    (form.saving == Some((key, request_id))).then(|| {
                        form.saving = None;
                        form.error = None;
                    })
                });
                self.resync_task_form(key, task, cx);
                if ours.is_some() {
                    self.leave_after_save(cx);
                }
            }
            (TaskPurpose::Start(task_id), result) => {
                self.task_start_answered(key, task_id, result, cx)
            }
            (TaskPurpose::DeleteMoved { title, device }, Err(error)) => {
                let old = label;
                self.report_error(
                    t!(
                        "tasks.form.move_failed",
                        title = title,
                        device = device,
                        old = old,
                        error = error.message
                    ),
                    cx,
                );
            }
            // A refusal stays in the form it is about, which stays open; with the form
            // gone, a toast names the Task.
            (TaskPurpose::Create { title, .. } | TaskPurpose::Edit { title }, Err(error)) => {
                match self
                    .tasks
                    .form
                    .as_mut()
                    .filter(|form| form.saving == Some((key, request_id)))
                {
                    Some(form) => {
                        form.saving = None;
                        form.after_save = None;
                        form.error = Some((FormField::Form, error.message));
                    }
                    None => self.report_error(
                        t!(
                            "tasks.form.save_failed",
                            title = title,
                            error = error.message
                        ),
                        cx,
                    ),
                }
            }
            (_, Err(error)) => {
                self.report_error(t!("tasks.request_failed", error = error.message), cx)
            }
            (_, Ok(_)) => {}
        }
        cx.notify();
    }

    /// Runs `update` in the window that shows Tasks once the current update is done: an
    /// answer that sets an input's text needs its `Window`, which an incoming message has
    /// not.
    pub(in crate::app) fn in_tasks_window(
        &self,
        cx: &mut Context<Self>,
        update: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) {
        self.in_window(self.tasks_view().handle, cx, update);
    }

    /// A Task changed on `key`'s Device from `previous`, and the model took it: the
    /// Archived list, a Start's wait for its Agent and an open form follow (ADR 0068).
    pub(in crate::app) fn task_changed(
        &mut self,
        key: ConnectionKey,
        task: TaskRecord,
        previous: Option<&TaskRecord>,
        cx: &mut Context<Self>,
    ) {
        let Some(connection) = self.connection_mut(key) else {
            return;
        };
        let id = task.id;
        if connection.device_tasks.changed(task, previous) {
            self.watch_task_start(key, id, false, cx);
        }
        self.reconcile_task_form(cx);
        // Another Client may have changed what the form shows, and an event carries no
        // description: the form fetches the Task again.
        if self
            .tasks
            .form
            .as_ref()
            .is_some_and(|form| form.home == Some((key, id)) && form.description_loaded())
        {
            self.fetch_form_description(cx);
        }
    }

    /// A `WatchTasks` Reply: the Tasks it changed, as their events would, or the watch's
    /// end, after which a Server without it keeps them current through the Session's.
    pub(in crate::app) fn tasks_watch_answered(
        &mut self,
        index: usize,
        id: u64,
        outcome: Result<TaskUpdate, Failure>,
        cx: &mut Context<Self>,
    ) -> IncomingEffect {
        let connection = &mut self.connections[index];
        if connection.tasks_watch != Some(id) {
            return IncomingEffect::default();
        }
        let key = connection.key;
        let update = match outcome {
            Ok(update) => update,
            Err(failure) => {
                tracing::debug!(%failure, "the Tasks watch ended");
                connection.tasks_watch = None;
                return IncomingEffect::default();
            }
        };
        for applied in connection.model.apply_task_update(update) {
            match applied {
                AppliedEvent::Task { task, previous } => {
                    self.task_changed(key, task, previous.as_deref(), cx);
                }
                AppliedEvent::TaskRemoved { task } => self.task_removed(key, task, cx),
                _ => {}
            }
        }
        IncomingEffect {
            notify: true,
            ..IncomingEffect::default()
        }
    }

    pub(in crate::app) fn task_removed(
        &mut self,
        key: ConnectionKey,
        task: TaskId,
        cx: &mut Context<Self>,
    ) {
        let Some(connection) = self.connection_mut(key) else {
            return;
        };
        connection.device_tasks.removed(task);
        self.reconcile_task_form(cx);
    }

    /// A Bootstrap replaced the Device's Tasks: the form follows, a description lost
    /// with the old stream is fetched again, and an unfolded Archived list too.
    pub(in crate::app) fn tasks_bootstrapped(
        &mut self,
        key: ConnectionKey,
        cx: &mut Context<Self>,
    ) {
        self.reconcile_task_form(cx);
        // Answers lost with the old stream, or to writer lag, never come.
        if let (Some(form), Some(connection)) = (
            &mut self.tasks.form,
            self.connections
                .iter()
                .find(|connection| connection.key == key),
        ) {
            let lost = |request: u64| !connection.device_tasks.asked(Some(request));
            if form
                .saving
                .is_some_and(|(at, request)| at == key && lost(request))
            {
                form.saving = None;
                form.after_save = None;
            }
            if form.home.is_some_and(|(at, _)| at == key) && form.start.request.is_some_and(lost) {
                form.start.request = None;
            }
        }
        if self
            .tasks
            .form
            .as_ref()
            .is_some_and(|form| form.device == key)
        {
            self.ask_task_agents(key);
        }
        let archived_open = self.tasks.archived_open;
        let Some(connection) = self.connection_mut(key) else {
            return;
        };
        if archived_open && connection.model.tasks().is_some() {
            connection.device_tasks.send(
                &mut connection.outbox,
                TaskRequest::ListTasks(TaskList { archived: true }),
                TaskPurpose::ListArchived,
            );
        }
        let Some(form) = &self.tasks.form else {
            return;
        };
        let refetch = form.home.filter(|(home, _)| *home == key).filter(|_| {
            form.saved
                .as_ref()
                .is_some_and(|saved| saved.description.is_none())
        });
        let asked = form.description_request;
        let Some(connection) = self.connection_mut(key) else {
            return;
        };
        if let Some((_, task_id)) = refetch
            && !connection.device_tasks.asked(asked)
        {
            let request = connection.device_tasks.send(
                &mut connection.outbox,
                TaskRequest::GetTask(task_id),
                TaskPurpose::Get(task_id),
            );
            if let Some(form) = &mut self.tasks.form {
                form.description_request = request;
            }
        }
    }

    /// A form whose Task another Client deleted or archived closes; one whose Task
    /// started follows it to its card (ADR 0068).
    pub(super) fn reconcile_task_form(&mut self, cx: &mut Context<Self>) {
        let Some((key, task_id)) = self.tasks.form.as_ref().and_then(|form| form.home) else {
            return;
        };
        let Some(tasks) = self
            .connection(key)
            .and_then(|connection| connection.model.tasks())
        else {
            return;
        };
        match tasks.get(&task_id) {
            None => {
                self.tasks.form = None;
                cx.notify();
            }
            // A form with changes stays for the person to save or leave; it follows the
            // Task once it has none.
            Some(task)
                if task.workspace.is_some()
                    && !self
                        .tasks
                        .form
                        .as_ref()
                        .is_some_and(|form| form.changed(cx)) =>
            {
                self.tasks.form = None;
                self.in_tasks_window(cx, move |this, window, cx| {
                    if this.tasks.form.is_none() {
                        this.select_started_task(key, task_id, false, window, cx);
                    }
                });
                cx.notify();
            }
            Some(_) => {}
        }
    }

    pub(super) fn send_task_change(
        &mut self,
        key: ConnectionKey,
        request: TaskRequest,
        cx: &mut Context<Self>,
    ) {
        let sent = self.connection_mut(key).and_then(|connection| {
            connection
                .device_tasks
                .send(&mut connection.outbox, request, TaskPurpose::Change)
        });
        if sent.is_none()
            && let Some(connection) = self.connection(key)
        {
            let label = connection.label.clone();
            self.report_error(t!("tasks.not_connected", device = label), cx);
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: the app module's glob brings in GPUI's `#[test]` macro.
    use super::{AGENT_WAIT, DeviceTasks, TaskPurpose};
    use crate::app::outbox::Outbox;
    use condr_client::{AppliedEvent, SessionModel};
    use condr_core::protocol::{
        Call, ClientMessage, Failure, RuntimeEpoch, ServerId, SessionBootstrap, SessionEvent,
        SessionId, TaskList, TaskRequest, TaskResponse,
    };
    use condr_core::{Task, TaskId, WorkspaceId};
    use std::time::{Duration, Instant};

    fn task(id: u128, workspace: Option<u64>, archived: bool) -> Task {
        Task {
            id: TaskId::from_u128(id),
            title: format!("Task {id}"),
            description: None,
            repository: None,
            order: 0,
            archived,
            workspace: workspace.map(WorkspaceId::from_u64),
            made_workspace: false,
            starting: false,
            last: None,
        }
    }

    /// A Device's model whose Server keeps Tasks, none yet.
    fn model() -> SessionModel {
        let mut model = SessionModel::default();
        model
            .apply_bootstrap(SessionBootstrap {
                server_id: ServerId(7),
                runtime_epoch: RuntimeEpoch(1),
                session_id: SessionId(3),
                sequence: 0,
                snapshot: condr_core::Session::new().snapshot(),
                settings: Default::default(),
                terminals: Vec::new(),
                agents: Vec::new(),
                workspace_git: Vec::new(),
                zoomed_panes: Vec::new(),
                tasks: Some(Vec::new()),
            })
            .unwrap();
        model
    }

    /// A `TaskChanged` as the GUI takes it: the model, then `tasks`.
    fn change(model: &mut SessionModel, tasks: &mut DeviceTasks, task: Task) -> bool {
        let Ok(AppliedEvent::Task { task, previous }) =
            model.put_event(SessionEvent::TaskChanged(task), None)
        else {
            panic!("a Task event");
        };
        tasks.changed(task, previous.as_deref())
    }

    #[test]
    fn an_answer_goes_back_with_what_it_was_for_and_the_archived_list_keeps_its_own() {
        let (mut outbox, sent) = Outbox::connected();
        let mut tasks = DeviceTasks::default();
        let get = tasks
            .send(
                &mut outbox,
                TaskRequest::GetTask(TaskId::from_u128(1)),
                TaskPurpose::Get(TaskId::from_u128(1)),
            )
            .unwrap();
        let list = tasks
            .send(
                &mut outbox,
                TaskRequest::ListTasks(TaskList { archived: true }),
                TaskPurpose::ListArchived,
            )
            .unwrap();
        assert!(matches!(
            sent.try_recv(),
            Ok(ClientMessage::Call(Call { server_id: ServerId(7), id, .. })) if id == get
        ));
        assert!(tasks.asked(Some(get)) && tasks.asked(Some(list)));

        let archived = vec![task(2, None, true)];
        assert!(
            tasks
                .receive(list, Ok(TaskResponse::ListTasks(archived.clone())))
                .is_none()
        );
        assert_eq!(tasks.archived, Some(archived));
        let answer = tasks.receive(get, Err(Failure::new("not_found", "no Task 1")));
        assert!(matches!(answer, Some((TaskPurpose::Get(_), Err(_)))));
        assert!(
            tasks
                .receive(get, Ok(TaskResponse::ListTasks(Vec::new())))
                .is_none(),
            "an answer is taken once"
        );
    }

    #[test]
    fn a_change_moves_a_task_in_and_out_of_the_archived_list_and_says_when_it_starts() {
        let mut model = model();
        let mut tasks = DeviceTasks {
            archived: Some(Vec::new()),
            ..DeviceTasks::default()
        };
        assert!(!change(&mut model, &mut tasks, task(1, None, false)));
        assert!(
            change(&mut model, &mut tasks, task(1, Some(3), false)),
            "it started"
        );
        assert!(
            !change(&mut model, &mut tasks, task(1, Some(3), false)),
            "already started"
        );

        assert!(!change(&mut model, &mut tasks, task(1, Some(3), true)));
        assert_eq!(tasks.archived.as_ref().unwrap()[0].id, TaskId::from_u128(1));
        assert!(model.tasks().unwrap().is_empty());
        change(&mut model, &mut tasks, task(1, None, false));
        assert!(tasks.archived.as_ref().unwrap().is_empty(), "restored");

        let task = TaskId::from_u128(1);
        model
            .put_event(SessionEvent::TaskRemoved { task }, None)
            .unwrap();
        tasks.removed(task);
        assert!(model.tasks().unwrap().is_empty());
    }

    #[test]
    fn a_start_waits_for_its_agent_once_and_back_in_to_do_waits_afresh() {
        let mut model = model();
        let mut tasks = DeviceTasks::default();
        let id = TaskId::from_u128(1);
        let at = Instant::now();
        assert_eq!(tasks.watch_start(id, false, at), Some(at));
        // This Client's own Start seen after the event: the same wait, now its own.
        assert_eq!(
            tasks.watch_start(id, true, at + Duration::from_secs(1)),
            None
        );
        assert!(tasks.starting(id, at + AGENT_WAIT / 2));
        assert!(!tasks.starting(id, at + AGENT_WAIT));
        assert_eq!(tasks.waiting_since(id), Some(at));

        change(&mut model, &mut tasks, task(1, None, false));
        assert_eq!(tasks.waiting_since(id), None, "back in To do");
        tasks.watch_start(id, true, at);
        assert_eq!(tasks.settle_start(id), Some(true));
        assert_eq!(tasks.settle_start(id), None);
    }

    #[test]
    fn nothing_is_owed_once_the_connection_closes() {
        let (mut outbox, _sent) = Outbox::connected();
        let mut tasks = DeviceTasks::default();
        let request = tasks.send(
            &mut outbox,
            TaskRequest::ListTasks(TaskList { archived: false }),
            TaskPurpose::Change,
        );
        tasks.connection_closed();
        assert!(!tasks.asked(request));
        assert!(
            tasks
                .send(
                    &mut Outbox::default(),
                    TaskRequest::ListTasks(TaskList { archived: false }),
                    TaskPurpose::Change
                )
                .is_none(),
            "nothing goes out without a connection"
        );
    }
}
