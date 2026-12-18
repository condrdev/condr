//! Step 5: the Companion's downloads, and Settings › Pair device's Pair and Connections
//! groups, without the devices already paired or the card's closed and restart states: the
//! Pair group shows only while a phone could reach this computer, and Connections is the
//! way in until then (ADR 0105).

use super::super::settings::{SettingsView, can_pair, connections_group, pairing_group, qr};
use super::*;
use crate::widgets::icons::CondrIconName;
use gpui_kit::component::hover_card::HoverCard;

/// Where the Companion installs from. condr.dev redirects each to where it is published,
/// so a move changes the website, not the GUIs already installed.
const COMPANION_IOS: &str = "https://condr.dev/download/ios";
const COMPANION_ANDROID: &str = "https://condr.dev/download/android";

/// The QR code a download button shows on hover, read from a phone held up to the screen.
const DOWNLOAD_QR_SIDE: Rems = rems(9.);

pub(super) fn render(settings: &Entity<SettingsView>, cx: &App) -> AnyElement {
    let this = settings.read(cx);
    v_flex()
        .w_full()
        .gap_6()
        .children(can_pair(this, cx).then(|| pairing_group(this, settings, cx)))
        .child(connections_group(this, settings, cx))
        .into_any_element()
}

/// The Companion's two downloads, each opening in the browser and showing its QR code on
/// hover.
pub(super) fn downloads() -> AnyElement {
    h_flex()
        .gap_2()
        .child(download(
            "companion-ios",
            "iOS",
            COMPANION_IOS,
            "TestFlight",
        ))
        .child(download(
            "companion-android",
            "Android",
            COMPANION_ANDROID,
            "APK",
        ))
        .into_any_element()
}

fn download(
    id: &'static str,
    label: &'static str,
    url: &'static str,
    caption: &'static str,
) -> impl IntoElement {
    HoverCard::new(id)
        .anchor(Anchor::TopRight)
        .trigger(
            Button::new(id)
                .debug_selector(move || id.into())
                .outline()
                .icon(Icon::new(CondrIconName::QrCode))
                .label(label)
                .on_click(move |_, _, cx| cx.open_url(url)),
        )
        .content(move |_, window, cx| {
            v_flex()
                .debug_selector(move || format!("{id}-qr"))
                .items_center()
                .gap_1()
                .child(qr::qr_code(
                    id,
                    url,
                    DOWNLOAD_QR_SIDE.to_pixels(window.rem_size()),
                ))
                .child(
                    div()
                        .text_xs()
                        .text_color(cx.theme().muted_foreground)
                        .child(caption),
                )
        })
}
