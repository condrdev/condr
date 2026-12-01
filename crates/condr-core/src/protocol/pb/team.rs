//! Teams and their runs on the wire, and the records a Server keeps of them (ADR 0082).

use super::session::{agent_state, command_agent_kind};
use super::*;
use crate::{
    AgentState, Delivery, DeliveryState, MAX_ROLE_PROMPT_BYTES, MAX_TEAM_MEMBERS,
    MAX_TEAM_MESSAGE_BYTES, MAX_TEAM_ROLES, MemberRecord, MemberStatus, PaneId, Role, RunAction,
    RunTarget, TabId, TaskId, Team, TeamCommand, TeamError, TeamId, TeamLogEntry, TeamLogEvent,
    TeamLogUpdate, TeamMessage, TeamResponse, TeamRunId, TeamRunRecord, TeamRunStatus, WorkspaceId,
};
use prost::Message as _;

/// The most log entries a reply or an update carries; prost has materialized them already,
/// and the frame limit bounds that.
const MAX_LOG_ENTRIES: usize = 100_000;

fn id_bytes<const N: usize>(bytes: Vec<u8>, what: &str) -> WireResult<[u8; N]> {
    <[u8; N]>::try_from(bytes.as_slice()).map_err(|_| malformed(format!("{what} is not {N} bytes")))
}

fn decode_team_id(bytes: Vec<u8>) -> WireResult<TeamId> {
    id_bytes(bytes, "a Team id").map(TeamId::from_bytes)
}

fn decode_run_id(bytes: Vec<u8>) -> WireResult<TeamRunId> {
    id_bytes(bytes, "a Team run id").map(TeamRunId::from_bytes)
}

fn decode_task_id(bytes: Vec<u8>) -> WireResult<TaskId> {
    id_bytes(bytes, "a Task id").map(TaskId::from_bytes)
}

fn encode_team(team: &Team) -> super::Team {
    super::Team {
        id: team.id.map(|id| id.as_bytes().to_vec()),
        name: team.name.clone(),
        description: team.description.clone(),
        max_members: team.max_members,
        roles: team
            .roles
            .iter()
            .map(|role| TeamRole {
                name: role.name.clone(),
                agent: super::AgentKind::from(role.agent) as i32,
                description: role.description.clone(),
                prompt: role.prompt.clone(),
                leader: role.leader,
            })
            .collect(),
    }
}

fn decode_team(team: super::Team) -> WireResult<Team> {
    bounded(team.roles.len(), MAX_TEAM_ROLES, "Roles")?;
    if team.max_members > MAX_TEAM_MEMBERS {
        return Err(malformed("max_members exceeds 16"));
    }
    Ok(Team {
        id: team.id.map(decode_team_id).transpose()?,
        name: team.name,
        description: team.description,
        max_members: team.max_members,
        roles: team
            .roles
            .into_iter()
            .map(|role| {
                if role.prompt.len() > MAX_ROLE_PROMPT_BYTES {
                    return Err(malformed("a Role's prompt exceeds 64 KiB"));
                }
                Ok(Role {
                    name: role.name,
                    agent: command_agent_kind(role.agent)?,
                    description: role.description,
                    prompt: role.prompt,
                    leader: role.leader,
                })
            })
            .collect::<WireResult<_>>()?,
    })
}

fn encode_member(member: &MemberStatus) -> TeamMemberStatus {
    TeamMemberStatus {
        name: member.name.clone(),
        role: member.role.clone(),
        agent: super::AgentKind::from(member.agent) as i32,
        pane: member.pane.as_u64(),
        leader: member.leader,
        state: super::AgentState::from(member.state) as i32,
        queued: member.queued,
    }
}

fn decode_member(member: TeamMemberStatus) -> WireResult<MemberStatus> {
    Ok(MemberStatus {
        name: member.name,
        role: member.role,
        agent: command_agent_kind(member.agent)?,
        pane: PaneId::from_u64(member.pane),
        leader: member.leader,
        state: if member.state == 0 {
            AgentState::Unknown
        } else {
            agent_state(member.state)?
        },
        queued: member.queued,
    })
}

fn encode_status(run: &TeamRunStatus) -> super::TeamRunStatus {
    super::TeamRunStatus {
        id: run.id.as_bytes().to_vec(),
        team: run.team.clone(),
        workspace: run.workspace.as_u64(),
        task: run.task.map(|task| task.as_bytes().to_vec()),
        requester: run.requester.map(PaneId::as_u64),
        members: run.members.iter().map(encode_member).collect(),
        ended: run.ended,
    }
}

fn decode_status(run: super::TeamRunStatus) -> WireResult<TeamRunStatus> {
    bounded(run.members.len(), MAX_TEAM_MEMBERS as usize, "Members")?;
    Ok(TeamRunStatus {
        id: decode_run_id(run.id)?,
        team: run.team,
        workspace: WorkspaceId::from_u64(run.workspace),
        task: run.task.map(decode_task_id).transpose()?,
        requester: run.requester.map(PaneId::from_u64),
        members: run
            .members
            .into_iter()
            .map(decode_member)
            .collect::<WireResult<_>>()?,
        ended: run.ended,
    })
}

fn encode_entry(entry: &TeamLogEntry) -> Result<super::TeamLogEntry, String> {
    use team_log_entry::Event;
    Ok(super::TeamLogEntry {
        id: entry.id,
        at: entry.at,
        event: Some(match &entry.event {
            TeamLogEvent::Started { team } => Event::Started(team.clone()),
            TeamLogEvent::Joined { member, role, pane } => Event::Joined(TeamJoined {
                member: member.clone(),
                role: role.clone(),
                pane: pane.as_u64(),
            }),
            TeamLogEvent::Left { member } => Event::Left(member.clone()),
            TeamLogEvent::Message(message) => Event::Message(super::TeamMessage {
                from: message.from.clone(),
                to: message.to.clone(),
                text: message.text.clone(),
                file: optional_path_text(message.file.as_ref())?,
                deliveries: message
                    .deliveries
                    .iter()
                    .map(|delivery| TeamDelivery {
                        recipient: delivery.recipient.clone(),
                        delivered_at: match delivery.state {
                            DeliveryState::Delivered { at } => Some(at),
                            _ => None,
                        },
                        undelivered: delivery.state == DeliveryState::Undelivered,
                    })
                    .collect(),
            }),
            TeamLogEvent::Ended => Event::Ended(super::Empty {}),
        }),
    })
}

fn decode_entry(entry: super::TeamLogEntry) -> WireResult<TeamLogEntry> {
    use team_log_entry::Event;
    Ok(TeamLogEntry {
        id: entry.id,
        at: entry.at,
        event: match member(entry.event)? {
            Event::Started(team) => TeamLogEvent::Started { team },
            Event::Joined(joined) => TeamLogEvent::Joined {
                member: joined.member,
                role: joined.role,
                pane: PaneId::from_u64(joined.pane),
            },
            Event::Left(member) => TeamLogEvent::Left { member },
            Event::Message(message) => {
                if message.text.len() > MAX_TEAM_MESSAGE_BYTES {
                    return Err(malformed("a message exceeds 1 MiB"));
                }
                TeamLogEvent::Message(TeamMessage {
                    from: message.from,
                    to: message.to,
                    text: message.text,
                    file: message.file.map(PathBuf::from),
                    deliveries: message
                        .deliveries
                        .into_iter()
                        .map(|delivery| Delivery {
                            recipient: delivery.recipient,
                            state: match (delivery.delivered_at, delivery.undelivered) {
                                (Some(at), _) => DeliveryState::Delivered { at },
                                (None, true) => DeliveryState::Undelivered,
                                (None, false) => DeliveryState::Waiting,
                            },
                        })
                        .collect(),
                })
            }
            Event::Ended(_) => TeamLogEvent::Ended,
        },
    })
}

/// A log on the wire, skipping the entries a newer Server added kinds for.
fn decode_entries(entries: Vec<super::TeamLogEntry>) -> WireResult<Vec<TeamLogEntry>> {
    bounded(entries.len(), MAX_LOG_ENTRIES, "log entries")?;
    let mut decoded = Vec::with_capacity(entries.len());
    for entry in entries {
        match decode_entry(entry) {
            Ok(entry) => decoded.push(entry),
            Err(WireError::Unknown) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(decoded)
}

fn encode_entries(entries: &[TeamLogEntry]) -> Result<Vec<super::TeamLogEntry>, String> {
    entries.iter().map(encode_entry).collect()
}

impl TryFrom<&TeamCommand> for super::TeamCommand {
    type Error = String;

    fn try_from(command: &TeamCommand) -> Result<Self, String> {
        use team_command::Command;
        use team_run_request::Action;
        Ok(Self {
            command: Some(match command {
                TeamCommand::List => Command::List(super::Empty {}),
                TeamCommand::Get { team } => Command::Get(team.clone()),
                TeamCommand::Set { team } => Command::Set(encode_team(team)),
                TeamCommand::Delete { team } => Command::Delete(team.clone()),
                TeamCommand::Start {
                    team,
                    workspace,
                    message,
                    caller,
                } => Command::Start(TeamStart {
                    team: team.clone(),
                    workspace: workspace.map(WorkspaceId::as_u64),
                    message: message.clone(),
                    caller: caller.map(PaneId::as_u64),
                }),
                TeamCommand::Run {
                    target,
                    caller,
                    action,
                } => Command::Run(TeamRunRequest {
                    run: match target {
                        RunTarget::Run(id) => Some(id.as_bytes().to_vec()),
                        _ => None,
                    },
                    workspace: match target {
                        RunTarget::Workspace(id) => Some(id.as_u64()),
                        _ => None,
                    },
                    caller: caller.map(PaneId::as_u64),
                    action: Some(match action {
                        RunAction::Status => Action::Status(super::Empty {}),
                        RunAction::AddMember { role, message } => {
                            Action::AddMember(TeamMemberAdd {
                                role: role.clone(),
                                message: message.clone(),
                            })
                        }
                        RunAction::RemoveMember { member } => Action::RemoveMember(member.clone()),
                        RunAction::Send { to, message } => Action::Send(TeamSend {
                            to: to.clone(),
                            message: message.clone(),
                        }),
                        RunAction::Log => Action::Log(super::Empty {}),
                        RunAction::Stop { close_members } => Action::Stop(TeamStop {
                            close_members: *close_members,
                        }),
                    }),
                }),
            }),
        })
    }
}

impl TryFrom<super::TeamCommand> for TeamCommand {
    type Error = WireError;

    fn try_from(command: super::TeamCommand) -> WireResult<Self> {
        use team_command::Command;
        use team_run_request::Action;
        Ok(match member(command.command)? {
            Command::List(_) => Self::List,
            Command::Get(team) => Self::Get { team },
            Command::Set(team) => Self::Set {
                team: decode_team(team)?,
            },
            Command::Delete(team) => Self::Delete { team },
            Command::Start(start) => Self::Start {
                team: start.team,
                workspace: start.workspace.map(WorkspaceId::from_u64),
                message: start.message,
                caller: start.caller.map(PaneId::from_u64),
            },
            Command::Run(run) => Self::Run {
                target: match (run.run, run.workspace) {
                    (Some(id), _) => RunTarget::Run(decode_run_id(id)?),
                    (None, Some(id)) => RunTarget::Workspace(WorkspaceId::from_u64(id)),
                    (None, None) => RunTarget::Caller,
                },
                caller: run.caller.map(PaneId::from_u64),
                action: match member(run.action)? {
                    Action::Status(_) => RunAction::Status,
                    Action::AddMember(add) => RunAction::AddMember {
                        role: add.role,
                        message: add.message,
                    },
                    Action::RemoveMember(member) => RunAction::RemoveMember { member },
                    Action::Send(send) => RunAction::Send {
                        to: send.to,
                        message: send.message,
                    },
                    Action::Log(_) => RunAction::Log,
                    Action::Stop(stop) => RunAction::Stop {
                        close_members: stop.close_members,
                    },
                },
            },
        })
    }
}

pub(super) fn encode_team_reply(
    request_id: u64,
    result: &Result<TeamResponse, TeamError>,
) -> Result<TeamReply, String> {
    use team_reply::Result as Wire;
    use team_response::Response;
    Ok(TeamReply {
        request_id,
        result: Some(match result {
            Ok(response) => Wire::Ok(super::TeamResponse {
                response: Some(match response {
                    TeamResponse::Teams(teams) => Response::Teams(Teams {
                        teams: teams.iter().map(encode_team).collect(),
                    }),
                    TeamResponse::Team(team) => Response::Team(encode_team(team)),
                    TeamResponse::Done => Response::Done(super::Empty {}),
                    TeamResponse::Run(run) => Response::Run(encode_status(run)),
                    TeamResponse::Member {
                        run,
                        tab,
                        member,
                        warnings,
                    } => Response::Member(TeamMemberStarted {
                        run: run.as_bytes().to_vec(),
                        tab: tab.as_u64(),
                        member: Some(encode_member(member)),
                        warnings: warnings.clone(),
                    }),
                    TeamResponse::Sent { run, recipients } => Response::Sent(TeamSent {
                        run: run.as_bytes().to_vec(),
                        recipients: recipients.clone(),
                    }),
                    TeamResponse::Log { run, entries } => Response::Log(TeamLog {
                        run: run.as_bytes().to_vec(),
                        entries: encode_entries(entries)?,
                    }),
                }),
            }),
            Err(error) => Wire::Err(super::TeamError {
                code: error.code.clone(),
                message: error.message.clone(),
            }),
        }),
    })
}

pub(super) fn decode_team_reply(reply: TeamReply) -> WireResult<Result<TeamResponse, TeamError>> {
    use team_reply::Result as Wire;
    use team_response::Response;
    Ok(match member(reply.result)? {
        Wire::Ok(response) => Ok(match member(response.response)? {
            Response::Teams(teams) => {
                bounded(teams.teams.len(), MAX_LOG_ENTRIES, "Teams")?;
                TeamResponse::Teams(
                    teams
                        .teams
                        .into_iter()
                        .map(decode_team)
                        .collect::<WireResult<_>>()?,
                )
            }
            Response::Team(team) => TeamResponse::Team(decode_team(team)?),
            Response::Done(_) => TeamResponse::Done,
            Response::Run(run) => TeamResponse::Run(decode_status(run)?),
            Response::Member(started) => TeamResponse::Member {
                run: decode_run_id(started.run)?,
                tab: TabId::from_u64(started.tab),
                member: decode_member(required(started.member, "member")?)?,
                warnings: started.warnings,
            },
            Response::Sent(sent) => TeamResponse::Sent {
                run: decode_run_id(sent.run)?,
                recipients: sent.recipients,
            },
            Response::Log(log) => TeamResponse::Log {
                run: decode_run_id(log.run)?,
                entries: decode_entries(log.entries)?,
            },
        }),
        Wire::Err(error) => Err(TeamError {
            code: error.code,
            message: error.message,
        }),
    })
}

pub(super) fn encode_team_log_update(
    update: &TeamLogUpdate,
) -> Result<super::TeamLogUpdate, String> {
    Ok(super::TeamLogUpdate {
        workspace: update.workspace.as_u64(),
        run: update.run.as_ref().map(encode_status),
        entries: encode_entries(&update.entries)?,
        reset: update.reset,
    })
}

pub(super) fn decode_team_log_update(update: super::TeamLogUpdate) -> WireResult<TeamLogUpdate> {
    Ok(TeamLogUpdate {
        workspace: WorkspaceId::from_u64(update.workspace),
        run: update.run.map(decode_status).transpose()?,
        entries: decode_entries(update.entries)?,
        reset: update.reset,
    })
}

/// A Team as the Server keeps it in its database.
pub fn encode_team_record(team: &Team) -> Vec<u8> {
    encode_team(team).encode_to_vec()
}

pub fn decode_team_record(bytes: &[u8]) -> Result<Team, String> {
    super::Team::decode(bytes)
        .map_err(|error| error.to_string())
        .and_then(|team| decode_team(team).map_err(|error| error.to_string()))
}

/// A Team run as the Server keeps it in its database.
pub fn encode_team_run_record(run: &TeamRunRecord) -> Result<Vec<u8>, String> {
    Ok(super::TeamRunRecord {
        id: run.id.as_bytes().to_vec(),
        team: Some(encode_team(&run.team)),
        workspace: run.workspace.as_u64(),
        task: run.task.map(|task| task.as_bytes().to_vec()),
        requester: run.requester.map(PaneId::as_u64),
        members: run
            .members
            .iter()
            .map(|member| TeamMemberRecord {
                name: member.name.clone(),
                role: member.role.clone(),
                pane: member.pane.as_u64(),
                queue: member.queue.clone(),
            })
            .collect(),
        log: encode_entries(&run.log)?,
        ended: run.ended,
        numbers: run
            .numbers
            .iter()
            .map(|(role, number)| (role.clone(), *number))
            .collect(),
        requester_queue: run.requester_queue.clone(),
        tabs: run.tabs.iter().map(|tab| tab.as_u64()).collect(),
    }
    .encode_to_vec())
}

pub fn decode_team_run_record(bytes: &[u8]) -> Result<TeamRunRecord, String> {
    let run = super::TeamRunRecord::decode(bytes).map_err(|error| error.to_string())?;
    let decode = || -> WireResult<TeamRunRecord> {
        Ok(TeamRunRecord {
            id: decode_run_id(run.id)?,
            team: decode_team(required(run.team, "team")?)?,
            workspace: WorkspaceId::from_u64(run.workspace),
            task: run.task.map(decode_task_id).transpose()?,
            requester: run.requester.map(PaneId::from_u64),
            members: run
                .members
                .into_iter()
                .map(|member| MemberRecord {
                    name: member.name,
                    role: member.role,
                    pane: PaneId::from_u64(member.pane),
                    queue: member.queue,
                })
                .collect(),
            log: decode_entries(run.log)?,
            ended: run.ended,
            numbers: run.numbers.into_iter().collect(),
            requester_queue: run.requester_queue,
            tabs: run.tabs.into_iter().map(TabId::from_u64).collect(),
        })
    };
    decode().map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::AgentKind;

    fn team() -> Team {
        Team {
            id: Some(TeamId::from_u128(7)),
            name: "全栈小队".into(),
            description: "a lead and some hands".into(),
            max_members: 8,
            roles: vec![
                Role {
                    name: "lead".into(),
                    agent: AgentKind::Claude,
                    description: "splits the work".into(),
                    prompt: "You lead.".into(),
                    leader: true,
                },
                Role {
                    name: "dev".into(),
                    agent: AgentKind::Codex,
                    description: "writes one part".into(),
                    prompt: "You write.".into(),
                    leader: false,
                },
            ],
        }
    }

    #[test]
    fn a_team_and_a_run_survive_their_records() {
        assert_eq!(
            decode_team_record(&encode_team_record(&team())).unwrap(),
            team()
        );
        let run = TeamRunRecord {
            id: TeamRunId::from_u128(9),
            team: team(),
            workspace: WorkspaceId::from_u64(3),
            task: Some(TaskId::from_u128(11)),
            requester: Some(PaneId::from_u64(4)),
            members: vec![MemberRecord {
                name: "lead-1".into(),
                role: "lead".into(),
                pane: PaneId::from_u64(5),
                queue: vec![2],
            }],
            log: vec![
                TeamLogEntry {
                    id: 1,
                    at: 1_700_000_000_000,
                    event: TeamLogEvent::Started {
                        team: "全栈小队".into(),
                    },
                },
                TeamLogEntry {
                    id: 2,
                    at: 1_700_000_000_500,
                    event: TeamLogEvent::Message(TeamMessage {
                        from: "requester".into(),
                        to: "leader".into(),
                        text: "go".into(),
                        file: None,
                        deliveries: vec![
                            Delivery {
                                recipient: "lead-1".into(),
                                state: DeliveryState::Waiting,
                            },
                            Delivery {
                                recipient: "dev-1".into(),
                                state: DeliveryState::Delivered { at: 5 },
                            },
                        ],
                    }),
                },
            ],
            ended: false,
            numbers: [("lead".to_owned(), 1)].into(),
            requester_queue: vec![],
            tabs: vec![TabId::from_u64(6)],
        };
        assert_eq!(
            decode_team_run_record(&encode_team_run_record(&run).unwrap()).unwrap(),
            run
        );
    }

    #[test]
    fn every_command_and_reply_round_trips() {
        let commands = [
            TeamCommand::List,
            TeamCommand::Set { team: team() },
            TeamCommand::Start {
                team: "x".into(),
                workspace: Some(WorkspaceId::from_u64(1)),
                message: Some("hi".into()),
                caller: Some(PaneId::from_u64(2)),
            },
            TeamCommand::Run {
                target: RunTarget::Run(TeamRunId::from_u128(3)),
                caller: None,
                action: RunAction::Send {
                    to: "dev".into(),
                    message: "do it".into(),
                },
            },
            TeamCommand::Run {
                target: RunTarget::Caller,
                caller: Some(PaneId::from_u64(2)),
                action: RunAction::Stop {
                    close_members: true,
                },
            },
        ];
        for command in commands {
            let wire = super::super::TeamCommand::try_from(&command).unwrap();
            assert_eq!(TeamCommand::try_from(wire).unwrap(), command);
        }
        let reply: Result<TeamResponse, TeamError> = Ok(TeamResponse::Member {
            run: TeamRunId::from_u128(3),
            tab: TabId::from_u64(4),
            member: MemberStatus {
                name: "dev-2".into(),
                role: "dev".into(),
                agent: AgentKind::Codex,
                pane: PaneId::from_u64(5),
                leader: false,
                state: AgentState::Working,
                queued: 1,
            },
            warnings: vec!["hooks".into()],
        });
        let wire = encode_team_reply(1, &reply).unwrap();
        assert_eq!(decode_team_reply(wire).unwrap(), reply);
    }
}
