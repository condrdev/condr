//! Chats of a real Server whose Agents' CLIs are the stand-in (ADR 0115, "Tests"): what the
//! rules alone cannot show, processes, files, connections and restarts.

use condr_client::{StreamConnection, StreamFailure, chat::ChatModel};
use condr_core::chat::{
    ChatImage, ChatPhase, ChatProblemKind, Entry, EntryContent, MarkerKind, MessageId, MessagePart,
    Origin, PauseReason, RequestAnswer, RequestState, SenderKind, Turn, TurnOutcome, plain_text,
};
use condr_core::protocol::*;
use condr_core::{
    AgentKind, AgentState, ChatProtocol, ChatSpec, PaneId, ProcessIdentity, SplitDirection,
    WorkspaceId,
};
use condr_host::{ClientConnection, Endpoint, EndpointStream};
use serde_json::{Value, json};
use std::io::BufRead as _;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

mod common;
use common::unique_suffix;

const PATIENCE: Duration = Duration::from_secs(20);
const PNG: &[u8] = include_bytes!("../../../assets/brand/condr.iconset/icon_16x16.png");

/// One Call to `ChatService` and its method's own response.
macro_rules! call {
    ($client:expr, $method:ident($request:expr)) => {
        match $client.call(ChatRequest::$method($request)).unwrap() {
            Answer::$method { outcome, .. } => outcome,
            other => panic!("{other:?}"),
        }
    };
}

#[path = "chats/back.rs"]
mod back;
#[path = "chats/groups.rs"]
mod groups;
#[path = "chats/handover.rs"]
mod handover;

struct Server {
    /// Whom its Chats are with.
    agent: AgentKind,
    root: PathBuf,
    /// The folder of the first Workspace.
    work: PathBuf,
    endpoint: Endpoint,
    command: Command,
    child: Child,
}

fn on_acp(chat: &ChatSpec) -> bool {
    matches!(chat.protocol, ChatProtocol::Acp(_))
}

/// Whether its CLI asks for a folder's consent.
fn asks(agent: AgentKind) -> bool {
    use AgentKind::{Antigravity, Claude, CodeBuddy, Codex, Grok, MiMo};
    matches!(
        agent,
        Claude | Codex | Grok | Antigravity | CodeBuddy | MiMo
    )
}

/// Whether its CLI lists the conversations it has.
fn lists(agent: AgentKind) -> bool {
    agent != AgentKind::CodeBuddy
}

/// Runs `test` with a Server for each Agent.
fn with_each(test: impl Fn(Server) + Sync) {
    with_those(|_| true, test);
}

/// Whether the stand-in can play it. Qoder CLI opens no conversation signed out, so nothing of it
/// is recorded, and a person tries it by hand.
fn is_recorded(agent: AgentKind) -> bool {
    !matches!(agent, AgentKind::Qoder | AgentKind::QoderCn)
}

/// Runs `test` with a Server for each Agent whose Chat is one of `those`.
fn with_those(those: impl Fn(&ChatSpec) -> bool, test: impl Fn(Server) + Sync) {
    side_by_side(those, |agent| test(Server::with(agent, |_| {})));
}

/// Runs `test` for each Agent whose Chat is one of `those`, a few at once, since it mostly waits.
fn side_by_side(those: impl Fn(&ChatSpec) -> bool, test: impl Fn(AgentKind) + Sync) {
    let is_one = |agent: &AgentKind| is_recorded(*agent) && agent.chat().is_some_and(&those);
    let agents: Vec<_> = AgentKind::ALL.into_iter().filter(is_one).collect();
    let test = &test;
    for some in agents.chunks(4) {
        thread::scope(|scope| {
            for &agent in some {
                // A test that fails says in which thread.
                let thread = thread::Builder::new().name(agent.label().into());
                thread.spawn_scoped(scope, move || test(agent)).unwrap();
            }
        });
    }
}

impl Server {
    fn new() -> Self {
        Self::with(AgentKind::Claude, |_| {})
    }

    fn with(agent: AgentKind, configure: impl FnOnce(&mut Command)) -> Self {
        let root = std::env::temp_dir().join(format!("condr-chats-{}", unique_suffix()));
        for directory in ["bin", "work", "condr", "claude", "codex", "acp"] {
            std::fs::create_dir_all(root.join(directory)).unwrap();
        }
        // The CLIs name a directory by its real path, as a process sees it.
        let root = root.canonicalize().unwrap();
        #[cfg(windows)]
        let root = PathBuf::from(root.to_string_lossy().trim_start_matches(r"\\?\"));
        let fake = env!("CARGO_BIN_EXE_fake-agent");
        for cli in [
            "claude",
            "codex",
            "opencode",
            "grok",
            "omp",
            "agy",
            "qwen",
            "kimi",
            "codebuddy",
            "mimo",
            "mcode",
        ] {
            #[cfg(unix)]
            std::os::unix::fs::symlink(fake, root.join("bin").join(cli)).unwrap();
            #[cfg(windows)]
            std::fs::copy(fake, root.join(format!("bin/{cli}.exe"))).unwrap();
        }
        // Grok Build asks only about a folder with settings of its own.
        std::fs::write(root.join("work/.mcp.json"), "{}").unwrap();
        // None of the person's own shell, whose files may do anything.
        let shell = if cfg!(windows) {
            "powershell.exe"
        } else {
            "/bin/sh"
        };
        let config = format!("[server.terminal]\nshell = '{shell}'\n");
        std::fs::write(root.join("condr/config.toml"), config).unwrap();
        let bin = [root.join("bin")];
        let path = if cfg!(windows) {
            let own = std::env::var_os("PATH").unwrap();
            std::env::join_paths(bin.into_iter().chain(std::env::split_paths(&own)))
        } else {
            std::env::join_paths(bin.into_iter().chain(["/usr/bin".into(), "/bin".into()]))
        };
        let endpoint = Endpoint::local(root.join("server.sock"));
        let condr = PathBuf::from(env!("CARGO_BIN_EXE_condr"));
        // A Pane's PATH on Windows is the registry's, after the folder of the Server's own
        // `condr`: only there does its shell find the stand-ins.
        #[cfg(windows)]
        let condr = {
            for file in ["condr.exe", "conpty.dll", "OpenConsole.exe"] {
                let (built, here) = (condr.with_file_name(file), root.join("bin").join(file));
                std::fs::hard_link(&built, &here)
                    .or_else(|_| std::fs::copy(&built, &here).map(|_| ()))
                    .unwrap();
            }
            root.join("bin/condr.exe")
        };
        let mut command = Command::new(condr);
        command
            .args(["server", "run", "--endpoint"])
            .arg(endpoint.as_local_path().unwrap())
            .arg("--snapshot")
            .arg(root.join("condr/session.bin"))
            .env("CONDR_CONFIG_DIR", root.join("condr"))
            .env("CONDR_DATA_DIR", root.join("condr"))
            .env("CONDR_LOG_DIR", root.join("condr"))
            .env("CONDR_LOG", "trace")
            .env("PATH", path.unwrap())
            // Antigravity, CodeBuddy and MiMo keep the folders they trust there.
            .env("HOME", &root)
            .env("USERPROFILE", &root)
            // PowerShell keeps what was typed there.
            .env("APPDATA", &root)
            .env("CLAUDE_CONFIG_DIR", root.join("claude"))
            .env("CODEX_HOME", root.join("codex"))
            .env("CONDR_FAKE_AGENT_HOME", root.join("acp"))
            .env("CONDR_FAKE_AGENT_LOG", root.join("log"))
            .stdout(Stdio::null())
            .stderr(Stdio::inherit());
        configure(&mut command);
        let mut server = Self {
            agent,
            work: root.join("work"),
            child: command.spawn().unwrap(),
            root,
            endpoint,
            command,
        };
        server.connected();
        server
    }

    fn connected(&mut self) {
        until("the Server listens", || self.endpoint.connect().ok());
    }

    /// Without a word to it, as a crash or the machine would.
    fn crash(&mut self) {
        self.child.kill().unwrap();
        self.child.wait().unwrap();
    }

    fn stop(&mut self) {
        let _ = condr_host::stop_server(&self.endpoint);
        until("the Server stops", || self.child.try_wait().unwrap());
    }

    fn start(&mut self) {
        self.child = self.command.spawn().unwrap();
        self.connected();
    }

    fn connect(&self) -> ClientConnection {
        ClientConnection::connect_overview(&self.endpoint, "chat-test").unwrap()
    }

    /// `condr <args>` as run in `pane`, with this Server's files alone.
    fn condr(&self, pane: Option<PaneId>, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_condr"));
        command
            .args(args)
            .env("CONDR_SOCKET_PATH", self.endpoint.as_local_path().unwrap())
            .env("CONDR_CONFIG_DIR", self.root.join("condr"))
            .env("CONDR_DATA_DIR", self.root.join("condr"))
            .env("CONDR_LOG_DIR", self.root.join("condr"))
            .env_remove("CONDR_DEVICE")
            .env_remove("CONDR_PANE_ID");
        if let Some(pane) = pane {
            command.env("CONDR_PANE_ID", pane.as_u64().to_string());
        }
        command
    }

    fn run(&self, args: &[&str]) -> Value {
        let output = self.condr(None, args).output().unwrap();
        printed(output).unwrap_or_else(|code| panic!("{args:?}: {code}"))
    }

    fn workspace(&self, client: &mut ClientConnection, root: &Path) -> WorkspaceId {
        let create = LayoutCommand::CreateWorkspace {
            root_directory: root.to_path_buf(),
            name: None,
        };
        match client.layout(create).unwrap().unwrap() {
            LayoutResult::WorkspaceCreated { workspace_id, .. } => workspace_id,
            other => panic!("{other:?}"),
        }
    }

    fn opening(&self, place: ChatPlace) -> ChatOpen {
        ChatOpen {
            place,
            agent: self.agent,
            directory: None,
            conversation: None,
            here: false,
            trust_folder: true,
            name: None,
            by: me(),
        }
    }

    /// A Chat in a Workspace of `work`, whose folder is trusted.
    fn chat(&self, client: &mut ClientConnection) -> PaneId {
        let workspace = self.workspace(client, &self.work);
        call!(client, OpenChat(self.opening(ChatPlace::NewTab(workspace))))
            .unwrap()
            .pane
    }

    fn streams(&self) -> StreamConnection {
        StreamConnection::connect(&self.endpoint, "chat-test")
            .unwrap()
            .0
    }

    /// Adds an image to a message, as an app does when one is chosen.
    fn upload(&self, pane: PaneId, bytes: &[u8]) -> Result<MessagePart, StreamFailure> {
        let id = uuid::Uuid::now_v7().to_string();
        let target = StreamTarget::ChatImageUpload {
            pane,
            id: id.clone(),
        };
        let streams = self.streams();
        let stream = streams.open(target)?;
        stream.opened()?;
        stream.write(bytes)?;
        stream.finish();
        stream.read()?;
        Ok(MessagePart::Image(ChatImage {
            id,
            mime: "image/png".into(),
            name: Some("logo.png".into()),
            bytes: bytes.len() as u64,
        }))
    }

    /// The lines the CLIs wrote of themselves.
    fn log(&self) -> Vec<Value> {
        let text = std::fs::read_to_string(self.root.join("log")).unwrap_or_default();
        text.lines()
            // One being written now is not whole.
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }

    /// What the Panes show and what the Server logged, for a test that failed.
    fn shows_and_tells(&self) {
        for pane in 1..20_u64 {
            let read = ["pane", "read", &pane.to_string()];
            if let Ok(screen) = self.condr(None, &read).output()
                && screen.status.success()
            {
                let screen = String::from_utf8_lossy(&screen.stdout);
                eprintln!("Pane {pane} shows:\n{}", screen.trim_end());
            }
        }
        for file in std::fs::read_dir(self.root.join("condr"))
            .into_iter()
            .flatten()
        {
            let path = file.expect("a file").path();
            if path.to_string_lossy().contains(".log")
                && let Ok(log) = std::fs::read_to_string(&path)
            {
                eprintln!("{} says:\n{log}", path.display());
            }
        }
    }

    /// The starts of the Agent's CLI, each with its `args`, `env`, `cwd` and `pid`.
    fn starts(&self) -> Vec<Value> {
        let mut log = self.log();
        log.retain(|line| {
            let name = line["args"][0].as_str().map(Path::new);
            let name = name.and_then(Path::file_stem);
            name.is_some_and(|name| name == self.agent.spec().executable)
        });
        log
    }

    /// What the CLIs were told, in order.
    fn told(&self) -> Vec<Value> {
        let log = self.log().into_iter();
        log.filter_map(|line| line.get("got").cloned()).collect()
    }

    /// The content of the messages the CLIs were given, in order.
    fn given(&self) -> Vec<Value> {
        let content = |frame: Value| match self.agent {
            AgentKind::Codex if frame["method"] == "turn/start" => {
                Some(frame["params"]["input"].clone())
            }
            _ if frame["method"] == "session/prompt" => Some(frame["params"]["prompt"].clone()),
            _ if frame["type"] == "user" => Some(frame["message"]["content"].clone()),
            _ => None,
        };
        self.told().into_iter().filter_map(content).collect()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        if thread::panicking() {
            self.shows_and_tells();
        }
        let _ = condr_host::stop_server(&self.endpoint);
        let deadline = Instant::now() + PATIENCE;
        while self.child.try_wait().ok().flatten().is_none() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        if thread::panicking() {
            // Without the environment, which may hold the person's keys.
            let mut said = self.log();
            for line in &mut said {
                line.as_object_mut().map(|line| line.remove("env"));
            }
            eprintln!("the CLIs said: {said:#?}");
        }
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn until<T>(what: &str, mut ready: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + PATIENCE;
    loop {
        if let Some(ready) = ready() {
            return ready;
        }
        assert!(Instant::now() < deadline, "in vain: {what}");
        thread::sleep(Duration::from_millis(20));
    }
}

/// A process by its number, which is another's by and by.
fn process(pid: &Value) -> ProcessIdentity {
    ProcessIdentity::of(pid.as_u64().unwrap() as u32).expect("it runs")
}

fn gone(process: ProcessIdentity) {
    until("the process ends", || {
        (ProcessIdentity::of(process.pid) != Some(process)).then_some(())
    });
}

fn me() -> Caller {
    Caller::app(Origin::Desktop)
}

fn message(pane: PaneId, parts: Vec<MessagePart>) -> ChatSend {
    let id = MessageId::from_uuid(uuid::Uuid::now_v7());
    ChatSend::new(pane, id, parts, me())
}

/// A Server with the installed CLI `script/chat-e2e/chat_e2e.py` names, in a home it made and
/// with a model it plays: no account. The CLI's environment, too.
fn real_cli() -> (Server, Vec<(String, String)>) {
    let about = std::env::var("CONDR_REAL_CLI").expect("the script names a file");
    let about: Value = serde_json::from_slice(&std::fs::read(about).unwrap()).unwrap();
    let agent = AgentKind::parse_label(about["agent"].as_str().unwrap()).unwrap();
    let environment = about["environment"].as_object().unwrap().iter();
    let environment: Vec<_> = environment
        .map(|(key, value)| (key.clone(), value.as_str().unwrap().to_owned()))
        .collect();
    let mut server = Server::with(agent, |command| {
        let own: Vec<_> = command
            .get_envs()
            .filter_map(|(key, value)| Some((key.to_owned(), value?.to_owned())))
            .filter(|(key, _)| key == "PATH" || key.to_string_lossy().starts_with("CONDR_"))
            .collect();
        command.env_clear().envs(own).envs(environment.clone());
    });
    server.work = about["work"].as_str().unwrap().into();
    for (name, program) in about["programs"].as_object().unwrap() {
        let link = server.root.join("bin").join(name);
        let _ = std::fs::remove_file(link.with_extension(std::env::consts::EXE_EXTENSION));
        // On Windows it is on this process's own PATH, which the Server has as well.
        #[cfg(unix)]
        std::os::unix::fs::symlink(program.as_str().unwrap(), link).unwrap();
        #[cfg(windows)]
        let _ = program;
    }
    (server, environment)
}

fn say(client: &mut ClientConnection, pane: PaneId, text: &str) -> MessageId {
    let message = message(pane, vec![MessagePart::Text(text.into())]);
    let id = message.id;
    call!(client, SendChatMessage(message)).unwrap();
    id
}

fn wait(client: &mut ClientConnection, pane: PaneId, id: MessageId) -> ChatWaited {
    let wait = ChatWait {
        pane,
        id,
        timeout_ms: PATIENCE.as_millis() as u64,
        caller: None,
    };
    call!(client, WaitForChatMessage(wait)).unwrap()
}

/// Waits until its Turn is over, whatever the Agent asks before.
fn over(client: &mut ClientConnection, pane: PaneId, id: MessageId) -> Turn {
    until("its Turn is over", || match wait(client, pane, id) {
        ChatWaited::Ended { turn, .. } => Some(turn),
        ChatWaited::Blocked { .. } => None,
        other => panic!("{other:?}"),
    })
}

/// Says something and hears how that went.
fn ask(client: &mut ClientConnection, pane: PaneId, text: &str) -> (TurnOutcome, Option<String>) {
    let id = say(client, pane, text);
    match wait(client, pane, id) {
        ChatWaited::Ended { turn, answer } => {
            assert_eq!(turn.message, Some(id));
            (turn.outcome, answer)
        }
        other => panic!("{other:?}"),
    }
}

fn agent(client: &mut ClientConnection, pane: PaneId) -> AgentInfo {
    let AgentResponse::ListAgents(agents) =
        client.agent(AgentRequest::ListAgents(())).unwrap().unwrap()
    else {
        panic!("the Agents");
    };
    agents
        .into_iter()
        .find(|agent| agent.pane_id == pane)
        .unwrap()
}

/// What a `condr` printed; its error's code when it failed.
fn printed(output: Output) -> Result<Value, String> {
    let ok = output.status.success();
    let text = if ok { output.stdout } else { output.stderr };
    let value: Value = serde_json::from_slice(&text)
        .unwrap_or_else(|_| panic!("{}", String::from_utf8_lossy(&text)));
    match ok {
        true => Ok(value),
        false => Err(value["error"]["code"].as_str().unwrap().to_owned()),
    }
}

/// A connection on which the watch `request` is Call 1.
fn watch(server: &Server, request: &Request) -> EndpointStream {
    let connection = server.connect();
    let (server_id, session_id) = {
        let overview = connection.overview();
        (overview.server_id, overview.session_id)
    };
    let mut stream = connection.into_stream();
    stream.set_read_timeout(Some(PATIENCE)).unwrap();
    let call = Call {
        id: 1,
        server_id,
        session_id,
        request: request.clone(),
    };
    write_message(&mut stream, &ClientMessage::Call(call)).unwrap();
    stream
}

/// A Chat as an app shows it, on a connection of its own.
struct View {
    stream: EndpointStream,
    request: Request,
    model: ChatModel,
}

impl View {
    fn open(server: &Server, pane: PaneId) -> Self {
        Self::reopen(server, pane, ChatModel::default())
    }

    fn reopen(server: &Server, pane: PaneId, model: ChatModel) -> Self {
        let position = model.position();
        let request: Request = ChatRequest::WatchChat(ChatWatch { pane, position }).into();
        let stream = watch(server, &request);
        Self {
            stream,
            request,
            model,
        }
    }

    /// The next update taken in, or why there is none.
    fn next(&mut self) -> Result<(), Option<Failure>> {
        loop {
            let ServerMessage::Reply(reply) = read_message(&mut self.stream).unwrap() else {
                continue;
            };
            if !reply.more {
                return Err(reply.outcome.err());
            }
            let answer = self.request.clone().answer(reply.id, reply.outcome);
            let Answer::WatchChat { outcome, .. } = answer else {
                panic!("a watch's update");
            };
            self.model.apply(outcome.unwrap()).unwrap();
            return Ok(());
        }
    }

    fn until(&mut self, what: &str, ready: impl Fn(&ChatModel) -> bool) -> &ChatModel {
        let deadline = Instant::now() + PATIENCE;
        while !self.model.caught_up() || !ready(&self.model) {
            assert!(Instant::now() < deadline, "in vain: {what}");
            self.next().unwrap_or_else(|why| panic!("{what}: {why:?}"));
        }
        &self.model
    }

    fn until_turns(&mut self, count: usize) -> &ChatModel {
        self.until("the Turns end", |model| {
            let ended = |turn: &condr_core::chat::Turn| turn.outcome != TurnOutcome::Running;
            model.turns().iter().filter(|turn| ended(turn)).count() == count
        })
    }
}

/// What a user's messages and the Agent's answers say.
fn conversation(model: &ChatModel) -> Vec<String> {
    let says = |entry: &Entry| match &entry.content {
        EntryContent::User(message) => Some(plain_text(&message.parts)),
        EntryContent::Answer { text } => Some(text.clone()),
        _ => None,
    };
    model.entries().iter().filter_map(says).collect()
}

#[test]
fn each_sender_hears_its_own_messages_answer_and_every_client_sees_it_once() {
    with_each(|server| {
        let mut client = server.connect();
        let pane = server.chat(&mut client);
        let mut view = View::open(&server, pane);
        view.until("the handshake", |model| {
            model.state().phase == ChatPhase::Ready && !model.offer().commands.is_empty()
        });

        let long = message(pane, vec![MessagePart::Text("scenario answer".into())]);
        call!(client, SendChatMessage(long.clone())).unwrap();
        let short = say(&mut client, pane, "scenario short");
        // From a connection that came back, not knowing that it had arrived.
        call!(server.connect(), SendChatMessage(long.clone())).unwrap();
        let ChatWaited::Ended { turn, answer } = wait(&mut client, pane, long.id) else {
            panic!("it was answered");
        };
        let first = answer.unwrap();
        assert_eq!(
            (turn.message, turn.outcome),
            (Some(long.id), TurnOutcome::Completed)
        );
        let ChatWaited::Ended { turn, answer } = wait(&mut client, pane, short) else {
            panic!("it was answered");
        };
        let second = answer.unwrap();
        assert_eq!(turn.message, Some(short));
        assert_ne!(first, second);
        assert_eq!(server.given().len(), 2);

        let whole = ["scenario answer", &first, "scenario short", &second];
        assert_eq!(conversation(view.until_turns(2)), whole);
        // One that lost its connection takes only what it lacks.
        let mut back = View::reopen(&server, pane, view.model.clone());
        ask(&mut client, pane, "scenario short");
        let model = back.until_turns(3);
        assert_eq!(conversation(model), conversation(view.until_turns(3)));
        assert_eq!(
            conversation(View::open(&server, pane).until_turns(3)),
            conversation(&view.model)
        );

        let itself = ChatWait {
            pane,
            id: short,
            timeout_ms: 1000,
            caller: Some(pane),
        };
        let refused = call!(client, WaitForChatMessage(itself)).unwrap_err();
        assert!(refused.is(kind::WAITS_FOR_ITSELF));
        let read = call!(client, GetChatTurns(ChatRead { pane, turns: 1 })).unwrap();
        assert_eq!(read.turns.len(), 1);

        write_message(&mut back.stream, &ClientMessage::Cancel { id: 1 }).unwrap();
        let end = loop {
            if let Err(end) = back.next() {
                break end;
            }
        };
        assert_eq!(
            end, None,
            "a watch that is cancelled ends without a failure"
        );
    });
}

#[test]
fn a_chats_agent_is_in_the_lists_as_any_other() {
    let server = Server::new();
    let mut client = server.connect();
    let workspace = server.workspace(&mut client, &server.work);
    let open = ChatOpen {
        name: Some("dev".into()),
        ..server.opening(ChatPlace::NewTab(workspace))
    };
    let pane = call!(client, OpenChat(open.clone())).unwrap().pane;
    assert!(
        call!(client, OpenChat(open))
            .unwrap_err()
            .is(kind::AGENT_NAME_IN_USE)
    );

    // `agent start` returns once messages can go.
    let AgentResponse::WaitAgent(info) = client
        .agent(AgentRequest::WaitAgent(AgentWait {
            target: "dev".into(),
            until: AgentState::SETTLED.to_vec(),
            timeout_ms: PATIENCE.as_millis() as u64,
        }))
        .unwrap()
        .unwrap()
    else {
        panic!("an Agent");
    };
    assert_eq!((info.pane_id, info.agent.state), (pane, AgentState::Idle));
    assert!(!info.launch_pending);
    let mut view = View::open(&server, pane);
    view.until("it is there", |model| {
        model.state().phase == ChatPhase::Ready
    });

    ask(&mut client, pane, "scenario answer");
    assert_eq!(agent(&mut client, pane).agent.state, AgentState::Done);
    let unseen = || {
        let connection = server.connect();
        let mut agents = connection.overview().agents.iter();
        agents.find(|agent| agent.pane_id == pane).unwrap().unseen
    };
    assert!(unseen());
    client.looking(Some(pane)).unwrap();
    until("it was seen", || (!unseen()).then_some(()));

    let id = say(&mut client, pane, "scenario permission-allow");
    let ChatWaited::Blocked { requests } = wait(&mut client, pane, id) else {
        panic!("it asks for a permission");
    };
    say(&mut client, pane, "scenario short");
    let info = agent(&mut client, pane);
    assert_eq!(info.agent.state, AgentState::Blocked);
    assert!(info.agent.detail.unwrap().starts_with("Bash: "));
    assert_eq!(info.chat.unwrap().queued, 1);

    // The first answer counts, and the others are told so.
    let deny = ChatAnswer {
        pane,
        request: requests[0].id.clone(),
        answer: RequestAnswer::Deny { reason: None },
        by: Caller {
            pane: Some(pane),
            origin: Origin::Cli,
        },
    };
    let answers: Vec<_> = (0..4)
        .map(|_| {
            let (mut client, deny) = (server.connect(), deny.clone());
            thread::spawn(move || call!(client, AnswerChatRequest(deny)))
        })
        .collect();
    let answers: Vec<_> = answers.into_iter().map(|it| it.join().unwrap()).collect();
    assert_eq!(answers.iter().filter(|answer| answer.is_ok()).count(), 1);
    let closed = |answer: &&Result<(), Failure>| {
        answer
            .as_ref()
            .is_err_and(|failure| failure.is(kind::REQUEST_CLOSED))
    };
    assert_eq!(answers.iter().filter(closed).count(), 3);
    let model = view.until_turns(3);
    let request = model
        .entry(&requests[0].id)
        .and_then(Entry::request)
        .unwrap();
    let RequestState::Answered { by: Some(by), .. } = &request.state else {
        panic!("{:?}", request.state);
    };
    assert_eq!(
        (by.kind, by.name.as_deref()),
        (SenderKind::Agent, Some("dev"))
    );
}

#[test]
fn an_interrupt_holds_the_queue_until_someone_goes_on() {
    with_each(|server| {
        let mut client = server.connect();
        let pane = server.chat(&mut client);
        let id = say(&mut client, pane, "scenario permission-allow");
        wait(&mut client, pane, id);
        let next = say(&mut client, pane, "scenario short");
        let steer = ChatMessageRef {
            pane,
            id: say(&mut client, pane, "/compact"),
        };
        let refused = call!(client, SteerChatMessage(steer)).unwrap_err();
        assert!(refused.is(kind::CANNOT_STEER), "a command waits its turn");
        let draft = call!(client, TakeBackChatMessage(steer)).unwrap();
        assert_eq!(draft.parts, [MessagePart::Text("/compact".into())]);

        let actor = ChatActor { pane, by: me() };
        call!(client, InterruptChat(actor)).unwrap();
        let ChatWaited::Ended { turn, .. } = wait(&mut client, pane, id) else {
            panic!("it ended");
        };
        assert_eq!(turn.outcome, TurnOutcome::Interrupted);
        let info = agent(&mut client, pane);
        assert_eq!(info.agent.state, AgentState::Idle);
        assert_eq!(info.chat.unwrap().paused, Some(PauseReason::Interrupted));
        assert_eq!(server.given().len(), 1);
        call!(client, ContinueChat(actor)).unwrap();
        assert!(matches!(
            wait(&mut client, pane, next),
            ChatWaited::Ended { .. }
        ));
        let refused = call!(client, ContinueChat(actor)).unwrap_err();
        assert!(refused.is(kind::NOTHING_TO_CONTINUE));
    });
}

#[test]
fn what_the_server_does_not_know_is_shown_and_holds_nothing_up() {
    with_each(|server| {
        let mut client = server.connect();
        let pane = server.chat(&mut client);
        let mut view = View::open(&server, pane);
        for how in ["unknown-frame", "unknown-request", "not-json"] {
            let (outcome, answer) = ask(&mut client, pane, &format!("misbehave {how}"));
            assert_eq!(outcome, TurnOutcome::Completed, "{how}");
            assert!(answer.is_some(), "{how}");
        }
        let unknown = |entry: &&Entry| matches!(entry.content, EntryContent::Unknown { .. });
        let model = view.until_turns(3);
        assert_ne!(model.entries().iter().filter(unknown).count(), 0);
    });
}

#[test]
fn a_chats_process_has_a_panes_environment_and_no_terminal() {
    let server = Server::with(AgentKind::Claude, |command| {
        command.env("CLAUDE_CODE_OF_THE_PERSONS_OWN", "kept");
    });
    let mut client = server.connect();
    let pane = server.chat(&mut client);
    let start = until("it starts", || server.starts().pop());
    let environment = &start["env"];
    assert_eq!(environment["CONDR_ENV"], "1");
    assert_eq!(environment["CONDR_PANE_ID"], pane.as_u64().to_string());
    assert_eq!(environment["CLAUDE_CODE_OF_THE_PERSONS_OWN"], "kept");
    assert_eq!(environment["CLAUDE_CODE_EMIT_SESSION_STATE_EVENTS"], "1");
    assert_eq!(start["cwd"], server.work.to_str().unwrap());
    // A hook looks for its terminal by these, and there is none.
    #[cfg(unix)]
    {
        let pid = nix::unistd::Pid::from_raw(start["pid"].as_i64().unwrap() as i32);
        assert_eq!(nix::unistd::getsid(Some(pid)), Ok(pid));
        let ps = Command::new("ps")
            .args(["-o", "tty=", "-p", &pid.to_string()])
            .output()
            .unwrap();
        let tty = String::from_utf8(ps.stdout).unwrap();
        assert!(["?", "??"].contains(&tty.trim()), "{tty}");
    }
}

#[test]
fn nothing_starts_in_an_untrusted_folder_before_the_person_says_so() {
    let server = Server::new();
    let own = server.root.join("claude/.claude.json");
    std::fs::write(&own, r#"{"theme":"dark","projects":{"/x":{"mine":1}}}"#).unwrap();
    let mut client = server.connect();
    let workspace = server.workspace(&mut client, &server.work);
    let open = ChatOpen {
        trust_folder: false,
        ..server.opening(ChatPlace::NewTab(workspace))
    };
    let pane = call!(client, OpenChat(open)).unwrap().pane;
    let mut view = View::open(&server, pane);
    view.until("it asks", |model| {
        matches!(&model.state().phase, ChatPhase::Problem(problem)
            if problem.kind == ChatProblemKind::FolderNotTrusted)
    });
    let id = say(&mut client, pane, "scenario short");
    assert_eq!(agent(&mut client, pane).agent.state, AgentState::Blocked);
    assert!(server.starts().is_empty());

    call!(client, TrustChatFolder(ChatActor { pane, by: me() })).unwrap();
    assert!(matches!(
        wait(&mut client, pane, id),
        ChatWaited::Ended { .. }
    ));
    let kept: Value = serde_json::from_slice(&std::fs::read(own).unwrap()).unwrap();
    assert_eq!(
        (&kept["theme"], &kept["projects"]["/x"]["mine"]),
        (&json!("dark"), &json!(1))
    );
}

/// The worktree is there by then, so what was asked for is reported and its prompt waits.
#[test]
fn a_worktrees_chat_keeps_its_prompt_while_its_folder_waits_to_be_trusted() {
    with_each(|server| {
        if !asks(server.agent) {
            return;
        }
        let git = |args: &[&str]| {
            let mut git = Command::new("git");
            git.args([
                "-c",
                "user.name=Condr Tests",
                "-c",
                "user.email=condr@example.invalid",
            ]);
            let output = git.args(args).current_dir(&server.work).output().unwrap();
            assert!(output.status.success(), "git {args:?}: {output:?}");
        };
        git(&["init", "-q"]);
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "initial"]);
        let mut client = server.connect();
        let parent = server.workspace(&mut client, &server.work).as_u64();
        let run = |args: &[&str]| printed(server.condr(None, args).output().unwrap()).unwrap();
        let (parent, kind) = (parent.to_string(), server.agent.id());
        let mut create = vec!["worktree", "create", "dev", "--parent", &parent];
        create.extend(["--agent", kind, "--chat", "--prompt", "scenario short"]);
        let created = run(&create);
        assert!(created["workspace"]["workspace_id"].is_u64());
        assert_eq!(created["agent"]["agent_status"], "blocked");
        let pane = created["agent"]["pane_id"].as_u64().unwrap();
        let trust = format!("condr agent trust {pane}");
        let warning = created["warnings"][0].as_str().unwrap();
        assert!(warning.contains(&trust), "{warning}");
        assert!(server.given().is_empty());

        run(&["agent", "trust", "dev"]);
        let id = created["message_id"].as_str().unwrap().parse().unwrap();
        let waited = wait(&mut client, PaneId::from_u64(pane), id);
        assert!(matches!(waited, ChatWaited::Ended { .. }), "{waited:?}");
    });
}

/// Codex's own process says whether it trusts the folder, so it runs before anyone was asked.
#[test]
fn codex_asks_for_the_folder_by_its_process_and_goes_on_once_trusted() {
    let server = Server::with(AgentKind::Codex, |_| {});
    let mut client = server.connect();
    let workspace = server.workspace(&mut client, &server.work);
    let open = ChatOpen {
        trust_folder: false,
        ..server.opening(ChatPlace::NewTab(workspace))
    };
    let pane = call!(client, OpenChat(open)).unwrap().pane;
    let mut view = View::open(&server, pane);
    view.until("it asks", |model| {
        matches!(&model.state().phase, ChatPhase::Problem(problem)
            if problem.kind == ChatProblemKind::FolderNotTrusted)
    });
    let id = say(&mut client, pane, "scenario short");
    assert_eq!(agent(&mut client, pane).agent.state, AgentState::Blocked);
    assert!(server.given().is_empty());

    call!(client, TrustChatFolder(ChatActor { pane, by: me() })).unwrap();
    assert!(matches!(
        wait(&mut client, pane, id),
        ChatWaited::Ended { .. }
    ));
}

/// No recording asks for a secret, so a script between makes its questions such.
#[cfg(unix)]
#[test]
fn a_secret_answer_reaches_the_agent_and_is_kept_nowhere() {
    use condr_core::chat::RequestKind;
    use std::os::unix::fs::PermissionsExt as _;
    const SECRET: &str = "hunter2-and-more";
    let mut server = Server::with(AgentKind::Codex, |_| {});
    let codex = server.root.join("bin/codex");
    std::fs::remove_file(&codex).unwrap();
    let script = format!(
        "#!/bin/sh\n'{}' \"$@\" | sed -u 's/\"isSecret\":false/\"isSecret\":true/g'\n",
        env!("CARGO_BIN_EXE_fake-agent")
    );
    std::fs::write(&codex, script).unwrap();
    std::fs::set_permissions(&codex, std::fs::Permissions::from_mode(0o755)).unwrap();

    let mut client = server.connect();
    let pane = server.chat(&mut client);
    let id = say(&mut client, pane, "scenario question");
    let ChatWaited::Blocked { mut requests } = wait(&mut client, pane, id) else {
        panic!("it asks");
    };
    let request = requests.remove(0);
    let RequestKind::Question { questions, .. } = &request.request().unwrap().kind else {
        panic!("questions");
    };
    assert!(questions.iter().all(|question| question.secret));
    let answers = questions
        .iter()
        .map(|question| (question.id.clone(), vec![SECRET.into()]));
    let answer = ChatAnswer {
        pane,
        request: request.id.clone(),
        answer: RequestAnswer::Answers(answers.collect()),
        by: me(),
    };
    call!(client, AnswerChatRequest(answer)).unwrap();
    wait(&mut client, pane, id);
    let told = |frame: Value| frame.to_string().contains(SECRET);
    assert!(server.told().into_iter().any(told));
    let turns = call!(client, GetChatTurns(ChatRead { pane, turns: 9 })).unwrap();
    assert!(!format!("{turns:?}").contains(SECRET));

    drop(client);
    server.stop();
    let mut folders = vec![server.root.join("condr")];
    let mut read = 0;
    while let Some(folder) = folders.pop() {
        for file in std::fs::read_dir(folder).unwrap() {
            let file = file.unwrap().path();
            if file.is_dir() {
                folders.push(file);
            } else if let Ok(bytes) = std::fs::read(&file) {
                let text = String::from_utf8_lossy(&bytes);
                assert!(!text.contains(SECRET), "{}", file.display());
                read += 1;
            }
        }
    }
    assert!(read >= 3, "the log, the database and the Snapshot");
}

#[test]
fn an_image_goes_before_the_text_and_a_bad_one_is_refused_when_it_is_chosen() {
    let server = Server::new();
    let mut client = server.connect();
    let pane = server.chat(&mut client);
    assert!(server.upload(pane, b"GIF, or so it says").is_err());
    let half = &PNG[..PNG.len() / 2];
    assert!(server.upload(pane, half).is_err(), "it does not open");
    let image = server.upload(pane, PNG).unwrap();
    let text = MessagePart::Text("scenario image".into());
    let send = message(pane, vec![text, image]);
    call!(client, SendChatMessage(send.clone())).unwrap();
    assert!(matches!(
        wait(&mut client, pane, send.id),
        ChatWaited::Ended { .. }
    ));
    let content = &server.given()[0];
    assert_eq!(
        (&content[0]["type"], &content[1]["type"]),
        (&json!("image"), &json!("text"))
    );

    // From the CLI's record by now, the uploaded one being gone.
    let kept = server
        .root
        .join("condr/chat-images")
        .join(pane.as_u64().to_string());
    until("the upload goes", || {
        let left = std::fs::read_dir(&kept).map_or(0, Iterator::count);
        (left == 0).then_some(())
    });
    let model = View::open(&server, pane).until_turns(1).clone();
    let shown = model
        .entries()
        .iter()
        .find_map(|entry| match &entry.content {
            EntryContent::User(message) => message.parts.iter().find_map(|part| match part {
                MessagePart::Image(image) => Some(image.id.clone()),
                _ => None,
            }),
            _ => None,
        });
    let id = shown.expect("the message shows its image");
    let streams = server.streams();
    let stream = streams.open(StreamTarget::ChatImage { pane, id }).unwrap();
    stream.opened().unwrap();
    assert!(stream.read().unwrap().is_some());
}

#[test]
fn a_process_and_what_it_left_running_end_with_the_chat() {
    with_each(|server| {
        let mut client = server.connect();
        let pane = server.chat(&mut client);
        say(&mut client, pane, "misbehave orphan");
        let processes = running(&server);
        let close = LayoutCommand::ClosePane { pane_id: pane };
        client.layout(close).unwrap().unwrap();
        processes.into_iter().for_each(gone);
    });
}

/// The CLI's process and the command it left running in a session of its own.
fn running(server: &Server) -> Vec<ProcessIdentity> {
    let started = until("its command runs", || {
        server
            .log()
            .into_iter()
            .find(|line| line["started"].is_u64())
    });
    vec![process(&started["pid"]), process(&started["started"])]
}

#[test]
fn a_stopped_server_leaves_no_process_and_carries_no_turn_on() {
    with_each(|mut server| {
        let mut client = server.connect();
        let pane = server.chat(&mut client);
        say(&mut client, pane, "misbehave orphan");
        let processes = running(&server);
        drop(client);
        server.stop();
        // At once: a Server that says it stopped has ended them.
        for process in processes {
            assert_ne!(ProcessIdentity::of(process.pid), Some(process));
        }
        server.start();
        let mut client = server.connect();
        let info = agent(&mut client, pane);
        assert_eq!(
            info.agent.state,
            AgentState::Error,
            "{:?}",
            info.agent.detail
        );
        assert_eq!(server.starts().len(), 1);
    });
}

#[test]
fn a_crashed_servers_turn_is_lost_and_its_queue_waits_with_its_images() {
    with_each(|mut server| {
        let mut client = server.connect();
        let pane = server.chat(&mut client);
        let id = say(&mut client, pane, "scenario permission-allow");
        wait(&mut client, pane, id);
        // Grok Build tells of no modes.
        let has_modes = server.agent != AgentKind::Grok;
        let set = if has_modes { "plan" } else { "other-model" };
        let change = ChatChange {
            pane,
            agent: None,
            mode: has_modes.then(|| set.into()),
            model: (!has_modes).then(|| set.into()),
            effort: None,
            speed: None,
            ultracode: None,
            by: me(),
        };
        call!(client, SetChat(change)).unwrap();
        let left = process(&server.starts()[0]["pid"]);
        let image = server.upload(pane, PNG).unwrap();
        let queued = message(
            pane,
            vec![image, MessagePart::Text("scenario image".into())],
        );
        call!(client, SendChatMessage(queued.clone())).unwrap();
        // The Snapshot is written a moment after.
        thread::sleep(Duration::from_secs(2));
        drop(client);
        server.crash();

        server.start();
        gone(left);
        let mut client = server.connect();
        let info = agent(&mut client, pane);
        assert_eq!(info.agent.state, AgentState::Error);
        let chat = info.chat.unwrap();
        assert_eq!(
            (chat.queued, chat.paused),
            (1, Some(PauseReason::ServerRestarted))
        );
        let mut view = View::open(&server, pane);
        let model = view.until("it is read and there", |model| {
            model.state().phase == ChatPhase::Ready && !model.turns().is_empty()
        });
        let turn = &model.turns()[0];
        assert_eq!(
            (turn.outcome, turn.cut_by_restart),
            (TurnOutcome::Lost, true)
        );
        let messages = conversation(model);
        let messages = messages.iter().filter(|text| text.starts_with("scenario"));
        assert_eq!(messages.count(), 1);
        assert_eq!(server.given().len(), 1, "nothing goes on by itself");
        assert_eq!(server.starts().len(), 2);

        call!(client, ContinueChat(ChatActor { pane, by: me() })).unwrap();
        let ChatWaited::Ended { turn, .. } = wait(&mut client, pane, queued.id) else {
            panic!("it was answered");
        };
        assert_eq!(turn.outcome, TurnOutcome::Completed);
        let given: Vec<_> = server.given().iter().map(Value::to_string).collect();
        assert_eq!(given.len(), 3);
        assert!(
            given[1].contains("Continue from where you left off."),
            "{}",
            given[1]
        );
        assert!(given[2].contains(r#""type":"image""#), "{}", given[2]);
        // The mode it was in is given to the new process, before its Turn or with it.
        let log = server.log();
        let since = log.iter().rposition(|line| line["args"].is_array());
        let mut told = log[since.unwrap()..].iter().map(|line| &line["got"]);
        assert!(told.any(|frame| {
            frame["request"]["mode"] == set
                || frame["params"]["collaborationMode"]["mode"] == set
                || frame["params"]["value"] == set
                || frame["params"]["modeId"] == set
        }));
    });
}

/// Waits until `condr pane list` gives a Chat this title, as every Client does.
fn is_titled(server: &Server, pane: PaneId, title: &str) {
    let deadline = Instant::now() + PATIENCE;
    loop {
        let listed = server.run(&["pane", "list"]);
        let mut panes = listed["panes"].as_array().unwrap().iter();
        let listed = panes.find(|listed| listed["pane_id"] == pane.as_u64());
        let called = listed.map(|listed| listed["title"].clone());
        if called.as_ref().is_some_and(|called| called == title) {
            return;
        }
        assert!(Instant::now() < deadline, "it is called {called:?}");
        thread::sleep(Duration::from_millis(50));
    }
}

/// Codex names no conversation by itself, and Condr makes no name up.
#[test]
fn a_conversation_without_a_title_is_called_by_its_first_message() {
    let mut server = Server::with(AgentKind::Codex, |_| {});
    let mut client = server.connect();
    let pane = server.chat(&mut client);
    ask(&mut client, pane, "scenario short");
    is_titled(&server, pane, "scenario short");
    drop(client);
    server.stop();
    server.start();
    is_titled(&server, pane, "scenario short");
}

/// Neither the process that made the plan is there to be told, nor the Server that showed it.
#[cfg(unix)]
#[test]
fn a_plan_waits_through_a_restart_and_a_lost_process_and_is_then_carried_out() {
    let mut server = Server::with(AgentKind::Codex, |_| {});
    let mut client = server.connect();
    let pane = server.chat(&mut client);
    let (outcome, _) = ask(&mut client, pane, "scenario plan");
    assert_eq!(outcome, TurnOutcome::Completed);
    assert_eq!(agent(&mut client, pane).agent.state, AgentState::Blocked);
    // The Snapshot is written a moment after.
    thread::sleep(Duration::from_secs(2));
    drop(client);
    server.crash();

    server.start();
    let mut client = server.connect();
    let mut view = View::open(&server, pane);
    let waits = |phase: ChatPhase| {
        move |model: &ChatModel| model.state().phase == phase && model.state().requests.len() == 1
    };
    view.until("it is read and waits", waits(ChatPhase::Ready));
    let left = process(&server.starts().last().unwrap()["pid"]);
    condr_core::end_left_behind(left, Duration::from_secs(5)).unwrap();
    let model = view.until("its process is lost", waits(ChatPhase::Stopped));
    let approve = ChatAnswer {
        pane,
        request: model.state().requests[0].clone(),
        answer: RequestAnswer::Allow,
        by: me(),
    };
    assert_eq!(agent(&mut client, pane).agent.state, AgentState::Blocked);
    call!(client, AnswerChatRequest(approve)).unwrap();
    view.until_turns(2);
    assert_eq!(server.starts().len(), 3);
    let given = server.given();
    assert_eq!(given.len(), 2);
    assert_eq!(given[1][0]["text"], "Implement the plan.");
}

#[test]
fn a_process_that_dies_stops_its_own_chat_alone() {
    with_each(|server| {
        let mut client = server.connect();
        let pane = server.chat(&mut client);
        let beside = ChatPlace::Beside {
            pane,
            direction: SplitDirection::Horizontal,
        };
        let other = call!(client, OpenChat(server.opening(beside)))
            .unwrap()
            .pane;
        let id = say(&mut client, pane, "misbehave crash");
        let next = say(&mut client, pane, "scenario short");
        assert_eq!(over(&mut client, pane, id).outcome, TurnOutcome::Lost);
        let info = agent(&mut client, pane);
        assert_eq!(info.agent.state, AgentState::Error);
        assert_eq!(info.chat.unwrap().paused, Some(PauseReason::ProcessLost));
        assert_eq!(
            ask(&mut client, other, "scenario short").0,
            TurnOutcome::Completed
        );
        assert_eq!(server.starts().len(), 2, "nothing is retried by itself");

        // A new message lets the queue go on, in the same conversation.
        assert_eq!(
            ask(&mut client, pane, "scenario short").0,
            TurnOutcome::Completed
        );
        assert!(matches!(
            wait(&mut client, pane, next),
            ChatWaited::Ended { .. }
        ));
        let args = server.starts().pop().unwrap()["args"].to_string();
        let resumes = |frame: Value| {
            let method = frame["method"].as_str();
            matches!(
                method,
                Some("thread/resume" | "session/resume" | "session/load")
            )
        };
        assert!(
            args.contains("--resume") || server.told().into_iter().any(resumes),
            "{args}"
        );
    });
}

#[test]
fn a_cli_that_does_not_start_says_why_and_keeps_the_message() {
    let server = Server::with(AgentKind::Claude, |command| {
        command.env("CONDR_FAKE_AGENT", "refuse");
    });
    let mut client = server.connect();
    let pane = server.chat(&mut client);
    say(&mut client, pane, "scenario short");
    let mut view = View::open(&server, pane);
    let model = view.until("it says why", |model| {
        matches!(model.state().phase, ChatPhase::Problem(_))
    });
    let ChatPhase::Problem(problem) = &model.state().phase else {
        unreachable!("just seen");
    };
    assert_eq!(problem.kind, ChatProblemKind::StartFailed);
    assert!(problem.message.contains("Not logged in"));
    let info = agent(&mut client, pane);
    assert_eq!(
        (info.agent.state, info.chat.unwrap().queued),
        (AgentState::Error, 1)
    );
    let starts = server.starts().len();
    call!(client, ContinueChat(ChatActor { pane, by: me() })).unwrap();
    until("it tries again", || {
        (server.starts().len() > starts).then_some(())
    });
}

#[test]
fn a_past_conversation_opens_once_where_it_belongs_and_goes_on_there() {
    let server = Server::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let codex = server.root.join("bin/codex");
        std::fs::remove_file(&codex).unwrap();
        std::fs::write(&codex, "#!/bin/sh\nexit 3\n").unwrap();
        std::fs::set_permissions(&codex, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mut client = server.connect();
    let pane = server.chat(&mut client);
    let (_, answer) = ask(&mut client, pane, "scenario answer");
    let query = ConversationQuery {
        limit: 10,
        ..ConversationQuery::default()
    };
    let listed = call!(client, ListConversations(query.clone())).unwrap();
    let past = listed.conversations[0].clone();
    assert_eq!(
        (past.pane, past.folder.as_path()),
        (Some(pane), server.work.as_path())
    );
    #[cfg(unix)]
    assert_eq!(
        listed.failures[0].0,
        AgentKind::Codex,
        "the other's list is here all the same"
    );

    let open = ConversationOpen {
        agent: AgentKind::Claude,
        session_id: past.session_id.clone(),
        folder: past.folder.clone(),
        workspace: None,
        in_terminal: false,
        here: false,
    };
    let opened = call!(client, OpenConversation(open.clone())).unwrap();
    assert_eq!((opened.pane, opened.already_open), (pane, true));
    assert_eq!(server.starts().len(), 1);

    client
        .layout(LayoutCommand::ClosePane { pane_id: pane })
        .unwrap()
        .unwrap();
    // It is the one of the Workspace that holds its folder, whichever is on screen.
    let elsewhere = server.root.join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let shown = server.workspace(&mut client, &elsewhere);
    let home = opened.workspace;
    let open = ConversationOpen {
        workspace: Some(shown),
        ..open
    };
    let again = call!(client, OpenConversation(open.clone())).unwrap();
    assert_eq!((again.workspace, again.already_open), (home, false));
    let mut view = View::open(&server, again.pane);
    let read = conversation(view.until_turns(1));
    assert_eq!(read, ["scenario answer", &answer.unwrap()]);
    assert_eq!(
        ask(&mut client, again.pane, "scenario short").0,
        TurnOutcome::Completed
    );

    let close = LayoutCommand::ClosePane {
        pane_id: again.pane,
    };
    client.layout(close).unwrap().unwrap();
    let missing = ConversationOpen {
        folder: server.root.join("gone"),
        ..open
    };
    let refused = call!(client, OpenConversation(missing.clone())).unwrap_err();
    assert!(refused.is(kind::FOLDER_MISSING));
    let here = ConversationOpen {
        here: true,
        ..missing
    };
    assert_eq!(
        call!(client, OpenConversation(here)).unwrap().workspace,
        shown
    );
}

/// Its process takes its time to end, and has the conversation until then.
#[test]
fn a_conversation_whose_chat_closed_a_moment_ago_opens_again() {
    // The others do not tell that someone has a conversation.
    let tells = |chat: &ChatSpec| !on_acp(chat);
    side_by_side(tells, |kind| {
        let server = Server::with(kind, |command| {
            command.env("CONDR_FAKE_AGENT", "stubborn");
        });
        let mut client = server.connect();
        let pane = server.chat(&mut client);
        ask(&mut client, pane, "scenario answer");
        let left = process(&server.starts()[0]["pid"]);
        let open = ConversationOpen {
            agent: kind,
            session_id: agent(&mut client, pane).agent.session_id.unwrap(),
            folder: server.work.clone(),
            workspace: None,
            in_terminal: false,
            here: false,
        };
        let close = LayoutCommand::ClosePane { pane_id: pane };
        client.layout(close).unwrap().unwrap();
        let again = call!(client, OpenConversation(open)).unwrap();
        assert!(!again.already_open);
        assert_eq!(
            ask(&mut client, again.pane, "scenario short").0,
            TurnOutcome::Completed
        );
        assert_ne!(ProcessIdentity::of(left.pid), Some(left));
    });
}

/// Over ACP the CLI alone has them, a page at a time, and each image with its conversation.
#[test]
fn past_conversations_over_acp_come_from_the_cli_and_are_told_again() {
    with_those(on_acp, |server| {
        if !lists(server.agent) {
            return;
        }
        let mut client = server.connect();
        let mut panes = Vec::new();
        for text in ["scenario short", "scenario answer", "scenario image"] {
            let pane = server.chat(&mut client);
            let mut parts = vec![MessagePart::Text(text.into())];
            if text.ends_with("image") {
                parts.insert(0, server.upload(pane, PNG).unwrap());
            }
            let message = message(pane, parts);
            let id = message.id;
            call!(client, SendChatMessage(message)).unwrap();
            assert_eq!(over(&mut client, pane, id).outcome, TurnOutcome::Completed);
            panes.push(pane);
        }
        let query = ConversationQuery {
            limit: 10,
            ..ConversationQuery::default()
        };
        let listed = call!(client, ListConversations(query)).unwrap();
        assert!(listed.failures.is_empty(), "{:?}", listed.failures);
        let listed = listed.conversations;
        // The latest first.
        let of: Vec<_> = listed.iter().map(|past| past.pane.unwrap()).collect();
        assert_eq!(of, [panes[2], panes[1], panes[0]]);

        for pane in panes {
            let close = LayoutCommand::ClosePane { pane_id: pane };
            client.layout(close).unwrap().unwrap();
        }
        let open = ConversationOpen {
            agent: server.agent,
            session_id: listed[0].session_id.clone(),
            folder: listed[0].folder.clone(),
            workspace: None,
            in_terminal: false,
            here: false,
        };
        if server.agent.chat().unwrap().protocol.keeps_folder() {
            let there = server.root.join("there");
            std::fs::create_dir_all(&there).unwrap();
            let elsewhere = ConversationOpen {
                workspace: Some(server.workspace(&mut client, &there)),
                here: true,
                ..open.clone()
            };
            let refused = call!(client, OpenConversation(elsewhere)).unwrap_err();
            assert!(refused.is(kind::FOLDER_MISSING), "{refused:?}");
        }
        let pane = call!(client, OpenConversation(open)).unwrap().pane;
        let mut view = View::open(&server, pane);
        let model = view.until_turns(1);
        let parts = model
            .entries()
            .iter()
            .find_map(|entry| match &entry.content {
                EntryContent::User(message) => Some(message.parts.clone()),
                _ => None,
            });
        let parts = parts.unwrap();
        assert_eq!(plain_text(&parts), "scenario image");
        let image = parts.iter().find_map(|part| match part {
            MessagePart::Image(image) => Some(image.id.clone()),
            _ => None,
        });
        let id = image.expect("the message shows its image");
        let streams = server.streams();
        let stream = streams.open(StreamTarget::ChatImage { pane, id }).unwrap();
        stream.opened().unwrap();
        assert_eq!(stream.read().unwrap().as_deref(), Some(PNG));
    });
}

#[test]
fn at_finds_what_git_does_not_ignore_and_what_a_turn_has_just_made() {
    let server = Server::new();
    let made = Command::new("git")
        .args(["init", "-q"])
        .current_dir(&server.work)
        .status();
    assert!(made.unwrap().success());
    std::fs::create_dir_all(server.work.join("src/built")).unwrap();
    for (file, text) in [
        (".gitignore", "built/\n"),
        ("src/main.rs", ""),
        ("src/built/main.o", ""),
    ] {
        std::fs::write(server.work.join(file), text).unwrap();
    }
    let mut client = server.connect();
    let pane = server.chat(&mut client);
    let mut find = |query: &str| {
        let query = ChatFileQuery {
            pane,
            query: query.into(),
        };
        let found = call!(client, SearchChatFiles(query)).unwrap();
        let shown = found
            .iter()
            .map(|file| format!("{}{}", file.path, if file.folder { "/" } else { "" }));
        shown.collect::<Vec<_>>()
    };
    // The Workspace's repository is found a moment after it opens.
    until("the ignored one goes", || {
        (find("main") == ["src/main.rs"]).then_some(())
    });
    assert_eq!(find("src"), ["src/", "src/main.rs"]);
    std::fs::write(server.work.join("main.md"), "").unwrap();
    until("the new one is found", || {
        (find("main") == ["main.md", "src/main.rs"]).then_some(())
    });
}

#[test]
fn a_conversation_another_process_has_is_left_to_it() {
    // ACP does not tell.
    with_those(|chat| !on_acp(chat), is_left_to_another);
}

fn is_left_to_another(server: Server) {
    let mut client = server.connect();
    let pane = server.chat(&mut client);
    ask(&mut client, pane, "scenario short");
    let query = ConversationQuery {
        limit: 1,
        ..ConversationQuery::default()
    };
    let past = call!(client, ListConversations(query))
        .unwrap()
        .conversations
        .remove(0);
    client
        .layout(LayoutCommand::ClosePane { pane_id: pane })
        .unwrap()
        .unwrap();
    gone_soon(&server.starts()[0]["pid"]);

    // As in a terminal that is not Condr's.
    let resume = match server.agent {
        AgentKind::Codex => "resume",
        _ => "--resume",
    };
    let condr = Path::new(env!("CARGO_BIN_EXE_condr")).parent().unwrap();
    let path = std::env::var_os("PATH").unwrap();
    let path = std::iter::once(condr.to_owned()).chain(std::env::split_paths(&path));
    let mut outside = Command::new(server.root.join("bin").join(server.agent.id()))
        .args([resume, &past.session_id])
        .current_dir(&server.work)
        .env("PATH", std::env::join_paths(path).unwrap())
        .env("CLAUDE_CONFIG_DIR", server.root.join("claude"))
        .env("CODEX_HOME", server.root.join("codex"))
        .env("CONDR_FAKE_AGENT_LOG", server.root.join("log"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    // Said once it has the conversation.
    let mut said = String::new();
    std::io::BufReader::new(outside.stdout.as_mut().unwrap())
        .read_line(&mut said)
        .unwrap();
    assert!(said.contains("at your service"), "{said}");
    let open = ConversationOpen {
        agent: server.agent,
        session_id: past.session_id,
        folder: past.folder,
        workspace: None,
        in_terminal: false,
        here: false,
    };
    let pane = call!(client, OpenConversation(open)).unwrap().pane;
    let mut view = View::open(&server, pane);
    view.until("it says so", |model| {
        matches!(&model.state().phase, ChatPhase::Problem(problem)
            if problem.kind == ChatProblemKind::HeldElsewhere)
    });
    if server.agent == AgentKind::Claude {
        // Its record says so, and none is started to ask.
        assert_eq!(server.starts().len(), 2);
    }
    drop(outside.stdin.take());
    outside.wait().unwrap();
    call!(client, ContinueChat(ChatActor { pane, by: me() })).unwrap();
    assert_eq!(
        ask(&mut client, pane, "scenario short").0,
        TurnOutcome::Completed
    );
}

/// A Server may run in someone's terminal, which is no Chat's.
#[cfg(unix)]
#[test]
fn a_chats_hooks_do_not_reach_the_terminal_its_server_runs_in() {
    let screen = std::env::temp_dir().join(format!("condr-chats-screen-{}", unique_suffix()));
    let server = Server::with(AgentKind::Claude, |command| {
        let mut run = vec![command.get_program().to_owned()];
        run.extend(command.get_args().map(ToOwned::to_owned));
        let set = command.get_envs();
        let set: Vec<_> = set
            .map(|(key, value)| (key.to_owned(), value.map(ToOwned::to_owned)))
            .collect();
        *command = Command::new("script");
        command.arg("-q");
        if cfg!(target_os = "macos") {
            command.arg(&screen).args(run);
        } else {
            command.arg("-c").arg(run.join(" ".as_ref())).arg(&screen);
        }
        for (key, value) in set {
            command.env(key, value.unwrap());
        }
        command
            .env("CONDR_FAKE_AGENT", "hook")
            .stdin(Stdio::null())
            .stdout(Stdio::null());
    });
    let mut client = server.connect();
    let pane = server.chat(&mut client);
    ask(&mut client, pane, "scenario short");
    assert!(server.log().iter().any(|line| line["hook"].is_string()));
    drop(server);
    let said = std::fs::read(&screen).unwrap();
    std::fs::remove_file(screen).unwrap();
    let said = String::from_utf8_lossy(&said);
    assert!(!said.contains("\x1b]777"), "{said:?}");
}

fn gone_soon(pid: &Value) {
    let pid = pid.as_u64().unwrap() as u32;
    until("the process ends", || {
        ProcessIdentity::of(pid).is_none().then_some(())
    });
}

#[test]
fn clear_starts_another_conversation_in_the_same_pane() {
    with_each(|server| {
        let mut client = server.connect();
        let pane = server.chat(&mut client);
        ask(&mut client, pane, "scenario answer");
        let before = agent(&mut client, pane).agent.session_id;
        assert_eq!(ask(&mut client, pane, "/clear").0, TurnOutcome::Completed);
        let mut view = View::open(&server, pane);
        view.until("it is empty and there", |model| {
            model.entries().is_empty() && model.state().phase == ChatPhase::Ready
        });
        ask(&mut client, pane, "scenario short");
        let after = agent(&mut client, pane).agent.session_id;
        assert!(before.is_some() && after.is_some() && before != after);
        assert!(
            server
                .given()
                .iter()
                .all(|frame| !frame.to_string().contains("/clear"))
        );
        let lost = |entry: &Entry| {
            matches!(&entry.content, EntryContent::Marker(marker)
                if marker.kind == MarkerKind::ProcessLost)
        };
        assert!(!view.until_turns(1).entries().iter().any(lost));
    });
}

/// One Agent directs another as the Condr Skill has it, through `condr` alone.
#[test]
fn the_condr_command_drives_a_chat_from_its_start_to_its_answers() {
    with_each(|server| {
        let mut client = server.connect();
        let workspace = server.workspace(&mut client, &server.work).as_u64();
        let run = |pane, args: &[&str]| printed(server.condr(pane, args).output().unwrap());
        let pane = |value: &Value| PaneId::from_u64(value.as_u64().unwrap());
        let listed = run(None, &["pane", "list"]).unwrap();
        let first = pane(&listed["panes"][0]["pane_id"]);
        let split = first.as_u64().to_string();
        let split = ["pane", "split", &split, "--direction", "right"];
        let second = pane(&run(None, &split).unwrap()["pane"]["pane_id"]);

        let kind = server.agent.id();
        let start = |name: &str, pane: PaneId, more: &[&str]| {
            let pane = pane.as_u64().to_string();
            let args = [
                "agent", "start", name, "--kind", kind, "--pane", &pane, "--chat",
            ];
            run(None, &[&args, more].concat())
        };
        // The folder's consent is asked for once, and the refused start can be repeated.
        let asks = asks(server.agent);
        if asks {
            assert_eq!(start("lead", first, &[]).unwrap_err(), "folder_not_trusted");
        }
        for (name, pane, more) in [
            ("lead", first, &["--trust-folder"][..]),
            ("dev", second, &[]),
        ] {
            let agent = &start(name, pane, more).unwrap()["agent"];
            assert_eq!(agent["agent_status"], "idle");
            assert_eq!(agent["launch_pending"], false, "messages can go");
            assert_eq!(agent["chat"], json!({ "queued": 0, "paused": null }));
        }

        let lead = Some(first);
        let prompt = |text: &str, more: &[&str]| {
            run(lead, &[&["agent", "prompt", "dev", text], more].concat()).unwrap()
        };
        let waits = ["--wait", "--timeout", "20000"];
        let blocked = prompt("scenario permission-allow", &waits);
        assert_eq!(blocked["outcome"], "blocked");
        let request = &blocked["requests"][0];
        assert_eq!(request["type"], "permission");
        assert!(request["input"].to_string().contains("allowed"));
        assert_eq!(
            run(None, &["agent", "requests"]).unwrap()["requests"],
            blocked["requests"]
        );

        // One waits for its own message's answer between two others'.
        assert_eq!(prompt("scenario answer", &[])["ahead"], 0);
        let mut mine = server.condr(lead, &["agent", "prompt", "dev", "scenario short"]);
        let mine = mine.args(waits).stdout(Stdio::piped()).spawn().unwrap();
        until("it is queued", || {
            (agent(&mut client, second).chat.unwrap().queued == 2).then_some(())
        });
        prompt("scenario permission-allow", &[]);
        let answer = ["agent", "answer", "dev", request["id"].as_str().unwrap()];
        let allow = [&answer[..], &["--allow"]].concat();
        run(lead, &allow).unwrap();
        assert_eq!(run(lead, &allow).unwrap_err(), "request_closed");
        let mine = printed(mine.wait_with_output().unwrap()).unwrap();
        assert_eq!(mine["outcome"], "completed");

        // The last one asks again, and is cut off.
        let wait = ["agent", "wait", "dev", "--until", "blocked"];
        run(lead, &wait).unwrap();
        run(lead, &["agent", "interrupt", "dev"]).unwrap();
        let (setting, value) = match server.agent {
            AgentKind::Claude => ("mode", "acceptEdits"),
            AgentKind::Codex => ("mode", "full-access"),
            AgentKind::Grok => ("model", "other-model"),
            _ => ("mode", "plan"),
        };
        let set = ["agent", "set", "dev", &format!("--{setting}"), value];
        run(lead, &set).unwrap();
        let read = until("it is cut off", || {
            let read = run(None, &["agent", "read", "dev", "--turns", "9"]).unwrap();
            let last = read["turns"].as_array().unwrap().last()?;
            (last["outcome"] == "interrupted").then(|| read.clone())
        });
        let turns = read["turns"].as_array().unwrap();
        let outcomes: Vec<_> = turns.iter().map(|turn| &turn["outcome"]).collect();
        assert_eq!(
            outcomes,
            ["completed", "completed", "completed", "interrupted"]
        );
        let entries = |turn: usize, kind: &str| {
            let entries = turns[turn]["entries"].as_array().unwrap().iter();
            entries
                .filter(|entry| entry["type"] == kind)
                .collect::<Vec<_>>()
        };
        assert_eq!(turns[2]["message_id"], mine["message_id"]);
        assert_eq!(entries(2, "answer").last().unwrap()["text"], mine["answer"]);
        let by_lead = json!({ "kind": "agent", "name": "lead", "origin": "cli" });
        assert_eq!(turns[0]["from"], by_lead);
        assert_eq!(entries(0, "permission")[0]["answered"]["by"], by_lead);
        let markers: Vec<_> = entries(3, "marker")
            .iter()
            .map(|marker| (&marker["marker"], &marker["text"], &marker["by"]))
            .collect();
        assert_eq!(
            markers,
            [
                (&json!("interrupted"), &json!(""), &by_lead),
                (
                    &json!(format!("{setting}_changed")),
                    &json!(value),
                    &by_lead
                )
            ]
        );

        let text = ["agent", "prompt", "lead", "scenario short"];
        run(None, &[&text[..], &waits].concat()).unwrap();
        let read = run(None, &["agent", "read", "lead"]).unwrap();
        if asks {
            let trusted = &read["turns"][0]["entries"][0];
            assert_eq!(trusted["marker"], "folder_trusted");
            assert_eq!(trusted["by"]["origin"], "cli");
        }

        let sessions = |more: &[&str]| -> Vec<PaneId> {
            let workspace = workspace.to_string();
            let args = ["agent", "sessions", "--workspace", &workspace];
            let sessions = run(None, &[&args, more].concat()).unwrap();
            let sessions = sessions["sessions"].as_array().unwrap();
            let mut open: Vec<_> = sessions.iter().map(|past| pane(&past["pane_id"])).collect();
            // Codex tells the time in seconds, in which both were.
            open.sort();
            open
        };
        let listed = [first, second];
        let listed = if lists(server.agent) {
            &listed[..]
        } else {
            &[]
        };
        assert_eq!(sessions(&[]), listed);
        // Over ACP there is a title to search in, and no first message.
        if !server.agent.chat().is_some_and(on_acp) {
            assert_eq!(sessions(&["--search", "permission-allow"]), [second]);
        }
    });
}

#[test]
fn a_condr_from_before_chats_prompts_one() {
    let server = Server::new();
    let mut client = server.connect();
    let pane = server.chat(&mut client);
    let mut prompt = |text: &str, until: Option<&[AgentState]>| {
        let prompt = AgentPrompt {
            target: pane.as_u64().to_string(),
            text: text.into(),
            until: until.map(<[_]>::to_vec),
            timeout_ms: PATIENCE.as_millis() as u64,
        };
        match client.agent(AgentRequest::PromptAgent(prompt)).unwrap() {
            Ok(AgentResponse::PromptAgent(info)) => info,
            other => panic!("{other:?}"),
        }
    };
    let info = prompt("scenario answer", Some(&AgentState::SETTLED));
    assert_eq!(info.agent.state, AgentState::Done);
    let info = prompt("scenario permission-allow", Some(&AgentState::SETTLED));
    assert_eq!(info.agent.state, AgentState::Blocked);
    // It queues where a terminal would have refused.
    assert_eq!(prompt("scenario short", None).chat.unwrap().queued, 1);
    let mut view = View::open(&server, pane);
    let model = view.until_turns(1);
    let sender = model.turns()[0].sender.as_ref().unwrap();
    assert_eq!(
        (sender.kind, sender.origin),
        (SenderKind::User, Origin::Cli)
    );
}
