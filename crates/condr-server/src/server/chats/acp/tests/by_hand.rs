//! What no recording has: what the recorded Agents leave out of the protocol, older and
//! newer ones, odd orders and refusals.

use super::*;
use condr_core::chat::{
    ChatProblemKind, ContextUse, EntryContent, EntryId, EntryStatus, Marker, MarkerKind,
    MessagePart, OptionMeaning, QuestionFormat, RequestKind, TodoStatus, plain_text,
};
use std::collections::BTreeMap;

const MAIN: &str = "main";

fn agent(kind: AgentKind, which: Which, load: bool) -> Chat {
    Chat::new(live(kind, which, load))
}

/// A Chat ready for its first message, whose Agent opened the conversation with `opened`.
fn started(kind: AgentKind, mut opened: Value) -> Chat {
    let mut chat = agent(kind, Which::New("ours".into()), false);
    chat.reply("initialize", hello(json!({})));
    opened["sessionId"] = MAIN.into();
    chat.reply("session/new", opened);
    chat.settle();
    assert!(chat.ready);
    chat
}

fn plain() -> Chat {
    started(AgentKind::OpenCode, json!({}))
}

impl Chat {
    /// An update as the protocol has it.
    fn told(&mut self, session: &str, update: Value) {
        let params = json!({ "sessionId": session, "update": update });
        let read = serde_json::from_value::<acp::SessionNotification>(params.clone());
        let read = serde_json::to_value(read.unwrap()).unwrap();
        assert!(is_within(&params, &read), "{params} is read as {read}");
        self.update(params);
    }

    /// One it may not have.
    fn update(&mut self, params: Value) {
        self.receive(json!({ "jsonrpc": "2.0", "method": "session/update", "params": params }));
    }

    fn says(&mut self, session: &str, said: &str) {
        let content = json!({ "type": "text", "text": said });
        self.told(
            session,
            json!({ "sessionUpdate": "agent_message_chunk", "content": content }),
        );
    }

    /// The Agent asks, with the id `rpc`.
    fn asks(&mut self, rpc: &str, method: &str, params: Value) {
        self.receive(json!({ "jsonrpc": "2.0", "id": rpc, "method": method, "params": params }));
    }

    fn asks_permission(&mut self, rpc: &str, session: &str, call: Value) {
        let option = |id: &str, kind: &str| json!({ "optionId": id, "name": id, "kind": kind });
        let options = [
            option("yes", "allow_once"),
            option("always", "allow_always"),
            option("no", "reject_once"),
        ];
        let params = json!({ "sessionId": session, "toolCall": call, "options": options });
        self.asks(rpc, "session/request_permission", params);
    }

    /// The prompt under way returns.
    fn returns(&mut self, reason: &str) -> Value {
        self.reply("session/prompt", json!({ "stopReason": reason }))
    }

    fn lines_shown(&self) -> Vec<String> {
        self.shown().lines().map(str::to_owned).collect()
    }
}

fn texts(params: &Value) -> Vec<&str> {
    let prompt = params["prompt"].as_array().unwrap().iter();
    prompt.map(|part| part["text"].as_str().unwrap()).collect()
}

// The start.

#[test]
fn another_version_of_the_protocol_or_too_old_a_cli_is_no_start() {
    let kind = |answer: Value| {
        let mut chat = agent(AgentKind::OpenCode, Which::New("ours".into()), false);
        chat.reply("initialize", answer);
        chat.problem.take().map(|problem| {
            let found = problem.found.unwrap_or_default();
            (problem.kind, found, problem.needed.unwrap_or_default())
        })
    };
    let with = |version: &str| {
        let mut answer = hello(json!({}));
        answer["agentInfo"] = json!({ "name": "it", "version": version });
        answer
    };
    let failed = (ChatProblemKind::StartFailed, String::new(), String::new());
    let newer = json!({ "protocolVersion": 2, "agentCapabilities": {} });
    assert_eq!(kind(newer), Some(failed));
    let too_old = (ChatProblemKind::TooOld, "2.6.6".into(), "2.6.7".into());
    assert_eq!(kind(with("2.6.6")), Some(too_old));
    for good in ["2.6.7", "10.0.0-beta.1", "local"] {
        assert_eq!(kind(with(good)), None, "{good}");
    }

    // Antigravity 1.3.5, from before it had `acp`, ends at once.
    let mut chat = agent(AgentKind::Antigravity, Which::New("ours".into()), true);
    let said = "Error: unexpected argument \"acp\".\nPrompts are read only from -p/--print.\n";
    let problem = chat.adapter.ended(said).unwrap();
    assert_eq!(problem.kind, ChatProblemKind::TooOld);
    assert_eq!(problem.needed.as_deref(), Some("1.6.4"));
    assert_eq!(chat.adapter.ended("Killed: 9"), None);
}

#[test]
fn a_conversation_the_agent_cannot_tell_again_goes_on_all_the_same() {
    let which = || Which::Resume(MAIN.into());
    // It resumes and cannot load.
    let mut chat = agent(AgentKind::OpenCode, which(), true);
    let resumes = json!({ "sessionCapabilities": { "resume": {} } });
    chat.reply("initialize", hello(resumes));
    assert!(chat.loaded && !chat.ready);
    chat.reply("session/resume", json!({}));
    assert!(chat.ready);
    let said = [
        "-- outside any Turn",
        "marker Notice: It cannot show what was said before.",
    ];
    assert_eq!(chat.lines_shown(), said);

    // It loads and cannot resume, so what it tells again is known already.
    let mut chat = agent(AgentKind::OpenCode, which(), false);
    chat.reply("initialize", hello(json!({ "loadSession": true })));
    chat.says(MAIN, "From before.");
    chat.told(
        MAIN,
        json!({ "sessionUpdate": "session_info_update", "title": "Its title" }),
    );
    chat.reply("session/load", json!({}));
    assert!(chat.ready && chat.lines_shown().is_empty());
    assert_eq!(chat.title.as_deref(), Some("Its title"));
    chat.say("go");
    chat.says(MAIN, "On.");
    chat.returns("end_turn");
    let shown = ["-- Completed", "user says: go", "answer: On."];
    assert_eq!(chat.lines_shown(), shown);
}

// Settings.

#[test]
fn the_older_modes_and_models_are_settings_too() {
    let opened = json!({
        "modes": {
            "currentModeId": "ask",
            "availableModes": [{ "id": "ask", "name": "Ask" }, { "id": "code", "name": "Code" }],
        },
        "models": {
            "currentModelId": "small",
            "availableModels": [
                { "modelId": "small", "name": "Small" },
                { "modelId": "big", "name": "Big", "description": "Slower" },
            ],
        },
    });
    let mut chat = started(AgentKind::OpenCode, opened);
    let modes: Vec<_> = chat.offer.modes.iter().map(|mode| &*mode.label).collect();
    assert_eq!(modes, ["Ask", "Code"]);
    assert_eq!(chat.offer.models[1].description.as_deref(), Some("Slower"));
    let settings = |mode: &str, model: &str| Settings {
        mode: Some(mode.to_owned()),
        model: Some(model.to_owned()),
        ..Settings::default()
    };
    assert_eq!(chat.settings, settings("ask", "small"));

    // One after the other, and the message after both. There is no effort to set.
    let wanted = Settings {
        effort: Some("high".into()),
        ..settings("code", "big")
    };
    chat.run(|adapter, out| adapter.change(&wanted, out));
    chat.say("go");
    let asked = chat.reply("session/set_mode", json!({}));
    assert_eq!(asked, json!({ "sessionId": MAIN, "modeId": "code" }));
    assert_eq!(chat.settings, settings("code", "small"));
    let asked = chat.reply("session/set_model", json!({}));
    assert_eq!(asked, json!({ "sessionId": MAIN, "modelId": "big" }));
    assert_eq!(chat.settings, settings("code", "big"));
    chat.returns("end_turn");

    let now = json!({ "sessionUpdate": "current_mode_update", "currentModeId": "ask" });
    chat.told(MAIN, now);
    assert_eq!(chat.settings, settings("ask", "big"));
}

#[test]
fn a_setting_the_agent_refuses_is_said_and_the_message_goes() {
    let model = json!({
        "id": "m", "name": "Model", "category": "model", "type": "select",
        "currentValue": "small", "options": [{ "value": "small", "name": "Small" }],
    });
    let mut chat = started(AgentKind::OpenCode, json!({ "configOptions": [model] }));
    let wanted = Settings {
        model: Some("gone".into()),
        ..Settings::default()
    };
    chat.settings = wanted.clone();
    chat.run(|adapter, out| adapter.change(&wanted, out));
    chat.say("go");
    let error = json!({ "code": -32602, "message": "Invalid params", "data": "no such model" });
    chat.refuse("session/set_config_option", error);
    // The Chat showed what was asked for.
    assert_eq!(chat.settings.model.as_deref(), Some("small"));
    assert!(
        chat.shown()
            .contains("marker Notice: Invalid params: no such model")
    );
    chat.returns("end_turn");
}

// Messages.

#[test]
fn a_file_is_a_link_and_an_image_goes_only_where_it_is_taken() {
    let parts = || {
        vec![
            Part::Image {
                mime: "image/png".into(),
                base64: "AAAA".into(),
            },
            Part::File {
                path: "src/a b.rs".into(),
                folder: false,
            },
            Part::Text("look".into()),
        ]
    };
    let mut chat = plain();
    chat.send(Message {
        parts: parts(),
        ..message("")
    });
    let left_out = "marker Notice: It takes no images, so they were left out.";
    assert!(chat.shown().contains(left_out));
    let link = json!({
        "type": "resource_link",
        "name": "src/a b.rs",
        "uri": "file:///condr-chat/work/src/a%20b.rs",
    });
    let said = json!({ "type": "text", "text": "look" });
    let sent = chat.returns("end_turn");
    if cfg!(unix) {
        assert_eq!(sent["prompt"], json!([link, said]));
    }

    let mut chat = agent(AgentKind::OpenCode, Which::New("ours".into()), false);
    let takes = json!({ "promptCapabilities": { "image": true } });
    chat.reply("initialize", hello(takes));
    chat.reply("session/new", json!({ "sessionId": MAIN }));
    chat.send(Message {
        parts: parts(),
        ..message("")
    });
    let image = json!({ "type": "image", "mimeType": "image/png", "data": "AAAA" });
    assert_eq!(chat.returns("end_turn")["prompt"][0], image);
    assert!(!chat.shown().contains(left_out));
}

/// Every Agent looks for a command past spaces and in the first of several texts.
#[test]
fn a_literal_message_is_no_command_and_reads_the_same_again() {
    let mut chat = plain();
    let mut sent = |text: &str, literal| {
        chat.send(Message {
            literal,
            ..message(text)
        });
        texts(&chat.returns("end_turn")).concat()
    };
    assert_eq!(sent("/compact", false), "/compact");
    assert_eq!(sent("no /compact", true), "no /compact");
    let hidden = sent(" /compact it", true);
    assert_eq!(hidden, "\u{200b} /compact it");

    let mut chat = agent(AgentKind::OpenCode, Which::Resume(MAIN.into()), true);
    chat.reply("initialize", hello(json!({ "loadSession": true })));
    let content = json!({ "type": "text", "text": hidden });
    chat.told(
        MAIN,
        json!({ "sessionUpdate": "user_message_chunk", "content": content }),
    );
    chat.reply("session/load", json!({}));
    let user = chat.conversation.entries().next().unwrap();
    let EntryContent::User(user) = &user.content else {
        panic!("{user:?}");
    };
    assert_eq!(user.parts, [MessagePart::Text(" /compact it".into())]);
}

#[test]
fn a_message_into_a_turn_or_interrupted_before_it_went_comes_back() {
    let option = json!({
        "id": "m", "name": "Mode", "category": "mode", "type": "select",
        "currentValue": "a", "options": [{ "value": "a", "name": "A" }],
    });
    let mut chat = started(AgentKind::OpenCode, json!({ "configOptions": [option] }));
    let steering = message("no, this");
    let id = steering.id;
    chat.run(|adapter, out| adapter.send(steering, true, out));
    assert_eq!(chat.undelivered, [id]);

    let mode = Settings {
        mode: Some("a".into()),
        ..Settings::default()
    };
    chat.run(|adapter, out| adapter.change(&mode, out));
    let held = chat.say("wait");
    chat.run(|adapter, out| adapter.interrupt(out));
    assert_eq!(chat.undelivered, [id, held]);
    chat.reply("session/set_config_option", json!({ "configOptions": [] }));
    assert!(chat.lines.is_empty());
}

/// The Turn begins when the Agent is heard at the message, not when it was sent.
#[test]
fn a_turn_begins_once_the_agent_has_the_message() {
    let mut chat = plain();
    chat.say("go");
    assert_eq!(chat.turn, None);
    let usage = json!({ "sessionUpdate": "usage_update", "used": 10, "size": 100 });
    chat.told(MAIN, usage);
    let context = ContextUse {
        used: 10,
        total: 100,
    };
    assert_eq!((chat.turn.clone(), chat.context), (None, Some(context)));
    chat.says(MAIN, "Going.");
    assert!(chat.turn.is_some());
    chat.returns("end_turn");
    // Nothing was heard of this one but its end.
    chat.say("again");
    chat.returns("end_turn");
    let shown = [
        "-- Completed",
        "user says: go",
        "answer: Going.",
        "-- Completed",
        "user says: again",
    ];
    assert_eq!(chat.lines_shown(), shown);
}

#[test]
fn how_a_turn_ended_that_did_not_end_well() {
    let mut chat = plain();
    for reason in ["cancelled", "max_tokens", "refusal", "of_a_later_version"] {
        chat.say("go");
        chat.returns(reason);
    }
    chat.say("go");
    chat.refuse(
        "session/prompt",
        json!({ "code": -32000, "message": "Authentication required" }),
    );
    let outcomes: Vec<_> = chat
        .conversation
        .turns()
        .map(|turn| (turn.outcome, turn.detail.as_deref().unwrap_or_default()))
        .collect();
    let expected = [
        (TurnOutcome::Interrupted, ""),
        (TurnOutcome::Failed, "max_tokens"),
        (TurnOutcome::Failed, "refusal"),
        (TurnOutcome::Unknown, "of_a_later_version"),
        (TurnOutcome::Failed, "Authentication required"),
    ];
    assert_eq!(outcomes, expected);
    let problem = chat.problem.as_ref().unwrap();
    assert_eq!(problem.kind, ChatProblemKind::NotSignedIn);
}

// What an Agent tells.

#[test]
fn what_this_build_does_not_know_is_shown_as_unknown_once_in_a_turn() {
    let mut chat = plain();
    chat.say("go");
    chat.says(MAIN, "Now.");
    for _ in 0..3 {
        let update = json!({ "sessionUpdate": "dream_update", "dream": "of sheep" });
        chat.update(json!({ "sessionId": MAIN, "update": update }));
    }
    let odd = json!({ "type": "hologram", "data": "" });
    let update = json!({ "sessionUpdate": "agent_message_chunk", "content": odd });
    chat.update(json!({ "sessionId": MAIN, "update": update }));
    let call = json!({
        "sessionUpdate": "tool_call", "toolCallId": "t", "title": "Dream",
        "kind": "sleep", "status": "postponed",
    });
    chat.update(json!({ "sessionId": MAIN, "update": call }));
    chat.returns("end_turn");
    let shown = [
        "-- Completed",
        "user says: go",
        "answer: Now.",
        "unknown dream_update (Unknown)",
        "unknown hologram (Unknown)",
        "Other sleep: Dream (Unknown)",
    ];
    assert_eq!(chat.lines_shown(), shown);
}

#[test]
fn what_the_protocol_has_and_no_recorded_agent_sends() {
    let mut chat = plain();
    chat.say("go");
    chat.told(
        MAIN,
        json!({ "sessionUpdate": "notice", "severity": "warning", "title": "Slow", "description": "Try later." }),
    );
    let plan = |plan: Value| json!({ "sessionUpdate": "plan_update", "plan": plan });
    let step = json!({ "content": "One", "priority": "low", "status": "in_progress" });
    chat.told(
        MAIN,
        plan(json!({ "type": "items", "planId": "p", "entries": [step] })),
    );
    assert_eq!(chat.todo[0].status, TodoStatus::Running);
    chat.told(
        MAIN,
        plan(json!({ "type": "markdown", "planId": "q", "content": "# Plan" })),
    );
    chat.told(
        MAIN,
        plan(json!({ "type": "markdown", "planId": "q", "content": "# Plan\n\nMore." })),
    );
    chat.told(
        MAIN,
        json!({ "sessionUpdate": "plan_removed", "planId": "p" }),
    );
    assert!(chat.todo.is_empty());
    chat.told(
        MAIN,
        json!({ "sessionUpdate": "compaction_update", "compactionId": "c", "status": "failed", "error": "Too short" }),
    );
    chat.returns("end_turn");
    let shown = [
        "-- Completed",
        "user says: go",
        "marker Notice: Slow/Try later.",
        "to do: [>] One",
        "answer: # Plan//More.",
        "marker Failed: Too short",
    ];
    assert_eq!(chat.lines_shown(), shown);
}

/// Output that grows is told whole each time, and sent on as what is new.
#[test]
fn a_calls_output_grows_by_what_is_new() {
    let mut chat = plain();
    chat.say("go");
    let update = |kind: &str, status: &str, output: &str| {
        let content = json!({ "type": "text", "text": output });
        json!({
            "sessionUpdate": kind, "toolCallId": "t", "title": "count", "kind": "execute",
            "status": status, "rawInput": { "command": "count" },
            "content": [{ "type": "content", "content": content }],
        })
    };
    chat.told(MAIN, update("tool_call", "in_progress", "1"));
    chat.events.clear();
    chat.told(MAIN, update("tool_call_update", "in_progress", "1\n2"));
    chat.told(MAIN, update("tool_call_update", "in_progress", "1\n2\n3"));
    // The same again is nothing new.
    chat.told(MAIN, update("tool_call_update", "in_progress", "1\n2\n3"));
    let grew = chat.events.iter().map(|event| match event {
        Event::Append { text, .. } => text.as_str(),
        other => panic!("{other:?}"),
    });
    let grew: Vec<_> = grew.collect();
    assert_eq!(grew, ["\n2", "\n3"]);
    chat.told(MAIN, update("tool_call_update", "completed", "1\n2\n3"));
    chat.returns("end_turn");
    let shown = [
        "-- Completed",
        "user says: go",
        "Run execute: count -> 1/2/3",
    ];
    assert_eq!(chat.lines_shown(), shown);
}

/// Only a second process could tell them again while this one runs.
#[test]
fn an_image_comes_with_its_entry_live_and_told_again() {
    let image = |data: &str| json!({ "type": "image", "mimeType": "image/png", "data": data });
    let shot = json!({
        "sessionUpdate": "tool_call", "toolCallId": "t", "title": "shot", "kind": "read",
        "status": "completed", "content": [{ "type": "content", "content": image("AAAA") }],
    });
    let images = |chat: &Chat| -> Vec<(String, String)> {
        let events = chat.events.iter();
        let told = events.filter_map(|event| match event {
            Event::Image {
                id,
                source: ImageSource::Base64(data),
                ..
            } => Some((id.clone(), data.clone())),
            _ => None,
        });
        told.collect()
    };
    let mut chat = plain();
    chat.say("go");
    chat.told(MAIN, shot.clone());
    chat.returns("end_turn");
    assert_eq!(images(&chat), [("t:0".into(), "AAAA".into())]);

    let mut chat = agent(AgentKind::OpenCode, Which::Resume(MAIN.into()), true);
    chat.reply("initialize", hello(json!({ "loadSession": true })));
    for part in [json!({ "type": "text", "text": "look" }), image("BBBB")] {
        let said = json!({ "sessionUpdate": "user_message_chunk", "content": part });
        chat.told(MAIN, said);
    }
    chat.told(MAIN, shot);
    chat.reply("session/load", json!({}));
    let user = chat.conversation.entries().next().unwrap();
    let expected = [
        (format!("{}:0", user.id), "BBBB".to_owned()),
        ("t:0".to_owned(), "AAAA".to_owned()),
    ];
    assert_eq!(images(&chat), expected);
}

/// What a call said may be long, and its Entry is the Chat's to keep.
#[test]
fn a_call_that_is_over_is_let_go_and_its_diffs_are_computed_once() {
    let mut chat = plain();
    chat.say("go");
    let diff = |new: &str| json!([{ "type": "diff", "path": "a", "oldText": "1", "newText": new }]);
    for id in 0..3 {
        let id = format!("t{id}");
        let call = |kind: &str, status: &str| json!({ "sessionUpdate": kind, "toolCallId": id, "status": status });
        let mut began = call("tool_call", "in_progress");
        began["title"] = "edit".into();
        began["kind"] = "edit".into();
        began["content"] = diff("2");
        chat.told(MAIN, began);
        for status in ["in_progress", "in_progress", "completed"] {
            let mut more = call("tool_call_update", status);
            // Some say it all again with every update.
            more["content"] = diff("2");
            chat.told(MAIN, more);
        }
        assert_eq!(chat.adapter.transcript.calls_held(), 0);
    }
    assert_eq!(chat.adapter.transcript.diffed, 3);

    let mut began = json!({
        "sessionUpdate": "tool_call", "toolCallId": "u", "title": "edit", "kind": "edit",
        "status": "in_progress", "content": diff("2"),
    });
    chat.told(MAIN, began.clone());
    began["sessionUpdate"] = "tool_call_update".into();
    began["content"] = diff("2\n3");
    chat.told(MAIN, began);
    assert_eq!(chat.adapter.transcript.diffed, 5);
    chat.returns("end_turn");
    let edited = "Edit edit: a {Modified a +1 -1}".to_owned();
    let last = "Edit edit: a {Modified a +2 -1} (Unknown)".to_owned();
    let said = "user says: go".to_owned();
    let shown = [
        "-- Completed".to_owned(),
        said,
        edited.clone(),
        edited.clone(),
        edited,
        last,
    ];
    assert_eq!(chat.lines_shown(), shown);
}

// Subagents.

/// The protocol's own way: a session of its own, and an update for how it is.
#[test]
fn a_subagent_told_of_works_on_after_the_turn_and_ends_when_it_says() {
    let mut chat = plain();
    chat.say("go");
    let call = json!({
        "sessionUpdate": "tool_call", "toolCallId": "t", "name": "subagent",
        "title": "subagent", "status": "completed",
        "rawInput": { "description": "Look around" },
    });
    chat.told(MAIN, call);
    let is = |state: Value| {
        json!({
            "sessionUpdate": "subagent_update", "sessionId": "child",
            "title": "Look around", "state": state,
        })
    };
    chat.told(MAIN, is(json!({ "state": "running" })));
    chat.returns("end_turn");
    let works = "Subagent subagent: Look around (Running)".to_owned();
    assert!(chat.lines_shown().contains(&works));
    chat.says("child", "I look.");
    chat.asks_permission("a", "child", json!({ "toolCallId": "u", "title": "peek" }));
    // Silence is no end of what will tell its own.
    chat.quiet();
    chat.answer(RequestAnswer::Allow);
    assert_eq!(
        chat.next()["result"]["outcome"],
        json!({ "outcome": "selected", "optionId": "yes" })
    );
    chat.quiet();
    assert!(chat.lines_shown().contains(&works));
    chat.told(
        MAIN,
        is(json!({ "state": "idle", "stopReason": "cancelled" })),
    );
    let shown = [
        "-- Completed",
        "user says: go",
        "Subagent subagent: Look around (Interrupted)",
        "    answer: I look.",
        "    Other tool: peek (Unknown)",
        "    may Other tool: peek = Allowed",
    ];
    assert_eq!(chat.lines_shown(), shown);
}

/// One known only by the ids of its calls, for which the prompt waits: what is still said of it
/// after that is late, until another Turn sets it to work again.
#[test]
fn a_subagent_without_words_of_its_own_ends_with_its_turn() {
    let mut chat = started(AgentKind::Antigravity, json!({}));
    let child = "0198c0de-0000-7000-8000-000000000001";
    let call = |kind: &str, id: &str, name: &str, status: &str| {
        json!({
            "sessionUpdate": kind, "toolCallId": id, "name": name, "title": name,
            "status": status,
        })
    };
    let works = |call_id: &str, status: &str| {
        let id = format!("{child}:{call_id}");
        call("tool_call", &id, "look", status)
    };
    chat.say("go");
    chat.told(
        MAIN,
        call("tool_call", "a:1", "invoke_subagent", "completed"),
    );
    chat.told(MAIN, works("x", "in_progress"));
    chat.run(|adapter, out| adapter.interrupt(out));
    chat.returns("cancelled");
    assert_eq!(chat.next()["method"], "session/cancel");
    let mut late = works("x", "failed");
    late["sessionUpdate"] = "tool_call_update".into();
    chat.told(MAIN, late);
    let of_it = |chat: &Chat| {
        let shown = chat.lines_shown().into_iter();
        shown
            .filter(|line| line.contains("Subagent"))
            .collect::<Vec<_>>()
    };
    let interrupted = "Subagent invoke_subagent: invoke_subagent (Interrupted)";
    assert_eq!(of_it(&chat), [interrupted]);

    chat.say("go on");
    chat.says(MAIN, "I ask it again.");
    chat.told(MAIN, works("y", "in_progress"));
    let running = "Subagent invoke_subagent: invoke_subagent (Running)";
    assert_eq!(of_it(&chat), [running]);
    chat.returns("end_turn");
    let done = "Subagent invoke_subagent: invoke_subagent";
    assert_eq!(of_it(&chat), [done]);
}

/// One whose updates name the call that started it: that a request does not is no matter, and
/// it is over with that call, however late it is still heard of.
#[test]
fn a_subagent_told_by_its_call_ends_with_it() {
    let mut chat = started(AgentKind::Qwen, json!({}));
    let call = |kind: &str, id: &str, status: &str, notes: Value| {
        json!({
            "sessionUpdate": kind, "toolCallId": id, "title": id, "status": status,
            "_meta": notes,
        })
    };
    let from_it = || json!({ "toolName": "look", "parentToolCallId": "b" });
    chat.say("go");
    for id in ["a", "b"] {
        let notes = json!({ "toolName": "agent" });
        chat.told(MAIN, call("tool_call", id, "in_progress", notes));
    }
    chat.told(MAIN, call("tool_call", "x", "in_progress", from_it()));
    chat.asks_permission("1", MAIN, json!({ "toolCallId": "x", "title": "x" }));
    let shown = [
        "Subagent agent: a (Running)",
        "Subagent agent: b (Running)",
        "    Other look: x (Running)",
        "    may Other look: x = waits (Running)",
    ];
    assert_eq!(chat.lines_shown()[2..], shown);
    chat.answer(RequestAnswer::Allow);

    let done = json!({ "toolName": "agent" });
    chat.told(MAIN, call("tool_call_update", "b", "completed", done));
    chat.told(MAIN, call("tool_call_update", "x", "completed", from_it()));
    let shown = [
        "Subagent agent: a (Running)",
        "Subagent agent: b",
        "    Other look: x",
    ];
    assert_eq!(chat.lines_shown()[2..5], shown);
}

/// What it asks the Client itself, which the person can do nothing about.
#[test]
fn a_request_that_is_none_of_the_persons_is_refused_without_a_word() {
    let mut chat = started(AgentKind::Qwen, json!({}));
    chat.say("go");
    chat.next();
    let shown = chat.lines_shown();
    chat.asks("1", "craft/drainMidTurnQueue", json!({ "sessionId": MAIN }));
    assert_eq!(chat.next()["error"]["code"], -32601);
    assert_eq!(chat.lines_shown(), shown);
}

// Work that no message began.

#[test]
fn what_the_agent_begins_by_itself_is_over_once_it_is_quiet_and_no_tool_runs() {
    let mut chat = plain();
    chat.says(MAIN, "By the way");
    let call = |status: &str| json!({ "toolCallId": "t", "title": "wait", "status": status });
    let mut began = call("in_progress");
    began["sessionUpdate"] = "tool_call".into();
    chat.told(MAIN, began);
    chat.quiet();
    assert!(chat.turn.is_some());
    let mut done = call("completed");
    done["sessionUpdate"] = "tool_call_update".into();
    chat.told(MAIN, done);
    chat.quiet();
    assert_eq!(chat.turn, None);
    // A prompt is waited for, however long.
    chat.say("go");
    chat.says(MAIN, "Hm");
    chat.quiet();
    assert!(chat.turn.is_some());
    chat.returns("end_turn");

    chat.says(MAIN, "And");
    chat.run(|adapter, out| adapter.interrupt(out));
    assert_eq!(chat.next()["method"], "session/cancel");
    let turns = chat.conversation.turns();
    let outcomes: Vec<_> = turns.map(|turn| turn.outcome).collect();
    let expected = [
        TurnOutcome::Completed,
        TurnOutcome::Completed,
        TurnOutcome::Interrupted,
    ];
    assert_eq!(outcomes, expected);
}

/// What was told by itself is another Turn than that of the message which comes then.
#[test]
fn a_message_into_the_agents_own_work_has_its_own_turn() {
    let mut chat = plain();
    chat.says(MAIN, "By the way");
    // The Chat sends it only once the Turn is over.
    chat.quiet();
    chat.say("go");
    chat.says(MAIN, "Going.");
    chat.returns("end_turn");
    let shown = [
        "-- Completed by itself",
        "answer: By the way",
        "-- Completed",
        "user says: go",
        "answer: Going.",
    ];
    assert_eq!(chat.lines_shown(), shown);
}

// Requests.

fn waiting(chat: &Chat) -> (&EntryId, &RequestKind) {
    let entry = chat.waiting().unwrap();
    (&entry.id, &entry.request().unwrap().kind)
}

#[test]
fn a_reason_goes_as_the_next_message_once_the_turn_is_over() {
    let mut chat = plain();
    chat.say("go");
    let call = json!({ "toolCallId": "t", "title": "rm", "kind": "delete" });
    chat.asks_permission("a", MAIN, call);
    chat.answer(RequestAnswer::Deny {
        reason: Some("Ask me first.".into()),
    });
    // The Agent goes on with its Turn, whose prompt is still the front line.
    let prompt = chat.next();
    let answer = chat.next();
    assert_eq!(answer["result"]["outcome"]["optionId"], "no");
    assert!(chat.lines.is_empty());
    chat.lines.push_back(prompt);
    chat.returns("end_turn");
    assert_eq!(texts(&chat.returns("end_turn")), ["Ask me first."]);
    let shown = [
        "-- Completed",
        "user says: go",
        "Edit delete: rm (Unknown)",
        "may Edit delete: rm = Denied",
        "-- Completed",
        "user says: Ask me first.",
    ];
    assert_eq!(chat.lines_shown(), shown);
}

#[test]
fn every_reason_goes_and_says_whose_it_is() {
    let mut chat = plain();
    chat.say("go");
    let mut asked = Vec::new();
    for (rpc, tool, reason) in [("a", "t", "Ask me first."), ("b", "u", "Not there.")] {
        chat.asks_permission(rpc, MAIN, json!({ "toolCallId": tool, "title": tool }));
        asked.push(chat.waiting().unwrap().id.clone());
        chat.answer(RequestAnswer::Deny {
            reason: Some(reason.into()),
        });
    }
    let answers = ["a", "b"].map(|_| chat.lines.remove(1).unwrap()["id"].clone());
    assert_eq!(answers, ["a", "b"]);
    let mut out = Output::default();
    let prompt = chat.next();
    let returned =
        json!({ "jsonrpc": "2.0", "id": prompt["id"], "result": { "stopReason": "end_turn" } });
    chat.adapter.receive(returned, &mut out);
    let [line] = &out.lines[..] else {
        panic!("one prompt for both: {:?}", out.lines);
    };
    let prompt: Value = serde_json::from_str(line).unwrap();
    assert_eq!(texts(&prompt["params"]), ["Ask me first.\n\nNot there."]);
    let sent_for = out.events.iter().filter_map(|event| match event {
        Event::SentFor { message, request } => Some((*message, request.clone())),
        _ => None,
    });
    let sent_for: Vec<_> = sent_for.collect();
    let requests: Vec<_> = sent_for
        .iter()
        .map(|(_, request)| request.clone())
        .collect();
    assert_eq!(requests, asked);
    let said = out.events.iter().filter_map(|event| match event {
        Event::Put(entry) => match &entry.content {
            EntryContent::User(user) => Some((user.id.unwrap(), entry.summary.as_str())),
            _ => None,
        },
        _ => None,
    });
    let reasons = ["Ask me first.", "Not there."];
    let expected = sent_for.iter().zip(reasons);
    assert!(said.eq(expected.map(|((message, _), text)| (*message, text))));
}

#[test]
fn an_interrupt_takes_the_reason_and_the_questions_back() {
    let mut chat = plain();
    chat.say("go");
    chat.says(MAIN, "Now.");
    let prompt = chat.next();
    chat.asks_permission("a", MAIN, json!({ "toolCallId": "t", "title": "one" }));
    chat.asks_permission("b", MAIN, json!({ "toolCallId": "u", "title": "two" }));
    chat.answer(RequestAnswer::Deny {
        reason: Some("No.".into()),
    });
    chat.next();
    chat.run(|adapter, out| adapter.interrupt(out));
    assert_eq!(chat.next()["method"], "session/cancel");
    let answer = chat.next();
    assert_eq!(answer["id"], "b");
    assert_eq!(
        answer["result"],
        json!({ "outcome": { "outcome": "cancelled" } })
    );
    chat.lines.push_back(prompt);
    chat.returns("cancelled");
    assert!(chat.lines.is_empty() && chat.waiting().is_none());
}

#[test]
fn the_agent_takes_a_question_back() {
    let mut chat = plain();
    chat.say("go");
    let prompt = chat.next();
    chat.asks_permission("a", MAIN, json!({ "toolCallId": "t", "title": "one" }));
    let params = json!({ "requestId": "a" });
    chat.receive(json!({ "jsonrpc": "2.0", "method": "$/cancel_request", "params": params }));
    let answer = chat.next();
    assert_eq!(
        (&answer["id"], &answer["error"]["code"]),
        (&json!("a"), &json!(-32800))
    );
    assert!(chat.waiting().is_none());
    assert!(chat.shown().contains("may Other tool: one = withdrawn"));
    chat.lines.push_back(prompt);
    chat.returns("end_turn");
}

#[test]
fn the_vendors_options_keep_their_order_and_words_and_a_new_kind_allows_nothing() {
    let mut chat = plain();
    chat.say("go");
    let prompt = chat.next();
    let ask = |chat: &mut Chat, options: Value| {
        let call = json!({ "toolCallId": "t", "title": "run", "kind": "execute" });
        let params = json!({ "sessionId": MAIN, "toolCall": call, "options": options });
        chat.asks("a", "session/request_permission", params);
    };
    let option = |id: &str, kind: &str| json!({ "optionId": id, "name": id, "kind": kind });
    ask(
        &mut chat,
        json!([
            option("Never", "reject_always"),
            option("Maybe", "allow_on_mondays"),
            option("Always", "allow_always"),
        ]),
    );
    let request = chat.waiting().unwrap().request().unwrap();
    let options: Vec<_> = request
        .options
        .iter()
        .map(|option| (option.label.as_deref().unwrap(), option.meaning))
        .collect();
    let expected = [
        ("Never", OptionMeaning::DenyAlways),
        ("Maybe", OptionMeaning::Other),
        ("Always", OptionMeaning::AllowAlways),
    ];
    assert_eq!(options, expected);
    // None allows it once, and allowing for good is not that.
    chat.answer(RequestAnswer::Allow);
    let outcome = json!({ "outcome": "cancelled" });
    assert_eq!(chat.next()["result"]["outcome"], outcome);
    chat.lines.push_back(prompt);
    chat.returns("end_turn");
}

#[test]
fn a_form_is_asked_and_filled_by_its_schema() {
    form(plain(), "kind_custom");
    form(started(AgentKind::Kimi, json!({})), "kind_other");
}

/// `own` is the Agent's field for one's own words, which is no question of its own.
fn form(mut chat: Chat, own: &str) {
    chat.say("go");
    let prompt = chat.next();
    let schema = json!({
        "type": "object",
        "properties": {
            "name": { "type": "string", "title": "Name", "description": "What is it called?" },
            "count": { "type": "integer", "title": "How many?" },
            "kind": { "type": "string", "oneOf": [{ "const": "a", "title": "An A" }] },
            own: { "type": "string" },
        },
        "required": ["name"],
    });
    let ask = json!({
        "sessionId": MAIN, "mode": "form", "message": "Tell me", "requestedSchema": schema,
    });
    chat.asks("a", "elicitation/create", ask.clone());
    let RequestKind::Question { message, questions } = waiting(&chat).1.clone() else {
        panic!();
    };
    assert_eq!(message.as_deref(), Some("Tell me"));
    let read: Vec<_> = questions
        .iter()
        .map(|question| (&*question.text, question.format, question.own_words))
        .collect();
    let expected = [
        ("What is it called?", QuestionFormat::Text, true),
        ("How many?", QuestionFormat::Integer, true),
        ("kind", QuestionFormat::Text, true),
    ];
    assert_eq!(read, expected);
    let given = |id: &str, value: &str| (id.to_owned(), vec![value.to_owned()]);
    let answers = [
        given("name", "it"),
        given("count", "3"),
        given("kind", "a B"),
    ];
    chat.answer(RequestAnswer::Answers(BTreeMap::from(answers)));
    let content = json!({ "name": "it", "count": 3, own: "a B" });
    let filled = json!({ "action": "accept", "content": content });
    assert_eq!(chat.next()["result"], filled);

    chat.asks("b", "elicitation/create", ask);
    chat.answer(RequestAnswer::Deny { reason: None });
    assert_eq!(chat.next()["result"], json!({ "action": "decline" }));
    chat.lines.push_back(prompt);
    chat.returns("end_turn");
}

#[test]
fn a_request_this_build_cannot_carry_is_refused_at_once_and_shown() {
    let mut chat = plain();
    chat.say("go");
    let prompt = chat.next();
    let link = json!({
        "sessionId": MAIN, "mode": "url", "elicitationId": "e",
        "message": "Sign in there", "url": "https://example.com",
    });
    for (method, params) in [
        ("elicitation/create", link),
        (
            "fs/read_text_file",
            json!({ "sessionId": MAIN, "path": "/etc/passwd" }),
        ),
    ] {
        chat.asks("a", method, params);
        assert_eq!(chat.next()["error"]["code"], -32601, "{method}");
    }
    assert!(chat.waiting().is_none());
    let unsupported = chat.shown().matches("unsupported").count();
    assert_eq!(unsupported, 2);
    chat.lines.push_back(prompt);
    chat.returns("end_turn");
}

/// Grok Build's own: one's own words are beside the answer.
#[test]
fn an_answer_in_ones_own_words_to_an_extensions_question() {
    let mut chat = started(AgentKind::Grok, json!({}));
    chat.say("go");
    let prompt = chat.next();
    let question = json!({
        "question": "Which?", "options": [{ "label": "A", "description": "The first" }],
    });
    let params = json!({ "sessionId": MAIN, "toolCallId": "t", "questions": [question] });
    chat.asks("a", "_x.ai/ask_user_question", params);
    let own = ("Which?".to_owned(), vec!["Neither".to_owned()]);
    chat.answer(RequestAnswer::Answers(BTreeMap::from([own])));
    let answer = json!({
        "outcome": "accepted",
        "answers": { "Which?": ["Other"] },
        "annotations": { "Which?": { "notes": "Neither" } },
    });
    assert_eq!(chat.next()["result"], answer);
    chat.lines.push_back(prompt);
    chat.returns("end_turn");
}

/// Grok Build may ask only after it opened the conversation.
#[test]
fn no_message_goes_before_the_agent_had_time_to_ask_about_the_folder() {
    let mut chat = agent(AgentKind::Grok, Which::New("ours".into()), false);
    chat.reply("initialize", hello(json!({})));
    chat.reply("session/new", json!({ "sessionId": MAIN }));
    assert!(!chat.ready);
    let trusts = |chat: &mut Chat| {
        let params = json!({ "sessionId": MAIN, "folder": WORK });
        chat.asks("a", "_x.ai/folder_trust/request", params);
        let problem = chat.problem.take().unwrap();
        assert_eq!(problem.kind, ChatProblemKind::FolderNotTrusted);
        chat.settle();
        assert!(!std::mem::take(&mut chat.ready));
        chat.run(|adapter, out| adapter.trust(out));
        assert_eq!(chat.next()["result"], json!({ "outcome": "trust" }));
        assert!(chat.ready);
    };
    trusts(&mut chat);
    // And whenever else it asks.
    chat.ready = false;
    trusts(&mut chat);
}

#[test]
fn a_setting_the_agent_does_not_have_is_said() {
    let mut chat = plain();
    let settings = Settings {
        mode: Some("plan".into()),
        ..Settings::default()
    };
    chat.run(|adapter, out| adapter.change(&settings, out));
    assert!(chat.lines.is_empty());
    assert!(chat.shown().contains("Notice: It has no mode to change."));
}

#[test]
fn a_marker_is_of_its_kind() {
    let mut chat = plain();
    chat.say("/compact");
    let update = json!({
        "sessionUpdate": "compaction_update", "compactionId": "c", "status": "completed",
    });
    chat.told(MAIN, update);
    chat.returns("end_turn");
    let entry = chat.conversation.entries().last().unwrap();
    assert_eq!(
        (entry.status, &*entry.summary),
        (EntryStatus::Completed, "Compacted")
    );
    let kind = MarkerKind::Compacted;
    assert!(matches!(&entry.content, EntryContent::Marker(Marker { kind: of, .. }) if *of == kind));
}

/// Kept as the CLI's terminal writes it, which asks for a folder below a trusted one again.
#[test]
fn a_folder_is_trusted_where_the_cli_keeps_it() {
    use super::super::trust::{is_trusted, trust};
    let kept = condr_core::TrustedFolders {
        file: ".cli/settings.json",
        list: &["trusted"],
        below: false,
    };
    let home = std::env::temp_dir().join(format!("condr-acp-{}", uuid::Uuid::now_v7()));
    let work = home.join("work");
    let below = work.join("below");
    std::fs::create_dir_all(&below).unwrap();
    let file = home.join(kept.file);
    let trusts = |folder: &Path| is_trusted(&file, kept, folder).unwrap();
    assert!(!trusts(&work));
    trust(&file, kept.list, &work).unwrap();
    assert!(trusts(&work) && !trusts(&below));
    let kept = condr_core::TrustedFolders {
        below: true,
        ..kept
    };
    assert!(is_trusted(&file, kept, &below).unwrap() && !is_trusted(&file, kept, &home).unwrap());
    let real = condr_core::real_path(&work).unwrap();
    let all = format!("{}/**", real.display());
    std::fs::write(&file, json!({ "trusted": [all] }).to_string()).unwrap();
    assert!(trusts(&work) && trusts(&below) && !trusts(&home));

    let read = || serde_json::from_slice::<Value>(&std::fs::read(&file).unwrap()).unwrap();
    std::fs::write(&file, r#"{"model": "one", "trusted": ["/other"]}"#).unwrap();
    trust(&file, kept.list, &below).unwrap();
    let real = condr_core::real_path(&below).unwrap();
    let real = real.to_str().unwrap();
    assert_eq!(
        read(),
        json!({ "model": "one", "trusted": ["/other", real] })
    );

    // Nothing of the person's is written over.
    for odd in ["{\"trusted\": true}", "// mine\n{}"] {
        std::fs::write(&file, odd).unwrap();
        assert!(trust(&file, kept.list, &work).is_err());
        assert_eq!(std::fs::read_to_string(&file).unwrap(), odd);
    }

    // One keeps the list further in.
    let kept = condr_core::TrustedFolders {
        list: &["permissions", "trusted"],
        ..kept
    };
    for (before, after) in [
        ("{}", json!({ "permissions": { "trusted": [real] } })),
        (
            r#"{"permissions": {"allow": ["Read"]}}"#,
            json!({ "permissions": { "allow": ["Read"], "trusted": [real] } }),
        ),
    ] {
        std::fs::write(&file, before).unwrap();
        assert!(!is_trusted(&file, kept, &below).unwrap());
        trust(&file, kept.list, &below).unwrap();
        assert_eq!(read(), after);
        assert!(is_trusted(&file, kept, &below).unwrap());
    }
    std::fs::write(&file, r#"{"permissions": 1}"#).unwrap();
    assert!(trust(&file, kept.list, &below).is_err());
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn a_terminal_is_told_what_was_set_in_the_chat_where_it_has_a_flag() {
    use super::super::super::adapter::Protocol as _;
    let args = |agent: AgentKind| {
        let settings = Settings {
            mode: Some("plan".into()),
            model: Some("a(b)".into()),
            effort: Some("low".into()),
            ..Settings::default()
        };
        spec(agent).in_terminal(&settings).join(" ")
    };
    assert_eq!(
        args(AgentKind::Antigravity),
        "--mode plan --model a(b) --effort low"
    );
    assert_eq!(args(AgentKind::Grok), "--model a(b) --reasoning-effort low");
    assert_eq!(args(AgentKind::Qwen), "--approval-mode plan --model a");
    assert_eq!(args(AgentKind::OpenCode), "");
}

/// What it would do is all a person has to decide by.
#[test]
fn a_permission_says_what_it_is_for_wherever_the_call_has_it() {
    let mut chat = started(AgentKind::Kimi, json!({}));
    let call = |id: &str, said: &str| {
        let content = json!({ "type": "content", "content": { "type": "text", "text": said } });
        json!({ "toolCallId": id, "content": [content] })
    };
    let input = |chat: &Chat| match waiting(chat).1 {
        RequestKind::Permission { input, .. } => input.clone(),
        other => panic!("{other:?}"),
    };
    chat.say("go");
    // Written by the model, and asked about before it is there as `rawInput`.
    let mut write = call("a", "");
    write["title"] = "Write".into();
    write["sessionUpdate"] = "tool_call".into();
    chat.told(MAIN, write);
    for said in [
        r#"{"path": "a", "con"#,
        r#"{"path": "a", "content": "one"}"#,
    ] {
        let mut write = call("a", said);
        write["sessionUpdate"] = "tool_call_update".into();
        chat.told(MAIN, write);
        assert_eq!(chat.lines_shown()[2..], ["Other Write: Write (Running)"]);
    }
    chat.asks_permission("1", MAIN, call("a", "Asking to write a"));
    assert_eq!(
        input(&chat),
        "{\n  \"content\": \"one\",\n  \"path\": \"a\"\n}"
    );
    chat.answer(RequestAnswer::Allow);

    // A subagent's call is told of nowhere else.
    chat.asks_permission("2", MAIN, call("b", "git init"));
    assert_eq!(input(&chat), "git init");
}

/// One Agent begins an empty conversation in the place of one it does not have, without a word.
#[test]
fn a_conversation_of_which_nothing_is_told_is_gone() {
    for load in [true, false] {
        for told in [true, false] {
            let mut chat = agent(AgentKind::CodeBuddy, Which::Resume(MAIN.into()), load);
            chat.reply("initialize", hello(json!({ "loadSession": true })));
            if told {
                chat.says(MAIN, "hello");
            }
            chat.reply("session/load", json!({}));
            let gone = chat.problem.take().map(|problem| problem.kind);
            let expected = (!told).then_some(ChatProblemKind::ConversationGone);
            assert_eq!(gone, expected, "{load} {told}");
            assert_eq!(chat.ready, told);
        }
    }
}

/// Some put a word on a change in the place of its diffs once it is made.
#[test]
fn a_change_keeps_its_diffs_unless_it_failed() {
    for (status, shown) in [
        ("completed", "Edit edit: a {Added a +1 -0} -> It is done"),
        ("failed", "Edit edit: Edit -> It is done (Failed)"),
    ] {
        let mut chat = plain();
        chat.say("go");
        let diff = json!({ "type": "diff", "path": "/condr-chat/work/a", "newText": "one\n" });
        chat.told(
            MAIN,
            json!({ "sessionUpdate": "tool_call", "toolCallId": "a", "title": "Edit",
                "kind": "edit", "status": "in_progress", "content": [diff] }),
        );
        let said = json!({ "type": "text", "text": "It is done" });
        chat.told(
            MAIN,
            json!({ "sessionUpdate": "tool_call_update", "toolCallId": "a", "status": status,
                "content": [{ "type": "content", "content": said }] }),
        );
        assert!(chat.lines_shown()[2].ends_with(shown), "{}", chat.shown());
    }
}

/// One Agent tells a call that is over again, and a model may give its next one the same id.
#[test]
fn a_call_told_again_is_shown_once_and_one_with_its_id_is_another() {
    let mut chat = started(AgentKind::MiMo, json!({}));
    chat.say("go");
    let tell = |chat: &mut Chat, status: Option<&str>, said: &str| {
        let mut call = json!({ "toolCallId": "a", "title": "bash", "kind": "execute" });
        match status {
            Some(status) => {
                call["sessionUpdate"] = "tool_call_update".into();
                call["status"] = status.into();
                call["rawInput"] = json!({ "description": said });
            }
            None => call["sessionUpdate"] = "tool_call".into(),
        }
        chat.told(MAIN, call);
    };
    let mut shown = Vec::new();
    for said in ["one", "two"] {
        tell(&mut chat, None, said);
        tell(&mut chat, Some("in_progress"), said);
        for _ in 0..3 {
            tell(&mut chat, Some("completed"), said);
            tell(&mut chat, None, said);
        }
        shown.push(format!("Run bash: {said}"));
        assert_eq!(chat.lines_shown()[2..], shown);
    }
}

/// One Agent's requests have ids of their own, and those of a subagent are for no call it told.
#[test]
fn a_request_with_an_id_of_its_own_is_for_the_call_with_its_input() {
    let mut chat = started(AgentKind::MiniMax, json!({}));
    chat.say("go");
    let input = |command: &str| json!({ "command": command });
    for id in ["a", "b"] {
        chat.told(
            MAIN,
            json!({ "sessionUpdate": "tool_call", "toolCallId": id, "title": "bash",
                "name": "bash", "kind": "execute", "status": "in_progress",
                "rawInput": input(id) }),
        );
    }
    let shown = chat.lines_shown().len();
    for (command, of) in [("a", "a"), ("c", "perm_c")] {
        let call = json!({ "toolCallId": format!("perm_{command}"), "title": "PTC: Run",
            "name": "bash", "kind": "execute", "rawInput": input(command) });
        chat.asks_permission(command, MAIN, call);
        let (_, asked) = waiting(&chat);
        let RequestKind::Permission { call, input, .. } = asked else {
            panic!("{asked:?}");
        };
        assert_eq!(input, command);
        assert_eq!(call.as_ref().unwrap().as_str(), of);
        chat.answer(RequestAnswer::Allow);
    }
    // The two requests, and no call beside the two.
    assert_eq!(chat.lines_shown().len(), shown + 2);
}

/// Qoder CLI has no recordings, since signed out it opens no conversation. These are its messages
/// as its code writes them: a call it asks about is told of by the request alone, its content has
/// what it came to in a fence, and told again as the whole record of the call.
#[test]
fn what_qoder_does_shows_the_same_live_and_told_again() {
    let text =
        |said: &str| json!({ "type": "content", "content": { "type": "text", "text": said } });
    let call = |id: &str, tool: &str, kind: &str, title: &str, input: Value, content: Value| {
        json!({ "toolCallId": id, "title": title, "kind": kind,
            "content": [content], "rawInput": input, "_meta": { "qoder": { "toolName": tool } } })
    };
    let diff = json!({ "type": "diff", "path": "/condr-chat/work/a", "oldText": "one\n",
        "newText": "two\n" });
    let write =
        json!({ "file_path": "/condr-chat/work/a", "old_string": "one", "new_string": "two" });
    let read = json!({ "file_path": "/condr-chat/work/a" });
    let update = |kind: &str, of: &Value| {
        let mut update = of.clone();
        update["sessionUpdate"] = kind.into();
        update
    };
    let calls = [
        (
            call(
                "a",
                "Bash",
                "execute",
                "echo hi",
                json!({ "command": "echo hi" }),
                text("echo hi"),
            ),
            text("```console\nhi\n```"),
            json!("hi\n"),
            json!({ "kind": "completed", "stdout": "hi\n", "stderr": "", "exitCode": 0 }),
        ),
        (
            call("b", "Edit", "edit", "Edit a", write, diff.clone()),
            text("The file was edited."),
            json!("The file was edited."),
            json!({ "fileName": "a", "originalContent": "one\n", "newContent": "two\n" }),
        ),
        (
            call(
                "c",
                "Read",
                "read",
                "Read /condr-chat/work/a",
                read,
                text("{}"),
            ),
            text("```\ntwo\n```"),
            json!("two\n"),
            json!({ "type": "text", "file": { "filePath": "a", "content": "two\n" } }),
        ),
    ];

    let mut live = started(AgentKind::Qoder, json!({}));
    live.say("go");
    for (call, content, output, _) in &calls {
        if call["kind"] == "read" {
            live.told(MAIN, update("tool_call", call));
        } else {
            live.asks_permission("ask", MAIN, call.clone());
            live.answer(RequestAnswer::Allow);
        }
        live.told(
            MAIN,
            json!({ "sessionUpdate": "tool_call_update", "toolCallId": call["toolCallId"],
                "status": "completed", "content": [content], "rawOutput": output }),
        );
    }
    live.returns("end_turn");

    let mut again = agent(AgentKind::QoderCn, Which::Resume(MAIN.into()), true);
    again.reply("initialize", hello(json!({ "loadSession": true })));
    let said = json!({ "type": "text", "text": "go" });
    again.told(
        MAIN,
        json!({ "sessionUpdate": "user_message_chunk", "messageId": "m", "content": said }),
    );
    for (call, _, _, record) in &calls {
        let mut call = update("tool_call", call);
        call["status"] = "completed".into();
        call["rawOutput"] = record.clone();
        if call["kind"] != "edit" {
            call["content"] = json!([text(&format!("```\n{record}\n```"))]);
        }
        again.told(MAIN, call);
    }
    again.reply("session/load", json!({}));

    let live = live.lines_shown();
    let done = [
        "Run Bash: echo hi -> hi",
        "may Run Bash: echo hi = Allowed",
        "Edit Edit: a {Modified a +1 -1} -> The file was edited.",
        "may Edit Edit: a {Modified a +1 -1} = Allowed",
        "Read Read: a -> two",
    ];
    assert_eq!(live[2..], done);
    let done = [
        "Run Bash: echo hi -> hi (0)",
        "Edit Edit: a {Modified a +1 -1}",
        "Read Read: a -> two",
    ];
    assert_eq!(again.lines_shown()[2..], done);
}

/// It names a conversation it does not have in the code of its own that comes with the error.
#[test]
fn a_conversation_qoder_does_not_have_is_gone() {
    let mut chat = agent(AgentKind::Qoder, Which::Resume(MAIN.into()), true);
    chat.reply("initialize", hello(json!({ "loadSession": true })));
    let error = json!({ "code": -32602, "message": "Invalid session identifier \"main\".",
        "data": { "code": "INVALID_SESSION_IDENTIFIER", "sessionId": MAIN } });
    chat.refuse("session/load", error);
    let problem = chat.problem.take().unwrap();
    assert_eq!(problem.kind, ChatProblemKind::ConversationGone);
}

// What may be sent next.

fn suggestions(prompts: Value) -> Value {
    json!({ "sessionUpdate": "prompt_suggestions_update", "suggestions": prompts })
}

#[test]
fn the_first_suggestion_that_can_be_shown_whole_is_the_one() {
    let mut chat = plain();
    let text = |text: &str| json!({ "type": "text", "text": text });
    let image = json!({ "type": "image", "mimeType": "image/png", "data": "AA==" });
    let link = |uri: &str| json!({ "type": "resource_link", "name": "a", "uri": uri });
    let page = link("https://condr.dev");
    let prompts = json!([
        { "prompt": [text("like this "), image] },
        { "prompt": [text("read "), page] },
        { "prompt": [text("test "), link("/condr-chat/work/src/a.rs")] },
        { "prompt": [text("commit it")] },
    ]);
    chat.told(MAIN, suggestions(prompts));
    let expected = [
        MessagePart::Text("test ".into()),
        MessagePart::File("src/a.rs".into()),
    ];
    assert_eq!(chat.suggestion, expected);
    // The Agent takes it back.
    chat.told(MAIN, suggestions(json!([])));
    assert_eq!(chat.suggestion, []);
    // It shows in no conversation, and a subagent's is nobody's to send.
    assert_eq!(chat.shown(), "");
}

#[test]
fn an_agents_own_suggestion_is_dropped_once_a_message_was_sent() {
    let mut chat = played(AgentKind::Qwen, "resume");
    assert_eq!(plain_text(&chat.suggestion), "Hello from the fake model.");
    let session = chat.session.clone();
    let tells = |chat: &mut Chat, one: &str, all: Value| {
        let method = "qwen/notify/session/prompt-suggestion";
        let params = json!({ "sessionId": session, "suggestion": one, "suggestions": all });
        chat.receive(json!({ "jsonrpc": "2.0", "method": method, "params": params }));
        plain_text(&chat.suggestion)
    };
    assert_eq!(
        tells(&mut chat, "", json!(["test it", "commit it"])),
        "test it"
    );
    chat.say("something else");
    assert_eq!(tells(&mut chat, "push it", json!([])), "test it");
}

#[test]
fn an_agent_that_waits_to_be_asked_is_and_its_answer_may_come_late() {
    let asks = |chat: &mut Chat| chat.run(|adapter, out| adapter.suggest(out));
    // Any other Agent is not.
    let mut other = plain();
    asks(&mut other);
    assert!(other.lines.is_empty());

    let real = played(AgentKind::Grok, "suggestion");
    assert_eq!(plain_text(&real.suggestion), "A short title");

    let method = "_x.ai/suggestPrompt";
    let mut chat = started(AgentKind::Grok, json!({}));
    chat.say("one");
    chat.returns("end_turn");
    asks(&mut chat);
    let asked = chat.reply(method, json!({ "suggestion": "test it", "generation": 1 }));
    assert_eq!(asked, json!({ "sessionId": MAIN, "generation": 1 }));
    assert_eq!(plain_text(&chat.suggestion), "test it");

    // It expects nothing, or its user has switched that off.
    asks(&mut chat);
    chat.reply(method, json!({ "suggestion": null, "generation": 1 }));
    assert_eq!(plain_text(&chat.suggestion), "");
    // An older one does not know the request.
    asks(&mut chat);
    chat.refuse(
        method,
        json!({ "code": -32601, "message": "Method not found" }),
    );
    assert_eq!(plain_text(&chat.suggestion), "");

    // Another message was sent, and is over by the time it answers.
    asks(&mut chat);
    let late = chat.next();
    chat.say("two");
    chat.returns("end_turn");
    let result = json!({ "suggestion": "test it", "generation": 1 });
    chat.receive(json!({ "jsonrpc": "2.0", "id": late["id"], "result": result }));
    assert_eq!(plain_text(&chat.suggestion), "");
}
