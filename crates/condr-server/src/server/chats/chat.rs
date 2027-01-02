//! The rules of one Chat (ADR 0115): its queue, its Turns, its Requests, and when its
//! process starts and ends. Nothing here waits or touches a process or the disk: each method
//! takes one thing that happened and leaves what is to be done in `effects`, so the rules
//! are tested without either.

mod back;
mod queue;

use super::super::groups::Ended;
use super::adapter::{
    Adapter, Event, Message, Output, Part, RecordRead, Settings, Start, StartFrom,
};
use super::entries::marker_summary;
use super::requests;
use super::stored::{MessageRow, MessageState, Replaces, TurnRow};
use super::talk::{Actors, Talk, merge, message_entry};
pub(super) use back::fork_title;
use condr_core::chat::{
    CLEAR_COMMAND, ChatHistory, ChatImage, ChatPhase, ChatProblem, ChatProblemKind, ChatState,
    EFFORT_COMMAND, Entry, EntryContent, EntryId, EntryStatus, FAST_COMMAND, FAST_SPEED,
    MODEL_COMMAND, Marker, MarkerKind, MessageId, MessagePart, Origin, PauseReason, RequestAnswer,
    RequestContent, RequestOutcome, RequestState, RunningStep, STANDARD_SPEED, Sender, SenderKind,
    Turn, TurnId, TurnOutcome, ULTRACODE, UserMessage, cut_text, goes_on, plain_text, summary_line,
};
use condr_core::group::said_in;
use condr_core::protocol::{ChatSent, ChatWaited, Failure, encode_chat_request, kind};
use condr_core::{AgentKind, AgentSnapshot, AgentState, ChatContent, ForkPoint};
use queue::{Images, Place, Queue, Queued};
use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::OsStr;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::time::Duration;

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(30);
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(90);
const INTERRUPT_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a subagent or background task may take to end once someone stops it.
const STOP_TIMEOUT: Duration = Duration::from_secs(10);
/// How long an Agent says nothing before what it began by itself is taken as over, where its
/// protocol does not tell.
const QUIET: Duration = Duration::from_secs(15);
/// How many commands Condr carried out itself a wait may still ask about.
const KEPT_DONE: usize = 100;
/// How many messages' ids `/clear` keeps, for one that is sent again.
const KEPT_IDS: usize = 1000;
/// What `Blocked` says of the oldest Request, leaving room for how many more there are.
const DETAIL_BYTES: usize = 160;
/// How much of whole Requests one answer carries; a frame holds 2 MiB.
pub(super) const REQUESTS_BYTES: usize = 1024 * 1024;

/// When something happens: the time the machine was awake, for the limits, and the clock's,
/// in milliseconds since the Unix epoch.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Now {
    pub(super) awake: Duration,
    pub(super) clock: u64,
}

/// What is to be done outside the rules, in this order.
pub(super) enum Effect {
    /// Read what is not read yet, then start the process, or say why not.
    Start(Box<Job>),
    /// Lines for the process.
    Write(Vec<String>),
    /// End the process and tell [`Chat::ended`].
    End,
    /// Ask the CLI's record about the messages a process may have died with, and tell
    /// [`Chat::looked_up`].
    LookUp {
        session: String,
    },
    /// Read a message's images and tell [`Chat::prepared`].
    Prepare {
        id: MessageId,
        images: Vec<ChatImage>,
    },
    Keep(Keep),
    /// Uploaded images nothing needs any more.
    DropImages(Vec<String>),
}

/// A row of the Server's store that changed; `None` is gone.
#[cfg_attr(not(feature = "store"), allow(dead_code))]
pub(super) enum Keep {
    Message(MessageId, Option<MessageRow>),
    Answer(EntryId, Option<Sender>),
    /// [`Chat::turn_row`] or [`Chat::failure_row`].
    Turn,
}

/// What starting takes.
pub(super) struct Job {
    pub(super) generation: u64,
    pub(super) agent: AgentKind,
    pub(super) start: Start,
    pub(super) actors: Actors,
    pub(super) epoch: u64,
    /// Without it, the conversation alone is read, where that needs no process.
    pub(super) run: bool,
    /// The person trusts the folder.
    pub(super) consent: bool,
}

enum Process {
    None,
    /// A thread is at a [`Job`].
    Starting,
    Running(Running),
    Ending,
}

struct Running {
    adapter: Box<dyn Adapter>,
    ready: bool,
    /// Its PID is in the store, which its first message waits for.
    recorded: bool,
    /// When it started, or last told more of a conversation only it can tell.
    since: Duration,
    /// When it last said anything.
    heard: Duration,
}

struct Sent {
    message: Queued,
    /// The Turn it began or joined, which may still end without a trace of it in the Agent.
    turn: Option<TurnId>,
    at: Duration,
    /// The process has said something since.
    heard: bool,
}

/// A Turn that came to nothing with its process, which the CLI's record does not say.
struct Cut {
    turn: TurnId,
    message: Option<MessageId>,
    /// What that message says, to find it by where the CLI keeps no ids.
    said: Option<Vec<MessagePart>>,
    outcome: TurnOutcome,
    detail: Option<String>,
    /// The Server stopped, not the process alone.
    restart: bool,
}

/// What is known of the messages caught in between.
#[derive(Clone, Copy)]
enum Found<'a> {
    /// These, and no other, reached the Agent.
    Only(&'a HashSet<MessageId>),
    /// Those in the conversation as it was just read.
    Read,
    Unknown,
}

/// A message its process may or may not have taken before it ended.
struct Caught {
    message: Queued,
    /// As [`Sent::turn`].
    turn: Option<TurnId>,
    outcome: TurnOutcome,
    detail: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum Command {
    /// Condr's own, the same for every Agent.
    Clear,
    Set(Settings),
    /// The Agent's.
    Agent,
}

/// A setting changed in this Chat. The CLI's later reports change it too, a mode an
/// approved plan leaves for one, but only once it has said it took this one.
#[derive(Default)]
struct Changed<T = String> {
    value: Option<T>,
    taken: bool,
}

impl<T: Clone + PartialEq> Changed<T> {
    fn set(&mut self, value: Option<T>) {
        if value.is_some() {
            *self = Self {
                value,
                taken: false,
            };
        }
    }

    fn follow(&mut self, reported: Option<&T>) {
        if let (Some(value), Some(reported)) = (&mut self.value, reported) {
            if value == reported {
                self.taken = true;
            } else if self.taken {
                value.clone_from(reported);
            }
        }
    }
}

/// Someone stops one subagent or background task.
struct Stop {
    by: Sender,
    title: String,
    since: Duration,
    /// Why it goes on all the same.
    refused: Option<String>,
}

pub(super) struct Chat {
    agent: AgentKind,
    directory: PathBuf,
    /// The Workspace's Root Directory, which a message's references are relative to.
    root: PathBuf,
    pub(super) now: Now,
    pub(super) talk: Talk,
    actors: Actors,
    /// The messages delivered or carried out, oldest first, of conversations before this one
    /// too: no id is taken twice.
    taken: VecDeque<MessageId>,
    /// The conversation that goes on with the next process; none before the first message.
    session: Option<String>,
    /// What it begins as, until the CLI has it.
    fork_of: Option<ForkPoint>,
    /// The CLI's, else the first message's opening.
    title: Option<String>,
    mode: Changed,
    model: Changed,
    effort: Changed,
    speed: Changed,
    ultracode: Changed<bool>,
    /// Changed while no process could be told.
    unsent_settings: Settings,
    /// `talk` holds the conversation, or there is none.
    loaded: bool,
    /// The conversation as the process tells it, until it is all there.
    loading: Option<Talk>,
    /// Why earlier messages cannot be shown.
    unreadable: Option<String>,
    process: Process,
    /// The message whose place in the conversation the process starts at, until that goes.
    at_place_of: Option<MessageId>,
    /// That message never arrived, so the process has to go from there.
    goes_from_place: bool,
    generation: u64,
    problem: Option<ChatProblem>,
    /// Its conversation came from a terminal, and no process has gone on with it yet.
    arriving: bool,
    /// Start again once the process that ends has ended.
    again: bool,
    /// Or only read the conversation then.
    load_again: bool,
    queue: Queue,
    sent: Vec<Sent>,
    caught: Vec<Caught>,
    looking: bool,
    unconfirmed: Vec<Queued>,
    /// What Condr carried out itself, each as a Turn.
    done: VecDeque<Turn>,
    /// Answers given while no process could take them.
    unanswered: Vec<(EntryId, RequestAnswer)>,
    /// What its Agent left running (ADR 0121).
    background: Vec<RunningStep>,
    /// The subagents and background tasks that someone stops, until they are over.
    stops: HashMap<EntryId, Stop>,
    /// Why the last Turn came to nothing, until the next one.
    failure: Option<String>,
    /// There is such a Turn, for Continue to go on with.
    unfinished: bool,
    /// That Turn, when its process ended under it.
    cut: Option<Cut>,
    /// Its folder is being removed: nothing starts.
    held: bool,
    /// Who trusts the folder, until the CLI's record says it.
    consented: Option<Sender>,
    completed: bool,
    /// The last Turn just completed, and its CLI was not asked what may come next.
    wants_suggestion: bool,
    interrupted: Option<Duration>,
    /// Who did what while `talk` did not hold the conversation.
    unsaid: Vec<Entry>,
    /// When it last had anything to do.
    busy: Duration,
    /// Images of messages the Turn under way has, gone with it.
    staged: Vec<(EntryId, Vec<String>)>,
    epoch: u64,
    /// How often its conversation was another from some point on, and how often it was
    /// compacted, since the Server started: a group chat tells a Member again how it works.
    pub(super) conversations: (u64, u64),
    /// The last Turn of the conversation `/clear` took, and the messages it was for: it may
    /// have ended only just before.
    pub(super) cleared: Option<(Vec<MessageId>, Ended)>,
    /// Something changed besides a growing text.
    pub(super) loud: bool,
    effects: Vec<Effect>,
    /// [`Self::turn_row`] and [`Self::failure_row`] as the store has them.
    kept: (TurnRow, Option<String>),
}

impl Chat {
    pub(super) fn new(content: &ChatContent, root: PathBuf, now: Now) -> Self {
        let changed = |value: &Option<String>| Changed {
            value: value.clone(),
            taken: false,
        };
        let mut chat = Self {
            agent: content.agent,
            directory: content.directory.clone(),
            root,
            now,
            talk: Talk::new(now.clock),
            actors: Actors::default(),
            taken: VecDeque::new(),
            session: content.session_id.clone(),
            fork_of: content.fork_of.clone(),
            title: content.title.clone(),
            mode: changed(&content.mode),
            model: changed(&content.model),
            effort: changed(&content.effort),
            speed: changed(&content.speed),
            ultracode: Changed {
                value: content.ultracode,
                taken: false,
            },
            unsent_settings: Settings::default(),
            loaded: content.session_id.is_none() && content.fork_of.is_none(),
            loading: None,
            unreadable: None,
            process: Process::None,
            at_place_of: None,
            goes_from_place: false,
            // Unlike that of any Chat before it in the Pane, whose threads may still come back.
            generation: now.clock,
            problem: None,
            arriving: false,
            again: false,
            load_again: false,
            queue: Queue::default(),
            sent: Vec::new(),
            caught: Vec::new(),
            looking: false,
            unconfirmed: Vec::new(),
            done: VecDeque::new(),
            unanswered: Vec::new(),
            background: Vec::new(),
            stops: HashMap::new(),
            failure: None,
            unfinished: false,
            cut: None,
            held: false,
            consented: None,
            completed: false,
            wants_suggestion: false,
            interrupted: None,
            unsaid: Vec::new(),
            busy: now.awake,
            staged: Vec::new(),
            epoch: now.clock,
            conversations: (0, 0),
            cleared: None,
            loud: true,
            effects: Vec::new(),
            kept: (None, None),
        };
        chat.talk.reported = chat.settings();
        chat
    }

    /// The store kept why the last Turn failed.
    pub(super) fn had_failed(&mut self, why: String) {
        self.failure = Some(why);
        self.unfinished = true;
    }

    /// Takes back what the store kept of it across a restart: nothing goes on by itself.
    pub(super) fn restore(
        &mut self,
        turn: TurnRow,
        messages: Vec<(MessageId, MessageRow)>,
        answers: Vec<(EntryId, Sender)>,
    ) {
        self.actors.answers = answers.into_iter().collect();
        if let Some((id, message)) = turn {
            self.cut_by_restart(TurnId::new(id), message);
        }
        for (id, row) in messages {
            self.queue.starts_after(row.position);
            self.remember(id, row.sender.clone());
            let Some(parts) = row.parts else {
                continue;
            };
            let command = self.command(&parts, &row.sender);
            let message = Queued {
                position: row.position,
                written: true,
                restored: true,
                replaces: row.replaces,
                ..Queued::new(id, row.sender, parts, command, row.queued_at)
            };
            match row.state {
                MessageState::Queued => self.queue.put_back(message),
                MessageState::Unconfirmed => self.unconfirmed.push(message),
                MessageState::Sent | MessageState::Delivered => self.catch(message),
            }
        }
        if self.cut.is_some() || self.queued() > 0 {
            self.queue.pause(PauseReason::ServerRestarted);
        }
        self.show_unconfirmed();
        // The Server stopped before it could keep which conversation that is.
        if self.session.is_none() {
            self.resolve(Found::Unknown);
        }
    }

    /// The Agent may have had the message when the Server stopped.
    fn catch(&mut self, message: Queued) {
        let id = message.id;
        let turn = self.began(id);
        if self.cut.is_none() {
            self.cut_by_restart(TurnId::new(id.to_string()), Some(id));
        }
        if let Some(cut) = self.cut.as_mut().filter(|cut| cut.message == Some(id)) {
            cut.said = Some(message.parts.clone());
        }
        self.caught.push(Caught {
            message,
            turn,
            outcome: TurnOutcome::Lost,
            detail: None,
        });
    }

    fn cut_by_restart(&mut self, turn: TurnId, message: Option<MessageId>) {
        self.cut = Some(Cut {
            turn,
            message,
            said: None,
            outcome: TurnOutcome::Lost,
            detail: None,
            restart: true,
        });
        self.failure = Some("cut off by a restart of the Server".into());
        self.unfinished = true;
    }

    /// The Turn that was cut off, if the message began it.
    fn began(&self, id: MessageId) -> Option<TurnId> {
        let cut = self.cut.as_ref().filter(|cut| cut.message == Some(id))?;
        Some(cut.turn.clone())
    }

    /// Its last process is one an earlier Server left behind, which has to end first.
    pub(super) fn left_behind(&mut self) {
        self.process = Process::Ending;
        // It may have had the first message, and no record can tell in which conversation.
        let to_agent = |message: &&Queued| matches!(message.command, None | Some(Command::Agent));
        let first = self.queue.iter().next().filter(to_agent);
        if self.session.is_none()
            && let Some(first) = first.map(|first| first.id)
            && let Some(message) = self.queue.take(first)
        {
            self.catch(message);
            self.resolve(Found::Unknown);
        }
    }

    pub(super) fn generation(&self) -> u64 {
        self.generation
    }

    pub(super) fn agent(&self) -> AgentKind {
        self.agent
    }

    pub(super) fn directory(&self) -> &Path {
        &self.directory
    }

    pub(super) fn session(&self) -> Option<&str> {
        self.session.as_deref()
    }

    /// The CLI's, else the opening of its first message, one that still waits too.
    pub(super) fn title(&self) -> Option<String> {
        let own = |command: &Command| *command != Command::Agent;
        let mut waiting = self.queue.iter();
        self.title.clone().or_else(|| {
            let first = waiting.find(|queued| !queued.command.as_ref().is_some_and(own))?;
            let opening = summary_line(&said_in(&plain_text(&first.parts)));
            Some(if opening.is_empty() {
                "Image".into()
            } else {
                opening
            })
        })
    }

    pub(super) fn is_loaded(&self) -> bool {
        self.loaded
    }

    /// Whether a process runs, starts or ends.
    pub(super) fn has_process(&self) -> bool {
        !matches!(self.process, Process::None)
    }

    pub(super) fn problem(&self) -> Option<&ChatProblem> {
        self.problem.as_ref()
    }

    /// Which of Condr's Panes has its conversation open, in a line.
    pub(super) fn held_elsewhere(&self) -> Option<String> {
        let elsewhere = |problem: &&ChatProblem| {
            problem.kind == ChatProblemKind::HeldElsewhere && problem.pane.is_some()
        };
        self.problem.as_ref().filter(elsewhere).map(problem_line)
    }

    /// Its process starts, and has neither shaken hands nor met a problem.
    pub(super) fn is_coming(&self) -> bool {
        self.phase() == ChatPhase::Starting
    }

    /// Whether what comes into the queue would wait there, unless it is a message of its own.
    pub(super) fn is_paused(&self) -> bool {
        self.queue.is_paused()
    }

    /// Why the messages in the queue wait.
    pub(super) fn paused(&self) -> Option<PauseReason> {
        self.queue.paused()
    }

    pub(super) fn queued(&self) -> usize {
        self.queue.iter().len()
    }

    /// No message was sent yet.
    pub(super) fn is_empty(&self) -> bool {
        self.recorded_in().is_none()
            && self.queued() == 0
            && self.sent.is_empty()
            && self.caught.is_empty()
            && self.talk.conversation.turns().next().is_none()
    }

    /// Whether a new shell may take its place: nothing was said in it, and its folder stays.
    pub(super) fn gives_way(&self) -> bool {
        self.is_empty() && !self.held
    }

    pub(super) fn settings(&self) -> Settings {
        Settings {
            mode: self.mode.value.clone(),
            model: self.model.value.clone(),
            effort: self.effort.value.clone(),
            speed: self.speed.value.clone(),
            ultracode: self.ultracode.value,
        }
    }

    /// What goes with the conversation to a terminal. Claude Code would start another model
    /// for Fast mode where its default has none.
    pub(super) fn settings_in_terminal(&self) -> Settings {
        let mut settings = self.settings();
        if settings.model.is_none() {
            let model = self.talk.reported.model.as_ref();
            settings.speed = settings.speed.filter(|speed| self.has_speed(model, speed));
        }
        settings
    }

    /// Whether `model`, or any while none is known, has the speed.
    fn has_speed(&self, model: Option<&String>, speed: &str) -> bool {
        let models = &self.talk.conversation.offer().models;
        let mut these = models
            .iter()
            .filter(|known| model.is_none_or(|id| known.id == *id));
        // Before the Agent has said which it has.
        speed == STANDARD_SPEED
            || models.is_empty()
            || these.any(|known| known.speeds.iter().any(|has| has.id == speed))
    }

    /// What the Session Snapshot keeps.
    pub(super) fn content(&self) -> ChatContent {
        let Settings {
            mode,
            model,
            effort,
            speed,
            ultracode,
        } = self.settings();
        ChatContent {
            agent: self.agent,
            directory: self.directory.clone(),
            session_id: self.session.clone(),
            title: self.title(),
            mode,
            model,
            effort,
            speed,
            ultracode,
            fork_of: self.fork_of.clone(),
        }
    }

    pub(super) fn was_cut_by_restart(&self) -> bool {
        self.cut.as_ref().is_some_and(|cut| cut.restart)
    }

    pub(super) fn turn_row(&self) -> TurnRow {
        if let Some(cut) = self.cut.as_ref().filter(|cut| cut.restart) {
            return Some((cut.turn.to_string(), cut.message));
        }
        let turn = self.talk.conversation.turn(self.talk.turn.as_ref()?)?;
        Some((turn.id.to_string(), turn.message))
    }

    /// Why the last Turn failed, while nothing has gone on with it. One cut off by a restart
    /// is still in [`Self::turn_row`].
    pub(super) fn failure_row(&self) -> Option<String> {
        let cut = self.was_cut_by_restart();
        self.failure.clone().filter(|_| self.unfinished && !cut)
    }

    /// Its Agent as every list of Agents shows it, whether a process runs or not.
    pub(super) fn snapshot(&self) -> AgentSnapshot {
        let (state, detail) = self.agent_state();
        AgentSnapshot {
            session_id: self.session.clone(),
            kind: self.agent,
            state,
            detail: detail.as_deref().and_then(condr_core::bound_detail),
        }
    }

    fn agent_state(&self) -> (AgentState, Option<String>) {
        if let Some(problem) = &self.problem {
            return match problem.kind {
                // It waits for the person, as for an answer.
                ChatProblemKind::FolderNotTrusted => {
                    (AgentState::Blocked, Some(problem_line(problem)))
                }
                // Another of Condr's Panes tells how that conversation goes.
                ChatProblemKind::HeldElsewhere if problem.pane.is_some() => {
                    (AgentState::Idle, None)
                }
                _ => (AgentState::Error, Some(problem_line(problem))),
            };
        }
        let oldest = self.talk.requests.first();
        if let Some(entry) = oldest.and_then(|id| self.talk.conversation.entry(id)) {
            let mut detail = cut_text(&requests::detail(entry), DETAIL_BYTES).to_owned();
            if let more @ 1.. = self.talk.requests.len() - 1 {
                detail.push_str(&format!(" (+{more})"));
            }
            return (AgentState::Blocked, Some(detail));
        }
        if self.is_working() || self.is_about_to_work() {
            return (AgentState::Working, None);
        }
        match &self.failure {
            Some(failure) => (AgentState::Error, Some(failure.clone())),
            None if self.completed => (AgentState::Done, None),
            None => (AgentState::Idle, None),
        }
    }

    // What happens to it.

    /// Someone opened it, or something is due: starts its process, unless one is there or a
    /// problem has to be dealt with first.
    pub(super) fn wake(&mut self) {
        // Looking at it is using it.
        self.busy = self.now.awake;
        match self.process {
            _ if self.held => {}
            Process::Ending => self.again = true,
            Process::None if self.looking => self.again = true,
            Process::None if self.problem.is_none() => self.start(true, None),
            _ => {}
        }
    }

    /// [`Self::wake`] with someone's word that the folder is trusted.
    pub(super) fn open_trusted(&mut self, by: Sender) {
        if matches!(self.process, Process::None) {
            self.start(true, Some(by));
        }
    }

    /// Reads the conversation if it is not here, starting a process only where nothing else
    /// tells it.
    pub(super) fn load(&mut self) {
        if self.loaded || self.problem.is_some() || self.held {
            return;
        }
        match self.process {
            Process::None if !self.looking => self.start(false, None),
            Process::None | Process::Ending => self.load_again = true,
            _ => {}
        }
    }

    /// What was to begin once the process that ended had ended.
    fn begin_again(&mut self) {
        let load = std::mem::take(&mut self.load_again);
        if std::mem::take(&mut self.again) {
            self.wake();
        } else if load {
            self.load();
        }
    }

    fn start(&mut self, run: bool, consent: Option<Sender>) {
        self.generation += 1;
        self.process = Process::Starting;
        self.problem = None;
        self.loud = true;
        self.unsent_settings = Settings::default();
        self.busy = self.now.awake;
        self.consented = consent;
        let place = run.then(|| self.next_place()).flatten();
        self.at_place_of = place.as_ref().map(|(message, _)| *message);
        let until = place.map(|(_, until)| until);
        let id = uuid::Uuid::new_v4().to_string();
        let (conversation, until) = match (&self.session, &self.fork_of, until) {
            // Nothing stays.
            (.., Some(None)) | (None, None, _) => (StartFrom::New(id), None),
            (Some(session), _, until) => (StartFrom::Resume(session.clone()), until.flatten()),
            (None, Some(fork), until) => {
                let from = fork.session_id.clone();
                let title = self.title.clone();
                let until = until.flatten().unwrap_or_else(|| fork.until.clone());
                (StartFrom::Fork { from, id, title }, Some(until))
            }
        };
        for changed in [
            &mut self.mode,
            &mut self.model,
            &mut self.effort,
            &mut self.speed,
        ] {
            changed.taken = false;
        }
        self.ultracode.taken = false;
        let epoch = self.next_epoch();
        self.effects.push(Effect::Start(Box::new(Job {
            generation: self.generation,
            agent: self.agent,
            start: Start {
                directory: self.directory.clone(),
                conversation,
                until,
                load: !self.loaded,
                settings: self.settings(),
                trusted: false,
            },
            actors: self.actors.clone(),
            epoch,
            run,
            consent: self.consented.is_some(),
        })));
    }

    /// Another reading of the conversation: greater than each before it, those of an
    /// earlier Server among them.
    fn next_epoch(&mut self) -> u64 {
        self.epoch = self.now.clock.max(self.epoch + 1);
        self.epoch
    }

    pub(super) fn is_starting(&self, generation: u64) -> bool {
        self.generation == generation && matches!(self.process, Process::Starting)
    }

    /// The CLI's record was read into `talk`. Says whether starting goes on.
    pub(super) fn read(&mut self, generation: u64, talk: Talk, read: RecordRead) -> bool {
        if !self.is_starting(generation) {
            return false;
        }
        self.loud = true;
        match read {
            RecordRead::AskProcess => return true,
            RecordRead::Whole => self.adopt(talk, Found::Read),
            RecordRead::Unreadable(reason) => {
                self.unreadable = Some(reason);
                self.adopt(talk, Found::Unknown);
            }
            RecordRead::Gone => {
                self.adopt(talk, Found::Read);
                if self.recorded_in().is_some() {
                    self.start_failed(
                        generation,
                        ChatProblem::new(ChatProblemKind::ConversationGone, ""),
                    );
                    return false;
                }
            }
        }
        true
    }

    /// The conversation alone was wanted, and it is here.
    pub(super) fn read_only(&mut self, generation: u64) {
        if self.is_starting(generation) {
            self.process = Process::None;
            self.loud = true;
        }
    }

    pub(super) fn start_failed(&mut self, generation: u64, problem: ChatProblem) {
        if self.is_starting(generation) {
            self.process = Process::None;
            self.at_place_of = None;
            self.stands(problem);
        }
    }

    /// The CLI's record has the consent it lacked.
    pub(super) fn trusted(&mut self, generation: u64) {
        if self.is_starting(generation)
            && let Some(by) = self.consented.take()
        {
            self.say(MarkerKind::FolderTrusted, "", by);
        }
    }

    /// The process runs. Says whether it is still wanted.
    pub(super) fn started(&mut self, generation: u64, adapter: Box<dyn Adapter>) -> bool {
        if !self.is_starting(generation) {
            return false;
        }
        if !self.loaded {
            let epoch = self.next_epoch();
            self.loading = Some(Talk::new(epoch));
        }
        self.process = Process::Running(Running {
            adapter,
            ready: false,
            recorded: false,
            since: self.now.awake,
            heard: self.now.awake,
        });
        self.loud = true;
        let asked = self.asked_before();
        self.drive(|adapter, out| {
            adapter.take_on(asked);
            adapter.begin(out);
        });
        true
    }

    /// The Requests that outlived the process that asked them, each whole, and those of them
    /// answered since. A process that tells the conversation knows them by itself.
    fn asked_before(&self) -> Vec<Entry> {
        if !self.loaded {
            return Vec::new();
        }
        let conversation = &self.talk.conversation;
        let answered = self.unanswered.iter().map(|(request, _)| request);
        let asked = self.talk.requests.iter().chain(answered);
        asked
            .filter_map(|id| {
                let whole = conversation.whole_request(id).filter(|r| !r.blocking)?;
                Some(Entry {
                    content: EntryContent::Request(whole.clone()),
                    ..conversation.entry(id)?.clone()
                })
            })
            .collect()
    }

    /// The store has the process's PID, or could not take it: a crash would leave that
    /// process behind, so it gets no message.
    pub(super) fn recorded(&mut self, generation: u64, recorded: bool) {
        if self.generation != generation {
            return;
        }
        if let Process::Running(running) = &mut self.process {
            running.recorded = recorded;
            if !recorded {
                self.fail(ChatProblem::new(
                    ChatProblemKind::StartFailed,
                    "cannot write the Server database",
                ));
            }
        }
    }

    /// Lines the process wrote.
    pub(super) fn receive(&mut self, generation: u64, lines: Vec<serde_json::Value>) {
        for line in lines {
            if self.generation != generation {
                return;
            }
            let Process::Running(running) = &mut self.process else {
                return;
            };
            running.heard = self.now.awake;
            if self.loading.is_some() {
                running.since = self.now.awake;
            }
            for sent in &mut self.sent {
                sent.heard = true;
            }
            self.drive(|adapter, out| adapter.receive(line, out));
        }
    }

    /// Runs `act` on the process's adapter and takes what it leaves. A panic in one ends its
    /// own Chat only (ADR 0053): it unwinds under the Server's lock.
    fn drive(&mut self, act: impl FnOnce(&mut dyn Adapter, &mut Output)) {
        let Process::Running(running) = &mut self.process else {
            return;
        };
        let mut out = Output::default();
        let adapter = running.adapter.as_mut();
        let done = catch_unwind(AssertUnwindSafe(|| act(adapter, &mut out)));
        if !out.lines.is_empty() {
            self.effects.push(Effect::Write(out.lines));
        }
        for event in out.events {
            if !matches!(self.process, Process::Running(_)) {
                return;
            }
            self.event(event);
        }
        if std::mem::take(&mut self.goes_from_place) {
            self.read_again();
        }
        // The last subagent has stopped, or the Agent never had the message. Not before the
        // last event: a Turn ends first, and what goes on after it is told next.
        if !self.is_working() {
            self.interrupted = None;
        }
        if done.is_err() {
            self.fail(ChatProblem::new(
                ChatProblemKind::StartFailed,
                "the Server hit an internal error; its log has the details",
            ));
        }
    }

    fn event(&mut self, event: Event) {
        self.loud |= !matches!(event, Event::Append { .. });
        if let Some(loading) = &mut self.loading {
            match event {
                Event::Loaded => self.told(),
                Event::Ready => {
                    self.told();
                    self.ready();
                }
                Event::Problem(problem) => self.fail(problem),
                event => loading.apply(event, &self.actors, None),
            }
            return;
        }
        let now = Some(self.now.clock);
        match event {
            Event::Ready => self.ready(),
            Event::Loaded => {}
            Event::Problem(problem) => self.fail(problem),
            Event::Undelivered(id) => self.undelivered(id),
            Event::Unread(id) => {
                if let Some(index) = self.sent_index(Some(id)) {
                    self.sent[index].turn = None;
                    steer_into(&mut self.talk, id, None);
                }
            }
            Event::Background(background) => self.background = background,
            Event::NotStopped { step, why } => self.not_stopped(&step, why),
            Event::SentFor { message, request } => {
                if let Some(by) = self.actors.answers.get(&request).cloned() {
                    self.remember(message, by);
                }
            }
            Event::Session(id) => {
                // Without a message there is nothing to come back to.
                let begun =
                    !self.sent.is_empty() || self.talk.conversation.turns().next().is_some();
                if begun || self.session.is_some() {
                    self.session = Some(id.clone());
                    self.fork_of = None;
                }
                self.talk.session = Some(id);
            }
            Event::Title(title) => {
                let title = summary_line(&title);
                if !title.is_empty() {
                    self.title = Some(title);
                }
            }
            Event::Settings(settings) => self.reported(settings),
            Event::TurnStarted { id, message, at } => {
                // The Agent's own, after the one that was interrupted.
                if self.sent.is_empty() {
                    self.interrupted = None;
                }
                if self.sent_index(message).is_some() {
                    for sent in self.sent.iter_mut().filter(|sent| sent.turn.is_none()) {
                        sent.turn = Some(id.clone());
                        // What else the last Turn left unread joins this one.
                        if Some(sent.message.id) != message {
                            steer_into(&mut self.talk, sent.message.id, Some(&id));
                        }
                    }
                }
                self.at_work();
                let event = Event::TurnStarted { id, message, at };
                self.talk.apply(event, &self.actors, now);
            }
            Event::TurnEnded {
                id,
                outcome,
                detail,
                at,
                goes_on,
            } => {
                let current = self.talk.turn.as_ref() == Some(&id);
                let at = at.or(now);
                self.talk
                    .end_turn(&id, outcome, detail.clone(), at, &goes_on);
                if current {
                    self.turn_over(outcome, detail);
                }
            }
            Event::Put(entry) if self.said(&entry) => {}
            Event::Put(entry) => {
                let compacted = matches!(&entry.content, EntryContent::Marker(marker)
                    if marker.kind == MarkerKind::Compacted);
                let new = self.talk.conversation.entry(&entry.id).is_none();
                self.conversations.1 += u64::from(compacted && new);
                self.talk.apply(Event::Put(entry), &self.actors, now);
            }
            event => self.talk.apply(event, &self.actors, now),
        }
    }

    fn sent_index(&self, message: Option<MessageId>) -> Option<usize> {
        let id = message?;
        self.sent.iter().position(|sent| sent.message.id == id)
    }

    fn ready(&mut self) {
        let Process::Running(running) = &mut self.process else {
            return;
        };
        running.ready = true;
        self.problem = None;
        self.arriving = false;
        self.busy = self.now.awake;
        let unsent_settings = std::mem::take(&mut self.unsent_settings);
        if unsent_settings != Settings::default() {
            self.drive(|adapter, out| adapter.change(&unsent_settings, out));
        }
        // Where it is to go back, first what it goes back from.
        if self.at_place_of.is_none() {
            self.tell_answers();
        }
    }

    fn tell_answers(&mut self) {
        for (request, answer) in std::mem::take(&mut self.unanswered) {
            self.tell_answer(&request, &answer);
        }
    }

    /// Gives the answer to the process. The store has it from then on alone, so one no process
    /// was told of is gone with the Server, and its Request waits again.
    fn tell_answer(&mut self, request: &EntryId, answer: &RequestAnswer) {
        self.drive(|adapter, out| adapter.answer(request, answer, out));
        let by = self.actors.answers.get(request).cloned();
        self.keep_answer(request.clone(), by);
    }

    fn keep_answer(&mut self, request: EntryId, by: Option<Sender>) {
        self.effects.push(Effect::Keep(Keep::Answer(request, by)));
    }

    fn reported(&mut self, settings: Settings) {
        self.mode.follow(settings.mode.as_ref());
        self.model.follow(settings.model.as_ref());
        self.effort.follow(settings.effort.as_ref());
        self.speed.follow(settings.speed.as_ref());
        self.ultracode.follow(settings.ultracode.as_ref());
        merge(&mut self.talk.reported, settings);
    }

    /// The process told the whole conversation.
    fn told(&mut self) {
        if let Some(talk) = self.loading.take() {
            let found = if self.keeps_ids() {
                Found::Read
            } else {
                Found::Unknown
            };
            self.adopt(talk, found);
        }
    }

    /// Takes a conversation just read as this Chat's. `found` is what it says of the
    /// messages caught in between.
    fn adopt(&mut self, talk: Talk, found: Found) {
        let old = std::mem::replace(&mut self.talk, talk);
        self.loaded = true;
        let unsaid = std::mem::take(&mut self.unsaid);
        for said in last_said(&old).into_iter().chain(unsaid) {
            self.talk.conversation.put(said);
        }
        // Answered, which no process was told yet, nor so its record.
        for (request, _) in &self.unanswered {
            if let Some(entry) = old.conversation.entry(request)
                && let Some(answered) = entry.request()
            {
                let state = answered.state.clone();
                self.talk.answered(request, state, entry.ended_at);
            }
        }
        if self.talk.conversation.offer() == &Default::default() {
            let offer = old.conversation.offer().clone();
            self.talk.conversation.set_offer(offer);
        }
        let mut reported = old.reported;
        merge(&mut reported, std::mem::take(&mut self.talk.reported));
        self.talk.reported = Settings::default();
        self.reported(reported);
        match self.talk.title.take() {
            Some(title) => self.title = Some(summary_line(&title)),
            None if self.title.is_none() => {
                let first = self.talk.conversation.entries().find_map(|entry| {
                    matches!(entry.content, EntryContent::User(_)).then(|| entry.summary.clone())
                });
                self.title = first.filter(|title| !title.is_empty());
            }
            None => {}
        }
        // Where the record has no ids, its last message is all there is to go by.
        let was_sent = |next: &&Queued| {
            let last = self.last_message();
            !self.keeps_ids() && last.is_some_and(|last| may_be_told_as(&next.parts, last))
        };
        let next = self.queue.iter().next().filter(was_sent);
        let next = next.map(|next| next.id);
        let restored = self.queue.iter().filter(|queued| queued.restored);
        let restored = restored.map(|queued| queued.id);
        let had = restored.filter(|id| self.has(*id) || Some(*id) == next);
        for id in had.collect::<Vec<_>>() {
            let message = self.queue.take(id).expect("just found");
            self.catch(message);
        }
        self.resolve(found);
        self.close_the_past();
        // Nobody went on with it here, nor in a terminal, and nothing is about to.
        let conversation = &self.talk.conversation;
        if self.queued() == 0
            && self.sent.is_empty()
            && goes_on(conversation.turns(), conversation.entries()).is_some()
        {
            self.unfinished = true;
        }
        self.queue.show_again();
    }

    /// Nothing in a conversation just read is under way, whatever the record says. What it
    /// asked without waiting still stands, unless it was answered with no word to it.
    fn close_the_past(&mut self) {
        let answers = &self.actors.answers;
        self.talk.withdraw(
            |id, request| request.blocking || answers.contains_key(id),
            Some(self.now.clock),
        );
        let open = self.talk.turn.clone();
        if self.cut.is_none()
            && let Some(open) = &open
        {
            self.talk
                .end_turn(open, TurnOutcome::Unknown, None, None, &[]);
        }
        // What it left running did not outlive its process.
        let left = |entry: &Entry| open.is_none() || entry.turn != open;
        self.talk
            .conversation
            .close(left, EntryStatus::Unknown, None);
        let Some(cut) = &self.cut else {
            return;
        };
        let is_cut = |turn: &&Turn| {
            turn.id == cut.turn || cut.message.is_some() && turn.message == cut.message
        };
        let keeps_ids = self.keeps_ids();
        // Without one, nobody has gone on since.
        let reads_the_same = |turn: &&Turn| {
            let begun = || self.begun_with(&turn.id);
            let said = |said| begun().is_some_and(|told| may_be_told_as(said, told));
            !keeps_ids && cut.said.as_deref().is_none_or(said)
        };
        let turns = || self.talk.conversation.turns().rev();
        let found = turns()
            .find(is_cut)
            .or_else(|| turns().find(reads_the_same))
            .cloned();
        // It ended before the Server did, which only had not heard. A record without ids is
        // one without outcomes too.
        if keeps_ids
            && found
                .as_ref()
                .is_some_and(|turn| turn.outcome == TurnOutcome::Completed)
        {
            self.uncut();
            self.queue.run_if_nothing_waits();
            return;
        }
        if let Some(open) = open {
            let outcome = match &found {
                Some(turn) if turn.id == open => cut.outcome,
                _ => TurnOutcome::Unknown,
            };
            self.talk.end_turn(&open, outcome, None, None, &[]);
        }
        let mut turn = found.unwrap_or_else(|| Turn {
            id: cut.turn.clone(),
            message: cut.message,
            sender: cut
                .message
                .and_then(|id| self.actors.senders.get(&id).cloned()),
            started_at: None,
            ended_at: None,
            outcome: cut.outcome,
            detail: None,
            cut_by_restart: false,
        });
        turn.message = turn.message.or(cut.message);
        turn.outcome = cut.outcome;
        turn.detail.clone_from(&cut.detail);
        turn.cut_by_restart = cut.restart;
        self.talk.conversation.put_turn(turn);
    }

    /// The message a Turn began with.
    fn begun_with(&self, turn: &TurnId) -> Option<&[MessagePart]> {
        let mut entries = self.talk.conversation.entries();
        entries.find_map(|entry| match &entry.content {
            EntryContent::User(message) if entry.turn.as_ref() == Some(turn) => {
                Some(&*message.parts)
            }
            _ => None,
        })
    }

    /// The last message the Agent was sent.
    fn last_message(&self) -> Option<&[MessagePart]> {
        let mut entries = self.talk.conversation.entries().rev();
        entries.find_map(|entry| match &entry.content {
            EntryContent::User(message) if entry.parent.is_none() => Some(&*message.parts),
            _ => None,
        })
    }

    /// [`condr_core::ChatProtocol::keeps_ids`] of its Agent.
    fn keeps_ids(&self) -> bool {
        (self.agent.chat()).is_none_or(|chat| chat.protocol.keeps_ids())
    }

    /// No Turn was cut off after all.
    fn uncut(&mut self) {
        self.cut = None;
        self.failure = None;
        self.unfinished = false;
    }

    /// The Agent began on something: what the last Turn came to is past.
    fn at_work(&mut self) {
        self.completed = false;
        self.talk.suggestion.clear();
        self.wants_suggestion = false;
        self.uncut();
    }

    fn turn_over(&mut self, outcome: TurnOutcome, detail: Option<String>) {
        self.queue.steer_none();
        // The Turn had them, or the adapter said that it did not.
        let (had, sent): (Vec<_>, Vec<_>) = std::mem::take(&mut self.sent)
            .into_iter()
            .partition(|sent| sent.turn.is_some());
        self.sent = sent;
        for sent in had {
            self.delivered(sent.message);
        }
        self.drop_staged();
        let asked = self.interrupted.is_some();
        self.completed = outcome == TurnOutcome::Completed;
        self.wants_suggestion = self.completed;
        match outcome {
            TurnOutcome::Completed => {}
            // The one who interrupted paused the queue then; a message sent since let it go.
            TurnOutcome::Interrupted if asked => {}
            TurnOutcome::Interrupted => self.queue.pause(PauseReason::Interrupted),
            TurnOutcome::Failed
            | TurnOutcome::Lost
            | TurnOutcome::Unknown
            | TurnOutcome::Running => {
                self.failure = Some(detail.unwrap_or_else(|| "the Turn failed".into()));
                self.unfinished = true;
                self.queue.pause(PauseReason::TurnFailed);
            }
        }
    }

    /// Lets go of the images of messages whose Turn is over, which the CLI gives from now on.
    /// One that keeps no ids cannot tell which, so theirs stay while the conversation does.
    fn drop_staged(&mut self) {
        let keeps_ids = self.keeps_ids();
        let conversation = &self.talk.conversation;
        let gone = self.staged.extract_if(.., |(entry, _)| {
            keeps_ids || conversation.entry(entry).is_none()
        });
        let images: Vec<String> = gone.flat_map(|(_, images)| images).collect();
        if !images.is_empty() {
            self.effects.push(Effect::DropImages(images));
        }
    }

    /// The Agent has the message: its content is the CLI's to keep.
    fn delivered(&mut self, message: Queued) {
        let images = image_ids(&message.parts);
        if !images.is_empty() {
            self.staged.push((message_entry(message.id), images));
        }
        self.keep(&message, MessageState::Delivered);
    }

    /// The CLI, or its record, says that the Agent never had the message, so it is next.
    fn undelivered(&mut self, id: MessageId) {
        if let Some(index) = self.sent_index(Some(id)) {
            let sent = self.sent.remove(index);
            let replaces = sent.message.replaces.as_ref();
            // A new conversation has nothing that comes after.
            self.goes_from_place = replaces.is_some_and(|replaces| replaces.until.is_some());
            self.back_to_queue(sent.message);
        }
    }

    fn back_to_queue(&mut self, mut message: Queued) {
        let epoch = self.next_epoch();
        let conversation = &mut self.talk.conversation;
        let entry = message_entry(message.id);
        let said = conversation.entry(&entry).map(|entry| &entry.summary);
        // A Chat called after it is not while it waits, as it may be taken back.
        if said.is_some() && said == self.title.as_ref() {
            self.title = None;
        }
        conversation.remove(&entry, epoch);
        // A Turn it began is not the one its sender waits for.
        let began = |turn: &&Turn| turn.message == Some(message.id);
        let began = conversation.turns().find(began).cloned();
        if let Some(turn) = began {
            conversation.put_turn(Turn {
                message: None,
                sender: None,
                ..turn
            });
        }
        message.steer = false;
        self.keep(&message, MessageState::Queued);
        self.queue.put_back(message);
        self.loud = true;
    }

    /// The one way into the queue for a new message, whoever has it sent.
    fn enqueue(&mut self, message: Queued, place: Place) -> Result<(), Failure> {
        let message = self.queue.add(message, place)?;
        self.effects.push(kept(message, MessageState::Queued));
        self.loud = true;
        Ok(())
    }

    fn keep(&mut self, message: &Queued, state: MessageState) {
        self.effects.push(kept(message, state));
    }

    /// The Chat cannot go on until the problem is dealt with.
    fn fail(&mut self, problem: ChatProblem) {
        self.loud = true;
        // Its process waits for the word itself.
        let waits = problem.kind == ChatProblemKind::FolderNotTrusted;
        if waits && let Some(by) = self.consented.take() {
            self.say(MarkerKind::FolderTrusted, "", by);
            self.drive(|adapter, out| adapter.trust(out));
            return;
        }
        let detail = problem.message.clone();
        self.stands(problem);
        if !waits {
            let detail = Some(detail).filter(|detail| !detail.is_empty());
            self.cut_off(TurnOutcome::Lost, detail, PauseReason::ProcessLost);
            self.end();
        }
    }

    /// The process is gone, or about to be: the Turn under way ends as `outcome`, and what
    /// the process may not have taken yet is looked up once it has gone.
    fn cut_off(&mut self, outcome: TurnOutcome, detail: Option<String>, reason: PauseReason) {
        self.interrupted = None;
        let turn = self.talk.turn.clone();
        if turn.is_none() && self.sent.is_empty() {
            return;
        }
        if let Some(turn) = &turn {
            let now = Some(self.now.clock);
            self.talk.end_turn(turn, outcome, detail.clone(), now, &[]);
            self.cut = Some(Cut {
                turn: turn.clone(),
                message: self
                    .talk
                    .conversation
                    .turn(turn)
                    .and_then(|turn| turn.message),
                said: self.begun_with(turn).map(<[_]>::to_vec),
                outcome,
                detail: detail.clone(),
                restart: false,
            });
        }
        for sent in std::mem::take(&mut self.sent) {
            self.caught.push(Caught {
                message: sent.message,
                turn: sent.turn,
                outcome,
                detail: detail.clone(),
            });
        }
        self.drop_staged();
        self.completed = false;
        self.loud = true;
        // The one who interrupted paused the queue then.
        if outcome != TurnOutcome::Interrupted {
            self.failure = Some(detail.unwrap_or_else(|| "its process ended".into()));
            self.unfinished = turn.is_some();
            self.queue.pause(reason);
        }
    }

    fn end(&mut self) {
        if matches!(self.process, Process::Running(_)) {
            self.process = Process::Ending;
            self.loading = None;
            self.loud = true;
            self.effects.push(Effect::End);
        }
    }

    /// Interrupts what is under way and ends the process.
    fn stop(&mut self) {
        if self.talk.turn.is_some() || !self.sent.is_empty() {
            self.queue.pause(PauseReason::Interrupted);
        }
        self.cut_off(TurnOutcome::Interrupted, None, PauseReason::Interrupted);
        self.end();
        // One still starting finds that it is not wanted.
        if matches!(self.process, Process::Starting) {
            self.process = Process::None;
        }
        (self.again, self.load_again) = (false, false);
        self.loud = true;
    }

    /// Its folder is about to go: its process ends and none starts, until
    /// [`Self::release`] if the folder stays after all.
    pub(super) fn hold(&mut self) {
        self.stop();
        self.held = true;
    }

    pub(super) fn release(&mut self) {
        self.held = false;
        self.loud = true;
    }

    /// Which conversation may go on in a terminal now, or why none may (ADR 0115). What the
    /// Agent left running ends with its process, which `end_others` agrees to.
    pub(super) fn leaves(&self, end_others: bool) -> Result<&str, Failure> {
        let gone = "the Agent no longer has the conversation";
        let session = match self.session() {
            Some(session) if !self.is_gone() => session,
            session => {
                let why = session.map_or("nothing was said in the Chat yet", |_| gone);
                return Err(Failure::new(kind::NO_CONVERSATION, why));
            }
        };
        let why = if self.held {
            "the Chat's folder is being removed".into()
        } else if self.is_coming() {
            "the Agent is starting".into()
        } else if let queued @ 1.. = self.queued() {
            // A terminal has no queue to put them in.
            format!("messages wait in the queue ({queued}); send them or take them back first")
        } else if self.is_busy() || !self.unanswered.is_empty() {
            "the Agent is not idle".into()
        } else if self.looking || !self.caught.is_empty() {
            "it is not known yet whether the last message arrived".into()
        } else if !end_others && let Some(failure) = self.others_run() {
            return Err(failure);
        } else {
            return Ok(session);
        };
        Err(Failure::new(kind::AGENT_BUSY, why))
    }

    /// Why its process may not be ended without a word: what the Agent left running.
    fn others_run(&self) -> Option<Failure> {
        if self.background.is_empty() {
            return None;
        }
        let names = self.background.iter().map(|task| task.title.as_str());
        let all = names.collect::<Vec<_>>().join(", ");
        let mut others = cut_text(&all, DETAIL_BYTES).to_owned();
        if others != all {
            others.push('…');
        }
        let message = format!("the Agent also runs {others}, which would end");
        let failure = Failure::new(kind::OTHER_PROCESSES, message);
        Some(failure.with_detail("processes", others))
    }

    /// The conversation comes back from a terminal: what was said there, and with which model,
    /// is the CLI's to tell, and what was cut off here is past. It tells no mode, and its own
    /// might allow more than the one chosen here; nor a speed or Ultracode.
    pub(super) fn come_back(&mut self, directory: PathBuf) {
        self.directory = directory;
        self.at_work();
        self.queue.run();
        self.mode.taken = false;
        self.speed.taken = false;
        self.ultracode.taken = false;
        self.model = Changed::default();
        self.effort = Changed::default();
        self.release();
        self.take_again();
    }

    /// The process that was to go on with a terminal's conversation did not start. Says why.
    pub(super) fn handover_failed(&mut self) -> String {
        let Some(problem) = self.problem.take() else {
            return String::new();
        };
        let why = problem_line(&problem);
        self.arriving = true;
        self.stands(problem);
        why
    }

    /// What keeps the Chat from going on. While none of its processes has begun since the
    /// handover from a terminal, that is still what failed, and the way back stays; whether to
    /// trust the folder is asked all the same.
    fn stands(&mut self, problem: ChatProblem) {
        self.loud = true;
        self.problem = Some(match problem.kind {
            ChatProblemKind::FolderNotTrusted => problem,
            _ if self.arriving => {
                ChatProblem::new(ChatProblemKind::HandoverFailed, problem_line(&problem))
            }
            _ => problem,
        });
    }

    /// The process [`Self::end`] ended is gone.
    pub(super) fn ended(&mut self, generation: u64) {
        if self.generation == generation && matches!(self.process, Process::Ending) {
            self.gone();
        }
    }

    /// The process ended by itself, having last written `stderr`.
    pub(super) fn exited(&mut self, generation: u64, stderr: &str) {
        if self.generation != generation || !matches!(self.process, Process::Running(_)) {
            return;
        }
        let Process::Running(mut running) = std::mem::replace(&mut self.process, Process::None)
        else {
            unreachable!("just matched");
        };
        self.loud = true;
        self.loading = None;
        let said = catch_unwind(AssertUnwindSafe(|| running.adapter.ended(stderr))).unwrap_or(None);
        let last = stderr.lines().rev().find(|line| !line.trim().is_empty());
        let last = last.map(|line| cut_text(line.trim(), 500).to_owned());
        let problem = said.or_else(|| {
            let kind = ChatProblemKind::StartFailed;
            (!running.ready && self.problem.is_none())
                .then(|| ChatProblem::new(kind, last.clone().unwrap_or_default()))
        });
        let idle = self.talk.turn.is_none() && self.sent.is_empty();
        if problem.is_none() && running.ready && idle {
            let said = "The Agent's process ended.";
            self.put_marker(MarkerKind::ProcessLost, "", said, None);
        }
        if let Some(problem) = problem {
            self.stands(problem);
        }
        self.cut_off(TurnOutcome::Lost, last, PauseReason::ProcessLost);
        self.gone();
    }

    /// Says in the conversation who did it, which the user in an app knows already.
    fn say(&mut self, kind: MarkerKind, text: &str, by: Sender) {
        if !by.is_user_in_app() {
            self.put_marker(kind, text, &marker_summary(kind, text), Some(by));
        }
    }

    /// Whether `entry` is the CLI's own line about what [`Self::say`] said.
    fn said(&self, entry: &Entry) -> bool {
        let EntryContent::Marker(line) = &entry.content else {
            return false;
        };
        let mut entries = self.talk.conversation.entries().rev();
        let last = entries.find_map(|entry| match &entry.content {
            EntryContent::Marker(marker) if marker.kind == line.kind => Some((entry, marker)),
            _ => None,
        });
        last.is_some_and(|(said, marker)| {
            marker.by.is_some()
                && match line.kind {
                    MarkerKind::Interrupted => said.turn == entry.turn,
                    // `haiku` becomes `haiku (claude-haiku-5-5)`.
                    MarkerKind::ModelChanged => {
                        line.text.split(' ').next() == Some(marker.text.as_str())
                    }
                    _ => false,
                }
        })
    }

    fn put_marker(&mut self, kind: MarkerKind, text: &str, summary: &str, by: Option<Sender>) {
        let entry = Entry {
            id: EntryId::new(uuid::Uuid::new_v4().to_string()),
            order: 0,
            turn: self.talk.turn.clone(),
            parent: None,
            at: Some(self.now.clock),
            ended_at: Some(self.now.clock),
            status: EntryStatus::Completed,
            summary: summary.into(),
            cut: None,
            content: EntryContent::Marker(Marker {
                kind,
                text: text.into(),
                by,
            }),
        };
        if self.loaded {
            self.talk.conversation.put(entry);
        } else {
            self.unsaid.push(entry);
        }
    }

    fn gone(&mut self) {
        self.process = Process::None;
        self.leave_place();
        // What a subagent had open after its Turn.
        self.talk
            .close_all(EntryStatus::Failed, Some(self.now.clock));
        self.background.clear();
        self.stops.clear();
        self.loud = true;
        if !self.caught.is_empty() && self.loaded {
            match self.session.clone() {
                Some(session) => {
                    self.looking = true;
                    self.effects.push(Effect::LookUp { session });
                    return;
                }
                // It never said it had one.
                None => self.resolve(Found::Only(&HashSet::new())),
            }
        }
        self.begin_again();
    }

    /// What the CLI's record says of the messages caught in between: those of `ids` are in it.
    pub(super) fn looked_up(&mut self, read: &RecordRead, ids: &HashSet<MessageId>) {
        if !std::mem::take(&mut self.looking) {
            return;
        }
        self.loud = true;
        match read {
            RecordRead::Whole | RecordRead::Gone => self.resolve(Found::Only(ids)),
            RecordRead::Unreadable(_) => self.resolve(Found::Unknown),
            // Nor would the next process know them.
            RecordRead::AskProcess if !self.keeps_ids() => self.resolve(Found::Unknown),
            // The next process tells the conversation again, and those with it.
            RecordRead::AskProcess => self.loaded = false,
        }
        if *read == RecordRead::Gone && self.talk.conversation.turns().next().is_none() {
            self.session = None;
            self.talk.session = None;
        }
        self.begin_again();
    }

    /// Settles each message caught in between.
    fn resolve(&mut self, found: Found) {
        let mut again = false;
        for caught in std::mem::take(&mut self.caught) {
            let id = caught.message.id;
            let arrived = match found {
                Found::Only(ids) => Some(ids.contains(&id)),
                Found::Read => Some(self.has(id)),
                // Its own Turn is the best there is to go by.
                Found::Unknown => {
                    (caught.turn.is_some() && self.began(id) == caught.turn).then_some(true)
                }
            };
            if arrived == Some(false) {
                // Then it began no Turn to go on with, and none the restart cut off.
                if let Some(cut) = self.cut.take_if(|cut| cut.message == Some(id)) {
                    let failure = self.failure.take().filter(|_| !cut.restart);
                    self.uncut();
                    self.failure = failure;
                }
                again |= caught.message.replaces.is_some() && !matches!(found, Found::Read);
                self.back_to_queue(caught.message);
                continue;
            }
            if arrived.is_none() {
                self.keep(&caught.message, MessageState::Unconfirmed);
                self.unconfirmed.push(caught.message);
            } else {
                self.delivered(caught.message);
            }
            if caught.turn.is_none() && self.never_told(id, caught.outcome, caught.detail) {
                self.unfinished = caught.outcome != TurnOutcome::Interrupted;
            }
        }
        self.drop_staged();
        self.show_unconfirmed();
        if again {
            self.read_again();
        }
    }

    /// Puts the Turn the message was for, which ended before it was told, unless one began.
    fn never_told(&mut self, id: MessageId, outcome: TurnOutcome, detail: Option<String>) -> bool {
        let conversation = &mut self.talk.conversation;
        if conversation.turns().any(|turn| turn.message == Some(id)) {
            return false;
        }
        conversation.put_turn(Turn {
            id: TurnId::new(id.to_string()),
            message: Some(id),
            sender: self.actors.senders.get(&id).cloned(),
            started_at: None,
            ended_at: Some(self.now.clock),
            outcome,
            detail,
            cut_by_restart: false,
        });
        true
    }

    /// Whether the conversation has the message.
    fn has(&self, id: MessageId) -> bool {
        let conversation = &self.talk.conversation;
        conversation.entry(&message_entry(id)).is_some()
            || conversation.turns().any(|turn| turn.message == Some(id))
    }

    /// Puts the messages no one can tell of into the conversation, marked.
    fn show_unconfirmed(&mut self) {
        for message in &self.unconfirmed {
            let id = message_entry(message.id);
            let conversation = &mut self.talk.conversation;
            let marked = conversation.edit(&id, |entry| {
                if let EntryContent::User(message) = &mut entry.content {
                    message.unconfirmed = true;
                }
            });
            if !marked {
                let mut entry = user_entry(message, false, message.queued_at);
                if let EntryContent::User(message) = &mut entry.content {
                    message.unconfirmed = true;
                }
                conversation.put(entry);
            }
        }
    }

    /// Time passed. Its process ends once it was idle for `idle`; `None` is for ever. `seen` is
    /// whether someone looks at it.
    pub(super) fn tick(&mut self, idle: Option<Duration>, seen: bool) {
        let now = self.now.awake;
        let Process::Running(running) = &self.process else {
            return;
        };
        let past = |since: Duration, limit: Duration| now.saturating_sub(since) >= limit;
        if !running.ready {
            // One that asks about the folder waits for the person.
            if self.problem.is_none() && past(running.since, HANDSHAKE_TIMEOUT) {
                self.fail(ChatProblem::new(
                    ChatProblemKind::StartFailed,
                    format!("no answer within {} seconds", HANDSHAKE_TIMEOUT.as_secs()),
                ));
            }
            return;
        }
        if self
            .interrupted
            .is_some_and(|since| past(since, INTERRUPT_TIMEOUT))
        {
            // The queue is as the interrupt left it, or a message since.
            self.cut_off(TurnOutcome::Interrupted, None, PauseReason::Interrupted);
            self.talk
                .close_all(EntryStatus::Interrupted, Some(self.now.clock));
            self.end();
        } else if self
            .sent
            .iter()
            .any(|sent| !sent.heard && past(sent.at, RESPONSE_TIMEOUT))
        {
            let detail = format!("no response for {} seconds", RESPONSE_TIMEOUT.as_secs());
            self.cut_off(TurnOutcome::Failed, Some(detail), PauseReason::TurnFailed);
            self.end();
        } else {
            if past(running.heard, QUIET) {
                self.drive(|adapter, out| adapter.quiet(out));
            }
            if seen && !self.background.is_empty() {
                self.drive(|adapter, out| adapter.watched(out));
            }
            let late = self.stops.iter();
            let late =
                late.filter(|(_, stop)| stop.refused.is_none() && past(stop.since, STOP_TIMEOUT));
            for step in late.map(|(step, _)| step.clone()).collect::<Vec<_>>() {
                let why = format!("it did not end within {} seconds", STOP_TIMEOUT.as_secs());
                self.not_stopped(&step, why);
            }
            if self.is_busy() || !self.background.is_empty() {
                self.busy = now;
            } else if idle.is_some_and(|idle| past(self.busy, idle)) {
                self.end();
            }
        }
    }

    /// Whether its Agent is at work, or a subagent is, which over ACP may outlast its Turn.
    pub(super) fn is_working(&self) -> bool {
        self.talk.turn.is_some() || !self.sent.is_empty() || !self.talk.subagents.is_empty()
    }

    /// Whether the next message goes as soon as its process is where that goes.
    pub(super) fn is_about_to_work(&self) -> bool {
        self.has_process() && self.queue.is_due()
    }

    /// Whether its process has something to do or to wait for, apart from what it left running.
    pub(super) fn is_busy(&self) -> bool {
        self.is_working()
            || self.queued() > 0
            || self.talk.requests.iter().any(|request| {
                let entry = self.talk.conversation.entry(request);
                entry.and_then(Entry::request).is_some_and(|r| r.blocking)
            })
    }

    /// Frees the conversation of a Chat nobody looks at, which is read again when someone
    /// does.
    pub(super) fn free(&mut self) {
        let needed = self.looking
            // Nothing would read it again before that is dealt with.
            || self.problem.is_some()
            // One that outlives its process, which the state says while it is here.
            || !self.talk.requests.is_empty()
            || !matches!(self.process, Process::None);
        if self.session.is_none() || !self.loaded || needed {
            return;
        }
        self.unsaid = last_said(&self.talk);
        let epoch = self.next_epoch();
        let mut talk = Talk::new(epoch);
        talk.conversation
            .set_offer(self.talk.conversation.offer().clone());
        talk.reported = self.talk.reported.clone();
        self.talk = talk;
        self.drop_staged();
        self.loaded = false;
        self.unreadable = None;
        self.queue.show_again();
        self.loud = true;
    }

    // What someone does with it.

    /// The one way in for a message, whoever sends it. The same id again changes nothing.
    pub(super) fn send(
        &mut self,
        id: MessageId,
        parts: Vec<MessagePart>,
        steer: bool,
        sender: Sender,
    ) -> Result<(), Failure> {
        if self.knows(id) {
            return Ok(());
        }
        self.accept(id, parts, steer, None, sender)
    }

    fn accept(
        &mut self,
        id: MessageId,
        parts: Vec<MessagePart>,
        steer: bool,
        replaces: Option<Replaces>,
        sender: Sender,
    ) -> Result<(), Failure> {
        let text = plain_text(&parts);
        if text.trim().is_empty() && image_ids(&parts).is_empty() {
            return Err(Failure::new(kind::INVALID_MESSAGE, "the message is empty"));
        }
        let command = self.command(&parts, &sender);
        if command == Some(Command::Set(Settings::default())) {
            let why = "/model and /effort take a value, /fast and /effort ultracode on or off";
            return Err(Failure::new(kind::INVALID_MESSAGE, why));
        }
        if replaces.is_some() && !matches!(command, None | Some(Command::Agent)) {
            let why = "a command of Condr's cannot take a message's place";
            return Err(Failure::new(kind::INVALID_MESSAGE, why));
        }
        // A conversation that is gone takes nothing else, so this does not wait behind it.
        let place = match &command {
            Some(Command::Clear) if self.is_gone() => Place::First,
            _ if replaces.is_some() => Place::First,
            _ => Place::Last,
        };
        let message = Queued {
            steer: steer && command.is_none() && self.has_turn_ahead(),
            replaces,
            ..Queued::new(id, sender, parts, command, self.now.clock)
        };
        self.enqueue(message, place)?;
        self.retry();
        Ok(())
    }

    fn knows(&self, id: MessageId) -> bool {
        self.queue.has(id)
            || self.caught.iter().any(|caught| caught.message.id == id)
            || self.actors.senders.contains_key(&id)
    }

    /// Keeps who sent the message, and with that its id.
    fn remember(&mut self, id: MessageId, sender: Sender) {
        if self.actors.senders.insert(id, sender).is_none() {
            self.taken.push_back(id);
        }
    }

    fn is_gone(&self) -> bool {
        let gone = ChatProblemKind::ConversationGone;
        self.problem.as_ref().is_some_and(|p| p.kind == gone)
    }

    /// Lets go of a problem that may have passed, for the next start to find out.
    fn retry(&mut self) -> bool {
        let passed = self.problem.as_ref().is_some_and(|problem| {
            !matches!(
                problem.kind,
                ChatProblemKind::FolderNotTrusted | ChatProblemKind::ConversationGone
            ) && problem.pane.is_none()
        });
        if passed {
            self.problem = None;
        }
        passed
    }

    /// What Condr or the Agent runs as a command: the message starts with its name, and is
    /// not one of the Server's own, whose text comes from elsewhere.
    fn command(&self, parts: &[MessagePart], sender: &Sender) -> Option<Command> {
        if sender.origin == Origin::Server {
            return None;
        }
        let text = plain_text(parts);
        let text = text.trim();
        let (name, value) = text
            .strip_prefix('/')?
            .split_once(char::is_whitespace)
            .unwrap_or((&text[1..], ""));
        let value = value.trim();
        let commands = &self.talk.conversation.offer().commands;
        match name {
            CLEAR_COMMAND => Some(Command::Clear),
            MODEL_COMMAND | EFFORT_COMMAND => Some(Command::Set(chosen(name, value))),
            FAST_COMMAND if !commands.iter().any(|command| command.name == name) => {
                Some(Command::Set(chosen(name, value)))
            }
            _ => {
                let known = if commands.is_empty() {
                    // Before the Agent has said which it has.
                    !name.is_empty() && !name.contains('/')
                } else {
                    commands.iter().any(|command| command.name == name)
                };
                known.then_some(Command::Agent)
            }
        }
    }

    /// The message's row is in the store, or could not be written, which takes the message
    /// back: it would be lost with this Server.
    pub(super) fn written(&mut self, id: MessageId, written: bool) {
        let Some(message) = self.queue.get_mut(id) else {
            return;
        };
        if written {
            message.written = true;
        } else if !message.written {
            self.queue.take(id);
            self.effects.push(Effect::Keep(Keep::Message(id, None)));
        }
        self.queue.show_again();
        self.loud = true;
    }

    /// What its sender is told; `None` before it has gone or Clients see it wait.
    pub(super) fn sent(&self, id: MessageId) -> Option<Result<ChatSent, Failure>> {
        let mut queued = self.queue.iter().enumerate();
        if let Some((ahead, message)) = queued.find(|(_, queued)| queued.id == id) {
            return message.listed.then_some(Ok(ChatSent::Queued {
                ahead: ahead as u32,
            }));
        }
        Some(if self.knows(id) {
            Ok(ChatSent::Delivered)
        } else {
            Err(Failure::new(
                kind::MESSAGE_NOT_FOUND,
                "the message was not taken",
            ))
        })
    }

    /// Its images were read, or could not be.
    pub(super) fn prepared(
        &mut self,
        id: MessageId,
        images: Result<Vec<(String, String)>, String>,
    ) {
        let Some(message) = self.queue.get_mut(id) else {
            return;
        };
        match images {
            Ok(images) => {
                message.images = Images::Read(images);
                self.queue.show_again();
            }
            Err(error) => {
                message.images = Images::Named;
                message.steer = false;
                self.failure = Some(error);
                self.unfinished = false;
                self.completed = false;
                self.queue.pause(PauseReason::TurnFailed);
                self.loud = true;
            }
        }
    }

    pub(super) fn take_back(&mut self, id: MessageId) -> Result<Vec<MessagePart>, Failure> {
        // The Agent may be where it takes another's place already.
        let at_place = self.at_place_of == Some(id);
        if at_place && self.is_coming() {
            return Err(not_queued());
        }
        let message = self.queue.take(id).ok_or_else(not_queued)?;
        if at_place {
            // Nothing else may go there.
            self.end();
        }
        self.actors.senders.remove(&id);
        self.taken.retain(|taken| *taken != id);
        self.effects.push(Effect::Keep(Keep::Message(id, None)));
        self.loud = true;
        Ok(message.parts)
    }

    /// Sends a queued message into the Turn under way, or the one about to begin.
    pub(super) fn steer(&mut self, id: MessageId) -> Result<(), Failure> {
        let can_steer = self.can_steer();
        // The Agent has not begun on the message before it, whose Turn it then joins.
        let begins = self.talk.turn.is_none()
            && !self.sent.is_empty()
            && self.interrupted.is_none()
            && self.talk.conversation.offer().abilities.steer;
        let message = self.queue.get_mut(id).ok_or_else(not_queued)?;
        let refuse = |reason: &str| Err(Failure::new(kind::CANNOT_STEER, reason));
        if message.command.is_some() || message.replaces.is_some() {
            return refuse("a command, or what takes another's place, does not join a Turn");
        }
        if !can_steer && !begins {
            return refuse("no Turn is under way that a message can join");
        }
        message.steer = true;
        Ok(())
    }

    /// Whether a message sent now has a Turn to join: the one under way, or the one that what
    /// is before it is about to begin; none that is being stopped.
    pub(super) fn has_turn_ahead(&self) -> bool {
        let waits = self.queued() > 0 && !self.queue.is_paused();
        self.interrupted.is_none() && (self.talk.turn.is_some() || !self.sent.is_empty() || waits)
    }

    fn can_steer(&self) -> bool {
        self.talk.turn.is_some()
            && self.interrupted.is_none()
            && self.talk.conversation.offer().abilities.steer
            && self.is_ready()
    }

    fn is_ready(&self) -> bool {
        self.problem.is_none()
            && matches!(&self.process, Process::Running(running) if running.ready && running.recorded)
    }

    /// Sends a message no one can tell of once more, under a new id: a CLI that had it after
    /// all would drop the old one.
    pub(super) fn resend(&mut self, id: MessageId) -> Result<MessageId, Failure> {
        let Some(index) = self.unconfirmed.iter().position(|m| m.id == id) else {
            return Err(Failure::new(
                kind::MESSAGE_NOT_FOUND,
                "no such message is unconfirmed",
            ));
        };
        if self.queue.iter().any(|queued| queued.replaces.is_some()) {
            let why = "a message is about to take the place of one before it";
            return Err(Failure::new(kind::AGENT_BUSY, why));
        }
        let old = &self.unconfirmed[index];
        let (sender, parts) = (old.sender.clone(), old.parts.clone());
        let new = MessageId::from_uuid(uuid::Uuid::new_v4());
        let message = Queued::new(new, sender, parts, old.command.clone(), self.now.clock);
        self.enqueue(message, Place::First)?;
        let old = self.unconfirmed.remove(index);
        self.keep(&old, MessageState::Delivered);
        self.talk.conversation.edit(&message_entry(id), |entry| {
            if let EntryContent::User(message) = &mut entry.content {
                message.unconfirmed = false;
            }
        });
        self.retry();
        Ok(new)
    }

    /// Stops the Turn under way, or the subagents that go on after it, or the message that was
    /// about to go. The queue waits for a new message, or for Continue.
    pub(super) fn interrupt(&mut self, by: Sender) {
        let working = self.is_working();
        if self.interrupted.is_some() || !working && !self.is_about_to_work() {
            return;
        }
        self.completed = false;
        self.queue.pause(PauseReason::Interrupted);
        self.loud = true;
        self.say(MarkerKind::Interrupted, "", by);
        if working {
            self.interrupted = Some(self.now.awake);
            self.drive(|adapter, out| adapter.interrupt(out));
        }
    }

    /// Stops one subagent or background task, and nothing else (ADR 0121).
    pub(super) fn stop_step(&mut self, step: &EntryId, by: Sender) -> Result<(), Failure> {
        let Some(running) = self.at_work_on(step) else {
            // It ended before the word came.
            let known = self.talk.conversation.entry(step).is_some();
            let unknown = || Failure::new(kind::STEP_NOT_FOUND, "no such step is at work");
            return known.then_some(()).ok_or_else(unknown);
        };
        let title = running.title.clone();
        if !self.talk.conversation.offer().abilities.stop_steps {
            let why = format!("{} cannot stop one alone", self.agent.label());
            return Err(Failure::new(kind::NOT_STOPPED, why));
        }
        let stop = Stop {
            by,
            title,
            since: self.now.awake,
            refused: None,
        };
        let before = self.stops.insert(step.clone(), stop);
        self.loud = true;
        if before.is_none_or(|before| before.refused.is_some()) {
            self.drive(|adapter, out| adapter.stop_step(step, out));
        }
        Ok(())
    }

    /// The subagent or background task `step`.
    fn at_work_on(&self, step: &EntryId) -> Option<&RunningStep> {
        let mut steps = self.talk.subagents.iter().chain(&self.background);
        steps.find(|running| running.entry == *step)
    }

    fn not_stopped(&mut self, step: &EntryId, why: String) {
        if let Some(stop) = self.stops.get_mut(step) {
            stop.refused = Some(why);
            self.loud = true;
        }
    }

    /// Says who stopped what has ended since.
    fn settle_stops(&mut self) {
        let over = |step: &&EntryId| self.at_work_on(step).is_none();
        for step in self.stops.keys().filter(over).cloned().collect::<Vec<_>>() {
            if let Some(stop) = self.stops.remove(&step)
                && stop.refused.is_none()
            {
                self.say(MarkerKind::StepStopped, &stop.title, stop.by);
                self.loud = true;
            }
        }
    }

    /// What became of stopping `step`; `None` while its CLI has not said.
    pub(super) fn stopped(&self, step: &EntryId) -> Option<Result<(), Failure>> {
        match self.stops.get(step) {
            None => Some(Ok(())),
            Some(stop) => {
                let why = stop.refused.clone()?;
                Some(Err(Failure::new(kind::NOT_STOPPED, why)))
            }
        }
    }

    /// Its subagents and its background tasks, as its Clients see them.
    pub(super) fn steps_at_work(&self) -> (Vec<RunningStep>, Vec<RunningStep>) {
        let stopping = |step: &RunningStep| {
            let stop = self.stops.get(&step.entry);
            RunningStep {
                stopping: stop.is_some_and(|stop| stop.refused.is_none()),
                ..step.clone()
            }
        };
        let subagents = self.talk.subagents.iter().map(stopping).collect();
        (subagents, self.background.iter().map(stopping).collect())
    }

    /// Goes on after a problem, a Turn that came to nothing, or a pause, and gives the message
    /// that does.
    pub(super) fn go_on(&mut self, origin: Origin) -> Result<Option<MessageId>, Failure> {
        if let Some(problem) = &self.problem {
            let refuse = |kind, message: &str| Err(Failure::new(kind, message));
            match problem.kind {
                ChatProblemKind::FolderNotTrusted => {
                    return refuse(kind::FOLDER_NOT_TRUSTED, "its folder is not trusted yet");
                }
                ChatProblemKind::ConversationGone => {
                    return refuse(
                        kind::NOTHING_TO_CONTINUE,
                        "the Agent no longer has the conversation; /clear starts a new one",
                    );
                }
                _ => {}
            }
        }
        // One that takes a message's place goes on by itself.
        let first = self.queue.iter().next();
        let replaced = first.is_some_and(|first| first.replaces.is_some());
        let idle = self.talk.turn.is_none() && self.sent.is_empty();
        let mut with = None;
        if self.unfinished && idle && !replaced {
            let id = MessageId::from_uuid(uuid::Uuid::new_v4());
            with = Some(id);
            let sender = Sender {
                kind: SenderKind::Condr,
                name: None,
                origin,
            };
            let parts = vec![MessagePart::Text(
                "Continue from where you left off.".into(),
            )];
            let message = Queued::new(id, sender, parts, None, self.now.clock);
            self.enqueue(message, Place::First)?;
            self.unfinished = false;
            self.problem = None;
        } else if self.paused().is_some() || !self.caught.is_empty() {
            self.queue.run();
            self.problem = None;
            // Those caught in between may be for the next process to tell of.
            if !self.caught.is_empty() {
                self.wake();
            }
        } else if self.problem.take().is_some() {
            self.wake();
        } else {
            return Err(Failure::new(
                kind::NOTHING_TO_CONTINUE,
                "nothing was cut off and the queue is not paused",
            ));
        }
        self.loud = true;
        Ok(with)
    }

    /// Someone trusts the folder, which the Chat has to ask for.
    pub(super) fn trust(&mut self, by: Sender) -> Result<(), Failure> {
        let asked = ChatProblemKind::FolderNotTrusted;
        if self.problem.as_ref().is_none_or(|p| p.kind != asked) {
            return Err(Failure::new(
                kind::REQUEST_CLOSED,
                "the Chat does not ask whether to trust its folder, or no longer",
            ));
        }
        self.loud = true;
        match &mut self.process {
            Process::Running(running) => {
                running.since = self.now.awake;
                self.problem = None;
                self.say(MarkerKind::FolderTrusted, "", by);
                self.drive(|adapter, out| adapter.trust(out));
            }
            Process::None => self.start(true, Some(by)),
            Process::Starting | Process::Ending => {}
        }
        Ok(())
    }

    /// Changes what the Agent uses, for this Chat alone.
    pub(super) fn set(&mut self, settings: Settings, by: Sender) -> Result<(), Failure> {
        let modes = &self.talk.conversation.offer().modes;
        if let Some(mode) = &settings.mode
            && !modes.is_empty()
            && !modes.iter().any(|known| known.id == *mode)
        {
            let modes: Vec<&str> = modes.iter().map(|mode| mode.id.as_str()).collect();
            return Err(Failure::new(
                kind::INVALID,
                format!("no mode {mode}; it has {}", modes.join(", ")),
            ));
        }
        let offer = self.talk.conversation.offer();
        let reported = self.talk.reported.model.as_ref();
        // One just chosen, which the CLI has yet to report.
        let listed = |id: &&String| offer.models.iter().any(|known| known.id == **id);
        let chosen = self.model.value.as_ref().filter(listed);
        let model = settings.model.as_ref().or(chosen).or(reported);
        if let Some(speed) = &settings.speed
            && !self.has_speed(model, speed)
        {
            let model = model.map_or("the model", String::as_str);
            let why = format!("{model} has no speed {speed}");
            return Err(Failure::new(kind::INVALID, why));
        }
        // Whether another model has it is known once that is in use.
        let may = offer.abilities.ultracode || offer.models.is_empty() || model != reported;
        if settings.ultracode == Some(true) && !(self.abilities().ultracode && may) {
            let why = "there is no Ultracode with this Agent and model";
            return Err(Failure::new(kind::INVALID, why));
        }
        let mut had = self.talk.reported.clone();
        merge(&mut had, self.settings());
        let switch = |on: bool| if on { "on" } else { "off" }.to_owned();
        let standard = || Some(STANDARD_SPEED.to_owned());
        for (kind, had, to) in [
            (MarkerKind::ModeChanged, had.mode, settings.mode.clone()),
            (MarkerKind::ModelChanged, had.model, settings.model.clone()),
            (
                MarkerKind::EffortChanged,
                had.effort,
                settings.effort.clone(),
            ),
            (
                MarkerKind::SpeedChanged,
                had.speed.or_else(standard),
                settings.speed.clone(),
            ),
            (
                MarkerKind::UltracodeChanged,
                had.ultracode.or(Some(false)).map(switch),
                settings.ultracode.map(switch),
            ),
        ] {
            if let Some(to) = to
                && had.as_ref() != Some(&to)
            {
                self.say(kind, &to, by.clone());
            }
        }
        self.mode.set(settings.mode.clone());
        self.model.set(settings.model.clone());
        self.effort.set(settings.effort.clone());
        self.speed.set(settings.speed.clone());
        self.ultracode.set(settings.ultracode);
        self.loud = true;
        if matches!(&self.process, Process::Running(running) if running.ready) {
            self.drive(|adapter, out| adapter.change(&settings, out));
        } else {
            merge(&mut self.talk.reported, settings.clone());
            merge(&mut self.unsent_settings, settings);
        }
        Ok(())
    }

    /// Chooses another Agent, which only an empty Chat can.
    pub(super) fn set_agent(&mut self, agent: AgentKind) -> Result<(), Failure> {
        if agent == self.agent {
            return Ok(());
        }
        if !self.is_empty() {
            return Err(Failure::new(
                kind::INVALID,
                "a Chat keeps its Agent from the first message on",
            ));
        }
        self.agent = agent;
        self.mode = Changed::default();
        self.model = Changed::default();
        self.effort = Changed::default();
        self.speed = Changed::default();
        self.ultracode = Changed::default();
        self.start_over(false);
        Ok(())
    }

    /// An empty conversation, and a process of its own for it.
    fn start_over(&mut self, same_agent: bool) {
        self.end();
        // One still starting is for what was.
        if matches!(self.process, Process::Starting) {
            self.process = Process::None;
        }
        self.conversations.0 += 1;
        let epoch = self.next_epoch();
        let offer = self.talk.conversation.offer().clone();
        let mut talk = Talk::new(epoch);
        if same_agent {
            talk.conversation.set_offer(offer);
            talk.reported = self.talk.reported.clone();
        }
        self.talk = talk;
        self.session = None;
        self.fork_of = None;
        self.title = None;
        self.loaded = true;
        self.loading = None;
        self.unreadable = None;
        self.unsaid.clear();
        self.problem = None;
        self.arriving = false;
        self.unsent_settings = Settings::default();
        self.queue.show_again();
        self.loud = true;
        self.wake();
    }

    /// `/clear`: the conversation goes, the Pane, its Agent and its queue stay.
    fn clear(&mut self) {
        let mut dropped = Vec::new();
        let caught = std::mem::take(&mut self.caught).into_iter();
        for message in std::mem::take(&mut self.unconfirmed)
            .into_iter()
            .chain(caught.map(|caught| caught.message))
        {
            dropped.extend(image_ids(&message.parts));
            self.keep(&message, MessageState::Delivered);
        }
        if !dropped.is_empty() {
            self.effects.push(Effect::DropImages(dropped));
        }
        let over = self.taken.len().saturating_sub(KEPT_IDS);
        for id in self.taken.drain(..over) {
            // One that came back to the queue is still to go.
            if !self.queue.has(id) {
                self.actors.senders.remove(&id);
                self.effects.push(Effect::Keep(Keep::Message(id, None)));
            }
        }
        for id in std::mem::take(&mut self.actors.answers).into_keys() {
            self.effects.push(Effect::Keep(Keep::Answer(id, None)));
        }
        self.unanswered.clear();
        self.looking = false;
        self.at_work();
        self.cleared = self.last_ended(&self.taken);
        self.start_over(true);
        self.drop_staged();
    }

    /// Answers a Request. The first answer counts.
    pub(super) fn answer(
        &mut self,
        request: &EntryId,
        answer: RequestAnswer,
        by: Sender,
    ) -> Result<(), Failure> {
        let content = self.talk.conversation.whole_request(request);
        let Some(content) = content else {
            return Err(requests::unknown());
        };
        if !content.is_waiting() {
            return Err(Failure::new(
                kind::REQUEST_CLOSED,
                match &content.state {
                    RequestState::Answered { .. } => "it was answered already",
                    _ => "it no longer waits for an answer",
                },
            ));
        }
        let (outcome, text) = requests::check(content, &answer)?;
        let state = RequestState::Answered {
            outcome,
            by: Some(by.clone()),
            text,
        };
        self.talk.answered(request, state, Some(self.now.clock));
        self.actors.answers.insert(request.clone(), by);
        self.loud = true;
        if matches!(&self.process, Process::Running(running) if running.ready) {
            self.tell_answer(request, &answer);
        } else {
            // One that held up nothing, so its process was let go.
            self.unanswered.push((request.clone(), answer));
            self.wake();
        }
        Ok(())
    }

    /// What the Request `id` asked, in a line, and what came of it.
    pub(super) fn answered(&self, id: &EntryId) -> (String, Option<RequestOutcome>) {
        let Some(entry) = self.talk.conversation.entry(id) else {
            return (String::new(), None);
        };
        let outcome = match entry.request().map(|request| &request.state) {
            Some(RequestState::Answered { outcome, .. }) => Some(*outcome),
            _ => None,
        };
        (requests::detail(entry), outcome)
    }

    /// Another Pane has the conversation now, so this one gives way until it lets go.
    pub(super) fn give_way(&mut self, problem: ChatProblem) {
        self.stop();
        self.problem = Some(problem);
    }

    /// That Pane let go of it. What was said there is read again.
    pub(super) fn take_again(&mut self) {
        self.problem = None;
        self.loaded = self.recorded_in().is_none();
        self.loud = true;
    }

    // What it says.

    /// What became of the message a sender waits for; `None` while there is nothing to say.
    pub(super) fn waited(&self, id: MessageId) -> Option<Result<ChatWaited, Failure>> {
        match self.turn_of(id)? {
            Ok(turn) if turn.outcome == TurnOutcome::Running => {
                let requests = self.waiting_requests(&mut { REQUESTS_BYTES });
                // One interrupted is about to end.
                let blocked = self.interrupted.is_none() && !requests.is_empty();
                blocked.then_some(Ok(ChatWaited::Blocked { requests }))
            }
            Ok(turn) => Some(Ok(ChatWaited::Ended {
                turn: turn.clone(),
                answer: self.talk.answer(&turn.id),
            })),
            Err(()) => Some(Err(Failure::new(
                kind::MESSAGE_NOT_FOUND,
                "the Chat has no such message",
            ))),
        }
    }

    /// The Turn a message began or joined, or that the Chat has it no longer; `None` while
    /// that is not known yet.
    pub(super) fn turn_of(&self, id: MessageId) -> Option<Result<&Turn, ()>> {
        if let Some(turn) = self.done.iter().find(|turn| turn.message == Some(id)) {
            return Some(Ok(turn));
        }
        let conversation = &self.talk.conversation;
        // One caught in between may go back to the queue yet. Where only the next process can
        // tell, its Turn is over as far as anyone knows, if it had one.
        let asked = self.looking || matches!(self.process, Process::Ending);
        let caught = self.caught.iter().any(|caught| caught.message.id == id)
            && (asked || !conversation.turns().any(|turn| turn.message == Some(id)));
        if caught || self.queue.has(id) {
            return None;
        }
        let mut turns = conversation.turns().rev();
        let turn = turns.find(|turn| turn.message == Some(id)).or_else(|| {
            let entry = conversation.entry(&message_entry(id))?;
            conversation.turn(entry.turn.as_ref()?)
        });
        match turn {
            Some(turn) => Some(Ok(turn)),
            None if self.sent_index(Some(id)).is_some() => None,
            // It may be there once the conversation is.
            None if !self.loaded && self.knows(id) => None,
            None => Some(Err(())),
        }
    }

    /// Whether only the next process can tell what became of the message, and there is none.
    pub(super) fn awaits_process(&self, id: MessageId) -> bool {
        let none = matches!(self.process, Process::None) && !self.looking;
        none && self.caught.iter().any(|caught| caught.message.id == id)
    }

    pub(super) fn is_queued(&self, id: MessageId) -> bool {
        self.queue.has(id)
    }

    /// The Requests that wait, oldest first, each whole while `room` lasts and after that
    /// cut and marked, for [`Self::request`] to give in parts.
    pub(super) fn waiting_requests(&self, room: &mut usize) -> Vec<Entry> {
        let conversation = &self.talk.conversation;
        let waiting = self.talk.requests.iter().filter_map(|id| {
            let mut entry = conversation.entry(id)?.clone();
            let whole = conversation.whole_request(id)?;
            let size = encode_chat_request(whole).len();
            if size <= *room {
                *room -= size;
                entry.content = EntryContent::Request(whole.clone());
                entry.cut = None;
            }
            Some(entry)
        });
        waiting.collect()
    }

    pub(super) fn request(&self, id: &EntryId) -> Option<&RequestContent> {
        self.talk.conversation.whole_request(id)
    }

    /// The uploaded image behind the `index`th of a message's Entry, while it is kept.
    pub(super) fn staged_image(&self, entry: &EntryId, index: usize) -> Option<&str> {
        if let Some((_, images)) = self.staged.iter().find(|(id, _)| id == entry) {
            return images.get(index).map(String::as_str);
        }
        let messages = (self.sent.iter().map(|sent| &sent.message))
            .chain(self.caught.iter().map(|caught| &caught.message))
            .chain(&self.unconfirmed);
        let message = messages
            .into_iter()
            .find(|m| message_entry(m.id) == *entry)?;
        images(&message.parts)
            .nth(index)
            .map(|image| image.id.as_str())
    }

    /// The uploaded images its messages still need.
    pub(super) fn needed_images(&self) -> impl Iterator<Item = &str> {
        let messages = (self.queue.iter())
            .chain(self.sent.iter().map(|sent| &sent.message))
            .chain(self.caught.iter().map(|caught| &caught.message))
            .chain(&self.unconfirmed);
        messages
            .flat_map(|message| images(&message.parts).map(|image| image.id.as_str()))
            .chain(
                self.staged
                    .iter()
                    .flat_map(|(_, images)| images.iter().map(String::as_str)),
            )
    }

    // What follows from it.

    /// Does what has become due and brings what Clients see up to date.
    pub(super) fn settle(&mut self) -> Vec<Effect> {
        self.advance();
        self.settle_stops();
        if std::mem::take(&mut self.wants_suggestion) && !self.is_busy() {
            self.drive(|adapter, out| adapter.suggest(out));
        }
        if let Some(queue) = self.queue.changes() {
            self.talk.conversation.set_queue(queue);
            self.loud = true;
        }
        if self.loud {
            let state = self.state();
            self.talk.conversation.set_state(state);
        }
        let row = (self.turn_row(), self.failure_row());
        if row != self.kept {
            self.kept = row;
            self.effects.push(Effect::Keep(Keep::Turn));
        }
        std::mem::take(&mut self.effects)
    }

    fn advance(&mut self) {
        while let Some(id) = self.due() {
            if !self.has_images(id) {
                return;
            }
            self.deliver(id);
        }
    }

    /// The message that can go now, its own commands done on the way.
    fn due(&mut self) -> Option<MessageId> {
        loop {
            let can_steer = self.can_steer();
            if !can_steer && self.talk.turn.is_some() {
                self.queue.steer_none();
            }
            let next = self.queue.next(can_steer)?;
            let id = next.id;
            if can_steer && next.steer {
                return Some(id);
            }
            let own = next.command.clone().filter(|c| *c != Command::Agent);
            if next.replaces.is_some() && !self.goes_back(id) {
                return None;
            }
            if self.talk.turn.is_some() || !self.sent.is_empty() || self.interrupted.is_some() {
                return None;
            }
            if own == Some(Command::Clear) && self.is_gone() {
                self.carry_out(id, Command::Clear);
                continue;
            }
            if !self.caught.is_empty() {
                self.wake();
                return None;
            }
            if let Some(command) = own {
                self.carry_out(id, command);
                continue;
            }
            if self.is_ready() {
                return Some(id);
            }
            self.wake();
            return None;
        }
    }

    /// Whether the message's images are read, which this asks for once.
    fn has_images(&mut self, id: MessageId) -> bool {
        let message = self.queue.get_mut(id).expect("it is due");
        let named: Vec<ChatImage> = images(&message.parts).cloned().collect();
        match message.images {
            Images::Read(_) => true,
            Images::Reading => false,
            Images::Named if named.is_empty() => {
                message.images = Images::Read(Vec::new());
                true
            }
            Images::Named => {
                message.images = Images::Reading;
                self.effects.push(Effect::Prepare { id, images: named });
                false
            }
        }
    }

    /// Carries out the message that is due, one of Condr's own commands.
    fn carry_out(&mut self, id: MessageId, command: Command) {
        let message = self.queue.take(id).expect("it is due");
        self.loud = true;
        self.remember(message.id, message.sender.clone());
        self.keep(&message, MessageState::Delivered);
        let settings = match command {
            Command::Clear => {
                self.clear();
                Settings::default()
            }
            Command::Set(settings) => settings,
            Command::Agent => unreachable!("the Agent's own go to it"),
        };
        if settings != Settings::default()
            && let Err(failure) = self.set(settings, message.sender.clone())
        {
            let why = failure.message;
            self.put_marker(MarkerKind::Notice, &why, &summary_line(&why), None);
        }
        if self.done.len() >= KEPT_DONE {
            self.done.pop_front();
        }
        self.done.push_back(Turn {
            id: TurnId::new(message.id.to_string()),
            message: Some(message.id),
            sender: Some(message.sender),
            started_at: Some(self.now.clock),
            ended_at: Some(self.now.clock),
            outcome: TurnOutcome::Completed,
            detail: None,
            cut_by_restart: false,
        });
    }

    fn deliver(&mut self, id: MessageId) {
        let message = self.queue.take(id).expect("it is due");
        self.loud = true;
        if let Some(replaces) = &message.replaces {
            self.go_back(replaces);
        }
        // A message passes over what does not hold the Agent.
        let now = Some(self.now.clock);
        self.talk.withdraw(|_, request| !request.blocking, now);

        let steered = self.talk.turn.clone().filter(|_| message.steer);
        let mut entry = user_entry(&message, steered.is_some(), self.now.clock);
        entry.turn.clone_from(&steered);
        if self.title.is_none() && !entry.summary.is_empty() {
            self.title = Some(entry.summary.clone());
        }
        self.talk.conversation.put(entry);
        self.remember(message.id, message.sender.clone());
        if self.session.is_none() {
            self.session.clone_from(&self.talk.session);
        }
        self.at_work();
        self.keep(&message, MessageState::Sent);
        let parts = self.compose(&message);
        let steer = steered.is_some();
        let literal = message.sender.origin == Origin::Server;
        self.sent.push(Sent {
            message,
            turn: steered,
            at: self.now.awake,
            heard: false,
        });
        self.drive(|adapter, out| {
            let message = Message { id, parts, literal };
            adapter.send(message, steer, out);
        });
    }

    /// The message as an adapter takes it, images first.
    fn compose(&self, message: &Queued) -> Vec<Part> {
        let mut composed = Vec::new();
        if let Images::Read(images) = &message.images {
            composed.extend(images.iter().map(|(mime, base64)| Part::Image {
                mime: mime.clone(),
                base64: base64.clone(),
            }));
        }
        let from_here = |path: &Path| {
            let path = match path.strip_prefix(&self.directory) {
                Ok(inside) if !inside.as_os_str().is_empty() => inside,
                _ => path,
            };
            path.to_string_lossy().into_owned()
        };
        for part in &message.parts {
            composed.push(match part {
                MessagePart::Text(text) => Part::Text(text.clone()),
                MessagePart::Reference { path, folder } => Part::File {
                    path: from_here(&path.to_path(&self.root)),
                    folder: *folder,
                },
                MessagePart::File(path) => Part::File {
                    path: from_here(Path::new(path)),
                    folder: false,
                },
                MessagePart::Image(_) => continue,
            });
        }
        composed
    }

    pub(super) fn phase(&self) -> ChatPhase {
        match (&self.problem, &self.process) {
            (Some(problem), _) => ChatPhase::Problem(problem.clone()),
            (None, Process::Running(running)) if running.ready => ChatPhase::Ready,
            (None, Process::Starting | Process::Running(_)) => ChatPhase::Starting,
            (None, Process::None | Process::Ending) => ChatPhase::Stopped,
        }
    }

    fn state(&self) -> ChatState {
        let history = match &self.unreadable {
            Some(reason) => ChatHistory::Unreadable(reason.clone()),
            None if !self.loaded && self.talk.conversation.entries().next().is_none() => {
                ChatHistory::Loading
            }
            None if self.talk.conversation.dropped() => ChatHistory::Dropped,
            None => ChatHistory::Whole,
        };
        let Settings {
            mode,
            model,
            effort,
            speed,
            ultracode,
        } = self.talk.reported.clone();
        let (subagents, background) = self.steps_at_work();
        ChatState {
            phase: self.phase(),
            empty: self.is_empty(),
            history,
            turn: self.talk.turn.clone(),
            requests: self.talk.requests.clone(),
            mode,
            model,
            effort,
            speed,
            ultracode: ultracode.unwrap_or(false),
            context: self.talk.context,
            todo: self.talk.todo.clone(),
            subagents,
            background,
            working: self.is_working(),
            suggestion: if self.is_busy() {
                Vec::new()
            } else {
                self.talk.suggestion.clone()
            },
        }
    }
}

/// What `/model`, `/effort` or `/fast` with `value` sets; nothing where it takes no such value.
fn chosen(name: &str, value: &str) -> Settings {
    let switch = |value: &str| match value.trim() {
        "on" => Some(true),
        "off" => Some(false),
        _ => None,
    };
    let given = || Some(value.to_owned()).filter(|value| !value.is_empty());
    let mut settings = Settings::default();
    match (name, value.strip_prefix(ULTRACODE)) {
        (FAST_COMMAND, _) => {
            let speed = switch(value).map(|on| if on { FAST_SPEED } else { STANDARD_SPEED });
            settings.speed = speed.map(str::to_owned);
        }
        (EFFORT_COMMAND, Some("")) => settings.ultracode = Some(true),
        (EFFORT_COMMAND, Some(rest)) if rest.starts_with(char::is_whitespace) => {
            settings.ultracode = switch(rest);
        }
        (EFFORT_COMMAND, _) => settings.effort = given(),
        _ => settings.model = given(),
    }
    settings
}

/// Who did what since anything else was said, which no CLI records.
fn last_said(talk: &Talk) -> Vec<Entry> {
    let mut said = Vec::new();
    for entry in talk.conversation.entries().rev() {
        match &entry.content {
            EntryContent::Marker(marker) if marker.by.is_some() => said.push(entry.clone()),
            EntryContent::Marker(_) => {}
            _ => break,
        }
    }
    said.reverse();
    said
}

/// What the store keeps of the message.
fn kept(message: &Queued, state: MessageState) -> Effect {
    let row = MessageRow {
        state,
        position: message.position,
        queued_at: message.queued_at,
        sender: message.sender.clone(),
        parts: (state != MessageState::Delivered).then(|| message.parts.clone()),
        replaces: (message.replaces.clone()).filter(|_| state != MessageState::Delivered),
    };
    Effect::Keep(Keep::Message(message.id, Some(row)))
}

fn not_queued() -> Failure {
    Failure::new(
        kind::MESSAGE_NOT_FOUND,
        "the message is not in the queue; it may have been delivered",
    )
}

/// The message as an Entry of the conversation, whose images are its own by number, since
/// the CLI's record keeps them and not their names.
fn user_entry(message: &Queued, steered: bool, at: u64) -> Entry {
    let id = message_entry(message.id);
    let mut index = 0;
    let parts = message.parts.iter().map(|part| match part {
        MessagePart::Image(image) => {
            let renamed = ChatImage {
                id: format!("{id}:{index}"),
                ..image.clone()
            };
            index += 1;
            MessagePart::Image(renamed)
        }
        part => part.clone(),
    });
    let parts = parts.collect();
    Entry {
        order: 0,
        turn: None,
        parent: None,
        at: Some(at),
        ended_at: Some(at),
        status: EntryStatus::Completed,
        summary: summary_line(&said_in(&plain_text(&message.parts))),
        cut: None,
        content: EntryContent::User(UserMessage {
            id: Some(message.id),
            sender: Some(message.sender.clone()),
            parts,
            steered,
            unconfirmed: false,
        }),
        id,
    }
}

/// Shows the message in the Turn it was steered into, or in none: it is to begin the next.
fn steer_into(talk: &mut Talk, message: MessageId, turn: Option<&TurnId>) {
    talk.conversation.edit(&message_entry(message), |entry| {
        entry.turn = turn.cloned();
        if let EntryContent::User(message) = &mut entry.content {
            message.steered = turn.is_some();
        }
    });
}

/// Whether a CLI that keeps no ids may tell the message `said` as `told`. One with files it
/// tells in an order and a form of its own, so each of its texts is looked for, or the files'
/// names where it has none.
fn may_be_told_as(said: &[MessagePart], told: &[MessagePart]) -> bool {
    let told = plain_text(told);
    let mut texts = Vec::new();
    let mut names = Vec::new();
    for part in said {
        match part {
            MessagePart::Text(text) => texts.push(text.trim()),
            MessagePart::Reference { path, .. } => names.push(path.file_name().unwrap_or_default()),
            MessagePart::File(path) => {
                let name = Path::new(path).file_name().and_then(OsStr::to_str);
                names.push(name.unwrap_or_default());
            }
            MessagePart::Image(_) => {}
        }
    }
    if names.is_empty() {
        return told.trim() == plain_text(said).trim();
    }
    texts.retain(|text| !text.is_empty());
    let sought = if texts.is_empty() { names } else { texts };
    sought.iter().all(|part| told.contains(part))
}

/// What a list of Agents says of the problem.
fn problem_line(problem: &ChatProblem) -> String {
    if !problem.message.is_empty() {
        return problem.message.clone();
    }
    match problem.kind {
        ChatProblemKind::FolderNotTrusted => "folder not trusted",
        ChatProblemKind::NotInstalled => "not installed",
        ChatProblemKind::NotSignedIn => "not signed in",
        ChatProblemKind::TooOld => "too old",
        ChatProblemKind::HeldElsewhere => "open elsewhere",
        ChatProblemKind::ConversationGone => "the conversation is gone",
        ChatProblemKind::StartFailed | ChatProblemKind::HandoverFailed => "did not start",
    }
    .into()
}

fn images(parts: &[MessagePart]) -> impl Iterator<Item = &ChatImage> {
    parts.iter().filter_map(|part| match part {
        MessagePart::Image(image) => Some(image),
        _ => None,
    })
}

fn image_ids(parts: &[MessagePart]) -> Vec<String> {
    images(parts).map(|image| image.id.clone()).collect()
}

#[cfg(test)]
mod tests;
