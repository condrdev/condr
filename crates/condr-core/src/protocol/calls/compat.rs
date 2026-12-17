//! Calls with a peer that predates them (ADR 0104), compat(0.3.3): a 0.3.3 Client's flat
//! request served as the Call it stands for and answered with its own reply, and a Call
//! sent to a 0.3.3 Server as its flat member, whose reply answers the Call. Delete this
//! module and the flat members once 0.3.3 no longer updates in place.

use super::*;

/// How a 0.3.3 Client's request is answered: its own reply, built from the outcome.
pub(crate) struct Legacy(Box<dyn FnOnce(Result<Response, Failure>) -> ServerMessage + Send>);

pub(crate) fn legacy_answer(legacy: Legacy, outcome: Result<Response, Failure>) -> ServerMessage {
    (legacy.0)(outcome)
}

/// A 0.3.3 Client's flat request as the Call it stands for, or the message back when it
/// is not one.
// The message goes back as it came, never copied, on the loop's every message.
#[allow(clippy::result_large_err)]
pub fn accept(
    message: ClientMessage,
    sink: &Arc<dyn ReplySink>,
) -> Result<InboundCall, ClientMessage> {
    let ClientMessage::Workspace {
        server_id,
        session_id,
        request_id,
        workspace_id,
        request,
    } = message
    else {
        return Err(message);
    };
    let (request, legacy): (Request, Legacy) = match request {
        WorkspaceRequest::GitDiff {
            path,
            against,
            full_context,
            commit,
        } => (
            GitRequest::GetGitDiff(GitDiffRequest {
                workspace_id,
                path: path.clone(),
                against,
                full_context,
                commit,
            })
            .into(),
            legacy(move |outcome| ServerMessage::GitDiff {
                request_id,
                workspace_id,
                path,
                result: legacy_result(outcome, |response| match response {
                    Response::Git(GitResponse::GetGitDiff(diff)) => Some(diff),
                    _ => None,
                }),
            }),
        ),
        WorkspaceRequest::GitOldFile { path, against } => (
            GitRequest::GetGitOldFile(GitOldFileRequest {
                workspace_id,
                path: path.clone(),
                against,
            })
            .into(),
            legacy(move |outcome| ServerMessage::GitOldFile {
                request_id,
                workspace_id,
                path,
                result: legacy_result(outcome, |response| match response {
                    Response::Git(GitResponse::GetGitOldFile(side)) => Some(side),
                    _ => None,
                }),
            }),
        ),
        WorkspaceRequest::GitLog {
            from,
            start,
            filter,
            skip,
            limit,
            repository,
        } => (
            GitRequest::GetGitLog(GitLogRequest {
                workspace_id,
                from,
                start,
                filter,
                skip,
                limit,
                repository,
            })
            .into(),
            legacy(move |outcome| ServerMessage::GitLog {
                request_id,
                workspace_id,
                result: legacy_result(outcome, |response| match response {
                    Response::Git(GitResponse::GetGitLog(log)) => Some(log),
                    _ => None,
                }),
            }),
        ),
        WorkspaceRequest::GitCommit { commit, repository } => (
            GitRequest::GetGitCommit(GitCommitRequest {
                workspace_id,
                commit: commit.clone(),
                repository,
            })
            .into(),
            legacy(move |outcome| ServerMessage::GitCommit {
                request_id,
                workspace_id,
                commit,
                result: legacy_result(outcome, |response| match response {
                    Response::Git(GitResponse::GetGitCommit(details)) => Some(details),
                    _ => None,
                }),
            }),
        ),
        WorkspaceRequest::GitBranches { fetch, start } => (
            GitRequest::GetGitBranches(GitBranchesRequest {
                workspace_id,
                fetch,
                start,
            })
            .into(),
            legacy(move |outcome| ServerMessage::GitBranches {
                request_id,
                workspace_id,
                result: legacy_result(outcome, |response| match response {
                    Response::Git(GitResponse::GetGitBranches(branches)) => Some(branches),
                    _ => None,
                }),
            }),
        ),
        WorkspaceRequest::GitCommitBranches { commit, repository } => (
            GitRequest::GetGitCommitBranches(GitCommitBranchesRequest {
                workspace_id,
                commit: commit.clone(),
                repository,
            })
            .into(),
            legacy(move |outcome| ServerMessage::GitCommitBranches {
                request_id,
                workspace_id,
                commit,
                result: legacy_result(outcome, |response| match response {
                    Response::Git(GitResponse::GetGitCommitBranches(names)) => Some(names),
                    _ => None,
                }),
            }),
        ),
        request => {
            return Err(ClientMessage::Workspace {
                server_id,
                session_id,
                request_id,
                workspace_id,
                request,
            });
        }
    };
    Ok(InboundCall {
        server_id,
        session_id,
        request,
        responder: Responder::legacy(legacy, Arc::clone(sink)),
    })
}

fn legacy(
    answer: impl FnOnce(Result<Response, Failure>) -> ServerMessage + Send + 'static,
) -> Legacy {
    Legacy(Box::new(answer))
}

/// A 0.3.3 reply's `Result`, whose error is only the message.
fn legacy_result<T>(
    outcome: Result<Response, Failure>,
    pick: fn(Response) -> Option<T>,
) -> Result<T, String> {
    match outcome {
        // A Respond answers only as its own method, so `pick` always finds it.
        Ok(response) => pick(response).ok_or_else(|| Failure::internal().message),
        Err(failure) => Err(failure.message),
    }
}

/// What a 0.3.3 Server takes for `call`: its flat member, with the Call's id as the
/// request's. `None`: a method that Server does not have.
pub fn request(call: &Call) -> Option<ClientMessage> {
    let Call {
        id,
        server_id,
        session_id,
        request,
    } = call.clone();
    let workspace = |workspace_id, request| ClientMessage::Workspace {
        server_id,
        session_id,
        request_id: id,
        workspace_id,
        request,
    };
    let Request::Git(request) = request;
    Some(match request {
        GitRequest::GetGitDiff(request) => workspace(
            request.workspace_id,
            WorkspaceRequest::GitDiff {
                path: request.path,
                against: request.against,
                full_context: request.full_context,
                commit: request.commit,
            },
        ),
        GitRequest::GetGitOldFile(request) => workspace(
            request.workspace_id,
            WorkspaceRequest::GitOldFile {
                path: request.path,
                against: request.against,
            },
        ),
        GitRequest::GetGitLog(request) => workspace(
            request.workspace_id,
            WorkspaceRequest::GitLog {
                from: request.from,
                start: request.start,
                filter: request.filter,
                skip: request.skip,
                limit: request.limit,
                repository: request.repository,
            },
        ),
        GitRequest::GetGitCommit(request) => workspace(
            request.workspace_id,
            WorkspaceRequest::GitCommit {
                commit: request.commit,
                repository: request.repository,
            },
        ),
        GitRequest::GetGitBranches(request) => workspace(
            request.workspace_id,
            WorkspaceRequest::GitBranches {
                fetch: request.fetch,
                start: request.start,
            },
        ),
        GitRequest::GetGitCommitBranches(request) => workspace(
            request.workspace_id,
            WorkspaceRequest::GitCommitBranches {
                commit: request.commit,
                repository: request.repository,
            },
        ),
    })
}

/// A 0.3.3 Server's reply as the [`Reply`] to the Call whose id it carries, or the message
/// back when it is not one. Its error is only a message, so its kind is
/// [`kind::REJECTED`].
#[allow(clippy::result_large_err)]
pub fn reply(message: ServerMessage) -> Result<Reply, ServerMessage> {
    Ok(match message {
        ServerMessage::GitDiff {
            request_id, result, ..
        } => legacy_reply(request_id, result),
        ServerMessage::GitOldFile {
            request_id, result, ..
        } => legacy_reply(request_id, result),
        ServerMessage::GitLog {
            request_id, result, ..
        } => legacy_reply(request_id, result),
        ServerMessage::GitCommit {
            request_id, result, ..
        } => legacy_reply(request_id, result),
        ServerMessage::GitBranches {
            request_id, result, ..
        } => legacy_reply(request_id, result),
        ServerMessage::GitCommitBranches {
            request_id, result, ..
        } => legacy_reply(request_id, result),
        message => return Err(message),
    })
}

fn legacy_reply<T: CallPayload>(id: u64, result: Result<T, String>) -> Reply {
    Reply {
        id,
        outcome: match result {
            Ok(response) => encode_payload(&response)
                .map(EncodedPayload)
                .map_err(|error| Failure::new(kind::UNDECODABLE, error)),
            Err(message) => Err(Failure::new(kind::REJECTED, message)),
        },
    }
}

/// Whether a bare [`UNSUPPORTED_REQUEST`] error may answer `request`: a 0.3.0 Server
/// refuses a request it lacks with one that names no request, and it lacks the change
/// marks' old side (ADR 0050), compat(0.3.0).
pub fn refused_by_name(request: &Request) -> bool {
    matches!(request, Request::Git(GitRequest::GetGitOldFile(_)))
}
