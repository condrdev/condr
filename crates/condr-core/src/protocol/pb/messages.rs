//! `ClientMessage`, `ServerMessage` and what only they carry.

use super::admin::{
    decode_server_setting, decode_settings, encode_server_setting, encode_settings,
};
use super::agent::{decode_agent, decode_agent_result, encode_agent, encode_agent_result};
use super::files::{
    decode_browsed_directory, decode_mutation, decode_mutation_result, encode_browsed_directory,
    encode_mutation, encode_mutation_result,
};
use super::git::{
    decode_branch_names, decode_branches, decode_diff_base, encode_branch_names, encode_branches,
    encode_diff_base,
};
use super::layout::{decode_layout_rejection, encode_layout_rejection};
use super::repository::{
    decode_renames, decode_repository_settings, decode_run_configurations, encode_renames,
    encode_repository_settings, encode_run_configurations,
};
use super::session::MAX_LOG_REFS;
use super::task::{
    decode_task, decode_task_reply, decode_tasks, encode_task, encode_task_reply, encode_tasks,
};
use super::team::{
    decode_team_log_update, decode_team_reply, encode_team_log_update, encode_team_reply,
};
use super::terminal::{
    decode_image_format, decode_terminal_colors, encode_image_format, encode_terminal_colors,
};
use super::worktree::{decode_removal_preview, encode_removal_preview};
use super::*;
use crate::protocol::{
    BootstrapBatch, BootstrapHeader, BootstrapRecord, ClientMessage, GitBaseChanges, GitHead,
    PaneAgentSnapshot, PaneTerminalFrame, PaneTerminalMetadata, PaneTerminalSnapshot,
    RepositoryGitSnapshot, RuntimeEpoch, ServerId, ServerMessage, SessionEvent, SessionId,
    SessionOverview, TerminalFrameBatch, TerminalFrameChunk, UnknownMessage, WorkspaceGitSnapshot,
};
use crate::session::MAX_SNAPSHOT_PANES;
use crate::{
    CommitDetails, DirectoryListing, FileContent, FileDiff, GitLog, LogStart, OldFile, PaneId,
    SessionSnapshot, TabId, TerminalCommand, TerminalProgress, TerminalProgressState, TerminalView,
    TerminalViewFrame, WorkspaceId,
};

fn encode_epoch(epoch: RuntimeEpoch) -> super::RuntimeEpoch {
    super::RuntimeEpoch {
        value: epoch.0.to_be_bytes().to_vec(),
    }
}

fn decode_epoch(epoch: Option<super::RuntimeEpoch>) -> WireResult<RuntimeEpoch> {
    let bytes: [u8; 16] = required(epoch, "runtime epoch")?
        .value
        .try_into()
        .map_err(|_| malformed("runtime epoch is not 16 bytes"))?;
    Ok(RuntimeEpoch(u128::from_be_bytes(bytes)))
}

fn encode_snapshot(snapshot: &SessionSnapshot) -> Result<Option<super::SessionSnapshot>, String> {
    super::SessionSnapshot::try_from(snapshot).map(Some)
}

fn decode_snapshot(snapshot: Option<super::SessionSnapshot>) -> WireResult<SessionSnapshot> {
    required(snapshot, "Session Snapshot")?.try_into()
}

fn encode_progress(progress: TerminalProgress) -> super::TerminalProgress {
    use super::TerminalProgressState as State;
    super::TerminalProgress {
        state: match progress.state {
            TerminalProgressState::Normal => State::Normal,
            TerminalProgressState::Error => State::Error,
            TerminalProgressState::Indeterminate => State::Indeterminate,
            TerminalProgressState::Paused => State::Paused,
        } as i32,
        percent: progress.percent.map(u32::from),
    }
}

fn decode_progress(progress: super::TerminalProgress) -> WireResult<TerminalProgress> {
    use super::TerminalProgressState as State;
    Ok(TerminalProgress {
        state: match enum_or(progress.state, "progress state", State::Indeterminate)? {
            State::Unspecified => unreachable!("enum_or rejects 0"),
            State::Normal => TerminalProgressState::Normal,
            State::Error => TerminalProgressState::Error,
            State::Indeterminate => TerminalProgressState::Indeterminate,
            State::Paused => TerminalProgressState::Paused,
        },
        percent: progress
            .percent
            .map(|percent| narrow::<u8>(percent, "progress percent").map(|p| p.min(100)))
            .transpose()?,
    })
}

fn encode_metadata(terminals: &[PaneTerminalMetadata]) -> Vec<super::PaneTerminalMetadata> {
    terminals
        .iter()
        .map(|terminal| super::PaneTerminalMetadata {
            pane_id: terminal.pane_id.as_u64(),
            title: terminal.title.clone(),
            exited: terminal.exited,
        })
        .collect()
}

fn decode_metadata(terminals: Vec<super::PaneTerminalMetadata>) -> Vec<PaneTerminalMetadata> {
    terminals
        .into_iter()
        .map(|terminal| PaneTerminalMetadata {
            pane_id: pane(terminal.pane_id),
            title: terminal.title,
            exited: terminal.exited,
        })
        .collect()
}

fn encode_pane_agent(agent: &PaneAgentSnapshot) -> super::PaneAgentSnapshot {
    super::PaneAgentSnapshot {
        pane_id: agent.pane_id.as_u64(),
        agent: encode_agent(&agent.agent),
        unseen: agent.unseen,
    }
}

fn decode_pane_agent(agent: super::PaneAgentSnapshot) -> WireResult<PaneAgentSnapshot> {
    Ok(PaneAgentSnapshot {
        pane_id: pane(agent.pane_id),
        agent: decode_agent(agent.agent)?,
        unseen: agent.unseen,
    })
}

fn encode_git(git: &WorkspaceGitSnapshot) -> super::WorkspaceGitSnapshot {
    // The Root's own repository rides the fields a 0.2 peer reads, the ones under the Root
    // ride `repositories`; without an own one an empty `changes` stands in for that peer.
    let (own, repositories) = match git.root_repository() {
        Some(own) => (Some(own), &git.repositories[1..]),
        None => (None, &git.repositories[..]),
    };
    let encode_base = |base: &GitBaseChanges| super::GitBaseChanges {
        branch: base.branch.clone(),
        changes: Some((&base.changes).into()),
        ahead: base.ahead,
        behind: base.behind,
    };
    let encode_head = |head: &GitHead| super::GitHead {
        commit: head.commit.clone(),
    };
    super::WorkspaceGitSnapshot {
        workspace_id: git.workspace_id.as_u64(),
        branch: own.and_then(|own| own.branch.clone()),
        linked_worktree: own.is_some_and(|own| own.linked_worktree),
        upstream: own.and_then(|own| own.upstream.as_ref().map(Into::into)),
        changes: Some(own.map_or_else(Default::default, |own| (&own.changes).into())),
        base: own.and_then(|own| own.base.as_ref().map(encode_base)),
        head: own.and_then(|own| own.head.as_ref().map(encode_head)),
        repositories: repositories
            .iter()
            .map(|repository| super::RepositoryGit {
                directory: repository.directory.to_string(),
                branch: repository.branch.clone(),
                linked_worktree: repository.linked_worktree,
                upstream: repository.upstream.as_ref().map(Into::into),
                changes: Some((&repository.changes).into()),
                base: repository.base.as_ref().map(encode_base),
                head: repository.head.as_ref().map(encode_head),
            })
            .collect(),
    }
}

fn decode_git(git: super::WorkspaceGitSnapshot) -> WireResult<WorkspaceGitSnapshot> {
    let decode_base = |base: Option<super::GitBaseChanges>| {
        base.map(|base| {
            Ok::<_, WireError>(GitBaseChanges {
                branch: base.branch,
                changes: required(base.changes, "base changes")?.try_into()?,
                ahead: base.ahead,
                behind: base.behind,
            })
        })
        .transpose()
    };
    let decode_head = |head: Option<super::GitHead>| {
        head.map(|head| GitHead {
            commit: head.commit,
        })
    };
    let mut repositories = Vec::new();
    // A Server that sends `repositories` sends `head` exactly when the Root is in one.
    if git.repositories.is_empty() || git.head.is_some() {
        repositories.push(RepositoryGitSnapshot {
            directory: RelativePathBuf::new(),
            branch: git.branch,
            linked_worktree: git.linked_worktree,
            upstream: git.upstream.map(Into::into),
            changes: required(git.changes, "Git changes")?.try_into()?,
            base: decode_base(git.base)?,
            head: decode_head(git.head),
        });
    }
    for repository in git.repositories {
        let directory = relative_path(repository.directory)?;
        if !crate::valid_diff_path(&directory) || directory.components().count() != 1 {
            return Err(malformed(format!(
                "{directory:?} is not a repository directory"
            )));
        }
        repositories.push(RepositoryGitSnapshot {
            directory,
            branch: repository.branch,
            linked_worktree: repository.linked_worktree,
            upstream: repository.upstream.map(Into::into),
            changes: required(repository.changes, "Git changes")?.try_into()?,
            base: decode_base(repository.base)?,
            head: decode_head(repository.head),
        });
    }
    Ok(WorkspaceGitSnapshot {
        workspace_id: workspace(git.workspace_id),
        repositories,
    })
}

fn pane_ids(panes: &[PaneId]) -> Vec<u64> {
    panes.iter().map(|pane| pane.as_u64()).collect()
}

impl TryFrom<&ClientMessage> for super::ClientMessage {
    type Error = String;

    fn try_from(message: &ClientMessage) -> Result<Self, String> {
        use client_message::Message;
        let session = |session_id: &SessionId| SessionRequest {
            session_id: session_id.0,
        };
        let path_request = |server_id: &ServerId,
                            session_id: &SessionId,
                            request_id,
                            workspace_id: &WorkspaceId,
                            path: &RelativePathBuf| {
            PathRequest {
                server_id: server_id.0,
                session_id: session_id.0,
                request_id,
                workspace_id: workspace_id.as_u64(),
                path: path.to_string(),
            }
        };
        let message = match message {
            ClientMessage::SnapshotRequest { session_id } => {
                Message::SnapshotRequest(session(session_id))
            }
            ClientMessage::OverviewRequest { session_id } => {
                Message::OverviewRequest(session(session_id))
            }
            ClientMessage::Subscribe {
                session_id,
                after_sequence,
            } => Message::Subscribe(super::Subscribe {
                session_id: session_id.0,
                after_sequence: *after_sequence,
            }),
            ClientMessage::Ping { server_id, nonce } => Message::Ping(super::Ping {
                server_id: server_id.0,
                nonce: *nonce,
            }),
            ClientMessage::Layout {
                server_id,
                session_id,
                request_id,
                command,
            } => Message::Layout(LayoutRequest {
                server_id: server_id.0,
                session_id: session_id.0,
                request_id: *request_id,
                command: Some(command.try_into()?),
            }),
            ClientMessage::Terminal {
                server_id,
                session_id,
                pane_id,
                command,
            } => Message::Terminal(TerminalRequest {
                server_id: server_id.0,
                session_id: session_id.0,
                pane_id: pane_id.as_u64(),
                command: Some(command.into()),
            }),
            ClientMessage::PasteImage {
                server_id,
                session_id,
                pane_id,
                format,
                bytes,
            } => Message::PasteImage(super::PasteImage {
                server_id: server_id.0,
                session_id: session_id.0,
                pane_id: pane_id.as_u64(),
                format: encode_image_format(*format),
                bytes: bytes.clone(),
            }),
            ClientMessage::ReadPane {
                server_id,
                session_id,
                pane_id,
                lines,
            } => Message::ReadPane(super::ReadPane {
                server_id: server_id.0,
                session_id: session_id.0,
                pane_id: pane_id.as_u64(),
                lines: *lines,
            }),
            ClientMessage::GitDiff {
                server_id,
                session_id,
                request_id,
                workspace_id,
                path,
                against,
                full_context,
                commit,
            } => Message::GitDiff(GitDiffRequest {
                server_id: server_id.0,
                session_id: session_id.0,
                request_id: *request_id,
                workspace_id: workspace_id.as_u64(),
                path: path.to_string(),
                against: encode_diff_base(*against),
                full_context: *full_context,
                commit: commit.clone(),
            }),
            ClientMessage::GitOldFile {
                server_id,
                session_id,
                request_id,
                workspace_id,
                path,
                against,
            } => Message::GitOldFile(super::GitOldFileRequest {
                server_id: server_id.0,
                session_id: session_id.0,
                request_id: *request_id,
                workspace_id: workspace_id.as_u64(),
                path: path.to_string(),
                against: encode_diff_base(*against),
            }),
            ClientMessage::GitLog {
                server_id,
                session_id,
                request_id,
                workspace_id,
                from,
                start,
                filter,
                skip,
                limit,
                repository,
            } => Message::GitLog(super::GitLogRequest {
                server_id: server_id.0,
                session_id: session_id.0,
                request_id: *request_id,
                workspace_id: workspace_id.as_u64(),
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
            ClientMessage::WorktreeSetupStatus {
                server_id,
                session_id,
                request_id,
                workspace_id,
            } => Message::WorktreeSetupStatus(super::WorkspaceQuery {
                server_id: server_id.0,
                session_id: session_id.0,
                request_id: *request_id,
                workspace_id: workspace_id.as_u64(),
            }),
            ClientMessage::WorktreeRemoval {
                server_id,
                session_id,
                request_id,
                workspace_id,
            } => Message::WorktreeRemoval(super::WorkspaceQuery {
                server_id: server_id.0,
                session_id: session_id.0,
                request_id: *request_id,
                workspace_id: workspace_id.as_u64(),
            }),
            ClientMessage::RepositorySettings {
                server_id,
                session_id,
                request_id,
                workspace_id,
            } => Message::RepositorySettings(super::WorkspaceQuery {
                server_id: server_id.0,
                session_id: session_id.0,
                request_id: *request_id,
                workspace_id: workspace_id.as_u64(),
            }),
            ClientMessage::SaveRepositorySettings {
                server_id,
                session_id,
                request_id,
                workspace_id,
                setup,
                teardown,
                include,
            } => Message::SaveRepositorySettings(super::SaveRepositorySettings {
                server_id: server_id.0,
                session_id: session_id.0,
                request_id: *request_id,
                workspace_id: workspace_id.as_u64(),
                setup: setup.clone(),
                teardown: teardown.clone(),
                include: include.clone(),
            }),
            ClientMessage::SaveRunConfigurations {
                server_id,
                session_id,
                request_id,
                workspace_id,
                configurations,
                renamed,
            } => Message::SaveRunConfigurations(super::SaveRunConfigurations {
                server_id: server_id.0,
                session_id: session_id.0,
                request_id: *request_id,
                workspace_id: workspace_id.as_u64(),
                configurations: encode_run_configurations(configurations),
                renamed: encode_renames(renamed),
            }),
            ClientMessage::GitBranches {
                server_id,
                session_id,
                request_id,
                workspace_id,
                fetch,
                start,
            } => Message::GitBranches(super::GitBranchesRequest {
                server_id: server_id.0,
                session_id: session_id.0,
                request_id: *request_id,
                workspace_id: workspace_id.as_u64(),
                fetch: *fetch,
                start: start.clone(),
            }),
            ClientMessage::GitCommitBranches {
                server_id,
                session_id,
                request_id,
                workspace_id,
                commit,
                repository,
            } => Message::GitCommitBranches(super::GitCommitBranchesRequest {
                server_id: server_id.0,
                session_id: session_id.0,
                request_id: *request_id,
                workspace_id: workspace_id.as_u64(),
                commit: commit.clone(),
                repository: repository.to_string(),
            }),
            ClientMessage::GitCommit {
                server_id,
                session_id,
                request_id,
                workspace_id,
                commit,
                repository,
            } => Message::GitCommit(super::GitCommitRequest {
                server_id: server_id.0,
                session_id: session_id.0,
                request_id: *request_id,
                workspace_id: workspace_id.as_u64(),
                commit: commit.clone(),
                repository: repository.to_string(),
            }),
            ClientMessage::ListDirectory {
                server_id,
                session_id,
                request_id,
                workspace_id,
                path,
            } => Message::ListDirectory(path_request(
                server_id,
                session_id,
                *request_id,
                workspace_id,
                path,
            )),
            ClientMessage::ReadFile {
                server_id,
                session_id,
                request_id,
                workspace_id,
                path,
            } => Message::ReadFile(path_request(
                server_id,
                session_id,
                *request_id,
                workspace_id,
                path,
            )),
            ClientMessage::MutateFile {
                server_id,
                session_id,
                request_id,
                workspace_id,
                mutation,
            } => Message::MutateFile(FileMutationRequest {
                server_id: server_id.0,
                session_id: session_id.0,
                request_id: *request_id,
                workspace_id: workspace_id.as_u64(),
                mutation: Some(encode_mutation(mutation)),
            }),
            ClientMessage::RefreshWorkspace {
                server_id,
                session_id,
                workspace_id,
            } => Message::RefreshWorkspace(super::RefreshWorkspace {
                server_id: server_id.0,
                session_id: session_id.0,
                workspace_id: workspace_id.as_u64(),
            }),
            ClientMessage::BrowseDirectory { request_id, path } => {
                Message::BrowseDirectory(super::BrowseDirectory {
                    request_id: *request_id,
                    path: path_text(path)?,
                })
            }
            ClientMessage::Agent {
                server_id,
                session_id,
                command,
            } => Message::Agent(AgentRequest {
                server_id: server_id.0,
                session_id: session_id.0,
                command: Some(command.into()),
            }),
            ClientMessage::SetServerSettings { server_id, setting } => {
                Message::SetServerSettings(super::SetServerSettings {
                    server_id: server_id.0,
                    setting: Some(encode_server_setting(setting)),
                })
            }
            ClientMessage::StopServer { server_id } => Message::StopServer(ServerRequest {
                server_id: server_id.0,
            }),
            ClientMessage::ServerAdmin { server_id, command } => {
                Message::ServerAdmin(ServerAdminRequest {
                    server_id: server_id.0,
                    command: Some(command.into()),
                })
            }
            ClientMessage::Detach => Message::Detach(Empty {}),
            ClientMessage::WatchTerminals { panes } => {
                Message::WatchTerminals(super::WatchTerminals {
                    panes: panes.iter().map(|pane| pane.as_u64()).collect(),
                })
            }
            ClientMessage::TerminalColors(colors) => {
                Message::TerminalColors(encode_terminal_colors(colors))
            }
            ClientMessage::Task {
                server_id,
                request_id,
                command,
            } => Message::Task(TaskRequest {
                server_id: server_id.0,
                request_id: *request_id,
                command: Some(command.try_into()?),
            }),
            ClientMessage::Team {
                server_id,
                request_id,
                command,
            } => Message::Team(TeamRequest {
                server_id: server_id.0,
                request_id: *request_id,
                command: Some(command.try_into()?),
            }),
            ClientMessage::WatchTeamLog { workspaces } => {
                Message::WatchTeamLog(super::WatchTeamLog {
                    workspaces: workspaces.iter().map(|id| id.as_u64()).collect(),
                })
            }
            ClientMessage::Unknown => return Err("an unknown message cannot be sent".into()),
        };
        Ok(Self {
            message: Some(message),
        })
    }
}

impl TryFrom<super::ClientMessage> for ClientMessage {
    type Error = WireError;

    /// An unknown value anywhere inside becomes [`ClientMessage::Unknown`], which the
    /// Server answers without closing the connection; only malformed input is an error.
    fn try_from(message: super::ClientMessage) -> WireResult<Self> {
        match decode_client_message(message) {
            Err(WireError::Unknown) => Ok(Self::Unknown),
            other => other,
        }
    }
}

fn decode_client_message(message: super::ClientMessage) -> WireResult<ClientMessage> {
    {
        use client_message::Message;
        let session = |request: SessionRequest| SessionId(request.session_id);
        Ok(match member(message.message)? {
            Message::SnapshotRequest(request) => ClientMessage::SnapshotRequest {
                session_id: session(request),
            },
            Message::OverviewRequest(request) => ClientMessage::OverviewRequest {
                session_id: session(request),
            },
            Message::Subscribe(subscribe) => ClientMessage::Subscribe {
                session_id: SessionId(subscribe.session_id),
                after_sequence: subscribe.after_sequence,
            },
            Message::Ping(ping) => ClientMessage::Ping {
                server_id: ServerId(ping.server_id),
                nonce: ping.nonce,
            },
            Message::Layout(layout) => ClientMessage::Layout {
                server_id: ServerId(layout.server_id),
                session_id: SessionId(layout.session_id),
                request_id: layout.request_id,
                command: required(layout.command, "layout command")?.try_into()?,
            },
            Message::Terminal(terminal) => ClientMessage::Terminal {
                server_id: ServerId(terminal.server_id),
                session_id: SessionId(terminal.session_id),
                pane_id: pane(terminal.pane_id),
                command: TerminalCommand::try_from(required(
                    terminal.command,
                    "terminal command",
                )?)?,
            },
            Message::PasteImage(image) => ClientMessage::PasteImage {
                server_id: ServerId(image.server_id),
                session_id: SessionId(image.session_id),
                pane_id: pane(image.pane_id),
                format: decode_image_format(image.format)?,
                bytes: image.bytes,
            },
            Message::ReadPane(read) => ClientMessage::ReadPane {
                server_id: ServerId(read.server_id),
                session_id: SessionId(read.session_id),
                pane_id: pane(read.pane_id),
                lines: read.lines,
            },
            Message::GitDiff(diff) => ClientMessage::GitDiff {
                server_id: ServerId(diff.server_id),
                session_id: SessionId(diff.session_id),
                request_id: diff.request_id,
                workspace_id: workspace(diff.workspace_id),
                path: relative_path(diff.path)?,
                against: decode_diff_base(diff.against)?,
                full_context: diff.full_context,
                commit: diff.commit,
            },
            Message::GitOldFile(request) => ClientMessage::GitOldFile {
                server_id: ServerId(request.server_id),
                session_id: SessionId(request.session_id),
                request_id: request.request_id,
                workspace_id: workspace(request.workspace_id),
                path: relative_path(request.path)?,
                against: decode_diff_base(request.against)?,
            },
            Message::GitLog(request) => {
                bounded(request.from.len(), MAX_LOG_REFS, "log starts")?;
                ClientMessage::GitLog {
                    server_id: ServerId(request.server_id),
                    session_id: SessionId(request.session_id),
                    request_id: request.request_id,
                    workspace_id: workspace(request.workspace_id),
                    from: request.from,
                    start: match (request.r#ref, request.all_refs) {
                        (Some(name), _) => LogStart::Ref(name),
                        (None, true) => LogStart::All,
                        (None, false) => LogStart::Head,
                    },
                    filter: crate::LogFilter {
                        text: request.text,
                        author: request.author,
                        since: request.since,
                        until: request.until,
                    },
                    skip: request.skip,
                    limit: request.limit,
                    repository: relative_path(request.repository)?,
                }
            }
            Message::WorktreeSetupStatus(query) => ClientMessage::WorktreeSetupStatus {
                server_id: ServerId(query.server_id),
                session_id: SessionId(query.session_id),
                request_id: query.request_id,
                workspace_id: workspace(query.workspace_id),
            },
            Message::WorktreeRemoval(query) => ClientMessage::WorktreeRemoval {
                server_id: ServerId(query.server_id),
                session_id: SessionId(query.session_id),
                request_id: query.request_id,
                workspace_id: workspace(query.workspace_id),
            },
            Message::RepositorySettings(query) => ClientMessage::RepositorySettings {
                server_id: ServerId(query.server_id),
                session_id: SessionId(query.session_id),
                request_id: query.request_id,
                workspace_id: workspace(query.workspace_id),
            },
            Message::SaveRepositorySettings(save) => ClientMessage::SaveRepositorySettings {
                server_id: ServerId(save.server_id),
                session_id: SessionId(save.session_id),
                request_id: save.request_id,
                workspace_id: workspace(save.workspace_id),
                setup: save.setup,
                teardown: save.teardown,
                include: save.include,
            },
            Message::SaveRunConfigurations(save) => ClientMessage::SaveRunConfigurations {
                server_id: ServerId(save.server_id),
                session_id: SessionId(save.session_id),
                request_id: save.request_id,
                workspace_id: workspace(save.workspace_id),
                configurations: decode_run_configurations(save.configurations)?,
                renamed: decode_renames(save.renamed)?,
            },
            Message::GitBranches(request) => ClientMessage::GitBranches {
                server_id: ServerId(request.server_id),
                session_id: SessionId(request.session_id),
                request_id: request.request_id,
                workspace_id: workspace(request.workspace_id),
                fetch: request.fetch,
                start: request.start,
            },
            Message::GitCommitBranches(request) => ClientMessage::GitCommitBranches {
                server_id: ServerId(request.server_id),
                session_id: SessionId(request.session_id),
                request_id: request.request_id,
                workspace_id: workspace(request.workspace_id),
                commit: request.commit,
                repository: relative_path(request.repository)?,
            },
            Message::GitCommit(request) => ClientMessage::GitCommit {
                server_id: ServerId(request.server_id),
                session_id: SessionId(request.session_id),
                request_id: request.request_id,
                workspace_id: workspace(request.workspace_id),
                commit: request.commit,
                repository: relative_path(request.repository)?,
            },
            Message::ListDirectory(request) => ClientMessage::ListDirectory {
                server_id: ServerId(request.server_id),
                session_id: SessionId(request.session_id),
                request_id: request.request_id,
                workspace_id: workspace(request.workspace_id),
                path: relative_path(request.path)?,
            },
            Message::ReadFile(request) => ClientMessage::ReadFile {
                server_id: ServerId(request.server_id),
                session_id: SessionId(request.session_id),
                request_id: request.request_id,
                workspace_id: workspace(request.workspace_id),
                path: relative_path(request.path)?,
            },
            Message::MutateFile(request) => ClientMessage::MutateFile {
                server_id: ServerId(request.server_id),
                session_id: SessionId(request.session_id),
                request_id: request.request_id,
                workspace_id: workspace(request.workspace_id),
                mutation: decode_mutation(member(request.mutation)?)?,
            },
            Message::RefreshWorkspace(refresh) => ClientMessage::RefreshWorkspace {
                server_id: ServerId(refresh.server_id),
                session_id: SessionId(refresh.session_id),
                workspace_id: workspace(refresh.workspace_id),
            },
            Message::BrowseDirectory(request) => ClientMessage::BrowseDirectory {
                request_id: request.request_id,
                path: PathBuf::from(request.path),
            },
            Message::Agent(agent) => ClientMessage::Agent {
                server_id: ServerId(agent.server_id),
                session_id: SessionId(agent.session_id),
                command: required(agent.command, "agent command")?.try_into()?,
            },
            Message::SetServerSettings(settings) => ClientMessage::SetServerSettings {
                server_id: ServerId(settings.server_id),
                setting: decode_server_setting(member(settings.setting)?)?,
            },
            Message::StopServer(request) => ClientMessage::StopServer {
                server_id: ServerId(request.server_id),
            },
            Message::ServerAdmin(admin) => ClientMessage::ServerAdmin {
                server_id: ServerId(admin.server_id),
                command: required(admin.command, "admin command")?.try_into()?,
            },
            Message::Detach(_) => ClientMessage::Detach,
            Message::Task(request) => ClientMessage::Task {
                server_id: ServerId(request.server_id),
                request_id: request.request_id,
                command: required(request.command, "task command")?.try_into()?,
            },
            Message::Team(request) => ClientMessage::Team {
                server_id: ServerId(request.server_id),
                request_id: request.request_id,
                command: required(request.command, "team command")?.try_into()?,
            },
            Message::WatchTeamLog(watch) => {
                bounded(
                    watch.workspaces.len(),
                    MAX_SNAPSHOT_PANES,
                    "watched Workspaces",
                )?;
                ClientMessage::WatchTeamLog {
                    workspaces: watch
                        .workspaces
                        .into_iter()
                        .map(WorkspaceId::from_u64)
                        .collect(),
                }
            }
            Message::WatchTerminals(watch) => {
                bounded(watch.panes.len(), MAX_SNAPSHOT_PANES, "watched Panes")?;
                ClientMessage::WatchTerminals {
                    panes: watch.panes.into_iter().map(pane).collect(),
                }
            }
            Message::TerminalColors(colors) => {
                ClientMessage::TerminalColors(decode_terminal_colors(colors)?)
            }
        })
    }
}

impl TryFrom<&BootstrapHeader> for super::BootstrapHeader {
    type Error = String;

    fn try_from(header: &BootstrapHeader) -> Result<Self, String> {
        Ok(Self {
            server_id: header.server_id.0,
            runtime_epoch: Some(encode_epoch(header.runtime_epoch)),
            session_id: header.session_id.0,
            sequence: header.sequence,
            snapshot: encode_snapshot(&header.snapshot)?,
            settings: Some(encode_settings(&header.settings)),
            batch_count: header.batch_count,
        })
    }
}

impl TryFrom<super::BootstrapHeader> for BootstrapHeader {
    type Error = WireError;

    fn try_from(header: super::BootstrapHeader) -> WireResult<Self> {
        Ok(Self {
            server_id: ServerId(header.server_id),
            runtime_epoch: decode_epoch(header.runtime_epoch)?,
            session_id: SessionId(header.session_id),
            sequence: header.sequence,
            snapshot: decode_snapshot(header.snapshot)?,
            settings: decode_settings(required(header.settings, "Server settings")?)?,
            batch_count: header.batch_count,
        })
    }
}

impl TryFrom<&SessionOverview> for super::SessionOverview {
    type Error = String;

    fn try_from(overview: &SessionOverview) -> Result<Self, String> {
        Ok(Self {
            server_id: overview.server_id.0,
            runtime_epoch: Some(encode_epoch(overview.runtime_epoch)),
            session_id: overview.session_id.0,
            sequence: overview.sequence,
            snapshot: encode_snapshot(&overview.snapshot)?,
            terminals: encode_metadata(&overview.terminals),
            agents: overview.agents.iter().map(encode_pane_agent).collect(),
            zoomed_panes: pane_ids(&overview.zoomed_panes),
        })
    }
}

impl TryFrom<super::SessionOverview> for SessionOverview {
    type Error = WireError;

    fn try_from(overview: super::SessionOverview) -> WireResult<Self> {
        Ok(Self {
            server_id: ServerId(overview.server_id),
            runtime_epoch: decode_epoch(overview.runtime_epoch)?,
            session_id: SessionId(overview.session_id),
            sequence: overview.sequence,
            snapshot: decode_snapshot(overview.snapshot)?,
            terminals: decode_metadata(overview.terminals),
            agents: overview
                .agents
                .into_iter()
                .map(decode_pane_agent)
                .collect::<WireResult<_>>()?,
            zoomed_panes: overview.zoomed_panes.into_iter().map(pane).collect(),
        })
    }
}

impl TryFrom<&BootstrapRecord> for super::BootstrapRecord {
    type Error = String;

    fn try_from(record: &BootstrapRecord) -> Result<Self, String> {
        use bootstrap_record::Record;
        Ok(Self {
            record: Some(match record {
                BootstrapRecord::Terminal(terminal) => {
                    Record::Terminal(super::PaneTerminalSnapshot {
                        pane_id: terminal.pane_id.as_u64(),
                        view: terminal.view.as_ref().map(Into::into),
                        exited: terminal.exited,
                        title: terminal.title.clone(),
                        attention: terminal.attention,
                        progress: terminal.progress.map(encode_progress),
                        command_running: terminal.command_running,
                    })
                }
                BootstrapRecord::Agent(agent) => Record::Agent(encode_pane_agent(agent)),
                BootstrapRecord::WorkspaceGit(git) => Record::WorkspaceGit(encode_git(git)),
                BootstrapRecord::ZoomedPane(pane) => Record::ZoomedPane(pane.as_u64()),
                BootstrapRecord::Tasks(tasks) => Record::Tasks(encode_tasks(tasks)?),
            }),
        })
    }
}

/// `None` is a record kind this build does not know, which the Bootstrap skips.
pub(crate) fn decode_bootstrap_record(
    record: super::BootstrapRecord,
) -> WireResult<Option<BootstrapRecord>> {
    use bootstrap_record::Record;
    let Some(record) = record.record else {
        return Ok(None);
    };
    Ok(Some(match record {
        Record::Terminal(terminal) => BootstrapRecord::Terminal(PaneTerminalSnapshot {
            pane_id: pane(terminal.pane_id),
            view: terminal.view.map(TerminalView::try_from).transpose()?,
            exited: terminal.exited,
            title: terminal.title,
            attention: terminal.attention,
            progress: terminal.progress.map(decode_progress).transpose()?,
            command_running: terminal.command_running,
        }),
        Record::Agent(agent) => BootstrapRecord::Agent(decode_pane_agent(agent)?),
        Record::WorkspaceGit(git) => BootstrapRecord::WorkspaceGit(decode_git(git)?),
        Record::ZoomedPane(id) => BootstrapRecord::ZoomedPane(pane(id)),
        Record::Tasks(tasks) => BootstrapRecord::Tasks(decode_tasks(tasks)?),
    }))
}

impl From<&PaneTerminalFrame> for super::PaneTerminalFrame {
    fn from(frame: &PaneTerminalFrame) -> Self {
        Self {
            pane_id: frame.pane_id.as_u64(),
            frame: Some((&frame.frame).into()),
        }
    }
}

impl TryFrom<super::PaneTerminalFrame> for PaneTerminalFrame {
    type Error = WireError;

    fn try_from(frame: super::PaneTerminalFrame) -> WireResult<Self> {
        Ok(Self {
            pane_id: pane(frame.pane_id),
            frame: TerminalViewFrame::try_from(required(frame.frame, "terminal frame")?)?,
        })
    }
}

impl TryFrom<&SessionEvent> for super::SessionEvent {
    type Error = String;

    fn try_from(event: &SessionEvent) -> Result<Self, String> {
        use session_event::Event;
        let event = match event {
            SessionEvent::LayoutChanged {
                snapshot,
                zoomed_panes,
            } => Event::LayoutChanged(super::LayoutChanged {
                snapshot: encode_snapshot(snapshot)?,
                zoomed_panes: pane_ids(zoomed_panes),
            }),
            SessionEvent::TerminalExited { pane_id } => Event::TerminalExited(PaneTarget {
                pane_id: pane_id.as_u64(),
            }),
            SessionEvent::AgentChanged { pane_id, agent } => {
                Event::AgentChanged(super::AgentChanged {
                    pane_id: pane_id.as_u64(),
                    agent: agent.as_ref().map(Into::into),
                })
            }
            SessionEvent::WorkspaceGitChanged { workspace_id, git } => {
                Event::WorkspaceGitChanged(super::WorkspaceGitChanged {
                    workspace_id: workspace_id.as_u64(),
                    git: git.as_ref().map(encode_git),
                })
            }
            SessionEvent::WorkspaceFilesChanged { workspace_id } => {
                Event::WorkspaceFilesChanged(WorkspaceTarget {
                    workspace_id: workspace_id.as_u64(),
                })
            }
            SessionEvent::TerminalTitleChanged { pane_id, title } => {
                Event::TerminalTitleChanged(super::TerminalTitleChanged {
                    pane_id: pane_id.as_u64(),
                    title: title.clone(),
                })
            }
            SessionEvent::TerminalProgressChanged { pane_id, progress } => {
                Event::TerminalProgressChanged(super::TerminalProgressChanged {
                    pane_id: pane_id.as_u64(),
                    progress: progress.map(encode_progress),
                })
            }
            SessionEvent::TerminalNotification {
                pane_id,
                title,
                body,
            } => Event::TerminalNotification(super::TerminalNotification {
                pane_id: pane_id.as_u64(),
                title: title.clone(),
                body: body.clone(),
            }),
            SessionEvent::CommandFinished {
                pane_id,
                exit_code,
                duration_secs,
            } => Event::CommandFinished(super::CommandFinished {
                pane_id: pane_id.as_u64(),
                exit_code: *exit_code,
                duration_secs: *duration_secs,
            }),
            SessionEvent::CommandRunningChanged { pane_id, running } => {
                Event::CommandRunningChanged(super::CommandRunningChanged {
                    pane_id: pane_id.as_u64(),
                    running: *running,
                })
            }
            SessionEvent::TerminalAttentionChanged { pane_id, attention } => {
                Event::TerminalAttentionChanged(super::TerminalAttentionChanged {
                    pane_id: pane_id.as_u64(),
                    attention: *attention,
                })
            }
            SessionEvent::AgentUnseenChanged { pane_id, unseen } => {
                Event::AgentUnseenChanged(super::AgentUnseenChanged {
                    pane_id: pane_id.as_u64(),
                    unseen: *unseen,
                })
            }
            SessionEvent::ServerSettingsChanged { settings } => {
                Event::ServerSettingsChanged(encode_settings(settings))
            }
            SessionEvent::Activated {
                workspace_id,
                tab_id,
            } => Event::Activated(super::Activated {
                workspace_id: workspace_id.as_u64(),
                tab_id: tab_id.map(TabId::as_u64),
            }),
            SessionEvent::TaskChanged(task) => Event::TaskChanged(encode_task(task)?),
            SessionEvent::TaskRemoved { task } => Event::TaskRemoved(task::task_id_bytes(task)),
            SessionEvent::Omitted => Event::Omitted(Empty {}),
        };
        Ok(Self { event: Some(event) })
    }
}

impl TryFrom<super::SessionEvent> for SessionEvent {
    type Error = WireError;

    fn try_from(event: super::SessionEvent) -> WireResult<Self> {
        use session_event::Event;
        Ok(match member(event.event)? {
            Event::LayoutChanged(changed) => Self::LayoutChanged {
                snapshot: decode_snapshot(changed.snapshot)?,
                zoomed_panes: changed.zoomed_panes.into_iter().map(pane).collect(),
            },
            Event::TerminalExited(target) => Self::TerminalExited {
                pane_id: pane(target.pane_id),
            },
            Event::AgentChanged(changed) => Self::AgentChanged {
                pane_id: pane(changed.pane_id),
                agent: changed.agent.map(TryInto::try_into).transpose()?,
            },
            Event::WorkspaceGitChanged(changed) => Self::WorkspaceGitChanged {
                workspace_id: workspace(changed.workspace_id),
                git: changed.git.map(decode_git).transpose()?,
            },
            Event::WorkspaceFilesChanged(target) => Self::WorkspaceFilesChanged {
                workspace_id: workspace(target.workspace_id),
            },
            Event::TerminalTitleChanged(changed) => Self::TerminalTitleChanged {
                pane_id: pane(changed.pane_id),
                title: changed.title,
            },
            Event::TerminalProgressChanged(changed) => Self::TerminalProgressChanged {
                pane_id: pane(changed.pane_id),
                progress: changed.progress.map(decode_progress).transpose()?,
            },
            Event::TerminalNotification(notification) => Self::TerminalNotification {
                pane_id: pane(notification.pane_id),
                title: notification.title,
                body: notification.body,
            },
            Event::CommandFinished(finished) => Self::CommandFinished {
                pane_id: pane(finished.pane_id),
                exit_code: finished.exit_code,
                duration_secs: finished.duration_secs,
            },
            Event::TerminalAttentionChanged(changed) => Self::TerminalAttentionChanged {
                pane_id: pane(changed.pane_id),
                attention: changed.attention,
            },
            Event::CommandRunningChanged(changed) => Self::CommandRunningChanged {
                pane_id: pane(changed.pane_id),
                running: changed.running,
            },
            Event::AgentUnseenChanged(changed) => Self::AgentUnseenChanged {
                pane_id: pane(changed.pane_id),
                unseen: changed.unseen,
            },
            Event::ServerSettingsChanged(settings) => Self::ServerSettingsChanged {
                settings: decode_settings(settings)?,
            },
            Event::Activated(activated) => Self::Activated {
                workspace_id: workspace(activated.workspace_id),
                tab_id: activated.tab_id.map(tab),
            },
            Event::TaskChanged(task) => Self::TaskChanged(decode_task(task)?),
            Event::TaskRemoved(id) => Self::TaskRemoved {
                task: task::decode_task_id(id)?,
            },
            Event::Omitted(_) => Self::Omitted,
        })
    }
}

impl TryFrom<&ServerMessage> for super::ServerMessage {
    type Error = String;

    fn try_from(message: &ServerMessage) -> Result<Self, String> {
        use server_message::Message;
        let reason =
            |server_id: &ServerId, session_id: &SessionId, reason: &String| SessionReason {
                server_id: server_id.0,
                session_id: session_id.0,
                reason: reason.clone(),
            };
        let message = match message {
            ServerMessage::Bootstrap(header) => Message::Bootstrap(header.try_into()?),
            ServerMessage::Overview(overview) => Message::Overview(overview.try_into()?),
            ServerMessage::OverviewTerminals {
                server_id,
                session_id,
                terminals,
            } => Message::OverviewTerminals(super::OverviewTerminals {
                server_id: server_id.0,
                session_id: session_id.0,
                terminals: encode_metadata(terminals),
            }),
            ServerMessage::BootstrapBatch(batch) => {
                Message::BootstrapBatch(super::BootstrapBatch {
                    server_id: batch.server_id.0,
                    session_id: batch.session_id.0,
                    batch_index: batch.batch_index,
                    record_index: batch.record_index,
                    chunk_index: batch.chunk_index,
                    chunk_count: batch.chunk_count,
                    payload: batch.payload.clone(),
                })
            }
            ServerMessage::Subscribed {
                server_id,
                session_id,
                sequence,
            } => Message::Subscribed(SessionSequence {
                server_id: server_id.0,
                session_id: session_id.0,
                sequence: *sequence,
            }),
            ServerMessage::SnapshotRejected {
                server_id,
                session_id,
                reason: text,
            } => Message::SnapshotRejected(reason(server_id, session_id, text)),
            ServerMessage::SubscriptionRejected {
                server_id,
                session_id,
                reason: text,
            } => Message::SubscriptionRejected(reason(server_id, session_id, text)),
            ServerMessage::Event {
                server_id,
                session_id,
                sequence,
                event,
            } => Message::Event(SessionEventMessage {
                server_id: server_id.0,
                session_id: session_id.0,
                sequence: *sequence,
                event: Some(event.try_into()?),
            }),
            ServerMessage::TerminalFrame(batch) => {
                Message::TerminalFrame(super::TerminalFrameBatch {
                    server_id: batch.server_id.0,
                    session_id: batch.session_id.0,
                    panes: batch.panes.iter().map(Into::into).collect(),
                })
            }
            ServerMessage::TerminalFrameChunk(chunk) => {
                Message::TerminalFrameChunk(super::TerminalFrameChunk {
                    server_id: chunk.server_id.0,
                    session_id: chunk.session_id.0,
                    pane_id: chunk.pane_id.as_u64(),
                    revision: chunk.revision,
                    chunk_index: chunk.chunk_index,
                    chunk_count: chunk.chunk_count,
                    payload: chunk.payload.clone(),
                })
            }
            ServerMessage::Pong {
                server_id,
                nonce,
                sequence,
            } => Message::Pong(super::Pong {
                server_id: server_id.0,
                nonce: *nonce,
                sequence: *sequence,
            }),
            ServerMessage::LayoutRejected {
                server_id,
                session_id,
                request_id,
                reason,
                kind,
            } => Message::LayoutRejected(super::LayoutRejected {
                server_id: server_id.0,
                session_id: session_id.0,
                request_id: *request_id,
                reason: reason.clone(),
                kind: encode_layout_rejection(*kind),
            }),
            ServerMessage::LayoutApplied {
                server_id,
                session_id,
                request_id,
                sequence,
                result,
            } => Message::LayoutApplied(super::LayoutApplied {
                server_id: server_id.0,
                session_id: session_id.0,
                request_id: *request_id,
                sequence: *sequence,
                result: Some(result.into()),
            }),
            ServerMessage::TerminalCopied { pane_id, text } => {
                Message::TerminalCopied(super::TerminalCopied {
                    pane_id: pane_id.as_u64(),
                    text: text.clone(),
                })
            }
            ServerMessage::PaneText { pane_id, text } => Message::PaneText(super::PaneText {
                pane_id: pane_id.as_u64(),
                text: text.clone(),
            }),
            ServerMessage::GitDiff {
                request_id,
                workspace_id,
                path,
                result,
            } => Message::GitDiff(GitDiffReply {
                request_id: *request_id,
                workspace_id: workspace_id.as_u64(),
                path: path.to_string(),
                result: Some(match result {
                    Ok(diff) => git_diff_reply::Result::Ok(diff.into()),
                    Err(error) => git_diff_reply::Result::Err(error.clone()),
                }),
            }),
            ServerMessage::GitOldFile {
                request_id,
                workspace_id,
                path,
                result,
            } => Message::GitOldFile(super::GitOldFileReply {
                request_id: *request_id,
                workspace_id: workspace_id.as_u64(),
                path: path.to_string(),
                result: Some(match result {
                    Ok(OldFile::Text(text)) => git_old_file_reply::Result::Text(text.clone()),
                    Ok(OldFile::Added) => git_old_file_reply::Result::Added(super::Empty {}),
                    Ok(OldFile::None) => git_old_file_reply::Result::None(super::Empty {}),
                    Err(error) => git_old_file_reply::Result::Err(error.clone()),
                }),
            }),
            ServerMessage::GitLog {
                request_id,
                workspace_id,
                result,
            } => Message::GitLog(super::GitLogReply {
                request_id: *request_id,
                workspace_id: workspace_id.as_u64(),
                result: Some(match result {
                    Ok(log) => git_log_reply::Result::Ok(log.into()),
                    Err(error) => git_log_reply::Result::Err(error.clone()),
                }),
            }),
            ServerMessage::GitCommit {
                request_id,
                workspace_id,
                commit,
                result,
            } => Message::GitCommit(super::GitCommitReply {
                request_id: *request_id,
                workspace_id: workspace_id.as_u64(),
                commit: commit.clone(),
                result: Some(match result {
                    Ok(details) => git_commit_reply::Result::Ok(details.into()),
                    Err(error) => git_commit_reply::Result::Err(error.clone()),
                }),
            }),
            ServerMessage::WorktreeReady {
                workspace_id,
                copy_failures,
            } => Message::WorktreeReady(super::WorktreeReady {
                workspace_id: workspace_id.as_u64(),
                copy_failures: copy_failures.clone(),
            }),
            ServerMessage::WorktreeSetupStatus {
                request_id,
                workspace_id,
                status,
            } => Message::WorktreeSetupStatus(super::WorktreeSetupStatus {
                request_id: *request_id,
                workspace_id: workspace_id.as_u64(),
                status: status.clone(),
            }),
            ServerMessage::Notice { message } => Message::Notice(message.clone()),
            ServerMessage::WorktreeRemoval {
                request_id,
                workspace_id,
                result,
            } => Message::WorktreeRemoval(super::WorktreeRemovalReply {
                request_id: *request_id,
                workspace_id: workspace_id.as_u64(),
                result: Some(match result {
                    Ok(preview) => {
                        worktree_removal_reply::Result::Ok(encode_removal_preview(preview)?)
                    }
                    Err(error) => worktree_removal_reply::Result::Err(error.clone()),
                }),
            }),
            ServerMessage::RepositorySettings {
                request_id,
                workspace_id,
                result,
            } => Message::RepositorySettings(super::RepositorySettingsReply {
                request_id: *request_id,
                workspace_id: workspace_id.as_u64(),
                result: Some(match result {
                    Ok(settings) => {
                        repository_settings_reply::Result::Ok(encode_repository_settings(settings)?)
                    }
                    Err(error) => repository_settings_reply::Result::Err(error.clone()),
                }),
            }),
            ServerMessage::GitBranches {
                request_id,
                workspace_id,
                result,
            } => Message::GitBranches(super::GitBranchesReply {
                request_id: *request_id,
                workspace_id: workspace_id.as_u64(),
                result: Some(match result {
                    Ok(branches) => git_branches_reply::Result::Ok(encode_branches(branches)?),
                    Err(error) => git_branches_reply::Result::Err(error.clone()),
                }),
            }),
            ServerMessage::GitCommitBranches {
                request_id,
                workspace_id,
                commit,
                result,
            } => Message::GitCommitBranches(super::GitCommitBranchesReply {
                request_id: *request_id,
                workspace_id: workspace_id.as_u64(),
                commit: commit.clone(),
                result: Some(match result {
                    Ok(names) => git_commit_branches_reply::Result::Ok(encode_branch_names(names)),
                    Err(error) => git_commit_branches_reply::Result::Err(error.clone()),
                }),
            }),
            ServerMessage::Directory {
                request_id,
                workspace_id,
                path,
                result,
            } => Message::Directory(DirectoryReply {
                request_id: *request_id,
                workspace_id: workspace_id.as_u64(),
                path: path.to_string(),
                result: Some(match result {
                    Ok(listing) => directory_reply::Result::Ok(listing.into()),
                    Err(error) => directory_reply::Result::Err(error.clone()),
                }),
            }),
            ServerMessage::FileContent {
                request_id,
                workspace_id,
                path,
                result,
            } => Message::FileContent(FileContentReply {
                request_id: *request_id,
                workspace_id: workspace_id.as_u64(),
                path: path.to_string(),
                result: Some(match result {
                    Ok(content) => file_content_reply::Result::Ok(content.into()),
                    Err(error) => file_content_reply::Result::Err(error.clone()),
                }),
            }),
            ServerMessage::FileMutated {
                request_id,
                workspace_id,
                result,
            } => Message::FileMutated(FileMutationReply {
                request_id: *request_id,
                workspace_id: workspace_id.as_u64(),
                result: Some(encode_mutation_result(result)),
            }),
            ServerMessage::BrowsedDirectory { request_id, result } => {
                Message::BrowsedDirectory(BrowsedDirectoryReply {
                    request_id: *request_id,
                    result: Some(match result {
                        Ok(browsed) => {
                            browsed_directory_reply::Result::Ok(encode_browsed_directory(browsed)?)
                        }
                        Err(error) => browsed_directory_reply::Result::Err(error.clone()),
                    }),
                })
            }
            ServerMessage::AgentResult { result } => {
                Message::AgentResult(encode_agent_result(result)?)
            }
            ServerMessage::Task { request_id, result } => {
                Message::Task(encode_task_reply(*request_id, result)?)
            }
            ServerMessage::Team { request_id, result } => {
                Message::Team(encode_team_reply(*request_id, result)?)
            }
            ServerMessage::TeamLog(update) => Message::TeamLog(encode_team_log_update(update)?),
            ServerMessage::TerminalClipboard { pane_id, text } => {
                Message::TerminalClipboard(super::PaneText {
                    pane_id: pane_id.as_u64(),
                    text: text.clone(),
                })
            }
            ServerMessage::ServerStopping => Message::ServerStopping(Empty {}),
            ServerMessage::ServerAdmin(response) => Message::ServerAdmin(response.into()),
            ServerMessage::Error { message } => Message::Error(message.clone()),
            ServerMessage::Unknown(_) => return Err("an unknown message cannot be sent".into()),
        };
        Ok(Self {
            message: Some(message),
        })
    }
}

impl TryFrom<super::ServerMessage> for ServerMessage {
    type Error = WireError;

    /// An unknown value anywhere inside becomes [`ServerMessage::Unknown`], classified by
    /// the stream it arrived on; only malformed input is an error.
    fn try_from(message: super::ServerMessage) -> WireResult<Self> {
        use server_message::Message;
        let Some(message) = message.message else {
            return Ok(Self::Unknown(UnknownMessage::Reply));
        };
        let unknown = match &message {
            Message::Event(event) => UnknownMessage::Event {
                sequence: event.sequence,
            },
            Message::TerminalFrame(_) | Message::TerminalFrameChunk(_) => {
                UnknownMessage::TerminalFrame
            }
            _ => UnknownMessage::Reply,
        };
        match decode_server_message(message) {
            Err(WireError::Unknown) => Ok(Self::Unknown(unknown)),
            other => other,
        }
    }
}

fn decode_server_message(message: server_message::Message) -> WireResult<ServerMessage> {
    use server_message::Message;
    Ok(match message {
        Message::Bootstrap(header) => ServerMessage::Bootstrap(header.try_into()?),
        Message::Overview(overview) => ServerMessage::Overview(overview.try_into()?),
        Message::OverviewTerminals(terminals) => ServerMessage::OverviewTerminals {
            server_id: ServerId(terminals.server_id),
            session_id: SessionId(terminals.session_id),
            terminals: decode_metadata(terminals.terminals),
        },
        Message::BootstrapBatch(batch) => ServerMessage::BootstrapBatch(BootstrapBatch {
            server_id: ServerId(batch.server_id),
            session_id: SessionId(batch.session_id),
            batch_index: batch.batch_index,
            record_index: batch.record_index,
            chunk_index: batch.chunk_index,
            chunk_count: batch.chunk_count,
            payload: batch.payload,
        }),
        Message::Subscribed(subscribed) => ServerMessage::Subscribed {
            server_id: ServerId(subscribed.server_id),
            session_id: SessionId(subscribed.session_id),
            sequence: subscribed.sequence,
        },
        Message::SnapshotRejected(rejected) => ServerMessage::SnapshotRejected {
            server_id: ServerId(rejected.server_id),
            session_id: SessionId(rejected.session_id),
            reason: rejected.reason,
        },
        Message::SubscriptionRejected(rejected) => ServerMessage::SubscriptionRejected {
            server_id: ServerId(rejected.server_id),
            session_id: SessionId(rejected.session_id),
            reason: rejected.reason,
        },
        Message::Event(event) => ServerMessage::Event {
            server_id: ServerId(event.server_id),
            session_id: SessionId(event.session_id),
            sequence: event.sequence,
            event: required(event.event, "event")?.try_into()?,
        },
        Message::TerminalFrame(batch) => ServerMessage::TerminalFrame(TerminalFrameBatch {
            server_id: ServerId(batch.server_id),
            session_id: SessionId(batch.session_id),
            panes: batch
                .panes
                .into_iter()
                .map(PaneTerminalFrame::try_from)
                .collect::<WireResult<_>>()?,
        }),
        Message::TerminalFrameChunk(chunk) => {
            ServerMessage::TerminalFrameChunk(TerminalFrameChunk {
                server_id: ServerId(chunk.server_id),
                session_id: SessionId(chunk.session_id),
                pane_id: pane(chunk.pane_id),
                revision: chunk.revision,
                chunk_index: chunk.chunk_index,
                chunk_count: chunk.chunk_count,
                payload: chunk.payload,
            })
        }
        Message::Pong(pong) => ServerMessage::Pong {
            server_id: ServerId(pong.server_id),
            nonce: pong.nonce,
            sequence: pong.sequence,
        },
        Message::LayoutRejected(rejected) => ServerMessage::LayoutRejected {
            server_id: ServerId(rejected.server_id),
            session_id: SessionId(rejected.session_id),
            request_id: rejected.request_id,
            reason: rejected.reason,
            kind: decode_layout_rejection(rejected.kind),
        },
        Message::LayoutApplied(applied) => ServerMessage::LayoutApplied {
            server_id: ServerId(applied.server_id),
            session_id: SessionId(applied.session_id),
            request_id: applied.request_id,
            sequence: applied.sequence,
            result: required(applied.result, "layout result")?.try_into()?,
        },
        Message::TerminalCopied(copied) => ServerMessage::TerminalCopied {
            pane_id: pane(copied.pane_id),
            text: copied.text,
        },
        Message::PaneText(text) => ServerMessage::PaneText {
            pane_id: pane(text.pane_id),
            text: text.text,
        },
        Message::GitDiff(reply) => ServerMessage::GitDiff {
            request_id: reply.request_id,
            workspace_id: workspace(reply.workspace_id),
            path: relative_path(reply.path)?,
            result: match member(reply.result)? {
                git_diff_reply::Result::Ok(diff) => Ok(FileDiff::try_from(diff)?),
                git_diff_reply::Result::Err(error) => Err(error),
            },
        },
        Message::GitOldFile(reply) => ServerMessage::GitOldFile {
            request_id: reply.request_id,
            workspace_id: workspace(reply.workspace_id),
            path: relative_path(reply.path)?,
            result: match member(reply.result)? {
                git_old_file_reply::Result::Text(text) => Ok(OldFile::Text(text)),
                git_old_file_reply::Result::Added(_) => Ok(OldFile::Added),
                git_old_file_reply::Result::None(_) => Ok(OldFile::None),
                git_old_file_reply::Result::Err(error) => Err(error),
            },
        },
        Message::GitLog(reply) => ServerMessage::GitLog {
            request_id: reply.request_id,
            workspace_id: workspace(reply.workspace_id),
            result: match member(reply.result)? {
                git_log_reply::Result::Ok(log) => Ok(GitLog::try_from(log)?),
                git_log_reply::Result::Err(error) => Err(error),
            },
        },
        Message::GitCommit(reply) => ServerMessage::GitCommit {
            request_id: reply.request_id,
            workspace_id: workspace(reply.workspace_id),
            commit: reply.commit,
            result: match member(reply.result)? {
                git_commit_reply::Result::Ok(details) => Ok(CommitDetails::try_from(details)?),
                git_commit_reply::Result::Err(error) => Err(error),
            },
        },
        Message::WorktreeReady(ready) => {
            bounded(ready.copy_failures.len(), MAX_LOG_REFS, "copy failures")?;
            ServerMessage::WorktreeReady {
                workspace_id: workspace(ready.workspace_id),
                copy_failures: ready.copy_failures,
            }
        }
        Message::WorktreeSetupStatus(status) => ServerMessage::WorktreeSetupStatus {
            request_id: status.request_id,
            workspace_id: workspace(status.workspace_id),
            status: status.status,
        },
        Message::Notice(message) => ServerMessage::Notice { message },
        Message::WorktreeRemoval(reply) => ServerMessage::WorktreeRemoval {
            request_id: reply.request_id,
            workspace_id: workspace(reply.workspace_id),
            result: match member(reply.result)? {
                worktree_removal_reply::Result::Ok(preview) => Ok(decode_removal_preview(preview)?),
                worktree_removal_reply::Result::Err(error) => Err(error),
            },
        },
        Message::RepositorySettings(reply) => ServerMessage::RepositorySettings {
            request_id: reply.request_id,
            workspace_id: workspace(reply.workspace_id),
            result: match member(reply.result)? {
                repository_settings_reply::Result::Ok(settings) => {
                    Ok(decode_repository_settings(settings)?)
                }
                repository_settings_reply::Result::Err(error) => Err(error),
            },
        },
        Message::GitBranches(reply) => ServerMessage::GitBranches {
            request_id: reply.request_id,
            workspace_id: workspace(reply.workspace_id),
            result: match member(reply.result)? {
                git_branches_reply::Result::Ok(branches) => Ok(decode_branches(branches)?),
                git_branches_reply::Result::Err(error) => Err(error),
            },
        },
        Message::GitCommitBranches(reply) => ServerMessage::GitCommitBranches {
            request_id: reply.request_id,
            workspace_id: workspace(reply.workspace_id),
            commit: reply.commit,
            result: match member(reply.result)? {
                git_commit_branches_reply::Result::Ok(branches) => {
                    Ok(decode_branch_names(branches)?)
                }
                git_commit_branches_reply::Result::Err(error) => Err(error),
            },
        },
        Message::Directory(reply) => ServerMessage::Directory {
            request_id: reply.request_id,
            workspace_id: workspace(reply.workspace_id),
            path: relative_path(reply.path)?,
            result: match member(reply.result)? {
                directory_reply::Result::Ok(listing) => Ok(DirectoryListing::try_from(listing)?),
                directory_reply::Result::Err(error) => Err(error),
            },
        },
        Message::FileContent(reply) => ServerMessage::FileContent {
            request_id: reply.request_id,
            workspace_id: workspace(reply.workspace_id),
            path: relative_path(reply.path)?,
            result: match member(reply.result)? {
                file_content_reply::Result::Ok(content) => Ok(FileContent::try_from(content)?),
                file_content_reply::Result::Err(error) => Err(error),
            },
        },
        Message::FileMutated(reply) => ServerMessage::FileMutated {
            request_id: reply.request_id,
            workspace_id: workspace(reply.workspace_id),
            result: decode_mutation_result(member(reply.result)?),
        },
        Message::BrowsedDirectory(reply) => ServerMessage::BrowsedDirectory {
            request_id: reply.request_id,
            result: match member(reply.result)? {
                browsed_directory_reply::Result::Ok(browsed) => {
                    Ok(decode_browsed_directory(browsed)?)
                }
                browsed_directory_reply::Result::Err(error) => Err(error),
            },
        },
        Message::AgentResult(result) => ServerMessage::AgentResult {
            result: decode_agent_result(result)?,
        },
        Message::Task(reply) => ServerMessage::Task {
            request_id: reply.request_id,
            result: decode_task_reply(reply)?,
        },
        Message::Team(reply) => ServerMessage::Team {
            request_id: reply.request_id,
            result: decode_team_reply(reply)?,
        },
        Message::TeamLog(update) => ServerMessage::TeamLog(decode_team_log_update(update)?),
        Message::TerminalClipboard(text) => ServerMessage::TerminalClipboard {
            pane_id: pane(text.pane_id),
            text: text.text,
        },
        Message::ServerStopping(_) => ServerMessage::ServerStopping,
        Message::ServerAdmin(response) => ServerMessage::ServerAdmin(response.try_into()?),
        Message::Error(message) => ServerMessage::Error { message },
    })
}
