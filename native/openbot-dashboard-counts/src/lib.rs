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

fn verdicts(parent: &Value, name: &str) -> Result<Vec<Option<bool>>, String> {
    let raw = match parent.get(name) {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut out = Vec::with_capacity(raw.len());
    for item in raw {
        match item {
            Value::Bool(value) => out.push(Some(*value)),
            Value::Null => out.push(None),
            _ => return Err(invalid()),
        }
    }
    Ok(out)
}

fn counts_from(verdicts: &[Option<bool>]) -> (usize, Vec<usize>) {
    let mut count: usize = 0;
    let mut needs: Vec<usize> = Vec::new();
    for (index, verdict) in verdicts.iter().enumerate() {
        match verdict {
            Some(true) => count += 1,
            Some(false) => {}
            None => needs.push(index),
        }
    }
    (count, needs)
}

fn kept_count(request: &Value) -> Result<Value, String> {
    let values = verdicts(request, "verdicts")?;
    let (count, needs) = counts_from(&values);
    let mut result = Map::new();
    result.insert("count".to_string(), Value::from(count as u64));
    result.insert(
        "needs".to_string(),
        Value::Array(needs.into_iter().map(Value::from).collect()),
    );
    Ok(Value::Object(result))
}

fn filter_agent(request: &Value) -> Result<Value, String> {
    let agent_id = string_field(request, "agentId")?;
    let entries = match request.get("entries") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut kept: Vec<Value> = Vec::new();
    for (index, item) in entries.iter().enumerate() {
        let card_agent = string_field(item, "agentId")?;
        if card_agent != agent_id {
            kept.push(Value::from(index as u64));
        }
    }
    let mut result = Map::new();
    result.insert("kept".to_string(), Value::Array(kept));
    Ok(Value::Object(result))
}

fn gone_agents(request: &Value) -> Result<Value, String> {
    let entries = match request.get("entries") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let living = verdicts(request, "living")?;
    if living.len() != entries.len() {
        return Err(invalid());
    }
    let mut gone: Vec<String> = Vec::new();
    let mut needs: Vec<usize> = Vec::new();
    for (index, item) in entries.iter().enumerate() {
        let agent_id = string_field(item, "agentId")?;
        match living[index] {
            Some(true) => {}
            Some(false) => {
                if !gone.contains(&agent_id) {
                    gone.push(agent_id);
                }
            }
            None => needs.push(index),
        }
    }
    let mut result = Map::new();
    result.insert(
        "gone".to_string(),
        Value::Array(gone.into_iter().map(Value::String).collect()),
    );
    result.insert(
        "needs".to_string(),
        Value::Array(needs.into_iter().map(Value::from).collect()),
    );
    Ok(Value::Object(result))
}

fn dc_op_refusal_text(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let reason = record.get("reason").and_then(Value::as_str).unwrap_or("");
    let texts = record.get("texts").and_then(Value::as_object).cloned().unwrap_or_default();
    let pick = |key: &str| {
        texts
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let text = match reason {
        "card-limit" => pick("cardLimit"),
        "unknown-card" => pick("cardGone"),
        "size" => pick("cardSize"),
        "chart" => pick("chart"),
        "content" | "taken-id" => pick("content"),
        "refresh" => pick("refresh"),
        _ => String::new(),
    };
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "refusalText" => dc_op_refusal_text(&request),
        "keptCount" => kept_count(&request),
        "filterAgent" => filter_agent(&request),
        "goneAgents" => gone_agents(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_dashboard_counts_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_dashboard_counts_next(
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
