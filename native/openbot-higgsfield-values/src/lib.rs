use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn strings(value: &Value) -> Value {
    match value.as_array() {
        Some(items) => Value::Array(
            items
                .iter()
                .filter_map(|item| item.as_str().map(|text| Value::String(text.to_string())))
                .collect(),
        ),
        None => Value::Array(Vec::new()),
    }
}

fn whole_number(value: &Value) -> Value {
    match value.as_f64() {
        Some(number) if number.is_finite() && number.fract() == 0.0 && number > 0.0 => {
            Value::from(number as i64)
        }
        _ => Value::Null,
    }
}

fn numbers(value: &Value) -> Value {
    match value.as_array() {
        Some(items) => Value::Array(
            items
                .iter()
                .filter_map(|item| match item.as_f64() {
                    Some(number) if number.is_finite() && number.fract() == 0.0 && number > 0.0 => {
                        Some(Value::from(number as i64))
                    }
                    _ => None,
                })
                .collect(),
        ),
        None => Value::Array(Vec::new()),
    }
}

fn range(min: f64, max: f64) -> Value {
    if !(max >= min && max - min <= 120.0) {
        return Value::Array(Vec::new());
    }
    let mut out = Vec::new();
    let mut current = min;
    while current <= max {
        out.push(Value::from(current as i64));
        current += 1.0;
    }
    Value::Array(out)
}

fn canvas_resolution(value: &str) -> String {
    match value.strip_suffix('k') {
        Some(prefix) => format!("{prefix}K"),
        None => value.to_string(),
    }
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "higgsStrings" => {
            let value = request.get("value").ok_or_else(|| "invalidRequest".to_string())?;
            value_result(strings(value))
        }
        "higgsNumbers" => {
            let value = request.get("value").ok_or_else(|| "invalidRequest".to_string())?;
            value_result(numbers(value))
        }
        "higgsWholeNumber" => {
            let value = request.get("value").ok_or_else(|| "invalidRequest".to_string())?;
            value_result(whole_number(value))
        }
        "higgsRange" => {
            let min = request
                .get("min")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let max = request
                .get("max")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(range(min, max))
        }
        "canvasResolution" => {
            let value = request
                .get("value")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(canvas_resolution(value)));
            Ok(Value::Object(result))
        }
        "videoDurationsAll" => {
            let item = request.get("item").ok_or_else(|| "invalidRequest".to_string())?;
            let duration = request.get("duration");
            value_result(video_durations(item, duration))
        }
        "aspectsFilter" => {
            let listed = request
                .get("listed")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let allowed = request
                .get("allowed")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(aspects_filter(listed, allowed))
        }
        "durationSpan" => {
            let description = request
                .get("description")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let stored = match duration_span(description) {
                Some((low, high)) => Value::Array(vec![Value::from(low), Value::from(high)]),
                None => Value::Null,
            };
            value_result(stored)
        }
        "textOf" => {
            let value = request.get("value").ok_or_else(|| "invalidRequest".to_string())?;
            let text = value.as_str().unwrap_or("");
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(text.to_string()));
            Ok(Value::Object(result))
        }
        "modeChoiceAll" => {
            let options_value = request
                .get("options")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut options: Vec<String> = Vec::new();
            for item in options_value {
                if let Some(text) = item.as_str() {
                    options.push(text.to_string());
                }
            }
            value_result(mode_choice(&options))
        }
        "catalogDurationsAll" => {
            let all_value = request
                .get("all")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let max = request
                .get("max")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(catalog_durations(all_value, max))
        }
        "roleTextsAll" => {
            let description = request
                .get("description")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(role_texts(description))
        }
        "resolutionChoiceAll" => {
            let parameters = request
                .get("parameters")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(resolution_choice(parameters))
        }
        "optionNameValid" => {
            let name = request
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(is_option_name(name)));
            Ok(Value::Object(result))
        }
        "stringsDedupe" => {
            let values = request
                .get("values")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut texts: Vec<String> = Vec::new();
            for item in values {
                if let Some(text) = item.as_str() {
                    texts.push(text.to_string());
                }
            }
            let mut unique: Vec<String> = Vec::new();
            for text in texts {
                if !unique.iter().any(|seen| seen == &text) {
                    unique.push(text);
                }
            }
            value_result(Value::Array(
                unique.into_iter().map(Value::String).collect::<Vec<Value>>(),
            ))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

fn whole_from(value: Option<&Value>) -> Option<i64> {
    let number = value.and_then(Value::as_f64)?;
    if number.is_finite() && number.fract() == 0.0 && number > 0.0 {
        Some(number as i64)
    } else {
        None
    }
}

fn numbers_from(value: Option<&Value>) -> Vec<i64> {
    let mut out: Vec<i64> = Vec::new();
    if let Some(Value::Array(items)) = value {
        for item in items {
            if let Some(whole) = whole_from(Some(item)) {
                out.push(whole);
            }
        }
    }
    out
}

fn scan_digits(chars: &[char], start: usize) -> (String, usize) {
    let mut index = start;
    let mut text = String::new();
    while index < chars.len() && chars[index].is_ascii_digit() {
        text.push(chars[index]);
        index += 1;
    }
    (text, index)
}

fn skip_spaces(chars: &[char], mut index: usize) -> usize {
    while index < chars.len() && chars[index].is_whitespace() {
        index += 1;
    }
    index
}

fn duration_span(description: &str) -> Option<(i64, i64)> {
    let chars: Vec<char> = description.chars().collect();
    let mut index = 0usize;
    while index < chars.len() {
        if chars[index] != '(' {
            index += 1;
            continue;
        }
        let (first, after_first) = scan_digits(&chars, index + 1);
        if first.is_empty() {
            index += 1;
            continue;
        }
        let dash_at = skip_spaces(&chars, after_first);
        if dash_at >= chars.len() || chars[dash_at] != '-' {
            index += 1;
            continue;
        }
        let second_at = skip_spaces(&chars, dash_at + 1);
        let (second, after_second) = scan_digits(&chars, second_at);
        if second.is_empty() || after_second >= chars.len() || chars[after_second] != ')' {
            index += 1;
            continue;
        }
        let low: i64 = first.parse().ok()?;
        let high: i64 = second.parse().ok()?;
        return Some((low, high));
    }
    None
}

fn range_integers(min: i64, max: i64) -> Vec<Value> {
    if max < min || max - min > 120 {
        return Vec::new();
    }
    let mut out: Vec<Value> = Vec::new();
    let mut current = min;
    while current <= max {
        out.push(Value::from(current));
        current += 1;
    }
    out
}

fn video_durations(item: &Value, duration: Option<&Value>) -> Value {
    if let Some(record) = duration.and_then(Value::as_object) {
        let options = numbers_from(record.get("options"));
        if !options.is_empty() {
            return Value::Array(options.into_iter().map(Value::from).collect());
        }
        let description = record
            .get("description")
            .and_then(Value::as_str)
            .unwrap_or("");
        let span = duration_span(description);
        let min = whole_from(record.get("min")).or_else(|| span.map(|pair| pair.0));
        let max = whole_from(record.get("max"))
            .or_else(|| span.map(|pair| pair.1))
            .or_else(|| whole_from(record.get("default")));
        if let (Some(low), Some(high)) = (min, max) {
            return Value::Array(range_integers(low, high));
        }
    }
    let listed = numbers_from(item.get("durations"));
    if !listed.is_empty() {
        return Value::Array(listed.into_iter().map(Value::from).collect());
    }
    let span_record = item.get("duration_range").and_then(Value::as_object);
    let min = span_record.and_then(|record| whole_from(record.get("min")));
    let max = span_record.and_then(|record| whole_from(record.get("max")));
    match (min, max) {
        (Some(low), Some(high)) => Value::Array(range_integers(low, high)),
        _ => Value::Array(Vec::new()),
    }
}

fn is_option_name(name: &str) -> bool {
    let chars: Vec<char> = name.chars().collect();
    if chars.is_empty() || chars.len() > 64 {
        return false;
    }
    let first = chars[0];
    if !first.is_ascii_alphabetic() {
        return false;
    }
    chars
        .iter()
        .all(|character| character.is_ascii_alphanumeric() || *character == '_')
}

fn mode_choice(options: &[String]) -> Value {
    let has = |name: &str| options.iter().any(|option| option == name);
    let pick = |name: &str| -> Value {
        if has(name) {
            Value::String(name.to_string())
        } else {
            Value::Null
        }
    };
    if has("text-to-video") {
        let mut out = Map::new();
        out.insert("text".to_string(), Value::String("text-to-video".to_string()));
        out.insert("frames".to_string(), pick("image-to-video"));
        out.insert("references".to_string(), pick("reference-to-video"));
        return Value::Object(out);
    }
    if has("t2v") {
        let mut out = Map::new();
        out.insert("text".to_string(), Value::String("t2v".to_string()));
        out.insert("frames".to_string(), pick("omni_reference"));
        out.insert("references".to_string(), pick("omni_reference"));
        return Value::Object(out);
    }
    Value::Null
}

fn catalog_durations(all: &[Value], max: f64) -> Value {
    let cap = max.max(0.0) as usize;
    let mut sorted: Vec<i64> = Vec::new();
    for item in all {
        if let Some(whole) = whole_from(Some(item))
            && !sorted.contains(&whole)
        {
            sorted.push(whole);
        }
    }
    sorted.sort();
    if sorted.len() <= cap {
        return Value::Array(sorted.into_iter().map(Value::from).collect());
    }
    if cap < 2 {
        return Value::Array(Vec::new());
    }
    let step = (sorted.len() - 1) as f64 / (cap - 1) as f64;
    let mut kept: Vec<usize> = Vec::new();
    for place in 0..cap {
        let index = (place as f64 * step).round() as usize;
        if !kept.contains(&index) {
            kept.push(index);
        }
    }
    Value::Array(
        sorted
            .into_iter()
            .enumerate()
            .filter(|(index, _)| kept.contains(index))
            .map(|(_, value)| Value::from(value))
            .collect::<Vec<Value>>(),
    )
}

fn role_texts(description: &str) -> Value {
    let body = strip_media_roles_prefix(description);
    let mut pairs: Vec<Value> = Vec::new();
    for part in body.split(" | ") {
        if let Some(pair) = parse_role_part(part) {
            pairs.push(pair);
        }
    }
    Value::Array(pairs)
}

fn strip_media_roles_prefix(text: &str) -> &str {
    let lowered_prefix = "media roles:";
    if text.len() < lowered_prefix.len() {
        return text;
    }
    let head = &text[..lowered_prefix.len()];
    if !head.eq_ignore_ascii_case(lowered_prefix) {
        return text;
    }
    let rest = &text[lowered_prefix.len()..];
    let mut start = 0usize;
    for character in rest.chars() {
        if character.is_whitespace() {
            start += character.len_utf8();
        } else {
            break;
        }
    }
    &rest[start..]
}

fn parse_role_part(part: &str) -> Option<Value> {
    let dash = part.find('\u{2014}')?;
    let key_side = &part[..dash];
    let key = key_side.trim();
    if key.is_empty() || !key.chars().all(|character| character.is_ascii_lowercase() || character == '_') {
        return None;
    }
    let after_dash = &part[dash + '\u{2014}'.len_utf8()..];
    let value = after_dash.trim_start();
    Some(Value::Array(vec![
        Value::String(key.to_string()),
        Value::String(value.to_string()),
    ]))
}

fn is_size_option(value: &str) -> bool {
    let lowered = value.to_lowercase();
    let Some(digits_end) = lowered.find(|character: char| !character.is_ascii_digit()) else {
        return false;
    };
    let mut index = digits_end;
    if index < lowered.len() && lowered.as_bytes()[index] == b'.' {
        let frac_start = index + 1;
        let mut frac_end = frac_start;
        while frac_end < lowered.len() && lowered.as_bytes()[frac_end].is_ascii_digit() {
            frac_end += 1;
        }
        if frac_end == frac_start {
            return false;
        }
        index = frac_end;
    }
    let suffix = &lowered[index..];
    suffix == "k" || suffix == "p"
}

fn resolution_choice(parameters: &[Value]) -> Value {
    for name in ["resolution", "quality"] {
        let Some(parameter) = parameters.iter().find(|entry| {
            entry
                .as_object()
                .and_then(|record| record.get("name"))
                .and_then(Value::as_str)
                == Some(name)
        }) else {
            continue;
        };
        let Some(record) = parameter.as_object() else {
            continue;
        };
        let options: Vec<String> = record
            .get("options")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(|text| text.to_string()))
                    .filter(|option| is_size_option(option))
                    .collect()
            })
            .unwrap_or_default();
        if options.is_empty() {
            continue;
        }
        let fallback = text_of(record.get("default"));
        let mut ordered: Vec<String> = Vec::new();
        if options.iter().any(|option| option == &fallback) {
            ordered.push(fallback.clone());
        }
        for option in &options {
            if Some(option) != Some(&fallback) || !options.iter().any(|entry| entry == &fallback) {
                ordered.push(option.clone());
            }
        }
        if !options.iter().any(|option| option == &fallback) {
            ordered = options.clone();
        }
        let mut values = Map::new();
        for option in &ordered {
            values.insert(canvas_resolution(option), Value::String(option.clone()));
        }
        let mut out = Map::new();
        out.insert("param".to_string(), Value::String(name.to_string()));
        out.insert("values".to_string(), Value::Object(values));
        out.insert(
            "shown".to_string(),
            Value::Array(
                ordered
                    .iter()
                    .map(|option| Value::String(canvas_resolution(option)))
                    .collect::<Vec<Value>>(),
            ),
        );
        return Value::Object(out);
    }
    Value::Null
}

fn text_of(value: Option<&Value>) -> String {
    value.and_then(Value::as_str).unwrap_or("").to_string()
}

fn aspects_filter(listed: &[Value], allowed: &[Value]) -> Value {
    let mut listed_texts: Vec<String> = Vec::new();
    for entry in listed {
        if let Some(text) = entry.as_str() {
            listed_texts.push(text.to_string());
        }
    }
    let mut out: Vec<Value> = Vec::new();
    for entry in allowed {
        let Some(text) = entry.as_str() else {
            continue;
        };
        if listed_texts.iter().any(|listed| listed == text) {
            out.push(Value::String(text.to_string()));
        }
    }
    Value::Array(out)
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_higgsfield_values_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_higgsfield_values_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
