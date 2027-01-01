//! What a Client keeps of one connection (ADR 0039): the last validated Session, the
//! terminals, titles, bells and Agents in it, and the reliable Session stream that keeps
//! them current: the Bootstrap, the events after its cursor and the terminal frames. Only
//! the model writes what it holds; a Client reads it and acts on what each message changed.
//! Which Workspace a Client shows, and how, is its own.

mod events;
mod stream;

pub use events::AppliedEvent;
pub use stream::{EventOrder, NextEvent, UNKNOWN_MESSAGE_WINDOW, UNREADABLE};

use crate::frames::{ClientTerminal, apply_terminal_frame_batch};
use condr_core::group::NAMES_APART;
use condr_core::protocol::{
    ClientMessage, PaneTerminalFrame, RuntimeEpoch, ServerId, ServerSettings, SessionBootstrap,
    SessionId, TaskUpdate, TerminalFrameBatch, WorkspaceGitSnapshot,
};
use condr_core::{
    AgentDisplayState, AgentSnapshot, AgentState, ChatContent, PaneContent, PaneId, Session,
    SessionSnapshot, Tab, Task, TaskId, TerminalHyperlinkBudget, TerminalProgress,
    TerminalViewFrame, Workspace, WorkspaceId,
};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;
use stream::Subscription;

#[derive(Default)]
pub struct SessionModel {
    server_id: Option<ServerId>,
    runtime_epoch: Option<RuntimeEpoch>,
    session_id: Option<SessionId>,
    /// The last event applied; the Bootstrap's until one follows it.
    sequence: u64,
    /// The last validated structure; absent until the first Bootstrap.
    session: Option<Session>,
    /// The terminals this Client holds a view of: every Pane's, or only the watched ones'
    /// (ADR 0041).
    terminals: HashMap<PaneId, ClientTerminal>,
    /// Panes whose terminal exited, whether this Client holds their view or not.
    exited: HashSet<PaneId>,
    /// The Panes this Client asked frames for with `WatchTerminals`; `None` is every Pane.
    watched: Option<HashSet<PaneId>>,
    terminal_titles: HashMap<PaneId, String>,
    /// Each Pane's progress, from OSC 9;4 or an OSC 7501 percentage (ADR 0054).
    terminal_progress: HashMap<PaneId, TerminalProgress>,
    terminal_hyperlinks: HashMap<PaneId, TerminalHyperlinkBudget>,
    agents: HashMap<PaneId, AgentSnapshot>,
    /// Panes whose `Done` no Client has looked at yet, as the Server keeps them (ADR 0052).
    agent_unseen: HashSet<PaneId>,
    /// Panes that rang BEL while no Client had them focused.
    attention: HashSet<PaneId>,
    /// Panes whose shell runs a command, between its OSC 133 C and D (ADR 0088).
    running_commands: HashSet<PaneId>,
    workspace_git: HashMap<WorkspaceId, WorkspaceGitSnapshot>,
    zoomed_panes: HashSet<PaneId>,
    /// Server-owned preferences from the Bootstrap, kept current by events.
    settings: ServerSettings,
    /// The Device's To do and started Tasks, without descriptions (ADR 0068); `None` until
    /// a Bootstrap carries them, which only a Server that keeps Tasks sends to a Client
    /// that said `tasks`.
    tasks: Option<BTreeMap<TaskId, Task>>,
    /// The subscription that carries events past `sequence`.
    subscription: Subscription,
    /// The Session a Bootstrap was asked of and has not come yet: one is asked at a time.
    resync: Option<SessionId>,
    /// Set when replies may have been lost, to a subscription the Server dropped or to a
    /// reply this build could not read: the next Bootstrap is a recovery.
    recover_after_bootstrap: bool,
    /// When a message this build could not read last asked for a Bootstrap (ADR 0028).
    unknown_message_at: Option<Instant>,
}

/// What a Bootstrap changed beyond the model itself.
pub struct BootstrapChange {
    /// A different Server, runtime or Session: whatever a Client cached for the old one
    /// is stale, and its subscription with it.
    pub authority_changed: bool,
    /// The structure the Bootstrap replaced, for the Client to carry its view across.
    pub previous: Option<Session>,
    /// Replies to what was sent before it may be lost: a new authority, or a subscription
    /// the Server dropped. What waited on them waits no more.
    pub recovery: bool,
}

/// What an `AgentChanged` meant.
pub struct AgentChange {
    pub previous: Option<AgentSnapshot>,
    /// A new Agent process in the Pane: none before, another kind, or an `Unknown` that
    /// the Server publishes only for a new process.
    pub started: bool,
}

impl SessionModel {
    pub fn session(&self) -> Option<&Session> {
        self.session.as_ref()
    }

    pub fn server_id(&self) -> Option<ServerId> {
        self.server_id
    }

    pub fn runtime_epoch(&self) -> Option<RuntimeEpoch> {
        self.runtime_epoch
    }

    pub fn session_id(&self) -> Option<SessionId> {
        self.session_id
    }

    /// The cursor: the last Session event applied.
    pub fn sequence(&self) -> u64 {
        self.sequence
    }

    pub fn terminals(&self) -> &HashMap<PaneId, ClientTerminal> {
        &self.terminals
    }

    pub fn exited(&self) -> &HashSet<PaneId> {
        &self.exited
    }

    pub fn terminal_titles(&self) -> &HashMap<PaneId, String> {
        &self.terminal_titles
    }

    pub fn terminal_progress(&self) -> &HashMap<PaneId, TerminalProgress> {
        &self.terminal_progress
    }

    pub fn terminal_hyperlinks(&self) -> &HashMap<PaneId, TerminalHyperlinkBudget> {
        &self.terminal_hyperlinks
    }

    pub fn agents(&self) -> &HashMap<PaneId, AgentSnapshot> {
        &self.agents
    }

    pub fn agent_unseen(&self) -> &HashSet<PaneId> {
        &self.agent_unseen
    }

    pub fn attention(&self) -> &HashSet<PaneId> {
        &self.attention
    }

    pub fn running_commands(&self) -> &HashSet<PaneId> {
        &self.running_commands
    }

    pub fn workspace_git(&self) -> &HashMap<WorkspaceId, WorkspaceGitSnapshot> {
        &self.workspace_git
    }

    pub fn zoomed_panes(&self) -> &HashSet<PaneId> {
        &self.zoomed_panes
    }

    pub fn settings(&self) -> &ServerSettings {
        &self.settings
    }

    pub fn tasks(&self) -> Option<&BTreeMap<TaskId, Task>> {
        self.tasks.as_ref()
    }

    /// Replaces everything with the Server's authoritative state. Validates first, so an
    /// invalid Bootstrap leaves the model as it was.
    pub fn apply_bootstrap(
        &mut self,
        bootstrap: SessionBootstrap,
    ) -> Result<BootstrapChange, String> {
        let session = Session::restore(bootstrap.snapshot)
            .map_err(|error| format!("invalid Session snapshot: {error}"))?;
        let authority_changed = self.server_id != Some(bootstrap.server_id)
            || self.runtime_epoch != Some(bootstrap.runtime_epoch)
            || self.session_id != Some(bootstrap.session_id);
        self.server_id = Some(bootstrap.server_id);
        self.runtime_epoch = Some(bootstrap.runtime_epoch);
        self.session_id = Some(bootstrap.session_id);
        self.sequence = bootstrap.sequence;
        let previous = self.session.replace(session);
        // Server-authoritative, like the rest of the Bootstrap.
        self.attention = bootstrap
            .terminals
            .iter()
            .filter_map(|terminal| terminal.attention.then_some(terminal.pane_id))
            .collect();
        self.running_commands = bootstrap
            .terminals
            .iter()
            .filter_map(|terminal| terminal.command_running.then_some(terminal.pane_id))
            .collect();
        self.terminals.clear();
        self.exited.clear();
        self.terminal_titles.clear();
        self.terminal_progress.clear();
        self.terminal_hyperlinks.clear();
        for terminal in bootstrap.terminals {
            let pane_id = terminal.pane_id;
            if let Some(title) = terminal.title {
                self.terminal_titles.insert(pane_id, title);
            }
            if let Some(progress) = terminal.progress {
                self.terminal_progress.insert(pane_id, progress);
            }
            if terminal.exited {
                self.exited.insert(pane_id);
            }
            // A view for a Pane the set dropped while the Bootstrap was on its way is stale:
            // the Server keeps no baseline for it.
            if let Some(mut view) = terminal.view
                && self.watches(pane_id)
            {
                self.terminal_hyperlinks
                    .insert(pane_id, TerminalHyperlinkBudget::new(&mut view));
                self.terminals.insert(
                    pane_id,
                    ClientTerminal {
                        view: Arc::new(view),
                    },
                );
            }
        }
        self.take_chat_titles();
        self.agent_unseen = bootstrap
            .agents
            .iter()
            .filter(|agent| agent.unseen)
            .map(|agent| agent.pane_id)
            .collect();
        self.agents = bootstrap
            .agents
            .into_iter()
            .map(|agent| (agent.pane_id, agent.agent))
            .collect();
        self.workspace_git = bootstrap
            .workspace_git
            .into_iter()
            .map(|git| (git.workspace_id, git))
            .collect();
        self.zoomed_panes = bootstrap.zoomed_panes.into_iter().collect();
        self.settings = bootstrap.settings;
        self.tasks = bootstrap
            .tasks
            .map(|tasks| tasks.into_iter().map(|task| (task.id, task)).collect());
        // The Bootstrap asked for has come; another authority's events start afresh.
        self.resync = None;
        if authority_changed {
            self.subscription = Subscription::None;
        }
        let recovery = std::mem::take(&mut self.recover_after_bootstrap) || authority_changed;
        Ok(BootstrapChange {
            authority_changed,
            previous,
            recovery,
        })
    }

    /// Replaces the structure atomically while keeping live terminals, and returns the one
    /// it replaced. What belonged to a Pane or Workspace that is gone goes with it: the
    /// Server sends no event of its own for those.
    fn apply_layout(
        &mut self,
        snapshot: SessionSnapshot,
        zoomed_panes: Vec<PaneId>,
    ) -> Result<Option<Session>, String> {
        let session = Session::restore(snapshot)
            .map_err(|error| format!("invalid Session snapshot: {error}"))?;
        let live: HashSet<PaneId> = session
            .workspaces()
            .iter()
            .flat_map(|workspace| workspace.tabs())
            .flat_map(|tab| tab.panes())
            .map(|pane| pane.id())
            .collect();
        let live_workspaces: HashSet<WorkspaceId> = session
            .workspaces()
            .iter()
            .map(|workspace| workspace.id())
            .collect();
        let previous = self.session.replace(session);
        self.zoomed_panes = zoomed_panes.into_iter().collect();
        self.terminals.retain(|pane_id, _| live.contains(pane_id));
        self.exited.retain(|pane_id| live.contains(pane_id));
        self.terminal_hyperlinks
            .retain(|pane_id, _| live.contains(pane_id));
        self.terminal_titles
            .retain(|pane_id, _| live.contains(pane_id));
        self.terminal_progress
            .retain(|pane_id, _| live.contains(pane_id));
        self.agents.retain(|pane_id, _| live.contains(pane_id));
        self.agent_unseen.retain(|pane_id| live.contains(pane_id));
        self.attention.retain(|pane_id| live.contains(pane_id));
        self.running_commands
            .retain(|pane_id| live.contains(pane_id));
        self.workspace_git
            .retain(|workspace_id, _| live_workspaces.contains(workspace_id));
        self.take_chat_titles();
        Ok(previous)
    }

    /// Limits this Client's terminals to `panes`, the set it sends in `WatchTerminals`
    /// (ADR 0041). A Pane that leaves the set loses its view, since the Server drops its
    /// baseline; one that joins has none until its full frame arrives.
    pub fn watch_terminals(&mut self, panes: HashSet<PaneId>) {
        self.terminals.retain(|pane_id, _| panes.contains(pane_id));
        self.terminal_hyperlinks
            .retain(|pane_id, _| panes.contains(pane_id));
        self.watched = Some(panes);
    }

    /// The set `watch_terminals` last took; `None` is every Pane.
    pub fn watched(&self) -> Option<&HashSet<PaneId>> {
        self.watched.as_ref()
    }

    /// Whether this Client wants `pane_id`'s frames.
    pub fn watches(&self, pane_id: PaneId) -> bool {
        self.watched
            .as_ref()
            .is_none_or(|watched| watched.contains(&pane_id))
    }

    /// Applies one batch of terminal frames, every Pane or none, and returns the Panes it
    /// changed; a batch for another Session changes nothing. `None` when the batch could
    /// not apply, as [`crate::frames`] explains: a Bootstrap was asked for through `send`.
    pub fn apply_terminal_frames(
        &mut self,
        batch: TerminalFrameBatch,
        send: impl FnMut(ClientMessage) -> bool,
    ) -> Option<Vec<PaneId>> {
        if !self.names(batch.server_id, batch.session_id) {
            return Some(Vec::new());
        }
        let applied = self.apply_frames(batch.panes).ok();
        if applied.is_none() {
            self.request_snapshot(send);
        }
        applied
    }

    /// With a watched set, frames for other Panes are old ones still on the wire, and so is
    /// a delta for a watched Pane whose full frame has not arrived: both are ignored, not a
    /// gap.
    fn apply_frames(&mut self, mut panes: Vec<PaneTerminalFrame>) -> Result<Vec<PaneId>, ()> {
        if self.watched.is_some() {
            panes.retain(|pane| {
                self.watches(pane.pane_id)
                    && (self.terminals.contains_key(&pane.pane_id)
                        || matches!(pane.frame, TerminalViewFrame::Full(_)))
            });
        }
        apply_terminal_frame_batch(&mut self.terminals, &mut self.terminal_hyperlinks, panes)
    }

    /// Records a `TerminalProgressChanged` (ADR 0054).
    fn apply_progress(&mut self, pane_id: PaneId, progress: Option<TerminalProgress>) {
        match progress {
            Some(progress) => self.terminal_progress.insert(pane_id, progress),
            None => self.terminal_progress.remove(&pane_id),
        };
    }

    /// Records a `CommandRunningChanged` (ADR 0088).
    fn apply_command_running(&mut self, pane_id: PaneId, running: bool) {
        if running {
            self.running_commands.insert(pane_id);
        } else {
            self.running_commands.remove(&pane_id);
        }
    }

    /// Reads the Chats' titles from the Session, which has them where a terminal has a record.
    fn take_chat_titles(&mut self) {
        let workspaces = self.session.iter().flat_map(Session::workspaces);
        let panes = workspaces.flat_map(|workspace| workspace.tabs().iter().flat_map(Tab::panes));
        for (pane, chat) in panes.filter_map(|pane| Some((pane.id(), pane.chat()?))) {
            match &chat.title {
                Some(title) => self.terminal_titles.insert(pane, title.clone()),
                None => self.terminal_titles.remove(&pane),
            };
        }
    }

    /// A Chat's title comes as a terminal's does, and the Session names it too (ADR 0115).
    fn apply_chat_title(&mut self, pane_id: PaneId, title: Option<String>) {
        let Some(session) = &mut self.session else {
            return;
        };
        let chat = session.pane(pane_id).and_then(|pane| pane.chat());
        if let Some(chat) = chat.cloned() {
            session.set_pane_content(pane_id, PaneContent::Chat(ChatContent { title, ..chat }));
        }
    }

    /// Applies an `AgentChanged`.
    fn apply_agent(&mut self, pane_id: PaneId, agent: Option<AgentSnapshot>) -> AgentChange {
        let Some(agent) = agent else {
            return AgentChange {
                previous: self.agents.remove(&pane_id),
                started: false,
            };
        };
        let previous = self.agents.insert(pane_id, agent.clone());
        // A new process arrives after a `Cleared` or as another kind. Unknown alone is
        // not one: an agent that cleared its record, or lost it to a shell prompt or a
        // reset, is the same process (ADR 0044).
        let started = previous
            .as_ref()
            .is_none_or(|previous| previous.kind != agent.kind);
        AgentChange { previous, started }
    }

    /// Applies a changed Task, as an `AppliedEvent` with the one it replaced: an archived
    /// Task leaves, as the Bootstrap leaves it out.
    fn changed_task(&mut self, task: Task) -> AppliedEvent {
        let Some(tasks) = &mut self.tasks else {
            return AppliedEvent::Task {
                task,
                previous: None,
            };
        };
        let previous = if task.archived {
            tasks.remove(&task.id)
        } else {
            tasks.insert(task.id, task.clone())
        };
        AppliedEvent::Task {
            task,
            previous: previous.map(Box::new),
        }
    }

    /// Applies one update of the Tasks watch (ADR 0068), as the events it stands for: a
    /// reset reads as each Task it changed and each it removed.
    pub fn apply_task_update(&mut self, update: TaskUpdate) -> Vec<AppliedEvent> {
        match update {
            TaskUpdate::Changed(task) => vec![self.changed_task(*task)],
            TaskUpdate::Removed(task) => {
                self.remove_task(task);
                vec![AppliedEvent::TaskRemoved { task }]
            }
            TaskUpdate::Reset(tasks) => {
                let mut known = self.tasks.take().unwrap_or_default();
                let mut applied = Vec::new();
                let mut next = BTreeMap::new();
                for task in tasks {
                    let previous = known.remove(&task.id);
                    if previous.as_ref() != Some(&task) {
                        applied.push(AppliedEvent::Task {
                            task: task.clone(),
                            previous: previous.map(Box::new),
                        });
                    }
                    next.insert(task.id, task);
                }
                applied.extend(
                    known
                        .into_keys()
                        .map(|task| AppliedEvent::TaskRemoved { task }),
                );
                self.tasks = Some(next);
                applied
            }
        }
    }

    /// Applies a `TaskRemoved`.
    fn remove_task(&mut self, task: TaskId) {
        if let Some(tasks) = &mut self.tasks {
            tasks.remove(&task);
        }
    }

    /// The Task that holds `workspace_id` (ADR 0068).
    pub fn workspace_task(&self, workspace_id: WorkspaceId) -> Option<&Task> {
        self.tasks
            .as_ref()?
            .values()
            .find(|task| task.workspace == Some(workspace_id))
    }

    /// Applies an `AgentUnseenChanged` and reports whether it changed anything. The Pane
    /// `in_front` of the person is looked at, whoever reported focus last (ADR 0052).
    fn apply_agent_unseen(&mut self, pane_id: PaneId, unseen: bool, in_front: bool) -> bool {
        if unseen && !in_front {
            self.agent_unseen.insert(pane_id)
        } else {
            self.agent_unseen.remove(&pane_id)
        }
    }

    /// The person looked at the Pane: its Done goes here at once, ahead of the Server's
    /// answer to the focus this Client reports.
    pub fn mark_seen(&mut self, pane_id: PaneId) {
        self.agent_unseen.remove(&pane_id);
    }

    /// The person looked at the Pane: its bell mark goes, ahead of the Server's answer.
    /// Says whether it had one.
    pub fn clear_attention(&mut self, pane_id: PaneId) -> bool {
        self.attention.remove(&pane_id)
    }

    /// How the Pane's Agent shows: its state, or Idle for a Done someone looked at.
    pub fn agent_display_state(&self, pane_id: PaneId) -> Option<AgentDisplayState> {
        let agent = self.agents.get(&pane_id)?;
        Some(AgentDisplayState::of(
            agent.state,
            self.agent_unseen.contains(&pane_id),
        ))
    }

    /// What the person calls the Pane, `None` for the one that goes by its title (ADR 0118).
    pub fn pane_name(&self, pane_id: PaneId) -> Option<&str> {
        self.session.as_ref()?.pane(pane_id)?.name()
    }

    /// What the person calls the Pane, else the Team of its group chat (ADR 0120), else the
    /// title its program set.
    pub fn given_title(&self, pane_id: PaneId) -> Option<String> {
        self.pane_name(pane_id)
            .or_else(|| self.team(pane_id))
            .map(str::to_owned)
            .or_else(|| self.terminal_titles.get(&pane_id).cloned())
    }

    /// The Team at work in the Pane's group chat, `None` for a Pane that holds none.
    pub fn team(&self, pane_id: PaneId) -> Option<&str> {
        let group = self.session.as_ref()?.pane(pane_id)?.group()?;
        Some(&group.team)
    }

    /// Who works in the group chat in `pane_id` (ADR 0120); nobody in any other Pane.
    pub fn members_at_work(&self, pane_id: PaneId) -> Vec<String> {
        let agent = self.agents.get(&pane_id);
        let works = agent.filter(|agent| agent.state == AgentState::Working);
        let names = works.and_then(|agent| agent.detail.as_deref());
        let names = names.filter(|_| self.team(pane_id).is_some());
        let names = names.into_iter().flat_map(|names| names.split(NAMES_APART));
        names.map(str::to_owned).collect()
    }

    /// What a Pane is called: its given title, else its Agent's name.
    pub fn pane_title(&self, pane_id: PaneId) -> Option<String> {
        self.given_title(pane_id).or_else(|| {
            self.agents
                .get(&pane_id)
                .map(|agent| agent.kind.label().to_owned())
        })
    }

    /// Whether a Pane holds a Chat with no message yet, which can close without asking
    /// (ADR 0115), one that waits for its folder to be trusted too: a message that is queued
    /// gives it a title.
    pub fn chat_is_empty(&self, pane_id: PaneId) -> bool {
        let pane = self.session.as_ref().and_then(|s| s.pane(pane_id));
        let unnamed = pane
            .and_then(|pane| pane.chat())
            .is_some_and(|chat| chat.session_id.is_none() && chat.title.is_none());
        unnamed
            && self.agents.get(&pane_id).is_none_or(|agent| {
                agent.session_id.is_none() && agent.state != AgentState::Working
            })
    }

    /// The "Needs you" entries of this connection (ADR 0024, ADR 0044): every Agent that
    /// needs the person, Blocked on an answer or halted on an Error, with the Workspace
    /// it runs in, in Session order.
    pub fn agents_needing_you(&self) -> Vec<(&Workspace, PaneId, &AgentSnapshot)> {
        let Some(session) = &self.session else {
            return Vec::new();
        };
        session
            .workspaces()
            .iter()
            .flat_map(|workspace| {
                workspace
                    .tabs()
                    .iter()
                    .flat_map(|tab| tab.panes())
                    .map(move |pane| (workspace, pane.id()))
            })
            .filter_map(|(workspace, pane_id)| {
                let agent = self.agents.get(&pane_id).filter(|agent| {
                    matches!(agent.state, AgentState::Blocked | AgentState::Error)
                })?;
                Some((workspace, pane_id, agent))
            })
            .collect()
    }
}

#[cfg(test)]
mod tests;
