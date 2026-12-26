//! What Codex tells of its conversations without one being open (ADR 0115): a process of its
//! own answers, and ends.

use super::history;
use super::items::{self, Source};
use super::transcript::started_threads;
use super::wire::{self, HistoryItem, Item, Page, Thread, Turn};
use super::{Codex, HELD, NOT_READ};
use crate::server::chats::adapter::{OPENING_BYTES, Past};
use crate::server::chats::one_off::{OneOff, below};
use base64::Engine as _;
use condr_core::AgentKind;
use condr_core::chat::{EntryId, cut_text, summary_line};
use condr_core::protocol::PastConversation;
use serde_json::{Value, json};
use std::io;
use std::path::{Path, PathBuf};

pub(super) fn conversations(codex: &Codex, folder: Option<&Path>) -> Result<Vec<Past>, String> {
    // Codex compares folders as they are written and takes no part of one, so all of them are
    // read and those below picked here.
    let wanted = below(folder);
    let mut found = Vec::new();
    let mut process = start(codex)?;
    // Without the empty list Codex leaves out what other providers than today's answered.
    let params = json!({
        "sortKey": "updated_at", "sortDirection": "desc", "archived": false, "modelProviders": [],
    });
    pages(&mut process, "thread/list", params, |thread| {
        let thread: Thread = wire::read(thread);
        let folder = PathBuf::from(&thread.cwd);
        let title = thread.name.filter(|name| !name.trim().is_empty());
        let title = title.unwrap_or_else(|| summary_line(&thread.preview));
        // One that went back is listed once for each time, the last first.
        let again = |(past, _): &(PastConversation, String)| past.session_id == thread.id;
        if wanted(&folder)
            && !found.iter().any(again)
            && !thread.ephemeral
            && thread.parent_thread_id.is_none()
            && !title.is_empty()
        {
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
    let mut process = start(codex).map_err(io::Error::other)?;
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
        let by_item = history::by_item(&thread);
        let read = pages(&mut process, "thread/items/list", by_item, |item| {
            look(wire::read::<HistoryItem>(item).item)
        });
        // An older conversation has only Turns with their items.
        if read.is_err() {
            let by_turn = history::by_turn(&thread);
            pages(&mut process, "thread/turns/list", by_turn, |turn| {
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
    let Ok(mut process) = start(codex) else {
        return false;
    };
    let resumed = process.call("thread/resume", params);
    resumed.is_err_and(|error| error.contains(HELD))
}

/// A process that has shaken hands.
fn start(codex: &Codex) -> Result<OneOff, String> {
    let mut process = OneOff::start(AgentKind::Codex, &codex.0, json!({}))?;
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

/// Every entry of a list, until `each` has had enough.
fn pages(
    process: &mut OneOff,
    method: &str,
    mut params: Value,
    mut each: impl FnMut(Value) -> bool,
) -> Result<(), String> {
    params["limit"] = json!(history::PAGE);
    loop {
        let page: Page = wire::read(process.call(method, params.clone())?);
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
