//! How a watch of a Chat moves its Client from one state to the next.

use super::{ChatOffer, ChatQueue, ChatState, Entry, EntryId, Turn};

/// How far a Client has seen: `revision` counts the changes since the Server last read the
/// conversation, and `epoch` names that reading. A position of another epoch is void.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ChatPosition {
    pub epoch: u64,
    pub revision: u64,
}

/// One Reply of a watch: what changed up to `position`, made from the Server's present
/// state, so a slow Client misses steps and never text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChatUpdate {
    pub position: ChatPosition,
    /// The Client drops every Turn and Entry it had: `turns` and `changes` are what it has
    /// now, and older Entries are asked for by page.
    pub replace: bool,
    /// Whether the Client is now at the Server's present state. One update carries only so
    /// many bytes, and the next follows at once.
    pub caught_up: bool,
    pub state: Option<Box<ChatState>>,
    pub queue: Option<ChatQueue>,
    pub offer: Option<Box<ChatOffer>>,
    pub turns: Vec<Turn>,
    pub changes: Vec<EntryChange>,
    /// Whether the Server has Entries before the first of `changes`; set with `replace`.
    pub earlier: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum EntryChange {
    /// The Entry as it is now, in place of the one with its id or by its order.
    Put(Box<Entry>),
    /// More of its growing text, from the byte `at` on. A Client that has more than `at`
    /// lets the rest go first; one that has less has missed some, and opens its watch
    /// again.
    Append { id: EntryId, at: u64, text: String },
}
