//! What every Device page shares: reading the picked Device's connection, whether this
//! window may change how other devices reach it, the Device picker and the Restart row.

mod agents;
mod general;
mod network;
mod paired;
mod repositories;

use super::*;
use crate::app::dialogs::{DangerConfirm, confirm_danger};
use gpui_kit::component::setting::RenderOptions;
use rust_i18n::t;
use std::borrow::Cow;

pub(in crate::app) use agents::*;
pub(in crate::app) use general::*;
pub(in crate::app) use network::*;
pub(in crate::app) use paired::*;
pub(in crate::app) use repositories::*;

/// Why a TCP or Peer-to-peer window may not change how other devices reach a Device: the
/// change could cut the very connection that made it (ADR 0038).
pub(in crate::app) fn reachability_locked() -> SharedString {
    t!("settings.reachability_locked").into()
}

/// `field` while this window may change how other devices reach the Device; otherwise
/// `locked`, the same control greyed out with why on hover, since Kit's setting fields
/// take no tooltip.
fn reachability_item<F, E>(
    title: Cow<'static, str>,
    allowed: bool,
    field: F,
    locked: impl Fn(&RenderOptions) -> E + 'static,
) -> SettingItem
where
    F: gpui_kit::component::setting::AnySettingField + 'static,
    E: IntoElement + 'static,
{
    if allowed {
        SettingItem::new(title, field)
    } else {
        SettingItem::new(
            title,
            SettingField::render(move |options, _, _| locked(options)),
        )
        .disabled(true)
    }
}

/// What `read` makes of Device `key`'s connection, while the main window is there.
pub(in crate::app) fn read_connection<T>(
    owner: &WeakEntity<Condr>,
    key: ConnectionKey,
    cx: &App,
    read: impl FnOnce(&ServerConnection) -> T,
) -> Option<T> {
    owner.upgrade()?.read(cx).connection(key).map(read)
}

/// The shell a Server currently stores, as its Bootstrap or last event reported it.
pub(in crate::app) fn connection_shell(
    owner: &WeakEntity<Condr>,
    key: ConnectionKey,
    cx: &App,
) -> SharedString {
    read_connection(owner, key, cx, |connection| {
        connection.model.settings.shell.clone().into()
    })
    .unwrap_or_default()
}

/// What picking a Device in the picker does; tests call it without the widget.
#[cfg(all(test, feature = "test-support"))]
pub(in crate::app) fn select_settings_device(
    settings: &Entity<SettingsView>,
    key: ConnectionKey,
    cx: &mut App,
) {
    settings.update(cx, |this, cx| this.select_device(key, cx));
}

/// Whether this Client may change how other devices reach the selected Device: only a
/// local or SSH connection can, and the Server refuses the rest (ADR 0038).
fn reach_allowed(this: &SettingsView, cx: &App) -> bool {
    this.selected_connection(cx, |c| {
        c.status == ConnectionStatus::Connected
            && matches!(c.endpoint, Endpoint::Local(_) | Endpoint::Ssh(_))
    })
    .unwrap_or(false)
}

fn selected_connection<T>(
    settings: &Entity<SettingsView>,
    cx: &App,
    read: impl FnOnce(&ServerConnection) -> T,
) -> Option<T> {
    settings.read(cx).selected_connection(cx, read)
}

/// The strip under the title bar that says which Device the pages describe: the picker,
/// then how this window reaches it and whether it is connected, as a dot and a word like
/// the Device's mark in the sidebar. This machine needs no route; another Device names
/// its transport, since the address mostly repeats the name and the Edit dialog has it.
pub(in crate::app) fn device_header(
    this: &SettingsView,
    select: &Entity<DeviceSelect>,
    cx: &App,
) -> impl IntoElement {
    let (status, route) = this
        .selected_connection(cx, |c| {
            let route = match &c.endpoint {
                Endpoint::Local(_) => None,
                Endpoint::Ssh(_) => Some(t!("settings.header.over_ssh")),
                Endpoint::Tcp(_) => Some(t!("settings.header.over_tcp")),
                Endpoint::P2p(_) => Some(t!("settings.header.over_p2p")),
            };
            (c.status, route)
        })
        .unwrap_or((ConnectionStatus::Disconnected, None));
    let (color, state) = match status {
        ConnectionStatus::Connected => (cx.theme().success, t!("settings.connected")),
        ConnectionStatus::Connecting => (cx.theme().warning, t!("settings.header.connecting")),
        ConnectionStatus::Disconnected => (
            cx.theme().muted_foreground,
            t!("settings.header.disconnected"),
        ),
    };
    h_flex()
        .gap_3()
        .items_center()
        .px_3()
        .py_2()
        .border_b_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .debug_selector(|| "settings-server".into())
                .flex_none()
                .w(rems(14.))
                .child(Select::new(select).small()),
        )
        .child(
            h_flex()
                .debug_selector(|| "settings-server-status".into())
                .gap_1p5()
                .items_center()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(
                    Icon::new(super::icons::CondrIconName::CircleFilled)
                        .size_2()
                        .text_color(color),
                )
                .child(state)
                .children(route),
        )
}

/// The saved TCP listener, Peer-to-peer or proxy setting differs from what the Server
/// process started with: only a restart applies it, so the row says so and the button
/// steps forward.
fn restart_pending(this: &SettingsView, cx: &App) -> bool {
    this.selected_connection(cx, |c| {
        c.listen != c.running_listen
            || c.p2p != c.running_p2p
            || c.running_proxy
                .as_ref()
                .is_some_and(|running| *running != c.model.settings.proxy)
    })
    .unwrap_or(false)
}

/// Asks before restarting the selected Device's Condr, which stops every Pane on it.
fn confirm_restart(settings: &Entity<SettingsView>, window: &mut Window, cx: &mut App) {
    let (owner, key) = {
        let this = settings.read(cx);
        (this.owner.clone(), this.selected_device)
    };
    confirm_danger(
        owner,
        DangerConfirm::new(
            t!("settings.restart.confirm_title"),
            t!("settings.restart.confirm_description"),
            t!("settings.restart.ok"),
        ),
        move |owner, _, cx| owner.restart_server(key, cx),
        window,
        cx,
    );
}

fn restart_row(this: &SettingsView, settings: &Entity<SettingsView>, cx: &App) -> SettingItem {
    let restart = settings.clone();
    let pending = restart_pending(this, cx);
    SettingItem::new(
        t!("settings.restart.row"),
        SettingField::render(move |_, _, cx| {
            let settings = restart.clone();
            let allowed = reach_allowed(settings.read(cx), cx);
            let restarting = selected_connection(&settings, cx, |c| c.reconnect_deadline.is_some())
                .unwrap_or_default();
            h_flex()
                .gap_3()
                .items_center()
                .when(restarting, |row| {
                    row.child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(t!("settings.restart.waiting")),
                    )
                })
                .child(
                    Button::new("server-restart")
                        .debug_selector(|| "server-restart".into())
                        .label(if restarting {
                            t!("settings.restart.restarting")
                        } else if pending {
                            t!("settings.restart.to_apply")
                        } else {
                            t!("settings.restart.button")
                        })
                        .small()
                        .map(|button| {
                            if pending {
                                button.primary()
                            } else {
                                button.outline()
                            }
                        })
                        .disabled(!allowed || restarting)
                        .when(!allowed, |button| button.tooltip(reachability_locked()))
                        .on_click(move |_, window, cx| confirm_restart(&settings, window, cx)),
                )
        }),
    )
    .description(
        if pending {
            t!("settings.restart.pending_description")
        } else {
            t!("settings.restart.description")
        }
        .to_string(),
    )
    .keywords(["restart", "apply"])
}

impl Condr {
    /// Asks a Server to store one setting. The stored value comes back as a
    /// `ServerSettingsChanged` event; nothing is assumed locally. The Server persists
    /// every value it receives, so only a committed field calls this, never a keystroke.
    pub(in crate::app) fn set_server_setting(
        &mut self,
        key: ConnectionKey,
        setting: ServerSetting,
    ) -> bool {
        let Some(connection) = self.connection_mut(key) else {
            return false;
        };
        let Some(server_id) = connection.model.server_id else {
            return false;
        };
        connection.send(ClientMessage::SetServerSettings { server_id, setting })
    }

    /// Asks a Server for the state of every agent's hooks on its machine. The replies
    /// arrive as `AgentResult`s and land on the connection, one row per agent.
    pub(in crate::app) fn request_agent_hooks(&mut self, key: ConnectionKey) {
        if let Some(connection) = self.connection_mut(key) {
            for agent in AgentKind::ALL {
                connection.send_agent_hooks(agent, HooksAction::Status);
            }
        }
    }

    /// Installs or removes one agent's hooks on a Server's machine; the reply replaces
    /// that agent's row.
    pub(in crate::app) fn set_agent_hooks(
        &mut self,
        key: ConnectionKey,
        agent: AgentKind,
        action: HooksAction,
    ) {
        if let Some(connection) = self.connection_mut(key) {
            connection.send_agent_hooks(agent, action);
        }
    }
}

impl SettingsView {
    pub(in crate::app) fn selected_connection<T>(
        &self,
        cx: &App,
        read: impl FnOnce(&ServerConnection) -> T,
    ) -> Option<T> {
        read_connection(&self.owner, self.selected_device, cx, read)
    }
}
