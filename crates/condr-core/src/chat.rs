//! What a Chat is made of (ADR 0115): its Entries and Turns, what its Agent asks, the
//! messages sent to it, and how a watch of it moves. No agent CLI is named here: an adapter
//! in the Server turns each one's protocol into these, and every Client reads only these.

mod back;
mod diff;
mod entry;
mod message;
mod request;
mod state;
mod update;

pub use crate::session::{TurnId, Until};
pub use back::{Editing, editing, last_compaction};
pub use diff::{diff_stat, parse_unified_diff};
pub use entry::{
    Entry, EntryContent, EntryId, EntryStatus, Marker, MarkerKind, TodoItem, TodoStatus, ToolCall,
    ToolCategory, ToolDiff, Turn, TurnOutcome, goes_on,
};
pub use message::{
    ChatImage, MessageId, MessagePart, Origin, QueuedMessage, Sender, SenderKind, UserMessage,
    plain_text,
};
pub use request::{
    AllowRule, OptionMeaning, Question, QuestionFormat, QuestionOption, RequestAnswer,
    RequestContent, RequestKind, RequestOption, RequestOutcome, RequestState, RuleReach,
};
pub use state::{
    ChatAbilities, ChatChoice, ChatCommand, ChatHistory, ChatModel, ChatOffer, ChatPhase,
    ChatProblem, ChatProblemKind, ChatQueue, ChatState, ContextUse, FAST_SPEED, PauseReason,
    RunningSubagent, STANDARD_SPEED,
};
pub use update::{ChatPosition, ChatUpdate, EntryChange};

/// The most of a tool call a Chat keeps, its input, output and diffs together, in bytes.
pub const MAX_TOOL_CALL_BYTES: usize = 64 * 1024;
/// The most of any other Entry; a Request alone is never cut for the one who answers it.
pub const MAX_ENTRY_BYTES: usize = 256 * 1024;
/// The most a Chat holds before it lets its oldest Entries go.
pub const MAX_CHAT_BYTES: usize = 32 * 1024 * 1024;
/// The most messages waiting in one Chat's queue.
pub const MAX_QUEUED_MESSAGES: usize = 100;
/// The largest image in a message, as a terminal's paste.
pub const MAX_CHAT_IMAGE_BYTES: usize = 16 * 1024 * 1024;
/// Text pasted beyond this becomes a file of its own.
pub const MAX_PASTED_TEXT_BYTES: usize = 32 * 1024;
/// How much of a queued message's text its Clients are shown.
pub const SHOWN_QUEUED_TEXT_BYTES: usize = 4 * 1024;

/// The commands a Chat carries out itself, whatever its Agent, so that no CLI's own of that
/// name is offered.
pub const OWN_COMMANDS: [&str; 3] = [CLEAR_COMMAND, MODEL_COMMAND, EFFORT_COMMAND];
pub const CLEAR_COMMAND: &str = "clear";
pub const MODEL_COMMAND: &str = "model";
pub const EFFORT_COMMAND: &str = "effort";
/// The Agent's own where its list has one, so none of [`OWN_COMMANDS`].
pub const FAST_COMMAND: &str = "fast";
/// What `/effort` takes beside a level, `on` or `off` after it.
pub const ULTRACODE: &str = "ultracode";

/// Whether `id` is one a message may name an image by: an uploaded one's UUID, or what an
/// adapter made for one in the CLI's record.
pub fn valid_image_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 256
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b':'))
}

/// `text` cut to at most `limit` bytes, on a character.
pub fn cut_text(text: &str, limit: usize) -> &str {
    &text[..text.floor_char_boundary(limit)]
}

/// The first line of `text` with anything in it, cut to what a summary holds.
pub fn summary_line(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    cut_text(line, 200).to_owned()
}
