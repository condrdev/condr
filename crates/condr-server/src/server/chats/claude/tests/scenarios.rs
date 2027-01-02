//! One test per recorded conversation: what a Chat shows of it as it happens, and that the
//! record tells the same afterwards.

use super::*;
use condr_core::chat::{RuleReach, plain_text};

/// A scenario whose record shows what was shown live, to the id.
fn same(scenario: &str, expected: &[&str]) -> Live {
    let live = replay(scenario);
    assert_eq!(live.chat.shown(), expected, "{scenario}, live");
    let back = recorded(scenario, SESSION);
    assert_eq!(back.shown(), expected, "{scenario}, from the record");
    for (live, back) in entries(&live.chat).iter().zip(entries(&back)) {
        assert_eq!(live, &back, "{scenario}");
    }
    let turns = |chat: &Chat| -> Vec<_> {
        let turns = chat.conversation.turns();
        turns.map(|turn| turn.message).collect()
    };
    assert_eq!(turns(&live.chat), turns(&back), "{scenario}");
    live
}

fn differs(scenario: &str, live: &[&str], recorded: &[&str]) -> Live {
    let chat = replay(scenario);
    assert_eq!(chat.chat.shown(), live, "{scenario}, live");
    let back = super::recorded(scenario, SESSION);
    assert_eq!(back.shown(), recorded, "{scenario}, from the record");
    chat
}

/// The Entries without what only one side can know: the time to the millisecond, and what a
/// Request offered.
fn entries(chat: &Chat) -> Vec<Entry> {
    let entries = chat.conversation.entries().cloned();
    let entries = entries.map(|mut entry| {
        // The Turn that nothing began has the id its own side gave it.
        entry.turn = None;
        (entry.at, entry.ended_at) = (None, None);
        if let EntryContent::Request(request) = &mut entry.content {
            request.options.clear();
            if let RequestKind::Permission { reason, .. } = &mut request.kind {
                *reason = None;
            }
        }
        entry
    });
    entries.collect()
}

const SHORT: [&str; 3] = [
    "> scenario short",
    "Hello from the fake model.",
    "= Completed",
];

#[test]
fn what_the_cli_expects_next_is_a_suggestion_unless_it_comes_late() {
    let mut live = same("suggestion", &[SHORT, SHORT].concat());
    assert_eq!(
        plain_text(&live.chat.suggestion),
        "Hello from the fake model."
    );
    let suggests = |live: &mut Live, text: &str| {
        live.says(json!({"type": "prompt_suggestion", "suggestion": text}));
        plain_text(&live.chat.suggestion)
    };
    assert_eq!(suggests(&mut live, "run the tests"), "run the tests");
    live.sends(7, "something else");
    assert_eq!(suggests(&mut live, "commit it"), "run the tests");
    live.state("running");
    assert_eq!(suggests(&mut live, "commit it"), "run the tests");
}

#[test]
fn an_answer() {
    let live = same(
        "answer",
        &[
            "> scenario answer",
            "# Sorting a list||Use the **built-in** sort, it is stable:||…",
            "= Completed",
        ],
    );
    // One Entry that grows, and the whole of it once at its end.
    let puts = live
        .events
        .iter()
        .filter(|event| matches!(event, Event::Put(_)));
    assert_eq!(puts.count(), 2);
    let more = live.events.iter().filter_map(|event| match event {
        Event::Append { id, text } => Some((id, text.len())),
        _ => None,
    });
    let more: Vec<_> = more.collect();
    assert!(more.len() > 10, "{more:?}");
    let answer = live.chat.conversation.entries().last().unwrap();
    assert!(more.iter().all(|(id, _)| **id == answer.id));
    let whole = answer.growing_text().unwrap().len();
    assert!(more.iter().all(|(_, length)| *length < whole / 4));
    assert_eq!(live.chat.session.as_deref(), Some(SESSION));
}

#[test]
fn a_thought() {
    same(
        "thinking",
        &[
            "> scenario thinking",
            "thinks **Weighing it**||The user wants a short answer, so I keep it…",
            "Thought about it.",
            "= Completed",
        ],
    );
    let back = recorded("thinking", SESSION);
    let thought = back.conversation.entries().nth(1).unwrap();
    // How long it thought is the CLI's word.
    assert_eq!(thought.at.map(|at| at + 37), thought.ended_at);
}

#[test]
fn commands_with_their_exit_codes() {
    same(
        "command",
        &[
            "> scenario command",
            "Run Bash: Print a line, exit 0 -> out",
            "Run Bash: List a file that is not there, exit 1 -> ls: missing: No such file or directory [Failed]",
            "The second one failed.",
            "= Completed",
        ],
    );
}

#[test]
fn a_file_written_and_edited() {
    let live = same(
        "edit",
        &[
            "> scenario edit",
            "I will write the note.",
            "Edit Write: note.txt Added note.txt +2 -0 -> File created successfully at: /condr-chat/work/note.txt (fil…",
            "may it Write: note.txt? Allowed",
            "Edit Edit: note.txt Modified note.txt +1 -1 -> The file /condr-chat/work/note.txt has been updated successf…",
            "may it Edit: note.txt? Allowed",
            "Edited `note.txt`.",
            "= Completed",
        ],
    );
    let edit = live.chat.conversation.entries().nth(4).unwrap();
    let EntryContent::Tool(call) = &edit.content else {
        panic!("{edit:?}");
    };
    let lines = call.diffs[0].hunks[0].lines.iter();
    let lines: Vec<_> = lines
        .map(|line| (line.old_number, line.new_number, line.text.as_str()))
        .collect();
    assert_eq!(
        lines,
        [
            (Some(1), Some(1), "one"),
            (Some(2), None, "two"),
            (None, Some(2), "three"),
        ]
    );
}

#[test]
fn a_to_do_list() {
    let live = same(
        "todo",
        &[
            "> scenario todo",
            "todo [ ] First step",
            "todo [ ] First step, [ ] Second step",
            "todo [x] First step, [ ] Second step",
            "One of two is done.",
            "= Completed",
        ],
    );
    let list = "[x] First step, [ ] Second step";
    assert_eq!(todo(&live.chat.todo), list);
    assert_eq!(todo(&recorded("todo", SESSION).todo), list);
}

#[test]
fn an_image_in_a_message() {
    same(
        "image",
        &[
            "> [image/png of 74 bytes, 03:0]scenario image",
            "It is red.",
            "= Completed",
        ],
    );
    let folder = Folder::new();
    copy(
        &recordings().join("image.record"),
        &folder.0.join("config/projects/-condr-chat-work"),
    );
    let image = |entry: &str, index| {
        let claude = folder.claude();
        let entry = EntryId::new(entry);
        claude
            .image(Path::new("/"), SESSION, &entry, index)
            .unwrap()
    };
    let message = "00000000-0000-4000-8000-c0de00000003";
    let (mime, bytes) = image(message, 0).expect("the image");
    assert_eq!(mime, "image/png");
    assert!(bytes.starts_with(b"\x89PNG"), "{bytes:?}");
    assert_eq!(image(message, 1), None);
    assert_eq!(image("another", 0), None);
}

#[test]
fn a_permission_allowed() {
    let live = same(
        "permission-allow",
        &[
            "> scenario permission-allow",
            "Run Bash: Create allowed, exit 0",
            "may it Bash: Create allowed? Allowed",
            "Created.",
            "= Completed",
        ],
    );
    let request = live.chat.conversation.entries().nth(2).unwrap();
    let RequestKind::Permission { input, call, .. } = &request.request().unwrap().kind else {
        panic!("{request:?}");
    };
    assert_eq!(input, "mkdir allowed");
    let call = live
        .chat
        .conversation
        .entry(call.as_ref().unwrap())
        .unwrap();
    assert_eq!(call.summary, "Create allowed");
}

#[test]
fn a_permission_allowed_from_now_on() {
    let shown = |state: &'static str| {
        [
            "> scenario permission-always",
            "Run Bash: Create always, exit 0",
            state,
            "Run Bash: Create it again, exit 0",
            "Created twice.",
            "= Completed",
        ]
    };
    // For this conversation only, which the CLI records as allowed for a time.
    let live = differs(
        "permission-always",
        &shown("may it Bash: Create always? AlwaysAllowed"),
        &shown("may it Bash: Create always? Allowed"),
    );
    let request = live.chat.conversation.entries().nth(2).unwrap();
    let options = request.request().unwrap().options.iter();
    let options: Vec<_> = options
        .map(|option| {
            let rule = option.rule.as_ref();
            let rule = rule.map(|rule| (rule.text.as_str(), rule.reach, rule.in_terminal));
            (option.id.as_str(), option.meaning, rule)
        })
        .collect();
    assert_eq!(options.first().unwrap().0, "allow");
    assert_eq!(options.last().unwrap().0, "deny");
    let rules: Vec<_> = options.iter().filter_map(|(_, _, rule)| *rule).collect();
    assert_eq!(
        rules,
        [
            ("Bash(mkdir -p always)", RuleReach::Folder, true),
            ("/condr-chat/work", RuleReach::Conversation, false),
            ("Accept edits", RuleReach::Conversation, false),
        ]
    );
}

#[test]
fn a_permission_denied_with_a_reason() {
    same(
        "permission-deny",
        &[
            "> scenario permission-deny",
            "Run Bash: Create denied -> Use another name. [Interrupted]",
            "may it Bash: Create denied? Denied Use another name.",
            "Then I leave it.",
            "= Completed",
        ],
    );
}

#[test]
fn questions() {
    let live = same(
        "question",
        &[
            "> scenario question",
            "Which colour? Which sizes? Answered Blue; Small, Large",
            "Noted.",
            "= Completed",
        ],
    );
    let request = live.chat.conversation.entries().nth(1).unwrap();
    let RequestKind::Question { questions, .. } = &request.request().unwrap().kind else {
        panic!("{request:?}");
    };
    assert_eq!(
        questions.iter().map(|it| it.multiple).collect::<Vec<_>>(),
        [false, true]
    );
    assert!(questions.iter().all(|question| question.own_words));
}

#[test]
fn a_plan_sent_back_and_approved() {
    let plan = "/condr-chat/config/plans/scenario-plan-synthetic-canyon.md";
    let write = format!(
        "Edit Write: {plan} Added {plan} +4 -0 -> {}",
        short(&format!("File created successfully at: {plan}"))
    );
    let live = same(
        "plan",
        &[
            "> scenario plan",
            &write,
            "plan # Plan||1. Create `plan.txt`|2. Check it|? Answered Add a check.",
            "plan # Plan||1. Create `plan.txt`|2. Check it|? Allowed",
            "Starting on the plan.",
            "= Completed",
        ],
    );
    // Approved with its edits accepted.
    assert_eq!(live.chat.settings.mode.as_deref(), Some("acceptEdits"));
}

#[test]
fn an_answer_interrupted() {
    same(
        "interrupt-answer",
        &[
            "> scenario interrupt-answer",
            "word word word word word word word word word word word word … [Interrupted]",
            "- Interrupted",
            "= Interrupted",
        ],
    );
}

#[test]
fn a_command_interrupted() {
    same(
        "interrupt-command",
        &[
            "> scenario interrupt-command",
            "Run Bash: Wait a minute -> The user doesn't want to proceed with this tool use. The too… [Interrupted]",
            "- Interrupted",
            "= Interrupted",
        ],
    );
}

#[test]
fn interrupted_while_a_permission_waits() {
    let call = "Run Bash: Create never -> The user doesn't want to proceed with this tool use. The too… [Interrupted]";
    differs(
        "interrupt-permission",
        &[
            "> scenario interrupt-permission",
            call,
            "may it Bash: Create never? Withdrawn",
            "- Interrupted",
            "= Interrupted",
        ],
        // It has no word of what it asked in vain.
        &[
            "> scenario interrupt-permission",
            call,
            "- Interrupted",
            "= Interrupted",
        ],
    );
}

#[test]
fn a_message_that_steers() {
    same(
        "steer",
        &[
            "> scenario steer",
            "Run Bash: Wait, exit 0 -> slept",
            "> Also say hi. (steered)",
            "Done, with your note.",
            "= Completed",
        ],
    );
}

#[test]
fn two_results_without_an_idle_between_end_one_turn() {
    differs(
        "queued",
        &[
            "> scenario queued",
            "Run Bash: Wait, exit 0 -> slept",
            "> scenario short (steered)",
            "The first is done.",
            "Hello from the fake model.",
            "= Completed",
        ],
        // It does not say when the CLI was idle.
        &[
            "> scenario queued",
            "Run Bash: Wait, exit 0 -> slept",
            "The first is done.",
            "= Completed",
            "> scenario short",
            "Hello from the fake model.",
            "= Completed",
        ],
    );
}

#[test]
fn a_subagent() {
    differs(
        "subagent",
        // Of one it waits for, only the tool calls come as they happen.
        &[
            "> scenario subagent",
            "Subagent Agent: Say hello -> The subagent's report.",
            "  Run Bash: Create from-subagent, exit 0",
            "  may it Bash: Create from-subagent? Allowed",
            "The subagent is back.",
            "= Completed",
        ],
        &[
            "> scenario subagent",
            "Subagent Agent: Say hello -> The subagent's report.",
            "  I look around.",
            "  Run Bash: Create from-subagent, exit 0",
            "  may it Bash: Create from-subagent? Allowed",
            "  thinks Nearly there.",
            "  The subagent's report.",
            "The subagent is back.",
            "= Completed",
        ],
    );
}

#[test]
fn a_subagent_in_the_background_keeps_its_turn_under_way() {
    let live = differs(
        "subagent-background",
        &[
            "> scenario subagent-background",
            "Subagent Agent: Say hello -> The subagent's report.",
            "It works in the background.",
            "  I look around.",
            "  Run Bash: Create from-subagent, exit 0",
            "  may it Bash: Create from-subagent? Allowed",
            "  thinks Nearly there.",
            "  The subagent's report.",
            "The background subagent is back.",
            "= Completed",
        ],
        // The same, with what it did next to its call.
        &[
            "> scenario subagent-background",
            "Subagent Agent: Say hello -> The subagent's report.",
            "  I look around.",
            "  Run Bash: Create from-subagent, exit 0",
            "  may it Bash: Create from-subagent? Allowed",
            "  thinks Nearly there.",
            "  The subagent's report.",
            "It works in the background.",
            "The background subagent is back.",
            "= Completed",
        ],
    );
    let ids = |chat: &Chat| {
        let entries = entries(chat).into_iter();
        let mut ids: Vec<_> = entries.map(|entry| (entry.id, entry.parent)).collect();
        ids.sort();
        ids
    };
    let back = recorded("subagent-background", SESSION);
    assert_eq!(ids(&live.chat), ids(&back));
    // It ran until it reported, not until its call returned.
    let call = back.entry("toolu_c0de00000011");
    assert!(call.ended_at > call.at.map(|at| at + 300), "{call:?}");
}

#[test]
fn commands_it_left_running() {
    let live = differs(
        "background",
        &[
            "> scenario background",
            "Run Bash: Serve -> up||[killed]| [Interrupted]",
            "Run Bash: Check, exit 1 -> ls: missing: No such file or directory||[exited with code 1]… [Failed]",
            "Both run in the background.",
            "= Completed",
            "by itself",
            "The check failed.",
            "= Completed",
        ],
        // Nothing there says that someone stopped the one, so a Chat that reads it again shows
        // it as unknown.
        &[
            "> scenario background",
            "Run Bash: Serve [Running]",
            "Run Bash: Check, exit 1 [Failed]",
            "Both run in the background.",
            "= Completed",
            "by itself",
            "The check failed.",
            "= Completed",
        ],
    );
    let told = |event: &Event| match event {
        Event::Put(entry) => match &entry.content {
            EntryContent::Tool(tool) => Some((tool.output.clone(), entry.status)),
            _ => None,
        },
        _ => None,
    };
    let told: Vec<_> = live.events.iter().filter_map(told).collect();
    assert!(told.contains(&("up\n".to_owned(), EntryStatus::Running)));
    assert!(live.chat.background.is_empty() && live.chat.not_stopped.is_empty());
}

#[test]
fn work_it_goes_on_with_by_itself() {
    let live = same(
        "by-itself",
        &[
            "> scenario by-itself",
            "Run Bash: Build, exit 0",
            "It builds in the background.",
            "= Completed",
            "by itself",
            "The build is done.",
            "= Completed",
        ],
    );
    let background = live.events.iter().filter_map(|event| match event {
        Event::Background(tasks) => {
            let titles = tasks.iter().map(|task| task.title.as_str());
            Some(titles.collect::<Vec<_>>().join(", "))
        }
        _ => None,
    });
    assert_eq!(background.collect::<Vec<_>>(), ["Build", "Build", ""]);
}

#[test]
fn a_compaction() {
    let mut expected = SHORT.to_vec();
    expected.extend(["> /compact", "- Compacted", "= Completed"]);
    expected.extend(SHORT);
    same("compact", &expected);
}

#[test]
fn a_new_conversation_in_the_same_process() {
    let live = replay("clear");
    let next = "00000000-0000-4000-8000-c0de00000027";
    assert_eq!(live.chat.session.as_deref(), Some(next));
    // Two conversations, and neither has a word of the command between them.
    assert_eq!(recorded("clear", SESSION).shown(), SHORT);
    assert_eq!(recorded("clear", next).shown(), SHORT);
}

#[test]
fn a_model_that_refuses() {
    let why = "API Error: Repeated 529 Overloaded errors. The API is at cap…";
    let mut expected = vec!["> scenario failed-overloaded".to_owned()];
    expected.extend([format!("- Failed {why}"), format!("= Failed: {why}")]);
    expected.extend(SHORT.map(str::to_owned));
    let expected: Vec<_> = expected.iter().map(String::as_str).collect();
    same("failed-overloaded", &expected);
}

#[test]
fn a_quota_used_up() {
    let mut expected = vec![
        "> scenario failed-quota",
        "- Failed You've hit your 5-hour limit · resets 5:23pm (UTC)",
        "= Failed: You've hit your 5-hour limit · resets 5:23pm (UTC)",
    ];
    expected.extend(SHORT);
    same("failed-quota", &expected);
}

#[test]
fn no_sign_in() {
    let live = replay("signed-out");
    assert!(!live.chat.ready);
    let problem = live.chat.problem.clone().expect("a problem");
    assert_eq!(problem.kind, ChatProblemKind::NotSignedIn);
    // One that was signed in until then.
    let back = recorded("signed-out", SESSION);
    assert_eq!(
        back.shown(),
        [
            "> scenario short",
            "- Failed Not logged in · Please run /login",
            "= Failed: Not logged in · Please run /login",
        ]
    );
}

#[test]
fn changed_settings() {
    let mut expected = SHORT.to_vec();
    expected.push("- ModelChanged haiku (claude-haiku-5-5)");
    expected.extend(SHORT);
    let live = same("settings", &expected);
    assert_eq!(live.chat.settings.mode.as_deref(), Some("acceptEdits"));
    assert_eq!(
        live.chat.settings.model.as_deref(),
        Some("claude-haiku-5-5")
    );
}

#[test]
fn commands_of_its_own_and_the_list_of_them() {
    let live = same(
        "commands",
        &[
            "> /condr-test scenario short",
            "Hello from the fake model.",
            "= Completed",
            "> /context",
            "## Context Usage||**Model:** claude-opus-5-6  |**Tokens:** 3…",
            "= Completed",
        ],
    );
    let lists: Vec<Vec<_>> = live
        .events
        .iter()
        .filter_map(|event| match event {
            Event::Offer(offer) => Some(offer.commands.iter().map(|it| it.name.as_str()).collect()),
            _ => None,
        })
        .collect();
    assert_eq!(
        lists,
        [
            vec!["condr-test", "compact"],
            vec!["condr-late", "condr-test", "compact"]
        ],
        "without `/clear`, which is Condr's own"
    );
    let context = live.chat.context.expect("the context");
    assert_eq!((context.used, context.total), (1700, 1_000_000));
}

#[test]
fn a_conversation_resumed() {
    same("resume", &[SHORT, SHORT].concat());
}

#[test]
fn a_command_cut_off_by_the_end_of_its_process() {
    let mut expected = vec![
        "> scenario cut",
        "Run Bash: Wait a minute, exit 137 -> ||This command was cut off: it was killed while Claude Code … [Failed]",
        "= Lost",
    ];
    expected.extend(SHORT);
    same("cut", &expected);
}

#[test]
fn a_conversation_that_is_gone() {
    let live = replay("gone");
    assert!(!live.chat.ready);
    let problem = live.chat.problem.clone().expect("a problem");
    assert_eq!(problem.kind, ChatProblemKind::ConversationGone);
    assert!(problem.message.contains("No conversation found"));
    let read = Folder::new()
        .claude()
        .record(Path::new("/"), SESSION, None, &mut |event| {
            panic!("{event:?}")
        });
    assert_eq!(read, RecordRead::Gone);
}
