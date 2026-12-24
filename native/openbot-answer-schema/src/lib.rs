use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn typed_schema(type_name: &str) -> Value {
    let mut out = Map::new();
    out.insert("type".to_string(), Value::String(type_name.to_string()));
    Value::Object(out)
}

fn answer_schema(field_type: &str, labels: &[String]) -> Value {
    match field_type {
        "text" => typed_schema("string"),
        "number" => typed_schema("number"),
        "integer" => typed_schema("integer"),
        "yes/no" => typed_schema("boolean"),
        "list" => {
            let mut out = Map::new();
            out.insert("type".to_string(), Value::String("array".to_string()));
            out.insert("items".to_string(), typed_schema("string"));
            Value::Object(out)
        }
        "choice" => {
            let mut out = Map::new();
            out.insert("type".to_string(), Value::String("string".to_string()));
            out.insert(
                "enum".to_string(),
                Value::Array(labels.iter().map(|label| Value::String(label.clone())).collect::<Vec<Value>>()),
            );
            Value::Object(out)
        }
        _ => Value::Null,
    }
}

fn unwrapped_answer(field_names: &[String], record: &Map<String, Value>) -> Value {
    let wrapped = record.get("answer");
    let only_answer = record.len() == 1 && wrapped.is_some_and(Value::is_object);
    if !only_answer {
        return Value::Object(record.clone());
    }
    if field_names.iter().any(|name| name == "answer") {
        return Value::Object(record.clone());
    }
    wrapped.cloned().unwrap_or(Value::Null)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "answerValueSchemaAll" => {
            let field_type = request
                .get("fieldType")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let labels_value = request
                .get("labels")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut labels: Vec<String> = Vec::new();
            for item in labels_value {
                let Some(text) = item.as_str() else {
                    return Err("invalidRequest".to_string());
                };
                labels.push(text.to_string());
            }
            value_result(answer_schema(field_type, &labels))
        }
        "unwrappedAnswerAll" => {
            let names_value = request
                .get("fieldNames")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut field_names: Vec<String> = Vec::new();
            for item in names_value {
                let Some(text) = item.as_str() else {
                    return Err("invalidRequest".to_string());
                };
                field_names.push(text.to_string());
            }
            let record = request
                .get("record")
                .and_then(Value::as_object)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(unwrapped_answer(&field_names, record))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_answer_schema_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_answer_schema_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
