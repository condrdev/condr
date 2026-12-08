//! Connect Remote Device: a chooser of SSH and a pairing link (ADR 0095), which turns into
//! the SSH palette or the link's form in place. Every way to add a Device opens it.

mod ssh;

use super::super::chooser::{Chooser, ChooserRow, chooser_footer, render_chooser};
use super::super::dialogs::field_error;
use super::super::*;
use rust_i18n::t;
use ssh::SshPalette;

/// The ways a remote Device is added.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::app) enum AddDeviceWay {
    Ssh,
    PairingLink,
}

impl AddDeviceWay {
    const ALL: [Self; 2] = [Self::Ssh, Self::PairingLink];

    fn row(self) -> ChooserRow {
        let (id, icon, title, description) = match self {
            Self::Ssh => (
                "add-device-ssh",
                Icon::new(IconName::SquareTerminal),
                "SSH".into(),
                t!("devices.add.ssh_title"),
            ),
            Self::PairingLink => (
                "add-device-pairing-link",
                Icon::new(gpui_kit::assets::IconName::Link),
                t!("devices.add.pairing_link"),
                t!("devices.add.pairing_description"),
            ),
        };
        ChooserRow {
            id: id.into(),
            icon,
            title: title.into(),
            description: description.into(),
        }
    }
}

/// The open Connect Remote Device dialog. The next one replaces it.
pub(in crate::app) struct AddDeviceDialog {
    pub(in crate::app) chooser: Chooser<AddDeviceWay>,
    ssh: Entity<SshPalette>,
    link: Entity<InputState>,
    link_error: Option<String>,
}

impl Condr {
    /// Opens the chooser, or straight into one of its ways.
    pub(in crate::app) fn open_add_device(
        &mut self,
        way: Option<AddDeviceWay>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(error) = self.servers_error.clone() {
            self.report_error(error, cx);
            return;
        }
        let hosts = self
            .ssh_config_home
            .as_deref()
            .map(condr_server::ssh::configured_hosts)
            .unwrap_or_default();
        let owner = cx.weak_entity();
        let ssh = cx.new(|cx| SshPalette::new(owner, hosts, window, cx));
        let link = cx
            .new(|cx| InputState::new(window, cx).placeholder(t!("devices.add.link_placeholder")));
        cx.subscribe(&link, |this, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change)
                && let Some(dialog) = this.add_device.as_mut()
            {
                dialog.link_error = None;
                cx.notify();
            }
        })
        .detach();
        self.add_device = Some(AddDeviceDialog {
            chooser: Chooser::new(&AddDeviceWay::ALL, way, cx),
            ssh,
            link,
            link_error: None,
        });
        let owner = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            open_add_device_dialog(owner.clone(), window, cx);
            let _ = owner.update(cx, |this, cx| this.focus_add_device(window, cx));
        });
    }

    fn focus_add_device(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.add_device.as_ref() else {
            return;
        };
        match dialog.chooser.form {
            None => dialog.chooser.focus.focus(window, cx),
            Some(AddDeviceWay::Ssh) => {
                let command = dialog.ssh.read(cx).command.clone();
                command.update(cx, |command, cx| command.focus(window, cx));
            }
            Some(AddDeviceWay::PairingLink) => {
                dialog.link.update(cx, |input, cx| input.focus(window, cx))
            }
        }
    }

    /// Enter or Connect: the chooser opens its highlighted way, the link's form adds the
    /// Device. The SSH palette takes its own Enter. Returns whether the dialog closes.
    fn confirm_add_device(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(dialog) = self.add_device.as_mut() else {
            return true;
        };
        match dialog.chooser.form {
            None => {
                dialog.chooser.form = Some(dialog.chooser.highlighted());
                self.focus_add_device(window, cx);
                cx.notify();
                false
            }
            Some(AddDeviceWay::Ssh) => false,
            Some(AddDeviceWay::PairingLink) => {
                let link = dialog.link.read(cx).value().trim().to_owned();
                let lower = link.to_ascii_lowercase();
                let result = if link.is_empty() {
                    Err(t!("devices.add.paste_link").into_owned())
                } else if !["tcp://", "p2p://"]
                    .iter()
                    .any(|scheme| lower.starts_with(scheme))
                {
                    Err(t!("devices.add.wrong_link").into_owned())
                } else {
                    self.add_server_from_address(&link, cx)
                };
                match result {
                    Ok(()) => {
                        self.add_device = None;
                        true
                    }
                    Err(error) => {
                        if let Some(dialog) = self.add_device.as_mut() {
                            dialog.link_error = Some(error);
                        }
                        cx.notify();
                        false
                    }
                }
            }
        }
    }

    /// Esc: a way goes back to the chooser, which closes. Returns whether it closes.
    fn cancel_add_device(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(dialog) = self.add_device.as_mut() else {
            return true;
        };
        if !dialog.chooser.back() {
            self.focus_add_device(window, cx);
            cx.notify();
            return false;
        }
        self.add_device = None;
        true
    }
}

fn open_add_device_dialog(owner: WeakEntity<Condr>, window: &mut Window, cx: &mut App) {
    window.open_modal(cx, move |dialog, _, cx| {
        let Some(condr) = owner.upgrade() else {
            return dialog;
        };
        let Some(state) = condr.read(cx).add_device.as_ref() else {
            return dialog;
        };
        let title = match state.chooser.form {
            None => t!("devices.add.title"),
            Some(AddDeviceWay::Ssh) => t!("devices.add.ssh_title"),
            Some(AddDeviceWay::PairingLink) => t!("devices.add.pair_title"),
        };
        let (content, ok, cancel, close) =
            (owner.clone(), owner.clone(), owner.clone(), owner.clone());
        let dialog = match state.chooser.form {
            None => dialog.footer(chooser_footer(cx)),
            // The palette's rows are its actions; Esc goes back.
            Some(AddDeviceWay::Ssh) => dialog,
            Some(AddDeviceWay::PairingLink) => dialog.footer(link_footer()),
        };
        dialog
            .title(title)
            .content(move |body, _, cx| {
                body.children(
                    content
                        .upgrade()
                        .and_then(|condr| render_add_device(&content, &condr, cx)),
                )
            })
            .on_ok(move |_, window, cx| {
                ok.update(cx, |this, cx| this.confirm_add_device(window, cx))
                    .unwrap_or(true)
            })
            .on_cancel(move |_, window, cx| {
                cancel
                    .update(cx, |this, cx| this.cancel_add_device(window, cx))
                    .unwrap_or(true)
            })
            .on_close(move |_, _, cx| {
                let _ = close.update(cx, |this, _| this.add_device = None);
            })
    });
}

fn link_footer() -> DialogFooter {
    DialogFooter::new()
        .child(
            Button::new("dialog-cancel")
                .debug_selector(|| "dialog-cancel".into())
                .label(t!("dialogs.back"))
                .on_click(|_, window, cx| window.dispatch_action(Box::new(Cancel), cx)),
        )
        .child(
            Button::new("dialog-primary-action")
                .debug_selector(|| "dialog-primary-action".into())
                .primary()
                .label(t!("devices.add.connect"))
                .on_click(|_, window, cx| {
                    window.dispatch_action(Box::new(Confirm { secondary: false }), cx)
                }),
        )
}

fn render_add_device(
    owner: &WeakEntity<Condr>,
    condr: &Entity<Condr>,
    cx: &App,
) -> Option<AnyElement> {
    let state = condr.read(cx).add_device.as_ref()?;
    Some(match state.chooser.form {
        None => render_chooser(
            "add-device-chooser",
            owner,
            |this| Some(&mut this.add_device.as_mut()?.chooser),
            &state.chooser,
            AddDeviceWay::ALL.map(AddDeviceWay::row).into(),
            cx,
        ),
        Some(AddDeviceWay::Ssh) => state.ssh.clone().into_any_element(),
        Some(AddDeviceWay::PairingLink) => v_flex()
            .gap_1()
            .child(div().text_sm().child(t!("devices.add.pairing_link")))
            .child(
                div()
                    .debug_selector(|| "add-device-link".into())
                    .child(Input::new(&state.link).w_full()),
            )
            .children(field_error(state.link_error.clone(), cx))
            .into_any_element(),
    })
}
