//! The card beside a remote Device's heading while the pointer rests on either: how this
//! Client reaches the Device, how busy its machine is and which Condr it runs (ADR 0113).

use super::*;
use crate::app::device_details::{DETAILS_REFRESH, LinkText, MachineText, Pace};
use gpui_kit::base::{Align, Placement, Positioner};
use gpui_kit::component::ThemeStyled as _;

/// How long the pointer rests on the heading before the card opens.
const OPEN_DELAY: Duration = Duration::from_millis(600);
/// How long the card stays once the pointer is on neither, as Kit's `HoverCard` does: time
/// to cross from the heading to the card.
const CLOSE_DELAY: Duration = Duration::from_millis(300);

#[derive(Clone)]
pub(super) struct DeviceCard {
    pub(super) key: ConnectionKey,
    pub(super) name: SharedString,
    pub(super) link: LinkText,
    pub(super) machine: Option<MachineText>,
    /// The Server's build identity.
    pub(super) build: Option<String>,
    /// Asks for the details again, answered by a later render's card.
    pub(super) refresh: Rc<dyn Fn(&mut App)>,
}

#[derive(Default)]
struct CardState {
    open: bool,
    on_heading: bool,
    on_card: bool,
    /// Where the heading was last drawn.
    heading: Rc<Cell<Bounds<Pixels>>>,
    /// Opens the card, then keeps it current; dropped with the heading, or as it closes.
    showing: Option<Task<()>>,
    /// Closes the card unless the pointer comes back first.
    closing: Option<Task<()>>,
}

impl CardState {
    /// The pointer came onto the heading or the card, or left it. Moving from one straight
    /// onto the other reports the two in either order.
    fn pointer_moved(&mut self, refresh: &Rc<dyn Fn(&mut App)>, cx: &mut Context<Self>) {
        if self.on_heading || self.on_card {
            self.closing = None;
            if self.showing.is_none() {
                self.show(refresh.clone(), cx);
            }
        } else if self.open {
            self.closing = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(CLOSE_DELAY).await;
                _ = this.update(cx, Self::close);
            }));
        } else {
            self.showing = None;
        }
    }

    fn show(&mut self, refresh: Rc<dyn Fn(&mut App)>, cx: &mut Context<Self>) {
        self.showing = Some(cx.spawn(async move |this, cx| {
            // Asked before the card opens, so it opens with an answer.
            cx.update(|cx| refresh(cx));
            cx.background_executor().timer(OPEN_DELAY).await;
            let opened = this.update(cx, |this, cx| {
                this.open = true;
                cx.notify();
            });
            if opened.is_err() {
                return;
            }
            loop {
                cx.background_executor().timer(DETAILS_REFRESH).await;
                cx.update(|cx| refresh(cx));
            }
        }));
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.showing = None;
        self.closing = None;
        if std::mem::take(&mut self.open) {
            cx.notify();
        }
    }
}

impl DeviceCard {
    /// Opens the card beside `heading` while the pointer rests anywhere on it, until it
    /// leaves both or presses the heading: a click, a drag and the menu are the heading's
    /// as before.
    pub(super) fn attach(
        self,
        heading: Stateful<Div>,
        window: &mut Window,
        cx: &mut App,
    ) -> Stateful<Div> {
        let state =
            window.use_keyed_state(("device-card", self.key), cx, |_, _| CardState::default());
        let (open, bounds) = {
            let state = state.read(cx);
            (state.open, state.heading.clone())
        };
        let beside = bounds.get();
        let refresh = self.refresh.clone();
        let hovered = state.clone();
        let card_hovered = (state.clone(), refresh.clone());
        heading
            .on_prepaint(move |drawn, _, _| bounds.set(drawn))
            .on_hover(move |inside, _, cx| {
                hovered.update(cx, |state, cx| {
                    state.on_heading = *inside;
                    state.pointer_moved(&refresh, cx);
                })
            })
            .capture_any_mouse_down(move |_, _, cx| state.update(cx, CardState::close))
            .when(open, |heading| {
                heading.child(
                    deferred(
                        Positioner::side(beside)
                            .placement(Placement::Right)
                            .align(Align::Start)
                            // Past the sidebar's edge.
                            .offset(super::workspace::SIDEBAR_CONTENT_GUTTER + px(8.))
                            .child(self.card(cx).on_hover(move |inside, _, cx| {
                                let (state, refresh) = &card_hovered;
                                state.update(cx, |state, cx| {
                                    state.on_card = *inside;
                                    state.pointer_moved(refresh, cx);
                                })
                            })),
                    )
                    .with_priority(1),
                )
            })
    }

    fn card(self, cx: &App) -> Stateful<Div> {
        let (muted, warning) = (cx.theme().muted_foreground, cx.theme().warning);
        // As in macOS's System Settings the label leads and its value is quieter, so a
        // value stands out only in the warning color.
        let label_color = cx.theme().popover_foreground.opacity(0.85);
        let row = |icon: Glyph, label: SharedString, value: String, warn: bool| {
            h_flex()
                .justify_between()
                .gap_4()
                .child(
                    h_flex()
                        .min_w_0()
                        .gap_2()
                        .child(Icon::new(icon).size_3p5().flex_none().text_color(muted))
                        .child(div().truncate().text_color(label_color).child(label)),
                )
                .child(
                    div()
                        .flex_none()
                        .text_color(muted)
                        .when(warn, |value| value.text_color(warning))
                        .child(value),
                )
        };
        let key = self.key;
        let link = h_flex()
            .justify_between()
            .gap_4()
            .text_color(muted)
            .child(div().min_w_0().truncate().child(self.link.method_and_way()))
            .child(
                div()
                    .flex_none()
                    .when_some(self.link.pace, |latency, pace| {
                        latency.text_color(match pace {
                            Pace::Good => cx.theme().success,
                            Pace::Fair => warning,
                            Pace::Poor => cx.theme().danger,
                        })
                    })
                    .child(self.link.latency),
            );
        let mut rows = Vec::new();
        let system = self.machine.map(|machine| {
            let one_disk = machine.disks.len() == 1;
            rows.extend([
                row(Glyph::Cpu, "CPU".into(), machine.cpu, false),
                row(
                    Glyph::MemoryStick,
                    t!("connection.machine.memory").into(),
                    machine.memory.text,
                    machine.memory.nearly_full,
                ),
            ]);
            rows.extend(
                machine
                    .busiest_gpu
                    .map(|gpu| row(Glyph::Gpu, "GPU".into(), gpu, false)),
            );
            rows.extend(machine.disks.into_iter().map(|disk| {
                // Which disk it is matters once there are two.
                let name = if one_disk {
                    t!("connection.machine.disk").into()
                } else {
                    disk.mount.into()
                };
                row(
                    Glyph::HardDrive,
                    name,
                    disk.free.text,
                    disk.free.nearly_full,
                )
            }));
            machine.system
        });
        v_flex()
            .id("device-card")
            // What it covers takes no hover, press or scroll through it.
            .occlude()
            .debug_selector(move || format!("device-card-{key}"))
            .popover_style(cx)
            // As wide for a short "SSH" as for a Peer-to-peer connection's path.
            .min_w(rems(13.))
            .max_w(rems(20.))
            .p_3()
            .gap_2p5()
            // One size for all but the name; the heading's own weight stops here.
            .text_xs()
            .font_normal()
            .child(
                v_flex()
                    .gap_0p5()
                    .child(div().truncate().text_sm().font_semibold().child(self.name))
                    .child(link),
            )
            .child(Separator::horizontal())
            .when(!rows.is_empty(), |card| {
                card.child(v_flex().pb_1().gap_1p5().children(rows))
            })
            .child(
                v_flex()
                    .gap_0p5()
                    .text_color(muted)
                    .children(system)
                    .children(self.build.map(|build| {
                        let other = build != condr_core::build_identity();
                        div()
                            .when(other, |build| build.text_color(warning))
                            .child(format!("Condr {build}"))
                    })),
            )
    }
}
