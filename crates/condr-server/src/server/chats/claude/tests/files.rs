//! What the CLI keeps in the home folder, under one of the test's own.

use super::*;
use crate::server::chats::adapter::Past;
use condr_core::chat::{TurnId, Until};
use std::process::Command;

fn git(folder: &Path, arguments: &[&str]) {
    let output = Command::new("git")
        .arg("-C")
        .arg(folder)
        .args(arguments)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

fn repository(folder: &Path) {
    std::fs::create_dir_all(folder).unwrap();
    git(folder, &["init", "-q"]);
    git(
        folder,
        &[
            "-c",
            "user.name=a",
            "-c",
            "user.email=a@b",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "a",
        ],
    );
}

/// The keys the CLI would look a folder up by.
fn trusted_keys(folder: &Folder) -> Vec<String> {
    let global = std::fs::read(folder.0.join(".claude.json")).unwrap();
    let global: Value = serde_json::from_slice(&global).unwrap();
    let projects = global["projects"].as_object().unwrap().iter();
    let trusted = projects.filter(|(_, project)| project["hasTrustDialogAccepted"] == true);
    trusted.map(|(folder, _)| folder.clone()).collect()
}

fn slashes(path: &Path) -> String {
    let path = condr_core::real_path(path).unwrap();
    path.to_string_lossy().replace('\\', "/")
}

#[test]
fn a_repository_is_trusted_by_its_main_checkout() {
    let folder = Folder::new();
    let claude = folder.claude();
    let main = folder.0.join("main");
    repository(&main);
    let worktree = folder.0.join("elsewhere");
    git(
        &main,
        &["worktree", "add", "-q", worktree.to_str().unwrap()],
    );
    std::fs::create_dir(worktree.join("src")).unwrap();
    assert_eq!(claude.trusted(&worktree).unwrap(), Some(false));
    claude.trust(&worktree.join("src")).unwrap();
    assert_eq!(trusted_keys(&folder), [slashes(&main)]);
    for trusted in [&main, &worktree, &worktree.join("src")] {
        assert_eq!(claude.trusted(trusted).unwrap(), Some(true));
    }
}

#[test]
fn trust_covers_the_folders_below_but_no_repository_there() {
    let folder = Folder::new();
    let claude = folder.claude();
    let plain = folder.0.join("plain");
    let below = plain.join("a/b");
    std::fs::create_dir_all(&below).unwrap();
    repository(&plain.join("cloned"));
    claude.trust(&plain).unwrap();
    assert_eq!(trusted_keys(&folder), [slashes(&plain)]);
    assert_eq!(claude.trusted(&below).unwrap(), Some(true));
    assert_eq!(claude.trusted(&plain.join("cloned")).unwrap(), Some(false));
    assert_eq!(claude.trusted(&folder.0).unwrap(), Some(false));
}

#[test]
fn trusting_a_folder_changes_nothing_else() {
    let folder = Folder::new();
    let work = folder.0.join("work");
    std::fs::create_dir(&work).unwrap();
    let key = slashes(&work);
    let before = json!({"z": 1, "projects": {"/other": {"hasTrustDialogAccepted": false},
        &key: {"allowedTools": ["Bash"]}}, "a": {"deep": [1.5, null]}});
    let file = folder.write(".claude.json", before.to_string());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    }
    folder.claude().trust(&work).unwrap();
    let after = std::fs::read_to_string(&file).unwrap();
    let mut expected = before;
    expected["projects"][&key]["hasTrustDialogAccepted"] = true.into();
    // In the order the CLI wrote it, and as it lays it out.
    assert_eq!(after, serde_json::to_string_pretty(&expected).unwrap());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
    assert!(!folder.0.join(".claude.json.lock").exists());
}

#[test]
fn what_claude_writes_at_the_same_moment_stays() {
    let folder = Folder::new();
    let work = folder.0.join("work");
    std::fs::create_dir(&work).unwrap();
    let file = folder.write(".claude.json", r#"{"numStartups": 1}"#);
    // Claude Code has the lock, and has read the file but not written it yet.
    let lock = folder.0.join(".claude.json.lock");
    std::fs::create_dir(&lock).unwrap();
    let claude = folder.claude();
    std::thread::scope(|scope| {
        let trust = scope.spawn(|| claude.trust(&work));
        std::thread::sleep(std::time::Duration::from_millis(150));
        assert!(!trust.is_finished(), "it waits for the lock");
        std::fs::write(&file, r#"{"numStartups": 2}"#).unwrap();
        std::fs::remove_dir(&lock).unwrap();
        trust.join().unwrap().unwrap();
    });
    let after: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(after["numStartups"], 2);
    assert_eq!(claude.trusted(&work).unwrap(), Some(true));
}

/// Only Unix lets a test set the time of a folder.
#[cfg(unix)]
#[test]
fn a_lock_left_behind_is_taken_over() {
    let folder = Folder::new();
    let work = folder.0.join("work");
    std::fs::create_dir(&work).unwrap();
    let lock = folder.0.join(".claude.json.lock");
    std::fs::create_dir(&lock).unwrap();
    let past = std::time::SystemTime::now() - std::time::Duration::from_secs(60);
    std::fs::File::open(&lock)
        .unwrap()
        .set_modified(past)
        .unwrap();
    folder.claude().trust(&work).unwrap();
    assert!(!lock.exists());
}

#[test]
fn a_file_it_cannot_read_is_left_alone() {
    let folder = Folder::new();
    let work = folder.0.join("work");
    std::fs::create_dir(&work).unwrap();
    let claude = folder.claude();
    for broken in ["{\"projects\": ", "[]", "{\"projects\": 7}"] {
        let file = folder.write(".claude.json", broken);
        assert!(claude.trust(&work).is_err(), "{broken}");
        assert_eq!(std::fs::read_to_string(file).unwrap(), broken);
    }
}

#[test]
fn who_has_a_conversation_open() {
    let folder = Folder::new();
    let claude = folder.claude();
    assert_eq!(claude.holder(SESSION), None);
    let own = std::process::id();
    let started = condr_core::ProcessIdentity::of(own).unwrap().started_at * 1000;
    let session = |pid: u64, started: u64| {
        json!({"pid": pid, "sessionId": SESSION, "startedAt": started}).to_string()
    };
    folder.write("config/sessions/broken.json", "{");
    folder.write(
        "config/sessions/1.json",
        json!({"sessionId": SESSION}).to_string(),
    );
    folder.write("config/sessions/2.json", session(u64::MAX, started));
    assert_eq!(claude.holder(SESSION), None);
    folder.write("config/sessions/3.json", session(own.into(), started + 500));
    assert_eq!(claude.holder(SESSION), Some(own));
    assert_eq!(claude.holder("another"), None);
    // The number is another process's by now, which started after that one wrote this.
    folder.write(
        "config/sessions/3.json",
        session(own.into(), started - 60_000),
    );
    assert_eq!(claude.holder(SESSION), None);
}

#[test]
fn the_recorded_process_names_its_conversation() {
    let recorded = recordings().join("resume.record/sessions/4242.json");
    let said: Value = serde_json::from_slice(&std::fs::read(recorded).unwrap()).unwrap();
    assert_eq!(said["pid"], 4242);
    assert_eq!(said["sessionId"], SESSION);
    assert!(said["startedAt"].is_u64());
}

fn row(uuid: &str, parent: Option<&str>, more: Value) -> Value {
    let mut row = json!({"uuid": uuid, "parentUuid": parent, "isSidechain": false,
        "timestamp": "2026-01-01T00:00:00.000Z", "cwd": "/work", "gitBranch": "main"});
    row.as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    row
}

fn user(uuid: &str, parent: Option<&str>, said: &str) -> Value {
    row(
        uuid,
        parent,
        json!({"type": "user", "message": {"role": "user", "content": said}}),
    )
}

fn reply(uuid: &str, parent: &str, id: &str, block: Value) -> Value {
    let stop = if block["type"] == "tool_use" {
        "tool_use"
    } else {
        "end_turn"
    };
    row(
        uuid,
        Some(parent),
        json!({"type": "assistant", "message": {"id": id, "model": "claude-opus-5-6",
            "stop_reason": stop, "content": [block]}}),
    )
}

fn says(text: &str) -> Value {
    json!({"type": "text", "text": text})
}

fn runs(id: &str) -> Value {
    json!({"type": "tool_use", "id": id, "name": "Bash", "input": {"command": id}})
}

fn ran(uuid: &str, parent: &str, call: &str) -> Value {
    row(
        uuid,
        Some(parent),
        json!({"type": "user", "sourceToolAssistantUUID": parent,
            "message": {"content": [{"type": "tool_result", "tool_use_id": call, "content": call}]}}),
    )
}

#[test]
fn a_branch_left_by_a_rewind_is_not_shown() {
    let folder = Folder::new();
    let rows = [
        user("1", None, "first"),
        reply("2", "1", "a", says("One.")),
        user("3", Some("2"), "wrong turn"),
        reply("4", "3", "b", says("Lost.")),
        user("5", Some("2"), "right turn"),
        reply("6", "5", "c", says("Found.")),
    ];
    folder.rows(SESSION, &rows);
    let first = ["> first", "One.", "= Completed"];
    let shown = read(&folder.claude(), SESSION).shown();
    let right = ["> right turn", "Found.", "= Completed"];
    assert_eq!(shown, [first, right].concat());
    // Rewound, and nothing said since.
    let mut rows = rows[..4].to_vec();
    rows.push(json!({"type": "last-prompt", "leafUuid": "2", "rewound": true}));
    folder.rows(SESSION, &rows);
    assert_eq!(read(&folder.claude(), SESSION).shown(), first);
}

#[test]
fn a_conversation_goes_on_from_the_last_thing_said_before_a_turn() {
    let folder = Folder::new();
    let rows = [
        user("1", None, "first"),
        reply("2", "1", "a", says("One.")),
        user("3", Some("2"), "left behind"),
        reply("4", "3", "b", says("Lost.")),
        user("5", Some("2"), "second"),
        reply("6", "5", "c", says("Two.")),
        row(
            "7",
            Some("6"),
            json!({"type": "system", "subtype": "turn_duration"}),
        ),
        user("8", Some("7"), "third"),
    ];
    folder.rows(SESSION, &rows);
    let claude = folder.claude();
    let starts = |conversation, last: &str, next: Option<&str>| {
        let start = Start {
            directory: "/work".into(),
            conversation,
            until: Some(Until {
                last: TurnId::new(last),
                next: next.map(TurnId::new),
            }),
            load: false,
            settings: Settings::default(),
            trusted: false,
        };
        let adapter = claude.adapter(AgentKind::Claude.chat().unwrap(), start);
        adapter.map(|adapter| adapter.command().0.join(" "))
    };
    let resumed = || adapter::StartFrom::Resume(SESSION.into());
    let back = |last, next| starts(resumed(), last, next);
    let at = |row: &str| format!("--resume {SESSION} --resume-session-at {row}");
    assert_eq!(back("1", Some("5")).unwrap(), at("2"));
    assert_eq!(back("5", Some("8")).unwrap(), at("6"));
    // One the Agent began by itself has another id in the record.
    assert_eq!(back("itself", Some("8")).unwrap(), at("6"));
    assert_eq!(back("8", None).unwrap(), format!("--resume {SESSION}"));
    assert!(back("3", Some("9")).is_err());

    let forked = |last, next| {
        let fork = adapter::StartFrom::Fork {
            from: SESSION.into(),
            id: "new".into(),
            title: Some("Rows (2)".into()),
        };
        starts(fork, last, next)
    };
    let new = format!("--resume {SESSION} --fork-session --session-id new --name=Rows (2)");
    let at = |row: &str| format!("{new} --resume-session-at {row}");
    assert_eq!(forked("1", Some("5")).unwrap(), at("2"));
    assert_eq!(forked("8", None).unwrap(), new);
    // What it branches off from has been left behind since.
    assert_eq!(forked("3", None).unwrap(), at("4"));
    assert_eq!(forked("3", Some("9")).unwrap(), at("4"));
    assert_eq!(forked("itself", Some("3")).unwrap(), at("2"));
    let part = Until {
        last: TurnId::new("3"),
        next: None,
    };
    let mut said = Vec::new();
    claude.record(Path::new("/"), SESSION, Some(&part), &mut |event| {
        if let Event::TurnStarted { id, .. } = event {
            said.push(id.to_string());
        }
    });
    assert_eq!(said, ["1", "3"]);
}

#[test]
fn tools_called_at_once_are_all_shown() {
    let folder = Folder::new();
    let shown = |rows: &[Value]| {
        folder.rows(SESSION, rows);
        read(&folder.claude(), SESSION).shown()
    };
    let expected = [
        "> both",
        "Run Bash: left, exit 0 -> left",
        "Run Bash: right, exit 0 -> right",
        "Both ran.",
        "= Completed",
    ];
    // Each result hangs on its own call, so one of them is a branch by itself.
    let results_after = [
        user("1", None, "both"),
        reply("2", "1", "a", runs("left")),
        reply("3", "2", "a", runs("right")),
        ran("4", "2", "left"),
        ran("5", "3", "right"),
        reply("6", "5", "b", says("Both ran.")),
    ];
    assert_eq!(shown(&results_after), expected);
    // And so is a call, when what leads on is another's result.
    let result_between = [
        user("1", None, "both"),
        reply("2", "1", "a", runs("left")),
        ran("4", "2", "left"),
        reply("3", "2", "a", runs("right")),
        ran("5", "3", "right"),
        reply("6", "4", "b", says("Both ran.")),
    ];
    assert_eq!(shown(&result_between), expected);
}

#[test]
fn a_compaction_within_a_turn_leaves_a_line_there() {
    let folder = Folder::new();
    let mut boundary = row(
        "5",
        None,
        json!({"type": "system", "subtype": "compact_boundary"}),
    );
    boundary["logicalParentUuid"] = "4".into();
    let mut summary = user("6", Some("5"), "This session is being continued");
    summary["isCompactSummary"] = true.into();
    folder.rows(
        SESSION,
        &[
            user("1", None, "long"),
            reply("2", "1", "a", runs("work")),
            ran("4", "2", "work"),
            boundary,
            summary,
            reply("7", "6", "b", says("Done.")),
        ],
    );
    assert_eq!(
        read(&folder.claude(), SESSION).shown(),
        [
            "> long",
            "Run Bash: work, exit 0 -> work",
            "- Compacted",
            "Done.",
            "= Completed"
        ]
    );
}

#[test]
fn how_a_command_without_an_answer_ended() {
    let folder = Folder::new();
    let command = |name: &str| {
        let said = format!("<command-name>/{name}</command-name><command-args>now</command-args>");
        user("1", None, &said)
    };
    let shown = |rows: &[Value]| {
        folder.rows(SESSION, rows);
        read(&folder.claude(), SESSION).shown()
    };
    // One of the CLI's own may have nothing to say.
    assert_eq!(shown(&[command("rename")]), ["> /rename now", "= Unknown"]);
    // A Skill's is there for the model, which was cut off.
    let mut skill = user("2", Some("1"), "Do as follows.");
    skill["isMeta"] = true.into();
    skill["turnCompanion"] = true.into();
    assert_eq!(
        shown(&[command("deploy"), skill]),
        ["> /deploy now", "= Lost"]
    );
}

#[test]
fn lines_cut_or_unknown_do_not_end_the_reading() {
    let folder = Folder::new();
    let file = folder.rows(
        SESSION,
        &[
            json!({"type": "hologram", "uuid": 7}),
            user("1", None, "hello"),
            row(
                "2",
                Some("1"),
                json!({"type": "attachment", "attachment": {"type": "hologram"}}),
            ),
            json!({"type": "custom-title", "customTitle": "Mine"}),
            reply("3", "2", "a", says("Hi. HALF")),
            row("4", Some("3"), json!({"type": "hologram", "size": "HUGE"})),
            user("5", Some("4"), "and now"),
        ],
    );
    let text = std::fs::read_to_string(&file).unwrap();
    // Half a character, as JavaScript leaves one it cuts.
    let mut text = text
        .replace("HALF", r"\ud83d")
        .replace("\"HUGE\"", "1e999")
        .into_bytes();
    text.splice(0..0, *b"{\"type\": \"us\n\xff\xfe\n\n");
    text.extend_from_slice(br#"{"type": "assistant", "uuid": "6", "parentUuid": "5", "mess"#);
    std::fs::write(&file, text).unwrap();
    let chat = read(&folder.claude(), SESSION);
    assert_eq!(chat.title.as_deref(), Some("Mine"));
    // What was cut off with the process was never answered.
    assert_eq!(
        chat.shown(),
        [
            "> hello",
            "Hi. \u{fffd}",
            "= Completed",
            "> and now",
            "= Lost"
        ]
    );
}

#[test]
fn a_conversation_is_found_in_any_folder_and_only_there() {
    let folder = Folder::new();
    let claude = folder.claude();
    folder.rows(SESSION, &[user("1", None, "hello")]);
    assert_eq!(read(&claude, SESSION).shown()[0], "> hello");
    for name in ["", "../config", "a/b"] {
        let read = claude.record(Path::new("/"), name, None, &mut |_| {});
        assert_eq!(read, RecordRead::Gone, "{name}");
    }
}

#[test]
fn an_image_a_subagent_saw() {
    let folder = Folder::new();
    folder.rows(
        SESSION,
        &[
            user("1", None, "look"),
            reply(
                "2",
                "1",
                "a",
                json!({"type": "tool_use", "id": "agent", "name": "Agent",
                "input": {"description": "Look"}}),
            ),
        ],
    );
    let base = format!("config/projects/-work/{SESSION}/subagents/agent-x");
    folder.write(&format!("{base}.meta.json"), r#"{"toolUseId": "agent"}"#);
    let result = json!({"type": "tool_result", "tool_use_id": "read", "content": [
        {"type": "text", "text": "a picture"},
        {"type": "image", "source": {"type": "base64", "media_type": "image/png", "data": "QUJD"}},
    ]});
    let rows = [
        reply(
            "s1",
            "s0",
            "b",
            json!({"type": "tool_use", "id": "read", "name": "Read",
            "input": {"file_path": "/work/a.png"}}),
        ),
        row(
            "s2",
            Some("s1"),
            json!({"type": "user", "message": {"content": [result]}}),
        ),
    ];
    folder.write(
        &format!("{base}.jsonl"),
        rows.map(|row| format!("{row}\n")).concat(),
    );
    let claude = folder.claude();
    let chat = read(&claude, SESSION);
    let entry = chat.entry("read");
    let EntryContent::Tool(call) = &entry.content else {
        panic!("{entry:?}");
    };
    assert_eq!(
        (call.images[0].id.as_str(), call.images[0].bytes),
        ("read:0", 3)
    );
    let image = claude.image(Path::new("/"), SESSION, &entry.id, 0).unwrap();
    assert_eq!(image, Some(("image/png".to_owned(), b"ABC".to_vec())));
}

#[test]
fn past_conversations() {
    let folder = Folder::new();
    let claude = folder.claude();
    assert_eq!(claude.conversations(None), Ok(Vec::new()));
    let id = |last: u32| format!("00000000-0000-4000-8000-{last:012}");
    let at = |mut row: Value, minute: u32, cwd: &str| {
        row["timestamp"] = format!("2026-01-01T00:{minute:02}:00.000Z").into();
        row["cwd"] = cwd.into();
        row
    };
    folder.rows(
        &id(1),
        &[
            at(
                user("1", None, "<command-name>/model</command-name>"),
                1,
                "/work",
            ),
            at(user("2", None, "Fix the login\nplease"), 1, "/work"),
            at(reply("3", "2", "a", says("Fixed.")), 5, "/work/deeper"),
        ],
    );
    // One of `claude -p`, and with a title of its own by then.
    let mut printed = at(user("1", None, "Say hi"), 9, "/work/sub");
    printed["entrypoint"] = "sdk-cli".into();
    printed["gitBranch"] = "HEAD".into();
    let title = json!({"type": "ai-title", "aiTitle": "Greeting"});
    folder.rows(&id(2), &[printed, title]);
    folder.rows(&id(3), &[at(user("1", None, "Elsewhere"), 7, "/workshop")]);
    // Nothing was said in it.
    let only = user("1", None, "<command-name>/clear</command-name>");
    folder.rows(&id(4), &[at(only, 8, "/work")]);
    let mut aside = at(user("1", None, "A subagent's"), 8, "/work");
    aside["isSidechain"] = true.into();
    folder.rows(&id(5), &[aside]);
    folder.rows(
        "agent-a1",
        &[at(user("1", None, "A subagent's"), 8, "/work")],
    );

    let list = claude.conversations(None).unwrap();
    assert_eq!(list[2].1, "Fix the login\nplease");
    let told = |list: Vec<Past>| -> Vec<_> {
        let list = list.into_iter();
        list.map(|(it, _)| {
            (
                it.title,
                it.folder.display().to_string(),
                it.branch,
                it.updated_at,
            )
        })
        .collect()
    };
    let row = |title: &str, folder: &str, branch: Option<&str>, minute: u64| {
        let start = 1_767_225_600_000;
        let updated = start + minute * 60_000;
        (
            title.to_owned(),
            folder.to_owned(),
            branch.map(str::to_owned),
            updated,
        )
    };
    let greeting = row("Greeting", "/work/sub", None, 9);
    let login = row("Fix the login", "/work", Some("main"), 5);
    let elsewhere = row("Elsewhere", "/workshop", Some("main"), 7);
    let all = told(claude.conversations(None).unwrap());
    assert_eq!(all, [greeting.clone(), elsewhere, login.clone()]);
    let here = told(claude.conversations(Some(Path::new("/work"))).unwrap());
    assert_eq!(here, [greeting, login]);
}

#[test]
fn a_past_conversation_is_read_again_only_once_it_changed() {
    let folder = Folder::new();
    let claude = folder.claude();
    let titles = || -> Vec<_> {
        let list = claude.conversations(None).unwrap();
        list.into_iter().map(|(it, _)| it.title).collect()
    };
    let file = folder.rows(SESSION, &[user("1", None, "one")]);
    assert_eq!(titles(), ["one"]);
    let time = std::fs::metadata(&file).unwrap().modified().unwrap();
    folder.rows(SESSION, &[user("1", None, "two")]);
    let write = std::fs::File::options().write(true).open(&file).unwrap();
    write.set_modified(time).unwrap();
    assert_eq!(titles(), ["one"], "nothing says it changed");
    folder.rows(SESSION, &[user("1", None, "three")]);
    assert_eq!(titles(), ["three"]);
    std::fs::remove_file(&file).unwrap();
    assert!(titles().is_empty());
}

#[test]
fn a_long_conversation_is_told_by_its_ends() {
    let folder = Folder::new();
    let mut rows = vec![user("0", None, "The beginning")];
    for at in 1..400 {
        let (own, before) = (at.to_string(), (at - 1).to_string());
        rows.push(reply(&own, &before, &own, says(&"middle ".repeat(100))));
    }
    let mut last = user("400", Some("399"), "The end");
    last["timestamp"] = "2026-01-02T00:00:00.000Z".into();
    last["gitBranch"] = "later".into();
    rows.push(last);
    folder.rows(SESSION, &rows);
    let list = folder.claude().conversations(None).unwrap();
    let (past, _) = &list[0];
    assert_eq!(past.title, "The beginning");
    assert_eq!(past.branch.as_deref(), Some("later"));
    assert_eq!(past.updated_at, 1_767_225_600_000 + 24 * 60 * 60 * 1000);
}
