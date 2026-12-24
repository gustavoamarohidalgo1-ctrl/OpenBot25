mod transcript;

use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn required_string(row: &Map<String, Value>, key: &str) -> Result<String, String> {
    match row.get(key) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err("invalidRequest".to_string()),
    }
}

fn required_number(row: &Map<String, Value>, key: &str) -> Result<Value, String> {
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

fn optional_string(row: &Map<String, Value>, key: &str) -> Result<Value, String> {
    match row.get(key) {
        Some(Value::String(text)) => Ok(Value::String(text.clone())),
        Some(Value::Null) => Ok(Value::Null),
        _ => Err("invalidRequest".to_string()),
    }
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn derived_turn_id(seed: &str) -> String {
    let digest = ring::digest::digest(&ring::digest::SHA256, seed.as_bytes());
    let hex: Vec<String> = digest.as_ref().iter().map(|byte| format!("{:02x}", byte)).collect();
    let hex = hex.concat();
    let variant = format!("{:x}", (u8::from_str_radix(&hex[16..17], 16).unwrap_or(0) & 0x3) | 0x8);
    format!(
        "{}-{}-8{}-{}{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[13..16],
        variant,
        &hex[17..20],
        &hex[20..32]
    )
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let adjusted = if month <= 2 { year - 1 } else { year };
    let era = if adjusted >= 0 { adjusted } else { adjusted - 399 } / 400;
    let year_of_era = adjusted - era * 400;
    let month_prime = (month + 9) % 12;
    let day_of_year = (153 * month_prime + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn parse_digits(bytes: &[u8], start: usize, count: usize) -> Option<i64> {
    let slice = bytes.get(start..start + count)?;
    if !slice.iter().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let mut value: i64 = 0;
    for byte in slice {
        value = value * 10 + i64::from(byte - b'0');
    }
    Some(value)
}

fn timestamp_ms(text: &str) -> Option<i64> {
    let bytes = text.as_bytes();
    let year = parse_digits(bytes, 0, 4)?;
    if bytes.get(4) != Some(&b'-') {
        return None;
    }
    let month = parse_digits(bytes, 5, 2)?;
    if bytes.get(7) != Some(&b'-') {
        return None;
    }
    let day = parse_digits(bytes, 8, 2)?;
    if !(1..=12).contains(&month) || day == 0 || day > 31 {
        return None;
    }
    let base_days = days_from_civil(year, month, 1) + (day - 1);
    let rest = &text[10..];
    if rest.is_empty() {
        return Some(base_days * 86_400_000);
    }
    let time = rest.strip_prefix('T')?;
    let time_bytes = time.as_bytes();
    let hour = parse_digits(time_bytes, 0, 2)?;
    if time_bytes.get(2) != Some(&b':') {
        return None;
    }
    let minute = parse_digits(time_bytes, 3, 2)?;
    if hour > 24 || minute > 59 {
        return None;
    }
    let mut index = 5;
    let mut second: i64 = 0;
    if time_bytes.get(index) == Some(&b':') {
        second = parse_digits(time_bytes, index + 1, 2)?;
        if second > 59 {
            return None;
        }
        index += 3;
    }
    if hour == 24 && (minute != 0 || second != 0) {
        return None;
    }
    let mut millis: i64 = 0;
    if time_bytes.get(index) == Some(&b'.') {
        index += 1;
        let start = index;
        while time_bytes.get(index).is_some_and(|byte| byte.is_ascii_digit()) {
            index += 1;
        }
        if index == start {
            return None;
        }
        let digits_text = &time[start..index];
        let mut padded = digits_text.to_string();
        while padded.len() < 3 {
            padded.push('0');
        }
        if hour == 24 && padded.chars().any(|ch| ch != '0') {
            return None;
        }
        millis = padded[..3].parse().ok()?;
    }
    let offset_ms: i64 = if index >= time_bytes.len() {
        return None;
    } else if time_bytes[index] == b'Z' {
        if index + 1 != time_bytes.len() {
            return None;
        }
        0
    } else if time_bytes[index] == b'+' || time_bytes[index] == b'-' {
        let sign: i64 = if time_bytes[index] == b'-' { -1 } else { 1 };
        let offset_hour = parse_digits(time_bytes, index + 1, 2)?;
        if time_bytes.get(index + 3) != Some(&b':') {
            return None;
        }
        let offset_minute = parse_digits(time_bytes, index + 4, 2)?;
        if index + 6 != time_bytes.len() || offset_hour > 23 || offset_minute > 59 {
            return None;
        }
        sign * (offset_hour * 3_600_000 + offset_minute * 60_000)
    } else {
        return None;
    };
    Some(base_days * 86_400_000 + hour * 3_600_000 + minute * 60_000 + second * 1000 + millis - offset_ms)
}

fn content_blocks(message: &Value) -> Option<&Vec<Value>> {
    message.get("content")?.as_array()
}

fn js_string(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        Value::String(text) => text.clone(),
        Value::Array(items) => items
            .iter()
            .map(|item| match item {
                Value::Null => String::new(),
                other => js_string(other),
            })
            .collect::<Vec<String>>()
            .join(","),
        Value::Object(_) => "[object Object]".to_string(),
    }
}

fn truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|number| number != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

fn string_or_null(value: Option<&Value>) -> Value {
    match value {
        Some(Value::String(text)) => Value::String(text.clone()),
        _ => Value::Null,
    }
}

fn pick_field<'a>(object: &'a Map<String, Value>, first: &str, second: &str) -> Option<&'a Value> {
    match object.get(first) {
        Some(value) if !value.is_null() => Some(value),
        _ => object.get(second),
    }
}

fn claude_message_value(record: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    let parsed = record.get("parsed").cloned().unwrap_or(Value::Null);
    let Some(object) = parsed.as_object() else {
        out.insert("message".to_string(), Value::Null);
        return Ok(Value::Object(out));
    };
    let entry_type = object
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| "invalidRequest".to_string())?;
    if entry_type != "user" && entry_type != "assistant" && entry_type != "system" {
        out.insert("message".to_string(), Value::Null);
        return Ok(Value::Object(out));
    }
    let uuid = object
        .get("uuid")
        .and_then(Value::as_str)
        .ok_or_else(|| "invalidRequest".to_string())?
        .to_string();
    let task_run_id = match object.get("origin") {
        Some(Value::Object(origin)) if origin.get("kind").and_then(Value::as_str) == Some("task-notification") => {
            string_or_null(origin.get("runId"))
        }
        _ => Value::Null,
    };
    let session_value = string_or_null(pick_field(object, "sessionId", "session_id"));
    let row_session = record.get("rowSessionId").and_then(Value::as_str);
    let session_id = match &session_value {
        Value::String(text) => text.clone(),
        _ => row_session.map(str::to_string).unwrap_or_default(),
    };
    let mut message = Map::new();
    message.insert("type".to_string(), Value::String(entry_type.to_string()));
    message.insert("uuid".to_string(), Value::String(uuid));
    message.insert("session_id".to_string(), Value::String(session_id));
    if let Some(value) = object.get("message") {
        message.insert("message".to_string(), value.clone());
    }
    message.insert(
        "parent_tool_use_id".to_string(),
        string_or_null(pick_field(object, "parentToolUseId", "parent_tool_use_id")),
    );
    message.insert(
        "parent_agent_id".to_string(),
        string_or_null(pick_field(object, "parentAgentId", "parent_agent_id")),
    );
    if let Some(timestamp) = object.get("timestamp")
        && truthy(timestamp)
    {
        message.insert("timestamp".to_string(), Value::String(js_string(timestamp)));
    }
    if let Value::String(task_id) = &task_run_id
        && !task_id.is_empty()
    {
        message.insert("task_run_id".to_string(), Value::String(task_id.clone()));
    }
    out.insert("message".to_string(), Value::Object(message));
    Ok(Value::Object(out))
}

struct PreparedMessage {
    entry_type: String,
    uuid: String,
    started_at: Value,
    text: String,
    thinking: String,
    before_thinking: String,
    ends_step: bool,
    is_placeholder: bool,
    is_compaction: bool,
    is_interrupt: bool,
    is_task_notification: bool,
    is_local_command: bool,
}

fn prepared_message(value: &Value) -> Result<PreparedMessage, String> {
    let object = value.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    let text = |key: &str| match object.get(key) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err("invalidRequest".to_string()),
    };
    let flag = |key: &str| match object.get(key) {
        Some(Value::Bool(flag)) => Ok(*flag),
        _ => Err("invalidRequest".to_string()),
    };
    Ok(PreparedMessage {
        entry_type: text("type")?,
        uuid: text("uuid")?,
        started_at: object
            .get("startedAt")
            .cloned()
            .ok_or_else(|| "invalidRequest".to_string())?,
        text: text("text")?,
        thinking: text("thinking")?,
        before_thinking: text("beforeThinking")?,
        ends_step: flag("endsStep")?,
        is_placeholder: flag("isPlaceholder")?,
        is_compaction: flag("isCompaction")?,
        is_interrupt: flag("isInterrupt")?,
        is_task_notification: flag("isTaskNotification")?,
        is_local_command: flag("isLocalCommand")?,
    })
}

fn history_fragments_value(record: &Map<String, Value>) -> Result<Value, String> {
    let include_items = record
        .get("includeItems")
        .and_then(Value::as_bool)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let prepared_values = record
        .get("messages")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut prepared = Vec::new();
    for value in prepared_values {
        prepared.push(prepared_message(value)?);
    }
    history_fragments(&prepared, include_items)
}

fn history_fragments(prepared: &[PreparedMessage], include_items: bool) -> Result<Value, String> {
    let mut fragments: Vec<Map<String, Value>> = Vec::new();
    let mut current: Option<usize> = None;
    let mut current_thinking: Option<(usize, usize)> = None;
    let mut current_answer: Option<(usize, usize)> = None;
    let mut skipping = false;
    let new_fragment = |message: &PreparedMessage| {
        let mut fragment = Map::new();
        fragment.insert("turnId".to_string(), Value::String(message.uuid.clone()));
        fragment.insert("status".to_string(), Value::String("completed".to_string()));
        fragment.insert("startedAt".to_string(), message.started_at.clone());
        fragment.insert("items".to_string(), Value::Array(Vec::new()));
        fragment.insert("complete".to_string(), Value::Bool(true));
        fragment
    };
    let push_item = |fragments: &mut Vec<Map<String, Value>>,
                     fragment_index: usize,
                     item: Map<String, Value>| {
        if let Some(Value::Array(items)) = fragments[fragment_index].get_mut("items") {
            items.push(Value::Object(item));
        }
    };
    let set_phase = |fragments: &mut Vec<Map<String, Value>>, target: Option<(usize, usize)>| {
        if let Some((fragment_index, item_index)) = target
            && let Some(Value::Array(items)) = fragments[fragment_index].get_mut("items")
            && let Some(Value::Object(item)) = items.get_mut(item_index)
        {
            item.insert("phase".to_string(), Value::String("commentary".to_string()));
        }
    };
    for message in prepared {
        if message.entry_type == "user" {
            if message.text.is_empty() || message.is_interrupt {
                continue;
            }
            if message.is_compaction {
                skipping = true;
                current = None;
                current_thinking = None;
                current_answer = None;
                continue;
            }
            skipping = false;
            fragments.push(new_fragment(message));
            let fragment_index = fragments.len() - 1;
            current = Some(fragment_index);
            current_thinking = None;
            current_answer = None;
            if include_items && !message.is_task_notification && !message.is_local_command {
                let mut item = Map::new();
                item.insert("id".to_string(), Value::String(message.uuid.clone()));
                item.insert("type".to_string(), Value::String("userMessage".to_string()));
                item.insert("clientId".to_string(), Value::String(message.uuid.clone()));
                item.insert(
                    "content".to_string(),
                    Value::Array(vec![{
                        let mut part = Map::new();
                        part.insert("type".to_string(), Value::String("text".to_string()));
                        part.insert("text".to_string(), Value::String(message.text.clone()));
                        Value::Object(part)
                    }]),
                );
                push_item(&mut fragments, fragment_index, item);
            }
            continue;
        }
        if message.entry_type != "assistant" || skipping || message.is_placeholder {
            continue;
        }
        if message.thinking.is_empty() && message.text.is_empty() && !message.ends_step {
            continue;
        }
        if current.is_none() {
            fragments.push(new_fragment(message));
            current = Some(fragments.len() - 1);
        }
        let fragment_index = current.unwrap();
        if !include_items {
            continue;
        }
        let before = if message.thinking.is_empty() {
            String::new()
        } else {
            message.before_thinking.clone()
        };
        if !message.thinking.is_empty() {
            set_phase(&mut fragments, current_answer);
            current_answer = None;
            if !before.is_empty() {
                let mut item = Map::new();
                item.insert(
                    "id".to_string(),
                    Value::String(format!("{}:narration", message.uuid)),
                );
                item.insert(
                    "type".to_string(),
                    Value::String("agentMessage".to_string()),
                );
                item.insert("phase".to_string(), Value::String("commentary".to_string()));
                item.insert("text".to_string(), Value::String(before.clone()));
                push_item(&mut fragments, fragment_index, item);
            }
            match current_thinking {
                Some((thinking_fragment, thinking_item)) => {
                    if let Some(Value::Array(items)) = fragments[thinking_fragment].get_mut("items")
                        && let Some(Value::Object(item)) = items.get_mut(thinking_item)
                    {
                        let existing = item
                            .get("text")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        item.insert(
                            "text".to_string(),
                            Value::String(format!("{}\n{}", existing, message.thinking)),
                        );
                    }
                }
                None => {
                    let mut item = Map::new();
                    let turn_id = fragments[fragment_index]
                        .get("turnId")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string();
                    item.insert(
                        "id".to_string(),
                        Value::String(format!("{}:reasoning", turn_id)),
                    );
                    item.insert(
                        "type".to_string(),
                        Value::String("agentMessage".to_string()),
                    );
                    item.insert("phase".to_string(), Value::String("commentary".to_string()));
                    item.insert("text".to_string(), Value::String(message.thinking.clone()));
                    push_item(&mut fragments, fragment_index, item);
                    let item_index = match fragments[fragment_index].get("items") {
                        Some(Value::Array(items)) => items.len() - 1,
                        _ => 0,
                    };
                    current_thinking = Some((fragment_index, item_index));
                }
            }
        }
        let before_units = before.encode_utf16().count();
        let units: Vec<u16> = message.text.encode_utf16().skip(before_units).collect();
        let decoded: Result<String, _> = std::char::decode_utf16(units.iter().copied()).collect();
        let answer_text = decoded.map_err(|_| "invalidRequest".to_string())?;
        if !answer_text.is_empty() {
            set_phase(&mut fragments, current_answer);
            let mut item = Map::new();
            item.insert("id".to_string(), Value::String(message.uuid.clone()));
            item.insert(
                "type".to_string(),
                Value::String("agentMessage".to_string()),
            );
            item.insert("text".to_string(), Value::String(answer_text));
            push_item(&mut fragments, fragment_index, item);
            let item_index = match fragments[fragment_index].get("items") {
                Some(Value::Array(items)) => items.len() - 1,
                _ => 0,
            };
            current_answer = Some((fragment_index, item_index));
        }
        if message.ends_step && current_answer.is_some() {
            set_phase(&mut fragments, current_answer);
            current_answer = None;
        }
    }
    fragments.reverse();
    let mut out = Map::new();
    out.insert(
        "fragments".to_string(),
        Value::Array(fragments.into_iter().map(Value::Object).collect()),
    );
    Ok(Value::Object(out))
}

fn ch_value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn ch_sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{:02x}", byte)).collect()
}

fn ch_op_prefix_hash(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let length = record.get("length").and_then(Value::as_i64).unwrap_or(0);
    if length <= 0 {
        return ch_value_result(Value::String(ch_sha256_hex(&[])));
    }
    let path = record.get("filePath").and_then(Value::as_str).unwrap_or("");
    use std::io::Read;
    let mut file = std::fs::File::open(path).map_err(|_| "invalidRequest".to_string())?;
    let mut buffer = vec![0u8; length as usize];
    let mut read_total = 0usize;
    while read_total < buffer.len() {
        let read = file.read(&mut buffer[read_total..]).map_err(|_| "invalidRequest".to_string())?;
        if read == 0 {
            break;
        }
        read_total += read;
    }
    buffer.truncate(read_total);
    ch_value_result(Value::String(ch_sha256_hex(&buffer)))
}

fn ch_op_scan_boundary_hash(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let offset = record.get("offset").and_then(Value::as_i64).unwrap_or(0);
    if offset <= 0 {
        return ch_value_result(Value::String(ch_sha256_hex(&[])));
    }
    let window = record.get("windowBytes").and_then(Value::as_i64).unwrap_or(4096);
    let path = record.get("filePath").and_then(Value::as_str).unwrap_or("");
    let start = (offset - window).max(0) as u64;
    let length = (offset as u64 - start) as usize;
    use std::io::{Read, Seek, SeekFrom};
    let mut file = std::fs::File::open(path).map_err(|_| "invalidRequest".to_string())?;
    file.seek(SeekFrom::Start(start)).map_err(|_| "invalidRequest".to_string())?;
    let mut buffer = vec![0u8; length];
    let mut read_total = 0usize;
    while read_total < buffer.len() {
        let read = file.read(&mut buffer[read_total..]).map_err(|_| "invalidRequest".to_string())?;
        if read == 0 {
            break;
        }
        read_total += read;
    }
    buffer.truncate(read_total);
    ch_value_result(Value::String(ch_sha256_hex(&buffer)))
}

fn ch_op_file_identity(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let path = record.get("filePath").and_then(Value::as_str).unwrap_or("");
    let Ok(metadata) = std::fs::metadata(path) else {
        return ch_value_result(Value::Null);
    };
    #[cfg(unix)]
    let (dev, ino) = {
        use std::os::unix::fs::MetadataExt;
        (metadata.dev() as f64, metadata.ino() as f64)
    };
    #[cfg(not(unix))]
    let (dev, ino) = (0.0, 0.0);
    let size = metadata.len();
    let mtime_ms = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs() as f64 * 1000.0 + duration.subsec_nanos() as f64 / 1_000_000.0)
        .unwrap_or(0.0);
    let prefix_bytes = record
        .get("prefixBytes")
        .and_then(Value::as_i64)
        .unwrap_or(0)
        .clamp(0, size as i64) as usize;
    let prefix_hash = if prefix_bytes == 0 {
        ch_sha256_hex(&[])
    } else {
        use std::io::Read;
        let mut file = match std::fs::File::open(path) {
            Ok(file) => file,
            Err(_) => return ch_value_result(Value::Null),
        };
        let mut buffer = vec![0u8; prefix_bytes];
        let mut read_total = 0usize;
        while read_total < buffer.len() {
            match file.read(&mut buffer[read_total..]) {
                Ok(0) => break,
                Ok(read) => read_total += read,
                Err(_) => return ch_value_result(Value::Null),
            }
        }
        buffer.truncate(read_total);
        ch_sha256_hex(&buffer)
    };
    let mut value = Map::new();
    value.insert("dev".to_string(), Value::from(dev));
    value.insert("ino".to_string(), Value::from(ino));
    value.insert("size".to_string(), Value::from(size as f64));
    value.insert("mtimeMs".to_string(), Value::from(mtime_ms));
    value.insert("prefixHash".to_string(), Value::String(prefix_hash));
    ch_value_result(Value::Object(value))
}

fn sanitize_project_path(path: &str) -> String {
    path.encode_utf16()
        .map(|unit| {
            let ch = char::from_u32(u32::from(unit)).unwrap_or('\0');
            if ch.is_ascii_alphanumeric() { ch } else { '-' }
        })
        .collect()
}

fn opt_text(record: &Map<String, Value>, key: &str) -> Result<Option<String>, String> {
    match record.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err("invalidRequest".to_string()),
    }
}

fn ch_op_find_transcript(request: &Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    let thread_id = record
        .get("threadId")
        .and_then(Value::as_str)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let cwd = opt_text(record, "cwd")?;
    let configured_directory = opt_text(record, "configuredDirectory")?;
    let configured_project_name = opt_text(record, "configuredProjectName")?;
    let home_dir = opt_text(record, "homeDir")?;
    let config_dir_env = opt_text(record, "configDirEnv")?;
    let project_dir_name_env = opt_text(record, "projectDirNameEnv")?;
    let root = match configured_directory.or(config_dir_env) {
        Some(value) => std::path::PathBuf::from(value),
        None => std::path::PathBuf::from(home_dir.unwrap_or_default()).join(".claude"),
    };
    let projects = root.join("projects");
    let project_name = match configured_project_name.or(project_dir_name_env) {
        Some(value) => Some(value),
        None => cwd.map(|value| sanitize_project_path(&value)),
    };
    let file_name = format!("{thread_id}.jsonl");
    if let Some(name) = &project_name {
        let exact = projects.join(name).join(&file_name);
        if exact.is_file() {
            return ch_value_result(Value::String(exact.to_string_lossy().into_owned()));
        }
    }
    let Ok(entries) = std::fs::read_dir(&projects) else {
        return ch_value_result(Value::Null);
    };
    for entry in entries.flatten() {
        let folder = entry.path();
        if !folder.is_dir() {
            continue;
        }
        let candidate = folder.join(&file_name);
        if candidate.is_file() {
            return ch_value_result(Value::String(candidate.to_string_lossy().into_owned()));
        }
    }
    ch_value_result(Value::Null)
}

fn ch_op_changed(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let before = record.get("before").and_then(Value::as_object).cloned().unwrap_or_default();
    let after = record.get("after").and_then(Value::as_object).cloned().unwrap_or_default();
    let num = |entry: &Map<String, Value>, key: &str| entry.get(key).and_then(Value::as_f64).unwrap_or(0.0);
    let changed = num(&before, "dev") != num(&after, "dev")
        || num(&before, "ino") != num(&after, "ino")
        || num(&after, "size") < num(&before, "size")
        || num(&after, "mtimeMs") < num(&before, "mtimeMs");
    ch_value_result(Value::Bool(changed))
}

fn ch_op_resume_start_seq(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let zero = || ch_value_result(Value::from(0));
    if !flag("rowFound") || !flag("parseOk") {
        return zero();
    }
    if record.get("storedKey").and_then(Value::as_str) != record.get("resumeKey").and_then(Value::as_str) {
        return zero();
    }
    if !flag("turnsIsNumber") {
        return zero();
    }
    if !flag("hasCurrent") {
        return zero();
    }
    let turns_match = record.get("storedTurns").and_then(Value::as_f64) == record.get("currentTurns").and_then(Value::as_f64);
    let digest_match = record.get("storedDigest").and_then(Value::as_str) == record.get("currentDigest").and_then(Value::as_str);
    if turns_match && digest_match {
        return ch_value_result(record.get("currentLastStart").cloned().unwrap_or(Value::from(0)));
    }
    zero()
}

fn ch_js_number_string(value: &Value) -> String {
    match value {
        Value::Number(number) => number.to_string(),
        Value::String(text) => text.clone(),
        Value::Bool(flag) => flag.to_string(),
        Value::Null => "null".to_string(),
        _ => value.to_string(),
    }
}

fn ch_op_history_state_rows(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let identity = record.get("identity").and_then(Value::as_object).cloned().unwrap_or_default();
    let entries: Vec<(&str, Value)> = vec![
        ("dev", identity.get("dev").cloned().unwrap_or(Value::Null)),
        ("ino", identity.get("ino").cloned().unwrap_or(Value::Null)),
        ("size", identity.get("size").cloned().unwrap_or(Value::Null)),
        ("mtime_ms", identity.get("mtimeMs").cloned().unwrap_or(Value::Null)),
        (
            "prefix_hash",
            identity.get("prefixHash").cloned().unwrap_or(Value::Null),
        ),
        (
            "scan_offset",
            record.get("scanOffset").cloned().unwrap_or(Value::Null),
        ),
        (
            "scan_hash",
            record.get("scanHash").cloned().unwrap_or(Value::Null),
        ),
    ];
    let rows: Vec<Value> = entries
        .into_iter()
        .map(|(key, value)| Value::Array(vec![Value::String(key.to_string()), Value::String(ch_js_number_string(&value))]))
        .collect();
    ch_value_result(Value::Array(rows))
}

const CONTEXT_BLOCK_STARTS: [&str; 12] = [
    "<openbot_saved_memories>",
    "<openbot_saved_memories_update>",
    "<openbot_section_teammates>",
    "<openbot_agent_instructions>",
    "<openbot_saved_logins>",
    "<openbot_agent_context>",
    "<openbot_turn_style>",
    "<openbot_reply_language>",
    "<openbot_steer>",
    "<openbot_background_wake>",
    "<openbot_session_reload>",
    "<openbot_stop>",
];

fn is_js_whitespace(character: char) -> bool {
    matches!(
        character,
        '\t' | '\n'
            | '\u{000B}'
            | '\u{000C}'
            | '\r'
            | ' '
            | '\u{00A0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200A}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202F}'
            | '\u{205F}'
            | '\u{3000}'
            | '\u{FEFF}'
    )
}

fn trim_js(text: &str) -> &str {
    text.trim_matches(is_js_whitespace)
}

fn is_turn_context_block(text: &str) -> bool {
    CONTEXT_BLOCK_STARTS.iter().any(|start| text.starts_with(&format!("{start}\n")))
}

fn message_text_of(message: &Value) -> String {
    if let Some(text) = message.get("content").and_then(Value::as_str) {
        return text.to_string();
    }
    let Some(content) = content_blocks(message) else {
        return String::new();
    };
    let role = message.get("role").and_then(Value::as_str).unwrap_or("");
    let mut parts: Vec<String> = Vec::new();
    for block in content {
        let Some(block_record) = block.as_object() else {
            continue;
        };
        if block_record.get("type").and_then(Value::as_str) != Some("text") {
            continue;
        }
        let Some(text) = block_record.get("text").and_then(Value::as_str) else {
            continue;
        };
        if role == "user" && is_turn_context_block(text) {
            continue;
        }
        parts.push(text.to_string());
    }
    parts.join("\n")
}

fn message_thinking_of(message: &Value) -> String {
    content_blocks(message)
        .map(|blocks| {
            blocks
                .iter()
                .filter_map(|block| {
                    let object = block.as_object()?;
                    if object.get("type").and_then(Value::as_str) == Some("thinking") {
                        object.get("thinking").and_then(Value::as_str)
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_default()
}

fn tool_results_of(message: &Value) -> Vec<Value> {
    let mut results = Vec::new();
    if let Some(blocks) = content_blocks(message) {
        for block in blocks.iter().filter_map(Value::as_object) {
            if block.get("type").and_then(Value::as_str) != Some("tool_result") {
                continue;
            }
            let Some(id) = block.get("tool_use_id").and_then(Value::as_str) else {
                continue;
            };
            if id.is_empty() {
                continue;
            }
            let text = match block.get("content") {
                Some(Value::String(content)) => content.clone(),
                Some(Value::Array(parts)) => parts
                    .iter()
                    .filter_map(|part| {
                        let object = part.as_object()?;
                        if object.get("type").and_then(Value::as_str) == Some("text") {
                            object.get("text").and_then(Value::as_str)
                        } else {
                            None
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\n"),
                _ => String::new(),
            };
            let mut entry = Map::new();
            entry.insert("id".to_string(), Value::String(id.to_string()));
            entry.insert("text".to_string(), Value::String(text));
            results.push(Value::Object(entry));
        }
    }
    results
}

fn bridged_name_of(input: Option<&Value>) -> Option<String> {
    let record = input?.as_object()?;
    let has_name = record.contains_key("name");
    if !has_name && !record.contains_key("tool") {
        return None;
    }
    let value = if has_name { record.get("name") } else { record.get("tool") };
    value.and_then(Value::as_str).map(str::to_string)
}

fn tool_calls_of(message: &Value, builtin: &[Value]) -> Vec<Value> {
    let Some(blocks) = content_blocks(message) else {
        return Vec::new();
    };
    let mut calls = Vec::new();
    for block in blocks.iter().filter_map(Value::as_object) {
        if block.get("type").and_then(Value::as_str) != Some("tool_use") {
            continue;
        }
        let (Some(id), Some(name)) = (block.get("id").and_then(Value::as_str), block.get("name").and_then(Value::as_str)) else {
            continue;
        };
        if id.is_empty() || name.is_empty() {
            continue;
        }
        let bridged = bridged_name_of(block.get("input"));
        let entry = bridged
            .as_ref()
            .and_then(|bridged_name| builtin.iter().find(|item| item.get("name").and_then(Value::as_str) == Some(bridged_name.as_str())));
        let final_name = if name == "mcp__openbot__tool_call" {
            match entry {
                Some(entry) => format!(
                    "mcp__{}__{}",
                    entry.get("namespace").and_then(Value::as_str).unwrap_or(""),
                    entry.get("tool").and_then(Value::as_str).unwrap_or("")
                ),
                None => name.to_string(),
            }
        } else {
            name.to_string()
        };
        calls.push(serde_json::json!({ "id": id, "name": final_name }));
    }
    calls
}

fn is_task_notification_text(text: &str) -> bool {
    text.starts_with("<task-notification>") || text.starts_with("<openbot_lost_background_work>")
}

fn is_interrupt_marker_text(text: &str) -> bool {
    let trimmed = trim_js(text);
    let prefix = "[Request interrupted by user";
    trimmed.starts_with(prefix)
        && trimmed.ends_with(']')
        && !trimmed[prefix.len()..trimmed.len() - 1].contains(']')
}

fn is_local_command_text(trimmed: &str) -> bool {
    trimmed.starts_with("<command-name>")
        || trimmed.starts_with("<local-command-stdout>")
        || trimmed.starts_with("<local-command-stderr>")
}

fn is_no_response_placeholder(message: &Value, expected: &str) -> bool {
    let Some(object) = message.as_object() else {
        return false;
    };
    if object.get("model").and_then(Value::as_str) != Some("<synthetic>") {
        return false;
    }
    let Some(content) = object.get("content").and_then(Value::as_array) else {
        return false;
    };
    if content.len() != 1 {
        return false;
    }
    let Some(block) = content[0].as_object() else {
        return false;
    };
    block.get("type").and_then(Value::as_str) == Some("text") && block.get("text").and_then(Value::as_str) == Some(expected)
}

fn task_notification_turn_id(message: &Value, text: &str, session_id: Option<&str>, task_run_id: Option<&str>) -> Option<String> {
    let _ = message;
    let mut task_id: Option<String> = None;
    let mut search_from = 0;
    while let Some(at) = text[search_from..].find("<task-id>") {
        let start = search_from + at + "<task-id>".len();
        let Some(end_offset) = text[start..].find("</task-id>") else {
            break;
        };
        let capture = &text[start..start + end_offset];
        if !capture.is_empty() && !capture.contains('<') {
            task_id = Some(capture.to_string());
        }
        search_from = start + end_offset + "</task-id>".len();
    }
    let (Some(task_id), Some(session_id), Some(task_run_id)) = (task_id, session_id, task_run_id) else {
        return None;
    };
    if task_id.is_empty() || session_id.is_empty() || task_run_id.is_empty() {
        return None;
    }
    Some(derived_turn_id(&format!("claude-task-turn\n{session_id}\n{task_id}\n{task_run_id}")))
}

fn emit_record_all(request: &Map<String, Value>) -> Result<Value, String> {
    let message_type = request
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let message = request.get("message").cloned().unwrap_or(Value::Null);
    let text = message_text_of(&message);
    let thinking = if message_type == "assistant" {
        message_thinking_of(&message)
    } else {
        String::new()
    };
    let is_task_notification = message_type == "user" && is_task_notification_text(&text);
    let is_first = request.get("isFirst") == Some(&Value::Bool(true));
    let session_id = request
        .get("sessionId")
        .and_then(Value::as_str)
        .map(str::to_string);
    let task_run_id = request
        .get("taskRunId")
        .and_then(Value::as_str)
        .map(str::to_string);
    let task_turn_id = if message_type == "user" && is_first && is_task_notification {
        task_notification_turn_id(
            &message,
            &text,
            session_id.as_deref(),
            task_run_id.as_deref(),
        )
    } else {
        None
    };
    let api_message_id = if message_type == "assistant" {
        message
            .get("id")
            .and_then(Value::as_str)
            .map(str::to_string)
    } else {
        None
    };
    let wake_without_run = request.get("wakeWithoutRun") == Some(&Value::Bool(true));
    let wake_turn_id = if wake_without_run && api_message_id.is_some() && session_id.is_some() {
        Some(derived_turn_id(&format!(
            "claude-wake-turn\n{}\n{}",
            session_id.as_deref().unwrap_or(""),
            api_message_id.as_deref().unwrap_or("")
        )))
    } else {
        None
    };
    let builtin = request
        .get("builtinCatalog")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let expected_text = request
        .get("noResponseText")
        .and_then(Value::as_str)
        .unwrap_or("");
    let mut synth = Map::new();
    synth.insert(
        "seq".to_string(),
        request.get("seq").cloned().unwrap_or(Value::Null),
    );
    synth.insert("isFirst".to_string(), Value::Bool(is_first));
    synth.insert("type".to_string(), Value::String(message_type.clone()));
    synth.insert(
        "uuid".to_string(),
        request.get("uuid").cloned().unwrap_or(Value::Null),
    );
    synth.insert("text".to_string(), Value::String(text.clone()));
    synth.insert(
        "toolResults".to_string(),
        Value::Array(if message_type == "user" {
            tool_results_of(&message)
        } else {
            Vec::new()
        }),
    );
    synth.insert(
        "isTaskNotification".to_string(),
        Value::Bool(is_task_notification),
    );
    synth.insert(
        "isInterrupt".to_string(),
        Value::Bool(is_interrupt_marker_text(&text)),
    );
    synth.insert(
        "isLocalCommand".to_string(),
        Value::Bool(is_local_command_text(
            text.trim_start_matches(is_js_whitespace),
        )),
    );
    synth.insert(
        "taskTurnId".to_string(),
        task_turn_id.map_or(Value::Null, Value::String),
    );
    synth.insert(
        "isNoResponsePlaceholder".to_string(),
        Value::Bool(
            message_type == "assistant" && is_no_response_placeholder(&message, expected_text),
        ),
    );
    synth.insert(
        "apiMessageId".to_string(),
        api_message_id.clone().map_or(Value::Null, Value::String),
    );
    synth.insert(
        "sessionId".to_string(),
        session_id.clone().map_or(Value::Null, Value::String),
    );
    synth.insert(
        "wakeTurnId".to_string(),
        wake_turn_id.map_or(Value::Null, Value::String),
    );
    synth.insert("thinking".to_string(), Value::String(thinking.clone()));
    synth.insert(
        "beforeThinking".to_string(),
        Value::String(if thinking.is_empty() {
            String::new()
        } else {
            transcript::before_thinking(&message)
        }),
    );
    synth.insert(
        "toolCalls".to_string(),
        Value::Array(if message_type == "assistant" {
            tool_calls_of(&message, builtin)
        } else {
            Vec::new()
        }),
    );
    synth.insert(
        "isFinalAnswer".to_string(),
        request.get("isFinalAnswer").cloned().unwrap_or(Value::Null),
    );
    synth.insert(
        "liveTurnId".to_string(),
        request.get("liveTurnId").cloned().unwrap_or(Value::Null),
    );
    synth.insert("wakeWithoutRun".to_string(), Value::Bool(wake_without_run));
    emit_record(&synth)
}

fn emit_record(record: &Map<String, Value>) -> Result<Value, String> {
    let text_of = |record: &Map<String, Value>, key: &str| -> String {
        record
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let opt_text = |record: &Map<String, Value>, key: &str| -> Option<String> {
        record
            .get(key)
            .and_then(Value::as_str)
            .map(|text| text.to_string())
    };
    let message_type = text_of(record, "type");
    let text = text_of(record, "text");
    let uuid = text_of(record, "uuid");
    let mut live_turn_id = opt_text(record, "liveTurnId");
    let mut wake_without_run = record.get("wakeWithoutRun").and_then(Value::as_bool) == Some(true);
    let mut items: Vec<Value> = Vec::new();
    if message_type == "user" {
        let tool_results = record
            .get("toolResults")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if !tool_results.is_empty() {
            for result_value in &tool_results {
                let Some(result) = result_value.as_object() else {
                    continue;
                };
                let mut item = serde_json::json!({
                    "id": text_of(result, "id"),
                    "type": "toolCall",
                    "status": "completed",
                });
                if let Some(result_text) = opt_text(result, "text").filter(|text| !text.is_empty()) {
                    item["text"] = Value::String(result_text);
                }
                items.push(item);
            }
        } else {
            let is_first = record.get("isFirst").and_then(Value::as_bool) == Some(true);
            let is_task_notification =
                record.get("isTaskNotification").and_then(Value::as_bool) == Some(true);
            if is_first && is_task_notification {
                live_turn_id = record
                    .get("taskTurnId")
                    .and_then(Value::as_str)
                    .map(|text| text.to_string());
                wake_without_run =
                    live_turn_id.is_none() && text.starts_with("<task-notification>");
            }
            let skip = !is_first
                || text.is_empty()
                || record.get("isInterrupt").and_then(Value::as_bool) == Some(true)
                || is_task_notification
                || record.get("isLocalCommand").and_then(Value::as_bool) == Some(true);
            if !skip {
                items.push(serde_json::json!({
                    "id": uuid,
                    "type": "userMessage",
                    "clientId": uuid,
                    "content": [{ "type": "text", "text": text }],
                }));
            }
        }
    } else if message_type == "assistant"
        && record
            .get("isNoResponsePlaceholder")
            .and_then(Value::as_bool)
            != Some(true)
    {
        let api_message_id = opt_text(record, "apiMessageId");
        if wake_without_run
            && api_message_id.is_some()
            && record.get("sessionId").and_then(Value::as_str).is_some()
        {
            wake_without_run = false;
            live_turn_id = opt_text(record, "wakeTurnId");
        }
        let thinking = text_of(record, "thinking");
        let tool_calls = record
            .get("toolCalls")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let ends_step = !tool_calls.is_empty();
        if !thinking.is_empty() || !text.is_empty() || ends_step {
            let before_thinking = text_of(record, "beforeThinking");
            if !thinking.is_empty() {
                if !before_thinking.is_empty() {
                    items.push(serde_json::json!({
                        "id": format!("{uuid}:narration"),
                        "type": "agentMessage",
                        "phase": "commentary",
                        "text": before_thinking,
                    }));
                }
                items.push(serde_json::json!({
                    "id": format!("{uuid}:reasoning"),
                    "type": "agentMessage",
                    "phase": "commentary",
                    "text": thinking,
                }));
            }
            let before_len = before_thinking
                .chars()
                .map(|ch| ch.len_utf16())
                .sum::<usize>();
            let units: Vec<u16> = text.encode_utf16().collect();
            let answer_text = String::from_utf16_lossy(&units[before_len.min(units.len())..]);
            if !answer_text.is_empty() {
                let is_final = record.get("isFinalAnswer").and_then(Value::as_bool) == Some(true);
                let mut item = serde_json::json!({
                    "id": uuid,
                    "type": "agentMessage",
                    "text": answer_text,
                });
                if !(is_final && !ends_step) {
                    item["phase"] = Value::from("commentary");
                }
                items.push(item);
            }
            for call_value in &tool_calls {
                let Some(call) = call_value.as_object() else {
                    continue;
                };
                items.push(serde_json::json!({
                    "id": text_of(call, "id"),
                    "type": "toolCall",
                    "name": text_of(call, "name"),
                    "status": "in_progress",
                }));
            }
        }
    }
    let rendered = serde_json::json!({
        "items": items,
        "liveTurnId": live_turn_id,
        "wakeWithoutRun": wake_without_run,
    });
    Ok(rendered)
}

fn run(request: Value) -> Result<Value, String> {
    let record = request
        .as_object()
        .ok_or_else(|| "invalidRequest".to_string())?;
    match record.get("op").and_then(Value::as_str) {
        Some("sessionHistory") => transcript::session_history(record),
        Some("indexTranscriptRecord") => transcript::index_record(record),
        Some("transcriptFinalAnswer") => transcript::final_answer(record),
        Some("emitTranscriptRecord") => transcript::emit(request),
        Some("transcriptSelection") => transcript::selection(record),
        Some("historyStateRows") => {
            let value = ch_op_history_state_rows(&request)?;
            let mut out = Map::new();
            out.insert(
                "value".to_string(),
                value.get("value").cloned().unwrap_or(Value::Null),
            );
            Ok(Value::Object(out))
        }
        Some("prefixHash") => {
            let value = ch_op_prefix_hash(&request)?;
            let mut out = Map::new();
            out.insert(
                "value".to_string(),
                value.get("value").cloned().unwrap_or(Value::Null),
            );
            Ok(Value::Object(out))
        }
        Some("fileIdentity") => ch_op_file_identity(&request),
        Some("findTranscript") => ch_op_find_transcript(&request),
        Some("scanBoundaryHash") => {
            let value = ch_op_scan_boundary_hash(&request)?;
            let mut out = Map::new();
            out.insert(
                "value".to_string(),
                value.get("value").cloned().unwrap_or(Value::Null),
            );
            Ok(Value::Object(out))
        }
        Some("messageText") => ch_value_result(Value::String(message_text_of(&request["message"]))),
        Some("fileChanged") => {
            let value = ch_op_changed(&request)?;
            let mut out = Map::new();
            out.insert(
                "value".to_string(),
                value.get("value").cloned().unwrap_or(Value::Null),
            );
            Ok(Value::Object(out))
        }
        Some("resumeStartSeq") => {
            let value = ch_op_resume_start_seq(&request)?;
            let mut out = Map::new();
            out.insert(
                "value".to_string(),
                value.get("value").cloned().unwrap_or(Value::Null),
            );
            Ok(Value::Object(out))
        }
        Some("writeSelectedOps") => ch_value_result(Value::String(
            Value::Array(transcript::selected_ops(record)).to_string(),
        )),
        Some("buildIndexParams") => {
            let params = transcript::index_params(
                &request["parsed"],
                request["offset"].clone(),
                request["byteLength"].clone(),
                request["visibleUser"].as_bool() == Some(true),
            );
            ch_value_result(Value::String(params.to_string()))
        }
        Some("turnListDigest") => {
            use sha2::{Digest, Sha256};
            let rows = record
                .get("rows")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if rows.is_empty() {
                let mut out = Map::new();
                out.insert("value".to_string(), Value::Null);
                return Ok(Value::Object(out));
            }
            let selected_before = record
                .get("selectedBefore")
                .and_then(Value::as_i64)
                .unwrap_or(0);
            let mut hasher = Sha256::new();
            for row in &rows[..rows.len() - 1] {
                hasher.update(format!("{row}\n"));
            }
            let last = &rows[rows.len() - 1];
            let last_turn = last
                .as_array()
                .and_then(|items| items.first())
                .cloned()
                .unwrap_or(Value::Null);
            let last_start = last
                .as_array()
                .and_then(|items| items.get(1))
                .cloned()
                .unwrap_or(Value::Null);
            let digest_input = serde_json::json!([last_turn, last_start, selected_before]);
            hasher.update(digest_input.to_string());
            let digest = hasher
                .finalize()
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect::<String>();
            let rendered = serde_json::json!({
                "turns": rows.len(),
                "digest": digest,
                "lastStart": last_start,
            });
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(rendered.to_string()));
            Ok(Value::Object(out))
        }
        Some("emitRecord") => ch_value_result(Value::String(emit_record(record)?.to_string())),
        Some("emitRecordAll") => {
            ch_value_result(Value::String(emit_record_all(record)?.to_string()))
        }
        Some("historyState") => {
            let rows = record
                .get("rows")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let pick = |key: &str| -> Option<String> {
                rows.iter().filter_map(Value::as_object).find_map(|row| {
                    if row.get("key").and_then(Value::as_str) == Some(key) {
                        row.get("value")
                            .and_then(Value::as_str)
                            .map(|text| text.to_string())
                    } else {
                        None
                    }
                })
            };
            let js_number = |text: &str| -> f64 {
                let trimmed = text.trim_matches([' ', '\t', '\n', '\r', '\u{000b}', '\u{000c}']);
                if trimmed.is_empty() {
                    return 0.0;
                }
                if let Some(hex) = trimmed
                    .strip_prefix("0x")
                    .or_else(|| trimmed.strip_prefix("0X"))
                {
                    return i64::from_str_radix(hex, 16).map_or(f64::NAN, |value| value as f64);
                }
                trimmed.parse::<f64>().unwrap_or(f64::NAN)
            };
            let values = [
                pick("dev"),
                pick("ino"),
                pick("size"),
                pick("mtime_ms"),
                pick("prefix_hash"),
                pick("scan_offset"),
                pick("scan_hash"),
            ];
            if values.iter().any(Option::is_none) {
                let mut out = Map::new();
                out.insert("value".to_string(), Value::Null);
                return Ok(Value::Object(out));
            }
            let numbers: Vec<f64> = values
                .iter()
                .enumerate()
                .filter(|(index, _)| matches!(index, 0 | 1 | 2 | 3 | 5))
                .map(|(_, value)| js_number(value.as_deref().unwrap_or("")))
                .collect();
            if numbers.iter().any(|value| !value.is_finite()) {
                return Err("invalidRequest".to_string());
            }
            let rendered = serde_json::json!({
                "dev": numbers[0],
                "ino": numbers[1],
                "size": numbers[2],
                "mtimeMs": numbers[3],
                "prefixHash": values[4].clone().unwrap_or_default(),
                "scanOffset": numbers[4],
                "scanHash": values[6].clone().unwrap_or_default(),
            });
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(rendered.to_string()));
            Ok(Value::Object(out))
        }
        Some("derivedTurnId") => {
            let seed = record
                .get("seed")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut out = Map::new();
            out.insert("id".to_string(), Value::String(derived_turn_id(seed)));
            Ok(Value::Object(out))
        }
        Some("noResponsePlaceholder") => {
            let message = record.get("message").cloned().unwrap_or(Value::Null);
            let expected = record
                .get("expectedText")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let result = (|| {
                let object = message.as_object()?;
                if object.get("model").and_then(Value::as_str) != Some("<synthetic>") {
                    return Some(false);
                }
                let content = object.get("content")?.as_array()?;
                if content.len() != 1 {
                    return Some(false);
                }
                let block = content[0].as_object()?;
                Some(
                    block.get("type").and_then(Value::as_str) == Some("text")
                        && block.get("text").and_then(Value::as_str) == Some(expected),
                )
            })()
            .unwrap_or(false);
            let mut out = Map::new();
            out.insert("value".to_string(), Value::Bool(result));
            Ok(Value::Object(out))
        }
        Some("turnRow") => {
            let row = record
                .get("row")
                .and_then(Value::as_object)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut entry = Map::new();
            entry.insert("seq".to_string(), required_number(row, "seq")?);
            entry.insert(
                "uuid".to_string(),
                Value::String(required_string(row, "uuid")?),
            );
            entry.insert("timestamp".to_string(), optional_string(row, "timestamp")?);
            let mut out = Map::new();
            out.insert("row".to_string(), Value::Object(entry));
            Ok(Value::Object(out))
        }
        Some("turnMetadata") => {
            let row = record
                .get("row")
                .and_then(Value::as_object)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut entry = Map::new();
            entry.insert(
                "turnId".to_string(),
                Value::String(required_string(row, "turn_id")?),
            );
            entry.insert("startSeq".to_string(), required_number(row, "start_seq")?);
            entry.insert("endSeq".to_string(), required_number(row, "end_seq")?);
            entry.insert("timestamp".to_string(), optional_string(row, "timestamp")?);
            entry.insert(
                "finalAnswerUuid".to_string(),
                optional_string(row, "final_answer_uuid")?,
            );
            let mut out = Map::new();
            out.insert("metadata".to_string(), Value::Object(entry));
            Ok(Value::Object(out))
        }
        Some("transcriptRow") => {
            let row = record
                .get("row")
                .and_then(Value::as_object)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let entry_type = required_string(row, "type")?;
            if entry_type != "user"
                && entry_type != "assistant"
                && entry_type != "system"
                && entry_type != "progress"
                && entry_type != "attachment"
            {
                return Err("invalidRequest".to_string());
            }
            let mut entry = Map::new();
            entry.insert("seq".to_string(), required_number(row, "seq")?);
            entry.insert(
                "uuid".to_string(),
                Value::String(required_string(row, "uuid")?),
            );
            entry.insert("type".to_string(), Value::String(entry_type));
            entry.insert("offset".to_string(), required_number(row, "offset")?);
            entry.insert("length".to_string(), required_number(row, "length")?);
            entry.insert(
                "session_id".to_string(),
                optional_string(row, "session_id")?,
            );
            let mut out = Map::new();
            out.insert("row".to_string(), Value::Object(entry));
            Ok(Value::Object(out))
        }
        Some("parseRecord") => {
            let line = record
                .get("line")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            Ok(serde_json::json!({"record": transcript::parse(line)}))
        }
        Some("sanitizeProjectPath") => {
            let path = record
                .get("value")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let sanitized: String = path
                .encode_utf16()
                .map(|unit| {
                    let ch = char::from_u32(u32::from(unit)).unwrap_or('\0');
                    if ch.is_ascii_alphanumeric() { ch } else { '-' }
                })
                .collect();
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(sanitized));
            Ok(Value::Object(out))
        }
        Some("textBeforeThinking") => Ok(serde_json::json!({
            "text": transcript::before_thinking(&request["message"])
        })),
        Some("messageThinking") => Ok(serde_json::json!({
            "text": message_thinking_of(&request["message"])
        })),
        Some("hasToolResult") => ch_value_result(Value::Bool(transcript::has_tool_result(
            &request["message"],
        ))),
        Some("toolResults") => {
            let message = record.get("message").cloned().unwrap_or(Value::Null);
            let mut results = Vec::new();
            if let Some(blocks) = content_blocks(&message) {
                for block in blocks.iter().filter_map(Value::as_object) {
                    if block.get("type").and_then(Value::as_str) != Some("tool_result") {
                        continue;
                    }
                    let Some(id) = block.get("tool_use_id").and_then(Value::as_str) else {
                        continue;
                    };
                    if id.is_empty() {
                        continue;
                    }
                    let text = match block.get("content") {
                        Some(Value::String(content)) => content.clone(),
                        Some(Value::Array(parts)) => parts
                            .iter()
                            .filter_map(|part| {
                                let object = part.as_object()?;
                                if object.get("type").and_then(Value::as_str) == Some("text") {
                                    object.get("text").and_then(Value::as_str)
                                } else {
                                    None
                                }
                            })
                            .collect::<Vec<_>>()
                            .join("\n"),
                        _ => String::new(),
                    };
                    let mut entry = Map::new();
                    entry.insert("id".to_string(), Value::String(id.to_string()));
                    entry.insert("text".to_string(), Value::String(text));
                    results.push(Value::Object(entry));
                }
            }
            let mut out = Map::new();
            out.insert("results".to_string(), Value::Array(results));
            Ok(Value::Object(out))
        }
        Some("timestampSeconds") => {
            let value = record.get("value").and_then(Value::as_str);
            let seconds = value
                .and_then(timestamp_ms)
                .map(|ms| Value::Number(ms.into()));
            let mut out = Map::new();
            out.insert(
                "seconds".to_string(),
                match seconds {
                    Some(number) => {
                        let millis = number.as_i64().unwrap_or(0);
                        Value::Number(
                            serde_json::Number::from_f64(millis as f64 / 1000.0)
                                .ok_or_else(|| "invalidRequest".to_string())?,
                        )
                    }
                    None => Value::Null,
                },
            );
            Ok(Value::Object(out))
        }
        Some("claudeMessage") => claude_message_value(record),
        Some("historyFragments") => history_fragments_value(record),
        Some("stringOrNull") => {
            let value = match record.get("value") {
                Some(Value::String(text)) => Value::String(text.clone()),
                _ => Value::Null,
            };
            let mut out = Map::new();
            out.insert("value".to_string(), value);
            Ok(Value::Object(out))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_claude_history_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(
    clippy::missing_safety_doc,
    reason = "The safety contract is in native/README.md"
)]
pub unsafe extern "C" fn openbot_claude_history_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|_| "invalidRequest".to_string())?;
        let value: Value = serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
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
