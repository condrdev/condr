//! What Codex tells of its conversations without one being open (ADR 0115): a process of its
//! own answers, and ends.

use super::history;
use super::items::{self, Source};
use super::transcript::started_threads;
use super::wire::{self, HistoryItem, Item, Page, Thread, Turn};
use super::{Codex, HELD, NOT_READ};
use crate::server::chats::adapter::{OPENING_BYTES, Past, parse_line};
use base64::Engine as _;
use condr_core::chat::{EntryId, cut_text, summary_line};
use condr_core::protocol::PastConversation;
use condr_core::{AgentKind, ProcessTree, agent_discovery, real_path};
use serde_json::{Value, json};
use std::io::{self, BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// How long one answer may take.
const ANSWER: Duration = Duration::from_secs(30);
/// How long the process has to end by itself once nobody asks.
const ENDING: Duration = Duration::from_secs(2);

pub(super) fn conversations(codex: &Codex, folder: Option<&Path>) -> Result<Vec<Past>, String> {
    // Codex compares folders as they are written and takes no part of one, so all of them are
    // read and those below picked here.
    let within: Option<Vec<PathBuf>> = folder.map(|folder| {
        let real = real_path(folder).unwrap_or_else(|_| folder.to_path_buf());
        vec![folder.to_path_buf(), real]
    });
    let mut found = Vec::new();
    let mut process = Process::start(codex)?;
    // Without the empty list Codex leaves out what other providers than today's answered.
    let params = json!({
        "sortKey": "updated_at", "sortDirection": "desc", "archived": false, "modelProviders": [],
    });
    process.pages("thread/list", params, |thread| {
        let thread: Thread = wire::read(thread);
        let folder = PathBuf::from(&thread.cwd);
        let wanted = within
            .as_ref()
            .is_none_or(|within| within.iter().any(|within| folder.starts_with(within)));
        let title = thread.name.filter(|name| !name.trim().is_empty());
        let title = title.unwrap_or_else(|| summary_line(&thread.preview));
        if wanted && !thread.ephemeral && thread.parent_thread_id.is_none() && !title.is_empty() {
            let opening = cut_text(&thread.preview, OPENING_BYTES).to_owned();
            let past = PastConversation {
                agent: AgentKind::Codex,
                session_id: thread.id,
                title,
                folder,
                folder_missing: false,
                branch: thread.git_info.and_then(|git| git.branch),
                updated_at: thread.updated_at * 1000,
                pane: None,
            };
            found.push((past, opening));
        }
        true
    })?;
    Ok(found)
}

pub(super) fn image(
    codex: &Codex,
    thread: &str,
    entry: &EntryId,
    index: usize,
) -> io::Result<Option<(String, Vec<u8>)>> {
    let mut process = Process::start(codex).map_err(io::Error::other)?;
    let mut found = None;
    // Then the subagents', whose Entries are in the same Chat.
    let mut threads = vec![thread.to_owned()];
    let mut next = 0;
    while found.is_none() && next < threads.len() {
        let thread = threads[next].clone();
        next += 1;
        let mut look = |item: Value| {
            let item = Item::read(item);
            for started in started_threads(&item.kind) {
                if !threads.contains(&started) {
                    threads.push(started);
                }
            }
            if items::message_id(&item).0 != *entry {
                return true;
            }
            found = items::images(&item).into_iter().nth(index);
            false
        };
        let read = process.pages("thread/items/list", history::by_item(&thread), |item| {
            look(wire::read::<HistoryItem>(item).item)
        });
        // An older conversation has only Turns with their items.
        if read.is_err() {
            process
                .pages("thread/turns/list", history::by_turn(&thread), |turn| {
                    let turn: Turn = wire::read(turn);
                    turn.items.into_iter().all(&mut look)
                })
                .map_err(io::Error::other)?;
        }
    }
    let Some((image, source)) = found else {
        return Ok(None);
    };
    let bytes = match source {
        Source::Base64(data) => base64::engine::general_purpose::STANDARD
            .decode(data)
            .map_err(io::Error::other)?,
        Source::File(path) => match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        },
    };
    Ok(Some((image.mime, bytes)))
}

/// Whether the background server Codex's terminals share has the conversation, as it does for
/// some 60 seconds after one of them has gone. What else goes wrong is the next start's to say.
pub(super) fn is_held(codex: &Codex, thread: &str) -> bool {
    if !condr_core::shared_server_runs() {
        return false;
    }
    let params = json!({ "threadId": thread, "excludeTurns": true });
    let Ok(mut process) = Process::start(codex) else {
        return false;
    };
    let resumed = process.call("thread/resume", params);
    // With what it started for the thread, its MCP servers for one.
    let _ = process.tree.end(ENDING);
    resumed.is_err_and(|error| error.contains(HELD))
}

struct Process {
    tree: ProcessTree,
    lines: mpsc::Receiver<Value>,
    last_id: u64,
}

impl Process {
    fn start(codex: &Codex) -> Result<Self, String> {
        let executable = match &codex.executable {
            Some(executable) => executable.clone(),
            None => {
                agent_discovery::discover()
                    .into_iter()
                    .find(|found| found.kind == AgentKind::Codex)
                    .ok_or("codex is not installed")?
                    .executable
            }
        };
        let mut command = Command::new(executable);
        command
            .arg("app-server")
            .envs(codex.environment.iter().map(|(name, value)| (name, value)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        // The Server runs without a console; a console child would pop up a window.
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut tree = ProcessTree::spawn(&mut command)
            .map_err(|error| format!("cannot start codex: {error}"))?;
        let stdout = tree.child().stdout.take().ok_or("codex has no output")?;
        let (sender, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                let Ok(line) = parse_line(line.as_bytes()) else {
                    continue;
                };
                if sender.send(line).is_err() {
                    return;
                }
            }
        });
        let mut process = Self {
            tree,
            lines,
            last_id: 0,
        };
        process.call(
            "initialize",
            json!({
                "clientInfo": {
                    "name": "condr",
                    "title": "Condr",
                    "version": env!("CARGO_PKG_VERSION"),
                },
                "capabilities": {
                    "experimentalApi": true,
                    "optOutNotificationMethods": NOT_READ,
                },
            }),
        )?;
        process.write(&json!({ "method": "initialized" }))?;
        Ok(process)
    }

    fn write(&mut self, line: &Value) -> Result<(), String> {
        let stdin = self
            .tree
            .child()
            .stdin
            .as_mut()
            .ok_or("codex takes no input")?;
        writeln!(stdin, "{line}").map_err(|error| format!("cannot write to codex: {error}"))
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.last_id += 1;
        self.write(&json!({ "id": self.last_id, "method": method, "params": params }))?;
        let deadline = Instant::now() + ANSWER;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let mut line = self.lines.recv_timeout(left).map_err(|error| match error {
                mpsc::RecvTimeoutError::Timeout => format!("codex did not answer {method}"),
                mpsc::RecvTimeoutError::Disconnected => "codex ended".to_owned(),
            })?;
            if line["id"] != self.last_id || line.get("method").is_some() {
                continue;
            }
            return match line.get("error") {
                Some(error) => Err(error["message"].as_str().unwrap_or(method).to_owned()),
                None => Ok(line["result"].take()),
            };
        }
    }

    /// Every entry of a list, until `each` has had enough.
    fn pages(
        &mut self,
        method: &str,
        mut params: Value,
        mut each: impl FnMut(Value) -> bool,
    ) -> Result<(), String> {
        params["limit"] = json!(history::PAGE);
        loop {
            let page: Page = wire::read(self.call(method, params.clone())?);
            let more = !page.data.is_empty();
            if !page.data.into_iter().all(&mut each) {
                return Ok(());
            }
            match page.next_cursor.filter(|_| more) {
                Some(cursor) => params["cursor"] = json!(cursor),
                None => return Ok(()),
            }
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // It ends once its input does.
        drop(self.tree.child().stdin.take());
        let _ = self.tree.wait_for(ENDING);
    }
}
