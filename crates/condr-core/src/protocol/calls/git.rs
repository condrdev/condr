//! `GitService`'s requests (ADR 0046, 0079, 0083): a Workspace's diffs, log, commits and
//! branches.

use crate::protocol::DiffBase;
use crate::{LogFilter, LogStart, WorkspaceId};
use relative_path::RelativePathBuf;

/// One file's working-tree diff against `HEAD` or the base (ADR 0017, ADR 0034).
#[derive(Clone, Debug, PartialEq)]
pub struct GitDiffRequest {
    pub workspace_id: WorkspaceId,
    /// Relative to the Workspace root.
    pub path: RelativePathBuf,
    pub against: DiffBase,
    /// Every line as context rather than three (ADR 0046).
    pub full_context: bool,
    /// The path as this commit changed it, against its first parent, instead of the
    /// working tree; `against` is then ignored (ADR 0046).
    pub commit: Option<String>,
}

/// The side [`GitDiffRequest`] compares one file with, as a checkout would write it, for
/// the Preview Pane's change marks (ADR 0050).
#[derive(Clone, Debug, PartialEq)]
pub struct GitOldFileRequest {
    pub workspace_id: WorkspaceId,
    /// Relative to the Workspace root.
    pub path: RelativePathBuf,
    pub against: DiffBase,
}

/// A page of a Workspace's log (ADR 0046, ADR 0079): up to `limit` commits after skipping
/// `skip`, walking from `from` once a first page named it, else from `start`, only those
/// `filter` keeps.
#[derive(Clone, Debug, PartialEq)]
pub struct GitLogRequest {
    pub workspace_id: WorkspaceId,
    pub from: Vec<String>,
    pub start: LogStart,
    pub filter: LogFilter,
    pub skip: u32,
    pub limit: u32,
    /// [`crate::protocol::RepositoryGitSnapshot::directory`]: which repository (ADR 0073).
    pub repository: RelativePathBuf,
}

/// One commit's message and files (ADR 0046).
#[derive(Clone, Debug, PartialEq)]
pub struct GitCommitRequest {
    pub workspace_id: WorkspaceId,
    pub commit: String,
    /// As [`GitLogRequest::repository`].
    pub repository: RelativePathBuf,
}

/// What Create Worktree and Open Existing Worktree offer (ADR 0083); with `fetch`, after
/// the person's own `git fetch` of the remote `start` names, else of the default one.
#[derive(Clone, Debug, PartialEq)]
pub struct GitBranchesRequest {
    pub workspace_id: WorkspaceId,
    pub fetch: bool,
    pub start: Option<String>,
}

/// The local and remote branches whose tips reach `commit` (ADR 0079).
#[derive(Clone, Debug, PartialEq)]
pub struct GitCommitBranchesRequest {
    pub workspace_id: WorkspaceId,
    pub commit: String,
    /// As [`GitLogRequest::repository`].
    pub repository: RelativePathBuf,
}
