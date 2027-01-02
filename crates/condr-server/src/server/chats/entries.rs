//! What the adapters build their Entries with (ADR 0115).

use condr_core::chat::{
    Entry, EntryContent, EntryId, EntryStatus, Marker, MarkerKind, ToolDiff, TurnId, diff_stat,
    summary_line,
};
use condr_core::{DiffHunk, GitChangeStatus};
use serde_json::Value;
use std::path::{Path, PathBuf};

/// Where an Entry stands in the conversation.
#[derive(Clone, Default)]
pub(super) struct Place {
    pub turn: Option<TurnId>,
    /// The subagent's tool call.
    pub parent: Option<EntryId>,
    pub at: Option<u64>,
}

impl Place {
    /// A finished Entry here.
    pub(super) fn entry(
        &self,
        id: impl Into<String>,
        summary: String,
        content: EntryContent,
    ) -> Entry {
        Entry {
            id: EntryId::new(id),
            order: 0,
            turn: self.turn.clone(),
            parent: self.parent.clone(),
            at: self.at,
            ended_at: self.at,
            status: EntryStatus::Completed,
            summary,
            cut: None,
            content,
        }
    }

    pub(super) fn marker(
        &self,
        id: impl Into<String>,
        kind: MarkerKind,
        text: impl Into<String>,
    ) -> Entry {
        let text = text.into();
        self.entry(
            id,
            marker_summary(kind, &text),
            EntryContent::Marker(Marker {
                kind,
                text,
                by: None,
            }),
        )
    }
}

/// What says a marker in a line, for a Client that knows it by nothing else.
pub(super) fn marker_summary(kind: MarkerKind, text: &str) -> String {
    match kind {
        MarkerKind::UltracodeChanged => format!("Ultracode {text}"),
        MarkerKind::FastUnavailable if text.is_empty() => "Fast mode is not in effect".to_owned(),
        MarkerKind::FastUnavailable => summary_line(&format!("Fast mode is not in effect: {text}")),
        MarkerKind::StepStopped => summary_line(&format!("Stopped {text}")),
        _ if !text.is_empty() => summary_line(text),
        MarkerKind::Compacted => "Compacted".to_owned(),
        MarkerKind::Interrupted => "Interrupted".to_owned(),
        MarkerKind::FolderTrusted => "Folder trusted".to_owned(),
        _ => String::new(),
    }
}

/// `path` relative to the Chat's directory where it is inside it, else as it came.
pub(super) fn shown_path(path: &str, directories: &[PathBuf]) -> String {
    let inside = directories
        .iter()
        .find_map(|directory| Path::new(path).strip_prefix(directory).ok())
        .filter(|inside| !inside.as_os_str().is_empty());
    match inside {
        Some(inside) => {
            let parts: Vec<_> = inside
                .components()
                .map(|part| part.as_os_str().to_string_lossy())
                .collect();
            parts.join("/")
        }
        None => path.to_owned(),
    }
}

pub(super) fn diff(
    path: &str,
    status: GitChangeStatus,
    hunks: Vec<DiffHunk>,
    directories: &[PathBuf],
) -> ToolDiff {
    ToolDiff {
        path: shown_path(path, directories),
        old_path: None,
        status,
        stat: diff_stat(&hunks),
        hunks,
    }
}

pub(super) fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap_or_default()
}

/// What a JSON-RPC error says, whose own message is often only "Internal error".
pub(super) fn said(error: &Value) -> String {
    let message = text(error, "message");
    let data = &error["data"];
    let more = ["details", "detail", "message"]
        .iter()
        .find_map(|key| data[*key].as_str());
    match data.as_str().or(more) {
        Some(more) if message == "Internal error" || message.is_empty() => more.to_owned(),
        Some(more) if !more.contains(message) && !message.contains(more) => {
            format!("{message}: {more}")
        }
        Some(more) if more.len() > message.len() => more.to_owned(),
        _ => message.to_owned(),
    }
}

pub(super) fn now() -> u64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.map_or(0, |since| {
        u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
    })
}

/// The time at `key`, an ISO 8601 one in UTC, in milliseconds since the epoch.
pub(super) fn time(value: &Value, key: &str) -> Option<u64> {
    // `2026-01-01T00:00:00.106Z`, or with `+00:00`: always UTC, always this wide.
    let time = text(value, key);
    let number = |from: usize, to: usize| time.get(from..to)?.parse::<u64>().ok();
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
    let utc = time.ends_with('Z') || time.ends_with("+00:00");
    if !utc || !(1970..=9999).contains(&year) || !(1..=12).contains(&month) {
        return None;
    }
    // Days in the years before, with the year beginning in March so a leap day ends it.
    let (year, month) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let days = 365 * year + year / 4 - year / 100 + year / 400 + (153 * month + 2) / 5 + day;
    let days = days.checked_sub(719_469)?;
    let seconds = ((days * 24 + hour) * 60 + minute) * 60 + second;
    Some(seconds * 1000 + number(20, 23).unwrap_or(0))
}
