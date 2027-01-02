//! A Device that answers as the test says: the real protocol over the real transport, and
//! nothing behind it. One Workspace holds a Chat, or a group chat, and a terminal.

use condr_client::{
    Authority, DeviceKey, NoiseStream, PublicKey, RemoteStream, Secret, Stream, StreamConnection,
};
use condr_core::protocol::{
    BootstrapBatch, BootstrapHeader, BootstrapRecord, ChatCall, ClientHandshake, ClientMessage,
    GroupCall, LayoutCall, PaneAgentSnapshot, ReplySink, Request, RuntimeEpoch, ServerId,
    ServerMessage, ServerSettings, SessionEvent, SessionId, StreamTarget, TeamCall, Welcome,
    Written, encode_bootstrap_record, read_message, write_message,
};
use condr_core::{
    AgentKind, AgentSnapshot, AgentState, ChatContent, GroupContent, PaneContent, PaneId, Session,
    WorkspaceId,
};
use condr_mobile::{Companion, Listener, SavedDevice, generate_seed};
use std::io;
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

const SERVER: ServerId = ServerId(7);
const SESSION: SessionId = SessionId(1);
/// How long a test waits for what is to come, and for what is not to.
pub const PATIENCE: Duration = Duration::from_secs(20);
pub const QUIET: Duration = Duration::from_millis(300);

/// Wakes the app as a phone's main thread is.
struct Wake(Mutex<mpsc::Sender<()>>);

impl Listener for Wake {
    fn changed(&self) {
        let _ = self.0.lock().unwrap().send(());
    }
}

/// A phone paired with `device` that connects to it, and what wakes its app.
pub fn phone(device: &Device) -> (Arc<Companion>, mpsc::Receiver<()>) {
    let (wakes, changed) = mpsc::channel();
    let saved = SavedDevice {
        address: device.address.clone(),
        label: "desk".into(),
    };
    let wake = Arc::new(Wake(Mutex::new(wakes)));
    let companion = Companion::new(generate_seed().unwrap(), "phone".into(), vec![saved], wake);
    let companion = companion.unwrap();
    companion.resume();
    (companion, changed)
}

/// What the app waits for off its main thread.
pub fn aside<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> mpsc::Receiver<T> {
    let (done, result) = mpsc::channel();
    std::thread::spawn(move || done.send(work()));
    result
}

pub fn result<T>(waiting: &mpsc::Receiver<T>) -> T {
    waiting.recv_timeout(PATIENCE).expect("no answer came")
}

/// Knows the one phone.
struct Paired(DeviceKey);

impl Authority for Paired {
    fn device_key(&self) -> io::Result<DeviceKey> {
        Ok(self.0.clone())
    }

    fn is_authorized(&self, _: &PublicKey) -> io::Result<bool> {
        Ok(true)
    }

    fn pending_invite(&self) -> io::Result<Option<Secret>> {
        Ok(None)
    }

    fn complete_pairing(&self, _: PublicKey, _: &str, _: &Secret) -> io::Result<()> {
        Ok(())
    }

    fn record_seen(&self, _: &PublicKey, _: &str, _: bool) -> io::Result<()> {
        Ok(())
    }
}

pub struct Device {
    pub address: String,
    pub workspace: WorkspaceId,
    /// The Chat's Pane, or the group chat's.
    pub chat: PaneId,
    /// The Panes of a group chat's Members, `lead` first and then `dev`.
    pub members: Vec<PaneId>,
    pub terminal: PaneId,
    connections: mpsc::Receiver<Connection>,
    pub streams: mpsc::Receiver<(Stream, StreamTarget)>,
}

/// One connection of the phone's, from its Welcome on.
pub struct Connection {
    said: mpsc::Receiver<Said>,
    subscribed: mpsc::Receiver<()>,
    writer: Arc<Writer>,
    socket: TcpStream,
    bootstrap: Vec<ServerMessage>,
}

/// What the phone said, but for what every connection does.
pub enum Said {
    Chat(Box<ChatCall>),
    Group(Box<GroupCall>),
    Team(Box<TeamCall>),
    Layout(Box<LayoutCall>),
    Looking(Option<PaneId>),
    Cancel(u64),
}

struct Writer(Mutex<NoiseStream>);

impl ReplySink for Writer {
    fn send(&self, message: ServerMessage) -> bool {
        // The connection may be gone, as a real one's.
        let _ = write_message(&mut *self.0.lock().unwrap(), &message);
        false
    }

    fn send_then(&self, message: ServerMessage, written: Written) -> bool {
        self.send(message);
        written();
        false
    }
}

impl Device {
    pub fn with_chats() -> Self {
        Self::start(true, false)
    }

    pub fn without_chats() -> Self {
        Self::start(false, false)
    }

    pub fn with_group() -> Self {
        Self::start(true, true)
    }

    fn start(chats: bool, group: bool) -> Self {
        let mut session = Session::new();
        let root = if cfg!(windows) { r"C:\code" } else { "/code" };
        let workspace = session.create_workspace(root.into()).unwrap();
        let first = |session: &Session| session.workspaces()[0].tabs()[0].panes()[0].id();
        let chat = first(&session);
        let terminal = session
            .split_pane(chat, condr_core::SplitDirection::Horizontal, 0.5)
            .unwrap();
        let content = ChatContent {
            title: Some("Fix the build".into()),
            ..ChatContent::new(AgentKind::Codex, root.into())
        };
        let content = if group {
            let member = |name: &str| (name.into(), name.into(), name == "lead", content.clone());
            let members = ["lead", "dev"].iter().map(|name| member(name)).collect();
            PaneContent::Group(GroupContent::new("pair".into(), members).unwrap())
        } else {
            PaneContent::Chat(content)
        };
        assert!(session.set_pane_content(chat, content));
        let content = session.pane(chat).unwrap().group();
        let members = content.into_iter().flat_map(|group| &group.members);
        let members = members.map(|member| member.pane()).collect();
        let agent = |pane_id, kind, state| {
            BootstrapRecord::Agent(PaneAgentSnapshot {
                pane_id,
                agent: AgentSnapshot {
                    session_id: Some("b5ff5cbc-3dfd-4f3a-9b40-bb1b2e3ce7bd".into()),
                    kind,
                    state,
                    detail: None,
                },
                unseen: false,
            })
        };
        let records = [
            agent(chat, AgentKind::Codex, AgentState::Working),
            agent(terminal, AgentKind::Claude, AgentState::Idle),
        ];
        let mut bootstrap = vec![ServerMessage::Bootstrap(BootstrapHeader {
            server_id: SERVER,
            runtime_epoch: RuntimeEpoch(1),
            session_id: SESSION,
            sequence: 0,
            snapshot: session.snapshot(),
            settings: ServerSettings::default(),
            batch_count: records.len() as u32,
        })];
        for (index, record) in records.iter().enumerate() {
            bootstrap.push(ServerMessage::BootstrapBatch(BootstrapBatch {
                server_id: SERVER,
                session_id: SESSION,
                batch_index: index as u32,
                record_index: index as u32,
                chunk_index: 0,
                chunk_count: 1,
                payload: encode_bootstrap_record(record).unwrap(),
            }));
        }

        let key = DeviceKey::generate().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("tcp://{}@{}", key.public(), listener.local_addr().unwrap());
        let (connected, connections) = mpsc::channel();
        let (opened, streams) = mpsc::channel();
        std::thread::spawn(move || {
            let authority: Arc<dyn Authority> = Arc::new(Paired(key));
            // Streams' ends, held for as long as the test runs.
            let mut held = Vec::new();
            for socket in listener.incoming().flatten() {
                let kept = socket.try_clone().unwrap();
                let mut stream = NoiseStream::responder(socket, Arc::clone(&authority)).unwrap();
                let Ok(handshake) = read_message(&mut stream) else {
                    continue;
                };
                let mut welcome = Welcome::new(SERVER, SESSION, None, "desk".into());
                if !chats {
                    welcome.methods.retain(|method| {
                        !["ChatService", "GroupService"]
                            .iter()
                            .any(|s| method.contains(s))
                    });
                }
                write_message(&mut stream, &welcome).unwrap();
                match handshake {
                    ClientHandshake::Hello(_) => {
                        if connected
                            .send(Connection::start(stream, kept, bootstrap.clone()))
                            .is_err()
                        {
                            return;
                        }
                    }
                    ClientHandshake::Streams(_) => {
                        let opened = Mutex::new(opened.clone());
                        held.push(
                            StreamConnection::serve(RemoteStream::Tcp(stream), move |s, target| {
                                let _ = opened.lock().unwrap().send((s, target));
                            })
                            .unwrap(),
                        );
                    }
                    other => panic!("unexpected {other:?}"),
                }
            }
        });
        Self {
            address,
            workspace,
            chat,
            members,
            terminal,
            connections,
            streams,
        }
    }

    /// The phone's next connection.
    pub fn accept(&self) -> Connection {
        self.connections.recv_timeout(PATIENCE).unwrap()
    }
}

impl Connection {
    fn start(stream: NoiseStream, socket: TcpStream, bootstrap: Vec<ServerMessage>) -> Self {
        let (says, said) = mpsc::channel();
        let (subscribes, subscribed) = mpsc::channel();
        let mut reader = stream.try_clone().unwrap();
        let writer = Arc::new(Writer(Mutex::new(stream)));
        let answers = Arc::clone(&writer);
        let records = bootstrap.clone();
        std::thread::spawn(move || {
            while let Ok(message) = read_message(&mut reader) {
                let said = match message {
                    ClientMessage::SnapshotRequest { .. } => {
                        for message in records.clone() {
                            answers.send(message);
                        }
                        continue;
                    }
                    ClientMessage::Subscribe { session_id, .. } => {
                        answers.send(ServerMessage::Subscribed {
                            server_id: SERVER,
                            session_id,
                            sequence: 0,
                        });
                        let _ = subscribes.send(());
                        continue;
                    }
                    ClientMessage::Call(call) => {
                        let call = call.inbound(Arc::clone(&answers) as Arc<dyn ReplySink>);
                        match call.request {
                            Request::Chat(request) => {
                                Said::Chat(Box::new(request.into_call(call.responder)))
                            }
                            Request::Group(request) => {
                                Said::Group(Box::new(request.into_call(call.responder)))
                            }
                            Request::Team(request) => {
                                Said::Team(Box::new(request.into_call(call.responder)))
                            }
                            Request::Layout(request) => {
                                Said::Layout(Box::new(request.into_call(call.responder)))
                            }
                            other => panic!("unexpected {other:?}"),
                        }
                    }
                    ClientMessage::Looking { pane, .. } => Said::Looking(pane),
                    ClientMessage::Cancel { id } => Said::Cancel(id),
                    ClientMessage::WatchTerminals { .. } | ClientMessage::Terminal { .. } => {
                        continue;
                    }
                    other => panic!("unexpected {other:?}"),
                };
                if says.send(said).is_err() {
                    return;
                }
            }
        });
        Self {
            said,
            subscribed,
            writer,
            socket,
            bootstrap,
        }
    }

    pub fn next(&self) -> Said {
        self.said
            .recv_timeout(PATIENCE)
            .expect("the phone said nothing")
    }

    /// The next Call, past what the phone says it looks at and no longer watches.
    pub fn call(&self) -> ChatCall {
        loop {
            if let Said::Chat(call) = self.next() {
                return *call;
            }
        }
    }

    /// The next Call about a group chat, past the same.
    pub fn group_call(&self) -> GroupCall {
        loop {
            if let Said::Group(call) = self.next() {
                return *call;
            }
        }
    }

    /// Whether the phone says nothing for a while.
    pub fn is_quiet(&self) -> bool {
        self.said.recv_timeout(QUIET).is_err()
    }

    /// Sends a Bootstrap nobody asked for, as one that falls behind gets.
    pub fn bootstrap(&self) {
        for message in self.bootstrap.clone() {
            self.writer.send(message);
        }
    }

    /// The Session's `sequence`th change since the Bootstrap, once the phone follows them.
    pub fn event(&self, sequence: u64, event: SessionEvent) {
        if sequence == 1 {
            self.subscribed.recv_timeout(PATIENCE).unwrap();
        }
        self.writer.send(ServerMessage::Event {
            server_id: SERVER,
            session_id: SESSION,
            sequence,
            event,
        });
    }

    /// The path is gone, as when a phone goes to the background.
    pub fn cut(self) {
        self.socket.shutdown(Shutdown::Both).unwrap();
    }
}
