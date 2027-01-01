//! Teams on the wire, `TeamService`'s messages (ADR 0104), and the records a Server keeps of
//! them (ADR 0082).

use super::session::command_agent_kind;
use super::*;
use crate::protocol::calls::CallPayload;
use crate::protocol::{Failure, TeamReply, TeamRequest};
use crate::{
    MAX_ROLE_PROMPT_BYTES, MAX_TEAM_MEMBERS, MAX_TEAM_ROLES, Role, RoleSettings, Team, TeamId,
};
use prost::Message as _;

/// The most Teams a list carries; prost has materialized them already, and the frame limit
/// bounds that.
const MAX_TEAMS: usize = 100_000;

fn id_bytes<const N: usize>(bytes: Vec<u8>, what: &str) -> WireResult<[u8; N]> {
    <[u8; N]>::try_from(bytes.as_slice()).map_err(|_| malformed(format!("{what} is not {N} bytes")))
}

fn decode_team_id(bytes: Vec<u8>) -> WireResult<TeamId> {
    id_bytes(bytes, "a Team id").map(TeamId::from_bytes)
}

pub(super) fn encode_team(team: &Team) -> super::Team {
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
                mode: role.settings.mode.clone(),
                model: role.settings.model.clone(),
                effort: role.settings.effort.clone(),
                speed: role.settings.speed.clone(),
                ultracode: role.settings.ultracode,
            })
            .collect(),
    }
}

pub(super) fn decode_team(team: super::Team) -> WireResult<Team> {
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
                    settings: RoleSettings {
                        mode: role.mode,
                        model: role.model,
                        effort: role.effort,
                        speed: role.speed,
                        ultracode: role.ultracode,
                    },
                })
            })
            .collect::<WireResult<_>>()?,
    })
}

/// The flat `TeamCommand` a 0.3.3 peer sends for a `TeamService` Call, compat(0.3.3): each
/// member is the method's own request message, but a bare name for those that name only
/// their Team.
impl TryFrom<&TeamRequest> for super::TeamCommand {
    type Error = String;

    fn try_from(request: &TeamRequest) -> Result<Self, String> {
        use team_command::Command;
        Ok(Self {
            command: Some(match request {
                TeamRequest::ListTeams(()) => Command::List(super::Empty {}),
                TeamRequest::GetTeam(name) => Command::Get(name.clone()),
                TeamRequest::SetTeam(team) => Command::Set(encode_team(team)),
                TeamRequest::DeleteTeam(name) => Command::Delete(name.clone()),
            }),
        })
    }
}

impl TryFrom<super::TeamCommand> for TeamRequest {
    type Error = WireError;

    fn try_from(command: super::TeamCommand) -> WireResult<Self> {
        use team_command::Command;
        Ok(match member(command.command)? {
            Command::List(_) => Self::ListTeams(()),
            Command::Get(name) => Self::GetTeam(name),
            Command::Set(team) => Self::SetTeam(decode_team(team)?),
            Command::Delete(name) => Self::DeleteTeam(name),
        })
    }
}

pub(super) fn encode_team_reply(
    request_id: u64,
    result: &Result<TeamReply, Failure>,
) -> Result<super::TeamReply, String> {
    use team_reply::Result as Wire;
    use team_response::Response;
    Ok(super::TeamReply {
        request_id,
        result: Some(match result {
            Ok(response) => Wire::Ok(super::TeamResponse {
                response: Some(match response {
                    TeamReply::Teams(teams) => Response::Teams(teams.to_wire()?),
                    TeamReply::Team(team) => Response::Team(encode_team(team)),
                    TeamReply::Done => Response::Done(super::Empty {}),
                }),
            }),
            Err(failure) => Wire::Err(super::TeamError {
                code: failure.kind.clone(),
                message: failure.message.clone(),
            }),
        }),
    })
}

pub(super) fn decode_team_reply(reply: super::TeamReply) -> WireResult<Result<TeamReply, Failure>> {
    use team_reply::Result as Wire;
    use team_response::Response;
    Ok(match member(reply.result)? {
        Wire::Ok(response) => Ok(match member(response.response)? {
            Response::Teams(teams) => TeamReply::Teams(CallPayload::from_wire(teams)?),
            Response::Team(team) => TeamReply::Team(decode_team(team)?),
            Response::Done(_) => TeamReply::Done,
        }),
        Wire::Err(error) => Err(Failure::new(&error.code, error.message)),
    })
}

// `TeamService`'s messages (ADR 0104).

impl CallPayload for Team {
    type Wire = super::Team;

    fn to_wire(&self) -> Result<super::Team, String> {
        Ok(encode_team(self))
    }

    fn from_wire(wire: super::Team) -> WireResult<Self> {
        decode_team(wire)
    }
}

impl CallPayload for Vec<Team> {
    type Wire = Teams;

    fn to_wire(&self) -> Result<Teams, String> {
        Ok(Teams {
            teams: self.iter().map(encode_team).collect(),
        })
    }

    fn from_wire(wire: Teams) -> WireResult<Self> {
        bounded(wire.teams.len(), MAX_TEAMS, "Teams")?;
        wire.teams.into_iter().map(decode_team).collect()
    }
}

impl CallPayload for String {
    type Wire = TeamName;

    fn to_wire(&self) -> Result<TeamName, String> {
        Ok(TeamName { name: self.clone() })
    }

    fn from_wire(wire: TeamName) -> WireResult<Self> {
        Ok(wire.name)
    }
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
                    settings: RoleSettings {
                        mode: Some("plan".into()),
                        model: Some("opus".into()),
                        effort: Some("high".into()),
                        speed: Some("fast".into()),
                        ultracode: Some(true),
                    },
                },
                Role {
                    name: "dev".into(),
                    agent: AgentKind::Codex,
                    description: "writes one part".into(),
                    prompt: "You write.".into(),
                    leader: false,
                    settings: RoleSettings::default(),
                },
            ],
        }
    }

    #[test]
    fn a_team_survives_its_record() {
        assert_eq!(
            decode_team_record(&encode_team_record(&team())).unwrap(),
            team()
        );
    }

    #[test]
    fn every_flat_request_and_reply_round_trips() {
        let requests = [
            TeamRequest::ListTeams(()),
            TeamRequest::GetTeam("x".into()),
            TeamRequest::SetTeam(team()),
            TeamRequest::DeleteTeam("x".into()),
        ];
        for request in requests {
            let wire = super::super::TeamCommand::try_from(&request).unwrap();
            assert_eq!(TeamRequest::try_from(wire).unwrap(), request);
        }
        let reply: Result<TeamReply, Failure> = Ok(TeamReply::Team(team()));
        let wire = encode_team_reply(1, &reply).unwrap();
        assert_eq!(decode_team_reply(wire).unwrap(), reply);
        let refused = Err(Failure::new(
            crate::protocol::kind::TEAM_NOT_FOUND,
            "no Team",
        ));
        let wire = encode_team_reply(2, &refused).unwrap();
        assert_eq!(decode_team_reply(wire).unwrap(), refused);
    }
}
