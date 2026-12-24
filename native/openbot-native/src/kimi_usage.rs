use crate::js_text::{js_trim, js_trim_start};
use ring::digest::{SHA256, digest};
use serde_json::{Map, Value};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

#[derive(Clone, Copy, PartialEq)]
enum Section {
    Provider,
    Oauth,
    None,
}

fn parse_quoted(rest: &str) -> Option<String> {
    let mut chars = rest.chars();
    let quote = chars.next()?;
    if quote != '"' && quote != '\'' {
        return None;
    }
    let body = &rest[quote.len_utf8()..];
    let end = body.find(quote)?;
    Some(body[..end].to_string())
}

fn quoted_value(line: &str, name: &str) -> Option<String> {
    let rest = line.strip_prefix(name)?;
    let rest = js_trim_start(rest);
    let rest = rest.strip_prefix('=')?;
    parse_quoted(js_trim_start(rest))
}

fn inline_oauth_key(line: &str) -> Option<String> {
    let rest = line.strip_prefix("oauth")?;
    let rest = js_trim_start(rest);
    let rest = rest.strip_prefix('=')?;
    let rest = js_trim_start(rest);
    let rest = rest.strip_prefix('{')?;
    let bytes = rest.as_bytes();
    let mut result: Option<String> = None;
    let mut index = 0;
    while index + 3 <= bytes.len() {
        if &bytes[index..index + 3] == b"key" {
            let boundary = index == 0 || !(bytes[index - 1].is_ascii_alphanumeric() || bytes[index - 1] == b'_');
            if boundary {
                let after = js_trim_start(&rest[index + 3..]);
                if let Some(after_eq) = after.strip_prefix('=')
                    && let Some(value) = parse_quoted(js_trim_start(after_eq))
                {
                    result = Some(value);
                }
            }
        }
        index += 1;
    }
    result
}

fn header_matches(line: &str, oauth: bool) -> bool {
    let Some(rest) = line.strip_prefix('[') else {
        return false;
    };
    let Some(rest) = js_trim_start(rest).strip_prefix("providers.") else {
        return false;
    };
    let rest = if let Some(rest) = rest.strip_prefix("\"managed:kimi-code\"") {
        rest
    } else if let Some(rest) = rest.strip_prefix("'managed:kimi-code'") {
        rest
    } else {
        return false;
    };
    let rest = if oauth {
        let Some(rest) = rest.strip_prefix(".oauth") else {
            return false;
        };
        rest
    } else {
        rest
    };
    let Some(rest) = js_trim_start(rest).strip_prefix(']') else {
        return false;
    };
    let rest = js_trim_start(rest);
    rest.is_empty() || rest.starts_with('#')
}

fn managed_provider(config: &str) -> (Option<String>, Option<String>) {
    let mut section = Section::None;
    let mut base_url: Option<String> = None;
    let mut key: Option<String> = None;
    for raw in config.split('\n') {
        let line = js_trim(raw);
        if line.starts_with('[') {
            section = if header_matches(line, false) {
                Section::Provider
            } else if header_matches(line, true) {
                Section::Oauth
            } else {
                Section::None
            };
            continue;
        }
        match section {
            Section::Provider => {
                if base_url.is_none() {
                    base_url = quoted_value(line, "base_url");
                }
                if key.is_none() {
                    key = inline_oauth_key(line);
                }
            }
            Section::Oauth => {
                if key.is_none() {
                    key = quoted_value(line, "key");
                }
            }
            Section::None => {}
        }
    }
    (base_url, key)
}

fn credential_name(key: &str) -> Option<String> {
    let name = key.strip_prefix("oauth/").unwrap_or(key);
    if !name.is_empty() && !name.contains('/') && !name.contains('\\') && !name.starts_with('.') {
        Some(name.to_string())
    } else {
        None
    }
}

fn api_url(value: &str) -> Option<String> {
    let separator = value.find("://")?;
    if !value[..separator].eq_ignore_ascii_case("https") {
        return None;
    }
    let rest = &value[separator + 3..];
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let suffix = &rest[authority_end..];
    let hostport = match authority.rfind('@') {
        Some(at) => {
            let userinfo = &authority[..at];
            let (username, password) = match userinfo.split_once(':') {
                Some((user, pass)) => (user, pass),
                None => (userinfo, ""),
            };
            if !username.is_empty() || !password.is_empty() {
                return None;
            }
            &authority[at + 1..]
        }
        None => authority,
    };
    if hostport.is_empty() {
        return None;
    }
    let (host, port) = match hostport.rfind(':') {
        Some(colon) => {
            let port_text = &hostport[colon + 1..];
            let port = if port_text.is_empty() {
                None
            } else {
                if !port_text.bytes().all(|byte| byte.is_ascii_digit()) {
                    return None;
                }
                let parsed = port_text.parse::<u64>().ok()?;
                if parsed > 65_535 {
                    return None;
                }
                Some(parsed)
            };
            (&hostport[..colon], port)
        }
        None => (hostport, None),
    };
    if host.is_empty() {
        return None;
    }
    let hash_pos = suffix.find('#');
    if let Some(hash) = hash_pos
        && hash + 1 < suffix.len()
    {
        return None;
    }
    let query_end = hash_pos.unwrap_or(suffix.len());
    if let Some(query) = suffix[..query_end].find('?')
        && query + 1 < query_end
    {
        return None;
    }
    let path_end = suffix.find(['?', '#']).unwrap_or(suffix.len());
    let path = suffix[..path_end].trim_end_matches('/');
    let port_text = match port {
        Some(parsed) if parsed != 443 => format!(":{parsed}"),
        _ => String::new(),
    };
    Some(format!("https://{}{port_text}{path}", host.to_lowercase()))
}

#[derive(Clone)]
struct Window {
    used_percent: f64,
    duration_mins: Option<f64>,
    resets_at: Option<f64>,
}

fn window_json(window: &Window) -> Value {
    let mut out = Map::new();
    out.insert(
        "usedPercent".to_string(),
        serde_json::Number::from_f64(window.used_percent).map_or(Value::Null, Value::Number),
    );
    out.insert(
        "windowDurationMins".to_string(),
        window
            .duration_mins
            .and_then(serde_json::Number::from_f64)
            .map_or(Value::Null, Value::Number),
    );
    out.insert(
        "resetsAt".to_string(),
        window
            .resets_at
            .and_then(serde_json::Number::from_f64)
            .map_or(Value::Null, Value::Number),
    );
    Value::Object(out)
}

fn percent(value: f64) -> f64 {
    value.clamp(0.0, 100.0)
}

fn count_field(record: &Map<String, Value>, key: &str) -> Result<Option<f64>, ()> {
    match record.get(key) {
        None => Ok(None),
        Some(Value::Number(number)) => match number.as_f64() {
            Some(value) if value.is_finite() => Ok(Some(value)),
            _ => Err(()),
        },
        Some(Value::String(text)) => {
            let trimmed = js_trim(text);
            if trimmed.is_empty() {
                return Ok(Some(0.0));
            }
            match trimmed.parse::<f64>() {
                Ok(value) if value.is_finite() => Ok(Some(value)),
                _ => Err(()),
            }
        }
        Some(_) => Err(()),
    }
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let adjusted = if month <= 2 { year - 1 } else { year };
    let era = if adjusted >= 0 { adjusted } else { adjusted - 399 } / 400;
    let year_of_era = adjusted - era * 400;
    let month_prime = (month + 9) % 12;
    let day_of_year = (153 * month_prime + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn parse_iso_seconds(text: &str) -> Option<f64> {
    let bytes = text.as_bytes();
    if bytes.len() < 20 {
        return None;
    }
    let digits = |start: usize, len: usize| -> Option<i64> {
        let part = text.get(start..start + len)?;
        if !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        part.parse::<i64>().ok()
    };
    if bytes[4] != b'-' || bytes[7] != b'-' || bytes[10] != b'T' || bytes[13] != b':' || bytes[16] != b':' {
        return None;
    }
    let year = digits(0, 4)?;
    let month = digits(5, 2)?;
    let day = digits(8, 2)?;
    let hour = digits(11, 2)?;
    let minute = digits(14, 2)?;
    let second = digits(17, 2)?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || hour > 24 || minute > 59 || second > 59 {
        return None;
    }
    let mut index = 19;
    let mut millis: i64 = 0;
    if bytes.get(index) == Some(&b'.') {
        index += 1;
        let start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if index == start {
            return None;
        }
        let fraction = &text[start..(start + 3).min(index)];
        let mut padded = fraction.to_string();
        while padded.len() < 3 {
            padded.push('0');
        }
        millis = padded.parse::<i64>().ok()?;
    }
    let offset_seconds: i64 = match bytes.get(index) {
        Some(b'Z') => {
            index += 1;
            0
        }
        Some(b'+' | b'-') => {
            let sign: i64 = if bytes[index] == b'-' { -1 } else { 1 };
            index += 1;
            let tz_hour = digits(index, 2)?;
            index += 2;
            let tz_minute = if bytes.get(index) == Some(&b':') {
                index += 1;
                digits(index, 2)?
            } else {
                digits(index, 2)?
            };
            index += 2;
            if tz_hour > 23 || tz_minute > 59 {
                return None;
            }
            sign * (tz_hour * 3_600 + tz_minute * 60)
        }
        _ => return None,
    };
    if index != bytes.len() {
        return None;
    }
    if hour == 24 && (minute != 0 || second != 0 || millis != 0) {
        return None;
    }
    let days = days_from_civil(year, month, 1) + (day - 1);
    let seconds = days * 86_400 + hour * 3_600 + minute * 60 + second - offset_seconds;
    Some((seconds * 1_000 + millis) as f64 / 1_000.0)
}

fn resets_at_field(record: &Map<String, Value>, key: &str) -> Result<Option<f64>, ()> {
    match record.get(key) {
        None => Ok(None),
        Some(Value::String(text)) => Ok(parse_iso_seconds(text)),
        Some(_) => Err(()),
    }
}

fn detail_window(value: Option<&Value>, duration_mins: Option<f64>) -> Option<Window> {
    let record = value.and_then(Value::as_object)?;
    let limit = count_field(record, "limit").ok()??;
    let used = count_field(record, "used").ok()?;
    let remaining = count_field(record, "remaining").ok()?;
    let resets_at = resets_at_field(record, "resetTime").ok()?;
    let spent = used.or_else(|| remaining.map(|r| limit - r))?;
    if limit <= 0.0 {
        return None;
    }
    Some(Window {
        used_percent: percent(spent / limit * 100.0),
        duration_mins,
        resets_at,
    })
}

fn ratio_window(value: Option<&Value>, duration_mins: f64) -> Option<Window> {
    let record = value.and_then(Value::as_object)?;
    let used_ratio = count_field(record, "used_ratio").ok()??;
    let resets_at = resets_at_field(record, "reset_time").ok()?;
    Some(Window {
        used_percent: percent(used_ratio * 100.0),
        duration_mins: Some(duration_mins),
        resets_at,
    })
}

fn time_unit_mins(unit: &str) -> Option<f64> {
    match unit {
        "TIME_UNIT_MINUTE" => Some(1.0),
        "TIME_UNIT_HOUR" => Some(60.0),
        "TIME_UNIT_DAY" => Some(1_440.0),
        _ => None,
    }
}

fn rolling_window(items: &[Value]) -> Option<Window> {
    let mut shortest: Option<Window> = None;
    for item in items {
        let record = item.as_object();
        let window_record = record
            .and_then(|entry| entry.get("window"))
            .and_then(Value::as_object);
        let mins: Option<f64> = window_record.and_then(|window| {
            let duration = count_field(window, "duration").ok()??;
            let unit = window.get("timeUnit").and_then(Value::as_str)?;
            time_unit_mins(unit).map(|factor| duration * factor)
        });
        let detail_value = record
            .and_then(|entry| entry.get("detail"))
            .filter(|detail| detail.as_object().is_some())
            .unwrap_or(item);
        if let Some(reading) = detail_window(Some(detail_value), mins) {
            let better = match &shortest {
                None => true,
                Some(current) => mins.unwrap_or(f64::INFINITY) < current.duration_mins.unwrap_or(f64::INFINITY),
            };
            if better {
                shortest = Some(reading);
            }
        }
    }
    shortest
}

fn get_record<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    let record = value.as_object()?;
    let inner = record.get(key)?;
    inner.as_object()?;
    Some(inner)
}

fn get_array<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value
        .as_object()
        .and_then(|record| record.get(key))
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn binding_is_monthly(weekly: &Window, monthly: &Window) -> bool {
    if weekly.used_percent >= 100.0 && monthly.used_percent >= 100.0 {
        return monthly.resets_at.unwrap_or(f64::INFINITY) >= weekly.resets_at.unwrap_or(f64::INFINITY);
    }
    monthly.used_percent > weekly.used_percent
}

fn rate_limits(value: &Value) -> Value {
    let usages = get_record(value, "usages");
    let limits = get_array(value, "limits");
    let primary =
        rolling_window(limits).or_else(|| ratio_window(usages.and_then(|record| record.get("limit_5h")), 300.0));
    let weekly = detail_window(get_record(value, "usage"), Some(10_080.0))
        .or_else(|| ratio_window(usages.and_then(|record| record.get("limit_7d")), 10_080.0));
    let monthly = ratio_window(usages.and_then(|record| record.get("limit_month_total")), 43_200.0);
    let (secondary, tertiary) = match (&weekly, &monthly) {
        (Some(week), Some(month)) => {
            if binding_is_monthly(week, month) {
                (Some(month.clone()), Some(week.clone()))
            } else {
                (Some(week.clone()), Some(month.clone()))
            }
        }
        (Some(week), None) => (Some(week.clone()), None),
        (None, Some(month)) => (Some(month.clone()), None),
        (None, None) => (None, None),
    };
    let mut result = Map::new();
    if primary.is_none() && secondary.is_none() {
        result.insert("rateLimits".to_string(), Value::Null);
        result.insert("rateLimitsByLimitId".to_string(), Value::Null);
        return Value::Object(result);
    }
    let mut limits_out = Map::new();
    limits_out.insert("limitId".to_string(), Value::String("kimi".to_string()));
    limits_out.insert("primary".to_string(), primary.as_ref().map_or(Value::Null, window_json));
    limits_out.insert(
        "secondary".to_string(),
        secondary.as_ref().map_or(Value::Null, window_json),
    );
    result.insert("rateLimits".to_string(), Value::Object(limits_out));
    if let Some(tertiary_window) = &tertiary {
        result.insert("tertiary".to_string(), window_json(tertiary_window));
    }
    result.insert("rateLimitsByLimitId".to_string(), Value::Null);
    Value::Object(result)
}

fn decode_token(text: &str) -> Value {
    let Ok(parsed) = serde_json::from_str::<Value>(text) else {
        return Value::Null;
    };
    let Some(record) = parsed.as_object() else {
        return Value::Null;
    };
    let Some(access_token) = record
        .get("access_token")
        .and_then(Value::as_str)
        .filter(|item| !item.is_empty())
    else {
        return Value::Null;
    };
    let refresh_token = match record.get("refresh_token") {
        None | Some(Value::Null) => Value::Null,
        Some(Value::String(item)) => Value::String(item.clone()),
        Some(_) => return Value::Null,
    };
    let expires_at = match record.get("expires_at") {
        None => Value::Null,
        Some(Value::Number(number)) => match number.as_f64() {
            Some(value) if value.is_finite() => {
                serde_json::Number::from_f64(value).map_or(Value::Null, Value::Number)
            }
            _ => return Value::Null,
        },
        Some(_) => return Value::Null,
    };
    let mut token = Map::new();
    token.insert("accessToken".to_string(), Value::String(access_token.to_string()));
    token.insert("refreshToken".to_string(), refresh_token);
    token.insert("expiresAt".to_string(), expires_at);
    Value::Object(token)
}

fn join_normalized(root: &str, rest: &str) -> String {
    let combined = if root.is_empty() {
        rest.to_string()
    } else if root.ends_with('/') {
        format!("{root}{rest}")
    } else {
        format!("{root}/{rest}")
    };
    let absolute = combined.starts_with('/');
    let mut parts: Vec<&str> = Vec::new();
    for part in combined.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if matches!(parts.last(), Some(last) if *last != "..") {
                    parts.pop();
                } else if !absolute {
                    parts.push("..");
                }
            }
            other => parts.push(other),
        }
    }
    if absolute {
        format!("/{}", parts.join("/"))
    } else if parts.is_empty() {
        ".".to_string()
    } else {
        parts.join("/")
    }
}

fn home_directory(share_dir: Option<&str>, code_home: Option<&str>, home: &str, python: bool) -> String {
    let env_value = if python { share_dir } else { code_home };
    let trimmed = js_trim(env_value.unwrap_or(""));
    if !trimmed.is_empty() {
        return trimmed.to_string();
    }
    join_normalized(home, if python { ".kimi" } else { ".kimi-code" })
}

fn decimal_count_ok(text: &str) -> bool {
    let bytes = text.as_bytes();
    let mut index = 0usize;
    if index < bytes.len() && matches!(bytes[index], b'+' | b'-') {
        index += 1;
    }
    let int_start = index;
    while index < bytes.len() && bytes[index].is_ascii_digit() {
        index += 1;
    }
    let mut digits = index - int_start;
    if index < bytes.len() && bytes[index] == b'.' {
        index += 1;
        let frac_start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        digits += index - frac_start;
    }
    if digits == 0 {
        return false;
    }
    if index < bytes.len() && matches!(bytes[index], b'e' | b'E') {
        index += 1;
        if index < bytes.len() && matches!(bytes[index], b'+' | b'-') {
            index += 1;
        }
        let exp_start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if index == exp_start {
            return false;
        }
    }
    index == bytes.len()
}

fn strict_iso_ok(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() < 20 {
        return false;
    }
    let digits = |start: usize, len: usize| -> Option<u32> {
        let part = text.get(start..start + len)?;
        if !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        part.parse::<u32>().ok()
    };
    if bytes[4] != b'-' || bytes[7] != b'-' || bytes[10] != b'T' || bytes[13] != b':' || bytes[16] != b':' {
        return false;
    }
    let Some(year) = digits(0, 4) else { return false; };
    let Some(month) = digits(5, 2) else { return false; };
    let Some(day) = digits(8, 2) else { return false; };
    let Some(hour) = digits(11, 2) else { return false; };
    let Some(minute) = digits(14, 2) else { return false; };
    let Some(second) = digits(17, 2) else { return false; };
    let _ = year;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 24
        || minute > 59
        || second > 59
    {
        return false;
    }
    let mut index = 19usize;
    let mut fractional_zero = true;
    if bytes.get(index) == Some(&b'.') {
        index += 1;
        let start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            if bytes[index] != b'0' {
                fractional_zero = false;
            }
            index += 1;
        }
        if index == start {
            return false;
        }
    }
    match bytes.get(index) {
        Some(b'Z') => {
            index += 1;
        }
        Some(b'+') | Some(b'-') => {
            index += 1;
            let Some(tz_hour) = digits(index, 2) else { return false; };
            index += 2;
            if bytes.get(index) == Some(&b':') {
                index += 1;
            }
            let Some(tz_minute) = digits(index, 2) else { return false; };
            index += 2;
            if tz_hour > 23 || tz_minute > 59 {
                return false;
            }
        }
        _ => return false,
    }
    if index != bytes.len() {
        return false;
    }
    hour < 24 || (minute == 0 && second == 0 && fractional_zero)
}

fn api_url_gate_fails(value: &str) -> bool {
    if !value.is_ascii() {
        return true;
    }
    let lowered = value.to_ascii_lowercase();
    if !(lowered.starts_with("http://") || lowered.starts_with("https://")) {
        return true;
    }
    if value.chars().any(|character| {
        let code = character as u32;
        code <= 0x20 || code == 0x7f
    }) {
        return true;
    }
    if value.contains('\\') || value.contains('[') {
        return true;
    }
    let bytes = value.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'/' {
            let rest = &value[index + 1..];
            if rest == "." || rest == ".." || rest.starts_with("./") || rest.starts_with("../") {
                return true;
            }
        }
        index += 1;
    }
    let separator = value.find("://").unwrap_or(0);
    let rest = &value[separator + 3..];
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    rest[..authority_end].contains('%')
}

fn rate_limits_gate_fails(value: &Value) -> bool {
    let count_keys = ["limit", "used", "remaining", "used_ratio", "duration"];
    let mut stack: Vec<&Value> = vec![value];
    let mut seen = 0usize;
    while let Some(current) = stack.pop() {
        seen += 1;
        if seen > 10_000 {
            return true;
        }
        if let Some(items) = current.as_array() {
            for item in items {
                stack.push(item);
            }
            continue;
        }
        let Some(record) = current.as_object() else {
            continue;
        };
        for (key, entry) in record {
            if count_keys.contains(&key.as_str())
                && let Some(text) = entry.as_str()
            {
                let trimmed = js_trim(text);
                if !trimmed.is_empty() && !decimal_count_ok(trimmed) {
                    return true;
                }
            }
            if (key == "resetTime" || key == "reset_time")
                && let Some(text) = entry.as_str()
                && !strict_iso_ok(text)
            {
                return true;
            }
            stack.push(entry);
        }
    }
    false
}

fn sha256_hex(input: &str) -> String {
    let hashed = digest(&SHA256, input.as_bytes());
    let mut hex = String::with_capacity(64);
    for byte in hashed.as_ref() {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

fn dispatch(request: &Value) -> Option<Value> {
    let record = request.as_object()?;
    let op = record.get("op").and_then(Value::as_str)?;
    let mut result = Map::new();
    match op {
        "managedProvider" => {
            let config = record.get("config").and_then(Value::as_str)?;
            let (base_url, key) = managed_provider(config);
            result.insert("baseUrl".to_string(), base_url.map_or(Value::Null, Value::String));
            result.insert("key".to_string(), key.map_or(Value::Null, Value::String));
        }
        "apiUrl" => {
            let base_url = record.get("baseUrl").and_then(Value::as_str)?;
            if api_url_gate_fails(base_url) {
                return None;
            }
            result.insert("apiUrl".to_string(), api_url(base_url).map_or(Value::Null, Value::String));
        }
        "rateLimits" => {
            let value = record.get("value").unwrap_or(&Value::Null);
            if rate_limits_gate_fails(value) {
                return None;
            }
            result.insert("result".to_string(), rate_limits(value));
        }
        "decodeToken" => {
            let text = record.get("text").and_then(Value::as_str)?;
            result.insert("token".to_string(), decode_token(text));
        }
        "homeDirectory" => {
            let home = record.get("home").and_then(Value::as_str)?;
            let python = record.get("python").and_then(Value::as_bool)?;
            let share_dir = match record.get("shareDir") {
                Some(Value::Null) | None => None,
                Some(Value::String(item)) => Some(item.as_str()),
                Some(_) => return None,
            };
            let code_home = match record.get("codeHome") {
                Some(Value::Null) | None => None,
                Some(Value::String(item)) => Some(item.as_str()),
                Some(_) => return None,
            };
            result.insert(
                "homeDir".to_string(),
                Value::String(home_directory(share_dir, code_home, home, python)),
            );
        }
        "joinPath" => {
            let base = record.get("base").and_then(Value::as_str)?;
            let parts = record.get("parts").and_then(Value::as_array)?;
            let mut path = base.to_string();
            for part in parts {
                let part = part.as_str()?;
                path = join_normalized(&path, part);
            }
            result.insert("path".to_string(), Value::String(path));
        }
        "credentialName" => {
            let key = record.get("key").and_then(Value::as_str)?;
            result.insert("name".to_string(), credential_name(key).map_or(Value::Null, Value::String));
        }
        "tokenHash" => {
            let refresh = record.get("refreshToken").and_then(Value::as_str);
            let access = record.get("accessToken").and_then(Value::as_str)?;
            let token = refresh.unwrap_or(access);
            result.insert("value".to_string(), Value::String(sha256_hex(token)));
        }
        _ => return None,
    }
    Some(Value::Object(result))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_kimi_usage_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| {
        let text = unsafe { CStr::from_ptr(input) }.to_str().ok()?;
        let request: Value = serde_json::from_str(text).ok()?;
        let response = dispatch(&request)?;
        CString::new(response.to_string()).ok().map(CString::into_raw)
    });
    caught.ok().flatten().unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn managed_provider_api_url_and_credential_name() {
        let config = "[providers.\"managed:kimi-code\"]\nbase_url = \"https://API.Kimi.com/coding/v1/\"\noauth = { key = \"oauth/kimi-code\" }\n";
        let resp = dispatch(&serde_json::json!({ "op": "managedProvider", "config": config })).unwrap();
        assert_eq!(resp["baseUrl"], "https://API.Kimi.com/coding/v1/");
        assert_eq!(resp["key"], "oauth/kimi-code");

        let url = dispatch(&serde_json::json!({ "op": "apiUrl", "baseUrl": "https://API.Kimi.com:443/coding/v1/" })).unwrap();
        assert_eq!(url["apiUrl"], "https://api.kimi.com/coding/v1");

        let cred = dispatch(&serde_json::json!({ "op": "credentialName", "key": "oauth/kimi-code" })).unwrap();
        assert_eq!(cred["name"], "kimi-code");
    }

    #[test]
    fn rate_limits_decode_token_and_token_hash() {
        let limits = dispatch(&serde_json::json!({
            "op": "rateLimits",
            "value": {
                "limits": [{
                    "window": { "duration": 5, "timeUnit": "TIME_UNIT_HOUR" },
                    "detail": { "limit": 100, "used": 25, "resetTime": "2026-12-14T00:00:00Z" }
                }],
                "usages": {
                    "limit_7d": { "used_ratio": 0.4, "reset_time": "2026-12-20T00:00:00Z" },
                    "limit_month_total": { "used_ratio": 0.8, "reset_time": "2027-01-01T00:00:00Z" }
                }
            }
        }))
        .unwrap();
        assert_eq!(limits["result"]["rateLimits"]["primary"]["usedPercent"], 25.0);
        assert_eq!(limits["result"]["rateLimits"]["secondary"]["usedPercent"], 80.0);
        assert_eq!(limits["result"]["tertiary"]["usedPercent"], 40.0);

        let token = dispatch(&serde_json::json!({
            "op": "decodeToken",
            "text": "{\"access_token\":\"abc\",\"refresh_token\":\"ref\",\"expires_at\":1700000000}"
        }))
        .unwrap();
        assert_eq!(token["token"]["accessToken"], "abc");

        let hashed = dispatch(&serde_json::json!({
            "op": "tokenHash",
            "accessToken": "abc",
            "refreshToken": "ref"
        }))
        .unwrap();
        assert_eq!(hashed["value"].as_str().unwrap().len(), 64);
    }
}
