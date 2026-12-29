//! Calls (ADR 0104): the envelope on the wire, the one answer each is owed, and a 0.3.3
//! peer's flat members in both directions, compat(0.3.3).

use condr_core::protocol::*;
use condr_core::{FileMutation, FileMutationResult, TeamLogUpdate, WorkspaceId};
use std::sync::{Arc, Mutex};

/// A connection's answers, as the Server queued them.
#[derive(Default)]
struct Sent(Mutex<Vec<ServerMessage>>);

impl ReplySink for Sent {
    fn send(&self, message: ServerMessage) -> bool {
        self.0.lock().unwrap().push(message);
        false
    }

    fn send_then(&self, message: ServerMessage, written: Written) -> bool {
        self.send(message);
        written();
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
            more: false,
        })
    );

    // Dropped by a panic or a forgotten path: the Client is not left waiting.
    drop(served(call(6), Arc::clone(&sink)));
    assert_eq!(
        sent.take(),
        [ServerMessage::Reply(Reply {
            id: 6,
            outcome: Err(Failure::internal()),
            more: false,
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
            more: false,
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

    // `ServerMessage.reply` (45) whose outcome is a member this build lacks, field 5.
    let ServerMessage::Reply(reply) =
        read_message::<_, ServerMessage>(&mut frame(45, &[0x08, 9, 0x2a, 0]).as_slice()).unwrap()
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
    let Ok(Reply { id, outcome, .. }) =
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

/// ADR 0113: every way a Peer-to-peer connection can go crosses the wire, no way at all
/// among them, and a 0.3.3 Server is never asked.
#[test]
fn a_peer_path_crosses_the_wire_and_a_0_3_3_server_is_not_asked_for_one() {
    let request = PeerPathRequest { device: [7; 32] };
    let sent_call = Call {
        request: AdminRequest::GetPeerPath(request.clone()).into(),
        ..revoke(5)
    };
    assert_eq!(compat::request(&sent_call), None);
    for route in [
        None,
        Some(PeerRoute::Direct("203.0.113.5:41641".into())),
        Some(PeerRoute::Relay("la.relay.condr.dev".into())),
    ] {
        let ClientMessage::Call(received) = round_trip(&ClientMessage::Call(sent_call.clone()))
        else {
            panic!("a Call decodes as a Call");
        };
        let (sent, sink) = sink();
        let AdminCall::GetPeerPath(asked, respond) = served_admin(received.inbound(sink)) else {
            panic!("the Call asked for a path");
        };
        assert_eq!(asked, request);
        respond.ok(route.clone());
        let [ServerMessage::Reply(reply)] = &sent.take()[..] else {
            panic!("one Reply answers the Call");
        };
        let ServerMessage::Reply(reply) = round_trip(&ServerMessage::Reply(reply.clone())) else {
            panic!("a Reply decodes as a Reply");
        };
        assert_eq!(
            sent_call.request.clone().answer(reply.id, reply.outcome),
            Answer::GetPeerPath {
                id: 5,
                request: request.clone(),
                outcome: Ok(route),
            }
        );
    }
}

/// ADR 0113: a machine's status crosses the wire whole, one with nothing to say of its GPUs
/// and disks among them, and a 0.3.3 Server is never asked.
#[test]
fn a_machines_status_crosses_the_wire_and_a_0_3_3_server_is_not_asked_for_one() {
    let sent_call = Call {
        request: AdminRequest::GetMachineStatus(()).into(),
        ..revoke(5)
    };
    assert_eq!(compat::request(&sent_call), None);
    let of = |used, total| UsedOf { used, total };
    let gpu = |name: &str, percent, memory| GpuStatus {
        name: name.into(),
        percent,
        memory,
    };
    let whole = MachineStatus {
        os: "Ubuntu 24.04".into(),
        arch: "x86_64".into(),
        cpu_percent: 12,
        memory: of(18 << 30, 32 << 30),
        gpus: vec![
            gpu("NVIDIA GeForce RTX 4090", 38, Some(of(4 << 30, 24 << 30))),
            gpu("", 0, None),
        ],
        disks: vec![DiskStatus {
            mount: "/data".into(),
            space: of(1, 2),
        }],
    };
    for status in [whole, MachineStatus::default()] {
        let ClientMessage::Call(received) = round_trip(&ClientMessage::Call(sent_call.clone()))
        else {
            panic!("a Call decodes as a Call");
        };
        let (sent, sink) = sink();
        let AdminCall::GetMachineStatus((), respond) = served_admin(received.inbound(sink)) else {
            panic!("the Call asked for the machine's status");
        };
        respond.ok(status.clone());
        let [message] = &sent.take()[..] else {
            panic!("one Reply answers the Call");
        };
        let ServerMessage::Reply(reply) = round_trip(message) else {
            panic!("a Reply decodes as a Reply");
        };
        assert_eq!(
            sent_call.request.clone().answer(reply.id, reply.outcome),
            Answer::GetMachineStatus {
                id: 5,
                request: (),
                outcome: Ok(status),
            }
        );
    }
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
    let Ok(Reply { id, outcome, .. }) = compat::reply(revoked(), |answers| {
        (8..)
            .zip(&in_flight)
            .find(|(id, request)| answers(*id, request))
            .map(|(id, _)| id)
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
        let Ok(Reply { id, outcome, .. }) = compat::reply(flat, |_| None) else {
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
    let Ok(Reply {
        id: 22, outcome, ..
    }) = compat::reply(flat, |_| None)
    else {
        panic!("a flat browse reply answers its Call");
    };
    assert_eq!(outcome, Err(Failure::new(kind::REJECTED, "gone")));
}

/// A 0.3.3 Client's Workspace request that fails as a whole is answered in the reply that
/// answers it, with its request id, Workspace and what that reply repeats back.
#[test]
fn a_refused_workspace_request_is_answered_in_its_own_reply() {
    let workspace_id = WorkspaceId::from_u64(4);
    let path = RelativePathBuf::from("src/lib.rs");
    let repository = RelativePathBuf::new();
    fn reason<T>() -> Result<T, String> {
        Err("unknown Server".into())
    }
    let cases = [
        (
            WorkspaceRequest::GitDiff {
                path: path.clone(),
                against: DiffBase::Head,
                full_context: false,
                commit: None,
            },
            ServerMessage::GitDiff {
                request_id: 7,
                workspace_id,
                path: path.clone(),
                result: reason(),
            },
        ),
        (
            WorkspaceRequest::GitOldFile {
                path: path.clone(),
                against: DiffBase::MergeBase,
            },
            ServerMessage::GitOldFile {
                request_id: 7,
                workspace_id,
                path: path.clone(),
                result: reason(),
            },
        ),
        (
            WorkspaceRequest::GitLog {
                from: Vec::new(),
                start: condr_core::LogStart::Head,
                filter: condr_core::LogFilter::default(),
                skip: 0,
                limit: 10,
                repository: repository.clone(),
            },
            ServerMessage::GitLog {
                request_id: 7,
                workspace_id,
                result: reason(),
            },
        ),
        (
            WorkspaceRequest::GitBranches {
                fetch: true,
                start: None,
            },
            ServerMessage::GitBranches {
                request_id: 7,
                workspace_id,
                result: reason(),
            },
        ),
        (
            WorkspaceRequest::GitCommitBranches {
                commit: "abc".into(),
                repository: repository.clone(),
            },
            ServerMessage::GitCommitBranches {
                request_id: 7,
                workspace_id,
                commit: "abc".into(),
                result: reason(),
            },
        ),
        (
            WorkspaceRequest::GitCommit {
                commit: "abc".into(),
                repository,
            },
            ServerMessage::GitCommit {
                request_id: 7,
                workspace_id,
                commit: "abc".into(),
                result: reason(),
            },
        ),
        (
            WorkspaceRequest::WorktreeSetupStatus,
            ServerMessage::WorktreeSetupStatus {
                request_id: 7,
                workspace_id,
                status: None,
            },
        ),
        (
            WorkspaceRequest::WorktreeRemoval,
            ServerMessage::WorktreeRemoval {
                request_id: 7,
                workspace_id,
                result: reason(),
            },
        ),
        (
            WorkspaceRequest::RepositorySettings,
            ServerMessage::RepositorySettings {
                request_id: 7,
                workspace_id,
                result: reason(),
            },
        ),
        (
            WorkspaceRequest::SaveRepositorySettings {
                setup: Some("make".into()),
                teardown: None,
                include: None,
            },
            ServerMessage::RepositorySettings {
                request_id: 7,
                workspace_id,
                result: reason(),
            },
        ),
        (
            WorkspaceRequest::SaveRunConfigurations {
                configurations: Vec::new(),
                renamed: Vec::new(),
            },
            ServerMessage::RepositorySettings {
                request_id: 7,
                workspace_id,
                result: reason(),
            },
        ),
        (
            WorkspaceRequest::ListDirectory { path: path.clone() },
            ServerMessage::Directory {
                request_id: 7,
                workspace_id,
                path: path.clone(),
                result: reason(),
            },
        ),
        (
            WorkspaceRequest::ReadFile { path: path.clone() },
            ServerMessage::FileContent {
                request_id: 7,
                workspace_id,
                path: path.clone(),
                result: reason(),
            },
        ),
        (
            WorkspaceRequest::MutateFile {
                mutation: condr_core::FileMutation::Delete { path },
            },
            ServerMessage::FileMutated {
                request_id: 7,
                workspace_id,
                result: condr_core::FileMutationResult::Failed("unknown Server".into()),
            },
        ),
    ];
    let (sent, sink) = sink();
    for (request, reply) in cases {
        let flat = ClientMessage::Workspace {
            server_id: ServerId(7),
            session_id: SessionId(1),
            request_id: 7,
            workspace_id,
            request: request.clone(),
        };
        let Ok(call) = compat::accept(flat, &sink) else {
            panic!("every flat Workspace request is a Call: {request:?}");
        };
        call.responder
            .fail(Failure::new(kind::STALE_SESSION, "unknown Server"));
        assert_eq!(sent.take(), [reply], "{request:?}");
    }
}

fn run_save() -> SaveRunConfigurations {
    SaveRunConfigurations {
        workspace_id: WorkspaceId::from_u64(4),
        configurations: vec![condr_core::RunConfiguration {
            name: "dev".into(),
            command: "pnpm dev".into(),
            parallel: true,
        }],
        renamed: vec![("serve".into(), "dev".into())],
    }
}

fn worktree_call(id: u64, request: impl Into<Request>) -> Call {
    Call {
        id,
        server_id: ServerId(7),
        session_id: SessionId(1),
        request: request.into(),
    }
}

fn query() -> WorkspaceQuery {
    WorkspaceQuery {
        workspace_id: WorkspaceId::from_u64(4),
    }
}

#[test]
fn a_worktree_or_repository_call_and_its_reply_answer_the_request_they_carry() {
    let (sent, sink) = sink();
    let served = |call: Call| {
        let ClientMessage::Call(received) = round_trip(&ClientMessage::Call(call)) else {
            panic!("a Call decodes as a Call");
        };
        received.inbound(Arc::clone(&sink))
    };
    let answer = |call: &Call| {
        let [ServerMessage::Reply(reply)] = &sent.take()[..] else {
            panic!("one Reply answers the Call");
        };
        let ServerMessage::Reply(reply) = round_trip(&ServerMessage::Reply(reply.clone())) else {
            panic!("a Reply decodes as a Reply");
        };
        call.request.clone().answer(reply.id, reply.outcome)
    };

    let save = worktree_call(3, RepositoryRequest::SaveRunConfigurations(run_save()));
    let InboundCall {
        request: Request::Repository(request),
        responder,
        ..
    } = served(save.clone())
    else {
        panic!("a Repository request is a Repository Call");
    };
    let RepositoryCall::SaveRunConfigurations(request, respond) = request.into_call(responder)
    else {
        panic!("the Call saves run configurations");
    };
    assert_eq!(request, run_save());
    let settings = RepositorySettings {
        repository: "/srv/api".into(),
        include: Some(".env\n".into()),
        worktree_location: "/srv/worktrees".into(),
        ..RepositorySettings::default()
    };
    respond.ok(settings.clone());
    assert_eq!(
        answer(&save),
        Answer::SaveRunConfigurations {
            id: 3,
            request: run_save(),
            outcome: Ok(settings),
        }
    );

    let status = worktree_call(4, WorktreeRequest::GetWorktreeSetupStatus(query()));
    let InboundCall {
        request: Request::Worktree(request),
        responder,
        ..
    } = served(status.clone())
    else {
        panic!("a Worktree request is a Worktree Call");
    };
    let WorktreeCall::GetWorktreeSetupStatus(request, respond) = request.into_call(responder)
    else {
        panic!("the Call asks for a setup's status");
    };
    assert_eq!(request, query());
    respond.ok(Some("running".into()));
    assert_eq!(
        answer(&status),
        Answer::GetWorktreeSetupStatus {
            id: 4,
            request: query(),
            outcome: Ok(Some("running".into())),
        }
    );

    // A refresh asks for no answer: only its failure comes back, with id 0.
    let refresh = |workspace_id| {
        let call = worktree_call(
            0,
            FilesRequest::RefreshWorkspace(RefreshWorkspace { workspace_id }),
        );
        let InboundCall {
            request: Request::Files(request),
            responder,
            ..
        } = served(call)
        else {
            panic!("a refresh is a Files Call");
        };
        let FilesCall::RefreshWorkspace(_, respond) = request.into_call(responder) else {
            panic!("the Call refreshes a Workspace");
        };
        respond
    };
    refresh(WorkspaceId::from_u64(4)).ok(());
    assert_eq!(sent.take(), []);
    refresh(WorkspaceId::from_u64(9))
        .fail(Failure::new(kind::WORKSPACE_NOT_FOUND, "unknown Workspace"));
    assert_eq!(
        sent.take(),
        [ServerMessage::Reply(Reply {
            id: 0,
            outcome: Err(Failure::new(kind::WORKSPACE_NOT_FOUND, "unknown Workspace")),
            more: false,
        })]
    );
}

#[test]
fn a_0_3_3_clients_worktree_and_repository_requests_are_answered_as_they_were() {
    let (sent, sink) = sink();
    let flat = |request| ClientMessage::Workspace {
        server_id: ServerId(7),
        session_id: SessionId(1),
        request_id: 12,
        workspace_id: WorkspaceId::from_u64(4),
        request,
    };
    let accepted = |message| {
        let Ok(call) = compat::accept(message, &sink) else {
            panic!("a flat request is a Call");
        };
        call
    };

    let call = accepted(flat(WorkspaceRequest::WorktreeSetupStatus));
    let Request::Worktree(request) = call.request else {
        panic!("a setup's status is a Worktree Call");
    };
    let WorktreeCall::GetWorktreeSetupStatus(_, respond) = request.into_call(call.responder) else {
        panic!("the flat request asks for a setup's status");
    };
    respond.ok(Some("succeeded".into()));
    assert_eq!(
        sent.take(),
        [ServerMessage::WorktreeSetupStatus {
            request_id: 12,
            workspace_id: WorkspaceId::from_u64(4),
            status: Some("succeeded".into()),
        }]
    );

    // Each of Repository Settings' three requests is answered with its one reply.
    for request in [
        WorkspaceRequest::RepositorySettings,
        WorkspaceRequest::SaveRepositorySettings {
            setup: Some("make".into()),
            teardown: None,
            include: None,
        },
        WorkspaceRequest::SaveRunConfigurations {
            configurations: run_save().configurations,
            renamed: run_save().renamed,
        },
    ] {
        let call = accepted(flat(request.clone()));
        let Request::Repository(served) = call.request else {
            panic!("{request:?} is a Repository Call");
        };
        let settings = RepositorySettings {
            repository: "/srv/api".into(),
            ..RepositorySettings::default()
        };
        let respond = call.responder;
        match served.into_call(respond) {
            RepositoryCall::GetRepositorySettings(asked, respond) => {
                assert_eq!(asked, query());
                respond.ok(settings.clone())
            }
            RepositoryCall::SaveRepositorySettings(asked, respond) => {
                assert_eq!(asked.setup.as_deref(), Some("make"));
                respond.ok(settings.clone())
            }
            RepositoryCall::SaveRunConfigurations(asked, respond) => {
                assert_eq!(asked, run_save());
                respond.fail(Failure::new(
                    kind::INVALID,
                    "two run configurations are named dev",
                ))
            }
        };
        let result = match request {
            WorkspaceRequest::SaveRunConfigurations { .. } => {
                Err("two run configurations are named dev".into())
            }
            _ => Ok(settings),
        };
        assert_eq!(
            sent.take(),
            [ServerMessage::RepositorySettings {
                request_id: 12,
                workspace_id: WorkspaceId::from_u64(4),
                result,
            }]
        );
    }

    // A refresh has no reply: success is silence and a refusal a bare error.
    let refresh = || ClientMessage::RefreshWorkspace {
        server_id: ServerId(7),
        session_id: SessionId(1),
        workspace_id: WorkspaceId::from_u64(4),
    };
    for failure in [None, Some("unknown Workspace")] {
        let call = accepted(refresh());
        assert_eq!(
            (call.server_id, call.session_id),
            (Some(ServerId(7)), Some(SessionId(1)))
        );
        let Request::Files(request) = call.request else {
            panic!("a refresh is a Files Call");
        };
        let FilesCall::RefreshWorkspace(asked, respond) = request.into_call(call.responder) else {
            panic!("the flat request refreshes a Workspace");
        };
        assert_eq!(asked.workspace_id, WorkspaceId::from_u64(4));
        match failure {
            None => respond.ok(()),
            Some(message) => respond.fail(Failure::new(kind::WORKSPACE_NOT_FOUND, message)),
        };
        assert_eq!(
            sent.take(),
            failure
                .map(|message| ServerMessage::Error {
                    message: message.into(),
                })
                .into_iter()
                .collect::<Vec<_>>()
        );
    }
}

#[test]
fn a_worktree_or_repository_call_to_a_0_3_3_server_goes_flat_and_its_reply_finds_it() {
    let flat = |request_id, request| ClientMessage::Workspace {
        server_id: ServerId(7),
        session_id: SessionId(1),
        request_id,
        workspace_id: WorkspaceId::from_u64(4),
        request,
    };
    let status = worktree_call(21, WorktreeRequest::GetWorktreeSetupStatus(query()));
    let removal = worktree_call(22, WorktreeRequest::PreviewWorktreeRemoval(query()));
    let read = worktree_call(23, RepositoryRequest::GetRepositorySettings(query()));
    let save = worktree_call(24, RepositoryRequest::SaveRunConfigurations(run_save()));
    assert_eq!(
        compat::request(&status),
        Some(flat(21, WorkspaceRequest::WorktreeSetupStatus))
    );
    assert_eq!(
        compat::request(&removal),
        Some(flat(22, WorkspaceRequest::WorktreeRemoval))
    );
    assert_eq!(
        compat::request(&read),
        Some(flat(23, WorkspaceRequest::RepositorySettings))
    );
    assert_eq!(
        compat::request(&save),
        Some(flat(
            24,
            WorkspaceRequest::SaveRunConfigurations {
                configurations: run_save().configurations,
                renamed: run_save().renamed,
            }
        ))
    );
    let refresh = worktree_call(
        0,
        FilesRequest::RefreshWorkspace(RefreshWorkspace {
            workspace_id: WorkspaceId::from_u64(4),
        }),
    );
    assert_eq!(
        compat::request(&refresh),
        Some(ClientMessage::RefreshWorkspace {
            server_id: ServerId(7),
            session_id: SessionId(1),
            workspace_id: WorkspaceId::from_u64(4),
        })
    );

    let answer = |call: &Call, flat| {
        let Ok(Reply { id, outcome, .. }) = compat::reply(flat, |_| None) else {
            panic!("a flat reply answers a Call");
        };
        assert_eq!(id, call.id);
        call.request.clone().answer(id, outcome)
    };
    assert_eq!(
        answer(
            &status,
            ServerMessage::WorktreeSetupStatus {
                request_id: 21,
                workspace_id: WorkspaceId::from_u64(4),
                status: None,
            }
        ),
        Answer::GetWorktreeSetupStatus {
            id: 21,
            request: query(),
            outcome: Ok(None),
        }
    );
    assert_eq!(
        answer(
            &removal,
            ServerMessage::WorktreeRemoval {
                request_id: 22,
                workspace_id: WorkspaceId::from_u64(4),
                result: Err("Condr can only remove worktrees it created".into()),
            }
        )
        .failure(),
        Some(&Failure::new(
            kind::REJECTED,
            "Condr can only remove worktrees it created"
        ))
    );
    // One reply member answers Repository Settings' three requests, each by its id.
    let settings = RepositorySettings {
        repository: "/srv/api".into(),
        ..RepositorySettings::default()
    };
    for call in [&read, &save] {
        let flat = ServerMessage::RepositorySettings {
            request_id: call.id,
            workspace_id: WorkspaceId::from_u64(4),
            result: Ok(settings.clone()),
        };
        let answered = answer(call, flat);
        assert_eq!(answered.id(), call.id);
        assert_eq!(answered.failure(), None);
    }
}

fn task_start() -> TaskStart {
    TaskStart {
        task: condr_core::TaskId::from_u128(4),
        place: Some(condr_core::StartPlace::Continue),
        agent: condr_core::AgentKind::Claude,
        setup: condr_core::WorktreeSetup::IfApproved,
        chat: false,
    }
}

fn start_call(id: u64) -> Call {
    Call {
        id,
        server_id: ServerId(7),
        session_id: SessionId(1),
        request: TaskRequest::StartTask(task_start()).into(),
    }
}

fn started() -> TaskStarted {
    TaskStarted {
        workspace_id: WorkspaceId::from_u64(2),
        tab_id: condr_core::TabId::from_u64(3),
        pane_id: condr_core::PaneId::from_u64(5),
    }
}

/// A Start's failure: the Agent is not on PATH, at the step `agent`.
fn agent_unavailable() -> Failure {
    Failure::new(
        kind::AGENT_UNAVAILABLE,
        "claude is not executable on the Server's PATH",
    )
    .with_detail("step", "agent")
}

fn written_task() -> condr_core::Task {
    condr_core::Task {
        id: condr_core::TaskId::from_u128(4),
        title: "Write it".into(),
        description: Some("the details".into()),
        repository: None,
        order: 0,
        archived: false,
        workspace: None,
        made_workspace: false,
        starting: false,
        last: None,
    }
}

/// What the Server hands `TaskService`'s code for `call`.
fn served_task(call: InboundCall) -> TaskCall {
    let Request::Task(request) = call.request else {
        panic!("a Task request is a Task Call");
    };
    request.into_call(call.responder)
}

#[test]
fn a_task_call_and_its_reply_answer_the_request_they_carry_and_a_failure_keeps_its_step() {
    for (id, outcome) in [(3, Ok(started())), (4, Err(agent_unavailable()))] {
        let sent_call = start_call(id);
        let ClientMessage::Call(received) = round_trip(&ClientMessage::Call(sent_call.clone()))
        else {
            panic!("a Call decodes as a Call");
        };
        assert_eq!(received, sent_call);
        let (sent, sink) = sink();
        let TaskCall::StartTask(request, respond) = served_task(received.inbound(sink)) else {
            panic!("the Call starts a Task");
        };
        assert_eq!(request, task_start());
        respond.answer(outcome.clone());
        let [ServerMessage::Reply(reply)] = &sent.take()[..] else {
            panic!("one Reply answers the Call");
        };
        let ServerMessage::Reply(reply) = round_trip(&ServerMessage::Reply(reply.clone())) else {
            panic!("a Reply decodes as a Reply");
        };
        assert_eq!(
            sent_call.request.answer(reply.id, reply.outcome),
            Answer::StartTask {
                id,
                request: task_start(),
                outcome,
            }
        );
    }
}

#[test]
fn a_0_3_3_clients_task_request_is_answered_as_it_was() {
    let (sent, sink) = sink();
    let accept = |command: TaskRequest| {
        let flat = ClientMessage::Task {
            server_id: ServerId(7),
            request_id: 5,
            command,
        };
        let Ok(call) = compat::accept(flat, &sink) else {
            panic!("a flat Task request is a Call");
        };
        assert_eq!((call.server_id, call.session_id), (Some(ServerId(7)), None));
        call
    };
    let task = || TaskRequest::GetTask(condr_core::TaskId::from_u128(4));
    let TaskCall::GetTask(_, respond) = served_task(accept(task())) else {
        panic!("the flat request gets a Task");
    };
    respond.ok(written_task());
    let TaskCall::ListTasks(_, respond) =
        served_task(accept(TaskRequest::ListTasks(TaskList { archived: false })))
    else {
        panic!("the flat request lists the Tasks");
    };
    respond.ok(vec![written_task().summary()]);
    let TaskCall::DeleteTask(_, respond) = served_task(accept(TaskRequest::DeleteTask(
        condr_core::TaskId::from_u128(4),
    ))) else {
        panic!("the flat request deletes a Task");
    };
    respond.ok(());
    let TaskCall::StartTask(_, respond) = served_task(accept(TaskRequest::StartTask(task_start())))
    else {
        panic!("the flat request starts a Task");
    };
    respond.fail(agent_unavailable());
    // Refused before its method's code: another Server's, or one without Tasks.
    accept(task())
        .responder
        .fail(Failure::new(kind::STALE_SESSION, "unknown Server"));
    accept(task()).responder.fail(Failure::unsupported());
    let answers = sent.take();
    assert_eq!(
        answers,
        [
            ServerMessage::Task {
                request_id: 5,
                result: Ok(TaskReply::Task(written_task())),
            },
            ServerMessage::Task {
                request_id: 5,
                result: Ok(TaskReply::Tasks(vec![written_task().summary()])),
            },
            ServerMessage::Task {
                request_id: 5,
                result: Ok(TaskReply::Done),
            },
            ServerMessage::Task {
                request_id: 5,
                result: Err(agent_unavailable()),
            },
            ServerMessage::Task {
                request_id: 5,
                result: Err(Failure::new(kind::INVALID_TASK, "unknown Server")),
            },
            ServerMessage::Error {
                message: UNSUPPORTED_REQUEST.into(),
            },
        ]
    );
    for answer in &answers {
        assert_eq!(&round_trip(answer), answer, "the step crosses the wire");
    }
}

#[test]
fn a_task_call_to_a_0_3_3_server_goes_flat_and_its_reply_answers_it() {
    assert_eq!(
        compat::request(&start_call(8)),
        Some(ClientMessage::Task {
            server_id: ServerId(7),
            request_id: 8,
            command: TaskRequest::StartTask(task_start()),
        })
    );
    for (result, outcome) in [
        (Ok(TaskReply::Started(started())), Ok(started())),
        (Err(agent_unavailable()), Err(agent_unavailable())),
    ] {
        let Ok(Reply {
            id, outcome: reply, ..
        }) = compat::reply(
            ServerMessage::Task {
                request_id: 8,
                result,
            },
            |_| None,
        )
        else {
            panic!("the flat reply answers the Call its id names");
        };
        assert_eq!(
            start_call(8).request.answer(id, reply),
            Answer::StartTask {
                id: 8,
                request: task_start(),
                outcome,
            }
        );
    }
    // A Server that predates Tasks refuses them with the bare error that names none.
    assert!(compat::refused_by_name(&start_call(8).request));
}

fn team_call(id: u64, request: TeamRequest) -> Call {
    Call {
        id,
        server_id: ServerId(7),
        session_id: SessionId(1),
        request: request.into(),
    }
}

fn send_to_dev() -> TeamRunRequest {
    TeamRunRequest {
        target: condr_core::RunTarget::Run(condr_core::TeamRunId::from_u128(3)),
        caller: Some(condr_core::PaneId::from_u64(2)),
        action: condr_core::RunAction::Send {
            to: "dev".into(),
            message: "do it".into(),
        },
    }
}

fn sent_to_dev() -> TeamSent {
    TeamSent {
        run: condr_core::TeamRunId::from_u128(3),
        recipients: vec!["dev-1".into()],
    }
}

fn pair() -> condr_core::Team {
    condr_core::Team {
        id: Some(condr_core::TeamId::from_u128(9)),
        name: "pair".into(),
        description: String::new(),
        max_members: 2,
        roles: vec![condr_core::Role {
            name: "lead".into(),
            agent: condr_core::AgentKind::Claude,
            description: String::new(),
            prompt: String::new(),
            leader: true,
        }],
    }
}

fn member_started() -> TeamMemberStarted {
    TeamMemberStarted {
        run: condr_core::TeamRunId::from_u128(3),
        tab: condr_core::TabId::from_u64(4),
        member: condr_core::MemberStatus {
            name: "lead-1".into(),
            role: "lead".into(),
            agent: condr_core::AgentKind::Claude,
            pane: condr_core::PaneId::from_u64(5),
            leader: true,
            state: condr_core::AgentState::Working,
            queued: 0,
        },
        warnings: vec![],
    }
}

/// What the Server hands `TeamService`'s code for `call`.
fn served_team(call: InboundCall) -> TeamCall {
    let Request::Team(request) = call.request else {
        panic!("a Team request is a Team Call");
    };
    request.into_call(call.responder)
}

#[test]
fn a_team_call_and_its_reply_answer_the_run_action_they_carry() {
    let no_run = Failure::new(kind::NO_TEAM_RUN, "no Team run here");
    for (id, outcome) in [
        (3, Ok(TeamRunResponse::Sent(sent_to_dev()))),
        (4, Err(no_run)),
    ] {
        let sent_call = team_call(id, TeamRequest::ActOnTeamRun(send_to_dev()));
        let ClientMessage::Call(received) = round_trip(&ClientMessage::Call(sent_call.clone()))
        else {
            panic!("a Call decodes as a Call");
        };
        assert_eq!(received, sent_call);
        let (sent, sink) = sink();
        let TeamCall::ActOnTeamRun(request, respond) = served_team(received.inbound(sink)) else {
            panic!("the Call acts on a run");
        };
        assert_eq!(request, send_to_dev());
        respond.answer(outcome.clone());
        let [ServerMessage::Reply(reply)] = &sent.take()[..] else {
            panic!("one Reply answers the Call");
        };
        let ServerMessage::Reply(reply) = round_trip(&ServerMessage::Reply(reply.clone())) else {
            panic!("a Reply decodes as a Reply");
        };
        assert_eq!(
            sent_call.request.answer(reply.id, reply.outcome),
            Answer::ActOnTeamRun {
                id,
                request: send_to_dev(),
                outcome,
            }
        );
    }
}

#[test]
fn a_team_answer_too_big_for_a_frame_fails_rather_than_closing_the_connection() {
    let entry = |id| condr_core::TeamLogEntry {
        id,
        at: 0,
        event: condr_core::TeamLogEvent::Message(condr_core::TeamMessage {
            from: "lead-1".into(),
            to: "dev-1".into(),
            text: "x".repeat(1024 * 1024),
            file: None,
            deliveries: vec![],
        }),
    };
    let log = TeamLog {
        run: condr_core::TeamRunId::from_u128(3),
        entries: (1..=3).map(entry).collect(),
    };
    let request = TeamRunRequest {
        action: condr_core::RunAction::Log,
        ..send_to_dev()
    };
    let (sent, replies) = sink();
    let TeamCall::ActOnTeamRun(_, respond) =
        served_team(team_call(3, TeamRequest::ActOnTeamRun(request)).inbound(replies))
    else {
        panic!("the Call acts on a run");
    };
    respond.ok(TeamRunResponse::Log(log.clone()));
    let [
        ServerMessage::Reply(Reply {
            outcome: Err(failure),
            ..
        }),
    ] = &sent.take()[..]
    else {
        panic!("the oversized answer is a failure");
    };
    assert_eq!(failure.kind, kind::INTERNAL_ERROR);
    assert!(failure.message.starts_with("the answer cannot be sent"));

    // A 0.3.3 Client hears it as its Team error.
    let flat = ClientMessage::Team {
        server_id: ServerId(7),
        request_id: 5,
        command: TeamRequest::ActOnTeamRun(TeamRunRequest {
            action: condr_core::RunAction::Log,
            ..send_to_dev()
        }),
    };
    let (sent, replies) = sink();
    let Ok(call) = compat::accept(flat, &replies) else {
        panic!("a flat Team request is a Call");
    };
    let TeamCall::ActOnTeamRun(_, respond) = served_team(call) else {
        panic!("the flat request acts on a run");
    };
    respond.ok(TeamRunResponse::Log(log));
    let [
        ServerMessage::Team {
            request_id: 5,
            result: Err(failure),
        },
    ] = &sent.take()[..]
    else {
        panic!("the oversized answer is a Team error");
    };
    assert_eq!(failure.kind, kind::INTERNAL_ERROR);
}

#[test]
fn a_0_3_3_clients_team_request_is_answered_as_it_was() {
    let (sent, sink) = sink();
    let accept = |command: TeamRequest| {
        let flat = ClientMessage::Team {
            server_id: ServerId(7),
            request_id: 5,
            command,
        };
        let Ok(call) = compat::accept(flat, &sink) else {
            panic!("a flat Team request is a Call");
        };
        assert_eq!((call.server_id, call.session_id), (Some(ServerId(7)), None));
        call
    };
    let TeamCall::ListTeams((), respond) = served_team(accept(TeamRequest::ListTeams(()))) else {
        panic!("the flat request lists the Teams");
    };
    respond.ok(vec![pair()]);
    let TeamCall::DeleteTeam(_, respond) =
        served_team(accept(TeamRequest::DeleteTeam("pair".into())))
    else {
        panic!("the flat request deletes a Team");
    };
    respond.ok(());
    let start = TeamStart {
        team: "pair".into(),
        workspace: None,
        message: None,
        caller: None,
    };
    let TeamCall::StartTeam(_, respond) = served_team(accept(TeamRequest::StartTeam(start))) else {
        panic!("the flat request starts a run");
    };
    respond.ok(member_started());
    let TeamCall::ActOnTeamRun(_, respond) =
        served_team(accept(TeamRequest::ActOnTeamRun(send_to_dev())))
    else {
        panic!("the flat request acts on a run");
    };
    respond.ok(TeamRunResponse::Sent(sent_to_dev()));
    let TeamCall::ActOnTeamRun(_, respond) =
        served_team(accept(TeamRequest::ActOnTeamRun(send_to_dev())))
    else {
        panic!("the flat request acts on a run");
    };
    respond.fail(Failure::new(kind::MEMBER_NOT_FOUND, "no Member dev"));
    // Refused before its method's code: another Server's, or one without Teams.
    accept(TeamRequest::ListTeams(()))
        .responder
        .fail(Failure::new(kind::STALE_SESSION, "unknown Server"));
    accept(TeamRequest::ListTeams(()))
        .responder
        .fail(Failure::unsupported());
    let refused = || ServerMessage::Error {
        message: UNSUPPORTED_REQUEST.into(),
    };
    let answers = sent.take();
    assert_eq!(
        answers,
        [
            ServerMessage::Team {
                request_id: 5,
                result: Ok(TeamReply::Teams(vec![pair()])),
            },
            ServerMessage::Team {
                request_id: 5,
                result: Ok(TeamReply::Done),
            },
            ServerMessage::Team {
                request_id: 5,
                result: Ok(TeamReply::Member(member_started())),
            },
            ServerMessage::Team {
                request_id: 5,
                result: Ok(TeamReply::Sent(sent_to_dev())),
            },
            ServerMessage::Team {
                request_id: 5,
                result: Err(Failure::new(kind::MEMBER_NOT_FOUND, "no Member dev")),
            },
            refused(),
            refused(),
        ]
    );
    for answer in &answers {
        assert_eq!(&round_trip(answer), answer, "the code crosses the wire");
    }
}

#[test]
fn a_team_call_to_a_0_3_3_server_goes_flat_and_its_reply_answers_it() {
    let run = team_call(8, TeamRequest::ActOnTeamRun(send_to_dev()));
    assert_eq!(
        compat::request(&run),
        Some(ClientMessage::Team {
            server_id: ServerId(7),
            request_id: 8,
            command: TeamRequest::ActOnTeamRun(send_to_dev()),
        })
    );
    let delete = team_call(9, TeamRequest::DeleteTeam("pair".into()));
    let in_flight = [(8, &run.request), (9, &delete.request)];
    let reply = |request_id, result| {
        let Ok(Reply { id, outcome, .. }) =
            compat::reply(ServerMessage::Team { request_id, result }, |answers| {
                in_flight
                    .iter()
                    .find(|(id, request)| answers(*id, request))
                    .map(|(id, _)| *id)
            })
        else {
            panic!("the flat reply answers the Call its id names");
        };
        (id, outcome)
    };
    // A bare Done answers a run's action or a Delete; the Call its id names tells which.
    let (id, outcome) = reply(8, Ok(TeamReply::Done));
    assert_eq!(
        run.request.clone().answer(id, outcome),
        Answer::ActOnTeamRun {
            id: 8,
            request: send_to_dev(),
            outcome: Ok(TeamRunResponse::Done),
        }
    );
    let (id, outcome) = reply(9, Ok(TeamReply::Done));
    assert_eq!(
        delete.request.clone().answer(id, outcome),
        Answer::DeleteTeam {
            id: 9,
            request: "pair".into(),
            outcome: Ok(()),
        }
    );
    let (id, outcome) = reply(8, Ok(TeamReply::Member(member_started())));
    assert_eq!(
        run.request.clone().answer(id, outcome),
        Answer::ActOnTeamRun {
            id: 8,
            request: send_to_dev(),
            outcome: Ok(TeamRunResponse::Member(member_started())),
        }
    );
    let no_run = Failure::new(kind::NO_TEAM_RUN, "no Team run here");
    let (id, outcome) = reply(8, Err(no_run.clone()));
    assert_eq!(
        run.request.clone().answer(id, outcome),
        Answer::ActOnTeamRun {
            id: 8,
            request: send_to_dev(),
            outcome: Err(no_run),
        }
    );
    // A Server that predates Teams, or keeps none, refuses them with the bare error.
    assert!(compat::refused_by_name(&run.request));
}

/// A start names the past conversation it goes on with (ADR 0115).
#[test]
fn a_start_with_a_conversation_round_trips() {
    let start = agent_call(
        3,
        AgentRequest::StartAgent(condr_core::protocol::AgentStart {
            name: "worker".into(),
            kind: condr_core::AgentKind::Codex,
            pane_id: condr_core::PaneId::from_u64(5),
            args: Vec::new(),
            timeout_ms: 30_000,
            conversation: Some("019b-old".into()),
            here: true,
        }),
    );
    assert_eq!(
        round_trip(&ClientMessage::Call(start.clone())),
        ClientMessage::Call(start)
    );
}

fn agent_call(id: u64, request: AgentRequest) -> Call {
    Call {
        id,
        server_id: ServerId(7),
        session_id: SessionId(1),
        request: request.into(),
    }
}

fn wait_for_idle() -> AgentWait {
    AgentWait {
        target: "worker".into(),
        until: vec![condr_core::AgentState::Idle],
        timeout_ms: 60_000,
    }
}

fn worker() -> AgentInfo {
    AgentInfo {
        pane_id: condr_core::PaneId::from_u64(5),
        name: Some("worker".into()),
        agent: condr_core::AgentSnapshot {
            session_id: Some("fixture".into()),
            kind: condr_core::AgentKind::Claude,
            state: condr_core::AgentState::Idle,
            detail: None,
        },
        launch_pending: false,
        chat: Some(condr_core::protocol::AgentChat {
            queued: 2,
            paused: Some(condr_core::chat::PauseReason::TurnFailed),
        }),
    }
}

fn codex_hooks() -> AgentHooks {
    AgentHooks {
        agent: condr_core::AgentKind::Codex,
        action: condr_core::agent_hooks::HooksAction::Status,
    }
}

fn hooks_report() -> condr_core::agent_hooks::HooksReport {
    condr_core::agent_hooks::HooksReport {
        agent: condr_core::AgentKind::Codex,
        path: "/home/me/.codex/hooks.json".into(),
        state: condr_core::agent_hooks::HooksState::Installed,
        note: None,
        warning: None,
    }
}

fn claude_on_path() -> AgentInstallations {
    vec![condr_core::agent_discovery::AgentInstallation {
        kind: condr_core::AgentKind::Claude,
        executable: "/usr/bin/claude".into(),
    }]
}

fn timed_out() -> Failure {
    Failure::new(kind::AGENT_TIMEOUT, "timed out waiting for Pane 5")
}

/// What the Server hands `AgentService`'s code for `call`.
fn served_agent(call: InboundCall) -> AgentCall {
    let Request::Agent(request) = call.request else {
        panic!("an Agent request is an Agent Call");
    };
    request.into_call(call.responder)
}

#[test]
fn an_agent_call_and_its_reply_answer_the_request_they_carry_and_a_failure_keeps_its_code() {
    for (id, outcome) in [(3, Ok(worker())), (4, Err(timed_out()))] {
        let sent_call = agent_call(id, AgentRequest::WaitAgent(wait_for_idle()));
        let ClientMessage::Call(received) = round_trip(&ClientMessage::Call(sent_call.clone()))
        else {
            panic!("a Call decodes as a Call");
        };
        assert_eq!(received, sent_call);
        let (sent, sink) = sink();
        let AgentCall::WaitAgent(request, respond) = served_agent(received.inbound(sink)) else {
            panic!("the Call waits on an Agent");
        };
        assert_eq!(request, wait_for_idle());
        respond.answer(outcome.clone());
        let [ServerMessage::Reply(reply)] = &sent.take()[..] else {
            panic!("one Reply answers the Call");
        };
        let ServerMessage::Reply(reply) = round_trip(&ServerMessage::Reply(reply.clone())) else {
            panic!("a Reply decodes as a Reply");
        };
        assert_eq!(
            sent_call.request.answer(reply.id, reply.outcome),
            Answer::WaitAgent {
                id,
                request: wait_for_idle(),
                outcome,
            }
        );
    }
}

#[test]
fn a_0_3_3_clients_agent_request_is_answered_as_it_was() {
    let (sent, sink) = sink();
    let accept = |command: AgentRequest| {
        let flat = round_trip(&ClientMessage::Agent {
            server_id: ServerId(7),
            session_id: SessionId(1),
            command,
        });
        let Ok(call) = compat::accept(flat, &sink) else {
            panic!("a flat Agent request is a Call");
        };
        assert_eq!(
            (call.server_id, call.session_id),
            (Some(ServerId(7)), Some(SessionId(1)))
        );
        call
    };
    let AgentCall::AgentHooks(request, respond) =
        served_agent(accept(AgentRequest::AgentHooks(codex_hooks())))
    else {
        panic!("the flat request reports an agent's hooks");
    };
    assert_eq!(request, codex_hooks());
    respond.ok(hooks_report());
    let AgentCall::ListAvailableAgents((), respond) =
        served_agent(accept(AgentRequest::ListAvailableAgents(())))
    else {
        panic!("the flat request lists the Agents on PATH");
    };
    respond.ok(claude_on_path());
    let AgentCall::WaitAgent(_, respond) =
        served_agent(accept(AgentRequest::WaitAgent(wait_for_idle())))
    else {
        panic!("the flat request waits on an Agent");
    };
    respond.ok(worker());
    let AgentCall::WaitAgent(_, respond) =
        served_agent(accept(AgentRequest::WaitAgent(wait_for_idle())))
    else {
        panic!("the flat request waits on an Agent");
    };
    respond.fail(timed_out());
    // Refused before its method's code: another Server's or Session's.
    accept(AgentRequest::ListAgents(()))
        .responder
        .fail(Failure::new(kind::STALE_SESSION, "unknown Session"));
    let answers = sent.take();
    assert_eq!(
        answers,
        [
            ServerMessage::AgentResult {
                result: Ok(AgentReply::Hooks(hooks_report())),
            },
            ServerMessage::AgentResult {
                result: Ok(AgentReply::Available(claude_on_path())),
            },
            ServerMessage::AgentResult {
                result: Ok(AgentReply::Ready(worker())),
            },
            ServerMessage::AgentResult {
                result: Err(timed_out()),
            },
            ServerMessage::AgentResult {
                result: Err(Failure::new(
                    kind::INVALID_AGENT_REQUEST,
                    "unknown Server/Session or Server is stopping",
                )),
            },
        ]
    );
    for answer in &answers {
        assert_eq!(&round_trip(answer), answer, "the code crosses the wire");
    }
}

#[test]
fn an_agent_call_to_a_0_3_3_server_goes_flat_and_its_id_less_reply_finds_it() {
    let wait = agent_call(8, AgentRequest::WaitAgent(wait_for_idle()));
    assert_eq!(
        compat::request(&wait),
        Some(ClientMessage::Agent {
            server_id: ServerId(7),
            session_id: SessionId(1),
            command: AgentRequest::WaitAgent(wait_for_idle()),
        })
    );
    let available = agent_call(5, AgentRequest::ListAvailableAgents(()));
    let hooks = agent_call(6, AgentRequest::AgentHooks(codex_hooks()));
    let in_flight = [
        (5, &available.request),
        (6, &hooks.request),
        (8, &wait.request),
    ];
    let reply = |result| {
        let Ok(Reply { id, outcome, .. }) =
            compat::reply(ServerMessage::AgentResult { result }, |answers| {
                in_flight
                    .iter()
                    .filter(|(id, request)| answers(*id, request))
                    .map(|(id, _)| *id)
                    .min()
            })
        else {
            panic!("the flat reply answers a Call in flight");
        };
        (id, outcome)
    };
    // An answer finds the oldest Call of the method it answers.
    let (id, outcome) = reply(Ok(AgentReply::Ready(worker())));
    assert_eq!(
        wait.request.clone().answer(id, outcome),
        Answer::WaitAgent {
            id: 8,
            request: wait_for_idle(),
            outcome: Ok(worker()),
        }
    );
    let (id, outcome) = reply(Ok(AgentReply::Hooks(hooks_report())));
    assert_eq!(
        hooks.request.clone().answer(id, outcome),
        Answer::AgentHooks {
            id: 6,
            request: codex_hooks(),
            outcome: Ok(hooks_report()),
        }
    );
    // An error names no method: it is the oldest Agent Call's, its code its kind.
    let (id, outcome) = reply(Err(timed_out()));
    assert_eq!(
        available.request.clone().answer(id, outcome),
        Answer::ListAvailableAgents {
            id: 5,
            request: (),
            outcome: Err(timed_out()),
        }
    );
    // With no Call of its method in flight it is no Call's.
    assert!(
        compat::reply(
            ServerMessage::AgentResult {
                result: Ok(AgentReply::List(vec![worker()])),
            },
            |answers| {
                in_flight
                    .iter()
                    .filter(|(id, request)| answers(*id, request))
                    .map(|(id, _)| *id)
                    .min()
            },
        )
        .is_err()
    );
}

fn skill_report() -> condr_core::agent_skill::SkillReport {
    use condr_core::agent_skill::{AgentSkillState, SkillReport, SkillState};
    SkillReport {
        state: SkillState::Outdated,
        agents: vec![AgentSkillState {
            agent: condr_core::AgentKind::Claude,
            path: "/home/me/.claude/skills/condr/SKILL.md".into(),
            state: SkillState::Missing,
        }],
    }
}

#[test]
fn a_skill_call_answers_the_skill_it_reports_and_no_0_3_3_server_is_sent_one() {
    let install = AgentSkill {
        action: condr_core::agent_skill::SkillAction::Install,
    };
    let sent_call = agent_call(9, AgentRequest::AgentSkill(install));
    let ClientMessage::Call(received) = round_trip(&ClientMessage::Call(sent_call.clone())) else {
        panic!("a Call decodes as a Call");
    };
    assert_eq!(received, sent_call);
    let (sent, sink) = sink();
    let AgentCall::AgentSkill(request, respond) = served_agent(received.inbound(sink)) else {
        panic!("the Call is about the Skill");
    };
    assert_eq!(request, install);
    respond.ok(skill_report());
    let [ServerMessage::Reply(reply)] = &sent.take()[..] else {
        panic!("one Reply answers the Call");
    };
    let ServerMessage::Reply(reply) = round_trip(&ServerMessage::Reply(reply.clone())) else {
        panic!("a Reply decodes as a Reply");
    };
    assert_eq!(
        sent_call.request.clone().answer(reply.id, reply.outcome),
        Answer::AgentSkill {
            id: 9,
            request: install,
            outcome: Ok(skill_report()),
        }
    );
    // A 0.3.3 Server has no Skill: the Client answers the Call refused instead.
    assert_eq!(compat::request(&sent_call), None);
}

#[test]
fn an_agent_is_marked_unread_by_its_pane_and_no_0_3_3_server_is_asked_to() {
    let unread = condr_core::protocol::AgentUnread {
        pane_id: condr_core::PaneId::from_u64(5),
        unread: true,
    };
    let sent_call = agent_call(9, AgentRequest::SetAgentUnread(unread));
    let ClientMessage::Call(received) = round_trip(&ClientMessage::Call(sent_call.clone())) else {
        panic!("a Call decodes as a Call");
    };
    assert_eq!(received, sent_call);
    assert_eq!(compat::request(&sent_call), None);
}

fn rename(workspace: u64) -> LayoutCommand {
    LayoutCommand::RenameWorkspace {
        workspace_id: WorkspaceId::from_u64(workspace),
        name: "api".into(),
    }
}

fn layout_call(id: u64) -> Call {
    Call {
        id,
        server_id: ServerId(7),
        session_id: SessionId(1),
        request: LayoutRequest::ApplyLayout(rename(4)).into(),
    }
}

fn read_call(id: u64, pane: u64) -> Call {
    Call {
        id,
        server_id: ServerId(7),
        session_id: SessionId(1),
        request: PaneRequest::ReadPane(ReadPane {
            pane_id: condr_core::PaneId::from_u64(pane),
            lines: 20,
        })
        .into(),
    }
}

fn applied() -> LayoutApplied {
    LayoutApplied {
        sequence: 12,
        result: LayoutResult::Changed,
    }
}

fn pane_text(pane: u64) -> PaneText {
    PaneText {
        pane_id: condr_core::PaneId::from_u64(pane),
        text: "$ ls".into(),
    }
}

fn served_layout(call: InboundCall) -> Respond<LayoutApplied> {
    let InboundCall {
        request, responder, ..
    } = call;
    let Request::Layout(request) = request else {
        panic!("the Call applies a Layout command");
    };
    let LayoutCall::ApplyLayout(_, respond) = request.into_call(responder);
    respond
}

fn served_read(call: InboundCall) -> Respond<PaneText> {
    let InboundCall {
        request, responder, ..
    } = call;
    let Request::Pane(request) = request else {
        panic!("the Call reads a Pane");
    };
    let PaneCall::ReadPane(_, respond) = request.into_call(responder) else {
        panic!("the Call reads a Pane");
    };
    respond
}

fn copy_call(id: u64, pane: u64) -> Call {
    let at = |column, side| condr_core::TerminalPosition {
        row: 1,
        column,
        side,
    };
    Call {
        id,
        server_id: ServerId(7),
        session_id: SessionId(1),
        request: PaneRequest::CopySelection(CopySelection {
            pane_id: condr_core::PaneId::from_u64(pane),
            selection: Some(condr_core::TerminalSelection {
                start: at(0, condr_core::TerminalSide::Left),
                end: at(3, condr_core::TerminalSide::Right),
                display_offset: 7,
            }),
        })
        .into(),
    }
}

fn copied(pane: u64, text: Option<&str>) -> TerminalCopied {
    TerminalCopied {
        pane_id: condr_core::PaneId::from_u64(pane),
        text: text.map(Into::into),
    }
}

fn served_copy(call: InboundCall) -> Respond<TerminalCopied> {
    let InboundCall {
        request, responder, ..
    } = call;
    let Request::Pane(request) = request else {
        panic!("the Call copies a selection");
    };
    let PaneCall::CopySelection(_, respond) = request.into_call(responder) else {
        panic!("the Call copies a selection");
    };
    respond
}

#[test]
fn a_copy_call_and_its_reply_answer_the_request_they_carry() {
    let sent_call = copy_call(3, 2);
    let ClientMessage::Call(received) = round_trip(&ClientMessage::Call(sent_call.clone())) else {
        panic!("a Call decodes as a Call");
    };
    assert_eq!(received, sent_call);
    let gone = Failure::new(kind::PANE_NOT_FOUND, "unknown Pane");
    // No text, where nothing is selected, is not an empty one.
    for expected in [
        Ok(copied(2, Some("ls"))),
        Ok(copied(2, Some(""))),
        Ok(copied(2, None)),
        Err(gone),
    ] {
        let (sent, sink) = sink();
        served_copy(received.clone().inbound(sink)).answer(expected.clone());
        let [ServerMessage::Reply(reply)] = &sent.take()[..] else {
            panic!("one Reply answers the Call");
        };
        let ServerMessage::Reply(reply) = round_trip(&ServerMessage::Reply(reply.clone())) else {
            panic!("a Reply decodes as a Reply");
        };
        assert!(matches!(
            sent_call.request.clone().answer(reply.id, reply.outcome),
            Answer::CopySelection { id: 3, outcome, .. } if outcome == expected
        ));
    }
}

#[test]
fn an_input_call_keeps_its_commands_in_order_and_has_no_flat_member() {
    let commands = vec![
        condr_core::TerminalCommand::Text("ls".into()),
        condr_core::TerminalCommand::Key {
            key: condr_core::TerminalKey::Enter,
            modifiers: condr_core::TerminalModifiers::default(),
            kind: condr_core::TerminalKeyEventKind::Press,
        },
        condr_core::TerminalCommand::Submit("make".into()),
    ];
    let sent_call = Call {
        request: PaneRequest::SendInput(SendInput {
            pane_id: condr_core::PaneId::from_u64(2),
            commands,
        })
        .into(),
        ..copy_call(3, 2)
    };
    let ClientMessage::Call(received) = round_trip(&ClientMessage::Call(sent_call.clone())) else {
        panic!("a Call decodes as a Call");
    };
    assert_eq!(received, sent_call);
    // `condr-client` types into a Server up to 0.3.5 one command at a time, compat(0.3.5).
    assert_eq!(compat::request(&sent_call), None);
    assert!(!compat::flat_beside_calls(&sent_call.request));
}

/// compat(0.3.5): a copy was a terminal command, answered with its own message.
#[test]
fn a_copy_with_a_0_3_5_peer_is_its_terminal_command_both_ways() {
    let sent_call = copy_call(9, 2);
    let flat = || compat::request(&sent_call).expect("a 0.3.5 Server takes a terminal command");
    assert!(matches!(
        flat(),
        ClientMessage::Terminal {
            command: condr_core::TerminalCommand::Copy { selection: Some(_) },
            ..
        }
    ));

    // What this Client sends an older Server is what an older Client sends this one.
    let (sent, sink) = sink();
    let accept = || {
        let Ok(call) = compat::accept(round_trip(&flat()), &sink) else {
            panic!("a flat copy is a Call");
        };
        assert_eq!(call.request, sent_call.request);
        call
    };
    served_copy(accept()).ok(copied(2, Some("ls")));
    served_copy(accept()).fail(Failure::new(kind::UNAVAILABLE, "terminal has exited"));
    let answered = ServerMessage::TerminalCopied {
        pane_id: condr_core::PaneId::from_u64(2),
        text: Some("ls".into()),
    };
    assert_eq!(
        sent.take(),
        [
            answered.clone(),
            ServerMessage::Error {
                message: "terminal has exited".into(),
            },
        ]
    );
    let typed = ClientMessage::Terminal {
        server_id: ServerId(7),
        session_id: SessionId(1),
        pane_id: condr_core::PaneId::from_u64(2),
        command: condr_core::TerminalCommand::Select(None),
    };
    assert!(
        matches!(compat::accept(typed.clone(), &sink), Err(message) if message == typed),
        "any other terminal command is no Call"
    );

    let Ok(reply) = compat::reply(answered, |answers| {
        answers(9, &sent_call.request).then_some(9)
    }) else {
        panic!("the text answers the copy in flight");
    };
    assert!(matches!(
        sent_call.request.clone().answer(reply.id, reply.outcome),
        Answer::CopySelection { id: 9, outcome: Ok(text), .. } if text == copied(2, Some("ls"))
    ));
}

#[test]
fn a_layout_or_read_call_and_its_reply_answer_the_request_they_carry() {
    let teardown = Failure::new(
        kind::TEARDOWN_FAILED,
        "the teardown failed, so the worktree stays",
    );
    for (id, outcome) in [(3, Ok(applied())), (4, Err(teardown))] {
        let sent_call = layout_call(id);
        let ClientMessage::Call(received) = round_trip(&ClientMessage::Call(sent_call.clone()))
        else {
            panic!("a Call decodes as a Call");
        };
        assert_eq!(received, sent_call);
        let (sent, sink) = sink();
        served_layout(received.inbound(sink)).answer(outcome.clone());
        let [ServerMessage::Reply(reply)] = &sent.take()[..] else {
            panic!("one Reply answers the Call");
        };
        let ServerMessage::Reply(reply) = round_trip(&ServerMessage::Reply(reply.clone())) else {
            panic!("a Reply decodes as a Reply");
        };
        assert_eq!(
            sent_call.request.answer(reply.id, reply.outcome),
            Answer::ApplyLayout {
                id,
                request: rename(4),
                outcome,
            }
        );
    }

    let sent_call = read_call(5, 2);
    let ClientMessage::Call(received) = round_trip(&ClientMessage::Call(sent_call.clone())) else {
        panic!("a Call decodes as a Call");
    };
    assert_eq!(received, sent_call);
    let (sent, sink) = sink();
    served_read(received.inbound(sink)).ok(pane_text(2));
    let [ServerMessage::Reply(reply)] = &sent.take()[..] else {
        panic!("one Reply answers the Call");
    };
    let ServerMessage::Reply(reply) = round_trip(&ServerMessage::Reply(reply.clone())) else {
        panic!("a Reply decodes as a Reply");
    };
    assert!(matches!(
        sent_call.request.answer(reply.id, reply.outcome),
        Answer::ReadPane { id: 5, outcome: Ok(text), .. } if text == pane_text(2)
    ));
}

#[test]
fn a_0_3_3_clients_layout_and_read_requests_are_answered_as_they_were() {
    let (sent, sink) = sink();
    let layout = || {
        let flat = ClientMessage::Layout {
            server_id: ServerId(7),
            session_id: SessionId(1),
            request_id: 5,
            command: rename(4),
        };
        let Ok(call) = compat::accept(flat, &sink) else {
            panic!("a flat Layout request is a Call");
        };
        assert_eq!(
            (call.server_id, call.session_id),
            (Some(ServerId(7)), Some(SessionId(1)))
        );
        call
    };
    served_layout(layout()).ok(applied());
    served_layout(layout()).fail(Failure::new(
        kind::TEARDOWN_FAILED,
        "the teardown failed, so the worktree stays",
    ));
    served_layout(layout()).fail(Failure::new(kind::SERVER_STOPPING, "Server is stopping"));
    // Refused before its method's code: another Session's.
    layout()
        .responder
        .fail(Failure::new(kind::STALE_SESSION, "unknown Session"));

    let read = || {
        let flat = ClientMessage::ReadPane {
            server_id: ServerId(7),
            session_id: SessionId(1),
            pane_id: condr_core::PaneId::from_u64(2),
            lines: 20,
        };
        let Ok(call) = compat::accept(flat, &sink) else {
            panic!("a flat ReadPane is a Call");
        };
        call
    };
    served_read(read()).ok(pane_text(2));
    served_read(read()).fail(Failure::new(kind::PANE_NOT_FOUND, "unknown Pane"));
    read()
        .responder
        .fail(Failure::new(kind::STALE_SESSION, "unknown Server"));

    let rejected = |reason: &str, kind| ServerMessage::LayoutRejected {
        server_id: ServerId(7),
        session_id: SessionId(1),
        request_id: 5,
        reason: reason.into(),
        kind,
    };
    let error = |message: &str| ServerMessage::Error {
        message: message.into(),
    };
    let answers = sent.take();
    assert_eq!(
        answers,
        [
            ServerMessage::LayoutApplied {
                server_id: ServerId(7),
                session_id: SessionId(1),
                request_id: 5,
                sequence: 12,
                result: LayoutResult::Changed,
            },
            rejected(
                "the teardown failed, so the worktree stays",
                LayoutRejection::TeardownFailed
            ),
            rejected("Server is stopping", LayoutRejection::Other),
            rejected("unknown Session", LayoutRejection::Other),
            ServerMessage::PaneText {
                pane_id: condr_core::PaneId::from_u64(2),
                text: "$ ls".into(),
            },
            error("unknown Pane"),
            error("unknown Server"),
        ]
    );
    for answer in &answers {
        assert_eq!(&round_trip(answer), answer, "the kind crosses the wire");
    }
}

#[test]
fn a_layout_or_read_call_to_a_0_3_3_server_goes_flat_and_its_reply_finds_it() {
    let layout = layout_call(8);
    assert_eq!(
        compat::request(&layout),
        Some(ClientMessage::Layout {
            server_id: ServerId(7),
            session_id: SessionId(1),
            request_id: 8,
            command: rename(4),
        })
    );
    let (one, other) = (read_call(9, 2), read_call(10, 3));
    assert_eq!(
        compat::request(&one),
        Some(ClientMessage::ReadPane {
            server_id: ServerId(7),
            session_id: SessionId(1),
            pane_id: condr_core::PaneId::from_u64(2),
            lines: 20,
        })
    );
    let in_flight = [
        (8, &layout.request),
        (9, &one.request),
        (10, &other.request),
    ];
    let reply = |message| {
        let Ok(Reply { id, outcome, .. }) = compat::reply(message, |answers| {
            in_flight
                .iter()
                .filter(|(id, request)| answers(*id, request))
                .map(|(id, _)| *id)
                .min()
        }) else {
            panic!("the flat reply answers a Call in flight");
        };
        (id, outcome)
    };

    let (id, outcome) = reply(ServerMessage::LayoutApplied {
        server_id: ServerId(7),
        session_id: SessionId(1),
        request_id: 8,
        sequence: 12,
        result: LayoutResult::Changed,
    });
    assert_eq!(
        layout.request.clone().answer(id, outcome),
        Answer::ApplyLayout {
            id: 8,
            request: rename(4),
            outcome: Ok(applied()),
        }
    );
    for (rejection, kind) in [
        (LayoutRejection::TeardownFailed, kind::TEARDOWN_FAILED),
        (LayoutRejection::Other, kind::REJECTED),
    ] {
        let (id, outcome) = reply(ServerMessage::LayoutRejected {
            server_id: ServerId(7),
            session_id: SessionId(1),
            request_id: 8,
            reason: "no".into(),
            kind: rejection,
        });
        assert_eq!(
            layout.request.clone().answer(id, outcome),
            Answer::ApplyLayout {
                id: 8,
                request: rename(4),
                outcome: Err(Failure::new(kind, "no")),
            }
        );
    }

    // Pane text names only its Pane: the oldest read of that Pane takes it.
    let (id, outcome) = reply(ServerMessage::PaneText {
        pane_id: condr_core::PaneId::from_u64(3),
        text: "$ ls".into(),
    });
    assert!(matches!(
        other.request.clone().answer(id, outcome),
        Answer::ReadPane { id: 10, outcome: Ok(text), .. } if text == pane_text(3)
    ));
    let unread = ServerMessage::PaneText {
        pane_id: condr_core::PaneId::from_u64(6),
        text: String::new(),
    };
    assert_eq!(
        compat::reply(unread.clone(), |_| None),
        Err(unread),
        "no read of that Pane is in flight"
    );
    // Its refusal is a bare error, which answers the oldest read in flight.
    assert!(compat::refused_bare(&one.request));
    assert!(!compat::refused_bare(&layout.request));
}

/// ADR 0104: a watch answers with a Reply that says `more` per update until its final one:
/// its last update when it comes to an end by itself, an empty payload once its Client
/// cancelled it, a Failure, or `internal_error` when it is dropped open; one forgotten with
/// its connection says nothing. A 0.3.3 Client's
/// watch hears each update as `TeamLog` and nothing at its end, compat(0.3.3).
#[test]
fn a_watch_sends_updates_that_say_more_until_its_final_reply() {
    let workspace_id = WorkspaceId::from_u64(4);
    let update = TeamLogUpdate {
        workspace: workspace_id,
        run: None,
        entries: Vec::new(),
        reset: true,
    };
    let request = TeamRequest::WatchTeamLog(WorkspaceQuery { workspace_id });
    let open = |id, sink: &Arc<dyn ReplySink>| match request
        .clone()
        .into_call(Responder::call(id, Arc::clone(sink)))
    {
        TeamCall::WatchTeamLog(_, watch) => watch,
        _ => unreachable!("a request is served as its own method"),
    };
    let (sent, sink) = sink();
    let mut watch = open(3, &sink);
    assert_eq!(watch.id(), Some(3));
    watch.send(update.clone());
    let (written, reported) = std::sync::mpsc::channel();
    watch.send_then(update.clone(), Box::new(move || written.send(()).unwrap()));
    reported.try_recv().expect("the sink reports it written");
    watch.end();
    let replies = sent.take();
    assert_eq!(replies.len(), 3);
    for reply in &replies[..2] {
        let ServerMessage::Reply(reply) = reply.clone() else {
            panic!("an update is a Reply");
        };
        assert!(reply.more);
        assert_eq!(
            Request::from(request.clone()).answer(reply.id, reply.outcome),
            Answer::WatchTeamLog {
                id: 3,
                request: WorkspaceQuery { workspace_id },
                outcome: Ok(update.clone()),
            }
        );
    }
    assert_eq!(
        replies[2],
        ServerMessage::Reply(Reply::last(3, Ok(EncodedPayload::default())))
    );

    let closed = Failure::new(kind::WORKSPACE_NOT_FOUND, "closed");
    open(4, &sink).fail(closed.clone());
    drop(open(5, &sink));
    open(6, &sink).forget();
    assert_eq!(
        sent.take(),
        [
            ServerMessage::Reply(Reply::last(4, Err(closed))),
            ServerMessage::Reply(Reply::last(5, Err(Failure::internal()))),
        ]
    );

    open(7, &sink).done(update.clone());
    let [ServerMessage::Reply(last)] = &sent.take()[..] else {
        panic!("one Reply ends it");
    };
    assert!(!last.more);
    assert_eq!(
        Request::from(request.clone()).answer(7, last.outcome.clone()),
        Answer::WatchTeamLog {
            id: 7,
            request: WorkspaceQuery { workspace_id },
            outcome: Ok(update.clone()),
        }
    );

    let mut calls = compat::accept_team_log_watches(vec![workspace_id], &sink);
    assert_eq!(calls.len(), 1);
    let InboundCall {
        request: Request::Team(legacy),
        responder,
        ..
    } = calls.remove(0)
    else {
        panic!("a 0.3.3 Client's watch is a Team log watch");
    };
    let TeamCall::WatchTeamLog(_, mut watch) = legacy.into_call(responder) else {
        panic!("a request is served as its own method");
    };
    assert_eq!(watch.id(), None);
    watch.send(update.clone());
    watch.end();
    assert_eq!(sent.take(), [ServerMessage::TeamLog(update)]);

    let reply = Reply {
        id: 3,
        outcome: Ok(EncodedPayload::default()),
        more: true,
    };
    assert_eq!(
        round_trip(&ServerMessage::Reply(reply.clone())),
        ServerMessage::Reply(reply)
    );
    assert_eq!(
        round_trip(&ClientMessage::Cancel { id: 3 }),
        ClientMessage::Cancel { id: 3 }
    );
}

#[test]
fn each_update_of_a_tasks_watch_crosses_the_wire_as_it_was_sent() {
    let task = condr_core::Task {
        id: condr_core::TaskId::from_u128(1),
        title: "Ship".into(),
        description: None,
        repository: Some("/work/condr".into()),
        order: 2,
        archived: false,
        workspace: Some(WorkspaceId::from_u64(4)),
        made_workspace: true,
        starting: false,
        last: None,
    };
    let updates = [
        TaskUpdate::Reset(Vec::new()),
        TaskUpdate::Reset(vec![task.clone()]),
        TaskUpdate::Changed(Box::new(task.clone())),
        TaskUpdate::Removed(task.id),
    ];
    let (sent, sink) = sink();
    let TaskCall::WatchTasks((), mut watch) =
        TaskRequest::WatchTasks(()).into_call(Responder::call(3, sink))
    else {
        unreachable!("a request is served as its own method");
    };
    for update in &updates {
        watch.send(update.clone());
    }
    let received = sent
        .take()
        .into_iter()
        .map(|message| {
            let ServerMessage::Reply(reply) = round_trip(&message) else {
                panic!("an update is a Reply");
            };
            match Request::from(TaskRequest::WatchTasks(())).answer(reply.id, reply.outcome) {
                Answer::WatchTasks {
                    outcome: Ok(update),
                    ..
                } => update,
                other => panic!("an update answers the watch: {other:?}"),
            }
        })
        .collect::<Vec<_>>();
    assert_eq!(received, updates);
    watch.forget();
}

/// The `.rs` files under each crate's `src`, tests left out, appended to `sources`.
fn read_sources(directory: &std::path::Path, sources: &mut String) {
    for entry in std::fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy();
        if path.is_dir() {
            if name != "tests" {
                read_sources(&path, sources);
            }
        } else if name.ends_with(".rs") && name != "tests.rs" {
            sources.push_str(&std::fs::read_to_string(&path).unwrap());
        }
    }
}

/// Whether `text` holds `word` with no identifier character on either side.
fn holds_word(text: &str, word: &str) -> bool {
    let part = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    text.match_indices(word).any(|(at, _)| {
        !part(text[..at].chars().next_back()) && !part(text[at + word.len()..].chars().next())
    })
}

/// ADR 0104: the catalogue names only kinds some code gives, so a kind no longer given
/// goes with its last use.
#[test]
fn every_kind_in_the_catalogue_is_given_outside_it() {
    let crates = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    // A Windows checkout ends its lines with CRLF.
    let calls = std::fs::read_to_string(crates.join("condr-core/src/protocol/calls.rs"))
        .unwrap()
        .replace("\r\n", "\n");
    let start = calls.find("pub mod kind {").unwrap();
    let end = start + calls[start..].find("\n}\n").unwrap();
    let names = calls[start..end]
        .lines()
        .filter_map(|line| line.trim().strip_prefix("pub const "))
        .map(|rest| rest.split(':').next().unwrap())
        .collect::<Vec<_>>();
    assert!(names.contains(&"STALE_SESSION"), "the catalogue reads");

    let mut sources = String::new();
    for entry in std::fs::read_dir(&crates).unwrap() {
        let src = entry.unwrap().path().join("src");
        if src.is_dir() {
            read_sources(&src, &mut sources);
        }
    }
    // Its own definitions are no use of a kind.
    let sources = sources
        .replace("\r\n", "\n")
        .replacen(&calls[start..end], "", 1);
    assert!(
        !holds_word(&sources, "STALE_SESSION: &str"),
        "the catalogue is left out"
    );
    let unused = names
        .into_iter()
        .filter(|name| !holds_word(&sources, name))
        .collect::<Vec<_>>();
    assert!(unused.is_empty(), "kinds no code gives: {unused:?}");
}
