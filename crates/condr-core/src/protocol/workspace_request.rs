//! What a Client asks of one Workspace: its repositories, files, worktree and Repository
//! Settings. [`ClientMessage::Workspace`] carries the Server, Session, request id and
//! Workspace once for all of them; on the wire each request is still its own member with
//! that address (ADR 0028). [`WorkspaceRefusal`] pairs each request with the reply that
//! answers it.

use super::*;

/// A request about one Workspace, sent as [`ClientMessage::Workspace`].
#[derive(Clone, Debug, PartialEq)]
pub enum WorkspaceRequest {
    /// One file's working-tree diff against `HEAD` or the base (ADR 0017, ADR 0034),
    /// answered with [`ServerMessage::GitDiff`].
    GitDiff {
        /// Relative to the Workspace root.
        path: RelativePathBuf,
        against: DiffBase,
        /// Every line as context rather than three (ADR 0046).
        full_context: bool,
        /// The path as this commit changed it, against its first parent, instead of the
        /// working tree; `against` is then ignored (ADR 0046).
        commit: Option<String>,
    },
    /// The side `GitDiff` compares one file with, as a checkout would write it, for the
    /// Preview Pane's change marks (ADR 0050); answered with [`ServerMessage::GitOldFile`].
    GitOldFile {
        /// Relative to the Workspace root.
        path: RelativePathBuf,
        against: DiffBase,
    },
    /// A page of a Workspace's log (ADR 0046, ADR 0079): up to `limit` commits after skipping
    /// `skip`, walking from `from` once a first page named it, else from `start`, only those
    /// `filter` keeps. Answered with [`ServerMessage::GitLog`]. Only a Server that reports
    /// [`WorkspaceGitSnapshot::head`] knows it, and one older than ADR 0079 walks from
    /// `HEAD` whatever `start` and `filter` say.
    GitLog {
        from: Vec<String>,
        start: crate::LogStart,
        filter: crate::LogFilter,
        skip: u32,
        limit: u32,
        /// [`RepositoryGitSnapshot::directory`]: which repository (ADR 0073).
        repository: RelativePathBuf,
    },
    /// What Create Worktree and Open Existing Worktree offer (ADR 0083); with `fetch`, after
    /// the person's own `git fetch` of the remote `start` names, else of the default one.
    /// Answered with [`ServerMessage::GitBranches`].
    GitBranches { fetch: bool, start: Option<String> },
    /// The local and remote branches whose tips reach `commit` (ADR 0079), answered with
    /// [`ServerMessage::GitCommitBranches`].
    GitCommitBranches {
        commit: String,
        /// [`RepositoryGitSnapshot::directory`]: which repository (ADR 0073).
        repository: RelativePathBuf,
    },
    /// One commit's message and files (ADR 0046), answered with [`ServerMessage::GitCommit`].
    GitCommit {
        commit: String,
        /// [`RepositoryGitSnapshot::directory`]: which repository (ADR 0073).
        repository: RelativePathBuf,
    },
    /// Where a worktree's setup stands, answered with [`ServerMessage::WorktreeSetupStatus`].
    WorktreeSetupStatus,
    /// What removing the Managed Worktree would do, answered with
    /// [`ServerMessage::WorktreeRemoval`].
    WorktreeRemoval,
    /// What Repository Settings shows for the repository the Workspace follows (ADR
    /// 0086), answered with [`ServerMessage::RepositorySettings`].
    RepositorySettings,
    /// Writes Repository Settings' fields into that repository and approves the commands
    /// (ADR 0086); a blank field removes its key or file. Answered with
    /// [`ServerMessage::RepositorySettings`].
    SaveRepositorySettings {
        setup: Option<String>,
        teardown: Option<String>,
        include: Option<String>,
    },
    /// Writes the run configurations into that repository's `condr.toml` in this order and
    /// approves them (ADR 0088); `renamed` is each (old, new) name. Answered with
    /// [`ServerMessage::RepositorySettings`].
    SaveRunConfigurations {
        configurations: Vec<crate::RunConfiguration>,
        renamed: Vec<(String, String)>,
    },
    /// One level of a Workspace's directory tree for the Files sidebar (ADR 0018),
    /// answered with [`ServerMessage::Directory`].
    ListDirectory {
        /// Relative to the Workspace root; empty for the root itself.
        path: RelativePathBuf,
    },
    /// One file's content for the Preview Pane (ADR 0018), answered with
    /// [`ServerMessage::FileContent`].
    ReadFile {
        /// Relative to the Workspace root.
        path: RelativePathBuf,
    },
    /// Writes a file, or creates, renames or deletes an entry (ADR 0045); answered with
    /// [`ServerMessage::FileMutated`].
    MutateFile { mutation: crate::FileMutation },
}

impl WorkspaceRequest {
    /// How this request is answered when it cannot be served, kept apart from the request
    /// so a write's content is not copied to say so.
    pub fn refusal(&self, request_id: u64, workspace_id: WorkspaceId) -> WorkspaceRefusal {
        let reply = match self {
            Self::GitDiff { path, .. } => Reply::GitDiff(path.clone()),
            Self::GitOldFile { path, .. } => Reply::GitOldFile(path.clone()),
            Self::GitLog { .. } => Reply::GitLog,
            Self::GitBranches { .. } => Reply::GitBranches,
            Self::GitCommitBranches { commit, .. } => Reply::GitCommitBranches(commit.clone()),
            Self::GitCommit { commit, .. } => Reply::GitCommit(commit.clone()),
            Self::WorktreeSetupStatus => Reply::WorktreeSetupStatus,
            Self::WorktreeRemoval => Reply::WorktreeRemoval,
            Self::RepositorySettings
            | Self::SaveRepositorySettings { .. }
            | Self::SaveRunConfigurations { .. } => Reply::RepositorySettings,
            Self::ListDirectory { path } => Reply::Directory(path.clone()),
            Self::ReadFile { path } => Reply::FileContent(path.clone()),
            Self::MutateFile { .. } => Reply::FileMutated,
        };
        WorkspaceRefusal {
            request_id,
            workspace_id,
            reply,
        }
    }
}

/// The reply a [`WorkspaceRequest`] takes when it fails as a whole: on another Server or
/// Session, on a stopping Server, or when its work panicked.
#[derive(Clone, Debug)]
pub struct WorkspaceRefusal {
    request_id: u64,
    workspace_id: WorkspaceId,
    reply: Reply,
}

/// Which reply answers the request, with what it repeats back.
#[derive(Clone, Debug)]
enum Reply {
    GitDiff(RelativePathBuf),
    GitOldFile(RelativePathBuf),
    GitLog,
    GitBranches,
    GitCommitBranches(String),
    GitCommit(String),
    WorktreeSetupStatus,
    WorktreeRemoval,
    RepositorySettings,
    Directory(RelativePathBuf),
    FileContent(RelativePathBuf),
    FileMutated,
}

impl WorkspaceRefusal {
    /// The request's own reply, failed with `reason`. A setup's status has no failure, so
    /// that one says there is no setup.
    pub fn answer(self, reason: String) -> ServerMessage {
        let Self {
            request_id,
            workspace_id,
            reply,
        } = self;
        match reply {
            Reply::GitDiff(path) => ServerMessage::GitDiff {
                request_id,
                workspace_id,
                path,
                result: Err(reason),
            },
            Reply::GitOldFile(path) => ServerMessage::GitOldFile {
                request_id,
                workspace_id,
                path,
                result: Err(reason),
            },
            Reply::GitLog => ServerMessage::GitLog {
                request_id,
                workspace_id,
                result: Err(reason),
            },
            Reply::GitBranches => ServerMessage::GitBranches {
                request_id,
                workspace_id,
                result: Err(reason),
            },
            Reply::GitCommitBranches(commit) => ServerMessage::GitCommitBranches {
                request_id,
                workspace_id,
                commit,
                result: Err(reason),
            },
            Reply::GitCommit(commit) => ServerMessage::GitCommit {
                request_id,
                workspace_id,
                commit,
                result: Err(reason),
            },
            Reply::WorktreeSetupStatus => ServerMessage::WorktreeSetupStatus {
                request_id,
                workspace_id,
                status: None,
            },
            Reply::WorktreeRemoval => ServerMessage::WorktreeRemoval {
                request_id,
                workspace_id,
                result: Err(reason),
            },
            Reply::RepositorySettings => ServerMessage::RepositorySettings {
                request_id,
                workspace_id,
                result: Err(reason),
            },
            Reply::Directory(path) => ServerMessage::Directory {
                request_id,
                workspace_id,
                path,
                result: Err(reason),
            },
            Reply::FileContent(path) => ServerMessage::FileContent {
                request_id,
                workspace_id,
                path,
                result: Err(reason),
            },
            Reply::FileMutated => ServerMessage::FileMutated {
                request_id,
                workspace_id,
                result: crate::FileMutationResult::Failed(reason),
            },
        }
    }
}
