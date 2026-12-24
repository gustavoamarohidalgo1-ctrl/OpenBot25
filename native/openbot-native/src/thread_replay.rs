use serde_json::{Map, Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

fn step(sql: String, params: Vec<Value>) -> Value {
    json!({ "sql": sql, "params": params })
}

fn history_cte(constants: &Value) -> Option<String> {
    let ordered = constants.get("orderedCte")?.as_str()?;
    let columns = constants.get("orderKeyColumns")?.as_str()?;
    let desc = constants.get("orderKeyDesc")?.as_str()?;
    Some(format!(
        "{ordered}, visible AS (\n      SELECT ordered.*, message.message_json FROM ordered\n      JOIN projection_thread_messages message ON message.thread_id = ? AND message.message_id = ordered.message_id\n    ), boundary AS (\n      SELECT * FROM visible WHERE item_type = ? AND author = 'system'\n      AND json_extract(message_json, '$.source') = 'system' AND json_extract(message_json, '$.status') = 'completed'\n      ORDER BY {desc} LIMIT 1\n    ), allowed AS (\n      SELECT * FROM visible WHERE ? OR NOT EXISTS (SELECT 1 FROM boundary)\n      OR ({columns}) > (SELECT {columns} FROM boundary)\n    )"
    ))
}

fn run_provider_session(request: &Value) -> Option<Value> {
    let providers = request.get("providers")?.as_array()?;
    let Some(record) = request.get("record").and_then(Value::as_object) else {
        return Some(json!({ "value": null }));
    };
    let text = |key: &str| record.get(key).and_then(Value::as_str);
    let provider = text("provider");
    let state = text("state");
    let resume = record.get("resumeCursor");
    let valid = text("id").is_some()
        && text("threadId").is_some()
        && provider.is_some_and(|candidate| providers.iter().any(|allowed| allowed.as_str() == Some(candidate)))
        && text("externalSessionId").is_some()
        && text("model").is_some()
        && text("effort").is_some()
        && matches!(state, Some("active" | "inactive" | "failed"))
        && text("createdAt").is_some()
        && text("updatedAt").is_some()
        && matches!(resume, Some(Value::String(_) | Value::Null));
    if !valid {
        return Some(json!({ "value": null }));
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
        out.insert(key.to_string(), Value::String(text(key)?.to_string()));
    }
    out.insert("resumeCursor".to_string(), resume?.clone());
    Some(json!({ "value": Value::Object(out) }))
}

fn run_summary(request: &Value) -> Option<Value> {
    let Some(record) = request.get("record").and_then(Value::as_object) else {
        return Some(json!({ "value": null }));
    };
    let text = |key: &str| record.get(key).and_then(Value::as_str);
    let through = record.get("throughMessageId");
    let valid = text("id").is_some()
        && text("threadId").is_some()
        && matches!(through, Some(Value::String(_) | Value::Null))
        && text("text").is_some()
        && matches!(record.get("estimatedTokens"), Some(Value::Number(_)))
        && text("createdAt").is_some();
    if !valid {
        return Some(json!({ "value": null }));
    }
    Some(json!({
        "value": {
            "id": text("id")?,
            "threadId": text("threadId")?,
            "throughMessageId": through?,
            "text": text("text")?,
            "estimatedTokens": record.get("estimatedTokens")?,
            "createdAt": text("createdAt")?
        }
    }))
}

fn run_turn_session_ids(request: &Value) -> Option<Value> {
    let nested = request
        .get("value")
        .and_then(Value::as_object)
        .and_then(|record| record.get("turnProviderSessionIds"))
        .and_then(Value::as_object);
    let mut pairs = Vec::new();
    if let Some(record) = nested {
        for (turn_id, session_id) in record {
            match session_id {
                Value::Null => pairs.push(json!([turn_id, null])),
                Value::String(text) => pairs.push(json!([turn_id, text])),
                _ => {}
            }
        }
    }
    Some(json!({ "value": pairs }))
}

fn run_prepare_history_plan(request: &Value) -> Option<Value> {
    let agent_id = request.get("agentId")?.as_str()?;
    let thread_id = request.get("threadId")?.as_str()?;
    let selection = request.get("selection")?;
    let constants = request.get("constants")?;
    let reset_type = constants.get("contextResetType")?.as_str()?;
    let cte = history_cte(constants)?;
    let across = selection
        .get("acrossResets")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let bindings = vec![
        Value::String(thread_id.to_string()),
        Value::String(thread_id.to_string()),
        Value::String(reset_type.to_string()),
        Value::from(if across { 1 } else { 0 }),
    ];
    let anchor_id = selection
        .get("messageId")
        .and_then(Value::as_str)
        .or_else(|| selection.get("before").and_then(Value::as_str))
        .filter(|anchor| !anchor.is_empty());
    let mut anchors = Vec::new();
    if let Some(anchor) = anchor_id {
        let mut first_params = bindings.clone();
        first_params.push(Value::String(anchor.to_string()));
        anchors.push(step(
            format!("{cte} SELECT message_id FROM allowed WHERE message_id = ?"),
            first_params,
        ));
        let desc = constants.get("orderKeyDesc")?.as_str()?;
        let mut second_params = bindings.clone();
        second_params.push(Value::String(anchor.to_string()));
        anchors.push(step(
            format!(
                "{cte} SELECT message_id FROM allowed WHERE json_extract(message_json, '$.exchange.messageId') = ?\n              ORDER BY {desc} LIMIT 1"
            ),
            second_params,
        ));
    }
    Some(json!({
        "owner": step(
            "SELECT thread_id FROM projection_threads WHERE thread_id = ? AND agent_id = ?".to_string(),
            vec![Value::String(thread_id.to_string()), Value::String(agent_id.to_string())],
        ),
        "boundary": step(format!("{cte} SELECT message_id FROM boundary"), bindings.clone()),
        "anchors": anchors,
        "bindings": bindings
    }))
}

fn run_history_rows_step(request: &Value) -> Option<Value> {
    let constants = request.get("constants")?;
    let cte = history_cte(constants)?;
    let columns = constants.get("orderKeyColumns")?.as_str()?;
    let desc = constants.get("orderKeyDesc")?.as_str()?;
    let exchange_type = constants.get("agentExchangeType")?.as_str()?;
    let no_answer_type = constants.get("noAnswerNoticeType")?.as_str()?;
    let failure_type = constants.get("turnFailureNoticeType")?.as_str()?;
    let welcome_type = constants.get("agentWelcomeType")?.as_str()?;
    let resume_type = constants.get("channelResumeType")?.as_str()?;
    let thread_id = request.get("threadId")?.as_str()?;
    let selection = request.get("selection")?;
    let anchor = request.get("anchorMessageId").cloned().unwrap_or(Value::Null);
    let message_id = if selection
        .get("messageIdPresent")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        anchor.clone()
    } else {
        Value::Null
    };
    let before = if selection
        .get("beforePresent")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        anchor
    } else {
        Value::Null
    };
    let author = selection.get("author").cloned().unwrap_or(Value::Null);
    let flag = |key: &str| {
        Value::from(if selection.get(key).and_then(Value::as_bool).unwrap_or(false) {
            1
        } else {
            0
        })
    };
    let limit = selection.get("limit")?.clone();
    let mut params = request.get("bindings")?.as_array()?.clone();
    params.push(Value::String(thread_id.to_string()));
    params.push(flag("outgoing"));
    params.push(flag("notices"));
    params.push(flag("activeUserMessages"));
    params.push(author.clone());
    params.push(author);
    params.push(message_id.clone());
    params.push(message_id);
    params.push(before.clone());
    params.push(before);
    params.push(limit);
    let sql = format!(
        "{cte}\n      SELECT message_json,\n        COALESCE(({columns}) < (SELECT {columns} FROM boundary), 0) AS before_reset,\n        (SELECT provider_session_id FROM projection_turns WHERE thread_id = ? AND turn_id = json_extract(allowed.message_json, '$.turnId')) AS provider_session_id\n      FROM allowed WHERE (author IN ('user', 'assistant', 'agent') OR (? AND author = 'system'\n          AND item_type = '{exchange_type}' AND json_extract(message_json, '$.exchange.direction') = 'outgoing')\n          OR (? AND author = 'system' AND item_type IN ('{no_answer_type}', '{failure_type}')))\n        AND COALESCE(item_type, '') NOT IN ('commentary', '{welcome_type}', '{resume_type}')\n        AND (COALESCE(json_extract(message_json, '$.delivery.status'), 'completed') IN ('completed', 'failed', 'interrupted')\n          OR (? AND author = 'user' AND json_extract(message_json, '$.source') = 'user'\n            AND json_extract(message_json, '$.delivery.status') IN ('starting', 'running')))\n        AND (? IS NULL OR author = ?)\n        AND (? IS NULL OR message_id = ?)\n        AND (? IS NULL OR ({columns}) < (SELECT {columns} FROM allowed WHERE message_id = ?))\n      ORDER BY {desc} LIMIT ?"
    );
    Some(step(sql, params))
}

fn run_history_messages(request: &Value) -> Option<Value> {
    let rows = request.get("rows")?.as_array()?;
    let mut messages = Vec::with_capacity(rows.len());
    for row in rows {
        let record = row.as_object()?;
        let provider_session_id = match record.get("providerSessionId") {
            Some(Value::Null) => Value::Null,
            Some(Value::String(text)) => Value::String(text.clone()),
            _ => return None,
        };
        let before_reset = match record.get("beforeReset") {
            Some(Value::Number(number)) => Value::Bool(number.as_f64() == Some(1.0)),
            _ => return None,
        };
        messages.push(json!({
            "message": record.get("message")?,
            "providerSessionId": provider_session_id,
            "beforeReset": before_reset
        }));
    }
    Some(json!({ "messages": messages }))
}

fn handle(request: &Value) -> Option<Value> {
    match request.get("op")?.as_str()? {
        "providerSession" => run_provider_session(request),
        "summary" => run_summary(request),
        "turnSessionIds" => run_turn_session_ids(request),
        "prepareHistoryPlan" => run_prepare_history_plan(request),
        "historyRowsStep" => run_history_rows_step(request),
        "historyMessages" => run_history_messages(request),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_thread_replay_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let raw = unsafe { CStr::from_ptr(input) }.to_bytes();
        let request: Value = serde_json::from_slice(raw).ok()?;
        let response = handle(&request)?;
        CString::new(serde_json::to_vec(&response).ok()?).ok()
    })
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_provider_session_summary_and_turn_session_ids() {
        let session = handle(&json!({
            "op": "providerSession",
            "providers": ["codex"],
            "record": {
                "id": "ps1",
                "threadId": "th1",
                "provider": "codex",
                "externalSessionId": "ext1",
                "model": "gpt-5.4",
                "effort": "medium",
                "state": "active",
                "createdAt": "2026-12-13T00:00:00Z",
                "updatedAt": "2026-12-13T00:00:00Z",
                "resumeCursor": null
            }
        }))
        .unwrap();
        assert_eq!(session["value"]["provider"], "codex");

        let summary = handle(&json!({
            "op": "summary",
            "record": {
                "id": "s1",
                "threadId": "th1",
                "throughMessageId": "m1",
                "text": "resumen",
                "estimatedTokens": 42,
                "createdAt": "2026-12-13T00:00:00Z"
            }
        }))
        .unwrap();
        assert_eq!(summary["value"]["estimatedTokens"], 42);

        let pairs = handle(&json!({
            "op": "turnSessionIds",
            "value": { "turnProviderSessionIds": { "t1": "ps1", "t2": null } }
        }))
        .unwrap();
        assert_eq!(pairs["value"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn builds_history_plan_and_rows_step_sql() {
        let constants = json!({
            "orderedCte": "WITH ordered AS (SELECT * FROM t)",
            "orderKeyColumns": "created_at, ordinal",
            "orderKeyDesc": "created_at DESC, ordinal DESC",
            "contextResetType": "reset",
            "agentExchangeType": "exchange",
            "noAnswerNoticeType": "no_answer",
            "turnFailureNoticeType": "turn_failure",
            "agentWelcomeType": "welcome",
            "channelResumeType": "resume"
        });
        let plan = handle(&json!({
            "op": "prepareHistoryPlan",
            "agentId": "a1",
            "threadId": "th1",
            "selection": { "before": "m5", "acrossResets": false },
            "constants": constants
        }))
        .unwrap();
        assert_eq!(plan["anchors"].as_array().unwrap().len(), 2);

        let rows_step = handle(&json!({
            "op": "historyRowsStep",
            "bindings": plan["bindings"],
            "threadId": "th1",
            "selection": {
                "beforePresent": true,
                "messageIdPresent": false,
                "author": null,
                "outgoing": false,
                "notices": false,
                "activeUserMessages": false,
                "limit": 20
            },
            "anchorMessageId": "m5",
            "constants": constants
        }))
        .unwrap();
        assert!(rows_step["sql"].as_str().unwrap().contains("ORDER BY created_at DESC, ordinal DESC LIMIT ?"));
    }

    #[test]
    fn maps_history_message_rows_with_before_reset_flag() {
        let mapped = handle(&json!({
            "op": "historyMessages",
            "rows": [
                { "providerSessionId": "ps1", "beforeReset": 1, "message": {} },
                { "providerSessionId": null, "beforeReset": 0, "message": {} }
            ]
        }))
        .unwrap();
        assert_eq!(mapped["messages"][0]["beforeReset"], true);
        assert_eq!(mapped["messages"][1]["beforeReset"], false);
    }
}
