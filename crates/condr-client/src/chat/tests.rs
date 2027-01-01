use super::*;
use condr_core::chat::{
    ChatAbilities, ChatImage, ChatPhase, ChatProblem, ChatProblemKind, Editing, EntryContent,
    EntryStatus, Marker, MarkerKind, MessageId, MessagePart, Origin, PauseReason, QueuedMessage,
    RequestKind, RequestState, RunningSubagent, Sender, ToolCall, ToolCategory, ToolDiff,
    TurnOutcome, UserMessage,
};
use condr_core::protocol::encode_chat_request;
use condr_core::{GitChangeStatus, GitDiffStat};

/// A conversation as it is written down: Turns, and Entries in the order they come.
#[derive(Default)]
struct Told {
    turns: Vec<Turn>,
    entries: Vec<Entry>,
}

impl Told {
    fn turn(mut self, id: &str, outcome: TurnOutcome) -> Self {
        self.turns.push(Turn {
            id: TurnId::new(id),
            message: None,
            sender: None,
            started_at: None,
            ended_at: None,
            outcome,
            detail: None,
            cut_by_restart: false,
        });
        self
    }

    fn entry(mut self, id: &str, turn: Option<&str>, content: EntryContent) -> Self {
        self.entries.push(Entry {
            id: EntryId::new(id),
            order: self.entries.len() as i64,
            turn: turn.map(TurnId::new),
            parent: None,
            at: None,
            ended_at: None,
            status: EntryStatus::Completed,
            summary: String::new(),
            cut: None,
            content,
        });
        self
    }

    /// Makes the last Entry a subagent's, under the call `parent`.
    fn under(mut self, parent: &str) -> Self {
        self.entries.last_mut().unwrap().parent = Some(EntryId::new(parent));
        self
    }

    fn failed(mut self) -> Self {
        self.entries.last_mut().unwrap().status = EntryStatus::Failed;
        self
    }

    fn model(self) -> ChatModel {
        let mut model = ChatModel::default();
        model
            .apply(ChatUpdate {
                replace: true,
                caught_up: true,
                turns: self.turns,
                changes: self
                    .entries
                    .into_iter()
                    .map(|entry| EntryChange::Put(Box::new(entry)))
                    .collect(),
                ..ChatUpdate::default()
            })
            .unwrap();
        model
    }
}

fn user() -> EntryContent {
    EntryContent::User(UserMessage {
        id: None,
        parts: vec![MessagePart::Text("fix it".into())],
        sender: None,
        steered: false,
        unconfirmed: false,
    })
}

fn answer() -> EntryContent {
    EntryContent::Answer {
        text: "It is there.".into(),
    }
}

fn marker(kind: MarkerKind) -> EntryContent {
    EntryContent::Marker(Marker {
        kind,
        text: String::new(),
        by: None,
    })
}

fn tool(category: ToolCategory, changed: &[(&str, GitChangeStatus, u32, u32)]) -> EntryContent {
    EntryContent::Tool(ToolCall {
        category,
        name: String::new(),
        title: String::new(),
        input: String::new(),
        output: String::new(),
        diffs: changed
            .iter()
            .map(|(path, status, added, deleted)| ToolDiff {
                path: (*path).into(),
                old_path: None,
                status: *status,
                stat: GitDiffStat {
                    added: *added,
                    deleted: *deleted,
                },
                hunks: Vec::new(),
            })
            .collect(),
        images: Vec::new(),
        exit_code: None,
    })
}

fn request(state: RequestState, blocking: bool) -> RequestContent {
    RequestContent {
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
        blocking,
        state,
    }
}

/// Each group's id and its Entries'.
fn shape(model: &ChatModel) -> Vec<String> {
    let by_turn = model.by_turn();
    let groups = by_turn.groups.iter();
    groups
        .map(|group| {
            let ids: Vec<&str> = group
                .entries
                .iter()
                .map(|entry| entry.id.as_str())
                .collect();
            format!("{}: {}", group.id, ids.join(" "))
        })
        .collect()
}

#[test]
fn entries_stand_by_turn_whatever_came_between() {
    use TurnOutcome::Completed;
    let model = Told::default()
        .entry("before", None, marker(MarkerKind::Notice))
        .turn("t1", Completed)
        .entry("a", Some("t1"), user())
        .entry("inside", None, marker(MarkerKind::Notice))
        .entry("b", Some("t1"), tool(ToolCategory::Read, &[]))
        .entry("between", None, marker(MarkerKind::ModeChanged))
        .turn("t2", Completed)
        .entry("c", Some("t2"), user())
        // One of a Turn that another has followed joins its own.
        .entry("late", Some("t1"), tool(ToolCategory::Run, &[]))
        .turn("t3", TurnOutcome::Running)
        .model();
    assert_eq!(
        shape(&model),
        [
            "before: before",
            "t1: a inside b late",
            "between: between",
            "t2: c",
            // Nothing to show yet, and it runs.
            "t3: ",
        ]
    );
    let by_turn = model.by_turn();
    let running: Vec<bool> = by_turn.groups.iter().map(|group| group.running).collect();
    assert_eq!(running, [false, false, false, false, true]);
}

/// Each row's Entries, and which the Agent is at.
fn runs(model: &ChatModel) -> Vec<String> {
    let by_turn = model.by_turn();
    let runs = by_turn.groups.iter().flat_map(|group| by_turn.runs(group));
    runs.map(|run| {
        let ids: Vec<&str> = run.entries.iter().map(|entry| entry.id.as_str()).collect();
        let at_work = if run.at_work { " at work" } else { "" };
        format!("{}{at_work}", ids.join("+"))
    })
    .collect()
}

/// A Turn's rows are the same while it runs and once it has ended, what it said on the way
/// to its answer among them.
#[test]
fn what_was_done_between_two_things_said_shares_a_row() {
    let of = |outcome| {
        Told::default()
            .turn("t", outcome)
            .entry("ask", Some("t"), user())
            .entry("read", Some("t"), tool(ToolCategory::Read, &[]))
            .entry("mode", None, marker(MarkerKind::ModeChanged))
            .entry("grep", Some("t"), tool(ToolCategory::Search, &[]))
            .entry("run", Some("t"), tool(ToolCategory::Run, &[]))
            .entry("says", Some("t"), answer())
            .entry("edit", Some("t"), tool(ToolCategory::Edit, &[]))
            .entry(
                "waits",
                Some("t"),
                EntryContent::Request(request(RequestState::Waiting, true)),
            )
            .entry("test", Some("t"), tool(ToolCategory::Run, &[]))
            .entry("cut", Some("t"), marker(MarkerKind::Interrupted))
            .model()
    };
    let rows = ["ask", "read", "mode", "grep+run", "says", "edit"];
    let running = runs(&of(TurnOutcome::Running));
    assert_eq!(running[..6], rows);
    assert_eq!(running[6..], ["test", "cut"]);
    let ended = of(TurnOutcome::Interrupted);
    assert_eq!(runs(&ended)[..6], rows);
    assert_eq!(runs(&ended)[6..], ["test"], "its outcome says the marker");

    let by_turn = ended.by_turn();
    let of = |entry: Option<&Entry>| entry.map(|entry| entry.id.to_string());
    assert_eq!(of(by_turn.groups[0].last_answer()).as_deref(), Some("says"));
    assert_eq!(of(by_turn.groups[0].end_marker()).as_deref(), Some("cut"));
}

#[test]
fn a_shared_row_says_of_its_steps_what_most_wants_a_look() {
    use EntryStatus::{Completed, Failed, Interrupted, Running, Unknown};
    let read = || tool(ToolCategory::Read, &[]);
    let model = Told::default()
        .entry("one", None, read())
        .entry("two", None, read())
        .model();
    let of = |statuses: [EntryStatus; 2]| {
        let mut entries = model.entries().to_vec();
        for (entry, status) in entries.iter_mut().zip(statuses) {
            entry.status = status;
        }
        steps_status(&entries.iter().collect::<Vec<_>>())
    };
    assert_eq!(of([Completed, Failed]), Completed);
    assert_eq!(of([Completed, Interrupted]), Interrupted);
    assert_eq!(of([Interrupted, Unknown]), Unknown);
    assert_eq!(of([Unknown, Running]), Running);
}

#[test]
fn a_subagents_entries_are_under_its_call_but_for_what_the_person_has_to_see() {
    let asks = |state| EntryContent::Request(request(state, true));
    let model = Told::default()
        .turn("t", TurnOutcome::Running)
        .entry("call", Some("t"), tool(ToolCategory::Subagent, &[]))
        .entry("read", Some("t"), tool(ToolCategory::Read, &[]))
        .under("call")
        .entry("waits", Some("t"), asks(RequestState::Waiting))
        .under("call")
        .entry("unsupported", Some("t"), asks(RequestState::Unsupported))
        .under("call")
        .entry("withdrawn", Some("t"), asks(RequestState::Withdrawn))
        .under("call")
        .entry("orphan", Some("t"), tool(ToolCategory::Read, &[]))
        .under("on an earlier page")
        .model();
    assert_eq!(shape(&model), ["t: call waits unsupported orphan"]);
    let by_turn = model.by_turn();
    let under = by_turn.under(&EntryId::new("call")).unwrap();
    let under: Vec<&str> = under.iter().map(|entry| entry.id.as_str()).collect();
    assert_eq!(under, ["read", "withdrawn"]);
}

#[test]
fn a_turns_changes_add_up_by_file() {
    use GitChangeStatus::{Added, Deleted, Modified};
    let edit = |changed: &[_]| tool(ToolCategory::Edit, changed);
    let model = Told::default()
        .turn("t", TurnOutcome::Completed)
        .entry("1", Some("t"), edit(&[("b.rs", Modified, 2, 1)]))
        .entry("call", Some("t"), tool(ToolCategory::Subagent, &[]))
        .entry("2", Some("t"), edit(&[("a.rs", Added, 5, 0)]))
        .under("call")
        .entry("3", Some("t"), edit(&[("c.rs", Modified, 9, 9)]))
        .failed()
        .entry(
            "4",
            Some("t"),
            edit(&[("b.rs", Modified, 1, 0), ("a.rs", Deleted, 0, 5)]),
        )
        .model();
    let by_turn = model.by_turn();
    let files: Vec<(String, GitChangeStatus, u32, u32)> = by_turn
        .changed_files(&by_turn.groups[0])
        .into_iter()
        .map(|file| (file.path, file.status, file.stat.added, file.stat.deleted))
        .collect();
    assert_eq!(
        files,
        [
            ("b.rs".into(), Modified, 3, 1),
            ("a.rs".into(), Deleted, 5, 5)
        ]
    );
}

#[test]
fn a_turn_cut_short_goes_on_until_a_message_follows_it() {
    use TurnOutcome::{Completed, Failed, Interrupted, Lost};
    let cut = |outcome| {
        Told::default()
            .turn("t", outcome)
            .entry("message", Some("t"), user())
    };
    for (outcome, goes_on) in [
        (Failed, true),
        (Lost, true),
        (Completed, false),
        (Interrupted, false),
    ] {
        let model = cut(outcome).model();
        assert_eq!(model.goes_on().is_some(), goes_on, "{outcome:?}");
    }
    let changed = cut(Failed).entry("mode", None, marker(MarkerKind::ModeChanged));
    assert!(changed.model().goes_on().is_some());
    let written = cut(Failed).entry("next", None, user()).entry(
        "mode",
        None,
        marker(MarkerKind::ModeChanged),
    );
    assert_eq!(written.model().goes_on(), None);
}

#[test]
fn what_cannot_be_taken_in_is_asked_for_again_whole_once() {
    let answer = |text: &str| EntryContent::Answer { text: text.into() };
    let undecodable = || Err(Failure::new(kind::UNDECODABLE, "newer"));
    // It goes on from text that is not here.
    let gap = || {
        Ok(ChatUpdate {
            changes: vec![EntryChange::Append {
                id: EntryId::new("a"),
                at: 9,
                text: "more".into(),
            }],
            ..ChatUpdate::default()
        })
    };
    for lost in [undecodable, gap] {
        let mut model = Told::default().entry("a", None, answer("One")).model();
        let one = model.entries()[0].clone();
        assert!(model.position().is_some());
        assert_eq!(model.receive(lost()), Received::Reopen);
        assert_eq!(model.position(), None, "which brings the whole Chat");
        assert_eq!(model.entries().len(), 1, "what is here stays");
        assert!(matches!(
            model.receive(Ok(ChatUpdate {
                replace: true,
                changes: vec![EntryChange::Put(Box::new(one.clone()))],
                ..ChatUpdate::default()
            })),
            Received::Applied(ChatChanges { replaced: true, .. })
        ));
        let ended = Received::Ended(UNREADABLE.to_owned());
        assert_eq!(model.receive(lost()), ended);
        model.reopened = Reopened(Instant::now().checked_sub(UNKNOWN_MESSAGE_WINDOW));
        assert_eq!(model.receive(lost()), Received::Reopen);
    }
    let gone = Failure::new("pane_not_found", "the Pane is closed");
    assert_eq!(
        ChatModel::default().receive(Err(gone)),
        Received::Ended("the Pane is closed".into())
    );
}

#[test]
fn an_earlier_page_is_taken_once_and_only_into_the_reading_it_is_of() {
    let pane = PaneId::from_u64(1);
    let entry = |id: &str, order| {
        let mut told = Told::default().entry(id, None, user());
        let mut entry = told.entries.remove(0);
        entry.order = order;
        entry
    };
    let model = |epoch| {
        let mut model = ChatModel::default();
        let update = ChatUpdate {
            position: ChatPosition { epoch, revision: 1 },
            replace: true,
            earlier: true,
            changes: vec![EntryChange::Put(Box::new(entry("last", 5)))],
            ..ChatUpdate::default()
        };
        model.apply(update).unwrap();
        model
    };
    let page = |void| ChatPage {
        entries: vec![entry("first", 1)],
        void,
        ..ChatPage::default()
    };
    let mut now = model(1);
    let asked = now.earlier_page(pane).expect("there is more");
    assert_eq!((asked.epoch, asked.before), (1, 5));
    assert!(!now.take_page(&asked, page(true)));
    assert!(now.take_page(&asked, page(false)));
    assert!(!now.take_page(&asked, page(false)), "it is here already");
    assert_eq!(now.earlier_page(pane), None, "that was the first");
    assert_eq!(now.entries().len(), 2);
    assert!(
        !model(2).take_page(&asked, page(false)),
        "it was read again"
    );
}

#[test]
fn a_chat_is_held_by_a_request_that_blocks_or_is_not_known_yet() {
    let waiting = |blocking| {
        let content = EntryContent::Request(request(RequestState::Waiting, blocking));
        let mut model = Told::default().entry("asks", None, content).model();
        model.state.requests = vec![EntryId::new("asks")];
        model
    };
    assert!(waiting(true).is_held());
    assert!(!waiting(false).is_held());
    let mut unknown = ChatModel::default();
    assert!(!unknown.is_held());
    unknown.state.requests = vec![EntryId::new("on its way")];
    assert!(unknown.is_held());
}

#[test]
fn a_problem_takes_the_page_or_the_composer_or_neither() {
    use ChatProblemKind as Kind;
    for (kind, page, writes) in [
        (Kind::FolderNotTrusted, true, true),
        (Kind::NotInstalled, true, true),
        (Kind::NotSignedIn, true, true),
        (Kind::TooOld, true, true),
        (Kind::StartFailed, false, true),
        (Kind::HeldElsewhere, false, false),
        (Kind::ConversationGone, false, false),
        (Kind::HandoverFailed, false, false),
    ] {
        let mut model = ChatModel::default();
        model.state.phase = ChatPhase::Problem(ChatProblem::new(kind, ""));
        let found = (model.problem_page().is_some(), model.can_write());
        assert_eq!(found, (page, writes), "{kind:?}");
    }
    let model = ChatModel::default();
    assert!(model.problem().is_none() && model.problem_page().is_none() && model.can_write());
}

#[test]
fn a_message_joins_a_turn_under_way_where_its_agent_lets_it() {
    for (turn, steer, steers) in [
        (false, false, false),
        (false, true, false),
        (true, false, false),
        (true, true, true),
    ] {
        let mut model = ChatModel::default();
        model.state.turn = turn.then(|| TurnId::new("t"));
        model.offer.abilities.steer = steer;
        assert_eq!(model.steers(), steers);
    }
    // Or the one about to begin, which work that outlasts a Turn is not.
    let mut model = ChatModel::default();
    model.offer.abilities.steer = true;
    model.state.working = true;
    assert!(model.steers());
    let title = String::new();
    model.state.subagents = vec![RunningSubagent {
        entry: EntryId::new("s"),
        title,
    }];
    assert!(!model.steers());
}

#[test]
fn the_paused_queue_goes_on_unless_the_last_turn_does() {
    let paused = |outcome| {
        let mut model = Told::default()
            .turn("t", outcome)
            .entry("a", Some("t"), user())
            .model();
        model.queue.paused = Some(PauseReason::Interrupted);
        model
    };
    let message = QueuedMessage {
        id: MessageId::from_u128(1),
        sender: Sender::user(Origin::Desktop),
        parts: Vec::new(),
        cut: false,
        queued_at: 0,
        command: false,
        replaces: None,
    };
    let mut model = paused(TurnOutcome::Interrupted);
    assert!(!model.queue_goes_on(), "nothing waits");
    model.queue.messages.push(message.clone());
    assert!(model.queue_goes_on());
    let gone = ChatProblem::new(ChatProblemKind::ConversationGone, "");
    model.state.phase = ChatPhase::Problem(gone);
    assert!(!model.queue_goes_on(), "it has nowhere to go");
    let mut model = paused(TurnOutcome::Failed);
    model.queue.messages.push(message);
    assert!(!model.queue_goes_on(), "that Turn has its own");
}

#[test]
fn a_request_in_parts_is_whole_only_with_the_last() {
    let request = request(RequestState::Waiting, true);
    let bytes = encode_chat_request(&request);
    let total = bytes.len() as u64;
    let part = |data: &[u8]| ChatRequestPart {
        total,
        data: data.to_vec(),
    };
    let mut parts = RequestParts::default();
    let half = bytes.len() / 2;
    assert_eq!(parts.take(part(&bytes[..half])), Ok(None));
    let query = parts.next(PaneId::from_u64(1), EntryId::new("asks"));
    assert_eq!(query.offset, half as u64);
    assert_eq!(parts.take(part(&bytes[half..])), Ok(Some(request)));

    // A Server that has nothing more to give, or says it is endless, is not asked forever.
    assert!(RequestParts::default().take(part(&[])).is_err());
    let endless = ChatRequestPart {
        total: MAX_CHAT_BYTES as u64 + 1,
        data: vec![0],
    };
    assert!(RequestParts::default().take(endless).is_err());
}

#[test]
fn an_edit_lets_go_of_what_came_after_and_says_whether_files_changed() {
    let edit = |file| {
        tool(
            ToolCategory::Edit,
            &[(file, GitChangeStatus::Modified, 1, 0)],
        )
    };
    let mut model = Told::default()
        .turn("t1", TurnOutcome::Completed)
        .entry("m1", Some("t1"), user())
        .entry("e1", Some("t1"), edit("a.rs"))
        .turn("t2", TurnOutcome::Completed)
        .entry("m2", Some("t2"), user())
        .entry("c", Some("t2"), marker(MarkerKind::Compacted))
        .turn("t3", TurnOutcome::Running)
        .entry("m3", Some("t3"), user())
        .model();
    let id = EntryId::new;
    let shown = |model: &ChatModel, m| model.by_turn().before(&id(m)).groups.len();
    assert_eq!((shown(&model, "m2"), shown(&model, "gone")), (1, 3));
    let changed = ["m1", "m2", "m3"].map(|m| model.changed_files_since(&id(m)));
    assert_eq!(changed, [true, false, false]);

    let editing =
        |model: &ChatModel| ["m1", "m2", "m3"].map(|m| model.editing(model.entry(&id(m)).unwrap()));
    assert_eq!(editing(&model), [Editing::No; 3]);
    assert_eq!(model.last_editable(), None);
    model.offer.abilities = ChatAbilities {
        edit: true,
        fork: true,
        ..ChatAbilities::default()
    };
    let (no, yes) = (Editing::Compacted, Editing::Possible);
    assert_eq!(editing(&model), [no, no, yes]);
    assert_eq!(model.last_editable().unwrap().id, id("m3"));
    let forks: Vec<_> = model.turns().iter().map(|turn| model.forks(turn)).collect();
    assert_eq!(forks, [true, true, false]);

    // What a group chat gave its Member was not written in this Chat (ADR 0120).
    let given = condr_core::group::write_wake(&condr_core::group::Wake {
        team: "pair",
        member: "dev",
        about: None,
        background: &[],
        left_out: 0,
        messages: &[("user".into(), vec![MessagePart::Text("fix it".into())])],
    });
    let EntryContent::User(message) = user() else {
        unreachable!("a message");
    };
    let given = EntryContent::User(UserMessage {
        parts: given,
        ..message
    });
    let told = Told::default().turn("t1", TurnOutcome::Completed);
    let mut member = told.entry("m1", Some("t1"), given).model();
    member.offer.abilities.edit = true;
    assert_eq!(member.last_editable(), None);

    // One sent since, on which nothing has begun yet, is the last, and cannot be edited yet.
    let sent = |unconfirmed| {
        let EntryContent::User(message) = user() else {
            unreachable!("a message");
        };
        let sent = EntryContent::User(UserMessage {
            unconfirmed,
            ..message
        });
        let told = Told::default().turn("t1", TurnOutcome::Completed);
        let told = told.entry("m1", Some("t1"), user());
        let mut then = told.entry("m2", None, sent).model();
        then.offer.abilities.edit = true;
        then.last_editable().map(|entry| entry.id.clone())
    };
    assert_eq!(sent(false), None);
    assert_eq!(sent(true), Some(id("m1")));
}

#[test]
fn a_message_that_takes_anothers_place_waits_like_any_other_once_something_keeps_it() {
    let mut model = Told::default().model();
    let queued = |replaces: Option<&str>| QueuedMessage {
        id: MessageId::from_u128(1),
        sender: Sender::user(Origin::Desktop),
        parts: Vec::new(),
        cut: false,
        queued_at: 1,
        command: false,
        replaces: replaces.map(EntryId::new),
    };
    model.queue.messages = vec![queued(None)];
    assert_eq!(model.replacing(), None);
    model.queue.messages.push(queued(Some("m1")));
    let replaces = |model: &ChatModel| model.replacing().and_then(|it| it.replaces.clone());
    assert_eq!(replaces(&model), Some(EntryId::new("m1")));
    model.queue.paused = Some(PauseReason::ServerRestarted);
    assert_eq!(replaces(&model), None);
    model.queue.paused = None;
    let problem = ChatProblem::new(ChatProblemKind::StartFailed, "");
    model.state.phase = ChatPhase::Problem(problem);
    assert_eq!(replaces(&model), None);
}

#[test]
fn a_rows_images_go_by_their_files_or_tools() {
    let image = |id: &str, name: Option<&str>| ChatImage {
        id: id.into(),
        mime: "image/png".into(),
        name: name.map(Into::into),
        bytes: 1,
    };
    let step = |category, name: &str, title: &str, images| {
        let EntryContent::Tool(call) = tool(category, &[]) else {
            unreachable!()
        };
        EntryContent::Tool(ToolCall {
            name: name.into(),
            title: title.into(),
            images,
            ..call
        })
    };
    let read =
        |title: &str, id: &str| step(ToolCategory::Read, "Read", title, vec![image(id, None)]);
    let shots = vec![image("c", None), image("d", Some("page.png"))];
    let told = Told::default()
        .entry("1", None, read("/tmp/shots/one.png", "a"))
        .entry("2", None, tool(ToolCategory::Run, &[]))
        .entry("3", None, read(r"C:\shots\two.png", "b"))
        .entry(
            "4",
            None,
            step(ToolCategory::Other, "screenshot", "", shots),
        );
    let entries: Vec<&Entry> = told.entries.iter().collect();
    let images = steps_images(&entries);
    let images: Vec<_> = images
        .iter()
        .map(|image| (image.id.as_str(), image.name.as_deref().unwrap()))
        .collect();
    let expected = [
        ("a", "one.png"),
        ("b", "two.png"),
        ("c", "screenshot"),
        ("d", "page.png"),
    ];
    assert_eq!(images, expected);
}
