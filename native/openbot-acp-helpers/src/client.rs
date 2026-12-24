use serde_json::{Map, Value};

fn flag(value: &Value, key: &str) -> bool {
    value.get(key) == Some(&Value::Bool(true))
}

fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn leading_thought_items(input: &Value) -> Result<Value, String> {
    let item = input
        .get("item")
        .and_then(Value::as_object)
        .cloned()
        .ok_or_else(|| "invalidRequest".to_string())?;
    let item_type = item.get("type").and_then(Value::as_str).unwrap_or("");
    let phase = item.get("phase").and_then(Value::as_str).unwrap_or("");
    let item_text = item.get("text").and_then(Value::as_str).unwrap_or("");
    let thought = input.get("thought").and_then(Value::as_str);
    let answer = input.get("answer").and_then(Value::as_str);
    let split = item_type == "agentMessage"
        && phase == "final_answer"
        && !item_text.is_empty()
        && thought.is_some();
    if !split {
        return Ok(Value::Array(vec![Value::Object(item)]));
    }
    let mut items: Vec<Value> = Vec::new();
    if let Some(thought_text) = thought.filter(|value| !value.is_empty()) {
        let mut thought_item = Map::new();
        match item.get("id") {
            Some(Value::String(id)) => {
                thought_item.insert("id".to_string(), Value::String(format!("{id}:thought")));
            }
            Some(Value::Null) => {
                thought_item.insert("id".to_string(), Value::String("null:thought".to_string()));
            }
            Some(other) => {
                let rendered = match other {
                    Value::Bool(flag) => flag.to_string(),
                    Value::Number(number) => number.to_string(),
                    _ => String::new(),
                };
                thought_item.insert(
                    "id".to_string(),
                    Value::String(format!("{rendered}:thought")),
                );
            }
            None => {}
        }
        thought_item.insert(
            "type".to_string(),
            Value::String("agentMessage".to_string()),
        );
        thought_item.insert("phase".to_string(), Value::String("commentary".to_string()));
        thought_item.insert("text".to_string(), Value::String(thought_text.to_string()));
        items.push(Value::Object(thought_item));
    }
    if let Some(answer_text) = answer.filter(|value| !value.is_empty()) {
        let mut answer_item = item;
        answer_item.insert("text".to_string(), Value::String(answer_text.to_string()));
        items.push(Value::Object(answer_item));
    }
    Ok(Value::Array(items))
}

fn normalize_questions(input: &Value) -> Result<Value, String> {
    let questions = input
        .get("questions")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut out = Vec::with_capacity(questions.len());
    for (index, question) in questions.iter().enumerate() {
        let mut item = question.as_object().cloned().unwrap_or_default();
        let text = item
            .get("question")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        item.insert("id".to_string(), Value::String(format!("question-{index}")));
        item.insert("question".to_string(), Value::String(text));
        out.push(Value::Object(item));
    }
    Ok(Value::Array(out))
}

fn user_input_answers(input: &Value) -> Result<Value, String> {
    let asked = input
        .get("asked")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let answers = input
        .get("result")
        .and_then(Value::as_object)
        .and_then(|result| result.get("answers"))
        .and_then(Value::as_object);
    let mut out = Map::new();
    for question in asked {
        let Some(id) = question.get("id").and_then(Value::as_str) else {
            continue;
        };
        let values: Vec<Value> = answers
            .and_then(|record| record.get(id))
            .and_then(|entry| entry.get("answers"))
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|text| Value::String(text.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        out.insert(id.to_string(), Value::Array(values));
    }
    Ok(Value::Object(out))
}

fn mcp_elicitation_server_calls(input: &Value) -> Result<Value, String> {
    let session_id = text(input, "sessionId");
    let server_name = text(input, "serverName");
    let turn_present = flag(input, "turnPresent");
    let mut calls: Vec<Value> = Vec::new();
    if let (Some(session_id), Some(server_name)) = (session_id, server_name)
        && turn_present
    {
        let prefix = format!("{server_name}__");
        if let Some(items) = input.get("toolItems").and_then(Value::as_array) {
            for entry in items {
                let Some(pair) = entry.as_array() else {
                    continue;
                };
                let Some(id) = pair.first().and_then(Value::as_str) else {
                    continue;
                };
                let Some(name) = pair.get(1).and_then(Value::as_str) else {
                    continue;
                };
                if name.starts_with(&prefix) {
                    let key = Value::Array(vec![
                        Value::String(session_id.to_string()),
                        Value::String(id.to_string()),
                    ])
                    .to_string();
                    calls.push(Value::String(key));
                }
            }
        }
    }
    if calls.len() == 1 {
        Ok(Value::Array(calls))
    } else {
        Ok(Value::Array(Vec::new()))
    }
}

fn create_elicitation_questions(input: &Value) -> Result<Value, String> {
    let params = input.get("params").and_then(Value::as_object);
    let fields = input
        .get("fields")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let choices: Vec<String> = fields
        .iter()
        .filter(|field| {
            field
                .get("options")
                .and_then(Value::as_array)
                .is_some_and(|options| !options.is_empty())
        })
        .filter_map(|field| field.get("id").and_then(Value::as_str))
        .map(str::to_string)
        .collect();
    let required: Vec<String> = params
        .and_then(|record| record.get("requestedSchema"))
        .and_then(Value::as_object)
        .and_then(|schema| schema.get("required"))
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let mut questions: Vec<Value> = fields
        .iter()
        .filter(|field| {
            let id = field.get("id").and_then(Value::as_str).unwrap_or("");
            if required.iter().any(|entry| entry == id) {
                return true;
            }
            if id.ends_with("_custom") {
                let base = &id[..id.len() - "_custom".len()];
                !choices.iter().any(|choice| choice == base)
            } else {
                true
            }
        })
        .cloned()
        .collect();
    if questions.is_empty() {
        let mut question = Map::new();
        question.insert("id".to_string(), Value::String("response".to_string()));
        question.insert("header".to_string(), Value::String("ACP".to_string()));
        let message = params
            .and_then(|record| record.get("message"))
            .and_then(Value::as_str)
            .unwrap_or("ACP needs confirmation.");
        question.insert("question".to_string(), Value::String(message.to_string()));
        question.insert("isSecret".to_string(), Value::Bool(false));
        question.insert("options".to_string(), Value::Null);
        questions.push(Value::Object(question));
    }
    Ok(Value::Array(questions))
}

pub(super) fn run(op: &str, request: &Value) -> Result<Value, String> {
    let value = match op {
        "leadingThoughtItems" => leading_thought_items(request)?,
        "normalizeQuestions" => normalize_questions(request)?,
        "userInputAnswers" => user_input_answers(request)?,
        "mcpElicitationServerCalls" => mcp_elicitation_server_calls(request)?,
        "createElicitationQuestions" => create_elicitation_questions(request)?,
        _ => return Err("invalidRequest".to_string()),
    };
    super::string_result(value.to_string())
}
