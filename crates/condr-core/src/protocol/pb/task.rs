//! Tasks on the wire (ADR 0068), `TaskService`'s messages (ADR 0104).

use super::session::command_agent_kind;
use super::*;
use crate::protocol::calls::{self as domain, CallPayload};
use crate::protocol::{Failure, TaskReply, TaskRequest};
use crate::{
    LastPlace, MAX_TASK_DESCRIPTION_BYTES, PaneId, StartPlace, TabId, Task, TaskId, WorkspaceId,
};

/// A Task's id on the wire: its UUID's 16 bytes.
pub(super) fn task_id_bytes(id: &TaskId) -> Vec<u8> {
    id.as_bytes().to_vec()
}

pub(super) fn decode_task_id(bytes: Vec<u8>) -> WireResult<TaskId> {
    <[u8; 16]>::try_from(bytes.as_slice())
        .map(TaskId::from_bytes)
        .map_err(|_| malformed("a Task id is not 16 bytes"))
}

pub(super) fn encode_task(task: &Task) -> Result<super::Task, String> {
    Ok(super::Task {
        id: task_id_bytes(&task.id),
        title: task.title.clone(),
        description: task.description.clone(),
        repository: optional_path_text(task.repository.as_ref())?,
        order: task.order,
        archived: task.archived,
        workspace: task.workspace.map(WorkspaceId::as_u64),
        made_workspace: task.made_workspace,
        starting: task.starting,
        last: task
            .last
            .as_ref()
            .map(|last| {
                Ok::<_, String>(TaskPlace {
                    path: path_text(&last.path)?,
                    branch: last.branch.clone(),
                    base_branch: last.base_branch.clone(),
                    managed: last.managed,
                    repository: optional_path_text(last.repository.as_ref())?,
                })
            })
            .transpose()?,
    })
}

pub(super) fn decode_task(task: super::Task) -> WireResult<Task> {
    if task
        .description
        .as_ref()
        .is_some_and(|description| description.len() > MAX_TASK_DESCRIPTION_BYTES)
    {
        return Err(malformed("a Task description exceeds 64 KiB"));
    }
    Ok(Task {
        id: decode_task_id(task.id)?,
        title: task.title,
        description: task.description,
        repository: task.repository.map(PathBuf::from),
        order: task.order,
        archived: task.archived,
        workspace: task.workspace.map(WorkspaceId::from_u64),
        made_workspace: task.made_workspace,
        starting: task.starting,
        last: task.last.map(|last| LastPlace {
            path: PathBuf::from(last.path),
            branch: last.branch,
            base_branch: last.base_branch,
            managed: last.managed,
            repository: last.repository.map(PathBuf::from),
        }),
    })
}

pub(super) fn encode_tasks(tasks: &[Task]) -> Result<Tasks, String> {
    Ok(Tasks {
        tasks: tasks.iter().map(encode_task).collect::<Result<_, _>>()?,
    })
}

pub(super) fn decode_tasks(tasks: Tasks) -> WireResult<Vec<Task>> {
    tasks.tasks.into_iter().map(decode_task).collect()
}

/// The flat `TaskCommand` a 0.3.3 peer sends for a `TaskService` Call, compat(0.3.3):
/// each member is the method's own request message, but a bare id for those that name
/// only their Task.
impl TryFrom<&TaskRequest> for super::TaskCommand {
    type Error = String;

    fn try_from(request: &TaskRequest) -> Result<Self, String> {
        use task_command::Command;
        Ok(Self {
            command: Some(match request {
                TaskRequest::CreateTask(create) => Command::Create(create.to_wire()?),
                TaskRequest::EditTask(edit) => Command::Edit(edit.to_wire()?),
                TaskRequest::DeleteTask(id) => Command::Delete(task_id_bytes(id)),
                TaskRequest::ArchiveTask(archive) => Command::Archive(archive.to_wire()?),
                TaskRequest::RestoreTask(id) => Command::Restore(task_id_bytes(id)),
                TaskRequest::ReorderTask(reorder) => Command::Reorder(reorder.to_wire()?),
                TaskRequest::GetTask(id) => Command::Get(task_id_bytes(id)),
                TaskRequest::ListTasks(list) => Command::List(list.to_wire()?),
                TaskRequest::StartTask(start) => Command::Start(start.to_wire()?),
                TaskRequest::WatchTasks(()) => {
                    return Err("a Tasks watch has no flat `Task` member".into());
                }
            }),
        })
    }
}

impl TryFrom<super::TaskCommand> for TaskRequest {
    type Error = WireError;

    fn try_from(command: super::TaskCommand) -> WireResult<Self> {
        use task_command::Command;
        Ok(match member(command.command)? {
            Command::Create(create) => Self::CreateTask(CallPayload::from_wire(create)?),
            Command::Edit(edit) => Self::EditTask(CallPayload::from_wire(edit)?),
            Command::Delete(id) => Self::DeleteTask(decode_task_id(id)?),
            Command::Archive(archive) => Self::ArchiveTask(CallPayload::from_wire(archive)?),
            Command::Restore(id) => Self::RestoreTask(decode_task_id(id)?),
            Command::Reorder(reorder) => Self::ReorderTask(CallPayload::from_wire(reorder)?),
            Command::Get(id) => Self::GetTask(decode_task_id(id)?),
            Command::List(list) => Self::ListTasks(CallPayload::from_wire(list)?),
            Command::Start(start) => Self::StartTask(CallPayload::from_wire(start)?),
        })
    }
}

pub(super) fn encode_task_reply(
    request_id: u64,
    result: &Result<TaskReply, Failure>,
) -> Result<super::TaskReply, String> {
    use task_reply::Result as Wire;
    use task_response::Response;
    Ok(super::TaskReply {
        request_id,
        result: Some(match result {
            Ok(response) => Wire::Ok(super::TaskResponse {
                response: Some(match response {
                    TaskReply::Task(task) => Response::Task(encode_task(task)?),
                    TaskReply::Tasks(tasks) => Response::Tasks(encode_tasks(tasks)?),
                    TaskReply::Started(started) => Response::Started(started.to_wire()?),
                    TaskReply::Done => Response::Done(Empty {}),
                }),
            }),
            Err(failure) => Wire::Err(super::TaskError {
                code: failure.kind.clone(),
                message: failure.message.clone(),
                step: failure.details.get("step").cloned(),
            }),
        }),
    })
}

pub(super) fn decode_task_reply(reply: super::TaskReply) -> WireResult<Result<TaskReply, Failure>> {
    use task_reply::Result as Wire;
    use task_response::Response;
    Ok(match member(reply.result)? {
        Wire::Ok(response) => Ok(match member(response.response)? {
            Response::Task(task) => TaskReply::Task(decode_task(task)?),
            Response::Tasks(tasks) => TaskReply::Tasks(decode_tasks(tasks)?),
            Response::Started(started) => TaskReply::Started(CallPayload::from_wire(started)?),
            Response::Done(_) => TaskReply::Done,
        }),
        Wire::Err(error) => Err(match error.step {
            Some(step) => Failure::new(&error.code, error.message).with_detail("step", step),
            None => Failure::new(&error.code, error.message),
        }),
    })
}

// `TaskService`'s messages (ADR 0104).

impl CallPayload for domain::TaskCreate {
    type Wire = TaskCreate;

    fn to_wire(&self) -> Result<TaskCreate, String> {
        Ok(TaskCreate {
            title: self.title.clone(),
            description: self.description.clone(),
            repository: optional_path_text(self.repository.as_ref())?,
        })
    }

    fn from_wire(wire: TaskCreate) -> WireResult<Self> {
        Ok(Self {
            title: wire.title,
            description: wire.description,
            repository: wire.repository.map(PathBuf::from),
        })
    }
}

impl CallPayload for domain::TaskEdit {
    type Wire = TaskEdit;

    fn to_wire(&self) -> Result<TaskEdit, String> {
        Ok(TaskEdit {
            task: task_id_bytes(&self.task),
            title: self.title.clone(),
            description: self.description.clone(),
            repository: self
                .repository
                .as_ref()
                .map(|path| {
                    Ok::<_, String>(TaskRepository {
                        path: optional_path_text(path.as_ref())?,
                    })
                })
                .transpose()?,
        })
    }

    fn from_wire(wire: TaskEdit) -> WireResult<Self> {
        Ok(Self {
            task: decode_task_id(wire.task)?,
            title: wire.title,
            description: wire.description,
            repository: wire
                .repository
                .map(|repository| repository.path.map(PathBuf::from)),
        })
    }
}

impl CallPayload for TaskId {
    type Wire = super::TaskId;

    fn to_wire(&self) -> Result<super::TaskId, String> {
        Ok(super::TaskId {
            id: task_id_bytes(self),
        })
    }

    fn from_wire(wire: super::TaskId) -> WireResult<Self> {
        decode_task_id(wire.id)
    }
}

impl CallPayload for domain::TaskArchive {
    type Wire = TaskArchive;

    fn to_wire(&self) -> Result<TaskArchive, String> {
        Ok(TaskArchive {
            task: task_id_bytes(&self.task),
            close_workspace: self.close_workspace,
            remove_worktree: self.remove_worktree,
        })
    }

    fn from_wire(wire: TaskArchive) -> WireResult<Self> {
        Ok(Self {
            task: decode_task_id(wire.task)?,
            close_workspace: wire.close_workspace,
            remove_worktree: wire.remove_worktree,
        })
    }
}

impl CallPayload for domain::TaskReorder {
    type Wire = TaskReorder;

    fn to_wire(&self) -> Result<TaskReorder, String> {
        Ok(TaskReorder {
            task: task_id_bytes(&self.task),
            index: self.index,
        })
    }

    fn from_wire(wire: TaskReorder) -> WireResult<Self> {
        Ok(Self {
            task: decode_task_id(wire.task)?,
            index: wire.index,
        })
    }
}

impl CallPayload for domain::TaskList {
    type Wire = TaskList;

    fn to_wire(&self) -> Result<TaskList, String> {
        Ok(TaskList {
            archived: self.archived,
        })
    }

    fn from_wire(wire: TaskList) -> WireResult<Self> {
        Ok(Self {
            archived: wire.archived,
        })
    }
}

impl CallPayload for domain::TaskStart {
    type Wire = TaskStart;

    fn to_wire(&self) -> Result<TaskStart, String> {
        let (setup, setup_command) = super::worktree::encode_worktree_setup(&self.setup);
        Ok(TaskStart {
            task: task_id_bytes(&self.task),
            place: self
                .place
                .as_ref()
                .map(|place| -> Result<_, String> {
                    use start_place::Place;
                    Ok(super::StartPlace {
                        place: Some(match place {
                            StartPlace::Continue => Place::Continue(Empty {}),
                            StartPlace::Workspace(workspace) => {
                                Place::Workspace(workspace.as_u64())
                            }
                            StartPlace::NewWorktree {
                                branch,
                                start,
                                folder,
                                copy_include,
                            } => Place::NewWorktree(NewWorktree {
                                branch: branch.clone(),
                                start: start.clone(),
                                folder: folder
                                    .as_ref()
                                    .map(super::worktree::encode_worktree_folder)
                                    .transpose()?,
                                skip_include: !copy_include,
                            }),
                        }),
                    })
                })
                .transpose()?,
            agent: super::AgentKind::from(self.agent) as i32,
            setup,
            setup_command,
            chat: self.chat,
        })
    }

    fn from_wire(wire: TaskStart) -> WireResult<Self> {
        Ok(Self {
            task: decode_task_id(wire.task)?,
            place: wire
                .place
                .map(|place| {
                    use start_place::Place;
                    Ok::<_, WireError>(match member(place.place)? {
                        Place::Continue(_) => StartPlace::Continue,
                        Place::Workspace(id) => StartPlace::Workspace(WorkspaceId::from_u64(id)),
                        Place::NewWorktree(worktree) => StartPlace::NewWorktree {
                            branch: worktree.branch,
                            start: worktree.start,
                            folder: worktree.folder.map(super::worktree::decode_worktree_folder),
                            copy_include: !worktree.skip_include,
                        },
                    })
                })
                .transpose()?,
            agent: command_agent_kind(wire.agent)?,
            setup: super::worktree::decode_worktree_setup(wire.setup, wire.setup_command),
            chat: wire.chat,
        })
    }
}

impl CallPayload for Task {
    type Wire = super::Task;

    fn to_wire(&self) -> Result<super::Task, String> {
        encode_task(self)
    }

    fn from_wire(wire: super::Task) -> WireResult<Self> {
        decode_task(wire)
    }
}

impl CallPayload for Vec<Task> {
    type Wire = Tasks;

    fn to_wire(&self) -> Result<Tasks, String> {
        encode_tasks(self)
    }

    fn from_wire(wire: Tasks) -> WireResult<Self> {
        decode_tasks(wire)
    }
}

impl CallPayload for domain::TaskUpdate {
    type Wire = TaskUpdate;

    fn to_wire(&self) -> Result<TaskUpdate, String> {
        use task_update::Update;
        Ok(TaskUpdate {
            update: Some(match self {
                Self::Reset(tasks) => Update::Reset(encode_tasks(tasks)?),
                Self::Changed(task) => Update::Changed(encode_task(task)?),
                Self::Removed(id) => Update::Removed(task_id_bytes(id)),
            }),
        })
    }

    fn from_wire(wire: TaskUpdate) -> WireResult<Self> {
        use task_update::Update;
        Ok(match member(wire.update)? {
            Update::Reset(tasks) => Self::Reset(decode_tasks(tasks)?),
            Update::Changed(task) => Self::Changed(Box::new(decode_task(task)?)),
            Update::Removed(id) => Self::Removed(decode_task_id(id)?),
        })
    }
}

impl CallPayload for domain::TaskStarted {
    type Wire = TaskStarted;

    fn to_wire(&self) -> Result<TaskStarted, String> {
        Ok(TaskStarted {
            workspace_id: self.workspace_id.as_u64(),
            tab_id: self.tab_id.as_u64(),
            pane_id: self.pane_id.as_u64(),
        })
    }

    fn from_wire(wire: TaskStarted) -> WireResult<Self> {
        Ok(Self {
            workspace_id: WorkspaceId::from_u64(wire.workspace_id),
            tab_id: TabId::from_u64(wire.tab_id),
            pane_id: PaneId::from_u64(wire.pane_id),
        })
    }
}
