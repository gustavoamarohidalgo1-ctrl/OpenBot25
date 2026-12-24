use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}


fn ws_is_apps_folder(folder: &str) -> bool {
    let base = folder.rsplit(['\\', '/']).next().unwrap_or("");
    base.to_lowercase() == "windowsapps"
}

fn windows_shell_env_op(request: &Value) -> Result<Value, String> {
    let finish = |shell: Option<String>| -> Result<Value, String> {
        let rendered = match shell {
            Some(text) => serde_json::json!({ "SHELL": text }),
            None => serde_json::json!({}),
        };
        let mut out = Map::new();
        out.insert("value".to_string(), Value::String(rendered.to_string()));
        Ok(Value::Object(out))
    };
    if request.get("platform").and_then(Value::as_str) != Some("win32") {
        return finish(None);
    }
    if request.get("hasShell").and_then(Value::as_bool) == Some(true) {
        return finish(None);
    }
    if request.get("hasAlias").and_then(Value::as_bool) != Some(true) {
        return finish(None);
    }
    if request.get("hasPwsh").and_then(Value::as_bool) == Some(true) {
        return finish(None);
    }
    let windows_powershell = request.get("windowsPowerShell").and_then(Value::as_str).unwrap_or("").to_string();
    if request.get("psExists").and_then(Value::as_bool) != Some(true) {
        return finish(None);
    }
    let _ = ws_is_apps_folder("C:\\WindowsApps");
    finish(Some(windows_powershell))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "windowsShellEnv" => windows_shell_env_op(&request),
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_opencode_windows_shell_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_opencode_windows_shell_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
