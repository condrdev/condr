//! The control plane (ADR 0104). A [`Call`] names one method of a domain's `service` in
//! `proto/condr/v1` and the Server answers it once, with a [`Reply`] that holds the
//! method's response or a [`Failure`]. The services are the one table of what a Client may
//! ask: `build.rs` generates the request, response and answer enums from them, and each
//! domain's request messages live in a module of their own here.

use super::*;
use pb::{WireResult, malformed};
use prost::Message as _;
use std::collections::BTreeMap;
use std::sync::Arc;

mod admin;
mod agent;
mod chat;
mod files;
mod git;
mod layout;
mod pane;
mod repository;
mod task;
mod team;
mod worktree;

pub use admin::{
    DeviceRevoked, DiskStatus, GpuStatus, MachineStatus, PeerPathRequest, PeerRoute, RevokeDevice,
    SaveListen, SaveP2p, ServerClients, ServerInvite, ServerStatus, SetServerSettings, UsedOf,
};
pub use agent::{AgentHooks, AgentPrompt, AgentSkill, AgentStart, AgentUnread, AgentWait};
pub use chat::{
    Caller, ChatActor, ChatAnswer, ChatChange, ChatDraft, ChatFile, ChatFileQuery, ChatFork,
    ChatMessageRef, ChatOpen, ChatOpened, ChatPage, ChatPageRequest, ChatPlace, ChatRead,
    ChatRequestPart, ChatRequestPartQuery, ChatRequestQuery, ChatSend, ChatSent, ChatTurns,
    ChatWait, ChatWaited, ChatWatch, ConversationOpen, ConversationQuery, Conversations, Handover,
    HandoverProgress, PastConversation,
};
pub use files::{
    BrowseDirectory, FileMutationDone, FileMutationRequest, PathRequest, RefreshWorkspace,
};
pub use git::{
    GitBranchesRequest, GitCommitBranchesRequest, GitCommitRequest, GitDiffRequest, GitLogRequest,
    GitOldFileRequest,
};
pub use layout::LayoutApplied;
pub use pane::{CopySelection, PaneText, ReadPane, SendInput, TerminalCopied};
pub use repository::{SaveRepositorySettings, SaveRunConfigurations};
pub use task::{
    TaskArchive, TaskCreate, TaskEdit, TaskList, TaskReorder, TaskStart, TaskStarted, TaskUpdate,
};
pub use team::{TeamLog, TeamMemberStarted, TeamRunRequest, TeamRunResponse, TeamSent, TeamStart};
pub use worktree::WorkspaceQuery;

// The responses' domain types; a message whose domain type has another name is aliased.
use crate::agent::discovery::AgentInstallation;
use crate::agent_hooks::HooksReport;
use crate::agent_skill::SkillReport;
use crate::chat::ChatUpdate;
use crate::{
    BrowsedDirectory, CommitDetails, DirectoryListing, FileContent, FileDiff, GitBranches, GitLog,
    OldFile, Task, TaskId, Team, TeamLogUpdate,
};
/// The Agent CLIs `ListAvailableAgents` finds on the Server's PATH.
pub type AgentInstallations = Vec<AgentInstallation>;
/// The Agents `ListAgents` answers, by Pane.
pub type AgentInfos = Vec<AgentInfo>;
/// The files and folders `SearchChatFiles` answers, best first.
pub type ChatFiles = Vec<ChatFile>;
/// The Requests `ListChatRequests` answers, by Pane, oldest first.
pub type ChatRequests = Vec<(PaneId, crate::chat::Entry)>;
/// The full ref names `GetGitCommitBranches` answers.
pub type BranchNames = Vec<String>;
/// The way `GetPeerPath` found; `None` without a connection or before it chose one.
pub type PeerPath = Option<PeerRoute>;
/// The Tasks `ListTasks` answers, in order and without descriptions.
pub type Tasks = Vec<Task>;
/// One Team, by name.
pub type TeamName = String;
/// The Teams `ListTeams` answers, by name and without their Roles' prompts.
pub type Teams = Vec<Team>;
/// Where a worktree's setup stands: `running`, `succeeded`, `failed …` or `skipped …`;
/// `None` when it has none.
pub type WorktreeSetupStatus = Option<String>;
/// What removing a Managed Worktree would do.
pub type WorktreeRemoval = RemovalPreview;

include!(concat!(env!("OUT_DIR"), "/condr.v1.calls.rs"));

/// A request for the Server, by method (ADR 0104).
#[derive(Clone, Debug, PartialEq)]
pub struct Call {
    /// The Client's number for it, which its [`Reply`] carries back. 0 asks for no answer:
    /// success is silence, and a failure comes back with id 0.
    pub id: u64,
    /// The Server and Session the Client believes it talks to, which the Server checks.
    pub server_id: ServerId,
    pub session_id: SessionId,
    pub request: Request,
}

/// The one final answer to a [`Call`], or one update of a watch, which says `more`.
#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    pub id: u64,
    pub outcome: Result<EncodedPayload, Failure>,
    /// An update of a watch, which more follow; the final Reply of one the Client
    /// cancelled carries an empty payload.
    pub more: bool,
}

impl Reply {
    /// The final answer to the Call `id`.
    pub fn last(id: u64, outcome: Result<EncodedPayload, Failure>) -> Self {
        Self {
            id,
            outcome,
            more: false,
        }
    }
}

/// A method's response as it travels, which only the request it answers can read: see
/// [`Request::answer`].
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct EncodedPayload(pub(crate) Vec<u8>);

/// Why a Call did not do what it asked. `kind` is stable and names the case for code to
/// branch on, from [`kind`]; `message` is for people and relayed as it came (ADR 0066).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Failure {
    pub kind: String,
    pub message: String,
    /// What else a kind says, such as a Task Start's `step`.
    pub details: BTreeMap<String, String>,
}

impl Failure {
    pub fn new(kind: &str, message: impl Into<String>) -> Self {
        Self {
            kind: kind.to_owned(),
            message: message.into(),
            details: BTreeMap::new(),
        }
    }

    pub fn with_detail(mut self, key: &str, value: impl Into<String>) -> Self {
        self.details.insert(key.to_owned(), value.into());
        self
    }

    pub fn is(&self, kind: &str) -> bool {
        self.kind == kind
    }

    /// A panic or a Call nobody answered (ADR 0053), in the words `answer_or_fail` uses.
    pub fn internal() -> Self {
        Self::new(
            kind::INTERNAL_ERROR,
            "the Server hit an internal error; its log has the details",
        )
    }

    /// A method this Server does not serve.
    pub fn unsupported() -> Self {
        Self::new(kind::UNSUPPORTED, UNSUPPORTED_REQUEST)
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.message)
    }
}

/// Every [`Failure::kind`] a Server gives. A Client meeting one it does not know shows
/// the message; adding one is not a protocol change (ADR 0104).
pub mod kind {
    /// The Call names a Server or Session other than the one it reached.
    pub const STALE_SESSION: &str = "stale_session";
    /// A method this Server does not serve.
    pub const UNSUPPORTED: &str = "unsupported";
    /// A panic, or a Call the Server dropped unanswered.
    pub const INTERNAL_ERROR: &str = "internal_error";
    /// The Server is stopping and takes no more writes.
    pub const SERVER_STOPPING: &str = "server_stopping";
    /// The Client cannot read the answer: a newer Server's response.
    pub const UNDECODABLE: &str = "undecodable";
    /// The Server refused it and gave no other kind: what a Server that predates kinds
    /// answers, compat(0.3.3).
    pub const REJECTED: &str = "rejected";
    pub const WORKSPACE_NOT_FOUND: &str = "workspace_not_found";
    /// The path is in none of the Workspace's repositories.
    pub const NOT_IN_REPOSITORY: &str = "not_in_repository";
    /// A comparison with the base of a Workspace that has none (ADR 0034).
    pub const NO_BASE_BRANCH: &str = "no_base_branch";
    /// Git itself failed: a missing commit, an unreadable object, a fetch.
    pub const GIT_FAILED: &str = "git_failed";
    /// This connection may not ask it: only a local or SSH one administers the Server
    /// (ADR 0038), and no Device revokes itself.
    pub const DENIED: &str = "denied";
    /// A value the Server does not take: a listen address, a proxy URL, a setting too long.
    pub const INVALID: &str = "invalid";
    /// What the request names is not there, such as a paired Device, or the `program` of a
    /// shell (ADR 0109).
    pub const NOT_FOUND: &str = "not_found";
    /// A shell whose command line has a quote left open (ADR 0109).
    pub const UNCLOSED_QUOTE: &str = "unclosed_quote";
    /// What the request needs is off, such as an invite with neither Direct nor
    /// Peer-to-peer.
    pub const UNAVAILABLE: &str = "unavailable";
    /// The disk failed it: a Workspace's file or directory, one on the Server's machine,
    /// or the Server's own `config.toml`, its identity, a process it starts.
    pub const IO: &str = "io";
    /// A write whose file no longer has the version it started from (ADR 0045).
    pub const CONFLICT: &str = "conflict";
    /// A name or entry a file mutation does not take, which a dialog shows under its field
    /// (ADR 0020).
    pub const INVALID_NAME: &str = "invalid_name";
    /// A Managed Worktree's teardown ran and failed or ran out of time, so its removal may
    /// go on without it (ADR 0085).
    pub const TEARDOWN_FAILED: &str = "teardown_failed";
    /// The Pane is not there, or no longer.
    pub const PANE_NOT_FOUND: &str = "pane_not_found";

    // A Chat's (ADR 0115), which the CLI documents as `.error.code`.
    /// The Agent has no Chat, or this build has none for it.
    pub const CHAT_UNSUPPORTED: &str = "chat_unsupported";
    /// The Agent is in a terminal, and only a Chat can do this.
    pub const AGENT_NOT_CHAT: &str = "agent_not_chat";
    /// The Pane is a Chat or a viewer, and only a terminal can do this.
    pub const PANE_NOT_TERMINAL: &str = "pane_not_terminal";
    pub const FOLDER_NOT_TRUSTED: &str = "folder_not_trusted";
    /// The conversation is open in the detail `pane`.
    pub const CONVERSATION_OPEN: &str = "conversation_open";
    pub const CONVERSATION_NOT_FOUND: &str = "conversation_not_found";
    pub const QUEUE_FULL: &str = "queue_full";
    /// The message is not in the queue, or no longer.
    pub const MESSAGE_NOT_FOUND: &str = "message_not_found";
    /// No Turn is under way, the Agent cannot be steered, or the message is a command.
    pub const CANNOT_STEER: &str = "cannot_steer";
    /// The message is not one its conversation can go back to before.
    pub const CANNOT_EDIT: &str = "cannot_edit";
    /// No other conversation can branch off there.
    pub const CANNOT_FORK: &str = "cannot_fork";
    pub const REQUEST_NOT_FOUND: &str = "request_not_found";
    /// Someone answered it first, or its Turn ended.
    pub const REQUEST_CLOSED: &str = "request_closed";
    pub const IMAGE_NOT_FOUND: &str = "image_not_found";
    /// An Agent cannot wait for its own Turn.
    pub const WAITS_FOR_ITSELF: &str = "waits_for_itself";
    /// Nothing is there to go on with.
    pub const NOTHING_TO_CONTINUE: &str = "nothing_to_continue";
    /// The Agent is not idle, or a Request blocks it.
    pub const AGENT_BUSY: &str = "agent_busy";
    /// The terminal's Agent has reported no conversation to go on with.
    pub const NO_CONVERSATION: &str = "no_conversation";
    /// The terminal's shell runs something else, or the Chat's Agent left something running,
    /// which the detail `processes` lists.
    pub const OTHER_PROCESSES: &str = "other_processes";
    /// The new side did not start, and the Pane stays on it. Any other failure of a handover
    /// leaves the Pane with the side it had.
    pub const HANDOVER_FAILED: &str = "handover_failed";

    // A Task's (ADR 0068), which the CLI documents as `.error.code`; a Start's say which
    // step failed in the detail `step`: `workspace`, `task_file` or `agent`.
    pub const TASK_NOT_FOUND: &str = "task_not_found";
    /// The CLI's own: no Task holds the Workspace of the Pane it runs in.
    pub const NO_TASK: &str = "no_task";
    pub const TASK_STARTING: &str = "task_starting";
    pub const TASK_STARTED: &str = "task_started";
    pub const TASK_ARCHIVED: &str = "task_archived";
    pub const WORKSPACE_HAS_TASK: &str = "workspace_has_task";
    pub const WHERE_REQUIRED: &str = "where_required";
    pub const INVALID_TASK: &str = "invalid_task";
    pub const NO_REPOSITORY: &str = "no_repository";
    pub const REPOSITORY_NOT_OPEN: &str = "repository_not_open";
    pub const NO_LAST_PLACE: &str = "no_last_place";
    pub const FOLDER_MISSING: &str = "folder_missing";
    pub const BRANCH_CHECKED_OUT: &str = "branch_checked_out";
    pub const AGENT_UNSUPPORTED: &str = "agent_unsupported";
    pub const WORKSPACE_FAILED: &str = "workspace_failed";
    pub const TASK_FILE_FAILED: &str = "task_file_failed";
    pub const WORKTREE_NOT_REMOVABLE: &str = "worktree_not_removable";

    // What starting an Agent fails with, a Task's Start or a Team's (ADR 0068, ADR 0082).
    pub const AGENT_UNAVAILABLE: &str = "agent_unavailable";
    /// The task file's path holds a character an npm `.cmd` shim refuses.
    pub const UNSUPPORTED_PATH: &str = "unsupported_path";
    pub const SHELL_NOT_READY: &str = "shell_not_ready";
    pub const AGENT_START_FAILED: &str = "agent_start_failed";

    // A Team's (ADR 0082), which the CLI documents as `.error.code`.
    pub const TEAM_NOT_FOUND: &str = "team_not_found";
    /// A field breaks its rule; the message names it.
    pub const INVALID_TEAM: &str = "invalid_team";
    pub const NAME_TAKEN: &str = "name_taken";
    /// The request names no run and the caller's Workspace has none.
    pub const NO_TEAM_RUN: &str = "no_team_run";
    pub const TEAM_RUN_ENDED: &str = "team_run_ended";
    /// The Workspace already has a Team run going, or one starting.
    pub const TEAM_RUN_GOING: &str = "team_run_going";
    /// Only the Leader, or someone who is no Member, may do this.
    pub const NOT_ALLOWED: &str = "not_allowed";
    pub const ROLE_NOT_FOUND: &str = "role_not_found";
    pub const MEMBER_NOT_FOUND: &str = "member_not_found";
    /// `max_members` Members are running already.
    pub const TEAM_FULL: &str = "team_full";
    pub const INVALID_MESSAGE: &str = "invalid_message";
    pub const BRIEF_FAILED: &str = "brief_failed";

    // An Agent's (ADR 0035), which the CLI prints as `.error.code`.
    /// The Server is stopping; a 0.3.3 Client also heard it for a request naming another
    /// Server or Session.
    pub const INVALID_AGENT_REQUEST: &str = "invalid_agent_request";
    /// This connection already waits on an Agent: one at a time.
    pub const AGENT_WAIT_PENDING: &str = "agent_wait_pending";
    pub const NO_HOME_DIRECTORY: &str = "no_home_directory";
    /// The agent's own configuration file does not parse.
    pub const HOOKS_CONFIG_INVALID: &str = "hooks_config_invalid";
    pub const INVALID_AGENT_NAME: &str = "invalid_agent_name";
    pub const INVALID_AGENT_TIMEOUT: &str = "invalid_agent_timeout";
    pub const INVALID_AGENT_ARGS: &str = "invalid_agent_args";
    pub const INVALID_AGENT_PROMPT: &str = "invalid_agent_prompt";
    pub const INVALID_AGENT_STATE: &str = "invalid_agent_state";
    pub const AGENT_NAME_IN_USE: &str = "agent_name_in_use";
    /// The Pane holds an Agent or a pending launch, or its shell is not ready yet.
    pub const PANE_BUSY: &str = "pane_busy";
    pub const PANE_NOT_RUNNING: &str = "pane_not_running";
    pub const AGENT_NOT_FOUND: &str = "agent_not_found";
    /// The Agent is not at its prompt, or started needing input or failed.
    pub const AGENT_NOT_READY: &str = "agent_not_ready";
    pub const AGENT_NOT_RUNNING: &str = "agent_not_running";
    /// Another Agent took the Pane during a wait.
    pub const AGENT_CHANGED: &str = "agent_changed";
    pub const AGENT_PROMPT_FAILED: &str = "agent_prompt_failed";
    /// A wait on an Agent recognized only, which reports no state (ADR 0035).
    pub const AGENT_REPORTS_NO_STATE: &str = "agent_reports_no_state";
    /// The state was not reached within the timeout.
    pub const AGENT_TIMEOUT: &str = "agent_timeout";
    /// The worktree's setup still runs (ADR 0084): the CLI tries again.
    pub const SETUP_RUNNING: &str = "setup_running";
    /// The worktree's setup failed, said once.
    pub const SETUP_FAILED: &str = "setup_failed";
}

/// What the connection runs once a message is written; dropped unrun when it never is.
pub type Written = Box<dyn FnOnce() + Send>;

/// Where a Server's answers to one connection go.
pub trait ReplySink: Send + Sync {
    /// Queues `message` for the connection; says whether the connection must close.
    fn send(&self, message: ServerMessage) -> bool;

    /// [`Self::send`], running `written` once the connection has written `message`.
    fn send_then(&self, message: ServerMessage, written: Written) -> bool;
}

/// A Call as the Server serves it, in whichever form it arrived.
pub struct InboundCall {
    /// `None`: a 0.3.3 Client's `BrowseDirectory`, which names neither, compat(0.3.3).
    pub server_id: Option<ServerId>,
    /// `None`: a 0.3.3 Client's flat member that names no Session, compat(0.3.3).
    pub session_id: Option<SessionId>,
    pub request: Request,
    pub responder: Responder,
}

impl Call {
    /// This Call, answered with a [`Reply`] to `sink`.
    pub fn inbound(self, sink: Arc<dyn ReplySink>) -> InboundCall {
        InboundCall {
            server_id: Some(self.server_id),
            session_id: Some(self.session_id),
            request: self.request,
            responder: Responder::call(self.id, sink),
        }
    }
}

/// How a Call arrived, which is how it is answered.
enum Form {
    Call(u64),
    /// A 0.3.3 Client's flat member, answered with its own reply, compat(0.3.3).
    Legacy(compat::Legacy),
    /// A 0.3.3 Client's watch, each update its own message and no end, compat(0.3.3).
    LegacyWatch(compat::LegacyWatch),
}

/// The one answer a Call is owed, before its type is known: [`Respond`] is the typed
/// handle a Call's server gets. One dropped unanswered, by a panic or a path that forgot,
/// answers with [`Failure::internal`], never with silence the Client would wait on (ADR
/// 0053); to a closed connection that answer goes nowhere.
pub struct Responder {
    form: Option<Form>,
    sink: Arc<dyn ReplySink>,
}

impl Responder {
    pub fn call(id: u64, sink: Arc<dyn ReplySink>) -> Self {
        Self {
            form: Some(Form::Call(id)),
            sink,
        }
    }

    pub(crate) fn legacy(legacy: compat::Legacy, sink: Arc<dyn ReplySink>) -> Self {
        Self {
            form: Some(Form::Legacy(legacy)),
            sink,
        }
    }

    pub(crate) fn legacy_watch(watch: compat::LegacyWatch, sink: Arc<dyn ReplySink>) -> Self {
        Self {
            form: Some(Form::LegacyWatch(watch)),
            sink,
        }
    }

    fn finish(&mut self, outcome: Result<Response, Failure>) -> bool {
        let message = match self.form.take() {
            None | Some(Form::Call(0)) if outcome.is_ok() => return false,
            None | Some(Form::LegacyWatch(_)) => return false,
            Some(Form::Call(id)) => ServerMessage::Reply(Reply::last(
                id,
                outcome.and_then(|response| encoded(&response)),
            )),
            // Measured as a Call's payload, so a 0.3.3 peer is refused alike.
            Some(Form::Legacy(legacy)) => match compat::legacy_answer(
                legacy,
                outcome.and_then(|response| encoded(&response).map(|_| response)),
            ) {
                Some(message) => message,
                None => return false,
            },
        };
        self.sink.send(message)
    }

    /// Answers with `failure` before the request's method is looked at, as a Call naming
    /// another Session. Says whether the connection must close.
    pub fn fail(mut self, failure: Failure) -> bool {
        self.finish(Err(failure))
    }
}

impl Drop for Responder {
    fn drop(&mut self) {
        let owed = match &self.form {
            None | Some(Form::Call(0) | Form::LegacyWatch(_)) => false,
            Some(Form::Call(_) | Form::Legacy(_)) => true,
        };
        if owed {
            tracing::error!("a Call was dropped unanswered; answering it with an error");
            self.finish(Err(Failure::internal()));
        }
    }
}

/// What a Reply, or a 0.3.3 peer's own reply, adds around a payload stays well under this.
const REPLY_ENVELOPE_BYTES: usize = 64 * 1024;

/// `response` as a Reply's payload. One too big for a frame fails with `internal_error`
/// rather than closing the connection, so its Call is still answered once.
fn encoded(response: &Response) -> Result<EncodedPayload, Failure> {
    let payload = response.encode_payload().map_err(|error| {
        tracing::error!(%error, "a Call's response does not encode");
        Failure::internal()
    })?;
    let max = MAX_FRAME_SIZE - REPLY_ENVELOPE_BYTES;
    if payload.len() > max {
        return Err(Failure::new(
            kind::INTERNAL_ERROR,
            format!(
                "the answer cannot be sent: its {} bytes exceed the {max} a frame carries",
                payload.len()
            ),
        ));
    }
    Ok(EncodedPayload(payload))
}

/// The typed handle that answers one Call with its method's response.
pub struct Respond<T> {
    responder: Responder,
    wrap: fn(T) -> Response,
}

impl<T> Respond<T> {
    pub(crate) fn new(responder: Responder, wrap: fn(T) -> Response) -> Self {
        Self { responder, wrap }
    }

    /// Each says whether the connection must close.
    pub fn ok(self, response: T) -> bool {
        self.answer(Ok(response))
    }

    pub fn fail(self, failure: Failure) -> bool {
        self.answer(Err(failure))
    }

    pub fn answer(mut self, outcome: Result<T, Failure>) -> bool {
        let wrap = self.wrap;
        self.responder.finish(outcome.map(wrap))
    }
}

/// The typed handle that sends one watch's updates (ADR 0104), each a Reply that says
/// `more`, until [`Self::done`], [`Self::end`] or [`Self::fail`] sends the final one. One
/// dropped open answers like a dropped [`Respond`]; [`Self::forget`] drops one whose
/// connection is gone.
pub struct Watch<T> {
    responder: Responder,
    wrap: fn(T) -> Response,
}

impl<T> Watch<T> {
    pub(crate) fn new(responder: Responder, wrap: fn(T) -> Response) -> Self {
        Self { responder, wrap }
    }

    /// Sends one update; says whether the connection must close. One too large for a frame
    /// ends the watch with `internal_error`, as it would a Call's answer.
    pub fn send(&mut self, update: T) -> bool {
        self.queue(update, None)
    }

    /// [`Self::send`], running `written` once the connection has written the update, so
    /// the next can wait for it (ADR 0115).
    pub fn send_then(&mut self, update: T, written: Written) -> bool {
        self.queue(update, Some(written))
    }

    fn queue(&mut self, update: T, written: Option<Written>) -> bool {
        if !self.is_open() {
            return false;
        }
        let response = (self.wrap)(update);
        // Measured as a Call's payload, so a 0.3.3 peer is refused alike.
        let payload = match encoded(&response) {
            Ok(payload) => payload,
            Err(failure) => return self.responder.finish(Err(failure)),
        };
        let message = match &self.responder.form {
            Some(Form::Call(id)) => ServerMessage::Reply(Reply {
                id: *id,
                outcome: Ok(payload),
                more: true,
            }),
            Some(Form::LegacyWatch(watch)) => match compat::watch_update(watch, response) {
                Some(message) => message,
                None => return false,
            },
            _ => return false,
        };
        match written {
            Some(written) => self.responder.sink.send_then(message, written),
            None => self.responder.sink.send(message),
        }
    }

    /// Whether updates still go: it has not ended.
    pub fn is_open(&self) -> bool {
        self.responder.form.is_some()
    }

    /// The Call id a `Cancel` names it by; `None` for a 0.3.3 Client's, which has none.
    pub fn id(&self) -> Option<u64> {
        match self.responder.form {
            Some(Form::Call(id)) => Some(id),
            _ => None,
        }
    }

    /// The last update, in the final Reply: for a watch that comes to its end by itself.
    pub fn done(mut self, last: T) -> bool {
        let wrap = self.wrap;
        self.responder.finish(Ok(wrap(last)))
    }

    /// The final Reply to a watch its Client cancelled.
    pub fn end(mut self) -> bool {
        match self.responder.form.take() {
            Some(Form::Call(id)) => self.responder.sink.send(ServerMessage::Reply(Reply::last(
                id,
                Ok(EncodedPayload::default()),
            ))),
            _ => false,
        }
    }

    pub fn fail(mut self, failure: Failure) -> bool {
        self.responder.finish(Err(failure))
    }

    /// Drops it unanswered: its connection is gone.
    pub fn forget(mut self) {
        self.responder.form = None;
    }
}

/// A domain type a Call carries as one protobuf message (ADR 0028's conversions).
pub(crate) trait CallPayload: Sized {
    type Wire: prost::Message + Default;
    fn to_wire(&self) -> Result<Self::Wire, String>;
    fn from_wire(wire: Self::Wire) -> WireResult<Self>;
}

impl CallPayload for () {
    type Wire = pb::Empty;

    fn to_wire(&self) -> Result<pb::Empty, String> {
        Ok(pb::Empty {})
    }

    fn from_wire(_: pb::Empty) -> WireResult<Self> {
        Ok(())
    }
}

fn encode_payload<T: CallPayload>(value: &T) -> Result<Vec<u8>, String> {
    Ok(value.to_wire()?.encode_to_vec())
}

fn decode_payload<T: CallPayload>(payload: &[u8]) -> WireResult<T> {
    T::from_wire(T::Wire::decode(payload).map_err(|error| malformed(error.to_string()))?)
}

/// A Reply payload this build cannot read fails only its Call (ADR 0104).
fn decode_outcome<T: CallPayload>(outcome: Result<EncodedPayload, Failure>) -> Result<T, Failure> {
    outcome.and_then(|payload| {
        decode_payload(&payload.0).map_err(|error| {
            Failure::new(
                kind::UNDECODABLE,
                format!("this build cannot read the Server's answer ({error}); update it"),
            )
        })
    })
}

pub mod compat;
