use serde_json::{Map, Value};
use std::ffi::{CStr, CString, c_char};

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

fn answer(request: *const c_char) -> Option<CString> {
    let request: Value = serde_json::from_slice(unsafe { CStr::from_ptr(request) }.to_bytes()).ok()?;
    let server = read_server(request.as_object()?).ok()?;
    CString::new(server.to_string()).ok()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_mcp_server_store_v1(request: *const c_char) -> *mut c_char {
    if request.is_null() {
        return std::ptr::null_mut();
    }
    let server = std::panic::catch_unwind(|| answer(request)).ok().flatten();
    server.map_or(std::ptr::null_mut(), CString::into_raw)
}
