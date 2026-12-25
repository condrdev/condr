//! A worktree's life on the Server (ADR 0034, ADR 0068, ADR 0083 to ADR 0087, ADR 0099):
//! made in its parent Workspace's repository and opened as a Managed Workspace, made ready
//! (`setup`), opened as one the person made, reopened for a Task, and removed with its
//! teardown, its Panes' shells and, when asked, its branch (`removal`). One rule takes back
//! a creation that fails, whoever made it (`Rollback`). `Layouts` runs each step as it runs
//! any external layout change: planned under the Session lock, prepared and finished off
//! it, approved and committed under it.

mod removal;
mod setup;

#[cfg(test)]
pub(in crate::server) use removal::Removed;
pub(in crate::server) use removal::{RemovalFailure, removable, restore_failed_removal};
pub(in crate::server) use setup::{SetupRun, wait_for_setup};

use super::chats::ChatProcess;
use super::layout::{LayoutEffect, Refusal, validate_root_directory};
use super::*;
use condr_core::protocol::WorktreeCall;
use condr_core::{AgentKind, GitError, WorktreeSetup, delete_branch_at};
use setup::Readiness;
use std::path::Path;

/// `WorktreeService` (ADR 0104).
pub(super) fn serve(requester: &Requester, call: WorktreeCall) -> bool {
    match call {
        WorktreeCall::GetWorktreeSetupStatus(request, respond) => {
            setup::status(requester, request, respond)
        }
        WorktreeCall::PreviewWorktreeRemoval(request, respond) => {
            removal::preview(requester, request, respond)
        }
    }
}

/// The repository a worktree is made in or belongs to, from its parent Workspace's root.
pub(in crate::server) fn parent(parent_root: &Path) -> Result<GitRepository, String> {
    discover_repository(parent_root)
        .map_err(|error| error.to_string())?
        .ok_or_else(|| "parent Workspace is not a Git repository".to_string())
}

/// The repository at `parent_root` and its linked worktree at `root`: every step that
/// finds a worktree again from what the Session recorded starts here.
pub(in crate::server) fn linked(
    parent_root: &Path,
    root: &Path,
) -> Result<(GitRepository, GitRepository), String> {
    let parent = parent(parent_root)?;
    let child = open_worktree(&parent, root).map_err(|error| error.to_string())?;
    Ok((parent, child))
}

/// [`linked`], only while `root` is the worktree's own folder rather than a folder inside
/// another checkout: a recorded worktree that is still one, which Recovery keeps and a
/// Task reopens as Managed (ADR 0068).
pub(in crate::server) fn reopenable(
    parent_root: &Path,
    root: &Path,
) -> Option<(GitRepository, GitRepository)> {
    let (parent, child) = linked(parent_root, root).ok()?;
    let same = std::fs::canonicalize(child.root()).ok()? == std::fs::canonicalize(root).ok()?;
    same.then_some((parent, child))
}

/// A new worktree's folder, joined here with this Server's separator; git makes its
/// location when it does not exist yet (ADR 0087).
pub(in crate::server) fn folder(folder: &condr_core::WorktreeFolder) -> Result<PathBuf, String> {
    if !folder.location.is_absolute() {
        return Err(format!(
            "the location must be an absolute path: {}",
            folder.location.display()
        ));
    }
    super::layout::directory_in(&folder.location, &folder.name)
}

/// A worktree change, planned under the Session lock.
pub(super) enum Plan {
    Create(NewWorktree),
    Open {
        parent_workspace_id: WorkspaceId,
        parent_root: PathBuf,
        root: PathBuf,
    },
    Remove(removal::RemovalPlan),
}

/// A worktree to make in the parent Workspace's repository (ADR 0083, ADR 0087).
pub(in crate::server) struct NewWorktree {
    pub(in crate::server) parent_workspace_id: WorkspaceId,
    pub(in crate::server) parent_root: PathBuf,
    pub(in crate::server) branch: String,
    pub(in crate::server) start: Option<String>,
    pub(in crate::server) worktree_root: Option<PathBuf>,
    /// The folder the person chose, else the Server's rule (ADR 0087).
    pub(in crate::server) root_directory: Option<PathBuf>,
    /// What its declared setup does (ADR 0084), whether the include file is copied
    /// (ADR 0087), and who hears what failed to copy.
    pub(in crate::server) setup: WorktreeSetup,
    pub(in crate::server) copy_include: bool,
    pub(in crate::server) requester: Option<ClientWriter>,
    /// Whose Chat takes its first Pane, once the setup is over (ADR 0115).
    pub(in crate::server) chat: Option<AgentKind>,
}

impl NewWorktree {
    /// Off the lock: makes the worktree, and its branch when it is new, and finds what makes
    /// it ready. The shell starts when it opens, once the Pane exists and its id can go into
    /// the shell's environment.
    pub(in crate::server) fn create(self) -> Result<Creation, String> {
        let parent = parent(&self.parent_root)?;
        let destination = self.root_directory.unwrap_or_else(|| {
            worktree_destination(
                parent.root(),
                self.branch.trim(),
                self.worktree_root.as_deref(),
            )
        });
        let (child, base_branch, created) =
            create_worktree_at(&parent, &self.branch, self.start.as_deref(), &destination)
                .map_err(|error| error.to_string())?;
        let readiness = Readiness::prepare(
            &parent,
            &child,
            self.setup,
            self.copy_include,
            self.requester,
        );
        let branch = created
            .then(|| child.head().map(|commit| (self.branch, commit.to_owned())))
            .flatten();
        Ok(Creation {
            parent_workspace_id: self.parent_workspace_id,
            parent_root: self.parent_root,
            child: child.clone(),
            base_branch,
            readiness: Some(readiness),
            rollback: Some(Rollback::new(parent, child, branch)),
            chat: self.chat,
        })
    }
}

/// A worktree to open as a new Managed Workspace: one just made, or one a Task reopens.
pub(in crate::server) struct Creation {
    parent_workspace_id: WorkspaceId,
    parent_root: PathBuf,
    child: GitRepository,
    /// The parent's branch the new one forked from, the worktree's base (ADR 0034).
    base_branch: Option<String>,
    /// What makes a checkout Condr just made ready (ADR 0084); `None` for one reopened.
    readiness: Option<Readiness>,
    /// What takes it back should it not open; `None` for one reopened, which stays.
    rollback: Option<Rollback>,
    chat: Option<AgentKind>,
}

/// A worktree a Task's record names, still a linked worktree of the repository it names,
/// to open as Managed again (ADR 0068).
pub(in crate::server) fn reopen(
    parent_workspace_id: WorkspaceId,
    parent_root: &Path,
    base_branch: Option<String>,
    root: &Path,
) -> Option<Creation> {
    let (_, child) = reopenable(parent_root, root)?;
    Some(Creation {
        parent_workspace_id,
        parent_root: parent_root.to_path_buf(),
        child,
        base_branch,
        readiness: None,
        rollback: None,
        chat: None,
    })
}

impl Creation {
    pub(in crate::server) fn rollback(&self) -> Option<Rollback> {
        self.rollback.clone()
    }

    /// Under the lock: its Workspace, Managed and associated with its parent, its first
    /// Pane's shell, and its setup begun.
    fn open(self, state: &mut RuntimeState) -> Result<LayoutEffect, String> {
        let Self {
            parent_workspace_id,
            parent_root,
            child,
            base_branch,
            readiness,
            rollback: _,
            chat,
        } = self;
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
        if let Some(agent) = chat {
            state.chat_after_setup(pane_id, agent);
        }
        Ok(effect)
    }
}

/// Takes back a worktree a creation made that did not open, or opened for a Start that
/// failed: the worktree goes, then the branch the creation made, unless something moved it
/// since (ADR 0068, ADR 0083). A worktree that cannot go keeps its branch.
#[derive(Clone)]
pub(in crate::server) struct Rollback {
    parent: GitRepository,
    child: GitRepository,
    /// The branch the creation made and the commit it made it at.
    branch: Option<(String, String)>,
}

impl Rollback {
    pub(in crate::server) fn new(
        parent: GitRepository,
        child: GitRepository,
        branch: Option<(String, String)>,
    ) -> Self {
        Self {
            parent,
            child,
            branch,
        }
    }

    pub(in crate::server) fn root(&self) -> &Path {
        self.child.root()
    }

    /// A branch that stays is logged; only the worktree's own failure is returned.
    pub(in crate::server) fn undo(&self) -> Result<(), GitError> {
        remove_worktree(&self.parent, &self.child, false)?;
        if let Some((branch, commit)) = &self.branch
            && let Err(error) = delete_branch_at(&self.parent, branch, commit)
        {
            tracing::warn!("a worktree whose creation failed left its branch {branch}: {error}");
        }
        Ok(())
    }

    /// The answer to a creation that failed for `reason`, once it is taken back.
    pub(in crate::server) fn undo_after(&self, reason: String) -> String {
        match self.undo() {
            Ok(()) => reason,
            Err(error) => format!("{reason}; failed to remove the prepared worktree: {error}"),
        }
    }
}

/// A worktree change prepared off the lock, on its way to commit.
// One per request in flight, never stored in bulk.
#[allow(clippy::large_enum_variant)]
pub(super) enum Prepared {
    Create(Creation),
    Open {
        parent_workspace_id: WorkspaceId,
        parent_root: PathBuf,
        child: GitRepository,
    },
    /// Torn down; its Panes' shells are taken out to stop when it is approved.
    Removing(removal::Removing),
    /// Gone from disk; its Workspace closes on commit.
    Removed(removal::Removed),
}

impl From<Creation> for super::layout::PreparedExternalLayout {
    fn from(creation: Creation) -> Self {
        Self::Worktree(Box::new(Prepared::Create(creation)))
    }
}

/// Under the lock: the worktree change `command` asks for.
pub(super) fn plan(state: &RuntimeState, command: &LayoutCommand) -> Result<Plan, String> {
    let parent_root = |parent_workspace_id: WorkspaceId| {
        state
            .session
            .workspace(parent_workspace_id)
            .map(|workspace| workspace.root_directory().to_path_buf())
            .ok_or_else(|| "unknown parent Workspace".to_string())
    };
    match command {
        LayoutCommand::CreateWorktree {
            parent_workspace_id,
            branch,
            start,
            setup,
            folder: chosen,
            copy_include,
            chat,
        } => {
            if let Some(agent) = chat {
                let offered = state.chat_with(*agent);
                offered.map_err(|failure| failure.message)?;
            }
            let root_directory = chosen.as_ref().map(folder).transpose()?;
            Ok(Plan::Create(NewWorktree {
                parent_workspace_id: *parent_workspace_id,
                parent_root: parent_root(*parent_workspace_id)?,
                branch: branch.clone(),
                start: start.clone(),
                worktree_root: state.worktree_root.clone(),
                root_directory,
                setup: setup.clone(),
                copy_include: *copy_include,
                requester: None,
                chat: *chat,
            }))
        }
        LayoutCommand::OpenWorktree {
            parent_workspace_id,
            root_directory,
        } => Ok(Plan::Open {
            parent_workspace_id: *parent_workspace_id,
            parent_root: parent_root(*parent_workspace_id)?,
            root: root_directory.clone(),
        }),
        LayoutCommand::RemoveWorktree {
            workspace_id,
            force,
            delete_branch,
            teardown,
        } => removal::RemovalPlan::new(state, *workspace_id, *force, *delete_branch, teardown)
            .map(Plan::Remove),
        _ => Err("not a worktree change".into()),
    }
}

impl Plan {
    /// Off the lock: Git's part, and a removal's teardown.
    pub(super) fn prepare(self) -> Result<Prepared, Refusal> {
        match self {
            Self::Create(new) => Ok(Prepared::Create(new.create()?)),
            Self::Open {
                parent_workspace_id,
                parent_root,
                root,
            } => {
                validate_root_directory(&root)?;
                let (_, child) = linked(&parent_root, &root)?;
                Ok(Prepared::Open {
                    parent_workspace_id,
                    parent_root,
                    child,
                })
            }
            Self::Remove(plan) => Ok(Prepared::Removing(plan.prepare()?)),
        }
    }

    /// The connection a new worktree's setup asks and tells (ADR 0084).
    pub(super) fn set_requester(&mut self, requester: Option<ClientWriter>) {
        if let Self::Create(new) = self {
            new.requester = requester;
        }
    }
}

impl Prepared {
    /// The Panes whose cwd is observed before the change is approved: a removal's.
    pub(super) fn cwd_probes(&self, state: &RuntimeState) -> Vec<(PaneId, u64, TerminalCwdProbe)> {
        match self {
            Self::Removing(removing) => {
                state.terminal_cwd_probes_for_workspace(removing.workspace_id)
            }
            Self::Create(_) | Self::Open { .. } | Self::Removed(_) => Vec::new(),
        }
    }

    /// Under the lock, before the last step off it: the parent Workspace a new worktree
    /// opens beside is still the one it was planned for; a removal's shells come out.
    pub(super) fn approve(&mut self, state: &mut RuntimeState) -> Result<(), String> {
        let (parent_workspace_id, parent_root) = match self {
            Self::Create(creation) => (creation.parent_workspace_id, &creation.parent_root),
            Self::Open {
                parent_workspace_id,
                parent_root,
                ..
            } => (*parent_workspace_id, &*parent_root),
            Self::Removing(removing) => return removing.approve(state),
            Self::Removed(_) => return Ok(()),
        };
        state
            .session
            .workspace(parent_workspace_id)
            .filter(|workspace| workspace.root_directory() == parent_root)
            .map(|_| ())
            .ok_or_else(|| "parent Workspace changed while preparing its worktree".to_string())
    }

    /// Off the lock: a removal stops its shells and removes the worktree, or restarts them.
    pub(super) fn finish(self, launch: &ShellLaunch) -> Result<Self, RemovalFailure> {
        match self {
            Self::Removing(removing) => removing.finish(launch).map(Self::Removed),
            prepared => Ok(prepared),
        }
    }

    /// Under the lock: the Session takes the change.
    pub(super) fn commit(self, state: &mut RuntimeState) -> Result<LayoutEffect, String> {
        match self {
            Self::Create(creation) => creation.open(state),
            Self::Open {
                parent_workspace_id,
                parent_root,
                child,
            } => open_existing(state, parent_workspace_id, parent_root, child),
            Self::Removing(_) => Err("worktree removal was not finalized".into()),
            Self::Removed(removed) => removed.commit(state),
        }
    }

    /// Takes back what preparing it made, when it will not commit.
    pub(super) fn cancel(self) -> Result<(), String> {
        if let Self::Create(creation) = self
            && let Some(rollback) = creation.rollback
        {
            rollback.undo().map_err(|error| {
                format!("failed to remove the prepared worktree during rollback: {error}")
            })?;
        }
        Ok(())
    }

    /// What takes it back should its commit fail.
    pub(super) fn rollback(&self) -> Option<Rollback> {
        match self {
            Self::Create(creation) => creation.rollback(),
            Self::Open { .. } | Self::Removing(_) | Self::Removed(_) => None,
        }
    }

    /// What the requester hears besides the answer: a branch asked to go that stays.
    pub(super) fn notice(&self) -> Option<String> {
        match self {
            Self::Removed(removed) => removed.kept_branch.clone(),
            Self::Create(_) | Self::Open { .. } | Self::Removing(_) => None,
        }
    }

    /// Git's removal cannot be taken back: its Session close commits even when shutdown
    /// began while the shells and the worktree were going.
    pub(super) fn commits_while_stopping(&self) -> bool {
        matches!(self, Self::Removed(_))
    }
}

/// Under the lock: a worktree the person made, as a Workspace associated with its parent but
/// not Managed; one open already, by any spelling, only gains the association.
fn open_existing(
    state: &mut RuntimeState,
    parent_workspace_id: WorkspaceId,
    parent_root: PathBuf,
    child: GitRepository,
) -> Result<LayoutEffect, String> {
    let mut candidate = state.session.clone();
    if candidate
        .workspace(parent_workspace_id)
        .is_none_or(|workspace| workspace.root_directory() != parent_root)
    {
        return Err("parent Workspace changed while opening its worktree".into());
    }
    let real = condr_core::real_path(child.root()).ok();
    let (workspace_id, started, result) = if let Some(workspace_id) = candidate
        .workspace_by_root(child.root())
        .or_else(|| {
            candidate.workspaces().iter().find(|workspace| {
                real.is_some() && condr_core::real_path(workspace.root_directory()).ok() == real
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
        candidate.associate_worktree(workspace_id, parent_workspace_id, parent_root, false, None);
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
