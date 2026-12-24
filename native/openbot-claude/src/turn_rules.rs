use serde_json::{Map, Value, json};
use std::collections::HashSet;

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_bool(value: &Value, key: &str) -> Option<bool> {
    value.get(key).and_then(Value::as_bool)
}

fn field_opt_str<'a>(value: &'a Value, key: &str) -> Option<Option<&'a str>> {
    match value.get(key) {
        Some(Value::Null) => Some(None),
        Some(other) => other.as_str().map(Some),
        None => None,
    }
}

fn field_str_array(value: &Value, key: &str) -> Option<Vec<String>> {
    let items = value.get(key)?.as_array()?;
    let mut result = Vec::with_capacity(items.len());
    for item in items {
        result.push(item.as_str()?.to_string());
    }
    Some(result)
}

fn normalize_model(model: &str, default_model: &str) -> String {
    if model.starts_with("claude-") {
        model.to_string()
    } else {
        default_model.to_string()
    }
}

fn is_uuid(value: &str) -> bool {
    let bytes = value.as_bytes();
    if bytes.len() != 36 {
        return false;
    }
    for (index, byte) in bytes.iter().enumerate() {
        let valid = match index {
            8 | 13 | 18 | 23 => *byte == b'-',
            14 => matches!(byte, b'1'..=b'8'),
            19 => matches!(byte, b'8' | b'9' | b'a' | b'b' | b'A' | b'B'),
            _ => byte.is_ascii_hexdigit(),
        };
        if !valid {
            return false;
        }
    }
    true
}

fn parse_int_prefix(text: &str) -> Option<i64> {
    let trimmed = text.trim_start();
    let mut chars = trimmed.chars().peekable();
    let mut negative = false;
    if chars.peek() == Some(&'+') || chars.peek() == Some(&'-') {
        negative = chars.next() == Some('-');
    }
    let mut value: i64 = 0;
    let mut seen = false;
    for character in chars {
        match character.to_digit(10) {
            Some(digit) => {
                seen = true;
                value = value * 10 + digit as i64;
            }
            None => break,
        }
    }
    if seen {
        Some(if negative { -value } else { value })
    } else {
        None
    }
}

fn auto_tool_search(value: Option<&str>) -> bool {
    let Some(value) = value else {
        return false;
    };
    if value == "auto" {
        return true;
    }
    let Some(rest) = value.strip_prefix("auto:") else {
        return false;
    };
    match parse_int_prefix(rest) {
        None => true,
        Some(percent) => percent > 0 && percent < 100,
    }
}

fn custom_api_host(base_url: Option<&str>) -> String {
    let Some(raw) = base_url else {
        return String::new();
    };
    let trimmed = raw.trim();
    let Some(rest) = trimmed.split_once("://").map(|(_, rest)| rest) else {
        return String::new();
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let without_user = match authority.rsplit_once('@') {
        Some((_, host)) => host,
        None => authority,
    };
    let host = if without_user.starts_with('[') {
        match without_user.find(']') {
            Some(end) => &without_user[..=end],
            None => without_user,
        }
    } else {
        without_user.split(':').next().unwrap_or("")
    };
    if host.is_empty() || host == "api.anthropic.com" {
        String::new()
    } else {
        host.to_string()
    }
}

fn ended_on_advisor(subtype: &str, errors: &[String]) -> bool {
    subtype != "success"
        && !errors.is_empty()
        && errors.iter().all(|error| error == "[ede_diagnostic] result_type=assistant last_content_type=advisor_tool_result stop_reason=end_turn")
}

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn field_number(value: &Value, key: &str) -> Option<f64> {
    value.get(key).and_then(Value::as_f64)
}

fn matched(pattern: &str, text: &str) -> bool {
    regex::Regex::new(pattern)
        .map(|re| re.is_match(text))
        .unwrap_or(false)
}

fn turn_error_code(
    text: &str,
    api_key: bool,
    claude_account: bool,
    open_bot_key: bool,
    sign_in_refused: bool,
) -> &'static str {
    if !open_bot_key
        && matched(
            r"(?iu)\binvalid api key\b\s*·\s*fix external api key\b",
            text,
        )
    {
        return "externalKey";
    }
    let credit_positive = matched(r"(?iu)\bcredit balance (?:is )?too low\b", text);
    if api_key && credit_positive {
        return "apiKeyNoCredit";
    }
    if claude_account && credit_positive {
        return "accountNoCredit";
    }
    if matched(
        r"(?iu)\b403\b[\s\S]*(?:attention required!? \| cloudflare|sorry, you have been blocked|cf-browser-verification|__cf_chl|cdn-cgi/challenge-platform)",
        text,
    ) {
        return "blocked";
    }
    if !api_key
        && (matched(r"(?iu)\bnot logged in\b\s*·\s*please run /login\b", text)
            || (claude_account && sign_in_refused))
    {
        return "signInExpired";
    }
    if matched(
        r"(?s)Sandbox required but unavailable: .+?\.? Set sandbox\.failIfUnavailable=false",
        text,
    ) {
        return "noSandbox";
    }
    "raw"
}

fn sign_in_settings(parsed: &serde_json::Map<String, Value>) -> serde_json::Map<String, Value> {
    let mut result = serde_json::Map::new();
    let string_setting = |key: &str| -> Option<String> {
        parsed
            .get(key)
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .map(|value| value.to_string())
    };
    for key in [
        "apiKeyHelper",
        "proxyAuthHelper",
        "awsCredentialExport",
        "awsAuthRefresh",
        "gcpAuthRefresh",
    ] {
        if let Some(value) = string_setting(key) {
            result.insert(key.to_string(), Value::String(value));
        }
    }
    if let Some(method) = parsed.get("forceLoginMethod").and_then(Value::as_str)
        && matches!(method, "claudeai" | "console" | "gateway")
    {
        result.insert(
            "forceLoginMethod".to_string(),
            Value::String(method.to_string()),
        );
    }
    let org_uuid_ok = match parsed.get("forceLoginOrgUUID") {
        Some(Value::String(_)) => true,
        Some(Value::Array(items)) => items.iter().all(|item| item.is_string()),
        _ => false,
    };
    if org_uuid_ok && let Some(value) = parsed.get("forceLoginOrgUUID") {
        result.insert("forceLoginOrgUUID".to_string(), value.clone());
    }
    if let Some(env) = parsed.get("env").and_then(Value::as_object) {
        let kept: serde_json::Map<String, Value> = env
            .iter()
            .filter(|(_, value)| value.is_string())
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        if !kept.is_empty() {
            result.insert("env".to_string(), Value::Object(kept));
        }
    }
    result
}

fn turn_model_usage_json(requests: &[Value]) -> String {
    const FIELDS: [(&str, &str); 4] = [
        ("inputTokens", "input_tokens"),
        ("cacheReadInputTokens", "cache_read_input_tokens"),
        ("cacheCreationInputTokens", "cache_creation_input_tokens"),
        ("outputTokens", "output_tokens"),
    ];
    let mut models = serde_json::Map::new();
    for entry in requests {
        let Some(record) = entry.as_object() else {
            continue;
        };
        let model = record
            .get("model")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let Some(usage) = record.get("usage").and_then(Value::as_object) else {
            continue;
        };
        let mut total = models
            .get(&model)
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_else(|| {
                let mut fresh = serde_json::Map::new();
                for (key, _) in FIELDS {
                    fresh.insert(key.to_string(), Value::from(0));
                }
                fresh.insert("requests".to_string(), Value::Array(Vec::new()));
                fresh
            });
        let mut request_counts = serde_json::Map::new();
        for (key, field) in FIELDS {
            let raw = usage.get(field);
            let value_number = match raw {
                None | Some(Value::Null) => Some(0.0),
                Some(Value::Number(number)) => number.as_f64(),
                Some(_) => None,
            };
            let is_number =
                matches!(raw, None | Some(Value::Null)) || raw.is_some_and(Value::is_number);
            let request_value = if is_number {
                value_number.map(Value::from)
            } else {
                None
            };
            request_counts.insert(
                key.to_string(),
                request_value.clone().unwrap_or(Value::Null),
            );
            let current = total.get(key).and_then(Value::as_f64);
            let next = match (value_number, current) {
                (Some(value), Some(sum)) if is_number => Some(Value::from(sum + value)),
                _ => None,
            };
            total.insert(key.to_string(), next.unwrap_or(Value::Null));
        }
        let mut request_list = total
            .get("requests")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        request_list.push(Value::Object(request_counts));
        total.insert("requests".to_string(), Value::Array(request_list));
        models.insert(model, Value::Object(total));
    }
    Value::Object(models).to_string()
}

fn cd_days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let adjusted_year = if month <= 2 { year - 1 } else { year };
    let era = if adjusted_year >= 0 {
        adjusted_year
    } else {
        adjusted_year - 399
    } / 400;
    let year_of_era = adjusted_year - era * 400;
    let month_prime = (month + 9) % 12;
    let day_of_year = (153 * month_prime + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146097 + day_of_era - 719468
}

fn cd_parse_iso_ms(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    if bytes.len() < 19 {
        return None;
    }
    let digits = |start: usize, len: usize, source: &[u8]| -> Option<i64> {
        let part = source.get(start..start + len)?;
        if !part.iter().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        std::str::from_utf8(part).ok()?.parse::<i64>().ok()
    };
    if bytes.get(4) != Some(&b'-')
        || bytes.get(7) != Some(&b'-')
        || bytes.get(10) != Some(&b'T')
        || bytes.get(13) != Some(&b':')
        || bytes.get(16) != Some(&b':')
    {
        return None;
    }
    let year = digits(0, 4, bytes)?;
    let month = digits(5, 2, bytes)?;
    let day = digits(8, 2, bytes)?;
    let hour = digits(11, 2, bytes)?;
    let minute = digits(14, 2, bytes)?;
    let second = digits(17, 2, bytes)?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    let mut cursor = 19usize;
    let mut millis: i64 = 0;
    if bytes.get(cursor) == Some(&b'.') {
        cursor += 1;
        let start = cursor;
        while cursor < bytes.len() && bytes[cursor].is_ascii_digit() {
            cursor += 1;
        }
        if cursor == start {
            return None;
        }
        let fraction = std::str::from_utf8(&bytes[start..cursor]).ok()?;
        let padded = format!("{:0<3}", &fraction[..fraction.len().min(3)]);
        millis = padded.parse::<i64>().ok()?;
    }
    let offset_ms: i64 = match bytes.get(cursor) {
        Some(b'Z') => 0,
        Some(b'+') | Some(b'-') => {
            let sign: i64 = if bytes[cursor] == b'-' { -1 } else { 1 };
            cursor += 1;
            let off_hour = digits(cursor, 2, bytes)?;
            cursor += 2;
            if bytes.get(cursor) == Some(&b':') {
                cursor += 1;
            }
            let off_minute = digits(cursor, 2, bytes).unwrap_or(0);
            sign * (off_hour * 60 + off_minute) * 60_000
        }
        _ => return None,
    };
    let days = cd_days_from_civil(year, month, day);
    Some(((days * 24 + hour) * 60 + minute) * 60_000 + second * 1000 + millis - offset_ms)
}

fn cl_string_result(text: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn cl_flag(record: &Map<String, Value>, key: &str) -> bool {
    record.get(key) == Some(&Value::Bool(true))
}

fn cl_op_lost_background_work(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    if cl_flag(&record, "hasActiveTurn")
        || !cl_flag(&record, "persistSession")
        || cl_flag(&record, "profileGeneration")
    {
        return cl_string_result("null".to_string());
    }
    let roster = record
        .get("backgroundRoster")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let unreported = record
        .get("unreportedTasks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut tasks: Vec<Value> = roster.clone();
    for task in &unreported {
        let id = task
            .as_object()
            .and_then(|entry| entry.get("id"))
            .and_then(Value::as_str)
            .unwrap_or("");
        let already = roster.iter().any(|entry| {
            entry
                .as_object()
                .and_then(|record| record.get("id"))
                .and_then(Value::as_str)
                == Some(id)
        });
        if !already {
            tasks.push(task.clone());
        }
    }
    if tasks.is_empty() {
        return cl_string_result("null".to_string());
    }
    let mut origins: Vec<Value> = record
        .get("endedTaskTurns")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if let Some(Value::Array(pairs)) = record.get("taskTurns") {
        for task in &tasks {
            let task_id = task
                .as_object()
                .and_then(|entry| entry.get("id"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let origin = pairs.iter().find_map(|pair| {
                let pair_record = pair.as_object()?;
                if pair_record.get("taskId").and_then(Value::as_str) == Some(task_id) {
                    pair_record
                        .get("origin")
                        .and_then(Value::as_str)
                        .map(|text| text.to_string())
                } else {
                    None
                }
            });
            if let Some(origin) = origin {
                origins.push(Value::String(origin));
            }
        }
    }
    let mut out = Map::new();
    out.insert("tasks".to_string(), Value::Array(tasks));
    out.insert("origins".to_string(), Value::Array(origins));
    cl_string_result(Value::Object(out).to_string())
}

fn cl_op_lost_background_work_note(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let tag = record.get("tag").and_then(Value::as_str).unwrap_or("");
    let language_line = record
        .get("languageLine")
        .and_then(Value::as_str)
        .unwrap_or("");
    let lines = record
        .get("lines")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut items: Vec<String> = vec![
        format!("<{}>", tag),
        "OpenBot note, not a message from the user. Your Claude Code process exited unexpectedly while this chat was idle. This background work stopped, or it ended but its result did not reach you, and it does not report back on its own:".to_string(),
    ];
    for line in &lines {
        items.push(line.as_str().unwrap_or("").to_string());
    }
    items.push("Tell the user in one short line what stopped. Then resume or restart only the work that the user's request still needs, and wait for its result. A step possibly finished before the stop: check its result before you do it again. This note does not approve a risky action.".to_string());
    items.push(language_line.to_string());
    items.push(format!("</{}>", tag));
    cl_string_result(items.join("\n"))
}

fn cl_op_message_text(request: &Value) -> Result<Value, String> {
    let message = request
        .get("message")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    match message.get("content") {
        Some(Value::String(text)) => cl_string_result(text.clone()),
        Some(Value::Array(items)) => {
            let flags = request
                .get("contextFlags")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let role_is_user = message.get("role").and_then(Value::as_str) == Some("user");
            let mut texts: Vec<String> = Vec::new();
            let mut record_index = 0usize;
            for item in items {
                let Some(block) = item.as_object() else {
                    continue;
                };
                let flag = flags.get(record_index).and_then(Value::as_bool) == Some(true);
                record_index += 1;
                if block.get("type").and_then(Value::as_str) == Some("text")
                    && let Some(text) = block.get("text").and_then(Value::as_str)
                    && !(role_is_user && flag)
                {
                    texts.push(text.to_string());
                }
            }
            cl_string_result(texts.join("\n"))
        }
        _ => cl_string_result(String::new()),
    }
}

fn cl_op_dynamic_content(request: &Value) -> Result<Value, String> {
    let value = request
        .get("value")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let value_type = value.get("type").and_then(Value::as_str).unwrap_or("");
    if value_type == "inputText"
        && let Some(text) = value.get("text").and_then(Value::as_str)
    {
        let mut entry = Map::new();
        entry.insert("type".to_string(), Value::String("text".to_string()));
        entry.insert("text".to_string(), Value::String(text.to_string()));
        return cl_string_result(Value::Array(vec![Value::Object(entry)]).to_string());
    }
    if value_type == "inputImage"
        && let Some(image_url) = value.get("imageUrl").and_then(Value::as_str)
        && let Some(rest) = image_url.strip_prefix("data:")
        && let Some((mime, data)) = rest.split_once(";base64,")
        && !mime.is_empty()
    {
        let mut entry = Map::new();
        entry.insert("type".to_string(), Value::String("image".to_string()));
        entry.insert("mimeType".to_string(), Value::String(mime.to_string()));
        entry.insert("data".to_string(), Value::String(data.to_string()));
        return cl_string_result(Value::Array(vec![Value::Object(entry)]).to_string());
    }
    cl_string_result("[]".to_string())
}

fn cl_op_dropped_claude_mcp_servers(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let now = record.get("now").and_then(Value::as_i64).unwrap_or(0);
    let first_delay = record
        .get("firstDelay")
        .and_then(Value::as_i64)
        .unwrap_or(60_000);
    let max_delay = record
        .get("maxDelay")
        .and_then(Value::as_i64)
        .unwrap_or(1_800_000);
    let servers: Vec<String> = match record.get("servers") {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_str)
            .map(|text| text.to_string())
            .collect(),
        _ => Vec::new(),
    };
    let mut retries: Vec<(String, i64, i64)> = match record.get("retries") {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_object)
            .map(|entry| {
                (
                    entry
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                    entry.get("at").and_then(Value::as_i64).unwrap_or(0),
                    entry.get("delay").and_then(Value::as_i64).unwrap_or(0),
                )
            })
            .collect(),
        _ => Vec::new(),
    };
    let rows = record
        .get("rows")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut names: Vec<Value> = Vec::new();
    for row in &rows {
        let Some(entry) = row.as_object() else {
            continue;
        };
        let name = entry.get("name").and_then(Value::as_str).unwrap_or("");
        if name.is_empty() || !servers.iter().any(|known| known == name) {
            continue;
        }
        let status = entry.get("status").and_then(Value::as_str).unwrap_or("");
        if status == "connected" {
            retries.retain(|(known, _, _)| known != name);
        }
        if status != "failed" && status != "needs-auth" {
            continue;
        }
        let retry = retries
            .iter()
            .find(|(known, _, _)| known == name)
            .map(|(_, at, delay)| (name, *at, *delay));
        if let Some((_, at, _)) = retry
            && now < at
        {
            continue;
        }
        let delay = match retry {
            Some((_, _, delay)) => (delay * 2).min(max_delay),
            None => first_delay,
        };
        match retries.iter_mut().find(|(known, _, _)| known == name) {
            Some((_, at, retry_delay)) => {
                *at = now + delay;
                *retry_delay = delay;
            }
            None => retries.push((name.to_string(), now + delay, delay)),
        }
        names.push(Value::String(name.to_string()));
    }
    let retry_values: Vec<Value> = retries
        .iter()
        .map(|(name, at, delay)| {
            let mut entry = Map::new();
            entry.insert("name".to_string(), Value::String(name.clone()));
            entry.insert("at".to_string(), Value::from(*at));
            entry.insert("delay".to_string(), Value::from(*delay));
            Value::Object(entry)
        })
        .collect();
    let mut out = Map::new();
    out.insert("names".to_string(), Value::Array(names));
    out.insert("retries".to_string(), Value::Array(retry_values));
    cl_string_result(Value::Object(out).to_string())
}

fn ch2_op_thread_config_key(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut fields = record
        .get("config")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let with_model = record.get("withModel") == Some(&Value::Bool(true));
    fields.insert(
        "model".to_string(),
        if with_model {
            fields.get("model").cloned().unwrap_or(Value::Null)
        } else {
            Value::Null
        },
    );
    fields.insert(
        "effort".to_string(),
        if with_model {
            fields.get("effort").cloned().unwrap_or(Value::Null)
        } else {
            Value::Null
        },
    );
    let mut entries: Vec<(String, Value)> = fields.into_iter().collect();
    entries.sort_by(|left, right| {
        if left.0 < right.0 {
            std::cmp::Ordering::Less
        } else {
            std::cmp::Ordering::Greater
        }
    });
    let rendered: Vec<Value> = entries
        .into_iter()
        .map(|(key, value)| Value::Array(vec![Value::String(key), value]))
        .collect();
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        Value::String(Value::Array(rendered).to_string()),
    );
    Ok(Value::Object(result))
}

fn json_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|number| number != 0.0),
        Value::String(text) => !text.is_empty(),
        _ => true,
    }
}

fn reset_seconds_value(value: Option<f64>) -> Option<f64> {
    match value {
        Some(value) if value.is_finite() && value > 0.0 => {
            if value > 100_000_000_000.0 {
                Some(value / 1_000.0)
            } else {
                Some(value)
            }
        }
        _ => None,
    }
}

fn extract_taken_ids(message: &Value) -> Vec<String> {
    let listed: Vec<String> = message
        .get("user_message_uuids")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    if !listed.is_empty() {
        return listed;
    }
    message
        .get("user_message_uuid")
        .and_then(Value::as_str)
        .map(|value| vec![value.to_string()])
        .unwrap_or_default()
}

fn background_task_value(task: &Value, limit: f64) -> Option<Value> {
    let record = task.as_object()?;
    let task_id = record.get("task_id")?.as_str()?;
    let description_raw = record
        .get("description")
        .and_then(Value::as_str)
        .unwrap_or("");
    let description = description_raw
        .split_whitespace()
        .collect::<Vec<&str>>()
        .join(" ");
    let take = if limit <= 0.0 { 0usize } else { limit as usize };
    let trimmed: String = description.chars().take(take).collect();
    let task_type = record
        .get("task_type")
        .and_then(Value::as_str)
        .unwrap_or("");
    Some(serde_json::json!({
        "id": task_id,
        "type": task_type,
        "description": trimmed,
    }))
}

fn background_update(request: &Value) -> Result<Value, String> {
    let tasks = request
        .get("tasks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let previous = request
        .get("previous")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut unreported = request
        .get("unreported")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let active = request
        .get("active")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let count = request.get("count").and_then(Value::as_u64).unwrap_or(0);
    let mut visible: u64 = 0;
    let mut roster = Vec::new();
    for task in &tasks {
        if task.get("ambient").and_then(Value::as_bool) != Some(true) {
            visible += 1;
            if let Some(entry) = background_task_value(task, 160.0) {
                roster.push(entry);
            }
        }
    }
    let previous_ids: Vec<String> = previous
        .iter()
        .map(|task| {
            task.get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        })
        .collect();
    let mut removed = Vec::new();
    if !active {
        let present: std::collections::HashSet<&str> = roster
            .iter()
            .filter_map(|task| task.get("id").and_then(Value::as_str))
            .collect();
        for (index, id) in previous_ids.iter().enumerate() {
            if !present.contains(id.as_str()) {
                removed.push(index);
            }
        }
    }
    for index in removed {
        if let Some(task) = previous.get(index) {
            unreported.push(task.clone());
        }
    }
    let transition = match (count, visible) {
        (0, 1..) => "hold",
        (1.., 0) => "await",
        _ => "none",
    };
    let out = serde_json::json!({
        "count": visible,
        "roster": roster,
        "unreported": unreported,
        "notify": visible > count || transition == "await",
        "transition": transition,
    });
    string_result(out.to_string())
}

fn signed_in_email(request: &Value) -> Result<Value, String> {
    let email = request
        .get("value")
        .and_then(Value::as_object)
        .and_then(|record| record.get("account"))
        .and_then(Value::as_object)
        .and_then(|account| account.get("email"))
        .and_then(Value::as_str)
        .filter(|email| !email.is_empty())
        .map(str::to_string);
    let mut out = Map::new();
    out.insert(
        "value".to_string(),
        email.map_or(Value::Null, Value::String),
    );
    Ok(Value::Object(out))
}

fn join_os_path(base: &str, suffix: &str, windows: bool) -> String {
    let separator = if windows { '\\' } else { '/' };
    if base.is_empty() {
        return suffix.to_string();
    }
    let trimmed =
        base.trim_end_matches(|character| character == '/' || (windows && character == '\\'));
    if trimmed.is_empty() {
        format!("{separator}{suffix}")
    } else {
        format!("{trimmed}{separator}{suffix}")
    }
}

fn binding_window_pair(weekly: &Value, monthly: &Value) -> Value {
    let used = |value: &Value| value.get("usedPercent").and_then(Value::as_f64);
    let resets = |value: &Value| match value.get("resetsAt") {
        None | Some(Value::Null) => f64::INFINITY,
        Some(Value::Number(number)) => number.as_f64().unwrap_or(f64::NAN),
        Some(_) => f64::NAN,
    };
    let weekly_used = used(weekly);
    let monthly_used = used(monthly);
    let choose_monthly = if weekly_used.is_some_and(|value| value >= 100.0)
        && monthly_used.is_some_and(|value| value >= 100.0)
    {
        resets(monthly) >= resets(weekly)
    } else {
        matches!((weekly_used, monthly_used), (Some(weekly), Some(monthly)) if monthly > weekly)
    };
    if choose_monthly {
        monthly.clone()
    } else {
        weekly.clone()
    }
}

fn pushed_window_value(value: Option<&Value>, window_duration_mins: f64) -> Value {
    let Some(record) = value.and_then(Value::as_object) else {
        return Value::Null;
    };
    let utilization = record
        .get("utilization")
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite());
    let resets_at = record
        .get("resetsAt")
        .and_then(Value::as_f64)
        .and_then(|value| reset_seconds_value(Some(value)));
    match utilization {
        Some(value) if value >= 0.0 => serde_json::json!({
            "usedPercent": value * 100.0,
            "windowDurationMins": window_duration_mins,
            "resetsAt": resets_at,
        }),
        _ => Value::Null,
    }
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn f64_value(value: f64) -> Value {
    serde_json::Number::from_f64(value).map_or(Value::Null, Value::Number)
}

fn js_trim_text(text: &str) -> String {
    text.trim_matches(|character: char| character.is_whitespace() || character == '\u{feff}')
        .to_string()
}

fn js_slice_units(text: &str, limit: f64) -> String {
    let count = if limit <= 0.0 { 0usize } else { limit as usize };
    let units: Vec<u16> = text.encode_utf16().take(count).collect();
    String::from_utf16_lossy(&units).to_string()
}

fn text_ends_value(text: &str, limit: f64) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    let limit_usize = if limit <= 0.0 { 0usize } else { limit as usize };
    if units.len() <= limit_usize {
        text.to_string()
    } else {
        let half = limit_usize / 2;
        let head = String::from_utf16_lossy(&units[..half]).to_string();
        let tail = String::from_utf16_lossy(&units[units.len() - half..]).to_string();
        format!("{head}\n\u{2026}\n{tail}")
    }
}

fn js_template_string(value: Option<&Value>) -> String {
    match value {
        None => "undefined".to_string(),
        Some(Value::Null) => "null".to_string(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::Number(number)) => number.to_string(),
        Some(_) => "[object Object]".to_string(),
    }
}

fn js_join_text(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        _ => "[object Object]".to_string(),
    }
}

fn is_sandbox_unavailable(text: &str) -> bool {
    matched(
        r"(?s)Sandbox required but unavailable: .+?\.? Set sandbox\.failIfUnavailable=false",
        text,
    )
}

fn is_sandbox_blocked(text: &str) -> bool {
    matched(
        r"(?m)^(?:apply-seccomp: (?:unshare\(|write /proc/self/(?:setgroups|uid_map|gid_map)\b)|bwrap: (?:Failed to make / slave|setting up uid map|No permissions to creat(?:e a new|ing new) namespace|Creating new namespace failed|pivot_root\b|loopback: Failed RTM_NEW(?:ADDR|LINK)|Can't mount proc on (?:/newroot)?/proc: (?:Operation not permitted|Permission denied|Invalid argument)))",
        text,
    )
}

fn is_payment_required(text: &str) -> bool {
    matched(r"\bAPI Error: 402\b", text)
}

fn is_not_logged_in(text: &str) -> bool {
    matched(r"(?iu)\bnot logged in\b\s*·\s*please run /login\b", text)
}

fn is_access_denied(text: &str) -> bool {
    matched(r"\bAPI Error: 403\b", text)
}

fn is_cloudflare_block(text: &str) -> bool {
    matched(
        r"(?iu)\b403\b[\s\S]*(?:attention required!? \| cloudflare|sorry, you have been blocked|cf-browser-verification|__cf_chl|cdn-cgi/challenge-platform)",
        text,
    )
}

fn is_interrupted_result(terminal_reason: Option<&str>, errors: &[String]) -> bool {
    matches!(terminal_reason, Some("aborted_streaming" | "aborted_tools"))
        || errors.iter().any(|error| {
            let lower = error.to_lowercase();
            lower.contains("interrupt") || lower.contains("abort")
        })
}

fn fast_mode_warning_code(reason: &str) -> &'static str {
    match reason {
        "extra_usage_disabled" => "needsCredits",
        "free" => "notOnPlan",
        "not_first_party" => "notFirstParty",
        "model_not_allowed" => "modelNotAllowed",
        "disabled_by_env" | "preference" => "turnedOff",
        "pending" | "sdk_opt_in_required" => "",
        _ => "unavailable",
    }
}

fn usage_limit_refusal_parts(message: &Value) -> Option<Option<f64>> {
    let api_error = message
        .get("api_error")
        .and_then(Value::as_str)
        .unwrap_or("");
    let info = message
        .get("api_error_params")
        .and_then(Value::as_object)
        .and_then(|params| params.get("rate_limit_info"))
        .and_then(Value::as_object);
    let status = info
        .and_then(|entry| entry.get("status"))
        .and_then(Value::as_str);
    if api_error != "usage_limit_reached" && status != Some("rejected") {
        return None;
    }
    let resets_at = info
        .and_then(|entry| entry.get("resetsAt"))
        .and_then(Value::as_f64)
        .and_then(|value| reset_seconds_value(Some(value)));
    Some(resets_at)
}

fn is_other_turn_result_value(message: &Value, message_ids: &[String]) -> bool {
    let taken = extract_taken_ids(message);
    if !taken.is_empty() {
        return !taken.iter().any(|id| message_ids.contains(id));
    }
    let origin_kind = message
        .get("origin")
        .and_then(Value::as_object)
        .and_then(|origin| origin.get("kind"))
        .and_then(Value::as_str);
    let no_turns = message.get("num_turns").and_then(Value::as_f64) == Some(0.0);
    let subtype = message.get("subtype").and_then(Value::as_str);
    let is_error = message.get("is_error") == Some(&Value::Bool(true));
    let has_result = message.get("result").is_some_and(json_truthy);
    origin_kind == Some("task-notification")
        && no_turns
        && subtype == Some("success")
        && !is_error
        && !has_result
}

fn larger_output_tokens_value(usage: &Value, other: &Value) -> Value {
    if !usage.is_object() {
        return Value::Null;
    }
    let Some(usage_record) = usage.as_object() else {
        return Value::Null;
    };
    let Some(other_record) = other.as_object() else {
        return usage.clone();
    };
    let Some(other_output) = other_record.get("output_tokens").and_then(Value::as_f64) else {
        return usage.clone();
    };
    let usage_output = usage_record.get("output_tokens").and_then(Value::as_f64);
    if usage_output.is_some_and(|value| value >= other_output) {
        usage.clone()
    } else {
        let mut merged = usage_record.clone();
        merged.insert(
            "output_tokens".to_string(),
            other_record
                .get("output_tokens")
                .cloned()
                .unwrap_or(Value::Null),
        );
        Value::Object(merged)
    }
}

fn pushed_windows_value(info: &Value) -> Value {
    let windows = match info.get("unifiedWindows") {
        Some(value) if value.is_object() => value.clone(),
        _ => match info.get("rateLimitType").and_then(Value::as_str) {
            Some(kind) => {
                let mut map = Map::new();
                map.insert(kind.to_string(), info.clone());
                Value::Object(map)
            }
            None => Value::Object(Map::new()),
        },
    };
    let primary = pushed_window_value(windows.get("five_hour"), 300.0);
    let secondary = pushed_window_value(windows.get("seven_day"), 10_080.0);
    if primary.is_null() && secondary.is_null() {
        Value::Null
    } else {
        let mut out = Map::new();
        if !primary.is_null() {
            out.insert("primary".to_string(), primary);
        }
        if !secondary.is_null() {
            out.insert("secondary".to_string(), secondary);
        }
        Value::Object(out)
    }
}

fn step_target_fields(name: &str, input: &Value, limit: f64) -> Map<String, Value> {
    let empty = Map::new();
    let record = input.as_object().unwrap_or(&empty);
    let text = |key: &str| -> Option<String> {
        let value = record.get(key)?.as_str()?;
        let result = js_slice_units(value, limit);
        if result.is_empty() {
            None
        } else {
            Some(result)
        }
    };
    let mut result = Map::new();
    if name == "Read"
        && let Some(value) = text("file_path")
    {
        result.insert("path".to_string(), Value::String(value));
    }
    if (name == "Grep" || name == "Glob")
        && let Some(value) = text("pattern")
    {
        result.insert("pattern".to_string(), Value::String(value));
    }
    if name == "WebSearch"
        && let Some(value) = text("query")
    {
        result.insert("query".to_string(), Value::String(value));
    }
    if name == "WebFetch"
        && let Some(value) = text("url")
    {
        result.insert("url".to_string(), Value::String(value));
    }
    result
}

fn read_input_text_value(params: &Value) -> String {
    let Some(record) = params.as_object() else {
        return String::new();
    };
    let Some(input) = record.get("input").and_then(Value::as_array) else {
        return String::new();
    };
    let texts: Vec<String> = input
        .iter()
        .filter_map(Value::as_object)
        .filter(|item| item.get("type").and_then(Value::as_str) == Some("text"))
        .filter_map(|item| item.get("text").and_then(Value::as_str).map(str::to_string))
        .collect();
    texts.join("\n")
}

fn flag_settings_plan(request: &Value) -> Result<Value, String> {
    let sources: Vec<String> = field_str_array(request, "sources").unwrap_or_default();
    let user_settings = request
        .get("userSettings")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let project_settings: Vec<Map<String, Value>> = request
        .get("projectSettings")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_object).cloned().collect())
        .unwrap_or_default();
    let process_environment = request
        .get("processEnvironment")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let own_skills: Vec<String> = field_str_array(request, "ownSkills").unwrap_or_default();
    let excluded_files: Vec<String> =
        field_str_array(request, "excludedInstructionFiles").unwrap_or_default();
    let alternative_variables: Vec<String> =
        field_str_array(request, "alternativeApiVariables").unwrap_or_default();
    let unfit_skills: Vec<String> = field_str_array(request, "unfitSkills").unwrap_or_default();
    let name_only_skills: Vec<String> =
        field_str_array(request, "nameOnlySkills").unwrap_or_default();
    let home = field_str(request, "home").unwrap_or("");
    let windows = field_bool(request, "windows").unwrap_or(false);
    let cwd = field_str(request, "cwd").unwrap_or("");
    let has_source = |name: &str| sources.iter().any(|source| source == name);
    let has_user = has_source("user");
    let has_project = has_source("project");
    let mut own_settings: Vec<Map<String, Value>> = Vec::new();
    if has_user {
        own_settings.push(user_settings.clone());
    }
    own_settings.extend(project_settings.iter().cloned());
    let mut env_files: Vec<&Map<String, Value>> = Vec::new();
    if has_user {
        env_files.push(&user_settings);
        for file in &project_settings {
            env_files.push(file);
        }
    } else {
        for file in &project_settings {
            env_files.push(file);
        }
        env_files.push(&user_settings);
    }
    let environment_value = |name: &str| -> Option<String> {
        let mut last: Option<String> = None;
        for file in &env_files {
            if let Some(env) = file.get("env").and_then(Value::as_object)
                && let Some(Value::String(text)) = env.get(name)
            {
                last = Some(text.clone());
            }
        }
        if last.is_some() {
            last
        } else {
            process_environment
                .get(name)
                .and_then(Value::as_str)
                .map(str::to_string)
        }
    };
    let environment_truthy =
        |name: &str| environment_value(name).is_some_and(|value| !value.is_empty());
    let first_party_api = alternative_variables
        .iter()
        .all(|name| !environment_truthy(name));
    let mut skill_overrides = Map::new();
    for (skills, value) in [(&unfit_skills, "off"), (&name_only_skills, "name-only")] {
        for skill in skills {
            if own_skills.iter().any(|known| known == skill) {
                continue;
            }
            let own_override = own_settings.iter().any(|file| {
                file.get("skillOverrides")
                    .and_then(Value::as_object)
                    .is_some_and(|record| record.contains_key(skill))
            });
            if own_override {
                continue;
            }
            skill_overrides.insert(skill.clone(), Value::String(value.to_string()));
        }
    }
    let own_attribution = own_settings
        .iter()
        .any(|file| file.contains_key("attribution") || file.contains_key("includeCoAuthoredBy"));
    let mut memory_excludes: Vec<Value> = Vec::new();
    if has_project {
        if !has_user {
            let user_folder = join_os_path(home, ".claude", windows);
            memory_excludes.push(Value::String(join_os_path(
                &user_folder,
                "CLAUDE.md",
                windows,
            )));
            let rules = join_os_path(&user_folder, "rules", windows);
            memory_excludes.push(Value::String(join_os_path(&rules, "**", windows)));
        }
        for file_name in &excluded_files {
            let joined = join_os_path(cwd, file_name, windows);
            let replaced: String = joined
                .chars()
                .map(|character| {
                    if matches!(
                        character,
                        '*' | '?' | '[' | ']' | '{' | '}' | '(' | ')' | '!'
                    ) {
                        '?'
                    } else {
                        character
                    }
                })
                .collect();
            memory_excludes.push(Value::String(replaced));
        }
    }
    let mut settings = Map::new();
    if !own_attribution {
        let mut attribution = Map::new();
        attribution.insert("commit".to_string(), Value::String(String::new()));
        attribution.insert("pr".to_string(), Value::String(String::new()));
        settings.insert("attribution".to_string(), Value::Object(attribution));
    }
    settings.insert("disableRemoteControl".to_string(), Value::Bool(true));
    settings.insert("switchModelsOnFlag".to_string(), Value::Bool(false));
    settings.insert("skillOverrides".to_string(), Value::Object(skill_overrides));
    let tool_search = environment_value("ENABLE_TOOL_SEARCH");
    if first_party_api && auto_tool_search(tool_search.as_deref()) {
        let mut env = Map::new();
        env.insert(
            "ENABLE_TOOL_SEARCH".to_string(),
            Value::String("true".to_string()),
        );
        settings.insert("env".to_string(), Value::Object(env));
    }
    if !memory_excludes.is_empty() {
        settings.insert(
            "claudeMdExcludes".to_string(),
            Value::Array(memory_excludes),
        );
    }
    let base_url = environment_value("ANTHROPIC_BASE_URL");
    let host = custom_api_host(base_url.as_deref());
    let mut out = Map::new();
    out.insert("settings".to_string(), Value::Object(settings));
    out.insert("firstPartyApi".to_string(), Value::Bool(first_party_api));
    out.insert(
        "customApiHost".to_string(),
        if host.is_empty() {
            Value::Null
        } else {
            Value::String(host)
        },
    );
    value_result(Value::Object(out))
}

fn list_models_plan(request: &Value) -> Result<Value, String> {
    let discovered = request
        .get("discovered")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let efforts = ["low", "medium", "high", "xhigh", "max"];
    let mut models: Vec<(String, Value)> = Vec::new();
    for model in &discovered {
        let Some(record) = model.as_object() else {
            continue;
        };
        let resolved = record
            .get("resolvedModel")
            .and_then(Value::as_str)
            .map(js_trim_text)
            .unwrap_or_default();
        let value_trim = js_trim_text(record.get("value").and_then(Value::as_str).unwrap_or(""));
        let id = if resolved.is_empty() {
            value_trim
        } else {
            resolved
        };
        if id.is_empty() || models.iter().any(|(known, _)| known == &id) {
            continue;
        }
        models.push((id, model.clone()));
    }
    let mut result = Vec::new();
    let mut effort_capabilities = Vec::new();
    let mut sdk_values = Vec::new();
    let mut listed = Vec::new();
    for (id, model) in models {
        let Some(record) = model.as_object() else {
            continue;
        };
        let mut supported: Vec<String> = Vec::new();
        if let Some(levels) = record
            .get("supportedEffortLevels")
            .and_then(Value::as_array)
        {
            for level in levels {
                if let Some(text) = level.as_str()
                    && efforts.contains(&text)
                    && !supported.iter().any(|known| known == text)
                {
                    supported.push(text.to_string());
                }
            }
        }
        if supported.is_empty() {
            supported.push("medium".to_string());
        }
        let default_effort = if supported.iter().any(|effort| effort == "high") {
            "high".to_string()
        } else {
            supported
                .first()
                .cloned()
                .unwrap_or_else(|| "medium".to_string())
        };
        let capability = if record.get("supportsEffort") == Some(&Value::Bool(false)) {
            Value::Null
        } else {
            let mut entry = Map::new();
            entry.insert(
                "supported".to_string(),
                Value::Array(supported.iter().cloned().map(Value::String).collect()),
            );
            entry.insert(
                "defaultEffort".to_string(),
                Value::String(default_effort.clone()),
            );
            Value::Object(entry)
        };
        effort_capabilities.push(Value::Array(vec![Value::String(id.clone()), capability]));
        let value_trim = js_trim_text(record.get("value").and_then(Value::as_str).unwrap_or(""));
        let sdk_value = if value_trim == "default" || value_trim.is_empty() {
            id.clone()
        } else {
            value_trim
        };
        sdk_values.push(Value::Array(vec![
            Value::String(id.clone()),
            Value::String(sdk_value),
        ]));
        listed.push(Value::String(id.clone()));
        let mut entry = Map::new();
        entry.insert("model".to_string(), Value::String(id));
        if let Some(display_name) = record.get("displayName") {
            entry.insert("displayName".to_string(), display_name.clone());
        }
        entry.insert(
            "defaultReasoningEffort".to_string(),
            Value::String(default_effort),
        );
        let supported_entries: Vec<Value> = supported
            .iter()
            .map(|effort| {
                let mut item = Map::new();
                item.insert("reasoningEffort".to_string(), Value::String(effort.clone()));
                Value::Object(item)
            })
            .collect();
        entry.insert(
            "supportedReasoningEfforts".to_string(),
            Value::Array(supported_entries),
        );
        if record.get("supportsFastMode").is_some_and(json_truthy) {
            let mut tier = Map::new();
            tier.insert("id".to_string(), Value::String("fast".to_string()));
            tier.insert("name".to_string(), Value::String("Fast".to_string()));
            entry.insert(
                "serviceTiers".to_string(),
                Value::Array(vec![Value::Object(tier)]),
            );
        }
        result.push(Value::Object(entry));
    }
    let mut out = Map::new();
    out.insert("models".to_string(), Value::Array(result));
    out.insert(
        "effortCapabilities".to_string(),
        Value::Array(effort_capabilities),
    );
    out.insert("sdkValues".to_string(), Value::Array(sdk_values));
    out.insert("listed".to_string(), Value::Array(listed));
    value_result(Value::Object(out))
}

fn tool_call_notification(request: &Value) -> Result<Value, String> {
    let thread_id = field_str(request, "threadId").unwrap_or("");
    let turn_id = field_str(request, "turnId").unwrap_or("");
    let id = field_str(request, "id").unwrap_or("");
    let name = field_str(request, "name").unwrap_or("");
    let completed = field_bool(request, "completed").unwrap_or(false);
    let input = request.get("input").cloned().unwrap_or(Value::Null);
    let input_record = input.as_object();
    let failure_is_null = matches!(request.get("failure"), None | Some(Value::Null));
    let failure_text = request.get("failure").and_then(Value::as_str);
    let failure_truthy = failure_text.is_some_and(|text| !text.is_empty());
    let output_text = request.get("output").and_then(Value::as_str);
    let output_truthy = output_text.is_some_and(|text| !text.is_empty());
    let identifier_limit = field_number(request, "identifierLimit").unwrap_or(0.0);
    let message_limit = field_number(request, "messageTextLimit").unwrap_or(0.0);
    let mut params = Map::new();
    params.insert("threadId".to_string(), Value::String(thread_id.to_string()));
    params.insert("turnId".to_string(), Value::String(turn_id.to_string()));
    if ["Read", "Write", "Edit", "MultiEdit"].contains(&name)
        && let Some(record) = input_record
        && let Some(Value::String(path)) = record.get("file_path")
    {
        params.insert(
            "filePaths".to_string(),
            Value::Array(vec![Value::String(path.clone())]),
        );
    }
    if completed
        && failure_is_null
        && ["Glob", "Grep", "LS"].contains(&name)
        && let Some(record) = input_record
    {
        let paths: Vec<Value> = record
            .get("path")
            .and_then(Value::as_str)
            .map(|path| vec![Value::String(path.to_string())])
            .unwrap_or_default();
        params.insert("folderPaths".to_string(), Value::Array(paths));
    }
    let mut item = Map::new();
    item.insert("id".to_string(), Value::String(id.to_string()));
    item.insert("type".to_string(), Value::String("toolCall".to_string()));
    item.insert("name".to_string(), Value::String(name.to_string()));
    let status = if completed {
        if failure_is_null {
            "completed"
        } else {
            "failed"
        }
    } else {
        "in_progress"
    };
    item.insert("status".to_string(), Value::String(status.to_string()));
    if completed
        && failure_truthy
        && let Some(text) = failure_text
    {
        item.insert(
            "error".to_string(),
            Value::String(text_ends_value(text, message_limit)),
        );
    }
    if completed
        && !failure_truthy
        && output_truthy
        && let Some(text) = output_text
    {
        item.insert(
            "output".to_string(),
            Value::String(text_ends_value(text, message_limit)),
        );
    }
    if name == "Skill"
        && let Some(record) = input_record
        && let Some(Value::String(skill)) = record.get("skill")
    {
        item.insert(
            "skill".to_string(),
            Value::String(js_slice_units(skill, identifier_limit)),
        );
    }
    if !completed
        && ["Bash", "Task", "Agent"].contains(&name)
        && let Some(record) = input_record
        && let Some(Value::String(description)) = record.get("description")
    {
        item.insert(
            "description".to_string(),
            Value::String(js_slice_units(description, 120.0)),
        );
    }
    if !completed {
        for (key, value) in step_target_fields(name, &input, identifier_limit) {
            item.insert(key, value);
        }
    }
    if name == "Bash"
        && let Some(record) = input_record
        && let Some(Value::String(command)) = record.get("command")
    {
        item.insert(
            "command".to_string(),
            Value::String(js_slice_units(command, message_limit)),
        );
    }
    let bridged = name == "mcp__openbot__tool_call"
        && input_record.is_some_and(|record| {
            record.get("name").and_then(Value::as_str) == Some("openbot.send_message")
        });
    let message_value = if name == "mcp__openbot__send_message" {
        Some(&input)
    } else if bridged {
        input_record.and_then(|record| record.get("arguments"))
    } else {
        None
    };
    if let Some(recipients) = message_value
        .and_then(Value::as_object)
        .and_then(|record| record.get("recipientAgentIds"))
        && recipients.is_array()
    {
        let mut recipient = Map::new();
        recipient.insert("recipientAgentIds".to_string(), recipients.clone());
        let arguments = if bridged {
            let mut bridged_arguments = Map::new();
            bridged_arguments.insert(
                "name".to_string(),
                Value::String("openbot.send_message".to_string()),
            );
            bridged_arguments.insert("arguments".to_string(), Value::Object(recipient));
            Value::Object(bridged_arguments)
        } else {
            Value::Object(recipient)
        };
        item.insert("arguments".to_string(), arguments);
    }
    params.insert("item".to_string(), Value::Object(item));
    let mut out = Map::new();
    out.insert(
        "method".to_string(),
        Value::String(
            if completed {
                "item/completed"
            } else {
                "item/started"
            }
            .to_string(),
        ),
    );
    out.insert("params".to_string(), Value::Object(params));
    value_result(Value::Object(out))
}

fn user_input_questions(request: &Value) -> Result<Value, String> {
    let raw = request
        .get("input")
        .and_then(Value::as_object)
        .and_then(|record| record.get("questions"))
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_object)
                .cloned()
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let mut questions = Vec::new();
    for (index, question) in raw.iter().enumerate() {
        let mut entry = Map::new();
        entry.insert("id".to_string(), Value::String(format!("question-{index}")));
        let header = question
            .get("header")
            .and_then(Value::as_str)
            .unwrap_or("Question");
        entry.insert("header".to_string(), Value::String(header.to_string()));
        let prompt = question
            .get("question")
            .and_then(Value::as_str)
            .unwrap_or("Claude needs more information.");
        entry.insert("question".to_string(), Value::String(prompt.to_string()));
        if let Some(options) = question.get("options").filter(|value| value.is_array()) {
            entry.insert("options".to_string(), options.clone());
        }
        if question.get("multiSelect") == Some(&Value::Bool(true)) {
            entry.insert("multiSelect".to_string(), Value::Bool(true));
        }
        questions.push(Value::Object(entry));
    }
    let mut out = Map::new();
    out.insert("questions".to_string(), Value::Array(questions));
    value_result(Value::Object(out))
}

fn user_input_result(request: &Value) -> Result<Value, String> {
    let questions = request
        .get("questions")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let result = request.get("result");
    let response_answers = result
        .and_then(Value::as_object)
        .and_then(|record| record.get("answers"))
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let note = result
        .and_then(Value::as_object)
        .and_then(|record| record.get("note"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let mut answers = Map::new();
    for question in &questions {
        let Some(record) = question.as_object() else {
            continue;
        };
        let id = record.get("id").and_then(Value::as_str).unwrap_or("");
        let prompt = record.get("question").and_then(Value::as_str).unwrap_or("");
        let entry = response_answers.get(id).and_then(Value::as_object);
        let values: Vec<&str> = entry
            .and_then(|entry_record| entry_record.get("answers"))
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let joined = values.join(", ");
        let answer = if joined.is_empty() {
            note.clone()
        } else {
            joined
        };
        answers.insert(prompt.to_string(), Value::String(answer));
    }
    let mut updated_input = Map::new();
    if let Some(questions) = request
        .get("input")
        .and_then(Value::as_object)
        .and_then(|record| record.get("questions"))
    {
        updated_input.insert("questions".to_string(), questions.clone());
    }
    updated_input.insert("answers".to_string(), Value::Object(answers));
    let mut out = Map::new();
    out.insert("behavior".to_string(), Value::String("allow".to_string()));
    out.insert("updatedInput".to_string(), Value::Object(updated_input));
    value_result(Value::Object(out))
}

fn plan_approval_decision(request: &Value) -> Result<Value, String> {
    let result = request.get("result");
    let question_id = field_str(request, "questionId").unwrap_or("question-0");
    let entry = result
        .and_then(Value::as_object)
        .and_then(|record| record.get("answers"))
        .and_then(Value::as_object)
        .and_then(|answers| answers.get(question_id));
    let chosen = entry
        .and_then(Value::as_object)
        .and_then(|record| record.get("answers"))
        .and_then(Value::as_array)
        .and_then(|items| items.iter().find_map(Value::as_str))
        .map(js_trim_text)
        .unwrap_or_default();
    let note = result
        .and_then(Value::as_object)
        .and_then(|record| record.get("note"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let approve = field_str(request, "approve").unwrap_or("");
    let stop = field_str(request, "stop").unwrap_or("");
    let mut out = Map::new();
    if chosen == approve {
        out.insert("action".to_string(), Value::String("allow".to_string()));
    } else if !chosen.is_empty() && chosen != stop {
        out.insert("action".to_string(), Value::String("changes".to_string()));
        out.insert(
            "message".to_string(),
            Value::String(format!("The user wants changes to the plan: {chosen}")),
        );
    } else {
        let plan_mode_off = field_str(request, "planModeOff").unwrap_or("");
        let plan_stopped = field_str(request, "planStopped").unwrap_or("");
        let plan_unanswered = field_str(request, "planUnanswered").unwrap_or("");
        let message = if !chosen.is_empty() {
            plan_stopped.to_string()
        } else if !note.is_empty() {
            format!("{plan_mode_off} {note}")
        } else {
            plan_unanswered.to_string()
        };
        out.insert("action".to_string(), Value::String("default".to_string()));
        out.insert("message".to_string(), Value::String(message));
    }
    value_result(Value::Object(out))
}

fn elicitation_result_value(request: &Value) -> Result<Value, String> {
    let result = request.get("result").cloned().unwrap_or(Value::Null);
    let action = result
        .as_object()
        .and_then(|record| record.get("action"))
        .and_then(Value::as_str);
    let mut out = Map::new();
    if action != Some("accept") {
        let action_value = if action == Some("decline") {
            "decline"
        } else {
            "cancel"
        };
        out.insert(
            "action".to_string(),
            Value::String(action_value.to_string()),
        );
        return value_result(Value::Object(out));
    }
    let answers = result
        .as_object()
        .and_then(|record| record.get("content"))
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut content = Map::new();
    for (id, value) in answers {
        let keep = matches!(value, Value::String(_) | Value::Number(_) | Value::Bool(_))
            || matches!(&value, Value::Array(items) if items.iter().all(Value::is_string));
        if keep {
            content.insert(id, value);
        }
    }
    out.insert("action".to_string(), Value::String("accept".to_string()));
    out.insert("content".to_string(), Value::Object(content));
    value_result(Value::Object(out))
}

fn write_approval_result(request: &Value) -> Result<Value, String> {
    let accepted = request
        .get("result")
        .and_then(Value::as_object)
        .and_then(|record| record.get("decision"))
        .and_then(Value::as_str)
        == Some("accept");
    let mut out = Map::new();
    if accepted {
        out.insert("behavior".to_string(), Value::String("allow".to_string()));
        let tool_input = request.get("toolInput").cloned().unwrap_or(Value::Null);
        out.insert("updatedInput".to_string(), tool_input);
    } else {
        out.insert("behavior".to_string(), Value::String("deny".to_string()));
        out.insert(
            "message".to_string(),
            Value::String("The user did not allow this write outside the workspace.".to_string()),
        );
    }
    value_result(Value::Object(out))
}

fn error_flags(request: &Value) -> Result<Value, String> {
    let text = field_str(request, "text").unwrap_or("");
    let mut out = Map::new();
    out.insert(
        "sandboxUnavailable".to_string(),
        Value::Bool(is_sandbox_unavailable(text)),
    );
    out.insert(
        "sandboxBlocked".to_string(),
        Value::Bool(is_sandbox_blocked(text)),
    );
    out.insert(
        "paymentRequired".to_string(),
        Value::Bool(is_payment_required(text)),
    );
    out.insert(
        "notLoggedIn".to_string(),
        Value::Bool(is_not_logged_in(text)),
    );
    out.insert(
        "accessDenied".to_string(),
        Value::Bool(is_access_denied(text)),
    );
    out.insert(
        "cloudflareBlock".to_string(),
        Value::Bool(is_cloudflare_block(text)),
    );
    value_result(Value::Object(out))
}

fn assistant_error_plan(request: &Value) -> Result<Value, String> {
    let message = request.get("message").cloned().unwrap_or(Value::Null);
    let text = field_str(request, "text").unwrap_or("");
    let usage_limit = request.get("usageLimit").filter(|value| value.is_object());
    let usage_limit_present = usage_limit.is_some();
    let spent_balance = field_bool(request, "spentBalance").unwrap_or(false);
    let plan_limit = field_bool(request, "planLimit").unwrap_or(false);
    let error_kind = message
        .as_object()
        .and_then(|record| record.get("error"))
        .and_then(Value::as_str);
    let mut set_usage_limit = false;
    let mut usage_limit_value = Value::Null;
    let mut balance_spent = false;
    if error_kind == Some("rate_limit") {
        let refusal = usage_limit_refusal_parts(&message);
        if spent_balance {
            set_usage_limit = true;
            usage_limit_value = Value::Null;
            balance_spent = true;
        } else if usage_limit_present || refusal.is_some() || plan_limit {
            let old_resets = usage_limit
                .and_then(Value::as_object)
                .and_then(|record| record.get("resetsAt"))
                .filter(|value| !value.is_null())
                .cloned();
            let refusal_resets = refusal.flatten().map(f64_value);
            let resets_at = refusal_resets.or(old_resets).unwrap_or(Value::Null);
            let text_value = if text.is_empty() {
                Value::Null
            } else {
                Value::String(text.to_string())
            };
            let mut limit = Map::new();
            limit.insert("resetsAt".to_string(), resets_at);
            limit.insert("text".to_string(), text_value);
            set_usage_limit = true;
            usage_limit_value = Value::Object(limit);
        }
    }
    let mut authentication_failed = false;
    let mut access_denied = false;
    let mut auth_warning = false;
    if error_kind == Some("authentication_failed") {
        authentication_failed = true;
        access_denied = is_access_denied(text);
        auth_warning = true;
    }
    let billing_failed = error_kind == Some("billing_error");
    let model_not_found = error_kind == Some("model_not_found");
    let return_early =
        error_kind.is_some_and(|kind| !kind.is_empty() && kind != "max_output_tokens");
    let mut out = Map::new();
    out.insert("setUsageLimit".to_string(), Value::Bool(set_usage_limit));
    out.insert("usageLimit".to_string(), usage_limit_value);
    out.insert("balanceSpent".to_string(), Value::Bool(balance_spent));
    out.insert(
        "authenticationFailed".to_string(),
        Value::Bool(authentication_failed),
    );
    out.insert("accessDenied".to_string(), Value::Bool(access_denied));
    out.insert("billingFailed".to_string(), Value::Bool(billing_failed));
    out.insert("modelNotFound".to_string(), Value::Bool(model_not_found));
    out.insert("authWarning".to_string(), Value::Bool(auth_warning));
    out.insert("returnEarly".to_string(), Value::Bool(return_early));
    value_result(Value::Object(out))
}

fn assistant_snapshot(request: &Value) -> Result<Value, String> {
    let message = request.get("message").cloned().unwrap_or(Value::Null);
    let content: Vec<Map<String, Value>> = message
        .as_object()
        .and_then(|record| record.get("content"))
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_object).cloned().collect())
        .unwrap_or_default();
    let mut block_indices = Vec::new();
    let mut before_indices = Vec::new();
    let mut follows = false;
    for (index, block) in content.iter().enumerate() {
        let kind = block.get("type").and_then(Value::as_str);
        if kind == Some("thinking") {
            block_indices.push(index);
        } else if kind == Some("text") && block.get("text").is_some_and(Value::is_string) {
            if block_indices.is_empty() {
                before_indices.push(index);
            } else {
                follows = true;
            }
        }
    }
    let blocks: Vec<String> = block_indices
        .iter()
        .map(|index| {
            content
                .get(*index)
                .and_then(|block| block.get("thinking"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        })
        .collect();
    let thinking = blocks
        .iter()
        .filter(|text| !text.is_empty())
        .cloned()
        .collect::<Vec<_>>()
        .join("\n");
    let before = if !thinking.is_empty() && !before_indices.is_empty() {
        let joined = before_indices
            .iter()
            .map(|index| {
                content
                    .get(*index)
                    .and_then(|block| block.get("text"))
                    .and_then(Value::as_str)
                    .unwrap_or("")
            })
            .collect::<Vec<_>>()
            .join("\n");
        if follows {
            format!("{joined}\n")
        } else {
            joined
        }
    } else {
        String::new()
    };
    let mut tool_calls = Vec::new();
    for block in &content {
        if block.get("type").and_then(Value::as_str) != Some("tool_use") {
            continue;
        }
        let id = block.get("id").and_then(Value::as_str).unwrap_or("");
        let name = block.get("name").and_then(Value::as_str).unwrap_or("");
        if id.is_empty() || name.is_empty() {
            continue;
        }
        let mut call = Map::new();
        call.insert("id".to_string(), Value::String(id.to_string()));
        call.insert("name".to_string(), Value::String(name.to_string()));
        if let Some(input) = block.get("input") {
            call.insert("input".to_string(), input.clone());
        }
        tool_calls.push(Value::Object(call));
    }
    let mut out = Map::new();
    out.insert(
        "blocks".to_string(),
        Value::Array(blocks.into_iter().map(Value::String).collect()),
    );
    out.insert("before".to_string(), Value::String(before));
    out.insert("toolCalls".to_string(), Value::Array(tool_calls));
    value_result(Value::Object(out))
}

fn result_plan(request: &Value) -> Result<Value, String> {
    let message = request.get("message").cloned().unwrap_or(Value::Null);
    let msg = message.as_object();
    let runtime = request.get("runtime").and_then(Value::as_object);
    let rt = |key: &str| runtime.and_then(|record| record.get(key));
    let subtype = msg
        .and_then(|record| record.get("subtype"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let subtype_success = subtype == "success";
    let is_error_true = msg.and_then(|record| record.get("is_error")) == Some(&Value::Bool(true));
    let active_turn = rt("activeTurn").is_some_and(json_truthy);
    let applied_fast = rt("appliedFastMode").is_some_and(json_truthy);
    let fast_reason = if applied_fast {
        msg.and_then(|record| record.get("fast_mode_disabled_reason"))
            .filter(|value| value.is_string())
            .and_then(Value::as_str)
            .map(str::to_string)
    } else {
        None
    };
    let old_fast_reason = rt("fastModeDisabledReason")
        .and_then(Value::as_str)
        .map(str::to_string);
    let mut log_fast_mode = false;
    let mut emit_fast_mode_warning = false;
    let next_fast_reason = match &fast_reason {
        None => None,
        Some(reason) if reason.is_empty() => Some(String::new()),
        Some(reason) => {
            if Some(reason) != old_fast_reason.as_ref() {
                log_fast_mode = true;
                let warning = fast_mode_warning_code(reason);
                if !warning.is_empty() && active_turn {
                    emit_fast_mode_warning = true;
                    Some(reason.clone())
                } else {
                    old_fast_reason.clone()
                }
            } else {
                Some(reason.clone())
            }
        }
    };
    let old_cost = rt("usageCost").and_then(Value::as_f64).unwrap_or(0.0);
    let cost_value = msg.and_then(|record| record.get("total_cost_usd"));
    let cost_number = match cost_value {
        Some(Value::Number(number)) => number.as_f64(),
        _ => None,
    };
    let cost_coerced = match cost_value {
        None | Some(Value::Null) => 0.0,
        Some(Value::Number(number)) => number.as_f64().unwrap_or(f64::NAN),
        Some(_) => f64::NAN,
    };
    let reset_counter = subtype_success && cost_value.is_some() && cost_coerced < old_cost;
    let usage_cost = if subtype_success {
        cost_number.unwrap_or(old_cost)
    } else if cost_coerced > old_cost {
        cost_number.unwrap_or(old_cost)
    } else {
        old_cost
    };
    let emit_usage = active_turn
        && msg
            .and_then(|record| record.get("modelUsage"))
            .is_some_and(json_truthy);
    let fallback_value = if subtype_success {
        msg.and_then(|record| record.get("result"))
    } else {
        None
    };
    let fallback_truthy = fallback_value.is_some_and(json_truthy);
    let fallback_text = fallback_value.and_then(Value::as_str).map(str::to_string);
    let fallback_template = if subtype_success {
        js_template_string(fallback_value)
    } else {
        String::new()
    };
    let errors: Vec<String> = msg
        .and_then(|record| record.get("errors"))
        .and_then(Value::as_array)
        .map(|items| items.iter().map(js_join_text).collect())
        .unwrap_or_default();
    let errors_joined = errors.join("\n");
    let interrupted = is_interrupted_result(
        msg.and_then(|record| record.get("terminal_reason"))
            .and_then(Value::as_str),
        &errors,
    );
    let turn = request.get("turn").and_then(Value::as_object);
    let turn_flag = |key: &str| turn.is_some_and(|record| record.get(key).is_some_and(json_truthy));
    let prompt_present = turn_flag("promptPresent");
    let prompt_uuid = turn
        .and_then(|record| record.get("promptUuid"))
        .and_then(Value::as_str);
    let message_ids: Vec<String> = turn
        .and_then(|record| record.get("messageIds"))
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let taken_ids = extract_taken_ids(&message);
    let other_turn =
        prompt_present && !interrupted && is_other_turn_result_value(&message, &message_ids);
    let clears_conversation = turn.is_some()
        && subtype_success
        && msg
            .and_then(|record| record.get("local_command"))
            .and_then(Value::as_str)
            == Some("clear")
        && prompt_present
        && msg
            .and_then(|record| record.get("user_message_uuid"))
            .and_then(Value::as_str)
            == prompt_uuid;
    let untaken_count = turn
        .and_then(|record| record.get("untakenSteerIdsCount"))
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let stop_requested = turn_flag("stopRequested");
    let unprompted = turn_flag("unprompted");
    let abort_steers = turn.is_some() && interrupted && !stop_requested && untaken_count > 0.0;
    let clear_unread_steers = stop_requested || (!unprompted && taken_ids.is_empty());
    let api_error = subtype_success && is_error_true;
    let status_value = msg.and_then(|record| record.get("api_error_status"));
    let limit_error = api_error
        && (matches!(status_value, None | Some(Value::Null))
            || status_value.and_then(Value::as_f64) == Some(429.0));
    let old_usage_limit = turn
        .and_then(|record| record.get("usageLimit"))
        .filter(|value| value.is_object())
        .and_then(Value::as_object)
        .cloned();
    let usage_limit_text_nullish = matches!(
        old_usage_limit.as_ref().and_then(|limit| limit.get("text")),
        None | Some(Value::Null)
    );
    let held = if unprompted {
        rt("subagentLimit")
            .filter(|value| value.is_object())
            .and_then(Value::as_object)
            .cloned()
    } else {
        None
    };
    let held_resets = match held.as_ref().and_then(|record| record.get("resetsAt")) {
        Some(Value::Number(number)) => number.as_f64().unwrap_or(f64::INFINITY),
        Some(Value::Null) | None => f64::INFINITY,
        _ => f64::NAN,
    };
    let now_ms = rt("nowMs").and_then(Value::as_f64).unwrap_or(0.0);
    let expiry_ok = held_resets * 1_000.0 > now_ms;
    let has_text = turn_flag("hasText");
    let ran_tools = turn_flag("ranTools");
    let balance_spent = turn_flag("balanceSpent");
    let billing_failed = turn_flag("billingFailed");
    let authentication_failed = turn_flag("authenticationFailed");
    let subagent_limit = if held.is_some()
        && expiry_ok
        && usage_limit_text_nullish
        && !has_text
        && !fallback_truthy
        && !ran_tools
        && !balance_spent
        && !billing_failed
        && !authentication_failed
        && subtype_success
        && (!api_error || limit_error)
    {
        held.clone()
    } else {
        None
    };
    let limit: Option<Value> = if let Some(subagent) = &subagent_limit {
        let text = subagent.get("text").cloned().unwrap_or(Value::Null);
        let sub_resets = subagent
            .get("resetsAt")
            .filter(|value| !value.is_null())
            .cloned();
        let old_resets = old_usage_limit
            .as_ref()
            .and_then(|limit| limit.get("resetsAt"))
            .filter(|value| !value.is_null())
            .cloned();
        let resets_at = sub_resets.or(old_resets).unwrap_or(Value::Null);
        let mut limit_map = Map::new();
        limit_map.insert("resetsAt".to_string(), resets_at);
        limit_map.insert("text".to_string(), text);
        Some(Value::Object(limit_map))
    } else {
        old_usage_limit.clone().map(Value::Object)
    };
    let limit_text_value = limit
        .as_ref()
        .and_then(Value::as_object)
        .and_then(|entry| entry.get("text"));
    let limit_text_non_null = !matches!(limit_text_value, Some(Value::Null));
    let limit_text = match limit_text_value {
        Some(Value::String(text)) => Some(text.clone()),
        _ => None,
    };
    let limit_candidate = limit.is_some() && !interrupted && (limit_text_non_null || limit_error);
    let limit_check_text = match &limit_text {
        Some(text) => text.clone(),
        None => format!("{errors_joined}\n{fallback_template}"),
    };
    let limit_resets_at = limit
        .as_ref()
        .and_then(Value::as_object)
        .and_then(|entry| entry.get("resetsAt"))
        .cloned()
        .unwrap_or(Value::Null);
    let advisor_errors: Vec<String> = msg
        .and_then(|record| record.get("errors"))
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let ended_on_advisor = !interrupted && ended_on_advisor(subtype, &advisor_errors);
    let status = if interrupted {
        "interrupted"
    } else if (subtype_success && !api_error) || ended_on_advisor {
        "completed"
    } else {
        "failed"
    };
    let complete_error = if ended_on_advisor {
        Value::Null
    } else if !errors.is_empty() {
        Value::String(errors_joined.clone())
    } else if api_error {
        fallback_value.cloned().unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    let mut out = Map::new();
    out.insert(
        "fastModeReason".to_string(),
        fast_reason.map_or(Value::Null, Value::String),
    );
    out.insert("logFastMode".to_string(), Value::Bool(log_fast_mode));
    out.insert(
        "emitFastModeWarning".to_string(),
        Value::Bool(emit_fast_mode_warning),
    );
    out.insert(
        "nextFastModeDisabledReason".to_string(),
        next_fast_reason.map_or(Value::Null, Value::String),
    );
    out.insert("resetCounter".to_string(), Value::Bool(reset_counter));
    out.insert("usageCost".to_string(), f64_value(usage_cost));
    out.insert("emitUsage".to_string(), Value::Bool(emit_usage));
    out.insert("consumeUsage".to_string(), Value::Bool(emit_usage));
    out.insert(
        "takenIds".to_string(),
        Value::Array(taken_ids.into_iter().map(Value::String).collect()),
    );
    out.insert("otherTurn".to_string(), Value::Bool(other_turn));
    out.insert(
        "clearsConversation".to_string(),
        Value::Bool(clears_conversation),
    );
    out.insert("abortSteers".to_string(), Value::Bool(abort_steers));
    out.insert(
        "clearUnreadSteers".to_string(),
        Value::Bool(clear_unread_steers),
    );
    out.insert("settleToolCalls".to_string(), Value::Bool(turn.is_some()));
    out.insert(
        "clearSubagentLimit".to_string(),
        Value::Bool(turn.is_some() && unprompted),
    );
    out.insert("apiError".to_string(), Value::Bool(api_error));
    out.insert("limitCandidate".to_string(), Value::Bool(limit_candidate));
    out.insert(
        "limitCheckText".to_string(),
        Value::String(limit_check_text),
    );
    out.insert(
        "limitText".to_string(),
        limit_text.map_or(Value::Null, Value::String),
    );
    out.insert("limitResetsAt".to_string(), limit_resets_at);
    out.insert("errorsJoined".to_string(), Value::String(errors_joined));
    out.insert(
        "fallbackText".to_string(),
        fallback_text.map_or(Value::Null, Value::String),
    );
    out.insert("fallbackTruthy".to_string(), Value::Bool(fallback_truthy));
    out.insert("endedOnAdvisor".to_string(), Value::Bool(ended_on_advisor));
    out.insert("status".to_string(), Value::String(status.to_string()));
    out.insert("completeError".to_string(), complete_error);
    value_result(Value::Object(out))
}

fn complete_turn_plan(request: &Value) -> Result<Value, String> {
    let status = field_str(request, "status").unwrap_or("");
    let runtime_compacting = field_bool(request, "runtimeCompacting").unwrap_or(false);
    let compaction_failed = runtime_compacting && status != "completed";
    let turn = request.get("turn").and_then(Value::as_object);
    let turn_flag = |key: &str| turn.is_some_and(|record| record.get(key).is_some_and(json_truthy));
    let turn_id = turn
        .and_then(|record| record.get("id"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let refused_prompt = turn
        .and_then(|record| record.get("refusedPrompt"))
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let ran_tools = turn_flag("ranTools");
    let refused_turn = if status == "failed" && refused_prompt.is_some() && !ran_tools {
        let mut entry = Map::new();
        entry.insert("turnId".to_string(), Value::String(turn_id.to_string()));
        entry.insert(
            "promptUuid".to_string(),
            Value::String(refused_prompt.clone().unwrap_or_default()),
        );
        Value::Object(entry)
    } else {
        Value::Null
    };
    let error_present = field_bool(request, "errorPresent").unwrap_or(false);
    let error = if status == "failed" && error_present {
        let error_text = field_str(request, "errorText").unwrap_or("");
        let process_exited = request
            .get("errorClasses")
            .and_then(Value::as_array)
            .is_some_and(|items| {
                items.iter().any(|item| {
                    matches!(
                        item.as_str(),
                        Some("process_exited_nonzero" | "process_killed_by_signal")
                    )
                })
            });
        let blocked = is_cloudflare_block(error_text);
        let authentication_failed = turn_flag("authenticationFailed");
        let access_denied = turn_flag("accessDenied");
        let sign_in_failed = !blocked && (authentication_failed || is_not_logged_in(error_text));
        let billing_failed = turn_flag("billingFailed");
        let balance_spent = turn_flag("balanceSpent");
        let balance_diagnostic = field_bool(request, "balanceDiagnostic").unwrap_or(false);
        let billing = billing_failed || (balance_spent && balance_diagnostic);
        let api_key = field_bool(request, "apiKey").unwrap_or(false);
        let first_party = field_bool(request, "firstPartyApi").unwrap_or(false);
        let on_claude_account = field_bool(request, "onClaudeAccount").unwrap_or(false);
        let open_bot_key = field_bool(request, "openBotKey").unwrap_or(false);
        let custom_host = field_str(request, "customApiHost").filter(|value| !value.is_empty());
        let custom_billing = custom_host.is_some() && (billing || is_payment_required(error_text));
        let code = if custom_billing {
            String::new()
        } else {
            turn_error_code(
                error_text,
                api_key,
                !api_key && first_party && on_claude_account,
                open_bot_key,
                authentication_failed && !access_denied,
            )
            .to_string()
        };
        let model_not_found = turn_flag("modelNotFound");
        let stalled = turn_flag("stalled");
        let base_cause_code = if blocked {
            Some("provider_unavailable")
        } else if sign_in_failed {
            Some("authentication")
        } else if billing {
            Some("billing")
        } else if model_not_found {
            Some("model_not_found")
        } else if stalled {
            Some("stalled")
        } else {
            None
        };
        let retrying = turn_flag("retrying");
        let retry_attempts = turn
            .and_then(|record| record.get("retryAttempts"))
            .filter(|value| value.as_f64().is_some_and(|attempts| attempts > 0.0))
            .filter(|_| retrying)
            .cloned()
            .unwrap_or(Value::Null);
        let mut entry = Map::new();
        entry.insert("blocked".to_string(), Value::Bool(blocked));
        entry.insert("signInFailed".to_string(), Value::Bool(sign_in_failed));
        entry.insert("billing".to_string(), Value::Bool(billing));
        entry.insert(
            "errorKind".to_string(),
            Value::String(
                if custom_billing {
                    "customBilling"
                } else {
                    "code"
                }
                .to_string(),
            ),
        );
        entry.insert("code".to_string(), Value::String(code));
        entry.insert("processExited".to_string(), Value::Bool(process_exited));
        entry.insert(
            "baseCauseCode".to_string(),
            base_cause_code.map_or(Value::Null, |code| Value::String(code.to_string())),
        );
        entry.insert(
            "contentBlocked".to_string(),
            Value::Bool(refused_prompt.is_some()),
        );
        entry.insert("retryAttempts".to_string(), retry_attempts);
        Value::Object(entry)
    } else {
        Value::Null
    };
    let handled_command = status == "completed" && turn_flag("clearedConversation");
    let mut out = Map::new();
    out.insert(
        "compactionFailed".to_string(),
        Value::Bool(compaction_failed),
    );
    out.insert("refusedTurn".to_string(), refused_turn);
    out.insert("error".to_string(), error);
    out.insert("handledCommand".to_string(), Value::Bool(handled_command));
    value_result(Value::Object(out))
}

fn unread_steers_end(request: &Value) -> Result<Value, String> {
    let process_ends = field_bool(request, "processEnds").unwrap_or(false);
    let stop_requested = field_bool(request, "stopRequested").unwrap_or(false);
    let turn_id = field_str(request, "turnId").unwrap_or("");
    let entries = request
        .get("entries")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut unread_steers = Vec::new();
    let mut remove_ids = Vec::new();
    if process_ends && !stop_requested {
        for entry in &entries {
            let Some(record) = entry.as_object() else {
                continue;
            };
            if record.get("turnId").and_then(Value::as_str) != Some(turn_id) {
                continue;
            }
            if let Some(message_id) = record.get("messageId") {
                remove_ids.push(message_id.clone());
            }
            if let Some(delivery_id) = record.get("deliveryId").and_then(Value::as_str) {
                unread_steers.push(Value::String(delivery_id.to_string()));
            }
        }
    }
    let mut out = Map::new();
    out.insert("unreadSteers".to_string(), Value::Array(unread_steers));
    out.insert("removeIds".to_string(), Value::Array(remove_ids));
    value_result(Value::Object(out))
}

fn unread_steer_groups(request: &Value) -> Result<Value, String> {
    let unread = request
        .get("unread")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut order: Vec<String> = Vec::new();
    let mut groups: Vec<(String, Vec<Value>)> = Vec::new();
    for entry in &unread {
        let Some(record) = entry.as_object() else {
            continue;
        };
        let turn_id = record
            .get("turnId")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let delivery_id = record.get("deliveryId").cloned().unwrap_or(Value::Null);
        if let Some(position) = order.iter().position(|known| known == &turn_id) {
            groups[position].1.push(delivery_id);
        } else {
            order.push(turn_id.clone());
            groups.push((turn_id, vec![delivery_id]));
        }
    }
    let values: Vec<Value> = groups
        .into_iter()
        .map(|(turn_id, unread_steers)| {
            let mut group = Map::new();
            group.insert("turnId".to_string(), Value::String(turn_id));
            group.insert("unreadSteers".to_string(), Value::Array(unread_steers));
            Value::Object(group)
        })
        .collect();
    let mut out = Map::new();
    out.insert("groups".to_string(), Value::Array(values));
    value_result(Value::Object(out))
}

fn context_usage_params(request: &Value) -> Result<Value, String> {
    let used = request.get("used").and_then(Value::as_f64);
    let window = request.get("window").and_then(Value::as_f64);
    let (Some(used), Some(window)) = (used, window) else {
        return value_result(Value::Null);
    };
    if !used.is_finite() || used < 0.0 || !window.is_finite() || window <= 0.0 {
        return value_result(Value::Null);
    }
    let thread_id = field_str(request, "threadId").unwrap_or("");
    let mut last = Map::new();
    last.insert("totalTokens".to_string(), f64_value(used));
    let mut token_usage = Map::new();
    token_usage.insert("last".to_string(), Value::Object(last));
    token_usage.insert("modelContextWindow".to_string(), f64_value(window));
    token_usage.insert("estimated".to_string(), Value::Bool(true));
    if let Some(categories) = request.get("categories").filter(|value| json_truthy(value)) {
        token_usage.insert("categories".to_string(), categories.clone());
    }
    let mut params = Map::new();
    params.insert("threadId".to_string(), Value::String(thread_id.to_string()));
    params.insert("tokenUsage".to_string(), Value::Object(token_usage));
    value_result(Value::Object(params))
}

fn api_retry_plan(request: &Value) -> Result<Value, String> {
    let has_turn = field_bool(request, "hasTurn").unwrap_or(false);
    let message = request.get("message").cloned().unwrap_or(Value::Null);
    let message_record = message.as_object();
    let attempt = message_record
        .and_then(|record| record.get("attempt"))
        .filter(|value| value.is_number());
    let max_retries = message_record
        .and_then(|record| record.get("max_retries"))
        .filter(|value| value.is_number());
    let (Some(attempt), Some(max_retries)) = (attempt, max_retries) else {
        return value_result(Value::Null);
    };
    if !has_turn {
        return value_result(Value::Null);
    }
    let now = request.get("nowMs").and_then(Value::as_f64).unwrap_or(0.0);
    let retrying = field_bool(request, "retrying").unwrap_or(false);
    let existing_started = request
        .get("retryStartedAt")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let started_at = if retrying { existing_started } else { now };
    let delay = message_record
        .and_then(|record| record.get("retry_delay_ms"))
        .and_then(Value::as_f64)
        .map_or(0.0, |value| value.round().max(0.0));
    let next_attempt_at = now + delay;
    let unreachable = message_record.and_then(|record| record.get("error_status"))
        == Some(&Value::Null)
        && !message_record
            .and_then(|record| record.get("no_response"))
            .is_some_and(json_truthy);
    let detail_key = if unreachable {
        "status.provider.retryUnreachable"
    } else {
        "status.provider.retryServerError"
    };
    let mut wait = Map::new();
    wait.insert("attempt".to_string(), attempt.clone());
    wait.insert("maxAttempts".to_string(), max_retries.clone());
    wait.insert("nextAttemptAt".to_string(), f64_value(next_attempt_at));
    wait.insert("startedAt".to_string(), f64_value(started_at));
    let mut out = Map::new();
    out.insert(
        "detailKey".to_string(),
        Value::String(detail_key.to_string()),
    );
    out.insert("attempt".to_string(), attempt.clone());
    out.insert("maxAttempts".to_string(), max_retries.clone());
    out.insert("retryStartedAt".to_string(), f64_value(started_at));
    out.insert("retryAttempts".to_string(), attempt.clone());
    out.insert("wait".to_string(), Value::Object(wait));
    value_result(Value::Object(out))
}

fn rate_limit_event_plan(request: &Value) -> Result<Value, String> {
    let message = request.get("message").cloned().unwrap_or(Value::Null);
    let info = message
        .get("rate_limit_info")
        .filter(|value| value.is_object())
        .cloned();
    let Some(info) = info else {
        return value_result(Value::Null);
    };
    let has_active_turn = field_bool(request, "hasActiveTurn").unwrap_or(false);
    let rejected = info.get("status").and_then(Value::as_str) == Some("rejected");
    let set_usage_limit = has_active_turn && rejected;
    let resets_at = if set_usage_limit {
        info.get("resetsAt")
            .and_then(Value::as_f64)
            .and_then(|value| reset_seconds_value(Some(value)))
            .map_or(Value::Null, f64_value)
    } else {
        Value::Null
    };
    let windows = pushed_windows_value(&info);
    let mut out = Map::new();
    out.insert("setUsageLimit".to_string(), Value::Bool(set_usage_limit));
    out.insert("resetsAt".to_string(), resets_at);
    out.insert("windows".to_string(), windows);
    value_result(Value::Object(out))
}

fn stream_event_plan(request: &Value) -> Result<Value, String> {
    let message = request.get("message").cloned().unwrap_or(Value::Null);
    let event = message.get("event").and_then(Value::as_object);
    let mut out = Map::new();
    let action = match event
        .and_then(|record| record.get("type"))
        .and_then(Value::as_str)
    {
        Some("message_start") => {
            let stream_id = event
                .and_then(|record| record.get("message"))
                .and_then(Value::as_object)
                .and_then(|record| record.get("id"))
                .and_then(Value::as_str);
            out.insert(
                "streamId".to_string(),
                stream_id.map_or(Value::Null, |value| Value::String(value.to_string())),
            );
            "messageStart"
        }
        Some("message_delta") => {
            let request_usage = request.get("requestUsage").cloned().unwrap_or(Value::Null);
            let event_usage = event
                .and_then(|record| record.get("usage"))
                .cloned()
                .unwrap_or(Value::Null);
            let merged = larger_output_tokens_value(&request_usage, &event_usage);
            let stop_reason = event
                .and_then(|record| record.get("delta"))
                .and_then(Value::as_object)
                .and_then(|delta| delta.get("stop_reason"))
                .and_then(Value::as_str);
            out.insert("usage".to_string(), merged);
            out.insert(
                "stopReason".to_string(),
                stop_reason.map_or(Value::Null, |reason| Value::String(reason.to_string())),
            );
            "messageDelta"
        }
        Some("content_block_start") => {
            let block_type = event
                .and_then(|record| record.get("content_block"))
                .and_then(Value::as_object)
                .and_then(|block| block.get("type"))
                .and_then(Value::as_str);
            match block_type {
                Some("thinking") => "thinkingStart",
                Some("redacted_thinking") => "boundary",
                Some("tool_use" | "server_tool_use" | "mcp_tool_use") => "flush",
                _ => "ignore",
            }
        }
        Some("content_block_delta") => {
            let delta = event
                .and_then(|record| record.get("delta"))
                .and_then(Value::as_object);
            let delta_type = delta
                .and_then(|record| record.get("type"))
                .and_then(Value::as_str);
            match delta_type {
                Some("text_delta") => {
                    if let Some(text) = delta
                        .and_then(|record| record.get("text"))
                        .and_then(Value::as_str)
                    {
                        out.insert("text".to_string(), Value::String(text.to_string()));
                        "text"
                    } else {
                        "ignore"
                    }
                }
                Some("thinking_delta") => {
                    if let Some(text) = delta
                        .and_then(|record| record.get("thinking"))
                        .and_then(Value::as_str)
                    {
                        out.insert("text".to_string(), Value::String(text.to_string()));
                        "thinking"
                    } else {
                        "ignore"
                    }
                }
                _ => "ignore",
            }
        }
        _ => "ignore",
    };
    out.insert("action".to_string(), Value::String(action.to_string()));
    value_result(Value::Object(out))
}

fn begin_turn_plan(request: &Value) -> Result<Value, String> {
    let thread_id = field_str(request, "threadId").unwrap_or("");
    let turn_id = field_str(request, "turnId").unwrap_or("");
    let unprompted = field_bool(request, "unprompted").unwrap_or(false);
    let ended_turns = request
        .get("endedTaskTurns")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let has_null = ended_turns.iter().any(Value::is_null);
    let continues: Vec<String> = if unprompted && !has_null {
        ended_turns
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect()
    } else {
        Vec::new()
    };
    let ended_reports = request
        .get("endedTaskReports")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let task_reports = if continues.is_empty() {
        Vec::new()
    } else {
        ended_reports
    };
    let mut turn = Map::new();
    turn.insert("id".to_string(), Value::String(turn_id.to_string()));
    turn.insert(
        "status".to_string(),
        Value::String("inProgress".to_string()),
    );
    let mut params = Map::new();
    params.insert("threadId".to_string(), Value::String(thread_id.to_string()));
    params.insert("turn".to_string(), Value::Object(turn));
    if unprompted {
        params.insert("unprompted".to_string(), Value::Bool(true));
    }
    if !continues.is_empty() {
        params.insert(
            "continues".to_string(),
            Value::Array(continues.iter().cloned().map(Value::String).collect()),
        );
    }
    if !task_reports.is_empty() {
        params.insert("taskReports".to_string(), Value::Array(task_reports));
    }
    let mut out = Map::new();
    out.insert(
        "continues".to_string(),
        Value::Array(continues.into_iter().map(Value::String).collect()),
    );
    out.insert("params".to_string(), Value::Object(params));
    value_result(Value::Object(out))
}

fn steer_turn_message(request: &Value) -> Result<Value, String> {
    let params = request.get("params").cloned().unwrap_or(Value::Null);
    let waits = params
        .as_object()
        .and_then(|record| record.get("waitsForRunningTools"))
        == Some(&Value::Bool(true));
    let tool_calls = field_number(request, "toolCallsCount").unwrap_or(0.0);
    let person_requests = field_number(request, "personRequests").unwrap_or(0.0);
    let stops_running_tools = !waits && tool_calls > 0.0 && person_requests == 0.0;
    let content = read_input_text_value(&params);
    let mut message_body = Map::new();
    message_body.insert("role".to_string(), Value::String("user".to_string()));
    message_body.insert("content".to_string(), Value::String(content));
    let mut message = Map::new();
    message.insert("type".to_string(), Value::String("user".to_string()));
    message.insert("message".to_string(), Value::Object(message_body));
    message.insert("parent_tool_use_id".to_string(), Value::Null);
    message.insert(
        "uuid".to_string(),
        Value::String(field_str(request, "messageId").unwrap_or("").to_string()),
    );
    message.insert(
        "session_id".to_string(),
        Value::String(field_str(request, "threadId").unwrap_or("").to_string()),
    );
    if stops_running_tools {
        message.insert("priority".to_string(), Value::String("now".to_string()));
    }
    let mut out = Map::new();
    out.insert(
        "stopsRunningTools".to_string(),
        Value::Bool(stops_running_tools),
    );
    out.insert("message".to_string(), Value::Object(message));
    value_result(Value::Object(out))
}

fn start_thread_settings_plan(request: &Value) -> Result<Value, String> {
    let sign_in = request
        .get("signInSettings")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let open_bot = request
        .get("openBotSettings")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let node_options = request
        .get("nodeOptions")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty());
    let node_env = node_options.map(|value| {
        let mut env = Map::new();
        env.insert("NODE_OPTIONS".to_string(), Value::String(value.to_string()));
        env
    });
    let open_env_truthy = open_bot.get("env").is_some_and(json_truthy);
    let mut flag_settings = open_bot.clone();
    if let Some(env) = &node_env {
        flag_settings.insert("env".to_string(), Value::Object(env.clone()));
    }
    if open_env_truthy || node_env.is_some() {
        let mut merged_env = Map::new();
        if let Some(Value::Object(env)) = open_bot.get("env") {
            for (key, value) in env {
                merged_env.insert(key.clone(), value.clone());
            }
        }
        if let Some(env) = &node_env {
            for (key, value) in env {
                merged_env.insert(key.clone(), value.clone());
            }
        }
        flag_settings.insert("env".to_string(), Value::Object(merged_env));
    }
    let mut file_settings = Map::new();
    for (key, value) in &sign_in {
        file_settings.insert(key.clone(), value.clone());
    }
    for (key, value) in &open_bot {
        file_settings.insert(key.clone(), value.clone());
    }
    let mut file_env = Map::new();
    if let Some(Value::Object(env)) = sign_in.get("env") {
        for (key, value) in env {
            file_env.insert(key.clone(), value.clone());
        }
    }
    if let Some(Value::Object(env)) = open_bot.get("env") {
        for (key, value) in env {
            file_env.insert(key.clone(), value.clone());
        }
    }
    if let Some(env) = &node_env {
        for (key, value) in env {
            file_env.insert(key.clone(), value.clone());
        }
    }
    file_settings.insert("env".to_string(), Value::Object(file_env));
    if let Some(sandbox) = request.get("sandbox").filter(|value| json_truthy(value)) {
        file_settings.insert("sandbox".to_string(), sandbox.clone());
    }
    let mut out = Map::new();
    out.insert("flagSettings".to_string(), Value::Object(flag_settings));
    out.insert("fileSettings".to_string(), Value::Object(file_settings));
    value_result(Value::Object(out))
}

fn account_response(request: &Value) -> Result<Value, String> {
    let status = request.get("status").cloned().unwrap_or(Value::Null);
    let logged_in = status.get("loggedIn") == Some(&Value::Bool(true));
    let mut out = Map::new();
    if !logged_in {
        out.insert("account".to_string(), Value::Null);
        out.insert("requiresOpenaiAuth".to_string(), Value::Bool(false));
        return value_result(Value::Object(out));
    }
    let on_api_key = field_bool(request, "onApiKey").unwrap_or(false);
    let cli_api_key = field_bool(request, "cliApiKey").unwrap_or(false);
    let account_type = if on_api_key {
        "claude-api-key"
    } else if cli_api_key {
        "claude-cli-api-key"
    } else {
        "claude"
    };
    let mut account = Map::new();
    account.insert("type".to_string(), Value::String(account_type.to_string()));
    for (source, target) in [
        ("email", "email"),
        ("subscriptionType", "planType"),
        ("orgId", "organization"),
    ] {
        let value = status
            .get(source)
            .and_then(Value::as_str)
            .map_or(Value::Null, |text| Value::String(text.to_string()));
        account.insert(target.to_string(), value);
    }
    out.insert("account".to_string(), Value::Object(account));
    out.insert("requiresOpenaiAuth".to_string(), Value::Bool(false));
    value_result(Value::Object(out))
}

fn bills_own_api_key_gate(request: &Value) -> Result<Value, String> {
    let status = request.get("status").cloned().unwrap_or(Value::Null);
    let source_ok = matches!(
        status.get("apiKeySource").and_then(Value::as_str),
        Some("ANTHROPIC_API_KEY" | "apiKeyHelper")
    );
    if !source_ok {
        return bool_result(false);
    }
    match status.get("apiProvider") {
        None => {}
        Some(Value::String(provider)) if provider == "firstParty" => {}
        Some(_) => return bool_result(false),
    }
    let method_ok = matches!(
        status.get("authMethod").and_then(Value::as_str),
        Some("api_key" | "api_key_helper")
    );
    bool_result(method_ok)
}

fn turn_helper(request: &Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "flagSettingsPlan" => flag_settings_plan(request),
        "listModelsPlan" => list_models_plan(request),
        "toolCallNotification" => tool_call_notification(request),
        "userInputQuestions" => user_input_questions(request),
        "userInputResult" => user_input_result(request),
        "planApprovalDecision" => plan_approval_decision(request),
        "elicitationResult" => elicitation_result_value(request),
        "writeApprovalResult" => write_approval_result(request),
        "errorFlags" => error_flags(request),
        "unreadSteerGroups" => unread_steer_groups(request),
        "contextUsageParams" => context_usage_params(request),
        "beginTurnPlan" => begin_turn_plan(request),
        "steerTurnMessage" => steer_turn_message(request),
        "startThreadSettingsPlan" => start_thread_settings_plan(request),
        "accountResponse" => account_response(request),
        "billsOwnApiKeyGate" => bills_own_api_key_gate(request),
        "signedInEmail" => signed_in_email(request),
        "threadConfigKey" => ch2_op_thread_config_key(request),
        "lostBackgroundWork" => cl_op_lost_background_work(request),
        "lostBackgroundWorkNote" => cl_op_lost_background_work_note(request),
        "messageText" => cl_op_message_text(request),
        "dynamicContent" => cl_op_dynamic_content(request),
        "droppedClaudeMcpServers" => cl_op_dropped_claude_mcp_servers(request),
        "stateThreadConfig" => {
            let params = request.get("params").cloned().unwrap_or(Value::Null);
            let record = params.as_object();
            let cwd = field_str(request, "cwd").unwrap_or("").to_string();
            let string_list = |key: &str| -> Vec<String> {
                record
                    .and_then(|params_record| params_record.get(key))
                    .and_then(Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(|item| item.as_str().map(|text| text.to_string()))
                            .collect()
                    })
                    .unwrap_or_default()
            };
            let get_text = |key: &str| -> Option<String> {
                record
                    .and_then(|params_record| params_record.get(key))
                    .and_then(Value::as_str)
                    .map(|text| text.to_string())
            };
            let flag = |key: &str| -> bool {
                record.is_some_and(|params_record| {
                    params_record.get(key).and_then(Value::as_bool) == Some(true)
                })
            };
            let mut directories: Vec<String> = vec![cwd.clone()];
            for root in string_list("runtimeWorkspaceRoots") {
                if !directories.contains(&root) {
                    directories.push(root);
                }
            }
            let profile_generation = flag("profileGeneration");
            let output_schema = if profile_generation {
                record
                    .and_then(|params_record| params_record.get("outputSchema"))
                    .filter(|value| value.is_object())
                    .cloned()
                    .unwrap_or(Value::Null)
            } else {
                Value::Null
            };
            let mut rendered = Map::new();
            rendered.insert("cwd".to_string(), Value::String(cwd));
            if let Some(model) = get_text("model") {
                rendered.insert("model".to_string(), Value::String(model));
            }
            if let Some(effort) = get_text("effort") {
                rendered.insert("effort".to_string(), Value::String(effort));
            }
            rendered.insert(
                "developerInstructions".to_string(),
                Value::String(get_text("developerInstructions").unwrap_or_default()),
            );
            rendered.insert(
                "additionalDirectories".to_string(),
                Value::Array(directories.into_iter().map(Value::String).collect()),
            );
            let persist = match record {
                None => true,
                Some(params_record) => {
                    params_record.get("persistSession") != Some(&Value::Bool(false))
                }
            };
            rendered.insert("persistSession".to_string(), Value::Bool(persist));
            rendered.insert(
                "shortPromptCache".to_string(),
                Value::Bool(flag("shortPromptCache")),
            );
            rendered.insert(
                "profileGeneration".to_string(),
                Value::Bool(profile_generation),
            );
            rendered.insert("outputSchema".to_string(), output_schema);
            rendered.insert(
                "computerUse".to_string(),
                request
                    .get("computerUse")
                    .cloned()
                    .unwrap_or(Value::Bool(false)),
            );
            rendered.insert(
                "channelTools".to_string(),
                Value::Bool(flag("channelTools")),
            );
            rendered.insert(
                "workspaceOnly".to_string(),
                Value::Bool(flag("workspaceOnly")),
            );
            for key in ["excludedFolders", "writeAreas", "excludedInstructionFiles"] {
                rendered.insert(
                    key.to_string(),
                    Value::Array(string_list(key).into_iter().map(Value::String).collect()),
                );
            }
            rendered.insert(
                "agentId".to_string(),
                request.get("agentId").cloned().unwrap_or(Value::Null),
            );
            string_result(Value::Object(rendered).to_string())
        }
        "normalizeModel" => {
            let model = field_str(request, "model").ok_or_else(|| "invalidRequest".to_string())?;
            let default_model =
                field_str(request, "defaultModel").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(normalize_model(model, default_model))
        }
        "isUuid" => {
            let value = field_str(request, "value").ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(is_uuid(value))
        }
        "backgroundLine" => {
            let task_type =
                field_str(request, "taskType").ok_or_else(|| "invalidRequest".to_string())?;
            let description = field_opt_str(request, "description")
                .ok_or_else(|| "invalidRequest".to_string())?;
            let task_id =
                field_str(request, "taskId").ok_or_else(|| "invalidRequest".to_string())?;
            let label = description
                .filter(|value| !value.is_empty())
                .unwrap_or(task_id);
            let result = match task_type {
                "local_agent" => {
                    format!("- Subagent \"{label}\": resume it with SendMessage to '{task_id}'.")
                }
                "local_bash" => format!("- Background command \"{label}\" (task {task_id})."),
                _ => format!("- Background task \"{label}\" (task {task_id})."),
            };
            string_result(result)
        }
        "backgroundReport" => {
            let has_subagent =
                field_bool(request, "hasSubagent").ok_or_else(|| "invalidRequest".to_string())?;
            let status =
                field_str(request, "status").ok_or_else(|| "invalidRequest".to_string())?;
            let summary =
                field_str(request, "summary").ok_or_else(|| "invalidRequest".to_string())?;
            let output_file =
                field_opt_str(request, "outputFile").ok_or_else(|| "invalidRequest".to_string())?;
            if has_subagent {
                string_result(String::new())
            } else {
                let middle = if summary.is_empty() {
                    ".".to_string()
                } else {
                    format!(": {summary}")
                };
                let output = match output_file {
                    Some(path) => format!(" Its output is saved in {path}."),
                    None => String::new(),
                };
                string_result(format!("Background task {status}{middle}{output}"))
            }
        }
        "withoutGateway" => {
            let settings = request
                .get("settings")
                .and_then(Value::as_object)
                .cloned()
                .ok_or_else(|| "invalidRequest".to_string())?;
            let has_base_url =
                field_bool(request, "hasBaseUrl").ok_or_else(|| "invalidRequest".to_string())?;
            let replaced =
                field_str_array(request, "replaced").ok_or_else(|| "invalidRequest".to_string())?;
            let env_map = settings.get("env").and_then(Value::as_object).cloned();
            match env_map {
                None => string_result(Value::Object(settings).to_string()),
                Some(_) if !has_base_url => string_result(Value::Object(settings).to_string()),
                Some(env) => {
                    let kept: serde_json::Map<String, Value> = env
                        .into_iter()
                        .filter(|(name, _)| !replaced.iter().any(|candidate| candidate == name))
                        .collect();
                    let mut rest = settings;
                    rest.remove("env");
                    if !kept.is_empty() {
                        rest.insert("env".to_string(), Value::Object(kept));
                    }
                    string_result(Value::Object(rest).to_string())
                }
            }
        }
        "signInSettings" => {
            let parsed = request
                .get("parsed")
                .and_then(Value::as_object)
                .cloned()
                .ok_or_else(|| "invalidRequest".to_string())?;
            string_result(Value::Object(sign_in_settings(&parsed)).to_string())
        }
        "settingSources" => {
            let profile_generation = field_bool(request, "profileGeneration")
                .ok_or_else(|| "invalidRequest".to_string())?;
            let user_setup =
                field_bool(request, "userSetup").ok_or_else(|| "invalidRequest".to_string())?;
            let workspace_only =
                field_bool(request, "workspaceOnly").ok_or_else(|| "invalidRequest".to_string())?;
            let result: Vec<Value> = if profile_generation {
                Vec::new()
            } else if workspace_only {
                if user_setup {
                    vec![Value::String("user".to_string())]
                } else {
                    Vec::new()
                }
            } else if user_setup {
                vec![
                    Value::String("user".to_string()),
                    Value::String("project".to_string()),
                    Value::String("local".to_string()),
                ]
            } else {
                vec![
                    Value::String("project".to_string()),
                    Value::String("local".to_string()),
                ]
            };
            string_result(Value::Array(result).to_string())
        }
        _ => Err("invalidRequest".to_string()),
    }
}

const CONTEXT_BLOCK_STARTS: [&str; 12] = [
    "<openbot_saved_memories>",
    "<openbot_saved_memories_update>",
    "<openbot_section_teammates>",
    "<openbot_agent_instructions>",
    "<openbot_saved_logins>",
    "<openbot_agent_context>",
    "<openbot_turn_style>",
    "<openbot_reply_language>",
    "<openbot_steer>",
    "<openbot_background_wake>",
    "<openbot_session_reload>",
    "<openbot_stop>",
];

fn is_turn_context_block(text: &str) -> bool {
    CONTEXT_BLOCK_STARTS
        .iter()
        .any(|start| text.starts_with(&format!("{start}\n")))
}

fn message_text_of(message: &Value) -> String {
    if let Some(text) = message.get("content").and_then(Value::as_str) {
        return text.to_string();
    }
    let Some(content) = message.get("content").and_then(Value::as_array) else {
        return String::new();
    };
    let role = message.get("role").and_then(Value::as_str).unwrap_or("");
    let mut parts: Vec<String> = Vec::new();
    for block in content {
        let Some(record) = block.as_object() else {
            continue;
        };
        if record.get("type").and_then(Value::as_str) != Some("text") {
            continue;
        }
        let Some(text) = record.get("text").and_then(Value::as_str) else {
            continue;
        };
        if role == "user" && is_turn_context_block(text) {
            continue;
        }
        parts.push(text.to_string());
    }
    parts.join("\n")
}

fn is_no_response_placeholder(message: &Value) -> bool {
    let Some(record) = message.as_object() else {
        return false;
    };
    if record.get("model").and_then(Value::as_str) != Some("<synthetic>") {
        return false;
    }
    let Some(content) = record.get("content").and_then(Value::as_array) else {
        return false;
    };
    if content.len() != 1 {
        return false;
    }
    let Some(block) = content[0].as_object() else {
        return false;
    };
    block.get("type").and_then(Value::as_str) == Some("text")
        && block.get("text").and_then(Value::as_str) == Some("No response requested.")
}

fn message_tool_results(message: &Value) -> Vec<Value> {
    let mut results = Vec::new();
    let Some(content) = message.get("content").and_then(Value::as_array) else {
        return results;
    };
    for block in content {
        let Some(record) = block.as_object() else {
            continue;
        };
        if record.get("type").and_then(Value::as_str) != Some("tool_result") {
            continue;
        }
        let Some(id) = record.get("tool_use_id").and_then(Value::as_str) else {
            continue;
        };
        if id.is_empty() {
            continue;
        }
        let text = match record.get("content") {
            Some(Value::String(value)) => value.clone(),
            Some(Value::Array(parts)) => parts
                .iter()
                .filter_map(Value::as_object)
                .map(|part| part.get("text").and_then(Value::as_str).unwrap_or(""))
                .collect::<Vec<&str>>()
                .join("\n"),
            _ => String::new(),
        };
        results.push(json!({
            "id": id,
            "text": text,
            "isError": record.get("is_error").and_then(Value::as_bool) == Some(true),
        }));
    }
    results
}

fn non_empty_string(value: Option<&Value>) -> Option<String> {
    value
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
}

fn claude_usage_window(value: &Value, window_duration_mins: f64) -> Option<Value> {
    let record = value.as_object()?;
    let used = ["utilization", "percent"].iter().find_map(|key| {
        record
            .get(*key)
            .and_then(Value::as_f64)
            .filter(|number| number.is_finite())
    })?;
    let reset = non_empty_string(record.get("resets_at"))
        .or_else(|| non_empty_string(record.get("resetsAt")));
    let reset_ms = reset
        .and_then(|text| cd_parse_iso_ms(&text))
        .map(|ms| ms as f64);
    let mut out = Map::new();
    out.insert("usedPercent".to_string(), f64_value(used));
    out.insert(
        "windowDurationMins".to_string(),
        f64_value(window_duration_mins),
    );
    out.insert(
        "resetsAt".to_string(),
        reset_ms.map_or(Value::Null, |ms| f64_value(ms / 1_000.0)),
    );
    Some(Value::Object(out))
}

fn claude_blocking_window(candidates: &[Value], now_ms: f64) -> Value {
    let now = now_ms / 1_000.0;
    let present: Vec<Value> = candidates
        .iter()
        .filter(|value| json_truthy(value))
        .cloned()
        .collect();
    let running: Vec<Value> = present
        .iter()
        .filter(|window| match window.get("resetsAt") {
            Some(Value::Number(number)) => number.as_f64().is_some_and(|reset| reset > now),
            _ => false,
        })
        .cloned()
        .collect();
    let ordered = if running.is_empty() { present } else { running };
    let mut chosen: Option<Value> = None;
    for window in ordered {
        chosen = Some(match chosen {
            None => window,
            Some(current) => binding_window_pair(&current, &window),
        });
    }
    chosen.unwrap_or(Value::Null)
}

fn claude_weekly_keys(model: Option<&str>) -> Vec<String> {
    let name = model.unwrap_or("").to_lowercase();
    if name.contains("sonnet") {
        vec!["seven_day_sonnet".to_string(), "seven_day".to_string()]
    } else {
        vec!["seven_day".to_string()]
    }
}

fn claude_rate_limits(value: &Value, model: Option<&str>, now_ms: f64) -> Value {
    let empty = json!({ "rateLimits": Value::Null, "rateLimitsByLimitId": Value::Null });
    let Some(record) = value.as_object() else {
        return empty;
    };
    if record.get("rate_limits_available") != Some(&Value::Bool(true)) {
        return empty;
    }
    let Some(rate_limits) = record.get("rate_limits").and_then(Value::as_object) else {
        return empty;
    };
    let primary = rate_limits
        .get("five_hour")
        .and_then(|entry| claude_usage_window(entry, 300.0));
    let candidates: Vec<Value> = claude_weekly_keys(model)
        .into_iter()
        .map(|key| {
            rate_limits
                .get(&key)
                .and_then(|entry| claude_usage_window(entry, 10_080.0))
                .unwrap_or(Value::Null)
        })
        .collect();
    let secondary = claude_blocking_window(&candidates, now_ms);
    let secondary = if secondary.is_null() {
        None
    } else {
        Some(secondary)
    };
    if primary.is_none() && secondary.is_none() {
        return empty;
    }
    let mut limits = Map::new();
    limits.insert("limitId".to_string(), Value::String("claude".to_string()));
    limits.insert("primary".to_string(), primary.unwrap_or(Value::Null));
    limits.insert("secondary".to_string(), secondary.unwrap_or(Value::Null));
    let mut out = Map::new();
    out.insert("rateLimits".to_string(), Value::Object(limits));
    out.insert("rateLimitsByLimitId".to_string(), Value::Null);
    Value::Object(out)
}

fn claude_mcp_startup(rows: &Value, names: &[String]) -> Value {
    let Some(rows) = rows.as_array() else {
        return Value::Null;
    };
    let mut pending = 0i64;
    let mut failed: Vec<Value> = Vec::new();
    for row in rows {
        let name = row.get("name").and_then(Value::as_str).unwrap_or("");
        if name.is_empty() || !names.iter().any(|known| known == name) {
            continue;
        }
        let status = row.get("status").and_then(Value::as_str).unwrap_or("");
        if status == "pending" {
            pending += 1;
        } else if status == "failed" {
            let error = row.get("error").and_then(Value::as_str).unwrap_or("");
            let sign_in = openbot_provider_diagnostics::run(json!({
                "op": "classify",
                "message": error,
            }))
            .ok()
            .and_then(|value| value.get("signIn").and_then(Value::as_bool))
            .unwrap_or(false);
            if !sign_in {
                failed.push(Value::String(name.to_string()));
            }
        }
    }
    json!({ "pending": pending, "failed": failed })
}

fn untaken_run_id(id: &str, taken: &[String]) -> Option<String> {
    fn is_space(byte: u8) -> bool {
        matches!(byte, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
    }
    fn last_eight(id: &str) -> &str {
        let bytes = id.as_bytes();
        if bytes.len() >= 8 {
            &id[bytes.len() - 8..]
        } else {
            id
        }
    }
    fn head(id: &str) -> &str {
        let bytes = id.as_bytes();
        if bytes.len() > 8 {
            &id[..bytes.len() - 8]
        } else {
            ""
        }
    }
    fn parse_hex_tail(tail: &str) -> u32 {
        let bytes = tail.as_bytes();
        let mut pos = 0usize;
        while pos < bytes.len() && is_space(bytes[pos]) {
            pos += 1;
        }
        let mut negative = false;
        if matches!(bytes.get(pos), Some(b'+') | Some(b'-')) {
            negative = bytes[pos] == b'-';
            pos += 1;
        }
        let digits_start = pos;
        let mut value: i128 = 0;
        while pos < bytes.len() {
            let Some(digit) = (bytes[pos] as char).to_digit(16) else {
                break;
            };
            value = value * 16 + digit as i128;
            pos += 1;
        }
        if pos == digits_start {
            return 0;
        }
        let signed = if negative { -value } else { value };
        signed.rem_euclid(1 << 32) as u32
    }
    fn with_run(id: &str, run: u32) -> String {
        let tail = parse_hex_tail(last_eight(id));
        format!("{}{:08x}", head(id), tail ^ run)
    }
    for run_index in 0..=16u32 {
        let candidate = if run_index == 0 {
            id.to_string()
        } else {
            with_run(id, run_index)
        };
        if !taken.iter().any(|known| known == &candidate) {
            return Some(candidate);
        }
    }
    None
}

fn claude_prompt_uuid(requested: Option<&str>, prompt_ids: &[String]) -> Option<String> {
    let requested = requested.filter(|value| is_uuid(value));
    let run = requested.and_then(|value| untaken_run_id(value, prompt_ids));
    if let Some(run) = run
        && is_uuid(&run)
    {
        return Some(run);
    }
    None
}

fn helper_value(result: Result<Value, String>) -> Result<Value, String> {
    let wrapped = result?;
    Ok(wrapped.get("value").cloned().unwrap_or(Value::Null))
}

pub fn run(request: Value) -> Result<Value, String> {
    let op = request
        .get("op")
        .and_then(Value::as_str)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let value = match op {
        "messageText" => Value::String(message_text_of(
            request.get("message").unwrap_or(&Value::Null),
        )),
        "claudeRateLimits" => claude_rate_limits(
            request.get("value").unwrap_or(&Value::Null),
            request.get("model").and_then(Value::as_str),
            request.get("nowMs").and_then(Value::as_f64).unwrap_or(0.0),
        ),
        "claudeMcpStartup" => {
            let rows = request.get("rows").unwrap_or(&Value::Null);
            let names: Vec<String> = request
                .get("names")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            claude_mcp_startup(rows, &names)
        }
        "claudePromptUuid" => {
            let requested = request.get("requested").and_then(Value::as_str);
            let prompt_ids: Vec<String> = request
                .get("promptIds")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(str::to_string)
                        .collect()
                })
                .unwrap_or_default();
            claude_prompt_uuid(requested, &prompt_ids).map_or(Value::Null, Value::String)
        }
        "messageActionPlan" => message_action_plan(&request)?,
        "completeTurnAction" => complete_turn_action(&request)?,
        "startThreadOptions" => start_thread_options(&request)?,
        _ => helper_value(turn_helper(&request))?,
    };
    value_result(value)
}

fn is_integer_between(value: Option<&Value>, min: f64, max: f64) -> bool {
    value.and_then(Value::as_f64).is_some_and(|number| {
        number.is_finite() && number.fract() == 0.0 && number >= min && number <= max
    })
}

fn is_positive_safe_integer(value: Option<&Value>) -> bool {
    value.and_then(Value::as_f64).is_some_and(|number| {
        number.is_finite()
            && number.fract() == 0.0
            && number > 0.0
            && number <= 9_007_199_254_740_991.0
    })
}

fn is_turn_retry_wait_value(value: &Value) -> bool {
    let Some(record) = value.as_object() else {
        return false;
    };
    if !is_integer_between(record.get("attempt"), 1.0, 1_000.0)
        || !is_integer_between(record.get("maxAttempts"), 1.0, 1_000.0)
        || !is_positive_safe_integer(record.get("nextAttemptAt"))
        || !is_positive_safe_integer(record.get("startedAt"))
    {
        return false;
    }
    let started = record
        .get("startedAt")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let next = record
        .get("nextAttemptAt")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    started <= next
}

fn diag2_flag(text: &str, flag: &str) -> bool {
    openbot_provider_diagnostics::run(json!({
        "op": "classify2",
        "message": text,
    }))
    .ok()
    .and_then(|value| value.get(flag).and_then(Value::as_bool))
    .unwrap_or(false)
}

fn claude_cache_write_ttl_ms(message: &Value) -> Option<f64> {
    let written = message
        .get("usage")
        .and_then(Value::as_object)
        .and_then(|usage| usage.get("cache_creation"))
        .and_then(Value::as_object);
    let tokens = |key: &str| {
        written
            .and_then(|entry| entry.get(key))
            .and_then(Value::as_f64)
            .filter(|value| value.is_finite())
            .unwrap_or(0.0)
    };
    if tokens("ephemeral_5m_input_tokens") > 0.0 {
        Some(300_000.0)
    } else if tokens("ephemeral_1h_input_tokens") > 0.0 {
        Some(3_600_000.0)
    } else {
        None
    }
}

fn claude_reply_message_id(message: &Value) -> Option<String> {
    let message_type = message.get("type").and_then(Value::as_str).unwrap_or("");
    let inner = message.get("message").unwrap_or(&Value::Null);
    let placeholder = is_no_response_placeholder(inner);
    let message_id = inner.get("id").and_then(Value::as_str);
    let event_id = message
        .get("event")
        .and_then(Value::as_object)
        .filter(|event| event.get("type").and_then(Value::as_str) == Some("message_start"))
        .and_then(|event| event.get("message"))
        .and_then(|event_message| event_message.get("id"))
        .and_then(Value::as_str);
    if message_type == "assistant" {
        if placeholder {
            None
        } else {
            message_id.map(str::to_string)
        }
    } else if message_type == "stream_event" {
        event_id.map(str::to_string)
    } else {
        None
    }
}

fn parse_json_text(value: &Value) -> Value {
    value
        .as_str()
        .and_then(|text| serde_json::from_str::<Value>(text).ok())
        .unwrap_or(Value::Null)
}

fn task_origin_for(task_turns: &Value, task_id: &str) -> Option<Value> {
    let entries = task_turns.as_array()?;
    for entry in entries {
        if entry.get("taskId").and_then(Value::as_str) == Some(task_id) {
            return Some(entry.get("origin").cloned().unwrap_or(Value::Null));
        }
    }
    None
}

fn message_action_plan(request: &Value) -> Result<Value, String> {
    let message = request.get("message").cloned().unwrap_or(Value::Null);
    let runtime = request.get("runtime").cloned().unwrap_or(Value::Null);
    let now_ms = request.get("nowMs").and_then(Value::as_f64).unwrap_or(0.0);
    let msg = message.as_object().cloned().unwrap_or_default();
    let thread_id = runtime
        .get("id")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let active = runtime.get("activeTurn").filter(|value| value.is_object());
    let active_exists = active.is_some();
    let active_turn_id = active
        .and_then(|turn| turn.get("id"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let message_type = msg.get("type").and_then(Value::as_str).unwrap_or("");
    let parent_value = msg.get("parent_tool_use_id");
    let parent_truthy = parent_value.is_some_and(json_truthy);
    let parent_is_null = matches!(parent_value, Some(Value::Null));
    let inner_message = msg.get("message").cloned().unwrap_or(Value::Null);
    let subtype = msg.get("subtype").and_then(Value::as_str).unwrap_or("");
    let mut actions: Vec<Value> = Vec::new();
    if !parent_truthy {
        let taken = extract_taken_ids(&message);
        if !taken.is_empty() {
            actions.push(json!({ "kind": "deleteUnread", "ids": taken }));
        }
    }
    if message_type == "command_lifecycle" {
        if msg.get("state").and_then(Value::as_str) == Some("started")
            && let Some(command_uuid) = msg.get("command_uuid").and_then(Value::as_str)
        {
            actions.push(json!({ "kind": "deleteUnread", "ids": [command_uuid] }));
        }
        actions.push(json!({
            "kind": "promptLifecycle",
            "uuid": msg.get("command_uuid").cloned().unwrap_or(Value::Null),
            "state": msg.get("state").cloned().unwrap_or(Value::Null),
        }));
        actions.push(json!({ "kind": "stop" }));
        return Ok(json!({ "actions": actions }));
    }
    if active_exists
        && parent_is_null
        && (message_type == "stream_event" || message_type == "assistant")
    {
        actions.push(json!({ "kind": "turn", "fields": { "promptStarted": true } }));
    }
    if message_type == "assistant" {
        let id = inner_message.get("id").and_then(Value::as_str);
        let model = inner_message.get("model").and_then(Value::as_str);
        if runtime.get("resumedUsage") == Some(&Value::Bool(true))
            && let (Some(id), Some(model)) = (id, model)
            && inner_message.is_object()
        {
            let existing = runtime
                .get("requestUsage")
                .and_then(Value::as_object)
                .and_then(|usage| usage.get(id))
                .and_then(|entry| entry.get("usage"));
            let usage = larger_output_tokens_value(
                inner_message.get("usage").unwrap_or(&Value::Null),
                existing.unwrap_or(&Value::Null),
            );
            actions.push(json!({
                "kind": "requestUsageSet",
                "id": id,
                "model": model,
                "usage": usage,
            }));
        }
        if !parent_truthy && let Some(value) = claude_cache_write_ttl_ms(&inner_message) {
            actions.push(json!({ "kind": "cacheTtl", "value": value }));
        }
    }
    if message_type == "system" && subtype == "init" {
        actions.push(json!({ "kind": "reportFailedMcp" }));
    }
    if message_type == "system" && subtype == "status" {
        let status = if msg.get("status").and_then(Value::as_str) == Some("compacting") {
            "running"
        } else if msg.get("compact_result").and_then(Value::as_str) == Some("success") {
            "completed"
        } else if msg.get("compact_result").and_then(Value::as_str) == Some("failed") {
            "failed"
        } else {
            ""
        };
        if !status.is_empty() {
            actions.push(json!({ "kind": "compactionStatus", "status": status }));
        }
        actions.push(json!({ "kind": "stop" }));
        return Ok(json!({ "actions": actions }));
    }
    if message_type == "system" && subtype == "model_refusal_no_fallback" {
        if active_exists
            && let Some(uuid) = msg.get("refused_user_message_uuid").and_then(Value::as_str)
        {
            actions.push(json!({
                "kind": "turn",
                "fields": { "refusedPrompt": uuid },
            }));
        }
        actions.push(json!({ "kind": "stop" }));
        return Ok(json!({ "actions": actions }));
    }
    if message_type == "system" && subtype == "api_retry" {
        let retry_request = json!({
            "message": message,
            "hasTurn": active_exists,
            "nowMs": now_ms,
            "retrying": active.and_then(|turn| turn.get("retrying")).and_then(Value::as_bool).unwrap_or(false),
            "retryStartedAt": active.and_then(|turn| turn.get("retryStartedAt")).and_then(Value::as_f64).unwrap_or(0.0),
        });
        let plan = helper_value(api_retry_plan(&retry_request))?;
        if !active_exists || plan.is_null() {
            actions.push(json!({ "kind": "stop" }));
            return Ok(json!({ "actions": actions }));
        }
        actions.push(json!({
            "kind": "turn",
            "fields": {
                "retrying": true,
                "retryStartedAt": plan.get("retryStartedAt").cloned().unwrap_or(Value::Null),
                "retryAttempts": plan.get("retryAttempts").cloned().unwrap_or(Value::Null),
            },
        }));
        let wait = plan.get("wait").cloned().unwrap_or(Value::Null);
        let wait_value = if is_turn_retry_wait_value(&wait) {
            wait
        } else {
            Value::Null
        };
        actions.push(json!({
            "kind": "turnProgress",
            "detailKey": plan.get("detailKey").cloned().unwrap_or(Value::Null),
            "fields": {
                "provider": "Claude",
                "attempt": plan.get("attempt").cloned().unwrap_or(Value::Null),
                "maxAttempts": plan.get("maxAttempts").cloned().unwrap_or(Value::Null),
            },
            "wait": wait_value,
        }));
        actions.push(json!({ "kind": "stop" }));
        return Ok(json!({ "actions": actions }));
    }
    if (message_type == "stream_event" || message_type == "assistant")
        && !msg.get("error").is_some_and(json_truthy)
        && active_exists
        && active
            .and_then(|turn| turn.get("retrying"))
            .and_then(Value::as_bool)
            == Some(true)
    {
        actions.push(json!({
            "kind": "turn",
            "fields": { "retrying": false },
        }));
        actions.push(json!({
            "kind": "turnProgress",
            "detailKey": "status.provider.retryRecovered",
            "fields": { "provider": "Claude" },
            "wait": Value::Null,
        }));
    }
    if message_type == "system" && subtype == "background_tasks_changed" {
        let background = runtime.get("background").cloned().unwrap_or(Value::Null);
        let update_request = json!({
            "tasks": msg.get("tasks").cloned().unwrap_or(Value::Array(Vec::new())),
            "active": active_exists,
            "previous": background.get("roster").cloned().unwrap_or(Value::Array(Vec::new())),
            "count": background.get("count").cloned().unwrap_or(json!(0)),
            "unreported": background.get("unreported").cloned().unwrap_or(Value::Array(Vec::new())),
        });
        let update = parse_json_text(&helper_value(background_update(&update_request))?);
        actions.push(json!({
            "kind": "background",
            "count": update.get("count").cloned().unwrap_or(json!(0)),
            "roster": update.get("roster").cloned().unwrap_or(Value::Array(Vec::new())),
            "unreported": update.get("unreported").cloned().unwrap_or(Value::Array(Vec::new())),
            "notify": update.get("notify").cloned().unwrap_or(Value::Bool(false)),
            "transition": update.get("transition").cloned().unwrap_or(Value::String("none".to_string())),
        }));
        actions.push(json!({ "kind": "stop" }));
        return Ok(json!({ "actions": actions }));
    }
    if message_type == "system"
        && subtype.starts_with("task_")
        && let Some(task_id) = msg.get("task_id").and_then(Value::as_str)
    {
        let task_turns = runtime
            .get("taskTurns")
            .cloned()
            .unwrap_or(Value::Array(Vec::new()));
        if subtype == "task_started" {
            let parent_origin = msg
                .get("parent_task_id")
                .and_then(Value::as_str)
                .and_then(|parent_id| task_origin_for(&task_turns, parent_id));
            let owned = msg.get("owned_by_subagent") == Some(&Value::Bool(true));
            let parent_is_owned = matches!(parent_origin, Some(Value::Null));
            let parent_value = parent_origin.as_ref().and_then(Value::as_str);
            if owned || parent_is_owned {
                actions.push(json!({
                    "kind": "taskStarted",
                    "taskId": task_id,
                    "owned": true,
                    "value": Value::Null,
                }));
            } else {
                let value = match parent_value {
                    Some(value) => value.to_string(),
                    None => active_turn_id.clone(),
                };
                if !value.is_empty() {
                    actions.push(json!({
                        "kind": "taskStarted",
                        "taskId": task_id,
                        "owned": false,
                        "value": value,
                    }));
                }
            }
        } else if subtype == "task_notification" {
            let owner = task_origin_for(&task_turns, task_id);
            actions.push(json!({ "kind": "taskDelete", "taskId": task_id }));
            let owner_is_owned = matches!(owner, Some(Value::Null));
            if !owner_is_owned {
                actions.push(json!({
                    "kind": "noteEndedTask",
                    "taskId": task_id,
                    "origin": owner.unwrap_or(Value::Null),
                }));
            }
        }
    }
    if message_type == "system" && subtype.starts_with("task_") {
        actions.push(json!({ "kind": "foldTask" }));
        actions.push(json!({ "kind": "stop" }));
        return Ok(json!({ "actions": actions }));
    }
    if message_type == "conversation_reset" {
        actions.push(json!({ "kind": "resendTurnContext" }));
        if active_exists && msg.get("trigger").and_then(Value::as_str) == Some("clear") {
            let prompt_present = active
                .and_then(|turn| turn.get("promptPresent"))
                .and_then(Value::as_bool)
                == Some(true);
            let prompt_uuid = active
                .and_then(|turn| turn.get("promptUuid"))
                .and_then(Value::as_str);
            let message_uuid = msg.get("user_message_uuid").and_then(Value::as_str);
            if prompt_present && prompt_uuid.is_some() && prompt_uuid == message_uuid {
                actions.push(json!({
                    "kind": "turn",
                    "fields": { "clearedConversation": true },
                }));
            }
        }
        actions.push(json!({ "kind": "stop" }));
        return Ok(json!({ "actions": actions }));
    }
    if message_type == "system" && subtype == "compact_boundary" {
        actions.push(json!({
            "kind": "runtime",
            "fields": { "compacting": false },
        }));
        actions.push(json!({ "kind": "noteCompaction" }));
        actions.push(json!({
            "kind": "emit",
            "method": "openbot/context-compaction",
            "params": { "threadId": thread_id, "status": "completed" },
        }));
        actions.push(json!({ "kind": "stop" }));
        return Ok(json!({ "actions": actions }));
    }
    if let Some(context_usage) = msg.get("context_usage").and_then(Value::as_object)
        && !parent_truthy
    {
        actions.push(json!({
            "kind": "contextUsage",
            "used": context_usage.get("total_tokens").cloned().unwrap_or(Value::Null),
            "window": context_usage.get("raw_max_tokens").cloned().unwrap_or(Value::Null),
        }));
    }
    if message_type == "rate_limit_event" {
        let plan = helper_value(rate_limit_event_plan(&json!({
            "message": message,
            "hasActiveTurn": active_exists,
        })))?;
        if plan.is_null() {
            actions.push(json!({ "kind": "stop" }));
            return Ok(json!({ "actions": actions }));
        }
        if plan.get("setUsageLimit") == Some(&Value::Bool(true)) && active_exists {
            let old_text = active
                .and_then(|turn| turn.get("usageLimit"))
                .and_then(Value::as_object)
                .and_then(|limit| limit.get("text"))
                .cloned()
                .unwrap_or(Value::Null);
            let text_value = if old_text.is_null() {
                Value::Null
            } else {
                old_text
            };
            actions.push(json!({
                "kind": "turn",
                "fields": {
                    "usageLimit": {
                        "resetsAt": plan.get("resetsAt").cloned().unwrap_or(Value::Null),
                        "text": text_value,
                    },
                },
            }));
        }
        if let Some(windows) = plan.get("windows").filter(|value| json_truthy(value)) {
            let mut limits = Map::new();
            limits.insert("limitId".to_string(), Value::String("claude".to_string()));
            if let Some(record) = windows.as_object() {
                for (key, value) in record {
                    limits.insert(key.clone(), value.clone());
                }
            }
            actions.push(json!({
                "kind": "emit",
                "method": "account/rateLimits/updated",
                "params": { "rateLimits": Value::Object(limits) },
            }));
        }
        actions.push(json!({ "kind": "stop" }));
        return Ok(json!({ "actions": actions }));
    }
    let resume_reason_truthy = msg.get("resume_reason").is_some_and(json_truthy);
    let user_message_uuid = msg.get("user_message_uuid").and_then(Value::as_str);
    let next_turn_id_null = runtime.get("nextTurnId") == Some(&Value::Null);
    if (message_type == "stream_event" || message_type == "assistant")
        && !active_exists
        && parent_is_null
        && !resume_reason_truthy
        && user_message_uuid.is_some_and(is_uuid)
    {
        actions.push(json!({
            "kind": "runtime",
            "fields": { "nextTurnId": user_message_uuid },
        }));
    } else if !active_exists
        && next_turn_id_null
        && parent_is_null
        && !resume_reason_truthy
        && let Some(session_id) = msg.get("session_id").and_then(Value::as_str)
        && let Some(api_message_id) = claude_reply_message_id(&message)
        && !api_message_id.is_empty()
    {
        actions.push(json!({
            "kind": "wakeTurnId",
            "sessionId": session_id,
            "apiMessageId": api_message_id,
        }));
    }
    if message_type == "stream_event" && parent_is_null {
        let stream_id = runtime
            .get("streamId")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty());
        let request_usage = runtime.get("requestUsage").and_then(Value::as_object);
        let request_usage_value = stream_id
            .and_then(|id| {
                request_usage
                    .and_then(|usage| usage.get(id))
                    .and_then(|entry| entry.get("usage"))
                    .cloned()
            })
            .unwrap_or(Value::Null);
        let request_exists =
            stream_id.is_some_and(|id| request_usage.is_some_and(|usage| usage.contains_key(id)));
        let plan = helper_value(stream_event_plan(&json!({
            "message": message,
            "requestUsage": request_usage_value,
        })))?;
        let action = plan
            .get("action")
            .and_then(Value::as_str)
            .unwrap_or("ignore");
        match action {
            "messageStart" => {
                actions.push(json!({
                    "kind": "streamReset",
                    "id": plan.get("streamId").cloned().unwrap_or(Value::Null),
                    "activeMessage": active_exists,
                }));
            }
            "messageDelta" => {
                if request_exists && let Some(id) = stream_id {
                    actions.push(json!({
                        "kind": "requestUsageUpdate",
                        "id": id,
                        "usage": plan.get("usage").cloned().unwrap_or(Value::Null),
                    }));
                }
                let stop_reason = plan.get("stopReason").cloned().unwrap_or(Value::Null);
                if active_exists && !stop_reason.is_null() {
                    actions.push(json!({
                        "kind": "stream",
                        "target": "active",
                        "update": { "kind": "stop", "reason": stop_reason },
                    }));
                }
            }
            "thinkingStart" => {
                let index = msg
                    .get("event")
                    .and_then(|event| event.get("index"))
                    .cloned()
                    .unwrap_or(Value::Null);
                actions.push(json!({
                    "kind": "streamThinkingStart",
                    "index": index,
                }));
            }
            "boundary" => {
                actions.push(json!({
                    "kind": "stream",
                    "target": "active",
                    "update": { "kind": "boundary" },
                }));
            }
            "flush" => {
                actions.push(json!({
                    "kind": "stream",
                    "target": "active",
                    "update": { "kind": "flush" },
                }));
            }
            "text" => {
                actions.push(json!({
                    "kind": "stream",
                    "target": "output",
                    "update": {
                        "kind": "text",
                        "text": plan.get("text").and_then(Value::as_str).unwrap_or(""),
                    },
                }));
            }
            "thinking" => {
                let index = msg
                    .get("event")
                    .and_then(|event| event.get("index"))
                    .cloned()
                    .unwrap_or(Value::Null);
                actions.push(json!({
                    "kind": "streamThinkingOutput",
                    "index": index,
                    "text": plan.get("text").and_then(Value::as_str).unwrap_or(""),
                }));
            }
            _ => {}
        }
        actions.push(json!({ "kind": "stop" }));
        return Ok(json!({ "actions": actions }));
    }
    if message_type == "assistant"
        && parent_truthy
        && let Some(uuid) = msg
            .get("uuid")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
    {
        if msg.get("error").and_then(Value::as_str) == Some("rate_limit") {
            actions.push(json!({ "kind": "holdSubagentLimit" }));
        }
        actions.push(json!({
            "kind": "foldSubagentMessage",
            "parentId": msg.get("parent_tool_use_id").cloned().unwrap_or(Value::Null),
            "uuid": uuid,
            "message": inner_message,
        }));
        actions.push(json!({ "kind": "stop" }));
        return Ok(json!({ "actions": actions }));
    }
    if message_type == "assistant" {
        let uuid = msg.get("uuid").and_then(Value::as_str).unwrap_or("");
        if !parent_is_null || uuid.is_empty() || is_no_response_placeholder(&inner_message) {
            actions.push(json!({ "kind": "stop" }));
            return Ok(json!({ "actions": actions }));
        }
        actions.push(json!({ "kind": "ensureOutputTurn" }));
        let text = message_text_of(&inner_message);
        let rate_limit = msg.get("error").and_then(Value::as_str) == Some("rate_limit");
        let spent_balance = rate_limit && diag2_flag(&text, "spentBalance");
        let plan_limit = rate_limit && diag2_flag(&text, "planLimit");
        let error_plan = helper_value(assistant_error_plan(&json!({
            "message": message,
            "text": text,
            "usageLimit": active.and_then(|turn| turn.get("usageLimit")).cloned().unwrap_or(Value::Null),
            "spentBalance": spent_balance,
            "planLimit": plan_limit,
        })))?;
        if error_plan.get("authWarning") == Some(&Value::Bool(true)) {
            actions.push(json!({
                "kind": "log",
                "level": "warn",
                "message": "Claude refused the sign-in of a turn.",
                "fields": { "error": text },
                "redactError": true,
            }));
        }
        let mut turn_fields = Map::new();
        if error_plan.get("setUsageLimit") == Some(&Value::Bool(true)) {
            turn_fields.insert(
                "usageLimit".to_string(),
                error_plan.get("usageLimit").cloned().unwrap_or(Value::Null),
            );
        }
        for (key, field) in [
            ("balanceSpent", "balanceSpent"),
            ("authenticationFailed", "authenticationFailed"),
            ("accessDenied", "accessDenied"),
            ("billingFailed", "billingFailed"),
            ("modelNotFound", "modelNotFound"),
        ] {
            if error_plan.get(key) == Some(&Value::Bool(true)) {
                turn_fields.insert(field.to_string(), Value::Bool(true));
            }
        }
        if !turn_fields.is_empty() {
            actions.push(json!({
                "kind": "turn",
                "fields": Value::Object(turn_fields),
            }));
        }
        if error_plan.get("returnEarly") == Some(&Value::Bool(true)) {
            actions.push(json!({ "kind": "stop" }));
            return Ok(json!({ "actions": actions }));
        }
        let snapshot = helper_value(assistant_snapshot(&json!({
            "message": inner_message,
            "text": text,
        })))?;
        let message_id = inner_message
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| uuid.to_string());
        actions.push(json!({
            "kind": "stream",
            "target": "output",
            "update": {
                "kind": "snapshot",
                "uuid": uuid,
                "messageId": message_id,
                "before": snapshot.get("before").cloned().unwrap_or(Value::String(String::new())),
                "blocks": snapshot.get("blocks").cloned().unwrap_or(Value::Array(Vec::new())),
                "text": text,
            },
        }));
        let mut seen: HashSet<String> = active
            .and_then(|turn| turn.get("toolCalls"))
            .and_then(Value::as_array)
            .map(|calls| {
                calls
                    .iter()
                    .filter_map(|call| call.get("id").and_then(Value::as_str).map(str::to_string))
                    .collect()
            })
            .unwrap_or_default();
        let snapshot_calls = snapshot
            .get("toolCalls")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let any_calls = !snapshot_calls.is_empty();
        let mut filtered_calls = Vec::new();
        for call in snapshot_calls {
            let id = call.get("id").and_then(Value::as_str).unwrap_or("");
            if id.is_empty() || seen.contains(id) {
                continue;
            }
            seen.insert(id.to_string());
            filtered_calls.push(call);
        }
        if any_calls {
            actions.push(json!({
                "kind": "assistantToolCalls",
                "any": true,
                "toolCalls": filtered_calls,
            }));
        }
        actions.push(json!({ "kind": "stop" }));
        return Ok(json!({ "actions": actions }));
    }
    if message_type == "user" {
        if !active_exists {
            actions.push(json!({ "kind": "stop" }));
            return Ok(json!({ "actions": actions }));
        }
        let text = message_text_of(&inner_message);
        if !parent_truthy && text.starts_with("Stop hook feedback:\n") {
            actions.push(json!({
                "kind": "stream",
                "target": "active",
                "update": { "kind": "blocked" },
            }));
        }
        let mut calls: std::collections::HashMap<String, (String, Value)> =
            std::collections::HashMap::new();
        if let Some(list) = active
            .and_then(|turn| turn.get("toolCalls"))
            .and_then(Value::as_array)
        {
            for call in list {
                if let Some(id) = call.get("id").and_then(Value::as_str) {
                    let name = call
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    let input = call.get("input").cloned().unwrap_or(Value::Null);
                    calls.insert(id.to_string(), (name, input));
                }
            }
        }
        let workspace_only = runtime.get("workspaceOnly") == Some(&Value::Bool(true));
        let sandbox_warned =
            active.and_then(|turn| turn.get("sandboxBlockedWarned")) == Some(&Value::Bool(true));
        let tool_results = message_tool_results(&inner_message);
        for result in tool_results {
            let id = result
                .get("id")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let result_text = result
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let is_error = result.get("isError") == Some(&Value::Bool(true));
            if !parent_truthy {
                actions.push(json!({
                    "kind": "foldPlanResult",
                    "toolCallId": id,
                    "text": result_text,
                }));
                actions.push(json!({
                    "kind": "foldSubagentResult",
                    "toolCallId": id,
                    "isError": is_error,
                    "text": result_text,
                }));
            }
            if let Some((name, input)) = calls.remove(&id) {
                let failure = if is_error {
                    Value::String(result_text.clone())
                } else {
                    Value::Null
                };
                let output = if is_error {
                    Value::Null
                } else {
                    Value::String(result_text.clone())
                };
                actions.push(json!({
                    "kind": "toolCallCompleted",
                    "id": id,
                    "name": name,
                    "input": input,
                    "failure": failure,
                    "output": output,
                }));
                if is_error && name == "Bash" && workspace_only && !sandbox_warned {
                    let flags = helper_value(error_flags(&json!({ "text": result_text })))?;
                    if flags.get("sandboxBlocked") == Some(&Value::Bool(true)) {
                        actions.push(json!({ "kind": "sandboxBlocked" }));
                    }
                }
            }
        }
        actions.push(json!({ "kind": "stop" }));
        return Ok(json!({ "actions": actions }));
    }
    if message_type != "result" {
        actions.push(json!({ "kind": "stop" }));
        return Ok(json!({ "actions": actions }));
    }
    actions.push(json!({
        "kind": "runtime",
        "fields": { "nextTurnId": Value::Null },
    }));
    let turn_for_plan = if active_exists {
        let turn = active.unwrap();
        json!({
            "promptPresent": turn.get("promptPresent").cloned().unwrap_or(Value::Bool(false)),
            "promptUuid": turn.get("promptUuid").cloned().unwrap_or(Value::Null),
            "messageIds": turn.get("messageIds").cloned().unwrap_or(Value::Array(Vec::new())),
            "untakenSteerIdsCount": turn.get("untakenSteerIdsCount").cloned().unwrap_or(json!(0)),
            "unprompted": turn.get("unprompted").cloned().unwrap_or(Value::Bool(false)),
            "hasText": turn.get("streamHasText").cloned().unwrap_or(Value::Bool(false)),
            "ranTools": turn.get("ranTools").cloned().unwrap_or(Value::Bool(false)),
            "balanceSpent": turn.get("balanceSpent").cloned().unwrap_or(Value::Bool(false)),
            "billingFailed": turn.get("billingFailed").cloned().unwrap_or(Value::Bool(false)),
            "authenticationFailed": turn.get("authenticationFailed").cloned().unwrap_or(Value::Bool(false)),
            "stopRequested": turn.get("stopRequested").cloned().unwrap_or(Value::Bool(false)),
            "usageLimit": turn.get("usageLimit").cloned().unwrap_or(Value::Null),
        })
    } else {
        Value::Null
    };
    let plan = helper_value(result_plan(&json!({
        "message": message,
        "runtime": {
            "appliedFastMode": runtime.get("appliedFastMode").cloned().unwrap_or(Value::Bool(false)),
            "fastModeDisabledReason": runtime.get("fastModeDisabledReason").cloned().unwrap_or(Value::Null),
            "usageCost": runtime.get("usageCost").cloned().unwrap_or(json!(0)),
            "activeTurn": active_exists,
            "resumedUsage": runtime.get("resumedUsage").cloned().unwrap_or(Value::Bool(false)),
            "subagentLimit": runtime.get("subagentLimit").cloned().unwrap_or(Value::Null),
            "nowMs": now_ms,
        },
        "turn": turn_for_plan,
    })))?;
    if plan.get("logFastMode") == Some(&Value::Bool(true)) {
        actions.push(json!({
            "kind": "log",
            "level": "warn",
            "message": "Claude ran a fast mode turn at the standard speed.",
            "fields": { "reason": plan.get("fastModeReason").cloned().unwrap_or(Value::Null) },
        }));
    }
    if plan.get("emitFastModeWarning") == Some(&Value::Bool(true)) && active_exists {
        actions.push(json!({
            "kind": "fastModeWarning",
            "reason": plan.get("fastModeReason").and_then(Value::as_str).unwrap_or(""),
        }));
    }
    actions.push(json!({
        "kind": "runtime",
        "fields": {
            "fastModeDisabledReason": plan.get("nextFastModeDisabledReason").cloned().unwrap_or(Value::Null),
        },
    }));
    if plan.get("resetCounter") == Some(&Value::Bool(true)) {
        actions.push(json!({ "kind": "resetCounter" }));
    }
    actions.push(json!({
        "kind": "runtime",
        "fields": { "usageCost": plan.get("usageCost").cloned().unwrap_or(json!(0)) },
    }));
    if plan.get("emitUsage") == Some(&Value::Bool(true)) && active_exists {
        let mut action = Map::new();
        action.insert("kind".to_string(), Value::String("emitUsage".to_string()));
        if runtime.get("resumedUsage") == Some(&Value::Bool(true)) {
            let requests: Vec<Value> = runtime
                .get("requestUsage")
                .and_then(Value::as_object)
                .map(|usage| usage.values().cloned().collect())
                .unwrap_or_default();
            let usage_text = turn_model_usage_json(&requests);
            let parsed = serde_json::from_str::<Value>(&usage_text).unwrap_or(Value::Null);
            action.insert("turnModelUsage".to_string(), parsed);
        }
        actions.push(Value::Object(action));
    }
    if plan.get("consumeUsage") == Some(&Value::Bool(true)) {
        actions.push(json!({ "kind": "consumeUsage" }));
    }
    if plan.get("otherTurn") == Some(&Value::Bool(true)) {
        actions.push(json!({
            "kind": "log",
            "level": "info",
            "message": "Claude ended a turn of its own before the message's turn.",
            "fields": { "threadId": thread_id },
        }));
        actions.push(json!({ "kind": "stop" }));
        return Ok(json!({ "actions": actions }));
    }
    if active_exists {
        actions.push(json!({
            "kind": "resultTurn",
            "takenIds": plan.get("takenIds").cloned().unwrap_or(Value::Array(Vec::new())),
            "clearsConversation": plan.get("clearsConversation") == Some(&Value::Bool(true)),
        }));
    }
    if plan.get("abortSteers") == Some(&Value::Bool(true)) && active_exists {
        actions.push(json!({ "kind": "abortSteers" }));
        actions.push(json!({
            "kind": "log",
            "level": "info",
            "message": "Claude stopped its running tools to take a steered message.",
            "fields": { "threadId": thread_id },
        }));
        actions.push(json!({ "kind": "stop" }));
        return Ok(json!({ "actions": actions }));
    }
    if plan.get("clearUnreadSteers") == Some(&Value::Bool(true)) {
        actions.push(json!({ "kind": "clearUnread" }));
    }
    if active_exists {
        if plan.get("clearSubagentLimit") == Some(&Value::Bool(true)) {
            actions.push(json!({
                "kind": "runtime",
                "fields": { "subagentLimit": Value::Null },
            }));
        }
        actions.push(json!({ "kind": "settleToolCalls" }));
        if plan.get("limitCandidate") == Some(&Value::Bool(true)) {
            let check_text = plan
                .get("limitCheckText")
                .and_then(Value::as_str)
                .unwrap_or("");
            if !diag2_flag(check_text, "spentBalance") {
                actions.push(json!({
                    "kind": "usageLimit",
                    "resetsAt": plan.get("limitResetsAt").cloned().unwrap_or(Value::Null),
                    "limitText": plan.get("limitText").cloned().unwrap_or(Value::Null),
                    "errorsJoined": plan.get("errorsJoined").cloned().unwrap_or(Value::String(String::new())),
                    "fallbackTruthy": plan.get("fallbackTruthy") == Some(&Value::Bool(true)),
                    "fallbackText": plan.get("fallbackText").cloned().unwrap_or(Value::Null),
                }));
                actions.push(json!({ "kind": "stop" }));
                return Ok(json!({ "actions": actions }));
            }
        }
        let structured = if runtime.get("outputSchema") == Some(&Value::Bool(true))
            && msg.get("subtype").and_then(Value::as_str) == Some("success")
            && let Some(value) = msg.get("structured_output")
        {
            serde_json::to_string(value).ok()
        } else {
            None
        };
        let fallback = plan.get("fallbackText").and_then(Value::as_str);
        let text = if plan.get("apiError") == Some(&Value::Bool(true)) {
            String::new()
        } else if let Some(structured) = &structured {
            structured.clone()
        } else if fallback == Some("No response requested.") {
            String::new()
        } else {
            fallback.unwrap_or("").to_string()
        };
        actions.push(json!({
            "kind": "resultStream",
            "structured": structured.is_some(),
            "text": text,
        }));
    }
    if plan.get("endedOnAdvisor") == Some(&Value::Bool(true)) {
        actions.push(json!({
            "kind": "log",
            "level": "info",
            "message": "Claude ended a turn on an advisor result.",
            "fields": { "threadId": thread_id },
        }));
    }
    actions.push(json!({
        "kind": "completeTurn",
        "status": plan.get("status").cloned().unwrap_or(Value::String("failed".to_string())),
        "error": plan.get("completeError").cloned().unwrap_or(Value::Null),
    }));
    actions.push(json!({ "kind": "forkContextUsage" }));
    Ok(json!({ "actions": actions }))
}

fn complete_turn_action(request: &Value) -> Result<Value, String> {
    let plan = helper_value(complete_turn_plan(request))?;
    let unread = helper_value(unread_steers_end(
        request.get("unread").unwrap_or(&Value::Null),
    ))?;
    let unread_steers = unread
        .get("unreadSteers")
        .cloned()
        .unwrap_or(Value::Array(Vec::new()));
    let remove_ids = unread
        .get("removeIds")
        .cloned()
        .unwrap_or(Value::Array(Vec::new()));
    let status = request.get("status").and_then(Value::as_str).unwrap_or("");
    let turn_id = request
        .get("turn")
        .and_then(|turn| turn.get("id"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let handled = plan.get("handledCommand") == Some(&Value::Bool(true));
    let mut turn = Map::new();
    turn.insert("id".to_string(), Value::String(turn_id.to_string()));
    turn.insert("status".to_string(), Value::String(status.to_string()));
    if handled {
        turn.insert("handledCommand".to_string(), Value::Bool(true));
    }
    if unread_steers
        .as_array()
        .is_some_and(|items| !items.is_empty())
    {
        turn.insert("unreadSteers".to_string(), unread_steers.clone());
    }
    let mut out = Map::new();
    out.insert(
        "compactionFailed".to_string(),
        plan.get("compactionFailed")
            .cloned()
            .unwrap_or(Value::Bool(false)),
    );
    out.insert(
        "refusedTurn".to_string(),
        plan.get("refusedTurn").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "error".to_string(),
        plan.get("error").cloned().unwrap_or(Value::Null),
    );
    out.insert("handledCommand".to_string(), Value::Bool(handled));
    out.insert("unreadSteers".to_string(), unread_steers);
    out.insert("removeIds".to_string(), remove_ids);
    out.insert("completedTurn".to_string(), Value::Object(turn));
    Ok(Value::Object(out))
}

const CLAUDE_NATIVE_SCHEDULING: [&str; 7] = [
    "CronCreate",
    "CronDelete",
    "CronList",
    "ScheduleWakeup",
    "RemoteTrigger",
    "Skill(schedule)",
    "Skill(loop)",
];
const CLAUDE_DUPLICATE_TOOLS: [&str; 3] = ["ListAgents", "Workflow", "Skill(workflow-authoring)"];
const CLAUDE_HOST_TOOLS: [&str; 6] = [
    "ReportFindings",
    "DesignSync",
    "PushNotification",
    "Agent(statusline-setup)",
    "Agent(claude-code-guide)",
    "Agent(claude)",
];
fn setting_sources(profile_generation: bool, user_setup: bool, workspace_only: bool) -> Vec<Value> {
    let names: &[&str] = if profile_generation {
        &[]
    } else if workspace_only {
        if user_setup { &["user"] } else { &[] }
    } else if user_setup {
        &["user", "project", "local"]
    } else {
        &["project", "local"]
    };
    names
        .iter()
        .map(|name| Value::String((*name).to_string()))
        .collect()
}

fn start_thread_options(request: &Value) -> Result<Value, String> {
    let config = request
        .get("config")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let flag = |key: &str| config.get(key).and_then(Value::as_bool).unwrap_or(false);
    let profile_generation = flag("profileGeneration");
    let workspace_only = flag("workspaceOnly");
    let user_setup = request.get("userSetup") == Some(&Value::Bool(true));
    let resume = request.get("resume") == Some(&Value::Bool(true));
    let handoff = request.get("handoffPresent") == Some(&Value::Bool(true));
    let sources = setting_sources(profile_generation, user_setup, workspace_only);
    let thread_id = request
        .get("threadId")
        .and_then(Value::as_str)
        .unwrap_or("");
    let mut plugins = Vec::new();
    for key in ["skillPlugin", "homeSkillPlugin"] {
        if let Some(plugin) = request.get(key).filter(|value| !value.is_null()) {
            plugins.push(plugin.clone());
        }
    }
    if let Some(home_plugins) = request.get("homePlugins").and_then(Value::as_array) {
        for plugin in home_plugins {
            if !plugin.is_null() {
                plugins.push(plugin.clone());
            }
        }
    }
    let mut extra_args = Map::new();
    if request.get("promptSnapshotFlag") == Some(&Value::Bool(true)) {
        extra_args.insert(
            "system-prompt-snapshot".to_string(),
            Value::String("off".to_string()),
        );
    }
    let mcp_config_file = request
        .get("mcpConfigFile")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty());
    if let Some(file) = mcp_config_file {
        extra_args.insert("mcp-config".to_string(), Value::String(file.to_string()));
    }
    let cli_environment = request
        .get("cliEnvironment")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let has_api_key = cli_environment
        .get("ANTHROPIC_API_KEY")
        .is_some_and(json_truthy);
    let mut env = cli_environment.clone();
    for (key, value) in [
        ("CLAUDE_AGENT_SDK_CLIENT_APP", "openbot/0.1.0"),
        ("CLAUDE_CODE_ARTIFACT", "0"),
        ("CLAUDE_CODE_ENTRYPOINT", "openbot"),
        ("CLAUDE_CODE_SILENT_TURN_REMINDER", "0"),
        ("CLAUDE_CODE_TODO_REMINDER_MODE", "off"),
    ] {
        env.insert(key.to_string(), Value::String(value.to_string()));
    }
    if has_api_key {
        env.insert(
            "CLAUDE_CODE_ENTRYPOINT".to_string(),
            Value::String("sdk-ts".to_string()),
        );
    }
    if handoff {
        let timeout = cli_environment
            .get("MCP_TIMEOUT")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim();
        if timeout.is_empty() {
            env.insert(
                "MCP_TIMEOUT".to_string(),
                Value::String("60000".to_string()),
            );
        }
    }
    if resume && !cli_environment.contains_key("MCP_CONNECTION_NONBLOCKING") {
        env.insert(
            "MCP_CONNECTION_NONBLOCKING".to_string(),
            Value::String("0".to_string()),
        );
    }
    if flag("shortPromptCache") {
        let names = [
            "ENABLE_PROMPT_CACHING_1H",
            "FORCE_PROMPT_CACHING_5M",
            "CLAUDE_CODE_PROMPT_CACHE_TTL",
            "CLAUDE_CODE_SUBAGENT_PROMPT_CACHE_TTL",
        ];
        if !names.iter().any(|name| cli_environment.contains_key(*name)) {
            env.insert(
                "CLAUDE_CODE_PROMPT_CACHE_TTL".to_string(),
                Value::String("5m".to_string()),
            );
            env.insert(
                "CLAUDE_CODE_SUBAGENT_PROMPT_CACHE_TTL".to_string(),
                Value::String("5m".to_string()),
            );
        }
    }
    env.insert(
        "CLAUDE_CODE_ENABLE_TODO_TOOLS".to_string(),
        Value::String("1".to_string()),
    );
    env.insert(
        "CLAUDE_CODE_DISABLE_AUTO_MEMORY".to_string(),
        Value::String("1".to_string()),
    );
    if handoff {
        let mut tools = vec!["mcp__openbot__routine_no_update".to_string()];
        if flag("channelTools") {
            tools.push("mcp__openbot__channel_result".to_string());
            tools.push("mcp__openbot__channel_reply".to_string());
        }
        env.insert(
            "CLAUDE_CODE_TERMINAL_MCP_TOOLS".to_string(),
            Value::String(tools.join(",")),
        );
    }
    let mut options = Map::new();
    options.insert(
        "cwd".to_string(),
        config
            .get("cwd")
            .cloned()
            .unwrap_or(Value::String(String::new())),
    );
    if config.get("model").is_some_and(json_truthy)
        && let Some(model) = request.get("sdkModel").and_then(Value::as_str)
    {
        options.insert("model".to_string(), Value::String(model.to_string()));
    }
    if let Some(effort) = request
        .get("appliedEffort")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
    {
        options.insert("effort".to_string(), Value::String(effort.to_string()));
    }
    if resume {
        options.insert("resume".to_string(), Value::String(thread_id.to_string()));
        if let Some(drop) = request.get("drop").and_then(Value::as_object) {
            for (key, value) in drop {
                options.insert(key.clone(), value.clone());
            }
        }
    } else {
        options.insert(
            "sessionId".to_string(),
            Value::String(thread_id.to_string()),
        );
        options.insert("title".to_string(), Value::String("OpenBot".to_string()));
    }
    let developer_instructions = config
        .get("developerInstructions")
        .cloned()
        .unwrap_or(Value::String(String::new()));
    if profile_generation {
        options.insert("systemPrompt".to_string(), developer_instructions);
    } else {
        options.insert(
            "systemPrompt".to_string(),
            json!({
                "type": "preset",
                "preset": "claude_code",
                "append": developer_instructions,
            }),
        );
    }
    if !extra_args.is_empty() {
        options.insert("extraArgs".to_string(), Value::Object(extra_args));
    }
    if let Some(schema) = config
        .get("outputSchema")
        .filter(|value| json_truthy(value))
    {
        options.insert(
            "outputFormat".to_string(),
            json!({ "type": "json_schema", "schema": schema }),
        );
    }
    if profile_generation {
        options.insert("tools".to_string(), Value::Array(Vec::new()));
    } else {
        let mut disallowed: Vec<Value> = Vec::new();
        for name in CLAUDE_NATIVE_SCHEDULING
            .into_iter()
            .chain(CLAUDE_DUPLICATE_TOOLS)
            .chain(CLAUDE_HOST_TOOLS)
        {
            disallowed.push(Value::String(name.to_string()));
        }
        options.insert("disallowedTools".to_string(), Value::Array(disallowed));
    }
    options.insert("settingSources".to_string(), Value::Array(sources.clone()));
    options.insert("strictMcpConfig".to_string(), Value::Bool(true));
    options.insert(
        "permissionMode".to_string(),
        Value::String("default".to_string()),
    );
    options.insert("includePartialMessages".to_string(), Value::Bool(true));
    options.insert(
        "persistSession".to_string(),
        Value::Bool(flag("persistSession")),
    );
    options.insert(
        "additionalDirectories".to_string(),
        config
            .get("additionalDirectories")
            .cloned()
            .unwrap_or(Value::Array(Vec::new())),
    );
    let settings_file = request
        .get("settingsFile")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty());
    let flag_settings = request
        .get("flagSettings")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if let Some(file) = settings_file {
        options.insert("settings".to_string(), Value::String(file.to_string()));
    } else if !flag_settings.is_empty() {
        options.insert("settings".to_string(), Value::Object(flag_settings));
    }
    if let Some(sandbox) = request.get("sandbox").filter(|value| json_truthy(value))
        && settings_file.is_none()
    {
        options.insert("sandbox".to_string(), sandbox.clone());
    }
    if !plugins.is_empty() {
        options.insert("plugins".to_string(), Value::Array(plugins));
    }
    options.insert("env".to_string(), Value::Object(env));
    let mut mcp_servers = Map::new();
    if mcp_config_file.is_none()
        && let Some(servers) = request.get("claudeServers").and_then(Value::as_object)
    {
        for (name, server) in servers {
            mcp_servers.insert(name.clone(), server.clone());
        }
    }
    let mut out = Map::new();
    out.insert("options".to_string(), Value::Object(options));
    out.insert("mcpServers".to_string(), Value::Object(mcp_servers));
    out.insert("settingSources".to_string(), Value::Array(sources));
    Ok(Value::Object(out))
}
