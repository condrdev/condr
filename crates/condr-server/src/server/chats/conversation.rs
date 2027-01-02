//! A Chat's Entries and Turns as the Server holds them, within their limits, and the updates
//! its watches get from them (ADR 0115).

use condr_core::chat::{
    ChatOffer, ChatPosition, ChatQueue, ChatState, ChatUpdate, Entry, EntryChange, EntryContent,
    EntryId, EntryStatus, MAX_CHAT_BYTES, MAX_ENTRY_BYTES, MAX_TOOL_CALL_BYTES, MessagePart,
    RequestContent, RequestKind, RequestState, ToolCategory, ToolDiff, Turn, TurnId, TurnOutcome,
    cut_text,
};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

/// The Entries one update or page carries at most, in bytes; one alone may be larger.
pub(super) const UPDATE_BYTES: usize = 1024 * 1024;
/// The last stretch of a Chat that a new watch gets at once.
pub(super) const FIRST_BYTES: usize = 256 * 1024;
/// What an Entry costs beside its texts.
const ENTRY_OVERHEAD: usize = 256;
/// What a line of a diff costs beside its text.
const LINE_OVERHEAD: usize = 16;

/// Every change counts `revision` up, and each thing knows the revision it last changed at,
/// so an update is what changed since the one a Client has.
pub(super) struct Conversation {
    /// A reading of the conversation: another one makes every position void.
    epoch: u64,
    revision: u64,
    entries: BTreeMap<i64, Held>,
    orders: HashMap<EntryId, i64>,
    turns: VecDeque<(Turn, u64)>,
    bytes: usize,
    limit: usize,
    /// Oldest Entries were let go to stay within `limit`.
    dropped: bool,
    state: (ChatState, u64),
    queue: (ChatQueue, u64),
    offer: (ChatOffer, u64),
}

struct Held {
    entry: Entry,
    changed: u64,
    /// The last change that was not only more text.
    replaced: u64,
    bytes: usize,
    /// A Request too large to come with its Entry.
    whole: Option<Box<RequestContent>>,
}

/// What one watch's Client has.
#[derive(Debug, Default)]
pub(super) struct Cursor {
    position: Option<ChatPosition>,
    /// How much of each growing text it has; one missing here is sent whole.
    texts: HashMap<EntryId, usize>,
}

impl Cursor {
    /// A watch opened with the position its Client has seen.
    pub(super) fn new(position: Option<ChatPosition>) -> Self {
        Self {
            position,
            texts: HashMap::new(),
        }
    }
}

impl Conversation {
    /// An empty one. `epoch` differs from every other of this Pane's, across restarts too.
    pub(super) fn new(epoch: u64) -> Self {
        Self {
            epoch,
            revision: 1,
            entries: BTreeMap::new(),
            orders: HashMap::new(),
            turns: VecDeque::new(),
            bytes: 0,
            limit: MAX_CHAT_BYTES,
            dropped: false,
            state: (ChatState::default(), 1),
            queue: (ChatQueue::default(), 1),
            offer: (ChatOffer::default(), 1),
        }
    }

    #[cfg(test)]
    pub(super) fn state(&self) -> &ChatState {
        &self.state.0
    }

    #[cfg(test)]
    pub(super) fn queue(&self) -> &ChatQueue {
        &self.queue.0
    }

    pub(super) fn offer(&self) -> &ChatOffer {
        &self.offer.0
    }

    pub(super) fn dropped(&self) -> bool {
        self.dropped
    }

    /// Changes the state; says whether that made a difference.
    pub(super) fn set_state(&mut self, state: ChatState) -> bool {
        if self.state.0 == state {
            return false;
        }
        self.state = (state, self.next());
        true
    }

    /// Told even where it looks the same: a Client shows a message it sent until the first
    /// update after the answer, and one of Condr's own commands may change nothing else.
    pub(super) fn set_queue(&mut self, queue: ChatQueue) {
        self.queue = (queue, self.next());
    }

    pub(super) fn set_offer(&mut self, offer: ChatOffer) -> bool {
        if self.offer.0 == offer {
            return false;
        }
        self.offer = (offer, self.next());
        true
    }

    fn next(&mut self) -> u64 {
        self.revision += 1;
        self.revision
    }

    pub(super) fn entry(&self, id: &EntryId) -> Option<&Entry> {
        Some(&self.entries[self.orders.get(id)?].entry)
    }

    /// Every Entry, oldest first.
    pub(super) fn entries(&self) -> impl DoubleEndedIterator<Item = &Entry> {
        self.entries.values().map(|held| &held.entry)
    }

    /// A Request as its CLI sent it.
    pub(super) fn whole_request(&self, id: &EntryId) -> Option<&RequestContent> {
        let held = &self.entries[self.orders.get(id)?];
        held.whole.as_deref().or_else(|| held.entry.request())
    }

    /// The oldest first.
    pub(super) fn turns(&self) -> impl DoubleEndedIterator<Item = &Turn> {
        self.turns.iter().map(|(turn, _)| turn)
    }

    pub(super) fn turn(&self, id: &TurnId) -> Option<&Turn> {
        self.turns().rev().find(|turn| turn.id == *id)
    }

    /// Adds the Turn, or replaces the one with its id.
    pub(super) fn put_turn(&mut self, turn: Turn) {
        let revision = self.next();
        match self.turns.iter_mut().rev().find(|(t, _)| t.id == turn.id) {
            Some(held) => *held = (turn, revision),
            None => self.turns.push_back((turn, revision)),
        }
    }

    /// Ends the Turn, and closes with it whatever in it is still open, but for what
    /// `goes_on`: `outcome` says how. The Requests of it that waited are withdrawn.
    pub(super) fn end_turn(
        &mut self,
        id: &TurnId,
        outcome: TurnOutcome,
        detail: Option<String>,
        at: Option<u64>,
        goes_on: &[EntryId],
    ) {
        let Some(mut turn) = self.turn(id).cloned() else {
            return;
        };
        turn.outcome = outcome;
        turn.detail = detail;
        turn.ended_at = at;
        self.put_turn(turn);
        let status = match outcome {
            TurnOutcome::Completed => EntryStatus::Completed,
            TurnOutcome::Interrupted => EntryStatus::Interrupted,
            TurnOutcome::Failed | TurnOutcome::Lost => EntryStatus::Failed,
            TurnOutcome::Running | TurnOutcome::Unknown => EntryStatus::Unknown,
        };
        let over = |entry: &Entry| entry.turn.as_ref() == Some(id) && !goes_on.contains(&entry.id);
        self.close(over, status, at);
    }

    /// Closes those of these Entries that are still open. A Request that holds its Agent up is
    /// withdrawn.
    pub(super) fn close(
        &mut self,
        which: impl Fn(&Entry) -> bool,
        status: EntryStatus,
        at: Option<u64>,
    ) {
        let open: Vec<EntryId> = self
            .entries()
            .rev()
            .filter(|entry| which(entry))
            .filter(|entry| {
                entry.status == EntryStatus::Running
                    || entry
                        .request()
                        .is_some_and(|request| request.blocking && request.is_waiting())
            })
            .map(|entry| entry.id.clone())
            .collect();
        for id in open {
            self.edit(&id, |entry| {
                if entry.status == EntryStatus::Running {
                    entry.status = status;
                    entry.ended_at = at;
                }
                if let EntryContent::Request(request) = &mut entry.content
                    && request.blocking
                    && request.is_waiting()
                {
                    request.state = RequestState::Withdrawn;
                }
            });
        }
    }

    /// Adds the Entry at the end, or replaces the one with its id, which keeps its place.
    pub(super) fn put(&mut self, mut entry: Entry) {
        let revision = self.next();
        let order = match self.orders.get(&entry.id) {
            Some(order) => *order,
            None => self
                .entries
                .last_key_value()
                .map_or(0, |(order, _)| order + 1),
        };
        entry.order = order;
        let whole = cut(&mut entry);
        let bytes = weight(&entry) + whole.as_ref().map_or(0, |whole| request_bytes(whole));
        self.bytes += bytes;
        self.orders.insert(entry.id.clone(), order);
        let held = Held {
            entry,
            changed: revision,
            replaced: revision,
            bytes,
            whole,
        };
        if let Some(old) = self.entries.insert(order, held) {
            self.bytes -= old.bytes;
        }
        self.trim();
    }

    /// Changes the Entry in place; says whether there is one.
    pub(super) fn edit(&mut self, id: &EntryId, change: impl FnOnce(&mut Entry)) -> bool {
        let Some(order) = self.orders.get(id) else {
            return false;
        };
        let held = &self.entries[order];
        let mut entry = held.entry.clone();
        // Cut again below, from what it was.
        if let Some(whole) = &held.whole {
            entry.content = EntryContent::Request((**whole).clone());
        }
        change(&mut entry);
        self.put(entry);
        true
    }

    /// Takes back an Entry that turned out never to have been. A watch has no word for that,
    /// so every position is void with it.
    pub(super) fn remove(&mut self, id: &EntryId, epoch: u64) -> bool {
        let Some(held) = self
            .orders
            .remove(id)
            .and_then(|order| self.entries.remove(&order))
        else {
            return false;
        };
        self.bytes -= held.bytes;
        self.epoch = epoch;
        self.next();
        true
    }

    /// Lets go of the Turn `from` and all that came after it, or of everything, and gives the
    /// Entries that went. As for [`Self::remove`], every position is void with them.
    pub(super) fn forget(&mut self, from: Option<&TurnId>, epoch: u64) -> Vec<Entry> {
        // One older than what is here has all of that after it.
        let turn = from.and_then(|from| self.turns().position(|turn| turn.id == *from));
        let order = turn.map_or(i64::MIN, |_| {
            let mut entries = self.entries();
            let first = entries.find(|entry| entry.turn.as_ref() == from);
            first.map_or(i64::MAX, |first| first.order)
        });
        self.turns.truncate(turn.unwrap_or(0));
        let gone = self.entries.split_off(&order);
        for held in gone.values() {
            self.orders.remove(&held.entry.id);
            self.bytes -= held.bytes;
        }
        self.epoch = epoch;
        self.next();
        gone.into_values().map(|held| held.entry).collect()
    }

    /// Adds to the Entry's growing text. Beyond its limit a command's output loses its
    /// beginning, and what is added to any other is only counted.
    pub(super) fn append(&mut self, id: &EntryId, text: &str) {
        let Some(order) = self.orders.get(id).copied() else {
            return;
        };
        let revision = self.next();
        let Some(held) = self.entries.get_mut(&order) else {
            return;
        };
        let limit = entry_limit(&held.entry);
        if is_command(&held.entry.content) {
            let size = held.bytes - ENTRY_OVERHEAD + text.len();
            let already = held.entry.cut;
            let Some(output) = held.entry.growing_text_mut() else {
                return;
            };
            let whole = already.unwrap_or(output.len() as u64) + text.len() as u64;
            output.push_str(text);
            // To half of it, since a Client then gets all of what is left.
            let gone = if size > limit {
                drop_start(output, size - limit / 2)
            } else {
                0
            };
            held.changed = revision;
            if gone > 0 {
                held.replaced = revision;
            }
            if gone > 0 || already.is_some() {
                held.entry.cut = Some(whole);
            }
            held.bytes = held.bytes + text.len() - gone;
            self.bytes = self.bytes + text.len() - gone;
            return self.trim();
        }
        let room = limit.saturating_sub(held.bytes.saturating_sub(ENTRY_OVERHEAD));
        let already = held.entry.cut;
        let kept = if already.is_some() {
            ""
        } else {
            cut_text(text, room)
        };
        let Some(growing) = held.entry.growing_text_mut() else {
            return;
        };
        growing.push_str(kept);
        let length = growing.len();
        held.bytes += kept.len();
        held.changed = revision;
        self.bytes += kept.len();
        if kept.len() < text.len() {
            let missing = (text.len() - kept.len()) as u64;
            held.entry.cut = Some(already.unwrap_or(length as u64) + missing);
            held.replaced = revision;
        }
        self.trim();
    }

    /// Lets the oldest Entries go, never the last, nor a Request someone still has to answer.
    fn trim(&mut self) {
        let last = self.entries.keys().next_back().copied();
        let may_go = |(order, held): &(&i64, &Held)| {
            let waits = held.entry.request().is_some_and(RequestContent::is_waiting);
            Some(**order) != last && !waits
        };
        while self.bytes > self.limit
            && let Some((&order, _)) = self.entries.iter().find(may_go)
        {
            let held = self.entries.remove(&order).expect("just found");
            self.bytes -= held.bytes;
            self.orders.remove(&held.entry.id);
            self.dropped = true;
        }
        // A Turn goes with the last of its Entries.
        while let Some((turn, _)) = self.turns.front()
            && self.dropped
            && self.turns.len() > 1
            && turn.outcome != TurnOutcome::Running
            && !self
                .entries()
                .any(|entry| entry.turn.as_ref() == Some(&turn.id))
        {
            self.turns.pop_front();
        }
    }

    /// The Entries before `before`, as many as a page holds, oldest first, and whether there
    /// are more.
    pub(super) fn page(&self, before: i64) -> (Vec<Entry>, Vec<Turn>, bool) {
        let (entries, earlier) = self.last_before(before, UPDATE_BYTES / 2);
        let turns = self.turns_of(&entries);
        (entries, turns, earlier)
    }

    fn last_before(&self, before: i64, budget: usize) -> (Vec<Entry>, bool) {
        let mut entries = Vec::new();
        let mut bytes = 0;
        let mut earlier = false;
        for held in self.entries.range(..before).rev().map(|(_, held)| held) {
            let size = weight(&held.entry);
            if !entries.is_empty() && bytes + size > budget {
                earlier = true;
                break;
            }
            bytes += size;
            entries.push(held.entry.clone());
        }
        entries.reverse();
        (entries, earlier)
    }

    fn turns_of(&self, entries: &[Entry]) -> Vec<Turn> {
        let named: HashSet<&TurnId> = entries
            .iter()
            .filter_map(|entry| entry.turn.as_ref())
            .collect();
        self.turns()
            .filter(|turn| named.contains(&turn.id) || turn.outcome == TurnOutcome::Running)
            .cloned()
            .collect()
    }

    pub(super) fn position(&self) -> ChatPosition {
        ChatPosition {
            epoch: self.epoch,
            revision: self.revision,
        }
    }

    /// Whether the watch's Client has everything.
    pub(super) fn seen_by(&self, cursor: &Cursor) -> bool {
        cursor.position == Some(self.position())
    }

    pub(super) fn epoch(&self) -> u64 {
        self.epoch
    }

    /// What the watch's Client is missing, as much as one update holds, and moves its cursor
    /// there. A Client whose position is of another epoch gets the last stretch afresh.
    pub(super) fn update(&self, cursor: &mut Cursor) -> ChatUpdate {
        let now = self.position();
        let since = match cursor.position {
            Some(position)
                if position.epoch == self.epoch && position.revision <= self.revision =>
            {
                position.revision
            }
            _ => return self.afresh(cursor, now),
        };

        let mut changed: Vec<&Held> = self
            .entries
            .values()
            .filter(|held| held.changed > since)
            .collect();
        changed.sort_unstable_by_key(|held| held.changed);
        let mut changes = Vec::new();
        let mut bytes = 0;
        let mut position = now;
        for (index, held) in changed.iter().enumerate() {
            let entry = &held.entry;
            let has = cursor
                .texts
                .get(&entry.id)
                .copied()
                .filter(|_| held.replaced <= since);
            let change = match (has, entry.growing_text()) {
                (Some(has), Some(text)) => EntryChange::Append {
                    id: entry.id.clone(),
                    at: has as u64,
                    text: text[has..].to_owned(),
                },
                _ => EntryChange::Put(Box::new(entry.clone())),
            };
            let size = match &change {
                EntryChange::Append { text, .. } => text.len() + ENTRY_OVERHEAD,
                EntryChange::Put(entry) => weight(entry),
            };
            if !changes.is_empty() && bytes + size > UPDATE_BYTES {
                position.revision = changed[index - 1].changed;
                break;
            }
            bytes += size;
            remember(&mut cursor.texts, entry);
            changes.push(change);
        }
        cursor.position = Some(position);
        ChatUpdate {
            position,
            replace: false,
            caught_up: position == now,
            state: (self.state.1 > since).then(|| Box::new(self.state.0.clone())),
            queue: (self.queue.1 > since).then(|| self.queue.0.clone()),
            offer: (self.offer.1 > since).then(|| Box::new(self.offer.0.clone())),
            turns: self
                .turns
                .iter()
                .filter(|(_, changed)| *changed > since)
                .map(|(turn, _)| turn.clone())
                .collect(),
            changes,
            earlier: false,
        }
    }

    fn afresh(&self, cursor: &mut Cursor, now: ChatPosition) -> ChatUpdate {
        let (entries, earlier) = self.last_before(i64::MAX, FIRST_BYTES);
        cursor.position = Some(now);
        cursor.texts.clear();
        for entry in &entries {
            remember(&mut cursor.texts, entry);
        }
        ChatUpdate {
            position: now,
            replace: true,
            caught_up: true,
            state: Some(Box::new(self.state.0.clone())),
            queue: Some(self.queue.0.clone()),
            offer: Some(Box::new(self.offer.0.clone())),
            turns: self.turns_of(&entries),
            changes: entries
                .into_iter()
                .map(|entry| EntryChange::Put(Box::new(entry)))
                .collect(),
            earlier,
        }
    }
}

/// Keeps how much of the Entry's text a Client has now, while it may still grow.
fn remember(texts: &mut HashMap<EntryId, usize>, entry: &Entry) {
    match entry.growing_text() {
        Some(text) if entry.status == EntryStatus::Running => {
            texts.insert(entry.id.clone(), text.len());
        }
        _ => {
            texts.remove(&entry.id);
        }
    }
}

/// A command says how it went last.
fn is_command(content: &EntryContent) -> bool {
    matches!(content, EntryContent::Tool(tool) if tool.category == ToolCategory::Run)
}

/// Takes at least `bytes` off the beginning of `text`, on a character, and says how many.
fn drop_start(text: &mut String, bytes: usize) -> usize {
    let gone = text.ceil_char_boundary(bytes.min(text.len()));
    text.drain(..gone);
    gone
}

fn entry_limit(entry: &Entry) -> usize {
    match entry.content {
        EntryContent::Tool(_) => MAX_TOOL_CALL_BYTES,
        _ => MAX_ENTRY_BYTES,
    }
}

pub(super) fn weight(entry: &Entry) -> usize {
    ENTRY_OVERHEAD + entry.summary.len() + content_bytes(&entry.content)
}

fn content_bytes(content: &EntryContent) -> usize {
    match content {
        EntryContent::User(user) => user
            .parts
            .iter()
            .map(|part| match part {
                MessagePart::Text(text) | MessagePart::File(text) => text.len(),
                MessagePart::Reference { path, .. } => path.as_str().len(),
                MessagePart::Image(_) => ENTRY_OVERHEAD,
            })
            .sum(),
        EntryContent::Answer { text } | EntryContent::Thought { text } => text.len(),
        EntryContent::Tool(tool) => {
            tool.title.len()
                + tool.input.len()
                + tool.output.len()
                + diffs_bytes(&tool.diffs)
                + tool.images.len() * ENTRY_OVERHEAD
        }
        EntryContent::Todo(items) => items
            .iter()
            .map(|item| item.text.len() + LINE_OVERHEAD)
            .sum(),
        EntryContent::Request(request) => request_bytes(request),
        EntryContent::Marker(marker) => marker.text.len(),
        EntryContent::Unknown { kind } => kind.len(),
    }
}

fn diffs_bytes(diffs: &[ToolDiff]) -> usize {
    diffs
        .iter()
        .map(|diff| {
            diff.path.len()
                + diff
                    .hunks
                    .iter()
                    .flat_map(|hunk| &hunk.lines)
                    .map(|line| line.text.len() + LINE_OVERHEAD)
                    .sum::<usize>()
        })
        .sum()
}

fn request_bytes(request: &RequestContent) -> usize {
    let kind = match &request.kind {
        RequestKind::Permission {
            title,
            reason,
            input,
            diffs,
            ..
        } => {
            title.len() + reason.as_ref().map_or(0, String::len) + input.len() + diffs_bytes(diffs)
        }
        RequestKind::Question { message, questions } => {
            message.as_ref().map_or(0, String::len)
                + questions
                    .iter()
                    .map(|question| {
                        question.text.len()
                            + question
                                .options
                                .iter()
                                .map(|option| {
                                    option.label.len()
                                        + option.description.as_ref().map_or(0, String::len)
                                        + option.preview.as_ref().map_or(0, String::len)
                                })
                                .sum::<usize>()
                    })
                    .sum::<usize>()
        }
        RequestKind::PlanReview { plan } => plan.len(),
        RequestKind::Unknown => 0,
    };
    kind + request
        .options
        .iter()
        .map(|option| {
            option.id.len()
                + option.label.as_ref().map_or(0, String::len)
                + option.rule.as_ref().map_or(0, |rule| rule.text.len())
        })
        .sum::<usize>()
}

/// Cuts the Entry to its limit, which `cut` then says. A Request too large is returned
/// whole, since whoever answers it must be able to read all of it.
fn cut(entry: &mut Entry) -> Option<Box<RequestContent>> {
    let limit = entry_limit(entry);
    let size = content_bytes(&entry.content);
    if size <= limit {
        // Its adapter may have cut it already, or it was cut before an edit.
        return None;
    }
    let whole = match &entry.content {
        EntryContent::Request(request) => Some(Box::new(request.clone())),
        _ => None,
    };
    entry.cut = Some(entry.cut.unwrap_or(0).max(size as u64));
    let mut room = limit;
    let mut keep = |text: &mut String| {
        let kept = cut_text(text, room).len();
        text.truncate(kept);
        room -= kept;
    };
    match &mut entry.content {
        EntryContent::User(user) => {
            for part in &mut user.parts {
                if let MessagePart::Text(text) = part {
                    keep(text);
                }
            }
        }
        EntryContent::Answer { text } | EntryContent::Thought { text } => keep(text),
        EntryContent::Tool(tool) => {
            keep(&mut tool.title);
            keep(&mut tool.input);
            room = cut_diffs(&mut tool.diffs, room);
            if tool.category == ToolCategory::Run {
                let over = tool.output.len().saturating_sub(room);
                drop_start(&mut tool.output, over);
            } else {
                let kept = cut_text(&tool.output, room).len();
                tool.output.truncate(kept);
            }
        }
        EntryContent::Todo(items) => {
            for item in items {
                keep(&mut item.text);
            }
        }
        EntryContent::Request(request) => match &mut request.kind {
            RequestKind::Permission { input, diffs, .. } => {
                keep(input);
                cut_diffs(diffs, room);
            }
            RequestKind::Question { questions, .. } => {
                for option in questions
                    .iter_mut()
                    .flat_map(|question| &mut question.options)
                {
                    option.preview = None;
                }
                for question in questions {
                    keep(&mut question.text);
                }
            }
            RequestKind::PlanReview { plan } => keep(plan),
            RequestKind::Unknown => {}
        },
        EntryContent::Marker(marker) => keep(&mut marker.text),
        EntryContent::Unknown { kind } => keep(kind),
    }
    whole
}

/// Keeps the hunks that fit in `room`, and says what is left of it.
fn cut_diffs(diffs: &mut [ToolDiff], mut room: usize) -> usize {
    for diff in diffs {
        diff.hunks.retain(|hunk| {
            let size: usize = hunk
                .lines
                .iter()
                .map(|line| line.text.len() + LINE_OVERHEAD)
                .sum();
            let fits = size <= room;
            if fits {
                room -= size;
            }
            fits
        });
    }
    room
}

#[cfg(test)]
mod tests {
    use super::*;
    use condr_client::chat::ChatModel;
    use condr_core::PaneId;
    use condr_core::chat::ToolCall;
    use condr_core::protocol::ChatPage;

    fn answer(id: &str, turn: &str, text: &str) -> Entry {
        Entry {
            id: EntryId::new(id),
            order: 0,
            turn: Some(TurnId::new(turn)),
            parent: None,
            at: Some(1),
            ended_at: None,
            status: EntryStatus::Running,
            summary: String::new(),
            cut: None,
            content: EntryContent::Answer { text: text.into() },
        }
    }

    fn turn(id: &str) -> Turn {
        Turn {
            id: TurnId::new(id),
            message: None,
            sender: None,
            started_at: Some(1),
            ended_at: None,
            outcome: TurnOutcome::Running,
            detail: None,
            cut_by_restart: false,
        }
    }

    fn plan(id: &str, plan: String) -> Entry {
        Entry {
            content: EntryContent::Request(RequestContent {
                kind: RequestKind::PlanReview { plan },
                options: Vec::new(),
                blocking: true,
                state: RequestState::Waiting,
            }),
            ..answer(id, "t", "")
        }
    }

    /// One watch and what its Client makes of the updates.
    struct Client {
        cursor: Cursor,
        model: ChatModel,
    }

    impl Client {
        fn new() -> Self {
            Self {
                cursor: Cursor::new(None),
                model: ChatModel::default(),
            }
        }

        fn take(&mut self, conversation: &Conversation) {
            let update = conversation.update(&mut self.cursor);
            let bytes: usize = update
                .changes
                .iter()
                .map(|change| match change {
                    EntryChange::Put(entry) => weight(entry),
                    EntryChange::Append { text, .. } => text.len(),
                })
                .sum();
            assert!(bytes <= UPDATE_BYTES + MAX_ENTRY_BYTES + ENTRY_OVERHEAD);
            self.model.apply(update).expect("no text is missing");
        }

        fn same_as(&self, conversation: &Conversation) {
            let entries = self.model.entries();
            let first = entries.first().map_or(i64::MAX, |entry| entry.order);
            assert!(
                conversation
                    .entries()
                    .filter(|entry| entry.order >= first)
                    .eq(entries.iter().filter(|entry| {
                        // The Server may have let go of what the Client still shows.
                        conversation.entry(&entry.id).is_some()
                    })),
                "a Client that caught up shows what the Server has"
            );
            assert_eq!(self.model.state(), conversation.state());
            assert_eq!(self.model.queue(), conversation.queue());
        }
    }

    /// Whatever happens in whatever order, a Client that skips steps, reconnects or pages
    /// back ends with the Server's text, byte for byte.
    #[test]
    fn every_client_ends_with_what_the_server_has() {
        for seed in 1..200u64 {
            let mut random = seed;
            let mut next = |below: u64| {
                random = random
                    .wrapping_mul(6_364_136_223_846_793_005)
                    .wrapping_add(1_442_695_040_888_963_407);
                (random >> 33) % below
            };
            let mut conversation = Conversation::new(seed);
            conversation.limit = 40_000;
            let mut clients = [Client::new(), Client::new(), Client::new()];
            let mut made = 0;
            for step in 0..300 {
                let id = format!("e{}", next(made + 1));
                match next(10) {
                    0 => {
                        made += 1;
                        conversation.put_turn(turn(&format!("t{made}")));
                        conversation.put(answer(
                            &format!("e{made}"),
                            &format!("t{made}"),
                            &"start ".repeat(next(500) as usize),
                        ));
                    }
                    1 => {
                        conversation.edit(&EntryId::new(id), |entry| {
                            entry.status = EntryStatus::Completed;
                        });
                    }
                    2 => conversation.end_turn(
                        &TurnId::new(format!("t{}", next(made + 1))),
                        TurnOutcome::Interrupted,
                        None,
                        Some(step),
                        &[],
                    ),
                    3 => {
                        conversation.set_state(ChatState {
                            mode: Some(step.to_string()),
                            ..ChatState::default()
                        });
                    }
                    _ => conversation.append(&EntryId::new(id), "日本語 text "),
                }
                let client = &mut clients[next(3) as usize];
                match next(12) {
                    // It lost its connection, and opens the watch again where it was.
                    0 => client.cursor = Cursor::new(client.model.position()),
                    1 => {
                        if let Some(asked) = client.model.earlier_page(PaneId::from_u64(1)) {
                            let (entries, turns, earlier) = conversation.page(asked.before);
                            let page = ChatPage {
                                entries,
                                turns,
                                earlier,
                                void: false,
                            };
                            assert!(client.model.take_page(&asked, page));
                        }
                    }
                    2..6 => client.take(&conversation),
                    _ => {}
                }
            }
            for client in &mut clients {
                while !conversation.seen_by(&client.cursor) {
                    client.take(&conversation);
                }
                client.same_as(&conversation);
            }
        }
    }

    #[test]
    fn an_entry_taken_back_is_gone_from_every_client() {
        let mut conversation = Conversation::new(1);
        conversation.put(answer("a", "t", "one"));
        conversation.put(answer("b", "t", "two"));
        let mut client = Client::new();
        client.take(&conversation);
        assert!(conversation.remove(&EntryId::new("a"), 2));
        assert!(!conversation.remove(&EntryId::new("a"), 3));
        assert!(!conversation.seen_by(&client.cursor));
        client.take(&conversation);
        client.same_as(&conversation);
        conversation.put(answer("c", "t", "three"));
        client.take(&conversation);
        client.same_as(&conversation);
    }

    #[test]
    fn a_commands_output_keeps_its_end_and_what_else_grows_its_beginning() {
        let call = |category| Entry {
            content: EntryContent::Tool(ToolCall {
                category,
                name: "Bash".into(),
                title: "yes".into(),
                input: String::new(),
                output: String::new(),
                diffs: Vec::new(),
                images: Vec::new(),
                exit_code: None,
            }),
            ..answer("c", "t", "")
        };
        let id = EntryId::new("c");
        let piece = format!("{}é", "x".repeat(1000));
        let pieces = MAX_TOOL_CALL_BYTES / piece.len() * 3;
        for (category, keeps_end) in [(ToolCategory::Run, true), (ToolCategory::Fetch, false)] {
            let mut conversation = Conversation::new(1);
            conversation.put(call(category));
            let mut client = Client::new();
            client.take(&conversation);
            for index in 0..pieces {
                conversation.append(&id, &format!("{index}{piece}"));
                if index % 7 == 0 {
                    client.take(&conversation);
                }
            }
            client.take(&conversation);
            client.same_as(&conversation);
            let entry = conversation.entry(&id).unwrap();
            let EntryContent::Tool(tool) = &entry.content else {
                unreachable!()
            };
            assert!(tool.output.len() <= MAX_TOOL_CALL_BYTES);
            assert_eq!(
                tool.output.ends_with(&format!("{}{piece}", pieces - 1)),
                keeps_end
            );
            assert_eq!(tool.output.starts_with("0x"), !keeps_end);
            let digits: usize = (0..pieces).map(|index| index.to_string().len()).sum();
            let whole = (digits + pieces * piece.len()) as u64;
            assert_eq!(entry.cut, Some(whole));
            // The CLI tells the whole of it at the end.
            let mut last = call(category);
            if let EntryContent::Tool(tool) = &mut last.content {
                tool.output = format!("first{}last", "x".repeat(MAX_TOOL_CALL_BYTES));
            }
            conversation.put(last);
            let entry = conversation.entry(&id).unwrap();
            let EntryContent::Tool(tool) = &entry.content else {
                unreachable!()
            };
            assert_eq!(tool.output.ends_with("last"), keeps_end);
            assert_eq!(tool.output.starts_with("first"), !keeps_end);
        }
    }

    #[test]
    fn new_text_goes_alone_and_an_update_holds_so_much() {
        let mut conversation = Conversation::new(1);
        conversation.put(answer("a", "t", "one"));
        let mut client = Client::new();
        client.take(&conversation);
        conversation.append(&EntryId::new("a"), " two");
        conversation.append(&EntryId::new("a"), " three");
        let mut cursor = std::mem::take(&mut client.cursor);
        let update = conversation.update(&mut cursor);
        assert_eq!(
            update.changes,
            [EntryChange::Append {
                id: EntryId::new("a"),
                at: 3,
                text: " two three".into()
            }]
        );
        assert!(update.caught_up && update.state.is_none() && update.queue.is_none());

        // Far behind, it catches up in parts and says when it has.
        let mut cursor = Cursor::new(Some(ChatPosition {
            epoch: 1,
            revision: 1,
        }));
        for index in 0..12 {
            conversation.put(answer(&format!("b{index}"), "t", &"x".repeat(200_000)));
        }
        let mut parts = 0;
        while !conversation.seen_by(&cursor) {
            let update = conversation.update(&mut cursor);
            parts += 1;
            assert_eq!(update.caught_up, conversation.seen_by(&cursor));
        }
        assert_eq!(parts, 3);

        // A position of another reading is void.
        let mut cursor = Cursor::new(Some(ChatPosition {
            epoch: 9,
            revision: 3,
        }));
        let update = conversation.update(&mut cursor);
        assert!(update.replace && update.earlier);
        assert_eq!(update.changes.len(), 1, "the last stretch");
    }

    #[test]
    fn what_is_too_long_is_cut_and_says_how_long_it_was_but_a_request_stays_whole() {
        let mut conversation = Conversation::new(1);
        let long = "é".repeat(MAX_ENTRY_BYTES);
        conversation.put(answer("a", "t", &long));
        let entry = conversation.entry(&EntryId::new("a")).unwrap();
        assert_eq!(entry.cut, Some(long.len() as u64));
        assert!(entry.growing_text().unwrap().len() <= MAX_ENTRY_BYTES);

        let tool = |output: &str| Entry {
            content: EntryContent::Tool(ToolCall {
                category: ToolCategory::Run,
                name: "Bash".into(),
                title: "logs".into(),
                input: "cat log".into(),
                output: output.into(),
                diffs: Vec::new(),
                images: Vec::new(),
                exit_code: None,
            }),
            ..answer("c", "t", "")
        };
        conversation.put(tool(""));
        for _ in 0..3 {
            conversation.append(&EntryId::new("c"), &"x".repeat(MAX_TOOL_CALL_BYTES / 2));
        }
        let entry = conversation.entry(&EntryId::new("c")).unwrap();
        assert_eq!(entry.cut, Some(3 * (MAX_TOOL_CALL_BYTES / 2) as u64));
        assert!(entry.growing_text().unwrap().len() <= MAX_TOOL_CALL_BYTES);

        conversation.put(plan("p", long.clone()));
        let shown = conversation.entry(&EntryId::new("p")).unwrap();
        assert_eq!(shown.cut, Some(long.len() as u64));
        // An answer to it leaves the whole one readable, and the Entry cut.
        conversation.edit(&EntryId::new("p"), |entry| entry.at = Some(5));
        assert!(matches!(
            &conversation.whole_request(&EntryId::new("p")).unwrap().kind,
            RequestKind::PlanReview { plan } if *plan == long
        ));
        let shown = conversation.entry(&EntryId::new("p")).unwrap();
        assert_eq!(shown.cut, Some(long.len() as u64));
    }

    #[test]
    fn a_turn_that_ends_closes_what_is_open_in_it() {
        let mut conversation = Conversation::new(1);
        conversation.put_turn(turn("t"));
        conversation.put(answer("a", "t", "half"));
        conversation.put(plan("p", "do it".into()));
        conversation.put(answer("other", "u", "goes on"));
        conversation.end_turn(&TurnId::new("t"), TurnOutcome::Lost, None, Some(9), &[]);
        let entry = |id: &str| conversation.entry(&EntryId::new(id)).unwrap();
        assert_eq!(entry("a").status, EntryStatus::Failed);
        assert_eq!(entry("p").request().unwrap().state, RequestState::Withdrawn);
        assert_eq!(entry("other").status, EntryStatus::Running);
        let ended = conversation.turn(&TurnId::new("t")).unwrap();
        assert_eq!(
            (ended.outcome, ended.ended_at),
            (TurnOutcome::Lost, Some(9))
        );
    }

    #[test]
    fn a_chat_over_its_limit_lets_its_oldest_go() {
        let mut conversation = Conversation::new(1);
        conversation.limit = 10_000;
        for index in 0..10 {
            conversation.put_turn(Turn {
                outcome: TurnOutcome::Completed,
                ..turn(&format!("t{index}"))
            });
            conversation.put(answer(
                &format!("e{index}"),
                &format!("t{index}"),
                &"x".repeat(2000),
            ));
        }
        assert!(conversation.dropped());
        assert_eq!(conversation.entries().count(), 4);
        assert_eq!(conversation.turns().count(), 4);
        assert!(conversation.entry(&EntryId::new("e0")).is_none());
    }

    #[test]
    fn a_request_that_waits_stays_whatever_follows_it() {
        let mut conversation = Conversation::new(1);
        conversation.limit = 10_000;
        conversation.put(plan("p", "do it".into()));
        let more = |conversation: &mut Conversation, name: &str| {
            for index in 0..10 {
                let text = "x".repeat(2000);
                conversation.put(answer(&format!("{name}{index}"), "t", &text));
            }
        };
        more(&mut conversation, "a");
        let id = EntryId::new("p");
        assert!(conversation.whole_request(&id).is_some());
        assert_eq!(conversation.entries().count(), 5);
        assert!(conversation.bytes <= conversation.limit);
        conversation.edit(&id, |entry| {
            if let EntryContent::Request(request) = &mut entry.content {
                request.state = RequestState::Withdrawn;
            }
        });
        more(&mut conversation, "b");
        assert!(conversation.entry(&id).is_none(), "it no longer waits");
    }
}
