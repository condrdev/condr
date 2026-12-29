//! `AgentService`'s requests (ADR 0104): the Agents in Panes, the Agent CLIs on the
//! Server's PATH, their hooks, and the Condr Skill. The two lists name nothing.

use crate::agent_hooks::HooksAction;
use crate::agent_skill::SkillAction;
use crate::{AgentKind, AgentState, PaneId};

/// Types a named Agent into the idle shell in `pane_id`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AgentStart {
    pub name: String,
    pub kind: AgentKind,
    pub pane_id: PaneId,
    pub args: Vec<String>,
    pub timeout_ms: u64,
    /// A past conversation to go on with, in its own folder; asked only of a Server that
    /// names `ChatService`'s methods (ADR 0115).
    pub conversation: Option<String>,
    /// Go on with it in the Pane's directory, whatever its own folder is.
    pub here: bool,
}

/// Submits `text` to the Agent `target` names, by name or Pane id.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AgentPrompt {
    pub target: String,
    pub text: String,
    /// The states to wait for; `None` answers once the prompt is submitted.
    pub until: Option<Vec<AgentState>>,
    pub timeout_ms: u64,
}

/// Waits for the Agent `target` names, by name or Pane id, to reach one of `until`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AgentWait {
    pub target: String,
    pub until: Vec<AgentState>,
    pub timeout_ms: u64,
}

/// Installs, removes or reports an agent's status hooks on the Server's machine, where the
/// agents run and their configuration lives.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AgentHooks {
    pub agent: AgentKind,
    pub action: HooksAction,
}

/// Installs, removes or reports the Condr Skill on the Server's machine, where the agents
/// run and read their skills (ADR 0105).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AgentSkill {
    pub action: SkillAction,
}

/// Marks a finished Agent unread, or read again. The connection that marked it reads it only
/// by saying so, since it may have the Pane in front of it (ADR 0118).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AgentUnread {
    pub pane_id: PaneId,
    pub unread: bool,
}
