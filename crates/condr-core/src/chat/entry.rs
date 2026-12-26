//! A Chat's Entries, and the Turns they belong to.

use super::{ChatImage, MessageId, RequestContent, Sender, UserMessage};
use crate::{DiffHunk, GitChangeStatus, GitDiffStat};
use serde::Serialize;

macro_rules! text_id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
        pub struct $name(String);

        impl $name {
            pub fn new(id: impl Into<String>) -> Self {
                Self(id.into())
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str(&self.0)
            }
        }
    };
}

text_id!(
    /// An Entry's id: the CLI's own for that item where it has one, else its adapter's, so an
    /// Entry read again from the record keeps it. A Request is answered by its Entry's id.
    EntryId
);
text_id!(
    /// A Turn's id: the CLI's own, else the id of the message that began it, else its
    /// adapter's.
    TurnId
);

/// One item of a Chat. `summary` says it in a line of plain text, which is all a Client that
/// does not know the content's kind can show.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: EntryId,
    /// Its place in the Chat, lowest first, which the Server gives it. It never changes, and
    /// is unique within the Chat.
    pub order: i64,
    /// `None` for what belongs to no Turn, such as a compaction between two.
    pub turn: Option<TurnId>,
    /// The subagent tool call it is part of.
    pub parent: Option<EntryId>,
    /// When it began, in milliseconds since the Unix epoch; `None` where the record does not
    /// say. `ended_at` is `None` too while it runs.
    pub at: Option<u64>,
    pub ended_at: Option<u64>,
    pub status: EntryStatus,
    pub summary: String,
    /// How many bytes its content had before it was cut.
    pub cut: Option<u64>,
    pub content: EntryContent,
}

/// Unknown values decode to `Unknown`, which is never shown as success.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EntryStatus {
    Running,
    Completed,
    Failed,
    /// Cut off by an interrupt or a denied permission.
    Interrupted,
    Unknown,
}

#[derive(Clone, Debug, PartialEq)]
pub enum EntryContent {
    User(UserMessage),
    /// Markdown.
    Answer {
        text: String,
    },
    Thought {
        text: String,
    },
    Tool(ToolCall),
    /// The Agent's to-do list as it was then; the present one is in `ChatState::todo`.
    Todo(Vec<TodoItem>),
    Request(RequestContent),
    Marker(Marker),
    /// One this build, or this Server's adapter, does not know: `kind` as its source names
    /// it, empty when it came from a newer Server.
    Unknown {
        kind: String,
    },
}

impl Entry {
    /// The text that grows while the Entry runs, which a watch appends to.
    pub fn growing_text(&self) -> Option<&String> {
        match &self.content {
            EntryContent::Answer { text } | EntryContent::Thought { text } => Some(text),
            EntryContent::Tool(tool) => Some(&tool.output),
            _ => None,
        }
    }

    pub fn growing_text_mut(&mut self) -> Option<&mut String> {
        match &mut self.content {
            EntryContent::Answer { text } | EntryContent::Thought { text } => Some(text),
            EntryContent::Tool(tool) => Some(&mut tool.output),
            _ => None,
        }
    }

    pub fn request(&self) -> Option<&RequestContent> {
        match &self.content {
            EntryContent::Request(request) => Some(request),
            _ => None,
        }
    }
}

/// What an Agent did with a tool. Not typed by vendor: `category` picks how it is drawn and
/// the rest is text.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolCall {
    pub category: ToolCategory,
    /// The tool's own name, as its CLI has it.
    pub name: String,
    /// What it is doing, such as the path it reads or the command's description.
    pub title: String,
    /// The whole command of a `Run`, else the arguments as the CLI gave them.
    pub input: String,
    pub output: String,
    pub diffs: Vec<ToolDiff>,
    pub images: Vec<ChatImage>,
    /// A command's, once it ended.
    pub exit_code: Option<i32>,
}

/// Unknown values decode to `Other`.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolCategory {
    Read,
    Edit,
    Run,
    Search,
    /// A page or a search on the web.
    Fetch,
    /// Its own Entries name this one as their parent.
    Subagent,
    Other,
}

/// One file a tool call changed.
#[derive(Clone, Debug, PartialEq)]
pub struct ToolDiff {
    /// `/`-separated and relative to the Chat's directory where it is inside it, else
    /// absolute as the CLI gave it.
    pub path: String,
    pub old_path: Option<String>,
    pub status: GitChangeStatus,
    pub stat: GitDiffStat,
    /// Empty when only the counts are known, or the change is not text.
    pub hunks: Vec<DiffHunk>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TodoItem {
    pub text: String,
    pub status: TodoStatus,
}

/// Unknown values decode to `Pending`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TodoStatus {
    Pending,
    Running,
    Completed,
}

/// A line of its own in the conversation.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Marker {
    pub kind: MarkerKind,
    /// What the CLI said about it, or the new mode's or effort's id or the new model's name;
    /// may be empty.
    pub text: String,
    /// Who did it, when that was anyone but the user in an app.
    pub by: Option<Sender>,
}

/// Unknown values decode to `Notice`, whose text says it all.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MarkerKind {
    Compacted,
    Interrupted,
    Failed,
    ModelChanged,
    /// The process ended between two Turns, by itself.
    ProcessLost,
    /// Something the CLI said outside the conversation.
    Notice,
    ModeChanged,
    EffortChanged,
    FolderTrusted,
}

/// What the Agent does from a message reaching it, or from starting work on its own, until
/// its CLI reports it idle.
#[derive(Clone, Debug, PartialEq)]
pub struct Turn {
    pub id: TurnId,
    /// The message that began it, and who sent that; `None` for a Turn the Agent began by
    /// itself, and `sender` alone for one Condr has no record of.
    pub message: Option<MessageId>,
    pub sender: Option<Sender>,
    pub started_at: Option<u64>,
    pub ended_at: Option<u64>,
    pub outcome: TurnOutcome,
    /// Why it failed or was lost, as the CLI says it.
    pub detail: Option<String>,
    /// It was lost because the Server stopped, not the process alone.
    pub cut_by_restart: bool,
}

/// The last of `turns`, when it did not come to its end and Retry or Continue would take it
/// further: a message in `entries` since does that by itself, a mode changed or a notice does
/// not. Both are oldest first.
pub fn goes_on<'a>(
    mut turns: impl DoubleEndedIterator<Item = &'a Turn>,
    entries: impl DoubleEndedIterator<Item = &'a Entry>,
) -> Option<&'a Turn> {
    let turn = turns.next_back()?;
    let cut = matches!(turn.outcome, TurnOutcome::Failed | TurnOutcome::Lost);
    // An Entry of another Turn came before.
    let mut since = entries.rev().take_while(|entry| entry.turn.is_none());
    (cut && !since.any(|entry| matches!(entry.content, EntryContent::User(_)))).then_some(turn)
}

/// Unknown values decode to `Unknown`, which is never shown as success.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnOutcome {
    Running,
    Completed,
    Interrupted,
    Failed,
    Lost,
    Unknown,
}
