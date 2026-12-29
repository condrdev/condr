//! The Terminal & Chat page: how both behave. How they look is on Appearance.

use super::*;
use crate::app::new_chat::OpensAs;
use rust_i18n::t;

pub(in crate::app) fn terminal_and_chat_page(owner: &WeakEntity<Condr>) -> SettingsPage {
    SettingsPage::new(t!("settings.terminal_and_chat"))
        .group(SettingsGroup::new().item(new_tab_row(owner)))
        .group(
            SettingsGroup::new()
                .title(message!("settings.terminal"))
                .item(SettingRow::new(
                    message!("settings.copy_on_select"),
                    condr_switch(
                        owner,
                        "copy-on-select",
                        t!("settings.copy_on_select"),
                        false,
                        |condr| condr.copy_on_select,
                        |condr, enabled, cx| condr.set_copy_on_select(enabled, cx),
                    ),
                )),
        )
}

/// Whether a new Tab is a terminal or a Chat (ADR 0115).
fn new_tab_row(owner: &WeakEntity<Condr>) -> SettingRow {
    let (get_owner, set_owner) = (owner.clone(), owner.clone());
    let options = OpensAs::ALL
        .map(|opens| (opens.as_str().into(), opens.label().into()))
        .to_vec();
    SettingRow::dropdown(
        "new-tab-opens",
        message!("settings.new_tab_opens"),
        options,
        move |cx| {
            get_owner
                .upgrade()
                .map(|owner| owner.read(cx).new_tab_opens)
                .unwrap_or_default()
                .as_str()
                .into()
        },
        move |value: SharedString, cx| {
            let opens = OpensAs::from_str(&value);
            let _ = set_owner.update(cx, |owner, cx| owner.set_new_tab_opens(opens, cx));
        },
        Some(OpensAs::default().as_str()),
    )
}
