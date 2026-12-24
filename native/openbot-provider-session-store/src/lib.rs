use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn object_or_null_result(value: Option<Map<String, Value>>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value.map_or(Value::Null, Value::Object));
    Ok(Value::Object(result))
}

fn req_string(record: &Map<String, Value>, key: &str) -> Result<String, String> {
    match record.get(key) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn opt_string(record: &Map<String, Value>, key: &str) -> Result<Value, String> {
    match record.get(key) {
        Some(Value::Null) => Ok(Value::Null),
        Some(Value::String(text)) => Ok(Value::String(text.clone())),
        _ => Err(invalid()),
    }
}

fn string_list(value: &Value, key: &str) -> Result<Vec<String>, String> {
    let items = value
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut out = Vec::new();
    for item in items {
        match item {
            Value::String(text) => out.push(text.clone()),
            _ => return Err(invalid()),
        }
    }
    Ok(out)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "decodeSessionRow" => {
            let providers = string_list(&request, "providers")?;
            let Some(record) = request.get("record").and_then(Value::as_object) else {
                return object_or_null_result(None);
            };
            let provider = req_string(record, "provider")?;
            let state = req_string(record, "state")?;
            if !providers.iter().any(|allowed| allowed == &provider) {
                return Err(invalid());
            }
            if !matches!(state.as_str(), "active" | "inactive" | "failed") {
                return Err(invalid());
            }
            let mut out = Map::new();
            out.insert("id".to_string(), Value::String(req_string(record, "id")?));
            out.insert("thread_id".to_string(), Value::String(req_string(record, "thread_id")?));
            out.insert("provider".to_string(), Value::String(provider));
            out.insert(
                "external_session_id".to_string(),
                Value::String(req_string(record, "external_session_id")?),
            );
            out.insert("model".to_string(), Value::String(req_string(record, "model")?));
            out.insert("effort".to_string(), Value::String(req_string(record, "effort")?));
            out.insert("state".to_string(), Value::String(state));
            out.insert("created_at".to_string(), Value::String(req_string(record, "created_at")?));
            out.insert("updated_at".to_string(), Value::String(req_string(record, "updated_at")?));
            out.insert("resume_cursor".to_string(), opt_string(record, "resume_cursor")?);
            object_or_null_result(Some(out))
        }
        "toProviderSession" => {
            let row = request.get("row").and_then(Value::as_object).ok_or_else(invalid)?;
            let mut out = Map::new();
            out.insert("id".to_string(), Value::String(req_string(row, "id")?));
            out.insert("threadId".to_string(), Value::String(req_string(row, "thread_id")?));
            out.insert("provider".to_string(), Value::String(req_string(row, "provider")?));
            out.insert(
                "externalSessionId".to_string(),
                Value::String(req_string(row, "external_session_id")?),
            );
            out.insert("model".to_string(), Value::String(req_string(row, "model")?));
            out.insert("effort".to_string(), Value::String(req_string(row, "effort")?));
            out.insert("state".to_string(), Value::String(req_string(row, "state")?));
            out.insert("createdAt".to_string(), Value::String(req_string(row, "created_at")?));
            out.insert("updatedAt".to_string(), Value::String(req_string(row, "updated_at")?));
            out.insert("resumeCursor".to_string(), opt_string(row, "resume_cursor")?);
            object_or_null_result(Some(out))
        }
        "prepareBind" => {
            let providers = string_list(&request, "providers")?;
            let thread_id = field_str(&request, "threadId").ok_or_else(invalid)?;
            let provider = field_str(&request, "provider").ok_or_else(invalid)?;
            let external_session_id = field_str(&request, "externalSessionId").ok_or_else(invalid)?;
            let model = field_str(&request, "model").ok_or_else(invalid)?;
            let effort = field_str(&request, "effort").ok_or_else(invalid)?;
            let now = field_str(&request, "now").ok_or_else(invalid)?;
            let id = field_str(&request, "id").ok_or_else(invalid)?;
            let event_id = field_str(&request, "eventId").ok_or_else(invalid)?;
            if !providers.iter().any(|allowed| allowed == provider) {
                return Err(invalid());
            }
            let resume_cursor = match request.get("resumeCursor") {
                Some(Value::String(text)) => text.clone(),
                _ => external_session_id.to_string(),
            };
            let mut session = Map::new();
            session.insert("id".to_string(), Value::String(id.to_string()));
            session.insert("threadId".to_string(), Value::String(thread_id.to_string()));
            session.insert("provider".to_string(), Value::String(provider.to_string()));
            session.insert(
                "externalSessionId".to_string(),
                Value::String(external_session_id.to_string()),
            );
            session.insert("model".to_string(), Value::String(model.to_string()));
            session.insert("effort".to_string(), Value::String(effort.to_string()));
            session.insert("state".to_string(), Value::String("active".to_string()));
            session.insert("createdAt".to_string(), Value::String(now.to_string()));
            session.insert("updatedAt".to_string(), Value::String(now.to_string()));
            session.insert("resumeCursor".to_string(), Value::String(resume_cursor));
            let mut result = Map::new();
            result.insert("session".to_string(), Value::Object(session));
            result.insert(
                "commandId".to_string(),
                Value::String(format!(
                    "provider-session:bind:{thread_id}:{provider}:{external_session_id}"
                )),
            );
            result.insert("eventId".to_string(), Value::String(event_id.to_string()));
            result.insert("now".to_string(), Value::String(now.to_string()));
            Ok(Value::Object(result))
        }
        "columnStrings" => {
            let rows = request
                .get("rows")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let key = field_str(&request, "key").ok_or_else(invalid)?;
            let mut out = Vec::new();
            for row in rows {
                let record = row.as_object().ok_or_else(invalid)?;
                out.push(Value::String(req_string(record, key)?));
            }
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Array(out));
            Ok(Value::Object(result))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_provider_session_store_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_provider_session_store_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }.to_str().map_err(|_| invalid())?;
        let value: Value = serde_json::from_str(text).map_err(|_| invalid())?;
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
