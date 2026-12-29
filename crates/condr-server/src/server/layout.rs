mod operation;

use super::*;
use condr_core::protocol::{Failure, LayoutCall, kind};
pub(super) use operation::{ClientLayouts, Layouts};

/// `LayoutService` (ADR 0104).
pub(super) fn serve(requester: &Requester, call: LayoutCall) -> bool {
    match call {
        LayoutCall::ApplyLayout(command, respond) => requester.layouts.handle(command, respond),
    }
}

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
    Worktree(super::worktrees::Plan),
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
    Worktree(Box<super::worktrees::Prepared>),
}

impl PreparedExternalLayout {
    /// What takes back a new worktree should the commit fail.
    pub(super) fn rollback(&self) -> Option<super::worktrees::Rollback> {
        match self {
            Self::Worktree(prepared) => prepared.rollback(),
            Self::RunCommand { .. } | Self::CreateWorkspace { .. } => None,
        }
    }

    /// What the requester hears besides the answer.
    pub(super) fn notice(&self) -> Option<String> {
        match self {
            Self::Worktree(prepared) => prepared.notice(),
            Self::RunCommand { .. } | Self::CreateWorkspace { .. } => None,
        }
    }

    /// Whether it commits although the Server began stopping: what Git cannot take back.
    pub(super) fn commits_while_stopping(&self) -> bool {
        matches!(self, Self::Worktree(prepared) if prepared.commits_while_stopping())
    }

    /// The Panes whose cwd is observed before it is approved.
    pub(super) fn cwd_probes(&self, state: &RuntimeState) -> Vec<(PaneId, u64, TerminalCwdProbe)> {
        match self {
            Self::Worktree(prepared) => prepared.cwd_probes(state),
            Self::RunCommand { .. } | Self::CreateWorkspace { .. } => Vec::new(),
        }
    }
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
        command @ (LayoutCommand::CreateWorktree { .. }
        | LayoutCommand::OpenWorktree { .. }
        | LayoutCommand::RemoveWorktree { .. }) => {
            ExternalLayoutPlan::Worktree(super::worktrees::plan(state, command)?)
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
        | LayoutCommand::PinWorkspace { .. }
        | LayoutCommand::PinPane { .. }
        | LayoutCommand::RenamePane { .. }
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
/// showing it, as a Failure's kind. Any `String` error is one of kind `rejected`.
#[derive(Debug)]
pub(super) struct Refusal {
    pub(super) reason: String,
    pub(super) kind: &'static str,
}

impl From<String> for Refusal {
    fn from(reason: String) -> Self {
        Self {
            reason,
            kind: kind::REJECTED,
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

impl From<Refusal> for Failure {
    fn from(Refusal { reason, kind }: Refusal) -> Self {
        Failure::new(kind, reason)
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
            let script = super::scripts::write_script(&scripts, "run", &command)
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
        ExternalLayoutPlan::Worktree(plan) => plan
            .prepare()
            .map(|prepared| PreparedExternalLayout::Worktree(Box::new(prepared))),
    }
}

/// `parent/name` for a new Workspace's folder, in a folder that exists (ADR 0059).
fn workspace_directory(parent: &std::path::Path, name: &str) -> Result<PathBuf, String> {
    validate_root_directory(parent)?;
    directory_in(parent, name)
}

/// `parent/name`, where `name` is one plain component: `PathBuf::join` would put a
/// drive-relative `C:foo` outside the parent on Windows (ADR 0059).
pub(super) fn directory_in(parent: &std::path::Path, name: &str) -> Result<PathBuf, String> {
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
        PreparedExternalLayout::Worktree(prepared) => prepared.approve(state),
        PreparedExternalLayout::RunCommand { .. }
        | PreparedExternalLayout::CreateWorkspace { .. } => Ok(()),
    }
}

/// Off the lock, after approval: a worktree removal's last step.
pub(super) fn finish_external_layout(
    prepared: PreparedExternalLayout,
    launch: &ShellLaunch,
) -> Result<PreparedExternalLayout, super::worktrees::RemovalFailure> {
    match prepared {
        PreparedExternalLayout::Worktree(prepared) => prepared
            .finish(launch)
            .map(|prepared| PreparedExternalLayout::Worktree(Box::new(prepared))),
        prepared @ (PreparedExternalLayout::RunCommand { .. }
        | PreparedExternalLayout::CreateWorkspace { .. }) => Ok(prepared),
    }
}

pub(super) fn cancel_prepared_external_layout(
    prepared: PreparedExternalLayout,
) -> Result<(), String> {
    match prepared {
        PreparedExternalLayout::Worktree(prepared) => prepared.cancel()?,
        PreparedExternalLayout::CreateWorkspace {
            root,
            made_directory: true,
            ..
        } => remove_made_directory(&root),
        PreparedExternalLayout::CreateWorkspace {
            made_directory: false,
            ..
        }
        | PreparedExternalLayout::RunCommand { .. } => {}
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
            pinned,
        } => {
            if candidate.workspace(workspace_id).is_none() {
                return Err("unknown Workspace".into());
            }
            if target_index as usize >= candidate.workspaces().len() {
                return Err("Workspace target index is out of range".into());
            }
            candidate.move_workspace(workspace_id, target_index as usize, pinned);
        }
        LayoutCommand::PinWorkspace {
            workspace_id,
            pinned,
        } => {
            if !candidate.pin_workspace(workspace_id, pinned) {
                return Err("unknown Workspace".into());
            }
        }
        LayoutCommand::RenamePane { pane_id, name } => {
            if !candidate.rename_pane(pane_id, &name) {
                return Err("unknown Pane".into());
            }
        }
        LayoutCommand::PinPane { pane_id, pinned } => {
            if !candidate.pin_pane(pane_id, pinned) {
                return Err("unknown Pane".into());
            }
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
    let started = new_pane
        .map(|pane_id| start_shell(state, &candidate, pane_id))
        .transpose()?;

    let mut effect = commit_layout_candidate(state, candidate, closed, started)?;
    effect.result = result;
    Ok(effect)
}

/// A shell for `candidate`'s new terminal Pane, started where that Pane is.
pub(super) fn start_shell(
    state: &RuntimeState,
    candidate: &Session,
    pane_id: PaneId,
) -> Result<(PaneId, TerminalRuntime, mpsc::Receiver<TerminalUpdate>), String> {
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
    Ok((pane_id, runtime, updates))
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
        | LayoutCommand::PinWorkspace { .. }
        | LayoutCommand::PinPane { .. }
        | LayoutCommand::RenamePane { .. }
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
            state.chat_pane_closed(*pane_id);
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
            if let Some(&(tab_id, pane_id)) = tabs
                .iter()
                .find(|(_, pane_id)| !state.terminals.runs_command(*pane_id))
            {
                state.queue_run_again(pane_id, script, None);
                return Ok(shown(tab_id, pane_id));
            }
            if !parallel && let Some(&(tab_id, pane_id)) = tabs.first() {
                if restart {
                    state.interrupt(pane_id);
                    state.queue_run_again(
                        pane_id,
                        script,
                        Some(super::run_configurations::RunRestart {
                            workspace_id,
                            tab_id,
                            name,
                        }),
                    );
                }
                return Ok(shown(tab_id, pane_id));
            }
            super::run_configurations::open_run_tab(state, workspace_id, name, script)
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
        PreparedExternalLayout::Worktree(prepared) => prepared.commit(state),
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
