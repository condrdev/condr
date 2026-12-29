//! What is the Agents' own that speak ACP: their frames, and the conversations they keep,
//! list and tell again.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::replay::{now, utc};

/// How many conversations it lists at once, few so that Condr has to ask for more.
const PAGE: usize = 2;

pub fn kind(frame: &Value) -> &str {
    let result = &frame["result"];
    let outcome = &result["outcome"];
    if let Some(method) = frame["method"].as_str() {
        return match method {
            "session/prompt" => "message",
            "session/cancel" => "interrupt",
            method => method,
        };
    }
    if let Some(option) = outcome["optionId"].as_str() {
        return match option {
            option if option.starts_with("reject") || option == "deny" => "deny",
            option if option.contains("always") => "always",
            _ => "allow",
        };
    }
    let word = [outcome, &outcome["outcome"], &result["action"]]
        .into_iter()
        .find_map(Value::as_str);
    match word {
        Some("accept" | "accepted") => "answers",
        Some("approved") => "allow",
        Some(other) => other,
        None => "error",
    }
}

/// What goes with a frame, apart from its words, to pair it with another recording's.
pub fn shape(frame: &Value) -> String {
    let update = &frame["params"]["update"]["sessionUpdate"];
    format!("{} {update}", frame["method"])
}

/// Whether a frame tells what was said and done in a conversation.
pub fn tells(frame: &Value) -> bool {
    let update = frame["params"]["update"]["sessionUpdate"].as_str();
    update.is_some_and(|update| {
        update.ends_with("_chunk") || update.starts_with("tool_call") || update == "plan"
    })
}

pub fn error(frame: &Value, message: &str) -> Value {
    let error = json!({ "code": -32603, "message": message });
    json!({ "jsonrpc": "2.0", "id": frame["id"], "error": error })
}

/// The conversations it has, a file for each.
///
/// shortcut: a file of its own form, and told again in the pieces it was first told in, since
/// Condr only asks the CLI; the recordings have how each really tells one again.
pub struct Sessions {
    directory: PathBuf,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
struct Session {
    cwd: String,
    title: Option<String>,
    updated: i64,
    /// Each update's parameters.
    updates: Vec<Value>,
}

impl Sessions {
    pub fn new(directory: PathBuf) -> Self {
        Self { directory }
    }

    fn read(&self, id: &str) -> Option<Session> {
        let text = std::fs::read(self.directory.join(format!("{id}.json"))).ok()?;
        serde_json::from_slice(&text).ok()
    }

    pub fn has(&self, id: &str) -> bool {
        self.read(id).is_some()
    }

    /// Whole or not at all, for the process that reads it meanwhile.
    fn write(&self, id: &str, session: &Session) {
        std::fs::create_dir_all(&self.directory).expect("a directory for the conversations");
        let path = self.directory.join(format!("{id}.json"));
        let new = path.with_extension("new");
        let text = serde_json::to_vec(session).expect("JSON");
        std::fs::write(&new, text)
            .and_then(|()| std::fs::rename(new, path))
            .expect("the conversation can be kept");
    }

    fn add(&self, id: &str, mut session: Session, update: Value) {
        session.updated = now();
        session
            .updates
            .push(json!({ "sessionId": id, "update": update }));
        self.write(id, &session);
    }

    /// Keeps a message, from which on there is a conversation.
    pub fn asked(&self, id: &str, cwd: &str, prompt: &Value) {
        let message = uuid::Uuid::now_v7().to_string();
        for content in prompt.as_array().into_iter().flatten() {
            let session = self.read(id).unwrap_or(Session {
                cwd: cwd.to_owned(),
                ..Session::default()
            });
            let update = json!({
                "sessionUpdate": "user_message_chunk",
                "messageId": message,
                "content": content,
            });
            self.add(id, session, update);
        }
    }

    /// Keeps what a frame says in a conversation, unless it is of a subagent or of what is in
    /// use now.
    pub fn keep(&self, frame: &Value) {
        let (id, update) = (&frame["params"]["sessionId"], &frame["params"]["update"]);
        let child = !update["_meta"]["opencode/child-session"].is_null();
        let Some(id) = id.as_str().filter(|_| frame["method"] == "session/update") else {
            return;
        };
        let Some(mut session) = self.read(id).filter(|_| !child) else {
            return;
        };
        match update["sessionUpdate"].as_str().unwrap_or_default() {
            "session_info_update" => {
                if let Some(title) = update["title"].as_str() {
                    session.title = Some(title.to_owned());
                    self.write(id, &session);
                }
            }
            "available_commands_update"
            | "config_option_update"
            | "current_mode_update"
            | "usage_update"
            | "user_message_chunk" => {}
            _ => self.add(id, session, update.clone()),
        }
    }

    /// What `session/load` tells of a conversation.
    pub fn told(&self, id: &str) -> Vec<Value> {
        let updates = self.read(id).map(|session| session.updates);
        let frame =
            |params| json!({ "jsonrpc": "2.0", "method": "session/update", "params": params });
        updates.into_iter().flatten().map(frame).collect()
    }

    /// Answers `session/list`, the latest first. The cursor is how many were given so far.
    pub fn list(&self, frame: &Value) -> Value {
        let files = std::fs::read_dir(&self.directory).into_iter().flatten();
        let mut sessions: Vec<_> = files
            .flatten()
            .filter_map(|file| {
                let name = file.file_name().into_string().ok()?;
                let id = name.strip_suffix(".json")?.to_owned();
                Some((self.read(&id)?, id))
            })
            .collect();
        sessions.sort_by_key(|(session, _)| std::cmp::Reverse(session.updated));
        let cursor = frame["params"]["cursor"].as_str();
        let from: usize = cursor.map_or(0, |cursor| cursor.parse().expect("its own cursor"));
        let page = sessions.iter().skip(from).take(PAGE).map(|(session, id)| {
            json!({
                "sessionId": id,
                "cwd": session.cwd,
                "title": session.title,
                "updatedAt": utc(session.updated),
            })
        });
        let next = (from + PAGE < sessions.len()).then(|| (from + PAGE).to_string());
        let result = json!({ "sessions": page.collect::<Vec<_>>(), "nextCursor": next });
        json!({ "jsonrpc": "2.0", "id": frame["id"], "result": result })
    }

    /// Whether Grok asks about a folder: only one with settings of its own, once.
    pub fn trusts(&self, cwd: &str) -> bool {
        let trusted = std::fs::read_to_string(self.directory.join("trusted")).unwrap_or_default();
        !Path::new(cwd).join(".mcp.json").exists() || trusted.lines().any(|folder| folder == cwd)
    }

    pub fn trust(&self, cwd: &str) {
        std::fs::create_dir_all(&self.directory).expect("a directory for the conversations");
        let path = self.directory.join("trusted");
        let before = std::fs::read_to_string(&path).unwrap_or_default();
        std::fs::write(path, format!("{before}{cwd}\n")).expect("the folder can be trusted");
    }
}

/// Puts the settings that were made into what a frame says of them, which is as recorded.
pub fn set(frame: &mut Value, settings: &std::collections::BTreeMap<String, Value>) {
    for place in ["/result/configOptions", "/params/update/configOptions"] {
        let options = frame.pointer_mut(place).and_then(Value::as_array_mut);
        for option in options.into_iter().flatten() {
            if let Some(value) = option["id"].as_str().and_then(|id| settings.get(id)) {
                option["currentValue"] = value.clone();
            }
        }
    }
}
