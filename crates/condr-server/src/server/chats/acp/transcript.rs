//! An Agent's conversation over ACP as the Chat's Turns and Entries (ADR 0115), the same
//! whether it happens or `session/load` tells it again.
//!
//! ACP version 1 names no Turns and does not say when one ends that no prompt began, nor
//! which texts are one, so this puts them together.

use super::{NO_COMMAND, tools};
use crate::server::chats::adapter::{Event, ImageSource, Output};
use crate::server::chats::entries::{Place, now, shown_path, text};
use condr_core::chat::{
    ChatImage, Entry, EntryContent, EntryId, EntryStatus, MarkerKind, MessageId, MessagePart,
    TodoItem, TodoStatus, TurnId, TurnOutcome, UserMessage, plain_text, summary_line,
};
use condr_core::group::said_in;
use condr_core::{AcpChild, AcpSpec, real_path};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use url::Url;

pub(super) struct Transcript {
    spec: AcpSpec,
    /// The Chat's, as given and real.
    directories: Vec<PathBuf>,
    /// The main conversation, once it has an id.
    pub(super) session: Option<String>,
    /// It is told again, not happening.
    loading: bool,
    /// The message the last compaction's summary came as.
    summary: Option<Value>,
    /// What the ids begin with that no CLI gives.
    ids: String,
    last_id: u64,
    /// When the update at hand was made, where that is told, and the one before it.
    at: Option<u64>,
    before: Option<u64>,
    /// The message of the prompt that began no Turn yet.
    expected: Option<MessageId>,
    turn: Option<Turn>,
    /// The error the Turn at hand came to, where its prompt will not say so.
    failure: Option<String>,
    /// What a person said, of which more may follow.
    user: Option<User>,
    growing: Option<Growing>,
    children: Vec<Child>,
    calls: Vec<Call>,
    /// The ids of every call so far. Some models number theirs anew in each answer.
    called: HashSet<String>,
    /// How often diffs were computed.
    #[cfg(test)]
    pub(super) diffed: usize,
}

struct Turn {
    id: TurnId,
    /// No prompt will return for it.
    by_itself: bool,
    /// The last thing in it is an answer.
    answered: bool,
}

struct User {
    /// The chunks of one message have the same id and the same notes.
    same: (Value, Value),
    synthetic: bool,
    at: Option<u64>,
    content: Vec<Value>,
}

/// An answer or a thought that is still written.
struct Growing {
    entry: Entry,
    /// The CLI's id of its message, where it gives one.
    message: Value,
}

/// A subagent's conversation.
struct Child {
    session: String,
    /// The call that started it, by its Entry.
    call: Place,
    active: bool,
    /// Its CLI says when it is over.
    tells: bool,
    growing: Option<Growing>,
}

/// Whose an update is: the main conversation's, or that of a subagent by its place in
/// [`Transcript::children`].
pub(super) type Lane = Option<usize>;

/// A call that is not over, or a subagent's, who may be heard of long after.
struct Call {
    /// All its updates in one.
    said: Value,
    lane: Lane,
    entry: Entry,
}

impl Transcript {
    pub(super) fn new(spec: AcpSpec, directory: &Path) -> Self {
        let mut directories = vec![directory.to_path_buf()];
        directories.extend(real_path(directory).ok().filter(|real| real != directory));
        Self {
            spec,
            directories,
            session: None,
            loading: false,
            summary: None,
            ids: uuid::Uuid::new_v4().to_string(),
            last_id: 0,
            at: None,
            before: None,
            expected: None,
            turn: None,
            failure: None,
            user: None,
            growing: None,
            children: Vec::new(),
            calls: Vec::new(),
            called: HashSet::new(),
            #[cfg(test)]
            diffed: 0,
        }
    }

    /// The conversation is told again from its beginning, until [`Self::loaded`].
    pub(super) fn load(&mut self) {
        self.loading = true;
    }

    pub(super) fn loaded(&mut self, out: &mut Output) {
        self.before = self.at;
        self.end_told(out);
        self.at = None;
        self.children.clear();
        self.loading = false;
        self.calls.clear();
    }

    pub(super) fn id(&mut self) -> String {
        self.last_id += 1;
        format!("{}:{}", self.ids, self.last_id)
    }

    /// When the update at hand was made; what is told again may not say.
    fn time(&self) -> Option<u64> {
        self.at.or((!self.loading).then(now))
    }

    pub(super) fn place(&self, lane: Lane) -> Place {
        let at = self.time();
        match lane {
            Some(child) => Place {
                at,
                ..self.children[child].call.clone()
            },
            None => Place {
                turn: self.turn.as_ref().map(|turn| turn.id.clone()),
                parent: None,
                at,
            },
        }
    }

    // Turns.

    /// A prompt went out for `message`, whose Turn begins once the Agent is heard at it.
    pub(super) fn expect(&mut self, message: MessageId) {
        self.expected = Some(message);
    }

    /// A prompt went out, and nothing came of it so far.
    pub(super) fn is_unheard(&self) -> bool {
        self.expected.is_some()
    }

    pub(super) fn is_by_itself(&self) -> bool {
        self.turn.as_ref().is_some_and(|turn| turn.by_itself)
    }

    pub(super) fn begin(&mut self, message: Option<MessageId>, out: &mut Output) {
        let id = match message {
            Some(message) => message.to_string(),
            None => self.id(),
        };
        let id = TurnId::new(id);
        // A subagent may be heard of long after its call, and goes on through this Turn.
        let (spec, children) = (self.spec, &self.children);
        self.calls.retain(|call| {
            tools::is_subagent(&spec, &call.said)
                || call.lane.is_some_and(|child| children[child].active)
        });
        self.turn = Some(Turn {
            id: id.clone(),
            by_itself: message.is_none(),
            answered: false,
        });
        out.event(Event::TurnStarted {
            id,
            message,
            at: self.time(),
        });
    }

    /// The Agent is heard of: it has the prompt.
    pub(super) fn heard(&mut self, out: &mut Output) {
        if self.turn.is_none()
            && let Some(message) = self.expected.take()
        {
            self.begin(Some(message), out);
        }
    }

    /// The Agent works: on the prompt, or by itself.
    fn work(&mut self, out: &mut Output) {
        self.heard(out);
        if self.turn.is_none() {
            self.begin(None, out);
        }
    }

    pub(super) fn end(&mut self, outcome: TurnOutcome, detail: Option<String>, out: &mut Output) {
        self.close(None, out);
        let (outcome, detail) = match self.failure.take() {
            Some(error) if outcome != TurnOutcome::Interrupted => {
                (TurnOutcome::Failed, Some(error))
            }
            _ => (outcome, detail),
        };
        if matches!(self.spec.child, Some(AcpChild::CallId | AcpChild::Call(_))) {
            let status = match outcome {
                TurnOutcome::Completed => EntryStatus::Completed,
                TurnOutcome::Interrupted => EntryStatus::Interrupted,
                _ => EntryStatus::Unknown,
            };
            for child in 0..self.children.len() {
                self.child_over(child, status, out);
            }
        }
        let Some(turn) = self.turn.take() else {
            return;
        };
        let children = &self.children;
        let open = self.calls.iter_mut().filter(|call| {
            let works = children
                .iter()
                .any(|child| child.active && child.is_of(call));
            call.entry.status == EntryStatus::Running && call.lane.is_none() && !works
        });
        for call in open {
            call.entry.status = EntryStatus::Unknown;
            // The Chat would take it for a completed one.
            if outcome == TurnOutcome::Completed {
                out.event(Event::Put(Box::new(call.entry.clone())));
            }
        }
        out.event(Event::TurnEnded {
            id: turn.id,
            outcome,
            detail,
            at: self.before.filter(|_| self.loading),
        });
        // The Chat closed all of the Turn, and these go on.
        for child in self.children.iter().filter(|child| child.active) {
            let call = self.calls.iter().find(|call| child.is_of(call));
            if let Some(call) = call {
                out.event(Event::Put(Box::new(call.entry.clone())));
            }
        }
    }

    /// Ends the Turn at hand of a conversation told again, which does not say how it went. One
    /// that came to an answer is taken as completed.
    fn end_told(&mut self, out: &mut Output) {
        self.settle_user(out);
        for call in &mut self.calls {
            if call.entry.status == EntryStatus::Running {
                call.entry.status = EntryStatus::Unknown;
                out.event(Event::Put(Box::new(call.entry.clone())));
            }
        }
        let answered = self.turn.as_ref().is_some_and(|turn| turn.answered);
        let outcome = if answered {
            TurnOutcome::Completed
        } else {
            TurnOutcome::Unknown
        };
        self.end(outcome, None, out);
    }

    /// Nothing was heard for a while and nothing waits for an answer: what the Agent began by
    /// itself is over, unless a tool still runs. Says whether that is its Turn too.
    pub(super) fn quiet(&mut self, out: &mut Output) -> bool {
        // One that is only pending, or whose Turn is over, may never be told of again.
        let runs = |calls: &[Call], lane: Lane| {
            calls
                .iter()
                .filter(|call| call.lane == lane && call.entry.status == EntryStatus::Running)
                .any(|call| call.said["status"] == "in_progress")
        };
        for child in 0..self.children.len() {
            let Child { active, tells, .. } = self.children[child];
            if active && !tells && !runs(&self.calls, Some(child)) {
                self.child_over(child, EntryStatus::Completed, out);
            }
        }
        self.is_by_itself() && !runs(&self.calls, None)
    }

    // Updates.

    /// Takes the parameters of one `session/update`, unless it is of the conversation as a
    /// whole, which the adapter reads.
    pub(super) fn update(&mut self, params: &Value, out: &mut Output) {
        self.before = self.at;
        self.at = self
            .spec
            .extensions
            .and_then(|own| params.pointer(own.time)?.as_u64());
        let update = &params["update"];
        let kind = text(update, "sessionUpdate");
        if self.has(self.spec.repeated, update) {
            return;
        }
        if kind != "user_message_chunk" {
            self.settle_user(out);
        }
        match kind {
            "user_message_chunk" => {
                if self.lane_of(params, update).is_none() {
                    self.user(update, out);
                }
            }
            // Some come for their notes alone.
            "agent_message_chunk" | "agent_thought_chunk" if update["content"]["text"] == "" => {}
            "agent_message_chunk" if self.has(self.spec.summary, update) => {
                if self.summary.replace(update["messageId"].clone())
                    != Some(update["messageId"].clone())
                {
                    self.heard(out);
                    self.compacted(out);
                }
            }
            "agent_message_chunk" | "agent_thought_chunk" => {
                let lane = self.lane(params, update, out);
                self.say(lane, kind == "agent_thought_chunk", update, out);
            }
            "tool_call" | "tool_call_update" => {
                let lane = self.lane(params, update, out);
                if let Some(index) = self.tool(lane, update, kind == "tool_call", out) {
                    self.let_go(index);
                }
            }
            "plan" => {
                let lane = self.lane(params, update, out);
                self.todo(lane, &update["entries"], out);
            }
            "plan_update" if update["plan"]["type"] == "items" => {
                let lane = self.lane(params, update, out);
                self.todo(lane, &update["plan"]["entries"], out);
            }
            "plan_update" if update["plan"]["type"] == "markdown" => {
                let lane = self.lane(params, update, out);
                self.plan(lane, &update["plan"], out);
            }
            "plan_removed" => out.event(Event::Todo(Vec::new())),
            "notice" => {
                self.heard(out);
                let lane = self.lane(params, update, out);
                let said = [text(update, "title"), text(update, "description")];
                let said: Vec<_> = said.into_iter().filter(|text| !text.is_empty()).collect();
                self.mark(lane, MarkerKind::Notice, said.join("\n"), out);
            }
            "compaction_update" => {
                let error = text(update, "error").to_owned();
                self.heard(out);
                match text(update, "status") {
                    "completed" => self.compacted(out),
                    "failed" => self.mark(None, MarkerKind::Failed, error, out),
                    _ => {}
                }
            }
            "subagent_update" => self.subagent(update, out),
            // The summary the model goes on from, and what Agents tell one another.
            "compaction_summary_chunk" | "session_message" | "session_message_chunk" => {}
            _ => {
                let lane = self.lane(params, update, out);
                self.unknown(lane, kind, out);
            }
        }
    }

    /// The conversation an update or a request is of, `part` being what may be marked with a
    /// subagent's: its id and title. `None` is the main one.
    fn lane_of<'a>(&self, params: &'a Value, part: &'a Value) -> Option<(&'a str, &'a str)> {
        match self.spec.child {
            Some(AcpChild::Noted(pointer)) => {
                if let Some(child) = part.pointer(pointer) {
                    return Some((text(child, "id"), text(child, "title")));
                }
            }
            // The model's own ids may have a colon too.
            Some(AcpChild::CallId) => {
                let child = text(part, "toolCallId").split_once(':');
                if let Some((child, _)) = child.filter(|(id, _)| uuid::Uuid::parse_str(id).is_ok())
                {
                    return Some((child, ""));
                }
            }
            Some(AcpChild::Call(pointer)) => {
                if let Some(call) = part.pointer(pointer).and_then(Value::as_str) {
                    return Some((call, ""));
                }
            }
            None => {}
        }
        let session = params["sessionId"].as_str()?;
        let main = self.session.as_ref().is_none_or(|main| main == session);
        (!main).then_some((session, ""))
    }

    pub(super) fn is_main(&self, params: &Value) -> bool {
        self.lane_of(params, &params["update"]).is_none()
    }

    /// The place of the next Entry, which the Agent works at, and its id.
    pub(super) fn next(&mut self, lane: Lane, out: &mut Output) -> (Place, String) {
        if lane.is_none() {
            self.work(out);
        }
        (self.place(lane), self.id())
    }

    /// The same, a subagent heard of for the first time taken up.
    pub(super) fn lane(&mut self, params: &Value, part: &Value, out: &mut Output) -> Lane {
        let Some((session, title)) = self.lane_of(params, part) else {
            // A request may name no more than the call, which was told of before it.
            let of = |call: &&Call| call.said["toolCallId"] == part["toolCallId"];
            return self.calls.iter().rfind(of)?.lane;
        };
        Some(self.child(session, title, false, out))
    }

    // What is said.

    fn user(&mut self, update: &Value, out: &mut Output) {
        let content = &update["content"];
        let audience = content["annotations"]["audience"].as_array();
        let for_agent = audience.is_some_and(|audience| !audience.contains(&json!("user")));
        if !self.loading {
            // What the Chat sent comes back, or the Agent was told something by its CLI.
            if self.expected.is_none()
                && !for_agent
                && let Some(said) = tools::block(&update["content"])
            {
                self.mark(None, MarkerKind::Notice, said, out);
            }
            return;
        }
        let same = match self.spec.message {
            Some(message) => (
                update.pointer(message).cloned().unwrap_or_default(),
                Value::Null,
            ),
            None => (update["messageId"].clone(), update["_meta"].clone()),
        };
        // Where nothing marks a message, one text after another is the next.
        let said = text(content, "text");
        let rest = self.spec.cuts_commands && said.starts_with(char::is_whitespace);
        let begins = |user: &User| {
            let after_text = user
                .content
                .last()
                .is_some_and(|last| last["type"] == "text");
            let unmarked = same.0.is_null() && same.1.is_null();
            unmarked && after_text && !said.is_empty() && !rest
        };
        let goes_on = |user: &User| user.same == same && !begins(user);
        if !self.user.as_ref().is_some_and(goes_on) {
            // Its time is of the message before, not of this one.
            let at = std::mem::replace(&mut self.at, self.before);
            self.end_told(out);
            self.at = at;
            self.user = Some(User {
                same,
                synthetic: self.is_synthetic(update),
                at,
                content: Vec::new(),
            });
        }
        let Some(user) = self.user.as_mut().filter(|_| !for_agent) else {
            return;
        };
        match (user.content.last_mut(), content["text"].as_str()) {
            (Some(last), Some(more)) if last["type"] == "text" => {
                let said = text(last, "text");
                // A file the message refers to, told again as its path.
                let file = said
                    .lines()
                    .last()
                    .is_some_and(|line| Path::new(line).is_absolute());
                let between = if file && !rest { "\n" } else { "" };
                last["text"] = format!("{said}{between}{more}").into();
            }
            _ => user.content.push(content.clone()),
        }
    }

    /// The file a link in a message is to.
    fn file(&self, content: &Value) -> Option<MessagePart> {
        let uri = text(content, "uri");
        let file = match Url::parse(uri) {
            _ if content["type"] != "resource_link" => None,
            Ok(url) => url.to_file_path().ok(),
            // Some have the bare path there.
            Err(_) => Some(PathBuf::from(uri)).filter(|path| path.has_root()),
        }?;
        let path = shown_path(&file.to_string_lossy(), &self.directories);
        Some(MessagePart::File(path))
    }

    /// A message the Agent suggests; `None` for one with anything but texts and files, since
    /// it would ask for something else without that.
    pub(super) fn message(&self, prompt: &Value) -> Option<Vec<MessagePart>> {
        let parts = prompt.as_array()?.iter().map(|content| {
            let text = content["text"]
                .as_str()
                .filter(|_| content["type"] == "text");
            text.map(|text| MessagePart::Text(text.to_owned()))
                .or_else(|| self.file(content))
        });
        parts.collect()
    }

    /// A message told again is whole: it begins its Turn.
    fn settle_user(&mut self, out: &mut Output) {
        let Some(user) = self.user.take() else {
            return;
        };
        let now = std::mem::replace(&mut self.at, user.at);
        self.begin(None, out);
        if !user.synthetic && !user.content.is_empty() {
            let id = EntryId::new(self.id());
            let mut images = 0;
            let parts = user.content.iter().map(|content| {
                if content["type"] == "image" {
                    images += 1;
                    return MessagePart::Image(image(&id, images - 1, content, out));
                }
                self.file(content).unwrap_or_else(|| {
                    let said = tools::block(content).unwrap_or_default();
                    let said = said.strip_prefix(NO_COMMAND).unwrap_or(&said);
                    MessagePart::Text(said.to_owned())
                })
            });
            let parts: Vec<_> = parts.collect();
            let summary = summary_line(&said_in(&plain_text(&parts)));
            let message = UserMessage {
                id: None,
                sender: None,
                parts,
                steered: false,
                unconfirmed: false,
            };
            let entry = self
                .place(None)
                .entry(id.as_str(), summary, EntryContent::User(message));
            out.event(Event::Put(Box::new(entry)));
        }
        self.at = now;
    }

    fn growing(&mut self, lane: Lane) -> &mut Option<Growing> {
        match lane {
            Some(child) => &mut self.children[child].growing,
            None => &mut self.growing,
        }
    }

    fn say(&mut self, lane: Lane, thought: bool, update: &Value, out: &mut Output) {
        let content = &update["content"];
        let Some(said) = tools::block(content) else {
            return self.unknown(lane, text(content, "type"), out);
        };
        let failure = self.spec.failure.filter(|_| lane.is_none() && !thought);
        if let Some(error) = failure.and_then(|failure| said.trim().strip_prefix(failure)) {
            self.begins(lane, out);
            self.failure = Some(error.to_owned());
            return;
        }
        let message = &update["messageId"];
        let whole = self.is_synthetic(update);
        if let Some(growing) = self.growing(lane)
            && !whole
            && growing.message == *message
            && matches!(growing.entry.content, EntryContent::Thought { .. }) == thought
            && let Some(text) = growing.entry.growing_text_mut()
        {
            text.push_str(&said);
            let id = growing.entry.id.clone();
            return out.event(Event::Append { id, text: said });
        }
        self.begins(lane, out);
        if let Some(turn) = self.turn.as_mut().filter(|_| lane.is_none()) {
            turn.answered = !thought;
        }
        let summary = summary_line(&said);
        let content = if thought {
            EntryContent::Thought { text: said }
        } else {
            EntryContent::Answer { text: said }
        };
        let id = self.id();
        let entry = Entry {
            status: EntryStatus::Running,
            ended_at: None,
            ..self.place(lane).entry(id, summary, content)
        };
        out.event(Event::Put(Box::new(entry.clone())));
        *self.growing(lane) = Some(Growing {
            entry,
            message: message.clone(),
        });
        if whole {
            self.close(lane, out);
        }
    }

    fn is_synthetic(&self, update: &Value) -> bool {
        let begins = |begins| text(&update["content"], "text").starts_with(begins);
        self.has(self.spec.synthetic, update)
            || self.loading && self.spec.from_cli.is_some_and(begins)
    }

    /// Whether the Agent's own `mark` is on the update.
    fn has(&self, mark: Option<&str>, update: &Value) -> bool {
        let marked = |mark: &Value| !mark.is_null() && *mark != false;
        mark.and_then(|mark| update.pointer(mark))
            .is_some_and(marked)
    }

    /// Something new comes, so what was written before it is whole.
    fn begins(&mut self, lane: Lane, out: &mut Output) {
        if lane.is_none() {
            self.work(out);
            if let Some(turn) = &mut self.turn {
                turn.answered = false;
            }
        }
        self.close(lane, out);
    }

    fn close(&mut self, lane: Lane, out: &mut Output) {
        let at = self.time();
        if let Some(Growing { mut entry, .. }) = self.growing(lane).take() {
            entry.status = EntryStatus::Completed;
            entry.ended_at = at;
            entry.summary = summary_line(entry.growing_text().map_or("", String::as_str));
            out.event(Event::Put(Box::new(entry)));
        }
    }

    pub(super) fn compacted(&mut self, out: &mut Output) {
        self.heard(out);
        self.mark(None, MarkerKind::Compacted, String::new(), out);
    }

    /// One line outside the conversation, which no Turn begins with.
    pub(super) fn mark(&mut self, lane: Lane, kind: MarkerKind, text: String, out: &mut Output) {
        self.close(lane, out);
        let id = self.id();
        let marker = self.place(lane).marker(id, kind, text);
        out.event(Event::Put(Box::new(marker)));
    }

    /// Once in a Turn for each kind, of which there may be thousands.
    fn unknown(&mut self, lane: Lane, kind: &str, out: &mut Output) {
        let place = self.place(lane);
        let within = place.turn.as_ref().map_or(&*self.ids, TurnId::as_str);
        let entry = Entry {
            status: EntryStatus::Unknown,
            ..place.entry(
                format!("{within}:{kind}"),
                summary_line(kind),
                EntryContent::Unknown {
                    kind: kind.to_owned(),
                },
            )
        };
        out.event(Event::Put(Box::new(entry)));
    }

    /// The to-do list as a whole, whose Entry is one in each Turn.
    fn todo(&mut self, lane: Lane, entries: &Value, out: &mut Output) {
        let entries = entries.as_array().into_iter().flatten();
        let items: Vec<_> = entries
            .map(|entry| TodoItem {
                text: text(entry, "content").to_owned(),
                status: match text(entry, "status") {
                    "in_progress" => TodoStatus::Running,
                    "completed" => TodoStatus::Completed,
                    _ => TodoStatus::Pending,
                },
            })
            .collect();
        if lane.is_none() {
            self.work(out);
            out.event(Event::Todo(items.clone()));
        }
        let place = self.place(lane);
        let within = match (&place.parent, &place.turn) {
            (Some(parent), _) => parent.as_str(),
            (None, turn) => turn.as_ref().map_or(&*self.ids, TurnId::as_str),
        };
        let now = items
            .iter()
            .find(|item| item.status == TodoStatus::Running)
            .or(items.last());
        let summary = summary_line(now.map_or("", |item| &item.text));
        let id = format!("todo:{within}");
        let entry = place.entry(id, summary, EntryContent::Todo(items));
        out.event(Event::Put(Box::new(entry)));
    }

    /// A plan written as Markdown, told whole each time it changes.
    fn plan(&mut self, lane: Lane, plan: &Value, out: &mut Output) {
        if lane.is_none() {
            self.work(out);
        }
        let text = text(plan, "content").to_owned();
        let id = format!("plan:{}", self::text(plan, "planId"));
        let entry = self
            .place(lane)
            .entry(id, summary_line(&text), EntryContent::Answer { text });
        out.event(Event::Put(Box::new(entry)));
    }

    // Tools.

    /// A call began or went on: `new` is `tool_call`. The place of its Entry, if it has one.
    fn tool(&mut self, lane: Lane, update: &Value, new: bool, out: &mut Output) -> Option<usize> {
        let id = text(update, "toolCallId");
        let of = |call: &Call| call.said["toolCallId"] == id;
        let finished = |call: &Call| tools::status(&call.said) != EntryStatus::Running;
        let known = self.calls.iter().rposition(of);
        let mut new = new;
        if self.spec.repeats_calls
            && !self.loading
            && self.called.contains(id)
            && known.is_none_or(|index| finished(&self.calls[index]))
        {
            // Another one with the id of one before says that it runs.
            new = update["status"] == "in_progress";
            if !new {
                return None;
            }
        }
        let known = known.filter(|index| !(new && finished(&self.calls[*index])));
        if let Some(index) = known {
            let changed = tools::merge(&self.spec, &mut self.calls[index].said, update);
            let status = tools::status(&self.calls[index].said);
            if status != EntryStatus::Running {
                self.child_ended(id, status, out);
            }
            // The Chat closed it with its Turn, so only its end is news.
            let over = lane.is_none() && self.turn.is_none();
            if !over || status != EntryStatus::Running {
                self.show(index, changed, out);
            }
            return Some(index);
        }
        if !new && self.called.contains(id) {
            tracing::debug!("an Agent told of a tool call that is over");
            return None;
        }
        self.begins(lane, out);
        let entry = if self.called.insert(id.to_owned()) {
            id.to_owned()
        } else {
            let next = self.id();
            format!("{id}:{next}")
        };
        let mut said = json!({});
        tools::merge(&self.spec, &mut said, update);
        Some(self.call(lane, entry, said, out))
    }

    fn call(&mut self, lane: Lane, id: String, said: Value, out: &mut Output) -> usize {
        let content = EntryContent::Unknown {
            kind: String::new(),
        };
        let entry = self.place(lane).entry(id, String::new(), content);
        self.calls.push(Call { said, lane, entry });
        self.show(self.calls.len() - 1, true, out);
        self.calls.len() - 1
    }

    /// Lets go of a call nothing more comes of: what it said may be long, and its Entry is the
    /// Chat's.
    fn let_go(&mut self, index: usize) {
        let said = &self.calls[index].said;
        let over = matches!(
            tools::status(said),
            EntryStatus::Completed | EntryStatus::Failed
        );
        if over && !tools::is_subagent(&self.spec, said) {
            self.calls.remove(index);
        }
    }

    #[cfg(test)]
    pub(super) fn calls_held(&self) -> usize {
        self.calls.len()
    }

    /// Shows the call as it is now, if that changed. Its diffs and images are only read again
    /// when what they come from `changed`.
    fn show(&mut self, index: usize, changed: bool, out: &mut Output) {
        let now = self.time();
        let call = &self.calls[index];
        let old = &call.entry;
        let diffs = match &old.content {
            EntryContent::Tool(tool) if !changed => tool.diffs.clone(),
            _ => {
                #[cfg(test)]
                {
                    self.diffed += 1;
                }
                for (index, content) in tools::images(&call.said).enumerate() {
                    image(&old.id, index, content, out);
                }
                tools::diffs(&self.spec, &call.said, &self.directories)
            }
        };
        let tool = tools::call(&self.spec, &old.id, &call.said, diffs, &self.directories);
        let works = |child: &Child| child.active && child.is_of(call);
        let status = if self.children.iter().any(works) {
            // A call that only started it is over at once.
            EntryStatus::Running
        } else {
            tools::status(&call.said)
        };
        let said = [&tool.title, &tool.input, &tool.name];
        let said = said.into_iter().find(|text| !text.is_empty());
        let entry = Entry {
            status,
            ended_at: match status {
                EntryStatus::Running => None,
                _ if old.status == status => old.ended_at,
                _ => now,
            },
            summary: summary_line(said.map_or("", |said| said)),
            content: EntryContent::Tool(tool),
            ..old.clone()
        };
        if entry == *old {
            return;
        }
        let more = more_output(old, &entry).map(str::to_owned);
        let id = entry.id.clone();
        self.calls[index].entry = entry.clone();
        out.event(match more {
            Some(text) => Event::Append { id, text },
            None => Event::Put(Box::new(entry)),
        });
    }

    /// The call a permission is asked for, with what the request says of it.
    pub(super) fn asked_for(&mut self, lane: Lane, said: &Value, out: &mut Output) -> Entry {
        let id = text(said, "toolCallId");
        let own = self.spec.request_ids.is_some_and(|own| id.starts_with(own));
        let call = if own {
            // Only what it is to run tells which one it is for.
            let runs = |call: &Call| tools::status(&call.said) == EntryStatus::Running;
            let asks = |call: &Call| call.said["rawInput"] == said["rawInput"];
            self.calls.iter().rposition(|call| runs(call) && asks(call))
        } else {
            self.tool(lane, said, false, out)
        };
        match call {
            Some(index) => self.calls[index].entry.clone(),
            None => {
                let id = EntryId::new(id);
                let diffs = tools::diffs(&self.spec, said, &self.directories);
                let tool = tools::call(&self.spec, &id, said, diffs, &self.directories);
                let summary = summary_line(&tool.title);
                self.place(lane)
                    .entry(id.as_str(), summary, EntryContent::Tool(tool))
            }
        }
    }

    // Subagents.

    fn subagent(&mut self, update: &Value, out: &mut Output) {
        let session = text(update, "sessionId");
        let title = update["title"].as_str().unwrap_or("");
        let state = &update["state"];
        match text(state, "state") {
            "idle" => {
                let status = match text(state, "stopReason") {
                    "end_turn" => EntryStatus::Completed,
                    "cancelled" => EntryStatus::Interrupted,
                    "refusal" => EntryStatus::Failed,
                    _ => EntryStatus::Unknown,
                };
                self.child_ended(session, status, out);
            }
            _ => self.child_began(session, title, out),
        }
    }

    /// The CLI told that a subagent works, and will tell when it no longer does.
    pub(super) fn child_began(&mut self, session: &str, title: &str, out: &mut Output) {
        self.child(session, title, true, out);
    }

    pub(super) fn child_ended(&mut self, session: &str, status: EntryStatus, out: &mut Output) {
        let known = |child: &Child| child.session == session;
        if let Some(child) = self.children.iter().position(known) {
            self.child_over(child, status, out);
        }
    }

    fn child_over(&mut self, child: usize, status: EntryStatus, out: &mut Output) {
        if !std::mem::replace(&mut self.children[child].active, false) {
            return;
        }
        self.close(Some(child), out);
        for index in 0..self.calls.len() {
            let call = &mut self.calls[index];
            if call.lane == Some(child) && call.entry.status == EntryStatus::Running {
                // Its end was never told.
                call.entry.status = EntryStatus::Unknown;
                out.event(Event::Put(Box::new(call.entry.clone())));
            }
            if self.children[child].is_of(&self.calls[index]) {
                let word = match status {
                    EntryStatus::Completed => "completed",
                    EntryStatus::Failed => "failed",
                    EntryStatus::Interrupted => "cancelled",
                    _ => "unknown",
                };
                self.calls[index].said["status"] = word.into();
                self.show(index, false, out);
            }
        }
    }

    /// The subagent whose conversation is `session`, at work. `tells` is whether its end will
    /// be told.
    fn child(&mut self, session: &str, title: &str, tells: bool, out: &mut Output) -> usize {
        let known = |child: &Child| child.session == session;
        let index = match self.children.iter().position(known) {
            Some(index) => {
                let child = &mut self.children[index];
                child.tells |= tells;
                // More of one whose end was told is only late, or of one that ends with its Turn.
                let late = match self.spec.child {
                    Some(AcpChild::CallId) => self.turn.is_none(),
                    Some(AcpChild::Call(_)) => true,
                    _ => child.tells && !tells,
                };
                if child.active || late {
                    return index;
                }
                child.active = true;
                index
            }
            None => {
                let call = self.started_by(session, title, out);
                let entry = &self.calls[call].entry;
                self.children.push(Child {
                    session: session.to_owned(),
                    call: Place {
                        turn: entry.turn.clone(),
                        parent: Some(entry.id.clone()),
                        at: None,
                    },
                    active: true,
                    // With its call.
                    tells: tells || matches!(self.spec.child, Some(AcpChild::Call(_))),
                    growing: None,
                });
                self.children.len() - 1
            }
        };
        let call = self.calls.iter();
        let mut call = call.enumerate().filter(|(_, call)| {
            let child = &self.children[index];
            child.is_of(call)
        });
        if let Some(call) = call.next().map(|(call, _)| call) {
            self.show(call, false, out);
        }
        index
    }

    /// The call that started a subagent, by its id, or by its title where nothing says that in
    /// so many words: one of that title, else the oldest that has none yet, else one made up
    /// for it.
    fn started_by(&mut self, session: &str, title: &str, out: &mut Output) -> usize {
        let named = |call: &Call| call.said["toolCallId"] == session;
        if let Some(index) = self.calls.iter().rposition(named) {
            return index;
        }
        let free: Vec<usize> = (0..self.calls.len())
            .filter(|index| {
                let call = &self.calls[*index];
                tools::is_subagent(&self.spec, &call.said)
                    && call.entry.status != EntryStatus::Failed
                    && !self.children.iter().any(|child| child.is_of(call))
            })
            .collect();
        let titled = |index: &&usize| match &self.calls[**index].entry.content {
            EntryContent::Tool(tool) => tool.title == title,
            _ => false,
        };
        if let Some(index) = free.iter().find(titled).or(free.first()) {
            return *index;
        }
        self.heard(out);
        let said = json!({ "name": self.spec.subagent, "title": title });
        let id = self.id();
        self.call(None, id, said, out)
    }
}

impl Child {
    fn is_of(&self, call: &Call) -> bool {
        self.call.parent.as_ref() == Some(&call.entry.id)
    }
}

/// The `index`th image of the Entry `entry`, whose content the Chat is to keep.
fn image(entry: &EntryId, index: usize, content: &Value, out: &mut Output) -> ChatImage {
    let image = tools::image(entry, index, content);
    out.event(Event::Image {
        id: image.id.clone(),
        mime: image.mime.clone(),
        source: ImageSource::Base64(text(content, "data").to_owned()),
    });
    image
}

/// What `new` adds to the output of `old` when nothing else of it changed: some CLIs tell all
/// of it again with every line.
fn more_output<'a>(old: &Entry, new: &'a Entry) -> Option<&'a str> {
    let (EntryContent::Tool(before), EntryContent::Tool(after)) = (&old.content, &new.content)
    else {
        return None;
    };
    let more = after.output.strip_prefix(&before.output)?;
    let mut grown = old.clone();
    grown
        .growing_text_mut()
        .expect("it is a tool call")
        .clone_from(&after.output);
    (grown == *new).then_some(more)
}
