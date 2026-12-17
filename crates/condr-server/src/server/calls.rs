//! The Calls a connection reads (ADR 0104): the one place their Server and Session are
//! checked, a Call naming another answered with `stale_session`, and each routed by its
//! service to the module that serves it.

use super::*;
use condr_core::protocol::{Failure, InboundCall, ReplySink, Request, kind};

impl ReplySink for ClientWriter {
    fn send(&self, message: ServerMessage) -> bool {
        queue_message(self, message)
    }
}

pub(super) fn serve(requester: &Requester, call: InboundCall) -> bool {
    let InboundCall {
        server_id,
        session_id,
        request,
        responder,
    } = call;
    if let Err(message) = addressed(&requester.state, server_id, session_id) {
        return responder.fail(Failure::new(kind::STALE_SESSION, message));
    }
    match request {
        Request::Git(request) => {
            workspace_git::requests::serve(requester, request.into_call(responder))
        }
    }
}

/// Whether a request names this Server and its Session. Neither changes while the Server
/// runs, so the Workspace lookup that follows need not share this lock.
pub(super) fn addressed(
    state: &Mutex<RuntimeState>,
    server_id: ServerId,
    session_id: SessionId,
) -> Result<(), String> {
    let state = state.lock().or_abort();
    if server_id != state.server_id {
        Err("unknown Server".into())
    } else if session_id != state.session_id {
        Err("unknown Session".into())
    } else {
        Ok(())
    }
}
