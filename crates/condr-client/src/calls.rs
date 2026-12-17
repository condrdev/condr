//! The Calls sent on one connection and not answered yet (ADR 0104): each Reply finds the
//! request it answers here, which reads its payload as that method's response. A Server
//! that predates Calls takes each as its flat member and answers with that member's
//! reply, compat(0.3.3).

use condr_core::protocol::{
    Answer, Call, ClientMessage, Failure, Reply, Request, ServerMessage, UNSUPPORTED_REQUEST,
    Welcome, compat, kind,
};
use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, PoisonError};

pub struct CallTable {
    /// The Server's `Welcome` named its methods, so it takes Calls.
    calls: bool,
    /// The methods its `Welcome` named; any other is answered here, never sent.
    methods: HashSet<String>,
    pending: Mutex<HashMap<u64, Request>>,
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

    /// What goes on the wire for `call`, or its answer when this Server cannot take it.
    // The answer goes straight to its owner, never kept.
    #[allow(clippy::result_large_err)]
    pub fn send(&self, call: Call) -> Result<ClientMessage, Answer> {
        let message = if !self.calls {
            compat::request(&call)
        } else if self.methods.contains(call.request.method()) {
            Some(ClientMessage::Call(call.clone()))
        } else {
            None
        };
        match message {
            Some(message) => {
                if call.id != 0 {
                    self.pending().insert(call.id, call.request);
                }
                Ok(message)
            }
            None => Err(call.request.answer(call.id, Err(Failure::unsupported()))),
        }
    }

    /// What `message` means for the Calls in flight.
    pub fn receive(&self, message: ServerMessage) -> Received {
        let reply = match message {
            ServerMessage::Reply(reply) => reply,
            // A 0.3.0 Server refuses a request it lacks with an error that names none.
            // compat(0.3.0)
            ServerMessage::Error { message } if !self.calls && message == UNSUPPORTED_REQUEST => {
                match self.oldest(&|_, request| compat::refused_by_name(request)) {
                    Some(id) => Reply {
                        id,
                        outcome: Err(Failure::unsupported()),
                    },
                    None => return Received::Message(ServerMessage::Error { message }),
                }
            }
            // A 0.3.3 Server refuses an admin command with an error that names none.
            ServerMessage::Error { message } if !self.calls => {
                match self.oldest(&|_, request| compat::refused_bare(request)) {
                    Some(id) => Reply {
                        id,
                        outcome: Err(Failure::new(kind::REJECTED, message)),
                    },
                    None => return Received::Message(ServerMessage::Error { message }),
                }
            }
            message if !self.calls => {
                match compat::reply(message, |answers| self.oldest(answers)) {
                    Ok(reply) => reply,
                    Err(message) => return Received::Message(message),
                }
            }
            message => return Received::Message(message),
        };
        let request = self.pending().remove(&reply.id);
        match (request, reply.outcome) {
            (Some(request), outcome) => Received::Answer(request.answer(reply.id, outcome)),
            (None, Err(failure)) => Received::Failure(failure),
            (None, outcome) => Received::Message(ServerMessage::Reply(Reply {
                id: reply.id,
                outcome,
            })),
        }
    }

    /// The oldest Call in flight that `answers`, given its id and request.
    fn oldest(&self, answers: &dyn Fn(u64, &Request) -> bool) -> Option<u64> {
        self.pending()
            .iter()
            .filter(|(id, request)| answers(**id, request))
            .map(|(id, _)| *id)
            .min()
    }

    fn pending(&self) -> std::sync::MutexGuard<'_, HashMap<u64, Request>> {
        self.pending.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use condr_core::WorkspaceId;
    use condr_core::protocol::{
        DiffBase, GitOldFileRequest, GitRequest, ServerId, SessionId, WorkspaceRequest,
    };

    fn welcome(calls: bool) -> Welcome {
        let mut welcome = Welcome::new(ServerId(7), SessionId(1), None, String::new());
        if !calls {
            welcome.methods.clear();
        }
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
        let mut welcome = welcome(true);
        welcome
            .methods
            .retain(|method| method != old_file(0).request.method());
        let table = CallTable::new(&welcome);
        let Err(answer) = table.send(old_file(3)) else {
            panic!("a method the Server lacks is not sent");
        };
        assert_eq!(answer.id(), 3);
        assert!(answer.failure().unwrap().is(kind::UNSUPPORTED));
        // Nothing waits on it: a Reply with its id is no Call's.
        let reply = ServerMessage::Reply(Reply {
            id: 3,
            outcome: Err(Failure::unsupported()),
        });
        assert!(matches!(table.receive(reply), Received::Failure(_)));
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
