//! What an answer to a Request may be, and what a Request says of itself in a line
//! (ADR 0115).

use condr_core::chat::{
    Entry, OptionMeaning, Question, QuestionFormat, RequestAnswer, RequestContent, RequestKind,
    RequestOutcome, ToolCategory, summary_line,
};
use condr_core::protocol::{Failure, kind};
use std::collections::BTreeMap;

pub(super) fn unknown() -> Failure {
    Failure::new(kind::REQUEST_NOT_FOUND, "the Chat has no such Request")
}

/// What its Agent waits for, as a terminal's hook writes it: `Bash: cargo test` (ADR 0024).
pub(super) fn detail(entry: &Entry) -> String {
    let Some(request) = entry.request() else {
        return entry.summary.clone();
    };
    let line = match &request.kind {
        RequestKind::Permission {
            category,
            tool,
            title,
            input,
            ..
        } => {
            let input = summary_line(input);
            let title = summary_line(title);
            // Only a command's input reads as one; any other's is its arguments as data.
            let what = match category {
                ToolCategory::Run if !input.is_empty() => input,
                _ if !title.is_empty() => title,
                _ => input,
            };
            if what.is_empty() {
                tool.clone()
            } else {
                format!("{tool}: {what}")
            }
        }
        RequestKind::Question { message, questions } => {
            let first = questions.first().map(|question| question.text.as_str());
            summary_line(first.or(message.as_deref()).unwrap_or_default())
        }
        RequestKind::PlanReview { plan } => summary_line(plan),
        RequestKind::Unknown => String::new(),
    };
    if line.is_empty() {
        entry.summary.clone()
    } else {
        line
    }
}

fn invalid(message: impl Into<String>) -> Failure {
    Failure::new(kind::INVALID, message)
}

/// Whether `answer` answers `request`: what comes of it, and the choice in plain words, a
/// secret left out.
pub(super) fn check(
    request: &RequestContent,
    answer: &RequestAnswer,
) -> Result<(RequestOutcome, String), Failure> {
    let is_plan = matches!(request.kind, RequestKind::PlanReview { .. });
    match (&request.kind, answer) {
        (RequestKind::Unknown, _) => Err(invalid("a newer Condr is needed to answer this")),
        (RequestKind::Question { questions, .. }, RequestAnswer::Answers(answers)) => {
            Ok((RequestOutcome::Answered, answered(questions, answers)?))
        }
        (_, RequestAnswer::Deny { reason }) => {
            let reason = reason.clone().unwrap_or_default();
            // Comments send a plan back to be worked on, which denies nothing.
            let outcome = if is_plan && !reason.is_empty() {
                RequestOutcome::Answered
            } else {
                RequestOutcome::Denied
            };
            Ok((outcome, reason))
        }
        (RequestKind::Question { .. }, _) => Err(invalid(
            "a question takes an answer to each of its questions",
        )),
        (_, RequestAnswer::Answers(_)) => Err(invalid("it is allowed or denied")),
        (_, RequestAnswer::Allow) => {
            let mut meanings = request.options.iter().map(|option| option.meaning);
            if meanings.any(|meaning| meaning == OptionMeaning::AllowOnce) {
                Ok((RequestOutcome::Allowed, String::new()))
            } else {
                Err(invalid("none of its options allows it once; choose one"))
            }
        }
        (_, RequestAnswer::Option { id, reason }) => {
            let Some(option) = request.options.iter().find(|option| option.id == *id) else {
                let known: Vec<&str> = request.options.iter().map(|o| o.id.as_str()).collect();
                return Err(invalid(format!(
                    "no option {id}; it has {}",
                    known.join(", ")
                )));
            };
            let outcome = match option.meaning {
                OptionMeaning::AllowOnce | OptionMeaning::AllowWithEdits => RequestOutcome::Allowed,
                OptionMeaning::AllowAlways => RequestOutcome::AlwaysAllowed,
                OptionMeaning::DenyOnce | OptionMeaning::DenyAlways => RequestOutcome::Denied,
                OptionMeaning::Other => RequestOutcome::Answered,
            };
            let label = option.label.clone().unwrap_or_default();
            Ok((outcome, reason.clone().unwrap_or(label)))
        }
    }
}

fn answered(
    questions: &[Question],
    answers: &BTreeMap<String, Vec<String>>,
) -> Result<String, Failure> {
    if let Some(id) = answers
        .keys()
        .find(|id| !questions.iter().any(|q| q.id == **id))
    {
        return Err(invalid(format!("it asks no question {id}")));
    }
    let mut said = Vec::new();
    for question in questions {
        let given = answers.get(&question.id).map_or(&[][..], Vec::as_slice);
        // Never the answer itself in what is refused: it may be a secret.
        let refuse = |why: &str| Err(invalid(format!("question {}: {why}", question.id)));
        if given.iter().all(String::is_empty) {
            if question.required {
                return refuse("needs an answer");
            }
            continue;
        }
        if given.len() > 1 && !question.multiple {
            return refuse("takes one answer");
        }
        for value in given {
            if let Some(option) = question.options.iter().find(|option| option.id == *value) {
                if !question.secret {
                    said.push(option.label.clone());
                }
                continue;
            }
            if !question.own_words {
                return refuse("takes one of its options, by id");
            }
            let reads = match question.format {
                QuestionFormat::Text => true,
                QuestionFormat::Number => value.trim().parse::<f64>().is_ok(),
                QuestionFormat::Integer => value.trim().parse::<i64>().is_ok(),
            };
            if !reads {
                return refuse("takes a number");
            }
            if !question.secret {
                said.push(value.clone());
            }
        }
    }
    Ok(said.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use condr_core::chat::{QuestionOption, RequestState};

    fn question(id: &str, secret: bool) -> Question {
        Question {
            id: id.into(),
            header: None,
            text: "Which?".into(),
            options: vec![QuestionOption {
                id: "a".into(),
                label: "The first".into(),
                description: None,
                preview: None,
            }],
            multiple: false,
            own_words: secret,
            format: QuestionFormat::Text,
            secret,
            required: true,
        }
    }

    fn asked(questions: Vec<Question>) -> RequestContent {
        RequestContent {
            kind: RequestKind::Question {
                message: None,
                questions,
            },
            options: Vec::new(),
            blocking: true,
            state: RequestState::Waiting,
        }
    }

    fn answers(given: &[(&str, &[&str])]) -> RequestAnswer {
        let given = given.iter().map(|(id, values)| {
            let values = values.iter().map(|value| (*value).to_owned()).collect();
            ((*id).to_owned(), values)
        });
        RequestAnswer::Answers(given.collect())
    }

    #[test]
    fn a_secret_answer_is_said_nowhere() {
        let request = asked(vec![question("q", false), question("token", true)]);
        let given = answers(&[("q", &["a"]), ("token", &["hunter2"])]);
        let (outcome, text) = check(&request, &given).unwrap();
        assert_eq!(
            (outcome, text.as_str()),
            (RequestOutcome::Answered, "The first")
        );
        // Nor in what refuses it.
        let twice = answers(&[("q", &["a"]), ("token", &["hunter2", "hunter3"])]);
        assert!(
            !check(&request, &twice)
                .unwrap_err()
                .message
                .contains("hunter")
        );
    }

    #[test]
    fn an_answer_that_fits_no_question_is_refused() {
        let request = asked(vec![question("q", false)]);
        for wrong in [
            answers(&[]),
            answers(&[("q", &["b"])]),
            answers(&[("q", &["a"]), ("r", &["a"])]),
            RequestAnswer::Allow,
        ] {
            assert_eq!(check(&request, &wrong).unwrap_err().kind, kind::INVALID);
        }
    }
}
