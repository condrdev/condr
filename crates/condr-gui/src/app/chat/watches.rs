//! The watch of each Pane on screen, for Chats and group chats alike (ADR 0115, ADR 0120).

use crate::app::outbox::Outbox;
use condr_core::PaneId;
use condr_core::protocol::ClientMessage;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(super) struct PaneWatches {
    /// The Panes on screen, whether or not there is a connection to watch them over.
    shown: HashSet<PaneId>,
    /// The Call of each; `None` once the Server ended it, so it is not asked again before a
    /// Bootstrap or a Retry.
    calls: HashMap<PaneId, Option<u64>>,
}

impl PaneWatches {
    /// Watches each of `shown` with the Call `open` sends, and cancels the watch of any other.
    pub(super) fn show(
        &mut self,
        outbox: &mut Outbox,
        shown: HashSet<PaneId>,
        mut open: impl FnMut(&mut Outbox, PaneId) -> Option<u64>,
    ) {
        self.calls.retain(|pane, id| {
            let wanted = shown.contains(pane);
            if let (false, Some(id)) = (wanted, id) {
                outbox.send(ClientMessage::Cancel { id: *id });
            }
            wanted
        });
        for pane in &shown {
            if !self.calls.contains_key(pane)
                && let Some(id) = open(outbox, *pane)
            {
                self.calls.insert(*pane, Some(id));
            }
        }
        self.shown = shown;
    }

    /// A Bootstrap arrived, and every watch is opened again.
    pub(super) fn reopen(
        &mut self,
        outbox: &mut Outbox,
        open: impl FnMut(&mut Outbox, PaneId) -> Option<u64>,
    ) {
        for id in self.calls.drain().filter_map(|(_, id)| id) {
            outbox.send(ClientMessage::Cancel { id });
        }
        self.show(outbox, self.shown.clone(), open);
    }

    /// Opens `pane`'s watch again.
    pub(super) fn again(
        &mut self,
        outbox: &mut Outbox,
        pane: PaneId,
        open: impl FnOnce(&mut Outbox, PaneId) -> Option<u64>,
    ) {
        if let Some(Some(id)) = self.calls.remove(&pane) {
            outbox.send(ClientMessage::Cancel { id });
        }
        if let Some(id) = open(outbox, pane) {
            self.calls.insert(pane, Some(id));
        }
    }

    /// Whether `id` is the watch of `pane`, and not one given up before.
    pub(super) fn is(&self, pane: PaneId, id: u64) -> bool {
        self.calls.get(&pane) == Some(&Some(id))
    }

    /// `pane`'s watch is over, and opens again with a Bootstrap or a Retry.
    pub(super) fn ended(&mut self, outbox: &Outbox, pane: PaneId) {
        if let Some(Some(id)) = self.calls.insert(pane, None) {
            outbox.send(ClientMessage::Cancel { id });
        }
    }

    /// The stream is gone, and every watch with it.
    pub(super) fn closed(&mut self) {
        self.calls.clear();
    }
}
