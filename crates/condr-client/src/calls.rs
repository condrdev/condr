//! The Calls sent on one connection and not answered yet (ADR 0104): each Reply finds the
//! request it answers here, which reads its payload as that method's response. A watch
//! stays until its final Reply, and one cancelled has its updates dropped until then. A
//! Server that predates Calls takes each as its flat member and answers with that
//! member's reply, compat(0.3.3), and one that predates `CopySelection` takes that one so,
//! compat(0.3.5).

use condr_core::protocol::{
    Answer, Call, ClientMessage, Failure, Reply, Request, ServerMessage, SessionEvent, TaskRequest,
    UNSUPPORTED_REQUEST, Welcome, compat, kind,
};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, PoisonError};

pub struct CallTable {
    /// The Server's `Welcome` named its methods, so it takes Calls.
    calls: bool,
    /// The methods its `Welcome` named; any other is answered here, never sent, but for
    /// one it takes flat.
    methods: HashSet<String>,
    pending: Mutex<HashMap<u64, InFlight>>,
}

struct InFlight {
    request: Request,
    /// A watch the Client cancelled: its Replies go nowhere, the final one included.
    cancelled: bool,
}

/// A Server message, as the Calls in flight read it.
pub enum Received {
    Answer(Answer),
    /// A failure that answers no Call in flight: one sent with id 0 failed.
    Failure(Failure),
    /// Anything else, a Reply to no Call in flight included.
    Message(ServerMessage),
}

impl CallTable {
    pub fn new(welcome: &Welcome) -> Self {
        Self {
            calls: !welcome.methods.is_empty(),
            methods: welcome.methods.iter().cloned().collect(),
            pending: Mutex::default(),
        }
    }

    /// Whether the Server's `Welcome` named `method`.
    pub fn takes(&self, method: &str) -> bool {
        self.methods.contains(method)
    }

    /// What goes on the wire for `call`, or its answer when this Server cannot take it.
    // The answer goes straight to its owner, never kept.
    #[allow(clippy::result_large_err)]
    pub fn send(&self, call: Call) -> Result<ClientMessage, Answer> {
        // A 0.3.3 Server takes every Team log watch as one set.
        if !self.calls && compat::watches_team_log(&call.request) {
            let mut pending = self.pending();
            pending.insert(call.id, InFlight::new(call.request));
            return Ok(compat::team_log_watch_set(
                pending.values().map(|in_flight| &in_flight.request),
            ));
        }
        let message = if self.methods.contains(call.request.method()) {
            Some(ClientMessage::Call(call.clone()))
        } else if !self.calls || compat::flat_beside_calls(&call.request) {
            compat::request(&call)
        } else {
            None
        };
        match message {
            Some(message) => {
                if call.id != 0 && (self.calls || !compat::answered_by_nothing(&call.request)) {
                    self.pending().insert(call.id, InFlight::new(call.request));
                }
                Ok(message)
            }
            None => Err(call.request.answer(call.id, Err(Failure::unsupported()))),
        }
    }

    /// What ends the watch `id` on the wire, if it is in flight; its updates and final
    /// Reply are dropped here. A 0.3.3 Server, which has no final Reply, is sent the Team
    /// logs still watched.
    pub fn cancel(&self, id: u64) -> Option<ClientMessage> {
        let mut pending = self.pending();
        if !self.calls {
            let in_flight = pending.remove(&id)?;
            return compat::watches_team_log(&in_flight.request).then(|| {
                compat::team_log_watch_set(pending.values().map(|in_flight| &in_flight.request))
            });
        }
        pending.get_mut(&id)?.cancelled = true;
        Some(ClientMessage::Cancel { id })
    }

    /// What `message` means for the Calls in flight.
    pub fn receive(&self, message: ServerMessage) -> Received {
        let reply = match message {
            ServerMessage::Reply(reply) => reply,
            // A Server with the Tasks watch still sends its Tasks in the Session's events
            // for a 0.3.3 Client that said `tasks`; this Client has them from the watch.
            // compat(0.3.3)
            ServerMessage::Event {
                server_id,
                session_id,
                sequence,
                event,
            } if event.is_task() && self.methods.contains(TaskRequest::WatchTasks(()).method()) => {
                return Received::Message(ServerMessage::Event {
                    server_id,
                    session_id,
                    sequence,
                    event: SessionEvent::Omitted,
                });
            }
            // A 0.3.0 Server refuses a request it lacks with an error that names none.
            // compat(0.3.0)
            ServerMessage::Error { message } if !self.calls && message == UNSUPPORTED_REQUEST => {
                match self.oldest(&|_, request| compat::refused_by_name(request)) {
                    Some(id) => Reply::last(id, Err(Failure::unsupported())),
                    None => return Received::Message(ServerMessage::Error { message }),
                }
            }
            // A 0.3.3 Server refuses an admin command with an error that names none.
            ServerMessage::Error { message } if !self.calls => {
                match self.oldest(&|_, request| compat::refused_bare(request)) {
                    Some(id) => Reply::last(id, Err(Failure::new(kind::REJECTED, message))),
                    None => return Received::Message(ServerMessage::Error { message }),
                }
            }
            message => match compat::reply(message, |answers| self.oldest(answers)) {
                Ok(reply) => reply,
                Err(message) => return Received::Message(message),
            },
        };
        let mut pending = self.pending();
        let request = match pending.get(&reply.id) {
            Some(in_flight) if in_flight.cancelled => None,
            Some(in_flight) if reply.more => Some(in_flight.request.clone()),
            Some(_) => pending.remove(&reply.id).map(|in_flight| in_flight.request),
            None => match reply.outcome {
                Err(failure) => return Received::Failure(failure),
                Ok(_) => return Received::Message(ServerMessage::Reply(reply)),
            },
        };
        match request {
            Some(request) => Received::Answer(request.answer(reply.id, reply.outcome)),
            None => {
                if !reply.more {
                    pending.remove(&reply.id);
                }
                Received::Message(ServerMessage::Reply(reply))
            }
        }
    }

    /// The oldest Call in flight that `answers`, given its id and request.
    fn oldest(&self, answers: &dyn Fn(u64, &Request) -> bool) -> Option<u64> {
        self.pending()
            .iter()
            .filter(|(id, in_flight)| answers(**id, &in_flight.request))
            .map(|(id, _)| *id)
            .min()
    }

    fn pending(&self) -> std::sync::MutexGuard<'_, HashMap<u64, InFlight>> {
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl InFlight {
    fn new(request: Request) -> Self {
        Self {
            request,
            cancelled: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use condr_core::TeamLogUpdate;
    use condr_core::protocol::{
        CopySelection, DiffBase, EncodedPayload, GitOldFileRequest, GitRequest, PaneRequest,
        ServerId, SessionId, TeamRequest, WorkspaceQuery, WorkspaceRequest,
    };
    use condr_core::{PaneId, TerminalCommand, WorkspaceId};

    fn welcome(calls: bool) -> Welcome {
        let mut welcome = Welcome::new(ServerId(7), SessionId(1), None, String::new());
        if !calls {
            welcome.methods.clear();
        }
        welcome
    }

    /// A Server that answers Calls but not `call`'s method.
    fn without(call: &Call) -> Welcome {
        let mut welcome = welcome(true);
        welcome
            .methods
            .retain(|method| method != call.request.method());
        welcome
    }

    fn old_file(id: u64) -> Call {
        Call {
            id,
            server_id: ServerId(7),
            session_id: SessionId(1),
            request: GitRequest::GetGitOldFile(GitOldFileRequest {
                workspace_id: WorkspaceId::from_u64(4),
                path: "notes.txt".into(),
                against: DiffBase::Head,
            })
            .into(),
        }
    }

    fn watch(id: u64, workspace: u64) -> Call {
        Call {
            id,
            server_id: ServerId(7),
            session_id: SessionId(1),
            request: TeamRequest::WatchTeamLog(WorkspaceQuery {
                workspace_id: WorkspaceId::from_u64(workspace),
            })
            .into(),
        }
    }

    #[test]
    fn a_watch_stays_in_flight_until_its_final_reply_and_once_cancelled_hears_nothing() {
        let table = CallTable::new(&welcome(true));
        assert!(matches!(
            table.send(watch(3, 4)),
            Ok(ClientMessage::Call(_))
        ));
        let reply = |outcome, more| {
            ServerMessage::Reply(Reply {
                id: 3,
                outcome,
                more,
            })
        };
        let update = || reply(Ok(EncodedPayload::default()), true);
        for _ in 0..2 {
            let Received::Answer(Answer::WatchTeamLog {
                id: 3,
                outcome: Ok(_),
                ..
            }) = table.receive(update())
            else {
                panic!("each update answers the watch, which stays in flight");
            };
        }

        assert_eq!(table.cancel(3), Some(ClientMessage::Cancel { id: 3 }));
        assert!(matches!(table.receive(update()), Received::Message(_)));
        assert!(
            matches!(
                table.receive(reply(Err(Failure::internal()), false)),
                Received::Message(_)
            ),
            "a cancelled watch's end is no failure to show"
        );
        assert!(
            matches!(
                table.receive(reply(Err(Failure::internal()), false)),
                Received::Failure(_)
            ),
            "the final Reply took it out of flight"
        );
        assert_eq!(table.cancel(3), None);
    }

    #[test]
    fn a_0_3_3_server_watches_every_team_log_as_one_set() {
        let table = CallTable::new(&welcome(false));
        let set = |message: Option<ClientMessage>| match message {
            Some(ClientMessage::WatchTeamLog { workspaces }) => workspaces
                .into_iter()
                .map(WorkspaceId::as_u64)
                .collect::<std::collections::BTreeSet<_>>(),
            other => panic!("the set goes: {other:?}"),
        };
        let ids = |ids: &[u64]| {
            ids.iter()
                .copied()
                .collect::<std::collections::BTreeSet<_>>()
        };
        assert_eq!(set(table.send(watch(3, 4)).ok()), ids(&[4]));
        assert_eq!(set(table.send(watch(5, 6)).ok()), ids(&[4, 6]));
        let log = |workspace| {
            ServerMessage::TeamLog(TeamLogUpdate {
                workspace: WorkspaceId::from_u64(workspace),
                run: None,
                entries: Vec::new(),
                reset: true,
            })
        };
        let Received::Answer(Answer::WatchTeamLog {
            id: 5,
            outcome: Ok(update),
            ..
        }) = table.receive(log(6))
        else {
            panic!("a flat update answers its Workspace's watch");
        };
        assert_eq!(update.workspace, WorkspaceId::from_u64(6));
        assert!(
            matches!(table.receive(log(6)), Received::Answer(_)),
            "which goes on"
        );

        assert_eq!(set(table.cancel(3)), ids(&[6]));
        assert!(matches!(table.receive(log(4)), Received::Message(_)));
        assert_eq!(set(table.cancel(5)), ids(&[]));
    }

    #[test]
    fn a_task_event_is_omitted_from_a_server_that_watches_tasks() {
        let removed = || ServerMessage::Event {
            server_id: ServerId(7),
            session_id: SessionId(1),
            sequence: 3,
            event: SessionEvent::TaskRemoved {
                task: condr_core::TaskId::from_u128(1),
            },
        };
        let event = |table: CallTable| match table.receive(removed()) {
            Received::Message(ServerMessage::Event {
                sequence: 3, event, ..
            }) => event,
            _ => panic!("the event keeps its sequence"),
        };
        assert_eq!(
            event(CallTable::new(&welcome(true))),
            SessionEvent::Omitted,
            "the watch has it"
        );
        assert!(matches!(
            event(CallTable::new(&welcome(false))),
            SessionEvent::TaskRemoved { .. }
        ));
    }

    #[test]
    fn a_reply_answers_its_call_once_and_a_failure_no_call_waits_on_is_its_own() {
        let table = CallTable::new(&welcome(true));
        assert!(matches!(
            table.send(old_file(3)),
            Ok(ClientMessage::Call(_))
        ));
        let reply = |id| {
            ServerMessage::Reply(Reply {
                id,
                outcome: Err(Failure::new("git_failed", "gone")),
                more: false,
            })
        };
        let Received::Answer(answer) = table.receive(reply(3)) else {
            panic!("the Reply answers the Call in flight");
        };
        assert_eq!(answer.id(), 3);
        assert!(answer.failure().unwrap().is("git_failed"));
        // Answered once: a second Reply with that id is no Call's.
        assert!(matches!(table.receive(reply(3)), Received::Failure(_)));
        // A 0.3.3 reply from a Server that takes Calls is no Call's either.
        let legacy = ServerMessage::GitOldFile {
            request_id: 4,
            workspace_id: WorkspaceId::from_u64(4),
            path: "notes.txt".into(),
            result: Ok(condr_core::OldFile::None),
        };
        assert!(matches!(table.receive(legacy), Received::Message(_)));
    }

    #[test]
    fn a_method_the_servers_welcome_did_not_name_is_answered_unsent() {
        let table = CallTable::new(&without(&old_file(0)));
        let Err(answer) = table.send(old_file(3)) else {
            panic!("a method the Server lacks is not sent");
        };
        assert_eq!(answer.id(), 3);
        assert!(answer.failure().unwrap().is(kind::UNSUPPORTED));
        // Nothing waits on it: a Reply with its id is no Call's.
        let reply = ServerMessage::Reply(Reply {
            id: 3,
            outcome: Err(Failure::unsupported()),
            more: false,
        });
        assert!(matches!(table.receive(reply), Received::Failure(_)));
    }

    /// compat(0.3.5): a Server whose `Welcome` names Calls but no `CopySelection` takes
    /// the copy as the terminal command it was, and its other methods stay Calls.
    #[test]
    fn a_0_3_5_server_takes_a_copy_as_its_terminal_command_and_its_text_answers_it() {
        let pane_id = PaneId::from_u64(2);
        let copy = |id| Call {
            request: PaneRequest::CopySelection(CopySelection {
                pane_id,
                selection: None,
            })
            .into(),
            ..old_file(id)
        };
        let table = CallTable::new(&without(&copy(0)));
        assert!(matches!(
            table.send(old_file(4)),
            Ok(ClientMessage::Call(_))
        ));
        assert_eq!(
            table.send(copy(5)).ok(),
            Some(ClientMessage::Terminal {
                server_id: ServerId(7),
                session_id: SessionId(1),
                pane_id,
                command: TerminalCommand::Copy { selection: None },
            })
        );
        let copied = |pane_id| ServerMessage::TerminalCopied {
            pane_id,
            text: Some("ls".into()),
        };
        assert!(
            matches!(
                table.receive(copied(PaneId::from_u64(3))),
                Received::Message(_)
            ),
            "another Pane's text answers no copy of this one"
        );
        let Received::Answer(Answer::CopySelection {
            id: 5,
            outcome: Ok(answered),
            ..
        }) = table.receive(copied(pane_id))
        else {
            panic!("the text answers the copy in flight");
        };
        assert_eq!(answered.text.as_deref(), Some("ls"));
        assert!(matches!(
            table.receive(copied(pane_id)),
            Received::Message(_)
        ));
    }

    #[test]
    fn a_0_3_3_server_takes_a_call_as_its_flat_member_and_answers_with_its_reply() {
        let table = CallTable::new(&welcome(false));
        assert!(matches!(
            table.send(old_file(5)),
            Ok(ClientMessage::Workspace {
                request_id: 5,
                request: WorkspaceRequest::GitOldFile { .. },
                ..
            })
        ));
        let Received::Answer(answer) = table.receive(ServerMessage::GitOldFile {
            request_id: 5,
            workspace_id: WorkspaceId::from_u64(4),
            path: "notes.txt".into(),
            result: Ok(condr_core::OldFile::Added),
        }) else {
            panic!("the flat reply answers the Call");
        };
        assert!(matches!(
            answer,
            Answer::GetGitOldFile {
                id: 5,
                outcome: Ok(condr_core::OldFile::Added),
                ..
            }
        ));
    }

    /// compat(0.3.3): that Server answers a stored setting with nothing, so none waits to
    /// take the error another admin command is refused with.
    #[test]
    fn a_0_3_3_server_leaves_no_setting_in_flight() {
        use condr_core::protocol::{AdminRequest, ServerSetting, SetServerSettings};
        let setting = || Call {
            request: AdminRequest::SetServerSetting(SetServerSettings {
                setting: ServerSetting::Shell("zsh".into()),
            })
            .into(),
            ..old_file(3)
        };
        let table = CallTable::new(&welcome(false));
        assert!(matches!(
            table.send(setting()),
            Ok(ClientMessage::SetServerSettings { .. })
        ));
        assert!(table.pending().is_empty());
        let table = CallTable::new(&welcome(true));
        assert!(matches!(table.send(setting()), Ok(ClientMessage::Call(_))));
        assert_eq!(table.pending().len(), 1);
    }

    #[test]
    fn a_0_3_3_servers_bare_error_answers_the_oldest_admin_call() {
        use condr_core::protocol::AdminRequest;
        let table = CallTable::new(&welcome(false));
        let error = || ServerMessage::Error {
            message: "no invite now".into(),
        };
        table.send(old_file(2)).unwrap();
        assert!(
            matches!(table.receive(error()), Received::Message(_)),
            "a Git Call's errors carry its id, so the bare one is someone else's"
        );
        let invite = Call {
            request: AdminRequest::CreateInvite(()).into(),
            ..old_file(4)
        };
        table.send(invite).unwrap();
        let Received::Answer(answer) = table.receive(error()) else {
            panic!("the error answers the admin Call in flight");
        };
        assert!(matches!(answer, Answer::CreateInvite { id: 4, .. }));
        assert!(answer.failure().unwrap().is(kind::REJECTED));
        assert!(matches!(table.receive(error()), Received::Message(_)));
    }

    #[test]
    fn a_0_3_3_servers_agent_results_answer_its_agent_calls_in_the_order_asked() {
        use condr_core::AgentKind;
        use condr_core::agent_hooks::{HooksAction, HooksReport, HooksState};
        use condr_core::protocol::{AgentHooks, AgentReply, AgentRequest};
        let table = CallTable::new(&welcome(false));
        let call = |id, request: AgentRequest| Call {
            request: request.into(),
            ..old_file(id)
        };
        let hooks = |agent| {
            AgentRequest::AgentHooks(AgentHooks {
                agent,
                action: HooksAction::Status,
            })
        };
        let report = |agent| ServerMessage::AgentResult {
            result: Ok(AgentReply::Hooks(HooksReport {
                agent,
                path: "hooks.json".into(),
                state: HooksState::Missing,
                note: None,
                warning: None,
            })),
        };
        assert!(matches!(
            table.send(call(2, AgentRequest::ListAvailableAgents(()))),
            Ok(ClientMessage::Agent { .. })
        ));
        table.send(call(3, hooks(AgentKind::Claude))).unwrap();
        table.send(call(4, hooks(AgentKind::Codex))).unwrap();
        // That Server answers in the order asked; an error names no method.
        let Received::Answer(answer) = table.receive(ServerMessage::AgentResult {
            result: Err(Failure::new("io", "no PATH")),
        }) else {
            panic!("the error answers the oldest Agent Call");
        };
        assert!(matches!(answer, Answer::ListAvailableAgents { id: 2, .. }));
        assert!(answer.failure().unwrap().is("io"));
        for (id, agent) in [(3, AgentKind::Claude), (4, AgentKind::Codex)] {
            let Received::Answer(Answer::AgentHooks {
                id: answered,
                outcome: Ok(report),
                ..
            }) = table.receive(report(agent))
            else {
                panic!("the report answers the oldest hooks Call");
            };
            assert_eq!((answered, report.agent), (id, agent));
        }
        assert!(matches!(
            table.receive(report(AgentKind::Claude)),
            Received::Message(_)
        ));
    }

    /// compat(0.3.0)
    #[test]
    fn a_0_3_0_servers_bare_refusal_answers_the_oldest_call_it_may_lack() {
        let table = CallTable::new(&welcome(false));
        let refusal = || ServerMessage::Error {
            message: UNSUPPORTED_REQUEST.into(),
        };
        assert!(
            matches!(table.receive(refusal()), Received::Message(_)),
            "with nothing in flight it is someone else's"
        );
        table.send(old_file(8)).unwrap();
        table.send(old_file(6)).unwrap();
        for id in [6, 8] {
            let Received::Answer(answer) = table.receive(refusal()) else {
                panic!("the refusal answers a Call in flight");
            };
            assert_eq!(answer.id(), id);
            assert!(
                answer
                    .failure()
                    .unwrap()
                    .is(condr_core::protocol::kind::UNSUPPORTED)
            );
        }
        assert!(matches!(table.receive(refusal()), Received::Message(_)));
    }
}
