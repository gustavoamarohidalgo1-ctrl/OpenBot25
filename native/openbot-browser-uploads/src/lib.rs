use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn bu_op_reserve_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let number = |key: &str| record.get(key).and_then(Value::as_f64).unwrap_or(0.0);
    let input_count =
        number("rootsSize") + number("reservedNewInputs") + number("additionalInput");
    let code = if flag("sameInputActive") {
        "sameInput"
    } else if input_count > number("maxInputsPerTab") {
        "tooManyInputs"
    } else if number("tabBytes") > number("maxBytesPerTab") {
        "tooManyTabBytes"
    } else if number("totalBytes") > number("maxBytesTotal") {
        "tooManyTotalBytes"
    } else {
        "ok"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "reserveDecision" => bu_op_reserve_decision(&request),
        "uploadKey" => {
            let stats = request.get("stats").and_then(Value::as_array).ok_or_else(invalid)?;
            let settled_ms = request
                .get("settledMs")
                .and_then(Value::as_f64)
                .ok_or_else(invalid)?;
            let mut rows: Vec<Value> = Vec::new();
            let mut unsettled = false;
            for stat in stats {
                let ino_zero = stat.get("inoZero").and_then(Value::as_bool).unwrap_or(false);
                let age_ms = stat.get("ageMs").and_then(Value::as_f64).ok_or_else(invalid)?;
                if ino_zero || age_ms < settled_ms {
                    unsettled = true;
                }
                let text = |key: &str| -> Result<Value, String> {
                    Ok(Value::String(
                        stat.get(key)
                            .and_then(Value::as_str)
                            .ok_or_else(invalid)?
                            .to_string(),
                    ))
                };
                rows.push(Value::Array(vec![
                    text("base")?,
                    text("dev")?,
                    text("ino")?,
                    text("size")?,
                    text("mtimeNs")?,
                    text("ctimeNs")?,
                ]));
            }
            let mut result = Map::new();
            result.insert("settled".to_string(), Value::Bool(!unsettled));
            result.insert(
                "key".to_string(),
                if unsettled {
                    Value::Null
                } else {
                    Value::String(serde_json::to_string(&rows).map_err(|_| invalid())?)
                },
            );
            Ok(Value::Object(result))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_browser_uploads_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_browser_uploads_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
