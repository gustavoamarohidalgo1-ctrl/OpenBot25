use ring::rand::{SecureRandom, SystemRandom};
use crate::utf16_text::{utf16_head, utf16_len};
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

fn js_len(text: &str) -> usize {
    utf16_len(text)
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
    utf16_head(text, count).to_string()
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
    if trimmed.is_empty() {
        return Ok(Some(0.0));
    }
    let number = if decimal_form(trimmed) {
        trimmed.parse::<f64>().ok()
    } else {
        prefixed_integer(trimmed)
    };
    Ok(number.filter(|value| value.is_finite()))
}

fn prefixed_integer(text: &str) -> Option<f64> {
    let radix = match text.get(..2)? {
        "0x" | "0X" => 16,
        "0o" | "0O" => 8,
        "0b" | "0B" => 2,
        _ => return None,
    };
    let digits = &text[2..];
    if digits.is_empty() {
        return None;
    }
    digits.chars().try_fold(0.0, |total, digit| {
        Some(total * f64::from(radix) + f64::from(digit.to_digit(radix)?))
    })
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
        utf16_head(text, limit).to_string()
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
    utf16_head(text, limit as usize).to_string()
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

fn encode_parens(text: &str) -> String {
    let mut out = String::new();
    for character in text.chars() {
        match character {
            '(' => out.push_str("%28"),
            ')' => out.push_str("%29"),
            '`' => out.push_str("%60"),
            _ => out.push(character),
        }
    }
    out
}

fn encode_backticks(text: &str) -> String {
    text.replace('`', "%60")
}

fn percent_encode(text: &str, query: bool) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        let encode = byte <= 0x1F
            || byte >= 0x7F
            || matches!(byte, b' ' | b'"' | b'<' | b'>' | b'`' | b'{' | b'}')
            || (query && byte == b'\'');
        if encode {
            out.push_str(&format!("%{byte:02X}"));
        } else {
            out.push(byte as char);
        }
    }
    out
}

struct UrlFields {
    href: String,
    protocol: String,
    hostname: String,
    has_username: bool,
    has_password: bool,
    origin: String,
    pathname: String,
}

fn parse_url_fields(input: &str) -> Option<UrlFields> {
    let cleaned: String = input.chars().filter(|ch| !matches!(ch, '\t' | '\n' | '\r')).collect();
    let trimmed = cleaned.trim_matches(|ch: char| ch <= ' ');
    let colon = trimmed.find(':')?;
    let scheme_raw = &trimmed[..colon];
    let mut scheme_chars = scheme_raw.chars();
    if !scheme_chars.next().is_some_and(|ch| ch.is_ascii_alphabetic())
        || !scheme_chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.'))
    {
        return None;
    }
    let scheme = scheme_raw.to_lowercase();
    let special = matches!(scheme.as_str(), "http" | "https" | "ws" | "wss" | "ftp" | "file");
    let protocol = format!("{scheme}:");
    let rest = &trimmed[colon + 1..];
    if !special {
        let (before_fragment, fragment) = match rest.split_once('#') {
            Some((head, tail)) => (head, Some(tail)),
            None => (rest, None),
        };
        let (path, query) = match before_fragment.split_once('?') {
            Some((head, tail)) => (head, Some(tail)),
            None => (before_fragment, None),
        };
        let encoded_path = percent_encode(path, false);
        let mut href = format!("{scheme}:{encoded_path}");
        if let Some(query) = query.filter(|value| !value.is_empty()) {
            href.push('?');
            href.push_str(&percent_encode(query, false));
        }
        if let Some(fragment) = fragment {
            href.push('#');
            href.push_str(&percent_encode(fragment, false));
        }
        return Some(UrlFields {
            href,
            protocol,
            hostname: String::new(),
            has_username: false,
            has_password: false,
            origin: "null".to_string(),
            pathname: encoded_path,
        });
    }
    let mut authority_and_path = rest;
    while let Some(stripped) = authority_and_path.strip_prefix(['/', '\\']) {
        authority_and_path = stripped;
    }
    let authority_end = authority_and_path
        .find(['/', '\\', '?', '#'])
        .unwrap_or(authority_and_path.len());
    let authority = &authority_and_path[..authority_end];
    let tail = &authority_and_path[authority_end..];
    let (userinfo, hostport) = match authority.rsplit_once('@') {
        Some((info, host)) => (Some(info), host),
        None => (None, authority),
    };
    let (has_username, has_password) = match userinfo {
        Some(info) => {
            let (name, password) = match info.split_once(':') {
                Some((name, password)) => (name, Some(password)),
                None => (info, None),
            };
            (!name.is_empty(), password.is_some_and(|value| !value.is_empty()))
        }
        None => (false, false),
    };
    let (host_raw, port_raw) = if let Some(end) = hostport.find(']') {
        let (host, after) = hostport.split_at(end + 1);
        (host, after.strip_prefix(':'))
    } else {
        match hostport.rsplit_once(':') {
            Some((host, port)) if port.chars().all(|ch| ch.is_ascii_digit()) => (host, Some(port)),
            _ => (hostport, None),
        }
    };
    if host_raw.is_empty() && scheme != "file" {
        return None;
    }
    if host_raw.bytes().any(|byte| {
        byte <= b' '
            || matches!(byte, b'#' | b'<' | b'>' | b'?' | b'@' | b'[' | b']' | b'\\' | b'^' | b'|')
    }) && !host_raw.starts_with('[')
    {
        return None;
    }
    let host = host_raw.to_lowercase();
    let hostname = host
        .strip_prefix('[')
        .and_then(|value| value.strip_suffix(']'))
        .unwrap_or(&host)
        .to_string();
    let default_port: Option<u32> = match scheme.as_str() {
        "http" | "ws" => Some(80),
        "https" | "wss" => Some(443),
        "ftp" => Some(21),
        _ => None,
    };
    let port_text = port_raw.filter(|value| !value.is_empty());
    let port_value: Option<u32> = match port_text {
        Some(text) => {
            let value: u32 = text.parse().ok()?;
            if value > 65535 {
                return None;
            }
            Some(value)
        }
        None => None,
    };
    let (path_raw, query, fragment) = {
        let normalized: String = tail.chars().map(|ch| if ch == '\\' { '/' } else { ch }).collect();
        let (before_fragment, fragment) = match normalized.split_once('#') {
            Some((head, tail)) => (head, Some(tail.to_string())),
            None => (normalized.as_str(), None),
        };
        match before_fragment.split_once('?') {
            Some((head, tail)) => (head.to_string(), Some(tail.to_string()), fragment),
            None => (before_fragment.to_string(), None, fragment),
        }
    };
    let mut segments: Vec<String> = Vec::new();
    let parts: Vec<&str> = path_raw.split('/').collect();
    for (index, segment) in parts.iter().enumerate() {
        let lowered = segment.to_lowercase();
        let is_dot = *segment == "." || lowered == "%2e";
        let is_dotdot = *segment == ".." || lowered == "%2e%2e" || lowered == ".%2e" || lowered == "%2e.";
        if is_dotdot {
            segments.pop();
            if index == parts.len() - 1 {
                segments.push(String::new());
            }
        } else if is_dot {
            if index == parts.len() - 1 {
                segments.push(String::new());
            }
        } else {
            segments.push(percent_encode(segment, false));
        }
    }
    let mut path = segments.join("/");
    if path.is_empty() {
        path = "/".to_string();
    }
    let userinfo_text = userinfo.map(|info| format!("{}@", percent_encode(info, false))).unwrap_or_default();
    let port_serialized = match port_value.filter(|value| Some(*value) != default_port) {
        Some(value) => format!(":{value}"),
        None => String::new(),
    };
    let origin = format!("{scheme}://{host}{port_serialized}");
    let mut href = format!("{scheme}://{userinfo_text}{host}{port_serialized}{path}");
    if let Some(query) = &query {
        href.push('?');
        href.push_str(&percent_encode(query, true));
    }
    if let Some(fragment) = &fragment {
        href.push('#');
        href.push_str(&percent_encode(fragment, false));
    }
    Some(UrlFields { href, protocol, hostname, has_username, has_password, origin, pathname: path })
}

fn page_for_params(params: &Value) -> Option<(String, String)> {
    let url = params.get("url").and_then(Value::as_str)?;
    let fields = parse_url_fields(url)?;
    if fields.protocol != "https:"
        || fields.hostname.is_empty()
        || fields.has_username
        || fields.has_password
    {
        return None;
    }
    Some((
        encode_parens(&fields.href),
        encode_backticks(&format!("{}{}", fields.origin, fields.pathname)),
    ))
}

fn pr_sign_in_page(request: &Value) -> Result<Value, String> {
    let params = request.get("params").and_then(Value::as_object).cloned().unwrap_or_default();
    let Some(url) = pr_get_string(&params, "url") else {
        return string_result("null".to_string());
    };
    let Some(fields) = parse_url_fields(&url) else {
        return string_result("null".to_string());
    };
    if fields.protocol != "https:"
        || fields.hostname.is_empty()
        || fields.has_username
        || fields.has_password
    {
        return string_result("null".to_string());
    }
    let mut out = Map::new();
    out.insert("url".to_string(), Value::String(encode_parens(&fields.href)));
    out.insert(
        "address".to_string(),
        Value::String(encode_backticks(&format!("{}{}", fields.origin, fields.pathname))),
    );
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
    if let Some(failed) = record.get("secureInputFailed")
        && !failed.is_null() {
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

fn prompt_question_fields(raw: &Value) -> Result<Value, String> {
    let id = required_string(raw, "id")?;
    let header = required_string(raw, "header")?;
    let question = required_string(raw, "question")?;
    let options = match raw.get("options") {
        None | Some(Value::Null) => Value::Null,
        Some(Value::Array(items)) => {
            let mut mapped = Vec::with_capacity(items.len());
            for item in items {
                mapped.push(json!({
                    "label": required_string(item, "label")?,
                    "description": required_string(item, "description")?,
                }));
            }
            Value::Array(mapped)
        }
        Some(_) => return Err("invalidRequest".to_string()),
    };
    Ok(json!({"id": id, "header": header, "question": question, "options": options}))
}

fn question_prompt_text_all(request: &Value) -> Result<Value, String> {
    let raw = request
        .get("questions")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut mapped = Vec::with_capacity(raw.len());
    for item in raw {
        mapped.push(prompt_question_fields(item)?);
    }
    let resolution = request.get("resolution");
    let responses_map = resolution
        .filter(|value| value.get("status").and_then(Value::as_str) == Some("answered"))
        .and_then(|value| value.get("responses"))
        .and_then(Value::as_object);
    let mut responses = Vec::with_capacity(mapped.len());
    for item in &mapped {
        let id = item.get("id").and_then(Value::as_str).unwrap_or("");
        let response = responses_map.and_then(|map| map.get(id));
        match response {
            None => responses.push(Value::Null),
            Some(value) => {
                let status = value.get("status").and_then(Value::as_str).unwrap_or("");
                let answers = if status == "answered" {
                    value.get("answers").cloned().unwrap_or(Value::Null)
                } else {
                    Value::Null
                };
                let is_secret = request
                    .get("questions")
                    .and_then(Value::as_array)
                    .and_then(|list| list.iter().find(|entry| entry.get("id").and_then(Value::as_str) == Some(id)))
                    .map(|entry| entry.get("isSecret") == Some(&Value::Bool(true)))
                    .unwrap_or(false);
                responses.push(json!({"status": status, "isSecret": is_secret, "answers": answers}));
            }
        }
    }
    question_prompt_text(&json!({
        "questions": mapped,
        "hasResponses": responses_map.is_some(),
        "responses": responses,
    }))
}

fn prompt_resolution_all(request: &Value) -> Result<Value, String> {
    let raw = request
        .get("questions")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let answers = request
        .get("answers")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut mapped = Vec::with_capacity(raw.len());
    let mut answers_by_question = Vec::with_capacity(raw.len());
    let mut secret_flags = Vec::with_capacity(raw.len());
    for item in raw {
        mapped.push(prompt_question_fields(item)?);
        let id = required_string(item, "id")?;
        let list = answers
            .get(&id)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        answers_by_question.push(json!(list));
        secret_flags.push(Value::Bool(item.get("isSecret") == Some(&Value::Bool(true))));
    }
    let result = prompt_resolution(&json!({
        "questions": mapped,
        "hasAnswers": !answers.is_empty(),
        "answersByQuestion": answers_by_question,
        "secretFlags": secret_flags,
    }))?;
    if result.get("status").and_then(Value::as_str) == Some("cancelled") {
        return value_result(json!({"status": "cancelled"}));
    }
    let responses = result
        .get("responses")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut by_id = Map::new();
    for entry in responses {
        let id = required_string(entry, "id")?;
        let value = if entry.get("skipped") == Some(&Value::Bool(true)) {
            json!({"status": "skipped"})
        } else {
            let answers = entry.get("answers").cloned().unwrap_or(Value::Null);
            if answers.is_null() {
                json!({"status": "answered"})
            } else {
                json!({"status": "answered", "answers": answers})
            }
        };
        by_id.insert(id, value);
    }
    value_result(json!({"status": "answered", "responses": by_id}))
}

fn dynamic_prompt_result_all(request: &Value) -> Result<Value, String> {
    let raw = request
        .get("questions")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let answers = request
        .get("answers")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut mapped = Vec::with_capacity(raw.len());
    let mut answers_by_question = Vec::with_capacity(raw.len());
    for item in raw {
        mapped.push(prompt_question_fields(item)?);
        let id = required_string(item, "id")?;
        let list = answers
            .get(&id)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        answers_by_question.push(json!(list));
    }
    let result = dynamic_prompt_result(&json!({
        "questions": mapped,
        "answersByQuestion": answers_by_question,
    }))?;
    let text = result
        .get("value")
        .and_then(Value::as_str)
        .ok_or_else(|| "invalidRequest".to_string())?;
    value_result(json!({
        "success": true,
        "contentItems": [{"type": "inputText", "text": text}],
    }))
}

fn late_answer_text_all(request: &Value) -> Result<Value, String> {
    let raw = request
        .get("questions")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let answers = request
        .get("answers")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut mapped = Vec::with_capacity(raw.len());
    let mut answers_by_question = Vec::with_capacity(raw.len());
    for item in raw {
        mapped.push(prompt_question_fields(item)?);
        let id = required_string(item, "id")?;
        let list = answers
            .get(&id)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        answers_by_question.push(json!(list));
    }
    late_answer_text(&json!({
        "questions": mapped,
        "answersByQuestion": answers_by_question,
    }))
}

fn new_uuid() -> Result<String, String> {
    let mut bytes = [0u8; 16];
    SystemRandom::new().fill(&mut bytes).map_err(|_| "internal".to_string())?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex = bytes.iter().map(|byte| format!("{byte:02x}")).collect::<String>();
    Ok(format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    ))
}

fn prompt_questions_all(request: &Value) -> Result<Value, String> {
    let limit = request
        .get("limit")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let raw = request
        .get("params")
        .and_then(Value::as_object)
        .and_then(|params| params.get("questions"))
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let filtered: Vec<&Value> = raw.iter().filter(|entry| entry.is_object()).collect();
    let ids: Vec<String> = match request.get("ids").and_then(Value::as_array) {
        Some(ids) => {
            if ids.len() != filtered.len() {
                return Err("invalidRequest".to_string());
            }
            ids.iter()
                .map(|entry| {
                    entry
                        .as_str()
                        .map(str::to_string)
                        .ok_or_else(|| "invalidRequest".to_string())
                })
                .collect::<Result<Vec<String>, String>>()?
        }
        None => {
            let mut generated = Vec::with_capacity(filtered.len());
            for question in &filtered {
                match question.get("id") {
                    Some(Value::String(id)) => generated.push(id.clone()),
                    _ => generated.push(new_uuid()?),
                }
            }
            generated
        }
    };
    let mut raw_questions = Vec::with_capacity(filtered.len());
    for (index, question) in filtered.iter().enumerate() {
        let id = &ids[index];
        let options = match question.get("options") {
            Some(Value::Array(items)) => Some(Value::Array(
                items
                    .iter()
                    .filter(|item| item.is_object())
                    .map(|item| {
                        json!({
                            "label": item.get("label").and_then(Value::as_str),
                            "description": item.get("description").and_then(Value::as_str),
                        })
                    })
                    .collect(),
            )),
            _ => None,
        };
        let mut entry = Map::new();
        entry.insert("id".to_string(), Value::String(id.clone()));
        if let Some(header) = question.get("header").and_then(Value::as_str) {
            entry.insert("header".to_string(), Value::String(header.to_string()));
        }
        if let Some(question_text) = question.get("question").and_then(Value::as_str) {
            entry.insert("question".to_string(), Value::String(question_text.to_string()));
        }
        if let Some(detail) = question.get("detail").and_then(Value::as_str) {
            entry.insert("detail".to_string(), Value::String(detail.to_string()));
        }
        entry.insert(
            "isSecret".to_string(),
            Value::Bool(question.get("isSecret") == Some(&Value::Bool(true))),
        );
        if let Some(options) = options {
            entry.insert("options".to_string(), options);
        }
        if question.get("multiSelect") == Some(&Value::Bool(true)) {
            entry.insert("multiSelect".to_string(), Value::Bool(true));
        }
        raw_questions.push(Value::Object(entry));
    }
    prompt_questions_op(&json!({
        "rawQuestions": raw_questions,
        "promptQuestionLimit": limit,
    }))
}

fn mcp_tool_call_consent_all(request: &Value) -> Result<Value, String> {
    let params = request
        .get("params")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let properties = params
        .get("requestedSchema")
        .and_then(Value::as_object)
        .and_then(|schema| schema.get("properties"))
        .and_then(Value::as_object);
    let approval_kind = params
        .get("_meta")
        .and_then(Value::as_object)
        .and_then(|meta| meta.get("codex_approval_kind"))
        .and_then(Value::as_str);
    mcp_tool_call_consent(&json!({
        "mode": params.get("mode").and_then(Value::as_str).unwrap_or("form"),
        "hasProperties": properties.is_some(),
        "propertyCount": properties.map(|value| value.len()).unwrap_or(0),
        "approvalKind": approval_kind,
    }))
}

fn codex_app_needs_auto_review_all(request: &Value) -> Result<Value, String> {
    let item = request
        .get("item")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut texts: Vec<Value> = Vec::new();
    if let Some(message) = item
        .get("error")
        .and_then(Value::as_object)
        .and_then(|error| error.get("message"))
        .and_then(Value::as_str)
    {
        texts.push(Value::String(message.to_string()));
    }
    if let Some(content) = item
        .get("result")
        .and_then(Value::as_object)
        .and_then(|result| result.get("content"))
        .and_then(Value::as_array)
    {
        for part in content {
            if let Some(text) = part.get("text").and_then(Value::as_str) {
                texts.push(Value::String(text.to_string()));
            }
        }
    }
    codex_app_needs_auto_review(&json!({
        "itemType": item.get("type").and_then(Value::as_str),
        "server": item.get("server").and_then(Value::as_str),
        "status": item.get("status").and_then(Value::as_str),
        "texts": texts,
    }))
}

fn template_replace(template: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        if let Some(close) = after.find('}') {
            let key = &after[..close];
            if let Some((_, value)) = values.iter().find(|(name, _)| *name == key) {
                out.push_str(value);
                rest = &after[close + 1..];
                continue;
            }
        }
        out.push('{');
        rest = after;
    }
    out.push_str(rest);
    out
}

fn elicitation_server_name(params: &Value, codex_name: &str) -> Option<String> {
    let raw = params.get("serverName").and_then(Value::as_str)?.trim();
    if raw.is_empty() {
        return None;
    }
    let name = raw.to_string();
    let shown = name.strip_prefix("openbot_").unwrap_or(&name);
    let reserved = ["openbot", "openbot_browser"].contains(&name.to_lowercase().as_str());
    if !shown.is_empty() && !reserved && shown != codex_name {
        Some(shown.to_string())
    } else {
        Some(name)
    }
}

fn must_str<'a>(object: &'a Value, field: &str) -> Result<&'a str, String> {
    field_str(object, field).ok_or_else(|| "invalidRequest".to_string())
}

fn must_limit(object: &Value, field: &str) -> Result<usize, String> {
    object
        .get(field)
        .and_then(Value::as_u64)
        .map(|value| value as usize)
        .ok_or_else(|| "invalidRequest".to_string())
}

fn questions_valid(questions: &[Value], limits: &Value) -> Result<bool, String> {
    let result = prompt_questions_problem(&json!({"questions": questions, "limits": limits}))?;
    Ok(result.get("value").is_some_and(Value::is_null))
}

struct ConsentLabels<'a> {
    decision_id: &'a str,
    allow_once: &'a str,
    allow_always: &'a str,
    decline: &'a str,
    header_limit: usize,
    question_limit: usize,
}

fn build_consent_question(
    params: &Value,
    server_name: Option<&str>,
    labels: &ConsentLabels,
) -> Result<Value, String> {
    let Some(message) = params
        .get("message")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
    else {
        return Ok(Value::Null);
    };
    let subject = if server_name == Some("computer_use") {
        "Computer Use"
    } else {
        server_name.unwrap_or("this plugin")
    };
    let has_always = params
        .get("_meta")
        .and_then(Value::as_object)
        .and_then(|meta| meta.get("persist"))
        .and_then(Value::as_array)
        .is_some_and(|items| items.iter().any(|item| item.as_str() == Some("always")));
    let result = elicitation_consent_question(&json!({
        "subject": subject,
        "message": message,
        "hasAlways": has_always,
        "decisionId": labels.decision_id,
        "allowOnceLabel": labels.allow_once,
        "allowAlwaysLabel": labels.allow_always,
        "declineLabel": labels.decline,
        "headerLimit": labels.header_limit,
        "promptQuestionLimit": labels.question_limit,
    }))?;
    Ok(result.get("question").cloned().unwrap_or(Value::Null))
}

struct SignInLabels<'a> {
    question_template: &'a str,
    done_label: &'a str,
    decline_label: &'a str,
    done_detail: &'a str,
    decline_detail: &'a str,
    decision_id: &'a str,
    header_limit: usize,
    question_limit: usize,
}

fn build_sign_in_question(
    params: &Value,
    server_name: Option<&str>,
    labels: &SignInLabels,
) -> Result<Value, String> {
    let Some((url, address)) = page_for_params(params) else {
        return Ok(Value::Null);
    };
    let Some(name) = server_name.map(str::trim).filter(|text| !text.is_empty()) else {
        return Ok(Value::Null);
    };
    if name == "codex_apps" {
        return Ok(Value::Null);
    }
    let subject = if name == "computer_use" { "Computer Use" } else { name };
    let question_text = template_replace(
        labels.question_template,
        &[("name", subject), ("url", &url), ("address", &address)],
    );
    let mut question = Map::new();
    question.insert("id".to_string(), Value::String(labels.decision_id.to_string()));
    question.insert("header".to_string(), Value::String(take_chars(subject, labels.header_limit)));
    question.insert("question".to_string(), Value::String(question_text));
    if let Some(message) = params
        .get("message")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
    {
        question.insert("detail".to_string(), Value::String(take_chars(message, labels.question_limit)));
    }
    question.insert("isSecret".to_string(), Value::Bool(false));
    question.insert(
        "options".to_string(),
        Value::Array(vec![
            json!({"label": labels.done_label, "description": labels.done_detail}),
            json!({"label": labels.decline_label, "description": labels.decline_detail}),
        ]),
    );
    Ok(Value::Object(question))
}

fn declined_mcp_elicitation_text_all(request: &Value) -> Result<Value, String> {
    let params = request.get("params").cloned().unwrap_or(Value::Null);
    let server_name = elicitation_server_name(&params, "codex_apps");
    let sign_in = params.get("mode").and_then(Value::as_str) == Some("url");
    let app_name = params
        .get("_meta")
        .and_then(Value::as_object)
        .and_then(|meta| meta.get("_codex_apps"))
        .and_then(Value::as_object)
        .and_then(|codex| codex.get("connector_auth_failure"))
        .and_then(Value::as_object)
        .and_then(|failure| failure.get("connector_name"))
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty());
    declined_mcp_elicitation_text(&json!({
        "serverName": server_name,
        "signIn": sign_in,
        "appName": app_name,
        "computerUseServerName": "computer_use",
        "computerUseLabel": "Computer Use",
    }))
}

fn elicitation_consent_question_all(request: &Value) -> Result<Value, String> {
    let params = request.get("params").cloned().unwrap_or(Value::Null);
    let server_name = request.get("serverName").and_then(Value::as_str);
    let labels = ConsentLabels {
        decision_id: must_str(request, "decisionId")?,
        allow_once: must_str(request, "allowOnceLabel")?,
        allow_always: must_str(request, "allowAlwaysLabel")?,
        decline: must_str(request, "declineLabel")?,
        header_limit: must_limit(request, "headerLimit")?,
        question_limit: must_limit(request, "promptQuestionLimit")?,
    };
    let question = build_consent_question(&params, server_name, &labels)?;
    Ok(json!({"question": question}))
}

fn mcp_sign_in_page_question_all(request: &Value) -> Result<Value, String> {
    let params = request.get("params").cloned().unwrap_or(Value::Null);
    let server_name = request.get("serverName").and_then(Value::as_str);
    let labels = SignInLabels {
        question_template: must_str(request, "questionTextTemplate")?,
        done_label: must_str(request, "doneLabel")?,
        decline_label: must_str(request, "declineLabel")?,
        done_detail: must_str(request, "doneDetail")?,
        decline_detail: must_str(request, "declineDetail")?,
        decision_id: must_str(request, "decisionId")?,
        header_limit: must_limit(request, "headerLimit")?,
        question_limit: must_limit(request, "promptQuestionLimit")?,
    };
    let question = build_sign_in_question(&params, server_name, &labels)?;
    Ok(json!({"question": question}))
}

fn build_elicitation_field_questions(
    params: &Value,
    subject: &str,
    limits: &Value,
    more_options_template: &str,
) -> Result<Vec<Value>, String> {
    let empty = Map::new();
    let properties = params
        .get("requestedSchema")
        .and_then(Value::as_object)
        .and_then(|schema| schema.get("properties"))
        .and_then(Value::as_object)
        .unwrap_or(&empty);
    let mut pre_resolved = Vec::new();
    for (index, (id, property)) in properties.iter().enumerate() {
        let Some(record) = property.as_object() else {
            continue;
        };
        let mut item = record.clone();
        item.insert("id".to_string(), Value::String(id.clone()));
        item.insert("index".to_string(), json!(index));
        let enum_values = match record.get("enum") {
            Some(Value::Array(items)) => Value::Array(
                items
                    .iter()
                    .filter_map(|entry| entry.as_str().map(|text| Value::String(text.to_string())))
                    .collect(),
            ),
            _ => Value::Null,
        };
        item.insert("enumValues".to_string(), enum_values);
        pre_resolved.push(Value::Object(item));
    }
    let message = params
        .get("message")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty());
    let result = elicitation_field_questions(&json!({
        "subject": subject,
        "message": message,
        "limits": limits,
        "properties": pre_resolved,
    }))?;
    let raw_questions = result
        .get("questions")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let limit = limits
        .get("promptQuestion")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())? as usize;
    let mut built = Vec::with_capacity(raw_questions.len());
    for entry in raw_questions {
        let id = must_str(entry, "id")?.to_string();
        let header = must_str(entry, "header")?.to_string();
        let question = must_str(entry, "question")?.to_string();
        let hidden_labels = entry
            .get("hiddenLabels")
            .and_then(Value::as_array)
            .ok_or_else(|| "invalidRequest".to_string())?;
        let hidden_text = if hidden_labels.is_empty() {
            None
        } else {
            let options = hidden_labels
                .iter()
                .filter_map(Value::as_str)
                .collect::<Vec<&str>>()
                .join(", ");
            Some(template_replace(more_options_template, &[("options", &options)]))
        };
        let message_part = entry
            .get("messagePart")
            .and_then(Value::as_str)
            .filter(|text| !text.is_empty());
        let hidden_filtered = hidden_text.as_deref().filter(|text| !text.is_empty());
        let detail = match (message_part, hidden_filtered) {
            (Some(first), Some(second)) => Some(format!("{first} {second}")),
            (Some(first), None) => Some(first.to_string()),
            (None, Some(second)) => Some(second.to_string()),
            (None, None) => None,
        };
        let mut out = Map::new();
        out.insert("id".to_string(), Value::String(id));
        out.insert("header".to_string(), Value::String(header));
        out.insert("question".to_string(), Value::String(question));
        if let Some(text) = detail.filter(|text| !text.is_empty()) {
            out.insert("detail".to_string(), Value::String(take_chars(&text, limit)));
        }
        out.insert(
            "isSecret".to_string(),
            Value::Bool(entry.get("isSecret") == Some(&Value::Bool(true))),
        );
        out.insert("options".to_string(), entry.get("options").cloned().unwrap_or(Value::Null));
        built.push(Value::Object(out));
    }
    Ok(built)
}

fn elicitation_field_questions_all(request: &Value) -> Result<Value, String> {
    let params = request.get("params").cloned().unwrap_or(Value::Null);
    let subject = must_str(request, "subject")?;
    let limits = request.get("limits").ok_or_else(|| "invalidRequest".to_string())?;
    let more_options_template = must_str(request, "moreOptionsTemplate")?;
    let questions = build_elicitation_field_questions(&params, subject, limits, more_options_template)?;
    Ok(json!({"questions": questions}))
}

fn mcp_elicitation_questions_all(request: &Value) -> Result<Value, String> {
    let params = request.get("params").cloned().unwrap_or(Value::Null);
    let limits = request.get("limits").ok_or_else(|| "invalidRequest".to_string())?;
    let server_name = elicitation_server_name(&params, "codex_apps");
    let mode = params.get("mode").and_then(Value::as_str).unwrap_or("form");
    let invalid = || json!({"questions": Value::Null});
    if mode == "url" {
        let labels = SignInLabels {
            question_template: must_str(request, "questionTextTemplate")?,
            done_label: must_str(request, "doneLabel")?,
            decline_label: must_str(request, "signInDeclineLabel")?,
            done_detail: must_str(request, "doneDetail")?,
            decline_detail: must_str(request, "declineDetail")?,
            decision_id: must_str(request, "decisionId")?,
            header_limit: must_limit(request, "headerLimit")?,
            question_limit: must_limit(request, "promptQuestionLimit")?,
        };
        let question = build_sign_in_question(&params, server_name.as_deref(), &labels)?;
        if question.is_null() {
            return Ok(invalid());
        }
        let questions = vec![question];
        return Ok(if questions_valid(&questions, limits)? {
            json!({"questions": questions})
        } else {
            invalid()
        });
    }
    let properties = params
        .get("requestedSchema")
        .and_then(Value::as_object)
        .and_then(|schema| schema.get("properties"))
        .and_then(Value::as_object);
    if (mode != "form" && mode != "openai/form") || properties.is_none() {
        return Ok(invalid());
    }
    if properties.is_some_and(Map::is_empty) {
        let labels = ConsentLabels {
            decision_id: must_str(request, "decisionId")?,
            allow_once: must_str(request, "allowOnceLabel")?,
            allow_always: must_str(request, "allowAlwaysLabel")?,
            decline: must_str(request, "consentDeclineLabel")?,
            header_limit: must_limit(request, "headerLimit")?,
            question_limit: must_limit(request, "promptQuestionLimit")?,
        };
        let question = build_consent_question(&params, server_name.as_deref(), &labels)?;
        let questions = if question.is_null() { Vec::new() } else { vec![question] };
        return Ok(if questions_valid(&questions, limits)? {
            json!({"questions": questions})
        } else {
            invalid()
        });
    }
    let subject = server_name.as_deref().unwrap_or("This plugin");
    let more_options_template = must_str(request, "moreOptionsTemplate")?;
    let questions = build_elicitation_field_questions(&params, subject, limits, more_options_template)?;
    Ok(if questions_valid(&questions, limits)? {
        json!({"questions": questions})
    } else {
        invalid()
    })
}

fn parsed_number_for_all(request: &Value) -> Result<Value, String> {
    let property = request.get("property").and_then(Value::as_object);
    let answers = field_strings(request, "answers")?;
    let result = parsed_number_for(property, &answers)?;
    Ok(json!({"value": result}))
}

fn elicitation_property_field_all(request: &Value) -> Result<Value, String> {
    let value = match request.get("property") {
        Some(Value::Object(property)) => {
            let kind = property
                .get("type")
                .and_then(Value::as_str)
                .map(|text| Value::String(text.to_string()))
                .unwrap_or(Value::Null);
            let one_of = match property.get("oneOf") {
                Some(Value::Array(items)) => Value::Array(
                    items
                        .iter()
                        .filter_map(Value::as_object)
                        .map(|option| {
                            json!({
                                "const": option.get("const").and_then(Value::as_str),
                                "title": option.get("title").and_then(Value::as_str),
                            })
                        })
                        .collect(),
                ),
                _ => Value::Null,
            };
            let enum_values = match property.get("enum") {
                Some(Value::Array(items)) => Value::Array(
                    items
                        .iter()
                        .filter_map(|item| item.as_str().map(|text| Value::String(text.to_string())))
                        .collect(),
                ),
                _ => Value::Null,
            };
            json!({"type": kind, "oneOf": one_of, "enumValues": enum_values})
        }
        _ => Value::Null,
    };
    Ok(json!({"value": value}))
}

fn mcp_elicitation_result_all(request: &Value) -> Result<Value, String> {
    let params = request.get("params").cloned().unwrap_or(Value::Null);
    let answers = request.get("answers").cloned().unwrap_or(Value::Null);
    let properties = params
        .get("requestedSchema")
        .and_then(Value::as_object)
        .and_then(|schema| schema.get("properties"))
        .and_then(Value::as_object);
    let persist_always = params
        .get("_meta")
        .and_then(Value::as_object)
        .and_then(|meta| meta.get("persist"))
        .and_then(Value::as_array)
        .is_some_and(|items| items.iter().any(|item| item.as_str() == Some("always")));
    let selected = answers
        .as_object()
        .and_then(|map| map.get("mcp-elicitation-decision"))
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .cloned()
        .unwrap_or(Value::Null);
    let required_ids = params
        .get("requestedSchema")
        .and_then(Value::as_object)
        .and_then(|schema| schema.get("required"))
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(|text| Value::String(text.to_string()))
                .collect::<Vec<Value>>()
        })
        .unwrap_or_default();
    let mode = params
        .get("mode")
        .and_then(Value::as_str)
        .map(|text| Value::String(text.to_string()))
        .unwrap_or(Value::Null);
    let properties_value = properties
        .map(|props| Value::Object(props.clone()))
        .unwrap_or(Value::Null);
    let result = mcp_elicitation_result(&json!({
        "mode": mode,
        "selected": selected,
        "doneLabel": must_str(request, "doneLabel")?,
        "declineLabel": must_str(request, "declineLabel")?,
        "allowOnceLabel": must_str(request, "allowOnceLabel")?,
        "allowAlwaysLabel": must_str(request, "allowAlwaysLabel")?,
        "declineConsentLabel": must_str(request, "declineConsentLabel")?,
        "hasProperties": properties.is_some(),
        "propertyCount": properties.map_or(0, Map::len),
        "persistAlways": persist_always,
        "answers": answers,
        "properties": properties_value,
        "requiredIds": required_ids,
        "optionLabelLimit": request
            .get("optionLabelLimit")
            .and_then(Value::as_u64)
            .ok_or_else(|| "invalidRequest".to_string())?,
    }))?;
    let action = must_str(&result, "action")?.to_string();
    let persist = result.get("persist").and_then(Value::as_bool).unwrap_or(false);
    let meta = if persist { json!({"persist": "always"}) } else { Value::Null };
    let content = if result.get("content").is_some() {
        Value::Null
    } else {
        let mut map = Map::new();
        if let Some(entries) = result.get("entries").and_then(Value::as_array) {
            for entry in entries {
                let id = must_str(entry, "id")?;
                map.insert(id.to_string(), entry.get("value").cloned().unwrap_or(Value::Null));
            }
        }
        Value::Object(map)
    };
    let mut out = Map::new();
    out.insert("action".to_string(), Value::String(action));
    out.insert("content".to_string(), content);
    out.insert("_meta".to_string(), meta);
    Ok(Value::Object(out))
}

fn bounded_text(value: &Value, max: usize, non_blank: bool) -> Option<&str> {
    let text = value.as_str()?;
    if utf16_len(text) > max || (non_blank && text.trim().is_empty()) {
        return None;
    }
    Some(text)
}

fn optional_form_text(
    object: &Map<String, Value>,
    field: &str,
    max: usize,
    non_blank: bool,
) -> Option<Option<String>> {
    match object.get(field) {
        None => Some(None),
        Some(value) => bounded_text(value, max, non_blank).map(|text| Some(text.to_string())),
    }
}

fn optional_form_bool(object: &Map<String, Value>, field: &str) -> Option<Option<bool>> {
    match object.get(field) {
        None => Some(None),
        Some(Value::Bool(flag)) => Some(Some(*flag)),
        Some(_) => None,
    }
}

fn valid_ui_block_id(id: &str) -> bool {
    let length = utf16_len(id);
    if length == 0 || length > 64 || id.starts_with('_') {
        return false;
    }
    if matches!(id, "botId" | "recipientBotId" | "recipientBotIds" | "senderBotId") {
        return false;
    }
    id.chars()
        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.' | ':' | '-'))
}

fn is_ui_date(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() != 10 || bytes[4] != b'-' || bytes[7] != b'-' {
        return false;
    }
    if !bytes[0..4].iter().all(u8::is_ascii_digit)
        || !bytes[5..7].iter().all(u8::is_ascii_digit)
        || !bytes[8..10].iter().all(u8::is_ascii_digit)
    {
        return false;
    }
    let year = text[0..4].parse::<i32>().unwrap_or(0);
    let month = text[5..7].parse::<i32>().unwrap_or(0);
    let day = text[8..10].parse::<i32>().unwrap_or(0);
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if leap {
                29
            } else {
                28
            }
        }
        _ => return false,
    };
    (1..=days).contains(&day)
}

fn normalize_form_spec(raw: &Value) -> Option<Value> {
    let record = raw.as_object()?;
    if record.get("type").and_then(Value::as_str) != Some("form") {
        return None;
    }
    let serialized = serde_json::to_string(raw).ok()?;
    if utf16_len(&serialized) > 64000 {
        return None;
    }
    let title = bounded_text(record.get("title")?, 200, true)?;
    let raw_fields = record.get("fields")?.as_array()?;
    if raw_fields.is_empty() || raw_fields.len() > 20 {
        return None;
    }
    let mut fields = Vec::with_capacity(raw_fields.len());
    let mut ids = HashSet::new();
    for value in raw_fields {
        let obj = value.as_object()?;
        let id = obj.get("id")?.as_str()?;
        if !valid_ui_block_id(id) || !ids.insert(id.to_string()) {
            return None;
        }
        let kind = obj.get("kind")?.as_str()?;
        let required = optional_form_bool(obj, "required")?;
        let mut field = Map::new();
        match kind {
            "text" | "textarea" => {
                let label = bounded_text(obj.get("label")?, 120, true)?;
                let placeholder = optional_form_text(obj, "placeholder", 120, true)?;
                let value = optional_form_text(obj, "value", 8000, false)?;
                let secret = optional_form_bool(obj, "secret")?;
                if secret == Some(true) && (kind != "text" || value.is_some()) {
                    return None;
                }
                field.insert("id".to_string(), Value::String(id.to_string()));
                field.insert("kind".to_string(), Value::String(kind.to_string()));
                field.insert("label".to_string(), Value::String(label.to_string()));
                if let Some(text) = placeholder {
                    field.insert("placeholder".to_string(), Value::String(text));
                }
                if let Some(text) = value {
                    field.insert("value".to_string(), Value::String(text));
                }
                if let Some(flag) = secret {
                    field.insert("secret".to_string(), Value::Bool(flag));
                }
            }
            "select" | "segmented" => {
                let raw_options = obj.get("options")?.as_array()?;
                let max_options = if kind == "select" { 50 } else { 6 };
                if raw_options.is_empty() || raw_options.len() > max_options {
                    return None;
                }
                let mut options = Vec::with_capacity(raw_options.len());
                let mut seen = HashSet::new();
                for option in raw_options {
                    let text = bounded_text(option, 120, true)?;
                    if !seen.insert(text.trim().to_lowercase()) {
                        return None;
                    }
                    options.push(Value::String(text.to_string()));
                }
                let label = optional_form_text(obj, "label", 120, true)?;
                let value = optional_form_text(obj, "value", 120, false)?;
                if let Some(text) = &value
                    && !options.iter().any(|option| option.as_str() == Some(text.as_str()))
                {
                    return None;
                }
                field.insert("id".to_string(), Value::String(id.to_string()));
                field.insert("kind".to_string(), Value::String(kind.to_string()));
                field.insert("options".to_string(), Value::Array(options));
                if let Some(text) = label {
                    field.insert("label".to_string(), Value::String(text));
                }
                if let Some(text) = value {
                    field.insert("value".to_string(), Value::String(text));
                }
            }
            "date" => {
                let label = bounded_text(obj.get("label")?, 120, true)?;
                let value = optional_form_text(obj, "value", 100000, false)?;
                if let Some(text) = &value
                    && !is_ui_date(text)
                {
                    return None;
                }
                field.insert("id".to_string(), Value::String(id.to_string()));
                field.insert("kind".to_string(), Value::String(kind.to_string()));
                field.insert("label".to_string(), Value::String(label.to_string()));
                if let Some(text) = value {
                    field.insert("value".to_string(), Value::String(text));
                }
            }
            _ => return None,
        }
        if let Some(flag) = required {
            field.insert("required".to_string(), Value::Bool(flag));
        }
        fields.push(Value::Object(field));
    }
    let submit = optional_form_text(record, "submit", 120, true)?;
    let mut form = Map::new();
    form.insert("type".to_string(), Value::String("form".to_string()));
    form.insert("title".to_string(), Value::String(title.to_string()));
    form.insert("fields".to_string(), Value::Array(fields));
    if let Some(text) = submit {
        form.insert("submit".to_string(), Value::String(text));
    }
    Some(Value::Object(form))
}

fn normalize_form_result(result: &Value) -> Result<Value, String> {
    let spec = result.get("spec").cloned().ok_or_else(|| "invalidRequest".to_string())?;
    let normalized = normalize_form_spec(&spec);
    Ok(json!({"spec": normalized}))
}

fn api_key_form_spec_all(request: &Value) -> Result<Value, String> {
    let result = api_key_form_spec(&json!({
        "name": required_string(request, "name")?,
        "title": required_string(request, "title")?,
        "placeholder": request.get("placeholder").cloned().unwrap_or(Value::Null),
        "submit": request.get("submit").cloned().unwrap_or(Value::Null),
        "vault": field_bool(request, "vault"),
        "allAgentsLabel": required_string(request, "allAgentsLabel")?,
        "scopeLabel": required_string(request, "scopeLabel")?,
        "agentScopeLabel": required_string(request, "agentScopeLabel")?,
        "apiKeyFieldId": required_string(request, "apiKeyFieldId")?,
        "apiKeyScopeFieldId": required_string(request, "apiKeyScopeFieldId")?,
    }))?;
    normalize_form_result(&result)
}

fn location_form_spec_all(request: &Value) -> Result<Value, String> {
    let result = location_form_spec(&json!({
        "reason": required_string(request, "reason")?,
        "fieldLabel": required_string(request, "fieldLabel")?,
        "placeholder": required_string(request, "placeholder")?,
        "submitLabel": required_string(request, "submitLabel")?,
        "locationFieldId": required_string(request, "locationFieldId")?,
    }))?;
    normalize_form_result(&result)
}

const FORM_SPEC_FALLBACK: &str = "OpenBot could not show this form. Use a shorter title or shorter values and retry.";

fn vault_expiry_text(month: &Value, year: &Value) -> Option<String> {
    let month = month.as_i64()?;
    let year = year.as_i64()? % 100;
    let pad = |text: String| {
        if text.len() < 2 {
            format!("0{text}")
        } else {
            text
        }
    };
    Some(format!("{}/{}", pad(month.to_string()), pad(year.to_string())))
}

fn vault_request_form_spec_all(request: &Value) -> Result<Value, String> {
    let args = request
        .get("args")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let kind = args.get("kind").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
    let title = args.get("title").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
    let fields_raw = request
        .get("fields")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let secret_ids = ["password", "number", "securityCode"];
    let provided = args.keys().map(|key| Value::String(key.clone())).collect::<Vec<Value>>();
    let exp_month = args.get("expMonth");
    let exp_year = args.get("expYear");
    let expiry_pair_invalid = exp_month.is_some() != exp_year.is_some();
    let expiry_hint = required_string(request, "expiryHint")?;
    let submit_label = required_string(request, "submitLabel")?;
    let mut fields = Vec::with_capacity(fields_raw.len());
    for item in fields_raw {
        let id = required_string(item, "id")?;
        let label = required_string(item, "label")?;
        let secret = secret_ids.contains(&id.as_str());
        let value = if id == "expiry" {
            match (exp_month, exp_year) {
                (Some(month), Some(year)) => vault_expiry_text(month, year).map(Value::String).unwrap_or(Value::Null),
                _ => Value::Null,
            }
        } else if secret {
            Value::Null
        } else {
            args.get(&id)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|text| !text.is_empty())
                .map(|text| Value::String(text.to_string()))
                .unwrap_or(Value::Null)
        };
        fields.push(json!({"id": id, "label": label, "secret": secret, "value": value}));
    }
    let result = vault_request_form_spec(
        &json!({
            "kind": kind,
            "title": title,
            "provided": provided,
            "expiryPairInvalid": expiry_pair_invalid,
            "expiryHint": expiry_hint,
            "fields": fields,
            "submitLabel": submit_label,
        }),
        true,
    )?;
    if let Some(error) = result.get("error").cloned() {
        return Ok(json!({"error": error}));
    }
    let spec = result.get("spec").cloned().ok_or_else(|| "invalidRequest".to_string())?;
    match normalize_form_spec(&spec) {
        Some(normalized) => Ok(json!({"spec": normalized})),
        None => Ok(json!({"error": FORM_SPEC_FALLBACK})),
    }
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "questionPromptTextAll" => question_prompt_text_all(&request),
        "promptResolutionAll" => prompt_resolution_all(&request),
        "dynamicPromptResultAll" => dynamic_prompt_result_all(&request),
        "lateAnswerTextAll" => late_answer_text_all(&request),
        "promptQuestionsAll" => prompt_questions_all(&request),
        "mcpToolCallConsentAll" => mcp_tool_call_consent_all(&request),
        "codexAppNeedsAutoReviewAll" => codex_app_needs_auto_review_all(&request),
        "declinedMcpElicitationTextAll" => declined_mcp_elicitation_text_all(&request),
        "elicitationConsentQuestionAll" => elicitation_consent_question_all(&request),
        "mcpSignInPageQuestionAll" => mcp_sign_in_page_question_all(&request),
        "mcpElicitationQuestionsAll" => mcp_elicitation_questions_all(&request),
        "elicitationFieldQuestionsAll" => elicitation_field_questions_all(&request),
        "mcpElicitationResultAll" => mcp_elicitation_result_all(&request),
        "parsedNumberForAll" => parsed_number_for_all(&request),
        "elicitationPropertyFieldAll" => elicitation_property_field_all(&request),
        "apiKeyFormSpecAll" => api_key_form_spec_all(&request),
        "locationFormSpecAll" => location_form_spec_all(&request),
        "vaultRequestFormSpecAll" => vault_request_form_spec_all(&request),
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
pub unsafe extern "C" fn openbot_native_prompts_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| {
        let text = unsafe { CStr::from_ptr(input) }.to_str().ok()?;
        let request: Value = serde_json::from_str(text).ok()?;
        let response = match run(request) {
            Ok(result) => serde_json::json!({ "ok": true, "result": result }).to_string(),
            Err(code) => serde_json::json!({ "ok": false, "code": code }).to_string(),
        };
        CString::new(response).ok().map(CString::into_raw)
    });
    caught.ok().flatten().unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::run;
    use serde_json::json;

    #[test]
    fn runs_prompts_quoted_and_detached_result_with_utf8() {
        let quoted = run(json!({ "op": "quoted", "text": "Hola café" })).expect("quoted");
        assert!(quoted.get("value").is_some());

        let detached = run(json!({
            "op": "detachedPromptResult",
            "responseKind": "dynamic-tool"
        }))
        .expect("detachedPromptResult");
        assert!(detached.is_object());
    }
}
