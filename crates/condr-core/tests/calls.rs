//! Calls (ADR 0104): the envelope on the wire, the one answer each is owed, and a 0.3.3
//! peer's flat members in both directions, compat(0.3.3).

use condr_core::protocol::*;
use condr_core::{FileMutation, FileMutationResult, WorkspaceId};
use std::sync::{Arc, Mutex};

/// A connection's answers, as the Server queued them.
#[derive(Default)]
struct Sent(Mutex<Vec<ServerMessage>>);

impl ReplySink for Sent {
    fn send(&self, message: ServerMessage) -> bool {
        self.0.lock().unwrap().push(message);
        false
    }
}

impl Sent {
    fn take(&self) -> Vec<ServerMessage> {
        std::mem::take(&mut self.0.lock().unwrap())
    }
}

fn sink() -> (Arc<Sent>, Arc<dyn ReplySink>) {
    let sent = Arc::new(Sent::default());
    let sink: Arc<dyn ReplySink> = sent.clone();
    (sent, sink)
}

fn round_trip<M: WireMessage>(message: &M) -> M {
    let mut bytes = Vec::new();
    write_message(&mut bytes, message).unwrap();
    read_message(&mut bytes.as_slice()).unwrap()
}

/// A frame holding one length-delimited field of a message: `ClientMessage.call` or
/// `ServerMessage.reply` built by hand, as a newer peer might send it.
fn frame(field: u64, body: &[u8]) -> Vec<u8> {
    let mut message = varint(field << 3 | 2);
    message.extend(varint(body.len() as u64));
    message.extend(body);
    let mut frame = varint(message.len() as u64);
    frame.extend(message);
    frame
}

fn varint(mut value: u64) -> Vec<u8> {
    let mut bytes = Vec::new();
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            bytes.push(byte);
            return bytes;
        }
        bytes.push(byte | 0x80);
    }
}

fn commit_branches() -> GitCommitBranchesRequest {
    GitCommitBranchesRequest {
        workspace_id: WorkspaceId::from_u64(4),
        commit: "abc".into(),
        repository: "api".into(),
    }
}

fn call(id: u64) -> Call {
    Call {
        id,
        server_id: ServerId(7),
        session_id: SessionId(1),
        request: GitRequest::GetGitCommitBranches(commit_branches()).into(),
    }
}

/// What the Server hands the method's code for `call`, answered through `sink`.
fn served(call: Call, sink: Arc<dyn ReplySink>) -> Respond<BranchNames> {
    let InboundCall {
        request, responder, ..
    } = call.inbound(sink);
    let Request::Git(request) = request else {
        unreachable!("the Call asked for commit branches");
    };
    match request.into_call(responder) {
        GitCall::GetGitCommitBranches(_, respond) => respond,
        _ => unreachable!("the Call asked for commit branches"),
    }
}

#[test]
fn a_call_and_its_reply_cross_the_wire_and_answer_the_request_they_carry() {
    let sent_call = call(3);
    let ClientMessage::Call(received) = round_trip(&ClientMessage::Call(sent_call.clone())) else {
        panic!("a Call decodes as a Call");
    };
    assert_eq!(received, sent_call);

    let (sent, sink) = sink();
    assert!(!served(received, sink).ok(vec!["refs/heads/main".into()]));
    let [ServerMessage::Reply(reply)] = &sent.take()[..] else {
        panic!("one Reply answers the Call");
    };
    let ServerMessage::Reply(reply) = round_trip(&ServerMessage::Reply(reply.clone())) else {
        panic!("a Reply decodes as a Reply");
    };
    assert_eq!(
        sent_call.request.answer(reply.id, reply.outcome),
        Answer::GetGitCommitBranches {
            id: 3,
            request: commit_branches(),
            outcome: Ok(vec!["refs/heads/main".into()]),
        }
    );
}

#[test]
fn a_failure_keeps_its_kind_and_details_and_a_dropped_call_is_still_answered() {
    let (sent, sink) = sink();
    let failure = Failure::new("start_failed", "no shell").with_detail("step", "agent");
    served(call(5), Arc::clone(&sink)).fail(failure.clone());
    let [ServerMessage::Reply(reply)] = &sent.take()[..] else {
        panic!("one Reply answers the Call");
    };
    assert_eq!(
        round_trip(&ServerMessage::Reply(reply.clone())),
        ServerMessage::Reply(Reply {
            id: 5,
            outcome: Err(failure),
        })
    );

    // Dropped by a panic or a forgotten path: the Client is not left waiting.
    drop(served(call(6), Arc::clone(&sink)));
    assert_eq!(
        sent.take(),
        [ServerMessage::Reply(Reply {
            id: 6,
            outcome: Err(Failure::internal()),
        })]
    );

    // Id 0 asks for no answer: success is silence, a failure still comes back.
    served(call(0), Arc::clone(&sink)).ok(Vec::new());
    drop(served(call(0), Arc::clone(&sink)));
    assert_eq!(sent.take(), []);
    served(call(0), sink).fail(Failure::new(kind::REJECTED, "no"));
    assert_eq!(
        sent.take(),
        [ServerMessage::Reply(Reply {
            id: 0,
            outcome: Err(Failure::new(kind::REJECTED, "no")),
        })]
    );
}

#[test]
fn a_newer_peers_method_or_outcome_fails_only_that_call() {
    // `ClientMessage.call` (40) naming a method this build lacks, with id 9.
    let mut body = vec![0x08, 9, 0x22];
    let method = b"/condr.v1.NewService/New";
    body.extend(varint(method.len() as u64));
    body.extend(method);
    assert_eq!(
        read_message::<_, ClientMessage>(&mut frame(40, &body).as_slice()).unwrap(),
        ClientMessage::UnknownCall { id: 9 }
    );

    // `ServerMessage.reply` (45) whose outcome is a member this build lacks.
    let ServerMessage::Reply(reply) =
        read_message::<_, ServerMessage>(&mut frame(45, &[0x08, 9, 0x22, 0]).as_slice()).unwrap()
    else {
        panic!("a Reply with an unknown outcome is still a Reply");
    };
    assert_eq!(reply.id, 9);
    assert!(reply.outcome.unwrap_err().is(kind::UNDECODABLE));

    // A payload that does not read as the method's response.
    let ServerMessage::Reply(reply) =
        read_message::<_, ServerMessage>(&mut frame(45, &[0x08, 9, 0x12, 1, 0xff]).as_slice())
            .unwrap()
    else {
        panic!("a Reply decodes as a Reply");
    };
    let answer = call(9).request.answer(reply.id, reply.outcome);
    assert!(answer.failure().unwrap().is(kind::UNDECODABLE));
}

#[test]
fn a_welcome_names_every_method_the_server_answers() {
    let welcome = Welcome::new(ServerId(7), SessionId(1), None, "desk".into());
    assert_eq!(welcome.methods, METHODS);
    assert!(METHODS.contains(&"/condr.v1.GitService/GetGitCommitBranches"));
    assert_eq!(round_trip(&welcome), welcome);
}

#[test]
fn a_0_3_3_clients_flat_request_is_served_as_a_call_and_answered_in_its_own_form() {
    let (sent, sink) = sink();
    let flat = ClientMessage::Workspace {
        server_id: ServerId(7),
        session_id: SessionId(1),
        request_id: 12,
        workspace_id: WorkspaceId::from_u64(4),
        request: WorkspaceRequest::GitCommitBranches {
            commit: "abc".into(),
            repository: "api".into(),
        },
    };
    let serve = |flat: ClientMessage| {
        let Ok(InboundCall {
            server_id,
            request,
            responder,
            ..
        }) = compat::accept(flat, &sink)
        else {
            panic!("a flat Git request is a Call");
        };
        assert_eq!(server_id, Some(ServerId(7)));
        let Request::Git(request) = request else {
            panic!("a flat Git request is a Git Call");
        };
        let GitCall::GetGitCommitBranches(request, respond) = request.into_call(responder) else {
            panic!("the flat request asked for commit branches");
        };
        assert_eq!(request, commit_branches());
        respond
    };
    serve(flat.clone()).ok(vec!["refs/heads/main".into()]);
    serve(flat.clone()).fail(Failure::new(kind::GIT_FAILED, "no such commit"));
    drop(serve(flat));
    let reply = |result| ServerMessage::GitCommitBranches {
        request_id: 12,
        workspace_id: WorkspaceId::from_u64(4),
        commit: "abc".into(),
        result,
    };
    assert_eq!(
        sent.take(),
        [
            reply(Ok(vec!["refs/heads/main".into()])),
            reply(Err("no such commit".into())),
            reply(Err(Failure::internal().message)),
        ]
    );

    // Anything else passes through untouched.
    let ping = ClientMessage::Ping {
        server_id: ServerId(7),
        nonce: 1,
    };
    assert!(matches!(compat::accept(ping.clone(), &sink), Err(message) if message == ping));
}

#[test]
fn a_call_to_a_0_3_3_server_goes_as_its_flat_member_and_its_reply_answers_it() {
    let sent_call = call(21);
    assert_eq!(
        compat::request(&sent_call),
        Some(ClientMessage::Workspace {
            server_id: ServerId(7),
            session_id: SessionId(1),
            request_id: 21,
            workspace_id: WorkspaceId::from_u64(4),
            request: WorkspaceRequest::GitCommitBranches {
                commit: "abc".into(),
                repository: "api".into(),
            },
        })
    );
    let reply = |result| ServerMessage::GitCommitBranches {
        request_id: 21,
        workspace_id: WorkspaceId::from_u64(4),
        commit: "abc".into(),
        result,
    };
    let Ok(Reply { id, outcome }) =
        compat::reply(reply(Ok(vec!["refs/heads/main".into()])), |_| None)
    else {
        panic!("a flat Git reply answers a Call");
    };
    assert_eq!(
        sent_call.request.clone().answer(id, outcome),
        Answer::GetGitCommitBranches {
            id: 21,
            request: commit_branches(),
            outcome: Ok(vec!["refs/heads/main".into()]),
        }
    );
    let Ok(Reply { outcome, .. }) = compat::reply(reply(Err("no such commit".into())), |_| None)
    else {
        panic!("a flat Git reply answers a Call");
    };
    assert_eq!(
        outcome,
        Err(Failure::new(kind::REJECTED, "no such commit")),
        "a 0.3.3 error is only its message"
    );
    let pong = ServerMessage::Pong {
        server_id: ServerId(7),
        nonce: 1,
        sequence: 0,
    };
    assert!(matches!(compat::reply(pong.clone(), |_| None), Err(message) if message == pong));
}

fn revoke(id: u64) -> Call {
    Call {
        id,
        server_id: ServerId(7),
        session_id: SessionId(1),
        request: AdminRequest::RevokeDevice(RevokeDevice { key: "ab12".into() }).into(),
    }
}

/// What the Server hands `AdminService`'s code for `call`.
fn served_admin(call: InboundCall) -> AdminCall {
    let Request::Admin(request) = call.request else {
        panic!("an Admin request is an Admin Call");
    };
    request.into_call(call.responder)
}

#[test]
fn an_admin_call_and_its_reply_answer_the_request_they_carry() {
    let sent_call = revoke(4);
    let ClientMessage::Call(received) = round_trip(&ClientMessage::Call(sent_call.clone())) else {
        panic!("a Call decodes as a Call");
    };
    assert_eq!(received, sent_call);
    let (sent, sink) = sink();
    let AdminCall::RevokeDevice(request, respond) = served_admin(received.inbound(sink)) else {
        panic!("the Call asked to revoke a Device");
    };
    assert_eq!(request.key, "ab12");
    respond.ok(DeviceRevoked { disconnected: 2 });
    let [ServerMessage::Reply(reply)] = &sent.take()[..] else {
        panic!("one Reply answers the Call");
    };
    let ServerMessage::Reply(reply) = round_trip(&ServerMessage::Reply(reply.clone())) else {
        panic!("a Reply decodes as a Reply");
    };
    assert_eq!(
        sent_call.request.answer(reply.id, reply.outcome),
        Answer::RevokeDevice {
            id: 4,
            request: RevokeDevice { key: "ab12".into() },
            outcome: Ok(DeviceRevoked { disconnected: 2 }),
        }
    );
}

#[test]
fn a_0_3_3_clients_admin_request_is_answered_as_it_was() {
    let (sent, sink) = sink();
    let accept = |flat: ClientMessage| {
        let Ok(call) = compat::accept(flat, &sink) else {
            panic!("a flat Admin request is a Call");
        };
        assert_eq!((call.server_id, call.session_id), (Some(ServerId(7)), None));
        served_admin(call)
    };
    let revoke = || ClientMessage::ServerAdmin {
        server_id: ServerId(7),
        command: ServerAdminCommand::Revoke { key: "ab12".into() },
    };
    let AdminCall::RevokeDevice(_, respond) = accept(revoke()) else {
        panic!("the flat request revokes a Device");
    };
    respond.ok(DeviceRevoked { disconnected: 1 });
    let AdminCall::RevokeDevice(_, respond) = accept(revoke()) else {
        panic!("the flat request revokes a Device");
    };
    respond.fail(Failure::new(kind::DENIED, "a device cannot revoke itself"));
    assert_eq!(
        sent.take(),
        [
            ServerMessage::ServerAdmin(ServerAdminResponse::Revoked(DeviceRevoked {
                disconnected: 1
            })),
            ServerMessage::Error {
                message: "a device cannot revoke itself".into()
            },
        ]
    );

    // A setting stored or a stop it heard nothing for, and their failures as bare errors.
    let AdminCall::SetServerSetting(request, respond) = accept(ClientMessage::SetServerSettings {
        server_id: ServerId(7),
        setting: ServerSetting::Shell("fish".into()),
    }) else {
        panic!("the flat request stores a setting");
    };
    assert_eq!(request.setting, ServerSetting::Shell("fish".into()));
    respond.ok(());
    let stop = || ClientMessage::StopServer {
        server_id: ServerId(7),
    };
    let AdminCall::StopServer((), respond) = accept(stop()) else {
        panic!("the flat request stops the Server");
    };
    respond.ok(());
    assert_eq!(sent.take(), [], "success is the silence it was");
    let AdminCall::StopServer((), respond) = accept(stop()) else {
        panic!("the flat request stops the Server");
    };
    drop(respond);
    assert_eq!(
        sent.take(),
        [ServerMessage::Error {
            message: Failure::internal().message
        }]
    );
}

#[test]
fn an_admin_call_to_a_0_3_3_server_goes_flat_and_its_answer_finds_it() {
    assert_eq!(
        compat::request(&revoke(8)),
        Some(ClientMessage::ServerAdmin {
            server_id: ServerId(7),
            command: ServerAdminCommand::Revoke { key: "ab12".into() },
        })
    );
    let stop = Call {
        request: AdminRequest::StopServer(()).into(),
        ..revoke(0)
    };
    assert_eq!(
        compat::request(&stop),
        Some(ClientMessage::StopServer {
            server_id: ServerId(7)
        })
    );
    assert!(compat::answered_by_stopping(&stop.request));

    // A flat answer carries no id: it answers the oldest Call of its method in flight.
    let revoked = || {
        ServerMessage::ServerAdmin(ServerAdminResponse::Revoked(DeviceRevoked {
            disconnected: 3,
        }))
    };
    let in_flight = [revoke(8).request, stop.request];
    let Ok(Reply { id, outcome }) = compat::reply(revoked(), |answers| {
        in_flight
            .iter()
            .position(answers)
            .map(|index| index as u64 + 8)
    }) else {
        panic!("the flat answer answers the Call in flight");
    };
    assert_eq!(
        revoke(8).request.answer(id, outcome),
        Answer::RevokeDevice {
            id: 8,
            request: RevokeDevice { key: "ab12".into() },
            outcome: Ok(DeviceRevoked { disconnected: 3 }),
        }
    );
    assert!(
        matches!(compat::reply(revoked(), |_| None), Err(message) if message == revoked()),
        "with no Call of its method in flight it is someone else's"
    );
}

fn notes_write() -> FileMutationRequest {
    FileMutationRequest {
        workspace_id: WorkspaceId::from_u64(4),
        mutation: FileMutation::Write {
            path: "notes.txt".into(),
            text: "two\n".into(),
            base: Some(1),
        },
    }
}

fn write(id: u64) -> Call {
    Call {
        id,
        server_id: ServerId(7),
        session_id: SessionId(1),
        request: FilesRequest::MutateFile(notes_write()).into(),
    }
}

/// What the Server hands `FilesService`'s code for `call`.
fn served_files(call: InboundCall) -> FilesCall {
    let Request::Files(request) = call.request else {
        panic!("a Files request is a Files Call");
    };
    request.into_call(call.responder)
}

#[test]
fn a_file_mutations_conflict_refused_name_and_failure_are_failures_of_their_kinds() {
    let (sent, sink) = sink();
    for (id, result) in [
        (3, FileMutationResult::Done { version: Some(2) }),
        (4, FileMutationResult::Conflict),
    ] {
        let ClientMessage::Call(received) = round_trip(&ClientMessage::Call(write(id))) else {
            panic!("a Call decodes as a Call");
        };
        let FilesCall::MutateFile(request, respond) =
            served_files(received.inbound(Arc::clone(&sink)))
        else {
            panic!("the Call asked to write a file");
        };
        assert_eq!(request, notes_write());
        respond.answer(result.clone().into());
        let [ServerMessage::Reply(reply)] = &sent.take()[..] else {
            panic!("one Reply answers the Call");
        };
        let ServerMessage::Reply(reply) = round_trip(&ServerMessage::Reply(reply.clone())) else {
            panic!("a Reply decodes as a Reply");
        };
        let Answer::MutateFile { outcome, .. } = write(id).request.answer(reply.id, reply.outcome)
        else {
            panic!("the Reply answers the write");
        };
        assert_eq!(FileMutationResult::from(outcome), result);
    }

    let failure = |result| Result::<FileMutationDone, Failure>::from(result).unwrap_err();
    assert!(failure(FileMutationResult::Conflict).is(kind::CONFLICT));
    assert_eq!(
        failure(FileMutationResult::Invalid("a name cannot be empty".into())),
        Failure::new(kind::INVALID_NAME, "a name cannot be empty")
    );
    assert_eq!(
        failure(FileMutationResult::Failed("permission denied".into())),
        Failure::new(kind::IO, "permission denied")
    );
    // Any other kind failed the mutation, in its own words.
    assert_eq!(
        FileMutationResult::from(Err(Failure::new(
            kind::WORKSPACE_NOT_FOUND,
            "unknown Workspace"
        ))),
        FileMutationResult::Failed("unknown Workspace".into())
    );
}

#[test]
fn a_0_3_3_clients_file_requests_are_answered_with_their_own_replies() {
    let (sent, sink) = sink();
    let flat = ClientMessage::Workspace {
        server_id: ServerId(7),
        session_id: SessionId(1),
        request_id: 12,
        workspace_id: WorkspaceId::from_u64(4),
        request: WorkspaceRequest::MutateFile {
            mutation: notes_write().mutation,
        },
    };
    let serve = |flat: ClientMessage| {
        let Ok(call) = compat::accept(flat, &sink) else {
            panic!("a flat Files request is a Call");
        };
        let FilesCall::MutateFile(request, respond) = served_files(call) else {
            panic!("the flat request writes a file");
        };
        assert_eq!(request, notes_write());
        respond
    };
    serve(flat.clone()).ok(FileMutationDone { version: Some(2) });
    serve(flat.clone()).fail(Failure::new(kind::CONFLICT, "changed"));
    serve(flat.clone()).fail(Failure::new(kind::INVALID_NAME, "a name cannot be empty"));
    serve(flat.clone()).fail(Failure::new(kind::STALE_SESSION, "unknown Session"));
    drop(serve(flat));
    let reply = |result| ServerMessage::FileMutated {
        request_id: 12,
        workspace_id: WorkspaceId::from_u64(4),
        result,
    };
    assert_eq!(
        sent.take(),
        [
            reply(FileMutationResult::Done { version: Some(2) }),
            reply(FileMutationResult::Conflict),
            reply(FileMutationResult::Invalid("a name cannot be empty".into())),
            reply(FileMutationResult::Failed("unknown Session".into())),
            reply(FileMutationResult::Failed(Failure::internal().message)),
        ]
    );

    // The Root Directory chooser's request names neither the Server nor the Session.
    let browse = ClientMessage::BrowseDirectory {
        request_id: 13,
        path: "/srv".into(),
    };
    let Ok(call) = compat::accept(browse, &sink) else {
        panic!("a flat Files request is a Call");
    };
    assert_eq!((call.server_id, call.session_id), (None, None));
    let FilesCall::BrowseDirectory(request, respond) = served_files(call) else {
        panic!("the flat request browses a directory");
    };
    assert_eq!(request.path, std::path::Path::new("/srv"));
    respond.fail(Failure::new(kind::IO, "No such file or directory"));
    assert_eq!(
        sent.take(),
        [ServerMessage::BrowsedDirectory {
            request_id: 13,
            result: Err("No such file or directory".into()),
        }]
    );
}

#[test]
fn a_file_call_to_a_0_3_3_server_goes_flat_and_its_reply_keeps_its_kind() {
    assert_eq!(
        compat::request(&write(21)),
        Some(ClientMessage::Workspace {
            server_id: ServerId(7),
            session_id: SessionId(1),
            request_id: 21,
            workspace_id: WorkspaceId::from_u64(4),
            request: WorkspaceRequest::MutateFile {
                mutation: notes_write().mutation,
            },
        })
    );
    let answer = |result| {
        let flat = ServerMessage::FileMutated {
            request_id: 21,
            workspace_id: WorkspaceId::from_u64(4),
            result,
        };
        let Ok(Reply { id, outcome }) = compat::reply(flat, |_| None) else {
            panic!("a flat file mutation reply answers a Call");
        };
        let Answer::MutateFile {
            id: 21, outcome, ..
        } = write(21).request.answer(id, outcome)
        else {
            panic!("the flat reply answers the write");
        };
        outcome
    };
    assert_eq!(
        answer(FileMutationResult::Done { version: Some(2) }),
        Ok(FileMutationDone { version: Some(2) })
    );
    assert!(
        answer(FileMutationResult::Conflict)
            .unwrap_err()
            .is(kind::CONFLICT)
    );
    assert_eq!(
        answer(FileMutationResult::Invalid("a name cannot be empty".into())),
        Err(Failure::new(kind::INVALID_NAME, "a name cannot be empty"))
    );
    assert_eq!(
        answer(FileMutationResult::Failed("permission denied".into())),
        Err(Failure::new(kind::IO, "permission denied"))
    );

    let browse = Call {
        request: FilesRequest::BrowseDirectory(BrowseDirectory {
            path: "/srv".into(),
        })
        .into(),
        ..write(22)
    };
    assert_eq!(
        compat::request(&browse),
        Some(ClientMessage::BrowseDirectory {
            request_id: 22,
            path: "/srv".into(),
        })
    );
    let flat = ServerMessage::BrowsedDirectory {
        request_id: 22,
        result: Err("gone".into()),
    };
    let Ok(Reply { id: 22, outcome }) = compat::reply(flat, |_| None) else {
        panic!("a flat browse reply answers its Call");
    };
    assert_eq!(outcome, Err(Failure::new(kind::REJECTED, "gone")));
}
