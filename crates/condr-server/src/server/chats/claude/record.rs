//! A conversation as Claude Code records it: one JSON row a line, each naming the one before
//! it, so that a rewind leaves its branch in the file and starts another (ADR 0115). The
//! file is read twice, a line at a time: first for how the rows hang together, then for what
//! those of the present branch say.

use super::config::Home;
use super::content::{self, Content, Said, Tasks, inside};
use crate::server::chats::adapter::{Event, RecordRead, StartFrom, parse_line};
use crate::server::chats::entries::{Place, text, time};
use condr_core::chat::{
    Entry, EntryId, MarkerKind, MessageId, TurnId, TurnOutcome, Until, UserMessage, plain_text,
};
use serde::Deserialize;
use serde_json::Value;
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{self, BufRead as _, BufReader};
use std::path::{Path, PathBuf};

pub(super) fn read(
    home: &Home,
    directory: &Path,
    session: &str,
    part: Option<&Until>,
    tasks: &Tasks,
    each: &mut dyn FnMut(Event),
) -> RecordRead {
    let mut read = || -> io::Result<bool> {
        let Some(file) = find(home, session)? else {
            return Ok(false);
        };
        let mut index = Index::read(&file)?;
        if let Some(part) = part {
            index.turn_to(part);
        }
        let shown = index.shown();
        if let Some(title) = index.title() {
            each(Event::Title(title.to_owned()));
        }
        tasks.forget(session);
        let subagents = subagents(&file.with_extension("").join("subagents"));
        let mut reader = Reader {
            content: Content::new(directory, session.to_owned(), tasks.clone()),
            turn: None,
            compacted: None,
            at: None,
            subagents,
        };
        let mut seen = HashSet::new();
        lines(&file, |line| {
            let Ok(row) = serde_json::from_slice::<Row>(line) else {
                return Ok(());
            };
            let Some(uuid) = row.uuid else {
                return Ok(());
            };
            if shown.contains(&*uuid) && seen.insert(uuid.into_owned()) {
                match parse_line(line) {
                    Ok(row) => reader.row(&row, each),
                    Err(error) => {
                        tracing::warn!("a row of Claude Code's record is unreadable: {error}")
                    }
                }
            }
            Ok(())
        })?;
        reader.end_turn(each);
        Ok(true)
    };
    match read() {
        Ok(true) => RecordRead::Whole,
        Ok(false) => RecordRead::Gone,
        Err(error) => RecordRead::Unreadable(error.to_string()),
    }
}

/// The row a conversation goes on from to have what `until` says and no more, or `None` where
/// that is all of it. Claude Code goes on from what the person or the Agent said.
pub(super) fn place(
    home: &Home,
    directory: &Path,
    from: &StartFrom,
    until: &Until,
) -> io::Result<Option<String>> {
    let Some(session) = from.recorded() else {
        return Ok(None);
    };
    let part = matches!(from, StartFrom::Fork { .. }).then_some(until);
    let mut turns = Vec::new();
    let read = read(
        home,
        directory,
        session,
        part,
        &Tasks::default(),
        &mut |event| {
            if let Event::TurnStarted { id, .. } = event {
                turns.push(id);
            }
        },
    );
    if let RecordRead::Unreadable(why) = read {
        return Err(io::Error::other(why));
    }
    let turns: Vec<_> = turns.iter().collect();
    let gone = || io::Error::other("Claude Code's record does not have that place");
    let next = until.after(&turns).ok_or_else(gone)?;
    if next.is_none() && part.is_none() {
        return Ok(None);
    }
    let file = find(home, session)?.ok_or_else(gone)?;
    let mut index = Index::read(&file)?;
    let place = match next {
        Some(next) => index.before(next.as_str()).map(str::to_owned),
        None if index.turn_to(until) => index.leaf.map(|(leaf, _)| leaf),
        None => return Ok(None),
    };
    place.map(Some).ok_or_else(gone)
}

/// The conversation's file, wherever it was started: one that goes on in another folder
/// stays where it is.
fn find(home: &Home, session: &str) -> io::Result<Option<PathBuf>> {
    // It becomes a file's name.
    if session.is_empty()
        || !session
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        return Ok(None);
    }
    let projects = match std::fs::read_dir(home.folder.join("projects")) {
        Ok(projects) => projects,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let files = projects.flatten().filter_map(|project| {
        let file = project.path().join(format!("{session}.jsonl"));
        let changed = std::fs::metadata(&file).ok()?.modified().ok();
        Some((changed, file))
    });
    Ok(files.max().map(|(_, file)| file))
}

/// Each line, without holding more of the file than one.
fn lines(file: &Path, mut each: impl FnMut(&[u8]) -> io::Result<()>) -> io::Result<()> {
    lines_until(file, |line| each(line).map(|()| false))
}

/// The lines up to the one for which `each` says that it is enough.
fn lines_until(file: &Path, mut each: impl FnMut(&[u8]) -> io::Result<bool>) -> io::Result<()> {
    let mut file = BufReader::new(File::open(file)?);
    let mut line = Vec::new();
    loop {
        line.clear();
        if file.read_until(b'\n', &mut line)? == 0 {
            return Ok(());
        }
        if each(&line)? {
            return Ok(());
        }
    }
}

/// What a row says of its place; the rest is skipped, not kept.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Row<'a> {
    #[serde(borrow, rename = "type")]
    kind: Cow<'a, str>,
    #[serde(borrow, default)]
    subtype: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    uuid: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    parent_uuid: Option<Cow<'a, str>>,
    /// Before a compaction, whose own row has no parent.
    #[serde(borrow, default)]
    logical_parent_uuid: Option<Cow<'a, str>>,
    /// The call a result is for.
    #[serde(borrow, default, rename = "sourceToolAssistantUUID")]
    source: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    leaf_uuid: Option<Cow<'a, str>>,
    #[serde(default)]
    rewound: bool,
    #[serde(default)]
    is_sidechain: bool,
    #[serde(borrow, default)]
    message: Option<RowMessage<'a>>,
    #[serde(borrow, default)]
    custom_title: Option<Cow<'a, str>>,
    #[serde(borrow, default)]
    ai_title: Option<Cow<'a, str>>,
}

#[derive(Deserialize)]
struct RowMessage<'a> {
    #[serde(borrow, default)]
    id: Option<Cow<'a, str>>,
}

/// How the rows of a file hang together.
#[derive(Default)]
struct Index {
    nodes: Vec<Node>,
    /// Where each uuid's row is in `nodes`.
    at: HashMap<String, usize>,
    /// The last row of the present branch, and whether what comes after it was left behind.
    leaf: Option<(String, bool)>,
    custom_title: Option<String>,
    ai_title: Option<String>,
}

struct Node {
    uuid: String,
    parent: Option<String>,
    source: Option<String>,
    /// The reply an `assistant` row is part of.
    reply: Option<String>,
    /// What the person or the Agent said, or a tool's result.
    said: bool,
    system: bool,
    compaction: bool,
}

impl Index {
    fn read(file: &Path) -> io::Result<Self> {
        let mut index = Self::default();
        lines(file, |line| {
            // One cut off by a crash, or a kind of its own.
            if let Ok(row) = serde_json::from_slice::<Row>(line) {
                index.add(row);
            }
            Ok(())
        })?;
        Ok(index)
    }

    fn add(&mut self, row: Row) {
        let own = |text: Option<Cow<str>>| text.map(Cow::into_owned);
        match &*row.kind {
            "custom-title" => self.custom_title = own(row.custom_title),
            "ai-title" => self.ai_title = own(row.ai_title),
            "last-prompt" if row.rewound => {
                self.leaf = own(row.leaf_uuid).map(|leaf| (leaf, true));
            }
            _ => {}
        }
        let Some(uuid) = own(row.uuid).filter(|_| !row.is_sidechain) else {
            return;
        };
        if self.at.contains_key(&uuid) {
            return;
        }
        let said = matches!(&*row.kind, "user" | "assistant");
        if said {
            self.leaf = Some((uuid.clone(), false));
        }
        self.at.insert(uuid.clone(), self.nodes.len());
        self.nodes.push(Node {
            uuid,
            parent: own(row.parent_uuid).or(own(row.logical_parent_uuid)),
            source: own(row.source),
            reply: row
                .message
                .filter(|_| row.kind == "assistant")
                .and_then(|message| own(message.id)),
            said,
            system: row.kind == "system",
            compaction: row.subtype.as_deref() == Some("compact_boundary"),
        });
    }

    /// Makes the branch that has `part` the present one, as far as it went, if the
    /// conversation has gone back from it. Says whether it had.
    fn turn_to(&mut self, part: &Until) -> bool {
        let turns = [Some(&part.last), part.next.as_ref()].into_iter().flatten();
        let mut turns = turns.filter_map(|turn| self.at.get(turn.as_str()).copied());
        let Some(turn) = turns.next() else {
            return false;
        };
        if self.shown().contains(self.nodes[turn].uuid.as_str()) {
            return false;
        }
        let (mut on, mut leaf) = (HashSet::from([turn]), turn);
        for (at, node) in self.nodes.iter().enumerate().skip(turn) {
            let parent = node.parent.as_ref().and_then(|parent| self.at.get(parent));
            if parent.is_some_and(|parent| on.contains(parent)) {
                on.insert(at);
                leaf = if node.said { at } else { leaf };
            }
        }
        self.leaf = Some((self.nodes[leaf].uuid.clone(), true));
        true
    }

    /// The last thing said that led to the row `uuid`.
    fn before(&self, uuid: &str) -> Option<&str> {
        let mut node = &self.nodes[*self.at.get(uuid)?];
        // As many steps as there are rows, should they go round.
        for _ in 0..self.nodes.len() {
            node = &self.nodes[*self.at.get(node.parent.as_ref()?)?];
            if node.said {
                return Some(&node.uuid);
            }
        }
        None
    }

    /// A name the person gave, else the one the CLI made.
    fn title(&self) -> Option<&str> {
        self.custom_title.as_deref().or(self.ai_title.as_deref())
    }

    /// The rows of the present branch: those from its last one back to the first, and those
    /// that hang on it without having a successor of their own.
    fn shown(&self) -> HashSet<&str> {
        let mut shown = HashSet::new();
        let Some((leaf, rewound)) = &self.leaf else {
            return shown;
        };
        let mut next = self.at.get(leaf);
        while let Some(node) = next.map(|at| &self.nodes[*at])
            && shown.insert(node.uuid.as_str())
        {
            next = node.parent.as_ref().and_then(|parent| self.at.get(parent));
        }
        // A reply that called several tools at once branches: only one of its rows, and one
        // of the results, lead on.
        let replies: HashSet<_> = self
            .nodes
            .iter()
            .filter(|node| shown.contains(&*node.uuid))
            .filter_map(|node| node.reply.as_deref())
            .collect();
        let part = |node: &&Node| node.reply.as_deref().is_some_and(|id| replies.contains(id));
        shown.extend(self.nodes.iter().filter(part).map(|node| &*node.uuid));
        let last = self.at.get(leaf).copied().unwrap_or(0);
        for (at, node) in self.nodes.iter().enumerate() {
            let on = |uuid: &Option<String>| uuid.as_deref().is_some_and(|it| shown.contains(it));
            // What a command printed last has nothing after it that would lead there.
            let printed = node.system && at > last && !rewound;
            if on(&node.source) || (printed || node.compaction) && on(&node.parent) {
                shown.insert(&node.uuid);
            }
        }
        shown
    }
}

/// The files of a conversation's subagents, by the calls that started them.
fn subagents(folder: &Path) -> HashMap<String, PathBuf> {
    let files = std::fs::read_dir(folder).into_iter().flatten().flatten();
    let files = files.filter_map(|file| {
        let path = file.path();
        let name = path.file_name()?.to_str()?;
        let rows = path.with_file_name(name.strip_suffix(".meta.json")?.to_owned() + ".jsonl");
        let meta: Value = serde_json::from_slice(&std::fs::read(&path).ok()?).ok()?;
        Some((meta["toolUseId"].as_str()?.to_owned(), rows))
    });
    files.collect()
}

/// Turns the rows into what the live frames would have been.
struct Reader {
    content: Content,
    turn: Option<Turn>,
    /// A compaction, until it is known whether a message asked for it, whose row comes after.
    compacted: Option<Entry>,
    /// The last row's time.
    at: Option<u64>,
    subagents: HashMap<String, PathBuf>,
}

struct Turn {
    id: TurnId,
    /// How it ends unless more follows.
    outcome: TurnOutcome,
    detail: Option<String>,
    /// When the last of it was written.
    at: Option<u64>,
}

impl Turn {
    fn is_over(&self) -> bool {
        !matches!(self.outcome, TurnOutcome::Lost | TurnOutcome::Unknown)
    }
}

impl Reader {
    fn place(&self) -> Place {
        Place {
            turn: self.turn.as_ref().map(|turn| turn.id.clone()),
            parent: None,
            at: self.at,
        }
    }

    fn row(&mut self, row: &Value, emit: &mut dyn FnMut(Event)) {
        self.at = time(row, "timestamp").or(self.at);
        let hidden = [
            "isMeta",
            "isCompactSummary",
            "isVisibleInTranscriptOnly",
            // What Condr itself asked for, `/model haiku`, as if it had been typed.
            "noCommandRan",
        ];
        if hidden.iter().any(|key| row[key] == true) {
            // What a Skill or a command of the person's own says to the model, which is to
            // answer it.
            if row["turnCompanion"] == true {
                self.goes_on(TurnOutcome::Lost, None);
            }
            return;
        }
        let uuid = text(row, "uuid");
        match text(row, "type") {
            "assistant" => self.assistant(row, emit),
            "user" => {
                let place = self.place();
                if self.content.tool_results(row, &place, emit) {
                    return self.goes_on(TurnOutcome::Lost, None);
                }
                self.said(uuid, &row["message"]["content"], false, emit);
            }
            "attachment" if row["attachment"]["type"] == "queued_command" => {
                let steered = &row["attachment"];
                let uuid = steered["source_uuid"].as_str().unwrap_or(uuid);
                self.said(uuid, &steered["prompt"], true, emit);
            }
            "system" => {
                let entry = content::system(row, &self.place());
                match text(row, "subtype") {
                    "compact_boundary" => self.compacted = entry,
                    kind => {
                        if let Some(entry) = entry {
                            self.put(entry, emit);
                        }
                        if kind == "local_command" {
                            self.goes_on(TurnOutcome::Completed, None);
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn put(&mut self, entry: Entry, emit: &mut dyn FnMut(Event)) {
        if let Some(compacted) = self.compacted.take() {
            emit(Event::Put(Box::new(compacted)));
        }
        emit(Event::Put(Box::new(entry)));
    }

    fn goes_on(&mut self, outcome: TurnOutcome, detail: Option<String>) {
        if let Some(turn) = &mut self.turn {
            (turn.outcome, turn.detail, turn.at) = (outcome, detail, self.at);
        }
    }

    fn assistant(&mut self, row: &Value, emit: &mut dyn FnMut(Event)) {
        let place = self.place();
        if let Some(compacted) = self.compacted.take() {
            emit(Event::Put(Box::new(compacted)));
        }
        let block = row["apiBlockIndex"]
            .as_u64()
            .and_then(|at| usize::try_from(at).ok());
        self.content.assistant(row, block, &place, emit);
        let blocks = row["message"]["content"].as_array().into_iter().flatten();
        let mut calls = false;
        for call in blocks.filter(|block| block["type"] == "tool_use") {
            calls = true;
            let id = text(call, "id");
            if let Some(file) = self.subagents.remove(id) {
                self.subagent(id, &file, emit);
            }
        }
        if row["message"]["model"] == "<synthetic>" && !content::is_failure(row) {
            // Written on resuming a conversation that was cut off, not an answer.
        } else if content::is_failure(row) {
            let why = content::blocks_text(&row["message"]["content"]);
            self.goes_on(TurnOutcome::Failed, Some(why));
        } else if calls || row["message"]["stop_reason"].is_null() {
            self.goes_on(TurnOutcome::Lost, None);
        } else {
            self.goes_on(TurnOutcome::Completed, None);
        }
    }

    /// What a subagent said and did, under the call that started it.
    fn subagent(&mut self, call: &str, file: &Path, emit: &mut dyn FnMut(Event)) {
        let mut place = self.place();
        place.parent = Some(EntryId::new(call));
        let read = lines(file, |line| {
            let Ok(row) = parse_line(line) else {
                return Ok(());
            };
            place.at = time(&row, "timestamp").or(place.at);
            match text(&row, "type") {
                "assistant" => {
                    let block = row["apiBlockIndex"].as_u64();
                    let block = block.and_then(|at| usize::try_from(at).ok());
                    self.content.assistant(&row, block, &place, emit);
                    let blocks = row["message"]["content"].as_array().into_iter().flatten();
                    for call in blocks.filter(|block| block["type"] == "tool_use") {
                        let id = text(call, "id");
                        if let Some(file) = self.subagents.remove(id) {
                            self.subagent(id, &file, emit);
                        }
                    }
                }
                // Its prompt is the call's own.
                "user" => _ = self.content.tool_results(&row, &place, emit),
                _ => {}
            }
            Ok(())
        });
        if let Err(error) = read {
            tracing::warn!(%error, "a subagent's record cannot be read");
        }
    }

    /// A `user` row's text, or a message that joined the Turn under way.
    fn said(&mut self, uuid: &str, said: &Value, steered: bool, emit: &mut dyn FnMut(Event)) {
        match content::said(uuid, said) {
            Said::Message(mut message) => {
                message.steered = steered;
                self.message(uuid, message, emit);
            }
            Said::Output(output) => {
                // What was printed after a Turn belongs to none, as when it happened.
                if self.turn.as_ref().is_some_and(Turn::is_over) {
                    self.end_turn(emit);
                }
                if let Some(entry) = content::output(&self.place(), uuid, &output) {
                    self.put(entry, emit);
                }
                self.goes_on(TurnOutcome::Completed, None);
            }
            Said::Interrupted => {
                let entry = self.place().marker(uuid, MarkerKind::Interrupted, "");
                self.put(entry, emit);
                self.goes_on(TurnOutcome::Interrupted, None);
            }
            Said::Notification => {
                let said = content::blocks_text(said);
                let part = |tag| inside(&said, tag).unwrap_or_default().trim();
                let report = inside(&said, "result").unwrap_or(part("summary")).trim();
                let (call, status) = (part("tool-use-id"), part("status"));
                let ended = self
                    .content
                    .background_ended(call, status, report, self.at, emit);
                // A subagent's Turn waits for it.
                if !ended.is_some_and(|call| content::is_subagent(&call)) && !steered {
                    // A command in the background came back once the Agent was idle.
                    self.begin(uuid, None, TurnOutcome::Lost, emit);
                }
            }
            Said::Hidden => {}
        }
    }

    fn message(&mut self, uuid: &str, message: UserMessage, emit: &mut dyn FnMut(Event)) {
        if !message.steered {
            // Asked for by this message, it is part of its Turn.
            let text = plain_text(&message.parts);
            let asked = text.starts_with("/compact");
            let compacted = self.compacted.take();
            let (before, after) = match compacted {
                Some(entry) if asked => (None, Some(entry)),
                other => (other, None),
            };
            if let Some(entry) = before {
                emit(Event::Put(Box::new(entry)));
            }
            // A command may do its work without a word.
            let outcome = if text.starts_with('/') {
                TurnOutcome::Unknown
            } else {
                TurnOutcome::Lost
            };
            self.begin(uuid, message.id, outcome, emit);
            self.compacted = after.map(|entry| Entry {
                turn: self.place().turn,
                ..entry
            });
        }
        let entry = content::message(&self.place(), uuid, message);
        emit(Event::Put(Box::new(entry)));
        if let Some(entry) = self.compacted.take() {
            emit(Event::Put(Box::new(entry)));
        }
    }

    /// `outcome` is how it ended if nothing follows.
    fn begin(
        &mut self,
        uuid: &str,
        message: Option<MessageId>,
        outcome: TurnOutcome,
        emit: &mut dyn FnMut(Event),
    ) {
        self.end_turn(emit);
        let id = TurnId::new(uuid);
        emit(Event::TurnStarted {
            id: id.clone(),
            message,
            at: self.at,
        });
        self.turn = Some(Turn {
            id,
            outcome,
            detail: None,
            at: self.at,
        });
    }

    fn end_turn(&mut self, emit: &mut dyn FnMut(Event)) {
        if let Some(turn) = self.turn.take() {
            self.content.close(emit);
            emit(Event::TurnEnded {
                id: turn.id,
                outcome: turn.outcome,
                detail: turn.detail,
                at: turn.at,
                goes_on: self.content.background(),
            });
        }
        if let Some(compacted) = self.compacted.take() {
            emit(Event::Put(Box::new(compacted)));
        }
    }
}

/// The `index`th image of `entry`: of a message, or of a tool's result.
pub(super) fn image(
    home: &Home,
    session: &str,
    entry: &str,
    index: usize,
) -> io::Result<Option<(String, Vec<u8>)>> {
    use base64::Engine as _;
    let Some(file) = find(home, session)? else {
        return Ok(None);
    };
    let subagents = subagents(&file.with_extension("").join("subagents"));
    let mut found = None;
    for file in std::iter::once(&file).chain(subagents.values()) {
        if found.is_some() {
            break;
        }
        lines_until(file, |line| {
            let named = line
                .windows(entry.len().max(1))
                .any(|it| it == entry.as_bytes());
            if !named {
                return Ok(false);
            }
            let Ok(row) = serde_json::from_slice::<Value>(line) else {
                return Ok(false);
            };
            let content = &row["message"]["content"];
            let steered = &row["attachment"];
            let blocks = if row["uuid"] == entry {
                content
            } else if steered["source_uuid"] == entry {
                &steered["prompt"]
            } else {
                let mut results = content.as_array().into_iter().flatten();
                let result = results.find(|block| block["tool_use_id"] == entry);
                result.map_or(&Value::Null, |result| &result["content"])
            };
            let mut images = blocks.as_array().into_iter().flatten();
            let source = images
                .by_ref()
                .filter(|block| block["type"] == "image")
                .nth(index)
                .map(|image| &image["source"]);
            if let Some(source) = source {
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(text(source, "data"))
                    .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
                found = Some((text(source, "media_type").to_owned(), bytes));
            }
            Ok(found.is_some())
        })?;
    }
    Ok(found)
}
