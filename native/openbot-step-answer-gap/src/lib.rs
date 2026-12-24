use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn run_answer_spec(has_run_node: bool, same_kind: bool, spec_present: bool, field_names: &[String]) -> Value {
    let mut out = Map::new();
    let keep_node = !has_run_node || !same_kind;
    out.insert("keepNode".to_string(), Value::Bool(keep_node));
    out.insert(
        "fieldNames".to_string(),
        Value::Array(
            field_names
                .iter()
                .map(|name| Value::String(name.clone()))
                .collect::<Vec<Value>>(),
        ),
    );
    out.insert("includeSpec".to_string(), Value::Bool(spec_present));
    Value::Object(out)
}

fn run_input_problems(fields_empty: bool, record_present: bool, fields_joined: &str, problems: &[Value]) -> Value {
    if fields_empty {
        return Value::Array(Vec::new());
    }
    if !record_present {
        let mut problem = Map::new();
        problem.insert("name".to_string(), Value::String(fields_joined.to_string()));
        problem.insert("problem".to_string(), Value::String("json".to_string()));
        return Value::Array(vec![Value::Object(problem)]);
    }
    Value::Array(problems.to_vec())
}

fn dedupe(names: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for name in names {
        if !out.iter().any(|entry| entry == name) {
            out.push(name.clone());
        }
    }
    out
}

fn gap_decision(problem_names: &[String], used: &[String], per_name: &[Value]) -> Result<Value, String> {
    let problems = dedupe(problem_names);
    if !problems.is_empty() {
        let mut out = Map::new();
        out.insert("kind".to_string(), Value::String("setup".to_string()));
        out.insert("names".to_string(), Value::String(problems.join(", ")));
        return Ok(Value::Object(out));
    }
    if used.is_empty() {
        return Ok(Value::Null);
    }
    let mut lost: Vec<String> = Vec::new();
    for entry in per_name {
        let Some(record) = entry.as_object() else {
            return Err("invalidRequest".to_string());
        };
        let name = record
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?;
        let has_giving = record.get("hasGiving").and_then(Value::as_bool).unwrap_or(false);
        let any_required = record.get("anyRequired").and_then(Value::as_bool).unwrap_or(false);
        let all_ended = record.get("allEnded").and_then(Value::as_bool).unwrap_or(false);
        if has_giving && any_required && all_ended {
            lost.push(name.to_string());
        }
    }
    if lost.is_empty() {
        return Ok(Value::Null);
    }
    let mut out = Map::new();
    out.insert("kind".to_string(), Value::String("source".to_string()));
    out.insert("names".to_string(), Value::String(lost.join(", ")));
    Ok(Value::Object(out))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "stepAnswerGapDecisionOp" => {
            let collect = |key: &str| -> Result<Vec<String>, String> {
                let items = request
                    .get(key)
                    .and_then(Value::as_array)
                    .ok_or_else(|| "invalidRequest".to_string())?;
                let mut out: Vec<String> = Vec::new();
                for item in items {
                    let Some(text) = item.as_str() else {
                        return Err("invalidRequest".to_string());
                    };
                    out.push(text.to_string());
                }
                Ok(out)
            };
            let problem_names = collect("problemNames")?;
            let used = collect("used")?;
            let per_name = request
                .get("perName")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(gap_decision(&problem_names, &used, per_name)?)
        }
        "dedupeNames" => {
            let names = request
                .get("names")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut collected: Vec<String> = Vec::new();
            for item in names {
                let Some(text) = item.as_str() else {
                    return Err("invalidRequest".to_string());
                };
                collected.push(text.to_string());
            }
            let unique = dedupe(&collected);
            value_result(Value::Array(
                unique.into_iter().map(Value::String).collect::<Vec<Value>>(),
            ))
        }
        "joinNames" => {
            let names = request
                .get("names")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut collected: Vec<String> = Vec::new();
            for item in names {
                let Some(text) = item.as_str() else {
                    return Err("invalidRequest".to_string());
                };
                collected.push(text.to_string());
            }
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(collected.join(", ")));
            Ok(Value::Object(result))
        }
        "runInputProblemsDecisionOp" => {
            let fields_empty = request.get("fieldsEmpty").and_then(Value::as_bool).unwrap_or(false);
            let record_present = request.get("recordPresent").and_then(Value::as_bool).unwrap_or(false);
            let fields_joined = request
                .get("fieldsJoined")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let problems = request
                .get("problems")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(run_input_problems(fields_empty, record_present, fields_joined, problems))
        }
        "withRunAnswerSpecDecisionOp" => {
            let has_run_node = request.get("hasRunNode").and_then(Value::as_bool).unwrap_or(false);
            let same_kind = request.get("sameKind").and_then(Value::as_bool).unwrap_or(false);
            let spec_present = request.get("specPresent").and_then(Value::as_bool).unwrap_or(false);
            let names_value = request
                .get("nodeFieldNames")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut field_names: Vec<String> = Vec::new();
            for item in names_value {
                let Some(text) = item.as_str() else {
                    return Err("invalidRequest".to_string());
                };
                field_names.push(text.to_string());
            }
            value_result(run_answer_spec(has_run_node, same_kind, spec_present, &field_names))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_step_answer_gap_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_step_answer_gap_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
