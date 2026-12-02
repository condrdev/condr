//! Git through gitoxide: repository facts for the sidebar and the linked-worktree lifecycle.
//! The one exception is [`GitRepository::fetch`], which runs the person's own `git fetch`
//! (ADR 0083); everything else reads refs as the last fetch left them.

#[cfg(feature = "runtime")]
mod branches;
mod changes;
#[cfg(feature = "runtime")]
mod include;
#[cfg(feature = "runtime")]
mod log;
#[cfg(feature = "runtime")]
mod repository;
#[cfg(feature = "runtime")]
mod status;

use serde::{Deserialize, Serialize};

pub use changes::{
    CommitDetails, CommitPerson, CommitSummary, DiffHunk, DiffLine, DiffLineKind, FileDiff,
    FileDiffContent, GIT_LOG_PAGE, GitBranches, GitChangeEntry, GitChangeStatus, GitChanges,
    GitDiffStat, GitLog, GitRef, LinkedWorktree, LogFilter, LogStart, MAX_DIFF_BYTES,
    MAX_GIT_CHANGES, OldFile,
};
#[cfg(feature = "runtime")]
pub use include::{INCLUDE_FILE, IncludeReport, read_include_file, write_include_file};
#[cfg(feature = "runtime")]
pub use repository::{
    GitBase, GitError, GitFingerprint, GitRepository, branch_is_checked_out, create_worktree,
    create_worktree_at, delete_branch_at, discover_repository, open_worktree, remove_worktree,
    remove_worktree_forced, validate_worktree_removal, workspace_repositories,
    worktree_destination, worktree_folder_name,
};

/// How far the branch has diverged from its upstream, as of the last local fetch.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct GitUpstream {
    pub ahead: u32,
    pub behind: u32,
}
