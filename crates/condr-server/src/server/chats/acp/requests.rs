//! What an Agent asks over ACP, as the Chat's Requests, and the answers as it takes them
//! (ADR 0115).

use crate::server::chats::entries::{Place, now, text};
use crate::server::chats::forms::{question, typed};
use condr_core::chat::{
    Entry, EntryContent, EntryStatus, OptionMeaning, Question, QuestionFormat, QuestionOption,
    RequestAnswer, RequestContent, RequestKind, RequestOption, RequestState, summary_line,
};
use serde_json::{Map, Value, json};

/// What stands for an answer that is in the notes beside it.
const OTHER: &str = "Other";
/// The two answers to a plan.
const APPROVED: &str = "approved";
const CANCELLED: &str = "cancelled";

/// A Request that waits, and how each answer to it reads on the wire.
pub(super) struct Asked {
    pub entry: Entry,
    /// The JSON-RPC request's id.
    pub rpc: Value,
    answers: Answers,
}

enum Answers {
    /// One of the Agent's options, by its id.
    Options,
    /// A form's fields, by its schema, and how the field for one's own words ends.
    Form(Value, Option<&'static str>),
    /// An extension's questions, by their texts.
    Questions,
    Plan,
}

impl Asked {
    fn new(
        place: &Place,
        id: String,
        rpc: Value,
        kind: RequestKind,
        options: Vec<RequestOption>,
        answers: Answers,
    ) -> Self {
        let summary = summary_line(match &kind {
            RequestKind::Permission { title, .. } => title,
            RequestKind::Question {
                message: Some(message),
                ..
            } => message,
            RequestKind::Question { questions, .. } => {
                questions.first().map_or("", |question| &question.text)
            }
            RequestKind::PlanReview { plan } => plan,
            RequestKind::Unknown => "",
        });
        let content = RequestContent {
            kind,
            options,
            blocking: true,
            state: RequestState::Waiting,
        };
        let entry = Entry {
            status: EntryStatus::Running,
            ended_at: None,
            ..place.entry(id, summary, EntryContent::Request(content))
        };
        Self {
            entry,
            rpc,
            answers,
        }
    }

    /// `session/request_permission` for the tool call `call`, whose Entry is there.
    pub(super) fn permission(
        place: &Place,
        id: String,
        rpc: Value,
        call: &Entry,
        options: &Value,
    ) -> Option<Self> {
        let EntryContent::Tool(tool) = &call.content else {
            return None;
        };
        // A call told of only here may say what it does in its content alone.
        let input = match tool.input.is_empty() && tool.diffs.is_empty() {
            true => &tool.output,
            false => &tool.input,
        };
        let kind = RequestKind::Permission {
            category: tool.category,
            tool: tool.name.clone(),
            title: tool.title.clone(),
            reason: None,
            input: input.clone(),
            diffs: tool.diffs.clone(),
            call: Some(call.id.clone()),
        };
        let options = options.as_array().into_iter().flatten();
        let options = options.map(|option| RequestOption {
            id: text(option, "optionId").to_owned(),
            meaning: match text(option, "kind") {
                "allow_once" => OptionMeaning::AllowOnce,
                "allow_always" => OptionMeaning::AllowAlways,
                "reject_once" => OptionMeaning::DenyOnce,
                "reject_always" => OptionMeaning::DenyAlways,
                _ => OptionMeaning::Other,
            },
            label: option["name"].as_str().map(str::to_owned),
            // ACP does not say what an option for good would add.
            rule: None,
        });
        Some(Self::new(
            place,
            id,
            rpc,
            kind,
            options.collect(),
            Answers::Options,
        ))
    }

    /// `elicitation/create` with a form.
    pub(super) fn form(
        place: &Place,
        id: String,
        rpc: Value,
        params: &Value,
        own_words: Option<&'static str>,
    ) -> Self {
        let schema = &params["requestedSchema"];
        let fields = &schema["properties"];
        // The question a field for one's own words stands beside.
        let beside = |name: &str| {
            let question = name.strip_suffix(own_words?)?;
            fields.get(question).map(|_| question.to_owned())
        };
        let mut questions = Vec::new();
        for (name, field) in fields.as_object().into_iter().flatten() {
            if beside(name).is_none() {
                let mut question = question(name, field, schema);
                question.own_words |=
                    own_words.is_some_and(|own| fields.get(format!("{name}{own}")).is_some());
                questions.push(question);
            }
        }
        let message = text(params, "message");
        let mut message = (!message.is_empty()).then(|| message.to_owned());
        // A lone field with no more than a name has its question there.
        if let [question] = &mut questions[..]
            && question.text == question.id
            && let Some(message) = message.take()
        {
            question.text = message;
        }
        let kind = RequestKind::Question { message, questions };
        Self::new(
            place,
            id,
            rpc,
            kind,
            Vec::new(),
            Answers::Form(schema.clone(), own_words),
        )
    }

    /// The questions of [`condr_core::AcpExtensions::question`].
    pub(super) fn questions(place: &Place, id: String, rpc: Value, params: &Value) -> Self {
        let some = |value: &Value, key: &str| {
            let text = text(value, key);
            (!text.is_empty()).then(|| text.to_owned())
        };
        let questions = params["questions"].as_array().into_iter().flatten();
        let questions = questions.map(|question| Question {
            // It has no other id.
            id: text(question, "question").to_owned(),
            header: None,
            text: text(question, "question").to_owned(),
            options: question["options"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|option| QuestionOption {
                    id: text(option, "label").to_owned(),
                    label: text(option, "label").to_owned(),
                    description: some(option, "description"),
                    preview: some(option, "preview"),
                })
                .collect(),
            multiple: question["multiSelect"] == true,
            own_words: true,
            format: QuestionFormat::Text,
            secret: false,
            required: false,
        });
        let kind = RequestKind::Question {
            message: None,
            questions: questions.collect(),
        };
        Self::new(place, id, rpc, kind, Vec::new(), Answers::Questions)
    }

    /// The plan of [`condr_core::AcpExtensions::plan`].
    pub(super) fn plan(place: &Place, id: String, rpc: Value, params: &Value) -> Self {
        let plan = text(params, "planContent").to_owned();
        let option = |id: &str, meaning| RequestOption {
            id: id.to_owned(),
            meaning,
            label: None,
            rule: None,
        };
        let options = vec![
            option(APPROVED, OptionMeaning::AllowOnce),
            option(CANCELLED, OptionMeaning::DenyOnce),
        ];
        Self::new(
            place,
            id,
            rpc,
            RequestKind::PlanReview { plan },
            options,
            Answers::Plan,
        )
    }

    /// The result for `answer`, and the reason it was denied with where ACP has no place for
    /// one. An answer that fits nothing denies.
    pub(super) fn result(&self, answer: &RequestAnswer) -> (Value, Option<String>) {
        let reason = match answer {
            RequestAnswer::Deny { reason } | RequestAnswer::Option { reason, .. } => reason.clone(),
            _ => None,
        };
        let reason = reason.filter(|reason| !reason.trim().is_empty());
        match &self.answers {
            Answers::Options => {
                let options = self.entry.request().map_or(&[][..], |r| &r.options);
                let first = |meaning| options.iter().find(|option| option.meaning == meaning);
                let chosen = match answer {
                    RequestAnswer::Allow => first(OptionMeaning::AllowOnce),
                    RequestAnswer::Option { id, .. } => options.iter().find(|o| o.id == *id),
                    _ => first(OptionMeaning::DenyOnce),
                };
                let outcome = match chosen {
                    Some(option) => json!({ "outcome": "selected", "optionId": option.id }),
                    None => json!({ "outcome": CANCELLED }),
                };
                let denied = chosen.is_none_or(|option| !option.meaning.allows());
                (json!({ "outcome": outcome }), reason.filter(|_| denied))
            }
            Answers::Form(schema, own_words) => match answer {
                RequestAnswer::Answers(answers) => {
                    let content = self.filled(schema, *own_words, answers);
                    (json!({ "action": "accept", "content": content }), None)
                }
                RequestAnswer::Allow => (json!({ "action": "accept", "content": {} }), None),
                _ => (json!({ "action": "decline" }), reason),
            },
            Answers::Questions => match answer {
                RequestAnswer::Answers(answers) => {
                    let mut chosen = Map::new();
                    let mut notes = Map::new();
                    for (id, values) in answers {
                        let (mut picked, own) = self.sorted(id, values);
                        if let Some(own) = own {
                            if picked.is_empty() {
                                picked.push(OTHER.to_owned());
                            }
                            notes.insert(id.clone(), json!({ "notes": own }));
                        }
                        if !picked.is_empty() {
                            chosen.insert(id.clone(), picked.into());
                        }
                    }
                    let mut result = json!({ "outcome": "accepted", "answers": chosen });
                    if !notes.is_empty() {
                        result["annotations"] = notes.into();
                    }
                    (result, None)
                }
                _ => (json!({ "outcome": CANCELLED }), reason),
            },
            Answers::Plan => {
                let approved = match answer {
                    RequestAnswer::Allow => true,
                    RequestAnswer::Option { id, .. } => id == APPROVED,
                    _ => false,
                };
                let result = match reason {
                    _ if approved => json!({ "outcome": APPROVED }),
                    Some(reason) => json!({ "outcome": CANCELLED, "feedback": reason }),
                    None => json!({ "outcome": CANCELLED }),
                };
                (result, None)
            }
        }
    }

    /// The result once nobody can answer any more.
    pub(super) fn cancelled(&self) -> Value {
        match &self.answers {
            Answers::Options => json!({ "outcome": { "outcome": CANCELLED } }),
            Answers::Form(..) => json!({ "action": "cancel" }),
            Answers::Questions | Answers::Plan => json!({ "outcome": CANCELLED }),
        }
    }

    /// The options among `values`, and the first that is none, one's own words.
    fn sorted(&self, id: &str, values: &[String]) -> (Vec<String>, Option<String>) {
        let options = match self.entry.request().map(|request| &request.kind) {
            Some(RequestKind::Question { questions, .. }) => {
                let question = questions.iter().find(|question| question.id == id);
                question.map_or(&[][..], |question| &question.options)
            }
            _ => &[],
        };
        let values = values.iter().filter(|value| !value.is_empty()).cloned();
        let (picked, own): (Vec<_>, Vec<_>) =
            values.partition(|value| options.iter().any(|option| option.id == *value));
        (picked, own.into_iter().next())
    }

    fn filled<'a>(
        &self,
        schema: &Value,
        own_words: Option<&str>,
        answers: impl IntoIterator<Item = (&'a String, &'a Vec<String>)>,
    ) -> Map<String, Value> {
        let mut content = Map::new();
        for (name, values) in answers {
            let fields = &schema["properties"];
            let own_field = own_words.map(|own| format!("{name}{own}"));
            let own_field = own_field.filter(|own| fields.get(own).is_some());
            let mut values = values.clone();
            if let Some(field) = own_field {
                let (picked, own) = self.sorted(name, &values);
                if let Some(own) = own {
                    content.insert(field, own.into());
                }
                values = picked;
            }
            if let Some(value) = typed(&fields[name], &values).filter(|_| !values.is_empty()) {
                content.insert(name.clone(), value);
            }
        }
        content
    }

    pub(super) fn withdrawn(self) -> Entry {
        let mut entry = self.entry;
        entry.status = EntryStatus::Interrupted;
        entry.ended_at = Some(now());
        if let EntryContent::Request(request) = &mut entry.content {
            request.state = RequestState::Withdrawn;
        }
        entry
    }
}

/// What a request nothing here can carry wanted.
pub(super) fn unsupported(place: &Place, id: String, method: &str, params: &Value) -> Entry {
    let said = ["message", "title", "description"]
        .iter()
        .find_map(|key| params[*key].as_str());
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
        ..place.entry(id, summary, EntryContent::Request(content))
    }
}
