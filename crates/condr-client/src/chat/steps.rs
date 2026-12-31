//! What the steps in a row come to (ADR 0115): the same on a desktop and a phone, each of
//! which has its own words for it.

use super::ChatModel;
use condr_core::chat::{
    ChatImage, Entry, EntryContent, EntryStatus, RequestKind, ToolCall, ToolCategory,
};

/// How a row is told in its one line.
#[derive(Debug, PartialEq)]
pub enum StepsLine<'a> {
    /// The only one there is to tell of, thoughts aside.
    Step(&'a Entry),
    Group {
        /// Whose mark the line has.
        first: &'a Entry,
        /// What the Agent says the command at work is for, which stands for the counts.
        purpose: Option<&'a str>,
        /// Each sort once, in the order they came.
        counts: Vec<(StepSort<'a>, usize)>,
        failed: usize,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StepSort<'a> {
    Thought,
    Todo,
    Run,
    Read,
    Search,
    Fetch,
    /// Any other tool, by its name.
    Call(&'a str),
}

/// What tells of the steps `entries` of one row, while the Agent is `at_work` on them or after.
pub fn steps_line<'a>(entries: &[&'a Entry], at_work: bool) -> Option<StepsLine<'a>> {
    let mut telling = entries.to_vec();
    telling.retain(|entry| !matches!(entry.content, EntryContent::Thought { .. }));
    if telling.is_empty() {
        telling = entries.to_vec();
    }
    let first = *telling.first()?;
    let alone = telling.len() == 1;
    let counted = at_work && shares_row(first) && as_tool(first).is_some();
    if alone && !counted {
        return Some(StepsLine::Step(first));
    }
    Some(StepsLine::Group {
        first,
        purpose: purpose(first).filter(|_| alone),
        counts: counts(&telling),
        failed: telling
            .iter()
            .filter(|entry| entry.status == EntryStatus::Failed)
            .count(),
    })
}

/// What the mark of a row says: what most wants a look among its steps, thoughts included. A
/// failed one is counted beside it, since the Agent went on.
pub fn steps_status(entries: &[&Entry]) -> EntryStatus {
    [
        EntryStatus::Running,
        EntryStatus::Unknown,
        EntryStatus::Interrupted,
    ]
    .into_iter()
    .find(|status| entries.iter().any(|entry| entry.status == *status))
    .unwrap_or(EntryStatus::Completed)
}

/// The images the steps of a row gave, in their order. One without a name of its own goes by
/// the file that was read, or by its tool.
pub fn steps_images(entries: &[&Entry]) -> Vec<ChatImage> {
    let tools = entries.iter().filter_map(|entry| as_tool(entry));
    let named = |tool: &ToolCall, image: &ChatImage| {
        let name = match tool.category {
            ToolCategory::Read => tool.title.trim().rsplit(['/', '\\']).next(),
            _ => Some(&*tool.name),
        };
        let name = name.filter(|name| !name.is_empty()).map(str::to_owned);
        ChatImage {
            name: image.name.clone().or(name),
            ..image.clone()
        }
    };
    tools
        .flat_map(|tool| tool.images.iter().map(move |image| named(tool, image)))
        .collect()
}

/// Whether it shares a row with its neighbours, which an edit and a subagent do not.
pub fn shares_row(entry: &Entry) -> bool {
    match &entry.content {
        EntryContent::Thought { .. } | EntryContent::Todo(_) => true,
        EntryContent::Tool(tool) => {
            !matches!(tool.category, ToolCategory::Edit | ToolCategory::Subagent)
        }
        _ => false,
    }
}

pub fn as_tool(entry: &Entry) -> Option<&ToolCall> {
    match &entry.content {
        EntryContent::Tool(tool) => Some(tool),
        _ => None,
    }
}

/// The command a tool ran, else what stands for it.
pub fn command(tool: &ToolCall) -> &str {
    if tool.input.trim().is_empty() {
        &tool.title
    } else {
        &tool.input
    }
}

impl ChatModel {
    /// The step the Agent is at in a row it is at work on, or was at last; a subagent's own
    /// for the row of a subagent. None for an edit, whose line has the file.
    pub fn present_step<'a>(&'a self, entries: &[&'a Entry]) -> Option<&'a Entry> {
        let running = |entry: &&Entry| entry.status == EntryStatus::Running;
        let tools = || {
            let entries = entries.iter().rev().copied();
            entries.filter(|entry| as_tool(entry).is_some())
        };
        let entry = tools().find(running).or_else(|| tools().next())?;
        match as_tool(entry)?.category {
            ToolCategory::Edit => None,
            ToolCategory::Subagent => self
                .entries()
                .iter()
                .rev()
                .find(|own| own.parent.as_ref() == Some(&entry.id) && as_tool(own).is_some()),
            _ => Some(entry),
        }
    }

    /// Whether the Agent waits for an answer about this step.
    pub fn waits(&self, step: &Entry) -> bool {
        let mut requests = self.state().requests.iter();
        requests.any(|id| {
            let request = self.entry(id).and_then(Entry::request);
            request.is_some_and(|request| {
                matches!(
                    &request.kind,
                    RequestKind::Permission { call: Some(call), .. } if *call == step.id
                )
            })
        })
    }
}

/// What the Agent says a command is for, when it said more than the command.
fn purpose(entry: &Entry) -> Option<&str> {
    let tool = as_tool(entry).filter(|tool| tool.category == ToolCategory::Run)?;
    let title = tool.title.trim();
    let told = title.trim_end_matches('…');
    (!told.is_empty() && !tool.input.contains(told)).then_some(title)
}

fn counts<'a>(entries: &[&'a Entry]) -> Vec<(StepSort<'a>, usize)> {
    let mut counts: Vec<(StepSort, usize)> = Vec::new();
    for entry in entries {
        let sort = match &entry.content {
            EntryContent::Thought { .. } => StepSort::Thought,
            EntryContent::Todo(_) => StepSort::Todo,
            EntryContent::Tool(tool) => match tool.category {
                ToolCategory::Run => StepSort::Run,
                ToolCategory::Read => StepSort::Read,
                ToolCategory::Search => StepSort::Search,
                ToolCategory::Fetch => StepSort::Fetch,
                _ => StepSort::Call(&tool.name),
            },
            _ => continue,
        };
        match counts.iter_mut().find(|(known, _)| *known == sort) {
            Some((_, count)) => *count += 1,
            None => counts.push((sort, 1)),
        }
    }
    counts
}
