//! The Companion's Chats against a scripted Server (ADR 0115).

// What the group chats' tests use of it.
#[allow(dead_code)]
mod scripted;

use condr_core::chat::{
    ChatAbilities, ChatOffer, ChatPhase, ChatPosition, ChatState, ChatUpdate, Entry, EntryChange,
    EntryContent, EntryId, EntryStatus, MessagePart, Origin, RequestAnswer, RequestContent,
    RequestKind, RequestState, RunningStep, Sender, ToolCall, ToolCategory, Turn, TurnId,
    TurnOutcome, UserMessage,
};
use condr_core::protocol::{
    ChatCall, ChatOpened, ChatPage, ChatPlace, ChatRequestPart, ChatWatch, Conversations, Failure,
    HandoverProgress, LayoutApplied, LayoutCall, LayoutCommand, LayoutResult, PastConversation,
    SessionEvent, StreamError, StreamTarget, Watch, encode_chat_request, kind,
};
use condr_core::{AgentKind, AgentSnapshot, AgentState, ChatInterface, PaneId, TabId, WorkspaceId};
use condr_mobile::{
    Change, Chat, ChatAnswer, ChatEarlier, ChatImage, ChatNow, ChatPart, ChatRequest,
    ChatRowContent, ChatSent, Companion, DeviceStatus, Event, HandoverStep, MobileError,
    NewWorkspace,
};
use scripted::{Connection, Device, PATIENCE, Said, aside, phone, result};
use std::collections::HashMap;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

/// The phone, and what its app draws of the Chat on screen.
struct App {
    companion: Arc<Companion>,
    address: String,
    chat: Option<Arc<Chat>>,
    changed: mpsc::Receiver<()>,
    order: Vec<String>,
    rows: HashMap<String, ChatRowContent>,
    now: Option<ChatNow>,
    requests: Vec<ChatRequest>,
}

impl App {
    fn start(device: &Device) -> (Self, Connection) {
        let (companion, changed) = phone(device);
        let mut app = Self {
            companion,
            address: device.address.clone(),
            chat: None,
            changed,
            order: Vec::new(),
            rows: HashMap::new(),
            now: None,
            requests: Vec::new(),
        };
        let connection = device.accept();
        app.until("connected", |app| app.is_connected());
        (app, connection)
    }

    /// With the Device's Chat on screen, and its watch.
    fn with_chat(device: &Device) -> (Self, Connection, Watch<ChatUpdate>) {
        let (mut app, connection) = Self::start(device);
        app.open(device.chat);
        let watch = opened(&connection, None);
        (app, connection, watch)
    }

    fn open(&mut self, pane: PaneId) {
        let chat = self
            .companion
            .open_chat(self.address.clone(), pane.as_u64());
        self.chat = Some(chat.unwrap());
    }

    fn chat(&self) -> Arc<Chat> {
        Arc::clone(self.chat.as_ref().unwrap())
    }

    fn is_connected(&self) -> bool {
        self.companion.devices()[0].status == DeviceStatus::Connected
    }

    /// Takes changes as an app does, until `done`.
    fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + PATIENCE;
        while !done(self) {
            let left = deadline.saturating_duration_since(Instant::now());
            let woken = self.changed.recv_timeout(left);
            woken.unwrap_or_else(|_| panic!("waited for {what} in vain: {:?}", self.rows));
            let changes = self.companion.take_changes();
            let is_chat = |change: &Change| matches!(change, Change::Chat { .. });
            if changes.iter().any(is_chat) {
                self.take();
            }
        }
    }

    fn take(&mut self) {
        let Some(chat) = &self.chat else { return };
        let taken = chat.take();
        for row in taken.rows {
            self.rows.insert(row.id, row.content);
        }
        for growth in taken.grown {
            let Some(ChatRowContent::Answer { blocks, .. }) = self.rows.get_mut(&growth.id) else {
                panic!("{} grew, and is no answer the app has", growth.id);
            };
            blocks.truncate(growth.keep as usize);
            blocks.extend(growth.blocks);
        }
        if let Some(order) = taken.order {
            self.rows.retain(|id, _| order.contains(id));
            self.order = order;
        }
        self.now = taken.now.or(self.now.take());
        self.requests = taken.requests.unwrap_or(std::mem::take(&mut self.requests));
    }

    fn now(&self) -> &ChatNow {
        self.now.as_ref().unwrap()
    }

    /// The answer's text as it is drawn.
    fn answer(&self) -> String {
        let Some(ChatRowContent::Answer { blocks, .. }) = self.rows.get("entry:answer") else {
            return String::new();
        };
        let texts = blocks.iter().map(|block| match &block.content {
            condr_mobile::ChatBlockContent::Paragraph { text } => text.text.as_str(),
            other => panic!("only paragraphs are sent: {other:?}"),
        });
        texts.collect::<Vec<_>>().join("|")
    }

    fn shows(&mut self, answer: &str) {
        self.until(answer, |app| app.answer() == answer);
    }
}

impl Drop for App {
    fn drop(&mut self) {
        self.companion.shutdown();
    }
}

fn opened(connection: &Connection, from: Option<ChatPosition>) -> Watch<ChatUpdate> {
    let ChatCall::WatchChat(ChatWatch { position, .. }, watch) = connection.call() else {
        panic!("a watch is opened first");
    };
    assert_eq!(position, from);
    watch
}

fn at(revision: u64) -> ChatPosition {
    ChatPosition { epoch: 3, revision }
}

fn entry(order: i64, id: &str, content: EntryContent) -> Entry {
    Entry {
        id: EntryId::new(id),
        order,
        turn: Some(TurnId::new("t")),
        parent: None,
        at: Some(1),
        ended_at: None,
        status: EntryStatus::Running,
        summary: id.into(),
        cut: None,
        content,
    }
}

fn message(order: i64, id: &str, text: &str) -> Entry {
    let message = UserMessage {
        id: None,
        sender: Some(Sender::user(Origin::Phone)),
        parts: vec![MessagePart::Text(text.into())],
        steered: false,
        unconfirmed: false,
    };
    entry(order, id, EntryContent::User(message))
}

fn permission(cut: Option<u64>) -> Entry {
    let content = RequestContent {
        kind: RequestKind::Permission {
            category: ToolCategory::Run,
            tool: "Bash".into(),
            title: "make".into(),
            reason: None,
            input: "make".into(),
            diffs: Vec::new(),
            call: None,
        },
        options: vec![condr_core::chat::RequestOption {
            id: "yes".into(),
            meaning: condr_core::chat::OptionMeaning::AllowOnce,
            label: None,
            rule: None,
        }],
        blocking: true,
        state: RequestState::Waiting,
    };
    Entry {
        cut,
        ..entry(5, "may-i", EntryContent::Request(content))
    }
}

fn command(order: i64, id: &str) -> Entry {
    let call = ToolCall {
        category: ToolCategory::Run,
        name: "Bash".into(),
        title: id.into(),
        input: id.into(),
        output: String::new(),
        diffs: Vec::new(),
        images: Vec::new(),
        exit_code: None,
    };
    entry(order, id, EntryContent::Tool(call))
}

/// A Turn under way: its message and an answer so far.
fn conversation(revision: u64, answer: &str, more: Vec<Entry>) -> ChatUpdate {
    let answer = EntryContent::Answer {
        text: answer.into(),
    };
    let waiting = |entry: &&Entry| entry.request().is_some();
    let requests = more.iter().filter(waiting).map(|entry| entry.id.clone());
    let state = ChatState {
        phase: ChatPhase::Ready,
        empty: false,
        turn: Some(TurnId::new("t")),
        requests: requests.collect(),
        ..ChatState::default()
    };
    let entries = [message(1, "ask", "Go"), entry(2, "answer", answer)];
    ChatUpdate {
        position: at(revision),
        replace: true,
        caught_up: true,
        state: Some(Box::new(state)),
        turns: vec![Turn {
            id: TurnId::new("t"),
            message: None,
            sender: None,
            started_at: Some(1),
            ended_at: None,
            outcome: TurnOutcome::Running,
            detail: None,
            cut_by_restart: false,
        }],
        changes: entries
            .into_iter()
            .chain(more)
            .map(|entry| EntryChange::Put(Box::new(entry)))
            .collect(),
        ..ChatUpdate::default()
    }
}

/// The answer goes on after its first `from` bytes.
fn grown(revision: u64, from: u64, text: &str) -> ChatUpdate {
    ChatUpdate {
        position: at(revision),
        caught_up: true,
        changes: vec![EntryChange::Append {
            id: EntryId::new("answer"),
            at: from,
            text: text.into(),
        }],
        ..ChatUpdate::default()
    }
}

fn text(text: &str) -> Vec<ChatPart> {
    vec![ChatPart::Text { text: text.into() }]
}

#[test]
fn reconnecting_keeps_what_is_there_and_brings_what_was_missed_once() {
    let device = Device::with_chats();
    let (mut app, connection, mut watch) = App::with_chat(&device);
    watch.send(conversation(4, "One.\n\nTw", Vec::new()));
    app.shows("One.|Tw");
    assert!(!app.now().updating);

    connection.cut();
    app.until("the end of the connection", |app| app.now().updating);
    // What was read stays, and nothing can be sent.
    assert_eq!(app.answer(), "One.|Tw");
    assert!(matches!(
        app.chat().send(text("More"), false),
        Err(MobileError::Connection(_))
    ));

    let connection = device.accept();
    let mut watch = opened(&connection, Some(at(4)));
    // What came meanwhile, in two parts, of which the first is not all.
    watch.send(ChatUpdate {
        caught_up: false,
        ..grown(9, 8, "o.")
    });
    app.shows("One.|Two.");
    assert!(app.now().updating);
    watch.send(grown(10, 10, "\n\nThree."));
    app.shows("One.|Two.|Three.");
    assert!(!app.now().updating);
    assert_eq!(app.order, ["entry:ask", "entry:answer", "running:t"]);
}

#[test]
fn a_bootstrap_opens_the_watch_again_where_it_was() {
    let device = Device::with_chats();
    let (mut app, connection, mut watch) = App::with_chat(&device);
    watch.send(conversation(4, "One.", Vec::new()));
    app.shows("One.");
    connection.bootstrap();
    let mut again = opened(&connection, Some(at(4)));
    // What the old one still says is not heard.
    watch.send(grown(5, 4, " Twice."));
    again.send(grown(5, 4, " Once."));
    app.shows("One. Once.");
}

#[test]
fn an_update_that_cannot_be_read_costs_one_whole_reading_and_then_the_chat() {
    let device = Device::with_chats();
    let (mut app, connection, mut watch) = App::with_chat(&device);
    watch.send(conversation(4, "One.", Vec::new()));
    app.shows("One.");
    // It goes on from more than there is.
    watch.send(grown(5, 40, "lost"));
    let mut again = opened(&connection, None);
    assert_eq!(app.answer(), "One.");
    again.send(conversation(5, "One. Two.", Vec::new()));
    app.shows("One. Two.");
    // The Server says the same again: it is not asked for ever.
    again.send(grown(6, 40, "lost"));
    app.until("the end of the Chat", |app| app.now().ended.is_some());
    assert_eq!(app.answer(), "One. Two.");
}

#[test]
fn a_message_sent_past_a_waiting_request_queues_and_refuses_nothing() {
    let device = Device::with_chats();
    let (mut app, connection, mut watch) = App::with_chat(&device);
    watch.send(conversation(4, "One.", vec![permission(None)]));
    app.until("the Request", |app| !app.requests.is_empty());
    let chat = app.chat();
    let sent = aside(move || chat.send(text("And then?"), true));
    let ChatCall::SendChatMessage(send, answer) = connection.call() else {
        panic!("only the message is sent");
    };
    assert!(!send.steer);
    assert_eq!(send.by.origin, Origin::Phone);
    answer.ok(condr_core::protocol::ChatSent::Queued { ahead: 0 });
    assert_eq!(result(&sent).unwrap(), ChatSent::Queued { ahead: 0 });

    // With nothing in its way it joins the Turn.
    watch.send(conversation(5, "One.", Vec::new()));
    app.until("no Request", |app| app.requests.is_empty());
    let chat = app.chat();
    let sent = aside(move || chat.send(text("And then?"), true));
    let ChatCall::SendChatMessage(send, answer) = connection.call() else {
        panic!("only the message is sent");
    };
    assert!(send.steer);
    answer.ok(condr_core::protocol::ChatSent::Delivered);
    assert_eq!(result(&sent).unwrap(), ChatSent::Delivered);
}

/// What was sent in another's place is there at once; what the Server says against it is told,
/// and the conversation is as it was.
#[test]
fn an_edited_message_says_what_would_end_and_takes_its_place_once_that_is_fine() {
    let device = Device::with_chats();
    let (mut app, connection, mut watch) = App::with_chat(&device);
    watch.send(conversation(4, "One.", Vec::new()));
    app.shows("One.");
    let edit = |app: &App, end_others| {
        let chat = app.chat();
        aside(move || chat.send_edited("entry:ask".into(), text("Stop"), end_others))
    };
    let sent = edit(&app, false);
    let ChatCall::SendChatMessage(send, answer) = connection.call() else {
        panic!("only the message is sent");
    };
    assert_eq!(send.replaces, Some(EntryId::new("ask")));
    assert!(!send.end_others && !send.steer);
    app.until("the edited message", |app| app.order.len() == 1);
    let mut failure = Failure::new(kind::OTHER_PROCESSES, "They run");
    let processes = ("processes".to_owned(), "pnpm dev".to_owned());
    failure.details.extend([processes]);
    answer.fail(failure);
    assert!(matches!(
        result(&sent),
        Err(MobileError::OtherProcesses(processes)) if processes == "pnpm dev"
    ));
    app.until("the conversation as it was", |app| {
        app.order == ["entry:ask", "entry:answer", "running:t"]
    });

    let sent = edit(&app, true);
    let ChatCall::SendChatMessage(send, answer) = connection.call() else {
        panic!("only the message is sent");
    };
    assert!(send.end_others);
    answer.ok(condr_core::protocol::ChatSent::Delivered);
    assert_eq!(result(&sent).unwrap(), ChatSent::Delivered);
}

#[test]
fn a_fork_is_of_the_turn_its_answer_is_of() {
    let device = Device::with_chats();
    let (mut app, connection, mut watch) = App::with_chat(&device);
    watch.send(conversation(4, "One.", Vec::new()));
    app.shows("One.");
    let chat = app.chat();
    let forked = aside(move || chat.fork("entry:answer".into()));
    let ChatCall::ForkChat(fork, answer) = connection.call() else {
        panic!("only the fork is asked for");
    };
    assert_eq!(fork.turn, Some(TurnId::new("t")));
    assert_eq!(fork.by.origin, Origin::Phone);
    answer.ok(ChatOpened {
        workspace: WorkspaceId::from_u64(1),
        tab: TabId::from_u64(76),
        pane: PaneId::from_u64(77),
        already_open: false,
    });
    assert_eq!(result(&forked).unwrap(), 77);
}

#[test]
fn a_message_cut_off_from_its_answer_goes_again_as_the_same_once_caught_up() {
    let device = Device::with_chats();
    let (mut app, connection, mut watch) = App::with_chat(&device);
    watch.send(conversation(4, "One.", Vec::new()));
    app.shows("One.");
    let chat = app.chat();
    let sent = aside(move || chat.send(text("Two?"), false));
    let ChatCall::SendChatMessage(first, _unanswered) = connection.call() else {
        panic!("only the message is sent");
    };
    // The phone connects again by itself; the next connection ends as well, before anything
    // came over it.
    connection.cut();
    device.accept().cut();
    let connection = device.accept();
    let mut watch = opened(&connection, Some(at(4)));
    assert!(matches!(connection.next(), Said::Looking(_)));
    // Not before the phone knows what became of it.
    assert!(connection.is_quiet());
    watch.send(grown(5, 4, " Two."));
    let ChatCall::SendChatMessage(second, answer) = connection.call() else {
        panic!("only the message is sent");
    };
    assert_eq!(second, first);
    answer.ok(condr_core::protocol::ChatSent::Delivered);
    assert_eq!(result(&sent).unwrap(), ChatSent::Delivered);
}

#[test]
fn a_request_that_came_cut_is_fetched_whole_before_it_can_be_allowed() {
    let device = Device::with_chats();
    let (mut app, connection, mut watch) = App::with_chat(&device);
    watch.send(conversation(4, "One.", vec![permission(Some(90_000))]));
    app.until("the Request", |app| !app.requests.is_empty());
    assert!(!app.requests[0].whole);
    let yes = || ChatAnswer::Option { id: "yes".into() };
    let refused = app.chat().answer("may-i".into(), yes());
    assert!(matches!(refused, Err(MobileError::Invalid(_))));

    let chat = app.chat();
    let fetched = aside(move || chat.whole_request("may-i".into()));
    let whole = encode_chat_request(permission(None).request().unwrap());
    let (front, back) = whole.split_at(whole.len() / 2);
    for (offset, part) in [(0, front), (front.len(), back)] {
        let ChatCall::GetChatRequest(asked, answer) = connection.call() else {
            panic!("the Request is asked for");
        };
        assert_eq!(asked.offset, offset as u64);
        answer.ok(ChatRequestPart {
            total: whole.len() as u64,
            data: part.to_vec(),
        });
    }
    result(&fetched).unwrap();
    app.until("the whole Request", |app| app.requests[0].whole);
    let chat = app.chat();
    let answered = aside(move || chat.answer("may-i".into(), yes()));
    let ChatCall::AnswerChatRequest(given, answer) = connection.call() else {
        panic!("the Request is answered");
    };
    assert_eq!(
        given.answer,
        RequestAnswer::Option {
            id: "yes".into(),
            reason: None
        }
    );
    // Someone was faster.
    answer.fail(Failure::new(kind::REQUEST_CLOSED, "answered already"));
    assert!(matches!(
        result(&answered),
        Err(MobileError::RequestClosed(_))
    ));
}

#[test]
fn a_refusal_carries_its_reason_and_needs_nothing_whole() {
    let device = Device::with_chats();
    let (mut app, connection, mut watch) = App::with_chat(&device);
    watch.send(conversation(4, "One.", vec![permission(Some(90_000))]));
    app.until("the Request", |app| !app.requests.is_empty());
    let chat = app.chat();
    let refused = aside(move || {
        let reason = Some("Use ninja".into());
        chat.answer("may-i".into(), ChatAnswer::Deny { reason })
    });
    let ChatCall::AnswerChatRequest(given, answer) = connection.call() else {
        panic!("the Request is answered");
    };
    let reason = Some("Use ninja".into());
    assert_eq!(given.answer, RequestAnswer::Deny { reason });
    answer.ok(());
    result(&refused).unwrap();
}

#[test]
fn the_server_hears_which_chat_is_looked_at_and_when_it_is_left() {
    let device = Device::with_chats();
    let (mut app, connection, watch) = App::with_chat(&device);
    let looking = || match connection.next() {
        Said::Looking(pane) => pane,
        _ => panic!("nothing else is said"),
    };
    assert_eq!(looking(), Some(device.chat));
    app.companion.set_active(false);
    assert_eq!(looking(), None);
    app.companion.set_active(true);
    assert_eq!(looking(), Some(device.chat));

    app.chat().leave();
    assert!(matches!(connection.next(), Said::Cancel(id) if Some(id) == watch.id()));
    assert!(matches!(connection.next(), Said::Looking(None)));
    app.chat = None;
    assert!(connection.is_quiet());
}

#[test]
fn a_server_without_chats_is_never_asked_for_one() {
    let device = Device::without_chats();
    let (app, connection) = App::start(&device);
    let address = || app.address.clone();
    assert!(!app.companion.devices()[0].chats);
    let refused = [
        app.companion
            .open_chat(address(), device.chat.as_u64())
            .err(),
        app.companion
            .create_workspace(
                address(),
                NewWorkspace::Open {
                    path: "/code/api".into(),
                },
                Some("codex".into()),
                true,
            )
            .err(),
        app.companion
            .create_chat(address(), device.workspace.as_u64(), "codex".into())
            .err(),
        app.companion
            .past_conversations(address(), None, String::new(), None)
            .err(),
        app.companion
            .hand_over(address(), device.terminal.as_u64(), true, false)
            .err(),
    ];
    for refused in refused {
        assert!(matches!(refused, Some(MobileError::ChatsUnsupported(_))));
    }
    let workspaces = app.companion.workspaces(address());
    let panes = workspaces[0].panes.iter();
    assert!(panes.into_iter().all(|pane| !pane.becomes_chat));
    assert!(connection.is_quiet());
}

#[test]
fn an_earlier_page_goes_before_what_is_there_unless_it_is_of_another_reading() {
    let device = Device::with_chats();
    let (mut app, connection, mut watch) = App::with_chat(&device);
    watch.send(ChatUpdate {
        earlier: true,
        ..conversation(4, "One.", Vec::new())
    });
    app.shows("One.");
    assert_eq!(app.now().earlier, ChatEarlier::More);
    let earlier = |void| {
        let chat = app.chat();
        let loaded = aside(move || chat.load_earlier());
        let ChatCall::GetChatEntries(asked, answer) = connection.call() else {
            panic!("the page is asked for");
        };
        assert_eq!((asked.epoch, asked.before), (3, 1));
        answer.ok(ChatPage {
            entries: vec![Entry {
                turn: None,
                ..message(0, "before", "Hello")
            }],
            void,
            ..ChatPage::default()
        });
        result(&loaded).unwrap();
    };
    earlier(true);
    earlier(false);
    app.until("the page", |app| app.order.len() == 4);
    assert_eq!(app.order[0], "entry:before");
    assert_eq!(app.now().earlier, ChatEarlier::Nothing);
}

/// Its step is on a page the phone does not have yet (ADR 0121).
#[test]
fn a_background_task_leads_to_its_step_and_is_stopped_alone() {
    let device = Device::with_chats();
    let (mut app, connection, mut watch) = App::with_chat(&device);
    let mut update = conversation(4, "One.", Vec::new());
    update.earlier = true;
    update.offer = Some(Box::new(ChatOffer {
        abilities: ChatAbilities {
            stop_steps: true,
            ..ChatAbilities::default()
        },
        ..ChatOffer::default()
    }));
    let state = update.state.as_mut().unwrap();
    state.background = vec![RunningStep {
        entry: EntryId::new("serve"),
        title: "Run the dev server".into(),
        stopping: false,
    }];
    watch.send(update);
    app.shows("One.");
    let now = app.now();
    assert!(now.stops_steps && now.subagents.is_empty());
    assert_eq!(now.background[0].title, "Run the dev server");
    let step = now.background[0].step.clone();

    let (chat, wanted) = (app.chat(), step.clone());
    let sought = aside(move || chat.step(wanted));
    for (before, id, earlier) in [(1, "later", true), (0, "serve", false)] {
        let ChatCall::GetChatEntries(asked, answer) = connection.call() else {
            panic!("the page is asked for");
        };
        assert_eq!(asked.before, before);
        answer.ok(ChatPage {
            entries: vec![command(before - 1, id)],
            earlier,
            ..ChatPage::default()
        });
    }
    assert_eq!(result(&sought).unwrap().step.id, step);
    // There is no page left to look on.
    assert!(app.chat().step("gone".into()).is_none());

    let chat = app.chat();
    let stopped = aside(move || chat.stop_step(step));
    let ChatCall::StopChatStep(stop, answer) = connection.call() else {
        panic!("only that one is stopped");
    };
    assert_eq!(stop.entry, EntryId::new("serve"));
    assert_eq!(stop.by.origin, Origin::Phone);
    answer.fail(Failure::new(kind::NOT_STOPPED, "It is still running"));
    assert!(matches!(result(&stopped), Err(MobileError::Refused(_))));
}

#[test]
fn images_and_files_go_over_the_stream_connection() {
    let device = Device::with_chats();
    let (app, _connection, _watch) = App::with_chat(&device);
    let served = || device.streams.recv_timeout(PATIENCE).unwrap();
    let read = |stream: &condr_client::Stream| {
        let mut all = Vec::new();
        while let Some(data) = stream.read().unwrap() {
            all.extend(data);
        }
        all
    };

    let picture: Vec<u8> = (0..200_000u32).map(|byte| byte as u8).collect();
    let (chat, sent) = (app.chat(), picture.clone());
    let uploaded = aside(move || chat.upload_image(sent, "image/png".into(), Some("a.png".into())));
    let (stream, target) = served();
    let StreamTarget::ChatImageUpload { pane, id } = target else {
        panic!("an image is uploaded");
    };
    assert_eq!(pane, device.chat);
    stream.accept(None);
    assert_eq!(read(&stream), picture);
    stream.finish();
    let image = ChatImage {
        id: id.clone(),
        mime: "image/png".into(),
        name: Some("a.png".into()),
        bytes: picture.len() as u64,
    };
    assert_eq!(result(&uploaded).unwrap(), ChatPart::Image { image });

    let (chat, wanted) = (app.chat(), id.clone());
    let fetched = aside(move || chat.image(wanted));
    let (stream, target) = served();
    assert_eq!(target, StreamTarget::ChatImage { pane, id });
    stream.accept(Some(picture.len() as u64));
    stream.write(&picture).unwrap();
    stream.finish();
    assert_eq!(result(&fetched).unwrap(), picture);

    let log = std::env::temp_dir().join(format!("condr-chat-{}.log", std::process::id()));
    std::fs::write(&log, "boom").unwrap();
    let (chat, path) = (app.chat(), log.to_string_lossy().into_owned());
    let uploaded = aside(move || chat.upload_file(path));
    let (stream, target) = served();
    assert!(
        matches!(&target, StreamTarget::Drop { workspace, .. } if *workspace == device.workspace)
    );
    stream.accept(None);
    assert_eq!(read(&stream), b"boom");
    stream.write(b".condr/drops/boom.log").unwrap();
    stream.finish();
    let uploaded = result(&uploaded);
    std::fs::remove_file(&log).unwrap();
    let Ok(ChatPart::File { path }) = uploaded else {
        panic!("the message names the file: {uploaded:?}");
    };
    // Where the Device has it, in the Device's own spelling.
    let path = path.replace('\\', "/");
    assert!(path.ends_with("/code/.condr/drops/boom.log"), "{path}");
}

/// So the app knows to send it up again once the phone is back, and not after a refusal.
#[test]
fn an_upload_the_connection_dropped_is_no_refusal() {
    let device = Device::with_chats();
    let (app, connection, _watch) = App::with_chat(&device);
    let upload = || {
        let chat = app.chat();
        let sent = aside(move || chat.upload_image(vec![0; 9], "image/png".into(), None));
        let (stream, _) = device.streams.recv_timeout(PATIENCE).unwrap();
        (stream, sent)
    };
    let (stream, refused) = upload();
    stream.refuse(StreamError::NotFound, "no such Pane");
    assert!(matches!(result(&refused), Err(MobileError::Refused(_))));
    // The Stream connection beside it is still up.
    let (_stream, dropped) = upload();
    connection.cut();
    assert!(matches!(result(&dropped), Err(MobileError::Connection(_))));
}

/// Whether or not the Chat is open: the lists name it, too.
#[test]
fn a_chat_is_called_by_its_title_now_or_else_by_its_agent() {
    let device = Device::with_chats();
    let (mut app, connection) = App::start(&device);
    let title = |app: &App| {
        let workspaces = app.companion.workspaces(app.address.clone());
        workspaces[0].panes[0].title.clone().unwrap()
    };
    let empty = |app: &App| app.companion.workspaces(app.address.clone())[0].panes[0].empty;
    assert_eq!(title(&app), "Fix the build");
    assert!(!empty(&app));
    let pane_id = device.chat;
    let titled = |title: Option<&str>| SessionEvent::TerminalTitleChanged {
        pane_id,
        title: title.map(str::to_owned),
    };
    connection.event(1, titled(Some("Fix the tests")));
    app.until("the new title", |app| title(app) == "Fix the tests");
    connection.event(2, titled(None));
    app.until("no title", |app| title(app) == "Codex");
    let agent = AgentSnapshot {
        session_id: None,
        kind: AgentKind::Claude,
        state: AgentState::Idle,
        detail: None,
    };
    connection.event(
        3,
        SessionEvent::AgentChanged {
            pane_id,
            agent: Some(agent),
        },
    );
    app.until("another Agent", |app| {
        title(app) == AgentKind::Claude.label()
    });
    assert!(empty(&app), "nobody has written in it");
}

#[test]
fn a_terminal_becomes_a_chat_step_by_step_until_it_is_done_or_stopped() {
    let device = Device::with_chats();
    let (mut app, connection) = App::start(&device);
    let terminal = device.terminal;
    let pane = move |app: &App| {
        let workspaces = app.companion.workspaces(app.address.clone());
        let panes = &workspaces[0].panes;
        let of = |id: PaneId| panes.iter().find(|pane| pane.id == id.as_u64()).cloned();
        (of(device.chat).unwrap(), of(terminal).unwrap())
    };
    let (chat, shell) = pane(&app);
    assert!(chat.chat && !chat.becomes_chat);
    assert_eq!(chat.title.as_deref(), Some("Fix the build"));
    let ChatInterface::Protocol(protocol) = &AgentKind::Claude.spec().chat else {
        panic!("Claude Code has Chats");
    };
    assert!(!shell.chat);
    assert_eq!(shell.becomes_chat, protocol.hands_over);

    let hand_over = |app: &App, end_others| {
        let (companion, address) = (Arc::clone(&app.companion), app.address.clone());
        let done = aside(move || companion.hand_over(address, terminal.as_u64(), true, end_others));
        let ChatCall::HandOver(asked, steps) = connection.call() else {
            panic!("the handover is asked for");
        };
        assert_eq!((asked.to_chat, asked.end_others), (true, end_others));
        (done, steps)
    };
    let (done, steps) = hand_over(&app, false);
    steps.fail(
        Failure::new(kind::OTHER_PROCESSES, "others run").with_detail("processes", "npm, node"),
    );
    assert!(
        matches!(result(&done), Err(MobileError::OtherProcesses(others)) if others == "npm, node")
    );

    let (done, mut steps) = hand_over(&app, true);
    for (told, shown) in [
        (HandoverProgress::Ending, HandoverStep::Ending),
        (HandoverProgress::Waiting, HandoverStep::Waiting),
    ] {
        steps.send(told);
        app.until("the step", |app| pane(app).1.handover == Some(shown));
    }
    steps.done(HandoverProgress::Done);
    result(&done).unwrap();
    assert_eq!(pane(&app).1.handover, None);
    assert_eq!(app.companion.take_events(), []);

    let (done, mut steps) = hand_over(&app, false);
    steps.send(HandoverProgress::Waiting);
    app.until("the wait", |app| pane(app).1.handover.is_some());
    app.companion
        .cancel_handover(app.address.clone(), terminal.as_u64());
    assert!(matches!(connection.next(), Said::Cancel(_)));
    assert!(matches!(result(&done), Err(MobileError::Interrupted(_))));
    assert_eq!(pane(&app).1.handover, None);
}

#[test]
fn a_past_conversation_is_found_and_opened_and_says_when_its_folder_is_gone() {
    let device = Device::with_chats();
    let (app, connection) = App::start(&device);
    let (companion, address) = (Arc::clone(&app.companion), app.address.clone());
    let workspace = device.workspace;
    let found = aside(move || {
        companion.past_conversations(address, Some(workspace.as_u64()), " build ".into(), None)
    });
    let ChatCall::ListConversations(query, answer) = connection.call() else {
        panic!("the list is asked for");
    };
    assert_eq!(query.workspace, Some(workspace));
    assert_eq!(query.search.as_deref(), Some("build"));
    answer.ok(Conversations {
        conversations: vec![PastConversation {
            agent: AgentKind::Codex,
            session_id: "s".into(),
            title: "Fix the build".into(),
            folder: "/code/old".into(),
            folder_missing: true,
            branch: None,
            updated_at: 5,
            pane: None,
        }],
        next: Some("more".into()),
        failures: vec![(AgentKind::Claude, "no list".into())],
    });
    let found = result(&found).unwrap();
    assert_eq!(found.next.as_deref(), Some("more"));
    assert_eq!(found.failures[0].message, "no list");
    let past = found.conversations[0].clone();
    assert_eq!(
        (past.folder_name.as_str(), past.folder_missing),
        ("old", true)
    );

    for here in [false, true] {
        let (companion, address) = (Arc::clone(&app.companion), app.address.clone());
        let past = past.clone();
        let opened = aside(move || companion.open_conversation(address, past, None, false, here));
        let ChatCall::OpenConversation(asked, answer) = connection.call() else {
            panic!("the conversation is opened");
        };
        assert_eq!((asked.session_id.as_str(), asked.here), ("s", here));
        if here {
            answer.fail(Failure::new(kind::CHAT_UNSUPPORTED, "no Chat with it"));
            assert!(matches!(result(&opened), Err(MobileError::Refused(_))));
        } else {
            answer.fail(Failure::new(kind::FOLDER_MISSING, "the folder is gone"));
            assert!(matches!(
                result(&opened),
                Err(MobileError::FolderMissing(_))
            ));
        }
    }
}

#[test]
fn a_new_workspace_begins_with_a_chat_and_a_worktrees_begins_after_its_setup() {
    let device = Device::with_chats();
    let (app, connection) = App::start(&device);
    let made = |place| {
        let (companion, address) = (Arc::clone(&app.companion), app.address.clone());
        let pane =
            aside(move || companion.create_workspace(address, place, Some("codex".into()), true));
        let Said::Layout(call) = connection.next() else {
            panic!("the Workspace is made first");
        };
        let LayoutCall::ApplyLayout(command, answer) = *call;
        answer.ok(LayoutApplied {
            sequence: 1,
            result: LayoutResult::WorkspaceCreated {
                workspace_id: device.workspace,
                tab_id: condr_core::TabId::from_u64(1),
                pane_id: device.terminal,
            },
        });
        (command, pane)
    };
    let (_, pane) = made(NewWorkspace::Open {
        path: "/code/api".into(),
    });
    let ChatCall::OpenChat(open, answer) = connection.call() else {
        panic!("its first Pane becomes a Chat");
    };
    assert_eq!(open.place, ChatPlace::InsteadOf(device.terminal));
    assert_eq!(open.agent, AgentKind::Codex);
    // The Workspace is there all the same.
    answer.fail(Failure::new(kind::PANE_BUSY, "the shell runs something"));
    assert_eq!(result(&pane).unwrap(), device.terminal.as_u64());
    assert!(matches!(
        app.companion.take_events().as_slice(),
        [Event::Error { message, .. }] if message == "the shell runs something"
    ));

    let (command, pane) = made(NewWorkspace::Worktree {
        workspace: device.workspace.as_u64(),
        branch: "fix".into(),
        start: None,
        setup: None,
    });
    assert!(matches!(
        command,
        LayoutCommand::CreateWorktree {
            chat: Some(AgentKind::Codex),
            ..
        }
    ));
    result(&pane).unwrap();
    assert!(connection.is_quiet());
}

/// An app that keeps up with a long answer is woken for it, and one that does not is woken
/// once: the updates add up in the library.
#[test]
fn an_app_that_does_not_take_changes_gets_them_together() {
    let device = Device::with_chats();
    let (mut app, _connection, mut watch) = App::with_chat(&device);
    watch.send(conversation(1, "", Vec::new()));
    app.until("the conversation", |app| app.order.len() == 3);
    while app.changed.recv_timeout(Duration::from_millis(100)).is_ok() {
        app.companion.take_changes();
    }
    for word in 0..100u64 {
        watch.send(grown(2 + word, word * 2, "a "));
    }
    let chat = app.chat();
    let deadline = Instant::now() + PATIENCE;
    while chat.text("entry:answer".into()).unwrap().len() < 200 {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(app.changed.try_iter().count(), 1);
    app.take();
    assert_eq!(app.answer(), "a ".repeat(100).trim_end());
}
