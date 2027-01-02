//! The adapter against what each Agent on ACP really said, and how it was answered:
//! `tests/chat_recordings/` (ADR 0115). `by_hand` has what no recording has.

mod by_hand;
#[cfg(unix)]
mod process;
mod scenarios;

use super::super::adapter::{Adapter as _, Event, Message, Output, Part, StartFrom as Which};
use super::super::adapter::{ImageSource, Settings, Start};
use super::super::kept::{Kept, line};
use super::Live;
use agent_client_protocol_schema::v1 as acp;
use condr_core::chat::{MessageId, RequestAnswer, TurnOutcome};
use condr_core::{AcpSpec, AgentKind, ChatProtocol};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};

const WORK: &str = "/condr-chat/work";

fn recordings(agent: AgentKind) -> PathBuf {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/chat_recordings");
    folder.join(agent.spec().executable)
}

fn recorded(agent: AgentKind, file: &str) -> Vec<Value> {
    let path = recordings(agent).join(file);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{path:?}: {error}"));
    text.lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

/// What an Agent that can do `can` answers first.
fn hello(can: Value) -> Value {
    json!({ "protocolVersion": 1, "agentCapabilities": can })
}

/// The answer a recording has to its first request of this method.
fn answer_to(agent: AgentKind, scenario: &str, method: &str) -> Value {
    let lines = recorded(agent, &format!("{scenario}.jsonl"));
    let frames = || lines.iter().map(|line| &line["frame"]);
    let asked = frames().find(|frame| frame["method"] == method);
    let asked = asked.unwrap_or_else(|| panic!("{scenario} has no {method}"));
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

/// Whether `whole` has all of `part`, but for empty lists, and maybe more fields.
fn is_within(part: &Value, whole: &Value) -> bool {
    match (part, whole) {
        (Value::Object(part), Value::Object(whole)) => part.iter().all(|(key, value)| {
            let same = whole.get(key);
            same.map_or(*value == json!([]), |same| is_within(value, same))
        }),
        _ => part == whole,
    }
}

/// A Chat as far as an adapter can tell.
struct Chat {
    adapter: Live,
    kept: Kept,
    /// What the adapter wrote and nobody answered yet.
    lines: VecDeque<Value>,
    /// The ids of the recording's requests here.
    calls: HashMap<String, Value>,
    /// What the Agent asked, by its id for it.
    asked: HashMap<String, String>,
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

fn spec(agent: AgentKind) -> &'static AcpSpec {
    match agent.chat().unwrap().protocol {
        ChatProtocol::Acp(spec) => spec,
        other => panic!("{other:?}"),
    }
}

fn live(agent: AgentKind, conversation: Which, load: bool) -> Live {
    Live::new(
        *spec(agent),
        agent.chat().unwrap(),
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

impl Chat {
    /// The process runs, and nothing is said yet.
    fn new(adapter: Live) -> Self {
        let mut chat = Self {
            adapter,
            kept: Kept::new(),
            lines: VecDeque::new(),
            calls: HashMap::new(),
            asked: HashMap::new(),
        };
        chat.run(|adapter, out| adapter.begin(out));
        chat
    }

    /// Another process for the same Chat.
    fn restart(&mut self, adapter: Live) {
        self.adapter = adapter;
        self.ready = false;
        self.lines.clear();
        self.run(|adapter, out| adapter.begin(out));
    }

    fn run(&mut self, act: impl FnOnce(&mut Live, &mut Output)) {
        let mut out = Output::default();
        act(&mut self.adapter, &mut out);
        for event in out.events {
            self.keep(event);
        }
        let lines = out.lines.iter();
        let lines: Vec<Value> = lines
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        for line in lines {
            self.is_official(&line);
            self.lines.push_back(line);
        }
    }

    /// The protocol's own types read the line and write all of it again: they pass over what
    /// they do not know, which is then gone.
    fn is_official(&self, line: &Value) {
        fn again<T: DeserializeOwned + Serialize>(value: &Value) -> Value {
            serde_json::to_value(serde_json::from_value::<T>(value.clone()).unwrap()).unwrap()
        }
        let (params, result) = (&line["params"], &line["result"]);
        if let Some(method) = line["method"].as_str() {
            let read = match method {
                "initialize" => again::<acp::InitializeRequest>(params),
                "session/new" => again::<acp::NewSessionRequest>(params),
                "session/load" => again::<acp::LoadSessionRequest>(params),
                "session/resume" => again::<acp::ResumeSessionRequest>(params),
                "session/prompt" => again::<acp::PromptRequest>(params),
                "session/cancel" => again::<acp::CancelNotification>(params),
                "session/set_mode" => again::<acp::SetSessionModeRequest>(params),
                "session/set_config_option" => again::<acp::SetSessionConfigOptionRequest>(params),
                // Older than these types, and Condr's own.
                "session/set_model" | "_condr/settle" | "_x.ai/suggestPrompt" => params.clone(),
                other => panic!("ACP has no {other}"),
            };
            assert!(is_within(params, &read), "{params} is read as {read}");
        } else if !result.is_null() {
            let read = match &*self.asked[&line["id"].to_string()] {
                "session/request_permission" => again::<acp::RequestPermissionResponse>(result),
                "elicitation/create" => again::<acp::CreateElicitationResponse>(result),
                own => {
                    assert!(own.starts_with("_x.ai/"), "{own} was answered");
                    result.clone()
                }
            };
            assert!(is_within(result, &read), "{result} is read as {read}");
        }
    }

    /// The Agent has said all it says of itself at the start: it answers what it does not know.
    fn settle(&mut self) {
        let settles = |line: &Value| line["method"] == "_condr/settle";
        if let Some(at) = self.lines.iter().position(settles) {
            let asked = self.lines.remove(at).unwrap();
            let error = json!({ "code": -32601, "message": "Method not found" });
            self.receive(json!({ "jsonrpc": "2.0", "id": asked["id"], "error": error }));
        }
    }

    fn next(&mut self) -> Value {
        self.settle();
        let next = self.lines.pop_front();
        next.expect("the adapter has something to say")
    }

    fn receive(&mut self, frame: Value) {
        if let (Some(method), Some(id)) = (frame["method"].as_str(), frame.get("id")) {
            self.asked.insert(id.to_string(), method.to_owned());
        }
        self.run(|adapter, out| adapter.receive(frame, out));
    }

    /// Answers the adapter's next line, a request of this method.
    fn reply(&mut self, method: &str, result: Value) -> Value {
        let asked = self.next();
        assert_eq!(asked["method"], method);
        self.receive(json!({ "jsonrpc": "2.0", "id": asked["id"], "result": result }));
        asked["params"].clone()
    }

    fn refuse(&mut self, method: &str, error: Value) {
        let asked = self.next();
        assert_eq!(asked["method"], method);
        self.receive(json!({ "jsonrpc": "2.0", "id": asked["id"], "error": error }));
    }

    fn send(&mut self, message: Message) {
        self.kept.send(&message, false);
        self.run(|adapter, out| adapter.send(message, false, out));
    }

    fn say(&mut self, text: &str) -> MessageId {
        let message = message(text);
        let id = message.id;
        self.send(message);
        id
    }

    /// Answers the Request that waits, and closes its Entry.
    fn answer(&mut self, answer: RequestAnswer) {
        let id = self.waiting().expect("a Request waits").id.clone();
        self.kept.answer(&id, &answer);
        self.run(|adapter, out| adapter.answer(&id, &answer, out));
    }

    /// Nothing is heard for a while.
    fn quiet(&mut self) {
        self.run(|adapter, out| adapter.quiet(out));
    }

    /// Takes a recorded frame, an answer as that to what was asked here.
    fn hear(&mut self, mut frame: Value) {
        if frame["method"].is_null() {
            let Some(id) = self.calls.remove(&frame["id"].to_string()) else {
                return;
            };
            frame["id"] = id;
        }
        self.receive(frame);
    }

    /// Does what made the recording's script send `frame`, unless the adapter has done it by
    /// itself already. `after` is what the script sent next.
    fn act(&mut self, frame: &Value, after: Option<&Value>) {
        self.settle();
        let method = frame["method"].as_str().unwrap_or_default();
        let written = |line: &Value| match method {
            "" => line["id"] == frame["id"],
            _ => line["method"] == method,
        };
        if self.lines.front().is_some_and(written) {
            return;
        }
        let params = &frame["params"];
        let result = &frame["result"];
        let texts = |value: &Value| -> Vec<String> {
            match value.as_array() {
                Some(values) => serde_json::from_value(values.clone().into()).unwrap(),
                None => vec![value.as_str().unwrap().to_owned()],
            }
        };
        let answers = |answers: &Value| {
            let answers = answers.as_object().unwrap().iter();
            RequestAnswer::Answers(
                answers
                    .map(|(id, answer)| (id.clone(), texts(answer)))
                    .collect(),
            )
        };
        match method {
            "_x.ai/suggestPrompt" => self.run(|adapter, out| adapter.suggest(out)),
            "session/prompt" => {
                let parts = params["prompt"].as_array().unwrap().iter();
                let parts = parts.map(|part| match part["type"].as_str().unwrap() {
                    "text" => Part::Text(part["text"].as_str().unwrap().to_owned()),
                    "image" => Part::Image {
                        mime: part["mimeType"].as_str().unwrap().to_owned(),
                        base64: part["data"].as_str().unwrap().to_owned(),
                    },
                    "resource_link" => Part::File {
                        path: part["name"].as_str().unwrap().to_owned(),
                        folder: false,
                    },
                    other => panic!("no recording has {other}"),
                });
                self.send(Message {
                    parts: parts.collect(),
                    ..message("")
                });
            }
            "session/set_config_option" => {
                let value = params["value"].as_str().map(str::to_owned);
                let mut settings = Settings::default();
                match params["configId"].as_str().unwrap() {
                    "mode" => settings.mode = value,
                    "model" => settings.model = value,
                    _ => settings.effort = value,
                }
                self.run(|adapter, out| adapter.change(&settings, out));
            }
            "session/set_mode" => {
                let mode = params["modeId"].as_str().map(str::to_owned);
                let settings = Settings {
                    mode,
                    ..Settings::default()
                };
                self.run(|adapter, out| adapter.change(&settings, out));
            }
            "session/cancel" => self.run(|adapter, out| adapter.interrupt(out)),
            "" if result["outcome"] == "trust" => self.run(|adapter, out| adapter.trust(out)),
            "" if result["action"] == "accept" => self.answer(answers(&result["content"])),
            "" if result["outcome"] == "accepted" => self.answer(answers(&result["answers"])),
            "" if result["outcome"] == "approved" => self.answer(RequestAnswer::Allow),
            "" if result["outcome"] == "cancelled" => {
                let reason = result["feedback"].as_str().map(str::to_owned);
                self.answer(RequestAnswer::Deny { reason });
            }
            "" => {
                let id = result["outcome"]["optionId"].as_str().unwrap().to_owned();
                // Denied, and why, which the script said next.
                let denies = id.starts_with("reject") || id == "deny";
                let reason = after.filter(|after| denies && after["method"] == "session/prompt");
                let reason = reason.map(|after| texts(&after["params"]["prompt"][0]["text"]));
                let reason = reason.map(|mut texts| texts.remove(0));
                self.answer(RequestAnswer::Option { id, reason });
            }
            other => panic!("no recording has {other}"),
        }
    }

    /// The adapter's next line is this one.
    fn sent(&mut self, recorded: &Value) {
        let here = self.next();
        let mut recorded = recorded.clone();
        if here["method"].is_string() && here["id"].is_number() {
            self.calls
                .insert(recorded["id"].to_string(), here["id"].clone());
            recorded["id"] = here["id"].clone();
        }
        if let Some(info) = recorded.pointer_mut("/params/clientInfo") {
            info["version"] = env!("CARGO_PKG_VERSION").into();
        }
        // Recorded before Condr showed suggestions.
        if let Some(session) = recorded.pointer_mut("/params/clientCapabilities/session") {
            session["promptSuggestions"] = json!({});
        }
        assert_eq!(here, recorded);
    }
}

/// Plays a recording: the test stands where its script stood, and makes the adapter send what
/// that sent. A Chat for each conversation.
fn replay(agent: AgentKind, scenario: &str) -> Vec<Chat> {
    let lines = recorded(agent, &format!("{scenario}.jsonl"));
    let mut chats: Vec<Chat> = Vec::new();
    // A Chat asks at its start, which the recording has once for each process.
    let mut hello = (Value::Null, Value::Null);
    for (at, recorded) in lines.iter().enumerate() {
        if recorded["process"] == "exit"
            && let Some(chat) = chats.last_mut()
        {
            // The Server waits longer than the script.
            chat.quiet();
            if let Some(turn) = chat.turn.take() {
                let lost = TurnOutcome::Lost;
                chat.conversation.end_turn(&turn, lost, None, None, &[]);
            }
        }
        let frame = &recorded["frame"];
        let method = frame["method"].as_str().unwrap_or_default();
        if let ("session/prompt", Some(chat)) = (method, chats.last_mut()) {
            // The Server's queue waits for the end of what the Agent began by itself.
            chat.quiet();
        }
        match (recorded["to"].as_str(), method) {
            (Some("condr"), "") if frame["id"] == hello.0["id"] => hello.1 = frame.clone(),
            (Some("condr"), _) => chats.last_mut().unwrap().hear(frame.clone()),
            (Some("cli"), "initialize") => hello.0 = frame.clone(),
            (Some("cli"), "session/new" | "session/resume" | "session/load") => {
                let session = frame["params"]["sessionId"].as_str().map(str::to_owned);
                let known = chats
                    .iter_mut()
                    .find(|chat| session.is_some() && chat.session == session);
                let which = match session {
                    Some(session) => Which::Resume(session),
                    None => Which::New("ours".into()),
                };
                // One that has the conversation does not read it again.
                let load = method == "session/load" && known.is_none();
                let adapter = live(agent, which, load);
                let chat = match known {
                    Some(chat) => {
                        chat.restart(adapter);
                        chat
                    }
                    None => {
                        chats.push(Chat::new(adapter));
                        chats.last_mut().unwrap()
                    }
                };
                chat.sent(&hello.0);
                chat.hear(hello.1.clone());
                chat.sent(frame);
            }
            (Some("cli"), _) => {
                let chat = chats.last_mut().unwrap();
                let after = lines[at + 1..].iter().find(|line| line["to"] == "cli");
                chat.act(frame, after.map(|line| &line["frame"]));
                chat.sent(frame);
            }
            _ => {}
        }
    }
    for chat in &mut chats {
        chat.settle();
        assert!(chat.lines.is_empty(), "sent no {:?}", chat.lines);
    }
    chats
}

/// The one conversation of a recording.
fn played(agent: AgentKind, scenario: &str) -> Chat {
    let mut chats = replay(agent, scenario);
    assert_eq!(chats.len(), 1);
    chats.remove(0)
}

/// Reads a recording's conversation again, as the Agent told it to another process.
fn load(agent: AgentKind, scenario: &str) -> Chat {
    let lines = recorded(agent, &format!("{scenario}.record/answers.jsonl"));
    let told = lines.iter().find(|line| line["method"] == "session/load");
    let told = told.unwrap();
    let session = told["params"]["sessionId"].as_str().unwrap();
    let which = Which::Resume(session.to_owned());
    let mut chat = Chat::new(live(agent, which, true));
    chat.reply("initialize", answer_to(agent, scenario, "initialize"));
    for update in told["updates"].as_array().into_iter().flatten() {
        chat.receive(update.clone());
    }
    assert_eq!(
        chat.reply("session/load", told["result"].clone()),
        told["params"]
    );
    chat.settle();
    assert!(chat.loaded && chat.ready && chat.turn.is_none());
    chat
}
