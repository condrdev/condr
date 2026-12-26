//! What is open in the conversation (ADR 0115): a Turn's steps, a row, or one of the steps
//! that share a row. Nothing opens by itself, and an ended Turn's steps fold away. What
//! opens or closes comes to its height in a moment, so what stands around it is seen going
//! where it goes.

use super::rows::{Row, folds_away};
use super::view::ChatView;
use condr_core::chat::{Entry, EntryId, TurnId};
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;
use std::collections::{HashMap, HashSet};
use std::time::Instant;

/// No row is lower than this, so no more than the Pane's height of them are in sight.
const LOWEST_ROW: Pixels = px(20.);

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub(super) enum Fold {
    /// An ended Turn's steps.
    Turn(TurnId),
    /// A row, by its first Entry.
    Step(EntryId),
    /// A step on its own line in the row it shares.
    Part(EntryId),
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
    /// The Turn has just ended, and its line comes as its steps go.
    line_comes: bool,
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
    /// Opens or closes a Turn's steps, a row or a step in one, which stays where it is on
    /// the screen.
    pub(super) fn toggle(&mut self, fold: Fold, open: bool, cx: &mut Context<Self>) {
        self.list.pause_following_tail();
        self.move_fold(fold, open, false, cx);
        cx.notify();
    }

    /// The Turn has come to its answer, so its steps fold away, unless the person scrolled up
    /// and is among them.
    pub(super) fn turn_completed(&mut self, turn: TurnId, cx: &App) {
        let folds = |row: &Row| matches!(row, Row::Fold { turn: of, .. } if *of == turn);
        if !self.make_rows().iter().any(folds) {
            return self.sync_rows();
        }
        let fold = Fold::Turn(turn);
        if self.list.is_following_tail() {
            self.move_fold(fold, false, true, cx);
        } else {
            self.folds.set(fold, true);
            self.sync_rows();
        }
    }

    fn move_fold(&mut self, fold: Fold, open: bool, line_comes: bool, cx: &App) {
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
                line_comes,
            });
        }
        self.sync_rows();
    }

    /// Goes on with what opens or closes, a frame further.
    pub(super) fn advance_fold(&mut self, window: &Window, cx: &App) {
        let Some(moving) = &mut self.folds.moving else {
            return;
        };
        if !moving.line_comes {
            // At none of its height the conversation may end in sight, and the list would
            // follow it from there.
            self.list.pause_following_tail();
        }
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
        match row {
            Row::Fold { turn, .. } => (moving.line_comes
                && moving.fold == Fold::Turn(turn.clone()))
            .then_some(1. - moving.shown),
            row => self.is_under(row, &moving.fold).then_some(moving.shown),
        }
    }

    /// Whether `fold` closes over `row`.
    fn is_under(&self, row: &Row, fold: &Fold) -> bool {
        if matches!(row, Row::Answer { last: true, .. }) {
            return false;
        }
        let Some(entry) = row.entries().first().and_then(|id| self.model.entry(id)) else {
            return false;
        };
        let parent = |entry: &&Entry| self.model.entry(entry.parent.as_ref()?);
        let mut lineage = std::iter::successors(Some(entry), parent);
        match fold {
            Fold::Turn(turn) => lineage
                .last()
                .is_some_and(|entry| entry.turn.as_ref() == Some(turn) && folds_away(entry)),
            Fold::Step(call) => lineage.any(|entry| entry.parent.as_ref() == Some(call)),
            Fold::Part(_) => false,
        }
    }
}
