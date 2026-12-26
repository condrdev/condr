//! What is said in the place it is about, rather than in a toast: a problem in a frame of
//! its colour, or a wait in the same frame.

use gpui_kit::assets::IconName;
use gpui_kit::base::SelectableText;
use gpui_kit::component::{ActiveTheme as _, Icon, StyledExt as _, h_flex, v_flex};
use gpui_kit::*;

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Tone {
    Warning,
    Danger,
}

/// What went wrong: a title, and below it the words of the program or the system. What can
/// be done comes after. `id` tells it from any other in its view.
pub(crate) fn problem_box(
    id: &str,
    title: impl Into<SharedString>,
    detail: Option<String>,
    tone: Tone,
    cx: &App,
) -> Div {
    let theme = cx.theme();
    let (color, icon) = match tone {
        Tone::Warning => (theme.warning, IconName::TriangleAlert),
        Tone::Danger => (theme.danger, IconName::CircleAlert),
    };
    notice_frame(color.opacity(0.55), cx)
        .items_start()
        .child(
            Icon::new(icon)
                .size_4()
                .flex_none()
                .mt(rems(0.125))
                .text_color(color),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(div().font_medium().child(title.into()))
                .children(detail.map(|detail| {
                    div()
                        .font_family(theme.mono_font_family.clone())
                        .text_size(rems(0.75))
                        .text_color(theme.muted_foreground)
                        .child(SelectableText::new(
                            SharedString::from(format!("problem-{id}")),
                            detail,
                        ))
                })),
        )
}

/// The frame alone, for an icon, words and buttons in a row.
pub(crate) fn notice_frame(border: Hsla, cx: &App) -> Div {
    h_flex()
        .w_full()
        .min_w_0()
        .gap_2p5()
        .px_3()
        .py(rems(0.5625))
        .border_1()
        .border_color(border)
        .rounded(cx.theme().radius)
        .text_size(rems(0.8125))
}
