//! What a request needs from the connection that read it, and the one way a request runs
//! off that connection's loop (ADR 0053).

use super::*;
use condr_core::protocol::{Failure, ReplySink, Respond, kind};

const SERVER_STOPPING: &str = "the Server is stopping";

/// A connection as the requests it reads see it: the Server's state, where the answers go
/// and what this Client may do. The connection lends it to every request it routes.
pub(in crate::server) struct Requester {
    pub(in crate::server) client_id: u64,
    pub(in crate::server) state: Arc<Mutex<RuntimeState>>,
    pub(in crate::server) lifecycle: Arc<ServerLifecycle>,
    pub(in crate::server) layouts: ClientLayouts,
    pub(in crate::server) outbound: ClientWriter,
    /// `outbound`, as a Call's answers reach it.
    pub(in crate::server) replies: Arc<dyn ReplySink>,
    /// A local or SSH connection, which runs on the Server's host (ADR 0038).
    pub(in crate::server) may_administer: bool,
    /// A TCP or Peer-to-peer Device's key; `None` on a local connection.
    pub(in crate::server) peer_key: Option<condr_client::PublicKey>,
    /// The Client asked this Server to stop or restart: it stops once this connection is
    /// closed.
    pub(in crate::server) stops_server: AtomicBool,
}

/// Whether stopping the Server waits for a request that runs off the loop.
pub(in crate::server) enum Shutdown {
    /// It writes what the Server must still record, a file or an approval: stopping waits
    /// for it, and a stopping Server refuses it.
    Waits,
    /// It reads, or waits on the network: stopping leaves it, so a hung mount or a slow
    /// remote never holds the Server up.
    Abandons,
}

impl Requester {
    /// Queues `message` for this Client. Says whether the connection must close.
    pub(in crate::server) fn answer(&self, message: ServerMessage) -> bool {
        queue_message(&self.outbound, message)
    }

    /// Runs `work` on its own thread, since a request that reads the disk, Git or the
    /// network must not stall the loop that also carries the Client's terminal input, and
    /// queues what it returns. A panic in it answers with `failed` instead, never with
    /// silence the Client would wait on. `None` from either means the work answered
    /// itself. Says whether the connection must close.
    pub(in crate::server) fn off_loop<T: Into<Option<ServerMessage>>>(
        &self,
        shutdown: Shutdown,
        work: impl FnOnce() -> T + Send + 'static,
        failed: impl FnOnce(String) -> T + Send + 'static,
    ) -> bool {
        let operation = match shutdown {
            Shutdown::Waits => match self.lifecycle.begin_operation() {
                Some(operation) => Some(operation),
                None => {
                    return failed(SERVER_STOPPING.into())
                        .into()
                        .is_some_and(|message| self.answer(message));
                }
            },
            Shutdown::Abandons => None,
        };
        let outbound = self.outbound.clone();
        thread::spawn(move || {
            let _operation = operation;
            if let Some(message) = answer_or_fail(work, failed).into() {
                queue_message(&outbound, message);
            }
        });
        false
    }
}

impl Requester {
    /// Runs `work` on its own thread, as [`Self::off_loop`] does, and answers the Call
    /// with what it returns; a panic answers with [`Failure::internal`]. Says whether the
    /// connection must close.
    pub(in crate::server) fn off_loop_call<T: Send + 'static>(
        &self,
        shutdown: Shutdown,
        respond: Respond<T>,
        work: impl FnOnce() -> Result<T, Failure> + Send + 'static,
    ) -> bool {
        self.off_loop_respond(shutdown, respond, move |respond| {
            respond.answer(answer_or_fail(work, |_| Err(Failure::internal())));
        })
    }

    /// Hands the Call's `respond` to `serve` on its own thread, as [`Self::off_loop_call`]
    /// does, for work that answers before it lets go of what it holds; a panic in it is
    /// answered as [`Respond`] answers one dropped. Says whether the connection must
    /// close.
    pub(in crate::server) fn off_loop_respond<T: Send + 'static>(
        &self,
        shutdown: Shutdown,
        respond: Respond<T>,
        serve: impl FnOnce(Respond<T>) + Send + 'static,
    ) -> bool {
        let operation = match shutdown {
            Shutdown::Waits => match self.lifecycle.begin_operation() {
                Some(operation) => Some(operation),
                None => return respond.fail(Failure::new(kind::SERVER_STOPPING, SERVER_STOPPING)),
            },
            Shutdown::Abandons => None,
        };
        thread::spawn(move || {
            let _operation = operation;
            serve(respond);
        });
        false
    }
}

/// The Root Directory a request reads under, or why it cannot; takes and releases the state
/// lock so the disk is read outside it.
pub(in crate::server) fn workspace_root(
    state: &Mutex<RuntimeState>,
    workspace_id: WorkspaceId,
) -> Result<PathBuf, String> {
    checked_root(&state.lock().or_abort(), workspace_id)
}

/// [`checked_root`]'s only refusal, as a Call's failure.
pub(in crate::server) fn unknown_workspace(message: String) -> Failure {
    Failure::new(kind::WORKSPACE_NOT_FOUND, message)
}

pub(in crate::server) fn checked_root(
    state: &RuntimeState,
    workspace_id: WorkspaceId,
) -> Result<PathBuf, String> {
    checked_workspace(state, workspace_id).map(|workspace| workspace.root_directory().to_path_buf())
}

/// The Workspace a request names; [`calls`] has checked its Server and Session.
pub(in crate::server) fn checked_workspace(
    state: &RuntimeState,
    workspace_id: WorkspaceId,
) -> Result<&condr_core::Workspace, String> {
    state
        .session
        .workspace(workspace_id)
        .ok_or_else(|| "unknown Workspace".into())
}
