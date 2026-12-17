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
mod files;
mod git;
mod repository;
mod worktree;

pub use admin::{
    DeviceRevoked, RevokeDevice, SaveListen, SaveP2p, ServerClients, ServerInvite, ServerStatus,
    SetServerSettings,
};
pub use files::{
    BrowseDirectory, FileMutationDone, FileMutationRequest, PathRequest, RefreshWorkspace,
};
pub use git::{
    GitBranchesRequest, GitCommitBranchesRequest, GitCommitRequest, GitDiffRequest, GitLogRequest,
    GitOldFileRequest,
};
pub use repository::{SaveRepositorySettings, SaveRunConfigurations};
pub use worktree::WorkspaceQuery;

// The responses' domain types; a message whose domain type has another name is aliased.
use crate::{
    BrowsedDirectory, CommitDetails, DirectoryListing, FileContent, FileDiff, GitBranches, GitLog,
    OldFile,
};
/// The full ref names `GetGitCommitBranches` answers.
pub type BranchNames = Vec<String>;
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

/// The one final answer to a [`Call`].
#[derive(Clone, Debug, PartialEq)]
pub struct Reply {
    pub id: u64,
    pub outcome: Result<EncodedPayload, Failure>,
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
    /// What the request names is not there, such as a paired Device.
    pub const NOT_FOUND: &str = "not_found";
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
}

/// Where a Server's answers to one connection go.
pub trait ReplySink: Send + Sync {
    /// Queues `message` for the connection; says whether the connection must close.
    fn send(&self, message: ServerMessage) -> bool;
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

    fn finish(&mut self, outcome: Result<Response, Failure>) -> bool {
        let message = match self.form.take() {
            None | Some(Form::Call(0)) if outcome.is_ok() => return false,
            None => return false,
            Some(Form::Call(id)) => ServerMessage::Reply(Reply {
                id,
                outcome: outcome.and_then(|response| {
                    response
                        .encode_payload()
                        .map(EncodedPayload)
                        .map_err(|error| {
                            tracing::error!(%error, "a Call's response does not encode");
                            Failure::internal()
                        })
                }),
            }),
            Some(Form::Legacy(legacy)) => match compat::legacy_answer(legacy, outcome) {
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
            None | Some(Form::Call(0)) => false,
            Some(Form::Call(_) | Form::Legacy(_)) => true,
        };
        if owed {
            tracing::error!("a Call was dropped unanswered; answering it with an error");
            self.finish(Err(Failure::internal()));
        }
    }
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
