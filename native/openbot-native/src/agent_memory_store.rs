use serde_json::{Map, Value};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

fn required_string(row: &Map<String, Value>, key: &str) -> Result<String, String> {
    match row.get(key) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err("invalidRequest".to_string()),
    }
}

fn required_number_value(row: &Map<String, Value>, key: &str) -> Result<Value, String> {
    match row.get(key) {
        Some(Value::Number(number)) => {
            let parsed = number.as_f64().ok_or_else(|| "invalidRequest".to_string())?;
            if parsed.is_finite() {
                Ok(Value::Number(number.clone()))
            } else {
                Err("invalidRequest".to_string())
            }
        }
        _ => Err("invalidRequest".to_string()),
    }
}

fn am_op_commit_remember_guards(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let text = |key: &str| {
        record
            .get(key)
            .and_then(Value::as_str)
            .map(|value| value.to_string())
    };
    let number = |key: &str| record.get(key).and_then(Value::as_f64);
    let duplicate_id = text("duplicateId");
    let skip_duplicate = if flag("hasMutationDuplicate") {
        let wanted_id = text("mutationDuplicateMemoryId");
        let wanted_revision = number("mutationDuplicateRevision");
        !(duplicate_id.is_some()
            && duplicate_id == wanted_id
            && number("duplicateSelectionRevision").is_some()
            && number("duplicateSelectionRevision") == wanted_revision)
    } else {
        flag("duplicatePresent") && !flag("duplicateInCreated")
    };
    let skip_user_controlled = flag("duplicateSelectionUserControlled")
        && text("duplicateSelectionInclusion") != text("mutationInclusion");
    let skip_selection = flag("hasMutationMemoryId")
        && (!flag("currentPresent")
            || !flag("selectionPresent")
            || number("selectionRevision") != number("expectedSelectionRevision")
            || (flag("duplicatePresent") && flag("selectionUserControlled")));
    let apply_inclusion_first = flag("hasMutationMemoryId")
        && text("mutationInclusion") == Some("searchable".to_string())
        && text("selectionInclusion") == Some("essential".to_string());
    let mut out = Map::new();
    out.insert("skipDuplicate".to_string(), Value::Bool(skip_duplicate));
    out.insert(
        "skipUserControlled".to_string(),
        Value::Bool(skip_user_controlled),
    );
    out.insert("skipSelection".to_string(), Value::Bool(skip_selection));
    out.insert(
        "applyInclusionFirst".to_string(),
        Value::Bool(apply_inclusion_first),
    );
    Ok(Value::Object(out))
}

fn am_op_finish_turn_actions(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut actions: Vec<Value> = Vec::new();
    if let Some(mutations) = record.get("mutations").and_then(Value::as_array) {
        for mutation in mutations {
            let epoch_matches = mutation.get("epochMatches") == Some(&Value::Bool(true));
            let mutation_type = mutation
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("");
            let action = if !epoch_matches {
                "skipEpoch"
            } else {
                match mutation_type {
                    "selection" => "selection",
                    "remember" => "remember",
                    _ => "forget",
                }
            };
            actions.push(Value::String(action.to_string()));
        }
    }
    let mut out = Map::new();
    out.insert("actions".to_string(), Value::Array(actions));
    Ok(Value::Object(out))
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    if record.get("op").and_then(Value::as_str) == Some("commitRememberGuards") {
        return am_op_commit_remember_guards(&request);
    }
    if record.get("op").and_then(Value::as_str) == Some("finishTurnActions") {
        return am_op_finish_turn_actions(&request);
    }
    if record.get("op").and_then(Value::as_str) != Some("selection") {
        return Err("invalidRequest".to_string());
    }
    let row = record
        .get("row")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let inclusion = required_string(row, "inclusion")?;
    if inclusion != "essential" && inclusion != "searchable" {
        return Err("invalidRequest".to_string());
    }
    let user_controlled = match row.get("user_controlled") {
        Some(Value::Number(number)) => {
            let parsed = number.as_f64().ok_or_else(|| "invalidRequest".to_string())?;
            if !parsed.is_finite() {
                return Err("invalidRequest".to_string());
            }
            parsed == 1.0
        }
        _ => return Err("invalidRequest".to_string()),
    };
    let mut selection = Map::new();
    selection.insert(
        "memoryId".to_string(),
        Value::String(required_string(row, "memory_id")?),
    );
    selection.insert("inclusion".to_string(), Value::String(inclusion));
    selection.insert("userControlled".to_string(), Value::Bool(user_controlled));
    selection.insert("revision".to_string(), required_number_value(row, "revision")?);
    let mut out = Map::new();
    out.insert("selection".to_string(), Value::Object(selection));
    Ok(Value::Object(out))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_agent_memory_store_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| {
        let text = unsafe { CStr::from_ptr(input) }.to_str().ok()?;
        let request: Value = serde_json::from_str(text).ok()?;
        let response = match run(request) {
            Ok(result) => serde_json::json!({ "ok": true, "result": result }).to_string(),
            Err(code) => serde_json::json!({ "ok": false, "code": code }).to_string(),
        };
        CString::new(response).ok().map(CString::into_raw)
    });
    caught.ok().flatten().unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::run;
    use serde_json::json;

    #[test]
    fn handles_agent_memory_store_selection() {
        let sel = run(json!({
            "op": "selection",
            "row": {
                "memory_id": "m-café",
                "inclusion": "essential",
                "user_controlled": 1,
                "revision": 2
            }
        }))
        .expect("selection");
        assert_eq!(sel["selection"]["memoryId"], "m-café");
        assert_eq!(sel["selection"]["userControlled"], true);
    }
}
