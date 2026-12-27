//! Going back in a conversation and branching one off, with the installed Claude Code and
//! Codex: the rules themselves are the Server's unit tests.

use super::*;
use condr_core::chat::EntryId;

/// Sends `text` in the place of the message `replaced` and waits for its Turn.
fn edit(client: &mut ClientConnection, pane: PaneId, replaced: MessageId, text: &str) -> MessageId {
    let sent = ChatSend {
        replaces: Some(EntryId::new(replaced.to_string())),
        ..message(pane, vec![MessagePart::Text(text.into())])
    };
    let id = sent.id;
    call!(client, SendChatMessage(sent)).unwrap();
    assert_eq!(over(client, pane, id).outcome, TurnOutcome::Completed);
    id
}

/// What was said in a Chat, once it is `expected`.
fn holds(server: &Server, pane: PaneId, expected: &[u32]) {
    let expected: Vec<_> = expected.iter().map(|n| turn(*n)).collect();
    let mut view = View::open(server, pane);
    view.until("the conversation is that", |model| {
        let said = conversation(model).into_iter();
        said.filter(|text| text.starts_with("turn"))
            .eq(expected.iter().cloned())
    });
}

fn turn(n: u32) -> String {
    format!("turn {n} scenario short")
}

/// `script/chat-e2e/chat_e2e.py back` runs it, and checks what the model was told.
#[test]
#[ignore = "script/chat-e2e/chat_e2e.py back runs it"]
fn a_real_cli_goes_back_and_branches_off() {
    let (mut server, _) = real_cli();
    let mut client = server.connect();
    let pane = server.chat(&mut client);
    let says = |client: &mut ClientConnection, pane, n| {
        let id = say(client, pane, &turn(n));
        let over = over(client, pane, id);
        assert_eq!(over.outcome, TurnOutcome::Completed);
        (id, over.id)
    };
    let (first, first_turn) = says(&mut client, pane, 1);
    match server.agent {
        AgentKind::Claude => is_titled(&server, pane, "A short title"),
        _ => is_titled(&server, pane, &turn(1)),
    }
    let (second, _) = says(&mut client, pane, 2);
    says(&mut client, pane, 3);
    edit(&mut client, pane, second, &turn(4));
    holds(&server, pane, &[1, 4]);

    let branch = |turn| ChatFork {
        pane,
        turn,
        by: me(),
    };
    let fork = call!(client, ForkChat(branch(Some(first_turn))))
        .unwrap()
        .pane;
    holds(&server, fork, &[1]);
    // It is on no disk before its first message, and it is known what it was to be.
    server.stop();
    server.start();
    client = server.connect();
    holds(&server, fork, &[1]);
    says(&mut client, fork, 5);
    says(&mut client, pane, 6);
    holds(&server, pane, &[1, 4, 6]);
    holds(&server, fork, &[1, 5]);

    // Nor does it follow where its original goes meanwhile.
    let fork_too = call!(client, ForkChat(branch(None))).unwrap().pane;
    holds(&server, fork_too, &[1, 4, 6]);
    server.stop();
    server.start();
    client = server.connect();
    edit(&mut client, pane, first, &turn(7));
    server.stop();
    server.start();
    client = server.connect();
    holds(&server, pane, &[7]);
    holds(&server, fork, &[1, 5]);
    holds(&server, fork_too, &[1, 4, 6]);
    says(&mut client, fork_too, 8);
    holds(&server, fork_too, &[1, 4, 6, 8]);
}
