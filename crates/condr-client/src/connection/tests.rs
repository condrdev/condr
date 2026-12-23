use super::*;

/// A Server that takes `Hello` and never answers, as a socket's read timeout reports it.
struct Silent;

impl Read for Silent {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(io::ErrorKind::WouldBlock.into())
    }
}

impl Write for Silent {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl ServerStream for Silent {
    fn try_clone(&self) -> io::Result<Self> {
        Ok(Self)
    }

    fn set_read_timeout(&self, _: Option<Duration>) -> io::Result<()> {
        Ok(())
    }

    fn shutdown(&self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn a_server_that_never_answers_did_not_answer() {
    let Err(error) = ClientConnection::welcome(Silent, "phone") else {
        panic!("a silent Server welcomed the client");
    };
    assert_eq!(error.kind(), io::ErrorKind::TimedOut);
    assert_eq!(error.to_string(), "the device did not answer");
}

/// A Server's replies, read in order, after which it stays connected and says nothing.
struct Replies(io::Cursor<Vec<u8>>);

impl Read for Replies {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        match self.0.read(buffer)? {
            0 => Err(io::ErrorKind::WouldBlock.into()),
            read => Ok(read),
        }
    }
}

impl Write for Replies {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl ServerStream for Replies {
    fn try_clone(&self) -> io::Result<Self> {
        Err(io::ErrorKind::Unsupported.into())
    }

    fn set_read_timeout(&self, _: Option<Duration>) -> io::Result<()> {
        Ok(())
    }

    fn shutdown(&self) -> io::Result<()> {
        Ok(())
    }
}

fn answering(replies: &[ServerMessage]) -> ClientConnection<Replies> {
    let mut bytes = Vec::new();
    for reply in replies {
        condr_core::protocol::write_message(&mut bytes, reply).unwrap();
    }
    ClientConnection {
        stream: Replies(io::Cursor::new(bytes)),
        cancellation: Cancellation::default(),
        bootstrap: None,
        overview: SessionOverview {
            server_id: condr_core::protocol::ServerId(1),
            runtime_epoch: condr_core::protocol::RuntimeEpoch(1),
            session_id: condr_core::protocol::SessionId(1),
            sequence: 0,
            snapshot: Session::new().snapshot(),
            terminals: Vec::new(),
            agents: Vec::new(),
            zoomed_panes: Vec::new(),
        },
        server_build: String::new(),
        server_device_name: String::new(),
        next_request_id: 1,
        calls: CallTable::new(&Welcome::new(
            condr_core::protocol::ServerId(1),
            condr_core::protocol::SessionId(1),
            None,
            String::new(),
        )),
        notices: Vec::new(),
    }
}

/// A Server that stops before it answers fails the request saying so, whichever request
/// it is, rather than leaving it to read a connection that will only close.
#[test]
fn a_stopping_server_fails_every_request_saying_so() {
    let stopping = || answering(&[ServerMessage::ServerStopping]);
    let pane = PaneId::from_u64(1);
    let failed = |result: io::Error| result.to_string();
    assert_eq!(
        failed(stopping().read_pane(pane, 10).unwrap_err()),
        "Server is stopping"
    );
    assert_eq!(
        failed(
            stopping()
                .send_input(pane, vec![TerminalCommand::Text("ls".into())])
                .unwrap_err()
        ),
        "Server is stopping"
    );
    assert_eq!(
        failed(
            stopping()
                .layout(LayoutCommand::CreateWorkspace {
                    root_directory: "/".into(),
                    name: None,
                })
                .unwrap_err()
        ),
        "Server is stopping"
    );
    assert_eq!(
        failed(
            stopping()
                .task(TaskRequest::ListTasks(condr_core::protocol::TaskList {
                    archived: false
                }))
                .unwrap_err()
        ),
        "Server is stopping"
    );
}

/// compat(0.3.5): a Server that does not name `SendInput` is sent each command flat, and
/// an `Error` before the Pong of the Ping that follows it is why it was refused.
#[test]
fn a_0_3_5_server_takes_input_one_command_at_a_time() {
    let mut welcome = Welcome::new(
        condr_core::protocol::ServerId(1),
        condr_core::protocol::SessionId(1),
        None,
        String::new(),
    );
    welcome
        .methods
        .retain(|method| !method.ends_with("/SendInput"));
    let send = |replies: &[ServerMessage]| {
        let mut connection = answering(replies);
        connection.calls = CallTable::new(&welcome);
        let command = || TerminalCommand::Text("ls".into());
        connection.send_input(PaneId::from_u64(1), vec![command(), command()])
    };
    // The unsent Call took id 1.
    let pong = |nonce| ServerMessage::Pong {
        server_id: condr_core::protocol::ServerId(1),
        nonce,
        sequence: 0,
    };
    assert_eq!(send(&[pong(2), pong(3)]).unwrap(), Ok(()));
    let refused = ServerMessage::Error {
        message: "terminal has exited".into(),
    };
    assert_eq!(
        send(&[pong(2), refused]).unwrap(),
        Err(Failure::new(kind::REJECTED, "terminal has exited"))
    );
    assert!(send(&[pong(2)]).is_err(), "a lost connection is no answer");
}

/// A Server that predates Tasks and Teams, or a 0.3.3 one built without them, refuses a
/// Task or Team Call with the frozen bare error, which fails it as `unsupported`,
/// compat(0.3.0); any other bare error is still the request's own.
#[test]
fn a_bare_refusal_fails_a_task_or_team_call_as_unsupported() {
    let old = |reply: ServerMessage| {
        let mut welcome = Welcome::new(
            condr_core::protocol::ServerId(1),
            condr_core::protocol::SessionId(1),
            None,
            String::new(),
        );
        welcome.methods.clear();
        let mut connection = answering(&[reply]);
        connection.calls = CallTable::new(&welcome);
        connection
    };
    let unsupported = || ServerMessage::Error {
        message: condr_core::protocol::UNSUPPORTED_REQUEST.into(),
    };
    let list = || TaskRequest::ListTasks(condr_core::protocol::TaskList { archived: false });
    let refused = old(unsupported()).task(list());
    assert_eq!(refused.unwrap().unwrap_err(), Failure::unsupported());
    let refused = old(unsupported()).team(condr_core::protocol::TeamRequest::ListTeams(()));
    assert_eq!(refused.unwrap().unwrap_err(), Failure::unsupported());
    let failed = old(ServerMessage::Error {
        message: "broken".into(),
    })
    .task(list());
    assert_eq!(failed.unwrap_err().to_string(), "broken");
}

/// compat(0.3.3): a Server that predates Calls answers the Server's own commands in its
/// own form: its answer, a bare `Error`, or for a stop only `ServerStopping`.
#[test]
fn a_0_3_3_server_answers_a_call_on_a_welcomed_stream_in_its_own_form() {
    use condr_core::protocol::{AdminRequest, DeviceRevoked, RevokeDevice, ServerAdminResponse};
    let mut welcome = Welcome::new(
        condr_core::protocol::ServerId(1),
        condr_core::protocol::SessionId(1),
        None,
        String::new(),
    );
    welcome.methods.clear();
    let call = |reply: ServerMessage, request: AdminRequest| {
        let mut bytes = Vec::new();
        condr_core::protocol::write_message(&mut bytes, &reply).unwrap();
        let mut stream = Replies(io::Cursor::new(bytes));
        ClientConnection::call_welcomed(&mut stream, &welcome, request).unwrap()
    };
    let revoke = || AdminRequest::RevokeDevice(RevokeDevice { key: "ab".into() });
    assert!(matches!(
        call(
            ServerMessage::ServerAdmin(ServerAdminResponse::Revoked(DeviceRevoked {
                disconnected: 1
            })),
            revoke()
        ),
        Answer::RevokeDevice {
            outcome: Ok(DeviceRevoked { disconnected: 1 }),
            ..
        }
    ));
    let refused = call(
        ServerMessage::Error {
            message: "a device cannot revoke itself".into(),
        },
        revoke(),
    );
    assert_eq!(
        refused.failure(),
        Some(&Failure::new(
            kind::REJECTED,
            "a device cannot revoke itself"
        ))
    );
    assert!(matches!(
        call(ServerMessage::ServerStopping, AdminRequest::StopServer(())),
        Answer::StopServer {
            outcome: Ok(()),
            ..
        }
    ));
}
