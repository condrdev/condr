//! What a Device says about its Agent CLIs: how each one's status hooks stand on its
//! machine, for Settings and a Task's Start, which Agents are on its PATH (ADR 0068), and
//! how the Condr Skill stands there (ADR 0105).
//! `DeviceAgents` remembers what each Call was for by its id; the `impl Condr` below is the
//! glue for what needs GPUI.

use super::outbox::Outbox;
use super::{Condr, ConnectionKey};
use condr_client::AgentChange;
use condr_core::agent_discovery::AgentInstallation;
use condr_core::agent_hooks::{HooksAction, HooksReport};
use condr_core::agent_skill::{SkillAction, SkillReport};
use condr_core::protocol::{
    AgentHooks, AgentRequest, AgentResponse, AgentSkill, AgentUnread, Failure, kind,
};
use condr_core::{AgentKind, AgentSnapshot, PaneId};
use gpui_kit::Context;
use std::collections::{HashMap, HashSet};

/// What an Agent Call still owed an answer was for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::app) enum AgentPurpose {
    Hooks,
    Available,
    /// Which Agents a new Chat may get, asked for by no one.
    ForChats,
    /// Install from the Start half, whose failure is a toast there (ADR 0020).
    InstallHooks,
    Skill,
    /// Mark as Unread on this Pane's Agent (ADR 0118).
    Unread(PaneId),
}

#[derive(Default)]
pub(in crate::app) struct DeviceAgents {
    /// The Calls still owed an answer, by id.
    pub(in crate::app) pending: HashMap<u64, AgentPurpose>,
    /// The Agents on the Device's PATH that can start a Task, in `AgentKind::ALL`'s
    /// order; `None` until asked.
    pub(in crate::app) available: Option<Vec<AgentKind>>,
    /// Every supported Agent on the Device's PATH, in `AgentKind::ALL`'s order, for
    /// First-run setup and Settings (ADR 0105); `None` until asked.
    pub(in crate::app) on_path: Option<Vec<AgentKind>>,
    /// The state of each agent's status hooks on the Device's machine, as last reported.
    pub(in crate::app) hooks: Vec<HooksReport>,
    /// Why the last hooks request failed, until the next report.
    pub(in crate::app) hooks_error: Option<String>,
    /// The Condr Skill on the Device's machine and for each Agent on its PATH, as last
    /// reported (ADR 0105); `None` until it answers.
    pub(in crate::app) skill: Option<SkillReport>,
    /// Why the last Skill request failed, until the next report.
    pub(in crate::app) skill_error: Option<String>,
    /// The Server refused the Skill: it predates it, so nothing shows it. Asked again on
    /// the next connection.
    pub(in crate::app) skill_unsupported: bool,
    /// The Panes marked unread here, which the Server takes as read only once this Client
    /// says so (ADR 0118).
    marked_unread: HashSet<PaneId>,
}

/// What an Agent Call's answer means beyond the state `DeviceAgents` keeps.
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
    /// This Pane's Agent was not marked unread: the toast says why.
    UnreadFailed(PaneId, String),
}

/// A fully supported Agent (ADR 0035) whose CLI takes the prompt it starts on.
fn starts_tasks(kind: AgentKind) -> bool {
    kind.spec().hooks().is_some() && kind.spec().initial_prompt.args("").is_some()
}

/// The Agents installed, in `AgentKind::ALL`'s order.
fn on_path(installations: &[AgentInstallation]) -> Vec<AgentKind> {
    AgentKind::ALL
        .into_iter()
        .filter(|kind| {
            installations
                .iter()
                .any(|installation| installation.kind == *kind)
        })
        .collect()
}

impl DeviceAgents {
    /// Asks to install, remove or report `agent`'s hooks, remembered as `purpose` so its
    /// answer lands where it was asked; says whether it went.
    pub(in crate::app) fn send_hooks(
        &mut self,
        outbox: &mut Outbox,
        agent: AgentKind,
        action: HooksAction,
        purpose: AgentPurpose,
    ) -> bool {
        self.send(
            outbox,
            AgentRequest::AgentHooks(AgentHooks { agent, action }),
            purpose,
        )
    }

    /// Asks to install, remove or report the Condr Skill (ADR 0105); says whether it went.
    pub(in crate::app) fn send_skill(&mut self, outbox: &mut Outbox, action: SkillAction) -> bool {
        self.send(
            outbox,
            AgentRequest::AgentSkill(AgentSkill { action }),
            AgentPurpose::Skill,
        )
    }

    /// Marks the Pane's finished Agent unread (ADR 0118).
    pub(in crate::app) fn mark_unread(&mut self, outbox: &mut Outbox, pane_id: PaneId) {
        let unread = AgentUnread {
            pane_id,
            unread: true,
        };
        if self.send(
            outbox,
            AgentRequest::SetAgentUnread(unread),
            AgentPurpose::Unread(pane_id),
        ) {
            self.marked_unread.insert(pane_id);
        }
    }

    /// The person looked at the Pane: a mark made here goes.
    pub(in crate::app) fn read(&mut self, outbox: &mut Outbox, pane_id: PaneId) {
        if self.marked_unread.remove(&pane_id) {
            let read = AgentUnread {
                pane_id,
                unread: false,
            };
            self.send(
                outbox,
                AgentRequest::SetAgentUnread(read),
                AgentPurpose::Unread(pane_id),
            );
        }
    }

    /// Asks how every agent's hooks stand.
    pub(in crate::app) fn ask_hooks(&mut self, outbox: &mut Outbox) {
        for agent in AgentKind::ALL {
            self.send_hooks(outbox, agent, HooksAction::Status, AgentPurpose::Hooks);
        }
    }

    /// Asks what a Task's Start needs, which Agents are on PATH and how their hooks
    /// stand, unless known or already asked.
    pub(in crate::app) fn ask_for_start(&mut self, outbox: &mut Outbox) {
        let asked = |agents: &Self, purpose| agents.pending.values().any(|asked| *asked == purpose);
        let ask_hooks = self.hooks.is_empty()
            && !asked(self, AgentPurpose::Hooks)
            && !asked(self, AgentPurpose::InstallHooks);
        if self.available.is_none() && !asked(self, AgentPurpose::Available) {
            self.send(
                outbox,
                AgentRequest::ListAvailableAgents(()),
                AgentPurpose::Available,
            );
        }
        if ask_hooks {
            self.ask_hooks(outbox);
        }
    }

    /// Asks which Agents are on PATH again, unless a question is already out: First-run
    /// setup and Settings show what was installed since.
    pub(in crate::app) fn ask_on_path(&mut self, outbox: &mut Outbox) {
        if !self
            .pending
            .values()
            .any(|asked| *asked == AgentPurpose::Available)
        {
            self.send(
                outbox,
                AgentRequest::ListAvailableAgents(()),
                AgentPurpose::Available,
            );
        }
    }

    /// Asks which Agents are on PATH for a new Chat (ADR 0115). Nobody waits for this
    /// answer: a failure says nothing, and what a Task's Start knows is left for it to ask.
    pub(in crate::app) fn ask_for_chats(&mut self, outbox: &mut Outbox) {
        self.send(
            outbox,
            AgentRequest::ListAvailableAgents(()),
            AgentPurpose::ForChats,
        );
    }

    fn send(&mut self, outbox: &mut Outbox, request: AgentRequest, purpose: AgentPurpose) -> bool {
        let Some(id) = outbox.call(request) else {
            return false;
        };
        self.pending.insert(id, purpose);
        true
    }

    /// Takes the answer to the Call `id`.
    pub(in crate::app) fn receive(
        &mut self,
        id: u64,
        result: Result<AgentResponse, Failure>,
    ) -> AgentAnswer {
        let purpose = self.pending.remove(&id);
        match result {
            Err(_) if purpose == Some(AgentPurpose::ForChats) => return AgentAnswer::Unchanged,
            Ok(AgentResponse::ListAvailableAgents(installations))
                if purpose == Some(AgentPurpose::ForChats) =>
            {
                self.on_path = Some(on_path(&installations));
            }
            Ok(AgentResponse::ListAvailableAgents(installations)) => {
                self.agents_available(&installations);
            }
            Err(failure) if purpose == Some(AgentPurpose::Available) => {
                self.available = Some(Vec::new());
                return AgentAnswer::AvailableFailed(failure.message);
            }
            // Installed from a Task's Start, which has no place for it but a toast.
            Err(failure) if purpose == Some(AgentPurpose::InstallHooks) => {
                return AgentAnswer::InstallFailed(failure.message);
            }
            Err(failure) if let Some(AgentPurpose::Unread(pane_id)) = purpose => {
                self.marked_unread.remove(&pane_id);
                return AgentAnswer::UnreadFailed(pane_id, failure.message);
            }
            Ok(AgentResponse::AgentSkill(report)) => {
                self.skill = Some(report);
                self.skill_error = None;
            }
            // A Server that predates the Skill, or a 0.3.3 one, which condr-client refuses
            // for.
            Err(failure)
                if purpose == Some(AgentPurpose::Skill) && failure.is(kind::UNSUPPORTED) =>
            {
                self.skill_unsupported = true;
            }
            Err(failure) if purpose == Some(AgentPurpose::Skill) => {
                self.skill_error = Some(failure.message);
            }
            Ok(AgentResponse::AgentHooks(report)) => {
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
            Err(failure) => self.hooks_error = Some(failure.message),
        }
        AgentAnswer::Changed
    }

    fn agents_available(&mut self, installations: &[AgentInstallation]) {
        let mut agents = on_path(installations);
        self.on_path = Some(agents.clone());
        agents.retain(|kind| starts_tasks(*kind));
        self.available = Some(agents);
    }

    /// Every Agent with a Chat, and whether the Device has it. One not known to be missing can
    /// be chosen; the Server says so if it is.
    pub(in crate::app) fn with_a_chat(&self) -> Vec<(AgentKind, bool)> {
        let has = |agent| {
            let on_path = self.on_path.as_ref();
            on_path.is_none_or(|on_path| on_path.contains(&agent))
        };
        let agents = AgentKind::ALL.into_iter();
        let agents = agents.filter(|agent| agent.chat().is_some());
        agents.map(|agent| (agent, has(agent))).collect()
    }

    /// The stream is gone, and every answer it owed with it.
    pub(in crate::app) fn connection_closed(&mut self) {
        self.pending.clear();
        self.available = None;
        self.on_path = None;
        self.skill_unsupported = false;
    }
}

impl Condr {
    /// Asks a Device for the state of every agent's hooks on its machine. The answers
    /// land on the connection, one row per agent.
    pub(in crate::app) fn request_agent_hooks(&mut self, key: ConnectionKey) {
        if let Some(connection) = self.connection_mut(key) {
            connection.agents.ask_hooks(&mut connection.outbox);
        }
    }

    /// Asks a Device which Agents are on its PATH, again each time a page that shows it
    /// opens, so a CLI installed meanwhile appears.
    pub(in crate::app) fn request_agents_on_path(&mut self, key: ConnectionKey) {
        if let Some(connection) = self.connection_mut(key) {
            connection.agents.ask_on_path(&mut connection.outbox);
        }
    }

    /// Asks which Agents a new Chat may get, again each time a menu offers one.
    pub(in crate::app) fn ask_chat_agents(&mut self, key: ConnectionKey) {
        if let Some(connection) = self.connection_mut(key)
            && connection.chats.supported
        {
            connection.agents.ask_for_chats(&mut connection.outbox);
        }
    }

    /// Installs or removes one agent's hooks on a Device's machine, for Settings or, as
    /// `purpose` says, a Task's Start; the answer replaces that agent's row.
    pub(in crate::app) fn set_agent_hooks(
        &mut self,
        key: ConnectionKey,
        agent: AgentKind,
        action: HooksAction,
        purpose: AgentPurpose,
    ) {
        if let Some(connection) = self.connection_mut(key) {
            connection
                .agents
                .send_hooks(&mut connection.outbox, agent, action, purpose);
        }
    }

    /// Asks a Device to install, remove or report the Condr Skill on its machine (ADR
    /// 0105). The answer lands in its `agents.skill`, or `skill_error`, or
    /// `skill_unsupported` for a Server that predates the Skill; Settings is repainted.
    pub(in crate::app) fn request_agent_skill(&mut self, key: ConnectionKey, action: SkillAction) {
        if let Some(connection) = self.connection_mut(key) {
            connection.agents.send_skill(&mut connection.outbox, action);
        }
    }

    /// Asks the Device which Agents can start, and how their hooks stand, unless known.
    pub(in crate::app) fn ask_task_agents(&mut self, key: ConnectionKey) {
        if let Some(connection) = self.connection_mut(key) {
            connection.agents.ask_for_start(&mut connection.outbox);
        }
    }

    /// The Agent in a Pane changed: an Agent leaving takes it off its Task, a new process
    /// reopens its Workspace's row, and one the user is not looking at is announced.
    pub(super) fn agent_changed(
        &mut self,
        key: ConnectionKey,
        pane_id: PaneId,
        agent: Option<AgentSnapshot>,
        change: AgentChange,
        cx: &mut Context<Self>,
    ) {
        // Terminal focus is None while the window is inactive, so a completion behind
        // another window still shows as done.
        let visible = self.terminal_input.focused == Some((key, pane_id));
        let Some(agent) = agent else {
            self.agent_left_task(key, pane_id);
            return;
        };
        if let Some(connection) = self.connection_mut(key) {
            connection.handovers.agent_runs(pane_id);
            // An empty Chat's Agent may speak while a terminal is about to take its place.
            let pane = connection
                .session()
                .and_then(|session| session.pane(pane_id));
            let chat = pane.and_then(|pane| pane.chat());
            if chat.is_none_or(|chat| !connection.chat_unused(pane_id, chat)) {
                connection.switches.used(pane_id);
            }
        }
        if change.started {
            self.open_sidebar_workspace_of(key, pane_id, cx);
        }
        if !visible {
            self.notify_agent_change(key, pane_id, change.previous.as_ref(), &agent, cx);
        }
    }

    /// An Agent Call's answer from the Device at `index`; says whether anything shown
    /// changed.
    pub(super) fn agent_answered(
        &mut self,
        index: usize,
        id: u64,
        result: Result<AgentResponse, Failure>,
        cx: &mut Context<Self>,
    ) -> bool {
        match self.connections[index].agents.receive(id, result) {
            AgentAnswer::Unchanged => return false,
            AgentAnswer::Changed => {}
            AgentAnswer::AvailableFailed(error) => self.report_error(error, cx),
            AgentAnswer::UnreadFailed(pane_id, error) => {
                let slot = (self.connections[index].key, pane_id);
                if self.terminal_input.kept_unread == Some(slot) {
                    self.terminal_input.kept_unread = None;
                }
                self.report_error(error, cx);
            }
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
    use condr_core::protocol::{Call, ClientMessage, Request, ServerId, SessionId};

    fn error(message: &str) -> Result<AgentResponse, Failure> {
        Err(Failure::new("failed", message))
    }

    fn report(agent: AgentKind, state: HooksState) -> Result<AgentResponse, Failure> {
        Ok(AgentResponse::AgentHooks(HooksReport {
            agent,
            path: "/home/me/.codex/hooks.json".into(),
            state,
            note: None,
            warning: None,
        }))
    }

    /// The Calls `agents` still waits on for `purpose`, oldest first.
    fn asked(agents: &DeviceAgents, purpose: AgentPurpose) -> Vec<u64> {
        let mut ids: Vec<u64> = agents
            .pending
            .iter()
            .filter(|(_, asked)| **asked == purpose)
            .map(|(id, _)| *id)
            .collect();
        ids.sort_unstable();
        ids
    }

    #[test]
    fn hooks_actions_go_to_the_server_as_agent_calls() {
        let (mut outbox, sent) = Outbox::connected();
        let mut agents = DeviceAgents::default();
        agents.send_hooks(
            &mut outbox,
            AgentKind::Codex,
            HooksAction::Install,
            AgentPurpose::Hooks,
        );
        assert_eq!(
            sent.try_recv().unwrap(),
            ClientMessage::Call(Call {
                id: 1,
                server_id: ServerId(7),
                session_id: SessionId(3),
                request: Request::Agent(AgentRequest::AgentHooks(AgentHooks {
                    agent: AgentKind::Codex,
                    action: HooksAction::Install,
                })),
            })
        );
        // No Bootstrap yet: nothing to ask, and nothing owed.
        let (outgoing, sent) = std::sync::mpsc::channel();
        let mut unaddressed = Outbox::default();
        unaddressed.queue = Some(outgoing);
        assert!(!agents.send_hooks(
            &mut unaddressed,
            AgentKind::Claude,
            HooksAction::Status,
            AgentPurpose::Hooks
        ));
        assert!(sent.try_recv().is_err());
        assert_eq!(agents.pending, HashMap::from([(1, AgentPurpose::Hooks)]));
    }

    #[test]
    fn answers_land_where_they_were_asked() {
        let (mut outbox, _sent) = Outbox::connected();
        let mut agents = DeviceAgents::default();
        agents.ask_for_start(&mut outbox);
        assert_eq!(agents.pending.len(), 1 + AgentKind::ALL.len());
        let [available] = asked(&agents, AgentPurpose::Available)[..] else {
            panic!("Start asks for the Agents on PATH once");
        };
        let hooks = asked(&agents, AgentPurpose::Hooks);

        // A hooks request failing shows in Settings, and the next report clears it,
        // whichever answer comes first.
        assert_eq!(
            agents.receive(hooks[0], error("denied")),
            AgentAnswer::Changed
        );
        assert_eq!(agents.hooks_error.as_deref(), Some("denied"));
        // Listing failed: Start offers no Agent and says why.
        assert_eq!(
            agents.receive(available, error("no PATH")),
            AgentAnswer::AvailableFailed("no PATH".into())
        );
        assert_eq!(agents.available, Some(Vec::new()));
        assert_eq!(
            agents.receive(hooks[1], report(AgentKind::Codex, HooksState::Missing)),
            AgentAnswer::Changed
        );
        assert_eq!(agents.hooks_error, None);
        assert_eq!(
            agents.receive(hooks[2], report(AgentKind::Codex, HooksState::Installed)),
            AgentAnswer::Changed
        );
        assert_eq!(agents.hooks.len(), 1, "one row per agent");
        assert_eq!(agents.hooks[0].state, HooksState::Installed);
    }

    #[test]
    fn an_install_from_start_that_fails_is_a_toast_not_a_settings_error() {
        let (mut outbox, _sent) = Outbox::connected();
        let mut agents = DeviceAgents::default();
        agents.send_hooks(
            &mut outbox,
            AgentKind::Claude,
            HooksAction::Install,
            AgentPurpose::InstallHooks,
        );
        assert_eq!(
            agents.receive(1, error("read-only")),
            AgentAnswer::InstallFailed("read-only".into())
        );
        assert_eq!(agents.hooks_error, None);
    }

    #[test]
    fn skill_answers_land_beside_the_hooks_and_a_refusal_hides_it() {
        use condr_core::agent_skill::SkillState;
        let (mut outbox, sent) = Outbox::connected();
        let mut agents = DeviceAgents::default();
        assert!(agents.send_skill(&mut outbox, SkillAction::Status));
        let ClientMessage::Call(call) = sent.try_recv().unwrap() else {
            panic!("the Skill is asked as a Call");
        };
        assert_eq!(
            call.request,
            Request::Agent(AgentRequest::AgentSkill(AgentSkill {
                action: SkillAction::Status,
            }))
        );
        let report = SkillReport {
            state: SkillState::Missing,
            agents: Vec::new(),
        };
        assert_eq!(
            agents.receive(call.id, Ok(AgentResponse::AgentSkill(report.clone()))),
            AgentAnswer::Changed
        );
        assert_eq!(agents.skill, Some(report));

        agents.send_skill(&mut outbox, SkillAction::Install);
        assert_eq!(agents.receive(2, error("read-only")), AgentAnswer::Changed);
        assert_eq!(agents.skill_error.as_deref(), Some("read-only"));
        assert_eq!(agents.hooks_error, None, "the hooks did not fail");

        // A Server that predates the Skill refuses it: nothing shows it until the next
        // connection asks again.
        agents.send_skill(&mut outbox, SkillAction::Status);
        assert_eq!(
            agents.receive(3, Err(Failure::unsupported())),
            AgentAnswer::Changed
        );
        assert!(agents.skill_unsupported);
        agents.connection_closed();
        assert!(!agents.skill_unsupported);
    }

    #[test]
    fn start_asks_once_and_a_closed_connection_forgets_what_it_owed() {
        let (mut outbox, sent) = Outbox::connected();
        let mut agents = DeviceAgents::default();
        agents.ask_for_start(&mut outbox);
        let asked_once = sent.try_iter().count();
        agents.ask_for_start(&mut outbox);
        assert_eq!(sent.try_iter().count(), 0, "already asked");

        let available = asked(&agents, AgentPurpose::Available)[0];
        agents.receive(
            available,
            Ok(AgentResponse::ListAvailableAgents(vec![
                condr_core::agent_discovery::AgentInstallation {
                    kind: AgentKind::Claude,
                    executable: "/usr/bin/claude".into(),
                },
            ])),
        );
        assert_eq!(agents.available, Some(vec![AgentKind::Claude]));

        agents.connection_closed();
        assert!(agents.pending.is_empty());
        assert_eq!(agents.available, None);
        agents.ask_for_start(&mut outbox);
        assert_eq!(sent.try_iter().count(), asked_once, "asked afresh");
    }
}
