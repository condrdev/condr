//! `ClientMessage`, `ServerMessage` and what only they carry.

use super::session::{
    MAX_LOG_REFS, agent_state, command_agent_kind, hooks_action, pane_direction, split_direction,
};
use super::task::{
    decode_task, decode_task_reply, decode_tasks, encode_task, encode_task_reply, encode_tasks,
};
use super::team::{
    decode_team_log_update, decode_team_reply, encode_team_log_update, encode_team_reply,
};
use super::*;
use crate::agent_discovery::AgentInstallation;
use crate::agent_hooks::HooksReport;
use crate::protocol::{
    AgentCommand, AgentError, AgentInfo, AgentResponse, BootstrapBatch, BootstrapHeader,
    BootstrapRecord, ClientMessage, ClipboardImageFormat, DiffBase, GitBaseChanges, GitHead,
    LayoutCommand, LayoutResult, PaneAgentSnapshot, PaneTerminalFrame, PaneTerminalMetadata,
    PaneTerminalSnapshot, RepositoryGitSnapshot, RuntimeEpoch, ServerAdminCommand,
    ServerAdminResponse, ServerClientInfo, ServerId, ServerLogRecord, ServerMessage, ServerSetting,
    ServerSettings, SessionEvent, SessionId, SessionOverview, TerminalFrameBatch,
    TerminalFrameChunk, UnknownMessage, WorkspaceGitSnapshot,
};
use crate::snapshot::MAX_SNAPSHOT_PANES;
use crate::{
    AgentKind, AgentSnapshot, BrowsedDirectory, CommitDetails, DirectoryListing, FileContent,
    FileDiff, FileKind, FileMutation, FileMutationResult, GitLog, LogStart, OldFile, PaneId,
    ProxyMode, ProxySetting, SessionSnapshot, TabId, TerminalColors, TerminalCommand,
    TerminalProgress, TerminalProgressState, TerminalView, TerminalViewFrame, Viewer, WorkspaceId,
};

fn pane(id: u64) -> PaneId {
    PaneId::from_u64(id)
}

fn tab(id: u64) -> TabId {
    TabId::from_u64(id)
}

fn workspace(id: u64) -> WorkspaceId {
    WorkspaceId::from_u64(id)
}

fn encode_mutation(mutation: &FileMutation) -> file_mutation_request::Mutation {
    use file_mutation_request::Mutation;
    match mutation {
        FileMutation::Write { path, text, base } => Mutation::Write(super::WriteFile {
            path: path.to_string(),
            text: text.clone(),
            base: *base,
        }),
        FileMutation::Create { path, kind } => Mutation::Create(CreateEntry {
            path: path.to_string(),
            kind: match kind {
                FileKind::Directory => super::FileKind::Directory,
                FileKind::File => super::FileKind::File,
            } as i32,
        }),
        FileMutation::Rename { from, to } => Mutation::Rename(RenameEntry {
            from: from.to_string(),
            to: to.to_string(),
        }),
        FileMutation::Delete { path } => Mutation::Delete(path.to_string()),
    }
}

fn decode_mutation(mutation: file_mutation_request::Mutation) -> WireResult<FileMutation> {
    use file_mutation_request::Mutation;
    Ok(match mutation {
        Mutation::Write(write) => FileMutation::Write {
            path: relative_path(write.path)?,
            text: write.text,
            base: write.base,
        },
        // No fallback: creating a kind this build does not know is not creating a file.
        Mutation::Create(create) => FileMutation::Create {
            path: relative_path(create.path)?,
            kind: match enum_value(create.kind, "file kind")? {
                super::FileKind::Unspecified => unreachable!("enum_value rejects 0"),
                super::FileKind::Directory => FileKind::Directory,
                super::FileKind::File => FileKind::File,
            },
        },
        Mutation::Rename(rename) => FileMutation::Rename {
            from: relative_path(rename.from)?,
            to: relative_path(rename.to)?,
        },
        Mutation::Delete(path) => FileMutation::Delete {
            path: relative_path(path)?,
        },
    })
}

fn encode_kind(kind: AgentKind) -> i32 {
    super::AgentKind::from(kind) as i32
}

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

fn encode_agent(agent: &AgentSnapshot) -> Option<super::AgentSnapshot> {
    Some(agent.into())
}

fn decode_agent(agent: Option<super::AgentSnapshot>) -> WireResult<AgentSnapshot> {
    required(agent, "agent")?.try_into()
}

fn encode_settings(settings: &ServerSettings) -> super::ServerSettings {
    super::ServerSettings {
        shell: settings.shell.clone(),
        default_shell: settings.default_shell.clone(),
        proxy: Some(encode_proxy(&settings.proxy)),
        shell_integration: settings.shell_integration,
    }
}

fn decode_settings(settings: super::ServerSettings) -> WireResult<ServerSettings> {
    Ok(ServerSettings {
        shell: settings.shell,
        default_shell: settings.default_shell,
        proxy: decode_proxy(settings.proxy)?,
        shell_integration: settings.shell_integration,
    })
}

fn encode_proxy_mode(mode: ProxyMode) -> i32 {
    match mode {
        ProxyMode::System => super::ProxyMode::System,
        ProxyMode::None => super::ProxyMode::None,
        ProxyMode::Manual => super::ProxyMode::Manual,
    }
    .into()
}

fn proxy_mode(mode: super::ProxyMode) -> ProxyMode {
    match mode {
        super::ProxyMode::Unspecified => unreachable!("enum_value rejects 0"),
        super::ProxyMode::System => ProxyMode::System,
        super::ProxyMode::None => ProxyMode::None,
        super::ProxyMode::Manual => ProxyMode::Manual,
    }
}

fn encode_proxy(proxy: &ProxySetting) -> super::ProxySetting {
    super::ProxySetting {
        mode: encode_proxy_mode(proxy.mode),
        url: proxy.url.clone(),
    }
}

/// Absent from a Server older than ADR 0038: the default.
fn decode_proxy(proxy: Option<super::ProxySetting>) -> WireResult<ProxySetting> {
    let Some(proxy) = proxy else {
        return Ok(ProxySetting::default());
    };
    Ok(ProxySetting {
        mode: proxy_mode(enum_or(proxy.mode, "proxy mode", super::ProxyMode::System)?),
        url: proxy.url,
    })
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
                format: match format {
                    ClipboardImageFormat::Png => super::ClipboardImageFormat::Png,
                    ClipboardImageFormat::Jpeg => super::ClipboardImageFormat::Jpeg,
                    ClipboardImageFormat::Gif => super::ClipboardImageFormat::Gif,
                    ClipboardImageFormat::Webp => super::ClipboardImageFormat::Webp,
                    ClipboardImageFormat::Bmp => super::ClipboardImageFormat::Bmp,
                } as i32,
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
                against: match against {
                    DiffBase::Head => super::DiffBase::Head,
                    DiffBase::MergeBase => super::DiffBase::MergeBase,
                } as i32,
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
                against: match against {
                    DiffBase::Head => super::DiffBase::Head,
                    DiffBase::MergeBase => super::DiffBase::MergeBase,
                } as i32,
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
                configurations: configurations
                    .iter()
                    .map(|configuration| super::RunConfiguration {
                        name: configuration.name.clone(),
                        command: configuration.command.clone(),
                        parallel: configuration.parallel,
                    })
                    .collect(),
                renamed: renamed
                    .iter()
                    .map(|(from, to)| super::RunRename {
                        from: from.clone(),
                        to: to.clone(),
                    })
                    .collect(),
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
                use set_server_settings::Setting;
                Message::SetServerSettings(super::SetServerSettings {
                    server_id: server_id.0,
                    setting: Some(match setting {
                        ServerSetting::Shell(shell) => Setting::Shell(shell.clone()),
                        ServerSetting::ProxyMode(mode) => {
                            Setting::ProxyMode(encode_proxy_mode(*mode))
                        }
                        ServerSetting::ProxyUrl(url) => Setting::ProxyUrl(url.clone()),
                        ServerSetting::ShellIntegration(on) => Setting::ShellIntegration(*on),
                    }),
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
                Message::TerminalColors(super::TerminalColors {
                    foreground: colors.foreground,
                    background: colors.background,
                    cursor: colors.cursor,
                    ansi: colors.ansi.to_vec(),
                })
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
                format: match enum_value(image.format, "image format")? {
                    super::ClipboardImageFormat::Unspecified => {
                        unreachable!("enum_value rejects 0")
                    }
                    super::ClipboardImageFormat::Png => ClipboardImageFormat::Png,
                    super::ClipboardImageFormat::Jpeg => ClipboardImageFormat::Jpeg,
                    super::ClipboardImageFormat::Gif => ClipboardImageFormat::Gif,
                    super::ClipboardImageFormat::Webp => ClipboardImageFormat::Webp,
                    super::ClipboardImageFormat::Bmp => ClipboardImageFormat::Bmp,
                },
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
                against: match enum_value(diff.against, "diff base")? {
                    super::DiffBase::Unspecified => unreachable!("enum_value rejects 0"),
                    super::DiffBase::Head => DiffBase::Head,
                    super::DiffBase::MergeBase => DiffBase::MergeBase,
                },
                full_context: diff.full_context,
                commit: diff.commit,
            },
            Message::GitOldFile(request) => ClientMessage::GitOldFile {
                server_id: ServerId(request.server_id),
                session_id: SessionId(request.session_id),
                request_id: request.request_id,
                workspace_id: workspace(request.workspace_id),
                path: relative_path(request.path)?,
                against: match enum_value(request.against, "diff base")? {
                    super::DiffBase::Unspecified => unreachable!("enum_value rejects 0"),
                    super::DiffBase::Head => DiffBase::Head,
                    super::DiffBase::MergeBase => DiffBase::MergeBase,
                },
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
            Message::SaveRunConfigurations(save) => {
                bounded(
                    save.configurations.len(),
                    MAX_LOG_REFS,
                    "run configurations",
                )?;
                bounded(
                    save.renamed.len(),
                    MAX_LOG_REFS,
                    "renamed run configurations",
                )?;
                ClientMessage::SaveRunConfigurations {
                    server_id: ServerId(save.server_id),
                    session_id: SessionId(save.session_id),
                    request_id: save.request_id,
                    workspace_id: workspace(save.workspace_id),
                    configurations: save
                        .configurations
                        .into_iter()
                        .map(|configuration| crate::RunConfiguration {
                            name: configuration.name,
                            command: configuration.command,
                            parallel: configuration.parallel,
                        })
                        .collect(),
                    renamed: save
                        .renamed
                        .into_iter()
                        .map(|rename| (rename.from, rename.to))
                        .collect(),
                }
            }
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
            Message::SetServerSettings(settings) => {
                use set_server_settings::Setting;
                ClientMessage::SetServerSettings {
                    server_id: ServerId(settings.server_id),
                    setting: match member(settings.setting)? {
                        Setting::Shell(shell) => ServerSetting::Shell(shell),
                        // Setting a mode this build does not know is not setting System.
                        Setting::ProxyMode(mode) => {
                            ServerSetting::ProxyMode(proxy_mode(enum_value(mode, "proxy mode")?))
                        }
                        Setting::ProxyUrl(url) => ServerSetting::ProxyUrl(url),
                        Setting::ShellIntegration(on) => ServerSetting::ShellIntegration(on),
                    },
                }
            }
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
                let rgb = |value: u32| value & 0xff_ffff;
                ClientMessage::TerminalColors(TerminalColors {
                    foreground: rgb(colors.foreground),
                    background: rgb(colors.background),
                    cursor: rgb(colors.cursor),
                    // A newer peer may send more than the 16 (ADR 0028).
                    ansi: colors
                        .ansi
                        .get(..16)
                        .and_then(|ansi| <[u32; 16]>::try_from(ansi).ok())
                        .ok_or_else(|| malformed("terminal colours need 16 ANSI colours"))?
                        .map(rgb),
                })
            }
        })
    }
}

impl From<&ServerAdminCommand> for super::ServerAdminCommand {
    fn from(command: &ServerAdminCommand) -> Self {
        use server_admin_command::Command;
        Self {
            command: Some(match command {
                ServerAdminCommand::Status => Command::Status(Empty {}),
                ServerAdminCommand::SaveListen { address } => Command::SaveListen(SaveListen {
                    address: address.clone(),
                }),
                ServerAdminCommand::SaveP2p { enabled } => Command::SaveP2p(*enabled),
                ServerAdminCommand::Restart => Command::Restart(Empty {}),
                ServerAdminCommand::Clients => Command::Clients(Empty {}),
                ServerAdminCommand::Invite => Command::Invite(Empty {}),
                ServerAdminCommand::Revoke { key } => Command::Revoke(key.clone()),
            }),
        }
    }
}

impl TryFrom<super::ServerAdminCommand> for ServerAdminCommand {
    type Error = WireError;

    fn try_from(command: super::ServerAdminCommand) -> WireResult<Self> {
        use server_admin_command::Command;
        Ok(match member(command.command)? {
            Command::Status(_) => Self::Status,
            Command::SaveListen(save) => Self::SaveListen {
                address: save.address,
            },
            Command::SaveP2p(enabled) => Self::SaveP2p { enabled },
            Command::Restart(_) => Self::Restart,
            Command::Clients(_) => Self::Clients,
            Command::Invite(_) => Self::Invite,
            Command::Revoke(key) => Self::Revoke { key },
        })
    }
}

impl From<&AgentCommand> for super::AgentCommand {
    fn from(command: &AgentCommand) -> Self {
        use agent_command::Command;
        let states = |states: &[crate::AgentState]| {
            states
                .iter()
                .map(|state| super::AgentState::from(*state) as i32)
                .collect()
        };
        Self {
            command: Some(match command {
                AgentCommand::Available => Command::Available(Empty {}),
                AgentCommand::List => Command::List(Empty {}),
                AgentCommand::Start {
                    name,
                    kind,
                    pane_id,
                    args,
                    timeout_ms,
                } => Command::Start(AgentStart {
                    name: name.clone(),
                    kind: encode_kind(*kind),
                    pane_id: pane_id.as_u64(),
                    args: args.clone(),
                    timeout_ms: *timeout_ms,
                }),
                AgentCommand::Prompt {
                    target,
                    text,
                    until,
                    timeout_ms,
                } => Command::Prompt(AgentPrompt {
                    target: target.clone(),
                    text: text.clone(),
                    until: until.as_ref().map(|until| AgentStates {
                        states: states(until),
                    }),
                    timeout_ms: *timeout_ms,
                }),
                AgentCommand::Wait {
                    target,
                    until,
                    timeout_ms,
                } => Command::Wait(AgentWait {
                    target: target.clone(),
                    until: states(until),
                    timeout_ms: *timeout_ms,
                }),
                AgentCommand::Hooks { agent, action } => Command::Hooks(AgentHooks {
                    agent: encode_kind(*agent),
                    action: super::HooksAction::from(*action) as i32,
                }),
            }),
        }
    }
}

impl TryFrom<super::AgentCommand> for AgentCommand {
    type Error = WireError;

    fn try_from(command: super::AgentCommand) -> WireResult<Self> {
        use agent_command::Command;
        let states = |states: Vec<i32>| {
            states
                .into_iter()
                .map(agent_state)
                .collect::<WireResult<Vec<_>>>()
        };
        Ok(match member(command.command)? {
            Command::Available(_) => Self::Available,
            Command::List(_) => Self::List,
            Command::Start(start) => Self::Start {
                name: start.name,
                kind: command_agent_kind(start.kind)?,
                pane_id: pane(start.pane_id),
                args: start.args,
                timeout_ms: start.timeout_ms,
            },
            Command::Prompt(prompt) => Self::Prompt {
                target: prompt.target,
                text: prompt.text,
                until: prompt.until.map(|until| states(until.states)).transpose()?,
                timeout_ms: prompt.timeout_ms,
            },
            Command::Wait(wait) => Self::Wait {
                target: wait.target,
                until: states(wait.until)?,
                timeout_ms: wait.timeout_ms,
            },
            Command::Hooks(hooks) => Self::Hooks {
                agent: command_agent_kind(hooks.agent)?,
                action: hooks_action(hooks.action)?,
            },
        })
    }
}

impl TryFrom<&LayoutCommand> for super::LayoutCommand {
    type Error = String;

    fn try_from(command: &LayoutCommand) -> Result<Self, String> {
        use layout_command::Command;
        let workspace_target = |workspace_id: &WorkspaceId| WorkspaceTarget {
            workspace_id: workspace_id.as_u64(),
        };
        let tab_target = |tab_id: &TabId| TabTarget {
            tab_id: tab_id.as_u64(),
        };
        let pane_target = |pane_id: &PaneId| PaneTarget {
            pane_id: pane_id.as_u64(),
        };
        let direction =
            |direction: &crate::PaneDirection| super::PaneDirection::from(*direction) as i32;
        let command = match command {
            LayoutCommand::CreateWorkspace {
                root_directory,
                name,
            } => Command::CreateWorkspace(super::CreateWorkspace {
                root_directory: path_text(root_directory)?,
                name: name.clone(),
            }),
            LayoutCommand::CreateWorkspaceDirectory {
                parent_directory,
                directory_name,
                name,
                clone_url,
            } => Command::CreateWorkspaceDirectory(super::CreateWorkspaceDirectory {
                parent_directory: path_text(parent_directory)?,
                directory_name: directory_name.clone(),
                name: name.clone(),
                clone_url: clone_url.clone(),
            }),
            LayoutCommand::CreateWorktree {
                parent_workspace_id,
                branch,
                start,
                setup,
                folder,
                copy_include,
            } => {
                let (setup, setup_command) = encode_worktree_setup(setup);
                Command::CreateWorktree(super::CreateWorktree {
                    parent_workspace_id: parent_workspace_id.as_u64(),
                    branch: branch.clone(),
                    start: start.clone(),
                    setup,
                    folder: folder.as_ref().map(encode_worktree_folder),
                    skip_include: !copy_include,
                    setup_command,
                })
            }
            LayoutCommand::RunCommand {
                workspace_id,
                name,
                command,
                approve,
                restart,
            } => Command::RunCommand(super::RunCommand {
                workspace_id: workspace_id.as_u64(),
                name: name.clone(),
                command: command.clone(),
                approve: *approve,
                restart: *restart,
            }),
            LayoutCommand::OpenWorktree {
                parent_workspace_id,
                root_directory,
            } => Command::OpenWorktree(super::OpenWorktree {
                parent_workspace_id: parent_workspace_id.as_u64(),
                root_directory: path_text(root_directory)?,
            }),
            // compat(0.3.0): a 0.3.0 Server knows only the plain form, which it still gets
            // when it says all there is to say (ADR 0085). Delete this arm, always sending
            // `remove_worktree_as`, once 0.3.0 no longer updates in place.
            LayoutCommand::RemoveWorktree {
                workspace_id,
                force: false,
                delete_branch: false,
                teardown: crate::protocol::WorktreeTeardown::IfApproved,
            } => Command::RemoveWorktree(workspace_target(workspace_id)),
            LayoutCommand::RemoveWorktree {
                workspace_id,
                force,
                delete_branch,
                teardown,
            } => {
                let (teardown, teardown_command) = encode_worktree_teardown(teardown);
                Command::RemoveWorktreeAs(super::RemoveWorktree {
                    workspace_id: workspace_id.as_u64(),
                    force: *force,
                    delete_branch: *delete_branch,
                    teardown,
                    teardown_command,
                })
            }
            LayoutCommand::CreateTab {
                workspace_id,
                name,
                cwd_from,
            } => Command::CreateTab(super::CreateTab {
                workspace_id: workspace_id.as_u64(),
                name: name.clone(),
                cwd_from: cwd_from.map(PaneId::as_u64),
            }),
            LayoutCommand::RenameWorkspace { workspace_id, name } => {
                Command::RenameWorkspace(super::RenameWorkspace {
                    workspace_id: workspace_id.as_u64(),
                    name: name.clone(),
                })
            }
            LayoutCommand::RenameTab { tab_id, name } => Command::RenameTab(super::RenameTab {
                tab_id: tab_id.as_u64(),
                name: name.clone(),
            }),
            LayoutCommand::ActivateWorkspace { workspace_id } => {
                Command::ActivateWorkspace(workspace_target(workspace_id))
            }
            LayoutCommand::ActivateTab { tab_id } => Command::ActivateTab(tab_target(tab_id)),
            LayoutCommand::MoveWorkspace {
                workspace_id,
                target_index,
            } => Command::MoveWorkspace(super::MoveWorkspace {
                workspace_id: workspace_id.as_u64(),
                target_index: *target_index,
            }),
            LayoutCommand::MoveTab {
                tab_id,
                target_index,
            } => Command::MoveTab(super::MoveTab {
                tab_id: tab_id.as_u64(),
                target_index: *target_index,
            }),
            LayoutCommand::SplitPane {
                pane_id,
                direction,
                focus,
            } => Command::SplitPane(super::SplitPane {
                pane_id: pane_id.as_u64(),
                direction: super::SplitDirection::from(*direction) as i32,
                focus: *focus,
            }),
            LayoutCommand::FocusPane { pane_id } => Command::FocusPane(pane_target(pane_id)),
            LayoutCommand::FocusPaneDirection {
                pane_id,
                direction: target,
            } => Command::FocusPaneDirection(PaneInDirection {
                pane_id: pane_id.as_u64(),
                direction: direction(target),
            }),
            LayoutCommand::ResizePane {
                pane_id,
                direction: target,
                amount,
            } => Command::ResizePane(super::ResizePane {
                pane_id: pane_id.as_u64(),
                direction: direction(target),
                amount: *amount,
            }),
            LayoutCommand::SetSplitRatios { tab_id, ratios } => {
                Command::SetSplitRatios(super::SetSplitRatios {
                    tab_id: tab_id.as_u64(),
                    ratios: ratios.clone(),
                })
            }
            LayoutCommand::SwapPane {
                pane_id,
                direction: target,
            } => Command::SwapPane(PaneInDirection {
                pane_id: pane_id.as_u64(),
                direction: direction(target),
            }),
            LayoutCommand::SwapPanes { pane_id, other } => Command::SwapPanes(super::SwapPanes {
                pane_id: pane_id.as_u64(),
                other: other.as_u64(),
            }),
            LayoutCommand::MovePane {
                pane_id,
                target_pane_id,
                side,
            } => Command::MovePane(super::MovePane {
                pane_id: pane_id.as_u64(),
                target_pane_id: target_pane_id.as_u64(),
                side: direction(side),
            }),
            LayoutCommand::TogglePaneZoom { pane_id } => {
                Command::TogglePaneZoom(pane_target(pane_id))
            }
            LayoutCommand::ClosePane { pane_id } => Command::ClosePane(pane_target(pane_id)),
            LayoutCommand::CloseTab { tab_id } => Command::CloseTab(tab_target(tab_id)),
            LayoutCommand::CloseWorkspace { workspace_id } => {
                Command::CloseWorkspace(workspace_target(workspace_id))
            }
            LayoutCommand::ShowViewer {
                workspace_id,
                viewer,
            } => Command::ShowViewer(super::ShowViewer {
                workspace_id: workspace_id.as_u64(),
                viewer: Some(match viewer {
                    Viewer::Diff { path } => show_viewer::Viewer::Diff(super::ViewerPath {
                        path: path.to_string(),
                    }),
                    Viewer::File { path } => show_viewer::Viewer::File(super::ViewerPath {
                        path: path.to_string(),
                    }),
                    Viewer::GitGraph => show_viewer::Viewer::GitGraph(super::Empty {}),
                    Viewer::TeamLog => show_viewer::Viewer::TeamLog(super::Empty {}),
                }),
            }),
            LayoutCommand::MoveTabInto {
                tab_id,
                target_pane_id,
                side,
            } => Command::MoveTabInto(super::MoveTabInto {
                tab_id: tab_id.as_u64(),
                target_pane_id: target_pane_id.as_u64(),
                side: direction(side),
            }),
            LayoutCommand::MovePaneToNewTab { pane_id } => {
                Command::MovePaneToNewTab(pane_target(pane_id))
            }
            LayoutCommand::MoveTabBeside {
                tab_id,
                other_tab_id,
                side,
            } => Command::MoveTabBeside(super::MoveTabBeside {
                tab_id: tab_id.as_u64(),
                other_tab_id: other_tab_id.as_u64(),
                side: direction(side),
            }),
        };
        Ok(Self {
            command: Some(command),
        })
    }
}

impl TryFrom<super::LayoutCommand> for LayoutCommand {
    type Error = WireError;

    fn try_from(command: super::LayoutCommand) -> WireResult<Self> {
        use layout_command::Command;
        Ok(match member(command.command)? {
            Command::CreateWorkspace(create) => Self::CreateWorkspace {
                root_directory: PathBuf::from(create.root_directory),
                name: create.name,
            },
            Command::CreateWorkspaceDirectory(create) => Self::CreateWorkspaceDirectory {
                parent_directory: PathBuf::from(create.parent_directory),
                directory_name: create.directory_name,
                name: create.name,
                clone_url: create.clone_url,
            },
            Command::CreateWorktree(create) => Self::CreateWorktree {
                parent_workspace_id: workspace(create.parent_workspace_id),
                branch: create.branch,
                start: create.start,
                setup: decode_worktree_setup(create.setup, create.setup_command),
                folder: create.folder.map(decode_worktree_folder),
                copy_include: !create.skip_include,
            },
            Command::RunCommand(run) => Self::RunCommand {
                workspace_id: workspace(run.workspace_id),
                name: run.name,
                command: run.command,
                approve: run.approve,
                restart: run.restart,
            },
            Command::OpenWorktree(open) => Self::OpenWorktree {
                parent_workspace_id: workspace(open.parent_workspace_id),
                root_directory: PathBuf::from(open.root_directory),
            },
            Command::RemoveWorktreeAs(remove) => Self::RemoveWorktree {
                workspace_id: workspace(remove.workspace_id),
                force: remove.force,
                delete_branch: remove.delete_branch,
                teardown: decode_worktree_teardown(remove.teardown, remove.teardown_command),
            },
            // compat(0.3.0): what a 0.3.0 Client sends; delete it, and reserve the field,
            // with the plain encoding above (ADR 0085).
            Command::RemoveWorktree(target) => Self::RemoveWorktree {
                workspace_id: workspace(target.workspace_id),
                force: false,
                delete_branch: false,
                teardown: crate::protocol::WorktreeTeardown::IfApproved,
            },
            Command::CreateTab(create) => Self::CreateTab {
                workspace_id: workspace(create.workspace_id),
                name: create.name,
                cwd_from: create.cwd_from.map(pane),
            },
            Command::RenameWorkspace(rename) => Self::RenameWorkspace {
                workspace_id: workspace(rename.workspace_id),
                name: rename.name,
            },
            Command::RenameTab(rename) => Self::RenameTab {
                tab_id: tab(rename.tab_id),
                name: rename.name,
            },
            Command::ActivateWorkspace(target) => Self::ActivateWorkspace {
                workspace_id: workspace(target.workspace_id),
            },
            Command::ActivateTab(target) => Self::ActivateTab {
                tab_id: tab(target.tab_id),
            },
            Command::MoveWorkspace(target) => Self::MoveWorkspace {
                workspace_id: workspace(target.workspace_id),
                target_index: target.target_index,
            },
            Command::MoveTab(target) => Self::MoveTab {
                tab_id: tab(target.tab_id),
                target_index: target.target_index,
            },
            Command::SplitPane(split) => Self::SplitPane {
                pane_id: pane(split.pane_id),
                direction: split_direction(split.direction)?,
                focus: split.focus,
            },
            Command::FocusPane(target) => Self::FocusPane {
                pane_id: pane(target.pane_id),
            },
            Command::FocusPaneDirection(target) => Self::FocusPaneDirection {
                pane_id: pane(target.pane_id),
                direction: pane_direction(target.direction)?,
            },
            Command::ResizePane(resize) => Self::ResizePane {
                pane_id: pane(resize.pane_id),
                direction: pane_direction(resize.direction)?,
                amount: resize.amount,
            },
            Command::SetSplitRatios(ratios) => Self::SetSplitRatios {
                tab_id: tab(ratios.tab_id),
                ratios: ratios.ratios,
            },
            Command::SwapPane(target) => Self::SwapPane {
                pane_id: pane(target.pane_id),
                direction: pane_direction(target.direction)?,
            },
            Command::SwapPanes(swap) => Self::SwapPanes {
                pane_id: pane(swap.pane_id),
                other: pane(swap.other),
            },
            Command::MovePane(r#move) => Self::MovePane {
                pane_id: pane(r#move.pane_id),
                target_pane_id: pane(r#move.target_pane_id),
                side: pane_direction(r#move.side)?,
            },
            Command::TogglePaneZoom(target) => Self::TogglePaneZoom {
                pane_id: pane(target.pane_id),
            },
            Command::ClosePane(target) => Self::ClosePane {
                pane_id: pane(target.pane_id),
            },
            Command::CloseTab(target) => Self::CloseTab {
                tab_id: tab(target.tab_id),
            },
            Command::CloseWorkspace(target) => Self::CloseWorkspace {
                workspace_id: workspace(target.workspace_id),
            },
            Command::ShowViewer(show) => Self::ShowViewer {
                workspace_id: workspace(show.workspace_id),
                viewer: match member(show.viewer)? {
                    show_viewer::Viewer::Diff(diff) => Viewer::Diff {
                        path: relative_path(diff.path)?,
                    },
                    show_viewer::Viewer::File(file) => Viewer::File {
                        path: relative_path(file.path)?,
                    },
                    show_viewer::Viewer::GitGraph(_) => Viewer::GitGraph,
                    show_viewer::Viewer::TeamLog(_) => Viewer::TeamLog,
                },
            },
            Command::MoveTabInto(target) => Self::MoveTabInto {
                tab_id: tab(target.tab_id),
                target_pane_id: pane(target.target_pane_id),
                side: pane_direction(target.side)?,
            },
            Command::MovePaneToNewTab(target) => Self::MovePaneToNewTab {
                pane_id: pane(target.pane_id),
            },
            Command::MoveTabBeside(target) => Self::MoveTabBeside {
                tab_id: tab(target.tab_id),
                other_tab_id: tab(target.other_tab_id),
                side: pane_direction(target.side)?,
            },
        })
    }
}

impl From<&LayoutResult> for super::LayoutResult {
    fn from(result: &LayoutResult) -> Self {
        use layout_result::Result as Wire;
        Self {
            result: Some(match result {
                LayoutResult::Changed => Wire::Changed(Empty {}),
                LayoutResult::WorkspaceCreated {
                    workspace_id,
                    tab_id,
                    pane_id,
                } => Wire::WorkspaceCreated(super::WorkspaceCreated {
                    workspace_id: workspace_id.as_u64(),
                    tab_id: tab_id.as_u64(),
                    pane_id: pane_id.as_u64(),
                }),
                LayoutResult::TabCreated { tab_id, pane_id } => {
                    Wire::TabCreated(super::TabCreated {
                        tab_id: tab_id.as_u64(),
                        pane_id: pane_id.as_u64(),
                    })
                }
                LayoutResult::PaneCreated { pane_id } => Wire::PaneCreated(PaneTarget {
                    pane_id: pane_id.as_u64(),
                }),
                LayoutResult::WorkspaceOpened { workspace_id } => {
                    Wire::WorkspaceOpened(WorkspaceTarget {
                        workspace_id: workspace_id.as_u64(),
                    })
                }
                LayoutResult::ViewerShown { tab_id, pane_id } => {
                    Wire::ViewerShown(super::ViewerShown {
                        tab_id: tab_id.as_u64(),
                        pane_id: pane_id.as_u64(),
                    })
                }
            }),
        }
    }
}

impl TryFrom<super::LayoutResult> for LayoutResult {
    type Error = WireError;

    fn try_from(result: super::LayoutResult) -> WireResult<Self> {
        use layout_result::Result as Wire;
        Ok(match member(result.result)? {
            Wire::Changed(_) => Self::Changed,
            Wire::WorkspaceCreated(created) => Self::WorkspaceCreated {
                workspace_id: workspace(created.workspace_id),
                tab_id: tab(created.tab_id),
                pane_id: pane(created.pane_id),
            },
            Wire::TabCreated(created) => Self::TabCreated {
                tab_id: tab(created.tab_id),
                pane_id: pane(created.pane_id),
            },
            Wire::PaneCreated(target) => Self::PaneCreated {
                pane_id: pane(target.pane_id),
            },
            Wire::WorkspaceOpened(target) => Self::WorkspaceOpened {
                workspace_id: workspace(target.workspace_id),
            },
            Wire::ViewerShown(shown) => Self::ViewerShown {
                tab_id: tab(shown.tab_id),
                pane_id: pane(shown.pane_id),
            },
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

fn encode_agent_info(info: &AgentInfo) -> super::AgentInfo {
    super::AgentInfo {
        pane_id: info.pane_id.as_u64(),
        name: info.name.clone(),
        agent: encode_agent(&info.agent),
        launch_pending: info.launch_pending,
    }
}

fn decode_agent_info(info: super::AgentInfo) -> WireResult<AgentInfo> {
    Ok(AgentInfo {
        pane_id: pane(info.pane_id),
        name: info.name,
        agent: decode_agent(info.agent)?,
        launch_pending: info.launch_pending,
    })
}

fn encode_agent_result(
    result: &Result<AgentResponse, AgentError>,
) -> Result<super::AgentResult, String> {
    use agent_response::Response;
    use agent_result::Result as Wire;
    let result = match result {
        Ok(response) => Wire::Ok(super::AgentResponse {
            response: Some(match response {
                AgentResponse::Available(installations) => {
                    Response::Available(AgentInstallations {
                        installations: installations
                            .iter()
                            .map(super::AgentInstallation::try_from)
                            .collect::<Result<_, _>>()?,
                    })
                }
                AgentResponse::List(agents) => Response::List(AgentInfos {
                    agents: agents.iter().map(encode_agent_info).collect(),
                }),
                AgentResponse::Ready(info) => Response::Ready(encode_agent_info(info)),
                AgentResponse::Hooks(report) => Response::Hooks(report.try_into()?),
            }),
        }),
        Err(error) => Wire::Err(super::AgentError {
            code: error.code.clone(),
            message: error.message.clone(),
        }),
    };
    Ok(super::AgentResult {
        result: Some(result),
    })
}

fn decode_agent_result(
    result: super::AgentResult,
) -> WireResult<Result<AgentResponse, AgentError>> {
    use agent_response::Response;
    use agent_result::Result as Wire;
    Ok(match member(result.result)? {
        Wire::Ok(response) => Ok(match member(response.response)? {
            Response::Available(available) => AgentResponse::Available(
                available
                    .installations
                    .into_iter()
                    .map(AgentInstallation::try_from)
                    .collect::<WireResult<_>>()?,
            ),
            Response::List(list) => AgentResponse::List(
                list.agents
                    .into_iter()
                    .map(decode_agent_info)
                    .collect::<WireResult<_>>()?,
            ),
            Response::Ready(info) => AgentResponse::Ready(decode_agent_info(info)?),
            Response::Hooks(report) => AgentResponse::Hooks(HooksReport::try_from(report)?),
        }),
        Wire::Err(error) => Err(AgentError {
            code: error.code,
            message: error.message,
        }),
    })
}

impl From<&ServerAdminResponse> for super::ServerAdminResponse {
    fn from(response: &ServerAdminResponse) -> Self {
        use server_admin_response::Response;
        Self {
            response: Some(match response {
                ServerAdminResponse::Status {
                    listen,
                    p2p,
                    connected,
                    version,
                    uptime_secs,
                    workspaces,
                    tabs,
                    panes,
                    agents,
                    clients,
                    streams,
                    recent_errors,
                    running_listen,
                    running_p2p,
                    proxy,
                    running_proxy,
                } => Response::Status(ServerStatus {
                    listen: listen.clone(),
                    p2p: *p2p,
                    running_listen: running_listen.clone(),
                    running_p2p: *running_p2p,
                    proxy: Some(encode_proxy(proxy)),
                    running_proxy: Some(encode_proxy(running_proxy)),
                    connected: connected.clone(),
                    version: version.clone(),
                    uptime_secs: *uptime_secs,
                    workspaces: *workspaces,
                    tabs: *tabs,
                    panes: *panes,
                    agents: *agents,
                    clients: *clients,
                    streams: *streams,
                    recent_errors: recent_errors
                        .iter()
                        .map(|record| super::ServerLogRecord {
                            at: record.at,
                            level: record.level.clone(),
                            message: record.message.clone(),
                        })
                        .collect(),
                }),
                ServerAdminResponse::ListenSaved { listen } => Response::ListenSaved(SaveListen {
                    address: listen.clone(),
                }),
                ServerAdminResponse::P2pSaved { enabled } => Response::P2pSaved(*enabled),
                ServerAdminResponse::Clients { clients, connected } => {
                    Response::Clients(ServerClients {
                        clients: clients
                            .iter()
                            .map(|client| super::ServerClientInfo {
                                name: client.name.clone(),
                                fingerprint: client.fingerprint.clone(),
                                last_seen: client.last_seen,
                            })
                            .collect(),
                        connected: connected.clone(),
                    })
                }
                ServerAdminResponse::Invite {
                    tcp,
                    p2p,
                    expires_in_secs,
                    hosts,
                    code,
                    code_registered,
                } => Response::Invite(ServerInvite {
                    tcp: tcp.clone(),
                    p2p: p2p.clone(),
                    expires_in_secs: *expires_in_secs,
                    hosts: hosts.clone(),
                    code: code.clone().unwrap_or_default(),
                    code_registered: *code_registered,
                }),
                ServerAdminResponse::Revoked { disconnected } => Response::Revoked(*disconnected),
            }),
        }
    }
}

impl TryFrom<super::ServerAdminResponse> for ServerAdminResponse {
    type Error = WireError;

    fn try_from(response: super::ServerAdminResponse) -> WireResult<Self> {
        use server_admin_response::Response;
        Ok(match member(response.response)? {
            Response::Status(status) => Self::Status {
                listen: status.listen,
                p2p: status.p2p,
                running_listen: status.running_listen,
                running_p2p: status.running_p2p,
                proxy: decode_proxy(status.proxy)?,
                running_proxy: decode_proxy(status.running_proxy)?,
                connected: status.connected,
                version: status.version,
                uptime_secs: status.uptime_secs,
                workspaces: status.workspaces,
                tabs: status.tabs,
                panes: status.panes,
                agents: status.agents,
                clients: status.clients,
                streams: status.streams,
                recent_errors: status
                    .recent_errors
                    .into_iter()
                    .map(|record| ServerLogRecord {
                        at: record.at,
                        level: record.level,
                        message: record.message,
                    })
                    .collect(),
            },
            Response::ListenSaved(saved) => Self::ListenSaved {
                listen: saved.address,
            },
            Response::P2pSaved(enabled) => Self::P2pSaved { enabled },
            Response::Clients(clients) => Self::Clients {
                clients: clients
                    .clients
                    .into_iter()
                    .map(|client| ServerClientInfo {
                        name: client.name,
                        fingerprint: client.fingerprint,
                        last_seen: client.last_seen,
                    })
                    .collect(),
                connected: clients.connected,
            },
            Response::Invite(invite) => Self::Invite {
                tcp: invite.tcp,
                p2p: invite.p2p,
                expires_in_secs: invite.expires_in_secs,
                hosts: invite.hosts,
                code: Some(invite.code).filter(|code| !code.is_empty()),
                code_registered: invite.code_registered,
            },
            Response::Revoked(disconnected) => Self::Revoked { disconnected },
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
                    Ok(preview) => worktree_removal_reply::Result::Ok(super::WorktreeRemoval {
                        root_directory: preview.root_directory.to_string_lossy().into_owned(),
                        branch: preview.branch.clone(),
                        unmerged: preview.unmerged,
                        changes: preview.changes.clone(),
                        change_count: preview.change_count,
                        teardown: preview.teardown.clone(),
                        teardown_approved: preview.teardown_approved,
                    }),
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
                        repository_settings_reply::Result::Ok(super::RepositorySettings {
                            repository: settings.repository.to_string_lossy().into_owned(),
                            setup: settings.setup.clone(),
                            teardown: settings.teardown.clone(),
                            include: settings.include.clone(),
                            run: settings
                                .run
                                .iter()
                                .map(|entry| super::RunEntry {
                                    name: entry.name.clone(),
                                    command: entry.command.clone(),
                                    approved: entry.approved,
                                    parallel: entry.parallel,
                                    runs: entry.runs.clone(),
                                })
                                .collect(),
                            windows_overrides: settings.windows_overrides,
                            setup_approved: settings.setup_approved,
                            worktree_location: settings
                                .worktree_location
                                .to_string_lossy()
                                .into_owned(),
                            runs_setup: settings.runs_setup.clone(),
                        })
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
                    Ok(branches) => git_branches_reply::Result::Ok(super::GitBranches {
                        local: branches.local.clone(),
                        remote: branches.remote.clone(),
                        worktrees: branches
                            .worktrees
                            .iter()
                            .map(|worktree| super::LinkedWorktree {
                                root_directory: worktree.root.to_string_lossy().into_owned(),
                                branch: worktree.branch.clone(),
                            })
                            .collect(),
                        fetch_error: branches.fetch_error.clone(),
                    }),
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
                    Ok(names) => git_commit_branches_reply::Result::Ok(super::BranchNames {
                        names: names.clone(),
                    }),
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
                result: Some(match result {
                    FileMutationResult::Done { version } => {
                        file_mutation_reply::Result::Done(FileMutationDone { version: *version })
                    }
                    FileMutationResult::Conflict => file_mutation_reply::Result::Conflict(Empty {}),
                    FileMutationResult::Invalid(reason) => {
                        file_mutation_reply::Result::Invalid(reason.clone())
                    }
                    FileMutationResult::Failed(error) => {
                        file_mutation_reply::Result::Failed(error.clone())
                    }
                }),
            }),
            ServerMessage::BrowsedDirectory { request_id, result } => {
                Message::BrowsedDirectory(BrowsedDirectoryReply {
                    request_id: *request_id,
                    result: Some(match result {
                        Ok(browsed) => {
                            browsed_directory_reply::Result::Ok(super::BrowsedDirectory {
                                path: path_text(&browsed.path)?,
                                parent: optional_path_text(browsed.parent.as_ref())?,
                                listing: Some((&browsed.listing).into()),
                            })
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
                worktree_removal_reply::Result::Ok(preview) => {
                    bounded(preview.changes.len(), MAX_LOG_REFS, "changes")?;
                    Ok(crate::protocol::RemovalPreview {
                        root_directory: PathBuf::from(preview.root_directory),
                        branch: preview.branch,
                        unmerged: preview.unmerged,
                        changes: preview.changes,
                        change_count: preview.change_count,
                        teardown: preview.teardown,
                        teardown_approved: preview.teardown_approved,
                    })
                }
                worktree_removal_reply::Result::Err(error) => Err(error),
            },
        },
        Message::RepositorySettings(reply) => ServerMessage::RepositorySettings {
            request_id: reply.request_id,
            workspace_id: workspace(reply.workspace_id),
            result: match member(reply.result)? {
                repository_settings_reply::Result::Ok(settings) => {
                    bounded(settings.run.len(), MAX_LOG_REFS, "run commands")?;
                    Ok(crate::protocol::RepositorySettings {
                        repository: settings.repository.into(),
                        setup: settings.setup,
                        teardown: settings.teardown,
                        include: settings.include,
                        run: settings
                            .run
                            .into_iter()
                            .map(|entry| crate::protocol::RunEntry {
                                name: entry.name,
                                command: entry.command,
                                approved: entry.approved,
                                parallel: entry.parallel,
                                runs: entry.runs,
                            })
                            .collect(),
                        windows_overrides: settings.windows_overrides,
                        setup_approved: settings.setup_approved,
                        worktree_location: PathBuf::from(settings.worktree_location),
                        runs_setup: settings.runs_setup,
                    })
                }
                repository_settings_reply::Result::Err(error) => Err(error),
            },
        },
        Message::GitBranches(reply) => ServerMessage::GitBranches {
            request_id: reply.request_id,
            workspace_id: workspace(reply.workspace_id),
            result: match member(reply.result)? {
                git_branches_reply::Result::Ok(branches) => {
                    bounded(branches.local.len(), MAX_LOG_REFS, "local branches")?;
                    bounded(branches.remote.len(), MAX_LOG_REFS, "remote branches")?;
                    bounded(branches.worktrees.len(), MAX_LOG_REFS, "worktrees")?;
                    Ok(crate::GitBranches {
                        local: branches.local,
                        remote: branches.remote,
                        worktrees: branches
                            .worktrees
                            .into_iter()
                            .map(|worktree| crate::LinkedWorktree {
                                root: PathBuf::from(worktree.root_directory),
                                branch: worktree.branch,
                            })
                            .collect(),
                        fetch_error: branches.fetch_error,
                    })
                }
                git_branches_reply::Result::Err(error) => Err(error),
            },
        },
        Message::GitCommitBranches(reply) => ServerMessage::GitCommitBranches {
            request_id: reply.request_id,
            workspace_id: workspace(reply.workspace_id),
            commit: reply.commit,
            result: match member(reply.result)? {
                git_commit_branches_reply::Result::Ok(branches) => {
                    bounded(branches.names.len(), MAX_LOG_REFS, "branches")?;
                    Ok(branches.names)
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
            result: match member(reply.result)? {
                file_mutation_reply::Result::Done(done) => FileMutationResult::Done {
                    version: done.version,
                },
                file_mutation_reply::Result::Conflict(_) => FileMutationResult::Conflict,
                file_mutation_reply::Result::Invalid(reason) => FileMutationResult::Invalid(reason),
                file_mutation_reply::Result::Failed(error) => FileMutationResult::Failed(error),
            },
        },
        Message::BrowsedDirectory(reply) => ServerMessage::BrowsedDirectory {
            request_id: reply.request_id,
            result: match member(reply.result)? {
                browsed_directory_reply::Result::Ok(browsed) => Ok(BrowsedDirectory {
                    path: PathBuf::from(browsed.path),
                    parent: browsed.parent.map(PathBuf::from),
                    listing: required(browsed.listing, "directory listing")?.try_into()?,
                }),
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

/// Unspecified and any value this build does not know are `IfApproved`: a declared setup
/// never runs without the person's approval (ADR 0084). `command` is what the person saw.
pub(super) fn decode_worktree_setup(
    raw: i32,
    command: Option<String>,
) -> crate::protocol::WorktreeSetup {
    use crate::protocol::WorktreeSetup;
    match super::WorktreeSetup::try_from(raw) {
        Ok(super::WorktreeSetup::Run) => WorktreeSetup::Run(command),
        Ok(super::WorktreeSetup::Skip) => WorktreeSetup::Skip,
        _ => WorktreeSetup::IfApproved,
    }
}

pub(super) fn encode_worktree_folder(
    folder: &crate::protocol::WorktreeFolder,
) -> super::WorktreeFolder {
    super::WorktreeFolder {
        location: folder.location.to_string_lossy().into_owned(),
        name: folder.name.clone(),
    }
}

pub(super) fn decode_worktree_folder(
    folder: super::WorktreeFolder,
) -> crate::protocol::WorktreeFolder {
    crate::protocol::WorktreeFolder {
        location: PathBuf::from(folder.location),
        name: folder.name,
    }
}

/// The setup's wire value and, for `Run`, the setup the person saw.
pub(super) fn encode_worktree_setup(
    setup: &crate::protocol::WorktreeSetup,
) -> (i32, Option<String>) {
    use crate::protocol::WorktreeSetup;
    let (value, command) = match setup {
        WorktreeSetup::IfApproved => (super::WorktreeSetup::IfApproved, None),
        WorktreeSetup::Run(command) => (super::WorktreeSetup::Run, command.clone()),
        WorktreeSetup::Skip => (super::WorktreeSetup::Skip, None),
    };
    (value as i32, command)
}

/// Unspecified and any value this build does not know are `IfApproved` (ADR 0085).
/// `command` is what the person saw.
pub(super) fn decode_worktree_teardown(
    raw: i32,
    command: Option<String>,
) -> crate::protocol::WorktreeTeardown {
    use crate::protocol::WorktreeTeardown;
    match super::WorktreeTeardown::try_from(raw) {
        Ok(super::WorktreeTeardown::Run) => WorktreeTeardown::Run(command),
        Ok(super::WorktreeTeardown::Skip) => WorktreeTeardown::Skip,
        _ => WorktreeTeardown::IfApproved,
    }
}

/// The teardown's wire value and, for `Run`, the teardown the person saw.
pub(super) fn encode_worktree_teardown(
    teardown: &crate::protocol::WorktreeTeardown,
) -> (i32, Option<String>) {
    use crate::protocol::WorktreeTeardown;
    let (value, command) = match teardown {
        WorktreeTeardown::IfApproved => (super::WorktreeTeardown::IfApproved, None),
        WorktreeTeardown::Run(command) => (super::WorktreeTeardown::Run, command.clone()),
        WorktreeTeardown::Skip => (super::WorktreeTeardown::Skip, None),
    };
    (value as i32, command)
}

/// Unspecified and any value this build does not know are `Other`.
pub(super) fn decode_layout_rejection(raw: i32) -> crate::protocol::LayoutRejection {
    match super::LayoutRejection::try_from(raw) {
        Ok(super::LayoutRejection::TeardownFailed) => {
            crate::protocol::LayoutRejection::TeardownFailed
        }
        _ => crate::protocol::LayoutRejection::Other,
    }
}

pub(super) fn encode_layout_rejection(kind: crate::protocol::LayoutRejection) -> i32 {
    (match kind {
        crate::protocol::LayoutRejection::Other => super::LayoutRejection::Unspecified,
        crate::protocol::LayoutRejection::TeardownFailed => super::LayoutRejection::TeardownFailed,
    }) as i32
}
