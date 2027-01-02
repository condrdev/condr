//! What the conversation of a Chat shows on a phone, a row for each (ADR 0115): the rows a
//! desktop has, but a Request that waits is below it. A row of steps opens a drawer.

use super::views::*;
use condr_client::chat::{
    ByTurn, ChatModel, Group, Run, StepSort, StepsLine, as_tool, command, steps_images, steps_line,
    steps_status,
};
use condr_core::GitDiffStat;
use condr_core::chat::{
    ChatHistory, Editing, Entry, EntryContent, EntryId, QueuedMessage, RequestState, ToolCategory,
    Turn, TurnOutcome as Outcome, UserMessage,
};
use condr_core::group::{Said, read_wake};

/// How much of what a step works on is given, more than a phone's lines hold.
const WORK_LENGTH: usize = 400;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Row {
    /// Unique in the conversation, and the same for as long as the row stands for the same.
    pub(super) id: String,
    pub(super) content: RowContent,
}

// A conversation has thousands of rows at most, half a kilobyte each.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq)]
pub(super) enum RowContent {
    /// Drawn from the Entry, which says itself when it changed.
    Entry {
        id: EntryId,
        editing: Editing,
        foot: Option<ChatFoot>,
    },
    /// Made from a whole Turn, or from a message that is no Entry yet.
    Made(ChatRowContent),
}

/// The row of an Entry, by the Entry's id.
const ENTRY: &str = "entry:";
/// The row of steps, by the first one's id.
const STEPS: &str = "steps:";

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
    let last = group.last_answer().map(|entry| &entry.id);
    for run in conversation.runs(group) {
        let entry = run.entries[0];
        if is_step(entry) {
            rows.push(Row {
                id: format!("{STEPS}{}", entry.id),
                content: RowContent::Made(steps_row(&run, model)),
            });
            continue;
        }
        if let EntryContent::User(message) = &entry.content
            && let Some(said) = read_wake(&message.parts)
        {
            rows.extend(said_rows(entry, message, said));
            continue;
        }
        let foot = group.turn.filter(|_| last == Some(&entry.id));
        rows.push(Row {
            id: row_of(&entry.id),
            content: RowContent::Entry {
                id: entry.id.clone(),
                editing: model.editing(entry),
                foot: foot.map(|turn| foot_of(turn, model)),
            },
        });
    }
    let Some(turn) = group.turn else {
        return;
    };
    if group.running {
        return rows.push(Row {
            id: format!("running:{}", group.id),
            content: RowContent::Made(ChatRowContent::Running {
                started_at: turn.started_at,
                held: model.is_held(),
            }),
        });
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
    let outcome = match turn.outcome {
        Outcome::Running | Outcome::Completed => return,
        Outcome::Interrupted => TurnOutcome::Interrupted,
        Outcome::Failed => TurnOutcome::Failed,
        Outcome::Lost => TurnOutcome::Lost,
        Outcome::Unknown => TurnOutcome::Unknown,
    };
    let by = group.end_marker().and_then(|entry| match &entry.content {
        EntryContent::Marker(marker) => sender(marker.by.as_ref()),
        _ => None,
    });
    rows.push(Row {
        id: format!("outcome:{}", group.id),
        content: RowContent::Made(ChatRowContent::Outcome {
            outcome,
            by,
            took: took(turn),
            detail: turn.detail.clone(),
            cut_by_restart: turn.cut_by_restart,
            goes_on,
        }),
    });
}

/// What a group chat gave its Member, as its own messages (ADR 0120).
fn said_rows(entry: &Entry, message: &UserMessage, said: Vec<Said>) -> Vec<Row> {
    let last = said.len() - 1;
    let rows = said.into_iter().enumerate().map(|(at, said)| Row {
        id: match at {
            0 => row_of(&entry.id),
            at => format!("said:{at}:{}", entry.id),
        },
        content: RowContent::Made(ChatRowContent::Message {
            message: message.id.map(|id| id.to_string()),
            parts: parts(&said.parts),
            sender: Some(said_by(&said.from)),
            at: entry.at,
            steered: message.steered,
            unconfirmed: message.unconfirmed && at == last,
            sending: false,
            editing: ChatEditing::No,
        }),
    });
    rows.collect()
}

/// Whether its row is one of steps: a Request is what came of it once it was answered.
fn is_step(entry: &Entry) -> bool {
    match &entry.content {
        EntryContent::Thought { .. } | EntryContent::Tool(_) | EntryContent::Todo(_) => true,
        EntryContent::Request(request) => request.state != RequestState::Unsupported,
        _ => false,
    }
}

fn took(turn: &Turn) -> Option<u64> {
    Some(turn.ended_at?.saturating_sub(turn.started_at?))
}

fn foot_of(turn: &Turn, model: &ChatModel) -> ChatFoot {
    // Any other outcome has a row of its own, which says how long it took.
    let completed = turn.outcome == Outcome::Completed;
    ChatFoot {
        took: took(turn).filter(|_| completed),
        ended_at: turn.ended_at.filter(|_| completed),
        forks: model.forks(turn),
    }
}

fn steps_row(run: &Run<'_>, model: &ChatModel) -> ChatRowContent {
    let entries = run.entries.as_slice();
    let line = match steps_line(entries, run.at_work) {
        Some(StepsLine::Group {
            first,
            purpose,
            counts,
            failed,
        }) => ChatStepsLine::Group {
            kind: ChatStep::from(first).kind,
            purpose: purpose.map(ToOwned::to_owned),
            counts: counts.into_iter().map(count).collect(),
            failed: failed as u32,
        },
        Some(StepsLine::Step(entry)) => ChatStepsLine::Step { step: entry.into() },
        None => ChatStepsLine::Step {
            step: entries[0].into(),
        },
    };
    let present = run.at_work.then(|| model.present_step(entries)).flatten();
    ChatRowContent::Steps {
        line,
        at_work: run.at_work,
        status: steps_status(entries).into(),
        waits: entries.iter().any(|entry| model.waits(entry)),
        now: present.map(work),
        only: match entries {
            [entry] => Some(entry.id.to_string()),
            _ => None,
        },
        images: steps_images(entries).iter().map(Into::into).collect(),
    }
}

fn count((sort, count): (StepSort<'_>, usize)) -> ChatStepCount {
    let (kind, tool) = match sort {
        StepSort::Thought => (ChatStepKind::Thought, ""),
        StepSort::Todo => (ChatStepKind::Todo, ""),
        StepSort::Run => (ChatStepKind::Run, ""),
        StepSort::Read => (ChatStepKind::Read, ""),
        StepSort::Search => (ChatStepKind::Search, ""),
        StepSort::Fetch => (ChatStepKind::Fetch, ""),
        StepSort::Call(name) => (ChatStepKind::Tool, name),
    };
    ChatStepCount {
        kind,
        tool: tool.to_owned(),
        count: count as u32,
    }
}

fn work(entry: &Entry) -> ChatWork {
    match as_tool(entry).filter(|tool| tool.category == ToolCategory::Run) {
        Some(tool) => ChatWork::Command {
            text: command(tool).trim().chars().take(WORK_LENGTH).collect(),
        },
        None => ChatWork::Step { step: entry.into() },
    }
}

/// What the drawer of a row lists.
pub(super) fn steps(model: &ChatModel, row: &str) -> Vec<ChatStep> {
    let first = row.strip_prefix(STEPS).map(EntryId::new);
    let conversation = model.by_turn();
    let mut runs = conversation
        .groups
        .iter()
        .flat_map(|group| conversation.runs(group));
    let run = runs.find(|run| Some(&run.entries[0].id) == first.as_ref());
    run.map_or_else(Vec::new, |run| {
        run.entries.into_iter().map(Into::into).collect()
    })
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
