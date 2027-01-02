use super::*;
use condr_core::chat::{FAST_SPEED, RequestAnswer, STANDARD_SPEED};
use condr_core::protocol::{ChatChange, Failure, MAX_AGENT_WAIT_MS, kind};

const DEFAULT_AGENT_WAIT_MS: u64 = 120_000;

#[derive(Subcommand)]
pub(crate) enum AgentCommand {
    /// List native agent CLIs available on the Server's PATH
    Available,
    /// List the agents in Panes; `.chat` is null for one in a terminal, else holds how many
    /// messages are `queued` and why the queue is `paused`
    List,
    /// Start a named agent in an existing idle shell and wait until it is ready
    Start {
        name: String,
        #[arg(long)]
        kind: String,
        #[arg(long)]
        pane: u64,
        /// As a Chat, which takes the terminal's place in the Pane
        #[arg(long)]
        chat: bool,
        /// Consent to the hooks and MCP servers the folder brings, which the agent then
        /// remembers; without it an untrusted folder is `folder_not_trusted`
        #[arg(long, requires = "chat")]
        trust_folder: bool,
        /// Go on with this past conversation (see `agent sessions`) in its own folder
        #[arg(long, value_name = "SESSION_ID")]
        resume: Option<String>,
        /// Go on in the Pane's directory instead, as when the conversation's folder is gone
        #[arg(long, requires = "resume")]
        here: bool,
        #[arg(long, default_value_t = 30_000)]
        timeout: u64,
        /// The terminal CLI's own arguments
        #[arg(last = true, conflicts_with = "chat")]
        args: Vec<String>,
    },
    /// Send a prompt to an agent; optionally wait for what comes of it
    ///
    /// An agent in a terminal must be at its prompt, and --wait returns its settled state.
    ///
    /// An agent in a Chat takes a message at any time: `.message_id` names it, and `.status`
    /// says whether it was `delivered` or `queued` behind `.ahead` others. --wait waits for
    /// that message's own turn: `.outcome` is `completed`, `interrupted`, `failed`, `lost` or
    /// `unknown`, with its `.answer`; `blocked`, with the whole `.requests` it waits on; or
    /// `timeout`, which leaves the message queued or its turn going on.
    Prompt {
        target: String,
        text: String,
        /// Send it into the turn under way instead of queueing it (Chats only)
        #[arg(long)]
        steer: bool,
        /// Send it in the place of a message, by its `.id` in `agent read`: the conversation
        /// goes back to before that one, and the files stay as they are (Chats only)
        #[arg(long, value_name = "MESSAGE", conflicts_with = "steer")]
        replace: Option<String>,
        /// With --replace: end the commands the agent left running, without which it is
        /// refused as `other_processes`
        #[arg(long, requires = "replace")]
        end_processes: bool,
        #[arg(long)]
        wait: bool,
        /// The states to wait for (terminals only)
        #[arg(long = "until", requires = "wait")]
        until: Vec<String>,
        /// Milliseconds, at most 300000 [default: 120000]
        // Refused here: a wait the Server refuses comes after the message was sent.
        #[arg(long, requires = "wait", value_parser = clap::value_parser!(u64).range(..=MAX_AGENT_WAIT_MS))]
        timeout: Option<u64>,
    },
    /// Wait for an agent to reach a state; `.agent.chat.paused` says why a Chat's queue
    /// stands still
    Wait {
        target: String,
        #[arg(long = "until")]
        until: Vec<String>,
        /// Milliseconds, at most 300000
        #[arg(long, default_value_t = DEFAULT_AGENT_WAIT_MS)]
        timeout: u64,
    },
    /// Open another Chat that begins as this one, in a tab of its own; this one stays as it is
    Fork {
        target: String,
        /// The last turn to keep, by its `.id` in `agent read` [default: the last that is over]
        #[arg(long, value_name = "TURN")]
        through: Option<String>,
    },
    /// Read a Chat: its last turns, each with its messages, answers, tool calls and requests
    Read {
        target: String,
        #[arg(long, value_name = "N", default_value_t = 1, value_parser = clap::value_parser!(u32).range(1..))]
        turns: u32,
    },
    /// The requests Chats wait on, whole: permissions, questions and plans to review
    Requests {
        /// One Chat's; else every one's
        target: Option<String>,
    },
    /// Answer a request a Chat waits on
    Answer {
        target: String,
        /// The request's `.id` in `agent requests`
        request: String,
        #[command(flatten)]
        answer: RequestAnswerArgs,
        /// With --deny: why, for the agent to read
        #[arg(long, value_name = "TEXT", conflicts_with_all = ["allow", "option", "answers"])]
        reason: Option<String>,
    },
    /// Interrupt a Chat's turn; its queued messages then wait for `agent continue` or a new
    /// message
    Interrupt { target: String },
    /// What a Chat's agent has at work beside its conversation: its `.subagents`, and the
    /// `.background` commands it left running
    Background { target: String },
    /// Stop one subagent or background task and wait until it is over; its turn goes on
    Stop {
        target: String,
        /// Its `.id` in `agent background`
        id: String,
    },
    /// Go on after a turn that was cut off or failed, or let a paused queue run
    Continue { target: String },
    /// Trust the folder a Chat asks about, whose hooks and MCP servers then run, which the
    /// agent remembers
    Trust { target: String },
    /// Change a Chat's mode, model, effort, Fast mode or Ultracode, for this Chat alone
    #[command(group = clap::ArgGroup::new("change").required(true).multiple(true))]
    Set {
        target: String,
        #[arg(long, group = "change")]
        mode: Option<String>,
        #[arg(long, group = "change")]
        model: Option<String>,
        #[arg(long, group = "change")]
        effort: Option<String>,
        /// Fast mode, with a model that has it
        #[arg(long, group = "change", value_enum)]
        fast: Option<Switch>,
        /// Claude Code's Ultracode, beside the effort
        #[arg(long, group = "change", value_enum)]
        ultracode: Option<Switch>,
    },
    /// List past conversations, newest first, to go on with through `agent start --resume`;
    /// `.pane_id` is where one is open already
    Sessions {
        /// Those of this Workspace's folder and below; defaults to the calling Pane's
        #[arg(long, value_name = "ID")]
        workspace: Option<u64>,
        /// Every folder's on the Device
        #[arg(long, conflicts_with = "workspace")]
        all: bool,
        #[arg(long)]
        kind: Option<String>,
        /// Look in titles, first messages, folders and branches
        #[arg(long, value_name = "TEXT")]
        search: Option<String>,
    },
    /// Install, inspect or remove the hooks that report an agent's status to Condr; edits
    /// that agent's own configuration on this machine
    Hooks {
        #[arg(value_enum)]
        action: LocalAction,
        /// Agent kind (see `condr agent available`)
        agent: String,
    },
    /// Install, inspect or remove the Condr Skill, which lets an agent drive Condr; writes
    /// the skills folders the agents on this machine's PATH read
    Skill {
        #[arg(value_enum)]
        action: LocalAction,
    },
}

#[derive(Clone, Copy, PartialEq, clap::ValueEnum)]
pub(crate) enum Switch {
    On,
    Off,
}

#[derive(clap::Args)]
#[group(required = true, multiple = false)]
pub(crate) struct RequestAnswerArgs {
    /// Allow a permission this once, or approve a plan
    #[arg(long)]
    allow: bool,
    /// Deny a permission, turn a question away, or send a plan back
    #[arg(long)]
    deny: bool,
    /// One of the request's `.options`, by id
    #[arg(long, value_name = "ID")]
    option: Option<String>,
    /// A question's answers: `{"<question id>": ["<option id or own words>"]}`
    #[arg(long, value_name = "JSON")]
    answers: Option<String>,
}

/// What `agent hooks` and `agent skill` do on this machine.
#[derive(Clone, Copy, clap::ValueEnum)]
pub(crate) enum LocalAction {
    Install,
    Uninstall,
    Status,
}

pub(crate) fn run_agent(device: Option<&str>, command: AgentCommand) -> i32 {
    let name = match command {
        AgentCommand::Hooks { .. } => "agent hooks",
        AgentCommand::Skill { .. } => "agent skill",
        command => return run(device, |client| agent(client, device, command)),
    };
    // Refused rather than run here: `install` on the wrong machine edits this user's files
    // while the Device's agents go without.
    let result = match (device, command) {
        (Some(device), _) => Err(CliError::new(
            "local_only",
            format!(
                "{name} edits this machine's agent configuration and cannot target Device {device}; run it on that machine"
            ),
        )),
        (None, AgentCommand::Hooks { action, agent }) => agent_hooks(action, &agent),
        (None, AgentCommand::Skill { action }) => agent_skill(action),
        (None, _) => unreachable!("only hooks and the Skill run here"),
    };
    match result {
        Ok(value) => {
            println!("{value}");
            0
        }
        Err(error) => {
            eprintln!("{}", json!({ "error": error }));
            1
        }
    }
}

/// Local only, as hooks are: the Skill lives in the skills folders of this machine's
/// agents, and the CLI's PATH says which agents those are.
fn agent_skill(action: LocalAction) -> Result<Value, CliError> {
    use condr_core::agent_skill as skill;
    let target = condr_core::agent_hooks::HookTarget::local()
        .ok_or_else(|| CliError::new("no_home_directory", "cannot locate the home directory"))?;
    let action = match action {
        LocalAction::Install => skill::SkillAction::Install,
        LocalAction::Uninstall => skill::SkillAction::Uninstall,
        LocalAction::Status => skill::SkillAction::Status,
    };
    let on_path: Vec<_> = condr_core::agent_discovery::discover()
        .into_iter()
        .map(|installation| installation.kind)
        .collect();
    let report = skill::run(&target, &on_path, action)
        .map_err(|error| CliError::new("io", error.to_string()))?;
    serde_json::to_value(report).map_err(|error| CliError::new("io", error.to_string()))
}

/// Local only: the hooks live in the agent's configuration on this machine, and the
/// Server is not involved until an agent runs them.
fn agent_hooks(action: LocalAction, agent: &str) -> Result<Value, CliError> {
    use condr_core::agent_hooks as hooks;
    let kind = AgentKind::parse_label(agent).ok_or_else(|| {
        CliError::new("unknown_agent_kind", format!("unknown agent kind {agent}"))
    })?;
    let target = hooks::HookTarget::local()
        .ok_or_else(|| CliError::new("no_home_directory", "cannot locate the home directory"))?;
    let action = match action {
        LocalAction::Install => hooks::HooksAction::Install,
        LocalAction::Uninstall => hooks::HooksAction::Uninstall,
        LocalAction::Status => hooks::HooksAction::Status,
    };
    let report = hooks::run(&target, kind, action).map_err(|error| {
        CliError::new(
            match error.kind() {
                io::ErrorKind::InvalidData => "hooks_config_invalid",
                _ => "io",
            },
            error.to_string(),
        )
    })?;
    serde_json::to_value(report).map_err(|error| CliError::new("io", error.to_string()))
}

/// Asks for an Agent's start until the Pane can take it.
pub(super) fn once_ready<T>(
    mut start: impl FnMut() -> io::Result<Result<T, Failure>>,
) -> Result<T, CliError> {
    let mut retry_until = std::time::Instant::now() + std::time::Duration::from_secs(2);
    loop {
        let started = start()?;
        let failed = |code| started.as_ref().is_err_and(|failure| failure.is(code));
        // A worktree's setup may take minutes: the Agent waits for it however long, and
        // the shell's own wait starts after it (ADR 0084).
        if failed(kind::SETUP_RUNNING) {
            std::thread::sleep(std::time::Duration::from_millis(500));
            retry_until = std::time::Instant::now() + std::time::Duration::from_secs(2);
            continue;
        }
        // A new shell can still be initializing. Retrying is safe only when the
        // Server explicitly rejected the launch before enqueueing any input.
        if failed(kind::PANE_BUSY) && std::time::Instant::now() < retry_until {
            std::thread::sleep(std::time::Duration::from_millis(100));
            continue;
        }
        return Ok(started?);
    }
}

pub(super) fn agent_kind(label: &str) -> Result<AgentKind, CliError> {
    AgentKind::parse_label(label)
        .ok_or_else(|| CliError::new("unknown_agent_kind", format!("unknown agent kind {label}")))
}

pub(super) fn agent(
    client: &mut ClientConnection,
    device: Option<&str>,
    command: AgentCommand,
) -> Result<Value, CliError> {
    use condr_core::protocol::{
        AgentPrompt, AgentRequest as Request, AgentResponse, AgentStart, AgentWait,
    };
    let request = match command {
        AgentCommand::Available => Request::ListAvailableAgents(()),
        AgentCommand::List => Request::ListAgents(()),
        AgentCommand::Start {
            name,
            kind,
            pane,
            chat,
            trust_folder,
            resume,
            here,
            timeout,
            args,
        } => {
            let kind = agent_kind(&kind)?;
            let pane = PaneId::from_u64(pane);
            if chat {
                let start = chat::Start {
                    name,
                    kind,
                    pane,
                    trust_folder,
                    resume,
                    here,
                    timeout_ms: timeout,
                };
                return chat::start(client, device, start);
            }
            // An older Server would start a new conversation instead.
            if resume.is_some() {
                chat::takes_chats(client)?;
            }
            Request::StartAgent(AgentStart {
                name,
                kind,
                pane_id: pane,
                args,
                timeout_ms: timeout,
                conversation: resume,
                here,
            })
        }
        AgentCommand::Prompt {
            target,
            text,
            steer,
            replace,
            end_processes,
            wait,
            until,
            timeout,
        } => {
            let timeout_ms = timeout.unwrap_or(DEFAULT_AGENT_WAIT_MS);
            if steer || replace.is_some() {
                chat::takes_chats(client)?;
            }
            // One that is not there, or only an older Server's, is the Server's to refuse.
            let found = chat::find_agent(client, &target)?;
            if let Some(found) = found.filter(|found| found.chat.is_some()) {
                if !until.is_empty() {
                    return Err(CliError::new(
                        kind::INVALID_AGENT_STATE,
                        "in a Chat, --wait ends with the message's own turn; leave out --until",
                    ));
                }
                let prompt = chat::Prompt {
                    text,
                    steer,
                    replaces: replace,
                    end_others: end_processes,
                    wait: wait.then_some(timeout_ms),
                };
                return chat::prompt(client, device, found, prompt);
            }
            if steer || replace.is_some() {
                return Err(CliError::new(
                    kind::AGENT_NOT_CHAT,
                    "--steer and --replace are for an agent in a Chat",
                ));
            }
            Request::PromptAgent(AgentPrompt {
                target,
                text,
                until: wait.then(|| parse_until(&until)).transpose()?,
                timeout_ms,
            })
        }
        AgentCommand::Wait {
            target,
            until,
            timeout,
        } => {
            if let Some(found) = chat::find_agent(client, &target)? {
                chat::not_itself(device, &found)?;
            }
            Request::WaitAgent(AgentWait {
                target,
                until: parse_until(&until)?,
                timeout_ms: timeout,
            })
        }
        AgentCommand::Fork { target, through } => {
            return chat::fork(client, device, &target, through);
        }
        AgentCommand::Read { target, turns } => return chat::read(client, &target, turns),
        AgentCommand::Requests { target } => return chat::requests(client, target.as_deref()),
        AgentCommand::Answer {
            target,
            request,
            answer,
            reason,
        } => {
            let answer = answer.with(reason)?;
            return chat::answer(client, device, &target, request, answer);
        }
        AgentCommand::Background { target } => return chat::background(client, &target),
        AgentCommand::Stop { target, id } => return chat::stop(client, device, &target, id),
        AgentCommand::Interrupt { target } => return chat::interrupt(client, device, &target),
        AgentCommand::Continue { target } => return chat::go_on(client, device, &target),
        AgentCommand::Trust { target } => return chat::trust(client, device, &target),
        AgentCommand::Set {
            target,
            mode,
            model,
            effort,
            fast,
            ultracode,
        } => {
            let pane = chat::chat_pane(client, &target)?;
            let speed = fast.map(|fast| match fast {
                Switch::On => FAST_SPEED.to_owned(),
                Switch::Off => STANDARD_SPEED.to_owned(),
            });
            let change = ChatChange {
                pane,
                agent: None,
                mode,
                model,
                effort,
                speed,
                ultracode: ultracode.map(|ultracode| ultracode == Switch::On),
                by: chat::caller(device),
            };
            return chat::set(client, change);
        }
        AgentCommand::Sessions {
            workspace,
            all,
            kind,
            search,
        } => {
            let kind = kind.as_deref().map(agent_kind).transpose()?;
            return chat::sessions(client, device, workspace, all, kind, search);
        }
        AgentCommand::Hooks { .. } | AgentCommand::Skill { .. } => {
            unreachable!("handled locally by run_agent")
        }
    };
    let response = match &request {
        Request::StartAgent(_) => once_ready(|| client.agent(request.clone()))?,
        _ => client.agent(request)??,
    };
    match response {
        AgentResponse::ListAvailableAgents(agents) => Ok(json!({
            "agents": agents.into_iter().map(|entry| json!({
                "agent": entry.kind.id(),
                "label": entry.kind.label(),
                "command": entry.kind.spec().executable,
                "executable": entry.executable,
            })).collect::<Vec<_>>()
        })),
        AgentResponse::ListAgents(agents) => Ok(json!({
            "agents": agents.into_iter().map(agent_info).collect::<Vec<_>>()
        })),
        AgentResponse::StartAgent(agent)
        | AgentResponse::PromptAgent(agent)
        | AgentResponse::WaitAgent(agent) => Ok(json!({ "agent": agent_info(agent) })),
        AgentResponse::SetAgentUnread(()) => unreachable!("the CLI marks nothing unread"),
        // The CLI never asks a Server for hooks or the Skill; it runs them locally.
        AgentResponse::AgentHooks(report) => {
            serde_json::to_value(report).map_err(|error| CliError::new("io", error.to_string()))
        }
        AgentResponse::AgentSkill(report) => {
            serde_json::to_value(report).map_err(|error| CliError::new("io", error.to_string()))
        }
    }
}

pub(super) fn agent_info(info: condr_core::protocol::AgentInfo) -> Value {
    json!({
        "pane_id": info.pane_id.as_u64(),
        "name": info.name,
        "agent": info.agent.kind.id(),
        "agent_status": info.agent.state.name(),
        "detail": info.agent.detail,
        "session_id": info.agent.session_id,
        "launch_pending": info.launch_pending,
        "chat": info.chat.map(|chat| json!({
            "queued": chat.queued,
            "paused": chat.paused,
        })),
    })
}

impl RequestAnswerArgs {
    /// The one answer given; `reason` goes with a denial.
    fn with(self, reason: Option<String>) -> Result<RequestAnswer, CliError> {
        Ok(match (self.option, self.answers) {
            (Some(id), _) => RequestAnswer::Option { id, reason: None },
            (_, Some(answers)) => RequestAnswer::Answers(chat::parse_answers(&answers)?),
            _ if self.allow => RequestAnswer::Allow,
            _ => RequestAnswer::Deny { reason },
        })
    }
}

const AGENT_STATES: [AgentState; 6] = [
    AgentState::Unknown,
    AgentState::Idle,
    AgentState::Working,
    AgentState::Blocked,
    AgentState::Done,
    AgentState::Error,
];

fn parse_until(values: &[String]) -> Result<Vec<AgentState>, CliError> {
    if values.is_empty() {
        return Ok(AgentState::SETTLED.to_vec());
    }
    values
        .iter()
        .map(|value| {
            AGENT_STATES
                .into_iter()
                .find(|state| state.name() == value)
                .ok_or_else(|| {
                    CliError::new(
                        "invalid_agent_state",
                        format!("unknown agent state {value}"),
                    )
                })
        })
        .collect()
}
