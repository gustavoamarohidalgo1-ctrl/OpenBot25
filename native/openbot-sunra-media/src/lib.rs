use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_bool(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn string_result(value: &str) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value.to_string()));
    Ok(Value::Object(result))
}

fn nullable_result(value: Option<String>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        value.map_or(Value::Null, Value::String),
    );
    Ok(Value::Object(result))
}

fn slice_utf16(text: &str, limit: usize) -> Result<String, String> {
    let units: Vec<u16> = text.encode_utf16().take(limit).collect();
    let decoded: Result<String, _> = std::char::decode_utf16(units.iter().copied()).collect();
    decoded.map_err(|_| invalid())
}

fn price_value(value: Option<&Value>) -> Option<f64> {
    let number = value.and_then(Value::as_f64)?;
    if number.is_finite() && number >= 0.0 {
        Some(number)
    } else {
        None
    }
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "failureKind" => {
            let text = field_str(&request, "text");
            let lowered = text.unwrap_or("").to_lowercase();
            let insufficient = lowered.contains("insufficient balance") || lowered.contains("insufficient_credits") || lowered.contains("insufficient credits");
            let requires_plan = {
                let mut found = false;
                let mut from = 0usize;
                while let Some(at) = lowered[from..].find("require") {
                    let after = from + at + "require".len();
                    let rest = &lowered[after..];
                    let rest = rest.strip_prefix('s').unwrap_or(rest);
                    if let Some(rest) = rest.strip_prefix(' ') {
                        let rest = rest.strip_prefix("a ").unwrap_or(rest);
                        if rest.starts_with("plan") {
                            found = true;
                        }
                    }
                    from = after;
                }
                found
            };
            let kind = if text.is_some() && insufficient {
                "credits"
            } else if text.is_some()
                && (lowered.contains("subscription") || requires_plan)
            {
                "plan"
            } else if text.is_some() {
                "failed"
            } else {
                "generic"
            };
            string_result(kind)
        }
        "projectRequestId" => {
            let team = field_str(&request, "team").ok_or_else(invalid)?;
            let slug: String = team
                .chars()
                .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '_' || *ch == '-')
                .collect();
            let full = format!("openbot-project-{slug}");
            let sliced = slice_utf16(&full, 128)?;
            string_result(&sliced)
        }
        "headersFilter" => {
            let entries = request.get("entries").and_then(Value::as_array).ok_or_else(invalid)?;
            let mut headers = Map::new();
            for entry in entries {
                let pair = entry.as_array().ok_or_else(invalid)?;
                if pair.len() != 2 {
                    return Err(invalid());
                }
                let name = pair[0].as_str().ok_or_else(invalid)?;
                if let Some(value) = pair[1].as_str() {
                    headers.insert(name.to_string(), Value::String(value.to_string()));
                }
            }
            let mut result = Map::new();
            result.insert("headers".to_string(), Value::Object(headers));
            Ok(Value::Object(result))
        }
        "isMediaHost" => {
            let is_https = field_bool(&request, "isHttps");
            let hostname = field_str(&request, "hostname").unwrap_or("");
            let allowed = request
                .get("allowedHosts")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let trusted = is_https && allowed.iter().any(|item| item.as_str() == Some(hostname));
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(trusted));
            Ok(Value::Object(result))
        }
        "taskIdSelect" => {
            let first = field_str(&request, "taskId");
            let second = field_str(&request, "firstTaskId");
            nullable_result(first.or(second).map(str::to_string))
        }
        "jobStatusKind" => {
            let status = field_str(&request, "status").unwrap_or("").to_uppercase();
            let kind = if matches!(status.as_str(), "COMPLETED" | "SUCCEEDED" | "SUCCESS") {
                "completed"
            } else if matches!(status.as_str(), "FAILED" | "ERROR" | "CANCELLED" | "CANCELED") {
                "failed"
            } else {
                "pending"
            };
            string_result(kind)
        }
        "completedFileIndex" => {
            let candidates = request
                .get("candidates")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let found = candidates.iter().position(|item| {
                item.get("url").and_then(Value::as_str).is_some()
                    && item.get("allowed").and_then(Value::as_bool) == Some(true)
            });
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                found.map_or(Value::Null, |index| Value::from(index as u64)),
            );
            Ok(Value::Object(result))
        }
        "sunraChoices" => {
            let mut choices = Map::new();
            choices.insert(
                "aspect_ratio".to_string(),
                request.get("aspect").cloned().ok_or_else(invalid)?,
            );
            if let Some(resolution) = request.get("resolution").filter(|item| !item.is_null()) {
                choices.insert("resolution".to_string(), resolution.clone());
            }
            let kind = field_str(&request, "kind").unwrap_or("");
            if kind == "video" {
                choices.insert("duration".to_string(), request.get("duration").cloned().ok_or_else(invalid)?);
            }
            if kind == "image"
                && field_bool(&request, "planTransparent")
                && field_bool(&request, "transparent")
            {
                choices.insert("background".to_string(), Value::String("transparent".to_string()));
            }
            let mut result = Map::new();
            result.insert("choices".to_string(), Value::Object(choices));
            Ok(Value::Object(result))
        }
        "fileSelection" => {
            let roles = request.get("roles").and_then(Value::as_array).ok_or_else(invalid)?;
            let names: Vec<&str> = roles.iter().filter_map(Value::as_str).collect();
            if names.len() != roles.len() {
                return Err(invalid());
            }
            let plan_start = field_bool(&request, "planStart");
            let plan_end = field_bool(&request, "planEnd");
            let limit = request.get("references").and_then(Value::as_u64).ok_or_else(invalid)? as usize;
            let start = if plan_start {
                names.iter().position(|role| *role == "first")
            } else {
                None
            };
            let end = if plan_end && start.is_some() {
                names.iter().position(|role| *role == "last")
            } else {
                None
            };
            let references: Vec<Value> = names
                .iter()
                .enumerate()
                .filter(|(_, role)| **role == "reference")
                .take(limit)
                .map(|(index, _)| Value::from(index as u64))
                .collect();
            let mut result = Map::new();
            result.insert(
                "start".to_string(),
                start.map_or(Value::Null, |index| Value::from(index as u64)),
            );
            result.insert(
                "end".to_string(),
                end.map_or(Value::Null, |index| Value::from(index as u64)),
            );
            result.insert("references".to_string(), Value::Array(references));
            Ok(Value::Object(result))
        }
        "creditsSelection" => {
            let mut result = Map::new();
            let member_is_record = field_bool(&request, "memberIsRecord");
            let member_defined = field_bool(&request, "memberDefined");
            let as_balance = |key: &str| -> Option<Value> {
                request
                    .get(key)
                    .and_then(Value::as_f64)
                    .map(|number| serde_json::json!(number))
            };
            let balance = if member_is_record {
                let remaining = request.get("remaining").and_then(Value::as_f64);
                match remaining {
                    None => {
                        result.insert("balance".to_string(), Value::Null);
                        return Ok(Value::Object(result));
                    }
                    Some(remaining) => {
                        let quota = request
                            .get("limit")
                            .and_then(Value::as_f64)
                            .filter(|limit| *limit > 0.0);
                        let mut balance = Map::new();
                        balance.insert("available".to_string(), serde_json::json!(remaining));
                        balance.insert(
                            "quota".to_string(),
                            quota.map_or(Value::Null, |value| serde_json::json!(value)),
                        );
                        Value::Object(balance)
                    }
                }
            } else if member_defined {
                result.insert("balance".to_string(), Value::Null);
                return Ok(Value::Object(result));
            } else {
                let available = as_balance("available").or_else(|| as_balance("balanceAvailable"));
                match available {
                    None => {
                        result.insert("balance".to_string(), Value::Null);
                        return Ok(Value::Object(result));
                    }
                    Some(available) => {
                        let mut balance = Map::new();
                        balance.insert("available".to_string(), available);
                        balance.insert("quota".to_string(), Value::Null);
                        Value::Object(balance)
                    }
                }
            };
            result.insert("balance".to_string(), balance);
            Ok(Value::Object(result))
        }
        "quotedCredits" => {
            let names = request.get("names").and_then(Value::as_array).ok_or_else(invalid)?;
            let names: Vec<&str> = names.iter().filter_map(Value::as_str).collect();
            let records = request.get("records").and_then(Value::as_array).ok_or_else(invalid)?;
            let mut found: Option<f64> = None;
            for record in records {
                let Some(record) = record.as_object() else {
                    continue;
                };
                for name in &names {
                    if let Some(value) = price_value(record.get(*name)) {
                        found = Some(value);
                        break;
                    }
                }
                if found.is_some() {
                    break;
                }
            }
            if found.is_none() {
                found = price_value(request.get("costValue")).or_else(|| price_value(request.get("estimateValue")));
            }
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                found.map_or(Value::Null, |value| serde_json::json!(value)),
            );
            Ok(Value::Object(result))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_sunra_media_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_sunra_media_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
