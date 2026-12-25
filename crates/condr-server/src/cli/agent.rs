use super::*;

const DEFAULT_AGENT_WAIT_MS: u64 = 120_000;

#[derive(Subcommand)]
pub(crate) enum AgentCommand {
    /// List native agent CLIs available on the Server's PATH
    Available,
    /// List agents currently detected in Panes
    List,
    /// Start a named agent in an existing idle shell and wait until it is ready
    Start {
        name: String,
        #[arg(long)]
        kind: String,
        #[arg(long)]
        pane: u64,
        #[arg(long, default_value_t = 30_000)]
        timeout: u64,
        #[arg(last = true)]
        args: Vec<String>,
    },
    /// Send a prompt to an agent; optionally wait for a settled state
    Prompt {
        target: String,
        text: String,
        #[arg(long)]
        wait: bool,
        #[arg(long = "until", requires = "wait")]
        until: Vec<String>,
        #[arg(long, requires = "wait")]
        timeout: Option<u64>,
    },
    /// Wait for an agent to reach a state
    Wait {
        target: String,
        #[arg(long = "until")]
        until: Vec<String>,
        #[arg(long, default_value_t = DEFAULT_AGENT_WAIT_MS)]
        timeout: u64,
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
        command => return run(device, |client| agent(client, command)),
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

pub(super) fn agent(
    client: &mut ClientConnection,
    command: AgentCommand,
) -> Result<Value, CliError> {
    use condr_core::protocol::{
        AgentPrompt, AgentRequest as Request, AgentResponse, AgentStart, AgentWait, kind,
    };
    let request = match command {
        AgentCommand::Available => Request::ListAvailableAgents(()),
        AgentCommand::List => Request::ListAgents(()),
        AgentCommand::Start {
            name,
            kind,
            pane,
            timeout,
            args,
        } => Request::StartAgent(AgentStart {
            name,
            kind: AgentKind::parse_label(&kind).ok_or_else(|| {
                CliError::new("unknown_agent_kind", format!("unknown agent kind {kind}"))
            })?,
            pane_id: PaneId::from_u64(pane),
            args,
            timeout_ms: timeout,
            conversation: None,
            here: false,
        }),
        AgentCommand::Prompt {
            target,
            text,
            wait,
            until,
            timeout,
        } => Request::PromptAgent(AgentPrompt {
            target,
            text,
            until: wait.then(|| parse_until(&until)).transpose()?,
            timeout_ms: timeout.unwrap_or(DEFAULT_AGENT_WAIT_MS),
        }),
        AgentCommand::Wait {
            target,
            until,
            timeout,
        } => Request::WaitAgent(AgentWait {
            target,
            until: parse_until(&until)?,
            timeout_ms: timeout,
        }),
        AgentCommand::Hooks { .. } | AgentCommand::Skill { .. } => {
            unreachable!("handled locally by run_agent")
        }
    };
    let mut retry_until = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let response = loop {
        let response = client.agent(request.clone())?;
        let failed = |code| response.as_ref().is_err_and(|failure| failure.is(code));
        let starting = matches!(request, Request::StartAgent(_));
        // A worktree's setup may take minutes: the Agent waits for it however long, and
        // the shell's own wait starts after it (ADR 0084).
        if starting && failed(kind::SETUP_RUNNING) {
            std::thread::sleep(std::time::Duration::from_millis(500));
            retry_until = std::time::Instant::now() + std::time::Duration::from_secs(2);
            continue;
        }
        // A new shell can still be initializing. Retrying is safe only when the
        // Server explicitly rejected the launch before enqueueing any input.
        if starting && failed(kind::PANE_BUSY) && std::time::Instant::now() < retry_until {
            std::thread::sleep(std::time::Duration::from_millis(100));
            continue;
        }
        break response;
    }?;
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
    })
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
