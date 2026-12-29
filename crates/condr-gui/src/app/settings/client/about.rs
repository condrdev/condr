//! The About page: this build, its links and licenses, the update check (ADR 0029,
//! ADR 0097), and what diagnoses it.

use super::*;
use crate::widgets::format::{file_size_text, relative_age};
use rust_i18n::t;

/// The id of the row that says where the update check stands, as its title does.
pub(in crate::app) const UPDATE_STATUS_ROW: &str = "update-status";

/// The id of the row that opens the Licenses page, where the search goes at once.
pub(in crate::app) const LICENSES_ROW: &str = "licenses";

/// Built on every render like the other pages, so a found update or a changed channel
/// shows as soon as the owner notifies.
pub(in crate::app) fn about_page(
    owner: &WeakEntity<Condr>,
    settings: &Entity<SettingsView>,
    cx: &App,
) -> SettingsPage {
    let link_row = |label: Message, id: &'static str, button: SharedString, url: &'static str| {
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
                    message!("settings.about.source_code"),
                    "GitHub",
                    "GitHub".into(),
                    REPOSITORY_URL,
                ))
                .item(link_row(
                    message!("settings.about.documentation"),
                    "Docs",
                    t!("settings.about.docs").into(),
                    DOCS_URL,
                ))
                .item(licenses_row(settings)),
        )
        .group(updates_group(owner, cx))
        .groups(developer_groups(owner))
}

fn licenses_row(settings: &Entity<SettingsView>) -> SettingRow {
    let settings = settings.downgrade();
    SettingRow::new(
        message!("settings.licenses.title"),
        button_field(move || {
            Button::new("about-licenses")
                .debug_selector(|| "about-licenses".into())
                .label(t!("settings.updates.view"))
                .on_click(move |_, window, cx| {
                    let _ = settings.update(cx, |this, cx| {
                        this.navigate(SettingsTarget::Page(SettingsPageId::Licenses), window, cx)
                    });
                })
        }),
    )
    .id(LICENSES_ROW)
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
        .map(|channel| (channel.as_str().into(), channel_label(channel).shown))
        .to_vec();
    SettingsGroup::new()
        .title(message!("settings.updates.title"))
        .item(status_row(owner, state, checking, channel))
        .item(
            SettingRow::new(
                if downloads {
                    message!("settings.updates.automatic_download")
                } else {
                    message!("settings.updates.automatic")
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
                message!("settings.updates.automatic_download_description")
            } else {
                message!("settings.updates.automatic_description")
            }),
        )
        .item(
            SettingRow::dropdown(
                "update-channel",
                message!("settings.updates.channel"),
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
            .description(message!("settings.updates.channel_description")),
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
    let (title, description, next): (Message, Message, Next) = match state {
        _ if checking => (
            message!("settings.updates.checking"),
            channel_label(channel),
            Next::Check,
        ),
        UpdateState::Unknown => (
            message!("settings.updates.unchecked"),
            message!("settings.updates.look_now"),
            Next::Check,
        ),
        UpdateState::UpToDate(at) => (
            message!("settings.updates.up_to_date"),
            message!("settings.updates.checked", age = relative_age(at)),
            Next::Check,
        ),
        UpdateState::CheckFailed(error) => (
            message!("settings.updates.check_failed"),
            SharedString::from(error.to_string()).into(),
            Next::Check,
        ),
        UpdateState::Available(update) => match update.package {
            PackageState::View(url) => (
                message!("settings.updates.available", name = update.name),
                SharedString::from(url.to_string()).into(),
                Next::View(url),
            ),
            PackageState::Downloading { received, total } => (
                message!("settings.updates.downloading", name = update.name),
                match total.filter(|total| *total > 0) {
                    Some(total) => message!(
                        "settings.updates.progress",
                        percent = received * 100 / total,
                        received = file_size_text(received as usize),
                        total = file_size_text(total as usize)
                    ),
                    None => SharedString::from(file_size_text(received as usize)).into(),
                },
                Next::Install { ready: false },
            ),
            PackageState::Ready(_) => (
                message!("settings.updates.downloaded", name = update.name),
                message!("settings.updates.install_description"),
                Next::Install { ready: true },
            ),
            PackageState::Failed(error) => (
                message!("settings.updates.download_failed", name = update.name),
                SharedString::from(error.to_string()).into(),
                Next::RetryDownload,
            ),
        },
    };
    let owner = owner.clone();
    SettingRow::new(title, move |_, _| {
        let button = Button::new("about-update")
            .debug_selector(|| "about-update".into())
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
    .id(UPDATE_STATUS_ROW)
    .description(description)
}
