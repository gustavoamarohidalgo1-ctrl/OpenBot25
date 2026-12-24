use serde_json::{Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

const DIAGNOSTIC_LIMIT: usize = 100;
const ACTION_LIMIT: usize = 100;
const SNAPSHOT_DIAGNOSTICS: usize = 20;
const SNAPSHOT_ACTIONS: usize = 10;
const STATUS_ERRORS: usize = 5;

fn newest_slice(entries: &[Value], undelivered: i64, limit: usize) -> &[Value] {
    let clamped = undelivered.clamp(0, limit as i64) as usize;
    let start = entries.len().saturating_sub(clamped);
    &entries[start..]
}

fn tail_slice<T>(entries: &[T], keep: usize) -> &[T] {
    let start = entries.len().saturating_sub(keep);
    &entries[start..]
}

fn keeps_diagnostic(entry: &Value) -> bool {
    let kind = entry.get("kind").and_then(Value::as_str).unwrap_or("");
    let level = entry.get("level").and_then(Value::as_str).unwrap_or("");
    !(kind == "network" && level == "info")
}

fn keeps_action(entry: &Value) -> bool {
    let outcome = entry.get("outcome").and_then(Value::as_str).unwrap_or("");
    if outcome != "success" {
        return true;
    }
    entry
        .get("detail")
        .and_then(Value::as_str)
        .is_some_and(|detail| !detail.is_empty())
}

fn is_error_level(entry: &Value) -> bool {
    entry.get("level").and_then(Value::as_str) == Some("error")
}

fn run_snapshot(request: &Value) -> Option<Value> {
    let diagnostics = request.get("diagnostics")?.as_array()?;
    let actions = request.get("actions")?.as_array()?;
    let added_diagnostics = request.get("addedDiagnostics")?.as_i64()?;
    let delivered_diagnostics = request.get("deliveredDiagnostics")?.as_i64()?;
    let added_actions = request.get("addedActions")?.as_i64()?;
    let delivered_actions = request.get("deliveredActions")?.as_i64()?;

    let filtered_diagnostics: Vec<Value> = newest_slice(
        diagnostics,
        added_diagnostics.saturating_sub(delivered_diagnostics),
        DIAGNOSTIC_LIMIT,
    )
    .iter()
    .filter(|entry| keeps_diagnostic(entry))
    .cloned()
    .collect();

    let filtered_actions: Vec<Value> = newest_slice(
        actions,
        added_actions.saturating_sub(delivered_actions),
        ACTION_LIMIT,
    )
    .iter()
    .filter(|entry| keeps_action(entry))
    .cloned()
    .collect();

    Some(json!({
        "diagnostics": tail_slice(&filtered_diagnostics, SNAPSHOT_DIAGNOSTICS),
        "actions": tail_slice(&filtered_actions, SNAPSHOT_ACTIONS),
        "cursor": {
            "diagnostics": added_diagnostics,
            "actions": added_actions,
        },
    }))
}

fn run_status_errors(request: &Value) -> Option<Value> {
    let diagnostics = request.get("diagnostics")?.as_array()?;
    let added_diagnostics = request.get("addedDiagnostics")?.as_i64()?;
    let delivered_diagnostics = request.get("deliveredDiagnostics")?.as_i64()?;
    let status_diagnostics = request.get("statusDiagnostics")?.as_i64()?;

    let baseline = delivered_diagnostics.max(status_diagnostics);
    let undelivered = added_diagnostics.saturating_sub(baseline);
    let errors: Vec<Value> = newest_slice(diagnostics, undelivered, DIAGNOSTIC_LIMIT)
        .iter()
        .filter(|entry| is_error_level(entry))
        .cloned()
        .collect();

    Some(json!({
        "errors": tail_slice(&errors, STATUS_ERRORS),
        "statusDiagnostics": added_diagnostics,
    }))
}

fn handle(request: &Value) -> Option<Value> {
    match request.get("op")?.as_str()? {
        "snapshot" => run_snapshot(request),
        "takeStatusErrors" => run_status_errors(request),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_browser_diagnostics_v1(
    input: *const c_char,
) -> *mut c_char {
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
    fn snapshot_filters_network_info_and_bounds_tails() {
        let mut diagnostics = Vec::new();
        let mut actions = Vec::new();
        for index in 0..30 {
            diagnostics.push(json!({
                "kind": if index % 3 == 0 { "network" } else { "console" },
                "level": if index % 3 == 0 { "info" } else { "error" },
                "message": format!("msg-{index}"),
            }));
            actions.push(json!({
                "action": "click",
                "target": format!("ref-{index}"),
                "outcome": if index % 2 == 0 { "error" } else { "success" },
            }));
        }
        let response = handle(&json!({
            "op": "snapshot",
            "diagnostics": diagnostics,
            "actions": actions,
            "addedDiagnostics": 30,
            "deliveredDiagnostics": 0,
            "addedActions": 30,
            "deliveredActions": 0,
        }))
        .expect("snapshot response");
        let out_diag = response["diagnostics"].as_array().expect("diagnostics array");
        let out_actions = response["actions"].as_array().expect("actions array");
        assert_eq!(out_diag.len(), 20);
        assert!(out_diag.iter().all(|d| !(d["kind"] == "network" && d["level"] == "info")));
        assert_eq!(out_actions.len(), 10);
        assert_eq!(out_actions.last().unwrap()["target"], "ref-28");
        assert_eq!(response["cursor"]["diagnostics"], 30);
        assert_eq!(response["cursor"]["actions"], 30);
    }

    #[test]
    fn snapshot_keeps_success_action_with_non_empty_detail() {
        let response = handle(&json!({
            "op": "snapshot",
            "diagnostics": [],
            "actions": [
                { "action": "click", "outcome": "success" },
                { "action": "click", "outcome": "success", "detail": "" },
                { "action": "click", "outcome": "success", "detail": "retried" },
            ],
            "addedDiagnostics": 0,
            "deliveredDiagnostics": 0,
            "addedActions": 3,
            "deliveredActions": 0,
        }))
        .expect("snapshot response");
        let out_actions = response["actions"].as_array().expect("actions array");
        assert_eq!(out_actions.len(), 1);
        assert_eq!(out_actions[0]["detail"], "retried");
    }

    #[test]
    fn status_errors_respects_max_baseline_and_five_item_cap() {
        let diagnostics: Vec<Value> = (0..10)
            .map(|i| {
                json!({
                    "kind": "console",
                    "level": if i == 2 { "warning" } else { "error" },
                    "message": format!("e-{i}"),
                })
            })
            .collect();
        let response = handle(&json!({
            "op": "takeStatusErrors",
            "diagnostics": diagnostics,
            "addedDiagnostics": 10,
            "deliveredDiagnostics": 1,
            "statusDiagnostics": 3,
        }))
        .expect("status errors response");
        let errors = response["errors"].as_array().expect("errors array");
        assert_eq!(errors.len(), 5);
        assert_eq!(errors[0]["message"], "e-5");
        assert_eq!(errors[4]["message"], "e-9");
        assert_eq!(response["statusDiagnostics"], 10);
    }

    #[test]
    fn rejects_unknown_op() {
        assert!(handle(&json!({ "op": "nope" })).is_none());
    }
}
