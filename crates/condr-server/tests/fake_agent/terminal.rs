//! The CLI in a terminal, as far as Condr sees it: each line is a message, it keeps its record
//! as in a Chat, and it says how it is through its hooks, all but Claude Code also by OSC 7501.

use std::io::{BufRead as _, Write as _};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Value, json};

use crate::agent::Agent;
use crate::{Cli, leave};

/// No frame is said there.
pub static IN_TERMINAL: AtomicBool = AtomicBool::new(false);

/// Runs the hook Condr installed for `event`, where this process runs.
pub fn hook(cli: Cli, event: &str, session: &str, source: &str) {
    let condr = std::env::var_os("CONDR_FAKE_AGENT_CONDR").unwrap_or("condr".into());
    let mut hook = Command::new(condr)
        .args(["agent-hook", cli.id(), event])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .expect("condr is on a Pane's PATH");
    let said = json!({ "session_id": session, "source": source, "fullyIdle": true }).to_string();
    let mut input = hook.stdin.take().expect("piped");
    input.write_all(said.as_bytes()).expect("it reads");
    drop(input);
    hook.wait().expect("it ends");
}

fn state(cli: Cli, state: &str) {
    if cli != Cli::Claude {
        print!("\x1b]7501;state={state}:app={}\x1b\\", cli.id());
        std::io::stdout().flush().expect("a terminal");
    }
}

fn request(id: u64, method: &str, params: Value) -> Value {
    json!({ "id": id, "method": method, "params": params })
}

pub fn run(cli: Cli, agent: &Mutex<Agent>, args: &[String], daemon: bool) -> ! {
    IN_TERMINAL.store(true, Ordering::Relaxed);
    let agent = || agent.lock().expect("no panic");
    let resumes = |arg: &String| arg.ends_with("resume") || arg == "--conversation";
    let resumed = args.iter().position(resumes);
    let resumed = resumed.map(|at| args[at + 1].clone());
    if cli == Cli::Codex {
        let open = match &resumed {
            Some(thread) => request(
                1,
                "thread/resume",
                json!({ "threadId": thread, "excludeTurns": true }),
            ),
            None => request(
                1,
                "thread/start",
                json!({ "cwd": std::env::current_dir().expect("a directory") }),
            ),
        };
        agent().receive(&request(0, "initialize", json!({ "capabilities": {} })));
        // A daemon that still has it is the one a terminal without `--no-daemon` reaches.
        let mut opened = false;
        for _ in 0..if daemon { 400 } else { 1 } {
            agent().receive(&open);
            opened = agent().is_open();
            if opened {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        #[cfg(unix)]
        if opened && daemon {
            agent().share();
        }
        if !opened {
            eprintln!(
                "Error: thread {} already has an active writer",
                resumed.unwrap_or_default()
            );
            leave(1);
        }
    } else if cli.is_on_acp() && (resumed.is_none() || agent().is_open()) {
        // Whoever is at a terminal has answered for the folder.
        agent().trust();
        agent().receive(&request(0, "initialize", json!({})));
        let mut open = json!({ "cwd": std::env::current_dir().expect("a directory") });
        let method = match &resumed {
            Some(session) => {
                open["sessionId"] = session.clone().into();
                "session/resume"
            }
            None => "session/new",
        };
        agent().receive(&request(1, method, open));
    } else if !agent().is_open() {
        eprintln!(
            "No conversation found with session ID: {}",
            resumed.unwrap_or_default()
        );
        leave(1);
    }
    println!("{} {} at your service", cli.name(), cli.version());
    state(cli, "idle");
    if cli == Cli::Claude {
        let source = if resumed.is_some() {
            "resume"
        } else {
            "startup"
        };
        let session = agent().conversation().to_owned();
        hook(cli, "session-start", &session, source);
    }
    for (count, line) in std::io::stdin().lock().lines().enumerate() {
        let line = line.expect("UTF-8");
        if line.trim().is_empty() {
            continue;
        }
        let session = agent().conversation().to_owned();
        state(cli, "working");
        // None but Claude Code says anything of its conversation before the first prompt.
        hook(cli, "prompt-submit", &session, "startup");
        let words = json!([{ "type": "text", "text": line }]);
        let uuid = uuid::Uuid::now_v7().to_string();
        agent().receive(&match cli {
            Cli::Claude => json!({ "type": "user", "uuid": uuid, "message": { "role": "user", "content": words } }),
            Cli::Codex => request(count as u64 + 2, "turn/start", json!({ "threadId": session, "input": words })),
            _ => request(count as u64 + 2, "session/prompt", json!({ "sessionId": session, "prompt": words })),
        });
        // One that waits for an answer goes on waiting.
        if agent().is_busy() {
            continue;
        }
        hook(cli, "stop", &session, "startup");
        state(cli, "done");
    }
    agent().end()
}
