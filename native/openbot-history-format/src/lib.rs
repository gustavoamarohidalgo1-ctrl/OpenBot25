#[path = "../../openbot-native/src/utf16_text.rs"]
#[allow(dead_code)]
mod utf16_text;

use utf16_text::{utf16_head, utf16_len};
use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const DAY_MS: i64 = 86_400_000;

fn floor_div(a: i64, b: i64) -> i64 {
    a.div_euclid(b)
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = floor_div(y, 400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = floor_div(z, 146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    (if month <= 2 { y + 1 } else { y }, month, day)
}

fn iso_of_ms(ms: i64) -> Result<String, String> {
    let days = floor_div(ms, DAY_MS);
    let tod = ms - days * DAY_MS;
    let (year, month, day) = civil_from_days(days);
    if !(0..=9999).contains(&year) {
        return Err("invalidRequest".to_string());
    }
    Ok(format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        tod / 3_600_000,
        (tod % 3_600_000) / 60_000,
        (tod % 60_000) / 1000,
        tod % 1000
    ))
}

fn digits(bytes: &[u8], start: usize, count: usize) -> Option<i64> {
    let slice = bytes.get(start..start + count)?;
    if !slice.iter().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    std::str::from_utf8(slice).ok()?.parse().ok()
}

fn window_bound(request: &Value) -> Result<Value, String> {
    let text = request.get("text").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
    let now_ms = request.get("nowMs").and_then(Value::as_i64).ok_or_else(|| "invalidRequest".to_string())?;
    let local_offset_ms = match request.get("timezoneOffset").and_then(Value::as_f64) {
        Some(minutes) => -(minutes * 60_000.0) as i64,
        None => request.get("localOffsetMs").and_then(Value::as_i64).unwrap_or(0),
    };
    let mut result = Map::new();
    if text.encode_utf16().count() > 40 {
        result.insert("value".to_string(), Value::Null);
        return Ok(Value::Object(result));
    }
    let bytes = text.as_bytes();
    let last = bytes.last().copied();
    if let Some(unit) = last
        && matches!(unit, b'm' | b'h' | b'd' | b'w')
        && bytes.len() >= 2
        && bytes.len() <= 5
        && bytes[..bytes.len() - 1].iter().all(|byte| byte.is_ascii_digit())
    {
        let amount: i64 = std::str::from_utf8(&bytes[..bytes.len() - 1]).map_err(|_| "invalidRequest".to_string())?.parse().map_err(|_| "invalidRequest".to_string())?;
        let unit_ms = match unit {
            b'm' => 60_000,
            b'h' => 3_600_000,
            b'd' => DAY_MS,
            _ => 604_800_000,
        };
        let iso = iso_of_ms(now_ms - amount * unit_ms)?;
        result.insert("value".to_string(), Value::String(iso));
        return Ok(Value::Object(result));
    }
    if bytes.len() == 10
        && bytes.get(4) == Some(&b'-')
        && bytes.get(7) == Some(&b'-')
        && let (Some(year), Some(month), Some(day)) = (digits(bytes, 0, 4), digits(bytes, 5, 2), digits(bytes, 8, 2))
    {
        if civil_from_days(days_from_civil(year, month, day)) != (year, month, day) {
            result.insert("value".to_string(), Value::Null);
            return Ok(Value::Object(result));
        }
        let instant = days_from_civil(year, month, day) * DAY_MS - local_offset_ms;
        result.insert("value".to_string(), iso_of_ms(instant).map_or(Value::Null, Value::String));
        return Ok(Value::Object(result));
    }
    let has_iso_prefix = bytes.len() >= 16
        && digits(bytes, 0, 4).is_some()
        && bytes.get(4) == Some(&b'-')
        && digits(bytes, 5, 2).is_some()
        && bytes.get(7) == Some(&b'-')
        && digits(bytes, 8, 2).is_some()
        && bytes.get(10) == Some(&b'T')
        && digits(bytes, 11, 2).is_some()
        && bytes.get(13) == Some(&b':')
        && digits(bytes, 14, 2).is_some();
    if !has_iso_prefix {
        result.insert("value".to_string(), Value::Null);
        return Ok(Value::Object(result));
    }
    let bound = parse_iso_instant(text).and_then(iso_of_ms).map_or(Value::Null, Value::String);
    result.insert("value".to_string(), bound);
    Ok(Value::Object(result))
}

fn parse_iso_instant(text: &str) -> Result<i64, String> {
    let bytes = text.as_bytes();
    let year = digits(bytes, 0, 4).ok_or_else(|| "invalidRequest".to_string())?;
    let month = digits(bytes, 5, 2).ok_or_else(|| "invalidRequest".to_string())?;
    let day = digits(bytes, 8, 2).ok_or_else(|| "invalidRequest".to_string())?;
    let hour = digits(bytes, 11, 2).ok_or_else(|| "invalidRequest".to_string())?;
    let minute = digits(bytes, 14, 2).ok_or_else(|| "invalidRequest".to_string())?;
    if civil_from_days(days_from_civil(year, month, day)) != (year, month, day) || hour > 23 || minute > 59 {
        return Err("invalidRequest".to_string());
    }
    let mut index = 16usize;
    let mut second: i64 = 0;
    let mut millisecond: i64 = 0;
    if bytes.get(index) == Some(&b':') {
        second = digits(bytes, index + 1, 2).ok_or_else(|| "invalidRequest".to_string())?;
        if second > 59 {
            return Err("invalidRequest".to_string());
        }
        index += 3;
        if bytes.get(index) == Some(&b'.') {
            index += 1;
            let start = index;
            while bytes.get(index).is_some_and(|byte| byte.is_ascii_digit()) {
                index += 1;
            }
            if index == start {
                return Err("invalidRequest".to_string());
            }
            let fraction = &text[start..index];
            let taken = &fraction[..fraction.len().min(3)];
            let padded = format!("{taken:0<3}");
            millisecond = padded.parse().map_err(|_| "invalidRequest".to_string())?;
        }
    }
    let zone = &text[index..];
    let zone_offset_ms: i64 = if zone == "Z" || zone == "z" {
        0
    } else if let Some(rest) = zone.strip_prefix('+').or_else(|| zone.strip_prefix('-')) {
        let sign: i64 = if zone.starts_with('-') { -1 } else { 1 };
        let invalid = || "invalidRequest".to_string();
        let zone_bytes = rest.as_bytes();
        let zh = digits(zone_bytes, 0, 2).ok_or_else(invalid)?;
        let zm = match (zone_bytes.len(), zone_bytes.get(2)) {
            (5, Some(b':')) => digits(zone_bytes, 3, 2),
            (4, _) => digits(zone_bytes, 2, 2),
            (2, _) => Some(0),
            _ => None,
        }
        .ok_or_else(invalid)?;
        if zh > 23 || zm > 59 {
            return Err("invalidRequest".to_string());
        }
        sign * (zh * 3_600_000 + zm * 60_000)
    } else {
        return Err("invalidRequest".to_string());
    };
    Ok(days_from_civil(year, month, day) * DAY_MS + hour * 3_600_000 + minute * 60_000 + second * 1000 + millisecond - zone_offset_ms)
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn trace_steps(request: &Value) -> Result<Value, String> {
    let steps = request.get("steps").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?;
    let limit = request.get("limit").and_then(Value::as_i64).unwrap_or(500);
    let mut lines: Vec<String> = Vec::new();
    for step in steps {
        if field_str(step, "kind") != Some("tool") {
            continue;
        }
        let status = if step.get("failed").and_then(Value::as_bool) == Some(true) {
            "failed"
        } else if step.get("endedAt").is_some_and(Value::is_null) {
            "unfinished"
        } else {
            "completed"
        };
        let command = field_str(step, "command");
        let name = match command {
            Some(command) if !command.is_empty() => format!("$ {command}"),
            _ => format!("tool {}", field_str(step, "text").unwrap_or("step")),
        };
        let mut line = format!("{name} ({status})");
        if let Some(error) = field_str(step, "error") && !error.is_empty() {
            line.push('\n');
            line.push_str(error);
        }
        lines.push(line);
    }
    let mut result = Map::new();
    if lines.is_empty() {
        result.insert("value".to_string(), Value::Null);
        return Ok(Value::Object(result));
    }
    let mut output = vec!["[work steps]".to_string()];
    output.extend(lines);
    if steps.len() as i64 >= limit {
        output.push("(later steps left out)".to_string());
    }
    output.push("[end work steps]".to_string());
    result.insert("value".to_string(), Value::String(output.join("\n")));
    Ok(Value::Object(result))
}

fn search_terms(request: &Value) -> Result<Value, String> {
    let query = request.get("query").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
    let chars: Vec<char> = query.to_lowercase().chars().collect();
    let mut terms: Vec<String> = Vec::new();
    let mut index = 0usize;
    while index < chars.len() {
        while index < chars.len() && chars[index].is_whitespace() {
            index += 1;
        }
        if index >= chars.len() {
            break;
        }
        if chars[index] == '"' {
            let mut closing = None;
            let mut cursor = index + 1;
            while cursor < chars.len() {
                if chars[cursor] == '"' {
                    closing = Some(cursor);
                    break;
                }
                cursor += 1;
            }
            if let Some(end) = closing
                && end > index + 1
            {
                let term: String = chars[index + 1..end].iter().collect::<String>().trim().to_string();
                if !term.is_empty() {
                    terms.push(term);
                }
                index = end + 1;
                continue;
            }
        }
        let start = index;
        while index < chars.len() && !chars[index].is_whitespace() {
            index += 1;
        }
        let token: String = chars[start..index].iter().collect();
        let term = token.trim_matches('"').trim().to_string();
        if !term.is_empty() {
            terms.push(term);
        }
    }
    let mut result = Map::new();
    result.insert("terms".to_string(), Value::Array(terms.into_iter().map(Value::String).collect()));
    Ok(Value::Object(result))
}

fn search_match(request: &Value) -> Result<Value, String> {
    let text = request.get("text").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
    let terms = request.get("terms").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?;
    let lower = text.to_lowercase();
    let mut first = if terms.is_empty() { 0 } else { utf16_len(&lower) as i64 };
    for term in terms {
        let term = term.as_str().ok_or_else(|| "invalidRequest".to_string())?;
        match lower.find(term) {
            Some(at) => first = first.min(utf16_len(&lower[..at]) as i64),
            None => {
                let mut result = Map::new();
                result.insert("value".to_string(), Value::Number((-1).into()));
                return Ok(Value::Object(result));
            }
        }
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Number(first.into()));
    Ok(Value::Object(result))
}

fn excerpt_text(request: &Value) -> Result<Value, String> {
    let text = request.get("text").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
    let size = request.get("size").and_then(Value::as_i64).ok_or_else(|| "invalidRequest".to_string())?;
    if size < 1 {
        return Err("invalidRequest".to_string());
    }
    let line: String = text.split_whitespace().collect::<Vec<&str>>().join(" ");
    let value = if utf16_len(&line) as i64 <= size {
        line
    } else {
        let cut = utf16_head(&line, (size - 1) as usize);
        let body = match cut.rfind(' ') {
            Some(at) if utf16_len(&cut[..at]) as i64 * 2 > size => &cut[..at],
            _ => cut,
        };
        format!("{body}…")
    };
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn read_content(request: &Value) -> Result<Value, String> {
    let mut result = Map::new();
    if request.get("present").and_then(Value::as_bool) != Some(true) {
        result.insert("value".to_string(), Value::String("undefined".to_string()));
        return Ok(Value::Object(result));
    }
    let message = request.get("message").and_then(Value::as_object).ok_or_else(|| "invalidRequest".to_string())?.clone();
    let mut content = message;
    content.remove("delivery");
    if let Some(exchange) = content.get("exchange").filter(|value| !value.is_null()) {
        let Some(exchange_obj) = exchange.as_object() else {
            return Err("invalidRequest".to_string());
        };
        let mut updated = exchange_obj.clone();
        updated.insert("deliveries".to_string(), Value::Array(Vec::new()));
        content.insert("exchange".to_string(), Value::Object(updated));
    }
    result.insert(
        "value".to_string(),
        Value::String(serde_json::to_string(&Value::Object(content)).unwrap_or_default()),
    );
    Ok(Value::Object(result))
}

fn base64url_encode(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut output = String::new();
    for chunk in data.chunks(3) {
        let first = chunk[0] as u32;
        let second = *chunk.get(1).unwrap_or(&0) as u32;
        let third = *chunk.get(2).unwrap_or(&0) as u32;
        let combined = (first << 16) | (second << 8) | third;
        output.push(ALPHABET[((combined >> 18) & 63) as usize] as char);
        output.push(ALPHABET[((combined >> 12) & 63) as usize] as char);
        if chunk.len() > 1 {
            output.push(ALPHABET[((combined >> 6) & 63) as usize] as char);
        }
        if chunk.len() > 2 {
            output.push(ALPHABET[(combined & 63) as usize] as char);
        }
    }
    output
}

fn base64url_decode(text: &str) -> Result<Vec<u8>, String> {
    let trimmed = text.trim_end_matches('=');
    if text.len() - trimmed.len() > 2 || trimmed.len() % 4 == 1 {
        return Err("invalidRequest".to_string());
    }
    let value_of = |byte: u8| -> Result<u32, String> {
        match byte {
            b'A'..=b'Z' => Ok((byte - b'A') as u32),
            b'a'..=b'z' => Ok((byte - b'a' + 26) as u32),
            b'0'..=b'9' => Ok((byte - b'0' + 52) as u32),
            b'-' => Ok(62),
            b'_' => Ok(63),
            _ => Err("invalidRequest".to_string()),
        }
    };
    let bytes = trimmed.as_bytes();
    let mut output: Vec<u8> = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        let remaining = bytes.len() - index;
        if remaining >= 4 {
            let combined = (value_of(bytes[index])? << 18)
                | (value_of(bytes[index + 1])? << 12)
                | (value_of(bytes[index + 2])? << 6)
                | value_of(bytes[index + 3])?;
            output.push((combined >> 16) as u8);
            output.push((combined >> 8) as u8);
            output.push(combined as u8);
            index += 4;
        } else if remaining == 3 {
            let combined = (value_of(bytes[index])? << 18)
                | (value_of(bytes[index + 1])? << 12)
                | (value_of(bytes[index + 2])? << 6);
            output.push((combined >> 16) as u8);
            output.push((combined >> 8) as u8);
            index += 3;
        } else if remaining == 2 {
            let combined = (value_of(bytes[index])? << 18) | (value_of(bytes[index + 1])? << 12);
            output.push((combined >> 16) as u8);
            index += 2;
        } else {
            return Err("invalidRequest".to_string());
        }
    }
    Ok(output)
}

fn valid_id(value: &Value) -> bool {
    value.as_str().is_some_and(|text| {
        let length = utf16_len(text);
        (1..=512).contains(&length)
    })
}

fn exact_keys(object: &Map<String, Value>, keys: &[&str]) -> bool {
    object.len() == keys.len() && keys.iter().all(|key| object.contains_key(*key))
}

fn decode_json_text(text: &str) -> Result<Value, String> {
    let bytes = base64url_decode(text)?;
    let json = String::from_utf8(bytes).map_err(|_| "invalidRequest".to_string())?;
    serde_json::from_str(&json).map_err(|_| "invalidRequest".to_string())
}

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn nullable_result(value: Option<Value>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value.unwrap_or(Value::Null));
    Ok(Value::Object(result))
}

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "windowBound" => window_bound(&request),
        "traceSteps" => trace_steps(&request),
        "searchTerms" => search_terms(&request),
        "searchMatch" => search_match(&request),
        "excerptText" => excerpt_text(&request),
        "readContent" => read_content(&request),
        "encodeListCursor" => {
            let after = request.get("after").cloned().unwrap_or(Value::Null);
            let last = request.get("last").cloned().unwrap_or(Value::Null);
            let mut obj = Map::new();
            obj.insert("version".to_string(), Value::Number(1.into()));
            obj.insert("list".to_string(), Value::String("threads".to_string()));
            obj.insert("after".to_string(), after);
            obj.insert("last".to_string(), last);
            let json = serde_json::to_string(&Value::Object(obj)).map_err(|_| "invalidRequest".to_string())?;
            string_result(base64url_encode(json.as_bytes()))
        }
        "decodeListCursor" => {
            let text = request.get("text").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            let decoded = decode_json_text(text).ok();
            let validated = decoded.and_then(|value| {
                let object = value.as_object()?;
                if !exact_keys(object, &["version", "list", "after", "last"]) {
                    return None;
                }
                if object.get("version").and_then(Value::as_f64) != Some(1.0)
                    || object.get("list").and_then(Value::as_str) != Some("threads")
                {
                    return None;
                }
                let after = object.get("after")?;
                if !after.is_null() && after.as_str().is_none() {
                    return None;
                }
                let last = object.get("last")?;
                let last_value = if last.is_null() {
                    Value::Null
                } else {
                    let last_obj = last.as_object()?;
                    if !exact_keys(last_obj, &["updatedAt", "threadId"])
                        || !valid_id(last_obj.get("updatedAt")?)
                        || !valid_id(last_obj.get("threadId")?)
                    {
                        return None;
                    }
                    let mut ordered = Map::new();
                    ordered.insert("updatedAt".to_string(), last_obj.get("updatedAt")?.clone());
                    ordered.insert("threadId".to_string(), last_obj.get("threadId")?.clone());
                    Value::Object(ordered)
                };
                let mut result = Map::new();
                result.insert("version".to_string(), Value::Number(1.into()));
                result.insert("list".to_string(), Value::String("threads".to_string()));
                result.insert("after".to_string(), after.clone());
                result.insert("last".to_string(), last_value);
                Some(Value::Object(result))
            });
            nullable_result(validated)
        }
        "encodeCursor" => {
            let mut obj = Map::new();
            obj.insert("version".to_string(), Value::Number(1.into()));
            obj.insert("threadId".to_string(), request.get("threadId").cloned().unwrap_or(Value::Null));
            obj.insert("resetMessageId".to_string(), request.get("resetMessageId").cloned().unwrap_or(Value::Null));
            obj.insert("anchorMessageId".to_string(), request.get("anchorMessageId").cloned().unwrap_or(Value::Null));
            obj.insert("query".to_string(), request.get("query").cloned().unwrap_or(Value::Null));
            let json = serde_json::to_string(&Value::Object(obj)).map_err(|_| "invalidRequest".to_string())?;
            string_result(base64url_encode(json.as_bytes()))
        }
        "decodeCursor" => {
            let text = request.get("text").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
            let decoded = decode_json_text(text).ok();
            let validated = decoded.and_then(|value| {
                let object = value.as_object()?;
                if !exact_keys(object, &["version", "threadId", "resetMessageId", "anchorMessageId", "query"]) {
                    return None;
                }
                if object.get("version").and_then(Value::as_f64) != Some(1.0) {
                    return None;
                }
                let thread_id = object.get("threadId")?;
                let reset = object.get("resetMessageId")?;
                let anchor = object.get("anchorMessageId")?;
                let query = object.get("query")?;
                if !valid_id(thread_id) || !valid_id(anchor) {
                    return None;
                }
                if !reset.is_null() && !valid_id(reset) {
                    return None;
                }
                if !query.is_null() && query.as_str().is_none() {
                    return None;
                }
                let mut result = Map::new();
                result.insert("version".to_string(), Value::Number(1.into()));
                result.insert("threadId".to_string(), thread_id.clone());
                result.insert("resetMessageId".to_string(), reset.clone());
                result.insert("anchorMessageId".to_string(), anchor.clone());
                result.insert("query".to_string(), query.clone());
                Some(Value::Object(result))
            });
            nullable_result(validated)
        }
        "historyCursorThread" => {
            if let Some(cursor) = request.get("cursor").and_then(Value::as_str) {
                if cursor.is_empty() || utf16_len(cursor) > 4096 {
                    return nullable_result(None);
                }
                let decoded = run(serde_json::json!({ "op": "decodeCursor", "text": cursor }))?;
                return nullable_result(decoded["value"].get("threadId").cloned());
            }
            let valid = request.get("validLength").and_then(Value::as_bool).unwrap_or(false);
            let thread_id = request.get("threadId").and_then(Value::as_str);
            nullable_result(if valid {
                thread_id.map(|text| Value::String(text.to_string()))
            } else {
                None
            })
        }
        "isHistoryBrowse" => {
            let tool = request.get("tool").and_then(Value::as_str).unwrap_or("");
            let kind = request.get("kind").and_then(Value::as_str).unwrap_or("");
            bool_result(tool == "history_search" && kind != "other")
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_history_format_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_history_format_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
