//! Agents on the Agent Client Protocol, version 1 (ADR 0115): JSON-RPC over the CLI's input
//! and output, one line each. No Agent is named here: what one does beside the specification
//! is data in its [`AcpSpec`].
//!
//! `transcript` puts the updates together to Turns and Entries, with `tools` for the calls;
//! `requests` has what an Agent asks, `settings` its modes, models and commands, `past` what
//! needs a process without a Chat, and `trust` the folders a CLI trusts that does not ask here.

mod past;
mod requests;
mod settings;
#[cfg(test)]
mod tests;
mod tools;
mod transcript;
mod trust;

use self::requests::Asked;
use self::settings::{InUse, Setting};
use self::transcript::Transcript;
use super::adapter::{
    Adapter, Event, Message, Output, Part, Past, Protocol, RecordRead, Settings, Start, StartFrom,
    lacks_protocol,
};
use super::entries::{said, text};
use super::one_off::Runs;
use condr_core::chat::{
    ChatAbilities, ChatProblem, ChatProblemKind, ContextUse, EntryContent, EntryId, EntryStatus,
    MarkerKind, MessageId, MessagePart, RequestAnswer, TurnOutcome, Until, UserMessage,
    summary_line,
};
use condr_core::{AcpSpec, AcpSuggests, ChatSpec, parse_version};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::io;
use std::path::Path;
use url::Url;

const VERSION: u64 = 1;
/// Before a `/` that begins no command: ACP has no mark for that, and Agents look for one past
/// spaces and the ends of blocks. A zero-width space shows nowhere.
const NO_COMMAND: char = '\u{200b}';
/// What is known of a Turn that came to nothing, without a word.
const NO_REASON: &str =
    "it gave no answer and no reason: it may not be signed in, or its model refused";
/// JSON-RPC's own error, and ACP's.
const UNKNOWN_METHOD: i64 = -32601;
const CANCELLED: i64 = -32800;
const SIGN_IN: i64 = -32000;
const NOT_FOUND: i64 = -32002;

impl Protocol for AcpSpec {
    fn trusted(&self, directory: &Path) -> io::Result<Option<bool>> {
        self.trusted_folders
            .map(|kept| trust::is_trusted(&trust::file(kept)?, kept, directory))
            .transpose()
    }

    fn trust(&self, directory: &Path) -> io::Result<()> {
        let kept = self.trusted_folders.ok_or(io::ErrorKind::Unsupported)?;
        trust::trust(&trust::file(kept)?, kept.list, directory)
    }

    /// ACP does not tell.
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
        past::conversations(self, &Runs::default(), folder)
    }

    /// The Chat has them, as [`Event::Image`]: only a second process on the conversation
    /// could tell them again.
    fn image(
        &self,
        _directory: &Path,
        _session_id: &str,
        _entry: &EntryId,
        _index: usize,
    ) -> io::Result<Option<(String, Vec<u8>)>> {
        Ok(None)
    }

    fn adapter(&self, chat: &ChatSpec, start: Start) -> io::Result<Box<dyn Adapter>> {
        Ok(Box::new(Live::new(*self, chat, start)))
    }

    fn in_terminal(&self, settings: &Settings) -> Vec<String> {
        let Settings {
            mode,
            model,
            effort,
            ..
        } = settings;
        let model = model.as_deref().map(|id| {
            let name = self.model_ends.and_then(|end| id.rsplit_once(end));
            name.map_or(id, |(name, _)| name)
        });
        let values = [mode.as_deref(), model, effort.as_deref()];
        let set = self.terminal_flags.iter().zip(values);
        let set = set.filter_map(|(flag, value)| Some([(*flag)?, value?]));
        set.flatten().map(str::to_owned).collect()
    }
}

/// `initialize`'s parameters.
fn hello(spec: &AcpSpec) -> Value {
    let mut capabilities = json!({
        "elicitation": { "form": {} },
        "session": { "compaction": {}, "notices": {}, "promptSuggestions": {} },
        "plan": {},
        "subagents": {},
    });
    if let Some(own) = spec.extensions {
        capabilities["_meta"] = json!({ (own.trust_capability): { "interactive": true } });
    }
    json!({
        "protocolVersion": VERSION,
        "clientCapabilities": capabilities,
        "clientInfo": {
            "name": "condr",
            "title": "Condr",
            "version": env!("CARGO_PKG_VERSION"),
        },
    })
}

/// What a request of Condr's was for.
enum Awaited {
    Initialize,
    /// The conversation, new or gone on with.
    Open,
    /// Nothing: see [`Live::opened`].
    Settle,
    /// The first of `changes`.
    Change,
    Prompt,
    /// The next message's suggestion, by how many were sent before.
    Suggestion(u64),
}

/// One CLI, with one conversation.
struct Live {
    spec: AcpSpec,
    oldest: [u32; 3],
    abilities: ChatAbilities,
    start: Start,
    last_id: u64,
    awaited: HashMap<u64, Awaited>,
    /// What the Agent can do, as it said.
    capabilities: Value,
    /// The conversation is there, new or gone on with.
    opened: bool,
    /// The Agent has asked about the folder by now, if it will.
    settled: bool,
    /// It is told again, though nobody asked.
    muted: bool,
    /// Something was told of the conversation.
    told: bool,
    ready: bool,
    transcript: Transcript,
    in_use: InUse,
    offered: Option<condr_core::chat::ChatOffer>,
    reported: Option<Settings>,
    /// Settings on their way, one after the other, since one may bring others with it.
    changes: VecDeque<(Setting, String)>,
    /// The message that waits for them.
    held: Option<Message>,
    asked: Vec<Asked>,
    /// The Turn under way is to end.
    interrupted: bool,
    /// How many messages were sent.
    prompts: u64,
    /// The request to trust the folder, which waits for the person.
    trust: Option<Value>,
    /// The Requests that were refused with a reason, which goes as the next message.
    reasons: Vec<(EntryId, String)>,
}

impl Live {
    fn new(spec: AcpSpec, chat: &ChatSpec, start: Start) -> Self {
        Self {
            spec,
            oldest: chat.oldest,
            abilities: ChatAbilities::of(chat),
            transcript: Transcript::new(spec, &start.directory),
            start,
            last_id: 0,
            awaited: HashMap::new(),
            capabilities: Value::Null,
            opened: false,
            settled: false,
            muted: false,
            told: false,
            ready: false,
            in_use: InUse::default(),
            offered: None,
            reported: None,
            changes: VecDeque::new(),
            held: None,
            asked: Vec::new(),
            interrupted: false,
            prompts: 0,
            trust: None,
            reasons: Vec::new(),
        }
    }

    fn call(&mut self, method: &str, params: Value, awaited: Awaited, out: &mut Output) {
        self.last_id += 1;
        self.awaited.insert(self.last_id, awaited);
        out.line(&json!({
            "jsonrpc": "2.0",
            "id": self.last_id,
            "method": method,
            "params": params,
        }));
    }

    fn answered(&mut self, awaited: Awaited, answer: Result<Value, Value>, out: &mut Output) {
        match awaited {
            Awaited::Initialize => match answer {
                Ok(answer) => self.initialized(answer, out),
                Err(error) => out.event(Event::Problem(self.problem(&error))),
            },
            Awaited::Open => match answer {
                Ok(answer) => self.opened(&answer, out),
                Err(error) => out.event(Event::Problem(self.problem(&error))),
            },
            Awaited::Settle => {
                self.settled = true;
                self.get_ready(out);
            }
            Awaited::Change => {
                let change = self.changes.pop_front();
                match (answer, change) {
                    (Ok(answer), Some((setting, value))) => {
                        if !answer["configOptions"].is_array() {
                            self.in_use.now(setting, &value);
                        }
                        self.in_use.answered(&answer);
                    }
                    (Err(error), _) => {
                        self.transcript
                            .mark(None, MarkerKind::Notice, said(&error), out);
                        // What the Chat shows is what it asked for until it is told otherwise.
                        self.reported = None;
                    }
                    _ => {}
                }
                self.tell(out);
                self.go_on(out);
            }
            Awaited::Prompt => self.returned(answer, out),
            Awaited::Suggestion(prompts) => {
                let said = answer.unwrap_or_default();
                if prompts == self.prompts {
                    self.suggested(text(&said, "suggestion"), out);
                }
            }
        }
    }

    fn initialized(&mut self, answer: Value, out: &mut Output) {
        let version = &answer["protocolVersion"];
        if *version != VERSION {
            let error = format!("it speaks version {version} of ACP, and Condr version {VERSION}");
            let problem = ChatProblem::new(ChatProblemKind::StartFailed, error);
            return out.event(Event::Problem(problem));
        }
        let own = self
            .spec
            .extensions
            .and_then(|own| answer.pointer(own.version));
        let found = answer["agentInfo"]["version"]
            .as_str()
            .or(own.and_then(Value::as_str));
        // An unreadable version is taken for a new one.
        if let Some(found) = found.and_then(parse_version)
            && found < self.oldest
        {
            let [found, needed] = [found, self.oldest]
                .map(|[major, minor, patch]| format!("{major}.{minor}.{patch}"));
            let problem = ChatProblem {
                needed: Some(needed),
                found: Some(found),
                ..ChatProblem::new(ChatProblemKind::TooOld, "")
            };
            return out.event(Event::Problem(problem));
        }
        self.capabilities = answer["agentCapabilities"].clone();
        self.in_use.takes_images = self.capabilities["promptCapabilities"]["image"] == true;
        self.open(out);
    }

    fn open(&mut self, out: &mut Output) {
        let loads = self.capabilities["loadSession"] == true;
        let resumes = self.capabilities["sessionCapabilities"]["resume"].is_object();
        let mut params = json!({
            "cwd": self.start.directory.to_string_lossy(),
            "mcpServers": [],
        });
        let method = match self.start.conversation.clone() {
            // It offers no fork.
            StartFrom::New(_) | StartFrom::Fork { .. } => "session/new",
            StartFrom::Resume(session) => {
                params["sessionId"] = session.clone().into();
                self.transcript.session = Some(session);
                if self.start.load && loads {
                    self.transcript.load();
                    "session/load"
                } else {
                    if std::mem::take(&mut self.start.load) {
                        out.event(Event::Loaded);
                        let text = "It cannot show what was said before.".to_owned();
                        self.transcript.mark(None, MarkerKind::Notice, text, out);
                    }
                    self.muted = !resumes;
                    if resumes {
                        "session/resume"
                    } else {
                        "session/load"
                    }
                }
            }
        };
        self.call(method, params, Awaited::Open, out);
    }

    fn opened(&mut self, answer: &Value, out: &mut Output) {
        if let Some(session) = answer["sessionId"].as_str() {
            self.transcript.session = Some(session.to_owned());
        }
        self.opened = true;
        let loaded = std::mem::take(&mut self.start.load);
        let muted = std::mem::take(&mut self.muted);
        if (loaded || muted) && self.spec.gone.is_none() && !self.told {
            let problem = ChatProblem::new(ChatProblemKind::ConversationGone, "");
            return out.event(Event::Problem(problem));
        }
        if loaded {
            self.transcript.loaded(out);
            out.event(Event::Loaded);
        }
        if let Some(session) = &self.transcript.session {
            out.event(Event::Session(session.clone()));
        }
        self.in_use.answered(answer);
        self.tell(out);
        // It asks about the folder just after this answer, and before that to another request:
        // one no Agent knows, since any would do.
        if self.spec.extensions.is_some() {
            self.call("_condr/settle", json!({}), Awaited::Settle, out);
        } else {
            self.settled = true;
        }
        let settings = std::mem::take(&mut self.start.settings);
        self.changes.extend(settings::each(&settings));
        self.go_on(out);
    }

    /// Tells what the Agent offers and uses, where that changed.
    fn tell(&mut self, out: &mut Output) {
        if !self.opened {
            return;
        }
        let offer = self.in_use.offer(self.abilities);
        if self.offered.as_ref() != Some(&offer) {
            self.offered = Some(offer.clone());
            out.event(Event::Offer(offer));
        }
        let settings = self.in_use.report();
        if self.reported.as_ref() != Some(&settings) {
            self.reported = Some(settings.clone());
            out.event(Event::Settings(settings));
        }
    }

    /// Sends the next setting, or what waited for the last of them.
    fn go_on(&mut self, out: &mut Output) {
        let session = self.transcript.session.clone().unwrap_or_default();
        while let Some((setting, value)) = self.changes.front() {
            if let Some((method, params)) = self.in_use.change(&session, *setting, value) {
                return self.call(method, params, Awaited::Change, out);
            }
            tracing::debug!("an Agent on ACP has no setting {setting:?}");
            self.changes.pop_front();
        }
        if let Some(message) = self.held.take() {
            self.prompt(message, out);
        }
        self.get_ready(out);
    }

    /// A message can go once the settings are in and the folder is trusted.
    fn get_ready(&mut self, out: &mut Output) {
        let waits =
            !self.opened || !self.settled || !self.changes.is_empty() || self.trust.is_some();
        if !waits && !std::mem::replace(&mut self.ready, true) {
            out.event(Event::Ready);
        }
    }

    fn prompt(&mut self, message: Message, out: &mut Output) {
        let mut prompt = Vec::new();
        let mut left_out = false;
        for part in &message.parts {
            prompt.push(match part {
                Part::Text(text) if message.literal && text.trim_start().starts_with('/') => {
                    json!({ "type": "text", "text": format!("{NO_COMMAND}{text}") })
                }
                Part::Text(text) => json!({ "type": "text", "text": text }),
                Part::File { path, .. } => {
                    let whole = self.start.directory.join(path);
                    let uri = Url::from_file_path(&whole)
                        .map_or_else(|()| whole.to_string_lossy().into_owned(), String::from);
                    json!({ "type": "resource_link", "name": path, "uri": uri })
                }
                Part::Image { mime, base64 } if self.in_use.takes_images => {
                    json!({ "type": "image", "mimeType": mime, "data": base64 })
                }
                Part::Image { .. } => {
                    left_out = true;
                    continue;
                }
            });
        }
        if left_out {
            let text = "It takes no images, so they were left out.".to_owned();
            self.transcript.mark(None, MarkerKind::Notice, text, out);
        }
        self.transcript.expect(message.id);
        self.interrupted = false;
        self.prompts += 1;
        let params = json!({ "sessionId": self.transcript.session, "prompt": prompt });
        self.call("session/prompt", params, Awaited::Prompt, out);
    }

    /// The prompt returned, which ends its Turn.
    fn returned(&mut self, answer: Result<Value, Value>, out: &mut Output) {
        let (outcome, detail, problem) = match answer {
            Ok(answer) => {
                self.count(&answer, out);
                let tokens = self.spec.tokens.and_then(|tokens| answer.pointer(tokens));
                let cut = tokens.is_some_and(|tokens| *tokens == 0);
                let (outcome, detail) = match text(&answer, "stopReason") {
                    "end_turn" if cut && self.interrupted => (TurnOutcome::Interrupted, None),
                    "end_turn" if cut && self.transcript.is_unheard() => {
                        (TurnOutcome::Failed, Some(NO_REASON.to_owned()))
                    }
                    reason => stopped(reason),
                };
                (outcome, detail, None)
            }
            Err(error) => {
                let problem = self.problem(&error);
                let problem = Some(problem).filter(|p| p.kind == ChatProblemKind::NotSignedIn);
                (TurnOutcome::Failed, Some(said(&error)), problem)
            }
        };
        self.transcript.heard(out);
        self.end(outcome, detail, out);
        if let Some(problem) = problem {
            out.event(Event::Problem(problem));
        }
    }

    /// The Turn under way is over.
    fn end(&mut self, outcome: TurnOutcome, detail: Option<String>, out: &mut Output) {
        self.withdraw(|asked| asked.entry.parent.is_none(), out);
        self.transcript.end(outcome, detail, out);
        // The Chat closed all of the Turn, and a subagent that works on still asks.
        for asked in &self.asked {
            out.event(Event::Put(Box::new(asked.entry.clone())));
        }
        self.give_reasons(out);
    }

    /// The tokens in use, where the Agent has them only here.
    fn count(&self, answer: &Value, out: &mut Output) {
        let used = |own: &'static condr_core::AcpExtensions| {
            let used = answer.pointer(own.tokens)?.as_u64()?;
            let total = self.in_use.model_tokens(own.model_tokens)?;
            // After a compaction it does not know them yet.
            (used > 0).then_some(ContextUse { used, total })
        };
        if let Some(context) = self.spec.extensions.and_then(used) {
            out.event(Event::Context(context));
        }
    }

    /// No Turn is under way, so the reasons requests were refused for can go, in one prompt:
    /// the Agent is to know them all before it tries again.
    fn give_reasons(&mut self, out: &mut Output) {
        let reasons = std::mem::take(&mut self.reasons);
        if reasons.is_empty() {
            return;
        }
        let ids: Vec<_> = reasons
            .iter()
            .map(|_| MessageId::from_uuid(uuid::Uuid::now_v7()))
            .collect();
        for (&message, (request, _)) in ids.iter().zip(&reasons) {
            let request = request.clone();
            out.event(Event::SentFor { message, request });
        }
        let texts: Vec<_> = reasons.into_iter().map(|(_, text)| text).collect();
        self.prompt(
            Message {
                id: ids[0],
                parts: vec![Part::Text(texts.join("\n\n"))],
                literal: true,
            },
            out,
        );
        // The Chat did not send it, so it has to be told that a Turn is on.
        self.transcript.heard(out);
        for (id, text) in ids.into_iter().zip(texts) {
            let summary = summary_line(&text);
            let message = UserMessage {
                id: Some(id),
                sender: None,
                parts: vec![MessagePart::Text(text)],
                steered: false,
                unconfirmed: false,
            };
            let place = self.transcript.place(None);
            let entry = place.entry(id.to_string(), summary, EntryContent::User(message));
            out.event(Event::Put(Box::new(entry)));
        }
    }

    /// Takes back those of what waits for an answer that nobody can give any more.
    fn withdraw(&mut self, which: impl Fn(&Asked) -> bool, out: &mut Output) {
        for asked in self.asked.extract_if(.., |asked| which(asked)) {
            let result = asked.cancelled();
            out.line(&json!({ "jsonrpc": "2.0", "id": asked.rpc, "result": result }));
            out.event(Event::Put(Box::new(asked.withdrawn())));
        }
    }

    fn updated(&mut self, params: &Value, out: &mut Output) {
        let update = &params["update"];
        let main = self.transcript.is_main(params);
        let kind = text(update, "sessionUpdate");
        match kind {
            "available_commands_update" if main => {
                self.in_use.told_commands(&update["availableCommands"]);
                self.tell(out);
            }
            "config_option_update" if main => {
                self.in_use.told_options(&update["configOptions"]);
                self.tell(out);
            }
            "current_mode_update" if main => {
                self.in_use
                    .now(Setting::Mode, text(update, "currentModeId"));
                self.tell(out);
            }
            "session_info_update" if main => {
                if let Some(title) = update["title"].as_str() {
                    out.event(Event::Title(title.to_owned()));
                }
            }
            "usage_update" if main => {
                if let (Some(used), Some(total)) =
                    (update["used"].as_u64(), update["size"].as_u64())
                {
                    out.event(Event::Context(ContextUse { used, total }));
                }
            }
            // The Agent's to keep up to date, whatever is under way.
            "prompt_suggestions_update" if main => {
                let all = update["suggestions"].as_array();
                let first = (all.into_iter().flatten())
                    .find_map(|suggestion| self.transcript.message(&suggestion["prompt"]));
                out.event(Event::Suggestion(first.unwrap_or_default()));
            }
            // A subagent's own.
            "available_commands_update"
            | "config_option_update"
            | "current_mode_update"
            | "session_info_update"
            | "usage_update"
            | "prompt_suggestions_update" => {}
            _ if self.spec.ended == Some(kind) => {
                if main && self.transcript.is_by_itself() {
                    let (outcome, detail) = stopped(text(update, "stopReason"));
                    self.end(outcome, detail, out);
                }
            }
            _ => {
                self.told = true;
                if !self.muted {
                    self.transcript.update(params, out);
                }
            }
        }
    }

    /// An Agent's own notification of what the specification has no word for.
    fn told(&mut self, params: &Value, out: &mut Output) {
        let update = &params["update"];
        let child = text(update, "child_session_id");
        let main = self.transcript.is_main(params);
        match text(update, "sessionUpdate") {
            "subagent_spawned" => {
                self.transcript
                    .child_began(child, text(update, "description"), out);
            }
            "subagent_finished" => {
                let status = match text(update, "status") {
                    "completed" => EntryStatus::Completed,
                    "failed" => EntryStatus::Failed,
                    "cancelled" => EntryStatus::Interrupted,
                    _ => EntryStatus::Unknown,
                };
                self.transcript.child_ended(child, status, out);
            }
            "auto_compact_completed" if main => self.transcript.compacted(out),
            "turn_completed" if main && self.transcript.is_by_itself() => {
                let (outcome, detail) = stopped(text(update, "stop_reason"));
                self.end(outcome, detail, out);
            }
            _ => {}
        }
    }

    /// An Agent's own way to say what its user may send next, which is late once that was sent.
    fn suggested(&self, text: &str, out: &mut Output) {
        if !self.is_prompted() && !self.transcript.is_by_itself() {
            let message = vec![MessagePart::Text(text.to_owned())];
            out.event(Event::Suggestion(message));
        }
    }

    fn asks(&mut self, method: &str, params: &Value, rpc: Value, out: &mut Output) {
        if self.spec.refused.contains(&method) {
            return refuse_unknown(&rpc, method, out);
        }
        let own = self.spec.extensions;
        if own.is_some_and(|own| own.trust == method) {
            self.trust = Some(rpc);
            self.ready = false;
            let problem = ChatProblem::new(ChatProblemKind::FolderNotTrusted, "");
            return out.event(Event::Problem(problem));
        }
        let call = &params["toolCall"];
        let part = if call.is_object() { call } else { params };
        let lane = self.transcript.lane(params, part, out);
        let rpc_id = rpc.clone();
        let asked = match method {
            "session/request_permission" => {
                let call = self.transcript.asked_for(lane, call, out);
                let (place, id) = self.transcript.next(lane, out);
                Asked::permission(&place, id, rpc_id, &call, &params["options"])
            }
            "elicitation/create" if params["mode"] == "form" => {
                let (place, id) = self.transcript.next(lane, out);
                let own_words = self.spec.own_words;
                Some(Asked::form(&place, id, rpc_id, params, own_words))
            }
            _ if own.is_some_and(|own| own.question == method) => {
                let (place, id) = self.transcript.next(lane, out);
                Some(Asked::questions(&place, id, rpc_id, params))
            }
            _ if own.is_some_and(|own| own.plan == method) => {
                let (place, id) = self.transcript.next(lane, out);
                Some(Asked::plan(&place, id, rpc_id, params))
            }
            _ => None,
        };
        match asked {
            Some(asked) => {
                out.event(Event::Put(Box::new(asked.entry.clone())));
                self.asked.push(asked);
            }
            None => {
                refuse_unknown(&rpc, method, out);
                let place = self.transcript.place(lane);
                let id = self.transcript.id();
                let entry = requests::unsupported(&place, id, method, params);
                out.event(Event::Put(Box::new(entry)));
            }
        }
    }

    /// The Agent takes back a request of its own, which still wants an answer.
    fn takes_back(&mut self, rpc: &Value, out: &mut Output) {
        if let Some(index) = self.asked.iter().position(|asked| asked.rpc == *rpc) {
            let asked = self.asked.remove(index);
            refuse(rpc, CANCELLED, "Request cancelled", out);
            out.event(Event::Put(Box::new(asked.withdrawn())));
        }
    }

    fn problem(&self, error: &Value) -> ChatProblem {
        let code = error["code"].as_i64();
        let kind = if code == Some(SIGN_IN) {
            ChatProblemKind::NotSignedIn
        } else if matches!(self.start.conversation, StartFrom::Resume(_))
            && (code == Some(NOT_FOUND)
                || self
                    .spec
                    .gone
                    .is_some_and(|gone| error.to_string().contains(gone)))
        {
            ChatProblemKind::ConversationGone
        } else {
            ChatProblemKind::StartFailed
        };
        ChatProblem::new(kind, said(error))
    }

    fn is_prompted(&self) -> bool {
        let prompt = |awaited: &Awaited| matches!(awaited, Awaited::Prompt);
        self.awaited.values().any(prompt)
    }
}

impl Adapter for Live {
    fn command(&self) -> (Vec<String>, Vec<(String, String)>) {
        (Vec::new(), Vec::new())
    }

    fn begin(&mut self, out: &mut Output) {
        self.call("initialize", hello(&self.spec), Awaited::Initialize, out);
    }

    fn receive(&mut self, mut line: Value, out: &mut Output) {
        let params = line["params"].take();
        let own = self.spec.extensions.map(|own| own.notification);
        match (line["method"].as_str(), line.get("id")) {
            (Some(method), Some(id)) => self.asks(method, &params, id.clone(), out),
            (Some("session/update"), None) => self.updated(&params, out),
            (Some("$/cancel_request"), None) => self.takes_back(&params["requestId"], out),
            (Some(method), None) if Some(method) == own => self.told(&params, out),
            (Some(method), None) if matches!(self.spec.suggests, Some(AcpSuggests::Tells(own)) if own == method) =>
            {
                // One, or several in its place.
                let (one, all) = (&params["suggestion"], &params["suggestions"]);
                let first = [one, &all[0]].into_iter().filter_map(Value::as_str);
                let first = first.into_iter().find(|said| !said.is_empty());
                if self.transcript.is_main(&params) {
                    self.suggested(first.unwrap_or_default(), out);
                }
            }
            (Some(method), None) => {
                tracing::debug!("an Agent on ACP told of {method}, which is not shown");
            }
            (None, id) => {
                let awaited = id
                    .and_then(Value::as_u64)
                    .and_then(|id| self.awaited.remove(&id));
                let Some(awaited) = awaited else {
                    tracing::debug!("an Agent on ACP wrote a line that answers nothing");
                    return;
                };
                let answer = match line.get_mut("error") {
                    Some(error) => Err(error.take()),
                    None => Ok(line["result"].take()),
                };
                self.answered(awaited, answer, out);
            }
        }
    }

    fn send(&mut self, message: Message, steer: bool, out: &mut Output) {
        if steer || !self.opened {
            return out.event(Event::Undelivered(message.id));
        }
        // A setting changed just before is for this message too.
        if self.changes.is_empty() {
            self.prompt(message, out);
        } else {
            self.held = Some(message);
        }
    }

    fn interrupt(&mut self, out: &mut Output) {
        self.reasons.clear();
        if let Some(message) = self.held.take() {
            out.event(Event::Undelivered(message.id));
            return;
        }
        let params = json!({ "sessionId": self.transcript.session });
        out.line(&json!({ "jsonrpc": "2.0", "method": "session/cancel", "params": params }));
        self.interrupted = true;
        self.withdraw(|_| true, out);
        // No prompt returns for it.
        if self.transcript.is_by_itself() {
            self.end(TurnOutcome::Interrupted, None, out);
        }
    }

    fn answer(&mut self, request: &EntryId, answer: &RequestAnswer, out: &mut Output) {
        let waits = |asked: &Asked| asked.entry.id == *request;
        let Some(index) = self.asked.iter().position(waits) else {
            tracing::debug!("a Request was answered that no longer waits");
            return;
        };
        let asked = self.asked.remove(index);
        let (result, reason) = asked.result(answer);
        out.line(&json!({ "jsonrpc": "2.0", "id": asked.rpc, "result": result }));
        if let Some(reason) = reason {
            self.reasons.push((request.clone(), reason));
            // A subagent's may wait after every Turn is over.
            if !self.is_prompted() && !self.transcript.is_by_itself() {
                self.give_reasons(out);
            }
        }
    }

    fn change(&mut self, settings: &Settings, out: &mut Output) {
        let idle = self.changes.is_empty();
        for (setting, value) in settings::each(settings) {
            if self.in_use.change("", setting, &value).is_some() {
                self.changes.push_back((setting, value));
            } else {
                let setting = format!("{setting:?}").to_lowercase();
                let text = format!("It has no {setting} to change.");
                self.transcript.mark(None, MarkerKind::Notice, text, out);
            }
        }
        if idle {
            self.go_on(out);
        }
    }

    fn trust(&mut self, out: &mut Output) {
        if let Some(rpc) = self.trust.take() {
            let result = json!({ "outcome": "trust" });
            out.line(&json!({ "jsonrpc": "2.0", "id": rpc, "result": result }));
        }
        self.get_ready(out);
    }

    fn quiet(&mut self, out: &mut Output) {
        if self.asked.is_empty() && !self.is_prompted() && self.transcript.quiet(out) {
            self.end(TurnOutcome::Completed, None, out);
        }
    }

    fn suggest(&mut self, out: &mut Output) {
        if let Some(AcpSuggests::Answers(method)) = self.spec.suggests {
            let params = json!({
                "sessionId": self.transcript.session,
                "generation": self.prompts,
            });
            self.call(method, params, Awaited::Suggestion(self.prompts), out);
        }
    }

    fn ended(&mut self, stderr: &str) -> Option<ChatProblem> {
        let before = self.capabilities.is_null();
        before.then(|| lacks_protocol(stderr, self.oldest))?
    }
}

fn refuse_unknown(rpc: &Value, method: &str, out: &mut Output) {
    let error = format!("Condr does not support {method}");
    refuse(rpc, UNKNOWN_METHOD, &error, out);
}

fn refuse(rpc: &Value, code: i64, message: &str, out: &mut Output) {
    let error = json!({ "code": code, "message": message });
    out.line(&json!({ "jsonrpc": "2.0", "id": rpc, "error": error }));
}

/// How a Turn went by its stop reason. One this build does not know is no success.
fn stopped(reason: &str) -> (TurnOutcome, Option<String>) {
    match reason {
        "end_turn" => (TurnOutcome::Completed, None),
        "cancelled" => (TurnOutcome::Interrupted, None),
        "max_tokens" | "max_turn_requests" | "refusal" => {
            (TurnOutcome::Failed, Some(reason.to_owned()))
        }
        _ => (TurnOutcome::Unknown, Some(reason.to_owned())),
    }
}
