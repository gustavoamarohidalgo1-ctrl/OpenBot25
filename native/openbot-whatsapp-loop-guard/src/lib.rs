use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn bool_field(parent: &Value, name: &str) -> Result<bool, String> {
    match parent.get(name) {
        Some(Value::Bool(value)) => Ok(*value),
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

fn finite_number(value: &Value) -> Result<f64, String> {
    match value {
        Value::Number(number) => {
            let parsed = number.as_f64().ok_or_else(invalid)?;
            if parsed.is_finite() {
                Ok(parsed)
            } else {
                Err(invalid())
            }
        }
        _ => Err(invalid()),
    }
}

fn number_list(parent: &Value, name: &str) -> Result<Vec<f64>, String> {
    let raw = match parent.get(name) {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut out = Vec::with_capacity(raw.len());
    for item in raw {
        out.push(finite_number(item)?);
    }
    Ok(out)
}

fn window_list(parent: &Value) -> Result<Vec<(f64, f64)>, String> {
    let raw = match parent.get("windows") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut out = Vec::with_capacity(raw.len());
    for item in raw {
        let pair = match item {
            Value::Array(pair) if pair.len() == 2 => pair,
            _ => return Err(invalid()),
        };
        out.push((finite_number(&pair[0])?, finite_number(&pair[1])?));
    }
    Ok(out)
}

fn span_of(at: f64, ms_ago: f64, span_ms: f64) -> Result<f64, String> {
    let value = ((at - ms_ago) / span_ms).floor();
    if value.is_finite() {
        Ok(value)
    } else {
        Err(invalid())
    }
}

fn outcome(action: &str, spans: Vec<f64>, paused_until: f64) -> Result<Value, String> {
    if !paused_until.is_finite() {
        return Err(invalid());
    }
    let mut span_values: Vec<Value> = Vec::with_capacity(spans.len());
    for span in spans {
        let number = serde_json::Number::from_f64(span).ok_or_else(invalid)?;
        span_values.push(Value::Number(number));
    }
    let paused_number = serde_json::Number::from_f64(paused_until).ok_or_else(invalid)?;
    let mut result = Map::new();
    result.insert("action".to_string(), Value::String(action.to_string()));
    result.insert("spans".to_string(), Value::Array(span_values));
    result.insert("pausedUntil".to_string(), Value::Number(paused_number));
    Ok(Value::Object(result))
}

fn self_chat_limit(request: &Value) -> Result<Value, String> {
    let at = finite_field(request, "at")?;
    let is_cancel = bool_field(request, "isCancel")?;
    let spans_input = number_list(request, "spans")?;
    let paused_until = finite_field(request, "pausedUntil")?;
    let span_ms = finite_field(request, "spanMs")?;
    let kept_ms = finite_field(request, "keptMs")?;
    let pause_ms = finite_field(request, "pauseMs")?;
    let windows = window_list(request)?;
    if span_ms == 0.0 {
        return Err(invalid());
    }
    if is_cancel {
        return outcome("allow", spans_input, paused_until);
    }
    if at < paused_until {
        return outcome("paused", spans_input, paused_until);
    }
    let kept_bound = span_of(at, kept_ms, span_ms)?;
    let mut spans: Vec<f64> = Vec::new();
    for kept in spans_input {
        if kept > kept_bound && !spans.contains(&kept) {
            spans.push(kept);
        }
    }
    let current = (at / span_ms).floor();
    if !current.is_finite() {
        return Err(invalid());
    }
    if !spans.contains(&current) {
        spans.push(current);
    }
    let mut over = false;
    for (window_ms, max_spans) in &windows {
        let oldest = span_of(at, *window_ms, span_ms)?;
        let mut count = 0usize;
        for kept in &spans {
            if *kept > oldest {
                count += 1;
            }
        }
        if (count as f64) > *max_spans {
            over = true;
            break;
        }
    }
    if !over {
        return outcome("allow", spans, paused_until);
    }
    outcome("pause", Vec::new(), at + pause_ms)
}

fn wg_bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn wg_op_is_other_openbot_post(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    if flag("spacerMatch") || flag("namedPostMatch") || flag("failureReason") {
        return wg_bool_result(true);
    }
    let trimmed = record.get("trimmed").and_then(Value::as_str).unwrap_or("");
    if let Some(posts) = record.get("posts").and_then(Value::as_array) {
        if posts.iter().any(|post| post.as_str() == Some(trimmed)) {
            return wg_bool_result(true);
        }
    }
    if let Some(menus) = record.get("menus").and_then(Value::as_array) {
        if menus
            .iter()
            .filter_map(Value::as_str)
            .any(|menu| trimmed.ends_with(menu))
        {
            return wg_bool_result(true);
        }
    }
    wg_bool_result(false)
}

fn wg_op_open_bot_posts(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut out = Map::new();
    out.insert(
        "posts".to_string(),
        record.get("posts").cloned().unwrap_or(Value::Array(Vec::new())),
    );
    out.insert(
        "menus".to_string(),
        record.get("menus").cloned().unwrap_or(Value::Array(Vec::new())),
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "openBotPosts" => wg_op_open_bot_posts(&request),
        "isOtherOpenBotPost" => wg_op_is_other_openbot_post(&request),
        "selfChatLimit" => self_chat_limit(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_whatsapp_loop_guard_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_whatsapp_loop_guard_next(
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
