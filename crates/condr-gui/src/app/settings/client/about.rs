//! The About page: this build, its links, and the update check (ADR 0029, ADR 0097).

use super::*;
use crate::widgets::format::{file_size_text, relative_age};
use rust_i18n::t;
use std::borrow::Cow;

/// Built on every render like the other pages, so a found update or a changed channel
/// shows as soon as the owner notifies.
pub(in crate::app) fn about_page(owner: &WeakEntity<Condr>, cx: &App) -> SettingsPage {
    let link_row =
        |label: Cow<'static, str>, id: &'static str, button: SharedString, url: &'static str| {
            SettingRow::new(
                label,
                button_field(move || {
                    Button::new(SharedString::from(format!("about-{id}")))
                        .label(button.clone())
                        .on_click(move |_, _, cx| cx.open_url(url))
                }),
            )
            .description(url)
        };
    SettingsPage::new(t!("settings.about.title"))
        .group(
            SettingsGroup::new()
                .item(lazy(|_, cx| {
                    h_flex()
                        .gap_3()
                        .items_center()
                        .child(img(APP_LOGO).size_8())
                        .child(
                            v_flex().child(condr_core::APP_NAME).child(
                                div()
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(t!(
                                        "settings.about.version",
                                        version = condr_core::build_identity()
                                    )),
                            ),
                        )
                }))
                .item(link_row(
                    t!("settings.about.source_code"),
                    "GitHub",
                    "GitHub".into(),
                    REPOSITORY_URL,
                ))
                .item(link_row(
                    t!("settings.about.documentation"),
                    "Docs",
                    t!("settings.about.docs").into(),
                    DOCS_URL,
                )),
        )
        .group(updates_group(owner, cx))
}

/// The update check (ADR 0029, ADR 0097): one row whose title says where the check
/// stands, whose description says more, and whose button is what can be done next, then
/// its switch and its channel.
fn updates_group(owner: &WeakEntity<Condr>, cx: &App) -> SettingsGroup {
    let (state, checking, downloads, channel) = owner
        .upgrade()
        .map(|owner| {
            let updates = &owner.read(cx).updates;
            (
                updates.state().clone(),
                updates.checking(),
                updates.downloads(),
                updates.channel(),
            )
        })
        .unwrap_or((
            UpdateState::Unknown,
            false,
            false,
            UpdateChannel::of_this_build(),
        ));
    let selected_owner = owner.clone();
    let select_owner = owner.clone();
    let options = UpdateChannel::ALL
        .map(|channel| (channel.as_str().into(), channel_label(channel).into()))
        .to_vec();
    SettingsGroup::new()
        .title(t!("settings.updates.title"))
        .item(status_row(owner, state, checking, channel))
        .item(
            SettingRow::new(
                if downloads {
                    t!("settings.updates.automatic_download")
                } else {
                    t!("settings.updates.automatic")
                },
                condr_switch(
                    owner,
                    "auto-check-updates",
                    t!("settings.updates.automatic"),
                    true,
                    |condr| condr.updates.automatic(),
                    |condr, enabled, cx| condr.set_auto_check_updates(enabled, cx),
                ),
            )
            .description(if downloads {
                t!("settings.updates.automatic_download_description").to_string()
            } else {
                t!("settings.updates.automatic_description").to_string()
            }),
        )
        .item(
            SettingRow::dropdown(
                "update-channel",
                t!("settings.updates.channel"),
                options,
                move |cx| {
                    selected_owner
                        .upgrade()
                        .map_or_else(UpdateChannel::of_this_build, |owner| {
                            owner.read(cx).updates.channel()
                        })
                        .as_str()
                        .into()
                },
                move |value: SharedString, cx| {
                    let channel = UpdateChannel::parse(&value);
                    let _ =
                        select_owner.update(cx, |owner, cx| owner.set_update_channel(channel, cx));
                },
                Some(UpdateChannel::of_this_build().as_str()),
            )
            .description(t!("settings.updates.channel_description").to_string()),
        )
}

/// What the row's button does.
enum Next {
    Check,
    RetryDownload,
    /// Disabled and spinning while the package downloads.
    Install {
        ready: bool,
    },
    View(SharedString),
}

fn status_row(
    owner: &WeakEntity<Condr>,
    state: UpdateState,
    checking: bool,
    channel: UpdateChannel,
) -> SettingRow {
    let (title, description, next): (Cow<'static, str>, Cow<'static, str>, Next) = match state {
        _ if checking => (
            t!("settings.updates.checking"),
            channel_label(channel),
            Next::Check,
        ),
        UpdateState::Unknown => (
            t!("settings.updates.unchecked"),
            t!("settings.updates.look_now"),
            Next::Check,
        ),
        UpdateState::UpToDate(at) => (
            t!("settings.updates.up_to_date"),
            t!("settings.updates.checked", age = relative_age(at)),
            Next::Check,
        ),
        UpdateState::CheckFailed(error) => (
            t!("settings.updates.check_failed"),
            Cow::Owned(error.to_string()),
            Next::Check,
        ),
        UpdateState::Available(update) => match update.package {
            PackageState::View(url) => (
                t!("settings.updates.available", name = update.name),
                Cow::Owned(url.to_string()),
                Next::View(url),
            ),
            PackageState::Downloading { received, total } => (
                t!("settings.updates.downloading", name = update.name),
                match total.filter(|total| *total > 0) {
                    Some(total) => t!(
                        "settings.updates.progress",
                        percent = received * 100 / total,
                        received = file_size_text(received as usize),
                        total = file_size_text(total as usize)
                    ),
                    None => Cow::Owned(file_size_text(received as usize)),
                },
                Next::Install { ready: false },
            ),
            PackageState::Ready(_) => (
                t!("settings.updates.downloaded", name = update.name),
                t!("settings.updates.install_description"),
                Next::Install { ready: true },
            ),
            PackageState::Failed(error) => (
                t!("settings.updates.download_failed", name = update.name),
                Cow::Owned(error.to_string()),
                Next::RetryDownload,
            ),
        },
    };
    let owner = owner.clone();
    SettingRow::new(title, move |_, _| {
        let button = Button::new("about-update")
            .debug_selector(|| "about-update".into())
            .small()
            .outline();
        match next {
            Next::Check => button
                .label(t!("settings.updates.check"))
                .loading(checking)
                .on_click(move |_, _, cx| {
                    let _ = owner.update(cx, |owner, cx| owner.check_for_updates_now(cx));
                }),
            Next::RetryDownload => {
                button
                    .label(t!("settings.updates.retry"))
                    .on_click(move |_, _, cx| {
                        let _ = owner.update(cx, |owner, cx| owner.download_update_again(cx));
                    })
            }
            Next::Install { ready } => button
                .label(t!("settings.updates.install"))
                .loading(!ready)
                .disabled(!ready)
                .on_click(move |_, window, cx| {
                    let _ = owner.update(cx, |owner, cx| owner.install_update(window, cx));
                }),
            Next::View(url) => button
                .label(t!("settings.updates.view"))
                .on_click(move |_, _, cx| cx.open_url(&url)),
        }
    })
    .description(description)
}
