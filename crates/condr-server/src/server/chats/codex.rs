//! Codex in a Chat, through `codex app-server` (ADR 0115): JSON-RPC over its input and output,
//! one line each, with a few dozen lenient types of Condr's own.
//!
//! `transcript` turns threads, Turns and items into Entries, for `history` too, which reads
//! them from Codex's record; `requests` has what it asks, `settings` its modes and models, and
//! `past` what needs a process without a Chat.

mod history;
mod items;
mod past;
mod requests;
mod settings;
#[cfg(test)]
mod tests;
mod transcript;
mod wire;

use self::history::History;
use self::requests::Asked;
use self::settings::InUse;
use self::transcript::{CARRY_OUT, Transcript};
use super::adapter::{
    Adapter, Event, Message, Output, Part, Past, Protocol, RecordRead, Settings, Start, StartFrom,
    lacks_protocol,
};
use super::one_off::Runs;
use super::talk::merge;
use condr_core::chat::{
    ChatAbilities, ChatProblem, ChatProblemKind, ContextUse, Entry, EntryId, MarkerKind, MessageId,
    RequestAnswer, RequestState, RunningStep, TodoItem, TodoStatus, Until,
};
use condr_core::{ChatSpec, discover_repository, real_path};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::io;
use std::path::Path;

/// What a process without a Chat runs with.
#[derive(Default)]
pub(super) struct Codex(Runs);

pub(super) static CODEX: Codex = Codex(Runs {
    executable: None,
    environment: Vec::new(),
});

impl Protocol for Codex {
    fn trusted(&self, _directory: &Path) -> io::Result<Option<bool>> {
        Ok(None)
    }

    fn trust(&self, _directory: &Path) -> io::Result<()> {
        Err(io::ErrorKind::Unsupported.into())
    }

    /// Its lock names no process; resuming says that someone has it.
    fn holder(&self, _session_id: &str) -> Option<u32> {
        None
    }

    fn record(
        &self,
        _directory: &Path,
        _session_id: &str,
        _part: Option<&Until>,
        _each: &mut dyn FnMut(Event),
    ) -> RecordRead {
        RecordRead::AskProcess
    }

    fn conversations(&self, folder: Option<&Path>) -> Result<Vec<Past>, String> {
        past::conversations(self, folder)
    }

    fn image(
        &self,
        _directory: &Path,
        session_id: &str,
        entry: &EntryId,
        index: usize,
    ) -> io::Result<Option<(String, Vec<u8>)>> {
        past::image(self, session_id, entry, index)
    }

    fn adapter(&self, chat: &ChatSpec, start: Start) -> io::Result<Box<dyn Adapter>> {
        Ok(Box::new(AppServer::new(chat, start)))
    }

    fn still_held(&self, session_id: &str) -> bool {
        past::is_held(self, session_id)
    }

    fn in_terminal(&self, settings: &Settings) -> Vec<String> {
        settings::in_terminal(settings)
    }
}

/// What it answers to resuming a conversation another of its processes has open.
const HELD: &str = "already has an active writer";
/// Why a command cannot be stopped that Codex lists no longer.
const GONE: &str = "Codex no longer runs the command";

/// The notifications nobody reads here, which Codex then leaves out.
const NOT_READ: &[&str] = &[
    "account/rateLimits/updated",
    "account/updated",
    "app/list/updated",
    "deprecationNotice",
    "fs/changed",
    "hook/completed",
    "hook/started",
    "item/commandExecution/terminalInteraction",
    "item/fileChange/outputDelta",
    "item/fileChange/patchUpdated",
    "item/mcpToolCall/progress",
    "mcpServer/startupStatus/updated",
    "remoteControl/status/changed",
    "thread/compacted",
    "thread/readState/changed",
    "thread/started",
    "turn/diff/updated",
    "turn/moderationMetadata",
];

/// What a request of Condr's was for.
enum Awaited {
    Initialize,
    Account,
    Config,
    Trust,
    Models(Vec<wire::Model>),
    Skills,
    History,
    /// With what the new conversation is called.
    Fork(Option<String>),
    Open,
    /// What comes after [`Start::until`] is let go of.
    Revert,
    /// A message that begins a Turn, a review's or not, and whether it came from the Chat.
    Begin {
        message: MessageId,
        review: bool,
        chat: bool,
    },
    /// A message for the Turn under way. The adapter's own go again as a Turn of their own.
    Steer {
        message: MessageId,
        again: Option<(EntryId, String)>,
    },
    Settings,
    /// What Codex calls the commands of a thread, one of which is to be stopped.
    Terminals(EntryId, Option<String>),
    /// The end of one subagent or command.
    Stop(EntryId),
    /// Nothing depends on its answer.
    Nothing,
}

/// One `codex app-server`, with one thread.
struct AppServer {
    oldest: [u32; 3],
    abilities: ChatAbilities,
    start: Start,
    /// The names Codex may know the folder's trust by, in the order it looks; the last is the
    /// one it records.
    trust_names: Vec<String>,
    last_id: u64,
    awaited: HashMap<u64, Awaited>,
    signed_in: bool,
    trusted: bool,
    /// Nothing more is done until the Chat starts another process, or its folder is trusted.
    stopped: bool,
    history: Option<History>,
    thread: Option<String>,
    /// The conversation's id was told: a new one has none before its first Turn, since Codex
    /// keeps nothing of it until then.
    told: bool,
    ready: bool,
    transcript: Transcript,
    asked: HashMap<EntryId, Asked>,
    in_use: InUse,
    reported: Option<Settings>,
    /// It goes on by itself towards a goal.
    pursuing: bool,
    /// What it said last that it left running.
    background: Vec<RunningStep>,
    /// What it said last of [`Transcript::steers`].
    steers: bool,
}

impl AppServer {
    fn new(chat: &ChatSpec, start: Start) -> Self {
        let mut roots = vec![start.directory.to_string_lossy().into_owned()];
        if let Ok(real) = real_path(&start.directory) {
            roots.push(real.to_string_lossy().into_owned());
        }
        Self {
            oldest: chat.oldest,
            abilities: ChatAbilities::of(chat),
            trust_names: trust_names(&start.directory),
            trusted: start.trusted,
            start,
            last_id: 0,
            awaited: HashMap::new(),
            signed_in: false,
            stopped: false,
            history: None,
            thread: None,
            told: false,
            ready: false,
            transcript: Transcript::new(items::Roots(roots)),
            asked: HashMap::new(),
            in_use: InUse::default(),
            reported: None,
            pursuing: false,
            background: Vec::new(),
            steers: true,
        }
    }

    fn call(&mut self, method: &str, params: Value, awaited: Awaited, out: &mut Output) {
        self.last_id += 1;
        self.awaited.insert(self.last_id, awaited);
        out.line(&json!({ "id": self.last_id, "method": method, "params": params }));
    }

    fn stop(&mut self, problem: ChatProblem, out: &mut Output) {
        if !std::mem::replace(&mut self.stopped, true) {
            out.event(Event::Problem(problem));
        }
    }

    fn answered(&mut self, awaited: Awaited, answer: Result<Value, String>, out: &mut Output) {
        match awaited {
            Awaited::Initialize => match answer {
                Ok(answer) => self.initialized(wire::read(answer), out),
                Err(error) => {
                    self.stop(ChatProblem::new(ChatProblemKind::StartFailed, error), out);
                }
            },
            Awaited::Account => {
                let account: wire::Account = answer.map(wire::read).unwrap_or_default();
                self.signed_in = account.account.is_some() || !account.requires_openai_auth;
                if self.signed_in {
                    self.open(out);
                } else {
                    self.stop(ChatProblem::new(ChatProblemKind::NotSignedIn, ""), out);
                }
            }
            Awaited::Config => match answer {
                Ok(answer) => {
                    let config: wire::ConfigRead = wire::read(answer);
                    self.trusted |= self.decided(&config.config.projects);
                    self.open(out);
                }
                Err(error) => {
                    self.stop(ChatProblem::new(ChatProblemKind::StartFailed, error), out);
                }
            },
            Awaited::Trust => match answer {
                Ok(_) => {
                    self.trusted = true;
                    self.open(out);
                }
                Err(error) => self.stop(
                    ChatProblem::new(ChatProblemKind::FolderNotTrusted, error),
                    out,
                ),
            },
            Awaited::Models(mut models) => {
                let page: wire::Page = answer.map(wire::read).unwrap_or_default();
                models.extend(page.data.into_iter().map(wire::read::<wire::Model>));
                match page.next_cursor {
                    Some(cursor) => {
                        let params = json!({ "cursor": cursor });
                        self.call("model/list", params, Awaited::Models(models), out);
                    }
                    None => {
                        self.in_use.models = Some(models);
                        self.offer(out);
                        // The effort of a model that names none is in its list.
                        self.report(out);
                    }
                }
            }
            Awaited::Skills => {
                let page: wire::Page = answer.map(wire::read).unwrap_or_default();
                let folders = page.data.into_iter().map(wire::read::<wire::SkillFolder>);
                self.in_use.skills = Some(folders.flat_map(|folder| folder.skills).collect());
                self.offer(out);
                self.ready(out);
            }
            Awaited::History => {
                let Some(history) = &mut self.history else {
                    return;
                };
                if history.nothing_yet()
                    && let Err(error) = &answer
                    && let Some(problem) = gone(error)
                {
                    return self.stop(problem, out);
                }
                match history.answered(answer, &mut self.transcript, out) {
                    Some((method, params)) => self.call(method, params, Awaited::History, out),
                    None => {
                        self.history = None;
                        self.start.load = false;
                        out.event(Event::Loaded);
                        self.open(out);
                    }
                }
            }
            Awaited::Fork(title) => match answer {
                Ok(answer) => {
                    let opened: wire::Opened = wire::read(answer);
                    let thread = opened.thread.id;
                    if let Some(title) = title {
                        let params = json!({ "threadId": thread, "name": title });
                        self.call("thread/name/set", params, Awaited::Nothing, out);
                    }
                    self.start.conversation = StartFrom::Resume(thread);
                    self.start.until = None;
                    self.open(out);
                }
                Err(error) => {
                    let problem = gone(&error)
                        .unwrap_or_else(|| ChatProblem::new(ChatProblemKind::StartFailed, error));
                    self.stop(problem, out);
                }
            },
            Awaited::Revert => match answer {
                Ok(_) => self.go_on(out),
                Err(error) => {
                    self.stop(ChatProblem::new(ChatProblemKind::StartFailed, error), out);
                }
            },
            Awaited::Open => match answer {
                Ok(answer) => self.opened(wire::read(answer), out),
                Err(error) => {
                    let problem = if error.contains(HELD) {
                        ChatProblem::new(ChatProblemKind::HeldElsewhere, error)
                    } else {
                        gone(&error).unwrap_or_else(|| {
                            ChatProblem::new(ChatProblemKind::StartFailed, error)
                        })
                    };
                    self.stop(problem, out);
                }
            },
            Awaited::Begin {
                message,
                review,
                chat,
            } => match answer {
                Ok(answer) => {
                    let began: wire::Began = wire::read(answer);
                    if let Some(turn) = began.turn.filter(|turn| !turn.id.is_empty()) {
                        self.tell(out);
                        self.transcript.begin(&turn.id, review, None, out);
                    }
                }
                Err(error) => {
                    self.transcript.refused(message);
                    if chat {
                        out.event(Event::Undelivered(message));
                    }
                    self.transcript.not_begun(error, out);
                }
            },
            Awaited::Steer { message, again } => {
                let Err(error) = answer else {
                    return;
                };
                let refused = self.transcript.refused(message);
                match again {
                    // The Turn was over before it came.
                    Some((request, text)) => self.begin_with(request, text, out),
                    None if refused => {
                        tracing::debug!("Codex took no message into its Turn: {error}");
                        out.event(Event::Undelivered(message));
                    }
                    None => {}
                }
            }
            Awaited::Settings => {
                if let Err(error) = answer {
                    self.transcript.say(MarkerKind::Notice, error, out);
                    // What the Chat shows is what it asked for until it is told otherwise.
                    self.reported = None;
                    self.report(out);
                }
            }
            Awaited::Terminals(step, thread) => match answer {
                Ok(answer) => {
                    let mut terminals = answer["data"].as_array().into_iter().flatten();
                    let of_step = terminals.find(|terminal| terminal["itemId"] == step.as_str());
                    let Some(terminal) = of_step else {
                        return self.not_stopped(step, GONE.to_owned(), out);
                    };
                    let process = &terminal["processId"];
                    let params = json!({ "threadId": thread, "processId": process });
                    let method = "thread/backgroundTerminals/terminate";
                    self.call(method, params, Awaited::Stop(step), out);
                }
                Err(error) => self.not_stopped(step, error, out),
            },
            Awaited::Stop(step) => match answer {
                Ok(answer) if answer["terminated"] == false => {
                    self.not_stopped(step, GONE.to_owned(), out);
                }
                Ok(_) => {}
                Err(error) => self.not_stopped(step, error, out),
            },
            Awaited::Nothing => {
                if let Err(error) = answer {
                    tracing::debug!("Codex refused a request: {error}");
                }
            }
        }
    }

    fn not_stopped(&mut self, step: EntryId, why: String, out: &mut Output) {
        self.transcript.not_stopped(&step);
        out.event(Event::NotStopped { step, why });
    }

    fn initialized(&mut self, answer: wire::Initialized, out: &mut Output) {
        // An unreadable version is taken for a new one.
        if let Some(found) = version(&answer.user_agent)
            && found < self.oldest
        {
            let [found, needed] = [found, self.oldest]
                .map(|[major, minor, patch]| format!("{major}.{minor}.{patch}"));
            return self.stop(
                ChatProblem {
                    needed: Some(needed),
                    found: Some(found),
                    ..ChatProblem::new(ChatProblemKind::TooOld, "")
                },
                out,
            );
        }
        out.line(&json!({ "method": "initialized" }));
        let directory = self.start.directory.to_string_lossy().into_owned();
        self.call("account/read", json!({}), Awaited::Account, out);
        self.call(
            "config/read",
            json!({ "cwd": directory }),
            Awaited::Config,
            out,
        );
        self.call("model/list", json!({}), Awaited::Models(Vec::new()), out);
        self.list_skills(out);
    }

    fn list_skills(&mut self, out: &mut Output) {
        let params = json!({ "cwds": [self.start.directory.to_string_lossy()] });
        self.call("skills/list", params, Awaited::Skills, out);
    }

    /// Whether the person ever said if they trust the folder. Codex asks only when they did
    /// not; one they distrust runs, with less.
    fn decided(&self, projects: &BTreeMap<String, wire::Project>) -> bool {
        let same = |known: &str, name: &str| {
            if cfg!(windows) {
                known.eq_ignore_ascii_case(name)
            } else {
                known == name
            }
        };
        let project = self.trust_names.iter().find_map(|name| {
            projects
                .iter()
                .find(|(known, _)| same(known, name))
                .map(|(_, project)| project)
        });
        project.is_some_and(|project| project.trust_level.is_some())
    }

    /// Goes on to the next thing that has to be before a message can go: a folder that is
    /// trusted, what was said before, the thread.
    fn open(&mut self, out: &mut Output) {
        let waits = |awaited: &Awaited| matches!(awaited, Awaited::Account | Awaited::Config);
        if self.stopped || !self.signed_in || self.awaited.values().any(waits) {
            return;
        }
        if !self.trusted {
            return self.stop(ChatProblem::new(ChatProblemKind::FolderNotTrusted, ""), out);
        }
        match self.start.conversation.clone() {
            StartFrom::Resume(thread) if self.start.load => {
                let (history, (method, params)) = History::new(thread);
                self.history = Some(history);
                self.call(method, params, Awaited::History, out);
            }
            StartFrom::Resume(thread) => {
                let params = json!({ "threadId": thread, "excludeTurns": true });
                self.call("thread/resume", params, Awaited::Open, out);
            }
            StartFrom::Fork { from, title, .. } => {
                let last = self.start.until.as_ref().map(|until| until.last.as_str());
                let params = json!({
                    "threadId": from, "lastTurnId": last, "excludeTurns": true,
                });
                self.call("thread/fork", params, Awaited::Fork(title), out);
            }
            StartFrom::New(_) => {
                let params = json!({ "cwd": self.start.directory.to_string_lossy() });
                self.call("thread/start", params, Awaited::Open, out);
            }
        }
    }

    fn opened(&mut self, opened: wire::Opened, out: &mut Output) {
        let thread = opened.thread.id.clone();
        if !opened.thread.cwd.is_empty() {
            self.transcript.roots.0.push(opened.thread.cwd.clone());
        }
        self.thread = Some(thread);
        if matches!(self.start.conversation, StartFrom::Resume(_)) {
            self.tell(out);
        }
        self.in_use.opened(&opened);
        if let Some(name) = opened.thread.name {
            out.event(Event::Title(name));
        }
        self.report(out);
        match self.start.until.take().and_then(|until| until.next) {
            Some(next) => {
                let params = json!({ "threadId": self.thread, "beforeTurnId": next.as_str() });
                self.call("thread/revert", params, Awaited::Revert, out);
            }
            None => self.go_on(out),
        }
    }

    /// The thread is as it should be.
    fn go_on(&mut self, out: &mut Output) {
        let settings = std::mem::take(&mut self.start.settings);
        self.change(&settings, out);
        self.offer(out);
        self.ready(out);
    }

    /// Tells the conversation's id, once.
    fn tell(&mut self, out: &mut Output) {
        if let Some(thread) = &self.thread
            && !std::mem::replace(&mut self.told, true)
        {
            out.event(Event::Session(thread.clone()));
        }
    }

    /// A message can go once there is a thread as it should be, and its Skills are known by name.
    fn ready(&mut self, out: &mut Output) {
        let reverts = |awaited: &Awaited| matches!(awaited, Awaited::Revert);
        let waits = self.stopped || self.awaited.values().any(reverts);
        if self.thread.is_some() && self.in_use.skills.is_some() && !waits && !self.ready {
            self.ready = true;
            out.event(Event::Ready);
        }
    }

    fn offer(&mut self, out: &mut Output) {
        if self.thread.is_some()
            && let Some(offer) = self.in_use.offer(ChatAbilities {
                steer: self.steers,
                compact: true,
                ..self.abilities
            })
        {
            out.event(Event::Offer(offer));
        }
    }

    fn report(&mut self, out: &mut Output) {
        if self.thread.is_none() {
            return;
        }
        let settings = self.in_use.report();
        if self.reported.as_ref() != Some(&settings) {
            self.reported = Some(settings.clone());
            out.event(Event::Settings(settings));
        }
    }

    /// Begins a Turn with `text`, in a message the adapter makes: it stands for the answer to
    /// `request`, which Codex takes only as one.
    fn begin_with(&mut self, request: EntryId, text: String, out: &mut Output) {
        let message = MessageId::from_uuid(uuid::Uuid::now_v7());
        out.event(Event::SentFor { message, request });
        self.transcript.sent(message, false, false);
        let input = vec![json!({ "type": "text", "text": text })];
        self.begin_turn(message, input, false, out);
    }

    /// The same, into the Turn under way if there is one.
    fn say(&mut self, request: EntryId, text: String, out: &mut Output) {
        if self.transcript.turn().is_none() {
            return self.begin_with(request, text, out);
        }
        let message = MessageId::from_uuid(uuid::Uuid::now_v7());
        out.event(Event::SentFor {
            message,
            request: request.clone(),
        });
        self.transcript.sent(message, true, false);
        let input = vec![json!({ "type": "text", "text": text })];
        self.steer(message, input, Some((request, text)), out);
    }

    fn begin_turn(&mut self, message: MessageId, input: Vec<Value>, chat: bool, out: &mut Output) {
        let params = json!({
            "threadId": self.thread,
            "input": input,
            "clientUserMessageId": message.to_string(),
        });
        self.transcript.expect(message);
        let awaited = Awaited::Begin {
            message,
            review: false,
            chat,
        };
        self.call("turn/start", params, awaited, out);
    }

    fn steer(
        &mut self,
        message: MessageId,
        input: Vec<Value>,
        again: Option<(EntryId, String)>,
        out: &mut Output,
    ) {
        let params = json!({
            "threadId": self.thread,
            "expectedTurnId": self.transcript.turn(),
            "input": input,
            "clientUserMessageId": message.to_string(),
        });
        self.call("turn/steer", params, Awaited::Steer { message, again }, out);
    }

    /// `/compact` and `/review`, which are requests of their own.
    fn command(&mut self, message: MessageId, text: &str, out: &mut Output) -> bool {
        let (name, rest) = text
            .split_once(char::is_whitespace)
            .map_or((text, ""), |(name, rest)| (name, rest.trim()));
        let (method, target) = match (name, rest) {
            ("/compact", "") => ("thread/compact/start", None),
            ("/review", "") => (
                "review/start",
                Some(json!({ "type": "uncommittedChanges" })),
            ),
            ("/review", instructions) => (
                "review/start",
                Some(json!({ "type": "custom", "instructions": instructions })),
            ),
            _ => return false,
        };
        let mut params = json!({ "threadId": self.thread });
        let review = target.is_some();
        if let Some(target) = target {
            params["target"] = target;
        }
        self.transcript.expect(message);
        let awaited = Awaited::Begin {
            message,
            review,
            chat: true,
        };
        self.call(method, params, awaited, out);
        true
    }

    fn notified(&mut self, method: &str, params: Value, out: &mut Output) {
        let mut notice: wire::Notice = wire::read(params);
        // `None` is the Chat's own thread, or no thread at all.
        let thread = notice
            .thread_id
            .take()
            .filter(|thread| Some(thread) != self.thread.as_ref());
        let own = thread.is_none();
        match method {
            "thread/status/changed" => {
                let active = notice.status.kind == "active";
                match &thread {
                    Some(thread) => self.transcript.subagent_active(thread, active, out),
                    None => self.transcript.status(active, out),
                }
            }
            "turn/started" if own => {
                self.tell(out);
                self.transcript.started(&notice.turn.id, out);
            }
            "turn/completed" => {
                let ended = history::ended(&notice.turn);
                match &thread {
                    Some(thread) => {
                        let status = items::status(&notice.turn.status);
                        self.transcript.subagent_ended(thread, status, out);
                    }
                    // The Chat's clock tells it better than whole seconds do.
                    None => self.transcript.completed(
                        &notice.turn.id,
                        transcript::Ended { at: None, ..ended },
                        out,
                    ),
                }
            }
            "item/started" | "item/completed" => {
                let mut item = wire::Item::read(notice.item);
                item.started = item.started.or(notice.started_at_ms);
                item.completed = item.completed.or(notice.completed_at_ms);
                let running = method == "item/started";
                let turn = &notice.turn_id;
                self.transcript
                    .item(thread.as_deref(), turn, item, running, out);
            }
            "item/agentMessage/delta"
            | "item/plan/delta"
            | "item/commandExecution/outputDelta"
            | "item/reasoning/summaryTextDelta" => {
                self.transcript.append(&notice.item_id, &notice.delta, out);
            }
            "item/reasoning/summaryPartAdded" if notice.summary_index > 0 => {
                self.transcript.next_part(&notice.item_id, out);
            }
            "turn/plan/updated" if own => {
                let steps = notice.plan.into_iter().map(|step| TodoItem {
                    text: step.step,
                    status: match step.status.as_str() {
                        "completed" => TodoStatus::Completed,
                        "inProgress" => TodoStatus::Running,
                        _ => TodoStatus::Pending,
                    },
                });
                self.transcript.todo(&notice.turn_id, steps.collect(), out);
            }
            "thread/tokenUsage/updated" if own => {
                if let Some(total) = notice.token_usage.model_context_window {
                    let used = notice.token_usage.last.total_tokens;
                    out.event(Event::Context(ContextUse { used, total }));
                }
            }
            "thread/settings/updated" if own => {
                if let Some(settings) = notice.thread_settings {
                    self.in_use.updated(settings);
                    self.report(out);
                }
            }
            "thread/name/updated" if own => {
                if let Some(name) = notice.thread_name {
                    out.event(Event::Title(name));
                }
            }
            "thread/goal/updated" if own => self.pursuing = notice.goal.status == "active",
            "thread/goal/cleared" if own => self.pursuing = false,
            "skills/changed" => self.list_skills(out),
            "serverRequest/resolved" => {
                let resolved = self
                    .asked
                    .iter()
                    .find(|(_, asked)| asked.rpc == notice.request_id)
                    .map(|(id, _)| id.clone());
                if let Some(asked) = resolved.and_then(|id| self.asked.remove(&id)) {
                    transcript::close(asked.entry, RequestState::Withdrawn, out);
                }
            }
            // It tries again by itself, or its Turn says the same when it ends.
            "error" if own && !notice.will_retry => {
                self.transcript.failure(notice.error.message);
            }
            "warning" | "guardianWarning" if own => {
                self.transcript
                    .say_once(MarkerKind::Notice, notice.message, out);
            }
            "configWarning" => {
                let details = notice.details.map(|details| format!("\n{details}"));
                let text = notice.summary + details.as_deref().unwrap_or_default();
                self.transcript.say_once(MarkerKind::Notice, text, out);
            }
            "model/rerouted" if own => {
                self.transcript
                    .say(MarkerKind::ModelChanged, notice.to_model, out);
            }
            _ => tracing::debug!("Codex told of {method}, which is not shown"),
        }
    }

    fn asks(&mut self, method: &str, params: Value, rpc: Value, out: &mut Output) {
        let ask: wire::Ask = wire::read(params.clone());
        let thread = ask
            .thread_id
            .clone()
            .filter(|thread| Some(thread) != self.thread.as_ref());
        let turn = ask.turn_id.clone().unwrap_or_default();
        let turn = match &thread {
            None if turn.is_empty() => self.transcript.turn().unwrap_or_default().to_owned(),
            _ => turn,
        };
        let (turn, parent) = self
            .transcript
            .place(thread.as_deref(), &turn)
            .unwrap_or_default();
        let changes = ask
            .item_id
            .as_deref()
            .map_or_else(Vec::new, |item| self.transcript.changes(item));
        let asked = requests::asked(method, ask, rpc.clone(), changes);
        let place = |entry| condr_core::chat::Entry {
            turn,
            parent,
            ..entry
        };
        match asked {
            Some(asked) => {
                let entry = place(asked.entry);
                out.event(Event::Put(Box::new(entry.clone())));
                self.asked
                    .insert(entry.id.clone(), Asked { entry, ..asked });
            }
            None => {
                let error = json!({
                    "code": -32601,
                    "message": format!("Condr does not support {method}"),
                });
                out.line(&json!({ "id": rpc, "error": error }));
                out.event(Event::Put(Box::new(place(requests::unsupported(
                    method, &params,
                )))));
            }
        }
    }

    /// Answers what holds nothing up: with a message, since nothing waits on the wire.
    fn answer_open(&mut self, request: &EntryId, answer: &RequestAnswer, out: &mut Output) {
        let Some(open) = self.transcript.take_open(request) else {
            tracing::debug!("a Request was answered that no longer waits");
            return;
        };
        if requests::is_plan(&open) {
            let (approved, reason) = match answer {
                RequestAnswer::Allow => (true, None),
                RequestAnswer::Option { id, reason } => (id == requests::IMPLEMENT, reason.clone()),
                RequestAnswer::Deny { reason } => (false, reason.clone()),
                RequestAnswer::Answers(_) => (false, None),
            };
            let reason = reason.filter(|reason| !reason.trim().is_empty());
            if approved {
                if let Some(thread) = &self.thread {
                    let params = self.in_use.leave_plan(thread);
                    self.call("thread/settings/update", params, Awaited::Settings, out);
                }
                self.begin_with(request.clone(), CARRY_OUT.to_owned(), out);
            } else if let Some(comments) = reason {
                self.begin_with(request.clone(), comments, out);
            }
        } else if let RequestAnswer::Answers(answers) = answer
            && let Some(reply) = requests::question_reply(&open, answers)
        {
            self.say(request.clone(), reply, out);
        } else if let RequestAnswer::Deny {
            reason: Some(reason),
        } = answer
        {
            self.say(request.clone(), reason.clone(), out);
        }
    }
}

impl Adapter for AppServer {
    fn command(&self) -> (Vec<String>, Vec<(String, String)>) {
        (Vec::new(), Vec::new())
    }

    fn take_on(&mut self, requests: Vec<Entry>) {
        self.transcript.take_on(requests);
    }

    fn begin(&mut self, out: &mut Output) {
        let params = json!({
            "clientInfo": {
                "name": "condr",
                "title": "Condr",
                "version": env!("CARGO_PKG_VERSION"),
            },
            "capabilities": {
                "experimentalApi": true,
                "optOutNotificationMethods": NOT_READ,
            },
        });
        self.call("initialize", params, Awaited::Initialize, out);
    }

    fn receive(&mut self, mut line: Value, out: &mut Output) {
        let method = line["method"].as_str().map(str::to_owned);
        let id = line.get("id").cloned();
        match (method, id) {
            (Some(method), Some(id)) => self.asks(&method, line["params"].take(), id, out),
            (Some(method), None) => self.notified(&method, line["params"].take(), out),
            (None, id) => {
                let awaited = id
                    .and_then(|id| id.as_u64())
                    .and_then(|id| self.awaited.remove(&id));
                let Some(awaited) = awaited else {
                    tracing::debug!("Codex wrote a line that answers nothing");
                    return;
                };
                let answer = match line.get_mut("error") {
                    Some(error) => Err(error["message"].as_str().unwrap_or_default().to_owned()),
                    None => Ok(line["result"].take()),
                };
                self.answered(awaited, answer, out);
            }
        }
        let background = self.transcript.background();
        if background != self.background {
            self.background.clone_from(&background);
            out.event(Event::Background(background));
        }
        let steers = self.transcript.steers();
        if std::mem::replace(&mut self.steers, steers) != steers {
            self.offer(out);
        }
    }

    fn send(&mut self, message: Message, steer: bool, out: &mut Output) {
        self.transcript.pass_over(out);
        let (text, images) = input(&message.parts);
        if self.thread.is_none() || (steer && self.transcript.turn().is_none()) {
            return out.event(Event::Undelivered(message.id));
        }
        if !steer && self.transcript.expects() {
            // Codex would take it into the Turn an answer is about to begin, whose end gives
            // it back.
            return self.transcript.sent(message.id, true, true);
        }
        let may_command = !steer && !message.literal;
        if may_command && images.is_empty() && self.command(message.id, text.trim(), out) {
            return;
        }
        let mut input = images;
        if !text.is_empty() {
            input.push(json!({ "type": "text", "text": text }));
        }
        self.transcript.sent(message.id, steer, true);
        if steer {
            return self.steer(message.id, input, None, out);
        }
        let name = text
            .strip_prefix('/')
            .filter(|_| may_command)
            .and_then(|text| text.split_whitespace().next());
        if let Some(skill) = name.and_then(|name| self.in_use.skill(name)) {
            input.push(json!({ "type": "skill", "name": skill.name, "path": skill.path }));
        }
        self.begin_turn(message.id, input, true, out);
    }

    fn interrupt(&mut self, out: &mut Output) {
        if std::mem::take(&mut self.pursuing) {
            // As the terminal does: it would only begin the next Turn towards its goal.
            let params = json!({ "threadId": self.thread, "status": "paused" });
            self.call("thread/goal/set", params, Awaited::Nothing, out);
        }
        // No Turn's id: Codex refuses one it has not announced yet, and takes this at any time.
        // A subagent goes on unless it is told so itself.
        let threads = self.thread.as_deref().into_iter();
        let threads = threads.chain(self.transcript.at_work()).map(str::to_owned);
        for thread in threads.collect::<Vec<_>>() {
            let params = json!({ "threadId": thread, "turnId": "" });
            self.call("turn/interrupt", params, Awaited::Nothing, out);
        }
        self.transcript.interrupted();
    }

    fn stop_step(&mut self, step: &EntryId, out: &mut Output) {
        if let Some(thread) = self.transcript.stop(step) {
            let thread = thread.or(self.thread.clone());
            let params = json!({ "threadId": thread });
            let awaited = Awaited::Terminals(step.clone(), thread);
            return self.call("thread/backgroundTerminals/list", params, awaited, out);
        }
        for thread in self.transcript.threads_of(step) {
            let params = json!({ "threadId": thread, "turnId": "" });
            self.call("turn/interrupt", params, Awaited::Stop(step.clone()), out);
        }
    }

    fn answer(&mut self, request: &EntryId, answer: &RequestAnswer, out: &mut Output) {
        let Some(asked) = self.asked.get(request) else {
            return self.answer_open(request, answer, out);
        };
        let Some((result, reason)) = asked.result(answer) else {
            tracing::warn!("an answer does not fit its Request, which still waits");
            return;
        };
        out.line(&json!({ "id": asked.rpc, "result": result }));
        self.asked.remove(request);
        if let Some(reason) = reason {
            self.say(request.clone(), reason, out);
        }
    }

    fn change(&mut self, settings: &Settings, out: &mut Output) {
        let Some(thread) = &self.thread else {
            // Given with the thread, once there is one.
            return merge(&mut self.start.settings, settings.clone());
        };
        if let Some(params) = self.in_use.change(thread, settings) {
            self.call("thread/settings/update", params, Awaited::Settings, out);
        }
    }

    fn trust(&mut self, out: &mut Output) {
        let Some(name) = self.trust_names.last() else {
            return;
        };
        let quoted = name.replace('\\', "\\\\").replace('"', "\\\"");
        let params = json!({
            "keyPath": format!("projects.\"{quoted}\".trust_level"),
            "value": "trusted",
            "mergeStrategy": "upsert",
        });
        self.stopped = false;
        self.call("config/value/write", params, Awaited::Trust, out);
    }

    fn ended(&mut self, stderr: &str) -> Option<ChatProblem> {
        // Everything else it says itself, before it ends. One older than `app-server` cannot.
        let before = self.thread.is_none();
        before.then(|| lacks_protocol(stderr, self.oldest))?
    }
}

/// A message's one text, its paths as Codex's own composer writes them, and its images.
fn input(parts: &[Part]) -> (String, Vec<Value>) {
    let mut text = String::new();
    let mut images = Vec::new();
    for part in parts {
        match part {
            Part::Text(part) => text.push_str(part),
            Part::File { path, .. }
                if path.contains(char::is_whitespace) && !path.contains('"') =>
            {
                text.push_str(&format!("\"{path}\""));
            }
            Part::File { path, .. } => text.push_str(path),
            Part::Image { mime, base64 } => images.push(json!({
                "type": "image",
                "url": format!("data:{mime};base64,{base64}"),
            })),
        }
    }
    (text, images)
}

fn gone(error: &str) -> Option<ChatProblem> {
    ["no rollout found", "thread not found"]
        .iter()
        .any(|said| error.contains(said))
        .then(|| ChatProblem::new(ChatProblemKind::ConversationGone, error))
}

/// The version in `condr/0.177.4 (Mac OS …)`: Codex names itself by its client.
fn version(user_agent: &str) -> Option<[u32; 3]> {
    let version = user_agent.split_once('/')?.1;
    let mut numbers = version
        .split(|c: char| !c.is_ascii_digit())
        .map(|number| number.parse().ok());
    Some([numbers.next()??, numbers.next()??, numbers.next()??])
}

/// Where Codex looks for a folder's trust: under its own name, real and as given, then its
/// repository's, which for a worktree is the main checkout. The repository's, or without one
/// the folder's own, is where it records the answer.
fn trust_names(directory: &Path) -> Vec<String> {
    let real = real_path(directory).unwrap_or_else(|_| directory.to_path_buf());
    let main = discover_repository(&real).ok().flatten().map(|repository| {
        let git = repository.git_directory();
        // A linked worktree's is `<main checkout>/.git/worktrees/<name>`.
        let main = repository
            .is_linked_worktree()
            .then(|| git.ancestors().nth(3))
            .flatten();
        main.map_or_else(|| repository.root().to_path_buf(), Path::to_path_buf)
    });
    let mut names = vec![real.clone(), directory.to_path_buf()];
    names.push(main.unwrap_or(real));
    names.dedup();
    names
        .into_iter()
        .map(|name| name.to_string_lossy().into_owned())
        .collect()
}
