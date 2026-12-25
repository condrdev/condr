//! A watch with at most one update on its way to the Client (ADR 0115). What changes
//! meanwhile waits for the connection's writer to report that one written, and the next is
//! made from the Server's state of that moment, as the visual slot is drawn again once it
//! drains (ADR 0004): a slow Client misses steps, never the last state, and a watch that
//! changes all the time cannot fill the connection's reliable queue.

use super::*;
use condr_core::protocol::Watch;
use std::sync::Weak;

/// Locks are taken in one order: the Server's state, this watch's, the connection's queue.
/// The writer thread reports a write holding none of them, so it may wait for the state
/// while the thread that holds it queues, which never waits for the writer.
pub(super) struct PacedWatch<T>(Arc<Mutex<Paced<T>>>);

/// Makes the next update, and says whether another follows it at once: one carries only so
/// much.
type Build<T> = Box<dyn FnMut(&RuntimeState) -> (T, bool) + Send>;

struct Paced<T> {
    /// `None` once taken to end it.
    watch: Option<Watch<T>>,
    build: Build<T>,
    state: Weak<Mutex<RuntimeState>>,
    /// An update is queued or being written. It stays so when a lag or the closing
    /// connection takes that update from the queue: a later one would leave a gap, so the
    /// watch says no more, and its Client, which opens every watch again after the
    /// Bootstrap a lag leads to (ADR 0104), gets the state from the new one.
    in_flight: bool,
    /// Something changed since the last update was made.
    changed: bool,
}

impl<T: 'static> PacedWatch<T> {
    /// `build` makes the next update from the Server's state as it is when the update can
    /// go. Nothing is sent before the first [`Self::changed`].
    pub(super) fn new(
        state: &Arc<Mutex<RuntimeState>>,
        watch: Watch<T>,
        build: impl FnMut(&RuntimeState) -> (T, bool) + Send + 'static,
    ) -> Self {
        Self(Arc::new(Mutex::new(Paced {
            watch: Some(watch),
            build: Box::new(build),
            state: Arc::downgrade(state),
            in_flight: false,
            changed: false,
        })))
    }

    /// Sends the next update, or leaves it for when the one on its way is written. Says
    /// whether the connection must close.
    pub(super) fn changed(&self, state: &RuntimeState) -> bool {
        let mut paced = self.0.lock().or_abort();
        paced.changed = true;
        self.send_next(&mut paced, state)
    }

    /// The writer thread wrote the update that was on its way.
    fn written(&self, state: &RuntimeState) {
        let mut paced = self.0.lock().or_abort();
        paced.in_flight = false;
        // A connection that must close finds out on its own loop.
        let _ = self.send_next(&mut paced, state);
    }

    fn send_next(&self, paced: &mut Paced<T>, state: &RuntimeState) -> bool {
        let Some(watch) = paced.watch.as_mut().filter(|watch| watch.is_open()) else {
            return false;
        };
        if paced.in_flight || !std::mem::take(&mut paced.changed) {
            return false;
        }
        paced.in_flight = true;
        // Weak, since the queue drops this unrun under locks that dropping either of them
        // would take again.
        let (server, this) = (paced.state.clone(), Arc::downgrade(&self.0));
        let (update, more) = (paced.build)(state);
        paced.changed = more;
        watch.send_then(
            update,
            Box::new(move || {
                let Some(server) = server.upgrade() else {
                    return;
                };
                let state = server.lock().or_abort();
                if let Some(this) = this.upgrade() {
                    Self(this).written(&state);
                }
            }),
        )
    }

    /// Whether updates still go: one too large for a frame ends the watch.
    pub(super) fn is_open(&self) -> bool {
        let paced = self.0.lock().or_abort();
        paced.watch.as_ref().is_some_and(Watch::is_open)
    }

    /// The watch itself, to end, fail or forget; it sends no more updates.
    pub(super) fn into_watch(self) -> Watch<T> {
        let watch = self.0.lock().or_abort().watch.take();
        watch.expect("only this takes it, once")
    }

    /// The Call id a `Cancel` names it by.
    pub(super) fn id(&self) -> Option<u64> {
        self.0.lock().or_abort().watch.as_ref().and_then(Watch::id)
    }
}
