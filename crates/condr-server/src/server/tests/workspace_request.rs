use super::*;

/// A Workspace request for another Server or Session is refused in its own reply before its
/// Workspace is looked up, and `RefreshWorkspace`, which has no reply, with an error.
#[test]
fn a_workspace_request_for_another_server_or_session_is_refused_in_its_own_reply() {
    let (handle, endpoint, thread) = start();
    let connection = ClientConnection::connect(&endpoint, "workspace-address").unwrap();
    let bootstrap = connection.bootstrap().unwrap().clone();
    let mut stream = connection.into_stream();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    let (server_id, session_id) = (bootstrap.server_id, bootstrap.session_id);
    let other_server = ServerId(server_id.0.wrapping_add(1));
    let other_session = SessionId(session_id.0.wrapping_add(1));
    // No such Workspace: on the right address the answer says so instead.
    let workspace_id = WorkspaceId::from_u64(999);
    let path = RelativePathBuf::from("notes.txt");
    let mut ask = |message: ClientMessage| {
        condr_core::protocol::write_message(&mut stream, &message).unwrap();
        read_server(&mut stream)
    };
    let request = |server_id, session_id, request_id, request| ClientMessage::Workspace {
        server_id,
        session_id,
        request_id,
        workspace_id,
        request,
    };

    let diff = WorkspaceRequest::GitDiff {
        path: path.clone(),
        against: DiffBase::Head,
        full_context: false,
        commit: None,
    };
    assert_eq!(
        ask(request(other_server, session_id, 1, diff.clone())),
        ServerMessage::GitDiff {
            request_id: 1,
            workspace_id,
            path: path.clone(),
            result: Err("unknown Server".into()),
        }
    );
    assert_eq!(
        ask(request(server_id, session_id, 2, diff)),
        ServerMessage::GitDiff {
            request_id: 2,
            workspace_id,
            path: path.clone(),
            result: Err("unknown Workspace".into()),
        },
        "the right address reaches the Workspace lookup"
    );
    assert_eq!(
        ask(request(
            server_id,
            other_session,
            3,
            WorkspaceRequest::MutateFile {
                mutation: condr_core::FileMutation::Delete { path },
            },
        )),
        ServerMessage::FileMutated {
            request_id: 3,
            workspace_id,
            result: condr_core::FileMutationResult::Failed("unknown Session".into()),
        }
    );
    assert_eq!(
        ask(request(
            other_server,
            session_id,
            4,
            WorkspaceRequest::WorktreeSetupStatus,
        )),
        ServerMessage::WorktreeSetupStatus {
            request_id: 4,
            workspace_id,
            status: None,
        }
    );
    assert_eq!(
        ask(ClientMessage::RefreshWorkspace {
            server_id,
            session_id: other_session,
            workspace_id,
        }),
        ServerMessage::Error {
            message: "unknown Session".into(),
        }
    );

    handle.stop();
    thread.join().unwrap().unwrap();
}
