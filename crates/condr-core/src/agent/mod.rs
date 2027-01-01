//! Which agent runs in a terminal and what it is doing.
//!
//! The process table names the agent; the agent itself reports its state, through the
//! Program Status Protocol (OSC 7501, ADR 0044) or the hooks Condr installs (ADR 0014).
//! Condr never classifies the screen. Until an agent reports, it is [`AgentState::Unknown`],
//! and it stays that way rather than being guessed at.

mod antigravity;
mod claude;
mod codebuddy;
mod codex;
mod copilot;
mod cursor;
mod detector;
pub mod discovery;
#[cfg(feature = "runtime")]
mod ending;
mod event;
mod goose;
mod grok;
pub mod hook;
pub mod hooks;
mod kilo;
mod kimi;
mod mimo;
mod minimax;
mod omp;
mod opencode;
mod pi;
#[cfg(feature = "runtime")]
mod process;
pub mod program_status;
mod qoder;
mod qodercn;
mod qwen;
pub mod skill;
#[cfg(feature = "runtime")]
mod version;
mod vibe;

use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

#[cfg(feature = "runtime")]
pub(crate) use detector::AGENT_POLL_INTERVAL;
pub use detector::{AgentDetector, AgentPublish, ProcessProbeResult};
#[cfg(feature = "runtime")]
pub use ending::{ProcessIdentity, end_left_behind, shared_server_runs};
#[cfg(all(feature = "runtime", unix))]
pub(crate) use ending::{record_family, runs};
#[cfg(feature = "runtime")]
pub(crate) use event::{AGENT_EVENT_OSC_PREFIX, MAX_AGENT_EVENT_BYTES};
pub use event::{AgentEvent, AgentEventKind, bound_detail};
#[cfg(feature = "runtime")]
pub(crate) use process::{KNOWN_SHELLS, is_shell};
#[cfg(feature = "runtime")]
pub use process::{ProcessInfo, identify_agent_among, identify_agent_process};
pub use program_status::{BlockedKind, ProgramState, ProgramStatus};
#[cfg(feature = "runtime")]
pub use version::parse as parse_version;

/// Everything Condr knows about one supported agent CLI (ADR 0035). Each agent's module
/// holds its one `SPEC`; no field has a default, so an agent added without a thought for
/// one does not compile.
#[derive(Debug)]
pub struct AgentSpec {
    /// The canonical id: the CLI `--kind` value and the hook slug.
    pub id: &'static str,
    /// What the GUI shows for the agent.
    pub label: &'static str,
    /// Its mark's file under the repository's `assets/agents/`.
    pub mark: &'static str,
    /// The colour its published mark carries; `None` follows the surrounding text.
    pub brand_color: Option<u32>,
    /// The interactive command Condr looks for on PATH and launches.
    pub executable: &'static str,
    /// Other names its process goes by, besides its id and executable.
    pub aliases: &'static [&'static str],
    /// The npm packages its node entry point lives under, for launchers that run
    /// `node .../node_modules/<package>/...` without the agent's name in argv.
    pub packages: &'static [&'static str],
    /// The arguments that reopen a conversation, `{id}` standing for its session ID.
    pub resume: &'static [&'static str],
    /// Whether its hooks report before the first turn. One that does not is ready once
    /// its process is identified, and its first prompt goes in blind.
    pub reports_at_startup: bool,
    /// Whether it reads kitty keyboard reports it never negotiated. On a Windows Server
    /// such an agent still receives Cmd+C, which has no legacy encoding, when its probe
    /// for the protocol failed: under ConPTY, conhost answers the probe's closing DA1
    /// before Condr answers `CSI ? u`. The process table cannot tell when an editor the
    /// agent started has the terminal, so that editor receives the report too; set it
    /// only for an agent seen to decode one.
    pub reads_kitty_keys: bool,
    /// Whether a released version reports its own state over the Program Status Protocol,
    /// OSC 7501 (ADR 0044), which Settings marks it with. The state itself follows the
    /// reports, never this.
    pub program_status: bool,
    /// How it takes the prompt it starts on, which a Task's Start types (ADR 0068).
    pub initial_prompt: InitialPrompt,
    /// What every start of Condr's own adds, a resume too; a command a person types is
    /// theirs (ADR 0115).
    pub start_flag: Option<StartFlag>,
    /// What its Chat speaks to it with, or why it has none (ADR 0115).
    pub chat: ChatInterface,
    pub support: AgentSupport,
    /// Its official install page, which First-run setup links when no Agent is found, and
    /// Settings while this one is not (ADR 0105).
    pub install_url: &'static str,
    /// The user skills folder it reads the Condr Skill from (ADR 0105).
    pub skills: skill::SkillsFolder,
}

/// How a Chat drives an agent CLI (ADR 0115). It is no part of `AgentSupport`, which says
/// how far a terminal's state can be trusted.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChatInterface {
    Protocol(ChatSpec),
    /// It has none, and why.
    None(&'static str),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChatSpec {
    pub protocol: ChatProtocol,
    /// What starts it, after the executable, and before what the adapter adds.
    pub args: &'static [&'static str],
    /// The oldest version tested.
    pub oldest: [u32; 3],
    /// Whether a conversation may move between a terminal and a Chat: the real CLI passed
    /// the list in `docs/agents/adding-an-agent.md`.
    pub hands_over: bool,
}

/// The adapter that drives it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ChatProtocol {
    /// Claude Code's `stream-json`, both ways.
    StreamJson,
    /// `codex app-server`.
    AppServer,
    /// The Agent Client Protocol.
    Acp(&'static AcpSpec),
}

impl ChatProtocol {
    /// Whether the CLI's record has the id a message was sent under, by which the Server
    /// tells if the Agent got it. ACP version 1 has no such id.
    pub const fn keeps_ids(self) -> bool {
        !matches!(self, Self::Acp(_))
    }

    /// Whether the CLI goes on in a conversation's own folder whatever folder it is given.
    pub const fn keeps_folder(self) -> bool {
        matches!(self, Self::Acp(spec) if spec.keeps_folder)
    }
}

/// What an Agent on ACP does beside the specification, which is all the adapter knows of any
/// one of them. What starts with a slash is a JSON pointer.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AcpSpec {
    pub agent: AgentKind,
    /// The tool that starts a subagent, and where its call says what that one is for.
    pub subagent: &'static str,
    pub subagent_title: &'static str,
    /// The name of a call's tool, for one that does not give it as `name`: `/firstTitle` for one
    /// that begins with it as the title.
    pub tool_name: Option<&'static str>,
    /// Whether a call has its input as JSON in the text of its content, as the model writes it,
    /// and has it as `rawInput` only once it runs, which is too late to ask for permission.
    pub writes_input: bool,
    /// A command's line and its exit code, in its tool call.
    pub command: &'static str,
    pub exit_code: &'static str,
    /// What a call came to, in the first of these that is a text, for one whose content has it not
    /// or in other words.
    pub output: &'static [&'static str],
    /// What a call changed as a unified diff, for one whose `diff` has the numbers of its lines
    /// in its text.
    pub patch: Option<&'static str>,
    /// What an error says of a conversation the CLI does not have. `None`: it begins an empty
    /// one in its place.
    pub gone: Option<&'static str>,
    /// How a subagent's updates are told from the main conversation's that they come under.
    pub child: Option<AcpChild>,
    /// How the form field for one's own words ends that stands beside a question's.
    pub own_words: Option<&'static str>,
    /// Marks a message in the record as the Agent's own words to itself, and an answer as whole:
    /// no piece of one goes on with it.
    pub synthetic: Option<&'static str>,
    /// Where a piece of a message told again says which one it is of, for one that gives neither
    /// `messageId` nor the same notes with each piece.
    pub message: Option<&'static str>,
    /// Marks an answer as the summary a compaction left the model.
    pub summary: Option<&'static str>,
    /// Marks what a subagent did as told once more, from its own record.
    pub repeated: Option<&'static str>,
    /// How a message in the record begins that the CLI wrote to its Agent, with no other mark.
    pub from_cli: Option<&'static str>,
    /// How a conversation is titled that has no message yet.
    pub untitled: Option<&'static str>,
    /// How the answer begins that stands for an error, for one whose prompt returns after it as
    /// if all had gone well.
    pub failure: Option<&'static str>,
    /// Whether it tells a command again as two texts, cut after its name and before the space.
    pub cuts_commands: bool,
    /// Whether it tells a call that is over once more, from its beginning.
    pub repeats_calls: bool,
    /// How the id begins that a request for permission has in the place of its call's.
    pub request_ids: Option<&'static str>,
    /// The tokens a prompt's answer counts, for one that returns as if all had gone well when
    /// its Turn was interrupted or came to an error, and then counts none.
    pub tokens: Option<&'static str>,
    /// Where the CLI keeps the folders a person trusts, for one that asks in a terminal and
    /// over ACP does not.
    pub trusted_folders: Option<TrustedFolders>,
    /// The update that ends a Turn nobody began, for one with a word of its own for it.
    pub ended: Option<&'static str>,
    /// Whether it takes another folder for a conversation without a word, and goes on in the one
    /// the conversation began in, or does nothing more.
    pub keeps_folder: bool,
    /// The flags that set the mode, the model and the effort in a terminal. What has none, the
    /// CLI's own record carries there.
    pub terminal_flags: [Option<&'static str>; 3],
    /// What a model's name ends at in its id, for one whose flag takes the name alone.
    pub model_ends: Option<&'static str>,
    /// The requests that ask the Client and not the person, which the Chat does not show: Condr
    /// never said that it takes them, and has nothing to answer.
    pub refused: &'static [&'static str],
    /// How it suggests the next message, for one with a way of its own beside the
    /// specification's (ADR 0119).
    pub suggests: Option<AcpSuggests>,
    pub extensions: Option<&'static AcpExtensions>,
}

/// The list of the folders a person trusts.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TrustedFolders {
    /// The JSON file in the home folder, and the names that lead to the list in it.
    pub file: &'static str,
    pub list: &'static [&'static str],
    /// Whether one of them stands for those below it too.
    pub below: bool,
}

/// Where the conversation of a subagent is named that an update, a tool call or a listed
/// conversation is of.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AcpChild {
    /// Here, with a title.
    Noted(&'static str),
    /// Before a colon in the ids of its tool calls. A prompt returns once it is done.
    CallId,
    /// Here, by the id of the call that started it, with which it ends.
    Call(&'static str),
}

/// An Agent's own way to suggest the next message.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AcpSuggests {
    /// It tells by itself, in this notification.
    Tells(&'static str),
    /// It answers this request, which goes once a Turn is over.
    Answers(&'static str),
}

/// Methods and fields of an Agent's own, with the content Grok Build gives them, for what the
/// specification has no word for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct AcpExtensions {
    /// The request that asks questions, and the one that hands in a plan.
    pub question: &'static str,
    pub plan: &'static str,
    /// The request to trust the folder, which comes to a Client that declares the capability.
    pub trust: &'static str,
    pub trust_capability: &'static str,
    /// The notification of subagents, a compaction and the end of every Turn, one the Agent
    /// began by itself among them.
    pub notification: &'static str,
    pub version: &'static str,
    /// The line a diff begins at, for one that has only the text around a change.
    pub diff_line: &'static str,
    /// When an update was made, in milliseconds since the Unix epoch.
    pub time: &'static str,
    /// The tokens in use when a prompt returned, and those a model takes.
    pub tokens: &'static str,
    pub model_tokens: &'static str,
}

/// A flag an agent CLI refuses until the version that brought it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct StartFlag {
    pub flag: &'static str,
    pub since: [u32; 3],
}

/// How an agent CLI takes the prompt it starts on (ADR 0068). Riding the CLI's own
/// argument, the prompt waits out the CLI's trust dialog before it is submitted.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum InitialPrompt {
    /// The first positional argument.
    Positional,
    /// The value of this flag.
    Flag(&'static str),
    /// It takes none, so a Task cannot start it.
    None,
}

impl InitialPrompt {
    /// The arguments that start the CLI on `prompt`; `None` when it takes none.
    pub fn args(self, prompt: &str) -> Option<Vec<String>> {
        match self {
            Self::Positional => Some(vec![prompt.to_owned()]),
            Self::Flag(flag) => Some(vec![flag.to_owned(), prompt.to_owned()]),
            Self::None => None,
        }
    }
}

impl AgentSpec {
    /// Its hook integration; `None` for an agent recognized only.
    pub fn hooks(&self) -> Option<&hooks::HookSpec> {
        match &self.support {
            AgentSupport::Full(hooks) | AgentSupport::ProgramStatus(hooks) => Some(hooks),
            AgentSupport::RecognitionOnly(_) => None,
        }
    }
}

/// How far Condr supports an agent (ADR 0035, ADR 0071).
#[derive(Debug)]
pub enum AgentSupport {
    /// Its hooks report a turn starting and the main agent's turn ending, so its
    /// `Working` and `Idle` can be trusted.
    Full(hooks::HookSpec),
    /// It reports its own state over OSC 7501, but its hooks cannot tell a subagent's
    /// Stop from its own: they only name its conversation, and never set its state
    /// (ADR 0071).
    ProgramStatus(hooks::HookSpec),
    /// The process table names it, but its hooks cannot report a state worth trusting,
    /// so none are installed and it stays `Unknown`. Carries the reason.
    RecognitionOnly(&'static str),
}

/// A kind this build does not know (ADR 0028): nothing detects, launches or resumes it.
const OTHER: AgentSpec = AgentSpec {
    id: "other",
    label: "Agent",
    mark: "",
    brand_color: None,
    executable: "",
    aliases: &[],
    packages: &[],
    resume: &[],
    reports_at_startup: false,
    reads_kitty_keys: false,
    program_status: false,
    initial_prompt: InitialPrompt::None,
    start_flag: None,
    chat: ChatInterface::None("a newer Server's Agent"),
    support: AgentSupport::RecognitionOnly("this build does not know that agent"),
    install_url: "",
    skills: skill::SkillsFolder::Shared,
};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentKind {
    Claude,
    Codex,
    OpenCode,
    Pi,
    Omp,
    Antigravity,
    Grok,
    Cursor,
    Copilot,
    Kimi,
    Qwen,
    Goose,
    Kilo,
    CodeBuddy,
    MiniMax,
    Vibe,
    Qoder,
    QoderCn,
    MiMo,
    /// A kind a newer Server reported that this build does not know (ADR 0028): shown as
    /// a generic agent. Nothing detects or launches it, so it is not in [`Self::ALL`]. It
    /// stays last, which the spec table's test relies on.
    Other,
}

impl AgentKind {
    pub const ALL: [Self; 19] = [
        Self::Claude,
        Self::Codex,
        Self::OpenCode,
        Self::Pi,
        Self::Omp,
        Self::Antigravity,
        Self::Grok,
        Self::Cursor,
        Self::Copilot,
        Self::Kimi,
        Self::Qwen,
        Self::Goose,
        Self::Kilo,
        Self::CodeBuddy,
        Self::MiniMax,
        Self::Vibe,
        Self::Qoder,
        Self::QoderCn,
        Self::MiMo,
    ];

    /// What its Chat is driven with; `None` for one without (ADR 0115).
    pub const fn chat(self) -> Option<&'static ChatSpec> {
        match &self.spec().chat {
            ChatInterface::Protocol(spec) => Some(spec),
            ChatInterface::None(_) => None,
        }
    }

    /// The one `match` on the kind: everything else asks its spec.
    pub const fn spec(self) -> &'static AgentSpec {
        match self {
            Self::Claude => &claude::SPEC,
            Self::Codex => &codex::SPEC,
            Self::OpenCode => &opencode::SPEC,
            Self::Pi => &pi::SPEC,
            Self::Omp => &omp::SPEC,
            Self::Antigravity => &antigravity::SPEC,
            Self::Grok => &grok::SPEC,
            Self::Cursor => &cursor::SPEC,
            Self::Copilot => &copilot::SPEC,
            Self::Kimi => &kimi::SPEC,
            Self::Qwen => &qwen::SPEC,
            Self::Goose => &goose::SPEC,
            Self::Kilo => &kilo::SPEC,
            Self::CodeBuddy => &codebuddy::SPEC,
            Self::MiniMax => &minimax::SPEC,
            Self::Vibe => &vibe::SPEC,
            Self::Qoder => &qoder::SPEC,
            Self::QoderCn => &qodercn::SPEC,
            Self::MiMo => &mimo::SPEC,
            Self::Other => &OTHER,
        }
    }

    /// The canonical id: the CLI `--kind` value and the hook slug.
    pub const fn id(self) -> &'static str {
        self.spec().id
    }

    /// What the GUI shows for the agent.
    pub const fn label(self) -> &'static str {
        self.spec().label
    }

    /// Resolves a program name, alias or path to an agent.
    pub fn parse_label(value: &str) -> Option<Self> {
        let name = normalized_lookup_name(path_basename(value));
        Self::ALL.into_iter().find(|kind| {
            let spec = kind.spec();
            name == spec.id || name == spec.executable || spec.aliases.contains(&name.as_str())
        })
    }
}

/// What an agent last said it is doing (ADR 0014, ADR 0044). The Program Status
/// Protocol's five states map one to one; hooks report `Done` for a turn that ended,
/// `Error` for one that failed, and `Idle` for a session start or an interrupt.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum AgentState {
    /// Plain shell or unrecognized program, or the agent has not reported yet.
    Unknown,
    /// Resting at its prompt, awaiting the next command.
    Idle,
    /// Agent is actively working.
    Working,
    /// Agent needs human input.
    Blocked,
    /// A turn finished and the agent has not seen the user come back for the result.
    Done,
    /// A turn failed and the agent halted.
    Error,
}

impl AgentState {
    /// What `agent wait` waits for unless told otherwise: the agent sits at its prompt
    /// or waits for the user.
    pub const SETTLED: [Self; 4] = [Self::Idle, Self::Done, Self::Blocked, Self::Error];

    /// The agent sits at its prompt, where a new prompt goes in.
    pub const fn at_prompt(self) -> bool {
        matches!(self, Self::Idle | Self::Done | Self::Error)
    }

    /// The wire spelling, which the CLI prints and takes for `--until`.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Idle => "idle",
            Self::Working => "working",
            Self::Blocked => "blocked",
            Self::Done => "done",
            Self::Error => "error",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct AgentSnapshot {
    /// The native CLI conversation identifier, reported by a hook or retained for resume.
    pub session_id: Option<String>,
    pub kind: AgentKind,
    pub state: AgentState,
    /// What a `Blocked` agent waits for, or why an `Error` one halted, from the report
    /// that put it there (ADR 0024, ADR 0044); `None` in every other state or when the
    /// agent had nothing to say.
    pub detail: Option<String>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AgentDisplayState {
    Unknown,
    Idle,
    Working,
    Blocked,
    Done,
    Error,
}

impl AgentDisplayState {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Idle => "idle",
            Self::Working => "working",
            Self::Blocked => "blocked",
            Self::Done => "done",
            Self::Error => "error",
        }
    }

    /// How an Agent shows (ADR 0052): its state, except that a `Done` someone has looked
    /// at, on any Client, shows as `Idle`. The Server keeps whether anyone has, so a
    /// Client that restarts or connects later sees the same.
    pub const fn of(state: AgentState, unseen: bool) -> Self {
        match (state, unseen) {
            (AgentState::Done, false) | (AgentState::Idle, _) => Self::Idle,
            (AgentState::Done, true) => Self::Done,
            (AgentState::Unknown, _) => Self::Unknown,
            (AgentState::Working, _) => Self::Working,
            (AgentState::Blocked, _) => Self::Blocked,
            (AgentState::Error, _) => Self::Error,
        }
    }
}

/// Why an Agent's change calls its person: the desktop notification and the Companion's
/// push fire on the same changes (ADR 0047).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AgentAlert {
    Finished,
    Failed,
    /// `updated`: it was Blocked already and now waits for something else, which replaces
    /// the earlier alert without asking for attention again.
    NeedsInput {
        updated: bool,
    },
}

impl AgentAlert {
    /// What the change from `previous` to `next` calls for, if anything. An Idle straight
    /// after work is a finish too: an agent that reports no `done` (Codex before 0.164)
    /// ends its turns that way. Blocked counts from anywhere else, since a login prompt
    /// arrives straight from Idle.
    pub fn between(previous: Option<&AgentSnapshot>, next: &AgentSnapshot) -> Option<Self> {
        use AgentState::{Blocked, Done, Error, Idle, Working};
        let previous = previous?;
        match (previous.state, next.state) {
            (Working | Blocked, Done | Idle) => Some(Self::Finished),
            (Working | Blocked, Error) => Some(Self::Failed),
            (Blocked, Blocked) => (next.detail.is_some() && next.detail != previous.detail)
                .then_some(Self::NeedsInput { updated: true }),
            (_, Blocked) => Some(Self::NeedsInput { updated: false }),
            _ => None,
        }
    }

    /// As [`Self::between`], for a group chat (ADR 0120): it is finished once it answered the
    /// person, which is Done, and not whenever it rests. Another of its Members may fail while
    /// one has.
    pub fn in_group(previous: Option<&AgentSnapshot>, next: &AgentSnapshot) -> Option<Self> {
        use AgentState::{Error, Idle};
        match (previous?.state, next.state) {
            (_, Idle) => None,
            (Error, Error) => (previous?.detail != next.detail).then_some(Self::Failed),
            _ => Self::between(previous, next),
        }
    }
}

/// A native conversation to reopen in a fresh shell after a Server restart.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct AgentResume {
    pub kind: AgentKind,
    pub session_id: String,
}

impl AgentResume {
    pub fn args(&self) -> Vec<String> {
        self.kind
            .spec()
            .resume
            .iter()
            .map(|arg| arg.replace("{id}", &self.session_id))
            .collect()
    }

    /// What Condr types to reopen it, the shell finding the CLI. Asks the installed CLI
    /// for its version when the Agent has a [`StartFlag`], so it runs off every lock.
    #[cfg(feature = "runtime")]
    pub fn command(&self) -> String {
        let spec = self.kind.spec();
        let flag = spec.start_flag.and_then(|_| {
            let installation = discovery::discover()
                .into_iter()
                .find(|installation| installation.kind == self.kind)?;
            installation.start_flag()
        });
        std::iter::once(spec.executable.to_owned())
            .chain(self.args())
            .chain(flag.map(str::to_owned))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// Native IDs are opaque tokens, never paths, shell syntax, or CLI options.
pub(crate) fn valid_session_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 256
        && id.as_bytes()[0].is_ascii_alphanumeric()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
}

pub(crate) fn normalized_lookup_name(name: &str) -> String {
    let mut name = name.trim().to_lowercase();
    for suffix in [".exe", ".cmd", ".bat", ".ps1", ".js"] {
        if name.ends_with(suffix) {
            name.truncate(name.len() - suffix.len());
            break;
        }
    }
    name
}

pub(crate) fn path_basename(path: &str) -> &str {
    path.rsplit(['/', '\\'])
        .find(|component| !component.is_empty())
        .unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `ALL` lists every kind but `Other`, in declaration order, and each spec names its
    /// kind back and has a mark the GUI can draw.
    #[test]
    fn every_kind_has_a_spec_that_names_it() {
        assert_eq!(AgentKind::ALL.len(), AgentKind::Other as usize);
        let marks = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/agents");
        let mut ids = std::collections::BTreeSet::new();
        for (index, kind) in AgentKind::ALL.into_iter().enumerate() {
            assert_eq!(kind as usize, index, "{kind:?} is out of order in ALL");
            let spec = kind.spec();
            assert!(ids.insert(spec.id), "{} names two kinds", spec.id);
            for name in [spec.id, spec.executable].iter().chain(spec.aliases) {
                assert_eq!(AgentKind::parse_label(name), Some(kind), "{name}");
            }
            assert!(marks.join(spec.mark).is_file(), "{} has no mark", spec.id);
            assert_eq!(
                spec.resume
                    .iter()
                    .filter(|arg| arg.contains("{id}"))
                    .count(),
                1,
                "{} resumes without its session ID",
                spec.id
            );
            assert!(
                spec.program_status || !matches!(spec.support, AgentSupport::ProgramStatus(_)),
                "{} is supported through reports it does not send",
                spec.id
            );
        }
        assert_eq!(AgentKind::parse_label("other"), None);
    }

    /// The changes that notify the desktop and push to the Companion (ADR 0047).
    #[test]
    fn alerts_fire_on_finish_failure_and_each_new_question() {
        use AgentAlert::{Failed, Finished, NeedsInput};
        use AgentState::{Blocked, Done, Error, Idle, Unknown, Working};
        let agent = |state, detail: Option<&str>| AgentSnapshot {
            session_id: None,
            kind: AgentKind::Claude,
            state,
            detail: detail.map(str::to_owned),
        };
        let asked = Some("Bash: rm -rf target");
        for (previous, next, alert) in [
            (
                Some(agent(Working, None)),
                agent(Done, None),
                Some(Finished),
            ),
            (
                Some(agent(Working, None)),
                agent(Idle, None),
                Some(Finished),
            ),
            (
                Some(agent(Blocked, asked)),
                agent(Done, None),
                Some(Finished),
            ),
            (
                Some(agent(Working, None)),
                agent(Error, asked),
                Some(Failed),
            ),
            (
                Some(agent(Blocked, asked)),
                agent(Error, None),
                Some(Failed),
            ),
            (
                Some(agent(Idle, None)),
                agent(Blocked, asked),
                Some(NeedsInput { updated: false }),
            ),
            (
                Some(agent(Working, None)),
                agent(Blocked, None),
                Some(NeedsInput { updated: false }),
            ),
            (
                Some(agent(Blocked, asked)),
                agent(Blocked, Some("Write: notes.md")),
                Some(NeedsInput { updated: true }),
            ),
            (Some(agent(Blocked, asked)), agent(Blocked, asked), None),
            (Some(agent(Blocked, asked)), agent(Blocked, None), None),
            (None, agent(Blocked, asked), None),
            (Some(agent(Idle, None)), agent(Working, None), None),
            (Some(agent(Unknown, None)), agent(Idle, None), None),
            (Some(agent(Done, None)), agent(Idle, None), None),
            (Some(agent(Idle, None)), agent(Error, asked), None),
        ] {
            assert_eq!(
                AgentAlert::between(previous.as_ref(), &next),
                alert,
                "{:?} -> {:?}",
                previous.as_ref().map(|agent| agent.state),
                next.state
            );
        }
        // A group chat's is for an answer to the person, and for each Member that fails.
        let in_group = |was: AgentSnapshot, is| AgentAlert::in_group(Some(&was), &is);
        assert_eq!(
            in_group(agent(Working, None), agent(Done, None)),
            Some(Finished)
        );
        assert_eq!(in_group(agent(Working, None), agent(Idle, None)), None);
        assert_eq!(in_group(agent(Blocked, None), agent(Idle, None)), None);
        let failed = |who| agent(Error, Some(who));
        assert_eq!(in_group(failed("dev"), failed("test")), Some(Failed));
        assert_eq!(in_group(failed("dev"), failed("dev")), None);
    }
}
