//! What a request needs from the connection that read it, and the one way a request runs
//! off that connection's loop (ADR 0053).

use super::*;

pub(in crate::server) const SERVER_STOPPING: &str = "the Server is stopping";

/// A connection as the requests it reads see it: the Server's state, where the answers go
/// and what this Client may do. The connection lends it to every request it routes.
pub(in crate::server) struct Requester {
    pub(in crate::server) client_id: u64,
    pub(in crate::server) state: Arc<Mutex<RuntimeState>>,
    pub(in crate::server) lifecycle: Arc<ServerLifecycle>,
    pub(in crate::server) layouts: ClientLayouts,
    pub(in crate::server) outbound: ClientWriter,
    /// A local or SSH connection, which runs on the Server's host (ADR 0038).
    pub(in crate::server) may_administer: bool,
    /// A TCP or Peer-to-peer Device's key; `None` on a local connection.
    pub(in crate::server) peer_key: Option<crate::noise::PublicKey>,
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

/// The Root Directory a request reads under, or why it cannot; takes and releases the state
/// lock so the disk is read outside it.
pub(in crate::server) fn workspace_root(
    state: &Mutex<RuntimeState>,
    server_id: ServerId,
    session_id: SessionId,
    workspace_id: WorkspaceId,
) -> Result<PathBuf, String> {
    checked_root(
        &state.lock().or_abort(),
        server_id,
        session_id,
        workspace_id,
    )
}

pub(in crate::server) fn checked_root(
    state: &RuntimeState,
    server_id: ServerId,
    session_id: SessionId,
    workspace_id: WorkspaceId,
) -> Result<PathBuf, String> {
    checked_workspace(state, server_id, session_id, workspace_id)
        .map(|workspace| workspace.root_directory().to_path_buf())
}

/// The Workspace a request names, on the Server and Session it names.
pub(in crate::server) fn checked_workspace(
    state: &RuntimeState,
    server_id: ServerId,
    session_id: SessionId,
    workspace_id: WorkspaceId,
) -> Result<&condr_core::Workspace, String> {
    if server_id != state.server_id {
        Err("unknown Server".into())
    } else if session_id != state.session_id {
        Err("unknown Session".into())
    } else {
        state
            .session
            .workspace(workspace_id)
            .ok_or_else(|| "unknown Workspace".into())
    }
}
