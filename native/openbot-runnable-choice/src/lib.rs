use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_str_array(value: &Value, key: &str) -> Option<Vec<String>> {
    let items = value.get(key)?.as_array()?;
    let mut result = Vec::with_capacity(items.len());
    for item in items {
        result.push(item.as_str()?.to_string());
    }
    Some(result)
}


fn pick_runnable(
    starting_provider: &str,
    picker_providers: &[String],
    available: &[bool],
    candidate_ids: &[String],
) -> f64 {
    if starting_provider.is_empty() {
        return -2.0;
    }
    for (index, provider) in picker_providers.iter().enumerate() {
        if provider == starting_provider {
            continue;
        }
        if available.get(index) != Some(&true) {
            continue;
        }
        match candidate_ids.get(index) {
            Some(candidate) if !candidate.is_empty() => return index as f64,
            _ => continue,
        }
    }
    -1.0
}


fn number_result(value: f64) -> Result<Value, String> {
    let number = serde_json::Number::from_f64(value).ok_or_else(|| "invalidRequest".to_string())?;
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Number(number));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "pickRunnable" => {
            let starting_provider = field_str(&request, "startingProvider").ok_or_else(|| "invalidRequest".to_string())?;
            let picker_providers = field_str_array(&request, "pickerProviders").ok_or_else(|| "invalidRequest".to_string())?;
            let raw_available = request.get("available").and_then(Value::as_array).ok_or_else(|| "invalidRequest".to_string())?;
            let mut available = Vec::new();
            for item in raw_available {
                available.push(item.as_bool().ok_or_else(|| "invalidRequest".to_string())?);
            }
            let candidate_ids = field_str_array(&request, "candidateIds").ok_or_else(|| "invalidRequest".to_string())?;
            number_result(pick_runnable(&starting_provider, &picker_providers, &available, &candidate_ids))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_runnable_choice_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_runnable_choice_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
