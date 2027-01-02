//! What a Chat is now, apart from its Entries.

use super::{EntryId, MessagePart, QueuedMessage, TodoItem, TurnId};
use crate::{ChatProtocol, ChatSpec, PaneId};
use serde::Serialize;

/// The speed every model has.
pub const STANDARD_SPEED: &str = "standard";
/// Fast mode's, whatever its Agent calls it.
pub const FAST_SPEED: &str = "fast";

/// The part that changes often.
#[derive(Clone, Debug, PartialEq)]
pub struct ChatState {
    pub phase: ChatPhase,
    /// No message was sent yet, so its Agent may still be changed.
    pub empty: bool,
    pub history: ChatHistory,
    /// The Turn under way.
    pub turn: Option<TurnId>,
    /// The Requests that wait, oldest first, by their Entries' ids.
    pub requests: Vec<EntryId>,
    /// What the CLI reports it uses, by id among the offer's choices.
    pub mode: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// [`STANDARD_SPEED`] or one of the model's speeds.
    pub speed: Option<String>,
    pub ultracode: bool,
    pub context: Option<ContextUse>,
    pub todo: Vec<TodoItem>,
    pub subagents: Vec<RunningStep>,
    /// What it left running, a dev server or a watch, which outlasts its Turn (ADR 0121).
    pub background: Vec<RunningStep>,
    /// There is something to interrupt: a Turn, a message its CLI has not begun on, or a
    /// subagent that outlasts its Turn.
    pub working: bool,
    /// The message its CLI expects next, while nothing is under way; empty is none. It is sent
    /// only once a person has taken it.
    pub suggestion: Vec<MessagePart>,
}

impl Default for ChatState {
    fn default() -> Self {
        Self {
            phase: ChatPhase::Stopped,
            empty: true,
            history: ChatHistory::Whole,
            turn: None,
            requests: Vec::new(),
            mode: None,
            model: None,
            effort: None,
            speed: None,
            ultracode: false,
            context: None,
            todo: Vec::new(),
            subagents: Vec::new(),
            background: Vec::new(),
            working: false,
            suggestion: Vec::new(),
        }
    }
}

/// Its process. Unknown values decode to `Stopped`.
#[derive(Clone, Debug, PartialEq)]
pub enum ChatPhase {
    /// None runs; the next message starts one.
    Stopped,
    Starting,
    Ready,
    /// None can run until the problem is dealt with.
    Problem(ChatProblem),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChatProblem {
    pub kind: ChatProblemKind,
    /// As the CLI or the system says it; may be empty.
    pub message: String,
    /// `TooOld`: the version needed, and the one here.
    pub needed: Option<String>,
    pub found: Option<String>,
    /// `HeldElsewhere`: the Pane that has the conversation, when it is one of Condr's.
    pub pane: Option<PaneId>,
}

impl ChatProblem {
    pub fn new(kind: ChatProblemKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            needed: None,
            found: None,
            pane: None,
        }
    }
}

/// Unknown values decode to `StartFailed`, whose message says it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChatProblemKind {
    /// Its folder is one the CLI was never told to trust.
    FolderNotTrusted,
    NotInstalled,
    NotSignedIn,
    TooOld,
    /// It did not start, or did not answer in time.
    StartFailed,
    /// Another process has the conversation.
    HeldElsewhere,
    /// The CLI no longer has the conversation.
    ConversationGone,
    /// A handover to the Chat stopped halfway.
    HandoverFailed,
}

impl ChatProblemKind {
    /// Shown in place of the whole Chat: nothing can be said to its Agent before that is
    /// settled.
    pub const fn fills_page(self) -> bool {
        matches!(
            self,
            Self::FolderNotTrusted | Self::NotInstalled | Self::NotSignedIn | Self::TooOld
        )
    }

    /// Whether a message can still go somewhere: not to a conversation that is gone, held by
    /// another process, or stuck between a terminal and a Chat.
    pub const fn can_write(self) -> bool {
        !matches!(
            self,
            Self::HeldElsewhere | Self::ConversationGone | Self::HandoverFailed
        )
    }
}

/// What of the conversation can be read. Unknown values decode to `Whole`.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ChatHistory {
    Loading,
    /// The first Entry the Server has is the conversation's first.
    Whole,
    /// Older Entries were let go to stay within `MAX_CHAT_BYTES`.
    Dropped,
    /// Earlier messages cannot be shown, and why.
    Unreadable(String),
}

/// How much of the model's context the conversation takes, in tokens.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ContextUse {
    pub used: u64,
    pub total: u64,
}

/// A subagent or a background task at work.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RunningStep {
    /// The tool call that started it. One whose call no one told of has an id no Entry has.
    pub entry: EntryId,
    pub title: String,
    /// Someone is stopping it, which its CLI has not confirmed.
    pub stopping: bool,
}

impl RunningStep {
    pub fn new(entry: EntryId, title: impl Into<String>) -> Self {
        Self {
            entry,
            title: title.into(),
            stopping: false,
        }
    }
}

/// The messages waiting, front first, and why they do not go.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChatQueue {
    pub messages: Vec<QueuedMessage>,
    pub paused: Option<PauseReason>,
}

/// Unknown values decode to `Interrupted`: the queue waits all the same.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PauseReason {
    Interrupted,
    TurnFailed,
    ProcessLost,
    ServerRestarted,
}

/// What its Agent offers, which comes with the handshake and seldom changes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ChatOffer {
    pub abilities: ChatAbilities,
    pub modes: Vec<ChatChoice>,
    pub models: Vec<ChatModel>,
    /// What `/` lists, without the slash.
    pub commands: Vec<ChatCommand>,
}

/// A Client reads these and never the Agent's name.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ChatAbilities {
    /// A message can join the Turn under way.
    pub steer: bool,
    /// The conversation can be compacted on request.
    pub compact: bool,
    /// The conversation can go on in a terminal.
    pub hand_over: bool,
    /// It can go back to before a message, which is then sent anew.
    pub edit: bool,
    /// One from before the conversation was compacted too.
    pub edit_compacted: bool,
    /// Another conversation can branch off from it.
    pub fork: bool,
    /// Ultracode can be switched with the model in use.
    pub ultracode: bool,
    /// One of its subagents or background tasks can be stopped alone.
    pub stop_steps: bool,
}

impl ChatAbilities {
    /// What `chat` can do whatever its CLI says; its adapter adds the rest.
    pub const fn of(chat: &ChatSpec) -> Self {
        // The Agent Client Protocol has no word for either.
        let own = !matches!(chat.protocol, ChatProtocol::Acp(_));
        Self {
            steer: false,
            compact: false,
            hand_over: chat.hands_over,
            edit: own,
            // Claude Code reads only what follows the last compaction when it starts again.
            edit_compacted: matches!(chat.protocol, ChatProtocol::AppServer),
            fork: own,
            // Whether the model has it is Claude Code's to say.
            ultracode: matches!(chat.protocol, ChatProtocol::StreamJson),
            stop_steps: own,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChatChoice {
    pub id: String,
    pub label: String,
    pub description: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChatModel {
    pub id: String,
    pub label: String,
    pub description: Option<String>,
    /// The efforts it takes, lowest first; empty where it has none.
    pub efforts: Vec<ChatChoice>,
    /// The speeds it has beside [`STANDARD_SPEED`].
    pub speeds: Vec<ChatChoice>,
    pub takes_images: bool,
}

impl ChatModel {
    /// Fast mode, where the model has it.
    pub fn fast(&self) -> Option<&ChatChoice> {
        self.speeds.iter().find(|speed| speed.id == FAST_SPEED)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChatCommand {
    pub name: String,
    pub description: Option<String>,
    /// What follows it, such as `[instructions]`.
    pub hint: Option<String>,
}
