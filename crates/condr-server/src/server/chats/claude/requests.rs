//! What Claude Code asks and waits for: a permission, a question, a plan or an MCP server's
//! form, and the answer as it reads it (ADR 0115).

use super::content::{Content, Place, request_entry, text};
use super::{live::mode_label, tools};
use condr_core::chat::{
    AllowRule, Entry, EntryContent, OptionMeaning, Question, QuestionFormat, QuestionOption,
    RequestAnswer, RequestContent, RequestKind, RequestOption, RequestState, RuleReach,
    summary_line,
};
use serde_json::{Map, Value, json};

const ALLOW: &str = "allow";
const ALLOW_EDITS: &str = "edits";
const ALWAYS: &str = "always:";
const DENY: &str = "deny";

/// A Request that waits, by the id Claude Code gave it.
pub(super) struct Waiting {
    pub entry: Entry,
    asked: Asked,
}

enum Asked {
    /// Whether a tool may run: its arguments, and what "always allow" could add.
    Tool {
        input: Value,
        suggestions: Vec<Value>,
    },
    /// An MCP server's form, by its schema; `None` for a page to open.
    Form(Option<Value>),
}

impl Waiting {
    /// `None` for a request this build does not know.
    pub(super) fn new(id: &str, request: &Value, content: &Content, turn: &Place) -> Option<Self> {
        match text(request, "subtype") {
            "can_use_tool" => Some(Self::tool(id, request, content, turn)),
            "elicitation" => Some(Self::form(id, request, turn)),
            _ => None,
        }
    }

    fn tool(id: &str, request: &Value, content: &Content, turn: &Place) -> Self {
        let input = request["input"].clone();
        let call = tools::call(text(request, "tool_name"), &input, content.directories());
        let call_id = request["tool_use_id"].as_str().unwrap_or(id);
        // A subagent's call names its own parent.
        let place = Place {
            parent: content.call(call_id).and_then(|call| call.parent.clone()),
            ..turn.clone()
        };
        let entry = place.entry(call_id, call.title.clone(), EntryContent::Tool(call));
        let mut suggestions = Vec::new();
        let mut content = tools::request(&entry, &input).unwrap_or_else(unknown);
        match &mut content.kind {
            RequestKind::Permission { title, reason, .. } => {
                if let Some(said) = request["title"].as_str() {
                    *title = said.to_owned();
                }
                *reason = request["decision_reason"].as_str().map(str::to_owned);
                // The CLI says when a rule must not be offered.
                if request["suppress_always_allow_rule"] != true
                    && request["auto_mode_unchecked"] != true
                {
                    suggestions = request["permission_suggestions"]
                        .as_array()
                        .cloned()
                        .unwrap_or_default();
                }
                content.options = vec![option(ALLOW, OptionMeaning::AllowOnce)];
                content.options.extend(
                    suggestions
                        .iter()
                        .enumerate()
                        .filter_map(|(index, suggestion)| always(index, suggestion)),
                );
                content.options.push(option(DENY, OptionMeaning::DenyOnce));
            }
            RequestKind::PlanReview { .. } => {
                content.options = vec![
                    option(ALLOW, OptionMeaning::AllowOnce),
                    option(ALLOW_EDITS, OptionMeaning::AllowWithEdits),
                    option(DENY, OptionMeaning::DenyOnce),
                ];
            }
            RequestKind::Question { .. } | RequestKind::Unknown => {}
        }
        Self {
            entry: request_entry(&entry, content),
            asked: Asked::Tool { input, suggestions },
        }
    }

    fn form(id: &str, request: &Value, turn: &Place) -> Self {
        let mut message = format!(
            "{}: {}",
            text(request, "mcp_server_name"),
            text(request, "message")
        );
        let page = request["url"].as_str();
        if let Some(page) = page {
            message = format!("{message}\n{page}");
        }
        let schema = page.is_none().then(|| request["requested_schema"].clone());
        let questions = schema.as_ref().map(|schema| {
            let properties = schema["properties"].as_object();
            properties
                .into_iter()
                .flatten()
                .map(|(name, property)| question(name, property, schema))
                .collect()
        });
        let summary = summary_line(&message);
        let content = RequestContent {
            kind: RequestKind::Question {
                message: Some(message),
                questions: questions.unwrap_or_default(),
            },
            ..unknown()
        };
        let entry = turn.entry(id, summary, EntryContent::Request(content));
        Self {
            entry,
            asked: Asked::Form(schema),
        }
    }

    /// The answer as Claude Code reads it. One that does not fit denies.
    pub(super) fn answer(&self, answer: &RequestAnswer) -> Value {
        match &self.asked {
            Asked::Tool { input, suggestions } => self.tool_answer(input, suggestions, answer),
            Asked::Form(schema) => match answer {
                RequestAnswer::Answers(answers) => {
                    let mut content = Map::new();
                    for (name, values) in answers {
                        let property = schema.as_ref().map(|schema| &schema["properties"][name]);
                        if let Some(value) = property.and_then(|property| typed(property, values)) {
                            content.insert(name.clone(), value);
                        }
                    }
                    json!({"action": "accept", "content": content})
                }
                RequestAnswer::Allow => json!({"action": "accept", "content": {}}),
                _ => json!({"action": "decline"}),
            },
        }
    }

    fn tool_answer(&self, input: &Value, suggestions: &[Value], answer: &RequestAnswer) -> Value {
        let allow = |updates: Vec<Value>| {
            let mut answer = json!({"behavior": "allow", "updatedInput": input});
            if !updates.is_empty() {
                answer["updatedPermissions"] = updates.into();
            }
            answer
        };
        let question = matches!(
            self.entry.request().map(|request| &request.kind),
            Some(RequestKind::Question { .. })
        );
        let reason = match answer {
            RequestAnswer::Answers(answers) if question => {
                let mut input = input.clone();
                let mut said = Map::new();
                for (index, question) in input["questions"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .enumerate()
                {
                    if let Some(answers) = answers.get(&index.to_string()) {
                        let question = text(question, "question").to_owned();
                        said.insert(question, answers.join(", ").into());
                    }
                }
                input["answers"] = said.into();
                return json!({"behavior": "allow", "updatedInput": input});
            }
            RequestAnswer::Allow if !question => return allow(Vec::new()),
            RequestAnswer::Option { id, .. } if id == ALLOW => return allow(Vec::new()),
            RequestAnswer::Option { id, .. } if id == ALLOW_EDITS => {
                let edits =
                    json!({"type": "setMode", "mode": "acceptEdits", "destination": "session"});
                return allow(vec![edits]);
            }
            RequestAnswer::Option { id, reason } => {
                let chosen = id.strip_prefix(ALWAYS).and_then(|index| index.parse().ok());
                if let Some(rule) = chosen.and_then(|index: usize| suggestions.get(index)) {
                    return allow(vec![rule.clone()]);
                }
                reason
            }
            RequestAnswer::Deny { reason } => reason,
            RequestAnswer::Allow | RequestAnswer::Answers(_) => &None,
        };
        // The model reads it as the call's result.
        let reason = reason
            .as_deref()
            .filter(|reason| !reason.trim().is_empty())
            .unwrap_or("The user refused this.");
        json!({"behavior": "deny", "message": reason})
    }
}

/// What this build cannot carry, as the line that says so.
pub(super) fn unsupported(id: &str, request: &Value, turn: &Place) -> Entry {
    let wanted = [
        "title",
        "message",
        "description",
        "tool_name",
        "dialog_kind",
    ]
    .iter()
    .find_map(|key| request[*key].as_str());
    let kind = text(request, "subtype");
    let summary = match wanted {
        Some(wanted) => format!("{kind}: {wanted}"),
        None => kind.to_owned(),
    };
    let content = RequestContent {
        blocking: false,
        state: RequestState::Unsupported,
        ..unknown()
    };
    turn.entry(id, summary_line(&summary), EntryContent::Request(content))
}

fn unknown() -> RequestContent {
    RequestContent {
        kind: RequestKind::Unknown,
        options: Vec::new(),
        blocking: true,
        state: RequestState::Waiting,
    }
}

fn option(id: &str, meaning: OptionMeaning) -> RequestOption {
    RequestOption {
        id: id.to_owned(),
        meaning,
        label: None,
        rule: None,
    }
}

/// What one of the CLI's suggestions would add, as an option of its own.
fn always(index: usize, suggestion: &Value) -> Option<RequestOption> {
    let texts = |key: &str| {
        let values = suggestion[key].as_array().into_iter().flatten();
        let texts: Vec<_> = values
            .map(|value| match value.as_str() {
                Some(text) => text.to_owned(),
                // `{"toolName":"Bash","ruleContent":"cargo test *"}`, as its settings write it.
                None => match value["ruleContent"].as_str() {
                    Some(rule) => format!("{}({rule})", text(value, "toolName")),
                    None => text(value, "toolName").to_owned(),
                },
            })
            .collect();
        texts.join(", ")
    };
    let rule = match text(suggestion, "type") {
        "addRules" if suggestion["behavior"] == "allow" => texts("rules"),
        "addDirectories" => texts("directories"),
        "setMode" => mode_label(text(suggestion, "mode")).to_owned(),
        // Nothing the person could judge it by.
        _ => return None,
    };
    let reach = match text(suggestion, "destination") {
        "session" | "cliArg" => RuleReach::Conversation,
        "localSettings" => RuleReach::Folder,
        "projectSettings" => RuleReach::SharedFolder,
        _ => RuleReach::Everywhere,
    };
    Some(RequestOption {
        rule: Some(AllowRule {
            text: rule,
            reach,
            in_terminal: reach != RuleReach::Conversation,
        }),
        ..option(&format!("{ALWAYS}{index}"), OptionMeaning::AllowAlways)
    })
}

/// One field of an MCP form, whose schema is flat.
fn question(name: &str, property: &Value, schema: &Value) -> Question {
    let format = match text(property, "type") {
        "integer" => QuestionFormat::Integer,
        "number" => QuestionFormat::Number,
        _ => QuestionFormat::Text,
    };
    let multiple = property["type"] == "array";
    let options = if property["type"] == "boolean" {
        ["true", "false"]
            .map(|value| choice(value, None, None))
            .to_vec()
    } else {
        choices(if multiple {
            &property["items"]
        } else {
            property
        })
    };
    let required = schema["required"].as_array().into_iter().flatten();
    Question {
        id: name.to_owned(),
        header: property["title"].as_str().map(str::to_owned),
        text: property["description"].as_str().unwrap_or(name).to_owned(),
        own_words: options.is_empty(),
        options,
        multiple,
        format,
        secret: false,
        required: required.into_iter().any(|required| required == name),
    }
}

/// `enum` with `enumNames`, or `oneOf` and `anyOf` of `const` with a `title`.
fn choices(property: &Value) -> Vec<QuestionOption> {
    if let Some(values) = property["enum"].as_array() {
        return values
            .iter()
            .enumerate()
            .filter_map(|(index, value)| {
                Some(choice(
                    value.as_str()?,
                    property["enumNames"][index].as_str(),
                    None,
                ))
            })
            .collect();
    }
    let values = property["oneOf"]
        .as_array()
        .or(property["anyOf"].as_array());
    values
        .into_iter()
        .flatten()
        .filter_map(|value| {
            let description = value["description"].as_str();
            Some(choice(
                value["const"].as_str()?,
                value["title"].as_str(),
                description,
            ))
        })
        .collect()
}

fn choice(id: &str, label: Option<&str>, description: Option<&str>) -> QuestionOption {
    QuestionOption {
        id: id.to_owned(),
        label: label.unwrap_or(id).to_owned(),
        description: description.map(str::to_owned),
        preview: None,
    }
}

/// The answer as the field's type has it; `None` leaves the field out.
fn typed(property: &Value, values: &[String]) -> Option<Value> {
    if property["type"] == "array" {
        return Some(values.into());
    }
    let value = values.first().filter(|value| !value.is_empty())?;
    let parsed = match text(property, "type") {
        "integer" => value.trim().parse::<i64>().ok().map(Value::from),
        "number" => value.trim().parse::<f64>().ok().map(Value::from),
        "boolean" => value.parse::<bool>().ok().map(Value::from),
        _ => None,
    };
    // One that does not parse goes as it is, for the server to refuse.
    Some(parsed.unwrap_or_else(|| value.as_str().into()))
}
