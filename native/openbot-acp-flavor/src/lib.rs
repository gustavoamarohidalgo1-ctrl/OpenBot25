use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn is_js_whitespace(ch: char) -> bool {
    ch.is_whitespace() || ch == '\u{FEFF}'
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_whitespace)
}

fn js_trim_end(text: &str) -> &str {
    text.trim_end_matches(is_js_whitespace)
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_bool(value: &Value, key: &str) -> Option<bool> {
    value.get(key).and_then(Value::as_bool)
}

fn field_num(value: &Value, key: &str) -> Option<f64> {
    value.get(key).and_then(Value::as_f64)
}

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn nullable_string_result(value: Option<String>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        value.map_or(Value::Null, Value::String),
    );
    Ok(Value::Object(result))
}

fn bool_result(value: Option<bool>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        value.map_or(Value::Null, Value::Bool),
    );
    Ok(Value::Object(result))
}

fn object_result(value: Option<Map<String, Value>>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        value.map_or(Value::Null, Value::Object),
    );
    Ok(Value::Object(result))
}

fn word_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

fn boundary_before(text: &str, index: usize) -> bool {
    match text[..index].chars().next_back() {
        None => true,
        Some(ch) => !word_char(ch),
    }
}

fn boundary_after(text: &str, end: usize) -> bool {
    match text[end..].chars().next() {
        None => true,
        Some(ch) => !word_char(ch),
    }
}

fn contains_bounded(text: &str, phrase: &str) -> bool {
    let mut start = 0usize;
    while let Some(offset) = text[start..].find(phrase) {
        let index = start + offset;
        let end = index + phrase.len();
        if boundary_before(text, index) && boundary_after(text, end) {
            return true;
        }
        start = index + 1;
    }
    false
}

fn contains_bounded_ci(text: &str, phrase: &str) -> bool {
    let lowered_text = text.to_lowercase();
    let lowered_phrase = phrase.to_lowercase();
    contains_bounded(&lowered_text, &lowered_phrase)
}

fn stream_failure(text: &str) -> bool {
    for variant in ["canceled", "aborted", "unavailable", "deadline_exceeded"] {
        let needle = format!("RetriableError: [{variant}] ");
        let mut start = 0usize;
        while let Some(offset) = text[start..].find(&needle) {
            let index = start + offset;
            if boundary_before(text, index) {
                return true;
            }
            start = index + 1;
        }
    }
    false
}

fn data_record(request: &Value) -> Option<&Map<String, Value>> {
    request.get("data").and_then(Value::as_object)
}

fn data_str<'a>(request: &'a Value, key: &str) -> Option<&'a str> {
    data_record(request).and_then(|record| record.get(key)).and_then(Value::as_str)
}

fn data_is(request: &Value, key: &str, expected: &str) -> bool {
    data_str(request, key) == Some(expected)
}

fn error_predicate(request: &Value) -> Result<Value, String> {
    let kind = field_str(request, "kind").ok_or_else(invalid)?;
    let code = field_num(request, "code");
    let message = field_str(request, "message").unwrap_or("");
    let session_id = field_str(request, "sessionId").unwrap_or("");
    let is_request_error = field_bool(request, "isRequestError").unwrap_or(false);
    let value: Option<bool> = match kind {
        "clineNotFound" => {
            if code != Some(-32603.0) {
                None
            } else {
                Some(data_is(request, "details", &format!("session not found: {session_id}")))
            }
        }
        "cursorNotFound" => {
            if code != Some(-32602.0) {
                None
            } else {
                Some(data_is(request, "message", &format!("Session \"{session_id}\" not found")))
            }
        }
        "devinNotFound" => {
            if code != Some(-32016.0) {
                None
            } else {
                Some(data_is(request, "cognition.ai/errorKind", "session_not_found"))
            }
        }
        "kimiNotFound" => {
            if code != Some(-32602.0) {
                None
            } else {
                Some(
                    data_is(request, "session_id", "Session not found")
                        || data_str(request, "sessionId") == Some(session_id),
                )
            }
        }
        "mistralNotFound" => {
            if code != Some(-32602.0) {
                None
            } else {
                Some(data_str(request, "session_id") == Some(session_id))
            }
        }
        "mistralConfigUnsaved" => {
            Some(code == Some(-32602.0) && message.contains("cannot write config file"))
        }
        "ompNotFound" => {
            if code != Some(-32603.0) {
                None
            } else {
                let details = data_str(request, "details");
                Some(
                    details == Some(format!("Unsupported ACP session: {session_id}").as_str())
                        || details == Some(format!("ACP session not found: {session_id}").as_str()),
                )
            }
        }
        "geminiNotFound" => {
            let by_message = code == Some(-32602.0) && message == format!("Session not found: {session_id}");
            let by_details = code == Some(-32603.0)
                && data_str(request, "details")
                    .is_some_and(|details| details.starts_with(&format!("Invalid session identifier \"{session_id}\"")));
            if by_message || by_details {
                Some(true)
            } else {
                None
            }
        }
        "hermesNotFound" => {
            if code == Some(-32603.0) && data_is(request, "details", "not_found") {
                Some(true)
            } else {
                None
            }
        }
        "hermesGatewayLost" => {
            let details = data_str(request, "details").unwrap_or("");
            Some(
                is_request_error
                    && code == Some(-32603.0)
                    && data_record(request).is_some()
                    && details.starts_with("Gateway disconnected")
                    && boundary_after(details, "Gateway disconnected".len()),
            )
        }
        "hermesRefusal" => {
            Some(is_request_error && code == Some(-32603.0) && data_is(request, "details", "invalid_params"))
        }
        "kimiStale" => {
            Some(is_request_error && code == Some(-32600.0) && data_is(request, "code", "session.stale"))
        }
        "hermesBusy" => {
            Some(is_request_error && code == Some(-32603.0) && data_is(request, "details", "session_busy"))
        }
        "hermesRevision" => {
            Some(
                is_request_error
                    && code == Some(-32603.0)
                    && data_is(request, "details", "revision_conflict"),
            )
        }
        "hermesModelUnresolved" => {
            Some(code == Some(-32603.0) && data_is(request, "details", "model_resolution_failed"))
        }
        "kimiUnknown" => {
            Some(
                is_request_error
                    && code == Some(-32602.0)
                    && data_str(request, "sessionId").is_some()
                    && message.contains("Unknown sessionId"),
            )
        }
        "kimiModelUnsaved" => {
            Some(
                code == Some(-32603.0)
                    && data_str(request, "details").is_some_and(|details| details.contains("config.toml")),
            )
        }
        "cursorSignIn" => {
            Some(
                code == Some(-32603.0)
                    && data_is(request, "message", "Failed to initialize session services"),
            )
        }
        "sessionRefused" => {
            let reason = field_str(request, "reason").unwrap_or("");
            Some(is_request_error && code == Some(-32901.0) && data_str(request, "reason") == Some(reason))
        }
        "customStillActive" => {
            let error_text = field_str(request, "errorText").unwrap_or("");
            let refused = is_request_error
                && code == Some(-32901.0)
                && data_str(request, "reason") == Some("session_already_open");
            Some(
                refused
                    || (is_request_error
                        && code == Some(-32602.0)
                        && contains_bounded_ci(error_text, "session is already active")),
            )
        }
        "hermesAdmitted" => {
            Some(
                field_bool(request, "errorIsRecord").unwrap_or(false)
                    && data_record(request).is_some()
                    && data_is(request, "details", "admitted_turn_failed"),
            )
        }
        "grokRestore" => {
            let found = is_request_error
                && code == Some(-32603.0)
                && data_is(request, "code", "FS_NOT_FOUND");
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                if found {
                    Value::String("confirm-missing".to_string())
                } else {
                    Value::Null
                },
            );
            return Ok(Value::Object(result));
        }
        _ => return Err(invalid()),
    };
    bool_result(value)
}

fn strip_leading_underscore(method: &str) -> &str {
    method.strip_prefix('_').unwrap_or(method)
}

fn copilot_reply_fields(
    method: &str,
    has_agent_id: bool,
    session_id: Option<&str>,
    data_is_record: bool,
    data_message: Option<&str>,
    reply_type: Option<&str>,
    info_type: Option<&str>,
) -> Result<Value, String> {
    if strip_leading_underscore(method) != "github.com/copilot/sessionEvent" || has_agent_id {
        return object_result(None);
    }
    let Some(session_id) = session_id.filter(|_| data_is_record) else {
        return object_result(None);
    };
    let Some(data_message) = data_message else {
        return object_result(None);
    };
    let mut out = Map::new();
    out.insert("sessionId".to_string(), Value::String(session_id.to_string()));
    match reply_type {
        Some("session.error") => {
            out.insert(
                "reply".to_string(),
                Value::String(format!("Error: {data_message}")),
            );
            out.insert("failure".to_string(), Value::String(data_message.to_string()));
        }
        Some("session.info") if info_type == Some("model_retry") => {
            out.insert(
                "reply".to_string(),
                Value::String(format!("Info: {data_message}")),
            );
            out.insert("failure".to_string(), Value::Null);
        }
        _ => return object_result(None),
    }
    object_result(Some(out))
}

fn copilot_reply(request: &Value) -> Result<Value, String> {
    copilot_reply_fields(
        field_str(request, "method").unwrap_or(""),
        field_bool(request, "hasAgentId").unwrap_or(false),
        field_str(request, "sessionId"),
        field_bool(request, "dataIsRecord").unwrap_or(false),
        field_str(request, "dataMessage"),
        field_str(request, "type"),
        field_str(request, "infoType"),
    )
}

fn copilot_reply_params(request: &Value) -> Result<Value, String> {
    let method = field_str(request, "method").unwrap_or("");
    let Some(params) = request.get("params").and_then(Value::as_object) else {
        return object_result(None);
    };
    let has_agent_id = params.contains_key("agentId");
    let session_id = params.get("sessionId").and_then(Value::as_str);
    let data = params.get("data").and_then(Value::as_object);
    let data_message = data
        .and_then(|record| record.get("message"))
        .and_then(Value::as_str);
    let reply_type = params.get("type").and_then(Value::as_str);
    let info_type = data
        .and_then(|record| record.get("infoType"))
        .and_then(Value::as_str);
    copilot_reply_fields(
        method,
        has_agent_id,
        session_id,
        data.is_some(),
        data_message,
        reply_type,
        info_type,
    )
}

fn grok_mcp_failure(request: &Value) -> Result<Value, String> {
    let method = field_str(request, "method").unwrap_or("");
    if method != "x.ai/mcp/server_status"
        || field_str(request, "status") != Some("unavailable")
        || field_str(request, "reason") != Some("handshake_failed")
    {
        return object_result(None);
    }
    let Some(session_id) = field_str(request, "sessionId") else {
        return object_result(None);
    };
    let Some(name) = field_str(request, "name") else {
        return object_result(None);
    };
    let detail = field_str(request, "detail");
    let reason = match detail {
        Some(text) if !js_trim(text).is_empty() => js_trim(text).to_string(),
        _ => "handshake_failed".to_string(),
    };
    let mut out = Map::new();
    out.insert("sessionId".to_string(), Value::String(session_id.to_string()));
    out.insert("name".to_string(), Value::String(name.to_string()));
    out.insert("reason".to_string(), Value::String(reason));
    object_result(Some(out))
}

fn grok_mcp_failure_params(request: &Value) -> Result<Value, String> {
    let method = field_str(request, "method").unwrap_or("");
    let Some(params) = request.get("params").and_then(Value::as_object) else {
        return object_result(None);
    };
    let mut forwarded = Map::new();
    forwarded.insert("method".to_string(), Value::String(method.to_string()));
    for key in ["status", "reason", "sessionId", "name", "detail"] {
        let value = params
            .get(key)
            .and_then(Value::as_str)
            .map_or(Value::Null, |text| Value::String(text.to_string()));
        forwarded.insert(key.to_string(), value);
    }
    grok_mcp_failure(&Value::Object(forwarded))
}

fn grok_plan_reply(request: &Value) -> Result<Value, String> {
    let answer = field_str(request, "answer");
    let mut out = Map::new();
    match answer {
        None => {
            out.insert("outcome".to_string(), Value::String("abandoned".to_string()));
            out.insert(
                "feedback".to_string(),
                Value::String(
                    field_str(request, "unanswered")
                        .ok_or_else(invalid)?
                        .to_string(),
                ),
            );
        }
        Some(text) if Some(text) == field_str(request, "approve") => {
            out.insert("outcome".to_string(), Value::String("approved".to_string()));
        }
        Some(text) if Some(text) == field_str(request, "stop") => {
            out.insert("outcome".to_string(), Value::String("abandoned".to_string()));
        }
        Some(text) => {
            out.insert(
                "outcome".to_string(),
                Value::String("request_changes".to_string()),
            );
            out.insert("feedback".to_string(), Value::String(text.to_string()));
        }
    }
    object_result(Some(out))
}

fn grok_plan_approval_reply(request: &Value) -> Result<Value, String> {
    let question_id = request
        .get("questions")
        .and_then(Value::as_array)
        .and_then(|questions| questions.first())
        .and_then(Value::as_object)
        .and_then(|question| question.get("id"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let answer = request
        .get("answers")
        .and_then(Value::as_object)
        .and_then(|answers| answers.get(question_id))
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .and_then(Value::as_str)
        .map(js_trim);
    let mut forwarded = Map::new();
    forwarded.insert(
        "answer".to_string(),
        answer.map_or(Value::Null, |text| Value::String(text.to_string())),
    );
    for key in ["unanswered", "approve", "stop"] {
        forwarded.insert(
            key.to_string(),
            Value::String(
                field_str(request, key)
                    .ok_or_else(invalid)?
                    .to_string(),
            ),
        );
    }
    grok_plan_reply(&Value::Object(forwarded))
}

fn grok_user_questions_reply(request: &Value) -> Result<Value, String> {
    let answers = request.get("answers").and_then(Value::as_object);
    let mut given: Vec<(String, Value)> = Vec::new();
    if let Some(questions) = request.get("questions").and_then(Value::as_array) {
        for question in questions {
            let Some(id) = question.get("id").and_then(Value::as_str) else {
                continue;
            };
            let Some(text) = question.get("question").and_then(Value::as_str) else {
                continue;
            };
            let Some(items) = answers
                .and_then(|record| record.get(id))
                .and_then(Value::as_array)
            else {
                continue;
            };
            let Some(first) = items.first() else {
                continue;
            };
            let answer = if items.len() > 1 {
                Value::Array(items.clone())
            } else {
                first.clone()
            };
            given.push((text.to_string(), answer));
        }
    }
    let mut out = Map::new();
    if given.is_empty() {
        out.insert(
            "outcome".to_string(),
            Value::String("cancelled".to_string()),
        );
    } else {
        let mut answered = Map::new();
        for (question, answer) in given {
            answered.insert(question, answer);
        }
        out.insert(
            "outcome".to_string(),
            Value::String("accepted".to_string()),
        );
        out.insert("answers".to_string(), Value::Object(answered));
        out.insert("annotations".to_string(), Value::Object(Map::new()));
    }
    object_result(Some(out))
}

fn grok_retry_values(
    method: &str,
    session_id: Option<&str>,
    session_update: Option<&str>,
    kind: Option<&str>,
    error_type: Option<&str>,
    attempt: Option<f64>,
    max_attempts: Option<f64>,
) -> Result<Value, String> {
    if strip_leading_underscore(method) != "x.ai/session_notification"
        || session_update != Some("retry_state")
        || kind != Some("retrying")
    {
        return object_result(None);
    }
    let unreachable = match error_type {
        Some("api" | "idle_timeout" | "empty_response") => false,
        Some("http") => true,
        _ => return object_result(None),
    };
    let Some(session_id) = session_id else {
        return object_result(None);
    };
    let (Some(attempt), Some(max_attempts)) = (attempt, max_attempts) else {
        return object_result(None);
    };
    let mut attempts = Map::new();
    attempts.insert(
        "attempt".to_string(),
        serde_json::to_value(attempt).map_err(|_| invalid())?,
    );
    attempts.insert(
        "maxAttempts".to_string(),
        serde_json::to_value(max_attempts).map_err(|_| invalid())?,
    );
    let mut out = Map::new();
    out.insert("sessionId".to_string(), Value::String(session_id.to_string()));
    out.insert("attempts".to_string(), Value::Object(attempts));
    out.insert("unreachable".to_string(), Value::Bool(unreachable));
    object_result(Some(out))
}


fn grok_retry(request: &Value) -> Result<Value, String> {
    grok_retry_values(
        field_str(request, "method").unwrap_or(""),
        field_str(request, "sessionId"),
        field_str(request, "sessionUpdate"),
        field_str(request, "type"),
        field_str(request, "errorType"),
        field_num(request, "attempt"),
        field_num(request, "maxAttempts"),
    )
}


fn grok_retry_params(request: &Value) -> Result<Value, String> {
    let method = field_str(request, "method").unwrap_or("");
    let params = request
        .get("params")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let update = params.get("update").and_then(Value::as_object);
    let text = |record: Option<&Map<String, Value>>, key: &str| -> Option<String> {
        record
            .and_then(|entry| entry.get(key))
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    let number = |key: &str| -> Option<f64> {
        update
            .and_then(|entry| entry.get(key))
            .and_then(Value::as_f64)
    };
    let session_update = text(update, "sessionUpdate");
    let kind = text(update, "type");
    let error_type = text(update, "error_type");
    grok_retry_values(
        method,
        params.get("sessionId").and_then(Value::as_str),
        session_update.as_deref(),
        kind.as_deref(),
        error_type.as_deref(),
        number("attempt"),
        number("max_retries"),
    )
}

fn grok_compaction(request: &Value) -> Result<Value, String> {
    let method = field_str(request, "method").unwrap_or("");
    let Some(session_id) = field_str(request, "sessionId") else {
        return object_result(None);
    };
    let status = match field_str(request, "sessionUpdate") {
        Some("auto_compact_started") => "running",
        Some("auto_compact_completed") => "completed",
        Some("auto_compact_failed" | "auto_compact_cancelled") => "failed",
        _ => return object_result(None),
    };
    if strip_leading_underscore(method) != "x.ai/session_notification" {
        return object_result(None);
    }
    let mut out = Map::new();
    out.insert("sessionId".to_string(), Value::String(session_id.to_string()));
    out.insert("status".to_string(), Value::String(status.to_string()));
    object_result(Some(out))
}

fn grok_compaction_params(request: &Value) -> Result<Value, String> {
    let method = field_str(request, "method").unwrap_or("");
    let Some(params) = request.get("params").and_then(Value::as_object) else {
        return object_result(None);
    };
    let session_id = params.get("sessionId").and_then(Value::as_str);
    let session_update = params
        .get("update")
        .and_then(Value::as_object)
        .and_then(|update| update.get("sessionUpdate"))
        .and_then(Value::as_str);
    let mut forwarded = Map::new();
    forwarded.insert("method".to_string(), Value::String(method.to_string()));
    forwarded.insert(
        "sessionId".to_string(),
        session_id.map_or(Value::Null, |text| Value::String(text.to_string())),
    );
    forwarded.insert(
        "sessionUpdate".to_string(),
        session_update.map_or(Value::Null, |text| Value::String(text.to_string())),
    );
    grok_compaction(&Value::Object(forwarded))
}

fn vibe_retry_values(method: &str, session_id: Option<&str>, category: Option<&str>) -> Result<Value, String> {
    if strip_leading_underscore(method) != "session/retrying" {
        return object_result(None);
    }
    let Some(session_id) = session_id else {
        return object_result(None);
    };
    let mut out = Map::new();
    out.insert("sessionId".to_string(), Value::String(session_id.to_string()));
    out.insert("attempts".to_string(), Value::Null);
    out.insert(
        "unreachable".to_string(),
        Value::Bool(category == Some("connection")),
    );
    object_result(Some(out))
}


fn vibe_retry(request: &Value) -> Result<Value, String> {
    vibe_retry_values(
        field_str(request, "method").unwrap_or(""),
        field_str(request, "sessionId"),
        field_str(request, "category"),
    )
}


fn vibe_retry_params(request: &Value) -> Result<Value, String> {
    let method = field_str(request, "method").unwrap_or("");
    let params = request
        .get("params")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    vibe_retry_values(
        method,
        params.get("sessionId").and_then(Value::as_str),
        params.get("category").and_then(Value::as_str),
    )
}


fn kimi_starts_task_input(request: &Value) -> Result<Value, String> {
    let tool_call_id = field_str(request, "toolCallId").unwrap_or("");
    let input = request.get("input").and_then(Value::as_object);
    let run_in_background = input.is_some_and(|record| record.get("run_in_background") == Some(&Value::Bool(true)));
    let has_task_id = input.is_some_and(|record| record.get("task_id").and_then(Value::as_str).is_some());
    let result = digits_colon_len(tool_call_id).is_some() && (run_in_background || has_task_id);
    bool_result(Some(result))
}

fn error_text(request: &Value) -> Result<Value, String> {
    if !field_bool(request, "isError").unwrap_or(false) {
        let raw = field_str(request, "raw").ok_or_else(invalid)?;
        return string_result(raw.to_string());
    }
    let message = field_str(request, "message").unwrap_or("");
    match field_str(request, "dataJson") {
        Some(data_json) => string_result(format!("{message} {data_json}")),
        None => string_result(message.to_string()),
    }
}

fn shown_failure_detail_value(text: &str) -> String {
    let characters: Vec<char> = text.chars().collect();
    if characters.len() > 200 {
        let clipped: String = characters[..199].iter().collect();
        format!("{clipped}\u{2026}")
    } else {
        text.to_string()
    }
}

fn last_provider_said(text: &str) -> Option<String> {
    let mut last: Option<String> = None;
    let mut start = 0usize;
    while let Some(offset) = text[start..].find("Provider said: ") {
        let index = start + offset;
        if index == 0 || text[..index].ends_with('\n') {
            let capture_start = index + "Provider said: ".len();
            let capture_end = text[capture_start..]
                .find('\n')
                .map_or(text.len(), |end| capture_start + end);
            let capture = &text[capture_start..capture_end];
            if !capture.is_empty() {
                let trimmed = js_trim(capture);
                last = if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed.to_string())
                };
            }
        }
        start = index + 1;
    }
    last
}

fn plan_candidate(answer: &str) -> String {
    let trimmed_end = js_trim_end(answer);
    let segments: Vec<&str> = trimmed_end.split('\n').collect();
    let last = segments.last().copied().unwrap_or("");
    js_trim(last).to_string()
}

fn hermes_provider_reason(request: &Value) -> Result<Value, String> {
    let data_message = field_str(request, "dataMessage");
    let answer = field_str(request, "answer").ok_or_else(invalid)?;
    let value = data_message
        .and_then(last_provider_said)
        .or_else(|| last_provider_said(answer));
    let mut out = Map::new();
    out.insert(
        "value".to_string(),
        value.clone().map_or(Value::Null, Value::String),
    );
    out.insert(
        "planCandidate".to_string(),
        if value.is_none() {
            Value::String(plan_candidate(answer))
        } else {
            Value::Null
        },
    );
    Ok(Value::Object(out))
}

fn copilot_turn_failure(request: &Value) -> Result<Value, String> {
    let detail = field_str(request, "detail").ok_or_else(invalid)?;
    if contains_bounded(detail, "Add a payment method to continue")
        || contains_bounded(detail, "exceeded your monthly quota")
    {
        let text = field_str(request, "planText").ok_or_else(invalid)?;
        return string_result(text.to_string());
    }
    if contains_bounded(detail, "missing_finish_reason") {
        let text = field_str(request, "incompleteText").ok_or_else(invalid)?;
        return string_result(text.to_string());
    }
    if detail.contains("\"thinking.type.enabled\" is not supported for this model") {
        let text = field_str(request, "thinkingText").ok_or_else(invalid)?;
        return string_result(text.to_string());
    }
    string_result(detail.to_string())
}

fn grok_turn_failure(request: &Value) -> Result<Value, String> {
    let detail = field_str(request, "detail").ok_or_else(invalid)?;
    if !field_bool(request, "isRequestError").unwrap_or(false) {
        return string_result(detail.to_string());
    }
    match field_str(request, "cause") {
        Some("network") => string_result(
            field_str(request, "connText")
                .ok_or_else(invalid)?
                .to_string(),
        ),
        Some("provider_unavailable" | "timeout") => string_result(
            field_str(request, "svcText")
                .ok_or_else(invalid)?
                .to_string(),
        ),
        _ => string_result(detail.to_string()),
    }
}

fn hermes_turn_failure(request: &Value) -> Result<Value, String> {
    let detail = field_str(request, "detail").ok_or_else(invalid)?;
    if field_bool(request, "admitted").unwrap_or(false) {
        if field_str(request, "reason").is_some_and(|reason| !reason.is_empty()) {
            let text = field_str(request, "providerText").ok_or_else(invalid)?;
            return string_result(text.to_string());
        }
        return string_result(
            field_str(request, "turnText")
                .ok_or_else(invalid)?
                .to_string(),
        );
    }
    if field_bool(request, "gatewayLost").unwrap_or(false) {
        return string_result(
            field_str(request, "gatewayText")
                .ok_or_else(invalid)?
                .to_string(),
        );
    }
    if field_bool(request, "refusal").unwrap_or(false) {
        return string_result(
            field_str(request, "refusedText")
                .ok_or_else(invalid)?
                .to_string(),
        );
    }
    string_result(detail.to_string())
}

fn hermes_failure_cause(request: &Value) -> Result<Value, String> {
    if !field_bool(request, "admitted").unwrap_or(false) {
        return nullable_string_result(None);
    }
    let named = match field_str(request, "failureReason") {
        Some("auth" | "auth_permanent") => Some("authentication"),
        Some("billing") => Some("billing"),
        Some("rate_limit" | "upstream_rate_limit") => Some("rate_limit"),
        Some("overloaded" | "server_error") => Some("provider_unavailable"),
        Some("timeout") => Some("timeout"),
        _ => None,
    };
    if let Some(named) = named {
        return nullable_string_result(Some(named.to_string()));
    }
    let reason_text = field_str(request, "reasonText");
    if reason_text.is_some() && field_bool(request, "planLimit").unwrap_or(false) {
        return nullable_string_result(Some("usage_limit".to_string()));
    }
    let cause = field_str(request, "classified").unwrap_or("unknown");
    if cause == "unknown" {
        nullable_string_result(None)
    } else {
        nullable_string_result(Some(cause.to_string()))
    }
}

fn digits_colon_len(text: &str) -> Option<usize> {
    let mut end = 0usize;
    for ch in text.chars() {
        if ch.is_ascii_digit() {
            end += ch.len_utf8();
        } else {
            break;
        }
    }
    if end == 0 || !text[end..].starts_with(':') {
        return None;
    }
    Some(end + 1)
}

fn kimi_starts_task(request: &Value) -> Result<Value, String> {
    let tool_call_id = field_str(request, "toolCallId").unwrap_or("");
    let result = digits_colon_len(tool_call_id).is_some()
        && field_bool(request, "isRecord").unwrap_or(false)
        && (field_bool(request, "runInBackground").unwrap_or(false)
            || field_bool(request, "hasTaskId").unwrap_or(false));
    bool_result(Some(result))
}

fn win32_basename(command: &str) -> String {
    let trimmed = command.trim_end_matches(['/', '\\']);
    match trimmed.rfind(['/', '\\']) {
        Some(index) => trimmed[index + 1..].to_string(),
        None => trimmed.to_string(),
    }
}

fn normalized_agent_name(command: &str) -> String {
    let lowered = win32_basename(command).to_lowercase();
    for extension in [".exe", ".cmd", ".bat"] {
        if let Some(stripped) = lowered.strip_suffix(extension) {
            return stripped.to_string();
        }
    }
    lowered
}

fn custom_agent_name(request: &Value) -> Result<Value, String> {
    let command = field_str(request, "command").ok_or_else(invalid)?;
    string_result(normalized_agent_name(command))
}

fn function_ref(name: &str) -> Value {
    serde_json::json!({ "$fn": name })
}

fn regex_ref(source: &str, flags: &str) -> Value {
    serde_json::json!({ "$rx": [source, flags] })
}

fn recipe_value(preset: Option<&str>, custom_base: bool, fields: Value) -> Value {
    let mut out = Map::new();
    out.insert(
        "preset".to_string(),
        preset.map_or(Value::Null, |name| Value::String(name.to_string())),
    );
    out.insert("customBase".to_string(), Value::Bool(custom_base));
    out.insert("fields".to_string(), fields);
    Value::Object(out)
}

fn hermes_shared_fields() -> Map<String, Value> {
    let mut fields = Map::new();
    let mut lost_turns = Map::new();
    lost_turns.insert(
        "refusal".to_string(),
        regex_ref(r"\bunknown_execution\b", "u"),
    );
    lost_turns.insert(
        "unsent".to_string(),
        regex_ref(r"\(nothing was submitted\)", "u"),
    );
    lost_turns.insert("discard".to_string(), function_ref("hermesDiscard"));
    fields.insert("lostTurns".to_string(), Value::Object(lost_turns));
    fields.insert(
        "refusesUntilRestart".to_string(),
        function_ref("hermesRefusal"),
    );
    fields.insert(
        "lostServerUntilRestart".to_string(),
        function_ref("hermesGatewayLost"),
    );
    fields.insert("sessionBusy".to_string(), function_ref("hermesSessionBusy"));
    fields.insert(
        "configConflict".to_string(),
        function_ref("hermesRevisionConflict"),
    );
    fields.insert(
        "listedModelRefused".to_string(),
        function_ref("hermesModelUnresolved"),
    );
    fields.insert(
        "failureReport".to_string(),
        regex_ref(r"^\s*[^\n]+\n\nProvider said: ([^\n]+)", "u"),
    );
    fields.insert(
        "emptyReplyChunk".to_string(),
        regex_ref(r"^\s*\u26A0[^\n]*`continue`[^\n]*\/model[^\n]*\s*$", "u"),
    );
    fields
}

fn kimi_task_turns() -> Value {
    serde_json::json!({
        "startsTask": function_ref("kimiStartsTask"),
        "toolCallKey": function_ref("kimiToolCallKey")
    })
}

fn flavor_recipe(name: &str) -> Option<Value> {
    let recipe = match name {
        "custom" => recipe_value(
            None,
            false,
            serde_json::json!({
                "sessionNotFound": function_ref("customSessionNotFound"),
                "sessionStillActive": function_ref("customSessionStillActive"),
                "sessionBusy": function_ref("customSessionBusy"),
                "emptyAnswerFailure": function_ref("customEmptyAnswer"),
                "turnFailure": function_ref("customTurnFailure"),
                "failureCause": function_ref("customFailureCause")
            }),
        ),
        "omp" => recipe_value(
            Some("omp"),
            false,
            serde_json::json!({
                "sessionNotFound": function_ref("ompNotFound"),
                "emptyAnswerFailure": function_ref("customEmptyAnswer"),
                "turnFailure": function_ref("customTurnFailure"),
                "failureCause": function_ref("customFailureCause")
            }),
        ),
        "customAntigravity" => recipe_value(
            Some("customAntigravity"),
            true,
            serde_json::json!({
                "promptUsage": function_ref("antigravityPromptUsage")
            }),
        ),
        "cline" => recipe_value(
            Some("cline"),
            false,
            serde_json::json!({
                "sessionNotFound": function_ref("clineNotFound")
            }),
        ),
        "copilot" => recipe_value(
            Some("copilot"),
            false,
            serde_json::json!({
                "turnFailure": function_ref("copilotTurnFailure"),
                "planUsedUpChunk": regex_ref(r"^\s*(?:Add a payment method to continue\.?|Error: You have exceeded your monthly quota\b[^\n]*)\s*$", "u"),
                "failureCause": function_ref("copilotFailureCause"),
                "signInUnusable": function_ref("copilotSignInUnusable"),
                "replyEvent": function_ref("copilotReplyEvent")
            }),
        ),
        "grok" => {
            let mut media_tools = Map::new();
            media_tools.insert("kind".to_string(), function_ref("grokMediaKind"));
            media_tools.insert("item".to_string(), function_ref("grokMediaItem"));
            media_tools.insert("permitted".to_string(), function_ref("grokMediaToolKind"));
            let mut user_questions = Map::new();
            user_questions.insert(
                "method".to_string(),
                Value::String("x.ai/ask_user_question".to_string()),
            );
            user_questions.insert(
                "reply".to_string(),
                function_ref("grokUserQuestionsReply"),
            );
            let mut plan_approval = Map::new();
            plan_approval.insert(
                "method".to_string(),
                Value::String("x.ai/exit_plan_mode".to_string()),
            );
            plan_approval.insert(
                "questions".to_string(),
                function_ref("grokPlanApprovalQuestions"),
            );
            plan_approval.insert(
                "reply".to_string(),
                function_ref("grokPlanApprovalReply"),
            );
            let mut fields = Map::new();
            fields.insert("mediaTools".to_string(), Value::Object(media_tools));
            fields.insert("promptUsage".to_string(), function_ref("grokPromptUsage"));
            fields.insert(
                "emptyAnswerError".to_string(),
                regex_ref(r"\bempty response from model\b", "u"),
            );
            fields.insert(
                "emptyAnswerFailure".to_string(),
                function_ref("noAnswerShowed"),
            );
            fields.insert(
                "mcpServerFailure".to_string(),
                function_ref("grokMcpServerFailure"),
            );
            fields.insert(
                "mcpServerName".to_string(),
                function_ref("grokMcpServerName"),
            );
            fields.insert(
                "relayStdioMcpServers".to_string(),
                Value::String("unconfined".to_string()),
            );
            fields.insert(
                "restoreFailure".to_string(),
                function_ref("grokRestoreFailure"),
            );
            fields.insert(
                "userQuestions".to_string(),
                Value::Object(user_questions),
            );
            fields.insert("planApproval".to_string(), Value::Object(plan_approval));
            fields.insert("retryNotice".to_string(), function_ref("grokRetryNotice"));
            fields.insert(
                "compactionNotice".to_string(),
                function_ref("grokCompactionNotice"),
            );
            fields.insert("turnFailure".to_string(), function_ref("grokTurnFailure"));
            recipe_value(Some("grok"), false, Value::Object(fields))
        }
        "hermes" => {
            let mut fields = hermes_shared_fields();
            let mut load_instead = Map::new();
            load_instead.insert("missing".to_string(), function_ref("hermesLoadMissing"));
            fields.insert(
                "loadInsteadOfResume".to_string(),
                Value::Object(load_instead),
            );
            fields.insert("sessionNotFound".to_string(), function_ref("hermesNotFound"));
            fields.insert(
                "subagentTools".to_string(),
                serde_json::json!(["delegate_task"]),
            );
            fields.insert(
                "turnFailure".to_string(),
                function_ref("hermesTurnFailureFlavor"),
            );
            fields.insert(
                "failureCause".to_string(),
                function_ref("hermesFailureCauseFlavor"),
            );
            recipe_value(Some("hermes"), false, Value::Object(fields))
        }
        "customHermes" => {
            let mut fields = hermes_shared_fields();
            fields.insert(
                "sessionNotFound".to_string(),
                function_ref("customHermesNotFound"),
            );
            fields.insert(
                "turnFailure".to_string(),
                function_ref("customHermesTurnFailure"),
            );
            fields.insert(
                "failureCause".to_string(),
                function_ref("customHermesFailureCause"),
            );
            recipe_value(Some("hermes"), true, Value::Object(fields))
        }
        "cursor" => recipe_value(
            Some("cursor"),
            false,
            serde_json::json!({
                "sessionNotFound": function_ref("cursorNotFound"),
                "signInUnusable": function_ref("cursorSignInUnusable"),
                "noModelsAfterRetry": function_ref("cursorNoModels"),
                "turnFailure": function_ref("cursorTurnFailure"),
                "failureCause": function_ref("cursorFailureCause"),
                "noiseChunk": regex_ref(r"^\s*Error: (?:RetriableError: )?WritableIterable is closed\s*$", "u"),
                "connectionLostChunk": regex_ref(
                    r"^\s*Error: RetriableError: \[(?:canceled|aborted|unavailable|deadline_exceeded)\] [^\n]*\s*$",
                    "u"
                ),
                "signInLostChunk": regex_ref(r"^\s*Please sign in to continue\.?\s*$", "u"),
                "planUsedUpChunk": regex_ref(
                    r"^\s*(?:Upgrade your plan|Add a payment method) to continue\.?\s*$",
                    "u"
                )
            }),
        ),
        "kimi" => recipe_value(
            Some("kimi"),
            false,
            serde_json::json!({
                "sessionNotFound": function_ref("kimiNotFound"),
                "restoreFailure": function_ref("kimiRestoreFailure"),
                "modelSetUnsaved": function_ref("kimiModelUnsaved"),
                "staleSession": function_ref("kimiStale"),
                "emptyAnswerFailure": function_ref("noAnswerShowed"),
                "unsentTaskTurns": kimi_task_turns()
            }),
        ),
        "kimiCli" => recipe_value(
            Some("kimi"),
            false,
            serde_json::json!({
                "sessionNotFound": function_ref("kimiNotFound"),
                "restoreFailure": function_ref("kimiRestoreFailure"),
                "modelSetUnsaved": function_ref("kimiModelUnsaved"),
                "staleSession": function_ref("kimiStale"),
                "emptyAnswerFailure": function_ref("noAnswerShowed"),
                "unsentTaskTurns": kimi_task_turns(),
                "toolNameInTitle": true
            }),
        ),
        "devin" => recipe_value(
            Some("devin"),
            false,
            serde_json::json!({
                "sessionNotFound": function_ref("devinNotFound"),
                "emptyAnswerError": regex_ref(r"\bThe model ended its turn without a response\b", "u"),
                "promptRun": function_ref("devinPromptRun")
            }),
        ),
        "mistral" => recipe_value(
            Some("mistral"),
            false,
            serde_json::json!({
                "sessionNotFound": function_ref("mistralNotFound"),
                "configSetUnsaved": function_ref("mistralConfigSetUnsaved"),
                "retryNotice": function_ref("vibeRetryNotice")
            }),
        ),
        "customKimi" => recipe_value(
            Some("customKimi"),
            true,
            serde_json::json!({
                "staleSession": function_ref("kimiStale"),
                "unsentTaskTurns": kimi_task_turns()
            }),
        ),
        "customDevin" => recipe_value(Some("customDevin"), true, serde_json::json!({})),
        "kiro" => recipe_value(Some("kiro"), true, serde_json::json!({})),
        "opencode" => recipe_value(Some("customOpenCode"), true, serde_json::json!({})),
        _ => return None,
    };
    Some(recipe)
}

fn descriptor_result(recipe: Value) -> Result<Value, String> {
    match recipe {
        Value::Object(map) => object_result(Some(map)),
        _ => Err(invalid()),
    }
}

fn flavor_recipe_request(request: &Value) -> Result<Value, String> {
    let name = field_str(request, "name").ok_or_else(invalid)?;
    let recipe = flavor_recipe(name).ok_or_else(invalid)?;
    descriptor_result(recipe)
}

fn flavor_for_command(request: &Value) -> Result<Value, String> {
    let command = field_str(request, "command").ok_or_else(invalid)?;
    let antigravity = request.get("antigravityCommands").and_then(Value::as_array);
    let normalized = normalized_agent_name(command);
    let selected = match normalized.as_str() {
        "omp" => "omp",
        "hermes" => "customHermes",
        "kimi" => "customKimi",
        "devin" => "customDevin",
        "kiro-cli" => "kiro",
        "opencode" => "opencode",
        _ => {
            if antigravity.is_some_and(|commands| {
                commands
                    .iter()
                    .any(|command| command.as_str() == Some(normalized.as_str()))
            }) {
                "customAntigravity"
            } else {
                "custom"
            }
        }
    };
    let recipe = flavor_recipe(selected).ok_or_else(invalid)?;
    descriptor_result(recipe)
}

fn prompt_run_meta(request: &Value) -> Result<Value, String> {
    let value = request
        .get("response")
        .and_then(Value::as_object)
        .and_then(|response| response.get("_meta"))
        .and_then(Value::as_object)
        .and_then(|meta| meta.get("cognition.ai/userMessageId"))
        .and_then(Value::as_str)
        .map(str::to_string);
    nullable_string_result(value)
}

fn meta_usage(request: &Value) -> Result<Value, String> {
    let usage = request
        .get("response")
        .and_then(Value::as_object)
        .and_then(|response| response.get("_meta"))
        .and_then(Value::as_object)
        .and_then(|meta| meta.get("usage"))
        .and_then(Value::as_object)
        .cloned();
    object_result(usage)
}

fn antigravity_usage(request: &Value) -> Result<Value, String> {
    let usage = request
        .get("usage")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let number = |key: &str| -> Result<f64, String> {
        match usage.get(key) {
            None | Some(Value::Null) => Ok(0.0),
            Some(value) => value.as_f64().ok_or_else(invalid),
        }
    };
    let input = match usage.get("inputTokens") {
        Some(value) => value.as_f64().ok_or_else(invalid)?,
        None => return Err(invalid()),
    };
    let total = input + number("cachedReadTokens")? + number("cachedWriteTokens")?;
    let mut out = usage.clone();
    out.insert(
        "inputTokens".to_string(),
        serde_json::to_value(total).map_err(|_| invalid())?,
    );
    object_result(Some(out))
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn undefined_result() -> Result<Value, String> {
    value_result(serde_json::json!({ "$undefined": true }))
}

fn callback_error_record(error: &Value) -> Option<&Map<String, Value>> {
    error.get("$error").and_then(Value::as_object)
}

fn callback_error_text(error: &Value) -> String {
    if let Some(record) = callback_error_record(error) {
        if record.get("isError") == Some(&Value::Bool(true)) {
            let message = record
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("");
            return match record.get("dataJson").and_then(Value::as_str) {
                Some(data) => format!("{message} {data}"),
                None => message.to_string(),
            };
        }
        return record
            .get("raw")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
    }
    match error {
        Value::String(text) => text.clone(),
        Value::Null => "null".to_string(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        _ => String::new(),
    }
}

fn callback_error_predicate(
    kind: &str,
    error: &Value,
    session_id: &str,
    reason: Option<&str>,
    error_text: Option<&str>,
) -> Result<Value, String> {
    let record = callback_error_record(error).ok_or_else(invalid)?;
    if record.get("dataPlain") == Some(&Value::Bool(false)) {
        return Err(invalid());
    }
    let mut request = Map::new();
    for key in [
        "isRequestError",
        "code",
        "message",
        "data",
        "errorIsRecord",
    ] {
        if let Some(value) = record.get(key) {
            request.insert(key.to_string(), value.clone());
        }
    }
    request.insert("kind".to_string(), Value::String(kind.to_string()));
    request.insert(
        "sessionId".to_string(),
        Value::String(session_id.to_string()),
    );
    request.insert(
        "reason".to_string(),
        reason.map_or(Value::Null, |text| Value::String(text.to_string())),
    );
    request.insert(
        "errorText".to_string(),
        error_text.map_or(Value::Null, |text| Value::String(text.to_string())),
    );
    error_predicate(&Value::Object(request))
}

fn callback_combined_predicate(
    request: &Value,
    first: &str,
    second: &str,
    first_must_be_true: bool,
) -> Result<Value, String> {
    let args = request
        .get("args")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let error = args.first().ok_or_else(invalid)?;
    let session_id = args.get(1).and_then(Value::as_str).unwrap_or("");
    let first_result = callback_error_predicate(first, error, session_id, None, None)?;
    let first_value = first_result.get("value");
    let take_first = if first_must_be_true {
        first_value == Some(&Value::Bool(true))
    } else {
        first_value.is_some_and(|value| !value.is_null())
    };
    if take_first {
        return Ok(first_result);
    }
    callback_error_predicate(second, error, session_id, None, None)
}

fn normalized_falsy(value: &Value) -> bool {
    match value {
        Value::Null => true,
        Value::Bool(flag) => !*flag,
        Value::Number(number) => number.as_f64() == Some(0.0),
        Value::String(text) => text.is_empty(),
        Value::Object(map) => {
            map.get("$nan").is_some() || map.get("$undefined").is_some()
        }
        _ => false,
    }
}

fn normalized_plain_json(value: &Value) -> bool {
    match value {
        Value::Null | Value::Bool(_) | Value::String(_) | Value::Number(_) => true,
        Value::Array(items) => items.iter().all(normalized_plain_json),
        Value::Object(map) => {
            if map.len() == 1
                && [
                    "$error",
                    "$function",
                    "$nan",
                    "$infinite",
                    "$undefined",
                    "$other",
                ]
                .iter()
                .any(|key| map.contains_key(*key))
            {
                return false;
            }
            map.values().all(normalized_plain_json)
        }
    }
}

fn callback_antigravity_usage(response: &Value) -> Result<Value, String> {
    let Some(usage) = response.get("usage") else {
        return object_result(None);
    };
    if normalized_falsy(usage) {
        return object_result(None);
    }
    let Some(map) = usage.as_object() else {
        return undefined_result();
    };
    if !normalized_plain_json(usage) {
        return undefined_result();
    }
    let input = match map.get("inputTokens") {
        Some(Value::Number(number)) => number.as_f64().ok_or_else(invalid)?,
        _ => return undefined_result(),
    };
    let mut cached = [0.0_f64; 2];
    for (index, key) in ["cachedReadTokens", "cachedWriteTokens"].iter().enumerate() {
        match map.get(*key) {
            None | Some(Value::Null) => {}
            Some(Value::Number(number)) => {
                cached[index] = number.as_f64().ok_or_else(invalid)?;
            }
            Some(Value::Object(record)) if record.get("$undefined").is_some() => {}
            _ => return undefined_result(),
        }
    }
    let total = input + cached[0] + cached[1];
    let mut out = map.clone();
    out.insert(
        "inputTokens".to_string(),
        serde_json::to_value(total).map_err(|_| invalid())?,
    );
    object_result(Some(out))
}

fn flavor_callback(request: &Value) -> Result<Value, String> {
    let name = field_str(request, "name").ok_or_else(invalid)?;
    let args = request
        .get("args")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let arg = |index: usize| -> Result<&Value, String> { args.get(index).ok_or_else(invalid) };
    let session_id = || args.get(1).and_then(Value::as_str).unwrap_or("");
    match name {
        "clineNotFound" => {
            callback_error_predicate("clineNotFound", arg(0)?, session_id(), None, None)
        }
        "cursorNotFound" => {
            callback_error_predicate("cursorNotFound", arg(0)?, session_id(), None, None)
        }
        "hermesNotFound" => {
            callback_error_predicate("hermesNotFound", arg(0)?, "", None, None)
        }
        "kimiNotFound" => {
            callback_error_predicate("kimiNotFound", arg(0)?, session_id(), None, None)
        }
        "devinNotFound" => {
            callback_error_predicate("devinNotFound", arg(0)?, "", None, None)
        }
        "mistralNotFound" => {
            callback_error_predicate("mistralNotFound", arg(0)?, session_id(), None, None)
        }
        "ompNotFound" => {
            callback_error_predicate("ompNotFound", arg(0)?, session_id(), None, None)
        }
        "customSessionNotFound" => {
            callback_combined_predicate(request, "geminiNotFound", "ompNotFound", true)
        }
        "customHermesNotFound" => {
            callback_combined_predicate(request, "hermesNotFound", "ompNotFound", false)
        }
        "customSessionStillActive" => {
            let text = callback_error_text(arg(0)?);
            callback_error_predicate("customStillActive", arg(0)?, "", None, Some(&text))
        }
        "customSessionBusy" => callback_error_predicate(
            "sessionRefused",
            arg(0)?,
            "",
            Some("session_busy"),
            None,
        ),
        "hermesSessionBusy" => {
            callback_error_predicate("hermesBusy", arg(0)?, "", None, None)
        }
        "hermesRevisionConflict" => {
            callback_error_predicate("hermesRevision", arg(0)?, "", None, None)
        }
        "hermesRefusal" => {
            callback_error_predicate("hermesRefusal", arg(0)?, "", None, None)
        }
        "hermesGatewayLost" => {
            callback_error_predicate("hermesGatewayLost", arg(0)?, "", None, None)
        }
        "hermesModelUnresolved" => {
            callback_error_predicate("hermesModelUnresolved", arg(0)?, "", None, None)
        }
        "kimiStale" | "kimiModelUnsaved" => {
            callback_error_predicate(name, arg(0)?, "", None, None)
        }
        "kimiRestoreFailure" => {
            let unknown = callback_error_predicate("kimiUnknown", arg(0)?, "", None, None)?;
            let confirms = unknown.get("value") == Some(&Value::Bool(true));
            nullable_string_result(confirms.then(|| "confirm-missing".to_string()))
        }
        "mistralConfigSetUnsaved" => {
            callback_error_predicate("mistralConfigUnsaved", arg(0)?, "", None, None)
        }
        "cursorSignIn" => callback_error_predicate("cursorSignIn", arg(0)?, "", None, None),
        "cursorFailureCause" => {
            let lost = stream_failure(&callback_error_text(arg(0)?));
            nullable_string_result(lost.then(|| "network".to_string()))
        }
        "copilotFailureCause" => {
            let text = callback_error_text(arg(0)?);
            let found = contains_bounded(&text, "Add a payment method to continue")
                || contains_bounded(&text, "exceeded your monthly quota");
            nullable_string_result(if found {
                Some("usage_limit".to_string())
            } else {
                None
            })
        }
        "copilotReplyEvent" => {
            let mut forwarded = Map::new();
            forwarded.insert(
                "method".to_string(),
                args.first().cloned().unwrap_or(Value::Null),
            );
            forwarded.insert(
                "params".to_string(),
                args.get(1).cloned().unwrap_or(Value::Null),
            );
            copilot_reply_params(&Value::Object(forwarded))
        }
        "grokPromptUsage" => {
            let mut forwarded = Map::new();
            forwarded.insert("response".to_string(), arg(0)?.clone());
            meta_usage(&Value::Object(forwarded))
        }
        "grokMcpServerFailure" => {
            let mut forwarded = Map::new();
            forwarded.insert(
                "method".to_string(),
                args.first().cloned().unwrap_or(Value::Null),
            );
            forwarded.insert(
                "params".to_string(),
                args.get(1).cloned().unwrap_or(Value::Null),
            );
            grok_mcp_failure_params(&Value::Object(forwarded))
        }
        "grokRestoreFailure" => {
            callback_error_predicate("grokRestore", arg(0)?, "", None, None)
        }
        "grokUserQuestionsReply" => {
            let mut forwarded = Map::new();
            forwarded.insert(
                "questions".to_string(),
                args.first().cloned().unwrap_or(Value::Null),
            );
            forwarded.insert(
                "answers".to_string(),
                args.get(1).cloned().unwrap_or(Value::Null),
            );
            grok_user_questions_reply(&Value::Object(forwarded))
        }
        "grokRetryNotice" => {
            let mut forwarded = Map::new();
            forwarded.insert(
                "method".to_string(),
                args.first().cloned().unwrap_or(Value::Null),
            );
            forwarded.insert(
                "params".to_string(),
                args.get(1).cloned().unwrap_or(Value::Null),
            );
            grok_retry_params(&Value::Object(forwarded))
        }
        "grokCompactionNotice" => {
            let mut forwarded = Map::new();
            forwarded.insert(
                "method".to_string(),
                args.first().cloned().unwrap_or(Value::Null),
            );
            forwarded.insert(
                "params".to_string(),
                args.get(1).cloned().unwrap_or(Value::Null),
            );
            grok_compaction_params(&Value::Object(forwarded))
        }
        "hermesDiscard" => {
            let session_id = arg(0)?.as_str().ok_or_else(invalid)?;
            value_result(serde_json::json!(["sessions", "discard", session_id, "--yes"]))
        }
        "hermesLoadMissing" => {
            let modes = arg(0)?.as_object().and_then(|record| record.get("modes"));
            let missing = modes
                .is_none_or(|value| value.is_null() || value.get("$undefined").is_some());
            bool_result(Some(missing))
        }
        "devinPromptRun" => {
            let response = arg(0)?;
            let value = response
                .as_object()
                .and_then(|record| record.get("_meta"))
                .and_then(Value::as_object)
                .and_then(|meta| meta.get("cognition.ai/userMessageId"))
                .and_then(Value::as_str);
            match value {
                Some(text) => string_result(text.to_string()),
                None => undefined_result(),
            }
        }
        "vibeRetryNotice" => {
            let mut forwarded = Map::new();
            forwarded.insert(
                "method".to_string(),
                args.first().cloned().unwrap_or(Value::Null),
            );
            forwarded.insert(
                "params".to_string(),
                args.get(1).cloned().unwrap_or(Value::Null),
            );
            vibe_retry_params(&Value::Object(forwarded))
        }
        "kimiStartsTask" => {
            let tool_call_id = args.first().and_then(Value::as_str).unwrap_or("");
            let record = args.get(1).and_then(Value::as_object);
            let run_in_background =
                record.is_some_and(|value| value.get("run_in_background") == Some(&Value::Bool(true)));
            let has_task_id = record.is_some_and(|value| {
                value.get("task_id").and_then(Value::as_str).is_some()
            });
            let result =
                digits_colon_len(tool_call_id).is_some() && (run_in_background || has_task_id);
            bool_result(Some(result))
        }
        "kimiToolCallKey" => {
            let tool_call_id = arg(0)?.as_str().ok_or_else(invalid)?;
            let stripped = digits_colon_len(tool_call_id)
                .map_or(tool_call_id, |len| &tool_call_id[len..]);
            string_result(stripped.to_string())
        }
        "customFailureCause" => {
            let is_refusal = args.first() == Some(&Value::String("refusal".to_string()));
            nullable_string_result(if is_refusal {
                Some("unknown".to_string())
            } else {
                None
            })
        }
        "antigravityPromptUsage" => callback_antigravity_usage(arg(0)?),
        "copilotSignIn" => {
            let text = callback_error_text(arg(0)?);
            let found = contains_bounded(&text, "not authorized to use this Copilot feature")
                || contains_bounded(
                    &text,
                    "requires an enterprise or organization policy to be enabled",
                );
            bool_result(Some(found))
        }
        _ => Err(invalid()),
    }
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "errorPredicate" => error_predicate(&request),
        "copilotReply" => copilot_reply(&request),
        "copilotReplyParams" => copilot_reply_params(&request),
        "grokMcpFailure" => grok_mcp_failure(&request),
        "grokMcpFailureParams" => grok_mcp_failure_params(&request),
        "grokPlanReply" => grok_plan_reply(&request),
        "grokPlanApprovalReply" => grok_plan_approval_reply(&request),
        "grokUserQuestionsReply" => grok_user_questions_reply(&request),
        "flavorRecipe" => flavor_recipe_request(&request),
        "flavorForCommand" => flavor_for_command(&request),
        "flavorCallback" => flavor_callback(&request),
        "promptRunMeta" => prompt_run_meta(&request),
        "metaUsage" => meta_usage(&request),
        "grokRetry" => grok_retry(&request),
        "grokRetryParams" => grok_retry_params(&request),
        "grokCompaction" => grok_compaction(&request),
        "grokCompactionParams" => grok_compaction_params(&request),
        "vibeRetry" => vibe_retry(&request),
        "vibeRetryParams" => vibe_retry_params(&request),
        "kimiStartsTaskInput" => kimi_starts_task_input(&request),
        "errorText" => error_text(&request),
        "shownFailureDetail" => {
            let text = field_str(&request, "text").ok_or_else(invalid)?;
            string_result(shown_failure_detail_value(text))
        }
        "lastProviderSaid" => {
            let text = field_str(&request, "text").ok_or_else(invalid)?;
            nullable_string_result(last_provider_said(text))
        }
        "planCandidate" => {
            let answer = field_str(&request, "answer").ok_or_else(invalid)?;
            string_result(plan_candidate(answer))
        }
        "hermesProviderReason" => hermes_provider_reason(&request),
        "copilotTurnFailure" => copilot_turn_failure(&request),
        "grokTurnFailure" => grok_turn_failure(&request),
        "copilotSignIn" => {
            let text = field_str(&request, "errorText").ok_or_else(invalid)?;
            let found = contains_bounded(text, "not authorized to use this Copilot feature")
                || contains_bounded(
                    text,
                    "requires an enterprise or organization policy to be enabled",
                );
            bool_result(Some(found))
        }
        "copilotFailureCause" => {
            let text = field_str(&request, "errorText").ok_or_else(invalid)?;
            let found = contains_bounded(text, "Add a payment method to continue")
                || contains_bounded(text, "exceeded your monthly quota");
            nullable_string_result(if found {
                Some("usage_limit".to_string())
            } else {
                None
            })
        }
        "hermesTurnFailure" => hermes_turn_failure(&request),
        "hermesFailureCause" => hermes_failure_cause(&request),
        "kimiStartsTask" => kimi_starts_task(&request),
        "kimiToolCallKey" => {
            let tool_call_id = field_str(&request, "toolCallId").ok_or_else(invalid)?;
            let stripped = digits_colon_len(tool_call_id)
                .map_or(tool_call_id, |len| &tool_call_id[len..]);
            string_result(stripped.to_string())
        }
        "customAgentName" => custom_agent_name(&request),
        "antigravityUsage" => antigravity_usage(&request),
        "emptyAnswer" => {
            let flag = field_bool(&request, "flag").ok_or_else(invalid)?;
            if flag {
                nullable_string_result(None)
            } else {
                nullable_string_result(Some(
                    field_str(&request, "text").ok_or_else(invalid)?.to_string(),
                ))
            }
        }
        "refusal" => {
            if field_bool(&request, "isRefusal").unwrap_or(false) {
                string_result(field_str(&request, "text").ok_or_else(invalid)?.to_string())
            } else {
                string_result(field_str(&request, "detail").ok_or_else(invalid)?.to_string())
            }
        }
        "refusalCause" => nullable_string_result(
            field_bool(&request, "isRefusal")
                .unwrap_or(false)
                .then(|| "unknown".to_string()),
        ),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_acp_flavor_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_acp_flavor_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }.to_str().map_err(|_| invalid())?;
        let value: Value = serde_json::from_str(text).map_err(|_| invalid())?;
        match run(value) {
            Ok(result) => Ok(serde_json::json!({ "ok": true, "result": result }).to_string()),
            Err(code) => Ok(serde_json::json!({ "ok": false, "code": code }).to_string()),
        }
    });
    let answer = match caught {
        Ok(Ok(text)) => text,
        Ok(Err(code)) => serde_json::json!({ "ok": false, "code": code }).to_string(),
        Err(_) => serde_json::json!({ "ok": false, "code": "internal".to_string() }).to_string(),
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
