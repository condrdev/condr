//! Who listens to a Chat (ADR 0115): the watches of those that show it, and the Calls that
//! wait for a message's Turn or for the conversation to be read.

use super::super::paced_watch::PacedWatch;
use super::super::*;
use super::Chat;
use super::conversation::{Cursor, UPDATE_BYTES, weight};
use condr_core::chat::{ChatUpdate, Entry, EntryContent, EntryId, MessageId, Turn};
use condr_core::protocol::{
    ChatRead, ChatStepRef, ChatTurns, ChatWait, ChatWaited, ChatWatch, Failure, MAX_AGENT_WAIT_MS,
    Respond, Watch, kind,
};
use std::collections::HashMap;

/// How long a conversation may take to be read for one who asks what is in it.
pub(super) const READ_WAIT: Duration = Duration::from_secs(60);

#[derive(Default)]
pub(super) struct Watches {
    /// Each connection's, one or more for each Chat it shows.
    open: HashMap<u64, Vec<(PaneId, PacedWatch<ChatUpdate>)>>,
    asks: Vec<Ask>,
}

struct Ask {
    client: u64,
    pane: PaneId,
    deadline: Instant,
    what: What,
}

enum What {
    Message(MessageId, Respond<ChatWaited>),
    Turns(u32, Respond<ChatTurns>),
    /// The end of this subagent or background task.
    Stop(EntryId, Respond<()>),
}

impl What {
    fn fail(self, failure: Failure) {
        match self {
            Self::Message(_, respond) => respond.fail(failure),
            Self::Turns(_, respond) => respond.fail(failure),
            Self::Stop(_, respond) => respond.fail(failure),
        };
    }
}

impl Watches {
    /// Whether anyone needs the Chat's conversation in memory.
    pub(super) fn wants(&self, pane: PaneId) -> bool {
        self.shows(pane) || self.asks.iter().any(|ask| ask.pane == pane)
    }

    /// Whether some Client has the Chat on screen.
    pub(super) fn shows(&self, pane: PaneId) -> bool {
        self.open.values().flatten().any(|(of, _)| *of == pane)
    }

    fn take(&mut self, client: u64, id: u64) -> Option<PacedWatch<ChatUpdate>> {
        let watches = self.open.get_mut(&client)?;
        let index = watches.iter().position(|(_, w)| w.id() == Some(id))?;
        Some(watches.swap_remove(index).1)
    }

    pub(super) fn pane_closed(&mut self, pane: PaneId, closed: &dyn Fn() -> Failure) {
        for watches in self.open.values_mut() {
            for (_, watch) in watches.extract_if(.., |(of, _)| *of == pane) {
                watch.into_watch().fail(closed());
            }
        }
        for ask in self.asks.extract_if(.., |ask| ask.pane == pane) {
            ask.what.fail(closed());
        }
    }

    pub(super) fn stop(&mut self, stopping: &dyn Fn() -> Failure) {
        for ask in self.asks.drain(..) {
            ask.what.fail(stopping());
        }
    }
}

impl RuntimeState {
    /// `WatchChat`: opening a Chat starts it, since what its Agent offers comes with the
    /// handshake.
    pub(super) fn watch_chat(
        &mut self,
        state: &Arc<Mutex<RuntimeState>>,
        client: u64,
        request: ChatWatch,
        watch: Watch<ChatUpdate>,
    ) -> bool {
        let pane = request.pane;
        if let Err(failure) = self.chat_in(pane) {
            return watch.fail(failure);
        }
        self.with_chat(pane, Chat::wake);
        let mut cursor = Cursor::new(request.position);
        let watch = PacedWatch::new(state, watch, move |state| {
            // One that closed has ended its watches already.
            let Some(chat) = state.chats.chat(pane) else {
                return (ChatUpdate::default(), false);
            };
            let update = chat.talk.conversation.update(&mut cursor);
            let more = !update.caught_up;
            (update, more)
        });
        let closes = watch.changed(self);
        let watches = self.chats.watches.open.entry(client).or_default();
        watches.push((pane, watch));
        closes
    }

    /// Tells a Chat's Clients what changed, if anything did.
    pub(super) fn notify_chat_watches(&mut self, pane: PaneId) {
        let Some(slot) = self.chats.slots.get_mut(&pane) else {
            return;
        };
        let conversation = &slot.chat.talk.conversation;
        if conversation.seen_by(&slot.told) {
            return;
        }
        slot.told = Cursor::new(Some(conversation.position()));
        for watches in self.chats.watches.open.values() {
            for (_, watch) in watches.iter().filter(|(of, _)| *of == pane) {
                let _ = watch.changed(self);
            }
        }
        // One whose update no frame holds has ended.
        for watches in self.chats.watches.open.values_mut() {
            watches.retain(|(_, watch)| watch.is_open());
        }
    }

    /// The watch a `Cancel` names, taken to be ended.
    pub(in crate::server) fn take_chat_watch(
        &mut self,
        client: u64,
        id: u64,
    ) -> Option<Watch<ChatUpdate>> {
        self.chats
            .watches
            .take(client, id)
            .map(PacedWatch::into_watch)
    }

    pub(in crate::server) fn chat_connection_closed(&mut self, client: u64) {
        self.forget_handovers_of(client);
        let watches = self.chats.watches.open.remove(&client);
        for (_, watch) in watches.into_iter().flatten() {
            watch.into_watch().forget();
        }
        let gone = |ask: &mut Ask| ask.client == client;
        for ask in self.chats.watches.asks.extract_if(.., gone) {
            ask.what
                .fail(Failure::new(kind::UNAVAILABLE, "the connection closed"));
        }
    }

    pub(super) fn wait_for_chat_message(
        &mut self,
        client: u64,
        request: ChatWait,
        respond: Respond<ChatWaited>,
    ) -> bool {
        let ChatWait {
            pane,
            id,
            timeout_ms,
            caller,
        } = request;
        let refused = match self.chat_in(pane) {
            Err(failure) => Some(failure),
            Ok(_) if caller == Some(pane) => Some(Failure::new(
                kind::WAITS_FOR_ITSELF,
                "an Agent cannot wait for its own Turn; the message is sent all the same",
            )),
            Ok(_) if timeout_ms > MAX_AGENT_WAIT_MS => Some(Failure::new(
                kind::INVALID_AGENT_TIMEOUT,
                format!("a wait is at most {MAX_AGENT_WAIT_MS} ms"),
            )),
            Ok(_) => None,
        };
        if let Some(failure) = refused {
            return respond.fail(failure);
        }
        self.ask(Ask {
            client,
            pane,
            deadline: Instant::now() + Duration::from_millis(timeout_ms),
            what: What::Message(id, respond),
        });
        false
    }

    pub(super) fn read_chat_turns(
        &mut self,
        client: u64,
        request: ChatRead,
        respond: Respond<ChatTurns>,
    ) -> bool {
        if let Err(failure) = self.chat_in(request.pane) {
            return respond.fail(failure);
        }
        self.ask(Ask {
            client,
            pane: request.pane,
            deadline: Instant::now() + READ_WAIT,
            what: What::Turns(request.turns.max(1), respond),
        });
        false
    }

    /// `StopChatStep`, which answers once that is over or its CLI refused.
    pub(super) fn stop_chat_step(
        &mut self,
        client: u64,
        request: ChatStepRef,
        respond: Respond<()>,
    ) -> bool {
        let ChatStepRef { pane, entry, by } = request;
        let sender = self.chat_sender(by);
        self.person_acts_on(pane, &sender);
        if let Err(failure) = self.in_chat(pane, |chat| chat.stop_step(&entry, sender)) {
            return respond.fail(failure);
        }
        self.ask(Ask {
            client,
            pane,
            deadline: Instant::now() + READ_WAIT,
            what: What::Stop(entry, respond),
        });
        false
    }

    fn ask(&mut self, ask: Ask) {
        let pane = ask.pane;
        self.chats.watches.asks.push(ask);
        // One nobody looked at lately has let its conversation go.
        self.with_chat(pane, Chat::load);
        self.answer_chat_asks(pane);
    }

    /// Answers whoever waits for something the Chat can say now.
    pub(super) fn answer_chat_asks(&mut self, pane: PaneId) {
        let Some(slot) = self.chats.slots.get(&pane) else {
            return;
        };
        let chat = &slot.chat;
        let asks = &mut self.chats.watches.asks;
        let mut index = 0;
        while index < asks.len() {
            let ask = &asks[index];
            let ready = ask.pane == pane
                && match &ask.what {
                    What::Message(id, _) => chat.waited(*id).is_some(),
                    What::Stop(step, _) => chat.stopped(step).is_some(),
                    What::Turns(..) => {
                        chat.is_loaded() || chat.problem().is_some() && !chat.has_process()
                    }
                };
            if !ready {
                index += 1;
                continue;
            }
            match asks.remove(index).what {
                What::Message(id, respond) => {
                    respond.answer(chat.waited(id).expect("it just said so"));
                }
                What::Stop(step, respond) => {
                    respond.answer(chat.stopped(&step).expect("it just said so"));
                }
                What::Turns(count, respond) if chat.is_loaded() => {
                    respond.ok(turns(chat, count as usize));
                }
                What::Turns(_, respond) => {
                    let why = chat.problem().map_or("", |problem| &problem.message);
                    respond.fail(Failure::new(
                        kind::UNAVAILABLE,
                        format!("the conversation cannot be read: {why}"),
                    ));
                }
            }
        }
    }

    pub(super) fn expire_chat_asks(&mut self, now: Instant) {
        let late = |ask: &mut Ask| now >= ask.deadline;
        let expired: Vec<Ask> = self.chats.watches.asks.extract_if(.., late).collect();
        for ask in expired {
            match ask.what {
                What::Message(id, respond) => {
                    let chat = self.chats.chat(ask.pane);
                    let queued = chat.is_some_and(|chat| chat.is_queued(id));
                    respond.ok(ChatWaited::TimedOut { queued });
                }
                // The Chat itself gives up first.
                What::Stop(_, respond) => _ = respond.fail(Failure::internal()),
                What::Turns(_, respond) => {
                    respond.fail(Failure::new(
                        kind::UNAVAILABLE,
                        "the conversation is still being read",
                    ));
                }
            }
        }
    }
}

/// The last `count` Turns with their Entries, as much of them as one answer holds.
fn turns(chat: &Chat, count: usize) -> ChatTurns {
    let conversation = &chat.talk.conversation;
    let mut room = UPDATE_BYTES;
    let mut cut = false;
    let mut turns: Vec<(Turn, Vec<Entry>)> = Vec::new();
    let mut entries: HashMap<_, Vec<&Entry>> = HashMap::new();
    // A line about the Chat itself is told with the Turn before it, or the first.
    let mut before = conversation.turns().next().map(|turn| &turn.id);
    for entry in conversation.entries() {
        let turn = match &entry.content {
            EntryContent::Marker(_) => entry.turn.as_ref().or(before),
            _ => entry.turn.as_ref(),
        };
        if let Some(turn) = turn {
            before = Some(turn);
            entries.entry(turn).or_default().push(entry);
        }
    }
    for turn in conversation.turns().rev().take(count) {
        let mut kept = Vec::new();
        for entry in entries
            .remove(&turn.id)
            .unwrap_or_default()
            .into_iter()
            .rev()
        {
            match room.checked_sub(weight(entry)) {
                Some(left) => room = left,
                None => {
                    cut = true;
                    break;
                }
            }
            kept.push(entry.clone());
        }
        kept.reverse();
        turns.push((turn.clone(), kept));
        if cut {
            break;
        }
    }
    turns.reverse();
    ChatTurns { turns, cut }
}
