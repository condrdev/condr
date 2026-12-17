//! What a Client asks of a Workspace's repositories (ADR 0017, ADR 0046, ADR 0079, ADR
//! 0083): diffs and old sides for Changes and the Preview Pane, Git History's pages,
//! commits and branches, and Create Worktree's branches. Each reads blobs, walks history
//! or waits on the network, never under the state lock, so each runs off the
//! connection's loop.

use super::*;
use condr_core::protocol::{
    BranchNames, Failure, GitBranchesRequest, GitCall, GitCommitBranchesRequest, GitCommitRequest,
    GitDiffRequest, GitLogRequest, GitOldFileRequest, Respond, kind,
};
use condr_core::{CommitDetails, FileDiff, GitBranches, GitLog, OldFile};

/// The largest Git History page a Client may ask for; the wire refuses more (ADR 0046).
const MAX_LOG_PAGE: u32 = 1000;

const NOT_IN_REPOSITORY: &str = "the path is not in a Git repository of the Workspace";

/// `GitService` (ADR 0104).
pub(in crate::server) fn serve(requester: &Requester, call: GitCall) -> bool {
    match call {
        GitCall::GetGitDiff(request, respond) => diff(requester, request, respond),
        GitCall::GetGitOldFile(request, respond) => old_file(requester, request, respond),
        GitCall::GetGitLog(request, respond) => log(requester, request, respond),
        GitCall::GetGitCommit(request, respond) => commit(requester, request, respond),
        GitCall::GetGitBranches(request, respond) => branches(requester, request, respond),
        GitCall::GetGitCommitBranches(request, respond) => {
            commit_branches(requester, request, respond)
        }
    }
}

/// Git itself failed: a missing commit, an unreadable object, a fetch.
fn git_failed(error: condr_core::GitError) -> Failure {
    Failure::new(kind::GIT_FAILED, error.to_string())
}

fn not_in_repository() -> Failure {
    Failure::new(kind::NOT_IN_REPOSITORY, NOT_IN_REPOSITORY)
}

/// `GetGitDiff`: one file's working tree against `HEAD` or the base (ADR 0034), or, with
/// `commit`, as that commit changed it against its first parent. A whole large file takes
/// a while.
fn diff(requester: &Requester, request: GitDiffRequest, respond: Respond<FileDiff>) -> bool {
    let GitDiffRequest {
        workspace_id,
        path,
        against,
        full_context,
        commit,
    } = request;
    let repository = if commit.is_some() {
        // A commit's own changes name a renamed file's old path. One lock: a Workspace
        // closed in between is "unknown", not "not in a repository".
        let state = requester.state.lock().or_abort();
        checked_root(&state, workspace_id)
            .map_err(unknown_workspace)
            .and_then(|_| {
                holding(&state, workspace_id, &path)
                    .map(|git| (git.repository.clone(), None, None))
                    .ok_or_else(not_in_repository)
            })
    } else {
        compared_side(&requester.state, workspace_id, &path, against)
    };
    requester.off_loop_call(Shutdown::Abandons, respond, move || {
        let (repository, old_path, base) = repository?;
        match &commit {
            Some(commit) => repository.commit_file_diff(commit, &path, full_context),
            None => repository.file_diff(&path, old_path.as_deref(), base.as_ref(), full_context),
        }
        .map_err(git_failed)
    })
}

/// `GetGitOldFile`: the side `GetGitDiff` compares with, as a checkout would write it: a
/// blob read and a checkout's filters (ADR 0050).
fn old_file(requester: &Requester, request: GitOldFileRequest, respond: Respond<OldFile>) -> bool {
    let repository = compared_side(
        &requester.state,
        request.workspace_id,
        &request.path,
        request.against,
    );
    requester.off_loop_call(Shutdown::Abandons, respond, move || {
        let (repository, old_path, base) = repository?;
        repository
            .old_file(&request.path, old_path.as_deref(), base.as_ref())
            .map_err(git_failed)
    })
}

/// `GetGitLog`: a page of Git History; a long history walks for a while.
fn log(requester: &Requester, request: GitLogRequest, respond: Respond<GitLog>) -> bool {
    let repository =
        workspace_repository(&requester.state, request.workspace_id, &request.repository);
    #[cfg(test)]
    let state = Arc::clone(&requester.state);
    requester.off_loop_call(Shutdown::Abandons, respond, move || {
        #[cfg(test)]
        RuntimeState::panic_if_injected(&state, "git-log", request.workspace_id.as_u64());
        repository?
            .log(
                &request.from,
                &request.start,
                &request.filter,
                request.skip,
                request.limit.min(MAX_LOG_PAGE),
            )
            .map_err(git_failed)
    })
}

/// `GetGitCommit`: one commit's message and up to a thousand files to count.
fn commit(
    requester: &Requester,
    request: GitCommitRequest,
    respond: Respond<CommitDetails>,
) -> bool {
    let repository =
        workspace_repository(&requester.state, request.workspace_id, &request.repository);
    requester.off_loop_call(Shutdown::Abandons, respond, move || {
        repository?.commit(&request.commit).map_err(git_failed)
    })
}

/// `GetGitBranches`: what Create Worktree and Open Existing Worktree offer, after the
/// person's own `git fetch` when asked (ADR 0083). The fetch waits on the network, so
/// stopping does not wait for it.
fn branches(
    requester: &Requester,
    request: GitBranchesRequest,
    respond: Respond<GitBranches>,
) -> bool {
    let repository = workspace_repository(
        &requester.state,
        request.workspace_id,
        &RelativePathBuf::new(),
    );
    requester.off_loop_call(Shutdown::Abandons, respond, move || {
        let repository = repository?;
        let fetch_error = request
            .fetch
            .then(|| repository.fetch(request.start.as_deref()).err())
            .flatten()
            .map(|error| error.to_string());
        let mut branches = repository.branches().map_err(git_failed)?;
        branches.fetch_error = fetch_error;
        Ok(branches)
    })
}

/// `GetGitCommitBranches`: the branches whose tips reach a commit, one merge base per
/// branch.
fn commit_branches(
    requester: &Requester,
    request: GitCommitBranchesRequest,
    respond: Respond<BranchNames>,
) -> bool {
    let repository =
        workspace_repository(&requester.state, request.workspace_id, &request.repository);
    requester.off_loop_call(Shutdown::Abandons, respond, move || {
        repository?
            .commit_branches(&request.commit)
            .map_err(git_failed)
    })
}

/// The repository of a Workspace that holds `path`, relative to the Root (ADR 0073).
pub(in crate::server) fn holding<'a>(
    state: &'a RuntimeState,
    workspace_id: WorkspaceId,
    path: &relative_path::RelativePath,
) -> Option<&'a RepositoryGit> {
    state
        .workspace_git
        .get(&workspace_id)?
        .iter()
        .find(|git| git.repository.to_repository(path).is_some())
}

/// What a working-tree diff of `path` compares with: the repository, where `against`'s side
/// has a renamed file, and the base when `against` names one (ADR 0034).
fn compared_side(
    state: &Arc<Mutex<RuntimeState>>,
    workspace_id: WorkspaceId,
    path: &relative_path::RelativePath,
    against: DiffBase,
) -> Result<
    (
        GitRepository,
        Option<RelativePathBuf>,
        Option<condr_core::GitBase>,
    ),
    Failure,
> {
    // One lock: a Workspace closed in between is "unknown", not "not in a repository".
    let state = state.lock().or_abort();
    checked_root(&state, workspace_id).map_err(unknown_workspace)?;
    let git = holding(&state, workspace_id, path).ok_or_else(not_in_repository)?;
    let (changes, base) = match (against, &git.base) {
        (DiffBase::Head, _) => (&git.changes, None),
        (DiffBase::MergeBase, Some((base, changes))) => (changes, Some(base.clone())),
        (DiffBase::MergeBase, None) => {
            return Err(Failure::new(
                kind::NO_BASE_BRANCH,
                "the Workspace has no base branch",
            ));
        }
    };
    // A renamed file compares with where that side has it.
    let old_path = changes
        .entries
        .iter()
        .find(|entry| entry.path == path)
        .and_then(|entry| entry.old_path.clone());
    Ok((git.repository.clone(), old_path, base))
}

/// The repository whose directory under the Root is `directory`, for Git History's
/// requests. One lock, as [`compared_side`].
fn workspace_repository(
    state: &Arc<Mutex<RuntimeState>>,
    workspace_id: WorkspaceId,
    directory: &relative_path::RelativePath,
) -> Result<condr_core::GitRepository, Failure> {
    let state = state.lock().or_abort();
    checked_root(&state, workspace_id).map_err(unknown_workspace)?;
    state
        .workspace_git
        .get(&workspace_id)
        .into_iter()
        .flatten()
        .find(|git| git.repository.directory() == directory)
        .map(|git| git.repository.clone())
        .ok_or_else(|| {
            Failure::new(
                kind::NOT_IN_REPOSITORY,
                "the Workspace has no such Git repository",
            )
        })
}
