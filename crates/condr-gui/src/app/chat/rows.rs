//! What the conversation's list draws, a row for each (ADR 0115): made of the Entries alone,
//! so the list builds what is on screen and nothing else. A Turn's stay as they are once it
//! has ended.

use super::folds::{Fold, Folds};
use condr_client::chat::{ByTurn, ChangedFile, ChatModel, Group, Run};
use condr_core::chat::{
    ChatHistory, EntryContent, EntryId, MessageId, RequestContent, ToolCategory, TurnId,
    TurnOutcome,
};
use std::rc::Rc;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Row {
    /// The Server has Entries before these, asked for as this row comes into sight.
    Earlier,
    /// Why there is nothing before these.
    HistoryNote,
    User(EntryId),
    /// A message the Server has not answered yet.
    Sending(MessageId),
    Answer {
        id: EntryId,
        depth: u8,
        /// Its Turn has ended with it, so it is what Copy is for.
        last: bool,
    },
    Step {
        /// More than one only for those that share a row.
        entries: Rc<[EntryId]>,
        depth: u8,
        open: bool,
        /// The Agent is at it: nothing has come after it yet.
        at_work: bool,
        /// What its subagent did stands below it, and need not be told again.
        told: bool,
    },
    Request {
        id: EntryId,
        /// An answered one, on what it asked.
        open: bool,
    },
    Marker(EntryId),
    Unknown(EntryId),
    Files {
        turn: TurnId,
        files: Rc<[ChangedFile]>,
    },
    Outcome {
        turn: TurnId,
        /// It has Retry or Continue: it is the last Turn, and no message came after it.
        goes_on: bool,
        /// The marker that says the same and who did it, which has no row.
        marker: Option<EntryId>,
    },
    Running(TurnId),
}

impl Row {
    /// The Entries it draws.
    pub(super) fn entries(&self) -> &[EntryId] {
        match self {
            Self::User(id)
            | Self::Answer { id, .. }
            | Self::Request { id, .. }
            | Self::Marker(id)
            | Self::Unknown(id) => std::slice::from_ref(id),
            Self::Step { entries, .. } => entries,
            Self::Earlier
            | Self::HistoryNote
            | Self::Sending(_)
            | Self::Files { .. }
            | Self::Outcome { .. }
            | Self::Running(_) => &[],
        }
    }
}

/// The rows of `model` up to the message `replaced`, with the messages `sending` at the end.
pub(super) fn rows(
    model: &ChatModel,
    folds: &Folds,
    replaced: Option<&EntryId>,
    sending: &[MessageId],
) -> Vec<Row> {
    let mut rows = Vec::new();
    if model.has_earlier() || model.state().history == ChatHistory::Loading {
        rows.push(Row::Earlier);
    } else if matches!(
        model.state().history,
        ChatHistory::Dropped | ChatHistory::Unreadable(_)
    ) {
        rows.push(Row::HistoryNote);
    }

    let mut conversation = model.by_turn();
    if let Some(message) = replaced {
        conversation = conversation.before(message);
    }
    let mut waiting = Vec::new();
    for group in &conversation.groups {
        turn_rows(&mut rows, &mut waiting, group, &conversation, folds);
    }
    // Requests stand at the end, whatever came after them.
    rows.extend(waiting);
    if sending.is_empty()
        && let Some(last) = model.goes_on()
        && let Some(outcome) = rows.iter_mut().rev().find_map(|row| match row {
            Row::Outcome { turn, goes_on, .. } if *turn == last.id => Some(goes_on),
            _ => None,
        })
    {
        *outcome = true;
    }
    rows.extend(sending.iter().copied().map(Row::Sending));
    rows
}

fn turn_rows(
    rows: &mut Vec<Row>,
    waiting: &mut Vec<Row>,
    group: &Group<'_>,
    conversation: &ByTurn<'_>,
    folds: &Folds,
) {
    let answer = group.last_answer().map(|entry| &entry.id);
    push(
        rows,
        conversation.runs(group),
        0,
        answer,
        conversation,
        folds,
    );
    let waits = |request: &RequestContent| request.is_waiting();
    let requests = group.entries.iter();
    waiting.extend(
        requests
            .filter(|entry| entry.request().is_some_and(waits))
            .map(|entry| Row::Request {
                id: entry.id.clone(),
                open: false,
            }),
    );

    let Some(turn) = group.turn else {
        return;
    };
    if group.running {
        rows.push(Row::Running(turn.id.clone()));
        return;
    }
    let files = conversation.changed_files(group);
    if !files.is_empty() {
        rows.push(Row::Files {
            turn: turn.id.clone(),
            files: files.into(),
        });
    }
    if turn.outcome != TurnOutcome::Completed {
        rows.push(Row::Outcome {
            turn: turn.id.clone(),
            goes_on: false,
            marker: group.end_marker().map(|entry| entry.id.clone()),
        });
    }
}

/// Moves `runs` to `rows`, a subagent's own under it while it is open.
fn push(
    rows: &mut Vec<Row>,
    runs: Vec<Run<'_>>,
    depth: u8,
    answer: Option<&EntryId>,
    conversation: &ByTurn<'_>,
    folds: &Folds,
) {
    for run in runs {
        let first = run.entries[0];
        let id = first.id.clone();
        match &first.content {
            // A subagent's is the call's own input.
            EntryContent::User(_) if depth > 0 => {}
            EntryContent::User(_) => rows.push(Row::User(id)),
            EntryContent::Answer { .. } => rows.push(Row::Answer {
                last: Some(&id) == answer,
                id,
                depth,
            }),
            EntryContent::Thought { .. } | EntryContent::Tool(_) | EntryContent::Todo(_) => {
                let fold = Fold::Step(id.clone());
                let open = folds.open(&fold, false);
                let subagent = matches!(
                    &first.content,
                    EntryContent::Tool(tool) if tool.category == ToolCategory::Subagent
                );
                rows.push(Row::Step {
                    entries: run.entries.iter().map(|entry| entry.id.clone()).collect(),
                    depth,
                    open,
                    at_work: run.at_work,
                    told: subagent && conversation.under(&id).is_some(),
                });
                if folds.has_rows(&fold, open) {
                    let own = conversation.runs_under(&id);
                    push(
                        rows,
                        own,
                        depth.saturating_add(1),
                        None,
                        conversation,
                        folds,
                    );
                }
            }
            EntryContent::Request(_) => rows.push(Row::Request {
                open: folds.open(&Fold::Step(id.clone()), false),
                id,
            }),
            EntryContent::Marker(_) => rows.push(Row::Marker(id)),
            EntryContent::Unknown { .. } => rows.push(Row::Unknown(id)),
        }
    }
}

/// Where `new` differs from `old`: the range of `old` to replace, and with how many rows.
pub(super) fn difference(old: &[Row], new: &[Row]) -> Option<(std::ops::Range<usize>, usize)> {
    let start = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    if start == old.len() && start == new.len() {
        return None;
    }
    let end = old[start..]
        .iter()
        .rev()
        .zip(new[start..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    Some((start..old.len() - end, new.len() - end - start))
}

#[cfg(all(test, feature = "test-support"))]
mod tests {
    // Not `super::*`: GPUI's own `test` attribute would shadow the standard one.
    use super::{Row, difference, rows};
    use crate::app::chat::folds::{Fold, Folds};
    use crate::app::chat::sample::{Sample, permission};
    use condr_client::chat::ChatModel;
    use condr_core::chat::{
        EntryContent, EntryId, EntryStatus, Marker, MarkerKind, MessageId, Origin, RequestOutcome,
        RequestState, Sender, SenderKind, ToolCategory, ToolDiff, TurnOutcome,
    };
    use condr_core::{GitChangeStatus, GitDiffStat};

    fn model(sample: &Sample) -> ChatModel {
        let mut model = ChatModel::default();
        model.apply(sample.update()).expect("a whole update");
        model
    }

    /// The rows in short: a letter for what each is, and the Entries it stands for.
    fn shape(sample: &Sample, folds: &Folds) -> Vec<String> {
        rows(&model(sample), folds, None, &[])
            .iter()
            .map(|row| {
                let ids: Vec<&str> = row.entries().iter().map(EntryId::as_str).collect();
                let open = |open: bool| if open { " open" } else { "" };
                match row {
                    Row::User(_) => format!("user {}", ids[0]),
                    Row::Answer { depth, last, .. } => {
                        format!(
                            "answer {} {depth}{}",
                            ids[0],
                            if *last { " last" } else { "" }
                        )
                    }
                    Row::Step {
                        depth,
                        open: is,
                        at_work,
                        told,
                        ..
                    } => format!(
                        "step {} {depth}{}{}{}",
                        ids.join("+"),
                        open(*is),
                        if *at_work { " at work" } else { "" },
                        if *told { " told" } else { "" }
                    ),
                    Row::Request { open: is, .. } => format!("request {}{}", ids[0], open(*is)),
                    Row::Files { files, .. } => format!("files {}", files.len()),
                    Row::Outcome {
                        goes_on, marker, ..
                    } => {
                        let by = marker.as_ref().map(|id| format!(" by {id}"));
                        let goes_on = if *goes_on { " goes on" } else { "" };
                        format!("outcome{goes_on}{}", by.unwrap_or_default())
                    }
                    Row::Running(_) => "running".into(),
                    other => format!("{other:?}"),
                }
            })
            .collect()
    }

    fn change(path: &str, added: u32) -> ToolDiff {
        ToolDiff {
            path: path.into(),
            old_path: None,
            status: GitChangeStatus::Modified,
            stat: GitDiffStat { added, deleted: 0 },
            hunks: Vec::new(),
        }
    }

    fn marker(kind: MarkerKind) -> EntryContent {
        EntryContent::Marker(Marker {
            kind,
            text: "acceptEdits".into(),
            by: Some(Sender {
                kind: SenderKind::Agent,
                name: Some("dev-1".into()),
                origin: Origin::Cli,
            }),
        })
    }

    /// e1 user, e2 thought, e3 read, e4 read, e5 edit, e6 run, e7 answer.
    fn work(outcome: TurnOutcome) -> Sample {
        let mut sample = Sample::new();
        sample.turn(outcome, 192);
        sample.user("fix it");
        sample.thought("where is it");
        sample.tool(ToolCategory::Read, "a.rs", |_| {});
        sample.tool(ToolCategory::Read, "b.rs", |_| {});
        sample.tool(ToolCategory::Edit, "a.rs", |tool| {
            tool.diffs = vec![change("a.rs", 2)]
        });
        sample.tool(ToolCategory::Run, "cargo test", |_| {});
        if outcome == TurnOutcome::Completed {
            sample.answer("done");
        }
        sample
    }

    #[test]
    fn what_was_done_between_two_answers_shares_a_row_and_an_edit_has_its_own() {
        let mut sample = work(TurnOutcome::Running);
        let before = ["user e1", "step e2+e3+e4 0", "step e5 0"];
        let shown = shape(&sample, &Folds::default());
        assert_eq!(shown[..3], before);
        assert_eq!(shown[3..], ["step e6 0 at work", "running"]);

        sample.thought("they fail");
        sample.tool(ToolCategory::Run, "cargo test -- one", |_| {});
        let shown = shape(&sample, &Folds::default());
        assert_eq!(shown[3..], ["step e6+e7+e8 0 at work", "running"]);
        sample.answer("One fails.");
        let shown = shape(&sample, &Folds::default());
        assert_eq!(shown[3..], ["step e6+e7+e8 0", "answer e9 0", "running"]);
        assert_eq!(shown[..3], before);
    }

    #[test]
    fn an_ended_turn_stays_as_it_was_and_adds_up_the_files_it_changed() {
        let mut running = work(TurnOutcome::Running);
        running.answer("done");
        let steps = ["step e2+e3+e4 0", "step e5 0", "step e6 0"];
        let mut shown = shape(&running, &Folds::default());
        assert_eq!(shown.pop().unwrap(), "running");
        assert_eq!(shown[1..], [&steps[..], &["answer e7 0"]].concat());

        let mut sample = work(TurnOutcome::Completed);
        let shown = shape(&sample, &Folds::default());
        assert_eq!(shown[1..4], steps);
        assert_eq!(shown[4..], ["answer e7 0 last", "files 1"]);

        // The same file twice is one file; an edit that failed changed none.
        sample.tool(ToolCategory::Edit, "a.rs", |tool| {
            tool.diffs = vec![change("a.rs", 3)]
        });
        sample
            .tool(ToolCategory::Edit, "c.rs", |tool| {
                tool.diffs = vec![change("c.rs", 9)]
            })
            .status = EntryStatus::Failed;
        let rows = rows(&model(&sample), &Folds::default(), None, &[]);
        let Some(Row::Files { files, .. }) = rows.last() else {
            panic!("the files are last, not {:?}", rows.last());
        };
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].stat.added, 5);
    }

    #[test]
    fn the_last_turn_can_go_on_where_it_was_cut_short() {
        let mut sample = work(TurnOutcome::Interrupted);
        sample.push(marker(MarkerKind::Interrupted));
        let shown = shape(&sample, &Folds::default());
        assert_eq!(shown.last().unwrap(), "outcome by e7", "who it was");

        let mut sample = work(TurnOutcome::Failed);
        assert!(shape(&sample, &Folds::default()).ends_with(&["outcome goes on".into()]));
        // What is no message leaves it the last Turn.
        sample.push(marker(MarkerKind::ModeChanged)).turn = None;
        let shown = shape(&sample, &Folds::default());
        assert_eq!(shown[shown.len() - 2], "outcome goes on");

        let goes_on = |rows: Vec<Row>| {
            rows.iter()
                .any(|row| matches!(row, Row::Outcome { goes_on: true, .. }))
        };
        let sending = [MessageId::from_u128(9)];
        assert!(!goes_on(rows(
            &model(&sample),
            &Folds::default(),
            None,
            &sending
        )));
        // One its Agent has not begun a Turn on yet.
        sample.user("go on").turn = None;
        assert!(!goes_on(rows(
            &model(&sample),
            &Folds::default(),
            None,
            &[]
        )));
        sample.turn(TurnOutcome::Running, 0);
        assert!(!goes_on(rows(
            &model(&sample),
            &Folds::default(),
            None,
            &[]
        )));
    }

    #[test]
    fn a_waiting_request_stands_at_the_end_and_an_allowed_one_leaves_no_row() {
        let mut sample = work(TurnOutcome::Running);
        let call = Some(EntryId::new("e6"));
        let waiting = sample
            .request(permission("cargo test", "cargo test", call))
            .id
            .clone();
        // Another call's output comes in after it was asked.
        sample.tool(ToolCategory::Run, "sleep 9", |_| {});
        let shown = shape(&sample, &Folds::default());
        assert_eq!(
            shown[shown.len() - 2..],
            ["running".to_owned(), format!("request {waiting}")],
            "and how long the Turn has been stays"
        );

        let answered = |by: Option<Sender>| RequestState::Answered {
            outcome: RequestOutcome::Allowed,
            by,
            text: String::new(),
        };
        let mut answer = |state| {
            let entry = sample
                .entries
                .iter_mut()
                .find(|entry| entry.id == waiting)
                .expect("the Request");
            if let condr_core::chat::EntryContent::Request(request) = &mut entry.content {
                request.state = state;
            }
            sample.state.requests.clear();
            shape(&sample, &Folds::default())
        };
        let told = |rows: &[String]| rows.iter().any(|row| row.starts_with("request"));
        let shown = answer(answered(None));
        assert!(!told(&shown), "its step says it all");
        assert_eq!(
            shown[shown.len() - 2..],
            ["step e6+e8 0 at work", "running"],
            "and it parts no steps"
        );
        let agent = Sender {
            kind: SenderKind::Agent,
            name: Some("dev-1".into()),
            origin: condr_core::chat::Origin::Cli,
        };
        let shown = answer(answered(Some(agent)));
        assert!(told(&shown), "someone else's is told");
        assert!(told(&answer(RequestState::Withdrawn)));
    }

    #[test]
    fn a_subagents_entries_stand_under_its_call_and_what_it_asks_at_the_end() {
        let mut sample = Sample::new();
        sample.turn(TurnOutcome::Running, 0);
        sample.user("look around");
        let call = sample
            .tool(ToolCategory::Subagent, "explore", |_| {})
            .id
            .clone();
        sample.tool(ToolCategory::Search, "grep", |_| {}).parent = Some(call.clone());
        assert_eq!(
            shape(&sample, &Folds::default()),
            ["user e1", "step e2 0 at work told", "running"]
        );
        let mut folds = Folds::default();
        folds.set(Fold::Step(call.clone()), true);
        assert_eq!(
            shape(&sample, &folds),
            [
                "user e1",
                "step e2 0 open at work told",
                "step e3 1",
                "running"
            ]
        );
        sample.request(permission("ls", "ls", None)).parent = Some(call);
        assert_eq!(
            shape(&sample, &Folds::default()),
            ["user e1", "step e2 0 at work told", "running", "request e4"],
            "it is asked even with the call closed"
        );
    }

    #[test]
    fn only_the_rows_that_differ_are_replaced() {
        let mut sample = work(TurnOutcome::Running);
        let old = rows(&model(&sample), &Folds::default(), None, &[]);
        assert_eq!(difference(&old, &old), None);
        sample.tool(ToolCategory::Run, "ls", |_| {});
        let new = rows(&model(&sample), &Folds::default(), None, &[]);
        // The new step joins the one that was at work.
        assert_eq!(difference(&old, &new), Some((3..4, 1)));
    }
}
