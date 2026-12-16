//! Starting an Agent in a new Pane's shell with an initial prompt, as a Task's Start does
//! (ADR 0068) and a Team run's Leader and Members do (ADR 0082): find the Agent on PATH,
//! wait for the shell, type its command. Typing is the commit point.

use super::pane_input::TypeError;
use super::*;
use condr_core::AgentKind;
use condr_core::agent_discovery::AgentInstallation;

/// How long a new Pane's shell has to reach its prompt.
pub(super) const SHELL_READY_TIMEOUT: Duration = Duration::from_secs(30);
/// What an npm `.cmd` shim refuses in an argument (ADR 0068).
const SHIM_REFUSES: [char; 10] = ['&', '|', '<', '>', '^', '(', ')', '%', '!', '"'];

/// Why an Agent's command was not typed.
pub(super) enum LaunchFailure {
    Stopping,
    /// The shell did not reach its prompt in time.
    ShellNotReady,
    /// The Pane, its terminal or its Workspace went away.
    Gone,
    Failed(String),
}

/// What a test puts in place of this Device's agents and shells.
#[cfg(test)]
#[derive(Default)]
pub(super) struct TestHooks {
    /// The agents started in place of the ones on PATH.
    pub(super) agents: Option<Vec<AgentInstallation>>,
    /// Makes every Pane's shell look busy, which a test stops the Server under.
    pub(super) shells_busy: bool,
    /// How long a shell has to reach its prompt, in place of [`SHELL_READY_TIMEOUT`].
    pub(super) shell_ready_timeout: Option<Duration>,
}

/// The Agent's installation on this Device's PATH, or a test's stand-in.
pub(super) fn installation(
    state: &Arc<Mutex<RuntimeState>>,
    agent: AgentKind,
) -> Option<AgentInstallation> {
    #[cfg(test)]
    if let Some(agents) = state.lock().or_abort().launch_hooks.agents.clone() {
        return agents
            .into_iter()
            .find(|installation| installation.kind == agent);
    }
    #[cfg(not(test))]
    let _ = state;
    condr_core::agent_discovery::discover()
        .into_iter()
        .find(|installation| installation.kind == agent)
}

/// Why an npm `.cmd` shim would refuse `file` in the prompt, if it would (ADR 0068).
pub(super) fn shim_refusal(
    installation: &AgentInstallation,
    file: &std::path::Path,
) -> Option<String> {
    let batch = installation
        .executable
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("cmd") || extension.eq_ignore_ascii_case("bat")
        });
    let path = file.to_string_lossy();
    (batch && path.contains(SHIM_REFUSES)).then(|| {
        format!(
            "{} starts through an npm .cmd shim, which refuses the path {path}: it holds one \
             of & | < > ^ ( ) % ! \"; set CONDR_DATA_DIR to a directory without them",
            installation.executable.display()
        )
    })
}

/// Waits for `pane_id`'s shell, types the Agent's command with `args` and, under the same
/// lock, runs `commit`: nothing after it is undone.
pub(super) fn type_command(
    state: &Arc<Mutex<RuntimeState>>,
    lifecycle: &ServerLifecycle,
    installation: &AgentInstallation,
    args: &[String],
    (workspace_id, pane_id): (WorkspaceId, PaneId),
    commit: impl FnOnce(&mut RuntimeState),
) -> Result<(), LaunchFailure> {
    #[cfg(test)]
    let timeout = state
        .lock()
        .or_abort()
        .launch_hooks
        .shell_ready_timeout
        .unwrap_or(SHELL_READY_TIMEOUT);
    #[cfg(not(test))]
    let timeout = SHELL_READY_TIMEOUT;
    let deadline = Instant::now() + timeout;
    loop {
        if lifecycle.is_stopping() {
            return Err(LaunchFailure::Stopping);
        }
        let (instance, probe) = {
            let state = state.lock().or_abort();
            state
                .terminals
                .running(pane_id)
                .map(|(instance, terminal)| (instance, terminal.launch_probe()))
                .ok_or(LaunchFailure::Gone)?
        };
        // `command` looks at the shell itself: a prompt hook's child still running reads
        // as busy, which passes like a shell still starting.
        #[cfg(test)]
        let busy = state.lock().or_abort().launch_hooks.shells_busy;
        #[cfg(not(test))]
        let busy = false;
        let command = if busy {
            Err(io::Error::from(io::ErrorKind::WouldBlock))
        } else {
            probe.command(installation, args)
        };
        let command = match command {
            Ok(command) => command,
            Err(io) if io.kind() == io::ErrorKind::WouldBlock && Instant::now() < deadline => {
                thread::sleep(PROMPT_POLL_INTERVAL);
                continue;
            }
            Err(io) if io.kind() == io::ErrorKind::WouldBlock => {
                return Err(LaunchFailure::ShellNotReady);
            }
            Err(io) => return Err(LaunchFailure::Failed(io.to_string())),
        };
        let mut state = state.lock().or_abort();
        if state.session.workspace(workspace_id).is_none() {
            return Err(LaunchFailure::Gone);
        }
        match super::pane_input::type_into(&state, pane_id, instance, &command) {
            Ok(()) => {}
            Err(TypeError::Gone) => return Err(LaunchFailure::Gone),
            Err(TypeError::Full) if Instant::now() < deadline => {
                drop(state);
                thread::sleep(PROMPT_POLL_INTERVAL);
                continue;
            }
            Err(TypeError::Full) => {
                return Err(LaunchFailure::Failed(
                    io::Error::from(io::ErrorKind::WouldBlock).to_string(),
                ));
            }
            Err(TypeError::Failed(reason)) => return Err(LaunchFailure::Failed(reason)),
        }
        commit(&mut state);
        return Ok(());
    }
}
