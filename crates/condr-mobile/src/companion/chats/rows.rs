//! What of a Chat the conversation shows on a phone, and what its drawer (ADR 0115): the
//! messages, the answers and the card of changed files; a Turn's steps are elsewhere.

use super::views::*;
use condr_client::chat::ChatModel;
use condr_core::GitChangeStatus;
use condr_core::chat::{
    ChatHistory, Entry, EntryContent, EntryId, EntryStatus, MarkerKind, RequestContent,
    RequestKind, RequestOutcome, RequestState, Sender, Turn, TurnId, TurnOutcome as Outcome,
};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Row {
    /// Unique in the conversation, and the same for as long as the row stands for the same.
    pub(super) id: String,
    pub(super) content: RowContent,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum RowContent {
    /// Drawn from the Entry, which says itself when it changed.
    Entry(EntryId),
    /// Made from a whole Turn.
    Turn(ChatRowContent),
}

/// The Entries that belong together: a Turn's, or neighbours that belong to none.
struct Group<'a> {
    /// The Turn's id, else its first Entry's.
    id: &'a str,
    turn: Option<&'a Turn>,
    running: bool,
    entries: Vec<&'a Entry>,
}

type Children<'a> = HashMap<&'a EntryId, Vec<&'a Entry>>;

/// The rows of the conversation, first to last.
pub(super) fn rows(model: &ChatModel) -> Vec<Row> {
    let (groups, children) = groups(model);
    let mut rows = Vec::new();
    for group in &groups {
        group_rows(&mut rows, group, &children);
    }
    // Only what nothing came after can be gone on with.
    if model.state().turn.is_none()
        && let Some(Row {
            content:
                RowContent::Turn(ChatRowContent::Outcome {
                    outcome, goes_on, ..
                }),
            ..
        }) = rows.last_mut()
    {
        *goes_on = matches!(outcome, TurnOutcome::Failed | TurnOutcome::Lost);
    }
    rows
}

fn groups(model: &ChatModel) -> (Vec<Group<'_>>, Children<'_>) {
    let known: HashSet<&EntryId> = model.entries().iter().map(|entry| &entry.id).collect();
    let mut children: Children = HashMap::new();
    let mut top: Vec<&Entry> = Vec::new();
    for entry in model.entries() {
        // One whose subagent's call was let go, or is on an earlier page, stands on its own,
        // and what no Condr this old can carry is said where it is seen.
        let unsupported = entry
            .request()
            .is_some_and(|request| request.state == RequestState::Unsupported);
        match entry
            .parent
            .as_ref()
            .filter(|parent| known.contains(parent) && !unsupported)
        {
            Some(parent) => children.entry(parent).or_default().push(entry),
            None => top.push(entry),
        }
    }
    let mut groups: Vec<Group> = Vec::new();
    let mut turns: HashMap<&TurnId, usize> = HashMap::new();
    // Those of no Turn since the last that was of one.
    let mut between: Vec<&Entry> = Vec::new();
    for entry in top {
        let Some(id) = &entry.turn else {
            between.push(entry);
            continue;
        };
        let known = turns.get(id).copied();
        // What belongs to no Turn stands inside the one it came during.
        match known.filter(|known| known + 1 == groups.len()) {
            Some(group) => groups[group].entries.append(&mut between),
            None => alone(&mut groups, &mut between),
        }
        let group = known.unwrap_or_else(|| {
            let turn = model.turn(id);
            groups.push(Group {
                id: id.as_str(),
                turn,
                running: match turn {
                    Some(turn) => turn.outcome == Outcome::Running,
                    None => model.state().turn.as_ref() == Some(id),
                },
                entries: Vec::new(),
            });
            groups.len() - 1
        });
        turns.insert(id, group);
        groups[group].entries.push(entry);
    }
    alone(&mut groups, &mut between);
    // One that ended before any of its Entries came still says how.
    if let Some(turn) = model.turns().last()
        && !turns.contains_key(&turn.id)
    {
        groups.push(Group {
            id: turn.id.as_str(),
            turn: Some(turn),
            running: turn.outcome == Outcome::Running,
            entries: Vec::new(),
        });
    }
    (groups, children)
}

fn alone<'a>(groups: &mut Vec<Group<'a>>, entries: &mut Vec<&'a Entry>) {
    if let Some(first) = entries.first() {
        groups.push(Group {
            id: first.id.as_str(),
            turn: None,
            running: false,
            entries: std::mem::take(entries),
        });
    }
}

fn group_rows(rows: &mut Vec<Row>, group: &Group<'_>, children: &Children<'_>) {
    let steps = group_steps(group);
    let folds: HashSet<&EntryId> = steps.iter().map(|step| &step.id).collect();
    let mut folded = false;
    for entry in &group.entries {
        if folds.contains(&entry.id) {
            if !group.running && !std::mem::replace(&mut folded, true) {
                rows.push(Row {
                    id: format!("steps:{}", group.id),
                    content: RowContent::Turn(ChatRowContent::Steps {
                        turn: group.id.to_owned(),
                        count: count(&steps),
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
            EntryContent::Marker(marker) => {
                marker.by.is_some()
                    || !matches!(
                        (marker.kind, group.turn.map(|turn| turn.outcome)),
                        (MarkerKind::Interrupted, Some(Outcome::Interrupted))
                            | (MarkerKind::Failed, Some(Outcome::Failed))
                    )
            }
            _ => false,
        };
        if shows {
            rows.push(Row {
                id: format!("entry:{}", entry.id),
                content: RowContent::Entry(entry.id.clone()),
            });
        }
    }
    if group.running {
        return;
    }
    let files = changed_files(group, children);
    if !files.is_empty() {
        let sum = |count: fn(&ChangedFile) -> u32| {
            files
                .iter()
                .fold(0u32, |sum, file| sum.saturating_add(count(file)))
        };
        rows.push(Row {
            id: format!("files:{}", group.id),
            content: RowContent::Turn(ChatRowContent::Files {
                turn: group.id.to_owned(),
                added: sum(|file| file.added),
                deleted: sum(|file| file.deleted),
                files,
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
            content: RowContent::Turn(ChatRowContent::Outcome {
                outcome,
                detail: turn.detail.clone(),
                cut_by_restart: turn.cut_by_restart,
                goes_on: false,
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
    let is_answer = |entry: &&Entry| matches!(entry.content, EntryContent::Answer { .. });
    if group.turn.is_some()
        && !group.running
        && !steps.is_empty()
        && let Some(last) = group.entries.iter().rposition(is_answer)
    {
        steps.extend(group.entries[..last].iter().copied().filter(is_answer));
        steps.sort_by_key(|entry| entry.order);
    }
    steps
}

/// A permission the user gave here, for a step that is listed.
fn goes_without_saying(request: &RequestContent) -> bool {
    matches!(request.kind, RequestKind::Permission { call: Some(_), .. })
        && matches!(
            &request.state,
            RequestState::Answered {
                outcome: RequestOutcome::Allowed | RequestOutcome::AlwaysAllowed,
                by,
                ..
            } if by.as_ref().is_none_or(Sender::is_user_in_app)
        )
}

fn count(steps: &[&Entry]) -> u32 {
    steps.iter().filter(|entry| is_step(entry)).count() as u32
}

/// Whether it counts as a step, on the desktop too.
fn is_step(entry: &Entry) -> bool {
    matches!(
        entry.content,
        EntryContent::Thought { .. } | EntryContent::Tool(_)
    )
}

fn started_at(group: &Group<'_>) -> Option<u64> {
    group.turn.and_then(|turn| turn.started_at)
}

fn ended_at(group: &Group<'_>) -> Option<u64> {
    group.turn.and_then(|turn| turn.ended_at)
}

/// The tool calls of the group that changed files, its subagents' among them. One that
/// failed or was refused changed nothing.
fn changes<'a>(group: &Group<'a>, children: &Children<'a>) -> Vec<&'a condr_core::chat::ToolDiff> {
    let mut diffs = Vec::new();
    let mut open: Vec<&Entry> = group.entries.iter().rev().copied().collect();
    while let Some(entry) = open.pop() {
        if let Some(own) = children.get(&entry.id) {
            open.extend(own.iter().rev());
        }
        if let EntryContent::Tool(tool) = &entry.content
            && entry.status == EntryStatus::Completed
        {
            diffs.extend(&tool.diffs);
        }
    }
    diffs
}

/// In the order first touched.
fn changed_files(group: &Group<'_>, children: &Children<'_>) -> Vec<ChangedFile> {
    let mut files: Vec<ChangedFile> = Vec::new();
    let mut known: HashMap<&str, usize> = HashMap::new();
    for diff in changes(group, children) {
        if let Some(index) = known.get(diff.path.as_str()) {
            let file = &mut files[*index];
            file.added = file.added.saturating_add(diff.stat.added);
            file.deleted = file.deleted.saturating_add(diff.stat.deleted);
            if diff.status == GitChangeStatus::Deleted {
                file.change = FileChange::Deleted;
            }
        } else {
            known.insert(&diff.path, files.len());
            files.push(ChangedFile {
                path: diff.path.clone(),
                change: diff.status.into(),
                added: diff.stat.added,
                deleted: diff.stat.deleted,
            });
        }
    }
    files
}

/// Each change a Turn made to the file, first to last.
pub(super) fn changed_file(model: &ChatModel, turn: &str, path: &str) -> Vec<ChatDiff> {
    let (groups, children) = groups(model);
    groups
        .iter()
        .filter(|group| group.id == turn)
        .flat_map(|group| changes(group, &children))
        .filter(|diff| diff.path == path)
        .map(Into::into)
        .collect()
}

pub(super) fn steps(model: &ChatModel, turn: &str) -> Option<ChatSteps> {
    let (groups, _) = groups(model);
    let group = groups.iter().find(|group| group.id == turn)?;
    let steps = group_steps(group);
    Some(ChatSteps {
        running: group.running,
        started_at: started_at(group),
        ended_at: ended_at(group),
        count: count(&steps),
        steps: steps.into_iter().map(Into::into).collect(),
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
pub(super) fn entry_row(entry: &Entry) -> ChatRowContent {
    match &entry.content {
        EntryContent::User(message) => ChatRowContent::Message {
            message: message.id.map(|id| id.to_string()),
            parts: parts(&message.parts),
            sender: sender(message.sender.as_ref()),
            at: entry.at,
            steered: message.steered,
            unconfirmed: message.unconfirmed,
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
