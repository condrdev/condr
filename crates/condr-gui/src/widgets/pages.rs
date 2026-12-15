//! What the content area's pages share (ADR 0094): the toolbar topping Tasks, Experts and
//! Forward Ports, and the centred column the cards of Experts and Forward Ports sit in.

use gpui_kit::component::{ActiveTheme as _, h_flex};
use gpui_kit::*;

/// The cards' column at its widest, three cards to a row.
pub(crate) const CARDS_WIDTH: Rems = rems(78.);
/// The space either side of a page's centred column.
const PAGE_INSET: Rems = rems(3.5);

/// The bar across the top of a page, the window's width: what the page shows, or the way
/// back, on the left, and its actions on the right, in buttons of Kit's default size. The
/// page's name is the title bar's, so the bar does not repeat it.
pub(crate) fn page_toolbar(left: impl IntoElement, right: impl IntoElement, cx: &App) -> Div {
    h_flex()
        .flex_none()
        .w_full()
        .gap_2()
        .px_3()
        .py_2()
        .items_center()
        .border_b_1()
        .border_color(cx.theme().border)
        .child(
            h_flex()
                .flex_1()
                .min_w_0()
                .gap_2()
                .items_center()
                .child(left),
        )
        .child(h_flex().flex_none().gap_2().items_center().child(right))
}

/// A row across the page with `content` in a column of `width` at its centre.
pub(crate) fn centered(width: Rems, content: impl IntoElement) -> Div {
    h_flex()
        .w_full()
        .justify_center()
        .px(PAGE_INSET)
        .child(div().w_full().max_w(width).child(content))
}

/// The cards, three to a row, each row as tall as its tallest.
pub(crate) fn card_grid() -> Div {
    div().w_full().grid().grid_cols(3).gap_4()
}
