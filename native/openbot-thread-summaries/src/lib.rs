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

fn bad_column(column: &str) -> Value {
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String("badColumn".to_string()));
    result.insert("column".to_string(), Value::String(column.to_string()));
    Value::Object(result)
}

fn row_string(row: &Map<String, Value>, field: &str) -> Option<String> {
    match row.get(field) {
        Some(Value::String(text)) => Some(text.clone()),
        _ => None,
    }
}

fn decode_summary_op(request: &Value) -> Result<Value, String> {
    let row = match request.get("row") {
        Some(Value::Object(record)) => record,
        _ => return Err(invalid()),
    };
    let Some(summary_id) = row_string(row, "summary_id") else {
        return Ok(bad_column("summary_id"));
    };
    let Some(thread_id) = row_string(row, "thread_id") else {
        return Ok(bad_column("thread_id"));
    };
    let through: Option<String> = match row.get("through_message_id") {
        Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        _ => return Ok(bad_column("through_message_id")),
    };
    let Some(summary_text) = row_string(row, "summary_text") else {
        return Ok(bad_column("summary_text"));
    };
    let tokens: Value = match row.get("estimated_tokens") {
        Some(value @ Value::Number(_)) => value.clone(),
        _ => return Ok(bad_column("estimated_tokens")),
    };
    let Some(created_at) = row_string(row, "created_at") else {
        return Ok(bad_column("created_at"));
    };
    let mut record = Map::new();
    record.insert("summary_id".to_string(), Value::String(summary_id));
    record.insert("thread_id".to_string(), Value::String(thread_id));
    record.insert(
        "through_message_id".to_string(),
        through.map_or(Value::Null, Value::String),
    );
    record.insert("summary_text".to_string(), Value::String(summary_text));
    record.insert("estimated_tokens".to_string(), tokens);
    record.insert("created_at".to_string(), Value::String(created_at));
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String("record".to_string()));
    result.insert("record".to_string(), Value::Object(record));
    Ok(Value::Object(result))
}

fn prepare_summary_op(request: &Value) -> Result<Value, String> {
    let thread_id = required_string(request, "threadId")?;
    let through = optional_string(request, "throughMessageId")?;
    let text = required_string(request, "text")?;
    let tokens = match request.get("estimatedTokens") {
        Some(Value::Number(number)) => number.clone(),
        _ => return Err(invalid()),
    };
    let id = required_string(request, "id")?;
    let created_at = required_string(request, "createdAt")?;
    let event_id = required_string(request, "eventId")?;
    let mut summary = Map::new();
    summary.insert("id".to_string(), Value::String(id.clone()));
    summary.insert("threadId".to_string(), Value::String(thread_id));
    summary.insert(
        "throughMessageId".to_string(),
        through.map_or(Value::Null, Value::String),
    );
    summary.insert("text".to_string(), Value::String(text));
    summary.insert("estimatedTokens".to_string(), Value::Number(tokens));
    summary.insert("createdAt".to_string(), Value::String(created_at));
    let mut result = Map::new();
    result.insert("summary".to_string(), Value::Object(summary));
    result.insert(
        "commandId".to_string(),
        Value::String(format!("thread-summary:{id}")),
    );
    result.insert("eventId".to_string(), Value::String(event_id));
    Ok(Value::Object(result))
}

fn shape_row(row: &Map<String, Value>) -> Value {
    let fields = [
        "summary_id",
        "thread_id",
        "through_message_id",
        "summary_text",
        "estimated_tokens",
        "created_at",
    ];
    let mut shaped = Map::new();
    for field in fields {
        shaped.insert(
            field.to_string(),
            row.get(field).cloned().unwrap_or(Value::Null),
        );
    }
    Value::Object(shaped)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "decodeSummary" => {
            let row = match request.get("row") {
                Some(Value::Object(record)) => record.clone(),
                _ => return Err(invalid()),
            };
            let mut inner = Map::new();
            inner.insert("row".to_string(), shape_row(&row));
            decode_summary_op(&Value::Object(inner))
        }
        "prepareSummary" => prepare_summary_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_thread_summaries_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_thread_summaries_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
