use crate::utf16_text::is_js_space;
use serde_json::{Map, Value};
use std::ffi::CStr;
use std::ffi::c_char;

const ROUTINE_HANDOFF_CHARS: f64 = 8000.0;
const ROUTINE_EXCERPT_CHARS: usize = 2000;
const ROUTINE_RUNS_HEADER: &str = "--- earlier runs of this routine (its own thread) ---";
const ROUTINE_CHAT_HEADER: &str = "--- recent messages ---";
const ROUTINE_DIGESTS_CHARS: i64 = 6000;

fn invalid() -> String {
    "invalidRequest".to_string()
}

struct Constants {
    start: String,
    end: String,
    marker: String,
}

struct Parts {
    packet: bool,
    history: String,
    digests: Vec<String>,
}

fn required_string(request: &Value, field: &str) -> Result<String, String> {
    match request.get(field) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn parse_constants(request: &Value) -> Result<Constants, String> {
    let record = match request.get("constants") {
        Some(Value::Object(record)) => record,
        _ => return Err(invalid()),
    };
    let start = match record.get("start") {
        Some(Value::String(text)) => text.clone(),
        _ => return Err(invalid()),
    };
    let end = match record.get("end") {
        Some(Value::String(text)) => text.clone(),
        _ => return Err(invalid()),
    };
    let marker = match record.get("marker") {
        Some(Value::String(text)) => text.clone(),
        _ => return Err(invalid()),
    };
    if start.is_empty() || marker.is_empty() {
        return Err(invalid());
    }
    Ok(Constants { start, end, marker })
}

fn trim_end_ascii(text: &str) -> &str {
    text.trim_end_matches(is_js_space)
}

fn packet_end(constants: &Constants) -> String {
    format!("\n{}", constants.end)
}

fn handoff_parts(handoff: Option<&str>, constants: &Constants) -> Parts {
    let end_marker = packet_end(constants);
    let body: Option<String> = match handoff {
        Some(text) if text.starts_with(&constants.start) && text.ends_with(&end_marker) => {
            let cut = text.len() - end_marker.len();
            Some(trim_end_ascii(&text[..cut]).to_string())
        }
        _ => None,
    };
    let packet = body.is_some();
    let text = body.unwrap_or_else(|| constants.start.clone());
    let mut split = text.split(&constants.marker);
    let history = split.next().unwrap_or(&constants.start).to_string();
    let digests: Vec<String> = split.map(ToString::to_string).collect();
    Parts {
        packet,
        history,
        digests,
    }
}

fn handoff_packet(history: &str, digests: &[String], constants: &Constants) -> String {
    let mut parts: Vec<&str> = vec![history];
    for digest in digests {
        parts.push(digest);
    }
    format!("{}\n{}", parts.join(&constants.marker), packet_end(constants))
}

fn unsent_handoff(current: &str, sent: Option<&str>, constants: &Constants) -> Option<String> {
    if Some(current) == sent {
        return None;
    }
    let now = handoff_parts(Some(current), constants);
    let before = handoff_parts(sent, constants);
    if sent.is_none() || !now.packet || now.history != before.history {
        return Some(current.to_string());
    }
    let unsent: Vec<String> = now
        .digests
        .iter()
        .filter(|digest| !before.digests.contains(digest))
        .cloned()
        .collect();
    if unsent.is_empty() {
        None
    } else {
        Some(handoff_packet(&constants.start, &unsent, constants))
    }
}

fn unsent_op(request: &Value) -> Result<Value, String> {
    let current = required_string(request, "current")?;
    let sent = match request.get("sent") {
        Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        _ => return Err(invalid()),
    };
    let constants = parse_constants(request)?;
    let result = unsent_handoff(&current, sent.as_deref(), &constants);
    let mut output = Map::new();
    output.insert(
        "result".to_string(),
        result.map_or(Value::Null, Value::String),
    );
    Ok(Value::Object(output))
}

fn has_history_op(request: &Value) -> Result<Value, String> {
    let handoff = required_string(request, "handoff")?;
    let new_chat_only = required_string(request, "newChatOnly")?;
    let constants = parse_constants(request)?;
    let parts = handoff_parts(Some(&handoff), &constants);
    let result = parts.packet && parts.history != constants.start && parts.history != new_chat_only;
    let mut output = Map::new();
    output.insert("result".to_string(), Value::Bool(result));
    Ok(Value::Object(output))
}

fn utf16_len_handoff(text: &str) -> usize {
    text.encode_utf16().count()
}

fn splits_pair(units: &[u16], position: usize) -> bool {
    position > 0
        && position < units.len()
        && (0xd800..=0xdbff).contains(&units[position - 1])
        && (0xdc00..=0xdfff).contains(&units[position])
}

fn history_excerpt(text: &str, limit: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    if units.len() <= limit {
        return text.to_string();
    }
    let marker = "\n[... omitted; use history_read with this messageId ...]\n";
    let marker_len = marker.encode_utf16().count();
    let decode = |from: usize, to: usize| -> String {
        String::from_utf16_lossy(&units[from..to.min(units.len())]).to_string()
    };
    if limit <= marker_len {
        let end = if splits_pair(&units, limit) { limit.saturating_sub(1) } else { limit };
        return decode(0, end);
    }
    let head_end = ((limit - marker_len) as f64 / 2.0).ceil() as usize;
    let head_end = if splits_pair(&units, head_end) { head_end.saturating_sub(1) } else { head_end };
    let head = decode(0, head_end);
    let tail_len = (limit - marker_len) / 2;
    let mut tail_start = units.len() - tail_len;
    if splits_pair(&units, tail_start) {
        tail_start += 1;
    }
    format!("{head}{marker}{}", decode(tail_start, units.len()))
}

fn number_field(request: &Value, key: &str) -> Result<i64, String> {
    request
        .get(key)
        .and_then(Value::as_i64)
        .ok_or_else(invalid)
}

fn number_or(request: &Value, key: &str, fallback: i64) -> Result<i64, String> {
    if request.get(key).is_some() {
        number_field(request, key)
    } else {
        Ok(fallback)
    }
}

fn render_handoff_op(request: &Value) -> Result<Value, String> {
    let header = required_string(request, "header")?;
    let handoff_end = required_string(request, "handoffEnd")?;
    let has_older = request.get("hasOlder").and_then(Value::as_bool) == Some(true);
    let steps_chars = number_or(request, "stepsChars", 2000)?;
    let recent_chars = number_or(request, "recentChars", 24000)?;
    let older_chars = number_or(request, "olderChars", 4000)?;
    let handoff_chars = number_or(request, "handoffChars", 32000)?;
    let header_chars = number_or(request, "headerChars", 2000)?;
    let row_id = |row: &Value| row.get("id").and_then(Value::as_str).unwrap_or("").to_string();
    let row_text = |row: &Value, key: &str| row.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let empty_rows: Vec<Value> = Vec::new();
    let recent_rows = request.get("recentRows").and_then(Value::as_array).unwrap_or(&empty_rows);
    let latest_rows = request.get("latestRows").and_then(Value::as_array).unwrap_or(&empty_rows);
    let mut step_lines: Vec<String> = Vec::new();
    let mut step_size: i64 = 0;
    for row in recent_rows {
        let Some(captured) = row.get("capturedText").and_then(Value::as_str) else {
            continue;
        };
        let limit = (1000i64).min(steps_chars - step_size).max(0) as usize;
        let line = history_excerpt(captured, limit);
        if step_size + utf16_len_handoff(&line) as i64 + 2 > steps_chars {
            break;
        }
        step_size += utf16_len_handoff(&line) as i64 + 2;
        step_lines.push(line);
    }
    let mut kept: Vec<(String, String)> = Vec::new();
    let mut recent_size: i64 = 0;
    for row in latest_rows {
        let text = history_excerpt(&row_text(row, "rendered"), 8000);
        recent_size += utf16_len_handoff(&text) as i64 + 2;
        kept.push((row_id(row), text));
    }
    let mut older: Vec<String> = Vec::new();
    let mut older_size: i64 = 0;
    let recent_budget = recent_chars + (steps_chars - step_size);
    for row in recent_rows {
        let id = row_id(row);
        if kept.iter().any(|(known, _)| known == &id) {
            continue;
        }
        let text = row_text(row, "rendered");
        if recent_size + utf16_len_handoff(&text) as i64 + 2 <= recent_budget {
            recent_size += utf16_len_handoff(&text) as i64 + 2;
            kept.push((id, text));
        } else if older_size + 600 + 2 <= older_chars {
            let excerpt = history_excerpt(&text, 600);
            older_size += utf16_len_handoff(&excerpt) as i64 + 2;
            older.push(excerpt);
        }
    }
    let mut spare = handoff_chars - header_chars - step_size - older_size - recent_size;
    for row in latest_rows {
        let id = row_id(row);
        let previous = kept
            .iter()
            .find(|(known, _)| known == &id)
            .map(|(_, text)| text.clone())
            .unwrap_or_default();
        let previous_len = utf16_len_handoff(&previous) as i64;
        let expanded = history_excerpt(&row_text(row, "rendered"), (previous_len + spare.max(0)) as usize);
        spare -= utf16_len_handoff(&expanded) as i64 - previous_len;
        if let Some(entry) = kept.iter_mut().find(|(known, _)| known == &id) {
            entry.1 = expanded;
        } else {
            kept.push((id, expanded));
        }
    }
    let empty_ids: Vec<Value> = Vec::new();
    let ordered_ids = request.get("orderedIds").and_then(Value::as_array).unwrap_or(&empty_ids);
    let recent_text = ordered_ids
        .iter()
        .filter_map(|entry| entry.as_str())
        .filter_map(|id| kept.iter().find(|(known, _)| known == id).map(|(_, text)| text.clone()))
        .collect::<Vec<String>>()
        .join("\n\n");
    let mut packet_parts: Vec<String> = vec![
        header,
        recent_text,
        "--- older excerpts ---".to_string(),
    ];
    for excerpt in older.iter().rev() {
        packet_parts.push(excerpt.clone());
    }
    packet_parts.push("--- captured work steps ---".to_string());
    if step_lines.is_empty() {
        packet_parts.push("Captured work steps are unavailable.".to_string());
    } else {
        packet_parts.extend(step_lines);
    }
    if has_older {
        packet_parts.push("More history is available through history_search/history_read.".to_string());
    }
    packet_parts.push(handoff_end);
    let packet = packet_parts.join("\n\n");
    let value = if utf16_len_handoff(&packet) as i64 > handoff_chars {
        "\u{1}budget".to_string()
    } else {
        packet
    };
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn newest_messages(source: &Value, budget: f64, excerpt_limit: usize) -> (String, i64) {
    let empty: Vec<Value> = Vec::new();
    let rows = source.get("rows").and_then(Value::as_array).unwrap_or(&empty);
    let mut kept: Vec<(String, String)> = Vec::new();
    let mut size: i64 = 0;
    for row in rows {
        let rendered = row.get("rendered").and_then(Value::as_str).unwrap_or("");
        let text = history_excerpt(rendered, excerpt_limit);
        let next = size + utf16_len_handoff(&text) as i64 + 2;
        if next as f64 > budget {
            break;
        }
        size = next;
        kept.push((row.get("id").and_then(Value::as_str).unwrap_or("").to_string(), text));
    }
    let ordered_ids = source.get("orderedIds").and_then(Value::as_array).unwrap_or(&empty);
    let text = ordered_ids
        .iter()
        .filter_map(Value::as_str)
        .filter_map(|id| kept.iter().find(|(known, _)| known == id).map(|(_, kept_text)| kept_text.clone()))
        .collect::<Vec<String>>()
        .join("\n\n");
    (text, size)
}

fn newest_messages_op(request: &Value) -> Result<Value, String> {
    let budget = number_field(request, "budget")? as f64;
    let excerpt_limit = number_field(request, "excerptLimit")? as usize;
    let (text, size) = newest_messages(request, budget, excerpt_limit);
    hh_value_result(Value::String(serde_json::json!({ "text": text, "size": size }).to_string()))
}

fn routine_handoff_op(request: &Value) -> Result<Value, String> {
    let header = required_string(request, "header")?;
    let handoff_end = required_string(request, "handoffEnd")?;
    let length = |text: &str| utf16_len_handoff(text) as f64;
    let budget = ROUTINE_HANDOFF_CHARS - length(&header) - length(&handoff_end) - 8.0;
    let has_runs = request
        .get("runs")
        .and_then(|runs| runs.get("rows"))
        .and_then(Value::as_array)
        .is_some_and(|rows| !rows.is_empty());
    let (runs_text, runs_size) = if has_runs {
        newest_messages(&request["runs"], budget / 2.0 - length(ROUTINE_RUNS_HEADER), ROUTINE_EXCERPT_CHARS)
    } else {
        (String::new(), 0)
    };
    let runs_chars = if runs_text.is_empty() { 0.0 } else { runs_size as f64 + length(ROUTINE_RUNS_HEADER) + 2.0 };
    let recent_budget = budget - runs_chars - length(ROUTINE_CHAT_HEADER);
    let (recent_text, _) = newest_messages(request.get("recent").unwrap_or(&Value::Null), recent_budget, ROUTINE_EXCERPT_CHARS);
    let mut parts: Vec<&str> = Vec::new();
    if !runs_text.is_empty() {
        parts.extend([ROUTINE_RUNS_HEADER, &runs_text]);
    }
    if !recent_text.is_empty() {
        parts.extend([ROUTINE_CHAT_HEADER, &recent_text]);
    }
    if parts.is_empty() {
        return hh_value_result(Value::Null);
    }
    parts.insert(0, &header);
    parts.push(&handoff_end);
    hh_value_result(Value::String(parts.join("\n\n")))
}

fn render_routine_op(request: &Value) -> Result<Value, String> {
    let runs_text = required_string(request, "runsText")?;
    let recent_text = required_string(request, "recentText")?;
    let value = if runs_text.is_empty() && recent_text.is_empty() {
        String::new()
    } else {
        let mut parts: Vec<String> = vec![required_string(request, "header")?];
        if !runs_text.is_empty() {
            parts.push(required_string(request, "runsHeader")?);
            parts.push(runs_text);
        }
        if !recent_text.is_empty() {
            parts.push(required_string(request, "chatHeader")?);
            parts.push(recent_text);
        }
        parts.push(required_string(request, "handoffEnd")?);
        parts.join("\n\n")
    };
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn hh_value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn hh_splits_pair(units: &[u16], index: usize) -> bool {
    if index == 0 || index > units.len() {
        return false;
    }
    let before = units[index - 1];
    let after = if index < units.len() { units[index] } else { 0 };
    (0xd800..=0xdbff).contains(&before) && (0xdc00..=0xdfff).contains(&after)
}

fn hh_op_history_excerpt(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text = record.get("text").and_then(Value::as_str).unwrap_or("");
    let limit = record.get("limit").and_then(Value::as_i64).unwrap_or(0);
    let units: Vec<u16> = text.encode_utf16().collect();
    if (units.len() as i64) <= limit {
        return hh_value_result(Value::String(text.to_string()));
    }
    let marker = "\n[... omitted; use history_read with this messageId ...]\n";
    let marker_units: Vec<u16> = marker.encode_utf16().collect();
    let marker_len = marker_units.len() as i64;
    let limit_usize = limit.max(0) as usize;
    let head_end = if limit <= marker_len {
        limit_usize
    } else {
        (((limit - marker_len) as f64) / 2.0).ceil() as usize
    };
    let head_end = if hh_splits_pair(&units, head_end) {
        head_end.saturating_sub(1)
    } else {
        head_end
    };
    let head = String::from_utf16_lossy(&units[..head_end.min(units.len())]);
    if limit <= marker_len {
        return hh_value_result(Value::String(head));
    }
    let tail_start = units.len() - (((limit - marker_len) as f64) / 2.0).floor() as usize;
    let tail_start = if hh_splits_pair(&units, tail_start) {
        tail_start + 1
    } else {
        tail_start
    };
    let tail = String::from_utf16_lossy(&units[tail_start.min(units.len())..]);
    hh_value_result(Value::String(format!("{}{}{}", head, marker, tail)))
}

fn hh_op_handoff_parts(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let handoff = record.get("handoff").and_then(Value::as_str);
    let start = record.get("start").and_then(Value::as_str).unwrap_or("");
    let packet_end = record.get("packetEnd").and_then(Value::as_str).unwrap_or("");
    let marker = record.get("marker").and_then(Value::as_str).unwrap_or("");
    let body: Option<String> = handoff.and_then(|text| {
        if text.starts_with(start) && text.ends_with(packet_end) {
            let trimmed = text[..text.len() - packet_end.len()].trim_end();
            Some(trimmed.to_string())
        } else {
            None
        }
    });
    let source = body.clone().unwrap_or_else(|| start.to_string());
    let parts: Vec<&str> = source.split(marker).collect();
    let history = parts.first().copied().unwrap_or(start).to_string();
    let digests: Vec<Value> = parts.iter().skip(1).map(|part| Value::String(part.to_string())).collect();
    let mut out = Map::new();
    out.insert("packet".to_string(), Value::Bool(body.is_some()));
    out.insert("history".to_string(), Value::String(history));
    out.insert("digests".to_string(), Value::Array(digests));
    hh_value_result(Value::Object(out))
}

fn field_texts(record: &Value, field: &str) -> Vec<String> {
    let items = record.get(field).and_then(Value::as_array);
    items.map_or_else(Vec::new, |items| items.iter().filter_map(Value::as_str).map(str::to_string).collect())
}

fn hh_op_handoff_packet(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let history = record.get("history").and_then(Value::as_str).unwrap_or("");
    let marker = record.get("marker").and_then(Value::as_str).unwrap_or("");
    let packet_end = record.get("packetEnd").and_then(Value::as_str).unwrap_or("");
    let digests = field_texts(request, "digests");
    let mut joined = history.to_string();
    for digest in &digests {
        joined.push_str(marker);
        joined.push_str(digest);
    }
    hh_value_result(Value::String(format!("{}\n{}", joined, packet_end)))
}

fn hh_op_append_routine_digest(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let history = record.get("history").and_then(Value::as_str).unwrap_or("").to_string();
    let marker = record.get("marker").and_then(Value::as_str).unwrap_or("");
    let packet_end = record.get("packetEnd").and_then(Value::as_str).unwrap_or("");
    let max_chars = record.get("maxChars").and_then(Value::as_i64).unwrap_or(ROUTINE_DIGESTS_CHARS);
    let mut digests: Vec<String> = field_texts(request, "digests");
    let mut history = history;
    if record.contains_key("handoff") {
        let parts = hh_op_handoff_parts(request)?;
        history = parts["value"]["history"].as_str().unwrap_or("").to_string();
        digests = field_texts(&parts["value"], "digests");
    }
    if let Some(digest) = record.get("newDigest").and_then(Value::as_str) {
        digests.push(digest.to_string());
    }
    while digests.len() > 1 {
        let joined_len: usize = digests.iter().map(|digest| digest.encode_utf16().count()).sum::<usize>()
            + marker.encode_utf16().count() * (digests.len() - 1);
        if (joined_len as i64) <= max_chars {
            break;
        }
        digests.remove(0);
    }
    let mut joined = history;
    for digest in &digests {
        joined.push_str(marker);
        joined.push_str(digest);
    }
    hh_value_result(Value::String(format!("{}\n{}", joined, packet_end)))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "historyExcerpt" => hh_op_history_excerpt(&request),
        "handoffParts" => hh_op_handoff_parts(&request),
        "handoffPacket" => hh_op_handoff_packet(&request),
        "appendRoutineDigest" => hh_op_append_routine_digest(&request),
        "unsentHandoff" => unsent_op(&request),
        "handoffHasHistory" => has_history_op(&request),
        "renderHandoff" => render_handoff_op(&request),
        "newestMessages" => newest_messages_op(&request),
        "routineHandoff" => routine_handoff_op(&request),
        "renderRoutine" => render_routine_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_handoff_history_v1(request: *const c_char) -> *mut c_char {
    if request.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|_| "invalidRequest".to_string())?;
        let value: Value =
            serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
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
    std::ffi::CString::new(answer)
        .map(std::ffi::CString::into_raw)
        .unwrap_or_else(|_| std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::run;
    use serde_json::json;

    #[test]
    fn rejects_unknown_op_with_utf8() {
        assert!(run(json!({ "op": "__desconocido_ñ__" })).is_err());
    }
}
