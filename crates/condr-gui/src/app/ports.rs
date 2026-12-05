//! The Forward Ports page (ADR 0061, ADR 0094): forwards of remote Devices' ports to this
//! machine. The GUI process holds every listener; each Device's forwards ride one Stream
//! connection, kept by a [`StreamLink`] that follows the Device's terminal connection. The
//! page is a page of the window's content area, not a Session Tab: forwards live here and
//! belong to no Workspace. Its toolbar narrows it to one Device and opens Forward a Port's
//! dialog; each forward is a card.

use super::icons::CondrIconName;
use super::pages::{CARDS_WIDTH, card_grid, centered, page_toolbar};
use super::tasks::{ScopeRow, scope_row};
use super::*;
use condr_client::{Forward, LinkStatus, LocalPort, StreamLink, StreamOpener};
use rust_i18n::t;
use std::borrow::Cow;
use std::sync::{Arc, Mutex};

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

/// Forward a Port's dialog, while it is open.
pub(super) struct PortsForm {
    port: Entity<InputState>,
    local: Entity<InputState>,
    /// The Device it forwards from.
    device: ConnectionKey,
    /// The Devices it offers to forward from, the window's remote Devices.
    devices: Vec<ConnectionKey>,
    error: Option<FormError>,
    pending: bool,
}

/// Why the form was refused, under what it is about (ADR 0020).
#[derive(Clone)]
enum FormError {
    /// Under the Device's port.
    Port(String),
    /// Under the local port.
    Local(String),
    /// Under the form: the Device or its Stream connection.
    Form(String),
}

impl FormError {
    fn message(&self) -> &str {
        match self {
            Self::Port(message) | Self::Local(message) | Self::Form(message) => message,
        }
    }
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

    /// Whether a window shows Forward Ports: the main window, or a remote Device's or its
    /// Workspace's. A local Device's has nothing to forward, and a Tab window and the Tasks
    /// window have no sidebar (ADR 0094).
    pub(super) fn shows_ports(&self, scope: WindowScope) -> bool {
        match scope {
            WindowScope::Main => true,
            WindowScope::Device(_) | WindowScope::Workspace(..) => {
                !self.forwardable(scope).is_empty()
            }
            WindowScope::Tab(..) | WindowScope::Tasks => false,
        }
    }

    /// Forwards in a window's scope, for the sidebar's row.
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
        self.show_page(ContentPage::Ports(scope), window, cx);
    }

    pub(super) fn close_ports(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_page(ContentPage::Workspace, window, cx);
    }

    /// The sidebar's Forward Ports row and `toggle-ports`: open the page on every Device in
    /// the window's scope, or leave it, in a window that shows it (ADR 0094).
    pub(super) fn toggle_ports(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = self.window_view(window);
        if !self.shows_ports(view.scope) {
            return;
        }
        if matches!(view.page, ContentPage::Ports(_)) {
            self.close_ports(window, cx);
        } else {
            self.open_ports(PortsScope::All, window, cx);
        }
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

    /// Forward a Port's dialog, on the page's Device, or under All Devices on one that can
    /// forward now; the person may pick another of the window's remote Devices.
    pub(super) fn open_forward_dialog(
        &mut self,
        scope: PortsScope,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let devices = self.forwardable(self.window_view(window).scope);
        let device = match scope {
            PortsScope::Device(key) => Some(key),
            PortsScope::All => devices
                .iter()
                .copied()
                .find(|key| {
                    self.connection(*key)
                        .is_some_and(|connection| connection.status == ConnectionStatus::Connected)
                })
                .or_else(|| devices.first().copied()),
        };
        let Some(device) = device else {
            return;
        };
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
            port: port.clone(),
            local,
            device,
            devices,
            error: None,
            pending: false,
        });
        let owner = cx.weak_entity();
        window.defer(cx, move |window, cx| {
            window.open_modal(cx, move |dialog, window, cx| {
                let (content_owner, ok_owner, close_owner) =
                    (owner.clone(), owner.clone(), owner.clone());
                let pending = owner
                    .upgrade()
                    .and_then(|condr| Some(condr.read(cx).ports_form.as_ref()?.pending))
                    .unwrap_or_default();
                dialog
                    .title(t!("ports.form.title"))
                    // Its rows are text: the width follows the interface font.
                    .w(rems(28.).to_pixels(window.rem_size()))
                    .content(move |body, _, cx| {
                        let Some(condr) = content_owner.upgrade() else {
                            return body;
                        };
                        body.child(condr.read(cx).render_forward_form(&content_owner, cx))
                    })
                    .footer(
                        DialogFooter::new()
                            .child(
                                Button::new("dialog-cancel")
                                    .debug_selector(|| "dialog-cancel".into())
                                    .label(t!("dialogs.cancel"))
                                    .on_click(|_, window, cx| {
                                        window.dispatch_action(Box::new(Cancel), cx)
                                    }),
                            )
                            .child(
                                Button::new("dialog-primary-action")
                                    .debug_selector(|| "dialog-primary-action".into())
                                    .primary()
                                    .loading(pending)
                                    .label(t!("ports.form.forward"))
                                    .on_click(|_, window, cx| {
                                        window.dispatch_action(
                                            Box::new(Confirm { secondary: false }),
                                            cx,
                                        )
                                    }),
                            ),
                    )
                    .on_ok(move |_, window, cx| {
                        // A forward bound closes it.
                        let _ = ok_owner.update(cx, |this, cx| this.submit_forward(window, cx));
                        false
                    })
                    .on_close(move |_, _, cx| {
                        let _ = close_owner.update(cx, |this, _| this.ports_form = None);
                    })
            });
            port.update(cx, |port, cx| port.focus(window, cx));
        });
    }

    pub(super) fn submit_forward(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.ports_form.as_ref() else {
            return;
        };
        if form.pending {
            return;
        }
        let key = form.device;
        // Which dialog asked, so an answer to one since closed leaves the next alone.
        let asked = form.port.entity_id();
        let port_text = form.port.read(cx).value().trim().to_owned();
        let local_text = form.local.read(cx).value().trim().to_owned();
        let parse = |text: &str| text.parse::<u16>().ok().filter(|port| *port != 0);
        let refuse = |this: &mut Self, error: FormError, cx: &mut Context<Self>| {
            if let Some(form) = this.ports_form.as_mut() {
                form.error = Some(error);
            }
            cx.notify();
        };
        let Some(remote) = parse(&port_text) else {
            return refuse(
                self,
                FormError::Port(t!("ports.enter_port").into_owned()),
                cx,
            );
        };
        let local = if local_text.is_empty() {
            LocalPort::Near
        } else {
            match parse(&local_text) {
                Some(port) => LocalPort::Exact(port),
                None => {
                    let error = t!("ports.enter_local_port").into_owned();
                    return refuse(self, FormError::Local(error), cx);
                }
            }
        };
        let events = self.ports_events(cx);
        let Some(connection) = self.connection_mut(key) else {
            return;
        };
        if connection.status != ConnectionStatus::Connected {
            let error = t!("ports.not_connected", device = connection.label).into_owned();
            return refuse(self, FormError::Form(error), cx);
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
            return refuse(self, FormError::Port(error), cx);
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
                        // says so in the dialog at once.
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
                        let asking = this
                            .ports_form
                            .as_ref()
                            .is_some_and(|form| form.pending && form.port.entity_id() == asked);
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
                                if asking {
                                    this.ports_form = None;
                                    // `close_dialog` skips the dialog's own `on_close`.
                                    window.close_dialog(cx);
                                }
                            }
                            Err(error) => match this.ports_form.as_mut().filter(|_| asking) {
                                Some(form) => {
                                    form.pending = false;
                                    form.error = Some(FormError::Form(error));
                                }
                                None => this.report_error(error, cx),
                            },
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

    /// The dialog's fields: the Device, even when it is the only one, its port and the local port,
    /// each with its refusal under it, and a refusal of the whole under them.
    fn render_forward_form(&self, owner: &WeakEntity<Self>, cx: &App) -> AnyElement {
        let Some(form) = self.ports_form.as_ref() else {
            return div().into_any_element();
        };
        let muted = cx.theme().muted_foreground;
        let label = |text: Cow<'static, str>| div().text_sm().child(text.into_owned());
        let error = |wanted: fn(&FormError) -> bool| {
            super::dialogs::field_error(
                form.error
                    .as_ref()
                    .filter(|error| wanted(error))
                    .map(|error| error.message().to_owned()),
                cx,
            )
        };
        let device_label = self
            .connection(form.device)
            .map(|connection| connection.label.clone())
            .unwrap_or_default();
        let chooser = {
            let options: Vec<(ConnectionKey, String, bool)> = form
                .devices
                .iter()
                .filter_map(|key| {
                    let connection = self.connection(*key)?;
                    let connected = connection.status == ConnectionStatus::Connected;
                    Some((*key, connection.label.clone(), connected))
                })
                .collect();
            let (owner, chosen) = (owner.clone(), form.device);
            v_flex()
                .gap_1()
                .child(label(t!("ports.form.device")))
                .child(
                    Button::new("ports-device")
                        .debug_selector(|| "ports-device".into())
                        .outline()
                        .w_full()
                        .label(device_label.clone())
                        .dropdown_caret(true)
                        .dropdown_menu(move |menu, _, _| {
                            options
                                .iter()
                                .fold(menu, |menu, (option, name, connected)| {
                                    let (owner, option) = (owner.clone(), *option);
                                    let name = if *connected {
                                        name.clone()
                                    } else {
                                        t!("ports.disconnected", device = name).into_owned()
                                    };
                                    menu.item(
                                        PopupMenuItem::new(name)
                                            .checked(option == chosen)
                                            .disabled(!*connected)
                                            .on_click(move |_, _, cx| {
                                                let _ = owner.update(cx, |this, cx| {
                                                    if let Some(form) = this.ports_form.as_mut() {
                                                        form.device = option;
                                                        form.error = None;
                                                    }
                                                    cx.notify();
                                                });
                                            }),
                                    )
                                })
                        }),
                )
        };
        v_flex()
            .debug_selector(|| "forward-form".into())
            .gap_4()
            .child(chooser)
            .child(
                v_flex()
                    .gap_1()
                    .child(label(t!("ports.form.device_port", device = device_label)))
                    .child(
                        div()
                            .debug_selector(|| "forward-form-port".into())
                            .child(Input::new(&form.port)),
                    )
                    .children(error(|error| matches!(error, FormError::Port(_)))),
            )
            .child(
                v_flex()
                    .gap_1()
                    .child(label(t!("ports.form.local_port")))
                    .child(
                        div()
                            .debug_selector(|| "forward-form-local".into())
                            .child(Input::new(&form.local)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(t!("ports.form.local_hint").into_owned()),
                    )
                    .children(error(|error| matches!(error, FormError::Local(_)))),
            )
            .children(error(|error| matches!(error, FormError::Form(_))))
            .into_any_element()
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
        // A Device removed since shows as All Devices, so Forward a Port picks one there is.
        let scope = match scope {
            PortsScope::Device(key) if !devices.contains(&key) => PortsScope::All,
            scope => scope,
        };
        let shown: Vec<ConnectionKey> = match scope {
            PortsScope::All => devices.clone(),
            PortsScope::Device(key) => vec![key],
        };
        // The Device shows on each card only when the page shows more than one.
        let several = shown.len() > 1;
        let mut cards = Vec::new();
        for connection in shown.iter().filter_map(|key| self.connection(*key)) {
            for entry in &connection.forwards.entries {
                cards.push(self.render_forward_card(connection, entry, several, cx));
            }
        }
        let owner = cx.weak_entity();
        let forward = (!devices.is_empty()).then(|| {
            Button::new("forward-port")
                .debug_selector(|| "forward-port".into())
                .primary()
                .icon(IconName::Plus)
                .label(t!("ports.form.title"))
                .on_click(move |_, window, cx| {
                    let _ =
                        owner.update(cx, |this, cx| this.open_forward_dialog(scope, window, cx));
                })
        });
        // Even one remote Device shows the menu, so the page reads the same with one or
        // several; only none leaves it out.
        let menu = (!devices.is_empty()).then(|| self.render_ports_scope_menu(scope, &devices, cx));
        let body = if devices.is_empty() {
            self.render_ports_empty(None, cx)
        } else if cards.is_empty() {
            self.render_ports_empty(Some(scope), cx)
        } else {
            card_grid().children(cards).into_any_element()
        };
        v_flex()
            .debug_selector(|| "ports-page".into())
            .size_full()
            .child(
                page_toolbar(
                    h_flex().min_w_0().children(menu),
                    h_flex().children(forward),
                    cx,
                )
                .debug_selector(|| "ports-toolbar".into()),
            )
            .child(
                div()
                    .id("ports-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(centered(CARDS_WIDTH, div().w_full().py_6().child(body))),
            )
            .into_any_element()
    }

    /// All Devices, then each remote Device with its count, drawn as Tasks' scope menu
    /// draws its rows; a Device not connected is marked.
    fn render_ports_scope_menu(
        &self,
        scope: PortsScope,
        devices: &[ConnectionKey],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut options = vec![(
            ScopeRow::All,
            SharedString::from(t!("ports.all_devices").into_owned()),
            0,
            PortsScope::All,
        )];
        for connection in devices.iter().filter_map(|key| self.connection(*key)) {
            let count = connection.forwards.count();
            options[0].2 += count;
            options.push((
                ScopeRow::Device {
                    local: false,
                    disconnected: connection.status != ConnectionStatus::Connected,
                },
                connection.label.clone().into(),
                count,
                PortsScope::Device(connection.key),
            ));
        }
        let label = options
            .iter()
            .find(|(_, _, _, each)| *each == scope)
            .map(|(_, name, _, _)| name.clone())
            .unwrap_or_default();
        let owner = cx.weak_entity();
        let menu = Button::new("ports-scope")
            .debug_selector(|| "ports-scope".into())
            .ghost()
            .icon(Icon::new(gpui_kit::assets::IconName::ListFilter))
            .label(label)
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                let menu = menu.min_w(px(220.));
                options
                    .iter()
                    .enumerate()
                    .fold(menu, |menu, (index, (row, name, count, each))| {
                        let (owner, each, row, count) = (owner.clone(), *each, *row, *count);
                        let name = name.clone();
                        // The Devices sit under a rule, below All.
                        let menu = if index == 1 { menu.separator() } else { menu };
                        menu.item(
                            PopupMenuItem::element(move |_, cx| {
                                scope_row(row, name.clone(), Some(count), each == scope, cx)
                            })
                            .checked(each == scope)
                            .on_click(move |_, window, cx| {
                                let _ =
                                    owner.update(cx, |this, cx| this.open_ports(each, window, cx));
                            }),
                        )
                    })
            });
        // Kit's dropdown never shrinks in a flex row; a block parent caps it.
        div().min_w_0().child(menu).into_any_element()
    }

    /// What the page shows without a card: what forwarding is for, and the way to the
    /// first, through connecting a remote Device when there is none (`scope` `None`).
    fn render_ports_empty(&self, scope: Option<PortsScope>, cx: &mut Context<Self>) -> AnyElement {
        let muted = cx.theme().muted_foreground;
        let owner = cx.weak_entity();
        let (title, action) = match scope {
            None => (
                t!("ports.empty.no_device"),
                Button::new("ports-connect")
                    .debug_selector(|| "ports-connect".into())
                    .outline()
                    .icon(Icon::new(CondrIconName::ServerPlus))
                    .label(t!("sidebar.connect_remote_device"))
                    .dropdown_menu(move |menu, _, _| Condr::add_server_menu(menu, owner.clone()))
                    .into_any_element(),
            ),
            Some(scope) => (
                t!("ports.nothing_forwarded"),
                Button::new("ports-empty-forward")
                    .debug_selector(|| "ports-empty-forward".into())
                    .outline()
                    .icon(IconName::Plus)
                    .label(t!("ports.form.title"))
                    .on_click(move |_, window, cx| {
                        let _ = owner
                            .update(cx, |this, cx| this.open_forward_dialog(scope, window, cx));
                    })
                    .into_any_element(),
            ),
        };
        v_flex()
            .debug_selector(|| "ports-empty".into())
            .w_full()
            .items_center()
            .gap_3()
            .py_16()
            .child(
                Icon::new(CondrIconName::ArrowLeftRight)
                    .size_8()
                    .text_color(muted),
            )
            .child(div().text_base().font_semibold().child(title.into_owned()))
            .child(
                div()
                    .max_w(rems(28.))
                    .text_center()
                    .text_sm()
                    .text_color(muted)
                    .child(t!("ports.empty.description").into_owned()),
            )
            .child(div().pt_1().child(action))
            .into_any_element()
    }

    /// One forward: the Device's port, and its Device when the page shows several; the
    /// local address; what went wrong, when anything did; its connections and Open in
    /// Browser. Copy Address and Stop are under ⋯.
    fn render_forward_card(
        &self,
        connection: &ServerConnection,
        entry: &ForwardEntry,
        show_device: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let key = connection.key;
        let remote = entry.forward.remote_port();
        let id = forward_id(key, remote);
        let address = format!("localhost:{}", entry.forward.local_port());
        let url = format!("http://{address}");
        let waiting = match (connection.status, connection.forwards.status()) {
            (ConnectionStatus::Connected, LinkStatus::Connected | LinkStatus::Idle) => None,
            (ConnectionStatus::Connected, LinkStatus::Reconnecting(reason)) => {
                Some(t!("ports.card.reconnecting", reason = reason).into_owned())
            }
            (ConnectionStatus::Connected, LinkStatus::Refused(reason)) => Some(reason),
            _ => Some(t!("ports.card.waiting", device = connection.label).into_owned()),
        };
        let connections = entry.forward.connections();
        let (open_url, link_url) = (url.clone(), url);
        let (menu_owner, copy_text) = (cx.weak_entity(), address.clone());
        let more_selector = format!("forward-more-{key}-{remote}");
        let more = Button::new(("forward-more", id))
            .debug_selector(move || more_selector.clone())
            .ghost()
            .icon(Icon::new(Glyph::Ellipsis))
            .tooltip(t!("ports.card.more"))
            .dropdown_menu(move |menu, _, _| {
                let (copy_text, owner) = (copy_text.clone(), menu_owner.clone());
                menu.item(PopupMenuItem::new(t!("ports.card.copy_address")).on_click(
                    move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copy_text.clone()))
                    },
                ))
                .separator()
                .item(
                    PopupMenuItem::new(t!("ports.card.stop")).on_click(move |_, _, cx| {
                        let _ = owner.update(cx, |this, cx| this.stop_forward(key, remote, cx));
                    }),
                )
            });
        let theme = cx.theme();
        let muted = theme.muted_foreground;
        let line = |text: String, color: Hsla| div().text_xs().text_color(color).child(text);
        let connections = (connections > 0).then(|| {
            let count = if connections == 1 {
                t!("ports.card.connections.one", count = connections)
            } else {
                t!("ports.card.connections.other", count = connections)
            };
            line(count.into_owned(), muted)
        });
        v_flex()
            .id(("forward-card", id))
            .min_w_0()
            .gap_3()
            .p_4()
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(theme.border)
            .bg(theme.group_box)
            .when(waiting.is_some(), |card| card.opacity(0.55))
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(div().text_lg().font_semibold().child(remote.to_string()))
                    .when(show_device, |this| {
                        this.child(
                            div()
                                .min_w_0()
                                .truncate()
                                .px_2()
                                .py_0p5()
                                .rounded_full()
                                .bg(theme.secondary)
                                .text_xs()
                                .text_color(theme.secondary_foreground)
                                .child(connection.label.clone()),
                        )
                    })
                    .child(div().flex_1())
                    .child(more),
            )
            .child(
                h_flex()
                    .gap_1()
                    .items_center()
                    .text_sm()
                    .child(Icon::new(IconName::ArrowRight).size_3p5().text_color(muted))
                    .child(
                        div()
                            .id(("forward-link", id))
                            .text_color(theme.link)
                            .cursor_pointer()
                            .hover(|style| style.underline())
                            .child(address)
                            .on_click(move |_, _, cx| cx.open_url(&link_url)),
                    ),
            )
            .when_some(entry.note.clone(), |card, note| {
                card.child(line(note, theme.warning))
            })
            .when(entry.forward.last_refused(), |card| {
                card.child(line(
                    t!("ports.card.refused", port = remote).into_owned(),
                    muted,
                ))
            })
            .when_some(waiting, |card, waiting| card.child(line(waiting, muted)))
            .child(div().flex_1())
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .children(connections)
                    .child(div().flex_1())
                    .child(
                        Button::new(("forward-open", id))
                            .outline()
                            .label(t!("ports.card.open_in_browser"))
                            .on_click(move |_, _, cx| cx.open_url(&open_url)),
                    ),
            )
            .into_any_element()
    }

    /// The Forward Ports row topping the sidebar of a window that shows the page, with the
    /// window's count of forwards, lit while the page shows (ADR 0094).
    pub(super) fn render_ports_entry(
        &self,
        view: &WindowView,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let owner = cx.weak_entity();
        let count = self.forward_count(view.scope);
        let active = matches!(view.page, ContentPage::Ports(_));
        let muted = cx.theme().muted_foreground;
        h_flex()
            .id("sidebar-ports")
            .debug_selector(|| "sidebar-ports".into())
            .h_8()
            .w_full()
            .px_2()
            .gap_2()
            .items_center()
            .rounded(cx.theme().radius)
            .text_sm()
            .font_semibold()
            .map(|this| super::list_row::row_highlight(this, active, cx))
            .child(Icon::new(CondrIconName::ArrowLeftRight).size_4())
            .child(div().flex_1().child(t!("ports.title").into_owned()))
            .when(count > 0, |this| {
                this.child(
                    div()
                        .debug_selector(|| "sidebar-ports-count".into())
                        .font_normal()
                        .text_color(muted)
                        .child(count.to_string()),
                )
            })
            .on_click(move |_, window, cx| {
                let _ = owner.update(cx, |this, cx| this.toggle_ports(window, cx));
            })
            .into_any_element()
    }

    /// The Forward Ports icon in the collapsed sidebar, its count in the tooltip.
    pub(super) fn render_collapsed_ports_entry(
        &self,
        view: &WindowView,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let owner = cx.weak_entity();
        let count = self.forward_count(view.scope);
        let label = if count == 0 {
            t!("ports.title")
        } else {
            t!("ports.title_count", count = count)
        };
        Button::new("collapsed-ports")
            .debug_selector(|| "collapsed-ports".into())
            .ghost()
            .small()
            .icon(Icon::new(CondrIconName::ArrowLeftRight))
            .selected(matches!(view.page, ContentPage::Ports(_)))
            .tooltip_with_action(label.clone(), &TogglePorts, Some(SHORTCUT_CONTEXT))
            .accessibility_label(label)
            .on_click(move |_, window, cx| {
                let _ = owner.update(cx, |this, cx| this.toggle_ports(window, cx));
            })
            .into_any_element()
    }
}

/// One number per forward for element ids: the Device in the high bits, the port below.
fn forward_id(key: ConnectionKey, remote: u16) -> u64 {
    key << 16 | u64::from(remote)
}

// For tests and the offscreen screenshots, which build on macOS alone.
#[cfg(any(test, all(feature = "test-support", target_os = "macos")))]
impl Condr {
    /// Types into Forward a Port's dialog as a person would, for tests.
    pub(super) fn fill_ports_form(
        &mut self,
        port: &str,
        local: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let form = self.ports_form.as_ref().expect("Forward a Port is open");
        form.port
            .update(cx, |input, cx| input.set_value(port.to_owned(), window, cx));
        form.local.update(cx, |input, cx| {
            input.set_value(local.to_owned(), window, cx)
        });
    }

    #[cfg(test)]
    pub(super) fn ports_form_error(&self) -> Option<String> {
        self.ports_form
            .as_ref()
            .and_then(|form| Some(form.error.as_ref()?.message().to_owned()))
    }

    /// The Device Forward a Port's dialog forwards from, while it is open.
    #[cfg(test)]
    pub(super) fn ports_form_device(&self) -> Option<ConnectionKey> {
        self.ports_form.as_ref().map(|form| form.device)
    }

    /// Stop under a card's ⋯, whose menu items carry no selector.
    #[cfg(test)]
    pub(super) fn stop_forward_now(
        &mut self,
        key: ConnectionKey,
        remote: u16,
        cx: &mut Context<Self>,
    ) {
        self.stop_forward(key, remote, cx);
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
