use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn failure_code(code: Option<&Value>) -> Value {
    match code {
        Some(Value::Number(number)) => Value::Number(number.clone()),
        Some(Value::String(text)) => Value::String(text.clone()),
        _ => Value::Null,
    }
}

fn join_win32(parts: &[&str]) -> String {
    let mut joined = String::new();
    for part in parts.iter().filter(|part| !part.is_empty()) {
        if joined.is_empty() {
            joined.push_str(part);
            continue;
        }
        if !joined.ends_with(['\\', '/']) {
            joined.push('\\');
        }
        joined.push_str(part.trim_start_matches(['\\', '/']));
    }
    joined
}

fn pid_text(pid: f64) -> String {
    if pid == pid.trunc() && pid.abs() < 9_007_199_254_740_992.0 {
        (pid as i64).to_string()
    } else {
        pid.to_string()
    }
}

fn taskkill_command(pid: f64, system_root: Option<&str>) -> Value {
    let root = system_root.unwrap_or("C:\\Windows");
    let command = join_win32(&[root, "System32", "taskkill.exe"]);
    let args = vec![
        Value::String("/pid".to_string()),
        Value::String(pid_text(pid)),
        Value::String("/T".to_string()),
        Value::String("/F".to_string()),
    ];
    let mut out = Map::new();
    out.insert("command".to_string(), Value::String(command));
    out.insert("args".to_string(), Value::Array(args));
    Value::Object(out)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "taskkillFailureCode" => {
            let code = request.get("code").filter(|value| !value.is_null());
            value_result(failure_code(code))
        }
        "taskkillCommand" => {
            let pid = request
                .get("pid")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let root = request.get("systemRoot").and_then(Value::as_str);
            value_result(taskkill_command(pid, root))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_windows_process_tree_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_windows_process_tree_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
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
