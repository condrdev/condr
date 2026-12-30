//! What waits to go to the Agent, and whether it goes (ADR 0115): the messages in their
//! order, how many there may be, and the pause. When the Agent can take one is the Chat's to
//! say.

use super::super::stored::Replaces;
use super::Command;
use condr_core::chat::{
    ChatQueue, MAX_QUEUED_MESSAGES, MessageId, MessagePart, PauseReason, QueuedMessage,
    SHOWN_QUEUED_TEXT_BYTES, Sender, cut_text,
};
use condr_core::protocol::{Failure, kind};
use std::collections::{VecDeque, vec_deque};

pub(super) struct Queued {
    pub(super) id: MessageId,
    pub(super) sender: Sender,
    pub(super) parts: Vec<MessagePart>,
    pub(super) queued_at: u64,
    /// Its place in line, which it keeps when it comes back.
    pub(super) position: i64,
    pub(super) command: Option<Command>,
    /// Into the Turn under way, or the one that is about to begin.
    pub(super) steer: bool,
    /// Its row is in the store.
    pub(super) written: bool,
    /// By that row alone, which the Server may have had no time to change once it was sent.
    pub(super) restored: bool,
    pub(super) images: Images,
    pub(super) replaces: Option<Replaces>,
    /// Clients see it here, which they never do of one that goes at once.
    pub(super) listed: bool,
}

pub(super) enum Images {
    /// Not read yet.
    Named,
    Reading,
    /// Each one's media type and base64, in the message's order.
    Read(Vec<(String, String)>),
}

impl Queued {
    /// One that was never in the queue, which gives it its position.
    pub(super) fn new(
        id: MessageId,
        sender: Sender,
        parts: Vec<MessagePart>,
        command: Option<Command>,
        queued_at: u64,
    ) -> Self {
        Self {
            id,
            sender,
            parts,
            queued_at,
            position: 0,
            command,
            steer: false,
            written: false,
            restored: false,
            images: Images::Named,
            replaces: None,
            listed: false,
        }
    }

    /// Its images are read.
    pub(super) fn is_read(&self) -> bool {
        matches!(self.images, Images::Read(_))
    }

    /// As Clients see it, its text cut.
    fn shown(&self) -> QueuedMessage {
        let mut room = SHOWN_QUEUED_TEXT_BYTES;
        let mut cut = false;
        let mut parts = Vec::new();
        for part in &self.parts {
            parts.push(match part {
                MessagePart::Text(text) => {
                    let kept = cut_text(text, room);
                    room -= kept.len();
                    cut |= kept.len() < text.len();
                    MessagePart::Text(kept.to_owned())
                }
                part => part.clone(),
            });
        }
        QueuedMessage {
            id: self.id,
            sender: self.sender.clone(),
            parts,
            cut,
            queued_at: self.queued_at,
            command: self.command.is_some(),
            replaces: self.replaces.as_ref().map(|it| it.entry.clone()),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) enum Place {
    First,
    Last,
}

#[derive(Default)]
pub(super) struct Queue {
    /// By their positions.
    messages: VecDeque<Queued>,
    /// After that of every message there ever was.
    next_position: i64,
    pause: Option<PauseReason>,
    /// A Team's messages waited for the Chat when the Server restarted, which are not here.
    team_waits: bool,
    changed: bool,
}

impl Queue {
    /// Takes a new message, unless it is full, and runs again.
    pub(super) fn add(&mut self, message: Queued, place: Place) -> Result<&Queued, Failure> {
        if self.messages.len() >= MAX_QUEUED_MESSAGES {
            return Err(Failure::new(
                kind::QUEUE_FULL,
                format!("the queue holds {MAX_QUEUED_MESSAGES} messages"),
            ));
        }
        let position = match (place, self.messages.front()) {
            (Place::First, Some(first)) => first.position - 1,
            _ => self.next_position,
        };
        self.run();
        Ok(self.insert(Queued {
            position,
            ..message
        }))
    }

    /// Puts a message that was here before where it was in line. One that has been taken is
    /// never refused.
    pub(super) fn put_back(&mut self, message: Queued) {
        self.insert(message);
    }

    fn insert(&mut self, message: Queued) -> &Queued {
        self.starts_after(message.position);
        let index = self
            .messages
            .partition_point(|queued| queued.position < message.position);
        self.messages.insert(index, message);
        self.changed = true;
        &self.messages[index]
    }

    /// What comes last from now on comes after a message that had this position.
    pub(super) fn starts_after(&mut self, position: i64) {
        self.next_position = self.next_position.max(position + 1);
    }

    /// The next to go once the store has it: a steered one, which no pause holds, if the
    /// Turn under way `can_steer`, else the first.
    pub(super) fn next(&self, can_steer: bool) -> Option<&Queued> {
        let mut messages = self.messages.iter();
        let steered = messages.find(|m| can_steer && m.steer && m.written);
        steered.or_else(|| self.messages.front().filter(|_| self.is_due()))
    }

    /// The Turn that messages were to join takes none, and a later one is not it.
    pub(super) fn steer_none(&mut self) {
        for message in &mut self.messages {
            message.steer = false;
        }
    }

    /// Whether the first waits for nothing but the Agent.
    pub(super) fn is_due(&self) -> bool {
        let first = self.messages.front();
        first.is_some_and(|first| first.written) && !self.is_paused()
    }

    /// Takes a message out, to go or to go back to whoever wrote it.
    pub(super) fn take(&mut self, id: MessageId) -> Option<Queued> {
        let index = self.messages.iter().position(|queued| queued.id == id)?;
        self.changed = true;
        self.messages.remove(index)
    }

    pub(super) fn has(&self, id: MessageId) -> bool {
        self.messages.iter().any(|queued| queued.id == id)
    }

    /// For how far a message is ready to go, which [`Self::show_again`] tells Clients.
    pub(super) fn get_mut(&mut self, id: MessageId) -> Option<&mut Queued> {
        self.messages.iter_mut().find(|queued| queued.id == id)
    }

    /// In the order they go.
    pub(super) fn iter(&self) -> vec_deque::Iter<'_, Queued> {
        self.messages.iter()
    }

    pub(super) fn pause(&mut self, reason: PauseReason) {
        self.steer_none();
        self.pause = Some(reason);
        self.changed = true;
    }

    /// The Server restarted. A Team that waited for the Chat waits on until the queue runs.
    pub(super) fn pause_after_restart(&mut self, team_waits: bool) {
        self.team_waits = team_waits;
        self.pause(PauseReason::ServerRestarted);
    }

    pub(super) fn run(&mut self) {
        self.pause = None;
        self.team_waits = false;
        self.changed = true;
    }

    /// What it was paused for did not happen: it runs again unless something waits by now.
    pub(super) fn run_if_nothing_waits(&mut self) {
        if self.messages.is_empty() && !self.team_waits {
            self.run();
        }
    }

    /// Whether what comes in would wait, unless it is a message of its own.
    pub(super) fn is_paused(&self) -> bool {
        self.pause.is_some()
    }

    /// Why the messages in it wait.
    pub(super) fn paused(&self) -> Option<PauseReason> {
        self.pause.filter(|_| !self.messages.is_empty())
    }

    /// The queue as Clients see it, when that may have changed since this was last asked. A
    /// message comes into it once it waits for more than the store and its images.
    pub(super) fn changes(&mut self) -> Option<ChatQueue> {
        if !std::mem::take(&mut self.changed) {
            return None;
        }
        for message in &mut self.messages {
            message.listed |= message.written && !matches!(message.images, Images::Reading);
        }
        let listed = self.messages.iter().filter(|message| message.listed);
        let messages: Vec<_> = listed.map(Queued::shown).collect();
        let paused = self.pause.filter(|_| !messages.is_empty());
        Some(ChatQueue { messages, paused })
    }

    /// The conversation it is shown with is another, or a message is further on its way.
    pub(super) fn show_again(&mut self) {
        self.changed = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use condr_core::chat::Origin;

    fn message(id: u128) -> Queued {
        let parts = vec![MessagePart::Text(id.to_string())];
        let id = MessageId::from_u128(id);
        Queued {
            written: true,
            ..Queued::new(id, Sender::user(Origin::Desktop), parts, None, 7)
        }
    }

    fn of(ids: impl IntoIterator<Item = u128>) -> Queue {
        let mut queue = Queue::default();
        for id in ids {
            queue.add(message(id), Place::Last).unwrap();
        }
        queue
    }

    fn order(queue: &Queue) -> Vec<u128> {
        let ids = queue.iter().map(|queued| queued.id);
        ids.map(|id| u128::from_be_bytes(*id.as_bytes())).collect()
    }

    fn next(queue: &Queue, can_steer: bool) -> Option<MessageId> {
        queue.next(can_steer).map(|queued| queued.id)
    }

    #[test]
    fn a_message_goes_first_or_last_and_comes_back_where_it_was() {
        let mut queue = of([1, 2, 3]);
        queue.add(message(4), Place::First).unwrap();
        assert_eq!(order(&queue), [4, 1, 2, 3]);
        let two = queue.take(MessageId::from_u128(2)).unwrap();
        assert!(!queue.has(two.id));
        queue.put_back(two);
        assert_eq!(order(&queue), [4, 1, 2, 3]);
        // The last one's place is not given to another while it is away.
        let three = queue.take(MessageId::from_u128(3)).unwrap();
        queue.add(message(5), Place::Last).unwrap();
        queue.put_back(three);
        assert_eq!(order(&queue), [4, 1, 2, 3, 5]);
        // Nor that of one that went before a restart.
        let mut queue = Queue::default();
        queue.starts_after(8);
        assert_eq!(queue.add(message(1), Place::First).unwrap().position, 9);
    }

    #[test]
    fn a_full_queue_takes_nothing_new_at_either_end_and_stays_as_it_was() {
        let all = 0..MAX_QUEUED_MESSAGES as u128;
        let mut queue = of(all.clone());
        queue.pause(PauseReason::TurnFailed);
        for place in [Place::First, Place::Last] {
            let refused = queue.add(message(1_000), place).err().unwrap();
            assert_eq!(refused.kind, kind::QUEUE_FULL);
        }
        assert_eq!(queue.paused(), Some(PauseReason::TurnFailed));
        assert_eq!(order(&queue), all.collect::<Vec<_>>());
        // One that was taken once is not lost for it.
        let mut back = message(1_000);
        back.position = -1;
        queue.put_back(back);
        assert_eq!(order(&queue)[0], 1_000);
    }

    #[test]
    fn the_first_goes_once_it_is_written_and_nothing_pauses() {
        let mut queue = of([1, 2]);
        let first = MessageId::from_u128(1);
        queue.get_mut(first).unwrap().written = false;
        assert_eq!(next(&queue, false), None, "nothing passes it");
        queue.get_mut(first).unwrap().written = true;
        assert_eq!(next(&queue, false), Some(first));
        queue.pause(PauseReason::Interrupted);
        assert_eq!(next(&queue, false), None);
        // A new message lets it run, from its front.
        queue.add(message(3), Place::Last).unwrap();
        assert_eq!(next(&queue, false), Some(first));
    }

    #[test]
    fn a_steered_message_passes_the_others_into_the_turn_under_way_or_none() {
        let mut queue = of([1, 2]);
        queue.pause(PauseReason::Interrupted);
        let second = MessageId::from_u128(2);
        queue.get_mut(second).unwrap().steer = true;
        assert_eq!(next(&queue, false), None, "it waits for one that takes it");
        assert_eq!(next(&queue, true), Some(second));
        queue.steer_none();
        assert_eq!(next(&queue, true), None);
        // What stops the Turn stops what was to join it.
        queue.get_mut(second).unwrap().steer = true;
        queue.pause(PauseReason::Interrupted);
        assert_eq!(next(&queue, true), None);
    }

    #[test]
    fn a_pause_is_told_while_messages_wait_and_ends_when_nothing_does() {
        let mut queue = Queue::default();
        queue.pause_after_restart(true);
        assert!(queue.is_paused());
        assert_eq!(queue.paused(), None);
        queue.run_if_nothing_waits();
        assert!(queue.is_paused(), "the Team waits");
        queue.pause_after_restart(false);
        queue.put_back(message(1));
        queue.run_if_nothing_waits();
        assert_eq!(queue.paused(), Some(PauseReason::ServerRestarted));
        queue.take(MessageId::from_u128(1));
        queue.run_if_nothing_waits();
        assert!(!queue.is_paused());
    }

    #[test]
    fn clients_are_told_only_of_what_they_see_and_only_once() {
        let mut queue = of([1]);
        let long = "a".repeat(SHOWN_QUEUED_TEXT_BYTES + 1);
        let first = MessageId::from_u128(1);
        queue.get_mut(first).unwrap().parts = vec![MessagePart::Text(long)];
        let shown = queue.changes().unwrap();
        assert!(shown.messages[0].cut);
        assert_eq!(shown.paused, None);
        assert_eq!(queue.changes(), None);
        queue.pause(PauseReason::TurnFailed);
        assert_eq!(
            queue.changes().unwrap().paused,
            Some(PauseReason::TurnFailed)
        );
        queue.take(first);
        assert_eq!(queue.changes(), Some(ChatQueue::default()));
        queue.show_again();
        assert!(queue.changes().is_some());
    }
}
