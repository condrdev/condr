//! The Pair device page: the card a new device pairs from, the devices already
//! paired, and how they connect (ADR 0038, ADR 0040).

use super::*;
use crate::app::settings::nav::SETTINGS_NAV_WIDTH;
use crate::widgets::format::relative_age;
use crate::widgets::icons::CondrIconName;
use condr_core::protocol::{RevokeDevice, SaveListen, SaveP2p};
use gpui_kit::component::separator::Separator;
use gpui_kit::component::switch::Switch;
use rust_i18n::t;
use std::borrow::Cow;

/// What the local-network switch listens on before an address is typed: every network,
/// since a phone on the Wi-Fi cannot dial a loopback port. Noise authenticates whoever
/// connects (ADR 0011).
const DEFAULT_LISTEN: &str = "0.0.0.0:2637";

/// Everything about other devices reaching this one, in the order a person needs it: the
/// card a new device pairs from, the devices already paired, then how they connect.
pub(in crate::app) fn pair_device_page(
    this: &SettingsView,
    settings: &Entity<SettingsView>,
    cx: &App,
) -> SettingsPage {
    SettingsPage::new(t!("settings.pair_device.title"))
        .group(pairing_group(this, settings, cx))
        .group(devices_group(this, settings, cx))
        .group(connections_group(this, settings, cx))
}

/// How other devices reach this one: over Peer-to-peer by its key, or over TCP at an
/// address. Saved here, applied by a restart (ADR 0038), so the
/// restart row shows only while a change waits for one.
pub(in crate::app) fn connections_group(
    this: &SettingsView,
    settings: &Entity<SettingsView>,
    cx: &App,
) -> SettingsGroup {
    let allowed = reach_allowed(this, cx);
    let (listening, p2p) = this
        .selected_connection(cx, |c| (c.admin.listen.is_some(), c.admin.p2p))
        .unwrap_or_default();
    let locked_switch = |id: &'static str, checked: bool| {
        move || {
            Switch::new(id)
                .checked(checked)
                .disabled(true)
                .tooltip(reachability_locked())
        }
    };
    // No reset to defaults here: it would cut every device off at once.
    let mut group = SettingsGroup::new()
        .title(message!("settings.connections.title"))
        .item(
            reachability_item(
                message!("settings.connections.p2p"),
                allowed,
                {
                    let settings = settings.clone();
                    move |_, cx| {
                        switch(
                            "p2p",
                            t!("settings.connections.p2p"),
                            server_p2p_enabled(&settings, cx),
                            move |enabled, cx| set_server_p2p_enabled(&settings, enabled, cx),
                        )
                    }
                },
                locked_switch("p2p", p2p),
            )
            .description(message!("settings.connections.p2p_description")),
        )
        .item(
            reachability_item(
                message!("settings.connections.direct"),
                allowed,
                {
                    let settings = settings.clone();
                    move |_, cx| {
                        switch(
                            "tcp-listener",
                            t!("settings.connections.direct"),
                            server_listen_enabled(&settings, cx),
                            move |enabled, cx| set_server_listen_enabled(&settings, enabled, cx),
                        )
                    }
                },
                locked_switch("tcp-listener", listening),
            )
            .description(message!("settings.connections.direct_description")),
        );
    if listening {
        group = group.item(
            SettingRow::text_field(
                message!("settings.connections.listen"),
                settings,
                TextFieldId::Listen,
                None,
                !allowed,
            )
            .description(message!("settings.connections.listen_description")),
        );
    }
    if restart_pending(this, cx) {
        group = group.item(restart_row(this, settings, cx));
    }
    group
}

/// Where pairing stands on the selected Device; each state is one card (ADR 0040).
#[derive(Clone)]
enum Pairing {
    /// The Device has not reported how it is reached yet.
    Unknown,
    /// Nothing listens and nothing is saved: no device could reach this one.
    Closed {
        allowed: bool,
    },
    /// A way in is saved and waits for a restart.
    RestartPending {
        allowed: bool,
    },
    Restarting,
    /// A device could reach this one; no code is showing.
    Ready,
    Showing(ServerInvite),
    Expired,
    /// A device paired with the code that showed, by the name it gave.
    Paired(String),
}

/// Whether a new device could reach the selected Device now: it has said how it is reached
/// and its running Server binds Peer-to-peer or Direct, with no restart under way.
pub(in crate::app) fn can_pair(this: &SettingsView, cx: &App) -> bool {
    !matches!(
        pairing_state(this, cx),
        Pairing::Unknown
            | Pairing::Closed { .. }
            | Pairing::RestartPending { .. }
            | Pairing::Restarting
    )
}

fn pairing_state(this: &SettingsView, cx: &App) -> Pairing {
    let allowed = reach_allowed(this, cx);
    this.selected_connection(cx, |c| {
        if c.reconnect_deadline.is_some() {
            return Pairing::Restarting;
        }
        if let Some(name) = &c.admin.just_paired {
            return Pairing::Paired(name.clone());
        }
        if c.admin.health.is_none() {
            return Pairing::Unknown;
        }
        // What the process bound, not what is saved for the next start.
        if c.admin.running_listen.is_none() && !c.admin.running_p2p {
            return if c.admin.listen.is_some() || c.admin.p2p {
                Pairing::RestartPending { allowed }
            } else {
                Pairing::Closed { allowed }
            };
        }
        match &c.admin.invite {
            Some(invite) if invite.remaining_secs() == 0 => Pairing::Expired,
            Some(invite) => Pairing::Showing(invite.clone()),
            None => Pairing::Ready,
        }
    })
    .unwrap_or(Pairing::Ready)
}

/// The white tile a phone across a desk reads the code from, and the tile that stands in
/// for it before there is one. In rems, since the column beside it, title to actions, is
/// text that must fit its height.
const PAIRING_CODE_SIDE: Rems = rems(14.);

/// The QR code once a code shows: beside the steps another computer follows, which
/// come first, it only has to be read across a desk.
const PAIRING_QR_SIDE: Rems = rems(11.);

/// The Settings column under which the showing card puts the phone's half under the
/// computer's: below it the code's cells, the QR code and the gaps between no longer fit
/// side by side.
const PAIRING_SIDE_BY_SIDE: Rems = rems(47.);

/// The widest the QR code's column grows: enough for its title and for any IPv4 host and
/// port in the caption; a longer host is cut short there, and shows whole in its field.
pub(in crate::app) const PAIRING_PHONE_MAX: Rems = rems(16.);

/// The slot a code fills, so the card keeps its shape when the code appears.
fn tile(icon: Icon, color: Hsla, side: Pixels, cx: &App) -> AnyElement {
    div()
        .flex_none()
        .size(side)
        .rounded(px(8.))
        .border_1()
        .border_dashed()
        .border_color(cx.theme().border)
        .flex()
        .items_center()
        .justify_center()
        .child(icon.size(px(28.)).text_color(color))
        .into_any_element()
}

/// The card a new device pairs from: one code to scan and its link to copy, or the one
/// step that comes before them.
pub(in crate::app) fn pairing_group(
    this: &SettingsView,
    settings: &Entity<SettingsView>,
    cx: &App,
) -> SettingsGroup {
    let state = pairing_state(this, cx);
    let requesting = this
        .selected_connection(cx, |c| c.admin.invite_requested)
        .unwrap_or(false);
    let settings = settings.clone();
    SettingsGroup::new()
        .title(message!("settings.pair.title"))
        .item(lazy(move |window, cx| {
            pairing_card(&state, requesting, &settings, window, cx)
        }))
}

fn pairing_card(
    state: &Pairing,
    requesting: bool,
    settings: &Entity<SettingsView>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let side = PAIRING_CODE_SIDE.to_pixels(window.rem_size());
    let tile = |icon: Icon, color: Hsla, cx: &App| tile(icon, color, side, cx);
    let show_code = |label: Cow<'static, str>, primary: bool| {
        let settings = settings.clone();
        Button::new("pairing-show-code")
            .debug_selector(|| "pairing-show-code".into())
            .label(label)
            .loading(requesting)
            .map(|button| {
                if primary {
                    button.primary()
                } else {
                    button.outline()
                }
            })
            .on_click(move |_, _, cx| request_invite(&settings, cx))
            .into_any_element()
    };
    let (code, title, body, actions): (
        AnyElement,
        SharedString,
        Option<Cow<'static, str>>,
        Vec<AnyElement>,
    ) = match state {
        Pairing::Showing(invite) => {
            return showing_card(invite, requesting, settings, window, cx);
        }
        Pairing::Closed { allowed } => (
            tile(Icon::new(CondrIconName::QrCode), muted, cx),
            t!("settings.pair.add").into(),
            Some(if *allowed {
                t!("settings.pair.closed")
            } else {
                t!("settings.pair.closed_elsewhere")
            }),
            allowed
                .then(|| {
                    let settings = settings.clone();
                    Button::new("pairing-allow")
                        .debug_selector(|| "pairing-allow".into())
                        .label(t!("settings.pair.allow"))
                        .primary()
                        .on_click(move |_, _, cx| set_server_p2p_enabled(&settings, true, cx))
                        .into_any_element()
                })
                .into_iter()
                .collect(),
        ),
        Pairing::RestartPending { allowed } => (
            tile(Icon::new(Glyph::RefreshCw), muted, cx),
            t!("settings.pair.restart_title").into(),
            Some(t!("settings.pair.restart_body")),
            allowed
                .then(|| {
                    let settings = settings.clone();
                    Button::new("pairing-restart")
                        .debug_selector(|| "pairing-restart".into())
                        .label(t!("settings.restart.button"))
                        .primary()
                        .on_click(move |_, window, cx| confirm_restart(&settings, window, cx))
                        .into_any_element()
                })
                .into_iter()
                .collect(),
        ),
        Pairing::Unknown => (
            tile(Icon::new(CondrIconName::QrCode), muted, cx),
            t!("settings.pair.add").into(),
            None,
            Vec::new(),
        ),
        Pairing::Restarting => (
            tile(Icon::new(Glyph::RefreshCw), muted, cx),
            t!("settings.pair.restarting").into(),
            None,
            Vec::new(),
        ),
        Pairing::Ready => (
            tile(Icon::new(CondrIconName::QrCode), muted, cx),
            t!("settings.pair.add").into(),
            Some(t!("settings.pair.ready")),
            vec![show_code(t!("settings.pair.show_code"), true)],
        ),
        Pairing::Expired => (
            tile(Icon::new(CondrIconName::QrCode), muted, cx),
            t!("settings.pair.expired").into(),
            Some(t!("settings.pair.expired_body")),
            vec![show_code(t!("settings.pair.show_new_code"), true)],
        ),
        Pairing::Paired(name) => (
            tile(Icon::new(Glyph::CircleCheck), cx.theme().success, cx),
            t!("settings.pair.paired", name = name).into(),
            Some(t!("settings.pair.paired_body")),
            vec![show_code(t!("settings.pair.pair_another"), false)],
        ),
    };
    h_flex()
        .debug_selector(|| "pairing-card".into())
        .w_full()
        .gap_6()
        .items_start()
        .child(code)
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                // As tall as the tile: the title sits on its top edge and the actions on
                // its bottom one, whatever the state.
                .min_h(side)
                .gap_1()
                .child(div().font_medium().child(title))
                .children(body.map(|body| div().text_sm().text_color(muted).child(body)))
                .when(!actions.is_empty(), |column| {
                    column.child(
                        h_flex()
                            .gap_2()
                            .mt_auto()
                            .pt_3()
                            .items_center()
                            .children(actions),
                    )
                }),
        )
        .into_any_element()
}

/// The card while a code shows (ADR 0098): first the steps another computer follows,
/// ending in the code, since it is mostly a computer that pairs; beside them the QR code
/// a phone scans; under both what applies to both.
fn showing_card(
    invite: &ServerInvite,
    requesting: bool,
    settings: &Entity<SettingsView>,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let muted = cx.theme().muted_foreground;
    let (tcp, copied) = {
        let this = settings.read(cx);
        (this.invite_tcp, this.invite_copied)
    };
    let direct = invite.shows_tcp(tcp);
    let link = invite.link(tcp);

    let place = t!("devices.add.title");
    let open = emphasized(t!("settings.pair.step_open", place = place), &place);
    // The choice the other computer makes in Connect Remote Device, made here as well
    // when both are on, since the QR code and the link follow it.
    let route = if direct {
        t!("settings.connections.direct")
    } else {
        t!("settings.connections.p2p")
    };
    let choose = if invite.p2p.is_some() && invite.tcp.is_some() {
        h_flex()
            .gap_2()
            .child(t!("settings.pair.step_method").to_string())
            .child(pairing_route(settings, tcp, cx))
            .into_any_element()
    } else {
        emphasized(t!("settings.pair.step_method_route", route = route), &route)
    };
    let host = invite
        .tcp
        .is_some()
        .then(|| invite_host_field(settings, invite.port(), direct, window, cx))
        .flatten();
    let enter = match invite.code_for(tcp) {
        Some(code) => v_flex()
            .gap_2p5()
            .child(step_line(
                if direct {
                    t!("settings.pair.step_code_address")
                } else {
                    t!("settings.pair.step_code")
                }
                .to_string()
                .into_any_element(),
            ))
            .child(code_row(
                settings,
                code,
                copied == Some(InviteCopy::Code),
                cx,
            ))
            .children(host),
        // No code this route can use, so the link stands in for it.
        None => {
            let paste = t!("devices.add.paste_link");
            v_flex()
                .gap_2p5()
                .child(step_line(emphasized(
                    t!("settings.pair.step_paste", paste = paste),
                    &paste,
                )))
                .children(host)
        }
    };
    let computer = v_flex()
        .flex_1()
        .min_w_0()
        .gap_3()
        .child(div().font_medium().child(t!("settings.pair.other_device")))
        .child(
            v_flex()
                .gap_2()
                .text_sm()
                .child(step(1, step_line(open), cx))
                .child(step(2, step_line(choose), cx))
                .child(step(3, enter.into_any_element(), cx)),
        );

    let rem = window.rem_size();
    let qr_side = PAIRING_QR_SIDE.to_pixels(rem);
    let direct_caption = |link: &str| {
        t!(
            "settings.pair.link_direct",
            address = link.rsplit_once('@').map_or("", |(_, address)| address)
        )
    };
    let caption = match &link {
        Some(link) if direct => direct_caption(link),
        Some(_) => t!("settings.pair.link_p2p"),
        None => t!("settings.pair.choose_address"),
    };
    // Every caption this invite can show, unseen and flat beneath the shown one, so the
    // column keeps the widest one's width, up to its own, as the route or host changes.
    let captions = invite
        .p2p
        .iter()
        .map(|_| t!("settings.pair.link_p2p"))
        .chain(
            invite
                .tcp
                .iter()
                .map(|_| t!("settings.pair.choose_address")),
        )
        .chain(
            invite
                .hosts
                .iter()
                .filter_map(|host| invite.tcp_link_at(host))
                .map(|link| direct_caption(&link)),
        )
        .map(|caption| div().child(caption));
    let phone = v_flex()
        .debug_selector(|| "pairing-phone".into())
        .flex_none()
        .max_w(PAIRING_PHONE_MAX)
        .gap_3()
        .child(div().font_medium().child(t!("settings.pair.scan")))
        .child(match &link {
            Some(link) => qr::qr_code("pairing-code", link, qr_side),
            None => tile(Icon::new(CondrIconName::QrCode), muted, qr_side, cx),
        })
        .child(
            v_flex()
                .text_xs()
                .text_color(muted)
                .child(div().truncate().child(caption))
                .child(
                    v_flex()
                        .h_0()
                        .overflow_hidden()
                        .invisible()
                        .children(captions),
                ),
        );

    let column = window.viewport_size().width - SETTINGS_NAV_WIDTH.to_pixels(rem);
    let or = t!("settings.pair.or");
    let halves = if column < PAIRING_SIDE_BY_SIDE.to_pixels(rem) {
        v_flex()
            .gap_5()
            .child(computer)
            .child(Separator::horizontal().label(or))
            .child(phone)
            .into_any_element()
    } else {
        h_flex()
            .items_stretch()
            .gap_6()
            .child(computer)
            // Stretched to the row: Kit's full height has no height to be full of here.
            .child(Separator::vertical().h_auto().label(or))
            .child(phone)
            .into_any_element()
    };

    let new_code = {
        let settings = settings.clone();
        Button::new("pairing-new-code")
            .label(t!("settings.pair.new_code"))
            .icon(Glyph::RefreshCw)
            .ghost()
            .loading(requesting)
            .on_click(move |_, _, cx| request_invite(&settings, cx))
    };
    let copy = link.map(|link| {
        let settings = settings.clone();
        let copied = copied == Some(InviteCopy::Link);
        Button::new("pairing-copy")
            .debug_selector(|| "pairing-copy".into())
            .label(if copied {
                t!("settings.pair.copied")
            } else {
                t!("settings.pair.copy_link")
            })
            .icon(if copied { Glyph::Check } else { Glyph::Link })
            .ghost()
            .on_click(move |_, _, cx| copy_invite(&settings, InviteCopy::Link, link.clone(), cx))
    });
    let remaining = invite.remaining_secs();
    v_flex()
        .debug_selector(|| "pairing-card".into())
        .w_full()
        .gap_4()
        .child(halves)
        .child(Separator::horizontal())
        .child(
            h_flex()
                .gap_2()
                .items_center()
                .child(new_code)
                .children(copy)
                .child(div().ml_auto().text_xs().text_color(muted).child(t!(
                    "settings.pair.expires_in",
                    time = format!("{}:{:02}", remaining / 60, remaining % 60)
                ))),
        )
        .into_any_element()
}

/// How tall a step's first line is, words or a route choice.
const STEP_LINE: Rems = rems(1.75);

/// A step's number, centred on its first line.
const STEP_NUMBER: Rems = rems(1.375);

/// One numbered step: its number beside the first line of what it says.
fn step(number: u8, content: AnyElement, cx: &App) -> impl IntoElement {
    h_flex()
        .items_start()
        .gap_2p5()
        .child(
            div()
                .flex_none()
                .mt(rems((STEP_LINE.0 - STEP_NUMBER.0) / 2.))
                .size(STEP_NUMBER)
                .rounded_full()
                .bg(cx.theme().muted)
                .flex()
                .items_center()
                .justify_center()
                .text_xs()
                .font_semibold()
                .text_color(cx.theme().muted_foreground)
                .child(number.to_string()),
        )
        .child(div().flex_1().min_w_0().child(content))
}

/// A step's first line, as tall whether it holds words or a choice.
fn step_line(content: AnyElement) -> AnyElement {
    h_flex()
        .min_h(STEP_LINE)
        .items_center()
        .child(div().min_w_0().child(content))
        .into_any_element()
}

/// `text` with what to click, `strong`, in semibold where it appears.
fn emphasized(text: Cow<'static, str>, strong: &str) -> AnyElement {
    let text = text.into_owned();
    let highlight = text.find(strong).map(|start| {
        (
            start..start + strong.len(),
            HighlightStyle {
                font_weight: Some(FontWeight::SEMIBOLD),
                ..HighlightStyle::default()
            },
        )
    });
    StyledText::new(text)
        .with_highlights(highlight)
        .into_any_element()
}

/// Which way the other device connects when both are on, and so which link the QR code
/// holds: Peer-to-peer, the default, which needs no address, or Direct at one it dials.
fn pairing_route(settings: &Entity<SettingsView>, tcp: bool, cx: &App) -> AnyElement {
    let side = |id: &'static str, label: Cow<'static, str>, side_tcp: bool| {
        let settings = settings.clone();
        Button::new(id)
            .debug_selector(move || id.into())
            .label(label)
            .small()
            .map(|button| {
                if side_tcp == tcp {
                    button.primary()
                } else {
                    button.ghost()
                }
            })
            .on_click(move |_, _, cx| {
                settings.update(cx, |this, cx| {
                    this.invite_tcp = side_tcp;
                    cx.notify();
                });
            })
    };
    h_flex()
        .debug_selector(|| "pairing-route".into())
        .flex_none()
        .p_0p5()
        .gap_0p5()
        .rounded(cx.theme().radius)
        .bg(cx.theme().muted)
        .child(side(
            "pairing-route-p2p",
            t!("settings.connections.p2p"),
            false,
        ))
        .child(side(
            "pairing-route-tcp",
            t!("settings.connections.direct"),
            true,
        ))
        .into_any_element()
}

/// The pairing code another Device types (ADR 0098), in cells like the ones it types it
/// into and in the terminal font, so 2 and Z or 8 and B read apart, and a button that
/// copies it.
fn code_row(settings: &Entity<SettingsView>, code: &str, copied: bool, cx: &App) -> AnyElement {
    let copy = {
        let (settings, code) = (settings.clone(), code.to_owned());
        Button::new("pairing-copy-code")
            .debug_selector(|| "pairing-copy-code".into())
            .icon(if copied { Glyph::Check } else { Glyph::Copy })
            .ghost()
            .tooltip(if copied {
                t!("settings.pair.copied")
            } else {
                t!("settings.pair.copy_code")
            })
            .on_click(move |_, _, cx| copy_invite(&settings, InviteCopy::Code, code.clone(), cx))
    };
    let cell = |c: char| {
        div()
            .w(rems(2.))
            .h(rems(2.5))
            .flex()
            .items_center()
            .justify_center()
            .border_1()
            .border_color(cx.theme().input)
            .rounded(cx.theme().radius)
            .text_lg()
            .font_medium()
            .child(c.to_string())
    };
    let (first, second) = code.split_once('-').unwrap_or((code, ""));
    h_flex()
        .debug_selector(|| "pairing-code-text".into())
        .gap_2()
        .items_center()
        .child(
            h_flex()
                .gap_1()
                .items_center()
                .font_family(cx.theme().mono_font_family.clone())
                .children(first.chars().map(cell))
                .when(!second.is_empty(), |cells| {
                    cells
                        .child(
                            div()
                                .px_0p5()
                                .text_color(cx.theme().muted_foreground)
                                .child("-"),
                        )
                        .children(second.chars().map(cell))
                }),
        )
        .child(copy)
        .into_any_element()
}

/// Asks the selected Device for a new invite; the card shows it when the reply lands.
fn request_invite(settings: &Entity<SettingsView>, cx: &mut App) {
    settings.update(cx, |this, cx| {
        let key = this.selected_device;
        this.invite_copied = None;
        let _ = this.owner.update(cx, |owner, cx| {
            if owner.server_admin(key, AdminRequest::CreateInvite(())) {
                cx.notify();
            }
        });
    });
}

/// Puts the shown code or link on the clipboard and says so on its button for a moment.
fn copy_invite(settings: &Entity<SettingsView>, what: InviteCopy, text: String, cx: &mut App) {
    cx.write_to_clipboard(ClipboardItem::new_string(text));
    settings.update(cx, |this, cx| {
        this.invite_copied = Some(what);
        cx.notify();
        this._invite_copied_reset = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(INVITE_COPIED_FOR).await;
            let _ = this.update(cx, |this, cx| {
                this.invite_copied = None;
                cx.notify();
            });
        }));
    });
}

/// How long a Copy button says "Copied".
const INVITE_COPIED_FOR: Duration = Duration::from_secs(2);

/// Direct's host and port, which the other device enters beside the code: a field for
/// the host that takes any name or address, with the ones the Server offered, most likely
/// first, to pick from (ADR 0040), and the port the Server listens on. The invite keeps
/// the host; the field shows it, whichever way it changed. While Peer-to-peer shows, the
/// row keeps its place unseen, so the card keeps its height when the route changes.
fn invite_host_field(
    settings: &Entity<SettingsView>,
    port: Option<&str>,
    shown: bool,
    window: &mut Window,
    cx: &mut App,
) -> Option<AnyElement> {
    let (input, key, owner, (host, hosts)) = {
        let this = settings.read(cx);
        let invite = this.selected_connection(cx, |connection| {
            connection
                .admin
                .invite
                .as_ref()
                .map(|invite| (invite.host.clone(), invite.hosts.clone()))
        })??;
        (
            this.invite_host.clone(),
            this.selected_device,
            this.owner.clone(),
            invite,
        )
    };
    if input.read(cx).value() != host {
        input.update(cx, |input, cx| input.set_value(host.clone(), window, cx));
    }
    let picker = Button::new("server-invite-hosts")
        .when(shown, |picker| {
            picker.debug_selector(|| "server-invite-hosts".into())
        })
        .icon(IconName::ChevronDown)
        .ghost()
        .xsmall()
        .disabled(hosts.is_empty())
        .dropdown_menu(move |menu, _, _| {
            hosts.iter().fold(
                menu.check_side(gpui_kit::component::Side::Right),
                |menu, candidate| {
                    let owner = owner.clone();
                    let candidate = candidate.clone();
                    menu.item(
                        PopupMenuItem::new(candidate.clone())
                            .checked(candidate == host.trim())
                            .on_click(move |_, _, cx| {
                                let _ = owner.update(cx, |owner, cx| {
                                    if owner.set_invite_host(key, candidate.clone()) {
                                        cx.notify();
                                    }
                                });
                            }),
                    )
                },
            )
        });
    let muted = cx.theme().muted_foreground;
    Some(
        h_flex()
            .flex_wrap()
            .gap_x_4()
            .gap_y_2()
            .when(!shown, |row| row.invisible())
            .child(
                h_flex()
                    .gap_2()
                    .child(div().text_color(muted).child(t!("settings.pair.host")))
                    .child(
                        div()
                            // Recorded even when hidden, so only an offered field carries it.
                            .when(shown, |field| {
                                field.debug_selector(|| "server-invite-host".into())
                            })
                            .w(rems(14.))
                            .child(Input::new(&input).suffix(picker)),
                    ),
            )
            .children(port.map(|port| {
                h_flex()
                    .gap_2()
                    .child(div().text_color(muted).child(t!("settings.pair.port")))
                    .child(
                        div()
                            .font_family(cx.theme().mono_font_family.clone())
                            .child(port.to_owned()),
                    )
            }))
            .into_any_element(),
    )
}

/// One row per paired device, connected ones first: its name over whether it is
/// connected or when it was last seen, the start of its fingerprint (the one `condr
/// server clients` prints) to tell two of a name apart, and Revoke.
fn devices_group(this: &SettingsView, settings: &Entity<SettingsView>, cx: &App) -> SettingsGroup {
    // Over TCP or Peer-to-peer this window is one of the rows, and revoking it would cut
    // this very connection (ADR 0038).
    let this_device = (!reach_allowed(this, cx))
        .then(|| {
            let owner = this.owner.upgrade()?;
            let key = owner.read(cx).device_key.as_ref()?.public();
            Some(key.to_string())
        })
        .flatten();
    let (mut clients, connected) = this
        .selected_connection(cx, |c| {
            (c.admin.clients.clone(), c.admin.connected_devices.clone())
        })
        .unwrap_or_default();
    let mut group = SettingsGroup::new().title(message!("settings.devices.title"));
    if clients.is_empty() {
        return group.item(lazy(|_, cx| {
            div()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(t!("settings.devices.empty"))
        }));
    }
    // Connected devices first; the Server's order (pairing order) otherwise.
    clients.sort_by_key(|client| !connected.contains(&client.fingerprint));
    for client in clients {
        let is_connected = connected.contains(&client.fingerprint);
        let is_this_device = this_device.as_ref() == Some(&client.fingerprint);
        let settings = settings.clone();
        group = group.item(lazy(move |_, cx| {
            let muted = cx.theme().muted_foreground;
            let seen: AnyElement = if is_connected {
                h_flex()
                    .gap_1()
                    .items_center()
                    .child(
                        Icon::new(crate::widgets::icons::CondrIconName::CircleFilled)
                            .size_2()
                            .text_color(cx.theme().success),
                    )
                    .child(t!("settings.connected"))
                    .into_any_element()
            } else {
                div()
                    .child(relative_age(client.last_seen))
                    .into_any_element()
            };
            let short: String = client.fingerprint.chars().take(8).collect();
            h_flex()
                .w_full()
                .gap_4()
                .items_center()
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            div()
                                .text_sm()
                                .font_medium()
                                .truncate()
                                .child(client.name.clone()),
                        )
                        .child(
                            h_flex()
                                .gap_2()
                                .items_center()
                                .text_xs()
                                .text_color(muted)
                                .child(seen)
                                .child("·")
                                .child(div().font_family("monospace").child(short))
                                .when(is_this_device, |row| {
                                    row.child("·").child(t!("settings.devices.this_window"))
                                }),
                        ),
                )
                .child(revoke_button(&settings, &client, is_this_device))
        }));
    }
    group
}

fn revoke_button(
    settings: &Entity<SettingsView>,
    client: &ServerClientInfo,
    this_device: bool,
) -> Button {
    let settings = settings.clone();
    let key = client.fingerprint.clone();
    let name = client.name.clone();
    Button::new(format!("revoke-{key}"))
        .label(t!("settings.devices.revoke"))
        .ghost()
        .disabled(this_device)
        .when(this_device, |button| {
            button.tooltip(t!("settings.devices.revoke_this_window"))
        })
        .on_click(move |_, window, cx| {
            let (owner, selected) = {
                let this = settings.read(cx);
                (this.owner.clone(), this.selected_device)
            };
            let key = key.clone();
            confirm_danger(
                owner,
                DangerConfirm::new(
                    t!("settings.devices.revoke_title", name = name),
                    t!("settings.devices.revoke_description"),
                    t!("settings.devices.revoke_ok"),
                ),
                move |owner, _, _| {
                    owner.server_admin(
                        selected,
                        AdminRequest::RevokeDevice(RevokeDevice { key: key.clone() }),
                    );
                },
                window,
                cx,
            );
        })
}

/// The listen address a Server stores, or the default when it has none.
pub(in crate::app) fn connection_listen(
    owner: &WeakEntity<Condr>,
    key: ConnectionKey,
    cx: &App,
) -> SharedString {
    read_connection(owner, key, cx, |connection| connection.admin.listen.clone())
        .flatten()
        .unwrap_or_else(|| DEFAULT_LISTEN.to_owned())
        .into()
}

/// What the Listen address field shows: the draft, so typing is not rewritten under the
/// user while the Server has only the last complete address.
pub(in crate::app) fn server_listen(settings: &Entity<SettingsView>, cx: &App) -> SharedString {
    settings.read(cx).listen.draft.clone()
}

fn server_listen_enabled(settings: &Entity<SettingsView>, cx: &App) -> bool {
    selected_connection(settings, cx, |c| c.admin.listen.is_some()).unwrap_or(false)
}

fn set_server_listen_enabled(settings: &Entity<SettingsView>, enabled: bool, cx: &mut App) {
    let address = enabled
        .then(|| {
            server_listen(settings, cx)
                .parse::<std::net::SocketAddr>()
                .ok()
        })
        .flatten();
    if enabled && address.is_none() {
        return;
    }
    set_server_listen_value(settings, address.map(|address| address.to_string()), cx);
}

/// What leaving the Listen address field does; tests call it without the widget. See
/// `SettingsView::commit_listen`.
#[cfg(all(test, feature = "test-support"))]
pub(in crate::app) fn set_server_listen(
    settings: &Entity<SettingsView>,
    address: SharedString,
    cx: &mut App,
) {
    settings.update(cx, |this, cx| {
        this.listen.draft = address;
        this.commit(TextFieldId::Listen, cx);
    });
}

fn set_server_listen_value(settings: &Entity<SettingsView>, address: Option<String>, cx: &mut App) {
    settings.update(cx, |this, cx| this.send_listen(address, cx));
}

fn server_p2p_enabled(settings: &Entity<SettingsView>, cx: &App) -> bool {
    selected_connection(settings, cx, |c| c.admin.p2p).unwrap_or(false)
}

/// Saves `[server.p2p] enabled` on the selected Server; the restart row applies it.
fn set_server_p2p_enabled(settings: &Entity<SettingsView>, enabled: bool, cx: &mut App) {
    settings.update(cx, |this, cx| {
        if !reach_allowed(this, cx) {
            return;
        }
        let key = this.selected_device;
        let _ = this.owner.update(cx, |owner, _| {
            owner.server_admin(key, AdminRequest::SaveP2p(SaveP2p { enabled }))
        });
    });
}

impl SettingsView {
    /// Saves the Listen address draft if it is a complete `host:port`; anything else is
    /// refused and stays in the field. With the listener off nothing goes out: the
    /// address is used when it is switched on. See `SettingsView::commit`.
    pub(in crate::app::settings) fn commit_listen(
        &mut self,
        cx: &mut Context<Self>,
    ) -> CommitOutcome {
        let Ok(address) = self.listen.draft.trim().parse::<std::net::SocketAddr>() else {
            self.listen_refused = true;
            return CommitOutcome::Invalid;
        };
        self.listen_refused = false;
        let Some(listening) = self.selected_connection(cx, |c| c.admin.listen.is_some()) else {
            return CommitOutcome::Unavailable;
        };
        if listening {
            CommitOutcome::from_queued(self.send_listen(Some(address.to_string()), cx))
        } else {
            CommitOutcome::Staged
        }
    }

    fn send_listen(&mut self, address: Option<String>, cx: &mut Context<Self>) -> bool {
        if !reach_allowed(self, cx) {
            return false;
        }
        let key = self.selected_device;
        let request = AdminRequest::SaveListen(SaveListen { address });
        self.owner
            .update(cx, |owner, _| owner.server_admin(key, request))
            .unwrap_or(false)
    }
}
