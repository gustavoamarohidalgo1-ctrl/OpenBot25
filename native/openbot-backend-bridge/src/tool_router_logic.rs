use serde_json::{Map, Value, json};
use std::collections::HashSet;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn object(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
}

fn text_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    input.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn opt_text<'a>(input: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    input.get(key).and_then(Value::as_str)
}

fn flag(input: &Map<String, Value>, key: &str) -> bool {
    input.get(key) == Some(&Value::Bool(true))
}

fn flow_value(request: Value) -> Result<Value, String> {
    let result = crate::tool_router_flow::run(request)?;
    match result {
        Value::Object(mut map) => map.remove("value").ok_or_else(invalid),
        _ => Err(invalid()),
    }
}

fn js_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number.as_f64().is_some_and(|value| value != 0.0),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(_)) | Some(Value::Object(_)) => true,
    }
}

fn js_number_text(value: f64) -> String {
    if !value.is_finite() {
        return "NaN".to_string();
    }
    if value == 0.0 {
        return "0".to_string();
    }
    if value.fract() == 0.0 && value.abs() < 1e21 {
        format!("{value:.0}")
    } else {
        serde_json::Number::from_f64(value)
            .map(|number| number.to_string())
            .unwrap_or_else(|| "0".to_string())
    }
}

fn js_string(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::Number(number)) => number.as_f64().map_or(String::new(), js_number_text),
        Some(Value::Array(_)) | Some(Value::Object(_)) => "null".to_string(),
    }
}

fn param_text(params: &Map<String, Value>, key: &str) -> String {
    match params.get(key) {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.as_f64().map_or(String::new(), js_number_text),
        Some(Value::Bool(flag)) => flag.to_string(),
        _ => String::new(),
    }
}

fn param_number(params: &Map<String, Value>, key: &str) -> f64 {
    params
        .get(key)
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite())
        .unwrap_or(0.0)
}

fn source_message(key: &str, params: &Map<String, Value>) -> Result<Value, String> {
    let text = match key {
        "error.agent.toolRequestInvalid" => {
            "Invalid tool discovery arguments. Use the declared schema and an original qualified tool name."
                .to_string()
        }
        "error.agent.screenCaptureOff" => {
            "Screen capture is off for this agent. The user can turn on Computer Use in the agent settings."
                .to_string()
        }
        "error.agent.screenCaptureUnavailable" => {
            "Screen capture is not available on this computer.".to_string()
        }
        "error.agent.screenCaptureShared" => {
            "Screen capture does not work in a Slack, Discord or Telegram conversation, because other people get its files."
                .to_string()
        }
        "error.agent.screenCaptureWindowMissing" => {
            "That window is not open now. Call list_capture_sources to get the current window ids."
                .to_string()
        }
        "error.agent.screenCaptureDisplayMissing" => {
            "That display is not connected now. Call list_capture_sources to get the current display ids."
                .to_string()
        }
        "status.agent.screenCaptureScreen" => {
            "Capture the main screen and send the image to the agent's model.".to_string()
        }
        "status.agent.screenCapturePermissionNext" => {
            "macOS can then ask you to allow Screen Recording for OpenBot.".to_string()
        }
        "status.agent.screenCaptureRegion" => format!(
            "Capture the screen area at {}, {}, {} × {} points and send the image to the agent's model.",
            js_number_text(param_number(params, "x")),
            js_number_text(param_number(params, "y")),
            js_number_text(param_number(params, "width")),
            js_number_text(param_number(params, "height"))
        ),
        "status.agent.screenCaptureWindow" => format!(
            "Capture the window {} and send the image to the agent's model.",
            param_text(params, "name")
        ),
        "status.agent.screenCaptureDisplay" => format!(
            "Capture the display {} and send the image to the agent's model.",
            param_text(params, "name")
        ),
        "status.agent.screenCaptureChannel" => format!(
            "The image shows in the channel {}, and each member of this server who reads the channel can see it.",
            param_text(params, "channel")
        ),
        "status.agent.creditMediaChannel" => format!(
            "The result shows in the channel {}, and each member of this server who reads the channel can see it.",
            param_text(params, "channel")
        ),
        "error.backend.replyReferenceUnknown" => format!(
            "replyToMessageId {} names no message. Use the Message ID of the message that you answer, or leave replyToMessageId out.",
            param_text(params, "id")
        ),
        "error.backend.replyReferenceRequests" => format!(
            "Messages from these recipients in this turn: {}.",
            param_text(params, "ids")
        ),
        "error.backend.apiKeySaveFailed" => {
            "OpenBot could not save the API key. Try again.".to_string()
        }
        _ => return Err(invalid()),
    };
    Ok(Value::String(text))
}

fn decode_message(value: &Value) -> Result<Value, String> {
    match value {
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(decode_message(item)?);
            }
            Ok(Value::Array(out))
        }
        Value::Object(map) => {
            if let Some(message) = map.get("$m").and_then(Value::as_object) {
                let kind = message
                    .get("k")
                    .and_then(Value::as_str)
                    .ok_or_else(invalid)?;
                let key = message
                    .get("key")
                    .and_then(Value::as_str)
                    .ok_or_else(invalid)?;
                let params: Map<String, Value> = message
                    .iter()
                    .filter(|(name, _)| name.as_str() != "k" && name.as_str() != "key")
                    .map(|(name, value)| (name.clone(), value.clone()))
                    .collect();
                return match kind {
                    "t" => {
                        let mut request = Map::new();
                        request.insert(
                            "op".to_string(),
                            Value::String("toolRouterFlow.toolMessageResolve".to_string()),
                        );
                        request.insert("key".to_string(), Value::String(key.to_string()));
                        for (name, value) in params {
                            request.insert(name, value);
                        }
                        let result = flow_value(Value::Object(request))?;
                        let text = result.as_str().ok_or_else(invalid)?;
                        Ok(Value::String(text.to_string()))
                    }
                    "f" => {
                        let mut request = Map::new();
                        request.insert(
                            "op".to_string(),
                            Value::String("toolRouterFlow.feedbackMessageResolve".to_string()),
                        );
                        request.insert("key".to_string(), Value::String(key.to_string()));
                        for (name, value) in params {
                            request.insert(name, value);
                        }
                        let result = flow_value(Value::Object(request))?;
                        let text = result.as_str().ok_or_else(invalid)?;
                        Ok(Value::String(text.to_string()))
                    }
                    "s" => source_message(key, &params),
                    _ => Err(invalid()),
                };
            }
            let mut out = Map::new();
            for (key, item) in map {
                out.insert(key.clone(), decode_message(item)?);
            }
            Ok(Value::Object(out))
        }
        other => Ok(other.clone()),
    }
}

fn op_decode_message(input: &Map<String, Value>) -> Result<Value, String> {
    let value = input.get("value").ok_or_else(invalid)?;
    decode_message(value)
}

fn op_decode_string_array(input: &Map<String, Value>) -> Result<Value, String> {
    let items = input
        .get("value")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        out.push(item.as_str().ok_or_else(invalid)?.to_string());
    }
    Ok(Value::Array(out.into_iter().map(Value::String).collect()))
}

fn op_decode_routine_pause(input: &Map<String, Value>) -> Result<Value, String> {
    let value = input.get("value").ok_or_else(invalid)?;
    let Some(record) = value.as_object() else {
        return Ok(Value::Null);
    };
    let agent_id = record
        .get("agentId")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let routine_id = record
        .get("routineId")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let scheduled_for = record
        .get("scheduledFor")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    Ok(json!({
        "agentId": agent_id,
        "routineId": routine_id,
        "scheduledFor": scheduled_for
    }))
}

fn steer_reason(value: Option<&Value>) -> Option<&str> {
    let text = value?.as_str()?;
    match text {
        "recipient-queues" | "unsteerable" | "interrupting" | "starting" | "idle"
        | "unavailable" => Some(text),
        _ => None,
    }
}

fn op_sent_delivery(input: &Map<String, Value>) -> Result<Value, String> {
    let delivery = input.get("delivery").ok_or_else(invalid)?;
    let steer = input.get("steer");
    let mut out = match delivery.as_object() {
        Some(map) => map.clone(),
        None => return Ok(delivery.clone()),
    };
    if opt_text(input, "steer") == Some("steered") {
        out.insert("status".to_string(), Value::String("running".to_string()));
        out.insert("position".to_string(), Value::Null);
        out.insert("outcome".to_string(), Value::String("steered".to_string()));
        return Ok(Value::Object(out));
    }
    if out.get("status").and_then(Value::as_str) != Some("queued") {
        return Ok(Value::Object(out));
    }
    out.insert("outcome".to_string(), Value::String("queued".to_string()));
    if let Some(reason) = steer_reason(steer) {
        out.insert(
            "queuedBecause".to_string(),
            Value::String(reason.to_string()),
        );
        if reason == "recipient-queues" {
            out.insert(
                "note".to_string(),
                Value::String(
                    "The recipient's While working setting is Queue, so the message waits for its next turn. The user can set it to Steer."
                        .to_string(),
                ),
            );
        }
    }
    Ok(Value::Object(out))
}

fn is_js_space(character: char) -> bool {
    matches!(
        character,
        '\u{0009}'
            | '\u{000a}'
            | '\u{000b}'
            | '\u{000c}'
            | '\u{000d}'
            | '\u{0020}'
            | '\u{00a0}'
            | '\u{1680}'
            | '\u{2000}'
            ..='\u{200a}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202f}'
                | '\u{205f}'
                | '\u{3000}'
                | '\u{feff}'
    )
}

fn collapse_js_ws(text: &str) -> String {
    let mut out = String::new();
    let mut pending_space = false;
    for character in text.chars() {
        if is_js_space(character) {
            if !out.is_empty() {
                pending_space = true;
            }
            continue;
        }
        if pending_space {
            out.push(' ');
            pending_space = false;
        }
        out.push(character);
    }
    out
}

fn parse_iso_ms(value: Option<&Value>) -> Option<f64> {
    let text = value?.as_str()?;
    let text = text.trim();
    let bytes = text.as_bytes();
    if bytes.len() < 10 {
        return None;
    }
    let year: i64 = text.get(0..4)?.parse().ok()?;
    if text.as_bytes().get(4) != Some(&b'-') {
        return None;
    }
    let month: i64 = text.get(5..7)?.parse().ok()?;
    if text.as_bytes().get(7) != Some(&b'-') {
        return None;
    }
    let day: i64 = text.get(8..10)?.parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let mut hour = 0i64;
    let mut minute = 0i64;
    let mut second = 0i64;
    let mut millis = 0i64;
    let mut offset_ms = 0i64;
    let mut index = 10usize;
    if index < text.len() && (text.as_bytes()[index] == b'T' || text.as_bytes()[index] == b' ') {
        index += 1;
        if index + 8 > text.len() {
            return None;
        }
        hour = text.get(index..index + 2)?.parse().ok()?;
        if text.as_bytes().get(index + 2) != Some(&b':') {
            return None;
        }
        minute = text.get(index + 3..index + 5)?.parse().ok()?;
        if text.as_bytes().get(index + 5) != Some(&b':') {
            return None;
        }
        second = text.get(index + 6..index + 8)?.parse().ok()?;
        index += 8;
        if index < text.len() && text.as_bytes()[index] == b'.' {
            index += 1;
            let start = index;
            while index < text.len() && text.as_bytes()[index].is_ascii_digit() {
                index += 1;
            }
            if index == start {
                return None;
            }
            let digits = &text[start..index];
            let padded = format!("{digits:0<3}");
            millis = padded.get(0..3)?.parse().ok()?;
        }
    }
    if index < text.len() {
        match text.as_bytes()[index] {
            b'Z' | b'z' => {
                index += 1;
            }
            b'+' | b'-' => {
                let sign = if text.as_bytes()[index] == b'+' {
                    1
                } else {
                    -1
                };
                index += 1;
                if index + 5 > text.len() || text.as_bytes().get(index + 2) != Some(&b':') {
                    return None;
                }
                let offset_hour: i64 = text.get(index..index + 2)?.parse().ok()?;
                let offset_minute: i64 = text.get(index + 3..index + 5)?.parse().ok()?;
                offset_ms = sign * (offset_hour * 60 + offset_minute) * 60_000;
                index += 5;
            }
            _ => return None,
        }
    }
    if index != text.len() {
        return None;
    }
    if hour > 24 || minute > 59 || second > 59 {
        return None;
    }
    let adjusted_year = year - if month <= 2 { 1 } else { 0 };
    let era = if adjusted_year >= 0 {
        adjusted_year
    } else {
        adjusted_year - 399
    } / 400;
    let year_of_era = adjusted_year - era * 400;
    let shifted_month = month + if month > 2 { -3 } else { 9 };
    let day_of_year = (153 * shifted_month + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    let days = era * 146_097 + day_of_era - 719_468;
    let ms = days * 86_400_000 + hour * 3_600_000 + minute * 60_000 + second * 1_000 + millis
        - offset_ms;
    Some(ms as f64)
}

fn op_recent_errors(input: &Map<String, Value>) -> Result<Value, String> {
    let since = input
        .get("since")
        .and_then(Value::as_f64)
        .ok_or_else(invalid)?;
    let mut rows: Vec<(f64, String)> = Vec::new();
    if let Some(messages) = input.get("messages").and_then(Value::as_array) {
        for message in messages {
            let Some(message) = message.as_object() else {
                continue;
            };
            let Some(at) = parse_iso_ms(message.get("createdAt")) else {
                continue;
            };
            if !(at >= since) {
                continue;
            }
            let steps = message
                .get("trace")
                .and_then(Value::as_object)
                .and_then(|trace| trace.get("steps"))
                .and_then(Value::as_array);
            let Some(steps) = steps else {
                continue;
            };
            for step in steps {
                let Some(step) = step.as_object() else {
                    continue;
                };
                if !js_truthy(step.get("failed"))
                    || !js_truthy(step.get("error"))
                    || step.contains_key("command")
                {
                    continue;
                }
                let started = parse_iso_ms(step.get("startedAt"));
                let step_at = started.filter(|value| *value != 0.0).unwrap_or(at);
                let error = js_string(step.get("error"));
                let text = if js_truthy(step.get("text")) {
                    format!("{}: {error}", js_string(step.get("text")))
                } else {
                    error
                };
                rows.push((step_at, collapse_js_ws(&text)));
            }
        }
    }
    if let Some(failures) = input.get("failures").and_then(Value::as_array) {
        for failure in failures {
            let Some(failure) = failure.as_object() else {
                continue;
            };
            let at = failure.get("at").and_then(Value::as_f64).unwrap_or(0.0);
            let text = failure.get("text").and_then(Value::as_str).unwrap_or("");
            rows.push((at, collapse_js_ws(text)));
        }
    }
    let out: Vec<Value> = rows
        .into_iter()
        .map(|(at, text)| json!({"at": at, "text": text}))
        .collect();
    Ok(Value::Array(out))
}

fn marketplace_decision(value: &Value) -> (bool, bool, Value) {
    let Some(record) = value.as_object() else {
        return (false, false, json!({}));
    };
    let is_result = record.get("kind").and_then(Value::as_str) == Some("result");
    let show_card = record.get("showCard") == Some(&Value::Bool(true));
    let result = record
        .get("result")
        .and_then(Value::as_object)
        .map(|map| Value::Object(map.clone()))
        .unwrap_or_else(|| json!({}));
    (is_result, show_card, result)
}

fn op_marketplace_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let app = text_field(input, "app")?;
    let app_ids = input
        .get("appIds")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let listed = app_ids.iter().any(|value| value.as_str() == Some(app));
    if !listed {
        let early = flow_value(json!({
            "op": "toolRouterFlow.marketplaceEarly",
            "branch": "notListed",
            "app": app,
            "apps": app_ids
        }))?;
        let result = early.get("ok").cloned().ok_or_else(invalid)?;
        return Ok(json!({"kind": "result", "result": result, "card": false}));
    }
    if flag(input, "githubConnected") {
        let early = flow_value(json!({
            "op": "toolRouterFlow.marketplaceEarly",
            "branch": "github",
            "app": app,
            "threadMisses": flag(input, "threadMissesGitHub")
        }))?;
        let result = early.get("ok").cloned().ok_or_else(invalid)?;
        return Ok(json!({"kind": "result", "result": result, "card": false}));
    }
    if let Some(password) = input.get("passwordManager").and_then(Value::as_object)
        && password.get("connected") == Some(&Value::Bool(true))
    {
        let brand = password.get("brand").and_then(Value::as_str).unwrap_or("");
        let early = flow_value(json!({
            "op": "toolRouterFlow.marketplaceEarly",
            "branch": "password",
            "app": app,
            "brand": brand
        }))?;
        let result = early.get("ok").cloned().ok_or_else(invalid)?;
        return Ok(json!({"kind": "result", "result": result, "card": false}));
    }
    let in_agent_task = flag(input, "inAgentTask");
    let agent_ids = input
        .get("agentIds")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    let connections = input
        .get("connections")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    let connection = flow_value(json!({
        "op": "toolRouterFlow.marketplaceConnectionFlow",
        "app": app,
        "inAgentTask": in_agent_task,
        "agentIds": agent_ids,
        "connections": connections
    }))?;
    let (is_result, show_card, result) = marketplace_decision(&connection);
    if is_result {
        return Ok(json!({
            "kind": "result",
            "result": result,
            "card": show_card && !in_agent_task
        }));
    }
    if flag(input, "hasInstalled") && flag(input, "hasMcpServers") {
        let final_value = flow_value(json!({
            "op": "toolRouterFlow.marketplaceFinal",
            "app": app,
            "inAgentTask": true,
            "servesTeammate": false
        }))?;
        let (_, _, needs_sign_in_result) = marketplace_decision(&final_value);
        return Ok(json!({
            "kind": "installed",
            "inAgentTask": in_agent_task,
            "needsSignInResult": needs_sign_in_result
        }));
    }
    let final_value = flow_value(json!({
        "op": "toolRouterFlow.marketplaceFinal",
        "app": app,
        "inAgentTask": in_agent_task,
        "servesTeammate": flag(input, "servesTeammate")
    }))?;
    let (_, show_card, result) = marketplace_decision(&final_value);
    Ok(json!({
        "kind": "result",
        "result": result,
        "card": show_card && !in_agent_task
    }))
}

fn input_array<'a>(input: &'a Map<String, Value>, key: &str) -> &'a [Value] {
    input
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn input_object<'a>(input: &'a Map<String, Value>, key: &str) -> Option<&'a Map<String, Value>> {
    input.get(key).and_then(Value::as_object)
}

fn account_for(
    provider: &str,
    provider_account_id: Option<&str>,
    has_provider_account_id: bool,
    target_provider: &str,
    target_account_id: Option<&str>,
) -> Option<String> {
    if has_provider_account_id {
        provider_account_id.map(str::to_string)
    } else if provider == target_provider {
        target_account_id.map(str::to_string)
    } else {
        None
    }
}

fn model_choice(provider: &str, model: &str, account: Option<&str>) -> Value {
    let mut out = Map::new();
    out.insert("provider".to_string(), Value::String(provider.to_string()));
    out.insert("model".to_string(), Value::String(model.to_string()));
    if let Some(account) = account {
        out.insert(
            "providerAccountId".to_string(),
            Value::String(account.to_string()),
        );
    }
    Value::Object(out)
}

fn op_profile_own_choice(input: &Map<String, Value>) -> Result<Value, String> {
    let target = input_object(input, "target").ok_or_else(invalid)?;
    let runtime = input_object(input, "runtime").ok_or_else(invalid)?;
    let target_provider = target.get("provider").and_then(Value::as_str).unwrap_or("");
    let target_model = target.get("model").and_then(Value::as_str).unwrap_or("");
    let target_account = target.get("providerAccountId").and_then(Value::as_str);
    let has_provider_account_id = flag(input, "hasProviderAccountId");
    let provider_account_id = input.get("providerAccountId").and_then(Value::as_str);
    let runtime_provider = runtime.get("provider").and_then(Value::as_str);
    let runtime_model = runtime.get("model").and_then(Value::as_str);
    let runtime_effort = runtime.get("reasoningEffort").and_then(Value::as_str);
    let own_provider = runtime_provider.unwrap_or(target_provider);
    let queued = if runtime_provider.is_none()
        && runtime_model.is_none()
        && runtime_effort.is_none()
        && !has_provider_account_id
    {
        target
            .get("pendingRuntime")
            .filter(|value| !value.is_null())
    } else {
        None
    };
    let after = if let Some(queued) = queued {
        let provider = queued
            .get("provider")
            .and_then(Value::as_str)
            .unwrap_or(target_provider);
        let model = queued
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or(target_model);
        let account = queued.get("providerAccountId").and_then(Value::as_str);
        model_choice(provider, model, account)
    } else {
        let model = runtime_model.unwrap_or(target_model);
        let account = account_for(
            own_provider,
            provider_account_id,
            has_provider_account_id,
            target_provider,
            target_account,
        );
        model_choice(own_provider, model, account.as_deref())
    };
    let same_current = after.get("provider").and_then(Value::as_str) == Some(target_provider)
        && after.get("model").and_then(Value::as_str) == Some(target_model)
        && {
            let left = after
                .get("providerAccountId")
                .and_then(Value::as_str)
                .unwrap_or("default");
            let right = target_account.unwrap_or("default");
            left == right
        };
    if same_current
        && let Some(usage) = target
            .get("usageLimitReturn")
            .filter(|value| !value.is_null())
    {
        return Ok(usage.clone());
    }
    Ok(after)
}

fn op_update_profile_input(input: &Map<String, Value>) -> Result<Value, String> {
    let args = input_object(input, "args").ok_or_else(invalid)?;
    let mut out = Map::new();
    if let Some(agent_id) = args.get("agentId") {
        out.insert("agentId".to_string(), agent_id.clone());
    }
    for key in [
        "name",
        "title",
        "description",
        "avatarSeed",
        "notifications",
    ] {
        if let Some(value) = args.get(key) {
            out.insert(key.to_string(), value.clone());
        }
    }
    if let Some(runtime) = input_object(input, "runtime") {
        for (key, value) in runtime {
            out.insert(key.clone(), value.clone());
        }
    }
    if let Some(value) = args.get("providerAccountId") {
        out.insert("providerAccountId".to_string(), value.clone());
    }
    if flag(input, "hasBackups") {
        out.insert(
            "backupModels".to_string(),
            input.get("backups").cloned().unwrap_or(Value::Null),
        );
    }
    if let Some(restriction) = input_object(input, "restriction") {
        for (key, value) in restriction {
            out.insert(key.clone(), value.clone());
        }
    }
    if let Some(value) = args.get("avatarHue") {
        out.insert("avatarHue".to_string(), value.clone());
    }
    Ok(Value::Object(out))
}

fn op_update_profile_response(input: &Map<String, Value>) -> Result<Value, String> {
    let updated = input_object(input, "updated").ok_or_else(invalid)?;
    let mut out = Map::new();
    for key in [
        "id",
        "name",
        "title",
        "description",
        "avatarSeed",
        "avatarHue",
        "avatarUrl",
        "provider",
        "model",
    ] {
        if let Some(value) = updated.get(key) {
            out.insert(key.to_string(), value.clone());
        }
    }
    if let Some(reasoning) = input_object(input, "reasoning") {
        for (key, value) in reasoning {
            out.insert(key.clone(), value.clone());
        }
    }
    if let Some(pending) = updated
        .get("pendingRuntime")
        .filter(|value| !value.is_null())
    {
        out.insert("pendingRuntime".to_string(), pending.clone());
    }
    if let Some(setup) = input_object(input, "accountSetup") {
        for (key, value) in setup {
            out.insert(key.clone(), value.clone());
        }
    }
    out.insert(
        "access".to_string(),
        Value::String(text_field(input, "access")?.to_string()),
    );
    out.insert(
        "computerUse".to_string(),
        Value::Bool(flag(input, "computerUse")),
    );
    if let Some(value) = updated.get("notifications") {
        out.insert("notifications".to_string(), value.clone());
    }
    let text = serde_json::to_string(&Value::Object(out)).map_err(|_| invalid())?;
    Ok(json!({
        "success": true,
        "contentItems": [{"type": "inputText", "text": text}]
    }))
}

fn op_create_agent_input(input: &Map<String, Value>) -> Result<Value, String> {
    let args = input_object(input, "args").ok_or_else(invalid)?;
    let mut out = Map::new();
    for key in ["name", "description", "initialMessage"] {
        if let Some(value) = args.get(key) {
            out.insert(key.to_string(), value.clone());
        }
    }
    out.insert(
        "avatarSeed".to_string(),
        input.get("avatarSeed").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "avatarHue".to_string(),
        input.get("avatarHue").cloned().unwrap_or(Value::Null),
    );
    if let Some(requested) = input_object(input, "requested") {
        if let Some(provider) = requested.get("provider").cloned() {
            out.insert("provider".to_string(), provider);
        }
        if let Some(model) = requested.get("id").cloned() {
            out.insert("model".to_string(), model);
        }
        if let Some(effort) = input.get("reasoningEffort").and_then(Value::as_str)
            && !effort.is_empty()
        {
            out.insert(
                "reasoningEffort".to_string(),
                Value::String(effort.to_string()),
            );
        }
        if flag(input, "inherited")
            && let Some(account) = input
                .get("callerProviderAccountId")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
        {
            out.insert(
                "providerAccountId".to_string(),
                Value::String(account.to_string()),
            );
        }
    }
    Ok(Value::Object(out))
}

fn op_create_agent_update_input(input: &Map<String, Value>) -> Result<Value, String> {
    let has_title = flag(input, "hasTitle");
    let has_late_effort = flag(input, "hasLateEffort");
    let limits = input_object(input, "limits");
    let has_limits = limits.is_some_and(|map| !map.is_empty());
    if !has_title && !has_late_effort && !has_limits {
        return Ok(Value::Null);
    }
    let mut out = Map::new();
    out.insert(
        "agentId".to_string(),
        input.get("agentId").cloned().unwrap_or(Value::Null),
    );
    if has_title {
        out.insert(
            "title".to_string(),
            input.get("title").cloned().unwrap_or(Value::Null),
        );
    }
    if has_late_effort {
        out.insert(
            "reasoningEffort".to_string(),
            input.get("lateEffort").cloned().unwrap_or(Value::Null),
        );
    }
    if let Some(limits) = limits {
        for (key, value) in limits {
            out.insert(key.clone(), value.clone());
        }
    }
    Ok(Value::Object(out))
}

fn op_create_agent_response(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = input_object(input, "created")
        .cloned()
        .ok_or_else(invalid)?;
    let folders_added = input_array(input, "foldersAdded");
    if !folders_added.is_empty() {
        out.insert(
            "foldersAdded".to_string(),
            Value::Array(folders_added.to_vec()),
        );
        out.insert(
            "foldersNext".to_string(),
            Value::String(
                "The user approved these folders on the card. The new agent can already change files in them."
                    .to_string(),
            ),
        );
    }
    let folder_notes = input_array(input, "folderNotes");
    if !folder_notes.is_empty() {
        out.insert(
            "foldersNotAdded".to_string(),
            Value::Array(folder_notes.to_vec()),
        );
    }
    let text = serde_json::to_string(&Value::Object(out)).map_err(|_| invalid())?;
    Ok(json!({
        "success": true,
        "contentItems": [{"type": "inputText", "text": text}]
    }))
}

fn normalize_skill(skill: &Value) -> Value {
    let skill_id = skill.get("skillId").cloned().unwrap_or(Value::Null);
    let name = skill.get("name").cloned().unwrap_or(Value::Null);
    let mut out = Map::new();
    out.insert("skillId".to_string(), skill_id);
    out.insert("name".to_string(), name);
    if let Some(description) = skill.get("description").and_then(Value::as_str)
        && !description.is_empty()
    {
        out.insert(
            "description".to_string(),
            Value::String(description.to_string()),
        );
    }
    let origin = match skill.get("origin") {
        Some(Value::Null) | None => "marketplace",
        Some(Value::String(value)) => value.as_str(),
        Some(_) => "marketplace",
    };
    out.insert("origin".to_string(), Value::String(origin.to_string()));
    let enabled = skill.get("enabled") != Some(&Value::Bool(false));
    out.insert("enabled".to_string(), Value::Bool(enabled));
    out.insert(
        "state".to_string(),
        skill.get("state").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "installedVersion".to_string(),
        skill
            .get("installedVersion")
            .cloned()
            .unwrap_or(Value::Null),
    );
    if let Some(problem) = skill.get("problem").and_then(Value::as_str)
        && !problem.is_empty()
    {
        out.insert("problem".to_string(), Value::String(problem.to_string()));
    }
    Value::Object(out)
}

fn op_read_agent_payload(input: &Map<String, Value>) -> Result<Value, String> {
    let agent = input_object(input, "agent").ok_or_else(invalid)?;
    let mut out = Map::new();
    for key in ["id", "name", "title", "description", "provider", "model"] {
        if let Some(value) = agent.get(key) {
            out.insert(key.to_string(), value.clone());
        }
    }
    if let Some(reasoning) = input_object(input, "reasoning") {
        for (key, value) in reasoning {
            out.insert(key.clone(), value.clone());
        }
    }
    if let Some(pending) = agent.get("pendingRuntime").filter(|value| !value.is_null()) {
        out.insert("pendingRuntime".to_string(), pending.clone());
    }
    if let Some(setup) = input_object(input, "accountSetup") {
        for (key, value) in setup {
            out.insert(key.clone(), value.clone());
        }
    }
    out.insert(
        "access".to_string(),
        Value::String(text_field(input, "access")?.to_string()),
    );
    out.insert(
        "permissions".to_string(),
        Value::String(text_field(input, "permissions")?.to_string()),
    );
    out.insert(
        "permissionLevels".to_string(),
        input
            .get("permissionLevels")
            .cloned()
            .unwrap_or(Value::Null),
    );
    let computer_use = flag(input, "computerUse");
    out.insert("computerUse".to_string(), Value::Bool(computer_use));
    if computer_use {
        out.insert(
            "computerUseReady".to_string(),
            Value::Bool(flag(input, "computerUseReady")),
        );
    }
    let missing = input
        .get("computerUseMissingPermissions")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    if missing.as_array().is_some_and(|items| !items.is_empty()) {
        out.insert("computerUseMissingPermissions".to_string(), missing);
    }
    if let Some(value) = agent.get("notifications") {
        out.insert("notifications".to_string(), value.clone());
    }
    if let Some(browser) = input_object(input, "browserFields") {
        for (key, value) in browser {
            out.insert(key.clone(), value.clone());
        }
    }
    if let Some(skills) = input.get("skills").and_then(Value::as_array) {
        out.insert(
            "skills".to_string(),
            Value::Array(skills.iter().map(normalize_skill).collect()),
        );
    } else {
        out.insert(
            "skillsError".to_string(),
            input.get("skillsError").cloned().unwrap_or(Value::Null),
        );
    }
    let routines: Vec<Value> = input_array(input, "routines")
        .iter()
        .map(|routine| {
            json!({
                "id": routine.get("id").cloned().unwrap_or(Value::Null),
                "name": routine.get("name").cloned().unwrap_or(Value::Null),
                "active": routine.get("active").cloned().unwrap_or(Value::Null),
                "schedule": routine
                    .get("trigger")
                    .and_then(|trigger| trigger.get("schedule"))
                    .cloned()
                    .unwrap_or(Value::Null),
                "nextRunAt": routine
                    .get("trigger")
                    .and_then(|trigger| trigger.get("nextRunAt"))
                    .cloned()
                    .unwrap_or(Value::Null)
            })
        })
        .collect();
    out.insert("routines".to_string(), Value::Array(routines));
    let servers: Vec<Value> = input_array(input, "mcpServers")
        .iter()
        .map(|server| {
            json!({
                "name": server.get("name").cloned().unwrap_or(Value::Null),
                "transport": server.get("transport").cloned().unwrap_or(Value::Null)
            })
        })
        .collect();
    out.insert("mcpServers".to_string(), Value::Array(servers));
    Ok(Value::Object(out))
}

const BUG_REPORT_AREAS: &[&str] = &[
    "Conversations and messages",
    "Agents and providers",
    "Routines and schedules",
    "Team and shared agents",
    "Browser",
    "Computer use",
    "Connectors and channels (Slack, Discord, Telegram, GitHub)",
    "MCP apps",
    "Skills",
    "Memory",
    "Files and attachments",
    "Remote servers and remote desktop",
    "Phone app and pairing",
    "Voice",
    "Updates and installation",
    "Sign-in and account",
    "Other",
];

const BUG_REPORT_SEVERITIES: &[&str] = &[
    "Crash or the app does not start",
    "Data loss",
    "Blocked, with no workaround",
    "Works, but incorrectly or slowly",
    "Visual or text problem",
];

const FEATURE_REQUEST_TYPES: &[&str] = &[
    "Small improvement to an existing feature",
    "New provider",
    "New MCP app or connector",
    "New feature",
    "Change to existing behavior",
];

const FEEDBACK_SURFACES: &[&str] = &["Desktop app", "Web app", "Phone app"];

fn op_feedback_prepare(input: &Map<String, Value>) -> Result<Value, String> {
    let title = input.get("title").and_then(Value::as_str).unwrap_or("");
    let description = input
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("");
    let reproduction = input
        .get("reproduction")
        .and_then(Value::as_str)
        .unwrap_or("");
    let idea = opt_text(input, "kind") == Some("idea");
    let mut bug = Map::new();
    bug.insert("title".to_string(), Value::String(title.to_string()));
    bug.insert(
        "description".to_string(),
        Value::String(description.to_string()),
    );
    bug.insert(
        "reproduction".to_string(),
        Value::String(reproduction.to_string()),
    );
    if let Some(area) = input.get("area").and_then(Value::as_str)
        && BUG_REPORT_AREAS.contains(&area)
    {
        bug.insert("area".to_string(), Value::String(area.to_string()));
    }
    if let Some(severity) = input.get("severity").and_then(Value::as_str)
        && BUG_REPORT_SEVERITIES.contains(&severity)
    {
        bug.insert("severity".to_string(), Value::String(severity.to_string()));
    }
    let mut feature = Map::new();
    feature.insert("title".to_string(), Value::String(title.to_string()));
    feature.insert(
        "proposal".to_string(),
        Value::String(description.to_string()),
    );
    feature.insert(
        "problem".to_string(),
        Value::String(reproduction.to_string()),
    );
    if let Some(kind) = input.get("type").and_then(Value::as_str)
        && FEATURE_REQUEST_TYPES.contains(&kind)
    {
        feature.insert("type".to_string(), Value::String(kind.to_string()));
    }
    let surface = input
        .get("surface")
        .and_then(Value::as_str)
        .filter(|surface| FEEDBACK_SURFACES.contains(surface))
        .map(|surface| Value::String(surface.to_string()))
        .unwrap_or(Value::Null);
    let phone_report = !idea && surface.as_str() == Some("Phone app");
    let same_as = match input.get("sameAs") {
        Some(Value::Number(number)) => number
            .as_f64()
            .filter(|value| {
                value.is_finite()
                    && value.fract() == 0.0
                    && *value >= 1.0
                    && *value <= 9_007_199_254_740_991.0
            })
            .map(|value| json!(value as i64))
            .unwrap_or(Value::Null),
        _ => Value::Null,
    };
    let found_by = if opt_text(input, "foundBy") == Some("agent") {
        "agent"
    } else {
        "user"
    };
    Ok(json!({
        "idea": idea,
        "surface": surface,
        "phoneReport": phone_report,
        "sameAs": same_as,
        "foundBy": found_by,
        "bug": Value::Object(bug),
        "feature": Value::Object(feature)
    }))
}

fn op_feedback_input(input: &Map<String, Value>) -> Result<Value, String> {
    let idea = flag(input, "idea");
    let mut out = Map::new();
    if idea {
        out.insert("kind".to_string(), Value::String("idea".to_string()));
        if let Some(feature) = input_object(input, "feature") {
            for (key, value) in feature {
                out.insert(key.clone(), value.clone());
            }
        }
    } else {
        out.insert("kind".to_string(), Value::String("bug".to_string()));
        if let Some(bug) = input_object(input, "bug") {
            for (key, value) in bug {
                out.insert(key.clone(), value.clone());
            }
        }
    }
    out.insert(
        "platform".to_string(),
        input.get("platform").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "installSource".to_string(),
        Value::String(
            if flag(input, "builtFromSource") {
                "Built from source"
            } else {
                "Other"
            }
            .to_string(),
        ),
    );
    for key in ["version", "os"] {
        if let Some(value) = input.get(key) {
            out.insert(key.to_string(), value.clone());
        }
    }
    if let Some(provider_facts) = input_object(input, "providerFacts") {
        for (key, value) in provider_facts {
            out.insert(key.clone(), value.clone());
        }
    }
    let model = input.get("model").and_then(Value::as_str).unwrap_or("");
    let effort = input.get("effort").and_then(Value::as_str).unwrap_or("");
    out.insert("model".to_string(), Value::String(model.to_string()));
    out.insert("effort".to_string(), Value::String(effort.to_string()));
    out.insert(
        "host".to_string(),
        input.get("host").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "surface".to_string(),
        input.get("surface").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "foundBy".to_string(),
        input.get("foundBy").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "recentErrors".to_string(),
        input.get("recentErrors").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "sameAs".to_string(),
        input.get("sameAs").cloned().unwrap_or(Value::Null),
    );
    Ok(Value::Object(out))
}

fn op_feedback_approval_object(input: &Map<String, Value>) -> Result<Value, String> {
    let idea = flag(input, "idea");
    let phone_report = flag(input, "phoneReport");
    let reason_key = if idea {
        "status.agent.sendIdea"
    } else if phone_report {
        "status.agent.reportPhoneProblem"
    } else {
        "status.agent.reportProblem"
    };
    let reason = match reason_key {
        "status.agent.sendIdea" => "This becomes a public GitHub issue. Your name is not shown.",
        "status.agent.reportPhoneProblem" => {
            "This becomes a public GitHub issue, with the app version, your system, and the version, system and support log of your phone. Your name is not shown."
        }
        _ => {
            "This becomes a public GitHub issue, with the app version and your system. Your name is not shown."
        }
    };
    let mut out = Map::new();
    out.insert(
        "requestId".to_string(),
        input.get("requestId").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "agentId".to_string(),
        input.get("agentId").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "threadId".to_string(),
        input.get("threadId").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "turnId".to_string(),
        input.get("turnId").cloned().unwrap_or(Value::Null),
    );
    out.insert("kind".to_string(), Value::String("permissions".to_string()));
    out.insert(
        "command".to_string(),
        input.get("command").cloned().unwrap_or(Value::Null),
    );
    out.insert("cwd".to_string(), Value::Null);
    out.insert("reason".to_string(), Value::String(reason.to_string()));
    out.insert("grantRoot".to_string(), Value::Null);
    out.insert("permissions".to_string(), Value::Null);
    Ok(Value::Object(out))
}

fn op_send_message_unknown(input: &Map<String, Value>) -> Result<Value, String> {
    if opt_text(input, "tool") != Some("send_message") {
        return Ok(Value::Null);
    }
    let Some(args) = input.get("args").and_then(Value::as_object) else {
        return Ok(Value::Null);
    };
    let Some(items) = args.get("recipientAgentIds").and_then(Value::as_array) else {
        return Ok(Value::Null);
    };
    if !items.iter().all(Value::is_string) {
        return Ok(Value::Null);
    }
    let sender = opt_text(input, "senderAgentId").unwrap_or("");
    let mut seen: HashSet<String> = HashSet::new();
    for item in items {
        let id = item.as_str().unwrap_or("");
        if !seen.insert(id.to_string()) || id == sender {
            return Ok(Value::Null);
        }
    }
    let known: HashSet<String> = input_array(input, "knownIds")
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect();
    for item in items {
        let id = item.as_str().unwrap_or("");
        if !known.contains(id) {
            return Ok(Value::String(id.to_string()));
        }
    }
    Ok(Value::Null)
}

fn op_approval_object(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    for key in ["requestId", "agentId", "threadId", "turnId"] {
        out.insert(
            key.to_string(),
            input.get(key).cloned().unwrap_or(Value::Null),
        );
    }
    for (key, default) in [
        ("kind", Value::String("permissions".to_string())),
        ("command", Value::Null),
        ("cwd", Value::Null),
        ("reason", Value::Null),
        ("grantRoot", Value::Null),
        ("permissions", Value::Null),
    ] {
        out.insert(key.to_string(), input.get(key).cloned().unwrap_or(default));
    }
    Ok(Value::Object(out))
}

fn record_string(record: Option<&Map<String, Value>>, key: &str) -> Value {
    record
        .and_then(|items| items.get(key))
        .and_then(Value::as_str)
        .map(|text| Value::String(text.to_string()))
        .unwrap_or(Value::Null)
}

fn nested_string(record: &Map<String, Value>, object_key: &str, key: &str) -> Value {
    record_string(record.get(object_key).and_then(Value::as_object), key)
}

fn params_string(record: &Map<String, Value>, key: &str) -> Value {
    record
        .get("params")
        .and_then(Value::as_object)
        .and_then(|params| params.get(key))
        .and_then(Value::as_str)
        .map(|text| Value::String(text.to_string()))
        .unwrap_or(Value::Null)
}

fn op_sync_rows(input: &Map<String, Value>) -> Result<Value, String> {
    let mut prompts = Vec::new();
    for item in input_array(input, "prompts") {
        let Some(record) = item.as_object() else {
            continue;
        };
        let detached = record.contains_key("detached") && !record["detached"].is_null();
        prompts.push(json!([
            record.get("id").cloned().unwrap_or(Value::Null),
            record.get("agentId").cloned().unwrap_or(Value::Null),
            record.get("publicThreadId").cloned().unwrap_or(Value::Null),
            record.get("turnId").cloned().unwrap_or(Value::Null),
            record.get("responseKind").cloned().unwrap_or(Value::Null),
            params_string(record, "threadId"),
            params_string(record, "turnId"),
            flag(record, "saving"),
            detached,
            record.get("detachedAt").cloned().unwrap_or(Value::Null),
            flag(record, "subagent"),
            flag(record, "hasAutoAnswer"),
            flag(record, "hasDetach"),
            record.get("provider").cloned().unwrap_or(Value::Null),
            flag(record, "clientMatches")
        ]));
    }
    let mut approvals = Vec::new();
    for item in input_array(input, "approvals") {
        let Some(record) = item.as_object() else {
            continue;
        };
        let permissions = record
            .get("params")
            .and_then(Value::as_object)
            .and_then(|params| params.get("permissions"))
            .and_then(Value::as_object)
            .map(|map| Value::Object(map.clone()))
            .unwrap_or_else(|| json!({}));
        let owner_call = record
            .get("ownerCall")
            .and_then(Value::as_object)
            .map(|call| {
                json!([
                    call.get("waiting").cloned().unwrap_or(Value::Null),
                    call.get("providerRequestId")
                        .cloned()
                        .unwrap_or(Value::Null)
                ])
            })
            .unwrap_or(Value::Null);
        let media_models = record
            .get("mediaModels")
            .cloned()
            .unwrap_or_else(|| json!([]));
        approvals.push(json!([
            record.get("id").cloned().unwrap_or(Value::Null),
            nested_string(record, "approval", "agentId"),
            nested_string(record, "approval", "threadId"),
            nested_string(record, "approval", "turnId"),
            record.get("method").cloned().unwrap_or(Value::Null),
            permissions,
            params_string(record, "threadId"),
            params_string(record, "conversationId"),
            params_string(record, "turnId"),
            flag(record, "ownerOnly"),
            flag(record, "needsPhone"),
            flag(record, "hasMedia"),
            media_models,
            flag(record, "hasCreditsHold"),
            record
                .get("creditsHoldCall")
                .cloned()
                .unwrap_or(Value::Null),
            owner_call,
            flag(record, "clientMatches")
        ]));
    }
    let mut takeovers = Vec::new();
    for item in input_array(input, "takeovers") {
        let Some(record) = item.as_object() else {
            continue;
        };
        let request = record.get("request").and_then(Value::as_object);
        let request_reason = match request.and_then(|value| value.get("reason")) {
            Some(Value::Null) | None => Value::Null,
            Some(value) => value.clone(),
        };
        let released = match record.get("released") {
            Some(Value::Null) | None => Value::Null,
            Some(value) => value.clone(),
        };
        takeovers.push(json!([
            record.get("requestId").cloned().unwrap_or(Value::Null),
            record
                .get("providerRequestId")
                .cloned()
                .unwrap_or(Value::Null),
            record_string(request, "agentId"),
            record_string(request, "threadId"),
            record_string(request, "turnId"),
            record_string(request, "tabId"),
            request_reason,
            params_string(record, "threadId"),
            params_string(record, "turnId"),
            params_string(record, "tool"),
            flag(record, "submitting"),
            flag(record, "personCompleted"),
            flag(record, "memberCompleted"),
            flag(record, "personCancelled"),
            flag(record, "vaultNotSaved"),
            flag(record, "detached"),
            released,
            flag(record, "subagent"),
            flag(record, "hasSecret"),
            flag(record, "clientMatches")
        ]));
    }
    Ok(json!([prompts, approvals, takeovers]))
}

fn op_history_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let tool = text_field(input, "tool")?;
    let task_id_present = flag(input, "taskIdPresent");
    let own_conversation = flag(input, "ownConversation");
    let scope_thread = text_field(input, "scopeThreadId")?;
    let cursor_thread = opt_text(input, "cursorThreadId");
    let cursor_own = flag(input, "cursorOwn");
    let cursor_target = if cursor_own { cursor_thread } else { None };
    let target_thread: Option<String> = if !task_id_present {
        Some(cursor_target.unwrap_or(scope_thread).to_string())
    } else if !own_conversation {
        None
    } else if flag(input, "taskIsMain") {
        opt_text(input, "mainThreadId").map(str::to_string)
    } else if flag(input, "taskOwned") {
        opt_text(input, "taskThreadId").map(str::to_string)
    } else {
        None
    };
    let browse = flag(input, "browse");
    if browse && !own_conversation {
        return Ok(json!({"fail": "historyUnavailable"}));
    }
    if !browse && target_thread.is_none() {
        return Ok(json!({"fail": "threadNotFound"}));
    }
    let args = input.get("args").and_then(Value::as_object);
    let search_all = own_conversation
        && tool == "history_search"
        && !task_id_present
        && args.is_some_and(|args| !args.contains_key("cursor"));
    let reads_one = tool == "history_search"
        && task_id_present
        && args.is_some_and(|args| !args.contains_key("query") && !args.contains_key("cursor"));
    let limit = args
        .and_then(|args| args.get("limit"))
        .and_then(Value::as_f64);
    Ok(json!({
        "fail": Value::Null,
        "mode": if browse { "browse" } else if search_all { "searchAll" } else if reads_one { "readsOne" } else { "call" },
        "targetThreadId": target_thread,
        "limit": limit.map(|value| json!(value))
    }))
}

fn op_list_agent_rows(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Vec::new();
    for item in input_array(input, "agents") {
        let Some(record) = item.as_object() else {
            continue;
        };
        let agent = record.get("agent").and_then(Value::as_object);
        let mut row = Map::new();
        for key in ["id", "name", "title", "description"] {
            if let Some(agent) = agent
                && let Some(value) = agent.get(key)
            {
                row.insert(key.to_string(), value.clone());
            }
        }
        row.insert(
            "queuedMessages".to_string(),
            record.get("queuedMessages").cloned().unwrap_or(json!(0)),
        );
        row.insert("working".to_string(), Value::Bool(flag(record, "working")));
        row.insert(
            "startedAt".to_string(),
            record.get("startedAt").cloned().unwrap_or(Value::Null),
        );
        row.insert(
            "lastEventAt".to_string(),
            record.get("lastEventAt").cloned().unwrap_or(Value::Null),
        );
        row.insert(
            "deliveryMax".to_string(),
            record.get("deliveryMax").cloned().unwrap_or(json!(0)),
        );
        row.insert(
            "waitingFor".to_string(),
            record
                .get("waitingFor")
                .cloned()
                .unwrap_or_else(|| json!([])),
        );
        if flag(record, "hasOpenWaits") {
            row.insert(
                "openWaits".to_string(),
                record.get("openWaits").cloned().unwrap_or(Value::Null),
            );
        }
        out.push(Value::Object(row));
    }
    Ok(Value::Array(out))
}

fn unknown_recipient(
    tool: &str,
    sender_agent_id: &str,
    args: Option<&Value>,
    known_ids: &[Value],
) -> Option<String> {
    if tool != "send_message" {
        return None;
    }
    let args = args?.as_object()?;
    let items = args.get("recipientAgentIds")?.as_array()?;
    if !items.iter().all(Value::is_string) {
        return None;
    }
    let mut seen: HashSet<&str> = HashSet::new();
    for item in items {
        let id = item.as_str()?;
        if !seen.insert(id) || id == sender_agent_id {
            return None;
        }
    }
    let known: HashSet<&str> = known_ids.iter().filter_map(Value::as_str).collect();
    for item in items {
        let id = item.as_str()?;
        if !known.contains(id) {
            return Some(id.to_string());
        }
    }
    None
}

fn op_send_message_args(input: &Map<String, Value>) -> Result<Value, String> {
    let tool = text_field(input, "tool")?;
    let sender_agent_id = text_field(input, "senderAgentId")?;
    let raw_args = input.get("args").cloned().unwrap_or(Value::Null);
    let known_ids = input_array(input, "knownIds");
    if let Some(recipient) = unknown_recipient(tool, sender_agent_id, Some(&raw_args), known_ids) {
        return Ok(json!({"throwUnknown": recipient}));
    }
    let validated = flow_value(json!({
        "op": "toolRouterFlow.sendMessageValidate",
        "tool": tool,
        "senderAgentId": sender_agent_id,
        "identifierLimit": input.get("identifierLimit").cloned().unwrap_or(json!(128)),
        "args": raw_args
    }))?;
    if let Some(die) = validated.get("die").and_then(Value::as_str) {
        return Ok(json!({"throwMessage": die}));
    }
    let recipient_ids = validated
        .get("recipientIds")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let paths = validated
        .get("paths")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let reply_reference = validated
        .get("replyReference")
        .cloned()
        .unwrap_or(Value::Null);
    let text = validated
        .get("text")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let has_expects = validated.get("hasExpectsReply") == Some(&Value::Bool(true));
    let expects_reply = validated
        .get("expectsReply")
        .cloned()
        .unwrap_or(Value::Null);
    Ok(json!({
        "ok": {
            "recipientIds": recipient_ids,
            "paths": paths,
            "replyReference": reply_reference,
            "text": text,
            "hasExpectsReply": has_expects,
            "expectsReply": expects_reply
        }
    }))
}

fn delivery_message_id(item: &Value) -> Option<&str> {
    item.get("delivery")
        .and_then(|delivery| delivery.get("messageId"))
        .and_then(Value::as_str)
}

fn delivery_sender(item: &Value) -> Option<&Map<String, Value>> {
    item.get("delivery")
        .and_then(|delivery| delivery.get("sender"))
        .and_then(Value::as_object)
}

fn delivery_expects(item: &Value) -> Option<&Value> {
    item.get("delivery")
        .and_then(|delivery| delivery.get("expectsReply"))
}

fn op_send_message_reply(input: &Map<String, Value>) -> Result<Value, String> {
    let reply_reference = opt_text(input, "replyReference").filter(|value| !value.is_empty());
    let reply_to = opt_text(input, "replyTo").filter(|value| !value.is_empty());
    let deliveries = input_array(input, "turnDeliveries");
    let recipients: Vec<&str> = input_array(input, "recipientIds")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    if let Some(reference) = reply_reference
        && reply_to.is_none()
    {
        let request_ids: Vec<Value> = deliveries
            .iter()
            .filter(|item| {
                let sender = delivery_sender(item);
                sender
                    .and_then(|sender| sender.get("kind"))
                    .and_then(Value::as_str)
                    == Some("agent")
                    && sender
                        .and_then(|sender| sender.get("agentId"))
                        .and_then(Value::as_str)
                        .is_some_and(|agent_id| recipients.contains(&agent_id))
                    && delivery_expects(item) != Some(&Value::Bool(false))
            })
            .filter_map(delivery_message_id)
            .map(|id| Value::String(id.to_string()))
            .collect();
        let parts = flow_value(json!({
            "op": "toolRouterFlow.replyReferenceParts",
            "id": reference,
            "requestIds": request_ids
        }))?;
        let mut messages = Vec::new();
        if let Value::Array(items) = parts {
            for item in items {
                if let Value::String(text) = decode_message(&item)? {
                    if !text.is_empty() {
                        messages.push(text);
                    }
                }
            }
        }
        return Ok(json!({
            "error": messages.join(" "),
            "answeredRequestIds": []
        }));
    }
    let answered: Vec<Value> = if let Some(reply_to) = reply_to {
        vec![Value::String(reply_to.to_string())]
    } else {
        let first = recipients.first().copied();
        deliveries
            .iter()
            .filter(|item| {
                let sender = delivery_sender(item);
                sender
                    .and_then(|sender| sender.get("kind"))
                    .and_then(Value::as_str)
                    == Some("agent")
                    && first.is_some_and(|recipient| {
                        sender
                            .and_then(|sender| sender.get("agentId"))
                            .and_then(Value::as_str)
                            == Some(recipient)
                    })
            })
            .filter_map(delivery_message_id)
            .map(|id| Value::String(id.to_string()))
            .collect()
    };
    Ok(json!({"error": Value::Null, "answeredRequestIds": answered}))
}

fn op_send_message_enqueue(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    out.insert(
        "sender".to_string(),
        json!({"kind": "agent", "agentId": input.get("senderAgentId").cloned().unwrap_or(Value::Null)}),
    );
    let requester_ids = input
        .get("requesterIds")
        .cloned()
        .unwrap_or_else(|| json!([]));
    if requester_ids
        .as_array()
        .is_some_and(|items| !items.is_empty())
    {
        out.insert("requesterIds".to_string(), requester_ids);
    }
    out.insert(
        "recipientAgentIds".to_string(),
        input
            .get("recipientIds")
            .cloned()
            .unwrap_or_else(|| json!([])),
    );
    out.insert(
        "text".to_string(),
        input.get("text").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "sourcePaths".to_string(),
        input.get("paths").cloned().unwrap_or_else(|| json!([])),
    );
    out.insert(
        "replyToMessageId".to_string(),
        input
            .get("replyToMessageId")
            .cloned()
            .unwrap_or(Value::Null),
    );
    if flag(input, "hasExpectsReply") {
        out.insert(
            "expectsReply".to_string(),
            input.get("expectsReply").cloned().unwrap_or(Value::Null),
        );
    }
    if let Some(value) = input
        .get("messaging")
        .filter(|value| js_truthy(Some(value)))
    {
        out.insert("messaging".to_string(), value.clone());
    }
    if let Some(value) = input
        .get("messagingReturn")
        .filter(|value| js_truthy(Some(value)))
    {
        out.insert("messagingReturn".to_string(), value.clone());
    }
    if let Some(value) = input
        .get("senderTaskId")
        .filter(|value| js_truthy(Some(value)))
    {
        out.insert("senderTaskId".to_string(), value.clone());
    }
    if let Some(value) = input.get("taskId").filter(|value| js_truthy(Some(value))) {
        out.insert("taskId".to_string(), value.clone());
    }
    out.insert(
        "idempotencyKey".to_string(),
        input.get("idempotencyKey").cloned().unwrap_or(Value::Null),
    );
    Ok(Value::Object(out))
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    let value = match op {
        "toolRouterLogic.decodeMessage" => op_decode_message(input)?,
        "toolRouterLogic.decodeStringArray" => op_decode_string_array(input)?,
        "toolRouterLogic.decodeRoutinePause" => op_decode_routine_pause(input)?,
        "toolRouterLogic.sentDelivery" => op_sent_delivery(input)?,
        "toolRouterLogic.recentErrors" => op_recent_errors(input)?,
        "toolRouterLogic.marketplacePlan" => op_marketplace_plan(input)?,
        "toolRouterLogic.profileOwnChoice" => op_profile_own_choice(input)?,
        "toolRouterLogic.updateProfileInput" => op_update_profile_input(input)?,
        "toolRouterLogic.updateProfileResponse" => op_update_profile_response(input)?,
        "toolRouterLogic.createAgentInput" => op_create_agent_input(input)?,
        "toolRouterLogic.createAgentUpdateInput" => op_create_agent_update_input(input)?,
        "toolRouterLogic.createAgentResponse" => op_create_agent_response(input)?,
        "toolRouterLogic.readAgentPayload" => op_read_agent_payload(input)?,
        "toolRouterLogic.feedbackPrepare" => op_feedback_prepare(input)?,
        "toolRouterLogic.feedbackInput" => op_feedback_input(input)?,
        "toolRouterLogic.feedbackApprovalObject" => op_feedback_approval_object(input)?,
        "toolRouterLogic.sendMessageUnknownRecipient" => op_send_message_unknown(input)?,
        "toolRouterLogic.approvalObject" => op_approval_object(input)?,
        "toolRouterLogic.syncRows" => op_sync_rows(input)?,
        "toolRouterLogic.historyPlan" => op_history_plan(input)?,
        "toolRouterLogic.listAgentRows" => op_list_agent_rows(input)?,
        "toolRouterLogic.sendMessageArgs" => op_send_message_args(input)?,
        "toolRouterLogic.sendMessageReply" => op_send_message_reply(input)?,
        "toolRouterLogic.sendMessageEnqueue" => op_send_message_enqueue(input)?,
        _ => return Err(invalid()),
    };
    value_result(value)
}
