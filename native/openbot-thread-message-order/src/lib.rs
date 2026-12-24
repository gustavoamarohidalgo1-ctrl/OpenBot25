use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "refreshOrderSql" => {
            let filter_text = request.get("filter").and_then(Value::as_str).unwrap_or("").to_string();
            let mut result = String::new();
            result.push_str("WITH ranked AS (\n  SELECT message_id, created_at, ordinal, NULLIF(turn_id, '') AS turn, ");
            result.push_str("CASE\n      WHEN author = 'user' THEN 0\n      WHEN author = 'assistant' THEN CASE WHEN item_type IN ('commentary', 'plan') THEN 1 ELSE 3 END\n      WHEN json_extract(message_json, '$.exchange.direction') = 'incoming' THEN 0\n      ELSE 2\n    END");
            result.push_str(" AS role_rank,\n    ");
            result.push_str("json_extract(message_json, '$.steered') IS 1");
            result.push_str(" AS steered, item_type = 'question_prompt' AS question\n  FROM projection_thread_messages WHERE thread_id = $thread ");
            result.push_str(&filter_text);
            result.push_str("\n), steers AS (\n  SELECT *, role_rank = 0 AND created_at > CASE WHEN steered THEN MIN(created_at) OVER (PARTITION BY turn)\n    ELSE MIN(CASE WHEN question THEN created_at END) OVER (PARTITION BY turn) END AS late_steer\n  FROM ranked\n), keyed AS (\n  SELECT message_id,\n    CASE WHEN turn IS NULL THEN created_at ELSE MIN(created_at) OVER turn_by_time END AS group_start,\n    CASE WHEN turn IS NULL THEN ordinal ELSE FIRST_VALUE(ordinal) OVER turn_by_time END AS group_first,\n    CASE WHEN turn IS NULL THEN 'message:' || message_id ELSE 'turn:' || turn END AS group_id,\n    CASE WHEN turn IS NULL THEN 0\n      WHEN SUM(role_rank = 0) OVER turn_by_time >= 2 OR SUM(late_steer) OVER turn_by_time >= 1 THEN 4\n      ELSE role_rank END AS turn_rank\n  FROM steers\n  WINDOW turn_by_time AS (PARTITION BY turn ORDER BY created_at, ordinal)\n)\nUPDATE projection_thread_messages AS message\nSET group_start = keyed.group_start, group_first = keyed.group_first,\n  group_id = keyed.group_id, turn_rank = keyed.turn_rank\nFROM keyed\nWHERE message.thread_id = $thread AND message.message_id = keyed.message_id\n  AND (message.group_start, message.group_first, message.group_id, message.turn_rank)\n    IS NOT (keyed.group_start, keyed.group_first, keyed.group_id, keyed.turn_rank)");
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(result));
            Ok(Value::Object(out))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_thread_message_order_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_thread_message_order_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
