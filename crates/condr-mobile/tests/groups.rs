//! The Companion's group chats against a scripted Server (ADR 0120).

// What the Chats' tests use of it.
#[allow(dead_code)]
mod scripted;

use condr_core::chat::{
    ChatPhase, ChatPosition, ChatState, ChatUpdate, Entry, EntryChange, EntryContent, EntryId,
    EntryStatus, MessageId, MessagePart, Origin, Sender, SenderKind, UserMessage,
};
use condr_core::group::{
    GroupEntry, GroupEntryContent, GroupMemberState, GroupMessage, GroupPause, GroupQueued,
    GroupReply, GroupState, GroupUpdate, Wake, write_wake,
};
use condr_core::protocol::{ChatCall, ChatDraft, GroupCall, SessionEvent, TeamCall, Watch};
use condr_core::{AgentKind, AgentSnapshot, AgentState, PaneId, Role, RoleSettings, TabId, Team};
use condr_mobile::{
    Change, ChatBlockContent, ChatPart, ChatRowContent, ChatSenderKind, Companion, DeviceStatus,
    Group, GroupAuthor, GroupGoes, GroupNow, GroupPause as Paused, GroupRowContent, MobileError,
    TeamChoice, TextStyle,
};
use scripted::{Connection, Device, PATIENCE, Said, aside, phone, result};
use std::collections::HashMap;
use std::sync::{Arc, mpsc};
use std::time::Instant;

/// The phone, and what its app draws of the group chat on screen.
struct App {
    companion: Arc<Companion>,
    address: String,
    changed: mpsc::Receiver<()>,
    group: Option<Arc<Group>>,
    order: Vec<u64>,
    rows: HashMap<u64, GroupRowContent>,
    now: Option<GroupNow>,
}

impl App {
    fn start(device: &Device) -> (Self, Connection) {
        let (companion, changed) = phone(device);
        let mut app = Self {
            companion,
            address: device.address.clone(),
            changed,
            group: None,
            order: Vec::new(),
            rows: HashMap::new(),
            now: None,
        };
        let connection = device.accept();
        app.until("connected", |app| {
            app.companion.devices()[0].status == DeviceStatus::Connected
        });
        (app, connection)
    }

    /// With the Device's group chat on screen, and its watch.
    fn with_group(device: &Device) -> (Self, Connection, Watch<GroupUpdate>) {
        let (mut app, connection) = Self::start(device);
        let pane = device.chat.as_u64();
        let group = app.companion.open_group(app.address.clone(), pane);
        app.group = Some(group.unwrap());
        let watch = opened(&connection, device.chat);
        (app, connection, watch)
    }

    fn group(&self) -> Arc<Group> {
        Arc::clone(self.group.as_ref().unwrap())
    }

    /// Takes changes as an app does, until `done`.
    fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + PATIENCE;
        while !done(self) {
            let left = deadline.saturating_duration_since(Instant::now());
            let woken = self.changed.recv_timeout(left);
            woken.unwrap_or_else(|_| panic!("waited for {what} in vain: {:?}", self.rows));
            let changes = self.companion.take_changes();
            let of_group = |change: &Change| matches!(change, Change::Group { .. });
            if let Some(group) = self.group.as_ref().filter(|_| changes.iter().any(of_group)) {
                let taken = group.take();
                let rows = taken.rows.into_iter().map(|row| (row.id, row.content));
                self.rows.extend(rows);
                if let Some(order) = taken.order {
                    self.rows.retain(|id, _| order.contains(id));
                    self.order = order;
                }
                self.now = taken.now.or(self.now.take());
            }
        }
    }

    fn now(&self) -> &GroupNow {
        self.now.as_ref().unwrap()
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.companion.shutdown();
    }
}

fn opened(connection: &Connection, group: PaneId) -> Watch<GroupUpdate> {
    let GroupCall::WatchGroup(target, watch) = connection.group_call() else {
        panic!("a watch is opened first");
    };
    assert_eq!(target.group, Some(group));
    assert_eq!(target.by.origin, Origin::Phone);
    watch
}

fn looked_at(connection: &Connection) -> Option<PaneId> {
    loop {
        if let Said::Looking(pane) = connection.next() {
            return pane;
        }
    }
}

fn said(id: u64, by: Option<&str>, text: &str, reply: Option<(u64, &str)>) -> GroupEntry {
    let sender = |name: Option<&str>| match name {
        Some(name) => Sender {
            kind: SenderKind::TeamMember,
            name: Some(name.into()),
            origin: Origin::Server,
        },
        None => Sender::user(Origin::Phone),
    };
    let message = GroupMessage {
        id: MessageId::from_u128(id.into()),
        from: sender(by),
        pane: None,
        parts: vec![MessagePart::Text(text.into())],
        to: Vec::new(),
        reply: reply.map(|(entry, author)| GroupReply {
            entry,
            author: sender(Some(author)),
        }),
        undelivered: Vec::new(),
        changed: None,
    };
    entry(id, GroupEntryContent::Message(message))
}

fn entry(id: u64, content: GroupEntryContent) -> GroupEntry {
    GroupEntry {
        id,
        at: id,
        content,
    }
}

fn state(device: &Device, dev: AgentState) -> GroupState {
    let members = ["lead", "dev"].into_iter().zip(&device.members);
    let members = members.map(|(name, pane)| GroupMemberState {
        name: name.into(),
        role: name.into(),
        leader: name == "lead",
        pane: *pane,
        agent: AgentKind::Codex,
        state: if name == "dev" { dev } else { AgentState::Idle },
        detail: None,
        activity: None,
        since: None,
        waiting: 0,
        awaited: false,
    });
    GroupState {
        team: "pair".into(),
        members: members.collect(),
        roles: Vec::new(),
        max_members: 2,
        queue: Vec::new(),
        paused: None,
        requester: None,
    }
}

fn whole(entries: Vec<GroupEntry>, state: GroupState) -> GroupUpdate {
    GroupUpdate {
        replace: true,
        earlier: false,
        entries,
        state: Some(state),
    }
}

fn text(text: &str) -> Vec<ChatPart> {
    vec![ChatPart::Text { text: text.into() }]
}

#[test]
fn a_group_chat_shows_what_is_said_and_goes_on_after_a_lost_connection() {
    let device = Device::with_group();
    let (mut app, connection, mut watch) = App::with_group(&device);
    let workspace = app.companion.workspaces(app.address.clone()).remove(0);
    let pane = &workspace.panes[0];
    assert!(pane.group && !pane.chat);
    assert_eq!(pane.title.as_deref(), Some("pair"));
    let members: Vec<_> = workspace
        .members
        .iter()
        .map(|it| it.title.clone())
        .collect();
    assert_eq!(members, [Some("lead".into()), Some("dev".into())]);
    assert_eq!(workspace.members[1].member_of, Some(device.chat.as_u64()));

    // Its row says who works, and only what someone asks or why one failed as the detail.
    connection.event(
        1,
        SessionEvent::AgentChanged {
            pane_id: device.chat,
            agent: Some(AgentSnapshot {
                session_id: None,
                kind: AgentKind::Codex,
                state: AgentState::Working,
                detail: Some("dev, lead".into()),
            }),
        },
    );
    app.until("who works", |app| {
        let workspace = app.companion.workspaces(app.address.clone()).remove(0);
        let agent = workspace.panes[0].agent.as_ref().unwrap();
        workspace.panes[0].at_work == ["dev", "lead"] && agent.detail.is_none()
    });

    let failed = GroupEntryContent::Failed {
        member: "dev".into(),
        detail: "over the limit".into(),
    };
    let first = vec![
        said(1, None, "看一下 @dev", None),
        said(2, Some("dev"), "done, @lead", Some((1, "lead"))),
        entry(3, failed),
    ];
    watch.send(whole(first, state(&device, AgentState::Working)));
    app.until("the conversation", |app| app.order == [1, 2, 3]);
    let GroupRowContent::Mine { sender, parts, .. } = &app.rows[&1] else {
        panic!("the person wrote it: {:?}", app.rows[&1]);
    };
    assert_eq!(*sender, None);
    let mention = ChatPart::Mention {
        text: "@dev".into(),
    };
    assert_eq!(*parts, [text("看一下 ").remove(0), mention]);
    let GroupRowContent::Said {
        by, blocks, reply, ..
    } = &app.rows[&2]
    else {
        panic!("a Member said it: {:?}", app.rows[&2]);
    };
    assert_eq!(by.member, Some(device.members[1].as_u64()));
    assert_eq!(by.kind.as_deref(), Some("codex"));
    assert!(
        matches!(reply, Some(GroupAuthor::Other { sender }) if sender.name.as_deref() == Some("lead"))
    );
    let ChatBlockContent::Paragraph { text: shown } = &blocks[0].content else {
        panic!("one paragraph: {blocks:?}");
    };
    assert_eq!(shown.text, "done, @lead");
    let target = "condr-member:lead".to_owned();
    assert_eq!(shown.spans[0].style, TextStyle::Link { target });
    assert_eq!(app.group().text(2).as_deref(), Some("done, @lead"));

    // A failure can be tried again once the Member stands still on it.
    let retries = |app: &App| matches!(app.rows[&3], GroupRowContent::Failed { retries: true, .. });
    assert!(!retries(&app));
    watch.send(GroupUpdate {
        state: Some(GroupState {
            paused: Some(GroupPause::Wakes),
            ..state(&device, AgentState::Error)
        }),
        ..GroupUpdate::default()
    });
    app.until("Retry", retries);
    assert_eq!(app.now().paused, Some(Paused::Wakes { count: 50 }));
    let group = app.group();
    let retried = aside(move || group.retry(3));
    let ChatCall::ContinueChat(actor, answer) = connection.call() else {
        panic!("the Member goes on");
    };
    assert_eq!(actor.pane, device.members[1]);
    answer.ok(());
    result(&retried).unwrap();

    // Cut off before its answer, a message is sent once more, under the same id.
    let to = |names: &[&str]| GroupGoes::To {
        names: names.iter().map(|name| (*name).to_owned()).collect(),
    };
    let group = app.group();
    assert_eq!(group.goes(text("why?"), Some(2)), to(&["dev"]));
    assert_eq!(group.goes(text("why?"), None), to(&["lead"]));
    let sent = aside(move || group.send(text("why?"), Some(2), true));
    let GroupCall::SendGroupMessage(send, _unanswered) = connection.group_call() else {
        panic!("only the message is sent");
    };
    assert!(send.steer && send.reply_to == Some(2));
    connection.cut();
    app.until("the end of the connection", |app| app.now().updating);
    let connection = device.accept();
    let mut watch = opened(&connection, device.chat);
    watch.send(whole(
        vec![said(2, Some("dev"), "done, @lead", None)],
        state(&device, AgentState::Idle),
    ));
    let GroupCall::SendGroupMessage(again, answer) = connection.group_call() else {
        panic!("the message is sent once more");
    };
    assert_eq!(again, send);
    answer.ok(condr_core::protocol::GroupSent {
        group: device.chat,
        to: vec!["dev".into()],
        queued: false,
    });
    assert_eq!(result(&sent).unwrap().to, ["dev"]);
    app.until("the conversation whole", |app| {
        app.order == [2] && !app.now().updating
    });

    // What is answered may be older than all that is here by now.
    watch.send(whole(
        vec![said(9, None, "hi", None)],
        state(&device, AgentState::Idle),
    ));
    app.until("only the last entries", |app| app.order == [9]);
    assert_eq!(app.group().goes(text("why?"), Some(2)), to(&["dev"]));
}

/// A message taken back goes to the same Members when it is sent again.
#[test]
fn a_message_taken_back_keeps_whom_it_is_for() {
    let device = Device::with_group();
    let (mut app, connection, mut watch) = App::with_group(&device);
    let waiting = |id, text: &str, reply| {
        let GroupEntryContent::Message(mut message) = said(id, None, text, reply).content else {
            unreachable!("it is a message");
        };
        message.to = vec!["dev".into()];
        GroupQueued { at: id, message }
    };
    let queue = vec![
        waiting(5, "undo that", Some((2, "dev"))),
        waiting(6, "look", None),
    ];
    watch.send(whole(
        vec![said(2, Some("dev"), "done", None)],
        GroupState {
            queue: queue.clone(),
            ..state(&device, AgentState::Working)
        },
    ));
    app.until("the queue", |app| {
        app.now.as_ref().is_some_and(|now| now.queue.len() == 2)
    });
    let take_back = |queued: &GroupQueued| {
        let (group, id) = (app.group(), queued.message.id);
        let taken = aside(move || group.take_back(id.to_string()));
        let GroupCall::TakeBackGroupMessage(message, answer) = connection.group_call() else {
            panic!("the message is taken back");
        };
        assert_eq!(message.id, id);
        answer.ok(ChatDraft {
            parts: queued.message.parts.clone(),
        });
        result(&taken).unwrap()
    };
    let taken = take_back(&queue[0]);
    assert_eq!(taken.parts, text("undo that"));
    let reply = taken.reply.unwrap();
    assert_eq!((reply.row, &reply.parts), (2, &text("done")));
    assert_eq!(app.group().reply(2), Some(reply));

    let taken = take_back(&queue[1]);
    assert_eq!(taken.reply, None);
    assert_eq!(taken.parts, [text("@dev "), text("look")].concat());
}

/// What a Member asks is read behind the group chat; its page stands for the group still.
#[test]
fn a_members_chat_is_its_groups_and_shows_what_was_said_to_it() {
    let device = Device::with_group();
    let (app, connection, _watch) = App::with_group(&device);
    assert_eq!(looked_at(&connection), Some(device.chat));
    let dev = device.members[1];
    let behind = app.group().member(dev.as_u64()).unwrap();
    let chat = app.companion.open_chat(app.address.clone(), dev.as_u64());
    let chat = chat.unwrap();
    let ChatCall::WatchChat(first, _first) = connection.call() else {
        panic!("its Chat is watched");
    };
    let ChatCall::WatchChat(_, mut watch) = connection.call() else {
        panic!("and its page's");
    };
    assert_eq!(first.pane, dev);
    behind.leave();

    let (said, background) = (
        [
            ("user".to_owned(), vec![MessagePart::Text("fix it".into())]),
            (
                "lead".to_owned(),
                vec![MessagePart::Text("and test".into())],
            ),
        ],
        [("lead".to_owned(), "earlier".to_owned())],
    );
    let wake = write_wake(&Wake {
        team: "pair",
        member: "dev",
        about: Some("How the group works"),
        background: &background,
        left_out: 0,
        messages: &said,
    });
    let message = UserMessage {
        id: None,
        sender: Some(Sender::user(Origin::Server)),
        parts: wake,
        steered: false,
        unconfirmed: false,
    };
    let put = EntryChange::Put(Box::new(Entry {
        id: EntryId::new("ask"),
        order: 1,
        turn: None,
        parent: None,
        at: Some(1),
        ended_at: None,
        status: EntryStatus::Completed,
        summary: "fix it".into(),
        cut: None,
        content: EntryContent::User(message),
    }));
    watch.send(ChatUpdate {
        position: ChatPosition {
            epoch: 1,
            revision: 1,
        },
        replace: true,
        caught_up: true,
        state: Some(Box::new(ChatState {
            phase: ChatPhase::Ready,
            ..ChatState::default()
        })),
        changes: vec![put],
        ..ChatUpdate::default()
    });
    let deadline = Instant::now() + PATIENCE;
    let rows = loop {
        let rows = chat.take().rows;
        if !rows.is_empty() {
            break rows;
        }
        assert!(Instant::now() < deadline, "nothing came");
        std::thread::yield_now();
    };
    let shown = rows.iter().map(|row| match &row.content {
        ChatRowContent::Message { parts, sender, .. } => {
            let sender = sender.as_ref().unwrap();
            assert_eq!(sender.kind, ChatSenderKind::Group);
            (sender.name.as_deref(), parts.clone())
        }
        other => panic!("only what was said: {other:?}"),
    });
    let shown: Vec<_> = shown.collect();
    assert_eq!(
        shown,
        [(None, text("fix it")), (Some("lead"), text("and test"))]
    );
    assert_eq!(chat.text(rows[1].id.clone()).as_deref(), Some("and test"));

    // The page is left for the group, and the group for the list.
    chat.leave();
    app.group().leave();
    assert_eq!(looked_at(&connection), None);
}

#[test]
fn a_group_chat_starts_from_one_of_the_teams() {
    let device = Device::with_group();
    let (app, connection) = App::start(&device);
    let role = |name: &str, agent, leader| Role {
        name: name.into(),
        agent,
        description: String::new(),
        prompt: String::new(),
        leader,
        settings: RoleSettings::default(),
    };
    let (companion, address) = (Arc::clone(&app.companion), app.address.clone());
    let teams = aside(move || companion.teams(address));
    let Said::Team(call) = connection.next() else {
        panic!("the Teams are asked for");
    };
    let TeamCall::ListTeams((), answer) = *call else {
        panic!("only the list");
    };
    let team = |name: &str, dev| Team {
        id: None,
        name: name.into(),
        description: String::new(),
        max_members: 2,
        roles: vec![
            role("dev", dev, false),
            role("lead", AgentKind::Claude, true),
        ],
    };
    answer.ok(vec![
        team("pair", AgentKind::Codex),
        team("old", AgentKind::Copilot),
    ]);
    let choice = |name: &str, dev: &str, unfit: Option<&str>| TeamChoice {
        name: name.into(),
        kinds: vec!["claude".into(), dev.into()],
        unfit: unfit.map(str::to_owned),
    };
    assert_eq!(
        result(&teams).unwrap(),
        [
            choice("pair", "codex", None),
            choice("old", "copilot", Some(AgentKind::Copilot.label())),
        ]
    );

    let (companion, address) = (Arc::clone(&app.companion), app.address.clone());
    let workspace = device.workspace;
    let started = aside(move || companion.start_group(address, workspace.as_u64(), "pair".into()));
    let GroupCall::StartGroup(start, answer) = connection.group_call() else {
        panic!("the group chat is started");
    };
    assert_eq!((start.workspace, &*start.team), (Some(workspace), "pair"));
    answer.ok(condr_core::protocol::GroupStarted {
        workspace,
        tab: TabId::from_u64(1),
        group: PaneId::from_u64(99),
    });
    assert_eq!(result(&started).unwrap(), 99);
}

#[test]
fn a_device_without_group_chats_is_asked_for_none() {
    let device = Device::without_chats();
    let (app, connection) = App::start(&device);
    assert!(!app.companion.devices()[0].groups);
    let pane = device.chat.as_u64();
    let refused = [
        app.companion.open_group(app.address.clone(), pane).err(),
        app.companion.teams(app.address.clone()).err(),
    ];
    for refused in refused {
        assert!(matches!(refused, Some(MobileError::ChatsUnsupported(_))));
    }
    assert!(connection.is_quiet());
}
