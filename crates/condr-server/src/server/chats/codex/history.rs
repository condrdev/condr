//! Reads a conversation again from Codex's record, oldest first and in pages, a subagent's
//! work after the call that started it (ADR 0115). It needs no thread resumed, so nothing the
//! Agent starts by itself comes between.

use super::items;
use super::transcript::{Ended, Transcript, started_threads};
use super::wire::{self, HistoryItem, Item, Kind, Page, Turn};
use crate::server::chats::adapter::Output;
use condr_core::chat::{MarkerKind, TurnOutcome};
use serde_json::{Value, json};
use std::collections::{HashSet, VecDeque};

/// The most Codex gives at once.
pub(super) const PAGE: u32 = 100;

pub(super) struct History {
    thread: String,
    /// The conversation's Turns, without their items.
    turns: Vec<Turn>,
    turns_read: bool,
    /// The next of them to read.
    next: usize,
    /// The Turn being read, and on it the subagents' threads, each within the last.
    levels: Vec<Level>,
    subagents: HashSet<String>,
}

struct Level {
    thread: String,
    /// `None` for all of them.
    turn: Option<String>,
    /// Each with its Turn.
    items: VecDeque<(String, Value)>,
    /// `None` once the last page is here.
    next: Option<Next>,
    /// Read as Turns with their items: all an older conversation has.
    whole: bool,
}

enum Next {
    First,
    After(String),
}

/// A method and its parameters.
pub(super) type Request = (&'static str, Value);

impl Level {
    fn new(thread: String, turn: Option<String>) -> Self {
        Self {
            thread,
            turn,
            items: VecDeque::new(),
            next: Some(Next::First),
            whole: false,
        }
    }

    fn request(&self) -> Option<Request> {
        let (method, mut params) = if self.whole {
            ("thread/turns/list", by_turn(&self.thread))
        } else {
            ("thread/items/list", by_item(&self.thread))
        };
        if let Some(turn) = &self.turn {
            params["turnId"] = json!(turn);
        }
        if let Next::After(cursor) = self.next.as_ref()? {
            params["cursor"] = json!(cursor);
        }
        Some(paged(method, params))
    }

    fn take(&mut self, page: Vec<Value>) {
        for value in page {
            if self.whole {
                let turn: Turn = wire::read(value);
                let items = turn.items.into_iter();
                self.items.extend(items.map(|item| (turn.id.clone(), item)));
            } else {
                let item: HistoryItem = wire::read(value);
                self.items.push_back((item.turn_id, item.item));
            }
        }
    }
}

fn paged(method: &'static str, mut params: Value) -> Request {
    params["limit"] = json!(PAGE);
    (method, params)
}

impl History {
    pub(super) fn new(thread: String) -> (Self, Request) {
        let history = Self {
            thread,
            turns: Vec::new(),
            turns_read: false,
            next: 0,
            levels: Vec::new(),
            subagents: HashSet::new(),
        };
        let request = history.more_turns(None);
        (history, request)
    }

    /// Not even the first answer is here.
    pub(super) fn nothing_yet(&self) -> bool {
        self.turns.is_empty() && !self.turns_read
    }

    fn more_turns(&self, cursor: Option<String>) -> Request {
        let mut params = by_turn(&self.thread);
        params["itemsView"] = json!("notLoaded");
        if let Some(cursor) = cursor {
            params["cursor"] = json!(cursor);
        }
        paged("thread/turns/list", params)
    }

    /// Takes the answer to the last request: the next one, or `None` when all is read.
    pub(super) fn answered(
        &mut self,
        answer: Result<Value, String>,
        transcript: &mut Transcript,
        out: &mut Output,
    ) -> Option<Request> {
        match answer {
            Ok(page) => {
                let page: Page = wire::read(page);
                let cursor = page.next_cursor.filter(|_| !page.data.is_empty());
                if !self.turns_read {
                    self.turns
                        .extend(page.data.into_iter().map(wire::read::<Turn>));
                    self.turns_read = cursor.is_none();
                    if cursor.is_some() {
                        return Some(self.more_turns(cursor));
                    }
                } else if let Some(level) = self.levels.last_mut() {
                    level.take(page.data);
                    level.next = cursor.map(Next::After);
                    // Codex records a step when it ends, which may be after its Turn did, so a
                    // Turn is shown once all of it is here.
                    if level.next.is_some() && !level.whole {
                        return level.request();
                    }
                    self.arrange();
                }
            }
            Err(error) => {
                let own = self.levels.len() < 2;
                match self.levels.last_mut() {
                    // An older conversation has no list of items.
                    Some(level)
                        if !level.whole && level.items.is_empty() && (!own || self.next == 1) =>
                    {
                        level.whole = true;
                        level.turn = None;
                        if own {
                            self.next = self.turns.len();
                        }
                        return level.request();
                    }
                    level => {
                        if let Some(level) = level {
                            level.next = None;
                        }
                        if own {
                            self.turns_read = true;
                            self.next = self.turns.len();
                            let said = format!("Earlier messages cannot be shown: {error}");
                            transcript.say(MarkerKind::Notice, said, out);
                        }
                    }
                }
            }
        }
        self.advance(transcript, out)
    }

    /// Puts what just came in the order it began in, and leaves out what stands for nothing.
    fn arrange(&mut self) {
        let own = self.levels.len() == 1;
        let Some(level) = self.levels.last_mut() else {
            return;
        };
        let mut items: Vec<_> = std::mem::take(&mut level.items).into();
        for turn in items.chunk_by_mut(|(one, _), (next, _)| one == next) {
            // The Turn a review runs in, within its own: it only repeats the instructions.
            let id = &turn[0].0;
            let root = |turn: &&Turn| turn.root_turn_id.as_ref().is_some_and(|root| root != id);
            let nobodys = |(_, item): &(String, Value)| {
                item["type"] == "userMessage" && item["clientId"].is_null()
            };
            let known = self.turns.iter().find(|turn| turn.id == *id);
            if own && known.filter(root).is_some() && turn.iter().all(nobodys) {
                continue;
            }
            turn.sort_by_key(|(_, item)| item["startedAtMs"].as_u64());
            level.items.extend(turn.iter_mut().map(std::mem::take));
        }
    }

    /// Emits what is here, up to the next thing to ask for.
    fn advance(&mut self, transcript: &mut Transcript, out: &mut Output) -> Option<Request> {
        loop {
            let Some(level) = self.levels.last_mut() else {
                let Some(turn) = self.turns.get(self.next) else {
                    break;
                };
                self.next += 1;
                let level = Level::new(self.thread.clone(), Some(turn.id.clone()));
                self.levels.push(level);
                continue;
            };
            let Some((turn, item)) = level.items.pop_front() else {
                if let Some(request) = level.request() {
                    return Some(request);
                }
                self.levels.pop();
                continue;
            };
            let thread = level.thread.clone();
            let item = Item::read(item);
            let started = started_threads(&item.kind);
            if self.levels.len() == 1 {
                self.follow(&turn, &item, transcript, out);
                transcript.item(None, &turn, item, false, out);
            } else {
                transcript.item(Some(&thread), &turn, item, false, out);
            }
            for thread in started {
                if self.subagents.insert(thread.clone()) {
                    self.levels.push(Level::new(thread, None));
                }
            }
        }
        self.end(transcript, out);
        transcript.loaded(out);
        None
    }

    /// Begins the item's Turn, where it is not the one under way.
    fn follow(&mut self, turn: &str, item: &Item, transcript: &mut Transcript, out: &mut Output) {
        if transcript.turn() == Some(turn) {
            return;
        }
        self.end(transcript, out);
        if let (_, Some(message)) = items::message_id(item) {
            transcript.expect(message);
        }
        // `/compact` and `/review`, of which Codex keeps no message.
        if matches!(item.kind, Kind::Compaction | Kind::ReviewBegan(_)) {
            transcript.pass_over(out);
        }
        let at = self.known(turn).and_then(|turn| turn.started_at);
        transcript.begin(turn, false, at.map(|at| at * 1000), out);
    }

    fn known(&self, turn: &str) -> Option<&Turn> {
        self.turns.iter().find(|known| known.id == turn)
    }

    fn end(&self, transcript: &mut Transcript, out: &mut Output) {
        if let Some(turn) = transcript.turn().and_then(|id| self.known(id)) {
            transcript.completed(&turn.id, ended(turn), out);
        }
        transcript.end(out);
    }
}

/// The parameters that list a thread's items.
pub(super) fn by_item(thread: &str) -> Value {
    json!({ "threadId": thread, "sortDirection": "asc" })
}

/// The parameters that list its Turns with their items.
pub(super) fn by_turn(thread: &str) -> Value {
    json!({ "threadId": thread, "sortDirection": "asc", "itemsView": "full" })
}

/// How a Turn went, by the record.
pub(super) fn ended(turn: &Turn) -> Ended {
    Ended {
        outcome: match turn.status.as_str() {
            "completed" => TurnOutcome::Completed,
            "interrupted" => TurnOutcome::Interrupted,
            "failed" => TurnOutcome::Failed,
            _ => TurnOutcome::Unknown,
        },
        detail: turn.error.as_ref().map(|error| error.message.clone()),
        at: turn.completed_at.map(|at| at * 1000),
    }
}
