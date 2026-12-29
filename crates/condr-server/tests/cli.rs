//! `condr workspace …` / `condr tab …` against a real Server, the way a program in a
//! Pane runs them: `CONDR_SOCKET_PATH` names the Server, JSON comes back on stdout,
//! errors on stderr with exit 1.

use std::path::Path;
use std::process::{Command, Output};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use condr_host::Endpoint;
use condr_server::{BoundServer, ServerConfig};
use serde_json::Value;

fn condr(endpoint: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_condr"))
        .args(args)
        .env("CONDR_SOCKET_PATH", endpoint)
        .env_remove("CONDR_PANE_ID")
        .output()
        .unwrap()
}

/// Success: exit 0 and a JSON object on stdout.
fn ok(endpoint: &Path, args: &[&str]) -> Value {
    let output = condr(endpoint, args);
    assert!(
        output.status.success(),
        "{args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

/// Failure: exit 1 and `{"error":{"code":…}}` on stderr, nothing on stdout.
fn err(endpoint: &Path, args: &[&str]) -> Value {
    let output = condr(endpoint, args);
    assert_eq!(output.status.code(), Some(1), "{args:?}");
    assert!(output.stdout.is_empty());
    serde_json::from_slice::<Value>(&output.stderr).unwrap()["error"].clone()
}

#[test]
fn skill_prints_the_bundled_document_without_a_server() {
    let root = std::env::temp_dir().join(format!("condr-skill-{}", uuid::Uuid::now_v7()));
    let output = Command::new(env!("CARGO_BIN_EXE_condr"))
        .arg("--skill")
        .env("CONDR_SOCKET_PATH", root.join("absent.sock"))
        .env("CONDR_CONFIG_DIR", &root)
        .env("CONDR_DATA_DIR", &root)
        .env("CONDR_SERVER_EXECUTABLE", root.join("absent-server"))
        .env_remove("CONDR_ENV")
        .env_remove("CONDR_PANE_ID")
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    assert!(output.stderr.is_empty());
    assert_eq!(output.stdout, condr_core::agent_skill::SKILL.as_bytes());
    assert!(
        !root.exists(),
        "printing the skill initialized runtime files"
    );
}

#[cfg(unix)]
#[test]
fn omp_hook_status_uses_the_native_config_root_and_agent_override() {
    let home = std::path::PathBuf::from(std::env::var_os("HOME").unwrap());
    let name = format!(".condr-omp-path-test-{}", uuid::Uuid::now_v7());
    let mut command = Command::new(env!("CARGO_BIN_EXE_condr"));
    command.args(["agent", "hooks", "status", "omp"]);
    let status_path = |command: &mut Command| {
        let output = command.output().unwrap();
        assert!(output.status.success(), "{output:?}");
        let report: Value = serde_json::from_slice(&output.stdout).unwrap();
        std::path::PathBuf::from(report["path"].as_str().unwrap())
    };
    // Native OMP joins the config root name to home, including a leading '/'.
    // Status only reads; neither these directories nor the user's config are written.
    for config_name in [name.clone(), format!("/{name}")] {
        command
            .env("PI_CONFIG_DIR", config_name)
            .env_remove("PI_CODING_AGENT_DIR");
        assert_eq!(
            status_path(&mut command),
            home.join(&name).join("agent/extensions/condr-omp.ts")
        );
        command.env("PI_CODING_AGENT_DIR", "");
        assert_eq!(
            status_path(&mut command),
            home.join(&name).join("agent/extensions/condr-omp.ts")
        );
        let agent_dir = std::env::temp_dir().join(&name).join("agent override");
        command.env("PI_CODING_AGENT_DIR", &agent_dir);
        assert_eq!(
            status_path(&mut command),
            agent_dir.join("extensions/condr-omp.ts")
        );
    }
    assert!(!home.join(name).exists());
}

#[test]
fn workspace_and_tab_commands_drive_a_live_server() {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let endpoint_path =
        std::env::temp_dir().join(format!("condr-cli-{}-{suffix}.sock", std::process::id()));
    let root = std::env::temp_dir().join(format!("condr-cli-root-{suffix}"));
    std::fs::create_dir_all(&root).unwrap();
    let endpoint = Endpoint::local(&endpoint_path);
    let server =
        BoundServer::bind(ServerConfig::ephemeral(endpoint.as_local_path().unwrap())).unwrap();
    let handle = server.handle();
    let server_thread = thread::spawn(move || server.run());
    for _ in 0..100 {
        if endpoint.connect().is_ok() {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }

    assert_eq!(
        ok(&endpoint_path, &["workspace", "list"])["workspaces"],
        Value::Array(vec![])
    );
    assert_eq!(
        ok(&endpoint_path, &["agent", "list"])["agents"],
        Value::Array(vec![])
    );

    let root_text = root.to_str().unwrap();
    let created = ok(
        &endpoint_path,
        &["workspace", "create", "--cwd", root_text, "--label", "demo"],
    );
    let workspace_id = created["workspace"]["workspace_id"].as_u64().unwrap();
    assert_eq!(created["workspace"]["name"], "demo");
    assert_eq!(created["workspace"]["tab_count"], 1);
    // Which Workspace or Tab a client shows is that client's own (ADR 0021): no such
    // fact is reported here.
    assert!(created["workspace"].get("focused").is_none());
    let first_tab = created["tab"]["tab_id"].as_u64().unwrap();
    assert!(created["tab"].get("focused").is_none());
    assert!(created["root_pane"]["pane_id"].is_u64());
    let workspace_arg = workspace_id.to_string();

    // A Tab created from outside a Pane names its Workspace; the calling Pane would
    // otherwise supply it.
    assert_eq!(
        err(&endpoint_path, &["tab", "create"])["code"],
        "workspace_not_found"
    );
    // A Server's Failure prints its kind (ADR 0104): this folder is in no repository.
    assert_eq!(
        err(
            &endpoint_path,
            &["worktree", "list", "--parent", &workspace_arg]
        )["code"],
        "not_in_repository"
    );
    let tab = ok(
        &endpoint_path,
        &[
            "tab",
            "create",
            "--workspace",
            &workspace_arg,
            "--label",
            "logs",
        ],
    );
    let tab_id = tab["tab"]["tab_id"].as_u64().unwrap();
    assert_eq!(tab["tab"]["name"], "logs");
    assert_eq!(
        ok(&endpoint_path, &["tab", "get", &first_tab.to_string()])["tab"]["tab_id"],
        first_tab
    );
    assert_eq!(
        ok(
            &endpoint_path,
            &["tab", "list", "--workspace", &workspace_arg]
        )["tabs"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    let tab_arg = tab_id.to_string();
    // `focus` asks every GUI to show the Tab and changes nothing on the Server.
    assert_eq!(
        ok(&endpoint_path, &["tab", "focus", &tab_arg])["tab"]["tab_id"],
        tab_id
    );
    assert_eq!(
        ok(&endpoint_path, &["tab", "rename", &tab_arg, "build"])["tab"]["name"],
        "build"
    );
    assert_eq!(
        ok(
            &endpoint_path,
            &["workspace", "rename", &workspace_arg, "renamed"]
        )["workspace"]["name"],
        "renamed"
    );

    assert_eq!(
        err(&endpoint_path, &["workspace", "get", "424242"])["code"],
        "workspace_not_found"
    );
    assert_eq!(
        err(&endpoint_path, &["tab", "close", "424242"])["code"],
        "tab_not_found"
    );
    // Usage errors are clap's: exit 2, no JSON.
    assert_eq!(
        condr(&endpoint_path, &["tab", "frobnicate"]).status.code(),
        Some(2)
    );

    // Panes: split the Tab's Pane in the background, type into the new one, read it back.
    let root_pane = created["root_pane"]["pane_id"].as_u64().unwrap();
    let root_pane_arg = root_pane.to_string();
    // A name stays beside the program's own title, and an empty one goes (ADR 0118).
    let rename = |name| ok(&endpoint_path, &["pane", "rename", &root_pane_arg, name]);
    assert_eq!(rename("review")["pane"]["name"], "review");
    assert!(rename("")["pane"].get("name").is_none());
    let split = ok(
        &endpoint_path,
        &["pane", "split", &root_pane_arg, "--direction", "right"],
    );
    let new_pane = split["pane"]["pane_id"].as_u64().unwrap();
    assert_ne!(new_pane, root_pane);
    assert_eq!(split["pane"]["tab_id"], first_tab);
    assert_eq!(split["pane"]["focused"], false, "--focus was not given");
    assert_eq!(split["pane"]["agent_status"], "unknown");
    let new_pane_arg = new_pane.to_string();
    assert_eq!(
        ok(
            &endpoint_path,
            &["pane", "list", "--workspace", &workspace_arg]
        )["panes"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert_eq!(
        ok(&endpoint_path, &["pane", "focus", &new_pane_arg])["pane"]["focused"],
        true
    );
    // Rearrangements report whether anything moved.
    let left = ok(
        &endpoint_path,
        &["pane", "focus", &new_pane_arg, "--direction", "left"],
    );
    assert_eq!(left["pane"]["pane_id"], root_pane);
    assert_eq!(left["changed"], true);
    assert_eq!(
        ok(
            &endpoint_path,
            &["pane", "focus", &root_pane_arg, "--direction", "up"]
        )["changed"],
        false,
        "nothing above the root Pane"
    );
    assert_eq!(
        ok(
            &endpoint_path,
            &["pane", "resize", &root_pane_arg, "--direction", "right"]
        )["changed"],
        true
    );
    let swapped = ok(
        &endpoint_path,
        &["pane", "swap", &root_pane_arg, "--direction", "right"],
    );
    assert_eq!(swapped["changed"], true);
    let zoomed = ok(&endpoint_path, &["pane", "zoom", &new_pane_arg, "--on"]);
    assert_eq!(zoomed["pane"]["zoomed"], true);
    assert_eq!(zoomed["changed"], true);
    assert_eq!(
        ok(&endpoint_path, &["pane", "zoom", &new_pane_arg, "--on"])["changed"],
        false
    );
    assert_eq!(
        ok(&endpoint_path, &["pane", "zoom", &new_pane_arg])["pane"]["zoomed"],
        false
    );
    // After the swap the new Pane is on the left, so its right neighbor is the root.
    let layout = ok(&endpoint_path, &["pane", "layout", &new_pane_arg]);
    assert_eq!(layout["tab_id"], first_tab);
    assert_eq!(layout["pane"]["neighbors"]["right"], root_pane);
    assert_eq!(layout["pane"]["neighbors"]["left"], Value::Null);
    assert_eq!(layout["pane"]["edges"]["left"], 0.0);
    assert_eq!(layout["pane"]["edges"]["top"], 0.0);
    assert_eq!(layout["pane"]["edges"]["bottom"], 1.0);
    assert!(layout["pane"]["edges"]["right"].as_f64().unwrap() < 1.0);
    assert_eq!(layout["panes"].as_array().unwrap().len(), 2);
    assert_eq!(layout["tree"]["split"], "horizontal");
    assert_eq!(layout["tree"]["first"]["pane"], new_pane);
    assert_eq!(layout["tree"]["second"]["pane"], root_pane);
    // The shell echoes what it is sent; the marker must show up in the read text.
    assert_eq!(
        ok(
            &endpoint_path,
            &["pane", "send-text", &new_pane_arg, "condr-cli-marker"]
        )["ok"],
        true
    );
    // A cold shell can take seconds to start and echo.
    let mut text = String::new();
    for _ in 0..300 {
        let output = condr(
            &endpoint_path,
            &["pane", "read", &new_pane_arg, "--lines", "5"],
        );
        assert!(output.status.success());
        text = String::from_utf8(output.stdout).unwrap();
        // A long prompt can wrap the marker across two rows; compare without row breaks.
        if text.replace(['\r', '\n'], "").contains("condr-cli-marker") {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    assert!(
        text.replace(['\r', '\n'], "").contains("condr-cli-marker"),
        "read text: {text:?}"
    );
    assert_eq!(
        ok(
            &endpoint_path,
            &["pane", "send-keys", &new_pane_arg, "ctrl+u", "esc"]
        )["ok"],
        true
    );
    assert_eq!(
        err(
            &endpoint_path,
            &["pane", "send-keys", &new_pane_arg, "hyper+x"]
        )["code"],
        "invalid_key"
    );
    assert_eq!(
        err(&endpoint_path, &["pane", "read", "424242"])["code"],
        "pane_not_found"
    );
    assert_eq!(
        err(&endpoint_path, &["pane", "current"])["code"],
        "no_current_pane"
    );
    assert_eq!(
        ok(&endpoint_path, &["pane", "close", &new_pane_arg])["ok"],
        true
    );

    // A Pane moved beside one of another Tab closes the Tab it leaves empty (ADR 0078).
    let build_pane = tab["root_pane"]["pane_id"].as_u64().unwrap().to_string();
    let moved = ok(
        &endpoint_path,
        &[
            "pane",
            "move",
            &build_pane,
            "--to",
            &root_pane_arg,
            "--side",
            "right",
        ],
    );
    assert_eq!(moved["changed"], true);
    assert_eq!(moved["pane"]["tab_id"], first_tab);
    assert_eq!(
        err(&endpoint_path, &["tab", "get", &tab_arg])["code"],
        "tab_not_found"
    );
    assert_eq!(
        ok(&endpoint_path, &["pane", "close", &build_pane])["ok"],
        true
    );
    assert_eq!(
        ok(&endpoint_path, &["tab", "list"])["tabs"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        ok(&endpoint_path, &["workspace", "close", &workspace_arg])["ok"],
        true
    );
    assert_eq!(
        ok(&endpoint_path, &["workspace", "list"])["workspaces"],
        Value::Array(vec![])
    );

    handle.stop();
    server_thread.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn workspace_clone_makes_the_directory_and_types_git_clone_into_its_pane() {
    if Command::new("git").arg("--version").output().is_err() {
        return;
    }
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let endpoint_path =
        std::env::temp_dir().join(format!("condr-clone-{}-{suffix}.sock", std::process::id()));
    let root =
        std::path::absolute(std::env::temp_dir().join(format!("condr-clone-{suffix}"))).unwrap();
    let source = root.join("source repo");
    std::fs::create_dir_all(&source).unwrap();
    assert!(
        Command::new("git")
            .args(["init", "-q"])
            .current_dir(&source)
            .status()
            .unwrap()
            .success()
    );
    let endpoint = Endpoint::local(&endpoint_path);
    let server =
        BoundServer::bind(ServerConfig::ephemeral(endpoint.as_local_path().unwrap())).unwrap();
    let handle = server.handle();
    let server_thread = thread::spawn(move || server.run());
    for _ in 0..100 {
        if endpoint.connect().is_ok() {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }

    let target = root.join("cloned");
    let created = ok(
        &endpoint_path,
        &[
            "workspace",
            "clone",
            source.to_str().unwrap(),
            target.to_str().unwrap(),
        ],
    );
    assert_eq!(
        created["workspace"]["root_directory"],
        target.to_str().unwrap()
    );
    assert!(created["root_pane"]["pane_id"].as_u64().is_some());
    // The shell starts, shows its prompt, and git runs there.
    for _ in 0..600 {
        if target.join(".git").is_dir() {
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    assert!(target.join(".git").is_dir(), "the clone never ran");

    // The same name again: the Server refuses it and leaves the directory alone.
    assert_eq!(
        err(
            &endpoint_path,
            &[
                "workspace",
                "clone",
                source.to_str().unwrap(),
                target.to_str().unwrap()
            ]
        )["code"],
        "rejected"
    );
    assert!(target.join(".git").is_dir());
    for refused in ["https://host/x';id;'", "relative/repo"] {
        assert_eq!(
            err(&endpoint_path, &["workspace", "clone", refused, "/tmp/x"])["code"],
            "invalid_clone_url"
        );
    }

    handle.stop();
    server_thread.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(root);
}

/// ADR 0083: `condr worktree` makes one checkout per Agent, from a remote start point it
/// fetches first, lists what the repository has, opens and removes.
#[test]
fn worktree_commands_create_from_a_fetched_start_list_open_and_remove() {
    if Command::new("git").arg("--version").output().is_err() {
        return;
    }
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let endpoint_path = std::env::temp_dir().join(format!(
        "condr-worktree-{}-{suffix}.sock",
        std::process::id()
    ));
    let root =
        std::path::absolute(std::env::temp_dir().join(format!("condr-worktree-{suffix}"))).unwrap();
    let git = |cwd: &Path, args: &[&str]| {
        let output = Command::new("git")
            .args(args)
            .current_dir(cwd)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
    };
    let origin = root.join("origin");
    std::fs::create_dir_all(&origin).unwrap();
    git(&origin, &["init", "-q", "--initial-branch", "main"]);
    git(&origin, &["config", "user.name", "Condr Tests"]);
    git(&origin, &["config", "user.email", "condr@example.invalid"]);
    std::fs::write(origin.join("README.md"), "condr\n").unwrap();
    git(&origin, &["add", "README.md"]);
    git(&origin, &["commit", "-q", "-m", "initial"]);
    git(&root, &["clone", "-q", "origin", "repository"]);
    let repository = root.join("repository");
    // A commit the clone has not fetched yet: `--from origin/main` must bring it.
    std::fs::write(origin.join("later.txt"), "later\n").unwrap();
    git(&origin, &["add", "later.txt"]);
    git(&origin, &["commit", "-q", "-m", "later"]);

    let endpoint = Endpoint::local(&endpoint_path);
    let server =
        BoundServer::bind(ServerConfig::ephemeral(endpoint.as_local_path().unwrap())).unwrap();
    let handle = server.handle();
    let server_thread = thread::spawn(move || server.run());
    for _ in 0..100 {
        if endpoint.connect().is_ok() {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    let parent = ok(
        &endpoint_path,
        &["workspace", "create", "--cwd", repository.to_str().unwrap()],
    )["workspace"]["workspace_id"]
        .as_u64()
        .unwrap()
        .to_string();

    let created = ok(
        &endpoint_path,
        &[
            "worktree",
            "create",
            "feat/one",
            "--parent",
            &parent,
            "--from",
            "origin/main",
        ],
    );
    assert_eq!(created["warnings"], serde_json::json!([]));
    let worktree = created["workspace"]["root_directory"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(
        Path::new(&worktree).join("later.txt").is_file(),
        "the start was not fetched"
    );
    assert_eq!(created["workspace"]["worktree"]["managed"], true);
    assert!(created["root_pane"]["pane_id"].as_u64().is_some());

    let listed = ok(&endpoint_path, &["worktree", "list", "--parent", &parent]);
    assert_eq!(listed["worktrees"][0]["root_directory"], worktree.as_str());
    assert_eq!(listed["worktrees"][0]["branch"], "feat/one");
    assert_eq!(
        listed["worktrees"][0]["workspace_id"],
        created["workspace"]["workspace_id"]
    );
    assert_eq!(
        listed["remote_branches"],
        serde_json::json!(["origin/main"])
    );

    // A worktree made outside Condr opens, but is not Condr's to remove.
    let outside = root.join("outside");
    git(
        &repository,
        &[
            "worktree",
            "add",
            "-q",
            outside.to_str().unwrap(),
            "-b",
            "outside",
        ],
    );
    let opened = ok(
        &endpoint_path,
        &[
            "worktree",
            "open",
            outside.to_str().unwrap(),
            "--parent",
            &parent,
        ],
    );
    assert_eq!(opened["workspace"]["worktree"]["managed"], false);
    let opened_id = opened["workspace"]["workspace_id"].to_string();
    assert_eq!(
        err(&endpoint_path, &["worktree", "remove", &opened_id])["code"],
        "rejected"
    );

    let created_id = created["workspace"]["workspace_id"].to_string();
    ok(&endpoint_path, &["worktree", "remove", &created_id]);
    assert!(!Path::new(&worktree).exists());
    // A start point that does not exist is the Server's refusal.
    assert_eq!(
        err(
            &endpoint_path,
            &[
                "worktree", "create", "feat/two", "--parent", &parent, "--from", "nowhere"
            ]
        )["code"],
        "rejected"
    );

    handle.stop();
    server_thread.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(root);
}

/// ADR 0085: a worktree with changes goes only when forced, its branch goes when asked,
/// and the teardown its repository's condr.toml declares runs first once approved; a
/// failing one keeps the worktree until skipped. ADR 0086: the file is read as it is on
/// disk when the worktree goes.
#[cfg(unix)]
#[test]
fn worktree_remove_forces_deletes_the_branch_and_runs_an_approved_teardown() {
    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let endpoint_path = std::env::temp_dir().join(format!(
        "condr-removal-{}-{suffix}.sock",
        std::process::id()
    ));
    let root =
        std::path::absolute(std::env::temp_dir().join(format!("condr-removal-{suffix}"))).unwrap();
    let repository = root.join("repository");
    std::fs::create_dir_all(&repository).unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .args(args)
            .current_dir(&repository)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    git(&["init", "-q", "--initial-branch", "main"]);
    git(&["config", "user.name", "Condr Tests"]);
    git(&["config", "user.email", "condr@example.invalid"]);
    std::fs::write(repository.join(".gitignore"), "torn-down\n").unwrap();
    std::fs::write(
        repository.join("condr.toml"),
        "[worktree]\nteardown = \"printf down >> \\\"$CONDR_REPOSITORY_ROOT/torn-down\\\"\"\n",
    )
    .unwrap();
    git(&["add", ".gitignore"]);
    git(&["commit", "-q", "-m", "initial"]);

    let endpoint = Endpoint::local(&endpoint_path);
    let server =
        BoundServer::bind(ServerConfig::ephemeral(endpoint.as_local_path().unwrap())).unwrap();
    let handle = server.handle();
    let server_thread = thread::spawn(move || server.run());
    for _ in 0..100 {
        if endpoint.connect().is_ok() {
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    let parent = ok(
        &endpoint_path,
        &["workspace", "create", "--cwd", repository.to_str().unwrap()],
    )["workspace"]["workspace_id"]
        .to_string();
    let create = |branch: &str| {
        let created = ok(
            &endpoint_path,
            &["worktree", "create", branch, "--parent", &parent],
        );
        (
            created["workspace"]["workspace_id"].to_string(),
            std::path::PathBuf::from(created["workspace"]["root_directory"].as_str().unwrap()),
        )
    };

    // Unapproved, the teardown keeps the worktree until trusted.
    let (first, folder) = create("feat/one");
    let refused = err(&endpoint_path, &["worktree", "remove", &first]);
    assert!(
        refused["message"].as_str().unwrap().contains("--trust"),
        "{refused}"
    );
    // A removal approves the teardown it was shown, not one the file says since.
    let mut connection =
        condr_host::ClientConnection::connect_overview(&endpoint, "removal-test").unwrap();
    let refused = connection
        .layout(condr_core::protocol::LayoutCommand::RemoveWorktree {
            workspace_id: condr_core::WorkspaceId::from_u64(first.parse().unwrap()),
            force: false,
            delete_branch: false,
            teardown: condr_core::protocol::WorktreeTeardown::Run(Some("true".into())),
        })
        .unwrap()
        .unwrap_err();
    assert!(
        refused.message.contains("changed after the dialog"),
        "{refused}"
    );
    assert!(folder.is_dir());
    assert!(!repository.join("torn-down").exists());
    std::fs::write(folder.join("scratch.txt"), "unsaved\n").unwrap();
    // Changes keep it too, until forced; the branch goes when asked.
    assert_eq!(
        err(&endpoint_path, &["worktree", "remove", &first, "--trust"])["code"],
        "rejected"
    );
    ok(
        &endpoint_path,
        &[
            "worktree",
            "remove",
            &first,
            "--trust",
            "--force",
            "--delete-branch",
        ],
    );
    assert!(!folder.exists());
    assert_eq!(
        std::fs::read_to_string(repository.join("torn-down")).unwrap(),
        "down"
    );
    assert!(git(&["branch", "--list", "feat/one"]).trim().is_empty());

    // Approved now: it runs without --trust, and the branch stays by default.
    let (second, _) = create("feat/two");
    ok(&endpoint_path, &["worktree", "remove", &second]);
    assert_eq!(
        std::fs::read_to_string(repository.join("torn-down")).unwrap(),
        "downdown"
    );
    assert!(!git(&["branch", "--list", "feat/two"]).trim().is_empty());

    // A failing teardown keeps the worktree, with its output; skipping it removes it.
    let (third, folder) = create("failing");
    std::fs::write(
        repository.join("condr.toml"),
        "[worktree]\nteardown = \"echo cannot stop; exit 5\"\n",
    )
    .unwrap();
    let failed = err(&endpoint_path, &["worktree", "remove", &third, "--trust"]);
    let message = failed["message"].as_str().unwrap();
    assert!(
        message.contains("exit") && message.contains("cannot stop"),
        "{failed}"
    );
    assert!(folder.is_dir());
    ok(
        &endpoint_path,
        &["worktree", "remove", &third, "--skip-teardown"],
    );
    assert!(!folder.exists());

    // A branch that cannot be deleted stays, and the removal says so.
    let (fourth, folder) = create("feat/locked");
    let lock = repository.join(".git/refs/heads/feat/locked.lock");
    std::fs::write(&lock, "").unwrap();
    let removed = ok(
        &endpoint_path,
        &[
            "worktree",
            "remove",
            &fourth,
            "--skip-teardown",
            "--delete-branch",
        ],
    );
    std::fs::remove_file(lock).unwrap();
    assert!(!folder.exists());
    assert!(!git(&["branch", "--list", "feat/locked"]).trim().is_empty());
    let notices = removed["notices"].to_string();
    assert!(notices.contains("feat/locked stays"), "{removed}");

    handle.stop();
    server_thread.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_missing_server_is_a_json_error() {
    let missing = std::env::temp_dir().join("condr-cli-no-server.sock");
    assert_eq!(
        err(&missing, &["workspace", "list"])["code"],
        "server_not_running"
    );
}

/// The Server alone manages the paired devices and the invite (ADR 0011): with none running,
/// `server clients`, `revoke` and `invite` fail and leave the store as it was.
#[test]
fn device_commands_need_a_running_server() {
    let root = std::env::temp_dir().join(format!("condr-authorized-{}", uuid::Uuid::now_v7()));
    let (config, data) = (root.join("config"), root.join("data"));
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_condr"))
            .args(args)
            // Short enough for `sun_path` under macOS's long temporary directory.
            .env(
                "CONDR_SOCKET_PATH",
                std::env::temp_dir().join(format!("condr-absent-{}.sock", std::process::id())),
            )
            .env("CONDR_CONFIG_DIR", &config)
            .env("CONDR_DATA_DIR", &data)
            .env_remove("CONDR_ENV")
            .env_remove("CONDR_PANE_ID")
            .output()
            .unwrap()
    };
    std::fs::create_dir_all(&config).unwrap();
    std::fs::create_dir_all(&data).unwrap();
    // Peer-to-peer on, so `invite` gets as far as asking the Server.
    std::fs::write(config.join("config.toml"), "[server.p2p]\nenabled = true\n").unwrap();
    let key = condr_client::PublicKey::from_bytes([0x55; 32]);
    let stored = serde_json::json!([{
        "key": key.to_string(),
        "name": "old laptop",
        "paired_at": 1,
        "last_seen": 2,
        "push": false,
    }])
    .to_string();
    std::fs::write(data.join("authorized-clients.json"), &stored).unwrap();

    let prefix = key.to_string()[..6].to_owned();
    for args in [
        &["server", "clients"][..],
        &["server", "revoke", &prefix],
        &["server", "invite"],
    ] {
        let output = run(args);
        assert!(
            !output.status.success()
                && String::from_utf8_lossy(&output.stderr).contains("no Server is running"),
            "{args:?}: {output:?}"
        );
    }
    assert_eq!(
        std::fs::read_to_string(data.join("authorized-clients.json")).unwrap(),
        stored
    );
    let _ = std::fs::remove_dir_all(root);
}

/// `--device` reaches a saved TCP Device with this machine's device key; `device list`
/// and `workspace list --all-devices` report the ones that do not answer instead of
/// hiding them.
#[test]
fn device_commands_reach_saved_devices_and_report_the_unreachable() {
    use condr_server::noise::ServerIdentity;

    let suffix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let root = std::env::temp_dir().join(format!("condr-dev-{}-{suffix}", std::process::id()));
    let config_dir = root.join("config");
    std::fs::create_dir_all(&config_dir).unwrap();
    let local_socket = std::env::temp_dir().join(format!("condr-dev-l-{suffix}.sock"));
    let remote_socket = std::env::temp_dir().join(format!("condr-dev-r-{suffix}.sock"));

    // The CLI speaks TCP with the device key under CONDR_DATA_DIR, so the remote
    // Server must authorize that key.
    let device_key = condr_host::load_device_key(&config_dir).unwrap();
    let identity = ServerIdentity::ephemeral()
        .unwrap()
        .with_authorized(device_key.public());
    let server_key = identity.public_key();
    let remote = BoundServer::bind(
        ServerConfig::ephemeral(&remote_socket)
            .with_listen("127.0.0.1:0".parse().unwrap())
            .with_identity(identity),
    )
    .unwrap();
    let address = remote.local_addr().unwrap().unwrap();
    let remote_handle = remote.handle();
    let remote_thread = thread::spawn(move || remote.run());
    let local = BoundServer::bind(ServerConfig::ephemeral(&local_socket)).unwrap();
    let local_handle = local.handle();
    let local_thread = thread::spawn(move || local.run());

    std::fs::write(
        config_dir.join("config.toml"),
        format!(
            "[[client.servers]]\nname = 'Lab'\naddress = 'tcp://{server_key}@{address}'\n\n\
             [[client.servers]]\nname = 'Gone'\naddress = 'tcp://{}@127.0.0.1:1'\n",
            "0".repeat(64)
        ),
    )
    .unwrap();

    let run = |args: &[&str], device_env: Option<&str>| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_condr"));
        command
            .args(args)
            .env("CONDR_SOCKET_PATH", &local_socket)
            .env("CONDR_CONFIG_DIR", &config_dir)
            .env("CONDR_DATA_DIR", &config_dir)
            .env_remove("CONDR_PANE_ID")
            .env_remove("CONDR_DEVICE");
        if let Some(device) = device_env {
            command.env("CONDR_DEVICE", device);
        }
        command.output().unwrap()
    };
    let ok = |args: &[&str], device_env: Option<&str>| {
        let output = run(args, device_env);
        assert!(
            output.status.success(),
            "{args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };

    let cwd = root.to_str().unwrap();
    let created = ok(
        &[
            "--device",
            "Lab",
            "workspace",
            "create",
            "--cwd",
            cwd,
            "--label",
            "remote",
        ],
        None,
    );
    assert_eq!(created["workspace"]["name"], "remote");
    assert!(created["workspace"].get("device").is_none());

    // The local Server is untouched; the remote one holds the Workspace.
    assert_eq!(
        ok(&["workspace", "list"], None)["workspaces"],
        Value::Array(vec![])
    );
    let remote_list = ok(&["workspace", "list"], Some("Lab"))["workspaces"].clone();
    assert_eq!(remote_list.as_array().unwrap().len(), 1);
    assert!(remote_list[0].get("device").is_none());

    let everywhere = ok(&["workspace", "list", "--all-devices"], None);
    let workspaces = everywhere["workspaces"].as_array().unwrap();
    assert_eq!(workspaces.len(), 1, "{everywhere}");
    assert_eq!(workspaces[0]["device"], "Lab");
    assert_eq!(workspaces[0]["name"], "remote");
    assert_eq!(everywhere["unreachable"][0]["device"], "Gone");
    assert!(everywhere["unreachable"][0]["error"].is_string());

    // Listing from Lab's point of view skips Lab itself.
    let from_lab = ok(&["workspace", "list", "--all-devices"], Some("Lab"));
    assert_eq!(from_lab["workspaces"].as_array().unwrap().len(), 1);
    assert!(from_lab["workspaces"][0].get("device").is_none());

    let devices = ok(&["device", "list"], None)["devices"].clone();
    let lab = devices
        .as_array()
        .unwrap()
        .iter()
        .find(|device| device["name"] == "Lab")
        .unwrap();
    assert_eq!(lab["reachable"], true, "{devices}");
    assert_eq!(lab["workspace_count"], 1);
    assert_eq!(
        lab["address"],
        format!("tcp://{address}"),
        "no key material"
    );
    let gone = devices
        .as_array()
        .unwrap()
        .iter()
        .find(|device| device["name"] == "Gone")
        .unwrap();
    assert_eq!(gone["reachable"], false);
    assert!(gone["error"].is_string());

    let missing = run(&["--device", "Nope", "workspace", "list"], None);
    assert_eq!(missing.status.code(), Some(1));
    let error: Value = serde_json::from_slice(&missing.stderr).unwrap();
    assert_eq!(error["error"]["code"], "device_not_found");
    assert!(
        error["error"]["message"].as_str().unwrap().contains("Lab"),
        "{error}"
    );

    remote_handle.stop();
    local_handle.stop();
    remote_thread.join().unwrap().unwrap();
    local_thread.join().unwrap().unwrap();
    let _ = std::fs::remove_dir_all(root);
}

/// `agent hooks` and `agent skill` edit this machine's agent configuration, so a Device
/// target is refused before any Device is looked up or any file is touched.
#[test]
fn agent_hooks_and_skill_refuse_a_device_target() {
    let missing = std::env::temp_dir().join("condr-cli-no-server.sock");
    for args in [
        &["--device", "Nope", "agent", "hooks", "status", "claude"][..],
        &["--device", "Nope", "agent", "skill", "install"],
    ] {
        assert_eq!(err(&missing, args)["code"], "local_only", "{args:?}");
    }
}

/// `agent skill` runs on this machine, for the agents on the CLI's PATH (ADR 0105).
#[cfg(unix)]
#[test]
fn agent_skill_installs_reports_and_removes_the_skill_in_this_home() {
    let home = std::env::temp_dir().join(format!("condr-skill-home-{}", uuid::Uuid::now_v7()));
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let claude = bin.join("claude");
    std::fs::write(&claude, "#!/bin/sh\n").unwrap();
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
    let skill = |action: &str| {
        let output = Command::new(env!("CARGO_BIN_EXE_condr"))
            .args(["agent", "skill", action])
            .env("HOME", &home)
            .env("PATH", &bin)
            .env_remove("CLAUDE_CONFIG_DIR")
            .env_remove("CONDR_DEVICE")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice::<Value>(&output.stdout).unwrap()
    };
    let shared = home.join(".agents/skills/condr/SKILL.md");
    let own = home.join(".claude/skills/condr/SKILL.md");
    assert_eq!(skill("status")["state"], "missing");
    assert!(!shared.exists());

    let report = skill("install");
    assert_eq!(report["state"], "installed");
    assert_eq!(report["agents"][0]["agent"], "claude");
    assert_eq!(report["agents"][0]["state"], "installed");
    assert_eq!(report["agents"][0]["path"], own.to_str().unwrap());
    for path in [&shared, &own] {
        assert_eq!(
            std::fs::read(path).unwrap(),
            condr_core::agent_skill::SKILL.as_bytes()
        );
    }

    assert_eq!(skill("uninstall")["state"], "missing");
    assert!(!shared.exists() && !own.exists());
    std::fs::remove_dir_all(home).unwrap();
}

/// The codes of the CLI reference's error table under `heading`, in order.
fn documented_codes(reference: &str, heading: &str) -> Vec<String> {
    let table = &reference[reference.find(heading).unwrap()..];
    let table = &table[..table[heading.len()..]
        .find("\n#")
        .map_or(table.len(), |end| end + heading.len())];
    table
        .lines()
        .filter_map(|line| line.strip_prefix("| `"))
        .flat_map(|row| row.split(" |").next().unwrap().split(" / "))
        .map(|code| code.trim_matches('`').to_owned())
        .collect()
}

/// ADR 0104: each code the CLI reference documents is a Failure kind or one the CLI
/// gives itself, and both languages document the same ones.
#[test]
fn every_documented_error_code_is_a_kind_or_one_the_cli_gives() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let read = |path: &str| std::fs::read_to_string(root.join(path)).unwrap();
    let english = documented_codes(
        &read("website/src/content/docs/docs/reference/cli.md"),
        "### Common error codes",
    );
    let chinese = documented_codes(
        &read("website/src/content/docs/zh-cn/docs/reference/cli.md"),
        "### 常见错误码",
    );
    assert!(
        english.contains(&"server_not_running".to_owned()),
        "the table reads"
    );
    assert_eq!(chinese, english);

    let mut given = read("crates/condr-core/src/protocol/calls.rs");
    given.push_str(&read("crates/condr-server/src/cli.rs"));
    for entry in std::fs::read_dir(root.join("crates/condr-server/src/cli")).unwrap() {
        given.push_str(&std::fs::read_to_string(entry.unwrap().path()).unwrap());
    }
    let unknown = english
        .iter()
        .filter(|code| !given.contains(&format!("\"{code}\"")))
        .collect::<Vec<_>>();
    assert!(
        unknown.is_empty(),
        "documented codes nothing gives: {unknown:?}"
    );
}
