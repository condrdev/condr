//! The few types and requests here against all of Codex's, as the installed `codex` describes
//! them: `cargo test -p condr-server -- --ignored codex_schema`. It needs no account.

use super::super::{NOT_READ, requests, wire};
use super::*;
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::collections::BTreeSet;

/// Stands for a value Codex says nothing of.
const ANYTHING: &str = "anything";

struct Schema {
    types: Value,
    wrong: Vec<String>,
}

impl Schema {
    fn installed() -> Self {
        let home = std::env::temp_dir().join(format!("condr-codex-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(&home).unwrap();
        let made = std::process::Command::new("codex")
            .args([
                "app-server",
                "generate-json-schema",
                "--experimental",
                "--out",
            ])
            .arg(&home)
            .env("CODEX_HOME", &home)
            .output()
            .expect("codex is installed");
        let types = std::fs::read(home.join("codex_app_server_protocol.schemas.json"));
        std::fs::remove_dir_all(&home).unwrap();
        assert!(made.status.success(), "{made:?}");
        let mut types: Value = serde_json::from_slice(&types.unwrap()).unwrap();
        Self {
            types: types["definitions"].take(),
            wrong: Vec::new(),
        }
    }

    /// A type by its name, or one variant of it by the value of the field that tells them
    /// apart: `ThreadItem:plan`.
    fn find(&self, name: &str) -> Value {
        let (name, variant) = name
            .split_once(':')
            .map_or((name, None), |(name, variant)| (name, Some(variant)));
        let newest = &self.types["v2"][name];
        let found = if newest.is_null() {
            &self.types[name]
        } else {
            newest
        };
        assert!(!found.is_null(), "Codex has no {name}");
        let Some(variant) = variant else {
            return found.clone();
        };
        let is_it = |schema: &&Value| {
            let of = |field: &str| schema["properties"][field]["enum"][0] == variant;
            of("type") || of("method")
        };
        let variants = found["oneOf"].as_array().unwrap();
        let found = variants.iter().find(is_it);
        found
            .unwrap_or_else(|| panic!("no {variant} in {name}"))
            .clone()
    }

    fn resolve(&self, schema: &Value) -> Value {
        match schema["$ref"].as_str() {
            Some(path) => self.resolve(&self.find(path.rsplit('/').next().unwrap())),
            None => match schema["allOf"].as_array() {
                Some(all) => self.resolve(&all[0]),
                None => schema.clone(),
            },
        }
    }

    fn variants(&self, schema: &Value) -> Vec<Value> {
        let schema = self.resolve(schema);
        let several = schema["oneOf"].as_array().or(schema["anyOf"].as_array());
        let Some(several) = several else {
            return vec![schema];
        };
        let mut variants: Vec<Value> = several.iter().flat_map(|one| self.variants(one)).collect();
        // What they have in common stands beside them.
        if let Some(common) = schema["properties"].as_object() {
            for variant in &mut variants {
                for (name, field) in common {
                    variant["properties"][name] = field.clone();
                }
                if let (Some(all), Some(own)) = (
                    schema["required"].as_array(),
                    variant["required"].as_array_mut(),
                ) {
                    own.extend(all.iter().cloned());
                }
            }
        }
        variants
    }

    /// A value of this type with every field there is, none of them empty.
    fn example(&self, schema: &Value, depth: usize) -> Value {
        let null = |schema: &Value| schema["type"] == "null";
        let variants = self.variants(schema);
        let schema = variants.iter().find(|one| !null(one)).unwrap();
        if depth > 6 {
            return Value::Null;
        }
        if let Some(values) = schema["enum"].as_array() {
            return values[0].clone();
        }
        let kind = match &schema["type"] {
            Value::Array(kinds) => kinds.iter().find(|kind| *kind != "null").unwrap(),
            kind => kind,
        };
        match kind.as_str() {
            Some("string") => json!("text"),
            Some("integer" | "number") => json!(1),
            Some("boolean") => json!(true),
            Some("array") => json!([self.example(&schema["items"], depth + 1)]),
            Some("object") => {
                let fields = schema["properties"].as_object();
                let fields = fields.into_iter().flatten();
                fields
                    .map(|(name, field)| (name.clone(), self.example(field, depth + 1)))
                    .collect()
            }
            _ => json!(ANYTHING),
        }
    }

    /// Condr reads each field of `T` in one of these types at least, and as it is there.
    fn reads<T: DeserializeOwned + Default + Serialize>(&mut self, names: &[&str]) {
        let own = serde_json::to_value(T::default()).unwrap();
        let mut missing: BTreeSet<&String> = own.as_object().unwrap().keys().collect();
        for name in names {
            for variant in self.variants(&self.find(name)) {
                let theirs = self.example(&variant, 0);
                let ours = serde_json::to_value(wire::read::<T>(theirs.clone())).unwrap();
                for (field, ours) in ours.as_object().unwrap() {
                    let Some(theirs) = theirs.get(field) else {
                        continue;
                    };
                    missing.remove(field);
                    if !kept(ours, theirs) {
                        let wrong = format!("{name}.{field} is {theirs}, and read as {ours}");
                        self.wrong.push(wrong);
                    }
                }
            }
        }
        for field in missing {
            self.wrong.push(format!("none of {names:?} has {field}"));
        }
    }

    /// Codex names all of these.
    fn names(&mut self, of: &str, names: &[&str]) {
        let known: Vec<Value> = self
            .variants(&self.find(of))
            .iter()
            .flat_map(|variant| {
                let own = variant["enum"].as_array().cloned().unwrap_or_default();
                let field = |field: &str| variant["properties"][field]["enum"][0].clone();
                own.into_iter().chain([field("type"), field("method")])
            })
            .collect();
        for name in names {
            if !known.contains(&json!(name)) {
                self.wrong.push(format!("{of} has no {name}"));
            }
        }
    }

    /// Codex would take `value` for this type, and read all of it.
    fn takes(&self, schema: &Value, value: &Value, at: &str) -> Vec<String> {
        let variants = self.variants(schema);
        if variants.len() > 1 {
            let mut wrong: Vec<Vec<String>> = variants
                .iter()
                .map(|variant| self.takes(variant, value, at))
                .collect();
            wrong.sort_by_key(Vec::len);
            return wrong.remove(0);
        }
        let schema = &variants[0];
        if let Some(values) = schema["enum"].as_array() {
            return match values.contains(value) {
                true => Vec::new(),
                false => vec![format!("{at} is {value}")],
            };
        }
        let kinds: Vec<&str> = match &schema["type"] {
            Value::Array(kinds) => kinds.iter().filter_map(Value::as_str).collect(),
            kind => kind.as_str().into_iter().collect(),
        };
        let kind = match value {
            Value::Null => "null",
            Value::Bool(_) => "boolean",
            Value::Number(_) => "integer",
            Value::String(_) => "string",
            Value::Array(_) => "array",
            Value::Object(_) => "object",
        };
        if !kinds.is_empty() && !kinds.contains(&kind) {
            return vec![format!("{at} is {value}, not {kinds:?}")];
        }
        let mut wrong = Vec::new();
        if let Some(values) = value.as_array() {
            for value in values {
                wrong.extend(self.takes(&schema["items"], value, at));
            }
        }
        if let (Some(fields), Some(known)) = (value.as_object(), schema["properties"].as_object()) {
            for field in schema["required"].as_array().into_iter().flatten() {
                if !fields.contains_key(field.as_str().unwrap()) {
                    wrong.push(format!("{at} is without {field}"));
                }
            }
            for (name, value) in fields {
                match known.get(name) {
                    Some(field) => {
                        wrong.extend(self.takes(field, value, &format!("{at}.{name}")));
                    }
                    None => wrong.push(format!("{at} has no {name}")),
                }
            }
        }
        wrong
    }
}

/// Whether what was read of `theirs` is all there, as far as it is read at all.
fn kept(ours: &Value, theirs: &Value) -> bool {
    if *theirs == ANYTHING || *theirs == json!([ANYTHING]) {
        return true;
    }
    match (ours, theirs) {
        (Value::Object(ours), Value::Object(theirs)) => ours.iter().all(|(name, ours)| {
            // Another variant's, which is checked by itself.
            theirs.get(name).is_none_or(|theirs| kept(ours, theirs))
        }),
        (Value::Array(ours), Value::Array(theirs)) => {
            ours.len() == theirs.len() && ours.iter().zip(theirs).all(|(o, t)| kept(o, t))
        }
        _ => ours == theirs,
    }
}

#[test]
#[ignore = "needs an installed codex"]
fn codex_schema_has_what_is_read() {
    let mut schema = Schema::installed();
    schema.reads::<wire::Initialized>(&["InitializeResponse"]);
    schema.reads::<wire::Account>(&["GetAccountResponse"]);
    schema.reads::<wire::ConfigRead>(&["ConfigReadResponse"]);
    schema.reads::<wire::Page>(&[
        "ModelListResponse",
        "SkillsListResponse",
        "ThreadListResponse",
        "ThreadTurnsListResponse",
        "ThreadItemsListResponse",
    ]);
    schema.reads::<wire::Thread>(&["Thread"]);
    schema.reads::<wire::GitInfo>(&["GitInfo"]);
    schema.reads::<wire::Opened>(&["ThreadStartResponse", "ThreadResumeResponse"]);
    schema.reads::<wire::Profile>(&["ActivePermissionProfile"]);
    schema.reads::<wire::ThreadSettings>(&["ThreadSettings"]);
    schema.reads::<wire::CollaborationMode>(&["CollaborationMode"]);
    schema.reads::<wire::Model>(&["Model"]);
    schema.reads::<wire::Effort>(&["ReasoningEffortOption"]);
    schema.reads::<wire::SkillFolder>(&["SkillsListEntry"]);
    schema.reads::<wire::Skill>(&["SkillMetadata"]);
    schema.reads::<wire::SkillInterface>(&["SkillInterface"]);
    schema.reads::<wire::Turn>(&["Turn"]);
    schema.reads::<wire::TurnError>(&["TurnError", "McpToolCallError"]);
    schema.reads::<wire::Began>(&["TurnStartResponse", "ReviewStartResponse"]);
    schema.reads::<wire::HistoryItem>(&["ThreadItemEntry"]);
    schema.reads::<wire::Notice>(&[
        "ThreadStatusChangedNotification",
        "TurnStartedNotification",
        "TurnCompletedNotification",
        "ItemStartedNotification",
        "ItemCompletedNotification",
        "AgentMessageDeltaNotification",
        "PlanDeltaNotification",
        "CommandExecutionOutputDeltaNotification",
        "ReasoningSummaryTextDeltaNotification",
        "ReasoningSummaryPartAddedNotification",
        "TurnPlanUpdatedNotification",
        "ThreadTokenUsageUpdatedNotification",
        "ThreadSettingsUpdatedNotification",
        "ThreadNameUpdatedNotification",
        "ThreadGoalUpdatedNotification",
        "ServerRequestResolvedNotification",
        "ErrorNotification",
        "WarningNotification",
        "GuardianWarningNotification",
        "ConfigWarningNotification",
        "ModelReroutedNotification",
    ]);
    schema.reads::<wire::Status>(&["ThreadStatus"]);
    schema.reads::<wire::TokenUsage>(&["ThreadTokenUsage"]);
    schema.reads::<wire::Tokens>(&["TokenUsageBreakdown"]);
    schema.reads::<wire::Goal>(&["ThreadGoal"]);
    schema.reads::<wire::Step>(&["TurnPlanStep"]);
    schema.reads::<wire::Ask>(&[
        "CommandExecutionRequestApprovalParams",
        "FileChangeRequestApprovalParams",
        "PermissionsRequestApprovalParams",
        "ToolRequestUserInputParams",
        "McpServerElicitationRequestParams",
    ]);
    schema.reads::<wire::Network>(&["NetworkApprovalContext"]);
    schema.reads::<wire::AskedQuestion>(&["ToolRequestUserInputQuestion"]);
    schema.reads::<wire::AskedOption>(&["ToolRequestUserInputOption"]);
    schema.reads::<wire::Form>(&["McpElicitationSchema"]);
    schema.reads::<wire::Field>(&[
        "McpElicitationPrimitiveSchema",
        "McpElicitationTitledEnumItems",
    ]);
    schema.reads::<wire::Choice>(&["McpElicitationConstOption"]);

    schema.reads::<wire::UserItem>(&["ThreadItem:userMessage"]);
    schema.reads::<wire::Input>(&["UserInput"]);
    schema.reads::<wire::AnswerItem>(&["ThreadItem:agentMessage"]);
    schema.reads::<wire::AsyncQuestion>(&["AsyncUserInputQuestion"]);
    schema.reads::<wire::PlanItem>(&["ThreadItem:plan"]);
    schema.reads::<wire::ReasoningItem>(&["ThreadItem:reasoning"]);
    schema.reads::<wire::CommandItem>(&["ThreadItem:commandExecution"]);
    schema.reads::<wire::Action>(&["CommandAction"]);
    schema.reads::<wire::FilesItem>(&["ThreadItem:fileChange"]);
    schema.reads::<wire::Change>(&["FileUpdateChange"]);
    schema.reads::<wire::ChangeKind>(&["PatchChangeKind"]);
    schema.reads::<wire::McpItem>(&["ThreadItem:mcpToolCall"]);
    schema.reads::<wire::McpResult>(&["McpToolCallResult"]);
    schema.reads::<wire::DynamicItem>(&["ThreadItem:dynamicToolCall"]);
    schema.reads::<wire::AgentItem>(&["ThreadItem:collabAgentToolCall"]);
    schema.reads::<wire::ActivityItem>(&["ThreadItem:subAgentActivity"]);
    schema.reads::<wire::SearchItem>(&["ThreadItem:webSearch"]);
    schema.reads::<wire::SearchAction>(&["WebSearchAction"]);
    schema.reads::<wire::ViewItem>(&["ThreadItem:imageView"]);
    schema.reads::<wire::ImageItem>(&["ThreadItem:imageGeneration"]);
    schema.reads::<wire::SleepItem>(&["ThreadItem:sleep"]);
    schema.reads::<wire::HookItem>(&["ThreadItem:hookPrompt"]);
    schema.reads::<wire::Fragment>(&["HookPromptFragment"]);
    schema.reads::<wire::OutputItem>(&["ThreadItem:functionCallOutput"]);
    schema.reads::<wire::ReviewItem>(&["ThreadItem:enteredReviewMode"]);

    schema.names("ServerNotification", NOT_READ);
    schema.names("TurnStatus", &["completed", "interrupted", "failed"]);
    schema.names("ThreadStatus", &["active", "idle", "systemError"]);
    schema.names("TurnPlanStepStatus", &["completed", "inProgress"]);
    schema.names("ThreadGoalStatus", &["active", "paused"]);
    schema.names("CommandAction", &["read", "search", "listFiles"]);
    schema.names("PatchChangeKind", &["add", "delete", "update"]);
    let status = ["inProgress", "completed", "failed", "declined"];
    schema.names("CommandExecutionStatus", &status);
    schema.names("PatchApplyStatus", &status);
    let activities = ["started", "interacted", "completed", "interrupted"];
    schema.names("SubAgentActivityKind", &activities);
    schema.names("CollabAgentTool", &["spawnAgent"]);
    schema.names(
        "UserInput",
        &["text", "image", "localImage", "skill", "mention"],
    );
    schema.names(
        "DynamicToolCallOutputContentItem",
        &["inputText", "inputImage"],
    );
    schema.names(
        "SandboxPolicy",
        &["readOnly", "workspaceWrite", "dangerFullAccess"],
    );

    assert!(schema.wrong.is_empty(), "{:#?}", schema.wrong);
}

/// An item or a request that Codex has now and this build shows as unknown is work to do.
#[test]
#[ignore = "needs an installed codex"]
fn codex_schema_has_no_item_or_request_that_is_unknown() {
    let schema = Schema::installed();
    let mut unknown = Vec::new();
    for variant in schema.variants(&schema.find("ThreadItem")) {
        let item = wire::Item::read(schema.example(&variant, 0));
        if let wire::Kind::Unknown(kind) = item.kind {
            unknown.push(kind);
        }
    }
    for variant in schema.variants(&schema.find("ServerRequest")) {
        let example = schema.example(&variant, 0);
        let method = example["method"].as_str().unwrap();
        let ask = wire::read(example["params"].clone());
        let known = requests::asked(method, ask, json!(1), Vec::new()).is_some();
        if !known && method != "mcpServer/elicitation/request" {
            unknown.push(method.to_owned());
        }
    }
    // Refused on purpose: tools and tokens of a host that Condr is not, what only a Client of
    // the older protocol is asked, and forms only one that says it draws them gets.
    let left_out = [
        "item/tool/call",
        "account/chatgptAuthTokens/refresh",
        "attestation/generate",
        "currentTime/read",
        "applyPatchApproval",
        "execCommandApproval",
    ];
    unknown.retain(|unknown| !left_out.contains(&unknown.as_str()));
    assert_eq!(unknown, Vec::<String>::new());
}

/// Everything the adapter sends in the recordings and here is a request Codex has, with no
/// field it would not read, and every answer to one of its own.
#[test]
#[ignore = "needs an installed codex"]
fn codex_schema_takes_what_is_sent() {
    let schema = Schema::installed();
    let mut wrong = Vec::new();
    let mut sent = Vec::new();
    for name in [
        "answer",
        "image",
        "commands",
        "plan",
        "steer",
        "interrupt-answer",
        "review",
        "compact",
        "resume",
        "settings",
    ] {
        sent.extend(replay(name).into_iter().flat_map(|chat| chat.said));
    }
    let mut chat = Chat::load("answer", &[]);
    chat.run(|adapter, out| adapter.trust(out));
    let goal = json!({ "threadId": chat.session, "goal": { "status": "active" } });
    chat.tell("thread/goal/updated", goal);
    chat.run(|adapter, out| adapter.interrupt(out));
    for mode in ["approve-for-me", "full-access", "read-only"] {
        let settings = Settings {
            mode: Some(mode.to_owned()),
            ..Settings::default()
        };
        chat.run(|adapter, out| adapter.change(&settings, out));
    }
    sent.extend(chat.said);
    for line in &sent {
        let Some(method) = line["method"].as_str().filter(|_| line["id"].is_u64()) else {
            continue;
        };
        let request = schema.find(&format!("ClientRequest:{method}"));
        wrong.extend(schema.takes(&request["properties"]["params"], &line["params"], method));
    }

    let mut answered = 0;
    for (method, response) in [
        (
            "item/commandExecution/requestApproval",
            "CommandExecutionRequestApprovalResponse",
        ),
        (
            "item/fileChange/requestApproval",
            "FileChangeRequestApprovalResponse",
        ),
        (
            "item/permissions/requestApproval",
            "PermissionsRequestApprovalResponse",
        ),
        ("item/tool/requestUserInput", "ToolRequestUserInputResponse"),
        (
            "mcpServer/elicitation/request",
            "McpServerElicitationRequestResponse",
        ),
    ] {
        let response = schema.find(response);
        let params = schema.find(&format!("ServerRequest:{method}"));
        for params in schema.variants(&params["properties"]["params"]) {
            let mut ask = schema.example(&params, 0);
            // Every decision there is, and no kind of command that Codex offers fewer for.
            ask.as_object_mut().unwrap().remove("availableDecisions");
            ask.as_object_mut()
                .unwrap()
                .remove("networkApprovalContext");
            let ask = wire::read(ask);
            let Some(asked) = requests::asked(method, ask, json!(1), Vec::new()) else {
                continue;
            };
            let options = asked.entry.request().unwrap().options.clone();
            let mut answers: Vec<RequestAnswer> = options
                .into_iter()
                .map(|option| RequestAnswer::Option {
                    id: option.id,
                    reason: None,
                })
                .collect();
            answers.push(RequestAnswer::Deny { reason: None });
            answers.push(RequestAnswer::Answers(
                [("text".to_owned(), vec!["words".to_owned()])].into(),
            ));
            for answer in answers {
                if let Some((result, _)) = asked.result(&answer) {
                    answered += 1;
                    wrong.extend(schema.takes(&response, &result, method));
                }
            }
        }
    }
    assert!(answered > 10, "{answered}");
    assert!(wrong.is_empty(), "{wrong:#?}");
}
