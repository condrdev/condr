//! `ChatService`'s requests and responses (ADR 0115).

use crate::chat::{
    ChatPosition, Entry, EntryId, MessageId, MessagePart, Origin, RequestAnswer, Turn, TurnId,
};
use crate::{AgentKind, PaneId, SplitDirection, TabId, WorkspaceId};
use relative_path::RelativePathBuf;
use std::path::PathBuf;

/// Who acts, on which Chat: a record, not a permission.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChatActor {
    pub pane: PaneId,
    pub by: Caller,
}

/// Who acts, on which step at work of which Chat.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChatStepRef {
    pub pane: PaneId,
    pub entry: EntryId,
    pub by: Caller,
}

/// Where a request comes from: the app or command, and the Pane it runs in, whose Agent or
/// Team Member is then its sender.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Caller {
    pub pane: Option<PaneId>,
    pub origin: Origin,
}

impl Caller {
    pub const fn app(origin: Origin) -> Self {
        Self { pane: None, origin }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChatOpen {
    pub place: ChatPlace,
    pub agent: AgentKind,
    /// `None`: the Pane's, else the Workspace's Root Directory.
    pub directory: Option<PathBuf>,
    /// A past conversation to go on with.
    pub conversation: Option<String>,
    /// Go on with it here, whatever its own folder is.
    pub here: bool,
    pub trust_folder: bool,
    /// The name `condr agent` addresses it by.
    pub name: Option<String>,
    pub by: Caller,
}

impl ChatOpen {
    /// A new conversation, in the Pane's directory or the Workspace's.
    pub const fn new(place: ChatPlace, agent: AgentKind, by: Caller) -> Self {
        Self {
            place,
            agent,
            directory: None,
            conversation: None,
            here: false,
            trust_folder: false,
            name: None,
            by,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChatPlace {
    NewTab(WorkspaceId),
    Beside {
        pane: PaneId,
        direction: SplitDirection,
    },
    /// In the place of this Pane's idle shell, keeping the Pane.
    InsteadOf(PaneId),
}

/// Another conversation that begins as this one, in a Tab of its own.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChatFork {
    pub pane: PaneId,
    /// The last Turn it has; `None`: the last that is over.
    pub turn: Option<TurnId>,
    pub by: Caller,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChatOpened {
    pub workspace: WorkspaceId,
    pub tab: TabId,
    pub pane: PaneId,
    /// The conversation was open already, in this Pane.
    pub already_open: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ConversationOpen {
    pub agent: AgentKind,
    pub session_id: String,
    /// The folder it was listed with.
    pub folder: PathBuf,
    /// The Workspace on screen.
    pub workspace: Option<WorkspaceId>,
    pub in_terminal: bool,
    /// Go on in `workspace`'s Root Directory, its own folder being gone.
    pub here: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ConversationQuery {
    /// Those of this Workspace's folder and below; `None`: the whole Device's.
    pub workspace: Option<WorkspaceId>,
    pub agent: Option<AgentKind>,
    pub search: Option<String>,
    /// An earlier answer's `next`.
    pub after: Option<String>,
    pub limit: u32,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Conversations {
    pub conversations: Vec<PastConversation>,
    pub next: Option<String>,
    /// The Agents whose list failed, and why; the others' are here.
    pub failures: Vec<(AgentKind, String)>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PastConversation {
    pub agent: AgentKind,
    pub session_id: String,
    pub title: String,
    /// The folder it started in.
    pub folder: PathBuf,
    pub folder_missing: bool,
    pub branch: Option<String>,
    /// Milliseconds since the Unix epoch.
    pub updated_at: u64,
    /// The Pane that has it open.
    pub pane: Option<PaneId>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChatWatch {
    pub pane: PaneId,
    /// What the Client has of this Chat.
    pub position: Option<ChatPosition>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChatPageRequest {
    pub pane: PaneId,
    pub epoch: u64,
    /// The order of the first Entry the Client has.
    pub before: i64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChatPage {
    pub entries: Vec<Entry>,
    pub turns: Vec<Turn>,
    pub earlier: bool,
    /// The Server has read the conversation again since the epoch asked about, so nothing
    /// here belongs to what the Client has.
    pub void: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChatSend {
    pub pane: PaneId,
    pub id: MessageId,
    pub parts: Vec<MessagePart>,
    /// Into the Turn under way, else it queues.
    pub steer: bool,
    /// In the place of this message, by its Entry: the Agent is interrupted, and that message
    /// and all after it go. It passes the queue.
    pub replaces: Option<EntryId>,
    /// With `replaces`: end what the Agent left running.
    pub end_others: bool,
    pub by: Caller,
}

impl ChatSend {
    /// A message for the end of the queue.
    pub const fn new(pane: PaneId, id: MessageId, parts: Vec<MessagePart>, by: Caller) -> Self {
        Self {
            pane,
            id,
            parts,
            steer: false,
            replaces: None,
            end_others: false,
            by,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChatSent {
    Delivered,
    /// With `ahead` messages before it.
    Queued {
        ahead: u32,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChatMessageRef {
    pub pane: PaneId,
    pub id: MessageId,
}

/// A message as it was written.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ChatDraft {
    pub parts: Vec<MessagePart>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChatWait {
    pub pane: PaneId,
    pub id: MessageId,
    pub timeout_ms: u64,
    /// The Pane that waits, which cannot be the Chat itself.
    pub caller: Option<PaneId>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ChatWaited {
    /// The message's Turn, and its last answer.
    Ended { turn: Turn, answer: Option<String> },
    /// What blocks its Turn, whole.
    Blocked { requests: Vec<Entry> },
    /// Time ran out, the message still in the queue or its Turn going on.
    TimedOut { queued: bool },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChatRead {
    pub pane: PaneId,
    /// How many Turns, the last ones.
    pub turns: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChatTurns {
    pub turns: Vec<(Turn, Vec<Entry>)>,
    /// Older ones asked for did not fit.
    pub cut: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChatRequestQuery {
    /// `None`: every Chat's.
    pub pane: Option<PaneId>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChatRequestPartQuery {
    pub pane: PaneId,
    pub request: EntryId,
    pub offset: u64,
}

/// Bytes of a Request's wire form: [`crate::protocol::decode_chat_request`] reads the parts
/// put together.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ChatRequestPart {
    pub total: u64,
    pub data: Vec<u8>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChatAnswer {
    pub pane: PaneId,
    pub request: EntryId,
    pub answer: RequestAnswer,
    pub by: Caller,
}

/// Only what is set changes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChatChange {
    pub pane: PaneId,
    /// Only while the Chat is empty.
    pub agent: Option<AgentKind>,
    pub mode: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    pub speed: Option<String>,
    pub ultracode: Option<bool>,
    pub by: Caller,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Handover {
    pub pane: PaneId,
    pub to_chat: bool,
    /// End what else the terminal's shell runs, or what the Chat's Agent left running.
    pub end_others: bool,
}

/// Unknown values decode to `Starting`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HandoverProgress {
    Ending,
    /// The old side's CLI still holds the conversation.
    Waiting,
    Starting,
    Done,
}

/// What an Agent's CLI offers, without a Chat being open.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChatOfferQuery {
    pub agent: AgentKind,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChatFileQuery {
    pub pane: PaneId,
    pub query: String,
}

/// A file or folder of the Workspace.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChatFile {
    pub path: RelativePathBuf,
    pub folder: bool,
}
