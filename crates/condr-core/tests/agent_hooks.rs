use condr_core::agent_hooks::*;
use condr_core::{AgentEventKind, AgentKind};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_ROOT: AtomicU64 = AtomicU64::new(1);

/// A counter rather than a timestamp: macOS's realtime clock ticks in microseconds, so
/// the tests in this file, started together, used to draw the same "nanosecond" and
/// share one root.
fn target() -> (HookTarget, PathBuf) {
    let root = std::env::temp_dir().join(format!(
        "condr-hooks-{}-{}",
        std::process::id(),
        NEXT_ROOT.fetch_add(1, Ordering::Relaxed)
    ));
    let target = HookTarget::in_home(&root, "\"/opt/condr bin/condr\"".to_owned());
    (target, root)
}

fn read(path: &Path) -> Value {
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

#[test]
fn new_hook_files_install_refresh_and_remove_without_losing_user_entries() {
    let (target, root) = target();
    for agent in [AgentKind::Grok, AgentKind::Cursor, AgentKind::Copilot] {
        let path = target.path(agent);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let user =
            serde_json::json!({"hooks":{"custom":[{"command":"user-hook"}]},"userSetting":true});
        std::fs::write(&path, user.to_string()).unwrap();
        install(&target, agent).unwrap();
        assert_eq!(state(&target, agent).unwrap(), HooksState::Installed);
        let installed = read(&path);
        install(&target, agent).unwrap();
        assert_eq!(read(&path), installed);
        assert_eq!(installed["hooks"]["custom"], user["hooks"]["custom"]);
        if agent == AgentKind::Copilot {
            assert_eq!(
                installed["hooks"]["agentStop"][0]["exec"],
                "/opt/condr bin/condr"
            );
            assert_eq!(
                installed["hooks"]["agentStop"][0]["args"],
                serde_json::json!(["agent-hook", "copilot", "stop"])
            );
            assert!(installed["hooks"].get("permissionRequest").is_none());
        }
        if agent == AgentKind::Cursor {
            assert_eq!(
                installed["hooks"]["stop"][0]["command"],
                "\"/opt/condr bin/condr\" agent-hook cursor stop"
            );
            assert!(installed["hooks"].get("beforeShellExecution").is_none());
        }
        let moved = HookTarget {
            command: "condr".into(),
            ..target.clone()
        };
        assert_eq!(state(&moved, agent).unwrap(), HooksState::Outdated);
        install(&moved, agent).unwrap();
        assert_eq!(state(&moved, agent).unwrap(), HooksState::Installed);
        uninstall(&moved, agent).unwrap();
        assert_eq!(state(&moved, agent).unwrap(), HooksState::Missing);
        assert_eq!(read(&path)["hooks"], user["hooks"]);
        assert_eq!(read(&path)["userSetting"], true);
    }
    for agent in [AgentKind::Pi, AgentKind::Omp, AgentKind::Antigravity] {
        let path = target.path(agent);
        install(&target, agent).unwrap();
        assert_eq!(state(&target, agent).unwrap(), HooksState::Installed);
        let original = std::fs::read(&path).unwrap();
        install(&target, agent).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), original);
        uninstall(&target, agent).unwrap();
        assert!(!path.exists());
        uninstall(&target, agent).unwrap();
        std::fs::write(&path, "{\"user\":true}").unwrap();
        assert!(install(&target, agent).is_err());
        assert!(uninstall(&target, agent).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "{\"user\":true}");
    }
    // An agent recognized only, such as one a newer Server knows, installs nothing.
    let other = run(&target, AgentKind::Other, HooksAction::Status).unwrap();
    assert_eq!(other.state, HooksState::Unsupported);
    assert!(other.note.is_some());
    assert_eq!(
        install(&target, AgentKind::Other).unwrap_err().kind(),
        std::io::ErrorKind::Unsupported
    );
    std::fs::remove_dir_all(root).unwrap();
}

/// Kimi Code keeps its hooks in its own `config.toml`: Condr's tables join the person's,
/// and the rest of the file, comments included, is left as written.
#[test]
fn toml_hook_arrays_keep_the_rest_of_the_file() {
    let (target, root) = target();
    let path = target.path(AgentKind::Kimi);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let user = "# my settings\ndefault_model = \"k3\"\n\n[[hooks]]\nevent = \"Stop\"\ncommand = \"notify-send done\"\n\n[models.k3]\nprovider = \"kimi\"\n";
    std::fs::write(&path, user).unwrap();
    assert_eq!(
        state(&target, AgentKind::Kimi).unwrap(),
        HooksState::Missing
    );
    install(&target, AgentKind::Kimi).unwrap();
    assert_eq!(
        state(&target, AgentKind::Kimi).unwrap(),
        HooksState::Installed
    );
    let installed = std::fs::read_to_string(&path).unwrap();
    for line in user.lines() {
        assert!(installed.contains(line), "{installed}");
    }
    assert!(
        installed.contains("'\"/opt/condr bin/condr\" agent-hook kimi session-start'"),
        "{installed}"
    );
    install(&target, AgentKind::Kimi).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), installed);
    let moved = HookTarget {
        command: "condr".into(),
        ..target.clone()
    };
    assert_eq!(
        state(&moved, AgentKind::Kimi).unwrap(),
        HooksState::Outdated
    );
    uninstall(&moved, AgentKind::Kimi).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), user);
    std::fs::remove_dir_all(root).unwrap();
}

/// MiniMax Code runs nothing from a file that is not switched on. Condr's hook switches it
/// on, and the person's in it, which have not run so far, stay off.
#[test]
fn a_hooks_file_that_was_off_is_switched_on_for_condrs_hook_alone() {
    let (target, root) = target();
    let agent = AgentKind::MiniMax;
    let path = target.path(agent);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let theirs = |file: &Value| file["hooks"]["Stop"][0]["hooks"][0].clone();
    let user = serde_json::json!({"type": "command", "command": "notify-send done"});
    for off in [r#""note": 1"#, r#""enabled": false"#] {
        let file = format!(r#"{{{off}, "hooks": {{"Stop": [{{"hooks": [{user}]}}]}}}}"#);
        std::fs::write(&path, file).unwrap();
        install(&target, agent).unwrap();
        let installed = read(&path);
        assert_eq!(installed["enabled"], true);
        assert_eq!(theirs(&installed)["enabled"], false);
        assert_eq!(theirs(&installed)["command"], user["command"]);
        assert_eq!(state(&target, agent).unwrap(), HooksState::Installed);
        install(&target, agent).unwrap();
        assert_eq!(read(&path), installed);
    }

    // In a file that is on, theirs run and go on running.
    let mut on = serde_json::json!({"enabled": true, "hooks": {"Stop": [{"hooks": [user]}]}});
    std::fs::write(&path, on.to_string()).unwrap();
    install(&target, agent).unwrap();
    assert_eq!(theirs(&read(&path)), user);
    let mut switched_off = read(&path);
    switched_off["enabled"] = false.into();
    std::fs::write(&path, switched_off.to_string()).unwrap();
    assert_eq!(state(&target, agent).unwrap(), HooksState::Outdated);

    // It takes a file without `hooks` for a broken one.
    on["hooks"] = serde_json::json!({});
    std::fs::write(&path, on.to_string()).unwrap();
    install(&target, agent).unwrap();
    uninstall(&target, agent).unwrap();
    assert_eq!(read(&path), on);
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn run_reports_the_state_after_each_action_and_codex_carries_its_note() {
    let (target, root) = target();
    let status = |agent| run(&target, agent, HooksAction::Status).unwrap();
    assert_eq!(status(AgentKind::Claude).state, HooksState::Missing);
    assert_eq!(status(AgentKind::Claude).note, None);
    assert!(status(AgentKind::Codex).note.is_some());
    let installed = run(&target, AgentKind::Claude, HooksAction::Install).unwrap();
    assert_eq!(installed.state, HooksState::Installed);
    assert_eq!(installed.path, target.path(AgentKind::Claude));
    assert_eq!(installed.warning, None);
    assert_eq!(
        run(&target, AgentKind::Claude, HooksAction::Uninstall)
            .unwrap()
            .state,
        HooksState::Missing
    );
    // The wire shape the CLI prints and the GUI reads.
    let json = serde_json::to_value(status(AgentKind::Claude)).unwrap();
    assert_eq!(json["agent"], "claude");
    assert_eq!(json["state"], "missing");
    assert!(json["note"].is_null());
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_broken_or_oversized_settings_file_is_never_overwritten() {
    let (target, root) = target();
    let path = target.path(AgentKind::Claude);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, "{ not json").unwrap();
    assert!(install(&target, AgentKind::Claude).is_err());
    assert!(state(&target, AgentKind::Claude).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "{ not json");

    std::fs::write(&path, "[]").unwrap();
    assert!(install(&target, AgentKind::Claude).is_err());
    std::fs::write(&path, r#"{"hooks": "nope"}"#).unwrap();
    assert!(install(&target, AgentKind::Claude).is_err());

    // Whitespace-only counts as absent; an install creates the directory too.
    let target = HookTarget::in_home(&root.join("fresh"), target.command);
    install(&target, AgentKind::Claude).unwrap();
    assert_eq!(
        state(&target, AgentKind::Claude).unwrap(),
        HooksState::Installed
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn the_opencode_plugin_is_an_owned_file_that_never_replaces_a_foreign_one() {
    let (target, root) = target();
    let path = target.path(AgentKind::OpenCode);
    assert!(path.ends_with(".config/opencode/condr-tui.js"));
    assert_eq!(
        state(&target, AgentKind::OpenCode).unwrap(),
        HooksState::Missing
    );

    let dir = path.parent().unwrap();
    std::fs::create_dir_all(dir).unwrap();
    let config = dir.join("tui.json");
    let jsonc = dir.join("tui.jsonc");
    let original_jsonc = "{ // user's settings\n  \"theme\": \"custom\"\n}\n";
    std::fs::write(&config, r#"{"plugin":["another-plugin"],"scroll_speed":4}"#).unwrap();
    std::fs::write(&jsonc, original_jsonc).unwrap();

    install(&target, AgentKind::OpenCode).unwrap();
    assert_eq!(
        state(&target, AgentKind::OpenCode).unwrap(),
        HooksState::Installed
    );
    let plugin = std::fs::read_to_string(&path).unwrap();
    assert!(plugin.contains(r#"const exe = "/opt/condr bin/condr""#));
    assert!(plugin.contains("[\"agent-hook\", \"opencode\", event]"));
    assert!(plugin.contains(r#"process.env.CONDR_ENV !== "1""#));
    assert!(plugin.contains("api.route.current"));
    assert_eq!(
        read(&config)["plugin"],
        serde_json::json!(["another-plugin", "./condr-tui.js"])
    );
    assert_eq!(read(&config)["scroll_speed"], 4);
    assert_eq!(std::fs::read_to_string(&jsonc).unwrap(), original_jsonc);
    for event in [
        "session-start",
        "prompt-submit",
        "stop",
        "permission-request",
        "question-asked",
    ] {
        assert!(
            plugin.contains(&format!("\"{event}\"")),
            "{event} is reported"
        );
        assert!(
            AgentEventKind::parse(event).is_some(),
            "{event} is a wire event"
        );
    }

    // A plugin from another condr is ours, but outdated; installing replaces it.
    std::fs::write(
        &path,
        "// condr agent-hook opencode — generated by condr\nold",
    )
    .unwrap();
    assert_eq!(
        state(&target, AgentKind::OpenCode).unwrap(),
        HooksState::Outdated
    );
    install(&target, AgentKind::OpenCode).unwrap();
    assert_eq!(
        state(&target, AgentKind::OpenCode).unwrap(),
        HooksState::Installed
    );

    uninstall(&target, AgentKind::OpenCode).unwrap();
    assert!(!path.exists());
    assert_eq!(
        read(&config)["plugin"],
        serde_json::json!(["another-plugin"])
    );
    uninstall(&target, AgentKind::OpenCode).unwrap();

    // Somebody else's plugin file is left alone by install and uninstall alike.
    std::fs::write(&path, "export const Mine = async () => ({})\n").unwrap();
    assert_eq!(
        state(&target, AgentKind::OpenCode).unwrap(),
        HooksState::Missing
    );
    assert!(install(&target, AgentKind::OpenCode).is_err());
    assert!(uninstall(&target, AgentKind::OpenCode).is_err());
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "export const Mine = async () => ({})\n"
    );
    std::fs::remove_dir_all(root).unwrap();
}

/// Every file under `root`, by its `/`-separated path below it, with CRLF read as LF: a
/// Windows checkout with `core.autocrlf` gives the embedded plugin templates CRLF, which
/// is the checkout's doing, not the installer's.
fn files_under(root: &Path) -> std::collections::BTreeMap<String, String> {
    fn walk(root: &Path, dir: &Path, files: &mut std::collections::BTreeMap<String, String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries {
            let path = entry.unwrap().path();
            if path.is_dir() {
                walk(root, &path, files);
            } else {
                // Stable, empty transaction locks are metadata, not installed hook content.
                if path.extension().is_some_and(|ext| ext == "condr-lock") {
                    assert_eq!(std::fs::metadata(&path).unwrap().len(), 0);
                    continue;
                }
                let relative = path.strip_prefix(root).unwrap().components();
                let key = relative
                    .map(|part| part.as_os_str().to_string_lossy())
                    .collect::<Vec<_>>()
                    .join("/");
                let text = std::fs::read_to_string(&path).unwrap();
                files.insert(key, text.replace("\r\n", "\n"));
            }
        }
    }
    let mut files = std::collections::BTreeMap::new();
    walk(root, root, &mut files);
    files
}

/// Every file each agent's installation writes, compared with `tests/hook_snapshots/`.
/// Settings reports `Installed` only for exactly what this `condr` would write, so any
/// drift would show every existing installation as `Outdated`; a change here has to be
/// meant. `CONDR_UPDATE_SNAPSHOTS=1` rewrites the snapshots. A bare `condr` keeps them
/// alike on every platform: Windows adds `& ` only before a quoted path, which
/// `quoted_hook_paths_follow_the_cli_shell` covers.
#[test]
fn every_agent_installs_exactly_its_snapshot() {
    let snapshots = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/hook_snapshots");
    let update = std::env::var_os("CONDR_UPDATE_SNAPSHOTS").is_some();
    for agent in AgentKind::ALL {
        let (target, root) = target();
        let target = HookTarget {
            command: "condr".into(),
            ..target
        };
        let expected_dir = snapshots.join(agent.id());
        if install(&target, agent).is_err() {
            assert!(
                agent.spec().hooks().is_none(),
                "only an agent recognized only installs nothing, not {}",
                agent.id()
            );
            assert!(!expected_dir.exists());
            continue;
        }
        let written = files_under(&root);
        assert!(!written.is_empty(), "{} wrote nothing", agent.id());
        if update {
            let _ = std::fs::remove_dir_all(&expected_dir);
            for (path, text) in &written {
                let file = expected_dir.join(path);
                std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                std::fs::write(file, text).unwrap();
            }
        }
        assert_eq!(
            written,
            files_under(&expected_dir),
            "{} installs something other than its snapshot; rerun with CONDR_UPDATE_SNAPSHOTS=1 if that is meant",
            agent.id()
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn a_symlinked_settings_file_is_written_through_and_an_unchanged_one_is_left_alone() {
    let (target, root) = target();
    let real = root.join("dotfiles/claude-settings.json");
    std::fs::create_dir_all(real.parent().unwrap()).unwrap();
    std::fs::write(&real, "{\n  \"model\": \"opus\"\n}\n").unwrap();
    let link = target.path(AgentKind::Claude);
    std::fs::create_dir_all(link.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&real, &link).unwrap();

    install(&target, AgentKind::Claude).unwrap();
    assert!(
        std::fs::symlink_metadata(&link).unwrap().is_symlink(),
        "link survives"
    );
    assert!(
        read(&real)["hooks"]["Stop"].is_array(),
        "the real file got the hooks"
    );

    let before = std::fs::metadata(&real).unwrap().modified().unwrap();
    std::thread::sleep(std::time::Duration::from_millis(20));
    install(&target, AgentKind::Claude).unwrap();
    uninstall(&target, AgentKind::Codex).unwrap_or_else(|_| target.path(AgentKind::Codex));
    assert_eq!(
        std::fs::metadata(&real).unwrap().modified().unwrap(),
        before,
        "an identical install does not rewrite"
    );
    std::fs::remove_dir_all(root).unwrap();
}
