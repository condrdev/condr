//! What a Chat needs across a restart and no agent CLI records (ADR 0115), as the Server's
//! store keeps it.

use condr_core::ProcessIdentity;
use condr_core::chat::{EntryId, MessageId, MessagePart, Sender, Until};

/// A Chat's own row.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct ChatRow {
    /// Its process, which a Server that crashes leaves behind.
    pub(crate) process: Option<ProcessIdentity>,
    pub(crate) turn: TurnRow,
    /// Why the last Turn failed, while nothing has gone on with it.
    pub(crate) failure: Option<String>,
}

/// The Turn under way, and the message that began it.
pub(crate) type TurnRow = Option<(String, Option<MessageId>)>;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct MessageRow {
    pub(crate) state: MessageState,
    pub(crate) position: i64,
    pub(crate) queued_at: u64,
    pub(crate) sender: Sender,
    /// `None` once it is delivered.
    pub(crate) parts: Option<Vec<MessagePart>>,
    /// Until then too.
    pub(crate) replaces: Option<Replaces>,
}

/// The message whose place another takes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Replaces {
    pub(crate) entry: EntryId,
    /// What stays of the conversation, whose `next` that message began; `None` where nothing
    /// does.
    pub(crate) until: Option<Until>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum MessageState {
    Queued,
    /// Given to the process, its Turn not over yet.
    Sent,
    Delivered,
    Unconfirmed,
}

/// Everything the store has of one Chat.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct StoredChat {
    pub(crate) row: ChatRow,
    pub(crate) messages: Vec<(MessageId, MessageRow)>,
    pub(crate) answers: Vec<(EntryId, Sender)>,
}

/// Told whether a row is on the disk, off every lock but on the store's own thread.
#[cfg(feature = "store")]
pub(crate) type Written = Box<dyn FnOnce(bool) + Send>;
