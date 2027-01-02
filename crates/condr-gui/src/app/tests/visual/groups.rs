//! A Team's group chat (ADR 0120), fed with what a watch brings: what it shows, whom a
//! message goes to, and what a click asks the Server for.

use super::new_chat::{calls, chat_gui, click, draw, presented, press};
use super::rendering::sidebar_renders;
use super::*;
use crate::app::FocusChat;
use crate::app::chat::group::GroupView;
use crate::app::chat::group::sample::GroupSample;
use crate::app::chat::sample::{Sample, permission};
use crate::app::worker::Worker;
use condr_client::chat::Received;
use condr_core::chat::{
    ChatPhase, ChatProblem, ChatProblemKind, Origin, Sender, ToolCategory, TurnOutcome, plain_text,
};
use condr_core::group::{GroupEntryContent, GroupPause, GroupUpdate};
use condr_core::protocol::{
    Call, Caller, ChatAnswer, ChatRequest, GroupMemberAdd, GroupRequest, GroupSend, GroupTarget,
    Request,
};
use gpui_kit::{ExternalPaths, FileDropEvent, Focusable as _};
use std::sync::mpsc::Receiver;

const CREW: [(&str, AgentKind); 3] = [
    ("lead", AgentKind::Claude),
    ("dev", AgentKind::Codex),
    ("test", AgentKind::Codex),
];

fn crew() -> GroupSample {
    GroupSample::new("crew", empty_root(), &CREW)
}

/// `pane` as the group chat `sample`, with the keyboard.
fn show(
    window: &mut VisualTestContext,
    view: &Entity<Condr>,
    pane: PaneId,
    sample: &GroupSample,
) -> Entity<GroupView> {
    let group = window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.connection_mut(1).unwrap().groups.supported = true;
            this.put_group(1, pane, sample, window, cx)
        })
    });
    settle(window);
    window.update(|window, cx| group.focus_handle(cx).focus(window, cx));
    settle(window);
    group
}

/// What the watch brings next.
fn deliver(window: &mut VisualTestContext, group: &Entity<GroupView>, update: GroupUpdate) {
    group.update(window, |group, cx| {
        assert!(matches!(
            group.received(Ok(update), cx),
            Received::Applied(())
        ));
    });
    settle(window);
}

fn settle(window: &mut VisualTestContext) {
    for _ in 0..4 {
        window.run_until_parked();
        draw(window);
    }
}

/// Gives the Member `name` of `sample` its Chat, which the group chat needs.
fn give(
    window: &mut VisualTestContext,
    view: &Entity<Condr>,
    sample: &mut GroupSample,
    name: &str,
    chat: &Sample,
) -> PaneId {
    let member = sample.member(name).pane;
    window.update(|_, cx| {
        let chat_view = view.read(cx).chat_view(1, member);
        let chat_view = chat_view.expect("the group chat needs it").clone();
        chat_view.update(cx, |it, cx| {
            let (received, _) = it.received(Ok(chat.update()), cx);
            assert!(matches!(received, Received::Applied(_)));
        });
    });
    settle(window);
    member
}

fn shows(window: &mut VisualTestContext, selector: &'static str) -> bool {
    draw(window);
    window.debug_bounds(selector).is_some()
}

fn open_member(window: &mut VisualTestContext, group: &Entity<GroupView>) -> Option<PaneId> {
    group.read_with(window, |group, _| group.open_for_test())
}

fn asked(sent: &Receiver<ClientMessage>) -> Vec<GroupRequest> {
    let calls = calls(sent).into_iter();
    calls
        .filter_map(|call| match call.request {
            Request::Group(request) => Some(request),
            _ => None,
        })
        .collect()
}

/// The one message sent since the last look.
fn said(sent: &Receiver<ClientMessage>) -> GroupSend {
    let mut asked = asked(sent);
    match asked.pop() {
        Some(GroupRequest::SendGroupMessage(message)) if asked.is_empty() => message,
        other => panic!("one message, not {asked:?} and {other:?}"),
    }
}

fn text(message: &GroupSend) -> String {
    plain_text(&message.parts)
}

fn target(group: PaneId) -> GroupTarget {
    GroupTarget::of(group, Caller::app(Origin::Desktop))
}

/// ADR 0120: a group chat nobody wrote in shows its Members; each thing said, done and gone
/// wrong in it has its row, and a Member that failed is tried again in its own Chat.
#[test]
fn a_group_chat_shows_what_is_said_and_what_its_members_do() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, sent) = chat_gui(&mut cx);
    let (_, pane) = presented(window, &view);
    let mut sample = crew();
    show(window, &view, pane, &sample);
    assert!(shows(window, "group-empty"));

    sample.says("you", "Fix the login", &["lead"]);
    sample.says("lead", "@dev keep `return_to`", &["dev"]);
    sample.push(GroupEntryContent::Silent {
        member: "test".into(),
    });
    sample.push(GroupEntryContent::Failed {
        member: "dev".into(),
        detail: "529 Overloaded".into(),
    });
    sample.member("dev").state = AgentState::Error;
    sample.says("lead", "@test wait", &["test"]).undelivered = vec!["test".into()];
    sample.pause(GroupPause::Stopped);
    sample.queues("And the docs", "dev");
    show(window, &view, pane, &sample);
    for selector in [
        "group-mine",
        "group-said",
        "group-line",
        "group-failed",
        "group-undelivered",
        "group-paused",
        "group-queued",
        "group-members",
    ] {
        assert!(shows(window, selector), "{selector} is drawn");
    }
    assert!(!shows(window, "group-empty"));

    asked(&sent);
    click(window, "group-continue");
    assert_eq!(asked(&sent), [GroupRequest::ContinueGroup(target(pane))]);
    click(window, "group-take-back");
    assert!(matches!(
        &asked(&sent)[..],
        [GroupRequest::TakeBackGroupMessage(message)] if message.target == target(pane)
    ));
    let dev = sample.member("dev").pane;
    click(window, "group-retry");
    let again = calls(&sent)
        .into_iter()
        .find_map(|call| match call.request {
            Request::Chat(ChatRequest::ContinueChat(target)) => Some(target.pane),
            _ => None,
        });
    assert_eq!(again, Some(dev));
}

/// Whom the person asked stands at the end of the conversation until its answer does, in the
/// same place; who works for others shares one line, which opens.
#[test]
fn whom_the_person_waits_for_stands_where_its_answer_will() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, _sent) = chat_gui(&mut cx);
    let (_, pane) = presented(window, &view);
    let mut sample = crew();
    sample.works("dev", ToolCategory::Edit, "auth/session.rs", 130);
    let group = show(window, &view, pane, &sample);
    assert!(shows(window, "group-empty"), "nothing was said in it");

    sample.says("you", "@test is it right?", &["test"]);
    sample.works("test", ToolCategory::Read, "pom.xml", 12);
    sample.member("test").awaited = true;
    deliver(window, &group, sample.update());
    assert!(shows(window, "group-awaited"));
    assert!(shows(window, "group-others"));
    assert!(!shows(window, "group-others-each"));
    assert!(!shows(window, "group-at-work-dev"));
    let waited = window.debug_bounds("group-at-work-test").unwrap();

    click(window, "group-others");
    settle(window);
    assert!(shows(window, "group-at-work-dev"));
    click(window, "group-at-work-dev");
    settle(window);
    let dev = sample.member("dev").pane;
    assert_eq!(open_member(window, &group), Some(dev));
    press(window, "escape");

    sample.says("test", "It is.", &[]);
    let test = sample.member("test");
    (test.awaited, test.state) = (false, AgentState::Idle);
    deliver(window, &group, sample.update());
    assert!(!shows(window, "group-awaited"));
    let answered = window.debug_bounds("group-said").unwrap();
    assert_eq!(answered.origin, waited.origin);
}

/// Without a name the Leader has it, a reply goes to who is replied to, and `@` names whom
/// it goes to; what is sent is what was written, and Settings say whether it goes at once.
#[test]
fn a_message_goes_to_whom_it_names() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, sent) = chat_gui(&mut cx);
    let (_, pane) = presented(window, &view);
    let mut sample = crew();
    sample.says("you", "Fix the login", &["lead"]);
    sample.says("dev", "Done", &[]);
    let group = show(window, &view, pane, &sample);
    asked(&sent);
    let goes = |window: &mut VisualTestContext| {
        group.read_with(window, |group, cx| group.goes_for_test(cx))
    };

    window.simulate_input("And the docs");
    assert_eq!(goes(window), ["lead"]);
    press(window, "enter");
    let message = said(&sent);
    assert_eq!(text(&message), "And the docs");
    assert_eq!((message.target, message.reply_to), (target(pane), None));
    assert!(message.to.is_empty(), "the Server reads the names");
    assert!(message.steer, "as in a Chat by default");

    // Completing `@d` names dev and sends nothing yet.
    window.simulate_input("@d");
    settle(window);
    press(window, "enter");
    assert_eq!(asked(&sent), []);
    assert_eq!(goes(window), ["dev"]);
    window.simulate_input("look again");
    press(window, "enter");
    assert_eq!(text(&said(&sent)), "@dev look again");

    // A reply goes to its author until it names another or is let go.
    window.update(|window, cx| group.update(cx, |group, cx| group.reply_to(2, window, cx)));
    assert!(shows(window, "group-replying"));
    assert_eq!(goes(window), ["dev"]);
    window.simulate_input("Thanks");
    press(window, "enter");
    assert_eq!(said(&sent).reply_to, Some(2));
    assert!(!shows(window, "group-replying"));
    window.update(|window, cx| group.update(cx, |group, cx| group.reply_to(2, window, cx)));
    press(window, "escape");
    assert!(!shows(window, "group-replying"));
    assert_eq!(goes(window), ["lead"]);

    // The choice beside the composer writes the name, one in place of another.
    window.simulate_input("check it");
    click(window, "group-goes");
    press(window, "down down down enter");
    assert_eq!(goes(window), ["test"]);
    click(window, "group-goes");
    press(window, "down down enter");
    let draft = window.read(|app| {
        let drafts = &view.read(app).connection(1).unwrap().chats.drafts;
        plain_text(&drafts[&pane])
    });
    assert_eq!(draft, "@dev check it");
    press(window, "enter");
    assert_eq!(text(&said(&sent)), "@dev check it");

    // The watch brings only the last messages after a reconnect, and the reply stays.
    window.update(|window, cx| group.update(cx, |group, cx| group.reply_to(2, window, cx)));
    let mut later = sample.clone();
    later.says("lead", "All done", &[]);
    later.entries.drain(..2);
    later.earlier = true;
    deliver(window, &group, later.update());
    assert!(shows(window, "group-replying"));
    assert_eq!(goes(window), ["dev"]);
}

/// A Member opens beside the group chat in its own Chat, by its row, by its name in the
/// sidebar or the CLI's `focus`, and Escape or its row closes it again.
#[test]
fn a_member_opens_in_its_group_chat() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, sent) = chat_gui(&mut cx);
    let (_, pane) = presented(window, &view);
    let mut sample = crew();
    sample.says("you", "Fix the login", &["lead"]);
    let group = show(window, &view, pane, &sample);
    let dev = sample.member("dev").pane;
    asked(&sent);

    click(window, "group-member-dev");
    settle(window);
    assert_eq!(open_member(window, &group), Some(dev));
    let mut chat = Sample::new();
    chat.turn(TurnOutcome::Completed, 5);
    chat.user("keep `return_to`");
    give(window, &view, &mut sample, "dev", &chat);
    assert!(shows(window, "group-panel"));
    assert!(
        shows(window, "group-conversation"),
        "there is room for both"
    );
    assert!(shows(window, "group-composer"));
    press(window, "escape");
    assert!(!shows(window, "group-panel"));

    let lead = sample.member("lead").pane;
    window.update(|window, cx| view.update(cx, |this, cx| this.select_pane(1, lead, window, cx)));
    settle(window);
    assert_eq!(open_member(window, &group), Some(lead));
    assert_eq!(presented(window, &view).1, pane, "in the group's Pane");

    // Another Member takes its place, and removing that one closes it.
    window.update(|window, cx| view.update(cx, |this, cx| this.select_pane(1, dev, window, cx)));
    settle(window);
    assert_eq!(open_member(window, &group), Some(dev));
    let mut left = sample.clone();
    left.state.members.retain(|member| member.name != "dev");
    deliver(window, &group, left.update());
    assert_eq!(open_member(window, &group), None);
    assert!(!shows(window, "group-panel"));
    assert!(window.update(|window, cx| group.focus_handle(cx).is_focused(window)));

    click(window, "group-add-member");
    press(window, "down down enter");
    assert_eq!(
        asked(&sent),
        [GroupRequest::AddGroupMember(GroupMemberAdd {
            target: target(pane),
            role: "dev".into(),
        })]
    );
}

/// From a Member's Chat Focus Chat leads to where one writes to the group, which shows its key.
#[test]
fn the_group_chat_shows_the_key_that_leads_to_it() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, _sent) = chat_gui(&mut cx);
    let (_, pane) = presented(window, &view);
    let mut sample = crew();
    let group = show(window, &view, pane, &sample);
    assert!(!shows(window, "chat-focus-key"));

    click(window, "group-member-dev");
    settle(window);
    give(window, &view, &mut sample, "dev", &Sample::new());
    click(window, "chat-composer");
    let writes = |window: &mut VisualTestContext| {
        window.update(|window, cx| group.focus_handle(cx).is_focused(window))
    };
    assert!(!writes(window));
    assert!(shows(window, "chat-focus-key"));
    let key = window.debug_bounds("chat-focus-key").unwrap();
    let composer = window.debug_bounds("group-composer").unwrap();
    assert!(composer.contains(&key.center()), "{key:?} in {composer:?}");
    window.dispatch_action(FocusChat);
    settle(window);
    assert!(writes(window));
    assert!(!shows(window, "chat-focus-key"));
}

/// What is done in a Member's own Chat is for that Chat: a file dropped on it, its first
/// message, which says nothing of the Agent a new Chat is to have, and the keyboard once there
/// is no room beside it.
#[test]
fn a_members_chat_has_what_is_its_own() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, sent) = chat_gui(&mut cx);
    let (_, pane) = presented(window, &view);
    let mut sample = crew();
    sample.says("you", "Fix the login", &["lead"]);
    let group = show(window, &view, pane, &sample);
    click(window, "group-member-dev");
    settle(window);
    let dev = give(window, &view, &mut sample, "dev", &Sample::new());
    let written = |window: &mut VisualTestContext, pane: PaneId| {
        window.run_until_parked();
        window.read(|app| {
            let drafts = &view.read(app).connection(1).unwrap().chats.drafts;
            drafts.get(&pane).map(|parts| plain_text(parts))
        })
    };
    let drop_on = |window: &mut VisualTestContext, selector: &'static str, file: &str| {
        draw(window);
        let position = window.debug_bounds(selector).unwrap().center();
        let paths = ExternalPaths(vec![empty_root().join(file)].into());
        window.simulate_mouse_move(position, None, Modifiers::default());
        window.simulate_event(FileDropEvent::Entered { position, paths });
        window.simulate_event(FileDropEvent::Pending { position });
        draw(window);
        window.simulate_event(FileDropEvent::Submit { position });
        settle(window);
    };
    drop_on(window, "group-panel", "for-dev.txt");
    drop_on(window, "group-conversation", "for-all.txt");
    assert!(written(window, dev).unwrap().contains("for-dev.txt"));
    assert!(written(window, pane).unwrap().contains("for-all.txt"));
    assert_eq!(presented(window, &view).1, pane);

    // The keyboard is in the group's composer, which the Member's Chat then covers.
    let is_in_chat = |window: &mut VisualTestContext| {
        window.update(|window, cx| {
            let chat = view.read(cx).chat_view(1, dev).unwrap();
            chat.focus_handle(cx).contains_focused(window, cx)
        })
    };
    window.update(|window, cx| group.focus_handle(cx).focus(window, cx));
    assert!(!is_in_chat(window));
    window.simulate_resize(size(px(700.), px(800.)));
    settle(window);
    assert!(!shows(window, "group-conversation"));
    assert!(is_in_chat(window));

    let before = window.read(|app| view.read(app).remembered.chat_agent);
    calls(&sent);
    window.simulate_input("go on");
    press(window, "enter");
    let sends = |call: Call| matches!(call.request, Request::Chat(ChatRequest::SendChatMessage(send)) if send.pane == dev);
    assert!(calls(&sent).into_iter().any(sends));
    assert_eq!(
        window.read(|app| view.read(app).remembered.chat_agent),
        before
    );

    // The way to the Pane that has the conversation leads out of the group.
    let mut held = Sample::new();
    held.user("go on");
    held.state.phase = ChatPhase::Problem(ChatProblem {
        pane: Some(pane),
        ..ChatProblem::new(ChatProblemKind::HeldElsewhere, "")
    });
    give(window, &view, &mut sample, "dev", &held);
    click(window, "chat-go-to-pane");
}

/// What Members ask is answered in the group chat, one at a time and each for its Member;
/// the keyboard goes back to the composer with the last.
#[test]
fn what_members_ask_is_answered_in_the_group_chat() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, sent) = chat_gui(&mut cx);
    let (_, pane) = presented(window, &view);
    let mut sample = crew();
    sample.says("you", "Fix the login", &["lead"]);
    sample.member("dev").state = AgentState::Blocked;
    sample.member("test").state = AgentState::Blocked;
    let group = show(window, &view, pane, &sample);
    let asks = |what: &str| {
        let mut chat = Sample::new();
        chat.turn(TurnOutcome::Running, 5);
        chat.request(permission(what, what, None));
        chat
    };
    let dev = give(window, &view, &mut sample, "dev", &asks("sqlx migrate run"));
    let test = give(window, &view, &mut sample, "test", &asks("cargo test"));
    assert!(shows(window, "group-asked"));
    assert!(shows(window, "group-asked-next"));
    assert!(
        shows(window, "group-composer"),
        "the person can still write"
    );

    let answered = |window: &mut VisualTestContext| {
        calls(&sent);
        click(window, "chat-option-e1-allow");
        let calls = calls(&sent).into_iter();
        let answers = calls.filter_map(|call| match call.request {
            Request::Chat(ChatRequest::AnswerChatRequest(ChatAnswer { pane, answer, .. })) => {
                Some((pane, answer))
            }
            _ => None,
        });
        answers.collect::<Vec<_>>()
    };
    click(window, "group-asked-next");
    let first = answered(window);
    assert_eq!(first.len(), 1);
    assert!([dev, test].contains(&first[0].0), "{first:?}");
    let other = if first[0].0 == dev { "test" } else { "dev" };
    // The Server says it is at work again.
    let name = if other == "dev" { "test" } else { "dev" };
    sample.works(name, ToolCategory::Run, "cargo test", 1);
    deliver(window, &group, sample.update());
    assert!(shows(window, "group-asked"));
    assert!(!shows(window, "group-asked-next"), "one is left");
    let second = answered(window);
    assert_eq!(second[0].0, sample.member(other).pane);
    sample.works(other, ToolCategory::Run, "cargo test", 1);
    deliver(window, &group, sample.update());
    assert!(!shows(window, "group-asked"));

    // What comes while one is on show does not take its place, a question of trust neither.
    sample.member("test").state = AgentState::Blocked;
    deliver(window, &group, sample.update());
    give(window, &view, &mut sample, "test", &asks("cargo test"));
    sample.member("dev").state = AgentState::Blocked;
    deliver(window, &group, sample.update());
    let mut trust = Sample::new();
    trust.state.phase = ChatPhase::Problem(ChatProblem::new(ChatProblemKind::FolderNotTrusted, ""));
    give(window, &view, &mut sample, "dev", &trust);
    assert!(shows(window, "chat-option-e1-allow"));
    click(window, "group-asked-next");
    assert!(shows(window, "group-trust"));
    sample.works("test", ToolCategory::Run, "cargo test", 1);

    // What the open one asks is in its own Chat.
    deliver(window, &group, sample.update());
    give(window, &view, &mut sample, "dev", &asks("rm -r build"));
    assert!(shows(window, "group-asked"));
    click(window, "group-member-dev");
    settle(window);
    assert!(!shows(window, "group-asked"));
    assert!(shows(window, "chat-option-e1-allow"));
}

/// A new message costs its own row, whatever is there already, and draws nothing outside
/// the group chat.
#[test]
fn a_new_message_builds_only_its_row() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, _sent) = chat_gui(&mut cx);
    let (_, pane) = presented(window, &view);
    let mut sample = crew();
    for ix in 0..2_000 {
        sample.says("lead", &format!("Message {ix} says what was found."), &[]);
    }
    let group = show(window, &view, pane, &sample);
    settle_sidebars(window, &view);
    let built = |window: &mut VisualTestContext| {
        group.update(window, |group, _| {
            let mut rows = std::mem::take(&mut group.rows_built);
            rows.sort_unstable();
            rows.dedup();
            rows
        })
    };
    let rows = built(window);
    assert!(!rows.is_empty() && rows.len() < 80, "{} rows", rows.len());
    assert!(*rows.last().unwrap() > 1_900, "it stands at the end");

    let sidebar = sidebar_renders(window, &view);
    let texts = |window: &mut VisualTestContext| {
        group.read_with(window, |group, _| group.texts_built_for_test())
    };
    let before = texts(window);
    sample.says("dev", "One more.", &[]);
    let update = GroupUpdate {
        replace: false,
        earlier: false,
        entries: vec![sample.entries.last().unwrap().clone()],
        state: None,
    };
    deliver(window, &group, update);
    assert_eq!(texts(window) - before, 1);
    assert_eq!(sidebar_renders(window, &view), sidebar);
}

/// The record goes with the group chat, so closing one asks, unless nothing was said in it.
#[test]
fn closing_a_group_chat_asks_once_something_was_said() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, sent) = chat_gui(&mut cx);
    let (_, pane) = presented(window, &view);
    // The only Pane of a Workspace takes the Workspace with it, which asks for itself.
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            let connection = this.connection_mut(1).unwrap();
            let mut session = connection.session().unwrap().clone();
            let split = session.split_pane(pane, SplitDirection::Horizontal, 0.5);
            assert!(split.is_some());
            let (snapshot, zoomed_panes) = (session.snapshot(), Vec::new());
            connection
                .put_event(SessionEvent::LayoutChanged {
                    snapshot,
                    zoomed_panes,
                })
                .unwrap();
            cx.notify();
        })
    });
    let close = |window: &mut VisualTestContext| {
        calls(&sent);
        window.update(|window, cx| {
            view.update(cx, |this, cx| this.close_pane_on(1, pane, window, cx));
        });
        window.run_until_parked();
        let asks = window.update(|window, cx| window.has_active_dialog(cx));
        (asks, calls(&sent).len())
    };
    let agent = |window: &mut VisualTestContext, state, detail: Option<&str>| {
        window.update(|_, cx| {
            view.update(cx, |this, _| {
                let agent = AgentSnapshot {
                    session_id: None,
                    kind: AgentKind::Claude,
                    state,
                    detail: detail.map(str::to_owned),
                };
                let (pane_id, agent) = (pane, Some(agent));
                let connection = this.connection_mut(1).unwrap();
                connection
                    .put_event(SessionEvent::AgentChanged { pane_id, agent })
                    .unwrap();
            })
        })
    };
    let worker = |window: &mut VisualTestContext| {
        window.read(|app| {
            let model = &view.read(app).connection(1).unwrap().model;
            let agent = &model.agents()[&pane];
            (
                Worker::in_pane(model, pane, agent.kind).detail(agent),
                model.members_at_work(pane),
            )
        })
    };
    let mut sample = crew();
    show(window, &view, pane, &sample);
    assert_eq!(close(window), (false, 1));
    // Someone wrote to a Member in its own Chat.
    agent(window, AgentState::Working, Some("dev, test, lead"));
    assert_eq!(close(window), (true, 0));
    let (says, names) = worker(window);
    assert_eq!(says.as_deref(), Some("dev, test and others (3)"));
    assert_eq!(names, ["dev", "test", "lead"]);
    window.update(|window, cx| window.close_all_dialogs(cx));
    agent(window, AgentState::Idle, None);

    sample.says("you", "Fix the login", &["lead"]);
    sample.push(GroupEntryContent::Stopped {
        member: None,
        by: Some(Sender::user(Origin::Desktop)),
    });
    show(window, &view, pane, &sample);
    assert_eq!(close(window), (true, 0));
    confirm_alert_dialog(window);
    assert_eq!(calls(&sent).len(), 1);
}
