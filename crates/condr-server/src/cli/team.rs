//! `condr team`: the Device's Teams (ADR 0082), and the group chats they work in (ADR 0120).
//! Run in a Pane, a command means the group chat that is the Pane's own, which the Server
//! finds; that Pane is also who starts one, writes in it and brings in.

use super::chat::{caller, sender_info};
use super::*;
use condr_core::chat::{MessageId, MessagePart, plain_text};
use condr_core::group::{GroupEntry, GroupEntryContent, GroupMemberState, GroupPause, GroupQueued};
use condr_core::protocol::{
    GroupMemberAdd, GroupMemberRemove, GroupPageRequest, GroupRequest, GroupResponse, GroupSend,
    GroupStart, GroupStatus, GroupTarget, TeamRequest as Request, TeamResponse, kind,
};
use condr_core::{Role, RoleSettings, Team, TeamId};
use std::io::Read as _;

#[derive(Subcommand)]
pub(crate) enum TeamCommand {
    /// List the Device's Teams, their Roles without prompts
    List,
    /// Show a Team as JSON, every Role's prompt included; `set` takes the same JSON
    Get { team: String },
    /// Create a Team from JSON, or replace the one its `team` id names
    Set {
        /// A file, or `-` for stdin
        #[arg(long, value_name = "PATH")]
        file: PathBuf,
    },
    /// Delete a Team; its group chats stay
    Delete { team: String },
    /// Open a group chat with the Team in a new Tab, and say something in it
    Start {
        team: String,
        #[command(flatten)]
        message: Message,
        /// The Workspace; inside a Pane, the Pane's
        #[arg(long, value_name = "ID")]
        workspace: Option<u64>,
    },
    /// Say something in the group chat; the Leader gets it unless someone is named
    Send {
        #[command(flatten)]
        message: Message,
        /// A Member, `leader`, `all`, `requester` or `user`, as an @ in the text would
        #[arg(long, value_name = "NAME")]
        to: Vec<String>,
        /// The entry it answers, by its id in the log
        #[arg(long, value_name = "ENTRY")]
        reply: Option<u64>,
        #[command(flatten)]
        group: Group,
    },
    /// What was said and done in the group chat, oldest first
    Log {
        /// How many of the last entries
        #[arg(long, value_name = "N", default_value_t = 50)]
        last: u32,
        #[command(flatten)]
        group: Group,
    },
    /// The Members, what each does, and what waits
    Status {
        #[command(flatten)]
        group: Group,
    },
    /// Bring in or remove a Member
    #[command(subcommand)]
    Member(MemberCommand),
    /// Interrupt every Member
    Stop {
        #[command(flatten)]
        group: Group,
    },
    /// Let a paused group chat go on
    Continue {
        #[command(flatten)]
        group: Group,
    },
}

#[derive(Subcommand)]
pub(crate) enum MemberCommand {
    /// Bring in one more Member of a Role, and say something to it
    Add {
        role: String,
        #[command(flatten)]
        message: Message,
        #[command(flatten)]
        group: Group,
    },
    /// Remove a Member; its conversation stays with its agent CLI
    Remove {
        member: String,
        #[command(flatten)]
        group: Group,
    },
}

#[derive(clap::Args)]
pub(crate) struct Group {
    /// The group chat's Pane; inside a Pane, the one it is a Member of, else the one it
    /// opened, else its Workspace's only one
    #[arg(long = "group", value_name = "PANE")]
    pane: Option<u64>,
}

impl Group {
    fn target(self, device: Option<&str>) -> GroupTarget {
        GroupTarget {
            group: self.pane.map(PaneId::from_u64),
            by: caller(device),
        }
    }
}

#[derive(clap::Args)]
#[group(multiple = false)]
pub(crate) struct Message {
    text: Option<String>,
    /// Read the text from a file, or `-` for stdin
    #[arg(long, value_name = "PATH")]
    message_file: Option<PathBuf>,
}

impl Message {
    fn read(self) -> Result<Option<String>, CliError> {
        self.message_file
            .map_or(Ok(self.text), |path| read(path).map(Some))
    }
}

/// The text of a file, or of stdin for `-`.
fn read(path: PathBuf) -> Result<String, CliError> {
    if path.as_os_str() != "-" {
        return Ok(std::fs::read_to_string(path)?);
    }
    let mut text = String::new();
    io::stdin().read_to_string(&mut text)?;
    Ok(text)
}

pub(crate) fn run_team(device: Option<&str>, command: TeamCommand) -> i32 {
    run(device, |client| team(client, device, command))
}

/// An older Server, or one built without Teams, fails it as `unsupported` (ADR 0082).
fn answered<T>(response: Result<T, condr_core::protocol::Failure>) -> Result<T, CliError> {
    response.map_err(|failure| {
        if failure.is(kind::UNSUPPORTED) {
            let why = "this Server has no such Teams: it predates them or was built without them";
            CliError::new("feature_unavailable", why)
        } else {
            failure.into()
        }
    })
}

fn request(client: &mut ClientConnection, request: Request) -> Result<TeamResponse, CliError> {
    answered(client.team(request)?)
}

fn in_group(
    client: &mut ClientConnection,
    request: GroupRequest,
) -> Result<GroupResponse, CliError> {
    answered(client.group(request)?)
}

fn unexpected() -> CliError {
    CliError::new("unexpected_response", "the Server answered another request")
}

fn team_info(team: &Team) -> Value {
    json!({
        "team": team.id.map(|id| id.to_string()),
        "name": team.name,
        "description": team.description,
        "max_members": team.max_members,
        "roles": team.roles.iter().map(|role| json!({
            "name": role.name,
            "agent": role.agent.id(),
            "description": role.description,
            "prompt": role.prompt,
            "leader": role.leader,
            "mode": role.settings.mode,
            "model": role.settings.model,
            "effort": role.settings.effort,
            "speed": role.settings.speed,
            "ultracode": role.settings.ultracode,
        })).collect::<Vec<_>>(),
    })
}

fn invalid(message: impl Into<String>) -> CliError {
    CliError::new(kind::INVALID_TEAM, message)
}

/// A Team from `get`'s JSON; the Server checks the rest of its rules.
fn parse_team(value: &Value) -> Result<Team, CliError> {
    let text = |value: &Value, field: &str| -> Result<String, CliError> {
        match value.get(field) {
            None | Some(Value::Null) => Ok(String::new()),
            Some(Value::String(text)) => Ok(text.clone()),
            Some(_) => Err(invalid(format!("{field} is not text"))),
        }
    };
    let roles = value
        .get("roles")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("roles is not a list"))?
        .iter()
        .map(|role| {
            let agent = text(role, "agent")?;
            let set = |field: &str| -> Result<Option<String>, CliError> {
                Ok(Some(text(role, field)?).filter(|value| !value.is_empty()))
            };
            Ok(Role {
                name: text(role, "name")?,
                agent: AgentKind::parse_label(&agent)
                    .ok_or_else(|| invalid(format!("unknown agent kind {agent:?}")))?,
                description: text(role, "description")?,
                prompt: text(role, "prompt")?,
                leader: role.get("leader").and_then(Value::as_bool).unwrap_or(false),
                settings: RoleSettings {
                    mode: set("mode")?,
                    model: set("model")?,
                    effort: set("effort")?,
                    speed: set("speed")?,
                    ultracode: role.get("ultracode").and_then(Value::as_bool),
                },
            })
        })
        .collect::<Result<_, CliError>>()?;
    Ok(Team {
        id: match value.get("team") {
            None | Some(Value::Null) => None,
            Some(Value::String(id)) => Some(
                id.parse::<TeamId>()
                    .map_err(|_| invalid(format!("{id} is not a Team id")))?,
            ),
            Some(_) => return Err(invalid("team is not an id")),
        },
        name: text(value, "name")?,
        description: text(value, "description")?,
        max_members: match value.get("max_members") {
            None | Some(Value::Null) => condr_core::DEFAULT_TEAM_MEMBERS,
            Some(number) => number
                .as_u64()
                .and_then(|number| u32::try_from(number).ok())
                .ok_or_else(|| invalid("max_members is not a number"))?,
        },
        roles,
    })
}

fn member_info(member: &GroupMemberState) -> Value {
    json!({
        "name": member.name,
        "role": member.role,
        "agent": member.agent.id(),
        "pane": member.pane.as_u64(),
        "leader": member.leader,
        "agent_status": member.state.name(),
        "detail": member.detail,
        "waiting": member.waiting,
    })
}

fn group_info(status: &GroupStatus) -> Value {
    let state = &status.state;
    json!({
        "group": status.group.as_u64(),
        "workspace": status.workspace.as_u64(),
        "team": state.team,
        "requester": state.requester.map(PaneId::as_u64),
        "paused": state.paused.map(|paused| match paused {
            GroupPause::Wakes => "wakes",
            GroupPause::Restarted => "restarted",
            GroupPause::Stopped => "stopped",
        }),
        "members": state.members.iter().map(member_info).collect::<Vec<_>>(),
        "roles": state.roles.iter().map(|role| json!({
            "name": role.name,
            "agent": role.agent.id(),
            "description": role.description,
        })).collect::<Vec<_>>(),
        "max_members": state.max_members,
        "queue": state.queue.iter().map(queued_info).collect::<Vec<_>>(),
    })
}

fn queued_info(queued: &GroupQueued) -> Value {
    json!({
        "at": queued.at,
        "from": sender_info(&queued.message.from),
        "to": queued.message.to,
        "text": plain_text(&queued.message.parts),
    })
}

fn entry_info(entry: &GroupEntry) -> Value {
    let mut info = json!({ "id": entry.id, "at": entry.at });
    let event = match &entry.content {
        GroupEntryContent::Message(message) => json!({
            "event": "message",
            "from": sender_info(&message.from),
            "pane": message.pane.map(PaneId::as_u64),
            "to": message.to,
            "reply": message.reply.as_ref().map(|reply| reply.entry),
            "text": plain_text(&message.parts),
            "undelivered": message.undelivered,
        }),
        GroupEntryContent::Joined { member, role } => json!({
            "event": "joined", "member": member, "role": role,
        }),
        GroupEntryContent::Left { member } => json!({ "event": "left", "member": member }),
        GroupEntryContent::Answered {
            member,
            request,
            outcome,
            by,
        } => json!({
            "event": "answered", "member": member, "request": request, "outcome": outcome,
            "by": sender_info(by),
        }),
        GroupEntryContent::Silent { member } => json!({ "event": "silent", "member": member }),
        GroupEntryContent::Failed { member, detail } => json!({
            "event": "failed", "member": member, "detail": detail,
        }),
        GroupEntryContent::Stopped { member, by } => json!({
            "event": "stopped", "member": member, "by": by.as_ref().map(sender_info),
        }),
        GroupEntryContent::Unknown => json!({ "event": "unknown" }),
    };
    if let (Value::Object(info), Value::Object(event)) = (&mut info, event) {
        info.extend(event);
    }
    info
}

fn message(target: GroupTarget, text: String, to: Vec<String>) -> GroupSend {
    GroupSend {
        target,
        id: MessageId::from_uuid(uuid::Uuid::now_v7()),
        parts: vec![MessagePart::Text(text)],
        to,
        reply_to: None,
        steer: false,
    }
}

fn status(client: &mut ClientConnection, target: GroupTarget) -> Result<GroupStatus, CliError> {
    match in_group(client, GroupRequest::GetGroup(target))? {
        GroupResponse::GetGroup(status) => Ok(status),
        _ => Err(unexpected()),
    }
}

fn send(client: &mut ClientConnection, message: GroupSend) -> Result<Value, CliError> {
    match in_group(client, GroupRequest::SendGroupMessage(message))? {
        GroupResponse::SendGroupMessage(sent) => Ok(json!({
            "group": sent.group.as_u64(),
            "to": sent.to,
            "queued": sent.queued,
        })),
        _ => Err(unexpected()),
    }
}

fn team(
    client: &mut ClientConnection,
    device: Option<&str>,
    command: TeamCommand,
) -> Result<Value, CliError> {
    match command {
        TeamCommand::List => match request(client, Request::ListTeams(()))? {
            TeamResponse::ListTeams(teams) => Ok(json!({
                "teams": teams.iter().map(team_info).collect::<Vec<_>>()
            })),
            _ => Err(unexpected()),
        },
        TeamCommand::Get { team } => match request(client, Request::GetTeam(team))? {
            TeamResponse::GetTeam(team) => Ok(team_info(&team)),
            _ => Err(unexpected()),
        },
        TeamCommand::Set { file } => {
            let value: Value = serde_json::from_str(&read(file)?)
                .map_err(|error| invalid(format!("not JSON: {error}")))?;
            match request(client, Request::SetTeam(parse_team(&value)?))? {
                TeamResponse::SetTeam(team) => Ok(team_info(&team)),
                _ => Err(unexpected()),
            }
        }
        TeamCommand::Delete { team } => {
            request(client, Request::DeleteTeam(team))?;
            Ok(json!({ "ok": true }))
        }
        TeamCommand::Start {
            team,
            message: said,
            workspace,
        } => {
            let by = caller(device);
            let target = GroupTarget { group: None, by };
            let start = GroupRequest::StartGroup(GroupStart {
                team,
                workspace: workspace.map(WorkspaceId::from_u64),
                message: said.read()?.map(|text| message(target, text, Vec::new())),
                by,
            });
            let started = match in_group(client, start)? {
                GroupResponse::StartGroup(started) => started,
                _ => return Err(unexpected()),
            };
            let mut info = group_info(&status(client, GroupTarget::of(started.group, by))?);
            info["tab"] = started.tab.as_u64().into();
            Ok(info)
        }
        TeamCommand::Send {
            message: said,
            to,
            reply,
            group,
        } => {
            let text = said.read()?.ok_or_else(|| {
                CliError::new(kind::INVALID_MESSAGE, "give the text or --message-file")
            })?;
            let message = GroupSend {
                reply_to: reply,
                ..message(group.target(device), text, to)
            };
            send(client, message)
        }
        TeamCommand::Log { last, group } => {
            let page = GroupRequest::GetGroupEntries(GroupPageRequest {
                target: group.target(device),
                before: None,
                limit: last,
            });
            match in_group(client, page)? {
                GroupResponse::GetGroupEntries(page) => Ok(json!({
                    "entries": page.entries.iter().map(entry_info).collect::<Vec<_>>(),
                    "earlier": page.earlier,
                })),
                _ => Err(unexpected()),
            }
        }
        TeamCommand::Status { group } => {
            status(client, group.target(device)).map(|status| group_info(&status))
        }
        TeamCommand::Member(MemberCommand::Add {
            role,
            message: said,
            group,
        }) => {
            let target = group.target(device);
            let text = said.read()?;
            let add = GroupRequest::AddGroupMember(GroupMemberAdd { target, role });
            let member = match in_group(client, add)? {
                GroupResponse::AddGroupMember(member) => member,
                _ => return Err(unexpected()),
            };
            if let Some(text) = text {
                send(client, message(target, text, vec![member.name.clone()]))?;
            }
            Ok(member_info(&member))
        }
        TeamCommand::Member(MemberCommand::Remove { member, group }) => {
            let target = group.target(device);
            let remove = GroupMemberRemove { target, member };
            in_group(client, GroupRequest::RemoveGroupMember(remove))?;
            Ok(json!({ "ok": true }))
        }
        TeamCommand::Stop { group } => {
            in_group(client, GroupRequest::StopGroup(group.target(device)))?;
            Ok(json!({ "ok": true }))
        }
        TeamCommand::Continue { group } => {
            in_group(client, GroupRequest::ContinueGroup(group.target(device)))?;
            Ok(json!({ "ok": true }))
        }
    }
}
