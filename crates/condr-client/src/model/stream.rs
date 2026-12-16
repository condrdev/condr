//! The reliable Session stream (ADR 0004, ADR 0028): the event cursor, the subscription
//! that carries events past it, and the one Bootstrap a Client asks for whenever it cannot
//! go on from what it holds. What needs sending goes through `send`, which says whether it
//! went; nothing counts as asked until it did.

use super::SessionModel;
use condr_core::protocol::{ClientMessage, ServerId, SessionEvent, SessionId, UnknownMessage};
use std::time::{Duration, Instant};

/// How soon after a message this build could not read a second one ends the connection,
/// rather than loop on Bootstraps (ADR 0028).
pub const UNKNOWN_MESSAGE_WINDOW: Duration = Duration::from_secs(10);

/// Why the connection ends then. Reconnecting would only fetch the same messages again.
pub const UNREADABLE: &str = "this Device sends messages this build cannot read; update it";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Subscription {
    #[default]
    None,
    /// Asked for; the Server's `Subscribed` confirms it.
    Pending,
    Active,
}

/// Where a Session event falls against the cursor.
pub enum EventOrder {
    /// The next one, for [`SessionModel::apply_event`].
    Next(NextEvent),
    /// Another Session's, or one already applied: dropped.
    Stale,
    /// Events were lost; a Bootstrap was asked for.
    Gap,
}

/// The event right after the cursor. Only [`SessionModel::order_event`] makes one, so no
/// event applies out of order.
pub struct NextEvent {
    pub(super) sequence: u64,
    pub(super) event: Box<SessionEvent>,
}

impl NextEvent {
    pub fn sequence(&self) -> u64 {
        self.sequence
    }

    /// The event, for a Client to note what it shows before the model applies it.
    pub fn event(&self) -> &SessionEvent {
        &self.event
    }
}

impl SessionModel {
    /// Whether a message names the Server and Session this model holds; one for another is
    /// stale.
    pub fn names(&self, server_id: ServerId, session_id: SessionId) -> bool {
        self.server_id == Some(server_id) && self.session_id == Some(session_id)
    }

    /// Subscribed, with no Bootstrap on its way: what the model holds is current, and a
    /// change the Client asks for lands on it.
    pub fn synchronized(&self) -> bool {
        self.subscription == Subscription::Active && self.resync.is_none()
    }

    /// Whether a Bootstrap this model asked for is on its way.
    pub fn resynchronizing(&self) -> bool {
        self.resync.is_some()
    }

    /// Asks for the events after the cursor, unless a subscription is up or on its way.
    pub fn subscribe(&mut self, mut send: impl FnMut(ClientMessage) -> bool) {
        if self.subscription != Subscription::None {
            return;
        }
        let Some(session_id) = self.session_id else {
            return;
        };
        if send(ClientMessage::Subscribe {
            session_id,
            after_sequence: self.sequence,
        }) {
            self.subscription = Subscription::Pending;
        }
    }

    /// Asks for one Bootstrap of this Session; says whether one went now.
    pub fn request_snapshot(&mut self, send: impl FnMut(ClientMessage) -> bool) -> bool {
        let Some(session_id) = self.session_id else {
            return false;
        };
        self.request_snapshot_for(session_id, send)
    }

    fn request_snapshot_for(
        &mut self,
        session_id: SessionId,
        mut send: impl FnMut(ClientMessage) -> bool,
    ) -> bool {
        if self.resync == Some(session_id) || !send(ClientMessage::SnapshotRequest { session_id }) {
            return false;
        }
        self.resync = Some(session_id);
        true
    }

    /// Where a Session event falls against the cursor. A later one than the next means
    /// events were lost: the subscription is renewed after a fresh Bootstrap.
    pub fn order_event(
        &mut self,
        server_id: ServerId,
        session_id: SessionId,
        sequence: u64,
        event: SessionEvent,
        send: impl FnMut(ClientMessage) -> bool,
    ) -> EventOrder {
        if !self.names(server_id, session_id) {
            return EventOrder::Stale;
        }
        if sequence == self.sequence.saturating_add(1) {
            return EventOrder::Next(NextEvent {
                sequence,
                event: Box::new(event),
            });
        }
        if sequence <= self.sequence {
            return EventOrder::Stale;
        }
        self.subscription = Subscription::None;
        self.request_snapshot(send);
        EventOrder::Gap
    }

    /// The Server confirmed the subscription asked for, at `sequence`; one that does not
    /// match the cursor resynchronizes. Says whether anything changed.
    pub fn subscribed(
        &mut self,
        server_id: ServerId,
        session_id: SessionId,
        sequence: u64,
        send: impl FnMut(ClientMessage) -> bool,
    ) -> bool {
        if self.subscription != Subscription::Pending {
            return false;
        }
        if self.names(server_id, session_id) && self.sequence == sequence {
            self.subscription = Subscription::Active;
        } else {
            self.subscription = Subscription::None;
            tracing::warn!("subscription cursor did not match client state; resynchronizing");
            self.request_snapshot(send);
        }
        true
    }

    /// The Server refused the subscription, or dropped it when this Client fell behind,
    /// naming its own Session. Says whether anything changed.
    pub fn subscription_rejected(
        &mut self,
        server_id: ServerId,
        session_id: SessionId,
        reason: &str,
        send: impl FnMut(ClientMessage) -> bool,
    ) -> bool {
        if !self.recover_rejected_subscription(server_id, session_id, send) {
            return false;
        }
        tracing::warn!(
            reason,
            "the Server rejected the subscription; resynchronizing"
        );
        true
    }

    /// The Server refused the Bootstrap asked for, naming its own Session: that one is
    /// asked for instead. Says whether one went.
    pub fn snapshot_rejected(
        &mut self,
        server_id: ServerId,
        session_id: SessionId,
        reason: &str,
        send: impl FnMut(ClientMessage) -> bool,
    ) -> bool {
        if self.server_id != Some(server_id) || self.resync.is_none() {
            return false;
        }
        self.resync = None;
        self.subscription = Subscription::None;
        tracing::warn!(
            reason,
            "the Server rejected the Bootstrap; requesting a fresh snapshot"
        );
        self.request_snapshot_for(session_id, send)
    }

    /// A message from a newer protocol (ADR 0028): recovers as its stream requires and says
    /// whether anything changed, or `None` when it is the second within
    /// [`UNKNOWN_MESSAGE_WINDOW`] and the connection should end with [`UNREADABLE`].
    pub fn receive_unknown(
        &mut self,
        unknown: UnknownMessage,
        now: Instant,
        send: impl FnMut(ClientMessage) -> bool,
    ) -> Option<bool> {
        if self
            .unknown_message_at
            .is_some_and(|at| now.duration_since(at) < UNKNOWN_MESSAGE_WINDOW)
        {
            return None;
        }
        self.unknown_message_at = Some(now);
        Some(match unknown {
            // The reader already dropped the visual state and asked for a Bootstrap.
            UnknownMessage::TerminalFrame => false,
            UnknownMessage::Event { .. } => {
                self.subscription = Subscription::None;
                self.request_snapshot(send)
            }
            // It may have been a reply something waits on: recover as for a reply lost to
            // writer lag.
            UnknownMessage::Reply => match (self.server_id, self.session_id) {
                (Some(server_id), Some(session_id)) => {
                    self.recover_rejected_subscription(server_id, session_id, send)
                }
                _ => false,
            },
        })
    }

    fn recover_rejected_subscription(
        &mut self,
        server_id: ServerId,
        session_id: SessionId,
        send: impl FnMut(ClientMessage) -> bool,
    ) -> bool {
        // Writer lag may already have dropped a queued reply, so this recovers even while
        // a Bootstrap asked for another reason is on its way.
        if self.server_id != Some(server_id) {
            return false;
        }
        self.subscription = Subscription::None;
        self.recover_after_bootstrap = true;
        self.request_snapshot_for(session_id, send);
        true
    }

    /// The transport closed or was replaced: nothing sent on it is answered any more, and
    /// the subscription is asked anew. Bells go too; a Bootstrap carries them.
    pub fn connection_closed(&mut self) {
        self.subscription = Subscription::None;
        self.resync = None;
        self.recover_after_bootstrap = false;
        self.attention.clear();
    }
}

#[cfg(feature = "test-support")]
impl SessionModel {
    /// Puts the stream where a test needs it, sending nothing: subscribed or not, and with
    /// a Bootstrap of this Session on its way or not.
    pub fn force_stream(&mut self, subscribed: bool, resynchronizing: bool) {
        self.subscription = if subscribed {
            Subscription::Active
        } else {
            Subscription::None
        };
        self.resync = self.session_id.filter(|_| resynchronizing);
    }

    /// Applies `event` as if the Server had sent it, without moving the cursor, so the
    /// Server's own events still follow it.
    pub fn put_event(
        &mut self,
        event: SessionEvent,
        in_front: Option<condr_core::PaneId>,
    ) -> Result<super::AppliedEvent, String> {
        let next = NextEvent {
            sequence: self.sequence,
            event: Box::new(event),
        };
        self.apply_event(next, in_front, |_| false)
    }
}
