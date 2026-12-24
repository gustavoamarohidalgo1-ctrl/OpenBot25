use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn matches_text_video(name: &str) -> bool {
    if name == "t2v" {
        return true;
    }
    let Some(rest) = name.strip_prefix("text") else {
        return false;
    };
    let rest = rest.strip_prefix('-').or_else(|| rest.strip_prefix('_')).unwrap_or(rest);
    let Some(tail) = rest.strip_prefix("to") else {
        return false;
    };
    let tail = tail.strip_prefix('-').or_else(|| tail.strip_prefix('_')).unwrap_or(tail);
    tail == "video"
}

fn matches_image_video(name: &str) -> bool {
    if name == "i2v" {
        return true;
    }
    let Some(rest) = name.strip_prefix("image") else {
        return false;
    };
    let rest = rest.strip_prefix('-').or_else(|| rest.strip_prefix('_')).unwrap_or(rest);
    let Some(tail) = rest.strip_prefix("to") else {
        return false;
    };
    let tail = tail.strip_prefix('-').or_else(|| tail.strip_prefix('_')).unwrap_or(tail);
    tail == "video"
}

fn matches_reference_video(name: &str) -> bool {
    if name == "r2v" {
        return true;
    }
    let Some(rest) = name.strip_prefix("reference") else {
        return false;
    };
    let rest = rest.strip_prefix('-').or_else(|| rest.strip_prefix('_')).unwrap_or(rest);
    let Some(tail) = rest.strip_prefix("to") else {
        return false;
    };
    let tail = tail.strip_prefix('-').or_else(|| tail.strip_prefix('_')).unwrap_or(tail);
    tail == "video"
}

fn mode_inputs(value: &str, takes: &[String], all_inputs: &[String]) -> Option<Vec<String>> {
    let name = value.to_lowercase();
    let wanted: Vec<String> = if matches_text_video(&name) {
        Vec::new()
    } else if matches_image_video(&name) || name.contains("frame") {
        vec!["frames".to_string()]
    } else if matches_reference_video(&name) {
        vec![
            "references".to_string(),
            "videos".to_string(),
            "audios".to_string(),
        ]
    } else if name.contains("omni") || name.contains("reference") {
        all_inputs.to_vec()
    } else {
        return None;
    };
    Some(
        wanted
            .into_iter()
            .filter(|input| takes.iter().any(|taken| taken == input))
            .collect(),
    )
}

fn is_option_value(value: &str, max_text: f64) -> bool {
    !value.is_empty() && value.chars().count() <= max_text.max(0.0) as usize
}

fn chosen_modes(
    options: &[String],
    takes: &[String],
    all_inputs: &[String],
    max_text: f64,
    max_modes: f64,
) -> Value {
    let mut seen: Vec<String> = Vec::new();
    let mut modes: Vec<Value> = Vec::new();
    let cap = max_modes.max(0.0) as usize;
    for option in options {
        if seen.iter().any(|entry| entry == option) {
            continue;
        }
        seen.push(option.clone());
        let Some(inputs) = mode_inputs(option, takes, all_inputs) else {
            continue;
        };
        if is_option_value(option, max_text) && modes.len() < cap {
            let mut entry = Map::new();
            entry.insert("value".to_string(), Value::String(option.clone()));
            entry.insert(
                "inputs".to_string(),
                Value::Array(inputs.into_iter().map(Value::String).collect::<Vec<Value>>()),
            );
            modes.push(Value::Object(entry));
        }
    }
    if modes.len() >= 2 {
        Value::Array(modes)
    } else {
        Value::Array(Vec::new())
    }
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "modeInputsAll" => {
            let value = request
                .get("value")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let collect = |key: &str| -> Result<Vec<String>, String> {
                let items = request
                    .get(key)
                    .and_then(Value::as_array)
                    .ok_or_else(|| "invalidRequest".to_string())?;
                let mut out: Vec<String> = Vec::new();
                for item in items {
                    let Some(text) = item.as_str() else {
                        return Err("invalidRequest".to_string());
                    };
                    out.push(text.to_string());
                }
                Ok(out)
            };
            let takes = collect("takes")?;
            let all_inputs = collect("allInputs")?;
            let stored = match mode_inputs(value, &takes, &all_inputs) {
                Some(inputs) => Value::Array(inputs.into_iter().map(Value::String).collect::<Vec<Value>>()),
                None => Value::Null,
            };
            value_result(stored)
        }
        "chosenModesAll" => {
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
            let collect = |key: &str| -> Result<Vec<String>, String> {
                let items = request
                    .get(key)
                    .and_then(Value::as_array)
                    .ok_or_else(|| "invalidRequest".to_string())?;
                let mut out: Vec<String> = Vec::new();
                for item in items {
                    let Some(text) = item.as_str() else {
                        return Err("invalidRequest".to_string());
                    };
                    out.push(text.to_string());
                }
                Ok(out)
            };
            let takes = collect("takes")?;
            let all_inputs = collect("allInputs")?;
            let max_text = request
                .get("maxText")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let max_modes = request
                .get("maxModes")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(chosen_modes(&options, &takes, &all_inputs, max_text, max_modes))
        }
        "isOptionValueAll" => {
            let value = request
                .get("value")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let max_text = request
                .get("maxText")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Value::Bool(is_option_value(value, max_text)),
            );
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_mode_inputs_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_mode_inputs_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
