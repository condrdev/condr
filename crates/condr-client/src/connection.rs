//! The Client's side of the protocol, shared by the GUI, the CLI and the Companion: the
//! handshake, the initial Bootstrap or overview, and the request/reply helpers the CLI
//! uses. The transport is the caller's, through [`ServerStream`] and [`Connector`].

use crate::calls::{CallTable, Received};
use condr_core::protocol::{
    AgentRequest, AgentResponse, Answer, BootstrapAssembler, Call, ClientHandshake, ClientMessage,
    EncodedPayload, Failure, FramingError, GitBranchesRequest, GitRequest, GroupRequest,
    GroupResponse, Hello, LayoutCommand, LayoutRequest, LayoutResult, PROTOCOL_VERSION,
    PaneRequest, ReadPane, Refusal, Request, SendInput, ServerMessage, SessionBootstrap,
    SessionEvent, SessionOverview, TaskRequest, TaskResponse, TeamRequest, TeamResponse, Welcome,
    WorkspaceQuery, WorktreeRequest, compat, kind,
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
    /// The Calls sent and not answered (ADR 0104).
    calls: CallTable,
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
        let calls = CallTable::new(&welcome);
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
            calls,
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

    /// Runs `commands` on a Pane's terminal in order, until the first it does not take.
    pub fn send_input(
        &mut self,
        pane_id: PaneId,
        commands: Vec<TerminalCommand>,
    ) -> io::Result<Result<(), Failure>> {
        match self.call(PaneRequest::SendInput(SendInput { pane_id, commands }))? {
            Answer::SendInput {
                request,
                outcome: Err(failure),
                ..
            } if failure.is(kind::UNSUPPORTED) => self.send_flat_input(request),
            Answer::SendInput { outcome, .. } => Ok(outcome),
            _ => unreachable!("a Call is answered as its own method"),
        }
    }

    /// [`Self::send_input`] to a Server up to 0.3.5, whose terminal input gets no answer:
    /// a Ping follows each command, and an `Error` before its Pong is the command's,
    /// compat(0.3.5).
    fn send_flat_input(&mut self, input: SendInput) -> io::Result<Result<(), Failure>> {
        let server_id = self.overview.server_id;
        for command in input.commands {
            let nonce = self.next_id();
            self.send(&ClientMessage::Terminal {
                server_id,
                session_id: self.overview.session_id,
                pane_id: input.pane_id,
                command,
            })?;
            let taken =
                self.exchange(
                    &ClientMessage::Ping { server_id, nonce },
                    |_, reply| match reply {
                        ServerMessage::Error { message } => {
                            Some(Ok(Err(Failure::new(kind::REJECTED, message))))
                        }
                        ServerMessage::Pong {
                            nonce: answered, ..
                        } if answered == nonce => Some(Ok(Ok(()))),
                        _ => None,
                    },
                )?;
            if taken.is_err() {
                return Ok(taken);
            }
        }
        Ok(Ok(()))
    }

    /// Tells the Server which Pane this Client looks at, or that it looks at none (ADR
    /// 0115). It has no answer; a Server that predates it sends an `Error`, which the next
    /// Call would take for its own, so it is only for one known to have it.
    pub fn looking(&mut self, pane: Option<PaneId>) -> io::Result<()> {
        self.send(&ClientMessage::Looking {
            server_id: self.overview.server_id,
            session_id: self.overview.session_id,
            pane,
        })
    }

    /// The last `lines` rows of a Pane, scrollback included.
    pub fn read_pane(
        &mut self,
        pane_id: PaneId,
        lines: u32,
    ) -> io::Result<Result<String, Failure>> {
        match self.call(PaneRequest::ReadPane(ReadPane { pane_id, lines }))? {
            Answer::ReadPane { outcome, .. } => Ok(outcome.map(|read| read.text)),
            _ => unreachable!("a Call is answered as its own method"),
        }
    }

    /// One Call to the Agents; a start, a wait, or a prompt that waits answers once the
    /// Agent reaches its state.
    pub fn agent(&mut self, request: AgentRequest) -> io::Result<Result<AgentResponse, Failure>> {
        Ok(match self.call(request)? {
            Answer::ListAvailableAgents { outcome, .. } => {
                outcome.map(AgentResponse::ListAvailableAgents)
            }
            Answer::ListAgents { outcome, .. } => outcome.map(AgentResponse::ListAgents),
            Answer::StartAgent { outcome, .. } => outcome.map(AgentResponse::StartAgent),
            Answer::PromptAgent { outcome, .. } => outcome.map(AgentResponse::PromptAgent),
            Answer::WaitAgent { outcome, .. } => outcome.map(AgentResponse::WaitAgent),
            Answer::AgentHooks { outcome, .. } => outcome.map(AgentResponse::AgentHooks),
            Answer::AgentSkill { outcome, .. } => outcome.map(AgentResponse::AgentSkill),
            Answer::SetAgentUnread { outcome, .. } => outcome.map(AgentResponse::SetAgentUnread),
            _ => unreachable!("a Call is answered as its own method"),
        })
    }

    /// Returns the command's actual created IDs, retaining its authoritative layout event,
    /// which comes before the answer (ADR 0010).
    pub fn layout(&mut self, command: LayoutCommand) -> io::Result<Result<LayoutResult, Failure>> {
        let answer = self.call_with(
            LayoutRequest::ApplyLayout(command),
            |connection, message| {
                if let ServerMessage::Event {
                    sequence,
                    event:
                        SessionEvent::LayoutChanged {
                            snapshot,
                            zoomed_panes,
                        },
                    ..
                } = message
                {
                    connection.overview.sequence = sequence;
                    connection.overview.snapshot = snapshot;
                    connection.overview.zoomed_panes = zoomed_panes;
                }
            },
        )?;
        match answer {
            Answer::ApplyLayout { outcome, .. } => Ok(outcome.map(|applied| applied.result)),
            _ => unreachable!("a Call is answered as its own method"),
        }
    }

    /// The notices heard since last taken, such as a branch a removal kept.
    pub fn take_notices(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notices)
    }

    /// One Call (ADR 0104), read until its answer, keeping the notices heard meanwhile.
    pub fn call(&mut self, request: impl Into<Request>) -> io::Result<Answer> {
        self.call_with(request, |_, _| {})
    }

    /// [`Self::call`], handing `heard` each other message that arrives before the answer.
    fn call_with(
        &mut self,
        request: impl Into<Request>,
        mut heard: impl FnMut(&mut Self, ServerMessage),
    ) -> io::Result<Answer> {
        let id = self.next_id();
        let call = Call {
            id,
            server_id: self.overview.server_id,
            session_id: self.overview.session_id,
            request: request.into(),
        };
        let message = match self.calls.send(call) {
            Ok(message) => message,
            Err(answer) => return Ok(answer),
        };
        self.exchange(&message, |connection, reply| {
            match connection.calls.receive(reply) {
                Received::Answer(answer) if answer.id() == id => Some(Ok(answer)),
                Received::Failure(failure) => Some(Err(io::Error::other(failure.message))),
                // One Call is in flight, so an error that answers none is its answer.
                Received::Message(ServerMessage::Error { message }) => {
                    Some(Err(io::Error::other(message)))
                }
                // A writer that fell behind dropped what it had queued, the answer perhaps
                // with it.
                Received::Message(ServerMessage::SubscriptionRejected { reason, .. }) => {
                    Some(Err(io::Error::other(reason)))
                }
                Received::Message(message) => {
                    heard(connection, message);
                    None
                }
                Received::Answer(_) => None,
            }
        })
    }

    /// A repository Workspace's branches and linked worktrees (ADR 0083); with `fetch`,
    /// after the person's own `git fetch` of the remote `start` names, else the default one.
    pub fn git_branches(
        &mut self,
        workspace_id: condr_core::WorkspaceId,
        fetch: bool,
        start: Option<String>,
    ) -> io::Result<Result<condr_core::GitBranches, Failure>> {
        let request = GitRequest::GetGitBranches(GitBranchesRequest {
            workspace_id,
            fetch,
            start,
        });
        match self.call(request)? {
            Answer::GetGitBranches { outcome, .. } => Ok(outcome),
            _ => unreachable!("a Call is answered as its own method"),
        }
    }

    /// Where the setup of the worktree `workspace_id` stands (ADR 0084); `None` without one.
    pub fn worktree_setup_status(
        &mut self,
        workspace_id: condr_core::WorkspaceId,
    ) -> io::Result<Option<String>> {
        let request = WorktreeRequest::GetWorktreeSetupStatus(WorkspaceQuery { workspace_id });
        match self.call(request)? {
            // A setup's status has no failure: a refused one has no setup to report.
            Answer::GetWorktreeSetupStatus { outcome, .. } => Ok(outcome.ok().flatten()),
            _ => unreachable!("a Call is answered as its own method"),
        }
    }

    /// One Call to the Server's Tasks (ADR 0068). A Server that predates Tasks, or one
    /// built without them, fails it with the kind [`kind::UNSUPPORTED`].
    pub fn task(&mut self, request: TaskRequest) -> io::Result<Result<TaskResponse, Failure>> {
        Ok(match self.call(request)? {
            Answer::CreateTask { outcome, .. } => outcome.map(TaskResponse::CreateTask),
            Answer::EditTask { outcome, .. } => outcome.map(TaskResponse::EditTask),
            Answer::DeleteTask { outcome, .. } => outcome.map(TaskResponse::DeleteTask),
            Answer::ArchiveTask { outcome, .. } => outcome.map(TaskResponse::ArchiveTask),
            Answer::RestoreTask { outcome, .. } => outcome.map(TaskResponse::RestoreTask),
            Answer::ReorderTask { outcome, .. } => outcome.map(TaskResponse::ReorderTask),
            Answer::GetTask { outcome, .. } => outcome.map(TaskResponse::GetTask),
            Answer::ListTasks { outcome, .. } => outcome.map(TaskResponse::ListTasks),
            Answer::StartTask { outcome, .. } => outcome.map(TaskResponse::StartTask),
            _ => unreachable!("a Call is answered as its own method"),
        })
    }

    /// One Call to the Device's Teams (ADR 0082). A Server that predates Teams, or one built
    /// without them, fails it with the kind [`kind::UNSUPPORTED`].
    pub fn team(&mut self, request: TeamRequest) -> io::Result<Result<TeamResponse, Failure>> {
        Ok(match self.call(request)? {
            Answer::ListTeams { outcome, .. } => outcome.map(TeamResponse::ListTeams),
            Answer::GetTeam { outcome, .. } => outcome.map(TeamResponse::GetTeam),
            Answer::SetTeam { outcome, .. } => outcome.map(TeamResponse::SetTeam),
            Answer::DeleteTeam { outcome, .. } => outcome.map(TeamResponse::DeleteTeam),
            _ => unreachable!("a Call is answered as its own method"),
        })
    }

    /// One Call to a group chat (ADR 0120), but for its watch. A Server that predates them
    /// fails it with the kind [`kind::UNSUPPORTED`].
    pub fn group(&mut self, request: GroupRequest) -> io::Result<Result<GroupResponse, Failure>> {
        Ok(match self.call(request)? {
            Answer::StartGroup { outcome, .. } => outcome.map(GroupResponse::StartGroup),
            Answer::GetGroupEntries { outcome, .. } => outcome.map(GroupResponse::GetGroupEntries),
            Answer::GetGroup { outcome, .. } => outcome.map(GroupResponse::GetGroup),
            Answer::SendGroupMessage { outcome, .. } => {
                outcome.map(GroupResponse::SendGroupMessage)
            }
            Answer::TakeBackGroupMessage { outcome, .. } => {
                outcome.map(GroupResponse::TakeBackGroupMessage)
            }
            Answer::AddGroupMember { outcome, .. } => outcome.map(GroupResponse::AddGroupMember),
            Answer::RemoveGroupMember { outcome, .. } => {
                outcome.map(GroupResponse::RemoveGroupMember)
            }
            Answer::StopGroup { outcome, .. } => outcome.map(GroupResponse::StopGroup),
            Answer::ContinueGroup { outcome, .. } => outcome.map(GroupResponse::ContinueGroup),
            _ => unreachable!("a Call is answered as its own method"),
        })
    }

    fn next_id(&mut self) -> u64 {
        let id = self.next_request_id;
        self.next_request_id += 1;
        id
    }

    fn send(&mut self, message: &ClientMessage) -> io::Result<()> {
        condr_core::protocol::write_message(&mut self.stream, message)
            .map_err(|error| io::Error::other(error.to_string()))
    }

    /// Sends `message` and reads until `answer` takes the reply to it, keeping the notices
    /// heard meanwhile. One request is outstanding at a time, and a stopping Server answers
    /// none.
    fn exchange<T>(
        &mut self,
        message: &ClientMessage,
        mut answer: impl FnMut(&mut Self, ServerMessage) -> Option<io::Result<T>>,
    ) -> io::Result<T> {
        self.send(message)?;
        loop {
            match condr_core::protocol::read_message(&mut self.stream)
                .map_err(|error| io::Error::other(error.to_string()))?
            {
                ServerMessage::ServerStopping => {
                    return Err(io::Error::other("Server is stopping"));
                }
                ServerMessage::Notice { message } => self.notices.push(message),
                reply => {
                    if let Some(answered) = answer(self, reply) {
                        return answered;
                    }
                }
            }
        }
    }

    /// Hello/Welcome only: enough to know a compatible Server answers, without pulling
    /// its whole Bootstrap. The local probe uses this so startup does not transfer every
    /// terminal view once for the probe and again for the real connection.
    pub fn welcome(stream: S, hello: impl Into<Hello>) -> io::Result<(S, Welcome)> {
        handshake_exchange(stream, ClientHandshake::Hello(hello.into()))
    }

    /// One Call on a stream [`Self::welcome`] opened, read until its answer, as the
    /// Server's own commands make it. A Server that predates Calls takes its flat member,
    /// compat(0.3.3): a bare `Error` fails the one Call in flight, and `ServerStopping`
    /// answers a stop or a restart, which that Server says instead.
    pub fn call_welcomed(
        stream: &mut S,
        welcome: &Welcome,
        request: impl Into<Request>,
    ) -> io::Result<Answer> {
        const ID: u64 = 1;
        let calls = CallTable::new(welcome);
        let request = request.into();
        let call = Call {
            id: ID,
            server_id: welcome.server_id,
            session_id: welcome.session_id,
            request: request.clone(),
        };
        let message = match calls.send(call) {
            Ok(message) => message,
            Err(answer) => return Ok(answer),
        };
        condr_core::protocol::write_message(stream, &message)
            .map_err(|error| io::Error::other(error.to_string()))?;
        loop {
            let message = condr_core::protocol::read_message(stream)
                .map_err(|error| io::Error::other(error.to_string()))?;
            let outcome = match calls.receive(message) {
                Received::Answer(answer) => return Ok(answer),
                Received::Failure(failure) => return Err(io::Error::other(failure.message)),
                Received::Message(ServerMessage::Error { message }) => {
                    Err(Failure::new(kind::REJECTED, message))
                }
                Received::Message(ServerMessage::ServerStopping)
                    if compat::answered_by_stopping(&request) =>
                {
                    Ok(EncodedPayload::default())
                }
                Received::Message(_) => continue,
            };
            return Ok(request.answer(ID, outcome));
        }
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

    /// Whether the Server takes `method`, as its `Welcome` says (ADR 0104).
    pub fn server_takes(&self, method: &str) -> bool {
        self.calls.takes(method)
    }

    /// Whether the Server has Chats (ADR 0115). One that predates them, or was built without
    /// them, would ignore the word it does not know and do something else.
    pub fn has_chats(&self) -> bool {
        self.server_takes("/condr.v1.ChatService/OpenChat")
    }

    /// Whether the Server has group chats (ADR 0120), which one built without Teams has not.
    pub fn has_groups(&self) -> bool {
        self.server_takes("/condr.v1.GroupService/StartGroup")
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

    /// The stream and the Calls in flight on it, for the threads that keep it open.
    pub(crate) fn into_parts(self) -> (S, CallTable) {
        (self.stream, self.calls)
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
