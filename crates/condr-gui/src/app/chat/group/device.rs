//! What this Client watches and asks of a Device's group chats (ADR 0120): a watch for each
//! on screen, and the messages not answered yet, sent again after a reconnect. What a group
//! chat holds is its view's.

use super::super::device::BY;
use super::super::watches::PaneWatches;
use crate::app::outbox::Outbox;
use condr_core::chat::MessageId;
use condr_core::protocol::{GroupRequest, GroupSend, GroupStart, GroupTarget};
use condr_core::{PaneId, WorkspaceId};
use std::collections::HashSet;

/// `group`, and the user who acts on it.
pub(in crate::app) const fn target(group: PaneId) -> GroupTarget {
    GroupTarget::of(group, BY)
}

#[derive(Default)]
pub(in crate::app) struct DeviceGroups {
    /// The Server's `Welcome` named `GroupService`'s methods.
    pub(in crate::app) supported: bool,
    watches: PaneWatches,
    /// The messages the Server has not answered, in the order sent, and the Call each went
    /// with on this connection.
    sending: Vec<(Option<u64>, GroupSend)>,
}

impl DeviceGroups {
    /// The stream is gone, with every answer it held.
    pub(in crate::app) fn connection_closed(&mut self) {
        self.supported = false;
        self.watches.closed();
        for (call, _) in &mut self.sending {
            *call = None;
        }
    }

    /// A Bootstrap arrived: every watch is opened again, and brings its group whole, and what
    /// the last connection took no answer for is sent again, which the Server takes once.
    pub(in crate::app) fn bootstrapped(&mut self, outbox: &mut Outbox) {
        let supported = self.supported;
        self.watches
            .reopen(outbox, |outbox, group| open(outbox, supported, group));
        for (call, message) in self.sending.iter_mut().filter(|(call, _)| call.is_none()) {
            *call = outbox.call(GroupRequest::SendGroupMessage(message.clone()));
        }
    }

    /// Watches each of `shown`, the group chats on screen, and cancels the watch of any other.
    pub(in crate::app) fn watch(&mut self, outbox: &mut Outbox, shown: HashSet<PaneId>) {
        let supported = self.supported;
        self.watches.show(outbox, shown, |outbox, group| {
            open(outbox, supported, group)
        });
    }

    pub(in crate::app) fn watch_again(&mut self, outbox: &mut Outbox, group: PaneId) {
        let supported = self.supported;
        self.watches.again(outbox, group, |outbox, group| {
            open(outbox, supported, group)
        });
    }

    pub(in crate::app) fn is_watch(&self, group: PaneId, id: u64) -> bool {
        self.watches.is(group, id)
    }

    pub(in crate::app) fn watch_ended(&mut self, outbox: &Outbox, group: PaneId) {
        self.watches.ended(outbox, group);
    }

    /// Sends `message`, now or once the connection is back.
    pub(in crate::app) fn send(&mut self, outbox: &mut Outbox, message: GroupSend) {
        let call = outbox.call(GroupRequest::SendGroupMessage(message.clone()));
        self.sending.push((call, message));
    }

    /// The Server answered for the message `id`, which is not sent again.
    pub(in crate::app) fn sent(&mut self, id: MessageId) {
        self.sending.retain(|(_, message)| message.id != id);
    }

    /// Starts the Team `team` in `workspace`; the Call it went with.
    pub(in crate::app) fn start(
        &mut self,
        outbox: &mut Outbox,
        team: String,
        workspace: WorkspaceId,
    ) -> Option<u64> {
        outbox.call(GroupRequest::StartGroup(GroupStart {
            team,
            workspace: Some(workspace),
            message: None,
            by: BY,
        }))
    }

    /// Forgets every group chat but `groups`.
    pub(in crate::app) fn retain(&mut self, groups: &HashSet<PaneId>) {
        self.sending.retain(|(_, message)| {
            let group = message.target.group;
            group.is_some_and(|group| groups.contains(&group))
        });
    }
}

fn open(outbox: &mut Outbox, supported: bool, group: PaneId) -> Option<u64> {
    let watch = GroupRequest::WatchGroup(target(group));
    supported.then(|| outbox.call(watch)).flatten()
}

#[cfg(test)]
mod tests {
    // Not `super::*`: the app module's glob brings in GPUI's `#[test]` macro.
    use super::{DeviceGroups, target};
    use crate::app::outbox::Outbox;
    use condr_core::PaneId;
    use condr_core::chat::{MessageId, MessagePart};
    use condr_core::protocol::{Call, ClientMessage, GroupRequest, GroupSend, Request};

    /// A message without an answer is sent again on the next connection, with its watch.
    #[test]
    fn a_lost_connection_takes_no_message_along() {
        let (mut outbox, outgoing) = Outbox::connected();
        let mut groups = DeviceGroups {
            supported: true,
            ..DeviceGroups::default()
        };
        let group = PaneId::from_u64(4);
        let message = |id| GroupSend {
            target: target(group),
            id: MessageId::from_u128(id),
            parts: vec![MessagePart::Text("go on".into())],
            to: Vec::new(),
            reply_to: None,
            steer: true,
        };
        groups.watch(&mut outbox, [group].into());
        groups.send(&mut outbox, message(1));
        groups.send(&mut outbox, message(2));
        groups.sent(MessageId::from_u128(1));
        assert_eq!(outgoing.try_iter().count(), 3);

        groups.connection_closed();
        groups.supported = true;
        groups.bootstrapped(&mut outbox);
        let sent: Vec<GroupRequest> = outgoing
            .try_iter()
            .map(|message| match message {
                ClientMessage::Call(Call {
                    request: Request::Group(request),
                    ..
                }) => request,
                other => panic!("a group Call, not {other:?}"),
            })
            .collect();
        assert_eq!(
            sent,
            [
                GroupRequest::WatchGroup(target(group)),
                GroupRequest::SendGroupMessage(message(2)),
            ]
        );
    }
}
