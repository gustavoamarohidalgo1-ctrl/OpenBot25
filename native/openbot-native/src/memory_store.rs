use serde_json::{Map, Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

fn is_js_whitespace(ch: char) -> bool {
    ch.is_whitespace() || ch == '\u{FEFF}'
}

fn is_ascii_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

fn collapse_whitespace(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_run = false;
    for ch in text.chars() {
        if is_js_whitespace(ch) {
            if !in_run {
                out.push(' ');
                in_run = true;
            }
        } else {
            out.push(ch);
            in_run = false;
        }
    }
    out
}

fn normalize_text(value: &str) -> String {
    collapse_whitespace(value).trim().to_lowercase()
}

fn normalize_site(hostname: &str, max_length: usize) -> Option<String> {
    let lowered = hostname.to_ascii_lowercase();
    let without_dot = lowered.strip_suffix('.').unwrap_or(&lowered);
    let site = without_dot.strip_prefix("www.").unwrap_or(without_dot);
    if site.is_empty() || site.chars().count() > max_length {
        None
    } else {
        Some(site.to_string())
    }
}

fn sites_for_host(site: Option<&str>) -> Vec<String> {
    let Some(site) = site else {
        return Vec::new();
    };
    if site.is_empty() {
        return Vec::new();
    }
    let labels: Vec<&str> = site.split('.').collect();
    let numeric = site
        .bytes()
        .all(|byte| byte.is_ascii_digit() || byte == b'.');
    if labels.len() < 2 || numeric || site.contains(':') {
        return vec![site.to_string()];
    }
    let mut out = Vec::new();
    for index in 0..labels.len().saturating_sub(1) {
        out.push(labels[index..].join("."));
    }
    out
}

fn match_close_at(bytes: &[u8], start: usize, block: &[u8]) -> Option<usize> {
    if bytes.get(start) != Some(&b'<') {
        return None;
    }
    let mut pos = start + 1;
    while pos < bytes.len() && is_ascii_space(bytes[pos]) {
        pos += 1;
    }
    if bytes.get(pos) != Some(&b'/') {
        return None;
    }
    pos += 1;
    while pos < bytes.len() && is_ascii_space(bytes[pos]) {
        pos += 1;
    }
    if bytes.len() - pos < block.len() {
        return None;
    }
    if bytes[pos..pos + block.len()].eq_ignore_ascii_case(block) {
        Some(pos + block.len())
    } else {
        None
    }
}

fn prompt_line(text: &str, block: &str) -> String {
    let collapsed = collapse_whitespace(text);
    let bytes = collapsed.as_bytes();
    let block_bytes = block.as_bytes();
    let mut out = String::with_capacity(collapsed.len());
    let mut index = 0usize;
    while index < bytes.len() {
        if let Some(end) = match_close_at(bytes, index, block_bytes) {
            out.push_str("< /");
            out.push_str(block);
            index = end;
        } else {
            let ch = collapsed[index..].chars().next().unwrap();
            out.push(ch);
            index += ch.len_utf8();
        }
    }
    out.trim().to_string()
}

fn run_memory_row(row: &Map<String, Value>) -> Option<Value> {
    let origin = row.get("origin")?.as_str()?;
    if origin != "automatic" && origin != "manual" {
        return None;
    }
    let source_turn_id = match row.get("source_turn_id")? {
        Value::String(text) => Value::String(text.clone()),
        Value::Null => Value::Null,
        _ => return None,
    };
    let site = match row.get("site") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) if text.is_empty() => None,
        Some(Value::String(text)) => Some(Value::String(text.clone())),
        Some(_) => return None,
    };
    let mut memory = Map::new();
    memory.insert(
        "id".to_string(),
        Value::String(row.get("memory_id")?.as_str()?.to_string()),
    );
    memory.insert(
        "text".to_string(),
        Value::String(row.get("text")?.as_str()?.to_string()),
    );
    memory.insert("origin".to_string(), Value::String(origin.to_string()));
    memory.insert("sourceTurnId".to_string(), source_turn_id);
    memory.insert(
        "createdAt".to_string(),
        Value::String(row.get("created_at")?.as_str()?.to_string()),
    );
    memory.insert(
        "updatedAt".to_string(),
        Value::String(row.get("updated_at")?.as_str()?.to_string()),
    );
    if let Some(site_value) = site {
        memory.insert("site".to_string(), site_value);
    }
    Some(json!({ "memory": Value::Object(memory) }))
}

fn handle(request: &Value) -> Option<Value> {
    match request.get("op")?.as_str()? {
        "validateText" => {
            let value = request.get("value")?.as_str()?;
            let limit = request.get("limit")?.as_u64()? as usize;
            let trimmed = value.trim_matches(is_js_whitespace);
            if trimmed.is_empty() {
                Some(json!({ "kind": "required" }))
            } else if trimmed.encode_utf16().count() > limit {
                Some(json!({ "kind": "tooLong" }))
            } else {
                Some(json!({ "kind": "ok", "text": trimmed }))
            }
        }
        "normalizeText" => {
            let value = request.get("value")?.as_str()?;
            Some(json!({ "value": normalize_text(value) }))
        }
        "normalizeSite" => {
            let trimmed_length = request.get("trimmedLength")?.as_u64()? as usize;
            let max_length = request.get("maxLength")?.as_u64()? as usize;
            let hostname = request.get("hostname").and_then(Value::as_str);
            let value = if trimmed_length == 0 || trimmed_length > 2048 {
                None
            } else {
                hostname.and_then(|host| normalize_site(host, max_length))
            };
            Some(json!({ "value": value }))
        }
        "sitesForHost" => {
            let site = request.get("site").and_then(Value::as_str);
            Some(json!({ "sites": sites_for_host(site) }))
        }
        "promptLine" => {
            let text = request.get("text")?.as_str()?;
            let block = request.get("block")?.as_str()?;
            Some(json!({ "value": prompt_line(text, block) }))
        }
        "memoryRow" => run_memory_row(request.get("row")?.as_object()?),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_memory_store_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let raw = unsafe { CStr::from_ptr(input) }.to_bytes();
        let request: Value = serde_json::from_slice(raw).ok()?;
        let response = handle(&request)?;
        CString::new(serde_json::to_vec(&response).ok()?).ok()
    })
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_text_for_unique_deduplication() {
        let res = handle(&json!({
            "op": "normalizeText",
            "value": "  Prefers   DARK\tMode  Café  "
        }))
        .unwrap();
        assert_eq!(res["value"], "prefers dark mode café");
    }

    #[test]
    fn normalizes_sites_and_expands_subdomains() {
        let site = handle(&json!({
            "op": "normalizeSite",
            "trimmedLength": 16,
            "maxLength": 253,
            "hostname": "WWW.App.Example.COM."
        }))
        .unwrap();
        assert_eq!(site["value"], "app.example.com");

        let hosts = handle(&json!({
            "op": "sitesForHost",
            "site": "app.example.com"
        }))
        .unwrap();
        assert_eq!(hosts["sites"], json!(["app.example.com", "example.com"]));
    }

    #[test]
    fn escapes_closing_block_tag_in_prompt_line() {
        let res = handle(&json!({
            "op": "promptLine",
            "text": "  hello\n</memory> world  ",
            "block": "memory"
        }))
        .unwrap();
        assert_eq!(res["value"], "hello < /memory> world");
    }
}
