//! What an open Chat has of its conversation, and what of that the app has not taken yet
//! (ADR 0115).

use super::markdown::{self, Markdown};
use super::rows::{self, Row, RowContent};
use super::views::*;
use condr_client::chat::{self, ChatModel};
use condr_core::PaneId;
use condr_core::chat::{
    ChatUpdate, Entry, EntryChange, EntryContent, EntryId, EntryStatus, QueuedMessage,
    RequestContent,
};
use condr_core::protocol::Failure;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

/// What one open Chat has; taken after the Companion's state, never before.
pub(in crate::companion) struct Room {
    pub(super) pane: PaneId,
    content: Mutex<Content>,
    /// It caught up, ended or was left.
    settled: Condvar,
}

#[derive(Default)]
pub(super) struct Content {
    pub(super) model: ChatModel,
    /// The Call its updates answer, while the connection is up.
    pub(super) watch: Option<u64>,
    pub(super) ended: Option<ChatEnded>,
    left: bool,
    /// A message sent from here in another's place, until the Server says what came of it.
    edited: Option<QueuedMessage>,
    /// The Agent is to go back to before a message, and lets go of what it asks.
    goes_back: bool,
    /// The conversation as it is now, and the answers in it.
    pub(super) rows: Vec<Row>,
    answers: HashMap<EntryId, Markdown>,
    /// The waiting Requests that came cut, fetched whole.
    whole: HashMap<EntryId, RequestContent>,
    changed: Changed,
    told: Told,
}

/// What the app has not taken yet.
#[derive(Default)]
struct Changed {
    rows: bool,
    entries: HashSet<EntryId>,
    steps: BTreeSet<String>,
    requests: bool,
    offer: bool,
}

/// What the app took last.
#[derive(Default)]
struct Told {
    rows: Vec<Row>,
    now: Option<ChatNow>,
    queue: Option<ChatQueue>,
}

/// What an update of a watch asks of the connection.
#[derive(Debug, Eq, PartialEq)]
pub(super) enum Received {
    /// Of a watch given up before.
    Stale,
    Applied,
    /// It could not be taken in: the watch is to be opened again.
    Reopen,
    Ended,
}

impl Room {
    pub(super) fn new(pane: PaneId) -> Self {
        Self {
            pane,
            content: Mutex::default(),
            settled: Condvar::new(),
        }
    }

    pub(super) fn lock(&self) -> MutexGuard<'_, Content> {
        self.content.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn receive(&self, watch: u64, outcome: Result<ChatUpdate, Failure>) -> Received {
        let mut content = self.lock();
        if content.watch != Some(watch) {
            return Received::Stale;
        }
        let received = content.receive(outcome);
        self.settled.notify_all();
        received
    }

    /// The Server does not show the Chat, or no longer.
    pub(super) fn end(&self, reason: ChatEnded) {
        self.lock().end(reason);
        self.settled.notify_all();
    }

    pub(super) fn leave(&self) {
        self.lock().left = true;
        self.settled.notify_all();
    }

    /// The connection is gone; what the phone has stays on screen.
    pub(in crate::companion) fn disconnected(&self) {
        let mut content = self.lock();
        content.watch = None;
        content.model.disconnected();
    }

    /// Waits until the phone has what it missed; false when the Chat was left or ended.
    pub(super) fn wait_caught_up(&self) -> bool {
        let content = self
            .settled
            .wait_while(self.lock(), |content| {
                !(content.left || content.ended.is_some() || content.model.caught_up())
            })
            .unwrap_or_else(PoisonError::into_inner);
        !content.left && content.ended.is_none()
    }
}

impl Content {
    fn end(&mut self, reason: ChatEnded) {
        self.watch = None;
        self.ended = Some(reason);
        self.model.disconnected();
    }

    /// The whole of a Request that came cut, if it still waits.
    pub(super) fn put_whole(&mut self, request: EntryId, content: RequestContent) {
        if self.model.state().requests.contains(&request) {
            self.whole.insert(request, content);
            self.changed.requests = true;
        }
    }

    fn receive(&mut self, outcome: Result<ChatUpdate, Failure>) -> Received {
        // How far back each text goes on from; one put whole goes on from nothing.
        let mut from: HashMap<EntryId, u64> = HashMap::new();
        let mut regroup = outcome.as_ref().is_ok_and(|update| {
            update.replace
                || update.state.is_some()
                || update.queue.is_some()
                || update.offer.is_some()
                || !update.turns.is_empty()
        });
        for change in outcome.iter().flat_map(|update| &update.changes) {
            match change {
                EntryChange::Append { id, at, .. } => {
                    let from = from.entry(id.clone()).or_insert(*at);
                    *from = (*from).min(*at);
                }
                EntryChange::Put(entry) => {
                    from.insert(entry.id.clone(), 0);
                    regroup = true;
                }
            }
        }
        let requests = self.model.state().requests.clone();
        let changes = match self.model.receive(outcome) {
            chat::Received::Applied(changes) => changes,
            chat::Received::Reopen => return Received::Reopen,
            chat::Received::Ended(reason) => {
                self.end(ChatEnded::Failed(reason));
                return Received::Ended;
            }
        };
        for id in changes.entries {
            let Some(entry) = self.model.entry(&id) else {
                continue;
            };
            match &entry.content {
                EntryContent::Answer { text } => {
                    if let Some(answer) = self.answers.get_mut(&id) {
                        if from
                            .get(&id)
                            .is_some_and(|from| *from >= answer.length() as u64)
                        {
                            answer.grow(text);
                        } else {
                            answer.replace(text);
                        }
                    }
                }
                EntryContent::Request(_) => self.changed.requests = true,
                _ => {}
            }
            if (regroup || !matches!(entry.content, EntryContent::Answer { .. }))
                && let Some(turn) = &entry.turn
            {
                self.changed.steps.insert(turn.to_string());
            }
            self.changed.entries.insert(id);
        }
        self.changed
            .steps
            .extend(changes.turns.iter().map(ToString::to_string));
        self.changed.requests |= requests != self.model.state().requests;
        self.changed.offer |= changes.offer;
        self.ended = None;
        if regroup {
            self.regroup();
        }
        Received::Applied
    }

    /// Shows a message in another's place while it is on its way there, or no longer.
    pub(super) fn put_edited(&mut self, message: Option<QueuedMessage>) {
        self.edited = message;
        self.regroup();
    }

    pub(super) fn regroup(&mut self) {
        // Once the Server has it, it is in the queue, or the conversation begins anew there.
        self.edited.take_if(|edited| {
            let mut queued = self.model.queue().messages.iter();
            let of = edited.replaces.as_ref();
            queued.any(|message| message.id == edited.id)
                || of.is_none_or(|of| self.model.entry(of).is_none())
        });
        let edited = self.edited.as_ref().or(self.model.replacing());
        self.rows = rows::rows(&self.model, edited);
        self.changed.rows = true;
        let goes_back = edited.is_some();
        self.changed.requests |= self.goes_back != goes_back;
        self.goes_back = goes_back;
        let mut answers = std::mem::take(&mut self.answers);
        for row in &self.rows {
            if let RowContent::Entry { id, .. } = &row.content
                && let Some(EntryContent::Answer { text }) =
                    self.model.entry(id).map(|entry| &entry.content)
            {
                let answer = answers.remove(id).unwrap_or_else(|| Markdown::new(text));
                self.answers.insert(id.clone(), answer);
            }
        }
        let requests = &self.model.state().requests;
        self.whole.retain(|id, _| requests.contains(id));
    }

    pub(super) fn take(&mut self) -> ChatChanges {
        let mut taken = ChatChanges::default();
        let entries = std::mem::take(&mut self.changed.entries);
        // What the app has, where the rows were made again since.
        let told = std::mem::take(&mut self.changed.rows)
            .then(|| std::mem::replace(&mut self.told.rows, self.rows.clone()));
        if let Some(told) = &told {
            let order: Vec<String> = self.rows.iter().map(|row| row.id.clone()).collect();
            if !told.iter().map(|row| &row.id).eq(&order) {
                taken.order = Some(order);
            }
        }
        let told: Option<HashMap<&str, &RowContent>> = told.as_ref().map(|told| {
            told.iter()
                .map(|row| (row.id.as_str(), &row.content))
                .collect()
        });
        for row in &self.rows {
            let before = match &told {
                Some(told) => told.get(row.id.as_str()).copied(),
                None => Some(&row.content),
            };
            let changed =
                matches!(&row.content, RowContent::Entry { id, .. } if entries.contains(id));
            if before == Some(&row.content) && !changed {
                continue;
            }
            let content = match &row.content {
                RowContent::Made(content) => content.clone(),
                RowContent::Entry { id, editing, forks } => {
                    let Some(entry) = self.model.entry(id) else {
                        continue;
                    };
                    let running = entry.status == EntryStatus::Running;
                    match self.answers.get_mut(id) {
                        Some(answer) if before.is_some() => {
                            let (keep, blocks) = answer.take_changed();
                            taken.grown.push(ChatGrowth {
                                id: row.id.clone(),
                                keep,
                                blocks,
                                running,
                                cut: entry.cut,
                                forks: *forks,
                            });
                            continue;
                        }
                        Some(answer) => ChatRowContent::Answer {
                            blocks: answer.take_all(),
                            running,
                            cut: entry.cut,
                            forks: *forks,
                        },
                        None => rows::entry_row(entry, *editing),
                    }
                }
            };
            taken.rows.push(ChatRow {
                id: row.id.clone(),
                content,
            });
        }
        let now = self.now();
        if self.told.now.as_ref() != Some(&now) {
            taken.now = Some(now.clone());
            self.told.now = Some(now);
        }
        let queue = self.queue();
        if self.told.queue.as_ref() != Some(&queue) {
            taken.queue = Some(queue.clone());
            self.told.queue = Some(queue);
        }
        if std::mem::take(&mut self.changed.requests) {
            taken.requests = Some(self.requests());
        }
        if std::mem::take(&mut self.changed.offer) {
            taken.offer = Some(self.model.offer().into());
        }
        taken.steps = std::mem::take(&mut self.changed.steps)
            .into_iter()
            .collect();
        taken
    }

    fn now(&self) -> ChatNow {
        let state = self.model.state();
        let offer = self.model.offer();
        let held = self.model.is_held();
        ChatNow {
            updating: self.ended.is_none() && !self.model.caught_up(),
            ended: self.ended.clone(),
            empty: state.empty,
            earlier: rows::earlier(&self.model),
            phase: (&state.phase).into(),
            turn: rows::turn(&self.model),
            todo: todo(&state.todo),
            subagents: state
                .subagents
                .iter()
                .map(|subagent| ChatSubagent {
                    step: subagent.entry.to_string(),
                    title: subagent.title.clone(),
                })
                .collect(),
            mode: state.mode.clone(),
            model: state.model.clone(),
            effort: state.effort.clone(),
            context: state.context.map(|context| ChatContext {
                used: context.used,
                total: context.total,
            }),
            working: state.working,
            steers: self.model.steers() && !held,
            hands_over: offer.abilities.hand_over && state.turn.is_none() && !held && !state.empty,
            takes_images: self.model.takes_images(),
        }
    }

    fn queue(&self) -> ChatQueue {
        let queue = self.model.queue();
        // One about to take another's place is there already.
        let replacing = self.model.replacing().map(|message| message.id);
        let messages = queue.messages.iter();
        let messages = messages.filter(|message| Some(message.id) != replacing);
        ChatQueue {
            messages: messages.map(Into::into).collect(),
            paused: queue.paused.map(Into::into),
            goes_on: self.model.queue_goes_on(),
        }
    }

    fn requests(&self) -> Vec<ChatRequest> {
        if self.goes_back {
            return Vec::new();
        }
        let requests = self.model.state().requests.iter();
        requests
            .filter_map(|id| self.request(self.model.entry(id)?))
            .collect()
    }

    fn request(&self, entry: &Entry) -> Option<ChatRequest> {
        let whole = self.whole.get(&entry.id);
        let content = whole.or(entry.request())?;
        Some(request(entry, content, self.is_whole(entry)))
    }

    pub(super) fn is_whole(&self, entry: &Entry) -> bool {
        entry.cut.is_none() || self.whole.contains_key(&entry.id)
    }

    pub(super) fn step(&self, id: &str) -> Option<ChatStepContent> {
        let entry = self.model.entry(&EntryId::new(id))?;
        let mut content = ChatStepContent {
            step: entry.into(),
            blocks: Vec::new(),
            input: String::new(),
            output: String::new(),
            diffs: Vec::new(),
            images: Vec::new(),
            todo: Vec::new(),
            request: None,
            steps: rows::children(&self.model, &entry.id),
            cut: entry.cut,
        };
        match &entry.content {
            EntryContent::Answer { text } | EntryContent::Thought { text } => {
                content.blocks = markdown::blocks(text);
            }
            EntryContent::Tool(tool) => {
                content.input = tool.input.clone();
                content.output = tool.output.clone();
                content.diffs = tool.diffs.iter().map(Into::into).collect();
                content.images = tool.images.iter().map(Into::into).collect();
            }
            EntryContent::Todo(items) => content.todo = todo(items),
            EntryContent::Request(_) => content.request = self.request(entry),
            EntryContent::User(_) | EntryContent::Marker(_) | EntryContent::Unknown { .. } => {}
        }
        Some(content)
    }
}

#[cfg(test)]
mod tests;
