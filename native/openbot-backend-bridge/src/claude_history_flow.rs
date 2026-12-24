use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

const MAX_TRANSCRIPT_RECORD_BYTES: usize = 256 * 1024 * 1024;
const MAX_TURN_FRAGMENT_ITEMS: usize = 50;
const CLAUDE_NO_RESPONSE_TEXT: &str = "No response requested.";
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
const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];
const SCHEMA: &str = r#"
  CREATE TABLE IF NOT EXISTS entries (
    seq INTEGER PRIMARY KEY,
    uuid TEXT NOT NULL UNIQUE,
    type TEXT NOT NULL,
    offset INTEGER NOT NULL,
    length INTEGER NOT NULL,
    parent_uuid TEXT,
    timestamp TEXT,
    session_id TEXT,
    parent_tool_use_id TEXT,
    parent_agent_id TEXT,
    is_sidechain INTEGER NOT NULL,
    is_meta INTEGER NOT NULL,
    team_name TEXT,
    subtype TEXT,
    compact_metadata TEXT,
    visible_user INTEGER NOT NULL
  );
  CREATE INDEX IF NOT EXISTS entries_parent ON entries(parent_uuid);
  CREATE INDEX IF NOT EXISTS entries_type_seq ON entries(type, visible_user, seq);
  CREATE TABLE IF NOT EXISTS selected (seq INTEGER PRIMARY KEY);
  CREATE TABLE IF NOT EXISTS history_meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
  CREATE TABLE IF NOT EXISTS turn_metadata (
    turn_id TEXT PRIMARY KEY,
    start_seq INTEGER NOT NULL,
    end_seq INTEGER NOT NULL,
    timestamp TEXT,
    final_answer_uuid TEXT
  );
"#;

static INSTANCES: LazyLock<Mutex<HashMap<u64, TurnStreamState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, TurnStreamState>>, String> {
    INSTANCES.lock().map_err(|_| "internal".to_string())
}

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

fn required_string(row: &Map<String, Value>, key: &str) -> Result<String, String> {
    match row.get(key) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn required_number(row: &Map<String, Value>, key: &str) -> Result<Value, String> {
    match row.get(key) {
        Some(Value::Number(number)) => {
            let parsed = number.as_f64().ok_or_else(invalid)?;
            if parsed.is_finite() {
                Ok(Value::Number(number.clone()))
            } else {
                Err(invalid())
            }
        }
        _ => Err(invalid()),
    }
}

fn optional_string(row: &Map<String, Value>, key: &str) -> Result<Value, String> {
    match row.get(key) {
        Some(Value::String(text)) => Ok(Value::String(text.clone())),
        Some(Value::Null) => Ok(Value::Null),
        _ => Err(invalid()),
    }
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn sorted_value(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            entries.sort_by(|left, right| left.0.cmp(right.0));
            let mut sorted = Map::new();
            for (key, item) in entries {
                sorted.insert(key.clone(), sorted_value(item));
            }
            Value::Object(sorted)
        }
        Value::Array(items) => Value::Array(items.iter().map(sorted_value).collect()),
        _ => value.clone(),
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

fn value_number(value: Option<&Value>) -> Option<f64> {
    match value {
        Some(Value::Number(number)) => number.as_f64(),
        _ => None,
    }
}

fn strict_value_equal(left: Option<&Value>, right: Option<&Value>) -> bool {
    match (left, right) {
        (Some(Value::Number(a)), Some(Value::Number(b))) => a.as_f64() == b.as_f64(),
        (Some(a), Some(b)) => a == b,
        (None, None) => true,
        _ => false,
    }
}

fn number_less(left: Option<&Value>, right: Option<&Value>) -> bool {
    match (value_number(left), value_number(right)) {
        (Some(a), Some(b)) => a < b,
        _ => false,
    }
}

fn number_equal(left: Option<&Value>, right: Option<&Value>) -> bool {
    match (value_number(left), value_number(right)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

fn sha256_hex(data: &[u8]) -> String {
    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let mut message = data.to_vec();
    let bit_length = (data.len() as u64).wrapping_mul(8);
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_length.to_be_bytes());
    for chunk in message.chunks_exact(64) {
        let mut schedule = [0u32; 64];
        for index in 0..16 {
            let offset = index * 4;
            schedule[index] = u32::from_be_bytes([
                chunk[offset],
                chunk[offset + 1],
                chunk[offset + 2],
                chunk[offset + 3],
            ]);
        }
        for index in 16..64 {
            let s0 = schedule[index - 15].rotate_right(7)
                ^ schedule[index - 15].rotate_right(18)
                ^ (schedule[index - 15] >> 3);
            let s1 = schedule[index - 2].rotate_right(17)
                ^ schedule[index - 2].rotate_right(19)
                ^ (schedule[index - 2] >> 10);
            schedule[index] = schedule[index - 16]
                .wrapping_add(s0)
                .wrapping_add(schedule[index - 7])
                .wrapping_add(s1);
        }
        let mut a = state[0];
        let mut b = state[1];
        let mut c = state[2];
        let mut d = state[3];
        let mut e = state[4];
        let mut f = state[5];
        let mut g = state[6];
        let mut h = state[7];
        for index in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[index])
                .wrapping_add(schedule[index]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }
    let mut hex = String::with_capacity(64);
    for word in state {
        hex.push_str(&format!("{word:08x}"));
    }
    hex
}

pub fn derived_turn_id(seed: &str) -> String {
    let hex = sha256_hex(seed.as_bytes());
    let variant_nibble = u8::from_str_radix(&hex[16..17], 16).unwrap_or(0);
    let variant = format!("{:x}", (variant_nibble & 0x3) | 0x8);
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

fn iso_timestamp_ok(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() < 10 {
        return false;
    }
    if parse_digits(bytes, 0, 4).is_none() {
        return false;
    }
    if bytes[4] != b'-' || parse_digits(bytes, 5, 2).is_none() {
        return false;
    }
    if bytes[7] != b'-' || parse_digits(bytes, 8, 2).is_none() {
        return false;
    }
    if bytes.len() == 10 {
        return true;
    }
    if bytes[10] != b'T' {
        return false;
    }
    if bytes.len() < 16 {
        return false;
    }
    if parse_digits(bytes, 11, 2).is_none() || bytes[13] != b':' || parse_digits(bytes, 14, 2).is_none() {
        return false;
    }
    let mut index = 16;
    if bytes.get(index) == Some(&b':') {
        if parse_digits(bytes, index + 1, 2).is_none() {
            return false;
        }
        index += 3;
        if bytes.get(index) == Some(&b'.') {
            index += 1;
            let start = index;
            while bytes.get(index).is_some_and(|byte| byte.is_ascii_digit()) {
                index += 1;
            }
            if index == start {
                return false;
            }
        }
    }
    match bytes.get(index) {
        Some(&b'Z') => index + 1 == bytes.len(),
        Some(&b'+') | Some(&b'-') => {
            if index + 6 != bytes.len() {
                return false;
            }
            parse_digits(bytes, index + 1, 2).is_some()
                && bytes.get(index + 3) == Some(&b':')
                && parse_digits(bytes, index + 4, 2).is_some()
        }
        _ => false,
    }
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

fn timestamp_seconds(value: Option<&str>) -> Option<f64> {
    let text = value?;
    if !iso_timestamp_ok(text) {
        return None;
    }
    timestamp_ms(text).map(|millis| millis as f64 / 1000.0)
}

fn turn_started_at(timestamp: Option<&str>, sequence: &Value) -> Value {
    match timestamp_seconds(timestamp) {
        Some(seconds) => Value::from(seconds),
        None => sequence.clone(),
    }
}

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

fn trim_start_js(text: &str) -> &str {
    text.trim_start_matches(is_js_whitespace)
}

fn content_blocks(message: &Value) -> Option<&Vec<Value>> {
    message.get("content")?.as_array()
}

fn is_turn_context_block(text: &str) -> bool {
    CONTEXT_BLOCK_STARTS
        .iter()
        .any(|start| text.len() > start.len() && text.starts_with(start) && text.as_bytes()[start.len()] == b'\n')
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

fn before_thinking(message: &Value) -> String {
    let Some(blocks) = content_blocks(message) else {
        return String::new();
    };
    let Some(boundary) = blocks
        .iter()
        .position(|block| field_str(block, "type") == Some("thinking"))
    else {
        return String::new();
    };
    let is_text = |block: &Value| field_str(block, "type") == Some("text");
    let before: Vec<_> = blocks[..boundary]
        .iter()
        .filter(|block| is_text(block))
        .filter_map(|block| field_str(block, "text"))
        .collect();
    if before.is_empty() {
        return String::new();
    }
    let mut prefix = before.join("\n");
    if blocks[boundary + 1..]
        .iter()
        .any(|block| is_text(block) && field_str(block, "text").is_some())
    {
        prefix.push('\n');
    }
    prefix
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
        let (Some(id), Some(name)) = (
            block.get("id").and_then(Value::as_str),
            block.get("name").and_then(Value::as_str),
        ) else {
            continue;
        };
        if id.is_empty() || name.is_empty() {
            continue;
        }
        let bridged = bridged_name_of(block.get("input"));
        let entry = bridged.as_ref().and_then(|bridged_name| {
            builtin
                .iter()
                .find(|item| item.get("name").and_then(Value::as_str) == Some(bridged_name.as_str()))
        });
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
        calls.push(json!({ "id": id, "name": final_name }));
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

fn is_summary(text: &str) -> bool {
    text.starts_with(
        "This session is being continued from a previous conversation that ran out of context.",
    )
}

fn marker_space(character: char) -> bool {
    character.is_whitespace() || character == '\u{feff}'
}

fn interrupted(text: &str) -> bool {
    is_interrupt_marker_text(text.trim_matches(marker_space))
}

fn ends_step(message: &Value) -> bool {
    content_blocks(message).is_some_and(|blocks| {
        blocks.iter().any(|block| {
            field_str(block, "type") == Some("tool_use")
                && field_str(block, "id").is_some_and(|id| !id.is_empty())
                && field_str(block, "name").is_some_and(|name| !name.is_empty())
        })
    })
}

fn has_tool_result(message: &Value) -> bool {
    content_blocks(message).is_some_and(|blocks| {
        blocks
            .iter()
            .any(|block| field_str(block, "type") == Some("tool_result"))
    })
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
    block.get("type").and_then(Value::as_str) == Some("text")
        && block.get("text").and_then(Value::as_str) == Some(expected)
}

fn task_notification_turn_id(
    text: &str,
    session_id: Option<&str>,
    task_run_id: Option<&str>,
) -> Option<String> {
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
    let (Some(task_id), Some(session_id), Some(task_run_id)) = (task_id, session_id, task_run_id)
    else {
        return None;
    };
    if task_id.is_empty() || session_id.is_empty() || task_run_id.is_empty() {
        return None;
    }
    Some(derived_turn_id(&format!(
        "claude-task-turn\n{session_id}\n{task_id}\n{task_run_id}"
    )))
}

fn parse(line: &str) -> Option<Value> {
    let mut value: Value = serde_json::from_str(line).ok()?;
    field_str(&value, "uuid")?;
    if !matches!(
        field_str(&value, "type"),
        Some("user" | "assistant" | "system" | "progress" | "attachment")
    ) {
        return None;
    }
    value.as_object_mut()?.retain(|key, _| {
        matches!(
            key.as_str(),
            "uuid"
                | "type"
                | "parentUuid"
                | "timestamp"
                | "parentToolUseId"
                | "parent_tool_use_id"
                | "parentAgentId"
                | "parent_agent_id"
                | "sessionId"
                | "session_id"
                | "isSidechain"
                | "isMeta"
                | "teamName"
                | "subtype"
                | "compactMetadata"
                | "origin"
                | "message"
        )
    });
    Some(value)
}

fn index_params(parsed: &Value, offset: Value, length: Value, visible: bool) -> Value {
    let text = |key: &str| string_or_null(parsed.get(key));
    let either = |first: &str, second: &str| {
        field_str(parsed, first)
            .or_else(|| field_str(parsed, second))
            .map_or(Value::Null, |text| Value::String(text.to_string()))
    };
    let metadata = parsed
        .get("compactMetadata")
        .filter(|value| value.is_object())
        .map_or(Value::Null, |value| Value::String(sorted_value(value).to_string()));
    json!([
        field_str(parsed, "uuid").unwrap_or(""),
        field_str(parsed, "type").unwrap_or(""),
        offset,
        length,
        text("parentUuid"),
        text("timestamp"),
        either("sessionId", "session_id"),
        either("parentToolUseId", "parent_tool_use_id"),
        text("parentAgentId"),
        i32::from(parsed["isSidechain"].as_bool() == Some(true)),
        i32::from(parsed["isMeta"].as_bool() == Some(true)),
        text("teamName"),
        text("subtype"),
        metadata,
        i32::from(visible)
    ])
}

fn index_record_from_line(line: &str, offset: i64, byte_length: i64) -> Option<Value> {
    let parsed = parse(trim_js(line))?;
    let visible = if field_str(&parsed, "type") == Some("user") {
        let message = &parsed["message"];
        let text = message_text_of(message);
        !text.is_empty() && !interrupted(&text) && !is_summary(&text) && !has_tool_result(message)
    } else {
        false
    };
    Some(index_params(
        &parsed,
        Value::from(offset),
        Value::from(byte_length),
        visible,
    ))
}

fn parent_candidate_for_line(line: &str) -> Value {
    match parse(trim_js(line)) {
        Some(parsed) => json!({
            "complete": true,
            "includes": true,
            "uuid": string_or_null(parsed.get("uuid")),
            "parentUuid": string_or_null(parsed.get("parentUuid")),
        }),
        None => json!({
            "complete": true,
            "includes": true,
            "uuid": null,
            "parentUuid": null,
        }),
    }
}

fn line_chunk(input: &Map<String, Value>) -> Result<Value, String> {
    let carry = text_field(input, "c")?;
    let chunk = text_field(input, "k")?;
    let mut offset = input.get("o").and_then(Value::as_i64).ok_or_else(invalid)?;
    let index_mode = input.get("i").and_then(Value::as_bool).unwrap_or(false);
    let parent_uuid = input.get("p").and_then(Value::as_str).map(str::to_string);
    let combined = format!("{carry}{chunk}");
    if combined.len() > MAX_TRANSCRIPT_RECORD_BYTES {
        return value_result(json!({
            "l": [],
            "c": "",
            "o": offset,
            "t": true,
        }));
    }
    let mut lines: Vec<Value> = Vec::new();
    let mut remaining = combined.as_str();
    while let Some(newline) = remaining.find('\n') {
        let raw_line = &remaining[..newline];
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let byte_length = raw_line.len() as i64;
        let mut entry = Map::new();
        if index_mode {
            match index_record_from_line(line, offset, byte_length) {
                Some(params) => {
                    entry.insert("p".to_string(), params);
                }
                None => {
                    entry.insert("p".to_string(), Value::Null);
                }
            }
        }
        if let Some(parent) = parent_uuid.as_deref()
            && line.contains(parent)
        {
            entry.insert("d".to_string(), parent_candidate_for_line(line));
        }
        offset = offset.wrapping_add(byte_length).wrapping_add(1);
        entry.insert("o".to_string(), Value::from(offset));
        lines.push(Value::Object(entry));
        remaining = &remaining[newline + 1..];
    }
    let carry_value = remaining.to_string();
    value_result(json!({
        "l": lines,
        "c": carry_value,
        "o": offset,
        "t": false,
    }))
}

fn scan_state(input: &Map<String, Value>) -> Result<Value, String> {
    let stored = input.get("s").cloned().unwrap_or(Value::Null);
    let before = input
        .get("b")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let committed_prefix_hash = input.get("p").cloned().unwrap_or(Value::Null);
    let committed_scan_hash = input.get("h").cloned().unwrap_or(Value::Null);
    if stored.is_null() {
        return value_result(json!({ "r": true, "o": 0 }));
    }
    let stored_object = object(&stored)?;
    let reset = !strict_value_equal(stored_object.get("dev"), before.get("dev"))
        || !strict_value_equal(stored_object.get("ino"), before.get("ino"))
        || number_less(before.get("size"), stored_object.get("size"))
        || number_less(before.get("size"), stored_object.get("scanOffset"))
        || !strict_value_equal(Some(&committed_prefix_hash), stored_object.get("prefixHash"))
        || !strict_value_equal(Some(&committed_scan_hash), stored_object.get("scanHash"))
        || (number_equal(before.get("size"), stored_object.get("scanOffset"))
            && !strict_value_equal(before.get("mtimeMs"), stored_object.get("mtimeMs")));
    let start_offset = if reset {
        0.0
    } else {
        stored_object
            .get("scanOffset")
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
    };
    value_result(json!({ "r": reset, "o": start_offset }))
}

fn scan_verify(input: &Map<String, Value>) -> Result<Value, String> {
    let before = input
        .get("b")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let after_value = input.get("a").cloned().unwrap_or(Value::Null);
    if after_value.is_null() {
        return value_result(Value::Bool(true));
    }
    let after = after_value.as_object().ok_or_else(invalid)?;
    let num = |entry: &Map<String, Value>, key: &str| entry.get(key).and_then(Value::as_f64).unwrap_or(0.0);
    let changed = num(before, "dev") != num(after, "dev")
        || num(before, "ino") != num(after, "ino")
        || num(after, "size") < num(before, "size")
        || num(after, "mtimeMs") < num(before, "mtimeMs");
    let after_hash = input.get("p").cloned().unwrap_or(Value::Null);
    let hash_changed = !strict_value_equal(Some(&after_hash), before.get("prefixHash"));
    value_result(Value::Bool(changed || hash_changed))
}

fn js_number_string(value: &Value) -> String {
    match value {
        Value::Number(number) => number.to_string(),
        Value::String(text) => text.clone(),
        Value::Bool(flag) => flag.to_string(),
        Value::Null => "null".to_string(),
        _ => value.to_string(),
    }
}

fn history_state_rows(input: &Map<String, Value>) -> Result<Value, String> {
    let identity = input
        .get("i")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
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
            input.get("o").cloned().unwrap_or(Value::Null),
        ),
        (
            "scan_hash",
            input.get("h").cloned().unwrap_or(Value::Null),
        ),
    ];
    let rows: Vec<Value> = entries
        .into_iter()
        .map(|(key, value)| {
            Value::Array(vec![
                Value::String(key.to_string()),
                Value::String(js_number_string(&value)),
            ])
        })
        .collect();
    value_result(Value::Array(rows))
}

fn js_number(text: &str) -> f64 {
    let trimmed = text.trim_matches([' ', '\t', '\n', '\r', '\u{000b}', '\u{000c}']);
    if trimmed.is_empty() {
        return 0.0;
    }
    if let Some(hex) = trimmed.strip_prefix("0x").or_else(|| trimmed.strip_prefix("0X")) {
        return i64::from_str_radix(hex, 16).map_or(f64::NAN, |value| value as f64);
    }
    trimmed.parse::<f64>().unwrap_or(f64::NAN)
}

fn history_state_read(input: &Map<String, Value>) -> Result<Value, String> {
    let rows = input
        .get("r")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let keys = [
        "dev",
        "ino",
        "size",
        "mtime_ms",
        "prefix_hash",
        "scan_offset",
        "scan_hash",
    ];
    let mut values: [Option<String>; 7] = [None, None, None, None, None, None, None];
    for row in &rows {
        let Some(object) = row.as_object() else {
            return value_result(json!({"s": null, "e": "Invalid Claude history index row."}));
        };
        let Some(key) = object.get("key").and_then(Value::as_str) else {
            return value_result(json!({"s": null, "e": "Invalid SQLite column key."}));
        };
        let Some(value) = object.get("value").and_then(Value::as_str) else {
            return value_result(json!({"s": null, "e": "Invalid SQLite column value."}));
        };
        if let Some(index) = keys.iter().position(|candidate| *candidate == key)
            && values[index].is_none()
        {
            values[index] = Some(value.to_string());
        }
    }
    if values.iter().any(Option::is_none) {
        return value_result(json!({"s": null, "e": null}));
    }
    let numbers: Vec<f64> = values
        .iter()
        .enumerate()
        .filter(|(index, _)| matches!(index, 0 | 1 | 2 | 3 | 5))
        .map(|(_, value)| js_number(value.as_deref().unwrap_or("")))
        .collect();
    if numbers.iter().any(|value| !value.is_finite()) {
        return Err(invalid());
    }
    let state = json!({
        "dev": numbers[0],
        "ino": numbers[1],
        "size": numbers[2],
        "mtimeMs": numbers[3],
        "prefixHash": values[4].clone().unwrap_or_default(),
        "scanOffset": numbers[4],
        "scanHash": values[6].clone().unwrap_or_default(),
    });
    value_result(json!({"s": state, "e": null}))
}

fn preserved_ops(ids: &[&str], anchor: &str) -> Vec<Value> {
    if ids.is_empty() || anchor.is_empty() {
        return Vec::new();
    }
    let mut ops = Vec::with_capacity(ids.len() + 1);
    let mut parent = anchor;
    for &id in ids {
        ops.push(json!({"k": "s", "p": parent, "i": id}));
        parent = id;
    }
    ops.push(json!({"k": "r", "p": parent, "a": anchor, "f": ids[0]}));
    ops
}

fn segment_ops(head: &str, anchor: &str, tail: &str) -> Vec<Value> {
    if head.is_empty() || anchor.is_empty() || tail.is_empty() {
        return Vec::new();
    }
    vec![
        json!({"k": "s", "p": anchor, "i": head}),
        json!({"k": "r", "p": tail, "a": anchor, "f": head}),
    ]
}

fn filtered_selection_ops(ops: Vec<Value>) -> Vec<Value> {
    ops.into_iter()
        .filter(|op| {
            let Some(object) = op.as_object() else {
                return false;
            };
            match object.get("k").and_then(Value::as_str) {
                Some("s") => {
                    object.get("p").and_then(Value::as_str).is_some_and(|value| !value.is_empty())
                        && object.get("i").and_then(Value::as_str).is_some_and(|value| !value.is_empty())
                }
                Some("r") => {
                    object.get("p").and_then(Value::as_str).is_some_and(|value| !value.is_empty())
                        && object.get("a").and_then(Value::as_str).is_some_and(|value| !value.is_empty())
                        && object.get("f").and_then(Value::as_str).is_some_and(|value| !value.is_empty())
                }
                _ => false,
            }
        })
        .collect()
}

fn selection(input: &Map<String, Value>) -> Result<Value, String> {
    let Some(row) = input.get("r").and_then(Value::as_object) else {
        return value_result(json!({"c": [], "o": [], "e": "Invalid Claude history compaction row."}));
    };
    let metadata = match row.get("compact_metadata") {
        Some(Value::String(text)) => text.as_str(),
        Some(Value::Null) => return value_result(json!({"c": [], "o": [], "k": true})),
        Some(_) => {
            return value_result(json!({"c": [], "o": [], "e": "Invalid SQLite column compact_metadata."}));
        }
        None => {
            return value_result(json!({"c": [], "o": [], "e": "Invalid SQLite column compact_metadata."}));
        }
    };
    let Ok(parsed) = serde_json::from_str::<Value>(metadata) else {
        return value_result(json!({"c": [], "o": []}));
    };
    let preserved = &parsed["preservedMessages"];
    if let Some(values) = preserved["uuids"].as_array() {
        let ids: Vec<&str> = values.iter().filter_map(Value::as_str).collect();
        let ops = preserved_ops(&ids, field_str(preserved, "anchorUuid").unwrap_or(""));
        return value_result(json!({"c": ids, "o": filtered_selection_ops(ops)}));
    }
    let segment = &parsed["preservedSegment"];
    let head = field_str(segment, "headUuid").unwrap_or("");
    let anchor = field_str(segment, "anchorUuid").unwrap_or("");
    let tail = field_str(segment, "tailUuid").unwrap_or("");
    let ops = segment_ops(head, anchor, tail);
    value_result(json!({"c": [head], "o": filtered_selection_ops(ops)}))
}

fn decode_turn_row(input: &Map<String, Value>) -> Result<Value, String> {
    let row = input
        .get("r")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let mut entry = Map::new();
    entry.insert("q".to_string(), required_number(row, "seq")?);
    entry.insert("u".to_string(), Value::String(required_string(row, "uuid")?));
    entry.insert("t".to_string(), optional_string(row, "timestamp")?);
    Ok(Value::Object(entry))
}

fn decode_turn_metadata(row: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let mut entry = Map::new();
    entry.insert("turnId".to_string(), Value::String(required_string(row, "turn_id")?));
    entry.insert("startSeq".to_string(), required_number(row, "start_seq")?);
    entry.insert("endSeq".to_string(), required_number(row, "end_seq")?);
    entry.insert("timestamp".to_string(), optional_string(row, "timestamp")?);
    entry.insert(
        "finalAnswerUuid".to_string(),
        optional_string(row, "final_answer_uuid")?,
    );
    Ok(entry)
}

fn metadata_fragment(input: &Map<String, Value>) -> Result<Value, String> {
    let row = input
        .get("r")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let metadata = decode_turn_metadata(row)?;
    let timestamp = metadata.get("timestamp").and_then(Value::as_str);
    let start_seq = metadata.get("startSeq").cloned().unwrap_or(Value::from(0));
    let started_at = turn_started_at(timestamp, &start_seq);
    let mut fragment = Map::new();
    fragment.insert(
        "turnId".to_string(),
        metadata.get("turnId").cloned().unwrap_or(Value::Null),
    );
    fragment.insert("status".to_string(), Value::String("completed".to_string()));
    fragment.insert("startedAt".to_string(), started_at);
    fragment.insert("items".to_string(), Value::Array(Vec::new()));
    fragment.insert("complete".to_string(), Value::Bool(true));
    value_result(json!({
        "s": metadata.get("startSeq").cloned().unwrap_or(Value::from(0)),
        "f": Value::Object(fragment),
    }))
}

fn final_answer(input: &Map<String, Value>) -> Result<Value, String> {
    let line = text_field(input, "l")?;
    let expected = text_field(input, "n")?;
    let mut answer = string_or_null(input.get("f"));
    if let Some(entry) = parse(line)
        && field_str(&entry, "type") == Some("assistant")
        && !is_no_response_placeholder(&entry["message"], expected)
    {
        let message = &entry["message"];
        let text = message_text_of(message);
        let thinking = !message_thinking_of(message).is_empty();
        let prefix = if thinking {
            before_thinking(message)
        } else {
            String::new()
        };
        if ends_step(message) {
            answer = Value::Null;
        } else if text.encode_utf16().count() > prefix.encode_utf16().count() {
            answer = entry["uuid"].clone();
        } else if thinking {
            answer = Value::Null;
        }
    }
    value_result(json!({ "f": answer }))
}

fn required_column_string(row: &Map<String, Value>, key: &str) -> Result<Value, String> {
    match row.get(key) {
        Some(Value::String(text)) => Ok(Value::String(text.clone())),
        _ => Err(format!("Invalid SQLite column {key}.")),
    }
}

fn required_column_number(row: &Map<String, Value>, key: &str) -> Result<Value, String> {
    match row.get(key) {
        Some(Value::Number(number)) => {
            let parsed = number.as_f64().ok_or_else(invalid)?;
            if parsed.is_finite() {
                Ok(Value::Number(number.clone()))
            } else {
                Err(format!("Invalid SQLite column {key}."))
            }
        }
        _ => Err(format!("Invalid SQLite column {key}.")),
    }
}

fn optional_column_string(row: &Map<String, Value>, key: &str) -> Result<Value, String> {
    match row.get(key) {
        Some(Value::String(text)) => Ok(Value::String(text.clone())),
        Some(Value::Null) => Ok(Value::Null),
        _ => Err(format!("Invalid SQLite column {key}.")),
    }
}

fn digest_prepare(input: &Map<String, Value>) -> Result<Value, String> {
    let rows = input
        .get("r")
        .and_then(Value::as_array)
        .cloned()
        .ok_or_else(invalid)?;
    if rows.is_empty() {
        return value_result(json!({"e": null, "s": null, "r": null}));
    }
    let mut prepared: Vec<Value> = Vec::with_capacity(rows.len());
    for raw in &rows {
        let Some(row) = raw.as_object() else {
            return value_result(json!({"e": "Invalid Claude history turn row.", "s": null, "r": null}));
        };
        let turn_id = match required_column_string(row, "turn_id") {
            Ok(value) => value,
            Err(error) => return value_result(json!({"e": error, "s": null, "r": null})),
        };
        let start_seq = match required_column_number(row, "start_seq") {
            Ok(value) => value,
            Err(error) => return value_result(json!({"e": error, "s": null, "r": null})),
        };
        let end_seq = match required_column_number(row, "end_seq") {
            Ok(value) => value,
            Err(error) => return value_result(json!({"e": error, "s": null, "r": null})),
        };
        let final_answer = match optional_column_string(row, "final_answer_uuid") {
            Ok(value) => value,
            Err(error) => return value_result(json!({"e": error, "s": null, "r": null})),
        };
        prepared.push(Value::Array(vec![turn_id, start_seq.clone(), end_seq, final_answer]));
    }
    let last_start = prepared
        .last()
        .and_then(Value::as_array)
        .and_then(|items| items.get(1))
        .cloned()
        .unwrap_or(Value::Null);
    value_result(json!({"e": null, "s": last_start, "r": prepared}))
}

fn turn_list_digest(input: &Map<String, Value>) -> Result<Value, String> {
    let rows = input
        .get("r")
        .and_then(Value::as_array)
        .cloned()
        .ok_or_else(invalid)?;
    if rows.is_empty() {
        return value_result(Value::Null);
    }
    let selected_before = input.get("c").and_then(Value::as_i64).unwrap_or(0);
    let mut hasher_input: Vec<u8> = Vec::new();
    for row in &rows[..rows.len() - 1] {
        hasher_input.extend_from_slice(format!("{row}\n").as_bytes());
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
    let digest_input = json!([last_turn, last_start, selected_before]);
    hasher_input.extend_from_slice(digest_input.to_string().as_bytes());
    let digest = sha256_hex(&hasher_input);
    value_result(json!({
        "turns": rows.len(),
        "digest": digest,
        "lastStart": last_start,
    }))
}

fn resume_read(input: &Map<String, Value>) -> Result<Value, String> {
    let resume_key = text_field(input, "k")?;
    let none = || {
        value_result(json!({
            "l": null,
            "u": null,
            "d": null,
        }))
    };
    let Some(row) = input.get("r").and_then(Value::as_object) else {
        return none();
    };
    let Some(raw) = row.get("value").and_then(Value::as_str) else {
        return none();
    };
    let Ok(parsed) = serde_json::from_str::<Value>(raw) else {
        return none();
    };
    let Some(stored) = parsed.as_object() else {
        return none();
    };
    if stored.get("key").and_then(Value::as_str) != Some(resume_key) {
        return none();
    }
    let Some(turns) = stored.get("turns").filter(|value| value.is_number()).cloned() else {
        return none();
    };
    let digest = match stored.get("digest") {
        Some(Value::String(text)) => Value::String(text.clone()),
        _ => Value::Null,
    };
    value_result(json!({
        "l": turns,
        "u": turns,
        "d": digest,
    }))
}

fn resume_start_seq(input: &Map<String, Value>) -> Result<Value, String> {
    let stored_turns = input.get("a");
    let current_turns = input.get("c");
    let stored_digest = input.get("b");
    let current_digest = input.get("d");
    let turns_match = match (
        stored_turns.and_then(|value| value.as_f64()),
        current_turns.and_then(|value| value.as_f64()),
    ) {
        (Some(left), Some(right)) => left == right,
        (None, None) => true,
        _ => false,
    };
    let digest_match = match (
        stored_digest.and_then(Value::as_str),
        current_digest.and_then(Value::as_str),
    ) {
        (Some(left), Some(right)) => left == right,
        (None, None) => true,
        _ => false,
    };
    let result = if turns_match && digest_match {
        input.get("e").cloned().unwrap_or(Value::from(0))
    } else {
        Value::from(0)
    };
    value_result(result)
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
        task_notification_turn_id(&text, session_id.as_deref(), task_run_id.as_deref())
    } else {
        None
    };
    let api_message_id = if message_type == "assistant" {
        message.get("id").and_then(Value::as_str).map(str::to_string)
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
    synth.insert("seq".to_string(), request.get("seq").cloned().unwrap_or(Value::Null));
    synth.insert("isFirst".to_string(), Value::Bool(is_first));
    synth.insert("type".to_string(), Value::String(message_type.clone()));
    synth.insert("uuid".to_string(), request.get("uuid").cloned().unwrap_or(Value::Null));
    synth.insert("text".to_string(), Value::String(text.clone()));
    synth.insert(
        "toolResults".to_string(),
        Value::Array(if message_type == "user" {
            tool_results_of(&message)
        } else {
            Vec::new()
        }),
    );
    synth.insert("isTaskNotification".to_string(), Value::Bool(is_task_notification));
    synth.insert("isInterrupt".to_string(), Value::Bool(is_interrupt_marker_text(&text)));
    synth.insert(
        "isLocalCommand".to_string(),
        Value::Bool(is_local_command_text(trim_start_js(&text))),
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
            before_thinking(&message)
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
    synth.insert(
        "wakeWithoutRun".to_string(),
        Value::Bool(wake_without_run),
    );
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
                let mut item = json!({
                    "id": text_of(result, "id"),
                    "type": "toolCall",
                    "status": "completed",
                });
                if let Some(result_text) = opt_text(result, "text").filter(|text| !text.is_empty()) {
                    item["text"] = Value::String(result_text);
                }
                items.push(sorted_value(&item));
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
                items.push(sorted_value(&json!({
                    "id": uuid,
                    "type": "userMessage",
                    "clientId": uuid,
                    "content": [{ "type": "text", "text": text }],
                })));
            }
        }
    } else if message_type == "assistant"
        && record.get("isNoResponsePlaceholder").and_then(Value::as_bool) != Some(true)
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
                    items.push(sorted_value(&json!({
                        "id": format!("{uuid}:narration"),
                        "type": "agentMessage",
                        "phase": "commentary",
                        "text": before_thinking,
                    })));
                }
            }
            if !thinking.is_empty() {
                items.push(sorted_value(&json!({
                    "id": format!("{uuid}:reasoning"),
                    "type": "agentMessage",
                    "phase": "commentary",
                    "text": thinking,
                })));
            }
            let before_len = before_thinking
                .chars()
                .map(|ch| ch.len_utf16())
                .sum::<usize>();
            let units: Vec<u16> = text.encode_utf16().collect();
            let answer_text = String::from_utf16_lossy(&units[before_len.min(units.len())..]);
            if !answer_text.is_empty() {
                let is_final = record.get("isFinalAnswer").and_then(Value::as_bool) == Some(true);
                let mut item = json!({
                    "id": uuid,
                    "type": "agentMessage",
                    "text": answer_text,
                });
                if !(is_final && !ends_step) {
                    item["phase"] = Value::from("commentary");
                }
                items.push(sorted_value(&item));
            }
            for call_value in &tool_calls {
                let Some(call) = call_value.as_object() else {
                    continue;
                };
                items.push(sorted_value(&json!({
                    "id": text_of(call, "id"),
                    "type": "toolCall",
                    "name": text_of(call, "name"),
                    "status": "in_progress",
                })));
            }
        }
    }
    Ok(sorted_value(&json!({
        "items": items,
        "liveTurnId": live_turn_id,
        "wakeWithoutRun": wake_without_run,
    })))
}

struct TurnStreamState {
    turn_id: String,
    started_at: Value,
    start_seq: Value,
    final_answer_uuid: Value,
    builtin_catalog: Vec<Value>,
    no_response_text: String,
    items: Vec<Value>,
    item_offset: i64,
    live_turn_id: Option<String>,
    wake_without_run: bool,
}

impl TurnStreamState {
    fn fragment(&mut self, complete: bool) -> Value {
        let count = self.items.len();
        let items = std::mem::take(&mut self.items);
        let mut fragment = Map::new();
        fragment.insert("turnId".to_string(), Value::String(self.turn_id.clone()));
        if let Some(live) = &self.live_turn_id
            && !live.is_empty()
        {
            fragment.insert("liveTurnId".to_string(), Value::String(live.clone()));
        }
        fragment.insert("status".to_string(), Value::String("completed".to_string()));
        fragment.insert("startedAt".to_string(), self.started_at.clone());
        fragment.insert("itemOffset".to_string(), Value::from(self.item_offset));
        fragment.insert("items".to_string(), Value::Array(items));
        fragment.insert("complete".to_string(), Value::Bool(complete));
        self.item_offset = self.item_offset.wrapping_add(count as i64);
        Value::Object(fragment)
    }

    fn plan(&mut self, line: &str, seq: Value, row_session_id: Value) -> Result<Option<Value>, String> {
        let Some(entry) = parse(line) else {
            return Ok(None);
        };
        let entry_type = field_str(&entry, "type").unwrap_or("").to_string();
        if !matches!(entry_type.as_str(), "user" | "assistant" | "system") {
            return Ok(None);
        }
        let entry_object = entry.as_object().ok_or_else(invalid)?;
        let session = pick_field(entry_object, "sessionId", "session_id")
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| row_session_id.as_str().map(str::to_string))
            .unwrap_or_default();
        let run_id = entry
            .get("origin")
            .filter(|origin| field_str(origin, "kind") == Some("task-notification"))
            .and_then(|origin| field_str(origin, "runId"))
            .filter(|id| !id.is_empty())
            .map_or(Value::Null, |id| Value::String(id.to_string()));
        let is_first = strict_value_equal(Some(&seq), Some(&self.start_seq));
        let entry_uuid = entry.get("uuid").cloned().unwrap_or(Value::Null);
        let is_final = strict_value_equal(Some(&self.final_answer_uuid), entry.get("uuid"));
        let entry_message = entry.get("message").cloned().unwrap_or(Value::Null);
        let mut request = Map::new();
        request.insert("seq".to_string(), seq);
        request.insert("isFirst".to_string(), Value::Bool(is_first));
        request.insert("type".to_string(), Value::String(entry_type));
        request.insert("uuid".to_string(), entry_uuid);
        request.insert("message".to_string(), entry_message);
        request.insert("sessionId".to_string(), Value::String(session));
        request.insert("taskRunId".to_string(), run_id);
        request.insert("isFinalAnswer".to_string(), Value::Bool(is_final));
        request.insert(
            "liveTurnId".to_string(),
            self.live_turn_id
                .as_ref()
                .map_or(Value::Null, |live| Value::String(live.clone())),
        );
        request.insert("wakeWithoutRun".to_string(), Value::Bool(self.wake_without_run));
        request.insert(
            "builtinCatalog".to_string(),
            Value::Array(self.builtin_catalog.clone()),
        );
        request.insert(
            "noResponseText".to_string(),
            Value::String(self.no_response_text.clone()),
        );
        Ok(Some(emit_record_all(&request)?))
    }

    fn push(
        &mut self,
        line: &str,
        seq: Value,
        row_session_id: Value,
    ) -> Result<Vec<Value>, String> {
        let Some(plan) = self.plan(line, seq, row_session_id)? else {
            return Ok(Vec::new());
        };
        let live = plan.get("liveTurnId").and_then(Value::as_str).map(str::to_string);
        let wake = plan.get("wakeWithoutRun").and_then(Value::as_bool).unwrap_or(false);
        self.live_turn_id = live;
        self.wake_without_run = wake;
        let items = plan
            .get("items")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut fragments = Vec::new();
        for item in items {
            self.items.push(item);
            if self.items.len() == MAX_TURN_FRAGMENT_ITEMS {
                fragments.push(self.fragment(false));
            }
        }
        Ok(fragments)
    }

    fn finish(&mut self) -> Value {
        self.fragment(true)
    }
}

fn turn_stream_create(input: &Map<String, Value>) -> Result<Value, String> {
    let turn = input
        .get("t")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let turn_id = required_string(turn, "turnId")?;
    let start_seq = required_number(turn, "startSeq")?;
    let timestamp = optional_string(turn, "timestamp")?;
    let final_answer_uuid = optional_string(turn, "finalAnswerUuid")?;
    let builtin_catalog = input
        .get("c")
        .and_then(Value::as_array)
        .cloned()
        .ok_or_else(invalid)?;
    let no_response_text = input
        .get("n")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| CLAUDE_NO_RESPONSE_TEXT.to_string());
    let started_at = turn_started_at(timestamp.as_str(), &start_seq);
    let state = TurnStreamState {
        turn_id,
        started_at,
        start_seq,
        final_answer_uuid,
        builtin_catalog,
        no_response_text,
        items: Vec::new(),
        item_offset: 0,
        live_turn_id: None,
        wake_without_run: false,
    };
    let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
    instances()?.insert(instance, state);
    value_result(Value::from(instance))
}

fn turn_stream_push(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = input.get("i").and_then(Value::as_u64).ok_or_else(invalid)?;
    let line = text_field(input, "l")?;
    let seq = input.get("q").filter(|value| value.is_number()).cloned().ok_or_else(invalid)?;
    let row_session_id = input.get("s").cloned().unwrap_or(Value::Null);
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    let fragments = state.push(line, seq, row_session_id)?;
    value_result(Value::Array(fragments))
}

fn turn_stream_finish(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = input.get("i").and_then(Value::as_u64).ok_or_else(invalid)?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    value_result(state.finish())
}

fn turn_stream_drop(input: &Map<String, Value>) -> Result<Value, String> {
    let instance = input.get("i").and_then(Value::as_u64).ok_or_else(invalid)?;
    instances()?.remove(&instance);
    value_result(Value::Null)
}

fn turn_end_seq(input: &Map<String, Value>) -> Result<Value, String> {
    let next = input.get("n").cloned().unwrap_or(Value::Null);
    let Some(row) = next.as_object() else {
        return value_result(json!(9_007_199_254_740_991u64));
    };
    match row.get("seq") {
        Some(Value::Number(number)) if number.as_f64().is_some_and(f64::is_finite) => {
            value_result(Value::Number(number.clone()))
        }
        Some(Value::Null) | None => value_result(json!(9_007_199_254_740_991u64)),
        Some(_) => Err(invalid()),
    }
}

fn sanitize_project_path(path: &str) -> String {
    path.encode_utf16()
        .map(|unit| {
            let ch = char::from_u32(u32::from(unit)).unwrap_or('\0');
            if ch.is_ascii_alphanumeric() { ch } else { '-' }
        })
        .collect()
}

fn optional_text(input: &Map<String, Value>, key: &str) -> Result<Option<String>, String> {
    match input.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(invalid()),
    }
}

fn find_transcript(input: &Map<String, Value>) -> Result<Value, String> {
    let thread_id = text_field(input, "t")?;
    let cwd = optional_text(input, "c")?;
    let configured_directory = optional_text(input, "d")?;
    let configured_project_name = optional_text(input, "n")?;
    let home_dir = optional_text(input, "h")?;
    let config_dir_env = optional_text(input, "ce")?;
    let project_dir_name_env = optional_text(input, "pe")?;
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
            return value_result(json!({"p": exact.to_string_lossy().into_owned()}));
        }
    }
    let Ok(entries) = std::fs::read_dir(&projects) else {
        return value_result(json!({"p": null}));
    };
    for entry in entries.flatten() {
        let folder = entry.path();
        if !folder.is_dir() {
            continue;
        }
        let candidate = folder.join(&file_name);
        if candidate.is_file() {
            return value_result(json!({"p": candidate.to_string_lossy().into_owned()}));
        }
    }
    value_result(json!({"p": null}))
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    match op {
        "claudeHistoryFlow.sc" => value_result(Value::String(SCHEMA.to_string())),
        "claudeHistoryFlow.lc" => line_chunk(input),
        "claudeHistoryFlow.ss" => scan_state(input),
        "claudeHistoryFlow.sv" => scan_verify(input),
        "claudeHistoryFlow.hsr" => history_state_rows(input),
        "claudeHistoryFlow.hs" => history_state_read(input),
        "claudeHistoryFlow.sel" => selection(input),
        "claudeHistoryFlow.tr" => value_result(decode_turn_row(input)?),
        "claudeHistoryFlow.tm" => {
            let row = input
                .get("r")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(Value::Object(decode_turn_metadata(row)?))
        }
        "claudeHistoryFlow.mf" => metadata_fragment(input),
        "claudeHistoryFlow.fa" => final_answer(input),
        "claudeHistoryFlow.dp" => digest_prepare(input),
        "claudeHistoryFlow.tld" => turn_list_digest(input),
        "claudeHistoryFlow.rr" => resume_read(input),
        "claudeHistoryFlow.rss" => resume_start_seq(input),
        "claudeHistoryFlow.tsc" => turn_stream_create(input),
        "claudeHistoryFlow.tsp" => turn_stream_push(input),
        "claudeHistoryFlow.tsf" => turn_stream_finish(input),
        "claudeHistoryFlow.tsd" => turn_stream_drop(input),
        "claudeHistoryFlow.te" => turn_end_seq(input),
        "claudeHistoryFlow.ft" => find_transcript(input),
        _ => Err(invalid()),
    }
}
