use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn required_string(request: &Value, field: &str) -> Result<String, String> {
    match request.get(field) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn optional_string(request: &Value, field: &str) -> Result<Option<String>, String> {
    match request.get(field) {
        Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        _ => Err(invalid()),
    }
}

fn required_bool(request: &Value, field: &str) -> Result<bool, String> {
    match request.get(field) {
        Some(Value::Bool(flag)) => Ok(*flag),
        _ => Err(invalid()),
    }
}

fn string_list(request: &Value, field: &str) -> Result<Vec<String>, String> {
    match request.get(field) {
        Some(Value::Array(items)) => {
            let mut values: Vec<String> = Vec::new();
            for item in items {
                match item {
                    Value::String(text) => values.push(text.clone()),
                    _ => return Err(invalid()),
                }
            }
            Ok(values)
        }
        _ => Err(invalid()),
    }
}

fn record_usage_op(request: &Value) -> Result<Value, String> {
    let author = required_string(request, "author")?;
    let status = required_string(request, "status")?;
    let has_item_type = required_bool(request, "hasItemType")?;
    let item_type = optional_string(request, "itemType")?;
    let agent_id = required_string(request, "agentId")?;
    let message_id = required_string(request, "messageId")?;
    let turn_id = optional_string(request, "turnId")?;
    let provider = required_string(request, "provider")?;
    let model = required_string(request, "model")?;
    let created_at = required_string(request, "createdAt")?;
    let author_ok = author == "user" || author == "assistant";
    let assistant_ok = if author == "assistant" {
        let item_bad = has_item_type
            && item_type
                .as_deref()
                .is_some_and(|item| !item.is_empty() && item != "agentMessage" && item != "final_answer");
        status == "completed" && !item_bad
    } else {
        true
    };
    let record = author_ok && assistant_ok;
    let mut result = Map::new();
    result.insert("record".to_string(), Value::Bool(record));
    if record {
        let params = vec![
            Value::String(agent_id),
            Value::String(format!("message:{message_id}")),
            Value::String(turn_id.unwrap_or_default()),
            Value::String(provider),
            Value::String(model),
            Value::String(author),
            Value::String(created_at.clone()),
            Value::String(created_at),
        ];
        result.insert("params".to_string(), Value::Array(params));
    }
    Ok(Value::Object(result))
}

fn record_usage_full(request: &Value) -> Result<Value, String> {
    let input = request
        .get("input")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let agent_id = match input.get("agentId") {
        Some(Value::String(text)) => text.clone(),
        _ => return Err(invalid()),
    };
    let provider = match input.get("provider") {
        Some(Value::String(text)) => text.clone(),
        _ => return Err(invalid()),
    };
    let model = match input.get("model") {
        Some(Value::String(text)) => text.clone(),
        _ => return Err(invalid()),
    };
    let message = input
        .get("message")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let message_id = match message.get("id") {
        Some(Value::String(text)) => text.clone(),
        _ => return Err(invalid()),
    };
    let author = match message.get("author") {
        Some(Value::String(text)) => text.clone(),
        _ => return Err(invalid()),
    };
    let status = match message.get("status") {
        Some(Value::String(text)) => text.clone(),
        _ => return Err(invalid()),
    };
    let created_at = match message.get("createdAt") {
        Some(Value::String(text)) => text.clone(),
        _ => return Err(invalid()),
    };
    let turn_id = match message.get("turnId") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        _ => return Err(invalid()),
    };
    let item_type = match message.get("itemType") {
        None => None,
        Some(Value::String(text)) => Some(text.clone()),
        _ => return Err(invalid()),
    };
    let has_item_type = message.get("itemType").is_some();
    let author_ok = author == "user" || author == "assistant";
    let assistant_ok = if author == "assistant" {
        let item_bad = has_item_type
            && item_type
                .as_deref()
                .is_some_and(|item| !item.is_empty() && item != "agentMessage" && item != "final_answer");
        status == "completed" && !item_bad
    } else {
        true
    };
    let record = author_ok && assistant_ok;
    let mut decision = Map::new();
    decision.insert("record".to_string(), Value::Bool(record));
    if record {
        let params = vec![
            Value::String(agent_id),
            Value::String(format!("message:{message_id}")),
            Value::String(turn_id.unwrap_or_default()),
            Value::String(provider),
            Value::String(model),
            Value::String(author),
            Value::String(created_at.clone()),
            Value::String(created_at),
        ];
        decision.insert("params".to_string(), Value::Array(params));
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(decision));
    Ok(Value::Object(result))
}

fn cost_basis_op(request: &Value) -> Result<Value, String> {
    let provider = required_string(request, "provider")?;
    let key_only = string_list(request, "keyOnlyProviders")?;
    let text = if provider == "opencode" {
        "OpenCode session cost report; API-equivalent rates, not subscription charges"
    } else if provider == "grok" {
        "Grok CLI prompt cost report"
    } else if provider == "pi" || key_only.contains(&provider) {
        "Pi session cost report; rates of Pi's model list, not subscription charges"
    } else if provider == "acp" {
        "Custom agent session cost report"
    } else {
        "Claude SDK list-price estimate; https://platform.claude.com/docs/en/about-claude/pricing; verified 2026-09-07"
    };
    let mut result = Map::new();
    result.insert("text".to_string(), Value::String(text.to_string()));
    Ok(Value::Object(result))
}

const TOKEN_KEYS: [&str; 4] = ["uncachedInput", "cachedInput", "cacheCreation", "output"];

fn token_counts(tokens: &Value) -> Option<[Option<u64>; 4]> {
    let mut counts = [None; 4];
    for (slot, key) in counts.iter_mut().zip(TOKEN_KEYS) {
        let value = tokens.get(key)?;
        if !value.is_null() {
            *slot = Some(value.as_u64()?);
        }
    }
    Some(counts)
}

fn token_object<T: Into<Value>>(counts: [Option<T>; 4]) -> Value {
    let mut tokens = Map::new();
    for (key, count) in TOKEN_KEYS.into_iter().zip(counts) {
        tokens.insert(key.to_string(), count.map_or(Value::Null, Into::into));
    }
    Value::Object(tokens)
}

fn read_cost(value: &Value) -> Option<Option<f64>> {
    if value.is_null() {
        return Some(None);
    }
    if let Value::Number(number) = value {
        return Some(number.as_f64());
    }
    Some(Some(value.as_str()?.parse().ok()?))
}

fn cost_text(value: f64) -> String {
    if value == f64::INFINITY {
        "Infinity".to_string()
    } else if value == f64::NEG_INFINITY {
        "-Infinity".to_string()
    } else {
        value.to_string()
    }
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|number| number != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

fn counter_plan_full(request: &Value) -> Result<Value, String> {
    let sample = request
        .get("sample")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let turn = match sample.get("turnId") {
        Some(Value::String(text)) => text.clone(),
        _ => return Err(invalid()),
    };
    let baseline = match sample.get("baseline") {
        Some(Value::Bool(flag)) => *flag,
        _ => return Err(invalid()),
    };
    let stored = request.get("stored").ok_or_else(invalid)?;
    let previous = match sample.get("previousTokens") {
        Some(Value::Null) | None => Value::Null,
        Some(value) => value.clone(),
    };
    let before = if !stored.is_null() {
        Some(token_counts(stored).ok_or_else(invalid)?)
    } else if !baseline && !previous.is_null() {
        Some(token_counts(&previous).ok_or_else(invalid)?)
    } else {
        None
    };
    let mut checkpoint = token_counts(request.get("tokens").ok_or_else(invalid)?).ok_or_else(invalid)?;
    let mut delta = checkpoint;
    if let Some(previous) = before {
        for (index, prior) in previous.into_iter().enumerate() {
            let current = checkpoint[index];
            delta[index] = current.zip(prior).map(|(now, old)| now.saturating_sub(old));
            checkpoint[index] = current.max(prior);
        }
    }
    let separate = sample.get("costCounterId").is_some_and(truthy);
    let reported = read_cost(sample.get("reportedCost").unwrap_or(&Value::Null)).ok_or_else(invalid)?;
    let previous_cost = read_cost(request.get("previousCost").unwrap_or(&Value::Null)).ok_or_else(invalid)?;
    let cost = reported.map_or(previous_cost, |current| {
        Some(if current.is_nan() {
            current
        } else {
            current.max(previous_cost.unwrap_or(0.0))
        })
    });
    let zero_unpriced = match sample.get("zeroCostUnpriced") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(_) => return Err(invalid()),
    };
    let probe_session = separate && reported.is_some() && previous_cost.is_none();
    let reported_delta = reported
        .filter(|_| separate || before.is_none() || previous_cost.is_some())
        .map(|current| {
            let difference = current - previous_cost.unwrap_or(0.0);
            if difference < 0.0 { 0.0 } else { difference }
        })
        .filter(|delta| !zero_unpriced || *delta != 0.0);
    let record = (before.is_some() || !baseline) && turn != "baseline";
    let mut plan = Map::new();
    plan.insert("checkpoint".to_string(), token_object(checkpoint));
    plan.insert("delta".to_string(), token_object(delta));
    plan.insert("includeCost".to_string(), Value::Bool(!separate));
    plan.insert("writeCost".to_string(), Value::Bool(separate && reported.is_some()));
    plan.insert("probeSession".to_string(), Value::Bool(probe_session));
    plan.insert("record".to_string(), Value::Bool(record));
    plan.insert(
        "cost".to_string(),
        cost.map_or(Value::Null, |value| Value::String(cost_text(value))),
    );
    plan.insert(
        "reportedDelta".to_string(),
        reported_delta.map_or(Value::Null, |value| Value::String(cost_text(value))),
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(plan));
    Ok(Value::Object(result))
}

fn turn_models_full(request: &Value) -> Result<Value, String> {
    let mut positions = std::collections::HashMap::new();
    let mut models: Vec<(String, String, [Option<f64>; 4])> = Vec::new();
    let rows = request
        .get("rows")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    for row in rows {
        let record = row.as_object().ok_or_else(invalid)?;
        let provider = match record.get("provider") {
            Some(Value::String(text)) => text.clone(),
            _ => return Err(invalid()),
        };
        let model = match record.get("model") {
            Some(Value::String(text)) => text.clone(),
            _ => return Err(invalid()),
        };
        let index = *positions
            .entry((provider.clone(), model.clone()))
            .or_insert_with(|| {
                models.push((provider, model, [Some(0.0_f64); 4]));
                models.len() - 1
            });
        let counts = token_counts(record.get("tokens").ok_or_else(invalid)?).ok_or_else(invalid)?;
        for (total, count) in models[index].2.iter_mut().zip(counts) {
            *total = total.zip(count).map(|(sum, count)| sum + count as f64);
        }
    }
    let models: Vec<Value> = models
        .into_iter()
        .map(|(provider, model, counts)| {
            let mut tokens = Map::new();
            tokens.insert("uncachedInput".to_string(), counts[0].map_or(Value::Null, |value| {
                serde_json::Number::from_f64(value).map_or(Value::Null, Value::Number)
            }));
            tokens.insert("cachedInput".to_string(), counts[1].map_or(Value::Null, |value| {
                serde_json::Number::from_f64(value).map_or(Value::Null, Value::Number)
            }));
            tokens.insert("cacheCreation".to_string(), counts[2].map_or(Value::Null, |value| {
                serde_json::Number::from_f64(value).map_or(Value::Null, Value::Number)
            }));
            tokens.insert("output".to_string(), counts[3].map_or(Value::Null, |value| {
                serde_json::Number::from_f64(value).map_or(Value::Null, Value::Number)
            }));
            let mut row = Map::new();
            row.insert("provider".to_string(), Value::String(provider));
            row.insert("model".to_string(), Value::String(model));
            row.insert("tokens".to_string(), Value::Object(tokens));
            Value::Object(row)
        })
        .collect();
    let mut result = Map::new();
    result.insert("models".to_string(), Value::Array(models));
    Ok(Value::Object(result))
}

fn turn_totals_full(request: &Value) -> Result<Value, String> {
    let rows = request
        .get("rows")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut tokens = 0.0;
    let mut cached = 0.0;
    let mut cost = Some(0.0);
    for row in rows {
        let record = row.as_object().ok_or_else(invalid)?;
        let counts = token_counts(record.get("tokens").ok_or_else(invalid)?).ok_or_else(invalid)?;
        for value in counts.iter().flatten() {
            tokens += *value as f64;
        }
        cached += counts[1].unwrap_or(0) as f64;
        let row_cost = read_cost(record.get("cost").unwrap_or(&Value::Null)).ok_or_else(invalid)?;
        cost = cost.zip(row_cost).map(|(sum, value)| sum + value);
    }
    let mut total = Map::new();
    total.insert("tokens".to_string(), Value::from(tokens));
    total.insert("cachedInput".to_string(), Value::from(cached));
    total.insert(
        "cost".to_string(),
        cost.map_or(Value::Null, |value| Value::String(cost_text(value))),
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(total));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "recordUsage" => record_usage_op(&request),
        "costBasis" => cost_basis_op(&request),
        "recordUsageFull" => record_usage_full(&request),
        "counterPlanFull" => counter_plan_full(&request),
        "turnModelsFull" => turn_models_full(&request),
        "turnTotalsFull" => turn_totals_full(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_agent_usage_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_agent_usage_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
