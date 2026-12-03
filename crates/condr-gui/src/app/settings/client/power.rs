//! The Power page: keeping the screen awake.

use super::*;
use rust_i18n::t;

pub(in crate::app) fn power_page(owner: &WeakEntity<Condr>) -> SettingsPage {
    SettingsPage::new(t!("settings.power.title")).group(
        SettingsGroup::new().item(
            SettingRow::new(
                t!("power.keep_awake"),
                condr_switch(
                    owner,
                    "keep-awake",
                    t!("power.keep_awake"),
                    false,
                    |condr| condr.keep_awake,
                    |condr, enabled, cx| condr.set_keep_awake(enabled, cx),
                ),
            )
            .description(t!("settings.power.keep_awake_description").to_string()),
        ),
    )
}
