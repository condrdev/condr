//! A message in the place of one that was sent, and a conversation that branches off
//! (ADR 0115). An agent CLI goes to a place in a conversation as it starts, so what runs is
//! ended and another process started there; only when that one can take the message does the
//! Chat let go of what came after, and until then nothing is lost.

use super::super::stored::{MessageState, Replaces};
use super::{Chat, Cut, Process};
use condr_core::chat::{
    ChatAbilities, Editing, EntryContent, EntryId, MessageId, MessagePart, PauseReason, Sender,
    Turn, TurnId, TurnOutcome, Until, editing, last_compaction,
};
use condr_core::protocol::{Failure, kind};
use condr_core::{ChatContent, ForkPoint};

impl Chat {
    /// Whatever its CLI says, which a Chat nobody opened since the Server started has not heard.
    pub(super) fn abilities(&self) -> ChatAbilities {
        let chat = self.agent.chat();
        chat.map(ChatAbilities::of).unwrap_or_default()
    }

    /// The conversation its CLI has what was said in.
    pub(in super::super) fn recorded_in(&self) -> Option<&str> {
        let fork_of = self.fork_of.as_ref().map(|fork| fork.session_id.as_str());
        self.session.as_deref().or(fork_of)
    }

    // A message in the place of another.

    /// [`Chat::send`] in the place of the message `entry`, which has to be loaded. What the
    /// Agent left running ends with its process, which `end_others` agrees to.
    pub(in super::super) fn send_instead(
        &mut self,
        id: MessageId,
        parts: Vec<MessagePart>,
        entry: &EntryId,
        end_others: bool,
        sender: Sender,
    ) -> Result<(), Failure> {
        if self.knows(id) {
            return Ok(());
        }
        let replaces = self.replaced(entry)?;
        if !end_others && let Some(failure) = self.others_run() {
            return Err(failure);
        }
        self.accept(id, parts, false, Some(replaces), sender)
    }

    fn replaced(&self, entry: &EntryId) -> Result<Replaces, Failure> {
        let refuse = |why: &str| Err(Failure::new(kind::CANNOT_EDIT, why));
        let conversation = &self.talk.conversation;
        let Some(message) = conversation.entry(entry) else {
            let why = "the conversation has no such message";
            return Err(Failure::new(kind::MESSAGE_NOT_FOUND, why));
        };
        let abilities = self.abilities();
        match editing(message, abilities, last_compaction(conversation.entries())) {
            Editing::Possible => {}
            Editing::Compacted => {
                return refuse("the conversation was compacted since; fork it instead");
            }
            Editing::No if !abilities.edit => {
                return refuse("this Agent cannot go back in its conversation");
            }
            Editing::No => return refuse("it began no Turn of its own, or was a command"),
        }
        if self.queue.iter().any(|queued| queued.replaces.is_some()) {
            let why = "another message is about to take the place of one";
            return Err(Failure::new(kind::AGENT_BUSY, why));
        }
        let next = message.turn.clone().expect("it began one");
        let before = conversation.turns().take_while(|turn| turn.id != next);
        let last = before.last().map(|turn| turn.id.clone());
        if last.is_none() && conversation.dropped() {
            return refuse("what came before it is too far back to be here");
        }
        Ok(Replaces {
            entry: entry.clone(),
            until: last.map(|last| Until {
                last,
                next: Some(next),
            }),
        })
    }

    /// Brings the Agent to where the message `id`, the next to go, takes another's place. Says
    /// whether it may go like any other.
    pub(super) fn goes_back(&mut self, id: MessageId) -> bool {
        if self.at_place_of == Some(id) {
            return true;
        }
        // While what it would leave is still there.
        if !self.has_images(id) {
            return false;
        }
        if !self.loaded {
            self.wake();
            return false;
        }
        let message = self.queue.get_mut(id).expect("it is due");
        let replaces = message.replaces.as_ref().expect("it takes a place");
        if !still_there(&self.talk, replaces) {
            // The Agent went back, and then its process ended.
            message.replaces = None;
            self.queue.show_again();
            return true;
        }
        self.abandon();
        self.end();
        // One still starting goes on with all of it.
        if matches!(self.process, Process::Starting) {
            self.process = Process::None;
        }
        self.wake();
        false
    }

    /// What is under way goes with the rest, so nothing asks whether it arrived.
    fn abandon(&mut self) {
        let sent = std::mem::take(&mut self.sent).into_iter();
        let caught = std::mem::take(&mut self.caught).into_iter();
        let given = sent.map(|sent| (sent.message, sent.turn));
        let given = given.chain(caught.map(|caught| (caught.message, caught.turn)));
        self.looking = false;
        self.cut_off(TurnOutcome::Interrupted, None, PauseReason::Interrupted);
        for (message, turn) in given {
            if turn.is_none() && self.never_told(message.id, TurnOutcome::Interrupted, None) {
                // Should the rest stay after all, nobody knows of this one.
                self.keep(&message, MessageState::Unconfirmed);
                self.unconfirmed.push(message);
            } else {
                self.delivered(message);
            }
        }
        self.show_unconfirmed();
    }

    /// The next message to go and what stays before it, when a process that starts now can
    /// start there.
    pub(super) fn next_place(&mut self) -> Option<(MessageId, Option<Until>)> {
        let next = self.queue.next(false).filter(|next| next.is_read())?;
        let replaces = next.replaces.as_ref()?;
        let there = self.loaded && still_there(&self.talk, replaces);
        there.then(|| (next.id, replaces.until.clone()))
    }

    /// Its process, which was to go on from a place, has gone, and may have let go of what
    /// came after: that is for its record to say.
    pub(super) fn leave_place(&mut self) {
        if self.at_place_of.take().is_some() {
            self.loaded = self.recorded_in().is_none();
        }
    }

    /// A message that took another's place never arrived, so that is all still there, unless
    /// the Agent has let go of it: the conversation is read again.
    pub(super) fn read_again(&mut self) {
        // Why it did not, which no record has.
        let last = self.talk.conversation.turns().next_back();
        if let Some(refused) = last.filter(|turn| turn.outcome == TurnOutcome::Failed) {
            self.cut = Some(Cut {
                turn: refused.id.clone(),
                message: refused.message,
                said: None,
                outcome: refused.outcome,
                detail: refused.detail.clone(),
                restart: false,
            });
        }
        self.end();
        self.loaded = self.recorded_in().is_none();
        self.again = true;
    }

    /// The Agent is where `replaces` says: what came after leaves the Chat.
    pub(super) fn go_back(&mut self, replaces: &Replaces) {
        self.at_place_of = None;
        self.conversations.0 += 1;
        let epoch = self.next_epoch();
        let next = replaces
            .until
            .as_ref()
            .and_then(|until| until.next.as_ref());
        let gone = self.talk.forget(next, epoch);
        if replaces.until.is_none() {
            // A new conversation, as after `/clear`.
            self.fork_of = None;
            self.title = None;
        }
        for entry in gone {
            if self.actors.answers.remove(&entry.id).is_some() {
                self.keep_answer(entry.id, None);
            }
        }
        let conversation = &self.talk.conversation;
        self.unanswered
            .retain(|(request, _)| conversation.entry(request).is_some());
        let unconfirmed = std::mem::take(&mut self.unconfirmed);
        for message in unconfirmed {
            let entry = super::message_entry(message.id);
            if self.talk.conversation.entry(&entry).is_some() {
                self.unconfirmed.push(message);
            } else {
                self.delivered(message);
            }
        }
        self.drop_staged();
        self.tell_answers();
    }

    // Another conversation.

    /// What a Chat holds whose conversation begins as this one, up to `turn`, or the last that
    /// is over; this one has to be loaded.
    pub(in super::super) fn forked(&self, turn: Option<&TurnId>) -> Result<ChatContent, Failure> {
        let refuse = |kind, why: &str| Err(Failure::new(kind, why));
        if !self.abilities().fork {
            let why = "no other conversation can branch off from one of this Agent's";
            return refuse(kind::CANNOT_FORK, why);
        }
        let turns: Vec<&Turn> = self.talk.conversation.turns().collect();
        let over = |turn: &&Turn| turn.outcome != TurnOutcome::Running;
        let at = match turn {
            Some(turn) => turns.iter().position(|it| it.id == *turn),
            None => turns.iter().rposition(over),
        };
        let (Some(at), Some(from)) = (at, self.recorded_in()) else {
            let why = turn.map_or("nothing was said in the Chat yet", |_| "no such Turn");
            return refuse(kind::NO_CONVERSATION, why);
        };
        if !over(&turns[at]) {
            return refuse(kind::AGENT_BUSY, "that Turn is not over yet");
        }
        let fork_of = self.fork_of.as_ref();
        let next = match turns.get(at + 1) {
            Some(next) => Some(next.id.clone()),
            None => fork_of.and_then(|fork| fork.until.next.clone()),
        };
        Ok(ChatContent {
            session_id: None,
            fork_of: Some(ForkPoint {
                session_id: from.to_owned(),
                until: Until {
                    last: turns[at].id.clone(),
                    next,
                },
            }),
            ..self.content()
        })
    }
}

/// Whether the message has not gone yet: it is in the conversation, or older than what of that
/// is here.
fn still_there(talk: &super::Talk, replaces: &Replaces) -> bool {
    let conversation = &talk.conversation;
    let entry = conversation.entry(&replaces.entry);
    entry.is_some_and(|entry| matches!(entry.content, EntryContent::User(_)))
        || conversation.dropped()
}

/// What a fork is called: as the conversation it branches off from, by the next number that
/// `taken` has not.
pub(in super::super) fn fork_title(title: &str, taken: impl Fn(&str) -> bool) -> String {
    let number = title.rsplit_once(" (").and_then(|(name, number)| {
        let digits = number.strip_suffix(')')?;
        let is_number = !digits.is_empty() && digits.bytes().all(|digit| digit.is_ascii_digit());
        is_number.then_some(name)
    });
    // Within what a title may be long.
    let name = condr_core::chat::cut_text(number.unwrap_or(title), 180);
    let mut titles = (2..).map(|number| format!("{name} ({number})"));
    titles.find(|title| !taken(title)).expect("numbers go on")
}
