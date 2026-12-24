use serde_json::{Map, Value};
use std::ffi::CStr;
use std::ffi::c_char;

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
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

fn js_trim(bytes: &[u8]) -> &[u8] {
    let mut start = 0;
    let mut end = bytes.len();
    while start < end && is_space(bytes[start]) {
        start += 1;
    }
    while end > start && is_space(bytes[end - 1]) {
        end -= 1;
    }
    &bytes[start..end]
}

fn skip_spaces(bytes: &[u8], mut pos: usize) -> usize {
    while pos < bytes.len() && is_space(bytes[pos]) {
        pos += 1;
    }
    pos
}

fn starts_ci(bytes: &[u8], pos: usize, needle: &[u8]) -> bool {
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
    let mut index = 0;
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
    let mut index = 0;
    while index < bytes.len() {
        if starts_ci(bytes, index, b"codex-cli") {
            let after = skip_spaces(bytes, index + 9);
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
    let trimmed = js_trim(output);
    let mut pos = 0usize;
    match kind {
        "opencode" => {
            if starts_ci(trimmed, 0, b"opencode") {
                let after = skip_spaces(trimmed, 8);
                if after > 8 {
                    pos = after;
                }
            }
        }
        "cline" => {
            if starts_ci(trimmed, 0, b"cline") {
                let after = skip_spaces(trimmed, 5);
                if after > 5 {
                    pos = after;
                }
            }
        }
        "kimi" if starts_ci(trimmed, 0, b"kimi") => {
            let mut cursor = 4;
            if trimmed.get(cursor) == Some(&b',') {
                cursor += 1;
            }
            let after_spaces = skip_spaces(trimmed, cursor);
            if after_spaces > cursor && starts_ci(trimmed, after_spaces, b"version") {
                let after_version = skip_spaces(trimmed, after_spaces + 7);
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
    let trimmed = js_trim(text.as_bytes());
    if trimmed.is_empty() {
        return 0.0;
    }
    let text = String::from_utf8_lossy(trimmed);
    let lower = text.to_ascii_lowercase();
    if let Some(hex) = lower.strip_prefix("0x") {
        return i64::from_str_radix(hex, 16).map_or(f64::NAN, |value| value as f64);
    }
    if let Some(binary) = lower.strip_prefix("0b") {
        return i64::from_str_radix(binary, 2).map_or(f64::NAN, |value| value as f64);
    }
    if let Some(octal) = lower.strip_prefix("0o") {
        return i64::from_str_radix(octal, 8).map_or(f64::NAN, |value| value as f64);
    }
    text.parse::<f64>().unwrap_or(f64::NAN)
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
        if !boundary_before(bytes, start) || !starts_ci(bytes, start, prefix) {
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
    let trimmed = js_trim(bytes);
    for start in 0..trimmed.len() {
        if start > 0 && !is_space(trimmed[start - 1]) {
            continue;
        }
        let mut pos = start;
        if trimmed.get(pos) == Some(&b'v') {
            pos += 1;
        }
        let Some((version, end)) = raw_version_at(trimmed, pos) else {
            continue;
        };
        if end == trimmed.len() || is_space(trimmed[end]) {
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
            if cursor > run_start && (cursor == trimmed.len() || is_space(trimmed[cursor])) {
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
    let trimmed = js_trim(output);
    match raw_version_at(trimmed, 0) {
        Some((version, end)) if end == trimmed.len() => Some(version),
        _ => None,
    }
}

fn cursor_build_version(output: &[u8]) -> Option<String> {
    let trimmed = js_trim(output);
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

fn windows_extensions(pathext: Option<&str>) -> Vec<String> {
    let raw = match pathext {
        Some(value) if !js_trim(value.as_bytes()).is_empty() => value,
        _ => ".COM;.EXE;.BAT;.CMD",
    };
    raw.split(';')
        .map(|entry| String::from_utf8_lossy(js_trim(entry.as_bytes())).to_ascii_lowercase())
        .filter(|entry| !entry.is_empty())
        .collect()
}

fn windows_path_key(value: &str) -> String {
    let trimmed = String::from_utf8_lossy(js_trim(value.as_bytes())).into_owned();
    trimmed.trim_end_matches('\\').to_lowercase()
}

fn str_array<'a>(value: &'a Value, key: &str) -> Option<Vec<&'a str>> {
    let items = value.get(key)?.as_array()?;
    let mut out: Vec<&'a str> = Vec::new();
    for item in items {
        out.push(item.as_str()?);
    }
    Some(out)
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
    for byte in bytes {
        if *byte == b'\\' {
            backslashes += 1;
        } else {
            if *byte == b'"' {
                for _ in 0..backslashes {
                    quoted.push('\\');
                }
                quoted.push('"');
            }
            backslashes = 0;
        }
        if *byte == b'%' {
            quoted.push_str("%%cd:~,%");
        } else {
            quoted.push(*byte as char);
        }
    }
    for _ in 0..backslashes {
        quoted.push('\\');
    }
    quoted.push('"');
    quoted
}

fn is_separator(byte: u8, windows: bool) -> bool {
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
    while end > 0 && is_separator(bytes[end - 1], windows) {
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
    while end > 0 && is_separator(bytes[end - 1], windows) {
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
        while index < trimmed_bytes.len() && is_separator(trimmed_bytes[index], true) {
            index += 1;
        }
        while index < trimmed_bytes.len() && !is_separator(trimmed_bytes[index], true) {
            index += 1;
        }
        while index < trimmed_bytes.len() && is_separator(trimmed_bytes[index], true) {
            index += 1;
        }
        while index < trimmed_bytes.len() && !is_separator(trimmed_bytes[index], true) {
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

fn shell_script_matches(bytes: &[u8]) -> bool {
    if !bytes.starts_with(b"#!") {
        return false;
    }
    let mut pos = 2;
    while pos < bytes.len() && is_space(bytes[pos]) {
        pos += 1;
    }
    let mut token_end = pos;
    while token_end < bytes.len() && !is_space(bytes[token_end]) {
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
            if after_env < bytes.len() && is_space(bytes[after_env]) {
                candidates.push(skip_spaces(bytes, after_env));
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
    while pos < line.len() && is_space(line[pos]) {
        pos += 1;
    }
    if !line[pos..].starts_with(b"exec") {
        return None;
    }
    pos += 4;
    if pos >= line.len() || !is_space(line[pos]) {
        return None;
    }
    pos = skip_spaces(line, pos);
    if line[pos..].starts_with(b"-a")
        && pos + 2 < line.len()
        && is_space(line[pos + 2])
    {
        let arg_start = skip_spaces(line, pos + 2);
        let mut arg_end: Option<usize> = None;
        if matches!(line.get(arg_start), Some(b'"') | Some(b'\'')) {
            let quote = line[arg_start];
            let mut cursor = arg_start + 1;
            while cursor < line.len() && line[cursor] != quote {
                cursor += 1;
            }
            if cursor < line.len()
                && cursor + 1 < line.len()
                && is_space(line[cursor + 1])
            {
                arg_end = Some(cursor + 1);
            }
        }
        if arg_end.is_none() {
            let mut cursor = arg_start;
            while cursor < line.len() && !is_space(line[cursor]) {
                cursor += 1;
            }
            if cursor > arg_start {
                arg_end = Some(cursor);
            }
        }
        let arg_end = arg_end?;
        if arg_end >= line.len() || !is_space(line[arg_end]) {
            return None;
        }
        pos = skip_spaces(line, arg_end);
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
    while pos < line.len() && line[pos] != b'"' && line[pos] != b'\'' && !is_space(line[pos]) {
        pos += 1;
    }
    let target_end = pos;
    if let Some(quote_byte) = quote {
        if line.get(pos) != Some(&quote_byte) {
            return None;
        }
        pos += 1;
    }
    if pos < line.len() && !is_space(line[pos]) {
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
    let is_space = |ch: char| matches!(ch, '\t' | '\n' | '\u{000B}' | '\u{000C}' | '\r' | ' ' | '\u{00A0}' | '\u{1680}' | '\u{2000}'..='\u{200A}' | '\u{2028}' | '\u{2029}' | '\u{202F}' | '\u{205F}' | '\u{3000}' | '\u{FEFF}');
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

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn cs_value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn cs_op_is_windows_spawn_block(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let blocked = flag("isWindows")
        && flag("isRecord")
        && record.get("code").and_then(Value::as_str) == Some("UNKNOWN")
        && record
            .get("syscall")
            .and_then(Value::as_str)
            .is_some_and(|text| text.starts_with("spawn"));
    cs_value_result(Value::Bool(blocked))
}

fn cs_op_start_failure(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut out = Map::new();
    if record.get("isRecord") != Some(&Value::Bool(true)) && record.get("isCodexCliError") != Some(&Value::Bool(true)) {
        out.insert("code".to_string(), Value::Null);
        return cs_value_result(Value::Object(out));
    }
    let code_kind = record.get("codeKind").and_then(Value::as_str).unwrap_or("");
    let code: Value = if record.get("isCodexCliError") == Some(&Value::Bool(true))
        || code_kind == "string"
        || code_kind == "number"
    {
        record.get("codeValue").cloned().unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    out.insert("code".to_string(), code);
    if record.get("isCodexCliError") != Some(&Value::Bool(true))
        && let Some(signal) = record.get("signal").and_then(Value::as_str) {
            out.insert("signal".to_string(), Value::String(signal.to_string()));
        }
    cs_value_result(Value::Object(out))
}

fn cs_op_windows_lookup_fresh(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let settled = record.get("settledAt").and_then(Value::as_f64);
    let fresh = match settled {
        None => true,
        Some(at) => {
            let now = record.get("now").and_then(Value::as_f64).unwrap_or(0.0);
            let limit = if record.get("found") == Some(&Value::Bool(true)) {
                record.get("reuseMs").and_then(Value::as_f64).unwrap_or(0.0)
            } else {
                record.get("missReuseMs").and_then(Value::as_f64).unwrap_or(0.0)
            };
            now - at < limit
        }
    };
    cs_value_result(Value::Bool(fresh))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "windowsLookupFresh" => cs_op_windows_lookup_fresh(&request),
        "isWindowsSpawnBlock" => cs_op_is_windows_spawn_block(&request),
        "startFailure" => cs_op_start_failure(&request),
        "parseVersion" => {
            let kind = field_str(&request, "kind").ok_or_else(|| "invalidRequest".to_string())?;
            let output = field_str(&request, "output").ok_or_else(|| "invalidRequest".to_string())?;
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
                _ => return Err("invalidRequest".to_string()),
            };
            let mut result = Map::new();
            result.insert(
                "version".to_string(),
                version.map_or(Value::Null, Value::String),
            );
            Ok(Value::Object(result))
        }
        "minimumVersion" => {
            let version = field_str(&request, "version").ok_or_else(|| "invalidRequest".to_string())?;
            let minimum = request
                .get("minimum")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut parts: Vec<f64> = Vec::new();
            for part in version.split('.') {
                parts.push(js_number(part));
            }
            let mut result_value = true;
            for (index, required) in minimum.iter().enumerate() {
                let required = required.as_f64().ok_or_else(|| "invalidRequest".to_string())?;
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
            let mut result = Map::new();
            result.insert("result".to_string(), Value::Bool(result_value));
            Ok(Value::Object(result))
        }
        "configuredPath" => {
            let env_value = field_opt_str(&request, "envValue").ok_or_else(|| "invalidRequest".to_string())?;
            let value = env_value.and_then(|text| {
                let trimmed = js_trim(text.as_bytes());
                if trimmed.is_empty() {
                    None
                } else {
                    Some(String::from_utf8_lossy(trimmed).into_owned())
                }
            });
            let mut result = Map::new();
            result.insert("value".to_string(), value.map_or(Value::Null, Value::String));
            Ok(Value::Object(result))
        }
        "windowsFallback" => {
            let command = field_str(&request, "command").ok_or_else(|| "invalidRequest".to_string())?;
            let home = field_str(&request, "home").ok_or_else(|| "invalidRequest".to_string())?;
            let app_data = field_opt_str(&request, "appData").ok_or_else(|| "invalidRequest".to_string())?;
            let local_app_data =
                field_opt_str(&request, "localAppData").ok_or_else(|| "invalidRequest".to_string())?;
            let hermes_root =
                field_opt_str(&request, "hermesRoot").ok_or_else(|| "invalidRequest".to_string())?;
            let app_data = app_data.filter(|text| !text.is_empty());
            let local_app_data = local_app_data.filter(|text| !text.is_empty());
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
            let mut result = Map::new();
            result.insert(
                "paths".to_string(),
                Value::Array(paths.into_iter().map(Value::String).collect()),
            );
            Ok(Value::Object(result))
        }
        "posixFallback" => {
            let command = field_str(&request, "command").ok_or_else(|| "invalidRequest".to_string())?;
            let home = field_str(&request, "home").ok_or_else(|| "invalidRequest".to_string())?;
            let darwin = request
                .get("darwin")
                .and_then(Value::as_bool)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut paths: Vec<String> = vec![join_many(home, &[".local", "bin", command], "/")];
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
            paths.push(join_many(home, &[".npm-global", "bin", command], "/"));
            paths.push(join_many(home, &[".volta", "bin", command], "/"));
            paths.push(join_many(home, &[".bun", "bin", command], "/"));
            if darwin {
                paths.push(join_many(home, &["Library", "pnpm", command], "/"));
            } else {
                paths.push(join_many(home, &[".local", "share", "pnpm", command], "/"));
            }
            paths.push(format!("/opt/homebrew/bin/{command}"));
            paths.push(format!("/usr/local/bin/{command}"));
            paths.push(format!("/usr/bin/{command}"));
            let mut result = Map::new();
            result.insert(
                "paths".to_string(),
                Value::Array(paths.into_iter().map(Value::String).collect()),
            );
            Ok(Value::Object(result))
        }
        "batchArgument" => {
            let argument = field_str(&request, "argument").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(batch_argument_value(argument))
        }
        "cursorManifest" => {
            let manifest = field_str(&request, "manifest").ok_or_else(|| "invalidRequest".to_string())?;
            let version = serde_json::from_str::<Value>(manifest)
                .ok()
                .and_then(|parsed| match parsed.get("version") {
                    Some(Value::String(text)) => Some(text.clone()),
                    _ => None,
                })
                .and_then(|text| cursor_build_version(text.as_bytes()));
            let mut result = Map::new();
            result.insert(
                "version".to_string(),
                version.map_or(Value::Null, Value::String),
            );
            Ok(Value::Object(result))
        }
        "windowsExtensions" => {
            let pathext = field_opt_str(&request, "pathext").ok_or_else(|| "invalidRequest".to_string())?;
            let extensions = windows_extensions(pathext.as_deref());
            let mut result = Map::new();
            result.insert(
                "extensions".to_string(),
                Value::Array(extensions.into_iter().map(Value::String).collect()),
            );
            Ok(Value::Object(result))
        }
        "windowsRunnable" => {
            let path = field_str(&request, "path").ok_or_else(|| "invalidRequest".to_string())?;
            let pathext = field_opt_str(&request, "pathext").ok_or_else(|| "invalidRequest".to_string())?;
            let extensions = windows_extensions(pathext.as_deref());
            let last_sep = path.rfind(['\\', '/']).map_or(-1i64, |index| index as i64);
            let runnable = match path.rfind('.') {
                Some(dot) if (dot as i64) > last_sep => {
                    let suffix = path[dot..].to_ascii_lowercase();
                    extensions.iter().any(|extension| extension == &suffix)
                }
                _ => false,
            };
            let mut result = Map::new();
            result.insert("result".to_string(), Value::Bool(runnable));
            Ok(Value::Object(result))
        }
        "windowsPathMerge" => {
            let current = field_str(&request, "current").ok_or_else(|| "invalidRequest".to_string())?;
            let folders = str_array(&request, "folders").ok_or_else(|| "invalidRequest".to_string())?;
            let mut known: Vec<String> = current.split(';').map(windows_path_key).collect();
            let mut added: Vec<&str> = Vec::new();
            for folder in folders {
                let key = windows_path_key(folder);
                if key.is_empty() || known.contains(&key) {
                    continue;
                }
                known.push(key);
                added.push(folder);
            }
            let value: Option<String> = if added.is_empty() {
                None
            } else {
                Some(
                    std::iter::once(current)
                        .chain(added.iter().copied())
                        .filter(|part| !part.is_empty())
                        .collect::<Vec<_>>()
                        .join(";"),
                )
            };
            let mut result = Map::new();
            result.insert("value".to_string(), value.map_or(Value::Null, Value::String));
            Ok(Value::Object(result))
        }
        "loginShell" => {
            let platform = field_str(&request, "platform").ok_or_else(|| "invalidRequest".to_string())?;
            let preferred = field_opt_str(&request, "preferred").ok_or_else(|| "invalidRequest".to_string())?;
            let preferred = preferred.filter(|text| !text.is_empty());
            let absolute = request
                .get("preferredAbsolute")
                .and_then(Value::as_bool)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let basename = field_opt_str(&request, "preferredBasename").ok_or_else(|| "invalidRequest".to_string())?;
            let mac_shells = ["bash", "fish", "ksh", "sh", "zsh"];
            let shell_args = |command: &str| -> Vec<String> {
                if command.ends_with("/sh") {
                    vec!["-lc".to_string()]
                } else {
                    vec!["-lic".to_string()]
                }
            };
            let chosen: (String, Vec<String>) = if platform != "linux" {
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
            let mut result = Map::new();
            result.insert("command".to_string(), Value::String(chosen.0));
            result.insert(
                "args".to_string(),
                Value::Array(chosen.1.into_iter().map(Value::String).collect()),
            );
            Ok(Value::Object(result))
        }
        "bundledExecutable" => {
            let provider = field_str(&request, "provider").ok_or_else(|| "invalidRequest".to_string())?;
            let platform = field_str(&request, "platform").ok_or_else(|| "invalidRequest".to_string())?;
            let architecture = field_str(&request, "architecture").ok_or_else(|| "invalidRequest".to_string())?;
            let resources_path =
                field_opt_str(&request, "resourcesPath").ok_or_else(|| "invalidRequest".to_string())?;
            let cwd = field_str(&request, "cwd").ok_or_else(|| "invalidRequest".to_string())?;
            let host_windows = request
                .get("hostWindows")
                .and_then(Value::as_bool)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let target_platform: Option<&str> = match (platform, architecture) {
                ("darwin", "arm64" | "x64") => Some("mac"),
                ("linux", "x64" | "arm64") => Some("linux"),
                ("win32", "x64") => Some("win"),
                _ => None,
            };
            let value: Option<String> = target_platform.map(|target| {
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
            let mut result = Map::new();
            result.insert("value".to_string(), value.map_or(Value::Null, Value::String));
            Ok(Value::Object(result))
        }
        "execWrapper" => {
            let script = field_str(&request, "script").ok_or_else(|| "invalidRequest".to_string())?;
            let value = exec_wrapper_target(script);
            let mut result = Map::new();
            result.insert("value".to_string(), value.map_or(Value::Null, Value::String));
            Ok(Value::Object(result))
        }
        "npmShimEntry" => {
            let head = field_str(&request, "head").ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                npm_shim_entry(head).map_or(Value::Null, Value::String),
            );
            Ok(Value::Object(result))
        }
        "scoopShimPath" => {
            let text = field_str(&request, "text").ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                scoop_shim_path(text).map_or(Value::Null, Value::String),
            );
            Ok(Value::Object(result))
        }
        "bunShimEntry" => {
            let text = field_str(&request, "text").ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(bun_shim_entry(text)));
            Ok(Value::Object(result))
        }
        "npmCodexProgramPath" => {
            let vendor_root = field_str(&request, "vendorRoot").ok_or_else(|| "invalidRequest".to_string())?;
            let target = field_str(&request, "target").ok_or_else(|| "invalidRequest".to_string())?;
            let windows = request
                .get("windows")
                .and_then(Value::as_bool)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let exists = request.get("exists").and_then(Value::as_bool).unwrap_or(false);
            let separator = if windows { "\\" } else { "/" };
            let program_name = if windows { "codex.exe" } else { "codex" };
            let value = if exists {
                Some(join_many(vendor_root, &[target, "bin", program_name], separator))
            } else {
                None
            };
            let mut out = Map::new();
            out.insert(
                "value".to_string(),
                value.map_or(Value::Null, Value::String),
            );
            Ok(Value::Object(out))
        }
        "bunShimEntryPath" => {
            let dir = field_str(&request, "dir").ok_or_else(|| "invalidRequest".to_string())?;
            let windows = request.get("windows").and_then(Value::as_bool).unwrap_or(false);
            let exists = request.get("exists").and_then(Value::as_bool).unwrap_or(false);
            let separator = if windows { "\\" } else { "/" };
            let value = if exists {
                Some(join_many(
                    dir,
                    &["..", "install", "global", "node_modules", "@openai", "codex", "bin", "codex.js"],
                    separator,
                ))
            } else {
                None
            };
            let mut out = Map::new();
            out.insert(
                "value".to_string(),
                value.map_or(Value::Null, Value::String),
            );
            Ok(Value::Object(out))
        }
        "shimJoin" => {
            let dir = field_str(&request, "dir").ok_or_else(|| "invalidRequest".to_string())?;
            let entry = field_str(&request, "entry").ok_or_else(|| "invalidRequest".to_string())?;
            let windows = request.get("windows").and_then(Value::as_bool).unwrap_or(false);
            let separator = if windows { "\\" } else { "/" };
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(join_many(dir, &[entry], separator)));
            Ok(Value::Object(out))
        }
        "codexLauncherName" => {
            let name = field_str(&request, "name").ok_or_else(|| "invalidRequest".to_string())?;
            let lowered = name.to_lowercase();
            let matched = ["volta-shim", "mise", "aqua-proxy"]
                .iter()
                .any(|candidate| lowered == *candidate || lowered == format!("{candidate}.exe"));
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(matched));
            Ok(Value::Object(result))
        }
        "npmFolders" => {
            let root = field_str(&request, "root").ok_or_else(|| "invalidRequest".to_string())?;
            let name = field_str(&request, "name").ok_or_else(|| "invalidRequest".to_string())?;
            let windows = request
                .get("windows")
                .and_then(Value::as_bool)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let folders = npm_package_folders(root, name, windows);
            let mut result = Map::new();
            result.insert(
                "paths".to_string(),
                Value::Array(folders.into_iter().map(Value::String).collect()),
            );
            Ok(Value::Object(result))
        }
        "windowsJoin" => {
            let root = field_str(&request, "root").ok_or_else(|| "invalidRequest".to_string())?;
            let parts = str_array(&request, "parts").ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Value::String(join_many(root, &parts, "\\")),
            );
            Ok(Value::Object(result))
        }
        "spawnTarget" => {
            let executable = field_str(&request, "executable").ok_or_else(|| "invalidRequest".to_string())?;
            let argv = str_array(&request, "argv").ok_or_else(|| "invalidRequest".to_string())?;
            let launcher = request
                .get("launcher")
                .and_then(Value::as_bool)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let comspec = field_str(&request, "comspec").ok_or_else(|| "invalidRequest".to_string())?;
            let (command, args, verbatim): (String, Vec<String>, bool) = if !launcher {
                (
                    executable.to_string(),
                    argv.iter().map(|arg| (*arg).to_string()).collect(),
                    false,
                )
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
            let mut result = Map::new();
            result.insert("command".to_string(), Value::String(command));
            result.insert(
                "args".to_string(),
                Value::Array(args.into_iter().map(Value::String).collect()),
            );
            result.insert("windowsVerbatimArguments".to_string(), Value::Bool(verbatim));
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_cli_shapes_v1(request: *const c_char) -> *mut c_char {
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
    fn configured_path_handles_utf8_and_null() {
        let res = run(json!({ "op": "configuredPath", "envValue": "  /opt/herramientas/español/cli  " })).unwrap();
        assert_eq!(res["value"], "/opt/herramientas/español/cli");
        let empty = run(json!({ "op": "configuredPath", "envValue": "   " })).unwrap();
        assert!(empty["value"].is_null());
    }
}
