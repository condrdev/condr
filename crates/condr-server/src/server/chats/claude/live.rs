//! One Claude Code process speaking `stream-json` both ways (ADR 0115). What it is to read
//! are user messages and the control protocol; what it writes are frames about the
//! conversation, and requests that wait for an answer.

use super::content::{self, Content, Said, Tasks, either};
use super::requests::{self, Waiting};
use crate::server::chats::adapter::{
    Adapter, Event, Message, Output, Part, Settings, Start, StartFrom,
};
use crate::server::chats::entries::{Place, now, text, time};
use crate::server::chats::talk::merge;
use condr_core::ChatSpec;
use condr_core::chat::{
    ChatAbilities, ChatChoice, ChatCommand, ChatModel, ChatOffer, ChatProblem, ChatProblemKind,
    ContextUse, Entry, EntryId, EntryStatus, FAST_COMMAND, FAST_SPEED, MarkerKind, MessageId,
    MessagePart, OWN_COMMANDS, RequestAnswer, RequestState, RunningStep, STANDARD_SPEED, TurnId,
    TurnOutcome, summary_line,
};
use condr_core::group::said_in;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

/// Why Fast mode is not in effect and will not be by itself.
const LASTING: [&str; 7] = [
    "free",
    "preference",
    "extra_usage_disabled",
    "disabled_by_env",
    "not_first_party",
    "model_not_allowed",
    "sdk_opt_in_required",
];

/// The kinds of a [`Task`] that mean something here.
const COMMAND: &str = "local_bash";
const AGENT: &str = "local_agent";

pub(super) struct Live {
    oldest: [u32; 3],
    abilities: ChatAbilities,
    start: Start,
    /// The row of the record it goes on from, unless that is the last.
    place: Option<String>,
    content: Content,
    /// The handshake is over.
    ready: bool,
    problem: Option<ChatProblem>,
    /// What Condr asked, by the id of its request.
    asked: HashMap<String, Asked>,
    requests: u64,
    waiting: HashMap<String, Waiting>,
    /// The messages the CLI has not finished with, and whether it began each.
    sent: Vec<(MessageId, bool)>,
    turn: Option<Turn>,
    /// The reply that streams, and the block of it that is open.
    reply: String,
    open: Option<Block>,
    /// The replies already shown, which come again after a compaction.
    seen: HashSet<String>,
    session: Option<String>,
    /// What is in use, the speed as it was asked for: the CLI's settings name one that it
    /// may not follow.
    settings: Settings,
    /// It was said that Fast mode is not in effect, and it was not since.
    slow_said: bool,
    /// The model as the CLI resolves it, whatever it was asked for by.
    model: Option<String>,
    bypass: bool,
    models: Vec<Value>,
    commands: Vec<Value>,
    /// The commands that only its terminal carries out.
    terminal_commands: Vec<String>,
    offer: Option<ChatOffer>,
    context: Option<ContextUse>,
    title: Title,
    /// What runs in the background, as it said last (ADR 0121).
    background: Vec<Task>,
    /// The calls that started its tasks, by the tasks' ids: those, and the subagents it waits
    /// for.
    started: HashMap<String, String>,
}

/// Work in the background.
struct Task {
    id: String,
    /// `local_bash` for a command or a Monitor, `local_agent` for a subagent, and others.
    kind: String,
    name: String,
}

struct Turn {
    id: TurnId,
    /// How it will have ended, by the last `result`.
    result: Option<(TurnOutcome, Option<String>)>,
    /// Fast mode was on from its start, with a model that has it.
    fast: bool,
    /// Why it was not in effect, by the last `result`; may be empty.
    slow: Option<String>,
}

/// A block of the reply that streams.
struct Block {
    index: usize,
    thought: bool,
    /// When its Entry was put, to which the rest is added.
    put: Option<u64>,
}

/// What a request of Condr's was for.
enum Asked {
    Initialize,
    Settings,
    Change,
    Context,
    Title,
    Interrupt,
    /// The end of one subagent or background task, by its call.
    Stop(EntryId),
    /// What the command of this call printed so far.
    Output(String),
    /// The same of one that is over.
    LastOutput(Box<Entry>),
}

/// The CLI titles a conversation when it is asked to, and answers with the title it has, if any.
enum Title {
    /// To be asked for by what was said since the process started: it makes none from less than
    /// ten characters.
    Missing(String),
    Known,
}

/// More does not make a better title.
const TITLED_BY: usize = 1000;

impl Live {
    pub(super) fn new(chat: &ChatSpec, start: Start, place: Option<String>, tasks: Tasks) -> Self {
        let (id, session) = match &start.conversation {
            StartFrom::New(id) | StartFrom::Fork { id, .. } => (id, None),
            StartFrom::Resume(id) => (id, Some(id.clone())),
        };
        Self {
            oldest: chat.oldest,
            abilities: ChatAbilities::of(chat),
            place,
            content: Content::new(&start.directory, id.clone(), tasks),
            ready: false,
            problem: None,
            asked: HashMap::new(),
            requests: 0,
            waiting: HashMap::new(),
            sent: Vec::new(),
            turn: None,
            reply: String::new(),
            open: None,
            seen: HashSet::new(),
            session,
            settings: Settings {
                // The session has to ask for any other.
                speed: Some(STANDARD_SPEED.to_owned()),
                ..Settings::default()
            },
            slow_said: false,
            model: None,
            bypass: false,
            models: Vec::new(),
            commands: Vec::new(),
            // Said only with the first Turn.
            terminal_commands: ["doctor", "color", "focus", "reload-plugins"]
                .map(str::to_owned)
                .to_vec(),
            offer: None,
            context: None,
            title: Title::Missing(String::new()),
            background: Vec::new(),
            started: HashMap::new(),
            start,
        }
    }

    fn ask(&mut self, asked: Asked, request: Value, out: &mut Output) {
        self.requests += 1;
        let id = format!("condr-{}", self.requests);
        out.line(&json!({"type": "control_request", "request_id": id, "request": request}));
        self.asked.insert(id, asked);
    }

    fn place(&self, frame: &Value) -> Place {
        Place {
            turn: self.turn.as_ref().map(|turn| turn.id.clone()),
            parent: frame["parent_tool_use_id"].as_str().map(EntryId::new),
            at: Some(time(frame, "timestamp").unwrap_or_else(now)),
        }
    }

    fn set_problem(&mut self, problem: ChatProblem, out: &mut Output) {
        self.problem = Some(problem.clone());
        out.event(Event::Problem(problem));
    }

    /// What Condr asked was answered.
    fn answered(&mut self, response: &Value, out: &mut Output) {
        let Some(asked) = self.asked.remove(text(response, "request_id")) else {
            return;
        };
        let failure = (response["subtype"] == "error").then(|| text(response, "error"));
        let answer = &response["response"];
        match asked {
            Asked::Initialize => match failure {
                Some(why) => {
                    let problem = ChatProblem::new(ChatProblemKind::StartFailed, why);
                    self.set_problem(problem, out);
                }
                None => self.initialized(answer, out),
            },
            Asked::Settings => {
                let applied = &answer["applied"];
                if let Some(model) = applied["model"].as_str() {
                    self.model = Some(model.to_owned());
                    self.settings.effort = applied["effort"].as_str().map(str::to_owned);
                    // It stays asked for while a model without it is in use.
                    let ultracode = applied["ultracodeRequested"].as_bool();
                    self.settings.ultracode = ultracode.or(applied["ultracode"].as_bool());
                    self.abilities.ultracode = applied["ultracodeAvailable"] == true;
                }
                self.tell_settings(out);
            }
            Asked::Change => {
                if let Some(why) = failure {
                    self.mark(MarkerKind::Notice, why, out);
                }
                if let Some(mode) = answer["mode"].as_str() {
                    self.settings.mode = Some(mode.to_owned());
                }
                // A model may take the effort down with it.
                self.ask(Asked::Settings, json!({"subtype": "get_settings"}), out);
            }
            Asked::Context => {
                let number = |key: &str| answer[key].as_u64();
                if let (Some(used), Some(total)) = (number("totalTokens"), number("maxTokens")) {
                    self.tell_context(ContextUse { used, total }, out);
                }
            }
            Asked::Title => {
                if let Some(title) = answer["title"].as_str() {
                    self.title = Title::Known;
                    out.event(Event::Title(title.to_owned()));
                }
            }
            Asked::Stop(step) => {
                if let Some(why) = failure {
                    let why = why.to_owned();
                    out.event(Event::NotStopped { step, why });
                }
            }
            // A CLI from before it could be asked has none.
            Asked::Output(_) | Asked::LastOutput(_) if failure.is_some() => {}
            Asked::Output(call) => {
                self.content
                    .printed(&call, answer, &mut |event| out.event(event));
            }
            Asked::LastOutput(mut call) => {
                if content::printed(&mut call, answer) {
                    out.event(Event::Put(call));
                }
            }
            Asked::Interrupt => {
                for id in answer["cancelled"].as_array().into_iter().flatten() {
                    self.cancelled(id, out);
                }
            }
        }
    }

    fn initialized(&mut self, answer: &Value, out: &mut Output) {
        if !self.new_enough(answer, out) {
            return;
        }
        let account = &answer["account"];
        // Anything else that signs it in, a key or another provider, shows as one of these.
        if account["apiProvider"] == "firstParty"
            && account["tokenSource"] == "none"
            && account["apiKeySource"].is_null()
        {
            return self.set_problem(ChatProblem::new(ChatProblemKind::NotSignedIn, ""), out);
        }
        let list = |key: &str| answer[key].as_array().cloned().unwrap_or_default();
        self.models = list("models");
        self.commands = list("commands");
        self.settings.mode = answer["current_permission_mode"]
            .as_str()
            .map(str::to_owned);
        // It is taken only from a process that started with it, so the mode is changed below
        // and not by an argument, which would take it away.
        self.bypass = self.settings.mode.as_deref() == Some("bypassPermissions");
        // Nor are the flags arguments: with `fastMode` among them it may start another model.
        let start = &self.start.settings;
        let mode = start.mode.clone();
        let later = Settings {
            mode: mode.filter(|mode| self.settings.mode.as_ref() != Some(mode)),
            speed: start.speed.clone(),
            ultracode: start.ultracode,
            ..Settings::default()
        };
        if later == Settings::default() {
            self.ask(Asked::Settings, json!({"subtype": "get_settings"}), out);
        } else {
            self.change(&later, out);
        }
        self.ask_context(out);
        self.tell_offer(out);
        self.ready = true;
        // It reads what it is sent in order, so a message comes after the mode.
        out.event(Event::Ready);
    }

    fn new_enough(&mut self, answer: &Value, out: &mut Output) -> bool {
        // One too old to name itself here is older than any that is supported.
        let found = answer["claude_code_version"].as_str();
        let mut parts = found
            .unwrap_or_default()
            .split(['.', '-'])
            .map(|part| part.parse().unwrap_or(0));
        let version = [(); 3].map(|()| parts.next().unwrap_or(0_u32));
        if version >= self.oldest {
            return true;
        }
        let problem = ChatProblem {
            needed: Some(self.needed()),
            found: found.map(str::to_owned),
            ..ChatProblem::new(ChatProblemKind::TooOld, "")
        };
        self.set_problem(problem, out);
        false
    }

    fn needed(&self) -> String {
        self.oldest.map(|part| part.to_string()).join(".")
    }

    fn ask_context(&mut self, out: &mut Output) {
        // It counts without asking the model.
        let request = json!({"subtype": "get_context_usage", "detail": "summary"});
        self.ask(Asked::Context, request, out);
    }

    fn tell_context(&mut self, context: ContextUse, out: &mut Output) {
        if self.context != Some(context) {
            self.context = Some(context);
            out.event(Event::Context(context));
        }
    }

    /// The listed model that is in use, by the id the person chose where that is it.
    fn listed_model(&self) -> Option<&Value> {
        let is = |model: &&Value, key: &str, id: &Option<String>| {
            id.as_deref().is_some_and(|id| model[key] == id)
        };
        let find = |key: &str, id: &Option<String>| self.models.iter().find(|m| is(m, key, id));
        if self.model.is_none() {
            return find("value", &self.start.settings.model).or(self.models.first());
        }
        find("value", &self.start.settings.model)
            .filter(|model| is(model, "resolvedModel", &self.model))
            .or_else(|| find("value", &self.model))
            .or_else(|| find("resolvedModel", &self.model))
    }

    fn tell_settings(&mut self, out: &mut Output) {
        let model = self.model.is_some().then(|| self.listed_model()).flatten();
        let model = model.map(|model| text(model, "value").to_owned());
        self.settings.model = model.or(self.model.clone());
        out.event(Event::Settings(self.settings.clone()));
        self.tell_offer(out);
    }

    fn tell_offer(&mut self, out: &mut Output) {
        let offer = self.offer();
        if self.offer.as_ref() != Some(&offer) {
            self.offer = Some(offer.clone());
            out.event(Event::Offer(offer));
        }
    }

    fn offer(&self) -> ChatOffer {
        let some = |value: &Value, key: &str| {
            let text = text(value, key);
            (!text.is_empty()).then(|| text.to_owned())
        };
        let now = self.settings.mode.as_deref();
        let auto = self
            .listed_model()
            .is_some_and(|model| model["supportsAutoMode"] == true);
        let mut modes = vec!["default", "acceptEdits", "plan"];
        if auto || now == Some("auto") {
            modes.push("auto");
        }
        if self.bypass {
            modes.push("bypassPermissions");
        }
        // One this build does not offer is shown while it is in use.
        modes.extend(now.filter(|now| !modes.contains(now)));
        let models = self.models.iter().map(|model| ChatModel {
            id: text(model, "value").to_owned(),
            label: some(model, "displayName").unwrap_or_else(|| text(model, "value").to_owned()),
            description: some(model, "description"),
            efforts: model["supportedEffortLevels"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .map(|effort| choice(effort, effort))
                .collect(),
            speeds: Vec::from_iter(has_fast(model).then(|| choice(FAST_SPEED, "Fast"))),
            // Every model Claude Code lists does.
            takes_images: true,
        });
        let commands = self.commands.iter().filter(|command| {
            let name = text(command, "name");
            !name.is_empty()
                && !name.starts_with("__")
                && !OWN_COMMANDS.contains(&name)
                // Refused outside its terminal, though `terminal_slash_commands` has it not.
                && name != FAST_COMMAND
                && !self.terminal_commands.iter().any(|hidden| hidden == name)
        });
        ChatOffer {
            abilities: ChatAbilities {
                steer: true,
                compact: true,
                ..self.abilities
            },
            modes: modes
                .into_iter()
                .map(|mode| choice(mode, mode_label(mode)))
                .collect(),
            models: models.collect(),
            commands: commands
                .map(|command| ChatCommand {
                    name: text(command, "name").to_owned(),
                    description: some(command, "description"),
                    hint: some(command, "argumentHint"),
                })
                .collect(),
        }
    }

    fn system(&mut self, frame: &Value, out: &mut Output) {
        match text(frame, "subtype") {
            "init" => self.begun(frame, out),
            "session_state_changed" => self.state(frame, out),
            "status" => {
                if let Some(mode) = frame["permissionMode"].as_str()
                    && self.settings.mode.as_deref() != Some(mode)
                {
                    self.settings.mode = Some(mode.to_owned());
                    self.tell_settings(out);
                }
            }
            "commands_changed" => {
                self.commands = frame["commands"].as_array().cloned().unwrap_or_default();
                self.tell_offer(out);
            }
            "background_tasks_changed" => {
                let tasks = frame["tasks"].as_array().into_iter().flatten();
                // One that only watches over the rest is no work of the Agent's.
                let tasks = tasks
                    .filter(|task| task["ambient"] != true)
                    .map(|task| Task {
                        id: text(task, "task_id").to_owned(),
                        kind: text(task, "task_type").to_owned(),
                        name: match text(task, "description") {
                            "" => text(task, "task_type").to_owned(),
                            said => summary_line(said),
                        },
                    });
                self.background = tasks.collect();
                self.tell_background(out);
            }
            "task_started" => {
                if let Some(call) = frame["tool_use_id"].as_str() {
                    let task = text(frame, "task_id").to_owned();
                    self.started.insert(task, call.to_owned());
                    self.tell_background(out);
                }
            }
            "task_notification" => {
                let task = text(frame, "task_id");
                let call = self.started.remove(task);
                let call = frame["tool_use_id"].as_str().map(str::to_owned).or(call);
                let (status, summary) = (text(frame, "status"), text(frame, "summary"));
                let ended = self.content.background_ended(
                    &call.unwrap_or_default(),
                    status,
                    summary,
                    Some(now()),
                    &mut |event| out.event(event),
                );
                if let Some(call) = ended.filter(|call| !content::is_subagent(call)) {
                    let request = json!({"subtype": "get_task_output", "task_id": task});
                    self.ask(Asked::LastOutput(Box::new(call)), request, out);
                }
            }
            "session_title_changed" => {
                self.title = Title::Known;
                out.event(Event::Title(text(frame, "title").to_owned()));
            }
            kind => match content::system(frame, &self.place(frame)) {
                Some(entry) => out.event(Event::Put(Box::new(entry))),
                None => tracing::debug!(kind, "a system frame of Claude Code's shows nothing"),
            },
        }
    }

    /// The list of what runs in the background and the word on which call started it come in
    /// any order.
    fn tell_background(&mut self, out: &mut Output) {
        let call = |task: &Task| self.started.get(&task.id);
        for call in self.background.iter().filter_map(call) {
            self.content.goes_on(call);
        }
        let own = self.background.iter().filter(|task| task.kind != AGENT);
        let steps = own.map(|task| {
            let step = call(task).unwrap_or(&task.id);
            RunningStep::new(EntryId::new(step), &task.name)
        });
        out.event(Event::Background(steps.collect()));
    }

    /// `system/init`, which comes with every Turn.
    fn begun(&mut self, frame: &Value, out: &mut Output) {
        let session = text(frame, "session_id");
        if !session.is_empty() && self.session.as_deref() != Some(session) {
            self.session = Some(session.to_owned());
            session.clone_into(&mut self.content.session);
            out.event(Event::Session(session.to_owned()));
        }
        if let Some(commands) = frame["terminal_slash_commands"].as_array() {
            let commands = commands.iter().filter_map(Value::as_str);
            self.terminal_commands = commands.map(str::to_owned).collect();
        }
        let model = frame["model"].as_str().map(str::to_owned);
        let mode = frame["permissionMode"].as_str().map(str::to_owned);
        if model != self.model || mode != self.settings.mode {
            self.model = model.or(self.model.take());
            self.settings.mode = mode.or(self.settings.mode.take());
            self.tell_settings(out);
        }
        self.tell_offer(out);
    }

    fn state(&mut self, frame: &Value, out: &mut Output) {
        let at = time(frame, "written_at");
        match (text(frame, "state"), self.turn.take()) {
            // `requires_action` is within a Turn too.
            ("running" | "requires_action", None) => {
                let message = self.sent.iter_mut().find(|(_, begun)| !begun);
                let message = message.map(|(id, begun)| {
                    *begun = true;
                    *id
                });
                let id = match message {
                    Some(id) => id.to_string(),
                    None => text(frame, "uuid").to_owned(),
                };
                let id = TurnId::new(id);
                let model = self.listed_model();
                self.turn = Some(Turn {
                    id: id.clone(),
                    result: None,
                    fast: self.settings.speed.as_deref() == Some(FAST_SPEED)
                        && model.is_some_and(has_fast),
                    slow: None,
                });
                out.event(Event::TurnStarted { id, message, at });
            }
            ("idle", Some(turn)) => {
                self.open = None;
                self.content.close(&mut |event| out.event(event));
                let (outcome, detail) = turn.result.unwrap_or((TurnOutcome::Unknown, None));
                self.sent.retain(|(_, begun)| !begun);
                for (unread, _) in &self.sent {
                    out.event(Event::Unread(*unread));
                }
                out.event(Event::TurnEnded {
                    id: turn.id,
                    outcome,
                    detail,
                    at,
                    goes_on: self.content.background(),
                });
                if turn.fast {
                    self.went(turn.slow, out);
                }
                self.ask_context(out);
                if outcome == TurnOutcome::Completed
                    && let Title::Missing(said) = &self.title
                    && !said.is_empty()
                {
                    let request = json!({
                        "subtype": "generate_session_title",
                        "description": said,
                        "persist": true,
                    });
                    self.ask(Asked::Title, request, out);
                }
            }
            (_, turn) => self.turn = turn,
        }
    }

    /// A Turn that asked for Fast mode is over, `slow` being why it did not have it. Says so
    /// once, and switches it off where that will not pass.
    fn went(&mut self, slow: Option<String>, out: &mut Output) {
        let lasting = slow.as_deref().is_some_and(|why| LASTING.contains(&why));
        if let Some(why) = &slow
            && (lasting || !self.slow_said)
        {
            self.mark(MarkerKind::FastUnavailable, why, out);
        }
        self.slow_said = slow.is_some() && !lasting;
        if lasting {
            let standard = Settings {
                speed: Some(STANDARD_SPEED.to_owned()),
                ..Settings::default()
            };
            self.change(&standard, out);
        }
    }

    /// A line of Condr's own.
    fn mark(&self, kind: MarkerKind, text: &str, out: &mut Output) {
        let id = format!("{}:change", uuid::Uuid::now_v7());
        let marker = self.place(&Value::Null).marker(id, kind, text);
        out.event(Event::Put(Box::new(marker)));
    }

    fn result(&mut self, frame: &Value, out: &mut Output) {
        let errors = frame["errors"].as_array().into_iter().flatten();
        let errors: Vec<_> = errors.filter_map(Value::as_str).collect();
        let errors = errors.join("\n");
        if !self.ready {
            if self.problem.is_some() {
                return;
            }
            let kind = startup_problem(text(frame, "startup_failure_reason"), &errors);
            return self.set_problem(ChatProblem::new(kind, errors), out);
        }
        let Some(turn) = &mut self.turn else {
            return;
        };
        turn.slow = match text(frame, "fast_mode_state") {
            "" | "on" => None,
            "off" => Some(text(frame, "fast_mode_disabled_reason").to_owned()),
            state => Some(state.to_owned()),
        };
        let interrupted = text(frame, "terminal_reason").starts_with("aborted");
        turn.result = Some(if interrupted {
            (TurnOutcome::Interrupted, None)
        } else if frame["is_error"] == true {
            let why = [text(frame, "result"), &errors, text(frame, "subtype")];
            let why = why.into_iter().find(|why| !why.is_empty());
            (TurnOutcome::Failed, why.map(str::to_owned))
        } else {
            (TurnOutcome::Completed, None)
        });
    }

    /// How far it is with a message.
    fn lifecycle(&mut self, frame: &Value, out: &mut Output) {
        let id = &frame["command_uuid"];
        match text(frame, "state") {
            "started" => {
                if let Some(sent) = self.sent.iter_mut().find(|(sent, _)| is(sent, id)) {
                    sent.1 = true;
                }
            }
            "completed" => self.sent.retain(|(sent, _)| !is(sent, id)),
            "cancelled" => self.cancelled(id, out),
            _ => {}
        }
    }

    /// It lets a message go: unread, unless it began it before.
    fn cancelled(&mut self, id: &Value, out: &mut Output) {
        if let Some(at) = self.sent.iter().position(|(sent, _)| is(sent, id)) {
            let (id, begun) = self.sent.remove(at);
            if !begun {
                out.event(Event::Undelivered(id));
            }
        }
    }

    fn stream(&mut self, frame: &Value, out: &mut Output) {
        // A subagent's replies come whole.
        if frame["parent_tool_use_id"].is_string() {
            return;
        }
        let event = &frame["event"];
        let index = event["index"]
            .as_u64()
            .and_then(|index| usize::try_from(index).ok());
        match text(event, "type") {
            "message_start" => {
                text(&event["message"], "id").clone_into(&mut self.reply);
                self.open = None;
                let usage = &event["message"]["usage"];
                let tokens = [
                    "input_tokens",
                    "cache_read_input_tokens",
                    "cache_creation_input_tokens",
                ];
                let tokens = tokens.map(|key| usage[key].as_u64().unwrap_or(0));
                let used = tokens.into_iter().fold(0, u64::saturating_add);
                if let Some(ContextUse { total, .. }) = self.context
                    && used > 0
                {
                    self.tell_context(ContextUse { used, total }, out);
                }
            }
            "content_block_start" => {
                let block = &event["content_block"];
                let kind = text(block, "type");
                self.open = index.map(|index| Block {
                    index,
                    thought: kind == "thinking",
                    put: None,
                });
                match kind {
                    // Shown at once: a file it writes takes long to arrive.
                    "tool_use" => {
                        let place = self.place(frame);
                        self.content
                            .tool_use(block, &place, &mut |event| out.event(event));
                    }
                    "text" => self.grow(frame, text(block, "text"), out),
                    "thinking" => self.grow(frame, text(block, "thinking"), out),
                    _ => {}
                }
            }
            "content_block_delta" => {
                let delta = &event["delta"];
                match text(delta, "type") {
                    "text_delta" => self.grow(frame, text(delta, "text"), out),
                    "thinking_delta" => self.grow(frame, text(delta, "thinking"), out),
                    _ => {}
                }
            }
            "content_block_stop" => self.open = None,
            _ => {}
        }
    }

    fn grow(&mut self, frame: &Value, more: &str, out: &mut Output) {
        let place = self.place(frame);
        let Some(open) = self.open.as_mut().filter(|_| !more.is_empty()) else {
            return;
        };
        let id = format!("{}:{}", self.reply, open.index);
        if open.put.is_some() {
            return out.event(Event::Append {
                id: EntryId::new(id),
                text: more.to_owned(),
            });
        }
        open.put = place.at;
        let mut entry = if open.thought {
            content::thought(&place, id, more)
        } else {
            content::answer(&place, id, more)
        };
        entry.status = EntryStatus::Running;
        entry.ended_at = None;
        out.event(Event::Put(Box::new(entry)));
    }

    fn user(&mut self, frame: &Value, out: &mut Output) {
        let place = self.place(frame);
        let results = self
            .content
            .tool_results(frame, &place, &mut |event| out.event(event));
        let hidden = either(frame, "isSynthetic", "isMeta") == &Value::Bool(true);
        if results || hidden {
            return;
        }
        let uuid = text(frame, "uuid");
        let entry = match content::said(uuid, &frame["message"]["content"]) {
            Said::Interrupted => Some(place.marker(uuid, MarkerKind::Interrupted, "")),
            Said::Output(said) => content::output(&place, uuid, &said),
            // The Chat has the Entry of what it sent; a subagent's prompt is its call's.
            Said::Message(message)
                if place.parent.is_none()
                    && !self.sent.iter().any(|(sent, _)| Some(*sent) == message.id) =>
            {
                Some(content::message(&place, uuid, message))
            }
            Said::Message(_) | Said::Notification | Said::Hidden => None,
        };
        if let Some(entry) = entry {
            out.event(Event::Put(Box::new(entry)));
        }
    }

    fn assistant(&mut self, frame: &Value, out: &mut Output) {
        if !self.seen.insert(text(frame, "uuid").to_owned()) {
            return;
        }
        let place = self.place(frame);
        let streams = place.parent.is_none() && frame["message"]["id"] == self.reply.as_str();
        // It comes before its block is closed, and ends what began to grow.
        let block = self.open.as_ref().filter(|_| streams);
        let began = block.and_then(|block| block.put);
        let block = block.map(|block| block.index);
        self.content
            .assistant(frame, block, &place, &mut |mut event| {
                if let (Event::Put(entry), Some(_)) = (&mut event, began) {
                    entry.at = began;
                }
                out.event(event);
            });
    }

    /// Claude Code asks, and waits.
    fn request(&mut self, frame: &Value, out: &mut Output) {
        let (id, request) = (text(frame, "request_id"), &frame["request"]);
        let place = self.place(frame);
        if let Some(waiting) = Waiting::new(id, request, &self.content, &place) {
            if let Some(call) = request["tool_use_id"].as_str() {
                self.content.asked.insert(call.to_owned());
            }
            out.event(Event::Put(Box::new(waiting.entry.clone())));
            self.waiting.insert(id.to_owned(), waiting);
            return;
        }
        let kind = text(request, "subtype");
        tracing::warn!(kind, "Claude Code asked something this Condr cannot carry");
        out.line(&json!({
            "type": "control_response",
            "response": {
                "subtype": "error",
                "request_id": id,
                "error": format!("{kind} is not supported by Condr"),
            },
        }));
        let entry = requests::unsupported(id, request, &place);
        out.event(Event::Put(Box::new(entry)));
    }

    fn withdraw(&mut self, frame: &Value, out: &mut Output) {
        if let Some(Waiting { mut entry, .. }) = self.waiting.remove(text(frame, "request_id")) {
            if let condr_core::chat::EntryContent::Request(request) = &mut entry.content {
                request.state = RequestState::Withdrawn;
            }
            out.event(Event::Put(Box::new(entry)));
        }
    }
}

impl Adapter for Live {
    fn command(&self) -> (Vec<String>, Vec<(String, String)>) {
        let mut arguments = match &self.start.conversation {
            StartFrom::New(id) => vec!["--session-id".to_owned(), id.clone()],
            StartFrom::Resume(id) => vec!["--resume".to_owned(), id.clone()],
            StartFrom::Fork { from, id, title } => {
                let fork = ["--resume", from, "--fork-session", "--session-id", id];
                let name = title.iter().map(|title| format!("--name={title}"));
                fork.map(str::to_owned).into_iter().chain(name).collect()
            }
        };
        if let Some(place) = &self.place {
            arguments.extend(["--resume-session-at".to_owned(), place.clone()]);
        }
        let settings = &self.start.settings;
        for (flag, value) in [("--model", &settings.model), ("--effort", &settings.effort)] {
            if let Some(value) = value {
                arguments.extend([flag.to_owned(), value.clone()]);
            }
        }
        let variables = [
            // The only word on when it is idle.
            ("CLAUDE_CODE_EMIT_SESSION_STATE_EVENTS", "1"),
            (
                "CLAUDE_AGENT_SDK_CLIENT_APP",
                concat!("condr/", env!("CARGO_PKG_VERSION")),
            ),
        ];
        let variables = variables.map(|(name, value)| (name.to_owned(), value.to_owned()));
        (arguments, variables.to_vec())
    }

    fn begin(&mut self, out: &mut Output) {
        // Only what its user has not switched off comes (ADR 0119).
        let request = json!({"subtype": "initialize", "promptSuggestions": true});
        self.ask(Asked::Initialize, request, out);
    }

    fn receive(&mut self, line: Value, out: &mut Output) {
        match text(&line, "type") {
            "system" => self.system(&line, out),
            "stream_event" => self.stream(&line, out),
            "assistant" => self.assistant(&line, out),
            "user" => self.user(&line, out),
            "result" => self.result(&line, out),
            "command_lifecycle" => self.lifecycle(&line, out),
            // One made before the last message was sent is late.
            "prompt_suggestion" if self.turn.is_none() && self.sent.is_empty() => {
                let message = MessagePart::Text(text(&line, "suggestion").to_owned());
                out.event(Event::Suggestion(vec![message]));
            }
            "control_request" => self.request(&line, out),
            "control_cancel_request" => self.withdraw(&line, out),
            "control_response" => self.answered(&line["response"], out),
            kind => tracing::debug!(kind, "a frame of Claude Code's shows nothing"),
        }
    }

    fn send(&mut self, message: Message, _steer: bool, out: &mut Output) {
        // A message during a Turn joins it by itself, at the next step.
        let mut content = Vec::new();
        let mut said = String::new();
        for part in message.parts {
            match part {
                Part::Text(text) => said.push_str(&text),
                Part::File { path, folder } => {
                    if said.ends_with(|before: char| !before.is_whitespace()) {
                        said.push(' ');
                    }
                    let end = if folder && !path.ends_with('/') {
                        "/"
                    } else {
                        ""
                    };
                    // Nothing escapes a quote there.
                    said.push_str(&if path.contains('"') {
                        format!("@{path}{end}")
                    } else {
                        format!("@\"{path}{end}\"")
                    });
                }
                Part::Image { mime, base64 } => content.push(json!({
                    "type": "image",
                    "source": {"type": "base64", "media_type": mime, "data": base64},
                })),
            }
        }
        // Last, since only there does it read a command or an `@`.
        let after = said.trim_start_matches('/');
        if message.literal && !after.is_empty() && after.len() < said.len() {
            let slashes = &said[..said.len() - after.len()];
            content.push(json!({"type": "text", "text": slashes}));
            content.push(json!({"type": "text", "text": after}));
        } else if !said.is_empty() {
            content.push(json!({"type": "text", "text": said}));
        }
        if let Title::Missing(before) = &mut self.title
            && before.len() < TITLED_BY
            && !said.is_empty()
        {
            if !before.is_empty() {
                before.push_str("\n\n");
            }
            before.push_str(&said_in(&said));
        }
        self.sent.push((message.id, false));
        out.line(&json!({
            "type": "user",
            "message": {"role": "user", "content": content},
            "parent_tool_use_id": null,
            "uuid": message.id.to_string(),
        }));
    }

    fn interrupt(&mut self, out: &mut Output) {
        // Without the second it goes on with what was steered.
        let request = json!({"subtype": "interrupt", "cancel_queued": true});
        self.ask(Asked::Interrupt, request, out);
    }

    fn stop_step(&mut self, step: &EntryId, out: &mut Output) {
        let started = self.started.iter();
        let mut of_step = started.filter(|(_, call)| *call == step.as_str());
        let task = of_step.next().map_or(step.as_str(), |(task, _)| task);
        let request = json!({"subtype": "stop_task", "task_id": task});
        self.ask(Asked::Stop(step.clone()), request, out);
    }

    fn watched(&mut self, out: &mut Output) {
        let commands = self.background.iter().filter(|task| task.kind == COMMAND);
        let commands = commands.filter_map(|task| Some((&task.id, self.started.get(&task.id)?)));
        let on_its_way = |call: &String| {
            let mut asked = self.asked.values();
            asked.any(|asked| matches!(asked, Asked::Output(of) if of == call))
        };
        let due: Vec<_> = commands
            .filter(|(_, call)| !on_its_way(call))
            .map(|(task, call)| (task.clone(), call.clone()))
            .collect();
        for (task, call) in due {
            let request = json!({"subtype": "get_task_output", "task_id": task});
            self.ask(Asked::Output(call), request, out);
        }
    }

    fn answer(&mut self, request: &EntryId, answer: &RequestAnswer, out: &mut Output) {
        let waiting = self.waiting.iter();
        let id = waiting
            .filter(|(_, waiting)| &waiting.entry.id == request)
            .map(|(id, _)| id.clone())
            .next();
        if let Some(id) = id
            && let Some(waiting) = self.waiting.remove(&id)
        {
            let response = waiting.answer(answer);
            out.line(&json!({
                "type": "control_response",
                "response": {"subtype": "success", "request_id": id, "response": response},
            }));
        }
    }

    fn change(&mut self, settings: &Settings, out: &mut Output) {
        merge(&mut self.start.settings, settings.clone());
        let mut requests = Vec::new();
        if let Some(model) = &settings.model {
            requests.push(json!({"subtype": "set_model", "model": model}));
        }
        if let Some(speed) = &settings.speed {
            self.settings.speed = Some(speed.clone());
        }
        // The Turn under way has had both.
        if let Some(turn) = &mut self.turn
            && (settings.speed.is_some() || settings.model.is_some())
        {
            turn.fast = false;
        }
        let mut settings = settings.clone();
        // A new effort alone switches it off.
        let ultracode = self.start.settings.ultracode.or(self.settings.ultracode);
        if settings.effort.is_some() && ultracode == Some(true) {
            settings.ultracode = ultracode;
        }
        let mut flags = flags(&settings).unwrap_or(json!({}));
        if let Some(effort) = &settings.effort {
            flags["effortLevel"] = json!(effort);
        }
        if flags != json!({}) {
            requests.push(json!({"subtype": "apply_flag_settings", "settings": flags}));
        }
        if let Some(mode) = &settings.mode {
            requests.push(json!({"subtype": "set_permission_mode", "mode": mode}));
        }
        for request in requests {
            self.ask(Asked::Change, request, out);
        }
    }

    fn ended(&mut self, stderr: &str) -> Option<ChatProblem> {
        if self.ready || self.problem.is_some() {
            return self.problem.take();
        }
        let said = stderr.trim();
        // It has not come as far as saying its version.
        if said.contains("unknown option") {
            return Some(ChatProblem {
                needed: Some(self.needed()),
                ..ChatProblem::new(ChatProblemKind::TooOld, said)
            });
        }
        Some(ChatProblem::new(startup_problem("", said), said))
    }
}

/// Fast mode and Ultracode as Claude Code's own settings; `None` for neither.
pub(super) fn flags(settings: &Settings) -> Option<Value> {
    let mut flags = serde_json::Map::new();
    if let Some(speed) = &settings.speed {
        flags.insert("fastMode".to_owned(), json!(speed == FAST_SPEED));
    }
    if let Some(ultracode) = settings.ultracode {
        flags.insert("ultracode".to_owned(), json!(ultracode));
    }
    (!flags.is_empty()).then_some(Value::Object(flags))
}

fn has_fast(model: &Value) -> bool {
    model["supportsFastMode"] == true
}

/// Why it could not start: by its reason, where it gives one, else by its words.
fn startup_problem(reason: &str, said: &str) -> ChatProblemKind {
    match reason {
        "resume_target_not_found" => ChatProblemKind::ConversationGone,
        "cli_version_too_old" => ChatProblemKind::TooOld,
        "session_held_by_background" => ChatProblemKind::HeldElsewhere,
        _ if reason.contains("signin") => ChatProblemKind::NotSignedIn,
        _ if said.contains("No conversation found") => ChatProblemKind::ConversationGone,
        _ if said.contains("is already in use") => ChatProblemKind::HeldElsewhere,
        _ => ChatProblemKind::StartFailed,
    }
}

fn is(id: &MessageId, value: &Value) -> bool {
    value.as_str().and_then(|value| value.parse().ok()) == Some(*id)
}

fn choice(id: &str, label: &str) -> ChatChoice {
    ChatChoice {
        id: id.to_owned(),
        label: label.to_owned(),
        description: None,
    }
}

/// As its own terminal names them; the protocol gives no names.
pub(super) fn mode_label(mode: &str) -> &str {
    match mode {
        "default" => "Manual",
        "acceptEdits" => "Accept edits",
        "plan" => "Plan",
        "auto" => "Auto",
        "bypassPermissions" => "Bypass permissions",
        "dontAsk" => "Don't ask",
        other => other,
    }
}
