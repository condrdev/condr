//! What an Agent does, as a Chat shows it (ADR 0115): while it is at it, once it is done, and
//! how one becomes the other.

use super::*;
use condr_core::chat::{ChatImage, Entry};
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

/// What the Agent did and said stays in sight, and where it was, once its Turn has ended: at
/// the end of the conversation and for someone who scrolled up to read.
#[test]
fn a_turn_that_ends_leaves_what_was_done_where_it_was() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let mut sample = Sample::new();
    sample.turn(TurnOutcome::Running, 5);
    sample.user("Go on");
    run(&mut sample, "ls");
    sample.answer("It is there.");
    let chat = show(window, &view, pane, &sample);
    let (step, answer) = (top(window, "chat-step"), top(window, "chat-answer"));
    assert!(!shows(window, "chat-turn-end"));
    deliver(window, &chat, completed(&mut sample));
    settle(window, &chat);
    assert_eq!(top(window, "chat-step"), step);
    assert_eq!(top(window, "chat-answer"), answer);
    assert!(shows(window, "chat-turn-end"));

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
    settle(window, &chat);
    assert_eq!(top(window, "chat-unknown"), before);
}

/// A subagent's call with `steps` of its own, and the answer after it.
fn delegated(steps: usize) -> Sample {
    let mut sample = Sample::new();
    sample.turn(TurnOutcome::Completed, 5);
    sample.user("Go on");
    let call = sample.tool(ToolCategory::Subagent, "explore", |_| {});
    let call = call.id.clone();
    for ix in 0..steps {
        let path = format!("src/{ix}.rs");
        sample.tool(ToolCategory::Edit, &path, |_| {}).parent = Some(call.clone());
    }
    sample.answer("Done.");
    sample
}

/// The answer goes to its place over several frames as what is above it closes.
#[test]
fn a_subagents_steps_open_and_close_in_a_moment() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let chat = show(window, &view, pane, &delegated(6));
    let closed = top(window, "chat-answer");
    click(window, "chat-step");
    settle(window, &chat);
    let mut tops = vec![top(window, "chat-answer")];
    chat.update(window, |chat, cx| chat.toggle_step("e2", false, cx));
    for _ in 0..30 {
        frame(window);
        tops.push(top(window, "chat-answer"));
    }
    let way = tops[0] - *tops.last().unwrap();
    assert!(way > px(50.), "{tops:?}");
    assert_eq!(*tops.last().unwrap(), closed);
    for (before, after) in tops.iter().zip(&tops[1..]) {
        let step = *before - *after;
        assert!(step >= px(-1.) && step < way * 0.6, "it jumps: {tops:?}");
    }

    // With no motion wanted it is there at once.
    window.update(|_, cx| cx.set_reduce_motion(true));
    chat.update(window, |chat, cx| chat.toggle_step("e2", true, cx));
    draw(window);
    assert_eq!(top(window, "chat-answer"), tops[0]);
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

/// A step opens in one frame with its line, which stays where it was, on its command and its
/// output; a long line of them scrolls sideways, though in a Request all of it is in sight.
#[test]
fn a_step_opens_in_one_frame_and_wraps_nothing() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let long = "echo ".repeat(200);
    let opened = |window: &mut VisualTestContext, command: &str| {
        let mut sample = Sample::new();
        sample.turn(TurnOutcome::Completed, 5);
        run(&mut sample, command);
        let chat = show(window, &view, pane, &sample);
        let line = window.debug_bounds("chat-step").unwrap();
        assert!(!shows(window, "chat-step-frame"));
        click(window, "chat-step");
        settle(window, &chat);
        assert_eq!(window.debug_bounds("chat-step").unwrap(), line);
        let frame = window.debug_bounds("chat-step-frame").unwrap();
        let text = window.debug_bounds("chat-output").unwrap();
        assert!(frame.contains(&line.origin) && frame.contains(&line.bottom_right()));
        assert!(frame.contains(&text.origin) && text.bottom() <= frame.bottom());
        assert!(shows(window, "chat-given"));
        text
    };
    let short = opened(window, "ls");
    let text = opened(window, &long);
    assert_eq!(text.size, short.size);

    let given = window.debug_bounds("chat-given").unwrap();
    assert!(given.right() > text.right());
    window.simulate_event(ScrollEvent {
        position: text.center(),
        delta: ScrollDelta::Pixels(point(px(-60.), px(0.))),
        ..Default::default()
    });
    draw(window);
    let moved = window.debug_bounds("chat-given").unwrap();
    assert_eq!(moved.left(), given.left() - px(60.));

    let asked = |window: &mut VisualTestContext, command: &str| {
        let mut sample = Sample::new();
        sample.turn(TurnOutcome::Running, 5);
        sample.request(permission(command, command, None));
        show(window, &view, pane, &sample);
        window.debug_bounds("chat-output").unwrap().size.height
    };
    assert!(asked(window, &long) > asked(window, "ls") * 2.);
}

/// ADR 0115, "Fluency": a subagent's thousands of steps open and close with those in sight.
#[test]
fn a_fold_moves_only_the_rows_in_sight() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let chat = show(window, &view, pane, &delegated(5_000));
    for open in [true, false] {
        chat.update(window, |chat, cx| {
            chat.rows_built.clear();
            chat.toggle_step("e2", open, cx);
        });
        for _ in 0..30 {
            frame(window);
        }
        let mut built = chat.update(window, |chat, _| std::mem::take(&mut chat.rows_built));
        built.sort_unstable();
        built.dedup();
        assert!(built.len() < 200, "{} rows", built.len());
    }
}

/// `count` files read, each an image of its own width that nothing is told of but its id.
fn looked_at(count: u32) -> Sample {
    let mut sample = Sample::new();
    sample.turn(TurnOutcome::Completed, 20);
    sample.user("Look at them");
    for ix in 0..count {
        let id = format!("shot-{ix}");
        sample.tool(ToolCategory::Read, &format!("/shots/{id}.png"), |tool| {
            tool.images = vec![ChatImage {
                id,
                mime: "image/png".into(),
                name: None,
                bytes: 100,
            }];
        });
    }
    sample.answer("They are fine.");
    sample
}

/// Has the images `ids` here, each 20 pixels wider than the one before.
fn arrive(window: &mut VisualTestContext, chat: &Entity<ChatView>, ids: std::ops::Range<u32>) {
    window.update(|_, cx| {
        chat.update(cx, |chat, cx| {
            for ix in ids {
                let mut file = std::io::Cursor::new(Vec::new());
                image::RgbaImage::new(100 + ix * 20, 80)
                    .write_to(&mut file, image::ImageFormat::Png)
                    .unwrap();
                chat.put_image(&format!("shot-{ix}"), file.into_inner(), cx);
            }
            cx.notify();
        });
    });
    settle(window, chat);
}

fn height(window: &mut VisualTestContext, selector: &'static str) -> Pixels {
    window.debug_bounds(selector).unwrap().size.height
}

/// The images are in sight while their row is closed, in one line until the rest is asked
/// for, and nothing moves as they arrive.
#[test]
fn images_stand_below_their_closed_row_in_one_line() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let chat = show(window, &view, pane, &looked_at(9));
    assert!(!shows(window, "chat-step-detail"));
    let (line, answer) = (height(window, "chat-images"), top(window, "chat-answer"));
    arrive(window, &chat, 0..9);
    assert_eq!(height(window, "chat-images"), line);
    assert_eq!(top(window, "chat-answer"), answer);
    assert!(shows(window, "chat-images-more") && !shows(window, "chat-images-less"));

    // The row opens on its steps, which do not show them again.
    click(window, "chat-step");
    settle(window, &chat);
    assert!(shows(window, "chat-step-detail"));
    assert_eq!(height(window, "chat-images"), line);

    click(window, "chat-images-more");
    settle(window, &chat);
    assert!(!shows(window, "chat-images-more"));
    assert!(height(window, "chat-images") >= line * 2.);
    click(window, "chat-images-less");
    settle(window, &chat);
    assert_eq!(height(window, "chat-images"), line);
    assert!(shows(window, "chat-images-more"));

    // A few have no more to show.
    let chat = show(window, &view, pane, &looked_at(1));
    arrive(window, &chat, 0..1);
    assert!(shows(window, "chat-thumb") && !shows(window, "chat-images-more"));
    // Its one step has nothing to open but the image.
    click(window, "chat-step");
    settle(window, &chat);
    assert!(!shows(window, "chat-step-detail"));
}

/// The keys and the buttons lead from an image to those beside it, those not in the line
/// included; one the Device does not have says so and is passed.
#[test]
fn a_large_image_leads_to_those_beside_it() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let chat = show(window, &view, pane, &looked_at(6));
    arrive(window, &chat, 0..5);
    let line = window.debug_bounds("chat-images").unwrap();
    let first = point(line.left() + px(20.), line.center().y);
    window.simulate_click(first, Modifiers::default());
    assert!(wait_until(window, |window| shows(
        window,
        "chat-image-picture"
    )));
    let scale = window.update(|window, _| window.scale_factor());
    let is = |window: &mut VisualTestContext, ix: u32| {
        let wide = px((100 + ix * 20) as f32 / scale);
        wait_until(window, |window| {
            draw(window);
            let picture = window.debug_bounds("chat-image-picture");
            picture.is_some_and(|picture| picture.size.width == wide)
        })
    };
    assert!(is(window, 0));
    window.simulate_keystrokes("left");
    assert!(is(window, 0), "it is the first");
    // Quicker than they come.
    window.simulate_keystrokes("right right right");
    assert!(is(window, 3));
    click(window, "chat-image-next");
    assert!(is(window, 4));
    window.simulate_keystrokes("right");
    assert!(wait_until(window, |window| {
        draw(window);
        !shows(window, "chat-image-picture") && shows(window, "chat-image-large")
    }));
    window.simulate_keystrokes("left");
    assert!(is(window, 4));
    window.simulate_keystrokes("escape");
    assert!(wait_until(window, |window| !shows(
        window,
        "chat-image-large"
    )));
}

/// What a subagent looked at is its own until its row is open.
#[test]
fn a_subagents_images_come_with_its_steps() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let pane = workspace_with_a_pane(window, &view);
    let mut sample = looked_at(2);
    let agent = sample.tool(ToolCategory::Subagent, "explore", |_| {});
    let agent = agent.id.clone();
    for entry in &mut sample.entries {
        let read = matches!(&entry.content, EntryContent::Tool(tool) if !tool.images.is_empty());
        if read {
            entry.parent = Some(agent.clone());
        }
    }
    let chat = show(window, &view, pane, &sample);
    arrive(window, &chat, 0..2);
    assert!(!shows(window, "chat-images"));
    click(window, "chat-step");
    settle(window, &chat);
    assert!(shows(window, "chat-images"));
}
