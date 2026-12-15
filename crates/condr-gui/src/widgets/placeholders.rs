//! What a view shows instead of its content, so every view says it the same way.

use super::format::file_size_text;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;
use rust_i18n::t;

/// Nothing to show, said in the middle of the view.
pub(crate) fn empty_state(text: impl Into<SharedString>, cx: &App) -> AnyElement {
    centered(text.into(), cx.theme().muted_foreground)
}

/// Something went wrong, said in the middle of the view in red.
pub(crate) fn failed_state(reason: impl Into<SharedString>, cx: &App) -> AnyElement {
    centered(reason.into(), cx.theme().danger)
}

fn centered(text: SharedString, color: Hsla) -> AnyElement {
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .justify_center()
        .p_4()
        .text_sm()
        .text_color(color)
        // A line of text is never narrower than itself to flex, so it would run past a
        // narrow view's edges; in boxes that may shrink it wraps instead.
        .child(
            div()
                .debug_selector(|| "placeholder".into())
                .min_w_0()
                .text_center()
                .child(text),
        )
        .into_any_element()
}

/// One line at the top of a list: why it holds less than it might.
pub(crate) fn list_note(text: impl Into<SharedString>, color: Hsla) -> Div {
    div()
        .px_2()
        .py_1()
        .text_xs()
        .text_color(color)
        .child(text.into())
}

/// What a view is too large to show.
pub(crate) enum Oversized {
    Diff,
    File,
    Image,
}

/// "Diff too large to show (3.0 MiB)".
pub(crate) fn too_large(what: Oversized, bytes: u64) -> String {
    let size = file_size_text(bytes as usize);
    match what {
        Oversized::Diff => t!("app.too_large.diff", size = size),
        Oversized::File => t!("app.too_large.file", size = size),
        Oversized::Image => t!("app.too_large.image", size = size),
    }
    .into_owned()
}

#[cfg(test)]
mod tests {
    // Not `super::*`: GPUI's own `test` attribute would shadow the standard one.
    use gpui_kit::{
        Context, InteractiveElement as _, IntoElement, ParentElement as _, Render, Styled as _,
        TestAppContext, Window, div, px,
    };

    struct Narrow;

    impl Render for Narrow {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div()
                .debug_selector(|| "narrow".into())
                .flex()
                .w(px(120.))
                .h(px(200.))
                .child(super::empty_state(
                    "Select a commit to see its files and details",
                    cx,
                ))
        }
    }

    /// A placeholder wider than its view wraps inside it rather than running past it.
    #[test]
    fn a_placeholder_wraps_inside_a_narrow_view() {
        let mut cx = TestAppContext::single();
        cx.update(gpui_kit::init);
        let (_, window) = cx.add_window_view(|_, _| Narrow);
        window.update(|window, cx| _ = window.draw(cx));
        let view = window.debug_bounds("narrow").unwrap();
        let text = window.debug_bounds("placeholder").unwrap();
        assert!(
            view.left() <= text.left() && text.right() <= view.right(),
            "{text:?} runs past {view:?}"
        );
        assert!(text.size.height > px(30.), "wrapped: {text:?}");
    }

    #[test]
    fn too_large_states_the_size_like_the_image_preview() {
        assert_eq!(
            super::too_large(super::Oversized::Diff, 3 << 20),
            "Diff too large to show (3.0 MiB)"
        );
        assert_eq!(
            super::too_large(super::Oversized::File, 1536),
            "File too large to show (1.5 KiB)"
        );
    }
}
