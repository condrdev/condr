//! The Device's Tasks (ADR 0068): kept in the Server's state under its lock, written to
//! the task store off it, and sent only to the Clients that said `tasks` in `Hello`. A
//! started Task holds one Workspace; the Server clears that link in the same step the
//! Workspace closes.

use super::*;
use condr_core::protocol::{
    Failure, Respond, TaskArchive, TaskCall, TaskCreate, TaskEdit, TaskList, TaskReorder,
    TaskStart, TaskUpdate, Watch, kind,
};
use condr_core::{LastPlace, MAX_TASK_DESCRIPTION_BYTES, MAX_TASK_TITLE_BYTES, Task, TaskId};
use std::collections::{BTreeMap, HashMap};

/// A Start, from reserving its Task to the Agent taking it (ADR 0068).
pub(super) mod start;

pub(super) struct Tasks {
    /// Every Task, archived ones included, each with its description.
    items: BTreeMap<TaskId, Task>,
    #[cfg(feature = "store")]
    store: Option<Arc<crate::store_writer::StoreWriter>>,
    /// Where each Task's file goes once it starts: `<data directory>/tasks`.
    files: PathBuf,
    /// The approvals the database held when it opened, until the Server takes them.
    approvals: std::collections::HashSet<String>,
    /// The Workspace each Start under way has chosen, which no other Start may take.
    pub(super) claims: HashMap<TaskId, WorkspaceId>,
}

impl Tasks {
    /// Tasks kept in memory only, their files under `files`.
    #[cfg_attr(not(feature = "store"), allow(dead_code))]
    pub(super) fn in_memory(files: PathBuf) -> Self {
        Self {
            items: BTreeMap::new(),
            #[cfg(feature = "store")]
            store: None,
            files,
            approvals: std::collections::HashSet::new(),
            claims: HashMap::new(),
        }
    }

    /// The Device's Tasks as the Server's database keeps them, or in memory for a Server
    /// without one.
    pub(super) fn open(stored: &mut super::stored::Stored, files: PathBuf) -> Self {
        let mut tasks = Self::in_memory(files);
        tasks.items = std::mem::take(&mut stored.tasks)
            .into_iter()
            .map(|task| (task.id, task))
            .collect();
        tasks.approvals = std::mem::take(&mut stored.approvals);
        #[cfg(feature = "store")]
        {
            tasks.store = stored.store.clone();
        }
        tasks
    }

    /// The approvals the database held when it opened (ADR 0084).
    pub(super) fn take_approvals(&mut self) -> std::collections::HashSet<String> {
        std::mem::take(&mut self.approvals)
    }

    /// Writes an approval to the database, when there is one (ADR 0084).
    pub(super) fn record_approval(&self, key: &str) {
        #[cfg(feature = "store")]
        if let Some(store) = &self.store {
            store.approve(key.to_owned());
        }
        #[cfg(not(feature = "store"))]
        let _ = key;
    }

    /// Writes what is pending to the Server's database, Teams' changes included; the
    /// Server calls it on its way out.
    pub(super) fn shutdown(&mut self) -> io::Result<()> {
        #[cfg(feature = "store")]
        if let Some(store) = &self.store {
            return store.shutdown();
        }
        Ok(())
    }

    fn persist(&self, id: TaskId) {
        #[cfg(feature = "store")]
        if let Some(store) = &self.store {
            store.schedule_task(id, self.items.get(&id).cloned());
        }
        #[cfg(not(feature = "store"))]
        let _ = id;
    }

    pub(super) fn file(&self, id: TaskId) -> PathBuf {
        self.files.join(format!("{id}.md"))
    }

    /// The Task that holds `workspace_id`, or a Start under way that chose it.
    pub(super) fn holder(&self, workspace_id: WorkspaceId) -> Option<TaskId> {
        self.items
            .values()
            .find(|task| task.workspace == Some(workspace_id))
            .map(|task| task.id)
            .or_else(|| {
                self.claims
                    .iter()
                    .find(|(_, claimed)| **claimed == workspace_id)
                    .map(|(id, _)| *id)
            })
    }

    pub(super) fn get(&self, id: TaskId) -> Option<&Task> {
        self.items.get(&id)
    }

    /// The title of the Task `workspace_id` is for, and its file.
    pub(super) fn named(&self, workspace_id: WorkspaceId) -> Option<(String, PathBuf)> {
        let id = self.holder(workspace_id)?;
        Some((self.get(id)?.title.clone(), self.file(id)))
    }

    /// Above every To do and started Task.
    fn top(&self) -> i64 {
        self.items
            .values()
            .filter(|task| !task.archived)
            .map(|task| task.order)
            .min()
            .map_or(0, |order| order - 1)
    }

    /// The To do and started Tasks, or the archived ones, in order and without
    /// descriptions.
    pub(super) fn summaries(&self, archived: bool) -> Vec<Task> {
        let mut tasks = self
            .items
            .values()
            .filter(|task| task.archived == archived)
            .map(Task::summary)
            .collect::<Vec<_>>();
        tasks.sort_by_key(|task| (task.order, task.id));
        tasks
    }
}

fn not_found(id: TaskId) -> Failure {
    Failure::new(kind::TASK_NOT_FOUND, format!("no Task {id} on this Device"))
}

fn invalid(message: impl Into<String>) -> Failure {
    Failure::new(kind::INVALID_TASK, message)
}

/// A title as kept: trimmed, one line, and not too long.
fn valid_title(title: &str) -> Result<String, Failure> {
    let title = title.trim();
    if title.is_empty() {
        return Err(invalid("a Task needs a title"));
    }
    if title.len() > MAX_TASK_TITLE_BYTES {
        return Err(invalid(format!(
            "a title is at most {MAX_TASK_TITLE_BYTES} bytes"
        )));
    }
    if title.chars().any(char::is_control) {
        return Err(invalid("a title is one line of text"));
    }
    Ok(title.to_owned())
}

fn valid_description(description: &str) -> Result<(), Failure> {
    if description.len() > MAX_TASK_DESCRIPTION_BYTES {
        return Err(invalid("a description is at most 64 KiB"));
    }
    Ok(())
}

impl RuntimeState {
    fn tasks_mut(&mut self) -> &mut Tasks {
        self.tasks
            .as_mut()
            .expect("Task requests reach only a Server that keeps Tasks")
    }

    /// The Server's Tasks; once a stopping Server has taken them, none.
    fn kept_tasks(&mut self) -> Result<&mut Tasks, Failure> {
        self.tasks.as_mut().ok_or_else(stopping_server)
    }

    /// The Task `id`; once a stopping Server has taken its Tasks, none.
    pub(super) fn task_mut(&mut self, id: TaskId) -> Result<&mut Task, Failure> {
        self.kept_tasks()?
            .items
            .get_mut(&id)
            .ok_or_else(|| not_found(id))
    }

    /// Stores `id` and tells the Clients that take Tasks.
    pub(super) fn task_changed(&mut self, id: TaskId) {
        let Some(tasks) = &self.tasks else { return };
        tasks.persist(id);
        if let Some(task) = tasks.items.get(&id) {
            let summary = task.summary();
            // The event keeps a 0.3.3 Client's Tasks; a newer one has the watch.
            // compat(0.3.3): delete with Hello's `tasks` (ADR 0104).
            self.publish_background(SessionEvent::TaskChanged(summary.clone()));
            self.send_task_update(TaskUpdate::Changed(Box::new(summary)));
        }
    }

    /// Watches the To do and started Tasks for `client_id`: all of them now, then each
    /// change. Says whether the connection must close.
    fn watch_tasks(&mut self, client_id: u64, mut watch: Watch<TaskUpdate>) -> bool {
        let Some(tasks) = &self.tasks else {
            return watch.fail(Failure::unsupported());
        };
        let close = watch.send(TaskUpdate::Reset(tasks.summaries(false)));
        if watch.is_open() {
            self.task_watches.entry(client_id).or_default().push(watch);
        }
        close
    }

    /// The Tasks watch `id` of `client_id`, which its Client cancelled.
    pub(super) fn take_task_watch(&mut self, client_id: u64, id: u64) -> Option<Watch<TaskUpdate>> {
        let watches = self.task_watches.get_mut(&client_id)?;
        let index = watches.iter().position(|watch| watch.id() == Some(id))?;
        Some(watches.swap_remove(index))
    }

    /// Drops every Tasks watch of `client_id` unanswered: its connection is gone.
    pub(super) fn forget_task_watches(&mut self, client_id: u64) {
        for watch in self.task_watches.remove(&client_id).unwrap_or_default() {
            watch.forget();
        }
    }

    /// Sends `update` to every Tasks watch, dropping those it ended.
    fn send_task_update(&mut self, update: TaskUpdate) {
        for watches in self.task_watches.values_mut() {
            for watch in watches.iter_mut() {
                // A connection that must close finds out on its own loop.
                let _ = watch.send(update.clone());
            }
            watches.retain(Watch::is_open);
        }
    }

    /// Where `workspace_id` has its work, for a Task to continue there (ADR 0068).
    pub(super) fn last_place(&self, workspace_id: WorkspaceId) -> Option<LastPlace> {
        let workspace = self.session.workspace(workspace_id)?;
        let association = workspace.worktree();
        Some(LastPlace {
            path: workspace.root_directory().to_path_buf(),
            branch: self
                .root_repository(workspace_id)
                .and_then(|git| git.repository.branch().map(str::to_owned)),
            base_branch: association
                .and_then(|association| association.base_branch().map(str::to_owned)),
            managed: association.is_some_and(|association| association.is_managed()),
            repository: association
                .map(|association| association.parent_root_directory().to_path_buf()),
        })
    }

    /// Lets go of every Workspace `next` no longer has, recording where its Task was
    /// worked from the structure that still has it. Called just before `next` becomes the
    /// Session, so a Workspace number used again never points at an old Task; the caller
    /// publishes the returned Tasks once it has.
    pub(super) fn release_closed_task_workspaces(&mut self, next: &Session) -> Vec<TaskId> {
        let Some(tasks) = &self.tasks else {
            return Vec::new();
        };
        let lost = tasks
            .items
            .values()
            .filter_map(|task| {
                let workspace_id = task.workspace?;
                next.workspace(workspace_id)
                    .is_none()
                    .then_some((task.id, workspace_id))
            })
            .collect::<Vec<_>>();
        for &(id, workspace_id) in &lost {
            let last = self.last_place(workspace_id);
            let task = self.tasks_mut().items.get_mut(&id).expect("listed above");
            task.workspace = None;
            task.made_workspace = false;
            if last.is_some() {
                task.last = last;
            }
            tracing::info!(
                task = %id,
                workspace = workspace_id.as_u64(),
                "a Task's Workspace closed; it is back in To do"
            );
        }
        lost.into_iter().map(|(id, _)| id).collect()
    }

    /// After a restart: a Task whose Workspace did not come back keeps the last place its
    /// Start recorded and returns to To do (ADR 0068).
    pub(super) fn release_lost_task_workspaces(&mut self) {
        let session = self.session.clone();
        for id in self.release_closed_task_workspaces(&session) {
            self.task_changed(id);
        }
    }

    /// The Tasks a Bootstrap carries to a Client that said `tasks`.
    pub(super) fn bootstrap_tasks(&self, hinted: bool) -> Option<Vec<Task>> {
        hinted
            .then(|| self.tasks.as_ref().map(|tasks| tasks.summaries(false)))
            .flatten()
    }

    // The Task requests answered under the lock: every one but Start and an Archive that
    // closes its Workspace, which take their time off it.

    pub(super) fn create_task(&mut self, request: TaskCreate) -> Result<Task, Failure> {
        let TaskCreate {
            title,
            description,
            repository,
        } = request;
        self.kept_tasks()?;
        let title = valid_title(&title)?;
        valid_description(&description)?;
        if let Some(repository) = &repository {
            self.valid_repository(repository)?;
        }
        let tasks = self.tasks_mut();
        let id = TaskId::from_uuid(uuid::Uuid::now_v7());
        let task = Task {
            id,
            title,
            description: Some(description),
            repository,
            order: tasks.top(),
            archived: false,
            workspace: None,
            made_workspace: false,
            starting: false,
            last: None,
        };
        tasks.items.insert(id, task.clone());
        self.task_changed(id);
        Ok(task)
    }

    pub(super) fn edit_task(&mut self, request: TaskEdit) -> Result<Task, Failure> {
        let TaskEdit {
            task: id,
            title,
            description,
            repository,
        } = request;
        self.kept_tasks()?;
        let title = title.as_deref().map(valid_title).transpose()?;
        if let Some(description) = &description {
            valid_description(description)?;
        }
        if let Some(Some(repository)) = &repository {
            self.valid_repository(repository)?;
        }
        let task = self.task_mut(id)?;
        if let Some(title) = title {
            task.title = title;
        }
        if let Some(description) = description {
            task.description = Some(description);
        }
        if let Some(repository) = repository {
            task.repository = repository;
        }
        let task = task.clone();
        self.task_changed(id);
        Ok(task)
    }

    pub(super) fn delete_task(&mut self, id: TaskId) -> Result<(), Failure> {
        let task = self.task_mut(id)?;
        refuse_busy(task)?;
        self.tasks_mut().items.remove(&id);
        self.tasks_mut().persist(id);
        self.publish_background(SessionEvent::TaskRemoved { task: id });
        self.send_task_update(TaskUpdate::Removed(id));
        Ok(())
    }

    /// Archives `id`; its Workspace stays open.
    pub(super) fn archive_task(&mut self, id: TaskId) -> Result<Task, Failure> {
        if self.task_mut(id)?.starting {
            return Err(starting(id));
        }
        Ok(self.archive(id))
    }

    pub(super) fn restore_task(&mut self, id: TaskId) -> Result<Task, Failure> {
        let top = self.kept_tasks()?.top();
        let task = self.task_mut(id)?;
        if task.archived {
            task.archived = false;
            task.order = top;
            self.task_changed(id);
        }
        Ok(self.task_mut(id)?.clone())
    }

    pub(super) fn reorder_task(&mut self, request: TaskReorder) -> Result<(), Failure> {
        let TaskReorder { task: id, index } = request;
        let task = self.task_mut(id)?;
        if task.archived {
            return Err(Failure::new(
                kind::TASK_ARCHIVED,
                "only a Task in To do moves",
            ));
        }
        refuse_busy(task)?;
        self.reorder(id, index as usize);
        Ok(())
    }

    pub(super) fn get_task(&mut self, id: TaskId) -> Result<Task, Failure> {
        Ok(self.task_mut(id)?.clone())
    }

    pub(super) fn list_tasks(&mut self, archived: bool) -> Result<Vec<Task>, Failure> {
        Ok(self.kept_tasks()?.summaries(archived))
    }

    /// Archives `id`, letting go of its Workspace, which stays open (ADR 0068).
    pub(super) fn archive(&mut self, id: TaskId) -> Task {
        let workspace = self.tasks_mut().items[&id].workspace;
        let last = workspace.and_then(|workspace| self.last_place(workspace));
        let task = self
            .tasks_mut()
            .items
            .get_mut(&id)
            .expect("checked by the caller");
        task.archived = true;
        task.workspace = None;
        task.made_workspace = false;
        if last.is_some() {
            task.last = last;
        }
        let task = task.clone();
        self.task_changed(id);
        task
    }

    /// Moves a To do Task to `index` among the To do Tasks and numbers them again.
    fn reorder(&mut self, id: TaskId, index: usize) {
        let tasks = self.tasks_mut();
        let mut todo = tasks
            .items
            .values()
            .filter(|task| !task.archived && task.workspace.is_none() && task.id != id)
            .map(|task| (task.order, task.id))
            .collect::<Vec<_>>();
        todo.sort();
        let mut order = todo.into_iter().map(|(_, id)| id).collect::<Vec<_>>();
        order.insert(index.min(order.len()), id);
        let changed = order
            .into_iter()
            .zip(0..)
            .filter_map(|(id, position)| {
                let task = tasks.items.get_mut(&id)?;
                (task.order != position).then(|| {
                    task.order = position;
                    id
                })
            })
            .collect::<Vec<_>>();
        for id in changed {
            self.task_changed(id);
        }
    }

    /// A Task's repository: the root of a repository Workspace open on this Device.
    fn valid_repository(&self, path: &std::path::Path) -> Result<(), Failure> {
        let open = path.is_absolute()
            && self
                .session
                .workspace_by_root(path)
                .is_some_and(|workspace| self.root_repository(workspace.id()).is_some());
        if open {
            Ok(())
        } else {
            Err(invalid(format!(
                "no repository Workspace is open at {}",
                path.display()
            )))
        }
    }
}

fn stopping_server() -> Failure {
    Failure::new(kind::SERVER_STOPPING, "the Server is stopping")
}

fn starting(id: TaskId) -> Failure {
    Failure::new(kind::TASK_STARTING, format!("Task {id} is starting"))
}

/// Refuses a Task that is starting or started, which only archiving ends.
fn refuse_busy(task: &Task) -> Result<(), Failure> {
    if task.starting {
        return Err(starting(task.id));
    }
    if task.workspace.is_some() {
        return Err(Failure::new(
            kind::TASK_STARTED,
            format!("Task {} is started; archive it first", task.id),
        ));
    }
    Ok(())
}

/// One `TaskService` Call (ADR 0104), to a Server that keeps Tasks: `calls` answers the
/// others. Says whether the connection must close.
pub(super) fn serve(requester: &Requester, call: TaskCall) -> bool {
    let state = || requester.state.lock().or_abort();
    match call {
        TaskCall::CreateTask(request, respond) => {
            let result = state().create_task(request);
            respond.answer(result)
        }
        TaskCall::EditTask(request, respond) => {
            let result = state().edit_task(request);
            respond.answer(result)
        }
        TaskCall::DeleteTask(task, respond) => {
            respond.answer(removing(requester, task, |state| state.delete_task(task)))
        }
        TaskCall::ArchiveTask(
            TaskArchive {
                task,
                close_workspace: true,
                remove_worktree,
            },
            respond,
        ) => {
            let (state, lifecycle, layouts, outbound) = (
                Arc::clone(&requester.state),
                Arc::clone(&requester.lifecycle),
                requester.layouts.clone(),
                requester.outbound.clone(),
            );
            thread::spawn(move || {
                archive_and_close(
                    &state,
                    &lifecycle,
                    &layouts,
                    &outbound,
                    respond,
                    task,
                    remove_worktree,
                )
            });
            false
        }
        TaskCall::ArchiveTask(TaskArchive { task, .. }, respond) => {
            respond.answer(removing(requester, task, |state| state.archive_task(task)))
        }
        TaskCall::RestoreTask(task, respond) => {
            let result = state().restore_task(task);
            respond.answer(result)
        }
        TaskCall::ReorderTask(request, respond) => {
            let result = state().reorder_task(request);
            respond.answer(result)
        }
        TaskCall::GetTask(task, respond) => {
            let result = state().get_task(task);
            respond.answer(result)
        }
        TaskCall::ListTasks(TaskList { archived }, respond) => {
            let result = state().list_tasks(archived);
            respond.answer(result)
        }
        TaskCall::WatchTasks((), watch) => state().watch_tasks(requester.client_id, watch),
        TaskCall::StartTask(
            TaskStart {
                task,
                place,
                agent,
                setup,
                chat,
            },
            respond,
        ) => {
            let (state, lifecycle, outbound) = (
                Arc::clone(&requester.state),
                Arc::clone(&requester.lifecycle),
                requester.outbound.clone(),
            );
            thread::spawn(move || {
                let asks = Some(outbound);
                respond.answer(start::start(
                    &state,
                    &lifecycle,
                    task,
                    place,
                    agent,
                    chat,
                    (setup, asks),
                ));
            });
            false
        }
    }
}

/// `change`, a Delete or an Archive of `task`, under the lock; once it is done the Task's
/// file goes too.
fn removing<T>(
    requester: &Requester,
    task: TaskId,
    change: impl FnOnce(&mut RuntimeState) -> Result<T, Failure>,
) -> Result<T, Failure> {
    let (result, file) = {
        let mut state = requester.state.lock().or_abort();
        let result = change(&mut state);
        let file = state.tasks.as_ref().map(|tasks| tasks.file(task));
        (result, file)
    };
    if result.is_ok()
        && let Some(file) = file
    {
        remove_task_file(&file);
    }
    result
}

/// An archived or deleted Task's file goes with it (ADR 0068).
fn remove_task_file(file: &std::path::Path) {
    if let Err(error) = std::fs::remove_file(file)
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!("left the task file {} behind: {error}", file.display());
    }
}

/// Archives a started Task and then closes its Workspace, removing a Managed Worktree
/// when asked. The answer goes first, since the requester may run in that Workspace.
/// Shutdown waits for it (ADR 0053), and a panic answers with an error.
pub(super) fn archive_and_close(
    state: &Arc<Mutex<RuntimeState>>,
    lifecycle: &Arc<ServerLifecycle>,
    layouts: &ClientLayouts,
    outbound: &ClientWriter,
    respond: Respond<Task>,
    id: TaskId,
    remove_worktree: bool,
) {
    let Some(_operation) = lifecycle.begin_operation() else {
        respond.fail(stopping_server());
        return;
    };
    let archived = answer_or_fail(
        || archive_for_close(state, id, remove_worktree),
        |message| Err(Failure::new(kind::INTERNAL_ERROR, message)),
    );
    let (task, close, file, kept) = match archived {
        Ok(archived) => archived,
        Err(failure) => {
            respond.fail(failure);
            return;
        }
    };
    remove_task_file(&file);
    respond.ok(task);
    // A worktree that cannot go stays, and its Workspace closes all the same (ADR 0085).
    let mut kept = kept;
    if let Some(command) = close {
        let workspace_id = match &command {
            LayoutCommand::RemoveWorktree { workspace_id, .. }
            | LayoutCommand::CloseWorkspace { workspace_id } => Some(*workspace_id),
            _ => None,
        };
        let removing = matches!(command, LayoutCommand::RemoveWorktree { .. });
        let mut closed = answer_or_fail(|| layouts.apply(command), Err);
        if removing && let (Err(reason), Some(workspace_id)) = (&closed, workspace_id) {
            kept = Some(reason.clone());
            closed = answer_or_fail(
                || layouts.apply(LayoutCommand::CloseWorkspace { workspace_id }),
                Err,
            );
        }
        if let Err(error) = closed {
            tracing::warn!(
                task = %id,
                "the archived Task's Workspace stays open: {error}"
            );
        }
    }
    if let Some(reason) = kept {
        queue_message(
            outbound,
            ServerMessage::Notice {
                message: format!("The archived Task's worktree stays: {reason}"),
            },
        );
    }
}

/// Archives `id` once its worktree, when it is to go, may be removed; returns the Task,
/// how to close its Workspace, and its file.
/// A worktree with changes is kept, and why is the last part (ADR 0085).
#[allow(clippy::type_complexity)]
fn archive_for_close(
    state: &Arc<Mutex<RuntimeState>>,
    id: TaskId,
    remove_worktree: bool,
) -> Result<(Task, Option<LayoutCommand>, PathBuf, Option<String>), Failure> {
    let planned = {
        let mut state = state.lock().or_abort();
        state
            .task_mut(id)
            .and_then(|task| {
                if task.starting {
                    return Err(starting(id));
                }
                Ok(task.workspace)
            })
            .and_then(|workspace| {
                let removal = match workspace {
                    Some(workspace_id) if remove_worktree => {
                        let workspace = state.session.workspace(workspace_id);
                        let association = workspace
                            .and_then(|workspace| workspace.worktree())
                            .filter(|association| association.is_managed())
                            .ok_or_else(|| {
                                Failure::new(
                                    kind::WORKTREE_NOT_REMOVABLE,
                                    "only a Managed Worktree is removed",
                                )
                            })?;
                        Some((
                            association.parent_root_directory().to_path_buf(),
                            workspace
                                .expect("has an association")
                                .root_directory()
                                .to_path_buf(),
                        ))
                    }
                    _ => None,
                };
                Ok((workspace, removal))
            })
    };
    let (workspace, mut removal) = planned?;
    // A worktree with changes stays, never forced, and the Task is archived all the same
    // (ADR 0085).
    let mut kept = None;
    if let Some((parent_root, root)) = &removal
        && let Err(reason) = super::worktrees::removable(parent_root, root)
    {
        kept = Some(reason);
        removal = None;
    }
    let mut state = state.lock().or_abort();
    if state.task_mut(id)?.starting {
        return Err(starting(id));
    }
    let file = state.tasks_mut().file(id);
    let task = state.archive(id);
    let close = workspace.map(|workspace_id| {
        if removal.is_some() {
            LayoutCommand::RemoveWorktree {
                workspace_id,
                force: false,
                delete_branch: false,
                teardown: condr_core::protocol::WorktreeTeardown::IfApproved,
            }
        } else {
            LayoutCommand::CloseWorkspace { workspace_id }
        }
    });
    Ok((task, close, file, kept))
}
