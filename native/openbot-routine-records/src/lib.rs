use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn required_string(request: &Value, field: &str) -> Result<String, String> {
    match request.get(field) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn optional_string(request: &Value, field: &str) -> Result<Option<String>, String> {
    match request.get(field) {
        Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        _ => Err(invalid()),
    }
}

fn cut_units(text: &str, limit: usize) -> &str {
    let mut units = 0;
    for (index, character) in text.char_indices() {
        units += character.len_utf16();
        if units > limit {
            return &text[..index];
        }
    }
    text
}

fn event_run_op(request: &Value) -> Result<Value, String> {
    let id = required_string(request, "id")?;
    let routine_id = required_string(request, "routineId")?;
    let trigger_id = optional_string(request, "triggerId")?;
    let kind = required_string(request, "kind")?;
    let source_present = match request.get("sourcePresent") {
        Some(Value::Bool(flag)) => *flag,
        _ => return Err(invalid()),
    };
    let source = optional_string(request, "source")?;
    let scheduled_for = required_string(request, "scheduledFor")?;
    let routine_name = required_string(request, "routineName")?;
    let instruction = required_string(request, "instruction")?;
    let status = required_string(request, "status")?;
    let error = optional_string(request, "error")?;
    let missed_present = match request.get("missedPresent") {
        Some(Value::Bool(flag)) => *flag,
        _ => return Err(invalid()),
    };
    let missed = match request.get("missed") {
        Some(Value::Null) => None,
        Some(Value::Object(record)) => Some(record.clone()),
        _ => return Err(invalid()),
    };
    let created_at = required_string(request, "createdAt")?;
    let updated_at = required_string(request, "updatedAt")?;
    let error_limit = match request.get("errorLimit") {
        Some(Value::Number(number)) => number.as_u64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    let mut run = Map::new();
    run.insert("id".to_string(), Value::String(id));
    run.insert("routineId".to_string(), Value::String(routine_id));
    run.insert(
        "triggerId".to_string(),
        trigger_id.map_or(Value::Null, Value::String),
    );
    run.insert("kind".to_string(), Value::String(kind));
    if source_present {
        let Some(source_value) = source else {
            return Err(invalid());
        };
        run.insert("source".to_string(), Value::String(source_value));
    }
    run.insert("scheduledFor".to_string(), Value::String(scheduled_for));
    run.insert("routineName".to_string(), Value::String(routine_name));
    run.insert("instruction".to_string(), Value::String(instruction));
    run.insert("status".to_string(), Value::String(status));
    let error_out: Value = match error {
        None => Value::Null,
        Some(text) => Value::String(cut_units(&text, error_limit as usize).to_string()),
    };
    run.insert("error".to_string(), error_out);
    if missed_present {
        let Some(missed_record) = missed else {
            return Err(invalid());
        };
        run.insert("missed".to_string(), Value::Object(missed_record));
    }
    run.insert("createdAt".to_string(), Value::String(created_at));
    run.insert("updatedAt".to_string(), Value::String(updated_at));
    let mut result = Map::new();
    result.insert("run".to_string(), Value::Object(run));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "eventRun" => event_run_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_routine_records_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_routine_records_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
