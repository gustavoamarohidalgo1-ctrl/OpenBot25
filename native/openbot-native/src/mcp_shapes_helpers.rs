use serde_json::{Map, Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

fn run_params(request: &Value) -> Option<Value> {
    let is_record = request.get("isRecord")?.as_bool()?;
    let has_computer_use = request.get("hasComputerUse")?.as_bool()?;
    let computer_use_is_false = request.get("computerUseIsFalse")?.as_bool()?;
    let agent_id = match request.get("agentId")? {
        Value::Null => None,
        Value::String(text) => Some(text.as_str()),
        _ => return None,
    };
    Some(json!({
        "computerUse": !is_record || !has_computer_use || !computer_use_is_false,
        "agentId": if is_record { agent_id } else { None }
    }))
}

fn run_environment(request: &Value) -> Option<Value> {
    let passthrough = request.get("passthrough")?.as_array()?;
    let pairs = request.get("pairs")?.as_array()?;
    let path_override = match request.get("pathOverride")? {
        Value::Null => None,
        Value::String(text) => Some(text.as_str()),
        _ => return None,
    };
    let mut env = Map::new();
    for entry in passthrough {
        let name = entry.get("name")?.as_str()?;
        match entry.get("value") {
            Some(Value::String(text)) => {
                env.insert(name.to_string(), Value::String(text.clone()));
            }
            Some(Value::Null) | None => {}
            _ => return None,
        }
    }
    for pair in pairs {
        let key = pair.get("key")?.as_str()?;
        let value = pair.get("value")?.as_str()?;
        env.insert(key.to_string(), Value::String(value.to_string()));
    }
    if let Some(path) = path_override {
        env.insert("PATH".to_string(), Value::String(path.to_string()));
    }
    Some(json!({ "env": Value::Object(env) }))
}

fn run_codex_thread_servers(request: &Value) -> Option<Value> {
    let disabled = request.get("disabled")?.as_object()?;
    let servers = request.get("servers")?.as_object()?;
    let mut record = disabled.clone();
    for (name, server) in servers {
        let mut merged = match disabled.get(name) {
            Some(Value::Object(entry)) => entry.clone(),
            _ => Map::new(),
        };
        if let Value::Object(server_record) = server {
            for (key, value) in server_record {
                merged.insert(key.clone(), value.clone());
            }
        }
        merged.insert("enabled".to_string(), Value::Bool(true));
        record.insert(name.clone(), Value::Object(merged));
    }
    Some(json!({ "record": Value::Object(record) }))
}

fn run_filter_configs(request: &Value) -> Option<Value> {
    let mode = request.get("mode")?.as_str()?;
    let computer_use_id = request.get("computerUseId")?.as_str()?;
    let entries = request.get("entries")?.as_array()?;
    let mut kept = Vec::new();
    for entry in entries {
        let enabled = entry.get("enabled")?.as_bool()?;
        let config = entry.get("config")?;
        let keep = match mode {
            "deferred" => enabled && config.get("id")?.as_str()? != computer_use_id,
            "opencode" => enabled && !entry.get("reserved")?.as_bool()?,
            _ => return None,
        };
        if keep {
            kept.push(config.clone());
        }
    }
    Some(json!({ "configs": Value::Array(kept) }))
}

fn run_registration_value(request: &Value) -> Option<Value> {
    let has_command = request
        .get("hasCommand")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let placeholder_command = request.get("placeholderCommand")?.as_str()?;
    let placeholder_url = request.get("placeholderUrl")?.as_str()?;
    let has_own = request
        .get("hasOwn")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let existing = request.get("existing").and_then(Value::as_object);
    let changed_transport = existing.is_some_and(|item| {
        item.get("enabled") == Some(&Value::Bool(false))
            && if has_command {
                item.get("url").and_then(Value::as_str) == Some(placeholder_url)
            } else {
                item.get("command").and_then(Value::as_str) == Some(placeholder_command)
            }
    });
    if has_own && !changed_transport {
        return Some(json!({ "skip": true, "value": null }));
    }
    let mut value = Map::new();
    if let Some(item) = existing {
        for (key, field_value) in item {
            if key != "command" && key != "url" {
                value.insert(key.clone(), field_value.clone());
            }
        }
    }
    if has_command {
        value.insert("command".to_string(), Value::String(placeholder_command.to_string()));
    } else {
        value.insert("url".to_string(), Value::String(placeholder_url.to_string()));
    }
    value.insert("enabled".to_string(), Value::Bool(false));
    Some(json!({ "skip": false, "value": Value::Object(value) }))
}

fn handle(request: &Value) -> Option<Value> {
    match request.get("op")?.as_str()? {
        "params" => run_params(request),
        "environment" => run_environment(request),
        "codexThreadServers" => run_codex_thread_servers(request),
        "filterConfigs" => run_filter_configs(request),
        "registrationValue" => run_registration_value(request),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_mcp_shapes_helpers_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let raw = unsafe { CStr::from_ptr(input) }.to_bytes();
        let request: Value = serde_json::from_slice(raw).ok()?;
        let response = handle(&request)?;
        CString::new(serde_json::to_vec(&response).ok()?).ok()
    })
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_params_and_environment() {
        let params = handle(&json!({
            "op": "params",
            "isRecord": true,
            "hasComputerUse": true,
            "computerUseIsFalse": true,
            "agentId": "a1"
        }))
        .unwrap();
        assert_eq!(params, json!({ "computerUse": false, "agentId": "a1" }));

        let env = handle(&json!({
            "op": "environment",
            "passthrough": [{ "name": "HOME", "value": "/tmp" }, { "name": "EMPTY", "value": null }],
            "pairs": [{ "key": "API_KEY", "value": "x" }],
            "pathOverride": "/usr/bin"
        }))
        .unwrap();
        assert_eq!(env["env"], json!({ "HOME": "/tmp", "API_KEY": "x", "PATH": "/usr/bin" }));
    }

    #[test]
    fn merges_codex_thread_servers_and_filters_configs() {
        let merged = handle(&json!({
            "op": "codexThreadServers",
            "disabled": { "s1": { "enabled": false, "tools": { "a": true } } },
            "servers": { "s1": { "command": "npx" } }
        }))
        .unwrap();
        assert_eq!(merged["record"]["s1"]["command"], "npx");
        assert_eq!(merged["record"]["s1"]["tools"]["a"], true);

        let filtered = handle(&json!({
            "op": "filterConfigs",
            "mode": "deferred",
            "computerUseId": "cu",
            "entries": [
                { "enabled": true, "config": { "id": "cu" } },
                { "enabled": true, "config": { "id": "github" } }
            ]
        }))
        .unwrap();
        assert_eq!(filtered["configs"], json!([{ "id": "github" }]));
    }

    #[test]
    fn computes_registration_value_with_transport_switch() {
        let reg = handle(&json!({
            "op": "registrationValue",
            "hasCommand": true,
            "placeholderCommand": "placeholder-cmd",
            "placeholderUrl": "https://placeholder",
            "hasOwn": true,
            "existing": { "enabled": false, "url": "https://placeholder", "extra": 1 }
        }))
        .unwrap();
        assert_eq!(reg["skip"], false);
        assert_eq!(reg["value"], json!({ "command": "placeholder-cmd", "enabled": false, "extra": 1 }));
    }
}
