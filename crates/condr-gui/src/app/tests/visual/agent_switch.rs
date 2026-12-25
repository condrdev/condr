//! Moving a Pane's conversation between a terminal and a Chat (ADR 0115): what the header's
//! button and the menu send, and what a switch under way, refused or half done shows.

use super::layout::agent_changed;
use super::new_chat::{calls, chat_gui, click, draw, presented, press};
use super::tasks::answered;
use super::*;
use crate::app::chat::sample::Sample;
use condr_core::chat::{EntryContent, MessagePart, Origin, RequestKind, TurnOutcome};
use condr_core::protocol::{
    AgentSwitch, AgentSwitchProgress, Answer, Caller, ChatRequest, Failure, Request, kind,
};
use condr_core::{AgentState, ChatContent, PaneContent};
use gpui_kit::Focusable as _;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::mpsc::Receiver;

fn button(pane: PaneId) -> &'static str {
    leaked_selector(format!("pane-switch-{}", pane.as_u64()))
}

fn shows(window: &mut VisualTestContext, selector: &'static str) -> bool {
    draw(window);
    window.debug_bounds(selector).is_some()
}

/// The switches sent, each with its Call's id.
fn switches(sent: &Receiver<ClientMessage>) -> Vec<(u64, AgentSwitch)> {
    calls(sent)
        .into_iter()
        .filter_map(|call| match call.request {
            Request::Chat(ChatRequest::SwitchAgent(request)) => Some((call.id, request)),
            _ => None,
        })
        .collect()
}

fn one_switch(sent: &Receiver<ClientMessage>, to_chat: bool, end_others: bool) -> SwitchCall {
    let sent = switches(sent);
    let [(id, request)] = sent.as_slice() else {
        panic!("one switch, not {sent:?}");
    };
    assert_eq!((request.to_chat, request.end_others), (to_chat, end_others));
    assert_eq!(request.by, Caller::app(Origin::Desktop));
    SwitchCall(*id, *request)
}

struct SwitchCall(u64, AgentSwitch);

impl SwitchCall {
    fn answer(
        &self,
        window: &mut VisualTestContext,
        view: &Entity<Condr>,
        outcome: Result<AgentSwitchProgress, Failure>,
    ) {
        let (id, request) = (self.0, self.1);
        let answer = Answer::SwitchAgent {
            id,
            request,
            outcome,
        };
        answered(window, view, answer);
    }
}

fn agent(kind: AgentKind, state: AgentState, session: Option<&str>) -> Option<AgentSnapshot> {
    Some(AgentSnapshot {
        session_id: session.map(str::to_owned),
        kind,
        state,
        detail: None,
    })
}

fn idle() -> Option<AgentSnapshot> {
    agent(AgentKind::Claude, AgentState::Idle, Some("0f3a9c1e"))
}

/// The Session's next layout, with `content` in `pane`, taken as `ClientIo` takes what
/// the Server sends.
fn put(window: &mut VisualTestContext, view: &Entity<Condr>, pane: PaneId, content: PaneContent) {
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            let connection = this.connection(1).unwrap();
            let generation = connection.connect_generation;
            let mut session = connection.session().unwrap().clone();
            assert!(session.set_pane_content(pane, content));
            let message = ServerMessage::Event {
                server_id: connection.model.server_id().unwrap(),
                session_id: connection.model.session_id().unwrap(),
                sequence: connection.model.sequence() + 1,
                event: SessionEvent::LayoutChanged {
                    snapshot: session.snapshot(),
                    zoomed_panes: Vec::new(),
                },
            };
            let effect = this.handle_incoming(1, generation, Incoming::Message(message), cx);
            if effect.rebuild_active || (effect.rebuild && this.presents(1)) {
                this.rebuild_dock(window, cx);
            }
            this.sync_terminal_focus(window, cx);
            cx.notify();
        })
    });
    window.run_until_parked();
    draw(window);
}

fn chat() -> PaneContent {
    let mut chat = ChatContent::new(AgentKind::Claude, empty_root());
    chat.session_id = Some("0f3a9c1e".into());
    PaneContent::Chat(chat)
}

fn terminal(window: &mut VisualTestContext, view: &Entity<Condr>, pane: PaneId) -> PaneContent {
    window.read(|app| {
        let session = view.read(app).active_session().unwrap();
        session.pane(pane).unwrap().content().clone()
    })
}

fn focused(window: &mut VisualTestContext, view: &Entity<Condr>, pane: PaneId) -> bool {
    window.run_until_parked();
    draw(window);
    window.update(|window, cx| {
        let app = view.read(cx);
        let focus = match app.chat_view(1, pane) {
            Some(chat) => chat.read(cx).focus_handle(cx),
            None => app.panels[&(1, pane)].read(cx).focus_handle.clone(),
        };
        focus.contains_focused(window, cx)
    })
}

/// ADR 0115, "Switching": only an idle Agent whose conversation is known, and only one that
/// has passed the list; the reason otherwise is on the button and in the menu.
#[test]
fn a_pane_is_switched_only_while_its_agent_can_be() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, sent) = chat_gui(&mut cx);
    let (_, pane) = presented(window, &view);
    assert!(!shows(window, button(pane)), "a shell has no Agent");

    for (kind, state) in [
        (AgentKind::OpenCode, AgentState::Idle),
        (AgentKind::Pi, AgentState::Idle),
    ] {
        agent_changed(window, &view, pane, agent(kind, state, Some("s")));
        assert!(!shows(window, button(pane)), "{kind:?} does not switch");
    }
    for (state, session) in [
        (AgentState::Unknown, None),
        (AgentState::Working, Some("0f3a9c1e")),
        (AgentState::Blocked, Some("0f3a9c1e")),
        (AgentState::Idle, None),
    ] {
        agent_changed(
            window,
            &view,
            pane,
            agent(AgentKind::Claude, state, session),
        );
        assert!(shows(window, button(pane)));
        click(window, button(pane));
        assert_eq!(switches(&sent), [], "{state:?} {session:?}");
    }

    agent_changed(window, &view, pane, idle());
    click(window, button(pane));
    let first = one_switch(&sent, true, false);
    click(window, button(pane));
    assert_eq!(switches(&sent), [], "it is under way");
    first.answer(
        window,
        &view,
        Err(Failure::new(
            kind::NO_CONVERSATION,
            "nothing was said to Claude Code yet",
        )),
    );
    assert!(window.read(|app| view.read(app).last_error.is_some()));

    click(
        window,
        leaked_selector(format!("terminal-pane-menu-{}", pane.as_u64())),
    );
    press(window, "down enter");
    one_switch(&sent, true, false);
}

/// ADR 0115, "Switching": the Pane stays where it is and has the other side, with the
/// keyboard in it and what was written there before.
#[test]
fn the_other_side_takes_the_pane_and_its_keyboard() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, sent) = chat_gui(&mut cx);
    let (_, pane) = presented(window, &view);
    let shell = terminal(window, &view, pane);
    agent_changed(window, &view, pane, idle());
    click(window, terminal_selector(pane));
    assert!(focused(window, &view, pane));

    click(window, button(pane));
    let to_chat = one_switch(&sent, true, false);
    to_chat.answer(window, &view, Ok(AgentSwitchProgress::Ending));
    agent_changed(window, &view, pane, None);
    put(window, &view, pane, chat());
    assert!(shows(window, "chat") && !shows(window, terminal_selector(pane)));
    assert!(focused(window, &view, pane));
    to_chat.answer(window, &view, Ok(AgentSwitchProgress::Starting));
    agent_changed(window, &view, pane, idle());
    to_chat.answer(window, &view, Ok(AgentSwitchProgress::Done));

    let draft = vec![MessagePart::Text("Then run".into())];
    let drafts = |window: &mut VisualTestContext| {
        window.read(|app| {
            let chats = &view.read(app).connection(1).unwrap().chats;
            chats.drafts.get(&pane).cloned()
        })
    };
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            let chats = &mut this.connection_mut(1).unwrap().chats;
            chats.drafts.insert(pane, draft.clone());
        })
    });
    click(window, button(pane));
    let to_terminal = one_switch(&sent, false, false);
    put(window, &view, pane, shell);
    assert!(shows(window, terminal_selector(pane)) && !shows(window, "chat"));
    assert!(focused(window, &view, pane));
    assert_eq!(drafts(window), Some(draft));
    to_terminal.answer(window, &view, Ok(AgentSwitchProgress::Done));
    assert!(window.read(|app| view.read(app).last_error.is_none()));
}

/// ADR 0115, "Switching": what else ends with the old side is said before it does.
#[test]
fn what_would_end_with_the_old_side_is_asked_about() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, sent) = chat_gui(&mut cx);
    let (_, pane) = presented(window, &view);
    let others = || {
        let failure = Failure::new(kind::OTHER_PROCESSES, "the shell also runs vite");
        Err(failure.with_detail("processes", "vite"))
    };
    agent_changed(window, &view, pane, idle());
    for to_chat in [true, false] {
        if !to_chat {
            put(window, &view, pane, chat());
        }
        click(window, button(pane));
        one_switch(&sent, to_chat, false).answer(window, &view, others());
        assert!(window.update(|window, cx| window.has_active_dialog(cx)));
        press(window, "escape");
        assert_eq!(switches(&sent), [], "it stays as it is");

        click(window, button(pane));
        one_switch(&sent, to_chat, false).answer(window, &view, others());
        press(window, "enter");
        one_switch(&sent, to_chat, true).answer(window, &view, Ok(AgentSwitchProgress::Done));
    }
}

/// ADR 0115, "Switching": a CLI that holds the conversation is waited for, which can be
/// cancelled, and a terminal whose Agent did not start offers Retry and the way back.
#[test]
fn a_switch_can_be_cancelled_and_one_half_done_goes_either_way() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, sent) = chat_gui(&mut cx);
    let (_, pane) = presented(window, &view);
    let shell = terminal(window, &view, pane);
    let codex = || agent(AgentKind::Codex, AgentState::Idle, Some("0f3a9c1e"));
    agent_changed(window, &view, pane, codex());
    click(window, button(pane));
    let waits = one_switch(&sent, true, false);
    waits.answer(window, &view, Ok(AgentSwitchProgress::Ending));
    assert!(!shows(window, "agent-switch-waiting"));
    waits.answer(window, &view, Ok(AgentSwitchProgress::Waiting));
    assert!(shows(window, "agent-switch-waiting"));
    click(window, "agent-switch-cancel");
    let cancelled = sent
        .try_iter()
        .any(|message| matches!(message, ClientMessage::Cancel { id } if id == waits.0));
    assert!(cancelled && !shows(window, "agent-switch-waiting"));
    waits.answer(
        window,
        &view,
        Err(Failure::new(kind::REJECTED, "cancelled")),
    );
    assert!(window.read(|app| view.read(app).last_error.is_none()));

    put(window, &view, pane, chat());
    agent_changed(window, &view, pane, idle());
    let failed = || Err(Failure::new(kind::SWITCH_FAILED, "claude: not found"));
    click(window, button(pane));
    let to_terminal = one_switch(&sent, false, false);
    agent_changed(window, &view, pane, None);
    let terminal_again = shell.clone();
    put(window, &view, pane, shell);
    to_terminal.answer(window, &view, failed());
    assert!(shows(window, "agent-switch-failed"));
    // The person's own, which leaves nothing to be done about the other.
    agent_changed(window, &view, pane, idle());
    agent_changed(window, &view, pane, None);
    assert!(!shows(window, "agent-switch-failed"));

    put(window, &view, pane, chat());
    agent_changed(window, &view, pane, idle());
    click(window, button(pane));
    let to_terminal = one_switch(&sent, false, false);
    agent_changed(window, &view, pane, None);
    put(window, &view, pane, terminal_again);
    to_terminal.answer(window, &view, failed());
    click(window, "agent-switch-retry");
    let again = one_switch(&sent, false, false);
    assert!(!shows(window, "agent-switch-failed"));
    again.answer(window, &view, failed());
    click(window, "agent-switch-back");
    let back = one_switch(&sent, true, false);
    back.answer(window, &view, failed());
    assert!(
        !shows(window, "agent-switch-failed"),
        "a Chat says it itself"
    );
}

/// ADR 0115, "Switching": what Codex asks without waiting for it keeps nobody from
/// switching, and the header hears of it from the Chat; a permission does.
#[test]
fn a_question_that_holds_nothing_up_leaves_the_switch_open() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, sent) = chat_gui(&mut cx);
    let (_, pane) = presented(window, &view);
    put(window, &view, pane, chat());
    agent_changed(
        window,
        &view,
        pane,
        agent(AgentKind::Claude, AgentState::Blocked, Some("0f3a9c1e")),
    );
    let watch = calls(&sent)
        .into_iter()
        .find_map(|call| match call.request {
            Request::Chat(ChatRequest::WatchChat(request)) => Some((call.id, request)),
            _ => None,
        })
        .expect("the Chat is watched");
    let told = Rc::new(Cell::new(0));
    window.update({
        let told = told.clone();
        |_, cx| {
            cx.observe(&view, move |_, _| told.set(told.get() + 1))
                .detach()
        }
    });
    let mut was_open = false;
    for (outcome, blocking, open) in [
        (TurnOutcome::Completed, false, true),
        (TurnOutcome::Completed, true, false),
        (TurnOutcome::Running, false, false),
    ] {
        let mut sample = Sample::new();
        sample.turn(outcome, 5);
        let plan = "1. Look".to_owned();
        let entry = sample.request(RequestKind::PlanReview { plan });
        let EntryContent::Request(request) = &mut entry.content else {
            unreachable!()
        };
        request.blocking = blocking;
        let update = Answer::WatchChat {
            id: watch.0,
            request: watch.1.clone(),
            outcome: Ok(sample.update()),
        };
        // As `ClientIo` hands it on, which draws nothing by itself.
        told.set(0);
        window.update(|_, cx| {
            view.update(cx, |this, cx| {
                let generation = this.connection(1).unwrap().connect_generation;
                this.handle_incoming(1, generation, Incoming::Answer(update), cx);
            })
        });
        assert_eq!(
            told.get() > 0,
            open != was_open,
            "the header is drawn again"
        );
        was_open = open;
        click(window, button(pane));
        let went = switches(&sent);
        assert_eq!(went.len(), usize::from(open), "{outcome:?} {blocking}");
        for (id, request) in went {
            let refused = Err(Failure::new(kind::REJECTED, "not now"));
            SwitchCall(id, request).answer(window, &view, refused);
        }
    }
}

/// The interaction area draws the Pane alone, with none of its header's actions (ADR 0068),
/// a Chat as a terminal, and follows it to the other side.
#[test]
fn tasks_mode_shows_the_side_the_pane_is_on() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, _sent) = chat_gui(&mut cx);
    let (_, pane) = presented(window, &view);
    let shell = terminal(window, &view, pane);
    agent_changed(window, &view, pane, idle());
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.toggle_tasks(window, cx);
            this.select_task_card(1, pane, true, window, cx);
        })
    });
    window.run_until_parked();
    assert!(shows(window, terminal_selector(pane)));
    let menu = leaked_selector(format!("terminal-pane-menu-{}", pane.as_u64()));
    for content in [chat(), shell] {
        let is_chat = matches!(content, PaneContent::Chat(_));
        put(window, &view, pane, content);
        assert_eq!(shows(window, "chat"), is_chat);
        assert_eq!(shows(window, terminal_selector(pane)), !is_chat);
        assert!(!shows(window, button(pane)) && !shows(window, menu));
    }
}
