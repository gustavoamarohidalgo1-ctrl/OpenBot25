use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_opt_str<'a>(value: &'a Value, key: &str) -> Option<Option<&'a str>> {
    match value.get(key) {
        Some(Value::Null) => Some(None),
        Some(other) => other.as_str().map(Some),
        None => None,
    }
}


fn grok_home(env_value: Option<&str>, home: &str) -> String {
    if let Some(value) = env_value {
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    if home.is_empty() {
        return ".grok".to_string();
    }
    if home.ends_with('/') {
        format!("{home}.grok")
    } else {
        format!("{home}/.grok")
    }
}


fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}




fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "grokRateLimits" => {
            let used_percent = request.get("usedPercent").and_then(Value::as_f64);
            let Some(used_percent) = used_percent else {
                let rendered = serde_json::json!({ "rateLimits": null, "rateLimitsByLimitId": null });
                let mut out = Map::new();
                out.insert("value".to_string(), Value::String(rendered.to_string()));
                return Ok(Value::Object(out));
            };
            let start_ms = request.get("startMs").and_then(Value::as_f64);
            let end_ms = request.get("endMs").and_then(Value::as_f64);
            let duration_mins = match (start_ms, end_ms) {
                (Some(start), Some(end)) if start.is_finite() && end.is_finite() => Some((end - start) / 60_000.0),
                _ => None,
            };
            let period_type = request.get("periodType").and_then(Value::as_str).map(|text| text.to_string());
            let weekly = match &period_type {
                Some(text) => text.to_lowercase().contains("weekly"),
                None => duration_mins.is_some_and(|duration| (duration - 10_080.0).abs() <= 504.0),
            };
            let window = duration_mins.or_else(|| if weekly { Some(10_080.0) } else { None });
            let rendered = serde_json::json!({
                "rateLimits": {
                    "limitId": "grok",
                    "primary": null,
                    "secondary": {
                        "usedPercent": used_percent,
                        "windowDurationMins": window,
                        "resetsAt": end_ms.filter(|value| value.is_finite()).map(|value| value / 1000.0),
                    },
                },
                "rateLimitsByLimitId": null,
            });
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(rendered.to_string()));
            Ok(Value::Object(out))
        }
        "grokArgv" => {
            let media = request.get("media").and_then(Value::as_bool) == Some(true);
            let generation = request.get("generation").and_then(Value::as_bool) == Some(true);
            let tools: Vec<String> = request
                .get("tools")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| item.as_str().map(|text| text.to_string()))
                        .collect()
                })
                .unwrap_or_default();
            let mut argv: Vec<String> = vec!["--no-auto-update".to_string()];
            if media {
                argv.push("--no-subagents".to_string());
                argv.push("--disable-web-search".to_string());
                for tool in &tools {
                    argv.push("--deny".to_string());
                    argv.push(tool.clone());
                }
                argv.push("--deny".to_string());
                argv.push("mcp__*".to_string());
            } else if generation {
                argv.push("--tools=".to_string());
                argv.push("--deny".to_string());
                argv.push("*".to_string());
                argv.push("--no-subagents".to_string());
                argv.push("--disable-web-search".to_string());
            } else {
                argv.push("--permission-mode".to_string());
                argv.push("default".to_string());
            }
            argv.push("agent".to_string());
            argv.push("stdio".to_string());
            let rendered = Value::Array(argv.into_iter().map(Value::String).collect());
            string_result(rendered.to_string())
        }
        "grokHome" => {
            let env_value = field_opt_str(&request, "grokHome").ok_or_else(|| "invalidRequest".to_string())?;
            let home = field_str(&request, "home").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(grok_home(env_value, home))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_grok_home_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_grok_home_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
