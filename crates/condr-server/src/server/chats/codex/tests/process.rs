//! What a process of its own is asked, with a script in the place of `codex`.

use super::super::Codex;
use super::*;
use crate::server::chats::adapter::Protocol as _;
use std::path::PathBuf;

/// Answers each request with the file named after it, and notes that it ended by itself.
const SCRIPT: &str = r#"#!/bin/sh
[ "$*" = app-server ] || exit 2
value() { case $line in *"\"$1\":\""*) rest=${line#*"\"$1\":\""}; printf %s "-${rest%%\"*}" ;; esac; }
while IFS= read -r line; do
    case $line in *'"id":'*) ;; *) continue ;; esac
    id=${line#*'"id":'}; id=${id%%,*}
    method=$(value method | tr / .)
    file="$CODEX_HOME/answer$method$(value threadId)$(value cursor)"
    if [ -f "$file" ]; then
        printf '{"method":"noise"}\n{"id":%s,"result":%s}\n' "$id" "$(cat "$file")"
    else
        printf '{"id":%s,"error":{"message":"no answer to %s"}}\n' "$id" "$method"
    fi
done
echo ended >> "$CODEX_HOME/ended"
"#;

struct Home(PathBuf);

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

impl Home {
    fn new() -> (Self, Codex) {
        use std::os::unix::fs::PermissionsExt as _;
        let home = std::env::temp_dir().join(format!("condr-codex-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(&home).unwrap();
        let executable = home.join("codex");
        std::fs::write(&executable, SCRIPT).unwrap();
        std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755)).unwrap();
        let codex = Codex {
            executable: Some(executable),
            environment: vec![("CODEX_HOME".into(), home.to_str().unwrap().into())],
        };
        let home = Self(home);
        home.answer("initialize", &json!({}));
        (home, codex)
    }

    fn answer(&self, name: &str, answer: &Value) {
        std::fs::write(self.0.join(format!("answer-{name}")), answer.to_string()).unwrap();
    }

    fn ended(&self) -> bool {
        self.0.join("ended").exists()
    }
}

#[test]
fn past_conversations_are_those_a_person_began_below_the_folder() {
    let (home, codex) = Home::new();
    let (real, link) = (home.0.join("real"), home.0.join("link"));
    std::fs::create_dir_all(real.join("sub")).unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();
    let real = condr_core::real_path(&real).unwrap();
    let thread = |id: &str, cwd: PathBuf, preview: &str| json!({ "id": id, "cwd": cwd, "preview": preview, "updatedAt": 5 });
    let mut named = thread("a", real.join("sub"), "Fix\nthis");
    named["name"] = json!("The fix");
    named["gitInfo"] = json!({ "branch": "fix" });
    let mut subagent = thread("b", real.clone(), "Look around");
    subagent["parentThreadId"] = json!("a");
    let beside = PathBuf::from(format!("{}-2", real.display()));
    let pages = [
        json!({ "data": [named, subagent], "nextCursor": "2" }),
        json!({ "data": [
            thread("c", real.clone(), "First line\nsecond"),
            thread("d", real.clone(), ""),
            thread("e", beside, "Elsewhere"),
        ] }),
    ];
    home.answer("thread.list", &pages[0]);
    home.answer("thread.list-2", &pages[1]);

    let found = codex.conversations(Some(&link)).unwrap();
    let shown: Vec<_> = found
        .iter()
        .map(|(past, first)| {
            (
                past.session_id.as_str(),
                past.title.as_str(),
                first.as_str(),
            )
        })
        .collect();
    let expected = [
        ("a", "The fix", "Fix\nthis"),
        ("c", "First line", "First line\nsecond"),
    ];
    assert_eq!(shown, expected);
    let (named, _) = &found[0];
    assert_eq!(named.branch.as_deref(), Some("fix"));
    assert_eq!(named.updated_at, 5000);
    assert_eq!(named.folder, real.join("sub"));
    // It was not killed.
    assert!(home.ended());
    // Everywhere, there is one more.
    assert_eq!(codex.conversations(None).unwrap().len(), 3);
}

#[test]
fn a_list_that_fails_says_why() {
    let (home, codex) = Home::new();
    let error = codex.conversations(None).unwrap_err();
    assert_eq!(error, "no answer to -thread.list");
    assert!(home.ended());
    let missing = Codex {
        executable: Some(home.0.join("nowhere")),
        environment: Vec::new(),
    };
    assert!(missing.conversations(None).is_err());
}

#[test]
fn an_image_is_read_from_the_conversations_record() {
    let (home, codex) = Home::new();
    let record = Record::read("image", &[]);
    let thread = record.lines[0]["result"]["data"][0]["id"].clone();
    let items = record.all("thread/items/list", &thread);
    let thread = thread.as_str().unwrap();
    home.answer(
        &format!("thread.items.list-{thread}"),
        &json!({ "data": items }),
    );
    let chat = Chat::load("image", &[]);
    let user = chat.conversation.entries().next().unwrap();
    let image = |entry: &EntryId, index| codex.image(Path::new(WORK), thread, entry, index);
    let (mime, bytes) = image(&user.id, 0).unwrap().unwrap();
    assert_eq!((mime.as_str(), &bytes[1..4]), ("image/png", &b"PNG"[..]));
    assert!(image(&user.id, 1).unwrap().is_none());
    assert!(image(&EntryId::new("nothing"), 0).unwrap().is_none());
}

#[test]
fn an_image_a_subagent_saw_is_read_from_its_file() {
    let (home, codex) = Home::new();
    let shot = home.0.join("shot.png");
    std::fs::write(&shot, b"pixels").unwrap();
    let started = json!({ "type": "subAgentActivity", "id": "s", "kind": "started", "agentThreadId": "child" });
    let seen = json!({ "type": "imageView", "id": "v", "path": shot });
    // An older conversation, which has only its Turns.
    home.answer(
        "thread.turns.list-old",
        &json!({ "data": [{ "id": "t", "items": [started] }] }),
    );
    home.answer(
        "thread.items.list-child",
        &json!({ "data": [{ "turnId": "u", "item": seen }] }),
    );
    let image = || {
        codex
            .image(Path::new(WORK), "old", &EntryId::new("v"), 0)
            .unwrap()
    };
    assert_eq!(image(), Some(("image/png".to_owned(), b"pixels".to_vec())));
    std::fs::remove_file(shot).unwrap();
    assert_eq!(image(), None);
}
