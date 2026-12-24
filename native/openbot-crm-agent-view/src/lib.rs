use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn required_string(request: &Value, field: &str) -> Result<String, String> {
    match request.get(field) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn required_count(request: &Value, field: &str) -> Result<i64, String> {
    let value = match request.get(field) {
        Some(Value::Number(number)) => number.as_i64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    if value < 0 {
        return Err(invalid());
    }
    Ok(value)
}

fn string_list(request: &Value, field: &str) -> Result<Vec<String>, String> {
    match request.get(field) {
        Some(Value::Array(items)) => {
            let mut values: Vec<String> = Vec::new();
            for item in items {
                match item {
                    Value::String(text) => values.push(text.clone()),
                    _ => return Err(invalid()),
                }
            }
            Ok(values)
        }
        _ => Err(invalid()),
    }
}

fn is_ws(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

fn trim_ascii(text: &str) -> &str {
    text.trim_matches([' ', '\t', '\n', '\r', '\u{000b}', '\u{000c}'])
}

fn activity_parts_op(request: &Value) -> Result<Value, String> {
    let kind = required_string(request, "kind")?;
    let field = request.get("field").cloned().ok_or_else(invalid)?;
    let mut parts: Vec<String> = Vec::new();
    if kind == "status-changed" {
        parts.push("status".to_string());
    }
    if kind == "tags-changed" {
        parts.push("tags".to_string());
    }
    if kind.starts_with("plan-") {
        parts.push("plans".to_string());
    }
    if field == Value::String("ownerAgentId".to_string()) {
        parts.push("owner".to_string());
    }
    if field == Value::String("method".to_string()) {
        parts.push("method".to_string());
    }
    if field == Value::String("amountMinor".to_string()) {
        parts.push("amounts".to_string());
    }
    if field == Value::String("dueOn".to_string()) || field == Value::String("paidAt".to_string()) {
        parts.push("dates".to_string());
    }
    let mut result = Map::new();
    result.insert(
        "parts".to_string(),
        Value::Array(parts.into_iter().map(Value::String).collect()),
    );
    Ok(Value::Object(result))
}

fn hidden_list_op(request: &Value) -> Result<Value, String> {
    let fields = string_list(request, "fields")?;
    let hidden = string_list(request, "hidden")?;
    let kept: Vec<String> = fields
        .into_iter()
        .filter(|field| hidden.contains(field))
        .collect();
    let mut result = Map::new();
    result.insert(
        "fields".to_string(),
        Value::Array(kept.into_iter().map(Value::String).collect()),
    );
    Ok(Value::Object(result))
}

fn format_amount_op(request: &Value) -> Result<Value, String> {
    let minor = match request.get("minor") {
        Some(Value::Number(number)) => number.as_i64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    let exponent = required_count(request, "exponent")? as usize;
    let currency = required_string(request, "currency")?;
    let raw = minor.to_string();
    let width = exponent + 1;
    let digits: String = if raw.len() < width {
        format!("{}{raw}", "0".repeat(width - raw.len()))
    } else {
        raw
    };
    let value = if exponent == 0 {
        digits
    } else {
        let cut = digits.len() - exponent;
        format!("{}.{}", &digits[..cut], &digits[cut..])
    };
    let mut result = Map::new();
    result.insert("text".to_string(), Value::String(format!("{value} {currency}")));
    Ok(Value::Object(result))
}

fn strip_leading_comma_groups(plain: &str) -> String {
    let bytes = plain.as_bytes();
    let mut first_len_options: Vec<usize> = Vec::new();
    let mut run = 0usize;
    while run < bytes.len() && bytes[run].is_ascii_digit() {
        run += 1;
    }
    let max_first = run.min(3);
    for len in (1..=max_first).rev() {
        first_len_options.push(len);
    }
    for first_len in first_len_options {
        let mut index = first_len;
        let mut groups = 0usize;
        while index < bytes.len()
            && bytes[index] == b','
            && index + 3 < bytes.len()
            && bytes[index + 1].is_ascii_digit()
            && bytes[index + 2].is_ascii_digit()
            && bytes[index + 3].is_ascii_digit()
        {
            index += 4;
            groups += 1;
        }
        if groups == 0 {
            continue;
        }
        let lookahead_ok = index == bytes.len()
            || bytes[index] == b'.'
            || is_ws(bytes[index]);
        if lookahead_ok {
            let mut out = String::new();
            out.push_str(&plain[..index]);
            out.retain(|ch| ch != ',');
            out.push_str(&plain[index..]);
            return out;
        }
    }
    plain.to_string()
}

fn parse_error(kind: &str) -> Value {
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String(kind.to_string()));
    Value::Object(result)
}

fn parse_amount_op(request: &Value) -> Result<Value, String> {
    let text = required_string(request, "text")?;
    let currency = required_string(request, "currency")?;
    let exponent = required_count(request, "exponent")? as usize;
    let plain_text = trim_ascii(&text).to_string();
    let plain = strip_leading_comma_groups(&plain_text);
    let bytes = plain.as_bytes();
    let mut index = 0usize;
    let whole_start = index;
    while index < bytes.len() && bytes[index].is_ascii_digit() {
        index += 1;
    }
    if index == whole_start {
        return Ok(parse_error("invalid"));
    }
    let whole = &plain[whole_start..index];
    let mut fraction = "";
    if index < bytes.len() && bytes[index] == b'.' {
        index += 1;
        let frac_start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if index == frac_start {
            return Ok(parse_error("invalid"));
        }
        fraction = &plain[frac_start..index];
    }
    let mut suffix: Option<String> = None;
    if index < bytes.len() {
        let ws_start = index;
        while index < bytes.len() && is_ws(bytes[index]) {
            index += 1;
        }
        if index == ws_start {
            return Ok(parse_error("invalid"));
        }
        let code_start = index;
        while index < bytes.len() && bytes[index].is_ascii_alphabetic() {
            index += 1;
        }
        if index - code_start != 3 {
            return Ok(parse_error("invalid"));
        }
        suffix = Some(plain[code_start..index].to_string());
    }
    if index != bytes.len() {
        return Ok(parse_error("invalid"));
    }
    if let Some(code) = &suffix
        && code.to_ascii_uppercase() != currency
    {
        return Ok(parse_error("invalid"));
    }
    let trimmed_fraction = fraction.trim_end_matches('0');
    if trimmed_fraction.len() > exponent {
        return Ok(parse_error("decimals"));
    }
    let mut digits = format!("{whole}{trimmed_fraction}");
    while digits.len() < whole.len() + exponent {
        digits.push('0');
    }
    let stripped = digits.trim_start_matches('0');
    let digits = if stripped.is_empty() { "0" } else { stripped };
    if digits.len() > 13 {
        return Ok(parse_error("invalid"));
    }
    let value: i64 = digits.parse().map_err(|_| invalid())?;
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String("ok".to_string()));
    result.insert("value".to_string(), Value::Number(value.into()));
    Ok(Value::Object(result))
}

fn compact_op(request: &Value) -> Result<Value, String> {
    let record = match request.get("record") {
        Some(Value::Object(record)) => record.clone(),
        _ => return Err(invalid()),
    };
    let mut result_record = Map::new();
    for (key, value) in record {
        let skip = value.is_null()
            || value == Value::String(String::new())
            || matches!(&value, Value::Array(items) if items.is_empty());
        if !skip {
            result_record.insert(key, value);
        }
    }
    let mut result = Map::new();
    result.insert("record".to_string(), Value::Object(result_record));
    Ok(Value::Object(result))
}

fn limit_op(request: &Value) -> Result<Value, String> {
    let limit: Option<f64> = match request.get("limit") {
        Some(Value::Null) => None,
        Some(Value::Number(number)) => Some(number.as_f64().ok_or_else(invalid)?),
        _ => return Err(invalid()),
    };
    let raw = limit.unwrap_or(20.0);
    let truncated = raw.trunc();
    let clamped = truncated.clamp(1.0, 100.0);
    let value = clamped as i64;
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Number(value.into()));
    Ok(Value::Object(result))
}

fn cav_op_activity_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let text = |key: &str| {
        record
            .get(key)
            .and_then(Value::as_str)
            .map(|value| value.to_string())
    };
    let kind = text("kind").unwrap_or_default();
    let mut seen_keys: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut delete_keys: Vec<Value> = Vec::new();
    if let Some(part_keys) = record.get("partKeyEntries").and_then(Value::as_array) {
        let hidden: std::collections::HashSet<String> = record
            .get("hiddenParts")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|part| part.to_string())
                    .collect()
            })
            .unwrap_or_default();
        for entry in part_keys {
            let part = entry.get("part").and_then(Value::as_str).unwrap_or("");
            if !hidden.contains(part) {
                continue;
            }
            if let Some(keys) = entry.get("keys").and_then(Value::as_array) {
                for key in keys.iter().filter_map(Value::as_str) {
                    if seen_keys.insert(key.to_string()) {
                        delete_keys.push(Value::String(key.to_string()));
                    }
                }
            }
        }
        if kind == "customer-linked" && hidden.contains("stripeCustomerId") {
            if seen_keys.insert("id".to_string()) {
                delete_keys.push(Value::String("id".to_string()));
            }
        }
    }
    let mut amount_fields: Vec<Value> = Vec::new();
    if flag("currencyPresent") {
        if let Some(candidates) = record.get("amountCandidates").and_then(Value::as_array) {
            for candidate in candidates {
                let mut entry = Map::new();
                entry.insert(
                    "key".to_string(),
                    Value::String(
                        candidate
                            .get("key")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                    ),
                );
                entry.insert(
                    "text".to_string(),
                    Value::String(
                        candidate
                            .get("formattedText")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                    ),
                );
                amount_fields.push(Value::Object(entry));
            }
        }
    }
    let mut out = Map::new();
    out.insert("skip".to_string(), Value::Bool(flag("partsHit")));
    out.insert("hideFromTo".to_string(), Value::Bool(flag("textFieldHidden")));
    out.insert("deleteKeys".to_string(), Value::Array(delete_keys));
    out.insert("amountFields".to_string(), Value::Array(amount_fields));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "crmActivityDecision" => cav_op_activity_decision(&request),
        "activityParts" => activity_parts_op(&request),
        "hiddenList" => hidden_list_op(&request),
        "formatAmount" => format_amount_op(&request),
        "parseAmount" => parse_amount_op(&request),
        "compact" => compact_op(&request),
        "limit" => limit_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_crm_agent_view_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_crm_agent_view_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
