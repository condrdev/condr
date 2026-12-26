//! The messages sent to a Chat, and who sent them.

use super::EntryId;
use relative_path::RelativePathBuf;
use serde::Serialize;

/// A message's id: a UUID its sender makes, given to the CLI as it is, so that sending it
/// again queues it once and the CLI's record tells whether it arrived.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct MessageId(uuid::Uuid);

impl MessageId {
    pub const fn from_bytes(bytes: [u8; 16]) -> Self {
        Self(uuid::Uuid::from_bytes(bytes))
    }

    pub const fn as_bytes(&self) -> &[u8; 16] {
        self.0.as_bytes()
    }

    pub const fn from_uuid(id: uuid::Uuid) -> Self {
        Self(id)
    }

    /// The id whose 128 bits are `value`, for tests and fixtures.
    pub const fn from_u128(value: u128) -> Self {
        Self(uuid::Uuid::from_u128(value))
    }
}

impl std::fmt::Display for MessageId {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.hyphenated().fmt(formatter)
    }
}

impl std::str::FromStr for MessageId {
    type Err = uuid::Error;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        text.parse().map(Self)
    }
}

/// A piece of a message. Each adapter writes it as its CLI reads it, images first.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MessagePart {
    Text(String),
    /// A file or folder of the Workspace named with `@`, relative to its Root Directory.
    Reference {
        path: RelativePathBuf,
        folder: bool,
    },
    /// Any other file of the Server's machine, by its absolute path as that machine
    /// writes it.
    File(String),
    Image(ChatImage),
}

/// An image in a message or a tool's output, by the id a Stream fetches it with.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChatImage {
    pub id: String,
    /// `image/png` and the like.
    pub mime: String,
    /// The file's own name, when it had one.
    pub name: Option<String>,
    pub bytes: u64,
}

/// `parts` in one plain text, as a title, a summary or a copy shows them.
pub fn plain_text(parts: &[MessagePart]) -> String {
    let mut text = String::new();
    for part in parts {
        match part {
            MessagePart::Text(part) => text.push_str(part),
            MessagePart::Reference { path, .. } => {
                text.push('@');
                text.push_str(path.as_str());
            }
            MessagePart::File(path) => text.push_str(path),
            MessagePart::Image(_) => {}
        }
    }
    text
}

/// The user's message as an Entry holds it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct UserMessage {
    /// `None` for one the record gives no id, such as one typed in a terminal.
    pub id: Option<MessageId>,
    /// `None` when Condr has no record of who sent it.
    pub sender: Option<Sender>,
    pub parts: Vec<MessagePart>,
    /// It joined the Turn under way.
    pub steered: bool,
    /// Whether it reached the Agent cannot be told; it can be sent again.
    pub unconfirmed: bool,
}

/// Who sent a message or answered a Request: a record, not a permission.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Sender {
    pub kind: SenderKind,
    /// The name it had then.
    pub name: Option<String>,
    pub origin: Origin,
}

impl Sender {
    /// The user, in one of the apps or a terminal of their own.
    pub const fn user(origin: Origin) -> Self {
        Self {
            kind: SenderKind::User,
            name: None,
            origin,
        }
    }

    /// Whether its messages go without a label: the user's own from the desktop or a phone.
    pub fn is_user_in_app(&self) -> bool {
        self.kind == SenderKind::User && matches!(self.origin, Origin::Desktop | Origin::Phone)
    }
}

/// Unknown values decode to `Unknown`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SenderKind {
    User,
    /// An Agent in a Pane.
    Agent,
    TeamMember,
    /// Condr itself, asking an Agent to go on.
    Condr,
    Unknown,
}

/// Where a message or an answer came from. Unknown values decode to `Unknown`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    Desktop,
    Phone,
    /// The `condr` command.
    Cli,
    /// The Server itself: a Team's message, a Task's first one.
    Server,
    Unknown,
}

/// A message the Server holds until the Agent's current Turn ends, as Clients see it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct QueuedMessage {
    pub id: MessageId,
    pub sender: Sender,
    /// Cut to `SHOWN_QUEUED_TEXT_BYTES` of text, which `cut` says.
    pub parts: Vec<MessagePart>,
    pub cut: bool,
    /// Milliseconds since the Unix epoch.
    pub queued_at: u64,
    /// One the Server carries out or the Agent runs as a command, which never steers.
    pub command: bool,
    /// The message whose place it takes, by its Entry: that and all after it go with it.
    pub replaces: Option<EntryId>,
}
