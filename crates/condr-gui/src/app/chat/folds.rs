//! What is open in the conversation (ADR 0115): a row, or one of the steps that share a row.
//! Nothing opens or closes by itself. What does comes to its height in a moment, so what
//! stands around it is seen going where it goes.

use super::rows::Row;
use super::view::ChatView;
use condr_core::chat::{Entry, EntryId};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;
use std::collections::{HashMap, HashSet};
use std::time::Instant;

/// No row is lower than this, so no more than the Pane's height of them are in sight.
const LOWEST_ROW: Pixels = px(20.);

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) enum Fold {
    /// A row, by its first Entry.
    Step(EntryId),
    /// A step on its own line in the row it shares.
    Part(EntryId),
    /// The images of a row beyond its one line of them, by the row's key.
    Images(String),
}

/// What the person opened and closed, and the one that is on its way there.
#[derive(Default)]
pub(super) struct Folds {
    chosen: HashMap<Fold, bool>,
    moving: Option<Moving>,
}

struct Moving {
    fold: Fold,
    open: bool,
    /// How much of it showed when it set out, and does now.
    from: f32,
    shown: f32,
    /// The first frame of it, which shows what there was.
    since: Option<Instant>,
    /// The rows in it that are drawn on the way: those in sight, however many there are.
    rows: HashSet<EntryId>,
}

impl Folds {
    pub(super) fn open(&self, fold: &Fold, default: bool) -> bool {
        self.chosen.get(fold).copied().unwrap_or(default)
    }

    pub(super) fn set(&mut self, fold: Fold, open: bool) {
        self.chosen.insert(fold, open);
    }

    fn moving(&self, fold: &Fold) -> Option<&Moving> {
        self.moving.as_ref().filter(|moving| moving.fold == *fold)
    }

    /// Whether there is something of it to draw: it is `open`, or on its way.
    pub(super) fn has_rows(&self, fold: &Fold, open: bool) -> bool {
        open || self.moving(fold).is_some()
    }

    /// How much of it shows, from 0 to 1.
    pub(super) fn shown(&self, fold: &Fold, open: bool) -> f32 {
        self.moving(fold)
            .map_or(if open { 1. } else { 0. }, |moving| moving.shown)
    }
}

impl ChatView {
    /// Opens or closes a row or a step in one, which stays where it is on the screen.
    pub(super) fn toggle(&mut self, fold: Fold, open: bool, cx: &mut Context<Self>) {
        self.list.pause_following_tail();
        let from = self.folds.shown(&fold, !open);
        self.folds.moving = None;
        self.folds.set(fold.clone(), open);
        if !cx.reduce_motion() {
            let fit = (self.list.viewport_bounds().size.height / LOWEST_ROW) as usize + 1;
            let first = |row: &Row| row.entries().first().cloned();
            let rows = if open {
                // What does not fit comes at the end, below them.
                let new = self.make_rows();
                let under = new.iter().filter(|row| self.is_under(row, &fold));
                under.take(fit).filter_map(first).collect()
            } else {
                let top = self.list.logical_scroll_top().item_ix;
                let seen = self.rows.iter().enumerate().skip(top).take(fit);
                seen.filter(|(ix, _)| self.list.item_is_below_viewport(*ix) != Some(true))
                    .filter(|(_, row)| self.is_under(row, &fold))
                    .filter_map(|(_, row)| first(row))
                    .collect()
            };
            self.folds.moving = Some(Moving {
                fold,
                open,
                from,
                shown: from,
                since: None,
                rows,
            });
        }
        self.sync_rows();
        cx.notify();
    }

    /// Goes on with what opens or closes, a frame further.
    pub(super) fn advance_fold(&mut self, window: &Window, cx: &App) {
        let Some(moving) = &mut self.folds.moving else {
            return;
        };
        // At none of its height the conversation may end in sight, and the list would follow
        // it from there.
        self.list.pause_following_tail();
        let now = cx.background_executor().now();
        let motion = cx.theme().motion_tokens();
        let gone = now.duration_since(*moving.since.get_or_insert(now));
        let progress = gone.as_secs_f32() / motion.duration_normal.as_secs_f32();
        if progress >= 1. {
            self.folds.moving = None;
            self.sync_rows();
            // The list remembers heights from on the way.
            self.list.remeasure_items(0..self.rows.len());
            return;
        }
        let to = if moving.open { 1. } else { 0. };
        moving.shown = moving.from + (to - moving.from) * motion.easing_move.sample(progress);
        window.request_animation_frame();
    }

    /// Whether `row` is drawn yet, or still.
    pub(super) fn is_drawn(&self, row: &Row) -> bool {
        self.folds.moving.as_ref().is_none_or(|moving| {
            !self.is_under(row, &moving.fold)
                || row
                    .entries()
                    .first()
                    .is_some_and(|id| moving.rows.contains(id))
        })
    }

    /// How much of `row` shows while what it is in opens or closes.
    pub(super) fn row_shown(&self, row: &Row) -> Option<f32> {
        let moving = self.folds.moving.as_ref()?;
        self.is_under(row, &moving.fold).then_some(moving.shown)
    }

    /// Whether `fold` closes over `row`.
    fn is_under(&self, row: &Row, fold: &Fold) -> bool {
        let Fold::Step(call) = fold else {
            return false;
        };
        let entry = row.entries().first().and_then(|id| self.model.entry(id));
        let parent = |entry: &&Entry| self.model.entry(entry.parent.as_ref()?);
        std::iter::successors(entry, parent).any(|entry| entry.parent.as_ref() == Some(call))
    }
}
