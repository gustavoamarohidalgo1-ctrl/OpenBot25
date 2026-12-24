use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn oldest_removal(ids: &[Value], bytes_list: &[Value], kept_by_count: &[Value], excess: f64) -> Result<Value, String> {
    let mut id_texts: Vec<String> = Vec::new();
    for item in ids {
        let Some(text) = item.as_str() else {
            return Err("invalidRequest".to_string());
        };
        id_texts.push(text.to_string());
    }
    let mut removed: Vec<String> = Vec::new();
    for count in 1..=id_texts.len() {
        let kept: Vec<String> = kept_by_count
            .get(count - 1)
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.as_str().map(|text| text.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        removed = id_texts[..count]
            .iter()
            .filter(|id| !kept.iter().any(|known| known == *id))
            .cloned()
            .collect();
        let mut total = 0.0f64;
        for (position, id) in id_texts.iter().enumerate().take(count) {
            if removed.iter().any(|known| known == id) {
                total += bytes_list.get(position).and_then(Value::as_f64).unwrap_or(0.0);
            }
        }
        if total >= excess {
            break;
        }
    }
    Ok(Value::Array(
        removed.into_iter().map(Value::String).collect::<Vec<Value>>(),
    ))
}

fn snapshot_bytes(base: f64, sizes: &[f64]) -> f64 {
    let mut total = base;
    for size in sizes {
        total += *size;
    }
    if !sizes.is_empty() {
        total -= 1.0;
    }
    total
}

fn bounded_decision(input: &Map<String, Value>) -> Result<Value, String> {
    let messages_value = input
        .get("messages")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut ids: Vec<String> = Vec::new();
    let mut actives: Vec<bool> = Vec::new();
    let mut sizes: Vec<f64> = Vec::new();
    for message in messages_value {
        let Some(record) = message.as_object() else {
            return Err("invalidRequest".to_string());
        };
        ids.push(
            record
                .get("id")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?
                .to_string(),
        );
        actives.push(record.get("active").and_then(Value::as_bool).unwrap_or(false));
        sizes.push(record.get("bytes").and_then(Value::as_f64).unwrap_or(0.0));
    }
    let outside_ids: Vec<String> = input
        .get("outsideIds")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(|text| text.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let _message_limit = input
        .get("messageLimit")
        .and_then(Value::as_f64)
        .ok_or_else(|| "invalidRequest".to_string())?
        .max(0.0) as usize;
    let cache_limit = input
        .get("cacheLimit")
        .and_then(Value::as_f64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let base_bytes = input
        .get("baseBytes")
        .and_then(Value::as_f64)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let completed_ids: Vec<String> = input
        .get("completedIds")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(|text| text.to_string()))
                .collect()
        })
        .ok_or_else(|| "invalidRequest".to_string())?;
    let recent_ids: Vec<String> = input
        .get("recentIds")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(|text| text.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let kept_by_count: Vec<Vec<String>> = input
        .get("keptByCount")
        .and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .map(|row| {
                    row.as_array()
                        .map(|items| {
                            items
                                .iter()
                                .filter_map(|item| item.as_str().map(|text| text.to_string()))
                                .collect::<Vec<String>>()
                        })
                        .unwrap_or_default()
                })
                .collect()
        })
        .unwrap_or_default();
    let index_of = |id: &str| ids.iter().position(|candidate| candidate == id);
    let bytes_of = |id: &str| -> f64 {
        match index_of(id) {
            Some(position) => sizes[position],
            None => 0.0,
        }
    };
    let active_ids: Vec<String> = ids
        .iter()
        .zip(actives.iter())
        .filter(|(_, active)| **active)
        .map(|(id, _)| id.clone())
        .collect();
    let all_completed: Vec<String> = ids
        .iter()
        .zip(actives.iter())
        .filter(|(_, active)| !**active)
        .map(|(id, _)| id.clone())
        .collect();
    let inside_window: Vec<String> = if outside_ids.is_empty() {
        all_completed.clone()
    } else {
        all_completed
            .iter()
            .filter(|id| !outside_ids.iter().any(|outside| outside == *id))
            .cloned()
            .collect()
    };
    let _ = inside_window.len();
    let mut completed = completed_ids.clone();
    let completed_sizes: Vec<f64> = completed.iter().map(|id| bytes_of(id)).collect();
    let mut bytes = snapshot_bytes(base_bytes, &completed_sizes);
    if bytes > cache_limit {
        let excess = bytes - cache_limit;
        let mut removed: Vec<String> = Vec::new();
        for count in 1..=completed.len() {
            let kept_ids = kept_by_count.get(count - 1).cloned().unwrap_or_default();
            removed = completed[..count]
                .iter()
                .filter(|id| !kept_ids.iter().any(|kept| kept == *id))
                .cloned()
                .collect();
            let removed_bytes: f64 = removed.iter().map(|id| bytes_of(id)).sum();
            if removed_bytes >= excess {
                break;
            }
        }
        completed.retain(|id| !removed.iter().any(|gone| gone == id));
        let final_sizes: Vec<f64> = completed.iter().map(|id| bytes_of(id)).collect();
        bytes = snapshot_bytes(base_bytes, &final_sizes);
    }
    let retained_all = completed.len() == all_completed.len()
        && completed.len() + active_ids.len() == ids.len();
    let retained_set: Vec<String> = {
        let mut joined = completed.clone();
        joined.extend(active_ids.iter().cloned());
        joined
    };
    let retained_ids: Vec<String> = ids
        .iter()
        .filter(|id| retained_set.iter().any(|kept| kept == *id))
        .cloned()
        .collect();
    let omitted_ids: Vec<String> = ids
        .iter()
        .filter(|id| !retained_set.iter().any(|kept| kept == *id))
        .cloned()
        .collect();
    let outside_window_ids: Vec<String> = completed
        .iter()
        .filter(|id| !recent_ids.iter().any(|recent| recent == *id))
        .cloned()
        .collect();
    let mut out = Map::new();
    out.insert(
        "completedIds".to_string(),
        Value::Array(completed.into_iter().map(Value::String).collect::<Vec<Value>>()),
    );
    out.insert("bytes".to_string(), Value::from(bytes));
    out.insert("retainedAll".to_string(), Value::Bool(retained_all));
    out.insert(
        "retainedIds".to_string(),
        Value::Array(retained_ids.into_iter().map(Value::String).collect::<Vec<Value>>()),
    );
    out.insert(
        "omittedIds".to_string(),
        Value::Array(omitted_ids.into_iter().map(Value::String).collect::<Vec<Value>>()),
    );
    out.insert(
        "outsideWindowIds".to_string(),
        Value::Array(
            outside_window_ids
                .into_iter()
                .map(Value::String)
                .collect::<Vec<Value>>(),
        ),
    );
    Ok(Value::Object(out))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "boundedSnapshotDecision" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(bounded_decision(input)?)
        }
        "oldestRemovalAll" => {
            let ids_value = request
                .get("messageIds")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let bytes_value = request
                .get("bytesList")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let kept_value = request
                .get("keptByCount")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let excess = request
                .get("excessBytes")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(oldest_removal(ids_value, bytes_value, kept_value, excess)?)
        }
        "snapshotBytesAll" => {
            let base_bytes = request
                .get("baseBytes")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let sizes_value = request
                .get("sizes")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut sizes: Vec<f64> = Vec::new();
            for item in sizes_value {
                let Some(number) = item.as_f64() else {
                    return Err("invalidRequest".to_string());
                };
                sizes.push(number);
            }
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Value::from(snapshot_bytes(base_bytes, &sizes)),
            );
            Ok(Value::Object(result))
        }
        "retainedAllCheck" => {
            let completed_count = request
                .get("completedCount")
                .and_then(Value::as_i64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let all_completed_count = request
                .get("allCompletedCount")
                .and_then(Value::as_i64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let active_count = request
                .get("activeCount")
                .and_then(Value::as_i64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let total_count = request
                .get("totalCount")
                .and_then(Value::as_i64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let retained_all = completed_count == all_completed_count
                && completed_count + active_count == total_count;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(retained_all));
            Ok(Value::Object(result))
        }
        "activePartitionAll" => {
            let messages = request
                .get("messages")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut active_ids: Vec<Value> = Vec::new();
            let mut completed_ids: Vec<Value> = Vec::new();
            for message in messages {
                let Some(record) = message.as_object() else {
                    return Err("invalidRequest".to_string());
                };
                let Some(id) = record.get("id").and_then(Value::as_str) else {
                    return Err("invalidRequest".to_string());
                };
                if record.get("active").and_then(Value::as_bool) == Some(true) {
                    active_ids.push(Value::String(id.to_string()));
                } else {
                    completed_ids.push(Value::String(id.to_string()));
                }
            }
            let mut out = Map::new();
            out.insert("activeIds".to_string(), Value::Array(active_ids));
            out.insert("completedIds".to_string(), Value::Array(completed_ids));
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Object(out));
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_bounded_conversation_snapshot_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_bounded_conversation_snapshot_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
