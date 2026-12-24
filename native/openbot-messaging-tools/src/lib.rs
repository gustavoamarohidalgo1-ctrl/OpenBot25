use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const HISTORY_MESSAGE_CHARACTERS: usize = 2_000;
const HISTORY_CHARACTERS: usize = 24_000;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn string_field(parent: &Value, name: &str) -> Result<String, String> {
    match parent.get(name) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn nullable_string_field(parent: &Value, name: &str) -> Result<Option<String>, String> {
    match parent.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(invalid()),
    }
}

struct InputMessage {
    id: String,
    author_name: String,
    text: String,
    sent_at: String,
    files: Vec<(String, Option<String>)>,
    direction: Option<String>,
}

fn input_messages(request: &Value) -> Result<Vec<InputMessage>, String> {
    let raw = match request.get("messages") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut out = Vec::with_capacity(raw.len());
    for item in raw {
        let id = string_field(item, "id")?;
        let author_name = string_field(item, "authorName")?;
        let text = string_field(item, "text")?;
        let sent_at = string_field(item, "sentAt")?;
        let mut files: Vec<(String, Option<String>)> = Vec::new();
        match item.get("files") {
            None | Some(Value::Null) => {}
            Some(Value::Array(file_items)) => {
                for file in file_items {
                    let name = string_field(file, "name")?;
                    let path = nullable_string_field(file, "path")?;
                    files.push((name, path.filter(|value| !value.is_empty())));
                }
            }
            Some(_) => return Err(invalid()),
        }
        let direction = nullable_string_field(item, "direction")?
            .filter(|value| !value.is_empty());
        if let Some(value) = direction.as_deref()
            && value != "incoming" && value != "outgoing" {
                return Err(invalid());
            }
        out.push(InputMessage {
            id,
            author_name,
            text,
            sent_at,
            files,
            direction,
        });
    }
    Ok(out)
}

fn mapped_files(files: &[(String, Option<String>)]) -> Vec<Value> {
    let mut out = Vec::with_capacity(files.len());
    for (name, path) in files {
        let mut entry = Map::new();
        entry.insert("name".to_string(), Value::String(name.clone()));
        if let Some(path_value) = path {
            entry.insert("path".to_string(), Value::String(path_value.clone()));
        }
        out.push(Value::Object(entry));
    }
    out
}

fn bounded_history(request: &Value) -> Result<Value, String> {
    let messages = input_messages(request)?;
    let mut kept: Vec<Value> = Vec::new();
    let mut characters: usize = 0;
    for message in messages.iter().rev() {
        let text_chars: Vec<char> = message.text.chars().collect();
        let text = if text_chars.len() > HISTORY_MESSAGE_CHARACTERS {
            let mut truncated: String = text_chars[..HISTORY_MESSAGE_CHARACTERS].iter().collect();
            truncated.push('…');
            truncated
        } else {
            message.text.clone()
        };
        let files = mapped_files(&message.files);
        let files_json = serde_json::to_string(&Value::Array(files.clone())).map_err(|_| invalid())?;
        characters += message.id.chars().count() + text.chars().count() + message.author_name.chars().count() + files_json.chars().count();
        if characters > HISTORY_CHARACTERS {
            break;
        }
        let mut entry = Map::new();
        entry.insert("id".to_string(), Value::String(message.id.clone()));
        entry.insert("author".to_string(), Value::String(message.author_name.clone()));
        entry.insert("sentAt".to_string(), Value::String(message.sent_at.clone()));
        entry.insert("text".to_string(), Value::String(text));
        if !files.is_empty() {
            entry.insert("files".to_string(), Value::Array(files));
        }
        if let Some(direction) = message.direction.clone() {
            entry.insert("direction".to_string(), Value::String(direction));
        }
        kept.push(Value::Object(entry));
    }
    kept.reverse();
    let mut result = Map::new();
    result.insert("messages".to_string(), Value::Array(kept));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "boundedHistory" => bounded_history(&request),
        "redactEmbed" => {
            let embed = request.get("embed").and_then(Value::as_object).cloned().unwrap_or_default();
            let redacted = request.get("redacted").and_then(Value::as_object).cloned().unwrap_or_default();
            let text_of = |source: &Map<String, Value>, key: &str| -> String {
                source.get(key).and_then(Value::as_str).unwrap_or("").to_string()
            };
            let null_or_text = |source: &Map<String, Value>, key: &str| -> Value {
                match source.get(key) {
                    Some(Value::String(text)) => Value::String(text.clone()),
                    _ => Value::Null,
                }
            };
            let sub_object = |key: &str, mapped: Vec<(String, Value)>| -> Value {
                match embed.get(key) {
                    Some(Value::Object(_)) => {
                        let mut object = Map::new();
                        for (field, value) in mapped {
                            object.insert(field, value);
                        }
                        Value::Object(object)
                    }
                    _ => Value::Null,
                }
            };
            let fields_value: Value = match embed.get("fields").and_then(Value::as_array) {
                Some(fields) => Value::Array(
                    fields
                        .iter()
                        .enumerate()
                        .map(|(index, field_value)| {
                            let redacted_field = redacted
                                .get("fields")
                                .and_then(Value::as_array)
                                .and_then(|items| items.get(index))
                                .and_then(Value::as_object)
                                .cloned()
                                .unwrap_or_default();
                            let original = field_value.as_object().cloned().unwrap_or_default();
                            serde_json::json!({
                                "name": redacted_field.get("name").cloned().unwrap_or(Value::Null),
                                "value": redacted_field.get("value").cloned().unwrap_or(Value::Null),
                                "inline": original.get("inline").cloned().unwrap_or(Value::Null),
                            })
                        })
                        .collect(),
                ),
                None => Value::Null,
            };
            let rendered = serde_json::json!({
                "title": null_or_text(&redacted, "title"),
                "description": null_or_text(&redacted, "description"),
                "url": null_or_text(&redacted, "url"),
                "color": embed.get("color").cloned().unwrap_or(Value::Null),
                "timestamp": embed.get("timestamp").cloned().unwrap_or(Value::Null),
                "author": sub_object("author", vec![
                    ("name".to_string(), redacted.get("authorName").cloned().unwrap_or(Value::Null)),
                    ("url".to_string(), redacted.get("authorUrl").cloned().unwrap_or(Value::Null)),
                    ("icon_url".to_string(), redacted.get("authorIconUrl").cloned().unwrap_or(Value::Null)),
                ]),
                "footer": sub_object("footer", vec![
                    ("text".to_string(), redacted.get("footerText").cloned().unwrap_or(Value::Null)),
                    ("icon_url".to_string(), redacted.get("footerIconUrl").cloned().unwrap_or(Value::Null)),
                ]),
                "thumbnail": sub_object("thumbnail", vec![
                    ("url".to_string(), redacted.get("thumbnailUrl").cloned().unwrap_or(Value::Null)),
                ]),
                "image": sub_object("image", vec![
                    ("url".to_string(), redacted.get("imageUrl").cloned().unwrap_or(Value::Null)),
                ]),
                "fields": fields_value,
            });
            let _ = text_of;
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(rendered.to_string()));
            Ok(Value::Object(out))
        }
        "inboundTool" => {
            let tool = request.get("tool").and_then(Value::as_str).unwrap_or("").to_string();
            let finish = |descriptor: Value| -> Result<Value, String> {
                let mut out = Map::new();
                out.insert("value".to_string(), Value::String(descriptor.to_string()));
                Ok(Value::Object(out))
            };
            if let Some(error) = request.get("error").and_then(Value::as_str) {
                return finish(serde_json::json!({ "error": error }));
            }
            let data = request.get("data").and_then(Value::as_object).cloned().unwrap_or_default();
            let text_of = |record: &Map<String, Value>, key: &str| -> String {
                record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
            };
            let rendered = match tool.as_str() {
                "messaging_remember" => serde_json::json!({
                    "tool": tool,
                    "text": text_of(&data, "text"),
                    "memoryId": data.get("memoryId").cloned().unwrap_or(Value::Null),
                }),
                "messaging_forget_memory" => serde_json::json!({
                    "tool": tool,
                    "memoryId": data.get("memoryId").cloned().unwrap_or(Value::Null),
                }),
                "messaging_history" => serde_json::json!({
                    "tool": tool,
                    "scope": match data.get("scope") {
                        Some(Value::String(text)) => Value::String(text.clone()),
                        _ => Value::String("channel".to_string()),
                    },
                    "limit": match data.get("limit") {
                        Some(value @ Value::Number(_)) => value.clone(),
                        _ => request.get("historyDefault").cloned().unwrap_or(Value::Null),
                    },
                    "filter": request.get("filter").cloned().unwrap_or(Value::Null),
                }),
                _ => serde_json::json!({ "error": format!("Unknown messaging tool {tool}.") }),
            };
            finish(rendered)
        }
        "outboundTool" => {
            let tool = request.get("tool").and_then(Value::as_str).unwrap_or("").to_string();
            let finish = |descriptor: Value| -> Result<Value, String> {
                let mut out = Map::new();
                out.insert("value".to_string(), Value::String(descriptor.to_string()));
                Ok(Value::Object(out))
            };
            if let Some(error) = request.get("error").and_then(Value::as_str) {
                return finish(serde_json::json!({ "error": error }));
            }
            let data = request.get("data").and_then(Value::as_object).cloned().unwrap_or_default();
            let text_of = |record: &Map<String, Value>, key: &str| -> String {
                record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
            };
            let rendered = match tool.as_str() {
                "messaging_list_places" => serde_json::json!({
                    "tool": tool,
                    "connection": data.get("connection").cloned().unwrap_or(Value::Null),
                }),
                "messaging_post" => serde_json::json!({
                    "tool": tool,
                    "connection": data.get("connection").cloned().unwrap_or(Value::Null),
                    "place": data.get("place").cloned().unwrap_or(Value::Null),
                    "replyTo": data.get("replyTo").cloned().unwrap_or(Value::Null),
                    "text": text_of(&data, "text"),
                    "files": data.get("files").cloned().unwrap_or_else(|| Value::Array(Vec::new())),
                    "embeds": data.get("embeds").cloned().unwrap_or_else(|| Value::Array(Vec::new())),
                }),
                "messaging_history" => serde_json::json!({
                    "tool": tool,
                    "connection": data.get("connection").cloned().unwrap_or(Value::Null),
                    "place": data.get("place").cloned().unwrap_or(Value::Null),
                    "limit": data.get("limit").cloned().unwrap_or_else(|| request.get("historyDefault").cloned().unwrap_or(Value::Null)),
                    "filter": request.get("filter").cloned().unwrap_or(Value::Null),
                }),
                _ => serde_json::json!({ "error": format!("Unknown messaging tool {tool}.") }),
            };
            finish(rendered)
        }
        "isOutboundCall" => {
            let tool = request.get("tool").and_then(Value::as_str).unwrap_or("");
            let in_set = request.get("inSet").and_then(Value::as_bool).unwrap_or(false);
            let is_history_tool = tool == "messaging_history";
            let has_connection = request.get("hasConnection").and_then(Value::as_bool).unwrap_or(false);
            let has_place = request.get("hasPlace").and_then(Value::as_bool).unwrap_or(false);
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Value::Bool(in_set || (is_history_tool && (has_connection || has_place))),
            );
            Ok(Value::Object(result))
        }
        "historyFilter" => {
            let mut filter = Map::new();
            if let Some(query) = request.get("query").and_then(Value::as_str) {
                filter.insert("query".to_string(), Value::String(query.to_string()));
            }
            if let Some(before) = request.get("beforeIso").and_then(Value::as_str) {
                filter.insert("before".to_string(), Value::String(before.to_string()));
            }
            let mut result = Map::new();
            result.insert("filter".to_string(), Value::Object(filter));
            Ok(Value::Object(result))
        }
        "invalidToolError" => {
            let issues = request.get("issues").and_then(Value::as_array).ok_or_else(invalid)?;
            let unknown_keys = request
                .get("unknownKeys")
                .and_then(Value::as_str)
                .ok_or_else(invalid)?;
            let mut details: Vec<String> = Vec::new();
            for issue in issues {
                if issue.get("code").and_then(Value::as_str) == Some("unrecognized_keys") {
                    let keys = issue
                        .get("keys")
                        .and_then(Value::as_array)
                        .ok_or_else(invalid)?;
                    let joined = keys
                        .iter()
                        .map(|key| key.as_str().ok_or_else(invalid))
                        .collect::<Result<Vec<_>, String>>()?
                        .join(", ");
                    details.push(format!("Remove {joined}: {unknown_keys}"));
                } else {
                    let path = issue
                        .get("path")
                        .and_then(Value::as_array)
                        .ok_or_else(invalid)?;
                    let joined = path
                        .iter()
                        .map(|part| part.as_str().ok_or_else(invalid))
                        .collect::<Result<Vec<_>, String>>()?
                        .join(".");
                    let message = issue.get("message").and_then(Value::as_str).ok_or_else(invalid)?;
                    details.push(format!("{}: {message}", if joined.is_empty() { "arguments" } else { &joined }));
                }
            }
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Value::String(format!("{} Correct the arguments and retry.", details.join(" "))),
            );
            Ok(Value::Object(result))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_messaging_tools_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_messaging_tools_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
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
