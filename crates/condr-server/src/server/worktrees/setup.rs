//! A new Managed Worktree made ready (ADR 0084). The ignored files its include file names
//! are copied before its Workspace opens; the setup its `condr.toml` declares runs in its
//! first Pane once the person approved it and the shell is at its prompt, and an Agent
//! started there waits for it. Nothing about it is in the Snapshot.

use super::super::pane_input::{End, InputKind, PROMPT_TIMEOUT, PendingInput, Step, Then};
use super::super::scripts::{plain_command, write_script};
use super::*;
use condr_core::RepositoryCommands;
use condr_core::protocol::{Failure, Respond, WorkspaceQuery, WorktreeSetupStatus, kind};

/// One worktree's setup, kept by its first Pane.
pub(in crate::server) struct SetupRun {
    workspace_id: WorkspaceId,
    phase: SetupPhase,
    /// A failure `agent start` already reported, so the next one proceeds.
    reported: bool,
}

#[derive(Clone, Debug, PartialEq)]
enum SetupPhase {
    /// Approved, waiting in the Pane's input queue for the shell's prompt.
    Queued,
    /// Typed; done once the shell has said more commands ended than this.
    Running {
        ended: u64,
    },
    Succeeded,
    Failed(Option<i32>),
    Skipped(String),
}

impl SetupPhase {
    fn settled(&self) -> bool {
        matches!(self, Self::Succeeded | Self::Failed(_) | Self::Skipped(_))
    }

    /// What the CLI says about it.
    fn status(&self) -> String {
        match self {
            Self::Queued | Self::Running { .. } => "running".into(),
            Self::Succeeded => "succeeded".into(),
            Self::Failed(Some(code)) => format!("failed with exit code {code}"),
            Self::Failed(None) => "failed".into(),
            Self::Skipped(reason) => format!("skipped: {reason}"),
        }
    }
}

/// What a worktree's creation found to make it ready, prepared off the Session lock.
pub(super) struct Readiness {
    pub(super) repository: PathBuf,
    pub(super) commands: Result<RepositoryCommands, String>,
    pub(super) copy_failures: Vec<String>,
    pub(super) setup: WorktreeSetup,
    /// The connection that asked, which hears what failed to copy.
    pub(super) requester: Option<ClientWriter>,
}

impl Readiness {
    /// Copies what `parent`'s include file names into `child`, unless the person left that
    /// unticked (ADR 0087), and reads `parent`'s commands: the repository's files as they
    /// are on disk, which Repository Settings edits (ADR 0086).
    pub(super) fn prepare(
        parent: &GitRepository,
        child: &GitRepository,
        setup: WorktreeSetup,
        copy_include: bool,
        requester: Option<ClientWriter>,
    ) -> Self {
        let report = if copy_include {
            parent.copy_included(child.root())
        } else {
            condr_core::IncludeReport::default()
        };
        if !report.copied.is_empty() {
            tracing::info!(
                "copied {} ignored paths into the worktree {}",
                report.copied.len(),
                child.root().display()
            );
        }
        Self {
            repository: parent.root().to_path_buf(),
            commands: RepositoryCommands::read(parent.root()),
            copy_failures: report.failures,
            setup,
            requester,
        }
    }
}

impl RuntimeState {
    /// Starts the setup of the worktree `workspace_id` just opened on, in `pane_id`: runs it
    /// as `setup` says, or records why it does not run. What the include file could not
    /// copy is said in the Pane and to the requester.
    pub(super) fn begin_worktree_setup(
        &mut self,
        workspace_id: WorkspaceId,
        pane_id: PaneId,
        readiness: Readiness,
    ) {
        let Readiness {
            repository,
            commands,
            copy_failures,
            setup,
            requester,
        } = readiness;
        for failure in &copy_failures {
            self.print_in_pane(pane_id, &format!("Condr could not copy {failure}"));
        }
        let commands = match commands {
            Ok(commands) => commands,
            Err(error) => {
                self.print_in_pane(pane_id, &format!("Condr ignored {error}"));
                RepositoryCommands::default()
            }
        };
        if let Some(requester) = requester.as_ref().filter(|_| !copy_failures.is_empty()) {
            queue_message(
                requester,
                ServerMessage::WorktreeReady {
                    workspace_id,
                    copy_failures: copy_failures.clone(),
                },
            );
        }
        // A teardown alone is the removal's business.
        let (Some(command), Some(key)) = (
            commands.setup.as_deref(),
            commands.setup_approval(&repository),
        ) else {
            return;
        };
        let approved = self.approvals.contains(&key);
        let phase = match setup {
            WorktreeSetup::Skip => SetupPhase::Skipped("Run setup was not ticked".into()),
            // The person ticked what they were shown, not what the file says now.
            WorktreeSetup::Run(Some(shown)) if shown != command => SetupPhase::Skipped(
                "condr.toml's setup changed after it was shown; run it from the file once you have read it".into(),
            ),
            WorktreeSetup::Run(_) => {
                if !approved {
                    self.approve(key);
                }
                SetupPhase::Queued
            }
            WorktreeSetup::IfApproved if approved => SetupPhase::Queued,
            WorktreeSetup::IfApproved => SetupPhase::Skipped(
                "condr.toml's setup is not approved; pass --trust to run it".into(),
            ),
        };
        match &phase {
            SetupPhase::Skipped(reason) => {
                self.print_in_pane(pane_id, &format!("Condr skipped the setup: {reason}"));
            }
            SetupPhase::Queued => self.terminals.queue_input(
                pane_id,
                Box::new(SetupInput {
                    deadline: Instant::now() + PROMPT_TIMEOUT,
                    directory: self.scripts_directory.clone(),
                    script: command.to_owned(),
                    file: None,
                    ended: 0,
                }),
            ),
            _ => {}
        }
        self.worktree_setups.insert(
            pane_id,
            SetupRun {
                workspace_id,
                phase,
                reported: false,
            },
        );
    }

    /// Whether `pane_id`'s worktree has a setup still to run.
    pub(in crate::server) fn setup_pending(&self, pane_id: PaneId) -> bool {
        self.worktree_setups
            .get(&pane_id)
            .is_some_and(|setup| !setup.phase.settled())
    }

    /// `None` while `pane_id`'s worktree setup is still to run; then whether an Agent may
    /// follow it: after a success or a skip, not after a failure or with the Pane gone.
    pub(in crate::server) fn setup_settled(&self, pane_id: PaneId) -> Option<bool> {
        if self.terminals.get(pane_id).is_none() {
            return Some(false);
        }
        match self.worktree_setups.get(&pane_id).map(|setup| &setup.phase) {
            None => Some(true),
            Some(phase) if !phase.settled() => None,
            Some(phase) => Some(!matches!(phase, SetupPhase::Failed(_))),
        }
    }

    /// Where the setup of the worktree `workspace_id` stands, for the CLI.
    fn worktree_setup_status(&self, workspace_id: WorkspaceId) -> Option<String> {
        self.worktree_setups
            .values()
            .find(|setup| setup.workspace_id == workspace_id)
            .map(|setup| setup.phase.status())
    }

    /// Whether an Agent may start in `pane_id` now (ADR 0084): not while its worktree's
    /// setup is still to run, and not, once, after it failed.
    pub(in crate::server) fn setup_allows_agent(&mut self, pane_id: PaneId) -> Result<(), Failure> {
        let Some(setup) = self.worktree_setups.get_mut(&pane_id) else {
            return Ok(());
        };
        match &setup.phase {
            phase if !phase.settled() => Err(Failure::new(
                kind::SETUP_RUNNING,
                format!("the worktree's setup is {}", phase.status()),
            )),
            SetupPhase::Failed(_) if !setup.reported => {
                setup.reported = true;
                Err(Failure::new(
                    kind::SETUP_FAILED,
                    format!(
                        "the worktree's setup {}; see the Pane",
                        setup.phase.status()
                    ),
                ))
            }
            _ => Ok(()),
        }
    }

    /// A command in `pane_id` ended (OSC 133): a setup it typed that the shell has said
    /// ended since is done, by its exit code.
    pub(in crate::server) fn setup_command_ended(&mut self, pane_id: PaneId) {
        let Some(setup) = self.worktree_setups.get_mut(&pane_id) else {
            return;
        };
        let SetupPhase::Running { ended } = setup.phase else {
            return;
        };
        let Some((_, terminal)) = self.terminals.running(pane_id) else {
            return;
        };
        let (now_ended, exit, _) = terminal.launch_probe().commands_ended();
        if now_ended > ended {
            setup.phase = match exit {
                Some(0) => SetupPhase::Succeeded,
                exit => SetupPhase::Failed(exit),
            };
        }
    }
}

/// An approved setup, typed once its Pane's shell is at the prompt, as a clone is
/// (ADR 0059); its end is noted when the shell says it ended (OSC 133,
/// `setup_command_ended`). A shell that marks no command's end, keys the person typed first
/// or a prompt that never comes leave the command printed for the person.
struct SetupInput {
    deadline: Instant,
    directory: PathBuf,
    script: String,
    /// The script's file, once written.
    file: Option<PathBuf>,
    /// How many commands the shell had said ended when it was typed.
    ended: u64,
}

impl PendingInput for SetupInput {
    fn kind(&self) -> InputKind {
        InputKind::Setup
    }

    fn deadline(&self) -> Instant {
        self.deadline
    }

    fn step(&mut self, probe: &condr_core::TerminalLaunchProbe, typed: bool) -> Step {
        let file = match &self.file {
            Some(file) => file,
            None => match write_script(&self.directory, "setup", &self.script) {
                Ok(file) => self.file.insert(file),
                Err(error) => return Step::Fail(format!("cannot write it: {error}")),
            },
        };
        let (ended, _, announced) = probe.commands_ended();
        self.ended = ended;
        if typed {
            Step::Fail("keys reached the Pane first".into())
        } else if Instant::now() >= self.deadline {
            Step::Expired
        } else {
            match probe.readiness() {
                ShellReadiness::Ready(shell) if announced => {
                    match condr_core::script_command(&shell, file) {
                        Ok(line) => Step::Type(line),
                        Err(error) => Step::Fail(error.to_string()),
                    }
                }
                ShellReadiness::Ready(_) => Step::Fail(
                    "the shell marks no command's end, so Condr cannot wait for it".into(),
                ),
                ShellReadiness::Starting | ShellReadiness::Busy => Step::Wait,
            }
        }
    }

    fn finish(
        self: Box<Self>,
        state: &mut RuntimeState,
        pane_id: PaneId,
        end: End,
    ) -> Option<Then> {
        let phase = match end {
            End::Typed => SetupPhase::Running { ended: self.ended },
            End::Refused => return None,
            End::Failed(_) | End::Expired => {
                let reason = match end {
                    End::Failed(reason) => reason,
                    _ => "the shell did not reach its prompt in 30 seconds".into(),
                };
                // A script that could not be written leaves nothing to run.
                if let Some(file) = &self.file {
                    state.print_in_pane(
                        pane_id,
                        &format!(
                            "Condr did not run the setup: {reason}. Run: {}",
                            plain_command(file)
                        ),
                    );
                }
                SetupPhase::Skipped(reason)
            }
        };
        if let Some(setup) = state.worktree_setups.get_mut(&pane_id) {
            setup.phase = phase;
        }
        None
    }
}

/// Waits until the setup of `pane_id`'s worktree settles; whether an Agent may follow:
/// not after a failure, nor when the Pane or the Server goes.
pub(in crate::server) fn wait_for_setup(
    state: &Arc<Mutex<RuntimeState>>,
    lifecycle: &ServerLifecycle,
    pane_id: PaneId,
) -> bool {
    loop {
        if lifecycle.is_stopping() {
            return false;
        }
        // Not in the `match`: its guard would hold the lock through the sleep.
        let settled = state.lock().or_abort().setup_settled(pane_id);
        match settled {
            Some(succeeded) => return succeeded,
            None => thread::sleep(PROMPT_POLL_INTERVAL),
        }
    }
}

/// `GetWorktreeSetupStatus`: where a worktree's setup stands.
pub(super) fn status(
    requester: &Requester,
    request: WorkspaceQuery,
    respond: Respond<WorktreeSetupStatus>,
) -> bool {
    let status = requester
        .state
        .lock()
        .or_abort()
        .worktree_setup_status(request.workspace_id);
    respond.ok(status)
}
