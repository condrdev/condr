//! Connect Remote Device: a chooser of SSH, Direct and Peer-to-peer (ADR 0095, ADR 0098),
//! which turns into the SSH palette or a pairing form in place. Every way to add a Device
//! opens it.

mod ssh;

use super::super::dialogs::{host_text_is_plausible, port_text_is_plausible};
use super::super::*;
use crate::widgets::chooser::{Chooser, ChooserRow, chooser_footer, render_chooser};
use crate::widgets::dialogs::field_error;
use condr_client::pairing::ALPHABET;
use condr_client::{DIRECT_PORT, PairingCode, PairingError};
use condr_core::protocol::Refusal;
use condr_host::CodeRoute;
use gpui_kit::component::input::{OtpEvent, OtpInput, OtpState};
use rust_i18n::t;
use ssh::SshPalette;

/// The ways a remote Device is added.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(in crate::app) enum AddDeviceWay {
    Ssh,
    Direct,
    PeerToPeer,
}

impl AddDeviceWay {
    const ALL: [Self; 3] = [Self::Ssh, Self::Direct, Self::PeerToPeer];

    fn row(self) -> ChooserRow {
        let (id, icon, title, description) = match self {
            Self::Ssh => (
                "add-device-ssh",
                Icon::new(IconName::SquareTerminal),
                "SSH".into(),
                t!("devices.add.ssh_title"),
            ),
            Self::Direct => (
                "add-device-direct",
                Icon::new(IconName::Globe),
                t!("settings.connections.direct"),
                t!("devices.add.direct_description"),
            ),
            Self::PeerToPeer => (
                "add-device-p2p",
                Icon::new(IconName::Network),
                t!("settings.connections.p2p"),
                t!("devices.add.p2p_description"),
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
    pub(in crate::app) pair: PairForm,
}

/// Direct's and Peer-to-peer's form: a pairing code, or the link it stands for.
pub(in crate::app) struct PairForm {
    /// Showing the link's field instead of the code's.
    link_mode: bool,
    pub(in crate::app) code: Entity<OtpState>,
    /// Direct's: where the other Device listens.
    host: Entity<InputState>,
    port: Entity<InputState>,
    link: Entity<InputState>,
    pub(in crate::app) code_error: Option<String>,
    pub(in crate::app) address_error: Option<String>,
    link_error: Option<String>,
    /// A code is being redeemed; Connect waits on it.
    pending: bool,
    /// Counts Connects, so an answer to one that Esc dropped leaves a later one alone.
    attempt: u64,
}

/// A field of the pairing form, for the error under it.
#[derive(Clone, Copy)]
enum PairField {
    Code,
    Address,
    Link,
}

impl PairForm {
    fn error(&mut self, field: PairField) -> &mut Option<String> {
        match field {
            PairField::Code => &mut self.code_error,
            PairField::Address => &mut self.address_error,
            PairField::Link => &mut self.link_error,
        }
    }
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
            .map(condr_host::ssh::configured_hosts)
            .unwrap_or_default();
        let owner = cx.weak_entity();
        let ssh = cx.new(|cx| SshPalette::new(owner, hosts, window, cx));
        let pair = PairForm {
            link_mode: false,
            code: code_field(window, cx),
            host: pair_field(PairField::Address, window, cx, |input| {
                input
                    .placeholder(t!("devices.edit.host_placeholder"))
                    .validate(|text, _| host_text_is_plausible(text))
            }),
            port: pair_field(PairField::Address, window, cx, |input| {
                input
                    .default_value(DIRECT_PORT.to_string())
                    .placeholder(t!("devices.edit.port_placeholder"))
                    .validate(|text, _| port_text_is_plausible(text))
            }),
            link: pair_field(PairField::Link, window, cx, |input| {
                input.placeholder(t!("devices.add.link_placeholder"))
            }),
            code_error: None,
            address_error: None,
            link_error: None,
            pending: false,
            attempt: 0,
        };
        self.add_device = Some(AddDeviceDialog {
            chooser: Chooser::new(&AddDeviceWay::ALL, way, cx),
            ssh,
            pair,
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
            Some(AddDeviceWay::Direct | AddDeviceWay::PeerToPeer) => {
                let pair = &dialog.pair;
                if pair.link_mode {
                    pair.link.update(cx, |input, cx| input.focus(window, cx));
                } else {
                    pair.code.update(cx, |code, cx| code.focus(window, cx));
                }
            }
        }
    }

    /// Enter or Connect: the chooser opens its highlighted way, a pairing form adds the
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
            Some(_) if dialog.pair.link_mode => self.add_from_link(cx),
            Some(way) => {
                self.redeem_code(way == AddDeviceWay::Direct, window, cx);
                false
            }
        }
    }

    /// Adds the Device the pasted link names. Returns whether the dialog closes.
    fn add_from_link(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(dialog) = self.add_device.as_ref() else {
            return true;
        };
        let link = dialog.pair.link.read(cx).value().trim().to_owned();
        let lower = link.to_ascii_lowercase();
        let result = if link.is_empty() {
            Err(t!("devices.add.link_empty").into_owned())
        } else if !["tcp://", "p2p://"]
            .iter()
            .any(|scheme| lower.starts_with(scheme))
        {
            Err(t!("devices.add.wrong_link").into_owned())
        } else {
            self.add_server_from_address(&link, cx)
        };
        self.pair_settled(PairField::Link, result, cx)
    }

    /// Checks the code (and Direct's address), then asks the other Device for the link
    /// the code stands for, off the GUI's thread (ADR 0098).
    fn redeem_code(&mut self, direct: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pair) = self.add_device.as_mut().map(|dialog| &mut dialog.pair) else {
            return;
        };
        if pair.pending {
            return;
        }
        let code = pair.code.read(cx).value().trim().to_owned();
        let code = if code.is_empty() {
            Err(t!("devices.add.code_empty").into_owned())
        } else {
            PairingCode::parse(&code).map_err(|_| t!("devices.add.code_malformed").into_owned())
        };
        let route = if direct {
            let host = pair.host.read(cx).value().trim().to_owned();
            if host.is_empty() {
                Err(t!("devices.add.address_empty").into_owned())
            } else {
                // The brackets keep an IPv6 host's colons apart from the port.
                let address = format!("[{host}]:{}", pair.port.read(cx).value());
                condr_client::direct_address(&address)
                    .map(|_| CodeRoute::Direct(address))
                    .map_err(|error| t!("devices.invalid_address", error = error).into_owned())
            }
        } else {
            Ok(CodeRoute::PeerToPeer)
        };
        pair.code_error = code.as_ref().err().cloned();
        pair.address_error = route.as_ref().err().cloned();
        cx.notify();
        let (Ok(code), Ok(route)) = (code, route) else {
            return;
        };
        pair.pending = true;
        pair.attempt += 1;
        // Which dialog and which Connect asked, so an answer to one since closed or
        // dropped leaves the next alone.
        let asked = (pair.code.entity_id(), pair.attempt);
        let owner = cx.weak_entity();
        window
            .spawn(cx, async move |cx| {
                let result = cx
                    .background_spawn(async move { condr_host::redeem_code(&code, &route) })
                    .await;
                let _ = cx.update(|window, cx| {
                    owner.update(cx, |this, cx| {
                        let Some(pair) = this
                            .add_device
                            .as_mut()
                            .map(|dialog| &mut dialog.pair)
                            .filter(|pair| {
                                pair.pending && (pair.code.entity_id(), pair.attempt) == asked
                            })
                        else {
                            return;
                        };
                        pair.pending = false;
                        let result = match result {
                            Ok(link) => this
                                .add_server_from_address(&link, cx)
                                .map_err(|error| (PairField::Code, error)),
                            Err(error) => Err(pairing_failure(error, direct)),
                        };
                        let (field, result) = match result {
                            Ok(()) => (PairField::Code, Ok(())),
                            Err((field, error)) => (field, Err(error)),
                        };
                        if this.pair_settled(field, result, cx) {
                            // `close_dialog` skips the dialog's own `on_close`.
                            window.close_dialog(cx);
                        }
                    })
                });
            })
            .detach();
    }

    /// Typing in a field clears the error under it.
    fn clear_pair_error(&mut self, field: PairField, cx: &mut Context<Self>) {
        if let Some(dialog) = self.add_device.as_mut() {
            *dialog.pair.error(field) = None;
            cx.notify();
        }
    }

    /// A Device added ends the dialog; a refusal goes under its field. Returns whether
    /// the dialog closes.
    fn pair_settled(
        &mut self,
        field: PairField,
        result: Result<(), String>,
        cx: &mut Context<Self>,
    ) -> bool {
        match result {
            Ok(()) => {
                self.add_device = None;
                true
            }
            Err(error) => {
                if let Some(dialog) = self.add_device.as_mut() {
                    *dialog.pair.error(field) = Some(error);
                }
                cx.notify();
                false
            }
        }
    }

    /// Paste link or Enter code: the form's other field.
    pub(in crate::app) fn switch_pair_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialog) = self.add_device.as_mut() else {
            return;
        };
        dialog.pair.link_mode = !dialog.pair.link_mode;
        self.focus_add_device(window, cx);
        cx.notify();
    }

    /// Esc: a way goes back to the chooser, which closes. Returns whether it closes.
    fn cancel_add_device(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(dialog) = self.add_device.as_mut() else {
            return true;
        };
        if !dialog.chooser.back() {
            // A code still being redeemed is dropped with its form.
            dialog.pair.pending = false;
            dialog.pair.link_mode = false;
            self.focus_add_device(window, cx);
            cx.notify();
            return false;
        }
        self.add_device = None;
        true
    }
}

/// The pairing code's field.
fn code_field(window: &mut Window, cx: &mut Context<Condr>) -> Entity<OtpState> {
    let code = cx.new(|cx| OtpState::new(8, window, cx));
    // Kit leaves the field out of the Tab order; this sets it for every handle to it.
    let _ = code.focus_handle(cx).tab_stop(true);
    cx.subscribe(&code, |this, _, event: &OtpEvent, cx| {
        if matches!(event, OtpEvent::Change) {
            this.clear_pair_error(PairField::Code, cx);
        }
    })
    .detach();
    code
}

/// What a key makes of the typed code, or `None` for a key that is not the code's.
fn code_after_key(code: &OtpState, key: &Keystroke, cx: &App) -> Option<String> {
    let modifiers = key.modifiers;
    if modifiers.secondary(cx) && key.key == "v" {
        let text = cx.read_from_clipboard()?.text()?;
        return Some(PairingCode::parse(&text).ok()?.as_str().to_owned());
    }
    if modifiers.control || modifiers.alt || modifiers.platform {
        return None;
    }
    let typed: char = key.key_char.as_ref().unwrap_or(&key.key).parse().ok()?;
    let symbol = u8::try_from(typed.to_ascii_uppercase())
        .ok()
        .filter(u8::is_ascii_alphanumeric)?;
    let mut value = code.value().to_string();
    if ALPHABET.contains(&symbol) && value.len() < code.len() {
        value.push(char::from(symbol));
    }
    Some(value)
}

/// The pairing code's cells. Kit's take digits alone, so the code's letters, in either
/// case, and Paste are taken here, ahead of it.
fn code_cells(code: &Entity<OtpState>, cx: &App) -> AnyElement {
    let state = code.clone();
    h_flex()
        .font_family(cx.theme().mono_font_family.clone())
        .capture_key_down(move |event, window, cx| {
            let Some(value) = code_after_key(state.read(cx), &event.keystroke, cx) else {
                return;
            };
            cx.stop_propagation();
            state.update(cx, |state, cx| {
                state.set_value(value, window, cx);
                cx.emit(OtpEvent::Change);
            });
        })
        .child(OtpInput::new(code))
        .into_any_element()
}

/// One of the pairing form's fields; typing clears the error under it.
fn pair_field(
    field: PairField,
    window: &mut Window,
    cx: &mut Context<Condr>,
    build: impl FnOnce(InputState) -> InputState,
) -> Entity<InputState> {
    let input = cx.new(|cx| build(InputState::new(window, cx)));
    cx.subscribe(&input, move |this, _, event: &InputEvent, cx| {
        if matches!(event, InputEvent::Change) {
            this.clear_pair_error(field, cx);
        }
    })
    .detach();
    input
}

/// Where a failed redemption is shown, and in what words (ADR 0098).
fn pairing_failure(error: PairingError, direct: bool) -> (PairField, String) {
    let words = match &error {
        PairingError::Refused(Refusal::CodeUnknown) => t!("devices.add.code_unknown"),
        PairingError::Refused(Refusal::CodeWrong) => t!("devices.add.code_wrong"),
        PairingError::Refused(Refusal::CodeRetired) => t!("devices.add.code_retired"),
        PairingError::Refused(Refusal::CodeGone) => t!("devices.add.code_gone"),
        PairingError::Outdated => t!("devices.add.code_outdated"),
        // Direct could not reach the address; `redeem_code` already says how.
        PairingError::Io(_) if direct => return (PairField::Address, error.to_string()),
        // Condr Cloud, this machine's Server or the dial failed: relayed as it came.
        _ => return (PairField::Code, error.to_string()),
    };
    (PairField::Code, words.into_owned())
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
            Some(AddDeviceWay::Direct) => t!("devices.add.direct_title"),
            Some(AddDeviceWay::PeerToPeer) => t!("devices.add.p2p_title"),
        };
        let (content, ok, cancel, close) =
            (owner.clone(), owner.clone(), owner.clone(), owner.clone());
        let dialog = match state.chooser.form {
            None => dialog.footer(chooser_footer(cx)),
            // The palette's rows are its actions; Esc goes back.
            Some(AddDeviceWay::Ssh) => dialog,
            Some(_) => dialog.footer(pair_footer(owner.clone(), &state.pair)),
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

fn pair_footer(owner: WeakEntity<Condr>, pair: &PairForm) -> DialogFooter {
    DialogFooter::new()
        .child(
            Button::new("add-device-switch")
                .debug_selector(|| "add-device-switch".into())
                .ghost()
                .icon(if pair.link_mode {
                    Glyph::RectangleEllipsis
                } else {
                    Glyph::Link
                })
                .label(if pair.link_mode {
                    t!("devices.add.enter_code")
                } else {
                    t!("devices.add.paste_link")
                })
                .on_click(move |_, window, cx| {
                    let _ = owner.update(cx, |this, cx| this.switch_pair_mode(window, cx));
                }),
        )
        .child(div().flex_1())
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
                .loading(pair.pending)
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
        Some(way) => render_pair_form(way, &state.pair, cx),
    })
}

fn render_pair_form(way: AddDeviceWay, pair: &PairForm, cx: &App) -> AnyElement {
    let field = |label: std::borrow::Cow<'static, str>,
                 selector: &'static str,
                 input: AnyElement,
                 error: &Option<String>| {
        v_flex()
            .gap_1()
            .child(div().text_sm().child(label))
            .child(div().debug_selector(move || selector.into()).child(input))
            .children(field_error(error.clone(), cx))
    };
    let text = |input: &Entity<InputState>| Input::new(input).w_full().into_any_element();
    let form = v_flex().gap_3();
    if pair.link_mode {
        return form
            .child(field(
                t!("devices.add.pairing_link"),
                "add-device-link",
                text(&pair.link),
                &pair.link_error,
            ))
            .into_any_element();
    }
    form.child(field(
        t!("devices.add.code"),
        "add-device-code",
        code_cells(&pair.code, cx),
        &pair.code_error,
    ))
    .when(way == AddDeviceWay::Direct, |form| {
        // Laid out as Edit Remote Device's.
        let host = field(
            t!("devices.edit.host"),
            "add-device-host",
            text(&pair.host),
            &None,
        );
        let port = field(
            t!("devices.edit.port"),
            "add-device-port",
            text(&pair.port),
            &None,
        );
        form.child(
            v_flex()
                .gap_1()
                .child(
                    h_flex()
                        .gap_2()
                        .items_end()
                        .child(host.flex_1())
                        .child(port.w_24().flex_none()),
                )
                .children(field_error(pair.address_error.clone(), cx)),
        )
    })
    .into_any_element()
}
