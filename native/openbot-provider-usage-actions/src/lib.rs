use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

struct RecordInput<'a> {
    agent_id: &'a str,
    session_id: &'a str,
    turn_id: &'a str,
    provider: &'a str,
    model: &'a str,
    counter_id: &'a str,
    previous_tokens: Option<Value>,
    extra: Vec<(String, Value)>,
}

fn record_value(input: &RecordInput) -> Value {
    let agent_id = input.agent_id;
    let session_id = input.session_id;
    let turn_id = input.turn_id;
    let provider = input.provider;
    let model = input.model;
    let counter_id = input.counter_id;
    let previous_tokens = &input.previous_tokens;
    let extra = &input.extra;
    let mut out = Map::new();
    out.insert("op".to_string(), Value::String("record".to_string()));
    out.insert("agentId".to_string(), Value::String(agent_id.to_string()));
    out.insert("sessionId".to_string(), Value::String(session_id.to_string()));
    out.insert("turnId".to_string(), Value::String(turn_id.to_string()));
    out.insert("provider".to_string(), Value::String(provider.to_string()));
    out.insert("model".to_string(), Value::String(model.to_string()));
    out.insert("counterId".to_string(), Value::String(counter_id.to_string()));
    out.insert(
        "previousTokens".to_string(),
        previous_tokens.clone().unwrap_or(Value::Null),
    );
    for (key, value) in extra {
        out.insert(key.clone(), value.clone());
    }
    Value::Object(out)
}

fn provider_usage_actions(input: &Map<String, Value>) -> Value {
    let method = input.get("method").and_then(Value::as_str).unwrap_or("");
    let provider = input.get("provider").and_then(Value::as_str).unwrap_or("");
    let agent_id = input.get("agentId").and_then(Value::as_str).unwrap_or("");
    let session_id = input.get("sessionId").and_then(Value::as_str).unwrap_or("");
    let agent_model = input.get("agentModel").and_then(Value::as_str).unwrap_or("");
    let empty = Map::new();
    let params = input.get("params").and_then(Value::as_object).unwrap_or(&empty);
    let text_of = |record: &Map<String, Value>, key: &str| -> Option<String> {
        record.get(key).and_then(Value::as_str).map(|text| text.to_string())
    };
    let turn_model = input.get("turnModel").and_then(Value::as_str);
    let mut actions: Vec<Value> = Vec::new();
    if method == "turn/started" {
        let turn_id = params
            .get("turn")
            .and_then(Value::as_object)
            .and_then(|record| text_of(record, "id"));
        if let Some(turn) = turn_id
            && !turn.is_empty()
        {
            let mut action = Map::new();
            action.insert("op".to_string(), Value::String("startTurn".to_string()));
            action.insert("agentId".to_string(), Value::String(agent_id.to_string()));
            action.insert("sessionId".to_string(), Value::String(session_id.to_string()));
            action.insert("turnId".to_string(), Value::String(turn));
            action.insert("provider".to_string(), Value::String(provider.to_string()));
            action.insert("model".to_string(), Value::String(agent_model.to_string()));
            actions.push(Value::Object(action));
        }
        return Value::Array(actions);
    }
    if method == "model/rerouted" {
        let turn_id = text_of(params, "turnId");
        let model = text_of(params, "toModel");
        if let (Some(turn), Some(model)) = (turn_id, model)
            && input.get("modelValid").and_then(Value::as_bool) == Some(true)
        {
            let mut action = Map::new();
            action.insert("op".to_string(), Value::String("reroute".to_string()));
            action.insert("agentId".to_string(), Value::String(agent_id.to_string()));
            action.insert("sessionId".to_string(), Value::String(session_id.to_string()));
            action.insert("turnId".to_string(), Value::String(turn));
            action.insert("model".to_string(), Value::String(model));
            actions.push(Value::Object(action));
        }
        return Value::Array(actions);
    }
    if method != "thread/tokenUsage/updated" && method != "openbot/usage" {
        return Value::Array(actions);
    }
    let turn_id = text_of(params, "turnId").unwrap_or_else(|| "baseline".to_string());
    let model = turn_model.unwrap_or(agent_model);
    if provider == "codex" {
        let tokens = input.get("codexTokens").and_then(Value::as_object);
        let Some(tokens_record) = tokens else {
            return Value::Array(actions);
        };
        let last = input.get("codexLast");
        let previous = input.get("codexPrevious");
        actions.push(record_value(&RecordInput {
            agent_id,
            session_id,
            turn_id: &turn_id,
            provider,
            model,
            counter_id: &format!("{session_id}:codex:cache-writes"),
            previous_tokens: previous.cloned(),
            extra: vec![
                (
                    "lastRequestInputTokens".to_string(),
                    input.get("codexLastRequestInputTokens").cloned().unwrap_or(Value::Null),
                ),
                ("tokens".to_string(), Value::Object(tokens_record.clone())),
                (
                    "baseline".to_string(),
                    Value::Bool(turn_id == "baseline" || previous.is_none()),
                ),
            ],
        }));
        let _ = last;
        return Value::Array(actions);
    }
    if provider == "claude" {
        let counter_id = text_of(params, "counterId");
        let Some(counter) = counter_id else {
            return Value::Array(actions);
        };
        if let Some(entries) = input.get("claudeEntries").and_then(Value::as_array) {
            for entry in entries {
                let Some(record) = entry.as_object() else {
                    continue;
                };
                let entry_model = record.get("model").and_then(Value::as_str).unwrap_or("");
                let tokens = record.get("tokens").cloned().unwrap_or(Value::Null);
                actions.push(record_value(&RecordInput {
                    agent_id,
                    session_id,
                    turn_id: &turn_id,
                    provider,
                    model: entry_model,
                    counter_id: &format!("{session_id}:{counter}:{entry_model}"),
                    previous_tokens: record.get("previousTokens").cloned(),
                    extra: vec![
                        ("tokens".to_string(), tokens),
                        (
                            "baseline".to_string(),
                            Value::Bool(false),
                        ),
                        (
                            "reportedCost".to_string(),
                            record.get("reportedCost").cloned().unwrap_or(Value::Null),
                        ),
                        (
                            "requestTokens".to_string(),
                            record.get("requestTokens").cloned().unwrap_or(Value::Null),
                        ),
                    ],
                }));
            }
        }
        return Value::Array(actions);
    }
    if let Some(generic) = input.get("genericRecord").and_then(Value::as_object) {
        let counter_id = generic
            .get("counterId")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let generic_model = generic
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or(model)
            .to_string();
        let mut extra: Vec<(String, Value)> = vec![
            (
                "tokens".to_string(),
                generic.get("tokens").cloned().unwrap_or(Value::Null),
            ),
            (
                "baseline".to_string(),
                Value::Bool(generic.get("baseline").and_then(Value::as_bool) == Some(true)),
            ),
        ];
        if let Some(cost_counter) = generic.get("costCounterId").and_then(Value::as_str)
            && !cost_counter.is_empty()
        {
            extra.push(("costCounterId".to_string(), Value::String(cost_counter.to_string())));
        }
        if let Some(cost) = generic.get("reportedCost") {
            extra.push(("reportedCost".to_string(), cost.clone()));
        }
        if generic.get("zeroCostUnpriced").and_then(Value::as_bool) == Some(true) {
            extra.push(("zeroCostUnpriced".to_string(), Value::Bool(true)));
        }
        actions.push(record_value(&RecordInput {
            agent_id,
            session_id,
            turn_id: &turn_id,
            provider,
            model: &generic_model,
            counter_id: &counter_id,
            previous_tokens: None,
            extra,
        }));
    }
    Value::Array(actions)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "providerUsageActionsAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(provider_usage_actions(input))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_provider_usage_actions_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_provider_usage_actions_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
