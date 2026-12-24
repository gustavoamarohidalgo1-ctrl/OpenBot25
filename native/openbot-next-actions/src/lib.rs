use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn next_actions(nodes: &[Value]) -> Result<Value, String> {
    let mut due: Vec<String> = Vec::new();
    let mut this_round: Vec<String> = Vec::new();
    let mut actions: Vec<Value> = Vec::new();
    for node in nodes {
        let Some(record) = node.as_object() else {
            return Err("invalidRequest".to_string());
        };
        let node_id = record
            .get("nodeId")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?
            .to_string();
        let flag = |key: &str| record.get(key).and_then(Value::as_bool) == Some(true);
        if flag("open") {
            continue;
        }
        let has_current = flag("hasCurrent");
        let ahead: Vec<Value> = record
            .get("ahead")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let edge_flag = |edge: &Value, key: &str| -> bool {
            edge.as_object()
                .and_then(|record| record.get(key))
                .and_then(Value::as_bool)
                == Some(true)
        };
        let edge_from = |edge: &Value| -> String {
            edge.as_object()
                .and_then(|record| record.get("from"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        let next_pass = flag("backFresh");
        let input_changes = ahead.iter().any(|edge| {
            edge_flag(edge, "newer") || this_round.contains(&edge_from(edge))
        });
        if has_current && !next_pass && !input_changes {
            continue;
        }
        due.push(node_id.clone());
        if !has_current || input_changes {
            this_round.push(node_id.clone());
        }
        let blocked = ahead.iter().any(|edge| {
            due.contains(&edge_from(edge)) || edge_flag(edge, "waiting")
        });
        if blocked {
            continue;
        }
        let outside = flag("outside");
        let answered = flag("answered");
        if !answered && (!ahead.is_empty() || outside) {
            let mut action = Map::new();
            action.insert("nodeId".to_string(), Value::String(node_id));
            action.insert("action".to_string(), Value::String("skip".to_string()));
            actions.push(Value::Object(action));
            continue;
        }
        let mut action = Map::new();
        action.insert("nodeId".to_string(), Value::String(node_id));
        action.insert("action".to_string(), Value::String("run".to_string()));
        action.insert(
            "inputs".to_string(),
            record.get("inputs").cloned().unwrap_or(Value::Array(Vec::new())),
        );
        actions.push(Value::Object(action));
    }
    Ok(Value::Array(actions))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "nextActionsAll" => {
            let nodes = request
                .get("nodes")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(next_actions(nodes)?)
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_next_actions_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_next_actions_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
