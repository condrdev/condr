//! What a Client asks of a Workspace's repositories (ADR 0017, ADR 0046, ADR 0079, ADR
//! 0083): diffs and old sides for Changes and the Preview Pane, Git History's pages,
//! commits and branches, and Create Worktree's branches. Each reads blobs, walks history
//! or waits on the network, never under the state lock, so each runs off the
//! connection's loop.

use super::*;

/// The largest Git History page a Client may ask for; the wire refuses more (ADR 0046).
const MAX_LOG_PAGE: u32 = 1000;

const NOT_IN_REPOSITORY: &str = "the path is not in a Git repository of the Workspace";

/// `GitDiff`: one file's working tree against `HEAD` or the base (ADR 0034), or, with
/// `commit`, as that commit changed it against its first parent. A whole large file takes
/// a while.
#[allow(clippy::too_many_arguments)]
pub(in crate::server) fn diff(
    requester: &Requester,
    server_id: ServerId,
    session_id: SessionId,
    request_id: u64,
    workspace_id: WorkspaceId,
    path: RelativePathBuf,
    against: DiffBase,
    full_context: bool,
    commit: Option<String>,
) -> bool {
    let repository = if commit.is_some() {
        // A commit's own changes name a renamed file's old path. One lock: a Workspace
        // closed in between is "unknown", not "not in a repository".
        let state = requester.state.lock().or_abort();
        checked_root(&state, server_id, session_id, workspace_id).and_then(|_| {
            holding(&state, workspace_id, &path)
                .map(|git| (git.repository.clone(), None, None))
                .ok_or_else(|| NOT_IN_REPOSITORY.to_string())
        })
    } else {
        compared_side(
            &requester.state,
            server_id,
            session_id,
            workspace_id,
            &path,
            against,
        )
    };
    let asked = path.clone();
    requester.off_loop(
        Shutdown::Abandons,
        move || {
            let result = repository.and_then(|(repository, old_path, base)| {
                match &commit {
                    Some(commit) => repository.commit_file_diff(commit, &path, full_context),
                    None => repository.file_diff(
                        &path,
                        old_path.as_deref(),
                        base.as_ref(),
                        full_context,
                    ),
                }
                .map_err(|error| error.to_string())
            });
            ServerMessage::GitDiff {
                request_id,
                workspace_id,
                path,
                result,
            }
        },
        move |error| ServerMessage::GitDiff {
            request_id,
            workspace_id,
            path: asked,
            result: Err(error),
        },
    )
}

/// `GitOldFile`: the side `GitDiff` compares with, as a checkout would write it: a blob
/// read and a checkout's filters (ADR 0050).
pub(in crate::server) fn old_file(
    requester: &Requester,
    server_id: ServerId,
    session_id: SessionId,
    request_id: u64,
    workspace_id: WorkspaceId,
    path: RelativePathBuf,
    against: DiffBase,
) -> bool {
    let repository = compared_side(
        &requester.state,
        server_id,
        session_id,
        workspace_id,
        &path,
        against,
    );
    let asked = path.clone();
    requester.off_loop(
        Shutdown::Abandons,
        move || {
            let result = repository.and_then(|(repository, old_path, base)| {
                repository
                    .old_file(&path, old_path.as_deref(), base.as_ref())
                    .map_err(|error| error.to_string())
            });
            ServerMessage::GitOldFile {
                request_id,
                workspace_id,
                path,
                result,
            }
        },
        move |error| ServerMessage::GitOldFile {
            request_id,
            workspace_id,
            path: asked,
            result: Err(error),
        },
    )
}

/// `GitLog`: a page of Git History; a long history walks for a while.
#[allow(clippy::too_many_arguments)]
pub(in crate::server) fn log(
    requester: &Requester,
    server_id: ServerId,
    session_id: SessionId,
    request_id: u64,
    workspace_id: WorkspaceId,
    from: Vec<String>,
    start: condr_core::LogStart,
    filter: condr_core::LogFilter,
    skip: u32,
    limit: u32,
    repository: RelativePathBuf,
) -> bool {
    let repository = workspace_repository(
        &requester.state,
        server_id,
        session_id,
        workspace_id,
        &repository,
    );
    #[cfg(test)]
    let state = Arc::clone(&requester.state);
    let answer = move |result| ServerMessage::GitLog {
        request_id,
        workspace_id,
        result,
    };
    requester.off_loop(
        Shutdown::Abandons,
        move || {
            #[cfg(test)]
            RuntimeState::panic_if_injected(&state, "git-log", workspace_id.as_u64());
            answer(repository.and_then(|repository| {
                repository
                    .log(&from, &start, &filter, skip, limit.min(MAX_LOG_PAGE))
                    .map_err(|error| error.to_string())
            }))
        },
        move |error| answer(Err(error)),
    )
}

/// `GitCommit`: one commit's message and up to a thousand files to count.
pub(in crate::server) fn commit(
    requester: &Requester,
    server_id: ServerId,
    session_id: SessionId,
    request_id: u64,
    workspace_id: WorkspaceId,
    commit: String,
    repository: RelativePathBuf,
) -> bool {
    let repository = workspace_repository(
        &requester.state,
        server_id,
        session_id,
        workspace_id,
        &repository,
    );
    let asked = commit.clone();
    requester.off_loop(
        Shutdown::Abandons,
        move || {
            let result = repository.and_then(|repository| {
                repository
                    .commit(&commit)
                    .map_err(|error| error.to_string())
            });
            ServerMessage::GitCommit {
                request_id,
                workspace_id,
                commit,
                result,
            }
        },
        move |error| ServerMessage::GitCommit {
            request_id,
            workspace_id,
            commit: asked,
            result: Err(error),
        },
    )
}

/// `GitBranches`: what Create Worktree and Open Existing Worktree offer, after the
/// person's own `git fetch` when asked (ADR 0083). The fetch waits on the network, so
/// stopping does not wait for it.
pub(in crate::server) fn branches(
    requester: &Requester,
    server_id: ServerId,
    session_id: SessionId,
    request_id: u64,
    workspace_id: WorkspaceId,
    fetch: bool,
    start: Option<String>,
) -> bool {
    let repository = workspace_repository(
        &requester.state,
        server_id,
        session_id,
        workspace_id,
        &RelativePathBuf::new(),
    );
    let answer = move |result| ServerMessage::GitBranches {
        request_id,
        workspace_id,
        result,
    };
    requester.off_loop(
        Shutdown::Abandons,
        move || {
            answer(repository.and_then(|repository| {
                let fetch_error = fetch
                    .then(|| repository.fetch(start.as_deref()).err())
                    .flatten()
                    .map(|error| error.to_string());
                let mut branches = repository.branches().map_err(|error| error.to_string())?;
                branches.fetch_error = fetch_error;
                Ok(branches)
            }))
        },
        move |error| answer(Err(error)),
    )
}

/// `GitCommitBranches`: the branches whose tips reach a commit, one merge base per branch.
pub(in crate::server) fn commit_branches(
    requester: &Requester,
    server_id: ServerId,
    session_id: SessionId,
    request_id: u64,
    workspace_id: WorkspaceId,
    commit: String,
    repository: RelativePathBuf,
) -> bool {
    let repository = workspace_repository(
        &requester.state,
        server_id,
        session_id,
        workspace_id,
        &repository,
    );
    let asked = commit.clone();
    requester.off_loop(
        Shutdown::Abandons,
        move || {
            let result = repository.and_then(|repository| {
                repository
                    .commit_branches(&commit)
                    .map_err(|error| error.to_string())
            });
            ServerMessage::GitCommitBranches {
                request_id,
                workspace_id,
                commit,
                result,
            }
        },
        move |error| ServerMessage::GitCommitBranches {
            request_id,
            workspace_id,
            commit: asked,
            result: Err(error),
        },
    )
}

/// The repository of a Workspace that holds `path`, relative to the Root (ADR 0073).
pub(in crate::server) fn repository_holding(
    state: &Arc<Mutex<RuntimeState>>,
    workspace_id: WorkspaceId,
    path: &relative_path::RelativePath,
) -> Option<GitRepository> {
    holding(&state.lock().or_abort(), workspace_id, path).map(|git| git.repository.clone())
}

fn holding<'a>(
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
    server_id: ServerId,
    session_id: SessionId,
    workspace_id: WorkspaceId,
    path: &relative_path::RelativePath,
    against: DiffBase,
) -> Result<
    (
        GitRepository,
        Option<RelativePathBuf>,
        Option<condr_core::GitBase>,
    ),
    String,
> {
    // One lock: a Workspace closed in between is "unknown", not "not in a repository".
    let state = state.lock().or_abort();
    checked_root(&state, server_id, session_id, workspace_id)?;
    let git = holding(&state, workspace_id, path).ok_or_else(|| NOT_IN_REPOSITORY.to_string())?;
    let (changes, base) = match (against, &git.base) {
        (DiffBase::Head, _) => (&git.changes, None),
        (DiffBase::MergeBase, Some((base, changes))) => (changes, Some(base.clone())),
        (DiffBase::MergeBase, None) => {
            return Err("the Workspace has no base branch".to_string());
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
    server_id: ServerId,
    session_id: SessionId,
    workspace_id: WorkspaceId,
    directory: &relative_path::RelativePath,
) -> Result<condr_core::GitRepository, String> {
    let state = state.lock().or_abort();
    checked_root(&state, server_id, session_id, workspace_id)?;
    state
        .workspace_git
        .get(&workspace_id)
        .into_iter()
        .flatten()
        .find(|git| git.repository.directory() == directory)
        .map(|git| git.repository.clone())
        .ok_or_else(|| "the Workspace has no such Git repository".to_string())
}
