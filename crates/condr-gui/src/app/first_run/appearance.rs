//! Step 1: Settings › Appearance's own values, applied as they change, so the dialog
//! itself turns light or dark under the pointer.

use super::super::settings::{
    Appearance, SettingRow, SettingsGroup, SettingsView, color_scheme_row, language_row,
    select_appearance, selected_appearance, terminal_font_size_row,
};
use super::*;
use crate::i18n::message;

/// A theme card's picture of the window it gives.
const THEME_PREVIEW_HEIGHT: Rems = rems(3.5);
const THEME_CARD_WIDTH: Rems = rems(8.);

pub(super) fn render(
    owner: &WeakEntity<Condr>,
    settings: &Entity<SettingsView>,
    cx: &App,
) -> AnyElement {
    let mode = cx.theme().mode;
    let colors = {
        let view = settings.read(cx);
        if mode.is_dark() {
            view.dark_color_scheme.clone()
        } else {
            view.light_color_scheme.clone()
        }
    };
    let cards_owner = owner.clone();
    v_flex()
        .w_full()
        .gap_6()
        .child(
            SettingsGroup::new().item(language_row(owner)).item(
                SettingRow::new(message!("settings.appearance.theme"), move |_, cx| {
                    let selected = selected_appearance(&cards_owner, cx);
                    h_flex().gap_3().children(Appearance::ALL.map(|appearance| {
                        theme_card(
                            &cards_owner,
                            appearance,
                            selected == appearance.as_str(),
                            cx,
                        )
                    }))
                })
                .vertical(),
            ),
        )
        .child(
            SettingsGroup::new()
                .title(message!("settings.terminal"))
                .item(color_scheme_row(owner, mode, &colors))
                .item(terminal_font_size_row(settings)),
        )
        .into_any_element()
}

fn theme_card(
    owner: &WeakEntity<Condr>,
    appearance: Appearance,
    selected: bool,
    cx: &App,
) -> impl IntoElement {
    let owner = owner.clone();
    let theme = cx.theme();
    let id = format!("first-run-theme-{}", appearance.as_str());
    v_flex()
        .id(SharedString::from(id.clone()))
        .debug_selector(move || id.clone())
        .w(THEME_CARD_WIDTH)
        .gap_2()
        .p_2()
        .rounded(theme.radius_lg)
        .border_2()
        .border_color(if selected {
            theme.primary
        } else {
            theme.border
        })
        .cursor_pointer()
        .on_click(move |_, _, cx| select_appearance(&owner, appearance.as_str(), cx))
        .child(theme_preview(appearance, theme.radius))
        .child(div().text_sm().child(appearance.label()))
}

/// The window each choice gives, drawn in its own colors whatever the current ones are:
/// System as half of each.
fn theme_preview(appearance: Appearance, radius: Pixels) -> impl IntoElement {
    let light = (hsla(0., 0., 0.97, 1.), hsla(0., 0., 0.82, 1.));
    let dark = (
        hsla(220. / 360., 0.13, 0.1, 1.),
        hsla(220. / 360., 0.1, 0.3, 1.),
    );
    let half = |(background, line): (Hsla, Hsla)| {
        v_flex()
            .flex_1()
            .h_full()
            .gap_1()
            .p_2()
            .bg(background)
            .child(div().h(px(3.)).w(relative(0.7)).rounded_full().bg(line))
            .child(div().h(px(3.)).w(relative(0.45)).rounded_full().bg(line))
    };
    h_flex()
        .w_full()
        .h(THEME_PREVIEW_HEIGHT)
        .rounded(radius)
        .overflow_hidden()
        .map(|preview| match appearance {
            Appearance::System => preview.child(half(light)).child(half(dark)),
            Appearance::Light => preview.child(half(light)),
            Appearance::Dark => preview.child(half(dark)),
        })
}
