//! What a Chat asks of an agent CLI, and what the CLI says back, whatever protocol it
//! speaks (ADR 0115). One adapter per protocol turns both into these; it does no IO with
//! the process itself, so a recorded conversation tests it whole.

use base64::Engine as _;
use condr_core::chat::{
    ChatOffer, ChatProblem, ChatProblemKind, ContextUse, Entry, EntryId, MessageId, MessagePart,
    RequestAnswer, RunningStep, TodoItem, TurnId, TurnOutcome, Until,
};
use condr_core::protocol::PastConversation;
use condr_core::{ChatProtocol, ChatSpec};
use std::io;
use std::path::{Path, PathBuf};

/// One protocol, without a process: what its CLI keeps on the disk, and the adapters that
/// speak it. Everything here may block, and runs off the Server's lock.
pub(in crate::server) trait Protocol: Send + Sync {
    /// Whether the CLI was told to trust `directory`; `None` when only its process can say,
    /// which then reports [`Event::Problem`] with `FolderNotTrusted`.
    fn trusted(&self, directory: &Path) -> io::Result<Option<bool>>;

    /// Records the consent where the CLI keeps it; not called for one whose [`Self::trusted`]
    /// is `None`, which takes [`Adapter::trust`].
    fn trust(&self, directory: &Path) -> io::Result<()>;

    /// The process outside Condr that has the conversation open, as far as the CLI's own
    /// files tell. What cannot be read counts as nobody.
    fn holder(&self, session_id: &str) -> Option<u32>;

    /// Reads the conversation where the CLI records it, oldest first, into `each`: as it is
    /// now, or as it was while it had `part`, which it may have gone back from since.
    fn record(
        &self,
        directory: &Path,
        session_id: &str,
        part: Option<&Until>,
        each: &mut dyn FnMut(Event),
    ) -> RecordRead;

    /// Every conversation the CLI recorded that started in `folder` or below it, or on the
    /// whole machine, latest first. `pane` and `folder_missing` are the caller's to fill.
    fn conversations(&self, folder: Option<&Path>) -> Result<Vec<Past>, String>;

    /// The `index`th image of `entry`, as the CLI recorded it: its media type and bytes. Not
    /// asked for one that came as an [`Event::Image`].
    fn image(
        &self,
        directory: &Path,
        session_id: &str,
        entry: &EntryId,
        index: usize,
    ) -> io::Result<Option<(String, Vec<u8>)>>;

    /// An adapter for one process, or why none can start there.
    fn adapter(&self, chat: &ChatSpec, start: Start) -> io::Result<Box<dyn Adapter>>;

    /// Whether something the CLI started still has the conversation once its terminal has
    /// ended, so that a new process would be refused.
    fn still_held(&self, session_id: &str) -> bool {
        let _ = session_id;
        false
    }

    /// The arguments that make `settings` hold in a terminal, after those that resume the
    /// conversation there.
    fn in_terminal(&self, settings: &Settings) -> Vec<String>;
}

/// A past conversation and its first message, [`OPENING_BYTES`] at most, which a search looks
/// in and no Client is told.
pub(in crate::server) type Past = (PastConversation, String);

pub(in crate::server) const OPENING_BYTES: usize = 2048;

/// How reading the CLI's record went.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::server) enum RecordRead {
    /// All of it: a message not in it never reached the Agent.
    Whole,
    /// The CLI has no such conversation.
    Gone,
    /// It has one that cannot be read, and why.
    Unreadable(String),
    /// Only its process tells: the adapter emits the conversation, then [`Event::Loaded`],
    /// before [`Event::Ready`].
    AskProcess,
}

/// What a process starts with.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::server) struct Start {
    pub directory: PathBuf,
    pub conversation: StartFrom,
    /// Without what came after this part of it, which its CLI lets go of now or with the next
    /// message; `None` is all of it.
    pub until: Option<Until>,
    /// The Server has not read the conversation, so an adapter whose [`Protocol::record`]
    /// says `AskProcess` emits it.
    pub load: bool,
    /// What was changed in this Chat; `None` leaves the CLI's own.
    pub settings: Settings,
    /// The folder is Condr's own, so nobody is asked to trust it.
    pub trusted: bool,
}

/// The conversation a process has from its start.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::server) enum StartFrom {
    /// A new one. The id is one Condr made, for a CLI that takes it.
    New(String),
    Resume(String),
    /// A new one that begins as `from`, which stays as it is, up to [`Start::until`].
    Fork {
        from: String,
        /// As [`Self::New`] has it.
        id: String,
        title: Option<String>,
    },
}

impl StartFrom {
    /// The conversation that says what was said before.
    pub fn recorded(&self) -> Option<&str> {
        match self {
            Self::New(_) => None,
            Self::Resume(id) | Self::Fork { from: id, .. } => Some(id),
        }
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(in crate::server) struct Settings {
    pub mode: Option<String>,
    pub model: Option<String>,
    pub effort: Option<String>,
    /// `STANDARD_SPEED` or one of the model's speeds.
    pub speed: Option<String>,
    pub ultracode: Option<bool>,
}

/// A message as an adapter writes it, its images read and its paths made what the CLI's
/// directory calls them.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::server) struct Message {
    pub id: MessageId,
    pub parts: Vec<Part>,
    /// Its text is no command, whatever it begins with, and arrives unchanged all the same.
    pub literal: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::server) enum Part {
    Text(String),
    /// A file or folder: relative to the Chat's directory where it is inside it, else
    /// absolute.
    File {
        path: String,
        folder: bool,
    },
    Image {
        mime: String,
        base64: String,
    },
}

/// One process's side of the protocol. Each call adds to `out` the lines to write to the
/// process and what the Chat learns; nothing here waits.
pub(in crate::server) trait Adapter: Send {
    /// The arguments after the spec's own, and the variables beside a Pane's.
    fn command(&self) -> (Vec<String>, Vec<(String, String)>);

    /// What an earlier process asked and did not wait for, which [`Self::answer`] may name now:
    /// before [`Self::begin`], unless the adapter reads the conversation itself.
    fn take_on(&mut self, requests: Vec<Entry>) {
        let _ = requests;
    }

    /// The process runs: the handshake's first lines.
    fn begin(&mut self, out: &mut Output);

    /// One line the process wrote, which is one JSON value. What it cannot read becomes an
    /// unknown Entry or a log line, never an end.
    fn receive(&mut self, line: serde_json::Value, out: &mut Output);

    /// Sends `message`, which begins a Turn, or joins the one under way with `steer`. The
    /// Chat has its Entry already, with the message's id for its own.
    fn send(&mut self, message: Message, steer: bool, out: &mut Output);

    fn interrupt(&mut self, out: &mut Output);

    /// Answers the Request `request`, which waits. The Chat closes its Entry itself.
    fn answer(&mut self, request: &EntryId, answer: &RequestAnswer, out: &mut Output);

    /// Only what is set changes, at once or from the next Turn, as the CLI takes it.
    fn change(&mut self, settings: &Settings, out: &mut Output);

    /// The person trusts the folder: only for a [`Protocol::trusted`] of `None`.
    fn trust(&mut self, out: &mut Output) {
        let _ = out;
    }

    /// The process has said nothing for a while: for a protocol that does not say when work
    /// ends that its Agent began by itself.
    fn quiet(&mut self, out: &mut Output) {
        let _ = out;
    }

    /// Stops one subagent or background task alone, whose end the CLI then tells like any
    /// other's, or [`Event::NotStopped`]. Asked only where the offer says it can be.
    fn stop_step(&mut self, step: &EntryId, out: &mut Output) {
        let _ = (step, out);
    }

    /// Someone looks at the Chat while there are background tasks: for a CLI that tells what
    /// they print only when it is asked. Called each second.
    fn watched(&mut self, out: &mut Output) {
        let _ = out;
    }

    /// A Turn completed and nothing waits to be sent: for a CLI that is to be asked for the
    /// next message's [`Event::Suggestion`].
    fn suggest(&mut self, out: &mut Output) {
        let _ = out;
    }

    /// The process ended by itself, having last written `stderr`: what that says of the Chat,
    /// when it is more than a lost process.
    fn ended(&mut self, stderr: &str) -> Option<ChatProblem>;
}

/// The problem of a CLI that ended with `stderr` before it said a word, if it is older than
/// what starts its protocol and knows no such argument.
pub(super) fn lacks_protocol(stderr: &str, oldest: [u32; 3]) -> Option<ChatProblem> {
    let unknown = ["unrecognized subcommand", "unexpected argument"];
    let [major, minor, patch] = oldest;
    unknown
        .iter()
        .any(|said| stderr.contains(said))
        .then(|| ChatProblem {
            needed: Some(format!("{major}.{minor}.{patch}")),
            ..ChatProblem::new(ChatProblemKind::TooOld, stderr.trim())
        })
}

/// What an [`Adapter`] wants done.
#[derive(Debug, Default)]
pub(in crate::server) struct Output {
    /// Lines for the process, in order, without their ends.
    pub lines: Vec<String>,
    pub events: Vec<Event>,
}

impl Output {
    pub fn line(&mut self, value: &serde_json::Value) {
        self.lines.push(value.to_string());
    }

    pub fn event(&mut self, event: Event) {
        self.events.push(event);
    }
}

/// Where an image's bytes are.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(in crate::server) enum ImageSource {
    Base64(String),
    /// The CLI names only the file, which may be gone by now.
    File(String),
}

impl ImageSource {
    /// `None` once its file is gone.
    pub(super) fn read(&self) -> io::Result<Option<Vec<u8>>> {
        match self {
            Self::Base64(data) => {
                let bytes = base64::prelude::BASE64_STANDARD.decode(data);
                bytes.map(Some).map_err(io::Error::other)
            }
            Self::File(path) => match std::fs::read(path) {
                Ok(bytes) => Ok(Some(bytes)),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(error) => Err(error),
            },
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(in crate::server) enum Event {
    /// The handshake is over and messages can go.
    Ready,
    /// The conversation a [`RecordRead::AskProcess`] waited for is all there.
    Loaded,
    /// The Chat cannot go on until this is dealt with.
    Problem(ChatProblem),
    /// The conversation's id, once the CLI says it.
    Session(String),
    Title(String),
    Offer(ChatOffer),
    /// What the CLI reports it uses; `None` is what it did not say.
    Settings(Settings),
    Context(ContextUse),
    Todo(Vec<TodoItem>),
    /// The message the CLI expects next, as the conversation stands; an empty one takes the
    /// last back.
    Suggestion(Vec<MessagePart>),
    /// A Turn began: `message` is what began it, `None` for one the Agent began by itself.
    TurnStarted {
        id: TurnId,
        message: Option<MessageId>,
        /// Milliseconds since the Unix epoch; `None` is now.
        at: Option<u64>,
    },
    /// The CLI is idle again. What is still open in the Turn is closed with it, but for what
    /// `goes_on`.
    TurnEnded {
        id: TurnId,
        outcome: TurnOutcome,
        detail: Option<String>,
        at: Option<u64>,
        /// The calls of it that are not over with it.
        goes_on: Vec<EntryId>,
    },
    /// A new Entry, or the one with this id as it is now. Its `order` is the Chat's to give.
    /// A Request is one whose state is `Waiting`; one the CLI took back comes again as
    /// `Withdrawn`.
    Put(Box<Entry>),
    /// The image an Entry names by this id, before that Entry: for a CLI that gives it only
    /// as it tells the conversation, or takes a process to give it again.
    Image {
        id: String,
        mime: String,
        source: ImageSource,
    },
    /// `message` is the adapter's own, sent for whoever answered `request`: before the Turn it
    /// begins and its Entry.
    SentFor {
        message: MessageId,
        request: EntryId,
    },
    /// More of an Entry's growing text.
    Append {
        id: EntryId,
        text: String,
    },
    /// A message, steered or not, that certainly never reached the Agent.
    Undelivered(MessageId),
    /// A steered message the Agent has and had not read when the Turn ended, whose
    /// `TurnEnded` follows: it begins the next.
    Unread(MessageId),
    /// What the Agent left running, all of it, which keeps the process (ADR 0121).
    Background(Vec<RunningStep>),
    /// The CLI did not do what [`Adapter::stop_step`] asked of it.
    NotStopped {
        step: EntryId,
        why: String,
    },
}

/// The protocol a Chat of an Agent speaks.
pub(in crate::server) fn protocol(protocol: ChatProtocol) -> &'static dyn Protocol {
    match protocol {
        ChatProtocol::StreamJson => &*super::claude::CLAUDE,
        ChatProtocol::AppServer => &super::codex::CODEX,
        ChatProtocol::Acp(spec) => spec,
    }
}

/// A line a CLI wrote. One in JavaScript may cut a text in the middle of a character, and
/// writes the half of it that JSON allows and no Rust string holds: that reads as U+FFFD.
pub(in crate::server) fn parse_line(line: &[u8]) -> serde_json::Result<serde_json::Value> {
    serde_json::from_slice(line).or_else(|error| match without_halves(line) {
        Some(line) => serde_json::from_slice(&line),
        None => Err(error),
    })
}

/// The line with each half of a surrogate pair replaced; `None` when it has none.
fn without_halves(line: &[u8]) -> Option<Vec<u8>> {
    let unit = |escape: &[u8]| {
        let digits = escape.strip_prefix(b"\\u")?.get(..4)?;
        u16::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()
    };
    let mut line = line.to_vec();
    let (mut at, mut found) = (0, false);
    while at < line.len() {
        at += match unit(&line[at..]) {
            Some(0xD800..=0xDBFF) if matches!(unit(&line[at + 6..]), Some(0xDC00..=0xDFFF)) => 12,
            Some(0xD800..=0xDFFF) => {
                line[at..at + 6].copy_from_slice(b"\\ufffd");
                found = true;
                6
            }
            // Any other escape is two long, so an escaped backslash begins none.
            _ if line[at] == b'\\' => 2,
            _ => 1,
        };
    }
    found.then_some(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_a_character_does_not_cost_the_line() {
        let read = |line: &str| {
            parse_line(line.as_bytes())
                .ok()
                .map(|value| value.to_string())
        };
        for (line, expected) in [
            (r#"["\ud83d\ude00"]"#, "[\"😀\"]"),
            (r#"["cut \ud83d"]"#, "[\"cut \u{fffd}\"]"),
            (
                r#"["\ude00\ud83d\ud83d\ude00\n"]"#,
                "[\"\u{fffd}\u{fffd}😀\\n\"]",
            ),
            (r#"["\\ud83d \ud83d"]"#, "[\"\\\\ud83d \u{fffd}\"]"),
        ] {
            assert_eq!(read(line).as_deref(), Some(expected), "{line}");
        }
        for broken in [r#"["\ud83d"#, r#"["\ud8"]"#, r#"["\"#, "["] {
            assert_eq!(read(broken), None, "{broken}");
        }
    }
}
