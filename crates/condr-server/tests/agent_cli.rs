#[cfg(unix)]
use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use condr_core::protocol::{
    AgentRequest, AgentResponse, AgentStart, AgentWait, ClientMessage, ServerMessage, read_message,
    write_message,
};
use condr_host::{ClientConnection, Endpoint};
use serde_json::Value;

mod common;
use common::unique_suffix;

struct Server {
    child: Child,
    #[cfg_attr(not(unix), allow(dead_code))]
    command: Command,
    root: PathBuf,
    endpoint: Endpoint,
    last_pane: std::cell::Cell<Option<u64>>,
}

impl Server {
    fn start() -> Self {
        Self::start_with(|_, _| {})
    }

    /// `configure` gets the configuration and data directory before the Server starts, and
    /// its command.
    fn start_with(configure: impl FnOnce(&std::path::Path, &mut Command)) -> Self {
        let root = std::env::temp_dir().join(format!("condr-agent-cli-{}", unique_suffix()));
        let bin = root.join("bin directory");
        std::fs::create_dir_all(&bin).unwrap();
        let config = root.join("config/condr");
        std::fs::create_dir_all(&config).unwrap();
        let shell = if cfg!(windows) {
            "powershell.exe"
        } else {
            "/bin/sh"
        };
        std::fs::write(
            config.join("config.toml"),
            format!("[server.terminal]\nshell = '{shell}'\n"),
        )
        .unwrap();
        // Fixtures from one script: the agent slug is the executable's own name. The
        // Windows fixture is this test executable copied under each name.
        for kind in ["claude", "codex", "kimi"] {
            let executable = bin.join(if cfg!(windows) {
                format!("{kind}.exe")
            } else {
                kind.to_owned()
            });
            #[cfg(windows)]
            std::fs::copy(std::env::current_exe().unwrap(), &executable).unwrap();
            #[cfg(unix)]
            {
                std::fs::write(
                    &executable,
                    r#"#!/bin/sh
[ "$1" = --version ] && echo "$(basename "$0")-cli 0.165.0" && exit
printf 'started\n' >> "$CONDR_TEST_STARTS"
printf '%s\n' "$@" > "$CONDR_TEST_ARGS"
[ "$1" = --no-daemon ] && shift
agent="$(basename "$0")"
report() { printf '{"session_id":"%s","source":"startup"}' "${2:-fixture}" | condr agent-hook "$agent" "$1"; }
# Kimi Code reports its own state over OSC 7501; its hooks only name the conversation.
status() { [ "$agent" = kimi ] && printf '\033]7501;state=%s:app=kimi-code\033\\' "$1"; }
case "$1" in
  --exit) exit 0 ;;
  --blocked) report permission-request ;;
  --working) report prompt-submit ;;
  --silent | resume) ;;
  *) report session-start; status idle ;;
esac
while IFS= read -r line; do
  printf '%s\n' "$line" >> "$CONDR_TEST_PROMPTS"
  [ "$line" = quit ] && exit 0
  # Names a new conversation before the turn, as Pi, OMP and Copilot do.
  [ "$line" = renamed ] && report session-start renamed && sleep 1
  if [ "$line" = detached ]; then
    # A hook in a session of its own, as Grok runs them, with no ps to find a terminal.
    printf '{"session_id":"detached"}' |
      PATH="$(dirname "$(command -v condr)")" /usr/bin/setsid -w condr agent-hook "$agent" session-start
    continue
  fi
  report prompt-submit
  # Kimi Code clears its record and reports idle again before its turn works.
  [ "$agent" = kimi ] && status clear && sleep 0.5 && status idle && sleep 0.5
  status working
  sleep 1
  report stop
  status done
done
"#,
                )
                .unwrap();
                std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755))
                    .unwrap();
            }
        }
        #[cfg(windows)]
        let path = std::env::join_paths(
            std::iter::once(bin).chain(std::env::split_paths(&std::env::var_os("PATH").unwrap())),
        )
        .unwrap();
        #[cfg(unix)]
        let path =
            std::env::join_paths([bin, PathBuf::from("/usr/bin"), PathBuf::from("/bin")]).unwrap();
        let endpoint = Endpoint::local(root.join("server.sock"));
        let mut command = Command::new(env!("CARGO_BIN_EXE_condr"));
        command
            .args(["server", "run", "--endpoint"])
            .arg(endpoint.as_local_path().unwrap())
            .arg("--snapshot")
            .arg(root.join("session.bin"))
            .env("CONDR_CONFIG_DIR", &config)
            .env("CONDR_DATA_DIR", &config)
            .env("CONDR_LOG_DIR", &config)
            .env("PATH", path)
            .env("CONDR_TEST_STARTS", root.join("starts"))
            .env("CONDR_TEST_ARGS", root.join("args"))
            .env("CONDR_TEST_PROMPTS", root.join("prompts"))
            .stdout(Stdio::null())
            .stderr(Stdio::inherit());
        configure(&config, &mut command);
        let child = command.spawn().unwrap();
        let server = Self {
            child,
            command,
            root,
            endpoint,
            last_pane: std::cell::Cell::new(None),
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        while server.endpoint.connect().is_err() {
            assert!(Instant::now() < deadline, "Server failed to bind");
            thread::sleep(Duration::from_millis(20));
        }
        server
    }

    fn command(&self, args: &[&str]) -> Command {
        // The Windows fixture is this test executable copied as <kind>.exe. Exact
        // test filters after `--` carry arbitrary native arguments to the helper.
        #[cfg(windows)]
        let args = if args.starts_with(&["agent", "start"]) {
            let split = args
                .iter()
                .position(|arg| *arg == "--")
                .unwrap_or(args.len());
            let mut launch = args[..split].to_vec();
            launch.extend([
                "--",
                "--exact",
                "windows_agent_fixture",
                "--nocapture",
                "--test-threads=1",
                "--",
            ]);
            launch.extend(args.get(split + 1..).unwrap_or_default());
            launch
        } else {
            args.to_vec()
        };
        let mut command = Command::new(env!("CARGO_BIN_EXE_condr"));
        command
            .args(args)
            .env("CONDR_SOCKET_PATH", self.endpoint.as_local_path().unwrap())
            .env_remove("CONDR_PANE_ID");
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    /// What the last Pane shows and whether the fixture ever started: the context a timeout
    /// needs to tell a lost launch from a lost hook report.
    fn diagnostics(&self) -> String {
        let screen = self.last_pane.get().map(|pane| {
            String::from_utf8_lossy(&self.run(&["pane", "read", &pane.to_string()]).stdout)
                .into_owned()
        });
        format!(
            "fixture starts: {:?}; args: {:?}; last pane screen:
{}",
            std::fs::read_to_string(self.root.join("starts")).ok(),
            std::fs::read_to_string(self.root.join("args")).ok(),
            screen.unwrap_or_default()
        )
    }

    fn ok(&self, args: &[&str]) -> Value {
        let output = self.run(args);
        assert!(
            output.status.success(),
            "{args:?}: {}
{}",
            String::from_utf8_lossy(&output.stderr),
            self.diagnostics()
        );
        serde_json::from_slice(&output.stdout).unwrap()
    }

    fn err(&self, args: &[&str]) -> String {
        let output = self.run(args);
        assert_eq!(
            output.status.code(),
            Some(1),
            "{args:?}: {output:?}
{}",
            self.diagnostics()
        );
        serde_json::from_slice::<Value>(&output.stderr).unwrap()["error"]["code"]
            .as_str()
            .unwrap()
            .into()
    }

    fn pane(&self) -> String {
        let pane = self.ok(&["workspace", "create", "--cwd", self.root.to_str().unwrap()])
            ["root_pane"]["pane_id"]
            .as_u64()
            .unwrap();
        self.last_pane.set(Some(pane));
        pane.to_string()
    }

    fn connect(&self) -> ClientConnection {
        ClientConnection::connect_overview(&self.endpoint, "agent-test").unwrap()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = condr_host::stop_server(&self.endpoint);
        let deadline = Instant::now() + Duration::from_secs(10);
        while self.child.try_wait().ok().flatten().is_none() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[cfg(windows)]
#[test]
fn windows_agent_fixture() {
    use std::io::{BufRead as _, Write as _};

    let exe = std::env::current_exe().unwrap();
    let Some(slug) = exe
        .file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|stem| ["claude", "codex", "kimi"].contains(stem))
        .map(str::to_owned)
    else {
        return;
    };
    let append = |key: &str, text: &str| {
        let mut file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(std::env::var_os(key).unwrap())
            .unwrap();
        writeln!(file, "{text}").unwrap();
    };
    let report = |event: &str, session: &str| {
        use std::process::{Command, Stdio};
        let mut hook = Command::new("condr")
            .args(["agent-hook", &slug, event])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        hook.stdin
            .take()
            .unwrap()
            .write_all(format!(r#"{{"session_id":"{session}","source":"startup"}}"#).as_bytes())
            .unwrap();
        hook.wait().unwrap();
    };
    let status = |state: &str| {
        if slug == "kimi" {
            print!("\x1b]7501;state={state}:app=kimi-code\x1b\\");
            std::io::stdout().flush().unwrap();
        }
    };
    let args = std::env::args()
        .skip_while(|arg| arg != "--")
        .skip(1)
        .collect::<Vec<_>>();
    append("CONDR_TEST_STARTS", "started");
    std::fs::write(
        std::env::var_os("CONDR_TEST_ARGS").unwrap(),
        format!("{}\n", args.join("\n")),
    )
    .unwrap();
    match args.first().map(String::as_str) {
        Some("--exit") => return,
        Some("--blocked") => report("permission-request", "fixture"),
        Some("--working") => report("prompt-submit", "fixture"),
        Some("--silent") => {}
        _ => {
            report("session-start", "fixture");
            status("idle");
        }
    }
    for line in std::io::stdin().lock().lines() {
        let line = line.unwrap();
        append("CONDR_TEST_PROMPTS", &line);
        if line == "quit" {
            return;
        }
        if line == "renamed" {
            report("session-start", "renamed");
            thread::sleep(Duration::from_secs(1));
        }
        report("prompt-submit", "fixture");
        if slug == "kimi" {
            status("clear");
            thread::sleep(Duration::from_millis(500));
            status("idle");
            thread::sleep(Duration::from_millis(500));
        }
        status("working");
        thread::sleep(Duration::from_secs(1));
        report("stop", "fixture");
        status("done");
    }
}

#[test]
fn pane_cli_survives_a_child_shell_path_reset() {
    let server = Server::start();
    let pane = server.pane();
    let command = if cfg!(windows) {
        r#"$env:PATH = $env:SystemRoot; & $env:CONDR_BIN_PATH pane current | Out-File -Encoding ascii pane-current.json"#
    } else {
        r#"/bin/sh -lc 'PATH=/usr/bin:/bin; export PATH; "$CONDR_BIN_PATH" pane current > pane-current.json'"#
    };
    server.ok(&["pane", "run", &pane, command]);
    // Bounded by the shell's start under parallel test load: Windows PowerShell on a CI
    // runner can take longer than five seconds to show its first prompt.
    let deadline = Instant::now() + Duration::from_secs(30);
    let current = loop {
        if let Some(current) = std::fs::read(server.root.join("pane-current.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        {
            break current;
        }
        assert!(
            Instant::now() < deadline,
            "Pane CLI failed after PATH reset: {}",
            String::from_utf8_lossy(&server.run(&["pane", "read", &pane]).stdout)
        );
        thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(current["pane"]["pane_id"], pane.parse::<u64>().unwrap());
}

#[test]
fn discovers_on_server_starts_once_and_prompts_by_name() {
    let server = Server::start();
    let agents = server.ok(&["agent", "available"]);
    let codex = agents["agents"]
        .as_array()
        .unwrap()
        .iter()
        .find(|agent| agent["agent"] == "codex")
        .unwrap();
    assert_eq!(
        codex["executable"],
        server
            .root
            .join("bin directory")
            .join(if cfg!(windows) { "codex.exe" } else { "codex" })
            .to_str()
            .unwrap()
    );
    let pane = server.pane();
    let args = [
        "",
        "one two",
        "a'b\"c",
        "$(touch injected); $HOME",
        "trailing\\",
    ];
    let mut launch = vec![
        "agent", "start", "worker", "--kind", "claude", "--pane", &pane, "--",
    ];
    launch.extend(args);
    let mut pending = server
        .command(&launch)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // The name is reserved once the Server accepts the launch; how soon that is depends
    // on how fast a CLI process starts under parallel test load, so the wait is bounded
    // by the launch's own timeout and ends early when the launcher fails.
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let listed = server.ok(&["agent", "list"]);
        if !listed["agents"].as_array().unwrap().is_empty() {
            assert_eq!(listed["agents"][0]["launch_pending"], true);
            break;
        }
        if let Some(status) = pending.try_wait().unwrap()
            && !status.success()
        {
            panic!(
                "agent start exited with {status} before its name was reserved\n{}",
                server.diagnostics()
            );
        }
        assert!(Instant::now() < deadline, "launch name was not reserved");
        thread::sleep(Duration::from_millis(20));
    }
    let rejected = server
        .connect()
        .agent(AgentRequest::StartAgent(AgentStart {
            name: "competitor".into(),
            kind: condr_core::AgentKind::Claude,
            pane_id: condr_core::PaneId::from_u64(pane.parse().unwrap()),
            args: Vec::new(),
            timeout_ms: 30_000,
            conversation: None,
            here: false,
        }))
        .unwrap()
        .unwrap_err();
    assert_eq!(rejected.kind, "pane_busy");
    let output = pending.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}
{}",
        String::from_utf8_lossy(&output.stderr),
        server.diagnostics()
    );
    let started: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(started["agent"]["name"], "worker");
    assert_eq!(started["agent"]["agent_status"], "idle");
    assert_eq!(
        std::fs::read_to_string(server.root.join("args")).unwrap(),
        format!("{}\n", args.join("\n"))
    );
    assert!(!server.root.join("injected").exists());
    // New CLI connections retain the same runtime name, and never start twice.
    assert_eq!(server.ok(&["agent", "list"])["agents"][0]["name"], "worker");
    assert_eq!(
        server.err(&[
            "agent", "start", "worker", "--kind", "claude", "--pane", &pane
        ]),
        "agent_name_in_use"
    );
    assert_eq!(
        server.err(&[
            "agent", "start", "second", "--kind", "claude", "--pane", &pane
        ]),
        "pane_busy"
    );
    assert_eq!(
        std::fs::read_to_string(server.root.join("starts")).unwrap(),
        "started\n"
    );
    assert_eq!(
        server.err(&[
            "agent",
            "prompt",
            "worker",
            "do not send",
            "--wait",
            "--until",
            "typo"
        ]),
        "invalid_agent_state"
    );
    assert!(!server.root.join("prompts").exists());
    let prompted = server.ok(&[
        "agent",
        "prompt",
        "worker",
        "hello",
        "--wait",
        "--timeout",
        "8000",
    ]);
    assert_eq!(prompted["agent"]["agent_status"], "done");
    assert_eq!(
        std::fs::read_to_string(server.root.join("prompts")).unwrap(),
        "hello\n"
    );
    assert_eq!(
        server.ok(&["agent", "wait", &pane, "--timeout", "1000"])["agent"]["name"],
        "worker"
    );
    assert_eq!(
        server.err(&["agent", "wait", "codex", "--timeout", "1"]),
        "agent_not_found"
    );
    assert_eq!(
        server.err(&[
            "agent",
            "wait",
            "worker",
            "--until",
            "blocked",
            "--timeout",
            "50"
        ]),
        "agent_timeout"
    );
    assert_eq!(
        server.err(&[
            "agent",
            "prompt",
            "worker",
            "quit",
            "--wait",
            "--timeout",
            "8000"
        ]),
        "agent_not_running",
        "{}",
        String::from_utf8_lossy(&server.run(&["pane", "read", &pane]).stdout)
    );
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        if server.ok(&["agent", "list"])["agents"]
            .as_array()
            .unwrap()
            .is_empty()
        {
            break;
        }
        assert!(Instant::now() < deadline, "exited agent retained its name");
        thread::sleep(Duration::from_millis(100));
    }
    assert_eq!(server.ok(&launch)["agent"]["name"], "worker");
}

/// The first prompt often makes an agent name its conversation before it reports working;
/// `--wait` waits for the turn, not for that.
/// ADR 0083: one worktree per Agent, the Agent started in it on its first prompt and named
/// after the branch.
#[cfg(unix)]
#[test]
fn worktree_create_starts_an_agent_named_after_its_branch_on_its_first_prompt() {
    let server = Server::start();
    let repository = server.root.join("repository");
    std::fs::create_dir_all(&repository).unwrap();
    for args in [
        &["init", "-q", "--initial-branch", "main"][..],
        &["config", "user.name", "Condr Tests"],
        &["config", "user.email", "condr@example.invalid"],
        &["commit", "-q", "--allow-empty", "-m", "initial"],
    ] {
        let status = Command::new("git")
            .args(args)
            .current_dir(&repository)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    }
    let parent = server.ok(&["workspace", "create", "--cwd", repository.to_str().unwrap()])
        ["workspace"]["workspace_id"]
        .to_string();
    let created = server.ok(&[
        "worktree",
        "create",
        "feat/One",
        "--parent",
        &parent,
        "--agent",
        "claude",
        "--prompt",
        "fix the login redirect",
    ]);
    assert_eq!(created["agent"]["name"], "feat-one");
    assert_eq!(created["agent"]["pane_id"], created["root_pane"]["pane_id"]);
    assert!(
        created["workspace"]["root_directory"]
            .as_str()
            .unwrap()
            .ends_with("feat-One")
    );
    assert_eq!(
        std::fs::read_to_string(server.root.join("args")).unwrap(),
        "fix the login redirect\n"
    );
}

/// ADR 0084: a new worktree copies the ignored files its include file names, runs the setup
/// its `condr.toml` declares once approved, with the roots in its environment, before the
/// Agent, which a failed setup keeps from starting; `[run]` commands run in a Tab of their
/// own once approved. ADR 0086: both files are the repository's own, as they are on disk.
#[cfg(unix)]
#[test]
fn a_worktree_is_made_ready_before_its_agent_and_runs_its_declared_commands() {
    // A shell whose integration marks each command's end, which macOS's bash 3.2 lacks.
    let shell = if std::path::Path::new("/bin/zsh").exists() {
        "/bin/zsh"
    } else {
        "/bin/bash"
    };
    let server = Server::start_with(|config, _| {
        std::fs::write(
            config.join("config.toml"),
            format!("[server.terminal]\nshell = '{shell}'\n"),
        )
        .unwrap();
    });
    let repository = server.root.join("repository");
    std::fs::create_dir_all(&repository).unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .args(args)
            .current_dir(&repository)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
    };
    git(&["init", "-q", "--initial-branch", "main"]);
    git(&["config", "user.name", "Condr Tests"]);
    git(&["config", "user.email", "condr@example.invalid"]);
    std::fs::write(
        repository.join(".gitignore"),
        ".env\nsetup-ran\nrun-ran\nserved\nstubborn\n",
    )
    .unwrap();
    std::fs::write(repository.join(".worktreeinclude"), ".env\n").unwrap();
    std::fs::write(
        repository.join("condr.toml"),
        "[worktree]\nsetup = \"\"\"\ntest -f .env\nprintf '%s' \"$CONDR_REPOSITORY_ROOT\" > setup-ran\n\"\"\"\n\n[run]\nhello = \"printf hi > run-ran\"\n",
    )
    .unwrap();
    git(&["add", ".gitignore"]);
    git(&["commit", "-q", "-m", "initial"]);
    std::fs::write(repository.join(".env"), "SECRET=1\n").unwrap();

    let parent = server.ok(&["workspace", "create", "--cwd", repository.to_str().unwrap()])
        ["workspace"]["workspace_id"]
        .to_string();
    let root =
        |created: &Value| PathBuf::from(created["workspace"]["root_directory"].as_str().unwrap());
    let wait_for = |path: PathBuf| {
        let deadline = Instant::now() + Duration::from_secs(20);
        loop {
            // The shell makes the file before it writes to it.
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            if !text.is_empty() {
                return text;
            }
            assert!(
                Instant::now() < deadline,
                "{} never appeared",
                path.display()
            );
            thread::sleep(Duration::from_millis(50));
        }
    };

    // Unapproved and not trusted: the files come, the setup does not run.
    let skipped = server.ok(&["worktree", "create", "feat/skipped", "--parent", &parent]);
    assert!(
        skipped["setup"].as_str().unwrap().starts_with("skipped"),
        "{skipped}"
    );
    assert_eq!(
        std::fs::read_to_string(root(&skipped).join(".env")).unwrap(),
        "SECRET=1\n"
    );

    // Trusted: approved, run in the first Pane, and the Agent after it.
    let trusted = server.ok(&[
        "worktree",
        "create",
        "feat/trusted",
        "--parent",
        &parent,
        "--trust",
        "--agent",
        "claude",
        "--prompt",
        "go",
    ]);
    assert_eq!(trusted["setup"], "running");
    // As the Workspace was opened, through any link.
    assert_eq!(
        std::fs::read_to_string(root(&trusted).join("setup-ran")).unwrap(),
        repository.to_str().unwrap(),
        "the setup ran with the repository's root before the Agent started"
    );
    assert_eq!(trusted["agent"]["name"], "feat-trusted");

    // Approved once, it runs without --trust from now on.
    let approved = server.ok(&["worktree", "create", "feat/approved", "--parent", &parent]);
    assert_eq!(approved["setup"], "running");
    wait_for(root(&approved).join("setup-ran"));

    // From a Workspace on a folder inside the repository, its Panes still have the
    // repository's own root, as its teardown does.
    std::fs::create_dir_all(repository.join("api")).unwrap();
    let inner = server.ok(&[
        "workspace",
        "create",
        "--cwd",
        repository.join("api").to_str().unwrap(),
    ])["workspace"]["workspace_id"]
        .to_string();
    let from_inner = server.ok(&["worktree", "create", "feat/inner", "--parent", &inner]);
    assert_eq!(
        wait_for(root(&from_inner).join("setup-ran")),
        repository.to_str().unwrap()
    );

    // Create runs the setup it showed, not one the file says since.
    let mut connection = server.connect();
    let condr_core::protocol::LayoutResult::WorkspaceCreated { workspace_id, .. } = connection
        .layout(condr_core::protocol::LayoutCommand::CreateWorktree {
            parent_workspace_id: condr_core::WorkspaceId::from_u64(parent.parse().unwrap()),
            branch: "feat/shown".into(),
            start: Some("main".into()),
            setup: condr_core::WorktreeSetup::Run(Some("printf other".into())),
            folder: None,
            copy_include: true,
            chat: None,
        })
        .unwrap()
        .unwrap()
    else {
        panic!("a created worktree");
    };
    let status = connection
        .worktree_setup_status(workspace_id)
        .unwrap()
        .unwrap();
    assert!(status.contains("changed after it was shown"), "{status}");

    // A failed setup, as the file now says uncommitted, keeps its worktree and the Agent
    // from starting.
    std::fs::write(
        repository.join("condr.toml"),
        "[worktree]\nsetup = \"exit 3\"\n\n[run]\nhello = \"printf hi > run-ran\"\n",
    )
    .unwrap();
    let output = server.run(&[
        "worktree", "create", "failing", "--parent", &parent, "--trust", "--agent", "claude",
    ]);
    assert_eq!(output.status.code(), Some(1));
    let error: Value = serde_json::from_slice(&output.stderr).unwrap();
    assert_eq!(error["error"]["code"], "setup_failed", "{error}");
    assert!(
        repository
            .with_extension("worktrees")
            .join("failing")
            .is_dir()
    );

    // `[run]`: refused until approved, then a Tab of its own, where it runs again once it
    // ended (ADR 0088).
    let mut connection = server.connect();
    let workspace = condr_core::WorkspaceId::from_u64(parent.parse().unwrap());
    let run = |connection: &mut ClientConnection, approve: bool| {
        connection
            .layout(condr_core::protocol::LayoutCommand::RunCommand {
                workspace_id: workspace,
                name: "hello".into(),
                command: "printf hi > run-ran".into(),
                approve,
                restart: false,
            })
            .unwrap()
    };
    assert!(
        run(&mut connection, false)
            .unwrap_err()
            .message
            .contains("not approved")
    );
    let condr_core::protocol::LayoutResult::TabCreated { tab_id, .. } =
        run(&mut connection, true).unwrap()
    else {
        panic!("a Tab for the command");
    };
    assert_eq!(wait_for(repository.join("run-ran")), "hi");
    std::fs::remove_file(repository.join("run-ran")).unwrap();
    // Until the shell says the command ended, Run only shows its Tab.
    let deadline = Instant::now() + Duration::from_secs(20);
    while !repository.join("run-ran").exists() {
        assert!(Instant::now() < deadline, "the command never ran again");
        let condr_core::protocol::LayoutResult::TabCreated { tab_id: again, .. } =
            run(&mut connection, false).unwrap()
        else {
            panic!("the same Tab");
        };
        assert_eq!(again, tab_id, "a second run uses the Tab it ran in");
        thread::sleep(Duration::from_millis(500));
    }

    // ADR 0086: Repository Settings reads the repository's files from a worktree too, and
    // what it saves is approved, so the next worktree runs it without --trust.
    use condr_core::protocol::{
        RepositoryRequest, SaveRepositorySettings, SaveRunConfigurations, WorkspaceQuery,
    };
    let worktree =
        condr_core::WorkspaceId::from_u64(approved["workspace"]["workspace_id"].as_u64().unwrap());
    let settings = repository_settings(
        &mut connection,
        RepositoryRequest::GetRepositorySettings(WorkspaceQuery {
            workspace_id: worktree,
        }),
    )
    .unwrap();
    assert!(settings.repository.ends_with("repository"), "{settings:?}");
    assert_eq!(settings.setup.as_deref(), Some("exit 3"));
    assert_eq!(settings.include.as_deref(), Some(".env\n"));
    assert_eq!(settings.run[0].name, "hello");
    assert!(settings.run[0].approved);
    assert!(
        settings.setup_approved,
        "the failing setup ran with --trust"
    );
    let saved = repository_settings(
        &mut connection,
        RepositoryRequest::SaveRepositorySettings(SaveRepositorySettings {
            workspace_id: worktree,
            setup: Some("printf saved > setup-ran".into()),
            teardown: None,
            include: None,
        }),
    )
    .unwrap();
    assert!(saved.setup_approved, "{saved:?}");
    assert_eq!(saved.include, None, "a blank include file goes");
    assert!(!repository.join(".worktreeinclude").exists());
    assert_eq!(
        std::fs::read_to_string(repository.join("condr.toml")).unwrap(),
        "[worktree]\nsetup = \"printf saved > setup-ran\"\n\n[run]\nhello = \"printf hi > run-ran\"\n"
    );
    let next = server.ok(&["worktree", "create", "feat/saved", "--parent", &parent]);
    assert_eq!(next["setup"], "running", "{next}");
    assert_eq!(wait_for(root(&next).join("setup-ran")), "saved");

    // ADR 0088: run configurations saved in order and approved; one that still runs is
    // stopped and run again when asked to, and one that may run several times gets a
    // second Tab.
    let configuration = |name: &str, command: &str, parallel| condr_core::RunConfiguration {
        name: name.into(),
        command: command.into(),
        parallel,
    };
    let saved = repository_settings(
        &mut connection,
        RepositoryRequest::SaveRunConfigurations(SaveRunConfigurations {
            workspace_id: workspace,
            configurations: vec![
                configuration("greet", "printf hi > run-ran", false),
                configuration("serve", SERVE, false),
                configuration("tick", "sleep 60", true),
                configuration("stubborn", STUBBORN, false),
            ],
            renamed: vec![("hello".into(), "greet".into())],
        }),
    )
    .unwrap();
    let names: Vec<_> = saved.run.iter().map(|run| run.name.as_str()).collect();
    assert_eq!(names, ["greet", "serve", "tick", "stubborn"]);
    assert!(saved.run.iter().all(|run| run.approved), "{saved:?}");
    assert!(saved.run[2].parallel);
    let start =
        |connection: &mut ClientConnection, name: &str, command: &str, restart| match connection
            .layout(condr_core::protocol::LayoutCommand::RunCommand {
                workspace_id: workspace,
                name: name.into(),
                command: command.into(),
                approve: false,
                restart,
            })
            .unwrap()
            .unwrap()
        {
            condr_core::protocol::LayoutResult::TabCreated { tab_id, .. } => tab_id,
            other => panic!("{other:?}"),
        };
    let served = repository.join("served");
    let serve = start(&mut connection, "serve", SERVE, false);
    assert_eq!(wait_for(served.clone()), "x");
    assert_eq!(
        start(&mut connection, "serve", SERVE, false),
        serve,
        "a running command only shows"
    );
    assert_eq!(
        start(&mut connection, "serve", SERVE, true),
        serve,
        "Rerun stops it in its own Tab"
    );
    let deadline = Instant::now() + Duration::from_secs(20);
    while std::fs::read_to_string(&served).unwrap() != "xx" {
        assert!(Instant::now() < deadline, "Rerun never ran it again");
        thread::sleep(Duration::from_millis(50));
    }
    let tick = start(&mut connection, "tick", "sleep 60", false);
    let second = start(&mut connection, "tick", "sleep 60", false);
    assert_ne!(tick, second, "several may run at once");

    // One that ignores Ctrl+C has its Tab closed and runs in a new one.
    let stubborn = repository.join("stubborn");
    start(&mut connection, "stubborn", STUBBORN, false);
    assert_eq!(wait_for(stubborn.clone()), "y");
    start(&mut connection, "stubborn", STUBBORN, true);
    let deadline = Instant::now() + Duration::from_secs(30);
    while std::fs::read_to_string(&stubborn).unwrap() != "yy" {
        assert!(Instant::now() < deadline, "Rerun never replaced its Tab");
        thread::sleep(Duration::from_millis(50));
    }
}

// Each writes its file a second after it started, when the Server has seen the shell say so.
#[cfg(unix)]
const SERVE: &str = "sleep 1; printf x >> served; sleep 60";
#[cfg(unix)]
const STUBBORN: &str = "trap '' INT; sleep 1; printf y >> stubborn; sleep 60";

/// What Repository Settings answers `request` with (ADR 0086).
#[cfg(unix)]
fn repository_settings(
    connection: &mut ClientConnection,
    request: condr_core::protocol::RepositoryRequest,
) -> Result<condr_core::protocol::RepositorySettings, String> {
    use condr_core::protocol::Answer;
    match connection.call(request).unwrap() {
        Answer::GetRepositorySettings { outcome, .. }
        | Answer::SaveRepositorySettings { outcome, .. }
        | Answer::SaveRunConfigurations { outcome, .. } => {
            outcome.map_err(|failure| failure.message)
        }
        answer => panic!("{answer:?}"),
    }
}

#[test]
fn prompt_wait_outlasts_a_report_that_only_names_the_conversation() {
    let server = Server::start();
    let pane = server.pane();
    server.ok(&[
        "agent", "start", "worker", "--kind", "claude", "--pane", &pane,
    ]);
    let prompted = server.ok(&[
        "agent",
        "prompt",
        "worker",
        "renamed",
        "--wait",
        "--timeout",
        "8000",
    ]);
    assert_eq!(prompted["agent"]["agent_status"], "done");
}

/// Grok runs its hooks without a controlling terminal; on Linux the hook finds the Pane's
/// terminal even where `ps` is missing.
#[cfg(target_os = "linux")]
#[test]
fn a_hook_without_a_terminal_or_ps_still_reaches_its_pane() {
    let server = Server::start();
    let pane = server.pane();
    server.ok(&[
        "agent", "start", "worker", "--kind", "claude", "--pane", &pane,
    ]);
    server.ok(&["agent", "prompt", "worker", "detached"]);
    let deadline = Instant::now() + Duration::from_secs(8);
    while server.ok(&["agent", "list"])["agents"][0]["session_id"] != "detached" {
        assert!(
            Instant::now() < deadline,
            "the hook never reached the Pane\n{}",
            server.diagnostics()
        );
        thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn blocked_timeout_exit_and_disconnect_do_not_report_false_readiness() {
    let server = Server::start();
    let pane = server.pane();
    assert_eq!(
        server.err(&[
            "agent",
            "start",
            "blocked",
            "--kind",
            "claude",
            "--pane",
            &pane,
            "--",
            "--blocked"
        ]),
        "agent_not_ready",
        "{}",
        server.diagnostics()
    );
    assert_eq!(
        server.ok(&["agent", "list"])["agents"][0]["name"],
        "blocked"
    );
    assert_eq!(
        server.err(&["agent", "prompt", "blocked", "do not send"]),
        "agent_not_ready"
    );
    assert!(!server.root.join("prompts").exists());

    let client = server.connect();
    let overview = client.overview().clone();
    let mut stream = client.into_stream();
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write_message(
        &mut stream,
        &ClientMessage::Agent {
            server_id: overview.server_id,
            session_id: overview.session_id,
            command: AgentRequest::WaitAgent(AgentWait {
                target: "blocked".into(),
                until: vec![condr_core::AgentState::Idle],
                timeout_ms: 300_000,
            }),
        },
    )
    .unwrap();
    // The reader is free to service other messages while a wait is pending.
    write_message(
        &mut stream,
        &ClientMessage::Ping {
            server_id: overview.server_id,
            nonce: 987,
        },
    )
    .unwrap();
    assert!(matches!(
        read_message::<_, ServerMessage>(&mut stream).unwrap(),
        ServerMessage::Pong { nonce: 987, .. }
    ));
    drop(stream);
    assert!(matches!(
        server
            .connect()
            .agent(AgentRequest::ListAgents(()))
            .unwrap()
            .unwrap(),
        AgentResponse::ListAgents(_)
    ));

    let working = server.pane();
    assert_eq!(
        server.err(&[
            "agent",
            "start",
            "working",
            "--kind",
            "claude",
            "--pane",
            &working,
            "--timeout",
            "4500",
            "--",
            "--working"
        ]),
        "agent_timeout"
    );
    let exiting = server.pane();
    let failure = server.err(&[
        "agent",
        "start",
        "exiting",
        "--kind",
        "claude",
        "--pane",
        &exiting,
        "--timeout",
        "4500",
        "--",
        "--exit",
    ]);
    assert!(["agent_timeout", "agent_not_running"].contains(&failure.as_str()));
    assert!(
        server.ok(&["agent", "list"])["agents"]
            .as_array()
            .unwrap()
            .iter()
            .all(|agent| agent["name"] != "exiting")
    );
}

#[test]
fn a_codex_that_says_nothing_at_startup_is_ready_once_identified_and_takes_a_first_prompt() {
    let server = Server::start();
    let pane = server.pane();
    // Codex fires SessionStart with the first turn, not at startup (ADR 0014): a fresh one
    // is Unknown, which `agent start` accepts for it once the process is identified.
    let started = server.ok(&[
        "agent", "start", "quiet", "--kind", "codex", "--pane", &pane, "--", "--silent",
    ]);
    assert_eq!(started["agent"]["agent_status"], "unknown");
    assert_eq!(started["agent"]["launch_pending"], false);
    // The first prompt goes in blind; the hooks report from then on.
    let prompted = server.ok(&[
        "agent",
        "prompt",
        "quiet",
        "first",
        "--wait",
        "--timeout",
        "8000",
    ]);
    assert_eq!(prompted["agent"]["agent_status"], "done");
    assert_eq!(
        std::fs::read_to_string(server.root.join("prompts")).unwrap(),
        "first\n"
    );
    // A Claude that has not reported is not ready: its hooks do speak at startup.
    let other = server.pane();
    assert_eq!(
        server.err(&[
            "agent",
            "start",
            "mute",
            "--kind",
            "claude",
            "--pane",
            &other,
            "--timeout",
            "4500",
            "--",
            "--silent",
        ]),
        "agent_timeout"
    );
}

/// Kimi Code's hooks only name its conversation; it is waited on through its own OSC
/// 7501 reports (ADR 0071).
#[test]
fn an_agent_that_reports_its_own_state_is_waited_on_through_its_reports() {
    let server = Server::start();
    let pane = server.pane();
    let started = server.ok(&["agent", "start", "moon", "--kind", "kimi", "--pane", &pane]);
    assert_eq!(started["agent"]["agent_status"], "idle");
    let prompted = server.ok(&[
        "agent",
        "prompt",
        "moon",
        "hello",
        "--wait",
        "--timeout",
        "8000",
    ]);
    assert_eq!(prompted["agent"]["agent_status"], "done");
    assert_eq!(prompted["agent"]["session_id"], "fixture");
}

#[cfg(unix)]
#[test]
fn hooks_persist_the_conversation_and_a_cold_restart_resumes_it_once() {
    use condr_core::{PaneId, Session, SessionSnapshot};
    for (kind, flag) in [("claude", "--resume"), ("codex", "resume")] {
        let mut server = Server::start();
        let pane = server.pane();
        server.ok(&["agent", "start", "worker", "--kind", kind, "--pane", &pane]);
        // Codex start can finish before its first hook, even in this fixture.
        let ready = server.ok(&["agent", "wait", &pane, "--until", "idle"]);
        assert_eq!(ready["agent"]["session_id"], "fixture");
        // Codex runs apart from its shared background server (ADR 0115).
        assert_eq!(
            std::fs::read_to_string(server.root.join("args")).unwrap(),
            if kind == "codex" {
                "--no-daemon\n"
            } else {
                "\n"
            }
        );
        condr_host::stop_server(&server.endpoint).unwrap();
        assert!(server.child.wait().unwrap().success());
        let read_snapshot = || {
            Session::restore(
                SessionSnapshot::from_bytes(
                    &std::fs::read(server.root.join("session.bin")).unwrap(),
                )
                .unwrap(),
            )
            .unwrap()
        };
        let pane_id = PaneId::from_u64(pane.parse().unwrap());
        assert_eq!(
            read_snapshot()
                .pane(pane_id)
                .unwrap()
                .agent_resume()
                .unwrap()
                .session_id,
            "fixture"
        );
        // Only the restored shell's profile can find the CLI; the Server's PATH cannot.
        let profile = server.root.join("resume-shell.rc");
        std::fs::write(
            &profile,
            format!(
                "PATH='{}':\"$PATH\"\nexport PATH\n",
                server.root.join("bin directory").display()
            ),
        )
        .unwrap();
        server
            .command
            .env("PATH", "/usr/bin:/bin")
            .env("ENV", profile);
        server.child = server.command.spawn().unwrap();
        let deadline = Instant::now() + Duration::from_secs(15);
        loop {
            if let Ok(mut connection) =
                ClientConnection::connect_overview(&server.endpoint, "resume-test")
                && let Ok(Ok(AgentResponse::ListAgents(agents))) =
                    connection.agent(AgentRequest::ListAgents(()))
                && agents.iter().any(|a| {
                    a.agent.session_id.as_deref() == Some("fixture")
                        // The saved ID is seeded before Claude's first ready hook arrives.
                        && (kind == "codex" || a.agent.state == condr_core::AgentState::Idle)
                })
            {
                break;
            }
            assert!(Instant::now() < deadline, "{kind} was not resumed");
            thread::sleep(Duration::from_millis(50));
        }
        // Nor can the Server ask that CLI for its version, so it is resumed without a flag
        // an older one would refuse.
        assert_eq!(
            std::fs::read_to_string(server.root.join("args")).unwrap(),
            format!("{flag}\nfixture\n")
        );
        let text = server.connect().read_pane(pane_id, 20).unwrap().unwrap();
        assert!(
            text.lines()
                .any(|line| line.ends_with(&format!("{kind} {flag} fixture"))),
            "resume command was not displayed plainly: {text:?}"
        );
        assert_eq!(
            std::fs::read_to_string(server.root.join("starts"))
                .unwrap()
                .lines()
                .count(),
            2
        );
        // Restored Agents can accept work; the name was runtime-only, so target the Pane.
        server.ok(&["agent", "prompt", &pane, "continue", "--wait"]);
        server.ok(&["pane", "run", &pane, "quit"]);
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            let result = server.ok(&["agent", "list"]);
            if result["agents"].as_array().unwrap().is_empty() {
                break;
            }
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(50));
        }
        condr_host::stop_server(&server.endpoint).unwrap();
        assert!(server.child.wait().unwrap().success());
        assert!(
            read_snapshot()
                .pane(pane_id)
                .unwrap()
                .agent_resume()
                .is_none()
        );
    }
}

/// Condr Cloud on a local port, answering every request 202; each request's head and
/// JSON body arrive on the channel.
fn cloud() -> (String, std::sync::mpsc::Receiver<(String, Value)>) {
    use std::io::{BufRead as _, Read as _, Write as _};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (requests, received) = std::sync::mpsc::channel();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let (Ok(mut stream), requests) = (stream, requests.clone()) else {
                return;
            };
            thread::spawn(move || {
                let mut reader = std::io::BufReader::new(stream.try_clone().unwrap());
                loop {
                    let mut head = String::new();
                    loop {
                        let mut line = String::new();
                        if reader.read_line(&mut line).unwrap_or(0) == 0 {
                            return;
                        }
                        if line == "\r\n" {
                            break;
                        }
                        head.push_str(&line);
                    }
                    let length = header(&head, "content-length").map_or(0, |n| n.parse().unwrap());
                    let mut body = vec![0; length];
                    reader.read_exact(&mut body).unwrap();
                    let _ = requests.send((head, serde_json::from_slice(&body).unwrap()));
                    let reply = r#"{"code":"200"}"#;
                    let _ = write!(
                        stream,
                        "HTTP/1.1 200 OK\r\ncontent-length: {}\r\n\r\n{reply}",
                        reply.len()
                    );
                }
            });
        }
    });
    (url, received)
}

fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    head.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.eq_ignore_ascii_case(name).then(|| value.trim())
    })
}

/// The monitor finds a finished turn on its probe thread and the Server pushes it once,
/// signed, to the paired phone that asked for pushes (ADR 0047).
#[test]
fn a_finished_turn_pushes_once_to_condr_cloud() {
    let (url, requests) = cloud();
    let server_key = condr_client::DeviceKey::generate().unwrap();
    let phone = condr_client::DeviceKey::generate().unwrap();
    let server = Server::start_with(|data, command| {
        let key = data.join("device-key");
        std::fs::write(&key, format!("{}\n", server_key.seed_hex())).unwrap();
        #[cfg(unix)]
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
        std::fs::write(
            data.join("authorized-clients.json"),
            serde_json::json!([{
                "key": phone.public().to_string(),
                "name": "phone",
                "paired_at": 1,
                "last_seen": 1,
                "push": true,
            }])
            .to_string(),
        )
        .unwrap();
        // The stand-in is local; whatever proxy the environment names cannot reach it.
        let config = data.join("config.toml");
        let mut text = std::fs::read_to_string(&config).unwrap();
        text.push_str("\n[network.proxy]\nmode = \"none\"\n");
        std::fs::write(&config, text).unwrap();
        command.env("CONDR_CLOUD_URL", &url);
    });
    let pane = server.pane();
    server.ok(&[
        "agent", "start", "worker", "--kind", "claude", "--pane", &pane,
    ]);
    let now = || {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs()
    };
    let issued_from = now();
    let prompted = server.ok(&[
        "agent",
        "prompt",
        "worker",
        "hello",
        "--wait",
        "--timeout",
        "8000",
    ]);
    assert_eq!(prompted["agent"]["agent_status"], "done");
    let (head, body) = requests
        .recv_timeout(Duration::from_secs(10))
        .unwrap_or_else(|_| panic!("no push arrived\n{}", server.diagnostics()));
    let issued_by = now();
    assert!(
        head.starts_with("POST /api/push/send HTTP/1.1\r\n"),
        "{head}"
    );
    assert_eq!(header(&head, "api-version"), Some("1"));
    let token = header(&head, "authorization")
        .and_then(|value| value.strip_prefix("Condr "))
        .expect("a Condr token");
    assert!(
        (issued_from..=issued_by)
            .any(|issued_at| token == condr_client::cloud::token(&server_key, &url, issued_at)),
        "signed with the Server's device key for this Condr Cloud"
    );
    assert_eq!(body["to"], serde_json::json!([phone.public().to_string()]));
    assert_eq!(body["titleLocKey"], "push_finished");
    assert_eq!(
        body["titleLocArgs"],
        serde_json::json!([condr_core::AgentKind::Claude.label()])
    );
    assert_eq!(body["pane"], pane);
    assert_eq!(body["serverName"], condr_host::device_name());
    assert!(
        requests.recv_timeout(Duration::from_secs(2)).is_err(),
        "Idle -> Working -> Done pushes exactly once"
    );
}

/// A program in a Windows Pane hears the terminal's OSC answers, the OSC 7501 one ahead of
/// DA1's, as Claude Code needs before it reports its state: the ConPTY beside condr.exe
/// passes them on, where Windows' own drops every OSC in its input and answers DA1 itself
/// (ADR 0056).
#[cfg(windows)]
#[test]
fn a_windows_pane_program_hears_osc_answers_before_da1() {
    let server = Server::start();
    let pane = server.pane();
    let replies = server.root.join("replies");
    let probe = format!(
        "$env:CONDR_TEST_REPLIES = '{}'; & '{}' --exact windows_query_probe --nocapture",
        replies.display(),
        std::env::current_exe().unwrap().display()
    );
    server.ok(&["pane", "run", &pane, &probe]);
    let deadline = Instant::now() + Duration::from_secs(30);
    let replies = loop {
        if let Ok(replies) = std::fs::read(&replies) {
            break replies;
        }
        assert!(
            Instant::now() < deadline,
            "no replies; {}",
            server.diagnostics()
        );
        thread::sleep(Duration::from_millis(20));
    };
    let at = |reply: &[u8]| {
        replies
            .windows(reply.len())
            .position(|bytes| bytes == reply)
    };
    let text = String::from_utf8_lossy(&replies);
    let da1 = at(b"\x1b[?").unwrap_or_else(|| panic!("no DA1 reply in {text:?}"));
    let status = at(b"\x1b]7501;?").unwrap_or_else(|| panic!("no OSC 7501 answer in {text:?}"));
    let background = at(b"\x1b]11;rgb:").unwrap_or_else(|| panic!("no OSC 11 answer in {text:?}"));
    assert!(status < da1 && background < da1, "{text:?}");
}

/// Run in a Pane by the test above: asks what Claude Code asks, the Program Status
/// Protocol and then DA1, with the background colour between, and writes what came back
/// up to the end of DA1's reply.
#[cfg(windows)]
#[test]
#[allow(unsafe_code)] // The console mode has no safe wrapper.
fn windows_query_probe() {
    use std::io::{Read as _, Write as _};
    use windows_sys::Win32::System::Console::{
        ENABLE_ECHO_INPUT, ENABLE_LINE_INPUT, ENABLE_PROCESSED_INPUT,
        ENABLE_VIRTUAL_TERMINAL_INPUT, ENABLE_VIRTUAL_TERMINAL_PROCESSING, GetConsoleMode,
        GetStdHandle, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, SetConsoleMode,
    };

    let Some(path) = std::env::var_os("CONDR_TEST_REPLIES") else {
        return;
    };
    // VT both ways, as a TUI sets it: the queries go out as sequences, and each answer
    // arrives as the bytes it was sent as.
    let (input, output) = unsafe {
        (
            GetStdHandle(STD_INPUT_HANDLE),
            GetStdHandle(STD_OUTPUT_HANDLE),
        )
    };
    let (mut shell_input, mut shell_output) = (0, 0);
    unsafe { GetConsoleMode(input, &mut shell_input) };
    unsafe { GetConsoleMode(output, &mut shell_output) };
    let raw = shell_input & !(ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT | ENABLE_PROCESSED_INPUT)
        | ENABLE_VIRTUAL_TERMINAL_INPUT;
    unsafe { SetConsoleMode(input, raw) };
    unsafe { SetConsoleMode(output, shell_output | ENABLE_VIRTUAL_TERMINAL_PROCESSING) };

    let mut stdout = std::io::stdout();
    stdout
        .write_all(b"\x1b]7501;?\x1b\\\x1b]11;?\x07\x1b[c")
        .unwrap();
    stdout.flush().unwrap();
    let mut replies = Vec::new();
    let mut byte = [0];
    // DA1's reply ends in `c`; nothing asked for comes after it.
    while !(replies.windows(3).any(|bytes| bytes == b"\x1b[?") && replies.ends_with(b"c")) {
        if std::io::stdin().read(&mut byte).unwrap() == 0 {
            break;
        }
        replies.push(byte[0]);
    }
    unsafe { SetConsoleMode(input, shell_input) };
    unsafe { SetConsoleMode(output, shell_output) };
    // Renamed into place, so the test never reads half of it.
    let partial = PathBuf::from(&path).with_extension("partial");
    std::fs::write(&partial, replies).unwrap();
    std::fs::rename(partial, path).unwrap();
}
