//! The recordings of the real CLI (`tests/chat_recordings/claude`) through the adapter: what
//! it writes against what was written then, and what a Chat shows of it, live and read back
//! from the CLI's own record.

mod files;
mod frames;
mod scenarios;

use super::content::{self, Said};
use super::{Claude, config::Home};
use crate::server::chats::adapter::{
    self, Adapter, Event, Message, Output, Part, Protocol as _, RecordRead, Settings, Start,
};
use crate::server::chats::conversation::Conversation;
use crate::server::chats::entries::{Place, text};
use condr_core::AgentKind;
use condr_core::chat::{
    ChatOffer, ChatProblem, ChatProblemKind, ContextUse, Entry, EntryContent, EntryId, EntryStatus,
    MessagePart, OptionMeaning, RequestAnswer, RequestKind, RequestOutcome, RequestState, TodoItem,
    TodoStatus, ToolDiff, Turn, TurnOutcome,
};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

const SESSION: &str = "00000000-0000-4000-8000-c0de00000001";

/// A folder of a test's own.
struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        let folder = std::env::temp_dir().join(format!("condr-claude-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(&folder).unwrap();
        // As a Workspace names it, without the `\\?\` of Windows.
        Self(condr_core::real_path(&folder).unwrap())
    }

    /// Claude Code as it finds this folder for its home.
    fn claude(&self) -> Claude {
        Claude {
            home: Some(Home {
                folder: self.0.join("config"),
                global: self.0.join(".claude.json"),
            }),
            ..Claude::default()
        }
    }

    fn write(&self, path: &str, text: impl AsRef<[u8]>) -> PathBuf {
        let path = self.0.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, text).unwrap();
        path
    }

    /// A conversation's file of these rows.
    fn rows(&self, session: &str, rows: &[Value]) -> PathBuf {
        let rows: String = rows.iter().map(|row| format!("{row}\n")).collect();
        self.write(&format!("config/projects/-work/{session}.jsonl"), rows)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// What a Server would hold of a Chat, given what the adapter says.
struct Chat {
    conversation: Conversation,
    offer: ChatOffer,
    settings: Settings,
    context: Option<ContextUse>,
    todo: Vec<TodoItem>,
    title: Option<String>,
    session: Option<String>,
    problem: Option<ChatProblem>,
    ready: bool,
    background: bool,
    undelivered: Vec<String>,
    unread: Vec<String>,
    turn: bool,
}

impl Chat {
    fn new() -> Self {
        Self {
            conversation: Conversation::new(1),
            offer: ChatOffer::default(),
            settings: Settings::default(),
            context: None,
            todo: Vec::new(),
            title: None,
            session: None,
            problem: None,
            ready: false,
            background: false,
            undelivered: Vec::new(),
            unread: Vec::new(),
            turn: false,
        }
    }

    fn take(&mut self, event: Event) {
        match event {
            Event::Ready => self.ready = true,
            Event::Loaded => panic!("the record tells the conversation"),
            Event::Problem(problem) => self.problem = Some(problem),
            Event::Session(session) => self.session = Some(session),
            Event::Title(title) => self.title = Some(title),
            Event::Offer(offer) => self.offer = offer,
            Event::Settings(settings) => self.settings = settings,
            Event::Context(context) => self.context = Some(context),
            Event::Todo(todo) => self.todo = todo,
            Event::TurnStarted { id, message, at } => {
                assert!(!self.turn, "a Turn in a Turn");
                self.turn = true;
                self.conversation.put_turn(Turn {
                    id,
                    message,
                    sender: None,
                    started_at: at,
                    ended_at: None,
                    outcome: TurnOutcome::Running,
                    detail: None,
                    cut_by_restart: false,
                });
            }
            Event::TurnEnded {
                id,
                outcome,
                detail,
                at,
            } => {
                assert!(self.turn, "the end of no Turn");
                self.turn = false;
                self.conversation.end_turn(&id, outcome, detail, at);
            }
            Event::Put(entry) => self.conversation.put(*entry),
            Event::Append { id, text } => self.conversation.append(&id, &text),
            Event::Undelivered(id) => self.undelivered.push(id.to_string()),
            Event::Unread(id) => {
                assert!(self.turn, "it comes before the Turn's end");
                self.unread.push(id.to_string());
            }
            Event::Background(background) => self.background = background,
        }
    }

    fn entry(&self, id: &str) -> &Entry {
        self.conversation.entry(&EntryId::new(id)).expect(id)
    }

    /// The conversation in lines, each Turn's behind what began it.
    fn shown(&self) -> Vec<String> {
        let mut lines = Vec::new();
        let mut told = Vec::new();
        let ended = |lines: &mut Vec<String>, turn: &Turn| {
            let detail = turn
                .detail
                .as_ref()
                .map(|detail| format!(": {}", short(detail)));
            lines.push(format!(
                "= {:?}{}",
                turn.outcome,
                detail.unwrap_or_default()
            ));
        };
        let mut last: Option<&Turn> = None;
        for entry in self.conversation.entries() {
            let turn = entry
                .turn
                .as_ref()
                .and_then(|turn| self.conversation.turn(turn));
            if turn.map(|turn| &turn.id) != last.map(|turn| &turn.id) {
                if let Some(last) = last {
                    ended(&mut lines, last);
                    told.push(last.id.clone());
                }
                let said = matches!(entry.content, EntryContent::User(_));
                if turn.is_some_and(|turn| turn.message.is_none()) && !said {
                    lines.push("by itself".to_owned());
                }
                last = turn;
            }
            lines.push(shown(entry));
        }
        if let Some(last) = last {
            ended(&mut lines, last);
            told.push(last.id.clone());
        }
        let turns: Vec<_> = self
            .conversation
            .turns()
            .map(|turn| turn.id.clone())
            .collect();
        assert_eq!(
            told, turns,
            "a Turn in one piece, and none without an Entry"
        );
        lines
    }
}

fn short(text: &str) -> String {
    let text = text.replace('\n', "|");
    match text.char_indices().nth(60) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    }
}

fn shown(entry: &Entry) -> String {
    let said = match &entry.content {
        EntryContent::User(message) => {
            let parts = message.parts.iter().map(|part| match part {
                MessagePart::Text(text) => short(text),
                MessagePart::Reference { path, folder } => format!("[{path} {folder}]"),
                MessagePart::File(path) => format!("[{path}]"),
                MessagePart::Image(image) => {
                    format!(
                        "[{} of {} bytes, {}]",
                        image.mime,
                        image.bytes,
                        tail(&image.id)
                    )
                }
            });
            let steered = if message.steered { " (steered)" } else { "" };
            format!("> {}{steered}", parts.collect::<String>())
        }
        EntryContent::Answer { text } => short(text),
        EntryContent::Thought { text } => format!("thinks {}", short(text)),
        EntryContent::Tool(call) => {
            let mut line = format!("{:?} {}: {}", call.category, call.name, call.title);
            if let Some(code) = call.exit_code {
                line += &format!(", exit {code}");
            }
            line += &diffs(&call.diffs);
            if !call.output.is_empty() {
                line += &format!(" -> {}", short(&call.output));
            }
            line
        }
        EntryContent::Todo(items) => format!("todo {}", todo(items)),
        EntryContent::Request(request) => {
            let asked = match &request.kind {
                RequestKind::Permission { tool, title, .. } => format!("may it {tool}: {title}?"),
                RequestKind::Question { questions, .. } => {
                    let texts: Vec<_> = questions.iter().map(|it| it.text.as_str()).collect();
                    texts.join(" ")
                }
                RequestKind::PlanReview { plan } => format!("plan {}?", short(plan)),
                RequestKind::Unknown => format!("unknown {}?", entry.summary),
            };
            let state = match &request.state {
                RequestState::Answered { outcome, text, .. } => {
                    format!("{outcome:?} {}", short(text))
                }
                state => format!("{state:?}"),
            };
            format!("{asked} {}", state.trim_end())
        }
        EntryContent::Marker(marker) => format!("- {:?} {}", marker.kind, short(&marker.text)),
        EntryContent::Unknown { kind } => format!("unknown {kind}"),
    };
    let indent = if entry.parent.is_some() { "  " } else { "" };
    let status = match entry.status {
        EntryStatus::Completed => String::new(),
        status => format!(" [{status:?}]"),
    };
    format!("{indent}{}{status}", said.trim_end())
}

fn todo(items: &[TodoItem]) -> String {
    let items = items.iter().map(|item| {
        let mark = match item.status {
            TodoStatus::Pending => ' ',
            TodoStatus::Running => '~',
            TodoStatus::Completed => 'x',
        };
        format!("[{mark}] {}", item.text)
    });
    items.collect::<Vec<_>>().join(", ")
}

fn diffs(diffs: &[ToolDiff]) -> String {
    let diffs = diffs.iter().map(|diff| {
        let stat = diff.stat;
        format!(
            " {:?} {} +{} -{}",
            diff.status, diff.path, stat.added, stat.deleted
        )
    });
    diffs.collect()
}

fn tail(id: &str) -> &str {
    &id[id.len().saturating_sub(4)..]
}

/// An adapter and the Chat it feeds.
struct Live {
    chat: Chat,
    adapter: Box<dyn Adapter>,
    /// Every line it wrote.
    written: Vec<Value>,
    events: Vec<Event>,
}

impl Live {
    fn start(claude: &Claude, conversation: adapter::Conversation, settings: Settings) -> Self {
        let start = Start {
            directory: PathBuf::from("/condr-chat/work"),
            conversation,
            load: false,
            settings,
        };
        let mut live = Self {
            chat: Chat::new(),
            adapter: claude.adapter(AgentKind::Claude.spec(), start),
            written: Vec::new(),
            events: Vec::new(),
        };
        live.does(|adapter, out| adapter.begin(out));
        live
    }

    /// One whose handshake is over, with the recorded answer.
    fn ready() -> Self {
        Self::ready_with(Settings::default(), |_| {})
    }

    fn ready_with(settings: Settings, change: impl FnOnce(&mut Value)) -> Self {
        let conversation = adapter::Conversation::New(SESSION.to_owned());
        let mut live = Self::start(&Claude::default(), conversation, settings);
        let mut answer = recording("answer")
            .into_iter()
            .find(|line| line["frame"]["type"] == "control_response")
            .expect("the handshake")["frame"]["response"]["response"]
            .take();
        change(&mut answer);
        live.answers("initialize", answer);
        live
    }

    /// Calls the adapter; what it wrote just now.
    fn does(&mut self, what: impl FnOnce(&mut dyn Adapter, &mut Output)) -> Vec<Value> {
        let mut out = Output::default();
        what(&mut *self.adapter, &mut out);
        for event in out.events {
            self.events.push(event.clone());
            self.chat.take(event);
        }
        let lines = out.lines.iter();
        let lines: Vec<Value> = lines
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        self.written.extend(lines.iter().cloned());
        lines
    }

    fn says(&mut self, frame: Value) -> Vec<Value> {
        self.does(|adapter, out| adapter.receive(frame, out))
    }

    /// The last request of Condr's of this kind is answered.
    fn answers(&mut self, subtype: &str, response: Value) -> Vec<Value> {
        let request = self.asked(subtype);
        self.says(json!({"type": "control_response", "response": {
            "subtype": "success", "request_id": request, "response": response,
        }}))
    }

    fn asked(&self, subtype: &str) -> Value {
        let mut requests = self.written.iter().rev();
        requests
            .find(|line| line["request"]["subtype"] == subtype)
            .unwrap_or_else(|| panic!("no {subtype} was asked"))["request_id"]
            .clone()
    }

    fn sends(&mut self, id: u128, text: &str) -> Value {
        let message = Message {
            id: condr_core::chat::MessageId::from_u128(id),
            parts: vec![Part::Text(text.to_owned())],
            literal: false,
        };
        self.sends_message(message, false)
    }

    /// As a Chat does it: the Entry is there first.
    fn sends_message(&mut self, message: Message, steer: bool) -> Value {
        let mut lines = self.does(|adapter, out| adapter.send(message, steer, out));
        let line = lines.remove(0);
        let uuid = text(&line, "uuid");
        if let Said::Message(mut message) = content::said(uuid, &line["message"]["content"]) {
            message.steered = steer;
            let turn = self.chat.conversation.turns().last();
            let place = Place {
                turn: if steer {
                    turn.map(|turn| turn.id.clone())
                } else {
                    Some(condr_core::chat::TurnId::new(uuid))
                },
                ..Place::default()
            };
            let entry = content::message(&place, uuid, message);
            self.chat.conversation.put(entry);
        }
        line
    }

    fn state(&mut self, state: &str) -> Vec<Value> {
        self.says(
            json!({"type": "system", "subtype": "session_state_changed", "state": state,
            "uuid": "11111111-0000-4000-8000-000000000000"}),
        )
    }

    /// Answers the Request as a Chat does, which closes its Entry itself.
    fn answer(&mut self, entry: &EntryId, answer: &RequestAnswer) -> Value {
        let mut lines = self.does(|adapter, out| adapter.answer(entry, answer, out));
        let request = self
            .chat
            .conversation
            .whole_request(entry)
            .expect("a Request");
        let state = match answer {
            RequestAnswer::Allow => (RequestOutcome::Allowed, String::new()),
            RequestAnswer::Deny { reason } => {
                let outcome = match request.kind {
                    RequestKind::PlanReview { .. } => RequestOutcome::Answered,
                    _ => RequestOutcome::Denied,
                };
                (outcome, reason.clone().unwrap_or_default())
            }
            RequestAnswer::Option { id, .. } => {
                let option = request.options.iter().find(|option| option.id == *id);
                let outcome = match option.expect("one of its options").meaning {
                    OptionMeaning::AllowAlways => RequestOutcome::AlwaysAllowed,
                    _ => RequestOutcome::Allowed,
                };
                (outcome, String::new())
            }
            RequestAnswer::Answers(answers) => {
                let answers: Vec<_> = answers.values().map(|it| it.join(", ")).collect();
                (RequestOutcome::Answered, answers.join("; "))
            }
        };
        self.chat.conversation.edit(entry, |entry| {
            if let EntryContent::Request(request) = &mut entry.content {
                request.state = content::answered(state.0, state.1);
            }
        });
        lines.remove(0)
    }
}

fn recordings() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/chat_recordings/claude")
}

fn recording(scenario: &str) -> Vec<Value> {
    let path = recordings().join(format!("{scenario}.jsonl"));
    let text = std::fs::read_to_string(&path).expect(scenario);
    let lines = text.lines();
    lines
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

/// Replays a recording: each frame for Condr goes in, each for the CLI is what the adapter
/// writes when the Chat does then what was done.
fn replay(scenario: &str) -> Live {
    let claude = Claude::default();
    let mut live: Option<Live> = None;
    // The recorded id of each request of Condr's, and the adapter's own.
    let mut ids: HashMap<String, Value> = HashMap::new();
    let mut waiting: HashMap<String, EntryId> = HashMap::new();
    for line in recording(scenario) {
        if line["process"] == "start" {
            let arguments = line["args"].as_array().unwrap();
            let id = arguments.last().unwrap().as_str().unwrap().to_owned();
            let conversation = if arguments[arguments.len() - 2] == "--resume" {
                adapter::Conversation::Resume(id)
            } else {
                adapter::Conversation::New(id)
            };
            let next = Live::start(&claude, conversation, Settings::default());
            let (own, variables) = next.adapter.command();
            let condr_core::ChatInterface::Protocol(spec) = &AgentKind::Claude.spec().chat else {
                panic!("Claude Code has a Chat");
            };
            let command = ["claude"].iter().chain(spec.args).copied();
            let command: Vec<_> = command.chain(own.iter().map(String::as_str)).collect();
            assert_eq!(&json!(command), &line["args"]);
            assert!(variables.contains(&(
                "CLAUDE_CODE_EMIT_SESSION_STATE_EVENTS".to_owned(),
                "1".to_owned()
            )));
            let before = live.take();
            live = Some(next);
            // The Chat is the same, its process another.
            if let (Some(live), Some(before)) = (&mut live, before) {
                live.chat = before.chat;
            }
            continue;
        }
        let live = live.as_mut().expect("a process");
        if line["process"] == "exit" {
            let stderr = text(&line, "stderr").to_owned();
            if let Some(problem) = live.adapter.ended(&stderr) {
                live.chat.problem = Some(problem);
            }
            if live.chat.turn {
                // What a Chat does about a process it lost.
                let id = live.chat.conversation.turns().last().unwrap().id.clone();
                live.chat.take(Event::TurnEnded {
                    id,
                    outcome: TurnOutcome::Lost,
                    detail: None,
                    at: None,
                });
            }
            continue;
        }
        let mut frame = line["frame"].clone();
        if line["to"] == "condr" {
            if frame["type"] == "control_request" {
                let call = &frame["request"]["tool_use_id"];
                let entry = EntryId::new(format!("{}:ask", call.as_str().unwrap()));
                waiting.insert(text(&frame, "request_id").to_owned(), entry);
            }
            if let Some(id) = frame["response"]["request_id"].as_str() {
                let own = ids.get(id).cloned();
                frame["response"]["request_id"] = own.unwrap_or_default();
            }
            live.says(frame);
            continue;
        }
        let written = match text(&frame, "type") {
            "user" => {
                let steer = live.chat.turn;
                // The CLI's own queue, which Condr never uses.
                frame.as_object_mut().unwrap().remove("priority");
                live.sends_message(recorded_message(&frame), steer)
            }
            "control_response" => {
                let entry = &waiting[text(&frame["response"], "request_id")];
                let answer = recorded_answer(live, entry, &frame["response"]["response"]);
                let mut written = live.answer(&entry.clone(), &answer);
                written["response"]["request_id"] = frame["response"]["request_id"].clone();
                written
            }
            _ => {
                let request = &frame["request"];
                let mut lines = match text(request, "subtype") {
                    "initialize" => vec![live.written[0].clone()],
                    "interrupt" => {
                        // What was steered goes back to the queue as well.
                        frame["request"]["cancel_queued"] = true.into();
                        live.does(|adapter, out| adapter.interrupt(out))
                    }
                    "set_model" | "set_permission_mode" | "apply_flag_settings" => {
                        let value = |value: &Value| value.as_str().map(str::to_owned);
                        let settings = Settings {
                            mode: value(&request["mode"]),
                            model: value(&request["model"]),
                            effort: value(&request["settings"]["effortLevel"]),
                        };
                        live.does(|adapter, out| adapter.change(&settings, out))
                    }
                    "get_context_usage" => {
                        let own = live.asked("get_context_usage");
                        let mut asked = live.written.iter().rev();
                        vec![
                            asked
                                .find(|line| line["request_id"] == own)
                                .unwrap()
                                .clone(),
                        ]
                    }
                    // Tried out in the recording, and not used by Condr.
                    "list_models" | "file_suggestions" | "reload_skills" => continue,
                    other => panic!("nothing asks {other}"),
                };
                let mut written = lines.remove(0);
                let recorded = frame["request_id"].clone();
                let own = std::mem::replace(&mut written["request_id"], recorded.clone());
                ids.insert(recorded.as_str().unwrap().to_owned(), own);
                written
            }
        };
        // Not required to be there, and null by itself.
        if frame["type"] == "user" && frame["parent_tool_use_id"].is_null() {
            frame["parent_tool_use_id"] = Value::Null;
        }
        assert_eq!(written, frame, "{scenario}");
    }
    live.expect("a process")
}

fn recorded_message(frame: &Value) -> Message {
    let content = frame["message"]["content"].as_array().unwrap().iter();
    let parts = content.map(|block| match block["type"].as_str() {
        Some("image") => Part::Image {
            mime: text(&block["source"], "media_type").to_owned(),
            base64: text(&block["source"], "data").to_owned(),
        },
        _ => Part::Text(text(block, "text").to_owned()),
    });
    Message {
        id: text(frame, "uuid").parse().unwrap(),
        parts: parts.collect(),
        literal: false,
    }
}

/// What a person chose, for the CLI to be told this.
fn recorded_answer(live: &Live, entry: &EntryId, response: &Value) -> RequestAnswer {
    let request = live.chat.conversation.whole_request(entry).expect("asked");
    if response["behavior"] == "deny" {
        let reason = response["message"].as_str().map(str::to_owned);
        return RequestAnswer::Deny { reason };
    }
    if let RequestKind::Question { questions, .. } = &request.kind {
        let answers = questions.iter().map(|question| {
            let answer = text(&response["updatedInput"]["answers"], &question.text);
            // Each option by itself, and one's own words whole.
            let answers = if question.multiple {
                answer.split(", ").map(str::to_owned).collect()
            } else {
                vec![answer.to_owned()]
            };
            (question.id.clone(), answers)
        });
        return RequestAnswer::Answers(answers.collect::<BTreeMap<_, _>>());
    }
    let wanted = match response["updatedPermissions"][0]["type"].as_str() {
        None => return RequestAnswer::Allow,
        Some("setMode") => OptionMeaning::AllowWithEdits,
        Some(_) => OptionMeaning::AllowAlways,
    };
    let mut options = request.options.iter();
    let option = options.find(|option| option.meaning == wanted).unwrap();
    RequestAnswer::Option {
        id: option.id.clone(),
        reason: None,
    }
}

/// The conversation as the CLI's record of a scenario tells it.
fn recorded(scenario: &str, session: &str) -> Chat {
    let folder = Folder::new();
    copy(
        &recordings().join(format!("{scenario}.record")),
        &folder.0.join("config/projects/-condr-chat-work"),
    );
    read(&folder.claude(), session)
}

fn read(claude: &Claude, session: &str) -> Chat {
    let mut chat = Chat::new();
    let directory = Path::new("/condr-chat/work");
    let read = claude.record(directory, session, &mut |event| chat.take(event));
    assert_eq!(read, RecordRead::Whole);
    chat
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for file in std::fs::read_dir(from).unwrap().flatten() {
        let to = to.join(file.file_name());
        if file.path().is_dir() {
            copy(&file.path(), &to);
        } else {
            std::fs::copy(file.path(), to).unwrap();
        }
    }
}
