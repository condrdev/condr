//! A dialog that lists the ways to do one thing (ADR 0059): Up and Down move the highlight,
//! Enter or a click takes the row, Esc closes, and a footer says so. A way with a form
//! turns the dialog into it in place, and Esc goes back to the list.

use gpui_kit::component::dialog::Confirm;
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::{ActiveTheme as _, Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;
use rust_i18n::t;
use std::borrow::Cow;

actions!(chooser, [ChoosePrevious, ChooseNext]);

/// The key context around the rows, so Up and Down move the highlight.
const CONTEXT: &str = "Chooser";

pub(crate) fn key_bindings() -> [KeyBinding; 2] {
    let context = Some(CONTEXT);
    [
        KeyBinding::new("up", ChoosePrevious, context),
        KeyBinding::new("down", ChooseNext, context),
    ]
}

/// Which of `ways` is highlighted, and whose form the dialog shows instead of the list.
pub(crate) struct Chooser<W: 'static> {
    ways: &'static [W],
    highlighted: usize,
    pub(crate) form: Option<W>,
    pub(crate) focus: FocusHandle,
}

/// A row of the list.
pub(crate) struct ChooserRow {
    /// The row's debug selector.
    pub(crate) id: String,
    pub(crate) icon: Icon,
    pub(crate) title: SharedString,
    pub(crate) description: SharedString,
}

impl<W: Copy + PartialEq> Chooser<W> {
    pub(crate) fn new(ways: &'static [W], form: Option<W>, cx: &mut App) -> Self {
        Self {
            ways,
            highlighted: 0,
            form,
            focus: cx.focus_handle(),
        }
    }

    pub(crate) fn highlighted(&self) -> W {
        self.ways[self.highlighted]
    }

    fn step(&mut self, forward: bool) {
        self.highlighted = if forward {
            (self.highlighted + 1).min(self.ways.len() - 1)
        } else {
            self.highlighted.saturating_sub(1)
        };
    }

    /// Esc: a form goes back to the list with its way highlighted. Returns whether the
    /// dialog closes.
    pub(crate) fn back(&mut self) -> bool {
        let Some(way) = self.form.take() else {
            return true;
        };
        self.highlighted = self
            .ways
            .iter()
            .position(|candidate| *candidate == way)
            .unwrap_or(0);
        false
    }
}

/// The list, its rows in the order of the chooser's ways. A click highlights the row and
/// confirms the dialog, as Enter does. `chooser` finds the state on `owner`, the entity
/// that keeps it.
pub(crate) fn render_chooser<T: 'static, W: Copy + PartialEq + 'static>(
    id: &'static str,
    owner: &WeakEntity<T>,
    chooser: fn(&mut T) -> Option<&mut Chooser<W>>,
    state: &Chooser<W>,
    rows: Vec<ChooserRow>,
    cx: &App,
) -> AnyElement {
    let theme = cx.theme();
    let rows = rows.into_iter().enumerate().map(|(index, row)| {
        let owner = owner.clone();
        let selector = row.id.clone();
        h_flex()
            .id(SharedString::from(row.id))
            .debug_selector(move || selector)
            .w_full()
            .px_3()
            .py_2()
            .gap_3()
            .items_center()
            .cursor_pointer()
            .rounded(theme.radius)
            .when(index == state.highlighted, |row| row.bg(theme.list_active))
            .hover(|row| row.bg(theme.list_hover))
            .on_click(move |_, window, cx| {
                let _ = owner.update(cx, |this, _| {
                    if let Some(chooser) = chooser(this) {
                        chooser.highlighted = index;
                    }
                });
                window.dispatch_action(Box::new(Confirm { secondary: false }), cx);
            })
            .child(row.icon.text_color(theme.muted_foreground))
            .child(
                v_flex()
                    .min_w_0()
                    .flex_1()
                    .child(div().text_sm().child(row.title))
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .truncate()
                            .child(row.description),
                    ),
            )
    });
    let step = move |forward: bool, owner: &WeakEntity<T>, cx: &mut App| {
        let _ = owner.update(cx, |this, cx| {
            if let Some(chooser) = chooser(this) {
                chooser.step(forward);
                cx.notify();
            }
        });
    };
    let (previous, next) = (owner.clone(), owner.clone());
    v_flex()
        .id(id)
        .debug_selector(move || id.into())
        .key_context(CONTEXT)
        .track_focus(&state.focus)
        .on_action(move |_: &ChoosePrevious, _, cx| step(false, &previous, cx))
        .on_action(move |_: &ChooseNext, _, cx| step(true, &next, cx))
        .gap_1()
        .children(rows)
        .into_any_element()
}

/// The keys the list takes, under it.
pub(crate) fn chooser_footer(cx: &App) -> impl IntoElement {
    let hint = |keys: &'static [&'static str], label: Cow<'static, str>| {
        h_flex()
            .gap_1()
            .items_center()
            .children(
                keys.iter()
                    .filter_map(|key| Keystroke::parse(key).ok())
                    .map(Kbd::new),
            )
            .child(label)
    };
    h_flex()
        .w_full()
        .gap_4()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(hint(&["up", "down"], t!("dialogs.chooser.navigate")))
        .child(hint(&["enter"], t!("dialogs.chooser.select")))
        .child(hint(&["escape"], t!("dialogs.chooser.close")))
}
