//! What is Claude Code's own: its frames, and the files it keeps of a conversation.

use std::collections::HashMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::Cli;
use crate::replay::{Fill, Recording, What, directory, now, read_lines};

pub fn kind(frame: &Value, busy: bool) -> &str {
    let answer = &frame["response"]["response"];
    match frame["type"].as_str().unwrap_or_default() {
        "user" if !busy => "message",
        "user" if frame["priority"] == "later" => "queue",
        "user" => "steer",
        "control_request" => frame["request"]["subtype"].as_str().unwrap_or_default(),
        "control_response" => match answer["behavior"].as_str() {
            Some("allow")
                if answer["updatedPermissions"]
                    .as_array()
                    .is_some_and(|rules| !rules.is_empty()) =>
            {
                "always"
            }
            Some(behavior) => behavior,
            None => "error",
        },
        other => other,
    }
}

/// What goes with a frame, apart from its words, to pair it with another recording's.
pub fn shape(frame: &Value) -> String {
    let event = &frame["event"];
    let block = [
        &event["content_block"],
        &event["delta"],
        &frame["message"]["content"][0],
    ];
    let parts = [
        &frame["type"],
        &frame["subtype"],
        &event["type"],
        &frame["request"]["subtype"],
    ];
    let parts = parts.into_iter().chain(block.map(|block| &block["type"]));
    parts
        .map(|part| part.as_str().unwrap_or("-"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// A directory as Claude Code names it among its projects.
pub fn slug(cwd: &str) -> String {
    cwd.replace(|letter: char| !letter.is_ascii_alphanumeric(), "-")
}

/// Where it keeps the conversations of a directory.
pub fn project(config: &Path, cwd: &str) -> PathBuf {
    config.join("projects").join(slug(cwd))
}

/// What says which process has a conversation, for as long as it runs.
pub struct Running(PathBuf);

impl Running {
    pub fn begin(config: &Path, session: &str, fill: &mut Fill) -> Self {
        let pid = std::process::id();
        let recorded = directory(Cli::Claude).join("resume.record/sessions/4242.json");
        let recorded = read_lines(&recorded).expect("a recorded process").remove(0);
        fill.behind = now() - recorded["startedAt"].as_i64().expect("a time");
        let mut here = fill.value(&recorded);
        here["pid"] = pid.into();
        here["sessionId"] = session.into();
        // shortcut: as on macOS; what Claude Code writes on Linux and Windows is not recorded.
        let mut ps = std::process::Command::new("ps");
        if let Ok(started) = ps.args(["-o", "lstart=", "-p", &pid.to_string()]).output()
            && started.status.success()
        {
            here["procStart"] = String::from_utf8_lossy(&started.stdout).trim().into();
        }
        let path = config.join(format!("sessions/{pid}.json"));
        std::fs::create_dir_all(path.parent().expect("a directory")).expect("its own directory");
        std::fs::write(&path, here.to_string()).expect("its own file");
        Self(path)
    }

    pub fn end(&self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// What the CLI kept of the recorded conversation. Each line is written once the frame it
/// goes with was said, so that a crash leaves what a crash would.
pub struct Record {
    files: Vec<Kept>,
    project: PathBuf,
    /// The first line follows the last one the conversation already has.
    joined: bool,
}

struct Kept {
    name: String,
    /// With the line of the recording it goes with, for those that go with one.
    lines: Vec<(Option<usize>, Value)>,
    next: usize,
    begun: bool,
}

impl Record {
    /// The record from a line of the recording on.
    pub fn load(recording: &Recording, from: usize, project: PathBuf) -> Self {
        let mut frames = HashMap::new();
        for (at, line) in recording.lines.iter().enumerate() {
            if let What::ToCli { frame, .. } | What::ToCondr(frame) = &line.what
                && let Some(uuid) = frame["uuid"].as_str()
            {
                frames.entry(uuid).or_insert(at);
            }
        }
        let root = directory(Cli::Claude).join(format!("{}.record", recording.name));
        let mut files = Vec::new();
        let mut directories = vec![root.clone()];
        while let Some(directory) = directories.pop() {
            for entry in std::fs::read_dir(directory).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    directories.push(path);
                    continue;
                }
                let name = path
                    .strip_prefix(&root)
                    .expect("below it")
                    .to_string_lossy()
                    .replace('\\', "/");
                if name.starts_with("sessions/") {
                    continue;
                }
                let lines: Vec<_> = read_lines(&path)
                    .expect("a file of the record")
                    .into_iter()
                    .map(|line| {
                        let uuid = line["uuid"].as_str().and_then(|uuid| frames.get(uuid));
                        let steered = line["attachment"]["source_uuid"]
                            .as_str()
                            .and_then(|uuid| frames.get(uuid));
                        (uuid.or(steered).copied(), line)
                    })
                    .collect();
                let goes_with_one = lines.iter().any(|(at, _)| at.is_some());
                let first = lines
                    .iter()
                    .position(|(at, _)| at.is_some_and(|at| at >= from));
                // Between two Turns, what the later one queued begins it, as `rest` has it.
                let next = match first {
                    Some(first) => {
                        let before = lines[..first].iter().rposition(|(at, _)| at.is_some());
                        let start = before.map_or(0, |before| before + 1);
                        let queued = lines[start..first].iter().position(|(_, line)| {
                            before.is_some() && line["type"] == "queue-operation"
                        });
                        start + queued.unwrap_or(0)
                    }
                    None if goes_with_one => lines.len(),
                    None => 0,
                };
                files.push(Kept {
                    name,
                    lines,
                    next,
                    begun: !goes_with_one,
                });
            }
        }
        Self {
            files,
            project,
            joined: false,
        }
    }

    /// Writes what goes with a line of the recording, and what came before that.
    pub fn reached(&mut self, at: usize, fill: &mut Fill) {
        for file in 0..self.files.len() {
            let kept = &self.files[file];
            if let Some(last) = kept.lines[kept.next..]
                .iter()
                .position(|(with, _)| *with == Some(at))
            {
                self.write(file, kept.next + last + 1, fill);
            }
        }
    }

    /// Writes what follows a Turn or a process that ends, up to the next message.
    pub fn rest(&mut self, fill: &mut Fill) {
        for file in 0..self.files.len() {
            let kept = &self.files[file];
            let next = |(with, line): &(Option<usize>, Value)| {
                with.is_some() || line["type"] == "queue-operation"
            };
            let end = kept.lines[kept.next..]
                .iter()
                .position(next)
                .map_or(kept.lines.len(), |end| kept.next + end);
            if kept.begun {
                self.write(file, end, fill);
            }
        }
    }

    fn write(&mut self, file: usize, end: usize, fill: &mut Fill) {
        let kept = &mut self.files[file];
        let path = self.project.join(fill.text(&kept.name));
        let mut text = String::new();
        for (_, line) in &kept.lines[kept.next..end] {
            let mut line = fill.value(line);
            if !self.joined && !kept.name.contains('/') && line.get("parentUuid").is_some() {
                self.joined = true;
                let before = read_lines(&path).unwrap_or_default();
                if let Some(last) = before.iter().rev().find(|line| line["uuid"].is_string()) {
                    let compacted = line["logicalParentUuid"].is_string();
                    line[if compacted {
                        "logicalParentUuid"
                    } else {
                        "parentUuid"
                    }] = last["uuid"].clone();
                }
            }
            text += &format!("{line}\n");
        }
        (kept.next, kept.begun) = (end, true);
        if text.is_empty() {
            return;
        }
        std::fs::create_dir_all(path.parent().expect("a directory"))
            .expect("the project's directory");
        std::fs::File::options()
            .append(true)
            .create(true)
            .open(path)
            .and_then(|mut file| file.write_all(text.as_bytes()))
            .expect("the record can be written");
    }
}

/// What it answers to a control request no recording has.
pub fn refusal(frame: &Value) -> Value {
    let id = &frame["request_id"];
    match frame["request"]["subtype"].as_str() {
        // With no Turn under way there is nothing to stop.
        Some("interrupt") => {
            json!({ "type": "control_response", "response": { "subtype": "success", "request_id": id, "response": { "still_queued": [] } } })
        }
        other => {
            json!({ "type": "control_response", "response": { "subtype": "error", "request_id": id, "error": format!("fake-agent has no answer to {other:?}") } })
        }
    }
}
