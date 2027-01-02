use super::*;
use condr_core::protocol::{
    AgentResponse, RefreshWorkspace, SaveRepositorySettings, SaveRunConfigurations, TaskResponse,
    TeamResponse, WorkspaceQuery,
};

impl Condr {
    pub(super) fn handle_incoming(
        &mut self,
        key: ConnectionKey,
        generation: u64,
        incoming: Incoming,
        cx: &mut Context<Self>,
    ) -> IncomingEffect {
        let effect = self.apply_incoming(key, generation, incoming, cx);
        if effect.notify || effect.rebuild || effect.rebuild_active {
            self.unfold_needs_you_for_arrivals(cx);
        }
        effect
    }

    /// A Call's answer (ADR 0104), to the feature that asked.
    fn call_answered(
        &mut self,
        key: ConnectionKey,
        index: usize,
        answer: Answer,
        cx: &mut Context<Self>,
    ) -> IncomingEffect {
        let message = |failure: condr_core::protocol::Failure| failure.message;
        match answer {
            Answer::GetGitDiff {
                id,
                request,
                outcome,
            } => {
                if !self.connections[index].diffs.diff_answered(
                    id,
                    request.workspace_id,
                    request.path,
                    outcome.map_err(message),
                ) {
                    return IncomingEffect::default();
                }
                IncomingEffect {
                    rebuild: self.presents(key),
                    notify: true,
                    ..IncomingEffect::default()
                }
            }
            // An older Server refusing the change marks' request: nobody asked for the marks,
            // so nothing is reported, and the strip they kept goes (ADR 0050).
            Answer::GetGitOldFile {
                outcome: Err(failure),
                ..
            } if failure.is(condr_core::protocol::kind::UNSUPPORTED) => {
                self.connections[index].diffs.refused_old_file();
                IncomingEffect {
                    rebuild: self.presents(key),
                    ..IncomingEffect::default()
                }
            }
            Answer::GetGitOldFile {
                id,
                request,
                outcome,
            } => {
                if !self.connections[index].diffs.old_file_answered(
                    request.workspace_id,
                    &request.path,
                    id,
                    outcome.map_err(message),
                ) {
                    return IncomingEffect::default();
                }
                IncomingEffect {
                    rebuild: self.presents(key),
                    ..IncomingEffect::default()
                }
            }
            Answer::GetGitLog { id, outcome, .. } => IncomingEffect {
                notify: self.connections[index]
                    .git_log
                    .log_answered(id, outcome.map_err(message)),
                ..IncomingEffect::default()
            },
            Answer::GetGitCommit {
                id,
                request,
                outcome,
            } => {
                if !self.connections[index].git_log.commit_answered(
                    (request.workspace_id, request.commit),
                    id,
                    outcome.map_err(message),
                ) {
                    return IncomingEffect::default();
                }
                // A Diff Pane on this commit takes its status and message from it.
                IncomingEffect {
                    rebuild: self.presents(key),
                    notify: true,
                    ..IncomingEffect::default()
                }
            }
            Answer::GetGitBranches { id, outcome, .. } => IncomingEffect {
                notify: self.land_branches(key, id, outcome.map_err(message), cx),
                ..IncomingEffect::default()
            },
            Answer::GetGitCommitBranches {
                id,
                request,
                outcome,
            } => IncomingEffect {
                notify: self.connections[index].git_log.commit_branches_answered(
                    (request.workspace_id, request.commit),
                    id,
                    outcome.map_err(message),
                ),
                ..IncomingEffect::default()
            },
            Answer::ListDirectory {
                id,
                request,
                outcome,
            } => {
                if !self.connections[index].files.directory_answered(
                    request.workspace_id,
                    request.path,
                    id,
                    outcome.map_err(message),
                ) {
                    return IncomingEffect::default();
                }
                IncomingEffect {
                    notify: true,
                    ..IncomingEffect::default()
                }
            }
            Answer::ReadFile {
                id,
                request,
                outcome,
            } => {
                if !self.connections[index].files.file_answered(
                    request.workspace_id,
                    request.path,
                    id,
                    outcome.map_err(message),
                ) {
                    return IncomingEffect::default();
                }
                IncomingEffect {
                    rebuild: self.presents(key),
                    notify: true,
                    ..IncomingEffect::default()
                }
            }
            // The features tell a conflict, a refused name and a failure apart by result.
            Answer::MutateFile { id, outcome, .. } => {
                self.file_mutated(key, id, outcome.into(), cx);
                IncomingEffect {
                    notify: true,
                    ..IncomingEffect::default()
                }
            }
            Answer::BrowseDirectory { id, outcome, .. } => {
                self.browsed_directory_answered(key, id, outcome.map_err(message), cx);
                IncomingEffect {
                    notify: true,
                    ..IncomingEffect::default()
                }
            }
            Answer::PreviewWorktreeRemoval { id, outcome, .. } => IncomingEffect {
                notify: self.land_worktree_removal(key, id, outcome.map_err(message)),
                ..IncomingEffect::default()
            },
            // Repository Settings' answers land alike, whichever of its requests asked.
            Answer::GetRepositorySettings {
                id,
                request: WorkspaceQuery { workspace_id },
                outcome,
            }
            | Answer::SaveRepositorySettings {
                id,
                request: SaveRepositorySettings { workspace_id, .. },
                outcome,
            }
            | Answer::SaveRunConfigurations {
                id,
                request: SaveRunConfigurations { workspace_id, .. },
                outcome,
            } => IncomingEffect {
                notify: self.repository_settings_answered(
                    key,
                    id,
                    workspace_id,
                    outcome.map_err(message),
                    cx,
                ),
                ..IncomingEffect::default()
            },
            Answer::RefreshWorkspace {
                request: RefreshWorkspace { workspace_id },
                outcome,
                ..
            } => IncomingEffect {
                notify: self.refresh_answered(key, workspace_id, outcome, cx),
                ..IncomingEffect::default()
            },
            // Only the CLI asks how a setup stands.
            Answer::GetWorktreeSetupStatus { .. } => IncomingEffect::default(),
            Answer::GetServerStatus { outcome, .. } => {
                self.admin_answered(index, outcome.map(AdminResponse::GetServerStatus), cx)
            }
            Answer::SaveListen { outcome, .. } => {
                self.admin_answered(index, outcome.map(AdminResponse::SaveListen), cx)
            }
            Answer::SaveP2p { outcome, .. } => {
                self.admin_answered(index, outcome.map(AdminResponse::SaveP2p), cx)
            }
            Answer::RestartServer { outcome, .. } => {
                self.admin_answered(index, outcome.map(AdminResponse::RestartServer), cx)
            }
            Answer::ListClients { outcome, .. } => {
                self.admin_answered(index, outcome.map(AdminResponse::ListClients), cx)
            }
            Answer::CreateInvite { outcome, .. } => {
                self.admin_answered(index, outcome.map(AdminResponse::CreateInvite), cx)
            }
            Answer::RevokeDevice { outcome, .. } => {
                self.admin_answered(index, outcome.map(AdminResponse::RevokeDevice), cx)
            }
            Answer::SetServerSetting {
                request, outcome, ..
            } => {
                self.setting_answered(key, &request.setting, outcome, cx);
                IncomingEffect {
                    notify: true,
                    ..IncomingEffect::default()
                }
            }
            // Asked again and again while something shows it, so a refusal is no toast.
            Answer::GetPeerPath {
                request, outcome, ..
            } => {
                self.peer_path_answered(request.device, outcome.ok().flatten());
                IncomingEffect {
                    notify: true,
                    ..IncomingEffect::default()
                }
            }
            Answer::GetMachineStatus { outcome, .. } => {
                self.machine_answered(index, outcome.ok());
                IncomingEffect {
                    notify: true,
                    ..IncomingEffect::default()
                }
            }
            Answer::StopServer { outcome, .. } => {
                self.admin_answered(index, outcome.map(AdminResponse::StopServer), cx)
            }
            Answer::CreateTask { id, outcome, .. } => {
                self.task_call_answered(key, id, outcome.map(TaskResponse::CreateTask), cx)
            }
            Answer::EditTask { id, outcome, .. } => {
                self.task_call_answered(key, id, outcome.map(TaskResponse::EditTask), cx)
            }
            Answer::DeleteTask { id, outcome, .. } => {
                self.task_call_answered(key, id, outcome.map(TaskResponse::DeleteTask), cx)
            }
            Answer::ArchiveTask { id, outcome, .. } => {
                self.task_call_answered(key, id, outcome.map(TaskResponse::ArchiveTask), cx)
            }
            Answer::RestoreTask { id, outcome, .. } => {
                self.task_call_answered(key, id, outcome.map(TaskResponse::RestoreTask), cx)
            }
            Answer::ReorderTask { id, outcome, .. } => {
                self.task_call_answered(key, id, outcome.map(TaskResponse::ReorderTask), cx)
            }
            Answer::GetTask { id, outcome, .. } => {
                self.task_call_answered(key, id, outcome.map(TaskResponse::GetTask), cx)
            }
            Answer::ListTasks { id, outcome, .. } => {
                self.task_call_answered(key, id, outcome.map(TaskResponse::ListTasks), cx)
            }
            Answer::StartTask { id, outcome, .. } => {
                self.task_call_answered(key, id, outcome.map(TaskResponse::StartTask), cx)
            }
            Answer::WatchTasks { id, outcome, .. } => {
                self.tasks_watch_answered(index, id, outcome, cx)
            }
            Answer::ListTeams { id, outcome, .. } => {
                self.team_call_answered(key, id, outcome.map(TeamResponse::ListTeams), cx)
            }
            Answer::GetTeam { id, outcome, .. } => {
                self.team_call_answered(key, id, outcome.map(TeamResponse::GetTeam), cx)
            }
            Answer::SetTeam { id, outcome, .. } => {
                self.team_call_answered(key, id, outcome.map(TeamResponse::SetTeam), cx)
            }
            Answer::DeleteTeam { id, outcome, .. } => {
                self.team_call_answered(key, id, outcome.map(TeamResponse::DeleteTeam), cx)
            }
            Answer::GetChatOffer { id, outcome, .. } => {
                self.offer_answered(key, id, outcome);
                IncomingEffect {
                    notify: true,
                    ..IncomingEffect::default()
                }
            }
            Answer::StartGroup { id, outcome, .. } => IncomingEffect {
                notify: self.group_started(key, id, outcome, cx),
                ..IncomingEffect::default()
            },
            // As a Chat's, each has its own view.
            Answer::WatchGroup {
                id,
                request,
                outcome,
            } => {
                self.group_updated(key, id, request, outcome, cx);
                IncomingEffect::default()
            }
            Answer::GetGroupEntries {
                request, outcome, ..
            } => {
                self.group_page_answered(key, request, outcome, cx);
                IncomingEffect::default()
            }
            Answer::SendGroupMessage {
                request, outcome, ..
            } => {
                self.group_message_answered(key, request, outcome, cx);
                IncomingEffect::default()
            }
            Answer::TakeBackGroupMessage {
                request, outcome, ..
            } => {
                self.group_message_taken_back(key, request, outcome, cx);
                IncomingEffect::default()
            }
            // Only the CLI asks for a group's state.
            Answer::GetGroup { .. } => IncomingEffect::default(),
            Answer::AddGroupMember { outcome, .. } => {
                self.chat_done(outcome.map(|_| ()), cx);
                IncomingEffect::default()
            }
            Answer::RemoveGroupMember { outcome, .. }
            | Answer::StopGroup { outcome, .. }
            | Answer::ContinueGroup { outcome, .. } => {
                self.chat_done(outcome, cx);
                IncomingEffect::default()
            }
            // The GUI asks about hooks and the Skill and, for a Task's Start, the Agents on PATH
            // (ADR 0068).
            Answer::ListAvailableAgents { id, outcome, .. } => self.agent_call_answered(
                index,
                id,
                outcome.map(AgentResponse::ListAvailableAgents),
                cx,
            ),
            Answer::ListAgents { id, outcome, .. } => {
                self.agent_call_answered(index, id, outcome.map(AgentResponse::ListAgents), cx)
            }
            Answer::StartAgent { id, outcome, .. } => {
                self.agent_call_answered(index, id, outcome.map(AgentResponse::StartAgent), cx)
            }
            Answer::PromptAgent { id, outcome, .. } => {
                self.agent_call_answered(index, id, outcome.map(AgentResponse::PromptAgent), cx)
            }
            Answer::WaitAgent { id, outcome, .. } => {
                self.agent_call_answered(index, id, outcome.map(AgentResponse::WaitAgent), cx)
            }
            Answer::AgentHooks { id, outcome, .. } => {
                self.agent_call_answered(index, id, outcome.map(AgentResponse::AgentHooks), cx)
            }
            Answer::AgentSkill { id, outcome, .. } => {
                self.agent_call_answered(index, id, outcome.map(AgentResponse::AgentSkill), cx)
            }
            Answer::SetAgentUnread { id, outcome, .. } => {
                self.agent_call_answered(index, id, outcome.map(AgentResponse::SetAgentUnread), cx)
            }
            Answer::OpenChat {
                request, outcome, ..
            } => {
                self.chat_opened(key, request.place, outcome, cx);
                IncomingEffect::default()
            }
            Answer::ForkChat { outcome, .. } => {
                self.chat_forked(key, outcome, cx);
                IncomingEffect::default()
            }
            Answer::OpenConversation { outcome, .. } => {
                self.conversation_opened(key, outcome, cx);
                IncomingEffect::default()
            }
            Answer::ListConversations { id, outcome, .. } => {
                self.conversations_listed(key, id, outcome, cx);
                IncomingEffect::default()
            }
            // Its own view draws what changed, and nothing else (ADR 0115).
            Answer::WatchChat {
                id,
                request,
                outcome,
            } => {
                self.chat_updated(key, id, request.pane, outcome, cx);
                IncomingEffect::default()
            }
            Answer::GetChatEntries {
                request, outcome, ..
            } => {
                self.chat_page_answered(key, request, outcome, cx);
                IncomingEffect::default()
            }
            Answer::SendChatMessage {
                request, outcome, ..
            } => {
                self.chat_message_answered(key, request, outcome, cx);
                IncomingEffect::default()
            }
            Answer::TakeBackChatMessage {
                request, outcome, ..
            } => {
                self.chat_message_taken_back(key, request, outcome, cx);
                IncomingEffect::default()
            }
            Answer::GetChatRequest {
                request, outcome, ..
            } => {
                self.chat_request_part_answered(key, request, outcome, cx);
                IncomingEffect::default()
            }
            Answer::AnswerChatRequest {
                request, outcome, ..
            } => {
                self.chat_request_answered(key, request, outcome, cx);
                IncomingEffect::default()
            }
            Answer::SearchChatFiles {
                request, outcome, ..
            } => {
                self.chat_files_answered(key, request, outcome, cx);
                IncomingEffect::default()
            }
            Answer::ResendChatMessage { outcome, .. } => {
                self.chat_done(outcome.map(|_| ()), cx);
                IncomingEffect::default()
            }
            Answer::SteerChatMessage { outcome, .. }
            | Answer::InterruptChat { outcome, .. }
            | Answer::StopChatStep { outcome, .. }
            | Answer::ContinueChat { outcome, .. }
            | Answer::TrustChatFolder { outcome, .. }
            | Answer::SetChat { outcome, .. } => {
                self.chat_done(outcome, cx);
                IncomingEffect::default()
            }
            Answer::HandOver {
                id,
                request,
                outcome,
            } => {
                self.handed_over(key, id, request, outcome, cx);
                IncomingEffect::default()
            }
            // Only the CLI waits for a message or reads a Chat through a Call.
            Answer::WaitForChatMessage { .. }
            | Answer::GetChatTurns { .. }
            | Answer::ListChatRequests { .. } => IncomingEffect::default(),
            Answer::ApplyLayout { id, outcome, .. } => self.layout_answered(index, id, outcome, cx),
            // Only the CLI reads a Pane's text or types through a Call.
            Answer::ReadPane { .. } | Answer::SendInput { .. } => IncomingEffect::default(),
            Answer::CopySelection { id, outcome, .. } => {
                let quiet = self.connections[index].quiet_copies.remove(&id);
                match outcome {
                    Ok(copied) => {
                        if let Some(text) = copied.text {
                            self.selection_copied(text, quiet, cx);
                        }
                    }
                    Err(failure) => self.report_error(failure.message, cx),
                }
                IncomingEffect::default()
            }
        }
    }

    /// An Agent Call's answer, which Settings and a Task's Start take.
    fn agent_call_answered(
        &mut self,
        index: usize,
        id: u64,
        outcome: Result<AgentResponse, condr_core::protocol::Failure>,
        cx: &mut Context<Self>,
    ) -> IncomingEffect {
        IncomingEffect {
            notify: self.agent_answered(index, id, outcome, cx),
            ..IncomingEffect::default()
        }
    }

    /// A Team Call's answer, which the Experts page takes (ADR 0082).
    fn team_call_answered(
        &mut self,
        key: ConnectionKey,
        id: u64,
        outcome: Result<TeamResponse, condr_core::protocol::Failure>,
        cx: &mut Context<Self>,
    ) -> IncomingEffect {
        self.team_answered(key, id, outcome, cx);
        IncomingEffect {
            notify: true,
            ..IncomingEffect::default()
        }
    }

    /// A Task Call's answer, which the Tasks page takes (ADR 0068).
    fn task_call_answered(
        &mut self,
        key: ConnectionKey,
        id: u64,
        outcome: Result<TaskResponse, condr_core::protocol::Failure>,
        cx: &mut Context<Self>,
    ) -> IncomingEffect {
        self.task_answered(key, id, outcome, cx);
        IncomingEffect {
            notify: true,
            ..IncomingEffect::default()
        }
    }

    fn apply_incoming(
        &mut self,
        key: ConnectionKey,
        generation: u64,
        incoming: Incoming,
        cx: &mut Context<Self>,
    ) -> IncomingEffect {
        let Some(index) = self
            .connections
            .iter()
            .position(|connection| connection.key == key)
        else {
            return IncomingEffect::default();
        };
        if self.connections[index].connect_generation != generation {
            return IncomingEffect::default();
        }
        let message = match incoming {
            Incoming::Bootstrap(bootstrap) => {
                return self.bootstrap_received(key, index, bootstrap, cx);
            }
            Incoming::Message(message) => message,
            Incoming::Pong { nonce, at } => {
                let connection = &mut self.connections[index];
                connection.wake_probe = None;
                return IncomingEffect {
                    notify: connection.details.link.answered(nonce, at),
                    ..IncomingEffect::default()
                };
            }
            Incoming::Answer(answer) => return self.call_answered(key, index, answer, cx),
            // A Call sent without an id failed, such as a setting's: nothing waits on it.
            Incoming::Failure(failure) => {
                self.report_error(failure.message, cx);
                return IncomingEffect {
                    notify: true,
                    ..IncomingEffect::default()
                };
            }
            Incoming::TerminalResync => {
                let notify = self.connections[index].request_snapshot();
                return IncomingEffect {
                    notify,
                    ..IncomingEffect::default()
                };
            }
            Incoming::VisualReady(_) => return IncomingEffect::default(),
            Incoming::ImageSent(pane_id) => {
                return IncomingEffect {
                    notify: self.connections[index].pasting_images.remove(&pane_id),
                    ..IncomingEffect::default()
                };
            }
            Incoming::Disconnected(error) => return self.connection_lost(key, index, error, cx),
        };

        match message {
            ServerMessage::Unknown(unknown) => self.unknown_received(key, index, unknown),
            ServerMessage::Bootstrap(_)
            | ServerMessage::BootstrapBatch(_)
            | ServerMessage::TerminalFrameChunk(_) => {
                let notify = self.connections[index].request_snapshot();
                IncomingEffect {
                    notify,
                    ..IncomingEffect::default()
                }
            }
            ServerMessage::SnapshotRejected {
                server_id,
                session_id,
                reason,
            } => {
                let connection = &mut self.connections[index];
                let notify =
                    connection
                        .model
                        .snapshot_rejected(server_id, session_id, &reason, |message| {
                            connection.outbox.send(message)
                        });
                IncomingEffect {
                    notify,
                    ..IncomingEffect::default()
                }
            }
            ServerMessage::Event {
                server_id,
                session_id,
                sequence,
                event,
            } => self.session_event(index, (server_id, session_id), sequence, event, cx),
            ServerMessage::TerminalFrame(batch) => self.terminal_frames_received(index, batch, cx),
            ServerMessage::SubscriptionRejected {
                server_id,
                session_id,
                reason,
            } => {
                let connection = &mut self.connections[index];
                let notify = connection.model.subscription_rejected(
                    server_id,
                    session_id,
                    &reason,
                    |message| connection.outbox.send(message),
                );
                IncomingEffect {
                    notify,
                    ..IncomingEffect::default()
                }
            }
            ServerMessage::Error { message } => {
                self.report_error(message, cx);
                IncomingEffect {
                    notify: true,
                    ..IncomingEffect::default()
                }
            }
            // An older Server's answers to Calls, which condr-client turns into Answers, and
            // a Reply to no Call in flight.
            ServerMessage::LayoutApplied { .. }
            | ServerMessage::LayoutRejected { .. }
            | ServerMessage::PaneText { .. }
            | ServerMessage::TerminalCopied { .. }
            | ServerMessage::ServerAdmin(_)
            | ServerMessage::GitDiff { .. }
            | ServerMessage::GitOldFile { .. }
            | ServerMessage::GitLog { .. }
            | ServerMessage::GitCommit { .. }
            | ServerMessage::GitBranches { .. }
            | ServerMessage::GitCommitBranches { .. }
            | ServerMessage::Directory { .. }
            | ServerMessage::FileContent { .. }
            | ServerMessage::FileMutated { .. }
            | ServerMessage::BrowsedDirectory { .. }
            | ServerMessage::WorktreeSetupStatus { .. }
            | ServerMessage::WorktreeRemoval { .. }
            | ServerMessage::RepositorySettings { .. }
            | ServerMessage::Task { .. }
            | ServerMessage::Team { .. }
            | ServerMessage::AgentResult { .. }
            | ServerMessage::Reply(_) => IncomingEffect::default(),
            ServerMessage::WorktreeReady { copy_failures, .. } => {
                self.worktree_ready(copy_failures, cx);
                IncomingEffect::default()
            }
            ServerMessage::Notice { message } => {
                self.report_error(message, cx);
                IncomingEffect::default()
            }
            ServerMessage::TerminalClipboard { text, .. } => {
                self.write_terminal_copy(text, cx);
                IncomingEffect::default()
            }
            // Only the CLI asks for an overview.
            ServerMessage::Overview(_) | ServerMessage::OverviewTerminals { .. } => {
                IncomingEffect::default()
            }
            ServerMessage::ServerStopping => self.server_stopping(key, index, cx),
            ServerMessage::Subscribed {
                server_id,
                session_id,
                sequence,
            } => {
                let connection = &mut self.connections[index];
                let notify =
                    connection
                        .model
                        .subscribed(server_id, session_id, sequence, |message| {
                            connection.outbox.send(message)
                        });
                IncomingEffect {
                    notify,
                    ..IncomingEffect::default()
                }
            }
            // `Incoming::Pong` on this side.
            ServerMessage::Pong { .. } => IncomingEffect::default(),
        }
    }

    /// One Session event, in order: the model applies it, and what it changed goes to the
    /// feature it concerns.
    fn session_event(
        &mut self,
        index: usize,
        (server_id, session_id): (ServerId, SessionId),
        sequence: u64,
        event: SessionEvent,
        cx: &mut Context<Self>,
    ) -> IncomingEffect {
        let connection = &mut self.connections[index];
        let next =
            match connection
                .model
                .order_event(server_id, session_id, sequence, event, |message| {
                    connection.outbox.send(message)
                }) {
                EventOrder::Next(next) => next,
                EventOrder::Stale => return IncomingEffect::default(),
                EventOrder::Gap => {
                    return IncomingEffect {
                        notify: true,
                        ..IncomingEffect::default()
                    };
                }
            };
        let key = connection.key;
        // What a structure changes is what it shows, so that is noted before it applies.
        let shown_before = matches!(next.event(), SessionEvent::LayoutChanged { .. })
            .then(|| self.shown_layout(key, index));
        let in_front = self
            .terminal_input
            .focused
            .filter(|(focused_key, _)| *focused_key == key)
            // Marked unread while in front, it shows so there too (ADR 0118).
            .filter(|slot| {
                !matches!(next.event(), SessionEvent::AgentUnseenChanged { .. })
                    || self.terminal_input.kept_unread != Some(*slot)
            })
            .map(|(_, pane_id)| pane_id);
        let applied = match self.connections[index].apply_event(next, in_front) {
            Ok(applied) => applied,
            Err(error) => return self.mark_protocol_error(key, index, error),
        };
        let notify;
        let mut git_changed = false;
        match applied {
            AppliedEvent::Layout { .. } => {
                return self.layout_changed(index, sequence, shown_before, cx);
            }
            AppliedEvent::Omitted => return IncomingEffect::default(),
            AppliedEvent::Task { task, previous } => {
                self.task_changed(key, task, previous.as_deref(), cx);
                notify = true;
            }
            AppliedEvent::TaskRemoved { task } => {
                self.task_removed(key, task, cx);
                notify = true;
            }
            AppliedEvent::Activated {
                workspace_id,
                tab_id,
            } => {
                // Someone (the CLI, an agent) asked every viewer to look here; the window
                // drawing it comes forward among this Client's windows.
                let changed = self.show_and_bring_forward(key, workspace_id, tab_id, cx);
                return IncomingEffect {
                    rebuild: false,
                    rebuild_active: changed,
                    notify: true,
                };
            }
            AppliedEvent::Agent {
                pane_id,
                agent,
                change,
            } => {
                self.agent_changed(key, pane_id, agent, change, cx);
                notify = true;
            }
            AppliedEvent::Git {
                workspace_id,
                previous,
            } => {
                self.workspace_git_changed(key, workspace_id, previous);
                git_changed = true;
                notify = true;
            }
            AppliedEvent::FilesChanged { workspace_id } => {
                git_changed = self.workspace_files_changed(key, workspace_id);
                notify = true;
            }
            AppliedEvent::Exited { .. }
            | AppliedEvent::Title { .. }
            | AppliedEvent::Progress { .. } => notify = true,
            AppliedEvent::Notification {
                pane_id,
                title,
                body,
            } => {
                self.notify_program(key, pane_id, title, body, cx);
                notify = false;
            }
            AppliedEvent::CommandFinished {
                pane_id,
                exit_code,
                duration_secs,
            } => {
                self.command_finished(key, pane_id, exit_code, duration_secs, cx);
                notify = false;
            }
            AppliedEvent::CommandRunning { pane_id, running } => {
                self.command_running_changed(key, pane_id, running, cx);
                notify = true;
            }
            AppliedEvent::Attention { changed, .. } => notify = changed,
            AppliedEvent::Unseen { pane_id, changed } => {
                // Read on another Client, or its Agent moved on.
                if self.terminal_input.kept_unread == Some((key, pane_id))
                    && !self.connections[index]
                        .model
                        .agent_unseen()
                        .contains(&pane_id)
                {
                    self.terminal_input.kept_unread = None;
                }
                notify = changed;
            }
            AppliedEvent::Settings => {
                // This machine's proxy follows its Device's.
                self.sync_local_settings(key, cx);
                notify = true;
            }
        }
        IncomingEffect {
            // A presented Diff Pane refetches its file on the rebuild.
            rebuild: git_changed && self.presents(key),
            notify,
            ..IncomingEffect::default()
        }
    }
}
