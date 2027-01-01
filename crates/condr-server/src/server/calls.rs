//! The Calls a connection reads (ADR 0104): the one place their Server and Session are
//! checked, a Call naming another answered with `stale_session`, and each routed by its
//! service to the module that serves it.

use super::*;
use condr_core::protocol::{Failure, InboundCall, ReplySink, Request, Written, kind};

impl ReplySink for ClientWriter {
    fn send(&self, message: ServerMessage) -> bool {
        queue_message(self, message)
    }

    fn send_then(&self, message: ServerMessage, written: Written) -> bool {
        let queued = frame_message(&message)
            .map_err(|_| ReliableSendError::Disconnected)
            .and_then(|data| self.send_reliable_then(data, written));
        queued == Err(ReliableSendError::Disconnected)
    }
}

pub(super) fn serve(requester: &Requester, call: InboundCall) -> bool {
    let InboundCall {
        server_id,
        session_id,
        request,
        responder,
    } = call;
    let checked = match (server_id, session_id) {
        (Some(server_id), Some(session_id)) => addressed(&requester.state, server_id, session_id),
        // A 0.3.3 Client's request that names only the Server, or neither, compat(0.3.3).
        (Some(server_id), None) => served_here(&requester.state, server_id),
        (None, _) => Ok(()),
    };
    if let Err(message) = checked {
        return responder.fail(Failure::new(kind::STALE_SESSION, message));
    }
    match request {
        Request::Git(request) => {
            workspace_git::requests::serve(requester, request.into_call(responder))
        }
        Request::Files(request) => files::serve(requester, request.into_call(responder)),
        Request::Worktree(request) => worktrees::serve(requester, request.into_call(responder)),
        Request::Repository(request) => {
            repository_settings::serve(requester, request.into_call(responder))
        }
        Request::Admin(request) => admin::serve(requester, request.into_call(responder)),
        // A build without the store serves no Tasks, as a Server that predates them.
        Request::Task(_) if requester.state.lock().or_abort().tasks.is_none() => {
            responder.fail(Failure::unsupported())
        }
        Request::Task(request) => tasks::serve(requester, request.into_call(responder)),
        // A build without the store serves no Teams, as a Server that predates them.
        Request::Team(_) if requester.state.lock().or_abort().teams.is_none() => {
            responder.fail(Failure::unsupported())
        }
        Request::Team(request) => teams::serve(requester, request.into_call(responder)),
        // Its Team is kept by what keeps Teams.
        Request::Group(_) if requester.state.lock().or_abort().teams.is_none() => {
            responder.fail(Failure::unsupported())
        }
        Request::Group(request) => groups::serve(requester, request.into_call(responder)),
        Request::Agent(request) => agents::serve(requester, request.into_call(responder)),
        Request::Chat(request) => chats::serve(requester, request.into_call(responder)),
        Request::Layout(request) => layout::serve(requester, request.into_call(responder)),
        Request::Pane(request) => terminal_state::serve(requester, request.into_call(responder)),
    }
}

/// Ends the watch `id` with its final Reply; one already ended is answered already.
pub(super) fn cancel(requester: &Requester, id: u64) -> bool {
    let mut state = requester.state.lock().or_abort();
    if let Some(watch) = state.take_group_watch(requester.client_id, id) {
        return watch.end();
    }
    if let Some(watch) = state.take_chat_watch(requester.client_id, id) {
        return watch.end();
    }
    if let Some(watch) = state.cancel_handover(requester.client_id, id) {
        return watch.end();
    }
    match state.take_task_watch(requester.client_id, id) {
        Some(watch) => watch.end(),
        None => false,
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

fn served_here(state: &Mutex<RuntimeState>, server_id: ServerId) -> Result<(), String> {
    if server_id == state.lock().or_abort().server_id {
        Ok(())
    } else {
        Err("unknown Server".into())
    }
}
