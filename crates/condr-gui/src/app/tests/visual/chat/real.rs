//! The Pane against a Server in this process, whose Agents are the stand-in that says what
//! the real ones were recorded saying.

use super::super::new_chat::{NEW_CHAT, presented, press};
use super::super::stand_in::{gui, new_workspace, wait_for_panes, with_stand_in};
use super::*;
use condr_core::chat::{OptionMeaning, RequestState};
use std::path::Path;

/// One that keeps its Session in `root`, for another to go on with.
fn start(root: &Path) -> (TestServer, Endpoint) {
    let endpoint = Endpoint::local(root.join("server.sock"));
    let server = start_server_with_config(
        ServerConfig::ephemeral(endpoint.as_local_path().unwrap())
            .with_snapshot_path(root.join("session.bin"))
            .with_data_directory(root.join("data")),
    );
    (server, endpoint)
}

/// The Chat in a new Tab, once it is `agent`'s.
fn new_chat(
    window: &mut VisualTestContext,
    view: &Entity<Condr>,
    agent: AgentKind,
) -> (PaneId, Entity<ChatView>) {
    let (_, before) = presented(window, view);
    press(window, NEW_CHAT);
    wait_for_panes(window, view, |panes| {
        matches!(panes, [pane] if pane.id() != before
            && pane.chat().is_some_and(|chat| chat.agent == agent))
    });
    let (_, pane) = presented(window, view);
    assert!(wait_until(window, |window| shows(window, "chat")));
    let chat = window.read(|app| view.read(app).chat_view(1, pane).unwrap().clone());
    (pane, chat)
}

fn focus(window: &mut VisualTestContext, chat: &Entity<ChatView>) {
    draw(window);
    window.update(|window, cx| {
        let focus = chat.read(cx).focus_handle(cx);
        focus.focus(window, cx);
    });
}

fn say(window: &mut VisualTestContext, chat: &Entity<ChatView>, words: &str) {
    focus(window, chat);
    window.simulate_input(words);
    window.simulate_keystrokes("enter");
}

/// Waits until the Chat has had `outcomes`.
#[track_caller]
fn ended(window: &mut VisualTestContext, chat: &Entity<ChatView>, outcomes: &[TurnOutcome]) {
    let mut had = Vec::new();
    let ended = wait_until(window, |window| {
        draw(window);
        had = chat.read_with(window, |chat, _| {
            let turns = chat.model().turns().iter();
            turns.map(|turn| turn.outcome).collect()
        });
        had == outcomes
    });
    let state = chat.read_with(window, |chat, _| chat.model().state().clone());
    assert!(ended, "{had:?}, not {outcomes:?}: {state:#?}");
}

/// How the Turns of `converse` end.
const CONVERSED: [TurnOutcome; 5] = {
    use TurnOutcome::{Completed, Interrupted};
    [Completed, Completed, Completed, Completed, Interrupted]
};

/// Trusts the folder, and has a conversation in it.
fn converse(
    window: &mut VisualTestContext,
    view: &Entity<Condr>,
    root: &Path,
    pane: PaneId,
    chat: &Entity<ChatView>,
) {
    use TurnOutcome::Completed;
    assert!(
        wait_until(window, |window| shows(window, "chat-trust-yes")),
        "nothing runs in a folder before it is trusted"
    );
    assert!(!shows(window, "chat-composer"));
    click(window, "chat-trust-yes");
    assert!(wait_until(window, |window| shows(window, "chat-composer")));
    assert!(shows(window, "chat-empty"));

    say(window, chat, "Tell me, scenario answer");
    ended(window, chat, &[Completed]);
    assert!(shows(window, "chat-answer") && shows(window, "chat-message"));
    assert!(!shows(window, "chat-empty"));
    assert_eq!(written(window, view, pane), []);

    // A permission request, allowed with its button.
    say(window, chat, "Please make it, scenario permission-allow");
    assert!(
        wait_until(window, |window| shows(window, "chat-request")),
        "it asks"
    );
    let allow = chat.read_with(window, |chat, _| {
        let model = chat.model();
        let id = &model.state().requests[0];
        let options = &model.entry(id).unwrap().request().unwrap().options;
        let allow = options
            .iter()
            .find(|option| option.meaning == OptionMeaning::AllowOnce);
        format!("chat-option-{id}-{}", allow.unwrap().id)
    });
    assert!(wait_until(window, |window| {
        window.read(|app| {
            let connection = view.read(app).connection(1).unwrap();
            let agent = connection.model.agents().get(&pane);
            agent.is_some_and(|agent| agent.state == AgentState::Blocked)
        })
    }));
    click(window, leaked_selector(allow));
    ended(window, chat, &[Completed; 2]);
    assert!(!shows(window, "chat-request"));

    // Its questions, each answered with what the keyboard chooses first.
    say(window, chat, "scenario question");
    assert!(
        wait_until(window, |window| shows(window, "chat-questions")),
        "the form is in the composer's place"
    );
    assert!(!shows(window, "chat-composer"));
    let questions = chat.read_with(window, |chat, _| {
        let model = chat.model();
        let request = model.entry(&model.state().requests[0]).unwrap();
        match &request.request().unwrap().kind {
            RequestKind::Question { questions, .. } => questions.len(),
            other => panic!("{other:?}"),
        }
    });
    for _ in 0..questions {
        press(window, "1");
        press(window, "enter");
    }
    assert!(wait_until(window, |window| !shows(
        window,
        "chat-questions"
    )));
    ended(window, chat, &[Completed; 3]);
    let answered = chat.read_with(window, |chat, _| {
        chat.model().entries().iter().any(|entry| {
            matches!(&entry.content, EntryContent::Request(request)
                if matches!(&request.state, RequestState::Answered { text, .. } if !text.is_empty()))
        })
    });
    assert!(answered, "it says what was answered");

    // An image, sent once the Device has it.
    let picture = root.join("shot.png");
    image::RgbaImage::new(4, 4).save(&picture).unwrap();
    drop_on(window, vec![picture]);
    assert!(wait_until(window, |window| shows(window, "chat-attached")));
    focus(window, chat);
    window.simulate_input("scenario image");
    assert!(wait_until(window, |window| {
        window.simulate_keystrokes("enter");
        draw(window);
        written(window, view, pane).is_empty()
    }));
    ended(window, chat, &[Completed; 4]);
    assert!(
        wait_until(window, |window| shows(window, "chat-thumb")),
        "its picture is fetched"
    );

    // A long command, stopped with the button.
    say(window, chat, "scenario interrupt-command");
    assert!(wait_until(window, |window| shows(window, "chat-running")));
    click(window, "chat-interrupt");
    ended(window, chat, &CONVERSED);
}

#[test]
fn a_conversation_from_the_first_word_to_a_restart() {
    let name = "a_conversation_from_the_first_word_to_a_restart";
    with_stand_in(module_path!(), name, |root| {
        let _serial_guard = acquire_visual_test_lock();
        let mut cx = TestAppContext::single();
        let (server, endpoint) = start(root);
        let (view, window, mut server) = gui(&mut cx, server, endpoint);
        new_workspace(window, &view, &root.join("work"));
        wait_for_panes(window, &view, |panes| panes.len() == 1);
        settle_sidebars(window, &view);
        let remembered = |window: &mut VisualTestContext| {
            window.read(|app| view.read(app).remembered.chat_agent)
        };

        let (pane, claude) = new_chat(window, &view, AgentKind::Claude);
        assert_eq!(remembered(window), None, "it was the first installed");
        converse(window, &view, root, pane, &claude);
        assert_eq!(remembered(window), Some(AgentKind::Claude));

        // Another Agent for a Chat with nothing in it, which the next one gets too.
        new_chat(window, &view, AgentKind::Claude);
        assert!(wait_until(window, |window| shows(window, "chat-agent")));
        click(window, "chat-agent");
        press(window, "down down enter");
        wait_for_panes(
            window,
            &view,
            |panes| matches!(panes, [pane] if pane.chat().unwrap().agent == AgentKind::Codex),
        );
        assert_eq!(remembered(window), Some(AgentKind::Codex));
        let (pane, codex) = new_chat(window, &view, AgentKind::Codex);
        converse(window, &view, root, pane, &codex);

        // The Server starts again; the Chat goes on where it was.
        let connected = |window: &mut VisualTestContext| {
            draw(window);
            window.read(|app| view.read(app).connection(1).unwrap().can_mutate())
        };
        window.update(|_, cx| {
            view.update(cx, |this, _| {
                let connection = this.connection_mut(1).unwrap();
                let server_id = connection.model.server_id().unwrap();
                (connection.outbox).send(ClientMessage::StopServer { server_id });
            });
        });
        assert!(wait_until(window, |window| !connected(window)));
        server.stop();
        let (_server, _) = start(root);
        window.update(|_, cx| view.update(cx, |this, _| this.start_connect(1)));
        assert!(
            wait_until(window, |window| connected(window)
                && codex.read_with(window, |chat, _| chat.model().caught_up())),
            "it is watched again"
        );
        say(window, &codex, "Once more, scenario answer");
        ended(
            window,
            &codex,
            &[&CONVERSED[..], &[TurnOutcome::Completed]].concat(),
        );
    });
}

/// ADR 0115, "Handing over", with the header's button against a real Server: the terminal has
/// the conversation the Chat had, and the next Chat what was said in the terminal.
#[test]
fn a_chat_goes_to_a_terminal_and_back() {
    let name = "a_chat_goes_to_a_terminal_and_back";
    with_stand_in(module_path!(), name, |root| {
        let _serial_guard = acquire_visual_test_lock();
        let mut cx = TestAppContext::single();
        let (server, endpoint) = start(root);
        let (view, window, _server) = gui(&mut cx, server, endpoint);
        new_workspace(window, &view, &root.join("work"));
        wait_for_panes(window, &view, |panes| panes.len() == 1);
        settle_sidebars(window, &view);
        let (pane, chat) = new_chat(window, &view, AgentKind::Claude);
        assert!(wait_until(window, |window| shows(window, "chat-trust-yes")));
        click(window, "chat-trust-yes");
        assert!(wait_until(window, |window| shows(window, "chat-composer")));
        say(window, &chat, "Tell me, scenario answer");
        ended(window, &chat, &[TurnOutcome::Completed]);

        let button = leaked_selector(format!("pane-handover-{}", pane.as_u64()));
        let over = |window: &mut VisualTestContext| {
            window.read(|app| {
                let this = view.read(app);
                assert_eq!(this.last_error, None);
                this.handover_offer(1, pane, app)
                    .is_some_and(|offer| offer.is_open())
            })
        };
        assert!(wait_until(window, over));
        click(window, button);
        assert!(wait_until(window, |window| shows(
            window,
            terminal_selector(pane)
        ) && over(window)));
        click(window, button);
        assert!(wait_until(window, |window| shows(window, "chat-answer")
            && over(window)));
    });
}
