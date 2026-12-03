//! The General page: what the Device's Server is and how it is doing, its terminal
//! defaults, whether it starts at login, and Restart.

use super::*;
use crate::app::format::relative_age;
use condr_core::protocol::Uptime;
use rust_i18n::t;
use std::borrow::Cow;

/// What the Shell field shows; tests read it without the widget.
#[cfg(all(test, feature = "test-support"))]
pub(in crate::app) fn server_shell(settings: &Entity<SettingsView>, cx: &App) -> SharedString {
    settings.read(cx).shell.draft.clone()
}

/// What typing a shell and leaving the field does; tests call it without the widget.
#[cfg(all(test, feature = "test-support"))]
pub(in crate::app) fn select_server_shell(
    settings: &Entity<SettingsView>,
    shell: SharedString,
    cx: &mut App,
) {
    settings.update(cx, |this, cx| {
        this.shell.draft = shell;
        this.commit(TextFieldId::Shell, cx);
    });
}

/// The first of a Device's own pages: what its Server is and how it is doing, plus its
/// terminal defaults. `this` is the window being rendered, so it must not go through
/// `settings.read(cx)`.
pub(in crate::app) fn general_page(
    this: &SettingsView,
    settings: &Entity<SettingsView>,
    cx: &App,
) -> SettingPage {
    SettingPage::new(t!("settings.general.title"))
        .icon(IconName::Settings2)
        .default_open(true)
        .group(status_group(this, cx))
        .group(
            SettingGroup::new()
                .title(t!("settings.terminal"))
                .item(
                    SettingItem::new(
                        "Shell",
                        text_field_row(settings, TextFieldId::Shell, Some("".into())),
                    )
                    .description(t!("settings.general.shell_description").to_string()),
                )
                .item(
                    SettingItem::new(
                        t!("settings.general.shell_integration"),
                        SettingField::switch(
                            {
                                let settings = settings.clone();
                                move |cx| {
                                    selected_connection(&settings, cx, |c| {
                                        c.model.settings.shell_integration
                                    })
                                    .unwrap_or_default()
                                }
                            },
                            {
                                let settings = settings.clone();
                                move |on, cx| set_shell_integration(&settings, on, cx)
                            },
                        ),
                    )
                    .description(t!("settings.general.shell_integration_description").to_string())
                    .keywords(["prompt", "osc 133", "zsh", "bash", "fish"]),
                ),
        )
        .group(
            SettingGroup::new()
                .title(t!("settings.general.startup"))
                .item(autostart_item(this, settings, cx)),
        )
        // Restart is the Device's own lifecycle, so it lives here for good, apart from
        // the read-only Status; Connections repeats it only while a change waits for it.
        .group(
            SettingGroup::new()
                .title(t!("settings.restart.title"))
                .item(restart_row(this, settings, cx)),
        )
}

/// What Autostart is called here (ADR 0057): Linux starts the Server at boot.
fn autostart_title() -> Cow<'static, str> {
    if cfg!(target_os = "linux") {
        t!("settings.general.autostart_boot")
    } else {
        t!("settings.general.autostart_login")
    }
}

/// Whether this machine's login item starts its Server (ADR 0057).
pub(in crate::app) fn autostart_registered() -> bool {
    condr_server::autostart::registered().is_ok_and(|path| path.is_some())
}

/// The switch for this machine's Autostart. Another Device's is its own login item,
/// which no message reaches, so its page says how to change it there.
fn autostart_item(this: &SettingsView, settings: &Entity<SettingsView>, cx: &App) -> SettingItem {
    let local = this
        .selected_connection(cx, |c| matches!(c.endpoint, Endpoint::Local(_)))
        .unwrap_or(false);
    if !local {
        return SettingItem::new(
            autostart_title(),
            SettingField::render(|_, _, cx| {
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(t!("settings.general.autostart_remote"))
            }),
        )
        .disabled(true);
    }
    SettingItem::new(
        autostart_title(),
        SettingField::switch(
            {
                let settings = settings.clone();
                move |cx| settings.read(cx).autostart
            },
            {
                let settings = settings.clone();
                move |on, cx| set_autostart(&settings, on, cx)
            },
        ),
    )
    .description(t!("settings.general.autostart_description").to_string())
    .keywords([
        "autostart",
        "login",
        "boot",
        "startup",
        "launch agent",
        "systemd",
    ])
}

/// What flipping the Autostart switch does. Registering runs `loginctl` and `systemctl`
/// on Linux, so it happens off the UI thread; a failure is a toast (ADR 0020), and the
/// switch then shows what the login item says.
pub(in crate::app) fn set_autostart(settings: &Entity<SettingsView>, on: bool, cx: &mut App) {
    settings.update(cx, |this, cx| {
        this.autostart = on;
        cx.notify();
    });
    let owner = settings.read(cx).owner.clone();
    let failure = if on {
        t!(
            "settings.general.autostart_on_failed",
            title = autostart_title()
        )
    } else {
        t!(
            "settings.general.autostart_off_failed",
            title = autostart_title()
        )
    }
    .into_owned();
    let Ok(done) = owner.update(cx, |owner, cx| {
        owner.spawn_launch(
            failure,
            move || {
                if on {
                    condr_server::autostart::enable(&condr_server::resolve_server_executable()?)
                } else {
                    condr_server::autostart::disable().map(drop)
                }
            },
            cx,
        )
    }) else {
        return;
    };
    let settings = settings.downgrade();
    cx.spawn(async move |cx| {
        done.await;
        let _ = settings.update(cx, |this, cx| {
            this.autostart = autostart_registered();
            cx.notify();
        });
    })
    .detach();
}

/// What flipping Shell integration does: new Panes start with it or without (ADR 0055).
pub(in crate::app) fn set_shell_integration(
    settings: &Entity<SettingsView>,
    on: bool,
    cx: &mut App,
) {
    settings.update(cx, |this, cx| {
        let key = this.selected_device;
        let _ = this.owner.update(cx, |owner, _| {
            owner.set_server_setting(key, ServerSetting::ShellIntegration(on))
        });
    });
}

/// What the Server last reported about itself: version, uptime, Session counts and the
/// `warn`/`error` records it kept. Refreshed every `STATUS_REFRESH` while Settings is
/// open.
fn status_group(this: &SettingsView, cx: &App) -> SettingGroup {
    let group = SettingGroup::new().title(t!("settings.status.title"));
    let health = this.selected_connection(cx, |c| c.health.clone()).flatten();
    let Some(health) = health else {
        return group.item(SettingItem::render(|_, _, cx| {
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(t!("settings.status.waiting"))
        }));
    };
    let value =
        |text: String| SettingField::render(move |_, _, _| div().text_sm().child(text.clone()));
    let this_version = condr_core::build_identity();
    let mismatch = health.version != this_version;
    let version = health.version.clone();
    let version = SettingItem::new(
        t!("settings.status.version"),
        SettingField::render(move |_, _, cx| {
            div()
                .text_sm()
                .when(mismatch, |this| this.text_color(cx.theme().warning))
                .child(version.clone())
        }),
    )
    .keywords(["version"]);
    let version = if mismatch {
        version
            .description(t!("settings.status.version_differs", version = this_version).to_string())
    } else {
        version
    };
    let session = session_counts(&health);
    let errors = health.recent_errors;
    let mut group = group
        .item(version)
        .item(
            SettingItem::new(
                t!("settings.status.uptime"),
                value(uptime_text(health.uptime_secs).into_owned()),
            )
            .keywords(["uptime"]),
        )
        .item(SettingItem::new("Session", value(session)).keywords(["workspaces", "panes"]));
    if !errors.is_empty() {
        group = group.item(
            SettingItem::new(
                t!("settings.status.recent_errors"),
                SettingField::render(move |_, _, cx| {
                    let muted = cx.theme().muted_foreground;
                    // Newest first, a repeat folded into its latest line.
                    let mut lines: Vec<(&ServerLogRecord, usize)> = Vec::new();
                    for record in errors.iter().rev() {
                        match lines.iter_mut().find(|(seen, _)| {
                            seen.level == record.level && seen.message == record.message
                        }) {
                            Some((_, repeats)) => *repeats += 1,
                            None => lines.push((record, 1)),
                        }
                    }
                    v_flex().gap_1().text_sm().children(lines.into_iter().map(
                        |(record, repeats)| {
                            let color = if record.level == "ERROR" {
                                cx.theme().danger
                            } else {
                                cx.theme().warning
                            };
                            h_flex()
                                .gap_2()
                                .items_start()
                                .child(div().text_color(color).child(record.level.clone()))
                                .child(div().text_color(muted).child(relative_age(record.at)))
                                .child(div().flex_1().min_w_0().child(record.message.clone()))
                                .when(repeats > 1, |line| {
                                    line.child(div().text_color(muted).child(format!("×{repeats}")))
                                })
                        },
                    ))
                }),
            )
            .layout(Axis::Vertical)
            .keywords(["errors", "health"]),
        );
    }
    group
}

/// "1 workspace · 2 tabs · …" for the Session row, in the Server's report order.
fn session_counts(health: &ServerHealth) -> String {
    let (workspaces, tabs, panes, agents, clients) = (
        health.workspaces,
        health.tabs,
        health.panes,
        health.agents,
        health.clients,
    );
    [
        if workspaces == 1 {
            t!("settings.status.workspaces.one", count = workspaces)
        } else {
            t!("settings.status.workspaces.other", count = workspaces)
        },
        if tabs == 1 {
            t!("settings.status.tabs.one", count = tabs)
        } else {
            t!("settings.status.tabs.other", count = tabs)
        },
        if panes == 1 {
            t!("settings.status.panes.one", count = panes)
        } else {
            t!("settings.status.panes.other", count = panes)
        },
        if agents == 1 {
            t!("settings.status.agents.one", count = agents)
        } else {
            t!("settings.status.agents.other", count = agents)
        },
        if clients == 1 {
            t!("settings.status.clients.one", count = clients)
        } else {
            t!("settings.status.clients.other", count = clients)
        },
    ]
    .join(" · ")
}

/// The Server's uptime as `uptime_text` buckets it, in the interface's words.
fn uptime_text(secs: u64) -> Cow<'static, str> {
    match Uptime::of(secs) {
        Uptime::Seconds(seconds) => t!("time.uptime.seconds", seconds = seconds),
        Uptime::Minutes(minutes) => t!("time.uptime.minutes", minutes = minutes),
        Uptime::Hours { hours, minutes } => {
            t!("time.uptime.hours", hours = hours, minutes = minutes)
        }
        Uptime::Days {
            days,
            hours,
            minutes,
        } => t!(
            "time.uptime.days",
            days = days,
            hours = hours,
            minutes = minutes
        ),
    }
}
