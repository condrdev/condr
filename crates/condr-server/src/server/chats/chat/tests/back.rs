use super::*;
use condr_core::chat::{Marker, Until};

fn until(last: &str, next: Option<&str>) -> Option<Until> {
    Some(Until {
        last: TurnId::new(last),
        next: next.map(TurnId::new),
    })
}

impl Rig {
    /// One Turn after another, each message with its answer.
    fn talked(turns: std::ops::RangeInclusive<u128>) -> Self {
        let mut rig = Self::running();
        rig.say(json!({"type": "title", "title": "Rows"}));
        for id in turns {
            rig.send(id, &format!("m{id}")).unwrap();
            rig.begin(id);
            let answer = format!("a{id}");
            rig.say(json!({"type": "says", "id": answer, "turn": format!("t{id}"), "text": "x"}));
            rig.finish(id, "completed");
        }
        rig
    }

    fn send_instead(&mut self, id: u128, of: u128, end_others: bool) -> Result<(), Failure> {
        let parts = vec![MessagePart::Text(format!("m{id}"))];
        let entry = message_entry(MessageId::from_u128(of));
        let id = MessageId::from_u128(id);
        let sent = self
            .chat
            .send_instead(id, parts, &entry, end_others, user());
        self.settle();
        self.over();
        sent
    }

    /// The process that was to end has.
    fn over(&mut self) {
        self.chat.ended(self.chat.generation());
        self.settle();
    }

    /// The messages and answers here, by name.
    fn talk(&self) -> Vec<String> {
        let entries = self.chat.talk.conversation.entries();
        let named = entries.filter_map(|entry| match &entry.content {
            EntryContent::User(message) => Some(plain_text(&message.parts)),
            EntryContent::Answer { .. } => Some(entry.id.as_str().to_owned()),
            _ => None,
        });
        named.collect()
    }

    /// The events a record of this conversation has.
    fn record(&self) -> Vec<Event> {
        let conversation = &self.chat.talk.conversation;
        let events = conversation.turns().flat_map(|turn| {
            let started = Event::TurnStarted {
                id: turn.id.clone(),
                message: turn.message,
                at: None,
            };
            let entries = conversation.entries();
            let entries = entries.filter(|entry| entry.turn.as_ref() == Some(&turn.id));
            let put = entries.map(|entry| Event::Put(Box::new(entry.clone())));
            let ended = Event::TurnEnded {
                id: turn.id.clone(),
                outcome: turn.outcome,
                detail: None,
                at: None,
                goes_on: Vec::new(),
            };
            std::iter::once(started).chain(put).chain([ended])
        });
        events.collect()
    }
}

#[test]
fn a_message_takes_the_place_of_another_once_the_agent_is_there() {
    let mut rig = Rig::talked(1..=3);
    rig.send_instead(9, 2, false).unwrap();
    assert_eq!(rig.ends, 1);
    let start = &rig.jobs[0].start;
    assert!(matches!(&start.conversation, Which::Resume(id) if id == "s1"));
    assert_eq!(start.until, until("t1", Some("t2")));
    assert!(!start.load, "it is here");
    rig.start();
    assert_eq!(rig.talk(), ["m1", "a1", "m2", "a2", "m3", "a3"]);
    let epoch = rig.chat.talk.conversation.epoch();
    rig.say(json!({"type": "ready"}));
    assert_eq!(rig.talk(), ["m1", "a1", "m9"]);
    assert_ne!(rig.chat.talk.conversation.epoch(), epoch);
    assert_eq!(rig.given(), ["m1", "m2", "m3", "m9"]);
    rig.begin(9);
    rig.finish(9, "completed");
    // What follows goes on from there.
    rig.send(10, "m10").unwrap();
    assert_eq!(rig.given().last(), Some(&"m10"));
    assert!(rig.jobs.is_empty());
}

#[test]
fn an_edit_cuts_the_turn_under_way_and_goes_before_the_queue() {
    let mut rig = Rig::talked(1..=1);
    rig.send(2, "m2").unwrap();
    rig.begin(2);
    rig.send(3, "m3").unwrap();
    rig.send_instead(9, 2, false).unwrap();
    assert_eq!(rig.ends, 1);
    assert_eq!(rig.turn(2).outcome, TurnOutcome::Interrupted);
    assert_eq!(rig.chat.paused(), None);
    rig.start();
    rig.say(json!({"type": "ready"}));
    assert_eq!(rig.talk(), ["m1", "a1", "m9"]);
    assert_eq!(rig.given(), ["m1", "m2", "m9"]);
    rig.begin(9);
    rig.finish(9, "completed");
    assert_eq!(rig.given(), ["m1", "m2", "m9", "m3"]);
}

#[test]
fn nothing_before_the_edited_message_is_a_new_conversation() {
    let mut rig = Rig::talked(1..=2);
    rig.send_instead(9, 1, false).unwrap();
    let start = &rig.jobs[0].start;
    assert!(matches!(start.conversation, Which::New(_)));
    assert_eq!(start.until, None);
    rig.start();
    rig.say(json!({"type": "session", "id": "s2"}));
    rig.say(json!({"type": "ready"}));
    assert_eq!(rig.talk(), ["m9"]);
    assert_eq!(rig.chat.title().as_deref(), Some("m9"));
    assert_eq!(rig.chat.session(), Some("s2"));
}

#[test]
fn an_agent_that_cannot_go_back_leaves_everything_as_it_was() {
    let mut rig = Rig::talked(1..=2);
    rig.send_instead(9, 2, false).unwrap();
    rig.start();
    rig.chat
        .exited(rig.chat.generation(), "it has no such place");
    rig.settle();
    assert!(rig.chat.problem().is_some());
    let record = rig.record();
    assert_eq!(rig.talk(), ["m1", "a1", "m2", "a2"]);
    // It comes back as what it was to be, and the next message goes on at the end.
    let of = rig.chat.queue.iter().last().unwrap().replaces.clone();
    assert_eq!(of.unwrap().entry, message_entry(MessageId::from_u128(2)));
    let parts = rig.chat.take_back(MessageId::from_u128(9)).unwrap();
    assert_eq!(plain_text(&parts), "m9");
    rig.settle();
    rig.send(10, "m10").unwrap();
    assert_eq!(rig.jobs.last().unwrap().start.until, None);
    rig.start_with(record, RecordRead::Whole);
    rig.say(json!({"type": "ready"}));
    assert_eq!(rig.talk(), ["m1", "a1", "m2", "a2", "m10"]);
}

#[test]
fn an_edit_the_agent_refuses_is_on_hold_with_the_reason() {
    let refusal = json!({"type": "at_once", "at_once": [
        {"type": "undelivered", "message": MessageId::from_u128(9).to_string()},
        {"type": "started", "turn": "none"},
        {"type": "ended", "turn": "none", "outcome": "failed", "detail": "no quota"},
    ]});
    let reason = (AgentState::Error, Some("no quota".to_owned()));
    let held = |rig: &Rig| {
        assert_eq!(rig.chat.paused(), Some(PauseReason::TurnFailed));
        assert_eq!(rig.state(), reason);
        assert_eq!(rig.chat.queued(), 1);
        let last = rig.chat.talk.conversation.turns().next_back().unwrap();
        assert_eq!(last.detail.as_deref(), Some("no quota"));
    };

    let mut rig = Rig::talked(1..=2);
    let record = rig.record();
    rig.send_instead(9, 2, false).unwrap();
    rig.start();
    rig.say(json!({"type": "ready"}));
    assert_eq!(rig.given().last(), Some(&"m9"));
    rig.say(refusal.clone());
    // The Agent may have let go of the rest or not.
    rig.over();
    rig.start_with(record, RecordRead::Whole);
    rig.say(json!({"type": "ready"}));
    held(&rig);
    assert_eq!(rig.talk(), ["m1", "a1", "m2", "a2"]);
    assert_eq!(rig.given(), ["m1", "m2", "m9"]);
    assert!(rig.jobs.is_empty(), "it is not tried again and again");
    // It goes once someone says so.
    rig.chat.go_on(Origin::Desktop).unwrap();
    rig.settle();
    rig.over();
    rig.start();
    rig.say(json!({"type": "ready"}));
    assert_eq!(rig.talk(), ["m1", "a1", "m9"]);
    assert_eq!(rig.given(), ["m1", "m2", "m9", "m9"]);

    // The first one's is in a conversation of its own already.
    let mut rig = Rig::talked(1..=2);
    rig.send_instead(9, 1, false).unwrap();
    rig.start();
    rig.say(json!({"type": "session", "id": "s2"}));
    rig.say(json!({"type": "ready"}));
    let ends = rig.ends;
    rig.say(refusal);
    held(&rig);
    assert_eq!((rig.ends, rig.jobs.len()), (ends, 0));
    rig.chat.go_on(Origin::Desktop).unwrap();
    rig.settle();
    assert_eq!(rig.given(), ["m1", "m2", "m9", "m9"]);
    assert_eq!(rig.talk(), ["m9"]);
}

#[test]
fn what_was_sent_and_began_nothing_yet_is_interrupted_by_an_edit() {
    let sent = || {
        let mut rig = Rig::talked(1..=2);
        rig.send(3, "m3").unwrap();
        assert_eq!(rig.given().last(), Some(&"m3"));
        rig.send_instead(9, 2, false).unwrap();
        let waited = rig.chat.waited(MessageId::from_u128(3));
        let Some(Ok(ChatWaited::Ended { turn, .. })) = waited else {
            panic!("{waited:?}");
        };
        assert_eq!(turn.outcome, TurnOutcome::Interrupted);
        rig.start();
        rig
    };
    let mut rig = sent();
    rig.say(json!({"type": "ready"}));
    assert_eq!(rig.talk(), ["m1", "a1", "m9"]);
    let state = |rig: &Rig| rig.rows[&MessageId::from_u128(3)].state;
    assert_eq!(state(&rig), MessageState::Delivered);

    // Nor is it lost where the Agent cannot go back.
    let mut rig = sent();
    let record = Rig::talked(1..=2).record();
    rig.chat.exited(rig.chat.generation(), "no such place");
    rig.settle();
    assert_eq!(rig.talk(), ["m1", "a1", "m2", "a2", "m3"]);
    assert_eq!(state(&rig), MessageState::Unconfirmed);
    rig.chat.take_back(MessageId::from_u128(9)).unwrap();
    rig.settle();
    rig.send(10, "m10").unwrap();
    rig.start_with(record, RecordRead::Whole);
    assert_eq!(rig.talk(), ["m1", "a1", "m2", "a2", "m3"]);
}

#[test]
fn an_agent_on_its_way_back_is_at_work() {
    let mut rig = Rig::talked(1..=1);
    rig.send(2, "m2").unwrap();
    rig.begin(2);
    let parts = vec![MessagePart::Text("m9".into())];
    let of = message_entry(MessageId::from_u128(2));
    let id = MessageId::from_u128(9);
    rig.chat
        .send_instead(id, parts, &of, false, user())
        .unwrap();
    let working = (AgentState::Working, None);
    assert_eq!(rig.state(), working);
    rig.settle();
    assert_eq!(rig.state(), working);
    rig.over();
    assert_eq!(rig.state(), working);
    rig.start();
    assert_eq!(rig.state(), working);
    rig.say(json!({"type": "ready"}));
    rig.begin(9);
    assert_eq!(rig.state(), working);
    rig.finish(9, "completed");
    assert_eq!(rig.state(), (AgentState::Done, None));
}

#[test]
fn an_edit_interrupted_on_its_way_waits_with_everything_as_it_was() {
    for started in [false, true] {
        let mut rig = Rig::talked(1..=2);
        rig.send_instead(9, 2, false).unwrap();
        if started {
            rig.start();
        }
        rig.chat.interrupt(user());
        rig.settle();
        if !started {
            rig.start();
        }
        rig.say(json!({"type": "ready"}));
        assert_eq!(rig.talk(), ["m1", "a1", "m2", "a2"]);
        assert_eq!(rig.given(), ["m1", "m2"]);
        assert_eq!(rig.state(), (AgentState::Idle, None));
        rig.chat.go_on(Origin::Desktop).unwrap();
        rig.settle();
        assert_eq!(rig.given(), ["m1", "m2", "m9"]);
        assert_eq!(rig.talk(), ["m1", "a1", "m9"]);
    }
}

#[test]
fn only_what_stays_hears_its_answers() {
    let mut rig = Rig::talked(1..=1);
    let ask = |id: &str, turn: &str| json!({"type": "asks", "id": id, "turn": turn, "input": "plan", "blocking": false});
    rig.say(ask("r1", "t1"));
    rig.send(2, "m2").unwrap();
    rig.begin(2);
    rig.say(ask("r2", "t2"));
    rig.finish(2, "completed");
    rig.chat.exited(rig.chat.generation(), "");
    rig.settle();
    let answer = |rig: &mut Rig, id: &str| {
        let answered = rig
            .chat
            .answer(&EntryId::new(id), RequestAnswer::Allow, user());
        rig.settle();
        answered.unwrap();
    };
    answer(&mut rig, "r2");
    rig.send_instead(9, 2, false).unwrap();
    rig.start();
    rig.say(json!({"type": "ready"}));
    assert_eq!(rig.talk(), ["m1", "a1", "m9"]);
    assert!(!rig.told.iter().any(|line| line["type"] == "answer"));
}

#[test]
fn a_message_taken_back_leaves_no_agent_where_it_was_to_go() {
    let mut rig = Rig::talked(1..=2);
    rig.send_instead(9, 2, false).unwrap();
    rig.start();
    rig.say(json!({"type": "untrusted"}));
    rig.chat.take_back(MessageId::from_u128(9)).unwrap();
    rig.settle();
    let ends = rig.ends;
    assert_eq!(ends, 2);
    rig.over();
    rig.chat.trust(user()).unwrap();
    rig.settle();
    assert_eq!(rig.jobs.last().unwrap().start.until, None);
}

#[test]
fn what_began_no_turn_of_its_own_or_cannot_be_gone_back_to_is_not_edited() {
    let mut rig = Rig::talked(1..=1);
    rig.send(2, "/compact").unwrap();
    rig.begin(2);
    rig.finish(2, "completed");
    let mut compacted = rig
        .chat
        .talk
        .conversation
        .entry(&EntryId::new("a1"))
        .unwrap()
        .clone();
    compacted.id = EntryId::new("c");
    compacted.turn = Some(TurnId::new("t2"));
    compacted.content = EntryContent::Marker(Marker {
        kind: MarkerKind::Compacted,
        text: String::new(),
        by: None,
    });
    let put = Event::Put(Box::new(compacted));
    rig.chat.talk.apply(put, &Default::default(), None);
    rig.send(3, "m3").unwrap();
    rig.begin(3);
    rig.send_parts(4, vec![MessagePart::Text("m4".into())], true)
        .unwrap();
    for (id, kind) in [
        // Claude Code goes back past no compaction.
        (1, kind::CANNOT_EDIT),
        (2, kind::CANNOT_EDIT),
        (4, kind::CANNOT_EDIT),
        (77, kind::MESSAGE_NOT_FOUND),
    ] {
        assert_eq!(kind_of(rig.send_instead(9, id, false)), kind, "{id}");
    }
    assert_eq!(rig.ends, 0);
    // One at a time.
    rig.send_instead(9, 3, false).unwrap();
    assert_eq!(kind_of(rig.send_instead(10, 3, false)), kind::AGENT_BUSY);

    let mut rig = Rig::running_of(AgentKind::Grok);
    rig.send(1, "m1").unwrap();
    rig.begin(1);
    rig.finish(1, "completed");
    assert_eq!(kind_of(rig.send_instead(9, 1, false)), kind::CANNOT_EDIT);
    assert_eq!(kind_of(rig.chat.forked(None)), kind::CANNOT_FORK);
}

#[test]
fn what_the_agent_left_running_ends_with_an_edit_only_once_someone_said_so() {
    let mut rig = Rig::talked(1..=2);
    rig.say(json!({"type": "background", "tasks": ["npm run dev"]}));
    let refused = rig.send_instead(9, 2, false).unwrap_err();
    assert_eq!(refused.kind, kind::OTHER_PROCESSES);
    assert_eq!((rig.ends, rig.chat.queued()), (0, 0));
    rig.send_instead(9, 2, true).unwrap();
    assert_eq!(rig.ends, 1);
}

#[test]
fn an_edit_a_restart_came_before_goes_on_as_one() {
    let mut before = Rig::talked(1..=2);
    before.send_instead(9, 2, false).unwrap();
    let rows: Vec<_> = before.rows.clone().into_iter().collect();
    let restored = |record: Vec<Event>| {
        let mut rig = Rig::new(Some("s1"));
        rig.chat.restore(None, rows.clone(), Vec::new());
        rig.chat.go_on(Origin::Desktop).unwrap();
        rig.settle();
        let job = rig.jobs.pop().unwrap();
        assert!(job.start.load);
        assert_eq!(job.start.until, None, "the conversation is not here yet");
        let mut talk = Talk::new(job.epoch);
        for event in record {
            talk.apply(event, &job.actors, None);
        }
        rig.chat.read(job.generation, talk, RecordRead::Whole);
        let adapter = Box::new(FakeAdapter::new(job.start));
        rig.chat.started(job.generation, adapter);
        rig.chat.recorded(job.generation, true);
        rig.settle();
        rig.say(json!({"type": "ready"}));
        rig
    };
    let mut rig = restored(before.record());
    rig.over();
    assert_eq!(rig.given(), [""; 0]);
    let start = &rig.jobs.last().expect("another start, at the place").start;
    assert_eq!(start.until, until("t1", Some("t2")));
    rig.start();
    rig.say(json!({"type": "ready"}));
    assert_eq!(rig.talk(), ["m1", "a1", "m9"]);

    // The Agent went back before, and the message never came.
    let rig = restored(Rig::talked(1..=1).record());
    assert_eq!(rig.given(), ["m9"]);
    assert_eq!(rig.talk(), ["m1", "a1", "m9"]);
}

#[test]
fn a_fork_begins_as_the_conversation_up_to_a_turn_and_is_its_own_from_its_first_message() {
    let mut rig = Rig::talked(1..=2);
    rig.send(3, "m3").unwrap();
    rig.begin(3);
    let forked = |turn: Option<&str>| rig.chat.forked(turn.map(TurnId::new).as_ref());
    let point = |turn| forked(turn).unwrap().fork_of.unwrap();
    assert_eq!(point(None).session_id, "s1");
    assert_eq!(Some(point(None).until), until("t2", Some("t3")));
    assert_eq!(Some(point(Some("t1")).until), until("t1", Some("t2")));
    assert_eq!(kind_of(forked(Some("t3"))), kind::AGENT_BUSY);
    assert_eq!(kind_of(forked(Some("t7"))), kind::NO_CONVERSATION);

    let content = forked(Some("t1")).unwrap();
    let mut fork = Rig::running();
    fork.told.clear();
    fork.chat = Chat::new(&content, "/work".into(), rig.chat.now);
    fork.chat.wake();
    fork.settle();
    let start = &fork.jobs[0].start;
    let Which::Fork { from, title, .. } = &start.conversation else {
        panic!("{:?}", start.conversation);
    };
    assert_eq!((from.as_str(), title.as_deref()), ("s1", Some("Rows")));
    assert_eq!(start.until, until("t1", Some("t2")));
    let job = fork.jobs.pop().unwrap();
    let mut talk = Talk::new(job.epoch);
    for event in rig.record() {
        talk.apply(event, &job.actors, None);
    }
    talk.branch_off(job.start.until.as_ref(), job.epoch);
    fork.chat.read(job.generation, talk, RecordRead::Whole);
    assert_eq!(fork.talk(), ["m1", "a1"]);
    let adapter = Box::new(FakeAdapter::new(job.start));
    fork.chat.started(job.generation, adapter);
    fork.chat.recorded(job.generation, true);
    fork.say(json!({"type": "ready"}));
    // Nobody said anything in it, so that is still where it begins.
    assert_eq!(fork.chat.content().fork_of, content.fork_of);
    fork.send(5, "m5").unwrap();
    fork.say(json!({"type": "session", "id": "s2"}));
    let content = fork.chat.content();
    assert_eq!(
        (content.session_id.as_deref(), content.fork_of),
        (Some("s2"), None)
    );
    assert_eq!(fork.given(), ["m5"]);
}

#[test]
fn a_fork_is_called_by_the_next_number_that_is_free() {
    let none = |_: &str| false;
    assert_eq!(fork_title("Rows", none), "Rows (2)");
    assert_eq!(
        fork_title("Rows (2)", |title| title == "Rows (2)"),
        "Rows (3)"
    );
    assert_eq!(fork_title("Rows (draft)", none), "Rows (draft) (2)");
}
