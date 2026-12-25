//! The adapter against what the real Codex said, and how it was answered:
//! `tests/chat_recordings/codex/` (ADR 0115). `by_hand` has what no recording has.

mod by_hand;
#[cfg(unix)]
mod process;
mod scenarios;
mod schema;
#[cfg(feature = "fake-agent")]
mod stand_in;

use super::super::adapter::{Adapter as _, Conversation as Which, Event, Message, Output, Part};
use super::super::adapter::{Settings, Start};
use super::super::conversation::Conversation;
use super::AppServer;
use condr_core::AgentKind;
use condr_core::chat::{
    ChatOffer, ChatProblem, ContextUse, Entry, EntryContent, EntryId, EntryStatus, Marker,
    MessageId, MessagePart, RequestAnswer, RequestContent, RequestKind, RequestOutcome,
    RequestState, TodoItem, TodoStatus, ToolDiff, Turn, TurnOutcome, UserMessage, plain_text,
    summary_line,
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

/// A Chat as far as an adapter can tell: it keeps what the adapter says, and holds it to what
/// every adapter owes the Server.
struct Chat {
    adapter: AppServer,
    conversation: Conversation,
    /// What the adapter wrote and nobody answered yet.
    lines: VecDeque<Value>,
    /// The requests that are answered at once, in the same way for every test.
    aside: Vec<Value>,
    /// A process answers, and those too.
    piped: bool,
    /// All that the adapter wrote.
    said: Vec<Value>,
    events: Vec<Event>,
    ready: bool,
    loaded: bool,
    background: bool,
    problem: Option<ChatProblem>,
    session: Option<String>,
    title: Option<String>,
    offer: ChatOffer,
    settings: Settings,
    context: Option<ContextUse>,
    todo: Vec<TodoItem>,
    undelivered: Vec<MessageId>,
    /// Those sent into the Turn under way, and into Turns that are over.
    steered: Vec<MessageId>,
    taken: Vec<MessageId>,
    turn: Option<condr_core::chat::TurnId>,
    /// Which of the recorded ids are others here.
    words: Vec<(String, String)>,
    calls: HashMap<String, Value>,
    /// The folders Codex knows.
    projects: Value,
}

fn adapter(conversation: Which, load: bool) -> AppServer {
    AppServer::new(
        AgentKind::Codex.spec(),
        Start {
            directory: WORK.into(),
            conversation,
            load,
            settings: Settings::default(),
        },
    )
}

impl Chat {
    /// The process runs, and nothing is said yet.
    fn new(adapter: AppServer) -> Self {
        let mut chat = Self {
            adapter,
            conversation: Conversation::new(1),
            lines: VecDeque::new(),
            aside: Vec::new(),
            piped: false,
            said: Vec::new(),
            events: Vec::new(),
            ready: false,
            loaded: false,
            background: false,
            problem: None,
            session: None,
            title: None,
            offer: ChatOffer::default(),
            settings: Settings::default(),
            context: None,
            todo: Vec::new(),
            undelivered: Vec::new(),
            steered: Vec::new(),
            taken: Vec::new(),
            turn: None,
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
            self.events.push(event.clone());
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

    fn keep(&mut self, event: Event) {
        match event {
            Event::Ready => self.ready = true,
            Event::Loaded => {
                assert!(
                    !self.ready,
                    "what was said before comes before anything else"
                );
                self.loaded = true;
            }
            Event::Problem(problem) => self.problem = Some(problem),
            Event::Session(session) => self.session = Some(session),
            Event::Title(title) => self.title = Some(title),
            Event::Offer(offer) => self.offer = offer,
            Event::Settings(settings) => self.settings = settings,
            Event::Context(context) => self.context = Some(context),
            Event::Todo(items) => self.todo = items,
            Event::TurnStarted { id, message, at } => {
                assert_eq!(self.turn, None, "one Turn at a time");
                self.turn = Some(id.clone());
                self.conversation.put_turn(Turn {
                    id: id.clone(),
                    message,
                    sender: None,
                    started_at: at,
                    ended_at: None,
                    outcome: TurnOutcome::Running,
                    detail: None,
                    cut_by_restart: false,
                });
                if let Some(message) = message {
                    self.conversation
                        .edit(&EntryId::new(message.to_string()), |entry| {
                            entry.turn = Some(id);
                        });
                }
            }
            Event::TurnEnded {
                id,
                outcome,
                detail,
                at,
            } => {
                assert_eq!(self.turn.take(), Some(id.clone()));
                self.taken.append(&mut self.steered);
                self.conversation.end_turn(&id, outcome, detail, at);
            }
            Event::Put(entry) => {
                let empty = matches!(&entry.content,
                    EntryContent::Thought { text } | EntryContent::Answer { text } if text.is_empty());
                assert!(!entry.summary.is_empty() && !empty, "{entry:?}");
                self.conversation.put(*entry);
            }
            Event::Append { id, text } => {
                assert!(self.conversation.entry(&id).is_some(), "{id} was never put");
                self.conversation.append(&id, &text);
            }
            Event::Undelivered(message) => {
                let gone = self.taken.contains(&message);
                assert!(!gone, "its Turn's end said that the Agent had it");
                self.undelivered.push(message);
            }
            Event::Background(on) => self.background = on,
        }
    }

    fn send(&mut self, message: Message, steer: bool) {
        let parts: Vec<MessagePart> = message
            .parts
            .iter()
            .enumerate()
            .map(|(index, part)| match part {
                Part::Text(text) => MessagePart::Text(text.clone()),
                Part::File { path, .. } => MessagePart::Text(path.clone()),
                Part::Image { mime, base64 } => MessagePart::Image(condr_core::chat::ChatImage {
                    id: index.to_string(),
                    mime: mime.clone(),
                    name: None,
                    bytes: base64.len() as u64 / 4 * 3,
                }),
            })
            .collect();
        self.conversation.put(Entry {
            id: EntryId::new(message.id.to_string()),
            order: 0,
            turn: self.turn.clone().filter(|_| steer),
            parent: None,
            at: None,
            ended_at: None,
            status: EntryStatus::Completed,
            summary: summary_line(&plain_text(&parts)),
            cut: None,
            content: EntryContent::User(UserMessage {
                id: Some(message.id),
                sender: None,
                parts,
                steered: steer,
                unconfirmed: false,
            }),
        });
        self.steered.extend(steer.then_some(message.id));
        self.run(|adapter, out| adapter.send(message, steer, out));
    }

    fn say(&mut self, text: &str) -> MessageId {
        let message = message(text);
        let id = message.id;
        self.send(message, false);
        id
    }

    fn waiting(&self) -> Option<&Entry> {
        self.conversation
            .entries()
            .find(|entry| entry.request().is_some_and(RequestContent::is_waiting))
    }

    /// Answers the Request that waits, and closes its Entry.
    fn answer(&mut self, answer: RequestAnswer) {
        let id = self.waiting().expect("a Request waits").id.clone();
        self.run(|adapter, out| adapter.answer(&id, &answer, out));
        self.conversation.edit(&id, |entry| {
            entry.status = EntryStatus::Completed;
            let EntryContent::Request(request) = &mut entry.content else {
                unreachable!();
            };
            let outcome = match &answer {
                RequestAnswer::Allow => RequestOutcome::Allowed,
                RequestAnswer::Deny { .. } => RequestOutcome::Denied,
                RequestAnswer::Answers(_) => RequestOutcome::Answered,
                RequestAnswer::Option { id, .. } => {
                    let options = &request.options;
                    let chosen = options.iter().find(|option| option.id == *id).unwrap();
                    match chosen.meaning {
                        condr_core::chat::OptionMeaning::AllowAlways => {
                            RequestOutcome::AlwaysAllowed
                        }
                        meaning if meaning.allows() => RequestOutcome::Allowed,
                        _ => RequestOutcome::Denied,
                    }
                }
            };
            request.state = RequestState::Answered {
                outcome,
                by: None,
                text: String::new(),
            };
        });
    }

    fn option(&mut self, id: &str) {
        self.answer(RequestAnswer::Option {
            id: id.to_owned(),
            reason: None,
        });
    }

    /// The conversation in lines a person can check: a Turn and how it went, then what is in
    /// it, what a subagent did further in.
    fn shown(&self) -> String {
        let mut shown = String::new();
        let mut turn = None;
        for entry in self.conversation.entries() {
            if entry.turn != turn || turn.is_none() {
                turn.clone_from(&entry.turn);
                let of = turn.as_ref().and_then(|id| self.conversation.turn(id));
                shown += &match of {
                    Some(turn) => show_turn(turn),
                    None => "-- outside any Turn\n".to_owned(),
                };
            }
            if entry.parent.is_some() {
                shown += "    ";
            }
            shown += &format!("{}\n", show(entry));
        }
        shown
    }
}

fn show_turn(turn: &Turn) -> String {
    let by = match turn.message {
        Some(_) => "",
        None => " by itself",
    };
    let detail = turn.detail.as_ref().map(|detail| format!(": {detail}"));
    let detail = detail.unwrap_or_default();
    format!("-- {:?}{by}{detail}\n", turn.outcome)
}

fn line(text: &str) -> String {
    text.trim_end().replace('\n', "/")
}

fn show(entry: &Entry) -> String {
    let text = match &entry.content {
        EntryContent::User(user) => {
            let how = if user.steered { "steers" } else { "says" };
            let parts: Vec<String> = user
                .parts
                .iter()
                .map(|part| match part {
                    MessagePart::Text(text) => line(text),
                    MessagePart::Image(image) => format!("[{} {}]", image.mime, image.bytes),
                    other => format!("{other:?}"),
                })
                .collect();
            return format!("user {how}: {}", parts.join(" "));
        }
        EntryContent::Answer { text } => format!("answer: {}", line(text)),
        EntryContent::Thought { text } => format!("thought: {}", line(text)),
        EntryContent::Tool(tool) => {
            let mut said = format!("{:?} {}: {}", tool.category, tool.name, tool.title);
            for diff in &tool.diffs {
                said += &show_diff(diff);
            }
            if !tool.output.is_empty() {
                said += &format!(" -> {}", line(&tool.output));
            }
            for image in &tool.images {
                said += &format!(" [{} {}]", image.mime, image.bytes);
            }
            if let Some(code) = tool.exit_code {
                said += &format!(" ({code})");
            }
            said
        }
        EntryContent::Todo(items) => {
            let items: Vec<String> = items
                .iter()
                .map(|item| {
                    let mark = match item.status {
                        TodoStatus::Pending => ' ',
                        TodoStatus::Running => '>',
                        TodoStatus::Completed => 'x',
                    };
                    format!("[{mark}] {}", item.text)
                })
                .collect();
            format!("to do: {}", items.join(" "))
        }
        EntryContent::Marker(Marker { kind, text, .. }) => {
            format!("marker {kind:?}: {}", line(text))
        }
        EntryContent::Request(request) => show_request(request),
        EntryContent::Unknown { kind } => format!("unknown {kind}"),
    };
    match entry.status {
        EntryStatus::Completed => text,
        status => format!("{text} ({status:?})"),
    }
}

fn show_diff(diff: &ToolDiff) -> String {
    let from = diff.old_path.as_ref().map(|old| format!("{old} -> "));
    format!(
        " {{{:?} {}{} +{} -{}}}",
        diff.status,
        from.unwrap_or_default(),
        diff.path,
        diff.stat.added,
        diff.stat.deleted
    )
}

fn show_request(request: &RequestContent) -> String {
    let state = match &request.state {
        RequestState::Waiting => "waits".to_owned(),
        RequestState::Withdrawn => "withdrawn".to_owned(),
        RequestState::Unsupported => "unsupported".to_owned(),
        RequestState::Answered { outcome, text, .. } if text.is_empty() => format!("{outcome:?}"),
        RequestState::Answered { outcome, text, .. } => format!("{outcome:?} {text}"),
    };
    let asks = match &request.kind {
        RequestKind::Permission {
            category,
            tool,
            title,
            reason,
            diffs,
            ..
        } => {
            let diffs: String = diffs.iter().map(show_diff).collect();
            let reason = reason.as_ref().map(|reason| format!(", \"{reason}\""));
            let reason = reason.unwrap_or_default();
            format!("may {category:?} {tool}: {title}{diffs}{reason}")
        }
        RequestKind::Question { questions, .. } => {
            let questions: Vec<String> = questions
                .iter()
                .map(|question| {
                    let options: Vec<&str> = question
                        .options
                        .iter()
                        .map(|option| option.label.as_str())
                        .collect();
                    let own = if question.own_words { ", or" } else { "" };
                    let secret = if question.secret { " (secret)" } else { "" };
                    format!("{} [{}{own}]{secret}", question.text, options.join(", "))
                })
                .collect();
            format!("asks {}", questions.join(" "))
        }
        RequestKind::PlanReview { plan } => format!("plans {}", line(plan)),
        RequestKind::Unknown => "asks something unknown".to_owned(),
    };
    format!("{asks} = {state}")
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
                .end_turn(&turn, TurnOutcome::Lost, None, None);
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
