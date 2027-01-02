//! The adapter against what the real Codex said, and how it was answered:
//! `tests/chat_recordings/codex/` (ADR 0115). `by_hand` has what no recording has.

mod by_hand;
#[cfg(unix)]
mod process;
mod scenarios;
mod schema;
#[cfg(feature = "fake-agent")]
mod stand_in;

use super::super::adapter::{Adapter as _, Event, Message, Output, Part, StartFrom as Which};
use super::super::adapter::{ImageSource, Settings, Start};
use super::super::kept::{Kept, line, show, show_turn};
use super::AppServer;
use condr_core::AgentKind;
use condr_core::chat::{
    ContextUse, Entry, EntryContent, EntryId, EntryStatus, MessageId, RequestAnswer, RequestKind,
    TurnOutcome,
};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::path::Path;

const WORK: &str = "/condr-chat/work";

fn recorded(file: &str) -> Vec<Value> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/chat_recordings/codex")
        .join(file);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path:?}: {error}"));
    text.lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

/// The answer a recording has to the first request of this method.
fn answer_to(recording: &str, method: &str) -> Value {
    let lines = recorded(recording);
    let frames = || lines.iter().map(|line| &line["frame"]);
    let asked = frames()
        .find(|frame| frame["method"] == method)
        .unwrap_or_else(|| panic!("{recording} has no {method}"));
    let answer = |frame: &&Value| frame["id"] == asked["id"] && frame["method"].is_null();
    frames().find(answer).unwrap()["result"].clone()
}

fn message(text: &str) -> Message {
    Message {
        id: MessageId::from_uuid(uuid::Uuid::now_v7()),
        parts: vec![Part::Text(text.to_owned())],
        literal: false,
    }
}

/// A Chat as far as an adapter can tell.
struct Chat {
    adapter: AppServer,
    kept: Kept,
    /// What the adapter wrote and nobody answered yet.
    lines: VecDeque<Value>,
    /// The requests that are answered at once, in the same way for every test.
    aside: Vec<Value>,
    /// A process answers, and those too.
    piped: bool,
    /// All that the adapter wrote.
    said: Vec<Value>,
    /// Which of the recorded ids are others here.
    words: Vec<(String, String)>,
    calls: HashMap<String, Value>,
    /// The folders Codex knows.
    projects: Value,
}

fn adapter(conversation: Which, load: bool) -> AppServer {
    AppServer::new(
        AgentKind::Codex.chat().unwrap(),
        Start {
            directory: WORK.into(),
            conversation,
            load,
            settings: Settings::default(),
            until: None,
            trusted: false,
        },
    )
}

impl std::ops::Deref for Chat {
    type Target = Kept;

    fn deref(&self) -> &Kept {
        &self.kept
    }
}

impl std::ops::DerefMut for Chat {
    fn deref_mut(&mut self) -> &mut Kept {
        &mut self.kept
    }
}

impl Chat {
    /// The process runs, and nothing is said yet.
    fn new(adapter: AppServer) -> Self {
        let mut chat = Self {
            adapter,
            kept: Kept::new(),
            lines: VecDeque::new(),
            aside: Vec::new(),
            piped: false,
            said: Vec::new(),
            words: Vec::new(),
            calls: HashMap::new(),
            projects: json!({ WORK: { "trust_level": "trusted" } }),
        };
        chat.run(|adapter, out| adapter.begin(out));
        chat
    }

    /// The same up to where it asks for its thread, with the recorded answers.
    fn open(adapter: AppServer) -> Self {
        let mut chat = Self::new(adapter);
        chat.shake_hands();
        chat
    }

    fn shake_hands(&mut self) {
        self.reply("initialize", answer_to("answer.jsonl", "initialize"));
        assert_eq!(self.next(), json!({ "method": "initialized" }));
        self.reply("account/read", answer_to("answer.jsonl", "account/read"));
    }

    /// A Chat with a new conversation, ready for its first message.
    fn started() -> Self {
        let mut chat = Self::open(adapter(Which::New("ours".into()), false));
        chat.reply("thread/start", answer_to("answer.jsonl", "thread/start"));
        assert!(chat.ready);
        chat
    }

    /// Another process for the same Chat.
    fn restart(&mut self, new: AppServer) {
        self.adapter = new;
        (self.ready, self.loaded) = (false, false);
        self.lines.clear();
        self.run(|adapter, out| adapter.begin(out));
        self.shake_hands();
    }

    fn next(&mut self) -> Value {
        self.lines
            .pop_front()
            .expect("the adapter has something to say")
    }

    /// Answers the adapter's next line, a request of this method.
    fn reply(&mut self, method: &str, result: Value) {
        let asked = self.next();
        assert_eq!(asked["method"], method);
        self.receive(json!({ "id": asked["id"], "result": result }));
    }

    fn refuse(&mut self, method: &str, error: &str) {
        let asked = self.next();
        assert_eq!(asked["method"], method);
        self.receive(json!({ "id": asked["id"], "error": { "code": -32600, "message": error } }));
    }

    fn receive(&mut self, frame: Value) {
        self.run(|adapter, out| adapter.receive(frame, out));
    }

    fn tell(&mut self, method: &str, params: Value) {
        self.receive(json!({ "method": method, "params": params }));
    }

    fn run(&mut self, act: impl FnOnce(&mut AppServer, &mut Output)) {
        let mut out = Output::default();
        act(&mut self.adapter, &mut out);
        for event in out.events {
            self.keep(event);
        }
        for line in out.lines {
            let line: Value = serde_json::from_str(&line).unwrap();
            self.said.push(line.clone());
            let result = match line["method"].as_str() {
                _ if self.piped => {
                    self.lines.push_back(line);
                    continue;
                }
                Some("config/read") => json!({ "config": { "projects": self.projects } }),
                Some("model/list" | "skills/list") => {
                    answer_to("commands.jsonl", line["method"].as_str().unwrap())
                }
                Some("thread/settings/update" | "thread/goal/set") => json!({}),
                _ => {
                    self.lines.push_back(line);
                    continue;
                }
            };
            let answer = json!({ "id": line["id"], "result": result });
            self.aside.push(line);
            self.receive(answer);
        }
    }

    fn send(&mut self, message: Message, steer: bool) {
        self.kept.send(&message, steer);
        self.run(|adapter, out| adapter.send(message, steer, out));
    }

    fn say(&mut self, text: &str) -> MessageId {
        let message = message(text);
        let id = message.id;
        self.send(message, false);
        id
    }

    /// Answers the Request that waits, and closes its Entry.
    fn answer(&mut self, answer: RequestAnswer) {
        let id = self.waiting().expect("a Request waits").id.clone();
        self.run(|adapter, out| adapter.answer(&id, &answer, out));
        self.kept.answer(&id, &answer);
    }

    fn option(&mut self, id: &str) {
        self.answer(RequestAnswer::Option {
            id: id.to_owned(),
            reason: None,
        });
    }
}

/// Plays a recording: the test stands where its script stood, and makes the adapter send what
/// that sent. A Chat for each conversation.
fn replay(name: &str) -> Vec<Chat> {
    let lines = recorded(&format!("{name}.jsonl"));
    let mut chats: Vec<Chat> = Vec::new();
    let mut fresh = true;
    for (at, line) in lines.iter().enumerate() {
        if line["process"] == "start" {
            fresh = true;
        }
        if line["process"] == "exit"
            && let Some(chat) = chats.last_mut()
            && let Some(turn) = chat.turn.take()
        {
            chat.conversation
                .end_turn(&turn, TurnOutcome::Lost, None, None, &[]);
        }
        let mut frame = line["frame"].clone();
        let method = frame["method"].as_str().unwrap_or_default().to_owned();
        if line["to"] == "condr" {
            let Some(chat) = chats
                .last_mut()
                .filter(|chat| !fresh || chat.waits_for(&frame))
            else {
                continue;
            };
            chat.hear(frame);
            continue;
        }
        match method.as_str() {
            _ if line["to"] != "cli" => {}
            // `Chat::open` did all of these.
            "initialize"
            | "initialized"
            | "account/read"
            | "model/list"
            | "skills/list"
            | "permissionProfile/list" => {}
            // Whatever set it, it is there: a Chat sets none.
            "thread/goal/set" => {}
            "thread/start" => {
                fresh = false;
                chats.push(Chat::open(adapter(Which::New("ours".into()), false)));
                chats.last_mut().unwrap().sent(&frame);
            }
            "thread/resume" => {
                fresh = false;
                let thread = frame["params"]["threadId"].as_str().unwrap().to_owned();
                let known = chats
                    .iter()
                    .position(|chat| chat.session.as_ref() == Some(&thread) && name != "held");
                let adapter = adapter(Which::Resume(thread), false);
                match known {
                    Some(chat) => chats[chat].restart(adapter),
                    None => chats.push(Chat::open(adapter)),
                }
                chats.last_mut().unwrap().sent(&frame);
            }
            _ => {
                let chat = chats.last_mut().expect("a conversation");
                let after = lines[at + 1..].iter().find(|line| line["to"] == "cli");
                let after = after.map(|line| &line["frame"]);
                chat.act(&mut frame, after);
                chat.sent(&frame);
            }
        }
    }
    for chat in &chats {
        assert!(chat.lines.is_empty(), "{name} sent no {:?}", chat.lines);
    }
    chats
}

/// The one conversation of a recording.
fn played(name: &str) -> Chat {
    let mut chats = replay(name);
    assert_eq!(chats.len(), 1);
    chats.remove(0)
}

impl Chat {
    /// Whether a frame answers what this Chat still waits for.
    fn waits_for(&self, frame: &Value) -> bool {
        frame["method"].is_null() && self.calls.contains_key(&frame["id"].to_string())
    }

    /// Takes a recorded frame, as one of this conversation's own.
    fn hear(&mut self, frame: Value) {
        let method = frame["method"].as_str().unwrap_or_default();
        if super::NOT_READ.contains(&method) {
            return;
        }
        let mut text = frame.to_string();
        for (recorded, here) in &self.words {
            text = text.replace(recorded, here);
        }
        let mut frame: Value = serde_json::from_str(&text).unwrap();
        if method.is_empty() {
            let Some(id) = self.calls.remove(&frame["id"].to_string()) else {
                return;
            };
            frame["id"] = id;
        }
        self.receive(frame);
    }

    /// Does what made the recording's script send `frame`, unless the adapter has done it by
    /// itself already.
    fn act(&mut self, frame: &mut Value, after: Option<&Value>) {
        let method = frame["method"].as_str().unwrap_or_default().to_owned();
        if !method.is_empty() && self.lines.front().is_some_and(|l| l["method"] == method) {
            return;
        }
        let params = &frame["params"];
        match method.as_str() {
            "turn/start" | "turn/steer" => {
                let mode = params["collaborationMode"]["mode"].as_str();
                let settings = Settings {
                    mode: mode.filter(|mode| *mode == "plan").map(str::to_owned),
                    model: params["model"].as_str().map(str::to_owned),
                    effort: params["effort"].as_str().map(str::to_owned),
                    ..Settings::default()
                };
                if settings != Settings::default() {
                    self.run(|adapter, out| adapter.change(&settings, out));
                }
                // The script's own words for what a Chat says when a plan is approved.
                if mode == Some("default") {
                    let said = params["input"][0]["text"].as_str().unwrap().to_owned();
                    self.words.push((said, super::CARRY_OUT.to_owned()));
                    return self.answer(RequestAnswer::Allow);
                }
                let id = params["clientUserMessageId"].as_str().unwrap().parse();
                let mut message = Message {
                    id: id.unwrap(),
                    parts: Vec::new(),
                    literal: false,
                };
                let skill = params["input"].as_array().unwrap().iter();
                let mut skill = skill.filter(|input| input["type"] == "skill");
                let skill = skill.next().map(|input| input["name"].as_str().unwrap());
                let skill = skill.map(str::to_owned);
                for input in frame["params"]["input"].as_array_mut().unwrap() {
                    if let Some(url) = input["url"].as_str() {
                        let (mime, base64) = url[5..].split_once(";base64,").unwrap();
                        message.parts.push(Part::Image {
                            mime: mime.to_owned(),
                            base64: base64.to_owned(),
                        });
                    } else if let Some(text) = input["text"].as_str() {
                        // Called by its name, which the script left out.
                        let text = match &skill {
                            Some(skill) => format!("/{skill} {text}"),
                            None => text.to_owned(),
                        };
                        message.parts.push(Part::Text(text.clone()));
                        input["text"] = json!(text);
                    }
                }
                self.send(message, method == "turn/steer");
            }
            "review/start" => {
                let target = params["target"]["instructions"].as_str().unwrap();
                self.say(&format!("/review {target}"));
            }
            "thread/compact/start" => {
                self.say("/compact");
            }
            "turn/interrupt" => self.run(|adapter, out| adapter.interrupt(out)),
            "thread/backgroundTerminals/list" => {
                let step = self.background[0].entry.clone();
                self.run(|adapter, out| adapter.stop_step(&step, out));
            }
            "" if frame["result"]["answers"].is_object() => {
                let answers = frame["result"]["answers"].as_object().unwrap();
                let answers = answers.iter().map(|(id, answer)| {
                    let given = serde_json::from_value(answer["answers"].clone());
                    (id.clone(), given.unwrap())
                });
                self.answer(RequestAnswer::Answers(answers.collect()));
            }
            "" => match &frame["result"]["decision"] {
                Value::String(decision) if decision == "accept" => {
                    self.answer(RequestAnswer::Allow);
                }
                Value::String(decision) if decision == "decline" => {
                    let steered = after.filter(|after| after["method"] == "turn/steer");
                    let reason = steered.and_then(|after| {
                        let said = after["params"]["input"][0]["text"].as_str()?;
                        Some(said.to_owned())
                    });
                    self.answer(RequestAnswer::Deny { reason });
                }
                Value::String(decision) => self.option(decision),
                decision => self.option(decision.as_object().unwrap().keys().next().unwrap()),
            },
            other => panic!("no recording has {other}"),
        }
    }

    /// The adapter's next line is this one, but for what this adapter does in another way.
    fn sent(&mut self, recorded: &Value) {
        let here = self.next();
        let mut recorded = recorded.clone();
        if let Some(id) = here.get("id").filter(|_| here["method"].is_string()) {
            self.calls.insert(recorded["id"].to_string(), id.clone());
            recorded["id"] = id.clone();
        }
        // It changes them in a request of its own.
        if let Some(params) = recorded.get_mut("params").and_then(Value::as_object_mut) {
            for setting in ["model", "effort", "approvalPolicy", "sandboxPolicy"] {
                params.remove(setting);
            }
            params.remove("collaborationMode");
        }
        if recorded["method"] == "turn/interrupt" {
            recorded["params"]["turnId"] = json!("");
        }
        // One the adapter made up.
        let message = |frame: &Value| {
            let id = frame["params"]["clientUserMessageId"].as_str();
            id.map(str::to_owned)
        };
        if let (Some(theirs), Some(ours)) = (message(&recorded), message(&here))
            && theirs != ours
        {
            self.words.push((theirs, ours));
        }
        let mut text = recorded.to_string();
        for (recorded, here) in &self.words {
            text = text.replace(recorded, here);
        }
        assert_eq!(here, serde_json::from_str::<Value>(&text).unwrap());
    }

    /// Reads a recording's conversation again, from what Codex kept of it.
    fn load(name: &str, words: &[(String, String)]) -> Self {
        let record = Record::read(name, words);
        let thread = record.lines[0]["result"]["data"][0]["id"].as_str().unwrap();
        let mut chat = Self::open(adapter(Which::Resume(thread.to_owned()), true));
        record.answer(&mut chat);
        chat.reply("thread/resume", answer_to("resume.jsonl", "thread/resume"));
        assert!(chat.loaded && chat.ready);
        chat
    }
}

/// What Codex keeps of a recording's conversation, given two at a time.
struct Record {
    lines: Vec<Value>,
    /// One from before items had a list of their own.
    old: bool,
}

impl Record {
    /// `words` are those of the Chat that played the recording.
    fn read(name: &str, words: &[(String, String)]) -> Self {
        let line = |line: Value| {
            let mut text = line.to_string();
            for (recorded, here) in words {
                text = text.replace(recorded, here);
            }
            serde_json::from_str(&text).unwrap()
        };
        let lines = recorded(&format!("{name}.record/answers.jsonl"));
        Self {
            lines: lines.into_iter().map(line).collect(),
            old: false,
        }
    }

    /// Answers the lists the adapter asks for, until it asks for something else.
    fn answer(&self, chat: &mut Chat) {
        while let Some(line) = chat.lines.pop_front_if(|line| {
            line["method"]
                .as_str()
                .is_some_and(|method| method.ends_with("/list"))
        }) {
            let answer = match self.list(line["method"].as_str().unwrap(), &line["params"]) {
                Ok(result) => json!({ "id": line["id"], "result": result }),
                Err(message) => json!({ "id": line["id"], "error": { "message": message } }),
            };
            chat.receive(answer);
        }
    }

    fn all(&self, method: &str, thread: &Value) -> Vec<Value> {
        let line = self
            .lines
            .iter()
            .find(|line| line["method"] == method && line["params"]["threadId"] == *thread);
        let data = line.map(|line| line["result"]["data"].as_array().unwrap().clone());
        data.unwrap_or_default()
    }

    fn list(&self, method: &str, params: &Value) -> Result<Value, String> {
        assert_eq!(params["sortDirection"], "asc");
        if self.old && method == "thread/items/list" {
            return Err("thread history is not paginated".to_owned());
        }
        let mut all = self.all(method, &params["threadId"]);
        let turn = &params["turnId"];
        all.retain(|entry| turn.is_null() || entry["turnId"] == *turn);
        if method == "thread/turns/list" {
            let items = self.all("thread/items/list", &params["threadId"]);
            for turn in &mut all {
                let own = items.iter().filter(|item| item["turnId"] == turn["id"]);
                let own: Vec<Value> = own.map(|item| item["item"].clone()).collect();
                turn["items"] = match params["itemsView"].as_str() {
                    Some("full") => json!(own),
                    Some("notLoaded") => json!([]),
                    other => panic!("{other:?}"),
                };
            }
        }
        let from: usize = params["cursor"]
            .as_str()
            .map_or(0, |at| at.parse().unwrap());
        let to = all.len().min(from + 2);
        let next = (to < all.len()).then(|| to.to_string());
        Ok(json!({ "data": all[from..to], "nextCursor": next }))
    }
}

/// How a conversation read again differs from what the Chat saw, by its lines.
fn differences(live: &Chat, loaded: &Chat) -> Vec<String> {
    let mut found = Vec::new();
    let turns = |chat: &Chat| -> Vec<(String, String)> {
        let turns = chat.conversation.turns();
        turns
            .map(|turn| {
                (
                    turn.id.as_str().to_owned(),
                    show_turn(turn).trim_end().to_owned(),
                )
            })
            .collect()
    };
    // A subagent's beside its call, which is where they are drawn.
    let entries = |chat: &Chat| -> Vec<(String, String)> {
        let mut entries: Vec<&Entry> = chat.conversation.entries().collect();
        let place = |id: &EntryId| entries.iter().position(|entry| entry.id == *id);
        let places: HashMap<EntryId, _> = entries
            .iter()
            .map(|entry| {
                let within = entry.parent.as_ref().and_then(place);
                (entry.id.clone(), (within.or(place(&entry.id)), within))
            })
            .collect();
        entries.sort_by_key(|entry| places[&entry.id]);
        let line = |entry: &Entry| (entry.id.as_str().to_owned(), show(entry));
        entries.into_iter().map(line).collect()
    };
    for (live, loaded) in [
        (turns(live), turns(loaded)),
        (entries(live), entries(loaded)),
    ] {
        for (id, line) in &live {
            match loaded.iter().find(|(known, _)| known == id) {
                None => found.push(format!("gone: {line}")),
                Some((_, now)) if now != line => found.push(format!("was: {line}, is: {now}")),
                _ => {}
            }
        }
        for (id, line) in &loaded {
            if live.iter().all(|(known, _)| known != id) {
                found.push(format!("new: {line}"));
            }
        }
        // What both have is in one order.
        let both = |one: &[(String, String)], other: &[(String, String)]| -> Vec<String> {
            let known = |id: &String| other.iter().any(|(known, _)| known == id);
            one.iter().map(|(id, _)| id.clone()).filter(known).collect()
        };
        assert_eq!(both(&live, &loaded), both(&loaded, &live));
    }
    for entry in loaded.conversation.entries() {
        if let Some(live) = live.conversation.entry(&entry.id) {
            assert_eq!(live.turn, entry.turn, "{live:?}");
            assert_eq!(live.parent, entry.parent, "{live:?}");
        }
    }
    found
}
