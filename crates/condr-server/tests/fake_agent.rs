//! The CLI the other tests run in place of an Agent's (ADR 0115, "Tests"): what it says is what was recorded, about this conversation, and each way it can misbehave.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use serde_json::{Value, json};

mod common;
use common::unique_suffix;

/// Directories of a test's own, and the environment its fake CLIs run in.
struct Home {
    root: PathBuf,
    misbehaves: &'static str,
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

impl Home {
    fn new() -> Self {
        let root = std::env::temp_dir().join(format!("condr-fake-agent-{}", unique_suffix()));
        std::fs::create_dir_all(root.join("work")).unwrap();
        std::fs::create_dir_all(root.join("config")).unwrap();
        // The CLIs name the directory by its real path, as a process sees it.
        let root = root.canonicalize().unwrap();
        #[cfg(windows)]
        let root = PathBuf::from(root.to_string_lossy().trim_start_matches(r"\\?\"));
        Self {
            root,
            misbehaves: "",
        }
    }

    /// The one of this name, by which it tells whom to play.
    fn command(&self, cli: &str) -> Command {
        let file = format!("{cli}{}", std::env::consts::EXE_SUFFIX);
        let path = self.root.join(file);
        if !path.exists() {
            let fake = env!("CARGO_BIN_EXE_fake-agent");
            #[cfg(unix)]
            std::os::unix::fs::symlink(fake, &path).unwrap();
            #[cfg(windows)]
            std::fs::copy(fake, &path).unwrap();
        }
        let mut command = Command::new(path);
        command
            .current_dir(self.root.join("work"))
            .env("CLAUDE_CONFIG_DIR", self.root.join("config"))
            .env("CODEX_HOME", self.root.join("config"))
            .env("CONDR_FAKE_AGENT_HOME", self.root.join("config"))
            .env("CONDR_FAKE_AGENT", self.misbehaves)
            .env("CONDR_FAKE_AGENT_LOG", self.root.join("log"));
        command
    }

    fn start(&self, cli: &str, args: &[&str]) -> Fake {
        let mut child = self
            .command(cli)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let (sender, lines) = channel();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        std::thread::spawn(move || {
            for line in stdout.lines() {
                let _ = sender.send(line.unwrap());
            }
        });
        Fake {
            input: child.stdin.take(),
            child,
            lines,
            calls: 0,
            thread: String::new(),
        }
    }

    fn claude(&self, flag: &str, session: &str) -> Fake {
        let args = [
            "--input-format",
            "stream-json",
            "--output-format",
            "stream-json",
            flag,
            session,
        ];
        let mut fake = self.start("claude", &args);
        fake.send(json!({ "type": "control_request", "request_id": "first", "request": { "subtype": "initialize" } }));
        fake
    }

    fn codex(&self) -> Fake {
        let mut fake = self.start("codex", &["app-server"]);
        fake.call("initialize", json!({ "clientInfo": { "name": "condr" } }));
        fake.send(json!({ "method": "initialized" }));
        fake
    }

    fn codex_thread(&self) -> Fake {
        let mut fake = self.codex();
        let started = fake.call("thread/start", json!({ "cwd": self.root.join("work") }));
        fake.thread = started["result"]["thread"]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        fake
    }

    /// OpenCode with a new conversation.
    fn on_acp(&self) -> Fake {
        let mut fake = self.start("opencode", &["acp"]);
        fake.call("initialize", json!({ "protocolVersion": 1 }));
        let params = json!({ "cwd": self.root.join("work"), "mcpServers": [] });
        let opened = fake.call("session/new", params);
        let session = opened["result"]["sessionId"].as_str();
        fake.thread = session.unwrap().to_owned();
        fake
    }

    fn log(&self) -> Vec<Value> {
        lines_of(&self.root.join("log"))
    }

    /// Claude's file of a conversation.
    fn record(&self, session: &str) -> Vec<Value> {
        let projects = std::fs::read_dir(self.root.join("config/projects")).unwrap();
        let project = projects.flatten().next().unwrap().path();
        lines_of(&project.join(format!("{session}.jsonl")))
    }
}

fn lines_of(path: &Path) -> Vec<Value> {
    let text = std::fs::read_to_string(path).unwrap();
    text.lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

struct Fake {
    child: Child,
    input: Option<ChildStdin>,
    lines: Receiver<String>,
    calls: u64,
    thread: String,
}

impl Drop for Fake {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Fake {
    fn send(&mut self, frame: Value) {
        writeln!(self.input.as_mut().unwrap(), "{frame}").unwrap();
    }

    fn line(&self) -> String {
        self.lines
            .recv_timeout(Duration::from_secs(20))
            .expect("another line")
    }

    fn next(&self) -> Value {
        serde_json::from_str(&self.line()).unwrap()
    }

    /// Everything up to the first frame that is wanted, which comes last.
    fn until(&self, wanted: impl Fn(&Value) -> bool) -> Vec<Value> {
        let mut frames = vec![self.next()];
        while !wanted(frames.last().unwrap()) {
            frames.push(self.next());
        }
        frames
    }

    fn silent(&self) -> bool {
        self.lines.recv_timeout(Duration::from_millis(300)).is_err()
    }

    fn call(&mut self, method: &str, params: Value) -> Value {
        self.calls += 1;
        let id = format!("condr-{}", self.calls);
        self.send(json!({ "id": id, "method": method, "params": params }));
        self.until(|frame| frame["id"] == *id).pop().unwrap()
    }

    /// Claude's message, whose `uuid` is returned.
    fn say(&mut self, text: &str) -> String {
        let id = uuid::Uuid::now_v7().to_string();
        self.send(
            json!({ "type": "user", "message": { "role": "user", "content": text }, "uuid": id }),
        );
        id
    }

    /// Codex's message, up to the answer that the Turn has begun.
    fn turn(&mut self, text: &str) -> Value {
        let params = json!({ "threadId": self.thread, "input": [{ "type": "text", "text": text }], "clientUserMessageId": "mine" });
        self.call("turn/start", params)["result"]["turn"]["id"].clone()
    }

    /// A message over ACP, whose answer is its Turn's end.
    fn prompt(&mut self, text: &str) {
        let prompt = json!([{ "type": "text", "text": text }]);
        let params = json!({ "sessionId": self.thread, "prompt": prompt });
        self.send(json!({ "id": "prompt", "method": "session/prompt", "params": params }));
    }

    fn answer(&mut self, request: &Value, response: Value) {
        self.send(json!({ "type": "control_response", "response": { "subtype": "success", "request_id": request["request_id"], "response": response } }));
    }

    /// The code it ends with, and what it said to stderr.
    fn ended(&mut self) -> (Option<i32>, String) {
        for _ in 0..200 {
            if let Some(status) = self.child.try_wait().unwrap() {
                let mut stderr = String::new();
                self.child
                    .stderr
                    .take()
                    .unwrap()
                    .read_to_string(&mut stderr)
                    .unwrap();
                return (status.code(), stderr);
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("it did not end");
    }

    fn close(&mut self) -> Option<i32> {
        self.input = None;
        self.ended().0
    }

    #[cfg(unix)]
    fn terminate(&self) {
        let pid = nix::unistd::Pid::from_raw(self.child.id() as i32);
        nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGTERM).unwrap();
    }
}

fn idle(frame: &Value) -> bool {
    frame["state"] == "idle"
}

fn asks(frame: &Value) -> bool {
    frame["type"] == "control_request" || frame.get("method").is_some() && frame.get("id").is_some()
}

fn completed(frame: &Value) -> bool {
    frame["method"] == "turn/completed"
}

/// What a frame is, short of its ids and words.
fn shape(frame: &Value) -> String {
    let parts = [
        "/type",
        "/subtype",
        "/state",
        "/event/type",
        "/request/subtype",
        "/message/content/0/type",
        "/method",
        "/params/item/type",
        "/params/item/status",
        "/params/update/sessionUpdate",
        "/params/update/status",
    ];
    parts
        .map(|part| {
            frame
                .pointer(part)
                .and_then(Value::as_str)
                .unwrap_or("-")
                .to_owned()
        })
        .join(" ")
}

/// What a frame says of a Codex thread's settings and of the folders it trusts, which come from
/// what was set and not from the recording.
fn in_use(frame: &Value) -> Vec<&Value> {
    let parts = [
        "/result/config/projects",
        "/result/model",
        "/result/reasoningEffort",
        "/result/approvalPolicy",
        "/result/approvalsReviewer",
        "/result/sandbox",
        "/result/activePermissionProfile",
        "/result/collaborationMode/mode",
        "/params/threadSettings/model",
        "/params/threadSettings/effort",
        "/params/threadSettings/approvalPolicy",
        "/params/threadSettings/approvalsReviewer",
        "/params/threadSettings/sandboxPolicy",
        "/params/threadSettings/activePermissionProfile",
        "/params/threadSettings/collaborationMode/mode",
        "/params/threadSettings/collaborationMode/settings/model",
        "/params/threadSettings/collaborationMode/settings/reasoning_effort",
    ];
    parts
        .iter()
        .filter_map(|part| frame.pointer(part))
        .collect()
}

/// Every line of Claude's file follows one before it, from the first on.
fn assert_joined(record: &[Value]) {
    let mut known: Vec<&Value> = Vec::new();
    for line in record.iter().filter(|line| line["uuid"].is_string()) {
        let parent = ["parentUuid", "logicalParentUuid"].map(|field| &line[field]);
        let parent = parent.into_iter().find(|parent| parent.is_string());
        assert_eq!(parent.is_none(), known.is_empty(), "{line}");
        assert!(
            parent.is_none_or(|parent| known.contains(&parent)),
            "{line}"
        );
        known.push(&line["uuid"]);
    }
}

/// Sends what was sent in a recording, with ids of this conversation's own, and compares.
fn replay(cli: &str, path: &Path) {
    let name = path.file_stem().unwrap().to_str().unwrap();
    // These need two processes at once, none at all, or a message no Chat sends.
    if ["held", "gone", "busy"].contains(&name) {
        return;
    }
    eprintln!("{cli} {name}");
    let mut home = Home::new();
    if name == "signed-out" {
        home.misbehaves = "signed-out";
    }
    if (cli, name) == ("grok", "trust") {
        std::fs::write(home.root.join("work/.mcp.json"), "{}").unwrap();
    }
    let session = "11111111-2222-4333-8444-555555555555";
    let lines = lines_of(path);
    let (mut fake, mut thread, mut asked) = (None::<Fake>, Value::Null, Vec::new());
    let (mut expected, mut said) = (Vec::new(), Vec::new());
    let mut named = false;
    let work = json!(home.root.join("work")).to_string();
    // As a key of Codex's settings has it.
    let quoted = json!(work).to_string();
    // How many frames come of themselves, the last ones not if the process was told to end.
    let mut due = 0;
    for (at, line) in lines.iter().enumerate() {
        match (line["process"].as_str(), line["to"].as_str()) {
            (Some("start"), _) => {
                let args: Vec<&str> = line["args"].as_array().unwrap()[1..]
                    .iter()
                    .map(|arg| arg.as_str().unwrap())
                    .collect();
                let args: Vec<&str> = args
                    .into_iter()
                    .map(|arg| if arg.contains("c0de") { session } else { arg })
                    .collect();
                fake = Some(home.start(cli, &args));
            }
            (Some(_), _) => {
                let mut fake = fake.take().unwrap();
                said.extend((said.len()..due).map(|_| fake.next()));
                // As it was: told to end, if it was to go on, and with its input closed.
                let told = at + 1 < lines.len();
                #[cfg(unix)]
                if told {
                    fake.terminate();
                }
                if !told || cfg!(windows) {
                    fake.input = None;
                }
                let (code, stderr) = fake.ended();
                // Windows has no signal to tell it with.
                if !told || cfg!(unix) {
                    let recorded = line["code"].as_i64();
                    assert_eq!(code.map(i64::from), recorded, "{cli} {name}: {stderr}");
                }
                said.extend(
                    fake.lines
                        .iter()
                        .map(|line| serde_json::from_str::<Value>(&line).unwrap()),
                );
            }
            (_, Some("condr")) => {
                expected.push(shape(&line["frame"]));
                let ms = |at: usize| lines[at]["ms"].as_i64().unwrap();
                if due + 1 == expected.len() && ms(at) - ms(at - 1) < 500 {
                    due += 1;
                }
            }
            _ => {
                let fake = fake.as_mut().unwrap();
                // An answer waits for its question, as does a call for the one before it.
                let mut frame = line["frame"].clone();
                due = expected.len();
                while said.len() < expected.len() {
                    said.push(fake.next());
                    let last = said.last().unwrap();
                    if asks(last) {
                        asked.push(last.clone());
                    }
                    let opened = &last["result"];
                    for id in [&opened["thread"]["id"], &opened["sessionId"]] {
                        if id.is_string() {
                            thread = id.clone();
                        }
                    }
                }
                for id in ["threadId", "sessionId"] {
                    if frame["params"][id].is_string() {
                        frame["params"][id] = thread.clone();
                    }
                }
                if frame["response"]["request_id"].is_string() {
                    frame["response"]["request_id"] = asked.pop().unwrap()["request_id"].clone();
                }
                let mut frame = frame
                    .to_string()
                    .replace("c0de", "abcd")
                    .replace(r#"\"/condr-chat/work\""#, &quoted[1..quoted.len() - 1])
                    .replace("/condr-chat/work", work.trim_matches('"'));
                if !named && frame.contains("scenario ") {
                    // Several begin with a short Turn: the first message says which one is meant.
                    frame = frame.replace("scenario short", &format!("scenario {name}"));
                    named = true;
                }
                fake.send(serde_json::from_str(&frame).unwrap());
            }
        }
    }
    // Two frames of Codex's come now before an answer and now after it.
    let mut shapes: Vec<_> = said.iter().map(shape).collect();
    expected.sort();
    shapes.sort();
    assert_eq!(shapes, expected, "{cli} {name}");
    if cli == "codex" {
        let recorded = json!(lines).to_string();
        let recorded = recorded.replace("/condr-chat/work", work.trim_matches('"'));
        let recorded: Vec<Value> = serde_json::from_str(&recorded).unwrap();
        let recorded = recorded.iter().filter(|line| line["to"] == "condr");
        let recorded: Vec<_> = recorded.map(|line| in_use(&line["frame"])).collect();
        let mut said: Vec<_> = said.iter().map(in_use).collect();
        said.retain(|said| !said.is_empty());
        assert!(
            recorded.into_iter().filter(|r| !r.is_empty()).eq(said),
            "{name}"
        );
    }

    let text = format!("{said:?}");
    // As long as that, or an id made up at random has it now and then.
    for left in ["c0de0000", "/condr-chat", "2026-01-01T00:"] {
        assert!(!text.contains(left), "{cli} {name} says {left}");
    }
    if cli == "claude" {
        let conversations: std::collections::BTreeSet<_> = said
            .iter()
            .filter_map(|frame| frame["session_id"].as_str())
            .collect();
        let mut kept = Vec::new();
        for session in conversations {
            let record = home.record(session);
            assert_joined(&record);
            assert!(!format!("{record:?}").contains("c0de0000"), "{name}");
            kept.extend(record.into_iter().map(|line| line["uuid"].clone()));
        }
        for frame in said
            .iter()
            .filter(|frame| frame["type"] == "assistant" && frame["parent_tool_use_id"].is_null())
        {
            assert!(
                kept.contains(&frame["uuid"]),
                "{name} does not keep {frame}"
            );
        }
    }
}

#[test]
fn every_recording_is_said_again_and_kept() {
    let recordings = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/chat_recordings");
    for cli in ["claude", "codex", "opencode", "grok", "omp", "agy"] {
        let mut paths: Vec<_> = std::fs::read_dir(recordings.join(cli))
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        paths.retain(|path| path.is_file());
        paths.sort();
        assert!(paths.len() > 25);
        for path in paths {
            replay(cli, &path);
        }
    }
}

const SESSION: &str = "99999999-8888-4777-8666-555555555555";

#[test]
fn a_turn_goes_the_way_claude_is_answered() {
    let home = Home::new();
    let mut fake = home.claude("--session-id", SESSION);
    fake.say("Please make it, scenario permission-allow");
    let asked = fake.until(asks).pop().unwrap();
    assert_eq!(asked["session_id"].as_str().unwrap_or(SESSION), SESSION);
    fake.answer(
        &asked,
        json!({ "behavior": "deny", "message": "Not in this directory." }),
    );
    let frames = fake.until(idle);
    let result = frames
        .iter()
        .find(|frame| frame["message"]["content"][0]["type"] == "tool_result")
        .unwrap();
    let result = &result["message"]["content"][0];
    assert_eq!(result["is_error"], true);
    assert_eq!(result["content"], "Not in this directory.");
    assert_eq!(result["tool_use_id"], asked["request"]["tool_use_id"]);

    // A plan sent back in its recording, and approved here.
    fake.say("scenario plan");
    let asked = fake.until(asks).pop().unwrap();
    assert_eq!(asked["request"]["tool_name"], "ExitPlanMode");
    fake.answer(&asked, json!({ "behavior": "allow", "updatedInput": {}, "updatedPermissions": [{ "type": "setMode", "mode": "acceptEdits" }] }));
    assert!(!fake.until(idle).iter().any(asks));

    // Answered in other words, interrupted while it asks, steered while it works.
    fake.say("scenario question");
    let asked = fake.until(asks).pop().unwrap();
    let mut input = asked["request"]["input"].clone();
    input["answers"] = json!({ "Which colour?": "Red", "Which sizes?": "Any size will do" });
    fake.answer(
        &asked,
        json!({ "behavior": "allow", "updatedInput": input }),
    );
    let frames = fake.until(idle);
    let result = frames
        .iter()
        .find_map(|frame| frame["message"]["content"][0]["content"].as_str());
    assert!(
        result
            .unwrap()
            .contains(r#""Which colour?"="Red", "Which sizes?"="Any size will do""#)
    );
    fake.say("scenario edit");
    let asked = fake.until(asks).pop().unwrap();
    fake.send(json!({ "type": "control_request", "request_id": "stop", "request": { "subtype": "interrupt" } }));
    let frames = fake.until(idle);
    assert_eq!(frames[0]["type"], "control_cancel_request");
    assert_eq!(frames[0]["request_id"], asked["request_id"]);
    assert!(
        frames
            .iter()
            .any(|frame| frame["response"]["request_id"] == "stop")
    );
    fake.say("scenario interrupt-command");
    fake.until(|frame| frame["event"]["type"] == "message_stop");
    fake.say("One more thing");
    let frames = fake.until(idle);
    assert!(frames.iter().any(|frame| frame["type"] == "result"));

    // What is set meanwhile, or asked for after a Turn.
    fake.send(json!({ "type": "control_request", "request_id": "model", "request": { "subtype": "set_model", "model": "sonnet" } }));
    let set = fake
        .until(|frame| frame["type"] == "control_response")
        .pop()
        .unwrap();
    assert_eq!(set["response"]["request_id"], "model");
    assert_eq!(set["response"]["response"]["model"], "claude-sonnet-5-5");
    fake.send(json!({ "type": "control_request", "request_id": "what", "request": { "subtype": "unheard_of" } }));
    assert_eq!(fake.next()["response"]["subtype"], "error");

    let record = home.record(SESSION);
    assert_joined(&record);
    assert!(format!("{record:?}").contains("Not in this directory."));
}

#[test]
fn a_turn_goes_the_way_codex_is_answered() {
    let home = Home::new();
    let mut fake = home.codex_thread();
    let turn = fake.turn("scenario permission-allow");
    let asked = fake.until(asks).pop().unwrap();
    assert_eq!(asked["params"]["turnId"], turn);
    // An answer to another request is no answer.
    fake.send(json!({ "id": 7, "result": { "decision": "accept" } }));
    assert!(fake.silent());
    fake.send(json!({ "id": asked["id"], "result": { "decision": "decline" } }));
    let frames = fake.until(completed);
    assert_eq!(frames[0]["params"]["requestId"], asked["id"]);
    let command = frames
        .iter()
        .find(|frame| frame["params"]["item"]["type"] == "commandExecution")
        .unwrap();
    assert_eq!(command["params"]["item"]["status"], "declined");
    assert_eq!(command["params"]["item"]["id"], asked["params"]["itemId"]);

    let turn = fake.turn("scenario edit-permission");
    let second = fake.until(asks).pop().unwrap();
    assert_ne!(second["id"], asked["id"]);
    let params = json!({ "threadId": fake.thread, "turnId": turn });
    assert!(fake.call("turn/interrupt", params.clone())["result"].is_object());
    let ended = fake.until(completed).pop().unwrap();
    assert_eq!(ended["params"]["turn"]["status"], "interrupted");
    assert_eq!(ended["params"]["turn"]["id"], turn);
    assert!(fake.call("turn/interrupt", params)["error"].is_object());

    let models = fake.call("model/list", json!({}));
    assert!(!models["result"]["data"].as_array().unwrap().is_empty());
    let params = json!({ "threadId": fake.thread });
    assert!(fake.call("thread/compact/start", params)["result"].is_object());
    fake.until(completed);
    assert!(fake.call("unheard/of", json!({}))["error"].is_object());
}

#[test]
fn a_turn_goes_the_way_an_agent_on_acp_is_answered() {
    let home = Home::new();
    let mut fake = home.on_acp();
    let ended = |frame: &Value| frame["id"] == "prompt";
    let choose = |id: &str| json!({ "outcome": { "outcome": "selected", "optionId": id } });
    fake.prompt("scenario permission-allow");
    let asked = fake.until(asks).pop().unwrap();
    fake.send(json!({ "id": asked["id"], "result": choose("reject") }));
    let frames = fake.until(ended);
    let call = |frame: &&Value| frame["params"]["update"]["status"] == "failed";
    let call = &frames.iter().find(call).unwrap()["params"]["update"];
    assert_eq!(
        call["toolCallId"],
        asked["params"]["toolCall"]["toolCallId"]
    );
    assert_eq!(frames.last().unwrap()["result"]["stopReason"], "cancelled");

    fake.prompt("scenario permission-allow");
    let asked = fake.until(asks).pop().unwrap();
    fake.send(json!({ "method": "session/cancel", "params": { "sessionId": fake.thread } }));
    let cancelled = json!({ "outcome": { "outcome": "cancelled" } });
    fake.send(json!({ "id": asked["id"], "result": cancelled }));
    let end = fake.until(ended).pop().unwrap();
    assert_eq!(end["result"]["stopReason"], "cancelled");

    // What is set is what is told from then on.
    let mode = json!({ "sessionId": fake.thread, "configId": "mode", "value": "plan" });
    let set = fake.call("session/set_config_option", mode);
    let options = set["result"]["configOptions"].as_array().unwrap().iter();
    let mut set = options.filter(|option| option["currentValue"] == "plan");
    assert_eq!(set.next().unwrap()["id"], "mode");
    assert!(fake.call("unheard/of", json!({}))["error"].is_object());

    // Another process lists it and tells it again.
    let mut other = home.on_acp();
    let listed = other.call("session/list", json!({}));
    let listed = listed["result"]["sessions"].as_array().unwrap();
    assert_eq!(listed.len(), 1, "one without a message is none");
    assert_eq!(listed[0]["sessionId"], fake.thread);
    let again = json!({ "sessionId": fake.thread, "cwd": home.root.join("work") });
    let params = json!({ "id": 9, "method": "session/load", "params": again });
    other.send(params);
    let told = other.until(|frame| frame["id"] == 9);
    let said = |frame: &&Value| frame["params"]["update"]["sessionUpdate"] == "user_message_chunk";
    assert_eq!(told.iter().filter(said).count(), 2);
    assert!(told.last().unwrap()["result"].is_object());
    let gone = json!({ "sessionId": "ses_none", "cwd": "/" });
    let gone = other.call("session/load", gone)["error"].to_string();
    assert!(gone.contains("ses_none"), "{gone}");
}

#[test]
fn claude_goes_on_in_another_process() {
    let home = Home::new();
    let mut fake = home.claude("--session-id", SESSION);
    let running = home
        .root
        .join(format!("config/sessions/{}.json", fake.child.id()));
    let first = fake.say("Hello there");
    let frames = fake.until(idle);
    let answer = frames
        .iter()
        .find(|frame| frame["type"] == "assistant")
        .unwrap();
    assert_eq!(lines_of(&running)[0]["sessionId"], SESSION);
    assert_eq!(fake.close(), Some(0));
    assert!(!running.exists());

    let mut fake = home.claude("--resume", SESSION);
    let second = fake.say("scenario subagent");
    let asked = fake.until(asks).pop().unwrap();
    fake.answer(
        &asked,
        json!({ "behavior": "allow", "updatedInput": asked["request"]["input"] }),
    );
    fake.until(idle);
    fake.say("/clear");
    let cleared = fake.until(idle).pop().unwrap()["session_id"].clone();
    assert_ne!(cleared, SESSION);
    fake.say("And now?");
    fake.until(idle);
    fake.close();

    let record = home.record(SESSION);
    let said: Vec<_> = record
        .iter()
        .filter(|line| {
            line["type"] == "user" && line["message"]["content"][0]["type"] != "tool_result"
        })
        .collect();
    assert_eq!(said.len(), 2);
    assert_eq!(
        (said[0]["uuid"].as_str(), said[1]["uuid"].as_str()),
        (Some(&*first), Some(&*second))
    );
    assert!(format!("{}", said[0]).contains("Hello there"));
    assert!(record.iter().any(|line| line["uuid"] == answer["uuid"]));
    assert!(!said[1]["parentUuid"].is_null());
    assert!(format!("{:?}", home.record(cleared.as_str().unwrap())).contains("And now?"));
    let projects = home.root.join("config/projects");
    let project = std::fs::read_dir(projects)
        .unwrap()
        .flatten()
        .next()
        .unwrap()
        .path();
    assert_eq!(
        std::fs::read_dir(project.join(SESSION).join("subagents"))
            .unwrap()
            .count(),
        2
    );

    // A conversation that is not there.
    let mut fake = home.claude("--resume", "11111111-1111-4111-8111-111111111111");
    assert_eq!(
        fake.next()["startup_failure_reason"],
        "resume_target_not_found"
    );
    let (code, stderr) = fake.ended();
    assert_eq!(code, Some(1));
    assert!(stderr.contains("No conversation found with session ID: 11111111-1111"));
}

#[test]
fn codex_answers_about_conversations_in_another_process() {
    let home = Home::new();
    let mut fake = home.codex_thread();
    let thread = fake.thread.clone();
    fake.turn("scenario command");
    let frames = fake.until(completed);
    let live: Vec<_> = frames
        .iter()
        .filter(|frame| frame["method"] == "item/completed")
        .map(|frame| &frame["params"]["item"])
        .collect();
    let cut = fake.turn("misbehave crash");
    assert_eq!(fake.ended().0, Some(101));

    let mut fake = home.codex();
    let resumed = fake.call("thread/resume", json!({ "threadId": thread }));
    assert_eq!(resumed["result"]["thread"]["preview"], "scenario command");
    assert_eq!(
        resumed["result"]["thread"]["turns"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let mut other = home.codex();
    let refused = other.call("thread/resume", json!({ "threadId": thread }));
    assert_eq!(
        refused["error"]["message"],
        format!("thread {thread} already has an active writer")
    );

    // The other process may still ask, in pages.
    let listed = other.call("thread/list", json!({ "limit": 50 }));
    assert_eq!(listed["result"]["data"][0]["id"], *thread);
    let turns = other.call(
        "thread/turns/list",
        json!({ "threadId": thread, "limit": 1 }),
    );
    assert_eq!(turns["result"]["data"][0]["id"], cut);
    assert_eq!(turns["result"]["data"][0]["status"], "interrupted");
    let before = json!({ "threadId": thread, "limit": 1, "cursor": turns["result"]["nextCursor"] });
    let turns = other.call("thread/turns/list", before);
    let turn = turns["result"]["data"][0].clone();
    assert_eq!(
        (
            turn["items"].as_array().unwrap().len(),
            turn["itemsView"].as_str()
        ),
        (2, Some("summary"))
    );
    assert!(turns["result"]["nextCursor"].is_null());
    let items = other.call(
        "thread/items/list",
        json!({ "threadId": thread, "turnId": turn["id"] }),
    );
    let kept: Vec<_> = items["result"]["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| &item["item"])
        .collect();
    assert_eq!(kept, live);
    let gone = other.call("thread/resume", json!({ "threadId": "gone" }));
    assert_eq!(
        gone["error"]["message"],
        "no rollout found for thread id gone"
    );

    // Once the first has ended, the other can have it.
    drop(fake);
    assert!(other.call("thread/resume", json!({ "threadId": thread }))["result"].is_object());
}

#[test]
fn it_misbehaves_when_a_message_says_so() {
    let home = Home::new();
    let mut claude = home.claude("--session-id", SESSION);
    claude.next();
    claude.say("misbehave silent");
    assert!(claude.silent());
    claude.say("misbehave not-json");
    assert!(serde_json::from_str::<Value>(&claude.line()).is_err());
    claude.until(idle);
    claude.say("misbehave unknown-frame");
    let frames = claude.until(idle);
    for unknown in [
        "/type",
        "/subtype",
        "/event/content_block/type",
        "/message/content/0/type",
    ] {
        assert!(
            frames.iter().any(|frame| frame
                .pointer(unknown)
                .is_some_and(|word| word == "hologram")),
            "{unknown}"
        );
    }
    claude.say("misbehave unknown-request");
    let asked = claude.until(asks).pop().unwrap();
    assert_eq!(asked["request"]["subtype"], "allow_hologram");
    claude.send(json!({ "type": "control_response", "response": { "subtype": "error", "request_id": asked["request_id"], "error": "unknown" } }));
    claude.until(idle);
    claude.say("misbehave crash");
    claude.until(|frame| frame["message"]["content"][0]["type"] == "tool_use");
    assert_eq!(claude.ended().0, Some(101));

    let mut codex = home.codex_thread();
    codex.turn("misbehave unknown-frame");
    let frames = codex.until(completed);
    assert!(
        frames
            .iter()
            .any(|frame| frame["params"]["item"]["type"] == "hologram")
    );
    codex.turn("misbehave unknown-request");
    let asked = codex.until(asks).pop().unwrap();
    assert_eq!(asked["method"], "item/hologram/requestApproval");
    codex.send(json!({ "id": asked["id"], "error": { "code": -32601, "message": "unknown" } }));
    codex.until(completed);

    let mut acp = home.on_acp();
    let ended = |frame: &Value| frame["id"] == "prompt";
    acp.prompt("misbehave unknown-frame");
    let frames = acp.until(ended);
    for unknown in ["hologram", "hologram_chunk"] {
        let is = |frame: &Value| frame["params"]["update"]["sessionUpdate"] == unknown;
        assert!(frames.iter().any(is), "{unknown}");
    }
    acp.prompt("misbehave unknown-request");
    let asked = acp.until(asks).pop().unwrap();
    assert_eq!(asked["method"], "session/request_hologram");
    acp.send(json!({ "id": asked["id"], "error": { "code": -32601, "message": "unknown" } }));
    acp.until(ended);

    // What no recording has fails, and says why.
    codex.send(json!({ "id": 1, "method": "turn/start", "params": { "threadId": codex.thread, "input": [{ "type": "text", "text": "scenario unheard-of" }] } }));
    let (code, stderr) = codex.ended();
    assert_eq!(code, Some(70));
    assert!(
        stderr.contains("no recording unheard-of of codex"),
        "{stderr}"
    );
}

#[test]
fn it_misbehaves_from_its_start() {
    let mut home = Home::new();
    let version = |home: &Home, cli: &str| {
        let output = home.command(cli).arg("--version").output().unwrap();
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    assert_eq!(version(&home, "claude"), "2.1.358 (Claude Code)");
    assert_eq!(version(&home, "codex"), "codex-cli 0.177.4");
    home.misbehaves = "old";
    assert_eq!(version(&home, "claude"), "0.1.0 (Claude Code)");
    let agent = home.codex().call("initialize", json!({}))["result"]["userAgent"].to_string();
    assert!(agent.contains("condr/0.1.0"), "{agent}");

    home.misbehaves = "no-handshake";
    let fake = home.claude("--session-id", SESSION);
    assert!(fake.silent());
    drop(fake);
    home.misbehaves = "refuse";
    let (code, stderr) = home.start("codex", &["app-server"]).ended();
    assert_eq!(
        (code, stderr.trim()),
        (Some(1), "Not logged in · Please run codex login")
    );
    home.misbehaves = "signed-out";
    assert_eq!(
        home.codex().call("account/read", json!({}))["result"]["requiresOpenaiAuth"],
        true
    );

    let log = home.log();
    let started: Vec<_> = log.iter().filter(|line| line["args"].is_array()).collect();
    assert_eq!(started.len(), 7);
    assert_eq!(started[4]["args"][5], "--session-id");
    assert_eq!(started[4]["env"]["CONDR_FAKE_AGENT"], "no-handshake");
    assert_eq!(started[4]["cwd"], json!(home.root.join("work")));
    let got = log
        .iter()
        .find(|line| line["pid"] == started[4]["pid"] && line["got"].is_object())
        .unwrap();
    assert_eq!(got["got"]["request"]["subtype"], "initialize");
}

#[cfg(unix)]
#[test]
fn it_ends_when_told_and_leaves_an_orphan() {
    let mut home = Home::new();
    let mut fake = home.claude("--session-id", SESSION);
    fake.say("misbehave orphan");
    fake.until(|frame| frame["event"]["type"] == "message_stop");
    fake.terminate();
    let result = fake.until(|frame| frame["type"] == "user").pop().unwrap();
    assert!(
        result["message"]["content"][0]["content"]
            .to_string()
            .contains("shutting down")
    );
    assert_eq!(fake.ended().0, Some(143));
    assert!(
        home.record(SESSION)
            .iter()
            .any(|line| line["uuid"] == result["uuid"])
    );
    let orphan = home
        .log()
        .iter()
        .find_map(|line| line["started"].as_i64())
        .unwrap();
    let orphan = nix::unistd::Pid::from_raw(orphan as i32);
    assert_eq!(nix::unistd::getsid(Some(orphan)).unwrap(), orphan);
    nix::sys::signal::kill(orphan, nix::sys::signal::Signal::SIGTERM).unwrap();
    let ended = |_| {
        std::thread::sleep(Duration::from_millis(20));
        nix::unistd::getsid(Some(orphan)).is_err()
    };
    assert!((0..500).any(ended));

    home.misbehaves = "stubborn";
    let mut fake = home.codex_thread();
    let turn = fake.turn("scenario interrupt-answer");
    fake.until(|frame| frame["method"] == "item/agentMessage/delta");
    fake.send(json!({ "id": 9, "method": "turn/interrupt", "params": { "threadId": fake.thread, "turnId": turn } }));
    fake.terminate();
    fake.input = None;
    assert!(!fake.until(|_| true).is_empty());
    std::thread::sleep(Duration::from_millis(300));
    assert!(fake.child.try_wait().unwrap().is_none());
}
