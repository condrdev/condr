//! Chats (ADR 0115): the conversation a Pane presents to one Agent, which the Server drives
//! through the agent CLI's own structured protocol. Every Chat's state is under the Server's
//! one lock and changes only through [`RuntimeState::with_chat`], which then does all that
//! follows from it; what blocks, starting and ending processes, the CLI's files and images,
//! runs off the lock and comes back through the same door.

mod acp;
pub(super) mod adapter;
mod calls;
mod chat;
mod claude;
mod codex;
pub(super) mod conversation;
mod conversations;
mod entries;
#[cfg(test)]
// Its processes are shell scripts, so the tests with one run on Unix.
#[cfg_attr(not(unix), allow(dead_code))]
pub(super) mod fake;
mod files;
mod forms;
mod handover;
pub(super) mod images;
mod json_file;
#[cfg(test)]
mod kept;
mod member;
mod offer;
mod one_off;
mod open;
mod process;
mod requests;
mod start;
pub(crate) mod stored;
mod talk;
mod watch;

use super::*;
use adapter::Adapter;
pub(super) use adapter::Protocol;
pub(super) use calls::serve;
use chat::{Chat, Effect, Keep, Now};
use condr_core::chat::{ChatProblem, ChatProblemKind, MessageId, MessagePart, Sender, SenderKind};
use condr_core::protocol::{AgentChat, Caller, ChatSend, ChatSent, Failure, Respond, kind};
use condr_core::{AgentKind, ChatContent, PaneContent, ProcessIdentity};
use conversation::Cursor;
pub(super) use open::{instead_of_shell, resume_in_shell};
pub(super) use process::ChatProcess;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Weak;
use stored::{ChatRow, MessageState, StoredChat};

/// What a machine that slept adds to the time its Chats' limits count: the Server looks at
/// them many times within it.
const LONGEST_STEP: Duration = Duration::from_secs(1);
/// How often the limits are looked at; none is shorter than seconds.
const LIMITS_INTERVAL: Duration = Duration::from_secs(1);
const SWEEP_INTERVAL: Duration = Duration::from_secs(60 * 60);

pub(super) struct Chats {
    slots: HashMap<PaneId, Slot>,
    /// Where threads find the Server again; `None` before it is bound, and in unit tests.
    server: Option<(Weak<Mutex<RuntimeState>>, Arc<ServerLifecycle>)>,
    /// Processes that may still run, those of closed Chats too, for the Server's stop.
    processes: Vec<Weak<ChatProcess>>,
    /// Those an earlier Server left of Chats that are gone.
    left_behind: Vec<Arc<ChatProcess>>,
    watches: watch::Watches,
    handovers: HashMap<PaneId, handover::UnderWay>,
    /// The Chats whose conversations are in terminals now, in the same Panes.
    parked: HashMap<PaneId, handover::Parked>,
    /// How long the machine was awake since the Server started.
    awake: Duration,
    ticked: Option<Instant>,
    limits_checked: Duration,
    swept: Option<Duration>,
    images: PathBuf,
    /// The group chat each Member's Chat is in, which has the images of what it is given.
    groups: HashMap<PaneId, PaneId>,
    /// What CLIs offered that were asked without a Chat, and when by [`Self::awake`].
    offers: HashMap<AgentKind, (Duration, condr_core::chat::ChatOffer)>,
    files: files::Listings,
    /// The Server stops: what still comes back from a process changes nothing.
    stopping: bool,
    #[cfg(feature = "store")]
    store: Option<Arc<crate::store_writer::StoreWriter>>,
    /// The protocol a test speaks in place of every Agent's.
    #[cfg(test)]
    pub(super) fake: Option<&'static dyn Protocol>,
}

struct Slot {
    chat: Chat,
    process: Option<Arc<ChatProcess>>,
    /// As the store has it.
    identity: Option<ProcessIdentity>,
    /// What its Clients were told of last; text that grew alone waits for the next tick.
    told: Cursor,
    /// Who waits to hear that a message is kept.
    sending: Vec<(MessageId, Respond<ChatSent>)>,
}

impl Slot {
    fn new(chat: Chat) -> Self {
        Self {
            chat,
            process: None,
            identity: None,
            told: Cursor::default(),
            sending: Vec::new(),
        }
    }

    fn row(&self) -> ChatRow {
        ChatRow {
            process: self.identity,
            turn: self.chat.turn_row(),
            failure: self.chat.failure_row(),
        }
    }
}

impl Chats {
    pub(super) fn new(images: PathBuf) -> Self {
        Self {
            slots: HashMap::new(),
            server: None,
            processes: Vec::new(),
            left_behind: Vec::new(),
            watches: watch::Watches::default(),
            handovers: HashMap::new(),
            parked: HashMap::new(),
            awake: Duration::ZERO,
            ticked: None,
            limits_checked: Duration::ZERO,
            swept: None,
            images,
            groups: HashMap::new(),
            offers: HashMap::new(),
            files: files::Listings::default(),
            stopping: false,
            #[cfg(feature = "store")]
            store: None,
            #[cfg(test)]
            fake: None,
        }
    }

    fn now(&self) -> Now {
        Now {
            awake: self.awake,
            clock: unix_millis(),
        }
    }

    fn chat(&self, pane: PaneId) -> Option<&Chat> {
        self.slots.get(&pane).map(|slot| &slot.chat)
    }

    pub(super) fn keep_images_in(&mut self, directory: PathBuf) {
        self.images = directory;
    }

    /// An empty folder of Condr's own, that only the person can write to: what is in it counts
    /// for an Agent that starts there.
    fn empty_folder(&self) -> std::io::Result<PathBuf> {
        let folder = self.images.with_file_name("chat-offer");
        crate::persistence::create_private_directory(&folder)?;
        Ok(folder)
    }

    /// Where the images of the Chat or group chat in `pane` are kept; `None` without one.
    pub(super) fn images_for(&self, pane: PaneId) -> Option<PathBuf> {
        let has = self.contains(pane) || self.groups.values().any(|group| *group == pane);
        has.then(|| self.images.clone())
    }

    pub(super) fn contains(&self, pane: PaneId) -> bool {
        self.slots.contains_key(&pane)
    }

    pub(super) fn title(&self, pane: PaneId) -> Option<String> {
        self.chat(pane)?.title()
    }

    /// What a list of Agents says of one in a Chat.
    pub(super) fn listed(&self, pane: PaneId) -> Option<AgentChat> {
        let chat = self.chat(pane)?;
        let (subagents, background) = chat.steps_at_work();
        Some(AgentChat {
            queued: chat.queued() as u32,
            paused: chat.paused(),
            subagents,
            background,
        })
    }

    /// Whether the Chat in `pane` does not yet take messages, nor says why it cannot.
    pub(super) fn is_starting(&self, pane: PaneId) -> bool {
        self.chat(pane).is_some_and(Chat::is_coming)
    }

    /// Whether messages for the Chat in `pane` have to wait until someone lets its queue run
    /// again, those not in it yet too.
    pub(super) fn is_paused(&self, pane: PaneId) -> bool {
        self.chat(pane).is_some_and(Chat::is_paused)
    }

    /// Whether something has to be dealt with before the Chat in `pane` can go on.
    pub(super) fn is_stuck(&self, pane: PaneId) -> bool {
        self.chat(pane).is_some_and(|chat| chat.problem().is_some())
    }

    /// `None` for an Agent without a Chat.
    pub(super) fn protocol(&self, agent: AgentKind) -> Option<&'static dyn Protocol> {
        let spec = agent.chat()?;
        #[cfg(test)]
        if let Some(fake) = self.fake {
            return Some(fake);
        }
        Some(adapter::protocol(spec.protocol))
    }

    /// The Server is about to stop, or does.
    pub(super) fn is_stopping(&self) -> bool {
        let server = self.server.as_ref();
        self.stopping || server.is_some_and(|(_, lifecycle)| lifecycle.is_stopping())
    }

    /// Runs `work` off the Server's lock, which the caller holds. A panic in it drops only
    /// that work (ADR 0053).
    fn off_lock(
        &self,
        work: impl FnOnce(&Arc<Mutex<RuntimeState>>, &Arc<ServerLifecycle>) + Send + 'static,
    ) {
        let Some((server, lifecycle)) = self.server.clone() else {
            return;
        };
        thread::spawn(move || {
            if let Some(state) = server.upgrade() {
                answer_or_fail(|| work(&state, &lifecycle), |_| ());
            }
        });
    }

    /// What the store calls, on its own thread, once a row is written or could not be.
    #[cfg(feature = "store")]
    fn written(
        &self,
        tell: impl FnOnce(&mut RuntimeState, bool) + Send + 'static,
    ) -> Option<stored::Written> {
        let (server, _) = self.server.clone()?;
        Some(Box::new(move |written| {
            if let Some(state) = server.upgrade() {
                tell(&mut state.lock().or_abort(), written);
            }
        }))
    }

    fn keep_row(&self, pane: PaneId, slot: &Slot) {
        #[cfg(feature = "store")]
        if let Some(store) = &self.store {
            store.keep_chat(pane, slot.row(), None);
        }
        #[cfg(not(feature = "store"))]
        let _ = (pane, slot.row());
    }

    fn forget_rows(&self, pane: PaneId) {
        #[cfg(feature = "store")]
        if let Some(store) = &self.store {
            store.forget_chat(pane);
        }
        #[cfg(not(feature = "store"))]
        let _ = pane;
    }

    /// Writes what the rules want kept. A queued message hears back once it is; without a
    /// store it is as kept as it will be.
    fn keep(&self, pane: PaneId, slot: &mut Slot, keep: Keep) {
        #[cfg(feature = "store")]
        if let Some(store) = &self.store {
            match keep {
                Keep::Message(id, row) => {
                    let queued = row.as_ref();
                    let queued = queued.is_some_and(|row| row.state == MessageState::Queued);
                    let written = queued.then(|| {
                        self.written(move |state, written| {
                            state.with_chat(pane, |chat| chat.written(id, written));
                        })
                    });
                    let kept = store.keep_chat_message(pane, id, row, written.flatten());
                    if queued && !kept {
                        slot.chat.written(id, false);
                    }
                }
                Keep::Answer(id, sender) => store.keep_chat_answer(pane, id, sender),
                Keep::Turn => self.keep_row(pane, slot),
            }
            return;
        }
        #[cfg(not(feature = "store"))]
        let _ = pane;
        if let Keep::Message(id, Some(row)) = keep
            && row.state == MessageState::Queued
        {
            slot.chat.written(id, true);
        }
    }
}

fn unix_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

impl RuntimeState {
    /// The one way a Chat changes: `act`, and then everything that follows from it. `None`
    /// once the Chat has closed.
    fn with_chat<T>(&mut self, pane: PaneId, act: impl FnOnce(&mut Chat) -> T) -> Option<T> {
        self.with_slot(pane, |slot| act(&mut slot.chat))
    }

    fn with_slot<T>(&mut self, pane: PaneId, act: impl FnOnce(&mut Slot) -> T) -> Option<T> {
        if self.chats.stopping {
            return None;
        }
        // Out of the map meanwhile, so that what it leads to can reach the rest.
        let mut slot = self.chats.slots.remove(&pane)?;
        slot.chat.now = self.chats.now();
        let was_paused = slot.chat.is_paused();
        let result = act(&mut slot);
        loop {
            let effects = slot.chat.settle();
            if effects.is_empty() {
                break;
            }
            for effect in effects {
                self.chats.carry_out(pane, &mut slot, effect);
            }
        }
        let loud = std::mem::take(&mut slot.chat.loud);
        let goes_on = was_paused && !slot.chat.is_paused();
        self.chats.slots.insert(pane, slot);
        if loud {
            self.chat_changed(pane);
        }
        if loud || goes_on {
            self.group_agent_changed(pane);
        }
        Some(result)
    }

    /// Tells everyone what a Chat has become: the Session, the Agent's lists, its Clients
    /// and whoever waits for it.
    fn chat_changed(&mut self, pane: PaneId) {
        let Some(slot) = self.chats.slots.get_mut(&pane) else {
            return;
        };
        let content = slot.chat.content();
        if let (Some(process), Some(session)) = (&slot.process, &content.session_id) {
            process.writes_to(content.agent, session);
        }
        let snapshot = slot.chat.snapshot();
        let sending = std::mem::take(&mut slot.sending);
        for (id, respond) in sending {
            match slot.chat.sent(id) {
                Some(sent) => {
                    respond.answer(sent);
                }
                None => slot.sending.push((id, respond)),
            }
        }
        self.record_chat_content(pane, content);
        apply_agent_refresh(self, pane, Some(snapshot));
        self.notify_chat_watches(pane);
        self.answer_chat_asks(pane);
    }

    /// Keeps in the Session what a restart needs (ADR 0005), and tells the Clients another
    /// Agent as a change of the layout and a new title as a terminal's.
    fn record_chat_content(&mut self, pane: PaneId, content: ChatContent) {
        let Some(previous) = self
            .session
            .pane(pane)
            .and_then(|pane| pane.chat())
            .cloned()
        else {
            return;
        };
        if previous == content {
            return;
        }
        let (agent, title) = (content.agent, content.title.clone());
        let nameless = ChatContent {
            session_id: None,
            ..content.clone()
        };
        // An id no CLI would give would make the whole Snapshot unreadable.
        if !self
            .session
            .set_pane_content(pane, PaneContent::Chat(content))
        {
            tracing::warn!("a Chat's conversation id is not kept: it is not one an agent gives");
            self.session
                .set_pane_content(pane, PaneContent::Chat(nameless));
        }
        let snapshot = self.session.snapshot();
        match validate_persistable_snapshot(&snapshot) {
            Ok(()) => self.schedule_snapshot(snapshot),
            Err(error) => {
                self.session
                    .set_pane_content(pane, PaneContent::Chat(previous));
                tracing::warn!("cannot persist a Chat's change: {error}");
                return;
            }
        }
        // An empty Chat was given another Agent, which nothing else tells the Clients.
        if previous.agent != agent {
            self.publish_background(self.layout_changed_event());
        }
        if previous.title != title {
            self.publish_background(SessionEvent::TerminalTitleChanged {
                pane_id: pane,
                title,
            });
        }
    }

    /// Time passed: from the Server's loop, every fifty milliseconds or so.
    pub(super) fn tick_chats(&mut self, now: Instant) {
        let step = self.chats.ticked.map(|ticked| now - ticked);
        self.chats.ticked = Some(now);
        self.chats.awake += step.unwrap_or_default().min(LONGEST_STEP);
        for pane in self.chats.slots.keys().copied().collect::<Vec<_>>() {
            self.notify_chat_watches(pane);
        }
        self.expire_chat_asks(now);
        let awake = self.chats.awake;
        if awake - self.chats.limits_checked >= LIMITS_INTERVAL {
            self.chats.limits_checked = awake;
            self.chats.files.forget_stale();
            let minutes = self.settings.chat_idle_minutes;
            let idle = match minutes.unwrap_or(DEFAULT_CHAT_IDLE_MINUTES) {
                0 => None,
                minutes => Some(Duration::from_secs(u64::from(minutes) * 60)),
            };
            for pane in self.chats.slots.keys().copied().collect::<Vec<_>>() {
                let wanted = self.chats.watches.wants(pane);
                let seen = self.chats.watches.shows(pane);
                self.with_chat(pane, |chat| {
                    chat.tick(idle, seen);
                    if !wanted {
                        chat.free();
                    }
                });
            }
        }
        let due = |swept| awake - swept >= SWEEP_INTERVAL;
        if self.chats.swept.is_none_or(due) {
            self.chats.swept = Some(awake);
            let of_groups = self.groups.needed_images();
            self.chats.sweep_images(&of_groups);
        }
    }

    /// Puts a Chat in a Pane whose content the Session has already, in the same step: the one
    /// it had before, when that conversation comes back. The first thing done with it tells
    /// the Clients.
    pub(super) fn install_chat(&mut self, pane: PaneId, name: Option<String>) {
        let Some(content) = self.session.pane(pane).and_then(|pane| pane.chat()) else {
            return;
        };
        let root = self.session.workspace_for_pane(pane).map_or_else(
            || content.directory.clone(),
            |workspace| workspace.root_directory().to_path_buf(),
        );
        let agent = content.agent;
        let mut parked = self.chats.parked.remove(&pane);
        let back = parked.take_if(|parked| parked.has(agent, content.session_id.as_deref()));
        if let Some(other) = parked {
            self.chats.forget_parked(pane, &other);
        }
        let chat = match back {
            Some(mut parked) => {
                parked.chat.now = self.chats.now();
                parked.chat.come_back(content.directory.clone());
                parked.chat
            }
            None => Chat::new(content, root, self.chats.now()),
        };
        self.chats.slots.insert(pane, Slot::new(chat));
        self.agent_in_chat(pane, agent, name);
    }

    /// Takes the Chats of the Session just restored, with what the store kept of each. The
    /// rows of any other go, and a process one left behind ends in [`Self::bind_chats`].
    pub(super) fn restore_chats(&mut self, stored: super::stored::Stored) {
        #[cfg(feature = "store")]
        {
            self.chats.store = stored.store;
        }
        let mut stored = stored.chats;
        let panes: Vec<PaneId> = self
            .session
            .workspaces()
            .iter()
            .flat_map(|workspace| workspace.tabs())
            .flat_map(|tab| tab.all_panes())
            .filter(|pane| pane.chat().is_some())
            .map(|pane| pane.id())
            .collect();
        for pane in panes {
            let StoredChat {
                row,
                messages,
                answers,
            } = stored.remove(&pane).unwrap_or_default();
            self.install_chat(pane, None);
            self.with_slot(pane, |slot| {
                if let Some(why) = row.failure {
                    slot.chat.had_failed(why);
                }
                slot.chat.restore(row.turn, messages, answers);
                if let Some(process) = row.process {
                    slot.chat.left_behind();
                    slot.identity = Some(process);
                    slot.process = Some(ChatProcess::left_behind(process));
                }
            });
        }
        for (pane, stored) in stored {
            if let Some(process) = stored.row.process {
                let process = ChatProcess::left_behind(process);
                self.chats.processes.push(Arc::downgrade(&process));
                self.chats.left_behind.push(process);
            }
            let content = self.session.pane(pane);
            let Some(resume) = content.and_then(|content| content.agent_resume()) else {
                self.chats.forget_rows(pane);
                continue;
            };
            // Its conversation went on in a terminal, from which it may come back.
            let content = ChatContent {
                session_id: Some(resume.session_id.clone()),
                ..ChatContent::new(resume.kind, PathBuf::new())
            };
            let mut chat = Chat::new(&content, PathBuf::new(), self.chats.now());
            chat.restore(None, stored.messages, stored.answers);
            let parked = handover::Parked::new(chat, None);
            self.chats.parked.insert(pane, parked);
        }
    }

    /// Gives the Chats the way back to the Server, and ends what an earlier one left.
    pub(super) fn bind_chats(
        &mut self,
        server: Weak<Mutex<RuntimeState>>,
        lifecycle: &Arc<ServerLifecycle>,
    ) {
        self.chats.server = Some((server, Arc::clone(lifecycle)));
        for process in std::mem::take(&mut self.chats.left_behind) {
            self.chats.off_lock(move |_, _| {
                let _ = process.end();
            });
        }
        for (pane, slot) in &self.chats.slots {
            if let Some(process) = &slot.process {
                let (pane, generation) = (*pane, slot.chat.generation());
                self.chats.end_process(pane, generation, process);
            }
        }
    }

    /// Commits a start's process. Says whether the Chat still wants it.
    fn chat_process_started(
        &mut self,
        pane: PaneId,
        generation: u64,
        process: &Arc<ChatProcess>,
        identity: Option<ProcessIdentity>,
        adapter: Box<dyn Adapter>,
    ) -> bool {
        let started = self.with_slot(pane, |slot| {
            // Before what the adapter writes first.
            let started = slot.chat.is_starting(generation);
            if started {
                slot.process = Some(Arc::clone(process));
                slot.identity = identity;
                slot.chat.started(generation, adapter);
            }
            started
        });
        if started != Some(true) {
            return false;
        }
        self.chats.processes.retain(|old| old.strong_count() > 0);
        self.chats.processes.push(Arc::downgrade(process));
        // Its first message waits for this: were the Server to crash, the next one finds
        // the process by it.
        #[cfg(feature = "store")]
        if let (Some(store), Some(slot)) = (&self.chats.store, self.chats.slots.get(&pane)) {
            let written = self.chats.written(move |state, written| {
                state.with_chat(pane, |chat| chat.recorded(generation, written));
            });
            store.keep_chat(pane, slot.row(), written);
            return true;
        }
        self.with_chat(pane, |chat| chat.recorded(generation, true));
        true
    }

    fn chat_process_exited(&mut self, pane: PaneId, generation: u64, errors: &str) {
        self.with_slot(pane, |slot| {
            if slot.chat.generation() == generation {
                slot.process = None;
                slot.identity = None;
                slot.chat.exited(generation, errors);
            }
        });
        self.keep_chat_row(pane);
    }

    fn keep_chat_row(&self, pane: PaneId) {
        if let Some(slot) = self.chats.slots.get(&pane) {
            self.chats.keep_row(pane, slot);
        }
    }

    /// The Pane that has a conversation open, besides `except`: a terminal's first, since a
    /// Chat gives way to one.
    pub(super) fn conversation_pane(
        &self,
        agent: AgentKind,
        session_id: &str,
        except: Option<PaneId>,
    ) -> Option<PaneId> {
        let panes = self.session.workspaces().iter();
        let panes = panes.flat_map(|w| w.tabs()).flat_map(|tab| tab.all_panes());
        let mut chat = None;
        for pane in panes.filter(|pane| Some(pane.id()) != except) {
            let resume = pane.agent_resume();
            if resume.is_some_and(|r| r.kind == agent && r.session_id == session_id) {
                return Some(pane.id());
            }
            let same = |chat: &&Chat| chat.agent() == agent && chat.session() == Some(session_id);
            if self.chats.chat(pane.id()).filter(same).is_some() {
                chat = Some(pane.id());
            }
        }
        chat
    }

    /// The Agent in the terminal `other` said which conversation it has: a Chat with the
    /// same one gives way, and what a Chat of its own Pane left of another goes. `None` once a
    /// Pane has let go of what it had, for the Chat that gave way to it.
    pub(super) fn conversation_changed(
        &mut self,
        other: PaneId,
        resume: Option<&condr_core::AgentResume>,
    ) {
        if let Some(resume) = resume
            && let parked = self.chats.parked.get(&other)
            && parked.is_some_and(|p| !p.has(resume.kind, Some(&resume.session_id)))
            && let Some(parked) = self.chats.parked.remove(&other)
        {
            self.chats.forget_parked(other, &parked);
        }
        for pane in self.chats.slots.keys().copied().collect::<Vec<_>>() {
            let watched = self.chats.watches.wants(pane);
            let chat = &self.chats.slots[&pane].chat;
            let gave_way = chat.problem().is_some_and(|problem| {
                problem.kind == ChatProblemKind::HeldElsewhere && problem.pane == Some(other)
            });
            let has = resume.is_some_and(|resume| {
                chat.agent() == resume.kind && chat.session() == Some(&resume.session_id)
            });
            if has && !gave_way {
                let problem = ChatProblem {
                    pane: Some(other),
                    ..ChatProblem::new(ChatProblemKind::HeldElsewhere, "")
                };
                self.with_chat(pane, |chat| chat.give_way(problem));
            } else if gave_way && !has {
                self.with_chat(pane, |chat| {
                    chat.take_again();
                    if watched {
                        chat.wake();
                    }
                });
            }
        }
    }

    /// Who acts, as every message and answer records it: the Agent or group chat's Member of the
    /// Pane the request came from, else the user.
    pub(super) fn chat_sender(&self, by: Caller) -> Sender {
        let user = Sender::user(by.origin);
        let Some(pane) = by.pane else {
            return user;
        };
        if let Some(name) = self.group_member_name(pane) {
            return Sender {
                kind: SenderKind::TeamMember,
                name: Some(name),
                origin: by.origin,
            };
        }
        match self.agent_info(pane) {
            Some(info) => Sender {
                kind: SenderKind::Agent,
                name: Some(info.name.unwrap_or_else(|| info.agent.kind.label().into())),
                origin: by.origin,
            },
            // A person's own shell.
            None => user,
        }
    }

    /// The one way in for a message, the Server's own senders' too. It is taken once
    /// `sent` is answered; the same id again changes nothing.
    pub(super) fn send_to_chat(
        &mut self,
        message: ChatSend,
        sender: Sender,
        sent: Option<Respond<ChatSent>>,
    ) -> Result<(), Failure> {
        let ChatSend {
            pane,
            id,
            parts,
            steer,
            replaces,
            end_others,
            by: _,
        } = message;
        let refused = self
            .chat_that_stays(pane)
            .and_then(|_| self.chats.has_images(pane, &parts))
            .and_then(|()| {
                let sent = self.with_chat(pane, |chat| match &replaces {
                    Some(entry) => chat.send_instead(id, parts, entry, end_others, sender),
                    None => chat.send(id, parts, steer, sender),
                });
                sent.unwrap_or_else(|| Err(stopping()))
            });
        match (refused, sent) {
            (Ok(()), Some(respond)) => {
                self.answer_sent(pane, id, respond);
                Ok(())
            }
            (Err(failure), Some(respond)) => {
                respond.fail(failure.clone());
                Err(failure)
            }
            (result, None) => result,
        }
    }

    /// [`Self::send_to_chat`] for a message of the Server's own.
    pub(super) fn send_from_server(
        &mut self,
        pane: PaneId,
        text: String,
        sender: Sender,
    ) -> Result<(), Failure> {
        let id = MessageId::from_uuid(uuid::Uuid::new_v4());
        let by = Caller::app(sender.origin);
        let message = ChatSend::new(pane, id, vec![MessagePart::Text(text)], by);
        self.send_to_chat(message, sender, None)
    }

    /// Tells `respond` what became of the message, now or once the store has it.
    fn answer_sent(&mut self, pane: PaneId, id: MessageId, respond: Respond<ChatSent>) {
        let Some(slot) = self.chats.slots.get_mut(&pane) else {
            respond.fail(stopping());
            return;
        };
        match slot.chat.sent(id) {
            Some(sent) => {
                respond.answer(sent);
            }
            None => slot.sending.push((id, respond)),
        }
    }

    /// Whether there are Chats with `agent`, or why not.
    pub(super) fn chat_with(&self, agent: AgentKind) -> Result<(), Failure> {
        let protocol = self.chats.protocol(agent);
        protocol.map(|_| ()).ok_or_else(|| open::no_chat(agent))
    }

    /// A Chat takes the place of a new worktree's first shell: at once, or once the setup
    /// that runs there has succeeded.
    pub(super) fn chat_after_setup(&self, pane: PaneId, agent: AgentKind) {
        let setup = self.setup_pending(pane);
        self.chats.off_lock(move |state, lifecycle| {
            if setup && !worktrees::wait_for_setup(state, lifecycle, pane) {
                return;
            }
            if let Err(failure) = open::instead_of_shell(state, lifecycle, pane, agent, setup) {
                let said = format!("Condr did not open the Chat: {}", failure.message);
                state.lock().or_abort().print_in_pane(pane, &said);
            }
        });
    }

    /// The Chat in `pane`, or why there is none.
    fn chat_in(&self, pane: PaneId) -> Result<&Chat, Failure> {
        if let Some(chat) = self.chats.chat(pane) {
            return Ok(chat);
        }
        Err(if self.session.pane(pane).is_some() {
            Failure::new(
                kind::AGENT_NOT_CHAT,
                format!("Pane {} holds no Chat", pane.as_u64()),
            )
        } else {
            open::no_pane(pane)
        })
    }

    /// [`Self::chat_in`], for what a Chat about to go on in a terminal would lose.
    fn chat_that_stays(&self, pane: PaneId) -> Result<&Chat, Failure> {
        let chat = self.chat_in(pane)?;
        if self.leaves_soon(pane) {
            let why = "the Pane's conversation is going to a terminal";
            return Err(Failure::new(kind::AGENT_BUSY, why));
        }
        Ok(chat)
    }

    /// The conversation goes on in the terminal the Pane has from now on. What no agent CLI
    /// records of it stays, for when it comes back.
    fn park_chat(&mut self, pane: PaneId, name: Option<String>) {
        let Some(mut slot) = self.chats.slots.remove(&pane) else {
            return;
        };
        let gone = || Failure::new(kind::AGENT_NOT_CHAT, "the Chat goes on in a terminal");
        for (_, respond) in slot.sending.drain(..) {
            respond.fail(gone());
        }
        self.chats.watches.pane_closed(pane, &gone);
        slot.process = None;
        slot.identity = None;
        slot.chat.ended(slot.chat.generation());
        slot.chat.free();
        self.chats.keep_row(pane, &slot);
        let parked = handover::Parked::new(slot.chat, name);
        self.chats.parked.insert(pane, parked);
    }

    /// The Pane closed, or holds something else from now on: the Chat, its process and all
    /// that was kept of it go. The conversation stays with the CLI.
    pub(super) fn chat_pane_closed(&mut self, pane: PaneId) {
        self.conversation_changed(pane, None);
        if let Some(parked) = self.chats.parked.remove(&pane) {
            self.chats.forget_parked(pane, &parked);
        }
        let Some(slot) = self.chats.slots.remove(&pane) else {
            return;
        };
        let closed = || Failure::new(kind::PANE_NOT_FOUND, "the Chat closed");
        for (_, respond) in slot.sending {
            respond.fail(closed());
        }
        self.chats.watches.pane_closed(pane, &closed);
        match slot.process {
            // Its row is what a next Server would find it by, so that goes last.
            Some(process) => self.chats.off_lock(move |state, _| {
                let _ = process.end();
                let state = state.lock().or_abort();
                if !state.chats.contains(pane) {
                    state.chats.forget_rows(pane);
                }
            }),
            None => self.chats.forget_rows(pane),
        }
        self.chats.groups.remove(&pane);
        self.chats.drop_images(pane);
    }

    /// The folder `root` is about to go: each Chat of `workspace`, and any other at work in
    /// it, ends its process and starts none until [`Self::release_chats`]. Gives those, and
    /// the processes to see ended.
    pub(super) fn hold_chats(
        &mut self,
        workspace: WorkspaceId,
        root: &Path,
    ) -> Vec<(PaneId, Option<Arc<ChatProcess>>)> {
        let mut panes: Vec<PaneId> = self.chats.slots.keys().copied().collect();
        panes.retain(|pane| {
            let own = self.session.workspace_for_pane(*pane);
            own.is_some_and(|own| own.id() == workspace)
                || self.chats.slots[pane].chat.directory().starts_with(root)
        });
        let hold = |pane| {
            let process = self.with_slot(pane, |slot| {
                slot.chat.hold();
                slot.process.clone()
            });
            (pane, process.flatten())
        };
        panes.into_iter().map(hold).collect()
    }

    pub(super) fn release_chats(&mut self, panes: &[PaneId]) {
        for pane in panes {
            let watched = self.chats.watches.wants(*pane);
            self.with_chat(*pane, |chat| {
                chat.release();
                if watched {
                    chat.wake();
                }
            });
        }
    }

    /// The Server stops: every wait ends, and what comes back from now on changes nothing,
    /// so a Turn under way is found cut off by the next Server. Gives the processes to end.
    pub(super) fn stop_chats(&mut self) -> Vec<Arc<ChatProcess>> {
        self.chats.stopping = true;
        for slot in self.chats.slots.values_mut() {
            for (_, respond) in slot.sending.drain(..) {
                respond.fail(stopping());
            }
        }
        self.chats.watches.stop(&stopping);
        let processes = std::mem::take(&mut self.chats.processes);
        let own = self.chats.slots.values().filter_map(|s| s.process.clone());
        let mut processes: Vec<_> = processes.iter().filter_map(Weak::upgrade).collect();
        processes.extend(own);
        processes
    }

    /// They have ended: no PID is left for the next Server to look for.
    pub(super) fn chats_stopped(&mut self) {
        for slot in self.chats.slots.values_mut() {
            // One that would not end is the next Server's to try again.
            let ended = slot.process.as_ref().is_none_or(|p| p.end().is_ok());
            slot.identity.take_if(|_| ended);
        }
        for pane in self.chats.slots.keys().copied().collect::<Vec<_>>() {
            self.keep_chat_row(pane);
        }
    }

    #[cfg(all(test, unix))]
    pub(super) fn skip_chat_time(&mut self, by: Duration) {
        self.chats.awake += by;
    }

    #[cfg(all(test, unix))]
    pub(super) fn has_conversation(&self, pane: PaneId) -> bool {
        self.chats.slots[&pane].chat.is_loaded()
    }

    #[cfg(all(test, unix))]
    pub(super) fn chat_never_ends(&self, pane: PaneId) {
        let process = self.chats.slots[&pane].process.as_ref();
        process.expect("one runs").never_ends();
    }
}

fn stopping() -> Failure {
    Failure::new(kind::SERVER_STOPPING, "the Server is stopping")
}

/// Ends every Chat's process at once, so a GUI starting the Server again does not wait for
/// each in turn. Joining waits for them all.
pub(super) fn end_all(processes: Vec<Arc<ChatProcess>>) -> Vec<thread::JoinHandle<()>> {
    let end = |process: Arc<ChatProcess>| {
        thread::spawn(move || {
            let _ = process.end();
        })
    };
    processes.into_iter().map(end).collect()
}

impl Chats {
    fn carry_out(&self, pane: PaneId, slot: &mut Slot, effect: Effect) {
        match effect {
            Effect::Start(job) => self.off_lock(move |state, lifecycle| {
                start::start(state, lifecycle, pane, *job);
            }),
            Effect::Write(lines) => {
                if let Some(process) = &slot.process {
                    process.write(lines);
                }
            }
            Effect::End => {
                if let Some(process) = &slot.process {
                    self.end_process(pane, slot.chat.generation(), process);
                }
            }
            Effect::LookUp { session } => {
                self.off_lock(move |state, _| start::look_up(state, pane, &session));
            }
            Effect::Prepare { id, images } => {
                self.off_lock(move |state, _| images::prepare(state, pane, id, images));
            }
            Effect::Keep(keep) => self.keep(pane, slot, keep),
            Effect::DropImages(ids) => {
                let directory = self.images.clone();
                self.off_lock(move |_, _| images::drop_files(&directory, pane, &ids));
            }
        }
    }

    /// Ends a Chat's process and tells it once that has gone.
    fn end_process(&self, pane: PaneId, generation: u64, process: &Arc<ChatProcess>) {
        let process = Arc::clone(process);
        self.off_lock(move |state, _| {
            // The Chat waits to hear of it, whatever happens.
            let ended = answer_or_fail(|| process.end().is_ok(), |_| false);
            let mut state = state.lock().or_abort();
            state.with_slot(pane, |slot| {
                if slot.chat.generation() == generation {
                    slot.process = None;
                    // What would not end is the next Server's to try again.
                    slot.identity.take_if(|_| ended);
                    slot.chat.ended(generation);
                }
            });
            state.keep_chat_row(pane);
        });
    }

    /// Every image uploaded for the Pane goes.
    fn drop_images(&self, pane: PaneId) {
        let images = self.images.join(pane.as_u64().to_string());
        self.off_lock(move |_, _| {
            let _ = std::fs::remove_dir_all(images);
        });
    }

    /// Whether each uploaded image of `parts` is here.
    pub(super) fn has_images(&self, pane: PaneId, parts: &[MessagePart]) -> Result<(), Failure> {
        for part in parts {
            if let MessagePart::Image(image) = part
                && let Some(path) = self.image_file(pane, &image.id)
                && !path.exists()
            {
                let name = image.name.as_deref().unwrap_or(&image.id);
                return Err(Failure::new(
                    kind::IMAGE_NOT_FOUND,
                    format!("the image {name} is not here; add it again"),
                ));
            }
        }
        Ok(())
    }

    /// What a Chat left behind is of no use any more: its Pane closed, or has another
    /// conversation.
    fn forget_parked(&self, pane: PaneId, parked: &handover::Parked) {
        self.forget_rows(pane);
        let images: Vec<String> = parked.chat.needed_images().map(str::to_owned).collect();
        let directory = self.images.clone();
        self.off_lock(move |_, _| images::drop_files(&directory, pane, &images));
    }

    /// The processes that have the conversation or had it last, a closed Chat's too.
    fn writers(&self, agent: AgentKind, session_id: &str) -> Vec<Arc<ChatProcess>> {
        let processes = self.processes.iter().filter_map(Weak::upgrade);
        processes
            .filter(|process| process.is_writer_of(agent, session_id))
            .collect()
    }

    /// Lets go of uploads no message names, `of_groups` being those of the group chats'.
    fn sweep_images(&self, of_groups: &[(PaneId, String)]) {
        let chats = self.slots.iter().map(|(pane, slot)| (pane, &slot.chat));
        let parked = self
            .parked
            .iter()
            .map(|(pane, parked)| (pane, &parked.chat));
        let needed: HashSet<PathBuf> = chats
            .chain(parked)
            .flat_map(|(pane, chat)| {
                let ids = chat.needed_images();
                ids.filter_map(|id| images::file(&self.images, *pane, id))
            })
            .chain(
                of_groups
                    .iter()
                    .filter_map(|(pane, id)| images::file(&self.images, *pane, id)),
            )
            .collect();
        let directory = self.images.clone();
        self.off_lock(move |_, _| images::sweep(&directory, &needed, SystemTime::now()));
    }
}
