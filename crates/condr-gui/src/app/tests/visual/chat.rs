//! A Chat's Pane (ADR 0115), fed with what a watch brings; `real` has it against a Server
//! and the stand-in CLI.

mod back;
mod composer;
mod real;
mod steps;

use super::dock::create_workspace;
use super::rendering::{deliver_frame, panel_renders, sidebar_renders, workspace_with_a_pane};
use super::tasks::answered;
use super::*;
use crate::app::chat::ChatView;
use crate::app::chat::sample::{Sample, permission};
use crate::app::tests::keystroke;
use crate::app::window_view::WindowScope;
use condr_client::chat::Received;
use condr_core::ChatContent;
use condr_core::GitChangeStatus;
use condr_core::chat::{
    ChatHistory, ChatImage, ChatPhase, ChatPosition, ChatProblem, ChatProblemKind, ChatUpdate,
    EntryChange, EntryContent, EntryId, EntryStatus, MAX_PASTED_TEXT_BYTES, Marker, MarkerKind,
    MessageId, MessagePart, OptionMeaning, Origin, PauseReason, Question, QuestionFormat,
    QueuedMessage, RequestAnswer, RequestKind, RequestOption, RunningStep, Sender, SenderKind,
    TodoItem, TodoStatus, ToolCategory, ToolDiff, TurnOutcome, diff_stat, parse_unified_diff,
};
use condr_core::protocol::{
    Answer, Call, Caller, ChatAnswer, ChatDraft, ChatMessageRef, ChatPage, ChatRequest,
    ChatRequestPart, ChatRequestPartQuery, ChatStepRef, Failure, Request, encode_chat_request,
};
use gpui_kit::base::TextSelection;
use gpui_kit::{ExternalPaths, FileDropEvent, Focusable as _, KeyDownEvent, KeyUpEvent, Keystroke};
use std::sync::mpsc::Receiver;

/// The Pane of a new Workspace as a Chat that holds `sample`, with the keyboard.
fn show(
    window: &mut VisualTestContext,
    view: &Entity<Condr>,
    pane: PaneId,
    sample: &Sample,
) -> Entity<ChatView> {
    let mut content = ChatContent::new(AgentKind::Claude, empty_root());
    content.session_id = Some("0f3a9c1e".into());
    window.update(|window, cx| {
        view.update(cx, |this, cx| this.put_chat(1, pane, content, window, cx));
    });
    window.run_until_parked();
    let chat = window.read(|app| view.read(app).chat_view(1, pane).unwrap().clone());
    deliver(window, &chat, sample.update());
    window.update(|window, cx| {
        let focus = chat.read(cx).focus_handle(cx);
        focus.focus(window, cx);
    });
    settle(window, &chat);
    chat
}

fn deliver(window: &mut VisualTestContext, chat: &Entity<ChatView>, update: ChatUpdate) {
    chat.update(window, |chat, cx| {
        let (received, _) = chat.received(Ok(update), cx);
        assert!(matches!(received, Received::Applied(_)));
    });
}

fn draw(window: &mut VisualTestContext) {
    window.run_until_parked();
    window.update(|window, cx| {
        // What is moving asks for one.
        window.simulate_next_frame(cx);
        _ = window.draw(cx)
    });
}

/// Draws until nothing changes any more: long Markdown is read off the UI thread.
fn settle(window: &mut VisualTestContext, chat: &Entity<ChatView>) {
    let mut before = usize::MAX;
    assert!(
        wait_until(window, |window| {
            draw(window);
            let renders = chat.read_with(window, |chat, _| chat.renders);
            std::mem::replace(&mut before, renders) == renders
        }),
        "the Chat settles"
    );
}

/// What came after `sample`.
fn more(changes: Vec<EntryChange>) -> ChatUpdate {
    ChatUpdate {
        position: ChatPosition {
            epoch: 1,
            revision: 2,
        },
        caught_up: true,
        changes,
        ..ChatUpdate::default()
    }
}

fn append(id: &EntryId, at: usize, text: &str) -> EntryChange {
    EntryChange::Append {
        id: id.clone(),
        at: at as u64,
        text: text.into(),
    }
}

/// The Chat Calls sent since the last look.
fn asked(received: &Receiver<ClientMessage>) -> Vec<ChatRequest> {
    received
        .try_iter()
        .filter_map(|message| match message {
            ClientMessage::Call(Call {
                request: Request::Chat(request),
                ..
            }) => Some(request),
            _ => None,
        })
        .collect()
}

fn answers(received: &Receiver<ClientMessage>) -> Vec<RequestAnswer> {
    asked(received)
        .into_iter()
        .filter_map(|request| match request {
            ChatRequest::AnswerChatRequest(ChatAnswer { answer, .. }) => Some(answer),
            _ => None,
        })
        .collect()
}

fn click(window: &mut VisualTestContext, selector: &'static str) {
    draw(window);
    let bounds = window
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is on screen"));
    window.simulate_click(bounds.center(), Modifiers::default());
    draw(window);
}

fn shows(window: &mut VisualTestContext, selector: &'static str) -> bool {
    draw(window);
    window.debug_bounds(selector).is_some()
}

/// Drops files from the system's file manager on the Chat.
fn drop_on(window: &mut VisualTestContext, files: Vec<std::path::PathBuf>) {
    draw(window);
    let position = window.debug_bounds("chat").unwrap().center();
    let paths = ExternalPaths(files.into());
    // GPUI has nothing under the pointer while the last input was a key.
    window.simulate_mouse_move(position, None, Modifiers::default());
    window.simulate_event(FileDropEvent::Entered { position, paths });
    window.simulate_event(FileDropEvent::Pending { position });
    draw(window);
    window.simulate_event(FileDropEvent::Submit { position });
    draw(window);
}

/// What is written and not sent.
fn written(window: &mut VisualTestContext, view: &Entity<Condr>, pane: PaneId) -> Vec<MessagePart> {
    window.run_until_parked();
    window.read(|app| {
        let connection = view.read(app).connection(1).unwrap();
        connection
            .chats
            .drafts
            .get(&pane)
            .cloned()
            .unwrap_or_default()
    })
}

fn text(text: &str) -> Vec<MessagePart> {
    vec![MessagePart::Text(text.into())]
}

/// A paragraph that is not the same as the next.
fn paragraph(ix: usize) -> String {
    format!("Paragraph {ix} says what was found, in `file_{ix}.rs` and nowhere else.")
}

/// ADR 0115, "Fluency": a piece of new text costs its own Entry, whatever is there already,
/// and draws nothing outside the Chat; nor does a terminal beside it draw the Chat.
#[test]
fn new_text_rebuilds_one_entry_and_draws_nothing_but_its_chat() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::SplitPane {
                focus: false,
                pane_id: pane,
                direction: SplitDirection::Horizontal,
            });
        });
    });
    let mut terminal = None;
    assert!(wait_until(window, |window| {
        terminal = window.read(|app| {
            let session = view.read(app).active_session()?;
            let tab = session.workspaces().first()?.tabs().first()?;
            tab.panes()
                .iter()
                .map(|pane| pane.id())
                .find(|id| *id != pane)
        });
        terminal.is_some_and(|terminal| shows(window, terminal_selector(terminal)))
    }));
    let terminal = terminal.unwrap();

    let mut sample = Sample::new();
    for ix in 0..4 {
        sample.turn(TurnOutcome::Completed, 5);
        sample.user("Look again");
        sample.answer(&paragraph(ix));
    }
    sample.turn(TurnOutcome::Running, 5);
    sample.user("Go on");
    let growing = sample.answer("So far");
    growing.status = EntryStatus::Running;
    let growing = growing.id.clone();
    let chat = show(window, &view, pane, &sample);
    settle_sidebars(window, &view);
    // The new shell still has a title and a folder to tell, which the sidebar shows.
    let _sent = capture_outgoing(window, &view);
    settle(window, &chat);

    let built = |window: &mut VisualTestContext| chat.read_with(window, |it, _| it.texts_built());
    let renders = |window: &mut VisualTestContext| chat.read_with(window, |it, _| it.renders);
    let (texts, drawn) = (built(window), renders(window));
    let (sidebar, beside) = (
        sidebar_renders(window, &view),
        panel_renders(window, &view, terminal),
    );
    let mut at = "So far".len();
    for ix in 0..5 {
        let words = format!(" and {ix}");
        deliver(window, &chat, more(vec![append(&growing, at, &words)]));
        at += words.len();
        draw(window);
    }
    assert_eq!(
        built(window) - texts,
        5,
        "a piece of text is one Entry's work"
    );
    assert!(renders(window) > drawn);
    assert_eq!(sidebar_renders(window, &view), sidebar);
    assert_eq!(panel_renders(window, &view, terminal), beside);

    settle(window, &chat);
    let (texts, drawn) = (built(window), renders(window));
    for _ in 0..5 {
        deliver_frame(window, &view, terminal);
        draw(window);
    }
    assert!(panel_renders(window, &view, terminal) > beside);
    assert_eq!((built(window), renders(window)), (texts, drawn));
}

/// ADR 0115, "Fluency": of ten thousand Entries only those in sight are built, and only
/// they are as new text arrives.
#[test]
fn of_ten_thousand_entries_only_those_in_sight_are_built() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let mut sample = Sample::new();
    for ix in 0..5_000 {
        sample.turn(TurnOutcome::Completed, 5);
        sample.user("Look again");
        sample.answer(&paragraph(ix));
    }
    let chat = show(window, &view, pane, &sample);
    let distinct = |window: &mut VisualTestContext| {
        chat.update(window, |chat, _| {
            let mut rows = std::mem::take(&mut chat.rows_built);
            rows.sort_unstable();
            rows.dedup();
            rows
        })
    };
    let rows = distinct(window);
    assert!(!rows.is_empty() && rows.len() < 60, "{} rows", rows.len());
    assert!(*rows.last().unwrap() > 9_000, "it stands at the end");
    let texts = chat.read_with(window, |chat, _| chat.texts_built());
    assert!(texts < 60, "{texts} texts");

    let last = sample.entries.last().unwrap();
    let EntryContent::Answer { text } = &last.content else {
        unreachable!()
    };
    let update = more(vec![append(&last.id, text.len(), " One more.")]);
    deliver(window, &chat, update);
    draw(window);
    assert!(distinct(window).len() < 60);
}

/// ADR 0115, "Fluency": the rows are made again only for what can change one.
#[test]
fn a_change_of_no_row_makes_none_again() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let mut sample = Sample::new();
    sample.turn(TurnOutcome::Running, 5);
    sample.user("Go on");
    let step = sample.tool(ToolCategory::Run, "cargo test", |_| {});
    step.status = EntryStatus::Running;
    let mut step = step.clone();
    let chat = show(window, &view, pane, &sample);
    let made = |window: &mut VisualTestContext, update| {
        let before = chat.read_with(window, |chat, _| chat.rows_made);
        deliver(window, &chat, update);
        chat.read_with(window, |chat, _| chat.rows_made) - before
    };
    let mut state = sample.state.clone();
    state.effort = Some("max".into());
    let update = ChatUpdate {
        state: Some(Box::new(state)),
        queue: Some(sample.queue.clone()),
        offer: Some(Box::new(sample.offer.clone())),
        ..more(Vec::new())
    };
    assert_eq!(made(window, update), 0);
    assert_eq!(made(window, more(vec![append(&step.id, 0, "ok")])), 0);
    step.status = EntryStatus::Completed;
    let put = EntryChange::Put(Box::new(step));
    assert_eq!(made(window, more(vec![put])), 1);
}

/// ADR 0115, "Where a problem is said": an earlier page that does not come says why where it
/// would be, and is asked for again only by the person.
#[test]
fn an_earlier_page_that_does_not_come_says_why_and_is_asked_for_once() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let received = capture_outgoing(window, &view);
    let mut sample = Sample::new();
    sample.turn(TurnOutcome::Completed, 5);
    sample.user("Look again");
    sample.answer("Done");
    sample.earlier = true;
    let chat = show(window, &view, pane, &sample);
    let page = |window: &mut VisualTestContext| {
        draw(window);
        match &asked(&received)[..] {
            [] => None,
            [ChatRequest::GetChatEntries(page)] => Some(*page),
            other => panic!("one page, not {other:?}"),
        }
    };
    let request = page(window).expect("the page is asked for");
    let failed = Answer::GetChatEntries {
        id: 0,
        request,
        outcome: Err(Failure::new("busy", "The record is being written")),
    };
    answered(window, &view, failed);
    for _ in 0..3 {
        chat.update(window, |_, cx| cx.notify());
        assert_eq!(page(window), None, "it is not asked for by drawing");
    }
    assert!(shows(window, "chat-earlier-failed"));
    click(window, "chat-earlier-again");
    assert!(page(window).is_some());
    assert!(!shows(window, "chat-earlier-failed"));
}

/// ADR 0115, "The process": a conversation that was let go says so while it comes back, once
/// that takes longer than a glance, and no more when it is there or cannot come.
#[test]
fn a_conversation_that_comes_back_says_so_once_it_takes_a_while() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let mut sample = Sample::new();
    sample.state.empty = false;
    sample.state.history = ChatHistory::Loading;
    let chat = show(window, &view, pane, &sample);
    let wait = |window: &mut VisualTestContext| {
        window.executor().advance_clock(Duration::from_millis(200));
        window.run_until_parked();
        shows(window, "chat-restoring")
    };
    assert!(!shows(window, "chat-restoring"), "it would only flash");
    assert!(wait(window));
    assert!(
        shows(window, "chat-composer"),
        "a message can be written meanwhile"
    );
    let problem = ChatProblem::new(ChatProblemKind::StartFailed, "it is broken");
    sample.state.phase = ChatPhase::Problem(problem);
    deliver(window, &chat, sample.update());
    assert!(!wait(window), "it says what is wrong instead");
    sample.state.phase = ChatPhase::Starting;
    deliver(window, &chat, sample.update());
    assert!(wait(window));
    sample.state.history = ChatHistory::Whole;
    sample.turn(TurnOutcome::Completed, 5);
    sample.user("Look again");
    deliver(window, &chat, sample.update());
    assert!(!wait(window));
}

/// ADR 0115, "Starting one": an empty Chat says where it is unless that is the Root
/// Directory, outside the Workspace too.
#[test]
fn an_empty_chat_says_where_it_is() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let outside = std::env::temp_dir().join("elsewhere");
    for (directory, says) in [
        (empty_root(), false),
        (empty_root().join("crates"), true),
        (outside, true),
    ] {
        let content = ChatContent::new(AgentKind::Claude, directory.clone());
        window.update(|window, cx| {
            view.update(cx, |this, cx| this.put_chat(1, pane, content, window, cx));
        });
        assert!(shows(window, "chat-empty"));
        assert_eq!(shows(window, "chat-folder"), says, "{directory:?}");
    }
}

/// What an Agent says by itself as it starts, as Codex does of its configuration, leaves the
/// Chat empty, and its Agent to be chosen.
#[test]
fn an_empty_chat_keeps_its_agent_to_choose_whatever_the_agent_said() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let mut sample = Sample::new();
    sample.push(EntryContent::Marker(Marker {
        kind: MarkerKind::Notice,
        text: "Bad key in config.toml".into(),
        by: None,
    }));
    sample.state.empty = true;
    show(window, &view, pane, &sample);
    assert!(shows(window, "chat-empty") && shows(window, "chat-agent"));
    sample.state.empty = false;
    show(window, &view, pane, &sample);
    assert!(!shows(window, "chat-empty") && !shows(window, "chat-agent"));
}

/// ADR 0115, "An empty Chat": the Agents to choose from are those the Device has; the others
/// are one step further in, where none can be chosen.
#[test]
fn agents_not_installed_are_apart_from_those_to_choose_from() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    // The Server's own answer would take the place of this one.
    assert!(wait_until(window, |window| window.read(|app| {
        let agents = &view.read(app).connection(1).unwrap().agents;
        agents.on_path.is_some()
    })));
    let received = capture_outgoing(window, &view);
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            let installed = vec![AgentKind::Claude, AgentKind::Codex];
            this.connection_mut(1).unwrap().agents.on_path = Some(installed);
        });
    });
    let mut sample = Sample::new();
    sample.state.empty = true;
    show(window, &view, pane, &sample);
    let chosen = || {
        let asked = asked(&received).into_iter();
        let chosen = asked.filter_map(|request| match request {
            ChatRequest::SetChat(change) => change.agent,
            _ => None,
        });
        chosen.collect::<Vec<_>>()
    };
    // The last row opens the others.
    click(window, "chat-agent");
    window.simulate_keystrokes("up right down enter");
    assert_eq!(chosen(), []);
    window.simulate_keystrokes("escape escape");
    click(window, "chat-agent");
    window.simulate_keystrokes("up up enter");
    assert_eq!(chosen(), [AgentKind::Codex]);
}

/// ADR 0115, "The composer": the effort is a slider under the model, moved with the pointer or
/// the keys, and asks once it rests; the models are a list one step further in.
#[test]
fn the_effort_is_a_slider_under_the_model() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let received = capture_outgoing(window, &view);
    let mut sample = Sample::new();
    show(window, &view, pane, &sample);
    let changes = |received: &Receiver<ClientMessage>| {
        let mut changes = Vec::new();
        for request in asked(received) {
            if let ChatRequest::SetChat(change) = request {
                changes.extend(change.model.or(change.effort));
            }
        }
        changes
    };
    // From High, its third of five.
    click(window, "chat-model");
    window.simulate_keystrokes("right right");
    assert_eq!(changes(&received), ["xhigh", "max"]);
    window.simulate_keystrokes("right");
    assert_eq!(changes(&received), [""; 0], "there is no more");
    window.simulate_keystrokes("left left left");
    let asked = changes(&received);
    assert_eq!(asked, ["xhigh", "medium"], "High is what it has");
    let slider = window.debug_bounds("chat-effort").unwrap();
    let track = |share: f32| {
        let x = slider.left() + slider.size.width * share;
        point(x, slider.center().y)
    };
    window.simulate_mouse_down(track(0.05), MouseButton::Left, Modifiers::default());
    window.simulate_mouse_move(track(0.5), MouseButton::Left, Modifiers::default());
    window.simulate_mouse_move(track(0.95), MouseButton::Left, Modifiers::default());
    assert_eq!(changes(&received), [""; 0], "it is still held");
    window.simulate_mouse_up(track(0.95), MouseButton::Left, Modifiers::default());
    assert_eq!(changes(&received), ["max"]);
    assert!(shows(window, "chat-effort"));
    // The models stand one step further in, for the keys and the pointer.
    window.simulate_keystrokes("down right down enter");
    assert_eq!(changes(&received), ["haiku"]);
    assert!(!shows(window, "chat-effort"));
    click(window, "chat-model");
    let slider = window.debug_bounds("chat-effort").unwrap();
    // Over the effort's own row.
    let row = point(slider.center().x, slider.top() - px(48.));
    window.simulate_mouse_move(row, None, Modifiers::default());
    draw(window);
    let within = point(slider.right() + px(60.), row.y);
    window.simulate_mouse_move(within, None, Modifiers::default());
    window.simulate_click(within, Modifiers::default());
    draw(window);
    let asked = changes(&received);
    assert!(matches!(&asked[..], [model] if model == "opus" || model == "haiku"));
    assert!(!shows(window, "chat-effort"));

    // The keys are the menu's where a command opened it, too, `/model` with the list alone.
    window.simulate_input("/effort");
    window.simulate_keystrokes("enter");
    assert!(shows(window, "chat-effort"));
    window.simulate_keystrokes("right escape");
    assert_eq!(changes(&received), ["xhigh"]);
    window.simulate_input("/model");
    window.simulate_keystrokes("enter");
    assert!(!shows(window, "chat-effort"));
    window.simulate_keystrokes("down enter");
    assert_eq!(changes(&received), ["haiku"]);

    // One level leaves nothing to slide, and here nothing to switch either.
    sample.offer.abilities.ultracode = false;
    for model in &mut sample.offer.models {
        model.efforts.truncate(1);
        model.speeds.clear();
    }
    show(window, &view, pane, &sample);
    click(window, "chat-model");
    assert!(!shows(window, "chat-effort"));
    window.simulate_keystrokes("down enter");
    assert_eq!(changes(&received), ["haiku"]);
}

/// ADR 0115, "The composer": Fast mode and Ultracode are switches in the model's menu, for the
/// pointer and the keys, which leave it open; what is on shows on its button.
#[test]
fn fast_and_ultracode_are_switches_in_the_models_menu() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let received = capture_outgoing(window, &view);
    let mut sample = Sample::new();
    let chat = show(window, &view, pane, &sample);
    let changes = || {
        let asked = asked(&received).into_iter();
        let changes = asked.filter_map(|request| match request {
            ChatRequest::SetChat(change) => Some((change.speed, change.ultracode)),
            _ => None,
        });
        changes.collect::<Vec<_>>()
    };
    let fast = |speed: &str| (Some(speed.to_owned()), None);
    let ultracode = |on| (None, Some(on));
    click(window, "chat-model");
    click(window, "chat-fast");
    assert_eq!(changes(), [fast("fast")]);
    assert!(shows(window, "chat-fast"), "the menu stays");
    // The row keeps its place for the keys.
    window.simulate_keystrokes("enter");
    assert_eq!(changes(), [fast("fast")]);
    window.simulate_keystrokes("down enter enter up enter");
    let asked = [ultracode(true), ultracode(true), fast("fast")];
    assert_eq!(changes(), asked);
    assert!(!shows(window, "chat-fast-on") && !shows(window, "chat-ultracode-on"));

    sample.state.speed = Some("fast".into());
    sample.state.ultracode = true;
    deliver(window, &chat, sample.update());
    settle(window, &chat);
    assert!(shows(window, "chat-fast-on") && shows(window, "chat-ultracode-on"));
    window.simulate_keystrokes("enter escape");
    assert_eq!(changes(), [fast("standard")]);
    assert!(!shows(window, "chat-fast"));
    window.simulate_input("/fast");
    window.simulate_keystrokes("enter");
    assert!(shows(window, "chat-fast"));
    window.simulate_keystrokes("escape");

    // It stays chosen while a model without it is in use, and shows nowhere.
    sample.state.model = Some("haiku".into());
    show(window, &view, pane, &sample);
    assert!(!shows(window, "chat-fast-on") && shows(window, "chat-ultracode-on"));
    click(window, "chat-model");
    assert!(!shows(window, "chat-fast") && shows(window, "chat-ultracode"));
}

/// ADR 0115, "Nothing unknown passes silently": a shared row does not pass a step that failed for one that
/// went well.
#[test]
fn a_shared_row_says_that_a_step_in_it_failed() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let mut sample = Sample::new();
    sample.turn(TurnOutcome::Running, 5);
    sample.tool(ToolCategory::Read, "a.rs", |_| {});
    sample.tool(ToolCategory::Read, "b.rs", |_| {});
    show(window, &view, pane, &sample);
    assert!(!shows(window, "chat-group-failed"));
    sample.entries[0].status = EntryStatus::Failed;
    show(window, &view, pane, &sample);
    assert!(shows(window, "chat-group-failed"));
}

/// ADR 0115, "One way in": where nothing can be sent, what waits is still there to take back.
#[test]
fn the_queue_stays_in_sight_where_nothing_can_be_written() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let received = capture_outgoing(window, &view);
    for kind in [
        ChatProblemKind::HeldElsewhere,
        ChatProblemKind::ConversationGone,
        ChatProblemKind::HandoverFailed,
    ] {
        let mut sample = Sample::new();
        sample.turn(TurnOutcome::Interrupted, 5);
        sample.user("Look");
        sample.queue.paused = Some(PauseReason::Interrupted);
        sample.queue.messages = vec![QueuedMessage {
            id: MessageId::from_u128(9),
            sender: Sender {
                kind: SenderKind::User,
                name: None,
                origin: Origin::Desktop,
            },
            parts: text("and then"),
            cut: false,
            queued_at: 0,
            command: false,
            replaces: None,
        }];
        sample.state.phase = ChatPhase::Problem(ChatProblem::new(kind, ""));
        show(window, &view, pane, &sample);
        assert!(!shows(window, "chat-composer"));
        assert!(!shows(window, "chat-queue-continue"));
        let _ = asked(&received);
        click(window, "chat-take-back");
        assert!(
            matches!(&asked(&received)[..], [ChatRequest::TakeBackChatMessage(_)]),
            "{kind:?}"
        );
    }
}

/// The card of to-dos grows with the interface font, and the conversation keeps clear of it.
#[test]
fn the_conversation_keeps_clear_of_the_card_at_any_font_size() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let mut sample = Sample::new();
    sample.turn(TurnOutcome::Running, 5);
    sample.user("Look");
    sample.state.todo = vec![TodoItem {
        text: "Look again".into(),
        status: TodoStatus::Pending,
    }];
    window.simulate_resize(size(px(1800.), px(900.)));
    show(window, &view, pane, &sample);
    let mut widths = Vec::new();
    for font_size in [16., 26.] {
        window.update(|window, cx| {
            gpui_kit::component::Theme::global_mut(cx).font_size = px(font_size);
            window.refresh();
        });
        assert!(shows(window, "chat-aside"));
        let card = window.debug_bounds("chat-aside").unwrap();
        let composer = window.debug_bounds("chat-composer").unwrap();
        assert!(composer.right() < card.left(), "{composer:?} {card:?}");
        widths.push(card.size.width);
    }
    assert!(widths[1] > widths[0]);
}

/// One with a command left running at its start, and a long answer after it.
fn left_running() -> (Sample, EntryId) {
    let mut sample = Sample::new();
    sample.turn(TurnOutcome::Completed, 5);
    sample.user("Start it");
    sample.tool(ToolCategory::Read, "package.json", |_| {});
    let step = sample.tool(ToolCategory::Run, "npm run dev", |tool| {
        tool.output = "ready in 420 ms".into();
    });
    step.status = EntryStatus::Running;
    let id = step.id.clone();
    for index in 0..40 {
        sample.answer(&paragraph(index));
    }
    sample.state.background = vec![RunningStep::new(id.clone(), "Run the dev server")];
    (sample, id)
}

/// ADR 0121: a row of the card leads to its step, in the row it shares, and its button stops
/// that one alone.
#[test]
fn a_background_task_leads_to_its_step_and_is_stopped_alone() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let received = capture_outgoing(window, &view);
    let (mut sample, step) = left_running();
    window.simulate_resize(size(px(1800.), px(900.)));
    show(window, &view, pane, &sample);
    assert!(shows(window, "chat-aside") && !shows(window, "chat-background-tag"));
    assert!(!shows(window, "chat-step"), "its step is far above");
    _ = asked(&received);

    click(window, "chat-stop-step");
    let stop = ChatStepRef {
        pane,
        entry: step.clone(),
        by: Caller::app(Origin::Desktop),
    };
    let stop = [ChatRequest::StopChatStep(stop)];
    assert_eq!(asked(&received), stop);
    assert!(!shows(window, "chat-step"), "its button leads nowhere");
    sample.state.background[0].stopping = true;
    show(window, &view, pane, &sample);
    click(window, "chat-stop-step");
    assert!(asked(&received).is_empty(), "it is on its way");
    sample.offer.abilities.stop_steps = false;
    show(window, &view, pane, &sample);
    assert!(!shows(window, "chat-stop-step"));

    click(window, "chat-running");
    assert!(shows(window, "chat-part") && shows(window, "chat-given"));

    // In a narrow Pane it is a tag, whose list goes as a row leads away from it.
    window.simulate_resize(size(px(900.), px(700.)));
    let (mut sample, _) = left_running();
    show(window, &view, pane, &sample);
    assert!(!shows(window, "chat-aside") && !shows(window, "chat-given"));
    click(window, "chat-background-tag");
    click(window, "chat-running");
    assert!(!shows(window, "chat-running") && shows(window, "chat-given"));
    sample.state.background.clear();
    show(window, &view, pane, &sample);
    assert!(!shows(window, "chat-background-tag"));
}

/// A step on an earlier page is shown once that is here.
#[test]
fn a_background_task_from_an_earlier_page_is_looked_for() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let received = capture_outgoing(window, &view);
    let (mut sample, _) = left_running();
    let first = sample.entries.iter().position(|entry| entry.order > 3);
    let earlier = sample.entries.drain(..first.unwrap()).collect();
    sample.earlier = true;
    window.simulate_resize(size(px(1800.), px(900.)));
    show(window, &view, pane, &sample);
    assert!(asked(&received).is_empty());
    click(window, "chat-running");
    let request = match &asked(&received)[..] {
        [ChatRequest::GetChatEntries(page)] => *page,
        other => panic!("one page, not {other:?}"),
    };
    let page = ChatPage {
        entries: earlier,
        turns: Vec::new(),
        earlier: false,
        void: false,
    };
    let page = Answer::GetChatEntries {
        id: 0,
        request,
        outcome: Ok(page),
    };
    answered(window, &view, page);
    assert!(shows(window, "chat-given"));
}

/// A record that cannot be read says why, in the words of who could not.
#[test]
fn a_record_that_cannot_be_read_says_why() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let mut sample = Sample::new();
    sample.state.history = ChatHistory::Unreadable("line 3 is no JSON".into());
    sample.turn(TurnOutcome::Completed, 5);
    sample.answer("Done");
    show(window, &view, pane, &sample);
    assert!(shows(window, "chat-history-unreadable"));
    sample.state.history = ChatHistory::Dropped;
    show(window, &view, pane, &sample);
    assert!(!shows(window, "chat-history-unreadable"));
}

/// A selection in an answer stays while the answer goes on, and holds the conversation where
/// it is until it is let go of.
#[test]
fn a_selection_stays_while_new_text_arrives() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let mut sample = Sample::new();
    sample.turn(TurnOutcome::Running, 5);
    sample.user("Go on");
    let answer = sample.answer(&paragraph(1));
    answer.status = EntryStatus::Running;
    let answer = answer.id.clone();
    let chat = show(window, &view, pane, &sample);

    let bounds = window.debug_bounds("chat-answer").unwrap();
    let start = bounds.origin + point(px(4.), px(10.));
    let end = start + point(px(160.), px(0.));
    window.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    window.simulate_mouse_move(end, MouseButton::Left, Modifiers::default());
    draw(window);
    window.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    draw(window);
    let selected = |window: &mut VisualTestContext| window.update(TextSelection::has_selection);
    assert!(selected(window));

    let mut at = paragraph(1).len();
    for ix in 2..60 {
        let words = format!("\n\n{}", paragraph(ix));
        deliver(window, &chat, more(vec![append(&answer, at, &words)]));
        at += words.len();
    }
    settle(window, &chat);
    assert!(selected(window), "new text let go of it");
    assert_eq!(
        window.debug_bounds("chat-answer").unwrap().origin,
        bounds.origin,
        "the text under it moved"
    );
    assert!(shows(window, "chat-jump"), "there is a way back to the end");

    click(window, "chat-jump");
    settle(window, &chat);
    assert!(window.debug_bounds("chat-answer").unwrap().origin.y < bounds.origin.y);
}

/// At the end there is no way back to it, though the rows far above were never drawn.
#[test]
fn a_selection_at_the_end_of_a_long_conversation_is_at_the_end() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let mut sample = Sample::new();
    for ix in 0..60 {
        sample.turn(TurnOutcome::Completed, 5);
        sample.user("Look again");
        sample.answer(&paragraph(ix));
    }
    show(window, &view, pane, &sample);
    let start = window.debug_bounds("chat-answer").unwrap().origin + point(px(4.), px(10.));
    let end = start + point(px(160.), px(0.));
    window.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    window.simulate_mouse_move(end, MouseButton::Left, Modifiers::default());
    draw(window);
    window.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
    draw(window);
    assert!(window.update(TextSelection::has_selection));
    assert!(!shows(window, "chat-jump"));
}

/// Opening a Turn's steps keeps the line that was clicked where it is.
#[test]
fn a_row_that_is_opened_stays_where_it_is() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let mut sample = Sample::new();
    for ix in 0..30 {
        sample.turn(TurnOutcome::Completed, 5);
        sample.user("Look again");
        sample.answer(&paragraph(ix));
    }
    sample.turn(TurnOutcome::Completed, 65);
    sample.user("Run them");
    for ix in 0..12 {
        sample.tool(ToolCategory::Run, &format!("cargo test {ix}"), |_| {});
    }
    sample.answer("They pass.");
    let chat = show(window, &view, pane, &sample);

    let step = window.debug_bounds("chat-step").unwrap();
    assert!(!shows(window, "chat-part"));
    click(window, "chat-step");
    settle(window, &chat);
    assert!(shows(window, "chat-part"));
    assert_eq!(
        window.debug_bounds("chat-step").unwrap().origin,
        step.origin
    );
}

/// ADR 0115, "Requests": one that came cut is fetched, and can be denied and not allowed
/// before it is here whole. It is answered once however often it is clicked.
#[test]
fn a_request_that_came_cut_is_allowed_only_once_it_is_whole() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let received = capture_outgoing(window, &view);
    let mut sample = Sample::new();
    sample.turn(TurnOutcome::Running, 5);
    let request = sample.request(permission("rm", "rm -r buil", None));
    request.cut = Some(100_000);
    let EntryContent::Request(content) = &mut request.content else {
        unreachable!()
    };
    content.options.push(RequestOption {
        id: "other".into(),
        meaning: OptionMeaning::Other,
        label: Some("In a sandbox".into()),
        rule: None,
    });
    let id = request.id.clone();
    show(window, &view, pane, &sample);
    assert!(
        asked(&received)
            .iter()
            .any(|asked| matches!(asked, ChatRequest::GetChatRequest(part) if part.request == id)),
        "the rest is asked for"
    );

    click(window, "chat-option-e1-allow");
    click(window, "chat-option-e1-other");
    assert_eq!(answers(&received), []);

    let EntryContent::Request(mut whole) = sample.entries[0].content.clone() else {
        unreachable!()
    };
    whole.kind = permission("rm", "rm -r build dist", None);
    let data = encode_chat_request(&whole);
    let part = Answer::GetChatRequest {
        id: 0,
        request: ChatRequestPartQuery {
            pane,
            request: id,
            offset: 0,
        },
        outcome: Ok(ChatRequestPart {
            total: data.len() as u64,
            data,
        }),
    };
    answered(window, &view, part);
    click(window, "chat-option-e1-allow");
    click(window, "chat-option-e1-allow");
    assert_eq!(
        answers(&received),
        [RequestAnswer::Option {
            id: "allow".into(),
            reason: None
        }]
    );
}

/// Codex names what it would always allow by the whole command.
#[test]
fn an_option_with_a_long_name_stays_inside_its_card() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let mut sample = Sample::new();
    sample.turn(TurnOutcome::Running, 5);
    let request = sample.request(permission("ls", "ls", None));
    let EntryContent::Request(content) = &mut request.content else {
        unreachable!()
    };
    for (id, meaning) in [
        ("other", OptionMeaning::Other),
        ("always", OptionMeaning::AllowAlways),
    ] {
        content.options.push(RequestOption {
            id: id.into(),
            meaning,
            label: Some("Yes, and all like it. ".repeat(20)),
            rule: None,
        });
    }
    show(window, &view, pane, &sample);
    let card = window.debug_bounds("chat-request").unwrap();
    for option in ["chat-option-e1-other", "chat-option-e1-always"] {
        assert!(window.debug_bounds(option).unwrap().right() < card.right());
    }
}

/// Two Requests may wait at once, and a key reaches the button that has the keyboard.
#[test]
fn a_key_answers_the_request_it_was_meant_for() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let received = capture_outgoing(window, &view);
    let mut sample = Sample::new();
    sample.turn(TurnOutcome::Running, 5);
    sample.request(permission("ls", "ls", None));
    sample.request(permission("rm", "rm -r build", None));
    let chat = show(window, &view, pane, &sample);
    // Back from the composer, past its menu, is the last button of the last card, and once
    // that one is answered, of the card before.
    let mut requests = Vec::new();
    for _ in 0..2 {
        window.update(|window, cx| {
            chat.read(cx).focus_handle(cx).focus(window, cx);
            window.focus_prev(cx);
            window.focus_prev(cx);
        });
        draw(window);
        let keystroke = Keystroke::parse("enter").unwrap();
        window.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        window.simulate_event(KeyUpEvent { keystroke });
        requests.extend(asked(&received).into_iter().map(|request| match request {
            ChatRequest::AnswerChatRequest(answer) => answer.request.to_string(),
            other => panic!("an answer, not {other:?}"),
        }));
    }
    assert_eq!(requests, ["e2", "e1"]);
}

/// ADR 0115, "Requests": what this build does not know is shown by what the Server says of
/// it, an Entry and a Request alike, and a change the Kit reads no patch in is shown as text.
#[test]
fn what_this_build_does_not_know_is_shown() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let mut sample = Sample::new();
    sample.turn(TurnOutcome::Running, 5);
    let entry = sample.push(EntryContent::Unknown {
        kind: "canvas_preview".into(),
    });
    entry.summary = "canvas_preview".into();
    let asks = sample.request(RequestKind::Unknown);
    asks.summary = "browser_handoff".into();
    show(window, &view, pane, &sample);
    assert!(shows(window, "chat-unknown"));
    assert!(shows(window, "chat-unsupported"));

    let mut sample = Sample::new();
    sample.turn(TurnOutcome::Running, 5);
    // The later lines first.
    let hunks = parse_unified_diff("@@ -90,1 +90,1 @@\n-a\n+b\n@@ -3,1 +3,1 @@\n-c\n+d\n");
    assert_eq!(hunks.len(), 2);
    let mut kind = permission("Edit", "", None);
    if let RequestKind::Permission { diffs, .. } = &mut kind {
        diffs.push(ToolDiff {
            path: "src/lib.rs".into(),
            old_path: None,
            status: GitChangeStatus::Modified,
            stat: diff_stat(&hunks),
            hunks,
        });
    }
    sample.request(kind);
    show(window, &view, pane, &sample);
    assert!(shows(window, "chat-output"));
}

/// ADR 0115, "Requests": a secret answer goes to the Server and is kept nowhere. The question
/// that takes only one's own words has the keyboard in them.
#[test]
fn a_secret_answer_is_sent_and_never_kept() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let received = capture_outgoing(window, &view);
    let mut sample = Sample::new();
    sample.turn(TurnOutcome::Running, 5);
    let question = |id: &str, secret, format| Question {
        id: id.into(),
        header: None,
        text: id.into(),
        options: Vec::new(),
        multiple: false,
        own_words: true,
        format,
        secret,
        required: true,
    };
    sample.request(RequestKind::Question {
        message: None,
        questions: vec![
            question("port", false, QuestionFormat::Integer),
            question("token", true, QuestionFormat::Text),
        ],
    });
    show(window, &view, pane, &sample);
    assert!(shows(window, "chat-questions") && !shows(window, "chat-composer"));

    // Not a number, so it goes nowhere.
    window.simulate_input("80a");
    window.simulate_keystrokes("enter");
    draw(window);
    window.simulate_keystrokes("backspace");
    window.simulate_input("80");
    window.simulate_keystrokes("enter");
    draw(window);
    window.simulate_input("hunter2");
    draw(window);
    window.simulate_keystrokes("enter");
    draw(window);
    assert_eq!(
        answers(&received),
        [RequestAnswer::Answers(
            [
                ("port".to_owned(), vec!["8080".to_owned()]),
                ("token".to_owned(), vec!["hunter2".to_owned()]),
            ]
            .into()
        )]
    );
    assert_eq!(written(window, &view, pane), []);
}

/// ADR 0115, "Messages": Enter sends what is written and no more; what is typed after it
/// stays, and a message the Server refuses comes back before that.
#[test]
fn text_typed_after_sending_is_kept() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let received = capture_outgoing(window, &view);
    let mut sample = Sample::new();
    sample.turn(TurnOutcome::Running, 5);
    sample.user("Go on");
    show(window, &view, pane, &sample);

    window.simulate_input("one");
    window.simulate_keystrokes(&format!("{SECONDARY}-enter"));
    window.simulate_input("two");
    let sent: Vec<_> = asked(&received)
        .into_iter()
        .filter_map(|request| match request {
            ChatRequest::SendChatMessage(message) => Some(message),
            _ => None,
        })
        .collect();
    assert_eq!(sent.len(), 1);
    assert_eq!((&sent[0].parts, sent[0].steer), (&text("one"), false));
    assert_eq!(written(window, &view, pane), text("two"));

    let refused = Answer::SendChatMessage {
        id: 0,
        request: sent[0].clone(),
        outcome: Err(Failure::new("busy", "Not now")),
    };
    answered(window, &view, refused);
    draw(window);
    assert_eq!(written(window, &view, pane), text("one\ntwo"));

    // Steered into the Turn under way.
    window.simulate_keystrokes("enter");
    assert!(matches!(
        &asked(&received)[..],
        [ChatRequest::SendChatMessage(message)] if message.steer
    ));
    assert_eq!(written(window, &view, pane), []);

    // The button interrupts while a Turn runs, but not by the second click of a double
    // click, whose first was on Send.
    let button = window.debug_bounds("chat-interrupt").unwrap().center();
    super::terminal::double_click(window, button);
    window.run_until_parked();
    assert_eq!(asked(&received).len(), 0);
    click(window, "chat-interrupt");
    assert!(matches!(
        asked(&received)[..],
        [ChatRequest::InterruptChat(_)]
    ));
}

/// ADR 0119: what the CLI expects next is offered in the empty composer, and only written by
/// taking it; the Agent's greeting is for a Chat with no message.
#[test]
fn a_suggestion_is_written_by_taking_it_and_sent_by_enter() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let received = capture_outgoing(window, &view);
    let chat = show(window, &view, pane, &Sample::new());
    let hint = |window: &mut VisualTestContext| {
        draw(window);
        chat.read_with(window, |chat, _| chat.hint().to_owned())
    };
    assert_eq!(hint(window), "How can I help you?");

    let suggested = vec![
        MessagePart::Text("Run the tests in\n".into()),
        MessagePart::File("src/preview.rs".into()),
    ];
    let mut revision = 1;
    let mut state = |window: &mut VisualTestContext, suggestion: &[MessagePart]| {
        revision += 1;
        let mut state = Sample::new().state;
        state.empty = false;
        state.suggestion = suggestion.to_vec();
        let mut update = more(Vec::new());
        update.position.revision = revision;
        update.state = Some(state.into());
        deliver(window, &chat, update);
    };
    state(window, &[]);
    assert_eq!(hint(window), "");
    assert!(!shows(window, "chat-suggestion"));
    window.simulate_keystrokes("right enter");
    assert_eq!(asked(&received).len(), 0);

    for take in ["tab", "right", "click"] {
        state(window, &suggested);
        assert_eq!(hint(window), "Run the tests in src/preview.rs");
        assert!(shows(window, "chat-suggestion"));
        // Nothing is written yet, so there is nothing to send.
        window.simulate_keystrokes("enter");
        assert_eq!(asked(&received).len(), 0);
        // Typing hides it, and deleting that brings it back.
        window.simulate_input("x");
        assert!(!shows(window, "chat-suggestion"));
        window.simulate_keystrokes("backspace");
        assert!(shows(window, "chat-suggestion"));

        match take {
            "click" => {
                window.update(|window, cx| window.blur(cx));
                click(window, "chat-suggestion");
            }
            key => window.simulate_keystrokes(key),
        }
        assert_eq!(written(window, &view, pane), suggested, "{take}");
        assert!(!shows(window, "chat-suggestion"));
        assert_eq!(asked(&received).len(), 0);
        // The keyboard is the composer's, its cursor at the end.
        window.simulate_input("!");
        window.simulate_keystrokes("enter");
        let sent = asked(&received);
        let [ChatRequest::SendChatMessage(message)] = &sent[..] else {
            panic!("one message is sent: {sent:?}");
        };
        let mut expected = suggested.clone();
        expected.push(MessagePart::Text("!".into()));
        assert_eq!(message.parts, expected, "{take}");
        // Sent, but the Server has not said so.
        assert!(!shows(window, "chat-suggestion"));
        assert_eq!(hint(window), "");
        let answer = Answer::SendChatMessage {
            id: 0,
            request: message.clone(),
            outcome: Err(Failure::new("busy", "Not now")),
        };
        answered(window, &view, answer);
        draw(window);
        window.simulate_keystrokes(&format!("{SECONDARY}-a backspace"));
    }
}

/// Enter steers or queues as Settings has it, and Cmd/Ctrl+Enter does the other; the button
/// does what Enter does once something is written. A command always queues.
#[test]
fn enter_does_with_a_message_what_settings_say() {
    use crate::app::chat::DefaultSend;
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let received = capture_outgoing(window, &view);
    let mut sample = Sample::new();
    sample.turn(TurnOutcome::Running, 5);
    sample.user("Go on");
    show(window, &view, pane, &sample);
    let steered = || match &asked(&received)[..] {
        [ChatRequest::SendChatMessage(message)] => message.steer,
        other => panic!("one message is sent: {other:?}"),
    };
    let other = format!("{SECONDARY}-enter");
    for (default, steers) in [(DefaultSend::Steer, true), (DefaultSend::Queue, false)] {
        window.update(|_, cx| view.update(cx, |this, cx| this.set_default_send(default, cx)));
        window.run_until_parked();
        window.simulate_input("one");
        window.simulate_keystrokes("enter");
        assert_eq!(steered(), steers, "{default:?}");
        window.simulate_input("two");
        window.simulate_keystrokes(&other);
        assert_eq!(steered(), !steers, "{default:?}");
        window.simulate_input("three");
        draw(window);
        assert!(!shows(window, "chat-interrupt"));
        click(window, "chat-send");
        assert_eq!(steered(), steers, "{default:?}");
        draw(window);
        assert!(shows(window, "chat-interrupt"), "nothing is written");
    }
    for keys in ["enter", &other] {
        window.simulate_input("/compact ");
        window.simulate_keystrokes(keys);
        assert!(!steered(), "a command queues");
    }
}

/// A message can be stopped before its Agent began on it, which may be never.
#[test]
fn a_message_the_agent_has_not_begun_on_can_be_stopped() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane_id = workspace_with_a_pane(window, &view);
    let received = capture_outgoing(window, &view);
    let mut sample = Sample::new();
    sample.user("Go on").turn = None;
    show(window, &view, pane_id, &sample);
    assert!(!shows(window, "chat-interrupt"));

    sample.state.working = true;
    show(window, &view, pane_id, &sample);
    click(window, "chat-interrupt");
    assert!(matches!(
        asked(&received)[..],
        [ChatRequest::InterruptChat(_)]
    ));
}

/// What is written while a permission request waits is its refusal's reason, and comments
/// while a plan does; neither is a message.
#[test]
fn text_answers_the_request_that_waits() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let received = capture_outgoing(window, &view);
    for kind in [
        permission("git push", "git push", None),
        RequestKind::PlanReview {
            plan: "# A plan".into(),
        },
    ] {
        let mut sample = Sample::new();
        sample.turn(TurnOutcome::Running, 5);
        sample.request(kind);
        show(window, &view, pane, &sample);
        window.simulate_input("not yet");
        window.simulate_keystrokes("enter");
        let asked = asked(&received);
        assert!(
            matches!(
                &asked[..],
                [ChatRequest::AnswerChatRequest(ChatAnswer {
                    answer: RequestAnswer::Deny { reason: Some(reason) },
                    ..
                })] if reason == "not yet"
            ),
            "{asked:?}"
        );
    }
}

/// An image cannot be part of the reason, so it follows into the Turn.
#[test]
fn an_image_follows_the_refusal_it_was_sent_with() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let received = capture_outgoing(window, &view);
    let mut sample = Sample::new();
    sample.turn(TurnOutcome::Running, 5);
    sample.request(permission("rm", "rm -r build", None));
    let image = MessagePart::Image(ChatImage {
        id: "i".into(),
        mime: "image/png".into(),
        name: Some("shot.png".into()),
        bytes: 3,
    });
    show(window, &view, pane, &sample);
    let message = ChatMessageRef {
        pane,
        id: MessageId::from_u128(1),
    };
    let taken_back = Answer::TakeBackChatMessage {
        id: 0,
        request: message,
        outcome: Ok(ChatDraft { parts: vec![image] }),
    };
    answered(window, &view, taken_back);
    window.simulate_input("like this");
    asked(&received);
    window.simulate_keystrokes("enter");
    let sent = asked(&received);
    assert!(
        matches!(
            &sent[..],
            [
                ChatRequest::AnswerChatRequest(ChatAnswer {
                    answer: RequestAnswer::Deny { reason: Some(reason) },
                    ..
                }),
                ChatRequest::SendChatMessage(message),
            ] if reason == "like this"
                && matches!(message.parts[..], [MessagePart::Image(_)])
                && message.steer
        ),
        "{sent:?}"
    );
}

/// ADR 0115, "Messages": an image dropped on a Chat goes into its message and any other file
/// is named by its path; what only says it is an image is refused at once.
#[test]
fn dropped_images_go_into_the_message_and_other_files_by_their_paths() {
    let _serial_guard = acquire_visual_test_lock();
    let directory = TestDirectory::new("chat-drop");
    let picture = directory.0.join("shot.png");
    image::RgbaImage::new(4, 4).save(&picture).unwrap();
    let broken = directory.0.join("broken.png");
    std::fs::write(&broken, "not a picture").unwrap();
    let notes = directory.0.join("notes.md");
    std::fs::write(&notes, "notes").unwrap();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let mut sample = Sample::new();
    sample.turn(TurnOutcome::Completed, 5);
    sample.user("Look");
    sample.answer(&paragraph(1));
    show(window, &view, pane, &sample);

    drop_on(window, vec![picture, broken, notes.clone()]);
    let notes = notes.to_string_lossy().into_owned();
    assert!(
        wait_until(window, |window| {
            draw(window);
            let refused = window.update(|window, cx| window.notifications(cx).len()) == 1;
            refused
                && matches!(
                    &written(window, &view, pane)[..],
                    [MessagePart::Image(image), MessagePart::File(path), MessagePart::Text(space)]
                        if image.mime == "image/png" && *path == notes && space == " "
                )
        }),
        "{:?}",
        written(window, &view, pane)
    );
}

/// ADR 0043: a Chat that goes to another window takes along what is on its way into its
/// message, an image that waits for its Device, one being read and a long text pasted.
#[test]
fn a_chat_in_another_window_goes_on_with_its_message() {
    let _serial_guard = acquire_visual_test_lock();
    let directory = TestDirectory::new("chat-moves");
    let pictures = ["one.png", "two.png"].map(|name| {
        let picture = directory.0.join(name);
        image::RgbaImage::new(4, 4).save(&picture).unwrap();
        picture
    });
    let [one, two] = pictures;
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let (_, tab, pane) = create_workspace(window, &view, &directory);
    let received = capture_outgoing(window, &view);
    let chat = show(window, &view, pane, &Sample::new());
    window.simulate_input("half a thought");
    let names = |window: &mut VisualTestContext| -> Vec<String> {
        written(window, &view, pane)
            .into_iter()
            .map(|part| match part {
                MessagePart::Image(image) => image.name.unwrap(),
                MessagePart::Text(text) => text,
                other => format!("{other:?}"),
            })
            .collect()
    };

    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.connection_mut(1).unwrap().status = ConnectionStatus::Disconnected;
            this.attach_dropped_images(1, pane, vec![one], cx);
        });
    });
    assert_eq!(names(window), ["one.png", "half a thought"]);
    let scope = WindowScope::Tab(1, tab);
    window.update(|window, cx| {
        view.update(cx, |this, cx| this.open_in_new_window(scope, window, cx))
    });
    window.run_until_parked();
    let handle = window
        .read(|app| view.read(app).window_for(scope))
        .expect("a window of its own");
    let mut detached = VisualTestContext::from_window(handle, window);
    let detached = &mut detached;
    detached.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.connection_mut(1).unwrap().status = ConnectionStatus::Connected;
            cx.notify();
        });
    });
    draw(detached);
    detached.update(|window, cx| {
        let focus = chat.read(cx).focus_handle(cx);
        focus.focus(window, cx);
    });
    detached.simulate_input(", whole");
    let _ = asked(&received);
    detached.simulate_keystrokes("enter");
    assert_eq!(
        asked(&received),
        [],
        "the Server has no such Chat to take its image"
    );
    assert_eq!(names(detached), ["one.png", "half a thought, whole"]);

    // Both are under way as the window goes.
    detached.update(|window, cx| {
        let long = "a line\n".repeat(MAX_PASTED_TEXT_BYTES / 7 + 1);
        cx.write_to_clipboard(ClipboardItem::new_string(long));
        view.update(cx, |this, cx| {
            this.attach_dropped_images(1, pane, vec![two], cx);
        });
        window.dispatch_keystroke(keystroke(&format!("{SECONDARY}-v")), cx);
        view.update(cx, |this, cx| this.bring_back_and_close(window, cx));
    });
    assert!(
        wait_until(window, |window| {
            draw(window);
            let names = names(window);
            names.len() == 5
                && names[..3] == ["one.png", "two.png", "half a thought, whole"]
                && names[3].contains("pasted-text.txt")
        }),
        "{:?}",
        names(window)
    );
}

/// What is written is still there after the Pane was off screen and after another run.
#[test]
fn a_draft_is_kept_until_its_chat_closes() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    show(window, &view, pane, &Sample::new());
    window.simulate_input("half a thought");
    assert_eq!(written(window, &view, pane), text("half a thought"));

    // A view made anew, as the next run does, has it from what is kept.
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.chats.views.clear();
            this.sync_chats(window, cx);
        });
    });
    draw(window);
    let chat = window.read(|app| view.read(app).chat_view(1, pane).unwrap().clone());
    window.update(|window, cx| {
        let focus = chat.read(cx).focus_handle(cx);
        focus.focus(window, cx);
    });
    window.simulate_input(", whole");
    assert_eq!(written(window, &view, pane), text("half a thought, whole"));

    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::ClosePane { pane_id: pane });
        });
    });
    assert!(wait_until(window, |window| {
        written(window, &view, pane).is_empty()
    }));
}

/// A Pane that turns into a Chat is drawn as one, and as a terminal once it is one again.
#[test]
fn a_pane_is_drawn_as_what_it_has_become() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    show(window, &view, pane, &Sample::new());
    assert!(shows(window, "chat") && !shows(window, terminal_selector(pane)));

    // The Server never had a Chat there, so what it says next is a terminal.
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::RenameWorkspace {
                workspace_id: this.active_session().unwrap().workspaces()[0].id(),
                name: "again".into(),
            });
        });
    });
    assert!(wait_until(window, |window| {
        shows(window, terminal_selector(pane)) && !shows(window, "chat")
    }));
}
