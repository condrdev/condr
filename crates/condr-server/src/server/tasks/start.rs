//! `StartTask` (ADR 0068): reserve the Task, prepare its Workspace, write its file, wait
//! for the shell and type the Agent's command, then link. Typing is the commit point: a
//! failure before it undoes only what this Start made, and nothing after it is undone. A
//! new worktree's setup moves the commit point to its start (ADR 0084). In a Chat there is no
//! file: the Chat takes the shell's place and the Task's text is its first message, which is
//! the commit point (ADR 0115).

use super::super::worktrees::{self, Rollback, wait_for_setup};
use super::launch::{self, Placed};
use super::*;
use condr_core::WorktreeSetup;
use condr_core::chat::{Origin, Sender};
use condr_core::protocol::{Failure, TaskStarted, kind};
use condr_core::{
    AgentKind, StartPlace, TabId, TaskId, branch_is_checked_out, default_task_branch,
};

/// Where the Start runs, as resolved under the lock.
enum Plan {
    /// A new Tab in an open Workspace.
    Existing(WorkspaceId),
    /// The Task's last folder opened again; `managed` re-associates it with the
    /// repository's open Workspace when the last place says Condr made it.
    Reopen {
        path: PathBuf,
        managed: Option<(WorkspaceId, PathBuf, Option<String>)>,
    },
    NewWorktree {
        parent_workspace_id: WorkspaceId,
        parent_root: PathBuf,
        branch: String,
        start: Option<String>,
        root_directory: Option<PathBuf>,
        copy_include: bool,
    },
}

/// What this Start made, which a failure before the commit point undoes.
pub(in crate::server) struct Made<'a> {
    /// The Workspace or the Tab it opened.
    pub(in crate::server) placed: Placed<'a>,
    /// What takes back the worktree it made, and the branch it made for it.
    pub(in crate::server) worktree: Option<Rollback>,
}

/// Holds the Task in "Starting" and the Workspace it chose; dropping it before the
/// commit, by a failure or a panic, gives both back.
struct Reservation<'a> {
    state: &'a Arc<Mutex<RuntimeState>>,
    task: TaskId,
    committed: bool,
}

impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        let mut state = self.state.lock().or_abort();
        if let Some(tasks) = state.tasks.as_mut() {
            tasks.claims.remove(&self.task);
        }
        if let Ok(task) = state.task_mut(self.task) {
            task.starting = false;
            state.task_changed(self.task);
        }
    }
}

fn error(code: &str, message: impl Into<String>) -> Failure {
    Failure::new(code, message)
}

/// Runs one Start to its answer. It belongs to the Server, not to the connection that
/// asked: a requester that leaves does not stop it (ADR 0068).
pub(in crate::server) fn start(
    state: &Arc<Mutex<RuntimeState>>,
    lifecycle: &Arc<ServerLifecycle>,
    task: TaskId,
    place: Option<StartPlace>,
    agent: AgentKind,
    chat: bool,
    setup: (WorktreeSetup, Option<ClientWriter>),
) -> Result<TaskStarted, Failure> {
    let Some(_operation) = lifecycle.begin_operation() else {
        return Err(error(kind::SERVER_STOPPING, "the Server is stopping"));
    };
    answer_or_fail(
        || run(state, lifecycle, task, place, agent, chat, setup),
        |message| Err(error(kind::INTERNAL_ERROR, message)),
    )
}

fn run(
    state: &Arc<Mutex<RuntimeState>>,
    lifecycle: &Arc<ServerLifecycle>,
    id: TaskId,
    place: Option<StartPlace>,
    agent: AgentKind,
    chat: bool,
    setup: (WorktreeSetup, Option<ClientWriter>),
) -> Result<TaskStarted, Failure> {
    if chat {
        state.lock().or_abort().chat_with(agent)?;
    } else if agent.spec().initial_prompt.args("").is_none() {
        return Err(error(
            kind::AGENT_UNSUPPORTED,
            format!("{} cannot be started on a Task", agent.label()),
        ));
    }
    // The last folder is looked at off the lock; the plan is made under it.
    let last_path = {
        let mut state = state.lock().or_abort();
        let task = state.task_mut(id)?;
        startable(task)?;
        task.last.as_ref().map(|last| last.path.clone())
    };
    let last_exists = last_path.as_deref().is_some_and(std::path::Path::is_dir);
    let (plan, title, description, files, worktree_root) = {
        let mut state = state.lock().or_abort();
        let task = state.task_mut(id)?;
        startable(task)?;
        let task = task.clone();
        let plan = state.plan(&task, place, last_exists)?;
        let tasks = state.tasks.as_mut().expect("checked by the request");
        if let Plan::Existing(workspace_id) = &plan {
            tasks.claims.insert(id, *workspace_id);
        }
        let files = tasks.file(id);
        state.task_mut(id)?.starting = true;
        state.task_changed(id);
        (
            plan,
            task.title,
            task.description.unwrap_or_default(),
            files,
            state.worktree_root.clone(),
        )
    };
    let mut reservation = Reservation {
        state,
        task: id,
        committed: false,
    };

    let mut made = Made {
        placed: Placed::new(state),
        worktree: None,
    };
    // A panic fails the Start as an error does, so what it made is undone too (ADR 0053).
    let result = answer_or_fail(
        || {
            prepare(
                state,
                lifecycle,
                id,
                &plan,
                &title,
                worktree_root,
                setup,
                &mut made,
            )
            .map_err(|error| error.with_detail("step", "workspace"))
            .and_then(|(workspace_id, tab_id, pane_id)| {
                #[cfg(test)]
                RuntimeState::panic_if_injected(state, "task-start", workspace_id.as_u64());
                let task = if chat {
                    GivenTask::Message(first_message(&title, &description))
                } else {
                    write_task_file(&files, &title, &description)
                        .map_err(|error| error.with_detail("step", "task_file"))?;
                    GivenTask::File(&files)
                };
                let place = (workspace_id, made.placed.workspace().is_some());
                if state.lock().or_abort().setup_pending(pane_id) {
                    // A worktree's setup may take minutes and may fail; the Start commits as it
                    // waits, so neither undoes the worktree, and answers once the Agent is typed,
                    // when the 30 seconds an Agent has to appear begin (ADR 0084).
                    {
                        let mut guard = state.lock().or_abort();
                        commit(&mut guard, &mut reservation, id, place, agent);
                    }
                    if wait_for_setup(state, lifecycle, pane_id)
                        && let Err(failure) =
                            start_agent(state, lifecycle, None, id, agent, &task, place, pane_id)
                    {
                        tracing::info!(
                            task = %id,
                            "the Agent did not start after the setup: {}",
                            failure.message
                        );
                    }
                } else {
                    start_agent(
                        state,
                        lifecycle,
                        Some(&mut reservation),
                        id,
                        agent,
                        &task,
                        place,
                        pane_id,
                    )
                    .map_err(|error| error.with_detail("step", "agent"))?;
                }
                Ok(TaskStarted {
                    workspace_id,
                    tab_id,
                    pane_id,
                })
            })
        },
        |message| Err(error(kind::INTERNAL_ERROR, message)),
    );
    // Past the commit point nothing is undone, even after a panic.
    if result.is_err() && !reservation.committed {
        undo_failed(made, lifecycle.is_stopping());
    } else {
        made.placed.keep();
    }
    if let Err(failure) = &result {
        tracing::info!(
            task = %id,
            step = failure.details.get("step").map_or("", String::as_str),
            code = %failure.kind,
            "a Task did not start: {}",
            failure.message
        );
    }
    result
}

/// A Task a Start may take: neither archived, started nor already starting.
fn startable(task: &condr_core::Task) -> Result<(), Failure> {
    if task.archived {
        return Err(error(
            kind::TASK_ARCHIVED,
            "restore the Task before starting it",
        ));
    }
    if task.starting {
        return Err(error(
            kind::TASK_STARTING,
            format!("Task {} is already starting", task.id),
        ));
    }
    if task.workspace.is_some() {
        return Err(error(
            kind::TASK_STARTED,
            format!("Task {} is already started", task.id),
        ));
    }
    Ok(())
}

impl RuntimeState {
    /// Resolves `place`, or the default when there is none (ADR 0068): continue where
    /// the Task was worked, else its repository's Workspace when no Task holds it, else a
    /// new worktree of it; a Task without a repository takes the Device's first Workspace
    /// no Task holds.
    fn plan(
        &self,
        task: &condr_core::Task,
        place: Option<StartPlace>,
        last_exists: bool,
    ) -> Result<Plan, Failure> {
        let tasks = self.tasks.as_ref().expect("checked by the request");
        let held = |workspace_id: WorkspaceId| {
            tasks
                .holder(workspace_id)
                .is_some_and(|holder| holder != task.id)
        };
        let repository_workspace = task
            .repository
            .as_deref()
            .and_then(|repository| self.session.workspace_by_root(repository));
        let place = match place {
            Some(place) => place,
            None => match &task.last {
                Some(last)
                    if last_exists
                        && self
                            .session
                            .workspace_by_root(&last.path)
                            .is_none_or(|workspace| !held(workspace.id())) =>
                {
                    StartPlace::Continue
                }
                // The folder is gone: a new worktree on the branch it had.
                Some(last) if !last_exists && repository_workspace.is_some() => {
                    StartPlace::NewWorktree {
                        branch: last.branch.clone(),
                        start: None,
                        folder: None,
                        copy_include: true,
                    }
                }
                _ => match (&task.repository, repository_workspace) {
                    (Some(_), Some(workspace)) if !held(workspace.id()) => {
                        StartPlace::Workspace(workspace.id())
                    }
                    (Some(_), Some(_)) => StartPlace::NewWorktree {
                        branch: None,
                        start: None,
                        folder: None,
                        copy_include: true,
                    },
                    (Some(_), None) => return Err(where_required(task)),
                    (None, _) => self
                        .session
                        .workspaces()
                        .iter()
                        .find(|workspace| !held(workspace.id()))
                        .map(|workspace| StartPlace::Workspace(workspace.id()))
                        .ok_or_else(|| where_required(task))?,
                },
            },
        };
        let held_error = |workspace_id: WorkspaceId| {
            error(
                kind::WORKSPACE_HAS_TASK,
                format!(
                    "Workspace {} belongs to another Task",
                    workspace_id.as_u64()
                ),
            )
        };
        match place {
            StartPlace::Continue => {
                let last = task.last.as_ref().ok_or_else(|| {
                    error(
                        kind::NO_LAST_PLACE,
                        "the Task was never worked, so there is nothing to continue",
                    )
                })?;
                if let Some(workspace) = self.session.workspace_by_root(&last.path) {
                    if held(workspace.id()) {
                        return Err(held_error(workspace.id()));
                    }
                    return Ok(Plan::Existing(workspace.id()));
                }
                if !last_exists {
                    return Err(error(
                        kind::FOLDER_MISSING,
                        format!("the folder no longer exists: {}", last.path.display()),
                    ));
                }
                // Condr's own record that it made the worktree, and its repository open.
                let managed = last
                    .managed
                    .then_some(last.repository.as_deref())
                    .flatten()
                    .and_then(|repository| self.session.workspace_by_root(repository))
                    .map(|parent| {
                        (
                            parent.id(),
                            parent.root_directory().to_path_buf(),
                            last.base_branch.clone(),
                        )
                    });
                Ok(Plan::Reopen {
                    path: last.path.clone(),
                    managed,
                })
            }
            StartPlace::Workspace(workspace_id) => {
                if self.session.workspace(workspace_id).is_none() {
                    return Err(error(
                        kind::WORKSPACE_NOT_FOUND,
                        format!("no Workspace {}", workspace_id.as_u64()),
                    ));
                }
                if held(workspace_id) {
                    return Err(held_error(workspace_id));
                }
                Ok(Plan::Existing(workspace_id))
            }
            StartPlace::NewWorktree {
                branch,
                start,
                folder,
                copy_include,
            } => {
                let root_directory = folder
                    .as_ref()
                    .map(super::super::worktrees::folder)
                    .transpose()
                    .map_err(|reason| error(kind::UNSUPPORTED_PATH, reason))?;
                let repository = task.repository.as_deref().ok_or_else(|| {
                    error(
                        kind::NO_REPOSITORY,
                        "a new worktree needs the Task's repository",
                    )
                })?;
                let parent = repository_workspace.ok_or_else(|| {
                    error(
                        kind::REPOSITORY_NOT_OPEN,
                        format!("open {} first", repository.display()),
                    )
                })?;
                Ok(Plan::NewWorktree {
                    parent_workspace_id: parent.id(),
                    parent_root: parent.root_directory().to_path_buf(),
                    branch: branch
                        .map(|branch| branch.trim().to_owned())
                        .filter(|branch| !branch.is_empty())
                        .unwrap_or_else(|| default_task_branch(&task.title, repository)),
                    start,
                    root_directory,
                    copy_include,
                })
            }
        }
    }
}

fn where_required(task: &condr_core::Task) -> Failure {
    error(
        kind::WHERE_REQUIRED,
        match &task.repository {
            Some(repository) => format!("open {} first", repository.display()),
            None => "open a Workspace on this Device first".into(),
        },
    )
}

/// The Workspace, its Tab and the Pane the Agent starts in.
#[allow(clippy::too_many_arguments)]
fn prepare(
    state: &Arc<Mutex<RuntimeState>>,
    lifecycle: &Arc<ServerLifecycle>,
    id: TaskId,
    plan: &Plan,
    title: &str,
    worktree_root: Option<PathBuf>,
    (setup, requester): (WorktreeSetup, Option<ClientWriter>),
    made: &mut Made<'_>,
) -> Result<(WorkspaceId, TabId, PaneId), Failure> {
    let failed = |message: String| error(kind::WORKSPACE_FAILED, message);
    let created = |result: LayoutResult, made: &mut Made| match result {
        LayoutResult::WorkspaceCreated {
            workspace_id,
            tab_id,
            pane_id,
        } => {
            made.placed.made_workspace(workspace_id);
            Ok((workspace_id, tab_id, pane_id))
        }
        _ => Err(failed("the Workspace was not created".into())),
    };
    let open = |prepared: PreparedExternalLayout, made: &mut Made| {
        let result = Layouts::own(state, lifecycle)
            .commit(|state| {
                let effect = apply_prepared_external_layout(state, prepared);
                claimed(state, id, title, effect)
            })
            .map_err(failed)?;
        created(result, made)
    };
    match plan {
        Plan::Existing(workspace_id) => {
            let (tab_id, pane_id) = made
                .placed
                .open_tab(lifecycle, *workspace_id, title.to_owned())
                .map_err(failed)?;
            Ok((*workspace_id, tab_id, pane_id))
        }
        Plan::Reopen { path, managed } => {
            // Managed again only when the folder is still a linked worktree of the
            // repository the record names (ADR 0068).
            let reopened = managed.as_ref().and_then(|(parent_id, parent_root, base)| {
                worktrees::reopen(*parent_id, parent_root, base.clone(), path)
            });
            let prepared = match reopened {
                Some(creation) => creation.into(),
                None => prepare_external_layout(ExternalLayoutPlan::CreateWorkspace {
                    root: path.clone(),
                    name: None,
                })
                .map_err(|refusal| failed(refusal.into()))?,
            };
            open(prepared, made)
        }
        Plan::NewWorktree {
            parent_workspace_id,
            parent_root,
            branch,
            start,
            root_directory,
            copy_include,
        } => {
            let parent = worktrees::parent(parent_root).map_err(failed)?;
            match branch_is_checked_out(&parent, branch) {
                Ok(true) => {
                    return Err(error(
                        kind::BRANCH_CHECKED_OUT,
                        format!("branch {branch} is already checked out"),
                    ));
                }
                Ok(false) => {}
                Err(git) => return Err(failed(git.to_string())),
            }
            let creation = worktrees::NewWorktree {
                parent_workspace_id: *parent_workspace_id,
                parent_root: parent_root.clone(),
                branch: branch.clone(),
                start: start.clone(),
                worktree_root,
                root_directory: root_directory.clone(),
                setup,
                copy_include: *copy_include,
                requester,
                chat: None,
            }
            .create()
            .map_err(failed)?;
            made.worktree = creation.rollback();
            open(creation.into(), made)
        }
    }
}

/// Claims a Workspace a Start created as it is created, so no other Start takes it for
/// its own before this one links it, and names its Tab after the Task, as a new Tab in an
/// open Workspace is, rather than after the Agent's own terminal title.
fn claimed(
    state: &mut RuntimeState,
    id: TaskId,
    title: &str,
    mut effect: Result<LayoutEffect, String>,
) -> Result<LayoutEffect, String> {
    if let Ok(LayoutEffect {
        result:
            LayoutResult::WorkspaceCreated {
                workspace_id,
                tab_id,
                ..
            },
        event,
        ..
    }) = &mut effect
    {
        if let Some(tasks) = state.tasks.as_mut() {
            tasks.claims.insert(id, *workspace_id);
        }
        if state.session.rename_tab(*tab_id, title) {
            state.schedule_snapshot(state.session.snapshot());
            *event = state.layout_changed_event();
        }
    }
    effect
}

/// `tasks/<id>.md` in the data directory: the title, a blank line and the description,
/// outside the worktree so `git status` does not show it.
fn write_task_file(file: &std::path::Path, title: &str, description: &str) -> Result<(), Failure> {
    // The person's alone, as the store is: owner-only directory and file.
    crate::persistence::write_private_file(file, &format!("{title}\n\n{description}")).map_err(
        |io| {
            error(
                kind::TASK_FILE_FAILED,
                format!("cannot write {}: {io}", file.display()),
            )
        },
    )
}

/// What tells the Agent its Task.
enum GivenTask<'a> {
    /// A command line cannot take the text, so it names the Task's file.
    File(&'a std::path::Path),
    /// A Chat's first message is the text itself (ADR 0115).
    Message(String),
}

fn first_message(title: &str, description: &str) -> String {
    format!("{title}\n\n{description}").trim_end().to_owned()
}

/// The one short sentence the Agent starts on (ADR 0068).
pub(in crate::server) fn initial_prompt(file: &std::path::Path) -> String {
    format!("Read {} and do the task it describes.", file.display())
}

/// Links the Task to the Workspace it started in: from here on nothing is undone.
fn commit(
    state: &mut RuntimeState,
    reservation: &mut Reservation<'_>,
    id: TaskId,
    (workspace_id, made_workspace): (WorkspaceId, bool),
    agent: AgentKind,
) {
    reservation.committed = true;
    let last = state.last_place(workspace_id);
    let tasks = state.tasks.as_mut().expect("checked by the request");
    tasks.claims.remove(&id);
    let task = state
        .task_mut(id)
        .expect("a starting Task is never deleted");
    task.starting = false;
    task.workspace = Some(workspace_id);
    task.made_workspace = made_workspace;
    task.last = last;
    state.task_changed(id);
    tracing::info!(
        task = %id,
        workspace = workspace_id.as_u64(),
        agent = agent.id(),
        "a Task started"
    );
}

/// Waits for the Pane's shell and types the Agent's command, or puts a Chat in its place and
/// sends the message; with a `reservation`, links the Task in the same step: the commit
/// point.
#[allow(clippy::too_many_arguments)]
fn start_agent(
    state: &Arc<Mutex<RuntimeState>>,
    lifecycle: &Arc<ServerLifecycle>,
    reservation: Option<&mut Reservation<'_>>,
    id: TaskId,
    agent: AgentKind,
    task: &GivenTask<'_>,
    // The Workspace, and whether this Start made it rather than borrowing it.
    (workspace_id, made_workspace): (WorkspaceId, bool),
    pane_id: PaneId,
) -> Result<(), Failure> {
    // A setup ran in it, when the Task is linked already.
    let used = reservation.is_none();
    let commit = |state: &mut RuntimeState| {
        if let Some(reservation) = reservation {
            commit(
                state,
                reservation,
                id,
                (workspace_id, made_workspace),
                agent,
            );
        }
    };
    let file = match task {
        GivenTask::File(file) => file,
        GivenTask::Message(text) => {
            chats::instead_of_shell(state, lifecycle, pane_id, agent, used)?;
            let mut state = state.lock().or_abort();
            state.send_from_server(pane_id, text.clone(), Sender::user(Origin::Server))?;
            commit(&mut state);
            return Ok(());
        }
    };
    let installation = launch::installation(state, agent)?;
    launch::start_agent(
        state,
        lifecycle,
        &installation,
        (file, &initial_prompt(file)),
        (workspace_id, pane_id),
        commit,
    )?;
    Ok(())
}

/// Undoes what a failed Start made before its commit point: the Workspace or the Tab,
/// then the worktree, then a branch still where it was made. A stopping Server keeps the
/// Tab and a Workspace it made, which returns without a Task (ADR 0068), and only takes
/// back a worktree and branch no Workspace was made for.
pub(in crate::server) fn undo_failed(made: Made<'_>, stopping: bool) {
    let Made {
        mut placed,
        worktree,
    } = made;
    if stopping {
        let made_workspace = placed.workspace().is_some();
        placed.keep();
        if made_workspace {
            return;
        }
    }
    // The shells end before their worktree goes.
    drop(placed);
    if let Some(rollback) = &worktree
        && let Err(error) = rollback.undo()
    {
        tracing::warn!(
            "a failed Task Start left its worktree {}: {error}",
            rollback.root().display()
        );
    }
}
