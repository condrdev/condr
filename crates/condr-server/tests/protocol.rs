//! Client/Server contracts exercised entirely through public APIs.

use condr_core::Session;
use condr_core::protocol::{
    ClientHandshake, ClientMessage, Hello, LayoutCommand, LayoutResult, PROTOCOL_VERSION, Refusal,
    ServerMessage, Welcome,
};
use condr_host::{ClientConnection, Endpoint, EndpointStream};
use condr_server::{BoundServer, ServerConfig, ServerHandle};
use std::{io, sync::Arc, thread, time::Duration};

mod common;
use common::unique_suffix;

/// An empty directory every test may make a Workspace's Root. The system's temp directory
/// itself would do, but a Server looks for a repository in every directory right under a
/// Root (ADR 0073), and one full of other programs' leftovers made that slow. Nothing
/// writes into it, so every test and every run shares it.
fn empty_root() -> std::path::PathBuf {
    let root = std::env::temp_dir().join("condr-empty-root");
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn test_endpoint() -> Endpoint {
    Endpoint::local(std::env::temp_dir().join(format!(
        "condr-server-{}-{}.sock",
        std::process::id(),
        unique_suffix()
    )))
}

fn start() -> (ServerHandle, Endpoint, thread::JoinHandle<io::Result<()>>) {
    let endpoint = test_endpoint();
    let server =
        BoundServer::bind(ServerConfig::ephemeral(endpoint.as_local_path().unwrap())).unwrap();
    let handle = server.handle();
    let thread = thread::spawn(move || server.run());
    for _ in 0..100 {
        if endpoint.connect().is_ok() {
            return (handle, endpoint, thread);
        }
        thread::sleep(Duration::from_millis(5));
    }
    panic!("server did not start");
}

fn connect_and_bootstrap(endpoint: &Endpoint) -> EndpointStream {
    ClientConnection::connect(endpoint, "test")
        .unwrap()
        .into_stream()
}

#[test]
fn concurrent_creations_return_their_own_ids_and_keep_the_others_focus() {
    let (handle, endpoint, server_thread) = start();
    let mut owner = ClientConnection::connect_overview(&endpoint, "owner").unwrap();
    let create = |name: &str| LayoutCommand::CreateWorkspace {
        root_directory: empty_root(),
        name: Some(name.into()),
    };
    let LayoutResult::WorkspaceCreated {
        workspace_id: anchor,
        tab_id: anchor_tab,
        pane_id: anchor_pane,
    } = owner.layout(create("anchor")).unwrap().unwrap()
    else {
        panic!("Workspace result")
    };
    let first = ClientConnection::connect_overview(&endpoint, "first").unwrap();
    let second = ClientConnection::connect_overview(&endpoint, "second").unwrap();
    // Another Workspace exists before both clients start creating.
    let LayoutResult::WorkspaceCreated {
        workspace_id: other,
        ..
    } = owner.layout(create("other")).unwrap().unwrap()
    else {
        panic!("Workspace result")
    };
    let barrier = Arc::new(std::sync::Barrier::new(2));
    let workers = [first, second]
        .into_iter()
        .enumerate()
        .map(|(index, mut client)| {
            let barrier = Arc::clone(&barrier);
            thread::spawn(move || {
                barrier.wait();
                let name = format!("worker {index}");
                let result = client
                    .layout(LayoutCommand::CreateWorkspace {
                        root_directory: empty_root(),
                        name: Some(name.clone()),
                    })
                    .unwrap()
                    .unwrap();
                let LayoutResult::WorkspaceCreated {
                    workspace_id,
                    tab_id,
                    pane_id,
                } = result
                else {
                    panic!("Workspace result")
                };
                let session = client.session().unwrap();
                assert_eq!(session.workspace(workspace_id).unwrap().name(), name);
                assert_eq!(
                    session.tab(tab_id).unwrap().focused_pane().unwrap().id(),
                    pane_id
                );
                let LayoutResult::TabCreated { tab_id, pane_id } = client
                    .layout(LayoutCommand::CreateTab {
                        workspace_id: anchor,
                        name: Some(name.clone()),
                        cwd_from: None,
                    })
                    .unwrap()
                    .unwrap()
                else {
                    panic!("Tab result")
                };
                assert_eq!(client.session().unwrap().tab(tab_id).unwrap().name(), name);
                assert_eq!(
                    client
                        .session()
                        .unwrap()
                        .tab(tab_id)
                        .unwrap()
                        .focused_pane()
                        .unwrap()
                        .id(),
                    pane_id
                );
                let LayoutResult::PaneCreated { pane_id: split } = client
                    .layout(LayoutCommand::SplitPane {
                        pane_id: anchor_pane,
                        direction: condr_core::SplitDirection::Horizontal,
                        focus: false,
                    })
                    .unwrap()
                    .unwrap()
                else {
                    panic!("Pane result")
                };
                assert!(
                    client
                        .session()
                        .unwrap()
                        .tab(anchor_tab)
                        .unwrap()
                        .panes()
                        .iter()
                        .any(|pane| pane.id() == split)
                );
                (workspace_id, tab_id, split)
            })
        })
        .collect::<Vec<_>>();
    let results = workers
        .into_iter()
        .map(|worker| worker.join().unwrap())
        .collect::<Vec<_>>();
    assert_ne!(results[0].0, results[1].0);
    assert_ne!(results[0].1, results[1].1);
    assert_ne!(results[0].2, results[1].2);
    let session = Session::restore(handle.snapshot()).unwrap();
    assert!(session.workspace(other).is_some());
    assert_eq!(
        session
            .workspace(anchor)
            .unwrap()
            .tabs()
            .first()
            .unwrap()
            .id(),
        anchor_tab
    );
    assert_eq!(
        session
            .tab(anchor_tab)
            .unwrap()
            .focused_pane()
            .unwrap()
            .id(),
        anchor_pane
    );
    let before = session.snapshot();
    assert!(owner.layout(create(" ")).unwrap().is_err());
    assert_eq!(
        handle.snapshot(),
        before,
        "invalid name must not leave a Workspace behind"
    );
    drop(owner);
    handle.stop();
    server_thread.join().unwrap().unwrap();
}

#[test]
fn compatible_client_gets_bootstrap_and_reconnect_sees_same_epoch() {
    let (handle, endpoint, thread) = start();
    let first = connect_and_bootstrap(&endpoint);
    let first_welcome: Welcome = {
        let mut stream = endpoint.connect().unwrap();
        condr_core::protocol::write_message(
            &mut stream,
            &ClientHandshake::Hello(Hello::new("first")),
        )
        .unwrap();
        condr_core::protocol::read_message(&mut stream).unwrap()
    };
    assert_eq!(first_welcome.refusal, None);
    drop(first);
    let mut second = endpoint.connect().unwrap();
    condr_core::protocol::write_message(&mut second, &ClientHandshake::Hello(Hello::new("second")))
        .unwrap();
    let welcome: Welcome = condr_core::protocol::read_message(&mut second).unwrap();
    assert_eq!(welcome.refusal, None);
    assert_eq!(welcome.server_id, first_welcome.server_id);
    assert_eq!(welcome.build, condr_core::build_identity());
    handle.stop();
    drop(second);
    thread.join().unwrap().unwrap();
}

#[test]
fn non_hello_first_frame_is_rejected_with_a_clear_error() {
    let (handle, endpoint, thread) = start();
    let mut stream = endpoint.connect().unwrap();
    condr_core::protocol::write_message(&mut stream, &ClientMessage::Detach).unwrap();

    let welcome: Welcome = condr_core::protocol::read_message(&mut stream).unwrap();
    assert!(
        matches!(welcome.refusal, Some(Refusal::Malformed(_))),
        "{welcome:?}"
    );

    handle.stop();
    drop(stream);
    thread.join().unwrap().unwrap();
}

/// The protocol is a range (ADR 0028): a newer Client within it is served, and the
/// Server refuses in both directions when one side is below the other's minimum.
#[test]
fn the_server_serves_its_protocol_range_and_refuses_outside_it() {
    let (handle, endpoint, thread) = start();
    let welcome_for = |hello: Hello| {
        let mut stream = endpoint.connect().unwrap();
        condr_core::protocol::write_message(&mut stream, &ClientHandshake::Hello(hello)).unwrap();
        condr_core::protocol::read_message::<_, Welcome>(&mut stream).unwrap()
    };

    let newer = welcome_for(Hello {
        protocol: PROTOCOL_VERSION + 1,
        ..Hello::new("newer")
    });
    assert_eq!(newer.refusal, None);

    let too_old = welcome_for(Hello {
        protocol: condr_core::protocol::MIN_CLIENT_PROTOCOL - 1,
        ..Hello::new("too old")
    });
    assert_eq!(too_old.refusal, Some(Refusal::IncompatibleProtocol));
    assert_eq!(too_old.protocol, PROTOCOL_VERSION);
    assert_eq!(
        too_old.min_client_protocol,
        condr_core::protocol::MIN_CLIENT_PROTOCOL
    );

    let needs_newer_server = welcome_for(Hello {
        min_server_protocol: PROTOCOL_VERSION + 1,
        ..Hello::new("needs a newer server")
    });
    assert_eq!(
        needs_newer_server.refusal,
        Some(Refusal::IncompatibleProtocol)
    );

    handle.stop();
    thread.join().unwrap().unwrap();
}

/// A request from a newer Client is answered and the connection goes on (ADR 0028).
#[test]
fn an_unknown_client_message_is_answered_without_closing_the_connection() {
    let (handle, endpoint, thread) = start();
    let connection = ClientConnection::connect(&endpoint, "test").unwrap();
    let server_id = connection.bootstrap().unwrap().server_id;
    let mut stream = connection.into_stream();
    // A ClientMessage whose only field is member 99 of its oneof, empty.
    std::io::Write::write_all(&mut stream, &[3, 0x9a, 0x06, 0x00]).unwrap();
    let response: ServerMessage = condr_core::protocol::read_message(&mut stream).unwrap();
    assert!(
        matches!(&response, ServerMessage::Error { message } if message.contains("update")),
        "{response:?}"
    );

    condr_core::protocol::write_message(
        &mut stream,
        &ClientMessage::Ping {
            server_id,
            nonce: 5,
        },
    )
    .unwrap();
    loop {
        match condr_core::protocol::read_message::<_, ServerMessage>(&mut stream).unwrap() {
            ServerMessage::Pong { nonce: 5, .. } => break,
            ServerMessage::Error { message } => panic!("{message}"),
            _ => {}
        }
    }

    handle.stop();
    drop(stream);
    thread.join().unwrap().unwrap();
}

#[test]
fn oversized_client_frame_is_rejected_with_a_clear_error() {
    let (handle, endpoint, thread) = start();
    let mut stream = connect_and_bootstrap(&endpoint);
    // The varint length of a frame one byte over the image allowance.
    let mut claimed = condr_core::protocol::MAX_IMAGE_FRAME_SIZE as u64 + 1;
    let mut prefix = Vec::new();
    while claimed >= 0x80 {
        prefix.push((claimed as u8) | 0x80);
        claimed >>= 7;
    }
    prefix.push(claimed as u8);
    std::io::Write::write_all(&mut stream, &prefix).unwrap();

    let response: ServerMessage = condr_core::protocol::read_message(&mut stream).unwrap();
    assert!(matches!(
        response,
        ServerMessage::Error { message }
            if message.contains("exceeds maximum")
    ));

    handle.stop();
    drop(stream);
    thread.join().unwrap().unwrap();
}

#[test]
fn stop_message_ends_server_and_preserves_session_handle() {
    let (handle, endpoint, thread) = start();
    let mut stream = connect_and_bootstrap(&endpoint);
    condr_core::protocol::write_message(
        &mut stream,
        &ClientMessage::StopServer {
            server_id: handle.server_id(),
        },
    )
    .unwrap();
    assert_eq!(
        condr_core::protocol::read_message::<_, ServerMessage>(&mut stream).unwrap(),
        ServerMessage::ServerStopping
    );
    drop(stream);
    thread.join().unwrap().unwrap();
    assert_eq!(handle.snapshot(), Session::new().snapshot());
}

#[test]
fn tcp_endpoint_uses_the_same_handshake_and_bootstrap() {
    let server =
        BoundServer::bind(ServerConfig::ephemeral_tcp("127.0.0.1:0".parse().unwrap()).unwrap())
            .unwrap();
    let handle = server.handle();
    let endpoint = server.endpoint().clone();
    let thread = thread::spawn(move || server.run());
    let stream = connect_and_bootstrap(&endpoint);
    handle.stop();
    drop(stream);
    thread.join().unwrap().unwrap();
}

#[test]
fn a_tcp_client_may_not_stop_the_server() {
    let server =
        BoundServer::bind(ServerConfig::ephemeral_tcp("127.0.0.1:0".parse().unwrap()).unwrap())
            .unwrap();
    let handle = server.handle();
    let endpoint = server.endpoint().clone();
    let thread = thread::spawn(move || server.run());
    let mut stream = connect_and_bootstrap(&endpoint);
    condr_core::protocol::write_message(
        &mut stream,
        &ClientMessage::StopServer {
            server_id: handle.server_id(),
        },
    )
    .unwrap();
    assert!(matches!(
        condr_core::protocol::read_message::<_, ServerMessage>(&mut stream).unwrap(),
        ServerMessage::Error { message } if message.contains("may stop the Server")
    ));
    // The refused request leaves the Server running for this and every other client.
    let second = connect_and_bootstrap(&endpoint);
    handle.stop();
    drop(second);
    drop(stream);
    thread.join().unwrap().unwrap();
}
