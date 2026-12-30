//! Plays `claude`, `codex app-server` or an Agent on ACP for the tests: it says what the
//! recordings in `tests/chat_recordings/` say, with the ids, paths and words it is really
//! sent, keeps a record as they do, and never runs a command or reaches a network (ADR 0115,
//! "Tests").
//!
//! As Codex it trusts the folders its `config.toml` says, which `config/value/write` changes.
//! What a thread runs with is kept too, and is what was last set, whatever the recording had.
//!
//! As Grok Build it asks about a folder that has an `.mcp.json`, once.
//!
//! It is Codex when `app-server` is among its arguments or its file is named `codex`, one on
//! ACP by its file's name, `opencode`, `grok`, `omp`, `agy`, `qwen`, `kimi`, `codebuddy`,
//! `mimo` or `mcode`, and Claude Code otherwise. It wants a `CODEX_HOME`,
//! `CONDR_FAKE_AGENT_HOME` or `CLAUDE_CONFIG_DIR` of the test's own.
//!
//! A message picks what happens by its last words:
//! - `scenario <name>`, a recording's name. Asked something, it takes any answer: one the
//!   recording does not have goes on in the recording that has it. A message without a
//!   scenario gets a short answer.
//! - `misbehave <how>`: `silent` (no answer), `crash` (in the middle of a Turn), `orphan` (a
//!   command in a session of its own, which outlives it), `unknown-frame`, `unknown-request`
//!   and `not-json`.
//!
//! Without what makes it speak a protocol it is the CLI in a terminal, in which a line is a
//! message.
//!
//! `CONDR_FAKE_AGENT` is how the whole process misbehaves, words with commas between:
//! `no-handshake` (answers nothing), `signed-out` (as recorded), `refuse` (says so and ends),
//! `old` (an old version), `stubborn` (goes on after SIGTERM, interrupts and the end of its
//! input, for a minute), `server` (starts one in a session of its own, which outlives it),
//! `hook` (runs Condr's own in a Chat too, as the CLIs do), and for Codex in a terminal `daemon`
//! (without `--no-daemon`, what it shares with other terminals has the conversation for some
//! seconds more).
//!
//! `CONDR_FAKE_AGENT_LOG` is a file it adds a line of JSON to for its start (`args`, `env`,
//! `cwd`), each frame it is sent (`got`), a command it starts (`started`, its PID), a SIGTERM
//! it is sent (`signal`), a hook that has run (`hook`) and its end (`exit`), each with its `pid`.
//! `CONDR_FAKE_AGENT_CONDR` is the `condr` its hooks run in a terminal, instead of the one on
//! `PATH`.

mod acp;
mod agent;
mod claude;
mod codex;
mod replay;
mod terminal;

use std::io::{BufRead as _, Write as _};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use agent::Agent;

#[derive(Clone, Copy, PartialEq)]
pub enum Cli {
    Claude,
    Codex,
    OpenCode,
    Grok,
    Omp,
    Antigravity,
    Qwen,
    Kimi,
    CodeBuddy,
    MiMo,
    MiniMax,
}

impl Cli {
    pub fn name(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::OpenCode => "opencode",
            Self::Grok => "grok",
            Self::Omp => "omp",
            Self::Antigravity => "agy",
            Self::Qwen => "qwen",
            Self::Kimi => "kimi",
            Self::CodeBuddy => "codebuddy",
            Self::MiMo => "mimo",
            Self::MiniMax => "mcode",
        }
    }

    /// As Condr names it.
    pub fn id(self) -> &'static str {
        match self {
            Self::Antigravity => "antigravity",
            Self::MiniMax => "minimax",
            _ => self.name(),
        }
    }

    pub fn is_on_acp(self) -> bool {
        !matches!(self, Self::Claude | Self::Codex)
    }

    /// Where it keeps its things.
    pub fn home(self) -> &'static str {
        match self {
            Self::Claude => "CLAUDE_CONFIG_DIR",
            Self::Codex => "CODEX_HOME",
            _ => "CONDR_FAKE_AGENT_HOME",
        }
    }

    /// The one that was recorded.
    pub fn version(self) -> &'static str {
        match self {
            Self::Claude => "2.1.358",
            Self::Codex => "0.177.4",
            Self::OpenCode => "2.6.7",
            Self::Grok => "1.0.116",
            Self::Omp => "19.8.14",
            Self::Antigravity => "1.6.4",
            Self::Qwen => "0.34.0",
            Self::Kimi => "2.11.1",
            Self::CodeBuddy => "2.192.0",
            Self::MiMo => "0.1.18",
            Self::MiniMax => "0.9.3",
        }
    }

    /// What a frame sent to the CLI is, in words all share: `message`, `steer`, `queue`,
    /// `interrupt`, and for an answer `allow`, `always`, `deny` and so on. Any other request
    /// is its own name.
    pub fn kind(self, frame: &Value, busy: bool) -> String {
        match self {
            Self::Claude => claude::kind(frame, busy),
            Self::Codex => codex::kind(frame),
            _ => acp::kind(frame),
        }
        .to_owned()
    }

    /// Whether a frame says that the conversation has a Turn under way, or has none. On ACP
    /// only the answer to the message does.
    pub fn busy(self, frame: &Value, conversation: Option<&str>) -> Option<bool> {
        match self {
            Self::Claude => {
                (frame["subtype"] == "session_state_changed").then(|| frame["state"] != "idle")
            }
            Self::Codex => (frame["method"] == "thread/status/changed"
                && frame["params"]["threadId"].as_str() == conversation)
                .then(|| frame["params"]["status"]["type"] == "active"),
            _ => None,
        }
    }
}

/// Adds a line to the test's log, if it wants one.
pub fn note(mut line: Value) {
    let Some(path) = std::env::var_os("CONDR_FAKE_AGENT_LOG") else {
        return;
    };
    line["pid"] = std::process::id().into();
    let file = std::fs::File::options()
        .append(true)
        .create(true)
        .open(path);
    file.and_then(|mut file| file.write_all(format!("{line}\n").as_bytes()))
        .expect("the log of the fake agent can be written");
}

/// Ends the process, as the CLI does or as a test asked.
pub fn leave(code: i32) -> ! {
    note(json!({ "exit": code }));
    std::process::exit(code)
}

/// A test asked for what no recording has. Nothing is made up for it.
pub fn fail(why: &str) -> ! {
    eprintln!("fake-agent: {why}");
    note(json!({ "failed": why }));
    leave(70)
}

/// A command as one that leaves its CLI's process tree and session, for two minutes at most.
fn orphan() {
    #[cfg(unix)]
    {
        nix::unistd::setsid().expect("a session of its own");
        // Its parent keeps SIGTERM waiting, and a child inherits that.
        let signals = nix::sys::signal::SigSet::all();
        signals.thread_unblock().expect("SIGTERM ends it");
    }
    std::thread::sleep(Duration::from_secs(120));
}

const ORPHAN: &str = "fake-agent-orphan";

#[allow(clippy::zombie_processes)] // It is to outlive this process.
pub fn start_orphan() {
    let mut command = Command::new(std::env::current_exe().expect("its own path"));
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt as _;
        command.creation_flags(0x0000_0208); // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP
    }
    let child = command
        .arg(ORPHAN)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("itself again");
    #[cfg(unix)]
    leads(&child);
    note(json!({ "started": child.id() }));
}

/// Waits until it has the session of its own that it makes itself.
#[cfg(unix)]
fn leads(child: &std::process::Child) {
    let pid = nix::unistd::Pid::from_raw(child.id() as i32);
    while nix::unistd::getsid(Some(pid)) != Ok(pid) {
        std::thread::sleep(Duration::from_millis(1));
    }
}

/// Codex's shared server as the process table shows it, with `has` a conversation until its
/// terminal has been gone for three seconds.
#[cfg(unix)]
#[allow(clippy::zombie_processes)] // It is to outlive this process.
pub fn start_daemon(has: std::fs::File) {
    use std::os::unix::process::CommandExt as _;
    let child = Command::new(std::env::current_exe().expect("its own path"))
        .arg0("codex")
        .args(["app-server", "--listen", "unix://"])
        .stdin(has)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("itself again");
    leads(&child);
    note(json!({ "daemon": child.id() }));
}

#[cfg(unix)]
fn daemon() {
    nix::unistd::setsid().expect("a session of its own");
    let terminal = nix::unistd::getppid();
    while nix::unistd::getppid() == terminal {
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_secs(3));
    leave(0);
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    #[cfg(unix)]
    if args.iter().any(|arg| arg == "--listen") {
        return daemon();
    }
    if args.get(1).is_some_and(|arg| arg == ORPHAN) {
        return orphan();
    }
    let name = Path::new(&args[0]).file_stem();
    let named = |cli: &Cli| name.is_some_and(|name| name == cli.name());
    let known = [
        Cli::Codex,
        Cli::OpenCode,
        Cli::Grok,
        Cli::Omp,
        Cli::Antigravity,
        Cli::Qwen,
        Cli::Kimi,
        Cli::CodeBuddy,
        Cli::MiMo,
        Cli::MiniMax,
    ];
    let named = known.into_iter().find(named);
    let cli = match named {
        Some(cli) => cli,
        None if args.iter().any(|arg| arg == "app-server") => Cli::Codex,
        None => Cli::Claude,
    };
    note(json!({
        "args": args,
        "env": std::env::vars().collect::<std::collections::BTreeMap<_, _>>(),
        "cwd": std::env::current_dir().expect("a working directory"),
    }));
    let misbehaves = std::env::var("CONDR_FAKE_AGENT").unwrap_or_default();
    let misbehaves: Vec<String> = misbehaves.split(',').map(str::to_owned).collect();
    let is = |how: &str| misbehaves.iter().any(|word| word == how);
    let version = if is("old") { "0.1.0" } else { cli.version() };
    if args
        .iter()
        .any(|arg| arg == "--version" || arg == "-v" || arg == "-V")
    {
        match cli {
            Cli::Claude => println!("{version} (Claude Code)"),
            Cli::Codex => println!("codex-cli {version}"),
            _ => println!("{version}"),
        }
        return;
    }
    let in_terminal = !args
        .iter()
        .any(|arg| ["stream-json", "app-server", "acp", "--acp", "stdio"].contains(&&**arg));
    #[cfg(windows)]
    if std::env::current_exe().is_ok_and(|own| own.with_extension("broken").exists()) {
        eprintln!("no luck");
        if in_terminal {
            // Long enough to be seen there.
            std::thread::sleep(Duration::from_secs(2));
        }
        leave(1);
    }
    if is("refuse") {
        eprintln!("Not logged in · Please run {} login", cli.name());
        leave(1);
    }
    let stubborn = is("stubborn");
    let is_server = is("server");
    let runs_hook = is("hook");
    let shares = is("daemon") && !args.iter().any(|arg| arg == "--no-daemon");

    // Before any other thread, so that only the one that waits for it gets the signal.
    #[cfg(unix)]
    let signals = {
        let mut signals = nix::sys::signal::SigSet::empty();
        signals.add(nix::sys::signal::Signal::SIGTERM);
        if in_terminal {
            signals.add(nix::sys::signal::Signal::SIGHUP);
        }
        signals.thread_block().expect("SIGTERM can wait");
        signals
    };
    let agent = Arc::new(Mutex::new(Agent::new(cli, version, misbehaves, &args)));
    #[cfg(unix)]
    std::thread::spawn({
        let agent = agent.clone();
        move || {
            while let Ok(signal) = signals.wait() {
                note(json!({ "signal": signal.as_str() }));
                if !stubborn {
                    agent.lock().expect("no panic").terminate();
                }
            }
        }
    });
    if is_server {
        start_orphan();
    }
    if in_terminal {
        terminal::run(cli, &agent, &args, shares);
    }
    if runs_hook {
        terminal::hook(cli, "session-start", "any", "startup");
        note(json!({ "hook": "session-start" }));
    }
    for line in std::io::stdin().lock().lines() {
        let line = line.expect("UTF-8");
        match serde_json::from_str(&line) {
            Ok(frame) => {
                note(json!({ "got": frame }));
                agent.lock().expect("no panic").receive(&frame);
            }
            Err(_) => fail(&format!("was sent what is not JSON: {line}")),
        }
    }
    if stubborn {
        std::thread::sleep(Duration::from_secs(60));
    }
    agent.lock().expect("no panic").end()
}
