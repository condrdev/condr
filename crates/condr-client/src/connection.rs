//! The Client's side of the protocol, shared by the GUI, the CLI and the Companion: the
//! handshake, the initial Bootstrap or overview, and the request/reply helpers the CLI
//! uses. The transport is the caller's, through [`ServerStream`] and [`Connector`].

use condr_core::protocol::{
    BootstrapAssembler, ClientHandshake, ClientMessage, FramingError, Hello, LayoutCommand,
    LayoutResult, PROTOCOL_VERSION, Refusal, ServerMessage, SessionBootstrap, SessionEvent,
    SessionOverview, Welcome,
};
use condr_core::{PaneId, Session, TerminalCommand};
use std::collections::HashSet;
use std::fmt;
use std::io::{self, Read, Write};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// How long a Server may take to answer `Hello` on a fast transport, and how long either
/// side waits for the next byte of a handshake or initial Bootstrap.
pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(4);

/// How long a transport that sets itself up after the first byte may take to answer
/// `Hello`: SSH establishes its session, and a Peer-to-peer dial looks the Device up,
/// reaches the relay and punches through.
pub const SLOW_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);

/// A connected byte stream to a Server, whatever carries it: the desktop's local socket,
/// SSH and tunnel, or the TCP and Peer-to-peer streams this crate opens.
pub trait ServerStream: Read + Write + Send + Sized + 'static {
    fn try_clone(&self) -> io::Result<Self>;
    fn set_read_timeout(&self, timeout: Option<Duration>) -> io::Result<()>;
    /// Ends the connection for every clone, so a blocked reader sees end of stream; a
    /// stream that only closes on drop does nothing.
    fn shutdown(&self) -> io::Result<()>;
    /// How long the Server may take to answer `Hello` over this stream.
    fn welcome_timeout(&self) -> Duration {
        HANDSHAKE_TIMEOUT
    }
    /// Whether cancelling shuts the stream down; a local socket is left to `Detach`.
    fn cancel_by_shutdown(&self) -> bool {
        true
    }
}

/// An address a Client dials.
pub trait Connector {
    type Stream: ServerStream;
    fn connect(&self) -> io::Result<Self::Stream>;
    /// This address without the invite it carries, if it carries one. A Server may have
    /// recorded the device on an earlier attempt that broke before the Client finished, and
    /// then expects the zero pre-shared key (ADR 0011).
    fn without_invite(&self) -> Option<Self>
    where
        Self: Sized;
}

/// Cancels a pending or established remote connection from another thread, without
/// waiting for its reader or writer. Local connections still use protocol `Detach`.
pub struct Cancellation<S> {
    state: Arc<Mutex<CancellationState<S>>>,
}

struct CancellationState<S> {
    cancelled: bool,
    stream: Option<S>,
}

impl<S> Clone for Cancellation<S> {
    fn clone(&self) -> Self {
        Self {
            state: Arc::clone(&self.state),
        }
    }
}

impl<S> Default for Cancellation<S> {
    fn default() -> Self {
        Self {
            state: Arc::new(Mutex::new(CancellationState {
                cancelled: false,
                stream: None,
            })),
        }
    }
}

impl<S: ServerStream> Cancellation<S> {
    pub fn cancel(&self) {
        let mut state = self.state.lock().unwrap();
        state.cancelled = true;
        if let Some(stream) = state.stream.take() {
            let _ = stream.shutdown();
        }
    }

    pub fn connect<C: Connector<Stream = S>>(&self, connector: &C) -> io::Result<S> {
        if self.state.lock().unwrap().cancelled {
            return Err(cancelled());
        }
        let stream = connector.connect()?;
        self.attach(&stream)?;
        Ok(stream)
    }

    /// Lets `cancel` reach `stream`, or shuts it down at once if cancelled already.
    pub fn attach(&self, stream: &S) -> io::Result<()> {
        let mut state = self.state.lock().unwrap();
        if state.cancelled {
            let _ = stream.shutdown();
            return Err(cancelled());
        }
        state.stream = if stream.cancel_by_shutdown() {
            Some(stream.try_clone()?)
        } else {
            None
        };
        Ok(())
    }

    pub fn clear(&self) {
        if let Some(stream) = self.state.lock().unwrap().stream.take() {
            let _ = stream.shutdown();
        }
    }
}

fn cancelled() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, "connection cancelled")
}

/// A Server read this Client's `Hello` and closed the connection. Reached through
/// `io::Error::get_ref` so callers can tell the refusal, and the Server's build, apart
/// from a transport failure without matching on text.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Refused {
    pub refusal: Refusal,
    pub server_protocol: u32,
    pub server_build: String,
}

impl Refused {
    fn kind(&self) -> io::ErrorKind {
        match self.refusal {
            Refusal::IncompatibleProtocol | Refusal::Malformed(_) | Refusal::Unknown => {
                io::ErrorKind::InvalidData
            }
            Refusal::NotAuthorized(_)
            | Refusal::PairingFailed(_)
            | Refusal::DeviceRevoked
            | Refusal::CodeWrong
            | Refusal::CodeRetired
            | Refusal::CodeGone => io::ErrorKind::PermissionDenied,
            Refusal::TunnelFailed(_) => io::ErrorKind::HostUnreachable,
            Refusal::CodeUnknown => io::ErrorKind::NotFound,
        }
    }
}

impl fmt::Display for Refused {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.refusal {
            Refusal::IncompatibleProtocol => write!(
                formatter,
                "protocol version {PROTOCOL_VERSION} is incompatible with server version {}",
                self.server_protocol
            ),
            other => other.fmt(formatter),
        }
    }
}

impl std::error::Error for Refused {}

impl Refused {
    /// The refusal behind a connect error, if that is what it was.
    pub fn from_error(error: &io::Error) -> Option<&Self> {
        error.get_ref()?.downcast_ref()
    }
}

impl From<Refused> for io::Error {
    fn from(refused: Refused) -> Self {
        io::Error::new(refused.kind(), refused)
    }
}

pub struct ClientConnection<S> {
    stream: S,
    cancellation: Cancellation<S>,
    bootstrap: Option<SessionBootstrap>,
    overview: SessionOverview,
    /// The Server's [`condr_core::build_identity`], from its `Welcome`.
    server_build: String,
    /// The Server's machine name, from its `Welcome`; empty from an older Server.
    server_device_name: String,
    next_request_id: u64,
    /// What the Server said the asker should hear while answering (ADR 0085), until taken.
    notices: Vec<String>,
}

impl<S: ServerStream> ClientConnection<S> {
    /// Every connect takes `hello` as a Client name, or as a [`Hello`] carrying the
    /// Client's hints (ADR 0028), as the Companion's `push` (ADR 0047).
    pub fn connect<C: Connector<Stream = S>>(
        endpoint: &C,
        hello: impl Into<Hello>,
    ) -> io::Result<Self> {
        Self::connect_cancellable(endpoint, hello, Cancellation::default())
    }

    /// The caller owns cancellation from before SSH spawn through connected I/O.
    pub fn connect_cancellable<C: Connector<Stream = S>>(
        endpoint: &C,
        hello: impl Into<Hello>,
        cancellation: Cancellation<S>,
    ) -> io::Result<Self> {
        Self::connect_with_state(endpoint, hello.into(), true, None, cancellation)
    }

    /// Like [`Self::connect_cancellable`], limiting this connection's terminal frames to
    /// `panes` before the Bootstrap, which then carries views only for them (ADR 0041).
    pub fn connect_watching<C: Connector<Stream = S>>(
        endpoint: &C,
        hello: impl Into<Hello>,
        panes: HashSet<PaneId>,
        cancellation: Cancellation<S>,
    ) -> io::Result<Self> {
        Self::connect_with_state(endpoint, hello.into(), true, Some(panes), cancellation)
    }

    pub fn cancellation(&self) -> Cancellation<S> {
        self.cancellation.clone()
    }

    /// Connects for CLI inspection and mutations, without requesting terminal views.
    pub fn connect_overview<C: Connector<Stream = S>>(
        endpoint: &C,
        hello: impl Into<Hello>,
    ) -> io::Result<Self> {
        Self::connect_with_state(endpoint, hello.into(), false, None, Cancellation::default())
    }

    fn connect_with_state<C: Connector<Stream = S>>(
        endpoint: &C,
        hello: Hello,
        terminal_views: bool,
        watched: Option<HashSet<PaneId>>,
        cancellation: Cancellation<S>,
    ) -> io::Result<Self> {
        let attempt = |endpoint: &C| {
            let stream = cancellation.connect(endpoint)?;
            let result = Self::handshake(
                stream,
                hello.clone(),
                terminal_views,
                watched.clone(),
                cancellation.clone(),
            );
            if result.is_err() {
                cancellation.clear();
            }
            result
        };
        match attempt(endpoint) {
            // The Server may already have recorded this device from an earlier attempt
            // that broke before the Client completed its initial query; it expects the zero
            // pre-shared key, so a refused invite is retried as a paired device.
            Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
                match endpoint.without_invite() {
                    Some(paired) => attempt(&paired).map_err(|_| error),
                    None => Err(error),
                }
            }
            result => result,
        }
    }

    fn handshake(
        stream: S,
        hello: Hello,
        terminal_views: bool,
        watched: Option<HashSet<PaneId>>,
        cancellation: Cancellation<S>,
    ) -> io::Result<Self> {
        let (mut stream, welcome) = Self::welcome(stream, hello)?;
        let session_id = welcome.session_id;
        let server_build = welcome.build;
        let server_device_name = welcome.device_name;
        // Authentication is complete. Bootstrap may be large: bound inactivity,
        // not total transfer time, just as socket read timeouts do.
        stream.set_read_timeout(Some(HANDSHAKE_TIMEOUT))?;
        if let Some(panes) = watched {
            // ADR 0041: the first stable release raises the protocol to 2 and refuses
            // here, before anything is sent, a Server whose `welcome.protocol` predates
            // `WatchTerminals`, so not one frame is fetched. Until then the protocol stays
            // 1, and an older Server answers this with an `Error` that fails the Bootstrap
            // read below.
            condr_core::protocol::write_message(
                &mut stream,
                &ClientMessage::WatchTerminals { panes },
            )
            .map_err(|error| io::Error::other(error.to_string()))?;
        }
        let request = if terminal_views {
            ClientMessage::SnapshotRequest { session_id }
        } else {
            ClientMessage::OverviewRequest { session_id }
        };
        condr_core::protocol::write_message(&mut stream, &request)
            .map_err(|error| io::Error::other(error.to_string()))?;
        let (bootstrap, overview) = if terminal_views {
            let bootstrap = Self::read_bootstrap(&mut stream)?;
            let overview = SessionOverview::from(&bootstrap);
            (Some(bootstrap), overview)
        } else {
            let response = condr_core::protocol::read_message(&mut stream)
                .map_err(|error| io::Error::other(error.to_string()))?;
            let ServerMessage::Overview(mut overview) = response else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("unexpected overview response: {response:?}"),
                ));
            };
            let response = condr_core::protocol::read_message(&mut stream)
                .map_err(|error| io::Error::other(error.to_string()))?;
            match response {
                ServerMessage::OverviewTerminals {
                    server_id,
                    session_id,
                    terminals,
                } if server_id == overview.server_id && session_id == overview.session_id => {
                    overview.terminals = terminals;
                }
                response => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("unexpected overview terminal response: {response:?}"),
                    ));
                }
            }
            (None, overview)
        };
        stream.set_read_timeout(None)?;
        Ok(Self {
            stream,
            cancellation,
            bootstrap,
            overview,
            server_build,
            server_device_name,
            next_request_id: 1,
            notices: Vec::new(),
        })
    }

    /// The last authoritative structure, updated from query responses and layout events.
    pub fn session(&self) -> io::Result<Session> {
        Session::restore(self.overview.snapshot.clone())
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))
    }

    pub fn overview(&self) -> &SessionOverview {
        &self.overview
    }

    /// Sends terminal input and confirms the Server took it. Input itself gets no reply,
    /// so a Ping follows it: an `Error` arriving before the Pong belongs to the input.
    pub fn terminal(&mut self, pane_id: PaneId, command: TerminalCommand) -> io::Result<()> {
        let server_id = self.overview.server_id;
        let nonce = self.next_request_id;
        self.next_request_id += 1;
        condr_core::protocol::write_message(
            &mut self.stream,
            &ClientMessage::Terminal {
                server_id,
                session_id: self.overview.session_id,
                pane_id,
                command,
            },
        )
        .map_err(|error| io::Error::other(error.to_string()))?;
        condr_core::protocol::write_message(
            &mut self.stream,
            &ClientMessage::Ping { server_id, nonce },
        )
        .map_err(|error| io::Error::other(error.to_string()))?;
        loop {
            match condr_core::protocol::read_message(&mut self.stream)
                .map_err(|error| io::Error::other(error.to_string()))?
            {
                ServerMessage::Pong {
                    nonce: answered, ..
                } if answered == nonce => return Ok(()),
                ServerMessage::Error { message } => return Err(io::Error::other(message)),
                ServerMessage::ServerStopping => {
                    return Err(io::Error::other("Server is stopping"));
                }
                _ => {}
            }
        }
    }

    /// The last `lines` rows of a Pane, scrollback included.
    pub fn read_pane(&mut self, pane_id: PaneId, lines: u32) -> io::Result<String> {
        condr_core::protocol::write_message(
            &mut self.stream,
            &ClientMessage::ReadPane {
                server_id: self.overview.server_id,
                session_id: self.overview.session_id,
                pane_id,
                lines,
            },
        )
        .map_err(|error| io::Error::other(error.to_string()))?;
        loop {
            match condr_core::protocol::read_message(&mut self.stream)
                .map_err(|error| io::Error::other(error.to_string()))?
            {
                ServerMessage::PaneText {
                    pane_id: read,
                    text,
                } if read == pane_id => {
                    return Ok(text);
                }
                ServerMessage::Error { message } => return Err(io::Error::other(message)),
                ServerMessage::ServerStopping => {
                    return Err(io::Error::other("Server is stopping"));
                }
                _ => {}
            }
        }
    }

    pub fn agent(
        &mut self,
        command: condr_core::protocol::AgentCommand,
    ) -> io::Result<Result<condr_core::protocol::AgentResponse, condr_core::protocol::AgentError>>
    {
        condr_core::protocol::write_message(
            &mut self.stream,
            &ClientMessage::Agent {
                server_id: self.overview.server_id,
                session_id: self.overview.session_id,
                command,
            },
        )
        .map_err(|error| io::Error::other(error.to_string()))?;
        loop {
            match condr_core::protocol::read_message(&mut self.stream)
                .map_err(|error| io::Error::other(error.to_string()))?
            {
                ServerMessage::AgentResult { result } => return Ok(result),
                ServerMessage::Error { message } => return Err(io::Error::other(message)),
                ServerMessage::SubscriptionRejected { reason, .. } => {
                    return Err(io::Error::other(reason));
                }
                ServerMessage::ServerStopping => {
                    return Err(io::Error::other("Server is stopping"));
                }
                _ => {}
            }
        }
    }

    /// Returns the command's actual created IDs, retaining its authoritative layout event.
    pub fn layout(&mut self, command: LayoutCommand) -> io::Result<Result<LayoutResult, String>> {
        let request_id = self.next_request_id;
        self.next_request_id += 1;
        condr_core::protocol::write_message(
            &mut self.stream,
            &ClientMessage::Layout {
                server_id: self.overview.server_id,
                session_id: self.overview.session_id,
                request_id,
                command,
            },
        )
        .map_err(|error| io::Error::other(error.to_string()))?;
        loop {
            match condr_core::protocol::read_message(&mut self.stream)
                .map_err(|error| io::Error::other(error.to_string()))?
            {
                ServerMessage::LayoutApplied {
                    request_id: applied,
                    result,
                    ..
                } if applied == request_id => return Ok(Ok(result)),
                ServerMessage::Event {
                    sequence,
                    event:
                        SessionEvent::LayoutChanged {
                            snapshot,
                            zoomed_panes,
                        },
                    ..
                } => {
                    self.overview.sequence = sequence;
                    self.overview.snapshot = snapshot;
                    self.overview.zoomed_panes = zoomed_panes;
                }
                ServerMessage::LayoutRejected {
                    request_id: rejected,
                    reason,
                    ..
                } if rejected == request_id => return Ok(Err(reason)),
                ServerMessage::Notice { message } => self.notices.push(message),
                ServerMessage::Error { message } => return Err(io::Error::other(message)),
                ServerMessage::ServerStopping => {
                    return Err(io::Error::other("Server is stopping"));
                }
                _ => {}
            }
        }
    }

    /// The notices heard since last taken, such as a branch a removal kept.
    pub fn take_notices(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notices)
    }

    /// A repository Workspace's branches and linked worktrees (ADR 0083); with `fetch`,
    /// after the person's own `git fetch` of the remote `start` names, else the default one.
    pub fn git_branches(
        &mut self,
        workspace_id: condr_core::WorkspaceId,
        fetch: bool,
        start: Option<String>,
    ) -> io::Result<Result<condr_core::GitBranches, String>> {
        let request_id = self.next_request_id;
        self.next_request_id += 1;
        condr_core::protocol::write_message(
            &mut self.stream,
            &ClientMessage::GitBranches {
                server_id: self.overview.server_id,
                session_id: self.overview.session_id,
                request_id,
                workspace_id,
                fetch,
                start,
            },
        )
        .map_err(|error| io::Error::other(error.to_string()))?;
        loop {
            match condr_core::protocol::read_message(&mut self.stream)
                .map_err(|error| io::Error::other(error.to_string()))?
            {
                ServerMessage::GitBranches {
                    request_id: answered,
                    result,
                    ..
                } if answered == request_id => return Ok(result),
                ServerMessage::Error { message } => return Err(io::Error::other(message)),
                ServerMessage::ServerStopping => {
                    return Err(io::Error::other("Server is stopping"));
                }
                _ => {}
            }
        }
    }

    /// Where the setup of the worktree `workspace_id` stands (ADR 0084); `None` without one.
    pub fn worktree_setup_status(
        &mut self,
        workspace_id: condr_core::WorkspaceId,
    ) -> io::Result<Option<String>> {
        let request_id = self.next_request_id;
        self.next_request_id += 1;
        condr_core::protocol::write_message(
            &mut self.stream,
            &ClientMessage::WorktreeSetupStatus {
                server_id: self.overview.server_id,
                session_id: self.overview.session_id,
                request_id,
                workspace_id,
            },
        )
        .map_err(|error| io::Error::other(error.to_string()))?;
        loop {
            match condr_core::protocol::read_message(&mut self.stream)
                .map_err(|error| io::Error::other(error.to_string()))?
            {
                ServerMessage::WorktreeSetupStatus {
                    request_id: answered,
                    status,
                    ..
                } if answered == request_id => return Ok(status),
                ServerMessage::Error { message } => return Err(io::Error::other(message)),
                ServerMessage::ServerStopping => {
                    return Err(io::Error::other("Server is stopping"));
                }
                _ => {}
            }
        }
    }

    /// What Repository Settings shows for the repository `workspace_id` follows (ADR 0086);
    /// with `save`, its setup, teardown and include file written first, approved.
    pub fn repository_settings(
        &mut self,
        workspace_id: condr_core::WorkspaceId,
        save: Option<[Option<String>; 3]>,
    ) -> io::Result<Result<condr_core::protocol::RepositorySettings, String>> {
        self.settings_request(|server_id, session_id, request_id| match save {
            Some([setup, teardown, include]) => ClientMessage::SaveRepositorySettings {
                server_id,
                session_id,
                request_id,
                workspace_id,
                setup,
                teardown,
                include,
            },
            None => ClientMessage::RepositorySettings {
                server_id,
                session_id,
                request_id,
                workspace_id,
            },
        })
    }

    /// Writes the run configurations of the repository `workspace_id` follows, in order,
    /// and answers its settings as they now are (ADR 0088).
    pub fn save_run_configurations(
        &mut self,
        workspace_id: condr_core::WorkspaceId,
        configurations: Vec<condr_core::RunConfiguration>,
        renamed: Vec<(String, String)>,
    ) -> io::Result<Result<condr_core::protocol::RepositorySettings, String>> {
        self.settings_request(|server_id, session_id, request_id| {
            ClientMessage::SaveRunConfigurations {
                server_id,
                session_id,
                request_id,
                workspace_id,
                configurations,
                renamed,
            }
        })
    }

    fn settings_request(
        &mut self,
        message: impl FnOnce(
            condr_core::protocol::ServerId,
            condr_core::protocol::SessionId,
            u64,
        ) -> ClientMessage,
    ) -> io::Result<Result<condr_core::protocol::RepositorySettings, String>> {
        let request_id = self.next_request_id;
        self.next_request_id += 1;
        let message = message(
            self.overview.server_id,
            self.overview.session_id,
            request_id,
        );
        condr_core::protocol::write_message(&mut self.stream, &message)
            .map_err(|error| io::Error::other(error.to_string()))?;
        loop {
            match condr_core::protocol::read_message(&mut self.stream)
                .map_err(|error| io::Error::other(error.to_string()))?
            {
                ServerMessage::RepositorySettings {
                    request_id: answered,
                    result,
                    ..
                } if answered == request_id => return Ok(result),
                ServerMessage::Error { message } => return Err(io::Error::other(message)),
                ServerMessage::ServerStopping => {
                    return Err(io::Error::other("Server is stopping"));
                }
                _ => {}
            }
        }
    }

    /// One request about the Server's Tasks (ADR 0068). A Server that predates Tasks, or
    /// one built without them, answers with an `Err` whose message is
    /// [`condr_core::protocol::UNSUPPORTED_REQUEST`].
    pub fn task(
        &mut self,
        command: condr_core::TaskCommand,
    ) -> io::Result<Result<condr_core::TaskResponse, condr_core::TaskError>> {
        let request_id = self.next_request_id;
        self.next_request_id += 1;
        condr_core::protocol::write_message(
            &mut self.stream,
            &ClientMessage::Task {
                server_id: self.overview.server_id,
                request_id,
                command,
            },
        )
        .map_err(|error| io::Error::other(error.to_string()))?;
        loop {
            match condr_core::protocol::read_message(&mut self.stream)
                .map_err(|error| io::Error::other(error.to_string()))?
            {
                ServerMessage::Task {
                    request_id: answered,
                    result,
                } if answered == request_id => return Ok(result),
                ServerMessage::Error { message } => return Err(io::Error::other(message)),
                ServerMessage::ServerStopping => {
                    return Err(io::Error::other("Server is stopping"));
                }
                _ => {}
            }
        }
    }

    /// One request about the Device's Teams or a Team run (ADR 0082). A Server that
    /// predates Teams, or one built without them, answers with an `Err` whose message is
    /// [`condr_core::protocol::UNSUPPORTED_REQUEST`].
    pub fn team(
        &mut self,
        command: condr_core::TeamCommand,
    ) -> io::Result<Result<condr_core::TeamResponse, condr_core::TeamError>> {
        let request_id = self.next_request_id;
        self.next_request_id += 1;
        condr_core::protocol::write_message(
            &mut self.stream,
            &ClientMessage::Team {
                server_id: self.overview.server_id,
                request_id,
                command,
            },
        )
        .map_err(|error| io::Error::other(error.to_string()))?;
        loop {
            match condr_core::protocol::read_message(&mut self.stream)
                .map_err(|error| io::Error::other(error.to_string()))?
            {
                ServerMessage::Team {
                    request_id: answered,
                    result,
                } if answered == request_id => return Ok(result),
                ServerMessage::Error { message } => return Err(io::Error::other(message)),
                ServerMessage::ServerStopping => {
                    return Err(io::Error::other("Server is stopping"));
                }
                _ => {}
            }
        }
    }

    /// Hello/Welcome only: enough to know a compatible Server answers, without pulling
    /// its whole Bootstrap. The local probe uses this so startup does not transfer every
    /// terminal view once for the probe and again for the real connection.
    pub fn welcome(stream: S, hello: impl Into<Hello>) -> io::Result<(S, Welcome)> {
        handshake_exchange(stream, ClientHandshake::Hello(hello.into()))
    }

    /// Reads one complete Bootstrap: the header followed by its batches.
    fn read_bootstrap(stream: &mut S) -> io::Result<SessionBootstrap> {
        let bootstrap = match condr_core::protocol::read_message(stream)
            .map_err(|error| io::Error::other(error.to_string()))?
        {
            ServerMessage::Bootstrap(bootstrap) => bootstrap,
            other => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("unexpected bootstrap response: {other:?}"),
                ));
            }
        };
        let batch_count = bootstrap.batch_count;
        let mut assembler = BootstrapAssembler::new(bootstrap)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        for _ in 0..batch_count {
            let batch = match condr_core::protocol::read_message(stream)
                .map_err(|error| io::Error::other(error.to_string()))?
            {
                ServerMessage::BootstrapBatch(batch) => batch,
                other => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        format!("unexpected Bootstrap batch response: {other:?}"),
                    ));
                }
            };
            assembler
                .push(batch)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
        }
        assembler
            .finish()
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }

    /// Initial Bootstrap, present only for `connect`, which requests terminal views.
    pub fn server_build(&self) -> &str {
        &self.server_build
    }

    /// The Server's machine name, as a Client lists the Device (ADR 0040); empty from
    /// a Server that predates it.
    pub fn server_device_name(&self) -> &str {
        &self.server_device_name
    }

    pub fn bootstrap(&self) -> Option<&SessionBootstrap> {
        self.bootstrap.as_ref()
    }

    pub fn into_stream(self) -> S {
        self.stream
    }
}

#[cfg(test)]
mod tests;

/// Sends `handshake` and reads the Server's `Welcome`, turning a refusal into an error
/// whose kind and [`Refused`] say why: `Hello` for a terminal connection, `Streams` for a
/// Stream connection (ADR 0061).
pub(crate) fn handshake_exchange<S: ServerStream>(
    mut stream: S,
    handshake: ClientHandshake,
) -> io::Result<(S, Welcome)> {
    // A refused handshake surfaces as an I/O error with its own kind; keep it so
    // callers can tell "not authorized" from a framing problem. A read timeout is
    // `WouldBlock` on macOS and iOS ("os error 35"), which says nothing to a person.
    let io_error = |error: FramingError| match error {
        FramingError::Io(error)
            if matches!(
                error.kind(),
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock
            ) =>
        {
            io::Error::new(io::ErrorKind::TimedOut, "the device did not answer")
        }
        FramingError::Io(error) => error,
        other => io::Error::other(other.to_string()),
    };
    stream.set_read_timeout(Some(stream.welcome_timeout()))?;
    condr_core::protocol::write_message(&mut stream, &handshake).map_err(io_error)?;
    let welcome: Welcome = condr_core::protocol::read_message(&mut stream).map_err(io_error)?;
    if let Some(refusal) = welcome.refusal.clone() {
        return Err(Refused {
            refusal,
            server_protocol: welcome.protocol,
            server_build: welcome.build,
        }
        .into());
    }
    Ok((stream, welcome))
}
