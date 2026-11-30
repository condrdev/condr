//! The Ports page (ADR 0061): forwards of remote Devices' ports to this machine. The GUI
//! process holds every listener; each Device's forwards ride one Stream connection, kept
//! by a [`StreamLink`] that follows the Device's terminal connection. The page is a page
//! of the window's content area, not a Session Tab: forwards live here and belong to no
//! Workspace.

use super::icons::CondrIconName;
use super::*;
use condr_client::{Forward, LinkStatus, LocalPort, StreamLink, StreamOpener};
use rust_i18n::t;
use std::borrow::Cow;
use std::sync::{Arc, Mutex};

/// Width of the page's Device column.
const DEVICE_COLUMN_WIDTH: Rems = rems(14.);
/// Width of the port fields in the form.
const PORT_FIELD_WIDTH: Rems = rems(8.);
/// The page repaints at most this often while forwards report changes.
const REPAINT_INTERVAL: Duration = Duration::from_millis(100);

/// Which forwards the page shows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum PortsScope {
    /// Every Device in the window's scope.
    All,
    Device(ConnectionKey),
}

/// One Device's forwards and the Stream connection they share.
#[derive(Default)]
pub(super) struct DeviceForwards {
    link: Option<Arc<StreamLink>>,
    entries: Vec<ForwardEntry>,
    /// Terminal images' hold on the link, taken by the first fetch and kept until the
    /// Device is ended, rather than one per fetch (ADR 0065).
    images: ImageHold,
}

/// See [`DeviceForwards::image_hold`].
pub(super) type ImageHold = Arc<Mutex<Option<Retained>>>;

struct ForwardEntry {
    forward: Forward,
    /// Set when the local port is not the Device's: "localhost:3000 was in use…".
    note: Option<String>,
    _retained: Retained,
}

/// One forward's hold on the link; the last released closes the Stream connection.
pub(super) struct Retained(Arc<StreamLink>);

impl Retained {
    /// A hold taken with [`StreamLink::retain`], released when dropped.
    pub(super) fn new(link: Arc<StreamLink>) -> Self {
        Self(link)
    }
}

impl Drop for Retained {
    fn drop(&mut self) {
        self.0.release();
    }
}

impl DeviceForwards {
    pub(super) fn count(&self) -> usize {
        self.entries.len()
    }

    /// The terminal connection was lost, or came back with its Bootstrap.
    pub(super) fn terminal_connected(&self, up: bool) {
        if let Some(link) = &self.link {
            link.set_terminal_connected(up);
        }
    }

    /// Disconnect, Remove and editing the Device's address end its forwards and close
    /// its Stream connection, failing the transfers on it; the next use dials anew, at
    /// the address the Device has then.
    pub(super) fn end(&mut self) {
        self.entries.clear();
        self.images
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(link) = self.link.take() {
            link.set_terminal_connected(false);
        }
    }

    /// The Stream link this Device's forwards and transfers share, made on first use.
    pub(super) fn link(
        &mut self,
        device: &str,
        endpoint: &Endpoint,
        events: &async_channel::Sender<()>,
    ) -> Arc<StreamLink> {
        Arc::clone(
            self.link
                .get_or_insert_with(|| super::transfers::new_link(device, endpoint, events)),
        )
    }

    /// Where the first terminal image fetch keeps its hold on the link.
    pub(super) fn image_hold(&self) -> ImageHold {
        Arc::clone(&self.images)
    }

    fn status(&self) -> LinkStatus {
        self.link
            .as_ref()
            .map_or(LinkStatus::Idle, |link| link.status())
    }
}

/// The Ports page's form, one per GUI process.
pub(super) struct PortsForm {
    port: Entity<InputState>,
    local: Entity<InputState>,
    /// The Device the form forwards from when the page shows every Device.
    device: Option<ConnectionKey>,
    error: Option<String>,
    pending: bool,
}

impl Condr {
    /// Remote Devices a window may forward from: its own Device, or every one.
    fn forwardable(&self, scope: WindowScope) -> Vec<ConnectionKey> {
        self.connections
            .iter()
            .filter(|connection| connection.endpoint.as_local_path().is_none())
            .filter(|connection| scope.connection().is_none_or(|key| key == connection.key))
            .map(|connection| connection.key)
            .collect()
    }

    /// Forwards in a window's scope, for the sidebar's button.
    pub(super) fn forward_count(&self, scope: WindowScope) -> usize {
        self.forwardable(scope)
            .into_iter()
            .filter_map(|key| self.connection(key))
            .map(|connection| connection.forwards.count())
            .sum()
    }

    pub(super) fn open_ports(
        &mut self,
        scope: PortsScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.ports_form.is_none() {
            let port =
                cx.new(|cx| InputState::new(window, cx).placeholder(t!("ports.port_placeholder")));
            let local =
                cx.new(|cx| InputState::new(window, cx).placeholder(t!("ports.local_placeholder")));
            for input in [&port, &local] {
                cx.subscribe(input, |this, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change)
                        && let Some(form) = this.ports_form.as_mut()
                    {
                        form.error = None;
                        cx.notify();
                    }
                })
                .detach();
            }
            self.ports_form = Some(PortsForm {
                port,
                local,
                device: None,
                error: None,
                pending: false,
            });
        }
        self.show_page(ContentPage::Ports(scope), window, cx);
    }

    pub(super) fn close_ports(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_page(ContentPage::Workspace, window, cx);
    }

    /// Wakes the page when a forward or a link changes, at most ten times a second.
    pub(super) fn ports_events(&mut self, cx: &mut Context<Self>) -> async_channel::Sender<()> {
        if let Some(sender) = &self.ports_events {
            return sender.clone();
        }
        let (sender, receiver) = async_channel::unbounded::<()>();
        cx.spawn(async move |this, cx| {
            while receiver.recv().await.is_ok() {
                cx.background_executor().timer(REPAINT_INTERVAL).await;
                while receiver.try_recv().is_ok() {}
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
        })
        .detach();
        self.ports_events = Some(sender.clone());
        sender
    }

    pub(super) fn submit_forward(
        &mut self,
        key: ConnectionKey,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(form) = self.ports_form.as_ref() else {
            return;
        };
        if form.pending {
            return;
        }
        let port_text = form.port.read(cx).value().trim().to_owned();
        let local_text = form.local.read(cx).value().trim().to_owned();
        let parse = |text: &str| text.parse::<u16>().ok().filter(|port| *port != 0);
        let refuse = |this: &mut Self, error: String, cx: &mut Context<Self>| {
            if let Some(form) = this.ports_form.as_mut() {
                form.error = Some(error);
            }
            cx.notify();
        };
        let Some(remote) = parse(&port_text) else {
            return refuse(self, t!("ports.enter_port").into_owned(), cx);
        };
        let local = if local_text.is_empty() {
            LocalPort::Near
        } else {
            match parse(&local_text) {
                Some(port) => LocalPort::Exact(port),
                None => return refuse(self, t!("ports.enter_local_port").into_owned(), cx),
            }
        };
        let events = self.ports_events(cx);
        let Some(connection) = self.connection_mut(key) else {
            return;
        };
        if connection.status != ConnectionStatus::Connected {
            let error = t!("ports.not_connected", device = connection.label).into_owned();
            return refuse(self, error, cx);
        }
        if connection
            .forwards
            .entries
            .iter()
            .any(|entry| entry.forward.remote_port() == remote)
        {
            let error = t!(
                "ports.already_forwarded",
                port = remote,
                device = connection.label
            )
            .into_owned();
            return refuse(self, error, cx);
        }
        let link = connection
            .forwards
            .link(&connection.label, &connection.endpoint, &events);
        if let Some(form) = self.ports_form.as_mut() {
            form.pending = true;
            form.error = None;
        }
        cx.notify();
        let owner = cx.weak_entity();
        window
            .spawn(cx, async move |cx| {
                let result = cx
                    .background_spawn(async move {
                        // The first forward dials here, so a Device that cannot be reached
                        // says so under the form at once.
                        link.retain()?;
                        let retained = Retained(Arc::clone(&link));
                        let opener: Arc<dyn StreamOpener> = link;
                        let forward = Forward::bind(remote, local, opener, move |_| {
                            let _ = events.try_send(());
                        })
                        .map_err(|error| error.to_string())?;
                        Ok::<_, String>((forward, retained))
                    })
                    .await;
                let _ = cx.update(|window, cx| {
                    owner.update(cx, |this, cx| {
                        if let Some(form) = this.ports_form.as_mut() {
                            form.pending = false;
                        }
                        match result {
                            Ok((forward, retained)) => {
                                let local = forward.local_port();
                                let note = (local != remote).then(|| {
                                    t!("ports.local_port_taken", remote = remote, local = local)
                                        .into_owned()
                                });
                                if let Some(connection) = this.connection_mut(key) {
                                    connection.forwards.entries.push(ForwardEntry {
                                        forward,
                                        note,
                                        _retained: retained,
                                    });
                                }
                                // Ready for the next port.
                                if let Some(form) = this.ports_form.as_ref() {
                                    for input in [&form.port, &form.local] {
                                        input.update(cx, |input, cx| {
                                            input.set_value("", window, cx)
                                        });
                                    }
                                }
                            }
                            Err(error) => {
                                if let Some(form) = this.ports_form.as_mut() {
                                    form.error = Some(error);
                                }
                            }
                        }
                        cx.notify();
                    })
                });
            })
            .detach();
    }

    fn stop_forward(&mut self, key: ConnectionKey, remote: u16, cx: &mut Context<Self>) {
        if let Some(connection) = self.connection_mut(key) {
            connection
                .forwards
                .entries
                .retain(|entry| entry.forward.remote_port() != remote);
        }
        cx.notify();
    }

    /// The title bar's slot where a Workspace's Tab strip would be.
    pub(super) fn render_ports_title(&self, cx: &mut Context<Self>) -> AnyElement {
        h_flex()
            .gap_2()
            .items_center()
            .px_2()
            .child(Icon::new(CondrIconName::ArrowLeftRight).size_4())
            .child(div().text_sm().child(t!("ports.title")))
            .text_color(cx.theme().foreground)
            .into_any_element()
    }

    pub(super) fn render_ports_page(
        &self,
        view: &WindowView,
        scope: PortsScope,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let devices = self.forwardable(view.scope);
        let muted = cx.theme().muted_foreground;
        let total: usize = devices
            .iter()
            .filter_map(|key| self.connection(*key))
            .map(|connection| connection.forwards.count())
            .sum();
        let close_owner = cx.weak_entity();
        let header = h_flex()
            .w_full()
            .items_center()
            .gap_3()
            .px_5()
            .py_3()
            .child(div().text_lg().child(t!("ports.title")))
            .child(
                div().text_sm().text_color(muted).child(match scope {
                    PortsScope::All => t!("ports.all_devices").into_owned(),
                    PortsScope::Device(key) => self
                        .connection(key)
                        .map_or_else(String::new, |connection| connection.label.clone()),
                }),
            )
            .child(div().flex_1())
            .child(
                Button::new("close-ports")
                    .debug_selector(|| "close-ports".into())
                    .ghost()
                    .small()
                    .icon(IconName::Close)
                    .tooltip(t!("ports.back_to_workspace"))
                    .on_click(move |_, window, cx| {
                        let _ = close_owner.update(cx, |this, cx| this.close_ports(window, cx));
                    }),
            );

        let mut list = v_flex()
            .w(DEVICE_COLUMN_WIDTH)
            .gap_1()
            .p_2()
            .child(self.ports_scope_row(
                PortsScope::All,
                t!("ports.all_devices").into_owned(),
                total,
                None,
                scope,
                cx,
            ));
        for key in &devices {
            let Some(connection) = self.connection(*key) else {
                continue;
            };
            let state = match connection.status {
                ConnectionStatus::Connected => None,
                _ => Some(t!("ports.reconnecting").into_owned()),
            };
            list = list.child(self.ports_scope_row(
                PortsScope::Device(*key),
                connection.label.clone(),
                connection.forwards.count(),
                state,
                scope,
                cx,
            ));
        }

        let shown: Vec<ConnectionKey> = match scope {
            PortsScope::All => devices.clone(),
            PortsScope::Device(key) => vec![key],
        };
        let mut detail = v_flex()
            .flex_1()
            .min_w_0()
            .gap_3()
            .p_4()
            .child(self.render_ports_form(scope, &devices, cx))
            .child(
                div()
                    .pt_3()
                    .text_sm()
                    .font_medium()
                    .child(t!("ports.forwarded")),
            );
        let mut any = false;
        for key in &shown {
            let Some(connection) = self.connection(*key) else {
                continue;
            };
            for entry in &connection.forwards.entries {
                any = true;
                detail = detail.child(self.render_forward_card(connection, entry, cx));
            }
        }
        if !any {
            detail = detail.child(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child(t!("ports.nothing_forwarded")),
            );
        }
        v_flex()
            .debug_selector(|| "ports-page".into())
            .size_full()
            .child(header)
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_start()
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(list)
                    .child(detail),
            )
            .into_any_element()
    }

    fn ports_scope_row(
        &self,
        row: PortsScope,
        label: String,
        count: usize,
        state: Option<String>,
        selected: PortsScope,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let owner = cx.weak_entity();
        let muted = cx.theme().muted_foreground;
        h_flex()
            .id(match row {
                PortsScope::All => ElementId::from("ports-scope-all"),
                PortsScope::Device(key) => ElementId::from(("ports-scope", key)),
            })
            .w_full()
            .gap_2()
            .px_2()
            .py_1()
            .rounded(cx.theme().radius)
            .when(row == selected, |row| row.bg(cx.theme().accent))
            .hover(|style| style.bg(cx.theme().accent))
            .cursor_pointer()
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().text_sm().truncate().child(label))
                    .when_some(state, |column, state| {
                        column.child(div().text_xs().text_color(muted).child(state))
                    }),
            )
            .child(div().text_xs().text_color(muted).child(count.to_string()))
            .on_click(move |_, window, cx| {
                let _ = owner.update(cx, |this, cx| this.open_ports(row, window, cx));
            })
            .into_any_element()
    }

    fn render_ports_form(
        &self,
        scope: PortsScope,
        devices: &[ConnectionKey],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(form) = self.ports_form.as_ref() else {
            return div().into_any_element();
        };
        let muted = cx.theme().muted_foreground;
        let heading = v_flex()
            .gap_0p5()
            .child(div().text_sm().font_medium().child(t!("ports.form.title")))
            .child(
                div()
                    .text_sm()
                    .text_color(muted)
                    .child(t!("ports.form.description")),
            );
        let device = match scope {
            PortsScope::Device(key) => Some(key),
            // A choice since removed falls back, to a Device that can forward now first.
            PortsScope::All => form
                .device
                .filter(|key| devices.contains(key))
                .or_else(|| {
                    devices.iter().copied().find(|key| {
                        self.connection(*key).is_some_and(|connection| {
                            connection.status == ConnectionStatus::Connected
                        })
                    })
                })
                .or_else(|| devices.first().copied()),
        };
        let Some((key, device_label)) =
            device.and_then(|key| Some((key, self.connection(key)?.label.clone())))
        else {
            return v_flex()
                .gap_3()
                .child(heading)
                .child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child(t!("ports.form.no_device")),
                )
                .into_any_element();
        };
        let field = |label: Cow<'static, str>, control: AnyElement| {
            v_flex()
                .gap_1()
                .child(div().text_sm().text_color(muted).child(label))
                .child(control)
        };
        // One remote Device needs no choosing: the port's label names it.
        let chooser = (scope == PortsScope::All && devices.len() > 1).then(|| {
            let options: Vec<(ConnectionKey, String)> = devices
                .iter()
                .filter_map(|key| Some((*key, self.connection(*key)?.label.clone())))
                .collect();
            let owner = cx.weak_entity();
            let button = Button::new("ports-device")
                .debug_selector(|| "ports-device".into())
                .small()
                .label(device_label.clone())
                .dropdown_caret(true)
                .dropdown_menu(move |menu, _, _| {
                    options.iter().fold(menu, |menu, (option, name)| {
                        let (owner, option) = (owner.clone(), *option);
                        menu.item(
                            PopupMenuItem::new(name.clone())
                                .checked(option == key)
                                .on_click(move |_, _, cx| {
                                    let _ = owner.update(cx, |this, cx| {
                                        if let Some(form) = this.ports_form.as_mut() {
                                            form.device = Some(option);
                                        }
                                        cx.notify();
                                    });
                                }),
                        )
                    })
                });
            // A long Device name ends in an ellipsis rather than pushing the ports aside.
            field(t!("ports.form.device"), button.into_any_element()).min_w_0()
        });
        let owner = cx.weak_entity();
        v_flex()
            .gap_3()
            .child(heading)
            .child(
                h_flex()
                    .gap_2()
                    .items_end()
                    .children(chooser)
                    .child(field(
                        t!("ports.form.device_port", device = device_label),
                        div()
                            .w(PORT_FIELD_WIDTH)
                            .child(Input::new(&form.port).small())
                            .into_any_element(),
                    ))
                    // The direction a forward runs: the Device's port opens here.
                    .child(
                        h_flex()
                            .h_6()
                            .items_center()
                            .child(Icon::new(IconName::ArrowRight).size_4().text_color(muted)),
                    )
                    .child(field(
                        t!("ports.form.local_port"),
                        div()
                            .w(PORT_FIELD_WIDTH)
                            .child(Input::new(&form.local).small())
                            .into_any_element(),
                    ))
                    .child(
                        Button::new("forward-port")
                            .debug_selector(|| "forward-port".into())
                            .primary()
                            .small()
                            .label(t!("ports.form.forward"))
                            .loading(form.pending)
                            .on_click(move |_, window, cx| {
                                let _ = owner
                                    .update(cx, |this, cx| this.submit_forward(key, window, cx));
                            }),
                    ),
            )
            .when_some(form.error.clone(), |column, error| {
                column.child(div().text_xs().text_color(cx.theme().danger).child(error))
            })
            .into_any_element()
    }

    fn render_forward_card(
        &self,
        connection: &ServerConnection,
        entry: &ForwardEntry,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = connection.key;
        let remote = entry.forward.remote_port();
        let local = entry.forward.local_port();
        let id = forward_id(key, remote);
        let url = format!("http://localhost:{local}");
        let muted = cx.theme().muted_foreground;
        let waiting = match (connection.status, connection.forwards.status()) {
            (ConnectionStatus::Connected, LinkStatus::Connected | LinkStatus::Idle) => None,
            (ConnectionStatus::Connected, LinkStatus::Reconnecting(reason)) => {
                Some(t!("ports.card.reconnecting", reason = reason).into_owned())
            }
            (ConnectionStatus::Connected, LinkStatus::Refused(reason)) => Some(reason),
            _ => Some(t!("ports.card.waiting", device = connection.label).into_owned()),
        };
        let connections = entry.forward.connections();
        let open_url = url.clone();
        let link_url = url.clone();
        let copy_text = format!("localhost:{local}");
        let stop_owner = cx.weak_entity();
        v_flex()
            .id(("forward-card", id))
            .gap_1()
            .p_3()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .when(waiting.is_some(), |card| card.opacity(0.55))
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().text_lg().child(remote.to_string()))
                    .child(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child(t!("ports.card.on_device", device = connection.label)),
                    )
                    .child(div().flex_1())
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(if connections == 1 {
                                t!("ports.card.connections.one", count = connections)
                            } else {
                                t!("ports.card.connections.other", count = connections)
                            }),
                    ),
            )
            .child(
                div()
                    .id(("forward-link", id))
                    .text_sm()
                    .text_color(cx.theme().link)
                    .underline()
                    .cursor_pointer()
                    .child(url)
                    .on_click(move |_, _, cx| cx.open_url(&link_url)),
            )
            .when_some(entry.note.clone(), |card, note| {
                card.child(div().text_xs().text_color(cx.theme().warning).child(note))
            })
            .when(entry.forward.last_refused(), |card| {
                card.child(
                    div()
                        .text_xs()
                        .text_color(muted)
                        .child(t!("ports.card.refused", port = remote)),
                )
            })
            .when_some(waiting, |card, waiting| {
                card.child(div().text_xs().text_color(muted).child(waiting))
            })
            .child(
                h_flex()
                    .gap_2()
                    .pt_1()
                    .child(
                        Button::new(("forward-open", id))
                            .small()
                            .primary()
                            .label(t!("ports.card.open_in_browser"))
                            .on_click(move |_, _, cx| cx.open_url(&open_url)),
                    )
                    .child(
                        Button::new(("forward-copy", id))
                            .small()
                            .ghost()
                            .label(t!("ports.card.copy_address"))
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(copy_text.clone()))
                            }),
                    )
                    .child(
                        Button::new(("forward-stop", id))
                            .debug_selector(move || format!("forward-stop-{key}-{remote}"))
                            .small()
                            .ghost()
                            .label(t!("ports.card.stop"))
                            .on_click(move |_, _, cx| {
                                let _ = stop_owner
                                    .update(cx, |this, cx| this.stop_forward(key, remote, cx));
                            }),
                    ),
            )
            .into_any_element()
    }

    /// The sidebar's footer button: every forward in the window's scope.
    pub(super) fn render_ports_button(
        &self,
        view: &WindowView,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let count = self.forward_count(view.scope);
        let owner = cx.weak_entity();
        let button = Button::new("open-ports")
            .debug_selector(|| "open-ports".into())
            .ghost()
            .small()
            .icon(Icon::new(CondrIconName::ArrowLeftRight))
            .tooltip(t!("ports.title"))
            .accessibility_label(t!("ports.title"))
            .when(view.page == ContentPage::Ports(PortsScope::All), |button| {
                button.selected(true)
            })
            .on_click(move |_, window, cx| {
                let _ = owner.update(cx, |this, cx| this.open_ports(PortsScope::All, window, cx));
            });
        if count == 0 {
            button.into_any_element()
        } else {
            button.label(count.to_string()).into_any_element()
        }
    }
}

/// One number per forward for element ids: the Device in the high bits, the port below.
fn forward_id(key: ConnectionKey, remote: u16) -> u64 {
    key << 16 | u64::from(remote)
}

// For tests and the offscreen screenshots, which build on macOS alone.
#[cfg(any(test, all(feature = "test-support", target_os = "macos")))]
impl Condr {
    /// Types into the form as a person would, for tests.
    pub(super) fn fill_ports_form(
        &mut self,
        port: &str,
        local: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let form = self.ports_form.as_ref().expect("the Ports page was opened");
        form.port
            .update(cx, |input, cx| input.set_value(port.to_owned(), window, cx));
        form.local.update(cx, |input, cx| {
            input.set_value(local.to_owned(), window, cx)
        });
    }

    #[cfg(test)]
    pub(super) fn ports_form_error(&self) -> Option<String> {
        self.ports_form.as_ref().and_then(|form| form.error.clone())
    }

    /// The local ports of a Device's forwards.
    pub(super) fn forward_local_ports(&self, key: ConnectionKey) -> Vec<u16> {
        self.connection(key).map_or_else(Vec::new, |connection| {
            connection
                .forwards
                .entries
                .iter()
                .map(|entry| entry.forward.local_port())
                .collect()
        })
    }
}
