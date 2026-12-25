//! Git through gitoxide: repository facts for the sidebar and the linked-worktree lifecycle.
//! The one exception is [`GitRepository::fetch`], which runs the person's own `git fetch`
//! (ADR 0083); everything else reads refs as the last fetch left them.

#[cfg(feature = "runtime")]
mod branches;
mod changes;
#[cfg(feature = "runtime")]
mod include;
#[cfg(feature = "runtime")]
mod listing;
#[cfg(feature = "runtime")]
mod log;
#[cfg(feature = "runtime")]
mod repository;
#[cfg(feature = "runtime")]
mod status;

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub use changes::{
    CommitDetails, CommitPerson, CommitSummary, DiffHunk, DiffLine, DiffLineKind, FileDiff,
    FileDiffContent, GIT_LOG_PAGE, GitBranches, GitChangeEntry, GitChangeStatus, GitChanges,
    GitDiffStat, GitLog, GitRef, LinkedWorktree, LogFilter, LogStart, MAX_GIT_CHANGES, OldFile,
};
#[cfg(feature = "runtime")]
pub use include::{INCLUDE_FILE, IncludeReport, read_include_file, write_include_file};
#[cfg(feature = "runtime")]
pub use listing::list_files;
#[cfg(feature = "runtime")]
pub use repository::{
    GitBase, GitError, GitFingerprint, GitRepository, RemovalBlockers, branch_is_checked_out,
    create_worktree, create_worktree_at, delete_branch_at, discover_repository, open_worktree,
    real_path, remove_worktree, validate_worktree_removal, workspace_repositories,
    worktree_destination, worktree_folder_name,
};

#[cfg(feature = "runtime")]
pub use status::text_hunks;

/// How far the branch has diverged from its upstream, as of the last local fetch.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct GitUpstream {
    pub ahead: u32,
    pub behind: u32,
}

/// A new worktree's folder, `name` in `location`: the Server joins them, since a Client on
/// another platform would join them with its own separator (ADR 0087).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WorktreeFolder {
    pub location: PathBuf,
    pub name: String,
}

/// What a new worktree's declared setup does (ADR 0084, ADR 0087).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub enum WorktreeSetup {
    /// Run it when approved as it reads now; else say why not.
    #[default]
    IfApproved,
    /// Approve and run it: Run setup ticked, with the setup the dialog showed, which the
    /// file must still say; or `--trust`, `None`, whatever the file says.
    Run(Option<String>),
    /// Do not run it, approved or not: Run setup left unticked.
    Skip,
}

/// Characters git never takes in a branch name, dropped as they are typed, and blanks,
/// which become `-`.
pub fn clean_branch_name(text: &str) -> String {
    text.chars()
        .filter(|character| !matches!(character, '~' | '^' | ':' | '?' | '*' | '[' | '\\'))
        .filter(|character| !character.is_control())
        .map(|character| {
            if character.is_whitespace() {
                '-'
            } else {
                character
            }
        })
        .collect()
}
