//! A process of its own for what an Agent's CLI tells only while it runs, its conversations
//! above all, without a Chat being open (ADR 0115): it is asked, answers and ends.

use super::entries::said;
use super::process::{GRACE, read_lines};
use condr_core::{AgentKind, ProcessTree, agent_discovery, real_path};
use serde_json::Value;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// How long one answer may take.
const ANSWER: Duration = Duration::from_secs(30);

/// What such a process runs with, which the tests replace.
#[derive(Default)]
pub(super) struct Runs {
    /// `None` is the one on PATH.
    pub(super) executable: Option<PathBuf>,
    pub(super) environment: Vec<(String, String)>,
}

pub(super) struct OneOff {
    name: &'static str,
    /// What each request of its protocol has beside the request's own.
    frame: Value,
    last_id: u64,
    tree: ProcessTree,
    /// Its lines, those that came together as one step.
    steps: mpsc::Receiver<Vec<Value>>,
    /// The rest of the step at hand.
    lines: std::vec::IntoIter<Value>,
}

impl OneOff {
    pub(super) fn start(agent: AgentKind, runs: &Runs, frame: Value) -> Result<Self, String> {
        let name = agent.spec().executable;
        let executable = match &runs.executable {
            Some(executable) => executable.clone(),
            None => {
                agent_discovery::discover()
                    .into_iter()
                    .find(|found| found.kind == agent)
                    .ok_or_else(|| format!("{name} is not installed"))?
                    .executable
            }
        };
        let mut command = Command::new(executable);
        command
            .args(agent.chat().map_or(&[][..], |chat| chat.args))
            .envs(runs.environment.iter().map(|(name, value)| (name, value)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut tree = ProcessTree::spawn_apart(&mut command)
            .map_err(|error| format!("cannot start {name}: {error}"))?;
        let stdout = tree.child().stdout.take();
        let stdout = stdout.ok_or_else(|| format!("{name} has no output"))?;
        // One that writes faster than it is read waits.
        let (sender, steps) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            read_lines(stdout, &mut |step| {
                // What comes once nobody asks is let go, until its end.
                let _ = sender.send(step);
            });
        });
        Ok(Self {
            name,
            frame,
            last_id: 0,
            tree,
            steps,
            lines: Vec::new().into_iter(),
        })
    }

    pub(super) fn write(&mut self, line: &Value) -> Result<(), String> {
        let name = self.name;
        let stdin = self.tree.child().stdin.as_mut();
        let stdin = stdin.ok_or_else(|| format!("{name} takes no input"))?;
        writeln!(stdin, "{line}").map_err(|error| format!("cannot write to {name}: {error}"))
    }

    /// Asks, and gives the result, or what the error says. What it writes before that is no
    /// answer to anything.
    pub(super) fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.last_id += 1;
        let mut request = self.frame.clone();
        request["id"] = self.last_id.into();
        request["method"] = method.into();
        request["params"] = params;
        self.write(&request)?;
        let name = self.name;
        let deadline = Instant::now() + ANSWER;
        loop {
            let Some(mut line) = self.lines.next() else {
                let left = deadline.saturating_duration_since(Instant::now());
                let step = self.steps.recv_timeout(left).map_err(|error| match error {
                    mpsc::RecvTimeoutError::Timeout => format!("{name} did not answer {method}"),
                    mpsc::RecvTimeoutError::Disconnected => format!("{name} ended"),
                })?;
                self.lines = step.into_iter();
                continue;
            };
            if line["id"] == self.last_id && line.get("method").is_none() {
                return match line.get("error") {
                    Some(error) => Err(said(error)),
                    None => Ok(line["result"].take()),
                };
            }
        }
    }
}

/// Whether a conversation's folder is `folder` or below it, by its name or its real one. All
/// are when it is `None`.
pub(super) fn below(folder: Option<&Path>) -> impl Fn(&Path) -> bool {
    let within: Option<Vec<PathBuf>> = folder.map(|folder| {
        let real = real_path(folder).unwrap_or_else(|_| folder.to_path_buf());
        vec![folder.to_path_buf(), real]
    });
    move |folder| {
        let inside = |within: &Vec<PathBuf>| within.iter().any(|within| folder.starts_with(within));
        within.as_ref().is_none_or(inside)
    }
}

impl Drop for OneOff {
    /// Ends it with all it started, its hooks and MCP servers for one.
    fn drop(&mut self) {
        if let Err(error) = self.tree.end(GRACE) {
            tracing::warn!("{} did not end: {error}", self.name);
        }
    }
}
