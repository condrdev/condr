//! A Workspace's Git on the wire (ADR 0046, 0079, 0083): its diffs, log, commits and
//! branches. The diff, log and commit they carry are Session types, in `session.rs`.

use super::session::MAX_LOG_REFS;
use super::*;
use crate::protocol::DiffBase;
use crate::{GitBranches, LinkedWorktree};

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
