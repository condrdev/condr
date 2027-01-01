//! Going back in a conversation, as a Client shows it (ADR 0115): what can be edited or
//! forked, and what an edit lets go of, before and while the Server carries it out.

use super::{ByTurn, ChatModel};
use condr_core::chat::{
    Editing, Entry, EntryContent, EntryId, QueuedMessage, Turn, TurnOutcome, editing,
    last_compaction,
};
use condr_core::group::read_wake;

impl ChatModel {
    pub fn editing(&self, message: &Entry) -> Editing {
        // What a group chat gave its Member was not written here.
        if matches!(&message.content, EntryContent::User(user) if read_wake(&user.parts).is_some())
        {
            return Editing::No;
        }
        let compacted = last_compaction(self.entries.iter());
        editing(message, self.offer.abilities, compacted)
    }

    /// The last message that can be edited, unless one after it is about to be the last.
    pub fn last_editable(&self) -> Option<&Entry> {
        let mut last_first = self.entries.iter().rev();
        let possible = |entry: &&Entry| self.editing(entry) == Editing::Possible;
        last_first
            .find(|entry| possible(entry) || begins(entry))
            .filter(possible)
    }

    /// Whether another conversation can begin as this one up to the Turn's answer.
    pub fn forks(&self, turn: &Turn) -> bool {
        self.offer.abilities.fork && turn.outcome != TurnOutcome::Running
    }

    /// The message that is about to take the place of another, whose conversation is shown as
    /// if it had. Once something keeps it from that it is a queued one like any other.
    pub fn replacing(&self) -> Option<&QueuedMessage> {
        if self.queue.paused.is_some() || self.problem().is_some() {
            return None;
        }
        let mut queued = self.queue.messages.iter();
        queued.find(|message| message.replaces.is_some())
    }

    /// Whether the Agent changed files after the message, which an edit leaves as they are.
    pub fn changed_files_since(&self, message: &EntryId) -> bool {
        let conversation = self.by_turn();
        let from = conversation.group_of(message);
        let mut after = conversation.groups[from..].iter();
        after.any(|group| !conversation.changes(group).is_empty())
    }
}

/// Whether the Agent was sent the message and has begun nothing on it yet.
fn begins(entry: &Entry) -> bool {
    let sent = matches!(&entry.content, EntryContent::User(message) if !message.unconfirmed);
    sent && entry.turn.is_none()
}

impl ByTurn<'_> {
    /// The conversation as it is once `message` was edited.
    pub fn before(mut self, message: &EntryId) -> Self {
        self.groups.truncate(self.group_of(message));
        self
    }

    /// Where the Turn of `message` is; past the last where none has it.
    fn group_of(&self, message: &EntryId) -> usize {
        let has = |entries: &[&Entry]| entries.iter().any(|entry| entry.id == *message);
        let at = self.groups.iter().position(|group| has(&group.entries));
        at.unwrap_or(self.groups.len())
    }
}
