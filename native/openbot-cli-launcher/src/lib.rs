use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};






fn cl_value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn cl_op_launcher_target(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let comspec_raw = text_of("comspec");
    let command = if comspec_raw.is_empty() {
        "cmd.exe".to_string()
    } else {
        comspec_raw
    };
    let script = text_of("script").replace('%', "%%");
    let args: Vec<String> = record
        .get("args")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect())
        .unwrap_or_default();
    let joined = args.join(" ");
    let mut out = Map::new();
    out.insert("command".to_string(), Value::String(command));
    out.insert(
        "args".to_string(),
        Value::Array(vec![
            Value::String("/d".to_string()),
            Value::String("/s".to_string()),
            Value::String("/c".to_string()),
            Value::String(format!("\"\"{script}\" {joined}\"")),
        ]),
    );
    out.insert("windowsVerbatimArguments".to_string(), Value::Bool(true));
    cl_value_result(Value::Object(out))
}

fn cl_op_keep_version_read(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let now = record.get("now").and_then(Value::as_f64).unwrap_or(0.0);
    let reuse_ms = record.get("reuseMs").and_then(Value::as_f64).unwrap_or(0.0);
    let mut expired: Vec<Value> = Vec::new();
    if let Some(entries) = record.get("entries").and_then(Value::as_array) {
        for entry in entries {
            let read_at = entry.get("readAt").and_then(Value::as_f64).unwrap_or(0.0);
            if now - read_at >= reuse_ms {
                expired.push(entry.get("key").cloned().unwrap_or(Value::Null));
            }
        }
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Array(expired));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "keepWindowsVersionRead" => cl_op_keep_version_read(&request),
        "windowsLauncherScriptTarget" => cl_op_launcher_target(&request),
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_cli_launcher_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_cli_launcher_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
