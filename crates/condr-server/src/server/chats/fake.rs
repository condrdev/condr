//! An agent CLI of the tests' own, for the rules and for a real child process: it speaks
//! lines of JSON that name an [`Event`] each, and is told what an [`Adapter`] is asked.

use super::adapter::{
    Adapter, Event, ImageSource, Message, Output, Part, Past, Protocol, RecordRead, Settings,
    Start, StartFrom,
};
use condr_core::ChatSpec;
use condr_core::chat::{
    ChatAbilities, ChatCommand, ChatOffer, ChatProblem, ChatProblemKind, Entry, EntryContent,
    EntryId, EntryStatus, MessagePart, OptionMeaning, RequestAnswer, RequestContent, RequestKind,
    RequestOption, RequestState, RunningStep, ToolCall, ToolCategory, TurnId, TurnOutcome, Until,
    UserMessage,
};
use serde_json::{Value, json};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// What the CLI keeps on the disk, as a test sets it.
#[derive(Default)]
pub(in crate::server) struct Fake {
    pub(in crate::server) disk: Mutex<Disk>,
}

pub(in crate::server) struct Disk {
    pub(in crate::server) trusted: Option<bool>,
    pub(in crate::server) consents: Vec<PathBuf>,
    pub(in crate::server) holder: Option<u32>,
    pub(in crate::server) record: (Vec<Event>, RecordRead),
    /// How often it was read.
    pub(in crate::server) reads: usize,
    pub(in crate::server) conversations: Result<Vec<Past>, String>,
    pub(in crate::server) image: Option<(String, Vec<u8>)>,
}

impl Default for Disk {
    fn default() -> Self {
        Self {
            trusted: Some(true),
            consents: Vec::new(),
            holder: None,
            record: (Vec::new(), RecordRead::Whole),
            reads: 0,
            conversations: Ok(Vec::new()),
            image: None,
        }
    }
}

impl Fake {
    pub(in crate::server) fn leak() -> &'static Self {
        Box::leak(Box::default())
    }
}

impl Protocol for Fake {
    fn trusted(&self, _: &Path) -> io::Result<Option<bool>> {
        Ok(self.disk.lock().unwrap().trusted)
    }

    fn trust(&self, directory: &Path) -> io::Result<()> {
        let mut disk = self.disk.lock().unwrap();
        disk.trusted = Some(true);
        disk.consents.push(directory.to_owned());
        Ok(())
    }

    fn holder(&self, _: &str) -> Option<u32> {
        self.disk.lock().unwrap().holder
    }

    fn record(
        &self,
        _: &Path,
        _: &str,
        _: Option<&Until>,
        each: &mut dyn FnMut(Event),
    ) -> RecordRead {
        let mut disk = self.disk.lock().unwrap();
        disk.reads += 1;
        disk.record.0.iter().cloned().for_each(each);
        disk.record.1.clone()
    }

    fn conversations(&self, folder: Option<&Path>) -> Result<Vec<Past>, String> {
        let mut all = self.disk.lock().unwrap().conversations.clone()?;
        all.retain(|(past, _)| folder.is_none_or(|folder| past.folder.starts_with(folder)));
        Ok(all)
    }

    fn image(
        &self,
        _: &Path,
        _: &str,
        _: &EntryId,
        _: usize,
    ) -> io::Result<Option<(String, Vec<u8>)>> {
        Ok(self.disk.lock().unwrap().image.clone())
    }

    fn adapter(&self, _: &ChatSpec, start: Start) -> io::Result<Box<dyn Adapter>> {
        Ok(Box::new(FakeAdapter::new(start)))
    }

    fn in_terminal(&self, settings: &Settings) -> Vec<String> {
        settings.model.iter().cloned().collect()
    }
}

pub(super) struct FakeAdapter {
    start: Start,
    /// What an earlier process asked.
    asked: Vec<EntryId>,
}

impl FakeAdapter {
    pub(super) fn new(start: Start) -> Self {
        let asked = Vec::new();
        Self { start, asked }
    }
}

impl Adapter for FakeAdapter {
    fn command(&self) -> (Vec<String>, Vec<(String, String)>) {
        (Vec::new(), vec![("FAKE_AGENT".into(), "1".into())])
    }

    fn take_on(&mut self, requests: Vec<Entry>) {
        self.asked = requests.into_iter().map(|request| request.id).collect();
    }

    fn begin(&mut self, out: &mut Output) {
        let conversation = match &self.start.conversation {
            StartFrom::New(id) => json!({"new": id}),
            StartFrom::Resume(id) => json!({"resume": id}),
            StartFrom::Fork { from, title, .. } => json!({"fork": from, "title": title}),
        };
        let until = self.start.until.as_ref().map(|until| until.last.as_str());
        out.line(&json!({
            "type": "hello",
            "conversation": conversation,
            "until": until,
            "load": self.start.load,
        }));
        if !self.asked.is_empty() {
            let asked: Vec<_> = self.asked.iter().map(EntryId::as_str).collect();
            out.line(&json!({"type": "takes_on", "ids": asked}));
        }
    }

    fn receive(&mut self, line: Value, out: &mut Output) {
        if let Some(lines) = line["at_once"].as_array() {
            return lines
                .iter()
                .for_each(|line| self.receive(line.clone(), out));
        }
        let text = |key: &str| line[key].as_str().unwrap_or_default().to_owned();
        let message = || line["message"].as_str().and_then(|id| id.parse().ok());
        let turn = || TurnId::new(text("turn"));
        let entry = |content, status| {
            Box::new(Entry {
                id: EntryId::new(text("id")),
                order: 0,
                turn: line["turn"].as_str().map(TurnId::new),
                parent: None,
                at: Some(1),
                ended_at: None,
                status,
                summary: String::new(),
                cut: None,
                content,
            })
        };
        out.event(match line["type"].as_str().unwrap_or_default() {
            "ready" => Event::Ready,
            "loaded" => Event::Loaded,
            "session" => Event::Session(text("id")),
            "title" => Event::Title(text("title")),
            "suggests" => Event::Suggestion(vec![MessagePart::Text(text("text"))]),
            "offer" => Event::Offer(offer()),
            "settings" => Event::Settings(Settings {
                mode: line["mode"].as_str().map(Into::into),
                model: line["model"].as_str().map(Into::into),
                effort: line["effort"].as_str().map(Into::into),
                speed: line["speed"].as_str().map(Into::into),
                ultracode: line["ultracode"].as_bool(),
            }),
            "started" => Event::TurnStarted {
                id: turn(),
                message: message(),
                at: None,
            },
            "ended" => Event::TurnEnded {
                id: turn(),
                outcome: match line["outcome"].as_str() {
                    Some("interrupted") => TurnOutcome::Interrupted,
                    Some("failed") => TurnOutcome::Failed,
                    _ => TurnOutcome::Completed,
                },
                detail: line["detail"].as_str().map(Into::into),
                at: None,
                goes_on: steps(&line["goes_on"]),
            },
            "says" => Event::Put(entry(
                EntryContent::Answer { text: text("text") },
                EntryStatus::Running,
            )),
            "hears" => Event::Put(entry(
                EntryContent::User(UserMessage {
                    id: message(),
                    sender: None,
                    parts: vec![MessagePart::Text(text("text"))],
                    steered: false,
                    unconfirmed: false,
                }),
                EntryStatus::Completed,
            )),
            "more" => Event::Append {
                id: EntryId::new(text("id")),
                text: text("text"),
            },
            "asks" => Event::Put(entry(
                EntryContent::Request(asks(&text("input"), line["blocking"] != json!(false))),
                EntryStatus::Running,
            )),
            tool @ ("subagent" | "command") => Event::Put(entry(
                EntryContent::Tool(ToolCall {
                    category: match tool {
                        "command" => ToolCategory::Run,
                        _ => ToolCategory::Subagent,
                    },
                    name: tool.into(),
                    title: text("title"),
                    input: String::new(),
                    output: String::new(),
                    diffs: Vec::new(),
                    images: Vec::new(),
                    exit_code: None,
                }),
                match line["over"] == json!(true) {
                    true => EntryStatus::Completed,
                    false => EntryStatus::Running,
                },
            )),
            "image" => Event::Image {
                id: text("id"),
                mime: "image/png".into(),
                source: ImageSource::Base64(text("data")),
            },
            "sent_for" => Event::SentFor {
                message: message().unwrap(),
                request: EntryId::new(text("request")),
            },
            "undelivered" => Event::Undelivered(message().unwrap()),
            "unread" => Event::Unread(message().unwrap()),
            "background" => {
                let running = |step: EntryId| {
                    let title = step.as_str().to_owned();
                    RunningStep::new(step, &title)
                };
                Event::Background(steps(&line["tasks"]).into_iter().map(running).collect())
            }
            "not_stopped" => Event::NotStopped {
                step: EntryId::new(text("id")),
                why: text("why"),
            },
            "untrusted" => Event::Problem(ChatProblem::new(ChatProblemKind::FolderNotTrusted, "")),
            "signed_out" => Event::Problem(ChatProblem::new(ChatProblemKind::NotSignedIn, "")),
            "panics" => panic!("the adapter's own"),
            _ => return,
        });
    }

    fn send(&mut self, message: Message, steer: bool, out: &mut Output) {
        let images = |part: &&Part| matches!(part, Part::Image { .. });
        let text = message.parts.iter().map(|part| match part {
            Part::Text(text) => text.clone(),
            Part::File { path, .. } => format!("@{path}"),
            Part::Image { .. } => String::new(),
        });
        out.line(&json!({
            "type": "message",
            "id": message.id.to_string(),
            "text": text.collect::<String>(),
            "images": message.parts.iter().take_while(images).count(),
            "steer": steer,
            "literal": message.literal,
        }));
    }

    fn interrupt(&mut self, out: &mut Output) {
        out.line(&json!({"type": "interrupt"}));
    }

    fn stop_step(&mut self, step: &EntryId, out: &mut Output) {
        out.line(&json!({"type": "stop", "id": step.as_str()}));
    }

    fn watched(&mut self, out: &mut Output) {
        out.line(&json!({"type": "watched"}));
    }

    fn answer(&mut self, request: &EntryId, answer: &RequestAnswer, out: &mut Output) {
        let answer = match answer {
            RequestAnswer::Allow => "allow",
            RequestAnswer::Deny { .. } => "deny",
            RequestAnswer::Option { id, .. } => id,
            RequestAnswer::Answers(_) => "answers",
        };
        out.line(&json!({"type": "answer", "id": request.as_str(), "answer": answer}));
    }

    fn change(&mut self, settings: &Settings, out: &mut Output) {
        out.line(&json!({
            "type": "change",
            "mode": settings.mode,
            "model": settings.model,
            "effort": settings.effort,
            "speed": settings.speed,
            "ultracode": settings.ultracode,
        }));
    }

    fn trust(&mut self, out: &mut Output) {
        out.line(&json!({"type": "trust"}));
    }

    /// Takes the Turn `itself` as over.
    fn quiet(&mut self, out: &mut Output) {
        out.event(Event::TurnEnded {
            id: TurnId::new("itself"),
            outcome: TurnOutcome::Completed,
            detail: None,
            at: None,
            goes_on: Vec::new(),
        });
    }

    fn suggest(&mut self, out: &mut Output) {
        out.line(&json!({"type": "suggest"}));
    }

    fn ended(&mut self, stderr: &str) -> Option<ChatProblem> {
        stderr
            .contains("signed out")
            .then(|| ChatProblem::new(ChatProblemKind::NotSignedIn, stderr.trim()))
    }
}

fn steps(ids: &Value) -> Vec<EntryId> {
    let ids = ids.as_array().into_iter().flatten();
    ids.filter_map(Value::as_str).map(EntryId::new).collect()
}

fn offer() -> ChatOffer {
    ChatOffer {
        abilities: ChatAbilities {
            steer: true,
            stop_steps: true,
            ..ChatAbilities::default()
        },
        commands: vec![ChatCommand {
            name: "compact".into(),
            description: None,
            hint: None,
        }],
        ..ChatOffer::default()
    }
}

fn asks(input: &str, blocking: bool) -> RequestContent {
    let option = |id: &str, meaning| RequestOption {
        id: id.into(),
        label: Some(id.into()),
        meaning,
        rule: None,
    };
    RequestContent {
        kind: RequestKind::Permission {
            category: ToolCategory::Run,
            tool: "Bash".into(),
            title: String::new(),
            reason: None,
            input: input.into(),
            diffs: Vec::new(),
            call: None,
        },
        options: vec![
            option("yes", OptionMeaning::AllowOnce),
            option("always", OptionMeaning::AllowAlways),
            option("no", OptionMeaning::DenyOnce),
        ],
        state: RequestState::Waiting,
        blocking,
    }
}
