//! The adapter and a process, over pipes: `fake-agent`, which says what Codex was recorded
//! saying and keeps its conversations and settings in a home of the test's own.

use super::super::Codex;
use super::*;
use crate::server::chats::adapter::Protocol as _;
use crate::server::chats::one_off::Runs;
use condr_core::chat::{ChatProblemKind, STANDARD_SPEED};
use std::io::{BufRead as _, BufReader, Write as _};
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

/// Cargo builds it for the tests outside `src`, so with `--lib` alone it is as it last was.
fn fake_agent() -> PathBuf {
    let name = format!("fake-agent{}", std::env::consts::EXE_SUFFIX);
    let own = std::env::current_exe().unwrap();
    let mut beside = own.ancestors().map(|directory| directory.join(&name));
    beside
        .find(|path| path.is_file())
        .expect("`cargo build -p condr-server --features fake-agent` builds it")
}

struct Home(PathBuf);

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Home {
    fn new() -> Self {
        let home = std::env::temp_dir().join(format!("condr-stand-in-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(home.join("work")).unwrap();
        Self(condr_core::real_path(&home).unwrap())
    }

    fn start(&self, conversation: Which, settings: Settings) -> Process {
        let work = self.0.join("work");
        let mut child = Command::new(fake_agent())
            .arg("app-server")
            .current_dir(&work)
            .env("CODEX_HOME", &self.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let (sender, lines) = mpsc::channel();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        std::thread::spawn(move || {
            for line in stdout.lines() {
                let _ = sender.send(serde_json::from_str(&line.unwrap()).unwrap());
            }
        });
        let start = Start {
            directory: work,
            load: matches!(conversation, Which::Resume(_)),
            conversation,
            until: None,
            settings,
            trusted: false,
        };
        let mut chat = Chat::new(AppServer::new(AgentKind::Codex.chat().unwrap(), start));
        chat.piped = true;
        let mut process = Process { chat, child, lines };
        process.act(|_| ());
        process
    }
}

struct Process {
    chat: Chat,
    child: Child,
    lines: mpsc::Receiver<Value>,
}

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Process {
    /// Does something with the Chat, and gives the process what comes of it.
    fn act(&mut self, act: impl FnOnce(&mut Chat)) {
        act(&mut self.chat);
        let input = self.child.stdin.as_mut().unwrap();
        for line in self.chat.lines.drain(..) {
            writeln!(input, "{line}").unwrap();
        }
    }

    fn until(&mut self, done: impl Fn(&Chat) -> bool) {
        while !done(&self.chat) {
            let line = self.lines.recv_timeout(Duration::from_secs(20));
            let line: Value = line.unwrap_or_else(|_| panic!("{}", self.chat.shown()));
            let method = line["method"].as_str().unwrap_or_default();
            assert!(!super::super::NOT_READ.contains(&method), "{method}");
            self.act(|chat| chat.receive(line));
        }
    }

    /// Sends a message and waits until `done`, its Turn begun.
    fn say(&mut self, text: &str, done: impl Fn(&Chat) -> bool) {
        self.act(|chat| {
            chat.say(text);
        });
        self.until(|chat| chat.turn.is_some());
        self.until(done);
    }
}

fn idle(chat: &Chat) -> bool {
    chat.turn.is_none()
}

#[test]
fn a_conversation_over_pipes_goes_on_in_another_process() {
    let home = Home::new();
    let settings = Settings {
        mode: Some("read-only".to_owned()),
        ..Settings::default()
    };
    let mut first = home.start(Which::New("ours".into()), settings);
    first.until(|chat| chat.problem.is_some());
    let problem = first.chat.problem.take().unwrap();
    assert_eq!(problem.kind, ChatProblemKind::FolderNotTrusted);
    assert!(!first.chat.ready);
    let began = |chat: &Chat| {
        chat.said
            .iter()
            .any(|line| line["method"] == "thread/start")
    };
    assert!(!began(&first.chat));

    first.act(|chat| chat.run(|adapter, out| adapter.trust(out)));
    first.until(|chat| chat.ready && chat.settings.mode.as_deref() == Some("read-only"));
    let model = Settings {
        model: Some("gpt-6-astra".to_owned()),
        effort: Some("low".to_owned()),
        ..Settings::default()
    };
    first.act(|chat| chat.run(|adapter, out| adapter.change(&model, out)));
    // One changes and the other stays.
    let in_use = Settings {
        mode: Some("read-only".to_owned()),
        speed: Some(STANDARD_SPEED.to_owned()),
        ..model
    };
    first.until(|chat| chat.settings == in_use);

    first.say("scenario answer", idle);
    let grew = |event: &&Event| matches!(event, Event::Append { .. });
    assert!(first.chat.events.iter().filter(grew).count() > 3);
    assert!(first.chat.shown().contains("Sorting a list"));

    first.say("scenario permission-allow", |chat| chat.waiting().is_some());
    first.act(|chat| chat.answer(RequestAnswer::Allow));
    first.until(idle);

    first.say("scenario interrupt-command", |chat| {
        chat.shown().contains("echo late")
    });
    first.act(|chat| chat.run(|adapter, out| adapter.interrupt(out)));
    first.until(idle);
    // An interrupt does not end the command, whose end comes when it does.
    first.until(|chat| chat.shown().contains("echo late -> late (0)"));
    let outcomes = |chat: &Chat| -> Vec<TurnOutcome> {
        let turns = chat.conversation.turns();
        turns.map(|turn| turn.outcome).collect()
    };
    let ended = [
        TurnOutcome::Completed,
        TurnOutcome::Completed,
        TurnOutcome::Interrupted,
    ];
    assert_eq!(outcomes(&first.chat), ended);

    // One process has it at a time, and any may read it.
    let session = first.chat.session.clone().unwrap();
    let mut other = home.start(Which::Resume(session.clone()), Settings::default());
    other.until(|chat| chat.problem.is_some());
    let problem = other.chat.problem.take().unwrap();
    assert_eq!(problem.kind, ChatProblemKind::HeldElsewhere);
    let codex = Codex(Runs {
        executable: Some(fake_agent()),
        environment: vec![("CODEX_HOME".into(), home.0.to_str().unwrap().into())],
    });
    let past = codex.conversations(Some(&home.0)).unwrap();
    assert_eq!(past.len(), 1);
    assert_eq!(past[0].0.session_id, session);
    assert_eq!(past[0].0.title, "scenario answer");

    drop(first.child.stdin.take());
    first.child.wait().unwrap();
    let mut second = home.start(Which::Resume(session), Settings::default());
    second.until(|chat| chat.ready);
    assert!(second.chat.loaded && second.chat.problem.is_none());
    assert_eq!(second.chat.settings, in_use);
    // Codex keeps everything but what it asked.
    let lost = differences(&first.chat, &second.chat);
    assert_eq!(lost.len(), 1, "{lost:?}");
    assert!(lost[0].starts_with("gone: may Run Bash: mkdir allowed"));
    second.say("scenario short", idle);
    assert_eq!(outcomes(&second.chat).last(), Some(&TurnOutcome::Completed));
}
