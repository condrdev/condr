//! [`WorkspaceRequest`] on the wire: each request is its own `ClientMessage` member that
//! repeats the Server, Session, request id and Workspace (ADR 0028), which the domain
//! carries once in [`ClientMessage::Workspace`].

use super::client_message::Message;
use super::files::{decode_mutation, encode_mutation};
use super::git::{decode_diff_base, encode_diff_base};
use super::repository::{
    decode_renames, decode_run_configurations, encode_renames, encode_run_configurations,
};
use super::session::MAX_LOG_REFS;
use super::*;
use crate::protocol::{ClientMessage, ServerId, SessionId, WorkspaceRequest};
use crate::{LogStart, WorkspaceId};

/// The member that carries `request` and its address.
pub(super) fn encode(
    server_id: ServerId,
    session_id: SessionId,
    request_id: u64,
    workspace_id: WorkspaceId,
    request: &WorkspaceRequest,
) -> Message {
    let server_id = server_id.0;
    let session_id = session_id.0;
    let workspace_id = workspace_id.as_u64();
    let query = || super::WorkspaceQuery {
        server_id,
        session_id,
        request_id,
        workspace_id,
    };
    let path_request = |path: &RelativePathBuf| PathRequest {
        server_id,
        session_id,
        request_id,
        workspace_id,
        path: path.to_string(),
    };
    match request {
        WorkspaceRequest::GitDiff {
            path,
            against,
            full_context,
            commit,
        } => Message::GitDiff(GitDiffRequest {
            server_id,
            session_id,
            request_id,
            workspace_id,
            path: path.to_string(),
            against: encode_diff_base(*against),
            full_context: *full_context,
            commit: commit.clone(),
        }),
        WorkspaceRequest::GitOldFile { path, against } => {
            Message::GitOldFile(super::GitOldFileRequest {
                server_id,
                session_id,
                request_id,
                workspace_id,
                path: path.to_string(),
                against: encode_diff_base(*against),
            })
        }
        WorkspaceRequest::GitLog {
            from,
            start,
            filter,
            skip,
            limit,
            repository,
        } => Message::GitLog(super::GitLogRequest {
            server_id,
            session_id,
            request_id,
            workspace_id,
            from: from.clone(),
            skip: *skip,
            limit: *limit,
            repository: repository.to_string(),
            all_refs: *start == LogStart::All,
            r#ref: match start {
                LogStart::Ref(name) => Some(name.clone()),
                LogStart::Head | LogStart::All => None,
            },
            text: filter.text.clone(),
            author: filter.author.clone(),
            since: filter.since,
            until: filter.until,
        }),
        WorkspaceRequest::GitBranches { fetch, start } => {
            Message::GitBranches(super::GitBranchesRequest {
                server_id,
                session_id,
                request_id,
                workspace_id,
                fetch: *fetch,
                start: start.clone(),
            })
        }
        WorkspaceRequest::GitCommitBranches { commit, repository } => {
            Message::GitCommitBranches(super::GitCommitBranchesRequest {
                server_id,
                session_id,
                request_id,
                workspace_id,
                commit: commit.clone(),
                repository: repository.to_string(),
            })
        }
        WorkspaceRequest::GitCommit { commit, repository } => {
            Message::GitCommit(super::GitCommitRequest {
                server_id,
                session_id,
                request_id,
                workspace_id,
                commit: commit.clone(),
                repository: repository.to_string(),
            })
        }
        WorkspaceRequest::WorktreeSetupStatus => Message::WorktreeSetupStatus(query()),
        WorkspaceRequest::WorktreeRemoval => Message::WorktreeRemoval(query()),
        WorkspaceRequest::RepositorySettings => Message::RepositorySettings(query()),
        WorkspaceRequest::SaveRepositorySettings {
            setup,
            teardown,
            include,
        } => Message::SaveRepositorySettings(super::SaveRepositorySettings {
            server_id,
            session_id,
            request_id,
            workspace_id,
            setup: setup.clone(),
            teardown: teardown.clone(),
            include: include.clone(),
        }),
        WorkspaceRequest::SaveRunConfigurations {
            configurations,
            renamed,
        } => Message::SaveRunConfigurations(super::SaveRunConfigurations {
            server_id,
            session_id,
            request_id,
            workspace_id,
            configurations: encode_run_configurations(configurations),
            renamed: encode_renames(renamed),
        }),
        WorkspaceRequest::ListDirectory { path } => Message::ListDirectory(path_request(path)),
        WorkspaceRequest::ReadFile { path } => Message::ReadFile(path_request(path)),
        WorkspaceRequest::MutateFile { mutation } => Message::MutateFile(FileMutationRequest {
            server_id,
            session_id,
            request_id,
            workspace_id,
            mutation: Some(encode_mutation(mutation)),
        }),
    }
}

/// [`ClientMessage::Workspace`] at the address a member repeats.
fn addressed(
    server_id: u64,
    session_id: u64,
    request_id: u64,
    workspace_id: u64,
    request: WorkspaceRequest,
) -> ClientMessage {
    ClientMessage::Workspace {
        server_id: ServerId(server_id),
        session_id: SessionId(session_id),
        request_id,
        workspace_id: workspace(workspace_id),
        request,
    }
}

pub(super) fn git_diff(m: GitDiffRequest) -> WireResult<ClientMessage> {
    Ok(addressed(
        m.server_id,
        m.session_id,
        m.request_id,
        m.workspace_id,
        WorkspaceRequest::GitDiff {
            path: relative_path(m.path)?,
            against: decode_diff_base(m.against)?,
            full_context: m.full_context,
            commit: m.commit,
        },
    ))
}

pub(super) fn git_old_file(m: super::GitOldFileRequest) -> WireResult<ClientMessage> {
    Ok(addressed(
        m.server_id,
        m.session_id,
        m.request_id,
        m.workspace_id,
        WorkspaceRequest::GitOldFile {
            path: relative_path(m.path)?,
            against: decode_diff_base(m.against)?,
        },
    ))
}

pub(super) fn git_log(m: super::GitLogRequest) -> WireResult<ClientMessage> {
    bounded(m.from.len(), MAX_LOG_REFS, "log starts")?;
    Ok(addressed(
        m.server_id,
        m.session_id,
        m.request_id,
        m.workspace_id,
        WorkspaceRequest::GitLog {
            from: m.from,
            start: match (m.r#ref, m.all_refs) {
                (Some(name), _) => LogStart::Ref(name),
                (None, true) => LogStart::All,
                (None, false) => LogStart::Head,
            },
            filter: crate::LogFilter {
                text: m.text,
                author: m.author,
                since: m.since,
                until: m.until,
            },
            skip: m.skip,
            limit: m.limit,
            repository: relative_path(m.repository)?,
        },
    ))
}

pub(super) fn git_branches(m: super::GitBranchesRequest) -> WireResult<ClientMessage> {
    Ok(addressed(
        m.server_id,
        m.session_id,
        m.request_id,
        m.workspace_id,
        WorkspaceRequest::GitBranches {
            fetch: m.fetch,
            start: m.start,
        },
    ))
}

pub(super) fn git_commit_branches(m: super::GitCommitBranchesRequest) -> WireResult<ClientMessage> {
    Ok(addressed(
        m.server_id,
        m.session_id,
        m.request_id,
        m.workspace_id,
        WorkspaceRequest::GitCommitBranches {
            commit: m.commit,
            repository: relative_path(m.repository)?,
        },
    ))
}

pub(super) fn git_commit(m: super::GitCommitRequest) -> WireResult<ClientMessage> {
    Ok(addressed(
        m.server_id,
        m.session_id,
        m.request_id,
        m.workspace_id,
        WorkspaceRequest::GitCommit {
            commit: m.commit,
            repository: relative_path(m.repository)?,
        },
    ))
}

/// A request the address alone makes: a setup's status, a removal's preview, Repository
/// Settings.
pub(super) fn query(
    m: super::WorkspaceQuery,
    request: WorkspaceRequest,
) -> WireResult<ClientMessage> {
    Ok(addressed(
        m.server_id,
        m.session_id,
        m.request_id,
        m.workspace_id,
        request,
    ))
}

pub(super) fn save_repository_settings(
    m: super::SaveRepositorySettings,
) -> WireResult<ClientMessage> {
    Ok(addressed(
        m.server_id,
        m.session_id,
        m.request_id,
        m.workspace_id,
        WorkspaceRequest::SaveRepositorySettings {
            setup: m.setup,
            teardown: m.teardown,
            include: m.include,
        },
    ))
}

pub(super) fn save_run_configurations(
    m: super::SaveRunConfigurations,
) -> WireResult<ClientMessage> {
    Ok(addressed(
        m.server_id,
        m.session_id,
        m.request_id,
        m.workspace_id,
        WorkspaceRequest::SaveRunConfigurations {
            configurations: decode_run_configurations(m.configurations)?,
            renamed: decode_renames(m.renamed)?,
        },
    ))
}

/// A request about one path: a directory's listing or a file's content.
pub(super) fn path(
    m: PathRequest,
    request: impl FnOnce(RelativePathBuf) -> WorkspaceRequest,
) -> WireResult<ClientMessage> {
    Ok(addressed(
        m.server_id,
        m.session_id,
        m.request_id,
        m.workspace_id,
        request(relative_path(m.path)?),
    ))
}

pub(super) fn mutate_file(m: FileMutationRequest) -> WireResult<ClientMessage> {
    Ok(addressed(
        m.server_id,
        m.session_id,
        m.request_id,
        m.workspace_id,
        WorkspaceRequest::MutateFile {
            mutation: decode_mutation(member(m.mutation)?)?,
        },
    ))
}
