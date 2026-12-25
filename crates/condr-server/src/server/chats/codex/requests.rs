//! What Codex asks, as the Chat's Requests, and the answers as it takes them (ADR 0115).

use super::items::{self, script};
use super::transcript::entry;
use super::wire::{AnswerItem, Ask, Choice, Field};
use condr_core::chat::{
    AllowRule, Entry, EntryContent, EntryId, EntryStatus, MessagePart, OptionMeaning, Question,
    QuestionFormat, QuestionOption, RequestAnswer, RequestContent, RequestKind, RequestOption,
    RequestState, RuleReach, ToolCategory, ToolDiff, summary_line,
};
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// A Request that waits, and how each answer to it reads on the wire.
pub(super) struct Asked {
    pub entry: Entry,
    /// The JSON-RPC request's id.
    pub rpc: Value,
    pub answers: Answers,
}

pub(super) enum Answers {
    /// Each option's id, what it means and the result it stands for; then the plain denial's.
    Options(Vec<(String, OptionMeaning, Value)>, Value),
    /// `request_user_input`'s questions.
    Questions,
    /// An MCP server's form, by its fields' types.
    Form(BTreeMap<String, String>),
}

impl Asked {
    /// The result for `answer`, and the reason it was denied with, for which Codex has no
    /// place beside it; `None` when the answer fits no option.
    pub(super) fn result(&self, answer: &RequestAnswer) -> Option<(Value, Option<String>)> {
        let said =
            |reason: &Option<String>| reason.clone().filter(|reason| !reason.trim().is_empty());
        match (&self.answers, answer) {
            (Answers::Options(options, _), RequestAnswer::Allow) => options
                .iter()
                .find(|(_, meaning, _)| *meaning == OptionMeaning::AllowOnce)
                .map(|(_, _, result)| (result.clone(), None)),
            (Answers::Options(options, denial), RequestAnswer::Option { id, reason }) => {
                let (_, meaning, result) = options.iter().find(|(option, ..)| option == id)?;
                let reason = said(reason).filter(|_| *meaning == OptionMeaning::DenyOnce);
                // Told what to do instead, it goes on: a Turn that was ended reads nothing.
                let result = if reason.is_some() { denial } else { result };
                Some((result.clone(), reason))
            }
            (Answers::Options(_, denial), RequestAnswer::Deny { reason }) => {
                Some((denial.clone(), said(reason)))
            }
            (Answers::Questions, RequestAnswer::Answers(answers)) => {
                let answers: BTreeMap<_, _> = answers
                    .iter()
                    .map(|(id, chosen)| (id, json!({ "answers": chosen })))
                    .collect();
                Some((json!({ "answers": answers }), None))
            }
            // Turned away: none of them has an answer.
            (Answers::Questions, RequestAnswer::Deny { reason }) => {
                Some((json!({ "answers": {} }), said(reason)))
            }
            (Answers::Form(fields), RequestAnswer::Answers(answers)) => {
                let content: serde_json::Map<_, _> = answers
                    .iter()
                    .filter_map(|(id, chosen)| {
                        let first = chosen.first()?;
                        let value = match fields.get(id).map(String::as_str) {
                            Some("array") => json!(chosen),
                            Some("boolean") => json!(first == "true"),
                            Some("integer") => first
                                .trim()
                                .parse::<i64>()
                                .map_or(json!(first), Value::from),
                            Some("number") => first
                                .trim()
                                .parse::<f64>()
                                .map_or(json!(first), Value::from),
                            _ => json!(first),
                        };
                        Some((id.clone(), value))
                    })
                    .collect();
                Some((json!({ "action": "accept", "content": content }), None))
            }
            (Answers::Form(_), RequestAnswer::Allow) => {
                Some((json!({ "action": "accept", "content": {} }), None))
            }
            (Answers::Form(_), RequestAnswer::Deny { reason }) => {
                Some((json!({ "action": "decline" }), said(reason)))
            }
            _ => None,
        }
    }
}

fn request(id: String, kind: RequestKind, options: Vec<RequestOption>, summary: String) -> Entry {
    let content = RequestContent {
        kind,
        options,
        blocking: true,
        state: RequestState::Waiting,
    };
    Entry {
        status: EntryStatus::Running,
        ..entry(id, EntryContent::Request(content), summary)
    }
}

fn option(id: &str, meaning: OptionMeaning, label: Option<&str>) -> RequestOption {
    RequestOption {
        id: id.to_owned(),
        meaning,
        label: label.map(str::to_owned),
        rule: None,
    }
}

/// The Request for one of Codex's own, or `None` for one this build does not carry.
pub(super) fn asked(method: &str, ask: Ask, rpc: Value, changes: Vec<ToolDiff>) -> Option<Asked> {
    // Codex's record has none of these, so their ids need only be new.
    let id = uuid::Uuid::now_v7().to_string();
    let (entry, answers) = match method {
        "item/commandExecution/requestApproval" => command(id, ask),
        "item/fileChange/requestApproval" => files(id, ask, changes),
        "item/permissions/requestApproval" => permissions(id, ask),
        "item/tool/requestUserInput" => (user_input(id, ask), Answers::Questions),
        "mcpServer/elicitation/request" => elicitation(id, ask)?,
        _ => return None,
    };
    Some(Asked {
        entry,
        rpc,
        answers,
    })
}

/// What a Request nothing here can carry wanted.
pub(super) fn unsupported(method: &str, params: &Value) -> Entry {
    let said = ["message", "title", "reason", "tool"]
        .iter()
        .find_map(|key| params[key].as_str());
    let summary = match said {
        Some(said) => summary_line(&format!("{method}: {said}")),
        None => summary_line(method),
    };
    let content = RequestContent {
        kind: RequestKind::Unknown,
        options: Vec::new(),
        blocking: false,
        state: RequestState::Unsupported,
    };
    Entry {
        status: EntryStatus::Unknown,
        ..entry(
            uuid::Uuid::now_v7().to_string(),
            EntryContent::Request(content),
            summary,
        )
    }
}

/// The options for the decisions Codex offers, in its order.
fn decisions(
    offered: Vec<Value>,
    describe: impl Fn(&str, &Value) -> (OptionMeaning, Option<String>, Option<AllowRule>),
) -> (Vec<RequestOption>, Answers) {
    let mut options: Vec<RequestOption> = Vec::new();
    let mut results = Vec::new();
    for decision in offered {
        let (name, detail) = match &decision {
            Value::String(name) => (name.clone(), Value::Null),
            Value::Object(object) => match object.iter().next() {
                Some((name, detail)) => (name.clone(), detail.clone()),
                None => continue,
            },
            _ => continue,
        };
        let (meaning, label, rule) = describe(&name, &detail);
        // Two rules for one host, one to allow it and one to block it.
        let id = if options.iter().any(|option| option.id == name) {
            format!("{name}-{}", options.len())
        } else {
            name
        };
        results.push((id.clone(), meaning, json!({ "decision": decision })));
        options.push(RequestOption {
            id,
            meaning,
            label,
            rule,
        });
    }
    let denial = json!({ "decision": "decline" });
    (options, Answers::Options(results, denial))
}

fn command(id: String, ask: Ask) -> (Entry, Answers) {
    let whole = script(ask.command.as_deref().unwrap_or_default());
    let network = ask.network_approval_context;
    let plain = network.is_none() && ask.additional_permissions.is_none();
    let mut offered = ask.available_decisions.unwrap_or_else(|| {
        let mut offered = vec![json!("accept")];
        if let Some(amendment) = &ask.proposed_execpolicy_amendment {
            offered.push(json!({
                "acceptWithExecpolicyAmendment": { "execpolicy_amendment": amendment }
            }));
        }
        offered.push(json!("cancel"));
        offered
    });
    // Codex takes these two for any command, though it names neither beside a rule.
    let has = |offered: &[Value], name: &str| offered.iter().any(|decision| decision == name);
    if plain && !has(&offered, "acceptForSession") {
        offered.insert(offered.len().min(1), json!("acceptForSession"));
    }
    if plain && !has(&offered, "decline") {
        let cancel = offered.iter().position(|decision| decision == "cancel");
        offered.insert(cancel.unwrap_or(offered.len()), json!("decline"));
    }
    let on_network = network.is_some();
    let (options, answers) = decisions(offered, |name, detail| match name {
        "accept" if on_network => (
            OptionMeaning::AllowOnce,
            Some("Yes, just this once".to_owned()),
            None,
        ),
        "accept" => (
            OptionMeaning::AllowOnce,
            Some("Yes, proceed".to_owned()),
            None,
        ),
        "acceptForSession" => (
            OptionMeaning::AllowAlways,
            Some(
                match (on_network, plain) {
                    (true, _) => "Yes, and allow this host for this conversation",
                    (_, true) => "Yes, and don't ask again for this command in this session",
                    _ => "Yes, and allow these permissions for this session",
                }
                .to_owned(),
            ),
            Some(AllowRule {
                text: match &network {
                    Some(network) => network.host.clone(),
                    None => whole.clone(),
                },
                reach: RuleReach::Conversation,
                in_terminal: false,
            }),
        ),
        "acceptWithExecpolicyAmendment" => {
            let prefix: Vec<String> = super::wire::read(detail["execpolicy_amendment"].clone());
            let prefix = prefix.join(" ");
            (
                OptionMeaning::AllowAlways,
                Some(format!(
                    "Yes, and don't ask again for commands that start with `{prefix}`"
                )),
                Some(everywhere(prefix)),
            )
        }
        "applyNetworkPolicyAmendment" => {
            let rule = &detail["network_policy_amendment"];
            let host = rule["host"].as_str().unwrap_or_default().to_owned();
            let (meaning, label) = if rule["action"] == "deny" {
                (
                    OptionMeaning::DenyAlways,
                    "No, and block this host in the future",
                )
            } else {
                (
                    OptionMeaning::AllowAlways,
                    "Yes, and allow this host in the future",
                )
            };
            (meaning, Some(label.to_owned()), Some(everywhere(host)))
        }
        "decline" => (
            OptionMeaning::DenyOnce,
            Some("No, continue without running it".to_owned()),
            None,
        ),
        "cancel" => (OptionMeaning::DenyOnce, Some(CANCEL.to_owned()), None),
        other => (OptionMeaning::Other, Some(other.to_owned()), None),
    });
    let title = match &network {
        Some(network) => format!("{}://{}", network.protocol, network.host),
        None => summary_line(&whole),
    };
    let input = match &ask.additional_permissions {
        Some(permissions) => format!("{whole}\n\n{}", items::pretty(permissions)),
        None => whole,
    };
    let kind = RequestKind::Permission {
        category: if on_network {
            ToolCategory::Fetch
        } else {
            ToolCategory::Run
        },
        tool: "Bash".to_owned(),
        title: title.clone(),
        reason: ask.reason,
        input,
        diffs: Vec::new(),
        call: ask.item_id.map(EntryId::new),
    };
    (request(id, kind, options, title), answers)
}

/// Codex's own words for ending the Turn there.
const CANCEL: &str = "No, and tell Codex what to do differently";

/// A rule Codex writes to its `rules/default.rules`.
fn everywhere(text: String) -> AllowRule {
    AllowRule {
        text,
        reach: RuleReach::Everywhere,
        in_terminal: true,
    }
}

fn files(id: String, ask: Ask, changes: Vec<ToolDiff>) -> (Entry, Answers) {
    let paths: Vec<&str> = changes.iter().map(|diff| diff.path.as_str()).collect();
    let paths = paths.join(", ");
    let offered = ["accept", "acceptForSession", "decline", "cancel"].map(Value::from);
    let (options, answers) = decisions(offered.into(), |name, _| match name {
        "accept" => (
            OptionMeaning::AllowOnce,
            Some("Yes, proceed".to_owned()),
            None,
        ),
        "acceptForSession" => (
            OptionMeaning::AllowAlways,
            Some("Yes, and don't ask again for these files".to_owned()),
            Some(AllowRule {
                text: paths.clone(),
                reach: RuleReach::Conversation,
                in_terminal: false,
            }),
        ),
        "cancel" => (OptionMeaning::DenyOnce, Some(CANCEL.to_owned()), None),
        _ => (OptionMeaning::DenyOnce, None, None),
    });
    let title = match (&ask.grant_root, paths.is_empty()) {
        (Some(root), true) => root.clone(),
        _ => paths.clone(),
    };
    let summary = summary_line(&format!("apply_patch {title}"));
    let kind = RequestKind::Permission {
        category: ToolCategory::Edit,
        tool: "apply_patch".to_owned(),
        title,
        reason: ask.reason,
        input: String::new(),
        diffs: changes,
        call: ask.item_id.map(EntryId::new),
    };
    (request(id, kind, options, summary), answers)
}

fn permissions(id: String, ask: Ask) -> (Entry, Answers) {
    let asked = items::pretty(&ask.permissions);
    let granted = |scope: &str| json!({ "permissions": ask.permissions, "scope": scope });
    let denial = json!({ "permissions": {} });
    let options = vec![
        option(
            "turn",
            OptionMeaning::AllowOnce,
            Some("Yes, grant these permissions for this turn"),
        ),
        RequestOption {
            rule: Some(AllowRule {
                text: asked.clone(),
                reach: RuleReach::Conversation,
                in_terminal: false,
            }),
            ..option(
                "session",
                OptionMeaning::AllowAlways,
                Some("Yes, grant these permissions for this session"),
            )
        },
        option(
            "deny",
            OptionMeaning::DenyOnce,
            Some("No, continue without permissions"),
        ),
    ];
    let answers = Answers::Options(
        vec![
            ("turn".into(), OptionMeaning::AllowOnce, granted("turn")),
            (
                "session".into(),
                OptionMeaning::AllowAlways,
                granted("session"),
            ),
            ("deny".into(), OptionMeaning::DenyOnce, denial.clone()),
        ],
        denial,
    );
    let title = summary_line(ask.reason.as_deref().unwrap_or("request_permissions"));
    let kind = RequestKind::Permission {
        category: ToolCategory::Other,
        tool: "request_permissions".to_owned(),
        title: title.clone(),
        reason: ask.reason,
        input: asked,
        diffs: Vec::new(),
        call: ask.item_id.map(EntryId::new),
    };
    (request(id, kind, options, title), answers)
}

fn user_input(id: String, ask: Ask) -> Entry {
    let questions: Vec<Question> = ask
        .questions
        .into_iter()
        .map(|question| {
            let options: Vec<QuestionOption> = question
                .options
                .unwrap_or_default()
                .into_iter()
                .map(|option| QuestionOption {
                    id: option.label.clone(),
                    label: option.label,
                    description: option.description,
                    preview: None,
                })
                .collect();
            Question {
                id: question.id,
                header: question.header.filter(|header| !header.is_empty()),
                text: question.question,
                multiple: false,
                own_words: question.is_other || options.is_empty(),
                options,
                format: QuestionFormat::Text,
                secret: question.is_secret,
                required: false,
            }
        })
        .collect();
    let summary = summary_line(questions.first().map_or("", |question| &question.text));
    let kind = RequestKind::Question {
        message: None,
        questions,
    };
    request(id, kind, Vec::new(), summary)
}

fn elicitation(id: String, ask: Ask) -> Option<(Entry, Answers)> {
    if ask.mode == "form" && ask.meta.approval_kind.as_deref() == Some("mcp_tool_call") {
        return Some(mcp_tool(id, ask));
    }
    let (message, fields) = match ask.mode.as_str() {
        "form" => (ask.message, ask.requested_schema),
        "url" => (format!("{}\n{}", ask.message, ask.url), Default::default()),
        _ => return None,
    };
    let mut types = BTreeMap::new();
    let mut questions = Vec::new();
    for (name, field) in fields.properties {
        let field: Field = super::wire::read(field);
        types.insert(name.clone(), field.kind.clone());
        questions.push(form_question(fields.required.contains(&name), name, field));
    }
    let summary = summary_line(&format!("{}: {message}", ask.server_name));
    let kind = RequestKind::Question {
        message: Some(message),
        questions,
    };
    Some((request(id, kind, Vec::new(), summary), Answers::Form(types)))
}

fn form_question(required: bool, name: String, field: Field) -> Question {
    let choices = |choices: Vec<Choice>| -> Vec<(String, String)> {
        choices
            .into_iter()
            .map(|choice| {
                let label = choice.title.unwrap_or_else(|| choice.value.clone());
                (choice.value, label)
            })
            .collect()
    };
    let multiple = field.kind == "array";
    // What may be chosen is the array's items', or the field's own.
    let source = match field.items {
        Some(items) if multiple => *items,
        _ => Field {
            title: None,
            description: None,
            items: None,
            ..field
        },
    };
    let options: Vec<(String, String)> = if source.kind == "boolean" {
        vec![
            ("true".to_owned(), "Yes".to_owned()),
            ("false".to_owned(), "No".to_owned()),
        ]
    } else if let Some(values) = source.values {
        let mut names = source.enum_names.unwrap_or_default().into_iter();
        values
            .into_iter()
            .map(|value| {
                let name = names.next().unwrap_or_else(|| value.clone());
                (value, name)
            })
            .collect()
    } else {
        choices(source.one_of.or(source.any_of).unwrap_or_default())
    };
    Question {
        id: name.clone(),
        header: field.title,
        text: field.description.unwrap_or(name),
        multiple,
        own_words: options.is_empty(),
        options: options
            .into_iter()
            .map(|(id, label)| QuestionOption {
                id,
                label,
                description: None,
                preview: None,
            })
            .collect(),
        format: match source.kind.as_str() {
            "integer" => QuestionFormat::Integer,
            "number" => QuestionFormat::Number,
            _ => QuestionFormat::Text,
        },
        secret: false,
        required,
    }
}

/// Codex asks whether an MCP server's tool may run in the form of a question from the server.
fn mcp_tool(id: String, ask: Ask) -> (Entry, Answers) {
    let accept = |persist: Option<&str>| match persist {
        Some(persist) => json!({ "action": "accept", "_meta": { "persist": persist } }),
        None => json!({ "action": "accept" }),
    };
    let lasts = |how: &str| match &ask.meta.persist {
        Value::String(one) => one == how,
        Value::Array(several) => several.iter().any(|one| one == how),
        _ => false,
    };
    let tool = ask
        .meta
        .tool_title
        .clone()
        .unwrap_or_else(|| ask.server_name.clone());
    let rule = |reach, in_terminal| {
        Some(AllowRule {
            text: format!("{}: {tool}", ask.server_name),
            reach,
            in_terminal,
        })
    };
    let mut options = vec![option("accept", OptionMeaning::AllowOnce, Some("Allow"))];
    let mut results = vec![("accept".to_owned(), OptionMeaning::AllowOnce, accept(None))];
    for (how, label, rule) in [
        (
            "session",
            "Allow for this session",
            rule(RuleReach::Conversation, false),
        ),
        ("always", "Always allow", rule(RuleReach::Everywhere, true)),
    ] {
        if lasts(how) {
            options.push(RequestOption {
                rule,
                ..option(how, OptionMeaning::AllowAlways, Some(label))
            });
            results.push((
                how.to_owned(),
                OptionMeaning::AllowAlways,
                accept(Some(how)),
            ));
        }
    }
    let denial = json!({ "action": "decline" });
    options.push(option("decline", OptionMeaning::DenyOnce, Some("Deny")));
    results.push((
        "decline".to_owned(),
        OptionMeaning::DenyOnce,
        denial.clone(),
    ));
    let title = summary_line(&ask.message);
    let kind = RequestKind::Permission {
        category: ToolCategory::Other,
        tool,
        title: title.clone(),
        reason: ask.meta.tool_description,
        input: ask
            .meta
            .tool_params
            .as_ref()
            .map(items::pretty)
            .unwrap_or_default(),
        diffs: Vec::new(),
        call: ask.item_id.map(EntryId::new),
    };
    (
        request(id, kind, options, title),
        Answers::Options(results, denial),
    )
}

/// Carries out the plan.
pub(super) const IMPLEMENT: &str = "implement";

/// The plan a Turn ended with, as something to be judged. It keeps its item's id.
pub(super) fn plan(mut plan: Entry) -> Entry {
    if let EntryContent::Answer { text } = plan.content {
        plan.content = EntryContent::Request(RequestContent {
            kind: RequestKind::PlanReview { plan: text },
            options: vec![
                option(
                    IMPLEMENT,
                    OptionMeaning::AllowOnce,
                    Some("Yes, implement this plan"),
                ),
                option(
                    "stay",
                    OptionMeaning::DenyOnce,
                    Some("No, stay in Plan mode"),
                ),
            ],
            blocking: false,
            state: RequestState::Waiting,
        });
    }
    plan
}

pub(super) fn is_plan(request: &Entry) -> bool {
    matches!(
        request.request(),
        Some(RequestContent {
            kind: RequestKind::PlanReview { .. },
            ..
        })
    )
}

/// The question in a message, which the Agent does not wait for. It keeps its item's id.
pub(super) fn async_question(id: &str, answer: &AnswerItem) -> Entry {
    let questions: Vec<Question> = answer
        .questions
        .iter()
        .flatten()
        .enumerate()
        .map(|(index, question)| Question {
            id: index.to_string(),
            header: None,
            text: question.title.clone(),
            options: question
                .options
                .iter()
                .map(|option| QuestionOption {
                    id: option.clone(),
                    label: option.clone(),
                    description: None,
                    preview: None,
                })
                .collect(),
            multiple: false,
            own_words: true,
            format: QuestionFormat::Text,
            secret: false,
            required: false,
        })
        .collect();
    let content = RequestContent {
        kind: RequestKind::Question {
            message: None,
            questions,
        },
        options: Vec::new(),
        blocking: false,
        state: RequestState::Waiting,
    };
    entry(
        id,
        EntryContent::Request(content),
        summary_line(&answer.text),
    )
}

const REPLY: (&str, &str) = (
    "<send_user_message_question_reply>",
    "</send_user_message_question_reply>",
);

/// The message that answers `question`, in the form Codex's own apps give it.
pub(super) fn question_reply(
    question: &Entry,
    answers: &BTreeMap<String, Vec<String>>,
) -> Option<String> {
    let Some(RequestContent {
        kind: RequestKind::Question { questions, .. },
        ..
    }) = question.request()
    else {
        return None;
    };
    let replies: Vec<Value> = questions
        .iter()
        .enumerate()
        .filter_map(|(index, asked)| {
            let answer = answers.get(&asked.id).filter(|answer| !answer.is_empty())?;
            let item = json!(["request_user_input_async", question.id.as_str(), index]);
            let text = condr_core::chat::cut_text(&asked.text, 512).replace(['\n', '\r'], " ");
            Some(json!({
                "answer": answer.join(", "),
                "question": text,
                "questionItemId": item.to_string(),
            }))
        })
        .collect();
    (!replies.is_empty()).then(|| format!("{}\n{}\n{}", REPLY.0, json!(replies), REPLY.1))
}

/// The questions a message of that form answers, by their Entries, and the answers.
pub(super) fn question_replies(
    summary: &str,
    parts: &[MessagePart],
) -> Option<Vec<(EntryId, String)>> {
    if !summary.starts_with(REPLY.0) {
        return None;
    }
    let [MessagePart::Text(text)] = parts else {
        return None;
    };
    let replies = text.trim().strip_prefix(REPLY.0)?.strip_suffix(REPLY.1)?;
    let mut answers: Vec<(EntryId, String)> = Vec::new();
    for reply in serde_json::from_str::<Vec<Value>>(replies).ok()? {
        let item: Value = serde_json::from_str(reply["questionItemId"].as_str()?).ok()?;
        let id = EntryId::new(item[1].as_str()?);
        let answer = reply["answer"].as_str()?;
        match answers.iter_mut().find(|(known, _)| *known == id) {
            Some((_, all)) => all.push_str(&format!(", {answer}")),
            None => answers.push((id, answer.to_owned())),
        }
    }
    Some(answers)
}
