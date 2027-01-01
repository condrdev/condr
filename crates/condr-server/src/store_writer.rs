//! What the Server keeps in its database (`store`), written off its lock: the Device's
//! Tasks (ADR 0068), the repository commands the person approved (ADR 0084), its Teams
//! (ADR 0082) and their group chats (ADR 0120), and what no agent CLI records of its Chats
//! (ADR 0115). They live
//! in the Server's state under its lock; this worker writes their changes, as the Snapshot
//! worker writes the Session (ADR 0005).

mod chats;
mod groups;

use crate::poison::{OrAbort, abort_server};
use crate::server::StoredGroup;
use crate::server::stored_chats::{ChatRow, MessageRow, StoredChat, Written};
use condr_core::chat::{EntryId, MessageId, Sender};
use condr_core::group::{GroupEntry, GroupRecord};
use condr_core::protocol::{decode_team_record, encode_team_record};
use condr_core::{LastPlace, PaneId, Task, TaskId, Team, TeamId, WorkspaceId};
use rusqlite::{Connection, params};
use std::collections::{BTreeMap, HashSet};
use std::io;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const DEBOUNCE: Duration = Duration::from_millis(100);
const RETRY_DELAY: Duration = Duration::from_secs(1);
const SHUTDOWN_RETRY_DELAY: Duration = Duration::from_millis(50);
const SHUTDOWN_WRITE_ATTEMPTS: usize = 4;

/// The row a change is to.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum Key {
    Task(TaskId),
    Team(TeamId),
    /// An approval, by its key (ADR 0084); kept once written, never changed.
    Approval(String),
    /// All a Chat's rows, gone before any of the next Chat in its Pane is written.
    ChatGone(PaneId),
    Chat(PaneId),
    ChatMessage(PaneId, MessageId),
    ChatAnswer(PaneId, EntryId),
    /// As [`Self::ChatGone`].
    GroupGone(PaneId),
    Group(PaneId),
    GroupEntry(PaneId, u64),
}

/// A row's whole content.
#[derive(Clone, Debug)]
enum Row {
    Task(Task),
    Team(Team),
    Approval,
    Chat(ChatRow),
    ChatMessage(MessageRow),
    ChatAnswer(Sender),
    Group(GroupRecord),
    GroupEntry(GroupEntry),
}

/// A change to one row: the whole row, or `None` once it is deleted.
type Writes = BTreeMap<Key, Option<Row>>;

pub(crate) struct StoreWriter {
    shared: Arc<Shared>,
    worker: Mutex<Option<JoinHandle<io::Result<()>>>>,
}

struct Shared {
    state: Mutex<Pending>,
    wake: Condvar,
}

#[derive(Default)]
struct Pending {
    writes: Writes,
    /// Who is told once these are written.
    waiting: Vec<Written>,
    deadline: Option<Instant>,
    stopping: bool,
}

/// What a store opened with.
pub(crate) struct Opened {
    pub(crate) store: StoreWriter,
    /// Every Task, archived ones included, with its description.
    pub(crate) tasks: Vec<Task>,
    /// The approval keys recorded so far.
    pub(crate) approvals: HashSet<String>,
    pub(crate) teams: Vec<Team>,
    pub(crate) groups: BTreeMap<PaneId, StoredGroup>,
    pub(crate) chats: BTreeMap<PaneId, StoredChat>,
}

/// What the database holds, as `store::open` reads it.
struct Read {
    tasks: Vec<Task>,
    approvals: HashSet<String>,
    teams: Vec<Team>,
    groups: BTreeMap<PaneId, StoredGroup>,
    chats: BTreeMap<PaneId, StoredChat>,
}

impl StoreWriter {
    /// Opens the Server's database at `path` and reads what it keeps; what a database it
    /// cannot read, or one another Server holds, does is `store::open`'s.
    pub(crate) fn open(path: &Path) -> io::Result<Opened> {
        let (connection, read) = crate::store::open(path, read)?;
        let shared = Arc::new(Shared {
            state: Mutex::new(Pending::default()),
            wake: Condvar::new(),
        });
        let worker_shared = Arc::clone(&shared);
        let worker = thread::Builder::new()
            .name("condr-store".into())
            .spawn(move || {
                // A worker that died would leave every later change unsaved without a
                // word, so its panic ends the Server instead (ADR 0053).
                panic::catch_unwind(AssertUnwindSafe(|| run_worker(connection, &worker_shared)))
                    .unwrap_or_else(|_| abort_server("the store worker stopped"))
            })?;
        Ok(Opened {
            store: Self {
                shared,
                worker: Mutex::new(Some(worker)),
            },
            tasks: read.tasks,
            approvals: read.approvals,
            teams: read.teams,
            groups: read.groups,
            chats: read.chats,
        })
    }

    /// Writes `task` soon, or deletes `id` when it is `None`; a later change to the same
    /// Task replaces this one.
    pub(crate) fn schedule_task(&self, id: TaskId, task: Option<Task>) {
        self.schedule(Key::Task(id), task.map(Row::Task));
    }

    /// Records an approval soon.
    pub(crate) fn approve(&self, key: String) {
        self.schedule(Key::Approval(key), Some(Row::Approval));
    }

    pub(crate) fn schedule_team(&self, id: TeamId, team: Option<Team>) {
        self.schedule(Key::Team(id), team.map(Row::Team));
    }

    // A Chat's rows are written at once: a message is answered once its own is there.
    // `written` is not called when this says that the store is closing.

    pub(crate) fn keep_chat(&self, pane: PaneId, row: ChatRow, written: Option<Written>) -> bool {
        self.schedule_now(Key::Chat(pane), Some(Row::Chat(row)), written)
    }

    pub(crate) fn keep_chat_message(
        &self,
        pane: PaneId,
        id: MessageId,
        row: Option<MessageRow>,
        written: Option<Written>,
    ) -> bool {
        self.schedule_now(
            Key::ChatMessage(pane, id),
            row.map(Row::ChatMessage),
            written,
        )
    }

    pub(crate) fn keep_chat_answer(&self, pane: PaneId, id: EntryId, sender: Option<Sender>) {
        self.schedule_now(Key::ChatAnswer(pane, id), sender.map(Row::ChatAnswer), None);
    }

    /// The Chat closed: all its rows go.
    pub(crate) fn forget_chat(&self, pane: PaneId) {
        let mut state = self.shared.state.lock().or_abort();
        state.writes.retain(|key, _| match key {
            Key::Chat(of) | Key::ChatMessage(of, _) | Key::ChatAnswer(of, _) => *of != pane,
            _ => true,
        });
        drop(state);
        self.schedule_now(Key::ChatGone(pane), None, None);
    }

    /// A group chat's record where that changed, and its new and changed entries. `written` is
    /// told once they are there, or that they will not be.
    pub(crate) fn keep_group(
        &self,
        pane: PaneId,
        record: Option<GroupRecord>,
        entries: Vec<GroupEntry>,
        written: Option<Written>,
    ) {
        let mut state = self.shared.state.lock().or_abort();
        if state.stopping {
            drop(state);
            if let Some(written) = written {
                written(false);
            }
            return;
        }
        if let Some(record) = record {
            let row = Row::Group(record);
            state.writes.insert(Key::Group(pane), Some(row));
        }
        for entry in entries {
            let key = Key::GroupEntry(pane, entry.id);
            state.writes.insert(key, Some(Row::GroupEntry(entry)));
        }
        state.waiting.extend(written);
        if !state.writes.is_empty() || !state.waiting.is_empty() {
            state.deadline = Some(Instant::now());
            self.shared.wake.notify_one();
        }
    }

    /// The group chat closed: all its rows go.
    pub(crate) fn forget_group(&self, pane: PaneId) {
        let mut state = self.shared.state.lock().or_abort();
        state.writes.retain(|key, _| match key {
            Key::Group(of) | Key::GroupEntry(of, _) => *of != pane,
            _ => true,
        });
        drop(state);
        self.schedule_now(Key::GroupGone(pane), None, None);
    }

    fn schedule_now(&self, key: Key, row: Option<Row>, written: Option<Written>) -> bool {
        let mut state = self.shared.state.lock().or_abort();
        if state.stopping {
            return false;
        }
        state.writes.insert(key, row);
        state.waiting.extend(written);
        state.deadline = Some(Instant::now());
        self.shared.wake.notify_one();
        true
    }

    fn schedule(&self, key: Key, row: Option<Row>) {
        let mut state = self.shared.state.lock().or_abort();
        if state.stopping {
            return;
        }
        state.writes.insert(key, row);
        state
            .deadline
            .get_or_insert_with(|| Instant::now() + DEBOUNCE);
        self.shared.wake.notify_one();
    }

    /// Writes what is pending and stops the worker.
    pub(crate) fn shutdown(&self) -> io::Result<()> {
        let Some(worker) = self.worker.lock().or_abort().take() else {
            return Ok(());
        };
        {
            let mut state = self.shared.state.lock().or_abort();
            state.stopping = true;
            self.shared.wake.notify_one();
        }
        worker
            .join()
            .map_err(|_| io::Error::other("the store worker panicked"))?
    }
}

impl Drop for StoreWriter {
    fn drop(&mut self) {
        if let Err(error) = self.shutdown() {
            tracing::error!("failed to write the last changes to the Server database: {error}");
        }
    }
}

fn read(connection: &Connection) -> rusqlite::Result<Read> {
    Ok(Read {
        tasks: read_tasks(connection)?,
        approvals: read_approvals(connection)?,
        teams: read_blobs(connection, "SELECT team FROM teams", decode_team_record)?,
        groups: groups::read(connection)?,
        chats: chats::read(connection)?,
    })
}

/// Rows of one protobuf record each. One this build cannot read is left out, and stays in
/// the file until a change to it replaces it.
fn read_blobs<T>(
    connection: &Connection,
    sql: &str,
    decode: impl Fn(&[u8]) -> Result<T, String>,
) -> rusqlite::Result<Vec<T>> {
    let mut statement = connection.prepare(sql)?;
    let rows = statement.query_map([], |row| row.get::<_, Vec<u8>>(0))?;
    let mut read = Vec::new();
    for row in rows {
        match decode(&row?) {
            Ok(value) => read.push(value),
            Err(error) => tracing::error!("skipped a record the Server cannot read: {error}"),
        }
    }
    Ok(read)
}

/// The approval keys in the database.
fn read_approvals(connection: &Connection) -> rusqlite::Result<HashSet<String>> {
    let mut statement = connection.prepare("SELECT key FROM approvals")?;
    let keys = statement.query_map([], |row| row.get(0))?;
    keys.collect()
}

/// Every Task in the database, archived ones included, with its description.
fn read_tasks(connection: &Connection) -> rusqlite::Result<Vec<Task>> {
    let mut statement = connection.prepare(
        "SELECT id, title, description, repository, position, archived, workspace, \
             last_path, last_branch, last_base_branch, last_managed, last_repository, \
             made_workspace FROM tasks",
    )?;
    let rows = statement.query_map([], |row| {
        let last_path: Option<String> = row.get(7)?;
        Ok(Task {
            id: row.get::<_, String>(0)?.parse().map_err(|error| {
                rusqlite::Error::FromSqlConversionFailure(
                    0,
                    rusqlite::types::Type::Text,
                    Box::new(error),
                )
            })?,
            title: row.get(1)?,
            description: Some(row.get(2)?),
            repository: row.get::<_, Option<String>>(3)?.map(PathBuf::from),
            order: row.get(4)?,
            archived: row.get(5)?,
            workspace: row
                .get::<_, Option<i64>>(6)?
                .map(|id| WorkspaceId::from_u64(id as u64)),
            made_workspace: row.get(12)?,
            starting: false,
            last: match last_path {
                Some(path) => Some(LastPlace {
                    path: PathBuf::from(path),
                    branch: row.get(8)?,
                    base_branch: row.get(9)?,
                    managed: row.get(10)?,
                    repository: row.get::<_, Option<String>>(11)?.map(PathBuf::from),
                }),
                None => None,
            },
        })
    })?;
    rows.collect()
}

fn run_worker(mut connection: Connection, shared: &Shared) -> io::Result<()> {
    let mut shutdown_attempts = 0;
    loop {
        let Some((writes, waiting)) = wait_for_writes(shared) else {
            return Ok(());
        };
        let result = write(&mut connection, &writes);
        for written in waiting {
            written(result.is_ok());
        }
        let Err(error) = result else {
            continue;
        };
        let mut state = shared.state.lock().or_abort();
        // Newer changes to the same rows win over the ones that failed.
        for (key, row) in writes {
            state.writes.entry(key).or_insert(row);
        }
        if state.stopping {
            shutdown_attempts += 1;
            if shutdown_attempts >= SHUTDOWN_WRITE_ATTEMPTS {
                return Err(io::Error::other(format!(
                    "cannot write the Server database: {error}"
                )));
            }
            drop(state);
            thread::sleep(SHUTDOWN_RETRY_DELAY);
            continue;
        }
        tracing::error!("cannot write the Server database; retrying: {error}");
        state.deadline = Some(Instant::now() + RETRY_DELAY);
    }
}

fn wait_for_writes(shared: &Shared) -> Option<(Writes, Vec<Written>)> {
    let mut state = shared.state.lock().or_abort();
    let take = |state: &mut Pending| {
        (
            std::mem::take(&mut state.writes),
            std::mem::take(&mut state.waiting),
        )
    };
    loop {
        if state.stopping {
            return (!state.writes.is_empty()).then(|| take(&mut state));
        }
        let Some(deadline) = state.deadline else {
            state = shared.wake.wait(state).or_abort();
            continue;
        };
        let now = Instant::now();
        if now >= deadline {
            state.deadline = None;
            return Some(take(&mut state));
        }
        state = shared.wake.wait_timeout(state, deadline - now).or_abort().0;
    }
}

fn write(connection: &mut Connection, writes: &Writes) -> rusqlite::Result<()> {
    let text = |path: &Option<PathBuf>| {
        path.as_ref()
            .map(|path| path.to_string_lossy().into_owned())
    };
    let transaction = connection.transaction()?;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as i64);
    for (key, row) in writes {
        let task = match (key, row) {
            (Key::Task(id), None) => {
                transaction.execute("DELETE FROM tasks WHERE id = ?1", [id.to_string()])?;
                continue;
            }
            (Key::Team(id), None) => {
                transaction.execute("DELETE FROM teams WHERE id = ?1", [id.to_string()])?;
                continue;
            }
            (Key::Team(id), Some(Row::Team(team))) => {
                transaction.execute(
                    "INSERT OR REPLACE INTO teams (id, team) VALUES (?1, ?2)",
                    params![id.to_string(), encode_team_record(team)],
                )?;
                continue;
            }
            (Key::Approval(key), _) => {
                transaction.execute(
                    "INSERT OR IGNORE INTO approvals (key, approved_at) VALUES (?1, ?2)",
                    params![key, now],
                )?;
                continue;
            }
            (Key::ChatGone(pane), _) => {
                chats::forget(&transaction, *pane)?;
                continue;
            }
            (Key::Chat(pane), Some(Row::Chat(row))) => {
                chats::write(&transaction, *pane, row)?;
                continue;
            }
            (Key::ChatMessage(pane, id), row) => {
                let row = match row {
                    Some(Row::ChatMessage(row)) => Some(row),
                    _ => None,
                };
                chats::write_message(&transaction, *pane, *id, row)?;
                continue;
            }
            (Key::ChatAnswer(pane, id), row) => {
                let sender = match row {
                    Some(Row::ChatAnswer(sender)) => Some(sender),
                    _ => None,
                };
                chats::write_answer(&transaction, *pane, id, sender)?;
                continue;
            }
            (Key::GroupGone(pane), _) => {
                groups::forget(&transaction, *pane)?;
                continue;
            }
            (Key::Group(pane), Some(Row::Group(record))) => {
                groups::write(&transaction, *pane, record)?;
                continue;
            }
            (Key::GroupEntry(pane, _), Some(Row::GroupEntry(entry))) => {
                groups::write_entry(&transaction, *pane, entry)?;
                continue;
            }
            (_, Some(Row::Task(task))) => task,
            _ => unreachable!("a row is scheduled under its own key"),
        };
        let id = task.id;
        let last = task.last.as_ref();
        transaction.execute(
            "INSERT OR REPLACE INTO tasks (id, title, description, repository, position, \
             archived, workspace, last_path, last_branch, last_base_branch, last_managed, \
             last_repository, made_workspace) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
            params![
                id.to_string(),
                task.title,
                task.description.as_deref().unwrap_or_default(),
                text(&task.repository),
                task.order,
                task.archived,
                task.workspace.map(|id| id.as_u64() as i64),
                last.map(|last| last.path.to_string_lossy().into_owned()),
                last.and_then(|last| last.branch.clone()),
                last.and_then(|last| last.base_branch.clone()),
                last.is_some_and(|last| last.managed),
                last.and_then(|last| text(&last.repository)),
                task.made_workspace,
            ],
        )?;
    }
    transaction.commit()
}

#[cfg(test)]
mod tests;
