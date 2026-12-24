use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};







fn invalid() -> String {
    "invalidRequest".to_string()
}

const MAX_SAFE: f64 = 9_007_199_254_740_991.0;

fn count_of(value: Option<&Value>) -> Option<i64> {
    let number = value?.as_f64()?;
    if !number.is_finite() || number < 0.0 || number.fract() != 0.0 || number > MAX_SAFE {
        return None;
    }
    Some(number as i64)
}

fn count_result(value: Option<i64>) -> Value {
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        value.map_or(Value::Null, |count| Value::Number(count.into())),
    );
    Value::Object(result)
}

fn tokens_value(
    uncached: Option<i64>,
    cached: Option<i64>,
    creation: Option<i64>,
    output: Option<i64>,
) -> Value {
    let mut tokens = Map::new();
    tokens.insert(
        "uncachedInput".to_string(),
        uncached.map_or(Value::Null, |count| Value::Number(count.into())),
    );
    tokens.insert(
        "cachedInput".to_string(),
        cached.map_or(Value::Null, |count| Value::Number(count.into())),
    );
    tokens.insert(
        "cacheCreation".to_string(),
        creation.map_or(Value::Null, |count| Value::Number(count.into())),
    );
    tokens.insert(
        "output".to_string(),
        output.map_or(Value::Null, |count| Value::Number(count.into())),
    );
    Value::Object(tokens)
}

fn tokens_result(tokens: Option<Value>) -> Value {
    let mut result = Map::new();
    result.insert("tokens".to_string(), tokens.unwrap_or(Value::Null));
    Value::Object(result)
}

fn count_op(request: &Value) -> Result<Value, String> {
    Ok(count_result(count_of(request.get("value"))))
}

fn acp_tokens_op(request: &Value) -> Result<Value, String> {
    let input = count_of(request.get("input"));
    let cached = count_of(request.get("cached"));
    let creation = count_of(request.get("creation"));
    let output = count_of(request.get("output"));
    let uncached = match (input, cached, creation) {
        (Some(i), Some(c), Some(w)) if i >= c + w => Some(i - c - w),
        _ => None,
    };
    Ok(tokens_result(Some(tokens_value(
        uncached, cached, creation, output,
    ))))
}

fn raw_tokens_op(request: &Value) -> Result<Value, String> {
    let tokens = tokens_value(
        count_of(request.get("input")),
        count_of(request.get("cached")),
        count_of(request.get("creation")),
        count_of(request.get("output")),
    );
    Ok(tokens_result(Some(tokens)))
}

fn codex_tokens_op(request: &Value) -> Result<Value, String> {
    let present = match request.get("present") {
        Some(Value::Bool(flag)) => *flag,
        _ => return Err(invalid()),
    };
    if !present {
        return Ok(tokens_result(None));
    }
    let input = count_of(request.get("input"));
    let cached = count_of(request.get("cached"));
    let written = count_of(request.get("written")).unwrap_or(0);
    let output = count_of(request.get("output"));
    let uncached = match (input, cached) {
        (Some(i), Some(c)) if c + written <= i => Some(i - c - written),
        _ => None,
    };
    Ok(tokens_result(Some(tokens_value(
        uncached,
        cached,
        Some(written),
        output,
    ))))
}

struct TokenParts {
    uncached: Option<i64>,
    cached: Option<i64>,
    creation: Option<i64>,
    output: Option<i64>,
}

fn parts_of(record: &Map<String, Value>) -> TokenParts {
    TokenParts {
        uncached: count_of(record.get("uncachedInput")),
        cached: count_of(record.get("cachedInput")),
        creation: count_of(record.get("cacheCreation")),
        output: count_of(record.get("output")),
    }
}

fn record_of<'a>(request: &'a Value, field: &str) -> Result<&'a Map<String, Value>, String> {
    match request.get(field) {
        Some(Value::Object(record)) => Ok(record),
        _ => Err(invalid()),
    }
}

fn before_op(request: &Value) -> Result<Value, String> {
    let total = parts_of(record_of(request, "total")?);
    let last = parts_of(record_of(request, "last")?);
    let fields = [
        (total.uncached, last.uncached),
        (total.cached, last.cached),
        (total.creation, last.creation),
        (total.output, last.output),
    ];
    let mut diffs: Vec<i64> = Vec::new();
    for (all, part) in fields {
        match (all, part) {
            (Some(a), Some(p)) => diffs.push(a - p),
            _ => return Ok(tokens_result(None)),
        }
    }
    if diffs.iter().any(|diff| *diff < 0) {
        return Ok(tokens_result(None));
    }
    Ok(tokens_result(Some(tokens_value(
        Some(diffs[0]),
        Some(diffs[1]),
        Some(diffs[2]),
        Some(diffs[3]),
    ))))
}

fn sum_op(request: &Value) -> Result<Value, String> {
    let tokens = parts_of(record_of(request, "tokens")?);
    let value = match (tokens.uncached, tokens.cached, tokens.creation) {
        (Some(a), Some(b), Some(c)) => Some(a + b + c),
        _ => None,
    };
    Ok(count_result(value))
}

fn earlier_op(request: &Value) -> Result<Value, String> {
    let total = parts_of(record_of(request, "total")?);
    let recent = parts_of(record_of(request, "recent")?);
    let clamp_diff = |all: Option<i64>, part: Option<i64>| -> Option<i64> {
        match (all, part) {
            (Some(a), Some(p)) => Some((a - p).max(0)),
            _ => None,
        }
    };
    let tokens = tokens_value(
        clamp_diff(total.uncached, recent.uncached),
        clamp_diff(total.cached, recent.cached),
        clamp_diff(total.creation, recent.creation),
        clamp_diff(total.output, recent.output),
    );
    Ok(tokens_result(Some(tokens)))
}

fn cost_op(request: &Value) -> Result<Value, String> {
    let value = match request.get("value") {
        Some(Value::Number(number)) => number.as_f64(),
        _ => None,
    };
    let accepted = value.filter(|number| number.is_finite() && *number >= 0.0);
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        accepted.map_or(Value::Null, |number| {
            serde_json::Number::from_f64(number).map_or(Value::Null, Value::Number)
        }),
    );
    Ok(Value::Object(result))
}

fn turn_model_op(request: &Value) -> Result<Value, String> {
    let direct = match request.get("directPresent") {
        Some(Value::Bool(flag)) => *flag,
        _ => return Err(invalid()),
    };
    let plain_differs = match request.get("plainDiffers") {
        Some(Value::Bool(flag)) => *flag,
        _ => return Err(invalid()),
    };
    let plain_in_models = match request.get("plainInModels") {
        Some(Value::Bool(flag)) => *flag,
        _ => return Err(invalid()),
    };
    let fallback = match request.get("fallbackPresent") {
        Some(Value::Bool(flag)) => *flag,
        _ => return Err(invalid()),
    };
    let choice = if direct {
        "model"
    } else if plain_differs && !plain_in_models && fallback {
        "plain"
    } else {
        "none"
    };
    let mut result = Map::new();
    result.insert("choice".to_string(), Value::String(choice.to_string()));
    Ok(Value::Object(result))
}

fn uc_text(record: &Value, key: &str) -> String {
    record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn uc_get_string(params: &Value, key: &str) -> Option<String> {
    params.get(key).and_then(Value::as_str).map(|text| text.to_string())
}

fn uc_get_record<'a>(params: &'a Value, key: &str) -> Option<&'a Map<String, Value>> {
    params.get(key).and_then(Value::as_object)
}

fn uc_count(value: Option<&Value>) -> Option<i64> {
    let number = value.and_then(Value::as_f64)?;
    if number.is_finite() && number >= 0.0 && number.fract() == 0.0 && number <= 9_007_199_254_740_992.0 {
        Some(number as i64)
    } else {
        None
    }
}

fn uc_count_or_zero(record: &Map<String, Value>, key: &str) -> Option<i64> {
    match record.get(key) {
        None | Some(Value::Null) => Some(0),
        Some(value) => uc_count(Some(value)),
    }
}

fn uc_cost(value: Option<&Value>) -> Option<f64> {
    let number = value.and_then(Value::as_f64)?;
    if number.is_finite() && number >= 0.0 {
        Some(number)
    } else {
        None
    }
}

fn uc_tokens_json(tokens: &[Option<i64>; 4]) -> Value {
    let part = |value: Option<i64>| -> Value {
        value.map_or(Value::Null, |amount| serde_json::json!(amount))
    };
    serde_json::json!({
        "uncachedInput": part(tokens[0]),
        "cachedInput": part(tokens[1]),
        "cacheCreation": part(tokens[2]),
        "output": part(tokens[3]),
    })
}

fn uc_raw_tokens(record: &Map<String, Value>) -> [Option<i64>; 4] {
    [
        uc_count(record.get("inputTokens")),
        uc_count(record.get("cacheReadInputTokens")),
        uc_count(record.get("cacheCreationInputTokens")),
        uc_count(record.get("outputTokens")),
    ]
}

fn uc_acp_tokens(record: &Map<String, Value>) -> [Option<i64>; 4] {
    let input = uc_count(record.get("inputTokens"));
    let cached = uc_count_or_zero(record, "cachedReadTokens");
    let creation = uc_count_or_zero(record, "cachedWriteTokens");
    let uncached = match (input, cached, creation) {
        (Some(total), Some(read), Some(written)) if total >= read + written => Some(total - read - written),
        _ => None,
    };
    [uncached, cached, creation, uc_count(record.get("outputTokens"))]
}

fn uc_codex_tokens(breakdown: Option<&Map<String, Value>>) -> Option<[Option<i64>; 4]> {
    let record = breakdown?;
    let input = uc_count(record.get("inputTokens"));
    let cached = uc_count(record.get("cachedInputTokens"));
    let written = uc_count(record.get("cacheWriteInputTokens")).unwrap_or(0);
    let uncached = match (input, cached) {
        (Some(total), Some(read)) if read + written <= total => Some(total - read - written),
        _ => None,
    };
    Some([uncached, cached, Some(written), uc_count(record.get("outputTokens"))])
}

fn uc_before(total: &[Option<i64>; 4], last: &[Option<i64>; 4]) -> Option<[Option<i64>; 4]> {
    if total.iter().any(Option::is_none) || last.iter().any(Option::is_none) {
        return None;
    }
    let result = [
        Some(total[0].unwrap() - last[0].unwrap()),
        Some(total[1].unwrap() - last[1].unwrap()),
        Some(total[2].unwrap() - last[2].unwrap()),
        Some(total[3].unwrap() - last[3].unwrap()),
    ];
    if result.iter().all(|value| value.unwrap_or(-1) >= 0) {
        Some(result)
    } else {
        None
    }
}

fn uc_earlier(total: &[Option<i64>; 4], recent: &[Option<i64>; 4]) -> [Option<i64>; 4] {
    let mut result = *total;
    for index in 0..4 {
        result[index] = match (total[index], recent[index]) {
            (Some(all), Some(part)) => Some((all - part).max(0)),
            _ => None,
        };
    }
    result
}

fn uc_sum(tokens: &[Option<i64>; 4]) -> Option<i64> {
    match (tokens[0], tokens[1], tokens[2]) {
        (Some(a), Some(b), Some(c)) => Some(a + b + c),
        _ => None,
    }
}

fn uc_is_agent_model(text: &str) -> bool {
    let length = text.chars().count();
    if length == 0 || length > 160 {
        return false;
    }
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !first.is_ascii_alphanumeric() {
        return false;
    }
    chars.all(|ch| {
        ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | ':' | '/' | '[' | ']' | ',' | '=' | '-')
    })
}

fn uc_none() -> Result<Value, String> {
    let mut out = Map::new();
    out.insert("value".to_string(), Value::String("{\"kind\":\"none\"}".to_string()));
    Ok(Value::Object(out))
}

fn uc_descriptor(value: Value) -> Result<Value, String> {
    let mut out = Map::new();
    out.insert("value".to_string(), Value::String(value.to_string()));
    Ok(Value::Object(out))
}

fn collect_usage_op(request: &Value) -> Result<Value, String> {
    let method = uc_text(request, "method");
    let params = request.get("params").cloned().unwrap_or(Value::Null);
    let agent_id = uc_text(request, "agentId");
    let agent_model = uc_text(request, "agentModel");
    let session_id = uc_text(request, "sessionId");
    let provider = uc_text(request, "provider");
    let session_created_at = uc_text(request, "sessionCreatedAt");
    let turn_model = request.get("turnModel").and_then(Value::as_str).map(|text| text.to_string());
    let collection_started_at = uc_text(request, "collectionStartedAt");
    let covers_model = request.get("coversModel").and_then(Value::as_bool) == Some(true);
    let key_only = request.get("keyOnlyProvider").and_then(Value::as_bool) == Some(true);
    let base_record = |turn_id: &str, model: &str, counter_id: &str| -> Map<String, Value> {
        let mut record = Map::new();
        record.insert("agentId".to_string(), Value::String(agent_id.clone()));
        record.insert("sessionId".to_string(), Value::String(session_id.clone()));
        record.insert("turnId".to_string(), Value::String(turn_id.to_string()));
        record.insert("provider".to_string(), Value::String(provider.clone()));
        record.insert("model".to_string(), Value::String(model.to_string()));
        record.insert("counterId".to_string(), Value::String(counter_id.to_string()));
        record
    };
    let records_result = |records: Vec<Value>| -> Result<Value, String> {
        uc_descriptor(serde_json::json!({ "kind": "records", "records": records }))
    };
    if method == "turn/started" {
        let turn_id = uc_get_record(&params, "turn").and_then(|turn| uc_get_string(&Value::Object(turn.clone()), "id"));
        return match turn_id {
            Some(turn_id) => uc_descriptor(serde_json::json!({ "kind": "startTurn", "turnId": turn_id })),
            None => uc_none(),
        };
    }
    if method == "model/rerouted" {
        let turn_id = uc_get_string(&params, "turnId");
        let model = uc_get_string(&params, "toModel");
        return match (turn_id, model) {
            (Some(turn_id), Some(model)) if uc_is_agent_model(&model) => {
                uc_descriptor(serde_json::json!({ "kind": "reroute", "turnId": turn_id, "model": model }))
            }
            _ => uc_none(),
        };
    }
    if method != "thread/tokenUsage/updated" && method != "openbot/usage" {
        return uc_none();
    }
    let turn_id = uc_get_string(&params, "turnId").unwrap_or_else(|| "baseline".to_string());
    if provider == "codex" {
        let Some(token_usage) = uc_get_record(&params, "tokenUsage") else {
            return uc_none();
        };
        let Some(tokens) = uc_codex_tokens(uc_get_record(&Value::Object(token_usage.clone()), "total")) else {
            return uc_none();
        };
        let last = uc_codex_tokens(uc_get_record(&Value::Object(token_usage.clone()), "last"));
        let previous = last.and_then(|last_tokens| uc_before(&tokens, &last_tokens));
        let last_input = last.as_ref().and_then(uc_sum);
        let model = turn_model.clone().unwrap_or_else(|| agent_model.clone());
        let mut record = base_record(&turn_id, &model, &format!("{session_id}:codex:cache-writes"));
        record.insert(
            "previousTokens".to_string(),
            previous.map_or(Value::Null, |parts| uc_tokens_json(&parts)),
        );
        record.insert(
            "lastRequestInputTokens".to_string(),
            last_input.map_or(Value::Null, |amount| serde_json::json!(amount)),
        );
        record.insert("tokens".to_string(), uc_tokens_json(&tokens));
        record.insert(
            "baseline".to_string(),
            Value::Bool(turn_id == "baseline" || previous.is_none()),
        );
        return records_result(vec![Value::Object(record)]);
    }
    if provider == "claude" {
        let Some(models) = uc_get_record(&params, "modelUsage").cloned() else {
            return uc_none();
        };
        let Some(counter_id) = uc_get_string(&params, "counterId") else {
            return uc_none();
        };
        let turn_models = uc_get_record(&params, "turnModelUsage").cloned();
        let mut records: Vec<Value> = Vec::new();
        for (model, value) in &models {
            let Some(entry) = value.as_object() else {
                continue;
            };
            if !uc_is_agent_model(model) {
                continue;
            }
            let turn_entry: Option<Map<String, Value>> = turn_models.as_ref().and_then(|turns| {
                let direct = turns.get(model).and_then(Value::as_object).cloned();
                if direct.is_some() {
                    return direct;
                }
                let plain = model.strip_suffix("[1m]").unwrap_or(model);
                if plain != model && !models.contains_key(plain) {
                    turns.get(plain).and_then(Value::as_object).cloned()
                } else {
                    None
                }
            });
            let tokens = uc_raw_tokens(entry);
            let mut record = base_record(&turn_id, model, &format!("{session_id}:{counter_id}:{model}"));
            let previous = turn_models.as_ref().map(|_| {
                let recent: [Option<i64>; 4] = match &turn_entry {
                    Some(turn) => uc_raw_tokens(turn),
                    None => [Some(0), Some(0), Some(0), Some(0)],
                };
                uc_earlier(&tokens, &recent)
            });
            record.insert(
                "previousTokens".to_string(),
                previous.map_or(Value::Null, |parts| uc_tokens_json(&parts)),
            );
            let request_tokens = turn_entry
                .as_ref()
                .and_then(|turn| turn.get("requests"))
                .and_then(Value::as_array)
                .map(|requests| {
                    requests
                        .iter()
                        .filter_map(Value::as_object)
                        .map(uc_raw_tokens)
                        .map(|parts| uc_tokens_json(&parts))
                        .collect::<Vec<Value>>()
                });
            record.insert(
                "requestTokens".to_string(),
                request_tokens.map_or(Value::Null, Value::Array),
            );
            record.insert("baseline".to_string(), Value::Bool(false));
            record.insert("tokens".to_string(), uc_tokens_json(&tokens));
            let cost_basis = entry.get("costBasis").and_then(Value::as_str).unwrap_or("");
            let reported = if cost_basis == "unknown" || cost_basis == "managed" {
                None
            } else {
                uc_cost(entry.get("costUSD"))
            };
            record.insert(
                "reportedCost".to_string(),
                reported.map_or(Value::Null, |amount| serde_json::json!(amount)),
            );
            records.push(Value::Object(record));
        }
        return records_result(records);
    }
    let Some(usage_record) = uc_get_record(&params, "usage").cloned() else {
        return uc_none();
    };
    let model = turn_model.clone().unwrap_or_else(|| agent_model.clone());
    let prompt_part = uc_get_string(&params, "promptId").unwrap_or_else(|| turn_id.clone());
    if provider == "antigravity" {
        let tokens = [
            uc_count(usage_record.get("inputTokens")),
            uc_count_or_zero(&usage_record, "cachedReadTokens"),
            uc_count_or_zero(&usage_record, "cachedWriteTokens"),
            uc_count(usage_record.get("outputTokens")),
        ];
        let mut record = base_record(&turn_id, &model, &format!("{session_id}:antigravity:{prompt_part}"));
        record.insert("baseline".to_string(), Value::Bool(false));
        record.insert("tokens".to_string(), uc_tokens_json(&tokens));
        return records_result(vec![Value::Object(record)]);
    }
    if provider == "opencode" {
        let output = uc_count(usage_record.get("outputTokens"));
        let output_tokens = output.map(|amount| amount + uc_count_or_zero(&usage_record, "thoughtTokens").unwrap_or(0));
        let tokens = [
            uc_count(usage_record.get("inputTokens")),
            uc_count_or_zero(&usage_record, "cachedReadTokens"),
            uc_count_or_zero(&usage_record, "cachedWriteTokens"),
            output_tokens,
        ];
        let mut record = base_record(&turn_id, &model, &format!("{session_id}:opencode:{prompt_part}"));
        record.insert("costCounterId".to_string(), Value::String(format!("{session_id}:opencode:cost")));
        let reported = if params.as_object().is_some() && !covers_model {
            uc_cost(params.get("cost"))
        } else {
            None
        };
        record.insert("baseline".to_string(), Value::Bool(false));
        record.insert("tokens".to_string(), uc_tokens_json(&tokens));
        record.insert(
            "reportedCost".to_string(),
            reported.map_or(Value::Null, |amount| serde_json::json!(amount)),
        );
        return records_result(vec![Value::Object(record)]);
    }
    if provider == "grok" {
        let mut merged = usage_record.clone();
        if let Some(created) = usage_record.get("cacheCreationTokens").cloned() {
            merged.insert("cachedWriteTokens".to_string(), created);
        }
        let tokens = uc_acp_tokens(&merged);
        let ticks = uc_cost(usage_record.get("costUsdTicks"));
        let mut record = base_record(&turn_id, &model, &format!("{session_id}:grok:{prompt_part}"));
        record.insert("baseline".to_string(), Value::Bool(false));
        record.insert("tokens".to_string(), uc_tokens_json(&tokens));
        record.insert(
            "reportedCost".to_string(),
            ticks.map_or(Value::Null, |amount| serde_json::json!(amount / 10_000_000_000.0)),
        );
        return records_result(vec![Value::Object(record)]);
    }
    if provider == "acp" {
        let tokens = uc_acp_tokens(&usage_record);
        let mut record = base_record(&turn_id, &model, &format!("{session_id}:acp:{prompt_part}"));
        record.insert("costCounterId".to_string(), Value::String(format!("{session_id}:grok")));
        record.insert("baseline".to_string(), Value::Bool(false));
        record.insert("tokens".to_string(), uc_tokens_json(&tokens));
        let reported = if params.as_object().is_some() {
            uc_cost(params.get("cost"))
        } else {
            None
        };
        record.insert(
            "reportedCost".to_string(),
            reported.map_or(Value::Null, |amount| serde_json::json!(amount)),
        );
        record.insert("zeroCostUnpriced".to_string(), Value::Bool(true));
        return records_result(vec![Value::Object(record)]);
    }
    let session_cost = provider == "pi" || key_only;
    let reported = if session_cost && params.as_object().is_some() {
        uc_cost(params.get("cost"))
    } else {
        None
    };
    let tokens = uc_acp_tokens(&usage_record);
    let mut record = base_record(&turn_id, &model, &format!("{session_id}:grok"));
    record.insert("baseline".to_string(), Value::Bool(session_created_at.as_str() < collection_started_at.as_str()));
    record.insert("tokens".to_string(), uc_tokens_json(&tokens));
    record.insert(
        "reportedCost".to_string(),
        reported.map_or(Value::Null, |amount| serde_json::json!(amount)),
    );
    record.insert("zeroCostUnpriced".to_string(), Value::Bool(session_cost));
    records_result(vec![Value::Object(record)])
}

fn uc_session_value(prefix: &str, uuid: &str, provider: &str, created_at: &str) -> Value {
    let mut session = Map::new();
    session.insert("id".to_string(), Value::String(format!("{prefix}:{uuid}")));
    session.insert("provider".to_string(), Value::String(provider.to_string()));
    session.insert("createdAt".to_string(), Value::String(created_at.to_string()));
    Value::Object(session)
}

fn uc_op_workflow_session(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        uc_session_value("workflow", &text_of("uuid"), &text_of("provider"), &text_of("createdAt")),
    );
    Ok(Value::Object(result))
}

fn uc_op_side_session(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        uc_session_value(&text_of("kind"), &text_of("uuid"), &text_of("provider"), &text_of("createdAt")),
    );
    Ok(Value::Object(result))
}


fn cost_of(value: Option<&Value>) -> Option<f64> {
    let number = value?.as_f64()?;
    if number.is_finite() && number >= 0.0 {
        Some(number)
    } else {
        None
    }
}

fn count_or_zero(value: Option<&Value>) -> Option<i64> {
    match value {
        None => Some(0),
        Some(item) => count_of(Some(item)),
    }
}

fn acp_tokens_from(value: &Value, creation: Option<i64>) -> Value {
    let input = count_of(value.get("inputTokens"));
    let cached = count_of(value.get("cachedReadTokens"));
    let output = count_of(value.get("outputTokens"));
    let uncached = match (input, cached, creation) {
        (Some(i), Some(c), Some(w)) if i >= c + w => Some(i - c - w),
        _ => None,
    };
    tokens_value(uncached, cached, creation, output)
}

fn generic_usage_op(request: &Value) -> Result<Value, String> {
    let text_of = |key: &str| request.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let provider = text_of("provider");
    let session_id = text_of("sessionId");
    let model = text_of("model");
    let value = request.get("value").cloned().unwrap_or(Value::Null);
    let params_cost = cost_of(request.get("paramsCost"));
    let num_or_null = |number: Option<f64>| {
        number.map_or(Value::Null, |n| {
            serde_json::Number::from_f64(n).map_or(Value::Null, Value::Number)
        })
    };
    let bool_of = |key: &str| request.get(key).and_then(Value::as_bool).unwrap_or(false);
    let mut out = Map::new();
    if provider == "antigravity" || provider == "opencode" {
        let output = count_of(value.get("outputTokens"));
        let output = if provider == "opencode" {
            output.map(|value_count| value_count + count_or_zero(value.get("thoughtTokens")).unwrap_or(0))
        } else {
            output
        };
        let tokens = tokens_value(
            count_of(value.get("inputTokens")),
            count_or_zero(value.get("cachedReadTokens")),
            count_or_zero(value.get("cachedWriteTokens")),
            output,
        );
        out.insert(
            "counterId".to_string(),
            Value::String(format!("{}:{}:{}", session_id, provider, text_of("promptId"))),
        );
        out.insert("model".to_string(), Value::String(model));
        out.insert("baseline".to_string(), Value::Bool(false));
        out.insert("tokens".to_string(), tokens);
        if provider == "opencode" {
            out.insert(
                "costCounterId".to_string(),
                Value::String(format!("{session_id}:opencode:cost")),
            );
            let reported = if bool_of("coversModel") { None } else { params_cost };
            out.insert("reportedCost".to_string(), num_or_null(reported));
        }
    } else if provider == "grok" {
        let ticks = cost_of(value.get("costUsdTicks"));
        out.insert(
            "counterId".to_string(),
            Value::String(format!("{}:{}:{}", session_id, provider, text_of("promptId"))),
        );
        out.insert("model".to_string(), Value::String(model));
        out.insert("baseline".to_string(), Value::Bool(false));
        out.insert(
            "tokens".to_string(),
            acp_tokens_from(&value, count_of(value.get("cacheCreationTokens"))),
        );
        out.insert(
            "reportedCost".to_string(),
            num_or_null(ticks.map(|tick| tick / 10_000_000_000.0)),
        );
    } else if provider == "acp" {
        out.insert(
            "counterId".to_string(),
            Value::String(format!("{}:{}:{}", session_id, provider, text_of("promptId"))),
        );
        out.insert(
            "costCounterId".to_string(),
            Value::String(format!("{session_id}:grok")),
        );
        out.insert("model".to_string(), Value::String(model));
        out.insert("baseline".to_string(), Value::Bool(false));
        out.insert(
            "tokens".to_string(),
            acp_tokens_from(&value, count_of(value.get("cachedWriteTokens"))),
        );
        out.insert("reportedCost".to_string(), num_or_null(params_cost));
        out.insert("zeroCostUnpriced".to_string(), Value::Bool(true));
    } else {
        let session_cost = bool_of("sessionCost");
        out.insert(
            "counterId".to_string(),
            Value::String(format!("{session_id}:grok")),
        );
        out.insert("model".to_string(), Value::String(model));
        out.insert(
            "baseline".to_string(),
            Value::Bool(text_of("sessionCreatedAt") < text_of("collectionStartedAt")),
        );
        out.insert(
            "tokens".to_string(),
            acp_tokens_from(&value, count_of(value.get("cachedWriteTokens"))),
        );
        out.insert(
            "reportedCost".to_string(),
            num_or_null(if session_cost { params_cost } else { None }),
        );
        out.insert("zeroCostUnpriced".to_string(), Value::Bool(session_cost));
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}



fn uc_claude_turn_model<'a>(
    turn_models: &'a Map<String, Value>,
    models: &Map<String, Value>,
    model: &str,
) -> Option<&'a Map<String, Value>> {
    let plain = model.strip_suffix("[1m]").unwrap_or(model);
    if let Some(entry) = turn_models.get(model).and_then(Value::as_object) {
        return Some(entry);
    }
    if plain != model && !models.contains_key(plain) {
        return turn_models.get(plain).and_then(Value::as_object);
    }
    None
}

fn uc_raw_zero_tokens(record: Option<&Map<String, Value>>) -> [Option<i64>; 4] {
    match record {
        None => [Some(0), Some(0), Some(0), Some(0)],
        Some(entry) => [
            uc_count_or_zero(entry, "inputTokens"),
            uc_count_or_zero(entry, "cacheReadInputTokens"),
            uc_count_or_zero(entry, "cacheCreationInputTokens"),
            uc_count_or_zero(entry, "outputTokens"),
        ],
    }
}

fn provider_usage_fields_op(request: &Value) -> Result<Value, String> {
    let text_of = |key: &str| request.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let provider = text_of("provider");
    let method = text_of("method");
    let params = request.get("params").cloned().unwrap_or(Value::Null);
    let turn_id = uc_get_string(&params, "turnId").unwrap_or_else(|| "baseline".to_string());
    let model = {
        let turn_model = request.get("turnModel").and_then(Value::as_str);
        turn_model.unwrap_or(&text_of("agentModel")).to_string()
    };
    let num_or_null = |number: Option<f64>| {
        number.map_or(Value::Null, |n| {
            serde_json::Number::from_f64(n).map_or(Value::Null, Value::Number)
        })
    };
    let mut codex_tokens: Option<[Option<i64>; 4]> = None;
    let mut codex_last: Option<[Option<i64>; 4]> = None;
    let mut codex_previous: Option<[Option<i64>; 4]> = None;
    let mut claude_entries: Option<Vec<Value>> = None;
    let mut generic_record: Value = Value::Null;
    if method != "turn/started" && method != "model/rerouted" {
        if provider == "codex" {
            if let Some(token_usage) = uc_get_record(&params, "tokenUsage") {
                if let Some(tokens) = uc_codex_tokens(token_usage.get("total").and_then(Value::as_object)) {
                    let last = uc_codex_tokens(token_usage.get("last").and_then(Value::as_object));
                    codex_previous = match (last, uc_codex_tokens(token_usage.get("last").and_then(Value::as_object))) {
                        (Some(last_tokens), _) => uc_before(&tokens, &last_tokens),
                        _ => None,
                    };
                    codex_last = last;
                    codex_tokens = Some(tokens);
                }
            }
        } else if provider == "claude" {
            let models = uc_get_record(&params, "modelUsage").cloned();
            let counter_id = uc_get_string(&params, "counterId");
            if let (Some(models_map), Some(_counter)) = (models, counter_id) {
                let turn_models = uc_get_record(&params, "turnModelUsage").cloned();
                let mut entries = Vec::new();
                for (entry_model, entry_value) in &models_map {
                    let Some(entry) = entry_value.as_object() else {
                        continue;
                    };
                    if !uc_is_agent_model(entry_model) {
                        continue;
                    }
                    let turn_model = turn_models
                        .as_ref()
                        .and_then(|turn| uc_claude_turn_model(turn, &models_map, entry_model));
                    let tokens = uc_raw_tokens(entry);
                    let previous_tokens = if turn_models.is_some() {
                        uc_tokens_json(&uc_earlier(&tokens, &uc_raw_zero_tokens(turn_model)))
                    } else {
                        Value::Null
                    };
                    let request_tokens = match turn_model.and_then(|turn| turn.get("requests")).and_then(Value::as_array) {
                        Some(requests) => Value::Array(
                            requests
                                .iter()
                                .filter_map(Value::as_object)
                                .map(|record| uc_tokens_json(&uc_raw_tokens(record)))
                                .collect(),
                        ),
                        None => Value::Null,
                    };
                    let cost_basis = entry.get("costBasis").and_then(Value::as_str).unwrap_or("");
                    let reported_cost = if cost_basis == "unknown" || cost_basis == "managed" {
                        Value::Null
                    } else {
                        num_or_null(uc_cost(entry.get("costUSD")))
                    };
                    entries.push(serde_json::json!({
                        "model": entry_model,
                        "tokens": uc_tokens_json(&tokens),
                        "previousTokens": previous_tokens,
                        "requestTokens": request_tokens,
                        "reportedCost": reported_cost,
                    }));
                }
                claude_entries = Some(entries);
            }
        } else if let Some(value) = uc_get_record(&params, "usage") {
            let prompt_id = uc_get_string(&params, "promptId").unwrap_or_else(|| turn_id.clone());
            let sub = serde_json::json!({
                "provider": provider,
                "sessionId": text_of("sessionId"),
                "promptId": prompt_id,
                "model": model,
                "coversModel": request.get("coversModel").and_then(Value::as_bool).unwrap_or(false),
                "sessionCost": request.get("sessionCost").and_then(Value::as_bool).unwrap_or(false),
                "sessionCreatedAt": text_of("sessionCreatedAt"),
                "collectionStartedAt": text_of("collectionStartedAt"),
                "value": Value::Object(value.clone()),
                "paramsCost": if params.is_object() { uc_cost(params.get("cost")) } else { None },
            });
            let record = generic_usage_op(&sub)?;
            generic_record = record.get("value").cloned().unwrap_or(Value::Null);
        }
    }
    let model_valid = method == "model/rerouted"
        && uc_is_agent_model(&uc_get_string(&params, "toModel").unwrap_or_default());
    let tokens_json = |tokens: Option<[Option<i64>; 4]>| -> Value {
        tokens.map_or(Value::Null, |value| uc_tokens_json(&value))
    };
    let mut out = Map::new();
    out.insert("method".to_string(), Value::String(method));
    out.insert("provider".to_string(), Value::String(provider));
    out.insert("agentId".to_string(), Value::String(text_of("agentId")));
    out.insert("sessionId".to_string(), Value::String(text_of("sessionId")));
    out.insert("agentModel".to_string(), Value::String(text_of("agentModel")));
    out.insert(
        "turnModel".to_string(),
        request.get("turnModel").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "params".to_string(),
        if params.is_object() { params } else { Value::Object(Map::new()) },
    );
    out.insert("modelValid".to_string(), Value::Bool(model_valid));
    out.insert("codexTokens".to_string(), tokens_json(codex_tokens));
    out.insert("codexLast".to_string(), tokens_json(codex_last));
    out.insert("codexPrevious".to_string(), tokens_json(codex_previous));
    out.insert(
        "codexLastRequestInputTokens".to_string(),
        codex_last.and_then(|tokens| uc_sum(&tokens)).map_or(Value::Null, |n| n.into()),
    );
    out.insert(
        "claudeEntries".to_string(),
        claude_entries.map_or(Value::Null, Value::Array),
    );
    out.insert("genericRecord".to_string(), generic_record);
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}


fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "workflowSession" => uc_op_workflow_session(&request),
        "sideSession" => uc_op_side_session(&request),
        "count" => count_op(&request),
        "acpTokens" => acp_tokens_op(&request),
        "rawTokens" => raw_tokens_op(&request),
        "codexTokens" => codex_tokens_op(&request),
        "before" => before_op(&request),
        "sumTokens" => sum_op(&request),
        "earlier" => earlier_op(&request),
        "cost" => cost_op(&request),
        "turnModel" => turn_model_op(&request),
        "genericUsage" => generic_usage_op(&request),
        "providerUsageFields" => provider_usage_fields_op(&request),
        "collectUsage" => collect_usage_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_usage_collection_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_usage_collection_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
