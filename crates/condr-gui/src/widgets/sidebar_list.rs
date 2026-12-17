//! A sidebar's scrolled list, its scrollbar always shown.

use gpui_kit::component::scroll::{Scrollbar, ScrollbarMode};
use gpui_kit::*;

/// A list of the right sidebar, scrolled with its scrollbar always shown: a list longer
/// than the sidebar says so before anyone scrolls it. Kit's `overflow_y_scrollbar` follows
/// the theme's mode, which on macOS hides the bar until a scroll. Its own styles size it
/// in its parent; `content` is what scrolls, kept clear of the bar drawn over its edge.
#[derive(IntoElement)]
pub(crate) struct SidebarList {
    id: ElementId,
    root: Stateful<Div>,
    content: Div,
    handle: Option<ScrollHandle>,
}

pub(crate) fn sidebar_list(id: impl Into<ElementId>, content: Div) -> SidebarList {
    let id = id.into();
    SidebarList {
        root: div().id(id.clone()),
        id,
        content,
        handle: None,
    }
}

impl SidebarList {
    /// Scrolls by the caller's `handle` instead of its own, for a caller that scrolls it.
    pub(crate) fn track_scroll(mut self, handle: &ScrollHandle) -> Self {
        self.handle = Some(handle.clone());
        self
    }
}

impl Styled for SidebarList {
    fn style(&mut self) -> &mut StyleRefinement {
        self.root.style()
    }
}

impl RenderOnce for SidebarList {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let handle = self.handle.unwrap_or_else(|| {
            window
                .use_keyed_state(self.id.clone(), cx, |_, _| ScrollHandle::default())
                .read(cx)
                .clone()
        });
        self.root
            .relative()
            .overflow_hidden()
            .child(
                div()
                    .id((self.id, "area"))
                    .size_full()
                    .flex()
                    .flex_col()
                    .overflow_y_scroll()
                    .track_scroll(&handle)
                    .pr(Scrollbar::width())
                    .child(self.content.flex_none().min_h_full()),
            )
            .child(
                div().absolute().inset_0().child(
                    Scrollbar::vertical(&handle)
                        .mode(ScrollbarMode::Always)
                        .viewport_from_layout(),
                ),
            )
    }
}
