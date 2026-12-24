use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn join_path(first: &str, rest: &[&str], separator: &str) -> String {
    let mut acc = first.to_string();
    for part in rest {
        if acc.ends_with(separator) {
            acc.push_str(part);
        } else {
            acc.push_str(separator);
            acc.push_str(part);
        }
    }
    acc
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "tempEnv" => {
            let directory = field_str(&request, "directory").ok_or_else(invalid)?;
            let mut env = Map::new();
            env.insert("TMP".to_string(), Value::String(directory.to_string()));
            env.insert("TEMP".to_string(), Value::String(directory.to_string()));
            env.insert("TMPDIR".to_string(), Value::String(directory.to_string()));
            let mut result = Map::new();
            result.insert("env".to_string(), Value::Object(env));
            Ok(Value::Object(result))
        }
        "diskSpaceRefused" => {
            let available = request.get("available").and_then(Value::as_f64).ok_or_else(invalid)?;
            let required = request.get("required").and_then(Value::as_f64).ok_or_else(invalid)?;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(available < required));
            Ok(Value::Object(result))
        }
        "sweepPaths" => {
            let root = field_str(&request, "root").ok_or_else(invalid)?;
            let windows = request.get("windows").and_then(Value::as_bool).unwrap_or(false);
            let separator = if windows { "\\" } else { "/" };
            let entries = request.get("entries").and_then(Value::as_array).ok_or_else(invalid)?;
            let mut paths: Vec<Value> = Vec::new();
            for entry in entries {
                let pair = entry.as_array().ok_or_else(invalid)?;
                if pair.len() != 2 {
                    return Err(invalid());
                }
                let provider = pair[0].as_str().ok_or_else(invalid)?;
                let runs = pair[1].as_array().ok_or_else(invalid)?;
                for run in runs {
                    let run_name = run.as_str().ok_or_else(invalid)?;
                    paths.push(Value::String(join_path(root, &[provider, run_name], separator)));
                }
            }
            let mut result = Map::new();
            result.insert("paths".to_string(), Value::Array(paths));
            Ok(Value::Object(result))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_provider_temp_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_provider_temp_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
        Err(_) => serde_json::json!({ "ok": false, "code": "internal".to_string() }).to_string(),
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
