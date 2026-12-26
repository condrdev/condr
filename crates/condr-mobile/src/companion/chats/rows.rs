//! What of a Chat the conversation shows on a phone, and what its drawer (ADR 0115): the
//! messages, the answers and the card of changed files; a Turn's steps are elsewhere.

use super::views::*;
use condr_client::chat::{ByTurn, ChatModel, Group, goes_without_saying, is_step};
use condr_core::GitDiffStat;
use condr_core::chat::{
    ChatHistory, Editing, Entry, EntryContent, EntryId, EntryStatus, QueuedMessage, RequestState,
    TurnOutcome as Outcome,
};
use std::collections::HashSet;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Row {
    /// Unique in the conversation, and the same for as long as the row stands for the same.
    pub(super) id: String,
    pub(super) content: RowContent,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum RowContent {
    /// Drawn from the Entry, which says itself when it changed.
    Entry {
        id: EntryId,
        editing: Editing,
        /// Another Chat can begin as this one up to here.
        forks: bool,
    },
    /// Made from a whole Turn, or from a message that is no Entry yet.
    Made(ChatRowContent),
}

/// The row of an Entry, by the Entry's id.
const ENTRY: &str = "entry:";

/// The Entry a row stands for, by the row's id.
pub(super) fn entry_of(row: &str) -> Option<EntryId> {
    row.strip_prefix(ENTRY).map(EntryId::new)
}

pub(super) fn row_of(id: &EntryId) -> String {
    format!("{ENTRY}{id}")
}

/// The rows of the conversation, first to last; `edited` stands in the place it is to take.
pub(super) fn rows(model: &ChatModel, edited: Option<&QueuedMessage>) -> Vec<Row> {
    let mut conversation = model.by_turn();
    if let Some(of) = edited.and_then(|message| message.replaces.as_ref()) {
        conversation = conversation.before(of);
    }
    let goes_on = model.goes_on().map(|turn| turn.id.as_str());
    let mut rows = Vec::new();
    for group in &conversation.groups {
        let goes_on = goes_on == Some(group.id);
        group_rows(&mut rows, group, &conversation, goes_on, model);
    }
    if let Some(message) = edited {
        rows.push(Row {
            id: format!("message:{}", message.id),
            content: RowContent::Made(ChatRowContent::Message {
                message: None,
                parts: parts(&message.parts),
                sender: sender(Some(&message.sender)),
                at: None,
                steered: false,
                unconfirmed: false,
                sending: true,
                editing: ChatEditing::No,
            }),
        });
    }
    rows
}

fn group_rows(
    rows: &mut Vec<Row>,
    group: &Group<'_>,
    conversation: &ByTurn<'_>,
    goes_on: bool,
    model: &ChatModel,
) {
    let mut answers = group.entries.iter().rev().filter(|entry| is_answer(entry));
    let forks = group.turn.is_some_and(|turn| model.forks(turn));
    let last_answer = answers.next().filter(|_| forks).map(|entry| &entry.id);
    let steps = group_steps(group);
    let folds: HashSet<&EntryId> = steps.iter().map(|step| &step.id).collect();
    let mut folded = false;
    for entry in &group.entries {
        if folds.contains(&entry.id) {
            if !group.running && !std::mem::replace(&mut folded, true) {
                rows.push(Row {
                    id: format!("steps:{}", group.id),
                    content: RowContent::Made(ChatRowContent::Steps {
                        turn: group.id.to_owned(),
                        count: group.steps() as u32,
                        started_at: started_at(group),
                        ended_at: ended_at(group),
                    }),
                });
            }
            continue;
        }
        let shows = match &entry.content {
            EntryContent::User(_) | EntryContent::Answer { .. } | EntryContent::Unknown { .. } => {
                true
            }
            EntryContent::Request(request) => request.state == RequestState::Unsupported,
            // The Turn's outcome says it, though not who did it.
            EntryContent::Marker(marker) => marker.by.is_some() || !group.outcome_says(marker),
            _ => false,
        };
        if shows {
            rows.push(Row {
                id: row_of(&entry.id),
                content: RowContent::Entry {
                    id: entry.id.clone(),
                    editing: model.editing(entry),
                    forks: last_answer == Some(&entry.id),
                },
            });
        }
    }
    if group.running {
        return;
    }
    let files = conversation.changed_files(group);
    if !files.is_empty() {
        let sum: GitDiffStat = files.iter().map(|file| file.stat).sum();
        rows.push(Row {
            id: format!("files:{}", group.id),
            content: RowContent::Made(ChatRowContent::Files {
                turn: group.id.to_owned(),
                added: sum.added,
                deleted: sum.deleted,
                files: files.into_iter().map(Into::into).collect(),
            }),
        });
    }
    if let Some(turn) = group.turn {
        let outcome = match turn.outcome {
            Outcome::Running | Outcome::Completed => return,
            Outcome::Interrupted => TurnOutcome::Interrupted,
            Outcome::Failed => TurnOutcome::Failed,
            Outcome::Lost => TurnOutcome::Lost,
            Outcome::Unknown => TurnOutcome::Unknown,
        };
        rows.push(Row {
            id: format!("outcome:{}", group.id),
            content: RowContent::Made(ChatRowContent::Outcome {
                outcome,
                detail: turn.detail.clone(),
                cut_by_restart: turn.cut_by_restart,
                goes_on,
            }),
        });
    }
}

/// What the drawer lists: all the Agent did but its last answer, and while the Turn goes on
/// none of its answers, which the conversation shows as they come.
fn group_steps<'a>(group: &Group<'a>) -> Vec<&'a Entry> {
    let mut steps: Vec<&Entry> = group
        .entries
        .iter()
        .copied()
        .filter(|entry| match &entry.content {
            EntryContent::Thought { .. } | EntryContent::Tool(_) | EntryContent::Todo(_) => true,
            EntryContent::Request(request) => {
                !request.is_waiting()
                    && request.state != RequestState::Unsupported
                    && !goes_without_saying(request)
            }
            _ => false,
        })
        .collect();
    if group.turn.is_some()
        && !group.running
        && !steps.is_empty()
        && let Some(last) = group.entries.iter().rposition(|entry| is_answer(entry))
    {
        let earlier = group.entries[..last].iter().copied();
        steps.extend(earlier.filter(|entry| is_answer(entry)));
        steps.sort_by_key(|entry| entry.order);
    }
    steps
}

fn is_answer(entry: &Entry) -> bool {
    matches!(entry.content, EntryContent::Answer { .. })
}

fn started_at(group: &Group<'_>) -> Option<u64> {
    group.turn.and_then(|turn| turn.started_at)
}

fn ended_at(group: &Group<'_>) -> Option<u64> {
    group.turn.and_then(|turn| turn.ended_at)
}

/// Each change a Turn made to the file, first to last.
pub(super) fn changed_file(model: &ChatModel, turn: &str, path: &str) -> Vec<ChatDiff> {
    let conversation = model.by_turn();
    let groups = conversation.groups.iter();
    groups
        .filter(|group| group.id == turn)
        .flat_map(|group| conversation.changes(group))
        .filter(|diff| diff.path == path)
        .map(Into::into)
        .collect()
}

pub(super) fn steps(model: &ChatModel, turn: &str) -> Option<ChatSteps> {
    let conversation = model.by_turn();
    let group = conversation.groups.iter().find(|group| group.id == turn)?;
    Some(ChatSteps {
        running: group.running,
        started_at: started_at(group),
        ended_at: ended_at(group),
        count: group.steps() as u32,
        steps: group_steps(group).into_iter().map(Into::into).collect(),
    })
}

/// A subagent's own steps. What it was told is the call's input.
pub(super) fn children(model: &ChatModel, parent: &EntryId) -> Vec<ChatStep> {
    model
        .entries()
        .iter()
        .filter(|entry| entry.parent.as_ref() == Some(parent))
        .filter(|entry| !matches!(entry.content, EntryContent::User(_)))
        .map(Into::into)
        .collect()
}

/// The Turn under way in a line.
pub(super) fn turn(model: &ChatModel) -> Option<ChatTurn> {
    let id = model.state().turn.as_ref()?;
    // A Turn's Entries are the last ones, a line of no Turn among them at most.
    let mut entries = model
        .entries()
        .iter()
        .rev()
        .take_while(|entry| entry.turn.as_ref().is_none_or(|turn| turn == id))
        .filter(|entry| entry.parent.is_none() && entry.turn.is_some())
        .filter(|entry| is_step(entry) || matches!(entry.content, EntryContent::Answer { .. }))
        .peekable();
    let runs = |entry: &Entry| entry.status == EntryStatus::Running;
    let doing = |entry: &Entry| match &entry.content {
        EntryContent::Answer { .. } if runs(entry) => ChatDoing::Answering,
        EntryContent::Thought { .. } if runs(entry) => ChatDoing::Thinking,
        // What ran last stands until something comes after it.
        EntryContent::Tool(_) => ChatDoing::Step { step: entry.into() },
        _ => ChatDoing::Working,
    };
    let mut present = entries
        .peek()
        .map_or(ChatDoing::Working, |last| doing(last));
    let mut steps = 0;
    let mut at_work = entries.peek().is_some_and(|last| runs(last));
    for entry in entries {
        steps += u32::from(is_step(entry));
        // Of several at once, the one still at work.
        if !at_work && runs(entry) {
            at_work = true;
            present = doing(entry);
        }
    }
    Some(ChatTurn {
        id: id.to_string(),
        started_at: model.turn(id).and_then(|turn| turn.started_at),
        steps,
        doing: present,
    })
}

pub(super) fn earlier(model: &ChatModel) -> ChatEarlier {
    if model.has_earlier() {
        return ChatEarlier::More;
    }
    match &model.state().history {
        ChatHistory::Whole => ChatEarlier::Nothing,
        ChatHistory::Loading => ChatEarlier::Loading,
        ChatHistory::Dropped => ChatEarlier::Dropped,
        ChatHistory::Unreadable(reason) => ChatEarlier::Unreadable {
            reason: reason.clone(),
        },
    }
}

/// The row an Entry has in the conversation; an answer's blocks are kept elsewhere.
pub(super) fn entry_row(entry: &Entry, editing: Editing) -> ChatRowContent {
    match &entry.content {
        EntryContent::User(message) => ChatRowContent::Message {
            message: message.id.map(|id| id.to_string()),
            parts: parts(&message.parts),
            sender: sender(message.sender.as_ref()),
            at: entry.at,
            steered: message.steered,
            unconfirmed: message.unconfirmed,
            sending: false,
            editing: editing.into(),
        },
        EntryContent::Marker(marker) => ChatRowContent::Marker {
            kind: marker.kind.into(),
            text: marker.text.clone(),
            by: sender(marker.by.as_ref()),
        },
        EntryContent::Request(_) => ChatRowContent::Unsupported {
            summary: entry.summary.clone(),
        },
        _ => ChatRowContent::Unknown {
            summary: entry.summary.clone(),
        },
    }
}
