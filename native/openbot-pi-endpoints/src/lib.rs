use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}


fn pe_text(record: &Map<String, Value>, key: &str) -> String {
    record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn pe_thinking_map(efforts: &[String], api: &str) -> Map<String, Value> {
    let accepted = |effort: &str| -> Value {
        if efforts.iter().any(|known| known == effort) {
            Value::String(effort.to_string())
        } else {
            Value::Null
        }
    };
    let accepted_above_high = |effort: &str| -> Value {
        if api == "google-generative-ai" {
            Value::Null
        } else {
            accepted(effort)
        }
    };
    let mut map = Map::new();
    map.insert("off".to_string(), accepted("none"));
    map.insert("minimal".to_string(), accepted("minimal"));
    map.insert("low".to_string(), accepted("low"));
    map.insert("medium".to_string(), accepted("medium"));
    map.insert("high".to_string(), accepted("high"));
    map.insert("xhigh".to_string(), accepted_above_high("xhigh"));
    map.insert("max".to_string(), accepted_above_high("max"));
    map
}


fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {

        "endpointPayload" => {
            let endpoint = request.get("endpoint").and_then(Value::as_object).cloned().unwrap_or_default();
            let pi_api = request.get("piApi").and_then(Value::as_object).cloned().unwrap_or_default();
            let api = pe_text(&pi_api, "api");
            let max_tokens: Vec<Value> = request.get("maxTokens").and_then(Value::as_array).cloned().unwrap_or_default();
            let default_context = request.get("defaultContextWindow").and_then(Value::as_i64).unwrap_or(0);
            let mut rendered = Map::new();
            rendered.insert("id".to_string(), Value::String(pe_text(&endpoint, "id")));
            rendered.insert("name".to_string(), Value::String(pe_text(&endpoint, "name")));
            for key in ["api", "baseUrl", "compat"] {
                if let Some(value) = pi_api.get(key) {
                    rendered.insert(key.to_string(), value.clone());
                }
            }
            let api_key = endpoint.get("apiKey").and_then(Value::as_str).map(|text| text.to_string());
            rendered.insert(
                "apiKey".to_string(),
                api_key.clone().map_or(Value::Null, Value::String),
            );
            rendered.insert(
                "authHeader".to_string(),
                Value::Bool(api == "openai-completions" && api_key.as_deref().is_some_and(|text| !text.is_empty())),
            );
            let mut headers = Map::new();
            if let Some(header_list) = endpoint.get("headers").and_then(Value::as_array) {
                for header in header_list {
                    if let Some(record) = header.as_object() {
                        headers.insert(pe_text(record, "name"), Value::String(pe_text(record, "value")));
                    }
                }
            }
            rendered.insert("headers".to_string(), Value::Object(headers));
            let mut models: Vec<Value> = Vec::new();
            if let Some(model_list) = endpoint.get("models").and_then(Value::as_array) {
                for (index, model_value) in model_list.iter().enumerate() {
                    let Some(model) = model_value.as_object() else {
                        continue;
                    };
                    let context_window = model.get("contextWindow").and_then(Value::as_i64).unwrap_or(default_context);
                    let mut entry = serde_json::json!({
                        "id": pe_text(model, "id"),
                        "name": pe_text(model, "name"),
                        "contextWindow": context_window,
                        "maxTokens": max_tokens.get(index).cloned().unwrap_or(Value::Null),
                    });
                    let efforts: Vec<String> = model
                        .get("reasoningEfforts")
                        .and_then(Value::as_array)
                        .map(|items| items.iter().filter_map(|item| item.as_str().map(|text| text.to_string())).collect())
                        .unwrap_or_default();
                    if !efforts.is_empty() {
                        if let Some(record) = entry.as_object_mut() {
                            record.insert("thinkingLevelMap".to_string(), Value::Object(pe_thinking_map(&efforts, &api)));
                        }
                    }
                    let has_image = model
                        .get("inputs")
                        .and_then(Value::as_array)
                        .is_some_and(|items| items.iter().any(|item| item.as_str() == Some("image")));
                    if let Some(record) = entry.as_object_mut() {
                        record.insert(
                            "input".to_string(),
                            Value::Array(
                                if has_image {
                                    vec![Value::String("text".to_string()), Value::String("image".to_string())]
                                } else {
                                    vec![Value::String("text".to_string())]
                                },
                            ),
                        );
                    }
                    models.push(entry);
                }
            }
            rendered.insert("models".to_string(), Value::Array(models));
            string_result(Value::Object(rendered).to_string())
        }

        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_pi_endpoints_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_pi_endpoints_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
