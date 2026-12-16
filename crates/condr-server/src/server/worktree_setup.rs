//! A new Managed Worktree made ready (ADR 0084). The ignored files its include file names
//! are copied before its Workspace opens; the setup its `condr.toml` declares runs in its
//! first Pane once the person approved it and the shell is at its prompt, and an Agent
//! started there waits for it. Nothing about it is in the Snapshot.

use super::pane_input::{End, InputKind, PendingInput, Step, Then};
use super::*;
use condr_core::RepositoryCommands;
use condr_core::WorktreeSetup;
use condr_core::protocol::AgentError;
use std::path::Path;

/// How long a new shell has to reach its prompt before the Pane gets the command to run
/// instead, as a clone's (ADR 0059).
const PROMPT_TIMEOUT: Duration = Duration::from_secs(30);

/// One worktree's setup, kept by its first Pane.
pub(super) struct SetupRun {
    pub(super) workspace_id: WorkspaceId,
    phase: SetupPhase,
    /// A failure `agent start` already reported, so the next one proceeds.
    reported: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum SetupPhase {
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
    pub(super) fn settled(&self) -> bool {
        matches!(self, Self::Succeeded | Self::Failed(_) | Self::Skipped(_))
    }

    /// What the CLI says about it.
    pub(super) fn status(&self) -> String {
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
    pub(super) fn setup_pending(&self, pane_id: PaneId) -> bool {
        self.worktree_setups
            .get(&pane_id)
            .is_some_and(|setup| !setup.phase.settled())
    }

    /// `None` while `pane_id`'s worktree setup is still to run; then whether an Agent may
    /// follow it: after a success or a skip, not after a failure or with the Pane gone.
    pub(super) fn setup_settled(&self, pane_id: PaneId) -> Option<bool> {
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
    pub(super) fn worktree_setup_status(&self, workspace_id: WorkspaceId) -> Option<String> {
        self.worktree_setups
            .values()
            .find(|setup| setup.workspace_id == workspace_id)
            .map(|setup| setup.phase.status())
    }

    /// Whether an Agent may start in `pane_id` now (ADR 0084): not while its worktree's
    /// setup is still to run, and not, once, after it failed.
    pub(super) fn setup_allows_agent(&mut self, pane_id: PaneId) -> Result<(), AgentError> {
        let Some(setup) = self.worktree_setups.get_mut(&pane_id) else {
            return Ok(());
        };
        match &setup.phase {
            phase if !phase.settled() => Err(AgentError {
                code: "setup_running".into(),
                message: format!("the worktree's setup is {}", phase.status()),
            }),
            SetupPhase::Failed(_) if !setup.reported => {
                setup.reported = true;
                Err(AgentError {
                    code: "setup_failed".into(),
                    message: format!(
                        "the worktree's setup {}; see the Pane",
                        setup.phase.status()
                    ),
                })
            }
            _ => Ok(()),
        }
    }

    /// A command in `pane_id` ended (OSC 133): a setup it typed that the shell has said
    /// ended since is done, by its exit code.
    pub(super) fn setup_command_ended(&mut self, pane_id: PaneId) {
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

    /// Records `key` as approved, in the database too when there is one (ADR 0084).
    pub(super) fn approve(&mut self, key: String) {
        if let Some(tasks) = self.tasks.as_mut() {
            tasks.record_approval(&key);
        }
        self.approvals.insert(key);
    }

    pub(super) fn print_in_pane(&self, pane_id: PaneId, message: &str) {
        tracing::info!("Pane {}: {message}", pane_id.as_u64());
        if let Some(terminal) = self.terminals.get(pane_id) {
            terminal.print_notice(message);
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

/// A declared command in a file of its own under the Server's data directory, named by its
/// text, so neither its lines nor its quotes meet the person's shell.
pub(super) fn write_script(directory: &Path, kind: &str, script: &str) -> io::Result<PathBuf> {
    use sha2::Digest as _;
    let hash = format!("{:x}", sha2::Sha256::digest(script.as_bytes()));
    let extension = if cfg!(windows) { "ps1" } else { "sh" };
    let file = directory.join(format!("{kind}-{}.{extension}", &hash[..16]));
    crate::persistence::create_private_directory(directory)?;
    std::fs::write(&file, script_text(script, cfg!(windows)))?;
    Ok(file)
}

/// The file's text: a PowerShell script starts with a BOM, without which Windows PowerShell
/// reads it in the ANSI code page, and ends as `sh` does, with its last command's failure,
/// where `-File` would exit 0.
fn script_text(script: &str, powershell: bool) -> String {
    if powershell {
        format!(
            "\u{feff}{script}\nif (-not $?) {{ exit $(if ($LASTEXITCODE) {{ $LASTEXITCODE }} else {{ 1 }}) }}\n"
        )
    } else {
        script.to_owned()
    }
}

/// The command as a person would type it, for a Pane Condr could not type into.
fn plain_command(file: &Path) -> String {
    let (program, args) = condr_core::script_program(file.to_string_lossy().into_owned());
    std::iter::once(program)
        .chain(args.into_iter().map(|arg| {
            if arg.contains(' ') {
                format!("\"{arg}\"")
            } else {
                arg
            }
        }))
        .collect::<Vec<_>>()
        .join(" ")
}

/// How long a command Rerun stopped with Ctrl+C has to end before its Tab is closed and the
/// command runs in a new one (ADR 0088).
const RESTART_TIMEOUT: Duration = Duration::from_secs(5);

/// A run configuration's command, until its Tab's shell is at the prompt (ADR 0084,
/// ADR 0088). A restart whose command outlasts its Ctrl+C closes the Tab and runs the
/// command in a new one.
struct PendingRun {
    script: PathBuf,
    deadline: Instant,
    /// Into the Tab where it ran before: keys typed there since do not stop it, but a
    /// shell that marks no command's end does, since Condr could not tell it ended.
    again: bool,
    restart: Option<RunRestart>,
}

/// The run configuration's Tab, closed for a new one when the command Rerun stopped with
/// Ctrl+C still runs at the deadline.
pub(super) struct RunRestart {
    pub(super) workspace_id: WorkspaceId,
    pub(super) tab_id: condr_core::TabId,
    pub(super) name: String,
}

impl RuntimeState {
    pub(super) fn queue_run(&mut self, pane_id: PaneId, script: PathBuf) {
        self.terminals.queue_input(
            pane_id,
            Box::new(PendingRun {
                script,
                deadline: Instant::now() + PROMPT_TIMEOUT,
                again: false,
                restart: None,
            }),
        );
    }

    /// Runs the command again in the Tab it ran in, once the shell is back at its prompt.
    pub(super) fn queue_run_again(
        &mut self,
        pane_id: PaneId,
        script: PathBuf,
        restart: Option<RunRestart>,
    ) {
        let wait = if restart.is_some() {
            RESTART_TIMEOUT
        } else {
            PROMPT_TIMEOUT
        };
        self.terminals.queue_input(
            pane_id,
            Box::new(PendingRun {
                script,
                deadline: Instant::now() + wait,
                again: true,
                restart,
            }),
        );
    }

    /// Ctrl+C to the program in the Pane, as the person would press it.
    pub(super) fn interrupt(&self, pane_id: PaneId) {
        let Some(terminal) = self.terminals.get(pane_id) else {
            return;
        };
        let control = condr_core::TerminalModifiers {
            control: true,
            ..Default::default()
        };
        if let Err(error) = terminal.execute(TerminalCommand::Key {
            key: condr_core::TerminalKey::Character("c".into()),
            modifiers: control,
            kind: condr_core::TerminalKeyEventKind::Press,
        }) {
            tracing::warn!(%error, "could not interrupt the run configuration's command");
        }
    }
}

impl PendingInput for PendingRun {
    fn kind(&self) -> InputKind {
        InputKind::Run
    }

    fn deadline(&self) -> Instant {
        self.deadline
    }

    fn step(&mut self, probe: &condr_core::TerminalLaunchProbe, typed: bool) -> Step {
        let (_, _, announced) = probe.commands_ended();
        if self.again && !announced {
            // Condr cannot tell the command ended: showing its Tab is all Run does.
            Step::Drop
        } else if typed && !self.again {
            Step::Fail("keys reached the Pane first".into())
        } else if Instant::now() >= self.deadline {
            Step::Expired
        } else {
            match probe.readiness() {
                ShellReadiness::Ready(shell) => {
                    match condr_core::script_command(&shell, &self.script) {
                        Ok(line) => Step::Type(line),
                        Err(error) => Step::Fail(error.to_string()),
                    }
                }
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
        let reason = match end {
            End::Typed | End::Refused => return None,
            End::Expired => {
                if let Some(restart) = self.restart {
                    let script = self.script;
                    return Some(Box::new(move |state, lifecycle| {
                        restart_in_new_tab(state, lifecycle, restart, script);
                    }));
                }
                "the shell did not reach its prompt in 30 seconds".into()
            }
            End::Failed(reason) => reason,
        };
        let plain = plain_command(&self.script);
        state.print_in_pane(
            pane_id,
            &format!("Condr did not run the command: {reason}. Run: {plain}"),
        );
        None
    }
}

/// Closes the Tab whose command would not stop and runs it in a new one, as IDEA's Rerun
/// ends a process its stop request did not.
fn restart_in_new_tab(
    state: &Arc<Mutex<RuntimeState>>,
    lifecycle: &Arc<ServerLifecycle>,
    restart: RunRestart,
    script: PathBuf,
) {
    let RunRestart {
        workspace_id,
        tab_id,
        name,
    } = restart;
    let layouts = Layouts::own(state, lifecycle);
    let restarted = layouts
        .apply(LayoutCommand::CloseTab { tab_id })
        .and_then(|_| layouts.commit(|state| open_run_tab(state, workspace_id, name, script)));
    if let Err(error) = restarted {
        tracing::warn!(%error, "could not restart the run configuration in a new Tab");
    }
}

/// How long a teardown may run before the removal gives up on it (ADR 0085).
const TEARDOWN_TIMEOUT: Duration = Duration::from_secs(60);
/// How much of a failed teardown's output the refusal carries.
const TEARDOWN_TAIL: usize = 20;

/// Runs the teardown its repository's `condr.toml` declares in the worktree, before it is
/// removed (ADR 0085, ADR 0086), as `teardown` says: when approved, or approving the one
/// the request names, or not at all. The key to approve once the removal commits, for a
/// teardown run on the request's word; a failure, an unapproved teardown the request did
/// not approve, a file that no longer says what the request approved, or a teardown that
/// outlasts its minute refuses the removal with why.
pub(super) fn tear_down(
    repository: &Path,
    worktree: &Path,
    teardown: condr_core::protocol::WorktreeTeardown,
    approvals: &std::collections::HashSet<String>,
    scripts: &Path,
) -> Result<Option<String>, super::layout::Refusal> {
    use condr_core::protocol::{LayoutRejection, WorktreeTeardown};
    if teardown == WorktreeTeardown::Skip {
        return Ok(None);
    }
    let commands = RepositoryCommands::read(repository)?;
    if let WorktreeTeardown::Run(Some(shown)) = &teardown
        && commands.teardown.as_deref() != Some(shown.as_str())
    {
        // Removing approved what the dialog showed, not what the file says now.
        return Err(match &commands.teardown {
            Some(command) => format!(
                "condr.toml's teardown changed after the dialog showed it and now runs `{command}`; the worktree stays"
            ),
            None => "condr.toml no longer declares the teardown the dialog showed; the worktree stays".into(),
        }
        .into());
    }
    let (Some(command), Some(key)) = (
        commands.teardown.as_deref(),
        commands.teardown_approval(repository),
    ) else {
        return Ok(None);
    };
    let approved = approvals.contains(&key);
    if !approved && teardown == WorktreeTeardown::IfApproved {
        return Err(format!(
            "condr.toml's teardown `{command}` is not approved: run it with --trust, or remove without it with --skip-teardown"
        ).into());
    }
    let script = write_script(scripts, "teardown", command)
        .map_err(|error| format!("cannot write the teardown's script: {error}"))?;
    run_script(&script, worktree, repository, TEARDOWN_TIMEOUT).map_err(|reason| {
        super::layout::Refusal {
            reason: format!("the teardown failed, so the worktree stays: {reason}"),
            kind: LayoutRejection::TeardownFailed,
        }
    })?;
    Ok((!approved).then_some(key))
}

/// Runs `script` in `worktree` with its roots in the environment, without a terminal:
/// its exit code and output's last lines when it fails or outlasts `timeout`.
fn run_script(
    script: &Path,
    worktree: &Path,
    repository: &Path,
    timeout: Duration,
) -> Result<(), String> {
    use std::io::Read as _;
    use std::process::{Command, Stdio};
    let (program, args) = condr_core::script_program(script.to_string_lossy().into_owned());
    let mut command = Command::new(program);
    command
        .args(args)
        .current_dir(worktree)
        .env(PaneEnvironment::WORKSPACE_ROOT, worktree)
        .env(PaneEnvironment::REPOSITORY_ROOT, repository)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    // The Server runs without a console; a console child would pop up a window.
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    // The tree: a teardown stopped at its deadline takes what it started along, which
    // would otherwise hold its output open and the removal with it.
    let mut tree =
        condr_core::ProcessTree::spawn(&mut command).map_err(|error| error.to_string())?;
    let child = tree.child();
    let read = |pipe: Option<Box<dyn std::io::Read + Send>>| {
        thread::spawn(move || {
            let mut text = String::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_string(&mut text);
            }
            text
        })
    };
    let stdout = read(child.stdout.take().map(|pipe| Box::new(pipe) as _));
    let stderr = read(child.stderr.take().map(|pipe| Box::new(pipe) as _));
    let deadline = Instant::now() + timeout;
    let status = loop {
        match tree.child().try_wait().map_err(|error| error.to_string())? {
            Some(status) => break Some(status),
            None if Instant::now() >= deadline => {
                tree.kill();
                break None;
            }
            None => thread::sleep(Duration::from_millis(50)),
        }
    };
    let output = format!(
        "{}{}",
        stdout.join().unwrap_or_default(),
        stderr.join().unwrap_or_default()
    );
    let lines: Vec<&str> = output.lines().collect();
    let tail = lines[lines.len().saturating_sub(TEARDOWN_TAIL)..].join("\n");
    let reason = match status {
        Some(status) if status.success() => return Ok(()),
        Some(status) => match status.code() {
            Some(code) => format!("it exited with code {code}"),
            None => "it was stopped by a signal".to_owned(),
        },
        None => format!("it ran longer than {} s", timeout.as_secs()),
    };
    Err(if tail.is_empty() {
        reason
    } else {
        format!("{reason}:\n{tail}")
    })
}

/// Deletes the branch a removed worktree had checked out, after the person asked to (ADR
/// 0085); a failure leaves it, and why is what the person who asked hears.
pub(super) fn delete_removed_branch(
    parent: &GitRepository,
    child: &GitRepository,
) -> Option<String> {
    let (Some(branch), Some(commit)) = (child.branch(), child.head()) else {
        return None;
    };
    let kept = match condr_core::delete_branch_at(parent, branch, commit) {
        Ok(true) => {
            tracing::info!("deleted the branch {branch} with its worktree");
            return None;
        }
        Ok(false) => format!("The worktree is removed, but its branch {branch} moved, so it stays"),
        Err(error) => format!("The worktree is removed, but its branch {branch} stays: {error}"),
    };
    tracing::warn!("{kept}");
    Some(kept)
}

/// `WorktreeSetupStatus`: where a worktree's setup stands; nothing on another Server or
/// Session.
pub(super) fn setup_status(
    requester: &Requester,
    server_id: ServerId,
    session_id: SessionId,
    request_id: u64,
    workspace_id: WorkspaceId,
) -> bool {
    let status = {
        let state = requester.state.lock().or_abort();
        (state.server_id == server_id && state.session_id == session_id)
            .then(|| state.worktree_setup_status(workspace_id))
            .flatten()
    };
    requester.answer(ServerMessage::WorktreeSetupStatus {
        request_id,
        workspace_id,
        status,
    })
}

/// `WorktreeRemoval`: what removing the Managed Worktree would do; Git status and a file
/// read (ADR 0085).
pub(super) fn removal(
    requester: &Requester,
    server_id: ServerId,
    session_id: SessionId,
    request_id: u64,
    workspace_id: WorkspaceId,
) -> bool {
    let planned = {
        let state = requester.state.lock().or_abort();
        checked_workspace(&state, server_id, session_id, workspace_id).and_then(|workspace| {
            let association = workspace
                .worktree()
                .filter(|association| association.is_managed())
                .ok_or_else(|| "Condr can only remove worktrees it created".to_string())?;
            Ok((
                workspace.root_directory().to_path_buf(),
                association.parent_root_directory().to_path_buf(),
                association.base_branch().map(str::to_owned),
                state.approvals.clone(),
            ))
        })
    };
    let answer = move |result| ServerMessage::WorktreeRemoval {
        request_id,
        workspace_id,
        result,
    };
    requester.off_loop(
        Shutdown::Abandons,
        move || {
            answer(planned.and_then(|(root, parent_root, base, approvals)| {
                removal_preview(&root, &parent_root, base.as_deref(), &approvals)
            }))
        },
        move |error| answer(Err(error)),
    )
}

/// The paths a removal preview names before it counts the rest (ADR 0085).
const REMOVAL_PREVIEW_PATHS: usize = 10;

/// What removing the worktree at `root` would take with it and run first (ADR 0085).
fn removal_preview(
    root: &std::path::Path,
    parent_root: &std::path::Path,
    base: Option<&str>,
    approvals: &std::collections::HashSet<String>,
) -> Result<condr_core::protocol::RemovalPreview, String> {
    let child = condr_core::discover_repository(root)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "the Workspace is not a Git worktree".to_string())?;
    let (changes, _) = child.changes(None).map_err(|error| error.to_string())?;
    // Status shows an initialized submodule as nothing, yet only a forced removal takes it.
    let changes: Vec<String> = changes
        .entries
        .iter()
        .map(|entry| entry.path.to_string())
        .chain(
            child
                .initialized_submodules()
                .map_err(|error| error.to_string())?,
        )
        .collect();
    let parent_root = condr_core::commands_root(parent_root);
    let commands = condr_core::RepositoryCommands::read(&parent_root)?;
    let teardown_approved = commands
        .teardown_approval(&parent_root)
        .is_some_and(|key| approvals.contains(&key));
    Ok(condr_core::protocol::RemovalPreview {
        root_directory: root.to_path_buf(),
        branch: child.branch().map(str::to_owned),
        unmerged: child
            .unmerged_commits(base)
            .map_err(|error| error.to_string())?,
        change_count: changes.len() as u32,
        changes: changes.into_iter().take(REMOVAL_PREVIEW_PATHS).collect(),
        teardown: commands.teardown,
        teardown_approved,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A teardown that outlasts its deadline ends with what it started, which would
    /// otherwise hold its output, and the removal, open.
    #[test]
    fn a_teardown_past_its_deadline_ends_with_what_it_started() {
        let directory = std::env::temp_dir().join(format!(
            "condr-teardown-tree-{}-{}",
            std::process::id(),
            uuid::Uuid::now_v7()
        ));
        std::fs::create_dir_all(&directory).unwrap();
        // A child of the script's shell that inherits its output and runs for 30 s.
        let script = if cfg!(windows) {
            "Write-Output stopping\nping -n 30 127.0.0.1\n"
        } else {
            "echo stopping\nsleep 30\n"
        };
        let script = write_script(&directory, "teardown", script).unwrap();
        let started = Instant::now();
        let reason =
            run_script(&script, &directory, &directory, Duration::from_secs(5)).unwrap_err();
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "{:?}",
            started.elapsed()
        );
        assert!(reason.contains("ran longer"), "{reason}");
        // PowerShell holds its output until it exits, so a killed one says nothing.
        assert!(cfg!(windows) || reason.contains("stopping"), "{reason}");
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn a_powershell_script_has_a_bom_and_ends_with_its_last_failure() {
        let text = script_text("npm ci", true);
        assert!(text.starts_with("\u{feff}npm ci\n"));
        assert!(text.ends_with("exit $(if ($LASTEXITCODE) { $LASTEXITCODE } else { 1 }) }\n"));
        assert_eq!(script_text("npm ci", false), "npm ci");
    }
}
