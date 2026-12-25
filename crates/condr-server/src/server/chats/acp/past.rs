//! What an Agent on ACP tells of its conversations without one being open (ADR 0115): a
//! process of its own answers, and ends.

use super::hello;
use crate::server::chats::adapter::Past;
use crate::server::chats::entries::{text, time};
use crate::server::chats::one_off::{OneOff, Runs, below};
use condr_core::chat::summary_line;
use condr_core::protocol::PastConversation;
use condr_core::{AcpChild, AcpSpec};
use serde_json::json;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub(super) fn conversations(
    spec: &AcpSpec,
    runs: &Runs,
    folder: Option<&Path>,
) -> Result<Vec<Past>, String> {
    let mut process = OneOff::start(spec.agent, runs, json!({ "jsonrpc": "2.0" }))?;
    let said = process.call("initialize", hello(spec))?;
    if !said["agentCapabilities"]["sessionCapabilities"]["list"].is_object() {
        return Ok(Vec::new());
    }
    // An Agent takes one folder and nothing below it, so all are read and picked here.
    let wanted = below(folder);
    let mut found = Vec::new();
    let mut seen = HashSet::new();
    let mut params = json!({});
    loop {
        let page = process.call("session/list", params)?;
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
