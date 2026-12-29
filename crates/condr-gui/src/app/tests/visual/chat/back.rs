//! A message written anew in its own place, and another Chat that begins with an answer.

use super::*;
use condr_core::chat::plain_text;
use condr_core::protocol::{ChatFork, ChatSend, kind};

/// Two Turns, of which the second changed a file.
fn conversation() -> Sample {
    let mut sample = Sample::new();
    sample.turn(TurnOutcome::Completed, 5);
    sample.user("Look at the parser");
    sample.answer("It is fine");
    sample.turn(TurnOutcome::Completed, 5);
    sample.user("Fix the lexer");
    sample.tool(ToolCategory::Edit, "lexer.rs", |tool| {
        let hunks = parse_unified_diff("@@ -1 +1 @@\n-a\n+b\n");
        tool.diffs = vec![ToolDiff {
            path: "lexer.rs".into(),
            old_path: None,
            status: GitChangeStatus::Modified,
            stat: diff_stat(&hunks),
            hunks,
        }];
    });
    sample.answer("Fixed");
    sample
}

fn sent(received: &Receiver<ClientMessage>) -> Vec<ChatSend> {
    let asked = asked(received).into_iter();
    let sent = asked.filter_map(|request| match request {
        ChatRequest::SendChatMessage(message) => Some(message),
        _ => None,
    });
    sent.collect()
}

fn refuse(window: &mut VisualTestContext, view: &Entity<Condr>, of: &ChatSend, failure: Failure) {
    let refused = Answer::SendChatMessage {
        id: 0,
        request: of.clone(),
        outcome: Err(failure),
    };
    answered(window, view, refused);
    draw(window);
}

/// What the composer holds, which is no draft while a message is edited.
fn in_composer(window: &mut VisualTestContext, chat: &Entity<ChatView>) -> String {
    draw(window);
    chat.read_with(window, |chat, app| chat.composer_text(app))
}

/// Puts the pointer on the last message, which has its actions then.
fn point_at_message(window: &mut VisualTestContext) {
    draw(window);
    let message = window.debug_bounds("chat-message").unwrap().center();
    window.simulate_mouse_move(message, None, Modifiers::default());
    draw(window);
}

fn messages(chat: &Entity<ChatView>, window: &mut VisualTestContext) -> usize {
    chat.read_with(window, |chat, _| chat.shown_messages())
}

/// ADR 0115, "Going back": the message is written anew in the composer, which has back what
/// was in it before, and nothing is let go of before it is sent.
#[test]
fn an_edit_puts_aside_what_was_written_and_gives_it_back() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let received = capture_outgoing(window, &view);
    let sample = conversation();
    let chat = show(window, &view, pane, &sample);

    window.simulate_input("later");
    point_at_message(window);
    assert!(shows(window, "chat-message-time"));
    // Copy ends the row, under the message's own right edge.
    let edit = window.debug_bounds("chat-edit").unwrap();
    let copy = window.debug_bounds("chat-copy-message").unwrap();
    assert!(edit.right() <= copy.left(), "{edit:?} before {copy:?}");
    window.simulate_click(copy.center(), Modifiers::default());
    let copied = window.read(|app| app.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied.as_deref(), Some("Fix the lexer"));
    click(window, "chat-edit");
    assert!(shows(window, "chat-editing"));
    assert_eq!(in_composer(window, &chat), "Fix the lexer");
    assert_eq!(written(window, &view, pane), text("later"), "still a draft");
    window.simulate_keystrokes("escape");
    assert!(!shows(window, "chat-editing"));
    assert_eq!(in_composer(window, &chat), "later");
    assert!(asked(&received).is_empty(), "as if nothing had been edited");

    point_at_message(window);
    click(window, "chat-edit");
    window.simulate_input(" and the parser");
    window.simulate_keystrokes("enter");
    let message = sent(&received).pop().unwrap();
    assert_eq!(message.parts, text("Fix the lexer and the parser"));
    assert_eq!(message.replaces.as_ref(), Some(&sample.entries[2].id));
    assert!(!message.end_others && !message.steer);
    assert_eq!(in_composer(window, &chat), "later");
    assert_eq!(messages(&chat, window), 2, "it has taken the other's place");

    // The Agent did not go back.
    let failure = Failure::new("busy", "Not now");
    refuse(window, &view, &message, failure);
    assert!(shows(window, "chat-editing"));
    assert_eq!(in_composer(window, &chat), "Fix the lexer and the parser");
    assert_eq!(written(window, &view, pane), text("later"));
    window.simulate_keystrokes("enter");
    let message = sent(&received).pop().unwrap();
    assert_eq!(message.replaces.as_ref(), Some(&sample.entries[2].id));

    // Someone else was there first, so it has no place to go back to.
    let failure = Failure::new(kind::MESSAGE_NOT_FOUND, "It is gone");
    refuse(window, &view, &message, failure);
    assert!(!shows(window, "chat-editing"));
    assert_eq!(
        in_composer(window, &chat),
        "Fix the lexer and the parser\nlater"
    );
}

/// What comes back while a message is edited joins what was put aside, not that.
#[test]
fn what_is_refused_during_another_edit_waits_for_its_end() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let received = capture_outgoing(window, &view);
    let mut sample = conversation();
    let later = (sample.turns.split_off(1), sample.entries.split_off(2));
    show(window, &view, pane, &sample);
    draw(window);
    let first = window.debug_bounds("chat-message").unwrap().center();
    sample.turns.extend(later.0);
    sample.entries.extend(later.1);
    let chat = show(window, &view, pane, &sample);
    for failure in ["busy", kind::OTHER_PROCESSES] {
        window.simulate_input("later");
        point_at_message(window);
        click(window, "chat-edit");
        window.simulate_input(" now");
        window.simulate_keystrokes("enter");
        let message = sent(&received).pop().unwrap();
        window.simulate_mouse_move(first, None, Modifiers::default());
        draw(window);
        click(window, "chat-edit");
        window.simulate_input(" too");
        let written_anew = in_composer(window, &chat);
        assert_eq!(written_anew, "Look at the parser too");
        refuse(window, &view, &message, Failure::new(failure, "Not now"));
        assert!(!window.update(|window, cx| window.has_active_dialog(cx)));
        assert_eq!(in_composer(window, &chat), written_anew);
        let kept = plain_text(&written(window, &view, pane));
        assert_eq!(kept, "Fix the lexer now\nlater");
        window.simulate_keystrokes("escape");
        assert_eq!(in_composer(window, &chat), "Fix the lexer now\nlater");
        window.simulate_keystrokes("secondary-a backspace");
    }
}

/// `Esc` twice where nothing is written edits the last message, after it stopped the Turn
/// under way; a Turn under way goes on while a message is edited with the pointer.
#[test]
fn escape_twice_edits_the_last_message() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let received = capture_outgoing(window, &view);
    let mut sample = conversation();
    let chat = show(window, &view, pane, &sample);
    window.simulate_keystrokes("escape");
    assert!(!shows(window, "chat-editing"));
    window.simulate_keystrokes("escape");
    assert_eq!(in_composer(window, &chat), "Fix the lexer");
    window.simulate_keystrokes("escape");

    // With something written it is only the key it was.
    window.simulate_input("later");
    window.simulate_keystrokes("escape escape");
    assert!(!shows(window, "chat-editing"));
    assert_eq!(in_composer(window, &chat), "later");

    sample.turn(TurnOutcome::Running, 5);
    sample.user("And the docs");
    let chat = show(window, &view, pane, &sample);
    asked(&received);
    window.simulate_keystrokes("escape escape");
    assert!(matches!(
        asked(&received)[..],
        [ChatRequest::InterruptChat(_)]
    ));
    assert_eq!(in_composer(window, &chat), "And the docs");
    assert!(!shows(window, "chat-interrupt"), "the button sends it");
    window.simulate_keystrokes("escape");
    assert!(shows(window, "chat-interrupt"));
}

/// What the Agent left running ends with an edit only once the person said so.
#[test]
fn an_edit_that_ends_processes_asks_first() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let received = capture_outgoing(window, &view);
    let chat = show(window, &view, pane, &conversation());
    window.simulate_keystrokes("escape escape enter");
    let message = sent(&received).pop().unwrap();
    let mut failure = Failure::new(kind::OTHER_PROCESSES, "pnpm dev is running");
    let processes = ("processes".to_owned(), "pnpm dev".to_owned());
    failure.details.extend([processes]);
    refuse(window, &view, &message, failure.clone());
    assert!(window.update(|window, cx| window.has_active_dialog(cx)));
    assert_eq!(in_composer(window, &chat), "Fix the lexer");
    // The question has the keyboard, not the message under it.
    window.simulate_keystrokes("escape");
    draw(window);
    assert!(!window.update(|window, cx| window.has_active_dialog(cx)));
    assert!(shows(window, "chat-editing"));
    assert!(sent(&received).is_empty());

    window.simulate_keystrokes("enter");
    let message = sent(&received).pop().unwrap();
    assert!(!message.end_others);
    refuse(window, &view, &message, failure);
    // Cancel has the focus.
    press_key(window, "tab");
    press_key(window, "enter");
    draw(window);
    let message = sent(&received).pop().unwrap();
    assert!(message.end_others);
    assert_eq!(message.parts, text("Fix the lexer"));
    assert!(message.replaces.is_some());
    assert!(!shows(window, "chat-editing"));
}

/// An edit someone else sent, or this one once the Server has it, is shown in its place while
/// the Agent goes back; one that something keeps waits like any other, and is edited again
/// when it is taken back.
#[test]
fn an_edit_under_way_stands_in_its_place() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let received = capture_outgoing(window, &view);
    let mut sample = conversation();
    let id = MessageId::from_u128(9);
    sample.queue.messages = vec![QueuedMessage {
        id,
        sender: Sender::user(Origin::Phone),
        parts: text("Fix them both"),
        cut: false,
        queued_at: 0,
        command: false,
        replaces: Some(sample.entries[0].id.clone()),
    }];
    let chat = show(window, &view, pane, &sample);
    assert_eq!(messages(&chat, window), 1);
    assert!(!shows(window, "chat-queued") && !shows(window, "chat-answer"));

    sample.queue.paused = Some(PauseReason::Interrupted);
    let chat = show(window, &view, pane, &sample);
    assert_eq!(messages(&chat, window), 2);
    assert!(shows(window, "chat-queued") && !shows(window, "chat-send-now"));
    asked(&received);
    click(window, "chat-take-back");
    let request = ChatMessageRef { pane, id };
    let parts = text("Fix them both");
    let outcome = Ok(ChatDraft { parts });
    let taken_back = Answer::TakeBackChatMessage {
        id: 0,
        request,
        outcome,
    };
    answered(window, &view, taken_back);
    assert!(shows(window, "chat-editing"));
    assert_eq!(in_composer(window, &chat), "Fix them both");
    asked(&received);
    window.simulate_keystrokes("enter");
    let message = sent(&received).pop().unwrap();
    assert_eq!(message.replaces.as_ref(), Some(&sample.entries[0].id));
}

/// An answer that ends a Turn is where another Chat can begin, and only where its Agent can
/// do that; the same goes for editing.
#[test]
fn a_fork_names_the_turn_of_its_answer() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let received = capture_outgoing(window, &view);
    let mut sample = conversation();
    show(window, &view, pane, &sample);
    asked(&received);
    click(window, "chat-fork");
    let last = sample.turns[1].id.clone();
    assert!(matches!(
        &asked(&received)[..],
        [ChatRequest::ForkChat(ChatFork { turn: Some(turn), .. })] if *turn == last
    ));

    sample.offer.abilities.fork = false;
    sample.offer.abilities.edit = false;
    show(window, &view, pane, &sample);
    point_at_message(window);
    assert!(!shows(window, "chat-fork") && !shows(window, "chat-edit"));
    window.simulate_keystrokes("escape escape");
    assert!(!shows(window, "chat-editing"));
}

/// Claude Code cannot go back past a compaction, which the button says instead of doing.
#[test]
fn a_message_before_a_compaction_is_not_edited() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let mut sample = Sample::new();
    sample.turn(TurnOutcome::Completed, 5);
    sample.user("Look at the parser");
    sample.answer("It is fine");
    sample.push(EntryContent::Marker(Marker {
        kind: MarkerKind::Compacted,
        text: String::new(),
        by: None,
    }));
    show(window, &view, pane, &sample);
    point_at_message(window);
    assert!(shows(window, "chat-edit") && shows(window, "chat-fork"));
    click(window, "chat-edit");
    assert!(!shows(window, "chat-editing"));
    window.simulate_keystrokes("escape escape");
    assert!(!shows(window, "chat-editing"));
}
