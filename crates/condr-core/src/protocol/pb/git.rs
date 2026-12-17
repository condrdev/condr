//! A Workspace's Git on the wire (ADR 0046, 0079, 0083): `GitService`'s messages (ADR
//! 0104), its diffs, log, commits and branches. The diff, log and commit they carry are
//! Session types, in `session.rs`.

use super::session::MAX_LOG_REFS;
use super::*;
use crate::protocol::DiffBase;
use crate::protocol::calls::{self as domain, CallPayload};
use crate::{
    CommitDetails, FileDiff, GitBranches, GitLog, LinkedWorktree, LogFilter, LogStart, OldFile,
};

pub(super) fn encode_diff_base(against: DiffBase) -> i32 {
    (match against {
        DiffBase::Head => super::DiffBase::Head,
        DiffBase::MergeBase => super::DiffBase::MergeBase,
    }) as i32
}

pub(super) fn decode_diff_base(raw: i32) -> WireResult<DiffBase> {
    Ok(match enum_value(raw, "diff base")? {
        super::DiffBase::Unspecified => unreachable!("enum_value rejects 0"),
        super::DiffBase::Head => DiffBase::Head,
        super::DiffBase::MergeBase => DiffBase::MergeBase,
    })
}

pub(super) fn encode_branches(branches: &GitBranches) -> Result<super::GitBranches, String> {
    Ok(super::GitBranches {
        local: branches.local.clone(),
        remote: branches.remote.clone(),
        worktrees: branches
            .worktrees
            .iter()
            .map(|worktree| {
                Ok(super::LinkedWorktree {
                    root_directory: path_text(&worktree.root)?,
                    branch: worktree.branch.clone(),
                })
            })
            .collect::<Result<_, String>>()?,
        fetch_error: branches.fetch_error.clone(),
    })
}

pub(super) fn decode_branches(branches: super::GitBranches) -> WireResult<GitBranches> {
    bounded(branches.local.len(), MAX_LOG_REFS, "local branches")?;
    bounded(branches.remote.len(), MAX_LOG_REFS, "remote branches")?;
    bounded(branches.worktrees.len(), MAX_LOG_REFS, "worktrees")?;
    Ok(GitBranches {
        local: branches.local,
        remote: branches.remote,
        worktrees: branches
            .worktrees
            .into_iter()
            .map(|worktree| LinkedWorktree {
                root: PathBuf::from(worktree.root_directory),
                branch: worktree.branch,
            })
            .collect(),
        fetch_error: branches.fetch_error,
    })
}

pub(super) fn encode_branch_names(names: &[String]) -> BranchNames {
    BranchNames {
        names: names.to_vec(),
    }
}

pub(super) fn decode_branch_names(branches: BranchNames) -> WireResult<Vec<String>> {
    bounded(branches.names.len(), MAX_LOG_REFS, "branches")?;
    Ok(branches.names)
}

// `GitService`'s messages (ADR 0104). A request's `server_id`, `session_id` and
// `request_id` belong to its flat member, compat(0.3.3): a Call carries its own.

impl CallPayload for domain::GitDiffRequest {
    type Wire = GitDiffRequest;

    fn to_wire(&self) -> Result<GitDiffRequest, String> {
        Ok(GitDiffRequest {
            workspace_id: self.workspace_id.as_u64(),
            path: self.path.to_string(),
            against: encode_diff_base(self.against),
            full_context: self.full_context,
            commit: self.commit.clone(),
            ..Default::default()
        })
    }

    fn from_wire(m: GitDiffRequest) -> WireResult<Self> {
        Ok(Self {
            workspace_id: workspace(m.workspace_id),
            path: relative_path(m.path)?,
            against: decode_diff_base(m.against)?,
            full_context: m.full_context,
            commit: m.commit,
        })
    }
}

impl CallPayload for domain::GitOldFileRequest {
    type Wire = GitOldFileRequest;

    fn to_wire(&self) -> Result<GitOldFileRequest, String> {
        Ok(GitOldFileRequest {
            workspace_id: self.workspace_id.as_u64(),
            path: self.path.to_string(),
            against: encode_diff_base(self.against),
            ..Default::default()
        })
    }

    fn from_wire(m: GitOldFileRequest) -> WireResult<Self> {
        Ok(Self {
            workspace_id: workspace(m.workspace_id),
            path: relative_path(m.path)?,
            against: decode_diff_base(m.against)?,
        })
    }
}

impl CallPayload for domain::GitLogRequest {
    type Wire = GitLogRequest;

    fn to_wire(&self) -> Result<GitLogRequest, String> {
        Ok(GitLogRequest {
            workspace_id: self.workspace_id.as_u64(),
            from: self.from.clone(),
            skip: self.skip,
            limit: self.limit,
            repository: self.repository.to_string(),
            all_refs: self.start == LogStart::All,
            r#ref: match &self.start {
                LogStart::Ref(name) => Some(name.clone()),
                LogStart::Head | LogStart::All => None,
            },
            text: self.filter.text.clone(),
            author: self.filter.author.clone(),
            since: self.filter.since,
            until: self.filter.until,
            ..Default::default()
        })
    }

    fn from_wire(m: GitLogRequest) -> WireResult<Self> {
        bounded(m.from.len(), MAX_LOG_REFS, "log starts")?;
        Ok(Self {
            workspace_id: workspace(m.workspace_id),
            from: m.from,
            start: match (m.r#ref, m.all_refs) {
                (Some(name), _) => LogStart::Ref(name),
                (None, true) => LogStart::All,
                (None, false) => LogStart::Head,
            },
            filter: LogFilter {
                text: m.text,
                author: m.author,
                since: m.since,
                until: m.until,
            },
            skip: m.skip,
            limit: m.limit,
            repository: relative_path(m.repository)?,
        })
    }
}

impl CallPayload for domain::GitCommitRequest {
    type Wire = GitCommitRequest;

    fn to_wire(&self) -> Result<GitCommitRequest, String> {
        Ok(GitCommitRequest {
            workspace_id: self.workspace_id.as_u64(),
            commit: self.commit.clone(),
            repository: self.repository.to_string(),
            ..Default::default()
        })
    }

    fn from_wire(m: GitCommitRequest) -> WireResult<Self> {
        Ok(Self {
            workspace_id: workspace(m.workspace_id),
            commit: m.commit,
            repository: relative_path(m.repository)?,
        })
    }
}

impl CallPayload for domain::GitBranchesRequest {
    type Wire = GitBranchesRequest;

    fn to_wire(&self) -> Result<GitBranchesRequest, String> {
        Ok(GitBranchesRequest {
            workspace_id: self.workspace_id.as_u64(),
            fetch: self.fetch,
            start: self.start.clone(),
            ..Default::default()
        })
    }

    fn from_wire(m: GitBranchesRequest) -> WireResult<Self> {
        Ok(Self {
            workspace_id: workspace(m.workspace_id),
            fetch: m.fetch,
            start: m.start,
        })
    }
}

impl CallPayload for domain::GitCommitBranchesRequest {
    type Wire = GitCommitBranchesRequest;

    fn to_wire(&self) -> Result<GitCommitBranchesRequest, String> {
        Ok(GitCommitBranchesRequest {
            workspace_id: self.workspace_id.as_u64(),
            commit: self.commit.clone(),
            repository: self.repository.to_string(),
            ..Default::default()
        })
    }

    fn from_wire(m: GitCommitBranchesRequest) -> WireResult<Self> {
        Ok(Self {
            workspace_id: workspace(m.workspace_id),
            commit: m.commit,
            repository: relative_path(m.repository)?,
        })
    }
}

impl CallPayload for FileDiff {
    type Wire = super::FileDiff;

    fn to_wire(&self) -> Result<super::FileDiff, String> {
        Ok(self.into())
    }

    fn from_wire(wire: super::FileDiff) -> WireResult<Self> {
        wire.try_into()
    }
}

impl CallPayload for OldFile {
    type Wire = super::OldFile;

    fn to_wire(&self) -> Result<super::OldFile, String> {
        Ok(super::OldFile {
            side: Some(match self {
                OldFile::Text(text) => old_file::Side::Text(text.clone()),
                OldFile::Added => old_file::Side::Added(Empty {}),
                OldFile::None => old_file::Side::None(Empty {}),
            }),
        })
    }

    fn from_wire(wire: super::OldFile) -> WireResult<Self> {
        Ok(match member(wire.side)? {
            old_file::Side::Text(text) => OldFile::Text(text),
            old_file::Side::Added(_) => OldFile::Added,
            old_file::Side::None(_) => OldFile::None,
        })
    }
}

impl CallPayload for GitLog {
    type Wire = super::GitLog;

    fn to_wire(&self) -> Result<super::GitLog, String> {
        Ok(self.into())
    }

    fn from_wire(wire: super::GitLog) -> WireResult<Self> {
        wire.try_into()
    }
}

impl CallPayload for CommitDetails {
    type Wire = super::CommitDetails;

    fn to_wire(&self) -> Result<super::CommitDetails, String> {
        Ok(self.into())
    }

    fn from_wire(wire: super::CommitDetails) -> WireResult<Self> {
        wire.try_into()
    }
}

impl CallPayload for GitBranches {
    type Wire = super::GitBranches;

    fn to_wire(&self) -> Result<super::GitBranches, String> {
        encode_branches(self)
    }

    fn from_wire(wire: super::GitBranches) -> WireResult<Self> {
        decode_branches(wire)
    }
}

impl CallPayload for Vec<String> {
    type Wire = BranchNames;

    fn to_wire(&self) -> Result<BranchNames, String> {
        Ok(encode_branch_names(self))
    }

    fn from_wire(wire: BranchNames) -> WireResult<Self> {
        decode_branch_names(wire)
    }
}
