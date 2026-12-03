//! The About page: this build, its links, and the update check (ADR 0029).

use super::*;
use rust_i18n::t;
use std::borrow::Cow;

/// Built on every render like the other pages, so a found update or a changed channel
/// shows as soon as the owner notifies. `open_on_update` unfolds its Updates entry in
/// the page list, where the window's first draw selects it.
pub(in crate::app) fn about_page(
    owner: &WeakEntity<Condr>,
    open_on_update: bool,
    cx: &App,
) -> SettingPage {
    let link_row =
        |label: Cow<'static, str>, id: &'static str, button: SharedString, url: &'static str| {
            SettingItem::new(
                label,
                button_field(move || {
                    Button::new(SharedString::from(format!("about-{id}")))
                        .label(button.clone())
                        .on_click(move |_, _, cx| cx.open_url(url))
                }),
            )
            .description(url)
        };
    SettingPage::new(t!("settings.about.title"))
        .icon(IconName::Info)
        .default_open(open_on_update)
        .group(
            SettingGroup::new()
                .item(
                    SettingItem::render(|_, _, cx| {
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
                    })
                    .keywords(["about", "version"]),
                )
                .item(
                    link_row(
                        t!("settings.about.source_code"),
                        "GitHub",
                        "GitHub".into(),
                        REPOSITORY_URL,
                    )
                    .keywords(["github", "repository"]),
                )
                .item(
                    link_row(
                        t!("settings.about.documentation"),
                        "Docs",
                        t!("settings.about.docs").into(),
                        DOCS_URL,
                    )
                    .keywords(["docs", "website", "help"]),
                ),
        )
        .group(updates_group(owner, cx))
}

/// The update check: the newer build it found, if any, its switch, its channel and the
/// Check button (ADR 0029).
fn updates_group(owner: &WeakEntity<Condr>, cx: &App) -> SettingGroup {
    let (state, checking) = owner
        .upgrade()
        .map(|owner| {
            let owner = owner.read(cx);
            (owner.updates.state().clone(), owner.updates.checking())
        })
        .unwrap_or_default();
    let selected_owner = owner.clone();
    let select_owner = owner.clone();
    let check_now_owner = owner.clone();
    let options = UpdateChannel::ALL
        .map(|channel| (channel.as_str().into(), channel.label().into()))
        .to_vec();
    let check_now_status = match &state {
        UpdateState::UpToDate => t!("settings.updates.up_to_date"),
        UpdateState::Unknown | UpdateState::Available(_) => t!("settings.updates.look_now"),
    };
    let available = match state {
        UpdateState::Available(update) => Some(update),
        UpdateState::Unknown | UpdateState::UpToDate => None,
    };
    SettingGroup::new()
        .title(t!("settings.updates.title"))
        .items(available.map(|update| {
            let url = update.url.clone();
            SettingItem::new(
                t!("settings.updates.available", name = update.name),
                button_field(move || {
                    let url = url.clone();
                    Button::new("about-view-update")
                        .debug_selector(|| "about-view-update".into())
                        .label(t!("settings.updates.view"))
                        .on_click(move |_, _, cx| cx.open_url(&url))
                }),
            )
            .description(update.url)
            .keywords(["update", "release", "download"])
        }))
        .item(
            SettingItem::new(
                t!("settings.updates.automatic"),
                condr_switch(
                    owner,
                    true,
                    |condr| condr.updates.automatic(),
                    |condr, enabled, cx| condr.set_auto_check_updates(enabled, cx),
                ),
            )
            .description(t!("settings.updates.automatic_description").to_string())
            .keywords(["update", "version"]),
        )
        .item(
            SettingItem::new(
                t!("settings.updates.channel"),
                SettingField::dropdown(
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
                        let channel = UpdateChannel::from_str(&value);
                        let _ = select_owner
                            .update(cx, |owner, cx| owner.set_update_channel(channel, cx));
                    },
                )
                .default_value(UpdateChannel::of_this_build().as_str()),
            )
            .description(t!("settings.updates.channel_description").to_string())
            .keywords(["update", "nightly", "stable", "version"]),
        )
        .item(
            SettingItem::new(
                t!("settings.updates.check_now"),
                button_field(move || {
                    let owner = check_now_owner.clone();
                    Button::new("about-check-updates")
                        .debug_selector(|| "about-check-updates".into())
                        .label(t!("settings.updates.check"))
                        .loading(checking)
                        .on_click(move |_, _, cx| {
                            let _ = owner.update(cx, |owner, cx| owner.check_for_updates_now(cx));
                        })
                }),
            )
            .description(check_now_status.to_string())
            .keywords(["update", "version"]),
        )
}
