//! A Workspace's requests (`ClientMessage::Workspace`) and `RefreshWorkspace`: the one
//! place their Server and Session are checked, a request for another refused in its own
//! reply ([`WorkspaceRefusal`]), and each routed to the module that answers it. Each looks
//! its Workspace up itself, under the lock its answer reads.

use super::*;

/// `ClientMessage::Workspace`.
pub(super) fn handle(
    requester: &Requester,
    server_id: ServerId,
    session_id: SessionId,
    request_id: u64,
    workspace_id: WorkspaceId,
    request: WorkspaceRequest,
) -> bool {
    let refusal = request.refusal(request_id, workspace_id);
    if let Err(reason) = addressed(&requester.state, server_id, session_id) {
        return requester.answer(refusal.answer(reason));
    }
    match request {
        WorkspaceRequest::GitDiff {
            path,
            against,
            full_context,
            commit,
        } => workspace_git::requests::diff(
            requester,
            refusal,
            request_id,
            workspace_id,
            path,
            against,
            full_context,
            commit,
        ),
        WorkspaceRequest::GitOldFile { path, against } => workspace_git::requests::old_file(
            requester,
            refusal,
            request_id,
            workspace_id,
            path,
            against,
        ),
        WorkspaceRequest::GitLog {
            from,
            start,
            filter,
            skip,
            limit,
            repository,
        } => workspace_git::requests::log(
            requester,
            refusal,
            request_id,
            workspace_id,
            from,
            start,
            filter,
            skip,
            limit,
            repository,
        ),
        WorkspaceRequest::GitBranches { fetch, start } => workspace_git::requests::branches(
            requester,
            refusal,
            request_id,
            workspace_id,
            fetch,
            start,
        ),
        WorkspaceRequest::GitCommitBranches { commit, repository } => {
            workspace_git::requests::commit_branches(
                requester,
                refusal,
                request_id,
                workspace_id,
                commit,
                repository,
            )
        }
        WorkspaceRequest::GitCommit { commit, repository } => workspace_git::requests::commit(
            requester,
            refusal,
            request_id,
            workspace_id,
            commit,
            repository,
        ),
        WorkspaceRequest::WorktreeSetupStatus => {
            worktrees::setup_status(requester, request_id, workspace_id)
        }
        WorkspaceRequest::WorktreeRemoval => {
            worktrees::removal_preview(requester, refusal, request_id, workspace_id)
        }
        WorkspaceRequest::RepositorySettings => {
            repository_settings::read(requester, refusal, request_id, workspace_id)
        }
        WorkspaceRequest::SaveRepositorySettings {
            setup,
            teardown,
            include,
        } => repository_settings::save(
            requester,
            refusal,
            request_id,
            workspace_id,
            setup,
            teardown,
            include,
        ),
        WorkspaceRequest::SaveRunConfigurations {
            configurations,
            renamed,
        } => repository_settings::save_run(
            requester,
            refusal,
            request_id,
            workspace_id,
            configurations,
            renamed,
        ),
        WorkspaceRequest::ListDirectory { path } => {
            files::list_directory(requester, refusal, request_id, workspace_id, path)
        }
        WorkspaceRequest::ReadFile { path } => {
            files::read_file(requester, refusal, request_id, workspace_id, path)
        }
        WorkspaceRequest::MutateFile { mutation } => {
            files::mutate_file(requester, refusal, request_id, workspace_id, mutation)
        }
    }
}

/// `RefreshWorkspace`, which has no reply of its own: a refusal is an error.
pub(super) fn refresh(
    requester: &Requester,
    server_id: ServerId,
    session_id: SessionId,
    workspace_id: WorkspaceId,
) -> bool {
    match addressed(&requester.state, server_id, session_id)
        .and_then(|()| refresh_workspace(&requester.state, workspace_id))
    {
        Ok(()) => false,
        Err(message) => requester.answer(ServerMessage::Error { message }),
    }
}

/// Whether a request names this Server and its Session. Neither changes while the Server
/// runs, so the Workspace lookup that follows need not share this lock.
fn addressed(
    state: &Mutex<RuntimeState>,
    server_id: ServerId,
    session_id: SessionId,
) -> Result<(), String> {
    let state = state.lock().or_abort();
    if server_id != state.server_id {
        Err("unknown Server".into())
    } else if session_id != state.session_id {
        Err("unknown Session".into())
    } else {
        Ok(())
    }
}
