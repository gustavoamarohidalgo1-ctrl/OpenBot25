use fancy_regex::Regex;
use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};
use std::sync::OnceLock;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn is_js_space(ch: char) -> bool {
    matches!(
        ch,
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

fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn slice_utf16(text: &str, limit: usize) -> Result<String, String> {
    let mut units: Vec<u16> = text.encode_utf16().take(limit).collect();
    if matches!(units.last(), Some(0xd800..=0xdbff)) {
        units.pop();
    }
    let decoded: Result<String, _> = std::char::decode_utf16(units.iter().copied()).collect();
    decoded.map_err(|_| invalid())
}

fn string_result(value: &str) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value.to_string()));
    Ok(Value::Object(result))
}

fn replace_unsafe(text: &str) -> Result<String, String> {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = PATTERN.get_or_init(|| Regex::new(r"[^\p{L}\p{M}\p{N}._ -]+").expect("valid pattern"));
    Ok(pattern.replace_all(text, "-").into_owned())
}

fn extname(value: &str) -> String {
    let units: Vec<u16> = value.encode_utf16().collect();
    let mut last_dot: Option<usize> = None;
    for (index, unit) in units.iter().enumerate() {
        if *unit == ('.' as u16) {
            last_dot = Some(index);
        }
    }
    match last_dot {
        Some(index) if index > 0 => {
            let decoded: Result<String, _> =
                std::char::decode_utf16(units[index..].iter().copied()).collect();
            decoded.unwrap_or_default()
        }
        _ => String::new(),
    }
}

fn af_op_attachment_record(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let metadata = record.get("metadata").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut out = Map::new();
    out.insert("id".to_string(), record.get("id").cloned().unwrap_or(Value::Null));
    out.insert("name".to_string(), record.get("name").cloned().unwrap_or(Value::Null));
    out.insert("size".to_string(), record.get("size").cloned().unwrap_or(Value::Null));
    for (key, entry) in metadata.iter() {
        out.insert(key.clone(), entry.clone());
    }
    out.insert(
        "previewUrl".to_string(),
        record.get("previewUrl").cloned().unwrap_or(Value::Null),
    );
    out.insert("path".to_string(), record.get("path").cloned().unwrap_or(Value::Null));
    out.insert("sha256".to_string(), record.get("digest").cloned().unwrap_or(Value::Null));
    string_result(&Value::Object(out).to_string())
}

fn af_path_lost_backslashes(path: &str) -> bool {
    let chars: Vec<char> = path.chars().collect();
    let drive_lost = chars.len() >= 2
        && chars[0].is_ascii_alphabetic()
        && chars[1] == ':'
        && (chars.len() == 2 || (chars[2] != '\\' && chars[2] != '/'));
    let control = chars.iter().any(|ch| (*ch as u32) < 0x20);
    drive_lost || control
}

fn af_op_without_turn_copies(request: &Value) -> Result<Value, String> {
    let staged = request
        .get("staged")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let shown = request
        .get("shown")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut shown_by_digest: Vec<(String, usize)> = Vec::new();
    for (index, entry) in shown.iter().enumerate() {
        let digest = entry.get("digest").and_then(Value::as_str).ok_or_else(invalid)?;
        if !shown_by_digest.iter().any(|(known, _)| known == digest) {
            shown_by_digest.push((digest.to_string(), index));
        }
    }
    let mut keep = Vec::new();
    let mut shown_indices = Vec::new();
    let mut copies = Vec::new();
    for (index, entry) in staged.iter().enumerate() {
        let id = entry.get("id").and_then(Value::as_str).ok_or_else(invalid)?;
        let digest = match entry.get("digest") {
            Some(Value::String(text)) => Some(text.as_str()),
            None | Some(Value::Null) => None,
            _ => return Err(invalid()),
        };
        let original = digest.and_then(|value| {
            shown_by_digest
                .iter()
                .find(|(known, _)| known == value)
                .map(|(_, index)| *index)
        });
        match original {
            Some(index) => {
                shown_indices.push(Value::from(index));
                copies.push(Value::String(id.to_string()));
            }
            None => keep.push(Value::from(index)),
        }
    }
    let mut out = Map::new();
    out.insert("keep".to_string(), Value::Array(keep));
    out.insert("shown".to_string(), Value::Array(shown_indices));
    out.insert("copies".to_string(), Value::Array(copies));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn af_op_open_source_failure(request: &Value) -> Result<Value, String> {
    let allow_any = request
        .get("allowAnyReadablePath")
        .and_then(Value::as_bool)
        .ok_or_else(invalid)?;
    let path = field_str(request, "path").ok_or_else(invalid)?;
    let reasons = request
        .get("reasons")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut unique: Vec<String> = Vec::new();
    if af_path_lost_backslashes(path) {
        unique.push("the path lost its backslashes; write it with forward slashes, such as C:/Users/…".to_string());
    }
    for reason in reasons {
        let text = reason.as_str().ok_or_else(invalid)?.to_string();
        if !unique.contains(&text) {
            unique.push(text);
        }
    }
    let prefix = if allow_any {
        "Upload files must exist, be regular files, and be readable by OpenBot."
    } else {
        "Attachment files must exist inside this agent's workspace or the OpenBot shared directory."
    };
    string_result(&format!("{prefix} Reason: {}.", unique.join("; ")))
}

fn af_op_shared_reference(request: &Value) -> Result<Value, String> {
    let value = field_str(request, "value").ok_or_else(invalid)?;
    let normalized = value.replace('\\', "/");
    let shared = ["~/OpenBot/Shared/", "OpenBot/Shared/", "Shared/"]
        .iter()
        .any(|prefix| normalized.starts_with(prefix));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(shared));
    Ok(Value::Object(result))
}

fn af_op_answer_file_accepted(request: &Value) -> Result<Value, String> {
    let metadata_success = request
        .get("metadataSuccess")
        .and_then(Value::as_bool)
        .ok_or_else(invalid)?;
    let size = match request.get("size") {
        Some(Value::Null) | None => None,
        Some(value) => Some(value.as_f64().filter(|number| number.is_finite()).ok_or_else(invalid)?),
    };
    let path = field_str(request, "path").ok_or_else(invalid)?;
    let kept_paths = request
        .get("keptPaths")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let duplicate = kept_paths
        .iter()
        .any(|entry| entry.as_str() == Some(path));
    let accepted = metadata_success
        && size.is_some_and(|value| value <= 25.0 * 1024.0 * 1024.0)
        && !duplicate;
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(accepted));
    Ok(Value::Object(result))
}

fn str_field<'a>(request: &'a Value, key: &str) -> Result<&'a str, String> {
    field_str(request, key).ok_or_else(invalid)
}

fn nullable_str<'a>(request: &'a Value, key: &str) -> Result<Option<&'a str>, String> {
    match request.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.as_str())),
        _ => Err(invalid()),
    }
}

fn bool_field(request: &Value, key: &str) -> Result<bool, String> {
    request.get(key).and_then(Value::as_bool).ok_or_else(invalid)
}

fn number_field(request: &Value, key: &str) -> Result<f64, String> {
    request
        .get(key)
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite())
        .ok_or_else(invalid)
}

fn strings_field<'a>(request: &'a Value, key: &str) -> Result<Vec<&'a str>, String> {
    request
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(invalid)?
        .iter()
        .map(|entry| entry.as_str().ok_or_else(invalid))
        .collect()
}

fn number_value(value: f64) -> Value {
    if value.fract() == 0.0 && value >= 0.0 && value <= u64::MAX as f64 {
        Value::from(value as u64)
    } else {
        Value::from(value)
    }
}

fn record_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn path_separator(windows: bool) -> char {
    if windows { '\\' } else { '/' }
}

fn path_root_and_parts(path: &str, windows: bool) -> (String, Vec<String>, bool) {
    let normalized: String = if windows {
        path.replace('\\', "/")
    } else {
        path.to_string()
    };
    let (root, rest, absolute): (String, &str, bool) = if windows {
        let bytes = normalized.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            let mut prefix = normalized[..2].to_string();
            if bytes.len() >= 3 && bytes[2] == b'/' {
                prefix.push('/');
                (prefix, &normalized[3..], true)
            } else {
                (prefix, &normalized[2..], true)
            }
        } else if normalized.starts_with("//") {
            let mut split = normalized[2..].splitn(3, '/');
            let server = split.next().unwrap_or("");
            let share = split.next().unwrap_or("");
            let rest = split.next().unwrap_or("");
            (format!("//{server}/{share}"), rest, true)
        } else if normalized.starts_with('/') {
            ("/".to_string(), &normalized[1..], true)
        } else {
            (String::new(), normalized.as_str(), false)
        }
    } else if normalized.starts_with('/') {
        ("/".to_string(), &normalized[1..], true)
    } else {
        (String::new(), normalized.as_str(), false)
    };
    let mut parts: Vec<String> = Vec::new();
    for part in rest.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                if parts.last().is_some_and(|last| last != "..") {
                    parts.pop();
                } else if !absolute {
                    parts.push("..".to_string());
                }
            }
            other => parts.push(other.to_string()),
        }
    }
    (root, parts, absolute)
}

fn build_normalized_path(root: &str, parts: &[String], windows: bool) -> String {
    if windows {
        let base = root.replace('/', "\\");
        let joined = parts.join("\\");
        if base.is_empty() {
            if joined.is_empty() { ".".to_string() } else { joined }
        } else if base.ends_with('\\') {
            format!("{base}{joined}")
        } else if joined.is_empty() {
            base
        } else {
            format!("{base}\\{joined}")
        }
    } else {
        let joined = parts.join("/");
        if root.is_empty() {
            if joined.is_empty() { ".".to_string() } else { joined }
        } else {
            format!("{root}{joined}")
        }
    }
}

fn relative_path(root: &str, path: &str, windows: bool) -> String {
    let (root_prefix, root_parts, root_abs) = path_root_and_parts(root, windows);
    let (path_prefix, path_parts, path_abs) = path_root_and_parts(path, windows);
    let same_root = if windows {
        root_prefix.eq_ignore_ascii_case(&path_prefix)
    } else {
        root_prefix == path_prefix
    };
    if !same_root || root_abs != path_abs {
        return build_normalized_path(&path_prefix, &path_parts, windows);
    }
    let mut common = 0usize;
    while common < root_parts.len() && common < path_parts.len() {
        let equal = if windows {
            root_parts[common].eq_ignore_ascii_case(&path_parts[common])
        } else {
            root_parts[common] == path_parts[common]
        };
        if !equal {
            break;
        }
        common += 1;
    }
    let mut out: Vec<String> = Vec::new();
    for _ in common..root_parts.len() {
        out.push("..".to_string());
    }
    for part in &path_parts[common..] {
        out.push(part.clone());
    }
    out.join(&path_separator(windows).to_string())
}

fn is_absolute_path(path: &str, windows: bool) -> bool {
    if windows {
        if path.starts_with('/') || path.starts_with('\\') {
            return true;
        }
        let bytes = path.as_bytes();
        bytes.len() >= 3
            && bytes[0].is_ascii_alphabetic()
            && bytes[1] == b':'
            && (bytes[2] == b'/' || bytes[2] == b'\\')
    } else {
        path.starts_with('/')
    }
}

fn join_paths(parts: &[&str], windows: bool) -> String {
    let sep = path_separator(windows);
    let filtered: Vec<&str> = parts.iter().copied().filter(|part| !part.is_empty()).collect();
    if filtered.is_empty() {
        return ".".to_string();
    }
    let combined = filtered.join(&sep.to_string());
    let (prefix, segments, _) = path_root_and_parts(&combined, windows);
    let joined = segments.join(&sep.to_string());
    if windows {
        let base = prefix.replace('/', "\\");
        if base.is_empty() {
            if joined.is_empty() { ".".to_string() } else { joined }
        } else if base.ends_with('\\') {
            format!("{base}{joined}")
        } else if joined.is_empty() {
            base
        } else {
            format!("{base}\\{joined}")
        }
    } else if prefix.is_empty() {
        if joined.is_empty() { ".".to_string() } else { joined }
    } else {
        format!("{prefix}{joined}")
    }
}

fn join_path(root: &str, segment: &str, windows: bool) -> String {
    join_paths(&[root, segment], windows)
}

fn basename_path(path: &str, windows: bool) -> String {
    if path.is_empty() {
        return String::new();
    }
    let normalized = if windows {
        path.replace('\\', "/")
    } else {
        path.to_string()
    };
    let trimmed = normalized.trim_end_matches('/');
    if trimmed.is_empty() {
        return String::new();
    }
    if windows {
        let bytes = trimmed.as_bytes();
        if bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            return String::new();
        }
    }
    match trimmed.rfind('/') {
        Some(index) => trimmed[index + 1..].to_string(),
        None => trimmed.to_string(),
    }
}

fn dirname_path(path: &str, windows: bool) -> String {
    if path.is_empty() {
        return ".".to_string();
    }
    let normalized = if windows {
        path.replace('\\', "/")
    } else {
        path.to_string()
    };
    let trimmed = normalized.trim_end_matches('/');
    if trimmed.is_empty() {
        return "/".to_string();
    }
    match trimmed.rfind('/') {
        Some(0) => "/".to_string(),
        Some(index) => {
            if windows && index == 2 && trimmed.as_bytes().get(1) == Some(&b':') {
                trimmed[..3].to_string()
            } else {
                trimmed[..index].to_string()
            }
        }
        None => {
            if windows && trimmed.len() == 2 && trimmed.as_bytes()[1] == b':' {
                trimmed.to_string()
            } else {
                ".".to_string()
            }
        }
    }
}

fn is_windows_path(path: &str) -> bool {
    let bytes = path.as_bytes();
    let has_drive = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'\\' | b'/');
    has_drive || path.starts_with("\\\\")
}

fn path_segments_for_within(path: &str, windows: bool) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let parts = if windows {
        path.split(['/', '\\']).collect::<Vec<_>>()
    } else {
        path.split('/').collect::<Vec<_>>()
    };
    for part in parts {
        match part {
            "" | "." => {}
            ".." => {
                out.pop();
            }
            other => out.push(other.to_string()),
        }
    }
    out
}

fn is_within_path(root: &str, candidate: &str) -> bool {
    let windows = is_windows_path(root) || is_windows_path(candidate);
    let root_parts = path_segments_for_within(root, windows);
    let candidate_parts = path_segments_for_within(candidate, windows);
    let mut common = 0usize;
    while common < root_parts.len() && common < candidate_parts.len() && root_parts[common] == candidate_parts[common] {
        common += 1;
    }
    let mut parts: Vec<&str> = vec![".."; root_parts.len() - common];
    parts.extend(candidate_parts[common..].iter().map(String::as_str));
    let relative = parts.join("/");
    !relative.is_empty() && relative != ".." && !relative.starts_with("../")
}

fn sanitize_name_value(base: &str) -> Result<String, String> {
    let replaced = replace_unsafe(base)?;
    let stripped = replaced.trim_start_matches('.');
    let trimmed = js_trim(stripped);
    if trimmed.is_empty() {
        return Ok("attachment".to_string());
    }
    let extension = extname(trimmed);
    let ext_len = utf16_len(&extension);
    if extension.is_empty() || ext_len >= 180 {
        return slice_utf16(trimmed, 180);
    }
    let stem = &trimmed[..trimmed.len() - extension.len()];
    let stem_sliced = slice_utf16(stem, 180 - ext_len)?;
    Ok(format!("{stem_sliced}{extension}"))
}

fn safe_archive_segment_value(base: &str) -> Result<String, String> {
    let replaced = replace_unsafe(base)?;
    let stripped = replaced.trim_start_matches('.');
    let sliced = slice_utf16(stripped, 120)?;
    Ok(if sliced.is_empty() { "item".to_string() } else { sliced })
}

fn unique_name_value(name: &str, used_lower: &[String]) -> Result<String, String> {
    if !used_lower.iter().any(|entry| entry == &name.to_lowercase()) {
        return Ok(name.to_string());
    }
    let extension = extname(name);
    let stem = if extension.is_empty() {
        name
    } else {
        &name[..name.len() - extension.len()]
    };
    let mut index = 2u64;
    loop {
        let candidate = format!("{stem}-{index}{extension}");
        if !used_lower.iter().any(|entry| entry == &candidate.to_lowercase()) {
            return Ok(candidate);
        }
        index += 1;
    }
}

struct MetadataDecision {
    kind: &'static str,
    mime_type: String,
    preview_kind: &'static str,
    svg: bool,
}

fn compute_metadata(inferred: &str, explicit: Option<&str>) -> MetadataDecision {
    let mime_type = if inferred.starts_with("audio/")
        || inferred.starts_with("video/")
        || inferred == "application/zip"
        || inferred == "image/svg+xml"
    {
        inferred.to_string()
    } else {
        match explicit.map(js_trim).filter(|value| !value.is_empty()) {
            Some(value) => value.to_string(),
            None => inferred.to_string(),
        }
    };
    let svg = mime_type
        .split(';')
        .next()
        .map(js_trim)
        .is_some_and(|head| head.to_lowercase() == "image/svg+xml");
    let preview_kind = if mime_type.starts_with("image/") {
        "image"
    } else if mime_type == "application/pdf" {
        "pdf"
    } else if mime_type.starts_with("text/") || mime_type == "application/json" || mime_type == "message/rfc822" {
        "text"
    } else {
        "none"
    };
    let kind = if preview_kind == "image" && !svg { "image" } else { "file" };
    MetadataDecision {
        kind,
        mime_type,
        preview_kind,
        svg,
    }
}

fn header_bytes(request: &Value) -> Result<Vec<u8>, String> {
    let entries = request
        .get("header")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut data = Vec::new();
    for entry in entries {
        let number = entry.as_u64().ok_or_else(invalid)?;
        if number > 255 {
            return Err(invalid());
        }
        data.push(number as u8);
    }
    Ok(data)
}

fn is_heif_header(data: &[u8]) -> bool {
    let header = &data[..data.len().min(64)];
    if header.len() < 12 || &header[4..8] != b"ftyp" {
        return false;
    }
    let declared = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
    let end = declared.min(header.len());
    let mut offset = 8usize;
    let mut has_avif = false;
    let mut has_heif = false;
    while offset + 4 <= end {
        let brand = &header[offset..offset + 4];
        if brand == b"avif" || brand == b"avis" {
            has_avif = true;
        }
        if [
            &b"heic"[..],
            &b"heix"[..],
            &b"heim"[..],
            &b"heis"[..],
            &b"hevc"[..],
            &b"hevx"[..],
            &b"mif1"[..],
            &b"mif2"[..],
            &b"msf1"[..],
        ]
        .contains(&brand)
        {
            has_heif = true;
        }
        offset += if offset == 8 { 8 } else { 4 };
    }
    !has_avif && has_heif
}

fn build_attachment_record(
    id: &str,
    name: &str,
    size: &Value,
    path: &str,
    digest: &str,
    metadata: &MetadataDecision,
    preview_url: &str,
) -> Value {
    let mut out = Map::new();
    out.insert("id".to_string(), Value::String(id.to_string()));
    out.insert("name".to_string(), Value::String(name.to_string()));
    out.insert("size".to_string(), size.clone());
    out.insert("kind".to_string(), Value::String(metadata.kind.to_string()));
    out.insert("mimeType".to_string(), Value::String(metadata.mime_type.clone()));
    out.insert("previewKind".to_string(), Value::String(metadata.preview_kind.to_string()));
    out.insert("previewUrl".to_string(), Value::String(preview_url.to_string()));
    out.insert("path".to_string(), Value::String(path.to_string()));
    out.insert("sha256".to_string(), Value::String(digest.to_string()));
    Value::Object(out)
}

fn build_attachment_summary(
    id: &str,
    name: &str,
    size: &Value,
    metadata: &MetadataDecision,
    preview_url: Value,
) -> Value {
    let mut out = Map::new();
    out.insert("id".to_string(), Value::String(id.to_string()));
    out.insert("name".to_string(), Value::String(name.to_string()));
    out.insert("size".to_string(), size.clone());
    out.insert("kind".to_string(), Value::String(metadata.kind.to_string()));
    out.insert("mimeType".to_string(), Value::String(metadata.mime_type.clone()));
    out.insert("previewKind".to_string(), Value::String(metadata.preview_kind.to_string()));
    out.insert("previewUrl".to_string(), preview_url);
    Value::Object(out)
}

fn manifest_attachment_entry(attachment: &Value) -> Result<Value, String> {
    let object = attachment.as_object().ok_or_else(invalid)?;
    let id = object.get("id").cloned().ok_or_else(invalid)?;
    let name = object.get("name").cloned().ok_or_else(invalid)?;
    let size = object.get("size").cloned().ok_or_else(invalid)?;
    let kind = object.get("kind").cloned().ok_or_else(invalid)?;
    let mime_type = object.get("mimeType").cloned().ok_or_else(invalid)?;
    let preview_kind = object.get("previewKind").cloned().ok_or_else(invalid)?;
    let sha256 = object.get("sha256").cloned().ok_or_else(invalid)?;
    let mut entry = Map::new();
    entry.insert("id".to_string(), id);
    entry.insert("name".to_string(), name.clone());
    entry.insert("relativePath".to_string(), name);
    entry.insert("size".to_string(), size);
    entry.insert("kind".to_string(), kind);
    entry.insert("mimeType".to_string(), mime_type);
    entry.insert("previewKind".to_string(), preview_kind);
    entry.insert("sha256".to_string(), sha256);
    Ok(Value::Object(entry))
}

fn pretty_json_line(value: &Value) -> Result<String, String> {
    let text = serde_json::to_string_pretty(value).map_err(|_| invalid())?;
    Ok(format!("{text}\n"))
}

fn base_decision() -> Map<String, Value> {
    let mut out = Map::new();
    for key in ["k", "t", "p", "v"] {
        out.insert(key.to_string(), Value::Null);
    }
    out
}

fn set_error_key(out: &mut Map<String, Value>, key: &str, param: Option<&str>, value: Option<Value>) {
    out.insert("k".to_string(), Value::String(key.to_string()));
    if let Some(name) = param {
        out.insert("p".to_string(), Value::String(name.to_string()));
    }
    if let Some(entry) = value {
        out.insert("v".to_string(), entry);
    }
}

fn set_error_text(out: &mut Map<String, Value>, text: String) {
    out.insert("t".to_string(), Value::String(text));
}

fn single_value_result(value: Value) -> Result<Value, String> {
    let mut out = Map::new();
    out.insert("v".to_string(), value);
    record_result(Value::Object(out))
}

fn apply_size_decision(
    out: &mut Map<String, Value>,
    name: &str,
    too_large_name: &str,
    size: f64,
    total: f64,
    max_file_bytes: f64,
    max_total_bytes: f64,
    reject_empty: bool,
    too_large_mode: &str,
    too_large_key: Option<&str>,
) -> f64 {
    if reject_empty && size == 0.0 {
        set_error_key(
            out,
            "error.attachment.emptyFile",
            Some("name"),
            Some(Value::String(name.to_string())),
        );
        return total;
    }
    if size > max_file_bytes {
        match too_large_mode {
            "named" => set_error_key(
                out,
                "error.attachment.namedFileTooLarge",
                Some("name"),
                Some(Value::String(too_large_name.to_string())),
            ),
            "literal" => set_error_text(out, format!("{too_large_name} exceeds the 100 MB limit.")),
            _ => set_error_key(
                out,
                too_large_key.unwrap_or("error.attachment.namedFileTooLarge"),
                None,
                None,
            ),
        }
        return total;
    }
    let next = total + size;
    if next > max_total_bytes {
        set_error_key(out, "error.attachment.totalTooLarge", None, None);
        return next;
    }
    next
}

fn af_op_transfer_root_path(request: &Value) -> Result<Value, String> {
    let root = str_field(request, "r")?;
    let path = str_field(request, "p")?;
    let windows = bool_field(request, "w")?;
    let candidate = relative_path(root, path, windows);
    let candidate_ok = !candidate.is_empty() && !candidate.starts_with("..") && !is_absolute_path(&candidate, windows);
    let segment = if candidate_ok {
        candidate
            .split(|ch| ch == '/' || ch == '\\')
            .next()
            .filter(|part| !part.is_empty() && !part.starts_with('.'))
            .map(str::to_string)
    } else {
        None
    };
    let value = segment.map_or(Value::Null, |part| {
        Value::String(format!("{root}{}{part}", path_separator(windows)))
    });
    single_value_result(value)
}

fn af_op_generated_root_path(request: &Value) -> Result<Value, String> {
    let root = str_field(request, "r")?;
    let path = str_field(request, "p")?;
    let windows = bool_field(request, "w")?;
    let candidate = relative_path(root, path, windows);
    let candidate_ok = !candidate.is_empty() && !candidate.starts_with("..") && !is_absolute_path(&candidate, windows);
    let segments: Vec<&str> = candidate.split(|ch| ch == '/' || ch == '\\').collect();
    let value = match (segments.first().copied(), segments.get(1).copied()) {
        (Some("generated"), Some(second)) if candidate_ok && !second.is_empty() && !second.starts_with('.') => {
            let sep = path_separator(windows);
            Value::String(format!("{root}{sep}generated{sep}{second}"))
        }
        _ => Value::Null,
    };
    single_value_result(value)
}

fn af_op_path_within(request: &Value) -> Result<Value, String> {
    let root = str_field(request, "r")?;
    let candidate = str_field(request, "c")?;
    single_value_result(Value::Bool(is_within_path(root, candidate)))
}

fn af_op_managed_metadata_accepted(request: &Value) -> Result<Value, String> {
    let is_file = bool_field(request, "f")?;
    let size = number_field(request, "s")?;
    let expected = number_field(request, "e")?;
    single_value_result(Value::Bool(is_file && size == expected))
}

fn af_op_parent_directories(request: &Value) -> Result<Value, String> {
    let paths = strings_field(request, "ps")?;
    let windows = bool_field(request, "w")?;
    let values = paths
        .into_iter()
        .map(|path| Value::String(dirname_path(path, windows)))
        .collect();
    single_value_result(Value::Array(values))
}

fn af_op_generated_roots(request: &Value) -> Result<Value, String> {
    let root = str_field(request, "r")?;
    let paths = strings_field(request, "ps")?;
    let windows = bool_field(request, "w")?;
    let mut roots = Vec::new();
    for path in paths {
        let candidate = relative_path(root, path, windows);
        let candidate_ok = !candidate.is_empty() && !candidate.starts_with("..") && !is_absolute_path(&candidate, windows);
        let segments: Vec<&str> = candidate.split(|ch| ch == '/' || ch == '\\').collect();
        if let (Some("generated"), Some(second)) = (segments.first().copied(), segments.get(1).copied()) {
            if candidate_ok && !second.is_empty() && !second.starts_with('.') {
                let sep = path_separator(windows);
                roots.push(Value::String(format!("{root}{sep}generated{sep}{second}")));
            }
        }
    }
    single_value_result(Value::Array(roots))
}

fn af_op_export_relative_path(request: &Value) -> Result<Value, String> {
    let attachment_id = str_field(request, "id")?;
    let attachment_name = str_field(request, "name")?;
    let message_id = nullable_str(request, "mid")?;
    let message_index = match request.get("mi") {
        None | Some(Value::Null) => None,
        Some(value) => Some(value.as_f64().filter(|number| number.is_finite()).ok_or_else(invalid)?),
    };
    let windows = bool_field(request, "w")?;
    let first = match (message_id, message_index) {
        (Some(id), Some(index)) => {
            let position = index + 1.0;
            let label = if position.fract() == 0.0 {
                format!("{}", position as i64)
            } else {
                format!("{position}")
            };
            format!("{label}-{}", safe_archive_segment_value(&basename_path(id, windows))?)
        }
        (Some(id), None) => format!("1-{}", safe_archive_segment_value(&basename_path(id, windows))?),
        _ => "generated".to_string(),
    };
    let second = format!(
        "{}-{}",
        safe_archive_segment_value(&basename_path(attachment_id, windows))?,
        safe_archive_segment_value(&basename_path(attachment_name, windows))?
    );
    let relative_path_value = join_paths(&["attachments", &first, &second], windows);
    single_value_result(Value::String(relative_path_value))
}

fn af_op_draft_entries_to_remove(request: &Value) -> Result<Value, String> {
    let entries = strings_field(request, "entries")?;
    let retained: Vec<String> = strings_field(request, "kept")?
        .into_iter()
        .map(str::to_string)
        .collect();
    let names = entries
        .into_iter()
        .filter(|name| !retained.iter().any(|kept| kept == name))
        .map(|name| Value::String(name.to_string()))
        .collect();
    single_value_result(Value::Array(names))
}

fn af_op_transfer_manifest_write(request: &Value) -> Result<Value, String> {
    let directory = str_field(request, "dir")?;
    let transfer_id = str_field(request, "tid")?;
    let message_id = str_field(request, "mid")?;
    let sender = request.get("sender").cloned().ok_or_else(invalid)?;
    let recipient_agent_ids = request
        .get("to")
        .cloned()
        .filter(Value::is_array)
        .ok_or_else(invalid)?;
    let created_at = str_field(request, "at")?;
    let attachments = request
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let windows = bool_field(request, "w")?;
    let mut entries = Vec::new();
    for attachment in attachments {
        entries.push(manifest_attachment_entry(attachment)?);
    }
    let mut manifest = Map::new();
    manifest.insert("version".to_string(), Value::from(2));
    manifest.insert("kind".to_string(), Value::String("message-transfer".to_string()));
    manifest.insert("transferId".to_string(), Value::String(transfer_id.to_string()));
    manifest.insert("messageId".to_string(), Value::String(message_id.to_string()));
    manifest.insert("sender".to_string(), sender);
    manifest.insert("recipientAgentIds".to_string(), recipient_agent_ids);
    manifest.insert("createdAt".to_string(), Value::String(created_at.to_string()));
    manifest.insert("attachments".to_string(), Value::Array(entries));
    let text = pretty_json_line(&Value::Object(manifest))?;
    let path = join_path(directory, ".openbot-transfer.json", windows);
    let mut out = Map::new();
    out.insert("p".to_string(), Value::String(path));
    out.insert("t".to_string(), Value::String(text));
    record_result(Value::Object(out))
}

fn af_op_generated_manifest_write(request: &Value) -> Result<Value, String> {
    let attachment = request.get("a").ok_or_else(invalid)?;
    let object = attachment.as_object().ok_or_else(invalid)?;
    let attachment_id = object.get("id").and_then(Value::as_str).ok_or_else(invalid)?;
    let created_at = str_field(request, "at")?;
    let windows = bool_field(request, "w")?;
    let mut manifest = Map::new();
    manifest.insert("version".to_string(), Value::from(2));
    manifest.insert(
        "kind".to_string(),
        Value::String("generated-attachment".to_string()),
    );
    manifest.insert(
        "generatedAttachmentId".to_string(),
        Value::String(attachment_id.to_string()),
    );
    if let Some(owner_agent_id) = object.get("ownerAgentId").and_then(Value::as_str) {
        if !owner_agent_id.is_empty() {
            manifest.insert(
                "ownerAgentId".to_string(),
                Value::String(owner_agent_id.to_string()),
            );
        }
    }
    if let Some(owner_thread_id) = object.get("ownerThreadId") {
        manifest.insert("ownerThreadId".to_string(), owner_thread_id.clone());
    }
    manifest.insert("createdAt".to_string(), Value::String(created_at.to_string()));
    manifest.insert(
        "attachments".to_string(),
        Value::Array(vec![manifest_attachment_entry(attachment)?]),
    );
    let text = pretty_json_line(&Value::Object(manifest))?;
    let attachment_path = object.get("path").and_then(Value::as_str).ok_or_else(invalid)?;
    let directory = dirname_path(attachment_path, windows);
    let path = join_path(&directory, ".openbot-transfer.json", windows);
    let mut out = Map::new();
    out.insert("p".to_string(), Value::String(path));
    out.insert("t".to_string(), Value::String(text));
    record_result(Value::Object(out))
}

fn attachment_record_parts(request: &Value) -> Result<(String, String, Value, String, String), String> {
    let id = str_field(request, "id")?;
    let name = str_field(request, "name")?;
    let size = request.get("size").cloned().filter(Value::is_number).ok_or_else(invalid)?;
    let path = str_field(request, "path")?;
    let digest = str_field(request, "digest")?;
    Ok((id.to_string(), name.to_string(), size, path.to_string(), digest.to_string()))
}

fn af_op_attachment_file_record(request: &Value) -> Result<Value, String> {
    let (id, name, size, path, digest) = attachment_record_parts(request)?;
    let inferred = str_field(request, "infer")?;
    let header = header_bytes(request)?;
    let initial = compute_metadata(inferred, None);
    let metadata = if initial.kind == "image" && is_heif_header(&header) {
        compute_metadata(inferred, Some("application/octet-stream"))
    } else {
        initial
    };
    let preview_url = format!("openbot-attachment://file/{id}");
    let record = build_attachment_record(&id, &name, &size, &path, &digest, &metadata, &preview_url);
    record_result(record)
}

fn af_op_attachment_data_record(request: &Value) -> Result<Value, String> {
    let (id, name, size, path, digest) = attachment_record_parts(request)?;
    let inferred = str_field(request, "infer")?;
    let explicit = nullable_str(request, "explicit")?;
    let header = header_bytes(request)?;
    let initial = compute_metadata(inferred, explicit);
    let safe_explicit = if initial.kind == "image" && is_heif_header(&header) {
        Some("application/octet-stream")
    } else {
        explicit
    };
    let metadata = compute_metadata(inferred, safe_explicit);
    let preview_url = format!("openbot-attachment://file/{id}");
    let record = build_attachment_record(&id, &name, &size, &path, &digest, &metadata, &preview_url);
    record_result(record)
}

fn af_op_attachment_generated_record(request: &Value) -> Result<Value, String> {
    let (id, name, size, path, digest) = attachment_record_parts(request)?;
    let inferred = str_field(request, "infer")?;
    let mime = nullable_str(request, "mime")?;
    let metadata = compute_metadata(inferred, mime);
    let preview_url = format!("openbot-attachment://file/{id}");
    let record = build_attachment_record(&id, &name, &size, &path, &digest, &metadata, &preview_url);
    let mut out = match record {
        Value::Object(map) => map,
        _ => return Err(invalid()),
    };
    if let Some(owner_agent_id) = request.get("owner").and_then(Value::as_str) {
        if !owner_agent_id.is_empty() {
            out.insert(
                "ownerAgentId".to_string(),
                Value::String(owner_agent_id.to_string()),
            );
        }
    }
    if let Some(owner_thread_id) = request.get("thread") {
        out.insert("ownerThreadId".to_string(), owner_thread_id.clone());
    }
    record_result(Value::Object(out))
}

fn af_op_attachment_summary_full(request: &Value) -> Result<Value, String> {
    let id = str_field(request, "id")?;
    let name = str_field(request, "name")?;
    let size = request.get("size").cloned().filter(Value::is_number).ok_or_else(invalid)?;
    let inferred = str_field(request, "infer")?;
    let explicit = nullable_str(request, "mime")?;
    let preview_url = match request.get("preview") {
        None | Some(Value::Null) => Value::Null,
        Some(Value::String(text)) => Value::String(text.clone()),
        _ => return Err(invalid()),
    };
    let metadata = compute_metadata(inferred, explicit);
    let summary = build_attachment_summary(id, name, &size, &metadata, preview_url);
    record_result(summary)
}

fn af_op_image_mime_header_needed(request: &Value) -> Result<Value, String> {
    let inferred = str_field(request, "infer")?;
    let metadata = compute_metadata(inferred, None);
    single_value_result(Value::Bool(metadata.kind == "image"))
}

fn af_op_prepare_drafts_validate(request: &Value) -> Result<Value, String> {
    let paths = strings_field(request, "paths")?;
    let data = request.get("data").and_then(Value::as_array).ok_or_else(invalid)?;
    let limits = request.get("lim").and_then(Value::as_array).ok_or_else(invalid)?;
    let path_limit = limits.first().and_then(Value::as_f64).ok_or_else(invalid)?;
    let name_limit = limits.get(1).and_then(Value::as_f64).ok_or_else(invalid)?;
    let mime_limit = limits.get(2).and_then(Value::as_f64).ok_or_else(invalid)?;
    if paths.iter().any(|path| path.is_empty() || utf16_len(path) as f64 > path_limit) {
        let mut out = Map::new();
        out.insert("t".to_string(), Value::String("An attachment path is invalid.".to_string()));
        return record_result(Value::Object(out));
    }
    for item in data {
        let name = item.get("n").and_then(Value::as_str).ok_or_else(invalid)?;
        let mime = item.get("m").and_then(Value::as_str).ok_or_else(invalid)?;
        if utf16_len(name) as f64 > name_limit || utf16_len(mime) as f64 > mime_limit {
            let mut out = Map::new();
            out.insert(
                "t".to_string(),
                Value::String("Attachment metadata is too long.".to_string()),
            );
            return record_result(Value::Object(out));
        }
    }
    let mut out = Map::new();
    out.insert("t".to_string(), Value::Null);
    record_result(Value::Object(out))
}

fn af_op_inspect_source_decision(request: &Value) -> Result<Value, String> {
    let path = str_field(request, "path")?;
    let is_file = bool_field(request, "f")?;
    let size = number_field(request, "s")?;
    let max_file_bytes = number_field(request, "max")?;
    let windows = bool_field(request, "w")?;
    let name = basename_path(path, windows);
    let mut out = base_decision();
    if !is_file {
        set_error_key(
            &mut out,
            "error.backend.attachmentNotRegularFile",
            Some("name"),
            Some(Value::String(name)),
        );
    } else if size > max_file_bytes {
        set_error_key(
            &mut out,
            "error.attachment.namedFileTooLarge",
            Some("name"),
            Some(Value::String(name)),
        );
    }
    record_result(Value::Object(out))
}

fn af_op_draft_path_plan(request: &Value) -> Result<Value, String> {
    let id = str_field(request, "id")?;
    let name_path = str_field(request, "np")?;
    let root = str_field(request, "r")?;
    let windows = bool_field(request, "w")?;
    let name = sanitize_name_value(&basename_path(name_path, windows))?;
    let target_directory = join_path(root, id, windows);
    let target_path = join_path(&target_directory, &name, windows);
    let mut out = Map::new();
    out.insert("n".to_string(), Value::String(name));
    out.insert("d".to_string(), Value::String(target_directory));
    out.insert("p".to_string(), Value::String(target_path));
    record_result(Value::Object(out))
}

fn af_op_file_size_decision(request: &Value) -> Result<Value, String> {
    let name = str_field(request, "name")?;
    let label = field_str(request, "label").unwrap_or(name);
    let size = number_field(request, "size")?;
    let total = number_field(request, "total")?;
    let max_file_bytes = number_field(request, "max")?;
    let max_total_bytes = number_field(request, "maxTotal")?;
    let reject_empty = bool_field(request, "empty")?;
    let too_large_mode = str_field(request, "mode")?;
    let too_large_key = field_str(request, "key");
    let mut out = base_decision();
    let next = apply_size_decision(
        &mut out,
        name,
        label,
        size,
        total,
        max_file_bytes,
        max_total_bytes,
        reject_empty,
        too_large_mode,
        too_large_key,
    );
    out.insert("total".to_string(), number_value(next));
    record_result(Value::Object(out))
}

fn af_op_draft_data_plan(request: &Value) -> Result<Value, String> {
    let id = str_field(request, "id")?;
    let raw_name = field_str(request, "raw").unwrap_or("");
    let normalized_name = str_field(request, "norm")?;
    let root = str_field(request, "r")?;
    let size = number_field(request, "size")?;
    let total = number_field(request, "total")?;
    let max_file_bytes = number_field(request, "max")?;
    let max_total_bytes = number_field(request, "maxTotal")?;
    let windows = bool_field(request, "w")?;
    let name = sanitize_name_value(&basename_path(normalized_name, windows))?;
    let mut out = base_decision();
    let next = apply_size_decision(
        &mut out,
        &name,
        raw_name,
        size,
        total,
        max_file_bytes,
        max_total_bytes,
        true,
        "named",
        None,
    );
    out.insert("total".to_string(), number_value(next));
    out.insert("n".to_string(), Value::String(name.clone()));
    let target_directory = join_path(root, id, windows);
    let target_path = join_path(&target_directory, &name, windows);
    out.insert("d".to_string(), Value::String(target_directory));
    out.insert("p".to_string(), Value::String(target_path));
    record_result(Value::Object(out))
}

fn af_op_stage_generated_plan(request: &Value) -> Result<Value, String> {
    let sources = request.get("sources").and_then(Value::as_array).ok_or_else(invalid)?;
    let ids = strings_field(request, "ids")?;
    let root = str_field(request, "r")?;
    let windows = bool_field(request, "w")?;
    let max_attachments = number_field(request, "maxCount")?;
    let max_file_bytes = number_field(request, "max")?;
    let max_total_bytes = number_field(request, "maxTotal")?;
    let mut out = base_decision();
    out.insert("entries".to_string(), Value::Array(Vec::new()));
    if sources.is_empty() || sources.len() as f64 > max_attachments {
        set_error_key(
            &mut out,
            "error.backend.attachBetween",
            Some("limit"),
            Some(number_value(max_attachments)),
        );
        return record_result(Value::Object(out));
    }
    if ids.len() != sources.len() {
        return Err(invalid());
    }
    let mut sizes = Vec::new();
    for source in sources {
        let object = source.as_object().ok_or_else(invalid)?;
        let path = object.get("path").and_then(Value::as_str).ok_or_else(invalid)?;
        let is_file = object.get("f").and_then(Value::as_bool).ok_or_else(invalid)?;
        let size = object
            .get("size")
            .and_then(Value::as_f64)
            .filter(|value| value.is_finite())
            .ok_or_else(invalid)?;
        if !is_file {
            set_error_key(
                &mut out,
                "error.backend.attachmentNotFile",
                Some("path"),
                Some(Value::String(path.to_string())),
            );
            return record_result(Value::Object(out));
        }
        if size > max_file_bytes {
            set_error_text(&mut out, format!("{} exceeds the 100 MB limit.", basename_path(path, windows)));
            return record_result(Value::Object(out));
        }
        sizes.push(size);
    }
    let total: f64 = sizes.iter().sum();
    if total > max_total_bytes {
        set_error_key(&mut out, "error.attachment.totalTooLarge", None, None);
        return record_result(Value::Object(out));
    }
    let mut used_lower: Vec<String> = Vec::new();
    let mut entries = Vec::new();
    for (index, source) in sources.iter().enumerate() {
        let name_path = source.get("np").and_then(Value::as_str).ok_or_else(invalid)?;
        let id = ids[index];
        let sanitized = sanitize_name_value(&basename_path(name_path, windows))?;
        let name = unique_name_value(&sanitized, &used_lower)?;
        used_lower.push(name.to_lowercase());
        let generated_root = join_paths(&[root, "generated", id], windows);
        let target_path = join_path(&generated_root, &name, windows);
        let mut entry = Map::new();
        entry.insert("id".to_string(), Value::String(id.to_string()));
        entry.insert("n".to_string(), Value::String(name));
        entry.insert("g".to_string(), Value::String(generated_root));
        entry.insert("p".to_string(), Value::String(target_path));
        entries.push(Value::Object(entry));
    }
    out.insert("entries".to_string(), Value::Array(entries));
    record_result(Value::Object(out))
}

fn af_op_store_generated_validate(request: &Value) -> Result<Value, String> {
    let has_source = bool_field(request, "src")?;
    let has_bytes = bool_field(request, "bytes")?;
    let mut out = base_decision();
    if has_source == has_bytes {
        set_error_text(&mut out, "Provide exactly one generated image source.".to_string());
    }
    record_result(Value::Object(out))
}

fn af_op_store_generated_plan(request: &Value) -> Result<Value, String> {
    let id = str_field(request, "id")?;
    let name_path = match request.get("raw") {
        Some(Value::String(text)) => Some(text.as_str()),
        None | Some(Value::Null) => match request.get("src") {
            Some(Value::String(text)) => Some(text.as_str()),
            None | Some(Value::Null) => None,
            _ => return Err(invalid()),
        },
        _ => return Err(invalid()),
    };
    let kind = str_field(request, "kind")?;
    let size = number_field(request, "size")?;
    let root = str_field(request, "r")?;
    let windows = bool_field(request, "w")?;
    let max_file_bytes = number_field(request, "max")?;
    let too_large_key = if kind == "video" {
        "error.backend.generatedVideoTooLarge"
    } else {
        "error.backend.generatedImageTooLarge"
    };
    let mut out = base_decision();
    out.insert("n".to_string(), Value::String(String::new()));
    out.insert("g".to_string(), Value::String(String::new()));
    out.insert("p".to_string(), Value::String(String::new()));
    out.insert("key".to_string(), Value::String(too_large_key.to_string()));
    if size > max_file_bytes {
        set_error_key(&mut out, too_large_key, None, None);
        return record_result(Value::Object(out));
    }
    let base = name_path.unwrap_or("generated-image.png");
    let name = sanitize_name_value(&basename_path(base, windows))?;
    let generated_root = join_paths(&[root, "generated", id], windows);
    let target_path = join_path(&generated_root, &name, windows);
    out.insert("n".to_string(), Value::String(name));
    out.insert("g".to_string(), Value::String(generated_root));
    out.insert("p".to_string(), Value::String(target_path));
    record_result(Value::Object(out))
}

fn af_op_commit_transfer_plan(request: &Value) -> Result<Value, String> {
    let transfer_id = str_field(request, "tid")?;
    let root = str_field(request, "r")?;
    let windows = bool_field(request, "w")?;
    let sources = request.get("sources").and_then(Value::as_array).ok_or_else(invalid)?;
    let temporary_root = join_path(root, &format!(".tmp-{transfer_id}"), windows);
    let final_root = join_path(root, transfer_id, windows);
    let mut names = Vec::new();
    for source in sources {
        let name_path = source
            .get("np")
            .and_then(Value::as_str)
            .ok_or_else(invalid)?;
        let name = sanitize_name_value(&basename_path(name_path, windows))?;
        names.push(Value::String(name));
    }
    let mut out = Map::new();
    out.insert("tmp".to_string(), Value::String(temporary_root));
    out.insert("final".to_string(), Value::String(final_root));
    out.insert("names".to_string(), Value::Array(names));
    record_result(Value::Object(out))
}

fn af_op_transfer_copy_attempt(request: &Value) -> Result<Value, String> {
    let source_name = str_field(request, "base")?;
    let used_lower: Vec<String> = strings_field(request, "used")?
        .into_iter()
        .map(str::to_string)
        .collect();
    let temporary_root = str_field(request, "tmp")?;
    let final_root = str_field(request, "final")?;
    let windows = bool_field(request, "w")?;
    let name = unique_name_value(source_name, &used_lower)?;
    let lower = name.to_lowercase();
    let path = join_path(temporary_root, &name, windows);
    let final_path = join_path(final_root, &name, windows);
    let mut out = Map::new();
    out.insert("n".to_string(), Value::String(name));
    out.insert("lower".to_string(), Value::String(lower));
    out.insert("p".to_string(), Value::String(path));
    out.insert("fp".to_string(), Value::String(final_path));
    record_result(Value::Object(out))
}

fn af_op_copy_chunk_decision(request: &Value) -> Result<Value, String> {
    let position = number_field(request, "pos")?;
    let bytes_read = number_field(request, "read")?;
    let max_file_bytes = number_field(request, "max")?;
    let remaining_total = number_field(request, "rem")?;
    let name = str_field(request, "name")?;
    let mut out = base_decision();
    out.insert("done".to_string(), Value::Bool(bytes_read == 0.0));
    out.insert("next".to_string(), number_value(position));
    if bytes_read == 0.0 {
        return record_result(Value::Object(out));
    }
    let next = position + bytes_read;
    if next > max_file_bytes {
        set_error_text(&mut out, format!("{name} exceeds the 100 MB limit."));
    } else if next > remaining_total {
        set_error_key(&mut out, "error.attachment.totalTooLarge", None, None);
    }
    out.insert("next".to_string(), number_value(next));
    record_result(Value::Object(out))
}

fn af_op_held_file_retry_wait(request: &Value) -> Result<Value, String> {
    let attempt = number_field(request, "attempt")?;
    let windows = bool_field(request, "w")?;
    let code = str_field(request, "code")?;
    let waits = [10.0, 50.0, 100.0, 250.0, 500.0, 1000.0, 1000.0];
    let held = windows && matches!(code, "EPERM" | "EACCES" | "EBUSY");
    let wait = if held && attempt >= 0.0 && (attempt as usize) < waits.len() && attempt.fract() == 0.0 {
        Value::from(waits[attempt as usize])
    } else {
        Value::Null
    };
    single_value_result(wait)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "attachmentRecord" => af_op_attachment_record(&request),
        "withoutTurnCopiesPlan" => af_op_without_turn_copies(&request),
        "openSourceFailure" => af_op_open_source_failure(&request),
        "sharedReferencePath" => af_op_shared_reference(&request),
        "answerFileAccepted" => af_op_answer_file_accepted(&request),
        "transferRootPath" => af_op_transfer_root_path(&request),
        "generatedRootPath" => af_op_generated_root_path(&request),
        "pathWithin" => af_op_path_within(&request),
        "managedMetadataAccepted" => af_op_managed_metadata_accepted(&request),
        "parentDirectories" => af_op_parent_directories(&request),
        "generatedRoots" => af_op_generated_roots(&request),
        "exportRelativePath" => af_op_export_relative_path(&request),
        "draftEntriesToRemove" => af_op_draft_entries_to_remove(&request),
        "transferManifestWrite" => af_op_transfer_manifest_write(&request),
        "generatedManifestWrite" => af_op_generated_manifest_write(&request),
        "attachmentFileRecord" => af_op_attachment_file_record(&request),
        "attachmentDataRecord" => af_op_attachment_data_record(&request),
        "attachmentGeneratedRecord" => af_op_attachment_generated_record(&request),
        "attachmentSummaryFull" => af_op_attachment_summary_full(&request),
        "imageMimeHeaderNeeded" => af_op_image_mime_header_needed(&request),
        "prepareDraftsValidate" => af_op_prepare_drafts_validate(&request),
        "inspectSourceDecision" => af_op_inspect_source_decision(&request),
        "draftPathPlan" => af_op_draft_path_plan(&request),
        "fileSizeDecision" => af_op_file_size_decision(&request),
        "draftDataPlan" => af_op_draft_data_plan(&request),
        "stageGeneratedPlan" => af_op_stage_generated_plan(&request),
        "storeGeneratedValidate" => af_op_store_generated_validate(&request),
        "storeGeneratedPlan" => af_op_store_generated_plan(&request),
        "commitTransferPlan" => af_op_commit_transfer_plan(&request),
        "transferCopyAttempt" => af_op_transfer_copy_attempt(&request),
        "copyChunkDecision" => af_op_copy_chunk_decision(&request),
        "heldFileRetryWait" => af_op_held_file_retry_wait(&request),
        "sanitizeName" => {
            let base = field_str(&request, "base").ok_or_else(invalid)?;
            let replaced = replace_unsafe(base)?;
            let stripped = replaced.trim_start_matches('.');
            let trimmed = js_trim(stripped);
            if trimmed.is_empty() {
                return string_result("attachment");
            }
            let extension = extname(trimmed);
            let ext_len = utf16_len(&extension);
            if extension.is_empty() || ext_len >= 180 {
                return string_result(&slice_utf16(trimmed, 180)?);
            }
            let stem = &trimmed[..trimmed.len() - extension.len()];
            let stem_sliced = slice_utf16(stem, 180 - ext_len)?;
            string_result(&format!("{stem_sliced}{extension}"))
        }
        "safeArchiveSegment" => {
            let base = field_str(&request, "base").ok_or_else(invalid)?;
            let replaced = replace_unsafe(base)?;
            let stripped = replaced.trim_start_matches('.');
            let sliced = slice_utf16(stripped, 120)?;
            string_result(if sliced.is_empty() { "item" } else { &sliced })
        }
        "uniqueName" => {
            let name = field_str(&request, "name").ok_or_else(invalid)?;
            let used = request
                .get("usedLower")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let used_lower: Vec<String> = used
                .iter()
                .map(|item| item.as_str().map(str::to_string).ok_or_else(invalid))
                .collect::<Result<Vec<_>, String>>()?;
            if !used_lower.iter().any(|entry| entry == &name.to_lowercase()) {
                return string_result(name);
            }
            let extension = extname(name);
            let stem = if extension.is_empty() {
                name
            } else {
                &name[..name.len() - extension.len()]
            };
            let mut index = 2u64;
            loop {
                let candidate = format!("{stem}-{index}{extension}");
                if !used_lower.iter().any(|entry| entry == &candidate.to_lowercase()) {
                    return string_result(&candidate);
                }
                index += 1;
            }
        }
        "attachmentMetadataKind" => {
            let inferred = field_str(&request, "inferredMime").unwrap_or("");
            let explicit = field_str(&request, "explicitMime");
            let mime_type = if inferred.starts_with("audio/")
                || inferred.starts_with("video/")
                || inferred == "application/zip"
                || inferred == "image/svg+xml"
            {
                inferred.to_string()
            } else {
                match explicit.map(js_trim).filter(|value| !value.is_empty()) {
                    Some(value) => value.to_string(),
                    None => inferred.to_string(),
                }
            };
            let svg = mime_type.split(';').next().map(js_trim).is_some_and(|head| {
                head.to_lowercase() == "image/svg+xml"
            });
            let preview_kind = if mime_type.starts_with("image/") {
                "image"
            } else if mime_type == "application/pdf" {
                "pdf"
            } else if mime_type.starts_with("text/") || mime_type == "application/json" || mime_type == "message/rfc822" {
                "text"
            } else {
                "none"
            };
            let kind = if preview_kind == "image" && !svg { "image" } else { "file" };
            let mut result = Map::new();
            result.insert("mimeType".to_string(), Value::String(mime_type));
            result.insert("previewKind".to_string(), Value::String(preview_kind.to_string()));
            result.insert("kind".to_string(), Value::String(kind.to_string()));
            result.insert("svg".to_string(), Value::Bool(svg));
            Ok(Value::Object(result))
        }
        "isHeifImage" => {
            let bytes = request
                .get("header")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let mut data: Vec<u8> = Vec::new();
            for item in bytes {
                let number = item.as_u64().ok_or_else(invalid)?;
                if number > 255 {
                    return Err(invalid());
                }
                data.push(number as u8);
            }
            let header = &data[..data.len().min(64)];
            if header.len() < 12 || &header[4..8] != b"ftyp" {
                let mut result = Map::new();
                result.insert("value".to_string(), Value::Bool(false));
                return Ok(Value::Object(result));
            }
            let declared = u32::from_be_bytes([header[0], header[1], header[2], header[3]]) as usize;
            let end = declared.min(header.len());
            let mut offset = 8usize;
            let mut has_avif = false;
            let mut has_heif = false;
            while offset + 4 <= end {
                let brand = &header[offset..offset + 4];
                if brand == b"avif" || brand == b"avis" {
                    has_avif = true;
                }
                if [
                    &b"heic"[..],
                    &b"heix"[..],
                    &b"heim"[..],
                    &b"heis"[..],
                    &b"hevc"[..],
                    &b"hevx"[..],
                    &b"mif1"[..],
                    &b"mif2"[..],
                    &b"msf1"[..],
                ]
                .contains(&brand)
                {
                    has_heif = true;
                }
                offset += if offset == 8 { 8 } else { 4 };
            }
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(!has_avif && has_heif));
            Ok(Value::Object(result))
        }
        "heifSafeMime" => {
            let is_image = request.get("isImageKind").and_then(Value::as_bool).unwrap_or(false);
            let is_heif = request.get("isHeif").and_then(Value::as_bool).unwrap_or(false);
            let mime = field_str(&request, "mimeType").map(str::to_string);
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                if is_image && is_heif {
                    Value::String("application/octet-stream".to_string())
                } else {
                    mime.map_or(Value::Null, Value::String)
                },
            );
            Ok(Value::Object(result))
        }
        "lostBackslashes" => {
            let path = field_str(&request, "path").ok_or_else(invalid)?;
            let chars: Vec<char> = path.chars().collect();
            let drive_lost = chars.len() >= 2
                && chars[0].is_ascii_alphabetic()
                && chars[1] == ':'
                && (chars.len() == 2 || (chars[2] != '\\' && chars[2] != '/'));
            let control = chars.iter().any(|ch| (*ch as u32) < 0x20);
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(drive_lost || control));
            Ok(Value::Object(result))
        }
        "sourceFailureReason" => {
            let code = field_str(&request, "code");
            let syscall = field_str(&request, "syscall");
            let message = field_str(&request, "message").unwrap_or("");
            let value = match code {
                Some(code) => match syscall {
                    Some(syscall) => format!("{code} from {syscall}"),
                    None => code.to_string(),
                },
                None => message.strip_suffix('.').unwrap_or(message).to_string(),
            };
            string_result(&value)
        }
        "previewUrl" => {
            let id = field_str(&request, "id").ok_or_else(invalid)?;
            string_result(&format!("openbot-attachment://file/{id}"))
        }
        "manifestAttachment" => {
            let attachment = request
                .get("attachment")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            let mut entry = Map::new();
            for key in ["id", "name", "size", "kind", "mimeType", "previewKind", "sha256"] {
                entry.insert(key.to_string(), attachment.get(key).cloned().ok_or_else(invalid)?);
            }
            // relativePath mirrors name and sits after name in the manifest shape.
            let mut ordered = Map::new();
            ordered.insert("id".to_string(), entry.shift_remove("id").unwrap_or(Value::Null));
            if let Some(name) = entry.shift_remove("name") {
                ordered.insert("name".to_string(), name.clone());
                ordered.insert("relativePath".to_string(), name);
            }
            for key in ["size", "kind", "mimeType", "previewKind", "sha256"] {
                if let Some(value) = entry.shift_remove(key) {
                    ordered.insert(key.to_string(), value);
                }
            }
            let mut result = Map::new();
            result.insert("entry".to_string(), Value::Object(ordered));
            Ok(Value::Object(result))
        }
        "attachmentSummary" => {
            let mut summary = Map::new();
            summary.insert(
                "id".to_string(),
                Value::String(field_str(&request, "id").ok_or_else(invalid)?.to_string()),
            );
            summary.insert(
                "name".to_string(),
                Value::String(field_str(&request, "name").ok_or_else(invalid)?.to_string()),
            );
            summary.insert("size".to_string(), request.get("size").cloned().ok_or_else(invalid)?);
            summary.insert(
                "kind".to_string(),
                Value::String(field_str(&request, "kind").ok_or_else(invalid)?.to_string()),
            );
            summary.insert(
                "mimeType".to_string(),
                Value::String(field_str(&request, "mimeType").ok_or_else(invalid)?.to_string()),
            );
            summary.insert(
                "previewKind".to_string(),
                Value::String(field_str(&request, "previewKind").ok_or_else(invalid)?.to_string()),
            );
            summary.insert(
                "previewUrl".to_string(),
                request.get("previewUrl").cloned().unwrap_or(Value::Null),
            );
            let mut result = Map::new();
            result.insert("summary".to_string(), Value::Object(summary));
            Ok(Value::Object(result))
        }
        "transferRoot" => {
            let root = field_str(&request, "root").ok_or_else(invalid)?;
            let segment = field_str(&request, "firstSegment");
            let separator = if request.get("windows").and_then(Value::as_bool) == Some(true) {
                "\\"
            } else {
                "/"
            };
            let value = match segment {
                Some(segment) if !segment.is_empty() && !segment.starts_with('.') && request.get("candidateOk").and_then(Value::as_bool) == Some(true) => {
                    Some(format!("{root}{separator}{segment}"))
                }
                _ => None,
            };
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                value.map_or(Value::Null, Value::String),
            );
            Ok(Value::Object(result))
        }
        "generatedRoot" => {
            let root = field_str(&request, "root").ok_or_else(invalid)?;
            let segments = request
                .get("segments")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let separator = if request.get("windows").and_then(Value::as_bool) == Some(true) {
                "\\"
            } else {
                "/"
            };
            let first = segments.first().and_then(Value::as_str);
            let second = segments.get(1).and_then(Value::as_str);
            let candidate_ok = request.get("candidateOk").and_then(Value::as_bool).unwrap_or(false);
            let value = match (first, second) {
                (Some("generated"), Some(second)) if candidate_ok && !second.is_empty() && !second.starts_with('.') => {
                    Some(format!("{root}{separator}generated{separator}{second}"))
                }
                _ => None,
            };
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                value.map_or(Value::Null, Value::String),
            );
            Ok(Value::Object(result))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_attachment_files_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_attachment_files_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
