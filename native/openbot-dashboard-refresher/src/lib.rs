use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_bool(value: &Value, key: &str) -> Option<bool> {
    value.get(key).and_then(Value::as_bool)
}

fn field_opt_str(value: &Value, key: &str) -> Option<Option<String>> {
    match value.get(key) {
        Some(Value::Null) | None => Some(None),
        Some(Value::String(text)) => Some(Some(text.clone())),
        _ => None,
    }
}

fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

fn js_trim(text: &str) -> &str {
    let bytes = text.as_bytes();
    let mut start = 0;
    let mut end = bytes.len();
    while start < end && is_space(bytes[start]) {
        start += 1;
    }
    while end > start && is_space(bytes[end - 1]) {
        end -= 1;
    }
    &text[start..end]
}

fn clip_value(text: &str, limit: f64) -> String {
    if text.chars().count() as f64 > limit {
        text.chars().take(limit as usize).collect()
    } else {
        text.to_string()
    }
}

fn split_lines(text: &str) -> Vec<&str> {
    let mut pieces: Vec<&str> = text.split('\n').collect();
    let keep = pieces.len().saturating_sub(1);
    for piece in &mut pieces[..keep] {
        if let Some(stripped) = piece.strip_suffix('\r') {
            *piece = stripped;
        }
    }
    pieces
}

fn dr_op_sync_actions(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut slots_by_id: std::collections::HashMap<String, (String, Option<f64>)> =
        std::collections::HashMap::new();
    if let Some(slots) = record.get("slots").and_then(Value::as_array) {
        for slot in slots {
            let card_id = slot
                .get("cardId")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let command = slot
                .get("command")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            let every = slot.get("everySeconds").and_then(Value::as_f64);
            slots_by_id.insert(card_id, (command, every));
        }
    }
    let mut actions: Vec<Value> = Vec::new();
    if let Some(cards) = record.get("cards").and_then(Value::as_array) {
        for card in cards {
            let has_refresh = card.get("hasRefresh") == Some(&Value::Bool(true));
            let command = card.get("command").and_then(Value::as_str);
            if !has_refresh || command.is_none() {
                actions.push(Value::String("absent".to_string()));
                continue;
            }
            let card_id = card.get("id").and_then(Value::as_str).unwrap_or("");
            let every = card.get("everySeconds").and_then(Value::as_f64);
            let same_slot = slots_by_id.get(card_id).is_some_and(|(slot_command, slot_every)| {
                slot_command == command.unwrap_or("") && *slot_every == every
            });
            actions.push(Value::String(
                if same_slot {
                    "presentSkip".to_string()
                } else {
                    "presentSet".to_string()
                },
            ));
        }
    }
    let mut out = Map::new();
    out.insert("actions".to_string(), Value::Array(actions));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "dashboardSyncActions" => dr_op_sync_actions(&request),
        "commandEnvironment" => {
            let entries = request
                .get("entries")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let path = field_opt_str(&request, "path").ok_or_else(|| "invalidRequest".to_string())?;
            let mut kept: Vec<(String, Option<String>)> = Vec::new();
            for entry in entries {
                let name = field_str(entry, "name").ok_or_else(|| "invalidRequest".to_string())?;
                if name == "ELECTRON_RUN_AS_NODE" || name.starts_with("OPENBOT_DEV_") {
                    continue;
                }
                let value = match entry.get("value") {
                    Some(Value::String(text)) => Some(text.clone()),
                    _ => None,
                };
                kept.push((name.to_string(), value));
            }
            if let Some(path_text) = path.filter(|text| !text.is_empty()) {
                if let Some(existing) = kept.iter_mut().find(|(name, _)| name == "PATH") {
                    existing.1 = Some(path_text);
                } else {
                    kept.push(("PATH".to_string(), Some(path_text)));
                }
            }
            let mut result = Map::new();
            result.insert(
                "entries".to_string(),
                Value::Array(
                    kept.into_iter()
                        .map(|(name, value)| {
                            let mut item = Map::new();
                            item.insert("name".to_string(), Value::String(name));
                            item.insert(
                                "value".to_string(),
                                value.map_or(Value::Null, Value::String),
                            );
                            Value::Object(item)
                        })
                        .collect(),
                ),
            );
            Ok(Value::Object(result))
        }
        "commandFailureKind" => {
            let range_error = field_bool(&request, "rangeError").ok_or_else(|| "invalidRequest".to_string())?;
            let code_string = field_opt_str(&request, "codeString").ok_or_else(|| "invalidRequest".to_string())?;
            let code_is_number = field_bool(&request, "codeIsNumber").ok_or_else(|| "invalidRequest".to_string())?;
            let killed = field_bool(&request, "killed").ok_or_else(|| "invalidRequest".to_string())?;
            let kind = if range_error || code_string.as_deref() == Some("ERR_CHILD_PROCESS_STDIO_MAXBUFFER") {
                "output"
            } else if killed {
                "timeout"
            } else if code_is_number {
                "exit"
            } else {
                "start"
            };
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(kind.to_string()));
            Ok(Value::Object(result))
        }
        "clip" => {
            let text = field_str(&request, "text").ok_or_else(|| "invalidRequest".to_string())?;
            let limit = request
                .get("limit")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            if limit < 0.0 {
                return Err("invalidRequest".to_string());
            }
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(clip_value(text, limit)));
            Ok(Value::Object(result))
        }
        "cardBody" => {
            let output = field_str(&request, "output").ok_or_else(|| "invalidRequest".to_string())?;
            let chart_source = field_str(&request, "chartSource").ok_or_else(|| "invalidRequest".to_string())?;
            let previous = request.get("previous").ok_or_else(|| "invalidRequest".to_string())?;
            let previous_kind = field_str(previous, "kind").ok_or_else(|| "invalidRequest".to_string())?;
            let previous_caption = match previous.get("caption") {
                Some(Value::String(text)) => Some(text.clone()),
                _ => None,
            };
            let stat_value_limit = request
                .get("statValueLimit")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let stat_caption_limit = request
                .get("statCaptionLimit")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let text_limit = request
                .get("textLimit")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let body: Option<Value> = match previous_kind {
                "chart" => {
                    let source = js_trim(chart_source);
                    if source.is_empty() {
                        None
                    } else {
                        let mut item = Map::new();
                        item.insert("kind".to_string(), Value::String("chart".to_string()));
                        item.insert("source".to_string(), Value::String(source.to_string()));
                        Some(Value::Object(item))
                    }
                }
                "stat" => {
                    let lines: Vec<&str> = split_lines(output)
                        .iter()
                        .map(|line| js_trim(line))
                        .filter(|line| !line.is_empty())
                        .collect();
                    let Some(value) = lines.first() else {
                        return Ok({
                            let mut result = Map::new();
                            result.insert("value".to_string(), Value::Null);
                            Value::Object(result)
                        });
                    };
                    let shown_value = clip_value(value, stat_value_limit);
                    let shown = match lines.get(1) {
                        Some(caption) => Some(clip_value(caption, stat_caption_limit)),
                        None => previous_caption.clone(),
                    };
                    let mut item = Map::new();
                    item.insert("kind".to_string(), Value::String("stat".to_string()));
                    item.insert("value".to_string(), Value::String(shown_value));
                    if let Some(caption) = shown {
                        item.insert("caption".to_string(), Value::String(caption));
                    }
                    Some(Value::Object(item))
                }
                "text" => {
                    let text = js_trim(output);
                    if text.is_empty() {
                        None
                    } else {
                        let mut item = Map::new();
                        item.insert("kind".to_string(), Value::String("text".to_string()));
                        item.insert(
                            "text".to_string(),
                            Value::String(clip_value(text, text_limit)),
                        );
                        Some(Value::Object(item))
                    }
                }
                _ => None,
            };
            let mut result = Map::new();
            result.insert("value".to_string(), body.unwrap_or(Value::Null));
            Ok(Value::Object(result))
        }
        "backoff" => {
            let every_seconds = request
                .get("everySeconds")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let failures = request
                .get("failures")
                .and_then(Value::as_i64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let max_ms = request
                .get("maxMs")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            if !every_seconds.is_finite() || !max_ms.is_finite() || failures < 0 {
                return Err("invalidRequest".to_string());
            }
            let interval = every_seconds * 1000.0;
            let value = (interval * 2f64.powi(failures as i32)).min(interval.max(max_ms));
            let number = serde_json::Number::from_f64(value).ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Number(number));
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_dashboard_refresher_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_dashboard_refresher_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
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
