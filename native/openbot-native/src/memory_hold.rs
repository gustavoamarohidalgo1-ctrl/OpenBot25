use serde_json::{Number, Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

fn non_negative_int(value: &Value, field: &str) -> Option<f64> {
    let number = value.get(field)?.as_f64()?;
    if !number.is_finite() || number.fract() != 0.0 || number < 0.0 {
        return None;
    }
    Some(number)
}

fn optional_finite(value: &Value, field: &str) -> Option<Option<f64>> {
    match value.get(field) {
        None | Some(Value::Null) => Some(None),
        Some(Value::Number(number)) => {
            let n = number.as_f64()?;
            if n.is_finite() { Some(Some(n)) } else { None }
        }
        Some(_) => None,
    }
}

fn handle(request: &Value) -> Option<Value> {
    match request.get("op")?.as_str()? {
        "drainGate" => {
            let level = request.get("level")?.as_str()?;
            Some(json!({ "mayDrain": level == "ok" }))
        }
        "turnLimit" => {
            let chosen_kind = request.get("chosenKind")?.as_str()?;
            let chosen_value = optional_finite(request, "chosenValue")?;
            let memory_limit = optional_finite(request, "memoryLimit")?;
            let limit = if chosen_kind == "unlimited" {
                None
            } else {
                chosen_value.or(memory_limit)
            };
            let encoded = match limit {
                Some(n) => Value::Number(Number::from_f64(n)?),
                None => Value::Null,
            };
            Some(json!({ "limit": encoded }))
        }
        "sampledPlan" => {
            let level = request.get("level")?.as_str()?;
            let critical_released = request.get("criticalReleased")?.as_bool()?;
            let releasing = request.get("releasing")?.as_bool()?;
            let told_count = non_negative_int(request, "toldCount")?;
            let critical = level == "critical" && !critical_released;
            let release_quiet = !releasing && level != "ok";
            let release_idle = release_quiet && (critical || told_count > 0.0);
            Some(json!({
                "critical": critical,
                "releaseQuiet": release_quiet,
                "releaseIdle": release_idle,
                "resetReleaseFailed": level == "ok",
                "clearTold": level == "ok" && told_count > 0.0,
            }))
        }
        "toldDecision" => {
            let already_told = request.get("alreadyTold")?.as_bool()?;
            Some(json!({ "emit": !already_told }))
        }
        "noticeSuppressed" => {
            let release_failed = request.get("releaseFailed")?.as_bool()?;
            let critical = request.get("critical")?.as_bool()?;
            Some(json!({ "suppressed": release_failed && !critical }))
        }
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_memory_hold_v1(input: *const c_char) -> *mut c_char {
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
    fn drain_gate_and_turn_limit_choices() {
        assert_eq!(
            handle(&json!({ "op": "drainGate", "level": "ok" })).unwrap()["mayDrain"],
            true
        );
        assert_eq!(
            handle(&json!({ "op": "drainGate", "level": "critical" })).unwrap()["mayDrain"],
            false
        );
        assert_eq!(
            handle(&json!({
                "op": "turnLimit",
                "chosenKind": "unlimited",
                "chosenValue": null,
                "memoryLimit": 3
            }))
            .unwrap()["limit"],
            Value::Null
        );
        assert_eq!(
            handle(&json!({
                "op": "turnLimit",
                "chosenKind": "number",
                "chosenValue": 4,
                "memoryLimit": 2
            }))
            .unwrap()["limit"],
            json!(4.0)
        );
    }

    #[test]
    fn sampled_plan_computes_release_and_reset_flags() {
        let critical = handle(&json!({
            "op": "sampledPlan",
            "level": "critical",
            "criticalReleased": false,
            "releasing": false,
            "toldCount": 0
        }))
        .unwrap();
        assert_eq!(critical["critical"], true);
        assert_eq!(critical["releaseQuiet"], true);
        assert_eq!(critical["releaseIdle"], true);
        assert_eq!(critical["resetReleaseFailed"], false);

        let recovered = handle(&json!({
            "op": "sampledPlan",
            "level": "ok",
            "criticalReleased": true,
            "releasing": false,
            "toldCount": 2
        }))
        .unwrap();
        assert_eq!(recovered["releaseQuiet"], false);
        assert_eq!(recovered["resetReleaseFailed"], true);
        assert_eq!(recovered["clearTold"], true);
    }
}
