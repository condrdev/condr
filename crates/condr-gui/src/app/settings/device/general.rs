//! The General page: how a remote Device is reached (ADR 0113), what the Device's Server is
//! and how it is doing, its terminal defaults, whether it starts at login, and Restart.

use super::*;
use crate::app::device_details::{LinkText, MachineText, SpaceText, joined};
use crate::widgets::format::relative_age;
use condr_core::protocol::{DEFAULT_CHAT_IDLE_MINUTES, Uptime};
use rust_i18n::t;
use std::borrow::Cow;

/// What the Shell field shows; tests read it without the widget.
#[cfg(all(test, feature = "test-support"))]
pub(in crate::app) fn server_shell(settings: &Entity<SettingsView>, cx: &App) -> SharedString {
    settings.read(cx).shell.draft.clone()
}

/// What typing a shell and leaving the field does; tests and the screenshots call it without
/// the widget.
#[cfg(all(feature = "test-support", any(test, target_os = "macos")))]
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
) -> SettingsPage {
    SettingsPage::new(t!("settings.general.title"))
        .groups(connection_group(this, cx))
        .group(status_group(this, cx))
        .group(
            SettingsGroup::new()
                .title(message!("settings.terminal"))
                .item(
                    SettingRow::text_field(
                        "Shell",
                        settings,
                        TextFieldId::Shell,
                        Some("".into()),
                        false,
                    )
                    .description(message!("settings.general.shell_description")),
                )
                .item(
                    SettingRow::switch(
                        "shell-integration",
                        message!("settings.general.shell_integration"),
                        {
                            let settings = settings.clone();
                            move |cx| {
                                selected_connection(&settings, cx, |c| {
                                    c.model.settings().shell_integration
                                })
                                .unwrap_or_default()
                            }
                        },
                        {
                            let settings = settings.clone();
                            move |on, cx| set_shell_integration(&settings, on, cx)
                        },
                    )
                    .description(message!("settings.general.shell_integration_description")),
                ),
        )
        .groups(chat_group(this, settings, cx))
        .group(startup_group(this, settings, cx))
        // Restart is the Device's own lifecycle, so it lives here for good, apart from
        // the read-only Status; Connections repeats it only while a change waits for it.
        .group(
            SettingsGroup::new()
                .title(message!("settings.restart.title"))
                .item(restart_row(this, settings, cx)),
        )
}

/// What Autostart is called here (ADR 0057): Linux starts the Server at boot.
fn autostart_title() -> Message {
    if cfg!(target_os = "linux") {
        message!("settings.general.autostart_boot")
    } else {
        message!("settings.general.autostart_login")
    }
}

/// Whether this machine's login item starts its Server (ADR 0057).
pub(in crate::app) fn autostart_registered() -> bool {
    condr_host::autostart::registered().is_ok_and(|path| path.is_some())
}

/// When the Device's Server starts and, on this machine, whether it outlives the GUI (ADR
/// 0111): the GUI only ever stops the Server beside it.
fn startup_group(this: &SettingsView, settings: &Entity<SettingsView>, cx: &App) -> SettingsGroup {
    let local = this
        .selected_connection(cx, |c| matches!(c.endpoint, Endpoint::Local(_)))
        .unwrap_or(false);
    let group = SettingsGroup::new()
        .title(message!("settings.general.startup"))
        .item(autostart_item(local, settings));
    if !local {
        return group;
    }
    group.item(SettingRow::new(
        message!("settings.general.keep_running"),
        condr_switch(
            &this.owner,
            "keep-running-after-quit",
            t!("settings.general.keep_running"),
            true,
            |condr| condr.keep_running_after_quit,
            |condr, enabled, cx| condr.set_keep_running_after_quit(enabled, cx),
        ),
    ))
}

/// The switch for this machine's Autostart. Another Device's is its own login item,
/// which no message reaches, so its page says how to change it there.
fn autostart_item(local: bool, settings: &Entity<SettingsView>) -> SettingRow {
    if !local {
        return SettingRow::new(autostart_title(), |_, cx| {
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(t!("settings.general.autostart_remote"))
        })
        .disabled(true);
    }
    SettingRow::switch(
        "autostart",
        autostart_title(),
        {
            let settings = settings.clone();
            move |cx| settings.read(cx).autostart
        },
        {
            let settings = settings.clone();
            move |on, cx| set_autostart(&settings, on, cx)
        },
    )
    .description(message!("settings.general.autostart_description"))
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
            title = autostart_title().shown
        )
    } else {
        t!(
            "settings.general.autostart_off_failed",
            title = autostart_title().shown
        )
    }
    .into_owned();
    let Ok(done) = owner.update(cx, |owner, cx| {
        owner.spawn_launch(
            failure,
            move || {
                if on {
                    condr_host::autostart::enable(&condr_host::resolve_server_executable()?)
                } else {
                    condr_host::autostart::disable().map(drop)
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

/// How long the Agent of a Chat may be idle before its process ends (ADR 0115); `None` for a
/// Server that has no such setting.
fn chat_group(
    this: &SettingsView,
    settings: &Entity<SettingsView>,
    cx: &App,
) -> Option<SettingsGroup> {
    let now = this.selected_connection(cx, |c| c.model.settings().chat_idle_minutes)??;
    let mut choices = vec![30, 60, 180, 480];
    // One written into `config.toml` by hand.
    if now != 0 && !choices.contains(&now) {
        choices.push(now);
        choices.sort_unstable();
    }
    choices.push(0);
    let options = choices
        .into_iter()
        .map(|minutes| (minutes.to_string().into(), chat_idle_label(minutes).into()))
        .collect();
    let (get, set) = (settings.clone(), settings.clone());
    Some(
        SettingsGroup::new().title(message!("new_chat.chat")).item(
            SettingRow::dropdown(
                "chat-idle",
                message!("settings.general.chat_idle"),
                options,
                move |cx| {
                    selected_connection(&get, cx, |c| c.model.settings().chat_idle_minutes)
                        .flatten()
                        .unwrap_or(DEFAULT_CHAT_IDLE_MINUTES)
                        .to_string()
                        .into()
                },
                move |minutes, cx| {
                    if let Ok(minutes) = minutes.parse() {
                        set_chat_idle(&set, minutes, cx);
                    }
                },
                Some("60"),
            )
            .description(message!("settings.general.chat_idle_description")),
        ),
    )
}

fn chat_idle_label(minutes: u32) -> Cow<'static, str> {
    match (minutes / 60, minutes % 60) {
        (0, 0) => t!("settings.general.chat_idle_never"),
        (1, 0) => t!("settings.general.chat_idle_hours.one", count = 1),
        (hours, 0) => t!("settings.general.chat_idle_hours.other", count = hours),
        (0, 1) => t!("settings.general.chat_idle_minutes.one", count = 1),
        _ => t!("settings.general.chat_idle_minutes.other", count = minutes),
    }
}

/// What choosing how long an Agent may be idle does; tests call it without the dropdown.
pub(in crate::app) fn set_chat_idle(settings: &Entity<SettingsView>, minutes: u32, cx: &mut App) {
    settings.update(cx, |this, cx| {
        let key = this.selected_device;
        let _ = this.owner.update(cx, |owner, _| {
            owner.set_server_setting(key, ServerSetting::ChatIdleMinutes(minutes))
        });
    });
}

/// How this Client reaches a remote Device, measured again while the page is open
/// (ADR 0113); `None` for this machine's own Server.
fn connection_group(this: &SettingsView, cx: &App) -> Option<SettingsGroup> {
    let link = this
        .selected_connection(cx, |c| {
            LinkText::of(&c.endpoint, &c.details.link, Instant::now())
        })
        .flatten()?;
    let value = |text: String| move |_: &mut Window, _: &mut App| div().text_sm().child(text);
    let path = link.path();
    Some(
        SettingsGroup::new()
            .title(message!("connection.link.title"))
            .item(SettingRow::new(
                message!("connection.link.method"),
                value(link.method.into()),
            ))
            .item(match link.address {
                Some(address) => {
                    SettingRow::new(message!("connection.link.address"), value(address))
                }
                None => SettingRow::new(message!("connection.link.path"), value(path)),
            })
            .item(SettingRow::new(
                message!("connection.link.latency"),
                value(link.latency),
            )),
    )
}

/// What the Server last reported about itself: version, uptime, Session counts and the
/// `warn`/`error` records it kept. Refreshed every `STATUS_REFRESH` while Settings is
/// open.
fn status_group(this: &SettingsView, cx: &App) -> SettingsGroup {
    let group = SettingsGroup::new().title(message!("settings.status.title"));
    let health = this
        .selected_connection(cx, |c| c.admin.health.clone())
        .flatten();
    let Some(health) = health else {
        return group.item(lazy(|_, cx| {
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(t!("settings.status.waiting"))
        }));
    };
    let value = |text: String| move |_: &mut Window, _: &mut App| div().text_sm().child(text);
    let this_version = condr_core::build_identity();
    let mismatch = health.version != this_version;
    let version = health.version.clone();
    let version = SettingRow::new(message!("settings.status.version"), move |_, cx| {
        div()
            .text_sm()
            .when(mismatch, |this| this.text_color(cx.theme().warning))
            .child(version.clone())
    });
    let version = if mismatch {
        version.description(message!(
            "settings.status.version_differs",
            version = this_version
        ))
    } else {
        version
    };
    let session = session_counts(&health);
    let errors = health.recent_errors;
    let mut group = group
        .item(version)
        .item(SettingRow::new(
            message!("settings.status.uptime"),
            value(uptime_text(health.uptime_secs).into_owned()),
        ))
        .item(SettingRow::new("Session", value(session)));
    let machine = this
        .selected_connection(cx, |c| MachineText::of(&c.details.machine, Instant::now()))
        .flatten();
    if let Some(machine) = machine {
        group = machine_rows(group, machine);
    }
    if !errors.is_empty() {
        group = group.item(
            SettingRow::new(message!("settings.status.recent_errors"), move |_, cx| {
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
                v_flex()
                    .debug_selector(|| "recent-errors".into())
                    .w_full()
                    .gap_1()
                    .text_sm()
                    .children(lines.into_iter().map(|(record, repeats)| {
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
                    }))
            })
            .vertical(),
        );
    }
    group
}

/// What the Device's machine is and how busy it is (ADR 0113). A GPU and a disk have a
/// line each in their one row.
fn machine_rows(group: SettingsGroup, machine: MachineText) -> SettingsGroup {
    let lines = |lines: Vec<SpaceText>| {
        move |_: &mut Window, cx: &mut App| {
            let warning = cx.theme().warning;
            v_flex()
                .items_end()
                .text_sm()
                .children(lines.into_iter().map(|line| {
                    div()
                        .when(line.nearly_full, |text| text.text_color(warning))
                        .child(line.text)
                }))
        }
    };
    let plain = |text: String| SpaceText {
        text,
        nearly_full: false,
    };
    let group = group
        .item(SettingRow::new(
            message!("connection.machine.system"),
            lines(vec![plain(machine.system)]),
        ))
        .item(SettingRow::new("CPU", lines(vec![plain(machine.cpu)])))
        .item(SettingRow::new(
            message!("connection.machine.memory"),
            lines(vec![machine.memory]),
        ));
    let group = if machine.gpus.is_empty() {
        group
    } else {
        let gpus = machine.gpus.into_iter().map(plain).collect();
        group.item(SettingRow::new("GPU", lines(gpus)))
    };
    if machine.disks.is_empty() {
        return group;
    }
    let disks = machine
        .disks
        .into_iter()
        .map(|disk| SpaceText {
            text: joined([&disk.mount, &disk.free_of]),
            nearly_full: disk.free.nearly_full,
        })
        .collect();
    group.item(SettingRow::new(
        message!("connection.machine.disk"),
        lines(disks),
    ))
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
