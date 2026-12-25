//! A form by its JSON Schema, as MCP and ACP ask with one: its questions, and the answers in
//! the types it wants (ADR 0115).

use super::entries::text;
use condr_core::chat::{Question, QuestionFormat, QuestionOption};
use serde_json::Value;

/// One field of a form, whose schema is flat.
pub(super) fn question(name: &str, property: &Value, schema: &Value) -> Question {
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
    let title = property["title"].as_str();
    let description = property["description"].as_str();
    Question {
        id: name.to_owned(),
        // Alone, it is the question.
        header: description.and(title).map(str::to_owned),
        text: description.or(title).unwrap_or(name).to_owned(),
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
pub(super) fn typed(property: &Value, values: &[String]) -> Option<Value> {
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
