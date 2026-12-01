//! `condr team` against a real Server (ADR 0082): a Team kept as JSON, a run started from
//! a Pane, a Member brought in by the Leader, messages typed into Agents at their prompt,
//! and the run stopped. The Agents are one script, named `claude` and `codex`, that report
//! their state through `condr agent-hook` and write their arguments and every prompt line
//! to files named after their Pane.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::process::{Child, Command, Output, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use condr_server::Endpoint;
use serde_json::{Value, json};

mod common;
use common::unique_suffix;

const AGENT: &str = r#"#!/bin/sh
printf '%s\n' "$@" > "$CONDR_TEST_DIR/args.$CONDR_PANE_ID"
agent="$(basename "$0")"
report() { printf '{"session_id":"%s","source":"startup"}' "$agent-$CONDR_PANE_ID" | condr agent-hook "$agent" "$1"; }
report session-start
while IFS= read -r line; do
  printf '%s\n' "$line" >> "$CONDR_TEST_DIR/prompts.$CONDR_PANE_ID"
  report prompt-submit
  sleep 0.3
  report stop
done
"#;

struct Server {
    child: Child,
    root: PathBuf,
    endpoint: Endpoint,
}

impl Server {
    fn start() -> Self {
        let root = std::env::temp_dir().join(format!("condr-team-cli-{}", unique_suffix()));
        let bin = root.join("bin");
        let config = root.join("config");
        let data = root.join("data");
        for directory in [&bin, &config, &data] {
            std::fs::create_dir_all(directory).unwrap();
        }
        std::fs::write(
            config.join("config.toml"),
            "[server.terminal]\nshell = '/bin/sh'\n",
        )
        .unwrap();
        for kind in ["claude", "codex"] {
            let executable = bin.join(kind);
            std::fs::write(&executable, AGENT).unwrap();
            std::fs::set_permissions(&executable, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let path =
            std::env::join_paths([bin, PathBuf::from("/usr/bin"), PathBuf::from("/bin")]).unwrap();
        let endpoint = Endpoint::local(root.join("server.sock"));
        let child = Command::new(env!("CARGO_BIN_EXE_condr"))
            .args(["server", "run", "--endpoint"])
            .arg(endpoint.as_local_path().unwrap())
            .arg("--snapshot")
            .arg(root.join("session.bin"))
            .env("CONDR_CONFIG_DIR", &config)
            .env("CONDR_DATA_DIR", &data)
            .env("CONDR_LOG_DIR", &config)
            .env("PATH", path)
            .env("CONDR_TEST_DIR", &root)
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let server = Self {
            child,
            root,
            endpoint,
        };
        let deadline = Instant::now() + Duration::from_secs(5);
        while server.endpoint.connect().is_err() {
            assert!(Instant::now() < deadline, "Server failed to bind");
            thread::sleep(Duration::from_millis(20));
        }
        server
    }

    /// `condr` with `args`, run in Pane `pane` when given.
    fn run(&self, pane: Option<u64>, args: &[&str]) -> Output {
        let mut command = Command::new(env!("CARGO_BIN_EXE_condr"));
        command
            .args(args)
            .env("CONDR_SOCKET_PATH", self.endpoint.as_local_path().unwrap())
            .env_remove("CONDR_PANE_ID");
        if let Some(pane) = pane {
            command.env("CONDR_PANE_ID", pane.to_string());
        }
        command.output().unwrap()
    }

    fn ok(&self, pane: Option<u64>, args: &[&str]) -> Value {
        let output = self.run(pane, args);
        assert!(
            output.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    }

    fn err(&self, pane: Option<u64>, args: &[&str]) -> String {
        let output = self.run(pane, args);
        assert_eq!(output.status.code(), Some(1), "{args:?}: {output:?}");
        serde_json::from_slice::<Value>(&output.stderr).unwrap()["error"]["code"]
            .as_str()
            .unwrap()
            .into()
    }

    /// A new Workspace's first Pane.
    fn pane(&self) -> u64 {
        self.ok(
            None,
            &["workspace", "create", "--cwd", self.root.to_str().unwrap()],
        )["root_pane"]["pane_id"]
            .as_u64()
            .unwrap()
    }

    /// What `file` holds once `ready` says it is complete.
    fn file(&self, name: &str, ready: impl Fn(&str) -> bool) -> String {
        let path = self.root.join(name);
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            if let Ok(text) = std::fs::read_to_string(&path)
                && ready(&text)
            {
                return text;
            }
            assert!(Instant::now() < deadline, "{name} never became ready");
            thread::sleep(Duration::from_millis(50));
        }
    }

    /// Waits for `run`'s Member `name` to report `status`.
    fn member_reaches(&self, run: &str, name: &str, status: &str) {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let run = self.ok(None, &["team", "status", "--run", run]);
            let member = run["members"]
                .as_array()
                .unwrap()
                .iter()
                .find(|member| member["name"] == name)
                .cloned();
            if member
                .as_ref()
                .is_some_and(|member| member["agent_status"] == status)
            {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "{name} never reached {status}: {run}"
            );
            thread::sleep(Duration::from_millis(100));
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = condr_server::stop_server(&self.endpoint);
        let deadline = Instant::now() + Duration::from_secs(10);
        while self.child.try_wait().ok().flatten().is_none() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(20));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn pair() -> Value {
    json!({
        "name": "pair",
        "description": "a lead and its hands",
        "max_members": 2,
        "roles": [
            {
                "name": "lead",
                "agent": "claude",
                "description": "splits the work",
                "prompt": "Lead the work.",
                "leader": true
            },
            {
                "name": "dev",
                "agent": "codex",
                "description": "writes one part",
                "prompt": "Write your part only."
            }
        ]
    })
}

/// The Brief an Agent was started on, read from its one-sentence prompt.
fn brief(args: &str) -> String {
    let path = args
        .lines()
        .find_map(|line| line.strip_prefix("Read "))
        .and_then(|rest| rest.split(" first:").next())
        .unwrap_or_else(|| panic!("no Brief in {args:?}"));
    std::fs::read_to_string(path).unwrap()
}

/// ADR 0082 end to end: a Team kept from JSON; a run started in a Pane, whose Leader reads
/// its Brief; a Member the Leader brings in; a message typed into the Leader once it is at
/// its prompt; one for a requester without an Agent waiting; only the Leader or an
/// outsider bringing in; the cap; and a stop that closes Members but not the Leader.
#[test]
fn a_team_runs_from_a_pane_to_its_stop() {
    let server = Server::start();
    let file = server.root.join("pair.json");
    std::fs::write(&file, pair().to_string()).unwrap();
    let kept = server.ok(None, &["team", "set", "--file", file.to_str().unwrap()]);
    assert!(kept["team"].is_string());
    let got = server.ok(None, &["team", "get", "pair"]);
    assert_eq!(got["roles"][1]["prompt"], "Write your part only.");
    assert_eq!(got["roles"][0]["agent"], "claude");
    assert_eq!(
        server.ok(None, &["team", "list"])["teams"][0]["roles"][0]["prompt"],
        "",
        "a list leaves prompts out"
    );
    assert_eq!(
        server.err(None, &["team", "start", "pair"]),
        "workspace_not_found",
        "outside a Pane, a Workspace is named"
    );

    let requester = server.pane();
    let started = server.ok(
        Some(requester),
        &["team", "start", "pair", "build the thing"],
    );
    let run = started["run"].as_str().unwrap().to_owned();
    let leader = started["member"]["pane"].as_u64().unwrap();
    assert_eq!(started["member"]["name"], "lead-1");
    assert_eq!(
        server.err(Some(requester), &["team", "start", "pair"]),
        "team_run_going"
    );
    let leader_brief = brief(&server.file(&format!("args.{leader}"), |text| text.ends_with('\n')));
    assert!(
        leader_brief.contains("You are lead-1, the Leader"),
        "{leader_brief}"
    );
    assert!(leader_brief.contains("build the thing"), "{leader_brief}");
    assert!(
        leader_brief.contains("`dev` · Codex — writes one part"),
        "{leader_brief}"
    );
    assert!(leader_brief.contains("Lead the work."), "{leader_brief}");
    let panes = server.ok(None, &["pane", "list"]);
    assert!(
        panes["panes"]
            .as_array()
            .unwrap()
            .iter()
            .any(|pane| pane["kind"] == "team-log"),
        "the Team log opens with the run: {panes}"
    );

    let added = server.ok(
        Some(leader),
        &["team", "member", "add", "dev", "write part A"],
    );
    let dev = added["member"]["pane"].as_u64().unwrap();
    assert_eq!(added["member"]["name"], "dev-1");
    let dev_brief = brief(&server.file(&format!("args.{dev}"), |text| text.ends_with('\n')));
    assert!(dev_brief.contains("You are dev-1"), "{dev_brief}");
    assert!(dev_brief.contains("write part A"), "{dev_brief}");
    assert_eq!(
        server.err(Some(dev), &["team", "member", "add", "dev"]),
        "not_allowed",
        "a Member does not bring in"
    );
    assert_eq!(
        server.err(Some(leader), &["team", "member", "add", "dev"]),
        "team_full",
        "two at most"
    );

    server.member_reaches(&run, "lead-1", "idle");
    server.member_reaches(&run, "dev-1", "idle");
    let sent = server.ok(Some(dev), &["team", "send", "leader", "part A is done"]);
    assert_eq!(sent["recipients"], json!(["lead-1"]));
    let prompts = server.file(&format!("prompts.{leader}"), |text| text.ends_with('\n'));
    assert_eq!(
        prompts,
        format!("[team · from dev-1 (Pane {dev})] part A is done\n")
    );
    server.ok(Some(leader), &["team", "send", "requester", "all done"]);

    assert_eq!(server.err(Some(dev), &["team", "stop"]), "not_allowed");
    let stopped = server.ok(Some(requester), &["team", "stop", "--close-members"]);
    assert_eq!(stopped["ended"], true);
    let panes = server.ok(None, &["pane", "list"])["panes"].clone();
    let open = |pane: u64| {
        panes
            .as_array()
            .unwrap()
            .iter()
            .any(|listed| listed["pane_id"] == pane)
    };
    assert!(open(leader) && !open(dev), "{panes}");

    let log = server.ok(None, &["team", "log", "--run", &run])["entries"].clone();
    let events = log
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| entry["event"].as_str().unwrap())
        .collect::<Vec<_>>();
    assert_eq!(
        events,
        [
            "started", "joined", "message", "joined", "message", "message", "message", "ended"
        ]
    );
    let to_requester = log
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["to"] == "requester")
        .unwrap();
    assert_eq!(
        to_requester["deliveries"][0]["state"], "undelivered",
        "a shell never took it, and the stop dropped it"
    );
}
