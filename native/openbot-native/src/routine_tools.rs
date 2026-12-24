use serde_json::{Map, Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

fn string_array(request: &Value, field: &str) -> Option<Vec<String>> {
    let items = request.get(field)?.as_array()?;
    let mut values = Vec::with_capacity(items.len());
    for item in items {
        values.push(item.as_str()?.to_string());
    }
    Some(values)
}

fn run_string_decision(request: &Value, trim_output: bool) -> Option<Value> {
    let is_string = request.get("isString")?.as_bool()?;
    let value = request.get("value")?.as_str()?;
    let limit = usize::try_from(request.get("limit")?.as_u64()?).ok()?;
    if !is_string || value.trim().is_empty() {
        return Some(json!({ "kind": "required" }));
    }
    if value.encode_utf16().count() > limit {
        return Some(json!({ "kind": "tooLong" }));
    }
    let output = if trim_output { value.trim() } else { value };
    Some(json!({ "kind": "ok", "value": output }))
}

fn run_tool_policies(request: &Value) -> Option<Value> {
    let limit_present = request.get("limitPolicyPresent")?.as_bool()?;
    let limit_is_string = request.get("limitPolicyIsString")?.as_bool()?;
    let limit_value = request.get("limitPolicyValue")?.as_str()?;
    let missed_present = request.get("missedPolicyPresent")?.as_bool()?;
    let missed_is_string = request.get("missedPolicyIsString")?.as_bool()?;
    let missed_value = request.get("missedPolicyValue")?.as_str()?;
    let limit_values = string_array(request, "limitValues")?;
    let missed_values = string_array(request, "missedValues")?;
    if limit_present && !(limit_is_string && limit_values.iter().any(|item| item == limit_value)) {
        return Some(json!({ "kind": "badLimit" }));
    }
    if missed_present && !(missed_is_string && missed_values.iter().any(|item| item == missed_value)) {
        return Some(json!({ "kind": "badMissed" }));
    }
    let mut out = Map::new();
    out.insert("kind".to_string(), Value::String("ok".to_string()));
    if limit_present {
        out.insert("limitPolicy".to_string(), Value::String(limit_value.to_string()));
    }
    if missed_present {
        out.insert("missedPolicy".to_string(), Value::String(missed_value.to_string()));
    }
    Some(Value::Object(out))
}

fn run_tool_run_place(request: &Value) -> Option<Value> {
    let present = request.get("present")?.as_bool()?;
    let is_string = request.get("isString")?.as_bool()?;
    let value = request.get("value")?.as_str()?;
    let values = string_array(request, "values")?;
    if !present {
        return Some(json!({ "kind": "absent" }));
    }
    if !is_string || !values.iter().any(|item| item == value) {
        return Some(json!({ "kind": "bad" }));
    }
    Some(json!({ "kind": "ok", "runIn": value }))
}

fn run_check_script(request: &Value) -> Option<Value> {
    if !request.get("present")?.as_bool()? {
        return Some(json!({ "kind": "absent" }));
    }
    if request.get("nullValue")?.as_bool()? {
        return Some(json!({ "kind": "nullValue" }));
    }
    let valid = request.get("valid")?.as_bool()?;
    let name = request.get("name")?.as_str()?;
    if !valid {
        return Some(json!({ "kind": "invalid" }));
    }
    Some(json!({ "kind": "valid", "name": name }))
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

fn run_schedule_decision(request: &Value) -> Option<Value> {
    if !request.get("valid")?.as_bool()? {
        return Some(json!({ "kind": "invalid" }));
    }
    let minimum = request.get("minimum")?.as_f64()?;
    let kind = request.get("scheduleKind")?.as_str()?;
    if kind == "interval"
        && interval_minutes(request.get("amount")?.as_f64()?, request.get("unit")?.as_str()?) < minimum
    {
        return Some(json!({ "kind": "tooSmallInterval" }));
    }
    if kind == "advanced"
        && request.get("timeKind")?.as_str()? == "every"
        && interval_minutes(
            request.get("timeAmount")?.as_f64()?,
            request.get("timeUnit")?.as_str()?,
        ) < minimum
    {
        return Some(json!({ "kind": "tooSmallAdvanced" }));
    }
    Some(json!({ "kind": "ok" }))
}

fn handle(request: &Value) -> Option<Value> {
    match request.get("op")?.as_str()? {
        "routineToolString" => run_string_decision(request, false),
        "siteToolString" => run_string_decision(request, true),
        "toolPolicies" => run_tool_policies(request),
        "toolRunPlace" => run_tool_run_place(request),
        "checkScript" => run_check_script(request),
        "scheduleDecision" => run_schedule_decision(request),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_routine_tools_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let raw = unsafe { CStr::from_ptr(input) }.to_bytes();
        let request: Value = serde_json::from_slice(raw).ok()?;
        let response = handle(&request)?;
        CString::new(serde_json::to_vec(&response).ok()?).ok()
    })
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_routine_and_site_strings_with_utf16_limits() {
        assert_eq!(
            handle(&json!({
                "op": "siteToolString",
                "isString": true,
                "value": "  café  ",
                "limit": 10
            }))
            .unwrap(),
            json!({ "kind": "ok", "value": "café" })
        );
        assert_eq!(
            handle(&json!({
                "op": "routineToolString",
                "isString": true,
                "value": "   ",
                "limit": 10
            }))
            .unwrap(),
            json!({ "kind": "required" })
        );
    }

    #[test]
    fn validates_policies_run_place_and_check_script() {
        assert_eq!(
            handle(&json!({
                "op": "toolPolicies",
                "limitPolicyPresent": true,
                "limitPolicyIsString": true,
                "limitPolicyValue": "wait",
                "missedPolicyPresent": true,
                "missedPolicyIsString": true,
                "missedPolicyValue": "skip",
                "limitValues": ["wait", "skip"],
                "missedValues": ["skip", "run-once"]
            }))
            .unwrap(),
            json!({ "kind": "ok", "limitPolicy": "wait", "missedPolicy": "skip" })
        );
        assert_eq!(
            handle(&json!({
                "op": "checkScript",
                "present": true,
                "nullValue": false,
                "valid": true,
                "name": "check.sh"
            }))
            .unwrap(),
            json!({ "kind": "valid", "name": "check.sh" })
        );
    }

    #[test]
    fn enforces_minimum_routine_interval_minutes() {
        assert_eq!(
            handle(&json!({
                "op": "scheduleDecision",
                "valid": true,
                "minimum": 5,
                "scheduleKind": "interval",
                "amount": 2,
                "unit": "minutes",
                "timeKind": "",
                "timeAmount": 0,
                "timeUnit": ""
            }))
            .unwrap(),
            json!({ "kind": "tooSmallInterval" })
        );
    }
}
