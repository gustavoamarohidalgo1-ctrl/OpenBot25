use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn js_len(text: &str) -> usize {
    text.chars().count()
}

fn field_str<'a>(object: &'a Value, field: &str) -> Option<&'a str> {
    object.get(field).and_then(Value::as_str)
}

fn field_bool(object: &Value, field: &str) -> bool {
    object.get(field).and_then(Value::as_bool).unwrap_or(false)
}

fn optional_string(object: &Value, field: &str) -> Result<Option<String>, String> {
    match object.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err("invalidRequest".to_string()),
    }

}

fn field_string_arrays(object: &Value, field: &str) -> Result<Vec<Vec<String>>, String> {
    let raw = object
        .get(field)
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut outer = Vec::with_capacity(raw.len());
    for item in raw {
        let arr = item.as_array().ok_or_else(|| "invalidRequest".to_string())?;
        let mut inner = Vec::with_capacity(arr.len());
        for entry in arr {
            inner.push(entry.as_str().ok_or_else(|| "invalidRequest".to_string())?.to_string());
        }

        outer.push(inner);
    }

    Ok(outer)
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn string_result(text: String) -> Result<Value, String> {
    value_result(Value::String(text))
}

fn quoted(text: &str) -> String {
    text.split('\n').map(|line| format!("> {}", line)).collect::<Vec<String>>().join("\n")
}

struct Question {
    id: String,
    header: String,
    question: String,
    options: Option<Vec<(String, String)>>,
}

fn questions(object: &Value, field: &str) -> Result<Vec<Question>, String> {
    let raw = object
        .get(field)
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut values = Vec::with_capacity(raw.len());
    for item in raw {
        let options = match item.get("options") {
            None | Some(Value::Null) => None,
            Some(Value::Array(raw_options)) => {
                let mut parsed = Vec::with_capacity(raw_options.len());
                for option in raw_options {
                    parsed.push((
                        field_str(option, "label").ok_or_else(|| "invalidRequest".to_string())?.to_string(),
                        field_str(option, "description").ok_or_else(|| "invalidRequest".to_string())?.to_string(),
                    ));
                }

                Some(parsed)
            }

            Some(_) => return Err("invalidRequest".to_string()),
        };
        values.push(Question {
            id: field_str(item, "id").ok_or_else(|| "invalidRequest".to_string())?.to_string(),
            header: field_str(item, "header").ok_or_else(|| "invalidRequest".to_string())?.to_string(),
            question: field_str(item, "question").ok_or_else(|| "invalidRequest".to_string())?.to_string(),
            options,
        });
    }

    Ok(values)
}

fn prompt_questions_problem(request: &Value) -> Result<Value, String> {
    let limits = request.get("limits").ok_or_else(|| "invalidRequest".to_string())?;
    let limit = |field: &str| -> Result<usize, String> {
        limits
            .get(field)
            .and_then(Value::as_u64)
            .map(|value| value as usize)
            .ok_or_else(|| "invalidRequest".to_string())
    };
    let max_questions = limit("promptQuestions")?;
    let max_identifier = limit("identifier")?;
    let max_header = limit("promptHeader")?;
    let max_question = limit("promptQuestion")?;
    let max_options = limit("promptOptions")?;
    let max_option_label = limit("promptOptionLabel")?;
    let max_option_description = limit("promptOptionDescription")?;
    let items = questions(request, "questions")?;

    if items.is_empty() {
        return string_result("questions must be a non-empty array of question objects, not text.".to_string());
    }

    if items.len() > max_questions {
        return string_result(format!("questions has {} items; the limit is {}.", items.len(), max_questions));
    }

    let mut ids: HashSet<&str> = HashSet::new();
    for (index, question) in items.iter().enumerate() {
        let at = format!("questions[{}]", index);
        let id_len = js_len(&question.id);
        if id_len == 0 || id_len > max_identifier {
            return string_result(format!("{}.id must have 1 to {} characters. Leave id out to get one.", at, max_identifier));
        }

        if !ids.insert(question.id.as_str()) {
            return string_result(format!("{}.id is the id of an earlier question. Give each question a different id, or leave id out.", at));
        }

        let header_len = js_len(&question.header);
        if header_len > max_header {
            return string_result(format!("{}.header has {} characters; the limit is {}.", at, header_len, max_header));
        }

        let question_len = js_len(&question.question);
        if question_len == 0 || question_len > max_question {
            return string_result(format!("{}.question must have 1 to {} characters.", at, max_question));
        }

        let Some(options) = &question.options else {
            continue;
        };
        if options.len() > max_options {
            return string_result(format!(
                "{}.options has {} options; the limit is {}. Keep the most likely options: the user can also type an answer.",
                at,
                options.len(),
                max_options
            ));
        }

        for (position, (label, description)) in options.iter().enumerate() {
            let label_len = js_len(label);
            if label_len == 0 || label_len > max_option_label {
                return string_result(format!("{}.options[{}].label must have 1 to {} characters.", at, position, max_option_label));
            }

            let description_len = js_len(description);
            if description_len > max_option_description {
                return string_result(format!(
                    "{}.options[{}].description has {} characters; the limit is {}.",
                    at, position, description_len, max_option_description
                ));
            }

        }

    }

    value_result(Value::Null)
}

fn question_prompt_text(request: &Value) -> Result<Value, String> {
    let items = questions(request, "questions")?;
    let has_responses = field_bool(request, "hasResponses");
    let raw_responses = request
        .get("responses")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    if raw_responses.len() != items.len() {
        return Err("invalidRequest".to_string());
    }

    let mut blocks: Vec<String> = Vec::with_capacity(items.len());
    for (index, question) in items.iter().enumerate() {
        let mut lines: Vec<String> = vec![format!("Question: {}", question.question)];
        if has_responses {
            let response = &raw_responses[index];
            let status = field_str(response, "status").unwrap_or("");
            let answers = match response.get("answers") {
                None | Some(Value::Null) => None,
                Some(Value::Array(raw_answers)) => {
                    let mut parsed = Vec::with_capacity(raw_answers.len());
                    for entry in raw_answers {
                        parsed.push(entry.as_str().ok_or_else(|| "invalidRequest".to_string())?.to_string());
                    }

                    Some(parsed)
                }

                Some(_) => return Err("invalidRequest".to_string()),
            };
            if status == "skipped" || response.is_null() || response.get("status").is_none() {
                lines.push("Answer: Skipped".to_string());
            } else if field_bool(response, "isSecret") || answers.is_none() {
                lines.push("Answer: Private answer".to_string());
            } else if let Some(values) = answers {
                lines.push(format!("Answer: {}", values.join(", ")));
            }

        }

        blocks.push(lines.join("\n"));
    }

    string_result(blocks.join("\n\n"))
}

fn prompt_resolution(request: &Value) -> Result<Value, String> {
    let items = questions(request, "questions")?;
    let answers_by_question = field_string_arrays(request, "answersByQuestion")?;
    if answers_by_question.len() != items.len() {
        return Err("invalidRequest".to_string());
    }

    if !field_bool(request, "hasAnswers") {
        let mut result = Map::new();
        result.insert("status".to_string(), Value::String("cancelled".to_string()));
        result.insert("responses".to_string(), Value::Array(Vec::new()));
        return Ok(Value::Object(result));
    }

    let mut shaped: Vec<Value> = Vec::with_capacity(items.len());
    for (index, question) in items.iter().enumerate() {
        let values = &answers_by_question[index];
        if values.is_empty() {
            shaped.push(json!({"id": question.id, "skipped": true, "answers": null}));
        } else if secret_flags(request, index)? {
            shaped.push(json!({"id": question.id, "skipped": false, "answers": null}));
        } else {
            shaped.push(json!({"id": question.id, "skipped": false, "answers": values}));
        }

    }

    let mut result = Map::new();
    result.insert("status".to_string(), Value::String("answered".to_string()));
    result.insert("responses".to_string(), Value::Array(shaped));
    Ok(Value::Object(result))
}

fn secret_flags(request: &Value, index: usize) -> Result<bool, String> {
    let raw = request
        .get("secretFlags")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    raw.get(index)
        .and_then(Value::as_bool)
        .ok_or_else(|| "invalidRequest".to_string())
}

fn json_string(value: &str) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_string())
}

fn dynamic_prompt_result(request: &Value) -> Result<Value, String> {
    let items = questions(request, "questions")?;
    let answers_by_question = field_string_arrays(request, "answersByQuestion")?;
    if answers_by_question.len() != items.len() {
        return Err("invalidRequest".to_string());
    }

    let mut parts: Vec<String> = Vec::with_capacity(items.len());
    for (index, question) in items.iter().enumerate() {
        let values = &answers_by_question[index];
        if values.is_empty() {
            parts.push(format!(
                "{{\"id\":{},\"question\":{},\"status\":\"skipped\"}}",
                json_string(&question.id),
                json_string(&question.question)
            ));
        } else {
            let answers = values.iter().map(|value| json_string(value)).collect::<Vec<String>>().join(",");
            parts.push(format!(
                "{{\"id\":{},\"question\":{},\"status\":\"answered\",\"answer\":[{}]}}",
                json_string(&question.id),
                json_string(&question.question),
                answers
            ));
        }

    }

    string_result(format!("{{\"responses\":[{}]}}", parts.join(",")))
}

fn late_answer_text(request: &Value) -> Result<Value, String> {
    let items = questions(request, "questions")?;
    let answers_by_question = field_string_arrays(request, "answersByQuestion")?;
    if answers_by_question.len() != items.len() {
        return Err("invalidRequest".to_string());
    }

    let mut blocks: Vec<String> = Vec::new();
    for (index, question) in items.iter().enumerate() {
        let values = &answers_by_question[index];
        if values.is_empty() {
            continue;
        }

        blocks.push(format!("{}\n\n{}", quoted(&question.question), values.join(", ")));
    }

    string_result(blocks.join("\n\n"))
}

fn vault_late_answer_text(request: &Value) -> Result<Value, String> {
    let title = field_str(request, "title").ok_or_else(|| "invalidRequest".to_string())?;
    let saved_name = optional_string(request, "savedName")?;
    let Some(saved) = saved_name else {
        return string_result(String::new());
    };
    let mut parts: Vec<String> = Vec::new();
    if !title.is_empty() {
        parts.push(quoted(title));
    }

    if !saved.is_empty() {
        parts.push(saved);
    }

    string_result(parts.join("\n\n"))
}

fn declined_mcp_elicitation_text(request: &Value) -> Result<Value, String> {
    let server_name = optional_string(request, "serverName")?;
    let sign_in = field_bool(request, "signIn");
    let app_name = optional_string(request, "appName")?;
    let computer_use_server_name = field_str(request, "computerUseServerName").ok_or_else(|| "invalidRequest".to_string())?;
    let computer_use_label = field_str(request, "computerUseLabel").ok_or_else(|| "invalidRequest".to_string())?;
    let (kind, name): (&str, Option<String>) = if server_name.as_deref() == Some("codex_apps") {
        match &app_name {
            Some(app) if sign_in && !app.is_empty() => ("appReconnect", Some(app.clone())),
            _ => ("declined", None),
        }

    } else {
        match &server_name {
            None => ("declined", None),
            Some(value) if value.is_empty() => ("declined", None),
            Some(value) => {
                let display = if value == computer_use_server_name {
                    computer_use_label.to_string()
                } else {
                    value.clone()
                };
                if sign_in {
                    ("signInPage", Some(display))
                } else {
                    ("requestDeclined", Some(display))
                }

            }

        }

    };
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String(kind.to_string()));
    result.insert("name".to_string(), name.map(Value::String).unwrap_or(Value::Null));
    Ok(Value::Object(result))
}

fn field_strings(object: &Value, field: &str) -> Result<Vec<String>, String> {
    let raw = object
        .get(field)
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut values = Vec::with_capacity(raw.len());
    for item in raw {
        values.push(item.as_str().ok_or_else(|| "invalidRequest".to_string())?.to_string());
    }

    Ok(values)
}

fn take_chars(text: &str, count: usize) -> String {
    text.chars().take(count).collect()
}

fn secret_pattern_match(haystack: &str) -> bool {
    let lower = haystack.to_ascii_lowercase();
    if ["secret", "token", "password", "passphrase", "credential"]
        .iter()
        .any(|pattern| lower.contains(pattern))
    {
        return true;
    }

    let bytes = lower.as_bytes();
    let mut start = 0usize;
    while start + 3 <= bytes.len() {
        if &bytes[start..start + 3] == b"api" {
            let after = &bytes[start + 3..];
            let rest: &[u8] = match after.first() {
                Some(b'_') | Some(b'-') => &after[1..],
                _ => after,
            };
            if rest.starts_with(b"key") {
                return true;
            }

        }

        start += 1;
    }

    false
}

fn secret_elicitation_field(request: &Value) -> Result<Value, String> {
    let id = field_str(request, "id").ok_or_else(|| "invalidRequest".to_string())?;
    let property = request.get("property");
    let write_only = property.is_some_and(|item| field_bool(item, "writeOnly"));
    let format = property.and_then(|item| field_str(item, "format"));
    if write_only || format == Some("password") {
        return value_result(Value::Bool(true));
    }

    let title = property.and_then(|item| field_str(item, "title")).unwrap_or("");
    value_result(Value::Bool(secret_pattern_match(&format!("{} {}", id, title))))
}

struct ElicitationProperty {
    kind: Option<String>,
    one_of: Option<Vec<ElicitationOptionEntry>>,
    enum_values: Option<Vec<String>>,
}

fn is_option_answer(text: &str, answer: Option<&String>, limit: usize) -> bool {
    match answer {
        None => false,
        Some(value) => text == value || take_chars(text, limit) == *value,
    }

}

fn elicitation_value(request: &Value) -> Result<Value, String> {
    let answers = field_strings(request, "answers")?;
    let limit = request
        .get("optionLabelLimit")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())? as usize;
    let parsed_number = request.get("parsedNumber").and_then(Value::as_f64);
    let property = match request.get("property") {
        None | Some(Value::Null) => None,
        Some(raw) => Some(parse_elicitation_property(raw, false)?),
    };
    let (kind, value) = elicitation_value_core(property.as_ref(), &answers, parsed_number, limit);
    Ok(json!({"kind": kind, "value": value}))
}

fn prompt_questions_op(request: &Value) -> Result<Value, String> {
    let limit = request
        .get("promptQuestionLimit")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())? as usize;
    let raw = request
        .get("rawQuestions")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut built: Vec<Value> = Vec::with_capacity(raw.len());
    for item in raw {
        let id = field_str(item, "id").ok_or_else(|| "invalidRequest".to_string())?.to_string();
        let header = optional_string(item, "header")?.unwrap_or_else(|| "Question".to_string());
        let question = optional_string(item, "question")?.unwrap_or_else(|| "The agent needs more information.".to_string());
        let detail = optional_string(item, "detail")?.and_then(|text| {
            let trimmed = text.trim().to_string();
            if trimmed.is_empty() {
                None
            } else {
                Some(take_chars(&trimmed, limit))
            }

        });
        let options: Value = match item.get("options") {
            None | Some(Value::Null) => Value::Null,
            Some(Value::Array(raw_options)) => {
                let mut parsed = Vec::with_capacity(raw_options.len());
                for option in raw_options {
                    parsed.push(json!({
                        "label": optional_string(option, "label")?.unwrap_or_else(|| "Option".to_string()),
                        "description": optional_string(option, "description")?.unwrap_or_default(),
                    }));
                }

                Value::Array(parsed)
            }

            Some(_) => return Err("invalidRequest".to_string()),
        };
        let mut entry = Map::new();
        entry.insert("id".to_string(), Value::String(id));
        entry.insert("header".to_string(), Value::String(header));
        entry.insert("question".to_string(), Value::String(question));
        if let Some(text) = detail {
            entry.insert("detail".to_string(), Value::String(text));
        }

        entry.insert("isSecret".to_string(), Value::Bool(field_bool(item, "isSecret")));
        entry.insert("options".to_string(), options);
        if field_bool(item, "multiSelect") {
            entry.insert("multiSelect".to_string(), Value::Bool(true));
        }

        built.push(Value::Object(entry));
    }

    let mut result = Map::new();
    result.insert("questions".to_string(), Value::Array(built));
    Ok(Value::Object(result))
}

fn mcp_tool_call_consent(request: &Value) -> Result<Value, String> {
    let mode = field_str(request, "mode").unwrap_or("form");
    let property_count = request.get("propertyCount").and_then(Value::as_u64).unwrap_or(0);
    let approval_kind = optional_string(request, "approvalKind")?;
    let value = (mode == "form" || mode == "openai/form")
        && field_bool(request, "hasProperties")
        && property_count == 0
        && approval_kind.as_deref() == Some("mcp_tool_call");
    value_result(Value::Bool(value))
}

fn codex_app_needs_auto_review(request: &Value) -> Result<Value, String> {
    let item_type = optional_string(request, "itemType")?;
    let server = optional_string(request, "server")?;
    let status = optional_string(request, "status")?;
    if item_type.as_deref() != Some("mcpToolCall") || server.as_deref() != Some("codex_apps") || status.as_deref() != Some("failed") {
        return value_result(Value::Bool(false));
    }

    let raw = request
        .get("texts")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let value = raw.iter().any(|entry| {
        let lowered = entry.as_str().unwrap_or("").to_ascii_lowercase();
        lowered.contains("automatic approval review") && lowered.contains("full access")
    });
    value_result(Value::Bool(value))
}

const LOCATION_USE: &str =
    "Use it only for this request. Do not repeat the coordinates unless the user asks, and do not save them to memory, files, or messages.";
const TAKEOVER_SIGN_IN_MISSING_NEXT: &str = "No sign-in came from the user's own device. Take a fresh snapshot. If the page still asks for a sign-in, tell the user in one short sentence that this site accepts only a sign-in from the OpenBot desktop app on their computer, then call request_takeover with reason sign-in-blocked once more so that they can answer the card there. If this result comes again, do not ask again: tell the user and end your turn.";
const TAKEOVER_SIGN_IN_UNCHECKED_NEXT: &str =
    "OpenBot cannot tell if the site accepted this sign-in. Take a fresh snapshot. If the page still asks for a sign-in, tell the user in one short sentence that the site did not accept the sign-in, and wait for the user. Otherwise continue the task.";
const TAKEOVER_USER_CANCELLED_NEXT: &str = "The user selected Cancel. Do not call submit_secret or request_takeover again for this step, and do not try to get the same result another way. Say in your reply that the user cancelled it, and wait for the user before you try again.";
const TAKEOVER_PAGE_RELOADED: &str =
    "The page did not answer because a script on it kept running, so OpenBot reloaded it before the user took over. Values that were on the page before the reload are gone.";

fn completed_takeover_next(sign_in_missing: bool, sign_in_unchecked: bool) -> &'static str {
    if sign_in_missing {
        TAKEOVER_SIGN_IN_MISSING_NEXT
    } else if sign_in_unchecked {
        TAKEOVER_SIGN_IN_UNCHECKED_NEXT
    } else {
        "Take a fresh snapshot and continue the task."
    }

}

fn notes_fragment(request: &Value) -> Result<(String, usize), String> {
    let mut parts: Vec<String> = Vec::new();
    if field_bool(request, "pageReloaded") {
        parts.push(format!("\"page\":{}", json_string(TAKEOVER_PAGE_RELOADED)));
    }

    if let Some(vault) = optional_string(request, "vault")?
        && !vault.is_empty()
    {
        parts.push(format!("\"vault\":{}", json_string(&vault)));
    }

    if let Some(vault_skipped) = optional_string(request, "vaultSkipped")?
        && !vault_skipped.is_empty()
    {
        parts.push(format!("\"vaultSkipped\":{}", json_string(&vault_skipped)));
    }

    if field_bool(request, "signInMissing") {
        parts.push("\"signIn\":\"not-received\"".to_string());
    }

    if let Some(failed) = optional_string(request, "secureInputFailed")? {
        let text = if failed.is_empty() {
            "OpenBot could not finish entering the value. The page went to the user.".to_string()
        } else {
            format!("OpenBot could not finish entering the value. {} The page went to the user.", failed)
        };
        parts.push(format!("\"secureInput\":{}", json_string(&text)));
    }

    Ok((parts.join(","), parts.len()))
}

fn api_key_prompt_result(request: &Value) -> Result<Value, String> {
    let block_id = field_str(request, "blockId").ok_or_else(|| "invalidRequest".to_string())?;
    let text = match request.get("saved") {
        None | Some(Value::Null) => format!("{{\"status\":\"skipped\",\"blockId\":{}}}", json_string(block_id)),
        Some(saved) => {
            let name = field_str(saved, "name").ok_or_else(|| "invalidRequest".to_string())?;
            let path = field_str(saved, "path").ok_or_else(|| "invalidRequest".to_string())?;
            let source = optional_string(saved, "source")?;
            let source_part = match &source {
                Some(value) if !value.is_empty() => format!(",\"source\":{}", json_string(value)),
                _ => String::new(),
            };
            format!(
                "{{\"status\":\"saved\",\"blockId\":{},\"name\":{},\"path\":{}{}}}",
                json_string(block_id),
                json_string(name),
                json_string(path),
                source_part
            )
        }

    };
    string_result(text)
}

fn vault_prompt_result(request: &Value) -> Result<Value, String> {
    let block_id = field_str(request, "blockId").ok_or_else(|| "invalidRequest".to_string())?;
    let text = match request.get("saved") {
        None | Some(Value::Null) => format!("{{\"status\":\"skipped\",\"blockId\":{}}}", json_string(block_id)),
        Some(saved) => {
            let id = field_str(saved, "id").ok_or_else(|| "invalidRequest".to_string())?;
            let kind = field_str(saved, "kind").ok_or_else(|| "invalidRequest".to_string())?;
            let name = field_str(saved, "name").ok_or_else(|| "invalidRequest".to_string())?;
            format!(
                "{{\"status\":\"saved\",\"blockId\":{},\"id\":{},\"kind\":{},\"name\":{}}}",
                json_string(block_id),
                json_string(id),
                json_string(kind),
                json_string(name)
            )
        }

    };
    string_result(text)
}

fn location_prompt_result(request: &Value) -> Result<Value, String> {
    let block_id = field_str(request, "blockId").ok_or_else(|| "invalidRequest".to_string())?;
    let text = field_str(request, "text").ok_or_else(|| "invalidRequest".to_string())?.to_string();
    let location_json = optional_string(request, "locationJson")?;
    let value = if let Some(raw) = location_json {
        if !raw.starts_with('{') || !raw.ends_with('}') {
            return Err("invalidRequest".to_string());
        }

        let fragment = &raw[1..raw.len() - 1];
        let mut parts: Vec<String> = vec![
            "\"status\":\"shared\"".to_string(),
            format!("\"blockId\":{}", json_string(block_id)),
        ];
        if !fragment.is_empty() {
            parts.push(fragment.to_string());
        }

        parts.push(format!("\"next\":{}", json_string(LOCATION_USE)));
        format!("{{{}}}", parts.join(","))
    } else if !text.is_empty() {
        format!(
            "{{\"status\":\"shared\",\"blockId\":{},\"place\":{},\"next\":{}}}",
            json_string(block_id),
            json_string(&text),
            json_string(LOCATION_USE)
        )
    } else {
        format!(
            "{{\"status\":\"declined\",\"blockId\":{},\"next\":{}}}",
            json_string(block_id),
            json_string("Do not ask again in this turn. Ask the user for a place if you still need one.")
        )
    };
    string_result(value)
}

fn browser_takeover_late_notes(request: &Value) -> Result<Value, String> {
    let (fragment, count) = notes_fragment(request)?;
    let sign_in_missing = field_bool(request, "signInMissing");
    let sign_in_unchecked = field_bool(request, "signInUnchecked");
    let next = if sign_in_missing || sign_in_unchecked {
        Some(completed_takeover_next(sign_in_missing, sign_in_unchecked))
    } else {
        None
    };
    if count == 0 && next.is_none() {
        return string_result(String::new());
    }

    let mut parts: Vec<String> = Vec::new();
    if count > 0 {
        parts.push(fragment);
    }

    if let Some(text) = next {
        parts.push(format!("\"next\":{}", json_string(text)));
    }

    string_result(format!("{{{}}}", parts.join(",")))
}

fn browser_takeover_result(request: &Value) -> Result<Value, String> {
    let decision = field_str(request, "decision").ok_or_else(|| "invalidRequest".to_string())?;
    let (fragment, count) = notes_fragment(request)?;
    let mut parts: Vec<String> = vec![format!(
        "\"status\":{}",
        json_string(if decision == "complete" { "completed" } else { "cancelled" })
    )];
    if count > 0 {
        parts.push(fragment);
    }

    let next: Option<&str> = if decision == "complete" {
        Some(completed_takeover_next(
            field_bool(request, "signInMissing"),
            field_bool(request, "signInUnchecked"),
        ))
    } else if field_bool(request, "userCancelled") {
        Some(TAKEOVER_USER_CANCELLED_NEXT)
    } else {
        None
    };
    if let Some(text) = next {
        parts.push(format!("\"next\":{}", json_string(text)));
    }

    string_result(format!("{{{}}}", parts.join(",")))
}

fn waiting_text_value(next_text: String) -> Result<Value, String> {
    string_result(format!("{{\"status\":\"waiting\",\"next\":{}}}", json_string(&next_text)))
}

fn browser_takeover_waiting_result(request: &Value) -> Result<Value, String> {
    let tool = field_str(request, "tool").ok_or_else(|| "invalidRequest".to_string())?;
    let tab_id = field_str(request, "tabId").ok_or_else(|| "invalidRequest".to_string())?;
    waiting_text_value(format!(
        "The user has not finished yet. The card stays open. Call {} again now with tabId \"{}\" to keep waiting for it; that call does not show a new card. Do not end your turn: the card closes when the turn ends.",
        tool, tab_id
    ))
}

fn owner_card_waiting_result(request: &Value) -> Result<Value, String> {
    let tool = field_str(request, "tool").ok_or_else(|| "invalidRequest".to_string())?;
    waiting_text_value(format!(
        "The owner has not answered the card yet. The card stays open. Call {} again now with the same arguments to keep waiting for the answer; that call does not show a new card. Do not end your turn: the card closes when the turn ends.",
        tool
    ))
}

fn browser_takeover_released_result(request: &Value) -> Result<Value, String> {
    let tool = field_str(request, "tool").ok_or_else(|| "invalidRequest".to_string())?;
    let tab_id = field_str(request, "tabId").ok_or_else(|| "invalidRequest".to_string())?;
    waiting_text_value(format!(
        "The user has not finished yet. The card stays open for the user, and the browser tools of this chat stay unavailable until the user finishes. When the user finishes or cancels, the result arrives as the user's next message. Do not call {} again for tab \"{}\" in this turn. Tell the user in one short sentence that the browser waits for them, and end your turn unless other work does not need the browser.",
        tool, tab_id
    ))
}

fn browser_takeover_expired_result(_request: &Value) -> Result<Value, String> {
    string_result(
        "{\"status\":\"expired\",\"next\":\"The user did not answer in time, and the card closed. Tell the user in one short sentence what they must do in the browser, and end your turn.\"}".to_string(),
    )
}

fn browser_user_control_result(_request: &Value) -> Result<Value, String> {
    string_result(
        "{\"status\":\"user-control-ended\",\"note\":\"The user controlled this tab and may have changed the page. The tool call did not run.\",\"next\":\"Take a fresh snapshot before you act on this tab again.\"}".to_string(),
    )
}

fn required_string(object: &Value, field: &str) -> Result<String, String> {
    field_str(object, field).map(str::to_string).ok_or_else(|| "invalidRequest".to_string())
}

fn api_key_form_spec(request: &Value) -> Result<Value, String> {
    let name = required_string(request, "name")?;
    let title = required_string(request, "title")?;
    let placeholder = optional_string(request, "placeholder")?;
    let submit = optional_string(request, "submit")?;
    let vault = field_bool(request, "vault");
    let all_agents_label = required_string(request, "allAgentsLabel")?;
    let scope_label = required_string(request, "scopeLabel")?;
    let agent_scope_label = required_string(request, "agentScopeLabel")?;
    let api_key_field_id = required_string(request, "apiKeyFieldId")?;
    let api_key_scope_field_id = required_string(request, "apiKeyScopeFieldId")?;
    let mut first_field = json!({
        "id": api_key_field_id,
        "kind": "text",
        "label": name,
        "required": true,
        "secret": true,
    });
    if let Some(text) = &placeholder
        && !text.is_empty()
    {
        first_field["placeholder"] = Value::String(text.clone());
    }

    let mut fields: Vec<Value> = vec![first_field];
    if vault {
        fields.push(json!({
            "id": api_key_scope_field_id,
            "kind": "segmented",
            "label": scope_label,
            "options": [all_agents_label, agent_scope_label],
            "required": true,
            "value": all_agents_label,
        }));
    }

    let mut spec = json!({"type": "form", "title": title, "fields": fields});
    if let Some(text) = &submit
        && !text.is_empty()
    {
        spec["submit"] = Value::String(text.clone());
    }

    let mut result = Map::new();
    result.insert("spec".to_string(), spec);
    Ok(Value::Object(result))
}

fn location_form_spec(request: &Value) -> Result<Value, String> {
    let reason = required_string(request, "reason")?;
    let field_label = required_string(request, "fieldLabel")?;
    let placeholder = required_string(request, "placeholder")?;
    let submit_label = required_string(request, "submitLabel")?;
    let location_field_id = required_string(request, "locationFieldId")?;
    let spec = json!({
        "type": "form",
        "title": reason,
        "fields": [{"id": location_field_id, "kind": "text", "label": field_label, "placeholder": placeholder, "secret": true}],
        "submit": submit_label,
    });
    let mut result = Map::new();
    result.insert("spec".to_string(), spec);
    Ok(Value::Object(result))
}

fn vault_request_fields(request: &Value, kind: &str) -> Result<Option<(String, Vec<String>)>, String> {
    let allowed = match kind {
        "login" => vec!["website".to_owned(), "username".to_owned()],
        "card" => ["label", "nameOnCard", "expMonth", "expYear"]
            .into_iter()
            .map(String::from)
            .collect(),
        "contact" => request
            .get("fields")
            .and_then(Value::as_array)
            .ok_or_else(|| "invalidRequest".to_string())?
            .iter()
            .map(|field| required_string(field, "id"))
            .collect::<Result<Vec<_>, _>>()?,
        _ => return Err("invalidRequest".to_string()),
    };
    let misplaced = field_strings(request, "provided")?
        .into_iter()
        .find(|key| !matches!(key.as_str(), "kind" | "title") && !allowed.contains(key));
    Ok(misplaced.map(|key| (key, allowed)))
}

fn vault_request_form_spec(request: &Value, project: bool) -> Result<Value, String> {
    let kind = required_string(request, "kind")?;
    let title = required_string(request, "title")?;
    let invalid = if project {
        vault_request_fields(request, &kind)?
    } else if let Some(key) = optional_string(request, "misplacedField")? {
        Some((key, field_strings(request, "allowed")?))
    } else {
        None
    };
    if let Some((misplaced, allowed)) = invalid {
        return Ok(
            json!({ "error": format!("{} is not a field of a {}. You can fill in: {}.", misplaced, kind, allowed.join(", ")) }),
        );
    }
    if field_bool(request, "expiryPairInvalid") {
        return Ok(json!({ "error": "Give expMonth and expYear together." }));
    }
    let submit_label = required_string(request, "submitLabel")?;
    let raw_fields = request
        .get("fields")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut fields: Vec<Value> = Vec::with_capacity(raw_fields.len());
    for item in raw_fields {
        let id = required_string(item, "id")?;
        let mut field = json!({
            "id": id,
            "kind": "text",
            "label": required_string(item, "label")?,
        });
        let required = if project {
            matches!(id.as_str(), "website" | "password" | "number" | "expiry")
        } else {
            field_bool(item, "required")
        };
        if required {
            field["required"] = Value::Bool(true);
        }
        let secret = field_bool(item, "secret");
        if secret {
            field["secret"] = Value::Bool(true);
        }
        if project {
            if id == "expiry" {
                field["placeholder"] = Value::String(required_string(request, "expiryHint")?);
            }
        } else if let Some(placeholder) = optional_string(item, "placeholder")? {
            field["placeholder"] = Value::String(placeholder);
        }
        if (!project || !secret)
            && let Some(value) = optional_string(item, "value")?
        {
            field["value"] = Value::String(value);
        }
        fields.push(field);
    }
    Ok(json!({ "spec": {"type": "form", "title": title, "fields": fields, "submit": submit_label} }))
}

type ElicitationOptionEntry = (Option<String>, Option<String>, Option<String>);

fn elicitation_options(
    one_of: Option<&Vec<ElicitationOptionEntry>>,
    enum_values: Option<&Vec<String>>,
    kind: Option<&str>,
    label_limit: usize,
    description_limit: usize,
) -> Option<Vec<(String, String)>> {
    if let Some(entries) = one_of {
        let mut options = Vec::new();
        for (constant, title, description) in entries {
            let Some(value) = constant else {
                continue;
            };
            if value.is_empty() {
                continue;
            }

            options.push((
                take_chars(title.as_deref().unwrap_or(value), label_limit),
                take_chars(description.as_deref().unwrap_or(""), description_limit),
            ));
        }

        return Some(options);
    }

    if let Some(values) = enum_values {
        return Some(
            values
                .iter()
                .map(|value| (take_chars(value, label_limit), String::new()))
                .collect(),
        );
    }

    if kind == Some("boolean") {
        return Some(vec![("Yes".to_string(), String::new()), ("No".to_string(), String::new())]);
    }

    None
}

fn elicitation_field_questions(request: &Value) -> Result<Value, String> {
    let subject = required_string(request, "subject")?;
    let message = optional_string(request, "message")?;
    let limits = request.get("limits").ok_or_else(|| "invalidRequest".to_string())?;
    let limit = |field: &str| -> Result<usize, String> {
        limits
            .get(field)
            .and_then(Value::as_u64)
            .map(|value| value as usize)
            .ok_or_else(|| "invalidRequest".to_string())
    };
    let prompt_header = limit("promptHeader")?;
    let prompt_question = limit("promptQuestion")?;
    let prompt_options = limit("promptOptions")?;
    let option_label = limit("promptOptionLabel")?;
    let option_description = limit("promptOptionDescription")?;
    let raw_properties = request
        .get("properties")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut built: Vec<Value> = Vec::with_capacity(raw_properties.len());
    for item in raw_properties {
        let index = item.get("index").and_then(Value::as_u64).ok_or_else(|| "invalidRequest".to_string())? as usize;
        let id = required_string(item, "id")?;
        let description = optional_string(item, "description")?;
        let title = optional_string(item, "title")?;
        let property = parse_elicitation_property(item, true)?;
        let options = elicitation_options(
            property.one_of.as_ref(),
            property.enum_values.as_ref(),
            property.kind.as_deref(),
            option_label,
            option_description,
        );
        let hidden: Vec<String> = options
            .as_ref()
            .map(|values| values.iter().skip(prompt_options).map(|(label, _)| label.clone()).collect())
            .unwrap_or_default();
        let shown_options: Option<Vec<Value>> = options.as_ref().map(|values| {
            values
                .iter()
                .take(prompt_options)
                .map(|(label, desc)| json!({"label": label, "description": desc}))
                .collect()
        });
        let header = take_chars(title.as_deref().unwrap_or(&id), prompt_header);
        let question_base = description
            .clone()
            .or_else(|| message.clone())
            .unwrap_or_else(|| format!("{} needs more information.", subject));
        let question = take_chars(&question_base, prompt_question);
        let message_part: Option<String> = if index == 0
            && description.as_ref().is_some_and(|value| !value.is_empty())
            && message.is_some()
            && message != description
        {
            message.clone()
        } else {
            None
        };
        let is_secret = field_bool(item, "writeOnly")
            || optional_string(item, "format")?.as_deref() == Some("password")
            || secret_pattern_match(&format!("{} {}", id, title.as_deref().unwrap_or("")));
        let mut entry = Map::new();
        entry.insert("id".to_string(), Value::String(id));
        entry.insert("header".to_string(), Value::String(header));
        entry.insert("question".to_string(), Value::String(question));
        entry.insert("messagePart".to_string(), message_part.map(Value::String).unwrap_or(Value::Null));
        entry.insert(
            "hiddenLabels".to_string(),
            Value::Array(hidden.iter().map(|label| Value::String(label.clone())).collect()),
        );
        entry.insert("isSecret".to_string(), Value::Bool(is_secret));
        entry.insert("options".to_string(), shown_options.map(Value::Array).unwrap_or(Value::Null));
        built.push(Value::Object(entry));
    }

    let mut result = Map::new();
    result.insert("questions".to_string(), Value::Array(built));
    Ok(Value::Object(result))
}

fn elicitation_value_core(
    property: Option<&ElicitationProperty>,
    answers: &[String],
    parsed_number: Option<f64>,
    limit: usize,
) -> (String, Value) {
    let first = answers.first();
    let string_pair = |text: String| ("string".to_string(), Value::String(text));
    let Some(property) = property else {
        return string_pair(first.cloned().unwrap_or_default());
    };
    if property.kind.as_deref() == Some("array") {
        return (
            "array".to_string(),
            Value::Array(answers.iter().map(|value| Value::String(value.clone())).collect()),
        );
    }

    if property.kind.as_deref() == Some("boolean") {
        let lowered = first.map(|value| value.to_ascii_lowercase()).unwrap_or_default();
        return ("boolean".to_string(), Value::Bool(lowered == "yes" || lowered == "true" || lowered == "1"));
    }

    if let Some(one_of) = &property.one_of
        && let Some(selected) = one_of.iter().find(|(constant, title, _)| {
            let text = title.as_deref().or(constant.as_deref()).unwrap_or("");
            is_option_answer(text, first, limit)
        })
    {
        return string_pair(selected.0.clone().or_else(|| first.cloned()).unwrap_or_default());
    }

    if let Some(enum_values) = &property.enum_values
        && let Some(selected) = enum_values.iter().find(|value| is_option_answer(value, first, limit))
    {
        return string_pair(selected.clone());
    }

    if matches!(property.kind.as_deref(), Some("number") | Some("integer"))
        && let Some(number) = parsed_number
    {
        return ("number".to_string(), serde_json::json!(number));
    }

    string_pair(first.cloned().unwrap_or_default())
}

fn parse_elicitation_property(raw: &Value, descriptions: bool) -> Result<ElicitationProperty, String> {
    let one_of = match raw.get("oneOf") {
        None | Some(Value::Null) => None,
        Some(Value::Array(entries)) => {
            let mut parsed = Vec::with_capacity(entries.len());
            for entry in entries {
                parsed.push((
                    optional_string(entry, "const")?,
                    optional_string(entry, "title")?,
                    if descriptions {
                        optional_string(entry, "description")?
                    } else {
                        None
                    },
                ));
            }
            Some(parsed)
        }
        Some(_) => return Err("invalidRequest".to_string()),
    };
    let enum_values = match raw.get("enumValues").or_else(|| raw.get("enum")) {
        None | Some(Value::Null) => None,
        Some(Value::Array(entries)) => Some(
            entries
                .iter()
                .filter_map(|entry| entry.as_str().map(|text| text.to_string()))
                .collect(),
        ),
        Some(_) => return Err("invalidRequest".to_string()),
    };
    Ok(ElicitationProperty {
        kind: optional_string(raw, "type")?,
        one_of,
        enum_values,
    })
}

fn decimal_form(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut index = 0;
    if index < bytes.len() && (bytes[index] == b'+' || bytes[index] == b'-') {
        index += 1;
    }
    let mut digits = 0;
    while index < bytes.len() && bytes[index].is_ascii_digit() {
        index += 1;
        digits += 1;
    }
    if index < bytes.len() && bytes[index] == b'.' {
        index += 1;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
            digits += 1;
        }
    }
    if digits == 0 {
        return false;
    }
    if index < bytes.len() && (bytes[index] == b'e' || bytes[index] == b'E') {
        index += 1;
        if index < bytes.len() && (bytes[index] == b'+' || bytes[index] == b'-') {
            index += 1;
        }
        let mut exp_digits = 0;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
            exp_digits += 1;
        }
        if exp_digits == 0 {
            return false;
        }
    }
    index == bytes.len()
}

fn parsed_number_for(property: Option<&Map<String, Value>>, answers: &[String]) -> Result<Option<f64>, String> {
    let Some(property) = property else {
        return Ok(None);
    };
    let kind = property.get("type").and_then(Value::as_str);
    if kind != Some("number") && kind != Some("integer") {
        return Ok(None);
    }
    let Some(raw) = answers.first() else {
        return Ok(None);
    };
    let trimmed = raw.trim();
    if !trimmed.is_empty() && !decimal_form(trimmed) {
        return Err("invalidRequest".to_string());
    }
    if trimmed.is_empty() {
        return Ok(Some(0.0));
    }
    Ok(trimmed.parse::<f64>().ok().filter(|value| value.is_finite()))
}

fn project_elicitation_property(property: &Map<String, Value>) -> Value {
    let text_of = |key: &str| {
        property
            .get(key)
            .and_then(Value::as_str)
            .map(|value| Value::String(value.to_string()))
            .unwrap_or(Value::Null)
    };
    let one_of = match property.get("oneOf") {
        Some(Value::Array(entries)) => Value::Array(
            entries
                .iter()
                .filter_map(|entry| entry.as_object())
                .map(|option| {
                    serde_json::json!({
                        "const": option.get("const").and_then(Value::as_str),
                        "title": option.get("title").and_then(Value::as_str),
                    })
                })
                .collect(),
        ),
        _ => Value::Null,
    };
    let enum_values = match property.get("enum") {
        Some(Value::Array(entries)) => Value::Array(
            entries
                .iter()
                .filter_map(|entry| entry.as_str().map(|text| Value::String(text.to_string())))
                .collect(),
        ),
        _ => Value::Null,
    };
    serde_json::json!({"type": text_of("type"), "oneOf": one_of, "enumValues": enum_values})
}

fn mcp_elicitation_result(request: &Value) -> Result<Value, String> {
    let mode = optional_string(request, "mode")?;
    let selected = optional_string(request, "selected")?;
    let done_label = required_string(request, "doneLabel")?;
    let decline_label = required_string(request, "declineLabel")?;
    let allow_once_label = required_string(request, "allowOnceLabel")?;
    let allow_always_label = required_string(request, "allowAlwaysLabel")?;
    let decline_consent_label = required_string(request, "declineConsentLabel")?;
    let make = |action: &str, content: Value, persist: bool| -> Result<Value, String> {
        let mut result = Map::new();
        result.insert("action".to_string(), Value::String(action.to_string()));
        result.insert("content".to_string(), content);
        result.insert("persist".to_string(), Value::Bool(persist));
        Ok(Value::Object(result))
    };
    if mode.as_deref() == Some("url") {
        return match selected.as_deref() {
            Some(value) if value == done_label => make("accept", Value::Null, false),
            Some(value) if value == decline_label => make("decline", Value::Null, false),
            _ => make("cancel", Value::Null, false),
        };
    }
    let has_properties = field_bool(request, "hasProperties");
    let property_count = request.get("propertyCount").and_then(Value::as_u64).unwrap_or(0);
    if has_properties && property_count > 0 {
        let limit = request
            .get("optionLabelLimit")
            .and_then(Value::as_u64)
            .ok_or_else(|| "invalidRequest".to_string())? as usize;
        let raw_fields: Vec<Value> = match request.get("answers") {
            Some(Value::Object(answers)) => {
                let properties = request.get("properties").and_then(Value::as_object);
                let mut fields = Vec::new();
                for (id, answers_value) in answers {
                    let answers: Vec<String> = answers_value
                        .as_array()
                        .map(|items| {
                            items
                                .iter()
                                .filter_map(|item| item.as_str().map(|text| text.to_string()))
                                .collect()
                        })
                        .unwrap_or_default();
                    let property_object = match properties.and_then(|props| props.get(id)) {
                        Some(Value::Object(record)) => Some(record.clone()),
                        _ => None,
                    };
                    let parsed_number = parsed_number_for(property_object.as_ref(), &answers)?;
                    let property_value = property_object.as_ref().map(project_elicitation_property);
                    fields.push(serde_json::json!({
                        "id": id,
                        "answers": answers,
                        "property": property_value,
                        "parsedNumber": parsed_number,
                    }));
                }
                fields
            }
            _ => request
                .get("fields")
                .and_then(Value::as_array)
                .cloned()
                .ok_or_else(|| "invalidRequest".to_string())?,
        };
        let mut entries: Vec<Value> = Vec::new();
        for item in &raw_fields {
            let answers = field_strings(item, "answers")?;
            if answers.is_empty() {
                continue;
            }
            let id = required_string(item, "id")?;
            let property = match item.get("property") {
                None | Some(Value::Null) => None,
                Some(raw_property @ Value::Object(_)) => Some(parse_elicitation_property(raw_property, true)?),
                Some(_) => return Err("invalidRequest".to_string()),
            };
            let parsed_number = item.get("parsedNumber").and_then(Value::as_f64);
            let (kind, value) = elicitation_value_core(property.as_ref(), &answers, parsed_number, limit);
            entries.push(json!({"id": id, "kind": kind, "value": value}));
        }
        let required = field_strings(request, "requiredIds")?;
        let present: HashSet<&str> = entries
            .iter()
            .filter_map(|entry| entry.get("id").and_then(Value::as_str))
            .collect();
        if required.iter().any(|id| !present.contains(id.as_str())) || entries.is_empty() {
            return make("decline", Value::Null, false);
        }
        let mut result = Map::new();
        result.insert("action".to_string(), Value::String("accept".to_string()));
        result.insert("entries".to_string(), Value::Array(entries));
        result.insert("persist".to_string(), Value::Bool(false));
        return Ok(Value::Object(result));
    }
    if selected.as_deref() == Some(allow_once_label.as_str()) {
        let mut result = Map::new();
        result.insert("action".to_string(), Value::String("accept".to_string()));
        result.insert("entries".to_string(), Value::Array(Vec::new()));
        result.insert("persist".to_string(), Value::Bool(false));
        return Ok(Value::Object(result));
    }
    if selected.as_deref() == Some(allow_always_label.as_str()) && field_bool(request, "persistAlways") {
        let mut result = Map::new();
        result.insert("action".to_string(), Value::String("accept".to_string()));
        result.insert("entries".to_string(), Value::Array(Vec::new()));
        result.insert("persist".to_string(), Value::Bool(true));
        return Ok(Value::Object(result));
    }
    if selected.as_deref() == Some(decline_consent_label.as_str()) {
        return make("decline", Value::Null, false);
    }
    make("cancel", Value::Null, false)
}

fn edited_preview_questions(request: &Value) -> Result<Value, String> {
    let preview = required_string(request, "preview")?;
    let confirm_action_id = required_string(request, "confirmActionId")?;
    let raw = request
        .get("questions")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut built: Vec<Value> = Vec::with_capacity(raw.len());
    for item in raw {
        let id = required_string(item, "id")?;
        let question = required_string(item, "question")?;
        let updated = if id == confirm_action_id {
            format!("{}\n\n{}", question, preview)
        } else {
            question
        };
        let mut entry = item.clone();
        if let Some(record) = entry.as_object_mut() {
            record.insert("question".to_string(), Value::String(updated));
        }
        built.push(entry);
    }
    let mut result = Map::new();
    result.insert("questions".to_string(), Value::Array(built));
    Ok(Value::Object(result))
}

fn elicitation_consent_question(request: &Value) -> Result<Value, String> {
    let subject = required_string(request, "subject")?;
    let message = required_string(request, "message")?;
    let has_always = field_bool(request, "hasAlways");
    let decision_id = required_string(request, "decisionId")?;
    let allow_once_label = required_string(request, "allowOnceLabel")?;
    let allow_always_label = required_string(request, "allowAlwaysLabel")?;
    let decline_label = required_string(request, "declineLabel")?;
    let header_limit = request
        .get("headerLimit")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())? as usize;
    let prompt_question_limit = request
        .get("promptQuestionLimit")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())? as usize;
    let mut options: Vec<Value> = vec![json!({
        "label": allow_once_label,
        "description": format!("Allow this {} request.", subject),
    })];
    if has_always {
        options.push(json!({
            "label": allow_always_label,
            "description": format!("Remember this access for future {} requests.", subject),
        }));
    }
    options.push(json!({"label": decline_label, "description": "Keep access blocked."}));
    let question = json!({
        "id": decision_id,
        "header": take_chars(&subject, header_limit),
        "question": take_chars(&message, prompt_question_limit),
        "isSecret": false,
        "options": options,
    });
    let mut result = Map::new();
    result.insert("question".to_string(), question);
    Ok(Value::Object(result))
}

fn mcp_sign_in_page_question(request: &Value) -> Result<Value, String> {
    let subject = required_string(request, "subject")?;
    let question_text = required_string(request, "questionText")?;
    let message = optional_string(request, "message")?;
    let done_label = required_string(request, "doneLabel")?;
    let decline_label = required_string(request, "declineLabel")?;
    let done_detail = required_string(request, "doneDetail")?;
    let decline_detail = required_string(request, "declineDetail")?;
    let decision_id = required_string(request, "decisionId")?;
    let header_limit = request
        .get("headerLimit")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())? as usize;
    let prompt_question_limit = request
        .get("promptQuestionLimit")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())? as usize;
    let mut question = json!({
        "id": decision_id,
        "header": take_chars(&subject, header_limit),
        "question": question_text,
        "isSecret": false,
        "options": [
            {"label": done_label, "description": done_detail},
            {"label": decline_label, "description": decline_detail},
        ],
    });
    if let Some(text) = message
        && !text.is_empty()
    {
        question["detail"] = Value::String(take_chars(&text, prompt_question_limit));
    }
    let mut result = Map::new();
    result.insert("question".to_string(), question);
    Ok(Value::Object(result))
}

const DETACHED_PROMPT_NOTE: &str = "The user has not answered yet. The question stays open in the chat, and the answer arrives as the user's next message, which quotes the question. Do not ask it again. End your turn unless other work does not need the answer.";
const USER_MESSAGE_NOTE: &str =
    "The user wrote a new message in this chat instead of answering. Follow that message. If it is not in your input, end your turn: it starts next. Ask again only if you still need the answer.";

fn outcome_envelope(kind: &str, text: String, success: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String(kind.to_string()));
    result.insert("text".to_string(), Value::String(text));
    result.insert("success".to_string(), Value::Bool(success));
    Ok(Value::Object(result))
}

fn detached_prompt_result(request: &Value) -> Result<Value, String> {
    let response_kind = field_str(request, "responseKind").ok_or_else(|| "invalidRequest".to_string())?;
    if response_kind == "user-input" {
        return outcome_envelope("answers-note", DETACHED_PROMPT_NOTE.to_string(), true);
    }
    outcome_envelope(
        "tool",
        format!("{{\"status\":\"waiting\",\"next\":{}}}", json_string(DETACHED_PROMPT_NOTE)),
        true,
    )
}

fn expired_prompt_result(request: &Value) -> Result<Value, String> {
    let response_kind = field_str(request, "responseKind").ok_or_else(|| "invalidRequest".to_string())?;
    match response_kind {
        "mcp-elicitation" => outcome_envelope("cancel", String::new(), false),
        "user-input" => outcome_envelope("answers", String::new(), false),
        _ => outcome_envelope("tool", "The question expired before the user answered.".to_string(), false),
    }
}

fn user_message_prompt_result(request: &Value) -> Result<Value, String> {
    let response_kind = field_str(request, "responseKind").ok_or_else(|| "invalidRequest".to_string())?;
    if response_kind == "user-input" {
        return if field_bool(request, "userInputNote") {
            outcome_envelope("answers-note", USER_MESSAGE_NOTE.to_string(), true)
        } else {
            outcome_envelope("answers", String::new(), true)
        };
    }
    let mut parts: Vec<String> = vec!["\"status\":\"skipped\"".to_string()];
    if let Some(block_id) = optional_string(request, "blockId")?
        && !block_id.is_empty()
    {
        parts.push(format!("\"blockId\":{}", json_string(&block_id)));
    }
    parts.push(format!("\"next\":{}", json_string(USER_MESSAGE_NOTE)));
    outcome_envelope("tool", format!("{{{}}}", parts.join(",")), true)
}

fn ui_block_prompt_result(request: &Value) -> Result<Value, String> {
    let status = field_str(request, "status").ok_or_else(|| "invalidRequest".to_string())?.to_string();
    let block_id = required_string(request, "blockId")?;
    if status == "answered" {
        let response_json = optional_string(request, "responseJson")?
            .ok_or_else(|| "invalidRequest".to_string())?;
        if !response_json.starts_with('{') || !response_json.ends_with('}') {
            return Err("invalidRequest".to_string());
        }
        let mut parts: Vec<String> = vec![
            "\"status\":\"answered\"".to_string(),
            format!("\"blockId\":{}", json_string(&block_id)),
        ];
        let inner = &response_json[1..response_json.len() - 1];
        if !inner.is_empty() {
            parts.push(inner.to_string());
        }
        let preview = optional_string(request, "preview")?;
        let confirm_edit_action_id = required_string(request, "confirmEditActionId")?;
        if let Some(text) = &preview
            && !text.is_empty()
        {
            parts.push(format!("\"preview\":{}", json_string(text)));
            parts.push(format!(
                "\"next\":{}",
                json_string("The user edited the preview. For the chosen action, use this text exactly, not your draft.")
            ));
        }
        if preview.as_ref().is_none_or(|text| text.is_empty()) {
            let action_id = optional_string(request, "responseActionId")?;
            if action_id.as_deref() == Some(confirm_edit_action_id.as_str()) {
                parts.push(format!(
                    "\"next\":{}",
                    json_string("The user wants changes to the preview. Ask what to change.")
                ));
            }
        }
        return outcome_envelope("tool", format!("{{{}}}", parts.join(",")), true);
    }
    if status == "expired" {
        return outcome_envelope(
            "tool",
            format!(
                "{{\"status\":\"expired\",\"blockId\":{},\"next\":{}}}",
                json_string(&block_id),
                json_string("The block closed before the user answered. Ask again only if you still need the answer.")
            ),
            false,
        );
    }
    outcome_envelope(
        "tool",
        format!("{{\"status\":{},\"blockId\":{}}}", json_string(&status), json_string(&block_id)),
        true,
    )
}

fn elicitation_options_op(request: &Value) -> Result<Value, String> {
    let property = request.get("property").and_then(Value::as_object).cloned().unwrap_or_default();
    let label_limit = request.get("labelLimit").and_then(Value::as_i64).unwrap_or(0).max(0) as usize;
    let description_limit = request.get("descriptionLimit").and_then(Value::as_i64).unwrap_or(0).max(0) as usize;
    let text_of = |record: &Map<String, Value>, key: &str| -> Option<String> {
        record.get(key).and_then(Value::as_str).map(|text| text.to_string())
    };
    let slice_utf16 = |text: &str, limit: usize| -> String {
        let units: Vec<u16> = text.encode_utf16().take(limit).collect();
        String::from_utf16_lossy(&units)
    };
    let finish = |options: Option<Vec<Value>>| -> Result<Value, String> {
        let rendered = match options {
            Some(list) => Value::Array(list).to_string(),
            None => "null".to_string(),
        };
        let mut out = Map::new();
        out.insert("value".to_string(), Value::String(rendered));
        Ok(Value::Object(out))
    };
    if let Some(one_of) = property.get("oneOf").and_then(Value::as_array) {
        let mut options: Vec<Value> = Vec::new();
        for entry in one_of {
            let Some(record) = entry.as_object() else {
                continue;
            };
            let Some(value) = text_of(record, "const") else {
                continue;
            };
            if value.is_empty() {
                continue;
            }
            let label_source = text_of(record, "title").unwrap_or_else(|| value.clone());
            options.push(serde_json::json!({
                "label": slice_utf16(&label_source, label_limit),
                "description": slice_utf16(&text_of(record, "description").unwrap_or_default(), description_limit),
            }));
        }
        return finish(Some(options));
    }
    if let Some(enum_values) = property.get("enum").and_then(Value::as_array) {
        let options: Vec<Value> = enum_values
            .iter()
            .filter_map(Value::as_str)
            .map(|value| {
                serde_json::json!({
                    "label": slice_utf16(value, label_limit),
                    "description": "",
                })
            })
            .collect();
        return finish(Some(options));
    }
    if property.get("type").and_then(Value::as_str) == Some("boolean") {
        return finish(Some(vec![
            serde_json::json!({ "label": "Yes", "description": "" }),
            serde_json::json!({ "label": "No", "description": "" }),
        ]));
    }
    finish(None)
}

fn pr_text(record: &Map<String, Value>, key: &str) -> String {
    record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn pr_field(request: &Value, key: &str) -> String {
    request.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn pr_get_string(record: &Map<String, Value>, key: &str) -> Option<String> {
    record.get(key).and_then(Value::as_str).map(|text| text.to_string())
}

fn pr_slice(text: &str, limit: i64) -> String {
    if limit < 0 {
        return String::new();
    }
    text.chars().take(limit as usize).collect()
}

fn pr_limit(request: &Value, key: &str) -> i64 {
    request.get(key).and_then(Value::as_i64).unwrap_or(0)
}

fn pr_elicitation_option_label(request: &Value) -> Result<Value, String> {
    let text = pr_field(request, "text");
    let limit = pr_limit(request, "limit");
    string_result(pr_slice(&text, limit))
}

fn pr_is_elicitation_option_answer(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text = pr_text(&record, "text");
    let limit = pr_limit(request, "limit");
    let answer = record.get("answer").and_then(Value::as_str);
    let matched = match answer {
        Some(answer) => text == answer || pr_slice(&text, limit) == answer,
        None => false,
    };
    string_result(if matched { "true".to_string() } else { "false".to_string() })
}

fn pr_command_text(request: &Value) -> Result<Value, String> {
    let Some(params) = request.get("params").and_then(Value::as_object) else {
        return string_result("null".to_string());
    };
    match params.get("command") {
        Some(Value::String(command)) => string_result(command.clone()),
        Some(Value::Array(items)) => {
            if items.iter().all(|item| item.is_string()) {
                let joined = items
                    .iter()
                    .filter_map(Value::as_str)
                    .collect::<Vec<&str>>()
                    .join(" ");
                string_result(joined)
            } else {
                string_result("null".to_string())
            }
        }
        _ => string_result("null".to_string()),
    }
}

fn pr_prompt_question_detail(request: &Value) -> Result<Value, String> {
    let question = request.get("question").and_then(Value::as_object).cloned().unwrap_or_default();
    let limit = pr_limit(request, "limit");
    let mut out = Map::new();
    if let Some(detail) = pr_get_string(&question, "detail") {
        let trimmed = detail.trim();
        if !trimmed.is_empty() {
            out.insert("detail".to_string(), Value::String(pr_slice(trimmed, limit)));
        }
    }
    string_result(Value::Object(out).to_string())
}

fn pr_url_parts(url: &str) -> Option<(String, String, String, String)> {
    let (scheme, rest) = url.split_once("://")?;
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let tail = &rest[authority_end..];
    if authority.contains('@') {
        return None;
    }
    let (host, port) = if let Some(stripped) = authority.strip_prefix('[') {
        let end = stripped.find(']')?;
        let name = &stripped[..end];
        let after = &stripped[end + 1..];
        let port = after.strip_prefix(':').map(|text| text.to_string());
        (format!("[{}]", name), port)
    } else {
        match authority.rsplit_once(':') {
            Some((name, port)) if !port.is_empty() && port.chars().all(|ch| ch.is_ascii_digit()) => {
                (name.to_string(), Some(port.to_string()))
            }
            _ => (authority.to_string(), None),
        }
    };
    if host.is_empty() {
        return None;
    }
    let mut origin = format!("{}://{}", scheme, host);
    if let Some(port) = &port {
        let is_default = (scheme == "https" && port == "443") || (scheme == "http" && port == "80");
        if !is_default {
            origin = format!("{}:{}", origin, port);
        }
    }
    Some((scheme.to_string(), origin, host, tail.to_string()))
}

fn pr_sign_in_page(request: &Value) -> Result<Value, String> {
    let params = request.get("params").and_then(Value::as_object).cloned().unwrap_or_default();
    let Some(url) = pr_get_string(&params, "url") else {
        return string_result("null".to_string());
    };
    let Some((scheme, origin, _host, tail)) = pr_url_parts(&url) else {
        return string_result("null".to_string());
    };
    if scheme != "https" {
        return string_result("null".to_string());
    }
    let href = format!("{}{}", origin, tail);
    let href = href.replace('(', "%28").replace(')', "%29").replace('`', "%60");
    let address_plain = format!("{}{}", origin, tail.split(['?', '#']).next().unwrap_or(&tail));
    let address = address_plain.replace('`', "%60");
    let mut out = Map::new();
    out.insert("url".to_string(), Value::String(href));
    out.insert("address".to_string(), Value::String(address));
    string_result(Value::Object(out).to_string())
}

fn pr_elicitation_server_name(request: &Value) -> Result<Value, String> {
    let params = request.get("params").and_then(Value::as_object).cloned().unwrap_or_default();
    let name = pr_get_string(&params, "serverName").map(|text| text.trim().to_string()).filter(|text| !text.is_empty());
    let Some(name) = name else {
        return string_result("null".to_string());
    };
    let codex_name = pr_field(request, "codexName");
    let shown = name.strip_prefix("openbot_").map(|text| text.to_string()).unwrap_or_else(|| name.clone());
    let reserved = ["openbot", "openbot_browser"].contains(&name.trim().to_lowercase().as_str());
    let result = if !shown.is_empty() && !reserved && shown != codex_name {
        shown
    } else {
        name
    };
    string_result(result)
}

fn pr_quoted(request: &Value) -> Result<Value, String> {
    let text = pr_field(request, "text");
    let joined = text
        .split('\n')
        .map(|line| format!("> {}", line))
        .collect::<Vec<String>>()
        .join("\n");
    string_result(joined)
}

fn pr_option_string(record: &Map<String, Value>, key: &str) -> Option<String> {
    record.get(key).and_then(Value::as_str).map(|text| text.to_string())
}

fn pr_browser_takeover_notes(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut out = Map::new();
    if record.get("pageReloaded") == Some(&Value::Bool(true)) {
        out.insert(
            "page".to_string(),
            Value::String(pr_text(&record, "pageReloadedText")),
        );
    }
    if let Some(vault) = pr_option_string(&record, "vault") {
        out.insert("vault".to_string(), Value::String(vault));
    }
    if let Some(vault_skipped) = pr_option_string(&record, "vaultSkipped") {
        out.insert("vaultSkipped".to_string(), Value::String(vault_skipped));
    }
    if record.get("signInMissing") == Some(&Value::Bool(true)) {
        out.insert("signIn".to_string(), Value::String("not-received".to_string()));
    }
    if let Some(failed) = record.get("secureInputFailed") {
        if !failed.is_null() {
            let reason = failed.as_str().unwrap_or("");
            let text = if reason.is_empty() {
                "OpenBot could not finish entering the value. The page went to the user.".to_string()
            } else {
                format!(
                    "OpenBot could not finish entering the value. {} The page went to the user.",
                    reason
                )
            };
            out.insert("secureInput".to_string(), Value::String(text));
        }
    }
    string_result(Value::Object(out).to_string())
}

fn pr_completed_takeover_next(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text = if record.get("signInMissing") == Some(&Value::Bool(true)) {
        pr_text(&record, "missingText")
    } else if record.get("signInUnchecked") == Some(&Value::Bool(true)) {
        pr_text(&record, "uncheckedText")
    } else {
        "Take a fresh snapshot and continue the task.".to_string()
    };
    string_result(text)
}

fn pr_browser_takeover_error(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let message = pr_option_string(&record, "message")
        .unwrap_or_else(|| "OpenBot could not create a browser takeover request.".to_string());
    let mut item = Map::new();
    item.insert("type".to_string(), Value::String("inputText".to_string()));
    item.insert("text".to_string(), Value::String(message));
    let mut out = Map::new();
    out.insert("success".to_string(), Value::Bool(false));
    out.insert("contentItems".to_string(), Value::Array(vec![Value::Object(item)]));
    string_result(Value::Object(out).to_string())
}

fn pr_approval_permissions(request: &Value) -> Result<Value, String> {
    let params = request.get("params").and_then(Value::as_object).cloned().unwrap_or_default();
    let permissions = params
        .get("permissions")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let file_system = permissions
        .get("fileSystem")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let read: Vec<Value> = file_system
        .get("read")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter(|item| item.is_string()).cloned().collect())
        .unwrap_or_default();
    let write: Vec<Value> = file_system
        .get("write")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter(|item| item.is_string()).cloned().collect())
        .unwrap_or_default();
    let network_enabled = permissions
        .get("network")
        .and_then(Value::as_object)
        .and_then(|network| network.get("enabled"))
        == Some(&Value::Bool(true));
    let mut fs_out = Map::new();
    fs_out.insert("read".to_string(), Value::Array(read));
    fs_out.insert("write".to_string(), Value::Array(write));
    let mut out = Map::new();
    out.insert("fileSystem".to_string(), Value::Object(fs_out));
    out.insert("network".to_string(), Value::Bool(network_enabled));
    string_result(Value::Object(out).to_string())
}

fn pr_op_elicitation_field_result(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let entries = record.get("entries").and_then(Value::as_array).cloned().unwrap_or_default();
    let required = record
        .get("required")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect::<Vec<String>>())
        .unwrap_or_default();
    let mut content = Map::new();
    for entry in &entries {
        if let Some(id) = entry.get("id").and_then(Value::as_str) {
            content.insert(id.to_string(), entry.get("value").cloned().unwrap_or(Value::Null));
        }
    }
    let missing = required.iter().any(|id| !content.contains_key(id));
    let mut out = Map::new();
    if missing || content.is_empty() {
        out.insert("action".to_string(), Value::String("decline".to_string()));
        out.insert("content".to_string(), Value::Null);
    } else {
        out.insert("action".to_string(), Value::String("accept".to_string()));
        out.insert("content".to_string(), Value::Object(content));
    }
    out.insert("_meta".to_string(), Value::Null);
    let rendered = Value::Object(out).to_string();
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(rendered));
    Ok(Value::Object(result))
}

fn pr_op_vault_request_value(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let field = record.get("field").and_then(Value::as_str).unwrap_or("");
    let null_result = || {
        let mut result = Map::new();
        result.insert("value".to_string(), Value::String("null".to_string()));
        Ok(Value::Object(result))
    };
    if field == "expiry" {
        return match record.get("expiryText").and_then(Value::as_str) {
            Some(text) => {
                let mut result = Map::new();
                result.insert("value".to_string(), Value::String(text.to_string()));
                Ok(Value::Object(result))
            }
            None => null_result(),
        };
    }
    let secret_fields = record
        .get("secretFields")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect::<Vec<String>>())
        .unwrap_or_default();
    if secret_fields.iter().any(|known| known == field) {
        return null_result();
    }
    let args = record.get("args").and_then(Value::as_object).cloned().unwrap_or_default();
    match args.get(field).and_then(Value::as_str) {
        Some(value) if !value.trim().is_empty() => {
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(value.trim().to_string()));
            Ok(Value::Object(result))
        }
        _ => null_result(),
    }
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| "invalidRequest".to_string())?;
    if !serialized.is_ascii() {
        return Err("invalidRequest".to_string());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "vaultRequestValue" => pr_op_vault_request_value(&request),
        "elicitationFieldResult" => pr_op_elicitation_field_result(&request),
        "elicitationOptionLabel" => pr_elicitation_option_label(&request),
        "isElicitationOptionAnswer" => pr_is_elicitation_option_answer(&request),
        "commandText" => pr_command_text(&request),
        "promptQuestionDetail" => pr_prompt_question_detail(&request),
        "mcpSignInPage" => pr_sign_in_page(&request),
        "elicitationServerName" => pr_elicitation_server_name(&request),
        "quoted" => pr_quoted(&request),
        "browserTakeoverNotes" => pr_browser_takeover_notes(&request),
        "completedTakeoverNext" => pr_completed_takeover_next(&request),
        "browserTakeoverError" => pr_browser_takeover_error(&request),
        "approvalPermissions" => pr_approval_permissions(&request),
        "elicitationOptions" => elicitation_options_op(&request),
        "promptQuestionsProblem" => prompt_questions_problem(&request),
        "questionPromptText" => question_prompt_text(&request),
        "promptResolution" => prompt_resolution(&request),
        "dynamicPromptResult" => dynamic_prompt_result(&request),
        "lateAnswerText" => late_answer_text(&request),
        "vaultLateAnswerText" => vault_late_answer_text(&request),
        "declinedMcpElicitationText" => declined_mcp_elicitation_text(&request),
        "secretElicitationField" => secret_elicitation_field(&request),
        "elicitationValue" => elicitation_value(&request),
        "promptQuestions" => prompt_questions_op(&request),
        "mcpToolCallConsent" => mcp_tool_call_consent(&request),
        "codexAppNeedsAutoReview" => codex_app_needs_auto_review(&request),
        "apiKeyPromptResult" => api_key_prompt_result(&request),
        "vaultPromptResult" => vault_prompt_result(&request),
        "locationPromptResult" => location_prompt_result(&request),
        "browserTakeoverLateNotes" => browser_takeover_late_notes(&request),
        "browserTakeoverResult" => browser_takeover_result(&request),
        "browserTakeoverWaitingResult" => browser_takeover_waiting_result(&request),
        "ownerCardWaitingResult" => owner_card_waiting_result(&request),
        "browserTakeoverReleasedResult" => browser_takeover_released_result(&request),
        "browserTakeoverExpiredResult" => browser_takeover_expired_result(&request),
        "browserUserControlResult" => browser_user_control_result(&request),
        "apiKeyFormSpec" => api_key_form_spec(&request),
        "locationFormSpec" => location_form_spec(&request),
        "vaultRequestFormSpec" => vault_request_form_spec(&request, false),
        "vaultRequestFields" => vault_request_form_spec(&request, true),
        "elicitationFieldQuestions" => elicitation_field_questions(&request),
        "mcpElicitationResult" => mcp_elicitation_result(&request),
        "editedPreviewQuestions" => edited_preview_questions(&request),
        "detachedPromptResult" => detached_prompt_result(&request),
        "expiredPromptResult" => expired_prompt_result(&request),
        "userMessagePromptResult" => user_message_prompt_result(&request),
        "uiBlockPromptResult" => ui_block_prompt_result(&request),
        "elicitationConsentQuestion" => elicitation_consent_question(&request),
        "mcpSignInPageQuestion" => mcp_sign_in_page_question(&request),
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_prompts_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_prompts_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }.to_str().map_err(|_| "invalidRequest".to_string())?;
        let value: Value = serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
        match run(value) {
            Ok(result) => Ok(serde_json::json!({ "ok": true, "result": result }).to_string()),
            Err(code) => Ok(serde_json::json!({ "ok": false, "code": code }).to_string()),
        }
    });
    let answer = match caught {
        Ok(Ok(text)) => text,
        Ok(Err(code)) => serde_json::json!({ "ok": false, "code": code }).to_string(),
        Err(_) => serde_json::json!({ "ok": false, "code": "internal" }).to_string(),
    };
    let bytes = answer.as_bytes();
    if bytes.len() + 1 > out_len {
        return 2;
    }
    let target = unsafe { std::slice::from_raw_parts_mut(out as *mut u8, out_len) };
    target[..bytes.len()].copy_from_slice(bytes);
    target[bytes.len()] = 0;
    0
}
