use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn string_field(parent: &Value, name: &str) -> Result<String, String> {
    match parent.get(name) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn finite_field(parent: &Value, name: &str) -> Result<f64, String> {
    match parent.get(name) {
        Some(Value::Number(number)) => {
            let value = number.as_f64().ok_or_else(invalid)?;
            if value.is_finite() {
                Ok(value)
            } else {
                Err(invalid())
            }
        }
        _ => Err(invalid()),
    }
}

fn bool_ok(parent: &Value, name: &str) -> bool {
    matches!(parent.get(name), Some(Value::Bool(_)))
}

fn string_ok(parent: &Value, name: &str) -> bool {
    matches!(parent.get(name), Some(Value::String(_)))
}

fn number_ok(parent: &Value, name: &str) -> bool {
    matches!(parent.get(name), Some(Value::Number(number)) if number.as_f64().is_some_and(|v| v.is_finite()))
}

fn description_kinds(request: &Value) -> Result<Value, String> {
    let record = match request.get("record") {
        Some(value @ Value::Object(_)) => value.clone(),
        _ => return Err(invalid()),
    };
    let checks = [
        ("connected", bool_ok(&record, "connected")),
        ("secure", bool_ok(&record, "secure")),
        ("origin", string_ok(&record, "origin")),
        ("tag", string_ok(&record, "tag")),
        ("type", string_ok(&record, "type")),
        ("multiple", bool_ok(&record, "multiple")),
        ("disabled", bool_ok(&record, "disabled")),
        ("maxLength", number_ok(&record, "maxLength")),
        ("placeholder", string_ok(&record, "placeholder")),
        ("sendsGet", bool_ok(&record, "sendsGet")),
        ("network", bool_ok(&record, "network")),
    ];
    let mut result = Map::new();
    for (name, ok) in checks {
        result.insert(name.to_string(), Value::Bool(ok));
    }
    Ok(Value::Object(result))
}

fn field_accepts(request: &Value) -> Result<Value, String> {
    let field = string_field(request, "field")?;
    let tag = string_field(request, "tag")?;
    let input_type = string_field(request, "type")?;
    let multiple = match request.get("multiple") {
        Some(Value::Bool(value)) => *value,
        _ => return Err(invalid()),
    };
    let accepted = if tag == "select" {
        !multiple && (field == "expMonth" || field == "expYear")
    } else {
        tag == "input" && matches!(input_type.as_str(), "" | "text" | "tel" | "number" | "password" | "search")
    };
    let mut result = Map::new();
    result.insert("accepted".to_string(), Value::Bool(accepted));
    Ok(Value::Object(result))
}

fn trim_js_ascii(text: &str) -> &str {
    text.trim_matches(|ch: char| matches!(ch, ' ' | '\t' | '\n' | '\u{b}' | '\u{c}' | '\r'))
}

fn digits_only(text: &str) -> String {
    text.chars().filter(|ch| ch.is_ascii_digit()).collect()
}

fn is_short_year_placeholder(placeholder: &str) -> bool {
    let trimmed = trim_js_ascii(placeholder);
    let lowered: String = trimmed.chars().map(|ch| ch.to_ascii_lowercase()).collect();
    if lowered == "yy" || lowered == "aa" || lowered == "jj" {
        return true;
    }
    lowered.len() == 2 && lowered.bytes().all(|b| b.is_ascii_digit())
}

fn expiry_text(month: &str, year: &str, placeholder: &str, max_length: f64) -> String {
    let short: String = year.chars().skip(year.len().saturating_sub(2)).collect();
    let trimmed = trim_js_ascii(placeholder);
    let letters = letter_placeholder(trimmed);
    if let Some((sep, full)) = letters {
        let year_part = if full { year } else { short.as_str() };
        return format!("{month}{sep}{year_part}");
    }
    if let Some((sep, has_year)) = digit_placeholder(trimmed) {
        let year_part = if has_year { year } else { short.as_str() };
        return format!("{month}{sep}{year_part}");
    }
    match max_length as i64 {
        4 => format!("{month}{short}"),
        6 => format!("{month}{year}"),
        7 => format!("{month}/{year}"),
        _ => format!("{month}/{short}"),
    }
}

fn letter_placeholder(text: &str) -> Option<(String, bool)> {
    let bytes: Vec<char> = text.chars().collect();
    if bytes.len() < 3 || !bytes[0].eq_ignore_ascii_case(&'m') || !bytes[1].eq_ignore_ascii_case(&'m') {
        return None;
    }
    let mut idx = 2usize;
    let sep_start = idx;
    while idx < bytes.len() && matches!(bytes[idx], ' ' | '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | '/' | '-' | '.') {
        idx += 1;
    }
    let sep: String = bytes[sep_start..idx].iter().collect();
    if idx >= bytes.len() {
        return None;
    }
    let letter = bytes[idx].to_ascii_lowercase();
    if !letter.is_ascii_alphabetic() {
        return None;
    }
    let mut run = 0usize;
    while idx + run < bytes.len() && bytes[idx + run].to_ascii_lowercase() == letter {
        run += 1;
    }
    if run < 2 {
        return None;
    }
    idx += run;
    let full = run >= 4;
    if idx != bytes.len() {
        return None;
    }
    Some((sep, full))
}

fn digit_placeholder(text: &str) -> Option<(String, bool)> {
    let bytes: Vec<char> = text.chars().collect();
    if bytes.len() < 4 || !bytes[0].is_ascii_digit() || !bytes[1].is_ascii_digit() {
        return None;
    }
    let mut idx = 2usize;
    let sep_start = idx;
    while idx < bytes.len() && matches!(bytes[idx], ' ' | '\t' | '\n' | '\u{b}' | '\u{c}' | '\r' | '/' | '-' | '.') {
        idx += 1;
    }
    let sep: String = bytes[sep_start..idx].iter().collect();
    if idx + 1 >= bytes.len() || !bytes[idx].is_ascii_digit() || !bytes[idx + 1].is_ascii_digit() {
        return None;
    }
    idx += 2;
    let mut has_year = false;
    if idx < bytes.len() {
        if idx + 1 < bytes.len() && bytes[idx].is_ascii_digit() && bytes[idx + 1].is_ascii_digit() {
            has_year = true;
            idx += 2;
        } else {
            return None;
        }
    }
    if idx != bytes.len() {
        return None;
    }
    Some((sep, has_year))
}

fn field_text(request: &Value) -> Result<Value, String> {
    let field = string_field(request, "field")?;
    let number = string_field(request, "number")?;
    let security_code = string_field(request, "securityCode")?;
    let name_on_card = string_field(request, "nameOnCard")?;
    let exp_month = match request.get("expMonth") {
        Some(Value::Number(value)) => value.as_f64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    let exp_year = match request.get("expYear") {
        Some(Value::Number(value)) => value.as_f64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    if !exp_month.is_finite() || !exp_year.is_finite() {
        return Err(invalid());
    }
    let max_length = finite_field(request, "maxLength")?;
    let placeholder = string_field(request, "placeholder")?;
    let month = format!("{:02}", exp_month as i64);
    let year = format!("{}", exp_year as i64);
    let text: Option<String> = match field.as_str() {
        "number" => {
            let digits = digits_only(&number);
            if digits.is_empty() {
                None
            } else {
                Some(digits)
            }
        }
        "securityCode" => {
            if security_code.is_empty() {
                None
            } else {
                Some(security_code)
            }
        }
        "nameOnCard" => {
            let trimmed = trim_js_ascii(&name_on_card);
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        "expMonth" => Some(month.clone()),
        "expYear" => {
            let short: String = year.chars().skip(year.len().saturating_sub(2)).collect();
            if max_length == 2.0 || is_short_year_placeholder(&placeholder) {
                Some(short)
            } else {
                Some(year.clone())
            }
        }
        "expiry" => Some(expiry_text(&month, &year, &placeholder, max_length)),
        _ => return Err(invalid()),
    };
    let mut result = Map::new();
    result.insert(
        "text".to_string(),
        text.map(Value::String).unwrap_or(Value::Null),
    );
    Ok(Value::Object(result))
}

fn cf_value_result(text: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn cf_separator(chars: &[char], start: usize) -> Option<(String, usize)> {
    let mut pos = start;
    while pos < chars.len() && chars[pos].is_whitespace() {
        pos += 1;
    }
    if pos < chars.len() && matches!(chars[pos], '/' | '-' | '.') {
        pos += 1;
    }
    while pos < chars.len() && chars[pos].is_whitespace() {
        pos += 1;
    }
    Some((chars[start..pos].iter().collect(), pos))
}

fn cf_op_expiry_text(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let month = record.get("month").and_then(Value::as_str).unwrap_or("");
    let year = record.get("year").and_then(Value::as_str).unwrap_or("");
    let placeholder = record.get("placeholder").and_then(Value::as_str).unwrap_or("");
    let max_length = record.get("maxLength").and_then(Value::as_i64).unwrap_or(0);
    let short: String = year.chars().rev().take(2).collect::<Vec<char>>().into_iter().rev().collect();
    let chars: Vec<char> = placeholder.chars().collect();
    let letters_match: Option<(String, bool)> = (|| {
        if chars.len() < 3 {
            return None;
        }
        if !(chars[0].eq_ignore_ascii_case(&'m') && chars[1].eq_ignore_ascii_case(&'m')) {
            return None;
        }
        let (separator, mut pos) = cf_separator(&chars, 2)?;
        let letter = *chars.get(pos)?;
        if !letter.is_ascii_alphabetic() {
            return None;
        }
        pos += 1;
        let second = *chars.get(pos)?;
        if !second.eq_ignore_ascii_case(&letter) {
            return None;
        }
        pos += 1;
        let mut triple = false;
        if chars.len() - pos == 2
            && chars[pos].eq_ignore_ascii_case(&letter)
            && chars[pos + 1].eq_ignore_ascii_case(&letter)
        {
            triple = true;
            pos += 2;
        }
        if pos != chars.len() {
            return None;
        }
        Some((separator, triple))
    })();
    if let Some((separator, triple)) = letters_match {
        return cf_value_result(format!("{}{}{}", month, separator, if triple { year } else { &short }));
    }
    let example_match: Option<(String, bool)> = (|| {
        if chars.len() < 5 || !chars[0].is_ascii_digit() || !chars[1].is_ascii_digit() {
            return None;
        }
        let (separator, pos) = cf_separator(&chars, 2)?;
        if pos + 2 > chars.len() || !chars[pos].is_ascii_digit() || !chars[pos + 1].is_ascii_digit() {
            return None;
        }
        let rest = &chars[pos + 2..];
        if rest.is_empty() {
            return Some((separator, false));
        }
        if rest.len() == 2 && rest.iter().all(|character| character.is_ascii_digit()) {
            return Some((separator, true));
        }
        None
    })();
    if let Some((separator, full_year)) = example_match {
        return cf_value_result(format!("{}{}{}", month, separator, if full_year { year } else { &short }));
    }
    let text = match max_length {
        4 => format!("{}{}", month, short),
        6 => format!("{}{}", month, year),
        7 => format!("{}/{}", month, year),
        _ => format!("{}/{}", month, short),
    };
    cf_value_result(text)
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "expiryText" => cf_op_expiry_text(&request),
        "descriptionKinds" => description_kinds(&request),
        "fieldAccepts" => field_accepts(&request),
        "fieldText" => field_text(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_browser_card_fill_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_browser_card_fill_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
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
