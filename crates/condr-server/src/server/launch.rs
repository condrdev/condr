//! Starting an Agent in a new Pane's shell with an initial prompt, as a Task's Start does
//! (ADR 0068) and a Team run's Leader and Members do (ADR 0082): find the Agent on PATH,
//! wait for the shell, type its command. Typing is the commit point.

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

/// The Agent's installation on this Device's PATH, or a test's stand-in.
pub(super) fn installation(
    state: &Arc<Mutex<RuntimeState>>,
    agent: AgentKind,
) -> Option<AgentInstallation> {
    #[cfg(test)]
    if let Some(agents) = state
        .lock()
        .or_abort()
        .tasks
        .as_ref()
        .and_then(|tasks| tasks.agents.clone())
    {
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

/// Commits one layout change under the lock and starts the shells it made.
pub(super) fn commit_layout(
    state: &Arc<Mutex<RuntimeState>>,
    lifecycle: &Arc<ServerLifecycle>,
    apply: impl FnOnce(&mut RuntimeState) -> Result<LayoutEffect, String>,
) -> Result<LayoutResult, String> {
    let mut guard = state.lock().or_abort();
    if lifecycle.is_stopping() {
        return Err("the Server is stopping".into());
    }
    let effect = apply(&mut guard)?;
    guard.publish_background(effect.event);
    drop(guard);
    start_monitors(state, lifecycle, effect.started_terminals);
    drop(effect.removed_terminals);
    Ok(effect.result)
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
    let deadline = Instant::now() + SHELL_READY_TIMEOUT;
    loop {
        if lifecycle.is_stopping() {
            return Err(LaunchFailure::Stopping);
        }
        let (instance, probe) = {
            let state = state.lock().or_abort();
            let instance = state.terminal_instances.get(&pane_id).copied();
            let probe = state
                .terminals
                .get(&pane_id)
                .map(TerminalRuntime::launch_probe);
            instance.zip(probe).ok_or(LaunchFailure::Gone)?
        };
        // `command` looks at the shell itself: a prompt hook's child still running reads
        // as busy, which passes like a shell still starting.
        #[cfg(test)]
        let busy = state
            .lock()
            .or_abort()
            .tasks
            .as_ref()
            .is_some_and(|tasks| tasks.shells_busy);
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
        if !state.terminal_is_current(pane_id, instance)
            || state.closing_terminals.contains(&pane_id)
            || state.session.workspace(workspace_id).is_none()
        {
            return Err(LaunchFailure::Gone);
        }
        match state.terminals[&pane_id].submit(&command) {
            Ok(()) => {}
            // The input queue is full for a moment.
            Err(io) if io.kind() == io::ErrorKind::WouldBlock && Instant::now() < deadline => {
                drop(state);
                thread::sleep(PROMPT_POLL_INTERVAL);
                continue;
            }
            Err(io) => return Err(LaunchFailure::Failed(io.to_string())),
        }
        commit(&mut state);
        return Ok(());
    }
}
