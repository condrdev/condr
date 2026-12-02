mod appearance;
mod qr;
mod repositories;
mod server;
mod shortcuts;
mod text_field;

use super::*;
use gpui_kit::component::kbd::Kbd;
use rust_i18n::t;
use shortcuts::shortcuts_page;
use std::borrow::Cow;

pub(super) use appearance::*;
pub(super) use repositories::*;
pub(super) use server::*;
pub(super) use text_field::*;

// Sized in rems so the window zooms with the base font, resolved against the main
// window's rem size when it opens.
const SETTINGS_WINDOW_WIDTH: Rems = rems(54.);
const SETTINGS_WINDOW_HEIGHT: Rems = rems(34.);
/// The page list on the left; two short page names need less than the default.
const SETTINGS_SIDEBAR_WIDTH: Pixels = px(200.);
// Wide enough for the page sidebar plus a label beside the Colors select.
const SETTINGS_WINDOW_MIN_WIDTH: Rems = rems(40.);
const SETTINGS_WINDOW_MIN_HEIGHT: Rems = rems(20.);

/// Centered over the main window and kept inside that window's display, minus the
/// taskbar or Dock: a main window on a secondary screen gets its Settings there, and
/// a small screen gets a smaller Settings window rather than one hanging off the edge.
fn settings_window_bounds(window: &Window, size: Size<Pixels>, cx: &App) -> Bounds<Pixels> {
    let main = window.bounds();
    let screen = window.display(cx).map(|display| display.visible_bounds());
    let size = match &screen {
        Some(screen) => gpui_kit::size(
            size.width.min(screen.size.width),
            size.height.min(screen.size.height),
        ),
        None => size,
    };
    let mut origin = point(
        main.origin.x + (main.size.width - size.width) / 2.,
        main.origin.y + (main.size.height - size.height) / 2.,
    );
    if let Some(screen) = screen {
        origin.x = origin.x.min(screen.right() - size.width).max(screen.left());
        origin.y = origin
            .y
            .min(screen.bottom() - size.height)
            .max(screen.top());
    }
    Bounds::new(origin, size)
}

impl Condr {
    /// Settings opens in its own window, as Zed does, so it can be moved aside while
    /// the real Panes behind it show every change live. A second open re-activates it.
    pub(super) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(existing) = self.settings_window
            && existing
                .update(cx, |_, window, _| window.activate_window())
                .is_ok()
        {
            return;
        }
        let rem = window.rem_size();
        let window_size = size(
            SETTINGS_WINDOW_WIDTH.to_pixels(rem),
            SETTINGS_WINDOW_HEIGHT.to_pixels(rem),
        );
        let min_size = size(
            SETTINGS_WINDOW_MIN_WIDTH.to_pixels(rem),
            SETTINGS_WINDOW_MIN_HEIGHT.to_pixels(rem),
        );
        let bounds = settings_window_bounds(window, window_size, cx);
        // The bounds are in this display's coordinates; without the id, Windows
        // would place them on the primary monitor.
        let display_id = window.display(cx).map(|display| display.id());
        let main_window = self.main_window();
        let owner = cx.weak_entity();
        // Opening a window needs the App without this entity on the stack.
        cx.defer(move |cx| {
            let options = WindowOptions {
                display_id,
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(min_size),
                ..crate::assets::window_options()
            };
            let view_owner = owner.clone();
            let opened = cx.open_window(options, |window, cx| {
                window.set_window_title(&t!("settings.window_title"));
                let view = cx.new(|cx| SettingsWindow::new(view_owner.clone(), window, cx));
                view.read(cx).focus_handle.clone().focus(window, cx);
                let _ =
                    view_owner.update(cx, |this, _| this.settings_view = Some(view.downgrade()));
                cx.new(|cx| Root::new(view, window, cx))
            });
            let _ = owner.update(cx, |this, cx| match opened {
                Ok(handle) => {
                    this.settings_window = Some(handle);
                    // The window opened on the update; the dot has done its job.
                    this.updates.mark_seen();
                    // Closing the main window closes Settings too; otherwise it would
                    // keep the process alive with nothing left to configure.
                    this._settings_window_closed = Some(cx.on_window_closed(move |cx, _| {
                        if !cx.windows().contains(&main_window) {
                            let _ = handle.update(cx, |_, window, _| window.remove_window());
                        }
                    }));
                }
                Err(error) => this.report_error(t!("settings.open_failed", error = error), cx),
            });
        });
    }
}

/// The Settings window owns drafts, submission feedback and widget state. Applied
/// preferences and Server reports live on `Condr`.
pub(super) struct SettingsWindow {
    owner: WeakEntity<Condr>,
    focus_handle: FocusHandle,
    pub(super) dark_color_scheme: Entity<ColorSchemeSelect>,
    pub(super) light_color_scheme: Entity<ColorSchemeSelect>,
    /// The Preview Pane's theme, the same kind of Select.
    pub(super) code_theme: Entity<ColorSchemeSelect>,
    /// The font as last committed from this window. `Condr` only ever holds the
    /// normalized form, so a half-edited value never reaches the theme or the config
    /// file, and reopening Settings starts from what is actually in use.
    pub(super) font_draft: TerminalFont,
    /// Which Device the window shows; starts at this machine (ADR 0038).
    pub(super) selected_server: ConnectionKey,
    /// The free-text fields; see `TextField` for how they commit.
    pub(super) font_family: TextField,
    pub(super) shell: TextField,
    pub(super) listen: TextField,
    pub(super) proxy_url: TextField,
    /// The field whose value just went out, for the "Saved" hint beside it.
    pub(super) saved: Option<TextFieldId>,
    _saved_clear: Option<Task<()>>,
    /// The Listen draft is not a `host:port`; shown beside the field until it is.
    pub(super) listen_refused: bool,
    /// Why the Proxy URL draft is not one, beside the field until it is.
    pub(super) proxy_url_refused: Option<SharedString>,
    /// The host of the selected Device's TCP invite, as picked or typed (ADR 0040). The
    /// invite keeps it; this only edits it.
    pub(super) invite_host: Entity<InputState>,
    /// The pairing code holds the TCP link rather than the Peer-to-peer one; asked only
    /// when a Device offers both.
    pub(super) invite_tcp: bool,
    /// The selected Device's connection the Server pages last asked about: a Settings
    /// window opened before it connected, or that saw it reconnect, asks again.
    asked: Option<(ConnectionKey, u64)>,
    /// The Copy button says "Copied" for a moment after a click.
    pub(super) invite_copied: bool,
    pub(super) _invite_copied_reset: Option<Task<()>>,
    /// The page a Device's pages open on when first drawn; Kit keeps the selection from
    /// then on. Tests point it at a page they need to see.
    pub(super) initial_page: SelectIndex,
    /// The window opened while the sidebar's dot showed a newer build: this machine's
    /// pages first draw About's Updates group, where the dot was pointing.
    open_on_update: bool,
    /// The Device picker at the top. Its items mirror `server_keys` by index, refreshed
    /// on render when the connection list changes.
    server_select: Entity<ServerSelect>,
    server_keys: Vec<ConnectionKey>,
    server_labels: Vec<SharedString>,
    /// The Licenses page text, in a read-only editor because it is far too long
    /// for a plain text element.
    licenses: Entity<EditorState>,
    /// Whether this machine's Server starts at login (ADR 0057), as last read from its
    /// login item; read again once the switch has changed it.
    pub(super) autostart: bool,
    /// Re-asks the selected Server for its `Status` while this window is open, so uptime
    /// and recent errors on the General page stay current. Dropped with the window.
    _status_refresh: Task<()>,
    /// The shortcut whose row waits for a key to add (ADR 0063).
    pub(super) recording: Option<usize>,
    /// Why the last key pressed for that row was refused, shown under it.
    pub(super) refusal: Option<(usize, SharedString)>,
    /// Takes keys before any binding while a row records.
    _recorder: Subscription,
    /// Each repository's fields on the Repositories page, by Device and the Workspace
    /// asked about (ADR 0086).
    pub(super) repository_forms: HashMap<(ConnectionKey, WorkspaceId), RepositoryForm>,
    /// The repository whose group the Repositories page opens on, and how many times one
    /// was asked for, which makes the page open there again.
    pub(super) reveal: Option<WorkspaceId>,
    pub(super) reveal_generation: u64,
}

/// How often the General page's health figures are refreshed while Settings is open.
const STATUS_REFRESH: Duration = Duration::from_secs(5);
/// How often they are while a pairing code shows.
const PAIRING_REFRESH: Duration = Duration::from_secs(1);

pub(super) type ServerSelect = SelectState<SearchableVec<SharedString>>;

/// Connection keys and labels in sidebar order, for the Server picker.
/// The picker identifies a Server by its label, so two Servers sharing a name get the
/// endpoint appended to stay distinguishable.
fn server_choices(owner: &WeakEntity<Condr>, cx: &App) -> (Vec<ConnectionKey>, Vec<SharedString>) {
    owner
        .upgrade()
        .map(|owner| {
            let connections = &owner.read(cx).connections;
            connections
                .iter()
                .map(|connection| {
                    let duplicated = connections
                        .iter()
                        .filter(|other| other.label == connection.label)
                        .count()
                        > 1;
                    let label = if duplicated {
                        format!("{} ({})", connection.label, connection.endpoint)
                    } else {
                        connection.label.clone()
                    };
                    (connection.key, SharedString::from(label))
                })
                .unzip()
        })
        .unwrap_or_default()
}

/// Generated by `cargo xtask licenses`; rerun it after adding assets or crates.
const LICENSES: &str = include_str!("../../assets/licenses.md");

impl SettingsWindow {
    fn new(owner: WeakEntity<Condr>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let open_on_update = owner
            .upgrade()
            .is_some_and(|owner| owner.read(cx).updates.pending());
        let [dark_color_scheme, light_color_scheme] =
            [ThemeMode::Dark, ThemeMode::Light].map(|mode| {
                let current = owner
                    .upgrade()
                    .map(|owner| owner.read(cx).color_scheme(mode).clone())
                    .unwrap_or_default();
                let names = crate::color_scheme::names_of(!mode.is_dark());
                let select = scheme_select(names, &current, window, cx);
                cx.subscribe(
                    &select,
                    move |this, _, event: &SelectEvent<SearchableVec<SharedString>>, cx| {
                        let SelectEvent::Confirm(Some(label)) = event else {
                            return;
                        };
                        let name = color_scheme_name(label);
                        let _ = this
                            .owner
                            .update(cx, |owner, cx| owner.set_color_scheme(mode, name, cx));
                    },
                )
                .detach();
                select
            });
        let current = selected_code_theme(cx);
        let code_theme = scheme_select(crate::app::syntax::theme_names(), &current, window, cx);
        cx.subscribe(
            &code_theme,
            |this, _, event: &SelectEvent<SearchableVec<SharedString>>, cx| {
                if let SelectEvent::Confirm(Some(label)) = event {
                    select_code_theme(&this.owner, color_scheme_name(label), cx);
                }
            },
        )
        .detach();
        let licenses = cx.new(|cx| {
            EditorState::new(window, cx)
                .default_value(LICENSES)
                .soft_wrap(false)
                .line_number(false)
                // License texts are indented prose, not code: no guides, no fold gutter.
                .indent_guides(false)
                .folding(false)
                .searchable(true)
        });
        let font_draft = owner
            .upgrade()
            .map(|owner| owner.read(cx).terminal_font.clone())
            .unwrap_or_default();
        // This machine has the most pages, and the About page the update dot points at.
        let selected_server = owner
            .upgrade()
            .map(|owner| {
                let owner = owner.read(cx);
                owner
                    .connections
                    .iter()
                    .find(|c| matches!(c.endpoint, Endpoint::Local(_)))
                    .map_or(owner.active_connection, |c| c.key)
            })
            .unwrap_or_default();
        let font_family = Self::text_field(
            TextFieldId::FontFamily,
            font_draft.family.clone(),
            window,
            cx,
        );
        let shell = Self::text_field(
            TextFieldId::Shell,
            connection_shell(&owner, selected_server, cx),
            window,
            cx,
        );
        let listen = Self::text_field(
            TextFieldId::Listen,
            connection_listen(&owner, selected_server, cx),
            window,
            cx,
        );
        let proxy_url = Self::text_field(
            TextFieldId::ProxyUrl,
            connection_proxy_url(&owner, selected_server, cx),
            window,
            cx,
        );
        let invite_host = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("settings.pair.host_placeholder"))
        });
        cx.subscribe(&invite_host, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let key = this.selected_server;
                let host = input.read(cx).value().to_string();
                let _ = this.owner.update(cx, |owner, cx| {
                    if owner.set_invite_host(key, host) {
                        cx.notify();
                    }
                });
            }
        })
        .detach();
        // Connection status and admin replies live on `Condr`; the Server pages show them.
        if let Some(owner) = owner.upgrade() {
            cx.observe(&owner, |_, _, cx| cx.notify()).detach();
        }
        let _ = owner.update(cx, |owner, _| {
            // A pairing reported in an earlier Settings window is old news.
            for connection in &mut owner.connections {
                connection.just_paired = None;
            }
        });
        let (server_keys, server_labels) = server_choices(&owner, cx);
        let selected = server_keys
            .iter()
            .position(|key| *key == selected_server)
            .map(IndexPath::new);
        let server_select = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(server_labels.clone()),
                selected,
                window,
                cx,
            )
        });
        cx.subscribe(
            &server_select,
            |this, _, event: &SelectEvent<SearchableVec<SharedString>>, cx| {
                let SelectEvent::Confirm(Some(label)) = event else {
                    return;
                };
                // ponytail: first label match; two Servers with one name pick the first.
                if let Some(key) = this
                    .server_labels
                    .iter()
                    .position(|candidate| candidate == label)
                    .and_then(|index| this.server_keys.get(index).copied())
                {
                    this.select_server(key, cx);
                }
            },
        )
        .detach();
        Self {
            owner,
            focus_handle: cx.focus_handle(),
            dark_color_scheme,
            light_color_scheme,
            code_theme,
            font_draft,
            selected_server,
            font_family,
            shell,
            listen,
            proxy_url,
            invite_host,
            invite_tcp: false,
            asked: None,
            invite_copied: false,
            _invite_copied_reset: None,
            saved: None,
            _saved_clear: None,
            listen_refused: false,
            proxy_url_refused: None,
            initial_page: SelectIndex::default(),
            open_on_update,
            server_select,
            server_keys,
            server_labels,
            licenses,
            autostart: server::autostart_registered(),
            recording: None,
            refusal: None,
            _recorder: shortcuts::key_recorder(window, cx),
            repository_forms: HashMap::new(),
            reveal: None,
            reveal_generation: 0,
            _status_refresh: cx.spawn(async move |this, cx| {
                loop {
                    // Every second while a code shows: its countdown ticks, and a device
                    // that pairs with it is noticed at once.
                    let showing = this
                        .update(cx, |this, cx| {
                            this.selected_connection(cx, |c| c.invite.is_some())
                                .unwrap_or(false)
                        })
                        .unwrap_or(false);
                    cx.background_executor()
                        .timer(if showing {
                            PAIRING_REFRESH
                        } else {
                            STATUS_REFRESH
                        })
                        .await;
                    let refreshed = this.update(cx, |this, cx| {
                        let key = this.selected_server;
                        let _ = this.owner.update(cx, |owner, _| {
                            owner.server_admin(key, ServerAdminCommand::Status)
                        });
                    });
                    if refreshed.is_err() {
                        break;
                    }
                }
            }),
        }
    }

    /// Shows another Device and reloads its fields.
    /// Lets each Device field follow its Server's value as it arrives or changes, and
    /// asks a Device that connected since the last question for its status and hooks.
    fn follow_server_values(&mut self, cx: &mut Context<Self>) {
        let key = self.selected_server;
        let connected = self
            .selected_connection(cx, |c| {
                (c.status == ConnectionStatus::Connected).then_some(c.connect_generation)
            })
            .flatten();
        if let Some(generation) = connected
            && self.asked != Some((key, generation))
        {
            self.asked = Some((key, generation));
            let _ = self.owner.update(cx, |owner, _| {
                owner.request_agent_hooks(key);
                owner.request_server_admin(key);
            });
        }
        let shell = connection_shell(&self.owner, key, cx);
        let proxy_url = connection_proxy_url(&self.owner, key, cx);
        self.shell.follow(shell);
        self.proxy_url.follow(proxy_url);
        // With the listener off the Server has no address; the field keeps the last one,
        // staged for when it is switched on.
        if let Some(listen) = self.selected_connection(cx, |c| c.listen.clone()).flatten() {
            self.listen.follow(listen.into());
        }
    }

    fn select_server(&mut self, key: ConnectionKey, cx: &mut Context<Self>) {
        // Submission feedback belongs to the Device whose fields are being replaced.
        self.saved = None;
        self._saved_clear = None;
        self.selected_server = key;
        self.shell.reset(connection_shell(&self.owner, key, cx));
        self.listen.reset(connection_listen(&self.owner, key, cx));
        self.proxy_url
            .reset(connection_proxy_url(&self.owner, key, cx));
        self.listen_refused = false;
        self.proxy_url_refused = None;
        // The next render asks the Device for its status and hooks.
        cx.notify();
    }

    /// Keeps the picker's items in step with the connections, which can change while
    /// Settings is open.
    fn refresh_server_choices(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (keys, labels) = server_choices(&self.owner, cx);
        if labels == self.server_labels && keys == self.server_keys {
            return;
        }
        // A removed Server falls back to the first one, shell draft included.
        if !keys.contains(&self.selected_server)
            && let Some(&first) = keys.first()
        {
            self.select_server(first, cx);
        }
        let selected = keys
            .iter()
            .position(|key| *key == self.selected_server)
            .map(IndexPath::new);
        self.server_keys = keys;
        self.server_labels = labels.clone();
        self.server_select.update(cx, |select, cx| {
            select.set_items(SearchableVec::new(labels), window, cx);
            select.set_selected_index(selected, window, cx);
        });
    }

    /// Pushes the draft to `Condr`, which normalizes and applies it.
    fn commit_font(&self, cx: &mut Context<Self>) -> bool {
        let font = self.font_draft.clone();
        self.owner
            .update(cx, move |owner, cx| owner.set_terminal_font(font, cx))
            .is_ok()
    }
}

fn licenses_page(licenses: &Entity<EditorState>) -> SettingPage {
    let licenses = licenses.clone();
    SettingPage::new(t!("settings.licenses.title"))
        .icon(IconName::BookOpen)
        .group(
            SettingGroup::new().item(
                SettingItem::render(move |_, _, cx| {
                    // Plain text: no border, background or line numbers. It stays an
                    // Editor only because a 900 KB text needs virtualized rendering.
                    // Prose, not code: the UI font rather than the terminal font.
                    Editor::new(&licenses)
                        .readonly(true)
                        .appearance(false)
                        .bordered(false)
                        .font_family(cx.theme().font_family.clone())
                        .text_size(cx.theme().font_size)
                        .h(rems(26.))
                })
                // Settings search only matches custom items by keyword.
                .keywords([
                    "licenses",
                    "license",
                    "third-party",
                    "open source",
                    "notices",
                    "attribution",
                ]),
            ),
        )
}

impl Render for SettingsWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.take_repository_reveal(cx);
        self.refresh_server_choices(window, cx);
        self.follow_server_values(cx);
        let settings = cx.entity();
        let (local, connected) = self
            .selected_connection(cx, |c| {
                (
                    matches!(c.endpoint, Endpoint::Local(_)),
                    c.status == ConnectionStatus::Connected,
                )
            })
            .unwrap_or((true, false));
        // Pages by topic, whichever process reads them (ADR 0038): every connected Device
        // opens on General, this machine adds the GUI's pages around the other Device
        // pages, and a Device that is not connected has no Device pages.
        let mut pages = Vec::new();
        if connected {
            pages.push(server_general_page(self, &settings, cx));
        }
        if local {
            pages.extend([
                appearance_page(
                    &self.owner,
                    &settings,
                    &self.dark_color_scheme,
                    &self.light_color_scheme,
                    &self.code_theme,
                ),
                notifications_page(&self.owner),
                power_page(&self.owner),
                shortcuts_page(&self.owner, &settings, cx),
            ]);
        }
        if connected {
            pages.extend([
                network_page(self, &settings, cx),
                server_clients_page(self, &settings, cx),
                agents_page(&settings, self.connection_hooks(cx)),
            ]);
        }
        let mut revealed = None;
        if connected && let Some((page, group)) = repositories_page(self, &settings, window, cx) {
            if let Some(group_ix) = group {
                revealed = Some(SelectIndex {
                    page_ix: pages.len(),
                    group_ix: Some(group_ix),
                });
            }
            pages.push(page);
        }
        if local {
            pages.extend([
                developer_page(&self.owner),
                licenses_page(&self.licenses),
                about_page(&self.owner, self.open_on_update, cx),
            ]);
        }
        let initial = if let Some(revealed) = revealed {
            revealed
        } else if local && self.open_on_update {
            // About is the last page and Updates its second group.
            SelectIndex {
                page_ix: pages.len() - 1,
                group_ix: Some(1),
            }
        } else {
            self.initial_page
        };
        let content = if pages.is_empty() {
            div()
                .debug_selector(|| "settings-device-offline".into())
                .p_4()
                .text_sm()
                .text_color(cx.theme().muted_foreground)
                .child(t!("settings.device_offline"))
                .into_any_element()
        } else {
            // Kit keeps the selection per id, so each Device, connected or not, and each
            // initial page keeps its own.
            Settings::new(SharedString::from(format!(
                "condr-settings-{}-{connected}-{}-{}",
                self.selected_server, initial.page_ix, self.reveal_generation
            )))
            .sidebar_width(SETTINGS_SIDEBAR_WIDTH)
            .with_group_variant(gpui_kit::component::group_box::GroupBoxVariant::Outline)
            .default_selected_index(initial)
            // Kit draws the page title at body size, level with the group titles.
            .pages(pages.into_iter().map(|page| {
                page.header_style(&StyleRefinement::default().text_lg().font_semibold())
            }))
            .into_any_element()
        };
        let header = server_header(self, &self.server_select, cx);
        // The dialog layer sits beside the page, not inside it, so Escape in a dialog
        // closes the dialog and not the window.
        div().size_full().relative().child(
            v_flex()
                .id("condr-settings-window")
                .debug_selector(|| "settings-content".into())
                .key_context(SETTINGS_CONTEXT)
                .track_focus(&self.focus_handle)
                .on_action(
                    cx.listener(|this, _: &SaveRepositories, _, cx| this.save_repositories(cx)),
                )
                .size_full()
                .bg(cx.theme().background)
                .text_color(cx.theme().foreground)
                .on_key_down(|event, window, _| {
                    if event.keystroke.key == "escape" {
                        window.remove_window();
                    }
                })
                .child(title_bar(t!("settings.window_title"), cx))
                .child(header)
                .child(div().flex_1().min_h_0().child(content)),
        )
    }
}

/// A switch bound to one of Condr's own settings; without the main window it shows
/// `default`.
fn condr_switch(
    owner: &WeakEntity<Condr>,
    default: bool,
    get: fn(&Condr) -> bool,
    set: fn(&mut Condr, bool, &mut Context<Condr>),
) -> SettingField<bool> {
    let (value_owner, set_owner) = (owner.clone(), owner.clone());
    SettingField::switch(
        move |cx| {
            value_owner
                .upgrade()
                .map_or(default, |owner| get(owner.read(cx)))
        },
        move |enabled, cx| {
            let _ = set_owner.update(cx, |owner, cx| set(owner, enabled, cx));
        },
    )
    .default_value(default)
}

/// A setting whose control is a small outlined button, made anew on every render.
fn button_field(button: impl Fn() -> Button + 'static) -> SettingField<SharedString> {
    SettingField::render(move |_, _, _| button().small().outline())
}

fn notifications_page(owner: &WeakEntity<Condr>) -> SettingPage {
    let test_owner = owner.clone();
    SettingPage::new(t!("settings.notifications.title"))
        .icon(IconName::Bell)
        .group(
            SettingGroup::new()
                .item(
                    SettingItem::new(
                        t!("settings.notifications.enable"),
                        condr_switch(
                            owner,
                            true,
                            |condr| condr.notifications,
                            |condr, enabled, cx| condr.set_notifications(enabled, cx),
                        ),
                    )
                    .description(t!("settings.notifications.enable_description").to_string()),
                )
                .item(SettingItem::new(
                    t!("settings.notifications.test"),
                    button_field(move || {
                        let owner = test_owner.clone();
                        Button::new("send-test-notification")
                            .debug_selector(|| "send-test-notification".into())
                            .label(t!("settings.notifications.send"))
                            .on_click(move |_, _, cx| {
                                let _ =
                                    owner.update(cx, |owner, cx| owner.send_test_notification(cx));
                            })
                    }),
                )),
        )
}

fn power_page(owner: &WeakEntity<Condr>) -> SettingPage {
    SettingPage::new(t!("settings.power.title"))
        .icon(IconName::BatteryCharging)
        .group(
            SettingGroup::new().item(
                SettingItem::new(
                    t!("power.keep_awake"),
                    condr_switch(
                        owner,
                        false,
                        |condr| condr.keep_awake,
                        |condr, enabled, cx| condr.set_keep_awake(enabled, cx),
                    ),
                )
                .description(t!("settings.power.keep_awake_description").to_string()),
            ),
        )
}

fn developer_page(owner: &WeakEntity<Condr>) -> SettingPage {
    SettingPage::new(t!("settings.developer.title"))
        .icon(IconName::Inspector)
        .group(
            SettingGroup::new()
                .title(t!("settings.developer.diagnostics"))
                .item(
                    SettingItem::new(
                        t!("settings.developer.fps_monitor"),
                        condr_switch(
                            owner,
                            false,
                            |condr| condr.fps_monitor,
                            |condr, enabled, cx| condr.set_fps_monitor(enabled, cx),
                        ),
                    )
                    .description(t!("settings.developer.fps_monitor_description").to_string()),
                ),
        )
        .group(
            SettingGroup::new()
                .title(t!("settings.developer.locations"))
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
fn location_row(
    owner: &WeakEntity<Condr>,
    key: &'static str,
    path: Option<PathBuf>,
) -> SettingItem {
    let label = t!(key);
    let Some(path) = path else {
        return SettingItem::new(label, SettingField::render(|_, _, _| div()))
            .description(t!("settings.developer.unavailable").to_string());
    };
    let description = SharedString::from(path.display().to_string());
    let owner = owner.clone();
    SettingItem::new(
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
                        owner
                            .spawn_launch(
                                t!("settings.developer.open_failed", location = label).into_owned(),
                                move || open_in::reveal(&path),
                                cx,
                            )
                            .detach()
                    });
                })
        }),
    )
    .description(description)
    .keywords(["directory", "folder", "path"])
}

/// Built on every render like the other pages, so a found update or a changed channel
/// shows as soon as the owner notifies. `open_on_update` unfolds its Updates entry in
/// the page list, where the window's first draw selects it.
fn about_page(owner: &WeakEntity<Condr>, open_on_update: bool, cx: &App) -> SettingPage {
    let link_row =
        |label: Cow<'static, str>, id: &'static str, button: SharedString, url: &'static str| {
            SettingItem::new(
                label,
                button_field(move || {
                    Button::new(SharedString::from(format!("about-{id}")))
                        .label(button.clone())
                        .on_click(move |_, _, cx| cx.open_url(url))
                }),
            )
            .description(url)
        };
    SettingPage::new(t!("settings.about.title"))
        .icon(IconName::Info)
        .default_open(open_on_update)
        .group(
            SettingGroup::new()
                .item(
                    SettingItem::render(|_, _, cx| {
                        h_flex()
                            .gap_3()
                            .items_center()
                            .child(img(APP_LOGO).size_8())
                            .child(
                                v_flex().child(condr_core::APP_NAME).child(
                                    div()
                                        .text_sm()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(t!(
                                            "settings.about.version",
                                            version = condr_core::build_identity()
                                        )),
                                ),
                            )
                    })
                    .keywords(["about", "version"]),
                )
                .item(
                    link_row(
                        t!("settings.about.source_code"),
                        "GitHub",
                        "GitHub".into(),
                        REPOSITORY_URL,
                    )
                    .keywords(["github", "repository"]),
                )
                .item(
                    link_row(
                        t!("settings.about.documentation"),
                        "Docs",
                        t!("settings.about.docs").into(),
                        DOCS_URL,
                    )
                    .keywords(["docs", "website", "help"]),
                ),
        )
        .group(updates_group(owner, cx))
}

/// The update check: the newer build it found, if any, its switch, its channel and the
/// Check button (ADR 0029).
fn updates_group(owner: &WeakEntity<Condr>, cx: &App) -> SettingGroup {
    let (state, checking) = owner
        .upgrade()
        .map(|owner| {
            let owner = owner.read(cx);
            (owner.updates.state().clone(), owner.updates.checking())
        })
        .unwrap_or_default();
    let selected_owner = owner.clone();
    let select_owner = owner.clone();
    let check_now_owner = owner.clone();
    let options = UpdateChannel::ALL
        .map(|channel| (channel.as_str().into(), channel.label().into()))
        .to_vec();
    let check_now_status = match &state {
        UpdateState::UpToDate => t!("settings.updates.up_to_date"),
        UpdateState::Unknown | UpdateState::Available(_) => t!("settings.updates.look_now"),
    };
    let available = match state {
        UpdateState::Available(update) => Some(update),
        UpdateState::Unknown | UpdateState::UpToDate => None,
    };
    SettingGroup::new()
        .title(t!("settings.updates.title"))
        .items(available.map(|update| {
            let url = update.url.clone();
            SettingItem::new(
                t!("settings.updates.available", name = update.name),
                button_field(move || {
                    let url = url.clone();
                    Button::new("about-view-update")
                        .debug_selector(|| "about-view-update".into())
                        .label(t!("settings.updates.view"))
                        .on_click(move |_, _, cx| cx.open_url(&url))
                }),
            )
            .description(update.url)
            .keywords(["update", "release", "download"])
        }))
        .item(
            SettingItem::new(
                t!("settings.updates.automatic"),
                condr_switch(
                    owner,
                    true,
                    |condr| condr.updates.automatic(),
                    |condr, enabled, cx| condr.set_auto_check_updates(enabled, cx),
                ),
            )
            .description(t!("settings.updates.automatic_description").to_string())
            .keywords(["update", "version"]),
        )
        .item(
            SettingItem::new(
                t!("settings.updates.channel"),
                SettingField::dropdown(
                    options,
                    move |cx| {
                        selected_owner
                            .upgrade()
                            .map_or_else(UpdateChannel::of_this_build, |owner| {
                                owner.read(cx).updates.channel()
                            })
                            .as_str()
                            .into()
                    },
                    move |value: SharedString, cx| {
                        let channel = UpdateChannel::from_str(&value);
                        let _ = select_owner
                            .update(cx, |owner, cx| owner.set_update_channel(channel, cx));
                    },
                )
                .default_value(UpdateChannel::of_this_build().as_str()),
            )
            .description(t!("settings.updates.channel_description").to_string())
            .keywords(["update", "nightly", "stable", "version"]),
        )
        .item(
            SettingItem::new(
                t!("settings.updates.check_now"),
                button_field(move || {
                    let owner = check_now_owner.clone();
                    Button::new("about-check-updates")
                        .debug_selector(|| "about-check-updates".into())
                        .label(t!("settings.updates.check"))
                        .loading(checking)
                        .on_click(move |_, _, cx| {
                            let _ = owner.update(cx, |owner, cx| owner.check_for_updates_now(cx));
                        })
                }),
            )
            .description(check_now_status.to_string())
            .keywords(["update", "version"]),
        )
}

impl SettingsWindow {
    /// The hooks rows for the selected Server, and why the last request failed if it
    /// did. Read from `self`: this runs inside render, where the entity cannot be read
    /// through its handle.
    fn connection_hooks(&self, cx: &App) -> (Vec<HooksReport>, Option<String>) {
        self.selected_connection(cx, |connection| {
            (connection.hooks.clone(), connection.hooks_error.clone())
        })
        .unwrap_or_default()
    }
}

/// A searchable Select over Default and `names`, open on `current` (empty for Default).
fn scheme_select<'a>(
    names: impl Iterator<Item = &'a str>,
    current: &SharedString,
    window: &mut Window,
    cx: &mut Context<SettingsWindow>,
) -> Entity<ColorSchemeSelect> {
    let labels = std::iter::once(default_color_scheme_label())
        .chain(names.map(|name| SharedString::from(name.to_owned())))
        .collect::<Vec<SharedString>>();
    let selected = labels
        .iter()
        .position(|label| color_scheme_name(label) == *current)
        .map(IndexPath::new);
    cx.new(|cx| SelectState::new(SearchableVec::new(labels), selected, window, cx).searchable(true))
}

#[cfg(test)]
mod tests {
    // Not `use super::*`: it would glob in `gpui_kit::test` and shadow the built-in attribute.
    #[cfg(feature = "test-support")]
    use gpui_kit::component::ActiveTheme as _;

    use super::{Appearance, TerminalFont};
    #[cfg(feature = "test-support")]
    use super::{apply_appearance, apply_terminal_font};

    #[test]
    fn appearance_round_trips_through_its_stored_name() {
        for appearance in Appearance::ALL {
            assert_eq!(Appearance::from_str(appearance.as_str()), appearance);
        }
    }

    #[test]
    fn unknown_appearance_names_take_the_default_dark() {
        assert_eq!(Appearance::from_str("solarized"), Appearance::Dark);
        assert_eq!(Appearance::from_str(""), Appearance::Dark);
    }

    #[test]
    fn terminal_font_size_stays_within_bounds() {
        assert_eq!(TerminalFont::clamp_size(1.), TerminalFont::MIN_SIZE);
        assert_eq!(TerminalFont::clamp_size(500.), TerminalFont::MAX_SIZE);
        assert_eq!(TerminalFont::clamp_size(14.), 14.);
        assert_eq!(TerminalFont::clamp_size(13.5), 14.);
        assert_eq!(
            TerminalFont::clamp_size(f32::NAN),
            TerminalFont::default().size
        );

        // Typed values stay as typed; only the normalized copy is corrected.
        let typed = TerminalFont {
            family: "  ".into(),
            size: 1.,
        };
        let normalized = typed.normalized();
        assert_eq!(normalized.family, TerminalFont::default().family);
        assert_eq!(normalized.size, TerminalFont::MIN_SIZE);
        assert_eq!(typed.family.as_ref(), "  ");
    }

    #[cfg(feature = "test-support")]
    #[gpui_kit::test]
    fn the_terminal_font_survives_an_appearance_change(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            let font = TerminalFont {
                family: "Cascadia Mono".into(),
                size: 17.,
            };
            apply_terminal_font(&font, cx);
            apply_appearance(Appearance::Dark, None, cx);
            apply_appearance(Appearance::Light, None, cx);
            assert_eq!(cx.theme().mono_font_family.as_ref(), "Cascadia Mono");
            assert_eq!(cx.theme().mono_font_size, gpui_kit::px(17.));
        });
    }

    /// The Terminal rows list the keys the terminal itself takes for copy and paste.
    #[test]
    fn the_terminal_rows_list_keys_the_terminal_takes() {
        use crate::app::{TerminalClipboardShortcut, terminal_clipboard_shortcut};
        let stroke = crate::app::tests::keystroke;
        for key in super::shortcuts::TERMINAL_COPY_KEYS {
            assert_eq!(
                terminal_clipboard_shortcut(&stroke(key), true),
                Some(TerminalClipboardShortcut::Copy),
                "{key}"
            );
        }
        for key in super::shortcuts::TERMINAL_PASTE_KEYS {
            assert_eq!(
                terminal_clipboard_shortcut(&stroke(key), false),
                Some(TerminalClipboardShortcut::Paste),
                "{key}"
            );
        }
    }

    /// Every default reaches the keymap, so a row that has one shows it.
    #[cfg(feature = "test-support")]
    #[gpui_kit::test]
    fn every_default_shortcut_has_a_binding_on_this_platform(cx: &mut gpui_kit::TestAppContext) {
        cx.update(super::super::startup::bind_keys);
        let window = cx.add_empty_window();
        window.update(|window, _| {
            for shortcut in
                crate::app::keymap::all().filter(|shortcut| !shortcut.defaults.is_empty())
            {
                assert!(
                    gpui_kit::component::kbd::Kbd::binding_for_action(
                        shortcut.action,
                        Some(crate::app::keymap::SHORTCUT_CONTEXT),
                        window
                    )
                    .is_some(),
                    "{} has no binding",
                    shortcut.label
                );
            }
        });
    }

    #[cfg(feature = "test-support")]
    #[gpui_kit::test]
    fn applying_an_appearance_pins_the_theme_mode(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);

            apply_appearance(Appearance::Dark, None, cx);
            assert!(cx.theme().is_dark());

            apply_appearance(Appearance::Light, None, cx);
            assert!(!cx.theme().is_dark());
        });
    }
}
