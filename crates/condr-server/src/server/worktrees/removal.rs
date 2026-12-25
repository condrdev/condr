//! A Managed Worktree's removal (ADR 0085, ADR 0099): what it would take, shown first; its
//! declared teardown, run while its Panes still run; its Panes' shells stopped, the
//! worktree removed and, when asked, its branch deleted; or, should the removal fail, the
//! shells started again where they were.

use super::super::layout::{LayoutEffect, Refusal};
use super::*;
use condr_core::RepositoryCommands;
use condr_core::protocol::{Failure, RemovalPreview, Respond, WorkspaceQuery, kind};

/// A removal planned under the Session lock.
pub(in crate::server) struct RemovalPlan {
    workspace_id: WorkspaceId,
    parent_root: PathBuf,
    root: PathBuf,
    /// What goes with it, and what its declared teardown does.
    force: bool,
    delete_branch: bool,
    teardown: condr_core::protocol::WorktreeTeardown,
    approvals: std::collections::HashSet<String>,
    scripts: PathBuf,
}

impl RemovalPlan {
    /// Only a worktree Condr made is removed.
    pub(super) fn new(
        state: &RuntimeState,
        workspace_id: WorkspaceId,
        force: bool,
        delete_branch: bool,
        teardown: &condr_core::protocol::WorktreeTeardown,
    ) -> Result<Self, String> {
        let workspace = state
            .session
            .workspace(workspace_id)
            .ok_or_else(|| "unknown Workspace".to_string())?;
        let association = workspace
            .worktree()
            .filter(|association| association.is_managed())
            .ok_or_else(|| "Condr can only remove worktrees it created".to_string())?;
        Ok(Self {
            workspace_id,
            parent_root: association.parent_root_directory().to_path_buf(),
            root: workspace.root_directory().to_path_buf(),
            force,
            delete_branch,
            teardown: teardown.clone(),
            approvals: state.approvals.clone(),
            scripts: state.scripts_directory.clone(),
        })
    }

    /// Off the lock: whether it may go, then its teardown.
    pub(super) fn prepare(self) -> Result<Removing, Refusal> {
        let Self {
            workspace_id,
            parent_root,
            root,
            force,
            delete_branch,
            teardown,
            approvals,
            scripts,
        } = self;
        let (parent, child) = super::linked(&parent_root, &root)?;
        // Forced or not, before the teardown: a folder a removal stopped in half way is no
        // longer a worktree, and the repository found above it is not the one to tear down.
        validate_worktree_removal(&parent, &child, force).map_err(|error| error.to_string())?;
        // The teardown runs first, while the Panes still run (ADR 0085).
        let approve = tear_down(parent.root(), child.root(), teardown, &approvals, &scripts)?;
        Ok(Removing {
            workspace_id,
            parent,
            child,
            restart_specs: Vec::new(),
            stopped_terminals: Vec::new(),
            held_chats: Vec::new(),
            force,
            delete_branch,
            approve,
        })
    }
}

/// Whether the Managed Worktree at `root` would go without being forced, for a Task's
/// archive, which keeps one that would not (ADR 0085).
pub(in crate::server) fn removable(parent_root: &Path, root: &Path) -> Result<(), String> {
    let (parent, child) = super::linked(parent_root, root)?;
    validate_worktree_removal(&parent, &child, false).map_err(|error| error.to_string())
}

/// Where a Pane's shell starts again when the removal fails.
struct TerminalRestartSpec {
    pane_id: PaneId,
    cwd: PathBuf,
    size: TerminalSize,
}

/// A removal whose teardown ran, until its worktree goes.
pub(in crate::server) struct Removing {
    pub(super) workspace_id: WorkspaceId,
    parent: GitRepository,
    child: GitRepository,
    restart_specs: Vec<TerminalRestartSpec>,
    stopped_terminals: Vec<(PaneId, TerminalRuntime)>,
    /// The Chats at work in it, which start nothing until it is decided (ADR 0115).
    held_chats: Vec<(PaneId, Option<Arc<ChatProcess>>)>,
    force: bool,
    delete_branch: bool,
    /// A teardown that ran on the strength of this request, approved as it commits.
    approve: Option<String>,
}

/// A worktree gone from disk, whose Workspace closes on commit.
pub(in crate::server) struct Removed {
    workspace_id: WorkspaceId,
    approve: Option<String>,
    held_chats: Vec<PaneId>,
    /// Why the branch asked to go with it stays, which the requester hears.
    pub(super) kept_branch: Option<String>,
}

/// A removal that failed, with the shells started again in its Panes, those that could
/// not start, and the cwds the stopped ones last had.
pub(in crate::server) struct RemovalFailure {
    pub(in crate::server) message: String,
    pub(in crate::server) restarted: Vec<(PaneId, TerminalRuntime, mpsc::Receiver<TerminalUpdate>)>,
    pub(in crate::server) exited: Vec<(PaneId, TerminalRuntime)>,
    pub(in crate::server) cwds: Vec<(PaneId, PathBuf)>,
    pub(in crate::server) held_chats: Vec<PaneId>,
}

impl Removing {
    /// Under the lock: the Workspace is still the Managed one planned for, and its Panes'
    /// shells come out of the Session to stop off the lock.
    pub(super) fn approve(&mut self, state: &mut RuntimeState) -> Result<(), String> {
        let workspace = state
            .session
            .workspace(self.workspace_id)
            .filter(|workspace| {
                workspace.root_directory() == self.child.root()
                    && workspace
                        .worktree()
                        .is_some_and(|association| association.is_managed())
            })
            .ok_or_else(|| "managed Workspace changed while preparing removal".to_string())?;
        let root = workspace.root_directory().to_path_buf();
        let pane_ids = workspace
            .tabs()
            .iter()
            .flat_map(|tab| tab.panes())
            .map(|pane| pane.id())
            .collect::<Vec<_>>();
        for pane_id in pane_ids {
            if let Some((runtime, exited)) = state.terminals.take(pane_id) {
                if !exited {
                    let cwd = state
                        .session
                        .pane(pane_id)
                        .and_then(|pane| pane.cwd())
                        .unwrap_or(&root)
                        .to_path_buf();
                    self.restart_specs.push(TerminalRestartSpec {
                        pane_id,
                        cwd,
                        size: runtime.size(),
                    });
                }
                self.stopped_terminals.push((pane_id, runtime));
            }
        }
        self.held_chats = state.hold_chats(self.workspace_id, &root);
        Ok(())
    }

    /// Off the lock: its shells stop, then the worktree goes with its branch when asked;
    /// should either fail, the shells start again where they were.
    pub(super) fn finish(self, launch: &ShellLaunch) -> Result<Removed, RemovalFailure> {
        let Self {
            workspace_id,
            parent,
            child,
            restart_specs,
            mut stopped_terminals,
            held_chats,
            force,
            delete_branch,
            approve,
        } = self;
        let mut close_errors = Vec::new();
        let mut final_cwds = std::collections::HashMap::new();
        for (pane_id, runtime) in &mut stopped_terminals {
            let cwd_probe = runtime.cwd_probe();
            let before_close = cwd_probe.observe();
            if let Err(error) = runtime.close() {
                close_errors.push(format!("Pane {}: {error}", pane_id.as_u64()));
            }
            if let Some(cwd) = shutdown_cwd(before_close, cwd_probe.observe()) {
                final_cwds.insert(*pane_id, cwd);
            }
        }
        for (pane_id, process) in &held_chats {
            if let Some(Err(error)) = process.as_ref().map(|process| process.end()) {
                close_errors.push(format!("Pane {}: {error}", pane_id.as_u64()));
            }
        }
        let held_chats = held_chats.into_iter().map(|(pane_id, _)| pane_id).collect();
        let removal = if close_errors.is_empty() {
            remove_worktree(&parent, &child, force).map_err(|error| error.to_string())
        } else {
            Err(format!(
                "failed to end what runs in the worktree before removing it: {}",
                close_errors.join(", ")
            ))
        };
        match removal {
            Ok(()) => {
                let kept_branch = delete_branch
                    .then(|| delete_removed_branch(&parent, &child))
                    .flatten();
                Ok(Removed {
                    workspace_id,
                    approve,
                    held_chats,
                    kept_branch,
                })
            }
            Err(mut message) => {
                let mut restarted = Vec::new();
                let mut exited = Vec::new();
                let mut restart_errors = Vec::new();
                for spec in restart_specs {
                    let cwd = final_cwds.get(&spec.pane_id).cloned().unwrap_or(spec.cwd);
                    match TerminalRuntime::spawn_shell(
                        &cwd,
                        spec.size,
                        launch.shell(),
                        Some(&launch.pane_environment(
                            spec.pane_id,
                            (
                                Some(child.root().to_path_buf()),
                                Some(parent.root().to_path_buf()),
                            ),
                        )),
                    ) {
                        Ok(mut runtime) => {
                            let updates = runtime
                                .take_updates()
                                .expect("new Terminal update receiver exists");
                            restarted.push((spec.pane_id, runtime, updates));
                            if let Some(index) = stopped_terminals
                                .iter()
                                .position(|(pane_id, _)| *pane_id == spec.pane_id)
                            {
                                stopped_terminals.swap_remove(index);
                            }
                        }
                        Err(restart_error) => {
                            restart_errors.push(format!(
                                "Pane {} in {}: {restart_error}",
                                spec.pane_id.as_u64(),
                                cwd.display()
                            ));
                            if let Some(index) = stopped_terminals
                                .iter()
                                .position(|(pane_id, _)| *pane_id == spec.pane_id)
                            {
                                exited.push(stopped_terminals.swap_remove(index));
                            }
                        }
                    }
                }
                exited.extend(stopped_terminals);
                if !restart_errors.is_empty() {
                    message.push_str("; failed to restart terminals after removal failed: ");
                    message.push_str(&restart_errors.join(", "));
                }
                Err(RemovalFailure {
                    message,
                    restarted,
                    exited,
                    cwds: final_cwds.into_iter().collect(),
                    held_chats,
                })
            }
        }
    }
}

impl Removed {
    /// A removal of `workspace_id` that has nothing left to do off the lock.
    #[cfg(test)]
    pub(in crate::server) fn new(workspace_id: WorkspaceId) -> Self {
        Self {
            workspace_id,
            approve: None,
            held_chats: Vec::new(),
            kept_branch: None,
        }
    }

    /// Under the lock: the teardown it ran is approved, and its Workspace closes.
    pub(super) fn commit(self, state: &mut RuntimeState) -> Result<LayoutEffect, String> {
        if let Some(key) = self.approve {
            state.approve(key);
        }
        // One of another Workspace is not closed, and says that its folder is gone.
        state.release_chats(&self.held_chats);
        let mut candidate = state.session.clone();
        candidate
            .workspace(self.workspace_id)
            .filter(|workspace| {
                workspace
                    .worktree()
                    .is_some_and(|association| association.is_managed())
            })
            .ok_or_else(|| "managed Workspace changed while removing its worktree".to_string())?;
        let closed = candidate
            .close_workspace(self.workspace_id)
            .expect("validated Workspace exists");
        commit_layout_candidate(state, candidate, Some(closed), None)
    }
}

/// Starts the shells a failed removal stopped again in their Panes, and keeps the ones that
/// could not start as exited; the answer is the removal's failure.
pub(in crate::server) fn restore_failed_removal(
    state: &Arc<Mutex<RuntimeState>>,
    lifecycle: &Arc<ServerLifecycle>,
    failure: RemovalFailure,
) -> String {
    let RemovalFailure {
        message,
        restarted,
        exited,
        cwds,
        held_chats,
    } = failure;
    let mut started = Vec::new();
    let mut discarded = Vec::new();
    let mut guard = state.lock().or_abort();
    guard.record_terminal_cwds(cwds);
    if lifecycle.is_stopping() {
        drop(guard);
        // Shutdown owns the final Snapshot; it must not acquire fresh terminals.
        drop(restarted);
        drop(exited);
        return message;
    }
    guard.release_chats(&held_chats);
    let mut cleared_agents = Vec::new();
    for (pane_id, runtime, updates) in restarted {
        if guard.session.pane(pane_id).is_none() || guard.terminals.get(pane_id).is_some() {
            discarded.push(runtime);
            continue;
        }
        if guard.agents.remove(&pane_id).is_some() {
            cleared_agents.push(pane_id);
        }
        started.push(guard.install_terminal(pane_id, runtime, updates));
    }
    for pane_id in cleared_agents {
        guard.publish_background(SessionEvent::AgentChanged {
            pane_id,
            agent: None,
        });
    }
    for (pane_id, runtime) in exited {
        guard.restore_exited_terminal(pane_id, runtime);
    }
    let clients = guard.subscribers.keys().copied().collect::<Vec<_>>();
    drop(guard);
    start_monitors(state, lifecycle, started);
    drop(discarded);
    for client_id in clients {
        flush_terminal_render(state, client_id);
    }
    message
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
fn tear_down(
    repository: &Path,
    worktree: &Path,
    teardown: condr_core::protocol::WorktreeTeardown,
    approvals: &std::collections::HashSet<String>,
    scripts: &Path,
) -> Result<Option<String>, Refusal> {
    use condr_core::protocol::WorktreeTeardown;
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
    let script = super::super::scripts::write_script(scripts, "teardown", command)
        .map_err(|error| format!("cannot write the teardown's script: {error}"))?;
    run_script(&script, worktree, repository, TEARDOWN_TIMEOUT).map_err(|reason| Refusal {
        reason: format!("the teardown failed, so the worktree stays: {reason}"),
        kind: kind::TEARDOWN_FAILED,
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
    let status = tree.wait_for(timeout).map_err(|error| error.to_string())?;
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
fn delete_removed_branch(parent: &GitRepository, child: &GitRepository) -> Option<String> {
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

/// `PreviewWorktreeRemoval`: what removing the Managed Worktree would do; Git status and a
/// file read (ADR 0085).
pub(super) fn preview(
    requester: &Requester,
    request: WorkspaceQuery,
    respond: Respond<RemovalPreview>,
) -> bool {
    let planned = {
        let state = requester.state.lock().or_abort();
        checked_workspace(&state, request.workspace_id)
            .map_err(unknown_workspace)
            .and_then(|workspace| {
                let association = workspace
                    .worktree()
                    .filter(|association| association.is_managed())
                    .ok_or_else(|| {
                        Failure::new(kind::REJECTED, "Condr can only remove worktrees it created")
                    })?;
                Ok((
                    workspace.root_directory().to_path_buf(),
                    association.parent_root_directory().to_path_buf(),
                    association.base_branch().map(str::to_owned),
                    state.approvals.clone(),
                ))
            })
    };
    requester.off_loop_call(Shutdown::Abandons, respond, move || {
        let (root, parent_root, base, approvals) = planned?;
        describe(&root, &parent_root, base.as_deref(), &approvals)
    })
}

/// The paths a removal preview names before it counts the rest (ADR 0085).
const REMOVAL_PREVIEW_PATHS: usize = 10;

/// What removing the worktree at `root` would take with it and run first (ADR 0085).
fn describe(
    root: &Path,
    parent_root: &Path,
    base: Option<&str>,
    approvals: &std::collections::HashSet<String>,
) -> Result<RemovalPreview, Failure> {
    let git = |error: String| Failure::new(kind::GIT_FAILED, error);
    let (_, child) = super::linked(parent_root, root).map_err(git)?;
    let blockers = child
        .removal_blockers()
        .map_err(|error| git(error.to_string()))?;
    let changes: Vec<String> = blockers
        .changes
        .into_iter()
        .chain(blockers.submodules)
        .collect();
    let parent_root = condr_core::commands_root(parent_root);
    let commands = condr_core::RepositoryCommands::read(&parent_root)
        .map_err(|error| Failure::new(kind::IO, error))?;
    let teardown_approved = commands
        .teardown_approval(&parent_root)
        .is_some_and(|key| approvals.contains(&key));
    Ok(RemovalPreview {
        root_directory: root.to_path_buf(),
        branch: child.branch().map(str::to_owned),
        unmerged: child
            .unmerged_commits(base)
            .map_err(|error| git(error.to_string()))?,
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
        let script =
            super::super::super::scripts::write_script(&directory, "teardown", script).unwrap();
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
}
