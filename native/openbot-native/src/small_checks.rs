use serde_json::{Map, Value};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

fn digit_value(byte: u8, radix: u32) -> Option<f64> {
    let digit = match byte {
        b'0'..=b'9' => u32::from(byte - b'0'),
        b'a'..=b'f' => u32::from(byte - b'a' + 10),
        b'A'..=b'F' => u32::from(byte - b'A' + 10),
        _ => return None,
    };
    (digit < radix).then_some(f64::from(digit))
}

fn parse_radix(text: &str, radix: u32) -> Option<f64> {
    if text.is_empty() {
        return None;
    }
    let mut value = 0.0f64;
    for byte in text.bytes() {
        let digit = digit_value(byte, radix)?;
        value = value * f64::from(radix) + digit;
    }
    Some(value)
}

fn parse_decimal(text: &str) -> Option<f64> {
    let bytes = text.as_bytes();
    let mut index = 0usize;
    if matches!(bytes.get(index), Some(b'+' | b'-')) {
        index += 1;
    }
    let mut int_digits = 0usize;
    while bytes.get(index).is_some_and(u8::is_ascii_digit) {
        index += 1;
        int_digits += 1;
    }
    let mut frac_digits = 0usize;
    if bytes.get(index) == Some(&b'.') {
        index += 1;
        while bytes.get(index).is_some_and(u8::is_ascii_digit) {
            index += 1;
            frac_digits += 1;
        }
    }
    if int_digits == 0 && frac_digits == 0 {
        return None;
    }
    if matches!(bytes.get(index), Some(b'e' | b'E')) {
        index += 1;
        if matches!(bytes.get(index), Some(b'+' | b'-')) {
            index += 1;
        }
        let mut exp_digits = 0usize;
        while bytes.get(index).is_some_and(u8::is_ascii_digit) {
            index += 1;
            exp_digits += 1;
        }
        if exp_digits == 0 {
            return None;
        }
    }
    if index != bytes.len() {
        return None;
    }
    text.parse::<f64>().ok()
}

fn js_number(text: Option<&str>) -> f64 {
    let Some(raw) = text else {
        return 0.0;
    };
    let trimmed = raw.trim_matches(|ch: char| matches!(ch, ' ' | '\t' | '\n' | '\u{0b}' | '\u{0c}' | '\r'));
    if trimmed.is_empty() {
        return 0.0;
    }
    let unsigned = trimmed.strip_prefix('+').unwrap_or(trimmed);
    if unsigned == "Infinity" {
        return if trimmed.starts_with('-') {
            f64::NEG_INFINITY
        } else {
            f64::INFINITY
        };
    }
    if let Some(hex) = unsigned.strip_prefix("0x").or_else(|| unsigned.strip_prefix("0X")) {
        return parse_radix(hex, 16).unwrap_or(f64::NAN);
    }
    if let Some(binary) = unsigned.strip_prefix("0b").or_else(|| unsigned.strip_prefix("0B")) {
        return parse_radix(binary, 2).unwrap_or(f64::NAN);
    }
    if let Some(octal) = unsigned.strip_prefix("0o").or_else(|| unsigned.strip_prefix("0O")) {
        return parse_radix(octal, 8).unwrap_or(f64::NAN);
    }
    parse_decimal(trimmed).unwrap_or(f64::NAN)
}

fn is_damaged_database_code(code: Option<f64>) -> bool {
    let low = (code.unwrap_or(0.0) as i64) & 0xff;
    low == 11 || low == 26
}

fn is_js_whitespace(character: char) -> bool {
    matches!(
        character,
        '\t' | '\n'
            | '\u{b}'
            | '\u{c}'
            | '\r'
            | ' '
            | '\u{a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
            | '\u{feff}'
    )
}

fn collapse_whitespace(text: &str) -> String {
    let mut result = String::with_capacity(text.len());
    let mut in_run = false;
    for character in text.chars() {
        if is_js_whitespace(character) {
            if !in_run {
                result.push(' ');
                in_run = true;
            }
        } else {
            result.push(character);
            in_run = false;
        }
    }
    result
}

fn opt_str(record: &Map<String, Value>, key: &str) -> Option<Option<String>> {
    match record.get(key) {
        Some(Value::Null) | None => Some(None),
        Some(Value::String(text)) => Some(Some(text.clone())),
        _ => None,
    }
}

fn decode_webhook_route(row: &Map<String, Value>) -> Option<Value> {
    let kind = row.get("owner_kind")?.as_str()?;
    if !matches!(kind, "agent" | "channel" | "workflow") {
        return None;
    }
    let owner_id = row.get("owner_id")?.as_str()?;
    let url = match row.get("url") {
        Some(Value::String(text)) => Value::String(text.clone()),
        Some(Value::Null) => Value::Null,
        _ => return None,
    };
    let mut owner = Map::new();
    owner.insert("kind".to_string(), Value::String(kind.to_string()));
    owner.insert("id".to_string(), Value::String(owner_id.to_string()));
    let mut route = Map::new();
    route.insert(
        "routeId".to_string(),
        Value::String(row.get("route_id")?.as_str()?.to_string()),
    );
    route.insert("owner".to_string(), Value::Object(owner));
    route.insert(
        "routineId".to_string(),
        Value::String(row.get("routine_id")?.as_str()?.to_string()),
    );
    route.insert("url".to_string(), url);
    route.insert(
        "secretCiphertext".to_string(),
        Value::String(row.get("secret_ciphertext")?.as_str()?.to_string()),
    );
    Some(Value::Object(route))
}

fn is_leap(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let adjusted_year = if month <= 2 { year - 1 } else { year };
    let era = adjusted_year.div_euclid(400);
    let year_of_era = adjusted_year - era * 400;
    let month_prime = (month + 9) % 12;
    let day_of_year = (153 * month_prime + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted - era * 146_097;
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = if month_prime < 10 {
        month_prime + 3
    } else {
        month_prime - 9
    };
    (if month <= 2 { year + 1 } else { year }, month, day)
}

fn parse_digits(bytes: &[u8], start: usize, count: usize) -> Option<i64> {
    let slice = bytes.get(start..start + count)?;
    let mut value: i64 = 0;
    for byte in slice {
        if !byte.is_ascii_digit() {
            return None;
        }
        value = value * 10 + i64::from(byte - b'0');
    }
    Some(value)
}

fn parse_epoch_ms(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    if bytes.len() < 10 || bytes.get(4) != Some(&b'-') || bytes.get(7) != Some(&b'-') {
        return None;
    }
    let year = parse_digits(bytes, 0, 4)?;
    let month = parse_digits(bytes, 5, 2)?;
    let day = parse_digits(bytes, 8, 2)?;
    if !(1..=12).contains(&month) || day < 1 || day > days_in_month(year, month) {
        return None;
    }
    if bytes.len() == 10 {
        return Some(days_from_civil(year, month, day) * 86_400_000);
    }
    if !matches!(bytes.get(10), Some(b'T' | b' ')) {
        return None;
    }
    let hour = parse_digits(bytes, 11, 2)?;
    if bytes.get(13) != Some(&b':') {
        return None;
    }
    let minute = parse_digits(bytes, 14, 2)?;
    let mut second: i64 = 0;
    let mut millis: i64 = 0;
    let mut index = 16;
    if bytes.get(index) == Some(&b':') {
        second = parse_digits(bytes, 17, 2)?;
        index = 19;
    }
    if bytes.get(index) == Some(&b'.') {
        index += 1;
        let start = index;
        let mut scale = 100;
        while bytes.get(index).is_some_and(u8::is_ascii_digit) {
            if scale > 0 {
                millis += i64::from(bytes[index] - b'0') * scale;
                scale /= 10;
            }
            index += 1;
        }
        if index == start {
            return None;
        }
    }
    if hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let offset_ms: i64 = match bytes.get(index) {
        Some(b'Z' | b'z') => {
            index += 1;
            0
        }
        Some(b'+' | b'-') => {
            let sign = if bytes[index] == b'-' { -1 } else { 1 };
            index += 1;
            let offset_hour = parse_digits(bytes, index, 2)?;
            index += 2;
            if bytes.get(index) == Some(&b':') {
                index += 1;
            }
            let offset_minute = parse_digits(bytes, index, 2).unwrap_or(0);
            if bytes.get(index + 2).is_none() || bytes.get(index + 2) == Some(&b':') {
                if bytes.get(index + 2) == Some(&b':') {
                    index += 1;
                }
                index += 2;
            }
            if offset_hour > 23 || offset_minute > 59 {
                return None;
            }
            sign * (offset_hour * 3_600_000 + offset_minute * 60_000)
        }
        _ => return None,
    };
    if index != bytes.len() {
        return None;
    }
    Some(
        days_from_civil(year, month, day) * 86_400_000
            + hour * 3_600_000
            + minute * 60_000
            + second * 1_000
            + millis
            - offset_ms,
    )
}

fn format_epoch_ms(value: i64) -> Option<String> {
    let days = value.div_euclid(86_400_000);
    let within = value.rem_euclid(86_400_000);
    let (year, month, day) = civil_from_days(days);
    if !(0..=9999).contains(&year) {
        return None;
    }
    let hour = within / 3_600_000;
    let minute = (within % 3_600_000) / 60_000;
    let second = (within % 60_000) / 1_000;
    let millis = within % 1_000;
    Some(format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z"
    ))
}

fn webhook_receipt_cutoff(received_at: &str) -> Option<String> {
    let parsed = parse_epoch_ms(received_at)?;
    format_epoch_ms(parsed - 604_800_000)
}

fn dispatch(request: &Value) -> Option<Value> {
    let record = request.as_object()?;
    let op = record.get("op")?.as_str()?;
    let mut result = Map::new();
    match op {
        "declaredTooLarge" => {
            let declared_text = match record.get("declaredText") {
                None | Some(Value::Null) => None,
                Some(Value::String(text)) => Some(text.as_str()),
                Some(_) => return None,
            };
            let limit = record.get("limit")?.as_f64()?;
            let declared = js_number(declared_text);
            result.insert("tooLarge".to_string(), Value::Bool(declared.is_finite() && declared > limit));
        }
        "isWebProtocol" => {
            let protocol = record.get("protocol")?.as_str()?;
            result.insert(
                "value".to_string(),
                Value::Bool(protocol == "https:" || protocol == "http:"),
            );
        }
        "isDamagedDatabaseCode" => {
            let code = record.get("code").and_then(Value::as_f64);
            result.insert("value".to_string(), Value::Bool(is_damaged_database_code(code)));
        }
        "anyPresent" => {
            let raw = record.get("present")?.as_array()?;
            let mut any = false;
            for item in raw {
                if item.as_bool()? {
                    any = true;
                }
            }
            result.insert("value".to_string(), Value::Bool(any));
        }
        "configDirectory" => {
            let configured = opt_str(record, "configured")?;
            let claude_dir = opt_str(record, "claudeDir")?;
            let default_dir = record.get("defaultDir")?.as_str()?;
            let chosen = match configured.filter(|text| !text.is_empty()) {
                Some(text) => text,
                None => claude_dir.unwrap_or_else(|| default_dir.to_string()),
            };
            result.insert("value".to_string(), Value::String(chosen));
        }
        "hasWebhookReceipt" => {
            result.insert(
                "value".to_string(),
                Value::Bool(record.get("rowPresent") == Some(&Value::Bool(true))),
            );
        }
        "webhookRoute" => {
            let row = record.get("row")?.as_object()?;
            result.insert("route".to_string(), decode_webhook_route(row)?);
        }
        "collapseWhitespace" => {
            let text = record.get("text")?.as_str()?;
            result.insert("value".to_string(), Value::String(collapse_whitespace(text)));
        }
        "lowercase" => {
            let text = record.get("text")?.as_str()?;
            result.insert("value".to_string(), Value::String(text.to_lowercase()));
        }
        "coalescedStep" => {
            let sweeping = record.get("sweeping")?.as_bool()?;
            let again = record.get("again")?.as_bool()?;
            let event = record.get("event")?.as_str()?;
            let (next_sweeping, next_again, run) = if event == "request" {
                if sweeping {
                    (true, true, false)
                } else {
                    (true, false, true)
                }
            } else if again {
                (true, false, true)
            } else {
                (false, false, false)
            };
            result.insert("sweeping".to_string(), Value::Bool(next_sweeping));
            result.insert("again".to_string(), Value::Bool(next_again));
            result.insert("run".to_string(), Value::Bool(run));
        }
        "webhookReceiptCutoff" => {
            let received_at = record.get("receivedAt")?.as_str()?;
            result.insert("value".to_string(), Value::String(webhook_receipt_cutoff(received_at)?));
        }
        "quietTeammateTurn" => {
            let quiet = record.get("quiet").and_then(Value::as_bool).unwrap_or(false);
            let req = record.get("request").and_then(Value::as_bool).unwrap_or(false);
            let answered = record.get("answered").and_then(Value::as_bool).unwrap_or(false);
            result.insert("value".to_string(), Value::Bool(quiet || (req && answered)));
        }
        "isLoopback" => {
            let hostname = record.get("hostname")?.as_str()?;
            result.insert(
                "value".to_string(),
                Value::Bool(matches!(hostname, "localhost" | "127.0.0.1" | "[::1]")),
            );
        }
        "abortedDecision" => {
            let aborted = record.get("aborted") == Some(&Value::Bool(true));
            let mut out = Map::new();
            out.insert("aborted".to_string(), Value::Bool(aborted));
            result.insert("value".to_string(), Value::Object(out));
        }
        _ => return None,
    }
    Some(Value::Object(result))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_small_checks_v1(input: *const c_char) -> *mut c_char {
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
    fn checks_body_limit_web_protocol_and_sqlite_damage_codes() {
        assert_eq!(
            dispatch(&serde_json::json!({ "op": "declaredTooLarge", "declaredText": "2048", "limit": 1024.0 }))
                .unwrap()["tooLarge"],
            true
        );
        assert_eq!(
            dispatch(&serde_json::json!({ "op": "declaredTooLarge", "declaredText": "invalid-ñ", "limit": 1024.0 }))
                .unwrap()["tooLarge"],
            false
        );
        assert_eq!(
            dispatch(&serde_json::json!({ "op": "isWebProtocol", "protocol": "https:" })).unwrap()["value"],
            true
        );
        assert_eq!(
            dispatch(&serde_json::json!({ "op": "isWebProtocol", "protocol": "file:" })).unwrap()["value"],
            false
        );
        assert_eq!(
            dispatch(&serde_json::json!({ "op": "isDamagedDatabaseCode", "code": 267.0 })).unwrap()["value"],
            true
        );
        assert_eq!(
            dispatch(&serde_json::json!({ "op": "isDamagedDatabaseCode", "code": 5.0 })).unwrap()["value"],
            false
        );
    }

    #[test]
    fn handles_env_config_webhook_route_and_text_functions() {
        assert_eq!(
            dispatch(&serde_json::json!({ "op": "anyPresent", "present": [false, true] })).unwrap()["value"],
            true
        );
        assert_eq!(
            dispatch(&serde_json::json!({
                "op": "configDirectory",
                "configured": "",
                "claudeDir": "/custom/ñ",
                "defaultDir": "/home/.claude"
            }))
            .unwrap()["value"],
            "/custom/ñ"
        );
        let route = dispatch(&serde_json::json!({
            "op": "webhookRoute",
            "row": {
                "route_id": "r1",
                "owner_kind": "agent",
                "owner_id": "a1",
                "routine_id": "rt1",
                "url": null,
                "secret_ciphertext": "enc"
            }
        }))
        .unwrap();
        assert_eq!(route["route"]["owner"]["kind"], "agent");
        assert_eq!(
            dispatch(&serde_json::json!({ "op": "collapseWhitespace", "text": "hola\u{a0}\t\nmundo" })).unwrap()["value"],
            "hola mundo"
        );
        assert_eq!(
            dispatch(&serde_json::json!({ "op": "lowercase", "text": "CAFÉ Ñ" })).unwrap()["value"],
            "café ñ"
        );
    }

    #[test]
    fn handles_coalesced_step_cutoff_quiet_loopback_and_aborted() {
        let step = dispatch(&serde_json::json!({
            "op": "coalescedStep",
            "sweeping": false,
            "again": false,
            "event": "request"
        }))
        .unwrap();
        assert_eq!(step["sweeping"], true);
        assert_eq!(step["run"], true);

        let cutoff = dispatch(&serde_json::json!({
            "op": "webhookReceiptCutoff",
            "receivedAt": "2026-12-14T00:00:00.000Z"
        }))
        .unwrap();
        assert_eq!(cutoff["value"], "2026-12-07T00:00:00.000Z");

        assert_eq!(
            dispatch(&serde_json::json!({
                "op": "quietTeammateTurn",
                "quiet": false,
                "request": true,
                "answered": true
            }))
            .unwrap()["value"],
            true
        );
        assert_eq!(
            dispatch(&serde_json::json!({ "op": "isLoopback", "hostname": "[::1]" })).unwrap()["value"],
            true
        );
        assert_eq!(
            dispatch(&serde_json::json!({ "op": "abortedDecision", "aborted": true })).unwrap()["value"]["aborted"],
            true
        );
    }
}
