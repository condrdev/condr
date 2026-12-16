//! What each Session event does to the model, and what it tells a Client beyond that.

use super::stream::NextEvent;
use super::{AgentChange, SessionModel};
use condr_core::protocol::{ClientMessage, SessionEvent, WorkspaceGitSnapshot};
use condr_core::{AgentSnapshot, PaneId, Session, TabId, Task, TaskId, WorkspaceId};

/// One Session event, applied: what a Client acts on, with what the model held before
/// where a Client compares.
pub enum AppliedEvent {
    /// The structure changed; the one it replaced, for the Client to carry its view across.
    Layout {
        previous: Option<Session>,
    },
    Agent {
        pane_id: PaneId,
        agent: Option<AgentSnapshot>,
        change: AgentChange,
    },
    Exited {
        pane_id: PaneId,
    },
    Title {
        pane_id: PaneId,
    },
    Progress {
        pane_id: PaneId,
    },
    CommandRunning {
        pane_id: PaneId,
        running: bool,
    },
    /// Whether the Pane's bell mark changed.
    Attention {
        pane_id: PaneId,
        changed: bool,
    },
    /// Whether the Pane's unseen Done changed.
    Unseen {
        pane_id: PaneId,
        changed: bool,
    },
    Git {
        workspace_id: WorkspaceId,
        previous: Option<WorkspaceGitSnapshot>,
    },
    Settings,
    Task {
        task: Task,
        previous: Option<Box<Task>>,
    },
    TaskRemoved {
        task: TaskId,
    },
    // Events the model keeps nothing of.
    Activated {
        workspace_id: WorkspaceId,
        tab_id: Option<TabId>,
    },
    FilesChanged {
        workspace_id: WorkspaceId,
    },
    Notification {
        pane_id: PaneId,
        title: Option<String>,
        body: String,
    },
    CommandFinished {
        pane_id: PaneId,
        exit_code: Option<i32>,
        duration_secs: u64,
    },
    Omitted,
}

impl SessionModel {
    /// Applies the event after the cursor and moves the cursor onto it. `in_front` is the
    /// Pane in front of the person on this Client, which takes no bell mark and whose Done
    /// is seen. An invalid structure is an error that leaves the cursor before it.
    pub fn apply_event(
        &mut self,
        next: NextEvent,
        in_front: Option<PaneId>,
        send: impl FnMut(ClientMessage) -> bool,
    ) -> Result<AppliedEvent, String> {
        let NextEvent { sequence, event } = next;
        let applied = match *event {
            SessionEvent::LayoutChanged {
                snapshot,
                zoomed_panes,
            } => AppliedEvent::Layout {
                previous: self.apply_layout(snapshot, zoomed_panes)?,
            },
            SessionEvent::AgentChanged { pane_id, agent } => AppliedEvent::Agent {
                pane_id,
                change: self.apply_agent(pane_id, agent.clone()),
                agent,
            },
            SessionEvent::TerminalExited { pane_id } => {
                // A Client that holds every Pane's view and has none of this one missed it.
                if self.watched.is_none() && !self.terminals.contains_key(&pane_id) {
                    self.request_snapshot(send);
                } else {
                    self.exited.insert(pane_id);
                }
                AppliedEvent::Exited { pane_id }
            }
            SessionEvent::TerminalTitleChanged { pane_id, title } => {
                match title {
                    Some(title) => self.terminal_titles.insert(pane_id, title),
                    None => self.terminal_titles.remove(&pane_id),
                };
                AppliedEvent::Title { pane_id }
            }
            SessionEvent::TerminalProgressChanged { pane_id, progress } => {
                self.apply_progress(pane_id, progress);
                AppliedEvent::Progress { pane_id }
            }
            SessionEvent::CommandRunningChanged { pane_id, running } => {
                self.apply_command_running(pane_id, running);
                AppliedEvent::CommandRunning { pane_id, running }
            }
            SessionEvent::TerminalAttentionChanged { pane_id, attention } => {
                AppliedEvent::Attention {
                    pane_id,
                    changed: if attention {
                        in_front != Some(pane_id) && self.attention.insert(pane_id)
                    } else {
                        self.attention.remove(&pane_id)
                    },
                }
            }
            SessionEvent::AgentUnseenChanged { pane_id, unseen } => AppliedEvent::Unseen {
                pane_id,
                changed: self.apply_agent_unseen(pane_id, unseen, in_front == Some(pane_id)),
            },
            SessionEvent::WorkspaceGitChanged { workspace_id, git } => AppliedEvent::Git {
                workspace_id,
                previous: match git {
                    Some(git) => self.workspace_git.insert(workspace_id, git),
                    None => self.workspace_git.remove(&workspace_id),
                },
            },
            SessionEvent::ServerSettingsChanged { settings } => {
                self.settings = settings;
                AppliedEvent::Settings
            }
            SessionEvent::TaskChanged(task) => {
                let previous = self
                    .tasks
                    .as_ref()
                    .and_then(|tasks| tasks.get(&task.id))
                    .cloned()
                    .map(Box::new);
                self.apply_task(task.clone());
                AppliedEvent::Task { task, previous }
            }
            SessionEvent::TaskRemoved { task } => {
                self.remove_task(task);
                AppliedEvent::TaskRemoved { task }
            }
            SessionEvent::Activated {
                workspace_id,
                tab_id,
            } => AppliedEvent::Activated {
                workspace_id,
                tab_id,
            },
            SessionEvent::WorkspaceFilesChanged { workspace_id } => {
                AppliedEvent::FilesChanged { workspace_id }
            }
            SessionEvent::TerminalNotification {
                pane_id,
                title,
                body,
            } => AppliedEvent::Notification {
                pane_id,
                title,
                body,
            },
            SessionEvent::CommandFinished {
                pane_id,
                exit_code,
                duration_secs,
            } => AppliedEvent::CommandFinished {
                pane_id,
                exit_code,
                duration_secs,
            },
            SessionEvent::Omitted => AppliedEvent::Omitted,
        };
        self.sequence = sequence;
        Ok(applied)
    }
}
