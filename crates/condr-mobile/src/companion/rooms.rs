//! What the phone follows by a watch of its own while it is on screen: a Chat (ADR 0115) or a
//! group chat (ADR 0120). The watch is opened again whenever the connection is made again, and
//! what its updates add up to is kept here, apart from the Companion's one lock.

use super::*;
use crate::ChatEnded;
use condr_core::protocol::Failure;

/// One of them; its content is taken after the Companion's state, never before.
pub(super) struct Room<C> {
    pub(super) pane: PaneId,
    /// The person looks at it: not so for the Chat of a Member whose group is on screen.
    front: bool,
    content: Mutex<C>,
    /// It caught up, ended or was left.
    settled: Condvar,
}

/// How its updates come.
#[derive(Default)]
pub(super) struct Feed {
    /// The Call its updates answer, while the connection is up.
    pub(super) watch: Option<u64>,
    pub(super) ended: Option<ChatEnded>,
    left: bool,
}

/// What an update of a watch asks of the connection.
#[derive(Debug, Eq, PartialEq)]
pub(super) enum Received {
    /// Of a watch given up before.
    Stale,
    Applied,
    /// It could not be taken in: the watch is to be opened again.
    Reopen,
    Ended,
}

pub(super) trait Followed: Default + Send + 'static {
    type Update;

    fn rooms(device: &mut Device) -> &mut Vec<Arc<Room<Self>>>;
    /// Whether the Device's Server has any.
    fn is_offered(device: &Device) -> bool;
    /// Opens the watch, from what is here.
    fn watch(&self, pane: PaneId) -> Request;
    fn change(address: String, pane: u64) -> Change;
    fn feed(&mut self) -> &mut Feed;
    fn caught_up(&self) -> bool;
    fn disconnected(&mut self);
    fn receive(&mut self, outcome: Result<Self::Update, Failure>) -> Received;

    /// The Server does not show it, or no longer.
    fn end(&mut self, reason: ChatEnded) {
        let feed = self.feed();
        (feed.watch, feed.ended) = (None, Some(reason));
        self.disconnected();
    }
}

impl<C: Followed> Room<C> {
    pub(super) fn new(pane: PaneId, front: bool) -> Self {
        Self {
            pane,
            front,
            content: Mutex::default(),
            settled: Condvar::new(),
        }
    }

    pub(super) fn lock(&self) -> MutexGuard<'_, C> {
        self.content
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(super) fn is_watch(&self, watch: u64) -> bool {
        self.lock().feed().watch == Some(watch)
    }

    pub(super) fn receive(&self, watch: u64, outcome: Result<C::Update, Failure>) -> Received {
        let mut content = self.lock();
        if content.feed().watch != Some(watch) {
            return Received::Stale;
        }
        let received = content.receive(outcome);
        self.settled.notify_all();
        received
    }

    pub(super) fn end(&self, reason: ChatEnded) {
        self.lock().end(reason);
        self.settled.notify_all();
    }

    pub(super) fn leave(&self) {
        self.lock().feed().left = true;
        self.settled.notify_all();
    }

    /// The connection is gone; what the phone has stays on screen.
    pub(super) fn disconnected(&self) {
        let mut content = self.lock();
        content.feed().watch = None;
        content.disconnected();
    }

    /// Waits until the phone has what it missed; false when it was left or ended.
    pub(super) fn wait_caught_up(&self) -> bool {
        let gone = |feed: &Feed| feed.left || feed.ended.is_some();
        let mut content = self
            .settled
            .wait_while(self.lock(), |content| {
                !(gone(content.feed()) || content.caught_up())
            })
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        !gone(content.feed())
    }
}

impl Device {
    /// Opens `room`'s watch from what it has, in place of the one before. A Server without
    /// any is never asked for one.
    fn open_watch<C: Followed>(&mut self, room: &Room<C>) {
        let mut content = room.lock();
        if let Some(id) = content.feed().watch.take() {
            self.send(ClientMessage::Cancel { id });
        }
        if !C::is_offered(self) {
            drop(content);
            return room.end(ChatEnded::Unsupported);
        }
        let watch = content.watch(room.pane);
        let feed = content.feed();
        feed.ended = None;
        feed.watch = self.call(watch);
    }

    /// After every Bootstrap, as each watch is (ADR 0104).
    pub(super) fn reopen_rooms(&mut self) {
        for room in self.chats.clone() {
            self.open_watch(&room);
        }
        for room in self.groups.clone() {
            self.open_watch(&room);
        }
    }

    /// What was opened last of what the person looks at: a Member's Chat is its group's.
    pub(super) fn in_front(&self) -> Option<PaneId> {
        let pane = *self.front.last()?;
        let session = self.model.session();
        let group = session.and_then(|session| session.group_of(pane));
        Some(group.map_or(pane, |(group, _)| group.id()))
    }

    /// Says what the person looks at, while the app is `active`: a terminal says so by its
    /// focus.
    pub(super) fn look(&mut self, active: bool) {
        let pane = self.in_front().filter(|_| active);
        let (Some(server_id), Some(session_id)) = (self.model.server_id(), self.model.session_id())
        else {
            return;
        };
        if self.io.is_none() || !self.takes_chats || pane == self.looking {
            return;
        }
        self.looking = pane;
        self.send(ClientMessage::Looking {
            server_id,
            session_id,
            pane,
        });
    }
}

impl Shared {
    /// Follows what `pane` has, now on screen; `front` where the person looks at it.
    pub(super) fn enter<C: Followed>(
        &self,
        address: &str,
        pane: u64,
        front: bool,
    ) -> Result<Arc<Room<C>>, MobileError> {
        let room = Arc::new(Room::new(PaneId::from_u64(pane), front));
        let mut state = self.lock();
        let active = !state.inactive;
        let device = state
            .devices
            .get_mut(address)
            .ok_or_else(|| MobileError::Invalid("no such device".into()))?;
        if device.status == DeviceStatus::Connected && !C::is_offered(device) {
            return Err(MobileError::ChatsUnsupported(chats::NO_CHATS.into()));
        }
        C::rooms(device).push(Arc::clone(&room));
        if front {
            device.front.push(room.pane);
        }
        if device.io.is_some() {
            device.open_watch(&room);
            device.look(active);
        }
        if let Some(pane) = device.in_front() {
            device.model.mark_seen(pane);
        }
        state.mark(C::change(address.to_owned(), pane));
        state.mark_device(address);
        drop(state);
        self.wake.notify_one();
        Ok(room)
    }

    /// It is no longer on screen: its watch ends.
    pub(super) fn leave<C: Followed>(&self, address: &str, room: &Arc<Room<C>>) {
        let mut state = self.lock();
        let active = !state.inactive;
        if let Some(device) = state.devices.get_mut(address) {
            let rooms = C::rooms(device);
            let at = rooms.iter().position(|open| Arc::ptr_eq(open, room));
            if let Some(at) = at {
                rooms.remove(at);
                let last = device.front.iter().rposition(|pane| *pane == room.pane);
                if let Some(last) = last.filter(|_| room.front) {
                    device.front.remove(last);
                }
            }
            if let Some(id) = room.lock().feed().watch.take() {
                device.send(ClientMessage::Cancel { id });
            }
            device.look(active);
        }
        room.leave();
    }

    /// Applies an update of a watch with no lock but its content's own, since a long one takes
    /// a while to read.
    pub(super) fn updated<C: Followed>(
        &self,
        mut state: MutexGuard<'_, State>,
        address: &str,
        watch: u64,
        outcome: Result<C::Update, Failure>,
    ) {
        let rooms = state
            .devices
            .get_mut(address)
            .map(|it| C::rooms(it).clone());
        drop(state);
        let mut rooms = rooms.into_iter().flatten();
        let Some(room) = rooms.find(|room| room.is_watch(watch)) else {
            return;
        };
        let received = room.receive(watch, outcome);
        let mut state = self.lock();
        if let Some(device) = state.devices.get_mut(address) {
            match received {
                Received::Stale => return,
                Received::Applied => {}
                Received::Reopen => {
                    // Unless the connection ended meanwhile, or it was left.
                    if room.is_watch(watch) {
                        device.open_watch(&room);
                    }
                }
                Received::Ended => device.send(ClientMessage::Cancel { id: watch }),
            }
        }
        state.mark(C::change(address.to_owned(), room.pane.as_u64()));
        drop(state);
        self.wake.notify_one();
    }

    /// Sends a message, once more if the connection ends before the answer and the phone has
    /// caught up since: the Server takes it once.
    pub(super) fn send_once_more<C: Followed, T>(
        &self,
        room: &Room<C>,
        send: impl Fn() -> Result<T, MobileError>,
    ) -> Result<T, MobileError> {
        let mut cut_off = None;
        loop {
            match send() {
                Err(error @ MobileError::Interrupted(_)) => cut_off = Some(error),
                // The connection that came after it has ended too.
                Err(MobileError::Connection(_)) if cut_off.is_some() => {}
                sent => return sent,
            }
            if !room.wait_caught_up()
                && let Some(error) = cut_off.take()
            {
                return Err(error);
            }
        }
    }
}

impl State {
    /// Everything open on the Device shows whether it is up to date.
    pub(super) fn mark_rooms(&mut self, address: &str) {
        let Some(device) = self.devices.get(address) else {
            return;
        };
        let change = |pane: PaneId, change: fn(String, u64) -> Change| {
            change(address.to_owned(), pane.as_u64())
        };
        let chats = device.chats.iter();
        let chats = chats.map(|room| change(room.pane, chats::Content::change));
        let groups = device.groups.iter();
        let groups = groups.map(|room| change(room.pane, groups::Content::change));
        for change in chats.chain(groups).collect::<Vec<_>>() {
            self.mark(change);
        }
    }
}
