use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn decision(action: &str, consumed: usize) -> Value {
    let mut out = Map::new();
    out.insert("action".to_string(), Value::String(action.to_string()));
    out.insert("consumed".to_string(), Value::from(consumed as i64));
    Value::Object(out)
}

fn socks_step(step: i64, bytes: &[i64]) -> Result<Value, String> {
    match step {
        0 => {
            if bytes.len() < 2 {
                return Ok(decision("wait", 0));
            }
            if bytes[0] != 5 {
                return Ok(decision("fail", 0));
            }
            if bytes[1] != 2 {
                return Ok(decision("signIn", 0));
            }
            Ok(decision("advance", 2))
        }
        1 => {
            if bytes.len() < 2 {
                return Ok(decision("wait", 0));
            }
            if bytes[1] != 0 {
                return Ok(decision("signIn", 0));
            }
            Ok(decision("advance", 2))
        }
        2 => {
            if bytes.len() < 5 {
                return Ok(decision("wait", 0));
            }
            if bytes[0] != 5 || bytes[1] != 0 {
                return Ok(decision("fail", 0));
            }
            let address_length: i64 = match bytes[3] {
                1 => 4,
                4 => 16,
                3 => 1 + bytes[4],
                _ => -1,
            };
            if address_length < 0 {
                return Ok(decision("fail", 0));
            }
            let total = 4 + address_length as usize + 2;
            if bytes.len() < total {
                Ok(decision("wait", 0))
            } else {
                Ok(decision("advance", total))
            }
        }
        _ => Err("invalidRequest".to_string()),
    }
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "socksStep" => {
            let step = request
                .get("step")
                .and_then(Value::as_i64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let data = request
                .get("data")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut bytes: Vec<i64> = Vec::new();
            for item in data {
                let Some(number) = item.as_i64() else {
                    return Err("invalidRequest".to_string());
                };
                bytes.push(number);
            }
            value_result(socks_step(step, &bytes)?)
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_socks_step_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_socks_step_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
