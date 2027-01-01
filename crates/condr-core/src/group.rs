//! Group chats (ADR 0120): a Team at work in one Workspace, as its Clients see it and as its
//! Server keeps it. The Pane that holds the Members' Chats is the Session's `GroupContent`.

mod mentions;
mod wake;

use crate::chat::{MessageId, MessagePart, RequestOutcome, Sender, ToolCategory};
use crate::{AgentKind, AgentState, GitDiffStat, PaneId, Team};
pub use mentions::{Mention, Named, mentions, named_in};
use std::collections::BTreeMap;
pub use wake::{Said, Wake, read_wake, said_in, said_parts, write_wake};

/// How often Members may wake each other before the group pauses, counted from the person's
/// last message.
pub const MAX_WAKES: u32 = 50;
/// How much of what was said since it was last given anything a Member is told beside its
/// messages, in characters.
pub const MAX_BACKGROUND_CHARS: usize = 8_000;
/// Between the names of the Members at work, which are the `detail` of a group chat's Pane
/// while it is Working.
pub const NAMES_APART: &str = ", ";
/// The answer that says nothing.
pub const NO_REPLY: &str = "NO_REPLY";

/// One thing that happened in a group chat, oldest first by `id`.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupEntry {
    pub id: u64,
    /// Milliseconds since the Unix epoch.
    pub at: u64,
    pub content: GroupEntryContent,
}

#[derive(Clone, Debug, PartialEq)]
pub enum GroupEntryContent {
    Message(GroupMessage),
    Joined {
        member: String,
        role: String,
    },
    Left {
        member: String,
    },
    /// Someone answered a Member's Request, which `request` says in a line.
    Answered {
        member: String,
        request: String,
        outcome: RequestOutcome,
        by: Sender,
    },
    /// The Member had nothing to say to the person.
    Silent {
        member: String,
    },
    /// The Member's Turn came to nothing.
    Failed {
        member: String,
        detail: String,
    },
    /// Someone stopped the Member, or all of them.
    Stopped {
        member: Option<String>,
        by: Option<Sender>,
    },
    /// One of a newer Server's.
    Unknown,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GroupMessage {
    pub id: MessageId,
    /// A Member is `TeamMember`, by its name.
    pub from: Sender,
    /// The Pane of an Agent from outside the group.
    pub pane: Option<PaneId>,
    pub parts: Vec<MessagePart>,
    /// Those it woke or will: Members by name, and outside Agents as their messages name them.
    pub to: Vec<String>,
    /// What it answers.
    pub reply: Option<GroupReply>,
    /// Those of `to` it will not reach any more.
    pub undelivered: Vec<String>,
    /// What the Turn it ended changed.
    pub changed: Option<GroupChange>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GroupReply {
    pub entry: u64,
    pub author: Sender,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct GroupChange {
    pub files: u32,
    pub stat: GitDiffStat,
}

/// A message from outside the group that no Member was given yet, and that can be taken back.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupQueued {
    pub at: u64,
    pub message: GroupMessage,
}

/// Why the group gives nobody anything until someone goes on. Unknown values decode to
/// `Stopped`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GroupPause {
    /// Members woke each other [`MAX_WAKES`] times.
    Wakes,
    /// The Server restarted with something under way or waiting.
    Restarted,
    /// Someone stopped everyone while messages waited.
    Stopped,
}

/// Everything a Client shows of a group chat beside its entries.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupState {
    pub team: String,
    pub members: Vec<GroupMemberState>,
    /// The Roles more Members can have, and how many Members there may be.
    pub roles: Vec<GroupRole>,
    pub max_members: u32,
    pub queue: Vec<GroupQueued>,
    pub paused: Option<GroupPause>,
    /// The Pane whose Agent opened it.
    pub requester: Option<PaneId>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GroupRole {
    pub name: String,
    pub agent: AgentKind,
    pub description: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GroupMemberState {
    pub name: String,
    pub role: String,
    pub leader: bool,
    pub pane: PaneId,
    pub agent: AgentKind,
    pub state: AgentState,
    /// What it waits for, or why it failed.
    pub detail: Option<String>,
    /// What it does just now, none while it thinks, and since when it is at work.
    pub activity: Option<GroupActivity>,
    pub since: Option<u64>,
    /// How many messages wait for it.
    pub waiting: u32,
    /// The person waits for its answer: it has a message of theirs that it has not answered.
    pub awaited: bool,
}

/// What a Member does: a tool's title, or that it writes when `category` is `None`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GroupActivity {
    pub category: Option<ToolCategory>,
    pub title: String,
}

/// What a watch is told: the entries that are new or changed, and the state when it changed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct GroupUpdate {
    /// The Client drops every entry it had.
    pub replace: bool,
    /// With `replace`: there are entries before the first.
    pub earlier: bool,
    pub entries: Vec<GroupEntry>,
    pub state: Option<GroupState>,
}

/// What a Server keeps of a group chat beside its entries and its Members' names.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupRecord {
    /// The Team as it was when the group opened.
    pub team: Team,
    pub requester: Option<PaneId>,
    pub members: BTreeMap<PaneId, MemberRecord>,
    /// The last number each Role's Members took, never given again.
    pub numbers: BTreeMap<String, u32>,
    pub queue: Vec<GroupQueued>,
    /// What waits for the Agents from outside, by Pane.
    pub outside: BTreeMap<PaneId, Vec<u64>>,
    pub paused: Option<GroupPause>,
    pub wakes: u32,
    /// The person waits for an answer, and whether one came.
    pub asked: bool,
    pub answered: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct MemberRecord {
    /// The last entry it was told of.
    pub seen: u64,
    /// Its conversation has how the group works.
    pub briefed: bool,
    pub waiting: Vec<Waiting>,
    pub hands: Vec<Hand>,
    /// Which of the group's failures its is, until it goes on or the person does anything
    /// else here: they know of it then.
    pub failed: Option<u64>,
    /// A restart of the Server cut off the last Turn of its Chat, which the group knows.
    pub cut: bool,
}

/// A message that waits for a Member.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Waiting {
    pub entry: u64,
    /// Its author wants an answer; one that is an answer itself does not.
    pub asks: bool,
}

/// What a Member was given as one message of its Chat, and has not answered.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Hand {
    pub id: MessageId,
    pub messages: Vec<Waiting>,
    /// Its Turn came to nothing, and goes on only once someone says so.
    pub cut: bool,
}
