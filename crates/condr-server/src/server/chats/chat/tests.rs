mod back;

use super::super::adapter::StartFrom as Which;
use super::super::fake::FakeAdapter;
use super::*;
use condr_core::chat::{
    ChatChoice, ChatCommand, ChatModel, ChatOffer, MAX_QUEUED_MESSAGES, QueuedMessage,
    RequestOutcome, TurnOutcome,
};
use serde_json::{Value, json};

/// A Chat with a process of the tests' own, which does what the Server does with the effects
/// and keeps what it saw. The store answers at once unless `store` is off.
struct Rig {
    chat: Chat,
    /// What the process was told, the handshake's line left out.
    told: Vec<Value>,
    jobs: Vec<Job>,
    ends: usize,
    look_ups: usize,
    /// How often the process was asked what may come next.
    suggests: usize,
    rows: std::collections::HashMap<MessageId, MessageRow>,
    /// The Requests the store says were answered.
    answers: Vec<EntryId>,
    /// Why the last Turn failed, as the store has it.
    failure: Option<String>,
    dropped: Vec<String>,
    asked: Vec<MessageId>,
    store: bool,
}

fn content(agent: AgentKind, session: Option<&str>) -> ChatContent {
    ChatContent {
        agent,
        directory: "/work/api".into(),
        session_id: session.map(Into::into),
        title: None,
        mode: None,
        model: None,
        effort: None,
        speed: None,
        ultracode: None,
        fork_of: None,
    }
}

impl Rig {
    fn new(session: Option<&str>) -> Self {
        Self::of(AgentKind::Claude, session)
    }

    fn of(agent: AgentKind, session: Option<&str>) -> Self {
        let now = Now {
            awake: Duration::ZERO,
            clock: 1_000,
        };
        Self {
            chat: Chat::new(&content(agent, session), "/work".into(), now),
            told: Vec::new(),
            jobs: Vec::new(),
            ends: 0,
            look_ups: 0,
            suggests: 0,
            rows: Default::default(),
            answers: Vec::new(),
            failure: None,
            dropped: Vec::new(),
            asked: Vec::new(),
            store: true,
        }
    }

    /// One whose process has shaken hands.
    fn running() -> Self {
        Self::running_of(AgentKind::Claude)
    }

    fn running_of(agent: AgentKind) -> Self {
        let mut rig = Self::of(agent, None);
        rig.chat.wake();
        rig.start();
        rig.say(json!({"type": "session", "id": "s1"}));
        rig.say(json!({"type": "offer"}));
        rig.say(json!({"type": "ready"}));
        rig
    }

    fn settle(&mut self) {
        loop {
            let effects = self.chat.settle();
            if effects.is_empty() {
                return;
            }
            for effect in effects {
                match effect {
                    Effect::Start(job) => self.jobs.push(*job),
                    Effect::Write(lines) => self.told.extend(
                        lines
                            .iter()
                            .map(|line| serde_json::from_str::<Value>(line).unwrap())
                            .filter(|line| match line["type"].as_str() {
                                Some("suggest") => {
                                    self.suggests += 1;
                                    false
                                }
                                kind => kind != Some("hello"),
                            }),
                    ),
                    Effect::End => self.ends += 1,
                    Effect::LookUp { .. } => self.look_ups += 1,
                    Effect::Prepare { id, .. } => self.asked.push(id),
                    Effect::Keep(Keep::Message(id, Some(row))) => {
                        self.rows.insert(id, row);
                        self.chat.written(id, self.store);
                    }
                    Effect::Keep(Keep::Message(id, None)) => {
                        self.rows.remove(&id);
                    }
                    Effect::Keep(Keep::Answer(id, Some(_))) => self.answers.push(id),
                    Effect::Keep(Keep::Turn) => self.failure = self.chat.failure_row(),
                    Effect::Keep(_) => {}
                    Effect::DropImages(images) => self.dropped.extend(images),
                }
            }
        }
    }

    /// Runs the last job's process, its conversation read as `events` where it asks.
    fn start_with(&mut self, events: Vec<Event>, read: RecordRead) {
        self.settle();
        let job = self.jobs.pop().expect("a start was asked for");
        if job.start.load {
            let mut talk = Talk::new(job.epoch);
            for event in events {
                talk.apply(event, &job.actors, None);
            }
            if !self.chat.read(job.generation, talk, read) {
                return self.settle();
            }
        }
        let adapter = Box::new(FakeAdapter::new(job.start));
        assert!(self.chat.started(job.generation, adapter));
        self.chat.recorded(job.generation, true);
        self.settle();
    }

    fn start(&mut self) {
        self.start_with(Vec::new(), RecordRead::Whole);
    }

    fn say(&mut self, line: Value) {
        self.chat.receive(self.chat.generation(), vec![line]);
        self.settle();
    }

    fn after(&mut self, seconds: u64) {
        self.chat.now.awake += Duration::from_secs(seconds);
        self.chat.tick(Some(Duration::from_secs(3600)), false);
        self.settle();
    }

    fn send(&mut self, id: u128, text: &str) -> Result<(), Failure> {
        self.send_parts(id, vec![MessagePart::Text(text.into())], false)
    }

    fn send_parts(
        &mut self,
        id: u128,
        parts: Vec<MessagePart>,
        steer: bool,
    ) -> Result<(), Failure> {
        let sent = self
            .chat
            .send(MessageId::from_u128(id), parts, steer, user());
        self.settle();
        sent
    }

    /// The process begins the message's Turn, named as the message.
    fn begin(&mut self, id: u128) {
        let message = MessageId::from_u128(id).to_string();
        self.say(json!({"type": "started", "turn": format!("t{id}"), "message": message}));
    }

    fn finish(&mut self, id: u128, outcome: &str) {
        self.say(json!({"type": "ended", "turn": format!("t{id}"), "outcome": outcome}));
    }

    /// The messages the process was given, by their text.
    fn given(&self) -> Vec<&str> {
        let messages = self.told.iter().filter(|line| line["type"] == "message");
        messages
            .map(|line| line["text"].as_str().unwrap())
            .collect()
    }

    /// The conversation's own lines: what, how, and who did it.
    fn said(&self) -> Vec<String> {
        let entries = self.chat.talk.conversation.entries();
        let markers = entries.filter_map(|entry| match &entry.content {
            EntryContent::Marker(marker) => Some(marker),
            _ => None,
        });
        let said = markers.map(|marker| {
            let by = marker.by.as_ref().and_then(|by| by.name.as_deref());
            format!("{:?} {} {}", marker.kind, marker.text, by.unwrap_or("-"))
        });
        said.collect()
    }

    fn state(&self) -> (AgentState, Option<String>) {
        let snapshot = self.chat.snapshot();
        (snapshot.state, snapshot.detail)
    }

    fn turn(&self, id: u128) -> &Turn {
        let turns = &mut self.chat.talk.conversation.turns();
        let id = Some(MessageId::from_u128(id));
        turns.find(|turn| turn.message == id).unwrap()
    }
}

fn user() -> Sender {
    Sender {
        kind: SenderKind::User,
        name: None,
        origin: Origin::Desktop,
    }
}

fn agent(name: &str) -> Sender {
    Sender {
        kind: SenderKind::Agent,
        name: Some(name.into()),
        origin: Origin::Cli,
    }
}

fn image(id: &str) -> MessagePart {
    MessagePart::Image(ChatImage {
        id: id.into(),
        mime: "image/png".into(),
        name: None,
        bytes: 3,
    })
}

fn kind_of<T>(result: Result<T, Failure>) -> String {
    result.err().expect("it was refused").kind
}

#[test]
fn each_queued_message_is_a_turn_of_its_own_in_the_order_they_came() {
    let mut rig = Rig::running();
    for (id, text) in [(1, "one"), (2, "two"), (3, "three")] {
        rig.send(id, text).unwrap();
    }
    assert_eq!(rig.given(), ["one"]);
    let sent = |rig: &Rig, id| rig.chat.sent(MessageId::from_u128(id)).unwrap().unwrap();
    assert_eq!(sent(&rig, 1), ChatSent::Delivered);
    assert_eq!(sent(&rig, 3), ChatSent::Queued { ahead: 1 });
    // The Turn's end lets the next go, and nothing before it does.
    rig.begin(1);
    assert_eq!(rig.given(), ["one"]);
    rig.finish(1, "completed");
    assert_eq!(rig.given(), ["one", "two"]);
    rig.begin(2);
    rig.finish(2, "completed");
    assert_eq!(rig.given(), ["one", "two", "three"]);
}

#[test]
fn a_message_sent_twice_under_one_id_goes_once() {
    let mut rig = Rig::running();
    rig.send(1, "one").unwrap();
    rig.send(2, "two").unwrap();
    rig.send(2, "two").unwrap();
    assert_eq!(rig.chat.queued(), 1);
    rig.begin(1);
    rig.finish(1, "completed");
    rig.send(1, "one").unwrap();
    rig.begin(2);
    rig.finish(2, "completed");
    rig.send(2, "two").unwrap();
    assert_eq!(rig.given(), ["one", "two"]);
    assert_eq!(rig.chat.queued(), 0);
}

#[test]
fn a_full_queue_refuses_the_next_message() {
    let mut rig = Rig::new(None);
    for id in 0..MAX_QUEUED_MESSAGES as u128 {
        rig.send(id, "more").unwrap();
    }
    let refused = rig.send(1_000, "too much");
    assert_eq!(kind_of(refused), kind::QUEUE_FULL);
    assert_eq!(rig.chat.queued(), MAX_QUEUED_MESSAGES);
}

#[test]
fn a_message_the_store_could_not_keep_is_not_taken() {
    let mut rig = Rig::running();
    rig.store = false;
    rig.send(1, "one").unwrap();
    assert!(rig.given().is_empty());
    let sent = rig.chat.sent(MessageId::from_u128(1)).unwrap();
    assert_eq!(kind_of(sent), kind::MESSAGE_NOT_FOUND);
}

#[test]
fn nothing_is_sent_before_the_store_has_the_process() {
    let mut rig = Rig::new(None);
    rig.send(1, "one").unwrap();
    let job = rig.jobs.pop().unwrap();
    let adapter = Box::new(FakeAdapter::new(job.start));
    rig.chat.started(job.generation, adapter);
    rig.say(json!({"type": "ready"}));
    assert!(rig.given().is_empty());
    rig.chat.recorded(job.generation, true);
    rig.settle();
    assert_eq!(rig.given(), ["one"]);
}

#[test]
fn an_interrupt_pauses_the_queue_until_a_message_or_continue() {
    let mut rig = Rig::running();
    rig.send(1, "one").unwrap();
    rig.begin(1);
    rig.send(2, "two").unwrap();
    rig.chat.interrupt(user());
    rig.settle();
    assert_eq!(rig.told.last().unwrap()["type"], "interrupt");
    rig.finish(1, "interrupted");
    assert_eq!(rig.chat.paused(), Some(PauseReason::Interrupted));
    assert_eq!(rig.state(), (AgentState::Idle, None));
    assert_eq!(rig.given(), ["one"]);
    // A new message lets it run from its front.
    rig.send(3, "three").unwrap();
    assert_eq!(rig.given(), ["one", "two"]);

    rig.begin(2);
    rig.chat.interrupt(user());
    rig.settle();
    rig.finish(2, "interrupted");
    // Nothing was cut off, so Continue adds nothing of its own.
    rig.chat.go_on(Origin::Desktop).unwrap();
    rig.settle();
    assert_eq!(rig.given(), ["one", "two", "three"]);
    rig.begin(3);
    rig.finish(3, "completed");
    let nothing = rig.chat.go_on(Origin::Desktop);
    assert_eq!(kind_of(nothing), kind::NOTHING_TO_CONTINUE);
}

/// The state of its Agent is Working then too.
#[test]
fn an_interrupt_before_the_process_is_ready_keeps_the_message_in_the_queue() {
    let mut rig = Rig::new(None);
    rig.send(1, "one").unwrap();
    assert_eq!(rig.state(), (AgentState::Working, None));
    rig.chat.interrupt(agent("dev-1"));
    rig.start();
    rig.say(json!({"type": "ready"}));
    assert!(rig.told.is_empty(), "{:?}", rig.told);
    assert_eq!(rig.chat.paused(), Some(PauseReason::Interrupted));
    assert_eq!(rig.state(), (AgentState::Idle, None));
    assert_eq!(rig.said(), ["Interrupted  dev-1"]);
    // There was no Turn that would have to end within ten seconds.
    rig.after(11);
    assert_eq!(rig.ends, 0);
    rig.chat.go_on(Origin::Desktop).unwrap();
    rig.settle();
    assert_eq!(rig.given(), ["one"]);

    let mut idle = Rig::running();
    idle.chat.interrupt(agent("dev-1"));
    assert_eq!((idle.chat.paused(), idle.said().len()), (None, 0));
}

#[test]
fn an_interrupt_not_obeyed_in_time_ends_the_process() {
    let mut rig = Rig::running();
    rig.send(1, "one").unwrap();
    rig.begin(1);
    rig.chat.interrupt(user());
    rig.after(9);
    assert_eq!(rig.ends, 0);
    rig.after(1);
    assert_eq!(rig.ends, 1);
    assert_eq!(rig.turn(1).outcome, TurnOutcome::Interrupted);
    assert_eq!(rig.state(), (AgentState::Idle, None));
}

#[test]
fn a_message_sent_after_an_interrupt_not_obeyed_goes_to_the_next_process() {
    let had = HashSet::from([MessageId::from_u128(1)]);
    // The second's record has no ids to say so.
    for (agent, read, had) in [
        (AgentKind::Claude, RecordRead::Whole, had),
        (AgentKind::OpenCode, RecordRead::AskProcess, HashSet::new()),
    ] {
        let mut rig = Rig::running_of(agent);
        rig.send(1, "one").unwrap();
        rig.begin(1);
        rig.chat.interrupt(user());
        rig.send(2, "two").unwrap();
        rig.after(10);
        assert_eq!(rig.ends, 1);
        assert_eq!(rig.chat.paused(), None, "the message let the queue run");
        rig.chat.ended(rig.chat.generation());
        rig.chat.looked_up(&read, &had);
        rig.start();
        rig.say(json!({"type": "ready"}));
        assert_eq!(rig.given(), ["one", "two"]);
    }
}

#[test]
fn a_failed_turn_pauses_the_queue_and_continue_asks_the_agent_to_go_on() {
    let mut rig = Rig::running();
    rig.send(1, "one").unwrap();
    rig.begin(1);
    rig.send(2, "two").unwrap();
    rig.say(json!({"type": "ended", "turn": "t1", "outcome": "failed", "detail": "no quota"}));
    assert_eq!(rig.state(), (AgentState::Error, Some("no quota".into())));
    assert_eq!(rig.chat.paused(), Some(PauseReason::TurnFailed));
    rig.chat.go_on(Origin::Phone).unwrap();
    rig.settle();
    assert_eq!(
        rig.given(),
        ["one", "Continue from where you left off."],
        "the queue follows that Turn"
    );
    let entries = &mut rig.chat.talk.conversation.entries();
    let EntryContent::User(message) = &entries.next_back().unwrap().content else {
        panic!("Condr's own message is in the conversation");
    };
    assert_eq!(message.sender.as_ref().unwrap().kind, SenderKind::Condr);
}

#[test]
fn continue_adds_nothing_to_a_full_queue_and_changes_nothing() {
    let mut rig = Rig::running();
    rig.send(1_000, "one").unwrap();
    rig.begin(1_000);
    for id in 0..MAX_QUEUED_MESSAGES as u128 {
        rig.send(id, "more").unwrap();
    }
    rig.finish(1_000, "failed");
    assert_eq!(kind_of(rig.chat.go_on(Origin::Desktop)), kind::QUEUE_FULL);
    rig.settle();
    assert_eq!(rig.chat.queued(), MAX_QUEUED_MESSAGES);
    assert_eq!(rig.chat.paused(), Some(PauseReason::TurnFailed));
    assert_eq!(rig.given(), ["one"]);
    // With room again it asks the Agent to go on, as it would have.
    rig.chat.take_back(MessageId::from_u128(0)).unwrap();
    rig.chat.go_on(Origin::Desktop).unwrap();
    rig.settle();
    assert_eq!(rig.given(), ["one", "Continue from where you left off."]);
}

#[test]
fn a_steered_message_joins_the_turn_and_a_command_never_does() {
    let mut rig = Rig::running();
    rig.send(1, "one").unwrap();
    rig.begin(1);
    let text = |text: &str| vec![MessagePart::Text(text.into())];
    rig.send_parts(2, text("and this"), true).unwrap();
    assert_eq!(rig.told.last().unwrap()["steer"], true);
    // It began no Turn, and is waited for as the one it joined.
    rig.send_parts(3, text("/compact"), true).unwrap();
    rig.send(4, "later").unwrap();
    assert_eq!(rig.given(), ["one", "and this"]);
    let refused = rig.chat.steer(MessageId::from_u128(3));
    assert_eq!(kind_of(refused), kind::CANNOT_STEER);
    rig.chat.steer(MessageId::from_u128(4)).unwrap();
    rig.settle();
    assert_eq!(rig.given(), ["one", "and this", "later"]);
    rig.finish(1, "completed");
    assert_eq!(rig.given(), ["one", "and this", "later", "/compact"]);
    assert_eq!(rig.told.last().unwrap()["steer"], false);
    let waited = rig.chat.waited(MessageId::from_u128(2)).unwrap().unwrap();
    assert!(matches!(waited, ChatWaited::Ended { turn, .. } if turn.id.as_str() == "t1"));
    let refused = rig.chat.steer(MessageId::from_u128(2));
    assert_eq!(kind_of(refused), kind::MESSAGE_NOT_FOUND);
}

#[test]
fn a_steered_message_joins_the_turn_that_the_one_before_it_is_about_to_begin() {
    let text = |text: &str| vec![MessagePart::Text(text.into())];
    // Its process is still starting, then the Agent has the first and has not begun on it.
    let mut rig = Rig::of(AgentKind::Claude, None);
    rig.send(1, "one").unwrap();
    rig.send_parts(2, text("and this"), true).unwrap();
    rig.start();
    rig.say(json!({"type": "session", "id": "s1"}));
    rig.say(json!({"type": "offer"}));
    rig.say(json!({"type": "ready"}));
    rig.send_parts(3, text("and that"), true).unwrap();
    rig.send(4, "later").unwrap();
    rig.send(5, "now").unwrap();
    rig.chat.steer(MessageId::from_u128(5)).unwrap();
    rig.settle();
    assert_eq!(rig.given(), ["one"]);
    rig.begin(1);
    assert_eq!(rig.given(), ["one", "and this", "and that", "now"]);
    rig.finish(1, "completed");
    assert_eq!(rig.told.last().unwrap()["steer"], false);
    rig.begin(4);
    rig.finish(4, "completed");

    // With nothing before it, it begins a Turn, and one that is stopped has none to join.
    rig.send_parts(6, text("alone"), true).unwrap();
    assert_eq!(rig.told.last().unwrap()["steer"], false);
    rig.send_parts(7, text("stopped"), true).unwrap();
    rig.chat.interrupt(user());
    rig.settle();
    rig.begin(6);
    rig.finish(6, "interrupted");
    assert_eq!(rig.given().last(), Some(&"alone"));
    assert!(rig.chat.is_queued(MessageId::from_u128(7)));
}

#[test]
fn a_steered_message_the_agent_never_read_is_next_in_the_queue() {
    let mut rig = Rig::running();
    rig.send(1, "one").unwrap();
    rig.begin(1);
    rig.send(2, "after").unwrap();
    rig.send_parts(3, vec![MessagePart::Text("steer".into())], true)
        .unwrap();
    rig.chat.interrupt(user());
    let id = MessageId::from_u128(3).to_string();
    rig.say(json!({"type": "undelivered", "message": id}));
    rig.finish(1, "interrupted");
    assert_eq!(rig.chat.queued(), 2);
    assert!(rig.chat.is_queued(MessageId::from_u128(3)));
    let shown = rig
        .chat
        .talk
        .conversation
        .entry(&message_entry(MessageId::from_u128(3)));
    assert!(
        shown.is_none(),
        "it is in the queue and not in the conversation"
    );
}

#[test]
fn a_steered_message_the_ended_turn_never_had_is_a_turn_of_its_own() {
    let mut rig = Rig::running();
    let id = MessageId::from_u128;
    rig.send(1, "one").unwrap();
    rig.begin(1);
    for (id, text) in [(2, "and this"), (3, "and that")] {
        rig.send_parts(id, vec![MessagePart::Text(text.into())], true)
            .unwrap();
    }
    rig.send(4, "later").unwrap();
    for unread in [2, 3] {
        rig.say(json!({"type": "unread", "message": id(unread).to_string()}));
    }
    rig.finish(1, "completed");
    // The Agent has them and is about to begin: nothing else goes, and the end of the Turn
    // before is not theirs.
    assert_eq!(rig.given(), ["one", "and this", "and that"]);
    assert_eq!(rig.state(), (AgentState::Working, None));
    assert!(rig.chat.waited(id(2)).is_none());
    assert!(rig.chat.waited(id(3)).is_none());

    rig.begin(2);
    rig.say(json!({"type": "says", "id": "a", "turn": "t2", "text": "Done."}));
    rig.finish(2, "completed");
    for message in [2, 3] {
        let waited = rig.chat.waited(id(message)).unwrap().unwrap();
        assert!(matches!(waited, ChatWaited::Ended { turn, .. } if turn.id.as_str() == "t2"));
        assert_eq!(rig.rows[&id(message)].state, MessageState::Delivered);
    }
    let steered = |message| {
        let entry = rig
            .chat
            .talk
            .conversation
            .entry(&message_entry(id(message)));
        let EntryContent::User(message) = &entry.unwrap().content else {
            panic!("a message's own Entry");
        };
        message.steered
    };
    assert_eq!((steered(2), steered(3)), (false, true));
    assert_eq!(rig.given(), ["one", "and this", "and that", "later"]);
}

#[test]
fn a_message_taken_back_comes_back_whole_and_a_delivered_one_does_not() {
    let mut rig = Rig::running();
    rig.send(1, "one").unwrap();
    let parts = vec![MessagePart::Text("x".repeat(100_000)), image("up")];
    rig.send_parts(2, parts.clone(), false).unwrap();
    let QueuedMessage { cut, .. } = &rig.chat.talk.conversation.queue().messages[0];
    assert!(cut, "a Client is shown a part of it");
    assert_eq!(rig.chat.take_back(MessageId::from_u128(2)).unwrap(), parts);
    rig.settle();
    assert!(!rig.rows.contains_key(&MessageId::from_u128(2)));
    let refused = rig.chat.take_back(MessageId::from_u128(1));
    assert_eq!(kind_of(refused), kind::MESSAGE_NOT_FOUND);
}

#[test]
fn images_go_before_the_text_and_their_files_go_once_the_turn_has_ended() {
    let mut rig = Rig::running();
    let parts = vec![MessagePart::Text("look".into()), image("up")];
    rig.send_parts(1, parts, false).unwrap();
    // Nothing goes before they are read, which is asked for once.
    rig.send(2, "next").unwrap();
    assert_eq!(rig.asked, [MessageId::from_u128(1)]);
    assert!(rig.given().is_empty());
    let read = vec![("image/png".to_owned(), "YWJj".to_owned())];
    rig.chat.prepared(MessageId::from_u128(1), Ok(read));
    rig.settle();
    // `images` counts those before the first text.
    assert_eq!(rig.told.last().unwrap()["images"], 1);
    let entry = message_entry(MessageId::from_u128(1));
    assert_eq!(rig.chat.staged_image(&entry, 0), Some("up"));
    let shown = rig.chat.talk.conversation.entry(&entry).unwrap();
    let EntryContent::User(message) = &shown.content else {
        unreachable!()
    };
    assert!(
        matches!(&message.parts[1], MessagePart::Image(image) if image.id == format!("{entry}:0"))
    );
    rig.begin(1);
    assert!(rig.dropped.is_empty());
    rig.finish(1, "completed");
    assert_eq!(rig.dropped, ["up"]);
}

#[test]
fn clients_never_see_a_message_wait_that_goes_at_once() {
    let mut rig = Rig::running();
    let [one, two] = [1, 2].map(MessageId::from_u128);
    let send = |rig: &mut Rig, id| {
        let parts = vec![MessagePart::Text("look".into()), image("up")];
        rig.chat.send(id, parts, false, user()).unwrap();
        // Its row is on its way to the store.
        rig.chat.settle();
    };
    let written = |rig: &mut Rig, id| {
        rig.chat.written(id, true);
        rig.settle();
    };
    let read = |rig: &mut Rig, id| {
        let read = vec![("image/png".to_owned(), "YWJj".to_owned())];
        rig.chat.prepared(id, Ok(read));
        rig.settle();
    };
    let waits = |rig: &Rig| {
        let queue = rig.chat.talk.conversation.queue().messages.iter();
        queue.map(|message| message.id).collect::<Vec<_>>()
    };
    let sent = |rig: &Rig, id| rig.chat.sent(id).map(Result::unwrap);
    send(&mut rig, one);
    assert_eq!((waits(&rig), sent(&rig, one)), (vec![], None));
    written(&mut rig, one);
    assert_eq!(rig.asked, [one]);
    assert_eq!((waits(&rig), sent(&rig, one)), (vec![], None));
    read(&mut rig, one);
    assert_eq!(rig.given(), ["look"]);
    let delivered = Some(ChatSent::Delivered);
    assert_eq!((waits(&rig), sent(&rig, one)), (vec![], delivered));

    // One that waits for the Turn is seen from then until it goes.
    send(&mut rig, two);
    assert_eq!((waits(&rig), sent(&rig, two)), (vec![], None));
    written(&mut rig, two);
    let queued = Some(ChatSent::Queued { ahead: 0 });
    assert_eq!((waits(&rig), sent(&rig, two)), (vec![two], queued));
    rig.begin(1);
    rig.finish(1, "completed");
    assert_eq!(rig.asked, [one, two]);
    assert_eq!(waits(&rig), [two]);
    read(&mut rig, two);
    assert_eq!(rig.given(), ["look", "look"]);
    assert_eq!(waits(&rig), []);
}

/// The Client that sent it shows it until then.
#[test]
fn an_update_follows_a_command_that_changes_nothing() {
    let mut rig = Rig::running();
    rig.send(1, "/effort high").unwrap();
    let again = MessageId::from_u128(2);
    let parts = vec![MessagePart::Text("/effort high".into())];
    rig.chat.send(again, parts, false, user()).unwrap();
    rig.chat.settle();
    let before = rig.chat.talk.conversation.position();
    assert!(rig.chat.sent(again).is_none());
    rig.chat.written(again, true);
    rig.settle();
    assert!(rig.chat.sent(again).is_some());
    assert_ne!(rig.chat.talk.conversation.position(), before);
}

#[test]
fn condrs_own_commands_never_reach_the_agent() {
    let mut rig = Rig::running();
    rig.send(1, "/model opus").unwrap();
    rig.send(2, "/effort high").unwrap();
    assert!(rig.given().is_empty());
    assert_eq!(rig.told.last().unwrap()["effort"], "high");
    assert_eq!(rig.chat.content().model.as_deref(), Some("opus"));
    let waited = rig.chat.waited(MessageId::from_u128(1)).unwrap().unwrap();
    assert!(
        matches!(waited, ChatWaited::Ended { turn, .. } if turn.outcome == TurnOutcome::Completed)
    );
    for (id, wrong) in [
        "/model ",
        "/fast",
        "/fast maybe",
        "/effort",
        "/effort ultracode maybe",
    ]
    .into_iter()
    .enumerate()
    {
        let refused = rig.send(10 + id as u128, wrong);
        assert_eq!(kind_of(refused), kind::INVALID_MESSAGE, "{wrong}");
    }
}

fn fast_model(id: &str, fast: bool) -> ChatModel {
    let speed = ChatChoice {
        id: FAST_SPEED.into(),
        label: "Fast".into(),
        description: None,
    };
    ChatModel {
        id: id.into(),
        label: id.into(),
        description: None,
        efforts: Vec::new(),
        speeds: Vec::from_iter(fast.then_some(speed)),
        takes_images: true,
    }
}

#[test]
fn fast_and_ultracode_are_kept_beside_the_effort() {
    let mut rig = Rig::running();
    let kept = |rig: &Rig| {
        let content = rig.chat.content();
        (content.effort, content.speed, content.ultracode)
    };
    rig.send(1, "/effort high").unwrap();
    rig.send(2, "/effort ultracode").unwrap();
    assert_eq!(rig.told.last().unwrap()["ultracode"], true);
    assert_eq!(rig.told.last().unwrap()["effort"], Value::Null);
    rig.send(3, "/fast on").unwrap();
    assert_eq!(rig.told.last().unwrap()["speed"], "fast");
    let high = || Some("high".to_owned());
    assert_eq!(kept(&rig), (high(), Some("fast".into()), Some(true)));
    // Once the CLI has taken them, it may say otherwise.
    let reports = |speed: &str| json!({"type": "settings", "speed": speed, "ultracode": true});
    rig.say(reports("standard"));
    assert_eq!(kept(&rig).1.as_deref(), Some("fast"));
    rig.say(reports("fast"));
    rig.say(reports("standard"));
    assert_eq!(kept(&rig).1.as_deref(), Some("standard"));
    rig.send(4, "/effort ultracode off").unwrap();
    assert_eq!(kept(&rig).2, Some(false));
    assert!(rig.given().is_empty());
}

#[test]
fn what_the_model_has_not_is_refused_and_a_command_says_so() {
    let mut rig = Rig::running();
    let mut offer = ChatOffer {
        models: vec![fast_model("quick", true), fast_model("slow", false)],
        ..ChatOffer::default()
    };
    rig.chat.event(Event::Offer(offer.clone()));
    rig.say(json!({"type": "settings", "model": "slow"}));
    let fast = || Settings {
        speed: Some(FAST_SPEED.into()),
        ..Settings::default()
    };
    let ultracode = || Settings {
        ultracode: Some(true),
        ..Settings::default()
    };
    assert_eq!(kind_of(rig.chat.set(fast(), user())), kind::INVALID);
    assert_eq!(kind_of(rig.chat.set(ultracode(), user())), kind::INVALID);
    rig.send(1, "/fast on").unwrap();
    assert_eq!(rig.said(), ["Notice slow has no speed fast -"]);
    let quick = Settings {
        model: Some("quick".into()),
        ..Settings::default()
    };
    rig.chat.set(quick, agent("dev-1")).unwrap();
    // Before the CLI has reported the model.
    rig.chat.set(fast(), agent("dev-1")).unwrap();
    offer.abilities.ultracode = true;
    rig.chat.event(Event::Offer(offer.clone()));
    rig.chat.set(ultracode(), agent("dev-1")).unwrap();
    let said = rig.said();
    assert_eq!(
        said[1..],
        [
            "ModelChanged quick dev-1",
            "SpeedChanged fast dev-1",
            "UltracodeChanged on dev-1"
        ]
    );
    // An Agent's own `/fast` is the Agent's.
    offer.commands = vec![ChatCommand {
        name: "fast".into(),
        description: None,
        hint: None,
    }];
    rig.chat.event(Event::Offer(offer));
    rig.send(2, "/fast on").unwrap();
    assert_eq!(rig.given(), ["/fast on"]);
}

/// Claude Code starts another model for Fast mode where its default has none.
#[test]
fn fast_goes_to_a_terminal_only_with_a_model_that_has_it_or_one_named() {
    let mut rig = Rig::running();
    rig.chat.event(Event::Offer(ChatOffer {
        models: vec![fast_model("quick", true), fast_model("slow", false)],
        ..ChatOffer::default()
    }));
    let speed = |rig: &Rig| rig.chat.settings_in_terminal().speed;
    rig.say(json!({"type": "settings", "model": "quick"}));
    rig.send(1, "/fast on").unwrap();
    assert_eq!(speed(&rig).as_deref(), Some("fast"));
    // The CLI's default is another one now.
    rig.say(json!({"type": "settings", "model": "slow"}));
    assert_eq!(speed(&rig), None);
    rig.send(2, "/model slow").unwrap();
    assert_eq!(speed(&rig).as_deref(), Some("fast"));
}

#[test]
fn what_the_server_sends_itself_is_never_a_command() {
    let mut rig = Rig::running();
    let parts = |text: &str| vec![MessagePart::Text(text.into())];
    let task = || Sender::user(Origin::Server);
    let id = MessageId::from_u128(1);
    rig.chat.send(id, parts("/clear"), false, task()).unwrap();
    rig.settle();
    assert_eq!(rig.given(), ["/clear"]);
    assert_eq!(rig.told.last().unwrap()["literal"], true);

    // Nor after a restart, from its row.
    let row = MessageRow {
        state: MessageState::Queued,
        position: 1,
        queued_at: 5,
        sender: task(),
        parts: Some(parts("/compact")),
        replaces: None,
    };
    let mut rig = Rig::new(Some("s1"));
    rig.chat.restore(None, vec![(id, row)], Vec::new());
    rig.settle();
    assert!(!rig.chat.talk.conversation.queue().messages[0].command);
}

#[test]
fn clear_starts_a_conversation_of_its_own_after_the_turn_and_keeps_the_queue() {
    let mut rig = Rig::running();
    rig.send(1, "one").unwrap();
    rig.begin(1);
    rig.send(2, "/clear").unwrap();
    rig.send(3, "fresh").unwrap();
    assert_eq!(rig.ends, 0);
    rig.finish(1, "completed");
    assert_eq!(rig.ends, 1);
    assert_eq!(rig.chat.session(), None);
    assert_eq!(rig.chat.talk.conversation.entries().count(), 0);
    // The next process waits for the old one's end.
    assert!(rig.jobs.is_empty());
    rig.chat.ended(rig.chat.generation());
    rig.start();
    rig.say(json!({"type": "ready"}));
    assert_eq!(rig.given(), ["one", "fresh"]);
}

#[test]
fn a_message_id_stays_taken_after_clear_and_a_restart() {
    let mut rig = Rig::running();
    rig.send(1, "one").unwrap();
    rig.begin(1);
    rig.finish(1, "completed");
    rig.send(2, "/model opus").unwrap();
    rig.send(3, "/clear").unwrap();
    rig.chat.ended(rig.chat.generation());
    rig.start();
    rig.say(json!({"type": "ready"}));
    let again = |rig: &mut Rig| {
        for (id, text) in [(1, "one"), (2, "/model haiku"), (3, "/clear")] {
            rig.send(id, text).unwrap();
            let sent = rig.chat.sent(MessageId::from_u128(id)).unwrap();
            assert_eq!(sent.unwrap(), ChatSent::Delivered);
        }
    };
    again(&mut rig);
    assert_eq!(rig.given(), ["one"]);
    assert_eq!(rig.chat.content().model.as_deref(), Some("opus"));
    assert_eq!(rig.ends, 1);

    let mut rows: Vec<_> = rig.rows.into_iter().collect();
    rows.sort_by_key(|(_, row)| row.position);
    assert!(rows.iter().all(|(_, row)| row.parts.is_none()));
    let mut rig = Rig::new(None);
    rig.chat.restore(None, rows, Vec::new());
    again(&mut rig);
    assert_eq!(rig.chat.content().model, None);
    assert!(rig.jobs.is_empty());
}

#[test]
fn so_many_ids_outlive_their_conversation() {
    let mut rig = Rig::running();
    for id in 0..KEPT_IDS as u128 + 5 {
        rig.send(id, "/model opus").unwrap();
    }
    rig.send(10_000, "/clear").unwrap();
    assert_eq!(rig.rows.len(), KEPT_IDS);
    let known = |rig: &Rig, id| rig.chat.sent(MessageId::from_u128(id)).unwrap().is_ok();
    assert!(!known(&rig, 5));
    assert!(known(&rig, 6) && known(&rig, 10_000), "the last ones");
}

#[test]
fn the_first_answer_to_a_request_counts_and_says_who_gave_it() {
    let mut rig = Rig::running();
    rig.send(1, "one").unwrap();
    rig.begin(1);
    rig.say(json!({"type": "asks", "id": "r1", "turn": "t1", "input": "cargo test"}));
    rig.say(json!({"type": "asks", "id": "r2", "turn": "t1", "input": "rm -r x"}));
    assert_eq!(
        rig.state(),
        (AgentState::Blocked, Some("Bash: cargo test (+1)".into()))
    );
    let waited = rig.chat.waited(MessageId::from_u128(1)).unwrap().unwrap();
    assert!(matches!(waited, ChatWaited::Blocked { requests } if requests.len() == 2));
    let request = EntryId::new("r1");
    let answered = |rig: &mut Rig, answer, by| {
        let answered = rig.chat.answer(&EntryId::new("r1"), answer, by);
        rig.settle();
        answered
    };
    answered(&mut rig, RequestAnswer::Allow, agent("dev-1")).unwrap();
    let deny = RequestAnswer::Deny { reason: None };
    let late = answered(&mut rig, deny, user());
    assert_eq!(kind_of(late), kind::REQUEST_CLOSED);
    let answers = rig.told.iter().filter(|line| line["type"] == "answer");
    assert_eq!(answers.count(), 1);
    let entry = rig.chat.talk.conversation.entry(&request).unwrap();
    assert_eq!(
        entry.request().unwrap().state,
        RequestState::Answered {
            outcome: RequestOutcome::Allowed,
            by: Some(agent("dev-1")),
            text: String::new(),
        }
    );
    // The Turn's end closes the one that still waits.
    rig.finish(1, "completed");
    let entry = rig
        .chat
        .talk
        .conversation
        .entry(&EntryId::new("r2"))
        .unwrap();
    assert_eq!(entry.request().unwrap().state, RequestState::Withdrawn);
    assert_eq!(rig.state(), (AgentState::Done, None));
}

/// Over ACP a refusal's reason is a message, which its adapter sends.
#[test]
fn a_message_that_stands_for_an_answer_is_from_whoever_gave_that() {
    let mut rig = Rig::running();
    rig.send(1, "one").unwrap();
    rig.begin(1);
    rig.say(json!({"type": "asks", "id": "r1", "input": "ls"}));
    let deny = RequestAnswer::Deny {
        reason: Some("Not now.".into()),
    };
    let r1 = EntryId::new("r1");
    rig.chat.answer(&r1, deny, agent("dev-1")).unwrap();
    rig.finish(1, "completed");
    let message = MessageId::from_u128(2).to_string();
    rig.say(json!({"type": "sent_for", "message": message, "request": "r1"}));
    rig.begin(2);
    rig.say(
        json!({"type": "hears", "id": "m", "message": message, "turn": "t2", "text": "Not now."}),
    );
    assert_eq!(rig.turn(2).sender, Some(agent("dev-1")));
    let entry = rig
        .chat
        .talk
        .conversation
        .entry(&EntryId::new("m"))
        .unwrap();
    let EntryContent::User(said) = &entry.content else {
        panic!("a message");
    };
    assert_eq!(said.sender, Some(agent("dev-1")));
}

#[test]
fn a_request_that_holds_nothing_is_passed_over_by_a_message_and_outlives_its_process() {
    let mut rig = Rig::running();
    rig.send(1, "plan it").unwrap();
    rig.begin(1);
    rig.finish(1, "completed");
    rig.say(json!({"type": "asks", "id": "r1", "input": "x", "blocking": false}));
    assert_eq!(rig.state().0, AgentState::Blocked);
    rig.after(3600);
    assert_eq!(rig.ends, 1, "it does not keep the process");
    rig.chat.ended(rig.chat.generation());
    rig.settle();
    assert_eq!(rig.state().0, AgentState::Blocked);
    rig.send(2, "never mind").unwrap();
    rig.start();
    rig.say(json!({"type": "ready"}));
    assert_eq!(rig.given(), ["plan it", "never mind"]);
    let late = rig
        .chat
        .answer(&EntryId::new("r1"), RequestAnswer::Allow, user());
    assert_eq!(kind_of(late), kind::REQUEST_CLOSED);
}

#[test]
fn an_answer_to_what_an_earlier_process_asked_goes_to_the_next() {
    let asked = || {
        let mut rig = Rig::running();
        rig.send(1, "plan it").unwrap();
        rig.begin(1);
        rig.finish(1, "completed");
        let long = "x".repeat(condr_core::chat::MAX_ENTRY_BYTES + 1);
        rig.say(json!({"type": "asks", "id": "r1", "input": long, "blocking": false}));
        rig.after(3600);
        rig.chat.ended(rig.chat.generation());
        rig
    };
    let r1 = EntryId::new("r1");
    let takes_on = json!({"type": "takes_on", "ids": ["r1"]});
    let answer = json!({"type": "answer", "id": "r1", "answer": "allow"});
    let mut rig = asked();
    rig.chat.answer(&r1, RequestAnswer::Allow, user()).unwrap();
    rig.settle();
    assert!(rig.answers.is_empty(), "no process has it yet");
    rig.start();
    rig.say(json!({"type": "ready"}));
    assert_eq!(rig.told[1..], [takes_on.clone(), answer.clone()]);
    assert_eq!(rig.answers, std::slice::from_ref(&r1));

    // Someone opened the Chat before that.
    let mut rig = asked();
    rig.chat.wake();
    rig.start();
    rig.say(json!({"type": "ready"}));
    rig.chat.answer(&r1, RequestAnswer::Allow, user()).unwrap();
    rig.settle();
    assert_eq!(rig.told[1..], [takes_on, answer]);
}

/// The process that asked was lost with its Turn, so the next tells the conversation again.
#[test]
fn an_answer_no_process_was_told_yet_stands_when_the_conversation_is_read_again() {
    let mut rig = Rig::running();
    rig.send(1, "one").unwrap();
    rig.begin(1);
    let asks = json!({"type": "asks", "id": "r1", "input": "ls", "blocking": false});
    rig.say(asks.clone());
    rig.chat.exited(rig.chat.generation(), "killed");
    rig.settle();
    rig.chat.looked_up(&RecordRead::AskProcess, &HashSet::new());
    let r1 = EntryId::new("r1");
    rig.chat.answer(&r1, RequestAnswer::Allow, user()).unwrap();
    rig.start_with(Vec::new(), RecordRead::AskProcess);
    rig.told.clear();
    rig.say(asks);
    rig.say(json!({"type": "ready"}));
    let answer = json!({"type": "answer", "id": "r1", "answer": "allow"});
    assert_eq!(rig.told, [answer]);
    let request = rig.chat.request(&r1).unwrap();
    assert!(matches!(request.state, RequestState::Answered { .. }));
    assert!(
        rig.chat
            .waiting_requests(&mut { REQUESTS_BYTES })
            .is_empty()
    );
}

#[test]
fn an_idle_process_ends_after_an_hour_and_the_next_message_starts_it_again() {
    let mut rig = Rig::running();
    rig.send(1, "one").unwrap();
    rig.begin(1);
    rig.after(2 * 3600);
    assert_eq!(rig.ends, 0, "a Turn is never stopped for its length");
    rig.finish(1, "completed");
    rig.say(json!({"type": "background", "tasks": ["npm run dev"]}));
    rig.after(2 * 3600);
    assert_eq!(rig.ends, 0);
    rig.say(json!({"type": "background", "tasks": []}));
    rig.after(3599);
    assert_eq!(rig.ends, 0);
    rig.after(1);
    assert_eq!(rig.ends, 1);
    rig.chat.ended(rig.chat.generation());
    rig.settle();
    // Its row stays, and its conversation.
    assert_eq!(rig.state(), (AgentState::Done, None));
    rig.send(2, "two").unwrap();
    assert_eq!(
        rig.jobs[0].start.conversation,
        Which::Resume("s1".to_owned())
    );
    assert!(!rig.jobs[0].start.load);
}

#[test]
fn no_handshake_in_time_is_a_problem_that_keeps_the_messages() {
    let mut rig = Rig::new(None);
    rig.send(1, "one").unwrap();
    rig.start();
    rig.after(29);
    assert_eq!(rig.ends, 0);
    rig.after(1);
    assert_eq!(rig.ends, 1);
    rig.chat.ended(rig.chat.generation());
    rig.settle();
    assert_eq!(rig.state().0, AgentState::Error);
    assert_eq!(rig.chat.queued(), 1);
    assert!(rig.jobs.is_empty(), "nothing is tried again by itself");
    rig.chat.go_on(Origin::Desktop).unwrap();
    rig.start();
    rig.say(json!({"type": "ready"}));
    assert_eq!(rig.given(), ["one"]);
}

#[test]
fn a_message_without_any_response_fails_and_is_looked_up() {
    let mut rig = Rig::running();
    rig.send(1, "one").unwrap();
    rig.after(90);
    assert_eq!(rig.ends, 1);
    rig.chat.ended(rig.chat.generation());
    rig.settle();
    assert_eq!(rig.look_ups, 1);
    rig.chat.looked_up(&RecordRead::Whole, &HashSet::new());
    rig.settle();
    assert_eq!(rig.chat.queued(), 1, "it never reached the Agent");
    assert_eq!(rig.chat.paused(), Some(PauseReason::TurnFailed));
}

#[test]
fn a_message_its_process_died_with_goes_back_is_delivered_or_is_unconfirmed() {
    let lost = || {
        let mut rig = Rig::running();
        rig.send(1, "one").unwrap();
        rig.send(2, "two").unwrap();
        rig.chat.exited(rig.chat.generation(), "killed\n");
        rig.settle();
        rig
    };
    let id = MessageId::from_u128(1);
    let mut rig = lost();
    rig.chat.looked_up(&RecordRead::Whole, &HashSet::new());
    rig.settle();
    assert_eq!(
        rig.chat.sent(id).unwrap().unwrap(),
        ChatSent::Queued { ahead: 0 }
    );
    assert_eq!(rig.chat.paused(), Some(PauseReason::ProcessLost));

    let mut rig = lost();
    rig.chat.looked_up(&RecordRead::Whole, &HashSet::from([id]));
    rig.settle();
    assert_eq!(rig.chat.queued(), 1);
    assert_eq!(rig.turn(1).outcome, TurnOutcome::Lost);
    assert_eq!(rig.state(), (AgentState::Error, Some("killed".into())));

    let mut rig = lost();
    let unreadable = RecordRead::Unreadable("no".into());
    rig.chat.looked_up(&unreadable, &HashSet::new());
    rig.settle();
    let marked = |rig: &Rig| {
        let entry = rig
            .chat
            .talk
            .conversation
            .entry(&message_entry(id))
            .unwrap();
        matches!(&entry.content, EntryContent::User(message) if message.unconfirmed)
    };
    assert!(marked(&rig));
    assert_eq!(rig.chat.queued(), 1, "it is not sent again by itself");
    // Send again is a message of its own, which the CLI cannot take for the old one.
    rig.chat.resend(id).unwrap();
    rig.start();
    rig.say(json!({"type": "ready"}));
    assert!(!marked(&rig));
    assert_eq!(rig.given(), ["one", "one"]);
    assert_ne!(rig.told.last().unwrap()["id"], id.to_string());
}

#[test]
fn a_message_the_agent_has_no_trace_of_goes_back_though_its_turn_began() {
    let id = MessageId::from_u128(1);
    let undelivered = json!({"type": "undelivered", "message": id.to_string()});
    let begun = || {
        let mut rig = Rig::running();
        rig.send(1, "one").unwrap();
        rig.begin(1);
        assert_eq!(rig.rows[&id].state, MessageState::Sent);
        rig
    };
    let returned = |rig: &Rig| {
        assert_eq!(rig.rows[&id].state, MessageState::Queued);
        assert_eq!(rig.chat.queued(), 1);
        assert_eq!(rig.given(), ["one"]);
        assert!(rig.chat.waited(id).is_none(), "its Turn is still to come");
        let conversation = &rig.chat.talk.conversation;
        assert!(conversation.entry(&message_entry(id)).is_none());
        assert_eq!(conversation.turns().next().unwrap().message, None);
    };
    let mut rig = begun();
    rig.say(undelivered.clone());
    rig.finish(1, "failed");
    returned(&rig);
    assert_eq!(rig.chat.paused(), Some(PauseReason::TurnFailed));
    // Taken back, it was never said, so the Chat is not called after it.
    assert_eq!(rig.chat.title().as_deref(), Some("one"));
    rig.chat.take_back(id).unwrap();
    assert_eq!(rig.chat.title(), None);

    let mut rig = begun();
    rig.chat.exited(rig.chat.generation(), "killed\n");
    rig.chat.looked_up(&RecordRead::Whole, &HashSet::new());
    rig.settle();
    returned(&rig);
    assert_eq!(rig.chat.paused(), Some(PauseReason::ProcessLost));
    assert_eq!(rig.state(), (AgentState::Error, Some("killed".into())));

    let mut rig = begun();
    rig.chat.exited(rig.chat.generation(), "killed\n");
    let unreadable = RecordRead::Unreadable("no".into());
    rig.chat.looked_up(&unreadable, &HashSet::new());
    rig.settle();
    assert_eq!(rig.rows[&id].state, MessageState::Delivered);
    assert_eq!(rig.turn(1).outcome, TurnOutcome::Lost);

    // Only the next process can tell, and nothing starts one: whoever waits hears of the Turn.
    let mut rig = begun();
    rig.chat.exited(rig.chat.generation(), "killed\n");
    rig.settle();
    assert!(rig.chat.waited(id).is_none(), "it is being looked up");
    rig.chat.looked_up(&RecordRead::AskProcess, &HashSet::new());
    rig.settle();
    let Some(Ok(ChatWaited::Ended { turn, .. })) = rig.chat.waited(id) else {
        panic!("its Turn is over");
    };
    assert_eq!(turn.outcome, TurnOutcome::Lost);
    // Without a Turn of its own it waits, for a group chat that gave it.
    let mut rig = Rig::running();
    rig.send(1, "one").unwrap();
    rig.chat.exited(rig.chat.generation(), "killed\n");
    rig.settle();
    rig.chat.looked_up(&RecordRead::AskProcess, &HashSet::new());
    rig.settle();
    let view = rig.chat.view(&[id], None);
    assert!(view.paused && !view.working && !view.problem);
    let waits = crate::server::groups::HandState::Unknown;
    assert_eq!(view.hands, [(id, waits)]);
    rig.chat.go_on(Origin::Desktop).unwrap();
    rig.start_with(Vec::new(), RecordRead::AskProcess);
    rig.say(json!({"type": "ready"}));
    assert_eq!(rig.given(), ["one", "one"]);

    // One refused fails a Turn of no message, and is not sent again for ever.
    let mut rig = Rig::running();
    rig.send(1, "one").unwrap();
    let refused = vec![
        undelivered,
        json!({"type": "started", "turn": "t9"}),
        json!({"type": "ended", "turn": "t9", "outcome": "failed", "detail": "no"}),
    ];
    rig.chat.receive(rig.chat.generation(), refused);
    rig.settle();
    returned(&rig);
    assert_eq!(rig.chat.paused(), Some(PauseReason::TurnFailed));
    assert_eq!(rig.state(), (AgentState::Error, Some("no".into())));
}

#[test]
fn a_process_lost_between_turns_is_one_line_and_no_error() {
    let mut rig = Rig::running();
    rig.send(1, "one").unwrap();
    rig.begin(1);
    rig.finish(1, "completed");
    rig.chat.exited(rig.chat.generation(), "");
    rig.settle();
    assert_eq!(rig.state(), (AgentState::Done, None));
    let entries = &mut rig.chat.talk.conversation.entries();
    assert!(matches!(
        &entries.next_back().unwrap().content,
        EntryContent::Marker(marker) if marker.kind == MarkerKind::ProcessLost
    ));
}

#[test]
fn a_turn_cut_by_a_restart_is_lost_and_nothing_goes_on_by_itself() {
    let id = MessageId::from_u128(1);
    let row = |state, position, text: &str| MessageRow {
        state,
        position,
        queued_at: 5,
        sender: agent("dev-1"),
        parts: Some(vec![MessagePart::Text(text.into())]),
        replaces: None,
    };
    let mut rig = Rig::new(Some("s1"));
    let turn = Some(("t1".to_owned(), Some(id)));
    let messages = vec![
        (
            id,
            MessageRow {
                parts: None,
                ..row(MessageState::Delivered, 0, "")
            },
        ),
        (MessageId::from_u128(2), row(MessageState::Queued, 1, "two")),
    ];
    rig.chat.restore(turn, messages, Vec::new());
    rig.settle();
    assert_eq!(rig.state().0, AgentState::Error);
    assert_eq!(rig.chat.paused(), Some(PauseReason::ServerRestarted));
    assert!(
        rig.jobs.is_empty(),
        "nothing starts before someone opens it"
    );

    rig.chat.wake();
    let record = vec![
        Event::TurnStarted {
            id: TurnId::new("t1"),
            message: Some(id),
            at: Some(7),
        },
        Event::TurnEnded {
            id: TurnId::new("t1"),
            outcome: TurnOutcome::Unknown,
            detail: None,
            at: None,
            goes_on: Vec::new(),
        },
    ];
    rig.start_with(record, RecordRead::Whole);
    rig.say(json!({"type": "ready"}));
    let turn = rig.turn(1);
    assert_eq!(
        (turn.outcome, turn.cut_by_restart),
        (TurnOutcome::Lost, true)
    );
    assert_eq!(turn.sender, Some(agent("dev-1")));
    assert!(rig.given().is_empty());
    rig.chat.go_on(Origin::Desktop).unwrap();
    rig.settle();
    assert_eq!(rig.given(), ["Continue from where you left off."]);
    assert_eq!(rig.chat.queued(), 1);
}

#[test]
fn a_failed_turn_goes_on_after_a_restart_and_in_a_past_conversation() {
    let mut rig = Rig::running();
    rig.send(1, "one").unwrap();
    rig.begin(1);
    let ended = json!({
        "type": "ended", "turn": "t1", "outcome": "failed", "detail": "the quota is used up",
    });
    rig.say(ended);
    let why = rig.failure.clone().expect("the store has it");
    assert_eq!(rig.state(), (AgentState::Error, Some(why.clone())));

    // The next message's image cannot be read, which nothing goes on with.
    rig.send_parts(2, vec![image("up")], false).unwrap();
    let unread = Err("no such image".to_owned());
    rig.chat.prepared(MessageId::from_u128(2), unread);
    rig.settle();
    assert_eq!(rig.state().1.as_deref(), Some("no such image"));
    assert_eq!(rig.failure, None, "the store no longer has the older one");

    let continues = |rig: &mut Rig| {
        rig.chat.go_on(Origin::Desktop).unwrap();
        assert!(rig.chat.go_on(Origin::Desktop).is_err(), "once");
    };
    let mut restored = Rig::new(Some("s1"));
    restored.chat.had_failed(why.clone());
    restored.chat.restore(None, Vec::new(), Vec::new());
    assert_eq!(restored.state(), (AgentState::Error, Some(why)));
    continues(&mut restored);

    // One opened from Past Conversations failed long ago, which is no news.
    let record = |outcome, since: &[Event]| {
        let turn = TurnId::new("t1");
        let mut record = vec![
            Event::TurnStarted {
                id: turn.clone(),
                message: None,
                at: None,
            },
            Event::TurnEnded {
                id: turn,
                outcome,
                detail: None,
                at: None,
                goes_on: Vec::new(),
            },
        ];
        record.extend_from_slice(since);
        let mut rig = Rig::new(Some("s1"));
        rig.chat.wake();
        rig.start_with(record, RecordRead::Whole);
        rig.say(json!({"type": "ready"}));
        assert_eq!(rig.state(), (AgentState::Idle, None));
        rig
    };
    let mut past = record(TurnOutcome::Failed, &[]);
    continues(&mut past);
    past.settle();
    assert_eq!(past.given(), ["Continue from where you left off."]);
    let message = Queued::new(
        MessageId::from_u128(2),
        user(),
        vec![MessagePart::Text("two".into())],
        None,
        0,
    );
    let written = Event::Put(Box::new(user_entry(&message, false, 0)));
    for (outcome, since) in [
        (TurnOutcome::Completed, &[][..]),
        (TurnOutcome::Interrupted, &[][..]),
        (TurnOutcome::Failed, &[written][..]),
    ] {
        let refused = record(outcome, since).chat.go_on(Origin::Desktop);
        assert_eq!(kind_of(refused), kind::NOTHING_TO_CONTINUE);
    }
}

#[test]
fn a_chat_is_named_by_the_message_that_waits() {
    let mut rig = Rig::new(None);
    assert_eq!(rig.chat.title(), None);
    rig.send(1, "/model opus").unwrap();
    rig.send_parts(2, vec![image("i")], false).unwrap();
    assert_eq!(rig.chat.title().as_deref(), Some("Image"));
    rig.chat.take_back(MessageId::from_u128(2)).unwrap();
    assert_eq!(rig.chat.title(), None);
    rig.send(3, "fix the\ntests").unwrap();
    assert_eq!(rig.chat.content().title.as_deref(), Some("fix the"));
}

#[test]
fn a_handover_that_failed_stays_one_until_a_process_begins() {
    use ChatProblemKind::{FolderNotTrusted, HandoverFailed, NotSignedIn, StartFailed};
    let mut rig = Rig::new(Some("s1"));
    let fails = |rig: &mut Rig, kind| {
        rig.chat.wake();
        rig.settle();
        let job = rig.jobs.pop().unwrap();
        rig.chat
            .start_failed(job.generation, ChatProblem::new(kind, ""));
        rig.settle();
    };
    let problem = |rig: &Rig| rig.chat.problem().unwrap().clone();
    fails(&mut rig, StartFailed);
    assert_eq!(rig.chat.handover_failed(), "did not start");
    rig.chat.go_on(Origin::Desktop).unwrap();
    fails(&mut rig, NotSignedIn);
    assert_eq!(problem(&rig).kind, HandoverFailed);
    assert_eq!(problem(&rig).message, "not signed in");
    rig.chat.go_on(Origin::Desktop).unwrap();
    fails(&mut rig, FolderNotTrusted);
    assert_eq!(
        problem(&rig).kind,
        FolderNotTrusted,
        "someone can answer it"
    );
    rig.chat.trust(user()).unwrap();
    rig.start();
    rig.say(json!({"type": "ready"}));
    rig.say(json!({"type": "signed_out"}));
    assert_eq!(problem(&rig).kind, NotSignedIn);
}

#[test]
fn a_turn_that_had_ended_before_a_restart_pauses_nothing() {
    let id = MessageId::from_u128(1);
    let mut rig = Rig::new(Some("s1"));
    let turn = Some(("t1".to_owned(), Some(id)));
    rig.chat.restore(turn, Vec::new(), Vec::new());
    rig.chat.wake();
    let record = vec![
        Event::TurnStarted {
            id: TurnId::new("t1"),
            message: Some(id),
            at: Some(7),
        },
        Event::TurnEnded {
            id: TurnId::new("t1"),
            outcome: TurnOutcome::Completed,
            detail: None,
            at: None,
            goes_on: Vec::new(),
        },
    ];
    rig.start_with(record, RecordRead::Whole);
    rig.say(json!({"type": "ready"}));
    assert!(!rig.chat.is_paused());
}

#[test]
fn a_message_caught_by_a_restart_is_told_from_the_record() {
    let began = Some(("t1".to_owned(), Some(MessageId::from_u128(1))));
    let restored_in = |turn: TurnRow, record: Vec<Event>, read| {
        let mut rig = Rig::new(Some("s1"));
        let row = MessageRow {
            state: MessageState::Sent,
            position: 0,
            queued_at: 5,
            sender: user(),
            parts: Some(vec![MessagePart::Text("one".into())]),
            replaces: None,
        };
        rig.chat
            .restore(turn, vec![(MessageId::from_u128(1), row)], Vec::new());
        rig.chat.wake();
        rig.start_with(record, read);
        rig.say(json!({"type": "ready"}));
        assert!(rig.given().is_empty());
        rig
    };
    let restored = |record, read| restored_in(None, record, read);
    for turn in [None, began.clone()] {
        let rig = restored_in(turn, Vec::new(), RecordRead::Whole);
        assert_eq!(rig.chat.paused(), Some(PauseReason::ServerRestarted));
        assert_eq!(rig.chat.queued(), 1);
        assert_eq!(rig.state(), (AgentState::Idle, None), "no Turn was cut off");
    }
    // What began a Turn was delivered, whatever cannot be read.
    let rig = restored_in(began, Vec::new(), RecordRead::Unreadable("newer".into()));
    let row = &rig.rows[&MessageId::from_u128(1)];
    assert_eq!(row.state, MessageState::Delivered);
    assert_eq!(rig.turn(1).outcome, TurnOutcome::Lost);

    let rig = restored(Vec::new(), RecordRead::Unreadable("newer".into()));
    assert_eq!(rig.chat.queued(), 0);
    assert_eq!(
        rig.chat.talk.conversation.state().history,
        ChatHistory::Unreadable("newer".into())
    );
    assert_eq!(
        rig.rows[&MessageId::from_u128(1)].state,
        MessageState::Unconfirmed
    );

    let id = Some(MessageId::from_u128(1));
    let started = Event::TurnStarted {
        id: TurnId::new("t1"),
        message: id,
        at: None,
    };
    let rig = restored(vec![started], RecordRead::Whole);
    assert_eq!(rig.chat.queued(), 0);
    assert_eq!(rig.turn(1).outcome, TurnOutcome::Lost);
    assert_eq!(rig.state().0, AgentState::Error);
}

#[test]
fn a_queued_message_the_agent_had_before_a_crash_is_not_sent_again() {
    let row = |position, text: &str| MessageRow {
        state: MessageState::Queued,
        position,
        queued_at: 5,
        sender: agent("dev-1"),
        parts: Some(vec![MessagePart::Text(text.into())]),
        replaces: None,
    };
    let id = MessageId::from_u128;
    let started = Event::TurnStarted {
        id: TurnId::new("t1"),
        message: Some(id(1)),
        at: None,
    };
    let ended = Event::TurnEnded {
        id: TurnId::new("t1"),
        outcome: TurnOutcome::Completed,
        detail: None,
        at: None,
        goes_on: Vec::new(),
    };
    let restored = |record: Vec<Event>, read| {
        let mut rig = Rig::new(Some("s1"));
        let rows = vec![(id(1), row(0, "one")), (id(2), row(1, "two"))];
        rig.chat.restore(None, rows, Vec::new());
        rig.chat.left_behind();
        rig.chat.wake();
        rig.chat.ended(rig.chat.generation());
        rig.start_with(record, read);
        rig.say(json!({"type": "ready"}));
        assert_eq!(rig.chat.paused(), Some(PauseReason::ServerRestarted));
        rig
    };
    // The Server stopped before it could say so in the store.
    let mut rig = restored(vec![started.clone()], RecordRead::Whole);
    assert_eq!(rig.chat.queued(), 1);
    assert_eq!(rig.rows[&id(1)].state, MessageState::Delivered);
    let turn = rig.turn(1);
    assert_eq!(turn.outcome, TurnOutcome::Lost);
    assert_eq!(turn.sender, Some(agent("dev-1")));
    rig.send(3, "three").unwrap();
    assert_eq!(rig.given(), ["two"]);

    // The Turn it began had ended by then.
    let rig = restored(vec![started, ended], RecordRead::Whole);
    assert_eq!(rig.turn(1).outcome, TurnOutcome::Completed);
    assert_eq!(rig.chat.queued(), 1);
    assert_eq!(rig.state(), (AgentState::Idle, None));

    // Whatever no record tells of was never sent, as far as anyone knows.
    for read in [RecordRead::Whole, RecordRead::Unreadable("newer".into())] {
        assert_eq!(restored(Vec::new(), read).chat.queued(), 2);
    }

    // The first message, in a conversation whose id was not kept: nothing can tell.
    let mut rig = Rig::new(None);
    let rows = vec![(id(1), row(0, "one")), (id(2), row(1, "two"))];
    rig.chat.restore(None, rows, Vec::new());
    rig.chat.left_behind();
    rig.settle();
    assert_eq!(rig.rows[&id(1)].state, MessageState::Unconfirmed);
    assert_eq!(rig.chat.queued(), 1);
}

#[test]
fn a_request_that_holds_nothing_waits_on_after_a_restart_unless_it_was_answered() {
    let asks = |id: &str, blocking| json!({"type": "asks", "id": id, "blocking": blocking});
    let mut record = Output::default();
    let mut cli = FakeAdapter::new(Start {
        directory: "/work".into(),
        conversation: Which::Resume("s1".into()),
        load: true,
        settings: Settings::default(),
        until: None,
        trusted: false,
    });
    for line in [asks("r1", true), asks("r2", false), asks("r3", false)] {
        cli.receive(line, &mut record);
    }
    let mut rig = Rig::new(Some("s1"));
    let answers = vec![(EntryId::new("r2"), user())];
    rig.chat.restore(None, Vec::new(), answers);
    rig.chat.load();
    rig.settle();
    let job = rig.jobs.pop().unwrap();
    let mut talk = Talk::new(job.epoch);
    for event in record.events {
        talk.apply(event, &job.actors, None);
    }
    rig.chat.read(job.generation, talk, RecordRead::Whole);
    rig.chat.read_only(job.generation);
    rig.settle();
    let waiting = rig.chat.waiting_requests(&mut { REQUESTS_BYTES });
    let waiting: Vec<_> = waiting.iter().map(|entry| entry.id.as_str()).collect();
    assert_eq!(waiting, ["r3"]);
    assert_eq!(rig.state().0, AgentState::Blocked);
}

#[test]
fn a_message_of_a_conversation_the_server_never_learned_of_is_unconfirmed() {
    let mut rig = Rig::new(None);
    let row = MessageRow {
        state: MessageState::Sent,
        position: 0,
        queued_at: 5,
        sender: user(),
        parts: Some(vec![MessagePart::Text("one".into())]),
        replaces: None,
    };
    let id = MessageId::from_u128(1);
    rig.chat.restore(None, vec![(id, row)], Vec::new());
    rig.settle();
    assert_eq!(rig.rows[&id].state, MessageState::Unconfirmed);
    let shown = rig.chat.talk.conversation.entry(&message_entry(id));
    assert!(shown.is_some());
}

#[test]
fn a_conversation_the_cli_no_longer_has_starts_nothing_but_a_new_one() {
    let mut rig = Rig::new(Some("s1"));
    rig.send(1, "one").unwrap();
    rig.start_with(Vec::new(), RecordRead::Gone);
    assert_eq!(
        rig.chat.problem().unwrap().kind,
        ChatProblemKind::ConversationGone
    );
    rig.send(2, "two").unwrap();
    assert!(rig.jobs.is_empty());
    assert_eq!(rig.chat.queued(), 2);
    rig.send(3, "/clear").unwrap();
    assert!(matches!(rig.jobs[0].start.conversation, Which::New(_)));
    assert_eq!(rig.chat.queued(), 2, "they wait for the new one");
}

#[test]
fn a_conversation_only_its_process_can_tell_is_there_before_anything_goes() {
    let mut rig = Rig::new(Some("s1"));
    rig.send(1, "one").unwrap();
    rig.start_with(Vec::new(), RecordRead::AskProcess);
    rig.after(20);
    rig.say(json!({"type": "says", "id": "a1", "text": "of before"}));
    rig.after(20);
    assert_eq!(rig.ends, 0, "it is still telling");
    assert_eq!(rig.chat.talk.conversation.entries().count(), 0);
    rig.say(json!({"type": "loaded"}));
    rig.say(json!({"type": "ready"}));
    let entries = rig.chat.talk.conversation.entries();
    let ids: Vec<&str> = entries.map(|entry| entry.id.as_str()).collect();
    let sent = MessageId::from_u128(1).to_string();
    assert_eq!(ids, ["a1", &sent]);
}

/// OpenCode's, whose record names no message.
#[test]
fn a_message_no_record_names_is_delivered_once_its_turn_began_and_unconfirmed_before() {
    let id = MessageId::from_u128(1);
    let lost = |began: bool| {
        let mut rig = Rig::running_of(AgentKind::OpenCode);
        rig.send(1, "one").unwrap();
        if began {
            rig.begin(1);
        }
        rig.chat.exited(rig.chat.generation(), "killed");
        rig.settle();
        rig.chat.looked_up(&RecordRead::AskProcess, &HashSet::new());
        rig.settle();
        assert!(rig.chat.is_loaded(), "asking again would tell no more");
        assert_eq!(rig.chat.queued(), 0);
        rig
    };
    assert_eq!(lost(true).rows[&id].state, MessageState::Delivered);
    assert_eq!(lost(false).rows[&id].state, MessageState::Unconfirmed);

    // The Server stopped under it, and the CLI takes what was written so far for an answer.
    let mut rig = Rig::of(AgentKind::OpenCode, Some("s1"));
    let row = MessageRow {
        state: MessageState::Sent,
        position: 0,
        queued_at: 5,
        sender: agent("dev-1"),
        parts: Some(vec![MessagePart::Text("one".into())]),
        replaces: None,
    };
    let turn = Some((id.to_string(), Some(id)));
    rig.chat.restore(turn, vec![(id, row)], Vec::new());
    rig.chat.wake();
    rig.start_with(Vec::new(), RecordRead::AskProcess);
    for (turn, text) in [("load:1", "one"), ("load:2", "elsewhere")] {
        rig.say(json!({"type": "started", "turn": turn}));
        rig.say(json!({"type": "hears", "id": format!("{turn}:1"), "turn": turn, "text": text}));
        rig.say(json!({"type": "ended", "turn": turn, "outcome": "completed"}));
    }
    rig.say(json!({"type": "ready"}));
    assert_eq!(rig.chat.queued(), 0);
    assert_eq!(rig.rows[&id].state, MessageState::Delivered);
    let turn = rig.turn(1);
    assert_eq!(turn.id, TurnId::new("load:1"));
    assert_eq!(
        (turn.outcome, turn.cut_by_restart),
        (TurnOutcome::Lost, true)
    );
    assert_eq!(rig.chat.talk.conversation.turns().count(), 2);
    assert_eq!(rig.state().0, AgentState::Error);
}

/// The same of one still queued, as far as the Server had come: what the last Turn began with
/// is all there is to go by.
#[test]
fn a_queued_message_no_record_names_is_unconfirmed_when_the_last_turn_reads_the_same() {
    let id = MessageId::from_u128;
    let text = |text: &str| MessagePart::Text(text.into());
    let restored = |first: Vec<MessagePart>, last: &str| {
        let mut rig = Rig::of(AgentKind::OpenCode, Some("s1"));
        let row = |position, parts| MessageRow {
            state: MessageState::Queued,
            position,
            queued_at: 5,
            sender: user(),
            parts: Some(parts),
            replaces: None,
        };
        let rows = vec![(id(1), row(0, first)), (id(2), row(1, vec![text("two")]))];
        rig.chat.restore(None, rows, Vec::new());
        rig.chat.left_behind();
        rig.chat.wake();
        rig.chat.ended(rig.chat.generation());
        rig.start_with(Vec::new(), RecordRead::AskProcess);
        for (turn, text) in [("load:1", "two"), ("load:2", last)] {
            rig.say(json!({"type": "started", "turn": turn}));
            rig.say(
                json!({"type": "hears", "id": format!("{turn}:1"), "turn": turn, "text": text}),
            );
            rig.say(json!({"type": "ended", "turn": turn, "outcome": "completed"}));
        }
        rig.say(json!({"type": "ready"}));
        assert!(rig.given().is_empty());
        rig
    };
    let had = |first: &[MessagePart], last| {
        let rig = restored(first.to_vec(), last);
        let row = rig.rows.get(&id(1));
        let had = row.is_some_and(|row| row.state == MessageState::Unconfirmed);
        assert_eq!(rig.chat.queued(), if had { 1 } else { 2 });
        had
    };
    let one = [text("one")];
    assert!(had(&one, "one"));
    assert!(!had(&one, "one more"));

    // Files come back in a form and an order of the Agent's own.
    let reference = MessagePart::Reference {
        path: "notes/a b.md".into(),
        folder: false,
    };
    let file = MessagePart::File("/work/.condr/drops/log.txt".into());
    let both = [text("read "), reference.clone(), text(" now"), file.clone()];
    assert!(had(&both, "a b.md//read //now//log.txt"));
    assert!(!had(&both, "a b.md//read//log.txt"));
    let files = [reference, text(" "), file];
    assert!(had(&files, "/work/notes/a b.md /work/.condr/drops/log.txt"));
    assert!(!had(&files, "/work/notes/a b.md"));
}

/// Its Turn, cut off by a restart, is found again by the same.
#[test]
fn a_turn_a_message_with_a_file_began_is_found_where_no_record_names_it() {
    let id = MessageId::from_u128(1);
    let mut rig = Rig::of(AgentKind::OpenCode, Some("s1"));
    let row = MessageRow {
        state: MessageState::Sent,
        position: 0,
        queued_at: 5,
        sender: user(),
        parts: Some(vec![
            MessagePart::Text("read ".into()),
            MessagePart::File("/work/log.txt".into()),
        ]),
        replaces: None,
    };
    let turn = Some((id.to_string(), Some(id)));
    rig.chat.restore(turn, vec![(id, row)], Vec::new());
    rig.chat.wake();
    rig.start_with(Vec::new(), RecordRead::AskProcess);
    rig.say(json!({"type": "started", "turn": "load:1"}));
    rig.say(json!({"type": "hears", "id": "u", "turn": "load:1", "text": "log.txt read"}));
    rig.say(json!({"type": "ended", "turn": "load:1", "outcome": "completed"}));
    rig.say(json!({"type": "ready"}));
    assert_eq!(rig.turn(1).id, TurnId::new("load:1"));
    assert_eq!(rig.chat.talk.conversation.turns().count(), 1);
}

#[test]
fn an_image_no_record_can_give_back_stays_while_the_conversation_does() {
    let mut rig = Rig::running_of(AgentKind::OpenCode);
    rig.send_parts(1, vec![image("up")], false).unwrap();
    let read = vec![("image/png".to_owned(), "YWJj".to_owned())];
    rig.chat.prepared(MessageId::from_u128(1), Ok(read));
    rig.settle();
    rig.begin(1);
    rig.finish(1, "completed");
    rig.after(3600);
    rig.chat.ended(rig.chat.generation());
    rig.settle();
    let entry = message_entry(MessageId::from_u128(1));
    assert_eq!(rig.chat.staged_image(&entry, 0), Some("up"));
    assert!(rig.dropped.is_empty());
    rig.chat.free();
    rig.settle();
    assert_eq!(rig.dropped, ["up"]);
}

#[test]
fn what_an_agent_began_by_itself_is_over_once_it_falls_silent() {
    let mut rig = Rig::running();
    rig.say(json!({"type": "started", "turn": "itself"}));
    rig.after(14);
    rig.say(json!({"type": "says", "id": "a1", "turn": "itself", "text": "still"}));
    rig.after(14);
    assert_eq!(rig.state().0, AgentState::Working);
    rig.after(1);
    assert_eq!(rig.state().0, AgentState::Done);
}

#[test]
fn a_chat_nobody_looks_at_frees_its_entries_and_reads_them_again() {
    let mut rig = Rig::running();
    rig.send(1, "one").unwrap();
    rig.begin(1);
    rig.finish(1, "completed");
    rig.chat.free();
    assert!(rig.chat.is_loaded(), "its process runs");
    rig.after(3600);
    rig.chat.ended(rig.chat.generation());
    let before = rig.chat.talk.conversation.epoch();
    rig.chat.free();
    rig.settle();
    assert_eq!(rig.chat.talk.conversation.entries().count(), 0);
    assert_eq!(rig.state(), (AgentState::Done, None));
    rig.chat.load();
    rig.settle();
    assert!(rig.jobs[0].start.load && !rig.jobs[0].run);
    assert!(rig.jobs[0].epoch > before, "what a Client has is void");
}

/// A group chat waits for a conversation to be read, also where the last Server's process has
/// to end first.
#[test]
fn a_conversation_is_read_once_the_process_before_has_ended() {
    let mut rig = Rig::new(Some("s1"));
    rig.chat.left_behind();
    rig.chat.load();
    rig.settle();
    assert!(rig.jobs.is_empty());
    rig.chat.ended(rig.chat.generation());
    rig.settle();
    assert!(rig.jobs[0].start.load && !rig.jobs[0].run);
}

/// A group chat hears how a Turn ended that `/clear` followed at once.
#[test]
fn the_turn_before_clear_is_still_told() {
    use crate::server::groups::HandState;
    let mut rig = Rig::running();
    rig.send(1, "one").unwrap();
    rig.begin(1);
    rig.send(2, "/clear").unwrap();
    rig.send(3, "fresh").unwrap();
    rig.finish(1, "completed");
    let hands = [1, 3, 9].map(MessageId::from_u128);
    let view = rig.chat.view(&hands, None);
    assert_eq!(view.conversation, (1, 0));
    let [(_, one), (_, fresh), (_, unknown)] = view.hands.try_into().unwrap();
    assert!(matches!(one, HandState::Ended(ended) if ended.outcome == TurnOutcome::Completed));
    assert_eq!((fresh, unknown), (HandState::Waiting, HandState::Gone));
}

/// Its group chat says what a message waits for, which its own state leaves to the other Pane.
#[test]
fn a_group_hears_that_the_conversation_is_open_elsewhere() {
    let mut rig = Rig::new(Some("s1"));
    rig.send(1, "one").unwrap();
    let job = rig.jobs.pop().unwrap();
    let held = ChatProblem {
        pane: Some(condr_core::PaneId::from_u64(7)),
        ..ChatProblem::new(ChatProblemKind::HeldElsewhere, "")
    };
    rig.chat.start_failed(job.generation, held);
    rig.settle();
    assert_eq!(rig.state(), (AgentState::Idle, None));
    let view = rig.chat.view(&[MessageId::from_u128(1)], None);
    assert_eq!(view.state, AgentState::Error);
    assert_eq!(view.detail.as_deref(), Some("open elsewhere"));
}

#[test]
fn a_folder_its_own_process_asks_about_waits_for_the_word() {
    let mut rig = Rig::new(None);
    rig.send(1, "one").unwrap();
    rig.start();
    rig.say(json!({"type": "untrusted"}));
    rig.after(3600);
    assert_eq!(rig.ends, 0);
    assert_eq!(rig.state().0, AgentState::Blocked);
    let refused = rig.chat.go_on(Origin::Desktop);
    assert_eq!(kind_of(refused), kind::FOLDER_NOT_TRUSTED);
    rig.chat.trust(agent("dev-1")).unwrap();
    rig.settle();
    assert_eq!(rig.told.last().unwrap()["type"], "trust");
    // It asks no longer.
    let late = rig.chat.trust(agent("dev-2"));
    assert_eq!(kind_of(late), kind::REQUEST_CLOSED);
    assert_eq!(rig.said(), ["FolderTrusted  dev-1"]);
    rig.say(json!({"type": "ready"}));
    assert_eq!(rig.given(), ["one"]);
}

#[test]
fn what_anyone_but_the_user_in_an_app_does_is_said_in_the_conversation() {
    let mut rig = Rig::running();
    rig.say(json!({"type": "settings", "mode": "default", "model": "opus"}));
    let set = |mode: &str, model: &str| Settings {
        mode: Some(mode.into()),
        model: Some(model.into()),
        ..Settings::default()
    };
    rig.chat.set(set("plan", "opus"), user()).unwrap();
    assert!(rig.said().is_empty(), "who did it knows");
    let dev = || agent("dev-1");
    rig.chat.set(set("bypass", "opus"), dev()).unwrap();
    assert_eq!(
        rig.said(),
        ["ModeChanged bypass dev-1"],
        "the model did not"
    );
    rig.chat.set(set("bypass", "haiku"), dev()).unwrap();
    let effort = vec![MessagePart::Text("/effort high".into())];
    let id = MessageId::from_u128(9);
    rig.chat.send(id, effort, false, dev()).unwrap();
    rig.settle();
    rig.send(1, "one").unwrap();
    rig.begin(1);
    rig.chat.interrupt(dev());
    rig.settle();
    // The CLI says the same of two of them, and that is said once.
    let marker = |kind, turn: Option<&str>, text: &str| {
        let content = Marker {
            kind,
            text: text.into(),
            by: None,
        };
        Event::Put(Box::new(Entry {
            id: EntryId::new(format!("{kind:?}{text}")),
            order: 0,
            turn: turn.map(TurnId::new),
            parent: None,
            at: None,
            ended_at: None,
            status: EntryStatus::Completed,
            summary: String::new(),
            cut: None,
            content: EntryContent::Marker(content),
        }))
    };
    let interrupted = |turn| marker(MarkerKind::Interrupted, Some(turn), "");
    let model = |name| marker(MarkerKind::ModelChanged, None, name);
    for event in [interrupted("t1"), model("haiku (haiku-5)"), model("sonnet")] {
        rig.chat.event(event);
    }
    rig.finish(1, "interrupted");
    let mut said = vec![
        "ModeChanged bypass dev-1",
        "ModelChanged haiku dev-1",
        "EffortChanged high dev-1",
        "Interrupted  dev-1",
        "ModelChanged sonnet -",
    ];
    assert_eq!(rig.said(), said);
    // Another Turn's is another one's doing.
    rig.chat.event(interrupted("t2"));
    said.push("Interrupted  -");
    assert_eq!(rig.said(), said);
}

#[test]
fn a_mode_changed_while_nobody_looks_is_said_once_the_conversation_is_read() {
    let mut rig = Rig::running();
    rig.send(1, "one").unwrap();
    rig.begin(1);
    rig.finish(1, "completed");
    let mode = |mode: &str| Settings {
        mode: Some(mode.into()),
        ..Settings::default()
    };
    rig.chat.set(mode("edits"), agent("dev-1")).unwrap();
    rig.after(3600);
    rig.chat.ended(rig.chat.generation());
    rig.chat.free();
    rig.chat.set(mode("bypass"), agent("dev-2")).unwrap();
    assert!(rig.said().is_empty(), "it is not loaded");
    rig.chat.wake();
    let turn = TurnId::new("t1");
    let (message, at) = (Some(MessageId::from_u128(1)), None);
    let read = vec![Event::TurnStarted {
        id: turn,
        message,
        at,
    }];
    rig.start_with(read, RecordRead::Whole);
    let said = ["ModeChanged edits dev-1", "ModeChanged bypass dev-2"];
    assert_eq!(rig.said(), said);
}

#[test]
fn an_adapter_that_panics_ends_its_own_chat() {
    let mut rig = Rig::running();
    rig.send(1, "one").unwrap();
    rig.begin(1);
    rig.say(json!({"type": "panics"}));
    assert_eq!(rig.ends, 1);
    assert_eq!(rig.state().0, AgentState::Error);
    assert_eq!(rig.turn(1).outcome, TurnOutcome::Lost);
}

#[test]
fn a_changed_setting_follows_the_agent_only_once_it_took_it() {
    let mut rig = Rig::running();
    let mode = |mode: &str| Settings {
        mode: Some(mode.into()),
        ..Settings::default()
    };
    // The CLI's own choice is not this Chat's.
    rig.say(json!({"type": "settings", "mode": "default"}));
    assert_eq!(rig.chat.content().mode, None);
    rig.chat.set(mode("plan"), user()).unwrap();
    rig.settle();
    rig.say(json!({"type": "settings", "mode": "default"}));
    assert_eq!(rig.chat.content().mode.as_deref(), Some("plan"));
    rig.say(json!({"type": "settings", "mode": "plan"}));
    // An approved plan leaves the mode by itself.
    rig.say(json!({"type": "settings", "mode": "edits"}));
    assert_eq!(rig.chat.content().mode.as_deref(), Some("edits"));
}

#[test]
fn an_agent_is_chosen_until_the_first_message() {
    let mut rig = Rig::running();
    rig.chat.set_agent(AgentKind::Codex).unwrap();
    rig.settle();
    assert_eq!(rig.ends, 1);
    rig.chat.ended(rig.chat.generation());
    rig.start();
    rig.say(json!({"type": "ready"}));
    rig.send(1, "one").unwrap();
    assert_eq!(
        kind_of(rig.chat.set_agent(AgentKind::Claude)),
        kind::INVALID
    );
    assert_eq!(rig.chat.agent(), AgentKind::Codex);
}

#[test]
fn a_chat_that_gives_way_stops_and_reads_again_what_was_said_elsewhere() {
    let mut rig = Rig::running();
    rig.send(1, "one").unwrap();
    rig.begin(1);
    let problem = ChatProblem {
        pane: Some(condr_core::PaneId::from_u64(9)),
        ..ChatProblem::new(ChatProblemKind::HeldElsewhere, "")
    };
    rig.chat.give_way(problem);
    rig.settle();
    assert_eq!(rig.state(), (AgentState::Idle, None), "the other tells");
    assert_eq!(rig.ends, 1);
    rig.chat.ended(rig.chat.generation());
    let had = HashSet::from([MessageId::from_u128(1)]);
    rig.chat.looked_up(&RecordRead::Whole, &had);
    rig.send(2, "two").unwrap();
    assert!(rig.jobs.is_empty(), "the other Pane has it");
    rig.chat.take_again();
    rig.settle();
    assert!(rig.jobs[0].start.load);
}

/// ACP ends a Turn whose subagents work on, and tells of them again.
#[test]
fn a_subagent_at_work_after_its_turn_keeps_the_chat_working() {
    let mut rig = Rig::running();
    rig.send(1, "one").unwrap();
    rig.begin(1);
    let works = json!({"type": "subagent", "id": "s", "turn": "t1"});
    rig.say(works.clone());
    rig.finish(1, "completed");
    rig.say(works.clone());
    assert_eq!(rig.state(), (AgentState::Working, None));
    assert_eq!(kind_of(rig.chat.leaves(true)), kind::AGENT_BUSY);
    rig.after(2 * 3600);
    assert_eq!(rig.ends, 0);
    rig.say(json!({"type": "subagent", "id": "s", "turn": "t1", "over": true}));
    assert_eq!(rig.state(), (AgentState::Done, None));

    // It goes with its process, and so does what it asked.
    rig.say(works);
    rig.say(json!({"type": "asks", "id": "r", "input": "ls"}));
    assert_eq!(rig.state().0, AgentState::Blocked);
    rig.chat.exited(rig.chat.generation(), "");
    rig.settle();
    assert_eq!(rig.state(), (AgentState::Done, None));
    let entry = rig.chat.talk.conversation.entry(&EntryId::new("s"));
    assert_eq!(entry.unwrap().status, EntryStatus::Failed);
}

/// What a Client offers to interrupt by, also while the state of the Agent is Blocked.
#[test]
fn a_chat_is_working_from_its_message_until_the_last_subagent_is_done() {
    let working = |rig: &Rig| rig.chat.talk.conversation.state().working;
    let mut rig = Rig::running();
    assert!(!working(&rig));
    rig.send(1, "one").unwrap();
    assert!(working(&rig), "its Agent has not begun on it");
    rig.begin(1);
    rig.say(json!({"type": "asks", "id": "r", "turn": "t1", "input": "ls"}));
    assert_eq!(rig.state().0, AgentState::Blocked);
    assert!(working(&rig));
    rig.say(json!({"type": "subagent", "id": "s", "turn": "t1"}));
    rig.finish(1, "completed");
    rig.say(json!({"type": "subagent", "id": "s", "turn": "t1"}));
    assert!(working(&rig));
    rig.say(json!({"type": "subagent", "id": "s", "turn": "t1", "over": true}));
    assert!(!working(&rig));
}

#[test]
fn an_interrupt_stops_a_subagent_at_work_after_its_turn() {
    let interrupted = || {
        let mut rig = Rig::running();
        rig.send(1, "one").unwrap();
        rig.begin(1);
        rig.say(json!({"type": "subagent", "id": "s", "turn": "t1"}));
        rig.finish(1, "completed");
        rig.say(json!({"type": "subagent", "id": "s", "turn": "t1"}));
        rig.told.clear();
        rig.chat.interrupt(user());
        rig.settle();
        assert_eq!(rig.told, [json!({"type": "interrupt"})]);
        assert_eq!(rig.state(), (AgentState::Working, None));
        rig.send(2, "two").unwrap();
        assert!(rig.given().is_empty(), "it waits for that to be over");
        rig
    };
    let mut rig = interrupted();
    rig.say(json!({"type": "subagent", "id": "s", "turn": "t1", "over": true}));
    assert_eq!(rig.given(), ["two"]);
    rig.begin(2);
    rig.after(10);
    assert_eq!(rig.ends, 0);

    // One that does not obey ends with its process, and the message goes to the next.
    let mut rig = interrupted();
    rig.after(10);
    assert_eq!(rig.ends, 1);
    let entry = rig.chat.talk.conversation.entry(&EntryId::new("s"));
    assert_eq!(entry.unwrap().status, EntryStatus::Interrupted);
    rig.chat.ended(rig.chat.generation());
    rig.start();
    rig.told.clear();
    rig.say(json!({"type": "ready"}));
    assert_eq!(rig.given(), ["two"]);
}

/// Over ACP the Turn ends at once, and its subagents are told of again in the same breath.
#[test]
fn an_interrupt_holds_for_what_goes_on_after_its_turn() {
    let interrupted = || {
        let mut rig = Rig::running();
        rig.send(1, "one").unwrap();
        rig.begin(1);
        let works = json!({"type": "subagent", "id": "s", "turn": "t1"});
        rig.say(works.clone());
        rig.chat.interrupt(user());
        let ended = json!({"type": "ended", "turn": "t1", "outcome": "interrupted"});
        rig.say(json!({"at_once": [ended, works]}));
        assert_eq!(rig.state(), (AgentState::Working, None));
        rig
    };
    let mut rig = interrupted();
    rig.after(10);
    assert_eq!(rig.ends, 1);

    // What the Agent begins after that was not interrupted.
    let mut rig = interrupted();
    rig.say(json!({"type": "started", "turn": "t2"}));
    rig.after(10);
    assert_eq!(rig.ends, 0);
}

/// Someone stopped it, so it is no news that it is over.
#[test]
fn a_chat_whose_subagent_was_interrupted_is_idle() {
    let mut rig = Rig::running();
    rig.send(1, "one").unwrap();
    rig.begin(1);
    let works = json!({"type": "subagent", "id": "s", "turn": "t1"});
    rig.say(works.clone());
    rig.finish(1, "completed");
    rig.say(works);
    rig.chat.interrupt(user());
    rig.say(json!({"type": "subagent", "id": "s", "turn": "t1", "over": true}));
    assert_eq!(rig.state(), (AgentState::Idle, None));
}

#[test]
fn a_chat_leaves_for_a_terminal_only_with_nothing_left_behind() {
    let mut rig = Rig::running();
    assert_eq!(kind_of(rig.chat.leaves(false)), kind::NO_CONVERSATION);
    let refused = |rig: &Rig| kind_of(rig.chat.leaves(false)) == kind::AGENT_BUSY;
    rig.send(1, "one").unwrap();
    assert!(refused(&rig));
    rig.send(2, "two").unwrap();
    rig.begin(1);
    rig.finish(1, "failed");
    assert_eq!(rig.chat.paused(), Some(PauseReason::TurnFailed));
    assert!(
        rig.chat
            .leaves(false)
            .unwrap_err()
            .message
            .contains("queue (1)")
    );
    rig.chat.take_back(MessageId::from_u128(2)).unwrap();
    assert_eq!(rig.chat.leaves(false).unwrap(), "s1");
    // What it left running ends with its process, once someone said so.
    rig.say(json!({"type": "background", "tasks": ["npm run dev", "x".repeat(1_000)]}));
    let others = rig.chat.leaves(false).unwrap_err();
    assert!(others.is(kind::OTHER_PROCESSES), "{others:?}");
    let named = &others.details["processes"];
    assert!(named.starts_with("npm run dev, xxx") && named.len() < 200);
    assert_eq!(rig.chat.leaves(true).unwrap(), "s1");
    rig.begin(3);
    let working = rig.chat.leaves(true).unwrap_err();
    assert!(working.is(kind::AGENT_BUSY), "a Turn never ends for it");
    rig.finish(3, "completed");
    rig.chat.hold();
    assert!(refused(&rig), "it leaves already");
    rig.settle();
    rig.chat.ended(rig.chat.generation());

    // What went on in the terminal is read, and what failed before it is past.
    let set = Settings {
        mode: Some("plan".into()),
        model: Some("opus".into()),
        ..Settings::default()
    };
    rig.chat.set(set, user()).unwrap();
    rig.chat.come_back("/work/web".into());
    assert_eq!(rig.chat.settings().mode.as_deref(), Some("plan"));
    assert_eq!(rig.chat.settings().model, None);
    rig.chat.wake();
    rig.start();
    rig.say(json!({"type": "ready"}));
    assert_eq!(rig.state(), (AgentState::Idle, None));
    assert_eq!(rig.chat.paused(), None);
}

#[test]
fn a_suggestion_is_there_while_the_agent_is_idle_and_goes_with_the_next_message() {
    let mut rig = Rig::running();
    let suggested = |rig: &Rig| plain_text(&rig.chat.talk.conversation.state().suggestion);
    let suggests = |rig: &mut Rig, text: &str| {
        rig.say(json!({"type": "suggests", "text": text}));
        suggested(rig)
    };
    rig.send(1, "one").unwrap();
    rig.begin(1);
    // Some Agents say it before the Turn's end.
    assert_eq!(suggests(&mut rig, "test it"), "");
    rig.finish(1, "completed");
    assert_eq!(suggested(&rig), "test it");
    assert_eq!(suggests(&mut rig, "commit it"), "commit it");

    // One of Condr's own commands says nothing to the Agent.
    rig.send(2, "/model opus").unwrap();
    assert_eq!(suggested(&rig), "commit it");

    rig.send(3, "two").unwrap();
    assert_eq!(suggested(&rig), "");
    rig.begin(3);
    rig.finish(3, "completed");
    assert_eq!(suggested(&rig), "");

    // Nothing to show, or too much to look over.
    for odd in [" \n", "x".repeat(5000).as_str()] {
        assert_eq!(suggests(&mut rig, "test it"), "test it");
        assert_eq!(suggests(&mut rig, odd), "");
    }

    suggests(&mut rig, "test it");
    rig.send(4, "/clear").unwrap();
    assert_eq!(suggested(&rig), "");
}

#[test]
fn an_agent_is_asked_what_comes_next_only_when_nothing_waits_to_be_sent() {
    let mut rig = Rig::running();
    for (id, text) in [(1, "one"), (2, "two")] {
        rig.send(id, text).unwrap();
    }
    rig.begin(1);
    rig.finish(1, "completed");
    assert_eq!(rig.suggests, 0);
    rig.begin(2);
    rig.finish(2, "completed");
    assert_eq!(rig.suggests, 1);
    rig.send(3, "three").unwrap();
    rig.begin(3);
    rig.finish(3, "failed");
    rig.after(20);
    assert_eq!(rig.suggests, 1);
}

/// One whose Agent is done, with a subagent's work and two commands left running.
fn left_running() -> Rig {
    let mut rig = Rig::running();
    rig.send(1, "one").unwrap();
    rig.begin(1);
    for (kind, id) in [("subagent", "s"), ("command", "dev"), ("command", "watch")] {
        rig.say(json!({"type": kind, "id": id, "turn": "t1", "title": id}));
    }
    let on = json!(["s", "dev", "watch"]);
    rig.say(json!({"type": "ended", "turn": "t1", "goes_on": on}));
    rig.say(json!({"type": "background", "tasks": ["dev", "watch"]}));
    rig
}

fn stopping(rig: &Rig) -> Vec<String> {
    let (subagents, background) = rig.chat.steps_at_work();
    let steps = subagents.into_iter().chain(background);
    let stopping = steps.filter(|step| step.stopping);
    stopping
        .map(|step| step.entry.as_str().to_owned())
        .collect()
}

#[test]
fn what_an_agent_left_running_outlives_its_turn_and_ends_with_its_process() {
    let mut rig = left_running();
    let status = |rig: &Rig, id| {
        let conversation = &rig.chat.talk.conversation;
        conversation.entry(&EntryId::new(id)).unwrap().status
    };
    assert_eq!(status(&rig, "dev"), EntryStatus::Running);
    // Only someone who looks at it has the CLI asked what it prints.
    rig.chat.tick(None, false);
    rig.settle();
    assert_ne!(rig.told.last().unwrap()["type"], "watched");
    rig.chat.tick(None, true);
    rig.settle();
    assert_eq!(rig.told.last().unwrap()["type"], "watched");
    rig.chat.exited(rig.chat.generation(), "");
    rig.settle();
    assert_eq!(status(&rig, "dev"), EntryStatus::Failed);
    assert!(rig.chat.steps_at_work().1.is_empty());
}

#[test]
fn a_step_is_stopped_alone_and_says_who_did() {
    let mut rig = left_running();
    let dev = EntryId::new("dev");
    rig.chat.stop_step(&dev, agent("dev-1")).unwrap();
    rig.chat.stop_step(&dev, agent("dev-1")).unwrap();
    rig.settle();
    let stops = || json!({"type": "stop", "id": "dev"});
    let told = rig.told.iter().filter(|line| **line == stops());
    assert_eq!(told.count(), 1, "it is asked once");
    assert_eq!(stopping(&rig), ["dev"]);
    assert_eq!(rig.chat.stopped(&dev), None);
    rig.say(json!({"type": "background", "tasks": ["watch"]}));
    assert_eq!(rig.chat.stopped(&dev), Some(Ok(())));
    assert_eq!(rig.said(), ["StepStopped dev dev-1"]);
    // It is over, and another never was.
    rig.chat.stop_step(&dev, user()).unwrap();
    let unknown = rig.chat.stop_step(&EntryId::new("gone"), user());
    assert_eq!(kind_of(unknown), kind::STEP_NOT_FOUND);

    let subagent = EntryId::new("s");
    rig.chat.stop_step(&subagent, user()).unwrap();
    rig.settle();
    assert_eq!(stopping(&rig), ["s"]);
    rig.say(json!({"type": "subagent", "id": "s", "turn": "t1", "over": true}));
    assert_eq!(rig.chat.stopped(&subagent), Some(Ok(())));
}

#[test]
fn a_step_that_goes_on_all_the_same_says_why_and_can_be_stopped_again() {
    let mut rig = left_running();
    let dev = EntryId::new("dev");
    let why = |rig: &Rig| rig.chat.stopped(&dev).unwrap().unwrap_err();
    rig.chat.stop_step(&dev, user()).unwrap();
    rig.say(json!({"type": "not_stopped", "id": "dev", "why": "it is not mine"}));
    assert_eq!(why(&rig).kind, kind::NOT_STOPPED);
    assert_eq!(why(&rig).message, "it is not mine");
    assert!(stopping(&rig).is_empty());

    rig.chat.stop_step(&dev, user()).unwrap();
    rig.after(9);
    assert_eq!(stopping(&rig), ["dev"]);
    rig.after(1);
    assert_eq!(why(&rig).kind, kind::NOT_STOPPED);
    assert!(stopping(&rig).is_empty());
    // It ends by itself later, which nobody did.
    rig.say(json!({"type": "background", "tasks": ["watch"]}));
    assert!(rig.said().is_empty());

    let mut acp = Rig::running_of(AgentKind::OpenCode);
    acp.say(json!({"type": "background", "tasks": ["dev"]}));
    let mut offer = acp.chat.talk.conversation.offer().clone();
    offer.abilities.stop_steps = false;
    acp.chat.talk.conversation.set_offer(offer);
    let refused = acp.chat.stop_step(&dev, user());
    assert_eq!(kind_of(refused), kind::NOT_STOPPED);
}
