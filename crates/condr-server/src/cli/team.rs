//! `condr team` (ADR 0082): the Device's Teams, and the Team run in a Workspace. Run in a
//! Pane, a command means the run its Pane is a Member of, else its Workspace's; that Pane
//! is also who starts, sends and brings in.

use super::*;
use condr_core::protocol::{
    TeamLog, TeamMemberStarted, TeamRequest as Request, TeamResponse, TeamRunRequest,
    TeamRunResponse, TeamSent, TeamStart, kind,
};
use condr_core::{
    DeliveryState, MemberStatus, Role, RunAction, RunTarget, Team, TeamId, TeamLogEntry,
    TeamLogEvent, TeamRunId, TeamRunStatus,
};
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
    /// Delete a Team; its runs go on
    Delete { team: String },
    /// Start a Team run: its Leader in a new Tab, the Team log beside it
    Start {
        team: String,
        #[command(flatten)]
        message: Message,
        /// The Workspace; inside a Pane, the Pane's
        #[arg(long, value_name = "ID")]
        workspace: Option<u64>,
    },
    /// The run's Members, their Agents' states and the messages waiting for them
    Status {
        #[command(flatten)]
        run: Run,
    },
    /// Bring in or remove a Member
    #[command(subcommand)]
    Member(MemberCommand),
    /// Send a message to a Member, every Member of a Role, `leader` or `requester`
    Send {
        to: String,
        #[command(flatten)]
        message: Message,
        #[command(flatten)]
        run: Run,
    },
    /// Every message of the run, with who it reached
    Log {
        #[command(flatten)]
        run: Run,
    },
    /// End the run: nothing more is delivered; its Panes stay
    Stop {
        /// Also close every Member's Pane but the Leader's
        #[arg(long)]
        close_members: bool,
        #[command(flatten)]
        run: Run,
    },
}

#[derive(Subcommand)]
pub(crate) enum MemberCommand {
    /// Bring in a Member of a Role, in a Pane of its own, with an assignment
    Add {
        role: String,
        #[command(flatten)]
        message: Message,
        #[command(flatten)]
        run: Run,
    },
    /// Close a Member's Pane
    Remove {
        member: String,
        #[command(flatten)]
        run: Run,
    },
}

/// Which run: the one named, else the Workspace's, else the calling Pane's.
#[derive(clap::Args)]
#[group(multiple = false)]
pub(crate) struct Run {
    /// A Team run's id
    #[arg(long = "run", value_name = "ID")]
    id: Option<TeamRunId>,
    /// The Workspace's current or last run
    #[arg(long, value_name = "ID")]
    workspace: Option<u64>,
}

impl Run {
    fn target(self) -> RunTarget {
        match (self.id, self.workspace) {
            (Some(id), _) => RunTarget::Run(id),
            (None, Some(id)) => RunTarget::Workspace(WorkspaceId::from_u64(id)),
            (None, None) => RunTarget::Caller,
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
        Ok(match self.message_file {
            Some(path) if path.as_os_str() == "-" => {
                let mut text = String::new();
                io::stdin().read_to_string(&mut text)?;
                Some(text)
            }
            Some(path) => Some(std::fs::read_to_string(path)?),
            None => self.text,
        })
    }
}

pub(crate) fn run_team(device: Option<&str>, command: TeamCommand) -> i32 {
    run(device, |client| team(client, device, command))
}

/// The Pane this runs in, when it runs in one of this Device's Panes.
fn caller(device: Option<&str>) -> Option<PaneId> {
    super::pane::caller_pane(device).ok().map(PaneId::from_u64)
}

/// One Team Call; an older Server, or one built without Teams, fails it as `unsupported`
/// (ADR 0082).
fn request(client: &mut ClientConnection, request: Request) -> Result<TeamResponse, CliError> {
    match client.team(request)? {
        Ok(response) => Ok(response),
        Err(failure) if failure.is(kind::UNSUPPORTED) => Err(CliError::new(
            "feature_unavailable",
            "this Server keeps no Teams: it predates them or was built without them",
        )),
        Err(failure) => Err(CliError {
            code: failure.kind,
            message: failure.message,
            step: None,
        }),
    }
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
            Ok(Role {
                name: text(role, "name")?,
                agent: AgentKind::parse_label(&agent)
                    .ok_or_else(|| invalid(format!("unknown agent kind {agent:?}")))?,
                description: text(role, "description")?,
                prompt: text(role, "prompt")?,
                leader: role.get("leader").and_then(Value::as_bool).unwrap_or(false),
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

fn member_info(member: &MemberStatus) -> Value {
    json!({
        "name": member.name,
        "role": member.role,
        "agent": member.agent.id(),
        "pane": member.pane.as_u64(),
        "leader": member.leader,
        "agent_status": member.state.name(),
        "queued": member.queued,
    })
}

fn run_info(run: &TeamRunStatus) -> Value {
    json!({
        "run": run.id.to_string(),
        "team": run.team,
        "workspace": run.workspace.as_u64(),
        "task": run.task.map(|task| task.to_string()),
        "requester": run.requester.map(PaneId::as_u64),
        "ended": run.ended,
        "members": run.members.iter().map(member_info).collect::<Vec<_>>(),
    })
}

fn entry_info(entry: &TeamLogEntry) -> Value {
    let mut info = json!({ "id": entry.id, "at": entry.at });
    let event = match &entry.event {
        TeamLogEvent::Started { team } => json!({ "event": "started", "team": team }),
        TeamLogEvent::Joined { member, role, pane } => json!({
            "event": "joined", "member": member, "role": role, "pane": pane.as_u64(),
        }),
        TeamLogEvent::Left { member } => json!({ "event": "left", "member": member }),
        TeamLogEvent::Message(message) => json!({
            "event": "message",
            "from": message.from,
            "to": message.to,
            "text": message.text,
            "file": message.file,
            "deliveries": message.deliveries.iter().map(|delivery| json!({
                "recipient": delivery.recipient,
                "state": match delivery.state {
                    DeliveryState::Waiting => "waiting",
                    DeliveryState::Delivered { .. } => "delivered",
                    DeliveryState::Undelivered => "undelivered",
                },
                "at": match delivery.state {
                    DeliveryState::Delivered { at } => Some(at),
                    _ => None,
                },
            })).collect::<Vec<_>>(),
        }),
        TeamLogEvent::Ended => json!({ "event": "ended" }),
    };
    if let (Value::Object(info), Value::Object(event)) = (&mut info, event) {
        info.extend(event);
    }
    info
}

fn run_request(
    client: &mut ClientConnection,
    device: Option<&str>,
    run: Run,
    action: RunAction,
) -> Result<TeamRunResponse, CliError> {
    let request = Request::ActOnTeamRun(TeamRunRequest {
        target: run.target(),
        caller: caller(device),
        action,
    });
    match self::request(client, request)? {
        TeamResponse::ActOnTeamRun(response) => Ok(response),
        _ => Err(unexpected()),
    }
}

/// The Leader or Member a request started, with where it went.
fn started(started: TeamMemberStarted) -> Value {
    let TeamMemberStarted {
        run,
        tab,
        member,
        warnings,
    } = started;
    json!({
        "run": run.to_string(),
        "tab": tab.as_u64(),
        "member": member_info(&member),
        "warnings": warnings,
    })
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
            let text = if file.as_os_str() == "-" {
                let mut text = String::new();
                io::stdin().read_to_string(&mut text)?;
                text
            } else {
                std::fs::read_to_string(file)?
            };
            let value: Value = serde_json::from_str(&text)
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
            message,
            workspace,
        } => {
            let start = Request::StartTeam(TeamStart {
                team,
                workspace: workspace.map(WorkspaceId::from_u64),
                message: message.read()?,
                caller: caller(device),
            });
            match request(client, start)? {
                TeamResponse::StartTeam(member) => Ok(started(member)),
                _ => Err(unexpected()),
            }
        }
        TeamCommand::Status { run } => match run_request(client, device, run, RunAction::Status)? {
            TeamRunResponse::Run(run) => Ok(run_info(&run)),
            _ => Err(unexpected()),
        },
        TeamCommand::Member(MemberCommand::Add { role, message, run }) => {
            let message = message.read()?;
            match run_request(client, device, run, RunAction::AddMember { role, message })? {
                TeamRunResponse::Member(member) => Ok(started(member)),
                _ => Err(unexpected()),
            }
        }
        TeamCommand::Member(MemberCommand::Remove { member, run }) => {
            run_request(client, device, run, RunAction::RemoveMember { member })?;
            Ok(json!({ "ok": true }))
        }
        TeamCommand::Send { to, message, run } => {
            let message = message.read()?.ok_or_else(|| {
                CliError::new(kind::INVALID_MESSAGE, "give the text or --message-file")
            })?;
            match run_request(client, device, run, RunAction::Send { to, message })? {
                TeamRunResponse::Sent(TeamSent { run, recipients }) => Ok(json!({
                    "run": run.to_string(),
                    "recipients": recipients,
                })),
                _ => Err(unexpected()),
            }
        }
        TeamCommand::Log { run } => match run_request(client, device, run, RunAction::Log)? {
            TeamRunResponse::Log(TeamLog { run, entries }) => Ok(json!({
                "run": run.to_string(),
                "entries": entries.iter().map(entry_info).collect::<Vec<_>>(),
            })),
            _ => Err(unexpected()),
        },
        TeamCommand::Stop { close_members, run } => {
            match run_request(client, device, run, RunAction::Stop { close_members })? {
                TeamRunResponse::Run(run) => Ok(run_info(&run)),
                _ => Err(unexpected()),
            }
        }
    }
}
