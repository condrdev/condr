//! The rules, with Chats that do as they are told (ADR 0120).

use super::*;
use condr_core::chat::Origin;
use condr_core::group::read_wake;
use condr_core::{ChatContent, GroupContent, Role, RoleSettings};

/// A group of `lead`, `dev` and `review`, and what each Chat does.
struct Rig {
    group: Group,
    content: GroupContent,
    chats: BTreeMap<PaneId, View>,
    /// Every message a Chat was given, as who it went to and its parts.
    given: Vec<(String, Vec<MessagePart>)>,
    effects: Vec<Effect>,
    turns: u32,
}

fn team() -> Team {
    let role = |name: &str, leader| Role {
        name: name.into(),
        agent: AgentKind::Claude,
        description: format!("{name}s"),
        prompt: format!("You are the {name}."),
        leader,
        settings: RoleSettings::default(),
    };
    Team {
        id: None,
        name: "pair".into(),
        description: String::new(),
        max_members: 4,
        roles: vec![
            role("lead", true),
            role("dev", false),
            role("review", false),
        ],
    }
}

fn user() -> Sender {
    Sender {
        kind: SenderKind::User,
        name: None,
        origin: Origin::Desktop,
    }
}

fn builder() -> Sender {
    Sender {
        kind: SenderKind::Agent,
        name: Some("builder".into()),
        origin: Origin::Cli,
    }
}

fn text(text: &str) -> Vec<MessagePart> {
    vec![MessagePart::Text(text.into())]
}

impl Rig {
    fn new() -> Self {
        let members = team().roles.into_iter().map(|role| {
            let chat = ChatContent::new(role.agent, "/work".into());
            (role.name.clone(), role.name, role.leader, chat)
        });
        let content = GroupContent::new("pair".into(), members.collect()).unwrap();
        let group = Group::open(team(), None, &content.members, 1);
        let panes = group.panes().map(|pane| (pane, View::default()));
        Self {
            chats: panes.collect(),
            content,
            group,
            given: Vec::new(),
            effects: Vec::new(),
            turns: 0,
        }
    }

    fn pane(&self, name: &str) -> PaneId {
        self.content.member(name).unwrap().pane()
    }

    fn chat(&mut self, name: &str) -> &mut View {
        let pane = self.pane(name);
        self.chats.get_mut(&pane).unwrap()
    }

    /// As the Server does after everything that happens.
    fn settle(&mut self) {
        loop {
            for (pane, view) in self.chats.clone() {
                let (hands, after) = self.group.asks(pane);
                let mut view = view;
                view.hands.retain(|(id, _)| hands.contains(id));
                view.after.take_if(|ended| {
                    let after = after.as_ref();
                    after.is_none_or(|after| *after == ended.turn)
                });
                self.group.look(pane, view);
            }
            let effects = self.group.settle();
            if effects.is_empty() {
                return;
            }
            for effect in effects {
                if let Effect::Give {
                    pane, id, parts, ..
                } = &effect
                {
                    let name = self.group.member(*pane).unwrap().name;
                    self.given.push((name, parts.clone()));
                    let chat = self.chats.get_mut(pane).unwrap();
                    chat.hands.push((*id, HandState::UnderWay));
                    (chat.busy, chat.working, chat.paused) = (true, true, false);
                    chat.problem = false;
                    chat.state = AgentState::Working;
                }
                self.effects.push(effect);
            }
        }
    }

    fn try_say(&mut self, from: Sender, said: &str, steer: bool) -> Result<Said, Failure> {
        let said = self.group.say(Saying {
            id: MessageId::from_uuid(uuid::Uuid::new_v4()),
            pane: (from.kind == SenderKind::Agent).then_some(PaneId::from_u64(900)),
            from,
            parts: text(said),
            to: Vec::new(),
            reply_to: None,
            steer,
            forwarded: false,
        });
        self.settle();
        said
    }

    fn say(&mut self, said: &str) -> Said {
        self.try_say(user(), said, false).unwrap()
    }

    /// The Turn under way in the Chat of `name` ends.
    fn end(&mut self, name: &str, outcome: TurnOutcome, answer: Option<&str>) {
        self.turns += 1;
        let ended = Ended {
            turn: TurnId::new(format!("t{}", self.turns)),
            outcome,
            detail: (outcome == TurnOutcome::Failed).then(|| "over the limit".into()),
            answer: answer.map(str::to_owned),
            changed: None,
            by: (outcome == TurnOutcome::Interrupted).then(user),
        };
        let chat = self.chat(name);
        for (_, state) in &mut chat.hands {
            if *state == HandState::UnderWay {
                *state = HandState::Ended(ended.clone());
            }
        }
        (chat.busy, chat.working) = (false, false);
        chat.paused = outcome != TurnOutcome::Completed;
        chat.state = match outcome {
            TurnOutcome::Failed => AgentState::Error,
            _ => AgentState::Idle,
        };
        self.settle();
    }

    fn answer(&mut self, name: &str, answer: &str) {
        self.end(name, TurnOutcome::Completed, Some(answer));
    }

    /// Who was given what since the last time, as it was said.
    fn woken(&mut self) -> Vec<String> {
        let given = std::mem::take(&mut self.given).into_iter();
        let given = given.map(|(name, parts)| {
            let said = read_wake(&parts).expect("only the group gives it anything");
            let said = said.iter().map(|said| {
                let text = plain_text(&said.parts);
                format!("{}: {text}", said.from)
            });
            format!("{name} <- {}", said.collect::<Vec<_>>().join(" | "))
        });
        given.collect()
    }

    /// All that `name` read the last time it was given anything.
    fn read(&self, name: &str) -> String {
        let mut given = self.given.iter().rev();
        plain_text(&given.find(|(to, _)| to == name).unwrap().1)
    }

    /// The last `count` entries, each as a line.
    fn log(&self, count: usize) -> Vec<String> {
        let entries: Vec<&GroupEntry> = self.group.entries().collect();
        let line = |entry: &&GroupEntry| match &entry.content {
            GroupEntryContent::Message(message) => {
                let from = message.from.name.as_deref().unwrap_or(USER);
                let void = match message.undelivered.as_slice() {
                    [] => String::new(),
                    names => format!(" (not to {})", names.join(", ")),
                };
                let to = message.to.join(", ");
                format!("{from} -> {to}: {}{void}", plain_text(&message.parts))
            }
            GroupEntryContent::Silent { member } => format!("{member} is silent"),
            GroupEntryContent::Failed { member, detail } => format!("{member} failed: {detail}"),
            GroupEntryContent::Stopped { member, .. } => {
                format!("{} stopped", member.as_deref().unwrap_or("all"))
            }
            GroupEntryContent::Left { member } => format!("{member} left"),
            GroupEntryContent::Joined { member, .. } => format!("{member} joined"),
            other => format!("{other:?}"),
        };
        entries[entries.len().saturating_sub(count)..]
            .iter()
            .map(line)
            .collect()
    }

    fn state(&self) -> (AgentState, Option<String>) {
        let snapshot = self.group.snapshot();
        (snapshot.state, snapshot.detail)
    }

    /// The Server restarts: every Chat is at rest, with its conversation unread.
    fn restart(&mut self) {
        let record = self.group.record();
        let entries = self.group.entries().cloned().collect();
        self.group = Group::restore(record, entries, &self.content.members, 9);
        for chat in self.chats.values_mut() {
            let was = std::mem::take(chat);
            if was.state == AgentState::Error {
                (chat.state, chat.detail, chat.paused) = (was.state, was.detail, true);
                chat.cut = was.cut;
            }
        }
        self.effects.clear();
        self.settle();
    }
}

#[test]
fn a_message_wakes_whom_it_names_or_the_leader() {
    let mut rig = Rig::new();
    assert!(rig.log(9).is_empty());
    assert!(rig.given.is_empty(), "nobody starts before someone speaks");

    assert_eq!(rig.say("fix it").to, ["lead"]);
    assert_eq!(rig.woken(), ["lead <- user: fix it"]);
    rig.answer("lead", "done");
    assert_eq!(rig.log(2), ["user -> lead: fix it", "lead -> : done"]);

    rig.say("改好了@dev看一下，@review 也看");
    assert_eq!(rig.woken().len(), 2);
    rig.answer("dev", "ok");
    rig.answer("review", "ok");
    assert_eq!(rig.say("@所有人 stop here").to, ["lead", "dev", "review"]);
    for name in ["lead", "dev", "review"] {
        rig.answer(name, NO_REPLY);
    }
    // It does not stick to who was named last, and a name the group lacks is text.
    assert_eq!(rig.say("@nobody and now?").to, ["lead"]);
    rig.answer("lead", "well");

    // A reply goes to who wrote it, unless someone is named.
    let by_dev = rig.group.entries().find(|entry| {
        matches!(&entry.content, GroupEntryContent::Message(m) if m.from.name.as_deref() == Some("dev"))
    });
    let by_dev = by_dev.unwrap().id;
    let mut reply = |said: &str| {
        let id = MessageId::from_uuid(uuid::Uuid::new_v4());
        rig.group.say(Saying {
            id,
            from: user(),
            pane: None,
            parts: text(said),
            to: Vec::new(),
            reply_to: Some(by_dev),
            steer: false,
            forwarded: false,
        })
    };
    assert_eq!(reply("why?").unwrap().to, ["dev"]);
    assert_eq!(reply("@review why?").unwrap().to, ["review"]);
}

#[test]
fn a_message_sent_twice_is_said_once_and_an_empty_one_or_one_to_nobody_not_at_all() {
    let mut rig = Rig::new();
    let id = MessageId::from_u128(7);
    let saying = |parts, to: &[&str], id| Saying {
        id,
        from: user(),
        pane: None,
        parts,
        to: to.iter().map(|name| (*name).to_owned()).collect(),
        reply_to: None,
        steer: false,
        forwarded: false,
    };
    let first = rig.group.say(saying(text("hi"), &["dev"], id)).unwrap();
    assert_eq!(
        rig.group.say(saying(text("hi"), &["dev"], id)).unwrap(),
        first
    );
    assert_eq!(rig.log(9).len(), 1);
    let refused = |rig: &mut Rig, parts, to| {
        let failure = rig.group.say(saying(parts, to, MessageId::from_u128(8)));
        failure.unwrap_err().kind
    };
    assert_eq!(refused(&mut rig, text(" \n"), &[]), kind::INVALID_MESSAGE);
    assert_eq!(
        refused(&mut rig, text("x"), &["ops"]),
        kind::MEMBER_NOT_FOUND
    );
    assert_eq!(
        refused(&mut rig, text("x"), &["requester"]),
        kind::MEMBER_NOT_FOUND
    );
    let long = text(&"x".repeat(MAX_TEAM_MESSAGE_BYTES + 1));
    assert_eq!(refused(&mut rig, long, &[]), kind::INVALID_MESSAGE);
    assert_eq!(rig.log(9).len(), 1);
}

/// The Leader asks two, hears both answers at once, and what it makes of them is the person's.
#[test]
fn an_answer_goes_to_who_asked_and_wakes_it_once() {
    let mut rig = Rig::new();
    rig.say("build the parser");
    rig.woken();
    rig.answer("lead", "@dev write it, @review read it");
    assert_eq!(
        rig.woken(),
        [
            "dev <- lead: @dev write it, @review read it",
            "review <- lead: @dev write it, @review read it"
        ]
    );
    assert_eq!(rig.state().0, AgentState::Working);
    rig.answer("dev", "written");
    assert_eq!(rig.woken(), ["lead <- dev: written"]);
    rig.answer("review", "one thing is wrong");
    assert!(rig.woken().is_empty(), "the Leader works, so it waits");
    rig.answer("lead", "dev is done");
    assert_eq!(rig.woken(), ["lead <- review: one thing is wrong"]);
    rig.answer("lead", "all done");
    // Neither of its last two wakes anyone: they answer an answer.
    assert!(rig.woken().is_empty());
    assert_eq!(rig.log(2), ["lead -> : dev is done", "lead -> : all done"]);
    assert_eq!(rig.state(), (AgentState::Done, None));
}

/// It is for the person that a Member works from their message to its answer, a failure and
/// Retry between included, and not when another Member asked.
#[test]
fn the_person_waits_for_whom_they_asked() {
    let mut rig = Rig::new();
    let awaited = |rig: &Rig| {
        let members = rig.group.state().members.into_iter();
        let awaited = members.filter(|member| member.awaited);
        awaited.map(|member| member.name).collect::<Vec<_>>()
    };
    rig.say("fix it");
    assert_eq!(awaited(&rig), ["lead"]);
    rig.answer("lead", "@dev do it");
    assert!(awaited(&rig).is_empty(), "dev works for lead");

    // It waits for what it is at, and is waited for meanwhile.
    rig.say("@dev @review and the docs");
    assert_eq!(awaited(&rig), ["dev", "review"]);
    rig.answer("review", NO_REPLY);
    assert_eq!(awaited(&rig), ["dev"]);
    rig.answer("dev", "done");
    assert_eq!(awaited(&rig), ["dev"]);
    rig.end("dev", TurnOutcome::Failed, None);
    assert_eq!(awaited(&rig), ["dev"]);
    rig.say("@dev go on");
    rig.answer("dev", "done as well");
    assert!(awaited(&rig).is_empty());
}

/// What nobody is to hear is not posted; the person who asked is told so.
#[test]
fn no_reply_is_not_posted() {
    let mut rig = Rig::new();
    rig.say("@dev note it");
    rig.answer("dev", " NO_REPLY\n");
    assert_eq!(rig.log(1), ["dev is silent"]);
    assert_eq!(rig.state().0, AgentState::Done);
    rig.say("go");
    rig.answer("lead", "@dev do it");
    rig.end("dev", TurnOutcome::Completed, None);
    assert_eq!(
        rig.log(1),
        ["lead -> dev: @dev do it"],
        "only the person is told"
    );
}

/// A Turn the Agent begins by itself after the one it was asked for, as for a command it left
/// running, answers too.
#[test]
fn what_an_agent_says_later_by_itself_is_posted() {
    let mut rig = Rig::new();
    rig.say("go");
    rig.answer("lead", "@dev run the tests");
    rig.woken();
    rig.answer("dev", "they run");
    rig.answer("lead", "waiting for them");
    rig.woken();
    rig.chat("dev").after = Some(Ended {
        turn: TurnId::new("own"),
        outcome: TurnOutcome::Completed,
        detail: None,
        answer: Some("they pass".into()),
        changed: None,
        by: None,
    });
    rig.settle();
    assert_eq!(rig.woken(), ["lead <- dev: they pass"]);
    rig.answer("lead", "good");
    assert_eq!(rig.log(1), ["lead -> : good"]);
}

#[test]
fn a_member_reads_how_it_works_once_and_what_was_said_meanwhile() {
    let mut rig = Rig::new();
    rig.say("@dev write the parser");
    let first = rig.read("dev");
    assert!(first.contains("You are the dev."), "{first}");
    assert!(first.contains("@review"), "{first}");
    assert!(!first.contains("<background"), "{first}");
    rig.answer("dev", "written");

    rig.say("@review read it");
    let review = rig.read("review");
    assert!(
        review.contains("[user] @dev write the parser\n[dev] written"),
        "{review}"
    );
    rig.answer("review", "fine");

    rig.say("@dev and the tests?");
    let again = rig.read("dev");
    assert!(!again.contains("You are the dev."), "{again}");
    assert!(
        again.contains("[user] @review read it\n[review] fine"),
        "{again}"
    );
    assert!(!again.contains("[dev]"), "its own is not told it: {again}");
    rig.answer("dev", "too");

    // Compacted, it is told again how it works; in a new conversation, everything.
    rig.chat("dev").conversation = (0, 1);
    rig.settle();
    rig.say("@dev go on");
    let compacted = rig.read("dev");
    assert!(compacted.contains("You are the dev."), "{compacted}");
    assert!(!compacted.contains("write the parser"), "{compacted}");
    rig.answer("dev", "ok");
    rig.chat("dev").conversation = (1, 1);
    rig.settle();
    rig.say("@dev go on");
    let anew = rig.read("dev");
    assert!(anew.contains("You are the dev."), "{anew}");
    assert!(anew.contains("[user] @dev write the parser"), "{anew}");
}

#[test]
fn what_was_said_meanwhile_has_a_limit_and_what_is_asked_has_none() {
    let mut rig = Rig::new();
    for at in 0..5 {
        rig.say(&format!("@dev {at} {}", "字".repeat(3_000)));
        rig.answer("dev", NO_REPLY);
    }
    let asked = "x".repeat(MAX_BACKGROUND_CHARS + 1);
    rig.say(&format!("@review {asked}"));
    let read = rig.read("review");
    assert!(
        read.contains("(3 before these left out"),
        "{}",
        &read[..3_000]
    );
    assert!(!read.contains("@dev 2 ") && read.contains("@dev 3 ") && read.contains("@dev 4 "));
    assert!(read.contains(&asked));
}

/// The person's message to who works waits outside what was said until it is given.
#[test]
fn a_message_to_a_busy_member_waits_and_can_be_taken_back() {
    let mut rig = Rig::new();
    rig.say("one");
    assert!(rig.say("two").queued);
    assert!(rig.say("three").queued);
    rig.woken();
    assert_eq!(rig.log(1), ["user -> lead: one"]);
    let state = rig.group.state();
    assert_eq!((state.queue.len(), state.members[0].waiting), (2, 2));
    let two = state.queue[0].message.id;
    assert_eq!(rig.group.take_back(two).unwrap(), text("two"));
    assert!(
        rig.group
            .take_back(two)
            .unwrap_err()
            .is(kind::MESSAGE_NOT_FOUND)
    );
    rig.say("four");
    rig.answer("lead", "first");
    assert_eq!(rig.woken(), ["lead <- user: three | user: four"]);
    assert_eq!(rig.log(2), ["user -> lead: three", "user -> lead: four"]);
    assert!(rig.group.state().queue.is_empty());
    // Who is free gets it at once, and the other what it missed.
    assert!(!rig.say("@lead @dev five").queued);
    assert_eq!(rig.woken(), ["dev <- user: @lead @dev five"]);
    rig.answer("lead", "second");
    assert_eq!(rig.woken(), ["lead <- user: @lead @dev five"]);
}

#[test]
fn a_steered_message_joins_the_turn_and_its_answer_is_for_both() {
    let mut rig = Rig::new();
    rig.say("one");
    rig.chat("lead").steers = true;
    rig.settle();
    let said = rig.try_say(user(), "two", true).unwrap();
    assert!(!said.queued);
    assert!(matches!(
        rig.effects.last(),
        Some(Effect::Give { steer: true, .. })
    ));
    rig.answer("lead", "both");
    assert_eq!(
        rig.log(3),
        ["user -> lead: one", "user -> lead: two", "lead -> : both"]
    );
    // An Agent that cannot be steered has it wait.
    rig.say("three");
    rig.chat("lead").steers = false;
    rig.settle();
    assert!(rig.try_say(user(), "four", true).unwrap().queued);
}

#[test]
fn members_waking_each_other_come_to_a_limit() {
    let mut rig = Rig::new();
    rig.say("go");
    let (mut at, mut other) = ("lead", "dev");
    for _ in 0..MAX_WAKES {
        rig.answer(at, &format!("@{other} you"));
        (at, other) = (other, at);
    }
    assert_eq!(rig.woken().len(), 1 + MAX_WAKES as usize);
    rig.answer(at, &format!("@{other} you"));
    assert!(rig.woken().is_empty());
    assert_eq!(rig.group.state().paused, Some(GroupPause::Wakes));
    assert_eq!(rig.state(), (AgentState::Blocked, None));
    rig.group.go_on(&user()).unwrap();
    rig.settle();
    assert_eq!(rig.woken().len(), 1);
    assert!(
        rig.group
            .go_on(&user())
            .unwrap_err()
            .is(kind::NOTHING_TO_CONTINUE)
    );

    // An Agent from outside is no Member, and does not count.
    let wakes = rig.group.record().wakes;
    rig.try_say(builder(), "@review you", false).unwrap();
    assert_eq!(rig.woken().len(), 1);
    assert_eq!(rig.group.record().wakes, wakes);
}

/// A failure is the person's to deal with, and the answer after it goes where it would have.
#[test]
fn a_member_that_failed_goes_on_and_answers_who_asked() {
    let mut rig = Rig::new();
    rig.say("go");
    rig.answer("lead", "@dev do it");
    rig.woken();
    rig.end("dev", TurnOutcome::Failed, None);
    assert_eq!(rig.log(1), ["dev failed: over the limit"]);
    assert!(rig.woken().is_empty(), "the Leader is not told");
    assert_eq!(rig.state().0, AgentState::Error);

    // Retry, here or in its own Chat.
    let (dev, id) = (rig.pane("dev"), MessageId::from_u128(3));
    rig.group.went_on(dev, Some(id));
    let chat = rig.chat("dev");
    chat.hands.push((id, HandState::UnderWay));
    (chat.busy, chat.working, chat.paused) = (true, true, false);
    chat.state = AgentState::Working;
    rig.settle();
    rig.answer("dev", "done");
    assert_eq!(rig.woken(), ["lead <- dev: done"]);
}

/// The person may also just speak to it.
#[test]
fn a_message_from_the_person_has_a_stuck_member_try_again() {
    let mut rig = Rig::new();
    rig.say("go");
    rig.answer("lead", "@dev do it");
    rig.end("dev", TurnOutcome::Failed, None);
    rig.woken();
    rig.say("go on without it");
    rig.answer("lead", "@dev still there?");
    assert_eq!(rig.woken().len(), 2, "the person spoke since, so it may");
    rig.end("dev", TurnOutcome::Failed, None);
    assert!(!rig.say("@dev try again").queued);
    rig.woken();
    rig.answer("dev", "here");
    assert_eq!(
        rig.woken(),
        ["lead <- dev: here"],
        "who asked before hears it too"
    );
}

/// A Chat that cannot start says so once, and is tried again by the person's next message.
#[test]
fn a_chat_that_cannot_run_says_so_in_the_group() {
    let mut rig = Rig::new();
    rig.say("@dev go");
    let chat = rig.chat("dev");
    (chat.working, chat.busy, chat.problem) = (false, true, true);
    chat.hands[0].1 = HandState::Waiting;
    (chat.state, chat.detail) = (AgentState::Error, Some("sign in first".into()));
    rig.settle();
    rig.settle();
    assert_eq!(
        rig.log(2),
        ["user -> dev: @dev go", "dev failed: sign in first"]
    );
    rig.woken();
    assert!(!rig.say("@dev signed in").queued);
    assert_eq!(rig.woken(), ["dev <- user: @dev signed in"]);
}

/// What the person interrupts in a Member's own Chat is a quiet line, and it is left alone.
#[test]
fn an_interrupted_member_rests_until_the_person_speaks() {
    let mut rig = Rig::new();
    rig.say("go");
    rig.answer("lead", "@dev do it");
    rig.end("dev", TurnOutcome::Interrupted, Some("half of"));
    assert_eq!(rig.log(1), ["dev stopped"]);
    assert_eq!(rig.state().0, AgentState::Done);
    rig.woken();
    rig.try_say(
        Sender {
            kind: SenderKind::TeamMember,
            name: Some("review".into()),
            origin: Origin::Cli,
        },
        "@dev go on",
        false,
    )
    .unwrap();
    assert!(rig.woken().is_empty(), "no Member undoes it");
    assert_eq!(rig.group.state().paused, Some(GroupPause::Stopped));
    assert_eq!(rig.state().0, AgentState::Blocked, "the person can");
    rig.say("@dev go on");
    assert_eq!(
        rig.woken(),
        ["dev <- review: @dev go on | user: @dev go on"]
    );
}

#[test]
fn stop_drops_what_members_had_for_each_other_and_keeps_the_persons() {
    let mut rig = Rig::new();
    rig.say("go");
    rig.answer("lead", "@dev @review do it");
    rig.answer("dev", "done");
    rig.answer("review", "@dev look here");
    rig.say("and quickly");
    rig.woken();
    // `dev` works on what `review` asked, and `lead` on the answer of `dev`.
    rig.effects.clear();
    rig.group.stop(user());
    for name in ["lead", "dev"] {
        rig.end(name, TurnOutcome::Interrupted, None);
    }
    let interrupted = |effect: &&Effect| matches!(effect, Effect::Interrupt { .. });
    assert_eq!(rig.effects.iter().filter(interrupted).count(), 3);
    assert_eq!(
        rig.log(2),
        [
            "review -> lead, dev: @dev look here (not to lead)",
            "all stopped"
        ],
        "what it began is no failure of each"
    );
    assert!(rig.woken().is_empty());
    assert_eq!(rig.group.state().paused, Some(GroupPause::Stopped));
    assert_eq!(rig.group.state().queue.len(), 1);
    rig.group.go_on(&user()).unwrap();
    rig.settle();
    assert_eq!(rig.woken(), ["lead <- user: and quickly"]);

    // With nothing of the person's waiting, there is nothing to go on with.
    rig.group.stop(user());
    rig.end("lead", TurnOutcome::Interrupted, None);
    assert_eq!(rig.group.state().paused, None);
    let before = rig.log(99).len();
    rig.group.stop(user());
    rig.settle();
    assert_eq!(rig.log(99).len(), before, "nobody worked");
}

/// Taking back the last message a stopped group holds leaves nothing to continue.
#[test]
fn a_stopped_group_goes_on_by_itself_once_nothing_waits() {
    let mut rig = Rig::new();
    rig.say("one");
    rig.say("two");
    rig.group.stop(user());
    rig.end("lead", TurnOutcome::Interrupted, None);
    assert_eq!(rig.group.state().paused, Some(GroupPause::Stopped));
    let two = rig.group.state().queue[0].message.id;
    rig.group.take_back(two).unwrap();
    assert_eq!(rig.group.state().paused, None);
}

/// A restart pauses what was under way; Continue reads the conversation first, which may have
/// the answer already.
#[test]
fn after_a_restart_nothing_goes_on_by_itself() {
    let mut rig = Rig::new();
    rig.say("go");
    rig.answer("lead", "@dev @review do it");
    rig.say("@review faster");
    rig.woken();
    rig.restart();
    assert_eq!(rig.group.state().paused, Some(GroupPause::Restarted));
    assert!(rig.given.is_empty() && rig.effects.is_empty());
    assert_eq!(rig.state(), (AgentState::Blocked, None));

    rig.group.go_on(&user()).unwrap();
    rig.settle();
    let (dev, review) = (rig.pane("dev"), rig.pane("review"));
    assert_eq!(
        rig.effects,
        [Effect::Load { pane: dev }, Effect::Load { pane: review }]
    );
    assert_eq!(rig.state().0, AgentState::Idle, "nothing is done yet");
    rig.effects.clear();
    for name in ["dev", "review"] {
        rig.chat(name).loaded = true;
    }
    rig.settle();
    assert_eq!(
        rig.effects,
        [Effect::GoOn { pane: dev }, Effect::GoOn { pane: review }]
    );

    // One had answered before the crash, and the other goes on.
    let (hands, _) = rig.group.asks(dev);
    rig.chat("dev").hands.push((hands[0], HandState::UnderWay));
    rig.group.went_on(dev, None);
    let id = MessageId::from_u128(5);
    rig.group.went_on(review, Some(id));
    let chat = rig.chat("review");
    chat.hands.push((id, HandState::UnderWay));
    (chat.busy, chat.working) = (true, true);
    rig.answer("dev", "had done it");
    assert_eq!(rig.woken(), ["lead <- dev: had done it"]);
    rig.answer("review", "read it");
    assert_eq!(rig.woken(), ["review <- user: @review faster"]);
    rig.answer("lead", "fine");
    assert_eq!(rig.woken(), ["lead <- review: read it"]);
}

/// The person may speak instead: who they name goes on with it, and the others say that they
/// were cut off.
#[test]
fn speaking_after_a_restart_leaves_the_others_cut_off() {
    let mut rig = Rig::new();
    rig.say("go");
    rig.answer("lead", "@dev @review do it");
    rig.restart();
    rig.woken();
    rig.say("@dev are you there?");
    assert_eq!(rig.group.state().paused, None);
    assert_eq!(rig.woken(), ["dev <- user: @dev are you there?"]);
    assert_eq!(
        rig.log(2),
        [
            "review failed: cut off by a restart of the Server",
            "user -> dev: @dev are you there?"
        ]
    );
    rig.answer("dev", "yes, and done");
    assert_eq!(rig.woken(), ["lead <- dev: yes, and done"]);
}

/// A group at rest, or one the store lost, comes back as it was.
#[test]
fn a_group_at_rest_comes_back_at_rest() {
    let mut rig = Rig::new();
    rig.say("go");
    rig.answer("lead", "done");
    let log = rig.log(99);
    rig.restart();
    assert_eq!(rig.group.state().paused, None);
    assert_eq!(rig.log(99), log);
    assert_eq!(rig.state(), (AgentState::Idle, None));
}

/// What its Agent has not read when the Server goes is no failure, and goes with what the
/// person says next.
#[test]
fn what_nobody_read_before_a_restart_is_given_again() {
    let mut rig = Rig::new();
    rig.say("go");
    rig.answer("lead", "@dev @review do it");
    let hands = ["dev", "review"].map(|name| rig.group.asks(rig.pane(name)).0[0]);
    rig.restart();
    rig.woken();
    rig.chat("dev").hands = vec![(hands[0], HandState::Waiting)];
    rig.settle();
    rig.say("how far are you?");
    let dev = rig.pane("dev");
    let id = hands[0];
    assert!(rig.effects.contains(&Effect::TakeBack { pane: dev, id }));
    assert_eq!(
        rig.woken(),
        [
            "dev <- lead: @dev @review do it",
            "lead <- user: how far are you?"
        ]
        .map(str::to_owned)
        .into_iter()
        .rev()
        .collect::<Vec<_>>()
    );
    assert!(
        rig.log(9)
            .contains(&"review failed: cut off by a restart of the Server".into())
    );
    assert!(!rig.log(9).iter().any(|line| line.starts_with("dev failed")));
}

/// What an Agent from outside asked is held up with the rest.
#[test]
fn stop_holds_up_what_an_agent_from_outside_asked() {
    let mut rig = Rig::new();
    rig.say("go");
    assert!(rig.try_say(builder(), "and this", false).unwrap().queued);
    rig.woken();
    rig.group.stop(user());
    rig.end("lead", TurnOutcome::Interrupted, None);
    assert!(rig.woken().is_empty());
    assert_eq!(rig.group.state().paused, Some(GroupPause::Stopped));
    rig.group.go_on(&user()).unwrap();
    rig.settle();
    assert_eq!(rig.woken(), ["lead <- builder (Pane 900): and this"]);
}

/// The person's message that its Chat had and no Agent read is theirs to take back.
#[test]
fn what_nobody_read_before_stop_can_be_taken_back() {
    let mut rig = Rig::new();
    rig.say("@dev go");
    rig.chat("dev").hands[0].1 = HandState::Waiting;
    (rig.chat("dev").working, rig.chat("dev").busy) = (false, true);
    rig.settle();
    rig.woken();
    rig.group.stop(user());
    (rig.chat("dev").busy, rig.chat("dev").state) = (false, AgentState::Idle);
    rig.settle();
    let state = rig.group.state();
    assert_eq!(state.paused, Some(GroupPause::Stopped));
    assert_eq!((state.queue.len(), state.members[1].waiting), (1, 1));
    let id = state.queue[0].message.id;
    assert_eq!(rig.group.take_back(id).unwrap(), text("@dev go"));
    rig.settle();
    assert_eq!(
        rig.log(2),
        ["user -> dev: @dev go (not to dev)", "all stopped"]
    );
    let state = rig.group.state();
    assert!(state.queue.is_empty() && state.paused.is_none());
    assert!(rig.woken().is_empty());
    // How the group works went with it, so that is told again.
    rig.say("@dev go");
    assert!(rig.read("dev").contains("You are the dev."));
}

/// A new conversation knows nothing of how the group works, which goes with what waited.
#[test]
fn what_waits_for_a_new_conversation_is_given_anew() {
    let mut rig = Rig::new();
    rig.say("@dev one");
    rig.answer("dev", "done");
    rig.say("@dev two");
    let hand = rig.group.asks(rig.pane("dev")).0[0];
    let chat = rig.chat("dev");
    chat.hands = vec![(hand, HandState::Waiting)];
    (chat.busy, chat.working, chat.conversation) = (false, false, (1, 0));
    rig.woken();
    rig.settle();
    assert!(rig.read("dev").contains("You are the dev."));
    assert_eq!(rig.woken(), ["dev <- user: @dev two"]);
}

/// A Turn that failed says so once, whatever else its Chat still has.
#[test]
fn a_failure_is_said_once() {
    let mut rig = Rig::new();
    rig.say("one");
    rig.chat("lead").steers = true;
    rig.settle();
    rig.try_say(user(), "two", true).unwrap();
    rig.chat("lead").hands[1].1 = HandState::Waiting;
    let chat = rig.chat("lead");
    (chat.detail, chat.problem) = (Some("over the limit".into()), true);
    rig.end("lead", TurnOutcome::Failed, None);
    rig.settle();
    let failed = rig
        .log(9)
        .into_iter()
        .filter(|line| line.contains("failed"));
    assert_eq!(failed.collect::<Vec<_>>(), ["lead failed: over the limit"]);
}

/// It would hide what else calls them.
#[test]
fn a_failure_counts_until_the_person_is_here_again() {
    let mut rig = Rig::new();
    rig.say("@dev @review go");
    rig.end("dev", TurnOutcome::Failed, None);
    rig.chat("dev").detail = Some("over the limit".into());
    rig.settle();
    let of_dev = (AgentState::Error, Some("dev: over the limit".into()));
    assert_eq!(rig.state(), of_dev);
    // The latest is the one to tell of, and an answer meanwhile does not take it away.
    rig.chat("review").detail = Some("offline".into());
    rig.end("review", TurnOutcome::Failed, None);
    assert_eq!(rig.state().1, Some("review: offline".into()));

    rig.say("lead, do it yourself");
    assert_eq!(rig.state(), (AgentState::Working, Some("lead".into())));
    rig.answer("lead", "done");
    assert_eq!(rig.state(), (AgentState::Done, None));

    // Who cannot run still is what the person's message waits for.
    rig.chat("dev").problem = true;
    rig.say("@dev go");
    rig.end("dev", TurnOutcome::Failed, None);
    rig.say("@dev once more, @review you too");
    rig.answer("review", "ok");
    rig.end("dev", TurnOutcome::Failed, None);
    assert_eq!(rig.state(), of_dev);
    rig.group.stop(user());
    rig.settle();
    assert_eq!(rig.state(), (AgentState::Idle, None));
}

/// The Chat still says what its last Turn came to until its Agent begins.
#[test]
fn a_chat_that_has_not_begun_is_at_work() {
    let mut rig = Rig::new();
    rig.say("@dev @review go");
    rig.answer("review", "ok");
    rig.end("dev", TurnOutcome::Failed, None);
    rig.say("@dev once more");
    rig.chat("dev").state = AgentState::Error;
    rig.settle();
    assert_eq!(rig.state(), (AgentState::Working, Some("dev".into())));
    rig.chat("dev").state = AgentState::Working;
    rig.settle();
    rig.answer("dev", "done");
    assert_eq!(rig.state(), (AgentState::Done, None));
    // What calls the person since is news, and it was done before.
    rig.chat("dev").state = AgentState::Blocked;
    rig.settle();
    rig.chat("dev").state = AgentState::Idle;
    rig.settle();
    assert_eq!(rig.state(), (AgentState::Idle, None));
}

/// Only the person can know of it, and what they do in a Member's own Chat says so as well.
#[test]
fn a_failure_is_known_once_the_person_acts() {
    let mut rig = Rig::new();
    let fail = |rig: &mut Rig| {
        rig.say("@dev @review go");
        for name in ["review", "dev"] {
            rig.chat(name).detail = Some("over the limit".into());
            rig.end(name, TurnOutcome::Failed, None);
        }
        rig.woken();
    };
    let of = |name: &str| (AgentState::Error, Some(format!("{name}: over the limit")));
    fail(&mut rig);
    rig.try_say(builder(), "@dev again", false).unwrap();
    rig.group.go_on(&builder()).unwrap();
    rig.settle();
    assert_eq!(rig.woken().len(), 1);
    rig.answer("dev", "done");
    assert_eq!(rig.state(), of("review"));

    // A restart forgets neither that it is to be told of nor that it was.
    fail(&mut rig);
    rig.restart();
    assert_eq!(rig.state(), of("dev"));
    rig.group.person_acts_on(rig.pane("dev"));
    rig.settle();
    assert_eq!(rig.state(), of("dev"), "until that Chat does what they ask");
    rig.chat("dev").state = AgentState::Idle;
    rig.settle();
    let (state, _) = rig.state();
    assert_ne!(state, AgentState::Error);
    rig.restart();
    assert_eq!(rig.state().0, state);
}

/// What a Chat has in its own queue is let go first, and then what the group has for it.
#[test]
fn continue_lets_a_members_own_queue_go_on() {
    let mut rig = Rig::new();
    rig.say("@dev go");
    rig.end("dev", TurnOutcome::Interrupted, None);
    // The person's own message waits there.
    rig.chat("dev").busy = true;
    rig.say("@review two");
    rig.answer("review", "ok");
    rig.try_say(builder(), "@dev three", false).unwrap();
    assert_eq!(rig.group.state().paused, Some(GroupPause::Stopped));
    rig.effects.clear();
    rig.group.go_on(&user()).unwrap();
    rig.settle();
    let dev = rig.pane("dev");
    assert_eq!(rig.effects, [Effect::GoOn { pane: dev }]);
}

/// What was to join the Turn goes back into the Chat's queue, where it waits.
#[test]
fn a_message_an_interrupted_chat_has_not_read_waits_for_continue() {
    let interrupted = |outcome| {
        let mut rig = Rig::new();
        rig.say("@dev go");
        rig.chat("dev").steers = true;
        rig.settle();
        rig.try_say(user(), "@dev that too", true).unwrap();
        rig.woken();
        rig.chat("dev").hands[1].1 = HandState::Waiting;
        rig.end("dev", outcome, None);
        rig.chat("dev").busy = true;
        rig.settle();
        assert_eq!(rig.group.state().paused, Some(GroupPause::Stopped));
        rig
    };
    let mut rig = interrupted(TurnOutcome::Interrupted);
    assert_eq!(rig.log(1), ["dev stopped"]);
    assert_eq!(rig.state(), (AgentState::Blocked, None));
    rig.effects.clear();
    rig.group.go_on(&user()).unwrap();
    rig.settle();
    let dev = rig.pane("dev");
    assert_eq!(rig.effects, [Effect::GoOn { pane: dev }]);

    // What the person writes to it next lets it go on as well.
    let mut rig = interrupted(TurnOutcome::Interrupted);
    rig.say("@dev and this");
    assert_eq!(rig.woken(), ["dev <- user: @dev and this"]);
    assert_eq!(rig.group.state().paused, None);

    let rig = interrupted(TurnOutcome::Failed);
    assert_eq!(rig.state().0, AgentState::Error);

    // Where nobody can tell whether it was read, it is not given twice.
    let mut rig = Rig::new();
    rig.say("@dev go");
    rig.woken();
    rig.chat("dev").hands[0].1 = HandState::Unknown;
    let chat = rig.chat("dev");
    (chat.working, chat.busy, chat.paused) = (false, false, true);
    chat.state = AgentState::Error;
    rig.settle();
    assert_eq!(rig.state().0, AgentState::Error);
    assert_eq!(rig.group.state().paused, Some(GroupPause::Stopped));
    rig.effects.clear();
    rig.group.go_on(&user()).unwrap();
    rig.settle();
    let dev = rig.pane("dev");
    assert_eq!(rig.effects, [Effect::GoOn { pane: dev }]);
    rig.say("@dev and this");
    assert_eq!(rig.woken(), ["dev <- user: @dev and this"]);
}

/// The Turn goes on, and then comes what was to join it: the group hears both answers.
#[test]
fn what_was_unread_at_a_restart_is_answered_by_itself() {
    let mut rig = Rig::new();
    rig.say("@dev go");
    rig.chat("dev").steers = true;
    rig.settle();
    rig.try_say(user(), "@dev that too", true).unwrap();
    rig.restart();
    rig.group.go_on(&user()).unwrap();
    let dev = rig.pane("dev");
    let (hands, _) = rig.group.asks(dev);
    let chat = rig.chat("dev");
    chat.loaded = true;
    chat.hands = vec![(hands[1], HandState::Waiting)];
    rig.settle();
    let id = MessageId::from_u128(5);
    rig.group.went_on(dev, Some(id));
    let chat = rig.chat("dev");
    chat.hands.push((id, HandState::UnderWay));
    (chat.busy, chat.working) = (true, true);
    rig.answer("dev", "done");
    rig.chat("dev").paused = false;
    rig.chat("dev").hands[0].1 = HandState::UnderWay;
    rig.answer("dev", "that too");
    assert_eq!(rig.log(2), ["dev -> : done", "dev -> : that too"]);
    assert_eq!(rig.state(), (AgentState::Done, None));
}

/// The group gave it nothing, so it is not the group that waits.
#[test]
fn a_turn_of_a_members_own_that_a_restart_cut_is_a_failure() {
    let mut rig = Rig::new();
    rig.chat("dev").state = AgentState::Error;
    rig.chat("dev").cut = true;
    rig.restart();
    assert_eq!(rig.state().0, AgentState::Error);

    // The next restart finds the same.
    rig.say("go");
    rig.answer("lead", "done");
    assert_eq!(rig.state(), (AgentState::Done, None));
    rig.restart();
    assert_eq!(rig.state().0, AgentState::Idle);
}

/// The person has gone on since, so this is news.
#[test]
fn a_member_that_cannot_go_on_calls_the_person() {
    let mut rig = Rig::new();
    rig.say("@dev go");
    rig.restart();
    let chat = rig.chat("dev");
    (chat.state, chat.paused) = (AgentState::Error, true);
    chat.detail = Some("no such conversation".into());
    rig.settle();
    assert_eq!(rig.state(), (AgentState::Blocked, None));
    rig.group.go_on(&user()).unwrap();
    rig.group
        .cannot_go_on(rig.pane("dev"), "no such conversation".into());
    rig.settle();
    let of_dev = Some("dev: no such conversation".into());
    assert_eq!(rig.state(), (AgentState::Error, of_dev));
}

#[test]
fn what_the_person_asked_in_a_members_chat_is_answered_as_well() {
    let mut rig = Rig::new();
    let turn = TurnId::new("own");
    let mut own = |outcome, state| {
        let chat = rig.chat("dev");
        (chat.own, chat.state) = (Some((turn.clone(), outcome)), state);
        rig.settle();
        rig.state().0
    };
    // One that is over when it is first seen says nothing.
    assert_eq!(
        own(TurnOutcome::Completed, AgentState::Idle),
        AgentState::Idle
    );
    assert_eq!(
        own(TurnOutcome::Running, AgentState::Working),
        AgentState::Working
    );
    assert_eq!(
        own(TurnOutcome::Completed, AgentState::Idle),
        AgentState::Done
    );
    assert!(rig.log(9).is_empty(), "it stays there");
}

/// Nothing waited when everyone was stopped, so the group itself is not paused.
#[test]
fn what_comes_after_stop_waits_for_continue() {
    let mut rig = Rig::new();
    rig.say("go");
    rig.woken();
    rig.group.stop(user());
    rig.end("lead", TurnOutcome::Interrupted, None);
    assert!(rig.group.go_on(&user()).is_err());
    rig.try_say(builder(), "do this instead", false).unwrap();
    assert!(rig.woken().is_empty());
    assert_eq!(rig.group.state().paused, Some(GroupPause::Stopped));
    rig.group.go_on(&user()).unwrap();
    rig.settle();
    assert_eq!(rig.woken(), ["lead <- builder (Pane 900): do this instead"]);
    assert_eq!(rig.group.state().paused, None);
}

/// Another group's Members may be called as this one's are, and a folder as well.
#[test]
fn only_what_is_said_here_names_anyone() {
    let mut rig = Rig::new();
    let mut say = |parts, to: &[&str], forwarded| {
        let said = rig.group.say(Saying {
            id: MessageId::from_uuid(uuid::Uuid::new_v4()),
            from: user(),
            pane: None,
            parts,
            to: to.iter().map(|name| (*name).to_owned()).collect(),
            reply_to: None,
            steer: false,
            forwarded,
        });
        said.unwrap().to
    };
    assert_eq!(say(text("done, @review"), &["dev"], true), ["dev"]);
    let folder = MessagePart::Reference {
        path: "dev".into(),
        folder: true,
    };
    let look = MessagePart::Text("look at ".into());
    assert_eq!(say(vec![look, folder], &[], false), ["lead"]);
}

/// `/clear` in a Member's Chat takes what waited there along.
#[test]
fn what_a_chat_lost_is_marked_as_not_delivered() {
    let mut rig = Rig::new();
    rig.say("@dev go");
    let chat = rig.chat("dev");
    chat.hands[0].1 = HandState::Gone;
    (chat.busy, chat.working, chat.state) = (false, false, AgentState::Idle);
    chat.conversation = (1, 0);
    rig.settle();
    assert_eq!(rig.log(1), ["user -> dev: @dev go (not to dev)"]);
}

#[test]
fn members_come_and_go_by_numbers_of_their_own() {
    let mut rig = Rig::new();
    let add = |rig: &mut Rig, role: &str| {
        let name = rig.group.next_name(role)?;
        let chat = ChatContent::new(AgentKind::Claude, "/work".into());
        let members = vec![
            ("lead".into(), "lead".into(), true, chat.clone()),
            (name.clone(), role.to_owned(), false, chat),
        ];
        let mut member = GroupContent::new("pair".into(), members).unwrap().members;
        member.remove(0);
        rig.group.joined(&member[0]);
        rig.chats.insert(member[0].pane(), View::default());
        rig.content.members.append(&mut member);
        Ok::<_, Failure>(name)
    };
    assert_eq!(add(&mut rig, "dev").unwrap(), "dev-2");
    assert!(add(&mut rig, "dev").unwrap_err().is(kind::TEAM_FULL));
    assert!(add(&mut rig, "ops").unwrap_err().is(kind::ROLE_NOT_FOUND));
    rig.say("@dev-2 go");
    assert_eq!(rig.woken(), ["dev-2 <- user: @dev-2 go"]);
    rig.say("@dev-2 and this");
    let pane = rig.pane("dev-2");
    rig.chats.remove(&pane);
    rig.group.left(pane);
    rig.settle();
    assert_eq!(
        rig.woken(),
        ["lead <- user: @dev-2 and this"],
        "the Leader has it"
    );
    assert_eq!(rig.log(2), ["dev-2 left", "user -> lead: @dev-2 and this"]);
    assert_eq!(
        add(&mut rig, "dev").unwrap(),
        "dev-3",
        "a name is never given again"
    );
}

/// An Agent from outside writes as anyone does, and hears what is answered to it.
#[test]
fn an_agent_from_outside_hears_its_answers() {
    let mut rig = Rig::new();
    let outside = PaneId::from_u64(900);
    rig.try_say(builder(), "is it ready?", false).unwrap();
    assert_eq!(rig.woken(), ["lead <- builder (Pane 900): is it ready?"]);
    rig.answer("lead", "@dev is it?");
    assert_eq!(rig.log(1), ["lead -> dev, builder: @dev is it?"]);
    assert_eq!(rig.group.outside(), [outside]);
    assert_eq!(
        rig.group.outside_prompt(outside),
        "[pair · lead] @dev is it?"
    );
    assert_eq!(rig.group.outside_from(outside), "lead");
    rig.group.outside_told(outside);
    rig.answer("dev", "yes");
    assert!(rig.group.outside().is_empty(), "it did not ask `dev`");
    assert_eq!(rig.state().0, AgentState::Working);
    rig.answer("lead", "fine");
    assert_eq!(rig.state().0, AgentState::Idle, "the person asked nothing");

    // One that ended before it heard holds nobody up after a restart.
    rig.try_say(builder(), "still?", false).unwrap();
    rig.answer("lead", "yes");
    assert_eq!(rig.group.outside(), [outside]);
    rig.restart();
    assert_eq!(rig.group.state().paused, None);

    // Nobody would hear a reply to it once its Pane is closed.
    let asked = rig.group.entries().find(|entry| match &entry.content {
        GroupEntryContent::Message(message) => message.pane == Some(outside),
        _ => false,
    });
    let asked = asked.unwrap().id;
    let mut reply = || {
        let said = rig.group.say(Saying {
            id: MessageId::from_uuid(uuid::Uuid::new_v4()),
            from: user(),
            pane: None,
            parts: text("then ship it"),
            to: Vec::new(),
            reply_to: Some(asked),
            steer: false,
            forwarded: false,
        });
        let knows = rig.group.knows(outside);
        rig.group.left(outside);
        (said.unwrap().to, knows)
    };
    assert_eq!(reply(), (vec!["builder".into()], true));
    assert_eq!(reply(), (vec!["lead".into()], false));
}

/// Two of one name are told apart, where someone is answered and where it waits.
#[test]
fn agents_of_one_name_are_told_apart() {
    let mut rig = Rig::new();
    let mut ask = |pane: u64, name: &str, said: &str| {
        rig.group.say(Saying {
            id: MessageId::from_uuid(uuid::Uuid::new_v4()),
            from: Sender {
                name: Some(name.into()),
                ..builder()
            },
            pane: Some(PaneId::from_u64(pane)),
            parts: text(said),
            to: Vec::new(),
            reply_to: None,
            steer: false,
            forwarded: false,
        })
    };
    ask(900, "builder", "one").unwrap();
    ask(901, "builder", "two").unwrap();
    ask(902, "dev", "three").unwrap();
    rig.settle();
    rig.answer("lead", "yes");
    assert_eq!(
        rig.log(1),
        ["lead -> builder (Pane 900), builder (Pane 901), dev (Pane 902): yes"]
    );
    for (pane, name) in [
        (900, "builder"),
        (901, "builder (Pane 901)"),
        (902, "dev (Pane 902)"),
    ] {
        assert_eq!(rig.group.outside_named(name), Some(PaneId::from_u64(pane)));
    }
}

/// The Pane is `Blocked` for the Request that waits longest, then `Error`, and Done once.
#[test]
fn the_pane_shows_what_needs_the_person_first() {
    let mut rig = Rig::new();
    rig.say("@所有人 go");
    for (name, asked_at) in [("dev", 20), ("review", 10)] {
        let chat = rig.chat(name);
        chat.state = AgentState::Blocked;
        chat.detail = Some("Run rm?".into());
        chat.asked_at = Some(asked_at);
    }
    rig.settle();
    let asked = |name: &str| (AgentState::Blocked, Some(format!("{name}: Run rm?")));
    assert_eq!(rig.state(), asked("review"));
    rig.end("lead", TurnOutcome::Failed, None);
    rig.answer("review", "ok");
    assert_eq!(rig.state(), asked("dev"));
    rig.answer("dev", "ok");
    assert_eq!(rig.state().0, AgentState::Error);
    rig.say("go on");
    rig.answer("lead", "done");
    assert_eq!(rig.state(), (AgentState::Done, None));
    rig.settle();
    assert_eq!(rig.state(), (AgentState::Done, None));
}
