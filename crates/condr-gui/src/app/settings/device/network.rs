//! The Network page: the proxy this machine reaches out through (ADR 0038).

use super::*;
use rust_i18n::t;
use std::borrow::Cow;

/// How this machine reaches out (ADR 0038): the proxy its Server's relay connection and
/// its GUI's update check go through. Peer-to-peer takes a change when Condr restarts.
pub(in crate::app) fn network_page(
    this: &SettingsView,
    settings: &Entity<SettingsView>,
    cx: &App,
) -> SettingPage {
    let allowed = reach_allowed(this, cx);
    let (current, pending) = this
        .selected_connection(cx, |c| {
            (
                c.model.settings.proxy.mode,
                c.running_proxy
                    .as_ref()
                    .is_some_and(|running| *running != c.model.settings.proxy),
            )
        })
        .unwrap_or_default();
    let mode = SettingField::dropdown(
        ProxyMode::ALL
            .into_iter()
            .map(|mode| (mode.as_str().into(), proxy_mode_label(mode).into()))
            .collect(),
        {
            let settings = settings.clone();
            move |cx| {
                selected_connection(&settings, cx, |c| c.model.settings.proxy.mode)
                    .unwrap_or_default()
                    .as_str()
                    .into()
            }
        },
        {
            let settings = settings.clone();
            move |mode, cx| set_proxy_mode(&settings, ProxyMode::parse(&mode), cx)
        },
    )
    .default_value(ProxyMode::System.as_str());
    let mut group = SettingGroup::new().item(
        reachability_item(
            t!("settings.network.proxy"),
            allowed,
            mode,
            move |options| {
                Button::new("proxy-mode")
                    .label(proxy_mode_label(current))
                    .dropdown_caret(true)
                    .outline()
                    .with_size(options.size())
                    .disabled(true)
                    .tooltip(reachability_locked())
            },
        )
        .description(t!("settings.network.proxy_description").to_string())
        .keywords(["proxy", "https_proxy", "network"]),
    );
    if current == ProxyMode::Manual {
        group = group.item(
            SettingItem::new(
                t!("settings.network.proxy_url"),
                text_field_row(settings, TextFieldId::ProxyUrl, Some("".into())),
            )
            .description(t!("settings.network.proxy_url_description").to_string())
            .disabled(!allowed)
            .keywords(["proxy"]),
        );
    }
    if pending {
        group = group.item(restart_row(this, settings, cx));
    }
    SettingPage::new(t!("settings.network.title"))
        .icon(IconName::Globe)
        .group(group)
}

fn proxy_mode_label(mode: ProxyMode) -> Cow<'static, str> {
    match mode {
        ProxyMode::System => t!("settings.network.proxy_system"),
        ProxyMode::None => t!("settings.network.proxy_none"),
        ProxyMode::Manual => t!("settings.network.proxy_manual"),
    }
}

/// The Proxy URL a Server stores, as its Bootstrap or last event reported it.
pub(in crate::app) fn connection_proxy_url(
    owner: &WeakEntity<Condr>,
    key: ConnectionKey,
    cx: &App,
) -> SharedString {
    read_connection(owner, key, cx, |connection| {
        connection.model.settings.proxy.url.clone().into()
    })
    .unwrap_or_default()
}

/// What choosing a proxy mode does; tests call it without the dropdown.
pub(in crate::app) fn set_proxy_mode(
    settings: &Entity<SettingsView>,
    mode: ProxyMode,
    cx: &mut App,
) {
    settings.update(cx, |this, cx| {
        if !reach_allowed(this, cx) {
            return;
        }
        let key = this.selected_device;
        let _ = this.owner.update(cx, |owner, _| {
            owner.set_server_setting(key, ServerSetting::ProxyMode(mode))
        });
    });
}

/// What typing a Proxy URL and leaving the field does; tests call it without the widget.
#[cfg(all(test, feature = "test-support"))]
pub(in crate::app) fn set_proxy_url(
    settings: &Entity<SettingsView>,
    url: SharedString,
    cx: &mut App,
) {
    settings.update(cx, |this, cx| {
        this.proxy_url.draft = url;
        this.commit(TextFieldId::ProxyUrl, cx);
    });
}

impl SettingsView {
    /// Sends the Proxy URL draft once it is one the Server takes; a refused draft stays in
    /// the field with the reason beside it.
    pub(in crate::app::settings) fn commit_proxy_url(
        &mut self,
        cx: &mut Context<Self>,
    ) -> CommitOutcome {
        let url = self.proxy_url.draft.trim().to_owned();
        if let Err(error) = condr_core::check_proxy_url(&url) {
            self.proxy_url_refused = Some(error.into());
            return CommitOutcome::Invalid;
        }
        self.proxy_url_refused = None;
        if !reach_allowed(self, cx) {
            return CommitOutcome::Unavailable;
        }
        let key = self.selected_device;
        CommitOutcome::from_queued(
            self.owner
                .update(cx, |owner, _| {
                    owner.set_server_setting(key, ServerSetting::ProxyUrl(url))
                })
                .unwrap_or(false),
        )
    }
}
