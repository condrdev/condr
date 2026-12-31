//! One conversation from a terminal to a Chat and back, in one Pane.

use super::*;

/// Runs `test` with a Server for each Agent that is handed over.
fn with_each(test: impl Fn(Server) + Sync) {
    with_those(|chat| chat.hands_over, test);
}

/// A handover as its Client hears of it, on a connection of its own.
struct HandingOver {
    stream: EndpointStream,
    request: Request,
}

impl HandingOver {
    fn begin(server: &Server, pane: PaneId, to_chat: bool, end_others: bool) -> Self {
        let handover = Handover {
            pane,
            to_chat,
            end_others,
        };
        let request: Request = ChatRequest::HandOver(handover).into();
        let stream = watch(server, &request);
        Self { stream, request }
    }

    /// The next step, and whether another follows; `Err` without a reason once it was
    /// cancelled.
    fn next(&mut self) -> Result<(HandoverProgress, bool), Option<Failure>> {
        loop {
            let ServerMessage::Reply(reply) = read_message(&mut self.stream).unwrap() else {
                continue;
            };
            let more = reply.more;
            // A cancelled watch ends with no update.
            if !more && reply.outcome == Ok(Default::default()) {
                return Err(None);
            }
            let answer = self.request.clone().answer(reply.id, reply.outcome);
            let Answer::HandOver { outcome, .. } = answer else {
                panic!("a step");
            };
            return outcome.map(|step| (step, more)).map_err(Some);
        }
    }

    /// The steps up to one that says it is over, or why it went no further.
    fn over(mut self) -> (Vec<HandoverProgress>, Result<(), Option<Failure>>) {
        let mut steps = Vec::new();
        loop {
            match self.next() {
                Ok((step, more)) => {
                    steps.push(step);
                    if !more {
                        return (steps, Ok(()));
                    }
                }
                Err(why) => return (steps, Err(why)),
            }
        }
    }
}

#[cfg(unix)]
use HandoverProgress::Waiting;
use HandoverProgress::{Done, Ending, Starting};

/// Goes over to the other side, which must work.
fn hand_over(server: &Server, pane: PaneId, to_chat: bool) -> Vec<HandoverProgress> {
    let (steps, over) = HandingOver::begin(server, pane, to_chat, false).over();
    assert_eq!(over, Ok(()), "after {steps:?}");
    steps
}

/// Why it does not, with nothing having ended.
fn refused(server: &Server, pane: PaneId, to_chat: bool, why: &str) -> Failure {
    let (steps, over) = HandingOver::begin(server, pane, to_chat, false).over();
    assert_eq!(steps, []);
    let failure = over.unwrap_err().expect("a reason");
    assert!(failure.is(why), "{failure:?}");
    failure
}

impl Server {
    /// The first Pane of a new Workspace of `work`, with a shell in it. The folder is
    /// trusted, which the CLIs ask about in a terminal before anything else.
    fn shell(&self, client: &mut ClientConnection) -> PaneId {
        let work = self.work.to_str().unwrap();
        let key = if cfg!(windows) {
            &work.replace('\\', "/")
        } else {
            work
        };
        let claude = json!({ "projects": { key: { "hasTrustDialogAccepted": true } } });
        std::fs::write(self.root.join("claude/.claude.json"), claude.to_string()).unwrap();
        let codex = format!("[projects.'{work}']\ntrust_level = 'trusted'\n");
        std::fs::write(self.root.join("codex/config.toml"), codex).unwrap();
        let antigravity = self.root.join(".gemini/antigravity-cli");
        std::fs::create_dir_all(&antigravity).unwrap();
        let trusted = json!({ "trustedWorkspaces": [work] }).to_string();
        std::fs::write(antigravity.join("settings.json"), trusted).unwrap();
        self.workspace(client, &self.work);
        let panes = &self.run(&["pane", "list"])["panes"];
        PaneId::from_u64(panes[0]["pane_id"].as_u64().unwrap())
    }

    /// As a person types it.
    fn types(&self, pane: PaneId, line: &str) {
        self.run(&["pane", "run", &pane.as_u64().to_string(), line]);
    }

    /// Starts an Agent once the shell has done what it was told.
    fn starts_at_the_prompt(&self, args: &[&str]) {
        let args = [&["agent", "start"], args].concat();
        until("the shell is at its prompt again", || {
            printed(self.condr(None, &args).output().unwrap()).ok()
        });
    }

    /// Says something to the terminal's Agent and sees its Turn end.
    fn prompt(&self, pane: PaneId, text: &str) {
        let pane = pane.as_u64().to_string();
        let args = ["agent", "prompt", &pane, text, "--wait"];
        self.run(&args);
    }

    /// The Agent under `name` in a terminal, with one Turn.
    fn terminal(&self, client: &mut ClientConnection, name: &str) -> PaneId {
        let pane = self.shell(client);
        let shown = pane.as_u64().to_string();
        let kind = self.agent.id();
        self.run(&["agent", "start", name, "--kind", kind, "--pane", &shown]);
        idle(client);
        self.prompt(pane, "scenario short");
        pane
    }

    fn shows(&self, pane: PaneId, text: &str) {
        let read = ["pane", "read", &pane.as_u64().to_string()];
        until(text, || {
            let screen = self.condr(None, &read).output().unwrap().stdout;
            String::from_utf8_lossy(&screen)
                .contains(text)
                .then_some(())
        });
    }

    /// Every process that the Server's started, theirs too.
    fn below(&self) -> Vec<ProcessIdentity> {
        let ps = if cfg!(windows) {
            let each =
                r#"Get-CimInstance Win32_Process | % { "$($_.ProcessId) $($_.ParentProcessId)" }"#;
            let mut ps = Command::new("powershell.exe");
            ps.args(["-NoProfile", "-Command", each]).output()
        } else {
            Command::new("ps").args(["-axo", "pid=,ppid="]).output()
        };
        let listed = String::from_utf8(ps.unwrap().stdout).unwrap();
        let mut family = vec![self.child.id()];
        let pairs: Vec<(u32, u32)> = listed
            .lines()
            .filter_map(|line| line.trim().split_once(' '))
            .map(|(pid, parent)| (pid.parse().unwrap(), parent.trim().parse().unwrap()))
            .collect();
        let mut at = 0;
        while let Some(&parent) = family.get(at) {
            let children = pairs.iter().filter(|(_, of)| *of == parent);
            family.extend(children.map(|(pid, _)| *pid));
            at += 1;
        }
        let below = family.into_iter().skip(1);
        below.filter_map(ProcessIdentity::of).collect()
    }

    /// Every process the CLIs were or started that still runs. One asked for its version ends at
    /// once, and Windows soon gives its number to another.
    fn processes(&self) -> Vec<ProcessIdentity> {
        let log = self.log();
        let pids = log.iter().flat_map(|line| {
            let args = line["args"].as_array();
            let own = args.filter(|args| !args.contains(&json!("--version")));
            let own = own.map(|_| &line["pid"]);
            own.into_iter().chain(line.get("started"))
        });
        pids.filter_map(|pid| ProcessIdentity::of(pid.as_u64().unwrap() as u32))
            .collect()
    }
}

/// Now, and not by and by.
fn has_gone(process: ProcessIdentity) {
    assert_ne!(ProcessIdentity::of(process.pid), Some(process));
}

/// Waits for the one Agent to be there, in its terminal.
fn idle(client: &mut ClientConnection) {
    until("it is idle", || {
        let agents = client.agent(AgentRequest::ListAgents(())).unwrap().unwrap();
        matches!(agents, AgentResponse::ListAgents(agents)
            if agents.iter().any(|info| info.agent.state == AgentState::Idle))
        .then_some(())
    });
}

/// Whether the CLI's record keeps a message under the id Condr gave it, by which its sender is
/// known again. ACP has no place for one.
fn has_ids(agent: AgentKind) -> bool {
    !on_acp(agent.chat().unwrap())
}

/// How a Pane is listed, apart from what it holds.
fn place(server: &Server, pane: PaneId) -> Value {
    let panes = server.run(&["pane", "list"])["panes"].take();
    let mut panes = panes.as_array().unwrap().iter();
    let mut pane = panes
        .find(|listed| listed["pane_id"] == pane.as_u64())
        .unwrap()
        .clone();
    for held in [
        "kind",
        "title",
        "agent",
        "agent_status",
        "chat",
        "session_id",
    ] {
        pane.as_object_mut().unwrap().remove(held);
    }
    pane
}

#[test]
fn a_conversation_goes_from_a_terminal_to_a_chat_and_back_and_loses_nothing() {
    let hands_over = |chat: &ChatSpec| chat.hands_over;
    side_by_side(hands_over, |agent_kind| {
        // Each CLI has started a process of its own, in a session of its own.
        let server = Server::with(agent_kind, |command| {
            command.env("CONDR_FAKE_AGENT", "server");
        });
        let mut client = server.connect();
        let pane = server.terminal(&mut client, "worker");
        let pin = LayoutCommand::PinPane {
            pane_id: pane,
            pinned: true,
        };
        client.layout(pin).unwrap().unwrap();
        let listed = place(&server, pane);
        let before = agent(&mut client, pane);
        let is_as_before = |client: &mut ClientConnection, chat: bool| {
            let now = agent(client, pane);
            assert_eq!(now.name.as_deref(), Some("worker"));
            assert_eq!(now.agent.session_id, before.agent.session_id);
            assert_eq!((now.chat.is_some(), now.launch_pending), (chat, false));
            assert_eq!(place(&server, pane), listed);
        };

        let terminal = server.processes();
        assert_eq!(terminal.len(), 2);
        let steps = hand_over(&server, pane, true);
        assert_eq!(steps, [Ending, Starting, Done]);
        terminal.into_iter().for_each(has_gone);
        is_as_before(&mut client, true);
        let shown = conversation(View::open(&server, pane).until_turns(1));
        assert_eq!(shown[0], "scenario short");
        assert_eq!(
            ask(&mut client, pane, "scenario answer").0,
            TurnOutcome::Completed
        );

        let chat = server.processes();
        assert_eq!(chat.len(), 2);
        assert_eq!(hand_over(&server, pane, false), [Ending, Starting, Done]);
        chat.into_iter().for_each(has_gone);
        is_as_before(&mut client, false);
        server.prompt(pane, "scenario short");

        hand_over(&server, pane, true);
        is_as_before(&mut client, true);
        let mut view = View::open(&server, pane);
        let model = view.until_turns(3);
        let said = conversation(model);
        let said = said.iter().filter(|text| text.starts_with("scenario"));
        assert_eq!(
            said.collect::<Vec<_>>(),
            ["scenario short", "scenario answer", "scenario short"]
        );
        // Who said what in the Chat is known again; of the terminal's no one can tell.
        let senders: Vec<_> = model.turns().iter().map(|turn| &turn.sender).collect();
        let known = match senders[..] {
            [None, Some(sender), None] => sender.is_user_in_app(),
            [None, None, None] => !has_ids(agent_kind),
            _ => false,
        };
        assert!(known, "{senders:?}");
    });
}

/// It is the Member it was, and hears its Team as any Chat hears a sender.
#[test]
fn a_teams_message_reaches_a_member_that_became_a_chat() {
    let server = Server::new();
    let mut client = server.connect();
    server.shell(&mut client);
    let workspace = client.session().unwrap().workspaces()[0].id().as_u64();
    let workspace = workspace.to_string();
    let team = server.root.join("solo.json");
    let role = json!({ "name": "lead", "agent": "claude", "prompt": "Lead.", "leader": true });
    let solo = json!({ "name": "solo", "max_members": 1, "roles": [role] });
    std::fs::write(&team, solo.to_string()).unwrap();
    server.run(&["team", "set", "--file", team.to_str().unwrap()]);
    let started = server.run(&["team", "start", "solo", "--workspace", &workspace]);
    let pane = PaneId::from_u64(started["member"]["pane"].as_u64().unwrap());
    idle(&mut client);
    server.prompt(pane, "scenario short");

    hand_over(&server, pane, true);
    let send = ["team", "send", "leader", "scenario answer", "--workspace"];
    server.run(&[&send[..], &[&workspace]].concat());
    let mut view = View::open(&server, pane);
    view.until("it has answered", |model| {
        let last = model.turns().last();
        model.turns().len() == 2 && last.unwrap().outcome == TurnOutcome::Completed
    });
    let turns = view.model.turns();
    let sender = turns[1].sender.as_ref().unwrap();
    assert_eq!(sender.origin, Origin::Server);
    let said = conversation(&view.model);
    let message = said.iter().find(|text| text.contains("scenario answer"));
    assert!(
        message.unwrap().starts_with("[team · from the user]"),
        "{said:?}"
    );
}

/// Something for the shell to run beside the Agent. Not `cmd.exe`: as it starts it turns the
/// console's escape sequences off for a moment, which PowerShell, back at its prompt, may keep.
const BESIDE: &str = if cfg!(windows) {
    "Start-Process -NoNewWindow -RedirectStandardOutput beside.txt ping.exe '-n 300 127.0.0.1'"
} else {
    "sleep 300 &"
};

#[test]
fn a_terminal_that_cannot_go_on_in_a_chat_is_left_alone() {
    with_each(|server| {
        let mut client = server.connect();
        let pane = server.shell(&mut client);
        refused(&server, pane, true, kind::AGENT_NOT_FOUND);
        let shown = pane.as_u64().to_string();
        server.types(pane, BESIDE);
        let kind = server.agent.id();
        server.starts_at_the_prompt(&["worker", "--kind", kind, "--pane", &shown]);
        idle(&mut client);
        refused(&server, pane, true, kind::NO_CONVERSATION);

        server.prompt(pane, "scenario short");
        let others = refused(&server, pane, true, kind::OTHER_PROCESSES);
        let beside = if cfg!(windows) { "PING.EXE" } else { "sleep" };
        assert_eq!(others.details["processes"], beside);
        let ask = ["agent", "prompt", "worker", "scenario permission-allow"];
        server.run(&ask);
        until("it works", || {
            let state = agent(&mut client, pane).agent.state;
            (state == AgentState::Working).then_some(())
        });
        refused(&server, pane, true, kind::AGENT_BUSY);
        assert!(agent(&mut client, pane).chat.is_none());
        assert_eq!(server.processes().len(), 1);
    });
}

#[test]
fn what_else_the_shell_runs_ends_with_it_once_someone_said_so() {
    let server = Server::new();
    let mut client = server.connect();
    let pane = server.shell(&mut client);
    let shown = pane.as_u64().to_string();
    let file = server.root.join("beside");
    let file_name = file.display();
    let line = if cfg!(windows) {
        format!("({BESIDE} -PassThru).Id | Set-Content '{file_name}'")
    } else {
        format!("{BESIDE} echo $! > '{file_name}'")
    };
    server.types(pane, &line);
    let beside = until("it runs", || {
        let pid = std::fs::read_to_string(&file).ok()?;
        ProcessIdentity::of(pid.trim().parse().ok()?)
    });
    server.starts_at_the_prompt(&["worker", "--kind", "claude", "--pane", &shown]);
    server.prompt(pane, "scenario short");
    let (steps, over) = HandingOver::begin(&server, pane, true, true).over();
    assert_eq!((steps, over), (vec![Ending, Starting, Done], Ok(())));
    has_gone(beside);
}

#[test]
fn a_chat_that_cannot_go_on_in_a_terminal_is_left_alone() {
    with_each(|server| {
        let mut client = server.connect();
        let pane = server.chat(&mut client);
        let mut view = View::open(&server, pane);
        view.until("it is there", |model| {
            model.state().phase == ChatPhase::Ready
        });

        let asks = say(&mut client, pane, "scenario permission-allow");
        wait(&mut client, pane, asks);
        refused(&server, pane, false, kind::AGENT_BUSY);
        say(&mut client, pane, "scenario short");
        let interrupt = ChatActor { pane, by: me() };
        call!(client, InterruptChat(interrupt)).unwrap();
        view.until_turns(1);
        // Its queue is paused, and a terminal has none to put it in.
        let queued = refused(&server, pane, false, kind::AGENT_BUSY);
        assert!(queued.message.contains("queue (1)"), "{queued:?}");
        assert_eq!(agent(&mut client, pane).chat.unwrap().queued, 1);
        assert_eq!(server.starts().len(), 1);
    });
}

/// The CLI as one that does not start, until it is put back: its path, and what to put there
/// or, on Windows, take away.
struct Broken(PathBuf, Option<PathBuf>);

#[cfg(unix)]
impl Broken {
    fn new(server: &Server) -> Self {
        use std::os::unix::fs::PermissionsExt as _;
        let cli = server.root.join("bin").join(server.agent.spec().executable);
        let real = std::fs::read_link(&cli).unwrap();
        std::fs::remove_file(&cli).unwrap();
        // In a terminal, long enough to be seen there.
        let script = "#!/bin/sh\n[ \"$1\" = --version ] && echo 9.9.9 && exit\necho 'no luck' >&2\n[ -t 0 ] && sleep 1\nexit 1\n";
        std::fs::write(&cli, script).unwrap();
        std::fs::set_permissions(&cli, std::fs::Permissions::from_mode(0o755)).unwrap();
        Self(cli, Some(real))
    }

    fn mend(self) {
        std::fs::remove_file(&self.0).unwrap();
        std::os::unix::fs::symlink(self.1.unwrap(), self.0).unwrap();
    }
}

/// There it is a stand-in that fails while a file beside it says so, put before the real one.
#[cfg(windows)]
impl Broken {
    fn new(server: &Server) -> Self {
        let cli = server.root.join("bin").join(server.agent.spec().executable);
        std::fs::write(cli.with_extension("broken"), "").unwrap();
        let exe = cli.with_extension("exe");
        let put = !exe.exists();
        if put {
            std::fs::copy(env!("CARGO_BIN_EXE_fake-agent"), &exe).unwrap();
        }
        Self(cli, put.then_some(exe))
    }

    fn mend(self) {
        std::fs::remove_file(self.0.with_extension("broken")).unwrap();
        if let Some(put) = self.1 {
            until("it has ended", || std::fs::remove_file(&put).ok());
        }
    }
}

#[test]
fn a_side_that_does_not_start_says_why_and_can_be_tried_again_or_left() {
    with_each(|server| {
        let mut client = server.connect();
        let pane = server.terminal(&mut client, "worker");
        let fails = |to_chat| {
            let (steps, over) = HandingOver::begin(&server, pane, to_chat, false).over();
            let failure = over.unwrap_err().expect("a reason");
            assert!(failure.is(kind::HANDOVER_FAILED), "{failure:?}");
            assert!(!failure.message.is_empty());
            steps
        };

        let cli = Broken::new(&server);
        assert_eq!(fails(true), [Ending, Starting]);
        let mut view = View::open(&server, pane);
        view.until("it says so", |model| {
            matches!(&model.state().phase, ChatPhase::Problem(problem)
                if problem.kind == ChatProblemKind::HandoverFailed && !problem.message.is_empty())
        });
        cli.mend();
        assert_eq!(
            hand_over(&server, pane, false),
            [Ending, Starting, Done],
            "back"
        );
        server.prompt(pane, "scenario short");

        let cli = Broken::new(&server);
        fails(true);
        cli.mend();
        call!(client, ContinueChat(ChatActor { pane, by: me() })).unwrap();
        let answered = ask(&mut client, pane, "scenario answer").0;
        assert_eq!(answered, TurnOutcome::Completed, "tried again");

        let cli = Broken::new(&server);
        assert_eq!(fails(false), [Ending, Starting]);
        assert_eq!(fails(false), [Starting], "tried again in vain");
        cli.mend();
        assert_eq!(
            hand_over(&server, pane, true),
            [Ending, Starting, Done],
            "back"
        );

        let cli = Broken::new(&server);
        fails(false);
        cli.mend();
        assert_eq!(
            hand_over(&server, pane, false),
            [Starting, Done],
            "tried again"
        );
        assert_eq!(agent(&mut client, pane).name.as_deref(), Some("worker"));
        server.prompt(pane, "scenario short");
        hand_over(&server, pane, true);
        View::open(&server, pane).until_turns(4);
    });
}

/// `cmd.exe` does not say when a command has ended.
#[cfg(windows)]
#[test]
fn a_cli_that_ends_at_once_is_seen_in_cmd_too() {
    let mut server = Server::new();
    server.stop();
    let config = "[server.terminal]\nshell = 'cmd.exe'\n";
    std::fs::write(server.root.join("condr/config.toml"), config).unwrap();
    server.start();
    let mut client = server.connect();
    let pane = server.chat(&mut client);
    ask(&mut client, pane, "scenario short");

    let cli = Broken::new(&server);
    let (_, over) = HandingOver::begin(&server, pane, false, false).over();
    let failure = over.unwrap_err().expect("a reason");
    assert!(failure.is(kind::HANDOVER_FAILED), "{failure:?}");
    cli.mend();
    assert_eq!(hand_over(&server, pane, false), [Starting, Done]);
}

/// Codex's shared server, which a `codex` a person typed uses, has the conversation for a
/// while after its terminal has gone. The stand-in plays it on Unix alone.
#[cfg(unix)]
#[test]
fn a_handover_waits_for_codexs_shared_server_and_can_be_cancelled_meanwhile() {
    let mut server = Server::with(AgentKind::Codex, |command| {
        command.env("CONDR_FAKE_AGENT", "daemon");
    });
    let mut client = server.connect();
    let pane = server.shell(&mut client);
    server.types(pane, "codex");
    idle(&mut client);
    server.prompt(pane, "scenario short");
    let before = agent(&mut client, pane);

    let mut cancelled = HandingOver::begin(&server, pane, true, false);
    assert_eq!(cancelled.next(), Ok((Ending, true)));
    assert_eq!(cancelled.next(), Ok((Waiting, true)));
    // The Pane is between its sides.
    let meanwhile = agent(&mut client, pane);
    assert_eq!(meanwhile.agent.session_id, before.agent.session_id);
    assert!(meanwhile.launch_pending);
    refused(&server, pane, true, kind::AGENT_BUSY);
    write_message(&mut cancelled.stream, &ClientMessage::Cancel { id: 1 }).unwrap();
    assert_eq!(cancelled.next(), Err(None));
    let back = agent(&mut client, pane);
    assert!(back.chat.is_none() && !back.launch_pending);
    assert_eq!(back.agent.session_id, before.agent.session_id);
    server.prompt(pane, "scenario short");

    // A Server that ends halfway goes on with the side it had.
    let mut halfway = HandingOver::begin(&server, pane, true, false);
    while halfway.next() != Ok((Waiting, true)) {}
    drop(client);
    server.crash();
    server.start();
    let mut client = server.connect();
    idle(&mut client);
    server.prompt(pane, "scenario short");

    hand_over(&server, pane, true);
    View::open(&server, pane).until_turns(3);

    // Other terminals may use it, so it ends by itself alone.
    let log = server.log();
    let mut shared = log.iter().filter_map(|line| line.get("daemon")).peekable();
    assert!(shared.peek().is_some());
    for pid in shared {
        until("it ends by itself", || {
            let mut log = server.log().into_iter();
            log.any(|line| &line["pid"] == pid && line["exit"] == 0)
                .then_some(())
        });
    }
}

#[test]
fn what_a_chat_knew_is_kept_over_a_restart_while_its_conversation_is_in_a_terminal() {
    with_each(|mut server| {
        let mut client = server.connect();
        let pane = server.terminal(&mut client, "worker");
        hand_over(&server, pane, true);
        ask(&mut client, pane, "scenario answer");
        hand_over(&server, pane, false);
        drop(client);
        server.stop();
        server.start();
        let mut client = server.connect();
        idle(&mut client);
        hand_over(&server, pane, true);
        let mut view = View::open(&server, pane);
        let model = view.until_turns(2);
        let senders: Vec<_> = model.turns().iter().map(|turn| &turn.sender).collect();
        let known = match senders[..] {
            [None, Some(sender)] => sender.is_user_in_app(),
            [None, None] => !has_ids(server.agent),
            _ => false,
        };
        assert!(known, "{senders:?}");
    });
}

#[test]
fn what_was_set_in_a_chat_goes_along_to_the_terminal_and_its_mode_back() {
    with_each(|server| {
        let mut client = server.connect();
        let pane = server.terminal(&mut client, "worker");
        hand_over(&server, pane, true);
        let (mode, expected) = match server.agent {
            AgentKind::Claude => (Some("acceptEdits"), ["--permission-mode", "acceptEdits"]),
            AgentKind::Codex => (Some("read-only"), ["-s", "read-only"]),
            AgentKind::Antigravity => (Some("plan"), ["--mode", "plan"]),
            // Grok Build tells of no modes.
            _ => (None, ["--model", "a model; exit"]),
        };
        let has_ultracode = server.agent == AgentKind::Claude;
        let change = ChatChange {
            pane,
            agent: None,
            mode: mode.map(str::to_owned),
            // What a shell would run, unquoted.
            model: Some("a model; exit".into()),
            effort: None,
            speed: None,
            ultracode: has_ultracode.then_some(true),
            by: me(),
        };
        call!(client, SetChat(change)).unwrap();
        hand_over(&server, pane, false);
        let log = server.log();
        let last = log.iter().rfind(|line| line["args"].is_array()).unwrap();
        let args: Vec<_> = last["args"].as_array().unwrap().iter().collect();
        assert!(args.windows(2).any(|two| two == expected), "{args:?}");
        assert!(args.contains(&&json!("a model; exit")), "{args:?}");
        let ultracode = json!(r#"{"ultracode":true}"#);
        assert_eq!(args.contains(&&ultracode), has_ultracode, "{args:?}");

        // Its CLI, which tells of no mode of a conversation, would begin with its own.
        hand_over(&server, pane, true);
        let mut view = View::open(&server, pane);
        view.until("it is there, in that mode", |model| {
            let state = model.state();
            state.phase == ChatPhase::Ready
                && mode.is_none_or(|mode| state.mode.as_deref() == Some(mode))
        });
    });
}

/// The list a CLI passes before its spec says `hands_over`, with the installed one and a model
/// that `script/chat-e2e/chat_e2e.py handover` plays, which also made its home: no account.
#[test]
#[ignore = "script/chat-e2e/chat_e2e.py handover runs it"]
fn a_real_cli_passes_the_list() {
    let (server, environment) = super::real_cli();
    let agent_kind = server.agent;
    let mut client = server.connect();
    let pane = server.shell(&mut client);
    let shown = pane.as_u64().to_string();
    // This one writes by itself, so it must be told of the private home as well.
    let mut install = server.condr(None, &["agent", "hooks", "install", agent_kind.id()]);
    printed(install.envs(environment).output().unwrap()).unwrap();
    // What one asks at its first start: Codex whether it may run the hooks, Grok Build and Kimi
    // Code about the folder.
    let asks = match agent_kind {
        AgentKind::Codex => Some(("codex --no-daemon", "hooks", &["down", "enter"][..])),
        AgentKind::Grok => Some(("grok", "Do you trust", &["y"][..])),
        AgentKind::Kimi => Some(("kimi", "Trust this project?", &["enter"][..])),
        _ => None,
    };
    if let Some((command, asks, answer)) = asks {
        server.types(pane, command);
        server.shows(pane, asks);
        server.run(&[&["pane", "send-keys", &shown], answer].concat());
        idle(&mut client);
        server.types(pane, "/quit");
        until("it ends", || {
            let agents = &server.run(&["agent", "list"])["agents"];
            agents.as_array().unwrap().is_empty().then_some(())
        });
    }
    let start = ["agent", "start", "worker", "--kind", agent_kind.id()];
    server.run(&[&start[..], &["--pane", &shown]].concat());
    idle(&mut client);
    let prompt = |text: &str| {
        // These say that they are idle a moment before they take what is typed.
        if matches!(agent_kind, AgentKind::Qwen | AgentKind::Kimi) {
            std::thread::sleep(Duration::from_secs(1));
        }
        server.prompt(pane, text);
    };
    prompt("turn 1 scenario short");
    let session = agent(&mut client, pane).agent.session_id;

    // All that the Pane ran is gone once it is on the other side, what the CLI started too.
    let goes_over = |to_chat: bool| {
        let old = server.below();
        assert!(old.len() >= if to_chat { 3 } else { 2 }, "{old:?}");
        assert_eq!(hand_over(&server, pane, to_chat), [Ending, Starting, Done]);
        old.into_iter().for_each(has_gone);
    };
    let does_not_start = |to_chat: bool| {
        let old = server.below();
        let cli = Broken::new(&server);
        let (_, over) = HandingOver::begin(&server, pane, to_chat, false).over();
        cli.mend();
        let failure = over.unwrap_err().expect("a reason");
        assert!(failure.is(kind::HANDOVER_FAILED), "{failure:?}");
        old.into_iter().for_each(has_gone);
    };

    goes_over(true);
    let mut view = View::open(&server, pane);
    let model = view.until("it is there", |model| {
        model.state().phase == ChatPhase::Ready && model.offer().models.len() > 1
    });
    assert_eq!(model.turns().len(), 1);
    let used = model.state().model.clone();
    let models = model.offer().models.iter().map(|model| model.id.clone());
    let mut others = models.filter(|model| Some(model) != used.as_ref());
    // Codex's last ones are old, and in a terminal it asks whether to leave one. Claude
    // Code's first one is the one in use by another name.
    let other = match agent_kind {
        AgentKind::Codex => others.next(),
        _ => others.next_back(),
    };
    let answered = ask(&mut client, pane, "turn 2 scenario short");
    assert_eq!(answered.0, TurnOutcome::Completed);
    let change = ChatChange {
        pane,
        agent: None,
        mode: None,
        model: other,
        effort: None,
        speed: None,
        ultracode: (agent_kind == AgentKind::Claude).then_some(true),
        by: me(),
    };
    call!(client, SetChat(change)).unwrap();

    goes_over(false);
    prompt("turn 3 scenario short");
    does_not_start(true);
    hand_over(&server, pane, false);
    prompt("turn 4 scenario short");

    goes_over(true);
    let answered = ask(&mut client, pane, "turn 5 scenario short");
    assert_eq!(answered.0, TurnOutcome::Completed);
    does_not_start(false);
    hand_over(&server, pane, true);
    let answered = ask(&mut client, pane, "turn 6 scenario short");
    assert_eq!(answered.0, TurnOutcome::Completed);
    let said = conversation(View::open(&server, pane).until_turns(6));
    let said = said.iter().filter(|text| text.starts_with("turn"));
    let all: Vec<_> = (1..=6)
        .map(|n| format!("turn {n} scenario short"))
        .collect();
    assert!(said.eq(&all), "one conversation");
    assert_eq!(agent(&mut client, pane).agent.session_id, session);
}
