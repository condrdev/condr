//! `AgentService`'s requests (ADR 0104): the Agents in Panes, the Agent CLIs on the
//! Server's PATH, and their hooks. The two lists name nothing.

use crate::agent_hooks::HooksAction;
use crate::{AgentKind, AgentState, PaneId};

/// Types a named Agent into the idle shell in `pane_id`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AgentStart {
    pub name: String,
    pub kind: AgentKind,
    pub pane_id: PaneId,
    pub args: Vec<String>,
    pub timeout_ms: u64,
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
