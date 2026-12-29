//! The conversation: which recording it follows, and from where.

use std::collections::{BTreeMap, HashMap};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use serde_json::{Value, json};

use crate::acp::{self, Sessions};
use crate::claude::{self, Record, Running};
use crate::codex::{self, Threads};
use crate::replay::{Fill, Recording, What, now};
use crate::terminal::IN_TERMINAL;
use crate::{Cli, fail, leave, note, start_orphan};

/// Where a request is answered that the conversation's own recording does not have next.
const OTHERS: [&str; 10] = [
    "answer",
    "resume",
    "commands",
    "settings",
    "compact",
    "review",
    "by-itself",
    "clear",
    "modes",
    "trust",
];

pub struct Agent {
    cli: Cli,
    version: &'static str,
    misbehaves: Vec<String>,
    config: PathBuf,
    cwd: String,
    /// Claude's session or Codex's thread.
    conversation: String,
    /// It was to resume a conversation it does not have.
    gone: bool,
    running: Option<Running>,
    threads: Threads,
    sessions: Sessions,
    /// The settings made over ACP.
    settings: BTreeMap<String, Value>,
    /// The notifications Condr does not want.
    unwanted: Value,
    play: Option<Play>,
    busy: bool,
    /// The id of the request it waits for an answer to.
    asked: Option<Value>,
    /// The id of the message over ACP that has no answer yet.
    prompted: Option<Value>,
    /// How many requests it has made over JSON-RPC, which is the next one's id.
    requests: u64,
    /// What went each way since the last message, by its shape.
    turn: Vec<(String, Value)>,
    /// The time of the last frame, which the next is not before.
    clock: i64,
}

/// A recording being followed.
struct Play {
    recording: Recording,
    next: usize,
    fill: Fill,
    record: Option<Record>,
    /// JSON-RPC ids, by the recorded one: of what Condr asked, and of what the CLI asks.
    calls: HashMap<String, Value>,
    requests: HashMap<String, Value>,
    /// Whatever the answer is, the recording goes on.
    any_answer: bool,
}

impl Agent {
    pub fn new(cli: Cli, version: &'static str, misbehaves: Vec<String>, args: &[String]) -> Self {
        let variable = cli.home();
        // It writes there, and must not where the person's own conversations are.
        let config =
            std::env::var_os(variable).unwrap_or_else(|| fail(&format!("it needs {variable}")));
        let cwd = std::env::current_dir().expect("a working directory");
        let after = |flag: &str| {
            args.iter()
                .position(|arg| arg == flag)
                .and_then(|at| args.get(at + 1))
                .cloned()
        };
        let resumed = after("--resume").or(after("--conversation"));
        let mut agent = Self {
            cli,
            version,
            misbehaves,
            gone: false,
            running: None,
            threads: Threads::new(config.clone().into()),
            sessions: Sessions::new(Path::new(&config).join(cli.name())),
            settings: BTreeMap::new(),
            unwanted: Value::Null,
            config: config.into(),
            cwd: cwd.to_string_lossy().into_owned(),
            conversation: resumed
                .clone()
                .or(after("--session-id"))
                .unwrap_or_else(|| uuid::Uuid::now_v7().to_string()),
            play: None,
            busy: false,
            asked: None,
            prompted: None,
            requests: 0,
            turn: Vec::new(),
            clock: 0,
        };
        if cli == Cli::Claude {
            let kept = claude::project(&agent.config, &agent.cwd)
                .join(format!("{}.jsonl", agent.conversation));
            agent.gone = resumed.is_some() && !kept.exists();
            if !agent.gone {
                let mut fill = agent.fill();
                agent.running = Some(Running::begin(
                    &agent.config,
                    &agent.conversation,
                    &mut fill,
                ));
            }
        }
        agent
    }

    pub fn conversation(&self) -> &str {
        &self.conversation
    }

    pub fn is_busy(&self) -> bool {
        self.busy
    }

    /// Whether it has its conversation, for a terminal, which nobody tells otherwise.
    pub fn is_open(&self) -> bool {
        match self.cli {
            Cli::Claude => !self.gone,
            Cli::Codex => self.threads.has(&self.conversation),
            _ => self.sessions.has(&self.conversation),
        }
    }

    pub fn trust(&self) {
        self.sessions.trust(&self.cwd);
    }

    /// Starts what has the conversation too and goes on with it for a while, as the server
    /// Codex's terminals share does.
    #[cfg(unix)]
    pub fn share(&self) {
        crate::start_daemon(self.threads.held(&self.conversation));
    }

    fn is(&self, how: &str) -> bool {
        self.misbehaves.iter().any(|word| word == how)
    }

    fn fill(&self) -> Fill {
        let home = std::env::home_dir().unwrap_or_default();
        let parts = [
            ("/condr-chat/work", self.cwd.clone()),
            (
                "/condr-chat/config",
                self.config.to_string_lossy().into_owned(),
            ),
            ("/condr-chat/home", home.to_string_lossy().into_owned()),
            (
                "/condr-chat/tmp",
                std::env::temp_dir().to_string_lossy().into_owned(),
            ),
            ("-condr-chat-work", claude::slug(&self.cwd)),
            (self.cli.version(), self.version.to_owned()),
        ];
        Fill::new(parts.map(|(from, to)| (from.to_owned(), to)).into())
    }

    pub fn receive(&mut self, frame: &Value) {
        if self.is("no-handshake") {
            return;
        }
        let mut kind = self.cli.kind(frame, self.busy);
        if kind == "interrupt" && self.is("stubborn") {
            return;
        }
        if self.gone {
            return self.end_as_gone(frame);
        }
        if self.cli == Cli::Codex {
            if let Some(answer) = self.threads.answer(frame) {
                return say(&answer);
            }
            if let Some(thread) = frame["params"]["threadId"].as_str() {
                self.conversation = thread.to_owned();
            }
            let params = &frame["params"];
            match kind.as_str() {
                "initialize" => {
                    self.unwanted = params["capabilities"]["optOutNotificationMethods"].clone();
                }
                "config/value/write" => codex::configure(&self.config, params),
                "thread/settings/update" | "message" => {
                    self.threads.change(&self.conversation, params);
                }
                _ => {}
            }
            if kind == "thread/resume" {
                if let Err(why) = self.threads.resume(&self.conversation) {
                    return say(&codex::error(frame, &why));
                }
                self.cwd = self
                    .threads
                    .directory_of(&self.conversation)
                    .unwrap_or(self.cwd.clone());
            }
        }
        if self.cli.is_on_acp() {
            let params = &frame["params"];
            if let Some(id) = params["sessionId"].as_str() {
                self.conversation = id.to_owned();
            }
            match kind.as_str() {
                "session/list" => return say(&self.sessions.list(frame)),
                "session/load" | "session/resume" if !self.sessions.has(&self.conversation) => {
                    return self.follow("gone", &kind, frame);
                }
                "session/load" => {
                    for told in self.sessions.told(&self.conversation) {
                        say(&told);
                    }
                    // CodeBuddy Code has no other way to go on.
                    if self.cli != Cli::CodeBuddy {
                        kind = "session/resume".to_owned();
                    }
                }
                "session/set_config_option" => {
                    let setting = params["configId"].as_str().unwrap_or_default();
                    self.settings
                        .insert(setting.to_owned(), params["value"].clone());
                }
                "message" => {
                    let prompt = &params["prompt"];
                    self.sessions.asked(&self.conversation, &self.cwd, prompt);
                }
                "trust" => self.sessions.trust(&self.cwd),
                _ => {}
            }
        }
        let answers = match self.cli {
            Cli::Claude => frame["response"].get("request_id"),
            _ => frame.get("id").filter(|_| frame.get("method").is_none()),
        };
        // An answer that comes too late says nothing to the CLIs either.
        if answers.is_some() && answers != self.asked.as_ref() {
            return;
        }
        if let Some(at) = self.expected(&kind, frame, answers.is_some()) {
            return self.go(at, frame);
        }
        match kind.as_str() {
            "message" if self.busy => {
                fail("no recording has a new Turn started into the one under way")
            }
            "message" => self.message(frame),
            "steer" | "queue" | "interrupt" if self.busy => self.turn_to(&kind, frame),
            _ if answers.is_some() => self.turn_to(&kind, frame),
            _ => self.aside(&kind, frame),
        }
    }

    /// Answers a frame as the recording of this name does.
    fn follow(&mut self, name: &str, kind: &str, frame: &Value) {
        let recording = self.recording(name);
        let at = recording.sent(kind, 0);
        let at = at.unwrap_or_else(|| fail(&format!("no {kind} in the recording {name}")));
        self.play = Some(self.play_from(recording, at));
        self.go(at, frame);
    }

    /// Where the recording goes on, if this is what it has next.
    fn expected(&self, kind: &str, frame: &Value, answers: bool) -> Option<usize> {
        let play = self.play.as_ref()?;
        let at = play.recording.next(play.next)?;
        let What::ToCli {
            kind: next,
            frame: recorded,
        } = &play.recording.lines[at].what
        else {
            return None;
        };
        let allows = |kind: &str| matches!(kind, "allow" | "always");
        let same = match next.as_str() {
            "message" => kind == "message" && text(frame) == text(recorded),
            // Only these recordings are about how long a permission lasts.
            next if allows(next) && allows(kind) => {
                next == kind || !play.recording.name.starts_with("permission-")
            }
            next => next == kind,
        };
        (same || answers && play.any_answer).then_some(at)
    }

    /// A Turn begins: the recording is the one the message names.
    fn message(&mut self, frame: &Value) {
        let text = text(frame);
        let word = |before: &str| text.rsplit_once(before)?.1.split_whitespace().next();
        let how = word("misbehave ");
        // The CLI's own commands are recorded among others.
        let command = text
            .split_whitespace()
            .next()
            .filter(|word| word.starts_with('/'));
        let name = match (how, command, word("scenario ")) {
            (Some("silent"), ..) => return,
            (Some("crash" | "orphan"), ..) => "cut",
            (Some("unknown-frame"), ..) => "thinking",
            (Some("unknown-request"), ..) => "permission-allow",
            (Some("not-json"), ..) => "resume",
            (Some(other), ..) => fail(&format!("it does not know how to misbehave {other}")),
            _ if self.is("signed-out") => "signed-out",
            (_, Some("/clear"), _) => "clear",
            (_, Some("/compact"), _) => "compact",
            (_, Some("/context"), _) => "commands",
            (.., Some("plan-go")) => "plan",
            (.., Some("short") | None) => "resume",
            (.., Some(name)) => name,
        };
        let recording = self.recording(name);
        let messages: Vec<_> = (0..recording.lines.len())
            .filter_map(|at| match &recording.lines[at].what {
                What::ToCli { kind, frame } if kind == "message" => Some((at, self::text(frame))),
                _ => None,
            })
            .collect();
        let meant = command.or(word("scenario "));
        let named = meant.and_then(|meant| {
            let mut words = messages.iter().map(|(at, text)| (at, text.split(' ')));
            words.find_map(|(at, mut words)| words.any(|word| word == meant).then_some(*at))
        });
        let at = named
            .or(messages.first().map(|(at, _)| *at))
            .unwrap_or_else(|| fail(&format!("no message in the recording {name}")));
        let mut play = self.play_from(recording, at);
        let mut unknown = |changes: &[(&str, &str)]| play.fill.change(changes);
        match (how, self.cli) {
            (Some("orphan"), _) => start_orphan(),
            (Some("not-json"), _) => say_text("Warning: this line is not JSON {"),
            (Some("unknown-frame"), Cli::Claude) => {
                let id = uuid::Uuid::now_v7().to_string();
                say(&json!({ "type": "hologram", "session_id": self.conversation, "uuid": id }));
                unknown(&[
                    ("thinking", "hologram"),
                    ("thinking_delta", "hologram_delta"),
                    ("status", "hologram"),
                ]);
            }
            (Some("unknown-frame"), Cli::Codex) => {
                let params = json!({ "threadId": self.conversation });
                say(&json!({ "method": "hologram/updated", "params": params }));
                unknown(&[
                    ("reasoning", "hologram"),
                    ("item/reasoning/summaryTextDelta", "item/hologram/delta"),
                ]);
            }
            (Some("unknown-frame"), _) => {
                let update = json!({ "sessionUpdate": "hologram" });
                let params = json!({ "sessionId": self.conversation, "update": update });
                say(&json!({ "jsonrpc": "2.0", "method": "session/update", "params": params }));
                unknown(&[("agent_thought_chunk", "hologram_chunk")]);
            }
            (Some("unknown-request"), _) => {
                unknown(&[
                    ("can_use_tool", "allow_hologram"),
                    ("session/request_permission", "session/request_hologram"),
                    (
                        "item/commandExecution/requestApproval",
                        "item/hologram/requestApproval",
                    ),
                ]);
                play.any_answer = true;
            }
            _ => {}
        }
        self.play = Some(play);
        self.go(at, frame);
        if how == Some("crash") {
            // In its Turn, which whoever listens knows of by now.
            std::thread::sleep(std::time::Duration::from_millis(300));
            leave(101);
        }
    }

    fn recording(&self, name: &str) -> Recording {
        Recording::load(self.cli, name)
            .unwrap_or_else(|| fail(&format!("no recording {name} of {}", self.cli.name())))
    }

    fn play_from(&self, recording: Recording, at: usize) -> Play {
        let mut fill = self.fill();
        let project = claude::project(&self.config, &self.cwd);
        let record = (self.cli == Cli::Claude).then(|| Record::load(&recording, at, project));
        let session = recording.lines[at..]
            .iter()
            .find_map(|line| match &line.what {
                What::ToCondr(frame) => frame["session_id"].as_str(),
                _ => None,
            });
        if let Some(session) = session {
            fill.bind_text(session, &self.conversation);
        }
        Play {
            next: at,
            recording,
            fill,
            record,
            calls: HashMap::new(),
            requests: HashMap::new(),
            any_answer: false,
        }
    }

    /// The Turn goes another way than its recording did: on in the recording that went so,
    /// from the same point, with what this one has said in the place of what that one had.
    fn turn_to(&mut self, kind: &str, frame: &Value) {
        if self.asked.is_some() && matches!(kind, "steer" | "queue") {
            fail("no recording has a message sent while a request waits for its answer");
        }
        let play = self
            .play
            .as_ref()
            .unwrap_or_else(|| fail(&format!("{kind} before any message")));
        let later = play
            .recording
            .sent(kind, play.next)
            .filter(|_| self.asked.is_some());
        let name = match kind {
            _ if later.is_some() => play.recording.name.clone(),
            "steer" => "steer".into(),
            "queue" => "queued".into(),
            "interrupt" if self.asked.is_some() => "interrupt-permission".into(),
            "interrupt" => "interrupt-command".into(),
            "deny" if self.cli == Cli::Codex => "permission-decline".into(),
            answer => format!("permission-{answer}"),
        };
        let recording = self.recording(&name);
        let at = later
            .or(recording.sent(kind, 0))
            .unwrap_or_else(|| fail(&format!("no {kind} in the recording {name}")));
        let mut play = self.play_from(recording, at);
        let mut said = self.turn.clone();
        for line in (0..at).rev() {
            let (shape, recorded) = match &play.recording.lines[line].what {
                What::ToCli { kind, frame } => (format!("> {kind}"), frame),
                What::ToCondr(frame) => (self.shape(frame), frame),
                _ => break,
            };
            if let Some(pair) = said.iter().rposition(|(said, _)| *said == shape) {
                let (_, here) = said.remove(pair);
                learn(&mut play.fill, recorded, &here);
                if recorded.get("method").is_some() && recorded.get("id").is_some() {
                    let ids = if shape.starts_with('>') {
                        &mut play.calls
                    } else {
                        &mut play.requests
                    };
                    ids.insert(recorded["id"].to_string(), here["id"].clone());
                }
            }
            if shape == "> message" {
                break;
            }
        }
        self.play = Some(play);
        self.go(at, frame);
    }

    /// Answers what the recording does not have next from the one that has it. Between Turns
    /// that one is followed from there.
    fn aside(&mut self, kind: &str, frame: &Value) {
        let asks = self.cli == Cli::Grok && !self.sessions.trusts(&self.cwd);
        let base = (self.is("signed-out").then_some("signed-out"))
            .or((asks && kind == "initialize").then_some("trust"));
        let mut recordings = base
            .into_iter()
            .chain(OTHERS)
            .filter_map(|name| Recording::load(self.cli, name));
        let Some((at, recording)) =
            recordings.find_map(|recording| Some((recording.sent(kind, 0)?, recording)))
        else {
            return match self.cli {
                Cli::Claude => say(&claude::refusal(frame)),
                Cli::Codex if matches!(kind, "interrupt" | "steer") => {
                    say(&codex::error(frame, &format!("no active turn to {kind}")))
                }
                Cli::Codex if frame.get("id").is_some() => say(&codex::error(
                    frame,
                    &format!("fake-agent has no answer to {kind}"),
                )),
                Cli::Codex => {}
                _ if frame.get("id").is_some() => {
                    let why = format!("fake-agent has no answer to {kind}");
                    say(&acp::error(frame, &why));
                }
                _ => {}
            };
        };
        let mut play = self.play_from(recording, at);
        if kind == "thread/resume"
            && let Some(turn) = self.threads.last_turn(&self.conversation)
        {
            let usage = play.recording.lines[at..]
                .iter()
                .find_map(|line| match &line.what {
                    What::ToCondr(frame) => frame["params"]["turnId"].as_str(),
                    _ => None,
                });
            play.fill
                .bind_text(usage.expect("the last Turn's usage"), &turn);
        }
        let under_way = self.play.replace(play).filter(|_| self.busy);
        self.go(at, frame);
        if under_way.is_some() {
            self.play = under_way;
        }
    }

    /// Takes a frame as the recorded one at a line, and says what followed.
    fn go(&mut self, at: usize, frame: &Value) {
        let play = self.play.as_mut().expect("a recording to follow");
        let line = &play.recording.lines[at];
        let What::ToCli {
            kind,
            frame: recorded,
        } = &line.what
        else {
            unreachable!("only a frame it was sent is answered");
        };
        play.fill.behind = now().max(self.clock) - crate::replay::at(line.ms);
        learn(&mut play.fill, recorded, frame);
        if let (Some(recorded), Some(id)) = (recorded.get("id"), frame.get("id")) {
            play.calls.insert(recorded.to_string(), id.clone());
        }
        if kind == "message" {
            self.turn.clear();
            if self.cli.is_on_acp() {
                self.busy = true;
                self.prompted = Some(frame["id"].clone());
            }
        }
        self.turn.push((format!("> {kind}"), frame.clone()));
        if frame.get("method").is_none()
            && frame["type"] != "control_request"
            && frame["type"] != "user"
        {
            self.asked = None;
        }
        if let Some(record) = &mut play.record {
            record.reached(at, &mut play.fill);
        }
        play.next = at + 1;
        let with_turns = kind == "thread/resume" && frame["params"]["excludeTurns"] != true;
        self.say_on(false, with_turns);
    }

    /// Says what the recording has up to the next frame it was sent, or up to its end.
    fn say_on(&mut self, ending: bool, with_turns: bool) {
        let mut play = self.play.take().expect("a recording to follow");
        let ended = play.recording.told_to_end();
        let asked = self.turn.iter().rfind(|(shape, _)| shape.starts_with('>'));
        let loads = asked.is_some_and(|(shape, _)| shape == "> session/load");
        while let Some(line) = play.recording.lines.get(play.next)
            && let What::ToCondr(recorded) = &line.what
            && (ending || ended != Some(play.next))
        {
            let mut frame = play.fill.value(recorded);
            // Codex says so once, but in some recordings only after the first message.
            let started = frame["params"]["thread"]["id"].as_str();
            if started.is_some_and(|thread| self.threads.has(thread)) {
                play.next += 1;
                continue;
            }
            if frame["method"] == "thread/settings/updated"
                && !self.threads.tell(&mut frame["params"])
            {
                play.next += 1;
                continue;
            }
            // It told of its own conversation, not of the recorded one.
            if loads && acp::tells(&frame) {
                play.next += 1;
                continue;
            }
            // Condr answers sooner than the script did, which moves the recorded times: what has
            // begun has begun.
            if frame["method"] == "item/completed"
                && let Some((_, began)) = self.turn.iter().find(|(_, said)| {
                    said["method"] == "item/started"
                        && said["params"]["item"]["id"] == frame["params"]["item"]["id"]
                })
            {
                frame["params"]["item"]["startedAtMs"] =
                    began["params"]["item"]["startedAtMs"].clone();
            }
            self.clock = crate::replay::at(line.ms) + play.fill.behind;
            if self.cli != Cli::Claude {
                let id = recorded["id"].to_string();
                if recorded.get("method").is_none() {
                    frame["id"] = play.calls.get(&id).cloned().unwrap_or_default();
                } else if recorded.get("id").is_some() {
                    frame["id"] = play
                        .requests
                        .entry(id)
                        .or_insert_with(|| match &recorded["id"] {
                            Value::String(_) => (self.requests + 1).to_string().into(),
                            _ => self.requests.into(),
                        })
                        .clone();
                    self.requests += 1;
                }
            }
            if self.cli.is_on_acp() {
                if let Some(session) = frame["result"]["sessionId"].as_str() {
                    self.conversation = session.to_owned();
                }
                acp::set(&mut frame, &self.settings);
                self.sessions.keep(&frame);
                let answers = |id: &mut Value| frame["method"].is_null() && *id == frame["id"];
                if self.prompted.take_if(answers).is_some() {
                    self.busy = false;
                }
            }
            if self.cli == Cli::Codex {
                if recorded["method"] == "serverRequest/resolved" {
                    let id = play
                        .requests
                        .get(&recorded["params"]["requestId"].to_string());
                    frame["params"]["requestId"] = id.cloned().unwrap_or_default();
                    self.asked = None;
                }
                if frame["result"]["thread"].is_object() {
                    self.conversation = frame["result"]["thread"]["id"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned();
                    self.threads
                        .opened(&self.conversation, &mut frame["result"], with_turns);
                }
                if frame["result"]["config"].is_object() {
                    frame["result"]["config"]["projects"] = codex::projects(&self.config);
                }
                self.threads.keep(&frame);
            }
            if let Some(session) = frame["session_id"].as_str() {
                self.conversation = session.to_owned();
            }
            if frame["type"] == "control_request" {
                self.asked = Some(frame["request_id"].clone());
            } else if frame.get("method").is_some() && frame.get("id").is_some() {
                self.asked = Some(frame["id"].clone());
            } else if frame["type"] == "control_cancel_request" {
                self.asked = None;
            }
            self.busy = self
                .cli
                .busy(&frame, Some(&self.conversation))
                .unwrap_or(self.busy);
            let unwanted = self.unwanted.as_array();
            if !unwanted.is_some_and(|unwanted| unwanted.contains(&frame["method"])) {
                say(&frame);
            }
            // By its recorded shape, whatever word stands in its place.
            self.turn.push((self.shape(recorded), frame));
            if let Some(record) = &mut play.record {
                record.reached(play.next, &mut play.fill);
            }
            play.next += 1;
        }
        if (ending || !self.busy)
            && let Some(record) = &mut play.record
        {
            record.rest(&mut play.fill);
        }
        self.play = Some(play);
    }

    fn shape(&self, frame: &Value) -> String {
        match self.cli {
            Cli::Claude => claude::shape(frame),
            Cli::Codex => codex::shape(frame),
            _ => acp::shape(frame),
        }
    }

    fn end_as_gone(&mut self, frame: &Value) {
        let recording = self.recording("gone");
        let play = self.play_from(recording, 1);
        self.play = Some(play);
        self.go(1, frame);
        let play = self.play.as_mut().expect("just set");
        if let Some(What::Exit { code, stderr }) =
            play.recording.lines.last().map(|line| &line.what)
        {
            eprint!("{}", play.fill.text(stderr));
            leave(*code);
        }
    }

    /// SIGTERM: Codex alone says nothing more, and not that it was a signal.
    #[cfg(unix)]
    pub fn terminate(&mut self) -> ! {
        if self.cli == Cli::Codex {
            leave(0);
        }
        self.finish();
        leave(if self.cli == Cli::Antigravity { 0 } else { 143 })
    }

    /// Its input ended.
    pub fn end(&mut self) -> ! {
        self.finish();
        match self
            .play
            .as_ref()
            .and_then(|play| play.recording.lines.last())
            .map(|line| &line.what)
        {
            Some(What::Exit { code, .. }) => leave(*code),
            _ => leave(0),
        }
    }

    fn finish(&mut self) {
        if self.play.is_some() {
            self.say_on(true, false);
        }
        if let Some(running) = &self.running {
            running.end();
        }
    }
}

/// The words of a message.
fn text(frame: &Value) -> String {
    let content = if frame["type"] == "user" {
        &frame["message"]["content"]
    } else if frame["method"] == "session/prompt" {
        &frame["params"]["prompt"]
    } else {
        &frame["params"]["input"]
    };
    let words = |part: &Value| part["text"].as_str().map(str::to_owned);
    match content {
        Value::String(text) => text.clone(),
        parts => parts
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(words)
            .collect::<Vec<_>>()
            .join("\n"),
    }
}

/// Learns from a recorded frame what stands in its place here. The parts of two messages do
/// not match one by one, so of those only the words count.
fn learn(fill: &mut Fill, recorded: &Value, here: &Value) {
    let (words, spoken) = (text(recorded), text(here));
    if words.is_empty() {
        return fill.bind(recorded, here);
    }
    let mut recorded = recorded.clone();
    recorded["message"].take();
    for words in ["input", "prompt"] {
        recorded["params"][words].take();
    }
    fill.bind(&recorded, here);
    fill.bind_text(&words, &spoken);
}

fn say(frame: &Value) {
    say_text(&frame.to_string());
}

fn say_text(line: &str) {
    if IN_TERMINAL.load(Ordering::Relaxed) {
        return;
    }
    let mut out = std::io::stdout().lock();
    // Nobody reads any more, which ends the CLIs too.
    if writeln!(out, "{line}").and_then(|()| out.flush()).is_err() {
        note(json!({ "failed": "its output is closed" }));
        leave(1);
    }
}
