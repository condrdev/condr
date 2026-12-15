//! What follows the pointer while something is dragged: its icon and name in a chip.

use gpui_kit::component::{ActiveTheme as _, Icon, IconName, h_flex};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::*;

pub(crate) struct DragPreview {
    pub(crate) icon: Option<IconName>,
    pub(crate) name: SharedString,
    /// Where the drag started inside its source, as GPUI hands it to `on_drag`.
    pub(crate) offset: Point<Pixels>,
}

impl Render for DragPreview {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // GPUI places the preview where its source was grabbed, which leaves a small chip
        // far from the pointer when the source is wide, such as a Pane's header. Padding
        // by that offset puts a zero-size point at the pointer, and the chip centres on it,
        // held under the pointer.
        div().pl(self.offset.x).pt(self.offset.y).child(
            h_flex()
                .size_0()
                .justify_center()
                .items_center()
                .child(self.chip(cx)),
        )
    }
}

impl DragPreview {
    fn chip(&self, cx: &App) -> impl IntoElement {
        h_flex()
            .debug_selector(|| "drag-preview".into())
            .flex_none()
            .whitespace_nowrap()
            .px_2()
            .py_1()
            .gap_x_2()
            .rounded(cx.theme().radius)
            .bg(cx.theme().tokens.sidebar_accent)
            .text_sm()
            .text_color(cx.theme().sidebar_accent_foreground)
            .when_some(self.icon.clone(), |this, icon| {
                this.child(Icon::new(icon).size_4())
            })
            .child(self.name.clone())
    }
}
