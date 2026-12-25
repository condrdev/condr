//! What an Agent on ACP tells of its conversations without one being open (ADR 0115): a
//! process of its own answers, and ends.

use super::transcript::Transcript;
use super::{hello, said};
use crate::server::chats::adapter::{Output, Past};
use crate::server::chats::entries::{text, time};
use crate::server::chats::one_off::{OneOff, Runs, below};
use base64::Engine as _;
use condr_core::chat::{EntryId, summary_line};
use condr_core::protocol::PastConversation;
use condr_core::{AcpChild, AcpSpec};
use serde_json::{Value, json};
use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};

pub(super) fn conversations(
    spec: &AcpSpec,
    runs: &Runs,
    folder: Option<&Path>,
) -> Result<Vec<Past>, String> {
    let mut process = Process::start(spec, runs)?;
    if !process.capabilities["sessionCapabilities"]["list"].is_object() {
        return Ok(Vec::new());
    }
    // An Agent takes one folder and nothing below it, so all are read and picked here.
    let wanted = below(folder);
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    let mut params = json!({});
    loop {
        let page = process.call("session/list", params, |_| {})?;
        let before = seen.len();
        for listed in page["sessions"].as_array().into_iter().flatten() {
            let id = text(listed, "sessionId");
            if !seen.insert(id.to_owned()) {
                continue;
            }
            let folder = PathBuf::from(text(listed, "cwd"));
            let title = text(listed, "title");
            let empty = spec.untitled.is_some_and(|empty| title.starts_with(empty));
            let child = match spec.child {
                Some(AcpChild::Noted(child)) => listed.pointer(child).is_some(),
                _ => false,
            };
            if empty || child || !wanted(&folder) {
                continue;
            }
            let past = PastConversation {
                agent: spec.agent,
                session_id: id.to_owned(),
                title: if title.trim().is_empty() {
                    spec.agent.label().to_owned()
                } else {
                    summary_line(title)
                },
                folder,
                folder_missing: false,
                branch: None,
                updated_at: time(listed, "updatedAt").unwrap_or(0),
                pane: None,
            };
            // The list has no first message.
            found.push((past, String::new()));
        }
        // Some give a cursor with the last page too, for the same one again.
        match page["nextCursor"].as_str() {
            Some(cursor) if seen.len() > before => params = json!({ "cursor": cursor }),
            _ => break,
        }
    }
    found.sort_by_key(|(past, _)| std::cmp::Reverse(past.updated_at));
    Ok(found)
}

pub(super) fn image(
    spec: &AcpSpec,
    runs: &Runs,
    directory: &Path,
    session: &str,
    entry: &EntryId,
    index: usize,
) -> io::Result<Option<(String, Vec<u8>)>> {
    let mut process = Process::start(spec, runs).map_err(io::Error::other)?;
    let mut transcript = Transcript::new(*spec, directory);
    transcript.session = Some(session.to_owned());
    transcript.load();
    transcript.wanted = Some(format!("{entry}:{index}"));
    let params = json!({
        "sessionId": session,
        "cwd": directory.to_string_lossy(),
        "mcpServers": [],
    });
    let mut out = Output::default();
    let told = process.call("session/load", params, |params| {
        transcript.update(params, &mut out);
        out.events.clear();
    });
    told.map_err(io::Error::other)?;
    transcript.loaded(&mut out);
    let Some(content) = transcript.found else {
        return Ok(None);
    };
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(text(&content, "data"))
        .map_err(io::Error::other)?;
    Ok(Some((text(&content, "mimeType").to_owned(), bytes)))
}

struct Process {
    one_off: OneOff,
    last_id: u64,
    /// What the Agent can do, as it said.
    capabilities: Value,
}

impl Process {
    fn start(spec: &AcpSpec, runs: &Runs) -> Result<Self, String> {
        let mut process = Self {
            one_off: OneOff::start(spec.agent, runs)?,
            last_id: 0,
            capabilities: Value::Null,
        };
        let mut answer = process.call("initialize", hello(spec), |_| {})?;
        process.capabilities = answer["agentCapabilities"].take();
        Ok(process)
    }

    /// Asks, and gives `each` update that comes before the answer.
    fn call(
        &mut self,
        method: &str,
        params: Value,
        mut each: impl FnMut(&Value),
    ) -> Result<Value, String> {
        self.last_id += 1;
        let id = self.last_id;
        self.one_off
            .write(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))?;
        let mut line = self.one_off.answer(id, method, |line| {
            let update = line["method"] == "session/update";
            if update {
                each(&line["params"]);
            }
            update
        })?;
        match line.get("error") {
            Some(error) => Err(said(error)),
            None => Ok(line["result"].take()),
        }
    }
}
