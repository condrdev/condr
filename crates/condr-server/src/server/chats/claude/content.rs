//! What Claude Code says and does as a Chat's Entries, the same from its live frames as from
//! the rows of its record, so a conversation read again is the one that was shown
//! (ADR 0115). A frame and a row hold the same message, uuid and tool result; where they
//! spell a field differently, both spellings are read.

use super::tools;
use crate::server::chats::adapter::Event;
use condr_core::chat::{
    ChatImage, Entry, EntryContent, EntryId, EntryStatus, Marker, MarkerKind, MessageId,
    MessagePart, RequestContent, RequestKind, RequestOutcome, RequestState, TodoItem, TodoStatus,
    TurnId, UserMessage, plain_text, summary_line,
};
use relative_path::RelativePathBuf;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

/// Where an Entry stands in the conversation.
#[derive(Clone, Default)]
pub(super) struct Place {
    pub turn: Option<TurnId>,
    /// The subagent's tool call.
    pub parent: Option<EntryId>,
    pub at: Option<u64>,
}

impl Place {
    /// A finished Entry here.
    pub(super) fn entry(
        &self,
        id: impl Into<String>,
        summary: String,
        content: EntryContent,
    ) -> Entry {
        Entry {
            id: EntryId::new(id),
            order: 0,
            turn: self.turn.clone(),
            parent: self.parent.clone(),
            at: self.at,
            ended_at: self.at,
            status: EntryStatus::Completed,
            summary,
            cut: None,
            content,
        }
    }

    pub(super) fn marker(
        &self,
        id: impl Into<String>,
        kind: MarkerKind,
        text: impl Into<String>,
    ) -> Entry {
        let text = text.into();
        self.entry(
            id,
            summary_line(&text),
            EntryContent::Marker(Marker {
                kind,
                text,
                by: None,
            }),
        )
    }
}

/// The to-do list Claude keeps as tasks and changes one at a time, by conversation, since a
/// process that resumes one is not told what is on it.
#[derive(Clone, Default)]
pub(super) struct Tasks(Arc<Mutex<HashMap<String, Vec<Task>>>>);

#[derive(Clone)]
struct Task {
    id: String,
    item: TodoItem,
}

impl Tasks {
    fn change(&self, session: &str, change: impl FnOnce(&mut Vec<Task>)) -> Vec<TodoItem> {
        let mut lists = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let list = lists.entry(session.to_owned()).or_default();
        change(list);
        list.iter().map(|task| task.item.clone()).collect()
    }

    /// Before the record is read, which tells the list from its beginning.
    pub(super) fn forget(&self, session: &str) {
        let mut lists = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        lists.remove(session);
    }
}

/// A tool call without its result.
struct Open {
    input: Value,
    entry: Entry,
    /// It works in the background, and a notification ends it instead of its result.
    background: bool,
}

pub(super) struct Content {
    /// The Chat's directory, as Condr has it and as the system resolves it.
    directories: Vec<PathBuf>,
    pub session: String,
    tasks: Tasks,
    open: HashMap<String, Open>,
    /// How many blocks each reply had so far, for one that comes without its place.
    blocks: HashMap<String, usize>,
    /// The tool calls the person was asked about.
    pub asked: HashSet<String>,
}

impl Content {
    pub(super) fn new(directory: &Path, session: String, tasks: Tasks) -> Self {
        let mut directories = vec![directory.to_owned()];
        directories.extend(
            std::fs::canonicalize(directory)
                .ok()
                .filter(|real| real != directory),
        );
        Self {
            directories,
            session,
            tasks,
            open: HashMap::new(),
            blocks: HashMap::new(),
            asked: HashSet::new(),
        }
    }

    pub(super) fn directories(&self) -> &[PathBuf] {
        &self.directories
    }

    /// A tool call under way, as it was put.
    pub(super) fn call(&self, id: &str) -> Option<&Entry> {
        self.open.get(id).map(|open| &open.entry)
    }

    /// A reply of the model, or part of one. `block` is where its first block stands.
    pub(super) fn assistant(
        &mut self,
        frame: &Value,
        block: Option<usize>,
        place: &Place,
        emit: &mut dyn FnMut(Event),
    ) {
        let message = &frame["message"];
        let uuid = text(frame, "uuid");
        if message["model"] == "<synthetic>" {
            return synthetic(frame, uuid, place, emit);
        }
        let reply = message["id"].as_str().unwrap_or(uuid);
        let status = if either(frame, "aborted", "isAbortedMidStream") == &Value::Bool(true) {
            EntryStatus::Interrupted
        } else {
            EntryStatus::Completed
        };
        let mut block = block;
        for content in message["content"].as_array().into_iter().flatten() {
            let next = self.blocks.entry(reply.to_owned()).or_default();
            let index = block.take().unwrap_or(*next);
            *next = index + 1;
            let id = format!("{reply}:{index}");
            let kind = text(content, "type");
            let mut entry = match kind {
                "text" => answer(place, id, text(content, "text")),
                "thinking" => thought(place, id, text(content, "thinking")),
                // Encrypted: there is nothing to read.
                "redacted_thinking" => continue,
                "tool_use" | "server_tool_use" | "mcp_tool_use" => {
                    self.tool_use(content, place, emit);
                    continue;
                }
                _ if content["tool_use_id"].is_string() => {
                    self.tool_result(content, frame, place, emit);
                    continue;
                }
                _ => {
                    let kind = kind.to_owned();
                    place.entry(id, kind.clone(), EntryContent::Unknown { kind })
                }
            };
            if entry.growing_text().is_some_and(String::is_empty) {
                continue;
            }
            entry.status = status;
            // The frame's time is its end.
            let thought = either(frame, "thinking_duration_ms", "thinkingDurationMs");
            if kind == "thinking"
                && let Some(thought) = thought.as_u64()
            {
                entry.at = entry.at.map(|at| at.saturating_sub(thought));
            }
            emit(Event::Put(Box::new(entry)));
        }
    }

    /// The model calls a tool; again, with its input, once that is whole.
    pub(super) fn tool_use(&mut self, block: &Value, place: &Place, emit: &mut dyn FnMut(Event)) {
        let id = text(block, "id");
        let name = text(block, "name");
        let input = block["input"].clone();
        let call = tools::call(name, &input, &self.directories);
        let mut entry = place.entry(id, call.title.clone(), EntryContent::Tool(call));
        if let Some(before) = self.open.get(id) {
            entry.at = before.entry.at;
        }
        entry.status = EntryStatus::Running;
        entry.ended_at = None;
        if !shown_otherwise(name) {
            emit(Event::Put(Box::new(entry.clone())));
        }
        let open = Open {
            input,
            entry,
            background: false,
        };
        self.open.insert(id.to_owned(), open);
    }

    /// The results in a `user` message; whether there were any.
    pub(super) fn tool_results(
        &mut self,
        frame: &Value,
        place: &Place,
        emit: &mut dyn FnMut(Event),
    ) -> bool {
        let mut any = false;
        for block in frame["message"]["content"].as_array().into_iter().flatten() {
            if block["type"] == "tool_result" {
                any = true;
                self.tool_result(block, frame, place, emit);
            }
        }
        any
    }

    fn tool_result(
        &mut self,
        block: &Value,
        frame: &Value,
        place: &Place,
        emit: &mut dyn FnMut(Event),
    ) {
        let id = text(block, "tool_use_id");
        let Some(mut open) = self.open.remove(id) else {
            return;
        };
        let result = tools::ToolResult::new(id, block, frame);
        // Only the record's rows say by themselves who allowed a call: a live one was asked
        // about in a request of its own.
        if let Some(request) = result.answered(&open.entry, &open.input) {
            self.asked.insert(id.to_owned());
            emit(Event::Put(Box::new(request)));
        }
        let EntryContent::Tool(call) = &mut open.entry.content else {
            return;
        };
        let name = call.name.clone();
        if result.background(call) {
            open.background = true;
            self.open.insert(id.to_owned(), open);
            return;
        }
        open.entry.status = result.status();
        open.entry.ended_at = place.at;
        if open.entry.status == EntryStatus::Completed
            && let Some(todo) = self.todo(&name, &open.input, &result, place)
        {
            let summary = todo
                .iter()
                .find(|item| item.status == TodoStatus::Running)
                .or(todo.last())
                .map_or_else(String::new, |item| summary_line(&item.text));
            emit(Event::Todo(todo.clone()));
            open.entry.summary = summary;
            open.entry.content = EntryContent::Todo(todo);
            return emit(Event::Put(Box::new(open.entry)));
        }
        // The Request says it all, unless the CLI refused the call before it asked.
        if asks(&name) && self.asked.contains(id) {
            return;
        }
        result.fill(call, &open.input, &self.directories);
        emit(Event::Put(Box::new(open.entry)));
    }

    /// The to-do list as this call left it, when it is one that changes it.
    fn todo(
        &self,
        name: &str,
        input: &Value,
        result: &tools::ToolResult,
        place: &Place,
    ) -> Option<Vec<TodoItem>> {
        match name {
            "TodoWrite" => {
                let list: Vec<_> = input["todos"].as_array()?.iter().map(todo_item).collect();
                Some(list)
            }
            "TaskCreate" => {
                let task = &result.value()["task"];
                let id = task["id"].as_str()?.to_owned();
                let subject = task["subject"].as_str().or(input["subject"].as_str())?;
                let item = TodoItem {
                    text: subject.to_owned(),
                    status: TodoStatus::Pending,
                };
                Some(self.tasks.change(&self.session, |tasks| {
                    tasks.retain(|task| task.id != id);
                    tasks.push(Task { id, item });
                }))
            }
            "TaskUpdate" if result.value()["success"] != false => {
                let id = input["taskId"].as_str()?;
                Some(self.tasks.change(&self.session, |tasks| {
                    if input["status"] == "deleted" {
                        tasks.retain(|task| task.id != id);
                    }
                    if let Some(task) = tasks.iter_mut().find(|task| task.id == id) {
                        if let Some(subject) = input["subject"].as_str() {
                            task.item.text = subject.to_owned();
                        }
                        if let Some(status) = input["status"].as_str() {
                            task.item.status = todo_status(status);
                        }
                    }
                }))
            }
            _ => None,
        }
        .filter(|_| place.parent.is_none() || name != "TodoWrite")
    }

    /// Work in the background ended: its tool call, when it was a subagent's, with what it
    /// reported. Whether it was one.
    pub(super) fn background_ended(
        &mut self,
        id: &str,
        status: &str,
        report: &str,
        at: Option<u64>,
        emit: &mut dyn FnMut(Event),
    ) -> bool {
        if !self.open.get(id).is_some_and(|open| open.background) {
            return false;
        }
        let Some(mut open) = self.open.remove(id) else {
            return false;
        };
        open.entry.status = match status {
            "completed" => EntryStatus::Completed,
            "failed" => EntryStatus::Failed,
            "stopped" | "killed" => EntryStatus::Interrupted,
            _ => EntryStatus::Unknown,
        };
        open.entry.ended_at = at;
        if let EntryContent::Tool(call) = &mut open.entry.content {
            call.output = report.to_owned();
        }
        emit(Event::Put(Box::new(open.entry)));
        true
    }

    /// Nothing more comes for what is open, but for work in the background: a question or a
    /// plan that no one answered would otherwise never show.
    pub(super) fn close(&mut self, emit: &mut dyn FnMut(Event)) {
        for (_, open) in self.open.extract_if(|_, open| !open.background) {
            if let Some(content) = tools::request(&open.entry, &open.input)
                && !matches!(content.kind, RequestKind::Permission { .. })
            {
                emit(Event::Put(Box::new(request_entry(
                    &open.entry,
                    RequestContent {
                        state: RequestState::Withdrawn,
                        ..content
                    },
                ))));
            }
        }
    }
}

/// The Entry of a Request about a tool call. Its id is the call's with a mark, so the record,
/// which only tells how a call was allowed, gives the same.
pub(super) fn request_entry(call: &Entry, content: RequestContent) -> Entry {
    let summary = match &content.kind {
        RequestKind::Permission { tool, title, .. } => format!("{tool}: {title}"),
        RequestKind::Question { message, questions } => message
            .iter()
            .chain(questions.iter().map(|question| &question.text))
            .next()
            .cloned()
            .unwrap_or_default(),
        RequestKind::PlanReview { plan } => plan.trim_start_matches(['#', ' ']).to_owned(),
        RequestKind::Unknown => call.summary.clone(),
    };
    Entry {
        id: EntryId::new(format!("{}:ask", call.id)),
        ended_at: call.at,
        status: EntryStatus::Completed,
        summary: summary_line(&summary),
        content: EntryContent::Request(content),
        ..call.clone()
    }
}

/// A Request the record tells the answer of.
pub(super) fn answered(outcome: RequestOutcome, text: String) -> RequestState {
    RequestState::Answered {
        outcome,
        by: None,
        text,
    }
}

/// The tools whose calls are their Requests.
pub(super) fn asks(name: &str) -> bool {
    matches!(name, "AskUserQuestion" | "ExitPlanMode")
}

/// The tools that show as something other than a tool call, once they are done.
fn shown_otherwise(name: &str) -> bool {
    asks(name) || matches!(name, "TodoWrite" | "TaskCreate" | "TaskUpdate")
}

pub(super) fn answer(place: &Place, id: String, text: &str) -> Entry {
    let text = text.to_owned();
    place.entry(id, summary_line(&text), EntryContent::Answer { text })
}

pub(super) fn thought(place: &Place, id: String, text: &str) -> Entry {
    let text = text.to_owned();
    place.entry(id, summary_line(&text), EntryContent::Thought { text })
}

/// What Claude Code says in the model's place: that a request failed, or what a command of
/// its own answers.
fn synthetic(frame: &Value, uuid: &str, place: &Place, emit: &mut dyn FnMut(Event)) {
    let said = blocks_text(&frame["message"]["content"]);
    // Written into the record on resuming a conversation that was cut off.
    if said.is_empty() || said == "No response requested." {
        return;
    }
    let entry = if is_failure(frame) {
        place.marker(uuid, MarkerKind::Failed, said)
    } else {
        answer(place, uuid.to_owned(), &said)
    };
    emit(Event::Put(Box::new(entry)));
}

pub(super) fn is_failure(frame: &Value) -> bool {
    either(frame, "is_api_error_message", "isApiErrorMessage") == &Value::Bool(true)
}

/// What a `user` message without a tool's result is.
#[derive(Debug, PartialEq)]
pub(super) enum Said {
    /// The person's, or another sender's.
    Message(UserMessage),
    /// What a command that Claude Code ran itself printed.
    Output(String),
    Interrupted,
    /// Work in the background came back.
    Notification,
    /// For the model alone.
    Hidden,
}

/// Reads `content`, a message's blocks or its plain text, whose Entry is `uuid`.
pub(super) fn said(uuid: &str, content: &Value) -> Said {
    let whole = blocks_text(content);
    if whole.starts_with("[Request interrupted by user") {
        return Said::Interrupted;
    }
    if whole.starts_with("<local-command-std") {
        let output =
            inside(&whole, "local-command-stdout").or(inside(&whole, "local-command-stderr"));
        return Said::Output(output.unwrap_or_default().trim().to_owned());
    }
    if whole.starts_with("<bash-stdout>") {
        let output = inside(&whole, "bash-stdout").unwrap_or_default();
        let errors = inside(&whole, "bash-stderr").unwrap_or_default();
        return Said::Output(format!("{output}{errors}").trim().to_owned());
    }
    if whole.starts_with("<task-notification>") {
        return Said::Notification;
    }
    if ["<local-command-caveat>", "<system-reminder>"]
        .iter()
        .any(|tag| whole.starts_with(tag))
    {
        return Said::Hidden;
    }
    let mut parts = Vec::new();
    // A command, as the record has it.
    let command = whole.starts_with("<command-") || whole.starts_with("<bash-input>");
    if whole.starts_with("<command-") {
        let name = inside(&whole, "command-name").unwrap_or_default().trim();
        let arguments = inside(&whole, "command-args").unwrap_or_default().trim();
        // It begins the file of the conversation after it.
        if name == "/clear" {
            return Said::Hidden;
        }
        parts.push(MessagePart::Text(
            format!("{name} {arguments}").trim_end().to_owned(),
        ));
    } else if command {
        let line = inside(&whole, "bash-input").unwrap_or_default();
        parts.push(MessagePart::Text(format!("!{line}")));
    } else if content.is_string() {
        references(&whole, &mut parts);
    }
    for block in content.as_array().into_iter().flatten() {
        match text(block, "type") {
            "image" => {
                let index = parts
                    .iter()
                    .filter(|part| matches!(part, MessagePart::Image(_)))
                    .count();
                parts.push(MessagePart::Image(image(uuid, index, block)));
            }
            "text" if !command => references(text(block, "text"), &mut parts),
            _ => {}
        }
    }
    if parts.is_empty() {
        return Said::Hidden;
    }
    Said::Message(UserMessage {
        id: uuid.parse::<MessageId>().ok(),
        sender: None,
        parts,
        steered: false,
        unconfirmed: false,
    })
}

pub(super) fn message(place: &Place, uuid: &str, message: UserMessage) -> Entry {
    let summary = summary_line(&plain_text(&message.parts));
    place.entry(uuid, summary, EntryContent::User(message))
}

/// The line a command's own output becomes, when it says anything.
pub(super) fn output(place: &Place, uuid: &str, output: &str) -> Option<Entry> {
    if let Some(model) = output.strip_prefix("Set model to ") {
        let model = model.trim_matches(|c: char| c == '`' || c == '.' || c.is_whitespace());
        return Some(place.marker(uuid, MarkerKind::ModelChanged, model));
    }
    // The boundary says so itself.
    if output.is_empty() || output.starts_with("Compacted") {
        return None;
    }
    Some(place.marker(uuid, MarkerKind::Notice, output))
}

/// The `system` lines that stand in the conversation, live and in the record.
pub(super) fn system(frame: &Value, place: &Place) -> Option<Entry> {
    let uuid = text(frame, "uuid");
    let said = text(frame, "content");
    match text(frame, "subtype") {
        "compact_boundary" => Some(place.marker(uuid, MarkerKind::Compacted, "")),
        "model_refusal_fallback" if frame["scope"] != "local" => {
            let model = either(frame, "fallback_model", "fallbackModel");
            let model = model.as_str().unwrap_or(said);
            Some(place.marker(uuid, MarkerKind::ModelChanged, model))
        }
        "informational" if frame["level"] != "info" && !said.is_empty() => {
            Some(place.marker(uuid, MarkerKind::Notice, said))
        }
        "local_command" | "local_command_output" if !said.starts_with("<command-") => {
            let said = inside(said, "local-command-stdout")
                .or(inside(said, "local-command-stderr"))
                .unwrap_or(said)
                .trim();
            (!said.is_empty()).then(|| answer(place, uuid.to_owned(), said))
        }
        _ => None,
    }
}

/// The text with each `@"path"` in it as the reference it is.
fn references(text: &str, parts: &mut Vec<MessagePart>) {
    let mut from = 0;
    let mut search = 0;
    while let Some(at) = text[search..].find("@\"").map(|at| search + at) {
        search = at + 2;
        let Some(length) = text[search..].find('"') else {
            break;
        };
        // Claude expands one only at the start or after a blank.
        if length == 0 || text[..at].ends_with(|before: char| !before.is_whitespace()) {
            continue;
        }
        if from < at {
            parts.push(MessagePart::Text(text[from..at].to_owned()));
        }
        let path = &text[search..search + length];
        parts.push(
            if Path::new(path).is_absolute() || path.starts_with(['~', '/']) {
                MessagePart::File(path.to_owned())
            } else {
                MessagePart::Reference {
                    path: RelativePathBuf::from(path.trim_end_matches('/')),
                    folder: path.ends_with('/'),
                }
            },
        );
        search += length + 1;
        from = search;
    }
    if from < text.len() {
        parts.push(MessagePart::Text(text[from..].to_owned()));
    }
}

/// The `index`th image of the Entry `entry`, whose id finds it in the record again.
pub(super) fn image(entry: &str, index: usize, block: &Value) -> ChatImage {
    let source = &block["source"];
    let data = text(source, "data").trim_end_matches('=').len() as u64;
    ChatImage {
        id: format!("{entry}:{index}"),
        mime: text(source, "media_type").to_owned(),
        name: None,
        bytes: data * 3 / 4,
    }
}

fn todo_item(value: &Value) -> TodoItem {
    TodoItem {
        text: text(value, "content").to_owned(),
        status: todo_status(text(value, "status")),
    }
}

fn todo_status(status: &str) -> TodoStatus {
    match status {
        "in_progress" => TodoStatus::Running,
        "completed" => TodoStatus::Completed,
        _ => TodoStatus::Pending,
    }
}

/// The texts of a message's content, whether blocks or one string.
pub(super) fn blocks_text(content: &Value) -> String {
    if let Some(text) = content.as_str() {
        return text.to_owned();
    }
    let texts: Vec<_> = content
        .as_array()
        .into_iter()
        .flatten()
        .filter(|block| block["type"] == "text")
        .map(|block| text(block, "text"))
        .collect();
    texts.join("\n")
}

/// What stands between `<tag>` and its end; a text cut before the end goes to its last.
pub(super) fn inside<'a>(text: &'a str, tag: &str) -> Option<&'a str> {
    let (_, rest) = text.split_once(&format!("<{tag}>"))?;
    Some(
        rest.split_once(&format!("</{tag}>"))
            .map_or(rest, |found| found.0),
    )
}

pub(super) fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

/// The time at `key`, as Claude Code writes it, in milliseconds since the epoch.
pub(super) fn time(value: &Value, key: &str) -> Option<u64> {
    // `2026-01-01T00:00:00.106Z`: always UTC, always this wide.
    let time = text(value, key);
    let number = |from: usize, to: usize| time.get(from..to)?.parse::<u64>().ok();
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
    if !time.ends_with('Z') || !(1970..=9999).contains(&year) || !(1..=12).contains(&month) {
        return None;
    }
    // Days in the years before, with the year beginning in March so a leap day ends it.
    let (year, month) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let days = 365 * year + year / 4 - year / 100 + year / 400 + (153 * month + 2) / 5 + day;
    let days = days.checked_sub(719_469)?;
    let seconds = ((days * 24 + hour) * 60 + minute) * 60 + second;
    Some(seconds * 1000 + number(20, 23).unwrap_or(0))
}

pub(super) fn now() -> u64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.map_or(0, |since| {
        u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
    })
}

/// The field as a frame spells it, else as the record does.
pub(super) fn either<'a>(value: &'a Value, frame: &str, row: &str) -> &'a Value {
    value.get(frame).unwrap_or(&value[row])
}
