//! What is Codex's own: its frames, and the conversations it keeps and answers about.

use std::collections::BTreeMap;
use std::fs::File;
use std::path::PathBuf;

use serde_json::{Value, json};

pub fn kind(frame: &Value) -> &str {
    let decision = &frame["result"]["decision"];
    match frame["method"].as_str() {
        Some("turn/start") => "message",
        Some("turn/steer") => "steer",
        Some("turn/interrupt") => "interrupt",
        Some(method) => method,
        None if decision.is_object() => "rule",
        None if frame["result"]["answers"].is_object() => "answers",
        None => match decision.as_str() {
            Some("accept") => "allow",
            Some("acceptForSession") => "always",
            Some("decline") => "deny",
            Some(other) => other,
            None => "error",
        },
    }
}

/// What goes with a frame, apart from its words, to pair it with another recording's.
pub fn shape(frame: &Value) -> String {
    format!("{} {}", frame["method"], frame["params"]["item"]["type"])
}

pub fn error(frame: &Value, message: &str) -> Value {
    json!({ "error": { "code": -32600, "message": message }, "id": frame["id"] })
}

/// The conversations below `CODEX_HOME`, a file and a lock for each.
///
/// shortcut: a file of its own form, not Codex's rollouts, since Condr only asks Codex.
pub struct Threads {
    directory: PathBuf,
    /// Those this process has, each with the lock that says so.
    held: BTreeMap<String, (Thread, File)>,
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Thread {
    thread: Value,
    turns: Vec<Value>,
    items: Vec<Value>,
}

impl Threads {
    pub fn new(home: PathBuf) -> Self {
        Self {
            directory: home.join("fake-agent"),
            held: BTreeMap::new(),
        }
    }

    /// Whether this process has it.
    pub fn has(&self, id: &str) -> bool {
        self.held.contains_key(id)
    }

    /// `None` while another process has it.
    fn lock(&self, id: &str) -> Option<File> {
        std::fs::create_dir_all(&self.directory).expect("a directory for the conversations");
        let lock = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.directory.join(format!("{id}.lock")))
            .expect("a lock");
        lock.try_lock().ok().map(|()| lock)
    }

    fn read(&self, id: &str) -> Option<Thread> {
        if let Some((thread, _)) = self.held.get(id) {
            return Some(thread.clone());
        }
        let text = std::fs::read(self.directory.join(format!("{id}.json"))).ok()?;
        let mut thread: Thread = serde_json::from_slice(&text).ok()?;
        thread.thread["status"] = json!({ "type": "notLoaded" });
        // A Turn whose process ended with it.
        for turn in &mut thread.turns {
            if turn["status"] == "inProgress" {
                turn["status"] = "interrupted".into();
                turn["completedAt"] = turn["startedAt"].clone();
            }
        }
        Some(thread)
    }

    /// Keeps what a frame says of a conversation. Codex, too, keeps only what is completed.
    pub fn keep(&mut self, frame: &Value) {
        let params = &frame["params"];
        if let Some(id) = params["thread"]["id"]
            .as_str()
            .or(params["threadId"].as_str())
            && !self.has(id)
            && let Some(lock) = self.lock(id)
        {
            let thread = Thread {
                thread: params["thread"].clone(),
                ..Thread::default()
            };
            self.held.insert(id.to_owned(), (thread, lock));
        }
        let Some((id, (kept, _))) = params["threadId"]
            .as_str()
            .and_then(|id| self.held.get_key_value(id))
        else {
            return;
        };
        let (id, mut kept) = (id.clone(), kept.clone());
        let turn = &params["turn"];
        match frame["method"].as_str() {
            Some("turn/started") => kept.turns.push(turn.clone()),
            Some("item/completed") => {
                let item = &params["item"];
                if item["type"] == "userMessage" && kept.thread["preview"] == "" {
                    kept.thread["preview"] = item["content"][0]["text"].clone();
                }
                kept.items.push(json!({ "turnId": params["turnId"], "item": item, "startedAtMs": item["startedAtMs"], "completedAtMs": item["completedAtMs"] }));
            }
            Some("turn/completed") => {
                if let Some(known) = kept
                    .turns
                    .iter_mut()
                    .find(|known| known["id"] == turn["id"])
                {
                    *known = turn.clone();
                }
                kept.thread["updatedAt"] = turn["completedAt"].clone();
            }
            _ => return,
        }
        let text = serde_json::to_vec(&kept).expect("JSON");
        self.held.get_mut(&id).expect("held").0 = kept;
        // Whole or not at all, for the process that reads it meanwhile.
        let path = self.directory.join(format!("{id}.json"));
        let new = path.with_extension("new");
        std::fs::write(&new, text)
            .and_then(|()| std::fs::rename(new, path))
            .expect("the conversation can be kept");
    }

    /// The conversation a process goes on with, or why it cannot.
    pub fn resume(&mut self, id: &str) -> Result<(), String> {
        let thread = self
            .read(id)
            .ok_or(format!("no rollout found for thread id {id}"))?;
        if !self.has(id) {
            let lock = self
                .lock(id)
                .ok_or(format!("thread {id} already has an active writer"))?;
            self.held.insert(id.to_owned(), (thread, lock));
        }
        Ok(())
    }

    pub fn directory_of(&self, id: &str) -> Option<String> {
        Some(self.held.get(id)?.0.thread["cwd"].as_str()?.to_owned())
    }

    pub fn last_turn(&self, id: &str) -> Option<String> {
        Some(
            self.held.get(id)?.0.turns.last()?["id"]
                .as_str()?
                .to_owned(),
        )
    }

    /// What a thread said to be resumed is, from what is kept of it.
    pub fn resumed(&self, id: &str, thread: &mut Value, with_turns: bool) {
        let Some((kept, _)) = self.held.get(id) else {
            return;
        };
        for field in ["preview", "createdAt", "updatedAt", "path", "name"] {
            thread[field] = kept.thread[field].clone();
        }
        if with_turns {
            thread["turns"] = kept.turns("full").into();
        }
    }

    /// Answers what is asked about the conversations, whichever process has them.
    pub fn answer(&self, frame: &Value) -> Option<Value> {
        let params = &frame["params"];
        let method = frame["method"].as_str()?;
        let mut newest_first = params["sortDirection"] == "desc";
        let mut data: Vec<Value> = if method == "thread/list" {
            newest_first = params["sortDirection"] != "asc";
            let files = std::fs::read_dir(&self.directory)
                .into_iter()
                .flatten()
                .flatten();
            let mut threads: Vec<Value> = files
                .filter_map(|file| {
                    Some(
                        file.path()
                            .file_name()?
                            .to_str()?
                            .strip_suffix(".json")?
                            .to_owned(),
                    )
                })
                .filter_map(|id| Some(self.read(&id)?.thread))
                // A subagent's is not one of the person's conversations.
                .filter(|thread| thread["parentThreadId"].is_null() && thread.is_object())
                .filter(|thread| params["cwd"].is_null() || params["cwd"] == thread["cwd"])
                .collect();
            threads.sort_by_key(|thread| (thread["updatedAt"].as_i64(), thread["id"].to_string()));
            threads
        } else if matches!(
            method,
            "thread/turns/list" | "thread/items/list" | "thread/read"
        ) {
            let id = params["threadId"].as_str().unwrap_or_default();
            let Some(mut thread) = self.read(id) else {
                return Some(error(
                    frame,
                    &format!("no rollout found for thread id {id}"),
                ));
            };
            match method {
                "thread/read" => {
                    if params["includeTurns"] == true {
                        thread.thread["turns"] = thread.turns("full").into();
                    }
                    return Some(
                        json!({ "id": frame["id"], "result": { "thread": thread.thread } }),
                    );
                }
                "thread/turns/list" => {
                    newest_first = params["sortDirection"] != "asc";
                    thread.turns(params["itemsView"].as_str().unwrap_or("summary"))
                }
                _ => {
                    thread.items.retain(|item| {
                        params["turnId"].is_null() || params["turnId"] == item["turnId"]
                    });
                    thread.items
                }
            }
        } else {
            return None;
        };
        if newest_first {
            data.reverse();
        }
        // The cursor is how many were given so far.
        let from = params["cursor"]
            .as_str()
            .and_then(|cursor| cursor.parse().ok())
            .unwrap_or(0)
            .min(data.len());
        let to = params["limit"]
            .as_u64()
            .map_or(data.len(), |limit| data.len().min(from + limit as usize));
        let next = (to < data.len()).then(|| to.to_string());
        let result = json!({ "data": data[from..to], "nextCursor": next, "backwardsCursor": null });
        Some(json!({ "id": frame["id"], "result": result }))
    }
}

impl Thread {
    /// The Turns with their items: all of them, or the message and the answer.
    fn turns(&self, view: &str) -> Vec<Value> {
        let turn = |turn: &Value| {
            let items = self
                .items
                .iter()
                .filter(|item| item["turnId"] == turn["id"])
                .map(|item| &item["item"]);
            let items: Vec<&Value> = match view {
                "full" => items.collect(),
                "notLoaded" => Vec::new(),
                _ => {
                    let first = items.clone().find(|item| item["type"] == "userMessage");
                    first
                        .into_iter()
                        .chain(items.rev().find(|item| item["type"] == "agentMessage"))
                        .collect()
                }
            };
            let mut turn = turn.clone();
            (turn["items"], turn["itemsView"]) = (json!(items), view.into());
            turn
        };
        self.turns.iter().map(turn).collect()
    }
}
