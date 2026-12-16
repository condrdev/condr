//! The split ratios this Client dragged and sent, which its Dock shows until the Server's
//! structure has them (ADR 0001): one per Tab, the latest drag's. One the Server applied
//! settles once the model reaches the sequence it was applied at, whichever of its
//! `LayoutChanged` event and its `LayoutApplied` comes last (ADR 0010); a refusal, a lost
//! connection or a Bootstrap that replaces the structure drops it.

use condr_core::{PaneLayout, TabId};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(super) struct PendingLayouts {
    tabs: HashMap<TabId, Pending>,
}

struct Pending {
    request_id: u64,
    layout: PaneLayout,
    /// The sequence the Server applied it at, once its `LayoutApplied` came.
    applied_at: Option<u64>,
}

impl PendingLayouts {
    /// `layout` went to the Server as `request_id`; it replaces what `tab_id` waited on, so
    /// the earlier request's answer settles nothing.
    pub(super) fn sent(&mut self, tab_id: TabId, request_id: u64, layout: PaneLayout) {
        self.tabs.insert(
            tab_id,
            Pending {
                request_id,
                layout,
                applied_at: None,
            },
        );
    }

    /// What `tab_id` shows in place of the Server's layout while its request waits.
    pub(super) fn layout(&self, tab_id: TabId) -> Option<&PaneLayout> {
        self.tabs.get(&tab_id).map(|pending| &pending.layout)
    }

    /// Whether any waits: the connection sends no other Layout command until none does.
    pub(super) fn any(&self) -> bool {
        !self.tabs.is_empty()
    }

    /// The Server applied `request_id` at `sequence`; it settles once the model is there.
    pub(super) fn applied(&mut self, request_id: u64, sequence: u64) {
        if let Some(pending) = self
            .tabs
            .values_mut()
            .find(|pending| pending.request_id == request_id)
        {
            pending.applied_at = Some(sequence);
        }
    }

    /// The structure at `sequence` is authoritative: what was applied at or before it
    /// settles. Returns the Tabs that show the Server's layout again.
    pub(super) fn reached(&mut self, sequence: u64) -> Vec<TabId> {
        self.drop_where(|pending| {
            pending
                .applied_at
                .is_some_and(|applied| applied <= sequence)
        })
    }

    /// The Server refused `request_id`: the Tab it was for, which shows the Server's
    /// layout again.
    pub(super) fn rejected(&mut self, request_id: u64) -> Option<TabId> {
        self.drop_where(|pending| pending.request_id == request_id)
            .pop()
    }

    /// Nothing waiting is answered any more. Returns the Tabs that show the Server's layout
    /// again.
    pub(super) fn clear(&mut self) -> Vec<TabId> {
        self.drop_where(|_| true)
    }

    /// Only the Tabs in `tab_ids` are still there.
    pub(super) fn retain(&mut self, tab_ids: &HashSet<TabId>) {
        self.tabs.retain(|tab_id, _| tab_ids.contains(tab_id));
    }

    fn drop_where(&mut self, settles: impl Fn(&Pending) -> bool) -> Vec<TabId> {
        let settled: Vec<TabId> = self
            .tabs
            .iter()
            .filter(|(_, pending)| settles(pending))
            .map(|(tab_id, _)| *tab_id)
            .collect();
        for tab_id in &settled {
            self.tabs.remove(tab_id);
        }
        settled
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use condr_core::PaneId;

    fn layout(pane: u64) -> PaneLayout {
        PaneLayout::Pane(PaneId::from_u64(pane))
    }

    #[test]
    fn a_dragged_layout_shows_until_the_model_reaches_where_it_was_applied() {
        let tab = TabId::from_u64(1);
        let mut pending = PendingLayouts::default();
        pending.sent(tab, 7, layout(1));
        assert!(pending.any());
        assert_eq!(pending.layout(tab), Some(&layout(1)));
        // Its event came first; nothing settles before its `LayoutApplied` says where.
        assert!(pending.reached(10).is_empty());
        pending.applied(7, 11);
        assert!(pending.reached(10).is_empty());
        assert_eq!(pending.reached(11), [tab]);
        assert!(!pending.any());
        assert_eq!(pending.layout(tab), None);
    }

    #[test]
    fn a_second_drag_replaces_the_first_whose_answers_then_settle_nothing() {
        let tab = TabId::from_u64(1);
        let mut pending = PendingLayouts::default();
        pending.sent(tab, 7, layout(1));
        pending.sent(tab, 8, layout(2));
        pending.applied(7, 11);
        assert!(pending.reached(11).is_empty());
        assert_eq!(pending.rejected(7), None);
        assert_eq!(pending.layout(tab), Some(&layout(2)));
        assert_eq!(pending.rejected(8), Some(tab));
        assert!(!pending.any());
    }

    #[test]
    fn a_closed_connection_drops_every_tab_and_a_pruned_one_goes() {
        let (one, two) = (TabId::from_u64(1), TabId::from_u64(2));
        let mut pending = PendingLayouts::default();
        pending.sent(one, 7, layout(1));
        pending.sent(two, 8, layout(2));
        pending.retain(&HashSet::from([two]));
        assert_eq!(pending.layout(one), None);
        assert_eq!(pending.clear(), [two]);
        assert!(!pending.any());
    }
}
