mod client;
mod device;
mod nav;
pub(in crate::app) mod qr;
mod row;
mod search;
mod text_field;

use super::device_details::DETAILS_REFRESH;
use super::*;
use crate::i18n::{Message, message};
use crate::widgets::choice::{Choice, ChoiceStyle, open_choice};
use condr_core::agent_skill::{SkillAction, SkillReport};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use rust_i18n::t;
use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;

pub(super) use client::*;
pub(super) use device::*;
pub(super) use nav::*;
pub(super) use row::*;
pub(super) use search::*;
pub(super) use text_field::*;

actions!(settings, [CloseSettings]);

/// The key context of Settings, where Escape leaves it and Cmd/Ctrl+S saves the edited
/// repositories.
pub(in crate::app) const SETTINGS_CONTEXT: &str = "CondrSettings";

/// The widest the page's column grows, centred in what the navigation leaves.
const SETTINGS_PAGE_MAX_WIDTH: Rems = rems(52.);

impl Condr {
    /// Cmd/Ctrl+, and the Settings button: Settings, or back from it when the main window
    /// shows it and asks.
    pub(super) fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_main(window) && self.main_view().page == ContentPage::Settings {
            self.close_settings(window, cx);
        } else {
            self.open_settings_at(None, window, cx);
        }
    }

    /// Shows Settings over the whole main window, from whichever window asked, and
    /// activates it (ADR 0089); `target`, or About's update row while the update dot shows,
    /// or the first page. Settings already showing goes to `target` in place.
    pub(in crate::app) fn open_settings_at(
        &mut self,
        target: Option<SettingsTarget>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.main_view().page == ContentPage::Settings
            && let Some(view) = self.settings.clone()
        {
            // Going to another Device's repository reads `Condr`, which is on the stack.
            if let Some(target) = target {
                cx.defer(move |cx| view.update(cx, |view, cx| view.go_to(target, cx)));
            }
            if !self.is_main(window) {
                let main = self.main_window();
                self.activate_window(main, cx);
            }
            return;
        }
        let target = target.unwrap_or(if self.updates.pending() {
            SettingsTarget::Setting(SettingsPageId::About, SettingPlace::update_status())
        } else {
            SettingsTarget::Page(SettingsPageId::APP[0])
        });
        // The view reads `Condr` as it is made, so it is made with neither on the stack:
        // inside the main window's update, which leases its root, not this entity.
        let handle = self.main_window();
        let owner = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| {
                let view = cx.new(|cx| SettingsView::new(owner.clone(), window, cx));
                view.update(cx, |view, cx| view.go_to(target, cx));
                let _ = owner.update(cx, |this, cx| this.show_settings(view, window, cx));
                window.activate_window();
            });
        });
    }

    fn show_settings(
        &mut self,
        view: Entity<SettingsView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shown = self.main_view().page;
        if shown != ContentPage::Settings {
            self.settings_return = shown;
        }
        // In the search field, so the name of a setting can be typed at once (ADR 0108).
        let focus = view.read(cx).search.focus_handle(cx);
        self.settings = Some(view);
        // Settings opened on the update; the dot has done its job.
        self.updates.mark_seen();
        self.show_page(ContentPage::Settings, window, cx);
        // After whatever focus leaving Tasks mode deferred.
        window.defer(cx, move |window, cx| focus.focus(window, cx));
    }

    /// ← Back, Escape and Cmd/Ctrl+, again: what the main window showed before Settings.
    pub(in crate::app) fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_main(window) {
            let main = self.main_window();
            self.in_window(main, cx, |this, window, cx| this.close_settings(window, cx));
            return;
        }
        if self.main_view().page == ContentPage::Settings {
            self.show_page(self.settings_return, window, cx);
        }
    }

    pub(super) fn action_close_settings(
        &mut self,
        _: &CloseSettings,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_settings(window, cx);
    }

    /// Whether Settings may give way to `page` now. With a repository edited it asks to
    /// save first, and shows `page` once answered (ADR 0089); otherwise it lets Settings go.
    pub(in crate::app) fn leave_settings(
        &mut self,
        page: ContentPage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(view) = self.settings.clone() else {
            return true;
        };
        if !view.read(cx).repository_edited(cx) {
            self.settings = None;
            self.settings_leave = None;
            return true;
        }
        self.ask_to_save_repository(SettingsLeave::Page(page), window, cx);
        false
    }

    /// Save, Don't Save or Cancel for the repository being edited, then `leave` (ADR 0086).
    pub(in crate::app) fn ask_to_save_repository(
        &mut self,
        leave: SettingsLeave,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Asking already, or another question is open: Settings stays until it is answered.
        if window.has_active_dialog(cx) {
            return;
        }
        open_choice(
            cx.weak_entity(),
            t!("settings.leave.title").into(),
            t!("settings.leave.description").into(),
            vec![
                Choice::<Self>::new(
                    "cancel",
                    t!("files.choice.cancel"),
                    ChoiceStyle::Plain,
                    true,
                    |_, _, _| {},
                ),
                Choice::<Self>::new(
                    "dont-save",
                    t!("files.choice.dont_save"),
                    ChoiceStyle::Plain,
                    true,
                    {
                        let leave = leave.clone();
                        move |this, window, cx| this.settings_go(leave.clone(), window, cx)
                    },
                ),
                Choice::<Self>::new(
                    "save",
                    t!("files.choice.save"),
                    ChoiceStyle::Primary,
                    true,
                    move |this, _, cx| {
                        let save = this
                            .settings
                            .as_ref()
                            .and_then(|view| view.read(cx).repository_save(cx));
                        if save.is_some_and(|save| this.send_repository_save(save)) {
                            // Goes once every answer came back saved; a refusal stays.
                            this.settings_leave = Some(leave.clone());
                        }
                    },
                ),
            ],
            window,
            cx,
        );
    }

    /// Goes where `leave` says, the edits it was asked about dropped with the editor.
    fn settings_go(&mut self, leave: SettingsLeave, window: &mut Window, cx: &mut Context<Self>) {
        match leave {
            SettingsLeave::Page(page) => {
                self.settings = None;
                self.show_page(page, window, cx);
            }
            SettingsLeave::Target(target) => {
                if let Some(view) = self.settings.clone() {
                    // Another Device's pages read `Condr`, which is on the stack.
                    cx.defer(move |cx| view.update(cx, |view, cx| view.go_to(target, cx)));
                }
            }
        }
    }

    /// Going to a place `home` draws leaves Settings when that is the main window, as
    /// going anywhere does (ADR 0089).
    pub(in crate::app) fn leave_settings_for(
        &mut self,
        home: AnyWindowHandle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if home != self.main_window() || self.main_view().page != ContentPage::Settings {
            return;
        }
        if self.is_main(window) {
            self.show_page(ContentPage::Workspace, window, cx);
        } else {
            self.in_window(home, cx, |this, window, cx| {
                this.show_page(ContentPage::Workspace, window, cx)
            });
        }
    }

    /// Every repository save Settings waited on has landed saved: it leaves as asked.
    pub(in crate::app) fn finish_settings_leave(&mut self, cx: &mut Context<Self>) {
        let waiting = self
            .connections
            .iter()
            .any(|connection| connection.repositories.saves_waiting() > 0);
        if waiting {
            return;
        }
        if let Some(leave) = self.settings_leave.take() {
            let main = self.main_window();
            self.in_window(main, cx, move |this, window, cx| {
                this.settings_go(leave, window, cx)
            });
        }
    }

    /// The title bar and the page while Settings shows: neither sidebar, no Tab strip.
    pub(super) fn render_settings(
        &self,
        view: Entity<SettingsView>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let nav_width = SETTINGS_NAV_WIDTH.to_pixels(window.rem_size());
        v_flex()
            .size_full()
            .child(settings_title_bar(nav_width, cx.weak_entity(), cx))
            .child(div().flex_1().min_h_0().child(view))
    }
}

/// Where Settings goes once the repository being edited is saved or its edits dropped:
/// another page of the main window, or another place in Settings (ADR 0086).
#[derive(Clone)]
pub(in crate::app) enum SettingsLeave {
    Page(ContentPage),
    Target(SettingsTarget),
}

/// What a Copy button on the pairing card put on the clipboard (ADR 0098).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum InviteCopy {
    Code,
    Link,
}

/// Settings while it shows over the main window (ADR 0089): the page and Device picked,
/// drafts, submission feedback and widget state. Applied preferences and Server reports
/// live on `Condr`; leaving Settings drops this.
pub(super) struct SettingsView {
    owner: WeakEntity<Condr>,
    focus_handle: FocusHandle,
    /// The search field, and which row of what it found Enter goes to (ADR 0108).
    pub(super) search: Entity<InputState>,
    pub(super) selected_result: usize,
    /// What the search found as it was last drawn, nothing without a query.
    found: Vec<Found>,
    results_scroll: ScrollHandle,
    /// The setting the search went to, marked for a while.
    mark: Option<SettingMark>,
    pub(super) dark_color_scheme: Entity<ColorSchemeSelect>,
    pub(super) light_color_scheme: Entity<ColorSchemeSelect>,
    /// The Preview Pane's theme, the same kind of Select.
    pub(super) code_theme: Entity<ColorSchemeSelect>,
    /// The fonts as last committed from this window. `Condr` only ever holds the
    /// normalized form, so a half-edited value never reaches the theme or the config
    /// file, and reopening Settings starts from what is actually in use.
    pub(super) font_drafts: Fonts,
    /// The Font dropdowns, Default first, then every family this machine has once
    /// they are listed (ADR 0101).
    pub(super) font_families: ByUse<Entity<FontSelect>>,
    /// The Device the Device section shows; this machine whenever Settings opens.
    pub(super) selected_device: ConnectionKey,
    /// The free-text fields; see `TextField` for how they commit.
    pub(super) shell: TextField,
    pub(super) listen: TextField,
    pub(super) proxy_url: TextField,
    /// The commands of `[client.file_manager]` (ADR 0110).
    pub(super) open_folders: TextField,
    pub(super) reveal_files: TextField,
    /// The field whose value just went out, for the "Saved" hint beside it.
    pub(super) saved: Option<TextFieldId>,
    _saved_clear: Option<Task<()>>,
    /// The Listen draft is not a `host:port`; shown beside the field until it is.
    pub(super) listen_refused: bool,
    /// Why the Server refused the Shell draft, beside the field until it is sent again.
    pub(super) shell_refused: Option<SharedString>,
    /// Why the Proxy URL draft is not one, beside the field until it is.
    pub(super) proxy_url_refused: Option<SharedString>,
    /// Why each of the file manager's commands cannot start, beside its field.
    pub(super) open_folders_refused: Option<SharedString>,
    pub(super) reveal_files_refused: Option<SharedString>,
    /// The host of the selected Device's TCP invite, as picked or typed (ADR 0040). The
    /// invite keeps it; this only edits it.
    pub(super) invite_host: Entity<InputState>,
    /// The pairing code holds the TCP link rather than the Peer-to-peer one; asked only
    /// when a Device offers both.
    pub(super) invite_tcp: bool,
    /// The selected Device's connection the Server pages last asked about: a Settings
    /// window opened before it connected, or that saw it reconnect, asks again.
    asked: Option<(ConnectionKey, u64)>,
    /// What a Copy button put on the clipboard, which it says for a moment after a click.
    pub(super) invite_copied: Option<InviteCopy>,
    pub(super) _invite_copied_reset: Option<Task<()>>,
    /// The page shown, and on Repositories the repository whose editor shows.
    pub(super) page: SettingsPageId,
    pub(super) repository: Option<WorkspaceId>,
    /// Whether the page scrolls to its top on its next render, as another page does.
    scroll_to_top: bool,
    scroll: ScrollHandle,
    /// The Licenses page text, in a read-only editor because it is far too long
    /// for a plain text element.
    licenses: Entity<EditorState>,
    /// Whether this machine's Server starts at login (ADR 0057), as last read from its
    /// login item; read again once the switch has changed it.
    pub(super) autostart: bool,
    /// Re-asks the selected Server for its `Status` while this window is open, so uptime
    /// and recent errors on the General page stay current. Dropped with the window.
    _status_refresh: Task<()>,
    /// Asks for the Device's details while the General page shows them (ADR 0113).
    _details_refresh: Task<()>,
    /// The shortcut whose row waits for a key to add (ADR 0063).
    pub(super) recording: Option<usize>,
    /// Why the last key pressed for that row was refused, shown under it.
    pub(super) refusal: Option<(usize, SharedString)>,
    /// Takes keys before any binding while a row records.
    _recorder: Subscription,
    /// The fields of the repository `repository` names while its editor shows; leaving
    /// the editor drops them (ADR 0086).
    pub(super) repository_form: Option<RepositoryForm>,
}

/// How often the General page's health figures are refreshed while Settings is open.
const STATUS_REFRESH: Duration = Duration::from_secs(5);
/// How often they are while a pairing code shows.
const PAIRING_REFRESH: Duration = Duration::from_secs(1);

/// Connection keys and labels in sidebar order, for the Device picker; two Devices sharing
/// a name get the endpoint appended to stay distinguishable.
fn device_choices(owner: &WeakEntity<Condr>, cx: &App) -> Vec<(ConnectionKey, SharedString)> {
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
                .collect()
        })
        .unwrap_or_default()
}

impl SettingsView {
    pub(in crate::app) fn new(
        owner: WeakEntity<Condr>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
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
        let font_drafts = owner
            .upgrade()
            .map(|owner| owner.read(cx).fonts.clone())
            .unwrap_or_default();
        // This machine, every time Settings opens (ADR 0089).
        let selected_device = owner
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
        let font_families = Self::font_selects(&font_drafts, window, cx);
        let shell = Self::text_field(
            TextFieldId::Shell,
            connection_shell(&owner, selected_device, cx),
            window,
            cx,
        );
        let listen = Self::text_field(
            TextFieldId::Listen,
            connection_listen(&owner, selected_device, cx),
            window,
            cx,
        );
        let proxy_url = Self::text_field(
            TextFieldId::ProxyUrl,
            connection_proxy_url(&owner, selected_device, cx),
            window,
            cx,
        );
        let files = owner
            .upgrade()
            .map(|owner| owner.read(cx).file_manager.clone())
            .unwrap_or_default();
        let [open_folders, reveal_files] = [
            (TextFieldId::OpenFolders, files.open),
            (TextFieldId::RevealFiles, files.reveal),
        ]
        .map(|(id, command)| Self::text_field(id, command.into(), window, cx));
        let invite_host = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("settings.pair.host_placeholder"))
        });
        cx.subscribe(&invite_host, |this, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                let key = this.selected_device;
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
            // A pairing reported while Settings last showed is old news.
            for connection in &mut owner.connections {
                connection.admin.just_paired = None;
            }
        });
        Self {
            owner,
            focus_handle: cx.focus_handle(),
            search: Self::search_field(window, cx),
            selected_result: 0,
            found: Vec::new(),
            results_scroll: ScrollHandle::new(),
            mark: None,
            dark_color_scheme,
            light_color_scheme,
            code_theme,
            font_drafts,
            selected_device,
            font_families,
            shell,
            listen,
            proxy_url,
            open_folders,
            reveal_files,
            invite_host,
            invite_tcp: false,
            asked: None,
            invite_copied: None,
            _invite_copied_reset: None,
            saved: None,
            _saved_clear: None,
            listen_refused: false,
            shell_refused: None,
            proxy_url_refused: None,
            open_folders_refused: None,
            reveal_files_refused: None,
            page: SettingsPageId::APP[0],
            repository: None,
            scroll_to_top: false,
            scroll: ScrollHandle::new(),
            licenses,
            autostart: autostart_registered(),
            recording: None,
            refusal: None,
            _recorder: key_recorder(window, cx),
            repository_form: None,
            _details_refresh: cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(DETAILS_REFRESH).await;
                    let asked = this.update(cx, |this, cx| {
                        if this.page == SettingsPageId::General {
                            let key = this.selected_device;
                            let _ = this
                                .owner
                                .update(cx, |owner, cx| owner.refresh_details(key, cx));
                        }
                    });
                    if asked.is_err() {
                        break;
                    }
                }
            }),
            _status_refresh: cx.spawn(async move |this, cx| {
                loop {
                    // Every second while a code shows: its countdown ticks, and a device
                    // that pairs with it is noticed at once.
                    let showing = this
                        .update(cx, |this, cx| {
                            this.selected_connection(cx, |c| c.admin.invite.is_some())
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
                        let key = this.selected_device;
                        let _ = this.owner.update(cx, |owner, _| {
                            owner.server_admin(key, AdminRequest::GetServerStatus(()))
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
    /// asks a Device that connected since the last question for its status, Agents, hooks
    /// and Skill.
    pub(in crate::app) fn follow_device_values(&mut self, cx: &mut Context<Self>) {
        let key = self.selected_device;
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
                owner.request_agents_on_path(key);
                owner.request_agent_hooks(key);
                owner.request_agent_skill(key, SkillAction::Status);
                owner.request_server_admin(key);
            });
        }
        let shell = connection_shell(&self.owner, key, cx);
        let proxy_url = connection_proxy_url(&self.owner, key, cx);
        self.shell.follow(shell);
        self.proxy_url.follow(proxy_url);
        // With the listener off the Server has no address; the field keeps the last one,
        // staged for when it is switched on.
        if let Some(listen) = self
            .selected_connection(cx, |c| c.admin.listen.clone())
            .flatten()
        {
            self.listen.follow(listen.into());
        }
    }

    fn select_device(&mut self, key: ConnectionKey, cx: &mut Context<Self>) {
        // Submission feedback belongs to the Device whose fields are being replaced.
        self.saved = None;
        self._saved_clear = None;
        self.selected_device = key;
        self.repository = None;
        self.repository_form = None;
        self.shell.reset(connection_shell(&self.owner, key, cx));
        self.listen.reset(connection_listen(&self.owner, key, cx));
        self.proxy_url
            .reset(connection_proxy_url(&self.owner, key, cx));
        self.listen_refused = false;
        self.shell_refused = None;
        self.proxy_url_refused = None;
        // The next render asks the Device for its status and hooks.
        cx.notify();
    }

    /// A removed Device falls back to the first one, drafts included.
    fn follow_removed_device(&mut self, cx: &mut Context<Self>) {
        let choices = device_choices(&self.owner, cx);
        if !choices.iter().any(|(key, _)| *key == self.selected_device)
            && let Some(&(first, _)) = choices.first()
        {
            self.select_device(first, cx);
        }
    }

    /// The Font dropdowns, showing what is chosen at once and every installed family once
    /// they are listed off the UI thread: listing them all takes a tenth of a second.
    fn font_selects(
        chosen: &Fonts,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> ByUse<Entity<FontSelect>> {
        let mut select = |font_use: FontUse| {
            let chosen = &chosen[font_use].family;
            // Default, then `chosen` unless it is Default.
            let shown = IndexPath::new(usize::from(!chosen.is_empty()));
            let choices = font_choices(font_use, Vec::new(), chosen, cx);
            let select =
                cx.new(|cx| SelectState::new(choices, Some(shown), window, cx).searchable(true));
            cx.subscribe(
                &select,
                move |this, _, event: &SelectEvent<SearchableVec<FontChoice>>, cx| {
                    if let SelectEvent::Confirm(Some(family)) = event {
                        this.choose_font(font_use, family.clone(), cx);
                    }
                },
            )
            .detach();
            select
        };
        let selects = ByUse {
            interface: select(FontUse::Interface),
            code: select(FontUse::Code),
        };
        let text_system = cx.text_system().clone();
        cx.spawn_in(window, async move |this, cx| {
            let families = cx
                .background_executor()
                .spawn(async move { crate::fonts::families(&text_system) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                for font_use in FontUse::ALL {
                    let chosen = this.font_drafts[font_use].family.clone();
                    let choices = font_choices(font_use, families.clone(), &chosen, cx);
                    this.font_families[font_use].update(cx, |select, cx| {
                        select.set_items(choices, window, cx);
                        select.set_selected_value(&chosen, window, cx);
                    });
                }
            });
        })
        .detach();
        selects
    }

    /// Commits a family a Font dropdown picked, empty for Default.
    pub(super) fn choose_font(
        &mut self,
        font_use: FontUse,
        family: SharedString,
        cx: &mut Context<Self>,
    ) {
        self.font_drafts[font_use].family = family;
        self.commit_font(font_use, cx);
    }

    /// Pushes the draft to `Condr`, which normalizes and applies it.
    fn commit_font(&self, font_use: FontUse, cx: &mut Context<Self>) -> bool {
        let font = self.font_drafts[font_use].clone();
        self.owner
            .update(cx, move |owner, cx| owner.set_font(font_use, font, cx))
            .is_ok()
    }
}

impl SettingsView {
    /// Shows `target`: its page, its Device, and where the page scrolls. Leaving the
    /// repository being edited drops its edits; [`Self::navigate`] asks first.
    pub(in crate::app) fn go_to(&mut self, target: SettingsTarget, cx: &mut Context<Self>) {
        self.mark = None;
        let (page, repository, scroll_to_top) = match target {
            SettingsTarget::Page(page) => (page, None, true),
            SettingsTarget::Setting(page, place) => {
                self.mark_setting(place, cx);
                // On the page shown, the mark scrolls only as far as it needs to.
                (page, None, page != self.page)
            }
            SettingsTarget::Repository(key, workspace_id) => {
                if key != self.selected_device {
                    self.select_device(key, cx);
                }
                (SettingsPageId::Repositories, Some(workspace_id), true)
            }
            SettingsTarget::Device(key) => {
                self.select_device(key, cx);
                (self.page, None, true)
            }
        };
        if repository != self.repository {
            self.repository_form = None;
        }
        if page == SettingsPageId::Agents {
            // Asked again as the page opens, so a CLI installed meanwhile appears; deferred,
            // since the main window may be the one updating this view.
            let (owner, key) = (self.owner.clone(), self.selected_device);
            cx.defer(move |cx| {
                let _ = owner.update(cx, |owner, _| owner.request_agents_on_path(key));
            });
        }
        if page == SettingsPageId::General {
            // Asked as the page opens rather than at the next refresh; deferred likewise.
            let (owner, key) = (self.owner.clone(), self.selected_device);
            cx.defer(move |cx| {
                let _ = owner.update(cx, |owner, cx| owner.refresh_details(key, cx));
            });
        }
        self.page = page;
        self.repository = repository;
        self.scroll_to_top = scroll_to_top;
        cx.notify();
    }

    /// Goes to `target`, asking to save first when that leaves an edited repository.
    pub(in crate::app) fn navigate(
        &mut self,
        target: SettingsTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let stays = match &target {
            SettingsTarget::Repository(key, workspace_id) => {
                *key == self.selected_device && Some(*workspace_id) == self.repository
            }
            SettingsTarget::Device(key) => *key == self.selected_device,
            _ => false,
        };
        if stays {
            return;
        }
        if !self.repository_edited(cx) {
            self.go_to(target, cx);
            return;
        }
        let _ = self.owner.update(cx, |owner, cx| {
            owner.ask_to_save_repository(SettingsLeave::Target(target), window, cx)
        });
    }

    pub(in crate::app) fn device_connected(&self, cx: &App) -> bool {
        self.selected_connection(cx, |c| c.status == ConnectionStatus::Connected)
            .unwrap_or(false)
    }

    /// `page` as it stands; `None` for a Device page while the Device is not connected.
    fn build_page(
        &mut self,
        page: SettingsPageId,
        settings: &Entity<Self>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<SettingsPage> {
        if page.is_device() && !self.device_connected(cx) {
            return None;
        }
        let page = match page {
            SettingsPageId::Appearance => appearance_page(
                &self.owner,
                settings,
                &self.font_families,
                &self.dark_color_scheme,
                &self.light_color_scheme,
                &self.code_theme,
                cx,
            ),
            SettingsPageId::TerminalAndChat => terminal_and_chat_page(&self.owner, cx),
            SettingsPageId::Sidebar => sidebar_page(&self.owner),
            SettingsPageId::ExternalApps => external_apps_page(&self.owner, settings, cx),
            SettingsPageId::Notifications => notifications_page(&self.owner),
            SettingsPageId::Shortcuts => shortcuts_page(&self.owner, settings, cx),
            SettingsPageId::About => about_page(&self.owner, settings, cx),
            SettingsPageId::Licenses => licenses_page(&self.licenses, settings),
            SettingsPageId::General => general_page(self, settings, cx),
            SettingsPageId::Network => network_page(self, settings, cx),
            SettingsPageId::PairDevice => pair_device_page(self, settings, cx),
            SettingsPageId::Agents => agents_page(
                self,
                settings,
                self.connection_hooks(cx),
                self.connection_agents_on_path(cx),
                self.connection_skill(cx),
                cx,
            ),
            SettingsPageId::Repositories => return repositories_page(self, settings, window, cx),
        };
        Some(page)
    }
}

impl Render for SettingsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.follow_removed_device(cx);
        self.follow_device_values(cx);
        let settings = cx.entity();
        // The interface's language is picked on a page of Settings.
        let system = t!("settings.external_apps.system_default");
        for (input, placeholder) in [
            (&self.search, t!("settings.search")),
            (&self.open_folders.input, system.clone()),
            (&self.reveal_files.input, system),
        ] {
            if input.read(cx).presentation().placeholder() != placeholder.as_ref() {
                input.update(cx, |input, cx| {
                    input.set_placeholder(placeholder, window, cx)
                });
            }
        }
        let query = self.search_query(cx);
        self.found = query
            .as_ref()
            .map(|query| self.find_settings(query, window, cx))
            .unwrap_or_default();
        // What the pages hold may have shrunk since the row was selected.
        self.selected_result = self.selected_result.min(self.found.len().saturating_sub(1));
        let mut page = self.build_page(self.page, &settings, window, cx);
        if let Some(page) = &mut page {
            self.draw_mark(page);
        }
        let theme = cx.theme();
        let column = |element: AnyElement| {
            div()
                .w_full()
                .max_w(SETTINGS_PAGE_MAX_WIDTH)
                .px_6()
                .child(element)
        };
        let content = match page {
            None => div()
                .debug_selector(|| "settings-device-offline".into())
                .p_6()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(t!("settings.device_offline"))
                .into_any_element(),
            Some(page) => {
                if std::mem::take(&mut self.scroll_to_top) {
                    self.scroll.set_offset(point(px(0.), px(0.)));
                }
                // The header and the footer do not scroll, so the way back and Save stay in
                // reach (ADR 0086).
                let title = div()
                    .debug_selector(|| "settings-page-title".into())
                    .min_w_0()
                    .truncate()
                    .text_lg()
                    .font_semibold()
                    .child(page.title);
                let header = h_flex()
                    .w_full()
                    .justify_center()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(column(
                        h_flex()
                            .w_full()
                            .py_3()
                            .gap_2()
                            // The title bar's Back leaves Settings; this one leaves the page.
                            .when_some(page.back, |header, (tooltip, back)| {
                                header.child(
                                    Button::new("settings-page-back")
                                        .debug_selector(|| "settings-page-back".into())
                                        .ghost()
                                        .icon(IconName::ChevronLeft)
                                        .tooltip_with_action(
                                            tooltip,
                                            &CloseSettings,
                                            Some(SETTINGS_CONTEXT),
                                        )
                                        .on_click(move |_, window, cx| back(window, cx)),
                                )
                            })
                            .child(title)
                            .into_any_element(),
                    ));
                let footer = page.footer.map(|footer| {
                    h_flex()
                        .w_full()
                        .justify_center()
                        .border_t_1()
                        .border_color(theme.border)
                        .child(column(
                            h_flex()
                                .w_full()
                                .py_3()
                                .justify_end()
                                .child(footer)
                                .into_any_element(),
                        ))
                });
                let body = if let Some(fill) = page.fill {
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .justify_center()
                        .py_4()
                        .child(column(fill).h_full())
                } else {
                    let groups = div()
                        .id("settings-page")
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll)
                        .flex()
                        .flex_col()
                        .items_center()
                        .py_4()
                        .gap_6()
                        .children(
                            page.groups
                                .into_iter()
                                .map(|group| column(group.into_any_element())),
                        );
                    div()
                        .relative()
                        .flex_1()
                        .min_h_0()
                        .child(groups)
                        .vertical_scrollbar(&self.scroll)
                };
                v_flex()
                    .size_full()
                    .child(header)
                    .child(body)
                    .children(footer)
                    .into_any_element()
            }
        };
        let nav_width = SETTINGS_NAV_WIDTH.to_pixels(window.rem_size());
        h_flex()
            .id("condr-settings")
            .debug_selector(|| "settings-content".into())
            .key_context(SETTINGS_CONTEXT)
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(|this, _: &SaveRepositories, _, cx| this.save_repository(cx)))
            .on_action(
                cx.listener(|this, _: &FindSetting, window, cx| this.focus_search(window, cx)),
            )
            // Escape in a page's field leaves the field, which commits it; Escape again
            // clears the search (ADR 0108), leaves a repository's editor for the list
            // (ADR 0086) or Licenses for About, and then Settings (ADR 0089).
            .on_action(cx.listener(|this, _: &CloseSettings, window, cx| {
                if !this.focus_handle.is_focused(window) && !this.searching(window, cx) {
                    this.focus_handle.focus(window, cx);
                } else if this.search_query(cx).is_some() {
                    this.clear_search(window, cx);
                } else if this.repository.is_some() {
                    let list = SettingsTarget::Page(SettingsPageId::Repositories);
                    this.navigate(list, window, cx);
                } else if let Some(parent) = this.page.parent() {
                    this.navigate(SettingsTarget::Page(parent), window, cx);
                } else {
                    cx.propagate();
                }
            }))
            .size_full()
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .relative()
            .child(self.mark_listener(cx))
            .child(self.render_nav(nav_width, query, cx))
            .child(div().flex_1().min_w_0().h_full().child(content))
    }
}

/// A switch bound to one of Condr's own settings; without the main window it shows
/// `default`. `title` is its accessible name.
fn condr_switch(
    owner: &WeakEntity<Condr>,
    id: &'static str,
    title: impl Into<SharedString>,
    default: bool,
    get: fn(&Condr) -> bool,
    set: fn(&mut Condr, bool, &mut Context<Condr>),
) -> impl FnOnce(&mut Window, &mut App) -> Switch + 'static {
    let owner = owner.clone();
    let title = title.into();
    move |_, cx| {
        let checked = owner.upgrade().map_or(default, |owner| get(owner.read(cx)));
        switch(id, title, checked, move |enabled, cx| {
            let _ = owner.update(cx, |owner, cx| set(owner, enabled, cx));
        })
    }
}

/// A setting whose control is an outlined button.
fn button_field(
    button: impl FnOnce() -> Button + 'static,
) -> impl FnOnce(&mut Window, &mut App) -> Button + 'static {
    move |_, _| button().outline()
}

impl SettingsView {
    /// The hooks rows for the selected Server, and why the last request failed if it
    /// did. Read from `self`: this runs inside render, where the entity cannot be read
    /// through its handle.
    /// The Condr Skill on the selected Device, unless its Server refused to say.
    fn connection_skill(&self, cx: &App) -> Option<(Option<SkillReport>, Option<String>)> {
        self.selected_connection(cx, |connection| {
            (!connection.agents.skill_unsupported).then(|| {
                (
                    connection.agents.skill.clone(),
                    connection.agents.skill_error.clone(),
                )
            })
        })
        .flatten()
    }

    fn connection_agents_on_path(&self, cx: &App) -> Option<Vec<AgentKind>> {
        self.selected_connection(cx, |connection| connection.agents.on_path.clone())
            .flatten()
    }

    fn connection_hooks(&self, cx: &App) -> (Vec<HooksReport>, Option<String>) {
        self.selected_connection(cx, |connection| {
            (
                connection.agents.hooks.clone(),
                connection.agents.hooks_error.clone(),
            )
        })
        .unwrap_or_default()
    }
}

/// Shows `page`; tests call it without the navigation.
#[cfg(all(test, feature = "test-support"))]
pub(in crate::app) fn select_settings_page(
    settings: &Entity<SettingsView>,
    page: SettingsPageId,
    cx: &mut App,
) {
    settings.update(cx, |this, cx| this.go_to(SettingsTarget::Page(page), cx));
}

#[cfg(test)]
mod tests {
    // Not `use super::*`: it would glob in `gpui_kit::test` and shadow the built-in attribute.
    #[cfg(feature = "test-support")]
    use gpui_kit::component::ActiveTheme as _;

    use super::{Appearance, FontSetting, FontUse};
    #[cfg(feature = "test-support")]
    use super::{Fonts, apply_appearance, apply_fonts};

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
    fn font_sizes_stay_within_bounds() {
        for (font_use, least) in [(FontUse::Interface, 10.), (FontUse::Code, 6.)] {
            assert_eq!(font_use.clamp_size(1.), least);
            assert_eq!(font_use.clamp_size(500.), 24.);
            assert_eq!(font_use.clamp_size(14.), 14.);
            assert_eq!(font_use.clamp_size(13.5), 14.);
            assert_eq!(font_use.clamp_size(f32::NAN), FontSetting::DEFAULT_SIZE);

            // Typed values stay as typed; only the normalized copy is corrected.
            let typed = FontSetting {
                family: "  ".into(),
                size: 1.,
            };
            let normalized = typed.normalized(font_use);
            assert_eq!(normalized.family, FontSetting::default().family);
            assert_eq!(normalized.size, least);
            assert_eq!(typed.family.as_ref(), "  ");
        }
    }

    #[cfg(feature = "test-support")]
    #[gpui_kit::test]
    fn the_fonts_survive_an_appearance_change(cx: &mut gpui_kit::TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            // The bundled family, not Kit's own defaults, which a mode change would restore.
            let font = |size| FontSetting {
                family: crate::fonts::DEFAULT_FAMILY.into(),
                size,
            };
            let fonts = Fonts {
                interface: font(21.),
                code: font(17.),
            };
            apply_fonts(&fonts, cx);
            apply_appearance(Appearance::Dark, None, cx);
            apply_appearance(Appearance::Light, None, cx);
            let theme = cx.theme();
            assert_eq!(theme.font_family, crate::fonts::DEFAULT_FAMILY);
            assert_eq!(theme.font_size, gpui_kit::px(24.), "the rem of 21 px text");
            assert_eq!(theme.mono_font_family, crate::fonts::DEFAULT_FAMILY);
            assert_eq!(theme.mono_font_size, gpui_kit::px(17.));
        });
    }

    /// The Terminal rows list the keys the terminal itself takes for copy and paste.
    #[test]
    fn the_terminal_rows_list_keys_the_terminal_takes() {
        use crate::app::{TerminalClipboardShortcut, terminal_clipboard_shortcut};
        let stroke = crate::app::tests::keystroke;
        for key in super::TERMINAL_COPY_KEYS {
            assert_eq!(
                terminal_clipboard_shortcut(&stroke(key), true),
                Some(TerminalClipboardShortcut::Copy),
                "{key}"
            );
        }
        for key in super::TERMINAL_PASTE_KEYS {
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
