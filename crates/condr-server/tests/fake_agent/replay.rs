//! A recording, and how what is in it becomes what this process says.

use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::Cli;

/// When every recording begins, 2026-01-01T00:00:00Z, and how long one can be.
const BEGUN: Range<i64> = 1_767_225_600..1_767_225_600 + 3600;

pub struct Line {
    pub ms: i64,
    pub what: What,
}

pub enum What {
    ToCli { kind: String, frame: Value },
    ToCondr(Value),
    Start,
    Exit { code: i32, stderr: String },
}

pub struct Recording {
    pub name: String,
    pub lines: Vec<Line>,
}

pub fn directory(cli: Cli) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/chat_recordings")
        .join(cli.name())
}

pub fn read_lines(path: &Path) -> Option<Vec<Value>> {
    let text = std::fs::read_to_string(path).ok()?;
    Some(
        text.lines()
            .map(|line| serde_json::from_str(line).expect("a line of JSON"))
            .collect(),
    )
}

impl Recording {
    pub fn load(cli: Cli, name: &str) -> Option<Self> {
        let mut busy = false;
        let lines = read_lines(&directory(cli).join(format!("{name}.jsonl")))?
            .into_iter()
            .map(|mut line| {
                let frame = line["frame"].take();
                let what = match (line["process"].as_str(), line["to"].as_str()) {
                    (Some("start"), _) => What::Start,
                    (Some(_), _) => What::Exit {
                        code: line["code"].as_i64().unwrap_or(1) as i32,
                        stderr: line["stderr"].as_str().unwrap_or_default().to_owned(),
                    },
                    (_, Some("cli")) => What::ToCli {
                        kind: cli.kind(&frame, busy),
                        frame,
                    },
                    _ => {
                        busy = cli.busy(&frame, None).unwrap_or(busy);
                        What::ToCondr(frame)
                    }
                };
                Line {
                    ms: line["ms"].as_i64().unwrap_or_default(),
                    what,
                }
            })
            .collect();
        Some(Self {
            name: name.to_owned(),
            lines,
        })
    }

    /// The first frame of this kind the CLI was sent, from a line on.
    pub fn sent(&self, kind: &str, from: usize) -> Option<usize> {
        (from..self.lines.len()).find(
            |&at| matches!(&self.lines[at].what, What::ToCli { kind: sent, .. } if sent == kind),
        )
    }

    /// The next frame the CLI was sent, unless its process ended first.
    pub fn next(&self, from: usize) -> Option<usize> {
        (from..self.lines.len())
            .find(|&at| !matches!(self.lines[at].what, What::ToCondr(_)))
            .filter(|&at| matches!(self.lines[at].what, What::ToCli { .. }))
    }
}

impl Recording {
    /// The first frame that came because the process was told to end: after a while of
    /// nothing, and followed by its end and a new process.
    pub fn told_to_end(&self) -> Option<usize> {
        let end = self.lines.windows(2).position(|pair| {
            matches!(
                pair,
                [
                    Line {
                        what: What::Exit { .. },
                        ..
                    },
                    Line {
                        what: What::Start,
                        ..
                    }
                ]
            )
        })?;
        let late = |at: &usize| self.lines[*at].ms - self.lines[at - 1].ms > 500;
        let said = |at: &usize| matches!(self.lines[*at].what, What::ToCondr(_));
        (1..end).rev().take_while(said).find(late)
    }
}

/// Puts this conversation's ids, paths, words and times in the place of the recorded ones.
#[derive(Clone)]
pub struct Fill {
    /// An id's placeholder to what it is here: what Condr sent, or one made up when first said.
    ids: HashMap<String, String>,
    /// Words that differ here, anywhere in a text, and short ones only as a whole.
    parts: Vec<(String, String)>,
    whole: HashMap<String, String>,
    /// What a recorded time is behind by, in milliseconds.
    pub behind: i64,
}

impl Fill {
    pub fn new(parts: Vec<(String, String)>) -> Self {
        Self {
            ids: HashMap::new(),
            parts,
            whole: HashMap::new(),
            behind: 0,
        }
    }

    /// Puts other words in the place of whole recorded ones.
    pub fn change(&mut self, changes: &[(&str, &str)]) {
        let changes = changes.iter().map(|&(from, to)| (from.into(), to.into()));
        self.whole.extend(changes);
    }

    pub fn value(&mut self, value: &Value) -> Value {
        match value {
            Value::String(text) => match self.whole.get(text) {
                Some(here) => here.clone().into(),
                None => self.text(text).into(),
            },
            Value::Array(values) => values.iter().map(|value| self.value(value)).collect(),
            Value::Object(fields) => fields
                .iter()
                .map(|(name, value)| (self.text(name), self.value(value)))
                .collect(),
            Value::Number(number) => match number.as_i64() {
                Some(ms) if BEGUN.contains(&(ms / 1000)) => (ms + self.behind).into(),
                Some(second) if BEGUN.contains(&second) => (second + self.behind / 1000).into(),
                _ => value.clone(),
            },
            _ => value.clone(),
        }
    }

    pub fn text(&mut self, text: &str) -> String {
        if let Some(ms) = recorded_time(text) {
            return utc(ms + self.behind);
        }
        let mut text = text.to_owned();
        for (from, to) in &self.parts {
            if text.contains(from.as_str()) {
                text = text.replace(from.as_str(), to);
            }
        }
        let mut filled = String::new();
        let mut rest = text.as_str();
        while let Some(found) = placeholder(rest) {
            let id = &rest[found.clone()];
            filled += &rest[..found.start];
            filled += self
                .ids
                .entry(id.to_owned())
                .or_insert_with(|| made_up(id.len(), id.as_bytes().get(14) == Some(&b'4')));
            rest = &rest[found.end..];
        }
        filled + rest
    }

    /// Learns what differs here from a recorded frame and the one in its place.
    pub fn bind(&mut self, recorded: &Value, here: &Value) {
        match (recorded, here) {
            (Value::String(recorded), Value::String(here)) => self.bind_text(recorded, here),
            (Value::Array(recorded), Value::Array(here)) => {
                for (recorded, here) in recorded.iter().zip(here) {
                    self.bind(recorded, here);
                }
            }
            // Of another type, it is not in the other's place.
            (Value::Object(recorded), Value::Object(here))
                if recorded.get("type") == here.get("type") =>
            {
                for (name, recorded) in recorded {
                    if let Some(here) = here.get(name) {
                        self.bind(recorded, here);
                    }
                }
            }
            _ => {}
        }
    }

    pub fn bind_text(&mut self, recorded: &str, here: &str) {
        if recorded_time(recorded).is_some() {
            return;
        }
        if recorded == here {
            // Said as recorded this time, after a message that was not.
            self.parts.retain(|(known, _)| known != recorded);
            return;
        }
        if let Some(found) = placeholder(recorded) {
            let id = here
                .strip_prefix(&recorded[..found.start])
                .and_then(|here| here.strip_suffix(&recorded[found.end..]));
            // Codex takes no id, too, for the Turn under way.
            if let Some(id) = id.filter(|id| !id.is_empty()) {
                self.ids.insert(recorded[found].to_owned(), id.to_owned());
            }
        } else if recorded.len() < 5 {
            self.whole.insert(recorded.to_owned(), here.to_owned());
            self.part(format!("\"{recorded}\""), format!("\"{here}\""));
        } else {
            self.part(recorded.to_owned(), here.to_owned());
        }
    }

    /// The latest comes first: a directory a conversation names goes before this process's.
    fn part(&mut self, from: String, to: String) {
        self.parts.retain(|(known, _)| *known != from);
        self.parts.insert(0, (from, to));
    }
}

/// Where the first id's placeholder is: `c0de` and eight digits, or the UUID that ends in them.
fn placeholder(text: &str) -> Option<Range<usize>> {
    let (start, _) = text.match_indices("c0de").find(|(at, _)| {
        text.as_bytes()
            .get(at + 4..at + 12)
            .is_some_and(|digits| digits.iter().all(u8::is_ascii_digit))
    })?;
    let uuid = start.checked_sub(24).filter(|&uuid| {
        text.get(uuid..start)
            .is_some_and(|text| text.starts_with("00000000-0000-") && text.ends_with("000-8000-"))
    });
    Some(uuid.unwrap_or(start)..start + 12)
}

/// A UUID, or the end of one for an id that is not.
fn made_up(length: usize, random: bool) -> String {
    let mut id = uuid::Uuid::now_v7().to_string();
    if random {
        id.replace_range(14..15, "4");
    }
    id.split_off(id.len() - length)
}

/// The milliseconds since 1970 of a text that is one of the recordings' times.
fn recorded_time(text: &str) -> Option<i64> {
    let time = text.strip_prefix("2026-01-01T00:")?.strip_suffix('Z')?;
    let (minutes, seconds) = time.split_once(':')?;
    let seconds: f64 = seconds.parse().ok()?;
    let minutes: i64 = minutes.parse().ok()?;
    Some((BEGUN.start + minutes * 60) * 1000 + (seconds * 1000.0).round() as i64)
}

/// The recorded time so many milliseconds into a recording.
pub fn at(ms: i64) -> i64 {
    BEGUN.start * 1000 + ms
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("a clock past 1970")
        .as_millis() as i64
}

/// `2026-12-26T08:30:00.123Z`; the days are Howard Hinnant's `civil_from_days`.
pub fn utc(ms: i64) -> String {
    let (days, ms) = (
        ms.div_euclid(86_400_000) + 719_468,
        ms.rem_euclid(86_400_000),
    );
    let era = days.div_euclid(146_097);
    let day = days.rem_euclid(146_097);
    let year = (day - day / 1460 + day / 36_524 - day / 146_096) / 365;
    let day = day - (365 * year + year / 4 - year / 100);
    let month = (5 * day + 2) / 153;
    let day = day - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    let year = year + era * 400 + i64::from(month <= 2);
    format!(
        "{year}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        ms / 3_600_000,
        ms / 60_000 % 60,
        ms / 1000 % 60,
        ms % 1000
    )
}

#[test]
fn a_recorded_time_is_one_of_today() {
    assert_eq!(
        recorded_time("2026-01-01T00:01:02.345Z").map(|ms| utc(ms + 86_400_000 * 58)),
        Some("2026-02-28T00:01:02.345Z".to_owned())
    );
    assert_eq!(utc(1_709_164_800_000), "2024-02-29T00:00:00.000Z");
}
