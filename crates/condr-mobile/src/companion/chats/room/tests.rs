use super::*;
use condr_client::UNREADABLE;
use condr_core::chat::{
    ChatAbilities, ChatOffer as Offer, ChatPosition, ChatQueue as Queue, ChatState, Marker,
    MarkerKind, MessageId, MessagePart, Origin, PauseReason, RequestKind, RequestOutcome,
    RequestState, Sender, ToolCall, ToolCategory, ToolDiff, Turn, TurnId, TurnOutcome as Ended,
    UserMessage,
};
use condr_core::protocol::kind;
use condr_core::{GitChangeStatus, GitDiffStat};

/// What an app keeps of a Chat, by the changes it is given.
#[derive(Default)]
struct App {
    order: Vec<String>,
    rows: HashMap<String, ChatRowContent>,
}

impl App {
    fn take(&mut self, content: &mut Content) -> ChatChanges {
        let taken = content.take();
        for row in taken.rows.clone() {
            self.rows.insert(row.id, row.content);
        }
        for growth in taken.grown.clone() {
            let Some(ChatRowContent::Answer {
                blocks,
                running,
                cut,
            }) = self.rows.get_mut(&growth.id)
            else {
                panic!("{} grew, and is no answer the app has", growth.id);
            };
            blocks.truncate(growth.keep as usize);
            blocks.extend(growth.blocks);
            (*running, *cut) = (growth.running, growth.cut);
        }
        if let Some(order) = &taken.order {
            self.order.clone_from(order);
            self.rows.retain(|id, _| order.contains(id));
        }
        assert_eq!(self.order.len(), self.rows.len());
        taken
    }

    fn row(&self, id: &str) -> &ChatRowContent {
        &self.rows[id]
    }
}

fn entry(order: i64, id: &str, turn: Option<&str>, content: EntryContent) -> Entry {
    Entry {
        id: EntryId::new(id),
        order,
        turn: turn.map(TurnId::new),
        parent: None,
        at: Some(1),
        ended_at: None,
        status: EntryStatus::Completed,
        summary: format!("what {id} is"),
        cut: None,
        content,
    }
}

fn user(order: i64, id: &str, turn: Option<&str>, text: &str) -> Entry {
    let message = UserMessage {
        id: Some(MessageId::from_u128(order as u128)),
        sender: Some(Sender::user(Origin::Phone)),
        parts: vec![MessagePart::Text(text.into())],
        steered: false,
        unconfirmed: false,
    };
    entry(order, id, turn, EntryContent::User(message))
}

fn answer(order: i64, id: &str, turn: &str, text: &str) -> Entry {
    entry(
        order,
        id,
        Some(turn),
        EntryContent::Answer { text: text.into() },
    )
}

fn thought(order: i64, id: &str, turn: &str) -> Entry {
    let text = "Hm.".into();
    entry(order, id, Some(turn), EntryContent::Thought { text })
}

fn edit(order: i64, id: &str, turn: &str, path: &str, added: u32) -> Entry {
    let tool = ToolCall {
        category: ToolCategory::Edit,
        name: "Edit".into(),
        title: path.into(),
        input: "{}".into(),
        output: "done".into(),
        diffs: vec![ToolDiff {
            path: path.into(),
            old_path: None,
            status: GitChangeStatus::Modified,
            stat: GitDiffStat { added, deleted: 1 },
            hunks: Vec::new(),
        }],
        images: Vec::new(),
        exit_code: None,
    };
    entry(order, id, Some(turn), EntryContent::Tool(tool))
}

fn request(order: i64, id: &str, turn: &str, state: RequestState) -> Entry {
    let content = RequestContent {
        kind: RequestKind::Permission {
            category: ToolCategory::Run,
            tool: "Bash".into(),
            title: "cargo test".into(),
            reason: None,
            input: "cargo test".into(),
            diffs: Vec::new(),
            call: None,
        },
        options: Vec::new(),
        blocking: true,
        state,
    };
    entry(order, id, Some(turn), EntryContent::Request(content))
}

fn running(entry: Entry) -> Entry {
    Entry {
        status: EntryStatus::Running,
        ..entry
    }
}

fn turn(id: &str, outcome: Ended) -> Turn {
    Turn {
        id: TurnId::new(id),
        message: None,
        sender: None,
        started_at: Some(1),
        ended_at: (outcome != Ended::Running).then_some(9),
        outcome,
        detail: None,
        cut_by_restart: false,
    }
}

fn state(turn: Option<&str>, requests: &[&str]) -> Option<Box<ChatState>> {
    Some(Box::new(ChatState {
        phase: condr_core::chat::ChatPhase::Ready,
        empty: false,
        turn: turn.map(TurnId::new),
        working: turn.is_some(),
        requests: requests.iter().copied().map(EntryId::new).collect(),
        ..ChatState::default()
    }))
}

fn puts(entries: impl IntoIterator<Item = Entry>) -> Vec<EntryChange> {
    let puts = entries.into_iter().map(Box::new).map(EntryChange::Put);
    puts.collect()
}

fn whole(turns: Vec<Turn>, now: Option<&str>, entries: Vec<Entry>) -> ChatUpdate {
    ChatUpdate {
        replace: true,
        caught_up: true,
        state: state(now, &[]),
        turns,
        changes: puts(entries),
        ..ChatUpdate::default()
    }
}

fn open(update: ChatUpdate) -> (Content, App) {
    let mut content = Content::default();
    let mut app = App::default();
    assert!(takes(&mut content, update));
    app.take(&mut content);
    (content, app)
}

fn takes(content: &mut Content, update: ChatUpdate) -> bool {
    content.receive(Ok(update)) == Received::Applied
}

#[test]
fn an_ended_turn_is_its_message_its_steps_its_last_answer_and_its_files() {
    let by_subagent = Entry {
        parent: Some(EntryId::new("edit")),
        ..edit(4, "nested", "t", "b.rs", 5)
    };
    let refused = Entry {
        status: EntryStatus::Failed,
        ..edit(5, "refused", "t", "c.rs", 7)
    };
    let (content, app) = open(whole(
        vec![turn("t", Ended::Completed)],
        None,
        vec![
            user(0, "ask", Some("t"), "Fix it"),
            answer(1, "first", "t", "Looking."),
            thought(2, "think", "t"),
            edit(3, "edit", "t", "a.rs", 2),
            by_subagent,
            refused,
            edit(6, "again", "t", "a.rs", 3),
            answer(7, "last", "t", "Done."),
        ],
    ));
    assert_eq!(app.order, ["entry:ask", "steps:t", "entry:last", "files:t"]);
    let ChatRowContent::Files {
        files,
        added,
        deleted,
        ..
    } = app.row("files:t")
    else {
        panic!("no files");
    };
    let files: Vec<_> = files
        .iter()
        .map(|file| (file.path.as_str(), file.added, file.deleted))
        .collect();
    assert_eq!(files, [("a.rs", 5, 2), ("b.rs", 5, 1)]);
    assert_eq!((*added, *deleted), (10, 3));
    assert_eq!(rows::changed_file(&content.model, "t", "a.rs").len(), 2);

    let steps = rows::steps(&content.model, "t").unwrap();
    let ids: Vec<_> = steps.steps.iter().map(|step| step.id.as_str()).collect();
    assert_eq!(ids, ["first", "think", "edit", "refused", "again"]);
    // What it said on the way is listed and is no step.
    assert_eq!((steps.count, steps.running), (4, false));
    assert!(matches!(
        app.row("steps:t"),
        ChatRowContent::Steps {
            count: 4,
            started_at: Some(1),
            ended_at: Some(9),
            ..
        }
    ));
    let step = content.step("edit").unwrap();
    assert_eq!((step.input.as_str(), step.output.as_str()), ("{}", "done"));
    assert_eq!(step.steps[0].id, "nested");
}

#[test]
fn only_the_blocks_an_answer_gained_are_given_again() {
    let text = "One.\n\nTwo.\n\nThr";
    let (mut content, mut app) = open(whole(
        vec![turn("t", Ended::Running)],
        Some("t"),
        vec![
            user(0, "ask", Some("t"), "Count"),
            running(answer(1, "a", "t", text)),
        ],
    ));
    assert!(takes(
        &mut content,
        ChatUpdate {
            caught_up: true,
            changes: vec![EntryChange::Append {
                id: EntryId::new("a"),
                at: text.len() as u64,
                text: "ee.\n\nFour.".into(),
            }],
            ..ChatUpdate::default()
        }
    ));
    let taken = app.take(&mut content);
    assert_eq!((taken.order, taken.rows.len()), (None, 0));
    assert_eq!(taken.grown.len(), 1);
    assert_eq!((taken.grown[0].keep, taken.grown[0].blocks.len()), (2, 2));
    // The drawer lists no answer of a Turn under way.
    assert!(taken.steps.is_empty() && taken.now.is_none() && taken.queue.is_none());
    let ChatRowContent::Answer { blocks, .. } = app.row("entry:a") else {
        panic!("no answer");
    };
    assert_eq!(*blocks, markdown::blocks("One.\n\nTwo.\n\nThree.\n\nFour."));

    // Put whole with the same text, it is the same blocks, and no longer runs.
    assert!(takes(
        &mut content,
        ChatUpdate {
            caught_up: true,
            changes: puts([answer(1, "a", "t", "One.\n\nTwo.\n\nThree.\n\nFour.")]),
            ..ChatUpdate::default()
        }
    ));
    let taken = app.take(&mut content);
    assert!(taken.rows.is_empty() && taken.grown[0].blocks.is_empty());
    assert!(matches!(
        app.row("entry:a"),
        ChatRowContent::Answer { running: false, blocks, .. } if blocks.len() == 4
    ));

    // Nothing changed, nothing is given.
    assert_eq!(content.take(), ChatChanges::default());
}

#[test]
fn what_this_build_does_not_know_is_shown_by_its_summary() {
    let kind = "hologram".into();
    let (content, app) = open(whole(
        vec![turn("t", Ended::Completed)],
        None,
        vec![
            entry(0, "odd", Some("t"), EntryContent::Unknown { kind }),
            edit(1, "agent", "t", "a.rs", 1),
            Entry {
                parent: Some(EntryId::new("agent")),
                ..request(2, "nested", "t", RequestState::Unsupported)
            },
        ],
    ));
    assert_eq!(
        app.row("entry:odd"),
        &ChatRowContent::Unknown {
            summary: "what odd is".into()
        }
    );
    // Even a subagent's, which nobody would find in its steps.
    assert_eq!(
        app.row("entry:nested"),
        &ChatRowContent::Unsupported {
            summary: "what nested is".into()
        }
    );
    assert_eq!(content.step("odd").unwrap().step.title, "what odd is");
}

#[test]
fn a_turn_that_was_cut_says_so_and_offers_to_go_on_in_one_place() {
    let queued = condr_core::chat::QueuedMessage {
        id: MessageId::from_u128(9),
        sender: Sender::user(Origin::Desktop),
        parts: vec![MessagePart::Text("Next".into())],
        cut: false,
        queued_at: 1,
        command: false,
    };
    let failed = ChatUpdate {
        queue: Some(Queue {
            messages: vec![queued],
            paused: Some(PauseReason::TurnFailed),
        }),
        ..whole(
            vec![turn("t", Ended::Failed)],
            None,
            vec![
                user(0, "ask", Some("t"), "Go"),
                entry(
                    1,
                    "said",
                    Some("t"),
                    EntryContent::Marker(Marker {
                        kind: MarkerKind::Failed,
                        text: "overloaded".into(),
                        by: None,
                    }),
                ),
            ],
        )
    };
    let (mut content, mut app) = open(failed);
    // The marker says what the Turn's end does.
    assert_eq!(app.order, ["entry:ask", "outcome:t"]);
    assert!(matches!(
        app.row("outcome:t"),
        ChatRowContent::Outcome {
            outcome: TurnOutcome::Failed,
            goes_on: true,
            ..
        }
    ));
    assert!(!content.queue().goes_on);

    // Once something follows it, the queue has it.
    assert!(takes(
        &mut content,
        ChatUpdate {
            caught_up: true,
            changes: puts([user(2, "later", None, "Hello")]),
            ..ChatUpdate::default()
        }
    ));
    let taken = app.take(&mut content);
    assert!(matches!(
        app.row("outcome:t"),
        ChatRowContent::Outcome { goes_on: false, .. }
    ));
    assert!(taken.queue.unwrap().goes_on);
}

#[test]
fn who_interrupted_a_turn_is_told_beside_its_end() {
    let interrupted = |by| {
        let marker = Marker {
            kind: MarkerKind::Interrupted,
            text: String::new(),
            by,
        };
        open(whole(
            vec![turn("t", Ended::Interrupted)],
            None,
            vec![
                user(0, "ask", Some("t"), "Go"),
                entry(1, "stopped", Some("t"), EntryContent::Marker(marker)),
            ],
        ))
        .1
    };
    assert_eq!(interrupted(None).order, ["entry:ask", "outcome:t"]);
    let app = interrupted(Some(Sender::user(Origin::Cli)));
    assert_eq!(app.order, ["entry:ask", "entry:stopped", "outcome:t"]);
    assert!(matches!(
        app.row("entry:stopped"),
        ChatRowContent::Marker { by: Some(_), .. }
    ));
}

#[test]
fn the_turn_under_way_is_told_in_one_line_and_its_steps_by_its_id() {
    let (mut content, mut app) = open(whole(
        vec![turn("t", Ended::Running)],
        Some("t"),
        vec![user(0, "ask", Some("t"), "Go")],
    ));
    assert_eq!(content.now().turn.unwrap().doing, ChatDoing::Working);
    assert!(takes(
        &mut content,
        ChatUpdate {
            caught_up: true,
            changes: puts([
                thought(1, "think", "t"),
                running(edit(2, "one", "t", "a.rs", 1)),
                edit(3, "two", "t", "b.rs", 1),
            ]),
            ..ChatUpdate::default()
        }
    ));
    let taken = app.take(&mut content);
    // Steps are the drawer's, not the conversation's.
    assert_eq!(app.order, ["entry:ask"]);
    assert_eq!(taken.steps, ["t"]);
    let turn = taken.now.unwrap().turn.unwrap();
    assert_eq!((turn.id.as_str(), turn.steps), ("t", 3));
    // Of two at once, the one still at work.
    assert!(matches!(turn.doing, ChatDoing::Step { step } if step.id == "one"));
    assert!(rows::steps(&content.model, "t").unwrap().running);
}

#[test]
fn a_request_waits_until_its_answer_and_then_is_a_step() {
    let mut waiting = whole(
        vec![turn("t", Ended::Running)],
        Some("t"),
        vec![
            user(0, "ask", Some("t"), "Go"),
            Entry {
                cut: Some(40_000),
                ..request(1, "may-i", "t", RequestState::Waiting)
            },
        ],
    );
    waiting.state = state(Some("t"), &["may-i"]);
    waiting.offer = Some(Box::new(Offer {
        abilities: ChatAbilities {
            steer: true,
            hand_over: true,
            ..ChatAbilities::default()
        },
        ..Offer::default()
    }));
    let mut content = Content::default();
    let mut app = App::default();
    assert!(takes(&mut content, waiting));
    let taken = app.take(&mut content);
    let requests = taken.requests.unwrap();
    assert_eq!(
        (requests[0].id.as_str(), requests[0].whole),
        ("may-i", false)
    );
    assert_eq!(app.order, ["entry:ask"]);
    let now = taken.now.unwrap();
    assert!(!now.steers && !now.hands_over);

    let whole = content.model.entry(&EntryId::new("may-i")).unwrap();
    let whole = whole.request().unwrap().clone();
    content.put_whole(EntryId::new("may-i"), whole);
    assert!(app.take(&mut content).requests.unwrap()[0].whole);

    let answered = RequestState::Answered {
        outcome: RequestOutcome::Denied,
        by: Some(Sender::user(Origin::Phone)),
        text: "No".into(),
    };
    assert!(takes(
        &mut content,
        ChatUpdate {
            caught_up: true,
            state: state(Some("t"), &[]),
            changes: puts([request(1, "may-i", "t", answered)]),
            ..ChatUpdate::default()
        }
    ));
    let taken = app.take(&mut content);
    assert_eq!(taken.requests, Some(Vec::new()));
    assert!(taken.now.unwrap().steers);
    let steps = rows::steps(&content.model, "t").unwrap().steps;
    let answer = steps[0].answer.as_ref().unwrap();
    assert_eq!(answer.outcome, ChatAnswerOutcome::Denied);
    assert_eq!(answer.by, None);
}

#[test]
fn a_newer_servers_update_is_asked_for_again_whole_once() {
    let room = Room::new(PaneId::from_u64(1));
    let unreadable = || Err(Failure::new(kind::UNDECODABLE, "newer"));
    let conversation = || ChatUpdate {
        position: ChatPosition {
            epoch: 1,
            revision: 5,
        },
        ..whole(Vec::new(), None, vec![user(0, "ask", None, "Go")])
    };
    room.lock().watch = Some(2);
    assert_eq!(room.receive(2, Ok(conversation())), Received::Applied);
    assert!(room.lock().model.position().is_some());
    // One of a watch given up says nothing.
    assert_eq!(room.receive(1, unreadable()), Received::Stale);
    assert_eq!(room.receive(2, unreadable()), Received::Reopen);
    assert_eq!(room.lock().model.position(), None);
    room.lock().watch = Some(3);
    assert_eq!(room.receive(3, Ok(conversation())), Received::Applied);
    assert!(room.lock().model.position().is_some());
    assert_eq!(room.receive(3, unreadable()), Received::Ended);
    assert_eq!(
        room.lock().take().now.unwrap().ended,
        Some(ChatEnded::Failed(UNREADABLE.to_owned()))
    );
}
