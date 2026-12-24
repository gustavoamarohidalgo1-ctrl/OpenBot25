use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "listedToolsPicks" => {
            let members = request
                .get("members")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let mut seen: Vec<String> = Vec::new();
            let mut picks: Vec<Value> = Vec::new();
            for (member_index, member) in members.iter().enumerate() {
                let tools = member.as_array().ok_or_else(invalid)?;
                for (tool_index, tool) in tools.iter().enumerate() {
                    let name = tool.as_str().ok_or_else(invalid)?;
                    if !seen.iter().any(|existing| existing == name) {
                        seen.push(name.to_string());
                        picks.push(Value::Array(vec![
                            Value::from(member_index as u64),
                            Value::from(tool_index as u64),
                        ]));
                    }
                }
            }
            let mut result = Map::new();
            result.insert("picks".to_string(), Value::Array(picks));
            Ok(Value::Object(result))
        }
        "rpcMethodsClassify" => {
            let messages = request
                .get("messages")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let mut labels: Vec<Value> = Vec::new();
            for message in messages {
                let has_method = message.get("hasMethod").and_then(Value::as_bool).unwrap_or(false);
                if !has_method {
                    labels.push(Value::String("response".to_string()));
                    continue;
                }
                let method = message.get("method").and_then(Value::as_str).ok_or_else(invalid)?;
                let valid = (1..=64).contains(&method.len())
                    && method
                        .chars()
                        .next()
                        .is_some_and(|ch| ch.is_ascii_alphabetic())
                    && method
                        .chars()
                        .all(|ch| ch.is_ascii_alphabetic() || ch == '/' || ch == '_');
                labels.push(Value::String(if valid { method.to_string() } else { "other".to_string() }));
            }
            let mut result = Map::new();
            result.insert("labels".to_string(), Value::Array(labels));
            Ok(Value::Object(result))
        }
        "describeExchange" => {
            let at = request.get("at").and_then(Value::as_i64).ok_or_else(invalid)?;
            let from = request.get("from").and_then(Value::as_i64).ok_or_else(invalid)?;
            let http_method = request
                .get("httpMethod")
                .and_then(Value::as_str)
                .ok_or_else(invalid)?;
            let methods = request
                .get("methods")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let method_text = if methods.is_empty() {
                "-".to_string()
            } else {
                methods
                    .iter()
                    .map(|item| item.as_str().ok_or_else(invalid))
                    .collect::<Result<Vec<_>, String>>()?
                    .join(",")
            };
            let closed_at = request.get("closedAt").and_then(Value::as_i64);
            let status = request.get("status").and_then(Value::as_i64);
            let outcome = match closed_at {
                None => "open".to_string(),
                Some(closed) => format!(
                    "{} in {}ms",
                    status.map_or_else(|| "aborted".to_string(), |value| value.to_string()),
                    closed - at
                ),
            };
            let current = request.get("current").and_then(Value::as_bool).unwrap_or(false);
            let suffix = if current { "" } else { " old-token" };
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Value::String(format!("{}ms {} {} {}{suffix}", at - from, http_method, method_text, outcome)),
            );
            Ok(Value::Object(result))
        }
        "exchangeSkeleton" => {
            let at = request.get("at").and_then(Value::as_i64).ok_or_else(invalid)?;
            let http_method = request
                .get("httpMethod")
                .and_then(Value::as_str)
                .ok_or_else(invalid)?;
            let current = request.get("current").and_then(Value::as_bool).unwrap_or(false);
            let mut exchange = Map::new();
            exchange.insert("at".to_string(), Value::from(at));
            exchange.insert("httpMethod".to_string(), Value::String(http_method.to_string()));
            exchange.insert("rpcMethods".to_string(), Value::Array(Vec::new()));
            exchange.insert("current".to_string(), Value::Bool(current));
            exchange.insert("status".to_string(), Value::Null);
            exchange.insert("closedAt".to_string(), Value::Null);
            let mut result = Map::new();
            result.insert("exchange".to_string(), Value::Object(exchange));
            Ok(Value::Object(result))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_local_mcp_bridge_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_local_mcp_bridge_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
        Err(_) => serde_json::json!({ "ok": false, "code": "internal".to_string() }).to_string(),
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
