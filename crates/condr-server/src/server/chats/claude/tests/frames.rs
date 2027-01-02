//! What no recording has: frames this build does not know, requests of every kind, and what
//! a Chat asks of the process.

use super::*;
use condr_core::chat::{ChatModel, MarkerKind, MessageId, QuestionFormat, RuleReach, TurnId};
use relative_path::RelativePathBuf;

fn stream(event: Value) -> Value {
    json!({"type": "stream_event", "uuid": "s", "parent_tool_use_id": null, "event": event})
}

fn assistant(uuid: &str, reply: &str, block: Value) -> Value {
    json!({"type": "assistant", "uuid": uuid, "parent_tool_use_id": null,
        "message": {"id": reply, "model": "claude-opus-5-6", "content": [block]}})
}

/// A Turn under way, begun by message 1.
fn running() -> Live {
    let mut live = Live::ready();
    live.sends(1, "go");
    live.state("running");
    live.says(lifecycle(1, "started"));
    live
}

fn lifecycle(message: u128, state: &str) -> Value {
    let message = uuid::Uuid::from_u128(message).to_string();
    json!({"type": "command_lifecycle", "command_uuid": message, "state": state})
}

fn asks(request: Value) -> Value {
    json!({"type": "control_request", "request_id": "asked", "request": request})
}

fn may_it(tool: &str, input: Value, more: Value) -> Value {
    let mut request = json!({"subtype": "can_use_tool", "tool_name": tool, "input": input,
        "tool_use_id": "call"});
    let fields = more.as_object().unwrap().clone();
    request.as_object_mut().unwrap().extend(fields);
    asks(request)
}

fn option(id: &str) -> RequestAnswer {
    RequestAnswer::Option {
        id: id.to_owned(),
        reason: None,
    }
}

#[test]
fn frames_it_does_not_know_pass_by() {
    let mut live = running();
    let known = live.chat.shown();
    for frame in [
        json!({"type": "hologram", "body": {"deep": [1, 2, 3]}}),
        json!({"type": "system", "subtype": "hologram", "uuid": "h"}),
        json!({"no": "type"}),
        json!({"type": 7}),
        json!([]),
        json!(null),
        stream(json!({"type": "hologram"})),
        stream(
            json!({"type": "content_block_start", "index": 0, "content_block": {"type": "hologram"}}),
        ),
        stream(
            json!({"type": "content_block_delta", "index": 0, "delta": {"type": "hologram_delta"}}),
        ),
        json!({"type": "control_response", "response": {"request_id": "never asked"}}),
        json!({"type": "control_cancel_request", "request_id": "never asked"}),
    ] {
        assert!(live.says(frame).is_empty());
    }
    assert_eq!(live.chat.shown(), known);
    // What the model says is shown, whatever it is.
    live.says(assistant(
        "a",
        "reply",
        json!({"type": "hologram", "light": "blue"}),
    ));
    live.says(assistant(
        "b",
        "reply",
        json!({"type": "text", "text": "Still here."}),
    ));
    assert_eq!(
        live.chat.shown(),
        ["> go", "unknown hologram", "Still here.", "= Running"]
    );
}

#[test]
fn a_request_it_cannot_carry_is_refused_at_once() {
    let mut live = running();
    let lines = live.says(asks(
        json!({"subtype": "scan_retina", "message": "Look here"}),
    ));
    assert_eq!(lines.len(), 1);
    let response = &lines[0]["response"];
    assert_eq!(response["subtype"], "error");
    assert_eq!(response["request_id"], "asked");
    assert_eq!(
        live.chat.shown(),
        [
            "> go",
            "unknown scan_retina: Look here? Unsupported",
            "= Running"
        ]
    );
}

#[test]
fn a_tool_it_does_not_know_asks_like_any_other() {
    let mut live = running();
    let input = json!({"depth": 3, "at": "/condr-chat/work/hole"});
    live.says(may_it(
        "Dig",
        input.clone(),
        json!({"decision_reason": "No rule."}),
    ));
    let entry = EntryId::new("call:ask");
    let request = live.chat.entry("call:ask").request().unwrap().clone();
    let RequestKind::Permission {
        tool,
        title,
        reason,
        input: shown,
        ..
    } = &request.kind
    else {
        panic!("{request:?}");
    };
    assert_eq!((tool.as_str(), title.as_str()), ("Dig", "Dig"));
    assert_eq!(reason.as_deref(), Some("No rule."));
    assert!(shown.contains("\"depth\": 3"), "{shown}");
    let line = live.answer(&entry, &RequestAnswer::Allow);
    assert_eq!(
        line["response"]["response"],
        json!({"behavior": "allow", "updatedInput": input})
    );
    // It is answered once.
    assert!(
        live.does(|adapter, out| adapter.answer(&entry, &RequestAnswer::Allow, out))
            .is_empty()
    );
}

#[test]
fn always_is_one_of_the_rules_the_cli_suggests() {
    let suggestions = json!([
        {"type": "addRules", "behavior": "allow", "destination": "session",
            "rules": [{"toolName": "Dig", "ruleContent": "a:*"}, {"toolName": "Fill"}]},
        {"type": "addRules", "behavior": "allow", "destination": "projectSettings",
            "rules": [{"toolName": "Dig"}]},
        {"type": "addRules", "behavior": "allow", "destination": "userSettings",
            "rules": [{"toolName": "Dig"}]},
        {"type": "addRules", "behavior": "deny", "destination": "session",
            "rules": [{"toolName": "Dig"}]},
        {"type": "bury", "destination": "session"},
    ]);
    let request = may_it(
        "Dig",
        json!({}),
        json!({"permission_suggestions": suggestions}),
    );
    let mut live = running();
    live.says(request.clone());
    let options = live
        .chat
        .entry("call:ask")
        .request()
        .unwrap()
        .options
        .clone();
    let rules: Vec<_> = options
        .iter()
        .map(|option| {
            let rule = option.rule.as_ref();
            let rule = rule.map(|rule| (rule.text.as_str(), rule.reach, rule.in_terminal));
            (option.id.as_str(), rule)
        })
        .collect();
    assert_eq!(
        rules,
        [
            ("allow", None),
            (
                "always:0",
                Some(("Dig(a:*), Fill", RuleReach::Conversation, false))
            ),
            ("always:1", Some(("Dig", RuleReach::SharedFolder, true))),
            ("always:2", Some(("Dig", RuleReach::Everywhere, true))),
            ("deny", None),
        ]
    );
    let line = live.answer(&EntryId::new("call:ask"), &option("always:1"));
    assert_eq!(
        line["response"]["response"]["updatedPermissions"],
        json!([suggestions[1]])
    );

    // The CLI says when none may be offered.
    let mut live = running();
    let mut request = request;
    request["request"]["suppress_always_allow_rule"] = true.into();
    live.says(request);
    let options = live.chat.entry("call:ask").request().unwrap().options.len();
    assert_eq!(options, 2);
}

#[test]
fn what_is_not_an_approval_denies() {
    let reason = |answer: &RequestAnswer| {
        let mut live = running();
        live.says(may_it("Dig", json!({}), json!({})));
        let entry = EntryId::new("call:ask");
        let line = live.does(|adapter, out| adapter.answer(&entry, answer, out));
        let response = line[0]["response"]["response"].clone();
        assert_eq!(response["behavior"], "deny", "{answer:?}");
        text(&response, "message").to_owned()
    };
    let said = |reason: &str| RequestAnswer::Deny {
        reason: Some(reason.to_owned()),
    };
    assert_eq!(reason(&said("Not today.")), "Not today.");
    // It wants some reason.
    assert!(!reason(&said(" ")).trim().is_empty());
    assert!(!reason(&RequestAnswer::Deny { reason: None }).is_empty());
    reason(&option("always:0"));
    reason(&option("never heard of"));
    reason(&RequestAnswer::Answers(BTreeMap::new()));
}

#[test]
fn a_question_is_not_allowed_without_its_answers() {
    let questions = json!({"questions": [{"question": "Which?", "header": "Pick",
        "options": [{"label": "A", "description": "First", "preview": "# A"}]}]});
    let mut live = running();
    live.says(may_it("AskUserQuestion", questions, json!({})));
    let request = live.chat.entry("call:ask").request().unwrap().clone();
    let RequestKind::Question { questions, .. } = &request.kind else {
        panic!("{request:?}");
    };
    let shown = &questions[0].options[0];
    assert_eq!(shown.preview.as_deref(), Some("# A"));
    assert_eq!(shown.description.as_deref(), Some("First"));
    let line = live.does(|adapter, out| {
        adapter.answer(&EntryId::new("call:ask"), &RequestAnswer::Allow, out);
    });
    assert_eq!(line[0]["response"]["response"]["behavior"], "deny");
}

#[test]
fn an_mcp_servers_form() {
    let schema = json!({"type": "object", "required": ["name"], "properties": {
        "name": {"type": "string", "title": "Name", "description": "Your name"},
        "count": {"type": "integer"},
        "share": {"type": "number"},
        "sure": {"type": "boolean"},
        "colour": {"type": "string", "enum": ["red", "blue"], "enumNames": ["Red", "Blue"]},
        "size": {"type": "string", "oneOf": [{"const": "s", "title": "Small"}]},
        "tags": {"type": "array", "items": {"type": "string", "enum": ["a", "b"]}},
        "note": {"type": "string"},
    }});
    let form = asks(json!({"subtype": "elicitation", "mcp_server_name": "asker",
        "message": "Who are you?", "mode": "form", "requested_schema": schema}));
    let mut live = running();
    live.says(form.clone());
    let request = live.chat.entry("asked").request().unwrap().clone();
    let RequestKind::Question { message, questions } = &request.kind else {
        panic!("{request:?}");
    };
    assert_eq!(message.as_deref(), Some("asker: Who are you?"));
    let asked: Vec<_> = questions
        .iter()
        .map(|it| {
            let options = it.options.iter().map(|option| option.label.as_str());
            let options = options.collect::<Vec<_>>().join("/");
            (it.id.as_str(), it.format, options, it.multiple, it.required)
        })
        .collect();
    let row = |id, format, options: &str, multiple, required| {
        (id, format, options.to_owned(), multiple, required)
    };
    assert_eq!(
        asked,
        [
            row("name", QuestionFormat::Text, "", false, true),
            row("count", QuestionFormat::Integer, "", false, false),
            row("share", QuestionFormat::Number, "", false, false),
            row("sure", QuestionFormat::Text, "true/false", false, false),
            row("colour", QuestionFormat::Text, "Red/Blue", false, false),
            row("size", QuestionFormat::Text, "Small", false, false),
            row("tags", QuestionFormat::Text, "a/b", true, false),
            row("note", QuestionFormat::Text, "", false, false),
        ]
    );
    let answers = [
        ("name", vec!["Ada"]),
        ("count", vec!["3"]),
        ("share", vec!["0.5"]),
        ("sure", vec!["true"]),
        ("colour", vec!["blue"]),
        ("tags", vec!["a", "b"]),
        ("note", vec![""]),
    ];
    let answers = answers.map(|(id, values)| {
        let values = values.into_iter().map(str::to_owned).collect();
        (id.to_owned(), values)
    });
    let line = live.answer(
        &EntryId::new("asked"),
        &RequestAnswer::Answers(answers.into()),
    );
    assert_eq!(
        line["response"]["response"],
        json!({"action": "accept", "content": {"name": "Ada", "count": 3, "share": 0.5,
            "sure": true, "colour": "blue", "tags": ["a", "b"]}})
    );

    let mut live = running();
    live.says(form);
    let deny = RequestAnswer::Deny { reason: None };
    let line = live.answer(&EntryId::new("asked"), &deny);
    assert_eq!(line["response"]["response"], json!({"action": "decline"}));

    let mut live = running();
    live.says(asks(
        json!({"subtype": "elicitation", "mcp_server_name": "asker",
        "message": "Sign in", "mode": "url", "url": "https://example.com/a"}),
    ));
    let entry = live.chat.entry("asked").clone();
    let RequestKind::Question { message, .. } = &entry.request().unwrap().kind else {
        panic!("{entry:?}");
    };
    assert!(message.as_ref().unwrap().ends_with("https://example.com/a"));
    let line = live.answer(&EntryId::new("asked"), &RequestAnswer::Allow);
    assert_eq!(line["response"]["response"]["action"], "accept");
}

#[test]
fn numbers_out_of_range_change_nothing() {
    let mut live = running();
    live.answers(
        "get_context_usage",
        json!({"totalTokens": 10, "maxTokens": 100}),
    );
    for number in [
        json!(-1),
        json!(1.5),
        json!(u64::MAX),
        json!(1e300),
        json!("9"),
        json!(null),
    ] {
        let block = json!({"type": "text", "text": "x"});
        live.says(stream(json!({"type": "message_start",
            "message": {"id": "far", "usage": {"input_tokens": number,
                "cache_read_input_tokens": number}}})));
        live.says(stream(
            json!({"type": "content_block_start", "index": number,
            "content_block": block}),
        ));
        live.says(stream(
            json!({"type": "content_block_stop", "index": number}),
        ));
        live.answers(
            "get_context_usage",
            json!({"totalTokens": number, "maxTokens": number}),
        );
        let patch = json!([{"oldStart": number, "oldLines": number, "newStart": number,
            "newLines": number, "lines": ["-a", "+b", "", "\\ No newline"]}]);
        live.says(assistant(
            &format!("u{number}"),
            "far",
            json!({"type": "tool_use", "id": "edit",
            "name": "Edit", "input": {"file_path": "/condr-chat/work/a"}}),
        ));
        live.says(json!({"type": "user", "uuid": "r", "timestamp": number,
            "message": {"content": [{"type": "tool_result", "tool_use_id": "edit"}]},
            "tool_use_result": {"structuredPatch": patch}}));
        live.says(json!({"type": "system", "subtype": "session_state_changed",
            "state": "running", "written_at": number}));
    }
    for time in [
        "",
        "x",
        "2026-99-99T99:99:99.999Z",
        "0000-00-00T00:00:00.000Z",
        "2026-01-01",
    ] {
        live.says(
            json!({"type": "system", "subtype": "informational", "level": "warning",
            "content": "x", "uuid": "i", "timestamp": time}),
        );
    }
    live.says(assistant(
        "last",
        "end",
        json!({"type": "text", "text": "Fine."}),
    ));
    let shown = live.chat.shown();
    assert_eq!(shown[shown.len() - 2], "Fine.");
}

#[test]
fn an_enormous_output_is_one_entry() {
    let mut live = running();
    live.says(assistant(
        "a",
        "reply",
        json!({"type": "tool_use", "id": "call", "name": "Bash",
        "input": {"command": "yes", "description": "Say yes"}}),
    ));
    let output = "y\n".repeat(4 * 1024 * 1024);
    live.says(json!({"type": "user", "uuid": "r",
        "message": {"content": [{"type": "tool_result", "tool_use_id": "call", "content": "y"}]},
        "tool_use_result": {"stdout": output, "stderr": ""}}));
    let entry = live.chat.entry("call");
    assert_eq!(entry.status, EntryStatus::Completed);
    // The Chat cuts it, and says how much there was.
    assert!(entry.cut.is_some_and(|bytes| bytes >= output.len() as u64));
    assert!(entry.growing_text().unwrap().starts_with("y\ny\n"));
}

#[test]
fn a_reply_shown_before_does_not_come_twice() {
    let mut live = running();
    let answer = assistant("a", "reply", json!({"type": "text", "text": "Once."}));
    live.says(answer.clone());
    live.says(json!({"type": "system", "subtype": "compact_boundary", "uuid": "c"}));
    live.says(answer);
    assert_eq!(
        live.chat.shown(),
        ["> go", "Once.", "- Compacted", "= Running"]
    );
}

#[test]
fn an_answer_began_when_its_first_word_came() {
    let mut live = running();
    live.says(stream(
        json!({"type": "message_start", "message": {"id": "reply"}}),
    ));
    let begins = json!({"type": "text", "text": ""});
    live.says(stream(
        json!({"type": "content_block_start", "index": 0, "content_block": begins}),
    ));
    let word = json!({"type": "text_delta", "text": "Slow"});
    live.says(stream(
        json!({"type": "content_block_delta", "index": 0, "delta": word}),
    ));
    assert_eq!(live.chat.shown(), ["> go", "Slow [Running]", "= Running"]);
    let began = live.chat.entry("reply:0").at;
    let mut whole = assistant("a", "reply", json!({"type": "text", "text": "Slowly."}));
    whole["timestamp"] = "2126-01-01T00:00:00.000Z".into();
    live.says(whole);
    let entry = live.chat.entry("reply:0");
    assert_eq!(entry.at, began);
    assert!(entry.ended_at > began);
}

#[test]
fn a_tool_call_shows_before_its_arguments_are_whole() {
    let mut live = running();
    live.says(stream(
        json!({"type": "message_start", "message": {"id": "reply"}}),
    ));
    live.says(stream(json!({"type": "content_block_start", "index": 0,
        "content_block": {"type": "tool_use", "id": "call", "name": "Write", "input": {}}})));
    assert_eq!(live.chat.entry("call").status, EntryStatus::Running);
    live.says(assistant(
        "a",
        "reply",
        json!({"type": "tool_use", "id": "call", "name": "Write",
        "input": {"file_path": "/condr-chat/work/deep/a.txt", "content": "one\n"}}),
    ));
    // By then it is one call still, with its path as the Chat's directory has it.
    assert_eq!(
        live.chat.shown(),
        [
            "> go",
            "Edit Write: deep/a.txt Added deep/a.txt +1 -0 [Running]",
            "= Running"
        ]
    );
}

#[test]
fn a_steered_message_an_interrupt_dropped_is_undelivered() {
    let mut live = running();
    let steered = Message {
        id: MessageId::from_u128(2),
        parts: vec![Part::Text("and this".to_owned())],
        literal: false,
    };
    live.sends_message(steered, true);
    live.says(lifecycle(2, "queued"));
    let lines = live.does(|adapter, out| adapter.interrupt(out));
    // Else it would go on with that message once it stopped.
    assert_eq!(
        lines[0]["request"],
        json!({"subtype": "interrupt", "cancel_queued": true})
    );
    let second = uuid::Uuid::from_u128(2).to_string();
    live.answers(
        "interrupt",
        json!({"still_queued": [], "cancelled": [second]}),
    );
    live.says(lifecycle(2, "cancelled"));
    live.says(json!({"type": "result", "is_error": true, "terminal_reason": "aborted_streaming"}));
    // The first was read, so it was delivered.
    live.says(lifecycle(1, "cancelled"));
    live.state("idle");
    assert_eq!(live.chat.undelivered, [MessageId::from_u128(2)]);
    let turn = live.chat.conversation.turns().last().unwrap();
    assert_eq!(turn.outcome, TurnOutcome::Interrupted);
}

#[test]
fn a_steered_message_not_read_when_it_goes_idle_begins_the_next_turn() {
    let mut live = running();
    for (id, text) in [(2, "in time"), (3, "too late")] {
        let steered = Message {
            id: MessageId::from_u128(id),
            parts: vec![Part::Text(text.to_owned())],
            literal: false,
        };
        live.sends_message(steered, true);
    }
    live.says(lifecycle(2, "started"));
    live.says(json!({"type": "result", "is_error": false, "terminal_reason": "completed"}));
    live.state("idle");
    let third = MessageId::from_u128(3);
    assert_eq!(live.chat.unread, [third]);
    live.state("running");
    let turn = live.chat.conversation.turns().last().unwrap();
    assert_eq!(turn.id, TurnId::new(third.to_string()));
}

#[test]
fn a_turn_without_a_result_ended_nobody_knows_how() {
    let mut live = running();
    live.state("requires_action");
    live.state("running");
    live.state("idle");
    let turns: Vec<_> = live.chat.conversation.turns().cloned().collect();
    assert_eq!(turns.len(), 1);
    assert_eq!(turns[0].outcome, TurnOutcome::Unknown);
    let begun = uuid::Uuid::from_u128(1).to_string();
    assert_eq!(turns[0].id, TurnId::new(begun));
}

#[test]
fn a_literal_message_is_no_command() {
    let mut live = Live::ready();
    let mut blocks = |text: &str, literal| -> Vec<String> {
        let message = Message {
            id: condr_core::chat::MessageId::from_uuid(uuid::Uuid::new_v4()),
            parts: vec![Part::Text(text.to_owned())],
            literal,
        };
        let line = live.sends_message(message, false);
        let blocks = line["message"]["content"].as_array().unwrap().iter();
        blocks
            .map(|block| block["text"].as_str().unwrap().to_owned())
            .collect()
    };
    let text = "/clear the cache\n\nIt grows.";
    assert_eq!(blocks(text, false), [text]);
    // It takes a command from the last block alone, and hands on both as they are.
    assert_eq!(blocks(text, true), ["/", "clear the cache\n\nIt grows."]);
    assert_eq!(blocks("//", true), ["//"]);
    assert_eq!(blocks("Fix it", true), ["Fix it"]);
}

#[test]
fn how_a_message_is_written() {
    let mut live = Live::ready();
    let file = |path: &str, folder| Part::File {
        path: path.to_owned(),
        folder,
    };
    let line = live.sends_message(
        Message {
            id: MessageId::from_u128(1),
            parts: vec![
                Part::Text("Compare".to_owned()),
                file("src/main.rs", false),
                Part::Text(" with ".to_owned()),
                file("docs", true),
                Part::Image {
                    mime: "image/png".to_owned(),
                    base64: "QUJD".to_owned(),
                },
                Part::Text(" and ".to_owned()),
                file("/etc/my hosts", false),
            ],
            literal: false,
        },
        false,
    );
    let content = &line["message"]["content"];
    assert_eq!(content[0]["source"]["data"], "QUJD");
    assert_eq!(
        content[1]["text"],
        r#"Compare @"src/main.rs" with @"docs/" and @"/etc/my hosts""#
    );
    assert_eq!(content.as_array().unwrap().len(), 2);
    // The record has only that text, and it reads as what was sent.
    let uuid = uuid::Uuid::from_u128(1).to_string();
    let Said::Message(message) = content::said(&uuid, content) else {
        panic!("a message");
    };
    let reference = |path: &str, folder| MessagePart::Reference {
        path: RelativePathBuf::from(path),
        folder,
    };
    assert_eq!(
        message.parts[1..],
        [
            MessagePart::Text("Compare ".to_owned()),
            reference("src/main.rs", false),
            MessagePart::Text(" with ".to_owned()),
            reference("docs", true),
            MessagePart::Text(" and ".to_owned()),
            MessagePart::File("/etc/my hosts".to_owned()),
        ]
    );
    // An address is none.
    let mail = json!([{"type": "text", "text": "to me@\"home\", @\"open"}]);
    let Said::Message(message) = content::said("", &mail) else {
        panic!("a message");
    };
    assert_eq!(message.parts.len(), 1);
}

#[test]
fn what_it_starts_with() {
    let settings = Settings {
        mode: Some("plan".to_owned()),
        model: Some("opus".to_owned()),
        effort: Some("high".to_owned()),
        ..Settings::default()
    };
    let live = Live::ready_with(settings, |_| {});
    let (arguments, variables) = live.adapter.command();
    assert_eq!(
        arguments,
        [
            "--session-id",
            SESSION,
            "--model",
            "opus",
            "--effort",
            "high"
        ]
    );
    let names: Vec<_> = variables.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(
        names,
        [
            "CLAUDE_CODE_EMIT_SESSION_STATE_EVENTS",
            "CLAUDE_AGENT_SDK_CLIENT_APP"
        ]
    );
    // An argument would take away a bypass the person's own settings start with.
    let asked: Vec<_> = live.written.iter().map(|line| &line["request"]).collect();
    assert_eq!(
        asked[1],
        &json!({"subtype": "set_permission_mode", "mode": "plan"})
    );
    assert!(live.chat.ready);
}

#[test]
fn only_the_modes_it_has_now() {
    let modes = |live: &Live| -> Vec<_> {
        let modes = live.chat.offer.modes.iter();
        modes.map(|mode| mode.id.clone()).collect()
    };
    let live = Live::ready();
    assert_eq!(modes(&live), ["default", "acceptEdits", "plan", "auto"]);
    let bypass = |answer: &mut Value| {
        answer["current_permission_mode"] = "bypassPermissions".into();
        for model in answer["models"].as_array_mut().unwrap() {
            model["supportsAutoMode"] = false.into();
        }
    };
    let mut live = Live::ready_with(Settings::default(), bypass);
    let all = ["default", "acceptEdits", "plan", "bypassPermissions"];
    assert_eq!(modes(&live), all);
    // It can go back to it.
    live.says(json!({"type": "system", "subtype": "status", "permissionMode": "default"}));
    assert_eq!(live.chat.settings.mode.as_deref(), Some("default"));
    assert_eq!(modes(&live), all);
}

#[test]
fn a_change_it_refuses_is_said_and_undone() {
    let mut live = Live::ready();
    live.answers(
        "get_settings",
        json!({"applied": {"model": "claude-opus-5-6", "effort": "high"}}),
    );
    let before = live.chat.settings.clone();
    assert_eq!(before.model.as_deref(), Some("default"));
    assert_eq!(before.effort.as_deref(), Some("high"));
    let change = Settings {
        model: Some("nonsense".to_owned()),
        ..Settings::default()
    };
    live.does(|adapter, out| adapter.change(&change, out));
    let id = live.asked("set_model");
    live.chat.settings = Settings::default();
    let lines = live.says(json!({"type": "control_response", "response": {
        "subtype": "error", "request_id": id, "error": "There is no such model."}}));
    assert_eq!(lines[0]["request"]["subtype"], "get_settings");
    live.answers(
        "get_settings",
        json!({"applied": {"model": "claude-opus-5-6", "effort": "high"}}),
    );
    assert_eq!(live.chat.settings, before);
    let said = live.chat.conversation.entries().last().unwrap();
    let EntryContent::Marker(marker) = &said.content else {
        panic!("{said:?}");
    };
    assert_eq!(marker.kind, MarkerKind::Notice);
    assert_eq!(marker.text, "There is no such model.");
}

/// Of the recorded models only `fable` has Fast mode, so a Turn needs one that does.
fn fast(speed: Option<&str>, ultracode: Option<bool>) -> Live {
    let settings = Settings {
        model: Some("quick".into()),
        speed: speed.map(str::to_owned),
        ultracode,
        ..Settings::default()
    };
    let mut live = Live::ready_with(settings, |answer| {
        answer["models"] = json!([
            {"value": "quick", "displayName": "Quick", "supportsFastMode": true},
            {"value": "slow", "displayName": "Slow"},
        ]);
    });
    if speed.is_some() || ultracode.is_some() {
        live.answers("apply_flag_settings", json!({}));
    }
    live.answers(
        "get_settings",
        json!({"applied": {"model": "quick", "effort": "high", "ultracode": ultracode,
            "ultracodeAvailable": true}}),
    );
    live
}

fn flags(lines: &[Value]) -> Vec<&Value> {
    let flags = lines.iter().map(|line| &line["request"]["settings"]);
    flags.filter(|flags| flags.is_object()).collect()
}

fn change(live: &mut Live, settings: Settings) -> Vec<Value> {
    live.does(|adapter, out| adapter.change(&settings, out))
}

#[test]
fn fast_and_ultracode_are_flags_given_after_the_handshake() {
    let live = fast(Some("fast"), Some(true));
    let given = json!({"fastMode": true, "ultracode": true});
    assert_eq!(flags(&live.written), [&given]);
    assert_eq!(live.chat.settings.speed.as_deref(), Some("fast"));
    assert_eq!(live.chat.settings.ultracode, Some(true));
    assert!(live.chat.offer.abilities.ultracode);
    let speeds = |model: &ChatModel| model.speeds.len();
    let speeds: Vec<_> = live.chat.offer.models.iter().map(speeds).collect();
    assert_eq!(speeds, [1, 0]);

    // Nothing is asked for what was never changed, and the speed is told all the same.
    let mut live = fast(None, None);
    assert!(flags(&live.written).is_empty());
    assert_eq!(live.chat.settings.speed.as_deref(), Some("standard"));
    // The effort alone would switch Ultracode off.
    let effort = || Settings {
        effort: Some("low".into()),
        ..Settings::default()
    };
    let lines = change(&mut live, effort());
    assert_eq!(flags(&lines), [&json!({"effortLevel": "low"})]);
    let ultracode = Settings {
        ultracode: Some(true),
        ..Settings::default()
    };
    change(&mut live, ultracode);
    let lines = change(&mut live, effort());
    let both = json!({"effortLevel": "low", "ultracode": true});
    assert_eq!(flags(&lines), [&both]);
}

#[test]
fn a_terminal_goes_on_with_fast_and_ultracode() {
    let settings = Settings {
        effort: Some("low".into()),
        speed: Some("standard".into()),
        ultracode: Some(true),
        ..Settings::default()
    };
    let flags = r#"{"fastMode":false,"ultracode":true}"#;
    let arguments = Claude::default().in_terminal(&settings);
    assert_eq!(arguments, ["--effort", "low", "--settings", flags]);
}

/// Whether Fast took effect is known when a Turn is over, from its last `result`.
#[test]
fn fast_that_did_not_take_effect_is_said_and_switched_off_unless_it_may_pass() {
    let said = |live: &Live| -> Vec<String> {
        let entries = live.chat.conversation.entries();
        let markers = entries.filter_map(|entry| match &entry.content {
            EntryContent::Marker(marker) => Some(format!("{:?} {}", marker.kind, marker.text)),
            _ => None,
        });
        markers.collect()
    };
    let turn = |live: &mut Live, state: Value, during: Option<Settings>| {
        live.state("running");
        if let Some(settings) = during {
            change(live, settings);
        }
        // Mid-Turn it may say either.
        let unlike = json!({"type": "result", "subtype": "success", "fast_mode_state": "off",
            "fast_mode_disabled_reason": "pending"});
        live.says(unlike);
        let mut result = json!({"type": "result", "subtype": "success"});
        for (key, value) in state.as_object().unwrap() {
            result[key] = value.clone();
        }
        live.says(result);
        live.state("idle")
    };
    let on = || json!({"fast_mode_state": "on"});
    let off = |why: &str| json!({"fast_mode_state": "off", "fast_mode_disabled_reason": why});

    // It may pass: said once until it is back, and left on.
    let mut live = fast(Some("fast"), None);
    turn(&mut live, on(), None);
    assert!(said(&live).is_empty());
    let cooldown = || json!({"fast_mode_state": "cooldown"});
    for state in [cooldown(), cooldown(), on(), off("network_error")] {
        let lines = turn(&mut live, state, None);
        assert!(flags(&lines).is_empty());
    }
    let mut lines = vec!["FastUnavailable cooldown", "FastUnavailable network_error"];
    assert_eq!(said(&live), lines);
    assert_eq!(live.chat.settings.speed.as_deref(), Some("fast"));

    // Changed under way, it says nothing of either.
    let again = Settings {
        speed: Some("fast".into()),
        ..Settings::default()
    };
    turn(&mut live, off("free"), Some(again));
    assert_eq!(said(&live), lines);

    // It will not pass.
    let switched = turn(&mut live, off("extra_usage_disabled"), None);
    assert_eq!(flags(&switched), [&json!({"fastMode": false})]);
    live.answers("apply_flag_settings", json!({}));
    live.answers("get_settings", json!({"applied": {"model": "quick"}}));
    lines.push("FastUnavailable extra_usage_disabled");
    assert_eq!(said(&live), lines);
    assert_eq!(live.chat.settings.speed.as_deref(), Some("standard"));
    turn(&mut live, off("sdk_opt_in_required"), None);
    assert_eq!(said(&live), lines);

    // A model without it is no reason to say anything.
    let mut live = fast(Some("fast"), None);
    live.says(json!({"type": "system", "subtype": "init", "model": "slow",
        "permissionMode": "default"}));
    turn(&mut live, off(""), None);
    assert!(said(&live).is_empty());
}

#[test]
fn the_model_is_named_as_it_was_chosen() {
    let models = |answer: &mut Value| {
        answer["models"] = json!([
            {"value": "default", "resolvedModel": "claude-opus-5-6", "displayName": "Default",
                "supportedEffortLevels": ["low", "high"]},
            {"value": "opus", "resolvedModel": "claude-opus-5-6", "displayName": "Opus"},
        ]);
    };
    let used = |chosen: Option<&str>, model: &str| {
        let settings = Settings {
            model: chosen.map(str::to_owned),
            ..Settings::default()
        };
        let mut live = Live::ready_with(settings, models);
        live.answers("get_settings", json!({"applied": {"model": model}}));
        live.chat.settings.model.clone().unwrap()
    };
    assert_eq!(used(Some("opus"), "claude-opus-5-6"), "opus");
    assert_eq!(used(None, "claude-opus-5-6"), "default");
    assert_eq!(used(Some("opus"), "claude-old-1"), "claude-old-1");
    let live = Live::ready_with(Settings::default(), models);
    let model = &live.chat.offer.models[0];
    let efforts: Vec<_> = model.efforts.iter().map(|it| it.id.as_str()).collect();
    assert_eq!(
        (model.label.as_str(), efforts),
        ("Default", vec!["low", "high"])
    );
}

#[test]
fn the_context_fills_as_it_works() {
    let mut live = running();
    live.answers(
        "get_context_usage",
        json!({"totalTokens": 10, "maxTokens": 100}),
    );
    live.says(stream(
        json!({"type": "message_start", "message": {"id": "reply",
        "usage": {"input_tokens": 1, "cache_read_input_tokens": 20,
            "cache_creation_input_tokens": 5}}}),
    ));
    let context = live.chat.context.unwrap();
    assert_eq!((context.used, context.total), (26, 100));
    // It is counted again at the end.
    let lines = live.state("idle");
    let asked = lines.iter().map(|line| &line["request"]["subtype"]);
    assert!(asked.into_iter().any(|kind| kind == "get_context_usage"));
}

/// It makes no title from less than ten characters, and answers with the one it has.
#[test]
fn a_title_is_asked_for_until_there_is_one() {
    let asked = |live: &mut Live| {
        live.says(json!({"type": "result", "is_error": false, "terminal_reason": "completed"}));
        let lines = live.state("idle");
        let mut asked = lines.iter().map(|line| &line["request"]);
        let request = asked.find(|request| request["subtype"] == "generate_session_title");
        request.map(|request| request["description"].as_str().unwrap().to_owned())
    };
    let mut live = running();
    assert_eq!(asked(&mut live).as_deref(), Some("go"));
    live.answers("generate_session_title", json!({"title": null}));
    assert_eq!(live.chat.title, None);
    live.sends(3, "fix the login");
    live.state("running");
    assert_eq!(asked(&mut live).as_deref(), Some("go\n\nfix the login"));
    live.answers("generate_session_title", json!({"title": "Fix login"}));
    assert_eq!(live.chat.title.as_deref(), Some("Fix login"));
    live.sends(4, "more");
    live.state("running");
    assert_eq!(asked(&mut live), None);

    // The person's own is one too.
    let mut live = running();
    live.says(json!({"type": "system", "subtype": "session_title_changed", "title": "Mine"}));
    assert_eq!(live.chat.title.as_deref(), Some("Mine"));
    assert_eq!(asked(&mut live), None);
}

#[test]
fn a_version_too_old_says_which_is_needed() {
    let old = |answer: &mut Value| answer["claude_code_version"] = "2.1.295".into();
    let mut live = Live::ready_with(Settings::default(), old);
    assert!(!live.chat.ready);
    let problem = live.chat.problem.clone().expect("a problem");
    assert_eq!(problem.kind, ChatProblemKind::TooOld);
    assert_eq!(problem.needed.as_deref(), Some("2.1.296"));
    assert_eq!(problem.found.as_deref(), Some("2.1.295"));
    assert_eq!(live.adapter.ended(""), Some(problem));
    for enough in ["2.1.296", "2.2.0", "3.0.0-beta.1"] {
        let version = |answer: &mut Value| answer["claude_code_version"] = enough.into();
        assert!(
            Live::ready_with(Settings::default(), version).chat.ready,
            "{enough}"
        );
    }
    // Those before the floor do not name themselves in the handshake.
    let unnamed = |answer: &mut Value| answer["claude_code_version"] = Value::Null;
    let live = Live::ready_with(Settings::default(), unnamed);
    assert!(!live.chat.ready);
    let problem = live.chat.problem.clone().expect("a problem");
    assert_eq!(problem.kind, ChatProblemKind::TooOld);
    assert_eq!(problem.found, None);
}

#[test]
fn a_key_or_another_provider_is_a_sign_in() {
    for account in [
        json!({"tokenSource": "none", "apiKeySource": "ANTHROPIC_API_KEY", "apiProvider": "firstParty"}),
        json!({"tokenSource": "none", "apiProvider": "bedrock"}),
        json!({"tokenSource": "claude.ai", "apiProvider": "firstParty"}),
        json!(null),
    ] {
        let account = |answer: &mut Value| answer["account"] = account;
        assert!(Live::ready_with(Settings::default(), account).chat.ready);
    }
}

#[test]
fn why_a_process_ended() {
    let start = || {
        let conversation = adapter::StartFrom::Resume(SESSION.to_owned());
        Live::start(&Claude::default(), conversation, Settings::default())
    };
    let ended = |stderr: &str| start().adapter.ended(stderr).expect("a problem");
    let gone = ended(&format!(
        "No conversation found with session ID: {SESSION}\n"
    ));
    assert_eq!(gone.kind, ChatProblemKind::ConversationGone);
    let held = ended(&format!("Error: Session ID {SESSION} is already in use.\n"));
    assert_eq!(held.kind, ChatProblemKind::HeldElsewhere);
    let old = ended("error: unknown option '--permission-prompt-tool'\n");
    assert_eq!(old.kind, ChatProblemKind::TooOld);
    assert_eq!(old.needed.as_deref(), Some("2.1.296"));
    assert_eq!(old.found, None);
    let broken = ended("dyld: missing symbol\n");
    assert_eq!(broken.kind, ChatProblemKind::StartFailed);
    assert_eq!(broken.message, "dyld: missing symbol");
    for (reason, kind) in [
        ("org_signin_ended", ChatProblemKind::NotSignedIn),
        ("session_held_by_background", ChatProblemKind::HeldElsewhere),
        ("cli_version_too_old", ChatProblemKind::TooOld),
        ("something_new", ChatProblemKind::StartFailed),
    ] {
        let mut live = start();
        live.says(
            json!({"type": "result", "is_error": true, "startup_failure_reason": reason,
            "errors": ["It did not start."]}),
        );
        let problem = live.chat.problem.clone().expect("a problem");
        assert_eq!(
            (problem.kind, problem.message.as_str()),
            (kind, "It did not start.")
        );
    }
    // Later it is only a process that was lost.
    assert_eq!(Live::ready().adapter.ended("Killed"), None);
}

#[test]
fn background_tasks_are_those_of_the_agents_own_whatever_comes_first() {
    let task = |id: &str, kind: &str, name: &str| json!({"task_id": id, "task_type": kind, "description": name});
    let list = |tasks: Value| json!({"type": "system", "subtype": "background_tasks_changed", "tasks": tasks});
    let mut live = running();
    live.says(assistant(
        "a",
        "reply",
        json!({"type": "tool_use", "id": "call", "name": "Bash", "input": {"command": "npm run dev"}}),
    ));
    let mut watcher = task("w", "local_bash", "Watches over the rest");
    watcher["ambient"] = true.into();
    live.says(list(json!([
        task("b", "local_bash", "npm run dev"),
        task("s", "local_agent", "Look around"),
        task("m", "workflows", ""),
        watcher,
    ])));
    let told = |live: &Live| -> Vec<_> {
        let steps = live.chat.background.iter();
        let steps = steps.map(|step| (step.entry.as_str().to_owned(), step.title.clone()));
        steps.collect()
    };
    let pair = |entry: &str, title: &str| (entry.to_owned(), title.to_owned());
    // Subagents are told of as the calls they are.
    let unknown = [pair("b", "npm run dev"), pair("m", "workflows")];
    assert_eq!(told(&live), unknown);
    live.says(
        json!({"type": "system", "subtype": "task_started", "task_id": "b", "tool_use_id": "call"}),
    );
    assert_eq!(told(&live)[0], pair("call", "npm run dev"));

    // One without a call is stopped all the same, and has nothing to show its output in.
    let asked = live.does(|adapter, out| adapter.stop_step(&EntryId::new("m"), out));
    assert_eq!(
        asked[0]["request"],
        json!({"subtype": "stop_task", "task_id": "m"})
    );
    live.says(json!({"type": "control_response", "response": {
        "subtype": "error", "request_id": asked[0]["request_id"], "error": "No task found",
    }}));
    let refused = (EntryId::new("m"), "No task found".to_owned());
    assert_eq!(live.chat.not_stopped, [refused]);

    // It is asked for what one printed once it has answered the last time.
    let asked = live.does(|adapter, out| adapter.watched(out));
    assert_eq!(asked.len(), 1);
    assert!(live.does(|adapter, out| adapter.watched(out)).is_empty());
    live.says(json!({"type": "control_response", "response": {
        "subtype": "success", "request_id": asked[0]["request_id"],
        "response": {"output": "the end", "total_bytes": 20_000, "truncated": true},
    }}));
    let entry = live.chat.conversation.entry(&EntryId::new("call")).unwrap();
    assert_eq!(entry.cut, Some(20_000));
    assert_eq!(live.does(|adapter, out| adapter.watched(out)).len(), 1);
}
