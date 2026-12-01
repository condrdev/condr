//! What the Server keeps in its database (`store`), written off its lock: the Device's
//! Tasks (ADR 0068), the repository commands the person approved (ADR 0084), and its Teams
//! and their runs (ADR 0082). They live in the Server's state under its lock; this worker
//! writes their changes, as the Snapshot worker writes the Session (ADR 0005).

use crate::poison::{OrAbort, abort_server};
use condr_core::protocol::{
    decode_team_record, decode_team_run_record, encode_team_record, encode_team_run_record,
};
use condr_core::{LastPlace, Task, TaskId, Team, TeamId, TeamRunId, TeamRunRecord, WorkspaceId};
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
    TeamRun(TeamRunId),
    /// An approval, by its key (ADR 0084); kept once written, never changed.
    Approval(String),
}

/// A row's whole content.
#[derive(Clone, Debug)]
enum Row {
    Task(Task),
    Team(Team),
    TeamRun(TeamRunRecord),
    Approval,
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
    pub(crate) runs: Vec<TeamRunRecord>,
}

/// What the database holds, as `store::open` reads it.
struct Read {
    tasks: Vec<Task>,
    approvals: HashSet<String>,
    teams: Vec<Team>,
    runs: Vec<TeamRunRecord>,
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
            runs: read.runs,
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

    pub(crate) fn schedule_team_run(&self, id: TeamRunId, run: Option<TeamRunRecord>) {
        self.schedule(Key::TeamRun(id), run.map(Row::TeamRun));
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
        runs: read_blobs(
            connection,
            "SELECT run FROM team_runs",
            decode_team_run_record,
        )?,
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
        let Some(writes) = wait_for_writes(shared) else {
            return Ok(());
        };
        let Err(error) = write(&mut connection, &writes) else {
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

fn wait_for_writes(shared: &Shared) -> Option<Writes> {
    let mut state = shared.state.lock().or_abort();
    loop {
        if state.stopping {
            return (!state.writes.is_empty()).then(|| std::mem::take(&mut state.writes));
        }
        let Some(deadline) = state.deadline else {
            state = shared.wake.wait(state).or_abort();
            continue;
        };
        let now = Instant::now();
        if now >= deadline {
            state.deadline = None;
            return Some(std::mem::take(&mut state.writes));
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
            (Key::TeamRun(id), None) => {
                transaction.execute("DELETE FROM team_runs WHERE id = ?1", [id.to_string()])?;
                continue;
            }
            (Key::Team(id), Some(Row::Team(team))) => {
                transaction.execute(
                    "INSERT OR REPLACE INTO teams (id, team) VALUES (?1, ?2)",
                    params![id.to_string(), encode_team_record(team)],
                )?;
                continue;
            }
            (Key::TeamRun(id), Some(Row::TeamRun(run))) => {
                let Ok(bytes) = encode_team_run_record(run) else {
                    tracing::error!("cannot encode Team run {id}; it is not written");
                    continue;
                };
                transaction.execute(
                    "INSERT OR REPLACE INTO team_runs (id, run) VALUES (?1, ?2)",
                    params![id.to_string(), bytes],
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
