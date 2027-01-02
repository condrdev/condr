//! Agents on the wire: the Agents in Panes, the Agent CLIs on the Server's PATH, their
//! hooks and the Condr Skill; `AgentService`'s messages (ADR 0104).

use super::chat::{decode_paused, decode_running, encode_paused, encode_running};
use super::session::{agent_kind, agent_state, command_agent_kind, hooks_action};
use super::*;
use crate::agent::discovery::AgentInstallation;
use crate::agent_hooks::HooksReport;
use crate::agent_skill::{AgentSkillState, SkillAction, SkillReport, SkillState};
use crate::protocol::calls::{self as domain, CallPayload};
use crate::protocol::{AgentChat, AgentInfo, AgentReply, AgentRequest, Failure};
use crate::{AgentKind, AgentSnapshot, AgentState};

fn encode_kind(kind: AgentKind) -> i32 {
    super::AgentKind::from(kind) as i32
}

pub(super) fn encode_agent(agent: &AgentSnapshot) -> Option<super::AgentSnapshot> {
    Some(agent.into())
}

pub(super) fn decode_agent(agent: Option<super::AgentSnapshot>) -> WireResult<AgentSnapshot> {
    required(agent, "agent")?.try_into()
}

/// The flat `AgentCommand` a 0.3.3 peer sends for an `AgentService` Call, compat(0.3.3):
/// each member is the method's own request message.
impl TryFrom<&AgentRequest> for super::AgentCommand {
    type Error = String;

    fn try_from(request: &AgentRequest) -> Result<Self, String> {
        use agent_command::Command;
        Ok(Self {
            command: Some(match request {
                AgentRequest::ListAvailableAgents(()) => Command::Available(Empty {}),
                AgentRequest::ListAgents(()) => Command::List(Empty {}),
                AgentRequest::StartAgent(start) => Command::Start(start.to_wire()?),
                AgentRequest::PromptAgent(prompt) => Command::Prompt(prompt.to_wire()?),
                AgentRequest::WaitAgent(wait) => Command::Wait(wait.to_wire()?),
                AgentRequest::AgentHooks(hooks) => Command::Hooks(hooks.to_wire()?),
                // `compat::request` sends no 0.3.3 Server what it does not have.
                AgentRequest::AgentSkill(_) => return Err("a 0.3.3 peer has no AgentSkill".into()),
                AgentRequest::SetAgentUnread(_) => {
                    return Err("a 0.3.3 peer has no SetAgentUnread".into());
                }
            }),
        })
    }
}

impl TryFrom<super::AgentCommand> for AgentRequest {
    type Error = WireError;

    fn try_from(command: super::AgentCommand) -> WireResult<Self> {
        use agent_command::Command;
        Ok(match member(command.command)? {
            Command::Available(_) => Self::ListAvailableAgents(()),
            Command::List(_) => Self::ListAgents(()),
            Command::Start(start) => Self::StartAgent(CallPayload::from_wire(start)?),
            Command::Prompt(prompt) => Self::PromptAgent(CallPayload::from_wire(prompt)?),
            Command::Wait(wait) => Self::WaitAgent(CallPayload::from_wire(wait)?),
            Command::Hooks(hooks) => Self::AgentHooks(CallPayload::from_wire(hooks)?),
        })
    }
}

fn encode_states(states: &[AgentState]) -> Vec<i32> {
    states
        .iter()
        .map(|state| super::AgentState::from(*state) as i32)
        .collect()
}

fn decode_states(states: Vec<i32>) -> WireResult<Vec<AgentState>> {
    states.into_iter().map(agent_state).collect()
}

fn encode_agent_info(info: &AgentInfo) -> super::AgentInfo {
    super::AgentInfo {
        pane_id: info.pane_id.as_u64(),
        name: info.name.clone(),
        agent: encode_agent(&info.agent),
        launch_pending: info.launch_pending,
        chat: info.chat.as_ref().map(|chat| super::AgentChat {
            queued: chat.queued,
            paused: encode_paused(chat.paused),
            subagents: encode_running(&chat.subagents),
            background: encode_running(&chat.background),
        }),
    }
}

fn decode_agent_info(info: super::AgentInfo) -> WireResult<AgentInfo> {
    Ok(AgentInfo {
        pane_id: pane(info.pane_id),
        name: info.name,
        agent: decode_agent(info.agent)?,
        launch_pending: info.launch_pending,
        chat: match info.chat {
            Some(chat) => Some(AgentChat {
                queued: chat.queued,
                paused: decode_paused(chat.paused)?,
                subagents: decode_running(chat.subagents)?,
                background: decode_running(chat.background)?,
            }),
            None => None,
        },
    })
}

fn encode_installations(
    installations: &[AgentInstallation],
) -> Result<super::AgentInstallations, String> {
    Ok(super::AgentInstallations {
        installations: installations
            .iter()
            .map(super::AgentInstallation::try_from)
            .collect::<Result<_, _>>()?,
    })
}

fn decode_installations(
    installations: super::AgentInstallations,
) -> WireResult<Vec<AgentInstallation>> {
    installations
        .installations
        .into_iter()
        .map(AgentInstallation::try_from)
        .collect()
}

fn encode_agent_infos(agents: &[AgentInfo]) -> super::AgentInfos {
    super::AgentInfos {
        agents: agents.iter().map(encode_agent_info).collect(),
    }
}

fn decode_agent_infos(agents: super::AgentInfos) -> WireResult<Vec<AgentInfo>> {
    agents.agents.into_iter().map(decode_agent_info).collect()
}

pub(super) fn encode_agent_result(
    result: &Result<AgentReply, Failure>,
) -> Result<super::AgentResult, String> {
    use agent_response::Response;
    use agent_result::Result as Wire;
    let result = match result {
        Ok(response) => Wire::Ok(super::AgentResponse {
            response: Some(match response {
                AgentReply::Available(installations) => {
                    Response::Available(encode_installations(installations)?)
                }
                AgentReply::List(agents) => Response::List(encode_agent_infos(agents)),
                AgentReply::Ready(info) => Response::Ready(encode_agent_info(info)),
                AgentReply::Hooks(report) => Response::Hooks(report.try_into()?),
            }),
        }),
        Err(failure) => Wire::Err(super::AgentError {
            code: failure.kind.clone(),
            message: failure.message.clone(),
        }),
    };
    Ok(super::AgentResult {
        result: Some(result),
    })
}

pub(super) fn decode_agent_result(
    result: super::AgentResult,
) -> WireResult<Result<AgentReply, Failure>> {
    use agent_response::Response;
    use agent_result::Result as Wire;
    Ok(match member(result.result)? {
        Wire::Ok(response) => Ok(match member(response.response)? {
            Response::Available(available) => {
                AgentReply::Available(decode_installations(available)?)
            }
            Response::List(list) => AgentReply::List(decode_agent_infos(list)?),
            Response::Ready(info) => AgentReply::Ready(decode_agent_info(info)?),
            Response::Hooks(report) => AgentReply::Hooks(HooksReport::try_from(report)?),
        }),
        Wire::Err(error) => Err(Failure::new(&error.code, error.message)),
    })
}

// `AgentService`'s messages (ADR 0104).

impl CallPayload for domain::AgentStart {
    type Wire = AgentStart;

    fn to_wire(&self) -> Result<AgentStart, String> {
        Ok(AgentStart {
            name: self.name.clone(),
            kind: encode_kind(self.kind),
            pane_id: self.pane_id.as_u64(),
            args: self.args.clone(),
            timeout_ms: self.timeout_ms,
            session_id: self.conversation.clone(),
            here: self.here,
        })
    }

    fn from_wire(wire: AgentStart) -> WireResult<Self> {
        Ok(Self {
            name: wire.name,
            kind: command_agent_kind(wire.kind)?,
            pane_id: pane(wire.pane_id),
            args: wire.args,
            timeout_ms: wire.timeout_ms,
            conversation: wire.session_id,
            here: wire.here,
        })
    }
}

impl CallPayload for domain::AgentPrompt {
    type Wire = AgentPrompt;

    fn to_wire(&self) -> Result<AgentPrompt, String> {
        Ok(AgentPrompt {
            target: self.target.clone(),
            text: self.text.clone(),
            until: self.until.as_ref().map(|until| AgentStates {
                states: encode_states(until),
            }),
            timeout_ms: self.timeout_ms,
        })
    }

    fn from_wire(wire: AgentPrompt) -> WireResult<Self> {
        Ok(Self {
            target: wire.target,
            text: wire.text,
            until: wire
                .until
                .map(|until| decode_states(until.states))
                .transpose()?,
            timeout_ms: wire.timeout_ms,
        })
    }
}

impl CallPayload for domain::AgentWait {
    type Wire = AgentWait;

    fn to_wire(&self) -> Result<AgentWait, String> {
        Ok(AgentWait {
            target: self.target.clone(),
            until: encode_states(&self.until),
            timeout_ms: self.timeout_ms,
        })
    }

    fn from_wire(wire: AgentWait) -> WireResult<Self> {
        Ok(Self {
            target: wire.target,
            until: decode_states(wire.until)?,
            timeout_ms: wire.timeout_ms,
        })
    }
}

impl CallPayload for domain::AgentHooks {
    type Wire = AgentHooks;

    fn to_wire(&self) -> Result<AgentHooks, String> {
        Ok(AgentHooks {
            agent: encode_kind(self.agent),
            action: super::HooksAction::from(self.action) as i32,
        })
    }

    fn from_wire(wire: AgentHooks) -> WireResult<Self> {
        Ok(Self {
            agent: command_agent_kind(wire.agent)?,
            action: hooks_action(wire.action)?,
        })
    }
}

impl CallPayload for Vec<AgentInstallation> {
    type Wire = AgentInstallations;

    fn to_wire(&self) -> Result<AgentInstallations, String> {
        encode_installations(self)
    }

    fn from_wire(wire: AgentInstallations) -> WireResult<Self> {
        decode_installations(wire)
    }
}

impl CallPayload for Vec<AgentInfo> {
    type Wire = AgentInfos;

    fn to_wire(&self) -> Result<AgentInfos, String> {
        Ok(encode_agent_infos(self))
    }

    fn from_wire(wire: AgentInfos) -> WireResult<Self> {
        decode_agent_infos(wire)
    }
}

impl CallPayload for AgentInfo {
    type Wire = super::AgentInfo;

    fn to_wire(&self) -> Result<super::AgentInfo, String> {
        Ok(encode_agent_info(self))
    }

    fn from_wire(wire: super::AgentInfo) -> WireResult<Self> {
        decode_agent_info(wire)
    }
}

impl CallPayload for HooksReport {
    type Wire = super::HooksReport;

    fn to_wire(&self) -> Result<super::HooksReport, String> {
        self.try_into()
    }

    fn from_wire(wire: super::HooksReport) -> WireResult<Self> {
        wire.try_into()
    }
}

impl CallPayload for domain::AgentSkill {
    type Wire = AgentSkill;

    fn to_wire(&self) -> Result<AgentSkill, String> {
        let action = match self.action {
            SkillAction::Install => super::SkillAction::Install,
            SkillAction::Uninstall => super::SkillAction::Uninstall,
            SkillAction::Status => super::SkillAction::Status,
        };
        Ok(AgentSkill {
            action: action as i32,
        })
    }

    fn from_wire(wire: AgentSkill) -> WireResult<Self> {
        Ok(Self {
            action: match enum_value(wire.action, "skill action")? {
                super::SkillAction::Unspecified => unreachable!("enum_value rejects 0"),
                super::SkillAction::Install => SkillAction::Install,
                super::SkillAction::Uninstall => SkillAction::Uninstall,
                super::SkillAction::Status => SkillAction::Status,
            },
        })
    }
}

impl CallPayload for domain::AgentUnread {
    type Wire = AgentUnread;

    fn to_wire(&self) -> Result<AgentUnread, String> {
        Ok(AgentUnread {
            pane_id: self.pane_id.as_u64(),
            unread: self.unread,
        })
    }

    fn from_wire(wire: AgentUnread) -> WireResult<Self> {
        Ok(Self {
            pane_id: pane(wire.pane_id),
            unread: wire.unread,
        })
    }
}

fn encode_skill_state(state: SkillState) -> i32 {
    (match state {
        SkillState::Installed => super::SkillState::Installed,
        SkillState::Outdated => super::SkillState::Outdated,
        SkillState::Missing => super::SkillState::Missing,
    }) as i32
}

fn decode_skill_state(raw: i32) -> WireResult<SkillState> {
    Ok(
        match enum_or(raw, "skill state", super::SkillState::Outdated)? {
            super::SkillState::Unspecified => unreachable!("enum_or rejects 0"),
            super::SkillState::Installed => SkillState::Installed,
            super::SkillState::Outdated => SkillState::Outdated,
            super::SkillState::Missing => SkillState::Missing,
        },
    )
}

impl CallPayload for SkillReport {
    type Wire = super::SkillReport;

    fn to_wire(&self) -> Result<super::SkillReport, String> {
        Ok(super::SkillReport {
            state: encode_skill_state(self.state),
            agents: self
                .agents
                .iter()
                .map(|agent| {
                    Ok(super::AgentSkillState {
                        agent: encode_kind(agent.agent),
                        path: path_text(&agent.path)?,
                        state: encode_skill_state(agent.state),
                    })
                })
                .collect::<Result<_, String>>()?,
        })
    }

    fn from_wire(wire: super::SkillReport) -> WireResult<Self> {
        Ok(Self {
            state: decode_skill_state(wire.state)?,
            agents: wire
                .agents
                .into_iter()
                .map(|agent| {
                    Ok(AgentSkillState {
                        agent: agent_kind(agent.agent)?,
                        path: PathBuf::from(agent.path),
                        state: decode_skill_state(agent.state)?,
                    })
                })
                .collect::<WireResult<_>>()?,
        })
    }
}
