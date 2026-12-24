use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};
fn pc_value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}
fn pc_op_pi_endpoint(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let mut out = Map::new();
    if flag("isMistral") {
        out.insert("api".to_string(), Value::String("mistral-conversations".to_string()));
        out.insert("baseUrl".to_string(), Value::String(text_of("mistralBaseUrl")));
    } else if let Some(gemini) = record.get("geminiBaseUrl").and_then(Value::as_str) {
        out.insert("api".to_string(), Value::String("google-generative-ai".to_string()));
        out.insert("baseUrl".to_string(), Value::String(gemini.to_string()));
    } else {
        out.insert("api".to_string(), Value::String("openai-completions".to_string()));
        out.insert("baseUrl".to_string(), Value::String(text_of("baseUrl")));
        if !flag("keepsCompat") {
            let mut compat = Map::new();
            compat.insert("supportsStore".to_string(), Value::Bool(false));
            compat.insert("supportsDeveloperRole".to_string(), Value::Bool(false));
            compat.insert("supportsLongCacheRetention".to_string(), Value::Bool(false));
            out.insert("compat".to_string(), Value::Object(compat));
        }
    }
    pc_value_result(Value::Object(out))
}







fn pc_hostname_of(url: &str) -> Option<(String, String, String)> {
    let (scheme, rest) = url.split_once("://")?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..end];
    let hostport = authority.rsplit('@').next().unwrap_or(authority);
    let hostname = if let Some(stripped) = hostport.strip_prefix('[') {
        match stripped.find(']') {
            Some(at) => stripped[..at].to_lowercase(),
            None => stripped.to_lowercase(),
        }
    } else {
        hostport.split(':').next().unwrap_or("").to_lowercase()
    };
    Some((scheme.to_lowercase(), hostport.to_string(), hostname))
}

fn pc_op_keeps_compat(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let base_url = record.get("baseUrl").and_then(Value::as_str).unwrap_or("");
    let host = pc_hostname_of(base_url).map(|(_, _, hostname)| hostname).unwrap_or_default();
    let matched = host == "api.openai.com"
        || host.ends_with(".openai.azure.com")
        || host.ends_with(".cognitiveservices.azure.com")
        || host.ends_with(".services.ai.azure.com")
        || host == "openrouter.ai";
    pc_value_result(Value::Bool(matched))
}

fn pc_op_gemini_base(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let base_url = record.get("baseUrl").and_then(Value::as_str).unwrap_or("");
    let null_result = || pc_value_result(Value::Null);
    let Some((scheme, hostport, hostname)) = pc_hostname_of(base_url) else {
        return null_result();
    };
    if scheme != "https" || hostname != "generativelanguage.googleapis.com" {
        return null_result();
    }
    let rest = base_url.split_once("://").map(|pair| pair.1).unwrap_or("");
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let tail = &rest[authority_end..];
    if tail.contains('?') || tail.contains('#') {
        return null_result();
    }
    let trimmed = tail.trim_end_matches('/');
    let Some(new_path) = trimmed.strip_suffix("/openai") else {
        return null_result();
    };
    pc_value_result(Value::String(format!("{scheme}://{hostport}{new_path}")))
}

fn pc_op_thinking_level_map(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let efforts: Vec<String> = record
        .get("efforts")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect())
        .unwrap_or_default();
    let api = record.get("api").and_then(Value::as_str).unwrap_or("").to_string();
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
    let mut out = Map::new();
    out.insert("off".to_string(), accepted("none"));
    out.insert("minimal".to_string(), accepted("minimal"));
    out.insert("low".to_string(), accepted("low"));
    out.insert("medium".to_string(), accepted("medium"));
    out.insert("high".to_string(), accepted("high"));
    out.insert("xhigh".to_string(), accepted_above_high("xhigh"));
    out.insert("max".to_string(), accepted_above_high("max"));
    pc_value_result(Value::Object(out))
}

fn pc_op_endpoint_secrets(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let providers = record.get("providers").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut out: Vec<Value> = Vec::new();
    for provider in &providers {
        let text_of = |key: &str| provider.get(key).and_then(Value::as_str).unwrap_or("").to_string();
        let names = vec![text_of("id").to_lowercase(), text_of("name").to_lowercase()];
        let mut candidates: Vec<String> = Vec::new();
        candidates.push(text_of("apiKey"));
        if let Some(headers) = provider.get("headers").and_then(Value::as_array) {
            for header in headers {
                if header.get("isSecret") == Some(&Value::Bool(true)) {
                    candidates.push(header.get("value").and_then(Value::as_str).unwrap_or("").to_string());
                }
            }
        }
        for candidate in candidates {
            if !candidate.is_empty() && !names.iter().any(|known| known == &candidate.to_lowercase()) {
                out.push(Value::String(candidate));
            }
        }
    }
    pc_value_result(Value::Array(out))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "keepsPiCompat" => pc_op_keeps_compat(&request),
        "geminiNativeBaseUrl" => pc_op_gemini_base(&request),
        "thinkingLevelMap" => pc_op_thinking_level_map(&request),
        "piCustomEndpointSecrets" => pc_op_endpoint_secrets(&request),
        "piEndpoint" => pc_op_pi_endpoint(&request),
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_pi_custom_endpoints_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_pi_custom_endpoints_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
