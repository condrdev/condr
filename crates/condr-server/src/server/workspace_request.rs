//! A Workspace's requests (`ClientMessage::Workspace`) that are not Calls yet (ADR 0104)
//! and `RefreshWorkspace`: their Server and Session are checked as a Call's are, a request
//! for another refused in its own reply ([`WorkspaceRefusal`]), and each routed to the
//! module that answers it. Each looks its Workspace up itself, under the lock its answer
//! reads.

use super::calls::addressed;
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
        WorkspaceRequest::GitDiff { .. }
        | WorkspaceRequest::GitOldFile { .. }
        | WorkspaceRequest::GitLog { .. }
        | WorkspaceRequest::GitBranches { .. }
        | WorkspaceRequest::GitCommitBranches { .. }
        | WorkspaceRequest::GitCommit { .. } => {
            unreachable!("the connection serves a 0.3.3 Client's Git requests as Calls")
        }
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
