//! The Past conversations dialog (ADR 0115): what it asks the Server and what it opens.

use super::new_chat::{calls, chat_gui, click, draw, presented, press};
use super::tasks::answered;
use super::*;
use crate::app::past_conversations::{CONTEXT, OpenInTerminal};
use condr_core::protocol::{
    Answer, ChatRequest, ConversationOpen, ConversationQuery, Conversations, Failure,
    PastConversation, Request,
};
use gpui_kit::component::kbd::Kbd;
use std::sync::mpsc::Receiver;

/// The dialog open on the Workspace shown, from the menu beside `+`.
fn open_dialog(window: &mut VisualTestContext) {
    click(window, "new-tab-menu");
    press(window, "down down down enter");
    assert!(window.debug_bounds("past-conversations").is_some());
    assert!(window.update(|window, cx| window.has_focused_input(cx)));
}

fn queries(sent: &Receiver<ClientMessage>) -> Vec<(u64, ConversationQuery)> {
    calls(sent)
        .into_iter()
        .filter_map(|call| match call.request {
            Request::Chat(ChatRequest::ListConversations(query)) => Some((call.id, query)),
            _ => None,
        })
        .collect()
}

fn opened(sent: &Receiver<ClientMessage>) -> Vec<ConversationOpen> {
    calls(sent)
        .into_iter()
        .filter_map(|call| match call.request {
            Request::Chat(ChatRequest::OpenConversation(open)) => Some(open),
            _ => None,
        })
        .collect()
}

/// The one question on its way.
fn asked(sent: &Receiver<ClientMessage>) -> (u64, ConversationQuery) {
    let mut queries = queries(sent);
    assert_eq!(queries.len(), 1, "{queries:?}");
    queries.remove(0)
}

fn answer(
    window: &mut VisualTestContext,
    view: &Entity<Condr>,
    (id, request): (u64, ConversationQuery),
    outcome: Result<Conversations, Failure>,
) {
    let answer = Answer::ListConversations {
        id,
        request,
        outcome,
    };
    answered(window, view, answer);
    draw(window);
}

/// Conversations of Claude Code, all of one minute, by these numbers.
fn conversations(numbers: std::ops::Range<u64>) -> Vec<PastConversation> {
    let now = jiff::Timestamp::now().as_millisecond() as u64;
    numbers
        .map(|number| PastConversation {
            agent: AgentKind::Claude,
            session_id: number.to_string(),
            title: format!("Conversation {number}"),
            folder: empty_root(),
            folder_missing: false,
            branch: Some("main".into()),
            updated_at: now - number,
            pane: None,
        })
        .collect()
}

fn page(conversations: Vec<PastConversation>, next: Option<&str>) -> Conversations {
    Conversations {
        conversations,
        next: next.map(Into::into),
        failures: Vec::new(),
    }
}

fn has_dialog(window: &mut VisualTestContext) -> bool {
    window.update(|window, cx| window.has_active_dialog(cx))
}

fn drawn(window: &mut VisualTestContext, selector: &'static str) -> bool {
    window.debug_bounds(selector).is_some()
}

#[test]
fn the_list_is_asked_for_by_scope_and_words_fifty_at_a_time() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, sent) = chat_gui(&mut cx);
    let (workspace, _) = presented(window, &view);
    open_dialog(window);
    let first = asked(&sent);
    let query = ConversationQuery {
        workspace: Some(workspace),
        agent: None,
        search: None,
        after: None,
        limit: 50,
    };
    assert_eq!(first.1, query);
    answer(
        window,
        &view,
        first,
        Ok(page(conversations(0..50), Some("fifty"))),
    );
    assert!(drawn(window, "past-conversation-0-0"));
    assert_eq!(queries(&sent), [], "no more until the list is scrolled");

    // Up goes around to the last one, which scrolls there.
    press(window, "up");
    let next = asked(&sent);
    let more = ConversationQuery {
        after: Some("fifty".into()),
        ..query.clone()
    };
    assert_eq!(next.1, more);
    // One of the first page was written to meanwhile, and is not listed twice.
    answer(window, &view, next, Ok(page(conversations(49..52), None)));
    assert!(drawn(window, "past-conversation-0-49"));
    // The selection has stayed on the fiftieth, two come after it, and then the first.
    press(window, "down down down");
    assert_eq!(queries(&sent), [], "that was all");
    press(window, "enter");
    assert_eq!(opened(&sent)[0].session_id, "0");

    // Typing asks the Server once it pauses, and an answer to an older question is not shown.
    open_dialog(window);
    let older = asked(&sent);
    window.simulate_input("log");
    window.simulate_input("in");
    assert_eq!(queries(&sent), []);
    answer(window, &view, older, Ok(page(conversations(0..1), None)));
    assert!(!drawn(window, "past-conversation-0-0"));
    window.executor().advance_clock(Duration::from_millis(200));
    window.run_until_parked();
    let search = asked(&sent);
    let words = ConversationQuery {
        search: Some("login".into()),
        ..query.clone()
    };
    assert_eq!(search.1, words);
    answer(window, &view, search, Ok(page(Vec::new(), None)));
    assert!(drawn(window, "past-conversations-empty"));

    // The other scope keeps the words.
    click(window, "past-conversations-scope");
    press(window, "down down enter");
    assert_eq!(
        asked(&sent).1,
        ConversationQuery {
            workspace: None,
            ..words
        }
    );
}

#[test]
fn one_agents_list_that_could_not_be_read_is_a_line_beside_the_others() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, sent) = chat_gui(&mut cx);
    open_dialog(window);
    let first = asked(&sent);
    let mut partly = page(conversations(0..2), None);
    partly.failures = vec![(AgentKind::Codex, "codex app-server is gone".into())];
    answer(window, &view, first, Ok(partly));
    assert!(drawn(window, "past-conversation-0-1"));
    assert!(drawn(window, "past-conversations-failure"));
    assert!(window.read(|app| view.read(app).last_error.is_none()));

    // Retry begins again; a list no one could read leaves the line alone.
    click(window, "past-conversations-retry");
    let again = asked(&sent);
    assert_eq!(again.1.after, None);
    assert!(!drawn(window, "past-conversations-failure"));
    answer(
        window,
        &view,
        again,
        Err(Failure::new("io", "no such file")),
    );
    assert!(!drawn(window, "past-conversation-0-0"));
    assert!(drawn(window, "past-conversations-failure"));
}

#[test]
fn enter_goes_on_as_a_chat_and_with_the_modifier_in_a_terminal() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, sent) = chat_gui(&mut cx);
    let (workspace, _) = presented(window, &view);
    let go_on = |window: &mut VisualTestContext, keys: &str| {
        open_dialog(window);
        // Nothing to open before the list is here.
        press(window, keys);
        assert!(has_dialog(window));
        let question = asked(&sent);
        answer(window, &view, question, Ok(page(conversations(0..3), None)));
        press(window, keys);
        assert!(!has_dialog(window));
        let mut opened = opened(&sent);
        assert_eq!(opened.len(), 1);
        let opened = opened.remove(0);
        assert_eq!((opened.workspace, opened.here), (Some(workspace), false));
        (opened.session_id, opened.in_terminal)
    };
    assert_eq!(go_on(window, "enter"), ("0".into(), false));
    let in_terminal = format!("{SECONDARY}-enter");
    assert_eq!(go_on(window, &in_terminal), ("0".into(), true));

    open_dialog(window);
    let question = asked(&sent);
    answer(window, &view, question, Ok(page(conversations(0..3), None)));
    press(window, "down down up");
    click(window, "past-conversation-terminal-0-1");
    let opened = opened(&sent);
    assert_eq!(opened.len(), 1, "the button is not the row's click too");
    assert_eq!((&*opened[0].session_id, opened[0].in_terminal), ("1", true));
}

#[test]
fn the_terminal_button_names_its_shortcut() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, sent) = chat_gui(&mut cx);
    open_dialog(window);
    let question = asked(&sent);
    answer(window, &view, question, Ok(page(conversations(0..1), None)));
    let button = window
        .debug_bounds("past-conversation-terminal-0-0")
        .unwrap();
    window.simulate_mouse_move(button.center(), None, Modifiers::default());
    window.executor().advance_clock(Duration::from_secs(2));
    draw(window);
    let shortcut =
        window.update(|window, _| Kbd::binding_for_action(&OpenInTerminal, Some(CONTEXT), window));
    assert!(shortcut.is_some());
}

#[test]
fn a_conversation_that_is_open_is_shown_where_it_is() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, sent) = chat_gui(&mut cx);
    let (workspace, _) = presented(window, &view);
    // A second Tab, which is not the one shown.
    let pane = window.update(|_, cx| {
        view.update(cx, |this, _| {
            let mut session = this.connection(1).unwrap().session().unwrap().clone();
            session.create_tab(workspace, None).unwrap();
            let tab = session.workspace(workspace).unwrap().tabs().last().unwrap();
            let pane = tab.focused_pane().unwrap().id();
            this.connection_mut(1)
                .unwrap()
                .put_event(SessionEvent::LayoutChanged {
                    snapshot: session.snapshot(),
                    zoomed_panes: Vec::new(),
                })
                .unwrap();
            pane
        })
    });
    draw(window);
    // Without a Workspace, where one whose folder is gone has nowhere else to open.
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.open_past_conversations(1, None, window, cx)
        })
    });
    window.run_until_parked();
    draw(window);
    let question = asked(&sent);
    let mut rows = conversations(0..1);
    rows[0].pane = Some(pane);
    rows[0].folder_missing = true;
    answer(window, &view, question, Ok(page(rows, None)));
    assert!(drawn(window, "past-conversation-open"));
    assert!(!drawn(window, "past-conversation-terminal-0-0"));
    press(window, "enter");
    assert!(!has_dialog(window));
    assert_eq!(presented(window, &view).1, pane);
    assert_eq!(opened(&sent), []);
}

#[test]
fn a_folder_that_is_gone_is_asked_about_before_anything_opens() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    let (view, window, _server, sent) = chat_gui(&mut cx);
    let (workspace, _) = presented(window, &view);
    open_dialog(window);
    let question = asked(&sent);
    let mut rows = conversations(0..1);
    rows[0].folder_missing = true;
    rows[0].folder = "/src/gone".into();
    answer(window, &view, question, Ok(page(rows, None)));

    press(window, "enter");
    assert_eq!(opened(&sent), [], "the user is asked first");
    press(window, "escape");
    assert!(drawn(window, "past-conversations"), "and may take another");
    assert_eq!(opened(&sent), []);

    press(window, "enter");
    window.update(|window, cx| {
        window.dispatch_action(Box::new(Confirm { secondary: false }), cx);
    });
    window.run_until_parked();
    assert!(!has_dialog(window));
    let opened = opened(&sent);
    assert_eq!(opened.len(), 1);
    assert_eq!(
        (opened[0].here, opened[0].workspace, opened[0].in_terminal),
        (true, Some(workspace), false)
    );
}
