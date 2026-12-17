use super::*;
use condr_core::protocol::{Answer, Call, Failure, GitOldFileRequest, GitRequest, Reply, kind};

/// ADR 0104: a Call is answered once, with its method's response or a Failure whose kind
/// says why: an unknown Workspace, a Call naming another Session, a method this Server
/// does not serve.
#[test]
fn a_call_is_answered_once_with_its_response_or_a_failure_of_a_kind() {
    let root = std::env::temp_dir().join(format!(
        "condr-server-calls-{}-{}",
        std::process::id(),
        unique_suffix()
    ));
    std::fs::create_dir_all(&root).unwrap();
    run_git(&root, &["init", "-q", "-b", "main"]);
    run_git(&root, &["config", "user.email", "condr@example.com"]);
    run_git(&root, &["config", "user.name", "Condr"]);
    run_git(&root, &["config", "commit.gpgsign", "false"]);
    run_git(&root, &["config", "core.autocrlf", "false"]);
    std::fs::write(root.join("notes.txt"), "one\n").unwrap();
    run_git(&root, &["add", "notes.txt"]);
    run_git(&root, &["commit", "-q", "-m", "notes"]);

    let (handle, endpoint, thread) = start();
    let mut connection = ClientConnection::connect(&endpoint, "calls").unwrap();
    let workspace_id = {
        let mut state = handle.state.lock().unwrap();
        let workspace_id = state.session.create_workspace(root.clone()).unwrap();
        let git = discover_repository(&root).unwrap().unwrap();
        state
            .workspace_git
            .insert(workspace_id, vec![RepositoryGit::discovered(git)]);
        workspace_id
    };
    let request = |workspace_id| GitOldFileRequest {
        workspace_id,
        path: "notes.txt".into(),
        against: DiffBase::Head,
    };
    assert_eq!(
        connection
            .call(GitRequest::GetGitOldFile(request(workspace_id)))
            .unwrap(),
        Answer::GetGitOldFile {
            id: 1,
            request: request(workspace_id),
            outcome: Ok(condr_core::OldFile::Text("one\n".into())),
        }
    );
    let unknown = connection
        .call(GitRequest::GetGitOldFile(request(WorkspaceId::from_u64(
            999,
        ))))
        .unwrap();
    assert_eq!(
        unknown.failure(),
        Some(&Failure::new(
            kind::WORKSPACE_NOT_FOUND,
            "unknown Workspace"
        ))
    );

    let bootstrap = connection.bootstrap().unwrap().clone();
    let mut stream = connection.into_stream();
    stream
        .set_read_timeout(Some(Duration::from_secs(10)))
        .unwrap();
    condr_core::protocol::write_message(
        &mut stream,
        &ClientMessage::Call(Call {
            id: 3,
            server_id: bootstrap.server_id,
            session_id: SessionId(bootstrap.session_id.0.wrapping_add(1)),
            request: GitRequest::GetGitOldFile(request(workspace_id)).into(),
        }),
    )
    .unwrap();
    assert_eq!(
        read_server(&mut stream),
        ServerMessage::Reply(Reply {
            id: 3,
            outcome: Err(Failure::new(kind::STALE_SESSION, "unknown Session")),
        })
    );

    // `ClientMessage.call` (field 40) with id 4, naming a method from a newer Client.
    let method = b"/condr.v1.NewService/New";
    let mut call = vec![0x08, 4, 0x22, method.len() as u8];
    call.extend(method);
    let mut message = vec![0xc2, 0x02, call.len() as u8];
    message.extend(call);
    let mut frame = vec![message.len() as u8];
    frame.extend(message);
    stream.write_all(&frame).unwrap();
    assert_eq!(
        read_server(&mut stream),
        ServerMessage::Reply(Reply {
            id: 4,
            outcome: Err(Failure::unsupported()),
        })
    );

    handle.stop();
    drop(stream);
    thread.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(root);
}
