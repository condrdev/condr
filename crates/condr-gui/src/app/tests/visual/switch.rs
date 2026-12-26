//! Switching a Pane nobody has used to a new Chat or a new terminal (ADR 0115).

use super::handover::{agent, focused, handovers, one_handover, put, shows, terminal};
use super::layout::agent_changed;
use super::new_chat::{Opens, chat_gui, click, installed, opens, presented, press};
use super::tasks::answered;
use super::*;
use condr_core::chat::Origin;
use condr_core::protocol::{
    Answer, Caller, ChatOpen, ChatOpened, ChatPlace, Failure, HandoverProgress, kind,
};
use condr_core::{AgentState, ChatContent, PaneContent};

fn button(pane: PaneId) -> &'static str {
    leaked_selector(format!("pane-switch-{}", pane.as_u64()))
}

fn empty_chat() -> PaneContent {
    PaneContent::Chat(ChatContent::new(AgentKind::Claude, empty_root()))
}

/// The person has a new shell and wanted a Chat, or the other way round: each takes the
/// other's place, with the keyboard, for as long as nobody has used it.
#[test]
fn a_new_shell_is_switched_to_a_chat_and_back_until_it_is_used() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, sent) = chat_gui(&mut cx);
    let (workspace, pane) = presented(window, &view);
    let shell = terminal(window, &view, pane);
    let tab = window.read(|app| view.read(app).presented().unwrap().3);
    let place = ChatPlace::InsteadOf(pane);
    let asked = || assert_eq!(opens(&sent), [Opens::Chat(place, AgentKind::Claude)]);
    let opened = |window: &mut VisualTestContext, outcome| {
        let request = ChatOpen::new(place, AgentKind::Claude, Caller::app(Origin::Desktop));
        let answer = Answer::OpenChat {
            id: 900,
            request,
            outcome,
        };
        answered(window, &view, answer);
    };
    click(window, terminal_selector(pane));

    click(window, button(pane));
    click(window, button(pane));
    asked();
    opened(
        window,
        Err(Failure::new(kind::PANE_BUSY, "it runs something")),
    );
    assert!(window.read(|app| view.read(app).last_error.is_some()));

    // The menu has it too, first.
    click(
        window,
        leaked_selector(format!("terminal-pane-menu-{}", pane.as_u64())),
    );
    press(window, "down enter");
    asked();
    put(window, &view, pane, empty_chat());
    assert!(shows(window, "chat") && focused(window, &view, pane));

    click(window, button(pane));
    click(window, button(pane));
    let to_terminal = one_handover(&sent, false, false);
    // What comes late of the Chat says nothing of the terminal in its place.
    let chat = ChatOpened {
        workspace,
        tab,
        pane,
        already_open: false,
    };
    opened(window, Ok(chat));
    let blocked = agent(AgentKind::Claude, AgentState::Blocked, None);
    for says in [blocked, None] {
        agent_changed(window, &view, pane, says);
    }
    put(window, &view, pane, shell);
    to_terminal.answer(window, &view, Ok(HandoverProgress::Done));
    assert!(shows(window, terminal_selector(pane)) && focused(window, &view, pane));
    assert!(shows(window, button(pane)));
    press(window, "l");
    window.update(|_, cx| view.update(cx, |_, cx| cx.notify()));
    assert!(!shows(window, button(pane)), "it is used");
}

#[test]
fn only_a_pane_nobody_has_used_is_switched() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, sent) = chat_gui(&mut cx);
    let (_, pane) = presented(window, &view);
    assert!(shows(window, button(pane)));
    installed(window, &view, &[]);
    assert!(!shows(window, button(pane)), "no Agent can have a Chat");
    installed(window, &view, &[AgentKind::Claude]);
    assert!(shows(window, button(pane)));

    // A Chat whose first message is on its way has none yet, and one that waits for its folder
    // to be trusted has nothing to lose.
    let shell = terminal(window, &view, pane);
    put(window, &view, pane, empty_chat());
    for (state, session, unused) in [
        (AgentState::Idle, None, true),
        (AgentState::Blocked, None, true),
        (AgentState::Working, None, false),
        (AgentState::Idle, Some("0f3a9c1e"), false),
    ] {
        let now = agent(AgentKind::Claude, state, session);
        agent_changed(window, &view, pane, now);
        assert_eq!(shows(window, button(pane)), unused, "{state:?} {session:?}");
    }

    // An Agent was here, and what it said is in the scrollback.
    agent_changed(window, &view, pane, None);
    put(window, &view, pane, shell);
    assert!(!shows(window, button(pane)));
    assert_eq!((handovers(&sent), opens(&sent)), (vec![], vec![]));
}

/// A new shell somebody else runs something in, `condr pane run` for one.
#[test]
fn a_shell_that_ran_something_is_not_switched() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, _sent) = chat_gui(&mut cx);
    let (_, pane) = presented(window, &view);
    assert!(shows(window, button(pane)));
    for running in [true, false] {
        window.update(|_, cx| {
            view.update(cx, |this, cx| {
                this.command_running_changed(1, pane, running, cx);
                cx.notify();
            })
        });
        assert!(!shows(window, button(pane)));
    }
}
