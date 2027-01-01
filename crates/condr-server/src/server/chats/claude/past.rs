//! The conversations Claude Code has recorded, told from the first and last part of each
//! file (ADR 0115).

use super::content::{self, Said};
use crate::server::chats::adapter::{self, OPENING_BYTES};
use crate::server::chats::entries::{text, time};
use condr_core::chat::{plain_text, summary_line};
use condr_core::group::said_in;
use condr_core::protocol::PastConversation;
use condr_core::{AgentKind, real_path};
use serde_json::Value;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

/// How much of either end is read.
const PART: u64 = 64 * 1024;

/// What each file told, for as long as it keeps its time and size.
#[derive(Default)]
pub(super) struct Past(Mutex<HashMap<PathBuf, Told>>);

#[derive(Clone)]
struct Told {
    changed: SystemTime,
    size: u64,
    /// `None` for a subagent's, or one nothing was said in.
    conversation: Option<adapter::Past>,
}

impl Past {
    /// Those that began in `folder` or below it, latest first; `None` is all of them.
    pub(super) fn list(
        &self,
        projects: &Path,
        folder: Option<&Path>,
    ) -> io::Result<Vec<adapter::Past>> {
        let mut told = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let mut now = HashMap::new();
        let projects = match fs::read_dir(projects) {
            Ok(projects) => projects,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(error),
        };
        for project in projects.flatten() {
            // Not a folder, or one that is not ours to read.
            let Ok(files) = fs::read_dir(project.path()) else {
                continue;
            };
            for file in files.flatten() {
                let path = file.path();
                let Some(session) = session(&path) else {
                    continue;
                };
                let Ok(metadata) = fs::metadata(&path) else {
                    continue;
                };
                let changed = metadata.modified().unwrap_or(UNIX_EPOCH);
                let size = metadata.len();
                let known = told
                    .remove(&path)
                    .filter(|told| told.changed == changed && told.size == size);
                let known = known.unwrap_or_else(|| Told {
                    changed,
                    size,
                    conversation: read(&path, session, changed, size).unwrap_or_default(),
                });
                now.insert(path, known);
            }
        }
        *told = now;
        let real = folder.and_then(|folder| real_path(folder).ok());
        let within = |(conversation, _): &&adapter::Past| {
            folder.is_none_or(|folder| {
                conversation.folder.starts_with(folder)
                    || real
                        .as_ref()
                        .is_some_and(|real| conversation.folder.starts_with(real))
            })
        };
        let all = told.values().filter_map(|told| told.conversation.as_ref());
        let mut list: Vec<_> = all.filter(within).cloned().collect();
        list.sort_by(|a, b| {
            let key = |(it, _): &adapter::Past| (it.updated_at, it.session_id.clone());
            key(b).cmp(&key(a))
        });
        Ok(list)
    }
}

/// The conversation a file is of, by its name; a subagent's is `agent-<id>`.
fn session(path: &Path) -> Option<String> {
    let name = path.file_name()?.to_str()?.strip_suffix(".jsonl")?;
    uuid::Uuid::parse_str(name).ok()?;
    Some(name.to_owned())
}

fn read(
    path: &Path,
    session_id: String,
    changed: SystemTime,
    size: u64,
) -> io::Result<Option<adapter::Past>> {
    let mut file = File::open(path)?;
    let head = part(&mut file, 0)?;
    let tail = if size > PART {
        part(&mut file, size.saturating_sub(PART))?
    } else {
        Vec::new()
    };
    // The whole lines: the last of one part, and the first of the other, may be cut.
    let head: Vec<Value> = rows(&head).collect();
    let tail: Vec<Value> = rows(&tail).collect();
    if head.iter().any(|row| row["isSidechain"] == true) {
        return Ok(None);
    }
    let both = || head.iter().chain(&tail);
    let last = |key: &str| {
        let found = both().rev().map(|row| text(row, key));
        found.into_iter().find(|text| !text.is_empty())
    };
    let command = |said: &String| said.starts_with('/');
    let first = head.iter().filter_map(prompt).find(|said| !command(said));
    let answered = both().any(|row| row["type"] == "assistant");
    // One whose prompt is too large for its part is longer than that.
    if first.is_none() && !answered && size <= PART {
        return Ok(None);
    }
    let mut first = first
        .or_else(|| head.iter().find_map(prompt))
        .unwrap_or_default();
    let title = last("customTitle")
        .or(last("aiTitle"))
        .map_or_else(|| summary_line(&first), summary_line);
    first.truncate(first.floor_char_boundary(OPENING_BYTES));
    let Some(folder) = both()
        .map(|row| text(row, "cwd"))
        .find(|cwd| !cwd.is_empty())
    else {
        return Ok(None);
    };
    let updated = both().rev().find_map(|row| time(row, "timestamp"));
    let changed = changed.duration_since(UNIX_EPOCH).unwrap_or_default();
    let past = PastConversation {
        agent: AgentKind::Claude,
        session_id,
        title,
        folder: PathBuf::from(folder),
        folder_missing: false,
        // `HEAD` is none.
        branch: last("gitBranch")
            .filter(|branch| *branch != "HEAD")
            .map(str::to_owned),
        updated_at: updated.unwrap_or(changed.as_millis().try_into().unwrap_or(u64::MAX)),
        pane: None,
    };
    Ok(Some((past, first)))
}

fn part(file: &mut File, from: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.seek(SeekFrom::Start(from))?;
    file.take(PART).read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn rows(part: &[u8]) -> impl Iterator<Item = Value> {
    part.split(|byte| *byte == b'\n')
        .filter_map(|line| serde_json::from_slice(line).ok())
}

/// What a message says.
fn prompt(row: &Value) -> Option<String> {
    let whole = row["type"] == "user" && row["isMeta"] != true && row["isCompactSummary"] != true;
    if !whole {
        return None;
    }
    let Said::Message(message) = content::said("", &row["message"]["content"]) else {
        return None;
    };
    let said = said_in(&plain_text(&message.parts)).trim().to_owned();
    (!said.is_empty()).then_some(said)
}
