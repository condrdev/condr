//! What Claude Code keeps in the home folder: where that is, the folders it was told to
//! trust, and which process has a conversation open (ADR 0115).

use super::content::text;
use crate::persistence::resolve_write_target;
use atomicwrites::{AllowOverwrite, AtomicFile};
use condr_core::{ProcessIdentity, discover_repository, real_path};
use serde_json::{Map, Value, json};
use std::fs::{self, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// How long a lock may stand untouched before it was left behind: the `proper-lockfile`
/// Claude Code uses touches its own every five seconds, and gives up on others' after ten.
const LOCK_IS_STALE: Duration = Duration::from_secs(10);
const LOCK_TRIES: u32 = 40;
const LOCK_WAIT: Duration = Duration::from_millis(50);

#[derive(Clone)]
pub(super) struct Home {
    /// `~/.claude`.
    pub folder: PathBuf,
    /// `~/.claude.json`.
    pub global: PathBuf,
}

impl Home {
    pub(super) fn from_environment() -> io::Result<Self> {
        if let Some(folder) = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|it| !it.is_empty()) {
            let folder = PathBuf::from(folder);
            return Ok(Self {
                global: folder.join(".claude.json"),
                folder,
            });
        }
        let home = std::env::home_dir()
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no home folder"))?;
        Ok(Self {
            folder: home.join(".claude"),
            global: home.join(".claude.json"),
        })
    }

    fn global(&self) -> io::Result<Map<String, Value>> {
        let text = match fs::read(&self.global) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Map::new()),
            Err(error) => return Err(error),
        };
        serde_json::from_slice(&text).map_err(|error| {
            let message = format!("{}: {error}", self.global.display());
            io::Error::new(io::ErrorKind::InvalidData, message)
        })
    }

    pub(super) fn trusted(&self, directory: &Path) -> io::Result<bool> {
        let project = Project::of(directory)?;
        let global = self.global()?;
        let trusted = |folder: &Path| {
            let project = global.get("projects").map(|all| &all[key(folder)]);
            project.is_some_and(|project| project["hasTrustDialogAccepted"] == true)
        };
        Ok(match &project {
            Project::Repository(root) => trusted(root),
            // Trust in a folder covers those below it.
            Project::Folder(folder) => folder.ancestors().any(trusted),
        })
    }

    pub(super) fn trust(&self, directory: &Path) -> io::Result<()> {
        let (Project::Repository(folder) | Project::Folder(folder)) = Project::of(directory)?;
        if let Some(parent) = self.global.parent() {
            fs::create_dir_all(parent)?;
        }
        let _lock = Lock::take(&self.global)?;
        // Read under the lock, so what Claude Code wrote a moment ago stays.
        let mut global = self.global()?;
        let invalid = || {
            let message = format!("{}: not as expected", self.global.display());
            io::Error::new(io::ErrorKind::InvalidData, message)
        };
        let projects = global.entry("projects").or_insert_with(|| json!({}));
        let projects = projects.as_object_mut().ok_or_else(invalid)?;
        let project = projects.entry(key(&folder)).or_insert_with(|| json!({}));
        let project = project.as_object_mut().ok_or_else(invalid)?;
        project.insert("hasTrustDialogAccepted".to_owned(), true.into());
        let text = serde_json::to_vec_pretty(&global)?;
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        {
            // It may hold keys, and Claude Code keeps it so.
            use std::os::unix::fs::OpenOptionsExt as _;
            options.mode(0o600);
        }
        AtomicFile::new(resolve_write_target(&self.global), AllowOverwrite)
            .write_with_options(|file| file.write_all(&text), options)
            .map_err(io::Error::from)
    }

    /// The process that has the conversation open.
    pub(super) fn holder(&self, session_id: &str) -> Option<u32> {
        let files = fs::read_dir(self.folder.join("sessions")).ok()?;
        files.flatten().find_map(|file| {
            let said: Value = serde_json::from_slice(&fs::read(file.path()).ok()?).ok()?;
            if text(&said, "sessionId") != session_id {
                return None;
            }
            let pid = u32::try_from(said["pid"].as_u64()?).ok()?;
            let started = ProcessIdentity::of(pid)?.started_at;
            // A crash leaves its file, and another process may have its number by now: one
            // that began after the file did. The system's clock counts in whole seconds.
            let said_at = said["startedAt"].as_u64()?;
            (started.saturating_mul(1000) <= said_at.saturating_add(2000)).then_some(pid)
        })
    }
}

/// What the CLI keeps its trust by.
enum Project {
    /// The main checkout, for its worktrees too.
    Repository(PathBuf),
    Folder(PathBuf),
}

impl Project {
    fn of(directory: &Path) -> io::Result<Self> {
        let folder = real_path(directory).map_err(io::Error::other)?;
        let Some(repository) = discover_repository(&folder).map_err(io::Error::other)? else {
            return Ok(Self::Folder(folder));
        };
        // `<common>/worktrees/<name>`, where `<common>` is the main checkout's `.git` or a
        // bare repository.
        let common = repository.git_directory().ancestors().nth(2);
        let root = match common.filter(|_| repository.is_linked_worktree()) {
            Some(common) if common.ends_with(".git") => common.parent().unwrap_or(common),
            Some(common) => common,
            None => repository.root(),
        };
        Ok(Self::Repository(root.to_owned()))
    }
}

/// A folder as the CLI writes it for a key, with `/` on Windows too.
fn key(folder: &Path) -> String {
    let folder = folder.to_string_lossy();
    if cfg!(windows) {
        folder.replace('\\', "/")
    } else {
        folder.into_owned()
    }
}

/// The folder `<file>.lock`, which exists while someone writes the file.
struct Lock(PathBuf);

impl Lock {
    fn take(file: &Path) -> io::Result<Self> {
        let mut path = file.as_os_str().to_owned();
        path.push(".lock");
        let path = PathBuf::from(path);
        for _ in 0..LOCK_TRIES {
            match fs::create_dir(&path) {
                Ok(()) => return Ok(Self(path)),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
            let touched = fs::metadata(&path).and_then(|lock| lock.modified());
            let age = touched.ok().and_then(|touched| touched.elapsed().ok());
            if age.is_some_and(|age| age > LOCK_IS_STALE) {
                let _ = fs::remove_dir(&path);
            } else {
                std::thread::sleep(LOCK_WAIT);
            }
        }
        let message = format!("{} is being written by another process", file.display());
        Err(io::Error::new(io::ErrorKind::WouldBlock, message))
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = fs::remove_dir(&self.0);
    }
}
