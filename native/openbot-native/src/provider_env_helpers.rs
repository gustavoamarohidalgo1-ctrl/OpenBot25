use serde_json::{Map, Value};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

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

fn grok_rate_limits(record: &Map<String, Value>) -> Value {
    let Some(used_percent) = record.get("usedPercent").and_then(Value::as_f64) else {
        return serde_json::json!({ "rateLimits": null, "rateLimitsByLimitId": null });
    };
    let start_ms = record.get("startMs").and_then(Value::as_f64);
    let end_ms = record.get("endMs").and_then(Value::as_f64);
    let duration_mins = match (start_ms, end_ms) {
        (Some(start), Some(end)) if start.is_finite() && end.is_finite() => Some((end - start) / 60_000.0),
        _ => None,
    };
    let period_type = record.get("periodType").and_then(Value::as_str);
    let weekly = match period_type {
        Some(text) => text.to_lowercase().contains("weekly"),
        None => duration_mins.is_some_and(|duration| (duration - 10_080.0).abs() <= 504.0),
    };
    let window = duration_mins.or(if weekly { Some(10_080.0) } else { None });
    serde_json::json!({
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
    })
}

fn grok_argv(record: &Map<String, Value>) -> Value {
    let media = record.get("media").and_then(Value::as_bool) == Some(true);
    let generation = record.get("generation").and_then(Value::as_bool) == Some(true);
    let tools: Vec<&str> = record
        .get("tools")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let mut argv: Vec<String> = vec!["--no-auto-update".to_string()];
    if media {
        argv.push("--no-subagents".to_string());
        argv.push("--disable-web-search".to_string());
        for tool in tools {
            argv.push("--deny".to_string());
            argv.push(tool.to_string());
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
    Value::Array(argv.into_iter().map(Value::String).collect())
}

fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

fn skip_spaces(bytes: &[u8], mut pos: usize) -> usize {
    while pos < bytes.len() && is_space(bytes[pos]) {
        pos += 1;
    }
    pos
}

fn global_kimi_env() -> Map<String, Value> {
    let mut env = Map::new();
    env.insert(
        "KIMI_CODE_OAUTH_HOST".to_string(),
        Value::String("https://auth.kimi.ai".to_string()),
    );
    env.insert(
        "KIMI_CODE_BASE_URL".to_string(),
        Value::String("https://api.kimi.ai/coding/v1".to_string()),
    );
    env
}

fn kimi_config_matches(config: &str) -> bool {
    let bytes = config.as_bytes();
    let mut starts = vec![0usize];
    for index in 1..bytes.len() {
        if bytes[index - 1] == b'\n' || bytes[index - 1] == b'\r' {
            starts.push(index);
        }
    }
    for start in starts {
        let mut pos = skip_spaces(bytes, start);
        if !bytes[pos..].starts_with(b"base_url") {
            continue;
        }
        pos = skip_spaces(bytes, pos + "base_url".len());
        if bytes.get(pos) != Some(&b'=') {
            continue;
        }
        pos = skip_spaces(bytes, pos + 1);
        if !matches!(bytes.get(pos), Some(b'"' | b'\'')) {
            continue;
        }
        if bytes[pos + 1..].starts_with(b"https://api.kimi.ai/") {
            return true;
        }
    }
    false
}

fn is_python_kimi_cli(version: &str) -> bool {
    let bytes = version.as_bytes();
    let mut pos = skip_spaces(bytes, 0);
    let mut negative = false;
    if matches!(bytes.get(pos), Some(b'+' | b'-')) {
        negative = bytes[pos] == b'-';
        pos += 1;
    }
    let digits_start = pos;
    let mut value: i128 = 0;
    while pos < bytes.len() && bytes[pos].is_ascii_digit() {
        value = value.saturating_mul(10).saturating_add(i128::from(bytes[pos] - b'0'));
        pos += 1;
    }
    if pos == digits_start {
        false
    } else {
        let signed = if negative { -value } else { value };
        signed < 2
    }
}

fn is_claude_settings_file(path: &str, windows: bool) -> bool {
    let mut segments: Vec<String> = Vec::new();
    let mut current = String::new();
    for value in path.chars() {
        if value == '/' || (windows && value == '\\') {
            if !current.is_empty() {
                segments.push(std::mem::take(&mut current));
            }
        } else {
            current.push(value);
        }
    }
    if !current.is_empty() {
        segments.push(current);
    }
    if segments.len() < 2 {
        return false;
    }
    let parent = segments[segments.len() - 2].as_str();
    let base = segments[segments.len() - 1].as_str();
    parent == ".claude" && (base == "settings.json" || base == "settings.local.json")
}

fn dispatch(request: &Value) -> Option<Value> {
    let record = request.as_object()?;
    let op = record.get("op")?.as_str()?;
    let mut result = Map::new();
    match op {
        "grokRateLimits" => {
            result.insert("value".to_string(), grok_rate_limits(record));
        }
        "grokArgv" => {
            result.insert("value".to_string(), grok_argv(record));
        }
        "grokHome" => {
            let env_value = match record.get("grokHome") {
                Some(Value::Null) | None => None,
                Some(Value::String(text)) => Some(text.as_str()),
                _ => return None,
            };
            let home = record.get("home")?.as_str()?;
            result.insert("value".to_string(), Value::String(grok_home(env_value, home)));
        }
        "pythonCli" => {
            let version = record.get("version")?.as_str()?;
            result.insert("result".to_string(), Value::Bool(is_python_kimi_cli(version)));
        }
        "loginEnv" => {
            let region = record.get("region")?.as_str()?;
            result.insert(
                "value".to_string(),
                if region == "global" {
                    Value::Object(global_kimi_env())
                } else {
                    Value::Object(Map::new())
                },
            );
        }
        "savedRegionEnv" => {
            let matched = match record.get("config") {
                Some(Value::Null) | None => false,
                Some(Value::String(text)) => kimi_config_matches(text),
                _ => return None,
            };
            result.insert(
                "value".to_string(),
                if matched {
                    Value::Object(global_kimi_env())
                } else {
                    Value::Object(Map::new())
                },
            );
        }
        "isClaudeSettingsFile" => {
            let path = record.get("path")?.as_str()?;
            let windows = record.get("windows").and_then(Value::as_bool).unwrap_or(false);
            result.insert("value".to_string(), Value::Bool(is_claude_settings_file(path, windows)));
        }
        "sameLetters" => {
            let left = record.get("left")?.as_str()?;
            let right = record.get("right")?.as_str()?;
            result.insert("value".to_string(), Value::Bool(left.to_lowercase() == right.to_lowercase()));
        }
        "writePath" => {
            let value = record.get("value")?;
            let path = value.as_str().filter(|text| !text.is_empty());
            result.insert("value".to_string(), path.map_or(Value::Null, |t| Value::String(t.to_string())));
        }
        "writableRoots" => {
            let roots = record.get("roots")?.as_array()?;
            let temporary = record.get("temporary")?.as_array()?;
            let mut combined = Vec::with_capacity(roots.len() + temporary.len());
            for item in roots.iter().chain(temporary.iter()) {
                combined.push(Value::String(item.as_str()?.to_string()));
            }
            result.insert("value".to_string(), Value::Array(combined));
        }
        "isWriteTool" => {
            let tool_name = record.get("toolName")?.as_str()?;
            result.insert(
                "value".to_string(),
                Value::Bool(matches!(tool_name, "Write" | "Edit" | "MultiEdit" | "NotebookEdit")),
            );
        }
        "isSettingsFileName" => {
            let base = record.get("base")?.as_str()?;
            result.insert(
                "value".to_string(),
                Value::Bool(base == "settings.json" || base == "settings.local.json"),
            );
        }
        _ => return None,
    }
    Some(Value::Object(result))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_provider_env_helpers_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| {
        let text = unsafe { CStr::from_ptr(input) }.to_str().ok()?;
        let request: Value = serde_json::from_str(text).ok()?;
        let response = dispatch(&request)?;
        CString::new(response.to_string()).ok().map(CString::into_raw)
    });
    caught.ok().flatten().unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handles_grok_kimi_region_and_claude_sandbox_ops() {
        assert_eq!(
            dispatch(&serde_json::json!({ "op": "grokHome", "grokHome": null, "home": "/home/ñ" })).unwrap()["value"],
            "/home/ñ/.grok"
        );
        let argv = dispatch(&serde_json::json!({
            "op": "grokArgv",
            "media": false,
            "generation": false,
            "tools": []
        }))
        .unwrap();
        assert_eq!(argv["value"][1], "--permission-mode");

        assert_eq!(
            dispatch(&serde_json::json!({ "op": "pythonCli", "version": "1.9.0" })).unwrap()["result"],
            true
        );
        assert_eq!(
            dispatch(&serde_json::json!({
                "op": "savedRegionEnv",
                "config": "base_url = \"https://api.kimi.ai/coding/v1\""
            }))
            .unwrap()["value"]["KIMI_CODE_OAUTH_HOST"],
            "https://auth.kimi.ai"
        );
        assert_eq!(
            dispatch(&serde_json::json!({
                "op": "isClaudeSettingsFile",
                "path": "/work/ñ/.claude/settings.local.json",
                "windows": false
            }))
            .unwrap()["value"],
            true
        );
    }
}
