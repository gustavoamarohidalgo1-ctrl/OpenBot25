mod projection;

use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn object_or_null_result(value: Option<Map<String, Value>>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value.map_or(Value::Null, Value::Object));
    Ok(Value::Object(result))
}

fn string_list(value: &Value, key: &str) -> Result<Vec<String>, String> {
    let items = value
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut out = Vec::new();
    for item in items {
        match item {
            Value::String(text) => out.push(text.clone()),
            _ => return Err(invalid()),
        }
    }
    Ok(out)
}

fn provider_session(request: &Value) -> Result<Value, String> {
    let providers = string_list(request, "providers")?;
    let Some(record) = request.get("record").and_then(Value::as_object) else {
        return object_or_null_result(None);
    };
    let text = |key: &str| record.get(key).and_then(Value::as_str);
    let provider = text("provider");
    let state = text("state");
    let resume = record.get("resumeCursor");
    let valid = text("id").is_some()
        && text("threadId").is_some()
        && provider.is_some_and(|candidate| providers.iter().any(|allowed| allowed == candidate))
        && text("externalSessionId").is_some()
        && text("model").is_some()
        && text("effort").is_some()
        && matches!(state, Some("active" | "inactive" | "failed"))
        && text("createdAt").is_some()
        && text("updatedAt").is_some()
        && matches!(resume, Some(Value::String(_)) | Some(Value::Null));
    if !valid {
        return object_or_null_result(None);
    }
    let mut out = Map::new();
    for key in [
        "id",
        "threadId",
        "provider",
        "externalSessionId",
        "model",
        "effort",
        "state",
        "createdAt",
        "updatedAt",
    ] {
        out.insert(key.to_string(), Value::String(text(key).unwrap_or_default().to_string()));
    }
    out.insert(
        "resumeCursor".to_string(),
        resume.cloned().unwrap_or(Value::Null),
    );
    object_or_null_result(Some(out))
}

fn summary_value(request: &Value) -> Result<Value, String> {
    let Some(record) = request.get("record").and_then(Value::as_object) else {
        return object_or_null_result(None);
    };
    let text = |key: &str| record.get(key).and_then(Value::as_str);
    let through = record.get("throughMessageId");
    let valid = text("id").is_some()
        && text("threadId").is_some()
        && matches!(through, Some(Value::String(_)) | Some(Value::Null))
        && text("text").is_some()
        && matches!(record.get("estimatedTokens"), Some(Value::Number(_)))
        && text("createdAt").is_some();
    if !valid {
        return object_or_null_result(None);
    }
    let mut out = Map::new();
    out.insert("id".to_string(), Value::String(text("id").unwrap_or_default().to_string()));
    out.insert(
        "threadId".to_string(),
        Value::String(text("threadId").unwrap_or_default().to_string()),
    );
    out.insert("throughMessageId".to_string(), through.cloned().unwrap_or(Value::Null));
    out.insert("text".to_string(), Value::String(text("text").unwrap_or_default().to_string()));
    out.insert(
        "estimatedTokens".to_string(),
        record.get("estimatedTokens").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "createdAt".to_string(),
        Value::String(text("createdAt").unwrap_or_default().to_string()),
    );
    object_or_null_result(Some(out))
}

fn turn_session_ids(request: &Value) -> Result<Value, String> {
    let nested = request
        .get("value")
        .and_then(Value::as_object)
        .and_then(|record| record.get("turnProviderSessionIds"))
        .and_then(Value::as_object);
    let mut pairs = Vec::new();
    if let Some(record) = nested {
        for (turn_id, session_id) in record {
            match session_id {
                Value::Null => pairs.push(Value::Array(vec![Value::String(turn_id.clone()), Value::Null])),
                Value::String(text) => pairs.push(Value::Array(vec![
                    Value::String(turn_id.clone()),
                    Value::String(text.clone()),
                ])),
                _ => {}
            }
        }
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Array(pairs));
    Ok(Value::Object(result))
}

fn step(sql: String, params: Vec<Value>) -> Map<String, Value> {
    let mut out = Map::new();
    out.insert("sql".to_string(), Value::String(sql));
    out.insert("params".to_string(), Value::Array(params));
    out
}

fn history_cte(request: &Value) -> Result<String, String> {
    let constants = request.get("constants").ok_or_else(invalid)?;
    let ordered = field_str(constants, "orderedCte").ok_or_else(invalid)?;
    let columns = field_str(constants, "orderKeyColumns").ok_or_else(invalid)?;
    let desc = field_str(constants, "orderKeyDesc").ok_or_else(invalid)?;
    Ok(format!(
        "{ordered}, visible AS (\n      SELECT ordered.*, message.message_json FROM ordered\n      JOIN projection_thread_messages message ON message.thread_id = ? AND message.message_id = ordered.message_id\n    ), boundary AS (\n      SELECT * FROM visible WHERE item_type = ? AND author = 'system'\n      AND json_extract(message_json, '$.source') = 'system' AND json_extract(message_json, '$.status') = 'completed'\n      ORDER BY {desc} LIMIT 1\n    ), allowed AS (\n      SELECT * FROM visible WHERE ? OR NOT EXISTS (SELECT 1 FROM boundary)\n      OR ({columns}) > (SELECT {columns} FROM boundary)\n    )"
    ))
}

struct Selection {
    before: Option<String>,
    message_id: Option<String>,
    author: Option<String>,
    outgoing: bool,
    notices: bool,
    across_resets: bool,
    active_user_messages: bool,
    limit: Value,
    message_id_present: bool,
    before_present: bool,
}

fn selection_text(value: &Value, key: &str) -> Result<Option<String>, String> {
    match value.get(key) {
        None => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(invalid()),
    }
}

fn selection_flag(value: &Value, key: &str) -> bool {
    matches!(value.get(key), Some(Value::Bool(true)))
}

fn normalize_selection(value: &Value) -> Result<Selection, String> {
    let record = value.as_object().ok_or_else(invalid)?;
    let limit = match record.get("limit") {
        Some(Value::Number(number)) if number.as_f64().is_some() => Value::Number(number.clone()),
        _ => return Err(invalid()),
    };
    Ok(Selection {
        before: selection_text(value, "before")?,
        message_id: selection_text(value, "messageId")?,
        author: selection_text(value, "author")?,
        outgoing: selection_flag(value, "outgoing"),
        notices: selection_flag(value, "notices"),
        across_resets: selection_flag(value, "acrossResets"),
        active_user_messages: selection_flag(value, "activeUserMessages"),
        limit,
        message_id_present: record.contains_key("messageId"),
        before_present: record.contains_key("before"),
    })
}

fn prepare_history_plan(request: &Value) -> Result<Value, String> {
    let agent_id = field_str(request, "agentId").ok_or_else(invalid)?;
    let thread_id = field_str(request, "threadId").ok_or_else(invalid)?;
    let selection = request.get("selection").ok_or_else(invalid)?;
    let normalized = normalize_selection(selection)?;
    let constants = request.get("constants").ok_or_else(invalid)?;
    let reset_type = field_str(constants, "contextResetType").ok_or_else(invalid)?.to_string();
    let cte = history_cte(request)?;
    let across = normalized.across_resets;
    let bindings: Vec<Value> = vec![
        Value::String(thread_id.to_string()),
        Value::String(thread_id.to_string()),
        Value::String(reset_type),
        Value::from(if across { 1 } else { 0 }),
    ];
    let anchor_id = normalized
        .message_id
        .as_deref()
        .or(normalized.before.as_deref())
        .filter(|anchor| !anchor.is_empty());
    let mut anchors = Vec::new();
    if let Some(anchor_id) = anchor_id {
        let mut first_params = bindings.clone();
        first_params.push(Value::String(anchor_id.to_string()));
        anchors.push(Value::Object(step(
            format!("{cte} SELECT message_id FROM allowed WHERE message_id = ?"),
            first_params,
        )));
        let desc = field_str(constants, "orderKeyDesc").ok_or_else(invalid)?;
        let mut second_params = bindings.clone();
        second_params.push(Value::String(anchor_id.to_string()));
        anchors.push(Value::Object(step(
            format!(
                "{cte} SELECT message_id FROM allowed WHERE json_extract(message_json, '$.exchange.messageId') = ?\n              ORDER BY {desc} LIMIT 1"
            ),
            second_params,
        )));
    }
    let mut result = Map::new();
    result.insert(
        "owner".to_string(),
        Value::Object(step(
            "SELECT thread_id FROM projection_threads WHERE thread_id = ? AND agent_id = ?".to_string(),
            vec![Value::String(thread_id.to_string()), Value::String(agent_id.to_string())],
        )),
    );
    result.insert(
        "boundary".to_string(),
        Value::Object(step(format!("{cte} SELECT message_id FROM boundary"), bindings.clone())),
    );
    result.insert("anchors".to_string(), Value::Array(anchors));
    result.insert("bindings".to_string(), Value::Array(bindings));
    Ok(Value::Object(result))
}

fn history_rows_step(request: &Value) -> Result<Value, String> {
    let constants = request.get("constants").ok_or_else(invalid)?;
    let cte = history_cte(request)?;
    let columns = field_str(constants, "orderKeyColumns").ok_or_else(invalid)?;
    let desc = field_str(constants, "orderKeyDesc").ok_or_else(invalid)?;
    let exchange_type = field_str(constants, "agentExchangeType").ok_or_else(invalid)?;
    let no_answer_type = field_str(constants, "noAnswerNoticeType").ok_or_else(invalid)?;
    let failure_type = field_str(constants, "turnFailureNoticeType").ok_or_else(invalid)?;
    let welcome_type = field_str(constants, "agentWelcomeType").ok_or_else(invalid)?;
    let resume_type = field_str(constants, "channelResumeType").ok_or_else(invalid)?;
    let thread_id = field_str(request, "threadId").ok_or_else(invalid)?;
    let selection_value = request.get("selection").ok_or_else(invalid)?;
    let selection = normalize_selection(selection_value)?;
    let anchor = request.get("anchorMessageId").cloned().unwrap_or(Value::Null);
    let message_id = if selection.message_id_present {
        anchor.clone()
    } else {
        Value::Null
    };
    let before = if selection.before_present {
        anchor
    } else {
        Value::Null
    };
    let author = selection.author.clone().map_or(Value::Null, Value::String);
    let flag = |value: bool| Value::from(if value { 1 } else { 0 });
    let mut params: Vec<Value> = request
        .get("bindings")
        .and_then(Value::as_array)
        .cloned()
        .ok_or_else(invalid)?;
    params.push(Value::String(thread_id.to_string()));
    params.push(flag(selection.outgoing));
    params.push(flag(selection.notices));
    params.push(flag(selection.active_user_messages));
    params.push(author.clone());
    params.push(author);
    params.push(message_id.clone());
    params.push(message_id);
    params.push(before.clone());
    params.push(before);
    params.push(selection.limit);
    let sql = format!(
        "{cte}\n      SELECT message_json,\n        COALESCE(({columns}) < (SELECT {columns} FROM boundary), 0) AS before_reset,\n        (SELECT provider_session_id FROM projection_turns WHERE thread_id = ? AND turn_id = json_extract(allowed.message_json, '$.turnId')) AS provider_session_id\n      FROM allowed WHERE (author IN ('user', 'assistant', 'agent') OR (? AND author = 'system'\n          AND item_type = '{exchange_type}' AND json_extract(message_json, '$.exchange.direction') = 'outgoing')\n          OR (? AND author = 'system' AND item_type IN ('{no_answer_type}', '{failure_type}')))\n        AND COALESCE(item_type, '') NOT IN ('commentary', '{welcome_type}', '{resume_type}')\n        AND (COALESCE(json_extract(message_json, '$.delivery.status'), 'completed') IN ('completed', 'failed', 'interrupted')\n          OR (? AND author = 'user' AND json_extract(message_json, '$.source') = 'user'\n            AND json_extract(message_json, '$.delivery.status') IN ('starting', 'running')))\n        AND (? IS NULL OR author = ?)\n        AND (? IS NULL OR message_id = ?)\n        AND (? IS NULL OR ({columns}) < (SELECT {columns} FROM allowed WHERE message_id = ?))\n      ORDER BY {desc} LIMIT ?"
    );
    Ok(Value::Object(step(sql, params)))
}

fn history_messages(request: &Value) -> Result<Value, String> {
    let rows = request
        .get("rows")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut messages = Vec::new();
    for row in rows {
        let record = row.as_object().ok_or_else(invalid)?;
        let provider_session_id = match record.get("providerSessionId") {
            Some(Value::Null) => Value::Null,
            Some(Value::String(text)) => Value::String(text.clone()),
            _ => return Err(invalid()),
        };
        let before_reset = match record.get("beforeReset") {
            Some(Value::Number(number)) => Value::Bool(number.as_f64() == Some(1.0)),
            _ => return Err(invalid()),
        };
        let message = record.get("message").cloned().ok_or_else(invalid)?;
        let mut entry = Map::new();
        entry.insert("message".to_string(), message);
        entry.insert("providerSessionId".to_string(), provider_session_id);
        entry.insert("beforeReset".to_string(), before_reset);
        messages.push(Value::Object(entry));
    }
    let mut result = Map::new();
    result.insert("messages".to_string(), Value::Array(messages));
    Ok(Value::Object(result))
}

fn history_messages_full(request: &Value) -> Result<Value, String> {
    let rows = request
        .get("rows")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let messages = request
        .get("messages")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    if rows.len() != messages.len() {
        return Err(invalid());
    }
    let mut out = Vec::with_capacity(rows.len());
    for (row, message) in rows.iter().zip(messages) {
        let record = row.as_object().ok_or_else(invalid)?;
        if !record.contains_key("provider_session_id") || !record.contains_key("before_reset") {
            return Err(invalid());
        }
        let provider_session_id = match record.get("provider_session_id") {
            Some(Value::Null) => Value::Null,
            Some(Value::String(text)) => Value::String(text.clone()),
            _ => return Err(invalid()),
        };
        let before_reset = match record.get("before_reset") {
            Some(Value::Number(number)) => number.as_f64() == Some(1.0),
            _ => return Err(invalid()),
        };
        if !message.is_object() {
            return Err(invalid());
        }
        let mut entry = Map::new();
        entry.insert("message".to_string(), message.clone());
        entry.insert("providerSessionId".to_string(), provider_session_id);
        entry.insert("beforeReset".to_string(), Value::Bool(before_reset));
        out.push(Value::Object(entry));
    }
    let mut result = Map::new();
    result.insert("messages".to_string(), Value::Array(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "providerSession" => provider_session(&request),
        "summary" => summary_value(&request),
        "turnSessionIds" => turn_session_ids(&request),
        "threadProjection" => projection::plan(&request),
        "threadProjectionSnapshot" => projection::plan_snapshot(&request),
        "prepareHistoryPlan" => prepare_history_plan(&request),
        "historyRowsStep" => history_rows_step(&request),
        "historyMessages" => history_messages(&request),
        "historyMessagesFull" => history_messages_full(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_thread_replay_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_thread_replay_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
