use serde_json::{Map, Value, json};
use std::collections::HashSet;
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

fn flag(record: &Map<String, Value>, key: &str) -> bool {
    record.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn text_of<'a>(record: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    record.get(key).and_then(Value::as_str)
}

fn run_retain_choice(input: &Map<String, Value>) -> Option<Value> {
    let use_execution = text_of(input, "threadId").is_some() && flag(input, "hasExecution");
    let choice = if use_execution { "execution" } else { "keep" };
    Some(json!({ "value": choice }))
}

fn run_history_scope(input: &Map<String, Value>) -> Option<Value> {
    let present =
        flag(input, "agentIdPresent") && flag(input, "threadIdPresent") && flag(input, "clientMatches");
    if !present {
        return Some(json!({ "present": false }));
    }
    Some(json!({
        "present": true,
        "agentId": text_of(input, "agentId").unwrap_or(""),
        "threadId": text_of(input, "threadId").unwrap_or(""),
    }))
}

fn run_register_guard(input: &Map<String, Value>) -> Option<Value> {
    let proceed = !flag(input, "forgotten") && !flag(input, "ownsThread");
    Some(json!({ "value": proceed }))
}

fn run_window_source(input: &Map<String, Value>) -> Option<Value> {
    let use_cached =
        flag(input, "hasCached") && flag(input, "threadMatches") && !flag(input, "anyOmitted");
    Some(json!({ "useCached": use_cached }))
}

fn run_published_window(input: &Map<String, Value>) -> Option<Value> {
    let outside: HashSet<&str> = input
        .get("outsideIds")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    let messages = input.get("messages").and_then(Value::as_array)?;
    let mut kept_ids: Vec<Value> = Vec::with_capacity(messages.len());
    for message in messages {
        let Some(record) = message.as_object() else {
            continue;
        };
        let Some(id) = text_of(record, "id") else {
            continue;
        };
        if !outside.contains(id) || flag(record, "isActive") {
            kept_ids.push(Value::String(id.to_string()));
        }
    }
    Some(json!({ "keptIds": kept_ids }))
}

fn run_snapshot_select(input: &Map<String, Value>) -> Option<Value> {
    let raw_candidates = input.get("candidates")?.as_array()?;
    let mut candidates: Vec<&Map<String, Value>> = Vec::with_capacity(raw_candidates.len());
    for candidate in raw_candidates {
        candidates.push(candidate.as_object()?);
    }
    let agent_id = text_of(input, "agentId").unwrap_or("");
    let matches_agent = |record: &Map<String, Value>| text_of(record, "agentId") == Some(agent_id);
    let has_turn = |record: &Map<String, Value>| {
        matches!(record.get("activeTurnId"), Some(Value::String(text)) if !text.is_empty())
    };
    let result = match text_of(input, "mode") {
        Some("working") => candidates
            .iter()
            .position(|record| {
                matches_agent(record)
                    && has_turn(record)
                    && !flag(record, "isTaskThread")
                    && !flag(record, "hasChannel")
            })
            .map_or(Value::Null, Value::from),
        Some("anyWorking") => candidates
            .iter()
            .position(|record| matches_agent(record) && has_turn(record))
            .map_or(Value::Null, Value::from),
        Some("taskList") => Value::Array(
            candidates
                .iter()
                .filter(|record| matches_agent(record) && has_turn(record) && flag(record, "isTaskThread"))
                .map(|record| Value::Object((*record).clone()))
                .collect(),
        ),
        Some("channelList") => Value::Array(
            candidates
                .iter()
                .filter(|record| matches_agent(record) && has_turn(record) && flag(record, "hasChannel"))
                .map(|record| Value::Object((*record).clone()))
                .collect(),
        ),
        Some("withTurn") => {
            let turn_id = text_of(input, "turnId").unwrap_or("");
            candidates
                .iter()
                .position(|record| matches_agent(record) && text_of(record, "activeTurnId") == Some(turn_id))
                .map_or(Value::Null, Value::from)
        }
        _ => return None,
    };
    Some(json!({ "value": result }))
}

fn run_changed_diff(input: &Map<String, Value>) -> Option<Value> {
    let mode = text_of(input, "mode")?;
    if mode == "removed" {
        let cached_ids = input.get("cachedIds").and_then(Value::as_array)?;
        let current_ids: HashSet<&str> = input
            .get("currentIds")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let omitted: HashSet<&str> = input
            .get("omittedIds")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let removed: Vec<Value> = cached_ids
            .iter()
            .filter_map(Value::as_str)
            .filter(|id| !current_ids.contains(id) && !omitted.contains(id))
            .map(|id| Value::String(id.to_string()))
            .collect();
        return Some(json!({ "mode": "removed", "removedIds": removed }));
    }
    if mode == "changed" {
        let signatures = input.get("cachedSignatures").and_then(Value::as_object);
        let messages = input.get("messages").and_then(Value::as_array)?;
        let untracked_changed: HashSet<&str> = input
            .get("untrackedChangedIds")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let mut changed_ids: Vec<Value> = Vec::new();
        for message in messages {
            let Some(record) = message.as_object() else {
                continue;
            };
            let Some(id) = text_of(record, "id") else {
                continue;
            };
            let changed = match signatures.and_then(|map| map.get(id)) {
                Some(cached) => cached != record.get("signature").unwrap_or(&Value::Null),
                None => untracked_changed.contains(id),
            };
            if changed {
                changed_ids.push(Value::String(id.to_string()));
            }
        }
        return Some(json!({ "mode": "changed", "changedIds": changed_ids }));
    }
    None
}

fn run_text_size(request: &Value) -> Option<Value> {
    let count = request.get("count")?.as_u64()?;
    let lengths = request.get("textLengths")?.as_array()?;
    let total: u64 = lengths.iter().filter_map(Value::as_u64).sum();
    Some(json!({ "value": count.checked_add(total)? }))
}

fn handle(request: &Value) -> Option<Value> {
    match request.get("op")?.as_str()? {
        "retainChoice" => run_retain_choice(request.get("input")?.as_object()?),
        "historyScope" => run_history_scope(request.get("input")?.as_object()?),
        "registerGuard" => run_register_guard(request.get("input")?.as_object()?),
        "windowSource" => run_window_source(request.get("input")?.as_object()?),
        "publishedWindow" => run_published_window(request.get("input")?.as_object()?),
        "snapshotSelect" => run_snapshot_select(request.get("input")?.as_object()?),
        "changedDiff" => run_changed_diff(request.get("input")?.as_object()?),
        "textSize" => run_text_size(request),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_conversation_decisions_v1(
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
    fn changed_diff_computes_removed_and_changed_ids() {
        let removed = handle(&json!({
            "op": "changedDiff",
            "input": {
                "mode": "removed",
                "cachedIds": ["m1", "m2", "m3"],
                "currentIds": ["m1"],
                "omittedIds": ["m2"]
            }
        }))
        .unwrap();
        assert_eq!(removed, json!({ "mode": "removed", "removedIds": ["m3"] }));

        let changed = handle(&json!({
            "op": "changedDiff",
            "input": {
                "mode": "changed",
                "cachedSignatures": { "m1": "sig1", "m2": "sig2" },
                "messages": [
                    { "id": "m1", "signature": "sig1" },
                    { "id": "m2", "signature": "sig2-new" },
                    { "id": "m3", "signature": "sig3" }
                ],
                "untrackedChangedIds": ["m3"]
            }
        }))
        .unwrap();
        assert_eq!(changed, json!({ "mode": "changed", "changedIds": ["m2", "m3"] }));
    }

    #[test]
    fn snapshot_select_filters_working_and_task_lists() {
        let candidates = json!([
            { "agentId": "a1", "activeTurnId": "t1", "isTaskThread": true, "hasChannel": false },
            { "agentId": "a1", "activeTurnId": "t2", "isTaskThread": false, "hasChannel": false },
            { "agentId": "a2", "activeTurnId": "t3", "isTaskThread": false, "hasChannel": true }
        ]);
        let working = handle(&json!({
            "op": "snapshotSelect",
            "input": { "mode": "working", "agentId": "a1", "candidates": candidates }
        }))
        .unwrap();
        assert_eq!(working, json!({ "value": 1 }));

        let tasks = handle(&json!({
            "op": "snapshotSelect",
            "input": { "mode": "taskList", "agentId": "a1", "candidates": candidates }
        }))
        .unwrap();
        assert_eq!(tasks["value"].as_array().unwrap().len(), 1);
    }

    #[test]
    fn retain_scope_guard_window_and_text_size_behave_consistently() {
        assert_eq!(
            handle(&json!({
                "op": "retainChoice",
                "input": { "threadId": "th1", "hasExecution": true }
            }))
            .unwrap(),
            json!({ "value": "execution" })
        );
        assert_eq!(
            handle(&json!({
                "op": "registerGuard",
                "input": { "forgotten": false, "ownsThread": false }
            }))
            .unwrap(),
            json!({ "value": true })
        );
        assert_eq!(
            handle(&json!({
                "op": "windowSource",
                "input": { "hasCached": true, "threadMatches": true, "anyOmitted": false }
            }))
            .unwrap(),
            json!({ "useCached": true })
        );
        assert_eq!(
            handle(&json!({
                "op": "textSize",
                "count": 3,
                "textLengths": [10, 20, 5]
            }))
            .unwrap(),
            json!({ "value": 38 })
        );
    }
}
