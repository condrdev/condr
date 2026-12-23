//! The Notifications page: this Client's OS notifications.

use super::*;
use rust_i18n::t;

pub(in crate::app) fn notifications_page(owner: &WeakEntity<Condr>) -> SettingsPage {
    let test_owner = owner.clone();
    SettingsPage::new(t!("settings.notifications.title")).group(
        SettingsGroup::new()
            .item(
                SettingRow::new(
                    message!("settings.notifications.enable"),
                    condr_switch(
                        owner,
                        "notifications",
                        t!("settings.notifications.enable"),
                        true,
                        |condr| condr.notifications,
                        |condr, enabled, cx| condr.set_notifications(enabled, cx),
                    ),
                )
                .description(message!("settings.notifications.enable_description")),
            )
            .item(SettingRow::new(
                message!("settings.notifications.test"),
                button_field(move || {
                    let owner = test_owner.clone();
                    Button::new("send-test-notification")
                        .debug_selector(|| "send-test-notification".into())
                        .label(t!("settings.notifications.send"))
                        .on_click(move |_, _, cx| {
                            let _ = owner.update(cx, |owner, cx| owner.send_test_notification(cx));
                        })
                }),
            )),
    )
}
