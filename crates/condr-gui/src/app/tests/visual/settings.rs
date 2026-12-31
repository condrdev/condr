use super::dock::create_workspace;
use super::*;
use crate::app::left_sidebar::SidebarEntries;
use crate::app::settings::{InviteCopy, PAIRING_PHONE_MAX, SettingsPageId, SettingsTarget};
use crate::app::window_view::{ContentPage, WindowScope};
use gpui_kit::component::theme::ThemeMode;
use gpui_kit::{App, Focusable as _, SharedString};

/// A shell every machine the tests run on has.
const TEST_SHELL: &str = if cfg!(windows) { "cmd" } else { "sh" };

#[test]
fn a_settings_draft_survives_failed_send_and_saved_feedback_stays_on_its_device() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let _writer = window.read(|cx| {
        view.read(cx)
            .connection(1)
            .unwrap()
            .outbox
            .queue
            .clone()
            .unwrap()
    });
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            let mut other = ServerConnection::new(
                2,
                "Other device".into(),
                Endpoint::local(std::env::temp_dir().join("condr-settings-other.sock")),
            );
            // Shown as connected so its pages draw; without a Server id nothing goes out.
            other.status = ConnectionStatus::Connected;
            this.connections.push(other);
            this.open_settings(window, cx);
        });
    });
    window.run_until_parked();
    let settings_view = window.read(|app| view.read(app).settings.clone().unwrap());
    window.update(|_, cx| {
        // General, the first page of every connected Device.
        select_settings_page(&settings_view, SettingsPageId::General, cx);
        view.update(cx, |this, _| {
            let (outgoing, receiver) = std::sync::mpsc::channel();
            drop(receiver);
            this.connection_mut(1).unwrap().outbox.queue = Some(outgoing);
        });
        select_server_shell(&settings_view, "nu".into(), cx);
    });
    window.update(|window, cx| _ = window.draw(cx));
    assert_eq!(window.read(|cx| server_shell(&settings_view, cx)), "nu");
    assert!(window.debug_bounds("settings-save-Shell").is_some());
    assert!(window.debug_bounds("settings-saved-Shell").is_none());

    let (outgoing, receiver) = std::sync::mpsc::channel();
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.connection_mut(1).unwrap().outbox.queue = Some(outgoing);
        });
        select_server_shell(&settings_view, "nu".into(), cx);
    });
    let Ok(ClientMessage::Call(call)) = receiver.try_recv() else {
        panic!("the draft goes as a Call");
    };
    let condr_core::protocol::Request::Admin(condr_core::protocol::AdminRequest::SetServerSetting(
        request,
    )) = call.request
    else {
        panic!("the Call stores a setting");
    };
    assert_eq!(request.setting, ServerSetting::Shell("nu".into()));
    window.update(|window, cx| _ = window.draw(cx));
    assert!(
        window.debug_bounds("settings-saved-Shell").is_none(),
        "saved only once the Server says so"
    );
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            let generation = this.connection(1).unwrap().connect_generation;
            this.handle_incoming(
                1,
                generation,
                Incoming::Answer(condr_core::protocol::Answer::SetServerSetting {
                    id: call.id,
                    request,
                    outcome: Ok(()),
                }),
                cx,
            );
        });
    });
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.debug_bounds("settings-save-Shell").is_none());
    assert!(window.debug_bounds("settings-saved-Shell").is_some());

    window.update(|_, cx| select_settings_device(&settings_view, 2, cx));
    window.update(|window, cx| _ = window.draw(cx));
    assert_eq!(window.read(|cx| server_shell(&settings_view, cx)), "");
    assert!(window.debug_bounds("settings-saved-Shell").is_none());
    window.update(|_, cx| select_server_shell(&settings_view, "fish".into(), cx));
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.debug_bounds("settings-save-Shell").is_some());
    assert!(window.debug_bounds("settings-saved-Shell").is_none());
}

/// ADR 0109: the Server refuses a shell that could start no Pane, and the field says why and
/// keeps what was typed, unsaved, until it is put right.
#[test]
fn a_refused_shell_says_why_beside_its_field_and_stays_unsaved() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|window, cx| view.update(cx, |this, cx| this.open_settings(window, cx)));
    window.run_until_parked();
    let settings_view = window.read(|app| view.read(app).settings.clone().unwrap());
    window.update(|_, cx| select_settings_page(&settings_view, SettingsPageId::General, cx));
    let refused = |window: &mut VisualTestContext| {
        window.read(|app| settings_view.read(app).shell_refused.clone())
    };
    window.update(|window, cx| _ = window.draw(cx));
    let field = window.debug_bounds("text-field-Shell").unwrap();
    let long = std::env::temp_dir().join("condr-no-such-directory/".repeat(4));
    let long = format!("{}/condr-no-such-shell", long.display());
    for (shell, reason) in [
        ("condr-no-such-shell -l", "condr-no-such-shell"),
        ("condr-no-such-shell '\"-l", "quote"),
        (long.as_str(), "condr-no-such-shell"),
    ] {
        let shell = SharedString::from(shell.to_owned());
        window.update(|_, cx| select_server_shell(&settings_view, shell.clone(), cx));
        assert_eq!(refused(window), None, "asked again");
        assert!(wait_until_event_driven(window, |window| refused(window)
            .is_some_and(|text| text.contains(reason))));
        window.update(|window, cx| _ = window.draw(cx));
        assert_eq!(window.read(|cx| server_shell(&settings_view, cx)), shell);
        assert!(window.debug_bounds("settings-refused-Shell").is_some());
        assert_eq!(
            window.debug_bounds("text-field-Shell").unwrap().right(),
            field.right(),
            "{shell} leaves the field where it was"
        );
        assert!(window.debug_bounds("settings-save-Shell").is_some());
        assert!(window.debug_bounds("settings-saved-Shell").is_none());
    }
    let shell = format!("{TEST_SHELL} -x");
    window.update(|_, cx| select_server_shell(&settings_view, format!(" {shell} ").into(), cx));
    assert!(wait_until_event_driven(window, |window| {
        window.update(|window, cx| _ = window.draw(cx));
        window.debug_bounds("settings-saved-Shell").is_some()
    }));
    assert_eq!(refused(window), None);
    assert!(window.debug_bounds("settings-save-Shell").is_none());
    assert_eq!(
        window.read(|cx| server_shell(&settings_view, cx)),
        shell,
        "the field shows what the Server saved"
    );
}

/// ADR 0110: Settings adds, changes and removes the editors `[[client.editors]]` holds, and
/// a new name keeps the projects that open in the editor.
#[test]
fn settings_adds_renames_and_removes_an_editor() {
    let _serial_guard = acquire_visual_test_lock();
    let directory = TestDirectory::new("editors");
    let config_path = directory.0.join("config.toml");
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let project = std::path::PathBuf::from("/project");
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.client_config_path = Some(config_path.clone());
            this.custom_editors.clear();
            this.workspace_editors
                .insert(project.clone(), "Mine".into());
            this.default_editor = Some("Mine".into());
            this.open_settings(window, cx)
        })
    });
    window.run_until_parked();
    let settings_view = window.read(|app| view.read(app).settings.clone().unwrap());
    window.update(|_, cx| select_settings_page(&settings_view, SettingsPageId::ExternalApps, cx));
    let click = |window: &mut VisualTestContext, selector: &'static str| {
        window.run_until_parked();
        window.update(|window, cx| _ = window.draw(cx));
        let bounds = window
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is shown"));
        window.simulate_click(bounds.center(), Modifiers::default());
        window.run_until_parked();
        window.update(|window, cx| _ = window.draw(cx));
    };
    let refused_under = |window: &mut VisualTestContext, field: &'static str| {
        window.run_until_parked();
        window.update(|window, cx| _ = window.draw(cx));
        let error = window.debug_bounds("field-error").expect("it says why");
        let gap = error.top() - window.debug_bounds(field).unwrap().bottom();
        assert!(gap >= px(0.) && gap < px(12.), "{gap:?} below {field}");
    };
    let editors = |window: &mut VisualTestContext| {
        window.read(|app| {
            let editors = view.read(app).custom_editors.iter();
            editors
                .map(|editor| (editor.name.clone(), editor.command.clone()))
                .collect::<Vec<_>>()
        })
    };
    let saved = |window: &mut VisualTestContext| {
        window.run_until_parked();
        config::LoadedConfig::read(Some(config_path.clone()))
    };

    click(window, "add-editor");
    window.simulate_keystrokes("enter");
    refused_under(window, "editor-name");
    window.simulate_input("Mine");
    window.simulate_keystrokes("enter");
    refused_under(window, "editor-command");
    click(window, "editor-command");
    window.simulate_input("condr-no-such-editor");
    window.simulate_keystrokes("enter");
    refused_under(window, "editor-command");
    assert!(editors(window).is_empty(), "nothing refused is kept");
    window.simulate_keystrokes("shift-home");
    window.simulate_input(&format!("{TEST_SHELL} -c {{path}}"));
    window.simulate_keystrokes("enter");
    window.run_until_parked();
    assert!(!window.update(|window, cx| window.has_active_dialog(cx)));
    let mine = ("Mine".to_owned(), format!("{TEST_SHELL} -c {{path}}"));
    assert_eq!(editors(window), std::slice::from_ref(&mine));
    assert_eq!(saved(window).custom_editors.len(), 1);
    assert!(
        wait_until_event_driven(window, |window| window.read(|app| {
            let targets = view.read(app).open_targets.as_deref().unwrap_or_default();
            targets.iter().any(|target| target.id == "Mine")
        })),
        "Open in offers it without a restart"
    );

    // A name already in the list, then the editor's own under a new one.
    click(window, "add-editor");
    window.simulate_input("Mine");
    window.simulate_keystrokes("enter");
    refused_under(window, "editor-name");
    window.update(|window, cx| window.close_all_dialogs(cx));
    click(window, "edit-editor-Mine");
    window.simulate_input("Ours");
    window.simulate_keystrokes("enter");
    assert_eq!(editors(window), [("Ours".to_owned(), mine.1)]);
    let config = saved(window);
    assert_eq!(config.custom_editors[0].name, "Ours");
    assert_eq!(config.workspace_editors[&project], "Ours");
    assert_eq!(config.default_editor.as_deref(), Some("Ours"));

    click(window, "remove-editor-Ours");
    assert!(editors(window).is_empty());
    assert!(saved(window).custom_editors.is_empty());

    // A list that did not load is not Settings' to change.
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.custom_editors = vec![CustomEditor {
                name: "Ours".into(),
                command: TEST_SHELL.into(),
            }];
            this.editors_error = Some("no command".into());
            cx.notify();
        })
    });
    click(window, "add-editor");
    assert!(window.debug_bounds("editors-error").is_some());
    assert!(window.debug_bounds("remove-editor-Ours").is_none());
    assert!(!window.update(|window, cx| window.has_active_dialog(cx)));
}

/// ADR 0110: a file manager's command is checked before it is saved, and emptying the field
/// gives the system its place back.
#[test]
fn a_file_managers_command_is_checked_before_it_is_saved() {
    let _serial_guard = acquire_visual_test_lock();
    let directory = TestDirectory::new("file-manager");
    let config_path = directory.0.join("config.toml");
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.client_config_path = Some(config_path.clone());
            this.open_settings(window, cx)
        })
    });
    window.run_until_parked();
    let settings_view = window.read(|app| view.read(app).settings.clone().unwrap());
    window.update(|_, cx| select_settings_page(&settings_view, SettingsPageId::ExternalApps, cx));
    let commit = |window: &mut VisualTestContext, selector: &'static str, line: &str| {
        window.update(|window, cx| _ = window.draw(cx));
        let field = window.debug_bounds(selector).unwrap();
        window.simulate_click(field.center(), Modifiers::default());
        window.simulate_keystrokes("end shift-home");
        if line.is_empty() {
            window.simulate_keystrokes("backspace");
        } else {
            window.simulate_input(line);
        }
        window.simulate_keystrokes("enter");
        window.run_until_parked();
        window.update(|window, cx| _ = window.draw(cx));
        window.read(|app| view.read(app).file_manager.clone())
    };
    let open = format!("{TEST_SHELL} -c");
    let reveal = format!("{TEST_SHELL} /select,{{path}}");

    assert_eq!(commit(window, "text-field-OpenFolders", &open).open, open);
    assert!(window.debug_bounds("settings-saved-OpenFolders").is_some());
    for refused in ["condr-no-such-files", "\"unclosed"] {
        let files = commit(window, "text-field-RevealFiles", refused);
        assert_eq!((files.open, files.reveal), (open.clone(), String::new()));
        assert!(
            window
                .debug_bounds("settings-refused-RevealFiles")
                .is_some()
        );
    }
    let files = commit(window, "text-field-RevealFiles", &reveal);
    assert!(
        window
            .debug_bounds("settings-refused-RevealFiles")
            .is_none()
    );
    assert_eq!((files.open, files.reveal), (open, reveal.clone()));
    commit(window, "text-field-OpenFolders", "");
    let files = config::LoadedConfig::read(Some(config_path)).file_manager;
    assert_eq!((files.open, files.reveal), (String::new(), reveal));
}

/// The Device section shows one Device at a time, under the picker, and none of a Device
/// that is not connected, while App's pages stay (ADR 0089). The Proxy URL shows only
/// under Manual, and only this machine's proxy reaches the GUI's HTTP client.
#[test]
fn settings_pages_follow_the_device_and_the_proxy_reaches_only_this_machines_client() {
    use crate::http_client::HttpProxy;
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            let mut remote = ServerConnection::new(
                2,
                "Builder".into(),
                Endpoint::parse("ssh://builder@127.0.0.1:2", None).unwrap(),
            );
            remote.status = ConnectionStatus::Connected;
            this.connections.push(remote);
            this.open_settings(window, cx);
        });
    });
    window.run_until_parked();
    let settings_view = window.read(|app| view.read(app).settings.clone().unwrap());
    window.update(|window, cx| _ = window.draw(cx));
    assert_eq!(
        window.read(|app| settings_view.read(app).selected_device),
        1
    );
    assert!(
        window.debug_bounds("dark-color-scheme").is_some(),
        "Settings opens on Appearance"
    );

    // The Device section follows the picker, a row of its own across the navigation;
    // App's pages stay what they are.
    let picker = window.debug_bounds("settings-device").unwrap();
    assert!(picker.size.width > px(200.), "{picker:?}");
    window.simulate_click(picker.center(), Modifiers::default());
    window.run_until_parked();
    window.simulate_keystrokes("down enter");
    window.run_until_parked();
    assert_eq!(
        window.read(|app| settings_view.read(app).selected_device),
        2
    );
    window.update(|_, cx| select_settings_page(&settings_view, SettingsPageId::Agents, cx));
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.debug_bounds("agent-claude-found").is_some());
    window.update(|_, cx| select_settings_page(&settings_view, SettingsPageId::Appearance, cx));
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.debug_bounds("dark-color-scheme").is_some());
    // Licenses opens from About and fills the page rather than a box of its own height.
    window.update(|_, cx| select_settings_page(&settings_view, SettingsPageId::About, cx));
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.debug_bounds("settings-page-back").is_none());
    let view_licenses = window.debug_bounds("about-licenses").unwrap();
    window.simulate_click(view_licenses.center(), Modifiers::default());
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    let licenses = window.debug_bounds("settings-licenses").unwrap();
    let height = window.update(|window, _| window.viewport_size().height);
    assert!(
        licenses.bottom() > height * 0.9,
        "{licenses:?} in {height:?}"
    );
    let back = window.debug_bounds("settings-page-back").unwrap();
    window.simulate_click(back.center(), Modifiers::default());
    window.run_until_parked();
    assert_eq!(
        window.read(|app| settings_view.read(app).page),
        SettingsPageId::About
    );
    window.update(|_, cx| {
        select_settings_page(&settings_view, SettingsPageId::Agents, cx);
        view.update(cx, |this, _| {
            this.connection_mut(2).unwrap().status = ConnectionStatus::Disconnected;
        });
    });
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.debug_bounds("settings-device-offline").is_some());
    assert!(window.debug_bounds("agent-claude-found").is_none());

    // This machine's Network page: a refused URL waits, and its field shows under Manual.
    window.update(|_, cx| {
        select_settings_device(&settings_view, 1, cx);
        select_settings_page(&settings_view, SettingsPageId::Network, cx);
        set_proxy_url(&settings_view, "socks5://proxy:1080".into(), cx);
    });
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.read(|app| settings_view.read(app).proxy_url_refused.is_some()));
    assert!(
        window.debug_bounds("settings-save-ProxyUrl").is_none(),
        "no URL field under System"
    );
    window.update(|_, cx| set_proxy_mode(&settings_view, ProxyMode::Manual, cx));
    assert!(wait_until_event_driven(window, |window| {
        window.read(|app| {
            view.read(app)
                .connection(1)
                .is_some_and(|c| c.model.settings().proxy.mode == ProxyMode::Manual)
        })
    }));
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.debug_bounds("settings-save-ProxyUrl").is_some());
    window.update(|_, cx| set_proxy_url(&settings_view, " http://proxy:8080 ".into(), cx));
    assert!(wait_until_event_driven(window, |window| {
        window.read(|app| {
            view.read(app)
                .connection(1)
                .is_some_and(|c| c.model.settings().proxy.url == "http://proxy:8080")
        })
    }));

    // Only this machine's proxy reaches the GUI's HTTP client.
    let applied = |window: &mut VisualTestContext| {
        window.read(|app| app.try_global::<HttpProxy>().map(|proxy| proxy.0.clone()))
    };
    window.update(|_, cx| {
        cx.set_global(HttpProxy(ProxySetting::default()));
        view.update(cx, |this, cx| {
            let connection = this.connection_mut(2).unwrap();
            let mut settings = connection.model.settings().clone();
            settings.proxy.mode = ProxyMode::None;
            connection
                .put_event(SessionEvent::ServerSettingsChanged { settings })
                .unwrap();
            this.sync_local_settings(2, cx);
        });
    });
    assert_eq!(applied(window), Some(ProxySetting::default()));
    window.update(|_, cx| view.update(cx, |this, cx| this.sync_local_settings(1, cx)));
    assert_eq!(
        applied(window),
        Some(ProxySetting {
            mode: ProxyMode::Manual,
            url: "http://proxy:8080".into(),
        })
    );
}

#[test]
fn listen_submission_distinguishes_invalid_unavailable_and_staged_addresses() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let _writer = window.read(|cx| {
        view.read(cx)
            .connection(1)
            .unwrap()
            .outbox
            .queue
            .clone()
            .unwrap()
    });
    window.update(|window, cx| view.update(cx, |this, cx| this.open_settings(window, cx)));
    window.run_until_parked();
    let settings_view = window.read(|app| view.read(app).settings.clone().unwrap());
    // Pair device: its Connections group, where the Address is, comes last, so the
    // window is tall enough to draw it.
    window.simulate_resize(size(px(900.), px(1400.)));
    window.update(|_, cx| {
        select_settings_page(&settings_view, SettingsPageId::PairDevice, cx);
        view.update(cx, |this, _| {
            let connection = this.connection_mut(1).unwrap();
            connection.admin.listen = Some("127.0.0.1:2637".into());
            let (outgoing, receiver) = std::sync::mpsc::channel();
            drop(receiver);
            connection.outbox.queue = Some(outgoing);
        });
    });
    window.update(|window, cx| _ = window.draw(cx));
    assert_eq!(
        window.read(|cx| server_listen(&settings_view, cx)),
        "127.0.0.1:2637",
        "an untouched field takes the address the Server reports after Settings opened"
    );
    window.update(|_, cx| set_server_listen(&settings_view, "127.0.0.1:2638".into(), cx));
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.debug_bounds("settings-save-Listen").is_some());
    assert!(window.debug_bounds("settings-saved-Listen").is_none());

    window.update(|_, cx| set_server_listen(&settings_view, "127.0.0.1:".into(), cx));
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.read(|cx| settings_view.read(cx).listen_refused));
    assert!(window.debug_bounds("settings-save-Listen").is_some());

    let (outgoing, receiver) = std::sync::mpsc::channel();
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            let connection = this.connection_mut(1).unwrap();
            connection.admin.listen = None;
            connection.outbox.queue = Some(outgoing);
        });
        set_server_listen(&settings_view, "127.0.0.1:2639".into(), cx);
    });
    window.update(|window, cx| _ = window.draw(cx));
    assert_eq!(
        window.read(|cx| server_listen(&settings_view, cx)),
        "127.0.0.1:2639"
    );
    assert!(!window.read(|cx| settings_view.read(cx).listen_refused));
    assert!(window.debug_bounds("settings-save-Listen").is_none());
    assert!(window.debug_bounds("settings-saved-Listen").is_none());
    assert!(matches!(
        receiver.try_recv(),
        Err(std::sync::mpsc::TryRecvError::Empty)
    ));
}

/// The keys that open Settings, and leave it again (ADR 0089).
const SETTINGS_KEYS: &str = if cfg!(target_os = "macos") {
    "cmd-,"
} else {
    "ctrl-,"
};

/// Settings covers the main window, with neither sidebar nor the Tab strip, and ← Back,
/// Escape and the Settings keys each return to what it showed; a theme change keeps it
/// showing (ADR 0089).
#[test]
fn settings_covers_the_main_window_and_each_way_back_returns_to_what_it_showed() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(|cx| {
        gpui_kit::init(cx);
        super::super::super::startup::bind_keys(cx);
    });
    let (view, window, _server) = connected_condr(&mut cx);
    let root = TestDirectory::new("settings-takeover");
    create_workspace(window, &view, &root);
    let showing = |window: &mut VisualTestContext| {
        window.update(|window, cx| _ = window.draw(cx));
        window.debug_bounds("settings-content").is_some()
    };
    let shown_tab = |window: &mut VisualTestContext| {
        window.read(|app| {
            let this = view.read(app);
            let connection = this.connection(1).unwrap();
            let workspace_id = connection.view_workspace.unwrap();
            connection.viewed_tab_id(connection.session().unwrap(), workspace_id)
        })
    };
    let tab = shown_tab(window);
    assert!(tab.is_some());

    let settings_button = window
        .debug_bounds("open-settings")
        .expect("the sidebar should render a Settings button");
    window.simulate_click(settings_button.center(), Modifiers::default());
    window.run_until_parked();
    assert!(showing(window));
    assert_eq!(window.windows().len(), 1, "Settings opens no window");
    for chrome in ["condr-sidebar", "workspace-tabs", "title-sidebar"] {
        assert!(
            window.debug_bounds(chrome).is_none(),
            "{chrome} gives way to Settings"
        );
    }
    assert!(window.debug_bounds("settings-back").is_some());

    window.update(|window, cx| {
        view.update(cx, |this, cx| this.set_appearance(Appearance::Dark, cx));
        _ = window.draw(cx);
    });
    window.run_until_parked();
    assert!(window.update(|_, cx| cx.theme().is_dark()));
    assert!(showing(window), "a theme change keeps Settings showing");

    let back = window.debug_bounds("settings-back").unwrap();
    window.simulate_click(back.center(), Modifiers::default());
    window.run_until_parked();
    assert!(!showing(window));
    assert!(window.debug_bounds("condr-sidebar").is_some());
    assert!(window.read(|app| view.read(app).settings.is_none()));
    assert_eq!(shown_tab(window), tab, "Back returns to the same Tab");

    window.simulate_keystrokes(SETTINGS_KEYS);
    window.run_until_parked();
    assert!(showing(window));
    // Escape in a field leaves the field, and only then Settings.
    let settings = window.read(|app| view.read(app).settings.clone().unwrap());
    window.update(|_, cx| select_settings_page(&settings, SettingsPageId::General, cx));
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    let field = window.read(|app| settings.read(app).shell.input.clone());
    window.update(|window, cx| field.update(cx, |state, cx| state.focus(window, cx)));
    window.simulate_keystrokes("escape");
    window.run_until_parked();
    assert!(showing(window), "Escape in a field leaves the field");
    window.simulate_keystrokes("escape");
    window.run_until_parked();
    assert!(!showing(window), "Escape leaves Settings");

    // From Tasks mode, Settings returns to Tasks mode.
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.show_page(ContentPage::Tasks, window, cx)
        });
    });
    window.simulate_keystrokes(SETTINGS_KEYS);
    window.run_until_parked();
    assert!(showing(window));
    window.simulate_keystrokes(SETTINGS_KEYS);
    window.run_until_parked();
    assert!(!showing(window), "the Settings keys leave it again");
    assert_eq!(
        window.read(|app| view.read(app).main_view().page),
        ContentPage::Tasks
    );
}

/// From a detached window, Settings shows in the main window and brings it forward; a
/// repository's link picks its Device and its group, also while Settings already shows,
/// and a Device that is not connected shows its line while App's pages still work.
#[test]
fn settings_opens_in_the_main_window_from_anywhere_and_links_pick_their_device() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let main_window = window.update(|window, _| window.window_handle());
    let root = TestDirectory::new("settings-from-detached");
    let (workspace_id, _, _) = create_workspace(window, &view, &root);
    let scope = WindowScope::Workspace(1, workspace_id);
    window.update(|window, cx| {
        view.update(cx, |this, cx| this.open_in_new_window(scope, window, cx));
    });
    window.run_until_parked();
    let detached_handle = window
        .read(|app| view.read(app).window_for(scope))
        .expect("the Workspace opens in a window of its own");
    let detached = VisualTestContext::from_window(detached_handle, window).into_mut();
    detached.update(|window, cx| {
        view.update(cx, |this, cx| this.open_settings(window, cx));
    });
    detached.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.debug_bounds("settings-content").is_some());
    assert_eq!(
        window.read(|app| view.read(app).main_view().page),
        ContentPage::Settings
    );
    assert_eq!(
        window.read(|app| app.active_window()),
        Some(main_window),
        "the main window comes forward"
    );
    let settings_view = window.read(|app| view.read(app).settings.clone().unwrap());
    assert_eq!(
        window.read(|app| settings_view.read(app).page),
        SettingsPageId::Appearance
    );

    // Another Device, picked by a repository's link while Settings shows.
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            let mut other = ServerConnection::new(
                2,
                "Other device".into(),
                Endpoint::local(std::env::temp_dir().join("condr-settings-link.sock")),
            );
            other.status = ConnectionStatus::Disconnected;
            this.connections.push(other);
            this.open_settings_at(
                Some(SettingsTarget::Repository(2, workspace_id)),
                window,
                cx,
            );
        });
    });
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    let (device, page, repository) = window.read(|app| {
        let this = settings_view.read(app);
        (this.selected_device, this.page, this.repository)
    });
    assert_eq!(device, 2);
    assert_eq!(page, SettingsPageId::Repositories);
    assert_eq!(repository, Some(workspace_id));
    assert!(
        window.debug_bounds("settings-device-offline").is_some(),
        "a Device that is not connected shows the line in place of its pages"
    );
    window.update(|_, cx| select_settings_page(&settings_view, SettingsPageId::Appearance, cx));
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.debug_bounds("settings-device-offline").is_none());
    assert!(window.debug_bounds("dark-color-scheme").is_some());
}

#[test]
fn what_a_new_tab_opens_is_a_setting_on_the_terminal_and_chat_page() {
    use crate::app::new_chat::OpensAs;
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let opens = |window: &mut VisualTestContext| window.read(|app| view.read(app).new_tab_opens);
    assert_eq!(opens(window), OpensAs::Terminal);
    let settings_button = window.debug_bounds("open-settings").unwrap();
    window.simulate_click(settings_button.center(), Modifiers::default());
    window.run_until_parked();
    let settings_view = window.read(|app| view.read(app).settings.clone().unwrap());
    window
        .update(|_, cx| select_settings_page(&settings_view, SettingsPageId::TerminalAndChat, cx));
    window.update(|window, cx| _ = window.draw(cx));
    let dropdown = window.debug_bounds("setting-new-tab-opens").unwrap();
    window.simulate_click(dropdown.center(), Modifiers::default());
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    window.simulate_keystrokes("down enter");
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    assert_eq!(opens(window), OpensAs::Chat);
    let reset = window
        .debug_bounds("setting-reset-new-tab-opens")
        .expect("a changed value shows its reset button");
    window.simulate_click(reset.center(), Modifiers::default());
    window.run_until_parked();
    assert_eq!(opens(window), OpensAs::Terminal);
}

#[test]
fn what_enter_does_in_a_chat_at_work_is_a_setting_on_the_terminal_and_chat_page() {
    use crate::app::chat::DefaultSend;
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let send = |window: &mut VisualTestContext| window.read(|app| view.read(app).default_send);
    assert_eq!(send(window), DefaultSend::Steer);
    let settings_button = window.debug_bounds("open-settings").unwrap();
    window.simulate_click(settings_button.center(), Modifiers::default());
    window.run_until_parked();
    let settings_view = window.read(|app| view.read(app).settings.clone().unwrap());
    window
        .update(|_, cx| select_settings_page(&settings_view, SettingsPageId::TerminalAndChat, cx));
    window.update(|window, cx| _ = window.draw(cx));
    let dropdown = window.debug_bounds("setting-default-send").unwrap();
    window.simulate_click(dropdown.center(), Modifiers::default());
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    window.simulate_keystrokes("down enter");
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    assert_eq!(send(window), DefaultSend::Queue);
    let reset = window
        .debug_bounds("setting-reset-default-send")
        .expect("a changed value shows its reset button");
    window.simulate_click(reset.center(), Modifiers::default());
    window.run_until_parked();
    assert_eq!(send(window), DefaultSend::Steer);
}

#[test]
fn the_terminal_settings_controls_drive_the_preferences_and_reset() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(|cx| {
        gpui_kit::init(cx);
        super::super::super::startup::bind_keys(cx);
    });
    let (view, window, _server) = connected_condr(&mut cx);
    let owner = view.downgrade();

    let settings_button = window.debug_bounds("open-settings").unwrap();
    window.simulate_click(settings_button.center(), Modifiers::default());
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    let settings_view = window.read(|app| view.read(app).settings.clone().unwrap());
    // Appearance, the first page, tall enough to show the whole page.
    window.simulate_resize(size(px(1100.), px(1000.)));
    window.update(|_, cx| select_settings_page(&settings_view, SettingsPageId::Appearance, cx));
    window.update(|window, cx| _ = window.draw(cx));
    let select_state = window.read(|app| settings_view.read(app).dark_color_scheme.clone());
    let palette = |window: &mut VisualTestContext| {
        window.read(|app| app.global::<TerminalPalette>().background)
    };
    let set_mode = |window: &mut VisualTestContext, mode: &str| {
        window.update(|_, cx| select_appearance(&owner, mode, cx));
        window.run_until_parked();
    };
    set_mode(window, "dark");

    // Dark colors: the real Select, opened by click, filtered by typing, confirmed by Enter.
    let select = window
        .debug_bounds("dark-color-scheme")
        .expect("the Dark colors select should render");
    // The Selects stay inside the page, ending where the Font size stepper does.
    let stepper = window.debug_bounds("code-font-size-increase").unwrap();
    for selector in [
        "interface-font-family",
        "code-font-family",
        "dark-color-scheme",
        "light-color-scheme",
    ] {
        let field = window.debug_bounds(selector).unwrap();
        assert!(
            field.right() <= stepper.right() + px(1.),
            "{selector} overflows the page: {field:?} past {stepper:?}"
        );
    }
    window.simulate_click(select.center(), Modifiers::default());
    window.run_until_parked();
    window.simulate_input("Kanagawa Dragon");
    window.simulate_keystrokes("enter");
    window.run_until_parked();
    assert_eq!(
        window.read(|app| view.read(app).dark_color_scheme.clone()),
        "Kanagawa Dragon",
        "confirming a scheme in the select must store it"
    );
    let expected = crate::color_scheme::palette("Kanagawa Dragon").unwrap();
    assert_eq!(
        palette(window),
        expected.background,
        "the chosen scheme must reach the terminal palette"
    );
    assert_eq!(
        window.read(|app| crate::terminal_element::rgb_value(app.theme().background)),
        crate::terminal_element::rgb_value(expected.background),
        "the interface must take its colours from the scheme"
    );
    assert!(window.read(|app| color_scheme_is_dirty(&owner, ThemeMode::Dark, app)));
    assert!(!window.read(|app| color_scheme_is_dirty(&owner, ThemeMode::Light, app)));

    // Light mode shows the light scheme, its default here.
    set_mode(window, "light");
    let light_default = crate::color_scheme::palette("GitHub Light Default").unwrap();
    assert_eq!(palette(window), light_default.background);

    // Dark colors' reset button shows only while it differs from its default, and puts
    // the preference and the widget both back to Default (ADR 0089).
    window.update(|window, cx| _ = window.draw(cx));
    assert!(
        window
            .debug_bounds("setting-reset-light-color-scheme")
            .is_none()
    );
    let reset = window
        .debug_bounds("setting-reset-dark-color-scheme")
        .expect("a changed value shows its reset button");
    window.simulate_click(reset.center(), Modifiers::default());
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    assert!(
        window
            .debug_bounds("setting-reset-dark-color-scheme")
            .is_none()
    );
    assert_eq!(
        window.read(|app| view.read(app).dark_color_scheme.clone()),
        ""
    );
    assert!(!window.read(|app| color_scheme_is_dirty(&owner, ThemeMode::Dark, app)));
    assert_eq!(
        window.read(|app| select_state.read(app).selected_value().cloned()),
        Some("Default".into()),
        "the select must show Default after a reset"
    );
    set_mode(window, "dark");
    assert_eq!(palette(window), TerminalPalette::default().background);
    set_mode(window, "system");

    // The Preview and Diff Colors: a Select of the same kind, reset back to Default.
    let code_select = window.read(|app| settings_view.read(app).code_theme.clone());
    assert!(
        window.debug_bounds("code-theme").is_some(),
        "the code theme Select should render"
    );
    window.update(|_, cx| select_code_theme(&owner, "Dracula".into(), cx));
    assert!(window.read(code_theme_is_dirty));
    window.update(|window, cx| reset_code_theme(&owner, &code_select, window, cx));
    window.run_until_parked();
    assert_eq!(window.read(selected_code_theme), "");
    assert!(!window.read(code_theme_is_dirty));
    assert_eq!(
        window.read(|app| code_select.read(app).selected_value().cloned()),
        Some("Default".into()),
        "the code theme Select must show Default after a reset"
    );

    // The two fonts (ADR 0116): Default shows first; the bundled family named is a choice of
    // its own (ADR 0101). Neither touches the other. The tests' text system gives every
    // family one font, so what the system font is called there says nothing.
    let drawn_family = |font_use| {
        move |app: &gpui_kit::App| match font_use {
            FontUse::Interface => app.theme().font_family.clone(),
            FontUse::Code => app.theme().mono_font_family.clone(),
        }
    };
    for (font_use, other, reset) in [
        (
            FontUse::Interface,
            FontUse::Code,
            "setting-reset-interface-font-family",
        ),
        (
            FontUse::Code,
            FontUse::Interface,
            "setting-reset-code-font-family",
        ),
    ] {
        let chosen = |app: &gpui_kit::App| view.read(app).fonts[font_use].family.clone();
        let dirty = |app: &gpui_kit::App| font_family_is_dirty(&owner, font_use, app);
        let shown = |app: &gpui_kit::App| font_family(&settings_view, font_use, app);
        let others = window.read(|app| view.read(app).fonts[other].clone());
        assert_eq!(window.read(shown), Some("".into()));
        window.update(|_, cx| {
            let bundled = crate::fonts::DEFAULT_FAMILY.into();
            select_font_family(&settings_view, font_use, bundled, cx)
        });
        assert_eq!(window.read(chosen), crate::fonts::DEFAULT_FAMILY);
        assert_eq!(
            window.read(drawn_family(font_use)),
            crate::fonts::DEFAULT_FAMILY
        );
        assert!(window.read(dirty));
        // A family this machine lacks stays chosen, says so, and draws with the default.
        let missing = gpui_kit::SharedString::from("Condr Missing Font");
        window.update(|_, cx| select_font_family(&settings_view, font_use, missing.clone(), cx));
        assert_eq!(window.read(chosen), missing);
        if font_use == FontUse::Code {
            assert_eq!(
                window.read(drawn_family(font_use)),
                crate::fonts::DEFAULT_FAMILY,
                "a missing family must not leave a terminal's grid to a proportional fallback"
            );
        }
        assert_eq!(
            window.read(|app| crate::fonts::drawn(font_use, &missing, app).1),
            Some(crate::fonts::Substitution::NotInstalled)
        );
        // Its reset button puts the preference and the dropdown back to Default.
        window.update(|window, cx| _ = window.draw(cx));
        let reset = window
            .debug_bounds(reset)
            .expect("a chosen font shows its reset button");
        window.simulate_click(reset.center(), Modifiers::default());
        window.run_until_parked();
        assert_eq!(window.read(chosen), "");
        assert!(!window.read(dirty));
        assert_eq!(
            window.read(shown),
            Some("".into()),
            "the dropdown must show Default after a reset"
        );
        assert_eq!(
            window.read(|app| view.read(app).fonts[other].clone()),
            others
        );
    }

    // Shell: the General page edits the selected Device; the Server stores the value and
    // reports it back, so the connection's settings follow the field.
    assert_eq!(
        window.read(|app| settings_view.read(app).selected_device),
        1,
        "Settings starts on this machine"
    );
    window.update(|_, cx| select_settings_device(&settings_view, 1, cx));
    assert_eq!(window.read(|app| server_shell(&settings_view, app)), "");
    let typed = format!(" {TEST_SHELL} ");
    window.update(|_, cx| select_server_shell(&settings_view, typed.clone().into(), cx));
    assert_eq!(
        window.read(|app| server_shell(&settings_view, app)),
        typed,
        "the field keeps what was typed"
    );
    assert!(
        wait_until_event_driven(window, |window| {
            window.read(|app| {
                view.read(app)
                    .connection(1)
                    .is_some_and(|connection| connection.model.settings().shell == TEST_SHELL)
            })
        }),
        "the Server must store the trimmed shell and publish it"
    );
    window.update(|_, cx| select_server_shell(&settings_view, "".into(), cx));
    assert!(wait_until_event_driven(window, |window| {
        window.read(|app| {
            view.read(app)
                .connection(1)
                .is_some_and(|connection| connection.model.settings().shell.is_empty())
        })
    }));

    // Font size: the real stepper buttons, one pixel per click, clamped to the bounds. The
    // interface's is the size of `text_sm`, 14 px of the theme's 16.
    for (font_use, decrease, increase) in [
        (
            FontUse::Code,
            "code-font-size-decrease",
            "code-font-size-increase",
        ),
        (
            FontUse::Interface,
            "interface-font-size-decrease",
            "interface-font-size-increase",
        ),
    ] {
        let default_size = FontSetting::DEFAULT_SIZE;
        let drawn = |window: &mut VisualTestContext| {
            window.read(|app| match font_use {
                FontUse::Interface => app.theme().font_size * 0.875,
                FontUse::Code => app.theme().mono_font_size,
            })
        };
        let click = |window: &mut VisualTestContext, button| {
            window.update(|window, cx| _ = window.draw(cx));
            let button = window.debug_bounds(button).expect("the stepper renders");
            window.simulate_click(button.center(), Modifiers::default());
            window.run_until_parked();
        };
        click(window, decrease);
        assert_eq!(
            window.read(|app| font_size(&settings_view, font_use, app)),
            f64::from(default_size - 1.)
        );
        assert_eq!(drawn(window), px(default_size - 1.));
        click(window, increase);
        click(window, increase);
        assert_eq!(drawn(window), px(default_size + 1.));
        window.update(|_, cx| step_font_size(&settings_view, font_use, -100., cx));
        assert_eq!(
            drawn(window),
            px(font_use.min_size()),
            "stepping never leaves the allowed range"
        );
        window.update(|_, cx| {
            select_font_size(&settings_view, font_use, f64::from(default_size), cx)
        });
        assert_eq!(drawn(window), px(default_size));
    }
    window.update(|window, cx| _ = window.draw(cx));

    // Agents: opening Settings asked the Server for every agent's hooks state, and the
    // Agent integrations page renders those rows without reading the window entity
    // re-entrantly.
    assert!(
        wait_until_event_driven(window, |window| {
            window.read(|app| {
                view.read(app).connection(1).is_some_and(|connection| {
                    connection.agents.hooks.len() == condr_core::AgentKind::ALL.len()
                })
            })
        }),
        "every agent's hooks state must arrive from the Server"
    );
    window.update(|_, cx| select_settings_page(&settings_view, SettingsPageId::Agents, cx));
    window.update(|window, cx| _ = window.draw(cx));
    window.run_until_parked();
    assert!(window.debug_bounds("agent-claude-found").is_some());
}
#[test]
fn chosen_appearance_persists_and_survives_gui_restart() {
    let _serial_guard = acquire_visual_test_lock();
    let directory = TestDirectory::new("client-appearance");
    let config_path = directory.0.join("config.toml");
    let (server, endpoint) = start_server();

    {
        let mut cx = TestAppContext::single();
        cx.update(gpui_kit::init);
        let initial = ClientConnection::connect(&endpoint, "condr-test").unwrap();
        let view_holder = Rc::new(RefCell::new(None));
        let view_holder_for_window = view_holder.clone();
        let (_root, window) = cx.add_window_view(|window, cx| {
            let view = cx.new(|cx| {
                Condr::new(
                    endpoint.clone(),
                    Some(Ok(initial)),
                    config::LoadedConfig::read(Some(config_path.clone())),
                    gui_state::LoadedState::default(),
                    window,
                    cx,
                )
            });
            view_holder_for_window.borrow_mut().replace(view.clone());
            Root::new(view, window, cx)
        });
        let view = view_holder.borrow_mut().take().unwrap();
        assert!(
            window.update(|_, cx| cx.theme().is_dark()),
            "a fresh config starts dark"
        );

        let config_lock = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(directory.0.join("config.toml.lock"))
            .unwrap();
        config_lock.lock().unwrap();
        // UI callbacks must return while another process owns the config transaction.
        for appearance in [Appearance::Light, Appearance::Dark, Appearance::Light] {
            window.update(|_, cx| {
                view.update(cx, |this, cx| this.set_appearance(appearance, cx));
            });
        }
        window.update(|_, cx| {
            view.update(cx, |this, cx| {
                this.set_font(
                    FontUse::Code,
                    FontSetting {
                        family: "Cascadia Mono".into(),
                        size: 18.,
                    },
                    cx,
                )
            });
        });
        assert!(!window.update(|_, cx| cx.theme().is_dark()));
        assert!(
            window.read(|app| view.read(app).last_error.is_none()),
            "saving the appearance must not report a config error"
        );
        assert!(!config_path.exists());
        drop(config_lock);
        // Quitting before a task or debounce runs must flush the ordered queue.
        cx.quit();
        assert!(
            std::fs::read_to_string(&config_path)
                .unwrap()
                .contains("appearance = \"light\""),
            "the appearance must reach the client config file"
        );
        assert!(
            std::fs::read_to_string(&config_path)
                .unwrap()
                .contains("font_size = 18.0")
        );
    }

    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    assert!(
        !cx.update(|cx| cx.theme().is_dark()),
        "gpui_kit::init starts every process in Light"
    );
    let initial = ClientConnection::connect(&endpoint, "condr-test").unwrap();
    let view_holder = Rc::new(RefCell::new(None));
    let view_holder_for_window = view_holder.clone();
    let (_root, window) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| {
            Condr::new(
                endpoint,
                Some(Ok(initial)),
                config::LoadedConfig::read(Some(config_path)),
                gui_state::LoadedState::default(),
                window,
                cx,
            )
        });
        view_holder_for_window.borrow_mut().replace(view.clone());
        Root::new(view, window, cx)
    });
    let view = view_holder.borrow_mut().take().unwrap();
    assert!(
        !window.update(|_, cx| cx.theme().is_dark()),
        "a restarted GUI must restore the saved appearance, not the dark default"
    );
    assert_eq!(
        window.read(|app| view.read(app).appearance),
        Appearance::Light
    );
    drop(server);
}

#[test]
fn font_changes_reach_the_config_once_the_debounce_elapses() {
    let _serial_guard = acquire_visual_test_lock();
    let directory = TestDirectory::new("client-font-debounce");
    let config_path = directory.0.join("config.toml");
    let (server, endpoint) = start_server();

    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let initial = ClientConnection::connect(&endpoint, "condr-test").unwrap();
    let view_holder = Rc::new(RefCell::new(None));
    let view_holder_for_window = view_holder.clone();
    let (_root, window) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| {
            Condr::new(
                endpoint.clone(),
                Some(Ok(initial)),
                config::LoadedConfig::read(Some(config_path.clone())),
                gui_state::LoadedState::default(),
                window,
                cx,
            )
        });
        view_holder_for_window.borrow_mut().replace(view.clone());
        Root::new(view, window, cx)
    });
    let view = view_holder.borrow_mut().take().unwrap();

    // Two quick edits: the file is written once, with the last value, and only
    // after the debounce, so typing does not hit the disk per keystroke.
    for family in ["Cascadia", "Cascadia Mono"] {
        window.update(|_, cx| {
            view.update(cx, |this, cx| {
                this.set_font(
                    FontUse::Code,
                    FontSetting {
                        family: family.into(),
                        size: 1.,
                    },
                    cx,
                )
            });
        });
    }
    window.run_until_parked();
    assert!(
        !config_path.exists(),
        "the config must not be written before the debounce elapses"
    );
    window.executor().advance_clock(Duration::from_secs(1));
    window.run_until_parked();
    let saved = std::fs::read_to_string(&config_path).unwrap();
    assert!(
        saved.contains("font_family = \"Cascadia Mono\""),
        "the last font must be saved:\n{saved}"
    );
    assert!(
        !saved.contains("\"Cascadia\"\n"),
        "the intermediate value must never reach the file:\n{saved}"
    );
    assert!(
        saved.contains(&format!("font_size = {:.1}", FontUse::Code.min_size())),
        "the saved size is the normalized one:\n{saved}"
    );

    // Back to the default family: it leaves the file, so a later default reaches it.
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.set_font(FontUse::Code, FontSetting::default(), cx);
            this.set_font(
                FontUse::Interface,
                FontSetting {
                    size: 16.,
                    ..FontSetting::default()
                },
                cx,
            );
        });
    });
    window.executor().advance_clock(Duration::from_secs(1));
    window.run_until_parked();
    let saved = std::fs::read_to_string(&config_path).unwrap();
    assert!(
        !saved.contains("font_family") && saved.contains("font_size"),
        "the default family must not be saved, the size still is:\n{saved}"
    );
    assert!(
        saved.contains("[client.interface]\nfont_size = 16.0"),
        "each font waits for its own save:\n{saved}"
    );
    drop(server);
}

#[test]
fn the_mode_dropdown_reads_and_writes_the_appearance() {
    let _serial_guard = acquire_visual_test_lock();
    let directory = TestDirectory::new("client-dropdown");
    let config_path = directory.0.join("config.toml");
    let (server, endpoint) = start_server();

    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let initial = ClientConnection::connect(&endpoint, "condr-test").unwrap();
    let view_holder = Rc::new(RefCell::new(None));
    let view_holder_for_window = view_holder.clone();
    let (_root, window) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| {
            Condr::new(
                endpoint.clone(),
                Some(Ok(initial)),
                config::LoadedConfig::read(Some(config_path.clone())),
                gui_state::LoadedState::default(),
                window,
                cx,
            )
        });
        view_holder_for_window.borrow_mut().replace(view.clone());
        Root::new(view, window, cx)
    });
    let view = view_holder.borrow_mut().take().unwrap();
    let owner = view.downgrade();

    assert_eq!(
        window.read(|app| selected_appearance(&owner, app)),
        "dark",
        "the dropdown starts on the stored preference, the dark default"
    );

    window.update(|_, cx| select_appearance(&owner, "light", cx));
    window.run_until_parked();
    assert_eq!(
        window.read(|app| selected_appearance(&owner, app)),
        "light",
        "choosing an option must move the dropdown to it"
    );
    assert!(!window.update(|_, cx| cx.theme().is_dark()));
    assert!(
        std::fs::read_to_string(&config_path)
            .unwrap()
            .contains("appearance = \"light\""),
        "choosing an option must reach the client config file"
    );

    // The dropdown hands back whatever string its option carried, so an option that no
    // longer matches an Appearance must land on the default rather than on nothing.
    window.update(|_, cx| select_appearance(&owner, "solarized", cx));
    assert_eq!(window.read(|app| selected_appearance(&owner, app)), "dark");
    drop(server);
}

/// The Preview and Diff Panes paint with the code theme (ADR 0032): Default follows the
/// GUI's mode, and a chosen theme is saved, reaches Kit's editor background and holds
/// across a mode change.
#[test]
fn the_code_theme_dropdown_reaches_the_editor_and_default_follows_the_mode() {
    let _serial_guard = acquire_visual_test_lock();
    let directory = TestDirectory::new("client-code-theme");
    let config_path = directory.0.join("config.toml");
    let (server, endpoint) = start_server();

    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let initial = ClientConnection::connect(&endpoint, "condr-test").unwrap();
    let view_holder = Rc::new(RefCell::new(None));
    let view_holder_for_window = view_holder.clone();
    let (_root, window) = cx.add_window_view(|window, cx| {
        let view = cx.new(|cx| {
            Condr::new(
                endpoint.clone(),
                Some(Ok(initial)),
                config::LoadedConfig::read(Some(config_path.clone())),
                gui_state::LoadedState::default(),
                window,
                cx,
            )
        });
        view_holder_for_window.borrow_mut().replace(view.clone());
        Root::new(view, window, cx)
    });
    let view = view_holder.borrow_mut().take().unwrap();
    let owner = view.downgrade();
    let editor_background = |window: &mut VisualTestContext| {
        window.update(|_, cx| cx.theme().highlight_theme.style.editor_background)
    };

    let github_dark = Some(gpui_kit::rgb(0x0d1117).into());
    let github_light = Some(gpui_kit::rgb(0xffffff).into());

    window.update(|_, cx| select_appearance(&owner, "dark", cx));
    window.run_until_parked();
    assert_eq!(window.read(selected_code_theme), "", "unset is Default");
    assert_eq!(editor_background(window), github_dark);
    window.update(|_, cx| select_appearance(&owner, "light", cx));
    window.run_until_parked();
    assert_eq!(
        editor_background(window),
        github_light,
        "Default follows the mode"
    );

    window.update(|_, cx| select_code_theme(&owner, "Dracula".into(), cx));
    window.run_until_parked();
    assert_eq!(window.read(selected_code_theme), "Dracula");
    assert_eq!(
        editor_background(window),
        Some(gpui_kit::rgb(0x282a36).into()),
        "the chosen theme must reach the editor background"
    );
    assert!(
        std::fs::read_to_string(&config_path)
            .unwrap()
            .contains("theme = \"Dracula\""),
        "choosing a theme must reach the client config file"
    );

    window.update(|_, cx| select_appearance(&owner, "dark", cx));
    window.run_until_parked();
    assert_eq!(
        editor_background(window),
        Some(gpui_kit::rgb(0x282a36).into()),
        "a chosen theme holds across a mode change"
    );

    window.update(|_, cx| select_code_theme(&owner, "".into(), cx));
    window.run_until_parked();
    assert_eq!(editor_background(window), github_dark, "back to Default");
    drop(server);
}

#[test]
fn hooks_reports_replace_their_agents_row_and_errors_clear_on_the_next_report() {
    use condr_core::agent_hooks::{HooksAction, HooksReport, HooksState};
    use condr_core::protocol::{AgentHooks, Answer, Failure};
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            let generation = this.connection(1).unwrap().connect_generation;
            let mut deliver = |outcome| {
                this.handle_incoming(
                    1,
                    generation,
                    Incoming::Answer(Answer::AgentHooks {
                        id: 900,
                        request: AgentHooks {
                            agent: AgentKind::Codex,
                            action: HooksAction::Status,
                        },
                        outcome,
                    }),
                    cx,
                );
            };
            let report = |state, warning: Option<&str>| HooksReport {
                agent: AgentKind::Codex,
                path: std::path::PathBuf::from("hooks.json"),
                state,
                note: None,
                warning: warning.map(str::to_owned),
            };
            deliver(Err(Failure::new("io", "disk full")));
            deliver(Ok(report(HooksState::Missing, None)));
            deliver(Ok(HooksReport {
                agent: AgentKind::Claude,
                ..report(HooksState::Installed, None)
            }));
            deliver(Ok(report(
                HooksState::Installed,
                Some("enable hooks by hand"),
            )));
            let connection = this.connection(1).unwrap();
            assert_eq!(
                connection.agents.hooks_error, None,
                "a report clears the last error"
            );
            assert_eq!(connection.agents.hooks.len(), 2, "one row per agent");
            let codex = connection
                .agents
                .hooks
                .iter()
                .find(|report| report.agent == AgentKind::Codex)
                .unwrap();
            assert_eq!(codex.state, HooksState::Installed);
            assert_eq!(codex.warning.as_deref(), Some("enable hooks by hand"));
        });
    });
}

#[test]
fn the_agent_integrations_page_lists_agents_on_the_machine_first_with_their_hooks_action() {
    use condr_core::agent_hooks::{HooksReport, HooksState};
    use condr_core::protocol::{AgentRequest, Request};
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(|cx| {
        gpui_kit::init(cx);
        super::super::super::startup::bind_keys(cx);
    });
    let (view, window, _server) = connected_condr(&mut cx);
    let settings_button = window.debug_bounds("open-settings").unwrap();
    window.simulate_click(settings_button.center(), Modifiers::default());
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    let settings_view = window.read(|app| view.read(app).settings.clone().unwrap());
    window.update(|_, cx| select_settings_page(&settings_view, SettingsPageId::Agents, cx));
    window.update(|window, cx| _ = window.draw(cx));
    // The Server's own answers land before what this test puts in their place.
    assert!(
        wait_until_event_driven(window, |window| {
            window.read(|app| {
                let agents = &view.read(app).connection(1).unwrap().agents;
                agents.on_path.is_some() && agents.pending.is_empty()
            })
        }),
        "opening the page asks which Agents are on PATH"
    );
    let report = |agent, state| HooksReport {
        agent,
        path: Default::default(),
        state,
        note: None,
        warning: None,
    };
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            let agents = &mut this.connection_mut(1).unwrap().agents;
            agents.on_path = Some(vec![AgentKind::Codex, AgentKind::Goose]);
            agents.hooks = vec![
                report(AgentKind::Claude, HooksState::Missing),
                report(AgentKind::Codex, HooksState::Outdated),
                report(AgentKind::OpenCode, HooksState::Installed),
                report(AgentKind::Goose, HooksState::Unsupported),
            ];
            cx.notify();
        })
    });
    window.update(|window, cx| _ = window.draw(cx));
    let mut drawn = |selector: &'static str| window.debug_bounds(selector);

    // On the machine first, each part in the usual order.
    let tops = [
        "agent-codex-found",
        "agent-goose-found",
        "agent-claude-found",
        "agent-opencode-found",
    ]
    .map(|selector| drawn(selector).unwrap().top());
    assert!(tops.is_sorted(), "{tops:?}");

    // Outdated hooks update or go; an agent without hooks offers neither.
    assert!(drawn("agent-hooks-codex-install").is_some());
    assert!(drawn("agent-hooks-codex-uninstall").is_some());
    assert!(drawn("agent-install-guide-codex").is_none());
    assert!(drawn("agent-hooks-goose-install").is_none());
    assert!(drawn("agent-hooks-goose-uninstall").is_none());

    // One not on the machine links its install page, and its hooks still go in or out.
    assert!(drawn("agent-install-guide-claude").is_some());
    assert!(drawn("agent-hooks-claude-install").is_some());
    assert!(drawn("agent-hooks-claude-uninstall").is_none());
    assert!(drawn("agent-hooks-opencode-install").is_none());
    assert!(drawn("agent-hooks-opencode-uninstall").is_some());

    // The protocol's mark follows the spec, not what is installed.
    assert!(drawn("agent-program-status-claude").is_some());
    assert!(drawn("agent-program-status-cursor").is_none());

    // Opening the page again asks for the Agents alone.
    let received = capture_outgoing(window, &view);
    window.update(|_, cx| {
        select_settings_page(&settings_view, SettingsPageId::Appearance, cx);
        select_settings_page(&settings_view, SettingsPageId::Agents, cx);
    });
    window.run_until_parked();
    let asked: Vec<_> = received
        .try_iter()
        .filter_map(|message| match message {
            ClientMessage::Call(call) => Some(call.request),
            _ => None,
        })
        .collect();
    assert!(
        matches!(
            asked[..],
            [Request::Agent(AgentRequest::ListAvailableAgents(()))]
        ),
        "{asked:?}"
    );
}

#[test]
fn the_condr_skill_sits_above_the_hooks_unless_the_server_refuses_it() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(|cx| {
        gpui_kit::init(cx);
        super::super::super::startup::bind_keys(cx);
    });
    let (view, window, _server) = connected_condr(&mut cx);
    let settings_button = window.debug_bounds("open-settings").unwrap();
    window.simulate_click(settings_button.center(), Modifiers::default());
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    let settings_view = window.read(|app| view.read(app).settings.clone().unwrap());
    window.update(|_, cx| select_settings_page(&settings_view, SettingsPageId::Agents, cx));
    assert!(
        wait_until_event_driven(window, |window| {
            window.read(|app| view.read(app).connection(1).unwrap().agents.skill.is_some())
        }),
        "the Server reports the Skill to Settings"
    );
    window.update(|window, cx| _ = window.draw(cx));
    let skill = window.debug_bounds("condr-skill-state").unwrap();
    let hooks = window.debug_bounds("agent-claude-found").unwrap();
    assert!(skill.top() < hooks.top(), "the Skill comes first");

    // A Server that predates the Skill refuses its status: the group goes.
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.connection_mut(1).unwrap().agents.skill_unsupported = true;
            cx.notify();
        })
    });
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.debug_bounds("condr-skill-state").is_none());
    assert!(window.debug_bounds("agent-claude-found").is_some());
}

#[test]
fn a_long_recent_error_wraps_inside_the_status_card() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(|cx| {
        gpui_kit::init(cx);
        super::super::super::startup::bind_keys(cx);
    });
    let (view, window, _server) = connected_condr(&mut cx);
    let settings_button = window.debug_bounds("open-settings").unwrap();
    window.simulate_click(settings_button.center(), Modifiers::default());
    window.run_until_parked();
    window.simulate_resize(size(px(1280.), px(1000.)));
    let settings_view = window.read(|app| view.read(app).settings.clone().unwrap());
    window.update(|_, cx| select_settings_page(&settings_view, SettingsPageId::General, cx));
    assert!(
        wait_until_event_driven(window, |window| {
            window.read(|app| view.read(app).connection(1).unwrap().admin.health.is_some())
        }),
        "the Server reports its status to a Settings window"
    );
    let drawn_with = |window: &mut VisualTestContext, message: String| {
        window.update(|window, cx| {
            view.update(cx, |this, cx| {
                let health = this.connection_mut(1).unwrap().admin.health.as_mut();
                health.unwrap().recent_errors = vec![condr_core::protocol::ServerLogRecord {
                    at: 0,
                    level: "ERROR".into(),
                    message: message.clone(),
                }];
                cx.notify();
            });
            _ = window.draw(cx);
        });
        window.debug_bounds("recent-errors").unwrap()
    };
    let short = drawn_with(window, "failed".into());
    let long = drawn_with(
        window,
        format!(
            "CreateProcessW \"cmd /k C:{}\" failed",
            "\\a-long-folder".repeat(30)
        ),
    );
    assert_eq!(long.size.width, short.size.width, "no wider than the card");
    assert!(long.size.height > short.size.height * 2., "it wraps");
}

#[test]
fn the_pairing_card_shows_one_code_and_follows_the_route_the_host_and_the_device() {
    use condr_core::protocol::{
        Answer, Failure, SaveListen, SaveP2p, ServerClientInfo, ServerClients, ServerInvite,
    };
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(|cx| {
        gpui_kit::init(cx);
        super::super::super::startup::bind_keys(cx);
    });
    let (view, window, _server) = connected_condr(&mut cx);
    let settings_button = window.debug_bounds("open-settings").unwrap();
    window.simulate_click(settings_button.center(), Modifiers::default());
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    let settings_view = window.read(|app| view.read(app).settings.clone().unwrap());
    assert!(
        wait_until_event_driven(window, |window| {
            window.read(|app| view.read(app).connection(1).unwrap().admin.health.is_some())
        }),
        "the Server reports its status to a Settings window"
    );

    // A partial address stays in the field and never reaches the Server.
    let before = window.read(|app| view.read(app).connection(1).unwrap().admin.listen.clone());
    window.update(|_, cx| set_server_listen(&settings_view, "127.0.0.1:".into(), cx));
    assert_eq!(
        window.read(|app| server_listen(&settings_view, app)),
        "127.0.0.1:"
    );
    window.update(|_, cx| set_server_listen(&settings_view, "not an address".into(), cx));
    window.run_until_parked();
    assert_eq!(
        window.read(|app| view.read(app).connection(1).unwrap().admin.listen.clone()),
        before,
        "an incomplete address is not saved"
    );

    // Nothing reaches this Device yet: the card offers to let devices in.
    let reach = |window: &mut VisualTestContext, listen: bool, p2p: bool| {
        window.update(|_, cx| {
            view.update(cx, |this, _| {
                let connection = this.connection_mut(1).unwrap();
                connection.admin.running_listen = listen.then(|| "0.0.0.0:2637".into());
                connection.admin.listen = connection.admin.running_listen.clone();
                connection.admin.running_p2p = p2p;
                connection.admin.p2p = p2p;
            });
        });
        window.update(|window, cx| _ = window.draw(cx));
    };
    window.update(|_, cx| select_settings_page(&settings_view, SettingsPageId::PairDevice, cx));
    window.simulate_resize(size(px(1280.), px(1000.)));
    reach(window, false, false);
    assert!(window.debug_bounds("pairing-allow").is_some());
    assert!(window.debug_bounds("pairing-show-code").is_none());
    reach(window, true, true);
    assert!(window.debug_bounds("pairing-show-code").is_some());

    // Another command's failure leaves the button's spinner and a restart's reconnect be.
    let requested = |window: &mut VisualTestContext| {
        window.read(|app| view.read(app).connection(1).unwrap().admin.invite_requested)
    };
    let restarting = |window: &mut VisualTestContext| {
        window.read(|app| {
            view.read(app)
                .connection(1)
                .unwrap()
                .reconnect_deadline
                .is_some()
        })
    };
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            let connection = this.connection_mut(1).unwrap();
            connection.admin.invite_requested = true;
            connection.reconnect_deadline = Some(Instant::now() + TEST_TIMEOUT);
            let generation = connection.connect_generation;
            this.handle_incoming(
                1,
                generation,
                Incoming::Message(ServerMessage::Error {
                    message: "Workspace not found".into(),
                }),
                cx,
            );
            this.handle_incoming(
                1,
                generation,
                Incoming::Failure(Failure::new("invalid", "not a valid setting")),
                cx,
            );
        })
    });
    assert!(requested(window) && restarting(window));
    // A refused admin request stops both; so does an answer, below.
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            let generation = this.connection(1).unwrap().connect_generation;
            this.handle_incoming(
                1,
                generation,
                Incoming::Answer(Answer::CreateInvite {
                    id: 1,
                    request: (),
                    outcome: Err(Failure::new(
                        "unavailable",
                        "Condr Cloud could not be reached",
                    )),
                }),
                cx,
            );
        })
    });
    assert!(!requested(window) && !restarting(window));
    // The refusal's toast would cover the card's buttons clicked below.
    window.run_until_parked();
    window.update(|window, cx| window.clear_notifications(cx));
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.connection_mut(1).unwrap().admin.invite_requested = true
        })
    });

    // Condr Cloud answered whenever Peer-to-peer is on, unless `registered` says otherwise.
    let invite_with = |this: &mut Condr,
                       tcp: bool,
                       p2p: bool,
                       registered: bool,
                       secs: u64,
                       cx: &mut gpui_kit::Context<Condr>| {
        let generation = this.connection(1).unwrap().connect_generation;
        this.handle_incoming(
            1,
            generation,
            Incoming::Answer(Answer::CreateInvite {
                id: 1,
                request: (),
                outcome: Ok(ServerInvite {
                    code: Some("K7QF-2M9X".into()),
                    code_registered: p2p && registered,
                    tcp: tcp.then(|| "tcp://key.secret@<host>:2637".into()),
                    p2p: p2p.then(|| "p2p://key.secret".into()),
                    expires_in_secs: secs,
                    hosts: vec![
                        "192.168.1.20".into(),
                        "desk.local".into(),
                        "fd00::5".into(),
                        // Long enough that its caption, not the title, sets the column's width.
                        "fd00:1234:5678:9abc:def0:1234:5678:9abc".into(),
                    ],
                }),
            }),
            cx,
        );
    };
    let invite = |this: &mut Condr, tcp, p2p, secs, cx: &mut gpui_kit::Context<Condr>| {
        invite_with(this, tcp, p2p, true, secs, cx)
    };
    // Peer-to-peer alone, and Condr Cloud did not take the code: no code to enter.
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            invite_with(this, false, true, false, 600, cx)
        })
    });
    window.update(|window, cx| _ = window.draw(cx));
    assert!(!requested(window), "the answer stops the spinner");
    assert!(
        window.debug_bounds("pairing-code").is_some(),
        "the QR code still shows"
    );
    assert!(window.debug_bounds("pairing-code-text").is_none());
    // Both on and Condr Cloud did not take it: the code is for Direct alone.
    window
        .update(|_, cx| view.update(cx, |this, cx| invite_with(this, true, true, false, 600, cx)));
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.debug_bounds("pairing-code-text").is_none());
    let p2p_qr = window.debug_bounds("pairing-code").unwrap();
    window.update(|_, cx| {
        settings_view.update(cx, |this, cx| {
            this.invite_tcp = true;
            cx.notify();
        })
    });
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.debug_bounds("pairing-code-text").is_some());
    assert_eq!(
        window.debug_bounds("pairing-code").unwrap(),
        p2p_qr,
        "the QR code's column keeps its width when Direct's caption shows"
    );
    let set_host = |window: &mut VisualTestContext, host: &str| {
        window.update(|_, cx| {
            view.update(cx, |this, cx| {
                if this.set_invite_host(1, host.into()) {
                    cx.notify();
                }
            })
        });
        window.update(|window, cx| _ = window.draw(cx));
    };
    set_host(window, "fd00:1234:5678:9abc:def0:1234:5678:9abc");
    assert_eq!(
        window.debug_bounds("pairing-code").unwrap(),
        p2p_qr,
        "nor when the longest offered host is picked"
    );
    let widest = window.update(|window, _| PAIRING_PHONE_MAX.to_pixels(window.rem_size()));
    assert!(
        window.debug_bounds("pairing-phone").unwrap().size.width <= widest,
        "a host too long for the caption is cut short, not given the left half's room"
    );
    set_host(window, "192.168.1.20");
    window.update(|_, cx| {
        settings_view.update(cx, |this, cx| {
            this.invite_tcp = false;
            cx.notify();
        })
    });
    window.update(|_, cx| view.update(cx, |this, cx| invite(this, true, true, 600, cx)));
    window.update(|window, cx| _ = window.draw(cx));
    assert_eq!(
        window.read_from_clipboard().and_then(|item| item.text()),
        None,
        "a new code is shown, not copied behind the person's back"
    );
    // One code, the Peer-to-peer one, and a choice because both are on.
    let code = window.debug_bounds("pairing-code").expect("the code");
    assert!(
        code.size.width == code.size.height && code.size.width >= px(160.),
        "{code:?}"
    );
    let route = window.debug_bounds("pairing-route").unwrap();
    let code_text = window
        .debug_bounds("pairing-code-text")
        .expect("the pairing code");
    assert!(
        route.bottom() <= code_text.top(),
        "the choice comes before the code, as on the other computer"
    );
    assert!(
        code_text.right() <= code.left(),
        "the computer's steps come first, the phone's QR code beside them"
    );
    window.simulate_resize(size(px(800.), px(1000.)));
    window.update(|window, cx| _ = window.draw(cx));
    let (qr, cells) = (
        window.debug_bounds("pairing-code").unwrap(),
        window.debug_bounds("pairing-code-text").unwrap(),
    );
    assert!(
        cells.bottom() <= qr.top(),
        "a narrow window puts the phone's half under the computer's"
    );
    window.simulate_resize(size(px(1280.), px(1000.)));
    window.update(|window, cx| _ = window.draw(cx));
    assert!(
        window.debug_bounds("server-invite-host").is_none(),
        "the Peer-to-peer link needs no address"
    );
    let copy_code = window.debug_bounds("pairing-copy-code").unwrap();
    window.simulate_click(copy_code.center(), Modifiers::default());
    window.run_until_parked();
    assert_eq!(
        window
            .read_from_clipboard()
            .and_then(|item| item.text())
            .as_deref(),
        Some("K7QF-2M9X")
    );
    assert_eq!(
        window.read(|app| settings_view.read(app).invite_copied),
        Some(InviteCopy::Code)
    );
    let copy = window.debug_bounds("pairing-copy").unwrap();
    window.simulate_click(copy.center(), Modifiers::default());
    window.run_until_parked();
    assert_eq!(
        window
            .read_from_clipboard()
            .and_then(|item| item.text())
            .as_deref(),
        Some("p2p://key.secret")
    );
    assert_eq!(
        window.read(|app| settings_view.read(app).invite_copied),
        Some(InviteCopy::Link)
    );

    // The TCP link names an address, the likeliest first.
    let tcp = window.debug_bounds("pairing-route-tcp").unwrap();
    window.simulate_click(tcp.center(), Modifiers::default());
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.read(|app| settings_view.read(app).invite_tcp));
    assert!(window.debug_bounds("server-invite-host").is_some());
    assert!(window.debug_bounds("server-invite-hosts").is_some());
    let (tile, copy) = (
        window.debug_bounds("pairing-code").unwrap(),
        window.debug_bounds("pairing-copy").unwrap(),
    );
    assert!(
        copy.top() >= tile.bottom(),
        "the actions sit under both halves: {tile:?} {copy:?}"
    );
    let shown = |window: &mut VisualTestContext| {
        window.read(|app| {
            let tcp = settings_view.read(app).invite_tcp;
            view.read(app)
                .connection(1)
                .unwrap()
                .admin
                .invite
                .clone()
                .unwrap()
                .link(tcp)
        })
    };
    assert_eq!(
        shown(window).as_deref(),
        Some("tcp://key.secret@192.168.1.20:2637")
    );
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            if this.set_invite_host(1, "fd00::5".into()) {
                cx.notify();
            }
        })
    });
    window.update(|window, cx| _ = window.draw(cx));
    assert_eq!(
        shown(window).as_deref(),
        Some("tcp://key.secret@[fd00::5]:2637"),
        "an IPv6 address goes in brackets"
    );
    assert_eq!(
        window.read(|app| settings_view
            .read(app)
            .invite_host
            .read(app)
            .value()
            .to_string()),
        "fd00::5",
        "the field shows the picked address"
    );

    // Any name typed fills the link; an empty field leaves nothing to scan or copy.
    window.update(|window, cx| {
        let input = settings_view.read(cx).invite_host.clone();
        input.update(cx, |input, cx| input.focus(window, cx));
    });
    window.simulate_keystrokes("secondary-a backspace");
    window.simulate_input("studio.lan");
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    assert_eq!(
        shown(window).as_deref(),
        Some("tcp://key.secret@studio.lan:2637")
    );
    window.simulate_keystrokes("secondary-a backspace");
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    assert_eq!(shown(window), None);
    assert!(
        window.debug_bounds("pairing-code").is_none()
            && window.debug_bounds("pairing-copy").is_none(),
        "no code and no Copy without an address"
    );

    // A device the list did not know paired while the code showed: the card names it.
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            let generation = this.connection(1).unwrap().connect_generation;
            let mut clients = this.connection(1).unwrap().admin.clients.clone();
            clients.push(ServerClientInfo {
                name: "Rocky's iPhone".into(),
                fingerprint: "phonefingerprint".into(),
                last_seen: 0,
            });
            this.handle_incoming(
                1,
                generation,
                Incoming::Answer(Answer::ListClients {
                    id: 1,
                    request: (),
                    outcome: Ok(ServerClients {
                        clients,
                        connected: vec!["phonefingerprint".into()],
                    }),
                }),
                cx,
            );
            let connection = this.connection(1).unwrap();
            assert_eq!(
                connection.admin.just_paired.as_deref(),
                Some("Rocky's iPhone")
            );
            assert_eq!(connection.admin.invite, None, "the code is spent");
        });
    });
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.debug_bounds("pairing-show-code").is_some());
    assert!(window.debug_bounds("pairing-code").is_none());

    // An expired code asks for a new one; a Peer-to-peer change voids the shown one.
    window.update(|_, cx| view.update(cx, |this, cx| invite(this, false, true, 0, cx)));
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.read(|app| {
        view.read(app)
            .connection(1)
            .unwrap()
            .admin
            .just_paired
            .is_none()
    }));
    assert!(window.debug_bounds("pairing-code").is_none());
    assert!(window.debug_bounds("pairing-show-code").is_some());
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            invite(this, true, true, 600, cx);
            let generation = this.connection(1).unwrap().connect_generation;
            this.handle_incoming(
                1,
                generation,
                Incoming::Answer(Answer::SaveP2p {
                    id: 1,
                    request: SaveP2p { enabled: true },
                    outcome: Ok(SaveP2p { enabled: true }),
                }),
                cx,
            );
            assert_eq!(
                this.connection(1).unwrap().admin.invite,
                None,
                "a p2p change voids the old invite"
            );
            invite(this, true, false, 600, cx);
            this.handle_incoming(
                1,
                generation,
                Incoming::Answer(Answer::SaveListen {
                    id: 1,
                    request: SaveListen {
                        address: Some("127.0.0.1:2638".into()),
                    },
                    outcome: Ok(SaveListen {
                        address: Some("127.0.0.1:2638".into()),
                    }),
                }),
                cx,
            );
            let connection = this.connection(1).unwrap();
            assert_eq!(connection.admin.listen.as_deref(), Some("127.0.0.1:2638"));
            assert_eq!(
                connection.admin.invite, None,
                "a new port voids the old invite"
            );
        });
    });
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.debug_bounds("pairing-code").is_none());
    assert!(window.debug_bounds("pairing-show-code").is_some());
}

#[test]
fn the_settings_window_draws_its_confirm_dialogs() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(|cx| {
        gpui_kit::init(cx);
        super::super::super::startup::bind_keys(cx);
    });
    let (view, window, _server) = connected_condr(&mut cx);
    let settings_button = window.debug_bounds("open-settings").unwrap();
    window.simulate_click(settings_button.center(), Modifiers::default());
    window.run_until_parked();
    let settings_view = window.read(|app| view.read(app).settings.clone().unwrap());
    // Pair device, where Restart shows while a change waits for it.
    window.update(|_, cx| select_settings_page(&settings_view, SettingsPageId::PairDevice, cx));
    window.update(|window, cx| _ = window.draw(cx));

    // The same confirm the Restart and Revoke buttons open.
    window.update(|window, cx| {
        window.open_alert_dialog(cx, |alert, _, _| alert.confirm().title("Restart Server?"));
    });
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.update(|window, cx| window.has_active_dialog(cx)));
    // Escape reaches the dialog only if it is drawn and focused; otherwise Settings' own
    // Escape leaves it instead. (Confirming for real would restart the
    // in-process test Server through the test binary.)
    window.simulate_keystrokes("escape");
    window.run_until_parked();
    assert_eq!(
        window.read(|app| view.read(app).main_view().page),
        ContentPage::Settings,
        "Escape closed the dialog, not Settings"
    );
    assert!(!window.update(|window, cx| window.has_active_dialog(cx)));

    // Once asked, the page says so until the Server is back.
    window.update(|_, cx| {
        view.update(cx, |this, cx| this.restart_server(1, cx));
    });
    assert!(window.read(|app| {
        view.read(app)
            .connection(1)
            .unwrap()
            .reconnect_deadline
            .is_some()
    }));
}

#[test]
fn only_the_check_button_shows_a_failed_update_check() {
    use crate::app::updates::{CHECK_INTERVAL, FIRST_CHECK_DELAY, UpdateChannel, UpdateState};
    use gpui_kit::http_client::{FakeHttpClient, Response};

    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.set_update_channel(UpdateChannel::Stable, cx)
        })
    });
    let state =
        |window: &mut VisualTestContext| window.read(|app| view.read(app).updates.state().clone());

    // GPUI's test client answers 404: the automatic check only logs it.
    window.executor().advance_clock(FIRST_CHECK_DELAY);
    window.run_until_parked();
    assert_eq!(state(window), UpdateState::Unknown);

    window.update(|_, cx| view.update(cx, |this, cx| this.check_for_updates_now(cx)));
    assert!(window.read(|app| view.read(app).updates.checking()));
    window.run_until_parked();
    assert!(!window.read(|app| view.read(app).updates.checking()));
    assert!(
        matches!(state(window), UpdateState::CheckFailed(_)),
        "a failed Check shows in its row"
    );
    assert!(
        window.read(|app| view.read(app).last_error.is_none()),
        "and only there"
    );

    window.update(|_, cx| {
        cx.set_http_client(FakeHttpClient::create(|_| async {
            Ok(Response::builder()
                .status(200)
                .body("99.0.0\n".into())
                .unwrap())
        }))
    });
    let found = |window: &mut VisualTestContext| matches!(state(window), UpdateState::Available(update) if update.name.as_ref() == "Condr 99.0.0");
    // The next automatic check comes five hours after the last, whatever Check did.
    window.executor().advance_clock(CHECK_INTERVAL);
    window.run_until_parked();
    assert!(found(window), "the automatic checks must repeat");

    // Turning automatic checks off forgets what they found; Check still works.
    window.update(|_, cx| view.update(cx, |this, cx| this.set_auto_check_updates(false, cx)));
    assert_eq!(state(window), UpdateState::Unknown);
    window.update(|_, cx| view.update(cx, |this, cx| this.check_for_updates_now(cx)));
    window.run_until_parked();
    assert!(found(window));
}

/// Where packages download (macOS and Windows), a found build's package downloads, must
/// match its release's `SHA256SUMS`, and goes once the installed build caught up
/// (ADR 0097).
#[test]
fn a_found_update_downloads_its_checked_package() {
    use crate::app::updates::{PackageState, UpdateChannel, UpdateState};
    use gpui_kit::http_client::{FakeHttpClient, Response};
    use std::sync::{Arc, Mutex};

    // The SHA-256 of `abc`.
    const SUM: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let downloads =
        std::env::temp_dir().join(format!("condr-updates-{}-{}", std::process::id(), line!()));
    let _ = std::fs::remove_dir_all(&downloads);
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.updates.downloads = Some(downloads.clone());
            this.set_auto_check_updates(false, cx);
            this.set_update_channel(UpdateChannel::Stable, cx);
        })
    });
    // Every platform's name, so this machine finds its own.
    let sums = [
        "linux-x86_64.AppImage",
        "linux-arm64.AppImage",
        "macos-arm64.dmg",
        "windows-x86_64.exe",
    ]
    .map(|ending| format!("{SUM}  condr-99.0.0-{ending}\n"))
    .concat();
    let (latest, package) = (
        Arc::new(Mutex::new("99.0.0")),
        Arc::new(Mutex::new(b"abd".to_vec())),
    );
    window.update(|_, cx| {
        let (latest, package) = (latest.clone(), package.clone());
        cx.set_http_client(FakeHttpClient::create(move |request| {
            let url = request.uri().to_string();
            let body = if url.ends_with("/version.txt") {
                latest.lock().unwrap().as_bytes().to_vec()
            } else if url.ends_with("/v99.0.0/SHA256SUMS") {
                sums.clone().into_bytes()
            } else {
                package.lock().unwrap().clone()
            };
            async move { Ok(Response::builder().status(200).body(body.into()).unwrap()) }
        }))
    });
    let package_state = |window: &mut VisualTestContext| {
        window.read(|app| match view.read(app).updates.state() {
            UpdateState::Available(update) => Some(update.package.clone()),
            _ => None,
        })
    };
    let pending =
        |window: &mut VisualTestContext| window.read(|app| view.read(app).updates.pending());
    let files = |downloads: &std::path::Path| {
        std::fs::read_dir(downloads).map_or(0, |entries| entries.count())
    };
    let check = |window: &mut VisualTestContext| {
        window.update(|_, cx| view.update(cx, |this, cx| this.check_for_updates_now(cx)));
        window.run_until_parked();
    };

    // A package that is not the published one is never offered.
    check(window);
    assert!(
        matches!(package_state(window), Some(PackageState::Failed(_))),
        "{:?}",
        package_state(window)
    );
    assert!(!pending(window), "a failed download carries no dot");

    *package.lock().unwrap() = b"abc".to_vec();
    window.update(|_, cx| view.update(cx, |this, cx| this.download_update_again(cx)));
    window.run_until_parked();
    let Some(PackageState::Ready(path)) = package_state(window) else {
        panic!("expected a ready package: {:?}", package_state(window));
    };
    assert_eq!(std::fs::read(&path).unwrap(), b"abc");
    assert_eq!(files(&downloads), 1, "only the checked package stays");
    assert!(pending(window), "a ready package shows the dot");

    // The next check downloads a package deleted since, and again one that failed.
    std::fs::remove_file(&path).unwrap();
    *package.lock().unwrap() = b"abd".to_vec();
    check(window);
    assert!(
        matches!(package_state(window), Some(PackageState::Failed(_))),
        "a deleted package downloads again: {:?}",
        package_state(window)
    );
    *package.lock().unwrap() = b"abc".to_vec();
    check(window);
    assert!(
        matches!(package_state(window), Some(PackageState::Ready(_))),
        "a failed download is tried again: {:?}",
        package_state(window)
    );

    // Once the installed build is the newest, what was downloaded goes.
    *latest.lock().unwrap() = "0.0.1";
    check(window);
    assert!(matches!(
        window.read(|app| view.read(app).updates.state().clone()),
        UpdateState::UpToDate(_)
    ));
    assert_eq!(files(&downloads), 0);
    let _ = std::fs::remove_dir_all(&downloads);
}

/// The sidebar's dot points at the update: Settings opens on About's Updates group, and
/// the dot goes until a check finds a newer build again (ADR 0029).
#[test]
fn a_found_update_opens_settings_on_about_once() {
    use crate::app::updates::{CHECK_INTERVAL, UpdateState};
    use gpui_kit::http_client::{FakeHttpClient, Response};

    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(|cx| {
        gpui_kit::init(cx);
        super::super::super::startup::bind_keys(cx);
    });
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|_, cx| {
        cx.set_http_client(FakeHttpClient::create(|_| async {
            Ok(Response::builder()
                .status(200)
                .body("99.0.0\n".into())
                .unwrap())
        }))
    });
    let pending =
        |window: &mut VisualTestContext| window.read(|app| view.read(app).updates.pending());
    let open_settings = |window: &mut VisualTestContext| {
        let button = window.debug_bounds("open-settings").unwrap();
        window.simulate_click(button.center(), Modifiers::default());
        window.run_until_parked();
        window.update(|window, cx| _ = window.draw(cx));
    };
    let close = |window: &mut VisualTestContext| {
        let back = window.debug_bounds("settings-back").unwrap();
        window.simulate_click(back.center(), Modifiers::default());
        window.run_until_parked();
        window.update(|window, cx| _ = window.draw(cx));
    };

    // Without an update, Settings opens on its first page.
    open_settings(window);
    assert!(window.debug_bounds("about-update").is_none());
    close(window);

    window.update(|_, cx| view.update(cx, |this, cx| this.check_for_updates_now(cx)));
    window.run_until_parked();
    assert!(matches!(
        window.read(|app| view.read(app).updates.state().clone()),
        UpdateState::Available(_)
    ));
    assert!(pending(window), "a found update shows the dot");
    window.update(|window, cx| _ = window.draw(cx));

    open_settings(window);
    let row = window
        .debug_bounds("about-update")
        .expect("Settings should open on the update");
    let viewport = window.update(|window, _| window.viewport_size());
    assert!(
        row.bottom() <= viewport.height && row.right() <= viewport.width,
        "the update row should be in view: {row:?} in {viewport:?}"
    );
    let mark = window.debug_bounds("settings-mark").expect("marked");
    assert!(
        mark.contains(&row.center()) && mark.size.height < row.size.height * 2.,
        "the mark is on the update row alone: {mark:?} around {row:?}"
    );
    assert!(!pending(window), "opening Settings clears the dot");
    close(window);

    // Until a check finds it again, Settings opens as usual.
    open_settings(window);
    assert!(window.debug_bounds("about-update").is_none());
    close(window);

    window.executor().advance_clock(CHECK_INTERVAL);
    window.run_until_parked();
    assert!(pending(window), "the next check brings the dot back");

    // In a window too short to show the row, the page scrolls to it.
    window.simulate_resize(size(viewport.width, px(320.)));
    window.update(|window, cx| view.update(cx, |this, cx| this.open_settings(window, cx)));
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    let row = window.debug_bounds("about-update").unwrap();
    let title = window.debug_bounds("settings-page-title").unwrap();
    assert!(
        title.bottom() < row.top() && row.bottom() <= px(320.),
        "the update row should be scrolled into view: {row:?}"
    );

    // The row's title says where the check stands; the mark stays as it changes.
    window.update(|window, cx| {
        view.update(cx, |this, cx| this.check_for_updates_now(cx));
        assert!(view.read(cx).updates.checking());
        _ = window.draw(cx);
    });
    assert!(window.debug_bounds("settings-mark").is_some());
}

/// Settings goes once it is left, whichever page it showed and once it was searched: one
/// that stayed would keep asking its Device how the Server is.
#[test]
fn leaving_settings_lets_it_go() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(|cx| {
        gpui_kit::init(cx);
        super::super::super::startup::bind_keys(cx);
    });
    let (view, window, _server) = connected_condr(&mut cx);
    let draw = |window: &mut VisualTestContext| {
        window.run_until_parked();
        window.update(|window, cx| _ = window.draw(cx));
    };
    let kept = |window: &mut VisualTestContext, page, search: Option<&str>| {
        window.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.open_settings_at(Some(SettingsTarget::Page(page)), window, cx)
            })
        });
        draw(window);
        let settings = window
            .read(|app| view.read(app).settings.as_ref().map(Entity::downgrade))
            .expect("Settings opened");
        if let Some(query) = search {
            window.simulate_input(query);
            window.simulate_keystrokes("down enter");
            draw(window);
            let gone_to = window.read(|app| settings.upgrade().unwrap().read(app).page);
            assert_ne!(gone_to, page, "Enter goes to what was found");
        }
        window.update(|window, cx| view.update(cx, |this, cx| this.close_settings(window, cx)));
        // What the last frame drew holds the view until the next two are drawn.
        draw(window);
        draw(window);
        settings.upgrade().is_some()
    };
    for page in SettingsPageId::APP
        .into_iter()
        .chain(SettingsPageId::DEVICE)
    {
        assert!(!kept(window, page, None), "{page:?} kept Settings");
    }
    let page = SettingsPageId::About;
    assert!(!kept(window, page, Some("theme")), "the search kept it");
}

/// Leaving Settings gives the keyboard back to the Pane it left, and the terminal still
/// takes Server output that lands before the main window draws again (ADR 0089).
#[test]
fn leaving_settings_gives_the_keyboard_back_to_the_terminal_taking_output() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(|cx| {
        gpui_kit::init(cx);
        super::super::super::startup::bind_keys(cx);
    });
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.send_layout(LayoutCommand::CreateWorkspace {
                name: None,
                root_directory: empty_root(),
            });
        });
    });
    let mut pane_id = None;
    assert!(wait_until(window, |window| {
        pane_id = window.read(|app| {
            let session = view.read(app).active_session()?;
            let pane_id = session
                .workspaces()
                .first()?
                .tabs()
                .first()?
                .focused_pane()?
                .id();
            view.read(app).terminal(1, pane_id).map(|_| pane_id)
        });
        pane_id.is_some()
    }));
    let pane_id = pane_id.unwrap();
    window.update(|window, cx| _ = window.draw(cx));

    let settings_button = window.debug_bounds("open-settings").unwrap();
    window.simulate_click(settings_button.center(), Modifiers::default());
    window.run_until_parked();
    window.update(|window, cx| _ = window.draw(cx));
    let back = window.debug_bounds("settings-back").unwrap();
    window.simulate_click(back.center(), Modifiers::default());
    window.run_until_parked();
    assert!(window.update(|window, cx| {
        view.read(cx).panels[&(1, pane_id)]
            .read(cx)
            .focus_handle
            .is_focused(window)
    }));

    // The main window does not draw again before the output arrives.
    let marker = if cfg!(windows) {
        "Write-Host ('CONDR_SETTINGS_' + 'CLOSED')\r"
    } else {
        "printf 'CONDR_SETTINGS_%s\n' CLOSED\r"
    };
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.terminal_command(1, pane_id, TerminalCommand::Text(marker.into()));
        });
    });
    assert!(
        wait_until_event_driven(window, |window| {
            terminal_contains(window, &view, 1, pane_id, "CONDR_SETTINGS_CLOSED")
        }),
        "the terminal stopped taking Server output once Settings closed"
    );
}

/// A key recorded on the Shortcuts page drives the main window at once and lands in
/// `[client.keybindings]` in place of the default; a key without a modifier is refused,
/// Escape cancels without closing Settings, and reset brings the default back (ADR 0063).
#[test]
fn a_recorded_shortcut_drives_the_main_window_and_is_saved() {
    let _serial_guard = acquire_visual_test_lock();
    let directory = TestDirectory::new("recorded-shortcut");
    let config_path = directory.0.join("config.toml");
    let mut cx = TestAppContext::single();
    cx.update(|cx| {
        gpui_kit::init(cx);
        super::super::super::startup::bind_keys(cx);
    });
    let (view, window, _server) = connected_condr(&mut cx);
    let (old_key, new_key) = if cfg!(target_os = "macos") {
        ("cmd-b", "cmd-k")
    } else {
        ("ctrl-shift-b", "ctrl-k")
    };
    let index = crate::app::keymap::all()
        .position(|shortcut| shortcut.name == "toggle-sidebar")
        .unwrap();
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.client_config_path = Some(config_path.clone());
            this.open_settings(window, cx);
        });
    });
    window.run_until_parked();
    let settings_view = window.read(|app| view.read(app).settings.clone().unwrap());
    window.update(|_, cx| select_settings_page(&settings_view, SettingsPageId::Shortcuts, cx));
    window.update(|window, cx| _ = window.draw(cx));
    let edit = window
        .debug_bounds("shortcut-toggle-sidebar-edit")
        .expect("the Shortcuts page lists Toggle sidebar");
    window.simulate_click(edit.center(), Modifiers::default());
    assert_eq!(
        window.read(|app| settings_view.read(app).recording),
        Some(index)
    );

    // Tapping a modifier alone is not a key: the row keeps waiting, with nothing to say.
    window.simulate_modifiers_change(Modifiers {
        control: true,
        ..Modifiers::default()
    });
    window.simulate_modifiers_change(Modifiers::default());
    assert_eq!(
        window.read(|app| settings_view.read(app).recording),
        Some(index)
    );
    assert!(window.read(|app| settings_view.read(app).refusal.is_none()));

    window.simulate_keystrokes("k");
    let refused = window.read(|app| settings_view.read(app).refusal.clone());
    assert!(
        refused.is_some_and(|(row, why)| row == index && why.starts_with("k needs")),
        "a bare letter is refused under its row"
    );
    assert_eq!(
        window.read(|app| settings_view.read(app).recording),
        Some(index),
        "the row keeps waiting"
    );
    let showing = |window: &mut VisualTestContext| {
        window.update(|window, cx| _ = window.draw(cx));
        window.debug_bounds("settings-content").is_some()
    };
    window.simulate_keystrokes("escape");
    assert_eq!(window.read(|app| settings_view.read(app).recording), None);
    assert!(
        showing(window),
        "Escape cancels the recording, not Settings"
    );

    // The Settings keys are a key like any other while a row records (ADR 0089).
    window.simulate_click(edit.center(), Modifiers::default());
    window.simulate_keystrokes(SETTINGS_KEYS);
    assert_eq!(window.read(|app| settings_view.read(app).recording), None);
    assert!(showing(window), "the recording took the Settings keys");
    assert_eq!(
        window.read(|app| view.read(app).keymap.keys[index].clone()),
        vec![gpui_kit::Keystroke::parse(SETTINGS_KEYS).unwrap()]
    );
    let open_settings = crate::app::keymap::all()
        .position(|shortcut| shortcut.name == "open-settings")
        .unwrap();
    window.update(|_, cx| {
        view.update(cx, |this, cx| {
            this.reset_shortcut(index, cx);
            this.reset_shortcut(open_settings, cx);
        })
    });

    window.update(|window, cx| _ = window.draw(cx));
    window.simulate_click(edit.center(), Modifiers::default());
    window.simulate_keystrokes(new_key);
    assert_eq!(window.read(|app| settings_view.read(app).recording), None);
    // Back to the Workspace, whose keys the recorded one now drives.
    window.update(|window, cx| _ = window.draw(cx));
    let back = window.debug_bounds("settings-back").unwrap();
    window.simulate_click(back.center(), Modifiers::default());
    window.run_until_parked();
    let collapsed = |window: &mut VisualTestContext| {
        window.read(|app| view.read(app).main_view().sidebars.collapsed)
    };
    assert!(!collapsed(window));
    // As a Pane would be, something under the window's key context has focus.
    window.update(|window, cx| {
        let focus = view.read(cx).main_view().focus_handle.clone();
        focus.focus(window, cx);
    });
    window.simulate_keystrokes(new_key);
    assert!(collapsed(window), "the recorded key toggles the sidebar");
    window.simulate_keystrokes(old_key);
    assert!(
        collapsed(window),
        "the default key no longer does: the new one replaced it"
    );
    window.simulate_keystrokes(new_key);
    assert!(!collapsed(window));
    assert!(wait_until(window, |_| {
        std::fs::read_to_string(&config_path)
            .is_ok_and(|config| config.contains(&format!("toggle-sidebar = [\"{new_key}\"]")))
    }));

    window.update(|_, cx| view.update(cx, |this, cx| this.reset_shortcut(index, cx)));
    window.simulate_keystrokes(new_key);
    assert!(!collapsed(window), "reset drops the recorded key");
    window.simulate_keystrokes(old_key);
    assert!(collapsed(window), "and gives the default back");
    assert!(wait_until(window, |_| {
        std::fs::read_to_string(&config_path).is_ok_and(|config| !config.contains("toggle-sidebar"))
    }));
}

/// Settings opens in its search field: what is typed replaces the navigation with what it
/// finds, Enter goes there and marks it with the keyboard still in the field, and Escape
/// clears the search before it leaves Settings (ADR 0108).
#[test]
fn the_settings_search_goes_to_a_setting_and_marks_it() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(|cx| {
        gpui_kit::init(cx);
        super::super::super::startup::bind_keys(cx);
    });
    let (view, window, _server) = connected_condr(&mut cx);
    let draw = |window: &mut VisualTestContext| {
        window.run_until_parked();
        window.update(|window, cx| _ = window.draw(cx));
        window.run_until_parked();
        window.update(|window, cx| _ = window.draw(cx));
    };
    window.update(|window, cx| view.update(cx, |this, cx| this.open_settings(window, cx)));
    draw(window);
    let settings = window.read(|app| view.read(app).settings.clone().unwrap());
    let in_field = |window: &mut VisualTestContext| {
        window.update(|window, cx| {
            let focus = settings.read(cx).search.focus_handle(cx);
            focus.is_focused(window)
        })
    };
    assert!(in_field(window), "Settings opens in its search field");
    assert!(window.debug_bounds("settings-device").is_some());

    // The group tells the terminal's size from the code's.
    window.simulate_input("terminal font size");
    draw(window);
    assert!(window.debug_bounds("settings-device").is_none());
    assert!(window.debug_bounds("settings-result-0").is_some());
    assert!(window.debug_bounds("settings-result-1").is_none());
    assert!(window.debug_bounds("settings-mark").is_none());
    window.simulate_keystrokes("enter");
    draw(window);
    let mark = window.debug_bounds("settings-mark").expect("marked");
    let stepper = window
        .debug_bounds("code-font-size-decrease")
        .expect("on its page");
    assert!(mark.contains(&stepper.center()));
    assert!(in_field(window), "the next result is a key away");

    // Clicking in Settings lets the mark go.
    assert!(window.read(|app| settings.read(app).marks_a_setting()));
    let title = window.debug_bounds("settings-page-title").unwrap();
    window.simulate_click(title.center(), Modifiers::default());
    assert!(!window.read(|app| settings.read(app).marks_a_setting()));

    // The Find keys select what the field holds, so typing replaces it. The last row of the
    // longest page is scrolled to.
    window.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-f"
    } else {
        "ctrl-f"
    });
    window.simulate_input("next prompt");
    draw(window);
    window.simulate_keystrokes("enter");
    draw(window);
    let page = |app: &App| settings.read(app).page;
    assert_eq!(window.read(page), SettingsPageId::Shortcuts);
    let content = window.debug_bounds("settings-content").unwrap();
    let mark = window.debug_bounds("settings-mark").expect("marked");
    assert!(
        content.top() < mark.top() && mark.bottom() <= content.bottom(),
        "{mark:?} is in view of {content:?}"
    );

    // Down goes on to the next result, whose row a click takes too.
    window.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-f"
    } else {
        "ctrl-f"
    });
    window.simulate_input("theme");
    draw(window);
    window.simulate_keystrokes("down enter");
    draw(window);
    assert_eq!(window.read(page), SettingsPageId::Appearance);
    let mark = window.debug_bounds("settings-mark").expect("marked");
    let highlight = window.debug_bounds("code-theme").unwrap();
    assert!(mark.contains(&highlight.center()));
    let first = window.debug_bounds("settings-result-0").unwrap();
    window.simulate_click(first.center(), Modifiers::default());
    draw(window);
    let mark = window.debug_bounds("settings-mark").expect("marked");
    let theme = window.debug_bounds("setting-appearance").unwrap();
    assert!(mark.contains(&theme.center()));
    assert!(in_field(window), "a click leaves the keyboard in the field");

    // Licenses is found once, on About, and gone to at once; Escape clears the search, goes
    // back to About, and then leaves (ADR 0117).
    window.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-f"
    } else {
        "ctrl-f"
    });
    window.simulate_input("licenses");
    draw(window);
    assert!(window.debug_bounds("settings-result-0").is_some());
    assert!(window.debug_bounds("settings-result-1").is_none());
    window.simulate_keystrokes("enter");
    draw(window);
    assert_eq!(window.read(page), SettingsPageId::Licenses);

    window.simulate_keystrokes("escape");
    draw(window);
    assert!(window.debug_bounds("settings-device").is_some());
    assert_eq!(window.read(page), SettingsPageId::Licenses);
    window.simulate_keystrokes("escape");
    draw(window);
    assert_eq!(window.read(page), SettingsPageId::About);
    window.simulate_keystrokes("escape");
    draw(window);
    assert!(window.debug_bounds("settings-content").is_none());
}

/// The search covers the picked Device's pages, its Agents by name, while the Device is
/// connected, and never its Workspaces (ADR 0108).
#[test]
fn the_settings_search_covers_the_picked_device_while_it_is_connected() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let root = TestDirectory::new("settings-search-workspace");
    create_workspace(window, &view, &root);
    window.update(|window, cx| view.update(cx, |this, cx| this.open_settings(window, cx)));
    window.run_until_parked();
    let settings = window.read(|app| view.read(app).settings.clone().unwrap());
    let found = |window: &mut VisualTestContext, query: &str| {
        window.update(|window, cx| {
            settings.update(cx, |this, cx| {
                this.find_settings(query, window, cx)
                    .into_iter()
                    .map(|found| found.title().shown.to_string())
                    .collect::<Vec<_>>()
            })
        })
    };
    assert_eq!(found(window, "proxy")[0], "Proxy");
    assert_eq!(found(window, "codex"), ["Codex"]);
    // The page, and the group of shortcuts that shares its name.
    let workspaces = |window: &mut VisualTestContext| {
        let titles = found(window, "workspaces");
        titles.iter().filter(|title| *title == "Workspaces").count()
    };
    assert_eq!(workspaces(window), 2);
    assert!(found(window, "color scheme").contains(&"Dark colors".into()));

    // Only this machine's page says what outlives the GUI (ADR 0111).
    let keep_running = rust_i18n::t!("settings.general.keep_running");
    assert_eq!(found(window, &keep_running), [keep_running.as_ref()]);
    let local = window.update(|_, cx| {
        view.update(cx, |this, _| {
            let ssh = Endpoint::Ssh(condr_host::SshEndpoint::parse("ssh://elsewhere").unwrap());
            std::mem::replace(&mut this.connection_mut(1).unwrap().endpoint, ssh)
        })
    });
    assert!(found(window, &keep_running).is_empty());
    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.connection_mut(1).unwrap().endpoint = local
        });
    });

    window.update(|_, cx| {
        view.update(cx, |this, _| {
            this.connection_mut(1).unwrap().status = ConnectionStatus::Disconnected;
        });
    });
    assert!(found(window, "codex").is_empty());
    assert_eq!(workspaces(window), 1);
    assert_eq!(found(window, "theme")[0], "Theme");
    window.update(|window, cx| {
        let search = settings.read(cx).search.clone();
        search.update(cx, |search, cx| search.set_value("codex", window, cx));
        _ = window.draw(cx);
    });
    assert!(window.debug_bounds("settings-results").is_some());
    assert!(window.debug_bounds("settings-result-0").is_none());
}

/// Settings > Sidebar hides the rows topping the sidebar, collapsed or not (ADR 0091,
/// ADR 0094).
#[test]
fn settings_hides_the_rows_topping_the_sidebar() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    let drawn = |window: &mut VisualTestContext, rows: [&'static str; 4]| {
        window.update(|window, cx| _ = window.draw(cx));
        rows.map(|row| window.debug_bounds(row).is_some())
    };
    let set = |window: &mut VisualTestContext, [search, tasks, experts, ports]: [bool; 4]| {
        window.update(|_, cx| {
            view.update(cx, |this, cx| {
                this.set_sidebar_entries(
                    SidebarEntries {
                        search,
                        tasks,
                        experts,
                        ports,
                    },
                    cx,
                );
            });
        });
        window.run_until_parked();
    };
    let rows = [
        "sidebar-search",
        "sidebar-tasks",
        "sidebar-experts",
        "sidebar-ports",
    ];
    assert_eq!(drawn(window, rows), [true; 4], "every row shows by default");

    set(window, [true, false, false, true]);
    assert_eq!(drawn(window, rows), [true, false, false, true]);
    set(window, [false, false, true, false]);
    assert_eq!(drawn(window, rows), [false, false, true, false]);

    window.update(|window, cx| {
        view.update(cx, |this, cx| this.toggle_sidebar(window, cx));
    });
    let icons = [
        "collapsed-search",
        "collapsed-tasks",
        "collapsed-experts",
        "collapsed-ports",
    ];
    assert_eq!(
        drawn(window, icons),
        [false, false, true, false],
        "collapsed too"
    );
    set(window, [true, true, false, true]);
    assert_eq!(drawn(window, icons), [true, true, false, true]);

    // Its page draws in Settings.
    window.update(|window, cx| {
        view.update(cx, |this, cx| this.open_settings(window, cx));
    });
    window.run_until_parked();
    let settings_view = window.read(|app| view.read(app).settings.clone().unwrap());
    window.update(|_, cx| select_settings_page(&settings_view, SettingsPageId::Sidebar, cx));
    window.update(|window, cx| _ = window.draw(cx));
    assert!(window.debug_bounds("settings-content").is_some());
}

/// ADR 0115: how long the Agent of a Chat may be idle is each Device's own, and left out for
/// a Server that has no such setting.
#[test]
fn how_long_an_agent_may_be_idle_is_set_on_its_device() {
    let _serial_guard = acquire_visual_test_lock();
    let mut cx = TestAppContext::single();
    cx.update(gpui_kit::init);
    let (view, window, _server) = connected_condr(&mut cx);
    window.update(|window, cx| {
        view.update(cx, |this, cx| {
            let mut older = ServerConnection::new(
                2,
                "Older device".into(),
                Endpoint::local(std::env::temp_dir().join("condr-settings-older.sock")),
            );
            older.status = ConnectionStatus::Connected;
            this.connections.push(older);
            this.open_settings(window, cx);
        });
    });
    window.run_until_parked();
    let settings_view = window.read(|app| view.read(app).settings.clone().unwrap());
    let shown = |window: &mut VisualTestContext, device| {
        window.update(|_, cx| {
            select_settings_device(&settings_view, device, cx);
            select_settings_page(&settings_view, SettingsPageId::Agents, cx);
        });
        window.update(|window, cx| _ = window.draw(cx));
        window.debug_bounds("setting-chat-idle").is_some()
    };
    assert!(!shown(window, 2));
    assert!(shown(window, 1));
    let minutes = |window: &mut VisualTestContext| {
        window.read(|app| {
            let connection = view.read(app).connection(1).unwrap();
            connection.model.settings().chat_idle_minutes
        })
    };
    assert_eq!(minutes(window), Some(180));
    window.update(|_, cx| set_chat_idle(&settings_view, 0, cx));
    assert!(wait_until_event_driven(window, |window| minutes(window) == Some(0)));
}
