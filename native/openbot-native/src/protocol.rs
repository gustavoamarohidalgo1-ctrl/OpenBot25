use serde_json::{Map, Number, Value};
use std::ffi::CStr;
use std::ffi::c_char;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn is_js_whitespace(ch: char) -> bool {
    ch.is_whitespace() || ch == '\u{FEFF}'
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_whitespace)
}

fn record_of(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
}

fn req_string(record: &Map<String, Value>, key: &str) -> Result<String, String> {
    match record.get(key) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn req_bool(record: &Map<String, Value>, key: &str) -> Result<bool, String> {
    match record.get(key) {
        Some(Value::Bool(flag)) => Ok(*flag),
        _ => Err(invalid()),
    }
}

enum OptString {
    Missing,
    Null,
    Text(String),
}

fn opt_string(record: &Map<String, Value>, key: &str) -> Result<OptString, String> {
    match record.get(key) {
        None => Ok(OptString::Missing),
        Some(Value::Null) => Ok(OptString::Null),
        Some(Value::String(text)) => Ok(OptString::Text(text.clone())),
        Some(_) => Err(invalid()),
    }
}

enum OptNumber {
    Missing,
    Null,
    Num(Number),
}

fn opt_number(record: &Map<String, Value>, key: &str) -> Result<OptNumber, String> {
    match record.get(key) {
        None => Ok(OptNumber::Missing),
        Some(Value::Null) => Ok(OptNumber::Null),
        Some(Value::Number(number)) => Ok(OptNumber::Num(number.clone())),
        Some(_) => Err(invalid()),
    }
}

fn put_opt_string(out: &mut Map<String, Value>, key: &str, value: OptString) {
    match value {
        OptString::Missing => {}
        OptString::Null => {
            out.insert(key.to_string(), Value::Null);
        }
        OptString::Text(text) => {
            out.insert(key.to_string(), Value::String(text));
        }
    }
}

fn put_opt_number(out: &mut Map<String, Value>, key: &str, value: OptNumber) {
    match value {
        OptNumber::Missing => {}
        OptNumber::Null => {
            out.insert(key.to_string(), Value::Null);
        }
        OptNumber::Num(number) => {
            out.insert(key.to_string(), Value::Number(number));
        }
    }
}

fn get_string_value(value: &Value, key: &str) -> Option<String> {
    match value.as_object().and_then(|record| record.get(key)) {
        Some(Value::String(text)) => Some(text.clone()),
        _ => None,
    }
}

fn get_map_string(record: &Map<String, Value>, key: &str) -> Option<String> {
    match record.get(key) {
        Some(Value::String(text)) => Some(text.clone()),
        _ => None,
    }
}

fn get_array_value(value: &Value, key: &str) -> Vec<Value> {
    match value.as_object().and_then(|record| record.get(key)) {
        Some(Value::Array(items)) => items.clone(),
        _ => Vec::new(),
    }
}

fn string_list(record: &Map<String, Value>, key: &str) -> Result<Vec<String>, String> {
    let items = record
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

fn model_list_value(value: &Value) -> Result<Value, String> {
    let data = get_array_value(value, "data");
    let next_cursor = get_string_value(value, "nextCursor");
    let steers_turns = matches!(
        value.as_object().and_then(|record| record.get("steersTurns")),
        Some(Value::Bool(true))
    );
    let mut out = Map::new();
    if let Some(cursor) = next_cursor
        && !cursor.is_empty()
    {
        out.insert("nextCursor".to_string(), Value::String(cursor));
    }
    if steers_turns {
        out.insert("steersTurns".to_string(), Value::Bool(true));
    }
    let mut items_out = Vec::new();
    for item in data.iter().filter_map(Value::as_object) {
        let mut entry = Map::new();
        if let Some(text) = get_map_string(item, "model") {
            entry.insert("model".to_string(), Value::String(text));
        }
        if let Some(text) = get_map_string(item, "displayName") {
            entry.insert("displayName".to_string(), Value::String(text));
        }
        if let Some(text) = get_map_string(item, "defaultReasoningEffort") {
            entry.insert("defaultReasoningEffort".to_string(), Value::String(text));
        }
        if let Some(Value::Bool(hidden)) = item.get("hidden") {
            entry.insert("hidden".to_string(), Value::Bool(*hidden));
        }
        if let Some(text) = get_map_string(item, "upgrade") {
            entry.insert("upgrade".to_string(), Value::String(text));
        }
        if matches!(item.get("steersTurns"), Some(Value::Bool(true))) {
            entry.insert("steersTurns".to_string(), Value::Bool(true));
        }
        if let Some(Value::Bool(flag)) = item.get("reasoningEffortConfigurable") {
            entry.insert(
                "reasoningEffortConfigurable".to_string(),
                Value::Bool(*flag),
            );
        }
        if let Some(Value::Array(tiers)) = item.get("serviceTiers") {
            let mut tier_out = Vec::new();
            for tier in tiers.iter().filter_map(Value::as_object) {
                if let Some(id) = get_map_string(tier, "id") {
                    let mut tier_map = Map::new();
                    tier_map.insert("id".to_string(), Value::String(id));
                    if let Some(name) = get_map_string(tier, "name") {
                        tier_map.insert("name".to_string(), Value::String(name));
                    }
                    tier_out.push(Value::Object(tier_map));
                }
            }
            entry.insert("serviceTiers".to_string(), Value::Array(tier_out));
        }
        if let Some(Value::Array(speeds)) = item.get("additionalSpeedTiers") {
            let speed_out: Vec<Value> = speeds
                .iter()
                .filter(|speed| speed.is_string())
                .cloned()
                .collect();
            entry.insert("additionalSpeedTiers".to_string(), Value::Array(speed_out));
        }
        if let Some(Value::Array(efforts)) = item.get("supportedReasoningEfforts") {
            let mut effort_out = Vec::new();
            for effort in efforts.iter().filter_map(Value::as_object) {
                if let Some(reasoning) = get_map_string(effort, "reasoningEffort") {
                    let mut effort_map = Map::new();
                    effort_map.insert("reasoningEffort".to_string(), Value::String(reasoning));
                    effort_out.push(Value::Object(effort_map));
                }
            }
            entry.insert(
                "supportedReasoningEfforts".to_string(),
                Value::Array(effort_out),
            );
        }
        items_out.push(Value::Object(entry));
    }
    out.insert("data".to_string(), Value::Array(items_out));
    Ok(Value::Object(out))
}

fn account_read_value(value: &Value) -> Result<Value, String> {
    let record = record_of(value)?;
    let mut out = Map::new();
    match record.get("account") {
        Some(Value::Null) => {
            out.insert("account".to_string(), Value::Null);
        }
        Some(account_value) => {
            let account_record = record_of(account_value)?;
            let email = opt_string(account_record, "email")?;
            let plan_type = opt_string(account_record, "planType")?;
            let organization = match opt_string(account_record, "organization")? {
                OptString::Text(text) => OptString::Text(text),
                _ => opt_string(account_record, "workspaceName")?,
            };
            let mut account = Map::new();
            account.insert(
                "type".to_string(),
                Value::String(req_string(account_record, "type")?),
            );
            put_opt_string(&mut account, "email", email);
            put_opt_string(&mut account, "planType", plan_type);
            put_opt_string(&mut account, "organization", organization);
            out.insert("account".to_string(), Value::Object(account));
        }
        None => return Err(invalid()),
    }
    let requires = match record.get("requiresOpenaiAuth") {
        None => false,
        Some(_) => req_bool(record, "requiresOpenaiAuth")?,
    };
    out.insert("requiresOpenaiAuth".to_string(), Value::Bool(requires));
    Ok(Value::Object(out))
}

fn codex_account_read_value(value: &Value) -> Result<Value, String> {
    let result = account_read_value(value)?;
    let Some(result_record) = result.as_object() else {
        return Err(invalid());
    };
    if !result_record.get("account").is_some_and(Value::is_null) {
        return Ok(result);
    }
    let record = record_of(value)?;
    if !matches!(record.get("requiresOpenaiAuth"), Some(Value::Bool(false))) {
        return Ok(result);
    }
    let mut account = Map::new();
    account.insert(
        "type".to_string(),
        Value::String("codex-model-provider".to_string()),
    );
    account.insert("email".to_string(), Value::Null);
    let mut out = Map::new();
    out.insert("account".to_string(), Value::Object(account));
    out.insert("requiresOpenaiAuth".to_string(), Value::Bool(false));
    Ok(Value::Object(out))
}

fn login_start_value(value: &Value) -> Result<Value, String> {
    let record = record_of(value)?;
    if req_string(record, "type")? != "chatgpt" {
        return Err(invalid());
    }
    let auth_url = req_string(record, "authUrl")?;
    let login_id = req_string(record, "loginId")?;
    let mut out = Map::new();
    out.insert("authUrl".to_string(), Value::String(auth_url));
    out.insert("loginId".to_string(), Value::String(login_id));
    Ok(Value::Object(out))
}

fn device_code_value(value: &Value) -> Result<Value, String> {
    let record = record_of(value)?;
    if req_string(record, "type")? != "chatgptDeviceCode" {
        return Err(invalid());
    }
    let verification_url = req_string(record, "verificationUrl")?;
    let login_id = req_string(record, "loginId")?;
    let user_code = req_string(record, "userCode")?;
    let mut out = Map::new();
    out.insert("verificationUrl".to_string(), Value::String(verification_url));
    out.insert("loginId".to_string(), Value::String(login_id));
    out.insert("userCode".to_string(), Value::String(user_code));
    Ok(Value::Object(out))
}

fn login_completed_value(value: &Value) -> Result<Value, String> {
    let record = record_of(value)?;
    let login_id = match opt_string(record, "loginId")? {
        OptString::Text(text) => Value::String(text),
        _ => Value::Null,
    };
    let success = req_bool(record, "success")?;
    let error = match opt_string(record, "error")? {
        OptString::Text(text) => Value::String(text),
        _ => Value::Null,
    };
    let mut out = Map::new();
    out.insert("loginId".to_string(), login_id);
    out.insert("success".to_string(), Value::Bool(success));
    out.insert("error".to_string(), error);
    Ok(Value::Object(out))
}

enum Window {
    Null,
    Obj(Map<String, Value>),
}

fn decode_window_present(value: &Value) -> Result<Window, String> {
    match value {
        Value::Null => Ok(Window::Null),
        Value::Object(record) => {
            let mut out = Map::new();
            put_opt_number(&mut out, "usedPercent", opt_number(record, "usedPercent")?);
            put_opt_number(
                &mut out,
                "windowDurationMins",
                opt_number(record, "windowDurationMins")?,
            );
            put_opt_number(&mut out, "resetsAt", opt_number(record, "resetsAt")?);
            Ok(Window::Obj(out))
        }
        _ => Err(invalid()),
    }
}

enum RateLimit {
    Null,
    Obj(Map<String, Value>),
}

fn decode_rate_limit_present(value: &Value) -> Result<RateLimit, String> {
    match value {
        Value::Null => Ok(RateLimit::Null),
        Value::Object(record) => {
            let mut out = Map::new();
            put_opt_string(&mut out, "limitId", opt_string(record, "limitId")?);
            put_opt_string(&mut out, "limitName", opt_string(record, "limitName")?);
            put_opt_string(
                &mut out,
                "normalModelSlug",
                opt_string(record, "normalModelSlug")?,
            );
            if let Some(primary) = record.get("primary") {
                match decode_window_present(primary)? {
                    Window::Null => {
                        out.insert("primary".to_string(), Value::Null);
                    }
                    Window::Obj(window) => {
                        out.insert("primary".to_string(), Value::Object(window));
                    }
                }
            }
            if let Some(secondary) = record.get("secondary") {
                match decode_window_present(secondary)? {
                    Window::Null => {
                        out.insert("secondary".to_string(), Value::Null);
                    }
                    Window::Obj(window) => {
                        out.insert("secondary".to_string(), Value::Object(window));
                    }
                }
            }
            if let Some(credits) = record.get("credits") {
                let credits_value = match credits {
                    Value::Object(credits_record) => {
                        let has = credits_record.get("hasCredits");
                        let unlimited = credits_record.get("unlimited");
                        if matches!(has, Some(Value::Bool(_)))
                            && matches!(unlimited, Some(Value::Bool(_)))
                        {
                            let available = matches!(has, Some(Value::Bool(true)))
                                || matches!(unlimited, Some(Value::Bool(true)));
                            let mut map = Map::new();
                            map.insert("available".to_string(), Value::Bool(available));
                            Value::Object(map)
                        } else {
                            Value::Null
                        }
                    }
                    _ => Value::Null,
                };
                out.insert("credits".to_string(), credits_value);
            }
            Ok(RateLimit::Obj(out))
        }
        _ => Err(invalid()),
    }
}

fn rate_limits_read_value(value: &Value, providers: &[String]) -> Result<Value, String> {
    let record = record_of(value)?;
    let mut out = Map::new();
    if let Some(rate_limits) = record.get("rateLimits") {
        match decode_rate_limit_present(rate_limits)? {
            RateLimit::Null => {
                out.insert("rateLimits".to_string(), Value::Null);
            }
            RateLimit::Obj(limit) => {
                out.insert("rateLimits".to_string(), Value::Object(limit));
            }
        }
    }
    if let Some(tertiary) = record.get("tertiary")
        && !tertiary.is_null()
    {
        match decode_window_present(tertiary)? {
            Window::Obj(window) => {
                out.insert("tertiary".to_string(), Value::Object(window));
            }
            Window::Null => return Err(invalid()),
        }
    }
    if let Some(by_id) = record.get("rateLimitsByLimitId") {
        match by_id {
            Value::Null => {
                out.insert("rateLimitsByLimitId".to_string(), Value::Null);
            }
            Value::Object(entries) => {
                let mut mapped = Map::new();
                for (key, item) in entries {
                    match decode_rate_limit_present(item)? {
                        RateLimit::Null => {}
                        RateLimit::Obj(limit) => {
                            mapped.insert(key.clone(), Value::Object(limit));
                        }
                    }
                }
                out.insert("rateLimitsByLimitId".to_string(), Value::Object(mapped));
            }
            _ => return Err(invalid()),
        }
    }
    if let Some(groups) = record.get("groups") {
        let items = groups.as_array().ok_or_else(invalid)?;
        let mut group_out = Vec::new();
        for item in items {
            let group_record = record_of(item)?;
            let models = group_record
                .get("models")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            if models.iter().any(|model| !model.is_string()) {
                return Err(invalid());
            }
            let mut group = Map::new();
            group.insert(
                "name".to_string(),
                Value::String(req_string(group_record, "name")?),
            );
            group.insert("models".to_string(), Value::Array(models.clone()));
            for key in ["primary", "secondary"] {
                let decoded = match group_record.get(key) {
                    None => Value::Null,
                    Some(Value::Null) => Value::Null,
                    Some(window_value) => match decode_window_present(window_value)? {
                        Window::Null => Value::Null,
                        Window::Obj(window) => Value::Object(window),
                    },
                };
                group.insert(key.to_string(), decoded);
            }
            group_out.push(Value::Object(group));
        }
        out.insert("groups".to_string(), Value::Array(group_out));
    }
    if let Some(shared) = record.get("sharedQuotaWith") {
        match shared {
            Value::String(text) if providers.iter().any(|provider| provider == text) => {
                out.insert("sharedQuotaWith".to_string(), Value::String(text.clone()));
            }
            _ => return Err(invalid()),
        }
    }
    if let Some(reset_credits) = record.get("rateLimitResetCredits") {
        let decoded = match reset_credits {
            Value::Object(credits_record) => match credits_record.get("availableCount") {
                Some(Value::Number(number)) => {
                    let count = number.as_f64();
                    if let Some(value) = count.filter(|value| value.is_finite() && value.fract() == 0.0) {
                        if value < 0.0 {
                            Value::Null
                        } else if value <= 9_007_199_254_740_991.0 {
                            let mut map = Map::new();
                            map.insert(
                                "availableCount".to_string(),
                                Value::Number(number.clone()),
                            );
                            Value::Object(map)
                        } else {
                            return Err(invalid());
                        }
                    } else {
                        Value::Null
                    }
                }
                _ => Value::Null,
            },
            _ => Value::Null,
        };
        out.insert("rateLimitResetCredits".to_string(), decoded);
    }
    match opt_string(record, "signedInEmail")? {
        OptString::Text(text) if !text.is_empty() => {
            out.insert("signedInEmail".to_string(), Value::String(text));
        }
        _ => {}
    }
    Ok(Value::Object(out))
}

fn reset_outcome_value(value: &Value, outcomes: &[String]) -> Result<Value, String> {
    let record = record_of(value)?;
    match record.get("outcome") {
        Some(Value::String(text)) if outcomes.iter().any(|outcome| outcome == text) => {
            let mut out = Map::new();
            out.insert("outcome".to_string(), Value::String(text.clone()));
            Ok(Value::Object(out))
        }
        _ => Err(invalid()),
    }
}

fn rate_limits_updated_value(value: &Value) -> Result<Value, String> {
    let record = record_of(value)?;
    let rate_limits = record.get("rateLimits").ok_or_else(invalid)?;
    match decode_rate_limit_present(rate_limits)? {
        RateLimit::Null => Err(invalid()),
        RateLimit::Obj(limit) => Ok(Value::Object(limit)),
    }
}

fn reasoning_text_value(value: &Value) -> String {
    let summary: Vec<String> = get_array_value(value, "summary")
        .iter()
        .filter_map(|item| item.as_str().map(str::to_string))
        .collect();
    let content: Vec<String> = get_array_value(value, "content")
        .iter()
        .filter_map(|item| item.as_str().map(str::to_string))
        .collect();
    if summary.is_empty() {
        content.join("\n\n")
    } else {
        summary.join("\n\n")
    }
}

fn decode_thread_content(value: &Value) -> Result<Value, String> {
    let items = value.as_array().ok_or_else(invalid)?;
    let mut out = Vec::new();
    for item in items {
        let record = record_of(item)?;
        let mut entry = Map::new();
        entry.insert(
            "type".to_string(),
            Value::String(req_string(record, "type")?),
        );
        if let OptString::Text(text) = opt_string(record, "text")? {
            entry.insert("text".to_string(), Value::String(text));
        }
        out.push(Value::Object(entry));
    }
    Ok(Value::Array(out))
}

fn decode_thread_item_value(value: &Value) -> Result<Map<String, Value>, String> {
    let record = record_of(value)?;
    let entry_type = req_string(record, "type")?;
    let mut out = Map::new();
    out.insert("type".to_string(), Value::String(entry_type.clone()));
    if let OptString::Text(id) = opt_string(record, "id")? {
        out.insert("id".to_string(), Value::String(id));
    }
    put_opt_string(&mut out, "clientId", opt_string(record, "clientId")?);
    if let OptString::Text(text) = opt_string(record, "text")? {
        out.insert("text".to_string(), Value::String(text));
    }
    if let OptString::Text(status) = opt_string(record, "status")? {
        out.insert("status".to_string(), Value::String(status));
    }
    if let OptString::Text(name) = opt_string(record, "name")? {
        out.insert("name".to_string(), Value::String(name));
    }
    if let OptString::Text(tool_kind) = opt_string(record, "toolKind")? {
        out.insert("toolKind".to_string(), Value::String(tool_kind));
    }
    if let Some(arguments) = record.get("arguments") {
        out.insert("arguments".to_string(), arguments.clone());
    }
    if let Some(result_value) = record.get("result") {
        out.insert("result".to_string(), result_value.clone());
    }
    if let OptString::Text(phase) = opt_string(record, "phase")? {
        out.insert("phase".to_string(), Value::String(phase));
    }
    if entry_type != "reasoning"
        && let Some(content) = record.get("content")
    {
        out.insert("content".to_string(), decode_thread_content(content)?);
    }
    if entry_type == "reasoning" {
        out.insert("type".to_string(), Value::String("agentMessage".to_string()));
        out.insert("phase".to_string(), Value::String("commentary".to_string()));
        out.insert(
            "text".to_string(),
            Value::String(reasoning_text_value(value)),
        );
    }
    Ok(out)
}

fn decode_thread_item_op(value: &Value) -> Result<Value, String> {
    Ok(Value::Object(decode_thread_item_value(value)?))
}

fn decode_turn_record_value(value: &Value) -> Result<Value, String> {
    let record = record_of(value)?;
    let mut out = Map::new();
    out.insert(
        "id".to_string(),
        Value::String(req_string(record, "id")?),
    );
    if let OptString::Text(status) = opt_string(record, "status")? {
        out.insert("status".to_string(), Value::String(status));
    }
    if let Some(Value::Array(items)) = record.get("items") {
        let mut item_out = Vec::new();
        for item in items {
            item_out.push(Value::Object(decode_thread_item_value(item)?));
        }
        out.insert("items".to_string(), Value::Array(item_out));
    }
    Ok(Value::Object(out))
}

fn decode_thread_record_value(value: &Value) -> Result<Value, String> {
    let record = record_of(value)?;
    let mut out = Map::new();
    out.insert(
        "id".to_string(),
        Value::String(req_string(record, "id")?),
    );
    if let Some(Value::Array(turns)) = record.get("turns") {
        let mut turn_out = Vec::new();
        for turn in turns {
            turn_out.push(decode_turn_record_value(turn)?);
        }
        out.insert("turns".to_string(), Value::Array(turn_out));
    }
    Ok(Value::Object(out))
}

fn thread_response_value(value: &Value) -> Result<Value, String> {
    let record = record_of(value)?;
    let thread = record.get("thread").ok_or_else(invalid)?;
    let mut out = Map::new();
    out.insert("thread".to_string(), decode_thread_record_value(thread)?);
    Ok(Value::Object(out))
}

fn turn_response_value(value: &Value) -> Result<Value, String> {
    let record = record_of(value)?;
    let turn_value = record.get("turn").ok_or_else(invalid)?;
    let turn = record_of(turn_value)?;
    let mut turn_out = Map::new();
    turn_out.insert(
        "id".to_string(),
        Value::String(req_string(turn, "id")?),
    );
    if let OptString::Text(status) = opt_string(turn, "status")? {
        turn_out.insert("status".to_string(), Value::String(status));
    }
    let mut out = Map::new();
    out.insert("turn".to_string(), Value::Object(turn_out));
    Ok(Value::Object(out))
}

fn qualified_attempt(text: &str) -> Option<String> {
    let allowed = |ch: char| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '-');
    for (index, _) in text.match_indices("__") {
        let prefix = &text[..index];
        let suffix = &text[index + 2..];
        if !prefix.is_empty()
            && !suffix.is_empty()
            && prefix.chars().all(allowed)
            && suffix.chars().all(allowed)
        {
            return Some(format!("{}.{}", prefix, suffix));
        }
    }
    None
}

fn qualified_tool_name(text: &str) -> String {
    let trimmed = js_trim(text);
    if let Some(stripped) = trimmed.strip_prefix("mcp__")
        && let Some(qualified) = qualified_attempt(stripped)
    {
        return qualified;
    }
    qualified_attempt(trimmed).unwrap_or_else(|| trimmed.to_string())
}

fn bridged_tool_name_value(value: &Value) -> Result<Value, String> {
    let tool = get_string_value(value, "tool").or_else(|| get_string_value(value, "name"));
    let name = match tool.as_deref() {
        Some("tool_call" | "mcp__openbot__tool_call") => {
            let arguments = value
                .as_object()
                .and_then(|record| record.get("arguments"))
                .and_then(Value::as_object);
            arguments
                .and_then(|args| get_map_string(args, "name").or_else(|| get_map_string(args, "tool")))
                .map(|raw| qualified_tool_name(&raw))
        }
        _ => None,
    };
    let mut out = Map::new();
    out.insert(
        "name".to_string(),
        name.map_or(Value::Null, Value::String),
    );
    Ok(Value::Object(out))
}

fn window_pair(value: &Value) -> Result<(f64, f64), String> {
    let record = record_of(value)?;
    let used = match record.get("usedPercent") {
        Some(Value::Number(number)) => number.as_f64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    let resets = match record.get("resetsAt") {
        None | Some(Value::Null) => f64::INFINITY,
        Some(Value::Number(number)) => number.as_f64().ok_or_else(invalid)?,
        Some(_) => return Err(invalid()),
    };
    Ok((used, resets))
}

fn binding_window_value(record: &Map<String, Value>) -> Result<Value, String> {
    let weekly = record.get("weekly").ok_or_else(invalid)?;
    let monthly = record.get("monthly").ok_or_else(invalid)?;
    let (weekly_used, weekly_resets) = window_pair(weekly)?;
    let (monthly_used, monthly_resets) = window_pair(monthly)?;
    let choice = if weekly_used >= 100.0 && monthly_used >= 100.0 {
        if monthly_resets >= weekly_resets {
            "monthly"
        } else {
            "weekly"
        }
    } else if monthly_used > weekly_used {
        "monthly"
    } else {
        "weekly"
    };
    let mut out = Map::new();
    out.insert("choice".to_string(), Value::String(choice.to_string()));
    Ok(Value::Object(out))
}

fn rl_string_result(text: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn rl_window_record(record: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let mut out = Map::new();
    match opt_number(record, "usedPercent")? {
        OptNumber::Missing => {}
        OptNumber::Null => {
            out.insert("usedPercent".to_string(), Value::Null);
        }
        OptNumber::Num(number) => {
            out.insert("usedPercent".to_string(), Value::Number(number));
        }
    }
    match opt_number(record, "windowDurationMins")? {
        OptNumber::Missing => {}
        OptNumber::Null => {
            out.insert("windowDurationMins".to_string(), Value::Null);
        }
        OptNumber::Num(number) => {
            out.insert("windowDurationMins".to_string(), Value::Number(number));
        }
    }
    match opt_number(record, "resetsAt")? {
        OptNumber::Missing => {}
        OptNumber::Null => {
            out.insert("resetsAt".to_string(), Value::Null);
        }
        OptNumber::Num(number) => {
            out.insert("resetsAt".to_string(), Value::Number(number));
        }
    }
    Ok(out)
}

fn rl_window_value(value: &Value) -> Result<Option<Map<String, Value>>, String> {
    match value {
        Value::Null => Ok(None),
        _ => {
            let record = record_of(value)?;
            Ok(Some(rl_window_record(record)?))
        }
    }
}

fn rl_opt_window(record: &Map<String, Value>, key: &str) -> Result<Option<Value>, String> {
    match record.get(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(Value::Null)),
        Some(other) => {
            let record = record_of(other)?;
            Ok(Some(Value::Object(rl_window_record(record)?)))
        }
    }
}

fn rl_credits_value(value: &Value) -> Option<Value> {
    let record = value.as_object()?;
    let has_credits = match record.get("hasCredits") {
        Some(Value::Bool(flag)) => *flag,
        _ => return None,
    };
    let unlimited = match record.get("unlimited") {
        Some(Value::Bool(flag)) => *flag,
        _ => return None,
    };
    let mut out = Map::new();
    out.insert("available".to_string(), Value::Bool(has_credits || unlimited));
    Some(Value::Object(out))
}

fn rl_rate_limit_record(record: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let mut out = Map::new();
    put_opt_string(&mut out, "limitId", opt_string(record, "limitId")?);
    put_opt_string(&mut out, "limitName", opt_string(record, "limitName")?);
    put_opt_string(&mut out, "normalModelSlug", opt_string(record, "normalModelSlug")?);
    if let Some(primary) = rl_opt_window(record, "primary")? {
        out.insert("primary".to_string(), primary);
    }
    if let Some(secondary) = rl_opt_window(record, "secondary")? {
        out.insert("secondary".to_string(), secondary);
    }
    if let Some(credits_value) = record.get("credits") {
        match rl_credits_value(credits_value) {
            Some(credits) => {
                out.insert("credits".to_string(), credits);
            }
            None => {
                out.insert("credits".to_string(), Value::Null);
            }
        }
    }
    Ok(out)
}

fn rl_decode_rate_limit_window_op(value: &Value) -> Result<Value, String> {
    match rl_window_value(value)? {
        Some(record) => rl_string_result(Value::Object(record).to_string()),
        None => rl_string_result("null".to_string()),
    }
}

fn rl_decode_rate_limit_credits_op(value: &Value) -> Result<Value, String> {
    match rl_credits_value(value) {
        Some(credits) => rl_string_result(credits.to_string()),
        None => rl_string_result("null".to_string()),
    }
}

fn rl_decode_rate_limit_op(value: &Value) -> Result<Value, String> {
    let record = record_of(value)?;
    rl_string_result(Value::Object(rl_rate_limit_record(record)?).to_string())
}

fn rl_decode_rate_limit_groups_op(value: &Value) -> Result<Value, String> {
    let items = value.as_array().ok_or_else(invalid)?;
    let mut out: Vec<Value> = Vec::new();
    for item in items {
        let record = record_of(item)?;
        let models = match record.get("models") {
            Some(Value::Array(entries)) => {
                for entry in entries {
                    if !entry.is_string() {
                        return Err(invalid());
                    }
                }
                Value::Array(entries.clone())
            }
            _ => return Err(invalid()),
        };
        let mut group = Map::new();
        group.insert("name".to_string(), Value::String(req_string(record, "name")?));
        group.insert("models".to_string(), models);
        let primary = match rl_opt_window(record, "primary")? {
            Some(value) => value,
            None => Value::Null,
        };
        group.insert("primary".to_string(), primary);
        let secondary = match rl_opt_window(record, "secondary")? {
            Some(value) => value,
            None => Value::Null,
        };
        group.insert("secondary".to_string(), secondary);
        out.push(Value::Object(group));
    }
    rl_string_result(Value::Array(out).to_string())
}

fn rl_decode_rate_limit_reset_credits_op(value: &Value) -> Result<Value, String> {
    let available = value
        .as_object()
        .and_then(|record| record.get("availableCount"))
        .and_then(Value::as_i64)
        .filter(|count| *count >= 0 && *count <= 9_007_199_254_740_991);
    match available {
        Some(count) => {
            let mut out = Map::new();
            out.insert("availableCount".to_string(), Value::from(count));
            rl_string_result(Value::Object(out).to_string())
        }
        None => rl_string_result("null".to_string()),
    }
}

fn rl_decode_rate_limits_by_id_op(value: &Value) -> Result<Value, String> {
    let record = record_of(value)?;
    let mut out = Map::new();
    for (key, item) in record {
        if item.is_null() {
            continue;
        }
        let item_record = record_of(item)?;
        out.insert(key.clone(), Value::Object(rl_rate_limit_record(item_record)?));
    }
    rl_string_result(Value::Object(out).to_string())
}

fn rl_turn_record_value(value: &Value) -> Result<Map<String, Value>, String> {
    let record = record_of(value)?;
    let mut out = Map::new();
    out.insert("id".to_string(), Value::String(req_string(record, "id")?));
    if let OptString::Text(status) = opt_string(record, "status")? {
        out.insert("status".to_string(), Value::String(status));
    }
    if let Some(Value::Array(items)) = record.get("items") {
        let mut decoded: Vec<Value> = Vec::new();
        for item in items {
            decoded.push(Value::Object(decode_thread_item_value(item)?));
        }
        out.insert("items".to_string(), Value::Array(decoded));
    }
    Ok(out)
}

fn rl_thread_record_value(value: &Value) -> Result<Value, String> {
    let record = record_of(value)?;
    let mut out = Map::new();
    out.insert("id".to_string(), Value::String(req_string(record, "id")?));
    if let Some(Value::Array(turns)) = record.get("turns") {
        let mut decoded: Vec<Value> = Vec::new();
        for turn in turns {
            decoded.push(Value::Object(rl_turn_record_value(turn)?));
        }
        out.insert("turns".to_string(), Value::Array(decoded));
    }
    Ok(Value::Object(out))
}

fn pt_value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn pt_op_decode_thread_content(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let err = |message: &str| pt_value_result(Value::String(format!("error:{}", message)));
    let Some(value) = record.get("value").filter(|entry| entry.is_array()) else {
        return err("Invalid thread item content.");
    };
    let items = value.as_array().cloned().unwrap_or_default();
    let mut out: Vec<Value> = Vec::new();
    for item in &items {
        let Some(entry) = item.as_object() else {
            return err("Invalid thread item content.");
        };
        let Some(kind) = entry.get("type").and_then(Value::as_str) else {
            return err("Invalid type.");
        };
        let mut decoded = Map::new();
        decoded.insert("type".to_string(), Value::String(kind.to_string()));
        match entry.get("text") {
            None | Some(Value::Null) => {}
            Some(Value::String(text)) => {
                decoded.insert("text".to_string(), Value::String(text.clone()));
            }
            Some(_) => return err("Invalid text."),
        }
        out.push(Value::Object(decoded));
    }
    pt_value_result(Value::String(Value::Array(out).to_string()))
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(invalid)?;
    let value = record.get("value").cloned().unwrap_or(Value::Null);
    match record.get("op").and_then(Value::as_str) {
        Some("decodeThreadContent") => pt_op_decode_thread_content(&request),
        Some("decodeRateLimitWindow") => rl_decode_rate_limit_window_op(&value).map_err(|_| invalid()),
        Some("decodeRateLimitCredits") => rl_decode_rate_limit_credits_op(&value).map_err(|_| invalid()),
        Some("decodeRateLimit") => rl_decode_rate_limit_op(&value).map_err(|_| invalid()),
        Some("decodeRateLimitGroups") => rl_decode_rate_limit_groups_op(&value).map_err(|_| invalid()),
        Some("decodeRateLimitResetCredits") => rl_decode_rate_limit_reset_credits_op(&value).map_err(|_| invalid()),
        Some("decodeRateLimitsById") => rl_decode_rate_limits_by_id_op(&value).map_err(|_| invalid()),
        Some("decodeTurnRecord") => rl_string_result(Value::Object(rl_turn_record_value(&value)?).to_string()).map_err(|_| invalid()),
        Some("decodeThreadRecord") => rl_string_result(rl_thread_record_value(&value)?.to_string()).map_err(|_| invalid()),
        Some("modelList") => model_list_value(&value),
        Some("accountRead") => account_read_value(&value),
        Some("codexAccountRead") => codex_account_read_value(&value),
        Some("loginStart") => login_start_value(&value),
        Some("deviceCode") => device_code_value(&value),
        Some("loginCompleted") => login_completed_value(&value),
        Some("rateLimitsRead") => {
            let providers = string_list(record, "providers")?;
            rate_limits_read_value(&value, &providers)
        }
        Some("resetOutcome") => {
            let outcomes = string_list(record, "outcomes")?;
            reset_outcome_value(&value, &outcomes)
        }
        Some("rateLimitsUpdated") => rate_limits_updated_value(&value),
        Some("threadResponse") => thread_response_value(&value),
        Some("turnResponse") => turn_response_value(&value),
        Some("threadItem") => decode_thread_item_op(&value),
        Some("reasoningText") => {
            let mut out = Map::new();
            out.insert(
                "text".to_string(),
                Value::String(reasoning_text_value(&value)),
            );
            Ok(Value::Object(out))
        }
        Some("codexLoginType") => {
            let result = matches!(
                value.as_str(),
                Some("chatgpt" | "apiKey" | "codex-model-provider")
            );
            let mut out = Map::new();
            out.insert("result".to_string(), Value::Bool(result));
            Ok(Value::Object(out))
        }
        Some("getString") => {
            let key = req_string(record, "key")?;
            let mut out = Map::new();
            out.insert(
                "value".to_string(),
                get_string_value(&value, &key).map_or(Value::Null, Value::String),
            );
            Ok(Value::Object(out))
        }
        Some("getRecord") => {
            let key = req_string(record, "key")?;
            let sub = value
                .as_object()
                .and_then(|parent| parent.get(&key))
                .cloned()
                .filter(|sub| sub.is_object())
                .unwrap_or(Value::Null);
            let mut out = Map::new();
            out.insert("value".to_string(), sub);
            Ok(Value::Object(out))
        }
        Some("getArray") => {
            let key = req_string(record, "key")?;
            let mut out = Map::new();
            out.insert("value".to_string(), Value::Array(get_array_value(&value, &key)));
            Ok(Value::Object(out))
        }
        Some("qualifiedToolName") => {
            let name = value.as_str().ok_or_else(invalid)?;
            let mut out = Map::new();
            out.insert(
                "name".to_string(),
                Value::String(qualified_tool_name(name)),
            );
            Ok(Value::Object(out))
        }
        Some("bridgedToolName") => bridged_tool_name_value(&value),
        Some("bindingWindow") => binding_window_value(record),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_protocol_engine_v1(request: *const c_char) -> *mut c_char {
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
    fn qualified_tool_name_handles_utf8() {
        let res = run(json!({
            "op": "qualifiedToolName",
            "value": "mcp__servidor_ñ__buscar_datos"
        }))
        .unwrap();
        assert!(res["name"].as_str().unwrap().contains("buscar_datos"));
    }
}
