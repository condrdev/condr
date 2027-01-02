//! What a Chat's Agent said and did, built from an adapter's events alike whether they come
//! from the CLI's record or from its process (ADR 0115).

use super::adapter::{Event, ImageSource, Settings};
use super::conversation::Conversation;
use condr_core::chat::{
    ContextUse, Entry, EntryContent, EntryId, EntryStatus, MAX_CHAT_BYTES, MAX_CHAT_IMAGE_BYTES,
    MessageId, MessagePart, RequestContent, RequestState, RunningStep, Sender, TodoItem,
    ToolCategory, Turn, TurnId, TurnOutcome, Until, plain_text,
};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

/// A longer one is no suggestion to look over and send.
const MAX_SUGGESTION_BYTES: usize = 4096;

/// Who sent each message and answered each Request, which no CLI records.
#[derive(Clone, Debug, Default)]
pub(super) struct Actors {
    pub(super) senders: HashMap<MessageId, Sender>,
    pub(super) answers: HashMap<EntryId, Sender>,
}

pub(super) struct Talk {
    pub(super) conversation: Conversation,
    pub(super) session: Option<String>,
    pub(super) title: Option<String>,
    /// The Turn under way.
    pub(super) turn: Option<TurnId>,
    /// The Requests that wait, oldest first.
    pub(super) requests: Vec<EntryId>,
    pub(super) subagents: Vec<RunningStep>,
    pub(super) todo: Vec<TodoItem>,
    pub(super) context: Option<ContextUse>,
    /// The message the CLI expects next; empty is none.
    pub(super) suggestion: Vec<MessagePart>,
    /// What the CLI said it uses.
    pub(super) reported: Settings,
    /// Those of [`Event::Image`], the newest of them, by their ids.
    images: VecDeque<(String, Arc<ToldImage>)>,
}

pub(super) struct ToldImage {
    pub(super) mime: String,
    pub(super) source: ImageSource,
}

impl ToldImage {
    /// What it takes here: a file's stay where they are.
    fn size(&self) -> usize {
        match &self.source {
            ImageSource::Base64(data) => data.len(),
            ImageSource::File(path) => path.len(),
        }
    }
}

impl Talk {
    pub(super) fn new(epoch: u64) -> Self {
        Self {
            conversation: Conversation::new(epoch),
            session: None,
            title: None,
            turn: None,
            requests: Vec::new(),
            subagents: Vec::new(),
            todo: Vec::new(),
            context: None,
            suggestion: Vec::new(),
            reported: Settings::default(),
            images: VecDeque::new(),
        }
    }

    /// `now` stands in for a time the event does not say; what is past has none.
    pub(super) fn apply(&mut self, event: Event, actors: &Actors, now: Option<u64>) {
        match event {
            Event::Session(id) => self.session = Some(id),
            Event::Title(title) => self.title = Some(title),
            Event::Offer(offer) => {
                self.conversation.set_offer(offer);
            }
            Event::Settings(settings) => merge(&mut self.reported, settings),
            Event::Context(context) => self.context = Some(context),
            Event::Todo(todo) => self.todo = todo,
            Event::Suggestion(message) => {
                let text = plain_text(&message);
                let fits = !text.trim().is_empty() && text.len() <= MAX_SUGGESTION_BYTES;
                self.suggestion = if fits { message } else { Vec::new() };
            }
            Event::TurnStarted { id, message, at } => {
                self.begin_turn(id, message, actors, at.or(now));
            }
            Event::TurnEnded {
                id,
                outcome,
                detail,
                at,
                goes_on,
            } => self.end_turn(&id, outcome, detail, at.or(now), &goes_on),
            Event::Put(entry) => self.put(*entry, actors),
            Event::Append { id, text } => self.conversation.append(&id, &text),
            Event::Image { id, mime, source } => self.keep_image(id, ToldImage { mime, source }),
            // The Chat's own, not the conversation's.
            Event::SentFor { .. }
            | Event::Ready
            | Event::Loaded
            | Event::Problem(_)
            | Event::Undelivered(_)
            | Event::Unread(_)
            | Event::Background(_)
            | Event::NotStopped { .. } => {}
        }
    }

    /// Keeps as many bytes of images as of Entries, the oldest going first.
    fn keep_image(&mut self, id: String, image: ToldImage) {
        self.images.retain(|(kept, _)| *kept != id);
        if image.size() / 4 * 3 > MAX_CHAT_IMAGE_BYTES {
            return;
        }
        self.images.push_back((id, Arc::new(image)));
        let size = |(_, image): &(String, Arc<ToldImage>)| image.size();
        let mut bytes: usize = self.images.iter().map(size).sum();
        while bytes > MAX_CHAT_BYTES
            && let Some(oldest) = self.images.pop_front()
        {
            bytes -= size(&oldest);
        }
    }

    pub(super) fn image(&self, id: &str) -> Option<Arc<ToldImage>> {
        let mut images = self.images.iter();
        images.find_map(|(kept, image)| (kept == id).then(|| Arc::clone(image)))
    }

    fn begin_turn(
        &mut self,
        id: TurnId,
        message: Option<MessageId>,
        actors: &Actors,
        at: Option<u64>,
    ) {
        if self.turn.as_ref() == Some(&id) {
            return;
        }
        // One whose end was never told.
        if let Some(open) = self.turn.clone() {
            self.end_turn(&open, TurnOutcome::Unknown, None, at, &[]);
        }
        self.conversation.put_turn(Turn {
            id: id.clone(),
            message,
            sender: message.and_then(|message| actors.senders.get(&message).cloned()),
            started_at: at,
            ended_at: None,
            outcome: TurnOutcome::Running,
            detail: None,
            cut_by_restart: false,
        });
        if let Some(message) = message {
            self.conversation.edit(&message_entry(message), |entry| {
                entry.turn.get_or_insert_with(|| id.clone());
            });
        }
        self.turn = Some(id);
    }

    pub(super) fn end_turn(
        &mut self,
        id: &TurnId,
        outcome: TurnOutcome,
        detail: Option<String>,
        at: Option<u64>,
        goes_on: &[EntryId],
    ) {
        self.conversation.end_turn(id, outcome, detail, at, goes_on);
        if self.turn.as_ref() == Some(id) {
            self.turn = None;
        }
        self.forget_closed();
    }

    /// Nothing `which` picks of the Requests that wait does any longer.
    pub(super) fn withdraw(
        &mut self,
        which: impl Fn(&EntryId, &RequestContent) -> bool,
        at: Option<u64>,
    ) {
        for id in &self.requests {
            let request = self.conversation.entry(id).and_then(Entry::request);
            if !request.is_some_and(|request| which(id, request)) {
                continue;
            }
            self.conversation.edit(id, |entry| {
                if let EntryContent::Request(request) = &mut entry.content {
                    request.state = RequestState::Withdrawn;
                }
                if entry.status == EntryStatus::Running {
                    entry.status = EntryStatus::Interrupted;
                    entry.ended_at = at;
                }
            });
        }
        self.forget_closed();
    }

    /// The Request has its answer, as `state` says.
    pub(super) fn answered(&mut self, request: &EntryId, state: RequestState, at: Option<u64>) {
        self.conversation.edit(request, |entry| {
            if let EntryContent::Request(request) = &mut entry.content {
                request.state = state;
            }
            entry.status = EntryStatus::Completed;
            entry.ended_at = at;
        });
        self.forget_closed();
    }

    /// Nothing is under way any longer, in a Turn or after it.
    pub(super) fn close_all(&mut self, status: EntryStatus, at: Option<u64>) {
        self.conversation.close(|_| true, status, at);
        self.forget_closed();
    }

    /// Lets go of the Requests that no longer wait and the subagents that no longer run.
    fn forget_closed(&mut self) {
        let conversation = &self.conversation;
        self.requests.retain(|id| {
            let request = conversation.entry(id).and_then(Entry::request);
            request.is_some_and(|request| request.is_waiting())
        });
        self.subagents.retain(|subagent| {
            conversation
                .entry(&subagent.entry)
                .is_some_and(|entry| entry.status == EntryStatus::Running)
        });
    }

    fn put(&mut self, mut entry: Entry, actors: &Actors) {
        let held = self.conversation.entry(&entry.id);
        let mut waiting = None;
        let mut subagent = None;
        match &mut entry.content {
            EntryContent::User(message) => {
                // The Chat put it when it sent it, and knows more of it than an echo does.
                if held.is_some() {
                    return;
                }
                if message.sender.is_none() {
                    message.sender = message.id.and_then(|id| actors.senders.get(&id).cloned());
                }
            }
            EntryContent::Request(request) => {
                let answered = |entry: &Entry| {
                    let request = entry.request();
                    request.is_some_and(|r| matches!(r.state, RequestState::Answered { .. }))
                };
                // The Chat closed it itself.
                if held.is_some_and(answered) {
                    return;
                }
                if let RequestState::Answered { by, .. } = &mut request.state
                    && by.is_none()
                {
                    *by = actors.answers.get(&entry.id).cloned();
                }
                waiting = Some(request.is_waiting());
            }
            EntryContent::Tool(tool) if tool.category == ToolCategory::Subagent => {
                subagent = Some(tool.title.clone());
            }
            _ => {}
        }
        let id = entry.id.clone();
        if waiting == Some(true) && !self.requests.contains(&id) {
            self.requests.push(id.clone());
        }
        if let Some(title) = subagent
            && entry.status == EntryStatus::Running
        {
            match self
                .subagents
                .iter_mut()
                .find(|running| running.entry == id)
            {
                Some(running) => running.title = title,
                None => self.subagents.push(RunningStep::new(id, title)),
            }
        }
        self.conversation.put(entry);
        self.forget_closed();
    }

    /// Lets go of the Turn `from` and all that came after it, or of everything, as if it had
    /// never been, and gives what went.
    pub(super) fn forget(&mut self, from: Option<&TurnId>, epoch: u64) -> Vec<Entry> {
        let gone = self.conversation.forget(from, epoch);
        self.turn = None;
        self.todo = (self.conversation.entries().rev())
            .find_map(|entry| match &entry.content {
                EntryContent::Todo(items) => Some(items.clone()),
                _ => None,
            })
            .unwrap_or_default();
        self.forget_closed();
        gone
    }

    /// Makes what was read of a conversation the beginning of another.
    pub(super) fn branch_off(&mut self, until: Option<&Until>, epoch: u64) {
        let turns: Vec<TurnId> = self.conversation.turns().map(|t| t.id.clone()).collect();
        let turns: Vec<&TurnId> = turns.iter().collect();
        if let Some(Some(next)) = until.and_then(|until| until.after(&turns)) {
            self.forget(Some(next), epoch);
        }
        // It has one of its own.
        self.title = None;
    }

    /// The last thing the Agent said in the Turn.
    pub(super) fn answer(&self, turn: &TurnId) -> Option<String> {
        self.conversation
            .entries()
            .rev()
            .filter(|entry| entry.turn.as_ref() == Some(turn) && entry.parent.is_none())
            .find_map(|entry| match &entry.content {
                EntryContent::Answer { text } => Some(text.clone()),
                _ => None,
            })
    }
}

/// Takes what `newer` says and keeps the rest.
pub(super) fn merge(settings: &mut Settings, newer: Settings) {
    for (old, new) in [
        (&mut settings.mode, newer.mode),
        (&mut settings.model, newer.model),
        (&mut settings.effort, newer.effort),
        (&mut settings.speed, newer.speed),
    ] {
        if new.is_some() {
            *old = new;
        }
    }
    settings.ultracode = newer.ultracode.or(settings.ultracode);
}

/// The Entry of a message the Chat sent.
pub(super) fn message_entry(id: MessageId) -> EntryId {
    EntryId::new(id.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use condr_core::chat::{RequestKind, RequestOutcome};

    #[test]
    fn a_request_leaves_the_list_as_it_is_withdrawn_answered_or_closed() {
        let mut talk = Talk::new(1);
        for (id, blocking) in [("passed", false), ("allowed", true), ("cut", true)] {
            let entry = Entry {
                id: EntryId::new(id.to_owned()),
                order: 0,
                turn: None,
                parent: None,
                at: None,
                ended_at: None,
                status: EntryStatus::Running,
                summary: String::new(),
                cut: None,
                content: EntryContent::Request(RequestContent {
                    kind: RequestKind::PlanReview {
                        plan: "Do it".to_owned(),
                    },
                    options: Vec::new(),
                    blocking,
                    state: RequestState::Waiting,
                }),
            };
            talk.apply(Event::Put(Box::new(entry)), &Actors::default(), None);
        }
        let waiting = |talk: &Talk| {
            let ids = talk.requests.iter().map(ToString::to_string);
            ids.collect::<Vec<_>>()
        };
        assert_eq!(waiting(&talk), ["passed", "allowed", "cut"]);

        talk.withdraw(|_, request| !request.blocking, Some(1));
        assert_eq!(waiting(&talk), ["allowed", "cut"]);
        let answered = RequestState::Answered {
            outcome: RequestOutcome::Allowed,
            by: None,
            text: String::new(),
        };
        talk.answered(&EntryId::new("allowed".to_owned()), answered, Some(2));
        assert_eq!(waiting(&talk), ["cut"]);
        talk.close_all(EntryStatus::Interrupted, Some(3));
        assert!(waiting(&talk).is_empty());
    }

    #[test]
    fn the_newest_images_are_kept_and_none_that_is_too_large() {
        let mut talk = Talk::new(1);
        // Three of these fit.
        let third = MAX_CHAT_BYTES / 3;
        let huge = MAX_CHAT_IMAGE_BYTES / 3 * 4 + 8;
        let told = [("huge", huge), ("a", third), ("b", third), ("a", third)];
        for (id, length) in told.into_iter().chain([("c", third), ("d", third)]) {
            let event = Event::Image {
                id: id.to_owned(),
                mime: "image/png".to_owned(),
                source: ImageSource::Base64("A".repeat(length)),
            };
            talk.apply(event, &Actors::default(), None);
        }
        let kept = |id: &&str| talk.image(id).is_some();
        let kept: Vec<_> = ["huge", "a", "b", "c", "d"]
            .into_iter()
            .filter(kept)
            .collect();
        assert_eq!(kept, ["a", "c", "d"]);
    }
}
