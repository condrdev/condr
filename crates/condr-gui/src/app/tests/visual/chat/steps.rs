//! What an Agent does, as a Chat shows it (ADR 0115): while it is at it, once it is done, and
//! how one becomes the other.

use super::*;
use condr_core::chat::Entry;
use gpui_kit::{Pixels, ScrollDelta, ScrollEvent};

fn put(entry: &Entry) -> EntryChange {
    EntryChange::Put(Box::new(entry.clone()))
}

/// The last Turn of `sample` completed.
fn completed(sample: &mut Sample) -> ChatUpdate {
    let turn = sample.turns.last_mut().unwrap();
    turn.outcome = TurnOutcome::Completed;
    turn.ended_at = turn.started_at.map(|at| at + 20_000);
    (sample.state.turn, sample.state.working) = (None, false);
    ChatUpdate {
        state: Some(Box::new(sample.state.clone())),
        turns: sample.turns.clone(),
        ..more(Vec::new())
    }
}

/// Draws a frame a little later than the last.
fn frame(window: &mut VisualTestContext) {
    window.executor().advance_clock(Duration::from_millis(16));
    draw(window);
}

fn top(window: &mut VisualTestContext, selector: &'static str) -> Pixels {
    window.debug_bounds(selector).unwrap().top()
}

fn run(sample: &mut Sample, command: &str) -> Entry {
    let output = |tool: &mut condr_core::chat::ToolCall| tool.output = "one\ntwo".into();
    sample.tool(ToolCategory::Run, command, output).clone()
}

/// Nothing opens by itself: a step at work takes the row's line and two of its command.
#[test]
fn a_step_at_work_shows_its_command_and_not_its_output() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let mut sample = Sample::new();
    sample.turn(TurnOutcome::Running, 5);
    sample.user("Go on");
    run(&mut sample, "ls");
    sample.entries.last_mut().unwrap().status = EntryStatus::Running;
    let chat = show(window, &view, pane, &sample);
    let one = window.debug_bounds("chat-step-now").unwrap().size.height;
    assert!(!shows(window, "chat-output"));

    sample.entries.last_mut().unwrap().status = EntryStatus::Completed;
    let ended = put(sample.entries.last().unwrap());
    let long = run(&mut sample, &"grep -rn swagger .\n".repeat(60));
    deliver(window, &chat, more(vec![ended, put(&long)]));
    settle(window, &chat);
    let two = window.debug_bounds("chat-step-now").unwrap().size.height;
    assert!(two > one && two < one * 2., "{one:?} {two:?}");
    assert!(!shows(window, "chat-output"));

    let answer = sample.answer("It is there.").clone();
    deliver(window, &chat, more(vec![put(&answer)]));
    frame(window);
    assert!(shows(window, "chat-step-now"), "it goes with a move");
    settle(window, &chat);
    assert!(!shows(window, "chat-step-now"));
    assert!(shows(window, "chat-step"));
}

/// The answer comes up to its place over several frames as the steps before it fold away.
#[test]
fn an_ended_turns_steps_fold_away_in_a_moment() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let mut sample = Sample::new();
    sample.turn(TurnOutcome::Running, 5);
    sample.user("Go on");
    for ix in 0..6 {
        sample.tool(ToolCategory::Edit, &format!("src/{ix}.rs"), |_| {});
    }
    sample.answer("Done.");
    let chat = show(window, &view, pane, &sample);
    let mut tops = vec![top(window, "chat-answer")];
    deliver(window, &chat, completed(&mut sample));
    for _ in 0..30 {
        frame(window);
        tops.push(top(window, "chat-answer"));
    }
    assert!(!shows(window, "chat-step"));
    assert!(shows(window, "chat-fold"));
    let way = tops[0] - *tops.last().unwrap();
    assert!(way > px(50.), "{tops:?}");
    for (before, after) in tops.iter().zip(&tops[1..]) {
        let step = *before - *after;
        assert!(step >= px(-1.) && step < way * 0.6, "it jumps: {tops:?}");
    }

    // With no motion wanted it is there at once.
    window.update(|_, cx| cx.set_reduce_motion(true));
    click(window, "chat-fold");
    assert!(shows(window, "chat-step"));
    click(window, "chat-fold");
    assert!(!shows(window, "chat-step"));
}

/// Someone who scrolled up to read the steps goes on reading them.
#[test]
fn a_turn_that_ends_while_its_steps_are_read_stays_open() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let mut sample = Sample::new();
    sample.turn(TurnOutcome::Running, 5);
    sample.user("Go on");
    for ix in 0..60 {
        let path = format!("src/{ix}.rs");
        sample.tool(ToolCategory::Edit, &path, |_| {});
        if ix == 10 {
            sample.push(EntryContent::Unknown {
                kind: "canvas".into(),
            });
        }
    }
    sample.answer("Done.");
    let chat = show(window, &view, pane, &sample);
    let middle = window.debug_bounds("chat-conversation").unwrap().center();
    let mut turned = 0;
    while !shows(window, "chat-unknown") {
        window.simulate_event(ScrollEvent {
            position: middle,
            delta: ScrollDelta::Pixels(point(px(0.), px(60.))),
            ..Default::default()
        });
        turned += 1;
        assert!(turned < 60, "it is somewhere above");
    }
    assert!(turned > 0, "it is not in sight from the end");
    let before = top(window, "chat-unknown");
    deliver(window, &chat, completed(&mut sample));
    frame(window);
    settle(window, &chat);
    assert!(shows(window, "chat-step"));
    assert_eq!(top(window, "chat-unknown"), before);
}

/// A shared row opens on its steps and a step on its output, which stays in sight when it
/// was alone in the row and others join it.
#[test]
fn a_step_in_a_shared_row_opens_on_its_output() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let mut sample = Sample::new();
    sample.turn(TurnOutcome::Running, 5);
    run(&mut sample, "ls");
    let chat = show(window, &view, pane, &sample);
    click(window, "chat-step");
    settle(window, &chat);
    assert!(shows(window, "chat-output"));
    assert!(!shows(window, "chat-step-now"), "what it opened on says it");

    let next = run(&mut sample, "pwd");
    deliver(window, &chat, more(vec![put(&next)]));
    settle(window, &chat);
    assert!(shows(window, "chat-part"));
    assert!(shows(window, "chat-output"), "it was being read");

    let mut sample = Sample::new();
    sample.turn(TurnOutcome::Running, 5);
    run(&mut sample, "ls");
    run(&mut sample, "pwd");
    let chat = show(window, &view, pane, &sample);
    click(window, "chat-step");
    settle(window, &chat);
    assert!(shows(window, "chat-part"));
    assert!(!shows(window, "chat-output"));
    click(window, "chat-part");
    settle(window, &chat);
    assert!(shows(window, "chat-output"));
}

/// ADR 0115, "Fluency": a Turn of thousands of steps opens and closes with those in sight.
#[test]
fn a_fold_moves_only_the_rows_in_sight() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let mut sample = Sample::new();
    sample.turn(TurnOutcome::Completed, 5);
    sample.user("Go on");
    for ix in 0..5_000 {
        sample.tool(ToolCategory::Edit, &format!("src/{ix}.rs"), |_| {});
    }
    sample.answer("Done.");
    let chat = show(window, &view, pane, &sample);
    for open in [true, false] {
        chat.update(window, |chat, _| chat.rows_built.clear());
        click(window, "chat-fold");
        for _ in 0..30 {
            frame(window);
        }
        assert_eq!(shows(window, "chat-step"), open);
        let mut built = chat.update(window, |chat, _| std::mem::take(&mut chat.rows_built));
        built.sort_unstable();
        built.dedup();
        assert!(built.len() < 200, "{} rows", built.len());
    }
}
