//! `TaskService`'s requests and responses (ADR 0068): the Tasks a Server keeps and starts.
//! A request that names only its Task is the [`crate::TaskId`] itself.

use crate::{AgentKind, PaneId, StartPlace, TabId, Task, TaskId, WorkspaceId, WorktreeSetup};
use std::path::PathBuf;

/// One update of a Tasks watch: the To do and started Tasks, without descriptions.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TaskUpdate {
    /// Every one, in place of what the Client has.
    Reset(Vec<Task>),
    /// One created or changed; an archived one leaves.
    Changed(Box<Task>),
    Removed(TaskId),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TaskCreate {
    pub title: String,
    pub description: String,
    pub repository: Option<PathBuf>,
}

/// `None` leaves a field as it is; `Some(None)` clears the repository.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TaskEdit {
    pub task: TaskId,
    pub title: Option<String>,
    pub description: Option<String>,
    pub repository: Option<Option<PathBuf>>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TaskArchive {
    pub task: TaskId,
    pub close_workspace: bool,
    pub remove_worktree: bool,
}

/// Moves a To do Task to `index` among the To do Tasks.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TaskReorder {
    pub task: TaskId,
    pub index: u32,
}

/// The archived Tasks, or the others.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TaskList {
    pub archived: bool,
}

/// `place: None` takes the Server's default (ADR 0068).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TaskStart {
    pub task: TaskId,
    pub place: Option<StartPlace>,
    pub agent: AgentKind,
    /// What a new worktree's declared setup does (ADR 0084).
    pub setup: WorktreeSetup,
    /// In a Chat, given the Task as its first message; asked only of a Server that names
    /// `ChatService`'s methods (ADR 0115).
    pub chat: bool,
}

/// Where a Start typed its Agent.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TaskStarted {
    pub workspace_id: WorkspaceId,
    pub tab_id: TabId,
    pub pane_id: PaneId,
}
