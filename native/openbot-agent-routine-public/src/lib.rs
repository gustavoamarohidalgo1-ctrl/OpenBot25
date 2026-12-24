use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn record_of<'a>(request: &'a Value, key: &str) -> Result<&'a Map<String, Value>, String> {
    request
        .get(key)
        .and_then(Value::as_object)
        .ok_or_else(invalid)
}

fn without_fields(record: &Map<String, Value>, dropped: &[&str]) -> Map<String, Value> {
    let mut out = Map::new();
    for (key, value) in record {
        if !dropped.contains(&key.as_str()) {
            out.insert(key.clone(), value.clone());
        }
    }
    out
}

fn set_field(record: &mut Map<String, Value>, key: &str, value: Value) {
    record.insert(key.to_string(), value);
}

fn copy_field(record: &mut Map<String, Value>, source: &Map<String, Value>, key: &str) {
    if let Some(value) = source.get(key) {
        set_field(record, key, value.clone());
    }
}

fn to_routine(owned: &Map<String, Value>) -> Result<Value, String> {
    let owner_id = owned.get("ownerId").ok_or_else(invalid)?.clone();
    let mut out = without_fields(owned, &["ownerId"]);
    set_field(&mut out, "agentId", owner_id);
    Ok(Value::Object(out))
}

fn to_run(owned: &Map<String, Value>) -> Result<Value, String> {
    let owner_id = owned.get("ownerId").ok_or_else(invalid)?.clone();
    let handle_id = owned.get("handleId").cloned().unwrap_or(Value::Null);
    let mut out = without_fields(owned, &["ownerId", "handleId"]);
    set_field(&mut out, "agentId", owner_id);
    set_field(&mut out, "deliveryId", handle_id);
    Ok(Value::Object(out))
}

fn run_source(request: &Value) -> Result<Value, String> {
    let routine = record_of(request, "routine")?;
    let id = routine.get("id").ok_or_else(invalid)?.clone();
    let owner_id = routine.get("agentId").ok_or_else(invalid)?.clone();
    let name = routine.get("name").ok_or_else(invalid)?.clone();
    let instruction = routine.get("instruction").ok_or_else(invalid)?.clone();
    let mut out = Map::new();
    set_field(&mut out, "id", id);
    set_field(&mut out, "ownerId", owner_id);
    set_field(&mut out, "name", name);
    set_field(&mut out, "instruction", instruction);
    Ok(Value::Object(out))
}

fn present(record: &Map<String, Value>, key: &str) -> bool {
    matches!(record.get(key), Some(Value::String(_)) | Some(Value::Bool(_)) | Some(Value::Object(_)))
}

fn duplicate_input(request: &Value) -> Result<Value, String> {
    let routine = record_of(request, "routine")?;
    let target_agent_id = request
        .get("targetAgentId")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?
        .to_string();
    let trigger = routine
        .get("trigger")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let schedule = trigger.get("schedule").ok_or_else(invalid)?.clone();
    let mut out = Map::new();
    set_field(&mut out, "agentId", Value::String(target_agent_id));
    copy_field(&mut out, routine, "name");
    copy_field(&mut out, routine, "instruction");
    copy_field(&mut out, routine, "active");
    copy_field(&mut out, routine, "timezone");
    set_field(&mut out, "schedule", schedule);
    for key in ["limitPolicy", "missedPolicy", "runIn", "checkScript"] {
        if present(routine, key) {
            copy_field(&mut out, routine, key);
        }
    }
    Ok(Value::Object(out))
}

fn skip_missed_decision(request: &Value) -> Result<Value, String> {
    let input = record_of(request, "input")?;
    let now_ms = input.get("nowMs").and_then(Value::as_i64).ok_or_else(invalid)?;
    let due_ms = input.get("dueMs").and_then(Value::as_i64).ok_or_else(invalid)?;
    let held = flag_of(input, "held");
    let held_since = input.get("heldSinceMs").and_then(Value::as_i64);
    let held_until = input.get("heldUntilMs").and_then(Value::as_i64);
    let mut out = Map::new();
    if held
        && held_since.is_some_and(|since| due_ms >= since)
        && held_until.is_some_and(|until| due_ms <= until)
    {
        set_field(&mut out, "action", Value::String("skip-held".to_string()));
        return Ok(Value::Object(out));
    }
    let kind = input.get("scheduleKind").and_then(Value::as_str).unwrap_or("");
    if kind == "once" {
        let action = if due_ms <= now_ms { "settle-once" } else { "skip" };
        set_field(&mut out, "action", Value::String(action.to_string()));
        return Ok(Value::Object(out));
    }
    if due_ms > now_ms {
        set_field(&mut out, "action", Value::String("advance".to_string()));
        set_field(
            &mut out,
            "at",
            input.get("nextIso").cloned().unwrap_or(Value::Null),
        );
        return Ok(Value::Object(out));
    }
    let first_ms = input.get("firstMs").and_then(Value::as_i64).unwrap_or(due_ms);
    if first_ms > now_ms {
        set_field(&mut out, "action", Value::String("advance-first".to_string()));
        set_field(&mut out, "firstMs", Value::from(first_ms));
        return Ok(Value::Object(out));
    }
    let policy = input.get("policy").and_then(Value::as_str).unwrap_or("");
    let missed_count = input.get("missedCount").and_then(Value::as_i64).unwrap_or(0);
    let previous_ms = input.get("missedPreviousMs").and_then(Value::as_i64);
    let last_ms = input.get("missedLastMs").and_then(Value::as_i64).unwrap_or(first_ms);
    if policy == "run-once" {
        let Some(previous) = previous_ms else {
            set_field(&mut out, "action", Value::String("skip".to_string()));
            return Ok(Value::Object(out));
        };
        let truncated = flag_of(input, "missedTruncated");
        let count = if truncated { missed_count } else { missed_count - 1 };
        set_field(&mut out, "action", Value::String("record-missed".to_string()));
        set_field(&mut out, "firstMs", Value::from(first_ms));
        set_field(&mut out, "untilMs", Value::from(previous));
        set_field(&mut out, "count", Value::from(count));
        set_field(&mut out, "nextMs", Value::from(last_ms));
        return Ok(Value::Object(out));
    }
    set_field(&mut out, "action", Value::String("record-missed".to_string()));
    set_field(&mut out, "firstMs", Value::from(first_ms));
    set_field(&mut out, "untilMs", Value::from(last_ms));
    set_field(&mut out, "count", Value::from(missed_count));
    match input.get("missedNextMs").and_then(Value::as_i64) {
        Some(next) => set_field(&mut out, "nextMs", Value::from(next)),
        None => set_field(&mut out, "nextMs", Value::Null),
    }
    Ok(Value::Object(out))
}

fn settle_once_decision(request: &Value) -> Result<Value, String> {
    let input = record_of(request, "input")?;
    let action = if flag_of(input, "hasLatestScheduledRun") {
        "complete"
    } else if input.get("policy").and_then(Value::as_str) == Some("run-once") {
        "nothing"
    } else {
        "record-once"
    };
    let mut out = Map::new();
    set_field(&mut out, "action", Value::String(action.to_string()));
    Ok(Value::Object(out))
}

fn flag_of(record: &Map<String, Value>, key: &str) -> bool {
    record.get(key).and_then(Value::as_bool) == Some(true)
}

fn due_entries(request: &Value) -> Result<Value, String> {
    let input = record_of(request, "input")?;
    let entries = input
        .get("entries")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut out: Vec<Value> = Vec::new();
    for entry in entries {
        let record = entry.as_object().ok_or_else(invalid)?;
        let routine = record
            .get("routine")
            .and_then(Value::as_object)
            .ok_or_else(invalid)?;
        let mapped_routine = to_routine(routine)?;
        let mut mapped = Map::new();
        set_field(&mut mapped, "routine", mapped_routine);
        set_field(&mut mapped, "triggerId", record.get("triggerId").cloned().unwrap_or(Value::Null));
        set_field(&mut mapped, "nextRunAt", record.get("nextRunAt").cloned().unwrap_or(Value::Null));
        set_field(&mut mapped, "schedule", record.get("schedule").cloned().unwrap_or(Value::Null));
        out.push(Value::Object(mapped));
    }
    Ok(Value::Array(out))
}

fn to_runs(request: &Value) -> Result<Value, String> {
    let input = record_of(request, "input")?;
    let runs = input
        .get("runs")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut out: Vec<Value> = Vec::new();
    for run in runs {
        let record = run.as_object().ok_or_else(invalid)?;
        out.push(to_run(record)?);
    }
    Ok(Value::Array(out))
}

fn skip_occurrence_input(request: &Value) -> Result<Value, String> {
    let routine = record_of(request, "routine")?;
    let agent_id = routine.get("agentId").ok_or_else(invalid)?.clone();
    let mut out = without_fields(routine, &["agentId"]);
    set_field(&mut out, "ownerId", agent_id);
    Ok(Value::Object(out))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "agentRoutinePublicAll" => {
            let field = request.get("field").and_then(Value::as_str).ok_or_else(invalid)?;
            match field {
                "toRoutine" => value_result(to_routine(record_of(&request, "input")?)?),
                "toRun" => value_result(to_run(record_of(&request, "input")?)?),
                "runSource" => {
                    let input = request.get("input").ok_or_else(invalid)?;
                    value_result(run_source(input)?)
                }
                "duplicateInput" => {
                    let input = request.get("input").ok_or_else(invalid)?;
                    value_result(duplicate_input(input)?)
                }
                "skipMissed" => value_result(skip_missed_decision(&request)?),
                "dueAll" => value_result(due_entries(&request)?),
                "toRuns" => value_result(to_runs(&request)?),
                "skipOccurrenceInput" => {
                    let input = request.get("input").ok_or_else(invalid)?;
                    value_result(skip_occurrence_input(input)?)
                }
                "settleOnce" => value_result(settle_once_decision(&request)?),
                _ => Err(invalid()),
            }
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_agent_routine_public_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_agent_routine_public_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
