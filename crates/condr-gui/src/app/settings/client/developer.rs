//! The Developer page: the FPS monitor and where this machine's Condr keeps its files.

use super::*;
use rust_i18n::t;

pub(in crate::app) fn developer_page(owner: &WeakEntity<Condr>) -> SettingsPage {
    SettingsPage::new(t!("settings.developer.title"))
        .group(
            SettingsGroup::new()
                .title(message!("settings.developer.diagnostics"))
                .item(
                    SettingRow::new(
                        message!("settings.developer.fps_monitor"),
                        condr_switch(
                            owner,
                            "fps-monitor",
                            t!("settings.developer.fps_monitor"),
                            false,
                            |condr| condr.fps_monitor,
                            |condr, enabled, cx| condr.set_fps_monitor(enabled, cx),
                        ),
                    )
                    .description(message!("settings.developer.fps_monitor_description")),
                ),
        )
        .group(
            SettingsGroup::new()
                .title(message!("settings.developer.locations"))
                .item(location_row(
                    owner,
                    "settings.developer.application",
                    std::env::current_exe()
                        .ok()
                        .and_then(|exe| exe.parent().map(std::path::Path::to_path_buf)),
                ))
                .item(location_row(
                    owner,
                    "settings.developer.config",
                    condr_core::config_directory(),
                ))
                .item(location_row(
                    owner,
                    "settings.developer.data",
                    condr_core::data_directory(),
                ))
                .item(location_row(
                    owner,
                    "settings.developer.state",
                    condr_core::state_directory(),
                ))
                .item(location_row(
                    owner,
                    "settings.developer.logs",
                    condr_core::log_directory(),
                )),
        )
}

/// One directory of this machine's Condr, its path as the description and an Open
/// button that shows it in the file manager. A directory the platform cannot name
/// has no button. Only this machine: the protocol carries no Server paths. `key` names
/// the label's message and the button.
fn location_row(owner: &WeakEntity<Condr>, key: &'static str, path: Option<PathBuf>) -> SettingRow {
    let label = message!(key);
    let Some(path) = path else {
        return SettingRow::new(label, |_, _| div())
            .description(message!("settings.developer.unavailable"));
    };
    let description = SharedString::from(path.display().to_string());
    let owner = owner.clone();
    SettingRow::new(
        label.clone(),
        button_field(move || {
            let owner = owner.clone();
            let path = path.clone();
            let label = label.clone();
            Button::new(SharedString::from(format!("open-location-{key}")))
                .label(t!("settings.developer.open"))
                .on_click(move |_, _, cx| {
                    let path = path.clone();
                    let _ = owner.update(cx, |owner, cx| {
                        let files = owner.file_manager.clone();
                        owner
                            .spawn_launch(
                                t!("settings.developer.open_failed", location = label.shown)
                                    .into_owned(),
                                move || files.open(&path),
                                cx,
                            )
                            .detach()
                    });
                })
        }),
    )
    .description(description)
}
