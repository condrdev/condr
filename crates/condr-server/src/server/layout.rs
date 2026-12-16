mod operation;

use super::*;
pub(super) use operation::{ClientLayouts, Layouts};

pub(super) struct LayoutEffect {
    pub(super) result: LayoutResult,
    /// What every subscriber learns: the new structure, or, for `ActivateWorkspace` and
    /// `ActivateTab`, which change nothing, the request to show a target (ADR 0021).
    pub(super) event: SessionEvent,
    pub(super) started_terminals: Vec<StartedTerminal>,
    pub(super) removed_terminals: Vec<TerminalRuntime>,
}

pub(super) enum ExternalLayoutPlan {
    CreateWorkspace {
        root: PathBuf,
        name: Option<String>,
    },
    /// The run configuration `name` of the `condr.toml` the Workspace follows (ADR 0084,
    /// ADR 0086, ADR 0088), read off the lock: its repository's for a worktree.
    RunCommand {
        workspace_id: WorkspaceId,
        root: PathBuf,
        name: String,
        command: String,
        approve: bool,
        restart: bool,
        scripts: PathBuf,
    },
    CreateWorkspaceDirectory {
        parent: PathBuf,
        directory_name: String,
        name: Option<String>,
        clone_url: Option<String>,
    },
    CreateWorktree {
        parent_workspace_id: WorkspaceId,
        parent_root: PathBuf,
        branch: String,
        start: Option<String>,
        worktree_root: Option<PathBuf>,
        /// The folder the person chose, else the Server's rule (ADR 0087).
        root_directory: Option<PathBuf>,
        /// What its declared setup does (ADR 0084), whether the include file is copied
        /// (ADR 0087), and who hears what failed to copy.
        setup: condr_core::WorktreeSetup,
        copy_include: bool,
        requester: Option<ClientWriter>,
    },
    OpenWorktree {
        parent_workspace_id: WorkspaceId,
        parent_root: PathBuf,
        root: PathBuf,
    },
    RemoveWorktree {
        workspace_id: WorkspaceId,
        parent_root: PathBuf,
        root: PathBuf,
        /// ADR 0085: what goes with it, and what its declared teardown does.
        force: bool,
        delete_branch: bool,
        teardown: condr_core::protocol::WorktreeTeardown,
        approvals: std::collections::HashSet<String>,
        scripts: PathBuf,
    },
}

pub(super) struct TerminalRestartSpec {
    pub(super) pane_id: PaneId,
    pub(super) cwd: PathBuf,
    pub(super) size: TerminalSize,
}

pub(super) enum PreparedExternalLayout {
    RunCommand {
        workspace_id: WorkspaceId,
        name: String,
        /// What approving the command records, and its script, written.
        key: String,
        script: PathBuf,
        approve: bool,
        restart: bool,
        parallel: bool,
    },
    CreateWorkspace {
        root: PathBuf,
        git: Vec<GitRepository>,
        name: Option<String>,
        /// The Server made `root`, so a Workspace that is not created after all takes it
        /// back while it is still empty (ADR 0059).
        made_directory: bool,
        clone_url: Option<String>,
    },
    CreateWorktree {
        parent_workspace_id: WorkspaceId,
        parent_root: PathBuf,
        parent: GitRepository,
        child: GitRepository,
        /// The parent's branch the new one forked from, the worktree's base (ADR 0034).
        base_branch: Option<String>,
        /// The branch it made and the commit it made it at: a creation that fails deletes
        /// it again unless something moved it since (ADR 0068, ADR 0083).
        created_branch: Option<(String, String)>,
        /// What makes a checkout Condr just made ready (ADR 0084); `None` for one reopened.
        readiness: Option<super::worktree_setup::Readiness>,
    },
    OpenWorktree {
        parent_workspace_id: WorkspaceId,
        parent_root: PathBuf,
        child: GitRepository,
    },
    RemoveWorktreeReady {
        workspace_id: WorkspaceId,
        parent: GitRepository,
        child: GitRepository,
        restart_specs: Vec<TerminalRestartSpec>,
        stopped_terminals: Vec<(PaneId, TerminalRuntime)>,
        force: bool,
        delete_branch: bool,
        /// A teardown that ran on the strength of this request, approved as it commits.
        approve: Option<String>,
    },
    RemoveWorktree {
        workspace_id: WorkspaceId,
        approve: Option<String>,
        /// Why the branch asked to go with it stays, which the requester hears.
        kept_branch: Option<String>,
    },
}

pub(super) fn external_layout_plan(
    state: &RuntimeState,
    command: &LayoutCommand,
) -> Result<Option<ExternalLayoutPlan>, String> {
    let plan = match command {
        LayoutCommand::CreateWorkspace {
            root_directory,
            name,
        } => ExternalLayoutPlan::CreateWorkspace {
            root: root_directory.clone(),
            name: name.clone(),
        },
        LayoutCommand::CreateWorkspaceDirectory {
            parent_directory,
            directory_name,
            name,
            clone_url,
        } => ExternalLayoutPlan::CreateWorkspaceDirectory {
            parent: parent_directory.clone(),
            directory_name: directory_name.clone(),
            name: name.clone(),
            clone_url: clone_url.clone(),
        },
        LayoutCommand::CreateWorktree {
            parent_workspace_id,
            branch,
            start,
            setup,
            folder,
            copy_include,
        } => {
            let root_directory = folder.as_ref().map(worktree_folder).transpose()?;
            let parent_root = state
                .session
                .workspace(*parent_workspace_id)
                .ok_or_else(|| "unknown parent Workspace".to_string())?
                .root_directory()
                .to_path_buf();
            ExternalLayoutPlan::CreateWorktree {
                parent_workspace_id: *parent_workspace_id,
                parent_root,
                branch: branch.clone(),
                start: start.clone(),
                worktree_root: state.worktree_root.clone(),
                root_directory,
                setup: setup.clone(),
                copy_include: *copy_include,
                requester: None,
            }
        }
        LayoutCommand::OpenWorktree {
            parent_workspace_id,
            root_directory,
        } => {
            let parent_root = state
                .session
                .workspace(*parent_workspace_id)
                .ok_or_else(|| "unknown parent Workspace".to_string())?
                .root_directory()
                .to_path_buf();
            ExternalLayoutPlan::OpenWorktree {
                parent_workspace_id: *parent_workspace_id,
                parent_root,
                root: root_directory.clone(),
            }
        }
        LayoutCommand::RemoveWorktree {
            workspace_id,
            force,
            delete_branch,
            teardown,
        } => {
            let workspace = state
                .session
                .workspace(*workspace_id)
                .ok_or_else(|| "unknown Workspace".to_string())?;
            let association = workspace
                .worktree()
                .filter(|association| association.is_managed())
                .ok_or_else(|| "Condr can only remove worktrees it created".to_string())?;
            ExternalLayoutPlan::RemoveWorktree {
                workspace_id: *workspace_id,
                parent_root: association.parent_root_directory().to_path_buf(),
                root: workspace.root_directory().to_path_buf(),
                force: *force,
                delete_branch: *delete_branch,
                teardown: teardown.clone(),
                approvals: state.approvals.clone(),
                scripts: state.scripts_directory.clone(),
            }
        }
        LayoutCommand::RunCommand {
            workspace_id,
            name,
            command,
            approve,
            restart,
        } => ExternalLayoutPlan::RunCommand {
            workspace_id: *workspace_id,
            root: state
                .session
                .workspace(*workspace_id)
                .ok_or_else(|| "unknown Workspace".to_string())?
                .repository_root()
                .to_path_buf(),
            name: name.clone(),
            command: command.clone(),
            approve: *approve,
            restart: *restart,
            scripts: state.scripts_directory.clone(),
        },
        LayoutCommand::CreateTab { .. }
        | LayoutCommand::RenameWorkspace { .. }
        | LayoutCommand::RenameTab { .. }
        | LayoutCommand::ActivateWorkspace { .. }
        | LayoutCommand::ActivateTab { .. }
        | LayoutCommand::MoveWorkspace { .. }
        | LayoutCommand::MoveTab { .. }
        | LayoutCommand::SplitPane { .. }
        | LayoutCommand::FocusPane { .. }
        | LayoutCommand::FocusPaneDirection { .. }
        | LayoutCommand::ResizePane { .. }
        | LayoutCommand::SetSplitRatios { .. }
        | LayoutCommand::SwapPane { .. }
        | LayoutCommand::SwapPanes { .. }
        | LayoutCommand::MovePane { .. }
        | LayoutCommand::TogglePaneZoom { .. }
        | LayoutCommand::ClosePane { .. }
        | LayoutCommand::CloseTab { .. }
        | LayoutCommand::CloseWorkspace { .. }
        | LayoutCommand::ShowViewer { .. }
        | LayoutCommand::MoveTabInto { .. }
        | LayoutCommand::MovePaneToNewTab { .. }
        | LayoutCommand::MoveTabBeside { .. } => return Ok(None),
    };
    Ok(Some(plan))
}

/// A refused Layout request: its reason, and what a Client may do about it beyond
/// showing it. Any `String` error is one of kind `Other`.
#[derive(Debug)]
pub(super) struct Refusal {
    pub(super) reason: String,
    pub(super) kind: condr_core::protocol::LayoutRejection,
}

impl From<String> for Refusal {
    fn from(reason: String) -> Self {
        Self {
            reason,
            kind: condr_core::protocol::LayoutRejection::Other,
        }
    }
}

impl From<&str> for Refusal {
    fn from(reason: &str) -> Self {
        reason.to_owned().into()
    }
}

impl From<Refusal> for String {
    fn from(refusal: Refusal) -> Self {
        refusal.reason
    }
}

pub(super) fn prepare_external_layout(
    plan: ExternalLayoutPlan,
) -> Result<PreparedExternalLayout, Refusal> {
    match plan {
        ExternalLayoutPlan::RunCommand {
            workspace_id,
            root,
            name,
            command,
            approve,
            restart,
            scripts,
        } => {
            let root = condr_core::commands_root(&root);
            let commands = condr_core::RepositoryCommands::read(&root)?;
            let Some(parallel) = commands
                .run_configuration(&name)
                .filter(|run| run.command == command)
                .map(|run| run.parallel)
            else {
                return Err(format!(
                    "condr.toml no longer runs `{command}` as {name}; look at its [run] again"
                )
                .into());
            };
            let key = commands
                .run_approval(&root, &name)
                .expect("the command is there");
            let script = super::worktree_setup::write_script(&scripts, "run", &command)
                .map_err(|error| format!("cannot write the command's script: {error}"))?;
            Ok(PreparedExternalLayout::RunCommand {
                workspace_id,
                name,
                key,
                script,
                approve,
                restart,
                parallel,
            })
        }
        ExternalLayoutPlan::CreateWorkspace { root, name } => {
            validate_root_directory(&root)?;
            Ok(PreparedExternalLayout::CreateWorkspace {
                git: workspace_repositories(&root).unwrap_or_default(),
                root,
                name,
                made_directory: false,
                clone_url: None,
            })
        }
        ExternalLayoutPlan::CreateWorkspaceDirectory {
            parent,
            directory_name,
            name,
            clone_url,
        } => {
            let clone_url = clone_url
                .as_deref()
                .map(|url| condr_core::validate_clone_url(url).map(str::to_owned))
                .transpose()?;
            let root = workspace_directory(&parent, &directory_name)?;
            std::fs::create_dir(&root)
                .map_err(|error| format!("cannot create {}: {error}", root.display()))?;
            Ok(PreparedExternalLayout::CreateWorkspace {
                git: workspace_repositories(&root).unwrap_or_default(),
                root,
                name,
                made_directory: true,
                clone_url,
            })
        }
        ExternalLayoutPlan::CreateWorktree {
            parent_workspace_id,
            parent_root,
            branch,
            start,
            worktree_root,
            root_directory,
            setup,
            copy_include,
            requester,
        } => {
            let parent = discover_repository(&parent_root)
                .map_err(|error| error.to_string())?
                .ok_or_else(|| "parent Workspace is not a Git repository".to_string())?;
            let destination = root_directory.unwrap_or_else(|| {
                worktree_destination(parent.root(), branch.trim(), worktree_root.as_deref())
            });
            let (child, base_branch, created) =
                create_worktree_at(&parent, &branch, start.as_deref(), &destination)
                    .map_err(|error| error.to_string())?;
            let created_branch = created
                .then(|| {
                    child
                        .head()
                        .map(|commit| (branch.clone(), commit.to_owned()))
                })
                .flatten();
            let readiness = super::worktree_setup::Readiness::prepare(
                &parent,
                &child,
                setup,
                copy_include,
                requester,
            );
            // The shell starts in `apply_prepared_external_layout`, once the Pane exists
            // and its id can go into the shell's environment.
            Ok(PreparedExternalLayout::CreateWorktree {
                parent_workspace_id,
                parent_root,
                parent,
                child,
                base_branch,
                created_branch,
                readiness: Some(readiness),
            })
        }
        ExternalLayoutPlan::OpenWorktree {
            parent_workspace_id,
            parent_root,
            root,
        } => {
            validate_root_directory(&root)?;
            let parent = discover_repository(&parent_root)
                .map_err(|error| error.to_string())?
                .ok_or_else(|| "parent Workspace is not a Git repository".to_string())?;
            let child = open_worktree(&parent, root).map_err(|error| error.to_string())?;
            Ok(PreparedExternalLayout::OpenWorktree {
                parent_workspace_id,
                parent_root,
                child,
            })
        }
        ExternalLayoutPlan::RemoveWorktree {
            workspace_id,
            parent_root,
            root,
            force,
            delete_branch,
            teardown,
            approvals,
            scripts,
        } => {
            let parent = discover_repository(&parent_root)
                .map_err(|error| error.to_string())?
                .ok_or_else(|| "parent Workspace is not a Git repository".to_string())?;
            let child = discover_repository(&root)
                .map_err(|error| error.to_string())?
                .ok_or_else(|| "Workspace is not a Git worktree".to_string())?;
            // Forced or not, before the teardown: a folder a removal stopped in half way is no
            // longer a worktree, and the repository found above it is not the one to tear down.
            validate_worktree_removal(&parent, &child, force).map_err(|error| error.to_string())?;
            // The teardown runs first, while the Panes still run (ADR 0085).
            let approve = super::worktree_setup::tear_down(
                parent.root(),
                child.root(),
                teardown,
                &approvals,
                &scripts,
            )?;
            Ok(PreparedExternalLayout::RemoveWorktreeReady {
                workspace_id,
                parent,
                child,
                restart_specs: Vec::new(),
                stopped_terminals: Vec::new(),
                force,
                delete_branch,
                approve,
            })
        }
    }
}

/// `parent/name` for a new Workspace's folder, in a folder that exists (ADR 0059).
fn workspace_directory(parent: &std::path::Path, name: &str) -> Result<PathBuf, String> {
    validate_root_directory(parent)?;
    directory_in(parent, name)
}

/// A new worktree's folder, joined here with this Server's separator; git makes its
/// location when it does not exist yet (ADR 0087).
pub(super) fn worktree_folder(folder: &condr_core::WorktreeFolder) -> Result<PathBuf, String> {
    if !folder.location.is_absolute() {
        return Err(format!(
            "the location must be an absolute path: {}",
            folder.location.display()
        ));
    }
    directory_in(&folder.location, &folder.name)
}

/// `parent/name`, where `name` is one plain component: `PathBuf::join` would put a
/// drive-relative `C:foo` outside the parent on Windows (ADR 0059).
fn directory_in(parent: &std::path::Path, name: &str) -> Result<PathBuf, String> {
    condr_core::validate_directory_name(name)?;
    let mut components = std::path::Path::new(name).components();
    if !matches!(
        (components.next(), components.next()),
        (Some(std::path::Component::Normal(component)), None) if component == name
    ) {
        return Err(format!("{name} is not a directory name"));
    }
    Ok(parent.join(name))
}

pub(super) fn validate_root_directory(root: &std::path::Path) -> Result<(), String> {
    if !root.is_absolute() {
        return Err(format!(
            "root directory must be an absolute path: {}",
            root.display()
        ));
    }
    let metadata = std::fs::metadata(root)
        .map_err(|error| format!("cannot access root directory {}: {error}", root.display()))?;
    if !metadata.is_dir() {
        return Err(format!(
            "root directory is not a directory: {}",
            root.display()
        ));
    }
    Ok(())
}

pub(super) fn approve_external_layout(
    state: &mut RuntimeState,
    prepared: &mut PreparedExternalLayout,
) -> Result<(), String> {
    match prepared {
        PreparedExternalLayout::CreateWorktree {
            parent_workspace_id,
            parent_root,
            ..
        }
        | PreparedExternalLayout::OpenWorktree {
            parent_workspace_id,
            parent_root,
            ..
        } => {
            state
                .session
                .workspace(*parent_workspace_id)
                .filter(|workspace| workspace.root_directory() == parent_root)
                .ok_or_else(|| {
                    "parent Workspace changed while preparing its worktree".to_string()
                })?;
        }
        PreparedExternalLayout::RemoveWorktreeReady {
            workspace_id,
            child,
            restart_specs,
            stopped_terminals,
            ..
        } => {
            let workspace = state
                .session
                .workspace(*workspace_id)
                .filter(|workspace| {
                    workspace.root_directory() == child.root()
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
                        restart_specs.push(TerminalRestartSpec {
                            pane_id,
                            cwd,
                            size: runtime.size(),
                        });
                    }
                    stopped_terminals.push((pane_id, runtime));
                }
            }
        }
        PreparedExternalLayout::RunCommand { .. }
        | PreparedExternalLayout::CreateWorkspace { .. }
        | PreparedExternalLayout::RemoveWorktree { .. } => {}
    }
    Ok(())
}

pub(super) struct ExternalLayoutFinishError {
    pub(super) message: String,
    pub(super) restarted: Vec<(PaneId, TerminalRuntime, mpsc::Receiver<TerminalUpdate>)>,
    pub(super) exited: Vec<(PaneId, TerminalRuntime)>,
    pub(super) cwds: Vec<(PaneId, PathBuf)>,
}

pub(super) fn finish_external_layout(
    prepared: PreparedExternalLayout,
    launch: &ShellLaunch,
) -> Result<PreparedExternalLayout, ExternalLayoutFinishError> {
    match prepared {
        PreparedExternalLayout::RemoveWorktreeReady {
            workspace_id,
            parent,
            child,
            restart_specs,
            mut stopped_terminals,
            force,
            delete_branch,
            approve,
        } => {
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
            let removal = if close_errors.is_empty() {
                if force {
                    condr_core::remove_worktree_forced(&parent, &child)
                } else {
                    remove_worktree(&parent, &child)
                }
                .map_err(|error| error.to_string())
            } else {
                Err(format!(
                    "failed to close terminals before removing the worktree: {}",
                    close_errors.join(", ")
                ))
            };
            match removal {
                Ok(()) => {
                    let kept_branch = delete_branch
                        .then(|| super::worktree_setup::delete_removed_branch(&parent, &child))
                        .flatten();
                    Ok(PreparedExternalLayout::RemoveWorktree {
                        workspace_id,
                        approve,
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
                    Err(ExternalLayoutFinishError {
                        message,
                        restarted,
                        exited,
                        cwds: final_cwds.into_iter().collect(),
                    })
                }
            }
        }
        prepared @ (PreparedExternalLayout::RunCommand { .. }
        | PreparedExternalLayout::CreateWorkspace { .. }
        | PreparedExternalLayout::CreateWorktree { .. }
        | PreparedExternalLayout::OpenWorktree { .. }
        | PreparedExternalLayout::RemoveWorktree { .. }) => Ok(prepared),
    }
}

pub(super) fn cancel_prepared_external_layout(
    prepared: PreparedExternalLayout,
) -> Result<(), String> {
    match prepared {
        PreparedExternalLayout::CreateWorktree {
            parent,
            child,
            created_branch,
            ..
        } => {
            remove_worktree(&parent, &child).map_err(|error| {
                format!("failed to remove the prepared worktree during rollback: {error}")
            })?;
            delete_created_branch(&parent, created_branch);
        }
        PreparedExternalLayout::CreateWorkspace {
            root,
            made_directory: true,
            ..
        } => remove_made_directory(&root),
        PreparedExternalLayout::CreateWorkspace {
            made_directory: false,
            ..
        }
        | PreparedExternalLayout::RunCommand { .. }
        | PreparedExternalLayout::OpenWorktree { .. }
        | PreparedExternalLayout::RemoveWorktreeReady { .. }
        | PreparedExternalLayout::RemoveWorktree { .. } => {}
    }
    Ok(())
}

/// Takes back a directory the Server made for a Workspace that was not created, only
/// while it is still empty.
pub(super) fn remove_made_directory(root: &std::path::Path) {
    if let Err(error) = std::fs::remove_dir(root) {
        tracing::warn!("left {} behind: {error}", root.display());
    }
}

pub(super) fn prepared_worktree_failure(
    parent: &GitRepository,
    child: &GitRepository,
    created_branch: Option<(String, String)>,
    message: String,
) -> String {
    match remove_worktree(parent, child) {
        Ok(()) => {
            delete_created_branch(parent, created_branch);
            message
        }
        Err(error) => format!("{message}; failed to remove the prepared worktree: {error}"),
    }
}

/// Deletes the branch a failed worktree creation made, once its worktree is gone, unless
/// something moved it since (ADR 0083).
fn delete_created_branch(parent: &GitRepository, created_branch: Option<(String, String)>) {
    if let Some((branch, commit)) = created_branch
        && let Err(error) = condr_core::delete_branch_at(parent, &branch, &commit)
    {
        tracing::warn!("a failed worktree creation left its branch {branch}: {error}");
    }
}

pub(super) fn apply_layout_command(
    state: &mut RuntimeState,
    command: LayoutCommand,
) -> Result<LayoutEffect, String> {
    let mut candidate = state.session.clone();
    let mut new_pane = None;
    let mut closed = None;
    let mut result = LayoutResult::Changed;
    let mut preserve_focus = false;

    match command {
        LayoutCommand::CreateWorkspace {
            root_directory,
            name,
        } => {
            let workspace_id = candidate
                .create_workspace(root_directory)
                .ok_or_else(|| "Session Workspace limit reached".to_string())?;
            if let Some(name) = name
                && !candidate.rename_workspace(workspace_id, name)
            {
                return Err("empty Workspace name".into());
            }
            let tab = &candidate
                .workspace(workspace_id)
                .expect("new Workspace exists")
                .tabs()[0];
            let pane_id = tab
                .focused_pane()
                .expect("a new Workspace opens on a terminal Tab")
                .id();
            result = LayoutResult::WorkspaceCreated {
                workspace_id,
                tab_id: tab.id(),
                pane_id,
            };
            new_pane = Some(pane_id);
        }
        LayoutCommand::CreateWorktree { .. }
        | LayoutCommand::OpenWorktree { .. }
        | LayoutCommand::RemoveWorktree { .. }
        | LayoutCommand::RunCommand { .. }
        | LayoutCommand::CreateWorkspaceDirectory { .. } => {
            return Err("external layout command was not prepared".into());
        }
        LayoutCommand::CreateTab {
            workspace_id,
            name,
            cwd_from,
        } => {
            let tab_id = candidate
                .create_tab(workspace_id, cwd_from)
                .ok_or_else(|| "unknown Workspace or Session Tab limit reached".to_string())?;
            new_pane = Some(
                candidate
                    .tab(tab_id)
                    .expect("new Tab exists")
                    .focused_pane()
                    .expect("a new Tab is a terminal Tab")
                    .id(),
            );
            if let Some(name) = name
                && !candidate.rename_tab(tab_id, name)
            {
                return Err("empty Tab name".into());
            }
            result = LayoutResult::TabCreated {
                tab_id,
                pane_id: new_pane.unwrap(),
            };
        }
        LayoutCommand::RenameWorkspace { workspace_id, name } => {
            if !candidate.rename_workspace(workspace_id, name) {
                return Err("unknown Workspace or empty name".into());
            }
        }
        LayoutCommand::RenameTab { tab_id, name } => {
            if !candidate.rename_tab(tab_id, name) {
                return Err("unknown Tab or empty name".into());
            }
        }
        // Activation changes no Session state: it is a request every viewer receives and
        // acts on for itself (ADR 0021).
        LayoutCommand::ActivateWorkspace { workspace_id } => {
            if candidate.workspace(workspace_id).is_none() {
                return Err("unknown Workspace".into());
            }
            return Ok(LayoutEffect::activated(workspace_id, None));
        }
        LayoutCommand::ActivateTab { tab_id } => {
            let Some(workspace) = candidate
                .workspaces()
                .iter()
                .find(|workspace| workspace.tab(tab_id).is_some())
            else {
                return Err("unknown Tab".into());
            };
            return Ok(LayoutEffect::activated(workspace.id(), Some(tab_id)));
        }
        LayoutCommand::MoveWorkspace {
            workspace_id,
            target_index,
        } => {
            if candidate.workspace(workspace_id).is_none() {
                return Err("unknown Workspace".into());
            }
            if target_index as usize >= candidate.workspaces().len() {
                return Err("Workspace target index is out of range".into());
            }
            candidate.move_workspace(workspace_id, target_index as usize);
        }
        LayoutCommand::MoveTab {
            tab_id,
            target_index,
        } => {
            let Some(workspace) = candidate
                .workspaces()
                .iter()
                .find(|workspace| workspace.tabs().iter().any(|tab| tab.id() == tab_id))
            else {
                return Err("unknown Tab".into());
            };
            if target_index as usize >= workspace.tabs().len() {
                return Err("Tab target index is out of range".into());
            }
            candidate.move_tab(tab_id, target_index as usize);
        }
        LayoutCommand::SplitPane {
            pane_id,
            direction,
            focus,
        } => {
            new_pane = Some(
                candidate
                    .split_pane(pane_id, direction, 0.5)
                    .ok_or_else(|| {
                        "unknown Pane or Session Pane/layout depth limit reached".to_string()
                    })?,
            );
            result = LayoutResult::PaneCreated {
                pane_id: new_pane.unwrap(),
            };
            preserve_focus = !focus;
        }
        LayoutCommand::FocusPane { pane_id } => {
            if !candidate.focus_pane(pane_id) {
                return Err("unknown Pane".into());
            }
        }
        LayoutCommand::FocusPaneDirection { pane_id, direction } => {
            if candidate.pane(pane_id).is_none() {
                return Err("unknown Pane".into());
            }
            candidate.focus_pane_in_direction(pane_id, direction);
        }
        LayoutCommand::ResizePane {
            pane_id,
            direction,
            amount,
        } => {
            if candidate.pane(pane_id).is_none() {
                return Err("unknown Pane".into());
            }
            if !amount.is_finite() || amount <= 0.0 {
                return Err("Pane resize amount must be a positive finite number".into());
            }
            candidate.resize_pane(pane_id, direction, amount);
        }
        LayoutCommand::SetSplitRatios { tab_id, ratios } => {
            let tab = candidate
                .tab(tab_id)
                .ok_or_else(|| "unknown Tab".to_string())?;
            if tab.layout().is_none() {
                return Err("a viewer Tab has no Panes to size".into());
            }
            if ratios.iter().any(|ratio| !ratio.is_finite()) {
                return Err("split ratios must be finite".into());
            }
            if ratios.len() != tab.panes().len().saturating_sub(1) {
                return Err("split ratio count does not match the Tab layout".into());
            }
            candidate.set_tab_split_ratios(tab_id, &ratios);
        }
        LayoutCommand::SwapPane { pane_id, direction } => {
            if candidate.pane(pane_id).is_none() {
                return Err("unknown Pane".into());
            }
            candidate.swap_pane(pane_id, direction);
        }
        LayoutCommand::SwapPanes { pane_id, other } => {
            if candidate.pane(pane_id).is_none() || candidate.pane(other).is_none() {
                return Err("unknown Pane".into());
            }
            if !candidate.swap_panes(pane_id, other) {
                return Err("Panes must differ and share a Tab".into());
            }
        }
        LayoutCommand::MovePane {
            pane_id,
            target_pane_id,
            side,
        } => {
            if candidate.pane(pane_id).is_none() || candidate.pane(target_pane_id).is_none() {
                return Err("unknown Pane".into());
            }
            if !candidate.move_pane(pane_id, target_pane_id, side) {
                return Err("Panes must differ, share a Workspace, and fit the layout".into());
            }
        }
        LayoutCommand::TogglePaneZoom { pane_id } => {
            if candidate.pane(pane_id).is_none() {
                return Err("unknown Pane".into());
            }
            candidate.toggle_pane_zoom(pane_id);
        }
        LayoutCommand::ClosePane { pane_id } => {
            closed = Some(
                candidate
                    .close_pane(pane_id)
                    .ok_or_else(|| "unknown Pane".to_string())?,
            );
        }
        LayoutCommand::CloseTab { tab_id } => {
            closed = Some(
                candidate
                    .close_tab(tab_id)
                    .ok_or_else(|| "unknown Tab".to_string())?,
            );
        }
        LayoutCommand::CloseWorkspace { workspace_id } => {
            closed = Some(
                candidate
                    .close_workspace(workspace_id)
                    .ok_or_else(|| "unknown Workspace".to_string())?,
            );
        }
        LayoutCommand::ShowViewer {
            workspace_id,
            viewer,
        } => {
            // A viewer runs nothing: no terminal starts for it (ADR 0078).
            let (tab_id, pane_id) =
                candidate.show_viewer(workspace_id, viewer).ok_or_else(|| {
                    "unknown Workspace, invalid path, or Session Tab limit reached".to_string()
                })?;
            result = LayoutResult::ViewerShown { tab_id, pane_id };
        }
        LayoutCommand::MoveTabInto {
            tab_id,
            target_pane_id,
            side,
        } => {
            if !candidate.move_tab_into(tab_id, target_pane_id, side) {
                return Err(
                    "the Tab and the Pane must share a Workspace, be apart, and fit the layout"
                        .into(),
                );
            }
        }
        LayoutCommand::MoveTabBeside {
            tab_id,
            other_tab_id,
            side,
        } => {
            if !candidate.move_tab_beside(tab_id, other_tab_id, side) {
                return Err(
                    "the two Tabs must share a Workspace, be apart, and fit the layout".into(),
                );
            }
        }
        LayoutCommand::MovePaneToNewTab { pane_id } => {
            let tab_id = candidate.move_pane_to_new_tab(pane_id).ok_or_else(|| {
                "unknown Pane, a Tab's only Pane, or Session Tab limit reached".to_string()
            })?;
            result = LayoutResult::TabCreated { tab_id, pane_id };
        }
    }

    if preserve_focus {
        candidate.preserve_focus_from(&state.session);
    }
    let started = if let Some(pane_id) = new_pane {
        let cwd = candidate
            .pane(pane_id)
            .and_then(|pane| pane.cwd())
            .ok_or_else(|| "new Pane has no working directory".to_string())?;
        let launch = state.shell_launch();
        let roots = super::workspace_roots(candidate.workspace_for_pane(pane_id));
        let mut runtime = TerminalRuntime::spawn_shell(
            cwd,
            TerminalSize::new(24, 80),
            launch.shell(),
            Some(&launch.pane_environment(pane_id, roots)),
        )
        .map_err(|error| format!("failed to start terminal: {error}"))?;
        let updates = runtime
            .take_updates()
            .expect("new Terminal update receiver exists");
        Some((pane_id, runtime, updates))
    } else {
        None
    };

    let mut effect = commit_layout_candidate(state, candidate, closed, started)?;
    effect.result = result;
    Ok(effect)
}

/// The Pane a new Pane of `command` takes its cwd from (ADR 0005), with the Workspace that
/// Pane must be in; `None` for a command whose new Pane, if any, inherits none.
pub(super) fn layout_cwd_source(command: &LayoutCommand) -> Option<(PaneId, Option<WorkspaceId>)> {
    match command {
        LayoutCommand::CreateTab {
            workspace_id,
            cwd_from,
            ..
        } => cwd_from.map(|pane_id| (pane_id, Some(*workspace_id))),
        LayoutCommand::SplitPane { pane_id, .. } => Some((*pane_id, None)),
        LayoutCommand::CreateWorkspace { .. }
        | LayoutCommand::CreateWorkspaceDirectory { .. }
        | LayoutCommand::CreateWorktree { .. }
        | LayoutCommand::RunCommand { .. }
        | LayoutCommand::OpenWorktree { .. }
        | LayoutCommand::RemoveWorktree { .. }
        | LayoutCommand::RenameWorkspace { .. }
        | LayoutCommand::RenameTab { .. }
        | LayoutCommand::ActivateWorkspace { .. }
        | LayoutCommand::ActivateTab { .. }
        | LayoutCommand::MoveWorkspace { .. }
        | LayoutCommand::MoveTab { .. }
        | LayoutCommand::FocusPane { .. }
        | LayoutCommand::FocusPaneDirection { .. }
        | LayoutCommand::ResizePane { .. }
        | LayoutCommand::SetSplitRatios { .. }
        | LayoutCommand::SwapPane { .. }
        | LayoutCommand::SwapPanes { .. }
        | LayoutCommand::MovePane { .. }
        | LayoutCommand::TogglePaneZoom { .. }
        | LayoutCommand::ClosePane { .. }
        | LayoutCommand::CloseTab { .. }
        | LayoutCommand::CloseWorkspace { .. }
        | LayoutCommand::ShowViewer { .. }
        | LayoutCommand::MoveTabInto { .. }
        | LayoutCommand::MovePaneToNewTab { .. }
        | LayoutCommand::MoveTabBeside { .. } => None,
    }
}

pub(super) fn commit_layout_candidate(
    state: &mut RuntimeState,
    candidate: Session,
    closed: Option<condr_core::CloseOutcome>,
    started: Option<(PaneId, TerminalRuntime, mpsc::Receiver<TerminalUpdate>)>,
) -> Result<LayoutEffect, String> {
    let next_snapshot = candidate.snapshot();
    validate_persistable_snapshot(&next_snapshot)?;
    let durable_changed = next_snapshot != state.session.snapshot();
    // In the same step: a Task whose Workspace closes lets go of it (ADR 0068).
    let released_tasks = state.release_closed_task_workspaces(&candidate);
    state.session = candidate;
    for task in released_tasks {
        state.task_changed(task);
    }
    // Each part of the Server lets go of what it kept for what closed.
    state.git_workspaces_closed();
    let mut removed_terminals = Vec::new();
    if let Some(closed) = closed {
        for pane_id in closed.panes() {
            removed_terminals.extend(state.terminal_pane_closed(*pane_id));
            state.agent_pane_closed(*pane_id);
            state.team_pane_closed(*pane_id);
        }
        state.team_workspaces_closed();
    }
    let started_terminals = started
        .map(|(pane_id, runtime, updates)| state.install_terminal(pane_id, runtime, updates));
    if durable_changed {
        state.schedule_snapshot(next_snapshot);
    }
    Ok(LayoutEffect {
        result: LayoutResult::Changed,
        event: state.layout_changed_event(),
        started_terminals: started_terminals.into_iter().collect(),
        removed_terminals,
    })
}

/// A new Tab for the run configuration `name`, named after it, `dev (2)` beside another
/// one, where its command runs once the shell is at its prompt (ADR 0088).
pub(super) fn open_run_tab(
    state: &mut RuntimeState,
    workspace_id: WorkspaceId,
    name: String,
    script: PathBuf,
) -> Result<LayoutEffect, String> {
    let taken: Vec<String> = state
        .session
        .workspace(workspace_id)
        .ok_or_else(|| "unknown Workspace".to_string())?
        .tabs()
        .iter()
        .map(|tab| tab.name().to_owned())
        .collect();
    let title = std::iter::once(name.clone())
        .chain((2..).map(|instance| format!("{name} ({instance})")))
        .find(|title| !taken.contains(title))
        .expect("an unbounded sequence has a free name");
    let mut effect = apply_layout_command(
        state,
        LayoutCommand::CreateTab {
            workspace_id,
            name: Some(title),
            cwd_from: None,
        },
    )?;
    if let LayoutResult::TabCreated { tab_id, pane_id } = effect.result {
        // The Tab's configuration is part of its structure: Clients and the Snapshot hear
        // of the Tab with it.
        state.session.set_tab_run(tab_id, Some(name));
        state.schedule_snapshot(state.session.snapshot());
        effect.event = state.layout_changed_event();
        state.queue_run(pane_id, script);
    }
    Ok(effect)
}

/// Starts the monitors of the terminals a layout change started.
pub(super) fn start_monitors(
    state: &Arc<Mutex<RuntimeState>>,
    lifecycle: &Arc<ServerLifecycle>,
    started: Vec<StartedTerminal>,
) {
    for (pane_id, instance_id, updates, agent_probe, cwd_probe, notice_probe, view_source) in
        started
    {
        monitor_terminal(TerminalMonitor {
            pane_id,
            instance_id,
            updates,
            agent_probe,
            cwd_probe,
            notice_probe,
            view_source,
            state: Arc::clone(state),
            lifecycle: Arc::clone(lifecycle),
        });
    }
}

impl LayoutEffect {
    fn activated(workspace_id: WorkspaceId, tab_id: Option<condr_core::TabId>) -> Self {
        Self {
            result: LayoutResult::Changed,
            event: SessionEvent::Activated {
                workspace_id,
                tab_id,
            },
            started_terminals: Vec::new(),
            removed_terminals: Vec::new(),
        }
    }
}

/// Commits the prepared structure under the Session lock. The operation retains any
/// created worktree's rollback handle and performs failed-commit cleanup after unlocking.
pub(super) fn apply_prepared_external_layout(
    state: &mut RuntimeState,
    prepared: PreparedExternalLayout,
) -> Result<LayoutEffect, String> {
    match prepared {
        PreparedExternalLayout::RunCommand {
            workspace_id,
            name,
            key,
            script,
            approve,
            restart,
            parallel,
        } => {
            if !state.approvals.contains(&key) {
                if !approve {
                    return Err(format!("[run] {name} is not approved"));
                }
                state.approve(key);
            }
            let tabs: Vec<(condr_core::TabId, PaneId)> = state
                .session
                .workspace(workspace_id)
                .ok_or_else(|| "unknown Workspace".to_string())?
                .tabs()
                .iter()
                .filter(|tab| tab.run() == Some(name.as_str()))
                .filter_map(|tab| Some((tab.id(), tab.focused_pane()?.id())))
                .collect();
            let shown = |tab_id, pane_id| {
                let mut effect = LayoutEffect::activated(workspace_id, Some(tab_id));
                effect.result = LayoutResult::TabCreated { tab_id, pane_id };
                effect
            };
            // A Tab of its own whose command ended runs it again (ADR 0088); one that runs,
            // or is about to, shows, or is stopped first, unless several may run at once.
            if let Some(&(tab_id, pane_id)) = tabs.iter().find(|(_, pane_id)| {
                !state.terminals.command_running(*pane_id)
                    && !state
                        .terminals
                        .has_input(*pane_id, super::pane_input::InputKind::Run)
            }) {
                state.queue_run_again(pane_id, script, None);
                return Ok(shown(tab_id, pane_id));
            }
            if !parallel && let Some(&(tab_id, pane_id)) = tabs.first() {
                if restart {
                    state.interrupt(pane_id);
                    state.queue_run_again(
                        pane_id,
                        script,
                        Some(super::worktree_setup::RunRestart {
                            workspace_id,
                            tab_id,
                            name,
                        }),
                    );
                }
                return Ok(shown(tab_id, pane_id));
            }
            open_run_tab(state, workspace_id, name, script)
        }
        PreparedExternalLayout::CreateWorkspace {
            root,
            git,
            name,
            made_directory: _,
            clone_url,
        } => {
            let effect = apply_layout_command(
                state,
                LayoutCommand::CreateWorkspace {
                    root_directory: root.clone(),
                    name,
                },
            )?;
            let LayoutResult::WorkspaceCreated {
                workspace_id,
                pane_id,
                ..
            } = effect.result
            else {
                unreachable!("created Workspace returns its identity")
            };
            set_workspace_git(state, workspace_id, git);
            if let Some(url) = clone_url {
                state.queue_clone(pane_id, url, root);
            }
            Ok(effect)
        }
        PreparedExternalLayout::CreateWorktree {
            parent_workspace_id,
            parent_root,
            parent: _,
            child,
            base_branch,
            created_branch: _,
            readiness,
        } => {
            let mut candidate = state.session.clone();
            if candidate
                .workspace(parent_workspace_id)
                .is_none_or(|workspace| workspace.root_directory() != parent_root)
            {
                return Err("parent Workspace changed while creating its worktree".into());
            }
            let Some(workspace_id) = candidate.create_workspace(child.root().to_path_buf()) else {
                return Err("Session Workspace limit reached".into());
            };
            if !candidate.associate_worktree(
                workspace_id,
                parent_workspace_id,
                parent_root,
                true,
                base_branch,
            ) {
                return Err("failed to associate the created worktree".into());
            }
            let tab_id = candidate
                .workspace(workspace_id)
                .expect("created Workspace exists")
                .tabs()[0]
                .id();
            let pane_id = candidate
                .tab(tab_id)
                .expect("created Tab exists")
                .focused_pane()
                .expect("a new Workspace opens on a terminal Tab")
                .id();
            let snapshot = candidate.snapshot();
            validate_persistable_snapshot(&snapshot)?;
            let launch = state.shell_launch();
            let roots = super::workspace_roots(candidate.workspace(workspace_id));
            let mut runtime = TerminalRuntime::spawn_shell(
                child.root(),
                TerminalSize::new(24, 80),
                launch.shell(),
                Some(&launch.pane_environment(pane_id, roots)),
            )
            .map_err(|error| format!("failed to start terminal: {error}"))?;
            let updates = runtime
                .take_updates()
                .expect("new Terminal update receiver exists");
            let mut effect =
                commit_layout_candidate(state, candidate, None, Some((pane_id, runtime, updates)))?;
            effect.result = LayoutResult::WorkspaceCreated {
                workspace_id,
                tab_id,
                pane_id,
            };
            set_workspace_git(state, workspace_id, vec![child]);
            if let Some(readiness) = readiness {
                state.begin_worktree_setup(workspace_id, pane_id, readiness);
            }
            Ok(effect)
        }
        PreparedExternalLayout::OpenWorktree {
            parent_workspace_id,
            parent_root,
            child,
        } => {
            let mut candidate = state.session.clone();
            if candidate
                .workspace(parent_workspace_id)
                .is_none_or(|workspace| workspace.root_directory() != parent_root)
            {
                return Err("parent Workspace changed while opening its worktree".into());
            }
            // The folder is open already when one Workspace reached it, by any spelling.
            let real = condr_core::real_path(child.root()).ok();
            let (workspace_id, started, result) = if let Some(workspace_id) = candidate
                .workspace_by_root(child.root())
                .or_else(|| {
                    candidate.workspaces().iter().find(|workspace| {
                        real.is_some()
                            && condr_core::real_path(workspace.root_directory()).ok() == real
                    })
                })
                .map(|workspace| workspace.id())
            {
                if candidate
                    .workspace(workspace_id)
                    .is_some_and(|workspace| workspace.worktree().is_none())
                {
                    candidate.associate_worktree(
                        workspace_id,
                        parent_workspace_id,
                        parent_root,
                        false,
                        None,
                    );
                }
                (
                    workspace_id,
                    None,
                    LayoutResult::WorkspaceOpened { workspace_id },
                )
            } else {
                let workspace_id = candidate
                    .create_workspace(child.root().to_path_buf())
                    .ok_or_else(|| "Session Workspace limit reached".to_string())?;
                candidate.associate_worktree(
                    workspace_id,
                    parent_workspace_id,
                    parent_root,
                    false,
                    None,
                );
                let tab_id = candidate
                    .workspace(workspace_id)
                    .expect("created Workspace exists")
                    .tabs()[0]
                    .id();
                let pane_id = candidate
                    .tab(tab_id)
                    .expect("created Tab exists")
                    .focused_pane()
                    .expect("a new Workspace opens on a terminal Tab")
                    .id();
                let launch = state.shell_launch();
                let roots = super::workspace_roots(candidate.workspace(workspace_id));
                let mut runtime = TerminalRuntime::spawn_shell(
                    child.root(),
                    TerminalSize::new(24, 80),
                    launch.shell(),
                    Some(&launch.pane_environment(pane_id, roots)),
                )
                .map_err(|error| format!("failed to start terminal: {error}"))?;
                let updates = runtime
                    .take_updates()
                    .expect("new Terminal update receiver exists");
                (
                    workspace_id,
                    Some((pane_id, runtime, updates)),
                    LayoutResult::WorkspaceCreated {
                        workspace_id,
                        tab_id,
                        pane_id,
                    },
                )
            };
            let mut effect = commit_layout_candidate(state, candidate, None, started)?;
            effect.result = result;
            set_workspace_git(state, workspace_id, vec![child]);
            Ok(effect)
        }
        PreparedExternalLayout::RemoveWorktreeReady { .. } => {
            Err("worktree removal was not finalized".into())
        }
        PreparedExternalLayout::RemoveWorktree {
            workspace_id,
            approve,
            ..
        } => {
            if let Some(key) = approve {
                state.approve(key);
            }
            let mut candidate = state.session.clone();
            candidate
                .workspace(workspace_id)
                .filter(|workspace| {
                    workspace
                        .worktree()
                        .is_some_and(|association| association.is_managed())
                })
                .ok_or_else(|| {
                    "managed Workspace changed while removing its worktree".to_string()
                })?;
            let closed = candidate
                .close_workspace(workspace_id)
                .expect("validated Workspace exists");
            commit_layout_candidate(state, candidate, Some(closed), None)
        }
    }
}

/// Layout does not require Session control: control guards terminal input, while any
/// client, the CLI in a Pane included, may change structure (ADR 0009).
pub(super) fn layout_authority_error(
    state: &RuntimeState,
    server_id: ServerId,
    session_id: SessionId,
    stopping: bool,
) -> Option<&'static str> {
    if stopping {
        Some("Server is stopping")
    } else if server_id != state.server_id {
        Some("unknown Server")
    } else if session_id != state.session_id {
        Some("unknown Session")
    } else {
        None
    }
}
