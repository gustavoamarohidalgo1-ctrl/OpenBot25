use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn bool_field(record: &Map<String, Value>, key: &str) -> Result<bool, String> {
    match record.get(key) {
        Some(Value::Bool(value)) => Ok(*value),
        _ => Err("invalidRequest".to_string()),
    }
}

fn string_field(record: &Map<String, Value>, key: &str) -> Result<String, String> {
    match record.get(key) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err("invalidRequest".to_string()),
    }
}

fn digits(bytes: &[u8], start: usize, count: usize) -> Option<u32> {
    let slice = bytes.get(start..start + count)?;
    if !slice.iter().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let mut value: u32 = 0;
    for byte in slice {
        value = value * 10 + u32::from(byte - b'0');
    }
    Some(value)
}

fn valid_date_text(text: &str) -> bool {
    let bytes = text.as_bytes();
    let Some(year) = digits(bytes, 0, 4) else {
        return false;
    };
    if bytes.get(4) != Some(&b'-') {
        return false;
    }
    let Some(month) = digits(bytes, 5, 2) else {
        return false;
    };
    if bytes.get(7) != Some(&b'-') {
        return false;
    }
    let Some(day) = digits(bytes, 8, 2) else {
        return false;
    };
    let _ = year;
    if !(1..=12).contains(&month) {
        return false;
    }
    if day == 0 || day > 31 {
        return false;
    }
    let rest = &text[10..];
    if rest.is_empty() {
        return true;
    }
    valid_time_rest(rest)
}

fn valid_time_rest(rest: &str) -> bool {
    let Some(time) = rest.strip_prefix('T') else {
        return false;
    };
    let bytes = time.as_bytes();
    let Some(hour) = digits(bytes, 0, 2) else {
        return false;
    };
    if bytes.get(2) != Some(&b':') {
        return false;
    }
    let Some(minute) = digits(bytes, 3, 2) else {
        return false;
    };
    if hour > 24 || minute > 59 {
        return false;
    }
    let mut index = 5;
    let mut second = 0;
    if bytes.get(index) == Some(&b':') {
        let Some(parsed_second) = digits(bytes, index + 1, 2) else {
            return false;
        };
        second = parsed_second;
        if second > 59 {
            return false;
        }
        index += 3;
    }
    if hour == 24 && (minute != 0 || second != 0) {
        return false;
    }
    if bytes.get(index) == Some(&b'.') {
        index += 1;
        let start = index;
        while bytes.get(index).is_some_and(|byte| byte.is_ascii_digit()) {
            index += 1;
        }
        if index == start {
            return false;
        }
        if hour == 24 && bytes[start..index].iter().any(|byte| *byte != b'0') {
            return false;
        }
    }
    if index == bytes.len() {
        return true;
    }
    if bytes.get(index) == Some(&b'Z') {
        return index + 1 == bytes.len();
    }
    if bytes.get(index) == Some(&b'+') || bytes.get(index) == Some(&b'-') {
        return digits(bytes, index + 1, 2).is_some()
            && bytes.get(index + 3) == Some(&b':')
            && digits(bytes, index + 4, 2).is_some()
            && index + 6 == bytes.len();
    }
    false
}

fn paused_by_run(record: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    let payload = match record.get("payload") {
        Some(Value::String(text)) => text.clone(),
        _ => {
            out.insert("pausedByRun".to_string(), Value::Null);
            return Ok(Value::Object(out));
        }
    };
    let parsed: Value = match serde_json::from_str(&payload) {
        Ok(value) => value,
        Err(_) => {
            out.insert("pausedByRun".to_string(), Value::Null);
            return Ok(Value::Object(out));
        }
    };
    let scheduled_for = parsed
        .as_object()
        .and_then(|object| object.get("scheduledFor"))
        .and_then(Value::as_str);
    match scheduled_for {
        Some(text) if valid_date_text(text) => {
            let mut inner = Map::new();
            inner.insert("scheduledFor".to_string(), Value::String(text.to_string()));
            out.insert("pausedByRun".to_string(), Value::Object(inner));
        }
        _ => {
            out.insert("pausedByRun".to_string(), Value::Null);
        }
    }
    Ok(Value::Object(out))
}

fn required_string(row: &Map<String, Value>, key: &str) -> Result<String, String> {
    match row.get(key) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err("invalidRequest".to_string()),
    }
}

fn required_number(row: &Map<String, Value>, key: &str) -> Result<f64, String> {
    match row.get(key) {
        Some(Value::Number(number)) => {
            let parsed = number.as_f64().ok_or_else(|| "invalidRequest".to_string())?;
            if parsed.is_finite() {
                Ok(parsed)
            } else {
                Err("invalidRequest".to_string())
            }
        }
        _ => Err("invalidRequest".to_string()),
    }
}

fn optional_string(row: &Map<String, Value>, key: &str) -> Result<Value, String> {
    match row.get(key) {
        Some(Value::String(text)) => Ok(Value::String(text.clone())),
        Some(Value::Null) => Ok(Value::Null),
        _ => Err("invalidRequest".to_string()),
    }
}

fn checked_required(
    row: &Map<String, Value>,
    key: &str,
    values: &[String],
) -> Result<String, String> {
    let text = required_string(row, key)?;
    if values.iter().any(|known| known == &text) {
        Ok(text)
    } else {
        Err("invalidRequest".to_string())
    }
}

fn valid_check_name(text: &str, limit: usize) -> bool {
    if text.is_empty() || text.len() > limit || text.contains("..") {
        return false;
    }
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    if !(first.is_ascii_alphanumeric() || first == '_') {
        return false;
    }
    text.chars()
        .all(|ch| ch.is_ascii_alphanumeric() || ch == '.' || ch == '_' || ch == '-')
}

fn fields_value(record: &Map<String, Value>) -> Result<Value, String> {
    let row = record
        .get("row")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let owner_column = string_field(record, "ownerColumn")?;
    let has_run_in = bool_field(record, "hasRunIn")?;
    let has_check_script = bool_field(record, "hasCheckScript")?;
    let limit_policies = string_list(record, "limitPolicies")?;
    let missed_policies = string_list(record, "missedPolicies")?;
    let run_places = string_list(record, "runPlaces")?;
    let check_limit = record
        .get("checkScriptLimit")
        .and_then(Value::as_u64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let check_limit = usize::try_from(check_limit).map_err(|_| "invalidRequest".to_string())?;
    let limit_policy = checked_required(row, "limit_policy", &limit_policies)?;
    let missed_policy = checked_required(row, "missed_policy", &missed_policies)?;
    let active = required_number(row, "active")? == 1.0;
    let mut out = Map::new();
    out.insert(
        "id".to_string(),
        Value::String(required_string(row, "routine_id")?),
    );
    out.insert(
        "ownerId".to_string(),
        Value::String(required_string(row, &owner_column)?),
    );
    out.insert(
        "name".to_string(),
        Value::String(required_string(row, "name")?),
    );
    out.insert(
        "instruction".to_string(),
        Value::String(required_string(row, "instruction")?),
    );
    out.insert("active".to_string(), Value::Bool(active));
    out.insert(
        "timezone".to_string(),
        Value::String(required_string(row, "timezone")?),
    );
    out.insert("limitPolicy".to_string(), Value::String(limit_policy));
    out.insert("missedPolicy".to_string(), Value::String(missed_policy));
    if has_run_in {
        let run_in = checked_required(row, "run_in", &run_places)?;
        out.insert("runIn".to_string(), Value::String(run_in));
    }
    if has_check_script
        && let Some(Value::String(text)) = row.get("check_script")
        && valid_check_name(text, check_limit)
    {
        out.insert("checkScript".to_string(), Value::String(text.clone()));
    }
    if !active {
        let mut payload_record = Map::new();
        payload_record.insert(
            "payload".to_string(),
            row.get("paused_by_run").cloned().unwrap_or(Value::Null),
        );
        let paused = paused_by_run(&payload_record)?;
        if let Some(paused_object) = paused.as_object()
            && let Some(value) = paused_object.get("pausedByRun")
            && !value.is_null()
        {
            out.insert("pausedByRun".to_string(), value.clone());
        }
    }
    out.insert(
        "createdAt".to_string(),
        Value::String(required_string(row, "created_at")?),
    );
    out.insert(
        "updatedAt".to_string(),
        Value::String(required_string(row, "updated_at")?),
    );
    let mut wrapped = Map::new();
    wrapped.insert("fields".to_string(), Value::Object(out));
    Ok(Value::Object(wrapped))
}

fn run_value(record: &Map<String, Value>) -> Result<Value, String> {
    let row = record
        .get("row")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let owner_column = string_field(record, "ownerColumn")?;
    let handle_column = string_field(record, "handleColumn")?;
    let sources = string_list(record, "sources")?;
    let status = required_string(row, "status")?;
    if !RUN_STATUSES.contains(&status.as_str()) {
        return Err("invalidRequest".to_string());
    }
    let kind = required_string(row, "run_kind")?;
    if kind != "scheduled" && kind != "manual" {
        return Err("invalidRequest".to_string());
    }
    let source = match row.get("run_source") {
        Some(Value::Null) => None,
        Some(Value::String(text)) if sources.iter().any(|known| known == text) => {
            Some(Value::String(text.clone()))
        }
        _ => return Err("invalidRequest".to_string()),
    };
    let missed = match row.get("missed_count") {
        Some(Value::Null) => None,
        Some(Value::Number(_)) => {
            let count = required_number(row, "missed_count")?;
            let mut inner = Map::new();
            inner.insert(
                "count".to_string(),
                serde_json::Number::from_f64(count)
                    .map(Value::Number)
                    .ok_or_else(|| "invalidRequest".to_string())?,
            );
            inner.insert("until".to_string(), optional_string(row, "missed_until")?);
            Some(Value::Object(inner))
        }
        _ => return Err("invalidRequest".to_string()),
    };
    let mut out = Map::new();
    out.insert(
        "id".to_string(),
        Value::String(required_string(row, "run_id")?),
    );
    out.insert(
        "routineId".to_string(),
        Value::String(required_string(row, "routine_id")?),
    );
    out.insert(
        "ownerId".to_string(),
        Value::String(required_string(row, &owner_column)?),
    );
    out.insert("triggerId".to_string(), optional_string(row, "trigger_id")?);
    out.insert("kind".to_string(), Value::String(kind));
    if let Some(source_value) = source {
        out.insert("source".to_string(), source_value);
    }
    out.insert(
        "scheduledFor".to_string(),
        Value::String(required_string(row, "scheduled_for")?),
    );
    out.insert(
        "routineName".to_string(),
        Value::String(required_string(row, "routine_name")?),
    );
    out.insert(
        "instruction".to_string(),
        Value::String(required_string(row, "instruction")?),
    );
    out.insert(
        "handleId".to_string(),
        optional_string(row, &handle_column)?,
    );
    out.insert("status".to_string(), Value::String(status));
    out.insert("error".to_string(), optional_string(row, "error")?);
    if let Some(missed_value) = missed {
        out.insert("missed".to_string(), missed_value);
    }
    out.insert(
        "createdAt".to_string(),
        Value::String(required_string(row, "created_at")?),
    );
    out.insert(
        "updatedAt".to_string(),
        Value::String(required_string(row, "updated_at")?),
    );
    let mut wrapped = Map::new();
    wrapped.insert("run".to_string(), Value::Object(out));
    Ok(Value::Object(wrapped))
}

fn string_list(record: &Map<String, Value>, key: &str) -> Result<Vec<String>, String> {
    let items = record
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut out = Vec::new();
    for item in items {
        match item {
            Value::String(text) => out.push(text.clone()),
            _ => return Err("invalidRequest".to_string()),
        }
    }
    Ok(out)
}

const RUN_STATUSES: [&str; 7] = [
    "queued",
    "running",
    "needs-attention",
    "succeeded",
    "failed",
    "interrupted",
    "cancelled",
];

fn valid_pointer(text: &str) -> bool {
    if text.len() > 2048 {
        return false;
    }
    if text.is_empty() {
        return true;
    }
    if !text.starts_with('/') {
        return false;
    }
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        if ch == '~' {
            match chars.next() {
                Some('0' | '1') => {}
                _ => return false,
            }
        }
    }
    true
}

fn schedule_trigger_value(record: &Map<String, Value>) -> Result<Value, String> {
    let row = record
        .get("row")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let routine_id = string_field(record, "routineId")?;
    let schedule = record
        .get("schedule")
        .filter(|value| value.is_object())
        .cloned()
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut trigger = Map::new();
    trigger.insert(
        "id".to_string(),
        Value::String(required_string(row, "trigger_id")?),
    );
    trigger.insert("routineId".to_string(), Value::String(routine_id));
    trigger.insert("schedule".to_string(), schedule);
    trigger.insert(
        "nextRunAt".to_string(),
        Value::String(required_string(row, "next_run_at")?),
    );
    trigger.insert(
        "createdAt".to_string(),
        Value::String(required_string(row, "created_at")?),
    );
    trigger.insert(
        "updatedAt".to_string(),
        Value::String(required_string(row, "updated_at")?),
    );
    let mut wrapped = Map::new();
    wrapped.insert("trigger".to_string(), Value::Object(trigger));
    Ok(Value::Object(wrapped))
}

fn webhook_trigger_value(record: &Map<String, Value>) -> Result<Value, String> {
    let row = record
        .get("row")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let filters = record
        .get("filters")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    for filter in filters {
        let object = filter.as_object().ok_or_else(|| "invalidRequest".to_string())?;
        let pointer = object
            .get("pointer")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?;
        if !valid_pointer(pointer) {
            return Err("invalidRequest".to_string());
        }
        match object.get("value") {
            Some(Value::Null | Value::String(_) | Value::Number(_) | Value::Bool(_)) => {}
            _ => return Err("invalidRequest".to_string()),
        }
    }
    let mut trigger = Map::new();
    trigger.insert("kind".to_string(), Value::String("webhook".to_string()));
    trigger.insert(
        "routeId".to_string(),
        Value::String(required_string(row, "route_id")?),
    );
    trigger.insert("url".to_string(), optional_string(row, "url")?);
    trigger.insert(
        "eventType".to_string(),
        optional_string(row, "event_type")?,
    );
    trigger.insert("filters".to_string(), Value::Array(filters.clone()));
    trigger.insert(
        "createdAt".to_string(),
        Value::String(required_string(row, "created_at")?),
    );
    trigger.insert(
        "updatedAt".to_string(),
        Value::String(required_string(row, "updated_at")?),
    );
    let mut wrapped = Map::new();
    wrapped.insert("trigger".to_string(), Value::Object(trigger));
    Ok(Value::Object(wrapped))
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    match record.get("op").and_then(Value::as_str) {
        Some("routineHold") => {
            let restart = bool_field(record, "restart")?;
            let until_ms = record.get("untilMs").and_then(Value::as_i64).ok_or_else(|| "invalidRequest".to_string())?;
            let since_ms = record.get("sinceMs").and_then(Value::as_i64).ok_or_else(|| "invalidRequest".to_string())?;
            let started_ms = record.get("startedAtMs").and_then(Value::as_i64).ok_or_else(|| "invalidRequest".to_string())?;
            let limit_ms = record.get("limitMs").and_then(Value::as_i64).ok_or_else(|| "invalidRequest".to_string())?;
            let value = if !restart || started_ms <= until_ms || started_ms - until_ms > limit_ms {
                String::new()
            } else {
                serde_json::json!({ "since": since_ms, "until": started_ms, "restart": true }).to_string()
            };
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(value));
            Ok(Value::Object(out))
        }
        Some("runStart") => {
            let start = string_field(record, "start")?;
            let mut out = Map::new();
            if start == "scheduled" {
                out.insert("kind".to_string(), Value::String("scheduled".to_string()));
            } else {
                out.insert("kind".to_string(), Value::String("manual".to_string()));
                out.insert("source".to_string(), Value::String(start));
            }
            Ok(Value::Object(out))
        }
        Some("limitPolicy") => {
            let kind = string_field(record, "scheduleKind")?;
            let policy = if kind == "once" || !bool_field(record, "requestedPresent")? {
                "wait".to_string()
            } else {
                string_field(record, "requested")?
            };
            let mut out = Map::new();
            out.insert("policy".to_string(), Value::String(policy));
            Ok(Value::Object(out))
        }
        Some("missedPolicy") => {
            let kind = string_field(record, "scheduleKind")?;
            let policy = if kind == "once" { "run-once" } else { "skip" };
            let mut out = Map::new();
            out.insert("policy".to_string(), Value::String(policy.to_string()));
            Ok(Value::Object(out))
        }
        Some("runStatus") => {
            let value = string_field(record, "value")?;
            let mut out = Map::new();
            out.insert(
                "valid".to_string(),
                Value::Bool(RUN_STATUSES.contains(&value.as_str())),
            );
            Ok(Value::Object(out))
        }
        Some("pausedByRun") => paused_by_run(record),
        Some("fields") => fields_value(record),
        Some("run") => run_value(record),
        Some("scheduleTrigger") => schedule_trigger_value(record),
        Some("webhookTrigger") => webhook_trigger_value(record),
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_routine_store_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_routine_store_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
