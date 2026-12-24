use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};







fn string_field(record: &Map<String, Value>, key: &str) -> Result<String, String> {
    match record.get(key) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err("invalidRequest".to_string()),
    }
}

fn bool_field(record: &Map<String, Value>, key: &str) -> Result<bool, String> {
    match record.get(key) {
        Some(Value::Bool(value)) => Ok(*value),
        _ => Err("invalidRequest".to_string()),
    }
}

fn list_ok(record: &Map<String, Value>, key: &str) -> Result<bool, String> {
    let object = record
        .get(key)
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    bool_field(object, "ok")
}

fn string_values(record: &Map<String, Value>, key: &str) -> Result<Vec<Value>, String> {
    let object = record
        .get(key)
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let items = object
        .get("values")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    Ok(items.clone())
}

fn read_server(record: &Map<String, Value>) -> Result<Value, String> {
    let lists = record
        .get("lists")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let fits = record
        .get("fits")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut unreadable: Vec<String> = Vec::new();
    for key in ["args", "env", "envPassthrough", "headers"] {
        if !list_ok(lists, key)? {
            let column = match key {
                "args" => "args_json",
                "env" => "env_json",
                "envPassthrough" => "env_passthrough_json",
                _ => "headers_json",
            };
            unreadable.push(column.to_string());
        }
    }
    let command = string_field(record, "command")?;
    let working_directory = string_field(record, "workingDirectory")?;
    let url = string_field(record, "url")?;
    let fit_command = bool_field(fits, "command")?;
    let fit_working = bool_field(fits, "workingDirectory")?;
    let fit_url = bool_field(fits, "url")?;
    let fit_args = bool_field(fits, "args")?;
    let fit_env = bool_field(fits, "env")?;
    let fit_passthrough = bool_field(fits, "envPassthrough")?;
    let fit_headers = bool_field(fits, "headers")?;
    if !fit_command {
        unreadable.push("command".to_string());
    }
    if !fit_working {
        unreadable.push("working_directory".to_string());
    }
    if !fit_url {
        unreadable.push("url".to_string());
    }
    if !fit_args {
        unreadable.push("args_json".to_string());
    }
    if !fit_env {
        unreadable.push("env_json".to_string());
    }
    if !fit_passthrough {
        unreadable.push("env_passthrough_json".to_string());
    }
    if !fit_headers {
        unreadable.push("headers_json".to_string());
    }
    let enabled = record.get("enabledRaw").and_then(Value::as_f64) == Some(1.0) && unreadable.is_empty();
    let mut config = Map::new();
    config.insert("id".to_string(), Value::String(string_field(record, "id")?));
    config.insert("name".to_string(), Value::String(string_field(record, "name")?));
    config.insert(
        "transport".to_string(),
        Value::String(string_field(record, "transport")?),
    );
    config.insert("enabled".to_string(), Value::Bool(enabled));
    config.insert(
        "command".to_string(),
        Value::String(if fit_command { command } else { String::new() }),
    );
    config.insert(
        "args".to_string(),
        Value::Array(if fit_args {
            string_values(lists, "args")?
        } else {
            Vec::new()
        }),
    );
    config.insert(
        "env".to_string(),
        Value::Array(if fit_env {
            string_values(lists, "env")?
        } else {
            Vec::new()
        }),
    );
    config.insert(
        "envPassthrough".to_string(),
        Value::Array(if fit_passthrough {
            string_values(lists, "envPassthrough")?
        } else {
            Vec::new()
        }),
    );
    config.insert(
        "workingDirectory".to_string(),
        Value::String(if fit_working {
            working_directory
        } else {
            String::new()
        }),
    );
    config.insert(
        "url".to_string(),
        Value::String(if fit_url { url } else { String::new() }),
    );
    config.insert(
        "headers".to_string(),
        Value::Array(if fit_headers {
            string_values(lists, "headers")?
        } else {
            Vec::new()
        }),
    );
    let mut out = Map::new();
    out.insert("config".to_string(), Value::Object(config));
    out.insert(
        "unreadable".to_string(),
        Value::Array(unreadable.into_iter().map(Value::String).collect()),
    );
    Ok(Value::Object(out))
}

fn catalog_row(record: &Map<String, Value>) -> Result<Value, String> {
    let row = record
        .get("row")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let name = string_field(record, "name")?;
    let expected = record
        .get("args")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let matches = row.get("name") == Some(&Value::String(name))
        && row.get("transport") == Some(&Value::String("stdio".to_string()))
        && row.get("command") == Some(&Value::String("npx".to_string()))
        && string_list_matches(row.get("args_json"), expected);
    let mut out = Map::new();
    out.insert("matches".to_string(), Value::Bool(matches));
    Ok(Value::Object(out))
}

fn string_list_matches(value: Option<&Value>, expected: &[Value]) -> bool {
    let Some(Value::String(text)) = value else {
        return false;
    };
    let Ok(parsed) = serde_json::from_str::<Value>(text) else {
        return false;
    };
    let Some(items) = parsed.as_array() else {
        return false;
    };
    items.len() == expected.len()
        && items
            .iter()
            .zip(expected.iter())
            .all(|(item, expected_item)| item == expected_item)
}

fn ms_op_is_string_list(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let text_list = |key: &str| -> Vec<String> {
        record
            .get(key)
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect())
            .unwrap_or_default()
    };
    let items = text_list("items");
    let expected = text_list("expected");
    let matched = flag("isStringValue")
        && flag("parseOk")
        && record.get("items") == Some(&Value::Array(items.iter().cloned().map(Value::String).collect()))
        && items.len() == expected.len()
        && items.iter().zip(expected.iter()).all(|(item, want)| item == want);
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(matched));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    match record.get("op").and_then(Value::as_str) {
        Some("isStringList") => ms_op_is_string_list(&request),
        Some("readServer") => read_server(record),
        Some("catalogNpxRow") => catalog_row(record),
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_mcp_server_store_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_mcp_server_store_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
