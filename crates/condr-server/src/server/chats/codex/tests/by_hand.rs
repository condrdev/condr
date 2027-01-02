//! What no recording has: a newer Codex, odd orders, refusals, and what only an MCP server or
//! a rare setting brings.

use super::*;
use condr_core::chat::{ChatAbilities, ChatProblemKind, QuestionFormat, TurnId, Until};
use std::collections::BTreeMap;

const THREAD: &str = "00000000-0000-7000-8000-c0de00000002";

impl Chat {
    fn status(&mut self, thread: &str, kind: &str) {
        let status = json!({ "type": kind });
        self.tell(
            "thread/status/changed",
            json!({ "threadId": thread, "status": status }),
        );
    }

    /// A message was sent, and Codex begins `turn` with it.
    fn begins(&mut self, turn: &str) {
        self.reply(
            "turn/start",
            json!({ "turn": { "id": turn, "status": "inProgress" } }),
        );
        self.status(THREAD, "active");
        self.tell(
            "turn/started",
            json!({ "threadId": THREAD, "turn": { "id": turn } }),
        );
    }

    /// A Chat in the middle of `turn`.
    fn in_turn(turn: &str) -> Self {
        let mut chat = Self::started();
        let message = chat.say("go");
        chat.begins(turn);
        chat.item("completed", turn, said(message));
        chat
    }

    fn item(&mut self, how: &str, turn: &str, item: Value) {
        let params = json!({ "threadId": THREAD, "turnId": turn, "item": item });
        self.tell(&format!("item/{how}"), params);
    }

    fn completes(&mut self, turn: &str, status: &str) {
        self.status(THREAD, "idle");
        let turn = json!({ "id": turn, "status": status });
        self.tell(
            "turn/completed",
            json!({ "threadId": THREAD, "turn": turn }),
        );
    }

    fn asks(&mut self, method: &str, mut params: Value) {
        params["threadId"] = json!(THREAD);
        params["turnId"] = json!("t1");
        self.receive(json!({ "id": 7, "method": method, "params": params }));
    }

    /// What Codex reads for an answer, which was sent alone.
    fn answered(&mut self) -> Value {
        let line = self.next();
        assert_eq!(line["id"], 7);
        assert!(self.lines.is_empty());
        line["result"].clone()
    }

    fn last(&self) -> &Entry {
        self.conversation.entries().next_back().unwrap()
    }

    fn changed(&mut self, mode: Option<&str>, model: Option<&str>) -> Value {
        let settings = Settings {
            mode: mode.map(str::to_owned),
            model: model.map(str::to_owned),
            ..Settings::default()
        };
        let before = self.aside.len();
        self.run(|adapter, out| adapter.change(&settings, out));
        assert_eq!(self.aside.len(), before + 1);
        let mut params = self.aside[before]["params"].clone();
        params.as_object_mut().unwrap().remove("threadId");
        params
    }
}

fn said(message: MessageId) -> Value {
    json!({
        "type": "userMessage",
        "id": format!("item of {message}"),
        "clientId": message.to_string(),
        "content": [{ "type": "text", "text": "go" }],
    })
}

fn answers(given: &[(&str, &[&str])]) -> RequestAnswer {
    let given = given.iter().map(|(id, chosen)| {
        let chosen = chosen.iter().map(|text| (*text).to_owned()).collect();
        ((*id).to_owned(), chosen)
    });
    RequestAnswer::Answers(given.collect::<BTreeMap<_, _>>())
}

#[test]
fn what_a_newer_codex_adds_is_shown_as_unknown() {
    let mut chat = Chat::in_turn("t1");
    let before = chat.events.len();
    chat.tell("hologram/updated", json!({ "threadId": THREAD, "beam": 3 }));
    // Something else than expected in every place, and more beside it.
    chat.tell(
        "item/agentMessage/delta",
        json!({ "itemId": 4, "delta": [], "new": true }),
    );
    chat.tell(
        "thread/tokenUsage/updated",
        json!({ "threadId": THREAD, "tokenUsage": "many" }),
    );
    chat.receive(json!({ "id": 99, "result": null }));
    chat.receive(json!("nonsense"));
    assert_eq!(chat.events.len(), before);

    chat.item(
        "completed",
        "t1",
        json!({ "type": "hologram", "id": "h", "beam": 3 }),
    );
    chat.item(
        "completed",
        "t1",
        json!({ "type": "commandExecution", "id": "c", "command": "x", "status": "teleported" }),
    );
    chat.asks(
        "item/hologram/requestApproval",
        json!({ "reason": "Beam?" }),
    );
    let refusal = chat.next();
    assert_eq!(
        (&refusal["id"], &refusal["error"]["code"]),
        (&json!(7), &json!(-32601))
    );
    assert!(chat.lines.is_empty());
    chat.completes("t1", "evaporated");
    assert_eq!(
        chat.shown(),
        "\
-- Unknown
user says: go
unknown hologram (Unknown)
Run Bash: x (Unknown)
asks something unknown = unsupported (Unknown)
"
    );
    assert_eq!(chat.last().summary, "item/hologram/requestApproval: Beam?");
}

#[test]
fn a_command_left_running_after_its_turn_is_told_until_it_ends() {
    let mut chat = Chat::in_turn("t1");
    let command = |id: &str, command: &str, status: &str| {
        json!({
            "type": "commandExecution", "id": id, "command": format!("/bin/zsh -lc '{command}'"),
            "status": status, "commandActions": [],
        })
    };
    chat.item("started", "t1", command("a", "make", "inProgress"));
    chat.item("completed", "t1", command("a", "make", "completed"));
    chat.item("started", "t1", command("b", "npm run dev", "inProgress"));
    chat.completes("t1", "completed");
    assert_eq!(chat.background[0].title, "npm run dev");
    chat.item("completed", "t1", command("b", "npm run dev", "failed"));
    assert!(chat.background.is_empty());
}

#[test]
fn an_enormous_output_goes_on_as_what_is_new() {
    let mut chat = Chat::in_turn("t1");
    let command = |status: &str, output: Value| {
        json!({
            "type": "commandExecution", "id": "c", "command": "/bin/zsh -lc 'yes'",
            "status": status, "commandActions": [], "aggregatedOutput": output,
        })
    };
    chat.item("started", "t1", command("inProgress", Value::Null));
    let before = chat.events.len();
    let piece = "y\n".repeat(4096);
    for _ in 0..1000 {
        chat.tell(
            "item/commandExecution/outputDelta",
            json!({ "threadId": THREAD, "turnId": "t1", "itemId": "c", "delta": piece }),
        );
    }
    let more = &chat.events[before..];
    let appended = |event: &Event| matches!(event, Event::Append { text, .. } if *text == piece);
    assert_eq!(more.len(), 1000);
    assert!(more.iter().all(appended));
    chat.item(
        "completed",
        "t1",
        command("completed", json!(piece.repeat(1000))),
    );
    let command = chat.last();
    assert_eq!(command.status, EntryStatus::Completed);
    assert!(command.cut.unwrap() > 8_000_000);
}

#[test]
fn an_answer_to_a_request_may_come_after_what_it_began() {
    let mut chat = Chat::started();
    let message = chat.say("go");
    let asked = chat.next();
    chat.status(THREAD, "active");
    chat.tell(
        "turn/started",
        json!({ "threadId": THREAD, "turn": { "id": "t1" } }),
    );
    chat.item("completed", "t1", said(message));
    chat.item(
        "completed",
        "t1",
        json!({ "type": "agentMessage", "id": "a", "text": "Done." }),
    );
    // Its Turn says how it went before the thread says it is idle.
    let turn = json!({ "id": "t1", "status": "completed" });
    chat.tell(
        "turn/completed",
        json!({ "threadId": THREAD, "turn": turn }),
    );
    assert!(chat.turn.is_some());
    chat.receive(json!({ "id": asked["id"], "result": { "turn": { "id": "t1" } } }));
    chat.status(THREAD, "idle");
    assert_eq!(chat.shown(), "-- Completed\nuser says: go\nanswer: Done.\n");
    assert_eq!(chat.conversation.turns().count(), 1);
}

#[test]
fn a_turn_that_never_says_how_it_went_ends_with_the_next() {
    let mut chat = Chat::in_turn("t1");
    chat.status(THREAD, "idle");
    chat.status(THREAD, "active");
    chat.tell(
        "turn/started",
        json!({ "threadId": THREAD, "turn": { "id": "t2" } }),
    );
    let outcomes: Vec<TurnOutcome> = chat.conversation.turns().map(|turn| turn.outcome).collect();
    assert_eq!(outcomes, [TurnOutcome::Unknown, TurnOutcome::Running]);
}

/// The process up to where it says what Codex knows of the folder.
fn with_projects(projects: Value) -> Chat {
    let mut chat = Chat::new(adapter(Which::New("ours".into()), false));
    chat.projects = projects;
    chat.shake_hands();
    chat
}

#[test]
fn a_folder_nobody_decided_on_waits_for_the_person() {
    let mut chat = with_projects(json!({ "/elsewhere": { "trust_level": "trusted" } }));
    let problem = chat.problem.as_ref().unwrap();
    assert_eq!(problem.kind, ChatProblemKind::FolderNotTrusted);
    assert!(chat.lines.is_empty() && !chat.ready);

    chat.run(|adapter, out| adapter.trust(out));
    let asked = chat.next();
    assert_eq!(asked["method"], "config/value/write");
    let work = std::path::absolute(WORK).unwrap();
    let work = work.to_str().unwrap().replace('\\', r"\\");
    assert_eq!(
        asked["params"],
        json!({
            "keyPath": format!("projects.\"{work}\".trust_level"),
            "value": "trusted",
            "mergeStrategy": "upsert",
        })
    );
    chat.receive(json!({ "id": asked["id"], "result": {} }));
    chat.reply("thread/start", answer_to("answer.jsonl", "thread/start"));
    assert!(chat.ready);
}

#[test]
fn a_consent_codex_does_not_take_is_asked_for_again() {
    let mut chat = with_projects(json!({}));
    chat.problem = None;
    chat.run(|adapter, out| adapter.trust(out));
    chat.refuse("config/value/write", "config.toml is read-only");
    let problem = chat.problem.as_ref().unwrap();
    assert_eq!(problem.kind, ChatProblemKind::FolderNotTrusted);
    assert_eq!(problem.message, "config.toml is read-only");
    assert!(chat.lines.is_empty());
}

#[test]
fn a_folder_the_person_distrusts_was_decided_on() {
    let mut chat = with_projects(json!({ WORK: { "trust_level": "untrusted" } }));
    assert_eq!(chat.next()["method"], "thread/start");
}

#[test]
fn an_old_codex_says_which_is_needed() {
    let mut chat = Chat::new(adapter(Which::New("ours".into()), false));
    chat.reply(
        "initialize",
        json!({ "userAgent": "condr/0.164.9 (Mac OS 27.2.1; arm64)" }),
    );
    let problem = chat.problem.as_ref().unwrap();
    assert_eq!(problem.kind, ChatProblemKind::TooOld);
    assert_eq!(problem.found.as_deref(), Some("0.164.9"));
    assert_eq!(problem.needed.as_deref(), Some("0.165.0"));
    assert!(chat.lines.is_empty());

    // One from before `app-server` ends with its usage.
    let mut chat = Chat::new(adapter(Which::New("ours".into()), false));
    let said = "error: unrecognized subcommand 'app-server'\n";
    let problem = chat.adapter.ended(said).unwrap();
    assert_eq!(problem.kind, ChatProblemKind::TooOld);
    assert_eq!(chat.adapter.ended("Killed: 9"), None);
}

#[test]
fn what_nobody_reads_is_not_sent() {
    let mut chat = Chat::new(adapter(Which::New("ours".into()), false));
    let capabilities = &chat.next()["params"]["capabilities"];
    assert_eq!(capabilities["experimentalApi"], true);
    let left_out = capabilities["optOutNotificationMethods"]
        .as_array()
        .unwrap();
    assert!(left_out.contains(&json!("account/rateLimits/updated")));
}

#[test]
fn a_message_that_is_refused_never_reached_the_agent() {
    let mut chat = Chat::started();
    let first = chat.say("go");
    chat.refuse("turn/start", "the model is gone");
    assert_eq!(chat.undelivered, [first]);
    // A failed Turn, which holds the queue the message goes back to.
    let failed = chat.conversation.turns().last().unwrap();
    assert_eq!(
        (failed.message, failed.outcome),
        (None, TurnOutcome::Failed)
    );
    assert_eq!(failed.detail.as_deref(), Some("the model is gone"));

    let mut chat = Chat::in_turn("t1");
    let refused = message("late");
    let id = refused.id;
    chat.send(refused, true);
    chat.refuse("turn/steer", "no active turn to steer");
    // Taken, but its Turn ended before the Agent got to it.
    let dropped = message("later");
    let dropped_id = dropped.id;
    chat.send(dropped, true);
    chat.reply("turn/steer", json!({ "turnId": "t1" }));
    chat.completes("t1", "interrupted");
    assert_eq!(chat.undelivered, [id, dropped_id]);

    // There is no Turn to join.
    let nowhere = message("latest");
    let nowhere_id = nowhere.id;
    chat.send(nowhere, true);
    assert_eq!(chat.undelivered.last(), Some(&nowhere_id));
    assert!(chat.lines.is_empty());
}

#[test]
fn an_interrupt_pauses_the_goal_first() {
    let mut chat = Chat::started();
    let goal = |status: &str| json!({ "threadId": THREAD, "goal": { "status": status } });
    chat.tell("thread/goal/updated", goal("active"));
    chat.run(|adapter, out| adapter.interrupt(out));
    assert_eq!(chat.aside.last().unwrap()["params"]["status"], "paused");
    assert_eq!(chat.next()["method"], "turn/interrupt");
    let before = chat.aside.len();
    chat.run(|adapter, out| adapter.interrupt(out));
    assert_eq!(chat.aside.len(), before);
}

/// A Chat whose thread is idle again after `t1`, a subagent of which works on.
fn with_a_subagent() -> Chat {
    let mut chat = Chat::in_turn("t1");
    let starts = json!({
        "type": "subAgentActivity", "id": "s", "kind": "started",
        "agentThreadId": SUBAGENT, "agentPath": "/root/look",
    });
    chat.item("completed", "t1", starts);
    chat.status(SUBAGENT, "active");
    chat.completes("t1", "completed");
    chat
}

const SUBAGENT: &str = "00000000-0000-7000-8000-c0de00000099";

#[test]
fn an_interrupt_ends_the_subagents_that_hold_a_turn_open() {
    let mut chat = with_a_subagent();
    assert!(chat.turn.is_some());
    chat.run(|adapter, out| adapter.interrupt(out));
    // Codex interrupts none with the thread that started it.
    let threads: Vec<Value> = chat
        .lines
        .drain(..)
        .map(|line| line["params"].clone())
        .collect();
    let of = |thread: &str| json!({ "threadId": thread, "turnId": "" });
    assert_eq!(threads, [of(THREAD), of(SUBAGENT)]);
    chat.status(SUBAGENT, "idle");
    assert_eq!(chat.turn, None);
    let ended = chat.conversation.turns().last().unwrap();
    assert_eq!(ended.outcome, TurnOutcome::Interrupted);
    // It has ended, and is not asked to again.
    chat.run(|adapter, out| adapter.interrupt(out));
    assert_eq!(chat.lines.len(), 1);
}

#[test]
fn a_turn_its_subagents_hold_open_ends_with_the_next() {
    let mut chat = with_a_subagent();
    // Codex goes on by itself.
    chat.status(THREAD, "active");
    let begun = json!({ "threadId": THREAD, "turn": { "id": "t2" } });
    chat.tell("turn/started", begun);
    let outcomes = |chat: &Chat| -> Vec<TurnOutcome> {
        chat.conversation.turns().map(|turn| turn.outcome).collect()
    };
    assert_eq!(
        outcomes(&chat),
        [TurnOutcome::Completed, TurnOutcome::Running]
    );
    chat.completes("t2", "completed");
    assert!(chat.turn.is_some(), "the subagent works on");
    chat.status(SUBAGENT, "idle");
    assert_eq!(outcomes(&chat), [TurnOutcome::Completed; 2]);
}

/// Codex refuses one then, since for it that Turn is over.
#[test]
fn a_turn_only_its_subagents_hold_open_takes_no_message() {
    let mut chat = with_a_subagent();
    assert!(!chat.offer.abilities.steer);
    // Codex goes on by itself.
    let begun = json!({ "threadId": THREAD, "turn": { "id": "t2" } });
    chat.tell("turn/started", begun);
    assert!(chat.offer.abilities.steer);
    chat.completes("t2", "completed");
    assert!(!chat.offer.abilities.steer);
    chat.status(SUBAGENT, "idle");
    assert!(chat.offer.abilities.steer);
}

#[test]
fn a_subagent_at_work_outside_any_turn_is_a_turn() {
    let mut chat = with_a_subagent();
    chat.status(SUBAGENT, "idle");
    assert_eq!(chat.turn, None);
    chat.status(SUBAGENT, "active");
    assert!(chat.turn.is_some());
    chat.status(SUBAGENT, "idle");
    assert_eq!(chat.turn, None);
    let last = chat.conversation.turns().last().unwrap();
    assert_eq!((last.message, last.outcome), (None, TurnOutcome::Completed));

    // The Turn of a message on its way is the message's.
    let message = chat.say("more");
    chat.status(SUBAGENT, "active");
    assert_eq!(chat.turn, None);
    chat.begins("t2");
    assert_eq!(
        chat.conversation.turns().last().unwrap().message,
        Some(message)
    );
}

#[test]
fn each_mode_sets_what_it_does_in_the_terminal() {
    let mut chat = Chat::started();
    let set = |profile: &str, approvals: &str, reviewer: &str| json!({ "permissions": profile, "approvalPolicy": approvals, "approvalsReviewer": reviewer });
    for (mode, expected) in [
        ("ask-for-approval", set(":workspace", "on-request", "user")),
        (
            "approve-for-me",
            set(":workspace", "on-request", "auto_review"),
        ),
        ("full-access", set(":danger-full-access", "never", "user")),
        ("read-only", set(":read-only", "on-request", "user")),
    ] {
        assert_eq!(chat.changed(Some(mode), None), expected);
    }
    let plan = chat.changed(Some("plan"), Some("gpt-6.2-sol"));
    assert_eq!(plan["collaborationMode"]["mode"], "plan");
    assert_eq!(
        plan["collaborationMode"]["settings"]["model"],
        "gpt-6.2-sol"
    );
    assert!(plan.get("permissions").is_none());

    // Told that it plans, another mode leaves that too.
    let in_use = json!({
        "model": "gpt-6.2-sol", "approvalPolicy": "on-request", "approvalsReviewer": "user",
        "activePermissionProfile": { "id": ":workspace" },
        "collaborationMode": { "mode": "plan" },
    });
    let params = json!({ "threadId": THREAD, "threadSettings": in_use });
    chat.tell("thread/settings/updated", params);
    assert_eq!(chat.settings.mode.as_deref(), Some("plan"));
    // The model's own, since none is named.
    assert_eq!(chat.settings.effort.as_deref(), Some("low"));
    let access = chat.changed(Some("full-access"), None);
    assert_eq!(access["collaborationMode"]["mode"], "default");
    assert_eq!(access["permissions"], ":danger-full-access");
}

#[test]
fn a_mode_of_the_persons_own_is_offered_and_kept() {
    let mut chat = Chat::open(adapter(Which::Resume(THREAD.into()), false));
    let access = json!({ "granular": { "rules": true } });
    chat.reply(
        "thread/resume",
        json!({
            "thread": { "id": THREAD, "name": "Named before" }, "model": "local",
            "approvalPolicy": access, "sandbox": { "type": "workspaceWrite" },
            "collaborationMode": { "mode": "plan" },
        }),
    );
    assert_eq!(chat.title.as_deref(), Some("Named before"));
    assert_eq!(chat.session.as_deref(), Some(THREAD));
    // It went on planning when it was resumed.
    assert_eq!(chat.settings.mode.as_deref(), Some("plan"));
    assert_eq!(chat.offer.modes.last().unwrap().id, "custom");
    let set = chat.changed(Some("custom"), None);
    assert_eq!(set["approvalPolicy"], access);
    assert_eq!(set["sandboxPolicy"], json!({ "type": "workspaceWrite" }));
}

#[test]
fn fast_is_the_tier_its_model_names_so() {
    let mut chat = Chat::started();
    let models = json!({ "data": [{
        "model": "gpt-6.2-sol", "displayName": "Sol", "defaultServiceTier": "priority",
        "serviceTiers": [{ "id": "priority", "name": "Fast", "description": "2x speed" },
            { "id": "ultrafast", "name": "Ultrafast" }],
    }] });
    let models: Vec<super::super::wire::Model> =
        serde_json::from_value(models["data"].clone()).unwrap();
    let mut in_use = super::super::settings::InUse::default();
    in_use.models = Some(models);
    in_use.skills = Some(Vec::new());
    let mut speed = |tier: Value| {
        let settings = json!({ "model": "gpt-6.2-sol", "serviceTier": tier });
        in_use.updated(serde_json::from_value(settings).unwrap());
        in_use.report().speed.unwrap()
    };
    // None named is the model's own.
    let speeds = [
        Value::Null,
        json!("default"),
        json!("fast"),
        json!("ultrafast"),
    ]
    .map(&mut speed);
    assert_eq!(speeds, ["fast", "standard", "fast", "ultrafast"]);
    let offer = in_use.offer(ChatAbilities::default()).unwrap();
    let speeds = offer.models[0].speeds.iter().map(|speed| {
        let description = speed.description.as_deref();
        (speed.id.as_str(), speed.label.as_str(), description)
    });
    assert!(speeds.eq([
        ("fast", "Fast", Some("2x speed")),
        ("ultrafast", "Ultrafast", None)
    ]));

    for (speed, tier) in [("fast", "priority"), ("standard", "default")] {
        let settings = Settings {
            speed: Some(speed.into()),
            ..Settings::default()
        };
        chat.run(|adapter, out| adapter.change(&settings, out));
        assert_eq!(chat.aside.last().unwrap()["params"]["serviceTier"], tier);
        let arguments = super::super::settings::in_terminal(&settings);
        assert_eq!(arguments, ["-c".to_owned(), format!("service_tier={tier}")]);
    }
}

#[test]
fn settings_chosen_before_the_thread_are_set_with_it() {
    let mut chat = Chat::open(adapter(Which::New("ours".into()), false));
    for (mode, model) in [(Some("plan"), None), (None, Some("gpt-6.2-sol"))] {
        let settings = Settings {
            mode: mode.map(str::to_owned),
            model: model.map(str::to_owned),
            ..Settings::default()
        };
        chat.run(|adapter, out| adapter.change(&settings, out));
    }
    chat.reply("thread/start", answer_to("answer.jsonl", "thread/start"));
    let set = &chat.aside.last().unwrap()["params"];
    assert_eq!(set["model"], "gpt-6.2-sol");
    assert_eq!(set["collaborationMode"]["mode"], "plan");
}

#[test]
fn skills_that_changed_are_offered_anew() {
    let mut chat = Chat::started();
    let offers = |chat: &Chat| {
        let offers = chat.events.iter();
        offers
            .filter(|event| matches!(event, Event::Offer(_)))
            .count()
    };
    let before = offers(&chat);
    chat.tell("skills/changed", json!({}));
    assert_eq!(offers(&chat), before + 1);
}

/// The Chat knows by the Request who answered it, and so who says what goes for the answer.
#[test]
fn a_message_that_stands_for_an_answer_names_its_request() {
    let mut chat = Chat::in_turn("t1");
    chat.item("completed", "t1", asking());
    let asked = chat.waiting().unwrap().id.clone();
    chat.answer(answers(&[("0", &["Blue"])]));
    let mut sent = vec![chat.next()];
    // Its Turn was over by then, so the same goes again as one of its own.
    chat.receive(json!({ "id": sent[0]["id"], "error": { "message": "no active turn" } }));
    sent.push(chat.next());
    assert_eq!(sent[1]["method"], "turn/start");
    let sent = sent.iter().map(|line| {
        let id = line["params"]["clientUserMessageId"].as_str();
        (id.unwrap().parse().unwrap(), asked.clone())
    });
    let named = chat.events.iter().filter_map(|event| match event {
        Event::SentFor { message, request } => Some((*message, request.clone())),
        _ => None,
    });
    assert!(named.eq(sent));
}

#[test]
fn a_plan_is_sent_back_with_comments_or_passed_over() {
    let planned = || {
        let mut chat = Chat::in_turn("t1");
        let plan = json!({ "type": "plan", "id": "p", "text": "1. Think" });
        chat.item("completed", "t1", plan);
        chat.completes("t1", "completed");
        assert_eq!(chat.last().id.as_str(), "p");
        chat
    };
    let mut chat = planned();
    let before = chat.aside.len();
    chat.answer(RequestAnswer::Deny {
        reason: Some("Think more.".to_owned()),
    });
    assert_eq!(chat.next()["params"]["input"][0]["text"], "Think more.");
    // It goes on planning.
    assert_eq!(chat.aside.len(), before);

    let mut chat = planned();
    chat.option("stay");
    assert!(chat.lines.is_empty());

    let mut chat = planned();
    chat.say("Something else.");
    assert!(chat.waiting().is_none());
    assert!(chat.shown().contains("plans 1. Think = withdrawn"));

    // One that was cut off is no plan yet.
    let mut chat = Chat::in_turn("t1");
    chat.item(
        "completed",
        "t1",
        json!({ "type": "plan", "id": "p", "text": "1. Th" }),
    );
    chat.completes("t1", "interrupted");
    assert!(chat.waiting().is_none());
}

/// A conversation of two Turns, the second beginning with `item`, read again after the first
/// asked something.
fn read_again(item: Value) -> Chat {
    let turn = |id: &str| json!({ "id": id, "status": "completed" });
    let list = |method: &str, data: Value| {
        let params = json!({ "threadId": THREAD });
        json!({ "method": method, "params": params, "result": { "data": data } })
    };
    let first = said(message("go").id);
    let record = Record {
        lines: vec![
            list("thread/turns/list", json!([turn("t1"), turn("t2")])),
            list(
                "thread/items/list",
                json!([
                    { "turnId": "t1", "item": first },
                    { "turnId": "t1", "item": asking() },
                    { "turnId": "t2", "item": item },
                ]),
            ),
        ],
        old: false,
    };
    let mut chat = Chat::open(adapter(Which::Resume(THREAD.into()), true));
    record.answer(&mut chat);
    assert!(chat.loaded);
    chat
}

#[test]
fn a_question_read_again_waits_unless_the_user_went_on() {
    let went_on = [
        said(message("go").id),
        json!({ "type": "contextCompaction", "id": "c" }),
        json!({ "type": "enteredReviewMode", "id": "r", "review": "changes" }),
    ];
    for item in went_on {
        let shown = item.to_string();
        assert!(read_again(item).waiting().is_none(), "{shown}");
    }
    // Codex went on by itself, towards its goal.
    let answer = json!({ "type": "agentMessage", "id": "a", "text": "Further." });
    assert!(read_again(answer).waiting().is_some());
}

/// A message of the Agent's that asks and goes on.
fn asking() -> Value {
    json!({
        "type": "agentMessage", "id": "q", "text": "Which colour?\n- Red\n- Blue",
        "questions": [{ "title": "Which colour?", "options": ["Red", "Blue"] }],
    })
}

#[test]
fn what_an_earlier_process_asked_is_answered_through_the_next() {
    let plan = json!({ "type": "plan", "id": "p", "text": "1. Think" });
    let again = |item: Value| {
        let mut chat = Chat::in_turn("t1");
        chat.item("completed", "t1", item);
        chat.completes("t1", "completed");
        let mut next = adapter(Which::Resume(THREAD.into()), false);
        next.take_on(vec![chat.waiting().unwrap().clone()]);
        chat.restart(next);
        chat.reply("thread/resume", answer_to("resume.jsonl", "thread/resume"));
        chat
    };
    let mut chat = again(plan.clone());
    chat.answer(RequestAnswer::Allow);
    let leaves = &chat.aside.last().unwrap()["params"]["collaborationMode"];
    assert_eq!(leaves["mode"], "default");
    let begins = chat.next();
    assert_eq!(begins["method"], "turn/start");
    assert_eq!(
        begins["params"]["input"][0]["text"],
        super::super::CARRY_OUT
    );

    let mut chat = again(asking());
    chat.answer(answers(&[("0", &["Blue"])]));
    let begins = chat.next();
    assert_eq!(begins["method"], "turn/start");
    let reply = begins["params"]["input"][0]["text"].as_str().unwrap();
    assert!(reply.contains("Which colour?") && reply.contains("Blue"));

    let mut chat = again(plan);
    chat.say("Something else.");
    assert!(chat.waiting().is_none(), "it is passed over");
}

#[test]
fn a_message_sent_while_an_answer_begins_its_turn_waits_for_that_one() {
    let planned = || {
        let mut chat = Chat::in_turn("t1");
        let plan = json!({ "type": "plan", "id": "p", "text": "1. Think" });
        chat.item("completed", "t1", plan);
        chat.completes("t1", "completed");
        chat.answer(RequestAnswer::Allow);
        // Codex would take it for more of the Turn it is about to begin.
        let id = chat.say("And then?");
        assert_eq!(chat.lines.len(), 1);
        (chat, id)
    };
    let (mut chat, id) = planned();
    chat.begins("t2");
    assert_ne!(chat.conversation.turns().last().unwrap().message, Some(id));
    assert!(chat.undelivered.is_empty());
    chat.completes("t2", "completed");
    assert_eq!(chat.undelivered, [id]);

    let (mut chat, id) = planned();
    chat.refuse("turn/start", "the model is gone");
    assert_eq!(chat.undelivered, [id]);

    // The answer joined a Turn that Codex had begun by itself, so none is to come.
    let mut chat = Chat::in_turn("t1");
    let plan = json!({ "type": "plan", "id": "p", "text": "1. Think" });
    chat.item("completed", "t1", plan);
    chat.completes("t1", "completed");
    let begun = json!({ "threadId": THREAD, "turn": { "id": "t2" } });
    chat.tell("turn/started", begun);
    chat.answer(RequestAnswer::Allow);
    chat.reply("turn/start", json!({ "turn": { "id": "t2" } }));
    chat.completes("t2", "completed");
    chat.say("And then?");
    assert_eq!(chat.next()["method"], "turn/start");
}

#[test]
fn an_answer_to_a_question_in_a_message_goes_as_codex_knows_it() {
    let mut chat = Chat::in_turn("t1");
    let question = asking();
    chat.item("completed", "t1", question.clone());
    chat.answer(answers(&[("0", &["Blue"])]));
    let steer = chat.next();
    assert_eq!(steer["method"], "turn/steer");
    let reply = steer["params"]["input"][0]["text"].as_str().unwrap();
    let inner = reply
        .strip_prefix("<send_user_message_question_reply>\n")
        .and_then(|reply| reply.strip_suffix("\n</send_user_message_question_reply>"));
    let inner: Value = serde_json::from_str(inner.unwrap()).unwrap();
    assert_eq!(
        inner,
        json!([{
            "answer": "Blue",
            "question": "Which colour?",
            "questionItemId": "[\"request_user_input_async\",\"q\",0]",
        }])
    );
    // Its message is the answer, and no message of its own: neither now nor read again.
    let mut told = said(
        steer["params"]["clientUserMessageId"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap(),
    );
    told["content"][0]["text"] = json!(reply);
    let shown = "-- Running\nuser says: go\nasks Which colour? [Red, Blue, or] = Answered";
    chat.item("completed", "t1", told.clone());
    assert_eq!(chat.shown().trim_end(), shown);
    let mut again = Chat::in_turn("t1");
    again.item("completed", "t1", question.clone());
    again.item("completed", "t1", told);
    assert_eq!(again.shown().trim_end(), format!("{shown} Blue"));

    // Its Turn was over by then, so the answer begins one.
    let mut chat = Chat::in_turn("t1");
    chat.item("completed", "t1", question);
    chat.answer(answers(&[("0", &["Blue"])]));
    let steered = chat.lines[0]["params"]["input"].clone();
    chat.refuse("turn/steer", "no active turn to steer");
    assert_eq!(chat.next()["params"]["input"], steered);
}

#[test]
fn a_secret_goes_to_codex_and_nowhere_else() {
    let mut chat = Chat::in_turn("t1");
    chat.asks(
        "item/tool/requestUserInput",
        json!({ "itemId": "c", "questions": [
            { "id": "key", "header": "Key", "question": "Which key?", "isOther": true, "isSecret": true },
        ] }),
    );
    assert!(
        chat.shown()
            .contains("asks Which key? [, or] (secret) = waits")
    );
    chat.answer(answers(&[("key", &["hunter2"])]));
    let expected = json!({ "answers": { "key": { "answers": ["hunter2"] } } });
    assert_eq!(chat.answered(), expected);
    assert!(!format!("{:?}", chat.events).contains("hunter2"));
}

#[test]
fn questions_turned_away_have_no_answers() {
    let mut chat = Chat::in_turn("t1");
    let questions = json!([{ "id": "a", "question": "What?", "options": [{ "label": "This" }] }]);
    chat.asks(
        "item/tool/requestUserInput",
        json!({ "questions": questions }),
    );
    // It has no words of one's own, and what does not fit leaves it waiting.
    assert!(chat.shown().contains("asks What? [This] = waits"));
    let id = chat.waiting().unwrap().id.clone();
    chat.run(|adapter, out| adapter.answer(&id, &RequestAnswer::Allow, out));
    assert!(chat.lines.is_empty());
    chat.answer(RequestAnswer::Deny { reason: None });
    assert_eq!(chat.answered(), json!({ "answers": {} }));
}

#[test]
fn an_mcp_servers_form_is_questions() {
    let mut chat = Chat::in_turn("t1");
    chat.asks(
        "mcpServer/elicitation/request",
        json!({
            "serverName": "tickets", "mode": "form", "message": "New ticket",
            "requestedSchema": { "type": "object", "required": ["title"], "properties": {
                "count": { "type": "integer" },
                "labels": { "type": "array", "items": { "anyOf": [
                    { "const": "b", "title": "Bug" }, { "const": "d", "title": "Docs" },
                ] } },
                "size": { "type": "string", "enum": ["s", "l"], "enumNames": ["Small", "Large"] },
                "title": { "type": "string", "title": "Title", "description": "Say it in short" },
                "urgent": { "type": "boolean", "title": "Is it urgent?" },
            } },
        }),
    );
    let request = chat.last().request().unwrap().clone();
    let RequestKind::Question { message, questions } = request.kind else {
        panic!("{request:?}");
    };
    assert_eq!(message.as_deref(), Some("New ticket"));
    let ids: Vec<&str> = questions
        .iter()
        .map(|question| question.id.as_str())
        .collect();
    assert_eq!(ids, ["count", "labels", "size", "title", "urgent"]);
    assert_eq!(questions[0].format, QuestionFormat::Integer);
    assert!(questions[1].multiple && questions[3].required && !questions[0].required);
    assert_eq!(questions[2].options[1].label, "Large");
    assert_eq!(questions[4].text, "Is it urgent?");
    assert!(questions[3].own_words && !questions[2].own_words);

    chat.answer(answers(&[
        ("count", &["3"]),
        ("labels", &["b", "d"]),
        ("size", &["l"]),
        ("title", &["It broke"]),
        ("urgent", &["true"]),
    ]));
    assert_eq!(
        chat.answered(),
        json!({ "action": "accept", "content": {
            "count": 3, "labels": ["b", "d"], "size": "l", "title": "It broke", "urgent": true,
        } })
    );
}

#[test]
fn an_mcp_tool_asks_like_any_other_tool() {
    let asked = || {
        let mut chat = Chat::in_turn("t1");
        chat.asks(
            "mcpServer/elicitation/request",
            json!({
                "serverName": "tickets", "mode": "form", "message": "Allow tickets to run tool \"file\"?",
                "requestedSchema": { "type": "object", "properties": {} },
                "_meta": {
                    "codex_approval_kind": "mcp_tool_call", "persist": ["session", "always"],
                    "tool_title": "File a ticket", "tool_params": { "title": "It broke" },
                },
            }),
        );
        chat
    };
    let mut chat = asked();
    let labels = chat.last().request().unwrap().options.iter();
    let labels: Vec<_> = labels.map(|option| option.label.clone().unwrap()).collect();
    assert_eq!(
        labels,
        ["Allow", "Allow for this session", "Always allow", "Deny"]
    );
    chat.option("always");
    let always = json!({ "action": "accept", "_meta": { "persist": "always" } });
    assert_eq!(chat.answered(), always);
    let mut chat = asked();
    chat.answer(RequestAnswer::Deny { reason: None });
    assert_eq!(chat.answered(), json!({ "action": "decline" }));
}

#[test]
fn a_host_is_allowed_or_blocked_once_or_for_good() {
    let rule = |action: &str| {
        let rule = json!({ "host": "example.com", "action": action });
        json!({ "applyNetworkPolicyAmendment": { "network_policy_amendment": rule } })
    };
    let asked = || {
        let mut chat = Chat::in_turn("t1");
        chat.asks(
            "item/commandExecution/requestApproval",
            json!({
                "itemId": "c", "command": "curl https://example.com",
                "networkApprovalContext": { "host": "example.com", "protocol": "https" },
                "availableDecisions": ["accept", "acceptForSession", rule("allow"), rule("deny"), "cancel"],
            }),
        );
        chat
    };
    let mut chat = asked();
    let request = chat.last().request().unwrap();
    let meanings: Vec<String> = request
        .options
        .iter()
        .map(|option| format!("{:?}", option.meaning))
        .collect();
    assert_eq!(
        meanings,
        [
            "AllowOnce",
            "AllowAlways",
            "AllowAlways",
            "DenyAlways",
            "DenyOnce"
        ]
    );
    let block = request.options[3].id.clone();
    chat.option(&block);
    assert_eq!(chat.answered(), json!({ "decision": rule("deny") }));

    // Told why, it goes on instead of ending there.
    let mut chat = asked();
    chat.answer(RequestAnswer::Option {
        id: "cancel".to_owned(),
        reason: Some("Use the mirror.".to_owned()),
    });
    assert_eq!(chat.next()["result"], json!({ "decision": "decline" }));
    assert_eq!(chat.next()["params"]["input"][0]["text"], "Use the mirror.");
}

#[test]
fn permissions_are_granted_for_as_long_as_is_said() {
    let wanted = json!({ "network": { "enabled": true } });
    for (option, granted) in [
        ("turn", json!({ "permissions": wanted, "scope": "turn" })),
        (
            "session",
            json!({ "permissions": wanted, "scope": "session" }),
        ),
        ("deny", json!({ "permissions": {} })),
    ] {
        let mut chat = Chat::in_turn("t1");
        let params = json!({ "itemId": "p", "reason": "To fetch", "permissions": wanted });
        chat.asks("item/permissions/requestApproval", params);
        chat.option(option);
        assert_eq!(chat.answered(), granted);
    }
}

#[test]
fn a_request_codex_settles_by_itself_is_withdrawn() {
    let mut chat = Chat::in_turn("t1");
    let command =
        json!({ "itemId": "c", "command": "ls", "availableDecisions": ["accept", "cancel"] });
    chat.asks("item/commandExecution/requestApproval", command);
    assert!(chat.waiting().is_some());
    chat.tell(
        "serverRequest/resolved",
        json!({ "threadId": THREAD, "requestId": 7 }),
    );
    assert!(chat.shown().contains("may Run Bash: ls = withdrawn"));
    // Too late, and Codex hears nothing of it.
    let id = chat.last().id.clone();
    chat.run(|adapter, out| adapter.answer(&id, &RequestAnswer::Allow, out));
    assert!(chat.lines.is_empty());
}

#[test]
fn every_other_kind_of_item_says_what_it_did() {
    let mut chat = Chat::in_turn("t1");
    let png = "iVBORw0KGgo=";
    for item in [
        json!({ "type": "mcpToolCall", "id": "1", "server": "tickets", "tool": "file", "status": "completed",
            "arguments": { "title": "x" },
            "result": { "content": [{ "type": "text", "text": "Filed." }, { "type": "image", "mimeType": "image/png", "data": png }] } }),
        json!({ "type": "mcpToolCall", "id": "2", "server": "tickets", "tool": "file", "status": "failed",
            "arguments": {}, "error": { "message": "No such project" } }),
        json!({ "type": "dynamicToolCall", "id": "3", "tool": "lookup", "arguments": {}, "status": "completed", "success": true,
            "contentItems": [{ "type": "inputText", "text": "Found." }] }),
        json!({ "type": "webSearch", "id": "4", "query": "rust", "action": { "type": "search", "query": "rust" }, "completedAtMs": 2 }),
        json!({ "type": "webSearch", "id": "5", "query": "", "action": { "type": "openPage", "url": "https://condr.dev" }, "completedAtMs": 2 }),
        json!({ "type": "imageView", "id": "6", "path": "/condr-chat/work/shot.jpg", "completedAtMs": 2 }),
        json!({ "type": "imageGeneration", "id": "7", "status": "completed", "revisedPrompt": "A cat", "result": png, "completedAtMs": 2 }),
        json!({ "type": "sleep", "id": "8", "durationMs": 1500, "completedAtMs": 2 }),
        json!({ "type": "hookPrompt", "id": "9", "fragments": [{ "text": "Run the tests." }] }),
        json!({ "type": "contextCompaction", "id": "10" }),
        json!({ "type": "fileChange", "id": "11", "status": "completed", "changes": [
            { "path": "/condr-chat/work/a.rs", "kind": { "type": "update", "move_path": "/condr-chat/work/src/b.rs" }, "diff": "@@ -1 +1 @@\n-a\n+b\n" },
            { "path": "/etc/hosts", "kind": { "type": "delete" }, "diff": "one\ntwo\n" },
        ] }),
        json!({ "type": "commandExecution", "id": "12", "status": "completed", "exitCode": 0,
            "command": "/bin/bash -lc \"cat src/b.rs\"",
            "commandActions": [{ "type": "read", "command": "cat src/b.rs", "name": "b.rs", "path": "/condr-chat/work/src/b.rs" }] }),
        // Typed elsewhere, its first image kept where nobody can ask for it.
        json!({ "type": "userMessage", "id": "13", "content": [
            { "type": "image", "fileId": "f" }, { "type": "image", "url": format!("data:image/png;base64,{png}") },
            { "type": "text", "text": "Look" }, { "type": "hologram" },
        ] }),
    ] {
        chat.item("completed", "t1", item);
    }
    assert_eq!(
        chat.shown(),
        "\
-- Running
user says: go
Other file: tickets: file -> Filed. [image/png 9]
Other file: tickets: file -> No such project (Failed)
Other lookup: lookup -> Found.
Fetch web_search: rust
Fetch web_search: https://condr.dev
Read view_image: shot.jpg [image/jpeg 0]
Other image_generation: A cat [image/png 9]
Other sleep: 1.5 s
marker Notice: Run the tests.
marker Compacted: 
Edit apply_patch: src/b.rs, /etc/hosts {Renamed a.rs -> src/b.rs +1 -1} {Deleted /etc/hosts +0 -2}
Read Bash: src/b.rs (0)
user steers: [image] [image/png 9] Look [hologram]
"
    );
}

/// Asked for by itself, each would take a process.
#[test]
fn an_image_comes_with_its_entry() {
    let images = |item: Value| -> Vec<(String, ImageSource)> {
        let chat = read_again(item);
        let told = chat.events.iter().filter_map(|event| match event {
            Event::Image { id, source, .. } => Some((id.clone(), source.clone())),
            _ => None,
        });
        told.collect()
    };
    let viewed = json!({ "type": "imageView", "id": "v", "path": "/work/a.png" });
    let file = ImageSource::File("/work/a.png".into());
    assert_eq!(images(viewed), [("v:0".into(), file)]);
    let shot = json!({
        "type": "mcpToolCall", "id": "m", "server": "browser", "tool": "shot",
        "status": "completed", "arguments": {},
        "result": { "content": [{ "type": "image", "mimeType": "image/png", "data": "QUJD" }] },
    });
    let data = ImageSource::Base64("QUJD".into());
    assert_eq!(images(shot), [("m:0".into(), data)]);
}

#[test]
fn what_codex_says_beside_the_conversation_is_one_line_each() {
    let mut chat = Chat::in_turn("t1");
    chat.tell(
        "warning",
        json!({ "threadId": THREAD, "message": "Almost full." }),
    );
    // Once as it starts, and again for the conversation.
    for _ in 0..2 {
        chat.tell(
            "configWarning",
            json!({ "summary": "Bad key", "details": "in config.toml" }),
        );
    }
    let again = json!({ "threadId": THREAD, "message": "Bad key\nin config.toml" });
    chat.tell("warning", again);
    let rerouted = json!({ "threadId": THREAD, "turnId": "t1", "fromModel": "a", "toModel": "b" });
    chat.tell("model/rerouted", rerouted);
    chat.tell(
        "thread/name/updated",
        json!({ "threadId": THREAD, "threadName": "A name" }),
    );
    // It says why its Turn failed once, where that shows.
    let error = json!({ "threadId": THREAD, "turnId": "t1", "willRetry": false, "error": { "message": "No more." } });
    chat.tell("error", error);
    chat.status(THREAD, "systemError");
    let turn = json!({ "id": "t1", "status": "failed" });
    chat.tell(
        "turn/completed",
        json!({ "threadId": THREAD, "turn": turn }),
    );
    assert_eq!(chat.title.as_deref(), Some("A name"));
    assert_eq!(
        chat.shown(),
        "\
-- Failed: No more.
user says: go
marker Notice: Almost full.
marker Notice: Bad key/in config.toml
marker ModelChanged: b
"
    );
}

#[test]
fn an_older_conversation_is_read_by_its_turns() {
    let live = played("subagent");
    let record = Record {
        old: true,
        ..Record::read("subagent", &live.words)
    };
    let mut chat = Chat::open(adapter(Which::Resume(THREAD.into()), true));
    record.answer(&mut chat);
    assert!(chat.loaded && !chat.ready);
    assert_eq!(differences(&live, &chat), Vec::<String>::new());
}

#[test]
fn a_command_that_outlived_its_turn_is_read_where_it_began() {
    let says = |turn: &str, at: u64| {
        let id = uuid::Uuid::now_v7().to_string();
        let mut item = said(id.parse().unwrap());
        item["startedAtMs"] = json!(at);
        json!({ "turnId": turn, "item": item })
    };
    let command = json!({
        "type": "commandExecution", "id": "c", "command": "make", "status": "completed",
        "startedAtMs": 2,
    });
    let answer = json!({ "type": "agentMessage", "id": "a", "text": "Begun.", "startedAtMs": 3 });
    let list = |method: &str, data: Value| json!({ "method": method, "params": { "threadId": THREAD }, "result": { "data": data } });
    let record = Record {
        old: false,
        lines: vec![
            // The second began on behalf of the first, which is no reason to leave it out.
            list(
                "thread/turns/list",
                json!([
                    { "id": "t1", "status": "completed", "startedAt": 1 },
                    { "id": "t2", "status": "failed", "rootTurnId": "t1", "error": { "message": "No." } },
                ]),
            ),
            list(
                "thread/items/list",
                json!([
                    says("t1", 1),
                    { "turnId": "t1", "item": answer },
                    says("t2", 4),
                    { "turnId": "t1", "item": command },
                ]),
            ),
        ],
    };
    let mut chat = Chat::open(adapter(Which::Resume(THREAD.into()), true));
    record.answer(&mut chat);
    let first = "-- Completed\nuser says: go\nRun Bash: make\nanswer: Begun.\n";
    let second = "-- Failed: No.\nuser says: go\n";
    assert_eq!(chat.shown(), format!("{first}{second}"));
    assert_eq!(
        chat.conversation.turns().next().unwrap().started_at,
        Some(1000)
    );
}

#[test]
fn a_conversation_that_cannot_be_read_can_still_go_on() {
    let mut chat = Chat::open(adapter(Which::Resume(THREAD.into()), true));
    chat.refuse("thread/turns/list", "broken");
    assert!(chat.loaded);
    let resumed = answer_to("resume.jsonl", "thread/resume");
    chat.reply("thread/resume", resumed);
    assert!(chat.ready);
    let expected = "-- outside any Turn\nmarker Notice: Earlier messages cannot be shown: broken\n";
    assert_eq!(chat.shown(), expected);
}

#[test]
fn a_conversation_that_is_gone_is_said_before_it_is_read() {
    let mut chat = Chat::open(adapter(Which::Resume(THREAD.into()), true));
    chat.refuse("thread/turns/list", "no rollout found for thread id x");
    let problem = chat.problem.as_ref().unwrap();
    assert_eq!(problem.kind, ChatProblemKind::ConversationGone);
    assert!(chat.lines.is_empty() && !chat.loaded);
}

fn at_place(conversation: Which) -> AppServer {
    let mut adapter = adapter(conversation, false);
    adapter.start.until = Some(Until {
        last: TurnId::new("t1"),
        next: Some(TurnId::new("t2")),
    });
    adapter
}

#[test]
fn a_conversation_goes_back_before_anything_is_sent() {
    let mut chat = Chat::open(at_place(Which::Resume(THREAD.into())));
    chat.reply("thread/resume", answer_to("answer.jsonl", "thread/start"));
    assert!(!chat.ready);
    let asked = chat.lines.front().unwrap();
    assert_eq!(asked["params"]["beforeTurnId"], "t2");
    let thread = asked["params"]["threadId"].clone();
    chat.reply("thread/revert", json!({ "thread": { "id": thread } }));
    assert!(chat.ready && chat.lines.is_empty());

    let mut chat = Chat::open(at_place(Which::Resume(THREAD.into())));
    chat.reply("thread/resume", answer_to("answer.jsonl", "thread/start"));
    chat.refuse("thread/revert", "turn not found: t2");
    let problem = chat.problem.as_ref().unwrap();
    assert_eq!(problem.kind, ChatProblemKind::StartFailed);
    assert!(!chat.ready);
}

#[test]
fn a_fork_is_a_thread_of_its_own_with_a_name_before_it_is_read() {
    let mut chat = Chat::new({
        let mut adapter = at_place(Which::Fork {
            from: THREAD.into(),
            id: "ours".into(),
            title: Some("Rows (2)".into()),
        });
        adapter.start.load = true;
        adapter
    });
    chat.shake_hands();
    let params = chat.lines.front().unwrap()["params"].clone();
    assert_eq!(params["threadId"], THREAD);
    assert_eq!(params["lastTurnId"], "t1");
    chat.reply("thread/fork", json!({ "thread": { "id": "forked" } }));
    let named = json!({ "threadId": "forked", "name": "Rows (2)" });
    assert_eq!(chat.lines.front().unwrap()["params"], named);
    chat.reply("thread/name/set", json!({}));
    let read = chat.lines.front().unwrap();
    assert_eq!(read["method"], "thread/turns/list");
    assert_eq!(read["params"]["threadId"], "forked");
}

#[test]
fn a_message_has_its_paths_as_text_and_its_images_first() {
    let mut chat = Chat::started();
    let file = |path: &str| Part::File {
        path: path.to_owned(),
        folder: false,
    };
    let message = Message {
        id: MessageId::from_uuid(uuid::Uuid::now_v7()),
        parts: vec![
            Part::Text("Compare ".into()),
            file("src/a.rs"),
            Part::Text(" with ".into()),
            file("My Notes/b.md"),
            Part::Image {
                mime: "image/png".into(),
                base64: "AAAA".into(),
            },
        ],
        literal: false,
    };
    chat.send(message, false);
    assert_eq!(
        chat.next()["params"]["input"],
        json!([
            { "type": "image", "url": "data:image/png;base64,AAAA" },
            { "type": "text", "text": "Compare src/a.rs with \"My Notes/b.md\"" },
        ])
    );
}

#[test]
fn a_command_of_the_terminal_alone_is_plain_text() {
    for (text, method, input) in [
        ("/review", "review/start", None),
        ("/compact", "thread/compact/start", None),
        ("/compact now", "turn/start", Some("/compact now")),
        ("/status", "turn/start", Some("/status")),
        (
            "/tmp/a.txt is full",
            "turn/start",
            Some("/tmp/a.txt is full"),
        ),
    ] {
        let mut chat = Chat::started();
        chat.say(text);
        let sent = chat.next();
        assert_eq!(sent["method"], method, "{text}");
        assert_eq!(sent["params"]["input"][0]["text"].as_str(), input);
        assert_eq!(sent["params"]["input"][1], Value::Null);
    }
}

#[test]
fn a_literal_message_is_no_command_and_calls_no_skill() {
    let skill = json!({ "name": "deploy", "path": "/s/SKILL.md", "enabled": true });
    let sent = |text: &str, literal| {
        let mut chat = Chat::started();
        chat.adapter.in_use.skills = Some(vec![super::super::wire::read(skill.clone())]);
        let message = Message {
            literal,
            ..message(text)
        };
        chat.send(message, false);
        chat.next()
    };
    assert_eq!(sent("/review", false)["method"], "review/start");
    assert_eq!(
        sent("/deploy it", false)["params"]["input"][1]["type"],
        "skill"
    );
    for text in ["/review", "/review the login", "/compact", "/deploy it"] {
        let sent = sent(text, true);
        assert_eq!(sent["method"], "turn/start");
        let input = json!([{ "type": "text", "text": text }]);
        assert_eq!(sent["params"]["input"], input);
    }
}
