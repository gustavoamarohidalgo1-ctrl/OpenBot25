use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn as_record(value: &Value) -> Option<&Map<String, Value>> {
    match value {
        Value::Object(record) => Option::Some(record),
        _ => None,
    }
}

fn get_string(record: Option<&Map<String, Value>>, key: &str) -> Option<String> {
    match record.and_then(|record| record.get(key)) {
        Some(Value::String(text)) => Option::Some(text.clone()),
        _ => None,
    }
}

fn get_number(record: Option<&Map<String, Value>>, key: &str) -> Option<Value> {
    match record.and_then(|record| record.get(key)) {
        Some(value @ Value::Number(_)) => Option::Some(value.clone()),
        _ => None,
    }
}

fn null_result() -> Value {
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String("null".to_string()));
    Value::Object(result)
}

fn read_memory_context(request: &Value) -> Result<Value, String> {
    let params_raw = request.get("params").ok_or_else(invalid)?;
    let params = as_record(params_raw);
    let context = params.and_then(|record| record.get("memoryContext")).and_then(as_record);
    let Some(context) = context else { return Ok(null_result()) };
    let Some(Value::Array(memories_raw)) = context.get("memories") else {
        return Ok(null_result());
    };
    let (Some(stored_count), Some(limit)) = (get_number(Option::Some(context), "storedCount"), get_number(Option::Some(context), "limit")) else {
        return Ok(null_result());
    };
    let mut memories: Vec<Value> = Vec::new();
    for entry in memories_raw {
        let Some(record) = entry.as_object() else { continue };
        let (Some(id), Some(text), Some(origin)) = (
            get_string(Option::Some(record), "id"),
            get_string(Option::Some(record), "text"),
            get_string(Option::Some(record), "origin"),
        ) else {
            continue;
        };
        if origin != "automatic" && origin != "manual" {
            continue;
        }
        let mut memory = Map::new();
        memory.insert("id".to_string(), Value::String(id));
        memory.insert("text".to_string(), Value::String(text));
        memory.insert("origin".to_string(), Value::String(origin));
        if let Some(site) = record.get("site").cloned() {
            memory.insert("site".to_string(), site);
        }
        memories.push(Value::Object(memory));
    }
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String("context".to_string()));
    result.insert("memories".to_string(), Value::Array(memories));
    result.insert("storedCount".to_string(), stored_count);
    result.insert("limit".to_string(), limit);
    Ok(Value::Object(result))
}

fn read_section_teammates(request: &Value) -> Result<Value, String> {
    let value_raw = request.get("value").ok_or_else(invalid)?;
    let Some(record) = value_raw.as_object() else { return Ok(null_result()) };
    let (Some(name), Some(Value::Array(members_raw))) = (
        get_string(Option::Some(record), "name"),
        record.get("members"),
    ) else {
        return Ok(null_result());
    };
    let mut members: Vec<Value> = Vec::new();
    for entry in members_raw {
        let Some(member_record) = entry.as_object() else { continue };
        let (Some(id), Some(member_name), Some(title)) = (
            get_string(Option::Some(member_record), "id"),
            get_string(Option::Some(member_record), "name"),
            get_string(Option::Some(member_record), "title"),
        ) else {
            continue;
        };
        let mut member = Map::new();
        member.insert("id".to_string(), Value::String(id));
        member.insert("name".to_string(), Value::String(member_name));
        member.insert("title".to_string(), Value::String(title));
        members.push(Value::Object(member));
    }
    if members.is_empty() {
        return Ok(null_result());
    }
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String("section".to_string()));
    result.insert("name".to_string(), Value::String(name));
    result.insert("members".to_string(), Value::Array(members));
    Ok(Value::Object(result))
}

fn read_instructions_file(request: &Value) -> Result<Value, String> {
    let value_raw = request.get("value").ok_or_else(invalid)?;
    let file_names: Vec<String> = match request.get("fileNames") {
        Some(Value::Array(items)) => {
            let mut values = Vec::with_capacity(items.len());
            for item in items {
                match item.as_str() {
                    Some(text) => values.push(text.to_string()),
                    None => return Err(invalid()),
                }
            }
            values
        }
        _ => return Err(invalid()),
    };
    let Some(record) = value_raw.as_object() else { return Ok(null_result()) };
    let Some(file_name) = get_string(Option::Some(record), "fileName") else {
        return Ok(null_result());
    };
    if !file_names.contains(&file_name) {
        return Ok(null_result());
    }
    let Some(text) = get_string(Option::Some(record), "text") else {
        return Ok(null_result());
    };
    if text.is_empty() {
        return Ok(null_result());
    }
    let truncated = match record.get("truncated") {
        Some(Value::Bool(flag)) => *flag,
        _ => return Ok(null_result()),
    };
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String("file".to_string()));
    result.insert("fileName".to_string(), Value::String(file_name));
    result.insert("text".to_string(), Value::String(text));
    result.insert("truncated".to_string(), Value::Bool(truncated));
    Ok(Value::Object(result))
}

fn carries_turn_context(request: &Value) -> Result<Value, String> {
    let params_raw = request.get("params").ok_or_else(invalid)?;
    let carries = matches!(params_raw, Value::Object(record) if record.contains_key("sectionTeammates"));
    let mut result = Map::new();
    result.insert("carries".to_string(), Value::Bool(carries));
    Ok(Value::Object(result))
}

fn tc_op_set_turn_context(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let resume = flag("resume");
    let mut out = Map::new();
    let style_action = if flag("styleReminderTrue") { "add" } else { "delete" };
    out.insert("styleAction".to_string(), Value::String(style_action.to_string()));
    if flag("hasMemory") {
        out.insert("memoryAction".to_string(), Value::String("upsert".to_string()));
        out.insert("memoryOffAdd".to_string(), Value::Bool(false));
    } else if flag("memoryOffAdd") {
        out.insert("memoryAction".to_string(), Value::String("off".to_string()));
        out.insert("memoryOffAdd".to_string(), Value::Bool(true));
    } else {
        out.insert("memoryAction".to_string(), Value::String("delete".to_string()));
        out.insert("memoryOffAdd".to_string(), Value::Bool(false));
    }
    if flag("savedLoginsPresent") {
        out.insert("savedLoginsAction".to_string(), Value::String("upsert".to_string()));
        let delivered = if resume { "undefined" } else { "false" };
        out.insert("savedLoginsDelivered".to_string(), Value::String(delivered.to_string()));
    } else {
        out.insert("savedLoginsAction".to_string(), Value::String("skip".to_string()));
        out.insert("savedLoginsDelivered".to_string(), Value::String("false".to_string()));
    }
    let context_action = if record.get("agentContext").and_then(Value::as_str).is_some() {
        "upsert"
    } else {
        "skip"
    };
    out.insert("agentContextAction".to_string(), Value::String(context_action.to_string()));
    if flag("instructionsFilePresent") {
        out.insert("instructionsAction".to_string(), Value::String("upsert".to_string()));
        let delivered = if resume { "undefined" } else { "null" };
        out.insert("instructionsDelivered".to_string(), Value::String(delivered.to_string()));
    } else {
        out.insert("instructionsAction".to_string(), Value::String("skip".to_string()));
        out.insert("instructionsDelivered".to_string(), Value::String("null".to_string()));
    }
    if flag("teammatesPresent") {
        out.insert("teammatesAction".to_string(), Value::String("upsert".to_string()));
        let delivered = if resume { "undefined" } else { "null" };
        out.insert("teammatesDelivered".to_string(), Value::String(delivered.to_string()));
    } else {
        out.insert("teammatesAction".to_string(), Value::String("skip".to_string()));
        out.insert("teammatesDelivered".to_string(), Value::String("null".to_string()));
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn tc_op_take_turn_context(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let text = |key: &str| record.get(key).and_then(Value::as_str).map(|value| value.to_string());
    let command = flag("command");
    let mut blocks: Vec<Value> = Vec::new();
    if !command {
        if let Some(stop_note) = text("stopNoteUpdate") {
            blocks.push(Value::String(stop_note));
        }
        if let Some(context) = text("contextUpdate") {
            blocks.push(Value::String(context));
        }
        if let Some(memory) = text("memoryUpdate") {
            blocks.push(Value::String(memory));
        }
        if flag("memoryOff")
            && let Some(off) = text("memoryOffUpdate") {
            blocks.push(Value::String(off));
        }
        if let Some(teammates) = text("teammatesUpdate") {
            blocks.push(Value::String(teammates));
        }
        if let Some(file) = text("instructionsUpdate") {
            blocks.push(Value::String(file));
        }
        if let Some(logins) = text("loginsUpdate") {
            blocks.push(Value::String(logins));
        }
        if flag("styleReminder")
            && let Some(reminder) = text("naturalReminder") {
            blocks.push(Value::String(reminder));
        }
        if flag("compacted")
            && let Some(reminder) = text("compactionReminder") {
            blocks.push(Value::String(reminder));
        }
    }
    let mode = |present_key: &str, command_mode: &str| -> String {
        if !flag(present_key) {
            "keep".to_string()
        } else if command {
            command_mode.to_string()
        } else {
            "current".to_string()
        }
    };
    let mut out = Map::new();
    out.insert("blocks".to_string(), Value::Array(blocks));
    out.insert("consumeStopNote".to_string(), Value::Bool(!command && flag("stopNotePresent")));
    out.insert("memoryMode".to_string(), Value::String(mode("hasMemory", "null")));
    out.insert("teammatesMode".to_string(), Value::String(mode("hasTeammates", "undefined")));
    out.insert("fileMode".to_string(), Value::String(mode("hasFile", "undefined")));
    out.insert("loginsMode".to_string(), Value::String(mode("hasLogins", "undefined")));
    out.insert("contextMode".to_string(), Value::String(mode("hasContext", "undefined")));
    out.insert("clearMemoryOff".to_string(), Value::Bool(!command));
    let outcome = if command {
        "keep"
    } else if flag("compacted") {
        "reminded"
    } else {
        "clearReminded"
    };
    out.insert("compactedOutcome".to_string(), Value::String(outcome.to_string()));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

pub fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "setTurnContext" => tc_op_set_turn_context(&request),
        "takeTurnContext" => tc_op_take_turn_context(&request),
        "readMemoryContext" => read_memory_context(&request),
        "readSectionTeammates" => read_section_teammates(&request),
        "readInstructionsFile" => read_instructions_file(&request),
        "carriesTurnContext" => carries_turn_context(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_turn_context_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_turn_context_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
