use serde_json::{Map, Number, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const FIVE_HOUR_WINDOW_MINS: f64 = 300.0;
const WEEKLY_WINDOW_MINS: f64 = 10_080.0;
const EARLIEST_RESET_MS: f64 = 946_684_800_000.0;
const UNTOUCHED_RESET_TOLERANCE_MS: f64 = 60_000.0;







fn invalid() -> String {
    "invalidRequest".to_string()
}

fn is_js_space(ch: char) -> bool {
    matches!(
        ch,
        '\t' | '\n'
            | '\u{000B}'
            | '\u{000C}'
            | '\r'
            | ' '
            | '\u{00A0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200A}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202F}'
            | '\u{205F}'
            | '\u{3000}'
            | '\u{FEFF}'
    )
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_bool(value: &Value, key: &str) -> Option<bool> {
    value.get(key).and_then(Value::as_bool)
}

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn string_array(value: &Value, key: &str) -> Result<Vec<String>, String> {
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

fn json_texts(output: &str) -> Vec<String> {
    let mut lines = Vec::new();
    for line in output.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let trimmed = js_trim(line);
        if trimmed.starts_with('{') {
            lines.push(trimmed.to_string());
        }
    }
    let mut out = vec![js_trim(output).to_string()];
    out.extend(lines);
    out
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let adjusted_year = if month <= 2 { year - 1 } else { year };
    let era = adjusted_year.div_euclid(400);
    let year_of_era = adjusted_year.rem_euclid(400);
    let month_prime = (month + 9).rem_euclid(12);
    let day_of_year = (153 * month_prime + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn parse_iso_ms(text: &str) -> Option<f64> {
    let bytes = text.as_bytes();
    let digits = |start: usize, count: usize| -> Option<i64> {
        let slice = bytes.get(start..start + count)?;
        if !slice.iter().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        std::str::from_utf8(slice).ok()?.parse().ok()
    };
    let year = digits(0, 4)?;
    if bytes.get(4) != Some(&b'-') {
        return None;
    }
    let month = digits(5, 2)?;
    if bytes.get(7) != Some(&b'-') {
        return None;
    }
    let day = digits(8, 2)?;
    if !(1..=12).contains(&month) || day < 1 {
        return None;
    }
    let mut index = 10usize;
    let mut hour = 0i64;
    let mut minute = 0i64;
    let mut second = 0i64;
    let mut millisecond = 0i64;
    if bytes.get(index) == Some(&b'T') || bytes.get(index) == Some(&b't') {
        index += 1;
        hour = digits(index, 2)?;
        if bytes.get(index + 2) != Some(&b':') {
            return None;
        }
        minute = digits(index + 3, 2)?;
        index += 5;
        if bytes.get(index) == Some(&b':') {
            second = digits(index + 1, 2)?;
            index += 3;
        }
        if bytes.get(index) == Some(&b'.') {
            let fraction_start = index + 1;
            let mut fraction_end = fraction_start;
            while bytes.get(fraction_end).is_some_and(|byte| byte.is_ascii_digit()) {
                fraction_end += 1;
            }
            if fraction_end == fraction_start {
                return None;
            }
            let fraction = std::str::from_utf8(bytes.get(fraction_start..fraction_end)?).ok()?;
            let mut padded = fraction.to_string();
            while padded.len() < 3 {
                padded.push('0');
            }
            millisecond = padded[..3].parse().ok()?;
            index = fraction_end;
        }
    }
    if hour > 24 || minute > 59 || second > 59 {
        return None;
    }
    if hour == 24 && (minute != 0 || second != 0 || millisecond != 0) {
        return None;
    }
    let mut offset_ms: i64 = 0;
    match bytes.get(index) {
        None => {}
        Some(b'Z') | Some(b'z') => {
            index += 1;
        }
        Some(b'+') | Some(b'-') => {
            let sign: i64 = if bytes[index] == b'-' { -1 } else { 1 };
            let offset_hour = digits(index + 1, 2)?;
            index += 3;
            let mut offset_minute = 0i64;
            if bytes.get(index) == Some(&b':') {
                offset_minute = digits(index + 1, 2)?;
                index += 3;
            } else if bytes.get(index).is_some_and(|byte| byte.is_ascii_digit()) {
                offset_minute = digits(index, 2)?;
                index += 2;
            }
            if offset_hour > 23 || offset_minute > 59 {
                return None;
            }
            offset_ms = sign * (offset_hour * 3_600_000 + offset_minute * 60_000);
        }
        Some(_) => return None,
    }
    if index != bytes.len() {
        return None;
    }
    let days = days_from_civil(year, month, 1) + (day - 1);
    let time_ms = ((hour % 24) * 3600 + minute * 60 + second) * 1000 + millisecond;
    let day_adjust_ms = if hour == 24 { 86_400_000 } else { 0 };
    let total = days * 86_400_000 + time_ms + day_adjust_ms - offset_ms;
    Some(total as f64)
}

fn usage_window(bucket: &Map<String, Value>, requested_at: f64) -> Option<Map<String, Value>> {
    let remaining = bucket.get("remaining_fraction").and_then(Value::as_f64)?;
    if !remaining.is_finite() {
        return None;
    }
    let window_duration_mins = match bucket.get("window").and_then(Value::as_str) {
        Some("5h") => FIVE_HOUR_WINDOW_MINS,
        Some("weekly") => WEEKLY_WINDOW_MINS,
        _ => return None,
    };
    let reset_text = bucket.get("reset_time").and_then(Value::as_str);
    let reset = reset_text.and_then(parse_iso_ms).unwrap_or(f64::NAN);
    let untouched = remaining == 1.0
        && !bucket.contains_key("description")
        && (reset - requested_at - window_duration_mins * 60_000.0).abs() <= UNTOUCHED_RESET_TOLERANCE_MS;
    let used_percent = (100.0 - remaining * 100.0).clamp(0.0, 100.0);
    let resets_at = if reset.is_finite() && reset >= EARLIEST_RESET_MS && !untouched {
        Number::from_f64(reset / 1000.0).map_or(Value::Null, Value::Number)
    } else {
        Value::Null
    };
    let mut out = Map::new();
    out.insert(
        "usedPercent".to_string(),
        Number::from_f64(used_percent).map_or(Value::Null, Value::Number),
    );
    out.insert(
        "windowDurationMins".to_string(),
        Number::from_f64(window_duration_mins).map_or(Value::Null, Value::Number),
    );
    out.insert("resetsAt".to_string(), resets_at);
    Some(out)
}

fn binding_window<'a>(
    weekly: &'a Map<String, Value>,
    monthly: &'a Map<String, Value>,
) -> &'a Map<String, Value> {
    let used = |window: &Map<String, Value>| window.get("usedPercent").and_then(Value::as_f64).unwrap_or(f64::NAN);
    let resets = |window: &Map<String, Value>| {
        window
            .get("resetsAt")
            .and_then(Value::as_f64)
            .filter(|value| value.is_finite())
            .unwrap_or(f64::INFINITY)
    };
    let weekly_used = used(weekly);
    let monthly_used = used(monthly);
    if weekly_used >= 100.0 && monthly_used >= 100.0 {
        if resets(monthly) >= resets(weekly) {
            return monthly;
        }
        return weekly;
    }
    if monthly_used > weekly_used {
        monthly
    } else {
        weekly
    }
}

struct Family {
    key: String,
    fallback_name: String,
    models: Vec<String>,
}

fn bucket_family(id: &str, group_name: Option<&str>) -> Family {
    if let Some(rest) = id.strip_prefix("gemini-argon-") {
        let _ = rest;
        return Family {
            key: "gemini-argon".to_string(),
            fallback_name: "Gemini Argon".to_string(),
            models: vec!["gemini argon".to_string()],
        };
    }
    if id.starts_with("gemini-carbon-") {
        return Family {
            key: "gemini-carbon".to_string(),
            fallback_name: "Gemini Carbon".to_string(),
            models: vec!["gemini carbon".to_string()],
        };
    }
    if id.starts_with("gemini-") {
        return Family {
            key: "gemini".to_string(),
            fallback_name: "Gemini".to_string(),
            models: vec!["gemini".to_string()],
        };
    }
    if id.starts_with("3p-") {
        return Family {
            key: "3p".to_string(),
            fallback_name: "Claude & GPT".to_string(),
            models: vec!["claude".to_string(), "gpt".to_string()],
        };
    }
    let name = group_name
        .map(js_trim)
        .filter(|trimmed| !trimmed.is_empty())
        .map_or_else(|| id.to_string(), str::to_string);
    Family {
        key: format!("other:{name}"),
        fallback_name: name,
        models: Vec::new(),
    }
}

fn quota_groups(entries: &[Value], requested_at: f64) -> Vec<Value> {
    let mut order: Vec<String> = Vec::new();
    let mut groups: Vec<Map<String, Value>> = Vec::new();
    for entry in entries {
        let Some(entry_record) = entry.as_object() else {
            continue;
        };
        let entry_name = entry_record.get("name").and_then(Value::as_str);
        let buckets = match entry_record.get("buckets") {
            Some(Value::Array(items)) => items.clone(),
            _ => Vec::new(),
        };
        for bucket in &buckets {
            let Some(bucket_record) = bucket.as_object() else {
                continue;
            };
            let id = bucket_record
                .get("id")
                .and_then(Value::as_str)
                .map(js_trim)
                .filter(|trimmed| !trimmed.is_empty());
            let Some(id) = id else {
                continue;
            };
            if bucket_record.get("disabled") == Some(&Value::Bool(true)) {
                continue;
            }
            let Some(window) = usage_window(bucket_record, requested_at) else {
                continue;
            };
            let family = bucket_family(id, entry_name);
            let position = match order.iter().position(|key| *key == family.key) {
                Some(position) => position,
                None => {
                    order.push(family.key.clone());
                    let mut group = Map::new();
                    let group_name = entry_name
                        .map(js_trim)
                        .filter(|trimmed| !trimmed.is_empty())
                        .map_or_else(|| family.fallback_name.clone(), str::to_string);
                    group.insert("name".to_string(), Value::String(group_name));
                    group.insert(
                        "models".to_string(),
                        Value::Array(family.models.iter().cloned().map(Value::String).collect()),
                    );
                    group.insert("primary".to_string(), Value::Null);
                    group.insert("secondary".to_string(), Value::Null);
                    groups.push(group);
                    groups.len() - 1
                }
            };
            let is_primary = window
                .get("windowDurationMins")
                .and_then(Value::as_f64)
                == Some(FIVE_HOUR_WINDOW_MINS);
            let slot = if is_primary { "primary" } else { "secondary" };
            let current = groups[position]
                .get(slot)
                .and_then(Value::as_object)
                .cloned();
            let chosen = match current {
                Some(existing) => binding_window(&existing, &window).clone(),
                None => window,
            };
            groups[position].insert(slot.to_string(), Value::Object(chosen));
        }
    }
    groups.into_iter().map(Value::Object).collect()
}

fn decode_usage_groups(text: &str) -> Option<Vec<Value>> {
    let parsed: Value = serde_json::from_str(text).ok()?;
    let record = parsed.as_object()?;
    if record.get("status").and_then(Value::as_str) != Some("SUCCESS") {
        return None;
    }
    let command = record.get("command")?.as_object()?;
    if command.get("name").and_then(Value::as_str) != Some("usage") {
        return None;
    }
    let data = command.get("data")?.as_object()?;
    let groups = data.get("groups")?.as_array()?;
    for group in groups {
        let group_record = group.as_object()?;
        if let Some(name) = group_record.get("name")
            && !name.is_string()
        {
            return None;
        }
        if let Some(Value::Array(buckets)) = group_record.get("buckets") {
            for bucket in buckets {
                let bucket_record = bucket.as_object()?;
                for (key, expected) in [
                    ("id", "string"),
                    ("description", "string"),
                    ("window", "string"),
                    ("remaining_fraction", "number"),
                    ("reset_time", "string"),
                    ("disabled", "boolean"),
                ] {
                    if let Some(value) = bucket_record.get(key) {
                        let valid = matches!(
                            (expected, value),
                            ("string", Value::String(_))
                                | ("number", Value::Number(_))
                                | ("boolean", Value::Bool(_))
                        );
                        if !valid {
                            return None;
                        }
                    }
                }
            }
        } else if group_record.contains_key("buckets") {
            return None;
        }
    }
    Some(groups.clone())
}

fn ag_usage_window(
    remaining: Option<f64>,
    window: &str,
    reset_ms: Option<f64>,
    has_description: bool,
    requested_at: f64,
    five_hour_mins: f64,
    weekly_mins: f64,
    earliest_reset_ms: f64,
    tolerance_ms: f64,
) -> Option<Value> {
    let remaining = remaining?;
    if !remaining.is_finite() {
        return None;
    }
    let window_duration_mins = if window == "5h" {
        five_hour_mins
    } else if window == "weekly" {
        weekly_mins
    } else {
        return None;
    };
    let reset = reset_ms.unwrap_or(f64::NAN);
    let untouched = remaining == 1.0
        && !has_description
        && (reset - requested_at - window_duration_mins * 60_000.0).abs() <= tolerance_ms;
    let resets_at = if reset.is_finite() && reset >= earliest_reset_ms && !untouched {
        Value::from(reset / 1_000.0)
    } else {
        Value::Null
    };
    let used_percent = (100.0 - remaining * 100.0).clamp(0.0, 100.0);
    let mut out = Map::new();
    out.insert("usedPercent".to_string(), Value::from(used_percent));
    out.insert("windowDurationMins".to_string(), Value::from(window_duration_mins));
    out.insert("resetsAt".to_string(), resets_at);
    Some(Value::Object(out))
}

fn ag_bucket_family(id: &str, group_name: Option<&str>) -> (String, String, Vec<&'static str>) {
    if let Some(rest) = id.strip_prefix("gemini-argon-") {
        let _ = rest;
        return ("gemini-argon".to_string(), "Gemini Argon".to_string(), vec!["gemini argon"]);
    }
    if id.starts_with("gemini-carbon-") {
        return ("gemini-carbon".to_string(), "Gemini Carbon".to_string(), vec!["gemini carbon"]);
    }
    if id.starts_with("gemini-") {
        return ("gemini".to_string(), "Gemini".to_string(), vec!["gemini"]);
    }
    if id.starts_with("3p-") {
        return ("3p".to_string(), "Claude & GPT".to_string(), vec!["claude", "gpt"]);
    }
    let name = group_name
        .map(|text| text.trim())
        .filter(|text| !text.is_empty())
        .unwrap_or(id)
        .to_string();
    (format!("other:{}", name), name, Vec::new())
}

fn ag_window_used_percent(window: &Value) -> f64 {
    window.get("usedPercent").and_then(Value::as_f64).unwrap_or(0.0)
}

fn ag_window_resets_at(window: &Value) -> f64 {
    window
        .get("resetsAt")
        .and_then(Value::as_f64)
        .unwrap_or(f64::INFINITY)
}

fn ag_binding_window(first: Value, second: Value) -> Value {
    let first_used = ag_window_used_percent(&first);
    let second_used = ag_window_used_percent(&second);
    if first_used >= 100.0 && second_used >= 100.0 {
        if ag_window_resets_at(&second) >= ag_window_resets_at(&first) {
            second
        } else {
            first
        }
    } else if second_used > first_used {
        second
    } else {
        first
    }
}

fn ag_op_quota_groups(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let requested_at = record.get("requestedAt").and_then(Value::as_f64).unwrap_or(0.0);
    let five_hour_mins = record.get("fiveHourMins").and_then(Value::as_f64).unwrap_or(300.0);
    let weekly_mins = record.get("weeklyMins").and_then(Value::as_f64).unwrap_or(10_080.0);
    let earliest_reset_ms = record.get("earliestResetMs").and_then(Value::as_f64).unwrap_or(946_684_800_000.0);
    let tolerance_ms = record.get("toleranceMs").and_then(Value::as_f64).unwrap_or(60_000.0);
    let entries = record.get("entries").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut order: Vec<String> = Vec::new();
    let mut groups: Vec<(String, String, Vec<String>, Option<Value>, Option<Value>)> = Vec::new();
    for entry in &entries {
        let group_name = entry.get("name").and_then(Value::as_str);
        let buckets = entry.get("buckets").and_then(Value::as_array).cloned().unwrap_or_default();
        for bucket in &buckets {
            let id = bucket
                .get("id")
                .and_then(Value::as_str)
                .map(|text| text.trim())
                .filter(|text| !text.is_empty());
            let Some(id) = id else {
                continue;
            };
            if bucket.get("disabled") == Some(&Value::Bool(true)) {
                continue;
            }
            let remaining = bucket.get("remainingFraction").and_then(Value::as_f64);
            let window_text = bucket.get("window").and_then(Value::as_str).unwrap_or("");
            let reset_ms = bucket.get("resetMs").and_then(Value::as_f64);
            let has_description = bucket.get("description").map_or(false, |value| !value.is_null());
            let Some(window) = ag_usage_window(
                remaining,
                window_text,
                reset_ms,
                has_description,
                requested_at,
                five_hour_mins,
                weekly_mins,
                earliest_reset_ms,
                tolerance_ms,
            ) else {
                continue;
            };
            let (key, fallback_name, models) = ag_bucket_family(id, group_name);
            let position = match groups.iter().position(|(existing, _, _, _, _)| *existing == key) {
                Some(index) => index,
                None => {
                    let name = group_name
                        .map(|text| text.trim())
                        .filter(|text| !text.is_empty())
                        .unwrap_or(&fallback_name)
                        .to_string();
                    order.push(key.clone());
                    groups.push((key, name, models.iter().map(|text| text.to_string()).collect(), None, None));
                    groups.len() - 1
                }
            };
            let duration = window.get("windowDurationMins").and_then(Value::as_f64).unwrap_or(0.0);
            let group = &mut groups[position];
            if duration == five_hour_mins {
                group.3 = Some(match group.3.take() {
                    Some(existing) => ag_binding_window(existing, window),
                    None => window,
                });
            } else {
                group.4 = Some(match group.4.take() {
                    Some(existing) => ag_binding_window(existing, window),
                    None => window,
                });
            }
        }
    }
    let rendered: Vec<Value> = groups
        .into_iter()
        .map(|(_, name, models, primary, secondary)| {
            let mut out = Map::new();
            out.insert("name".to_string(), Value::String(name));
            out.insert(
                "models".to_string(),
                Value::Array(models.into_iter().map(Value::String).collect()),
            );
            out.insert("primary".to_string(), primary.unwrap_or(Value::Null));
            out.insert("secondary".to_string(), secondary.unwrap_or(Value::Null));
            Value::Object(out)
        })
        .collect();
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Array(rendered));
    Ok(Value::Object(result))
}

fn ag_op_bucket_family(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let id = record.get("id").and_then(Value::as_str).unwrap_or("");
    let group_name = record.get("groupName").and_then(Value::as_str);
    let (key, fallback_name, models) = ag_bucket_family(id, group_name);
    let mut out = Map::new();
    out.insert("key".to_string(), Value::String(key));
    out.insert("fallbackName".to_string(), Value::String(fallback_name));
    out.insert(
        "models".to_string(),
        Value::Array(models.into_iter().map(|text| Value::String(text.to_string())).collect()),
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn ag_op_usage_window(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let null_result = || {
        let mut result = Map::new();
        result.insert("value".to_string(), Value::Null);
        Ok(Value::Object(result))
    };
    let Some(remaining) = record.get("remaining").and_then(Value::as_f64) else {
        return null_result();
    };
    if !flag("remainingFinite") {
        return null_result();
    }
    let five = record.get("fiveHourMins").and_then(Value::as_i64).unwrap_or(0);
    let weekly = record.get("weeklyMins").and_then(Value::as_i64).unwrap_or(0);
    let duration = match text_of("window").as_str() {
        "5h" => Some(five),
        "weekly" => Some(weekly),
        _ => None,
    };
    let Some(duration) = duration else {
        return null_result();
    };
    let reset_valid = flag("resetValid");
    let reset_ms = record.get("resetMs").and_then(Value::as_f64).unwrap_or(f64::NAN);
    let requested_at = record.get("requestedAt").and_then(Value::as_f64).unwrap_or(0.0);
    let tolerance = record.get("toleranceMs").and_then(Value::as_f64).unwrap_or(0.0);
    let untouched = remaining == 1.0
        && flag("descriptionUndefined")
        && reset_valid
        && (reset_ms - requested_at - duration as f64 * 60_000.0).abs() <= tolerance;
    let earliest = record.get("earliestMs").and_then(Value::as_f64).unwrap_or(0.0);
    let mut out = Map::new();
    out.insert(
        "usedPercent".to_string(),
        Value::from((100.0 - remaining * 100.0).clamp(0.0, 100.0)),
    );
    out.insert("windowDurationMins".to_string(), Value::from(duration));
    out.insert(
        "resetsAt".to_string(),
        if reset_valid && reset_ms >= earliest && !untouched {
            Value::from(reset_ms / 1_000.0)
        } else {
            Value::Null
        },
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "usageWindow" => ag_op_usage_window(&request),
        "bucketFamily" => ag_op_bucket_family(&request),
        "quotaGroups" => ag_op_quota_groups(&request),
        "jsonTexts" => {
            let output = field_str(&request, "output").ok_or_else(invalid)?;
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Value::Array(json_texts(output).into_iter().map(Value::String).collect()),
            );
            Ok(Value::Object(result))
        }
        "answerRanPrompt" => {
            let output = field_str(&request, "output").ok_or_else(invalid)?;
            let mut ran = false;
            for text in json_texts(output) {
                let Ok(parsed) = serde_json::from_str::<Value>(&text) else {
                    continue;
                };
                let Some(record) = parsed.as_object() else {
                    continue;
                };
                let turns_valid = match record.get("num_turns") {
                    None => true,
                    Some(Value::Number(_)) => true,
                    Some(_) => false,
                };
                let conversation_valid = match record.get("conversation_id") {
                    None => true,
                    Some(Value::String(_)) => true,
                    Some(_) => false,
                };
                if !turns_valid || !conversation_valid {
                    continue;
                }
                let turns = record.get("num_turns").and_then(Value::as_f64).unwrap_or(0.0);
                let conversation = record
                    .get("conversation_id")
                    .and_then(Value::as_str)
                    .map(js_trim)
                    .unwrap_or("");
                if turns > 0.0 || !conversation.is_empty() {
                    ran = true;
                    break;
                }
            }
            bool_result(ran)
        }
        "usageGroups" => {
            let output = field_str(&request, "output").ok_or_else(invalid)?;
            let requested_at = request
                .get("requestedAt")
                .and_then(Value::as_f64)
                .ok_or_else(invalid)?;
            let mut found = None;
            for text in json_texts(output) {
                if let Some(groups) = decode_usage_groups(&text) {
                    found = Some(quota_groups(&groups, requested_at));
                    break;
                }
            }
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                found.map_or(Value::Null, Value::Array),
            );
            Ok(Value::Object(result))
        }
        "windowResetSince" => {
            let groups = request
                .get("groups")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let since = request.get("sinceMs").and_then(Value::as_f64).ok_or_else(invalid)? / 1000.0;
            let now = request.get("nowSeconds").and_then(Value::as_f64).ok_or_else(invalid)?;
            let mut reset = false;
            for group in groups {
                for slot in ["primary", "secondary"] {
                    if let Some(window) = group.get(slot).and_then(Value::as_object)
                        && let Some(resets_at) = window.get("resetsAt").and_then(Value::as_f64)
                        && resets_at > since
                        && resets_at <= now
                    {
                        reset = true;
                    }
                }
            }
            bool_result(reset)
        }
        "asksForSignIn" => {
            let output = field_str(&request, "output").ok_or_else(invalid)?;
            let prompts = string_array(&request, "prompts")?;
            bool_result(prompts.iter().any(|prompt| output.contains(prompt.as_str())))
        }
        "usageArgs" => {
            let has_usage = field_bool(&request, "hasUsage").unwrap_or(false);
            let value = if has_usage {
                string_array(&request, "usageArgs")?
            } else {
                let mut args = string_array(&request, "promptArgs")?;
                let flag = field_str(&request, "logFileFlag").ok_or_else(invalid)?;
                let log_path = field_str(&request, "logFilePath").ok_or_else(invalid)?;
                args.push(flag.to_string());
                args.push(log_path.to_string());
                args
            };
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Value::Array(value.into_iter().map(Value::String).collect()),
            );
            Ok(Value::Object(result))
        }
        "usageEnvironment" => {
            let home = field_str(&request, "home").ok_or_else(invalid)?;
            let windows = field_bool(&request, "windows").unwrap_or(false);
            let entries = request
                .get("entries")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let prefixes = string_array(&request, "droppedPrefixes")?;
            let dropped_names = string_array(&request, "droppedNames")?;
            let mut env = Map::new();
            for entry in entries {
                let pair = entry.as_array().ok_or_else(invalid)?;
                if pair.len() != 2 {
                    return Err(invalid());
                }
                let Some(name) = pair[0].as_str() else {
                    continue;
                };
                let Some(value) = pair[1].as_str() else {
                    continue;
                };
                let upper = name.to_uppercase();
                if prefixes.iter().any(|prefix| upper.starts_with(prefix.as_str()))
                    || dropped_names.iter().any(|dropped| dropped == &upper)
                {
                    continue;
                }
                env.insert(name.to_string(), Value::String(value.to_string()));
            }
            env.insert("HOME".to_string(), Value::String(home.to_string()));
            if windows {
                env.insert("USERPROFILE".to_string(), Value::String(home.to_string()));
            }
            env.insert(
                "AGY_CLI_FORCE_FILE_TOKEN_STORAGE".to_string(),
                Value::String("1".to_string()),
            );
            env.insert(
                "AGY_CLI_DISABLE_AUTO_UPDATE".to_string(),
                Value::String("true".to_string()),
            );
            env.insert(
                "SSH_CONNECTION".to_string(),
                Value::String(field_str(&request, "linkOnlySsh").unwrap_or("").to_string()),
            );
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Object(env));
            Ok(Value::Object(result))
        }
        "antigravityRateLimits" => {
            let groups = request
                .get("groups")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let model = field_str(&request, "model");
            let shown: Vec<Value> = groups
                .iter()
                .filter(|group| {
                    group.get("primary").is_some_and(|window| !window.is_null())
                        || group.get("secondary").is_some_and(|window| !window.is_null())
                })
                .cloned()
                .collect();
            let picked: Option<Value> = if model.is_some() {
                request
                    .get("modelMatchIndex")
                    .and_then(Value::as_u64)
                    .and_then(|index| shown.get(index as usize).cloned())
            } else {
                shown
                    .iter()
                    .find(|group| {
                        group
                            .get("models")
                            .and_then(Value::as_array)
                            .is_some_and(|models| models.iter().any(|model| model.as_str() == Some("gemini")))
                    })
                    .or_else(|| shown.first())
                    .cloned()
            };
            let Some(group) = picked else {
                let mut out = Map::new();
                out.insert("rateLimits".to_string(), Value::Null);
                out.insert("rateLimitsByLimitId".to_string(), Value::Null);
                return Ok(Value::Object(out));
            };
            let mut rate_limits = Map::new();
            rate_limits.insert("limitId".to_string(), Value::String("antigravity".to_string()));
            rate_limits.insert("primary".to_string(), group.get("primary").cloned().unwrap_or(Value::Null));
            rate_limits.insert("secondary".to_string(), group.get("secondary").cloned().unwrap_or(Value::Null));
            let mut out = Map::new();
            out.insert("rateLimits".to_string(), Value::Object(rate_limits));
            out.insert("rateLimitsByLimitId".to_string(), Value::Null);
            out.insert("groups".to_string(), Value::Array(shown));
            Ok(Value::Object(out))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_antigravity_usage_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_antigravity_usage_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
