use indexmap::IndexSet;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn object(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
}

fn text_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    input.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn array_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a Vec<Value>, String> {
    input.get(key).and_then(Value::as_array).ok_or_else(invalid)
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    let value = match op {
        "agentMemoryStoreState.buildSearchQuery" => {
            let tokens = array_field(input, "tokens")?;
            let mut clauses = IndexSet::new();
            for item in tokens {
                let Some(token) = item.as_str() else {
                    continue;
                };
                let chars: Vec<char> = token.chars().collect();
                clauses.insert(format!("\"{token}\""));
                if chars.len() >= 6 {
                    let prefix_len = 4usize.max(chars.len() - 3);
                    let prefix: String = chars[..prefix_len].iter().collect();
                    clauses.insert(format!("\"{prefix}\"*"));
                }
            }
            let joined: Vec<String> = clauses.into_iter().collect();
            Value::String(joined.join(" OR "))
        }
        "agentMemoryStoreState.planInclusions" => {
            let changes = array_field(input, "changes")?;
            let selections = array_field(input, "selections")?;
            let actor = text_field(input, "actor")?;
            if changes.len() > 25 {
                json!({
                    "ok": false,
                    "code": "conflict",
                    "messageKey": "error.backend.memorySelectionConflict"
                })
            } else {
                let mut by_id: HashMap<&str, &Map<String, Value>> = HashMap::new();
                for entry in selections {
                    if let Some(record) = entry.as_object()
                        && let Some(memory_id) = record.get("memoryId").and_then(Value::as_str)
                    {
                        by_id.insert(memory_id, record);
                    }
                }
                let mut seen = HashSet::new();
                let mut updates: Vec<Value> = Vec::new();
                let mut updated_inclusions: HashMap<&str, String> = HashMap::new();
                let mut error: Option<Value> = None;
                for item in changes {
                    let change = object(item)?;
                    let memory_id = text_field(change, "memoryId")?;
                    let expected_revision = change
                        .get("expectedRevision")
                        .and_then(Value::as_f64)
                        .ok_or_else(invalid)?;
                    let requested = text_field(change, "inclusion")?;
                    let Some(current) = by_id.get(memory_id) else {
                        error = Some(json!({
                            "ok": false,
                            "code": "conflict",
                            "messageKey": "error.backend.memorySelectionConflict"
                        }));
                        break;
                    };
                    let current_rev = current
                        .get("revision")
                        .and_then(Value::as_f64)
                        .ok_or_else(invalid)?;
                    if current_rev != expected_revision || !seen.insert(memory_id) {
                        error = Some(json!({
                            "ok": false,
                            "code": "conflict",
                            "messageKey": "error.backend.memorySelectionConflict"
                        }));
                        break;
                    }
                    let user_controlled = current
                        .get("userControlled")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    if actor == "agent" && (user_controlled || requested == "automatic") {
                        error = Some(json!({
                            "ok": false,
                            "code": "user-controlled",
                            "messageKey": "error.backend.memorySelectionUserControlled"
                        }));
                        break;
                    }
                    let current_inclusion = current
                        .get("inclusion")
                        .and_then(Value::as_str)
                        .ok_or_else(invalid)?;
                    let next_inclusion = if requested == "automatic" {
                        current_inclusion
                    } else {
                        requested
                    };
                    let next_user_controlled = actor == "user" && requested != "automatic";
                    updated_inclusions.insert(memory_id, next_inclusion.to_string());
                    updates.push(json!({
                        "memoryId": memory_id,
                        "inclusion": next_inclusion,
                        "userControlled": next_user_controlled,
                        "revision": current_rev + 1.0,
                    }));
                }
                if let Some(err) = error {
                    err
                } else {
                    let mut essential_ids = Vec::new();
                    for entry in selections {
                        if let Some(record) = entry.as_object()
                            && let Some(memory_id) = record.get("memoryId").and_then(Value::as_str)
                        {
                            let inclusion = updated_inclusions
                                .get(memory_id)
                                .map(String::as_str)
                                .or_else(|| record.get("inclusion").and_then(Value::as_str))
                                .unwrap_or("");
                            if inclusion == "essential" {
                                essential_ids.push(Value::String(memory_id.to_string()));
                            }
                        }
                    }
                    json!({
                        "ok": true,
                        "updates": updates,
                        "essentialIds": essential_ids,
                    })
                }
            }
        }
        "agentMemoryStoreState.mergeSelections" => {
            let source = input.get("source").unwrap_or(&Value::Null);
            let target = input.get("target").unwrap_or(&Value::Null);
            let (Some(src), Some(dst)) = (source.as_object(), target.as_object()) else {
                return value_result(json!({
                    "ok": false,
                    "code": "missing",
                    "messageKey": "error.backend.memoryGone"
                }));
            };
            let src_user = src
                .get("userControlled")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let dst_user = dst
                .get("userControlled")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            let src_inc = src.get("inclusion").and_then(Value::as_str).unwrap_or("");
            let dst_inc = dst.get("inclusion").and_then(Value::as_str).unwrap_or("");
            if src_user && dst_user && src_inc != dst_inc {
                json!({
                    "ok": false,
                    "code": "conflict",
                    "messageKey": "error.backend.memorySelectionConflict"
                })
            } else if dst_user {
                json!({ "ok": true, "merged": target })
            } else if src_user {
                let mut merged = src.clone();
                if let Some(target_id) = dst.get("memoryId").cloned() {
                    merged.insert("memoryId".to_string(), target_id);
                }
                json!({ "ok": true, "merged": Value::Object(merged) })
            } else {
                let mut merged = dst.clone();
                let next_inc = if src_inc == "essential" {
                    "essential"
                } else {
                    dst_inc
                };
                merged.insert("inclusion".to_string(), Value::String(next_inc.to_string()));
                json!({ "ok": true, "merged": Value::Object(merged) })
            }
        }
        _ => return Err(invalid()),
    };

    value_result(value)
}
