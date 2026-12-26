//! A conversation by its Turns (ADR 0115): which Entries belong together and what they come
//! to. The same on a desktop and a phone, however each draws them.

use super::ChatModel;
use condr_core::chat::{
    Entry, EntryContent, EntryId, EntryStatus, Marker, MarkerKind, RequestContent, RequestKind,
    RequestOutcome, RequestState, Sender, ToolDiff, Turn, TurnId, TurnOutcome,
};
use condr_core::{GitChangeStatus, GitDiffStat};
use std::collections::{HashMap, HashSet};

pub struct ByTurn<'a> {
    pub groups: Vec<Group<'a>>,
    children: HashMap<&'a EntryId, Vec<&'a Entry>>,
}

/// A Turn's Entries, or neighbours that belong to none. What a subagent did is under its call,
/// not here.
pub struct Group<'a> {
    /// The Turn's id, else its first Entry's.
    pub id: &'a str,
    pub turn: Option<&'a Turn>,
    pub running: bool,
    pub entries: Vec<&'a Entry>,
}

/// One file a Turn changed, every change to it added up.
#[derive(Clone, Debug, PartialEq)]
pub struct ChangedFile {
    pub path: String,
    pub status: GitChangeStatus,
    pub stat: GitDiffStat,
}

impl ChatModel {
    pub fn by_turn(&self) -> ByTurn<'_> {
        let known: HashSet<&EntryId> = self.entries().iter().map(|entry| &entry.id).collect();
        let mut children: HashMap<&EntryId, Vec<&Entry>> = HashMap::new();
        let mut top: Vec<&Entry> = Vec::new();
        for entry in self.entries() {
            // One whose subagent's call was let go, or is on an earlier page, stands on its
            // own. So does what a subagent waits for, which is asked of the person as any
            // other Request, and what no Condr this old can carry.
            let stands_out = entry
                .request()
                .is_some_and(|r| r.is_waiting() || r.state == RequestState::Unsupported);
            match entry
                .parent
                .as_ref()
                .filter(|parent| known.contains(parent) && !stands_out)
            {
                Some(parent) => children.entry(parent).or_default().push(entry),
                None => top.push(entry),
            }
        }
        let mut groups: Vec<Group> = Vec::new();
        let mut of: HashMap<&TurnId, usize> = HashMap::new();
        let turns: HashMap<&TurnId, &Turn> =
            self.turns().iter().map(|turn| (&turn.id, turn)).collect();
        // Those of no Turn since the last that was of one.
        let mut between: Vec<&Entry> = Vec::new();
        for entry in top {
            let Some(id) = &entry.turn else {
                between.push(entry);
                continue;
            };
            let known = of.get(id).copied();
            // What belongs to no Turn stands inside the one it came during.
            match known.filter(|known| known + 1 == groups.len()) {
                Some(group) => groups[group].entries.append(&mut between),
                None => alone(&mut groups, &mut between),
            }
            let group = known.unwrap_or_else(|| {
                let turn = turns.get(id).copied();
                groups.push(Group {
                    id: id.as_str(),
                    turn,
                    running: match turn {
                        Some(turn) => turn.outcome == TurnOutcome::Running,
                        None => self.state().turn.as_ref() == Some(id),
                    },
                    entries: Vec::new(),
                });
                groups.len() - 1
            });
            of.insert(id, group);
            groups[group].entries.push(entry);
        }
        alone(&mut groups, &mut between);
        // One that has no Entry yet, or none here, still says how it went.
        if let Some(turn) = self.turns().last()
            && !of.contains_key(&turn.id)
        {
            groups.push(Group {
                id: turn.id.as_str(),
                turn: Some(turn),
                running: turn.outcome == TurnOutcome::Running,
                entries: Vec::new(),
            });
        }
        ByTurn { groups, children }
    }

    /// The last Turn, when it did not come to its end and Retry or Continue would take it
    /// further: a message since does that by itself, a mode changed or a notice does not.
    pub fn goes_on(&self) -> Option<&Turn> {
        let turn = self.turns().last()?;
        let cut = matches!(turn.outcome, TurnOutcome::Failed | TurnOutcome::Lost);
        // Of another Turn, it came before.
        let written_since = || {
            self.entries()
                .iter()
                .rev()
                .take_while(|entry| entry.turn.is_none())
                .any(|entry| matches!(entry.content, EntryContent::User(_)))
        };
        (cut && !written_since()).then_some(turn)
    }

    /// Whether a Request holds the Agent up until it is answered, as far as this build knows.
    pub fn is_held(&self) -> bool {
        self.state().requests.iter().any(|id| {
            let request = self.entry(id).and_then(Entry::request);
            request.is_none_or(|request| request.blocking)
        })
    }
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

impl<'a> ByTurn<'a> {
    /// What the subagent of the call `id` did.
    pub fn under(&self, id: &EntryId) -> Option<&[&'a Entry]> {
        self.children.get(id).map(Vec::as_slice)
    }

    /// Each change the group made to a file, its subagents' among them, first to last. A call
    /// that failed or was refused changed nothing.
    pub fn changes(&self, group: &Group<'a>) -> Vec<&'a ToolDiff> {
        let mut diffs = Vec::new();
        let mut open: Vec<&Entry> = group.entries.iter().rev().copied().collect();
        while let Some(entry) = open.pop() {
            if let Some(own) = self.under(&entry.id) {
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
    pub fn changed_files(&self, group: &Group<'a>) -> Vec<ChangedFile> {
        let mut files: Vec<ChangedFile> = Vec::new();
        let mut known: HashMap<&str, usize> = HashMap::new();
        for diff in self.changes(group) {
            if let Some(index) = known.get(diff.path.as_str()) {
                let file = &mut files[*index];
                file.stat += diff.stat;
                if diff.status == GitChangeStatus::Deleted {
                    file.status = GitChangeStatus::Deleted;
                }
            } else {
                known.insert(&diff.path, files.len());
                files.push(ChangedFile {
                    path: diff.path.clone(),
                    status: diff.status,
                    stat: diff.stat,
                });
            }
        }
        files
    }
}

impl Group<'_> {
    pub fn steps(&self) -> usize {
        self.entries.iter().filter(|entry| is_step(entry)).count()
    }

    /// Whether the Turn's outcome says what the marker does, though not who did it.
    pub fn outcome_says(&self, marker: &Marker) -> bool {
        matches!(
            (marker.kind, self.turn.map(|turn| turn.outcome)),
            (MarkerKind::Interrupted, Some(TurnOutcome::Interrupted))
                | (MarkerKind::Failed, Some(TurnOutcome::Failed))
        )
    }
}

/// Whether it counts as a step.
pub fn is_step(entry: &Entry) -> bool {
    matches!(
        entry.content,
        EntryContent::Thought { .. } | EntryContent::Tool(_)
    )
}

/// Whether it is a permission the user gave in an app, for a step that is shown and says it
/// all.
pub fn goes_without_saying(request: &RequestContent) -> bool {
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
