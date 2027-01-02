//! `condr agent` with a Chat (ADR 0115), against a Server played here: what each command
//! asks, and what it prints of the answers.
#![cfg(unix)]

use condr_core::chat::{
    AllowRule, Entry, EntryContent, EntryId, EntryStatus, MessagePart, OptionMeaning, Origin,
    PauseReason, RequestAnswer, RequestContent, RequestKind, RequestOption, RequestState,
    RuleReach, RunningStep, Sender, SenderKind, ToolCategory, ToolDiff, Turn, TurnId, TurnOutcome,
    UserMessage,
};
use condr_core::protocol::{
    AgentCall, AgentChat, AgentInfo, AgentRequest, Caller, ChatActor, ChatCall, ChatPlace,
    ChatRequest, ChatRequestPart, ChatSent, ChatStepRef, ChatTurns, ChatWaited, ClientHandshake,
    ClientMessage, Conversations, Failure, PastConversation, ReplySink, Request, RuntimeEpoch,
    ServerId, ServerMessage, SessionId, SessionOverview, Welcome, Written, encode_chat_request,
    kind, read_message, write_message,
};
use condr_core::{
    AgentKind, AgentSnapshot, AgentState, ChatContent, DiffHunk, DiffLine, DiffLineKind,
    GitChangeStatus, GitDiffStat, PaneContent, PaneId, Session, SplitDirection,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::os::unix::net::{UnixListener, UnixStream};
use std::process::Command;
use std::sync::{Arc, LazyLock, Mutex};
use std::thread;

mod common;
use common::unique_suffix;

/// The Pane of an Agent in a terminal, which runs the commands unless a test says otherwise.
const TERMINAL: PaneId = PaneId::from_u64(3);
/// The Pane of the Chat, whose Agent is named `dev`.
const CHAT: PaneId = PaneId::from_u64(4);

struct Wire(Mutex<UnixStream>);

impl ReplySink for Wire {
    fn send(&self, message: ServerMessage) -> bool {
        write_message(&mut *self.0.lock().unwrap(), &message).is_err()
    }

    fn send_then(&self, message: ServerMessage, written: Written) -> bool {
        let failed = self.send(message);
        written();
        failed
    }
}

/// What a command printed, and all it asked the Server.
struct Played {
    code: Option<i32>,
    printed: Value,
    asked: Vec<Request>,
}

impl Played {
    fn error(&self) -> &str {
        assert_eq!(self.code, Some(1), "{}", self.printed);
        self.printed["error"]["code"].as_str().unwrap()
    }

    /// The Calls about Chats, without the ones that find an Agent.
    fn chat(&self) -> Vec<&ChatRequest> {
        self.asked
            .iter()
            .filter_map(|request| match request {
                Request::Chat(request) => Some(request),
                _ => None,
            })
            .collect()
    }
}

fn agent(pane: PaneId, state: AgentState) -> AgentInfo {
    let chat = pane == CHAT;
    AgentInfo {
        pane_id: pane,
        name: Some(if chat { "dev" } else { "worker" }.into()),
        agent: AgentSnapshot {
            session_id: None,
            kind: AgentKind::Claude,
            state,
            detail: (state == AgentState::Error).then(|| "not signed in".into()),
        },
        launch_pending: false,
        chat: chat.then_some(AgentChat {
            queued: 2,
            paused: Some(PauseReason::ServerRestarted),
            subagents: vec![RunningStep::new(
                EntryId::new("toolu_1"),
                "Check the viewers",
            )],
            background: vec![RunningStep {
                stopping: true,
                ..RunningStep::new(EntryId::new("toolu_2"), "npm run dev")
            }],
        }),
    }
}

/// The one Session of every test, since a process hands out each ID once: Workspace 1, Tab 2
/// and the two Panes.
static SESSION: LazyLock<Session> = LazyLock::new(|| {
    let mut session = Session::new();
    session.create_workspace("/src/condr".into()).unwrap();
    let chat = session
        .split_pane(TERMINAL, SplitDirection::Horizontal, 0.5)
        .unwrap();
    assert_eq!(chat, CHAT);
    let content = ChatContent::new(AgentKind::Claude, "/src/condr".into());
    assert!(session.set_pane_content(chat, PaneContent::Chat(content)));
    session
});

/// Runs `condr <args>` in Pane `caller` against a Server that answers what is about Chats
/// with `chat`; an Agent waited for has `settled`. An `older` one names no Chat's method.
fn play(
    args: &[&str],
    caller: PaneId,
    (older, settled): (bool, AgentState),
    mut chat: impl FnMut(ChatCall) + Send + 'static,
) -> Played {
    let socket = std::env::temp_dir().join(format!("condr-chat-{}.sock", unique_suffix()));
    let listener = UnixListener::bind(&socket).unwrap();
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let _: ClientHandshake = read_message(&mut stream).unwrap();
        let (server_id, session_id) = (ServerId(1), SessionId(1));
        let mut welcome = Welcome::new(server_id, session_id, None, "played".into());
        if older {
            welcome.methods.retain(|m| !m.contains("ChatService"));
        }
        write_message(&mut stream, &welcome).unwrap();
        let sink = Arc::new(Wire(Mutex::new(stream.try_clone().unwrap())));
        let mut asked = Vec::new();
        while let Ok(message) = read_message::<_, ClientMessage>(&mut stream) {
            let call = match message {
                ClientMessage::Call(call) => call,
                ClientMessage::OverviewRequest { .. } => {
                    sink.send(ServerMessage::Overview(SessionOverview {
                        server_id,
                        runtime_epoch: RuntimeEpoch(1),
                        session_id,
                        sequence: 0,
                        snapshot: SESSION.snapshot(),
                        terminals: Vec::new(),
                        agents: Vec::new(),
                        zoomed_panes: Vec::new(),
                    }));
                    sink.send(ServerMessage::OverviewTerminals {
                        server_id,
                        session_id,
                        terminals: Vec::new(),
                    });
                    continue;
                }
                _ => break,
            };
            asked.push(call.request.clone());
            let inbound = call.inbound(sink.clone());
            match inbound.request {
                Request::Chat(request) => chat(request.into_call(inbound.responder)),
                Request::Agent(request) => match request.into_call(inbound.responder) {
                    AgentCall::ListAgents((), respond) => {
                        let mut agents = vec![agent(TERMINAL, AgentState::Idle)];
                        // To a Server without Chats the Pane is a kind it does not know.
                        agents.extend((!older).then(|| agent(CHAT, AgentState::Idle)));
                        respond.ok(agents);
                    }
                    AgentCall::StartAgent(start, respond) => {
                        respond.ok(agent(start.pane_id, settled));
                    }
                    AgentCall::PromptAgent(_, respond) => {
                        respond.ok(agent(TERMINAL, settled));
                    }
                    AgentCall::WaitAgent(wait, respond) => {
                        let pane = PaneId::from_u64(wait.target.parse().unwrap());
                        respond.ok(agent(pane, settled));
                    }
                    _ => unreachable!("no test asks it"),
                },
                _ => {
                    inbound.responder.fail(Failure::unsupported());
                }
            }
        }
        asked
    });
    let output = Command::new(env!("CARGO_BIN_EXE_condr"))
        .args(args)
        .env("CONDR_SOCKET_PATH", &socket)
        .env("CONDR_PANE_ID", caller.as_u64().to_string())
        .env_remove("CONDR_DEVICE")
        .output()
        .unwrap();
    let asked = server.join().unwrap();
    std::fs::remove_file(&socket).unwrap();
    let printed = if output.status.success() {
        &output.stdout
    } else {
        &output.stderr
    };
    Played {
        code: output.status.code(),
        printed: serde_json::from_slice(printed)
            .unwrap_or_else(|_| panic!("{args:?}: {}", String::from_utf8_lossy(printed))),
        asked,
    }
}

const HERE: (bool, AgentState) = (false, AgentState::Idle);
const OLDER: (bool, AgentState) = (true, AgentState::Idle);

fn ask(args: &[&str], chat: impl FnMut(ChatCall) + Send + 'static) -> Played {
    play(args, TERMINAL, HERE, chat)
}

fn none(_: ChatCall) {
    unreachable!("nothing about Chats is asked");
}

fn by() -> Caller {
    Caller {
        pane: Some(TERMINAL),
        origin: Origin::Cli,
    }
}

fn turn(outcome: TurnOutcome) -> Turn {
    Turn {
        id: TurnId::new("t1"),
        message: None,
        sender: Some(Sender::user(Origin::Desktop)),
        started_at: Some(1_000),
        ended_at: Some(4_000),
        outcome,
        detail: None,
        cut_by_restart: false,
    }
}

fn entry(id: &str, content: EntryContent) -> Entry {
    Entry {
        id: EntryId::new(id),
        order: 0,
        turn: Some(TurnId::new("t1")),
        parent: None,
        at: Some(2_000),
        ended_at: None,
        status: EntryStatus::Completed,
        summary: "one line".into(),
        cut: None,
        content,
    }
}

fn permission(input: &str) -> RequestContent {
    RequestContent {
        kind: RequestKind::Permission {
            category: ToolCategory::Edit,
            tool: "Edit".into(),
            title: "src/lib.rs".into(),
            reason: None,
            input: input.into(),
            diffs: vec![ToolDiff {
                path: "src/lib.rs".into(),
                old_path: None,
                status: GitChangeStatus::Modified,
                stat: GitDiffStat {
                    added: 1,
                    deleted: 1,
                },
                hunks: vec![DiffHunk {
                    old_start: 3,
                    old_lines: 1,
                    new_start: 3,
                    new_lines: 1,
                    lines: [(DiffLineKind::Removed, "old"), (DiffLineKind::Added, "new")]
                        .map(|(kind, text)| DiffLine {
                            kind,
                            old_number: None,
                            new_number: None,
                            text: text.into(),
                        })
                        .into(),
                }],
            }],
            call: Some(EntryId::new("e1")),
        },
        options: vec![RequestOption {
            id: "always".into(),
            meaning: OptionMeaning::AllowAlways,
            label: None,
            rule: Some(AllowRule {
                text: "Edit(src/**)".into(),
                reach: RuleReach::SharedFolder,
                in_terminal: true,
            }),
        }],
        blocking: true,
        state: RequestState::Waiting,
    }
}

#[test]
fn a_prompt_to_a_chat_is_a_message_from_the_calling_pane() {
    let played = ask(&["agent", "prompt", "dev", "Check\nit"], |call| {
        let ChatCall::SendChatMessage(_, respond) = call else {
            unreachable!()
        };
        respond.ok(ChatSent::Queued { ahead: 2 });
    });
    let [ChatRequest::SendChatMessage(send)] = played.chat()[..] else {
        panic!("{:?}", played.asked);
    };
    assert_eq!((send.pane, send.steer, send.by), (CHAT, false, by()));
    assert_eq!(send.parts, [MessagePart::Text("Check\nit".into())]);
    assert_eq!(played.printed["message_id"], send.id.to_string());
    assert_eq!(played.printed["status"], "queued");
    assert_eq!(played.printed["ahead"], 2);
    assert_eq!(played.printed["agent"]["name"], "dev");
    assert_eq!(
        played.printed["agent"]["chat"],
        json!({ "queued": 2, "paused": "server_restarted" })
    );

    let played = ask(&["agent", "prompt", "4", "Now", "--steer"], |call| {
        let ChatCall::SendChatMessage(send, respond) = call else {
            unreachable!()
        };
        assert!(send.steer);
        respond.ok(ChatSent::Delivered);
    });
    assert_eq!(played.printed["status"], "delivered");
    // Only a Chat's Turn can be steered.
    let played = ask(&["agent", "prompt", "worker", "Now", "--steer"], none);
    assert_eq!(played.error(), "agent_not_chat");
    let played = ask(
        &["agent", "prompt", "worker", "Now", "--replace", "m1"],
        none,
    );
    assert_eq!(played.error(), "agent_not_chat");
    // An Agent in a terminal is prompted as before.
    let played = ask(&["agent", "prompt", "worker", "Go", "--wait"], none);
    assert_eq!(played.printed["agent"]["chat"], Value::Null);
    let Some(Request::Agent(AgentRequest::PromptAgent(prompt))) = played.asked.last() else {
        panic!("{:?}", played.asked);
    };
    assert_eq!(
        (prompt.target.as_str(), prompt.timeout_ms),
        ("worker", 120_000)
    );
}

#[test]
fn a_message_takes_anothers_place_and_a_chat_is_forked() {
    let args = ["agent", "prompt", "dev", "Now", "--replace", "m1"];
    let sent = |args: &[&str]| {
        let played = ask(args, |call| {
            let ChatCall::SendChatMessage(_, respond) = call else {
                unreachable!()
            };
            respond.ok(ChatSent::Queued { ahead: 0 });
        });
        let [ChatRequest::SendChatMessage(send)] = played.chat()[..] else {
            panic!("{:?}", played.asked);
        };
        (send.replaces.clone(), send.end_others)
    };
    let replaced = Some(EntryId::new("m1"));
    assert_eq!(sent(&args), (replaced.clone(), false));
    let ends = [&args[..], &["--end-processes"]].concat();
    assert_eq!(sent(&ends), (replaced, true));

    let forked = |args: &[&str]| {
        let played = ask(args, |call| {
            let ChatCall::ForkChat(_, respond) = call else {
                unreachable!()
            };
            respond.ok(condr_core::protocol::ChatOpened {
                workspace: condr_core::WorkspaceId::from_u64(1),
                tab: condr_core::TabId::from_u64(2),
                pane: PaneId::from_u64(9),
                already_open: false,
            });
        });
        assert_eq!(played.printed, json!({ "pane_id": 9 }));
        let [ChatRequest::ForkChat(fork)] = played.chat()[..] else {
            panic!("{:?}", played.asked);
        };
        assert_eq!((fork.pane, fork.by), (CHAT, by()));
        fork.turn.as_ref().map(|turn| turn.as_str().to_owned())
    };
    assert_eq!(forked(&["agent", "fork", "dev"]), None);
    let through = ["agent", "fork", "dev", "--through", "t1"];
    assert_eq!(forked(&through).as_deref(), Some("t1"));
}

/// The Server refuses such a wait only once the message has gone.
#[test]
fn a_prompt_whose_wait_is_too_long_is_never_sent() {
    let output = Command::new(env!("CARGO_BIN_EXE_condr"))
        .args(["agent", "prompt", "dev", "Go", "--wait"])
        .args(["--timeout", "300001"])
        .env("CONDR_SOCKET_PATH", "/nonexistent/condr.sock")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(2));
    let said = String::from_utf8_lossy(&output.stderr);
    assert!(said.contains("300000"), "{said}");
}

/// `--wait` returns the message's own Turn, not the Agent's state.
#[test]
fn a_prompt_that_waits_prints_what_came_of_its_message() {
    let wait = |waited: ChatWaited| {
        ask(
            &["agent", "prompt", "dev", "Go", "--wait", "--timeout", "9"],
            move |call| match call {
                ChatCall::SendChatMessage(_, respond) => {
                    respond.ok(ChatSent::Queued { ahead: 1 });
                }
                ChatCall::WaitForChatMessage(wait, respond) => {
                    assert_eq!((wait.pane, wait.timeout_ms), (CHAT, 9));
                    assert_eq!(wait.caller, Some(TERMINAL));
                    respond.ok(waited.clone());
                }
                ChatCall::GetChatRequest(part, respond) => {
                    // It comes in parts of a thousand bytes.
                    let whole = encode_chat_request(&permission(&"x".repeat(2_500)));
                    let from = part.offset as usize;
                    respond.ok(ChatRequestPart {
                        total: whole.len() as u64,
                        data: whole[from..whole.len().min(from + 1_000)].to_vec(),
                    });
                }
                _ => unreachable!(),
            },
        )
        .printed
    };
    let ended = wait(ChatWaited::Ended {
        turn: turn(TurnOutcome::Completed),
        answer: Some("Done.".into()),
    });
    assert_eq!(ended["outcome"], "completed");
    assert_eq!(
        (&ended["status"], &ended["answer"]),
        (&json!("delivered"), &json!("Done."))
    );

    let timeout = wait(ChatWaited::TimedOut { queued: true });
    assert_eq!(
        (&timeout["outcome"], &timeout["status"]),
        (&json!("timeout"), &json!("queued"))
    );
    assert!(timeout["message_id"].is_string());

    let mut request = entry("r1", EntryContent::Request(permission("xxx")));
    request.cut = Some(2_500);
    let blocked = wait(ChatWaited::Blocked {
        requests: vec![request],
    });
    assert_eq!(blocked["outcome"], "blocked");
    let request = &blocked["requests"][0];
    assert_eq!(request["input"].as_str().unwrap().len(), 2_500);
    assert_eq!(
        (&request["id"], &request["pane_id"]),
        (&json!("r1"), &json!(4))
    );
    assert_eq!(request["cut"], Value::Null);
}

#[test]
fn an_agent_may_prompt_its_own_chat_and_never_wait_for_it() {
    for args in [
        &["agent", "prompt", "dev", "Later", "--wait"][..],
        &["agent", "wait", "4"],
    ] {
        let played = play(args, CHAT, HERE, none);
        assert_eq!(played.error(), "waits_for_itself", "{args:?}");
    }
    let played = play(&["agent", "prompt", "dev", "Later"], CHAT, HERE, |call| {
        let ChatCall::SendChatMessage(send, respond) = call else {
            unreachable!()
        };
        assert_eq!(send.by.pane, Some(CHAT));
        respond.ok(ChatSent::Queued { ahead: 0 });
    });
    assert_eq!(played.printed["status"], "queued");
}

#[test]
fn a_chat_is_read_by_turns_and_its_requests_are_printed_whole() {
    let played = ask(&["agent", "read", "dev", "--turns", "3"], |call| {
        let ChatCall::GetChatTurns(read, respond) = call else {
            unreachable!()
        };
        assert_eq!((read.pane, read.turns), (CHAT, 3));
        let user = UserMessage {
            id: None,
            sender: Some(Sender {
                kind: SenderKind::TeamMember,
                name: Some("reviewer-1".into()),
                origin: Origin::Server,
            }),
            parts: vec![MessagePart::Text("Hi".into())],
            steered: false,
            unconfirmed: false,
        };
        respond.ok(ChatTurns {
            turns: vec![(
                turn(TurnOutcome::Lost),
                vec![
                    entry("u1", EntryContent::User(user)),
                    entry(
                        "a1",
                        EntryContent::Answer {
                            text: "Hello".into(),
                        },
                    ),
                    entry(
                        "n1",
                        EntryContent::Unknown {
                            kind: "new_thing".into(),
                        },
                    ),
                ],
            )],
            cut: true,
        });
    });
    let turn = &played.printed["turns"][0];
    assert_eq!(
        (&turn["outcome"], &played.printed["cut"]),
        (&json!("lost"), &json!(true))
    );
    let [user, answer, unknown] = &turn["entries"].as_array().unwrap()[..] else {
        panic!("{turn}");
    };
    assert_eq!(
        (&user["type"], &user["text"]),
        (&json!("user"), &json!("Hi"))
    );
    assert_eq!(
        user["from"],
        json!({ "kind": "team_member", "name": "reviewer-1", "origin": "server" })
    );
    assert_eq!(
        (&answer["type"], &answer["text"]),
        (&json!("answer"), &json!("Hello"))
    );
    // Shown, with the line that says what it was.
    assert_eq!(
        (&unknown["type"], &unknown["kind"]),
        (&json!("unknown"), &json!("new_thing"))
    );
    assert_eq!(unknown["summary"], "one line");

    let requests = |args: &[&str], pane| {
        ask(args, move |call| {
            let ChatCall::ListChatRequests(query, respond) = call else {
                unreachable!()
            };
            assert_eq!(query.pane, pane);
            let request = entry("r1", EntryContent::Request(permission("{}")));
            respond.ok(vec![(CHAT, request)]);
        })
        .printed
    };
    let all = requests(&["agent", "requests"], None);
    assert_eq!(all, requests(&["agent", "requests", "dev"], Some(CHAT)));
    let request = &all["requests"][0];
    assert_eq!(
        (&request["type"], &request["state"]),
        (&json!("permission"), &json!("waiting"))
    );
    assert_eq!(
        request["diffs"][0]["patch"],
        "@@ -3,1 +3,1 @@\n-old\n+new\n"
    );
    assert_eq!(
        request["options"],
        json!([{ "id": "always", "meaning": "allow_always", "label": null, "rule": {
            "text": "Edit(src/**)", "reach": "shared_folder", "in_terminal": true,
        }}])
    );
}

#[test]
fn an_answer_names_its_request_and_who_gave_it() {
    let answers = |pairs: &[(&str, &[&str])]| {
        RequestAnswer::Answers(
            pairs
                .iter()
                .map(|(question, values)| {
                    let values = values.iter().map(|value| (*value).to_owned()).collect();
                    ((*question).to_owned(), values)
                })
                .collect::<BTreeMap<_, _>>(),
        )
    };
    let deny = |reason: Option<&str>| RequestAnswer::Deny {
        reason: reason.map(Into::into),
    };
    for (flags, expected) in [
        (&["--allow"][..], RequestAnswer::Allow),
        (&["--deny"], deny(None)),
        (&["--deny", "--reason", "too wide"], deny(Some("too wide"))),
        (
            &["--option", "always"],
            RequestAnswer::Option {
                id: "always".into(),
                reason: None,
            },
        ),
        (
            &["--answers", r#"{"a": ["x", "y"], "b": "z"}"#],
            answers(&[("a", &["x", "y"]), ("b", &["z"])]),
        ),
    ] {
        let args = [&["agent", "answer", "dev", "r1"], flags].concat();
        let played = ask(&args, move |call| {
            let ChatCall::AnswerChatRequest(answer, respond) = call else {
                unreachable!()
            };
            assert_eq!((answer.pane, answer.request.as_str()), (CHAT, "r1"));
            assert_eq!((&answer.answer, answer.by), (&expected, by()));
            respond.ok(());
        });
        assert_eq!(played.printed, json!({ "ok": true }), "{flags:?}");
    }
    let args = ["agent", "answer", "dev", "r1", "--answers", "[1]"];
    assert_eq!(ask(&args, none).error(), "invalid_answers");
    // Someone was first.
    let played = ask(&["agent", "answer", "dev", "r1", "--allow"], |call| {
        let ChatCall::AnswerChatRequest(_, respond) = call else {
            unreachable!()
        };
        respond.fail(Failure::new(kind::REQUEST_CLOSED, "answered by dev-1"));
    });
    assert_eq!(played.error(), "request_closed");
}

#[test]
fn what_runs_beside_a_conversation_is_listed_and_stopped() {
    let listed = ask(&["agent", "background", "dev"], none);
    assert_eq!(
        listed.printed,
        json!({
            "subagents": [{ "id": "toolu_1", "title": "Check the viewers", "stopping": false }],
            "background": [{ "id": "toolu_2", "title": "npm run dev", "stopping": true }],
        })
    );
    let stop = |outcome: Result<(), Failure>| {
        ask(&["agent", "stop", "dev", "toolu_2"], move |call| {
            let ChatCall::StopChatStep(_, respond) = call else {
                unreachable!()
            };
            respond.answer(outcome.clone());
        })
    };
    let stopped = stop(Ok(()));
    assert_eq!(stopped.printed, json!({ "ok": true }));
    let asked = ChatRequest::StopChatStep(ChatStepRef {
        pane: CHAT,
        entry: EntryId::new("toolu_2"),
        by: by(),
    });
    assert_eq!(stopped.chat(), [&asked]);
    let refused = stop(Err(Failure::new(kind::NOT_STOPPED, "it did not end")));
    assert_eq!(refused.error(), "not_stopped");
}

#[test]
fn a_chat_is_interrupted_continued_and_changed() {
    let actor = ChatActor {
        pane: CHAT,
        by: by(),
    };
    let done = |args: &[&str]| {
        let played = ask(args, |call| {
            match call {
                ChatCall::InterruptChat(_, respond)
                | ChatCall::ContinueChat(_, respond)
                | ChatCall::TrustChatFolder(_, respond) => respond.ok(()),
                ChatCall::SetChat(_, respond) => respond.ok(()),
                _ => unreachable!(),
            };
        });
        assert_eq!(played.printed, json!({ "ok": true }));
        played.chat()[0].clone()
    };
    assert_eq!(
        done(&["agent", "interrupt", "dev"]),
        ChatRequest::InterruptChat(actor)
    );
    assert_eq!(
        done(&["agent", "continue", "dev"]),
        ChatRequest::ContinueChat(actor)
    );
    assert_eq!(
        done(&["agent", "trust", "dev"]),
        ChatRequest::TrustChatFolder(actor)
    );
    let ChatRequest::SetChat(change) =
        done(&["agent", "set", "dev", "--model", "opus", "--effort", "high"])
    else {
        panic!("a change");
    };
    assert_eq!(
        (
            change.mode,
            change.model.as_deref(),
            change.effort.as_deref()
        ),
        (None, Some("opus"), Some("high"))
    );
    let ChatRequest::SetChat(change) =
        done(&["agent", "set", "dev", "--fast", "on", "--ultracode", "off"])
    else {
        panic!("a change");
    };
    assert_eq!(
        (change.speed.as_deref(), change.ultracode, change.effort),
        (Some("fast"), Some(false), None)
    );
}

#[test]
fn a_chat_starts_in_the_place_of_an_idle_shell() {
    let args = [
        "agent", "start", "dev", "--kind", "claude", "--pane", "4", "--chat",
    ];
    let opened = condr_core::protocol::ChatOpened {
        workspace: condr_core::WorkspaceId::from_u64(1),
        tab: condr_core::TabId::from_u64(1),
        pane: CHAT,
        already_open: false,
    };
    let mut starting = true;
    let more = ["--trust-folder", "--resume", "abc", "--here"];
    let played = ask(&[&args[..], &more].concat(), move |call| {
        let ChatCall::OpenChat(_, respond) = call else {
            unreachable!()
        };
        // Its shell is not at the prompt yet, which passes.
        if std::mem::take(&mut starting) {
            respond.fail(Failure::new(kind::PANE_BUSY, "the shell starts"));
        } else {
            respond.ok(opened);
        }
    });
    assert_eq!(played.printed["agent"]["name"], "dev");
    let [_, ChatRequest::OpenChat(open)] = played.chat()[..] else {
        panic!("{:?}", played.asked);
    };
    assert_eq!(open.place, ChatPlace::InsteadOf(CHAT));
    assert_eq!((open.name.as_deref(), open.by), (Some("dev"), by()));
    assert_eq!(open.conversation.as_deref(), Some("abc"));
    assert!(open.trust_folder && open.here);

    let played = ask(&args, |call| {
        let ChatCall::OpenChat(open, respond) = call else {
            unreachable!()
        };
        assert!(!open.trust_folder);
        respond.fail(Failure::new(kind::FOLDER_NOT_TRUSTED, "trust it first"));
    });
    assert_eq!(played.error(), "folder_not_trusted");

    // One whose CLI does not come up is no Agent to prompt.
    let played = play(&args, TERMINAL, (false, AgentState::Error), move |call| {
        let ChatCall::OpenChat(_, respond) = call else {
            unreachable!()
        };
        respond.ok(opened);
    });
    assert_eq!(played.error(), "agent_not_ready");
    assert_eq!(played.printed["error"]["message"], "not signed in");

    // Without --chat the conversation goes on in the terminal.
    let args = [
        "agent", "start", "w", "--kind", "codex", "--pane", "3", "--resume", "abc",
    ];
    let played = ask(&args, none);
    let Some(Request::Agent(AgentRequest::StartAgent(start))) = played.asked.last() else {
        panic!("{:?}", played.asked);
    };
    assert_eq!(
        (start.conversation.as_deref(), start.here),
        (Some("abc"), false)
    );
}

#[test]
fn past_conversations_are_listed_to_the_last_one() {
    let page = |id: &str, next: Option<&str>| Conversations {
        conversations: vec![PastConversation {
            agent: AgentKind::Codex,
            session_id: id.into(),
            title: "Fix it".into(),
            folder: "/src/condr".into(),
            folder_missing: false,
            branch: None,
            updated_at: 5,
            pane: Some(CHAT),
        }],
        next: next.map(Into::into),
        failures: vec![(AgentKind::Claude, "unreadable".into())],
    };
    let args = ["agent", "sessions", "--kind", "codex", "--search", "fix"];
    let played = ask(&args, move |call| {
        let ChatCall::ListConversations(query, respond) = call else {
            unreachable!()
        };
        assert_eq!(query.agent, Some(AgentKind::Codex));
        assert_eq!(query.search.as_deref(), Some("fix"));
        // The calling Pane's Workspace.
        assert_eq!(query.workspace.map(|id| id.as_u64()), Some(1));
        respond.ok(match query.after.as_deref() {
            None => page("one", Some("more")),
            Some("more") => page("two", None),
            _ => unreachable!(),
        });
    });
    let sessions = played.printed["sessions"].as_array().unwrap();
    let ids: Vec<_> = sessions.iter().map(|s| &s["session_id"]).collect();
    assert_eq!(ids, ["one", "two"]);
    assert_eq!(
        (&sessions[0]["agent"], &sessions[0]["pane_id"]),
        (&json!("codex"), &json!(4))
    );
    // One CLI's failure leaves the other's list.
    assert_eq!(
        played.printed["failures"],
        json!([{ "agent": "claude", "message": "unreadable" }])
    );
    let played = ask(&["agent", "sessions", "--all"], |call| {
        let ChatCall::ListConversations(query, respond) = call else {
            unreachable!()
        };
        assert_eq!(query.workspace, None);
        respond.ok(Conversations::default());
    });
    assert_eq!(played.printed["sessions"], json!([]));
}

/// The commands only a Chat takes, on `target`.
fn only_chats(target: &str) -> [Vec<&str>; 10] {
    [
        vec!["agent", "fork", target],
        vec!["agent", "read", target],
        vec!["agent", "requests", target],
        vec!["agent", "answer", target, "r1", "--allow"],
        vec!["agent", "interrupt", target],
        vec!["agent", "background", target],
        vec!["agent", "stop", target, "toolu_2"],
        vec!["agent", "continue", target],
        vec!["agent", "trust", target],
        vec!["agent", "set", target, "--mode", "plan"],
    ]
}

#[test]
fn a_command_for_the_other_kind_of_pane_says_so() {
    for args in only_chats("worker") {
        assert_eq!(ask(&args, none).error(), "agent_not_chat", "{args:?}");
    }
    assert_eq!(
        ask(&["agent", "read", "nobody"], none).error(),
        "agent_not_found"
    );
    for (args, instead) in [
        (&["pane", "read", "4"][..], "condr agent read 4"),
        (&["pane", "send-text", "4", "x"], "condr agent prompt 4"),
        (&["pane", "send-keys", "4", "enter"], "condr agent prompt 4"),
        (&["pane", "run", "4", "ls"], "condr agent prompt 4"),
    ] {
        let played = ask(args, none);
        assert_eq!(played.error(), "pane_not_terminal", "{args:?}");
        let message = played.printed["error"]["message"].as_str().unwrap();
        assert!(message.contains(instead), "{message}");
    }
}

/// An older Server would drop the word it does not know and start a terminal's Agent, so it
/// is never asked for a Chat; what it can do goes on as before.
#[test]
fn a_server_without_chats_is_never_asked_for_one() {
    let mut commands = only_chats("worker").to_vec();
    let start = ["agent", "start", "dev", "--kind", "claude", "--pane", "3"];
    commands.extend([
        vec!["agent", "requests"],
        vec!["agent", "sessions", "--all"],
        vec!["agent", "prompt", "worker", "Go", "--steer"],
        vec!["agent", "prompt", "worker", "Go", "--replace", "m1"],
        [&start[..], &["--chat"]].concat(),
        [&start[..], &["--resume", "abc"]].concat(),
        vec![
            "task",
            "start",
            "019b4ad3-9b5c-7000-8000-000000000001",
            "--kind",
            "claude",
            "--chat",
        ],
        vec![
            "worktree",
            "create",
            "x",
            "--agent",
            "claude",
            "--chat",
            "--trust-folder",
        ],
    ]);
    for args in commands {
        let played = play(&args, TERMINAL, OLDER, none);
        assert_eq!(played.error(), "feature_unavailable", "{args:?}");
        assert!(played.asked.is_empty(), "{args:?} asked {:?}", played.asked);
    }
    let played = play(&["agent", "prompt", "worker", "Go"], TERMINAL, OLDER, none);
    assert_eq!(played.printed["agent"]["name"], "worker");
}
