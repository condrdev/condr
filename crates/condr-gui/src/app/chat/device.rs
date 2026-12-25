//! What this Client watches and asks of a Device's Chats (ADR 0115): a watch for each Chat
//! on screen, opened again from where the Client stands; the messages not answered yet,
//! sent again after a reconnect; the Pane it says it looks at; and the Requests it fetches
//! whole. What a Chat holds is its view's.

use crate::app::outbox::Outbox;
use condr_core::PaneId;
use condr_core::chat::{
    ChatPosition, ChatUpdate, EntryId, MessageId, MessagePart, Origin, RequestContent,
};
use condr_core::protocol::{
    Caller, ChatActor, ChatRequest, ChatRequestPart, ChatRequestPartQuery, ChatSend, ChatWatch,
    ClientMessage, Failure,
};
use std::collections::{HashMap, HashSet};

/// The user, in the desktop app, whom the Server records as the sender.
pub(in crate::app) const BY: Caller = Caller::app(Origin::Desktop);

pub(in crate::app) fn actor(pane: PaneId) -> ChatActor {
    ChatActor { pane, by: BY }
}

/// A whole Request holds a plan or a diff; one past this is not one.
const MAX_REQUEST_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Default)]
pub(in crate::app) struct DeviceChats {
    /// The Server's `Welcome` named `ChatService`'s methods.
    pub(in crate::app) supported: bool,
    /// The Chats on screen, whether or not there is a connection to watch them over.
    shown: HashSet<PaneId>,
    /// The `WatchChat` Call of each Chat on screen; `None` once the Server ended it, so it is
    /// not asked again before a Bootstrap or a Retry.
    watches: HashMap<PaneId, Option<u64>>,
    /// How far this Client has seen each Chat it ever showed.
    positions: HashMap<PaneId, ChatPosition>,
    /// The messages the Server has not answered, in the order sent, and the Call each went
    /// with on this connection.
    sending: Vec<(Option<u64>, ChatSend)>,
    /// The Pane last said to be looked at.
    looking: Option<PaneId>,
    /// The Requests on their way whole, by the bytes that are here.
    requests: HashMap<(PaneId, EntryId), Vec<u8>>,
    /// What is written in each Chat and not sent, which the GUI state file keeps (ADR 0023).
    pub(in crate::app) drafts: HashMap<PaneId, Vec<MessagePart>>,
}

impl DeviceChats {
    /// The stream is gone, and every answer and watch with it; what was sent goes again.
    pub(in crate::app) fn connection_closed(&mut self) {
        self.supported = false;
        self.watches.clear();
        self.looking = None;
        self.requests.clear();
        for (call, _) in &mut self.sending {
            *call = None;
        }
    }

    /// A Bootstrap arrived: every watch is opened again from where this Client stands, and
    /// what the last connection took no answer for is sent again, which queues it once.
    pub(in crate::app) fn bootstrapped(&mut self, outbox: &mut Outbox) {
        for id in self.watches.drain().filter_map(|(_, id)| id) {
            outbox.send(ClientMessage::Cancel { id });
        }
        self.watch(outbox, self.shown.clone());
        for (call, message) in self.sending.iter_mut().filter(|(call, _)| call.is_none()) {
            *call = outbox.call(ChatRequest::SendChatMessage(message.clone()));
        }
    }

    /// Watches each of `shown`, the Chats on screen, and cancels the watch of any other.
    pub(in crate::app) fn watch(&mut self, outbox: &mut Outbox, shown: HashSet<PaneId>) {
        self.watches.retain(|pane, id| {
            let wanted = shown.contains(pane);
            if let (false, Some(id)) = (wanted, id) {
                outbox.send(ClientMessage::Cancel { id: *id });
            }
            wanted
        });
        for pane in &shown {
            if !self.watches.contains_key(pane) {
                self.open_watch(outbox, *pane);
            }
        }
        self.shown = shown;
    }

    /// Opens `pane`'s watch again, from the start when the Client missed some text.
    pub(in crate::app) fn watch_again(&mut self, outbox: &mut Outbox, pane: PaneId, whole: bool) {
        if whole {
            self.positions.remove(&pane);
        }
        if let Some(Some(id)) = self.watches.remove(&pane) {
            outbox.send(ClientMessage::Cancel { id });
        }
        self.open_watch(outbox, pane);
    }

    fn open_watch(&mut self, outbox: &mut Outbox, pane: PaneId) {
        if !self.supported {
            return;
        }
        let position = self.positions.get(&pane).copied();
        if let Some(id) = outbox.call(ChatRequest::WatchChat(ChatWatch { pane, position })) {
            self.watches.insert(pane, Some(id));
        }
    }

    /// An update or the end of the watch `id` of `pane`; whether it is the current one.
    pub(in crate::app) fn watch_answered(
        &mut self,
        pane: PaneId,
        id: u64,
        outcome: &Result<ChatUpdate, Failure>,
    ) -> bool {
        if self.watches.get(&pane) != Some(&Some(id)) {
            return false;
        }
        match outcome {
            Ok(update) => {
                self.positions.insert(pane, update.position);
            }
            Err(failure) => {
                tracing::debug!(%failure, "a Chat's watch ended");
                self.watches.insert(pane, None);
            }
        }
        true
    }

    /// Sends `message`, now or once the connection is back.
    pub(in crate::app) fn send(&mut self, outbox: &mut Outbox, message: ChatSend) {
        let call = outbox.call(ChatRequest::SendChatMessage(message.clone()));
        self.sending.push((call, message));
    }

    /// The Server answered for the message `id`, which is not sent again.
    pub(in crate::app) fn sent(&mut self, id: MessageId) {
        self.sending.retain(|(_, message)| message.id != id);
    }

    /// Says which Pane this Client looks at, when that changed. A terminal says so with its
    /// focus, and a Server without Chats knows no such message.
    pub(in crate::app) fn look(&mut self, outbox: &Outbox, pane: Option<PaneId>) {
        if !self.supported || self.looking == pane {
            return;
        }
        if let Some((server_id, session_id)) = outbox.ids()
            && outbox.send(ClientMessage::Looking {
                server_id,
                session_id,
                pane,
            })
        {
            self.looking = pane;
        }
    }

    /// Fetches a Request that came cut, unless it is on its way.
    pub(in crate::app) fn fetch_request(
        &mut self,
        outbox: &mut Outbox,
        pane: PaneId,
        request: EntryId,
    ) {
        let slot = (pane, request);
        if self.requests.contains_key(&slot) {
            return;
        }
        let (pane, request) = slot.clone();
        if outbox
            .call(ChatRequest::GetChatRequest(ChatRequestPartQuery {
                pane,
                request,
                offset: 0,
            }))
            .is_some()
        {
            self.requests.insert(slot, Vec::new());
        }
    }

    /// A part of a Request: the Request once it is whole, or why it is not to be had.
    pub(in crate::app) fn request_part(
        &mut self,
        outbox: &mut Outbox,
        query: ChatRequestPartQuery,
        outcome: Result<ChatRequestPart, Failure>,
    ) -> Option<Result<RequestContent, String>> {
        let slot = (query.pane, query.request.clone());
        let have = self.requests.get_mut(&slot)?;
        if have.len() as u64 != query.offset {
            return None;
        }
        let part = match outcome {
            Ok(part) => part,
            Err(failure) => {
                self.requests.remove(&slot);
                return Some(Err(failure.message));
            }
        };
        have.extend_from_slice(&part.data);
        let here = have.len() as u64;
        if here < part.total && !part.data.is_empty() && part.total <= MAX_REQUEST_BYTES {
            let next = outbox.call(ChatRequest::GetChatRequest(ChatRequestPartQuery {
                offset: here,
                ..query
            }));
            if next.is_none() {
                self.requests.remove(&slot);
            }
            return None;
        }
        let bytes = self.requests.remove(&slot)?;
        Some(condr_core::protocol::decode_chat_request(&bytes))
    }

    /// Forgets every Chat but `chats`. What is written in one stays as long as its Pane is
    /// in `panes`: the conversation may be in a terminal meanwhile.
    pub(in crate::app) fn retain(&mut self, chats: &HashSet<PaneId>, panes: &HashSet<PaneId>) {
        self.positions.retain(|pane, _| chats.contains(pane));
        self.sending
            .retain(|(_, message)| chats.contains(&message.pane));
        self.requests.retain(|(pane, _), _| chats.contains(pane));
        self.drafts.retain(|pane, _| panes.contains(pane));
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: the app module's glob brings in GPUI's `#[test]` macro.
    use super::{BY, DeviceChats};
    use crate::app::outbox::Outbox;
    use condr_core::PaneId;
    use condr_core::chat::{
        ChatPosition, ChatUpdate, EntryId, MessageId, MessagePart, RequestContent, RequestKind,
        RequestState,
    };
    use condr_core::protocol::{
        Call, ChatRequest, ChatRequestPart, ChatSend, ClientMessage, Failure, Request,
        encode_chat_request,
    };
    use std::collections::HashSet;
    use std::sync::mpsc::Receiver;

    fn panes(ids: &[u64]) -> HashSet<PaneId> {
        ids.iter().copied().map(PaneId::from_u64).collect()
    }

    fn sent(outbox: &Receiver<ClientMessage>) -> Vec<ClientMessage> {
        outbox.try_iter().collect()
    }

    fn call(message: &ClientMessage) -> (u64, &ChatRequest) {
        match message {
            ClientMessage::Call(Call {
                id,
                request: Request::Chat(request),
                ..
            }) => (*id, request),
            other => panic!("a Chat Call, not {other:?}"),
        }
    }

    fn update(epoch: u64, revision: u64) -> ChatUpdate {
        ChatUpdate {
            position: ChatPosition { epoch, revision },
            ..ChatUpdate::default()
        }
    }

    #[test]
    fn a_chat_is_watched_while_on_screen_and_again_from_where_the_client_stands() {
        let (mut outbox, outgoing) = Outbox::connected();
        let mut chats = DeviceChats::default();
        let pane = PaneId::from_u64(4);
        chats.watch(&mut outbox, panes(&[4]));
        assert!(
            sent(&outgoing).is_empty(),
            "a Server without Chats has none"
        );

        chats.supported = true;
        chats.watch(&mut outbox, panes(&[4]));
        let messages = sent(&outgoing);
        let (id, request) = call(&messages[0]);
        assert!(matches!(request, ChatRequest::WatchChat(watch) if watch.position.is_none()));

        assert!(chats.watch_answered(pane, id, &Ok(update(9, 3))));
        chats.watch(&mut outbox, panes(&[4]));
        assert!(sent(&outgoing).is_empty(), "a watch is opened once");

        chats.watch(&mut outbox, panes(&[]));
        assert!(matches!(
            sent(&outgoing)[..],
            [ClientMessage::Cancel { id: cancelled }] if cancelled == id
        ));
        assert!(
            !chats.watch_answered(pane, id, &Ok(update(9, 4))),
            "a late update of a cancelled watch is not applied"
        );

        chats.watch(&mut outbox, panes(&[4]));
        let messages = sent(&outgoing);
        let (again, request) = call(&messages[0]);
        let from = |request: &ChatRequest| match request {
            ChatRequest::WatchChat(watch) => watch.position,
            other => panic!("a watch, not {other:?}"),
        };
        let position = Some(ChatPosition {
            epoch: 9,
            revision: 3,
        });
        assert_eq!(from(request), position);

        // A Bootstrap on the same connection, and one after a reconnect.
        chats.bootstrapped(&mut outbox);
        let messages = sent(&outgoing);
        assert!(matches!(messages[0], ClientMessage::Cancel { id } if id == again));
        assert_eq!(from(call(&messages[1]).1), position);
        chats.connection_closed();
        chats.supported = true;
        chats.bootstrapped(&mut outbox);
        assert_eq!(from(call(&sent(&outgoing)[0]).1), position);

        // Text went missing: whole again.
        chats.watch_again(&mut outbox, pane, true);
        let messages = sent(&outgoing);
        assert_eq!(from(call(&messages[1]).1), None);
    }

    #[test]
    fn a_message_without_an_answer_is_sent_again_once_the_connection_is_back() {
        let (mut outbox, outgoing) = Outbox::connected();
        let mut chats = DeviceChats::default();
        let message = |id: u128| ChatSend {
            pane: PaneId::from_u64(4),
            id: MessageId::from_u128(id),
            parts: vec![MessagePart::Text("go on".into())],
            steer: false,
            by: BY,
        };
        chats.send(&mut outbox, message(1));
        chats.send(&mut outbox, message(2));
        chats.sent(MessageId::from_u128(1));
        chats.bootstrapped(&mut outbox);
        assert_eq!(sent(&outgoing).len(), 2, "its answer may still come here");

        chats.connection_closed();
        chats.bootstrapped(&mut outbox);
        let messages = sent(&outgoing);
        assert_eq!(messages.len(), 1);
        assert!(matches!(
            call(&messages[0]).1,
            ChatRequest::SendChatMessage(sent) if sent.id == MessageId::from_u128(2)
        ));
    }

    #[test]
    fn only_a_server_with_chats_hears_which_pane_is_looked_at_and_only_on_a_change() {
        let (outbox, outgoing) = Outbox::connected();
        let mut chats = DeviceChats::default();
        let pane = Some(PaneId::from_u64(4));
        chats.look(&outbox, pane);
        assert!(sent(&outgoing).is_empty());

        chats.supported = true;
        chats.look(&outbox, pane);
        chats.look(&outbox, pane);
        chats.look(&outbox, None);
        let looked: Vec<_> = sent(&outgoing)
            .into_iter()
            .map(|message| match message {
                ClientMessage::Looking { pane, .. } => pane,
                other => panic!("Looking, not {other:?}"),
            })
            .collect();
        assert_eq!(looked, [pane, None]);
    }

    #[test]
    fn a_cut_request_is_put_together_from_its_parts() {
        let (mut outbox, outgoing) = Outbox::connected();
        let mut chats = DeviceChats::default();
        let pane = PaneId::from_u64(4);
        let whole = RequestContent {
            kind: RequestKind::PlanReview {
                plan: "a plan".repeat(100),
            },
            options: Vec::new(),
            blocking: true,
            state: RequestState::Waiting,
        };
        let bytes = encode_chat_request(&whole);
        let id = EntryId::new("r1");
        chats.fetch_request(&mut outbox, pane, id.clone());
        chats.fetch_request(&mut outbox, pane, id);
        let mut read = None;
        let mut asked = 0;
        while read.is_none() {
            for message in sent(&outgoing) {
                asked += 1;
                let ChatRequest::GetChatRequest(query) = call(&message).1.clone() else {
                    panic!("a part is asked for");
                };
                let at = query.offset as usize;
                let part = ChatRequestPart {
                    total: bytes.len() as u64,
                    data: bytes[at..bytes.len().min(at + 256)].to_vec(),
                };
                read = chats.request_part(&mut outbox, query, Ok(part));
            }
        }
        assert_eq!(read, Some(Ok(whole)));
        assert_eq!(asked, bytes.len().div_ceil(256));
    }

    #[test]
    fn a_request_that_fails_to_come_can_be_asked_for_again() {
        let (mut outbox, outgoing) = Outbox::connected();
        let mut chats = DeviceChats::default();
        let pane = PaneId::from_u64(4);
        let id = EntryId::new("r1");
        chats.fetch_request(&mut outbox, pane, id.clone());
        let ChatRequest::GetChatRequest(query) = call(&sent(&outgoing)[0]).1.clone() else {
            panic!("a part is asked for");
        };
        let failure = Failure::new("not_found", "it is answered");
        assert_eq!(
            chats.request_part(&mut outbox, query, Err(failure)),
            Some(Err("it is answered".into()))
        );
        chats.fetch_request(&mut outbox, pane, id);
        assert_eq!(sent(&outgoing).len(), 1);
    }
}
