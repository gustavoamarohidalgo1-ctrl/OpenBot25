use serde_json::{Map, Number, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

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

fn nullable_string_result(value: Option<String>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value.map_or(Value::Null, Value::String));
    Ok(Value::Object(result))
}

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn object_or_null_result(value: Option<Map<String, Value>>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value.map_or(Value::Null, Value::Object));
    Ok(Value::Object(result))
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

fn js_number(text: &str) -> Option<f64> {
    let trimmed = js_trim(text);
    if trimmed.is_empty() {
        return Some(0.0);
    }
    if let Some(hex) = trimmed.strip_prefix("0x").or_else(|| trimmed.strip_prefix("0X")) {
        if hex.is_empty() || !hex.chars().all(|ch| ch.is_ascii_hexdigit()) {
            return None;
        }
        return i64::from_str_radix(hex, 16).ok().map(|value| value as f64);
    }
    trimmed.parse::<f64>().ok().filter(|value| value.is_finite())
}

fn int64_field(record: &Map<String, Value>, key: &str) -> Option<Option<f64>> {
    match record.get(key) {
        None => Some(None),
        Some(Value::Number(number)) => number.as_f64().filter(|value| value.is_finite()).map(Some),
        Some(Value::String(text)) => js_number(text).map(Some),
        Some(_) => None,
    }
}

fn finite_field(record: &Map<String, Value>, key: &str) -> Option<Option<f64>> {
    match record.get(key) {
        None => Some(None),
        Some(Value::Number(number)) => number.as_f64().filter(|value| value.is_finite()).map(Some),
        Some(_) => None,
    }
}

fn cursor_window(used: Option<f64>, duration_mins: Option<f64>, resets_at: Option<f64>) -> Option<Map<String, Value>> {
    let used = used?;
    let mut out = Map::new();
    out.insert(
        "usedPercent".to_string(),
        Number::from_f64(used.clamp(0.0, 100.0)).map_or(Value::Null, Value::Number),
    );
    out.insert(
        "windowDurationMins".to_string(),
        duration_mins.map_or(Value::Null, |value| {
            Number::from_f64(value).map_or(Value::Null, Value::Number)
        }),
    );
    out.insert(
        "resetsAt".to_string(),
        resets_at.map_or(Value::Null, |value| {
            Number::from_f64(value).map_or(Value::Null, Value::Number)
        }),
    );
    Some(out)
}

fn no_usage_result() -> Map<String, Value> {
    let mut out = Map::new();
    out.insert("rateLimits".to_string(), Value::Null);
    out.insert("rateLimitsByLimitId".to_string(), Value::Null);
    out
}

fn cursor_rate_limits(request: &Value) -> Result<Value, String> {
    let value = request.get("value").cloned().unwrap_or(Value::Null);
    let merged = field_bool(request, "merged").unwrap_or(false);
    let Some(period_record) = value.as_object() else {
        return Ok(Value::Object(no_usage_result()));
    };
    let (Some(start_opt), Some(end_opt)) = (int64_field(period_record, "billingCycleStart"), int64_field(period_record, "billingCycleEnd")) else {
        return Ok(Value::Object(no_usage_result()));
    };
    let plan_record = value
        .get("planUsage")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let (Some(auto_opt), Some(api_opt), Some(total_opt)) = (
        finite_field(&plan_record, "autoPercentUsed"),
        finite_field(&plan_record, "apiPercentUsed"),
        finite_field(&plan_record, "totalPercentUsed"),
    ) else {
        return Ok(Value::Object(no_usage_result()));
    };
    let duration_mins = match (start_opt, end_opt) {
        (Some(start), Some(end)) if end > start => Some((end - start) / 60_000.0).map(|value| value.round()),
        _ => None,
    };
    let resets_at = end_opt.filter(|end| *end != 0.0).map(|end| end / 1000.0);
    let split = !merged && (auto_opt.is_some() || api_opt.is_some());
    let primary = cursor_window(if split { auto_opt } else { total_opt }, duration_mins, resets_at);
    let secondary = if split {
        cursor_window(api_opt, duration_mins, resets_at)
    } else {
        None
    };
    let tertiary = if split {
        cursor_window(total_opt, duration_mins, resets_at)
    } else {
        None
    };
    if primary.is_none() && secondary.is_none() {
        return Ok(Value::Object(no_usage_result()));
    }
    let mut rate_limits = Map::new();
    rate_limits.insert("limitId".to_string(), Value::String("cursor".to_string()));
    rate_limits.insert("primary".to_string(), primary.map_or(Value::Null, Value::Object));
    rate_limits.insert("secondary".to_string(), secondary.map_or(Value::Null, Value::Object));
    let mut out = Map::new();
    out.insert("rateLimits".to_string(), Value::Object(rate_limits));
    out.insert("rateLimitsByLimitId".to_string(), Value::Null);
    if let Some(tertiary) = tertiary {
        out.insert("tertiary".to_string(), Value::Object(tertiary));
    }
    if merged {
        out.insert("sharedQuotaWith".to_string(), Value::String("grok".to_string()));
    }
    Ok(Value::Object(out))
}

fn usage_window_opencode(window: Option<&Map<String, Value>>, duration_mins: f64) -> Option<Map<String, Value>> {
    let record = window?;
    let percent = record.get("percent").and_then(Value::as_f64).filter(|value| value.is_finite())?;
    let resets_text = match record.get("resetsAt") {
        Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        _ => return None,
    };
    let resets_ms = resets_text.as_deref().and_then(parse_iso_ms).unwrap_or(f64::NAN);
    let mut out = Map::new();
    out.insert(
        "usedPercent".to_string(),
        Number::from_f64(percent.clamp(0.0, 100.0)).map_or(Value::Null, Value::Number),
    );
    out.insert(
        "windowDurationMins".to_string(),
        Number::from_f64(duration_mins).map_or(Value::Null, Value::Number),
    );
    out.insert(
        "resetsAt".to_string(),
        if resets_ms.is_finite() {
            Number::from_f64(resets_ms / 1000.0).map_or(Value::Null, Value::Number)
        } else {
            Value::Null
        },
    );
    Some(out)
}

fn binding_choice<'a>(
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

fn opencode_go_rate_limits(request: &Value) -> Result<Value, String> {
    let value = request.get("value").cloned().unwrap_or(Value::Null);
    let usage = value.get("usage").and_then(Value::as_object);
    let sub = |key: &str| usage.and_then(|record| record.get(key)).and_then(Value::as_object);
    let rolling = usage_window_opencode(sub("rolling"), 300.0);
    let weekly = usage_window_opencode(sub("weekly"), 10_080.0);
    let monthly = usage_window_opencode(sub("monthly"), 43_200.0);
    let secondary: Option<Map<String, Value>> = match (&weekly, &monthly) {
        (Some(weekly_window), Some(monthly_window)) => Some(binding_choice(weekly_window, monthly_window).clone()),
        (Some(weekly_window), None) => Some(weekly_window.clone()),
        (None, Some(monthly_window)) => Some(monthly_window.clone()),
        (None, None) => None,
    };
    if rolling.is_none() && secondary.is_none() {
        return Ok(Value::Object(no_usage_result()));
    }
    let tertiary: Option<Map<String, Value>> = match (&weekly, &monthly, &secondary) {
        (Some(weekly_window), Some(monthly_window), Some(chosen)) => {
            if chosen == weekly_window {
                Some(monthly_window.clone())
            } else {
                Some(weekly_window.clone())
            }
        }
        _ => None,
    };
    let mut rate_limits = Map::new();
    rate_limits.insert("limitId".to_string(), Value::String("opencode".to_string()));
    rate_limits.insert("primary".to_string(), rolling.map_or(Value::Null, Value::Object));
    rate_limits.insert("secondary".to_string(), secondary.map_or(Value::Null, Value::Object));
    let mut out = Map::new();
    out.insert("rateLimits".to_string(), Value::Object(rate_limits));
    if let Some(tertiary) = tertiary {
        out.insert("tertiary".to_string(), Value::Object(tertiary));
    }
    out.insert("rateLimitsByLimitId".to_string(), Value::Null);
    Ok(Value::Object(out))
}

fn served_by_console(server: Option<&Value>, console_url: &str) -> Result<bool, String> {
    let Some(Value::String(text)) = server else {
        return Ok(true);
    };
    let Some((scheme, rest)) = text.split_once("://") else {
        return Ok(false);
    };
    if scheme.is_empty() || !scheme.chars().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '+' | '-' | '.')) {
        return Ok(false);
    }
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let host_port = authority.rsplit('@').next().unwrap_or("");
    if host_port.is_empty() || host_port.contains(' ') {
        return Ok(false);
    }
    if host_port.starts_with('[') {
        return Ok(false);
    }
    let (host, port): (&str, Option<u16>) = if let Some((host_part, port_text)) = host_port.rsplit_once(':') {
        if port_text.is_empty() || !port_text.bytes().all(|byte| byte.is_ascii_digit()) {
            return Ok(false);
        }
        (host_part, port_text.parse::<u16>().ok())
    } else {
        (host_port, None)
    };
    if host.is_empty() {
        return Ok(false);
    }
    let scheme_lower = scheme.to_lowercase();
    let default_port = match scheme_lower.as_str() {
        "https" => Some(443),
        "http" => Some(80),
        _ => None,
    };
    let port_suffix = match port {
        Some(value) if Some(value) != default_port => format!(":{value}"),
        _ => String::new(),
    };
    let origin = format!("{scheme_lower}://{}{port_suffix}", host.to_lowercase());
    let after_authority = &rest[authority_end..];
    let pathname_end = after_authority.find(['?', '#']).unwrap_or(after_authority.len());
    let pathname = if authority_end >= rest.len() {
        "/"
    } else {
        let slice = &after_authority[..pathname_end];
        if slice.is_empty() {
            "/"
        } else {
            slice
        }
    };
    let trimmed_path = pathname.trim_end_matches('/');
    Ok(format!("{origin}{trimmed_path}") == console_url)
}

fn resolve_path(from: &str, to: &str) -> String {
    let joined = if to.starts_with('/') {
        to.to_string()
    } else if from.ends_with('/') {
        format!("{from}{to}")
    } else {
        format!("{from}/{to}")
    };
    let absolute = joined.starts_with('/');
    let mut segments: Vec<&str> = Vec::new();
    for segment in joined.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                if segments.last().is_some_and(|last| *last != "..") {
                    segments.pop();
                } else if !absolute {
                    segments.push(segment);
                }
            }
            other => segments.push(other),
        }
    }
    let joined_segments = segments.join("/");
    if absolute {
        if joined_segments.is_empty() {
            "/".to_string()
        } else {
            format!("/{joined_segments}")
        }
    } else if joined_segments.is_empty() {
        ".".to_string()
    } else {
        joined_segments
    }
}

fn pu_op_cursor_auth_file(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let sep = text_of("separator");
    let joined = |parts: &[String]| parts.join(sep.as_str());
    let path = match text_of("platform").as_str() {
        "win32" => joined(&[text_of("appData"), "Cursor".to_string(), "auth.json".to_string()]),
        "darwin" => joined(&[text_of("home"), ".cursor".to_string(), "auth.json".to_string()]),
        _ => joined(&[text_of("xdgConfigHome"), "cursor".to_string(), "auth.json".to_string()]),
    };
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(path));
    Ok(Value::Object(result))
}

fn auth_providers_from_text(text: &str) -> Vec<String> {
    let Ok(Value::Object(records)) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (provider, entry) in records {
        let Some(record) = entry.as_object() else {
            continue;
        };
        if record.get("type").and_then(Value::as_str).is_some() {
            out.push(provider);
        }
    }
    out
}

fn stored_key_from_text(request: &Value) -> Result<Value, String> {
    let text = match request.get("text") {
        Some(Value::String(text)) => Some(text.as_str()),
        Some(Value::Null) | None => None,
        _ => return Err(invalid()),
    };
    let console_mode = field_bool(request, "consoleMode").ok_or_else(invalid)?;
    let console_url = field_str(request, "consoleUrl").ok_or_else(invalid)?;
    let Some(text) = text else {
        return nullable_string_result(None);
    };
    let Ok(parsed) = serde_json::from_str::<Value>(text) else {
        return nullable_string_result(None);
    };
    let Some(record) = parsed.as_object() else {
        return nullable_string_result(None);
    };
    if record.get("type").and_then(Value::as_str) != Some("key") {
        return nullable_string_result(None);
    }
    let Some(key) = record.get("key").and_then(Value::as_str) else {
        return nullable_string_result(None);
    };
    let metadata = match record.get("metadata") {
        None | Some(Value::Null) => None,
        Some(Value::Object(metadata)) => Some(metadata),
        Some(_) => return nullable_string_result(None),
    };
    let server = metadata.and_then(|record| record.get("server"));
    if console_mode && !served_by_console(server, console_url)? {
        return nullable_string_result(None);
    }
    let trimmed = js_trim(key);
    if trimmed.is_empty() {
        nullable_string_result(None)
    } else {
        nullable_string_result(Some(trimmed.to_string()))
    }
}

fn refusal_status_from_text(request: &Value) -> Result<Value, String> {
    let text = match request.get("text") {
        Some(Value::String(text)) => Some(text.as_str()),
        Some(Value::Null) | None => None,
        _ => return Err(invalid()),
    };
    let status = text
        .and_then(|text| serde_json::from_str::<Value>(text).ok())
        .and_then(|value| {
            let error = value.as_object()?.get("error")?.as_object()?;
            if error.get("type").and_then(Value::as_str) != Some("provider.auth") {
                return None;
            }
            error.get("status").and_then(Value::as_f64).filter(|value| value.is_finite())
        });
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        status.map_or(Value::Null, |value| {
            Number::from_f64(value).map_or(Value::Null, Value::Number)
        }),
    );
    Ok(Value::Object(result))
}

fn media_providers_values(body: &Map<String, Value>) -> Map<String, Value> {
    let mut providers: Vec<String> = vec!["opencode".to_string()];
    let mut keys: Vec<String> = vec!["OPENCODE_API_KEY".to_string()];
    for (id, entry) in body {
        let Some(provider) = entry.as_object() else {
            continue;
        };
        let env_valid = match provider.get("env") {
            None => true,
            Some(Value::Array(items)) => items.iter().all(|item| item.is_string()),
            Some(_) => false,
        };
        let models = match provider.get("models") {
            None => None,
            Some(Value::Object(record)) => Some(record.clone()),
            Some(_) => continue,
        };
        if !env_valid {
            continue;
        }
        let has_media = models.as_ref().is_some_and(|models| {
            models.values().any(|model| {
                model
                    .as_object()
                    .and_then(|record| record.get("type"))
                    .and_then(Value::as_str)
                    .is_some_and(|kind| matches!(kind, "image" | "video"))
            })
        });
        if !has_media {
            continue;
        }
        if !providers.iter().any(|existing| existing == id) {
            providers.push(id.clone());
        }
        if let Some(Value::Array(env_names)) = provider.get("env") {
            for name in env_names.iter().filter_map(Value::as_str) {
                let upper = name.to_uppercase();
                if !keys.iter().any(|existing| existing == &upper) {
                    keys.push(upper);
                }
            }
        }
    }
    let mut result = Map::new();
    result.insert(
        "providers".to_string(),
        Value::Array(providers.into_iter().map(Value::String).collect()),
    );
    result.insert(
        "keys".to_string(),
        Value::Array(keys.into_iter().map(Value::String).collect()),
    );
    result
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "cursorAuthFile" => pu_op_cursor_auth_file(&request),
        "cursorRateLimits" => cursor_rate_limits(&request),
        "openCodeGoRateLimits" => opencode_go_rate_limits(&request),
        "mediaProviders" => {
            let body = request.get("body").and_then(Value::as_object).ok_or_else(invalid)?;
            Ok(Value::Object(media_providers_values(body)))
        }
        "catalogMetaDigest" => {
            let text = match request.get("text") {
                Some(Value::String(text)) => Some(text.as_str()),
                Some(Value::Null) | None => None,
                _ => return Err(invalid()),
            };
            let digest = text
                .and_then(|text| serde_json::from_str::<Value>(text).ok())
                .and_then(|value| {
                    value
                        .as_object()?
                        .get("digest")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                });
            nullable_string_result(digest)
        }
        "catalogMediaProviders" => {
            let text = match request.get("text") {
                Some(Value::String(text)) => Some(text.as_str()),
                Some(Value::Null) | None => None,
                _ => return Err(invalid()),
            };
            let Some(record) = text
                .and_then(|text| serde_json::from_str::<Value>(text).ok())
                .and_then(|value| value.as_object().cloned())
            else {
                return nullable_string_result(None);
            };
            let Some(digest) = record.get("digest").and_then(Value::as_str) else {
                return nullable_string_result(None);
            };
            let body = match record.get("body") {
                Some(Value::Object(body)) => body.clone(),
                Some(Value::String(body_text)) => {
                    let Ok(Value::Object(body)) = serde_json::from_str::<Value>(body_text) else {
                        return nullable_string_result(None);
                    };
                    body
                }
                _ => return nullable_string_result(None),
            };
            let media = media_providers_values(&body);
            let mut parsed = Map::new();
            parsed.insert("digest".to_string(), Value::String(digest.to_string()));
            parsed.insert(
                "providers".to_string(),
                media.get("providers").cloned().unwrap_or(Value::Array(Vec::new())),
            );
            parsed.insert(
                "keys".to_string(),
                media.get("keys").cloned().unwrap_or(Value::Array(Vec::new())),
            );
            nullable_string_result(Some(Value::Object(parsed).to_string()))
        }
        "hasMediaKeyVariable" => {
            let entries = request
                .get("entries")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let keys = request
                .get("keys")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let key_names: Vec<String> = keys.iter().filter_map(Value::as_str).map(str::to_string).collect();
            let mut found = false;
            for entry in entries {
                let Some(pair) = entry.as_array() else {
                    return Err(invalid());
                };
                if pair.len() != 2 {
                    return Err(invalid());
                }
                let Some(name) = pair[0].as_str() else {
                    continue;
                };
                let upper = name.to_uppercase();
                let value_ok = pair[1].as_str().is_some_and(|value| !js_trim(value).is_empty());
                if upper.ends_with("_API_KEY") && key_names.iter().any(|known| known == &upper) && value_ok {
                    found = true;
                }
            }
            bool_result(found)
        }
        "servedByConsole" => {
            let console_url = field_str(&request, "consoleUrl").ok_or_else(invalid)?;
            bool_result(served_by_console(request.get("server"), console_url)?)
        }
        "authFileApiKey" => {
            let entry = request.get("entry").cloned().unwrap_or(Value::Null);
            let Some(record) = entry.as_object() else {
                return object_or_null_result(None);
            };
            if record.get("type").and_then(Value::as_str) != Some("api") {
                return object_or_null_result(None);
            }
            let Some(key) = record.get("key").and_then(Value::as_str) else {
                return object_or_null_result(None);
            };
            let mut out = Map::new();
            out.insert("key".to_string(), Value::String(key.to_string()));
            out.insert(
                "servedByConsole".to_string(),
                Value::Bool(
                    field_bool(&request, "servedByConsole").unwrap_or(false),
                ),
            );
            object_or_null_result(Some(out))
        }
        "openCodeDatabasePath" => {
            let env_db = field_str(&request, "envDb");
            let database_file = env_db.filter(|candidate| !candidate.is_empty()).unwrap_or("opencode.db");
            if database_file == ":memory:" {
                return nullable_string_result(None);
            }
            let data_dir = field_str(&request, "dataDir").ok_or_else(invalid)?;
            nullable_string_result(Some(resolve_path(data_dir, database_file)))
        }
        "ownKeysSelect" => {
            let keys = request.get("keys").and_then(Value::as_array).ok_or_else(invalid)?;
            let mut out: Vec<String> = Vec::new();
            for item in keys {
                let candidate = match item {
                    Value::String(text) => {
                        if text.is_empty() {
                            continue;
                        }
                        text.clone()
                    }
                    Value::Null => continue,
                    _ => return Err(invalid()),
                };
                if !out.contains(&candidate) {
                    out.push(candidate);
                }
            }
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Value::Array(out.into_iter().map(Value::String).collect()),
            );
            Ok(Value::Object(result))
        }
        "storedKeySelect" => {
            let found = request.get("found").and_then(Value::as_bool).unwrap_or(false);
            let console_mode = request.get("consoleMode").and_then(Value::as_bool).unwrap_or(false);
            let served = request.get("served").and_then(Value::as_bool).unwrap_or(false);
            let value = if !found || (console_mode && !served) {
                None
            } else {
                let key = request.get("key").and_then(Value::as_str).ok_or_else(invalid)?;
                let trimmed = js_trim(key);
                if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed.to_string())
                }
            };
            nullable_string_result(value)
        }
        "authProvidersList" => {
            let entries = request.get("entries").and_then(Value::as_array).ok_or_else(invalid)?;
            let mut out: Vec<Value> = Vec::new();
            for entry in entries {
                let pair = entry.as_array().ok_or_else(invalid)?;
                if pair.len() != 2 {
                    return Err(invalid());
                }
                let provider = pair[0].as_str().ok_or_else(invalid)?;
                if pair[1].as_bool() == Some(true) {
                    out.push(Value::String(provider.to_string()));
                }
            }
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Array(out));
            Ok(Value::Object(result))
        }
        "authProvidersFromText" => {
            let text = field_str(&request, "text").ok_or_else(invalid)?;
            let providers: Vec<Value> = auth_providers_from_text(text)
                .into_iter()
                .map(Value::String)
                .collect();
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Array(providers));
            Ok(Value::Object(result))
        }
        "storedKeyFromText" => stored_key_from_text(&request),
        "refusalStatusFromText" => refusal_status_from_text(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_provider_usage_parsers_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_provider_usage_parsers_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
