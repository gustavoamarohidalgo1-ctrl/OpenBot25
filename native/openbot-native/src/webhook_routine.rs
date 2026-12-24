use serde_json::{Map, Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

fn secret_key_name(routine_id: &str) -> String {
    let compact: String = routine_id.chars().filter(|item| *item != '-').collect();
    format!("WEBHOOK_SECRET_{}", compact.to_uppercase())
}

fn run_routine_summary(record: &Map<String, Value>) -> Option<Value> {
    let routine = record.get("routine")?.as_object()?;
    let trigger = routine.get("trigger")?.as_object()?;
    Some(json!({
        "routineId": routine.get("id")?,
        "name": routine.get("name")?,
        "active": routine.get("active")?,
        "eventType": trigger.get("eventType")?,
        "filters": trigger.get("filters")?,
        "url": trigger.get("url").cloned().unwrap_or(Value::Null)
    }))
}

fn handle(request: &Value) -> Option<Value> {
    let record = request.as_object()?;
    match record.get("op")?.as_str()? {
        "secretKeyName" => Some(json!({
            "name": secret_key_name(record.get("routineId")?.as_str()?)
        })),
        "routineSummary" => run_routine_summary(record),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_webhook_routine_v1(input: *const c_char) -> *mut c_char {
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
    fn formats_secret_key_name_and_routine_summary() {
        assert_eq!(
            handle(&json!({ "op": "secretKeyName", "routineId": "ab-cd-12" })).unwrap(),
            json!({ "name": "WEBHOOK_SECRET_ABCD12" })
        );
        let summary = handle(&json!({
            "op": "routineSummary",
            "routine": {
                "id": "r1",
                "name": "Deploy",
                "active": true,
                "trigger": {
                    "eventType": "push",
                    "filters": [],
                    "url": "https://example.com/hook"
                }
            }
        }))
        .unwrap();
        assert_eq!(summary["routineId"], "r1");
        assert_eq!(summary["url"], "https://example.com/hook");
    }
}
