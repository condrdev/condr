//! Who watches a group chat (ADR 0120): each is told the last of what was said and the whole
//! state, and from then on what changes, at the pace of its connection.

use super::super::paced_watch::PacedWatch;
use super::super::*;
use super::Open;
use condr_core::group::{GroupEntry, GroupState, GroupUpdate};
use condr_core::protocol::{Failure, Watch, encode_group_entry, kind};
use std::collections::HashMap;

/// How many entries a watch begins with.
pub(super) const FIRST_ENTRIES: usize = 100;
/// How much of them one update carries; an entry holds a message of 1 MiB at most.
pub(super) const UPDATE_BYTES: usize = 768 * 1024;

#[derive(Default)]
pub(super) struct Watches {
    open: HashMap<u64, Vec<(PaneId, PacedWatch<GroupUpdate>)>>,
}

impl Watches {
    pub(super) fn pane_closed(&mut self, pane: PaneId) {
        for watches in self.open.values_mut() {
            for (_, watch) in watches.extract_if(.., |(of, _)| *of == pane) {
                let closed = Failure::new(kind::PANE_NOT_FOUND, "the group chat closed");
                watch.into_watch().fail(closed);
            }
        }
    }
}

/// What a watch was told of.
#[derive(Default)]
struct Cursor {
    /// `None` before the first update.
    revision: Option<u64>,
    state: Option<GroupState>,
}

impl Open {
    /// What is new since `cursor`, and whether more is.
    fn update(&self, cursor: &mut Cursor) -> (GroupUpdate, bool) {
        let state = self.group.state();
        let mut update = GroupUpdate::default();
        let mut more = false;
        match cursor.revision {
            None => {
                let (entries, earlier) = last(self.group.entries(), FIRST_ENTRIES);
                update.replace = true;
                update.earlier = earlier;
                update.entries = entries;
                cursor.revision = Some(self.group.revision());
            }
            Some(told) => {
                let mut changes: Vec<_> = self.group.changes(told).collect();
                changes.sort_by_key(|(revision, _)| *revision);
                let mut room = UPDATE_BYTES;
                for (revision, entry) in changes {
                    let size = encode_group_entry(entry).len();
                    if size > room && !update.entries.is_empty() {
                        more = true;
                        break;
                    }
                    room = room.saturating_sub(size);
                    update.entries.push(entry.clone());
                    cursor.revision = Some(*revision);
                }
            }
        }
        if cursor.state.as_ref() != Some(&state) {
            cursor.state = Some(state.clone());
            update.state = Some(state);
        }
        (update, more)
    }
}

/// The last of `entries`, oldest first, as many as one answer carries, and whether there are
/// others before them.
pub(super) fn last<'a>(
    entries: impl DoubleEndedIterator<Item = &'a GroupEntry>,
    limit: usize,
) -> (Vec<GroupEntry>, bool) {
    let mut entries = entries.rev().peekable();
    let (mut given, mut room) = (Vec::new(), UPDATE_BYTES);
    while let Some(entry) = entries.peek() {
        let size = encode_group_entry(entry).len();
        if given.len() >= limit || size > room && !given.is_empty() {
            break;
        }
        room = room.saturating_sub(size);
        given.extend(entries.next().cloned());
    }
    given.reverse();
    (given, entries.peek().is_some())
}

impl RuntimeState {
    pub(super) fn watch_group(
        &mut self,
        state: &Arc<Mutex<RuntimeState>>,
        client: u64,
        group: PaneId,
        watch: Watch<GroupUpdate>,
    ) -> bool {
        let mut cursor = Cursor::default();
        let watch = PacedWatch::new(state, watch, move |state| {
            // One that closed has ended its watches already.
            let open = state.groups.open.get(&group);
            open.map_or((GroupUpdate::default(), false), |it| it.update(&mut cursor))
        });
        let closes = watch.changed(self);
        let watches = self.groups.watches.open.entry(client).or_default();
        watches.push((group, watch));
        closes
    }

    /// Tells who watches the group chat what changed, if anything did.
    pub(super) fn notify_group_watches(&mut self, group: PaneId) {
        let mut watched = self.groups.watches.open.values().flatten();
        if !watched.any(|(of, _)| *of == group) {
            return;
        }
        let Some(open) = self.groups.open.get_mut(&group) else {
            return;
        };
        let now = (open.group.revision(), open.group.state());
        if open.told.as_ref() == Some(&now) {
            return;
        }
        open.told = Some(now);
        for watches in self.groups.watches.open.values() {
            for (_, watch) in watches.iter().filter(|(of, _)| *of == group) {
                let _ = watch.changed(self);
            }
        }
        // One whose update no frame holds has ended.
        for watches in self.groups.watches.open.values_mut() {
            watches.retain(|(_, watch)| watch.is_open());
        }
    }

    /// The watch a `Cancel` names, taken to be ended.
    pub(in crate::server) fn take_group_watch(
        &mut self,
        client: u64,
        id: u64,
    ) -> Option<Watch<GroupUpdate>> {
        let watches = self.groups.watches.open.get_mut(&client)?;
        let index = watches.iter().position(|(_, w)| w.id() == Some(id))?;
        Some(watches.swap_remove(index).1.into_watch())
    }

    /// The connection is gone, and its watches with it.
    pub(in crate::server) fn forget_group_watches(&mut self, client: u64) {
        for (_, watch) in self.groups.watches.open.remove(&client).unwrap_or_default() {
            watch.into_watch().forget();
        }
    }
}
