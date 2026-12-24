use crate::utf16_text::{utf16_head, utf16_len};
use serde_json::{Map, Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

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

fn iso_of_ms(ms: i64) -> Option<String> {
    let days = floor_div(ms, DAY_MS);
    let tod = ms - days * DAY_MS;
    let (year, month, day) = civil_from_days(days);
    if !(0..=9999).contains(&year) {
        return None;
    }
    Some(format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        tod / 3_600_000,
        (tod % 3_600_000) / 60_000,
        (tod % 60_000) / 1000,
        tod % 1000
    ))
}

fn digits(bytes: &[u8], start: usize, count: usize) -> Option<i64> {
    let slice = bytes.get(start..start + count)?;
    if !slice.iter().all(u8::is_ascii_digit) {
        return None;
    }
    std::str::from_utf8(slice).ok()?.parse().ok()
}

fn parse_iso_instant(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    let year = digits(bytes, 0, 4)?;
    let month = digits(bytes, 5, 2)?;
    let day = digits(bytes, 8, 2)?;
    let hour = digits(bytes, 11, 2)?;
    let minute = digits(bytes, 14, 2)?;
    if civil_from_days(days_from_civil(year, month, day)) != (year, month, day) || hour > 23 || minute > 59 {
        return None;
    }
    let mut index = 16usize;
    let mut second: i64 = 0;
    let mut millisecond: i64 = 0;
    if bytes.get(index) == Some(&b':') {
        second = digits(bytes, index + 1, 2)?;
        if second > 59 {
            return None;
        }
        index += 3;
        if bytes.get(index) == Some(&b'.') {
            index += 1;
            let start = index;
            while bytes.get(index).is_some_and(u8::is_ascii_digit) {
                index += 1;
            }
            if index == start {
                return None;
            }
            let fraction = &text[start..index];
            let taken = &fraction[..fraction.len().min(3)];
            millisecond = format!("{taken:0<3}").parse().ok()?;
        }
    }
    let zone = &text[index..];
    let zone_offset_ms: i64 = if zone == "Z" || zone == "z" {
        0
    } else {
        let rest = zone.strip_prefix('+').or_else(|| zone.strip_prefix('-'))?;
        let sign: i64 = if zone.starts_with('-') { -1 } else { 1 };
        let (zh, zm) = if rest.len() == 5 && rest.as_bytes()[2] == b':' {
            (rest[..2].parse::<i64>().ok()?, rest[3..].parse::<i64>().ok()?)
        } else if rest.len() == 4 {
            (rest[..2].parse::<i64>().ok()?, rest[2..].parse::<i64>().ok()?)
        } else if rest.len() == 2 {
            (rest.parse::<i64>().ok()?, 0)
        } else {
            return None;
        };
        if zh > 23 || zm > 59 {
            return None;
        }
        sign * (zh * 3_600_000 + zm * 60_000)
    };
    Some(
        days_from_civil(year, month, day) * DAY_MS
            + hour * 3_600_000
            + minute * 60_000
            + second * 1000
            + millisecond
            - zone_offset_ms,
    )
}

fn run_window_bound(request: &Value) -> Option<Value> {
    let text = request.get("text")?.as_str()?;
    let now_ms = request.get("nowMs")?.as_i64()?;
    let local_offset_ms = request.get("localOffsetMs").and_then(Value::as_i64).unwrap_or(0);
    if text.encode_utf16().count() > 40 {
        return Some(json!({ "value": null }));
    }
    let bytes = text.as_bytes();
    if let Some(&unit) = bytes.last()
        && matches!(unit, b'm' | b'h' | b'd' | b'w')
        && (2..=5).contains(&bytes.len())
        && bytes[..bytes.len() - 1].iter().all(u8::is_ascii_digit)
    {
        let amount: i64 = std::str::from_utf8(&bytes[..bytes.len() - 1]).ok()?.parse().ok()?;
        let unit_ms = match unit {
            b'm' => 60_000,
            b'h' => 3_600_000,
            b'd' => DAY_MS,
            _ => 604_800_000,
        };
        return Some(json!({ "value": iso_of_ms(now_ms - amount * unit_ms)? }));
    }
    if bytes.len() == 10
        && bytes.get(4) == Some(&b'-')
        && bytes.get(7) == Some(&b'-')
        && let (Some(year), Some(month), Some(day)) = (digits(bytes, 0, 4), digits(bytes, 5, 2), digits(bytes, 8, 2))
    {
        if civil_from_days(days_from_civil(year, month, day)) != (year, month, day) {
            return Some(json!({ "value": null }));
        }
        let instant = days_from_civil(year, month, day) * DAY_MS - local_offset_ms;
        return Some(json!({ "value": iso_of_ms(instant)? }));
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
        return Some(json!({ "value": null }));
    }
    Some(json!({ "value": iso_of_ms(parse_iso_instant(text)?)? }))
}

fn run_trace_steps(request: &Value) -> Option<Value> {
    let steps = request.get("steps")?.as_array()?;
    let limit = request.get("limit").and_then(Value::as_i64).unwrap_or(500);
    let mut lines: Vec<String> = Vec::new();
    for step in steps {
        if step.get("kind").and_then(Value::as_str) != Some("tool") {
            continue;
        }
        let status = if step.get("failed").and_then(Value::as_bool) == Some(true) {
            "failed"
        } else if step.get("endedAt").is_some_and(Value::is_null) {
            "unfinished"
        } else {
            "completed"
        };
        let command = step.get("command").and_then(Value::as_str);
        let name = match command {
            Some(cmd) if !cmd.is_empty() => format!("$ {cmd}"),
            _ => format!("tool {}", step.get("text").and_then(Value::as_str).unwrap_or("step")),
        };
        let mut line = format!("{name} ({status})");
        if let Some(error) = step.get("error").and_then(Value::as_str)
            && !error.is_empty()
        {
            line.push('\n');
            line.push_str(error);
        }
        lines.push(line);
    }
    if lines.is_empty() {
        return Some(json!({ "value": null }));
    }
    let mut output = vec!["[work steps]".to_string()];
    output.extend(lines);
    if steps.len() as i64 >= limit {
        output.push("(later steps left out)".to_string());
    }
    output.push("[end work steps]".to_string());
    Some(json!({ "value": output.join("\n") }))
}

fn run_search_terms(request: &Value) -> Option<Value> {
    let query = request.get("query")?.as_str()?;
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
            let closing = chars[index + 1..].iter().position(|ch| *ch == '"').map(|off| index + 1 + off);
            if let Some(end) = closing
                && end > index + 1
            {
                let term = chars[index + 1..end].iter().collect::<String>().trim().to_string();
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
    Some(json!({ "terms": terms }))
}

fn run_search_match(request: &Value) -> Option<Value> {
    let text = request.get("text")?.as_str()?;
    let terms = request.get("terms")?.as_array()?;
    let lower = text.to_lowercase();
    if terms.is_empty() {
        return Some(json!({ "value": 0 }));
    }
    let mut first: Option<usize> = None;
    for term in terms {
        let needle = term.as_str()?;
        match lower.find(needle) {
            Some(at) => {
                let utf16_pos = lower[..at].encode_utf16().count();
                first = Some(first.map_or(utf16_pos, |prev| prev.min(utf16_pos)));
            }
            None => return Some(json!({ "value": -1 })),
        }
    }
    Some(json!({ "value": first.unwrap_or(0) }))
}

fn run_excerpt_text(request: &Value) -> Option<Value> {
    let text = request.get("text")?.as_str()?;
    let size = request.get("size")?.as_i64()?;
    if size < 1 {
        return None;
    }
    let line = text.split_whitespace().collect::<Vec<&str>>().join(" ");
    let value = if utf16_len(&line) as i64 <= size {
        line
    } else {
        let cut = utf16_head(&line, (size - 1) as usize);
        let body = match cut.rfind(' ') {
            Some(at) if utf16_len(&cut[..at]) as i64 * 2 > size => &cut[..at],
            _ => cut,
        };
        format!("{body}\u{2026}")
    };
    Some(json!({ "value": value }))
}

fn run_read_content(request: &Value) -> Option<Value> {
    if request.get("present").and_then(Value::as_bool) != Some(true) {
        return Some(json!({ "value": "undefined" }));
    }
    let mut content = request.get("message")?.as_object()?.clone();
    content.remove("delivery");
    if let Some(exchange) = content.get("exchange").filter(|value| !value.is_null()) {
        let mut updated = exchange.as_object()?.clone();
        updated.insert("deliveries".to_string(), Value::Array(Vec::new()));
        content.insert("exchange".to_string(), Value::Object(updated));
    }
    Some(json!({ "value": serde_json::to_string(&Value::Object(content)).ok()? }))
}

fn base64url_decode(text: &str) -> Option<Vec<u8>> {
    let trimmed = text.trim_end_matches('=');
    if text.len() - trimmed.len() > 2 || trimmed.len() % 4 == 1 {
        return None;
    }
    let val = |b: u8| match b {
        b'A'..=b'Z' => Some((b - b'A') as u32),
        b'a'..=b'z' => Some((b - b'a' + 26) as u32),
        b'0'..=b'9' => Some((b - b'0' + 52) as u32),
        b'-' => Some(62),
        b'_' => Some(63),
        _ => None,
    };
    let bytes = trimmed.as_bytes();
    let mut out = Vec::with_capacity((bytes.len() * 3) / 4);
    for chunk in bytes.chunks(4) {
        let v0 = val(chunk[0])?;
        let v1 = val(chunk[1])?;
        out.push(((v0 << 2) | (v1 >> 4)) as u8);
        if chunk.len() >= 3 {
            let v2 = val(chunk[2])?;
            out.push((((v1 & 0x0f) << 4) | (v2 >> 2)) as u8);
            if chunk.len() == 4 {
                let v3 = val(chunk[3])?;
                out.push((((v2 & 0x03) << 6) | v3) as u8);
            }
        }
    }
    Some(out)
}

fn valid_id(value: &Value) -> bool {
    value
        .as_str()
        .is_some_and(|text| (1..=512).contains(&text.encode_utf16().count()))
}

fn exact_keys(object: &Map<String, Value>, keys: &[&str]) -> bool {
    object.len() == keys.len() && keys.iter().all(|key| object.contains_key(*key))
}

fn decode_json_text(text: &str) -> Option<Value> {
    let bytes = base64url_decode(text)?;
    let json = String::from_utf8(bytes).ok()?;
    serde_json::from_str(&json).ok()
}

fn run_decode_list_cursor(request: &Value) -> Option<Value> {
    let text = request.get("text")?.as_str()?;
    let validated = decode_json_text(text).and_then(|value| {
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
            json!({
                "updatedAt": last_obj.get("updatedAt")?,
                "threadId": last_obj.get("threadId")?
            })
        };
        Some(json!({
            "version": 1,
            "list": "threads",
            "after": after,
            "last": last_value
        }))
    });
    Some(json!({ "value": validated }))
}

fn run_decode_cursor(request: &Value) -> Option<Value> {
    let text = request.get("text")?.as_str()?;
    let validated = decode_json_text(text).and_then(|value| {
        let object = value.as_object()?;
        if !exact_keys(
            object,
            &["version", "threadId", "resetMessageId", "anchorMessageId", "query"],
        ) {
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
        Some(json!({
            "version": 1,
            "threadId": thread_id,
            "resetMessageId": reset,
            "anchorMessageId": anchor,
            "query": query
        }))
    });
    Some(json!({ "value": validated }))
}

fn handle(request: &Value) -> Option<Value> {
    match request.get("op")?.as_str()? {
        "windowBound" => run_window_bound(request),
        "traceSteps" => run_trace_steps(request),
        "searchTerms" => run_search_terms(request),
        "searchMatch" => run_search_match(request),
        "excerptText" => run_excerpt_text(request),
        "readContent" => run_read_content(request),
        "decodeListCursor" => run_decode_list_cursor(request),
        "decodeCursor" => run_decode_cursor(request),
        "historyCursorThread" => {
            let valid = request
                .get("validLength")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let thread_id = request.get("threadId").and_then(Value::as_str);
            Some(json!({ "value": if valid { thread_id } else { None } }))
        }
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_history_format_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let raw = unsafe { CStr::from_ptr(input) }.to_bytes();
        let request: Value = serde_json::from_slice(raw).ok()?;
        let response = handle(&request)?;
        CString::new(serde_json::to_vec(&response).ok()?).ok()
    })
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_relative_and_iso_window_bounds() {
        let rel = handle(&json!({
            "op": "windowBound",
            "text": "2h",
            "nowMs": 7_200_000,
            "localOffsetMs": 0
        }))
        .unwrap();
        assert_eq!(rel["value"], "1970-01-01T00:00:00.000Z");

        let iso = handle(&json!({
            "op": "windowBound",
            "text": "2026-12-13T10:30:00Z",
            "nowMs": 0,
            "localOffsetMs": 0
        }))
        .unwrap();
        assert_eq!(iso["value"], "2026-12-13T10:30:00.000Z");
    }

    #[test]
    fn extracts_utf8_search_terms_matches_in_utf16_and_excerpts() {
        let terms = handle(&json!({
            "op": "searchTerms",
            "query": "\"café con leche\" ñandú"
        }))
        .unwrap();
        assert_eq!(terms["terms"], json!(["café con leche", "ñandú"]));

        let matched = handle(&json!({
            "op": "searchMatch",
            "text": "🚀 Hola café",
            "terms": ["café"]
        }))
        .unwrap();
        assert_eq!(matched["value"], 8);

        let excerpt = handle(&json!({
            "op": "excerptText",
            "text": "Hola   mundo   bonito",
            "size": 12
        }))
        .unwrap();
        assert_eq!(excerpt["value"], "Hola mundo\u{2026}");
    }

    #[test]
    fn formats_trace_steps_and_strips_delivery_in_read_content() {
        let trace = handle(&json!({
            "op": "traceSteps",
            "steps": [{ "kind": "tool", "command": "ls", "failed": false }],
            "limit": 10
        }))
        .unwrap();
        assert!(trace["value"].as_str().unwrap().contains("$ ls (completed)"));

        let content = handle(&json!({
            "op": "readContent",
            "present": true,
            "message": { "id": "m1", "delivery": { "id": "d1" }, "exchange": { "deliveries": [1] } }
        }))
        .unwrap();
        let parsed: Value = serde_json::from_str(content["value"].as_str().unwrap()).unwrap();
        assert!(parsed.get("delivery").is_none());
        assert_eq!(parsed["exchange"]["deliveries"], json!([]));
    }
}
