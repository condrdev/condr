//! Calls with a peer that predates them (ADR 0104), compat(0.3.3): a 0.3.3 Client's flat
//! request served as the Call it stands for and answered with its own reply, and a Call
//! sent to a 0.3.3 Server as its flat member, whose reply answers the Call. Delete this
//! module and the flat members once 0.3.3 no longer updates in place, but for a copy's
//! (`TerminalCommand::Copy` and `TerminalCopied`), which stay for 0.3.5, compat(0.3.5).

use super::*;

/// How a 0.3.3 Client's request is answered: its own reply, built from the outcome, or
/// nothing for a success it never heard.
pub(crate) struct Legacy(
    Box<dyn FnOnce(Result<Response, Failure>) -> Option<ServerMessage> + Send>,
);

pub(crate) fn legacy_answer(
    legacy: Legacy,
    outcome: Result<Response, Failure>,
) -> Option<ServerMessage> {
    (legacy.0)(outcome)
}

/// How a 0.3.3 Client's watch sends an update: as its own message.
pub(crate) struct LegacyWatch(fn(Response) -> Option<ServerMessage>);

pub(crate) fn watch_update(watch: &LegacyWatch, response: Response) -> Option<ServerMessage> {
    (watch.0)(response)
}

/// A 0.3.3 Client's Team log watches, one set that replaces the last (ADR 0082), as one
/// `WatchTeamLog` Call per Workspace, each update its `TeamLog` message. The Server ends
/// the watches the last set opened first.
pub fn accept_team_log_watches(
    workspaces: Vec<WorkspaceId>,
    sink: &Arc<dyn ReplySink>,
) -> Vec<InboundCall> {
    workspaces
        .into_iter()
        .map(|workspace_id| InboundCall {
            server_id: None,
            session_id: None,
            request: TeamRequest::WatchTeamLog(WorkspaceQuery { workspace_id }).into(),
            responder: Responder::legacy_watch(
                LegacyWatch(|response| match response {
                    Response::Team(TeamResponse::WatchTeamLog(update)) => {
                        Some(ServerMessage::TeamLog(update))
                    }
                    _ => None,
                }),
                Arc::clone(sink),
            ),
        })
        .collect()
}

/// A 0.3.3 Client's flat request as the Call it stands for, or the message back when it
/// is not one.
// The message goes back as it came, never copied, on the loop's every message.
#[allow(clippy::result_large_err)]
pub fn accept(
    message: ClientMessage,
    sink: &Arc<dyn ReplySink>,
) -> Result<InboundCall, ClientMessage> {
    let (server_id, session_id, request, legacy) = match message {
        ClientMessage::Workspace {
            server_id,
            session_id,
            request_id,
            workspace_id,
            request,
        } => {
            let (request, legacy) = accept_workspace(request_id, workspace_id, request);
            (Some(server_id), Some(session_id), request, legacy)
        }
        // It has no reply: a refusal is an error that names no request.
        ClientMessage::RefreshWorkspace {
            server_id,
            session_id,
            workspace_id,
        } => (
            Some(server_id),
            Some(session_id),
            FilesRequest::RefreshWorkspace(RefreshWorkspace { workspace_id }).into(),
            legacy(|outcome| {
                outcome.err().map(|failure| ServerMessage::Error {
                    message: failure.message,
                })
            }),
        ),
        // The Server's own requests name no Session.
        ClientMessage::ServerAdmin { server_id, command } => (
            Some(server_id),
            None,
            accept_admin(command),
            legacy(admin_answer),
        ),
        ClientMessage::SetServerSettings { server_id, setting } => (
            Some(server_id),
            None,
            AdminRequest::SetServerSetting(SetServerSettings { setting }).into(),
            legacy(admin_answer),
        ),
        ClientMessage::StopServer { server_id } => (
            Some(server_id),
            None,
            AdminRequest::StopServer(()).into(),
            legacy(admin_answer),
        ),
        // The Server's Tasks name no Session.
        ClientMessage::Task {
            server_id,
            request_id,
            command,
        } => (
            Some(server_id),
            None,
            command.into(),
            task_answer(request_id),
        ),
        // The Device's Teams name no Session.
        ClientMessage::Team {
            server_id,
            request_id,
            command,
        } => (
            Some(server_id),
            None,
            command.into(),
            team_answer(request_id),
        ),
        ClientMessage::Agent {
            server_id,
            session_id,
            command,
        } => (
            Some(server_id),
            Some(session_id),
            command.into(),
            legacy(agent_answer),
        ),
        // Its reply names the Server and Session, which a served request names too.
        ClientMessage::Layout {
            server_id,
            session_id,
            request_id,
            command,
        } => (
            Some(server_id),
            Some(session_id),
            LayoutRequest::ApplyLayout(command).into(),
            heard(move |outcome| {
                let applied = legacy_outcome(outcome, |response| match response {
                    Response::Layout(LayoutResponse::ApplyLayout(applied)) => Some(applied),
                    _ => None,
                });
                match applied {
                    Ok(LayoutApplied { sequence, result }) => ServerMessage::LayoutApplied {
                        server_id,
                        session_id,
                        request_id,
                        sequence,
                        result,
                    },
                    Err(failure) => ServerMessage::LayoutRejected {
                        server_id,
                        session_id,
                        request_id,
                        kind: if failure.is(kind::TEARDOWN_FAILED) {
                            LayoutRejection::TeardownFailed
                        } else {
                            LayoutRejection::Other
                        },
                        reason: failure.message,
                    },
                }
            }),
        ),
        // Its reply names only the Pane, and a refusal is an error that names no request.
        ClientMessage::ReadPane {
            server_id,
            session_id,
            pane_id,
            lines,
        } => (
            Some(server_id),
            Some(session_id),
            PaneRequest::ReadPane(ReadPane { pane_id, lines }).into(),
            heard(|outcome| {
                match legacy_outcome(outcome, |response| match response {
                    Response::Pane(PaneResponse::ReadPane(read)) => Some(read),
                    _ => None,
                }) {
                    Ok(PaneText { pane_id, text }) => ServerMessage::PaneText { pane_id, text },
                    Err(failure) => ServerMessage::Error {
                        message: failure.message,
                    },
                }
            }),
        ),
        // A 0.3.5 Client's copy, a terminal command then, compat(0.3.5). Its refusal is an
        // error that names no request.
        ClientMessage::Terminal {
            server_id,
            session_id,
            pane_id,
            command: TerminalCommand::Copy { selection },
        } => (
            Some(server_id),
            Some(session_id),
            PaneRequest::CopySelection(CopySelection { pane_id, selection }).into(),
            heard(|outcome| {
                match legacy_outcome(outcome, |response| match response {
                    Response::Pane(PaneResponse::CopySelection(copied)) => Some(copied),
                    _ => None,
                }) {
                    Ok(TerminalCopied { pane_id, text }) => {
                        ServerMessage::TerminalCopied { pane_id, text }
                    }
                    Err(failure) => ServerMessage::Error {
                        message: failure.message,
                    },
                }
            }),
        ),
        // The Root Directory chooser's look at the Server's machine names neither.
        ClientMessage::BrowseDirectory { request_id, path } => (
            None,
            None,
            FilesRequest::BrowseDirectory(BrowseDirectory { path }).into(),
            heard(move |outcome| ServerMessage::BrowsedDirectory {
                request_id,
                result: legacy_result(outcome, |response| match response {
                    Response::Files(FilesResponse::BrowseDirectory(browsed)) => Some(browsed),
                    _ => None,
                }),
            }),
        ),
        message => return Err(message),
    };
    Ok(InboundCall {
        server_id,
        session_id,
        request,
        responder: Responder::legacy(legacy, Arc::clone(sink)),
    })
}

fn accept_workspace(
    request_id: u64,
    workspace_id: WorkspaceId,
    request: WorkspaceRequest,
) -> (Request, Legacy) {
    match request {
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
            heard(move |outcome| ServerMessage::GitDiff {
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
            heard(move |outcome| ServerMessage::GitOldFile {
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
            heard(move |outcome| ServerMessage::GitLog {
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
            heard(move |outcome| ServerMessage::GitCommit {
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
            heard(move |outcome| ServerMessage::GitBranches {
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
            heard(move |outcome| ServerMessage::GitCommitBranches {
                request_id,
                workspace_id,
                commit,
                result: legacy_result(outcome, |response| match response {
                    Response::Git(GitResponse::GetGitCommitBranches(names)) => Some(names),
                    _ => None,
                }),
            }),
        ),
        WorkspaceRequest::ListDirectory { path } => (
            FilesRequest::ListDirectory(PathRequest {
                workspace_id,
                path: path.clone(),
            })
            .into(),
            heard(move |outcome| ServerMessage::Directory {
                request_id,
                workspace_id,
                path,
                result: legacy_result(outcome, |response| match response {
                    Response::Files(FilesResponse::ListDirectory(listing)) => Some(listing),
                    _ => None,
                }),
            }),
        ),
        WorkspaceRequest::ReadFile { path } => (
            FilesRequest::ReadFile(PathRequest {
                workspace_id,
                path: path.clone(),
            })
            .into(),
            heard(move |outcome| ServerMessage::FileContent {
                request_id,
                workspace_id,
                path,
                result: legacy_result(outcome, |response| match response {
                    Response::Files(FilesResponse::ReadFile(content)) => Some(content),
                    _ => None,
                }),
            }),
        ),
        // Its reply tells a conflict, a refused name and a failure apart by variant.
        WorkspaceRequest::MutateFile { mutation } => (
            FilesRequest::MutateFile(FileMutationRequest {
                workspace_id,
                mutation,
            })
            .into(),
            heard(move |outcome| ServerMessage::FileMutated {
                request_id,
                workspace_id,
                result: legacy_outcome(outcome, |response| match response {
                    Response::Files(FilesResponse::MutateFile(done)) => Some(done),
                    _ => None,
                })
                .into(),
            }),
        ),
        // A setup's status has no failure: a refused one has no setup.
        WorkspaceRequest::WorktreeSetupStatus => (
            WorktreeRequest::GetWorktreeSetupStatus(WorkspaceQuery { workspace_id }).into(),
            heard(move |outcome| ServerMessage::WorktreeSetupStatus {
                request_id,
                workspace_id,
                status: legacy_result(outcome, |response| match response {
                    Response::Worktree(WorktreeResponse::GetWorktreeSetupStatus(status)) => {
                        Some(status)
                    }
                    _ => None,
                })
                .ok()
                .flatten(),
            }),
        ),
        WorkspaceRequest::WorktreeRemoval => (
            WorktreeRequest::PreviewWorktreeRemoval(WorkspaceQuery { workspace_id }).into(),
            heard(move |outcome| ServerMessage::WorktreeRemoval {
                request_id,
                workspace_id,
                result: legacy_result(outcome, |response| match response {
                    Response::Worktree(WorktreeResponse::PreviewWorktreeRemoval(preview)) => {
                        Some(preview)
                    }
                    _ => None,
                }),
            }),
        ),
        WorkspaceRequest::RepositorySettings => (
            RepositoryRequest::GetRepositorySettings(WorkspaceQuery { workspace_id }).into(),
            repository_settings_answer(request_id, workspace_id),
        ),
        WorkspaceRequest::SaveRepositorySettings {
            setup,
            teardown,
            include,
        } => (
            RepositoryRequest::SaveRepositorySettings(SaveRepositorySettings {
                workspace_id,
                setup,
                teardown,
                include,
            })
            .into(),
            repository_settings_answer(request_id, workspace_id),
        ),
        WorkspaceRequest::SaveRunConfigurations {
            configurations,
            renamed,
        } => (
            RepositoryRequest::SaveRunConfigurations(SaveRunConfigurations {
                workspace_id,
                configurations,
                renamed,
            })
            .into(),
            repository_settings_answer(request_id, workspace_id),
        ),
    }
}

/// Repository Settings' one reply, whichever of its three requests it answers.
fn repository_settings_answer(request_id: u64, workspace_id: WorkspaceId) -> Legacy {
    heard(move |outcome| ServerMessage::RepositorySettings {
        request_id,
        workspace_id,
        result: legacy_result(outcome, |response| match response {
            Response::Repository(
                RepositoryResponse::GetRepositorySettings(settings)
                | RepositoryResponse::SaveRepositorySettings(settings)
                | RepositoryResponse::SaveRunConfigurations(settings),
            ) => Some(settings),
            _ => None,
        }),
    })
}

fn accept_admin(command: ServerAdminCommand) -> Request {
    match command {
        ServerAdminCommand::Status => AdminRequest::GetServerStatus(()),
        ServerAdminCommand::SaveListen { address } => {
            AdminRequest::SaveListen(SaveListen { address })
        }
        ServerAdminCommand::SaveP2p { enabled } => AdminRequest::SaveP2p(SaveP2p { enabled }),
        ServerAdminCommand::Restart => AdminRequest::RestartServer(()),
        ServerAdminCommand::Clients => AdminRequest::ListClients(()),
        ServerAdminCommand::Invite => AdminRequest::CreateInvite(()),
        ServerAdminCommand::Revoke { key } => AdminRequest::RevokeDevice(RevokeDevice { key }),
    }
    .into()
}

/// A 0.3.3 Client heard `ServerAdmin` or a bare `Error`; a setting stored, or a stop or
/// restart, which `ServerStopping` follows, it heard nothing for.
fn admin_answer(outcome: Result<Response, Failure>) -> Option<ServerMessage> {
    let response = match outcome {
        Ok(Response::Admin(response)) => response,
        // A Respond answers only as its own method.
        Ok(_) => return admin_answer(Err(Failure::internal())),
        Err(failure) => {
            return Some(ServerMessage::Error {
                message: failure.message,
            });
        }
    };
    Some(ServerMessage::ServerAdmin(match response {
        AdminResponse::GetServerStatus(status) => ServerAdminResponse::Status(status),
        AdminResponse::SaveListen(saved) => ServerAdminResponse::ListenSaved(saved),
        AdminResponse::SaveP2p(saved) => ServerAdminResponse::P2pSaved(saved),
        AdminResponse::ListClients(clients) => ServerAdminResponse::Clients(clients),
        AdminResponse::CreateInvite(invite) => ServerAdminResponse::Invite(invite),
        AdminResponse::RevokeDevice(revoked) => ServerAdminResponse::Revoked(revoked),
        AdminResponse::RestartServer(())
        | AdminResponse::SetServerSetting(())
        | AdminResponse::StopServer(())
        | AdminResponse::GetPeerPath(_)
        | AdminResponse::GetMachineStatus(_) => return None,
    }))
}

/// A 0.3.3 Client heard `Task`, its error a Task's code, message and a Start's `step`; a
/// Server without Tasks refused it with the frozen bare error, as one that predates them.
fn task_answer(request_id: u64) -> Legacy {
    legacy(move |outcome| {
        let result = match outcome {
            Ok(Response::Task(response)) => Ok(match response {
                TaskResponse::CreateTask(task)
                | TaskResponse::EditTask(task)
                | TaskResponse::ArchiveTask(task)
                | TaskResponse::RestoreTask(task)
                | TaskResponse::GetTask(task) => TaskReply::Task(task),
                TaskResponse::ListTasks(tasks) => TaskReply::Tasks(tasks),
                TaskResponse::StartTask(started) => TaskReply::Started(started),
                TaskResponse::DeleteTask(()) | TaskResponse::ReorderTask(()) => TaskReply::Done,
                // A watch has no flat `Task` member to come from.
                TaskResponse::WatchTasks(_) => return None,
            }),
            // A Respond answers only as its own method.
            Ok(_) => Err(Failure::internal()),
            Err(failure) if failure.is(kind::UNSUPPORTED) => {
                return Some(ServerMessage::Error {
                    message: failure.message,
                });
            }
            // It named another Server, which a Task request refused as invalid.
            Err(failure) if failure.is(kind::STALE_SESSION) => {
                Err(Failure::new(kind::INVALID_TASK, failure.message))
            }
            Err(failure) => Err(failure),
        };
        Some(ServerMessage::Task { request_id, result })
    })
}

/// A 0.3.3 Client heard `Team`, its error a Team's code and message, and an answer too big
/// for a frame as `internal_error`; a Server without Teams, or a request naming another
/// Server, it heard refused with the frozen bare error, as by one that predates Teams.
fn team_answer(request_id: u64) -> Legacy {
    legacy(move |outcome| {
        let result = match outcome {
            Ok(Response::Team(response)) => Ok(match response {
                TeamResponse::ListTeams(teams) => TeamReply::Teams(teams),
                TeamResponse::GetTeam(team) | TeamResponse::SetTeam(team) => TeamReply::Team(team),
                TeamResponse::DeleteTeam(())
                | TeamResponse::ActOnTeamRun(TeamRunResponse::Done) => TeamReply::Done,
                TeamResponse::StartTeam(started)
                | TeamResponse::ActOnTeamRun(TeamRunResponse::Member(started)) => {
                    TeamReply::Member(started)
                }
                TeamResponse::ActOnTeamRun(TeamRunResponse::Run(run)) => TeamReply::Run(run),
                TeamResponse::ActOnTeamRun(TeamRunResponse::Sent(sent)) => TeamReply::Sent(sent),
                TeamResponse::ActOnTeamRun(TeamRunResponse::Log(log)) => TeamReply::Log(log),
                // A watch has no flat `Team` member to come from.
                TeamResponse::WatchTeamLog(_) => return None,
            }),
            // A Respond answers only as its own method.
            Ok(_) => Err(Failure::internal()),
            Err(failure) if failure.is(kind::UNSUPPORTED) || failure.is(kind::STALE_SESSION) => {
                return Some(ServerMessage::Error {
                    message: UNSUPPORTED_REQUEST.into(),
                });
            }
            Err(failure) => Err(failure),
        };
        Some(ServerMessage::Team { request_id, result })
    })
}

/// A 0.3.3 Client heard `AgentResult`, which names no request, its error an Agent's code
/// and message, and an answer too big for a frame as `internal_error`; a request naming
/// another Server or Session it heard refused as invalid, as when the Server stops.
fn agent_answer(outcome: Result<Response, Failure>) -> Option<ServerMessage> {
    let result = match outcome {
        Ok(Response::Agent(response)) => Ok(match response {
            AgentResponse::ListAvailableAgents(installations) => {
                AgentReply::Available(installations)
            }
            AgentResponse::ListAgents(agents) => AgentReply::List(agents),
            AgentResponse::StartAgent(agent)
            | AgentResponse::PromptAgent(agent)
            | AgentResponse::WaitAgent(agent) => AgentReply::Ready(agent),
            AgentResponse::AgentHooks(report) => AgentReply::Hooks(report),
            // No 0.3.3 Client asks for it.
            AgentResponse::AgentSkill(_) | AgentResponse::SetAgentUnread(()) => return None,
        }),
        // A Respond answers only as its own method.
        Ok(_) => Err(Failure::internal()),
        Err(failure) if failure.is(kind::STALE_SESSION) => Err(Failure::new(
            kind::INVALID_AGENT_REQUEST,
            "unknown Server/Session or Server is stopping",
        )),
        Err(failure) => Err(failure),
    };
    Some(ServerMessage::AgentResult { result })
}

fn legacy(
    answer: impl FnOnce(Result<Response, Failure>) -> Option<ServerMessage> + Send + 'static,
) -> Legacy {
    Legacy(Box::new(answer))
}

/// A Workspace request's own reply, which a 0.3.3 Client always hears.
fn heard(
    answer: impl FnOnce(Result<Response, Failure>) -> ServerMessage + Send + 'static,
) -> Legacy {
    legacy(move |outcome| Some(answer(outcome)))
}

/// A 0.3.3 reply's `Result`, whose error is only the message.
fn legacy_result<T>(
    outcome: Result<Response, Failure>,
    pick: fn(Response) -> Option<T>,
) -> Result<T, String> {
    legacy_outcome(outcome, pick).map_err(|failure| failure.message)
}

/// The method's own response out of `outcome`.
fn legacy_outcome<T>(
    outcome: Result<Response, Failure>,
    pick: fn(Response) -> Option<T>,
) -> Result<T, Failure> {
    // A Respond answers only as its own method, so `pick` always finds it.
    outcome.and_then(|response| pick(response).ok_or_else(Failure::internal))
}

/// What a 0.3.3 Server takes for `call`: its flat member, with the Call's id as the
/// request's where it has one. `None`: a method that Server does not have.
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
    let request = match request {
        Request::Git(request) => request,
        Request::Files(request) => {
            return Some(files_request(id, server_id, session_id, request, workspace));
        }
        Request::Worktree(request) => return Some(worktree_request(request, workspace)),
        Request::Repository(request) => return Some(repository_request(request, workspace)),
        Request::Admin(request) => return admin_request(server_id, request),
        // A 0.3.3 Server sends its Tasks in the Session's events instead.
        Request::Task(TaskRequest::WatchTasks(())) => return None,
        Request::Task(command) => {
            return Some(ClientMessage::Task {
                server_id,
                request_id: id,
                command,
            });
        }
        // The Calls in flight send a 0.3.3 Server every Team log watch as one set: see
        // [`team_log_watch_set`].
        Request::Team(TeamRequest::WatchTeamLog(_)) => return None,
        Request::Team(command) => {
            return Some(ClientMessage::Team {
                server_id,
                request_id: id,
                command,
            });
        }
        // Nor Chats (ADR 0115).
        Request::Chat(_) => return None,
        // A 0.3.3 Server has no Condr Skill (ADR 0105) and marks nothing unread (ADR 0118).
        Request::Agent(AgentRequest::AgentSkill(_) | AgentRequest::SetAgentUnread(_)) => {
            return None;
        }
        // It carries no request id: its reply answers the oldest Call it can.
        Request::Agent(command) => {
            return Some(ClientMessage::Agent {
                server_id,
                session_id,
                command,
            });
        }
        Request::Layout(LayoutRequest::ApplyLayout(command)) => {
            return Some(ClientMessage::Layout {
                server_id,
                session_id,
                request_id: id,
                command,
            });
        }
        Request::Pane(PaneRequest::ReadPane(ReadPane { pane_id, lines })) => {
            return Some(ClientMessage::ReadPane {
                server_id,
                session_id,
                pane_id,
                lines,
            });
        }
        // All a Server up to 0.3.5 has, compat(0.3.5).
        Request::Pane(PaneRequest::CopySelection(CopySelection { pane_id, selection })) => {
            return Some(ClientMessage::Terminal {
                server_id,
                session_id,
                pane_id,
                command: TerminalCommand::Copy { selection },
            });
        }
        // No one flat member: `condr-client` types into such a Server, compat(0.3.5).
        Request::Pane(PaneRequest::SendInput(_)) => return None,
    };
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

/// A Workspace's flat member, made by `workspace`, `BrowseDirectory`, which names neither
/// the Server nor the Session, or `RefreshWorkspace`, which has no request id.
fn files_request(
    id: u64,
    server_id: ServerId,
    session_id: SessionId,
    request: FilesRequest,
    workspace: impl FnOnce(WorkspaceId, WorkspaceRequest) -> ClientMessage,
) -> ClientMessage {
    match request {
        FilesRequest::ListDirectory(PathRequest { workspace_id, path }) => {
            workspace(workspace_id, WorkspaceRequest::ListDirectory { path })
        }
        FilesRequest::ReadFile(PathRequest { workspace_id, path }) => {
            workspace(workspace_id, WorkspaceRequest::ReadFile { path })
        }
        FilesRequest::MutateFile(FileMutationRequest {
            workspace_id,
            mutation,
        }) => workspace(workspace_id, WorkspaceRequest::MutateFile { mutation }),
        FilesRequest::BrowseDirectory(BrowseDirectory { path }) => ClientMessage::BrowseDirectory {
            request_id: id,
            path,
        },
        FilesRequest::RefreshWorkspace(RefreshWorkspace { workspace_id }) => {
            ClientMessage::RefreshWorkspace {
                server_id,
                session_id,
                workspace_id,
            }
        }
    }
}

fn worktree_request(
    request: WorktreeRequest,
    workspace: impl FnOnce(WorkspaceId, WorkspaceRequest) -> ClientMessage,
) -> ClientMessage {
    match request {
        WorktreeRequest::GetWorktreeSetupStatus(WorkspaceQuery { workspace_id }) => {
            workspace(workspace_id, WorkspaceRequest::WorktreeSetupStatus)
        }
        WorktreeRequest::PreviewWorktreeRemoval(WorkspaceQuery { workspace_id }) => {
            workspace(workspace_id, WorkspaceRequest::WorktreeRemoval)
        }
    }
}

fn repository_request(
    request: RepositoryRequest,
    workspace: impl FnOnce(WorkspaceId, WorkspaceRequest) -> ClientMessage,
) -> ClientMessage {
    match request {
        RepositoryRequest::GetRepositorySettings(WorkspaceQuery { workspace_id }) => {
            workspace(workspace_id, WorkspaceRequest::RepositorySettings)
        }
        RepositoryRequest::SaveRepositorySettings(SaveRepositorySettings {
            workspace_id,
            setup,
            teardown,
            include,
        }) => workspace(
            workspace_id,
            WorkspaceRequest::SaveRepositorySettings {
                setup,
                teardown,
                include,
            },
        ),
        RepositoryRequest::SaveRunConfigurations(SaveRunConfigurations {
            workspace_id,
            configurations,
            renamed,
        }) => workspace(
            workspace_id,
            WorkspaceRequest::SaveRunConfigurations {
                configurations,
                renamed,
            },
        ),
    }
}

/// `ServerAdmin`, `SetServerSettings` or `StopServer`, which name only the Server. `None`:
/// a method that Server does not have.
fn admin_request(server_id: ServerId, request: AdminRequest) -> Option<ClientMessage> {
    let command = match request {
        AdminRequest::GetServerStatus(()) => ServerAdminCommand::Status,
        AdminRequest::SaveListen(SaveListen { address }) => {
            ServerAdminCommand::SaveListen { address }
        }
        AdminRequest::SaveP2p(SaveP2p { enabled }) => ServerAdminCommand::SaveP2p { enabled },
        AdminRequest::RestartServer(()) => ServerAdminCommand::Restart,
        AdminRequest::ListClients(()) => ServerAdminCommand::Clients,
        AdminRequest::CreateInvite(()) => ServerAdminCommand::Invite,
        AdminRequest::RevokeDevice(RevokeDevice { key }) => ServerAdminCommand::Revoke { key },
        AdminRequest::SetServerSetting(SetServerSettings { setting }) => {
            return Some(ClientMessage::SetServerSettings { server_id, setting });
        }
        AdminRequest::StopServer(()) => return Some(ClientMessage::StopServer { server_id }),
        AdminRequest::GetPeerPath(_) | AdminRequest::GetMachineStatus(()) => return None,
    };
    Some(ClientMessage::ServerAdmin { server_id, command })
}

/// A 0.3.3 Server's reply as the [`Reply`] to the Call it answers, or the message back
/// when it is not one: the Call whose id it carries, or for a `ServerAdmin` or
/// `AgentResult` answer or a Pane's text, which carry none, the oldest of its method that
/// `in_flight` finds, given each Call's id and request; an Agent's error, which names no
/// method, the oldest Agent Call. Its error is only a message, so its kind is
/// [`kind::REJECTED`], but for a file mutation's, whose variant names its kind, a Layout
/// rejection's, which names a failed teardown, and a Task's, a Team's or an Agent's, which
/// carries its code.
#[allow(clippy::result_large_err)]
pub fn reply(
    message: ServerMessage,
    in_flight: impl FnOnce(&dyn Fn(u64, &Request) -> bool) -> Option<u64>,
) -> Result<Reply, ServerMessage> {
    Ok(match message {
        ServerMessage::ServerAdmin(response) => {
            let answers: fn(&Request) -> bool = match &response {
                ServerAdminResponse::Status(_) => {
                    |request| matches!(request, Request::Admin(AdminRequest::GetServerStatus(_)))
                }
                ServerAdminResponse::ListenSaved(_) => {
                    |request| matches!(request, Request::Admin(AdminRequest::SaveListen(_)))
                }
                ServerAdminResponse::P2pSaved(_) => {
                    |request| matches!(request, Request::Admin(AdminRequest::SaveP2p(_)))
                }
                ServerAdminResponse::Clients(_) => {
                    |request| matches!(request, Request::Admin(AdminRequest::ListClients(_)))
                }
                ServerAdminResponse::Invite(_) => {
                    |request| matches!(request, Request::Admin(AdminRequest::CreateInvite(_)))
                }
                ServerAdminResponse::Revoked(_) => {
                    |request| matches!(request, Request::Admin(AdminRequest::RevokeDevice(_)))
                }
            };
            let Some(id) = in_flight(&|_, request| answers(request)) else {
                return Err(ServerMessage::ServerAdmin(response));
            };
            match response {
                ServerAdminResponse::Status(status) => legacy_reply(id, Ok(status)),
                ServerAdminResponse::ListenSaved(saved) => legacy_reply(id, Ok(saved)),
                ServerAdminResponse::P2pSaved(saved) => legacy_reply(id, Ok(saved)),
                ServerAdminResponse::Clients(clients) => legacy_reply(id, Ok(clients)),
                ServerAdminResponse::Invite(invite) => legacy_reply(id, Ok(invite)),
                ServerAdminResponse::Revoked(revoked) => legacy_reply(id, Ok(revoked)),
            }
        }
        // That Server answers an Agent's requests in the order asked, but for a start and
        // the waits, which no Client asks alongside another.
        ServerMessage::AgentResult { result } => {
            let answers: fn(&Request) -> bool = match &result {
                Ok(AgentReply::Available(_)) => |request| {
                    matches!(
                        request,
                        Request::Agent(AgentRequest::ListAvailableAgents(_))
                    )
                },
                Ok(AgentReply::List(_)) => {
                    |request| matches!(request, Request::Agent(AgentRequest::ListAgents(_)))
                }
                Ok(AgentReply::Ready(_)) => |request| {
                    matches!(
                        request,
                        Request::Agent(
                            AgentRequest::StartAgent(_)
                                | AgentRequest::PromptAgent(_)
                                | AgentRequest::WaitAgent(_)
                        )
                    )
                },
                Ok(AgentReply::Hooks(_)) => {
                    |request| matches!(request, Request::Agent(AgentRequest::AgentHooks(_)))
                }
                Err(_) => |request| matches!(request, Request::Agent(_)),
            };
            let Some(id) = in_flight(&|_, request| answers(request)) else {
                return Err(ServerMessage::AgentResult { result });
            };
            match result {
                Ok(AgentReply::Available(installations)) => answered(id, Ok(installations)),
                Ok(AgentReply::List(agents)) => answered(id, Ok(agents)),
                Ok(AgentReply::Ready(agent)) => answered(id, Ok(agent)),
                Ok(AgentReply::Hooks(report)) => answered(id, Ok(report)),
                Err(failure) => answered::<()>(id, Err(failure)),
            }
        }
        // Its rejection's kind names a failed teardown.
        ServerMessage::LayoutApplied {
            request_id,
            sequence,
            result,
            ..
        } => answered(request_id, Ok(LayoutApplied { sequence, result })),
        ServerMessage::LayoutRejected {
            request_id,
            reason,
            kind: rejection,
            ..
        } => answered::<LayoutApplied>(
            request_id,
            Err(Failure::new(
                match rejection {
                    LayoutRejection::TeardownFailed => kind::TEARDOWN_FAILED,
                    LayoutRejection::Other => kind::REJECTED,
                },
                reason,
            )),
        ),
        // It names only the Pane: the oldest read of that Pane.
        ServerMessage::PaneText { pane_id, text } => {
            let read = in_flight(
                &|_, request| matches!(request, Request::Pane(PaneRequest::ReadPane(read)) if read.pane_id == pane_id),
            );
            match read {
                Some(id) => answered(id, Ok(PaneText { pane_id, text })),
                None => return Err(ServerMessage::PaneText { pane_id, text }),
            }
        }
        // A Server up to 0.3.5 names only the Pane: the oldest copy of that Pane,
        // compat(0.3.5). One it refused stays in flight, since its bare error may be any
        // input's, and the Pane's next text answers it.
        ServerMessage::TerminalCopied { pane_id, text } => {
            let copy = in_flight(
                &|_, request| matches!(request, Request::Pane(PaneRequest::CopySelection(copy)) if copy.pane_id == pane_id),
            );
            match copy {
                Some(id) => answered(id, Ok(TerminalCopied { pane_id, text })),
                None => return Err(ServerMessage::TerminalCopied { pane_id, text }),
            }
        }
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
        ServerMessage::Directory {
            request_id, result, ..
        } => legacy_reply(request_id, result),
        ServerMessage::FileContent {
            request_id, result, ..
        } => legacy_reply(request_id, result),
        ServerMessage::FileMutated {
            request_id, result, ..
        } => answered(
            request_id,
            Result::<FileMutationDone, Failure>::from(result),
        ),
        ServerMessage::BrowsedDirectory { request_id, result } => legacy_reply(request_id, result),
        ServerMessage::WorktreeSetupStatus {
            request_id, status, ..
        } => answered(request_id, Ok(status)),
        ServerMessage::WorktreeRemoval {
            request_id, result, ..
        } => legacy_reply(request_id, result),
        // Whichever of Repository Settings' three requests it answers, by its id.
        ServerMessage::RepositorySettings {
            request_id, result, ..
        } => legacy_reply(request_id, result),
        // Its error carries the Task's code as its kind, and a Start's `step`.
        ServerMessage::Task { request_id, result } => match result {
            Ok(TaskReply::Task(task)) => answered(request_id, Ok(task)),
            Ok(TaskReply::Tasks(tasks)) => answered(request_id, Ok(tasks)),
            Ok(TaskReply::Started(started)) => answered(request_id, Ok(started)),
            Ok(TaskReply::Done) => answered(request_id, Ok(())),
            Err(failure) => answered::<()>(request_id, Err(failure)),
        },
        // Its error carries the Team's code as its kind. A Done or a Member answers a run's
        // action as that action's response, and another method as its own.
        ServerMessage::Team { request_id, result } => {
            let run = in_flight(&|id, request| {
                id == request_id && matches!(request, Request::Team(TeamRequest::ActOnTeamRun(_)))
            })
            .is_some();
            match result {
                Ok(TeamReply::Teams(teams)) => answered(request_id, Ok(teams)),
                Ok(TeamReply::Team(team)) => answered(request_id, Ok(team)),
                Ok(TeamReply::Done) if run => answered(request_id, Ok(TeamRunResponse::Done)),
                Ok(TeamReply::Done) => answered(request_id, Ok(())),
                Ok(TeamReply::Member(started)) if run => {
                    answered(request_id, Ok(TeamRunResponse::Member(started)))
                }
                Ok(TeamReply::Member(started)) => answered(request_id, Ok(started)),
                Ok(TeamReply::Run(status)) => {
                    answered(request_id, Ok(TeamRunResponse::Run(status)))
                }
                Ok(TeamReply::Sent(sent)) => answered(request_id, Ok(TeamRunResponse::Sent(sent))),
                Ok(TeamReply::Log(log)) => answered(request_id, Ok(TeamRunResponse::Log(log))),
                Err(failure) => answered::<()>(request_id, Err(failure)),
            }
        }
        // It names only the Workspace: that Workspace's watch, which goes on.
        ServerMessage::TeamLog(update) => {
            let workspace = update.workspace;
            let watch = in_flight(
                &|_, request| matches!(request, Request::Team(TeamRequest::WatchTeamLog(query)) if query.workspace_id == workspace),
            );
            match watch {
                Some(id) => Reply {
                    more: true,
                    ..answered(id, Ok(update))
                },
                None => return Err(ServerMessage::TeamLog(update)),
            }
        }
        message => return Err(message),
    })
}

/// Whether `request` is a Team log watch, which a 0.3.3 Server takes as one set.
pub fn watches_team_log(request: &Request) -> bool {
    matches!(request, Request::Team(TeamRequest::WatchTeamLog(_)))
}

/// What a 0.3.3 Server is sent whenever a Team log watch opens or ends: the Workspaces of
/// every one in `in_flight`, as the one set that replaces the last.
pub fn team_log_watch_set<'a>(in_flight: impl Iterator<Item = &'a Request>) -> ClientMessage {
    ClientMessage::WatchTeamLog {
        workspaces: in_flight
            .filter_map(|request| match request {
                Request::Team(TeamRequest::WatchTeamLog(query)) => Some(query.workspace_id),
                _ => None,
            })
            .collect(),
    }
}

fn legacy_reply<T: CallPayload>(id: u64, result: Result<T, String>) -> Reply {
    answered(
        id,
        result.map_err(|message| Failure::new(kind::REJECTED, message)),
    )
}

fn answered<T: CallPayload>(id: u64, outcome: Result<T, Failure>) -> Reply {
    Reply::last(
        id,
        outcome.and_then(|response| {
            encode_payload(&response)
                .map(EncodedPayload)
                .map_err(|error| Failure::new(kind::UNDECODABLE, error))
        }),
    )
}

/// Whether a Server that answers Calls but does not name `request`'s method takes its flat
/// member: a copy, which became a Call after 0.3.5, compat(0.3.5). Any other it does not
/// serve in either form, as a Server built without Tasks.
pub fn flat_beside_calls(request: &Request) -> bool {
    matches!(request, Request::Pane(PaneRequest::CopySelection(_)))
}

/// Whether a 0.3.3 Server's `ServerStopping` answers `request`: that Server says it
/// instead of answering a stop or a restart, and closes the connection after a stop.
pub fn answered_by_stopping(request: &Request) -> bool {
    matches!(
        request,
        Request::Admin(AdminRequest::StopServer(()) | AdminRequest::RestartServer(()))
    )
}

/// Whether a 0.3.3 Server answers `request` with nothing once it did it: a stored setting
/// comes back only as `ServerSettingsChanged`, so no Call waits on it.
pub fn answered_by_nothing(request: &Request) -> bool {
    matches!(request, Request::Admin(AdminRequest::SetServerSetting(_)))
}

/// Whether a 0.3.3 Server's bare error may answer `request`: that Server refuses an admin
/// command and a Pane's read with one that names no request.
pub fn refused_bare(request: &Request) -> bool {
    matches!(
        request,
        Request::Admin(_) | Request::Pane(PaneRequest::ReadPane(_))
    )
}

/// Whether a bare [`UNSUPPORTED_REQUEST`] error may answer `request`: a 0.3.0 Server
/// refuses a request it lacks with one that names no request, and it lacks the change
/// marks' old side (ADR 0050), Tasks (ADR 0068) and Teams (ADR 0082), compat(0.3.0); a
/// 0.3.3 Server built without Tasks and Teams refuses theirs alike, and a Team request
/// naming another Server.
pub fn refused_by_name(request: &Request) -> bool {
    matches!(
        request,
        Request::Git(GitRequest::GetGitOldFile(_)) | Request::Task(_) | Request::Team(_)
    )
}
