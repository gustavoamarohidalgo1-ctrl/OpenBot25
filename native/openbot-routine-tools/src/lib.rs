#[path = "../../openbot-native/src/utf16_text.rs"]
#[allow(dead_code)]
mod utf16_text;

use serde_json::{Map, Value};
use utf16_text::{js_trim, utf16_head, utf16_len};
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

fn required_bool(request: &Value, field: &str) -> Result<bool, String> {
    match request.get(field) {
        Some(Value::Bool(flag)) => Ok(*flag),
        _ => Err(invalid()),
    }
}

fn required_usize(request: &Value, field: &str) -> Result<usize, String> {
    let raw = match request.get(field) {
        Some(Value::Number(number)) => number.as_u64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    usize::try_from(raw).map_err(|_| invalid())
}

fn string_array(request: &Value, field: &str) -> Result<Vec<String>, String> {
    match request.get(field) {
        Some(Value::Array(items)) => {
            let mut values = Vec::with_capacity(items.len());
            for item in items {
                match item.as_str() {
                    Some(text) => values.push(text.to_string()),
                    None => return Err(invalid()),
                }
            }
            Ok(values)
        }
        _ => Err(invalid()),
    }
}

fn kind_result(kind: &str) -> Value {
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String(kind.to_string()));
    Value::Object(result)
}

fn tool_arguments(request: &Value) -> Result<Value, String> {
    if !required_bool(request, "isRecord")? {
        return Ok(kind_result("notRecord"));
    }
    let keys = string_array(request, "keys")?;
    let allowed = string_array(request, "allowedKeys")?;
    match keys.iter().find(|key| !allowed.contains(key)) {
        Some(unexpected) => {
            let mut result = kind_result("unexpected");
            if let Value::Object(map) = &mut result {
                map.insert("key".to_string(), Value::String(unexpected.clone()));
            }
            Ok(result)
        }
        None => Ok(kind_result("ok")),
    }
}

fn string_decision(request: &Value, trim_output: bool) -> Result<Value, String> {
    let is_string = required_bool(request, "isString")?;
    let value = required_string(request, "value")?;
    let limit = required_usize(request, "limit")?;
    if !is_string || js_trim(&value).is_empty() {
        return Ok(kind_result("required"));
    }
    if utf16_len(&value) > limit {
        return Ok(kind_result("tooLong"));
    }
    let mut result = kind_result("ok");
    if let Value::Object(map) = &mut result {
        map.insert(
            "value".to_string(),
            Value::String(if trim_output {
                js_trim(&value).to_string()
            } else {
                value
            }),
        );
    }
    Ok(result)
}

struct PolicyField {
    present: bool,
    is_string: bool,
    value: String,
}

fn policy_field(request: &Value, prefix: &str) -> Result<PolicyField, String> {
    Ok(PolicyField {
        present: required_bool(request, &format!("{prefix}Present"))?,
        is_string: required_bool(request, &format!("{prefix}IsString"))?,
        value: required_string(request, &format!("{prefix}Value"))?,
    })
}

fn tool_policies(request: &Value) -> Result<Value, String> {
    let limit_policy = policy_field(request, "limitPolicy")?;
    let missed_policy = policy_field(request, "missedPolicy")?;
    let limit_values = string_array(request, "limitValues")?;
    let missed_values = string_array(request, "missedValues")?;
    if limit_policy.present && !(limit_policy.is_string && limit_values.contains(&limit_policy.value)) {
        return Ok(kind_result("badLimit"));
    }
    if missed_policy.present && !(missed_policy.is_string && missed_values.contains(&missed_policy.value)) {
        return Ok(kind_result("badMissed"));
    }
    let mut result = kind_result("ok");
    if let Value::Object(map) = &mut result {
        if limit_policy.present {
            map.insert("limitPolicy".to_string(), Value::String(limit_policy.value));
        }
        if missed_policy.present {
            map.insert("missedPolicy".to_string(), Value::String(missed_policy.value));
        }
    }
    Ok(result)
}

fn tool_run_place(request: &Value) -> Result<Value, String> {
    let present = required_bool(request, "present")?;
    let is_string = required_bool(request, "isString")?;
    let value = required_string(request, "value")?;
    let values = string_array(request, "values")?;
    if !present {
        return Ok(kind_result("absent"));
    }
    if !is_string || !values.contains(&value) {
        return Ok(kind_result("bad"));
    }
    let mut result = kind_result("ok");
    if let Value::Object(map) = &mut result {
        map.insert("runIn".to_string(), Value::String(value));
    }
    Ok(result)
}

fn check_script(request: &Value) -> Result<Value, String> {
    if !required_bool(request, "present")? {
        return Ok(kind_result("absent"));
    }
    if required_bool(request, "nullValue")? {
        return Ok(kind_result("nullValue"));
    }
    let valid = required_bool(request, "valid")?;
    let name = required_string(request, "name")?;
    if !valid {
        return Ok(kind_result("invalid"));
    }
    let mut result = kind_result("valid");
    if let Value::Object(map) = &mut result {
        map.insert("name".to_string(), Value::String(name));
    }
    Ok(result)
}

fn required_f64(request: &Value, field: &str) -> Result<f64, String> {
    match request.get(field) {
        Some(Value::Number(number)) => number.as_f64().ok_or_else(invalid),
        _ => Err(invalid()),
    }
}

fn interval_minutes(amount: f64, unit: &str) -> f64 {
    if unit == "minutes" {
        amount
    } else if unit == "hours" {
        amount * 60.0
    } else {
        amount * 1440.0
    }
}

fn schedule_decision(request: &Value) -> Result<Value, String> {
    if !required_bool(request, "valid")? {
        return Ok(kind_result("invalid"));
    }
    let minimum = required_f64(request, "minimum")?;
    let kind = required_string(request, "scheduleKind")?;
    if kind == "interval"
        && interval_minutes(required_f64(request, "amount")?, &required_string(request, "unit")?) < minimum
    {
        return Ok(kind_result("tooSmallInterval"));
    }
    if kind == "advanced"
        && required_string(request, "timeKind")? == "every"
        && interval_minutes(required_f64(request, "timeAmount")?, &required_string(request, "timeUnit")?) < minimum
    {
        return Ok(kind_result("tooSmallAdvanced"));
    }
    Ok(kind_result("ok"))
}

fn list_instruction(request: &Value) -> Result<Value, String> {
    let instruction = required_string(request, "instruction")?;
    let preview = required_usize(request, "previewLimit")?;
    let mut result = Map::new();
    let length = utf16_len(&instruction);
    if length <= preview {
        result.insert("instruction".to_string(), Value::String(instruction));
        result.insert("truncated".to_string(), Value::Bool(false));
        return Ok(Value::Object(result));
    }
    result.insert(
        "instruction".to_string(),
        Value::String(utf16_head(&instruction, preview).to_string()),
    );
    result.insert("truncated".to_string(), Value::Bool(true));
    result.insert(
        "instructionLength".to_string(),
        Value::Number(length.into()),
    );
    Ok(Value::Object(result))
}

fn cr_text(record: &Map<String, Value>, key: &str) -> String {
    record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn cr_attempt_error(record: &Map<String, Value>, key: &str) -> Option<String> {
    record
        .get(key)
        .and_then(Value::as_object)
        .and_then(|attempt| attempt.get("error"))
        .and_then(Value::as_str)
        .map(|text| text.to_string())
}

fn cr_attempt_value(record: &Map<String, Value>, key: &str) -> Option<Value> {
    record
        .get(key)
        .and_then(Value::as_object)
        .and_then(|attempt| attempt.get("value"))
        .cloned()
}

fn cr_trim_lower(text: &str) -> String {
    js_trim(text).to_lowercase()
}

fn cr_free_name_error(request: &Map<String, Value>, name: &str) -> Option<String> {
    let wanted = cr_trim_lower(name);
    let routines = request.get("allRoutines").and_then(Value::as_array)?;
    for routine in routines {
        let Some(record) = routine.as_object() else {
            continue;
        };
        let existing_name = cr_text(record, "name");
        if cr_trim_lower(&existing_name) == wanted {
            return Some(format!(
                "Routine \"{existing_name}\" already exists with routineId {}. Call channel_update_routine to change it instead of creating another.",
                cr_text(record, "id")
            ));
        }
    }
    None
}

fn channel_routine_op(request: &Map<String, Value>) -> Result<Value, String> {
    let finish = |descriptor: Value| -> Result<Value, String> {
        let mut out = Map::new();
        out.insert("value".to_string(), Value::String(descriptor.to_string()));
        Ok(Value::Object(out))
    };
    let input_error = |message: &str| -> Result<Value, String> {
        finish(serde_json::json!({ "error": message, "errorKind": "input" }))
    };
    if let Some(message) = request.get("argsError").and_then(Value::as_str) {
        return input_error(message);
    }
    let tool = cr_text(request, "tool");
    if tool == "channel_list_routines" {
        return finish(serde_json::json!({ "action": "list" }));
    }
    let args = request.get("args").and_then(Value::as_object).cloned().unwrap_or_default();
    let policies_value = |request: &Map<String, Value>| -> Value {
        cr_attempt_value(request, "policiesResult")
            .filter(|value| value.is_object())
            .unwrap_or_else(|| serde_json::json!({}))
    };
    if tool == "channel_create_routine" {
        let active = if request.get("activePresent").and_then(Value::as_bool) == Some(true) {
            match request.get("activeBool") {
                Some(Value::Bool(value)) => *value,
                _ => return input_error("active must be a boolean."),
            }
        } else {
            true
        };
        if let Some(message) = cr_attempt_error(request, "nameResult") {
            return input_error(&message);
        }
        let name = cr_attempt_value(request, "nameResult")
            .and_then(|value| value.as_str().map(|text| text.to_string()))
            .unwrap_or_default();
        if let Some(message) = cr_free_name_error(request, &name) {
            return input_error(&message);
        }
        if let Some(message) = cr_attempt_error(request, "instructionResult") {
            return input_error(&message);
        }
        let instruction = cr_attempt_value(request, "instructionResult")
            .and_then(|value| value.as_str().map(|text| text.to_string()))
            .unwrap_or_default();
        if let Some(message) = cr_attempt_error(request, "timezoneResult") {
            return input_error(&message);
        }
        let timezone = cr_attempt_value(request, "timezoneResult")
            .and_then(|value| value.as_str().map(|text| text.to_string()))
            .unwrap_or_default();
        if let Some(message) = cr_attempt_error(request, "scheduleResult") {
            return input_error(&message);
        }
        let schedule = cr_attempt_value(request, "scheduleResult").unwrap_or(Value::Null);
        if let Some(message) = cr_attempt_error(request, "policiesResult") {
            return input_error(&message);
        }
        return finish(serde_json::json!({
            "action": "create",
            "name": name,
            "instruction": instruction,
            "active": active,
            "timezone": timezone,
            "schedule": schedule,
            "policies": policies_value(request),
        }));
    }
    if let Some(message) = cr_attempt_error(request, "routineIdResult") {
        return input_error(&message);
    }
    let routine_id = cr_attempt_value(request, "routineIdResult")
        .and_then(|value| value.as_str().map(|text| text.to_string()))
        .unwrap_or_default();
    let current = request.get("current").and_then(Value::as_object).cloned();
    let Some(current) = current else {
        return input_error(&format!(
            "This channel has no scheduled routine with routineId {routine_id}. Call channel_list_routines."
        ));
    };
    if tool == "channel_delete_routine" {
        return finish(serde_json::json!({
            "action": "delete",
            "routineId": routine_id,
            "routineName": cr_text(&current, "name"),
        }));
    }
    if tool != "channel_update_routine" {
        return finish(serde_json::json!({ "error": "Unknown channel tool.", "errorKind": "plain" }));
    }
    if let Some(message) = cr_attempt_error(request, "policiesResult") {
        return input_error(&message);
    }
    let policies = policies_value(request);
    let mut fields = Map::new();
    if args.contains_key("name") {
        if let Some(message) = cr_attempt_error(request, "nameResult") {
            return input_error(&message);
        }
        let name = cr_attempt_value(request, "nameResult")
            .and_then(|value| value.as_str().map(|text| text.to_string()))
            .unwrap_or_default();
        if cr_trim_lower(&name) != cr_trim_lower(&cr_text(&current, "name"))
            && let Some(message) = cr_free_name_error(request, &name)
        {
            return input_error(&message);
        }
        fields.insert("name".to_string(), Value::String(name));
    }
    if args.contains_key("instruction") {
        if let Some(message) = cr_attempt_error(request, "instructionResult") {
            return input_error(&message);
        }
        let instruction = cr_attempt_value(request, "instructionResult")
            .and_then(|value| value.as_str().map(|text| text.to_string()))
            .unwrap_or_default();
        fields.insert("instruction".to_string(), Value::String(instruction));
    }
    if args.contains_key("active") {
        match request.get("activeBool") {
            Some(Value::Bool(value)) => {
                fields.insert("active".to_string(), Value::Bool(*value));
            }
            _ => return input_error("active must be a boolean."),
        }
    }
    if args.contains_key("schedule") {
        if let Some(message) = cr_attempt_error(request, "scheduleResult") {
            return input_error(&message);
        }
        let schedule = cr_attempt_value(request, "scheduleResult").unwrap_or(Value::Null);
        fields.insert("schedule".to_string(), schedule);
    }
    let policies_count = policies.as_object().map_or(0, Map::len);
    if fields.is_empty() && policies_count == 0 {
        return input_error("At least one routine update is required.");
    }
    finish(serde_json::json!({
        "action": "update",
        "routineId": routine_id,
        "fields": Value::Object(fields),
        "policies": policies,
    }))
}

fn rt_op_local_timezone(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let tz = record.get("tz").and_then(Value::as_str).unwrap_or("");
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        Value::String(if tz.is_empty() { "UTC".to_string() } else { tz.to_string() }),
    );
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "localTimezone" => rt_op_local_timezone(&request),
        "intervalMinutes" => {
            let amount = request
                .get("amount")
                .and_then(Value::as_f64)
                .ok_or_else(invalid)?;
            let unit = request.get("unit").and_then(Value::as_str).unwrap_or("");
            let minutes = match unit {
                "minutes" => amount,
                "hours" => amount * 60.0,
                "days" => amount * 1440.0,
                _ => return Err(invalid()),
            };
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                serde_json::Number::from_f64(minutes).map_or(Value::Null, Value::Number),
            );
            Ok(Value::Object(result))
        }
        "scheduleProblemDetail" => {
            let problems = string_array(&request, "problems")?;
            if problems.is_empty() {
                let mut result = Map::new();
                result.insert("value".to_string(), Value::Null);
                return Ok(Value::Object(result));
            }
            let detail = format!("{}.", problems.join("; "));
            let units: Vec<u16> = detail.encode_utf16().collect();
            let value = if units.len() > 600 {
                let mut head: Vec<u16> = units.iter().take(597).copied().collect();
                if matches!(head.last(), Some(0xd800..=0xdbff)) {
                    head.pop();
                }
                let text = std::char::decode_utf16(head.iter().copied())
                    .collect::<Result<String, _>>()
                    .map_err(|_| invalid())?;
                format!("{text}...")
            } else {
                detail
            };
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(value));
            Ok(Value::Object(result))
        }
        "toolArguments" => tool_arguments(&request),
        "channelRoutine" => channel_routine_op(request.as_object().ok_or_else(invalid)?),
        "routineToolString" => string_decision(&request, false),
        "siteToolString" => string_decision(&request, true),
        "toolPolicies" => tool_policies(&request),
        "toolRunPlace" => tool_run_place(&request),
        "checkScript" => check_script(&request),
        "scheduleDecision" => schedule_decision(&request),
        "listInstruction" => list_instruction(&request),
        "commitCoAuthorResult" => {
            let stage = request.get("stage").and_then(Value::as_str).ok_or_else(invalid)?;
            let enabled = request.get("enabled").and_then(Value::as_bool).unwrap_or(false);
            let setting_place = request
                .get("settingPlace")
                .and_then(Value::as_str)
                .ok_or_else(invalid)?;
            let trailer = request.get("trailer").and_then(Value::as_str).ok_or_else(invalid)?;
            let mut result = Map::new();
            result.insert("status".to_string(), Value::String(stage.to_string()));
            match stage {
                "unchanged" => {
                    result.insert("enabled".to_string(), Value::Bool(enabled));
                }
                "cancelled" => {
                    result.insert(
                        "next".to_string(),
                        Value::String("Nobody answered the card, so the setting did not change.".to_string()),
                    );
                }
                "declined" => {
                    result.insert(
                        "next".to_string(),
                        Value::String("The user selected Deny, so the setting did not change. Do not ask again for this request.".to_string()),
                    );
                }
                "changed" => {
                    result.insert("enabled".to_string(), Value::Bool(enabled));
                    let next = if enabled {
                        format!("Agents add the trailer to the commits that they make from their next turn. The user can change it in {setting_place}.")
                    } else {
                        format!("Agents no longer add the trailer. Do not add it in this turn either: \"{trailer}\". The commits made before keep it; change them only when the user asks. The user can change it in {setting_place}.")
                    };
                    result.insert("next".to_string(), Value::String(next));
                }
                _ => return Err(invalid()),
            }
            let mut out = Map::new();
            out.insert("result".to_string(), Value::Object(result));
            Ok(Value::Object(out))
        }
        "readResultNote" => {
            let truncated = request.get("truncated").and_then(Value::as_bool).unwrap_or(false);
            let max_rows = request.get("maxRows").and_then(Value::as_u64).ok_or_else(invalid)?;
            let mut out = Map::new();
            out.insert(
                "note".to_string(),
                if truncated {
                    Value::String(format!(
                        "This answer stops at the first {max_rows} rows. Count with SELECT count(*), or narrow the query with WHERE, LIMIT, and OFFSET."
                    ))
                } else {
                    Value::Null
                },
            );
            Ok(Value::Object(out))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_routine_tools_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_routine_tools_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
