//! Agents on the wire: the Agents in Panes, the Agent CLIs on the Server's PATH, and their
//! hooks.

use super::session::{agent_state, command_agent_kind, hooks_action};
use super::*;
use crate::agent::discovery::AgentInstallation;
use crate::agent_hooks::HooksReport;
use crate::protocol::{AgentCommand, AgentError, AgentInfo, AgentResponse};
use crate::{AgentKind, AgentSnapshot};

fn encode_kind(kind: AgentKind) -> i32 {
    super::AgentKind::from(kind) as i32
}

pub(super) fn encode_agent(agent: &AgentSnapshot) -> Option<super::AgentSnapshot> {
    Some(agent.into())
}

pub(super) fn decode_agent(agent: Option<super::AgentSnapshot>) -> WireResult<AgentSnapshot> {
    required(agent, "agent")?.try_into()
}

impl From<&AgentCommand> for super::AgentCommand {
    fn from(command: &AgentCommand) -> Self {
        use agent_command::Command;
        let states = |states: &[crate::AgentState]| {
            states
                .iter()
                .map(|state| super::AgentState::from(*state) as i32)
                .collect()
        };
        Self {
            command: Some(match command {
                AgentCommand::Available => Command::Available(Empty {}),
                AgentCommand::List => Command::List(Empty {}),
                AgentCommand::Start {
                    name,
                    kind,
                    pane_id,
                    args,
                    timeout_ms,
                } => Command::Start(AgentStart {
                    name: name.clone(),
                    kind: encode_kind(*kind),
                    pane_id: pane_id.as_u64(),
                    args: args.clone(),
                    timeout_ms: *timeout_ms,
                }),
                AgentCommand::Prompt {
                    target,
                    text,
                    until,
                    timeout_ms,
                } => Command::Prompt(AgentPrompt {
                    target: target.clone(),
                    text: text.clone(),
                    until: until.as_ref().map(|until| AgentStates {
                        states: states(until),
                    }),
                    timeout_ms: *timeout_ms,
                }),
                AgentCommand::Wait {
                    target,
                    until,
                    timeout_ms,
                } => Command::Wait(AgentWait {
                    target: target.clone(),
                    until: states(until),
                    timeout_ms: *timeout_ms,
                }),
                AgentCommand::Hooks { agent, action } => Command::Hooks(AgentHooks {
                    agent: encode_kind(*agent),
                    action: super::HooksAction::from(*action) as i32,
                }),
            }),
        }
    }
}

impl TryFrom<super::AgentCommand> for AgentCommand {
    type Error = WireError;

    fn try_from(command: super::AgentCommand) -> WireResult<Self> {
        use agent_command::Command;
        let states = |states: Vec<i32>| {
            states
                .into_iter()
                .map(agent_state)
                .collect::<WireResult<Vec<_>>>()
        };
        Ok(match member(command.command)? {
            Command::Available(_) => Self::Available,
            Command::List(_) => Self::List,
            Command::Start(start) => Self::Start {
                name: start.name,
                kind: command_agent_kind(start.kind)?,
                pane_id: pane(start.pane_id),
                args: start.args,
                timeout_ms: start.timeout_ms,
            },
            Command::Prompt(prompt) => Self::Prompt {
                target: prompt.target,
                text: prompt.text,
                until: prompt.until.map(|until| states(until.states)).transpose()?,
                timeout_ms: prompt.timeout_ms,
            },
            Command::Wait(wait) => Self::Wait {
                target: wait.target,
                until: states(wait.until)?,
                timeout_ms: wait.timeout_ms,
            },
            Command::Hooks(hooks) => Self::Hooks {
                agent: command_agent_kind(hooks.agent)?,
                action: hooks_action(hooks.action)?,
            },
        })
    }
}

fn encode_agent_info(info: &AgentInfo) -> super::AgentInfo {
    super::AgentInfo {
        pane_id: info.pane_id.as_u64(),
        name: info.name.clone(),
        agent: encode_agent(&info.agent),
        launch_pending: info.launch_pending,
    }
}

fn decode_agent_info(info: super::AgentInfo) -> WireResult<AgentInfo> {
    Ok(AgentInfo {
        pane_id: pane(info.pane_id),
        name: info.name,
        agent: decode_agent(info.agent)?,
        launch_pending: info.launch_pending,
    })
}

pub(super) fn encode_agent_result(
    result: &Result<AgentResponse, AgentError>,
) -> Result<super::AgentResult, String> {
    use agent_response::Response;
    use agent_result::Result as Wire;
    let result = match result {
        Ok(response) => Wire::Ok(super::AgentResponse {
            response: Some(match response {
                AgentResponse::Available(installations) => {
                    Response::Available(AgentInstallations {
                        installations: installations
                            .iter()
                            .map(super::AgentInstallation::try_from)
                            .collect::<Result<_, _>>()?,
                    })
                }
                AgentResponse::List(agents) => Response::List(AgentInfos {
                    agents: agents.iter().map(encode_agent_info).collect(),
                }),
                AgentResponse::Ready(info) => Response::Ready(encode_agent_info(info)),
                AgentResponse::Hooks(report) => Response::Hooks(report.try_into()?),
            }),
        }),
        Err(error) => Wire::Err(super::AgentError {
            code: error.code.clone(),
            message: error.message.clone(),
        }),
    };
    Ok(super::AgentResult {
        result: Some(result),
    })
}

pub(super) fn decode_agent_result(
    result: super::AgentResult,
) -> WireResult<Result<AgentResponse, AgentError>> {
    use agent_response::Response;
    use agent_result::Result as Wire;
    Ok(match member(result.result)? {
        Wire::Ok(response) => Ok(match member(response.response)? {
            Response::Available(available) => AgentResponse::Available(
                available
                    .installations
                    .into_iter()
                    .map(AgentInstallation::try_from)
                    .collect::<WireResult<_>>()?,
            ),
            Response::List(list) => AgentResponse::List(
                list.agents
                    .into_iter()
                    .map(decode_agent_info)
                    .collect::<WireResult<_>>()?,
            ),
            Response::Ready(info) => AgentResponse::Ready(decode_agent_info(info)?),
            Response::Hooks(report) => AgentResponse::Hooks(HooksReport::try_from(report)?),
        }),
        Wire::Err(error) => Err(AgentError {
            code: error.code,
            message: error.message,
        }),
    })
}
