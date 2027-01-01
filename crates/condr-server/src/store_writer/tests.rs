use super::*;
use crate::test_support::unique_suffix;
use std::fs;

struct TestDirectory(PathBuf);

impl TestDirectory {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!("condr-store-{}", unique_suffix()));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn store(&self) -> PathBuf {
        self.0.join(crate::store::FILE_NAME)
    }

    /// The files set aside next to the store.
    fn set_aside(&self) -> Vec<PathBuf> {
        fs::read_dir(&self.0)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .filter(|path| {
                path.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("server.sqlite.unreadable-")
            })
            .collect()
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn task(id: u128, title: &str, order: i64) -> Task {
    Task {
        id: TaskId::from_u128(id),
        title: title.into(),
        description: Some(format!("{title}, in detail\nover two lines")),
        repository: Some("/src/api".into()),
        order,
        archived: false,
        workspace: None,
        made_workspace: false,
        starting: false,
        last: None,
    }
}

/// The migrations the database at `path` has run, by version.
fn applied(path: &Path) -> Vec<i32> {
    let connection = Connection::open(path).unwrap();
    let mut statement = connection
        .prepare("SELECT version FROM refinery_schema_history ORDER BY version")
        .unwrap();
    statement
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// Every migration this build has, by version.
fn latest() -> Vec<i32> {
    crate::store::migrations::runner()
        .get_migrations()
        .iter()
        .map(|migration| migration.version())
        .collect()
}

fn sorted(mut tasks: Vec<Task>) -> Vec<Task> {
    tasks.sort_by_key(|task| task.id);
    tasks
}

/// ADR 0068: what the Server writes is what it reads back after a restart: created,
/// edited, reordered, archived, restored and deleted Tasks, links and last places.
#[test]
fn the_store_keeps_every_change_across_a_restart() {
    let directory = TestDirectory::new();
    let opened = StoreWriter::open(&directory.store()).unwrap();
    assert!(opened.tasks.is_empty());

    let mut first = task(1, "Fix the login bug", 0);
    let mut second = task(2, "修复输入法", -1);
    let third = task(3, "Dropped", -2);
    for task in [&first, &second, &third] {
        opened.store.schedule_task(task.id, Some(task.clone()));
    }
    // Edited, moved, started and archived, then restored.
    first.title = "Fix the login bug on Safari".into();
    first.order = 5;
    first.workspace = Some(WorkspaceId::from_u64(7));
    first.made_workspace = true;
    first.last = Some(LastPlace {
        path: "/src/api-login".into(),
        branch: Some("worktree/fix-the-login-bug".into()),
        base_branch: Some("main".into()),
        managed: true,
        repository: Some("/src/api".into()),
    });
    second.archived = true;
    second.repository = None;
    opened.store.schedule_task(first.id, Some(first.clone()));
    opened.store.schedule_task(second.id, Some(second.clone()));
    opened.store.schedule_task(third.id, None);
    opened.store.shutdown().unwrap();
    drop(opened);
    assert_eq!(applied(&directory.store()), latest());

    let reopened = StoreWriter::open(&directory.store()).unwrap();
    assert_eq!(
        sorted(reopened.tasks.clone()),
        vec![first.clone(), second.clone()]
    );
    assert!(directory.set_aside().is_empty());

    second.archived = false;
    reopened
        .store
        .schedule_task(second.id, Some(second.clone()));
    reopened.store.shutdown().unwrap();
    drop(reopened);
    let restored = StoreWriter::open(&directory.store()).unwrap();
    assert_eq!(sorted(restored.tasks.clone()), vec![first, second]);
}

/// ADR 0068 and 0028: a database a newer Server has migrated further, one whose migration
/// has been edited since it ran, and one that is not a database are renamed aside, never
/// overwritten, and the Server starts with no Tasks.
#[test]
fn a_newer_edited_or_unreadable_store_is_set_aside_and_tasks_start_empty() {
    for change in [
        "INSERT INTO refinery_schema_history (version, name, applied_on, checksum) \
         VALUES (9999, 'from_a_newer_server', '2026-11-18T00:00:00Z', '0')",
        "UPDATE refinery_schema_history SET checksum = '0' WHERE version = 1",
    ] {
        let directory = TestDirectory::new();
        let opened = StoreWriter::open(&directory.store()).unwrap();
        let kept = task(1, "Kept", 0);
        opened.store.schedule_task(kept.id, Some(kept));
        opened.store.shutdown().unwrap();
        drop(opened);
        Connection::open(directory.store())
            .unwrap()
            .execute_batch(change)
            .unwrap();

        let opened = StoreWriter::open(&directory.store()).unwrap();
        assert!(opened.tasks.is_empty());
        let aside = directory.set_aside();
        assert_eq!(aside.len(), 1);
        let left = Connection::open(&aside[0]).unwrap();
        let count = |sql: &str| left.query_row(sql, [], |row| row.get::<_, i64>(0)).unwrap();
        assert_eq!(
            count("SELECT count(*) FROM refinery_schema_history WHERE checksum = '0'"),
            1,
            "left as it was"
        );
        assert_eq!(count("SELECT count(*) FROM tasks"), 1, "its Task kept");
        drop(opened);
        assert_eq!(applied(&directory.store()), latest());
    }

    let directory = TestDirectory::new();
    fs::write(directory.store(), b"not a database, just text").unwrap();
    let opened = StoreWriter::open(&directory.store()).unwrap();
    assert!(opened.tasks.is_empty());
    let aside = directory.set_aside();
    assert_eq!(aside.len(), 1);
    assert_eq!(fs::read(&aside[0]).unwrap(), b"not a database, just text");
}

/// A store another Server holds, or one that cannot be opened for a reason that may pass,
/// is left exactly as it is: the caller keeps its Tasks in memory.
#[test]
fn a_store_in_use_or_unavailable_is_left_alone() {
    let directory = TestDirectory::new();
    let first = StoreWriter::open(&directory.store()).unwrap();
    let error = StoreWriter::open(&directory.store())
        .err()
        .expect("a second Server cannot open a held store");
    assert!(error.to_string().contains("another Server"), "{error}");
    assert!(directory.set_aside().is_empty(), "nothing is set aside");
    let kept = task(1, "Kept", 0);
    first.store.schedule_task(kept.id, Some(kept.clone()));
    first.store.shutdown().unwrap();
    drop(first);
    assert_eq!(
        StoreWriter::open(&directory.store()).unwrap().tasks,
        vec![kept]
    );

    // A directory where the file should be cannot be opened, and is not a damaged store.
    let directory = TestDirectory::new();
    fs::create_dir(directory.store()).unwrap();
    assert!(StoreWriter::open(&directory.store()).is_err());
    assert!(directory.set_aside().is_empty());
    assert!(directory.store().is_dir());
}

#[cfg(unix)]
#[test]
fn the_store_is_the_persons_alone() {
    use std::os::unix::fs::PermissionsExt as _;
    let directory = TestDirectory::new();
    let store = directory.0.join("data").join(crate::store::FILE_NAME);
    let opened = StoreWriter::open(&store).unwrap();
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&store), 0o600);
    assert_eq!(mode(store.parent().unwrap()), 0o700);
    drop(opened);
}

/// ADR 0082, ADR 0120: Teams and group chats come back as they were written, and a deleted
/// one does not.
#[test]
fn teams_and_group_chats_survive_a_restart() {
    use condr_core::chat::{MessagePart, Origin, SenderKind};
    use condr_core::group::{
        GroupEntry, GroupEntryContent, GroupMessage, GroupPause, GroupQueued, GroupRecord, Hand,
        MemberRecord, Waiting,
    };
    use condr_core::{AgentKind, Role, RoleSettings};
    let directory = TestDirectory::new();
    let team = |id: u128, name: &str| Team {
        id: Some(TeamId::from_u128(id)),
        name: name.into(),
        description: "两个人".into(),
        max_members: 4,
        roles: vec![Role {
            name: "lead".into(),
            agent: AgentKind::Claude,
            description: "leads".into(),
            prompt: "You lead.".into(),
            leader: true,
            settings: RoleSettings {
                model: Some("opus".into()),
                ultracode: Some(true),
                ..RoleSettings::default()
            },
        }],
    };
    let message = |id| GroupMessage {
        id: MessageId::from_u128(id),
        from: Sender {
            kind: SenderKind::User,
            name: None,
            origin: Origin::Phone,
        },
        pane: None,
        parts: vec![MessagePart::Text("修好它".into())],
        to: vec!["lead".into()],
        reply: None,
        undelivered: Vec::new(),
        changed: None,
    };
    let entry = |id, content| GroupEntry { id, at: 7, content };
    let (kept, gone, lead) = (
        PaneId::from_u64(4),
        PaneId::from_u64(8),
        PaneId::from_u64(5),
    );
    let member = MemberRecord {
        seen: 2,
        briefed: true,
        waiting: vec![Waiting {
            entry: 2,
            asks: true,
        }],
        hands: vec![Hand {
            id: MessageId::from_u128(3),
            messages: Vec::new(),
            cut: true,
        }],
        failed: Some(4),
        cut: true,
    };
    let record = GroupRecord {
        team: team(1, "pair"),
        requester: Some(PaneId::from_u64(1)),
        members: [(lead, member)].into(),
        numbers: [("lead".to_owned(), 1)].into(),
        queue: vec![GroupQueued {
            at: 9,
            message: message(6),
        }],
        outside: [(PaneId::from_u64(1), vec![2])].into(),
        paused: Some(GroupPause::Stopped),
        wakes: 12,
        asked: true,
        answered: false,
    };
    let joined = GroupEntryContent::Joined {
        member: "lead".into(),
        role: "lead".into(),
    };
    let mut said = entry(2, GroupEntryContent::Message(message(5)));
    let opened = StoreWriter::open(&directory.store()).unwrap();
    let store = &opened.store;
    store.schedule_team(TeamId::from_u128(1), Some(team(1, "pair")));
    store.schedule_team(TeamId::from_u128(2), Some(team(2, "gone")));
    store.schedule_team(TeamId::from_u128(2), None);
    for pane in [kept, gone] {
        let entries = vec![entry(1, joined.clone()), said.clone()];
        store.keep_group(pane, Some(record.clone()), entries, None);
    }
    // An entry changed, the record as it was.
    if let GroupEntryContent::Message(message) = &mut said.content {
        message.undelivered.push("lead".into());
    }
    let (written, is_written) = std::sync::mpsc::channel();
    let tell = move |kept: bool| written.send(kept).unwrap();
    store.keep_group(kept, None, vec![said.clone()], Some(Box::new(tell)));
    assert!(is_written.recv().unwrap());
    store.forget_group(gone);
    store.shutdown().unwrap();
    drop(opened);

    let reopened = StoreWriter::open(&directory.store()).unwrap();
    assert_eq!(reopened.teams, vec![team(1, "pair")]);
    assert_eq!(reopened.groups.keys().collect::<Vec<_>>(), [&kept]);
    let group = &reopened.groups[&kept];
    assert_eq!(group.record.as_ref(), Some(&record));
    assert_eq!(group.entries, [entry(1, joined), said]);
    assert!(reopened.tasks.is_empty());
}

#[test]
fn a_chats_rows_come_back_and_go_with_it() {
    use crate::server::stored_chats::{MessageState, Replaces};
    use condr_core::ProcessIdentity;
    use condr_core::chat::{MessagePart, Origin, SenderKind, TurnId, Until};
    let directory = TestDirectory::new();
    let sender = Sender {
        kind: SenderKind::Agent,
        name: Some("dev-1".into()),
        origin: Origin::Cli,
    };
    let message = |state, position, text: Option<&str>| MessageRow {
        state,
        position,
        queued_at: 7,
        sender: sender.clone(),
        parts: text.map(|text| vec![MessagePart::Text(text.into())]),
        replaces: None,
    };
    let id = MessageId::from_u128;
    let row = ChatRow {
        process: Some(ProcessIdentity {
            pid: 40,
            started_at: 9,
        }),
        turn: Some(("t1".into(), Some(id(1)))),
        failure: Some("the quota is used up".into()),
    };
    let mut replacing = message(MessageState::Queued, -1, Some("first"));
    replacing.replaces = Some(Replaces {
        entry: EntryId::new("m2"),
        until: Some(Until {
            last: TurnId::new("t1"),
            next: Some(TurnId::new("t2")),
        }),
    });
    let chat = StoredChat {
        row: row.clone(),
        messages: vec![
            (id(3), replacing),
            (id(1), message(MessageState::Delivered, 0, None)),
            (id(2), message(MessageState::Sent, 1, Some("sent"))),
        ],
        answers: vec![(EntryId::new("r1"), sender.clone())],
    };
    let (written, told) = std::sync::mpsc::channel();
    {
        let store = StoreWriter::open(&directory.store()).unwrap().store;
        for pane in [1, 2] {
            let pane = PaneId::from_u64(pane);
            store.keep_chat(pane, chat.row.clone(), None);
            for (id, row) in chat.messages.clone() {
                store.keep_chat_message(pane, id, Some(row), None);
            }
            store.keep_chat_answer(pane, EntryId::new("r1"), Some(sender.clone()));
        }
        // A sender is answered once its message is on the disk.
        let written: Written = Box::new(move |done| written.send(done).unwrap());
        assert!(store.keep_chat_message(PaneId::from_u64(2), id(9), None, Some(written)));
        assert!(told.recv_timeout(Duration::from_secs(10)).unwrap());
        // The next Chat in a closed one's Pane finds nothing of it.
        store.forget_chat(PaneId::from_u64(2));
        store.keep_chat(PaneId::from_u64(2), ChatRow::default(), None);
    }
    let opened = StoreWriter::open(&directory.store()).unwrap();
    assert_eq!(opened.chats[&PaneId::from_u64(1)], chat);
    assert_eq!(opened.chats[&PaneId::from_u64(2)], StoredChat::default());
}
