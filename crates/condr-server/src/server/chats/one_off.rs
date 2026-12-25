//! A process of its own for what an Agent's CLI tells only while it runs, its conversations
//! above all, without a Chat being open (ADR 0115): it is asked, answers and ends.

use super::adapter::parse_line;
use condr_core::{AgentKind, ProcessTree, agent_discovery, real_path};
use serde_json::Value;
use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

/// How long one answer may take.
const ANSWER: Duration = Duration::from_secs(30);
/// How long the process has to end by itself once nobody asks.
const ENDING: Duration = Duration::from_secs(2);

/// What such a process runs with, which the tests replace.
#[derive(Default)]
pub(super) struct Runs {
    /// `None` is the one on PATH.
    pub(super) executable: Option<PathBuf>,
    pub(super) environment: Vec<(String, String)>,
}

pub(super) struct OneOff {
    name: &'static str,
    tree: ProcessTree,
    lines: mpsc::Receiver<Value>,
}

impl OneOff {
    pub(super) fn start(agent: AgentKind, runs: &Runs) -> Result<Self, String> {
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
        // The Server runs without a console; a console child would pop up a window.
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt as _;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            command.creation_flags(CREATE_NO_WINDOW);
        }
        let mut tree = ProcessTree::spawn(&mut command)
            .map_err(|error| format!("cannot start {name}: {error}"))?;
        let stdout = tree.child().stdout.take();
        let stdout = stdout.ok_or_else(|| format!("{name} has no output"))?;
        let (sender, lines) = mpsc::channel();
        std::thread::spawn(move || {
            for line in BufReader::new(stdout).lines().map_while(Result::ok) {
                let Ok(line) = parse_line(line.as_bytes()) else {
                    continue;
                };
                if sender.send(line).is_err() {
                    return;
                }
            }
        });
        Ok(Self { name, tree, lines })
    }

    pub(super) fn write(&mut self, line: &Value) -> Result<(), String> {
        let name = self.name;
        let stdin = self.tree.child().stdin.as_mut();
        let stdin = stdin.ok_or_else(|| format!("{name} takes no input"))?;
        writeln!(stdin, "{line}").map_err(|error| format!("cannot write to {name}: {error}"))
    }

    /// The line that answers the request `id`, of `method`. `other` takes each before it, and
    /// says whether that was part of the answer, which gives the rest its time again.
    pub(super) fn answer(
        &mut self,
        id: u64,
        method: &str,
        mut other: impl FnMut(Value) -> bool,
    ) -> Result<Value, String> {
        let name = self.name;
        let mut deadline = Instant::now() + ANSWER;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let line = self.lines.recv_timeout(left).map_err(|error| match error {
                mpsc::RecvTimeoutError::Timeout => format!("{name} did not answer {method}"),
                mpsc::RecvTimeoutError::Disconnected => format!("{name} ended"),
            })?;
            if line["id"] == id && line.get("method").is_none() {
                return Ok(line);
            }
            if other(line) {
                deadline = Instant::now() + ANSWER;
            }
        }
    }

    /// Ends it now, with all it started.
    pub(super) fn end(mut self) -> std::io::Result<()> {
        self.tree.end(ENDING).map(drop)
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
    fn drop(&mut self) {
        // It ends once its input does.
        drop(self.tree.child().stdin.take());
        let _ = self.tree.wait_for(ENDING);
    }
}
