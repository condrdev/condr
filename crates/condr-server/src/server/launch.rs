//! Starting an Agent in a new Pane's shell with an initial prompt, as a Task's Start does
//! (ADR 0068) and a Team run's Leader and Members do (ADR 0082): open its place, find the
//! Agent on PATH, wait for the shell, type its command. Typing is the commit point: before
//! it, what the request opened closes again; after it, nothing is undone.

use super::pane_input::TypeError;
use super::*;
use condr_core::agent_discovery::AgentInstallation;
use condr_core::{AgentKind, SplitDirection, TabId, TaskError, TeamError, task_error};

/// How long a new Pane's shell has to reach its prompt.
pub(super) const SHELL_READY_TIMEOUT: Duration = Duration::from_secs(30);
/// What an npm `.cmd` shim refuses in an argument (ADR 0068).
const SHIM_REFUSES: [char; 10] = ['&', '|', '<', '>', '^', '(', ')', '%', '!', '"'];

/// Why an Agent did not start. A Task's and a Team's errors share these codes.
#[derive(Debug)]
pub(super) enum LaunchFailure {
    /// The Agent is not on the Device's PATH.
    Unavailable(AgentKind),
    /// The Agent takes no initial prompt.
    NoInitialPrompt(AgentKind),
    /// An npm `.cmd` shim would refuse the file the prompt names; why.
    UnsupportedPath(String),
    Stopping,
    /// The shell did not reach its prompt in time.
    ShellNotReady,
    /// The Pane, its terminal or its Workspace went away.
    Gone,
    Failed(String),
}

impl LaunchFailure {
    /// The error code and message a request answers with.
    fn answer(self) -> (&'static str, String) {
        match self {
            Self::Unavailable(agent) => (
                task_error::AGENT_UNAVAILABLE,
                format!(
                    "{} is not executable on the Server's PATH",
                    agent.spec().executable
                ),
            ),
            Self::NoInitialPrompt(agent) => (
                task_error::AGENT_UNAVAILABLE,
                format!("{} takes no initial prompt", agent.label()),
            ),
            Self::UnsupportedPath(reason) => (task_error::UNSUPPORTED_PATH, reason),
            Self::Stopping => (task_error::SERVER_STOPPING, "the Server is stopping".into()),
            Self::ShellNotReady => (
                task_error::SHELL_NOT_READY,
                "the shell did not reach its prompt in 30 seconds".into(),
            ),
            Self::Gone => (task_error::AGENT_START_FAILED, "the Pane closed".into()),
            Self::Failed(reason) => (task_error::AGENT_START_FAILED, reason),
        }
    }
}

impl From<LaunchFailure> for TaskError {
    fn from(failure: LaunchFailure) -> Self {
        let (code, message) = failure.answer();
        TaskError::new(code, message)
    }
}

impl From<LaunchFailure> for TeamError {
    fn from(failure: LaunchFailure) -> Self {
        let (code, message) = failure.answer();
        TeamError::new(code, message)
    }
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
) -> Result<AgentInstallation, LaunchFailure> {
    #[cfg(test)]
    if let Some(agents) = state.lock().or_abort().launch_hooks.agents.clone() {
        return agents
            .into_iter()
            .find(|installation| installation.kind == agent)
            .ok_or(LaunchFailure::Unavailable(agent));
    }
    #[cfg(not(test))]
    let _ = state;
    condr_core::agent_discovery::discover()
        .into_iter()
        .find(|installation| installation.kind == agent)
        .ok_or(LaunchFailure::Unavailable(agent))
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

/// Starts `installation`'s Agent in `pane_id`'s shell on `prompt`, the one sentence that
/// sends it to `file`: refuses a `file` an npm `.cmd` shim would, waits for the shell, types
/// the command and, under the same lock, runs `commit`, the commit point.
pub(super) fn start_agent(
    state: &Arc<Mutex<RuntimeState>>,
    lifecycle: &ServerLifecycle,
    installation: &AgentInstallation,
    (file, prompt): (&std::path::Path, &str),
    place: (WorkspaceId, PaneId),
    commit: impl FnOnce(&mut RuntimeState),
) -> Result<(), LaunchFailure> {
    if let Some(reason) = shim_refusal(installation, file) {
        return Err(LaunchFailure::UnsupportedPath(reason));
    }
    let agent = installation.kind;
    let args = agent
        .spec()
        .initial_prompt
        .args(prompt)
        .ok_or(LaunchFailure::NoInitialPrompt(agent))?;
    type_command(state, lifecycle, installation, &args, place, commit)
}

/// Waits for `pane_id`'s shell, types the Agent's command with `args` and, under the same
/// lock, runs `commit`: nothing after it is undone.
fn type_command(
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

/// What a request opened for its Agent.
#[derive(Clone, Copy, Debug)]
pub(super) enum Opened {
    /// A Workspace it made, which it closes whole.
    Workspace(WorkspaceId),
    Tab(TabId),
    /// A Pane it split off another.
    Pane(PaneId),
}

/// The place a request opened for its Agent, closed again when dropped before [`keep`]:
/// by a failure before the commit point, or by a panic. A Tab or a Pane stays when closing
/// it would close the Workspace, which the request did not make (ADR 0068, ADR 0082).
///
/// [`keep`]: Placed::keep
pub(super) struct Placed<'a> {
    state: &'a Arc<Mutex<RuntimeState>>,
    opened: Option<Opened>,
}

impl<'a> Placed<'a> {
    pub(super) fn new(state: &'a Arc<Mutex<RuntimeState>>) -> Self {
        Self {
            state,
            opened: None,
        }
    }

    /// What `opened` would close, as a test sets it up.
    #[cfg(test)]
    pub(super) fn with(state: &'a Arc<Mutex<RuntimeState>>, opened: Opened) -> Self {
        Self {
            state,
            opened: Some(opened),
        }
    }

    /// Opens a Tab named `name` in `workspace_id`: the Tab and its Pane.
    pub(super) fn open_tab(
        &mut self,
        lifecycle: &Arc<ServerLifecycle>,
        workspace_id: WorkspaceId,
        name: String,
    ) -> Result<(TabId, PaneId), String> {
        match Layouts::own(self.state, lifecycle).apply(LayoutCommand::CreateTab {
            workspace_id,
            name: Some(name),
            cwd_from: None,
        })? {
            LayoutResult::TabCreated { tab_id, pane_id } => {
                self.opened = Some(Opened::Tab(tab_id));
                Ok((tab_id, pane_id))
            }
            other => Err(format!("a new Tab answered {other:?}")),
        }
    }

    /// Splits a Pane off `pane_id` along `direction`, leaving the focus where it is.
    pub(super) fn split(
        &mut self,
        lifecycle: &Arc<ServerLifecycle>,
        pane_id: PaneId,
        direction: SplitDirection,
    ) -> Result<PaneId, String> {
        match Layouts::own(self.state, lifecycle).apply(LayoutCommand::SplitPane {
            pane_id,
            direction,
            focus: false,
        })? {
            LayoutResult::PaneCreated { pane_id } => {
                self.opened = Some(Opened::Pane(pane_id));
                Ok(pane_id)
            }
            other => Err(format!("a split answered {other:?}")),
        }
    }

    /// The request made `workspace_id`, which closes whole.
    pub(super) fn made_workspace(&mut self, workspace_id: WorkspaceId) {
        self.opened = Some(Opened::Workspace(workspace_id));
    }

    /// The Workspace the request made, if it made one.
    pub(super) fn workspace(&self) -> Option<WorkspaceId> {
        match self.opened {
            Some(Opened::Workspace(workspace_id)) => Some(workspace_id),
            _ => None,
        }
    }

    /// Nothing closes: the commit point passed, or the Server stops and keeps it.
    pub(super) fn keep(&mut self) {
        self.opened = None;
    }
}

impl Drop for Placed<'_> {
    fn drop(&mut self) {
        let Some(opened) = self.opened.take() else {
            return;
        };
        let removed = {
            let mut state = self.state.lock().or_abort();
            let workspace = match opened {
                Opened::Workspace(workspace_id) => state.session.workspace(workspace_id),
                Opened::Tab(tab_id) => state
                    .session
                    .workspaces()
                    .iter()
                    .find(|workspace| workspace.tab(tab_id).is_some()),
                Opened::Pane(pane_id) => state.session.workspace_for_pane(pane_id),
            };
            // Closing the Workspace's last Tab, or its last Pane, would close a Workspace the
            // request did not make, as when the person closed their own Tabs meanwhile.
            let last = workspace.is_none_or(|workspace| {
                workspace.tabs().len() == 1
                    && match opened {
                        Opened::Workspace(_) | Opened::Tab(_) => true,
                        Opened::Pane(_) => workspace.tabs()[0].panes().len() == 1,
                    }
            });
            let command = match opened {
                Opened::Workspace(workspace_id) if workspace.is_some() => {
                    Some(LayoutCommand::CloseWorkspace { workspace_id })
                }
                Opened::Tab(tab_id) if !last => Some(LayoutCommand::CloseTab { tab_id }),
                Opened::Pane(pane_id) if !last => Some(LayoutCommand::ClosePane { pane_id }),
                _ => None,
            };
            // Not through `Layouts`: an undo happens even as the Server stops.
            match command.map(|command| apply_layout_command(&mut state, command)) {
                Some(Ok(effect)) => {
                    state.publish_background(effect.event);
                    effect.removed_terminals
                }
                Some(Err(reason)) => {
                    tracing::warn!("a request that failed left what it opened: {reason}");
                    Vec::new()
                }
                None => Vec::new(),
            }
        };
        // The shells end off the lock, before anything the caller undoes next.
        drop(removed);
    }
}
