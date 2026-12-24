use regex::Regex;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::{LazyLock, Mutex};

static LOGGED_START_FAILURES: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
static SLOW_VERSION_READS: LazyLock<Mutex<HashSet<String>>> = LazyLock::new(|| Mutex::new(HashSet::new()));
static KEPT_VERSION_READS: LazyLock<Mutex<HashMap<String, (String, f64)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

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

fn bool_field(input: &Map<String, Value>, key: &str) -> Result<bool, String> {
    input.get(key).and_then(Value::as_bool).ok_or_else(invalid)
}

fn bool_field_or(input: &Map<String, Value>, key: &str, default: bool) -> bool {
    input.get(key).and_then(Value::as_bool).unwrap_or(default)
}

fn opt_string_field(input: &Map<String, Value>, key: &str) -> Result<Option<String>, String> {
    match input.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        _ => Err(invalid()),
    }
}

fn opt_string_value(value: Option<&Value>) -> Result<Option<String>, String> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        _ => Err(invalid()),
    }
}

fn string_array_field(input: &Map<String, Value>, key: &str) -> Result<Vec<String>, String> {
    let items = input.get(key).and_then(Value::as_array).ok_or_else(invalid)?;
    let mut out = Vec::new();
    for item in items {
        out.push(item.as_str().ok_or_else(invalid)?.to_string());
    }
    Ok(out)
}

fn env_entry<'a>(environment: &'a Value, key: &str) -> Option<&'a str> {
    environment.as_object().and_then(|map| map.get(key)).and_then(Value::as_str)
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

fn js_trim_str(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

fn is_space_byte(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

fn ascii_trim_bytes(text: &str) -> &str {
    let bytes = text.as_bytes();
    let mut start = 0usize;
    let mut end = bytes.len();
    while start < end && is_space_byte(bytes[start]) {
        start += 1;
    }
    while end > start && is_space_byte(bytes[end - 1]) {
        end -= 1;
    }
    &text[start..end]
}

fn skip_spaces_bytes(bytes: &[u8], mut pos: usize) -> usize {
    while pos < bytes.len() && is_space_byte(bytes[pos]) {
        pos += 1;
    }
    pos
}

fn starts_with_ci(bytes: &[u8], pos: usize, needle: &[u8]) -> bool {
    pos + needle.len() <= bytes.len() && bytes[pos..pos + needle.len()].eq_ignore_ascii_case(needle)
}

fn join_normalized(root: &str, name: &str, separator: &str) -> String {
    let windows = separator == "\\";
    let split_kind = |text: &str| -> Vec<String> {
        if windows {
            text.split(['/', '\\']).map(str::to_string).collect()
        } else {
            text.split('/').map(str::to_string).collect()
        }
    };
    let drive_absolute = windows
        && root.len() >= 3
        && root.as_bytes()[0].is_ascii_alphabetic()
        && root.as_bytes()[1] == b':'
        && matches!(root.as_bytes()[2], b'\\' | b'/');
    let is_absolute = root.starts_with(separator) || (windows && root.starts_with('/')) || drive_absolute;
    let unc = windows
        && root.chars().take(2).filter(|ch| *ch == '/' || *ch == '\\').count() == 2
        && root.len() >= 2;
    let mut segments = split_kind(root);
    segments.extend(split_kind(name));
    let mut out: Vec<String> = Vec::new();
    let mut reserved = 0usize;
    let mut skip = 0usize;
    let mut drive = false;
    if unc {
        let mut taken = 0;
        skip = segments.len();
        for (index, segment) in segments.iter().enumerate() {
            if taken == 2 {
                skip = index;
                break;
            }
            if !segment.is_empty() {
                out.push(segment.clone());
                taken += 1;
            }
        }
        reserved = out.len();
    } else if windows && let Some(first) = segments.first() {
        let first_bytes = first.as_bytes();
        if first_bytes.len() == 2 && first_bytes[0].is_ascii_alphabetic() && first_bytes[1] == b':' {
            out.push(first.clone());
            reserved = 1;
            skip = 1;
            drive = true;
        }
    }
    for segment in segments.iter().skip(skip) {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            if out.len() > reserved && out.last().is_some_and(|last| last != "..") {
                out.pop();
            } else if !is_absolute {
                out.push(segment.clone());
            }
            continue;
        }
        out.push(segment.clone());
    }
    let joined = out.join(separator);
    if unc {
        format!("{separator}{separator}{joined}")
    } else if is_absolute && !drive {
        format!("{separator}{joined}")
    } else {
        joined
    }
}

fn join_many(first: &str, rest: &[&str], separator: &str) -> String {
    let mut acc = first.to_string();
    for part in rest {
        acc = join_normalized(&acc, part, separator);
    }
    acc
}

fn is_separator_byte(byte: u8, windows: bool) -> bool {
    if windows {
        byte == b'\\' || byte == b'/'
    } else {
        byte == b'/'
    }
}

fn basename_kind(path: &str, windows: bool) -> String {
    if path.is_empty() {
        return String::new();
    }
    let bytes = path.as_bytes();
    let mut end = bytes.len();
    while end > 0 && is_separator_byte(bytes[end - 1], windows) {
        end -= 1;
    }
    if end == 0 {
        return path.to_string();
    }
    let trimmed = &path[..end];
    let last = if windows {
        trimmed.rfind(['\\', '/'])
    } else {
        trimmed.rfind('/')
    };
    match last {
        None => trimmed.to_string(),
        Some(index) => trimmed[index + 1..].to_string(),
    }
}

fn dirname_kind(path: &str, windows: bool) -> String {
    if path.is_empty() {
        return ".".to_string();
    }
    let bytes = path.as_bytes();
    let mut end = bytes.len();
    while end > 0 && is_separator_byte(bytes[end - 1], windows) {
        end -= 1;
    }
    if end == 0 {
        return if windows { "\\".to_string() } else { "/".to_string() };
    }
    let trimmed = &path[..end];
    if windows
        && trimmed.len() >= 2
        && (bytes[0] == b'\\' || bytes[0] == b'/')
        && (bytes[1] == b'\\' || bytes[1] == b'/')
    {
        let trimmed_bytes = trimmed.as_bytes();
        let mut index = 0usize;
        while index < trimmed_bytes.len() && is_separator_byte(trimmed_bytes[index], true) {
            index += 1;
        }
        while index < trimmed_bytes.len() && !is_separator_byte(trimmed_bytes[index], true) {
            index += 1;
        }
        while index < trimmed_bytes.len() && is_separator_byte(trimmed_bytes[index], true) {
            index += 1;
        }
        while index < trimmed_bytes.len() && !is_separator_byte(trimmed_bytes[index], true) {
            index += 1;
        }
        if trimmed.len() <= index {
            return trimmed.to_string();
        }
    }
    let last = if windows {
        trimmed.rfind(['\\', '/'])
    } else {
        trimmed.rfind('/')
    };
    match last {
        None => {
            if windows
                && trimmed.len() >= 2
                && trimmed.as_bytes()[0].is_ascii_alphabetic()
                && trimmed.as_bytes()[1] == b':'
            {
                if trimmed.len() == 2 && path.len() > 2 {
                    format!("{}\\", &trimmed[..2])
                } else {
                    trimmed[..2].to_string()
                }
            } else {
                ".".to_string()
            }
        }
        Some(0) => {
            if windows {
                "\\".to_string()
            } else {
                "/".to_string()
            }
        }
        Some(index) => {
            let dir = &trimmed[..index];
            let cleaned = if windows {
                dir.trim_end_matches(['\\', '/'])
            } else {
                dir.trim_end_matches('/')
            };
            if cleaned.is_empty() {
                if windows {
                    "\\".to_string()
                } else {
                    "/".to_string()
                }
            } else if windows
                && cleaned.len() == 2
                && cleaned.as_bytes()[0].is_ascii_alphabetic()
                && cleaned.as_bytes()[1] == b':'
            {
                format!("{cleaned}\\")
            } else {
                cleaned.to_string()
            }
        }
    }
}

fn win32_extname(path: &str) -> String {
    let bytes = path.as_bytes();
    if bytes.is_empty() || bytes.last().is_some_and(|byte| *byte == b'\\' || *byte == b'/') {
        return String::new();
    }
    let start = path.rfind(['\\', '/']).map_or(0, |index| index + 1);
    let base = &path[start..];
    let Some(dot) = base.rfind('.') else {
        return String::new();
    };
    if dot == 0 {
        return String::new();
    }
    base[dot..].to_string()
}

fn is_windows_launcher_script(executable: &str, platform: &str) -> bool {
    if platform != "win32" {
        return false;
    }
    let extension = win32_extname(executable).to_lowercase();
    extension == ".bat" || extension == ".cmd"
}

fn npm_package_folders(root: &str, name: &str, windows: bool) -> Vec<String> {
    let separator = if windows { "\\" } else { "/" };
    let mut folders: Vec<String> = Vec::new();
    let mut folder = join_many(root, &["bin"], separator);
    loop {
        if basename_kind(&folder, windows) != "node_modules" {
            folders.push(join_many(&folder, &["node_modules", "@openai", name], separator));
        }
        let parent = dirname_kind(&folder, windows);
        if parent == folder {
            return folders;
        }
        folder = parent;
    }
}

fn parse_u64_group(bytes: &[u8], mut pos: usize) -> Option<(u64, usize)> {
    let start = pos;
    let mut value: u64 = 0;
    while pos < bytes.len() && bytes[pos].is_ascii_digit() {
        value = value.checked_mul(10)?.checked_add((bytes[pos] - b'0') as u64)?;
        pos += 1;
    }
    if pos == start {
        return None;
    }
    Some((value, pos))
}

fn digits_version_at(bytes: &[u8], pos: usize) -> Option<(String, usize)> {
    let (first, mut cursor) = parse_u64_group(bytes, pos)?;
    if bytes.get(cursor) != Some(&b'.') {
        return None;
    }
    cursor += 1;
    let (second, next) = parse_u64_group(bytes, cursor)?;
    cursor = next;
    if bytes.get(cursor) != Some(&b'.') {
        return None;
    }
    cursor += 1;
    let (third, end) = parse_u64_group(bytes, cursor)?;
    Some((format!("{first}.{second}.{third}"), end))
}

fn search_version(bytes: &[u8], allow_v: bool) -> Option<String> {
    let mut index = 0usize;
    while index < bytes.len() {
        if allow_v
            && matches!(bytes[index], b'v' | b'V')
            && let Some((version, _)) = digits_version_at(bytes, index + 1)
        {
            return Some(version);
        }
        if let Some((version, _)) = digits_version_at(bytes, index) {
            return Some(version);
        }
        index += 1;
    }
    None
}

fn search_codex_version(bytes: &[u8]) -> Option<String> {
    let mut index = 0usize;
    while index < bytes.len() {
        if starts_with_ci(bytes, index, b"codex-cli") {
            let after = skip_spaces_bytes(bytes, index + 9);
            if after > index + 9
                && let Some((version, _)) = digits_version_at(bytes, after)
            {
                return Some(version);
            }
        }
        if let Some((version, _)) = digits_version_at(bytes, index) {
            return Some(version);
        }
        index += 1;
    }
    None
}

fn suffix_ok(bytes: &[u8], pos: usize, allow_dot: bool) -> bool {
    if pos == bytes.len() {
        return true;
    }
    let separator_ok = matches!(bytes[pos], b'-' | b'+') || (allow_dot && bytes[pos] == b'.');
    if pos + 1 >= bytes.len() || !separator_ok {
        return false;
    }
    bytes[pos + 1..]
        .iter()
        .all(|byte| byte.is_ascii_alphanumeric() || *byte == b'_' || *byte == b'.' || *byte == b'-')
}

fn anchored_version(output: &[u8], kind: &str) -> Option<String> {
    let trimmed = {
        let mut start = 0usize;
        let mut end = output.len();
        while start < end && is_space_byte(output[start]) {
            start += 1;
        }
        while end > start && is_space_byte(output[end - 1]) {
            end -= 1;
        }
        &output[start..end]
    };
    let mut pos = 0usize;
    match kind {
        "opencode" => {
            if starts_with_ci(trimmed, 0, b"opencode") {
                let after = skip_spaces_bytes(trimmed, 8);
                if after > 8 {
                    pos = after;
                }
            }
        }
        "cline" => {
            if starts_with_ci(trimmed, 0, b"cline") {
                let after = skip_spaces_bytes(trimmed, 5);
                if after > 5 {
                    pos = after;
                }
            }
        }
        "kimi" if starts_with_ci(trimmed, 0, b"kimi") => {
            let mut cursor = 4;
            if trimmed.get(cursor) == Some(&b',') {
                cursor += 1;
            }
            let after_spaces = skip_spaces_bytes(trimmed, cursor);
            if after_spaces > cursor && starts_with_ci(trimmed, after_spaces, b"version") {
                let after_version = skip_spaces_bytes(trimmed, after_spaces + 7);
                if after_version > after_spaces + 7 {
                    pos = after_version;
                }
            }
        }
        _ => {}
    }
    let allow_v = kind != "bun";
    let consume_v = if allow_v {
        matches!(trimmed.get(pos), Some(b'v') | Some(b'V'))
    } else {
        trimmed.get(pos) == Some(&b'v')
    };
    if consume_v {
        pos += 1;
    }
    let (version, end) = digits_version_at(trimmed, pos)?;
    if suffix_ok(trimmed, end, kind == "kimi") {
        Some(version)
    } else {
        None
    }
}

fn js_number(text: &str) -> f64 {
    let trimmed = ascii_trim_bytes(text);
    if trimmed.is_empty() {
        return 0.0;
    }
    let lower = trimmed.to_ascii_lowercase();
    if let Some(hex) = lower.strip_prefix("0x") {
        return i64::from_str_radix(hex, 16).map_or(f64::NAN, |value| value as f64);
    }
    if let Some(binary) = lower.strip_prefix("0b") {
        return i64::from_str_radix(binary, 2).map_or(f64::NAN, |value| value as f64);
    }
    if let Some(octal) = lower.strip_prefix("0o") {
        return i64::from_str_radix(octal, 8).map_or(f64::NAN, |value| value as f64);
    }
    trimmed.parse::<f64>().unwrap_or(f64::NAN)
}

fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn boundary_before(bytes: &[u8], pos: usize) -> bool {
    pos == 0 || !is_word_byte(bytes[pos - 1])
}

fn boundary_after(bytes: &[u8], pos: usize) -> bool {
    pos >= bytes.len() || !is_word_byte(bytes[pos])
}

fn digit_run_end(bytes: &[u8], pos: usize) -> Option<usize> {
    let mut cursor = pos;
    while cursor < bytes.len() && bytes[cursor].is_ascii_digit() {
        cursor += 1;
    }
    if cursor == pos {
        None
    } else {
        Some(cursor)
    }
}

fn exact_digits_end(bytes: &[u8], pos: usize, count: usize) -> Option<usize> {
    let end = pos.checked_add(count)?;
    if end <= bytes.len() && bytes[pos..end].iter().all(|byte| byte.is_ascii_digit()) {
        Some(end)
    } else {
        None
    }
}

fn raw_version_at(bytes: &[u8], pos: usize) -> Option<(String, usize)> {
    let first_end = digit_run_end(bytes, pos)?;
    if bytes.get(first_end) != Some(&b'.') {
        return None;
    }
    let second_end = digit_run_end(bytes, first_end + 1)?;
    if bytes.get(second_end) != Some(&b'.') {
        return None;
    }
    let third_end = digit_run_end(bytes, second_end + 1)?;
    Some((
        format!(
            "{}.{}.{}",
            String::from_utf8_lossy(&bytes[pos..first_end]),
            String::from_utf8_lossy(&bytes[first_end + 1..second_end]),
            String::from_utf8_lossy(&bytes[second_end + 1..third_end])
        ),
        third_end,
    ))
}

fn bare_version_search(bytes: &[u8]) -> Option<String> {
    for start in 0..bytes.len() {
        if boundary_before(bytes, start)
            && bytes[start].is_ascii_digit()
            && let Some((version, end)) = raw_version_at(bytes, start)
            && boundary_after(bytes, end)
        {
            return Some(version);
        }
    }
    None
}

fn prefixed_version_search(bytes: &[u8], prefix: &[u8]) -> Option<String> {
    for start in 0..bytes.len() {
        if !boundary_before(bytes, start) || !starts_with_ci(bytes, start, prefix) {
            continue;
        }
        let mut pos = start + prefix.len();
        let spaces_start = pos;
        while pos < bytes.len() && matches!(bytes[pos], b' ' | b'\t') {
            pos += 1;
        }
        if pos == spaces_start {
            continue;
        }
        if matches!(bytes.get(pos), Some(b'v') | Some(b'V')) {
            pos += 1;
        }
        if let Some((version, end)) = raw_version_at(bytes, pos)
            && boundary_after(bytes, end)
        {
            return Some(version);
        }
    }
    bare_version_search(bytes)
}

fn muse_version_search(bytes: &[u8]) -> Option<String> {
    for start in 0..bytes.len() {
        if !boundary_before(bytes, start) || !bytes[start].is_ascii_digit() {
            continue;
        }
        let Some((_, end)) = raw_version_at(bytes, start) else {
            continue;
        };
        if !bytes[end..].starts_with(b"-R") {
            continue;
        }
        let Some(digits_end) = digit_run_end(bytes, end + 2) else {
            continue;
        };
        if bytes.get(digits_end) == Some(&b'.')
            && let Some(ext_end) = digit_run_end(bytes, digits_end + 1)
            && boundary_after(bytes, ext_end)
        {
            return Some(String::from_utf8_lossy(&bytes[start..ext_end]).into_owned());
        }
        if boundary_after(bytes, digits_end) {
            return Some(String::from_utf8_lossy(&bytes[start..digits_end]).into_owned());
        }
    }
    bare_version_search(bytes)
}

fn pi_version_search(bytes: &[u8]) -> Option<String> {
    let mut start = 0usize;
    let mut end = bytes.len();
    while start < end && is_space_byte(bytes[start]) {
        start += 1;
    }
    while end > start && is_space_byte(bytes[end - 1]) {
        end -= 1;
    }
    let trimmed = &bytes[start..end];
    for start in 0..trimmed.len() {
        if start > 0 && !is_space_byte(trimmed[start - 1]) {
            continue;
        }
        let mut pos = start;
        if trimmed.get(pos) == Some(&b'v') {
            pos += 1;
        }
        let Some((version, end)) = raw_version_at(trimmed, pos) else {
            continue;
        };
        if end == trimmed.len() || is_space_byte(trimmed[end]) {
            return Some(version);
        }
        if matches!(trimmed[end], b'-' | b'+') {
            let mut cursor = end + 1;
            let run_start = cursor;
            while cursor < trimmed.len()
                && (is_word_byte(trimmed[cursor]) || matches!(trimmed[cursor], b'.' | b'-'))
            {
                cursor += 1;
            }
            if cursor > run_start && (cursor == trimmed.len() || is_space_byte(trimmed[cursor])) {
                return Some(version);
            }
        }
    }
    None
}

fn hermes_version_search(bytes: &[u8]) -> Option<String> {
    let mut starts = vec![0usize];
    for index in 1..bytes.len() {
        if bytes[index - 1] == b'\n' || bytes[index - 1] == b'\r' {
            starts.push(index);
        }
    }
    for start in starts {
        if bytes[start..].starts_with(b"Hermes Agent v")
            && let Some((version, end)) = raw_version_at(bytes, start + 14)
            && boundary_after(bytes, end)
        {
            return Some(version);
        }
        if let Some((version, end)) = raw_version_at(bytes, start)
            && boundary_after(bytes, end)
        {
            return Some(version);
        }
    }
    None
}

fn antigravity_version(output: &[u8]) -> Option<String> {
    let mut start = 0usize;
    let mut end = output.len();
    while start < end && is_space_byte(output[start]) {
        start += 1;
    }
    while end > start && is_space_byte(output[end - 1]) {
        end -= 1;
    }
    let trimmed = &output[start..end];
    match raw_version_at(trimmed, 0) {
        Some((version, version_end)) if version_end == trimmed.len() => Some(version),
        _ => None,
    }
}

fn cursor_build_version(output: &[u8]) -> Option<String> {
    let mut start = 0usize;
    let mut end = output.len();
    while start < end && is_space_byte(output[start]) {
        start += 1;
    }
    while end > start && is_space_byte(output[end - 1]) {
        end -= 1;
    }
    let trimmed = &output[start..end];
    let whole = String::from_utf8_lossy(trimmed).into_owned();
    let mut pos = exact_digits_end(trimmed, 0, 4)?;
    if trimmed.get(pos) != Some(&b'.') {
        return None;
    }
    pos = exact_digits_end(trimmed, pos + 1, 2)?;
    if trimmed.get(pos) != Some(&b'.') {
        return None;
    }
    pos = exact_digits_end(trimmed, pos + 1, 2)?;
    let hex_ok = |start: usize| -> bool {
        start <= trimmed.len()
            && (7..=40).contains(&(trimmed.len() - start))
            && trimmed[start..]
                .iter()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(byte))
    };
    if trimmed.get(pos) == Some(&b'-') && hex_ok(pos + 1) {
        return Some(whole);
    }
    if trimmed.get(pos) != Some(&b'-') {
        return None;
    }
    let mut cursor = pos + 1;
    for part in 0..3 {
        cursor = exact_digits_end(trimmed, cursor, 2)?;
        if part < 2 {
            if trimmed.get(cursor) != Some(&b'-') {
                return None;
            }
            cursor += 1;
        }
    }
    if trimmed.get(cursor) == Some(&b'-') && hex_ok(cursor + 1) {
        Some(whole)
    } else {
        None
    }
}

fn parse_raw_version(kind: &str, output: &str) -> Result<Option<String>, String> {
    let bytes = output.as_bytes();
    let version = match kind {
        "codex" => search_codex_version(bytes),
        "claude" => search_version(bytes, false),
        "grok" => search_version(bytes, true),
        "opencode" | "cline" | "kimi" | "bun" => anchored_version(bytes, kind),
        "antigravity" => antigravity_version(bytes),
        "hermes" => hermes_version_search(bytes),
        "cursor" => cursor_build_version(bytes),
        "pi" => pi_version_search(bytes),
        "muse" => muse_version_search(bytes),
        "devin" => prefixed_version_search(bytes, b"devin"),
        "copilot" => prefixed_version_search(bytes, b"copilot cli"),
        "mistral" => prefixed_version_search(bytes, b"vibe-acp"),
        _ => return Err(invalid()),
    };
    Ok(version)
}

const CODEX_MIN: &[i64] = &[0, 156, 0];
const CLAUDE_MIN: &[i64] = &[2, 1, 232];
const GROK_MIN: &[i64] = &[1, 0, 5];
const CLINE_MIN: &[i64] = &[3, 0, 68];
const KIMI_MIN: &[i64] = &[1, 52, 0];
const PI_MIN: &[i64] = &[1, 1, 0];
const OLDEST_CURSOR_ACP_BUILD: &str = "2026.09.28-64d2043";

struct ProviderSpec {
    id: &'static str,
    kind: &'static str,
    command: &'static str,
    display: &'static str,
    parse_kind: &'static str,
    parse_error_key: &'static str,
    parse_error_provider: Option<&'static str>,
    min_version: Option<&'static [i64]>,
    outdated_key: Option<&'static str>,
}

const PROVIDER_SPECS: &[ProviderSpec] = &[
    ProviderSpec {
        id: "codex",
        kind: "codex",
        command: "codex",
        display: "ChatGPT",
        parse_kind: "codex",
        parse_error_key: "error.provider.codexVersionUnreadable",
        parse_error_provider: None,
        min_version: Some(CODEX_MIN),
        outdated_key: Some("error.provider.codexOutdated"),
    },
    ProviderSpec {
        id: "claude",
        kind: "claude",
        command: "claude",
        display: "Claude",
        parse_kind: "claude",
        parse_error_key: "error.provider.claudeVersionUnreadable",
        parse_error_provider: None,
        min_version: Some(CLAUDE_MIN),
        outdated_key: Some("error.provider.claudeOutdated"),
    },
    ProviderSpec {
        id: "grok",
        kind: "grok",
        command: "grok",
        display: "Grok",
        parse_kind: "grok",
        parse_error_key: "error.provider.grokVersionUnreadable",
        parse_error_provider: None,
        min_version: Some(GROK_MIN),
        outdated_key: Some("error.provider.grokOutdated"),
    },
    ProviderSpec {
        id: "opencode",
        kind: "opencode",
        command: "opencode",
        display: "OpenCode",
        parse_kind: "opencode",
        parse_error_key: "error.provider.opencodeVersionUnreadable",
        parse_error_provider: None,
        min_version: None,
        outdated_key: None,
    },
    ProviderSpec {
        id: "antigravity",
        kind: "antigravity",
        command: "antigravity",
        display: "Gemini",
        parse_kind: "antigravity",
        parse_error_key: "error.provider.antigravityVersionUnreadable",
        parse_error_provider: None,
        min_version: None,
        outdated_key: None,
    },
    ProviderSpec {
        id: "cursor",
        kind: "cursor",
        command: "cursor-agent",
        display: "Cursor",
        parse_kind: "cursor",
        parse_error_key: "error.provider.cursorVersionUnreadable",
        parse_error_provider: None,
        min_version: None,
        outdated_key: None,
    },
    ProviderSpec {
        id: "hermes",
        kind: "hermes",
        command: "hermes",
        display: "Hermes",
        parse_kind: "hermes",
        parse_error_key: "error.provider.hermesVersionUnreadable",
        parse_error_provider: None,
        min_version: None,
        outdated_key: None,
    },
    ProviderSpec {
        id: "cline",
        kind: "cline",
        command: "cline",
        display: "Cline",
        parse_kind: "cline",
        parse_error_key: "error.provider.clineVersionUnreadable",
        parse_error_provider: None,
        min_version: Some(CLINE_MIN),
        outdated_key: Some("error.provider.clineOutdated"),
    },
    ProviderSpec {
        id: "kimi",
        kind: "kimi",
        command: "kimi",
        display: "Kimi",
        parse_kind: "kimi",
        parse_error_key: "error.provider.kimiVersionUnreadable",
        parse_error_provider: None,
        min_version: Some(KIMI_MIN),
        outdated_key: Some("error.provider.kimiOutdated"),
    },
    ProviderSpec {
        id: "bun",
        kind: "bun",
        command: "bun",
        display: "Bun",
        parse_kind: "bun",
        parse_error_key: "error.provider.bunVersionUnreadable",
        parse_error_provider: None,
        min_version: None,
        outdated_key: None,
    },
    ProviderSpec {
        id: "pi",
        kind: "native",
        command: "pi",
        display: "Pi",
        parse_kind: "pi",
        parse_error_key: "error.provider.nativeVersionUnreadable",
        parse_error_provider: Some("Pi"),
        min_version: Some(PI_MIN),
        outdated_key: Some("error.provider.piOutdated"),
    },
    ProviderSpec {
        id: "muse",
        kind: "native",
        command: "muse",
        display: "Muse",
        parse_kind: "muse",
        parse_error_key: "error.provider.nativeVersionUnreadable",
        parse_error_provider: Some("Muse"),
        min_version: None,
        outdated_key: None,
    },
    ProviderSpec {
        id: "devin",
        kind: "native",
        command: "devin",
        display: "Devin",
        parse_kind: "devin",
        parse_error_key: "error.provider.nativeVersionUnreadable",
        parse_error_provider: Some("Devin"),
        min_version: None,
        outdated_key: None,
    },
    ProviderSpec {
        id: "copilot",
        kind: "native",
        command: "copilot",
        display: "GitHub Copilot",
        parse_kind: "copilot",
        parse_error_key: "error.provider.nativeVersionUnreadable",
        parse_error_provider: Some("GitHub Copilot"),
        min_version: None,
        outdated_key: None,
    },
    ProviderSpec {
        id: "mistral",
        kind: "native",
        command: "vibe-acp",
        display: "Mistral",
        parse_kind: "mistral",
        parse_error_key: "error.provider.nativeVersionUnreadable",
        parse_error_provider: Some("Mistral Vibe"),
        min_version: None,
        outdated_key: None,
    },
];

fn find_spec(provider: &str) -> Result<&'static ProviderSpec, String> {
    PROVIDER_SPECS
        .iter()
        .find(|spec| spec.id == provider)
        .ok_or_else(invalid)
}

fn command_name(provider: &str) -> String {
    if provider == "cursor" {
        "cursor-agent".to_string()
    } else if provider == "mistral" {
        "vibe-acp".to_string()
    } else {
        provider.to_string()
    }
}

fn error_spec(key: &str, params: Value, code: &str) -> Value {
    let mut map = Map::new();
    map.insert("key".to_string(), Value::String(key.to_string()));
    map.insert("params".to_string(), params);
    map.insert("code".to_string(), Value::String(code.to_string()));
    Value::Object(map)
}

fn parse_error_spec(spec: &ProviderSpec) -> Value {
    match spec.parse_error_provider {
        Some(label) => error_spec(spec.parse_error_key, json!({ "provider": label }), "invalid"),
        None => error_spec(spec.parse_error_key, json!({}), "invalid"),
    }
}

fn outdated_error_spec(spec: &ProviderSpec, version: &str) -> Value {
    let key = spec.outdated_key.unwrap_or("error.provider.nativeNotStarted");
    error_spec(key, json!({ "version": version }), "outdated")
}

fn timeout_error_spec(spec: &ProviderSpec) -> Value {
    error_spec(
        "error.provider.cliTimedOutRefresh",
        json!({ "provider": spec.display }),
        "timeout",
    )
}

fn minimum_version(version: &str, minimum: &[i64]) -> bool {
    let parts: Vec<f64> = version.split('.').map(js_number).collect();
    let mut result_value = true;
    for (index, required) in minimum.iter().enumerate() {
        let required = *required as f64;
        let part = parts.get(index).copied().unwrap_or(f64::NAN);
        if part > required {
            result_value = true;
            break;
        }
        if part < required {
            result_value = false;
            break;
        }
        if index + 1 == minimum.len() {
            result_value = true;
        }
    }
    result_value
}

fn is_version(value: &str) -> bool {
    let chars: Vec<char> = value.chars().collect();
    let mut index = 0usize;
    let mut groups = 0usize;
    while groups < 3 {
        let start = index;
        while index < chars.len() && chars[index].is_ascii_digit() {
            index += 1;
        }
        if index == start {
            return false;
        }
        groups += 1;
        if groups < 3 {
            if index >= chars.len() || chars[index] != '.' {
                return false;
            }
            index += 1;
        }
    }
    if index == chars.len() {
        return true;
    }
    if chars[index] != '-' {
        return false;
    }
    let rest: String = chars[index + 1..].iter().collect();
    let parts: Vec<&str> = rest.split('-').collect();
    let is_hex = |text: &str| !text.is_empty() && text.chars().all(|value| value.is_ascii_hexdigit());
    match parts.as_slice() {
        [date, hash] => {
            date.len() == 10
                && date.chars().enumerate().all(|(position, value)| {
                    if position == 4 || position == 7 {
                        value == '-'
                    } else {
                        value.is_ascii_digit()
                    }
                })
                && (7..=40).contains(&hash.len())
                && is_hex(hash)
        }
        [hash] => (7..=40).contains(&hash.len()) && is_hex(hash),
        _ => false,
    }
}

fn release_key(version: &str) -> String {
    let trimmed = match version.rfind('-') {
        Some(index) => {
            let suffix = &version[index + 1..];
            let hex_len = suffix.chars().take_while(|value| value.is_ascii_hexdigit()).count();
            if hex_len == suffix.len() && (7..=40).contains(&hex_len) {
                &version[..index]
            } else {
                version
            }
        }
        None => version,
    };
    trimmed.replace('-', ".")
}

fn compare_segment(left: &str, right: &str) -> f64 {
    let left_digits = !left.is_empty() && left.chars().all(|value| value.is_ascii_digit());
    let right_digits = !right.is_empty() && right.chars().all(|value| value.is_ascii_digit());
    if left_digits && right_digits {
        let left_trim = left.trim_start_matches('0');
        let right_trim = right.trim_start_matches('0');
        if left_trim.len() != right_trim.len() {
            return if left_trim.len() < right_trim.len() { -1.0 } else { 1.0 };
        }
        if left_trim != right_trim {
            return if left_trim < right_trim { -1.0 } else { 1.0 };
        }
        return 0.0;
    }
    if left == right {
        0.0
    } else if left < right {
        -1.0
    } else {
        1.0
    }
}

fn compare_releases(left: &str, right: &str) -> f64 {
    let left_key = release_key(left);
    let right_key = release_key(right);
    let left_parts: Vec<&str> = left_key.split('.').collect();
    let right_parts: Vec<&str> = right_key.split('.').collect();
    let count = left_parts.len().max(right_parts.len());
    for index in 0..count {
        let left_part = left_parts.get(index).copied().unwrap_or("");
        let right_part = right_parts.get(index).copied().unwrap_or("");
        let compared = compare_segment(left_part, right_part);
        if compared != 0.0 {
            return compared;
        }
    }
    0.0
}

fn older_version(installed: &str, target: &str) -> bool {
    is_version(installed) && is_version(target) && compare_releases(installed, target) < 0.0
}

fn gate_is_minimum(version: &str, minimum: &[i64]) -> bool {
    let parts: Vec<&str> = version.split('.').collect();
    for (index, required) in minimum.iter().enumerate() {
        let part = parts.get(index).and_then(|segment| {
            let trimmed = segment.trim();
            if trimmed.is_empty() {
                Some(0.0)
            } else {
                trimmed.parse::<f64>().ok()
            }
        });
        match part {
            Some(value) if value > *required as f64 => return true,
            Some(value) if value < *required as f64 => return false,
            _ => {}
        }
    }
    true
}

struct InstalledDecision {
    choice: String,
    passed_source: Option<String>,
    passed_version: Option<String>,
    passed_incomplete: bool,
}

fn installed_decision(
    resolved_source: &str,
    resolved_version: &str,
    installed_source: Option<&str>,
    installed_version: Option<&str>,
    installed_incomplete: bool,
    prefer_installed: bool,
    installed_chosen: bool,
) -> InstalledDecision {
    if resolved_source != "managed" || installed_source != Some("system") {
        return InstalledDecision {
            choice: "resolved".to_string(),
            passed_source: None,
            passed_version: None,
            passed_incomplete: false,
        };
    }
    let installed_version = installed_version.unwrap_or("");
    let as_new = installed_version == resolved_version || older_version(resolved_version, installed_version);
    if prefer_installed && (installed_chosen || (as_new && !installed_incomplete)) {
        let copy_offered = installed_incomplete || older_version(installed_version, resolved_version);
        InstalledDecision {
            choice: "installed".to_string(),
            passed_source: if copy_offered {
                Some("managed".to_string())
            } else {
                None
            },
            passed_version: if copy_offered {
                Some(resolved_version.to_string())
            } else {
                None
            },
            passed_incomplete: false,
        }
    } else {
        InstalledDecision {
            choice: "resolved".to_string(),
            passed_source: Some("system".to_string()),
            passed_version: Some(installed_version.to_string()),
            passed_incomplete: installed_incomplete,
        }
    }
}

fn installed_decision_value(decision: &InstalledDecision) -> Value {
    let mut map = Map::new();
    map.insert("choice".to_string(), Value::String(decision.choice.clone()));
    map.insert(
        "passedSource".to_string(),
        decision.passed_source.clone().map_or(Value::Null, Value::String),
    );
    map.insert(
        "passedVersion".to_string(),
        decision.passed_version.clone().map_or(Value::Null, Value::String),
    );
    map.insert("passedIncomplete".to_string(), Value::Bool(decision.passed_incomplete));
    Value::Object(map)
}

fn parse_installed_input(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let resolved_source = text_field(input, "resolvedSource")?;
    let resolved_version = text_field(input, "resolvedVersion")?;
    let installed_source = opt_string_value(input.get("installedSource"))?;
    let installed_version = opt_string_value(input.get("installedVersion"))?;
    let installed_incomplete = bool_field_or(input, "installedIncomplete", false);
    let prefer_installed = bool_field_or(input, "preferInstalled", false);
    let installed_chosen = bool_field_or(input, "installedChosen", false);
    let decision = installed_decision(
        resolved_source,
        resolved_version,
        installed_source.as_deref(),
        installed_version.as_deref(),
        installed_incomplete,
        prefer_installed,
        installed_chosen,
    );
    Ok(installed_decision_value(&decision))
}

#[derive(Clone)]
struct Candidate {
    executable: String,
    source: String,
}

impl Candidate {
    fn from_value(value: &Value) -> Result<Self, String> {
        let input = object(value)?;
        Ok(Self {
            executable: text_field(input, "executable")?.to_string(),
            source: text_field(input, "source")?.to_string(),
        })
    }

    fn to_value(&self) -> Value {
        json!({ "executable": self.executable, "source": self.source })
    }
}

#[derive(Clone)]
struct CliInfo {
    executable: String,
    version: String,
    source: String,
    launch_path: Option<String>,
    incomplete: bool,
}

impl CliInfo {
    fn to_cli_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("executable".to_string(), Value::String(self.executable.clone()));
        map.insert("version".to_string(), Value::String(self.version.clone()));
        map.insert("source".to_string(), Value::String(self.source.clone()));
        if let Some(path) = &self.launch_path {
            map.insert("launchPath".to_string(), Value::String(path.clone()));
        }
        if self.incomplete {
            map.insert("incomplete".to_string(), Value::Bool(true));
        }
        Value::Object(map)
    }

    fn to_state_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("executable".to_string(), Value::String(self.executable.clone()));
        map.insert("version".to_string(), Value::String(self.version.clone()));
        map.insert("source".to_string(), Value::String(self.source.clone()));
        map.insert(
            "launchPath".to_string(),
            self.launch_path.clone().map_or(Value::Null, Value::String),
        );
        map.insert("incomplete".to_string(), Value::Bool(self.incomplete));
        Value::Object(map)
    }

    fn from_state_value(value: &Value) -> Result<Self, String> {
        let input = object(value)?;
        Ok(Self {
            executable: text_field(input, "executable")?.to_string(),
            version: text_field(input, "version")?.to_string(),
            source: text_field(input, "source")?.to_string(),
            launch_path: opt_string_value(input.get("launchPath"))?,
            incomplete: bool_field_or(input, "incomplete", false),
        })
    }
}

#[derive(Clone)]
struct ResolverState {
    provider: String,
    kind: String,
    platform: String,
    configured: Option<String>,
    candidates: Vec<Candidate>,
    override_count: usize,
    index: usize,
    found: bool,
    first_failed_source: Option<String>,
    failed_source: Option<String>,
    windows_blocked: bool,
    failures: Vec<Value>,
    incomplete: Option<CliInfo>,
    outdated: Option<Value>,
    current: Option<Candidate>,
    hermes_phase: u8,
    pending_cli: Option<CliInfo>,
}

impl ResolverState {
    fn new(
        provider: &str,
        platform: &str,
        configured: Option<String>,
        candidates: Vec<Candidate>,
        override_count: usize,
    ) -> Result<Self, String> {
        let spec = find_spec(provider)?;
        Ok(Self {
            provider: provider.to_string(),
            kind: spec.kind.to_string(),
            platform: platform.to_string(),
            configured,
            candidates,
            override_count,
            index: 0,
            found: false,
            first_failed_source: None,
            failed_source: None,
            windows_blocked: false,
            failures: Vec::new(),
            incomplete: None,
            outdated: None,
            current: None,
            hermes_phase: 0,
            pending_cli: None,
        })
    }

    fn to_value(&self) -> Value {
        let mut map = Map::new();
        map.insert("provider".to_string(), Value::String(self.provider.clone()));
        map.insert("kind".to_string(), Value::String(self.kind.clone()));
        map.insert("platform".to_string(), Value::String(self.platform.clone()));
        map.insert(
            "configured".to_string(),
            self.configured.clone().map_or(Value::Null, Value::String),
        );
        map.insert(
            "candidates".to_string(),
            Value::Array(self.candidates.iter().map(Candidate::to_value).collect()),
        );
        map.insert("overrideCount".to_string(), Value::from(self.override_count as u64));
        map.insert("index".to_string(), Value::from(self.index as u64));
        map.insert("found".to_string(), Value::Bool(self.found));
        map.insert(
            "firstFailedSource".to_string(),
            self.first_failed_source.clone().map_or(Value::Null, Value::String),
        );
        map.insert(
            "failedSource".to_string(),
            self.failed_source.clone().map_or(Value::Null, Value::String),
        );
        map.insert("windowsBlocked".to_string(), Value::Bool(self.windows_blocked));
        map.insert("failures".to_string(), Value::Array(self.failures.clone()));
        map.insert(
            "incomplete".to_string(),
            self.incomplete
                .as_ref()
                .map_or(Value::Null, CliInfo::to_state_value),
        );
        map.insert(
            "outdated".to_string(),
            self.outdated.clone().unwrap_or(Value::Null),
        );
        map.insert(
            "current".to_string(),
            self.current.as_ref().map_or(Value::Null, Candidate::to_value),
        );
        map.insert("hermesPhase".to_string(), Value::from(self.hermes_phase as u64));
        map.insert(
            "pendingCli".to_string(),
            self.pending_cli
                .as_ref()
                .map_or(Value::Null, CliInfo::to_state_value),
        );
        Value::Object(map)
    }

    fn from_value(value: &Value) -> Result<Self, String> {
        let input = object(value)?;
        let candidates_value = input.get("candidates").and_then(Value::as_array).ok_or_else(invalid)?;
        let mut candidates = Vec::new();
        for item in candidates_value {
            candidates.push(Candidate::from_value(item)?);
        }
        let failures_value = input.get("failures").and_then(Value::as_array).ok_or_else(invalid)?;
        let failures = failures_value.to_vec();
        let incomplete = match input.get("incomplete") {
            None | Some(Value::Null) => None,
            Some(item) => Some(CliInfo::from_state_value(item)?),
        };
        let outdated = match input.get("outdated") {
            None | Some(Value::Null) => None,
            Some(item) => Some(item.clone()),
        };
        let current = match input.get("current") {
            None | Some(Value::Null) => None,
            Some(item) => Some(Candidate::from_value(item)?),
        };
        let pending_cli = match input.get("pendingCli") {
            None | Some(Value::Null) => None,
            Some(item) => Some(CliInfo::from_state_value(item)?),
        };
        Ok(Self {
            provider: text_field(input, "provider")?.to_string(),
            kind: text_field(input, "kind")?.to_string(),
            platform: text_field(input, "platform")?.to_string(),
            configured: opt_string_value(input.get("configured"))?,
            candidates,
            override_count: input.get("overrideCount").and_then(Value::as_u64).unwrap_or(0) as usize,
            index: input.get("index").and_then(Value::as_u64).unwrap_or(0) as usize,
            found: bool_field_or(input, "found", false),
            first_failed_source: opt_string_value(input.get("firstFailedSource"))?,
            failed_source: opt_string_value(input.get("failedSource"))?,
            windows_blocked: bool_field_or(input, "windowsBlocked", false),
            failures,
            incomplete,
            outdated,
            current,
            hermes_phase: input.get("hermesPhase").and_then(Value::as_u64).unwrap_or(0) as u8,
            pending_cli,
        })
    }
}

fn attach_log(mut action: Value, log: Option<Value>) -> Value {
    if let Some(log) = log
        && let Some(object) = action.as_object_mut()
    {
        object.insert("log".to_string(), log);
    }
    action
}

fn error_code(value: &Value) -> Option<&str> {
    value.get("code").and_then(Value::as_str)
}

fn start_log(state: &ResolverState, candidate: &Candidate, failure: &Value) -> Result<Option<Value>, String> {
    let code_text = match failure.get("code") {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        _ => "null".to_string(),
    };
    let signal_text = failure.get("signal").and_then(Value::as_str).unwrap_or("");
    let key = format!("{}\0{}\0{}", candidate.executable, code_text, signal_text);
    let mut logged = LOGGED_START_FAILURES.lock().map_err(|_| "internal".to_string())?;
    if logged.contains(&key) {
        return Ok(None);
    }
    logged.insert(key);
    let mut map = Map::new();
    map.insert("provider".to_string(), Value::String(state.provider.clone()));
    map.insert("source".to_string(), Value::String(candidate.source.clone()));
    if let Some(object) = failure.as_object() {
        for (name, value) in object {
            map.insert(name.clone(), value.clone());
        }
    }
    Ok(Some(Value::Object(map)))
}

fn not_started_spec(kind: &str) -> Result<Value, String> {
    let key = match kind {
        "codex" => "error.provider.codexNotStarted",
        "claude" => "error.provider.claudeNotStarted",
        "grok" => "error.provider.grokNotStarted",
        "cline" => "error.provider.clineNotStarted",
        "kimi" => "error.provider.kimiNotStarted",
        _ => return Err(invalid()),
    };
    Ok(error_spec(key, json!({}), "invalid"))
}

fn check_action(state: &ResolverState, candidate: &Candidate) -> Value {
    json!({
        "action": "checkExecutable",
        "state": state.to_value(),
        "executable": candidate.executable,
        "source": candidate.source
    })
}

fn read_action(state: &ResolverState, candidate: &Candidate, args: &[&str]) -> Value {
    json!({
        "action": "readVersion",
        "state": state.to_value(),
        "executable": candidate.executable,
        "source": candidate.source,
        "args": args
    })
}

fn code_mode_action(state: &ResolverState, candidate: &Candidate) -> Value {
    json!({
        "action": "checkCodeModeHost",
        "state": state.to_value(),
        "executable": candidate.executable
    })
}

fn done_action(state: &ResolverState, cli: &CliInfo) -> Value {
    json!({
        "action": "done",
        "state": state.to_value(),
        "cli": cli.to_cli_value()
    })
}

fn error_action(state: &ResolverState, error: Value) -> Value {
    json!({
        "action": "error",
        "state": state.to_value(),
        "error": error
    })
}

fn next_action(state: &mut ResolverState, log: Option<Value>) -> Result<Value, String> {
    loop {
        if state.index >= state.candidates.len() {
            return finish_state(state, log);
        }
        let candidate = state.candidates[state.index].clone();
        state.index += 1;
        if state.provider == "muse" && is_windows_launcher_script(&candidate.executable, &state.platform) {
            continue;
        }
        state.current = Some(candidate.clone());
        return Ok(attach_log(check_action(state, &candidate), log));
    }
}

fn finish_state(state: &mut ResolverState, log: Option<Value>) -> Result<Value, String> {
    let action = match state.kind.as_str() {
        "codex" => {
            if let Some(cli) = state.incomplete.clone() {
                done_action(state, &cli)
            } else if let Some(outdated) = state
                .failures
                .iter()
                .find(|failure| error_code(failure) == Some("outdated"))
                .cloned()
            {
                error_action(state, outdated)
            } else if !state.failures.is_empty() {
                let key = if state.first_failed_source.as_deref() == Some("managed") {
                    "error.provider.codexManagedNotStarted"
                } else {
                    "error.provider.codexNotStartedHint"
                };
                error_action(state, error_spec(key, json!({}), "invalid"))
            } else {
                error_action(state, error_spec("error.provider.codexMissing", json!({}), "missing"))
            }
        }
        "claude" => {
            if let Some(outdated) = state
                .failures
                .iter()
                .find(|failure| error_code(failure) == Some("outdated"))
                .cloned()
            {
                error_action(state, outdated)
            } else if !state.failures.is_empty() {
                let key = if state.first_failed_source.as_deref() == Some("managed") {
                    "error.provider.claudeManagedNotStarted"
                } else {
                    "error.provider.claudeNotStartedHint"
                };
                error_action(state, error_spec(key, json!({}), "invalid"))
            } else {
                error_action(state, error_spec("error.provider.claudeMissing", json!({}), "missing"))
            }
        }
        "grok" => {
            if let Some(outdated) = state
                .failures
                .iter()
                .find(|failure| error_code(failure) == Some("outdated"))
                .cloned()
            {
                error_action(state, outdated)
            } else if !state.failures.is_empty() {
                error_action(
                    state,
                    error_spec("error.provider.grokNotStartedHint", json!({}), "invalid"),
                )
            } else {
                error_action(state, error_spec("error.provider.grokMissing", json!({}), "missing"))
            }
        }
        "opencode" => {
            let key = if state.found {
                "error.provider.opencodeNotStarted"
            } else {
                "error.provider.opencodeMissing"
            };
            error_action(state, error_spec(key, json!({}), if state.found { "invalid" } else { "missing" }))
        }
        "antigravity" => {
            if !state.found && state.override_count > 0 {
                error_action(
                    state,
                    error_spec("error.provider.antigravityOverrideInvalid", json!({}), "invalid"),
                )
            } else {
                let key = if state.found {
                    "error.provider.antigravityNotStarted"
                } else {
                    "error.provider.antigravityMissing"
                };
                error_action(state, error_spec(key, json!({}), if state.found { "invalid" } else { "missing" }))
            }
        }
        "cursor" => {
            let key = if state.found {
                "error.provider.cursorNotStarted"
            } else {
                "error.provider.cursorMissing"
            };
            error_action(state, error_spec(key, json!({}), if state.found { "invalid" } else { "missing" }))
        }
        "hermes" => {
            let key = if state.found {
                "error.provider.hermesNotStarted"
            } else {
                "error.provider.hermesMissing"
            };
            error_action(state, error_spec(key, json!({}), if state.found { "invalid" } else { "missing" }))
        }
        "cline" => {
            if let Some(outdated) = state
                .failures
                .iter()
                .find(|failure| error_code(failure) == Some("outdated"))
                .cloned()
            {
                error_action(state, outdated)
            } else if let Some(first) = state.failures.first().cloned() {
                error_action(state, first)
            } else {
                error_action(state, error_spec("error.provider.clineMissing", json!({}), "missing"))
            }
        }
        "kimi" => {
            if let Some(outdated) = state
                .failures
                .iter()
                .find(|failure| error_code(failure) == Some("outdated"))
                .cloned()
            {
                error_action(state, outdated)
            } else if let Some(first) = state.failures.first().cloned() {
                error_action(state, first)
            } else {
                error_action(state, error_spec("error.provider.kimiMissing", json!({}), "missing"))
            }
        }
        "native" => {
            if let Some(outdated) = state.outdated.clone() {
                error_action(state, outdated)
            } else {
                let spec = find_spec(&state.provider)?;
                let key = if !state.found {
                    "error.provider.nativeMissing"
                } else if state.windows_blocked {
                    "error.provider.windowsBlocked"
                } else if state.failed_source.as_deref() == Some("managed") {
                    "error.provider.nativeManagedNotStarted"
                } else {
                    "error.provider.nativeNotStarted"
                };
                let code = if state.found { "invalid" } else { "missing" };
                error_action(
                    state,
                    error_spec(key, json!({ "provider": spec.display }), code),
                )
            }
        }
        _ => return Err(invalid()),
    };
    Ok(attach_log(action, log))
}

fn handle_executable_true(state: &mut ResolverState, candidate: &Candidate) -> Result<Value, String> {
    match state.kind.as_str() {
        "opencode" | "antigravity" | "hermes" | "native" => {
            state.found = true;
        }
        _ => {}
    }
    if state.kind == "hermes" {
        state.hermes_phase = 0;
        Ok(read_action(state, candidate, &["acp", "--version"]))
    } else {
        Ok(read_action(state, candidate, &["--version"]))
    }
}

fn resolve_start(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let provider = text_field(input, "provider")?;
    let platform = text_field(input, "platform")?;
    let configured = opt_string_field(input, "configured")?;
    let candidates_value = input.get("candidates").and_then(Value::as_array).ok_or_else(invalid)?;
    let mut candidates = Vec::new();
    for item in candidates_value {
        candidates.push(Candidate::from_value(item)?);
    }
    let override_count = input.get("overrideCount").and_then(Value::as_u64).unwrap_or(0) as usize;
    let mut state = ResolverState::new(provider, platform, configured, candidates, override_count)?;
    let action = next_action(&mut state, None)?;
    value_result(action)
}

fn handle_read_ok(
    state: &mut ResolverState,
    stdout: &str,
    launch_path: Option<String>,
) -> Result<Value, String> {
    let candidate = state.current.clone().ok_or_else(invalid)?;
    let spec = find_spec(&state.provider)?;
    let parsed = parse_raw_version(&spec.parse_kind, stdout)?;
    let outcome: Result<String, Value> = match parsed {
        None => Err(parse_error_spec(spec)),
        Some(version) => match spec.min_version {
            Some(minimum) if !minimum_version(&version, minimum) => {
                Err(outdated_error_spec(spec, &version))
            }
            _ => Ok(version),
        },
    };
    match state.kind.as_str() {
        "codex" => match outcome {
            Err(error) => {
                if state.first_failed_source.is_none() {
                    state.first_failed_source = Some(candidate.source.clone());
                }
                state.failures.push(error);
                next_action(state, None)
            }
            Ok(version) => {
                let cli = CliInfo {
                    executable: candidate.executable.clone(),
                    version,
                    source: candidate.source.clone(),
                    launch_path,
                    incomplete: false,
                };
                let configured_match = state.configured.as_deref() == Some(cli.executable.as_str());
                if cli.source == "managed" || configured_match {
                    Ok(done_action(state, &cli))
                } else {
                    state.pending_cli = Some(cli);
                    Ok(code_mode_action(state, &candidate))
                }
            }
        },
        "claude" => match outcome {
            Err(error) => {
                if state.first_failed_source.is_none() {
                    state.first_failed_source = Some(candidate.source.clone());
                }
                state.failures.push(error);
                next_action(state, None)
            }
            Ok(version) => {
                let cli = CliInfo {
                    executable: candidate.executable.clone(),
                    version,
                    source: candidate.source.clone(),
                    launch_path,
                    incomplete: false,
                };
                Ok(done_action(state, &cli))
            }
        },
        "grok" | "cline" | "kimi" => match outcome {
            Err(error) => {
                state.failures.push(error);
                next_action(state, None)
            }
            Ok(version) => {
                let cli = CliInfo {
                    executable: candidate.executable.clone(),
                    version,
                    source: candidate.source.clone(),
                    launch_path,
                    incomplete: false,
                };
                Ok(done_action(state, &cli))
            }
        },
        "opencode" | "antigravity" => match outcome {
            Err(_) => next_action(state, None),
            Ok(version) => {
                let cli = CliInfo {
                    executable: candidate.executable.clone(),
                    version,
                    source: candidate.source.clone(),
                    launch_path,
                    incomplete: false,
                };
                Ok(done_action(state, &cli))
            }
        },
        "cursor" => match outcome {
            Err(_) => {
                state.found = true;
                next_action(state, None)
            }
            Ok(version) => {
                if older_version(&version, OLDEST_CURSOR_ACP_BUILD) {
                    next_action(state, None)
                } else {
                    let cli = CliInfo {
                        executable: candidate.executable.clone(),
                        version,
                        source: candidate.source.clone(),
                        launch_path,
                        incomplete: false,
                    };
                    Ok(done_action(state, &cli))
                }
            }
        },
        "hermes" => match outcome {
            Err(_) => {
                if state.hermes_phase == 0 {
                    state.hermes_phase = 1;
                    Ok(read_action(state, &candidate, &["--version"]))
                } else {
                    next_action(state, None)
                }
            }
            Ok(version) => {
                let cli = CliInfo {
                    executable: candidate.executable.clone(),
                    version,
                    source: "system".to_string(),
                    launch_path,
                    incomplete: false,
                };
                Ok(done_action(state, &cli))
            }
        },
        "native" => match outcome {
            Err(error) => {
                if error_code(&error) == Some("outdated") {
                    state.outdated = Some(error);
                    next_action(state, None)
                } else {
                    if state.failed_source.is_none() {
                        state.failed_source = Some(candidate.source.clone());
                    }
                    let failure = json!({ "code": "invalid" });
                    let log = start_log(state, &candidate, &failure)?;
                    next_action(state, log)
                }
            }
            Ok(version) => {
                let cli = CliInfo {
                    executable: candidate.executable.clone(),
                    version,
                    source: candidate.source.clone(),
                    launch_path,
                    incomplete: false,
                };
                Ok(done_action(state, &cli))
            }
        },
        _ => Err(invalid()),
    }
}

fn handle_read_fail(
    state: &mut ResolverState,
    timeout: bool,
    windows_blocked: bool,
    failure: Value,
) -> Result<Value, String> {
    let candidate = state.current.clone().ok_or_else(invalid)?;
    let spec = find_spec(&state.provider)?;
    if timeout {
        if state.kind == "codex"
            && let Some(cli) = state.incomplete.clone()
        {
            return Ok(done_action(state, &cli));
        }
        return Ok(error_action(state, timeout_error_spec(spec)));
    }
    match state.kind.as_str() {
        "codex" | "claude" => {
            if state.first_failed_source.is_none() {
                state.first_failed_source = Some(candidate.source.clone());
            }
            let error = not_started_spec(&state.kind)?;
            state.failures.push(error);
            next_action(state, None)
        }
        "grok" | "cline" | "kimi" => {
            let error = not_started_spec(&state.kind)?;
            state.failures.push(error);
            next_action(state, None)
        }
        "opencode" | "antigravity" => next_action(state, None),
        "cursor" => {
            state.found = true;
            next_action(state, None)
        }
        "hermes" => {
            if state.hermes_phase == 0 {
                state.hermes_phase = 1;
                Ok(read_action(state, &candidate, &["--version"]))
            } else {
                next_action(state, None)
            }
        }
        "native" => {
            if state.failed_source.is_none() {
                state.failed_source = Some(candidate.source.clone());
            }
            if windows_blocked {
                state.windows_blocked = true;
            }
            let log = start_log(state, &candidate, &failure)?;
            next_action(state, log)
        }
        _ => Err(invalid()),
    }
}

fn resolve_step(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let state_value = input.get("state").ok_or_else(invalid)?;
    let mut state = ResolverState::from_value(state_value)?;
    let event = object(input.get("event").ok_or_else(invalid)?)?;
    let event_type = text_field(event, "type")?;
    let action = match event_type {
        "executable" => {
            let ok = bool_field(event, "ok")?;
            let candidate = state.current.clone().ok_or_else(invalid)?;
            if ok {
                handle_executable_true(&mut state, &candidate)?
            } else {
                next_action(&mut state, None)?
            }
        }
        "readOk" => {
            let stdout = text_field(event, "stdout")?;
            let launch_path = opt_string_value(event.get("launchPath"))?;
            handle_read_ok(&mut state, stdout, launch_path)?
        }
        "readFail" => {
            let cause = object(event.get("cause").ok_or_else(invalid)?)?;
            let (timeout, windows_blocked, failure) =
                classify_cause_fields(cause, bool_field_or(event, "isWindows", false))?;
            handle_read_fail(&mut state, timeout, windows_blocked, failure)?
        }
        "codeModeHost" => {
            let ok = bool_field(event, "ok")?;
            let cli = state.pending_cli.take().ok_or_else(invalid)?;
            if ok {
                done_action(&state, &cli)
            } else {
                if state.incomplete.is_none() {
                    let mut incomplete = cli;
                    incomplete.incomplete = true;
                    state.incomplete = Some(incomplete);
                }
                next_action(&mut state, None)?
            }
        }
        _ => return Err(invalid()),
    };
    value_result(action)
}

fn op_compare_releases(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let left = text_field(input, "left")?;
    let right = text_field(input, "right")?;
    value_result(Value::from(compare_releases(left, right)))
}

fn op_is_version(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    value_result(Value::Bool(is_version(text_field(input, "value")?)))
}

fn op_older_version(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let installed = text_field(input, "installed")?;
    let target = text_field(input, "target")?;
    value_result(Value::Bool(older_version(installed, target)))
}

fn op_version_gate(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let gate = text_field(input, "gate")?;
    let version = text_field(input, "version")?;
    let minimum: &[i64] = match gate {
        "claudePromptSnapshot" => &[2, 1, 263],
        "codexDynamicSubagent" => &[0, 162, 0],
        "codexMcpToolList" => &[0, 164, 0],
        "antigravityStateFolders" => &[1, 5, 3],
        "antigravityReportsUsage" => &[1, 5, 16],
        "antigravityUsageCommand" => &[1, 5, 22],
        _ => return Err(invalid()),
    };
    value_result(Value::Bool(gate_is_minimum(version, minimum)))
}

fn op_parse_version(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let provider = text_field(input, "provider")?;
    let output = text_field(input, "output")?;
    let spec = find_spec(provider)?;
    let parsed = parse_raw_version(&spec.parse_kind, output)?;
    let value = match parsed {
        Some(version) => json!({ "ok": true, "version": version, "error": Value::Null }),
        None => json!({ "ok": false, "version": Value::Null, "error": parse_error_spec(spec) }),
    };
    value_result(value)
}

fn op_parse_cursor_manifest(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let manifest = text_field(input, "manifest")?;
    let version = serde_json::from_str::<Value>(manifest)
        .ok()
        .and_then(|parsed| match parsed.get("version") {
            Some(Value::String(text)) => Some(text.clone()),
            _ => None,
        })
        .and_then(|text| cursor_build_version(text.as_bytes()));
    let value = match version {
        Some(version) => json!({ "ok": true, "version": version, "error": Value::Null }),
        None => json!({
            "ok": false,
            "version": Value::Null,
            "error": error_spec("error.provider.cursorVersionUnreadable", json!({}), "invalid")
        }),
    };
    value_result(value)
}

fn op_configured_path(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let env_value = opt_string_val(input.get("envValue"))?;
    let value = env_value.and_then(|text| {
        let trimmed = ascii_trim_bytes(&text);
        if trimmed.is_empty() {
            None
        } else {
            Some(Value::String(trimmed.to_string()))
        }
    });
    value_result(value.unwrap_or(Value::Null))
}

fn opt_string_val(value: Option<&Value>) -> Result<Option<String>, String> {
    match value {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        _ => Err(invalid()),
    }
}

fn op_assemble_candidates(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let system = string_array_field(input, "system")?;
    let bundled = opt_string_field(input, "bundledExecutable")?;
    let override_order = bool_field(input, "override")?;
    let mut ordered: Vec<Candidate> = Vec::new();
    let push_system = |ordered: &mut Vec<Candidate>| {
        for executable in &system {
            ordered.push(Candidate {
                executable: executable.clone(),
                source: "system".to_string(),
            });
        }
    };
    let push_managed = |ordered: &mut Vec<Candidate>| {
        if let Some(executable) = &bundled
            && !executable.is_empty()
        {
            ordered.push(Candidate {
                executable: executable.clone(),
                source: "managed".to_string(),
            });
        }
    };
    if override_order {
        push_system(&mut ordered);
        push_managed(&mut ordered);
    } else {
        push_managed(&mut ordered);
        push_system(&mut ordered);
    }
    let mut seen: HashSet<String> = HashSet::new();
    let mut values = Vec::new();
    for candidate in ordered {
        if seen.insert(candidate.executable.clone()) {
            values.push(candidate.to_value());
        }
    }
    value_result(Value::Array(values))
}

fn op_command_name(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    value_result(Value::String(command_name(text_field(input, "provider")?)))
}

fn op_dedupe_strings(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let values = string_array_field(input, "values")?;
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for value in values {
        if seen.insert(value.clone()) {
            out.push(Value::String(value));
        }
    }
    value_result(Value::Array(out))
}

fn windows_path_key(value: &str) -> String {
    let trimmed = ascii_trim_bytes(value);
    trimmed.trim_end_matches('\\').to_lowercase()
}

fn windows_path_value(environment: &Value) -> String {
    if let Some(map) = environment.as_object() {
        for (key, value) in map {
            if key.to_uppercase() == "PATH" {
                return value.as_str().unwrap_or("").to_string();
            }
        }
    }
    String::new()
}

fn merge_windows_path(current: &str, folders: &[String]) -> Value {
    let mut known: Vec<String> = current.split(';').map(windows_path_key).collect();
    let mut added: Vec<&str> = Vec::new();
    for folder in folders {
        let key = windows_path_key(folder);
        if key.is_empty() || known.contains(&key) {
            continue;
        }
        known.push(key);
        added.push(folder.as_str());
    }
    if added.is_empty() {
        return Value::Null;
    }
    let mut parts: Vec<&str> = vec![current];
    parts.extend(added);
    let joined = parts
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(";");
    Value::String(joined)
}

fn op_windows_path_with_registry(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let environment = input.get("environment").ok_or_else(invalid)?;
    let folders = string_array_field(input, "registryFolders")?;
    let current = windows_path_value(environment);
    value_result(merge_windows_path(&current, &folders))
}

fn op_with_windows_path(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let environment = input.get("environment").ok_or_else(invalid)?;
    let path = text_field(input, "path")?;
    let mut out = Map::new();
    if let Some(map) = environment.as_object() {
        for (key, value) in map {
            if key.to_uppercase() != "PATH" {
                out.insert(key.clone(), value.clone());
            }
        }
    }
    out.insert("Path".to_string(), Value::String(path.to_string()));
    value_result(Value::Object(out))
}

fn op_windows_where_key(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let command = text_field(input, "command")?;
    let path = opt_string_val(input.get("path"))?;
    let environment = input.get("environment").ok_or_else(invalid)?;
    let cwd = text_field(input, "cwd")?;
    let search_path = path.unwrap_or_else(|| windows_path_value(environment));
    let pathext = env_entry(environment, "PATHEXT").unwrap_or("");
    let key = ["where", command, search_path.as_str(), pathext, cwd].join("\u{0000}");
    value_result(Value::String(key))
}

fn op_windows_lookup_fresh(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let settled = match input.get("settledAt") {
        None | Some(Value::Null) => None,
        Some(value) => Some(value.as_f64().ok_or_else(invalid)?),
    };
    let found = bool_field_or(input, "found", false);
    let now = input.get("now").and_then(Value::as_f64).ok_or_else(invalid)?;
    let fresh = match settled {
        None => true,
        Some(at) => {
            let limit = if found { 600_000.0 } else { 60_000.0 };
            now - at < limit
        }
    };
    value_result(Value::Bool(fresh))
}

fn op_windows_lookup_not_found(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let is_record = bool_field_or(input, "isRecord", false);
    let code = input.get("code").cloned().unwrap_or(Value::Null);
    let not_found = is_record && code.as_f64() == Some(1.0);
    value_result(Value::Bool(not_found))
}

fn windows_system_tool(system_root: Option<&str>, name: &str) -> String {
    let root = system_root.unwrap_or("C:\\Windows");
    join_many(root, &["System32", name], "\\")
}

fn op_windows_system_tool(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let root = opt_string_value(input.get("systemRoot"))?;
    let name = text_field(input, "name")?;
    value_result(Value::String(windows_system_tool(root.as_deref(), name)))
}

const WINDOWS_PATH_KEYS: &[&str] = &[
    "HKCU\\Environment",
    "HKLM\\SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Environment",
];

fn op_windows_registry_query_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let root = opt_string_value(input.get("systemRoot"))?;
    let reg = windows_system_tool(root.as_deref(), "reg.exe");
    let keys: Vec<Value> = WINDOWS_PATH_KEYS.iter().map(|key| Value::String((*key).to_string())).collect();
    value_result(json!({ "reg": reg, "keys": keys, "timeoutMs": 5_000 }))
}

fn expand_env_references(text: &str, environment: &Value) -> Result<String, String> {
    let re = Regex::new("%([^%]+)%").map_err(|_| invalid())?;
    let mut out = String::new();
    let mut last = 0usize;
    for caps in re.captures_iter(text) {
        let Some(whole) = caps.get(0) else {
            continue;
        };
        let Some(name) = caps.get(1) else {
            continue;
        };
        out.push_str(&text[last..whole.start()]);
        let replacement = env_entry(environment, name.as_str())
            .map(str::to_string)
            .unwrap_or_else(|| whole.as_str().to_string());
        out.push_str(&replacement);
        last = whole.end();
    }
    out.push_str(&text[last..]);
    Ok(out)
}

fn op_parse_windows_registry_paths(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let values = string_array_field(input, "values")?;
    let environment = input.get("environment").ok_or_else(invalid)?;
    let re = Regex::new(r"(?mi)^\s*Path\s+REG_(?:EXPAND_)?SZ\s+(.*)$").map_err(|_| invalid())?;
    let mut out = Vec::new();
    for value in values {
        let captured = re
            .captures(&value)
            .and_then(|caps| caps.get(1))
            .map_or(String::new(), |matched| matched.as_str().to_string());
        for folder in captured.split(';') {
            let trimmed = js_trim_str(folder);
            let expanded = expand_env_references(trimmed, environment)?;
            if !expanded.is_empty() {
                out.push(Value::String(expanded));
            }
        }
    }
    value_result(Value::Array(out))
}

fn op_registry_path_fresh(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let settled = match input.get("settledAt") {
        None | Some(Value::Null) => None,
        Some(value) => Some(value.as_f64().ok_or_else(invalid)?),
    };
    let now = input.get("now").and_then(Value::as_f64).ok_or_else(invalid)?;
    let fresh = match settled {
        None => true,
        Some(at) => now - at < 300_000.0,
    };
    value_result(Value::Bool(fresh))
}

fn windows_extensions(pathext: Option<&str>) -> Vec<String> {
    let raw = match pathext {
        Some(value) if !ascii_trim_bytes(value).is_empty() => value,
        _ => ".COM;.EXE;.BAT;.CMD",
    };
    raw.split(';')
        .map(|entry| ascii_trim_bytes(entry).to_ascii_lowercase())
        .filter(|entry| !entry.is_empty())
        .collect()
}

fn op_windows_path_extensions(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let pathext = opt_string_value(input.get("pathext"))?;
    let extensions = windows_extensions(pathext.as_deref());
    value_result(Value::Array(extensions.into_iter().map(Value::String).collect()))
}

fn windows_runnable(path: &str, pathext: Option<&str>) -> bool {
    let extensions = windows_extensions(pathext);
    let last_sep = path.rfind(['\\', '/']).map_or(-1i64, |index| index as i64);
    match path.rfind('.') {
        Some(dot) if (dot as i64) > last_sep => {
            let suffix = path[dot..].to_ascii_lowercase();
            extensions.iter().any(|extension| extension == &suffix)
        }
        _ => false,
    }
}

fn op_is_windows_runnable(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let path = text_field(input, "path")?;
    let pathext = opt_string_value(input.get("pathext"))?;
    value_result(Value::Bool(windows_runnable(path, pathext.as_deref())))
}

fn split_crlf_lines(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut start = 0usize;
    for index in 0..bytes.len() {
        if bytes[index] == b'\n' {
            let end = if index > start && bytes[index - 1] == b'\r' {
                index - 1
            } else {
                index
            };
            out.push(&text[start..end]);
            start = index + 1;
        }
    }
    out.push(&text[start..]);
    out
}

fn op_windows_where_candidates(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let stdout = text_field(input, "stdout")?;
    let pathext = opt_string_value(input.get("pathext"))?;
    let mut out = Vec::new();
    for line in split_crlf_lines(stdout) {
        let trimmed = js_trim_str(line);
        if windows_runnable(trimmed, pathext.as_deref()) {
            out.push(Value::String(trimmed.to_string()));
        }
    }
    value_result(Value::Array(out))
}

fn env_trimmed(environment: &Value, key: &str) -> Option<String> {
    env_entry(environment, key)
        .map(|value| js_trim_str(value).to_string())
        .filter(|value| !value.is_empty())
}

fn op_windows_fallback_paths(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let command = command_name(text_field(input, "provider")?);
    let home = text_field(input, "home")?;
    let environment = input.get("environment").ok_or_else(invalid)?;
    let app_data = env_trimmed(environment, "APPDATA");
    let local_app_data = env_trimmed(environment, "LOCALAPPDATA");
    let hermes_root = env_trimmed(environment, "HERMES_HOME");
    let mut paths: Vec<String> = Vec::new();
    if command == "codex"
        && let Some(local) = &local_app_data
    {
        paths.push(join_many(local, &["Programs", "OpenAI", "Codex", "bin", "codex.exe"], "\\"));
    }
    if command == "claude"
        && let Some(local) = &local_app_data
    {
        paths.push(join_many(local, &["Microsoft", "WinGet", "Links", "claude.exe"], "\\"));
    }
    if command == "cursor-agent"
        && let Some(local) = &local_app_data
    {
        paths.push(join_many(local, &["cursor-agent", "cursor-agent.cmd"], "\\"));
    }
    if command == "grok" {
        paths.push(join_many(home, &[".grok", "bin", "grok.exe"], "\\"));
        if let Some(local) = &local_app_data {
            paths.push(join_many(local, &["Microsoft", "WinGet", "Links", "grok.exe"], "\\"));
        }
    }
    if command == "opencode" {
        paths.push(join_many(home, &[".opencode", "bin", "opencode.exe"], "\\"));
        if let Some(local) = &local_app_data {
            paths.push(join_many(local, &["Microsoft", "WinGet", "Links", "opencode.exe"], "\\"));
        }
    }
    if command == "kimi" {
        paths.push(join_many(home, &[".kimi-code", "bin", "kimi.exe"], "\\"));
    }
    if command == "hermes" {
        let mut roots: Vec<String> = Vec::new();
        if let Some(root) = hermes_root.clone().filter(|text| !text.is_empty()) {
            roots.push(root);
        }
        if let Some(local) = &local_app_data {
            roots.push(join_many(local, &["hermes"], "\\"));
        }
        for root in &roots {
            paths.push(join_many(root, &["bin", "hermes.exe"], "\\"));
            paths.push(join_many(root, &["bin", "hermes.cmd"], "\\"));
        }
    }
    if let Some(app) = &app_data {
        paths.push(join_many(app, &["npm", &format!("{command}.cmd")], "\\"));
    }
    paths.push(join_many(home, &[".local", "bin", &format!("{command}.exe")], "\\"));
    paths.push(join_many(home, &[".bun", "bin", &format!("{command}.exe")], "\\"));
    paths.push(join_many(home, &[".bun", "bin", &format!("{command}.cmd")], "\\"));
    if let Some(local) = &local_app_data {
        paths.push(join_many(local, &["pnpm", &format!("{command}.exe")], "\\"));
        paths.push(join_many(local, &["pnpm", &format!("{command}.cmd")], "\\"));
    }
    value_result(Value::Array(paths.into_iter().map(Value::String).collect()))
}

fn op_posix_fallback_paths(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let command = command_name(text_field(input, "provider")?);
    let home = text_field(input, "home")?;
    let darwin = bool_field(input, "darwin")?;
    let mut paths: Vec<String> = vec![join_many(home, &[".local", "bin", &command], "/")];
    if command == "claude" {
        paths.push(join_many(home, &[".claude", "local", "claude"], "/"));
    }
    if command == "opencode" {
        paths.push(join_many(home, &[".opencode", "bin", "opencode"], "/"));
    }
    if command == "grok" {
        paths.push(join_many(home, &[".grok", "bin", "grok"], "/"));
    }
    if command == "kimi" {
        paths.push(join_many(home, &[".kimi-code", "bin", "kimi"], "/"));
    }
    paths.push(join_many(home, &[".npm-global", "bin", &command], "/"));
    paths.push(join_many(home, &[".volta", "bin", &command], "/"));
    paths.push(join_many(home, &[".bun", "bin", &command], "/"));
    if darwin {
        paths.push(join_many(home, &["Library", "pnpm", &command], "/"));
    } else {
        paths.push(join_many(home, &[".local", "share", "pnpm", &command], "/"));
    }
    paths.push(format!("/opt/homebrew/bin/{command}"));
    paths.push(format!("/usr/local/bin/{command}"));
    paths.push(format!("/usr/bin/{command}"));
    value_result(Value::Array(paths.into_iter().map(Value::String).collect()))
}

fn op_login_shell(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let platform = text_field(input, "platform")?;
    let preferred = opt_string_value(input.get("preferred"))?.filter(|text| !text.is_empty());
    let absolute = bool_field(input, "preferredAbsolute")?;
    let basename = opt_string_value(input.get("preferredBasename"))?;
    let mac_shells = ["bash", "fish", "ksh", "sh", "zsh"];
    let shell_args = |command: &str| -> Vec<String> {
        if command.ends_with("/sh") {
            vec!["-lc".to_string()]
        } else {
            vec!["-lic".to_string()]
        }
    };
    let (command, args): (String, Vec<String>) = if platform != "linux" {
        let valid = absolute
            && matches!(&preferred, Some(text) if !text.is_empty())
            && matches!(&basename, Some(base) if mac_shells.contains(&base.as_str()));
        match preferred {
            Some(text) if valid => {
                let args = shell_args(&text);
                (text, args)
            }
            _ => ("/bin/zsh".to_string(), vec!["-lic".to_string()]),
        }
    } else {
        match preferred {
            Some(text) => {
                let args = shell_args(&text);
                (text, args)
            }
            None => ("/bin/sh".to_string(), vec!["-lc".to_string()]),
        }
    };
    value_result(json!({
        "command": command,
        "args": args.into_iter().map(Value::String).collect::<Vec<_>>()
    }))
}

fn last_line_after_newline(text: &str) -> &str {
    match text.rfind('\n') {
        Some(index) => &text[index + 1..],
        None => text,
    }
}

fn op_login_search_folders(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let stdout = text_field(input, "stdout")?;
    let delimiter = text_field(input, "delimiter")?;
    let path_env = text_field(input, "pathEnv")?;
    if delimiter.is_empty() {
        return Err(invalid());
    }
    let shell_path = js_trim_str(last_line_after_newline(stdout));
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = Vec::new();
    for part in shell_path.split(delimiter).chain(path_env.split(delimiter)) {
        if part.is_empty() {
            continue;
        }
        if seen.insert(part.to_string()) {
            out.push(Value::String(part.to_string()));
        }
    }
    value_result(Value::Array(out))
}

fn op_login_path_fresh(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let read_at = input.get("readAt").and_then(Value::as_f64).ok_or_else(invalid)?;
    let now = input.get("now").and_then(Value::as_f64).ok_or_else(invalid)?;
    value_result(Value::Bool(now - read_at < 60_000.0))
}

fn op_agent_launch_path(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let platform = text_field(input, "platform")?;
    if platform == "win32" {
        return value_result(Value::Null);
    }
    let folders = string_array_field(input, "folders")?;
    let delimiter = text_field(input, "delimiter")?;
    if folders.is_empty() {
        return value_result(Value::Null);
    }
    value_result(Value::String(folders.join(delimiter)))
}

fn op_cli_launch_path(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let platform = text_field(input, "platform")?;
    if platform == "win32" {
        return value_result(Value::Null);
    }
    let agent_path = opt_string_value(input.get("agentPath"))?;
    let own = text_field(input, "own")?;
    let source = opt_string_value(input.get("source"))?;
    let delimiter = text_field(input, "delimiter")?;
    if delimiter.is_empty() {
        return Err(invalid());
    }
    let mut folders: Vec<String> = match agent_path {
        Some(path) => path.split(delimiter).map(str::to_string).collect(),
        None => Vec::new(),
    };
    if source.as_deref() == Some("system") && !folders.iter().any(|folder| folder == own) {
        folders.push(own.to_string());
    }
    if folders.is_empty() {
        value_result(Value::Null)
    } else {
        value_result(Value::String(folders.join(delimiter)))
    }
}

fn batch_argument_value(argument: &str) -> String {
    let bytes = argument.as_bytes();
    let simple = !bytes.is_empty()
        && bytes.iter().all(|byte| {
            byte.is_ascii_alphanumeric()
                || matches!(byte, b'_' | b'-' | b'.' | b',' | b'/' | b':' | b'=' | b'@' | b'+' | b'\\')
        });
    if simple {
        return argument.to_string();
    }
    let mut quoted = String::from("\"");
    let mut backslashes = 0usize;
    for letter in argument.chars() {
        if letter == '\\' {
            backslashes += 1;
        } else {
            if letter == '"' {
                for _ in 0..backslashes {
                    quoted.push('\\');
                }
                quoted.push('"');
            }
            backslashes = 0;
        }
        if letter == '%' {
            quoted.push_str("%%cd:~,%");
        } else {
            quoted.push(letter);
        }
    }
    for _ in 0..backslashes {
        quoted.push('\\');
    }
    quoted.push('"');
    quoted
}

fn spawn_target_value(executable: &str, argv: &[String], launcher: bool, comspec: &str) -> Value {
    let (command, args, verbatim): (String, Vec<String>, bool) = if !launcher {
        (executable.to_string(), argv.to_vec(), false)
    } else {
        let mut command_line = format!("\"{}\"", executable.replace('%', "%%"));
        for arg in argv {
            command_line.push(' ');
            command_line.push_str(&batch_argument_value(arg));
        }
        (
            comspec.to_string(),
            vec![
                "/d".to_string(),
                "/s".to_string(),
                "/c".to_string(),
                format!("\"{command_line}\""),
            ],
            true,
        )
    };
    let mut out = Map::new();
    out.insert("command".to_string(), Value::String(command));
    out.insert(
        "args".to_string(),
        Value::Array(args.into_iter().map(Value::String).collect()),
    );
    out.insert("windowsVerbatimArguments".to_string(), Value::Bool(verbatim));
    Value::Object(out)
}

fn op_spawn_target(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let executable = text_field(input, "executable")?;
    let argv = string_array_field(input, "argv")?;
    let platform = text_field(input, "platform")?;
    let comspec_raw = opt_string_value(input.get("comspec"))?.unwrap_or_default();
    let trimmed = js_trim_str(&comspec_raw);
    let comspec = if trimmed.is_empty() {
        "cmd.exe".to_string()
    } else {
        trimmed.to_string()
    };
    let launcher = is_windows_launcher_script(executable, platform);
    value_result(spawn_target_value(executable, &argv, launcher, &comspec))
}

fn op_windows_launcher_script_target(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let platform = text_field(input, "platform")?;
    let script = text_field(input, "script")?;
    if !is_windows_launcher_script(script, platform) {
        return value_result(Value::Null);
    }
    let comspec_raw = opt_string_value(input.get("comspec"))?.unwrap_or_default();
    let trimmed = js_trim_str(&comspec_raw);
    let command = if trimmed.is_empty() {
        "cmd.exe".to_string()
    } else {
        trimmed.to_string()
    };
    let script = script.replace('%', "%%");
    let args = string_array_field(input, "args")?;
    let joined = args.join(" ");
    let mut out = Map::new();
    out.insert("command".to_string(), Value::String(command));
    out.insert(
        "args".to_string(),
        Value::Array(vec![
            Value::String("/d".to_string()),
            Value::String("/s".to_string()),
            Value::String("/c".to_string()),
            Value::String(format!("\"\"{script}\" {joined}\"")),
        ]),
    );
    out.insert("windowsVerbatimArguments".to_string(), Value::Bool(true));
    value_result(Value::Object(out))
}

fn op_version_read_spec(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let provider = text_field(input, "provider")?;
    let candidate = text_field(input, "candidate")?;
    let slow = SLOW_VERSION_READS
        .lock()
        .map_err(|_| "internal".to_string())?
        .contains(candidate);
    let first = if provider == "antigravity" { 90_000u64 } else { 10_000u64 };
    let timeout_ms = if slow { 120_000u64 } else { first };
    let env = match provider {
        "copilot" => json!({ "COPILOT_AUTO_UPDATE": "false" }),
        "antigravity" => json!({ "AGY_CLI_DISABLE_AUTO_UPDATE": "true" }),
        _ => json!({}),
    };
    value_result(json!({ "timeoutMs": timeout_ms, "env": env }))
}

fn op_version_read_kept(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let key = opt_string_value(input.get("key"))?;
    let now = input.get("now").and_then(Value::as_f64).unwrap_or(0.0);
    let Some(key) = key else {
        return value_result(Value::Null);
    };
    let reads = KEPT_VERSION_READS.lock().map_err(|_| "internal".to_string())?;
    let value = match reads.get(&key) {
        Some((stdout, read_at)) if now - *read_at < 600_000.0 => Value::String(stdout.clone()),
        _ => Value::Null,
    };
    value_result(value)
}

fn op_version_read_put(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let key = text_field(input, "key")?.to_string();
    let stdout = text_field(input, "stdout")?.to_string();
    let now = input.get("now").and_then(Value::as_f64).unwrap_or(0.0);
    let mut reads = KEPT_VERSION_READS.lock().map_err(|_| "internal".to_string())?;
    reads.retain(|_, (_, read_at)| now - *read_at < 600_000.0);
    reads.insert(key, (stdout, now));
    value_result(Value::Null)
}

fn op_clear_version_reads(request: &Value) -> Result<Value, String> {
    let _ = object(request)?;
    if let Ok(mut reads) = KEPT_VERSION_READS.lock() {
        reads.clear();
    }
    value_result(Value::Null)
}

fn op_version_read_failure_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let provider = text_field(input, "provider")?;
    let candidate = text_field(input, "candidate")?;
    let killed = bool_field_or(input, "killed", false);
    if !killed {
        return value_result(Value::Null);
    }
    let mut slow = SLOW_VERSION_READS.lock().map_err(|_| "internal".to_string())?;
    if slow.contains(candidate) {
        slow.remove(candidate);
    } else {
        slow.insert(candidate.to_string());
    }
    let spec = find_spec(provider)?;
    value_result(timeout_error_spec(spec))
}

fn op_probe_failure(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let spec = find_spec(text_field(input, "provider")?)?;
    let timed_out = bool_field_or(input, "timedOut", false);
    let value = if timed_out {
        error_spec(
            "error.provider.cliTimedOutRefresh",
            json!({ "provider": spec.display }),
            "timeout",
        )
    } else {
        error_spec(
            "error.provider.noCodeSignIn",
            json!({ "provider": spec.display }),
            "invalid",
        )
    };
    value_result(value)
}

fn classify_cause_fields(
    input: &Map<String, Value>,
    is_windows: bool,
) -> Result<(bool, bool, Value), String> {
    let is_codex = bool_field_or(input, "isCodexCliError", false);
    let is_record = bool_field_or(input, "isRecord", false);
    let code_kind = text_field(input, "codeKind")?;
    let code_value = input.get("codeValue").cloned().unwrap_or(Value::Null);
    let syscall = opt_string_value(input.get("syscall"))?;
    let signal = opt_string_value(input.get("signal"))?;
    let timeout = is_codex && code_kind == "string" && code_value.as_str() == Some("timeout");
    let windows_blocked = is_windows
        && is_record
        && code_kind == "string"
        && code_value.as_str() == Some("UNKNOWN")
        && syscall.as_deref().is_some_and(|text| text.starts_with("spawn"));
    let failure = if !is_record && !is_codex {
        json!({ "code": Value::Null })
    } else {
        let code = if is_codex {
            code_value.clone()
        } else if code_kind == "string" || code_kind == "number" {
            code_value.clone()
        } else {
            Value::Null
        };
        let mut map = Map::new();
        map.insert("code".to_string(), code);
        if !is_codex
            && let Some(signal) = signal
        {
            map.insert("signal".to_string(), Value::String(signal));
        }
        Value::Object(map)
    };
    Ok((timeout, windows_blocked, failure))
}

fn contains_kimi_word(text: &str) -> bool {
    let bytes = text.as_bytes();
    let needle = b"kimi";
    if bytes.len() < needle.len() {
        return false;
    }
    for index in 0..=bytes.len() - needle.len() {
        if bytes[index..index + needle.len()].eq_ignore_ascii_case(needle)
            && (index == 0 || !is_word_byte(bytes[index - 1]))
            && (index + needle.len() == bytes.len() || !is_word_byte(bytes[index + needle.len()]))
        {
            return true;
        }
    }
    false
}

fn has_json_flag(text: &str) -> bool {
    let mut search_from = 0usize;
    while let Some(offset) = text[search_from..].find("--json") {
        let position = search_from + offset;
        let after = position + "--json".len();
        if after == text.len() {
            return true;
        }
        if let Some(ch) = text[after..].chars().next()
            && (is_js_space(ch) || ch == ',' || ch == '=')
        {
            return true;
        }
        search_from = position + 1;
    }
    false
}

fn has_region_flag(text: &str) -> bool {
    let mut search_from = 0usize;
    while let Some(offset) = text[search_from..].find("--region") {
        let position = search_from + offset;
        let after = position + "--region".len();
        if after == text.len() {
            return true;
        }
        if let Some(ch) = text[after..].chars().next()
            && !(ch.is_ascii_alphanumeric() || ch == '_')
        {
            return true;
        }
        search_from = position + 1;
    }
    false
}

fn op_kimi_login_args(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let help = text_field(input, "help")?;
    let code = bool_field(input, "code")?;
    let region = text_field(input, "region")?;
    let mut args: Option<Vec<String>> = None;
    if contains_kimi_word(help) {
        if has_json_flag(help) {
            args = Some(if code {
                vec!["login".to_string(), "--json".to_string()]
            } else {
                vec!["login".to_string()]
            });
        } else if has_region_flag(help) && help.contains("device-code") {
            args = Some(vec!["login".to_string(), "--region".to_string(), region.to_string()]);
        }
    }
    let mut error = Value::Null;
    if args.is_none() {
        if !code {
            args = Some(vec!["login".to_string()]);
        } else {
            error = error_spec(
                "error.provider.noCodeSignIn",
                json!({ "provider": "Kimi" }),
                "invalid",
            );
        }
    }
    let args_value = match args {
        Some(items) => Value::Array(items.into_iter().map(Value::String).collect()),
        None => Value::Null,
    };
    value_result(json!({ "args": args_value, "error": error }))
}

fn shell_script_matches(bytes: &[u8]) -> bool {
    if !bytes.starts_with(b"#!") {
        return false;
    }
    let mut pos = 2usize;
    while pos < bytes.len() && is_space_byte(bytes[pos]) {
        pos += 1;
    }
    let mut token_end = pos;
    while token_end < bytes.len() && !is_space_byte(bytes[token_end]) {
        token_end += 1;
    }
    let prefixes: [&[u8]; 4] = [b"ba", b"da", b"z", b""];
    for slash in pos..token_end {
        if bytes[slash] != b'/' {
            continue;
        }
        let rest = slash + 1;
        let mut candidates = vec![rest];
        if bytes[rest..].starts_with(b"env") {
            let after_env = rest + 3;
            if after_env < bytes.len() && is_space_byte(bytes[after_env]) {
                candidates.push(skip_spaces_bytes(bytes, after_env));
            }
        }
        for candidate in candidates {
            for prefix in prefixes {
                if bytes[candidate..].starts_with(prefix)
                    && bytes[candidate + prefix.len()..].starts_with(b"sh")
                    && boundary_after(bytes, candidate + prefix.len() + 2)
                {
                    return true;
                }
            }
        }
    }
    false
}

fn exec_line_target(line: &[u8]) -> Option<String> {
    let mut pos = 0usize;
    while pos < line.len() && is_space_byte(line[pos]) {
        pos += 1;
    }
    if !line[pos..].starts_with(b"exec") {
        return None;
    }
    pos += 4;
    if pos >= line.len() || !is_space_byte(line[pos]) {
        return None;
    }
    pos = skip_spaces_bytes(line, pos);
    if line[pos..].starts_with(b"-a") && pos + 2 < line.len() && is_space_byte(line[pos + 2]) {
        let arg_start = skip_spaces_bytes(line, pos + 2);
        let mut arg_end: Option<usize> = None;
        if matches!(line.get(arg_start), Some(b'"') | Some(b'\'')) {
            let quote = line[arg_start];
            let mut cursor = arg_start + 1;
            while cursor < line.len() && line[cursor] != quote {
                cursor += 1;
            }
            if cursor < line.len() && cursor + 1 < line.len() && is_space_byte(line[cursor + 1]) {
                arg_end = Some(cursor + 1);
            }
        }
        if arg_end.is_none() {
            let mut cursor = arg_start;
            while cursor < line.len() && !is_space_byte(line[cursor]) {
                cursor += 1;
            }
            if cursor > arg_start {
                arg_end = Some(cursor);
            }
        }
        let arg_end = arg_end?;
        if arg_end >= line.len() || !is_space_byte(line[arg_end]) {
            return None;
        }
        pos = skip_spaces_bytes(line, arg_end);
    }
    let quote: Option<u8> = match line.get(pos) {
        Some(b'"') => Some(b'"'),
        Some(b'\'') => Some(b'\''),
        _ => None,
    };
    if quote.is_some() {
        pos += 1;
    }
    if line.get(pos) != Some(&b'/') {
        return None;
    }
    let target_start = pos;
    while pos < line.len() && line[pos] != b'"' && line[pos] != b'\'' && !is_space_byte(line[pos]) {
        pos += 1;
    }
    let target_end = pos;
    if let Some(quote_byte) = quote {
        if line.get(pos) != Some(&quote_byte) {
            return None;
        }
        pos += 1;
    }
    if pos < line.len() && !is_space_byte(line[pos]) {
        return None;
    }
    Some(String::from_utf8_lossy(&line[target_start..target_end]).into_owned())
}

fn exec_wrapper_target(script: &str) -> Option<String> {
    let bytes = script.as_bytes();
    if !shell_script_matches(bytes) {
        return None;
    }
    let mut pieces: Vec<&str> = script.split('\n').collect();
    let keep = pieces.len().saturating_sub(1);
    for piece in &mut pieces[..keep] {
        if let Some(stripped) = piece.strip_suffix('\r') {
            *piece = stripped;
        }
    }
    let mut targets: Vec<String> = Vec::new();
    for line in pieces {
        if let Some(target) = exec_line_target(line.as_bytes()) {
            targets.push(target);
        }
    }
    if targets.len() != 1 {
        return None;
    }
    let target = targets.into_iter().next()?;
    let base = target.rsplit('/').next().unwrap_or(&target);
    if base.to_ascii_lowercase().contains("codex") {
        Some(target)
    } else {
        None
    }
}

fn is_path_separator(ch: char) -> bool {
    ch == '/' || ch == '\\'
}

fn npm_shim_entry(head: &str) -> Option<String> {
    let lowered = head.to_lowercase();
    let mut anchor_ends: Vec<usize> = Vec::new();
    for anchor in ["%~dp0", "%dp0", "$basedir"] {
        let mut search_from = 0usize;
        while let Some(offset) = lowered[search_from..].find(anchor) {
            let start = search_from + offset;
            let mut end = start + anchor.len();
            if anchor.starts_with('%') && lowered[end..].starts_with('%') {
                end += 1;
            }
            anchor_ends.push(end);
            search_from = start + 1;
        }
    }
    anchor_ends.sort_unstable();
    for anchor_end in anchor_ends {
        let bytes = lowered.as_bytes();
        let mut capture_start = anchor_end;
        while bytes.get(capture_start).is_some_and(|byte| *byte == b'/' || *byte == b'\\') {
            capture_start += 1;
        }
        if capture_start == anchor_end {
            continue;
        }
        let mut search_from = capture_start;
        while let Some(offset) = lowered[search_from..].find("@openai") {
            let suffix_start = search_from + offset;
            let after_openai = suffix_start + "@openai".len();
            let tail = &lowered[after_openai..];
            let tail_chars: Vec<char> = tail.chars().collect();
            let suffix_matches = tail_chars.len() >= 19
                && is_path_separator(tail_chars[0])
                && tail_chars[1..6] == ['c', 'o', 'd', 'e', 'x']
                && is_path_separator(tail_chars[6])
                && tail_chars[7..10] == ['b', 'i', 'n']
                && is_path_separator(tail_chars[10])
                && tail_chars[11..19] == ['c', 'o', 'd', 'e', 'x', '.', 'j', 's'];
            if !suffix_matches {
                search_from = suffix_start + 1;
                continue;
            }
            let capture_end = suffix_start + 26;
            if capture_end > head.len() {
                search_from = suffix_start + 1;
                continue;
            }
            let capture = &head[capture_start..capture_end];
            if capture.chars().any(|ch| ch == '"' || ch == '%' || ch == '\r' || ch == '\n') {
                search_from = suffix_start + 1;
                continue;
            }
            return Some(capture.to_string());
        }
    }
    None
}

fn scoop_shim_path(text: &str) -> Option<String> {
    let is_space = is_js_space;
    for line in text.split('\n') {
        let chars: Vec<char> = line.chars().collect();
        let mut index = 0usize;
        while chars.get(index).is_some_and(|ch| is_space(*ch)) {
            index += 1;
        }
        if chars.get(index..index + 4) != Some(&['p', 'a', 't', 'h']) {
            continue;
        }
        index += 4;
        while chars.get(index).is_some_and(|ch| is_space(*ch)) {
            index += 1;
        }
        if chars.get(index) != Some(&'=') {
            continue;
        }
        index += 1;
        while chars.get(index).is_some_and(|ch| is_space(*ch)) {
            index += 1;
        }
        if chars.get(index) == Some(&'"') {
            index += 1;
        }
        let capture_start = index;
        while chars.get(index).is_some_and(|ch| *ch != '"' && *ch != '\r') {
            index += 1;
        }
        if index == capture_start {
            continue;
        }
        let capture: String = chars[capture_start..index].iter().collect();
        if chars.get(index) == Some(&'"') {
            index += 1;
        }
        if chars[index..].iter().all(|ch| is_space(*ch)) {
            return Some(capture);
        }
    }
    None
}

fn bun_shim_entry(text: &str) -> bool {
    let mut search_from = 0usize;
    while let Some(offset) = text[search_from..].find("@openai") {
        let start = search_from + offset;
        let tail: Vec<char> = text[start + "@openai".len()..].chars().collect();
        if tail.len() >= 19
            && is_path_separator(tail[0])
            && tail[1..6] == ['c', 'o', 'd', 'e', 'x']
            && is_path_separator(tail[6])
            && tail[7..10] == ['b', 'i', 'n']
            && is_path_separator(tail[10])
            && tail[11..19] == ['c', 'o', 'd', 'e', 'x', '.', 'j', 's']
        {
            return true;
        }
        search_from = start + 1;
    }
    false
}

fn op_npm_package_folders(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let root = text_field(input, "root")?;
    let name = text_field(input, "name")?;
    let windows = bool_field(input, "windows")?;
    let folders = npm_package_folders(root, name, windows);
    value_result(Value::Array(folders.into_iter().map(Value::String).collect()))
}

fn op_npm_codex_target(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let base = text_field(input, "base")?;
    let parent = text_field(input, "parent")?;
    let platform_key = text_field(input, "platformKey")?;
    if base != "codex" || parent != "@openai" {
        return value_result(Value::Null);
    }
    let target = match platform_key {
        "linux-x64" => "x86_64-unknown-linux-musl",
        "linux-arm64" => "aarch64-unknown-linux-musl",
        "darwin-x64" => "x86_64-apple-darwin",
        "darwin-arm64" => "aarch64-apple-darwin",
        "win32-x64" => "x86_64-pc-windows-msvc",
        "win32-arm64" => "aarch64-pc-windows-msvc",
        _ => "",
    };
    if target.is_empty() {
        value_result(Value::Null)
    } else {
        value_result(Value::String(target.to_string()))
    }
}

fn op_npm_codex_program_path(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let vendor_root = text_field(input, "vendorRoot")?;
    let target = text_field(input, "target")?;
    let windows = bool_field(input, "windows")?;
    let exists = bool_field_or(input, "exists", false);
    let separator = if windows { "\\" } else { "/" };
    let program_name = if windows { "codex.exe" } else { "codex" };
    let value = if exists {
        Value::String(join_many(vendor_root, &[target, "bin", program_name], separator))
    } else {
        Value::Null
    };
    value_result(value)
}

fn op_exec_wrapper_target(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let script = text_field(input, "script")?;
    let value = exec_wrapper_target(script).map_or(Value::Null, Value::String);
    value_result(value)
}

fn op_launcher_target_kind(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let base = text_field(input, "base")?;
    let windows = bool_field(input, "windows")?;
    let lowered = base.to_lowercase();
    let launcher_name = ["volta-shim", "mise", "aqua-proxy"]
        .iter()
        .any(|candidate| lowered == *candidate || lowered == format!("{candidate}.exe"));
    let kind = if launcher_name {
        "null"
    } else if base == "codex.js" {
        "npm"
    } else if windows {
        "windows"
    } else {
        "posix"
    };
    value_result(Value::String(kind.to_string()))
}

fn op_windows_launcher_branch(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let extension = text_field(input, "extension")?;
    let branch = if extension == ".cmd" || extension == ".ps1" {
        "npmShim"
    } else if extension == ".exe" {
        "exe"
    } else {
        "none"
    };
    value_result(Value::String(branch.to_string()))
}

fn op_windows_npm_shim_target(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let head = text_field(input, "headText")?;
    let dir = text_field(input, "dir")?;
    let windows = bool_field(input, "windows")?;
    let separator = if windows { "\\" } else { "/" };
    let value = match npm_shim_entry(head) {
        Some(entry) => Value::String(join_many(dir, &[entry.as_str()], separator)),
        None => Value::Null,
    };
    value_result(value)
}

fn op_scoop_shim_path(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let text = text_field(input, "text")?;
    value_result(scoop_shim_path(text).map_or(Value::Null, Value::String))
}

fn op_bun_shim_target(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let dir = text_field(input, "dir")?;
    let windows = bool_field(input, "windows")?;
    let text = text_field(input, "text")?;
    let exists = bool_field_or(input, "exists", false);
    if !bun_shim_entry(text) || !exists {
        return value_result(Value::Null);
    }
    let separator = if windows { "\\" } else { "/" };
    let value = join_many(
        dir,
        &["..", "install", "global", "node_modules", "@openai", "codex", "bin", "codex.js"],
        separator,
    );
    value_result(Value::String(value))
}

fn op_launcher_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let platform = text_field(input, "platform")?;
    let host = if platform == "win32" {
        "codex-code-mode-host.exe"
    } else {
        "codex-code-mode-host"
    };
    value_result(json!({ "codeModeHost": host, "hops": 4 }))
}

fn op_bundled_executable(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let provider = text_field(input, "provider")?;
    let platform = text_field(input, "platform")?;
    let architecture = text_field(input, "architecture")?;
    let resources_path = opt_string_value(input.get("resourcesPath"))?;
    let cwd = text_field(input, "cwd")?;
    let host_windows = bool_field(input, "hostWindows")?;
    let target_platform: Option<&str> = match (platform, architecture) {
        ("darwin", "arm64" | "x64") => Some("mac"),
        ("linux", "x64" | "arm64") => Some("linux"),
        ("win32", "x64") => Some("win"),
        _ => None,
    };
    let value = target_platform.map(|target| {
        let executable = if platform == "win32" {
            format!("{provider}.exe")
        } else {
            provider.to_string()
        };
        match resources_path.as_deref() {
            Some(resources) if !resources.is_empty() => {
                let separator = if platform == "win32" { "\\" } else { "/" };
                join_many(
                    resources,
                    &[provider, target, architecture, "bin", &executable],
                    separator,
                )
            }
            _ => {
                let separator = if host_windows { "\\" } else { "/" };
                join_many(
                    cwd,
                    &["build", provider, target, architecture, "bin", &executable],
                    separator,
                )
            }
        }
    });
    value_result(value.map_or(Value::Null, Value::String))
}

fn op_installed_first_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let resolved = object(input.get("resolved").ok_or_else(invalid)?)?;
    let resolved_source = opt_string_value(resolved.get("source"))?.unwrap_or_default();
    let resolved_version = text_field(resolved, "version")?;
    let installed_value = input.get("installed");
    let installed_present = match installed_value {
        None | Some(Value::Null) => false,
        Some(_) => true,
    };
    let (installed_source, installed_version, installed_incomplete) = if installed_present {
        let installed = object(installed_value.ok_or_else(invalid)?)?;
        (
            opt_string_value(installed.get("source"))?,
            opt_string_value(installed.get("version"))?,
            bool_field_or(installed, "incomplete", false),
        )
    } else {
        (None, None, false)
    };
    let prefer_installed = bool_field_or(input, "preferInstalled", false);
    let installed_chosen = bool_field_or(input, "installedChosen", false);
    let decision = installed_decision(
        &resolved_source,
        resolved_version,
        installed_source.as_deref(),
        installed_version.as_deref(),
        installed_incomplete,
        prefer_installed,
        installed_chosen,
    );
    let use_installed = decision.choice == "installed" && installed_present;
    let passed_over = match decision.passed_source.as_deref() {
        Some("managed") | Some("system") => {
            let mut map = Map::new();
            map.insert(
                "source".to_string(),
                Value::String(decision.passed_source.clone().unwrap_or_default()),
            );
            map.insert(
                "version".to_string(),
                Value::String(decision.passed_version.clone().unwrap_or_default()),
            );
            if decision.passed_incomplete {
                map.insert("incomplete".to_string(), Value::Bool(true));
            }
            Value::Object(map)
        }
        _ => Value::Null,
    };
    value_result(json!({ "useInstalled": use_installed, "passedOver": passed_over }))
}

fn op_installed_settle(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let hung = bool_field_or(input, "hung", false);
    let waited_out = bool_field_or(input, "waitedOut", false);
    let action = if hung && waited_out { "markHung" } else { "delete" };
    value_result(Value::String(action.to_string()))
}

fn op_installed_skip(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let now = input.get("now").and_then(Value::as_f64).ok_or_else(invalid)?;
    let hung_at = match input.get("hungAt") {
        None | Some(Value::Null) => None,
        Some(value) => Some(value.as_f64().ok_or_else(invalid)?),
    };
    let skip = hung_at.is_some_and(|at| now - at < 600_000.0);
    value_result(Value::Bool(skip))
}

fn op_optional_installed_plan(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let now = input.get("now").and_then(Value::as_f64).ok_or_else(invalid)?;
    let hung_at = match input.get("hungAt") {
        None | Some(Value::Null) => None,
        Some(value) => Some(value.as_f64().ok_or_else(invalid)?),
    };
    if hung_at.is_some_and(|at| now - at < 600_000.0) {
        return value_result(Value::String("skip".to_string()));
    }
    let running = match input.get("running") {
        None | Some(Value::Null) => None,
        Some(value) => {
            let running_obj = object(value)?;
            let running_hung = match running_obj.get("hungAt") {
                None | Some(Value::Null) => None,
                Some(item) => Some(item.as_f64().ok_or_else(invalid)?),
            };
            let waited_out = bool_field_or(running_obj, "waitedOut", false);
            Some((running_hung, waited_out))
        }
    };
    let action = match running {
        Some((running_hung, waited_out)) if running_hung.is_none() => {
            if waited_out {
                "returnNull"
            } else {
                "awaitOwn"
            }
        }
        _ => "forkNew",
    };
    value_result(Value::String(action.to_string()))
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    match op {
        "cliFlow.compareReleases" => op_compare_releases(&request),
        "cliFlow.isVersion" => op_is_version(&request),
        "cliFlow.olderVersion" => op_older_version(&request),
        "cliFlow.chooseInstalled" => value_result(parse_installed_input(&request)?),
        "cliFlow.versionGate" => op_version_gate(&request),
        "cliFlow.parseVersion" => op_parse_version(&request),
        "cliFlow.parseCursorManifest" => op_parse_cursor_manifest(&request),
        "cliFlow.configuredPath" => op_configured_path(&request),
        "cliFlow.assembleCandidates" => op_assemble_candidates(&request),
        "cliFlow.commandName" => op_command_name(&request),
        "cliFlow.dedupeStrings" => op_dedupe_strings(&request),
        "cliFlow.windowsPathWithRegistry" => op_windows_path_with_registry(&request),
        "cliFlow.withWindowsPath" => op_with_windows_path(&request),
        "cliFlow.windowsWhereKey" => op_windows_where_key(&request),
        "cliFlow.windowsLookupFresh" => op_windows_lookup_fresh(&request),
        "cliFlow.windowsLookupNotFound" => op_windows_lookup_not_found(&request),
        "cliFlow.windowsSystemTool" => op_windows_system_tool(&request),
        "cliFlow.windowsRegistryQueryPlan" => op_windows_registry_query_plan(&request),
        "cliFlow.parseWindowsRegistryPaths" => op_parse_windows_registry_paths(&request),
        "cliFlow.registryPathFresh" => op_registry_path_fresh(&request),
        "cliFlow.windowsPathExtensions" => op_windows_path_extensions(&request),
        "cliFlow.isWindowsRunnable" => op_is_windows_runnable(&request),
        "cliFlow.windowsWhereCandidates" => op_windows_where_candidates(&request),
        "cliFlow.windowsFallbackPaths" => op_windows_fallback_paths(&request),
        "cliFlow.posixFallbackPaths" => op_posix_fallback_paths(&request),
        "cliFlow.loginShell" => op_login_shell(&request),
        "cliFlow.loginSearchFolders" => op_login_search_folders(&request),
        "cliFlow.loginPathFresh" => op_login_path_fresh(&request),
        "cliFlow.agentLaunchPath" => op_agent_launch_path(&request),
        "cliFlow.cliLaunchPath" => op_cli_launch_path(&request),
        "cliFlow.spawnTarget" => op_spawn_target(&request),
        "cliFlow.windowsLauncherScriptTarget" => op_windows_launcher_script_target(&request),
        "cliFlow.versionReadSpec" => op_version_read_spec(&request),
        "cliFlow.versionReadKept" => op_version_read_kept(&request),
        "cliFlow.versionReadPut" => op_version_read_put(&request),
        "cliFlow.clearVersionReads" => op_clear_version_reads(&request),
        "cliFlow.versionReadFailurePlan" => op_version_read_failure_plan(&request),
        "cliFlow.probeFailure" => op_probe_failure(&request),
        "cliFlow.kimiLoginArgs" => op_kimi_login_args(&request),
        "cliFlow.resolveStart" => resolve_start(&request),
        "cliFlow.resolveStep" => resolve_step(&request),
        "cliFlow.launcherPlan" => op_launcher_plan(&request),
        "cliFlow.launcherTargetKind" => op_launcher_target_kind(&request),
        "cliFlow.npmCodexTarget" => op_npm_codex_target(&request),
        "cliFlow.npmPackageFolders" => op_npm_package_folders(&request),
        "cliFlow.npmCodexProgramPath" => op_npm_codex_program_path(&request),
        "cliFlow.execWrapperTarget" => op_exec_wrapper_target(&request),
        "cliFlow.windowsLauncherBranch" => op_windows_launcher_branch(&request),
        "cliFlow.windowsNpmShimTarget" => op_windows_npm_shim_target(&request),
        "cliFlow.scoopShimPath" => op_scoop_shim_path(&request),
        "cliFlow.bunShimTarget" => op_bun_shim_target(&request),
        "cliFlow.installedFirstPlan" => op_installed_first_plan(&request),
        "cliFlow.installedSettle" => op_installed_settle(&request),
        "cliFlow.installedSkip" => op_installed_skip(&request),
        "cliFlow.optionalInstalledPlan" => op_optional_installed_plan(&request),
        "cliFlow.bundledExecutable" => op_bundled_executable(&request),
        _ => Err(invalid()),
    }
}
