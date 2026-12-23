//! The Terminal page: how terminals behave. How they look is on Appearance.

use super::*;
use rust_i18n::t;

pub(in crate::app) fn terminal_page(owner: &WeakEntity<Condr>) -> SettingsPage {
    SettingsPage::new(t!("settings.terminal")).group(SettingsGroup::new().item(SettingRow::new(
        message!("settings.copy_on_select"),
        condr_switch(
            owner,
            "copy-on-select",
            t!("settings.copy_on_select"),
            false,
            |condr| condr.copy_on_select,
            |condr, enabled, cx| condr.set_copy_on_select(enabled, cx),
        ),
    )))
}
