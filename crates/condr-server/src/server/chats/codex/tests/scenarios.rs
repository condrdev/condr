//! Every recording, played live and read again.

use super::*;
use condr_core::chat::{ChatProblemKind, RuleReach};

/// Plays a recording's one conversation, which has to be `shown`, and reads it again, which
/// has to be the same but for what Codex's record does not keep.
#[track_caller]
fn check(name: &str, shown: &[&str], not_kept: &[&str]) -> Chat {
    let mut chats = replay(name);
    assert_eq!(chats.len(), 1);
    let chat = chats.remove(0);
    let lines: Vec<String> = chat.shown().lines().map(str::to_owned).collect();
    assert_eq!(lines, shown);
    let loaded = Chat::load(name, &chat.words);
    assert_eq!(differences(&chat, &loaded), not_kept);
    // Codex itself was never told of a message twice, nor lost one.
    assert!(chat.undelivered.is_empty() && chat.turn.is_none());
    assert!(chat.ready && chat.problem.is_none());
    chat
}

/// How often an Entry was put, and how often more of its text came.
fn growth(chat: &Chat, entry: &str) -> (usize, usize) {
    let of = |found: &dyn Fn(&Event) -> bool| chat.events.iter().filter(|e| found(e)).count();
    (
        of(&|event| matches!(event, Event::Put(put) if put.id.as_str().contains(entry))),
        of(&|event| matches!(event, Event::Append { id, .. } if id.as_str().contains(entry))),
    )
}

fn options(chat: &Chat, of: &str) -> Vec<String> {
    let request = chat.events.iter().find_map(|event| match event {
        Event::Put(entry) if entry.summary.contains(of) => entry.request(),
        _ => None,
    });
    let options = &request.expect("a Request").options;
    let show = |option: &condr_core::chat::RequestOption| {
        let rule = option.rule.as_ref().map(|rule| {
            let here = if rule.in_terminal {
                ", terminal too"
            } else {
                ""
            };
            format!(" <{} {:?}{here}>", line(&rule.text), rule.reach)
        });
        format!(
            "{:?} {}{}",
            option.meaning,
            option.label.as_deref().unwrap_or(&option.id),
            rule.unwrap_or_default()
        )
    };
    options.iter().map(show).collect()
}

#[test]
fn an_answer_grows_by_what_is_new() {
    let chat = check(
        "answer",
        &[
            "-- Completed",
            "user says: scenario answer",
            "answer: # Sorting a list//Use the **built-in** sort, it is stable://```rust/fn main() {/    let mut words = vec![\"pear\", \"fig\", \"apple\"];/    words.sort_by_key(|word| word.len());/    println!(\"{words:?}\");/}/```//1. `sort_by_key` runs in *O(n log n)*./2. See [the documentation](https://doc.rust-lang.org/std/).//| Method | Stable |/| --- | --- |/| `sort` | yes |/| `sort_unstable` | no |",
        ],
        &[],
    );
    let deltas = recorded("answer.jsonl")
        .iter()
        .filter(|line| line["frame"]["method"] == "item/agentMessage/delta")
        .count();
    // Its first words, and the whole of it.
    assert!(deltas > 10);
    assert_eq!(growth(&chat, "msg_"), (2, deltas - 1));
    assert_eq!(
        chat.session.as_deref(),
        Some("00000000-0000-7000-8000-c0de00000002")
    );
    let used = ContextUse {
        used: 1050,
        total: 258_400,
    };
    assert_eq!(chat.context, Some(used));
}

#[test]
fn a_thought_and_its_parts() {
    let chat = check(
        "thinking",
        &[
            "-- Completed",
            "user says: scenario thinking",
            "thought: **Weighing it**//The user wants a short answer, so I keep it short.",
            "answer: Thought about it.",
        ],
        &[],
    );
    assert_eq!(growth(&chat, "rs_").0, 2);
}

#[test]
fn commands_with_their_output_and_how_they_ended() {
    check(
        "command",
        &[
            "-- Completed",
            "user says: scenario command",
            "Run Bash: echo out -> out (0)",
            "Search Bash: missing -> ls: missing: No such file or directory (1) (Failed)",
            "answer: The second one failed.",
        ],
        &[],
    );
}

#[test]
fn files_written_and_edited() {
    let chat = check(
        "edit",
        &[
            "-- Completed",
            "user says: scenario edit",
            "answer: I will write the note.",
            "Edit apply_patch: note.txt {Added note.txt +2 -0}",
            "Edit apply_patch: note.txt {Modified note.txt +1 -1}",
            "answer: Edited `note.txt`.",
        ],
        &[],
    );
    let edited = chat.conversation.entries().nth(3).unwrap();
    let EntryContent::Tool(edited) = &edited.content else {
        panic!("{edited:?}");
    };
    let hunk = &edited.diffs[0].hunks[0];
    let lines: Vec<&str> = hunk.lines.iter().map(|line| line.text.as_str()).collect();
    assert_eq!(lines, ["one", "two", "three"]);
}

#[test]
fn an_image_goes_ahead_of_its_text() {
    check(
        "image",
        &[
            "-- Completed",
            "user says: [image/png 75] scenario image",
            "answer: It is red.",
        ],
        &[],
    );
}

#[test]
fn a_to_do_list_is_in_the_conversation_and_beside_it() {
    let chat = check(
        "todo",
        &[
            "-- Completed",
            "user says: scenario todo",
            "to do: [x] First step [>] Second step",
            "answer: One of two is done.",
        ],
        &["gone: to do: [x] First step [>] Second step"],
    );
    assert_eq!(chat.todo.len(), 2);
}

#[test]
fn a_command_allowed_once() {
    let chat = check(
        "permission-allow",
        &[
            "-- Completed",
            "user says: scenario permission-allow",
            "Run Bash: mkdir allowed (0)",
            "may Run Bash: mkdir allowed, \"May I create the directory?\" = Allowed",
            "answer: Created.",
        ],
        &["gone: may Run Bash: mkdir allowed, \"May I create the directory?\" = Allowed"],
    );
    assert_eq!(
        options(&chat, "mkdir allowed"),
        [
            "AllowOnce Yes, proceed",
            "AllowAlways Yes, and don't ask again for this command in this session <mkdir allowed Conversation>",
            "AllowAlways Yes, and don't ask again for commands that start with `mkdir allowed` <mkdir allowed Everywhere, terminal too>",
            "DenyOnce No, continue without running it",
            "DenyOnce No, and tell Codex what to do differently",
        ]
    );
}

#[test]
fn a_command_denied_with_a_reason_which_goes_after_it_as_a_message() {
    check(
        "permission-deny",
        &[
            "-- Completed",
            "user says: scenario permission-deny",
            "Run Bash: mkdir denied (Interrupted)",
            "may Run Bash: mkdir denied, \"May I create the directory?\" = Denied",
            "user steers: Use another name.",
            "answer: Then I leave it.",
        ],
        &["gone: may Run Bash: mkdir denied, \"May I create the directory?\" = Denied"],
    );
}

#[test]
fn a_command_denied_without_a_reason() {
    check(
        "permission-decline",
        &[
            "-- Completed",
            "user says: scenario permission-decline",
            "Run Bash: mkdir denied (Interrupted)",
            "may Run Bash: mkdir denied, \"May I create the directory?\" = Denied",
            "answer: Then I leave it.",
        ],
        &["gone: may Run Bash: mkdir denied, \"May I create the directory?\" = Denied"],
    );
}

#[test]
fn a_command_allowed_for_this_conversation() {
    check(
        "permission-always",
        &[
            "-- Completed",
            "user says: scenario permission-always",
            "Run Bash: mkdir -p always (0)",
            "may Run Bash: mkdir -p always, \"May I create the directory?\" = AlwaysAllowed",
            "Run Bash: mkdir -p always (0)",
            "answer: Created twice.",
        ],
        &["gone: may Run Bash: mkdir -p always, \"May I create the directory?\" = AlwaysAllowed"],
    );
}

#[test]
fn a_command_allowed_by_a_permanent_rule() {
    let chat = check(
        "permission-rule",
        &[
            "-- Completed",
            "user says: scenario permission-rule",
            "Run Bash: mkdir -p rule (0)",
            "may Run Bash: mkdir -p rule, \"May I create the directory?\" = AlwaysAllowed",
            "Run Bash: mkdir -p rule (0)",
            "answer: Created twice.",
        ],
        &["gone: may Run Bash: mkdir -p rule, \"May I create the directory?\" = AlwaysAllowed"],
    );
    let request = chat.events.iter().find_map(|event| match event {
        Event::Put(entry) => entry.request().cloned(),
        _ => None,
    });
    let rules = request.unwrap().options.into_iter();
    let rules: Vec<_> = rules.filter_map(|option| option.rule).collect();
    assert_eq!(rules.len(), 2);
    assert_eq!(rules[1].text, "mkdir -p rule");
    assert_eq!(rules[1].reach, RuleReach::Everywhere);
}

#[test]
fn a_file_change_is_asked_with_its_diff() {
    let chat = check(
        "edit-permission",
        &[
            "-- Completed",
            "user says: scenario edit-permission",
            "Edit apply_patch: note.txt {Added note.txt +2 -0}",
            "may Edit apply_patch: note.txt {Added note.txt +2 -0} = Allowed",
            "answer: Created.",
        ],
        &["gone: may Edit apply_patch: note.txt {Added note.txt +2 -0} = Allowed"],
    );
    assert_eq!(
        options(&chat, "apply_patch"),
        [
            "AllowOnce Yes, proceed",
            "AllowAlways Yes, and don't ask again for these files <note.txt Conversation>",
            "DenyOnce decline",
            "DenyOnce No, and tell Codex what to do differently",
        ]
    );
    assert_eq!(chat.settings.mode.as_deref(), Some("read-only"));
}

#[test]
fn questions_are_answered_by_choice_and_in_own_words() {
    check(
        "question",
        &[
            "-- Completed",
            "user says: scenario question",
            "asks Which colour? [Red, Blue, or] Which size? [Small, Large, or] = Answered",
            "answer: Noted.",
        ],
        &["gone: asks Which colour? [Red, Blue, or] Which size? [Small, Large, or] = Answered"],
    );
}

#[test]
fn a_question_in_a_message_holds_nothing_up() {
    let chat = check(
        "question-message",
        &[
            "-- Completed",
            "user says: scenario question-message",
            "asks Which colour? [Red, Blue, or] = waits",
            "answer: I go on meanwhile.",
        ],
        &[],
    );
    assert!(!chat.waiting().unwrap().request().unwrap().blocking);
}

#[test]
fn a_plan_is_judged_after_its_turn_and_then_carried_out() {
    let chat = check(
        "plan",
        &[
            "-- Completed",
            "user says: scenario plan",
            "answer: Here it is.",
            "plans # Plan//1. Create `plan.txt`/2. Check it = Allowed",
            "-- Completed",
            "user says: Implement the plan.",
            "Edit apply_patch: plan.txt {Added plan.txt +1 -0}",
            "answer: The plan is carried out.",
        ],
        &[],
    );
    // It was shown as it was written, and stands as a Request before its Turn is over.
    let plan = |event: &Event| matches!(event, Event::Put(entry) if entry.request().is_some());
    let ended = |event: &Event| matches!(event, Event::TurnEnded { .. });
    let asked = chat.events.iter().position(plan).unwrap();
    assert!(asked < chat.events.iter().position(ended).unwrap());
    let modes: Vec<&str> = chat
        .aside
        .iter()
        .filter_map(|line| line["params"]["collaborationMode"]["mode"].as_str())
        .collect();
    assert_eq!(modes, ["plan", "default"]);
    assert_eq!(chat.settings.mode.as_deref(), Some("ask-for-approval"));
}

#[test]
fn an_answer_cut_off_by_an_interrupt() {
    let deltas = recorded("interrupt-answer.jsonl");
    let deltas = deltas.iter().filter_map(|line| {
        let answer = line["frame"]["method"] == "item/agentMessage/delta";
        line["frame"]["params"]["delta"].as_str().filter(|_| answer)
    });
    let words = format!(
        "answer: {} (Interrupted)",
        deltas.collect::<String>().trim_end()
    );
    check(
        "interrupt-answer",
        &[
            "-- Interrupted",
            "user says: scenario interrupt-answer",
            &words,
        ],
        &[&format!("gone: {words}")],
    );
}

#[test]
fn a_command_that_outlives_the_interrupt_still_says_how_it_ended() {
    check(
        "interrupt-command",
        &[
            "-- Interrupted",
            "user says: scenario interrupt-command",
            "Run Bash: sleep 3; echo late -> late (0)",
        ],
        &[],
    );
}

#[test]
fn an_interrupt_takes_a_request_back() {
    check(
        "interrupt-permission",
        &[
            "-- Interrupted",
            "user says: scenario interrupt-permission",
            "Run Bash: mkdir never (Interrupted)",
            "may Run Bash: mkdir never, \"May I create the directory?\" = withdrawn (Interrupted)",
        ],
        &[
            "gone: may Run Bash: mkdir never, \"May I create the directory?\" = withdrawn (Interrupted)",
        ],
    );
}

#[test]
fn a_message_joins_the_turn() {
    check(
        "steer",
        &[
            "-- Completed",
            "user says: scenario steer",
            "Run Bash: sleep 3; echo slept -> slept (0)",
            "user steers: Also say hi.",
            "answer: Done, with your note.",
        ],
        &[],
    );
}

#[test]
fn a_message_after_the_turn_begins_another() {
    check(
        "queued",
        &[
            "-- Completed",
            "user says: scenario queued",
            "Run Bash: sleep 1; echo slept -> slept (0)",
            "answer: The first is done.",
            "-- Completed",
            "user says: scenario short",
            "answer: Hello from the fake model.",
        ],
        &[],
    );
}

#[test]
fn a_subagents_steps_are_under_its_call() {
    check(
        "subagent",
        &[
            "-- Completed",
            "user says: scenario subagent",
            "Subagent subagent: say hello",
            "Other wait: wait",
            "    answer: I look around.",
            "    Run Bash: sleep 1; echo from the subagent -> from the subagent (0)",
            "    thought: Nearly there.",
            "    answer: The subagent's report.",
            "answer: The subagent is back.",
        ],
        &[],
    );
}

#[test]
fn a_turn_lasts_as_long_as_its_subagents() {
    let chat = check(
        "subagent-background",
        &[
            "-- Completed",
            "user says: scenario subagent-background",
            "Subagent subagent: say hello",
            "answer: It works in the background.",
            "    answer: I look around.",
            "    Run Bash: sleep 1; echo from the subagent -> from the subagent (0)",
            "    thought: Nearly there.",
            "    answer: The subagent's report.",
        ],
        &[],
    );
    // The Turn is not over before the subagent is, long after its thread went idle.
    let last = |event: &Event| matches!(event, Event::Put(entry) if show(entry).contains("report"));
    let ended = |event: &Event| matches!(event, Event::TurnEnded { .. });
    let report = chat.events.iter().rposition(last).unwrap();
    assert!(report < chat.events.iter().position(ended).unwrap());
}

#[test]
fn a_goal_is_pursued_in_turns_no_message_began() {
    check(
        "by-itself",
        &[
            "-- Completed by itself",
            "answer: I start on the goal.",
            "-- Completed by itself",
            "answer: I go on by myself.",
            "-- Completed by itself",
            "answer: The goal is reached.",
        ],
        &[],
    );
}

#[test]
fn a_review_shows_its_findings_once() {
    let findings = "answer: Fine but for one thing.//Review comment://- [P2] Say why — /condr-chat/work/base.txt:1-1/  The new line needs a reason.";
    check(
        "review",
        &[
            "-- Completed",
            "user says: /review scenario review",
            "marker Notice: Code review: scenario review",
            findings,
        ],
        // Codex's record does not say that a message began it.
        &[
            "was: -- Completed, is: -- Completed by itself",
            "gone: user says: /review scenario review",
        ],
    );
}

#[test]
fn a_conversation_is_compacted() {
    check(
        "compact",
        &[
            "-- Completed",
            "user says: scenario short",
            "answer: Hello from the fake model.",
            "-- Completed",
            "user says: /compact",
            "marker Compacted: ",
            "-- Completed",
            "user says: scenario short",
            "answer: Hello from the fake model.",
        ],
        &[
            "was: -- Completed, is: -- Completed by itself",
            "gone: user says: /compact",
        ],
    );
}

#[test]
fn a_new_conversation_has_an_id_of_its_own() {
    let chats = replay("clear");
    let [old, new] = &chats[..] else {
        panic!("{}", chats.len());
    };
    assert_eq!(old.shown(), new.shown());
    assert!(old.session.is_some() && new.session.is_some());
    assert_ne!(old.session, new.session);
}

#[test]
fn a_failure_says_why_and_the_next_message_goes() {
    let next = [
        "-- Completed",
        "user says: scenario short",
        "answer: Hello from the fake model.",
    ];
    for (name, why) in [
        (
            "failed-overloaded",
            "Selected model is at capacity. Please try a different model.",
        ),
        (
            "failed-quota",
            "You’ve hit your usage limit. Upgrade to Pro (https://chatgpt.com/explore/pro), visit https://chatgpt.com/settings/usage to purchase more credits or try again at 5:23 PM.",
        ),
    ] {
        let (turn, said) = (
            format!("-- Failed: {why}"),
            format!("user says: scenario {name}"),
        );
        let mut shown = vec![turn.as_str(), said.as_str()];
        shown.extend(next);
        check(name, &shown, &[]);
    }
}

#[test]
fn settings_go_with_the_next_turn_and_what_is_in_use_is_told() {
    let hello = [
        "-- Completed",
        "user says: scenario short",
        "answer: Hello from the fake model.",
    ];
    let chat = check("settings", &hello.repeat(2), &[]);
    let changed = &chat.aside.last().unwrap()["params"];
    assert_eq!(changed["model"], "gpt-6-astra");
    assert_eq!(changed["effort"], "low");
    let told: Vec<_> = chat
        .events
        .iter()
        .filter_map(|event| match event {
            Event::Settings(settings) => Some((
                settings.mode.as_deref().unwrap(),
                settings.model.as_deref().unwrap(),
                settings.effort.as_deref(),
            )),
            _ => None,
        })
        .collect();
    assert_eq!(
        told,
        [
            ("ask-for-approval", "gpt-6-luna", None),
            // A mix of access that has no name in the terminal, which the script chose.
            ("custom", "gpt-6-astra", Some("low")),
        ]
    );
}

#[test]
fn a_skill_is_called_by_its_name_and_offered_with_the_two_commands() {
    let chat = check(
        "commands",
        &[
            "-- Completed",
            "user says: /condr-test scenario short",
            "answer: Hello from the fake model.",
        ],
        // The script sent the Skill without the words that called it.
        &["was: user says: /condr-test scenario short, is: user says: scenario short"],
    );
    let names: Vec<&str> = chat
        .offer
        .commands
        .iter()
        .map(|command| command.name.as_str())
        .take(4)
        .collect();
    assert_eq!(
        names,
        ["compact", "review", "condr-test", "create-statusline"]
    );
    let modes: Vec<&str> = chat.offer.modes.iter().map(|m| m.label.as_str()).collect();
    assert_eq!(
        modes,
        [
            "Ask for approval",
            "Approve for me",
            "Full Access",
            "Read Only",
            "Plan"
        ]
    );
    let model = &chat.offer.models[0];
    assert_eq!(
        (model.label.as_str(), model.takes_images),
        ("GPT-6.3-Astra", true)
    );
    assert_eq!(model.efforts[3].label, "Extra high");
    // One that no list has is offered while it is in use.
    assert_eq!(chat.offer.models.last().unwrap().id, "gpt-6-luna");
}

#[test]
fn a_conversation_goes_on_in_another_process() {
    let hello = [
        "-- Completed",
        "user says: scenario short",
        "answer: Hello from the fake model.",
    ];
    check("resume", &hello.repeat(2), &[]);
}

#[test]
fn a_process_that_ended_in_the_middle_leaves_its_turn_cut() {
    check(
        "cut",
        &[
            "-- Lost",
            "user says: scenario cut",
            "Run Bash: sleep 59.7 (Failed)",
            "-- Completed",
            "user says: scenario short",
            "answer: Hello from the fake model.",
        ],
        &[
            "was: -- Lost, is: -- Interrupted",
            "was: Run Bash: sleep 59.7 (Failed), is: Run Bash: sleep 59.7 (-1) (Failed)",
        ],
    );
}

#[test]
fn a_conversation_that_cannot_be_opened_says_so() {
    for (name, kind) in [
        ("gone", ChatProblemKind::ConversationGone),
        ("held", ChatProblemKind::HeldElsewhere),
    ] {
        let chat = replay(name).pop().unwrap();
        assert_eq!(
            chat.problem.as_ref().map(|problem| problem.kind),
            Some(kind)
        );
        assert!(!chat.ready && chat.session.is_none());
    }
}

#[test]
fn without_a_sign_in_nothing_is_begun() {
    let mut chat = Chat::new(adapter(Which::New("ours".into()), false));
    chat.reply("initialize", answer_to("signed-out.jsonl", "initialize"));
    chat.next();
    chat.reply(
        "account/read",
        answer_to("signed-out.jsonl", "account/read"),
    );
    let problem = chat.problem.as_ref().unwrap();
    assert_eq!(problem.kind, ChatProblemKind::NotSignedIn);
    assert!(chat.lines.is_empty() && !chat.ready);
}

#[test]
fn commands_it_left_running() {
    let chat = check(
        "background",
        &[
            "-- Completed",
            "user says: scenario background",
            "Run Bash: echo up; sleep 60 -> up (Interrupted)",
            "Run Bash: sleep 3; ls missing -> ls: missing: No such file or directory (1) (Failed)",
            "answer: Both run in the background.",
        ],
        &[
            "was: Run Bash: echo up; sleep 60 -> up (Interrupted), is: Run Bash: echo up; sleep 60 -> up (-1) (Failed)",
        ],
    );
    assert!(chat.background.is_empty() && chat.not_stopped.is_empty());
}
