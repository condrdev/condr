#[cfg(test)]
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use gpui_kit::component::theme::ThemeMode;
use gpui_kit::{AppContext as _, Context, SharedString};
use rust_i18n::t;
use serde::Deserialize;

use condr_client::DeviceKey;
use condr_host::{SavedServer, load_saved_servers, save_saved_servers};

use super::open_in::{CustomEditor, FileManager};
use super::syntax::CodeTheme;
use super::{
    Appearance, Condr, DefaultSend, Endpoint, FontSetting, Fonts, OpensAs, OptionAsMeta,
    SidebarEntries, UpdateChannel,
};
use crate::fonts::FontUse;
use std::collections::BTreeMap;

const APPEARANCE_KEY: &str = "appearance";
/// `[client] language`: one of `i18n::LANGUAGES`, unset to follow the system (ADR 0066).
const LANGUAGE_KEY: &str = "language";
const FPS_MONITOR_KEY: &str = "fps_monitor";
const NOTIFICATIONS_KEY: &str = "notifications";
const KEEP_AWAKE_KEY: &str = "keep_awake";
const KEEP_RUNNING_AFTER_QUIT_KEY: &str = "keep_running_after_quit";
/// `[client.sidebar]`: which rows top the sidebar (ADR 0091), each shown unless `false`.
const SIDEBAR_TABLE: [&str; 2] = ["client", "sidebar"];
/// `[client.updates]` holds the update check's preferences (ADR 0029).
const UPDATES_TABLE: [&str; 2] = ["client", "updates"];
const AUTO_CHECK_KEY: &str = "auto_check";
const CHANNEL_KEY: &str = "channel";
/// `[client] new_tab_opens`: a terminal or a Chat (ADR 0115).
const NEW_TAB_OPENS_KEY: &str = "new_tab_opens";
/// `[client] default_send`: whether Enter steers or queues while a Chat's Agent works (ADR 0115).
const DEFAULT_SEND_KEY: &str = "default_send";
/// `[client] editor`: the "Open in" target used last, and so the default for a project
/// without its own choice.
const EDITOR_KEY: &str = "editor";
/// `[[client.editors]]`: the user's own "Open in" commands.
const EDITORS_KEY: &str = "editors";
/// `[client.file_manager]`: what shows folders and files in the system's place (ADR 0110).
const FILE_MANAGER_KEY: &str = "file_manager";
const FILE_MANAGER_TABLE: [&str; 2] = ["client", FILE_MANAGER_KEY];
/// `[[client.workspace_editors]]`: each project's "Open in" choice, keyed by its root.
const WORKSPACE_EDITORS_KEY: &str = "workspace_editors";
/// `[client.terminal]` holds every Terminal preference, and the font that code takes too
/// (ADR 0116).
const TERMINAL_TABLE: [&str; 2] = ["client", "terminal"];
/// `[client.interface]`: the interface's font (ADR 0116).
const INTERFACE_TABLE: [&str; 2] = ["client", "interface"];
const FONT_FAMILY_KEY: &str = "font_family";
const FONT_SIZE_KEY: &str = "font_size";
/// Which Option keys type Meta on macOS (ADR 0063).
const OPTION_AS_META_KEY: &str = "macos_option_as_meta";
const COPY_ON_SELECT_KEY: &str = "copy_on_select";
/// `[client.keybindings]`: the window shortcuts that differ from the defaults (ADR 0063).
const KEYBINDINGS_TABLE: [&str; 2] = ["client", "keybindings"];
// Each mode's terminal colour scheme, which the interface takes its colours from (ADR 0062).
const DARK_COLOR_SCHEME_KEY: &str = "dark_color_scheme";
const LIGHT_COLOR_SCHEME_KEY: &str = "light_color_scheme";
// The Preview Pane's bat theme (ADR 0032).
const CODE_TABLE: [&str; 2] = ["client", "code"];
const CODE_THEME_KEY: &str = "theme";

/// One `[[client.workspace_editors]]` entry.
#[derive(Deserialize)]
struct SavedWorkspaceEditor {
    root: PathBuf,
    editor: String,
}

pub(super) struct LoadedConfig {
    pub path: Option<PathBuf>,
    pub device_key: Option<DeviceKey>,
    /// Each Device's name, address and whether it connects at launch.
    pub servers: Vec<(String, Endpoint, bool)>,
    pub servers_error: Option<String>,
    pub error: Option<String>,
    pub appearance: Appearance,
    pub language: Option<String>,
    pub fps_monitor: bool,
    pub notifications: bool,
    pub keep_awake: bool,
    pub keep_running_after_quit: bool,
    pub sidebar_entries: SidebarEntries,
    pub auto_check_updates: bool,
    pub update_channel: UpdateChannel,
    pub fonts: Fonts,
    pub dark_color_scheme: SharedString,
    pub light_color_scheme: SharedString,
    pub code_theme: SharedString,
    pub default_editor: Option<String>,
    pub custom_editors: Vec<CustomEditor>,
    pub editors_error: Option<String>,
    pub file_manager: FileManager,
    pub workspace_editors: BTreeMap<PathBuf, String>,
    pub keybindings: toml::Table,
    pub option_as_meta: OptionAsMeta,
    pub copy_on_select: bool,
    pub new_tab_opens: OpensAs,
    pub default_send: DefaultSend,
}

impl LoadedConfig {
    /// Read before starting the GUI event loop: the config and identity locks may wait.
    pub(super) fn read(path: Option<PathBuf>) -> Self {
        // compat(0.2.6): goes with `rename_toggle_changes`.
        if let Some(path) = path.as_deref()
            && let Err(error) = rename_toggle_changes(path)
        {
            tracing::warn!("[client.keybindings] toggle-changes was not renamed: {error}");
        }
        let device_key = condr_host::identity_directory()
            .and_then(|directory| condr_host::load_device_key(&directory));
        let client = path.as_deref().map_or(Ok(None), |path| {
            condr_core::read_config_value(path, &[], "client")
        });
        Self::from_snapshot(path, device_key, client)
    }

    /// Decode one coherent `[client]` snapshot. A malformed optional preference falls
    /// back independently; a broken Device list still prevents destructive overwrites.
    fn from_snapshot(
        path: Option<PathBuf>,
        device_key: io::Result<DeviceKey>,
        client: io::Result<Option<toml::Value>>,
    ) -> Self {
        let (device_key, key_error) = match device_key {
            Ok(key) => (Some(key), None),
            Err(error) => (
                None,
                Some(t!("config.device_key_failed", error = error).into_owned()),
            ),
        };
        let file = path.as_deref().map_or_else(
            || "config.toml".to_owned(),
            |path| path.display().to_string(),
        );
        let (client, saved_servers) = match client {
            Ok(client) => {
                let servers =
                    decode_list::<SavedServer>(client.as_ref().and_then(|c| c.get("servers")));
                (client, servers)
            }
            Err(error) => (None, Err(error)),
        };
        let value = |key: &str| client.as_ref().and_then(|client| client.get(key));
        // Invalid addresses remain on disk; only an unreadable list disables Device edits.
        let mut skipped = Vec::new();
        let (servers, servers_error) = match saved_servers {
            Ok(saved) => (
                saved
                    .into_iter()
                    .filter(|server| device_key.is_some() || !server.is_tcp())
                    .filter_map(|server| match server.endpoint(device_key.as_ref()) {
                        Ok(endpoint) => Some((server.name, endpoint, server.auto_connect)),
                        Err(error) => {
                            skipped.push(format!("{} ({}): {error}", server.name, server.address));
                            None
                        }
                    })
                    .collect(),
                None,
            ),
            Err(error) => (
                Vec::new(),
                Some(t!("config.devices_failed", file = file, error = error).into_owned()),
            ),
        };
        let skipped_error = (!skipped.is_empty()).then(|| {
            t!(
                "config.devices_skipped",
                file = file,
                devices = skipped.join("; ")
            )
            .into_owned()
        });
        // A malformed `[[client.editors]]` is reported, not silently dropped.
        let (custom_editors, editors_error) = match decode_list(value(EDITORS_KEY)) {
            Ok(editors) => (editors, None),
            Err(error) => (
                Vec::new(),
                Some(t!("config.editors_failed", error = error).into_owned()),
            ),
        };
        let files = value(FILE_MANAGER_KEY);
        let file_command = |key: &str| {
            nonempty_string(files.and_then(|files| files.get(key)))
                .unwrap_or_default()
                .to_owned()
        };
        let updates = value("updates");
        let sidebar = value("sidebar");
        let shown = |key: &str| {
            sidebar
                .and_then(|v| v.get(key))
                .and_then(toml::Value::as_bool)
                .unwrap_or(true)
        };
        let terminal = value("terminal");
        let code = value("code");
        let font = |font_use: FontUse, table: Option<&toml::Value>| FontSetting {
            family: nonempty_string(table.and_then(|v| v.get(FONT_FAMILY_KEY)))
                .unwrap_or_default()
                .to_owned()
                .into(),
            size: table
                .and_then(|v| v.get(FONT_SIZE_KEY))
                .and_then(|size| {
                    size.as_float()
                        .or_else(|| size.as_integer().map(|size| size as f64))
                })
                .map_or(FontSetting::DEFAULT_SIZE, |size| {
                    font_use.clamp_size(size as f32)
                }),
        };
        let fonts = Fonts {
            interface: font(FontUse::Interface, value("interface")),
            code: font(FontUse::Code, terminal),
        };
        let keybindings = match value("keybindings") {
            None => toml::Table::new(),
            Some(toml::Value::Table(table)) => table.clone(),
            Some(_) => {
                tracing::warn!(
                    "[client] keybindings is not a table, so every shortcut keeps its default"
                );
                toml::Table::new()
            }
        };
        let workspace_editors = decode_list::<SavedWorkspaceEditor>(value(WORKSPACE_EDITORS_KEY))
            .unwrap_or_default()
            .into_iter()
            .map(|entry| (entry.root, entry.editor))
            .collect();
        Self {
            appearance: value(APPEARANCE_KEY)
                .and_then(toml::Value::as_str)
                .map(Appearance::from_str)
                .unwrap_or_default(),
            language: value(LANGUAGE_KEY)
                .and_then(toml::Value::as_str)
                .filter(|language| {
                    crate::i18n::LANGUAGES
                        .iter()
                        .any(|(known, _)| known == language)
                })
                .map(str::to_owned),
            fps_monitor: value(FPS_MONITOR_KEY)
                .and_then(toml::Value::as_bool)
                .unwrap_or(false),
            notifications: value(NOTIFICATIONS_KEY)
                .and_then(toml::Value::as_bool)
                .unwrap_or(true),
            keep_awake: value(KEEP_AWAKE_KEY)
                .and_then(toml::Value::as_bool)
                .unwrap_or(false),
            keep_running_after_quit: value(KEEP_RUNNING_AFTER_QUIT_KEY)
                .and_then(toml::Value::as_bool)
                .unwrap_or(true),
            sidebar_entries: SidebarEntries {
                search: shown("search"),
                tasks: shown("tasks"),
                experts: shown("experts"),
                ports: shown("ports"),
            },
            auto_check_updates: updates
                .and_then(|v| v.get(AUTO_CHECK_KEY))
                .and_then(toml::Value::as_bool)
                .unwrap_or(true),
            update_channel: updates
                .and_then(|v| v.get(CHANNEL_KEY))
                .and_then(toml::Value::as_str)
                .map_or_else(UpdateChannel::of_this_build, UpdateChannel::parse),
            fonts,
            dark_color_scheme: nonempty_string(terminal.and_then(|v| v.get(DARK_COLOR_SCHEME_KEY)))
                .unwrap_or_default()
                .to_owned()
                .into(),
            light_color_scheme: nonempty_string(
                terminal.and_then(|v| v.get(LIGHT_COLOR_SCHEME_KEY)),
            )
            .unwrap_or_default()
            .to_owned()
            .into(),
            code_theme: nonempty_string(code.and_then(|v| v.get(CODE_THEME_KEY)))
                .unwrap_or_default()
                .to_owned()
                .into(),
            keybindings,
            option_as_meta: terminal
                .and_then(|v| v.get(OPTION_AS_META_KEY))
                .and_then(toml::Value::as_str)
                .map(OptionAsMeta::from_str)
                .unwrap_or_default(),
            copy_on_select: terminal
                .and_then(|v| v.get(COPY_ON_SELECT_KEY))
                .and_then(toml::Value::as_bool)
                .unwrap_or(false),
            new_tab_opens: value(NEW_TAB_OPENS_KEY)
                .and_then(toml::Value::as_str)
                .map(OpensAs::from_str)
                .unwrap_or_default(),
            default_send: value(DEFAULT_SEND_KEY)
                .and_then(toml::Value::as_str)
                .map(DefaultSend::from_str)
                .unwrap_or_default(),
            default_editor: nonempty_string(value(EDITOR_KEY)).map(str::to_owned),
            custom_editors,
            file_manager: FileManager {
                open: file_command("open"),
                reveal: file_command("reveal"),
            },
            workspace_editors,
            path,
            device_key,
            servers,
            error: servers_error
                .clone()
                .or(key_error)
                .or(skipped_error)
                .or(editors_error.clone()),
            servers_error,
            editors_error,
        }
    }
}

fn decode_list<T: serde::de::DeserializeOwned>(value: Option<&toml::Value>) -> io::Result<Vec<T>> {
    value.map_or_else(
        || Ok(Vec::new()),
        |value| value.clone().try_into().map_err(invalid_data),
    )
}

fn nonempty_string(value: Option<&toml::Value>) -> Option<&str> {
    value
        .and_then(toml::Value::as_str)
        .map(str::trim)
        .filter(|value| !value.is_empty())
}

impl Condr {
    pub(super) fn save_servers(&mut self, cx: &mut Context<Self>) {
        if let Some(error) = self.servers_error.clone() {
            self.report_error(error, cx);
            return;
        }
        let device_key = self.device_key.clone();
        let mut servers = self
            .connections
            .iter()
            .filter_map(|connection| {
                SavedServer::from_endpoint(connection.label.clone(), &connection.endpoint).map(
                    |server| SavedServer {
                        auto_connect: connection.auto_connect,
                        ..server
                    },
                )
            })
            .collect::<Vec<_>>();
        self.save_config(cx, move |path| {
            // Entries that did not load (a TCP Device without our key, an address that no
            // longer parses) are not in `connections`; keep them as they are on disk.
            servers.extend(
                load_saved_servers(path)?
                    .into_iter()
                    .filter(|server| server.endpoint(device_key.as_ref()).is_err()),
            );
            save_saved_servers(path, servers)
        });
    }

    pub(super) fn save_appearance(&mut self, cx: &mut Context<Self>) {
        let appearance = self.appearance;
        self.save_config(cx, move |path| {
            write_client_value(path, APPEARANCE_KEY, toml_edit::value(appearance.as_str()))
        });
    }

    pub(super) fn save_language(&mut self, cx: &mut Context<Self>) {
        let language = self.language.clone();
        self.save_config(cx, move |path| {
            // Following the system again drops the key rather than naming it.
            condr_core::update_config_values(
                path,
                &["client"],
                [(LANGUAGE_KEY, language.map(toml_edit::value))],
            )
        });
    }

    pub(super) fn save_fps_monitor(&mut self, cx: &mut Context<Self>) {
        let enabled = self.fps_monitor;
        self.save_config(cx, move |path| {
            write_client_value(path, FPS_MONITOR_KEY, toml_edit::value(enabled))
        });
    }

    pub(super) fn save_notifications(&mut self, cx: &mut Context<Self>) {
        let enabled = self.notifications;
        self.save_config(cx, move |path| {
            write_client_value(path, NOTIFICATIONS_KEY, toml_edit::value(enabled))
        });
    }

    pub(super) fn save_keep_awake(&mut self, cx: &mut Context<Self>) {
        let enabled = self.keep_awake;
        self.save_config(cx, move |path| {
            write_client_value(path, KEEP_AWAKE_KEY, toml_edit::value(enabled))
        });
    }

    pub(super) fn save_keep_running_after_quit(&mut self, cx: &mut Context<Self>) {
        let enabled = self.keep_running_after_quit;
        self.save_config(cx, move |path| {
            write_client_value(path, KEEP_RUNNING_AFTER_QUIT_KEY, toml_edit::value(enabled))
        });
    }

    pub(super) fn save_sidebar_entries(&mut self, cx: &mut Context<Self>) {
        let entries = self.sidebar_entries;
        self.save_config(cx, move |path| {
            write_values(
                path,
                &SIDEBAR_TABLE,
                vec![
                    ("search", toml_edit::value(entries.search)),
                    ("tasks", toml_edit::value(entries.tasks)),
                    ("experts", toml_edit::value(entries.experts)),
                    ("ports", toml_edit::value(entries.ports)),
                ],
            )
        });
    }

    pub(super) fn save_auto_check_updates(&mut self, cx: &mut Context<Self>) {
        let enabled = self.updates.automatic();
        self.save_config(cx, move |path| {
            write_value(
                path,
                &UPDATES_TABLE,
                AUTO_CHECK_KEY,
                toml_edit::value(enabled),
            )
        });
    }

    pub(super) fn save_update_channel(&mut self, cx: &mut Context<Self>) {
        let channel = self.updates.channel();
        self.save_config(cx, move |path| {
            write_value(
                path,
                &UPDATES_TABLE,
                CHANNEL_KEY,
                toml_edit::value(channel.as_str()),
            )
        });
    }

    /// The default family is left out of the file, so a later default reaches whoever never
    /// chose one.
    pub(super) fn save_font(&mut self, font_use: FontUse, cx: &mut Context<Self>) {
        let table = match font_use {
            FontUse::Interface => &INTERFACE_TABLE,
            FontUse::Code => &TERMINAL_TABLE,
        };
        let FontSetting { family, size } = self.fonts[font_use].clone();
        let family = (!family.is_empty()).then(|| toml_edit::value(family.as_ref()));
        self.save_config(cx, move |path| {
            condr_core::update_config_values(
                path,
                table,
                [
                    (FONT_FAMILY_KEY, family),
                    (FONT_SIZE_KEY, Some(toml_edit::value(f64::from(size)))),
                ],
            )
        });
    }

    /// The last-used editor and every project's choice, written together: a launch
    /// changes both.
    pub(super) fn save_open_in_choices(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.default_editor.clone() else {
            return;
        };
        let workspace_editors = self.workspace_editors.clone();
        self.save_config(cx, move |path| {
            let mut saved = toml_edit::ArrayOfTables::new();
            for (root, editor) in workspace_editors {
                let mut table = toml_edit::Table::new();
                table["root"] = toml_edit::value(root.to_string_lossy().into_owned());
                table["editor"] = toml_edit::value(editor);
                saved.push(table);
            }
            write_values(
                path,
                &["client"],
                vec![
                    (EDITOR_KEY, toml_edit::value(editor)),
                    (WORKSPACE_EDITORS_KEY, toml_edit::Item::ArrayOfTables(saved)),
                ],
            )
        });
    }

    /// `edit` made to the list on disk. One that does not parse is left alone.
    pub(super) fn save_editors(
        &mut self,
        edit: impl Fn(&mut Vec<CustomEditor>) + Send + 'static,
        cx: &mut Context<Self>,
    ) {
        self.save_config(cx, move |path| edit_saved_editors(path, edit));
    }

    /// An empty command is left out of the file.
    pub(super) fn save_file_manager(&mut self, cx: &mut Context<Self>) {
        let FileManager { open, reveal } = self.file_manager.clone();
        self.save_config(cx, move |path| {
            let command = |line: String| (!line.is_empty()).then(|| toml_edit::value(line));
            condr_core::update_config_values(
                path,
                &FILE_MANAGER_TABLE,
                [("open", command(open)), ("reveal", command(reveal))],
            )
        });
    }

    pub(super) fn save_color_scheme(&mut self, mode: ThemeMode, cx: &mut Context<Self>) {
        let (key, name) = if mode.is_dark() {
            (DARK_COLOR_SCHEME_KEY, self.dark_color_scheme.clone())
        } else {
            (LIGHT_COLOR_SCHEME_KEY, self.light_color_scheme.clone())
        };
        self.save_config(cx, move |path| {
            write_value(path, &TERMINAL_TABLE, key, toml_edit::value(name.as_ref()))
        });
    }

    pub(super) fn save_option_as_meta(&mut self, cx: &mut Context<Self>) {
        let option = self.option_as_meta;
        self.save_config(cx, move |path| {
            write_value(
                path,
                &TERMINAL_TABLE,
                OPTION_AS_META_KEY,
                toml_edit::value(option.as_str()),
            )
        });
    }

    pub(super) fn save_copy_on_select(&mut self, cx: &mut Context<Self>) {
        let enabled = self.copy_on_select;
        self.save_config(cx, move |path| {
            write_value(
                path,
                &TERMINAL_TABLE,
                COPY_ON_SELECT_KEY,
                toml_edit::value(enabled),
            )
        });
    }

    pub(super) fn save_new_tab_opens(&mut self, cx: &mut Context<Self>) {
        let opens = self.new_tab_opens;
        self.save_config(cx, move |path| {
            write_client_value(path, NEW_TAB_OPENS_KEY, toml_edit::value(opens.as_str()))
        });
    }

    pub(super) fn save_default_send(&mut self, cx: &mut Context<Self>) {
        let send = self.default_send;
        self.save_config(cx, move |path| {
            write_client_value(path, DEFAULT_SEND_KEY, toml_edit::value(send.as_str()))
        });
    }

    /// Each named shortcut's keys, or `None` to drop its entry for the defaults.
    pub(super) fn save_keybindings(
        &mut self,
        entries: Vec<(&'static str, Option<Vec<String>>)>,
        cx: &mut Context<Self>,
    ) {
        self.save_config(cx, move |path| {
            condr_core::update_config_values(
                path,
                &KEYBINDINGS_TABLE,
                entries.into_iter().map(|(name, keys)| {
                    (
                        name,
                        keys.map(|keys| toml_edit::value(toml_edit::Array::from_iter(keys))),
                    )
                }),
            )
        });
    }

    pub(super) fn save_code_theme(&mut self, cx: &mut Context<Self>) {
        let name = cx.global::<CodeTheme>().name.clone();
        self.save_config(cx, move |path| {
            write_value(
                path,
                &CODE_TABLE,
                CODE_THEME_KEY,
                toml_edit::value(name.as_ref()),
            )
        });
    }

    fn save_config(
        &mut self,
        cx: &mut Context<Self>,
        write: impl FnOnce(&Path) -> io::Result<()> + Send + 'static,
    ) {
        let Some(path) = self.client_config_path.clone() else {
            return;
        };
        let previous = self.config_save.take();
        let (result_tx, result_rx) = async_channel::bounded(1);
        // GPUI shutdown polls background work while the foreground queue is stopped.
        self.config_save = Some(cx.background_spawn(async move {
            if let Some(previous) = previous {
                previous.await;
            }
            let result = write(&path).map_err(|error| {
                t!("config.save_failed", path = path.display(), error = error).into_owned()
            });
            let _ = result_tx.try_send(result);
        }));
        cx.spawn(async move |this, cx| {
            if let Ok(Err(error)) = result_rx.recv().await {
                let _ = this.update(cx, |this, cx| this.report_error(error, cx));
            }
        })
        .detach();
    }
}

fn edit_saved_editors(path: &Path, edit: impl Fn(&mut Vec<CustomEditor>)) -> io::Result<()> {
    let saved = condr_core::read_config_value(path, &["client"], EDITORS_KEY)?;
    let mut editors = decode_list::<CustomEditor>(saved.as_ref())?;
    edit(&mut editors);
    let mut tables = toml_edit::ArrayOfTables::new();
    for editor in editors {
        let mut table = toml_edit::Table::new();
        table["name"] = toml_edit::value(editor.name);
        table["command"] = toml_edit::value(editor.command);
        tables.push(table);
    }
    write_client_value(path, EDITORS_KEY, toml_edit::Item::ArrayOfTables(tables))
}

/// Rewrites one `[client]` key. The file is shared with the Server and meant to be
/// hand-editable, so this edits the parsed document in place and keeps every other
/// key, its comments and its formatting.
fn write_client_value(path: &Path, key: &str, value: toml_edit::Item) -> io::Result<()> {
    write_value(path, &["client"], key, value)
}

/// Like [`write_client_value`], for a key nested under `tables`, creating them as needed.
fn write_value(path: &Path, tables: &[&str], key: &str, value: toml_edit::Item) -> io::Result<()> {
    write_values(path, tables, vec![(key, value)])
}

/// Writes several keys of one table in a single read-modify-write, so related
/// values never land half-updated.
fn write_values(
    path: &Path,
    tables: &[&str],
    entries: Vec<(&str, toml_edit::Item)>,
) -> io::Result<()> {
    condr_core::update_config_values(
        path,
        tables,
        entries.into_iter().map(|(key, value)| (key, Some(value))),
    )
}

/// compat(0.2.6): Toggle Right Sidebar was `toggle-changes` in `[client.keybindings]` up to
/// 0.2.6 (ADR 0076). Renames an entry still written that way; a `toggle-right-sidebar`
/// already there wins. Delete this, its call in `LoadedConfig::read` and its test once
/// 0.2.6 no longer updates in place.
fn rename_toggle_changes(path: &Path) -> io::Result<()> {
    const OLD: &str = "toggle-changes";
    const NEW: &str = "toggle-right-sidebar";
    let Some(keys) = condr_core::read_config_value(path, &KEYBINDINGS_TABLE, OLD)? else {
        return Ok(());
    };
    let mut entries = vec![(OLD, None)];
    if condr_core::read_config_value(path, &KEYBINDINGS_TABLE, NEW)?.is_none() {
        let keys = keys
            .to_string()
            .parse::<toml_edit::Value>()
            .map_err(invalid_data)?;
        entries.push((NEW, Some(toml_edit::Item::Value(keys))));
    }
    condr_core::update_config_values(path, &KEYBINDINGS_TABLE, entries)
}

fn invalid_data(error: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read_config(path: &Path) -> LoadedConfig {
        LoadedConfig::from_snapshot(
            Some(path.to_path_buf()),
            Ok(DeviceKey::from_seed([1; 32])),
            condr_core::read_config_value(path, &[], "client"),
        )
    }

    #[test]
    fn decoding_a_snapshot_does_not_mix_in_later_config_edits() {
        let directory = std::env::temp_dir().join(format!(
            "condr-client-snapshot-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("config.toml");
        fs::write(
            &path,
            "[client]\nappearance = 'dark'\n[client.terminal]\nfont_family = 'Cascadia Mono'\nfont_size = 17\n",
        )
        .unwrap();
        let snapshot = condr_core::read_config_value(&path, &[], "client");
        fs::write(&path, "this later edit is not valid TOML").unwrap();

        let config =
            LoadedConfig::from_snapshot(Some(path), Ok(DeviceKey::from_seed([1; 32])), snapshot);
        assert_eq!(config.appearance, Appearance::Dark);
        assert_eq!(config.fonts.code.family, "Cascadia Mono");
        assert_eq!(config.fonts.code.size, 17.);
        assert!(config.error.is_none());
        assert!(config.servers_error.is_none());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn malformed_preferences_fall_back_independently_and_editors_report_an_error() {
        let directory = std::env::temp_dir().join(format!(
            "condr-client-partial-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("config.toml");
        fs::write(
            &path,
            "[client]\nappearance = 7\nfps_monitor = true\nnotifications = 'broken'\nworkspace_editors = false\n\
             [client.terminal]\nfont_family = 'Cascadia Mono'\nfont_size = 'broken'\n\
             [client.updates]\nauto_check = 'broken'\n\
             [[client.servers]]\nname = 'Build'\naddress = 'ssh://alice@build'\nauto_connect = false\n\
             [[client.editors]]\nname = 'Missing command'\n",
        )
        .unwrap();

        let config = read_config(&path);
        assert_eq!(config.appearance, Appearance::Dark);
        assert!(config.fps_monitor);
        assert!(config.notifications);
        assert!(config.auto_check_updates);
        assert_eq!(config.fonts.code.family, "Cascadia Mono");
        assert_eq!(config.fonts.code.size, FontSetting::DEFAULT_SIZE);
        assert!(config.workspace_editors.is_empty());
        assert!(config.custom_editors.is_empty());
        assert_eq!(config.servers.len(), 1);
        assert!(
            !config.servers[0].2,
            "a Device left disconnected stays so at launch"
        );
        assert!(config.servers_error.is_none());
        assert!(config.error.unwrap().contains("[[client.editors]]"));
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn an_unreadable_snapshot_or_device_list_keeps_the_write_protection() {
        let directory = std::env::temp_dir().join(format!(
            "condr-client-protected-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("config.toml");
        for text in [
            "not valid TOML",
            "[client]\nappearance = 'dark'\n[[client.servers]]\nname = 'Missing address'\n",
        ] {
            fs::write(&path, text).unwrap();
            let config = read_config(&path);
            assert!(config.servers.is_empty());
            assert!(config.servers_error.is_some());
            assert_eq!(config.error, config.servers_error);
        }
        assert_eq!(read_config(&path).appearance, Appearance::Dark);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn saving_the_appearance_preserves_the_other_config_keys() {
        let directory = std::env::temp_dir().join(format!(
            "condr-client-appearance-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let path = directory.join("config.toml");
        fs::create_dir_all(&directory).unwrap();
        fs::write(&path, "[server]\nlisten = '127.0.0.1:4242'\n").unwrap();
        save_saved_servers(
            &path,
            [SavedServer {
                name: "Linux".into(),
                address: format!("tcp://{}@127.0.0.1:4242", "0".repeat(64)),
                auto_connect: true,
            }],
        )
        .unwrap();

        assert_eq!(read_config(&path).appearance, Appearance::Dark);
        write_client_value(&path, APPEARANCE_KEY, Appearance::Light.as_str().into()).unwrap();

        assert_eq!(read_config(&path).appearance, Appearance::Light);
        assert_eq!(load_saved_servers(&path).unwrap().len(), 1);
        assert_eq!(
            condr_core::read_config_value(&path, &["server"], "listen")
                .unwrap()
                .as_ref()
                .and_then(toml::Value::as_str),
            Some("127.0.0.1:4242")
        );

        write_client_value(&path, APPEARANCE_KEY, toml_edit::value("solarized")).unwrap();
        assert_eq!(read_config(&path).appearance, Appearance::Dark);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn fps_monitor_defaults_off_and_round_trips() {
        let directory = std::env::temp_dir().join(format!(
            "condr-client-fps-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let path = directory.join("config.toml");
        fs::create_dir_all(&directory).unwrap();

        assert!(!read_config(&path).fps_monitor);
        write_client_value(&path, FPS_MONITOR_KEY, toml_edit::value(true)).unwrap();
        assert!(read_config(&path).fps_monitor);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn language_is_one_the_gui_speaks_or_unset() {
        let directory = std::env::temp_dir().join(format!(
            "condr-client-language-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let path = directory.join("config.toml");
        fs::create_dir_all(&directory).unwrap();
        let write = |language: &str| {
            condr_core::update_config_values(
                &path,
                &["client"],
                [(LANGUAGE_KEY, Some(toml_edit::value(language)))],
            )
            .unwrap()
        };

        assert_eq!(read_config(&path).language, None);
        write("zh-CN");
        assert_eq!(read_config(&path).language.as_deref(), Some("zh-CN"));
        // Not a language the GUI speaks: the system's, as if unset.
        write("fr");
        assert_eq!(read_config(&path).language, None);

        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn keybindings_and_option_as_meta_round_trip_and_default() {
        let directory = std::env::temp_dir().join(format!(
            "condr-client-keybindings-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let path = directory.join("config.toml");
        fs::create_dir_all(&directory).unwrap();

        let config = read_config(&path);
        assert!(config.keybindings.is_empty());
        assert_eq!(config.option_as_meta, OptionAsMeta::Off);

        let keys = toml_edit::value(toml_edit::Array::from_iter(["cmd-k", "ctrl-alt-k"]));
        condr_core::update_config_values(
            &path,
            &KEYBINDINGS_TABLE,
            [
                ("split-right", Some(keys)),
                (
                    "toggle-zoom",
                    Some(toml_edit::value(toml_edit::Array::new())),
                ),
            ],
        )
        .unwrap();
        write_value(
            &path,
            &TERMINAL_TABLE,
            OPTION_AS_META_KEY,
            toml_edit::value("left"),
        )
        .unwrap();
        let config = read_config(&path);
        assert_eq!(
            config.keybindings.get("split-right"),
            Some(&toml::Value::Array(vec![
                "cmd-k".into(),
                "ctrl-alt-k".into()
            ]))
        );
        assert_eq!(
            config.keybindings.get("toggle-zoom"),
            Some(&toml::Value::Array(Vec::new()))
        );
        assert_eq!(config.option_as_meta, OptionAsMeta::Left);

        // Dropping an entry gives the shortcut its defaults back.
        condr_core::update_config_values(&path, &KEYBINDINGS_TABLE, [("split-right", None)])
            .unwrap();
        assert!(!read_config(&path).keybindings.contains_key("split-right"));

        // A keybindings that is not a table keeps every default rather than failing.
        write_client_value(&path, "keybindings", toml_edit::value("cmd-k")).unwrap();
        assert!(read_config(&path).keybindings.is_empty());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn notifications_default_on_and_round_trip() {
        let directory = std::env::temp_dir().join(format!(
            "condr-client-notifications-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let path = directory.join("config.toml");
        fs::create_dir_all(&directory).unwrap();

        assert!(read_config(&path).notifications);
        write_client_value(&path, NOTIFICATIONS_KEY, toml_edit::value(false)).unwrap();
        assert!(!read_config(&path).notifications);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn keep_running_after_quit_defaults_on_and_round_trips() {
        let directory = std::env::temp_dir().join(format!(
            "condr-client-keep-running-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let path = directory.join("config.toml");
        fs::create_dir_all(&directory).unwrap();

        assert!(read_config(&path).keep_running_after_quit);
        write_client_value(&path, KEEP_RUNNING_AFTER_QUIT_KEY, toml_edit::value(false)).unwrap();
        assert!(!read_config(&path).keep_running_after_quit);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn new_tab_opens_defaults_to_a_terminal_and_round_trips() {
        let directory = std::env::temp_dir().join(format!(
            "condr-client-new-tab-opens-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let path = directory.join("config.toml");
        fs::create_dir_all(&directory).unwrap();

        assert_eq!(read_config(&path).new_tab_opens, OpensAs::Terminal);
        let write = |value: &str| {
            write_client_value(&path, NEW_TAB_OPENS_KEY, toml_edit::value(value)).unwrap();
            read_config(&path).new_tab_opens
        };
        assert_eq!(write(OpensAs::Chat.as_str()), OpensAs::Chat);
        assert_eq!(write("a later build's"), OpensAs::Terminal);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn enter_steers_by_default_and_what_it_does_round_trips() {
        let directory = std::env::temp_dir().join(format!(
            "condr-client-default-send-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let path = directory.join("config.toml");
        fs::create_dir_all(&directory).unwrap();

        assert_eq!(read_config(&path).default_send, DefaultSend::Steer);
        let write = |value: &str| {
            write_client_value(&path, DEFAULT_SEND_KEY, toml_edit::value(value)).unwrap();
            read_config(&path).default_send
        };
        assert_eq!(write(DefaultSend::Queue.as_str()), DefaultSend::Queue);
        assert_eq!(write("a later build's"), DefaultSend::Steer);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn copy_on_select_defaults_off_and_round_trips() {
        let directory = std::env::temp_dir().join(format!(
            "condr-client-copy-on-select-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let path = directory.join("config.toml");
        fs::create_dir_all(&directory).unwrap();

        assert!(!read_config(&path).copy_on_select);
        write_value(
            &path,
            &TERMINAL_TABLE,
            COPY_ON_SELECT_KEY,
            toml_edit::value(true),
        )
        .unwrap();
        assert!(read_config(&path).copy_on_select);
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn sidebar_entries_default_shown_and_round_trip() {
        let directory = std::env::temp_dir().join(format!(
            "condr-client-sidebar-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let path = directory.join("config.toml");
        fs::create_dir_all(&directory).unwrap();

        assert_eq!(
            read_config(&path).sidebar_entries,
            SidebarEntries::default()
        );
        write_values(
            &path,
            &SIDEBAR_TABLE,
            vec![
                ("experts", toml_edit::value(false)),
                ("tasks", toml_edit::value("broken")),
            ],
        )
        .unwrap();
        assert_eq!(
            read_config(&path).sidebar_entries,
            SidebarEntries {
                search: true,
                tasks: true,
                experts: false,
                ports: true,
            },
            "a hidden row stays hidden; a malformed one shows"
        );
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_fonts_round_trip_apart_and_tolerate_bad_values() {
        let directory = std::env::temp_dir().join(format!(
            "condr-client-fonts-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let path = directory.join("config.toml");
        fs::create_dir_all(&directory).unwrap();

        assert_eq!(read_config(&path).fonts, Fonts::default());

        let write = |table: &[&str], family: &str, size: i64| {
            write_value(&path, table, FONT_FAMILY_KEY, family.into()).unwrap();
            write_value(&path, table, FONT_SIZE_KEY, toml_edit::value(size)).unwrap();
        };
        let font = |family: &'static str, size| FontSetting {
            family: family.into(),
            size,
        };
        write(&INTERFACE_TABLE, "Inter", 16);
        write(&TERMINAL_TABLE, "Cascadia Mono", 15);
        assert_eq!(
            read_config(&path).fonts,
            Fonts {
                interface: font("Inter", 16.),
                code: font("Cascadia Mono", 15.),
            }
        );
        let saved = fs::read_to_string(&path).unwrap();
        assert!(
            saved.contains("[client.terminal]") && saved.contains("[client.interface]"),
            "each font must live in its own table:\n{saved}"
        );

        write(&INTERFACE_TABLE, "   ", 1);
        write(&TERMINAL_TABLE, "   ", 1000);
        assert_eq!(
            read_config(&path).fonts,
            Fonts {
                interface: font("", 10.),
                code: font("", 24.),
            }
        );
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn color_schemes_round_trip_and_default_to_empty() {
        let directory = std::env::temp_dir().join(format!(
            "condr-client-color-scheme-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let path = directory.join("config.toml");
        fs::create_dir_all(&directory).unwrap();

        assert_eq!(read_config(&path).dark_color_scheme, "");
        assert_eq!(read_config(&path).light_color_scheme, "");
        write_value(
            &path,
            &TERMINAL_TABLE,
            DARK_COLOR_SCHEME_KEY,
            "Gruvbox Dark".into(),
        )
        .unwrap();
        write_value(
            &path,
            &TERMINAL_TABLE,
            LIGHT_COLOR_SCHEME_KEY,
            "Gruvbox Light".into(),
        )
        .unwrap();
        let config = read_config(&path);
        assert_eq!(config.dark_color_scheme, "Gruvbox Dark");
        assert_eq!(config.light_color_scheme, "Gruvbox Light");
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn code_theme_round_trips_and_defaults() {
        let directory = std::env::temp_dir().join(format!(
            "condr-client-code-theme-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let path = directory.join("config.toml");
        fs::create_dir_all(&directory).unwrap();

        assert_eq!(read_config(&path).code_theme, "");
        write_value(&path, &CODE_TABLE, CODE_THEME_KEY, "Dracula".into()).unwrap();
        assert_eq!(read_config(&path).code_theme, "Dracula");
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn open_in_choices_round_trip_and_tolerate_a_bad_entry() {
        let directory = std::env::temp_dir().join(format!(
            "condr-client-open-in-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let path = directory.join("config.toml");
        fs::create_dir_all(&directory).unwrap();
        fs::write(
            &path,
            "[client]\nappearance = 'dark'\n\n[[client.editors]]\nname = 'Helix'\ncommand = ['wezterm', 'start', 'hx']\n",
        )
        .unwrap();

        assert_eq!(read_config(&path).default_editor, None);
        assert!(read_config(&path).workspace_editors.is_empty());
        assert_eq!(
            read_config(&path).custom_editors,
            [CustomEditor {
                name: "Helix".into(),
                command: "wezterm start hx".into(),
            }]
        );

        let mut saved = toml_edit::ArrayOfTables::new();
        let mut table = toml_edit::Table::new();
        table["root"] = toml_edit::value("/repo/a");
        table["editor"] = toml_edit::value("zed");
        saved.push(table);
        write_values(
            &path,
            &["client"],
            vec![
                (EDITOR_KEY, toml_edit::value("zed")),
                (WORKSPACE_EDITORS_KEY, toml_edit::Item::ArrayOfTables(saved)),
            ],
        )
        .unwrap();

        assert_eq!(read_config(&path).default_editor.as_deref(), Some("zed"));
        assert_eq!(
            read_config(&path).workspace_editors,
            BTreeMap::from([(PathBuf::from("/repo/a"), "zed".to_owned())])
        );
        assert_eq!(read_config(&path).appearance, Appearance::Dark);
        assert_eq!(read_config(&path).custom_editors.len(), 1);

        // Settings' edit goes to the list on disk, an entry added there by hand included,
        // and writes the array of 0.3.5 as the line it now is.
        let mut text = fs::read_to_string(&path).unwrap();
        text.push_str("\n[[client.editors]]\nname = 'By hand'\ncommand = 'edit --wait'\n");
        fs::write(&path, text).unwrap();
        edit_saved_editors(&path, |editors| {
            editors.push(CustomEditor {
                name: "Added".into(),
                command: r#"edit "C:\a b" {path}"#.into(),
            });
        })
        .unwrap();
        let editors = read_config(&path).custom_editors;
        let editors = editors
            .iter()
            .map(|editor| (editor.name.as_str(), editor.command.as_str()))
            .collect::<Vec<_>>();
        assert_eq!(
            editors,
            [
                ("Helix", "wezterm start hx"),
                ("By hand", "edit --wait"),
                ("Added", r#"edit "C:\a b" {path}"#),
            ]
        );

        // A custom entry missing its command is a load error, not a silent drop, so the
        // user learns why their editor is not in the menu.
        fs::write(&path, "[[client.editors]]\nname = 'Broken'\n").unwrap();
        assert!(
            read_config(&path)
                .error
                .unwrap()
                .contains("[[client.editors]]")
        );
        assert!(read_config(&path).editors_error.is_some());
        let broken = fs::read_to_string(&path).unwrap();
        assert!(edit_saved_editors(&path, Vec::clear).is_err());
        assert_eq!(fs::read_to_string(&path).unwrap(), broken, "left alone");
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn the_file_managers_commands_are_read_apart() {
        let directory = std::env::temp_dir().join(format!(
            "condr-client-file-manager-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let path = directory.join("config.toml");
        fs::create_dir_all(&directory).unwrap();
        for (text, open, reveal) in [
            ("", "", ""),
            ("open = ' files '\nreveal = 7", "files", ""),
            (
                "reveal = 'files /select={path}'",
                "",
                "files /select={path}",
            ),
        ] {
            fs::write(&path, format!("[client.file_manager]\n{text}\n")).unwrap();
            let read = read_config(&path).file_manager;
            assert_eq!((read.open.as_str(), read.reveal.as_str()), (open, reveal));
        }
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn saving_keeps_a_hand_edited_config_readable() {
        let directory = std::env::temp_dir().join(format!(
            "condr-client-handedit-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        let path = directory.join("config.toml");
        fs::create_dir_all(&directory).unwrap();
        let original = "\
# Which endpoint this Server listens on.
[server]
listen = '127.0.0.1:4242'   # keep the port in sync with the client

[client]
# Pinned so screenshots stay readable.
appearance = 'light'   # was system

# The Linux box in the corner.
[[client.servers]]
name = 'Linux'
address = 'tcp://AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA@127.0.0.1:4242'
";
        fs::write(&path, original).unwrap();

        write_client_value(&path, APPEARANCE_KEY, toml_edit::value("dark")).unwrap();

        let saved = fs::read_to_string(&path).unwrap();
        assert!(
            saved.contains("# Which endpoint this Server listens on."),
            "a hand-written comment must survive a save:\n{saved}"
        );
        assert!(
            saved.contains("# keep the port in sync with the client"),
            "a trailing comment must survive a save:\n{saved}"
        );
        assert!(
            saved.contains("# The Linux box in the corner."),
            "a comment on a rewritten section must survive a save:\n{saved}"
        );
        assert!(
            saved.contains("listen = '127.0.0.1:4242'"),
            "an untouched value must keep its original quoting:\n{saved}"
        );
        assert!(
            saved.contains("# Pinned so screenshots stay readable."),
            "a comment above the rewritten key must survive:\n{saved}"
        );
        assert!(
            saved.contains("# was system"),
            "a trailing comment on the rewritten key must survive:\n{saved}"
        );
        assert_eq!(read_config(&path).appearance, Appearance::Dark);
        assert_eq!(load_saved_servers(&path).unwrap().len(), 1);

        // Rewriting the server list regenerates it from the live connections, so its own
        // entries are reformatted, but nothing around them may be disturbed.
        save_saved_servers(
            &path,
            [SavedServer {
                name: "Linux".into(),
                address: format!("tcp://{}@127.0.0.1:4242", "0".repeat(64)),
                auto_connect: true,
            }],
        )
        .unwrap();
        let saved = fs::read_to_string(&path).unwrap();
        assert!(
            saved.contains("# Which endpoint this Server listens on."),
            "rewriting the server list must not disturb the rest of the file:\n{saved}"
        );
        assert!(
            saved.contains("# Pinned so screenshots stay readable."),
            "rewriting the server list must not disturb the other client keys:\n{saved}"
        );
        assert!(saved.contains("# was system"), "{saved}");
        assert_eq!(load_saved_servers(&path).unwrap().len(), 1);
        fs::remove_dir_all(directory).unwrap();
    }

    /// compat(0.2.6): goes with `rename_toggle_changes`.
    #[test]
    fn a_toggle_changes_binding_becomes_toggle_right_sidebar() {
        let directory = std::env::temp_dir().join(format!(
            "condr-client-toggle-changes-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        fs::create_dir_all(&directory).unwrap();
        let path = directory.join("config.toml");
        let binding = |name| {
            condr_core::read_config_value(&path, &KEYBINDINGS_TABLE, name)
                .unwrap()
                .map(|keys| keys.to_string())
        };

        fs::write(
            &path,
            "[client.keybindings]\ntoggle-sidebar = ['cmd-shift-b'] # mine\ntoggle-changes = ['cmd-shift-c']\n",
        )
        .unwrap();
        rename_toggle_changes(&path).unwrap();
        assert_eq!(binding("toggle-changes"), None);
        assert_eq!(
            binding("toggle-right-sidebar").as_deref(),
            Some(r#"["cmd-shift-c"]"#)
        );
        assert!(
            fs::read_to_string(&path)
                .unwrap()
                .contains("toggle-sidebar = ['cmd-shift-b'] # mine")
        );

        fs::write(
            &path,
            "[client.keybindings]\ntoggle-changes = ['cmd-shift-c']\ntoggle-right-sidebar = []\n",
        )
        .unwrap();
        rename_toggle_changes(&path).unwrap();
        assert_eq!(binding("toggle-changes"), None);
        assert_eq!(binding("toggle-right-sidebar").as_deref(), Some("[]"));

        rename_toggle_changes(&path).unwrap();
        assert_eq!(binding("toggle-right-sidebar").as_deref(), Some("[]"));
        fs::remove_dir_all(directory).unwrap();
    }
}
