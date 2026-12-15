//! What a Device says about its Agent CLIs: how each one's status hooks stand on its
//! machine, for Settings and a Task's Start, and which Agents are on its PATH (ADR 0068).
//! `AgentResult` carries no request id, so `DeviceAgents` pairs each answer with the
//! request asked first; the `impl Condr` below is the glue for what needs GPUI.

use super::outbox::Outbox;
use super::{Condr, ConnectionKey};
use condr_core::agent_discovery::AgentInstallation;
use condr_core::agent_hooks::{HooksAction, HooksReport};
use condr_core::protocol::{AgentCommand, AgentError, AgentResponse, ClientMessage};
use condr_core::{AgentKind, AgentSnapshot, PaneId};
use gpui_kit::Context;
use std::collections::VecDeque;

/// An Agent request still owed an `AgentResult`; the Server answers these in the order
/// asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum AgentRequest {
    Hooks,
    Available,
    /// Install from the Start half, whose failure is a toast there (ADR 0020).
    InstallHooks,
}

#[derive(Default)]
pub(in crate::app) struct DeviceAgents {
    /// The requests still owed an answer, oldest first.
    pub(in crate::app) pending: VecDeque<AgentRequest>,
    /// The Agents on the Device's PATH that can start a Task, in `AgentKind::ALL`'s
    /// order; `None` until asked.
    pub(in crate::app) available: Option<Vec<AgentKind>>,
    /// The state of each agent's status hooks on the Device's machine, as last reported.
    pub(in crate::app) hooks: Vec<HooksReport>,
    /// Why the last hooks request failed, until the next report.
    pub(in crate::app) hooks_error: Option<String>,
}

/// What an `AgentResult` means beyond the state `DeviceAgents` keeps.
#[derive(Debug, PartialEq)]
pub(in crate::app) enum AgentAnswer {
    /// Nothing shown changed.
    Unchanged,
    /// Hooks or the Agents on PATH changed; Settings and the forms show them.
    Changed,
    /// The Agents on PATH could not be listed: the toast says why.
    AvailableFailed(String),
    /// Installing hooks from a Task's Start failed: the toast says why.
    InstallFailed(String),
}

/// A fully supported Agent (ADR 0035) whose CLI takes the prompt it starts on.
fn starts_tasks(kind: AgentKind) -> bool {
    kind.spec().hooks().is_some() && kind.spec().initial_prompt.args("").is_some()
}

impl DeviceAgents {
    /// Asks to install, remove or report `agent`'s hooks, remembered as `request` so its
    /// answer lands where it was asked; says whether it went.
    pub(in crate::app) fn send_hooks(
        &mut self,
        outbox: &Outbox,
        agent: AgentKind,
        action: HooksAction,
        request: AgentRequest,
    ) -> bool {
        self.send(outbox, AgentCommand::Hooks { agent, action }, request)
    }

    /// Asks how every agent's hooks stand.
    pub(in crate::app) fn ask_hooks(&mut self, outbox: &Outbox) {
        for agent in AgentKind::ALL {
            self.send_hooks(outbox, agent, HooksAction::Status, AgentRequest::Hooks);
        }
    }

    /// Asks what a Task's Start needs, which Agents are on PATH and how their hooks
    /// stand, unless known or already asked.
    pub(in crate::app) fn ask_for_start(&mut self, outbox: &Outbox) {
        let ask_hooks = self.hooks.is_empty()
            && !self.pending.contains(&AgentRequest::Hooks)
            && !self.pending.contains(&AgentRequest::InstallHooks);
        if self.available.is_none() && !self.pending.contains(&AgentRequest::Available) {
            self.send(outbox, AgentCommand::Available, AgentRequest::Available);
        }
        if ask_hooks {
            self.ask_hooks(outbox);
        }
    }

    fn send(&mut self, outbox: &Outbox, command: AgentCommand, request: AgentRequest) -> bool {
        let Some((server_id, session_id)) = outbox.ids() else {
            return false;
        };
        let sent = outbox.send(ClientMessage::Agent {
            server_id,
            session_id,
            command,
        });
        if sent {
            self.pending.push_back(request);
        }
        sent
    }

    /// Takes the answer to the oldest request still owed one.
    pub(in crate::app) fn receive(
        &mut self,
        result: Result<AgentResponse, AgentError>,
    ) -> AgentAnswer {
        let request = self.pending.pop_front();
        match result {
            Ok(AgentResponse::Available(installations)) => {
                self.agents_available(&installations);
            }
            Err(error) if request == Some(AgentRequest::Available) => {
                self.available = Some(Vec::new());
                return AgentAnswer::AvailableFailed(error.message);
            }
            // Installed from a Task's Start, which has no place for it but a toast.
            Err(error) if request == Some(AgentRequest::InstallHooks) => {
                return AgentAnswer::InstallFailed(error.message);
            }
            Ok(AgentResponse::Hooks(report)) => {
                self.hooks_error = None;
                match self
                    .hooks
                    .iter_mut()
                    .find(|known| known.agent == report.agent)
                {
                    Some(known) => *known = report,
                    None => self.hooks.push(report),
                }
            }
            Ok(_) => return AgentAnswer::Unchanged,
            Err(error) => self.hooks_error = Some(error.message),
        }
        AgentAnswer::Changed
    }

    fn agents_available(&mut self, installations: &[AgentInstallation]) {
        self.available = Some(
            AgentKind::ALL
                .into_iter()
                .filter(|kind| {
                    starts_tasks(*kind)
                        && installations
                            .iter()
                            .any(|installation| installation.kind == *kind)
                })
                .collect(),
        );
    }

    /// The stream is gone, and every answer it owed with it.
    pub(in crate::app) fn connection_closed(&mut self) {
        self.pending.clear();
        self.available = None;
    }
}

impl Condr {
    /// Asks a Device for the state of every agent's hooks on its machine. The replies
    /// arrive as `AgentResult`s and land on the connection, one row per agent.
    pub(in crate::app) fn request_agent_hooks(&mut self, key: ConnectionKey) {
        if let Some(connection) = self.connection_mut(key) {
            connection.agents.ask_hooks(&connection.outbox);
        }
    }

    /// Installs or removes one agent's hooks on a Device's machine, for Settings or, as
    /// `request` says, a Task's Start; the reply replaces that agent's row.
    pub(in crate::app) fn set_agent_hooks(
        &mut self,
        key: ConnectionKey,
        agent: AgentKind,
        action: HooksAction,
        request: AgentRequest,
    ) {
        if let Some(connection) = self.connection_mut(key) {
            connection
                .agents
                .send_hooks(&connection.outbox, agent, action, request);
        }
    }

    /// Asks the Device which Agents can start, and how their hooks stand, unless known.
    pub(in crate::app) fn ask_task_agents(&mut self, key: ConnectionKey) {
        if let Some(connection) = self.connection_mut(key) {
            connection.agents.ask_for_start(&connection.outbox);
        }
    }

    /// The Agent in a Pane changed: an Agent leaving takes it off its Task, a new process
    /// reopens its Workspace's row, and one the user is not looking at is announced.
    pub(super) fn agent_changed(
        &mut self,
        key: ConnectionKey,
        pane_id: PaneId,
        agent: Option<AgentSnapshot>,
        cx: &mut Context<Self>,
    ) {
        // Terminal focus is None while the window is inactive, so a completion behind
        // another window still shows as done.
        let visible = self.terminal_input.focused == Some((key, pane_id));
        let Some(connection) = self.connection_mut(key) else {
            return;
        };
        let change = connection.model.apply_agent(pane_id, agent.clone());
        let Some(agent) = agent else {
            self.agent_left_task(key, pane_id);
            return;
        };
        if change.started {
            self.open_sidebar_workspace_of(key, pane_id, cx);
        }
        if !visible {
            self.notify_agent_change(key, pane_id, change.previous.as_ref(), &agent, cx);
        }
    }

    /// An `AgentResult` from the Device at `index`; says whether anything shown changed.
    pub(super) fn agent_answered(
        &mut self,
        index: usize,
        result: Result<AgentResponse, AgentError>,
        cx: &mut Context<Self>,
    ) -> bool {
        match self.connections[index].agents.receive(result) {
            AgentAnswer::Unchanged => return false,
            AgentAnswer::Changed => {}
            AgentAnswer::AvailableFailed(error) => self.report_error(error, cx),
            AgentAnswer::InstallFailed(error) => self.report_error(
                rust_i18n::t!("tasks.start.install_failed", error = error),
                cx,
            ),
        }
        // Settings is a view of its own; notifying this entity does not repaint it.
        if let Some(settings) = &self.settings {
            settings.update(cx, |_, cx| cx.notify());
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use condr_core::agent_hooks::HooksState;
    use condr_core::protocol::{ServerId, SessionId};

    fn error(message: &str) -> Result<AgentResponse, AgentError> {
        Err(AgentError {
            code: "failed".into(),
            message: message.into(),
        })
    }

    fn report(agent: AgentKind, state: HooksState) -> Result<AgentResponse, AgentError> {
        Ok(AgentResponse::Hooks(HooksReport {
            agent,
            path: "/home/me/.codex/hooks.json".into(),
            state,
            note: None,
            warning: None,
        }))
    }

    #[test]
    fn hooks_actions_go_to_the_server_as_agent_commands() {
        let (outbox, sent) = Outbox::connected();
        let mut agents = DeviceAgents::default();
        agents.send_hooks(
            &outbox,
            AgentKind::Codex,
            HooksAction::Install,
            AgentRequest::Hooks,
        );
        assert_eq!(
            sent.try_recv().unwrap(),
            ClientMessage::Agent {
                server_id: ServerId(7),
                session_id: SessionId(3),
                command: AgentCommand::Hooks {
                    agent: AgentKind::Codex,
                    action: HooksAction::Install,
                },
            }
        );
        // No Bootstrap yet: nothing to ask, and nothing owed.
        let (outgoing, sent) = std::sync::mpsc::channel();
        let mut unaddressed = Outbox::default();
        unaddressed.queue = Some(outgoing);
        assert!(!agents.send_hooks(
            &unaddressed,
            AgentKind::Claude,
            HooksAction::Status,
            AgentRequest::Hooks
        ));
        assert!(sent.try_recv().is_err());
        assert_eq!(agents.pending, [AgentRequest::Hooks]);
    }

    #[test]
    fn answers_land_where_they_were_asked_in_the_order_asked() {
        let (outbox, _sent) = Outbox::connected();
        let mut agents = DeviceAgents::default();
        agents.ask_for_start(&outbox);
        assert_eq!(agents.pending.len(), 1 + AgentKind::ALL.len());
        assert_eq!(agents.pending[0], AgentRequest::Available);

        // Listing failed: Start offers no Agent and says why.
        assert_eq!(
            agents.receive(error("no PATH")),
            AgentAnswer::AvailableFailed("no PATH".into())
        );
        assert_eq!(agents.available, Some(Vec::new()));
        // A hooks request failing shows in Settings, and the next report clears it.
        assert_eq!(agents.receive(error("denied")), AgentAnswer::Changed);
        assert_eq!(agents.hooks_error.as_deref(), Some("denied"));
        assert_eq!(
            agents.receive(report(AgentKind::Codex, HooksState::Missing)),
            AgentAnswer::Changed
        );
        assert_eq!(agents.hooks_error, None);
        assert_eq!(
            agents.receive(report(AgentKind::Codex, HooksState::Installed)),
            AgentAnswer::Changed
        );
        assert_eq!(agents.hooks.len(), 1, "one row per agent");
        assert_eq!(agents.hooks[0].state, HooksState::Installed);
    }

    #[test]
    fn an_install_from_start_that_fails_is_a_toast_not_a_settings_error() {
        let (outbox, _sent) = Outbox::connected();
        let mut agents = DeviceAgents::default();
        agents.send_hooks(
            &outbox,
            AgentKind::Claude,
            HooksAction::Install,
            AgentRequest::InstallHooks,
        );
        assert_eq!(
            agents.receive(error("read-only")),
            AgentAnswer::InstallFailed("read-only".into())
        );
        assert_eq!(agents.hooks_error, None);
    }

    #[test]
    fn start_asks_once_and_a_closed_connection_forgets_what_it_owed() {
        let (outbox, sent) = Outbox::connected();
        let mut agents = DeviceAgents::default();
        agents.ask_for_start(&outbox);
        let asked = sent.try_iter().count();
        agents.ask_for_start(&outbox);
        assert_eq!(sent.try_iter().count(), 0, "already asked");

        agents.receive(Ok(AgentResponse::Available(vec![
            condr_core::agent_discovery::AgentInstallation {
                kind: AgentKind::Claude,
                executable: "/usr/bin/claude".into(),
            },
        ])));
        assert_eq!(agents.available, Some(vec![AgentKind::Claude]));

        agents.connection_closed();
        assert!(agents.pending.is_empty());
        assert_eq!(agents.available, None);
        agents.ask_for_start(&outbox);
        assert_eq!(sent.try_iter().count(), asked, "asked afresh");
    }
}
