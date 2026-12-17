//! Where everything a Device's features send its Server goes: the connection's queue while
//! it is up, the Server and Session the requests name, and the request and Call ids their
//! answers carry back. No GPUI in it, so a feature's core sends through it in a unit test too.

use condr_core::WorkspaceId;
use condr_core::protocol::{Call, ClientMessage, Request, ServerId, SessionId, WorkspaceRequest};
use std::sync::mpsc::Sender;

pub(in crate::app) struct Outbox {
    /// The connection's queue, there exactly while the connection is up (a Bootstrap made
    /// it Connected, nothing has ended it); `None` sends nothing.
    pub(in crate::app) queue: Option<Sender<ClientMessage>>,
    /// The Server and Session of the last Bootstrap, which requests name.
    address: Option<(ServerId, SessionId)>,
    next_request_id: u64,
}

impl Default for Outbox {
    fn default() -> Self {
        Self {
            queue: None,
            address: None,
            next_request_id: 1,
        }
    }
}

impl Outbox {
    /// A Bootstrap named the Server and Session the requests go to.
    pub(in crate::app) fn address(&mut self, server_id: ServerId, session_id: SessionId) {
        self.address = Some((server_id, session_id));
    }

    /// Queues `message` while the connection is up. Says whether it went.
    pub(in crate::app) fn send(&self, message: ClientMessage) -> bool {
        self.queue
            .as_ref()
            .is_some_and(|queue| queue.send(message).is_ok())
    }

    /// Sends what `build` makes of the Server, the Session and a fresh request id while
    /// the connection is up, and returns that id once the message is on its way.
    pub(in crate::app) fn request(
        &mut self,
        build: impl FnOnce(ServerId, SessionId, u64) -> ClientMessage,
    ) -> Option<u64> {
        let (server_id, session_id) = self.address?;
        self.queue.as_ref()?;
        let request_id = self.next_request_id();
        self.send(build(server_id, session_id, request_id))
            .then_some(request_id)
    }

    /// Sends `request` about the Workspace `workspace_id`, as [`Self::request`].
    pub(in crate::app) fn workspace(
        &mut self,
        workspace_id: WorkspaceId,
        request: WorkspaceRequest,
    ) -> Option<u64> {
        self.request(
            |server_id, session_id, request_id| ClientMessage::Workspace {
                server_id,
                session_id,
                request_id,
                workspace_id,
                request,
            },
        )
    }

    /// Sends `request` as a Call (ADR 0104), as [`Self::request`]; its answer carries the
    /// id back.
    pub(in crate::app) fn call(&mut self, request: impl Into<Request>) -> Option<u64> {
        self.request(|server_id, session_id, id| {
            ClientMessage::Call(Call {
                id,
                server_id,
                session_id,
                request: request.into(),
            })
        })
    }

    /// Sends `request` as a Call that asks for no answer (id 0): success is silence, and a
    /// failure comes back as one that answers no Call. Says whether it went.
    pub(in crate::app) fn call_unanswered(&self, request: impl Into<Request>) -> bool {
        self.ids().is_some_and(|(server_id, session_id)| {
            self.send(ClientMessage::Call(Call {
                id: 0,
                server_id,
                session_id,
                request: request.into(),
            }))
        })
    }

    /// The Server and Session a request without a request id names, while the
    /// connection is up.
    pub(in crate::app) fn ids(&self) -> Option<(ServerId, SessionId)> {
        self.queue.as_ref().and(self.address)
    }

    /// The next request id, which is never 0.
    pub(in crate::app) fn next_request_id(&mut self) -> u64 {
        let request_id = self.next_request_id;
        self.next_request_id = request_id.wrapping_add(1).max(1);
        request_id
    }

    /// An Outbox on a connection that is up, Bootstrapped by Server 7's Session 3, and
    /// what it sent.
    #[cfg(test)]
    pub(in crate::app) fn connected() -> (Self, std::sync::mpsc::Receiver<ClientMessage>) {
        let (outgoing, sent) = std::sync::mpsc::channel();
        let mut outbox = Self {
            queue: Some(outgoing),
            ..Self::default()
        };
        outbox.address(ServerId(7), SessionId(3));
        (outbox, sent)
    }

    /// Ends the transport, telling the Server this Client leaves rather than dropped.
    pub(in crate::app) fn detach(&mut self) {
        if let Some(queue) = self.queue.take() {
            let _ = queue.send(ClientMessage::Detach);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_names_the_bootstraps_server_and_session_and_a_fresh_id() {
        let (mut outbox, sent) = Outbox::connected();
        let ids: Vec<_> = (0..2)
            .map(|_| {
                outbox.request(|server_id, _, request_id| ClientMessage::Task {
                    server_id,
                    request_id,
                    command: condr_core::TaskCommand::List { archived: false },
                })
            })
            .collect();
        assert_eq!(ids, [Some(1), Some(2)]);
        assert!(matches!(
            sent.try_recv(),
            Ok(ClientMessage::Task {
                server_id: ServerId(7),
                request_id: 1,
                ..
            })
        ));
    }

    #[test]
    fn nothing_goes_out_without_a_connection_or_a_bootstrap() {
        let mut detached = Outbox::default();
        detached.address(ServerId(7), SessionId(3));
        assert_eq!(detached.request(|_, _, _| ClientMessage::Detach), None);
        assert_eq!(detached.ids(), None);

        let (outgoing, sent) = std::sync::mpsc::channel();
        let mut unaddressed = Outbox {
            queue: Some(outgoing),
            ..Outbox::default()
        };
        assert_eq!(unaddressed.request(|_, _, _| ClientMessage::Detach), None);
        unaddressed.detach();
        assert!(matches!(sent.try_recv(), Ok(ClientMessage::Detach)));
        assert!(unaddressed.queue.is_none());
    }
}
