//! What is Codex's own: its frames, and the conversations it keeps and answers about.

use std::collections::BTreeMap;
use std::fs::File;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use toml_edit::{DocumentMut, Key};

use crate::fail;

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

/// The settings in `CODEX_HOME`, which a test may write as a person would.
fn config(home: &Path) -> (PathBuf, DocumentMut) {
    let path = home.join("config.toml");
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    (path, text.parse().expect("a config.toml"))
}

/// Keeps what `config/value/write` says.
pub fn configure(home: &Path, params: &Value) {
    let (Some(keys), Some(text)) = (params["keyPath"].as_str(), params["value"].as_str()) else {
        fail("it writes only a text to its settings");
    };
    let (path, mut config) = config(home);
    let keys = Key::parse(keys).expect("a path of keys");
    let place = keys
        .iter()
        .fold(config.as_item_mut(), |item, key| &mut item[key.get()]);
    *place = toml_edit::value(text);
    std::fs::write(path, config.to_string()).expect("the settings can be written");
}

/// The folders the settings know, each with whether it is trusted.
pub fn projects(home: &Path) -> Value {
    let (_, config) = config(home);
    let Some(projects) = config.get("projects").and_then(|item| item.as_table_like()) else {
        return Value::Null;
    };
    let project = |(folder, project): (&str, &toml_edit::Item)| {
        let trust = project.get("trust_level").and_then(|trust| trust.as_str());
        (folder.to_owned(), json!({ "trust_level": trust }))
    };
    Value::Object(projects.iter().map(project).collect())
}

/// What a thread runs with: in the answer that opens it, and in `thread/settings/updated`.
const OPENED: [(&str, &str); 7] = [
    ("model", "model"),
    ("reasoningEffort", "effort"),
    ("approvalPolicy", "approvalPolicy"),
    ("approvalsReviewer", "approvalsReviewer"),
    ("sandbox", "sandboxPolicy"),
    ("activePermissionProfile", "activePermissionProfile"),
    ("collaborationMode", "collaborationMode"),
];

/// The conversations below `CODEX_HOME`, a file and a lock for each.
///
/// shortcut: a file of its own form, not Codex's rollouts, since Condr only asks Codex.
pub struct Threads {
    directory: PathBuf,
    /// Those this process has, each with the lock that says so.
    held: BTreeMap<String, (Thread, File)>,
    /// What each runs with, as `thread/settings/updated` has it, and whether it has yet to
    /// say so.
    settings: BTreeMap<String, (Value, bool)>,
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct Thread {
    thread: Value,
    turns: Vec<Value>,
    items: Vec<Value>,
    settings: Value,
}

impl Threads {
    pub fn new(home: PathBuf) -> Self {
        Self {
            directory: home.join("fake-agent"),
            held: BTreeMap::new(),
            settings: BTreeMap::new(),
        }
    }

    /// Whether this process has it.
    pub fn has(&self, id: &str) -> bool {
        self.held.contains_key(id)
    }

    /// The lock of one this process has. Whoever has a copy of it has it too.
    #[cfg(unix)]
    pub fn held(&self, id: &str) -> File {
        self.held[id].1.try_clone().expect("a copy")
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
        if let Some((settings, _)) = self.settings.get(&id) {
            kept.settings = settings.clone();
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

    /// What a thread that was started or resumed is, from what is kept of it, and runs with.
    pub fn opened(&mut self, id: &str, opened: &mut Value, with_turns: bool) {
        if let Some((kept, _)) = self.held.get(id)
            && kept.settings.is_object()
        {
            for (field, setting) in OPENED {
                // As recorded, no word of a mode when it is the usual one.
                if kept.settings[setting]["mode"] != "default" {
                    opened[field] = kept.settings[setting].clone();
                }
            }
        }
        let mut settings = json!({});
        for (field, setting) in OPENED {
            settings[setting] = opened[field].clone();
        }
        if settings["collaborationMode"].is_null() {
            settings["collaborationMode"] = json!({ "mode": "default", "settings": {} });
        }
        self.settings.insert(id.to_owned(), (settings, false));

        let Some((kept, _)) = self.held.get(id) else {
            return;
        };
        let thread = &mut opened["thread"];
        for field in ["preview", "createdAt", "updatedAt", "path", "name"] {
            thread[field] = kept.thread[field].clone();
        }
        if with_turns {
            thread["turns"] = kept.turns("full").into();
        }
    }

    /// Takes the settings in a request, which hold from now on, as Codex does.
    pub fn change(&mut self, id: &str, params: &Value) {
        let Some((settings, untold)) = self.settings.get_mut(id) else {
            return;
        };
        let before = settings.clone();
        for name in ["approvalPolicy", "approvalsReviewer", "model", "effort"] {
            if !params[name].is_null() {
                settings[name] = params[name].clone();
            }
        }
        if let Some(profile) = params["permissions"].as_str() {
            settings["activePermissionProfile"] = json!({ "id": profile, "extends": null });
            settings["sandboxPolicy"] = match profile {
                ":read-only" => json!({ "type": "readOnly", "networkAccess": false }),
                ":workspace" => {
                    json!({ "type": "workspaceWrite", "writableRoots": [], "networkAccess": false, "excludeTmpdirEnvVar": false, "excludeSlashTmp": false })
                }
                ":danger-full-access" => json!({ "type": "dangerFullAccess" }),
                other => fail(&format!("no recording has the permissions {other}")),
            };
        } else if params["sandboxPolicy"] == json!({ "type": "readOnly" }) {
            settings["activePermissionProfile"] = Value::Null;
            settings["sandboxPolicy"] = json!({ "type": "readOnly", "networkAccess": false });
        }
        let mode = &params["collaborationMode"];
        if mode.is_object() {
            // It carries a model, which goes before the one beside it.
            settings["collaborationMode"] = mode.clone();
            settings["model"] = mode["settings"]["model"].clone();
            settings["effort"] = mode["settings"]["reasoning_effort"].clone();
        }
        settings["collaborationMode"]["settings"] = json!({
            "model": settings["model"],
            "reasoning_effort": settings["effort"],
            "developer_instructions": null,
        });
        *untold |= *settings != before;
    }

    /// Puts what the thread runs with into a `thread/settings/updated`; `false` when that is
    /// what it last said, which Codex does not repeat.
    pub fn tell(&mut self, params: &mut Value) -> bool {
        let id = params["threadId"].as_str().unwrap_or_default();
        let Some((settings, untold)) = self.settings.get_mut(id) else {
            return true;
        };
        for (name, value) in settings.as_object().expect("settings") {
            params["threadSettings"][name] = value.clone();
        }
        std::mem::take(untold)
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
