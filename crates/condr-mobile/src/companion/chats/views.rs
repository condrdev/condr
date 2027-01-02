//! What Swift and Kotlin read of a Chat (ADR 0115): plain records of the types in
//! `condr_core::chat`, with no words of Condr's own, which each app keeps in four languages.

use super::markdown::ChatBlock;
use condr_core::chat::{self, Entry, EntryContent, OptionMeaning, RequestKind, RequestState};
use condr_core::group::said_parts;
use condr_core::protocol::RelativePathBuf;
use condr_core::{DiffLineKind, GitChangeStatus};

/// What the app draws again, given by [`super::Chat::take`]; what is absent or empty is as
/// it was.
#[derive(Clone, Debug, Default, PartialEq, uniffi::Record)]
pub struct ChatChanges {
    /// The ids of the conversation's rows, first to last; a row that is not among them is gone.
    pub order: Option<Vec<String>>,
    /// The rows that are new or not as they were.
    pub rows: Vec<ChatRow>,
    /// The answers whose text went on.
    pub grown: Vec<ChatGrowth>,
    pub now: Option<ChatNow>,
    pub queue: Option<ChatQueue>,
    /// The Requests that wait, oldest first.
    pub requests: Option<Vec<ChatRequest>>,
    pub offer: Option<ChatOffer>,
    /// A step changed, for a page that shows one.
    pub steps: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChatRow {
    pub id: String,
    pub content: ChatRowContent,
}

/// An answer the app has: its first `keep` blocks stay and `blocks` follow them.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChatGrowth {
    pub id: String,
    pub keep: u32,
    pub blocks: Vec<ChatBlock>,
    pub running: bool,
    /// How many bytes the answer had before it was cut.
    pub cut: Option<u64>,
    /// As an answer's own.
    pub foot: Option<ChatFoot>,
}

/// What stands under the answer a Turn ended with.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct ChatFoot {
    /// How long the Turn took, in milliseconds, and when it ended, where its Agent records
    /// that and no outcome says it.
    pub took: Option<u64>,
    pub ended_at: Option<u64>,
    /// Whether [`super::Chat::fork`] begins another Chat as this one up to here.
    pub forks: bool,
}

// As `RowContent`.
#[allow(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum ChatRowContent {
    Message {
        /// What [`super::Chat::send_again`] takes.
        message: Option<String>,
        parts: Vec<ChatPart>,
        /// None for the user's own from an app, which carry no label.
        sender: Option<ChatSender>,
        at: Option<u64>,
        steered: bool,
        /// Whether it reached the Agent cannot be told; it can be sent again.
        unconfirmed: bool,
        /// It is on its way into the place of another, which the conversation ended with.
        sending: bool,
        editing: ChatEditing,
    },
    Answer {
        blocks: Vec<ChatBlock>,
        running: bool,
        cut: Option<u64>,
        foot: Option<ChatFoot>,
    },
    /// What the Agent did between two things it said, which [`super::Chat::steps`] lists; an
    /// edit, a subagent and an answered Request have a row each.
    Steps {
        line: ChatStepsLine,
        /// The Agent is at it: nothing has come after it yet.
        at_work: bool,
        /// Of its steps, what most wants a look.
        status: ChatStepStatus,
        /// The Agent waits for an answer about one of them.
        waits: bool,
        /// What the present one works on, while the Agent is at it.
        now: Option<ChatWork>,
        /// The step there is alone, which [`super::Chat::step`] gives.
        only: Option<String>,
        /// What the steps showed, each with a name to go by.
        images: Vec<ChatImage>,
    },
    /// The files a Turn changed, each shown by [`super::Chat::changed_file`].
    Files {
        turn: String,
        files: Vec<ChangedFile>,
        added: u32,
        deleted: u32,
    },
    /// The Turn under way.
    Running {
        started_at: Option<u64>,
        /// A Request holds it up.
        held: bool,
    },
    /// How a Turn ended that did not complete.
    Outcome {
        outcome: TurnOutcome,
        /// Who interrupted it, when that was anyone but the user in an app.
        by: Option<ChatSender>,
        /// How long it took, in milliseconds.
        took: Option<u64>,
        detail: Option<String>,
        /// A Server restart cut it off.
        cut_by_restart: bool,
        /// Whether [`super::Chat::go_on`] goes on after it: Retry for one that failed,
        /// Continue for one that was lost.
        goes_on: bool,
    },
    Marker {
        kind: ChatMarker,
        /// What the CLI said about it, or the new mode's or effort's id or the new model's
        /// name.
        text: String,
        /// Who did it, when that was anyone but the user in an app.
        by: Option<ChatSender>,
    },
    /// The Agent asked something this Condr cannot carry; a newer one is needed.
    Unsupported { summary: String },
    /// Of a kind this build does not know.
    Unknown { summary: String },
}

/// How a row of steps is told in one line.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum ChatStepsLine {
    /// The only one there is to tell of, thoughts aside.
    Step { step: ChatStep },
    Group {
        /// The first's, for the line's mark.
        kind: ChatStepKind,
        /// What the Agent says the command at work is for, which stands for the counts.
        purpose: Option<String>,
        /// Each sort once, in the order they came.
        counts: Vec<ChatStepCount>,
        failed: u32,
    },
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChatStepCount {
    /// A thought, a to-do list, a command, a read, a search, a fetch or any other tool.
    pub kind: ChatStepKind,
    /// The name of any other tool.
    pub tool: String,
    pub count: u32,
}

/// What a step works on.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum ChatWork {
    Command { text: String },
    Step { step: ChatStep },
}

/// Whether [`super::Chat::send_edited`] takes a message's row.
#[derive(Clone, Copy, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum ChatEditing {
    Possible,
    /// The conversation was compacted since, which its Agent cannot go back past; a fork can.
    Compacted,
    No,
}

impl From<chat::Editing> for ChatEditing {
    fn from(editing: chat::Editing) -> Self {
        match editing {
            chat::Editing::Possible => Self::Possible,
            chat::Editing::Compacted => Self::Compacted,
            chat::Editing::No => Self::No,
        }
    }
}

/// A piece of a message, as it is written and as it is shown.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum ChatPart {
    Text {
        text: String,
    },
    /// A file or folder of the Workspace, by its path from the root: what `@` names.
    Reference {
        path: String,
        folder: bool,
    },
    /// Any other file, by its path on the Device.
    File {
        path: String,
    },
    Image {
        image: ChatImage,
    },
    /// A Member a group chat's message names, which is shown so and sent as its text (ADR
    /// 0120).
    Mention {
        text: String,
    },
}

/// An image, which [`super::Chat::image`] fetches by its id.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChatImage {
    pub id: String,
    pub mime: String,
    pub name: Option<String>,
    pub bytes: u64,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChatSender {
    pub kind: ChatSenderKind,
    pub name: Option<String>,
    pub origin: ChatOrigin,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum ChatSenderKind {
    User,
    Agent,
    TeamMember,
    Condr,
    /// The group chat whose Member it is gave it, for the one named or for the person.
    Group,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum ChatOrigin {
    Desktop,
    Phone,
    Cli,
    Server,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum TurnOutcome {
    Interrupted,
    Failed,
    Lost,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum ChatMarker {
    Compacted,
    Interrupted,
    Failed,
    ModelChanged,
    ProcessLost,
    Notice,
    ModeChanged,
    EffortChanged,
    FolderTrusted,
    /// `fast`, `standard`, or a speed this app has no switch for.
    SpeedChanged,
    /// `on` or `off`.
    UltracodeChanged,
    /// With the Agent's reason, which may be empty.
    FastUnavailable,
    /// Someone stopped this subagent or background task alone.
    StepStopped,
}

/// One file, every change a Turn made to it added up.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChangedFile {
    /// From the Chat's directory where it is inside it, else absolute.
    pub path: String,
    pub change: FileChange,
    pub added: u32,
    pub deleted: u32,
}

impl From<condr_client::chat::ChangedFile> for ChangedFile {
    fn from(file: condr_client::chat::ChangedFile) -> Self {
        Self {
            path: file.path,
            change: file.status.into(),
            added: file.stat.added,
            deleted: file.stat.deleted,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum FileChange {
    Added,
    Modified,
    Deleted,
    Renamed,
}

/// A change to one file, to draw line by line.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChatDiff {
    pub file: ChangedFile,
    pub old_path: Option<String>,
    /// Empty when only the counts are known, or the change is not text.
    pub lines: Vec<ChatDiffLine>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChatDiffLine {
    pub kind: ChatDiffLineKind,
    pub old_number: Option<u32>,
    pub new_number: Option<u32>,
    pub text: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum ChatDiffLineKind {
    Context,
    Added,
    Removed,
    /// Lines left out stand here; its numbers are those of the line after it.
    Gap,
}

/// What the Agent did, in a line. How long it took is `ended_at` less `started_at`, both in
/// milliseconds since the Unix epoch.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChatStep {
    pub id: String,
    pub kind: ChatStepKind,
    /// The tool's own name, empty for what is no tool.
    pub tool: String,
    /// What it reads, runs or says.
    pub title: String,
    pub status: ChatStepStatus,
    pub started_at: Option<u64>,
    pub ended_at: Option<u64>,
    pub added: u32,
    pub deleted: u32,
    /// A command's, once it ended.
    pub exit_code: Option<i32>,
    /// What came of a Request.
    pub answer: Option<ChatAnswered>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum ChatStepKind {
    Thought,
    Read,
    Edit,
    Run,
    Search,
    Fetch,
    Subagent,
    Tool,
    /// What a subagent said.
    Answer,
    Todo,
    Permission,
    Question,
    Plan,
    Unknown,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum ChatStepStatus {
    Running,
    Completed,
    Failed,
    Interrupted,
    /// Never to be shown as success.
    Unknown,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChatAnswered {
    pub outcome: ChatAnswerOutcome,
    /// None where it was the user in an app, or nobody Condr knows of.
    pub by: Option<ChatSender>,
    /// The choice or the reason; empty for a secret.
    pub text: String,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum ChatAnswerOutcome {
    Allowed,
    AlwaysAllowed,
    Denied,
    Answered,
    /// Its Turn ended, or the Agent took it back.
    Withdrawn,
}

/// One step whole, for a page of its own.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChatStepContent {
    pub step: ChatStep,
    /// A thought's, an answer's or a plan's text.
    pub blocks: Vec<ChatBlock>,
    /// The whole command, or the arguments as the CLI gave them.
    pub input: String,
    pub output: String,
    pub diffs: Vec<ChatDiff>,
    pub images: Vec<ChatImage>,
    pub todo: Vec<ChatTodo>,
    /// What a Request asked.
    pub request: Option<ChatRequest>,
    /// A subagent's own.
    pub steps: Vec<ChatStep>,
    /// How many bytes there were before it was cut, a command's output at its beginning.
    pub cut: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChatTodo {
    pub text: String,
    pub status: ChatTodoStatus,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum ChatTodoStatus {
    Pending,
    Running,
    Completed,
}

/// Why the Server shows a Chat no longer.
#[derive(Clone, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum ChatEnded {
    /// The Device's Condr has no Chats, or no longer.
    Unsupported,
    /// What went wrong, as it was said.
    Failed(String),
}

/// How the Chat is, apart from its conversation.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChatNow {
    /// The phone does not have all there is: what it has stays, headed "Updating…", and
    /// sending waits.
    pub updating: bool,
    /// The Server shows this Chat no longer, and why.
    pub ended: Option<ChatEnded>,
    /// No message was sent yet, so its Agent may still be changed.
    pub empty: bool,
    pub earlier: ChatEarlier,
    pub phase: ChatPhase,
    /// A Turn is under way.
    pub running: bool,
    pub todo: Vec<ChatTodo>,
    pub subagents: Vec<ChatRunningStep>,
    /// The commands and the like its Agent left running (ADR 0121).
    pub background: Vec<ChatRunningStep>,
    /// Whether [`super::Chat::stop_step`] stops one of either.
    pub stops_steps: bool,
    /// What it uses, by id among the offer's.
    pub mode: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// Fast mode was chosen; the model in use may not have it.
    pub fast: bool,
    pub ultracode: bool,
    pub context: Option<ChatContext>,
    /// There is something to interrupt: a Turn, a message its Agent has not begun on, or a
    /// subagent that outlasts its Turn.
    pub working: bool,
    /// Whether a message can join the Turn under way, or the one about to begin: not while a
    /// Request holds it.
    pub steers: bool,
    /// Whether the conversation can go to a terminal now.
    pub hands_over: bool,
    /// Whether the model takes images.
    pub takes_images: bool,
    /// The message its CLI expects next (ADR 0119), for the person to take; empty is none.
    pub suggestion: Vec<ChatPart>,
}

/// What stands before the first row.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum ChatEarlier {
    Nothing,
    /// [`super::Chat::load_earlier`] brings it.
    More,
    /// The Server still reads the conversation.
    Loading,
    /// It was too much to keep.
    Dropped,
    Unreadable {
        reason: String,
    },
}

/// Its process.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum ChatPhase {
    /// None runs; the next message starts one.
    Stopped,
    Starting,
    Ready,
    Problem {
        kind: ChatProblem,
        /// As the CLI or the system says it; may be empty.
        message: String,
        /// The version needed and the one here, where the CLI is too old.
        needed: Option<String>,
        found: Option<String>,
        /// The Pane that has the conversation, when it is one of Condr's.
        pane: Option<u64>,
        /// Shown in place of the whole Chat: nothing can be said to its Agent before that is
        /// settled.
        fills_page: bool,
        /// Whether a message can still go somewhere.
        can_write: bool,
    },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum ChatProblem {
    /// [`super::Chat::trust_folder`] consents.
    FolderNotTrusted,
    NotInstalled,
    NotSignedIn,
    TooOld,
    StartFailed,
    HeldElsewhere,
    ConversationGone,
    HandoverFailed,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChatRunningStep {
    /// Its step's id.
    pub step: String,
    pub title: String,
    /// Someone stops it, and its CLI has not said that it is over.
    pub stopping: bool,
}

impl From<&chat::RunningStep> for ChatRunningStep {
    fn from(running: &chat::RunningStep) -> Self {
        Self {
            step: running.entry.to_string(),
            title: running.title.clone(),
            stopping: running.stopping,
        }
    }
}

/// In tokens.
#[derive(Clone, Copy, Debug, PartialEq, uniffi::Record)]
pub struct ChatContext {
    pub used: u64,
    pub total: u64,
}

/// The messages that wait, front first.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChatQueue {
    pub messages: Vec<ChatQueued>,
    /// Why they do not go.
    pub paused: Option<ChatPause>,
    /// Whether [`super::Chat::go_on`] stands here: not where the last Turn has its own.
    pub goes_on: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChatQueued {
    pub id: String,
    pub parts: Vec<ChatPart>,
    /// `parts` is only the beginning; taking the message back gives it whole.
    pub cut: bool,
    pub sender: Option<ChatSender>,
    /// A command, which never joins a Turn.
    pub command: bool,
    /// The row of the message whose place it was to take, which it is written in again once
    /// it is taken back. It never joins a Turn.
    pub edits: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum ChatPause {
    Interrupted,
    TurnFailed,
    ProcessLost,
    ServerRestarted,
}

/// What came of a message.
#[derive(Clone, Copy, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum ChatSent {
    Delivered,
    Queued { ahead: u32 },
}

/// What its Agent offers.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChatOffer {
    pub modes: Vec<ChatChoice>,
    pub models: Vec<ChatModelChoice>,
    /// What `/` lists.
    pub commands: Vec<ChatCommand>,
    /// Whether the message `/compact` compacts the conversation.
    pub compacts: bool,
    /// Whether Ultracode can be switched.
    pub ultracode: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChatChoice {
    pub id: String,
    pub label: String,
    pub description: Option<String>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChatModelChoice {
    pub id: String,
    pub label: String,
    pub description: Option<String>,
    /// The efforts it takes, lowest first.
    pub efforts: Vec<ChatChoice>,
    /// Fast mode as its Agent describes it, where it has that.
    pub fast: Option<ChatChoice>,
    pub takes_images: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChatCommand {
    /// Without the slash.
    pub name: String,
    pub description: Option<String>,
    /// What follows it, such as `[instructions]`.
    pub hint: Option<String>,
    /// One of Condr's own, which the app describes in its own words: `clear`, and `model`,
    /// `effort` and `fast`, which alone open their menus.
    pub from_condr: bool,
}

/// What the Agent waits for.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChatRequest {
    pub id: String,
    /// When the Agent asked, in milliseconds since the Unix epoch.
    #[uniffi(default = None)]
    pub at: Option<u64>,
    pub content: ChatRequestContent,
    /// Whether the Agent stands still until it is answered.
    pub blocking: bool,
    /// All of it is here; else [`super::Chat::whole_request`] fetches it, and nothing of it
    /// can be allowed before.
    pub whole: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum ChatRequestContent {
    Permission {
        /// What the tool does.
        kind: ChatStepKind,
        tool: String,
        title: String,
        /// Why the Agent wants it, as it says.
        reason: Option<String>,
        /// The whole command, or the arguments as the CLI gave them.
        input: String,
        diffs: Vec<ChatDiff>,
        options: Vec<ChatOption>,
    },
    Question {
        /// What stands above the questions.
        message: Option<String>,
        questions: Vec<ChatQuestion>,
    },
    Plan {
        blocks: Vec<ChatBlock>,
        options: Vec<ChatOption>,
    },
    /// Only a newer Condr answers it.
    Unknown { summary: String },
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChatOption {
    pub id: String,
    pub meaning: ChatOptionMeaning,
    /// The vendor's own words; without them the app writes `meaning`'s.
    pub label: Option<String>,
    /// What an option that allows or denies for good would add.
    pub rule: Option<ChatRule>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum ChatOptionMeaning {
    AllowOnce,
    AllowAlways,
    /// Approves a plan and lets the edits it leads to go unasked.
    AllowWithEdits,
    DenyOnce,
    DenyAlways,
    /// Offered by its label only.
    Other,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChatRule {
    pub text: String,
    pub reach: ChatRuleReach,
    /// Whether it holds for the same Agent in a terminal too.
    pub in_terminal: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum ChatRuleReach {
    Conversation,
    Folder,
    SharedFolder,
    Everywhere,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChatQuestion {
    pub id: String,
    pub header: Option<String>,
    pub text: String,
    pub options: Vec<ChatQuestionOption>,
    pub multiple: bool,
    /// One's own words are taken, beside `options` or in their place.
    pub own_words: bool,
    pub format: ChatQuestionFormat,
    /// Masked as it is typed, and kept nowhere.
    pub secret: bool,
    pub required: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChatQuestionOption {
    /// What the answer carries for it.
    pub id: String,
    pub label: String,
    pub description: Option<String>,
    /// To compare the options by.
    pub preview: Vec<ChatBlock>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, uniffi::Enum)]
pub enum ChatQuestionFormat {
    Text,
    Number,
    Integer,
}

/// An answer to a Request.
#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum ChatAnswer {
    /// One of its options.
    Option {
        id: String,
    },
    /// Denies it, turns the question away, or sends the plan back with comments.
    Deny {
        reason: Option<String>,
    },
    Answers {
        answers: Vec<ChatQuestionAnswer>,
    },
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChatQuestionAnswer {
    pub question: String,
    /// The options chosen, by id, or one's own words.
    pub answers: Vec<String>,
}

/// A file or folder of the Workspace, for `@`.
#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ChatFile {
    pub path: String,
    pub folder: bool,
}

impl From<&chat::MessagePart> for ChatPart {
    fn from(part: &chat::MessagePart) -> Self {
        match part {
            chat::MessagePart::Text(text) => Self::Text { text: text.clone() },
            chat::MessagePart::Reference { path, folder } => Self::Reference {
                path: path.to_string(),
                folder: *folder,
            },
            chat::MessagePart::File(path) => Self::File { path: path.clone() },
            chat::MessagePart::Image(image) => Self::Image {
                image: image.into(),
            },
        }
    }
}

impl From<ChatPart> for chat::MessagePart {
    fn from(part: ChatPart) -> Self {
        match part {
            ChatPart::Text { text } | ChatPart::Mention { text } => Self::Text(text),
            ChatPart::Reference { path, folder } => Self::Reference {
                path: RelativePathBuf::from(path),
                folder,
            },
            ChatPart::File { path } => Self::File(path),
            ChatPart::Image { image } => Self::Image(chat::ChatImage {
                id: image.id,
                mime: image.mime,
                name: image.name,
                bytes: image.bytes,
            }),
        }
    }
}

impl From<&chat::ChatImage> for ChatImage {
    fn from(image: &chat::ChatImage) -> Self {
        Self {
            id: image.id.clone(),
            mime: image.mime.clone(),
            name: image.name.clone(),
            bytes: image.bytes,
        }
    }
}

pub(in crate::companion) fn parts(parts: &[chat::MessagePart]) -> Vec<ChatPart> {
    parts.iter().map(Into::into).collect()
}

/// The label a sender gets; the user in an app goes without one.
pub(in crate::companion) fn sender(sender: Option<&chat::Sender>) -> Option<ChatSender> {
    let sender = sender.filter(|sender| !sender.is_user_in_app())?;
    Some(ChatSender {
        kind: match sender.kind {
            chat::SenderKind::User => ChatSenderKind::User,
            chat::SenderKind::Agent => ChatSenderKind::Agent,
            chat::SenderKind::TeamMember => ChatSenderKind::TeamMember,
            chat::SenderKind::Condr => ChatSenderKind::Condr,
            chat::SenderKind::Unknown => ChatSenderKind::Unknown,
        },
        name: sender.name.clone(),
        origin: match sender.origin {
            chat::Origin::Desktop => ChatOrigin::Desktop,
            chat::Origin::Phone => ChatOrigin::Phone,
            chat::Origin::Cli => ChatOrigin::Cli,
            chat::Origin::Server => ChatOrigin::Server,
            chat::Origin::Unknown => ChatOrigin::Unknown,
        },
    })
}

/// What a group chat gave its Member, by who said it there.
pub(super) fn said_by(from: &str) -> ChatSender {
    ChatSender {
        kind: ChatSenderKind::Group,
        name: (from != "user").then(|| from.to_owned()),
        origin: ChatOrigin::Server,
    }
}

impl From<chat::MarkerKind> for ChatMarker {
    fn from(kind: chat::MarkerKind) -> Self {
        match kind {
            chat::MarkerKind::Compacted => Self::Compacted,
            chat::MarkerKind::Interrupted => Self::Interrupted,
            chat::MarkerKind::Failed => Self::Failed,
            chat::MarkerKind::ModelChanged => Self::ModelChanged,
            chat::MarkerKind::ProcessLost => Self::ProcessLost,
            chat::MarkerKind::Notice => Self::Notice,
            chat::MarkerKind::ModeChanged => Self::ModeChanged,
            chat::MarkerKind::EffortChanged => Self::EffortChanged,
            chat::MarkerKind::FolderTrusted => Self::FolderTrusted,
            chat::MarkerKind::SpeedChanged => Self::SpeedChanged,
            chat::MarkerKind::UltracodeChanged => Self::UltracodeChanged,
            chat::MarkerKind::FastUnavailable => Self::FastUnavailable,
            chat::MarkerKind::StepStopped => Self::StepStopped,
        }
    }
}

impl From<GitChangeStatus> for FileChange {
    fn from(status: GitChangeStatus) -> Self {
        match status {
            GitChangeStatus::Added | GitChangeStatus::Untracked => Self::Added,
            GitChangeStatus::Deleted => Self::Deleted,
            GitChangeStatus::Renamed => Self::Renamed,
            _ => Self::Modified,
        }
    }
}

impl From<&chat::ToolDiff> for ChatDiff {
    fn from(diff: &chat::ToolDiff) -> Self {
        let mut lines = Vec::new();
        let mut next = 1;
        for hunk in &diff.hunks {
            if hunk.new_start > next {
                lines.push(ChatDiffLine {
                    kind: ChatDiffLineKind::Gap,
                    old_number: Some(hunk.old_start),
                    new_number: Some(hunk.new_start),
                    text: String::new(),
                });
            }
            next = hunk.new_start + hunk.new_lines;
            lines.extend(hunk.lines.iter().map(|line| ChatDiffLine {
                kind: match line.kind {
                    DiffLineKind::Context => ChatDiffLineKind::Context,
                    DiffLineKind::Added => ChatDiffLineKind::Added,
                    DiffLineKind::Removed => ChatDiffLineKind::Removed,
                },
                old_number: line.old_number,
                new_number: line.new_number,
                text: line.text.clone(),
            }));
        }
        Self {
            file: ChangedFile {
                path: diff.path.clone(),
                change: diff.status.into(),
                added: diff.stat.added,
                deleted: diff.stat.deleted,
            },
            old_path: diff.old_path.clone(),
            lines,
        }
    }
}

impl From<chat::ToolCategory> for ChatStepKind {
    fn from(category: chat::ToolCategory) -> Self {
        match category {
            chat::ToolCategory::Read => Self::Read,
            chat::ToolCategory::Edit => Self::Edit,
            chat::ToolCategory::Run => Self::Run,
            chat::ToolCategory::Search => Self::Search,
            chat::ToolCategory::Fetch => Self::Fetch,
            chat::ToolCategory::Subagent => Self::Subagent,
            chat::ToolCategory::Other => Self::Tool,
        }
    }
}

impl From<chat::EntryStatus> for ChatStepStatus {
    fn from(status: chat::EntryStatus) -> Self {
        match status {
            chat::EntryStatus::Running => Self::Running,
            chat::EntryStatus::Completed => Self::Completed,
            chat::EntryStatus::Failed => Self::Failed,
            chat::EntryStatus::Interrupted => Self::Interrupted,
            chat::EntryStatus::Unknown => Self::Unknown,
        }
    }
}

impl From<&Entry> for ChatStep {
    fn from(entry: &Entry) -> Self {
        let mut step = Self {
            id: entry.id.to_string(),
            kind: ChatStepKind::Unknown,
            tool: String::new(),
            title: entry.summary.clone(),
            status: entry.status.into(),
            started_at: entry.at,
            ended_at: entry.ended_at,
            added: 0,
            deleted: 0,
            exit_code: None,
            answer: None,
        };
        match &entry.content {
            EntryContent::Thought { .. } => step.kind = ChatStepKind::Thought,
            EntryContent::Answer { .. } => step.kind = ChatStepKind::Answer,
            EntryContent::Todo(_) => step.kind = ChatStepKind::Todo,
            EntryContent::Tool(tool) => {
                step.kind = tool.category.into();
                step.tool = tool.name.clone();
                if !tool.title.is_empty() {
                    step.title = tool.title.clone();
                }
                step.exit_code = tool.exit_code;
                for diff in &tool.diffs {
                    step.added = step.added.saturating_add(diff.stat.added);
                    step.deleted = step.deleted.saturating_add(diff.stat.deleted);
                }
            }
            EntryContent::Request(request) => {
                step.kind = match &request.kind {
                    RequestKind::Permission { .. } => ChatStepKind::Permission,
                    RequestKind::Question { .. } => ChatStepKind::Question,
                    RequestKind::PlanReview { .. } => ChatStepKind::Plan,
                    RequestKind::Unknown => ChatStepKind::Unknown,
                };
                step.answer = answered(&request.state);
            }
            EntryContent::User(_) | EntryContent::Marker(_) | EntryContent::Unknown { .. } => {}
        }
        step
    }
}

fn answered(state: &RequestState) -> Option<ChatAnswered> {
    match state {
        RequestState::Waiting | RequestState::Unsupported => None,
        RequestState::Answered { outcome, by, text } => Some(ChatAnswered {
            outcome: (*outcome).into(),
            by: sender(by.as_ref()),
            text: text.clone(),
        }),
        RequestState::Withdrawn => Some(ChatAnswered {
            outcome: ChatAnswerOutcome::Withdrawn,
            by: None,
            text: String::new(),
        }),
    }
}

pub(super) fn todo(items: &[chat::TodoItem]) -> Vec<ChatTodo> {
    items
        .iter()
        .map(|item| ChatTodo {
            text: item.text.clone(),
            status: match item.status {
                chat::TodoStatus::Pending => ChatTodoStatus::Pending,
                chat::TodoStatus::Running => ChatTodoStatus::Running,
                chat::TodoStatus::Completed => ChatTodoStatus::Completed,
            },
        })
        .collect()
}

/// `entry`'s Request with `content`, which is whole where the Entry's own was cut.
pub(super) fn request(entry: &Entry, content: &chat::RequestContent, whole: bool) -> ChatRequest {
    ChatRequest {
        id: entry.id.to_string(),
        at: entry.at,
        content: match &content.kind {
            RequestKind::Permission {
                category,
                tool,
                title,
                reason,
                input,
                diffs,
                call: _,
            } => ChatRequestContent::Permission {
                kind: (*category).into(),
                tool: tool.clone(),
                title: title.clone(),
                reason: reason.clone(),
                input: input.clone(),
                diffs: diffs.iter().map(Into::into).collect(),
                options: options(&content.options),
            },
            RequestKind::Question { message, questions } => ChatRequestContent::Question {
                message: message.clone(),
                questions: questions.iter().map(Into::into).collect(),
            },
            RequestKind::PlanReview { plan } => ChatRequestContent::Plan {
                blocks: super::markdown::blocks(plan),
                options: options(&content.options),
            },
            RequestKind::Unknown => ChatRequestContent::Unknown {
                summary: entry.summary.clone(),
            },
        },
        blocking: content.blocking,
        whole,
    }
}

fn options(options: &[chat::RequestOption]) -> Vec<ChatOption> {
    options
        .iter()
        .map(|option| ChatOption {
            id: option.id.clone(),
            meaning: match option.meaning {
                OptionMeaning::AllowOnce => ChatOptionMeaning::AllowOnce,
                OptionMeaning::AllowAlways => ChatOptionMeaning::AllowAlways,
                OptionMeaning::AllowWithEdits => ChatOptionMeaning::AllowWithEdits,
                OptionMeaning::DenyOnce => ChatOptionMeaning::DenyOnce,
                OptionMeaning::DenyAlways => ChatOptionMeaning::DenyAlways,
                OptionMeaning::Other => ChatOptionMeaning::Other,
            },
            label: option.label.clone(),
            rule: option.rule.as_ref().map(|rule| ChatRule {
                text: rule.text.clone(),
                reach: match rule.reach {
                    chat::RuleReach::Conversation => ChatRuleReach::Conversation,
                    chat::RuleReach::Folder => ChatRuleReach::Folder,
                    chat::RuleReach::SharedFolder => ChatRuleReach::SharedFolder,
                    chat::RuleReach::Everywhere => ChatRuleReach::Everywhere,
                },
                in_terminal: rule.in_terminal,
            }),
        })
        .collect()
}

impl From<&chat::Question> for ChatQuestion {
    fn from(question: &chat::Question) -> Self {
        Self {
            id: question.id.clone(),
            header: question.header.clone(),
            text: question.text.clone(),
            options: question
                .options
                .iter()
                .map(|option| ChatQuestionOption {
                    id: option.id.clone(),
                    label: option.label.clone(),
                    description: option.description.clone(),
                    preview: option
                        .preview
                        .as_deref()
                        .map(super::markdown::blocks)
                        .unwrap_or_default(),
                })
                .collect(),
            multiple: question.multiple,
            own_words: question.own_words,
            format: match question.format {
                chat::QuestionFormat::Text => ChatQuestionFormat::Text,
                chat::QuestionFormat::Number => ChatQuestionFormat::Number,
                chat::QuestionFormat::Integer => ChatQuestionFormat::Integer,
            },
            secret: question.secret,
            required: question.required,
        }
    }
}

impl From<&chat::ChatPhase> for ChatPhase {
    fn from(phase: &chat::ChatPhase) -> Self {
        match phase {
            chat::ChatPhase::Stopped => Self::Stopped,
            chat::ChatPhase::Starting => Self::Starting,
            chat::ChatPhase::Ready => Self::Ready,
            chat::ChatPhase::Problem(problem) => Self::Problem {
                kind: match problem.kind {
                    chat::ChatProblemKind::FolderNotTrusted => ChatProblem::FolderNotTrusted,
                    chat::ChatProblemKind::NotInstalled => ChatProblem::NotInstalled,
                    chat::ChatProblemKind::NotSignedIn => ChatProblem::NotSignedIn,
                    chat::ChatProblemKind::TooOld => ChatProblem::TooOld,
                    chat::ChatProblemKind::StartFailed => ChatProblem::StartFailed,
                    chat::ChatProblemKind::HeldElsewhere => ChatProblem::HeldElsewhere,
                    chat::ChatProblemKind::ConversationGone => ChatProblem::ConversationGone,
                    chat::ChatProblemKind::HandoverFailed => ChatProblem::HandoverFailed,
                },
                message: problem.message.clone(),
                needed: problem.needed.clone(),
                found: problem.found.clone(),
                pane: problem.pane.map(|pane| pane.as_u64()),
                fills_page: problem.kind.fills_page(),
                can_write: problem.kind.can_write(),
            },
        }
    }
}

impl From<chat::PauseReason> for ChatPause {
    fn from(reason: chat::PauseReason) -> Self {
        match reason {
            chat::PauseReason::Interrupted => Self::Interrupted,
            chat::PauseReason::TurnFailed => Self::TurnFailed,
            chat::PauseReason::ProcessLost => Self::ProcessLost,
            chat::PauseReason::ServerRestarted => Self::ServerRestarted,
        }
    }
}

impl From<&chat::QueuedMessage> for ChatQueued {
    fn from(message: &chat::QueuedMessage) -> Self {
        Self {
            id: message.id.to_string(),
            parts: parts(&said_parts(&message.parts)),
            cut: message.cut,
            sender: sender(Some(&message.sender)),
            command: message.command,
            edits: message.replaces.as_ref().map(super::rows::row_of),
        }
    }
}

impl From<condr_core::protocol::ChatSent> for ChatSent {
    fn from(sent: condr_core::protocol::ChatSent) -> Self {
        match sent {
            condr_core::protocol::ChatSent::Delivered => Self::Delivered,
            condr_core::protocol::ChatSent::Queued { ahead } => Self::Queued { ahead },
        }
    }
}

impl From<&chat::ChatChoice> for ChatChoice {
    fn from(choice: &chat::ChatChoice) -> Self {
        Self {
            id: choice.id.clone(),
            label: choice.label.clone(),
            description: choice.description.clone(),
        }
    }
}

impl From<&chat::ChatOffer> for ChatOffer {
    fn from(offer: &chat::ChatOffer) -> Self {
        let own = |name: &str| ChatCommand {
            name: name.to_owned(),
            description: None,
            hint: None,
            from_condr: true,
        };
        // The Agent's own where it has one of that name.
        let fast = offer.models.iter().any(|model| model.fast().is_some())
            && !(offer.commands.iter()).any(|command| command.name == chat::FAST_COMMAND);
        Self {
            modes: offer.modes.iter().map(Into::into).collect(),
            models: offer
                .models
                .iter()
                .map(|model| ChatModelChoice {
                    id: model.id.clone(),
                    label: model.label.clone(),
                    description: model.description.clone(),
                    efforts: model.efforts.iter().map(Into::into).collect(),
                    fast: model.fast().map(Into::into),
                    takes_images: model.takes_images,
                })
                .collect(),
            commands: chat::OWN_COMMANDS
                .into_iter()
                .chain(fast.then_some(chat::FAST_COMMAND))
                .map(own)
                .chain(offer.commands.iter().map(|command| ChatCommand {
                    name: command.name.clone(),
                    description: command.description.clone(),
                    hint: command.hint.clone(),
                    from_condr: false,
                }))
                .collect(),
            compacts: offer.abilities.compact,
            ultracode: offer.abilities.ultracode,
        }
    }
}
