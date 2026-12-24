use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const FINISHED_PRUNE_SIZE: usize = 256;
const REQUEST_KEEP_MS: f64 = 60_000.0;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn string_field(parent: &Value, name: &str) -> Result<String, String> {
    match parent.get(name) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn number_field(parent: &Value, name: &str) -> Result<f64, String> {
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

fn page_work(request: &Value) -> Result<Value, String> {
    let resource_type = string_field(request, "resourceType")?;
    let accepted = matches!(resource_type.as_str(), "mainFrame" | "subFrame" | "xhr");
    let mut result = Map::new();
    result.insert("accepted".to_string(), Value::Bool(accepted));
    Ok(Value::Object(result))
}

fn pending_count(request: &Value) -> Result<Value, String> {
    let since = number_field(request, "since")?;
    let open = match request.get("open") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let finished = match request.get("finished") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut finished_times: Vec<(String, f64)> = Vec::with_capacity(finished.len());
    for item in finished {
        finished_times.push((string_field(item, "url")?, number_field(item, "finishedAt")?));
    }
    let mut pending: usize = 0;
    for item in open {
        let url = string_field(item, "url")?;
        let started_at = number_field(item, "startedAt")?;
        if started_at < since {
            continue;
        }
        let suppressed = finished_times
            .iter()
            .any(|(finished_url, finished_at)| {
                finished_url == &url && *finished_at >= since && *finished_at <= started_at
            });
        if !suppressed {
            pending += 1;
        }
    }
    let mut result = Map::new();
    result.insert("pending".to_string(), Value::from(pending as u64));
    Ok(Value::Object(result))
}

fn prune_open(request: &Value) -> Result<Value, String> {
    let now = number_field(request, "now")?;
    let entries = match request.get("entries") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut ids: Vec<Value> = Vec::new();
    for item in entries {
        let id = number_field(item, "id")?;
        let started_at = number_field(item, "startedAt")?;
        if now - started_at > REQUEST_KEEP_MS {
            ids.push(serde_json::Number::from_f64(id)
                .map(Value::Number)
                .ok_or_else(invalid)?);
        }
    }
    let mut result = Map::new();
    result.insert("ids".to_string(), Value::Array(ids));
    Ok(Value::Object(result))
}

fn prune_finished(request: &Value) -> Result<Value, String> {
    let now = number_field(request, "now")?;
    let entries = match request.get("entries") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut urls: Vec<Value> = Vec::new();
    let mut kept: Vec<(String, f64)> = Vec::new();
    for item in entries {
        let url = string_field(item, "url")?;
        let finished_at = number_field(item, "finishedAt")?;
        if now - finished_at > REQUEST_KEEP_MS {
            urls.push(Value::String(url));
        } else {
            kept.push((url, finished_at));
        }
    }
    let remaining = kept.len();
    if remaining > FINISHED_PRUNE_SIZE {
        let excess = remaining - FINISHED_PRUNE_SIZE / 2;
        for (url, _) in kept.iter().take(excess) {
            urls.push(Value::String(url.clone()));
        }
    }
    let mut result = Map::new();
    result.insert("urls".to_string(), Value::Array(urls));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "pageWork" => page_work(&request),
        "pendingCount" => pending_count(&request),
        "pruneOpen" => prune_open(&request),
        "pruneFinished" => prune_finished(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_browser_page_requests_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_browser_page_requests_next(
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
