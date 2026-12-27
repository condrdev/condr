//! What a process of its own is asked, with a script in the place of an Agent's CLI.

use super::super::past::conversations;
use super::*;
use crate::server::chats::one_off::Runs;
use std::os::unix::fs::PermissionsExt as _;

/// Runs `test` with an OpenCode that answers its requests with `answers`, in order. It starts
/// what runs on after it, whose PID is in the file given to `test`, and writes a line that is
/// no text before each answer.
fn with(answers: &[Value], test: impl FnOnce(&dyn Fn(&Path) -> Result<Vec<Value>, String>, &Path)) {
    let home = std::env::temp_dir().join(format!("condr-acp-{}", uuid::Uuid::now_v7()));
    std::fs::create_dir_all(&home).unwrap();
    for (at, answer) in answers.iter().enumerate() {
        let mut answer = answer.clone();
        answer["id"] = (at + 1).into();
        let told = [b"\xff\n", format!("{answer}\n").as_bytes()].concat();
        std::fs::write(home.join((at + 1).to_string()), told).unwrap();
    }
    let executable = home.join("opencode");
    let script = "#!/bin/sh\n[ \"$*\" = acp ] || exit 2\nat=1\n\
        sleep 60 &\necho $! > \"${0%/*}/server\"\n\
        while IFS= read -r line; do cat \"${0%/*}/$at\"; at=$((at + 1)); done\n";
    std::fs::write(&executable, script).unwrap();
    std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755)).unwrap();
    let condr_core::ChatProtocol::Acp(spec) = AgentKind::OpenCode.chat().unwrap().protocol else {
        panic!("it speaks ACP");
    };
    let listed = |folder: &Path| {
        let runs = Runs {
            executable: Some(executable.clone()),
            environment: Vec::new(),
        };
        let found = conversations(spec, &runs, Some(folder))?;
        let shown = found.into_iter().map(|(past, opening)| {
            assert_eq!(opening, "", "the list has no first message");
            json!([past.session_id, past.title, past.updated_at])
        });
        Ok(shown.collect())
    };
    test(&listed, &home.join("server"));
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn past_conversations_are_those_a_person_began_below_the_folder() {
    let can = json!({ "sessionCapabilities": { "list": {} } });
    let session = |id: &str, folder: &str, title: Value, second: u8| {
        json!({
            "sessionId": id,
            "cwd": folder,
            "title": title,
            "updatedAt": format!("1970-01-01T00:00:0{second}Z"),
        })
    };
    let mut child = session("child", "/work", "Look around".into(), 1);
    child["_meta"] = json!({ "opencode/child-session": { "parentID": "a" } });
    let page = |sessions: Value| json!({ "result": { "sessions": sessions, "nextCursor": "x" } });
    let last = page(json!([
        session("empty", "/work", "New session - 2026".into(), 3),
        session("beside", "/work-2", "Elsewhere".into(), 4),
        session("b", "/work", Value::Null, 5),
    ]));
    let answers = [
        json!({ "result": hello(can) }),
        page(json!([
            session("a", "/work/api", "Fix\nthis".into(), 2),
            child
        ])),
        last.clone(),
        // The last page over and over.
        last,
    ];
    with(&answers, |listed, _| {
        assert_eq!(
            listed(Path::new("/work")).unwrap(),
            [json!(["b", "OpenCode", 5000]), json!(["a", "Fix", 2000])]
        );
    });
}

#[test]
fn a_list_that_cannot_be_had_says_why() {
    let refused = json!({ "error": { "code": -32603, "message": "The database is locked" } });
    let can = json!({ "sessionCapabilities": { "list": {} } });
    with(&[json!({ "result": hello(can) }), refused], |listed, _| {
        let error = listed(Path::new("/work")).unwrap_err();
        assert!(error.contains("The database is locked"), "{error}");
    });
    // One that keeps no list has no conversations to show, and no second answer here.
    with(&[json!({ "result": hello(json!({})) })], |listed, _| {
        assert!(listed(Path::new("/work")).unwrap().is_empty());
    });
}

#[test]
fn one_from_before_its_protocol_says_which_version_is_needed() {
    let executable = std::env::temp_dir().join(format!("condr-acp-{}", uuid::Uuid::now_v7()));
    let script = "#!/bin/sh\necho \"error: unexpected argument 'acp' found\" >&2\nexit 2\n";
    std::fs::write(&executable, script).unwrap();
    std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755)).unwrap();
    let chat = AgentKind::OpenCode.chat().unwrap();
    let condr_core::ChatProtocol::Acp(spec) = chat.protocol else {
        panic!("it speaks ACP");
    };
    let runs = Runs {
        executable: Some(executable.clone()),
        environment: Vec::new(),
    };
    let error = conversations(spec, &runs, None).map(|_| ()).unwrap_err();
    let [major, minor, patch] = chat.oldest;
    let needed = format!("{major}.{minor}.{patch} is needed");
    assert!(error.contains(&needed), "{error}");
    std::fs::remove_file(executable).unwrap();
}

/// An MCP server for one, which the end of its CLI's input does not end.
#[test]
fn what_the_cli_started_ends_with_it() {
    with(
        &[json!({ "result": hello(json!({})) })],
        |listed, server| {
            listed(Path::new("/work")).unwrap();
            let server = std::fs::read_to_string(server).unwrap();
            let server = server.trim().parse().unwrap();
            assert_eq!(condr_core::ProcessIdentity::of(server), None);
        },
    );
}
