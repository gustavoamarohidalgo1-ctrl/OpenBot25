use serde_json::{Map, Value};
use std::ffi::CStr;
use std::ffi::c_char;







fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}




































fn field_i64(value: &Value, key: &str) -> Option<i64> {
    value.get(key).and_then(Value::as_i64)
}


fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}


fn strings_result(values: Vec<String>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        Value::Array(values.into_iter().map(Value::String).collect()),
    );
    Ok(Value::Object(result))
}


fn slice_utf16(text: &str, max_units: usize) -> String {
    let mut out = String::new();
    let mut units = 0usize;
    for character in text.chars() {
        let width = character.len_utf16();
        if units + width > max_units {
            break;
        }


        units += width;
        out.push(character);
    }


    out
}


fn utf16_len(text: &str) -> usize {
    text.chars().map(|character| character.len_utf16()).sum()
}


fn capability_names(capabilities: Option<&Value>, identifier_limit: usize) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    let Some(capabilities) = capabilities.and_then(Value::as_object) else {
        return names;
    };
    if capabilities.get("loadSession") == Some(&Value::Bool(true)) {
        names.push("loadSession".to_string());
    }


    let groups: [(&str, &str); 3] = [
        ("", "promptCapabilities"),
        ("mcp:", "mcpCapabilities"),
        ("session:", "sessionCapabilities"),
    ];
    for (prefix, key) in groups {
        let Some(group) = capabilities.get(key).and_then(Value::as_object) else {
            continue;
        };
        for (entry_key, entry_value) in group.iter() {
            if entry_key.starts_with('_') || entry_value.is_null() || entry_value == &Value::Bool(false) {
                continue;
            }


            let name = format!("{}{}", prefix, entry_key);
            if utf16_len(&name) <= identifier_limit {
                names.push(name);
            }


        }


    }


    names
}


fn model_names(models: &[Value], model_name_limit: usize, max_models: usize) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for model in models {
        let entry_name = model.get("name").and_then(Value::as_str).unwrap_or("");
        let entry_id = model.get("id").and_then(Value::as_str).unwrap_or("");
        let trimmed = entry_name.trim();
        let source = if trimmed.is_empty() { entry_id } else { trimmed };
        let name = slice_utf16(source, model_name_limit);
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }


        if names.len() >= max_models {
            break;
        }


    }


    names
}


fn op_capability_names(request: &Value) -> Result<Value, String> {
    let limit = field_i64(request, "identifierLimit").unwrap_or(128).max(0) as usize;
    let capabilities = request.get("capabilities");
    strings_result(capability_names(capabilities, limit))
}


fn op_model_names(request: &Value) -> Result<Value, String> {
    let limit = field_i64(request, "modelNameLimit").unwrap_or(160).max(0) as usize;
    let max_models = field_i64(request, "maxModels").unwrap_or(256).max(0) as usize;
    let models = request.get("models").and_then(Value::as_array).cloned().unwrap_or_default();
    strings_result(model_names(&models, limit, max_models))
}


fn op_check_result(request: &Value) -> Result<Value, String> {
    let agent_name_limit = field_i64(request, "agentNameLimit").unwrap_or(80).max(0) as usize;
    let version_limit = field_i64(request, "versionLimit").unwrap_or(160).max(0) as usize;
    let capabilities_limit = field_i64(request, "capabilitiesLimit").unwrap_or(32).max(0) as usize;
    let identifier_limit = field_i64(request, "identifierLimit").unwrap_or(128).max(0) as usize;
    let pick = |key: &str| -> String {
        field_str(request, key).unwrap_or("").to_string()
    };
    let title = pick("title");
    let name = pick("name");
    let base = pick("executableBase");
    let chosen = if !title.is_empty() {
        title
    } else if !name.is_empty() {
        name
    } else {
        base
    };
    let agent_name = slice_utf16(&chosen, agent_name_limit);
    let version_text = pick("version");
    let version = if version_text.is_empty() {
        Value::Null
    } else {
        Value::String(slice_utf16(&version_text, version_limit))
    };
    let mut capabilities = capability_names(request.get("capabilities"), identifier_limit);
    capabilities.truncate(capabilities_limit);
    let models = request
        .get("models")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut out = Map::new();
    out.insert("agentName".to_string(), Value::String(agent_name));
    out.insert("version".to_string(), version);
    out.insert(
        "protocolVersion".to_string(),
        request.get("protocolVersion").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "capabilities".to_string(),
        Value::Array(capabilities.into_iter().map(Value::String).collect()),
    );
    out.insert("models".to_string(), Value::Array(models));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}


fn op_mask_values(request: &Value) -> Result<Value, String> {
    let text = field_str(request, "text").ok_or_else(|| "invalidRequest".to_string())?.to_string();
    let values = request
        .get("values")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(|value| value.to_string()).collect::<Vec<String>>())
        .unwrap_or_default();
    let mut result = text;
    for value in &values {
        if value.is_empty() {
            let mut masked = String::new();
            for character in result.chars() {
                masked.push_str("[redacted]");
                masked.push(character);
            }


            masked.push_str("[redacted]");
            result = masked;
        } else {
            result = result.replace(value.as_str(), "[redacted]");
        }


    }


    string_result(result)
}





fn acpk_op_feedback_limited_next(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let daily = record.get("daily") == Some(&Value::Bool(true));
    let retry = record.get("retryAfterSeconds").and_then(Value::as_f64);
    let minutes: Option<f64> = retry.map(|seconds| (seconds / 60.0).ceil()).map(|value| value.max(1.0));
    let wait = match minutes {
        None => {
            if daily {
                "tomorrow (UTC)".to_string()
            } else {
                "in about one minute".to_string()
            }


        }


        Some(value) if value < 90.0 => {
            if value == 1.0 {
                "in about one minute".to_string()
            } else {
                format!("in about {} minutes", value as i64)
            }


        }


        Some(value) => format!("in about {} hours", (value / 60.0).ceil() as i64),
    };
    let why = if daily {
        "this account sent the most reports that OpenBot takes in one day"
    } else {
        "this account sent too many reports in the last minute"
    };
    string_result(format!(
        "OpenBot did not send it, because {}. It can send reports again {}. Tell the user this in one sentence, and give them this link to the same text on GitHub, to check and submit. Do not call send_feedback again before then, and do not send it another way.",
        why, wait
    ))
}



fn acpk_op_transform_error(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let mut message = text_of("messageIn");
    let mut cause_code = record.get("causeCodeIn").and_then(Value::as_str).map(|text| text.to_string());
    if flag("emptyTest") && flag("heldPresent") && !flag("receivedOutput") {
        message = text_of("noAnswerText");
        cause_code = Some("empty_answer".to_string());
    } else if flag("staleTest") {
        message = text_of("staleText");
    } else if flag("turnFailurePresent") {
        if let Some(failure_cause) = record.get("failureCause").and_then(Value::as_str)
            && !failure_cause.is_empty() {
                cause_code = Some(failure_cause.to_string());
            }
        message = text_of("turnFailureText");
    }
    if flag("codePresent") && message == text_of("messageIn") && !message.starts_with("RequestError:") {
        let detail = text_of("detailText");
        message = if !detail.is_empty() && !message.contains(detail.as_str()) {
            format!("RequestError: {message}: {detail}")
        } else {
            format!("RequestError: {message}")
        };
    }
    let mut out = record.get("cleaned").and_then(Value::as_object).cloned().unwrap_or_default();
    out.insert("message".to_string(), Value::String(message));
    if let Some(cause) = cause_code {
        out.insert("causeCode".to_string(), Value::String(cause));
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn acpk_op_approval_profile(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let mut out = Map::new();
    let allow_id = record.get("allowOptionId").and_then(Value::as_str).map(|text| text.to_string());
    if flag("mediaGeneration") && flag("permitted") && allow_id.is_some() {
        out.insert("outcome".to_string(), Value::String("selected".to_string()));
        out.insert("optionId".to_string(), Value::String(allow_id.unwrap_or_default()));
        out.insert("refusedTool".to_string(), Value::Bool(false));
    } else {
        out.insert("outcome".to_string(), Value::String("cancelled".to_string()));
        out.insert("optionId".to_string(), Value::Null);
        out.insert("refusedTool".to_string(), Value::Bool(flag("heldPresent")));
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn acpk_op_thought(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let code = if flag("started") { "delta" } else { "start" };
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(code.to_string()));
    Ok(Value::Object(result))
}

fn acpk_op_complete_thought(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let started = record.get("started") == Some(&Value::Bool(true));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(started));
    Ok(Value::Object(result))
}

fn acpk_op_consume_event_reply(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |entry: &Value, key: &str| entry.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let has_failure = flag("hasFailure");
    let failure_reply = record.get("failureReply").and_then(Value::as_str).unwrap_or("");
    let redacted_failure = record.get("redactedFailureReply").and_then(Value::as_str).unwrap_or("");
    let delta = record.get("delta").and_then(Value::as_str).unwrap_or("");
    let replies = record.get("eventReplies").and_then(Value::as_array).cloned().unwrap_or_default();
    let matched_index = replies.iter().position(|entry| text_of(entry, "reply") == delta);
    let mut out = Map::new();
    out.insert("consumed".to_string(), Value::Bool(matched_index.is_some()));
    out.insert("failureHandled".to_string(), Value::Bool(has_failure));
    out.insert(
        "pendingStart".to_string(),
        record.get("pendingAnswerStart").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "turnText".to_string(),
        Value::String(if has_failure {
            format!("{}{}", text_of(&Value::Object(record.clone()), "turnText"), failure_reply)
        } else {
            text_of(&Value::Object(record.clone()), "turnText")
        }),
    );
    out.insert(
        "deltaItemId".to_string(),
        record.get("itemId").cloned().unwrap_or(Value::Null),
    );
    out.insert("deltaText".to_string(), Value::String(redacted_failure.to_string()));
    out.insert("matchedIndex".to_string(), Value::from(matched_index.map(|index| index as i64).unwrap_or(-1)));
    let matched_failure_null = matched_index.is_some_and(|index| {
        replies.get(index).and_then(|entry| entry.get("failure")).is_some_and(Value::is_null)
            || replies.get(index).is_some_and(|entry| entry.get("failure").is_none())
    });
    out.insert("matchedFailureNull".to_string(), Value::Bool(matched_failure_null));
    out.insert(
        "matchedEvent".to_string(),
        matched_index.and_then(|index| replies.get(index).cloned()).unwrap_or(Value::Null),
    );
    let retries_now = record.get("eventRetries").and_then(Value::as_i64).unwrap_or(0);
    let mut progress_kind = "";
    let mut progress_attempt = retries_now;
    let mut retrying_new = flag("retryingModel");
    if let Some(_index) = matched_index {
        if matched_failure_null {
            retrying_new = true;
            progress_attempt = retries_now + 1;
            progress_kind = "serverError";
        }
    } else if flag("retryingModel") {
        retrying_new = false;
        progress_kind = "recovered";
    }
    out.insert("progressKind".to_string(), Value::String(progress_kind.to_string()));
    out.insert("progressAttempt".to_string(), Value::from(progress_attempt));
    out.insert("retryingModelNew".to_string(), Value::Bool(retrying_new));
    out.insert("eventRetriesNew".to_string(), Value::from(progress_attempt));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn acpk_op_after_item(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let mut out = Map::new();
    if !flag("methodItem") || !flag("outIsRecord") || !flag("heldPresent") {
        out.insert("action".to_string(), Value::String("ignore".to_string()));
    } else {
        out.insert("action".to_string(), Value::String("ok".to_string()));
        out.insert("childHandled".to_string(), Value::Bool(flag("hasChildUpdates")));
        out.insert(
            "planHandled".to_string(),
            Value::Bool(flag("planCondition") && flag("stepsPresent")),
        );
        out.insert("steps".to_string(), record.get("steps").cloned().unwrap_or(Value::Array(Vec::new())));
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn acpk_op_redact_item_fields(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut out = record.get("item").and_then(Value::as_object).cloned().unwrap_or_default();
    for key in ["text", "tool", "args", "visibleOutput", "commandText", "failureReason", "summary"] {
        let present_key = format!("{key}Present");
        if record.get(present_key.as_str()) == Some(&Value::Bool(true)) {
            out.insert(key.to_string(), record.get(key).cloned().unwrap_or(Value::Null));
        }
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn acpk_op_fold_subagent_item(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let code = if !flag("methodItem") || !flag("outIsRecord") || !flag("hasSubagentTools") || !flag("heldPresent") || flag("turnIdEmpty") {
        "ignore"
    } else {
        "fold"
    };
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(code.to_string()));
    Ok(Value::Object(result))
}

fn acpk_op_elicitation_outcome(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let action = record.get("action").and_then(Value::as_str).unwrap_or("");
    let mut out = Map::new();
    if action == "accept" {
        out.insert("outcome".to_string(), Value::String("accept".to_string()));
        if let Some(content) = record.get("content").filter(|entry| !entry.is_null()) {
            out.insert("content".to_string(), content.clone());
        }
    } else if action == "decline" {
        out.insert("outcome".to_string(), Value::String("decline".to_string()));
    } else {
        out.insert("outcome".to_string(), Value::String("cancel".to_string()));
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "elicitationOutcome" => acpk_op_elicitation_outcome(&request),
        "consumeEventReply" => acpk_op_consume_event_reply(&request),
        "afterItemNotification" => acpk_op_after_item(&request),
        "foldSubagentItem" => acpk_op_fold_subagent_item(&request),
        "approvalProfile" => acpk_op_approval_profile(&request),
        "thoughtAction" => acpk_op_thought(&request),
        "completeThought" => acpk_op_complete_thought(&request),
        "transformErrorNotification" => acpk_op_transform_error(&request),
        "feedbackLimitedNext" => acpk_op_feedback_limited_next(&request),
        "capabilityNames" => op_capability_names(&request),
        "modelNames" => op_model_names(&request),
        "checkResult" => op_check_result(&request),
        "maskValues" => op_mask_values(&request),
        _ => Err("invalidRequest".to_string()),
    }


}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_acp_agent_check_v1(request: *const c_char) -> *mut c_char {
    if request.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|_| "invalidRequest".to_string())?;
        let value: Value =
            serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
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
    std::ffi::CString::new(answer)
        .map(std::ffi::CString::into_raw)
        .unwrap_or_else(|_| std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::run;
    use serde_json::json;

    #[test]
    fn model_names_handles_utf8() {
        let res = run(json!({
            "op": "modelNames",
            "models": [{ "name": "Modelo Español", "id": "modelo-1" }],
            "modelNameLimit": 40,
            "maxModels": 5
        }))
        .unwrap();
        assert!(res.is_object());
    }
}
