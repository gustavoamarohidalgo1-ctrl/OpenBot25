use crate::failure::Failure;
use crate::schema::{integer, text};
use serde_json::{Map, Value, json};

const SECRET_WORDS: [&str; 5] = ["secret", "token", "password", "passphrase", "credential"];

pub struct Command {
    pub method: &'static str,
    pub params: Value,
}

pub enum Question {
    Approval {
        id: String,
        requirement: Value,
        choices: Vec<Value>,
        subject: Value,
    },
    UserInput {
        id: String,
        questions: Vec<Value>,
    },
}

impl Question {
    pub fn approval(params: &Value) -> Result<Self, Failure> {
        read_approval(params).ok_or_else(Failure::invalid_protocol)
    }

    pub fn user_input(params: &Value) -> Result<Self, Failure> {
        read_user_input(params).ok_or_else(Failure::invalid_protocol)
    }

    pub fn key(&self) -> String {
        match self {
            Question::Approval {
                id, requirement, ..
            } => {
                let index = requirement.get("sourceIndex").and_then(integer);
                format!("{}{}", approval_prefix(id), index.unwrap_or(0))
            }
            Question::UserInput { id, .. } => user_input_key(id),
        }
    }

    pub fn method(&self) -> &'static str {
        match self {
            Question::Approval { .. } => "item/commandExecution/requestApproval",
            Question::UserInput { .. } => "item/tool/requestUserInput",
        }
    }

    pub fn params(&self) -> Value {
        match self {
            Question::Approval { subject, .. } => json!({
                "command": subject.get("command"),
                "reason": text(subject, "path").or_else(|| text(subject, "kind")),
            }),
            Question::UserInput { questions, .. } => json!({
                "questions": questions.iter().map(shown_question).collect::<Vec<Value>>(),
            }),
        }
    }

    pub fn answer(&self, session_id: &str, result: &Value) -> Option<Command> {
        Some(match self {
            Question::Approval {
                id,
                requirement,
                choices,
                ..
            } => Command {
                method: "approval/decide",
                params: json!({
                    "sessionId": session_id,
                    "approvalId": id,
                    "requirementId": requirement,
                    "choiceId": chosen(choices, result)?,
                }),
            },
            Question::UserInput { id, questions } => Command {
                method: "userInput/answer",
                params: json!({
                    "sessionId": session_id,
                    "userInputId": id,
                    "answers": questions
                        .iter()
                        .map(|question| answered(question, result))
                        .collect::<Vec<Value>>(),
                }),
            },
        })
    }
}

pub fn approval_prefix(id: &str) -> String {
    format!("{id}:")
}

pub fn user_input_key(id: &str) -> String {
    format!("input:{id}")
}

fn picked(value: &Value, required: &[&str], optional: &[&str]) -> Option<Map<String, Value>> {
    let mut out = Map::new();
    for key in required {
        out.insert(key.to_string(), Value::from(text(value, key)?));
    }
    for key in optional {
        if let Some(field) = value.get(key) {
            out.insert(key.to_string(), Value::from(field.as_str()?));
        }
    }
    Some(out)
}

fn read_approval(params: &Value) -> Option<Question> {
    let requirement = params.get("currentRequirementId")?;
    let source_index = requirement
        .get("sourceIndex")
        .filter(|index| integer(index).is_some())?;
    let choices = params.get("availableChoices")?.as_array()?;
    Some(Question::Approval {
        id: text(params, "approvalId")?.to_owned(),
        requirement: json!({
            "approvalId": text(requirement, "approvalId")?,
            "sourceIndex": source_index,
        }),
        choices: choices
            .iter()
            .map(|choice| picked(choice, &["choiceId", "decision", "scope"], &[]))
            .map(|choice| choice.map(Value::Object))
            .collect::<Option<Vec<Value>>>()?,
        subject: Value::Object(picked(
            params.get("subject")?,
            &["kind"],
            &["command", "path"],
        )?),
    })
}

fn read_user_input(params: &Value) -> Option<Question> {
    let questions = params.get("questions")?.as_array()?;
    Some(Question::UserInput {
        id: text(params, "userInputId")?.to_owned(),
        questions: questions
            .iter()
            .map(read_question)
            .collect::<Option<Vec<Value>>>()?,
    })
}

fn read_question(question: &Value) -> Option<Value> {
    let mode = text(question.get("selection")?, "mode")
        .filter(|mode| matches!(*mode, "single" | "multiple"))?;
    let options = question
        .get("options")?
        .as_array()?
        .iter()
        .map(|option| picked(option, &["label"], &["description"]).map(Value::Object))
        .collect::<Option<Vec<Value>>>()?;
    let mut out = picked(question, &["id", "header", "question"], &[])?;
    out.insert("options".to_string(), Value::Array(options));
    out.insert("selection".to_string(), json!({ "mode": mode }));
    Some(Value::Object(out))
}

fn shown_question(question: &Value) -> Value {
    let described = ["id", "header", "question"]
        .map(|key| text(question, key).unwrap_or_default())
        .join(" ");
    let mut shown = question.clone();
    shown["isOther"] = Value::Bool(true);
    shown["isSecret"] = Value::Bool(names_secret(&described));
    shown
}

fn names_secret(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    SECRET_WORDS.iter().any(|word| text.contains(word))
        || text.match_indices("api").any(|(at, word)| {
            let rest = &text[at + word.len()..];
            rest.strip_prefix(['_', '-'])
                .unwrap_or(rest)
                .starts_with("key")
        })
}

fn chosen<'a>(choices: &'a [Value], result: &Value) -> Option<&'a str> {
    let first = |decision: &str, scope: Option<&str>| {
        choices.iter().find(|choice| {
            text(choice, "decision") == Some(decision)
                && (scope.is_none() || text(choice, "scope") == scope)
        })
    };
    let choice = if matches!(text(result, "decision"), Some("accept" | "approved")) {
        first("approved", Some("once"))
    } else {
        first("denied", None).or_else(|| first("abort", None))
    };
    text(choice?, "choiceId")
}

fn answered(question: &Value, result: &Value) -> Value {
    let id = text(question, "id").unwrap_or_default();
    let given: Vec<&str> = result
        .get("answers")
        .and_then(|answers| answers.get(id)?.get("answers")?.as_array())
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    let options = question.get("options").and_then(Value::as_array);
    let labels: Vec<&str> = options
        .into_iter()
        .flatten()
        .filter_map(|option| text(option, "label"))
        .collect();
    let (selected, written): (Vec<&str>, Vec<&str>) = given
        .into_iter()
        .partition(|answer| labels.contains(answer));
    let mut answer = json!({ "questionId": id });
    let single = question
        .get("selection")
        .is_some_and(|selection| text(selection, "mode") == Some("single"));
    if let Some(first) = selected.first() {
        if single {
            answer["selectedLabel"] = Value::from(*first);
        } else {
            answer["selectedLabels"] = json!(selected);
        }
    }
    let written = written.join("\n");
    if !written.is_empty() {
        let field = if selected.is_empty() {
            "freeText"
        } else {
            "note"
        };
        answer[field] = Value::from(written);
    }
    answer
}
