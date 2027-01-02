//! A Chat as a Client reads it (ADR 0115): what the updates of its watch add up to, for the
//! GUI and the phones alike.

mod back;
mod now;
mod steps;
mod turns;

pub use steps::{StepSort, StepsLine, as_tool, command, steps_images, steps_line, steps_status};
pub use turns::{ByTurn, ChangedFile, Group, Run};

use crate::{UNKNOWN_MESSAGE_WINDOW, UNREADABLE};
use condr_core::PaneId;
use condr_core::chat::{
    ChatOffer, ChatPosition, ChatQueue, ChatState, ChatUpdate, Entry, EntryChange, EntryId,
    MAX_CHAT_BYTES, RequestContent, Turn, TurnId,
};
use condr_core::protocol::{
    ChatPage, ChatPageRequest, ChatRequestPart, ChatRequestPartQuery, Failure, decode_chat_request,
    kind,
};
use std::collections::HashMap;
use std::time::Instant;

/// The part of a Chat a Client has: its last stretch, and as many earlier pages as were
/// asked for.
#[derive(Clone, Debug, Default)]
pub struct ChatModel {
    position: Option<ChatPosition>,
    caught_up: bool,
    reopened: Reopened,
    /// By `order`.
    entries: Vec<Entry>,
    orders: HashMap<EntryId, i64>,
    turns: Vec<Turn>,
    earlier: bool,
    state: ChatState,
    queue: ChatQueue,
    offer: ChatOffer,
}

/// What an update changed, so that a Client draws only that again.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ChatChanges {
    /// Everything is new.
    pub replaced: bool,
    /// The Entries added or changed.
    pub entries: Vec<EntryId>,
    pub turns: Vec<TurnId>,
    pub state: bool,
    pub queue: bool,
    pub offer: bool,
}

/// What the Client does next with the watch, after an update or its end.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Received<Changes = ChatChanges> {
    Applied(Changes),
    /// It could not be taken in: the watch is opened again, which brings the whole Chat.
    Reopen,
    /// The watch is over, and why; one the Server did not end itself is to be cancelled.
    Ended(String),
}

/// When a watch was last to be opened again for what could not be taken in.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Reopened(Option<Instant>);

impl Reopened {
    /// Opens it again, unless it was just now: a Server that sends the same again would be
    /// asked for ever.
    pub(crate) fn again<Changes>(&mut self) -> Received<Changes> {
        let long_ago = |at: Instant| at.elapsed() >= UNKNOWN_MESSAGE_WINDOW;
        if self.0.is_none_or(long_ago) {
            self.0 = Some(Instant::now());
            Received::Reopen
        } else {
            Received::Ended(UNREADABLE.to_owned())
        }
    }
}

/// The Client has less of a text than the update goes on from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MissedText;

/// A Request that came cut, as its parts are fetched: nobody may allow what they were not
/// shown whole.
#[derive(Clone, Debug, Default)]
pub struct RequestParts(Vec<u8>);

impl RequestParts {
    /// How much is here.
    pub fn offset(&self) -> u64 {
        self.0.len() as u64
    }

    /// Asks for the next part.
    pub fn next(&self, pane: PaneId, request: EntryId) -> ChatRequestPartQuery {
        ChatRequestPartQuery {
            pane,
            request,
            offset: self.offset(),
        }
    }

    /// Takes the next part: the Request once it is whole, or `None` while more is to come.
    pub fn take(&mut self, part: ChatRequestPart) -> Result<Option<RequestContent>, String> {
        self.0.extend_from_slice(&part.data);
        if self.offset() >= part.total {
            return decode_chat_request(&self.0).map(Some);
        }
        if part.data.is_empty() || part.total > MAX_CHAT_BYTES as u64 {
            return Err("the request did not come whole".to_owned());
        }
        Ok(None)
    }
}

impl ChatModel {
    /// What to open the watch again with.
    pub fn position(&self) -> Option<ChatPosition> {
        self.position
    }

    /// Whether the Client has all the Server has; not so before the first update, nor from
    /// a lost connection until the watch has caught up.
    pub fn caught_up(&self) -> bool {
        self.caught_up
    }

    /// The connection is gone; what the Client has stays on screen.
    pub fn disconnected(&mut self) {
        self.caught_up = false;
    }

    /// In the Chat's order.
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    pub fn entry(&self, id: &EntryId) -> Option<&Entry> {
        self.index(*self.orders.get(id)?)
            .ok()
            .map(|index| &self.entries[index])
    }

    pub fn turns(&self) -> &[Turn] {
        &self.turns
    }

    pub fn turn(&self, id: &TurnId) -> Option<&Turn> {
        self.turns.iter().rev().find(|turn| turn.id == *id)
    }

    /// Whether the Server has Entries before the first one here.
    pub fn has_earlier(&self) -> bool {
        self.earlier
    }

    pub fn state(&self) -> &ChatState {
        &self.state
    }

    pub fn queue(&self) -> &ChatQueue {
        &self.queue
    }

    pub fn offer(&self) -> &ChatOffer {
        &self.offer
    }

    fn index(&self, order: i64) -> Result<usize, usize> {
        self.entries
            .binary_search_by_key(&order, |entry| entry.order)
    }

    /// Takes in what the watch answered.
    pub fn receive(&mut self, outcome: Result<ChatUpdate, Failure>) -> Received {
        let changes = match outcome {
            Ok(update) => self.apply(update).ok(),
            Err(failure) if failure.is(kind::UNDECODABLE) => None,
            Err(failure) => return Received::Ended(failure.message),
        };
        if let Some(changes) = changes {
            return Received::Applied(changes);
        }
        self.position = None;
        self.reopened.again()
    }

    pub fn apply(&mut self, update: ChatUpdate) -> Result<ChatChanges, MissedText> {
        let mut changes = ChatChanges {
            replaced: update.replace,
            ..ChatChanges::default()
        };
        if update.replace {
            self.entries.clear();
            self.orders.clear();
            self.turns.clear();
            self.earlier = update.earlier;
        }
        for turn in update.turns {
            changes.turns.push(turn.id.clone());
            self.put_turn(turn);
        }
        for change in update.changes {
            match change {
                EntryChange::Put(entry) => {
                    // Older than what is here, and asked for by page as it is then.
                    let older = !update.replace
                        && self.earlier
                        && self
                            .entries
                            .first()
                            .is_some_and(|first| entry.order < first.order);
                    if !older {
                        changes.entries.push(entry.id.clone());
                        self.put(*entry);
                    }
                }
                EntryChange::Append { id, at, text } => {
                    let Some(order) = self.orders.get(&id) else {
                        continue;
                    };
                    let at = usize::try_from(at).map_err(|_| MissedText)?;
                    let index = self.index(*order).map_err(|_| MissedText)?;
                    let entry = &mut self.entries[index];
                    let grown = entry.growing_text_mut();
                    let grown = grown.filter(|grown| grown.is_char_boundary(at));
                    let grown = grown.ok_or(MissedText)?;
                    let before = grown.len();
                    grown.truncate(at);
                    grown.push_str(&text);
                    let after = grown.len();
                    // What a command printed in all, of which this has the end.
                    if let Some(whole) = &mut entry.cut {
                        *whole = (*whole + after as u64).saturating_sub(before as u64);
                    }
                    changes.entries.push(id);
                }
            }
        }
        if let Some(state) = update.state {
            self.state = *state;
            changes.state = true;
        }
        if let Some(queue) = update.queue {
            self.queue = queue;
            changes.queue = true;
        }
        if let Some(offer) = update.offer {
            self.offer = *offer;
            changes.offer = true;
        }
        self.position = Some(update.position);
        self.caught_up = update.caught_up;
        Ok(changes)
    }

    /// Asks for the page before the first Entry here, where the Server has one.
    pub fn earlier_page(&self, pane: PaneId) -> Option<ChatPageRequest> {
        self.earlier.then_some(ChatPageRequest {
            pane,
            epoch: self.position?.epoch,
            before: self.entries.first()?.order,
        })
    }

    /// Adds the page `request` asked for, unless another came meanwhile or it belongs to
    /// another reading of the conversation; whether it was added.
    pub fn take_page(&mut self, request: &ChatPageRequest, page: ChatPage) -> bool {
        if page.void || self.earlier_page(request.pane).as_ref() != Some(request) {
            return false;
        }
        for entry in page.entries {
            // The watch may have brought a newer one meanwhile.
            if !self.orders.contains_key(&entry.id) {
                self.put(entry);
            }
        }
        let mut known = std::mem::take(&mut self.turns);
        for turn in page.turns {
            if !known.iter().any(|have| have.id == turn.id) {
                self.turns.push(turn);
            }
        }
        self.turns.append(&mut known);
        self.earlier = page.earlier;
        true
    }

    fn put(&mut self, entry: Entry) {
        self.orders.insert(entry.id.clone(), entry.order);
        match self.index(entry.order) {
            Ok(index) => self.entries[index] = entry,
            Err(index) => self.entries.insert(index, entry),
        }
    }

    fn put_turn(&mut self, turn: Turn) {
        match self.turns.iter_mut().rev().find(|have| have.id == turn.id) {
            Some(have) => *have = turn,
            None => self.turns.push(turn),
        }
    }
}

#[cfg(test)]
mod tests;
