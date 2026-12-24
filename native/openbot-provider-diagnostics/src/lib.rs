use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn js_trim(bytes: &[u8]) -> &[u8] {
    let is_trim_space = |byte: u8| matches!(byte, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r');
    let mut start = 0;
    let mut end = bytes.len();
    while start < end && is_trim_space(bytes[start]) {
        start += 1;
    }
    while end > start && is_trim_space(bytes[end - 1]) {
        end -= 1;
    }
    &bytes[start..end]
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

fn boundary_before(bytes: &[u8], start: usize) -> bool {
    start == 0 || !is_word(bytes[start - 1])
}

fn boundary_after(bytes: &[u8], end: usize) -> bool {
    end >= bytes.len() || !is_word(bytes[end])
}

fn find_from(bytes: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || from > bytes.len() || bytes.len() - from < needle.len() {
        return None;
    }
    bytes[from..]
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|offset| from + offset)
}

fn find_ci_from(bytes: &[u8], needle_lower: &[u8], from: usize) -> Option<usize> {
    if needle_lower.is_empty() || from > bytes.len() || bytes.len() - from < needle_lower.len() {
        return None;
    }
    bytes[from..]
        .windows(needle_lower.len())
        .position(|window| window.eq_ignore_ascii_case(needle_lower))
        .map(|offset| from + offset)
}

fn word_find_ci(bytes: &[u8], word_lower: &[u8]) -> bool {
    let mut from = 0;
    while let Some(found) = find_ci_from(bytes, word_lower, from) {
        if boundary_before(bytes, found) && boundary_after(bytes, found + word_lower.len()) {
            return true;
        }
        from = found + 1;
    }
    false
}

fn contains_ci(bytes: &[u8], needle_lower: &[u8]) -> bool {
    find_ci_from(bytes, needle_lower, 0).is_some()
}

fn has_http_code(bytes: &[u8], mut pos: usize, code: &[u8]) -> bool {
    for _ in 0..=3 {
        if bytes[pos..].starts_with(code) && boundary_after(bytes, pos + code.len()) {
            return true;
        }
        if pos >= bytes.len() || is_word(bytes[pos]) {
            break;
        }
        pos += 1;
    }
    false
}

fn http_status_code(bytes: &[u8], code: &[u8], case_insensitive: bool) -> bool {
    let mut from = 0;
    loop {
        let found = if case_insensitive {
            find_ci_from(bytes, b"http", from)
        } else {
            find_from(bytes, b"HTTP", from)
        };
        let Some(found) = found else { break };
        if boundary_before(bytes, found) && has_http_code(bytes, found + 4, code) {
            return true;
        }
        from = found + 1;
    }
    let mut from = 0;
    loop {
        let found = if case_insensitive {
            find_ci_from(bytes, b"status", from)
        } else {
            find_from(bytes, b"status", from)
        };
        let Some(found) = found else { break };
        if boundary_before(bytes, found) {
            let after = found + 6;
            if has_http_code(bytes, after, code) {
                return true;
            }
            let mut pos = after;
            while pos < bytes.len() && is_space(bytes[pos]) {
                pos += 1;
            }
            if pos > after
                && bytes[pos..].len() >= 4
                && bytes[pos..pos + 4].eq_ignore_ascii_case(b"code")
                && has_http_code(bytes, pos + 4, code)
            {
                return true;
            }
        }
        from = found + 1;
    }
    false
}

fn is_subsystem(message: &[u8]) -> bool {
    if contains_ci(message, b"openbot") {
        return false;
    }
    if word_find_ci(message, b"mcp") || word_find_ci(message, b"rmcp") {
        return true;
    }
    let mut from = 0;
    while let Some(found) = find_ci_from(message, b"worker quit with ", from) {
        if boundary_before(message, found) {
            let rest = &message[found + 17..];
            let lower_rest: Vec<u8> = rest.iter().map(|byte| byte.to_ascii_lowercase()).collect();
            if lower_rest.starts_with(b"fatal:")
                || lower_rest.starts_with(b"join error:")
                || lower_rest.starts_with(b"reason:")
            {
                return true;
            }
        }
        from = found + 1;
    }
    false
}

fn is_sign_in(message: &[u8]) -> bool {
    let mut from = 0;
    while let Some(found) = find_ci_from(message, b"auth", from) {
        if boundary_before(message, found) {
            let after = found + 4;
            if message[after..].len() >= 8
                && message[after..after + 8].eq_ignore_ascii_case(b"required")
                && boundary_after(message, after + 8)
            {
                return true;
            }
            if after < message.len() && message[after] == b' ' {
                let rest = &message[after + 1..];
                if rest.len() >= 8 && rest[..8].eq_ignore_ascii_case(b"required") && boundary_after(message, after + 9) {
                    return true;
                }
            }
        }
        from = found + 1;
    }
    let mut from = 0;
    while let Some(found) = find_ci_from(message, b"unauthori", from) {
        if boundary_before(message, found) {
            let pos = found + 9;
            if pos + 3 <= message.len()
                && (message[pos] == b'z' || message[pos] == b's')
                && message[pos + 1..pos + 3].eq_ignore_ascii_case(b"ed")
                && boundary_after(message, pos + 3)
            {
                return true;
            }
        }
        from = found + 1;
    }
    if word_find_ci(message, b"not authenticated") || word_find_ci(message, b"not logged in") {
        return true;
    }
    http_status_code(message, b"401", true)
}

fn is_timeout(message: &[u8]) -> bool {
    word_find_ci(message, b"timed out") || word_find_ci(message, b"deadline has elapsed")
}

fn has_5xx_after(message: &[u8], start: usize) -> bool {
    for skip in 0..=3usize {
        let pos = start + skip;
        if pos > message.len() || message[start..pos].iter().any(|byte| is_word(*byte)) {
            break;
        }
        if pos + 2 < message.len()
            && message[pos] == b'5'
            && message[pos + 1].is_ascii_digit()
            && message[pos + 2].is_ascii_digit()
            && boundary_after(message, pos + 3)
        {
            return true;
        }
    }
    false
}

fn is_unavailable(message: &[u8]) -> bool {
    let mut from = 0;
    while let Some(found) = find_from(message, b"HTTP", from) {
        if boundary_before(message, found) && has_5xx_after(message, found + 4) {
            return true;
        }
        from = found + 1;
    }
    // status + 5xx (case-insensitive) through the shared code scanner.
    let mut from = 0;
    while let Some(found) = find_ci_from(message, b"status", from) {
        if boundary_before(message, found) {
            let after = found + 6;
            let ends: Vec<usize> = {
                let mut v = vec![after];
                let mut pos = after;
                while pos < message.len() && is_space(message[pos]) {
                    pos += 1;
                }
                if pos > after && message[pos..].len() >= 4 && message[pos..pos + 4].eq_ignore_ascii_case(b"code") {
                    v.push(pos + 4);
                }
                v
            };
            for end in ends {
                if has_5xx_after(message, end) {
                    return true;
                }
            }
        }
        from = found + 1;
    }
    word_find_ci(message, b"service unavailable")
        || word_find_ci(message, b"bad gateway")
        || word_find_ci(message, b"gateway timeout")
        || word_find_ci(message, b"gateway time-out")
}

fn is_unreachable(message: &[u8]) -> bool {
    for phrase in [
        &b"error sending request"[..],
        b"connection refused",
        b"connection reset",
        b"dns error",
        b"failed to lookup address",
        b"no route to host",
        b"network is unreachable",
        b"econnrefused",
        b"econnreset",
        b"enotfound",
        b"eai_again",
        b"ehostunreach",
        b"enetunreach",
    ] {
        if word_find_ci(message, phrase) {
            return true;
        }
    }
    false
}

fn failure_kind(message: &[u8]) -> &'static str {
    if is_sign_in(message) {
        "sign_in"
    } else if is_timeout(message) {
        "timeout"
    } else if is_unavailable(message) {
        "unavailable"
    } else if is_unreachable(message) {
        "unreachable"
    } else {
        "failed"
    }
}

fn is_telemetry(message: &[u8]) -> bool {
    if contains_ci(message, b"openbot") {
        return false;
    }
    for word in [
        &b"batchspanprocessor"[..],
        b"batchlogprocessor",
        b"batchlogrecordprocessor",
        b"spanexporter",
        b"logexporter",
        b"logrecordexporter",
        b"metricexporter",
        b"opentelemetry",
        b"otlp",
        b"otel",
    ] {
        if word_find_ci(message, word) {
            return true;
        }
    }
    false
}

fn skip_spaces(bytes: &[u8], mut pos: usize) -> usize {
    while pos < bytes.len() && is_space(bytes[pos]) {
        pos += 1;
    }
    pos
}

fn tool_prefix_end(message: &[u8], from: usize) -> Option<usize> {
    let found = find_from(message, b"error executing cascade step:", from)?;
    if !boundary_before(message, found) {
        return None;
    }
    let mut pos = skip_spaces(message, found + 29);
    if !message[pos..].starts_with(b"CORTEX_STEP_TYPE_MCP_TOOL:") {
        return None;
    }
    pos += 26;
    pos = skip_spaces(message, pos);
    Some(pos)
}

fn is_tool_call(message: &[u8]) -> bool {
    let mut from = 0;
    while let Some(found) = find_from(message, b"tool_error:", from) {
        if boundary_before(message, found) {
            let pos = skip_spaces(message, found + 11);
            for alt in [b"tool_output_error".as_slice(), b"execution_failure", b"parse_failure"] {
                if message[pos..].starts_with(alt) && boundary_after(message, pos + alt.len()) {
                    return true;
                }
            }
        }
        from = found + 1;
    }
    let mut from = 0;
    while let Some(pos) = tool_prefix_end(message, from) {
        let mut after = pos;
        let calling = b"calling \"tools/call\":";
        if message[after..].starts_with(calling) {
            after = skip_spaces(message, after + calling.len());
        }
        if message[after..].starts_with(b"Error:") {
            return true;
        }
        let server_prefix = b"MCP tool call to server \"";
        if message[pos..].starts_with(server_prefix) {
            let name_start = pos + server_prefix.len();
            if let Some(close) = find_from(message, b"\"", name_start)
                && close > name_start
                && message[close..].starts_with(b"\" timed out")
                && boundary_after(message, close + 11)
            {
                return true;
            }
        }
        from = pos + 1;
    }
    false
}

fn is_usage_read(message: &[u8]) -> bool {
    let mut from = 0;
    while let Some(found) = find_from(message, b"ERROR", from) {
        if boundary_before(message, found) {
            let mut pos = found + 5;
            let spaces_start = pos;
            while pos < message.len() && is_space(message[pos]) {
                pos += 1;
            }
            if pos > spaces_start && message[pos..].starts_with(b"billing:") {
                let after = skip_spaces(message, pos + 8);
                if after > pos + 8 {
                    for alt in [b"upstream request failed".as_slice(), b"upstream error", b"failed to parse response"] {
                        if message[after..].starts_with(alt) && boundary_after(message, after + alt.len()) {
                            return true;
                        }
                    }
                }
            }
        }
        from = found + 1;
    }
    false
}

fn is_acp_handler(message: &[u8]) -> bool {
    let Some(rest) = message.strip_prefix(b"Error handling ") else {
        return false;
    };
    for word in [b"request".as_slice(), b"notification"] {
        if rest.starts_with(word) && boundary_after(rest, word.len()) {
            return true;
        }
    }
    false
}

fn is_ignored_config(message: &[u8]) -> bool {
    let mut from = 0;
    while let Some(found) = find_from(message, b"Codex is ignoring ", from) {
        if boundary_before(message, found) {
            let mut pos = found + 18;
            let digits_start = pos;
            while pos < message.len() && message[pos].is_ascii_digit() {
                pos += 1;
            }
            if pos > digits_start && message[pos..].starts_with(b" unrecognized configuration setting") {
                let end = pos + 36;
                if end < message.len() && message[end] == b's' && boundary_after(message, end + 1) {
                    return true;
                }
                if boundary_after(message, end) {
                    return true;
                }
            }
        }
        from = found + 1;
    }
    false
}

fn bracket_balance(bytes: &[u8]) -> i64 {
    let mut depth: i64 = 0;
    let mut in_string = false;
    let mut escaped = false;
    for byte in bytes {
        if in_string {
            if escaped {
                escaped = false;
            } else if *byte == b'\\' {
                escaped = true;
            } else if *byte == b'"' {
                in_string = false;
            }
        } else if *byte == b'"' {
            in_string = true;
        } else if *byte == b'{' || *byte == b'[' {
            depth += 1;
        } else if *byte == b'}' || *byte == b']' {
            depth -= 1;
        }
    }
    depth
}

fn parse_field(record: &[u8]) -> Option<(bool, String)> {
    let (is_method, mut pos) = if record.starts_with(b"method:") {
        (true, 7)
    } else if record.starts_with(b"message:") {
        (false, 8)
    } else {
        return None;
    };
    pos = skip_spaces(record, pos);
    if pos >= record.len() || record[pos] != b'"' {
        return None;
    }
    let content_start = pos + 1;
    let mut end = record.len();
    if end > 0 && record[end - 1] == b',' {
        end -= 1;
    }
    if end == 0 || record[end - 1] != b'"' {
        return None;
    }
    let close = end - 1;
    if close < content_start {
        return None;
    }
    let value = &record[content_start..close];
    if value.contains(&b'\n') {
        return None;
    }
    Some((is_method, String::from_utf8_lossy(value).into_owned()))
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn bounded_occurrences(bytes: &[u8], needle_lower: &[u8]) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(found) = find_ci_from(bytes, needle_lower, from) {
        if boundary_before(bytes, found) {
            out.push((found, found + needle_lower.len()));
        }
        from = found + 1;
    }
    out
}

fn bounded_occurrences_after(bytes: &[u8], needle_lower: &[u8], from: usize) -> Vec<(usize, usize)> {
    bounded_occurrences(bytes, needle_lower)
        .into_iter()
        .filter(|(start, _)| *start >= from)
        .collect()
}

fn span_pair(
    bytes: &[u8],
    first_alts: &[&[u8]],
    second_alts: &[&[u8]],
    max_gap: usize,
    forbid_dot: bool,
    forbid_cr: bool,
) -> bool {
    for first in first_alts {
        for (start, end) in bounded_occurrences(bytes, first) {
            for second in second_alts {
                for (second_start, second_end) in bounded_occurrences_after(bytes, second, end) {
                    if second_start - end > max_gap {
                        break;
                    }
                    let segment = &bytes[end..second_start];
                    if forbid_dot && segment.contains(&b'.') {
                        continue;
                    }
                    if segment.contains(&b'\n') || (forbid_cr && segment.contains(&b'\r')) {
                        continue;
                    }
                    if boundary_after(bytes, second_end) {
                        return true;
                    }
                    let _ = start;
                }
            }
        }
    }
    false
}

fn digits_at(bytes: &[u8], pos: usize, count: usize) -> bool {
    pos + count <= bytes.len() && bytes[pos..pos + count].iter().all(|byte| byte.is_ascii_digit())
}

fn digits_end(bytes: &[u8], mut pos: usize) -> usize {
    while pos < bytes.len() && bytes[pos].is_ascii_digit() {
        pos += 1;
    }
    pos
}

fn glog_severity_at(bytes: &[u8], pos: usize) -> Option<u8> {
    let severity = *bytes.get(pos)?;
    if !matches!(severity, b'I' | b'W' | b'E' | b'F') {
        return None;
    }
    let mut p = pos + 1;
    if !digits_at(bytes, p, 4) {
        return None;
    }
    p += 4;
    if bytes.get(p) != Some(&b' ') {
        return None;
    }
    p += 1;
    if !digits_at(bytes, p, 2) || bytes.get(p + 2) != Some(&b':') || !digits_at(bytes, p + 3, 2) {
        return None;
    }
    p += 5;
    if bytes.get(p) != Some(&b':') || !digits_at(bytes, p + 1, 2) {
        return None;
    }
    p += 3;
    if bytes.get(p) != Some(&b'.') {
        return None;
    }
    p += 1;
    let frac_end = digits_end(bytes, p);
    if frac_end == p {
        return None;
    }
    p = frac_end;
    if bytes.get(p).is_none_or(|byte| !is_space(*byte)) {
        return None;
    }
    while p < bytes.len() && is_space(bytes[p]) {
        p += 1;
    }
    let digits_start = p;
    p = digits_end(bytes, p);
    if p == digits_start {
        return None;
    }
    if bytes.get(p).is_none_or(|byte| !is_space(*byte)) {
        return None;
    }
    while p < bytes.len() && is_space(bytes[p]) {
        p += 1;
    }
    let name_start = p;
    while p < bytes.len() && !is_space(bytes[p]) && bytes[p] != b']' {
        p += 1;
    }
    if p == name_start || bytes.get(p) != Some(&b':') {
        return None;
    }
    p += 1;
    let digits_start = p;
    p = digits_end(bytes, p);
    if p == digits_start || bytes.get(p) != Some(&b']') {
        return None;
    }
    Some(severity)
}

fn glog_below_error(message: &[u8]) -> bool {
    let mut harness_starts: Vec<usize> = Vec::new();
    let mut from = 0;
    while let Some(found) = find_from(message, b"harness stderr:", from) {
        if boundary_before(message, found) {
            harness_starts.push(found + 15);
        }
        from = found + 1;
    }
    let severity_at = |mut pos: usize| -> Option<u8> {
        for prefix in [b"ERROR: logging before google.Init:".as_slice(), b"ERROR: logging before flag.Parse:".as_slice()] {
            if message[pos..].starts_with(prefix) {
                pos = skip_spaces(message, pos + prefix.len());
                break;
            }
        }
        glog_severity_at(message, pos)
    };
    for start in harness_starts.iter().rev() {
        let pos = skip_spaces(message, *start);
        if let Some(severity) = severity_at(pos) {
            return severity == b'I' || severity == b'W';
        }
    }
    if harness_starts.is_empty()
        && let Some(severity) = severity_at(0) {
            return severity == b'I' || severity == b'W';
        }
    false
}

fn rust_log_level_at(message: &[u8], pos: usize) -> bool {
    for level in [b"TRACE".as_slice(), b"DEBUG", b"INFO", b"WARN"] {
        if message[pos..].starts_with(level) {
            return message.get(pos + level.len()).is_some_and(|byte| is_space(*byte));
        }
    }
    false
}

fn rust_log_timestamp_end(message: &[u8], pos: usize) -> Option<usize> {
    if !digits_at(message, pos, 4) || message.get(pos + 4) != Some(&b'-') || !digits_at(message, pos + 5, 2) {
        return None;
    }
    if message.get(pos + 7) != Some(&b'-') || !digits_at(message, pos + 8, 2) || message.get(pos + 10) != Some(&b'T') {
        return None;
    }
    if !digits_at(message, pos + 11, 2) || message.get(pos + 13) != Some(&b':') || !digits_at(message, pos + 14, 2) {
        return None;
    }
    if message.get(pos + 16) != Some(&b':') || !digits_at(message, pos + 17, 2) {
        return None;
    }
    let mut p = pos + 19;
    if message.get(p) == Some(&b'.') {
        let frac_end = digits_end(message, p + 1);
        if frac_end == p + 1 {
            return None;
        }
        p = frac_end;
    }
    match message.get(p) {
        Some(b'Z') => p += 1,
        Some(b'+') | Some(b'-') => {
            p += 1;
            if !digits_at(message, p, 2) {
                return None;
            }
            p += 2;
            if message.get(p) == Some(&b':') {
                p += 1;
            }
            if !digits_at(message, p, 2) {
                return None;
            }
            p += 2;
        }
        _ => {}
    }
    if p >= message.len() || !is_space(message[p]) {
        return None;
    }
    while p < message.len() && is_space(message[p]) {
        p += 1;
    }
    Some(p)
}

fn is_rust_log_below_error(message: &[u8]) -> bool {
    let mut pos = 0;
    if message.get(pos) == Some(&b'[') {
        pos += 1;
    }
    if let Some(after_ts) = rust_log_timestamp_end(message, pos)
        && rust_log_level_at(message, after_ts) {
            return true;
        }
    rust_log_level_at(message, pos)
}

fn is_node_warning(message: &[u8]) -> bool {
    if let Some(rest) = message.strip_prefix(b"(node:") {
        let digits = digits_end(rest, 0);
        if digits > 0 && rest.get(digits) == Some(&b')') && rest.get(digits + 1) == Some(&b' ') {
            let mut pos = digits + 2;
            if rest.get(pos) == Some(&b'[') {
                let close = rest[pos..].iter().position(|byte| *byte == b']');
                if let Some(close_offset) = close {
                    let inner = &rest[pos + 1..pos + close_offset];
                    if !inner.is_empty()
                        && inner.iter().all(|byte| is_word(*byte) || *byte == b'-')
                        && rest.get(pos + close_offset + 1) == Some(&b' ')
                    {
                        pos += close_offset + 2;
                    }
                }
            }
            let mut word_end = pos;
            while word_end < rest.len() && is_word(rest[word_end]) {
                word_end += 1;
            }
            if rest[pos..word_end].ends_with(b"Warning") && rest[word_end..].starts_with(b": ") {
                return true;
            }
        }
    }
    let Some(rest) = message.strip_prefix(b"(Use `") else {
        return false;
    };
    let Some(marker) = find_from(rest, b" --trace-", 1) else {
        return false;
    };
    if rest[..marker].contains(&b'\n') {
        return false;
    }
    let after = &rest[marker + 9..];
    for (suffix, tail) in [
        ("warnings", " ...` to show where the warning was created)"),
        ("deprecation", " ...` to show where the warning was created)"),
    ] {
        if let Some(tail_text) = after.strip_prefix(suffix.as_bytes())
            && tail_text == tail.as_bytes() {
                return true;
            }
    }
    false
}

fn is_context_too_small(message: &[u8]) -> bool {
    for phrase in [
        &b"cannot be reduced further without losing the latest exchange"[..],
        b"nothing to compact yet",
        b"greater than the context length",
        b"longer than the context length",
        b"exceeds the available context size",
        b"exceed_context_size_error",
        b"context_length_exceeded",
        b"leaves no room for generation",
    ] {
        if word_find_ci(message, phrase) {
            return true;
        }
    }
    let mut from = 0;
    while let Some(found) = find_ci_from(message, b"nothing to compact (session too small)", from) {
        if boundary_before(message, found) {
            return true;
        }
        from = found + 1;
    }
    false
}

fn is_balance(message: &[u8]) -> bool {
    word_find_ci(message, b"credit")
        || word_find_ci(message, b"credits")
        || word_find_ci(message, b"balance")
        || word_find_ci(message, b"quota")
        || word_find_ci(message, b"billing")
}

fn google_timed_quota(message: &[u8]) -> bool {
    for phrase in [&b"individual quota reached"[..], b"third-party quota reached"] {
        for (start, end) in bounded_occurrences(message, phrase) {
            let limit = (end + 200).min(message.len());
            let mut from = end;
            while let Some(found) = find_ci_from(message, b"reset", from) {
                if found > limit {
                    break;
                }
                let mut pos = found + 5;
                if pos < message.len() && (message[pos] == b's' || message[pos] == b'S') {
                    pos += 1;
                }
                if boundary_before(message, found)
                    && message[pos..].starts_with(b" in ")
                    && message.get(pos + 4).is_some_and(|byte| byte.is_ascii_digit())
                {
                    return true;
                }
                let _ = start;
                from = found + 1;
            }
        }
    }
    false
}

fn is_plan_limit(message: &[u8]) -> bool {
    if google_timed_quota(message) {
        return true;
    }
    if is_balance(message)
        && !word_find_ci(message, b"try again at")
        && find_ci_from(message, "limit · resets".as_bytes(), 0).is_none()
    {
        return false;
    }
    let mut from = 0;
    while let Some(found) = find_ci_from(message, b"hit your ", from) {
        if boundary_before(message, found) {
            let mut pos = found + 9;
            loop {
                if message[pos..].len() >= 5
                    && message[pos..pos + 5].eq_ignore_ascii_case(b"limit")
                    && boundary_after(message, pos + 5)
                {
                    return true;
                }
                let token_end = message[pos..]
                    .iter()
                    .position(|byte| !byte.is_ascii_alphanumeric() && *byte != b'-')
                    .map_or(message.len(), |offset| pos + offset);
                let token = &message[pos..token_end];
                let is_word_token = [
                    &b"session"[..],
                    b"daily",
                    b"weekly",
                    b"usage",
                    b"plan",
                    b"opus",
                    b"sonnet",
                    b"fable",
                ]
                .iter()
                .any(|word| token.eq_ignore_ascii_case(word));
                let is_digit_hour = token.len() > b"-hour".len()
                    && token[token.len() - 5..].eq_ignore_ascii_case(b"-hour")
                    && token[..token.len() - 5].iter().all(|byte| byte.is_ascii_digit());
                if (is_word_token || is_digit_hour) && token_end < message.len() && message[token_end] == b' ' {
                    pos = token_end + 1;
                    continue;
                }
                break;
            }
        }
        from = found + 1;
    }
    for lead in [&b"hit your "[..], b"reached your "] {
        let mut from = 0;
        while let Some(found) = find_ci_from(message, lead, from) {
            if boundary_before(message, found) {
                let mut pos = found + lead.len();
                let token_ok = if message[pos..].len() >= 8 && message[pos..pos + 8].eq_ignore_ascii_case(b"session ") {
                    pos += 8;
                    true
                } else if message[pos..].len() >= 7 && message[pos..pos + 7].eq_ignore_ascii_case(b"weekly ") {
                    pos += 7;
                    true
                } else {
                    let digits = digits_end(message, pos);
                    if digits > pos && message[digits..].starts_with(b"-hour ") {
                        pos = digits + 6;
                        true
                    } else {
                        false
                    }
                };
                if token_ok {
                    let word_start = pos;
                    let mut word_end = pos;
                    while word_end < message.len() && (is_word(message[word_end]) || message[word_end] == b'-') {
                        word_end += 1;
                    }
                    let next_word = &message[word_start..word_end];
                    let blocked = [b"spend".as_slice(), b"rate", b"context", b"token", b"tokens", b"request", b"requests"]
                        .iter()
                        .any(|word| next_word.eq_ignore_ascii_case(word));
                    if !blocked
                        && word_end > word_start
                        && message[word_end..].len() >= 6
                        && message[word_end..word_end + 6].eq_ignore_ascii_case(b" limit")
                        && boundary_after(message, word_end + 6)
                    {
                        return true;
                    }
                }
            }
            from = found + 1;
        }
    }
    if span_pair(
        message,
        &[b"session limit", b"session usage limit", b"weekly limit", b"weekly usage limit"],
        &[b"reached", b"reset", b"resets"],
        80,
        false,
        true,
    ) {
        return true;
    }
    if find_from(message, b"GoUsageLimitError", 0).is_some_and(|found| boundary_before(message, found) && boundary_after(message, found + 18)) {
        return true;
    }
    if word_find_ci(message, b"go usage limit exceeded") {
        return true;
    }
    let mut from = 0;
    while let Some(found) = find_ci_from(message, b"usage limit reached for ", from) {
        if boundary_before(message, found) {
            let mut pos = found + 24;
            let digits = digits_end(message, pos);
            if digits > pos {
                pos = digits;
                if message.get(pos) == Some(&b' ') {
                    pos += 1;
                }
                for unit in [b"hours".as_slice(), b"hour"] {
                    if message[pos..].starts_with(unit) && boundary_after(message, pos + unit.len()) {
                        return true;
                    }
                }
            }
        }
        from = found + 1;
    }
    word_find_ci(message, b"daily limit exhausted")
        || word_find_ci(message, b"weekly limit exhausted")
        || word_find_ci(message, b"monthly limit exhausted")
        || find_from(message, b"subscription:free-usage-exhausted", 0)
            .is_some_and(|found| boundary_before(message, found) && boundary_after(message, found + 33))
}

fn is_usage_limit(message: &[u8]) -> bool {
    let mut from = 0;
    while let Some(found) = find_ci_from(message, b"insufficient", from) {
        if boundary_before(message, found) {
            let base = found + 12;
            let mut ends = vec![base];
            if base < message.len() && matches!(message[base], b'_' | b'-' | b' ') {
                ends.push(base + 1);
            }
            for end in ends {
                for alt in [b"quota".as_slice(), b"credits", b"credit"] {
                    if message[end..].len() >= alt.len()
                        && message[end..end + alt.len()].eq_ignore_ascii_case(alt)
                        && boundary_after(message, end + alt.len())
                    {
                        return true;
                    }
                }
            }
        }
        from = found + 1;
    }
    let quota_words: [&[u8]; 7] = [
        b"quota",
        b"credit",
        b"credits",
        b"credit balance",
        b"usage balance",
        b"usage limit",
        b"usage limits",
    ];
    let status_words: [&[u8]; 6] = [b"exhausted", b"depleted", b"exceeded", b"insufficient", b"reached", b"too low"];
    if span_pair(message, &quota_words, &status_words, 80, false, true)
        || span_pair(message, &status_words, &quota_words, 80, false, true)
    {
        return true;
    }
    word_find_ci(message, b"billing hard limit reached")
        || word_find_ci(message, b"billing hard limit has been reached")
        || is_plan_limit(message)
}

fn image_span_too_small(message: &[u8]) -> bool {
    for image_end in bounded_occurrences(message, b"image").into_iter().map(|(_, end)| end) {
        for (second_start, second_end) in bounded_occurrences_after(message, b"too small", image_end) {
            if second_start - image_end > 80 {
                break;
            }
            let segment = &message[image_end..second_start];
            if segment.contains(&b'.') || segment.contains(&b'\n') {
                continue;
            }
            if boundary_after(message, second_end) {
                return true;
            }
        }
    }
    if !word_find_ci(message, b"image") {
        return false;
    }
    for alt in [b"height".as_slice(), b"width"] {
        for (_, end) in bounded_occurrences(message, alt) {
            let mut from = end;
            while let Some(found) = find_ci_from(message, b"must be at least ", from) {
                if found - end > 60 {
                    break;
                }
                let segment = &message[end..found];
                if segment.contains(&b'.') || segment.contains(&b'\n') {
                    break;
                }
                if !boundary_before(message, found) {
                    from = found + 1;
                    continue;
                }
                let mut pos = found + 17;
                let digits = digits_end(message, pos);
                if digits == pos {
                    from = found + 1;
                    continue;
                }
                pos = digits;
                if message.get(pos) == Some(&b' ') {
                    pos += 1;
                }
                for unit in [b"pixels".as_slice(), b"pixel", b"px"] {
                    if message[pos..].len() >= unit.len()
                        && message[pos..pos + unit.len()].eq_ignore_ascii_case(unit)
                        && boundary_after(message, pos + unit.len())
                    {
                        return true;
                    }
                }
                from = found + 1;
            }
        }
    }
    false
}

fn image_too_large(message: &[u8]) -> bool {
    for (_, image_end) in bounded_occurrences(message, b"image") {
        let mut from = image_end;
        while let Some(found) = find_ci_from(message, b"exceed", from) {
            if found - image_end > 80 {
                break;
            }
            let segment = &message[image_end..found];
            if segment.contains(&b'.') || segment.contains(&b'\n') {
                break;
            }
            if boundary_before(message, found) {
                let pos = found + 6;
                let mut candidates = vec![pos];
                if message.get(pos) == Some(&b's') || message.get(pos) == Some(&b'S') {
                    candidates.push(pos + 1);
                }
                for after_word in candidates {
                    let mut p = after_word;
                    if p < message.len() && message[p] == b' ' {
                        p += 1;
                        if message[p..].len() >= 4 && message[p..p + 4].eq_ignore_ascii_case(b"the ") {
                            p += 4;
                        }
                        for size_word in [b"maximum".as_slice(), b"max"] {
                            if message[p..].len() >= size_word.len()
                                && message[p..p + size_word.len()].eq_ignore_ascii_case(size_word)
                            {
                                let mut q = p + size_word.len();
                                if q < message.len() && message[q] == b' ' {
                                    q += 1;
                                    for dim in [b"allowed size".as_slice(), b"dimensions", b"dimension"] {
                                        if message[q..].len() >= dim.len()
                                            && message[q..q + dim.len()].eq_ignore_ascii_case(dim)
                                            && boundary_after(message, q + dim.len())
                                        {
                                            return true;
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            from = found + 1;
        }
    }
    false
}

fn image_count_diagnostic(message: &[u8]) -> bool {
    let mut from = 0;
    while let Some(found) = find_ci_from(message, b"at most ", from) {
        if boundary_before(message, found) {
            let digits = digits_end(message, found + 8);
            if digits > found + 8 {
                let mut pos = digits;
                if message.get(pos) == Some(&b' ') {
                    pos += 1;
                    if message[pos..].len() >= 5 && message[pos..pos + 5].eq_ignore_ascii_case(b"image") {
                        let mut end = pos + 5;
                        if end < message.len() && message[end] == b's' {
                            end += 1;
                        } else if message[end..].starts_with(b"(s)") {
                            end += 3;
                        }
                        if message[end..].starts_with(b" may be provided")
                            && boundary_after(message, end + 16)
                        {
                            return true;
                        }
                    }
                }
            }
        }
        from = found + 1;
    }
    let mut from = 0;
    while let Some(found) = find_ci_from(message, b"a maximum of ", from) {
        if boundary_before(message, found) {
            let digits = digits_end(message, found + 13);
            if digits > found + 13 {
                let mut pos = digits;
                if message.get(pos) == Some(&b' ') {
                    pos += 1;
                    if message[pos..].len() >= 5 && message[pos..pos + 5].eq_ignore_ascii_case(b"image") {
                        let mut end = pos + 5;
                        if end < message.len() && message[end] == b's' {
                            end += 1;
                        } else if message[end..].starts_with(b"(s)") {
                            end += 3;
                        }
                        if message[end..].starts_with(b" may be provided") && boundary_after(message, end + 16) {
                            return true;
                        }
                    }
                }
            }
        }
        from = found + 1;
    }
    for lead in [b"too many images in ".as_slice()] {
        let mut from = 0;
        while let Some(found) = find_ci_from(message, lead, from) {
            if boundary_before(message, found) {
                let mut pos = found + lead.len();
                for opt in [b"the ".as_slice(), b"this ", b"one "] {
                    if message[pos..].len() >= opt.len() && message[pos..pos + opt.len()].eq_ignore_ascii_case(opt) {
                        pos += opt.len();
                        break;
                    }
                }
                for noun in [b"request".as_slice(), b"prompt", b"message"] {
                    if message[pos..].len() >= noun.len()
                        && message[pos..pos + noun.len()].eq_ignore_ascii_case(noun)
                        && boundary_after(message, pos + noun.len())
                    {
                        return true;
                    }
                }
            }
            from = found + 1;
        }
    }
    let mut from = 0;
    while let Some(found) = find_ci_from(message, b" images", from) {
        let digits_start = found;
        let mut start = found;
        while start > 0 && message[start - 1].is_ascii_digit() {
            start -= 1;
        }
        if start < found && boundary_before(message, start) {
            let image_end = found + 7;
            let mut pos = image_end;
            let mut word_end = pos;
            if image_end < message.len() && message[image_end] == b' ' {
                let mut scan = image_end + 1;
                while scan < message.len() && is_word(message[scan]) {
                    scan += 1;
                }
                if message[image_end + 1..scan].eq_ignore_ascii_case(b"exceed")
                    || message[image_end + 1..scan].len() > 6
                        && message[image_end + 1..image_end + 7].eq_ignore_ascii_case(b"exceed")
                {
                    pos = scan;
                    if pos < message.len() && message[pos] == b' ' {
                        pos += 1;
                        if message[pos..].len() >= 4 && message[pos..pos + 4].eq_ignore_ascii_case(b"the ") {
                            pos += 4;
                        }
                        if message[pos..].len() >= 11 && message[pos..pos + 11].eq_ignore_ascii_case(b"maximum of ") {
                            let digits = digits_end(message, pos + 11);
                            if digits > pos + 11 {
                                let mut look = digits;
                                if message.get(look) == Some(&b' ') {
                                    look += 1;
                                }
                                let unit_blocked = {
                                    let rest = &message[look..];
                                    let mut blocked = false;
                                    for unit in [b"kb".as_slice(), b"mb", b"gb", b"kib", b"mib", b"gib", b"byte", b"bytes", b"px", b"pixel", b"pixels"] {
                                        if rest.len() >= unit.len()
                                            && rest[..unit.len()].eq_ignore_ascii_case(unit)
                                            && boundary_after(rest, unit.len())
                                        {
                                            blocked = true;
                                        }
                                    }
                                    blocked
                                };
                                if !unit_blocked {
                                    let mut end = digits;
                                    for suffix in [b" images".as_slice(), b" allowed"] {
                                        if message[end..].starts_with(suffix) {
                                            end += suffix.len();
                                        }
                                    }
                                    if boundary_after(message, end) {
                                        return true;
                                    }
                                }
                            }
                        }
                    }
                }
            }
            let _ = digits_start;
            let _ = &mut word_end;
        }
        from = found + 1;
    }
    for noun in [b"request".as_slice(), b"prompt", b"message"] {
        let mut from = 0;
        while let Some(found) = find_ci_from(message, noun, from) {
            if boundary_before(message, found) {
                let mut pos = found + noun.len();
                let verb_ok = if message[pos..].starts_with(b" has ") {
                    pos += 5;
                    true
                } else if message[pos..].starts_with(b" contains ") {
                    pos += 10;
                    true
                } else {
                    false
                };
                if verb_ok
                    && message[pos..].len() >= 17
                    && message[pos..pos + 17].eq_ignore_ascii_case(b"more images than ")
                {
                    pos += 17;
                    if message[pos..].len() >= 4 && message[pos..pos + 4].eq_ignore_ascii_case(b"the ") {
                        pos += 4;
                    }
                    for word in [b"limit".as_slice(), b"maximum"] {
                        if message[pos..].len() >= word.len() + 4
                            && message[pos..pos + word.len()].eq_ignore_ascii_case(word)
                            && message[pos + word.len()..].starts_with(b" of ")
                        {
                            let digits = digits_end(message, pos + word.len() + 4);
                            if digits > pos + word.len() + 4 && boundary_after(message, digits) {
                                return true;
                            }
                        }
                    }
                }
            }
            from = found + 1;
        }
    }
    for clause in message.split(|byte| *byte == b'.' || *byte == b';' || *byte == b'\n') {
        if image_count_limit_clause(clause) && !image_quota_period(clause) {
            return true;
        }
    }
    false
}

fn image_count_limit_clause(clause: &[u8]) -> bool {
    for lead in [&b"at most "[..], b"no more than ", b"maximum of "] {
        let mut from = 0;
        while let Some(found) = find_ci_from(clause, lead, from) {
            if boundary_before(clause, found) {
                let digits = digits_end(clause, found + lead.len());
                if digits > found + lead.len() {
                    let mut pos = digits;
                    if clause.get(pos) == Some(&b' ') {
                        pos += 1;
                        if clause[pos..].len() >= 5 && clause[pos..pos + 5].eq_ignore_ascii_case(b"image") {
                            let mut end = pos + 5;
                            if clause.get(end) == Some(&b's') {
                                end += 1;
                            } else if clause[end..].starts_with(b"(s)") {
                                end += 3;
                            }
                            if end >= clause.len() || (!is_word(clause[end]) && clause[end] != b'-') {
                                return true;
                            }
                        }
                    }
                }
            }
            from = found + 1;
        }
    }
    word_find_ci(clause, b"maximum number of images")
}

fn image_quota_period(clause: &[u8]) -> bool {
    for lead in [&b"per "[..], b"a ", b"each ", b"every "] {
        for unit in [b"second".as_slice(), b"minute", b"hour", b"day", b"week", b"month"] {
            let mut needle = lead.to_vec();
            needle.extend_from_slice(unit);
            if word_find_ci(clause, &needle) {
                return true;
            }
        }
    }
    word_find_ci(clause, b"hourly")
        || word_find_ci(clause, b"daily")
        || word_find_ci(clause, b"weekly")
        || word_find_ci(clause, b"monthly")
        || word_find_ci(clause, b"quota")
}

fn request_body_limit(message: &[u8]) -> bool {
    let mut from = 0;
    while let Some(found) = find_ci_from(message, b"request body exceeds ", from) {
        if boundary_before(message, found) {
            let digits = digits_end(message, found + 21);
            if digits > found + 21
                && message[digits..].len() >= 6
                && message[digits..digits + 6].eq_ignore_ascii_case(b" bytes")
                && boundary_after(message, digits + 6)
            {
                return true;
            }
        }
        from = found + 1;
    }
    let mut from = 0;
    while let Some(found) = find_ci_from(message, b"message size exceeds ", from) {
        if boundary_before(message, found) {
            let mut pos = found + 21;
            let number_start = pos;
            while pos < message.len() && (message[pos].is_ascii_digit() || matches!(message[pos], b'.' | b',')) {
                pos += 1;
            }
            if pos > number_start {
                if message.get(pos) == Some(&b' ') {
                    pos += 1;
                }
                if message[pos..].len() >= 8
                    && message[pos..pos + 2].eq_ignore_ascii_case(b"mb")
                    && message[pos + 2..pos + 8].eq_ignore_ascii_case(b" limit")
                    && boundary_after(message, pos + 8)
                {
                    return true;
                }
            }
        }
        from = found + 1;
    }
    if word_find_ci(message, b"payload too large") || word_find_ci(message, b"request entity too large") {
        return true;
    }
    let mut from = 0;
    while let Some(found) = find_ci_from(message, b"status", from) {
        if boundary_before(message, found) {
            let mut pos = found + 6;
            if message[pos..].starts_with(b" code") {
                pos += 5;
            }
            for skip in 0..=4usize {
                let probe = pos + skip;
                if probe > message.len() || message[pos..probe].iter().any(|byte| is_word(*byte)) {
                    break;
                }
                if message[probe..].starts_with(b"413") && boundary_after(message, probe + 3) {
                    return true;
                }
            }
        }
        from = found + 1;
    }
    let mut from = 0;
    while let Some(found) = find_ci_from(message, b"http", from) {
        if boundary_before(message, found) {
            let mut pos = found + 4;
            if message.get(pos) == Some(&b'/') {
                let mut scan = pos + 1;
                while scan < message.len() && (message[scan].is_ascii_digit() || message[scan] == b'.') {
                    scan += 1;
                }
                if scan > pos + 1 {
                    pos = scan;
                }
            }
            for skip in 0..=4usize {
                let probe = pos + skip;
                if probe > message.len() || message[pos..probe].iter().any(|byte| is_word(*byte)) {
                    break;
                }
                if message[probe..].starts_with(b"413") && boundary_after(message, probe + 3) {
                    return true;
                }
            }
        }
        from = found + 1;
    }
    false
}

fn unit_at(bytes: &[u8], pos: usize) -> Option<(usize, u8)> {
    const UNITS: [&[u8]; 18] = [
        b"days", b"day", b"d", b"hours", b"hour", b"hrs", b"hr", b"h", b"minutes", b"minute", b"mins", b"min", b"m",
        b"seconds", b"second", b"secs", b"sec", b"s",
    ];
    for unit in UNITS {
        if pos + unit.len() <= bytes.len()
            && bytes[pos..pos + unit.len()].eq_ignore_ascii_case(unit)
            && bytes.get(pos + unit.len()).is_none_or(|byte| !byte.is_ascii_alphabetic())
        {
            return Some((pos + unit.len(), unit[0]));
        }
    }
    None
}

fn parse_number_and_unit(bytes: &[u8], mut pos: usize) -> Option<(f64, usize)> {
    let start = pos;
    while pos < bytes.len() && bytes[pos].is_ascii_digit() {
        pos += 1;
    }
    if pos == start {
        return None;
    }
    if pos + 1 < bytes.len() && bytes[pos] == b'.' && bytes[pos + 1].is_ascii_digit() {
        pos += 1;
        while pos < bytes.len() && bytes[pos].is_ascii_digit() {
            pos += 1;
        }
    }
    let amount: f64 = String::from_utf8_lossy(&bytes[start..pos]).parse().ok()?;
    let after_spaces = skip_spaces(bytes, pos);
    let (end, _) = unit_at(bytes, after_spaces)?;
    Some((amount, end))
}

fn unit_multiplier(first: u8) -> f64 {
    match first {
        b'd' => 86_400_000.0,
        b'h' => 3_600_000.0,
        b'm' => 60_000.0,
        _ => 1_000.0,
    }
}

fn named_reset_delay(message: &[u8]) -> Option<f64> {
    let mut from = 0;
    while let Some(found) = find_ci_from(message, b"reset", from) {
        if boundary_before(message, found) {
            let mut pos = found + 5;
            if pos < message.len() && (message[pos] == b's' || message[pos] == b'S') {
                pos += 1;
            }
            if message.get(pos) == Some(&b' ') {
                let after_reset = pos + 1;
                let lead_ok = message[after_reset..].len() >= 3
                    && message[after_reset..after_reset + 2].eq_ignore_ascii_case(b"in")
                    && message.get(after_reset + 2) == Some(&b' ');
                let after_ok = message[after_reset..].len() >= 6
                    && message[after_reset..after_reset + 5].eq_ignore_ascii_case(b"after")
                    && message.get(after_reset + 5) == Some(&b' ');
                let group_start = if lead_ok {
                    Some(after_reset + 3)
                } else if after_ok {
                    Some(after_reset + 6)
                } else {
                    None
                };
                if let Some(mut cursor) = group_start {
                    let mut total = 0.0;
                    let mut parts = 0usize;
                    while let Some((amount, end)) = parse_number_and_unit(message, cursor) {
                        let unit_start = {
                            let mut probe = cursor;
                            while probe < message.len() && message[probe].is_ascii_digit() {
                                probe += 1;
                            }
                            if probe + 1 < message.len() && message[probe] == b'.' {
                                probe += 1;
                                while probe < message.len() && message[probe].is_ascii_digit() {
                                    probe += 1;
                                }
                            }
                            skip_spaces(message, probe)
                        };
                        let first = unit_at(message, unit_start).map_or(b's', |(_, letter)| letter);
                        total += amount * unit_multiplier(first);
                        parts += 1;
                        cursor = end;
                        if cursor < message.len() && message[cursor] == b',' {
                            cursor += 1;
                        }
                        cursor = skip_spaces(message, cursor);
                        if message[cursor..].len() >= 3 && message[cursor..cursor + 3].eq_ignore_ascii_case(b"and") {
                            cursor = skip_spaces(message, cursor + 3);
                        }
                    }
                    if parts > 0 {
                        return Some(total);
                    }
                }
            }
        }
        from = found + 1;
    }
    None
}

fn google_duration_at(message: &[u8], pos: usize) -> Option<(f64, usize)> {
    let mut cursor = pos;
    let mut groups = 0usize;
    let mut total = 0.0;
    let mut last_good: Option<(f64, usize)> = None;
    loop {
        let number_start = cursor;
        while cursor < message.len() && message[cursor].is_ascii_digit() {
            cursor += 1;
        }
        if cursor == number_start {
            break;
        }
        if cursor + 1 < message.len() && message[cursor] == b'.' && message[cursor + 1].is_ascii_digit() {
            cursor += 1;
            while cursor < message.len() && message[cursor].is_ascii_digit() {
                cursor += 1;
            }
        }
        let amount: f64 = String::from_utf8_lossy(&message[number_start..cursor]).parse().ok()?;
        let Some(unit) = message.get(cursor).copied() else {
            break;
        };
        if !matches!(unit, b'h' | b'm' | b's') {
            break;
        }
        total += amount * unit_multiplier(unit);
        groups += 1;
        cursor += 1;
        let lookahead_ok = message
            .get(cursor)
            .is_none_or(|byte| !is_word(*byte) && *byte != b'.');
        if lookahead_ok {
            last_good = Some((total, cursor));
        }
    }
    if groups == 0 {
        return None;
    }
    last_good
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

fn parse_stamp_ms(text: &[u8]) -> Option<i64> {
    if text.len() < 19 {
        return None;
    }
    let digits = |start: usize, count: usize| -> Option<i64> {
        if !digits_at(text, start, count) {
            return None;
        }
        String::from_utf8_lossy(&text[start..start + count]).parse().ok()
    };
    let year = digits(0, 4)?;
    if text.get(4) != Some(&b'-') || text.get(7) != Some(&b'-') || text.get(10) != Some(&b'T') {
        return None;
    }
    let month = digits(5, 2)?;
    let day = digits(8, 2)?;
    if !(1..=12).contains(&month) {
        return None;
    }
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    let days_in_month = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            if leap {
                29
            } else {
                28
            }
        }
    };
    if day < 1 || day > days_in_month {
        return None;
    }
    if !digits_at(text, 11, 2) || text.get(13) != Some(&b':') || !digits_at(text, 14, 2) {
        return None;
    }
    if text.get(16) != Some(&b':') || !digits_at(text, 17, 2) {
        return None;
    }
    let hour = digits(11, 2)?;
    let minute = digits(14, 2)?;
    let second = digits(17, 2)?;
    if hour > 23 || minute > 59 || second > 60 {
        return None;
    }
    let mut pos = 19;
    let mut millis: i64 = 0;
    if text.get(pos) == Some(&b'.') {
        pos += 1;
        let frac_start = pos;
        pos = digits_end(text, pos);
        if pos == frac_start {
            return None;
        }
        let frac = &text[frac_start..pos];
        let mut digits3 = *b"000";
        for (index, byte) in frac.iter().take(3).enumerate() {
            digits3[index] = *byte;
        }
        millis = String::from_utf8_lossy(&digits3).parse().ok()?;
    }
    let offset_ms: i64 = match text.get(pos) {
        Some(b'Z') => {
            pos += 1;
            0
        }
        Some(b'+') | Some(b'-') => {
            let sign: i64 = if text[pos] == b'-' { -1 } else { 1 };
            pos += 1;
            let offset_hour = digits(pos, 2)?;
            pos += 2;
            if text.get(pos) == Some(&b':') {
                pos += 1;
            }
            let offset_minute = digits(pos, 2)?;
            pos += 2;
            sign * (offset_hour * 3600 + offset_minute * 60) * 1000
        }
        _ => return None,
    };
    if pos != text.len() {
        return None;
    }
    let days = days_from_civil(year, month, day);
    Some(((days * 24 + hour) * 60 + minute) * 60_000 + second * 1000 + millis - offset_ms)
}

fn google_reset_delay(message: &[u8], now_ms: i64) -> Result<f64, String> {
    let mut from = 0;
    while let Some(found) = find_from(message, b"quotaResetDelay:", from) {
        if boundary_before(message, found)
            && let Some((delay, _)) = google_duration_at(message, found + 16) {
                return Ok(delay);
            }
        from = found + 1;
    }
    let mut from = 0;
    while let Some(found) = find_from(message, b"quotaResetTimeStamp:", from) {
        if boundary_before(message, found) {
            let start = found + 20;
            let mut end = start;
            while end < message.len() && !is_space(message[end]) && message[end] != b']' {
                end += 1;
            }
            if end > start {
                match parse_stamp_ms(&message[start..end]) {
                    Some(stamp_ms) => return Ok((stamp_ms - now_ms) as f64),
                    None => return Err("invalidRequest".to_string()),
                }
            }
        }
        from = found + 1;
    }
    let mut from = 0;
    while let Some(found) = find_from(message, b"retryDelay:", from) {
        if boundary_before(message, found)
            && let Some((delay, _)) = google_duration_at(message, found + 11) {
                return Ok(delay);
            }
        from = found + 1;
    }
    Ok(0.0)
}

fn is_unreadable_content(message: &[u8]) -> bool {
    if contains_ci(message, b"[unsupported_content_type]") {
        return true;
    }
    for phrase in [
        &b"is not a multimodal model"[..],
        b"multimodal processing is not enabled",
        b"invalid part type",
        b"does not support media type",
        b"image_url is only supported by certain models",
        b"invalid image or video input",
        b"does not support image input",
        b"doesn't support image input",
        "doesn’t support image input".as_bytes(),
        b"that support image input",
    ] {
        if word_find_ci(message, phrase) {
            return true;
        }
    }
    let mut from = 0;
    while let Some(found) = find_ci_from(message, b"content part type \"", from) {
        if boundary_before(message, found) {
            let content_start = found + 19;
            if let Some(close) = find_from(message, b"\"", content_start)
                && message[close..].starts_with(b"\" is not supported") {
                    return true;
                }
        }
        from = found + 1;
    }
    for support_word in [b"support".as_slice(), b"supports", b"accept", b"accepts"] {
        for (_, end) in bounded_occurrences(message, support_word) {
            if message.get(end) == Some(&b' ') {
                for alt in [b"text-only".as_slice(), b"text only", b"only text"] {
                    if message[end + 1..].len() >= alt.len()
                        && message[end + 1..end + 1 + alt.len()].eq_ignore_ascii_case(alt)
                        && boundary_after(message, end + 1 + alt.len())
                    {
                        return true;
                    }
                }
            }
        }
    }
    let mut from = 0;
    while let Some(found) = find_ci_from(message, b"content.type is invalid, allowed values: [", from) {
        if boundary_before(message, found) {
            let mut pos = found + 42;
            if message.get(pos) == Some(&b'\\') {
                pos += 1;
            }
            if matches!(message.get(pos), Some(b'\'') | Some(b'"')) {
                pos += 1;
            }
            if message[pos..].len() >= 4 && message[pos..pos + 4].eq_ignore_ascii_case(b"text") {
                pos += 4;
                if message.get(pos) == Some(&b'\\') {
                    pos += 1;
                }
                if matches!(message.get(pos), Some(b'\'') | Some(b'"')) {
                    pos += 1;
                }
                if message.get(pos) == Some(&b']') {
                    return true;
                }
            }
        }
        from = found + 1;
    }
    false
}

fn pd_op_bracket_balance(request: &Value) -> Result<Value, String> {
    let line = request.get("line").and_then(Value::as_str).unwrap_or("");
    let mut balance: i64 = 0;
    let mut in_string = false;
    let mut escaped = false;
    for character in line.chars() {
        if in_string {
            if escaped {
                escaped = false;
            } else if character == '\\' {
                escaped = true;
            } else if character == '"' {
                in_string = false;
            }
        } else if character == '"' {
            in_string = true;
        } else if character == '{' || character == '[' {
            balance += 1;
        } else if character == '}' || character == ']' {
            balance -= 1;
        }
    }
    let mut result = Map::new();
    result.insert("balance".to_string(), Value::from(balance));
    Ok(Value::Object(result))
}

fn pd2_op_google_reset_delay(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let pick_number = |key: &str| record.get(key).and_then(Value::as_f64);
    let value = match pick_number("quotaMs") {
        Some(ms) => ms,
        None => match pick_number("stampMs") {
            Some(stamp) if stamp.is_finite() => stamp - record.get("nowMs").and_then(Value::as_f64).unwrap_or(0.0),
            _ => pick_number("retryMs").unwrap_or(0.0),
        },
    };
    let mut result = Map::new();
    result.insert("value".to_string(), Value::from(value));
    Ok(Value::Object(result))
}

fn pd2_op_duration_ms(request: &Value) -> Result<Value, String> {
    let text = request.get("text").and_then(Value::as_str).unwrap_or("");
    let chars: Vec<char> = text.chars().collect();
    let unit_ms = |unit: &str| -> f64 {
        match unit.chars().next().map(|character| character.to_lowercase().next().unwrap_or(' ')) {
            Some('d') => 86_400_000.0,
            Some('h') => 3_600_000.0,
            Some('m') => 60_000.0,
            Some('s') => 1_000.0,
            _ => 0.0,
        }
    };
    let units: [&str; 14] = ["days", "day", "hours", "hour", "hrs", "hr", "minutes", "minute", "mins", "min", "seconds", "second", "secs", "sec"];
    let mut total = 0.0f64;
    let mut index = 0usize;
    while index < chars.len() {
        if !chars[index].is_ascii_digit() {
            index += 1;
            continue;
        }
        let start = index;
        while index < chars.len() && chars[index].is_ascii_digit() {
            index += 1;
        }
        if chars.get(index) == Some(&'.') {
            let mut lookahead = index + 1;
            if lookahead < chars.len() && chars[lookahead].is_ascii_digit() {
                index += 1;
                while index < chars.len() && chars[index].is_ascii_digit() {
                    index += 1;
                }
                let _ = &mut lookahead;
            }
        }
        let amount_text: String = chars[start..index].iter().collect();
        let rest: String = chars[index..].iter().collect();
        let trimmed = rest.trim_start();
        let skipped = rest.len() - trimmed.len();
        let lower = trimmed.to_lowercase();
        let mut matched: Option<(String, usize)> = None;
        for candidate in units {
            if let Some(rest) = lower.strip_prefix(candidate) {
                let after = rest.chars().next();
                if after.is_none_or(|character| !character.is_ascii_alphabetic()) {
                    matched = Some((candidate.to_string(), candidate.len()));
                    break;
                }
            }
        }
        let single = match lower.chars().next() {
            Some(character @ ('d' | 'h' | 'm' | 's')) => {
                let after = lower[1..].chars().next();
                if after.is_none_or(|next| !next.is_ascii_alphabetic()) {
                    Some(character.to_string())
                } else {
                    None
                }
            }
            _ => None,
        };
        if matched.is_none() && single.is_none() {
            continue;
        }
        let (unit_word, unit_len) = matched
            .unwrap_or_else(|| (single.clone().unwrap(), 1));
        let next_index = index + skipped + unit_len;
        if let Ok(amount) = amount_text.parse::<f64>() {
            total += amount * unit_ms(&unit_word);
        }
        index = next_index;
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::from(total));
    Ok(Value::Object(result))
}

pub fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "durationMs" => pd2_op_duration_ms(&request),
        "googleResetDelayMs" => pd2_op_google_reset_delay(&request),
        "bracketBalance" => pd_op_bracket_balance(&request),
        "classify" => {
            let message = field_str(&request, "message").unwrap_or("").as_bytes();
            let mut result = Map::new();
            result.insert("subsystem".to_string(), Value::Bool(is_subsystem(message)));
            result.insert("signIn".to_string(), Value::Bool(is_sign_in(message)));
            result.insert(
                "sessionClosing".to_string(),
                Value::Bool(
                    find_from(message, b"session is closing (process scope already reclaimed)", 0)
                        .is_some_and(|found| boundary_before(message, found)),
                ),
            );
            result.insert("kind".to_string(), Value::String(failure_kind(message).to_string()));
            result.insert("telemetry".to_string(), Value::Bool(is_telemetry(message)));
            result.insert("toolCall".to_string(), Value::Bool(is_tool_call(message)));
            result.insert("usageRead".to_string(), Value::Bool(is_usage_read(message)));
            result.insert("acpHandler".to_string(), Value::Bool(is_acp_handler(message)));
            result.insert("ignoredConfig".to_string(), Value::Bool(is_ignored_config(message)));
            Ok(Value::Object(result))
        }
        "classify2" => {
            let message = field_str(&request, "message").unwrap_or("").as_bytes();
            let plan_limit = is_plan_limit(message);
            let balance = is_balance(message);
            let image_too_small = image_span_too_small(message)
                || word_find_ci(message, b"must be larger than factor")
                || word_find_ci(message, b"image length and width do not meet the model restrictions");
            let mut result = Map::new();
            result.insert("glogBelowError".to_string(), Value::Bool(glog_below_error(message)));
            result.insert(
                "rustLogBelowError".to_string(),
                Value::Bool(is_rust_log_below_error(message)),
            );
            result.insert("nodeWarning".to_string(), Value::Bool(is_node_warning(message)));
            result.insert("piWarning".to_string(), Value::Bool(message.starts_with(b"Warning: ")));
            result.insert(
                "piNoOp".to_string(),
                Value::Bool({
                    let trimmed = js_trim(message);
                    trimmed.eq_ignore_ascii_case(b"nothing to compact (session too small)")
                        || trimmed.eq_ignore_ascii_case(b"already compacted")
                }),
            );
            result.insert("contextTooSmall".to_string(), Value::Bool(is_context_too_small(message)));
            result.insert("usageLimit".to_string(), Value::Bool(is_usage_limit(message)));
            result.insert("planLimit".to_string(), Value::Bool(plan_limit));
            result.insert("balance".to_string(), Value::Bool(balance));
            result.insert(
                "workspaceCredits".to_string(),
                Value::Bool(word_find_ci(message, b"workspace is out of credits")),
            );
            result.insert("spentBalance".to_string(), Value::Bool(balance && !plan_limit));
            result.insert("imageTooSmall".to_string(), Value::Bool(image_too_small));
            result.insert("imageTooLarge".to_string(), Value::Bool(image_too_large(message)));
            result.insert(
                "imageUnreadable".to_string(),
                Value::Bool(
                    word_find_ci(message, b"unable to process input image")
                        || find_ci_from(message, b"unable to process input: the file or media data is empty, corrupted, or malformed", 0)
                            .is_some_and(|found| boundary_before(message, found)),
                ),
            );
            result.insert(
                "geminiLicenseRefused".to_string(),
                Value::Bool(
                    word_find_ci(message, b"do not have a valid license")
                        || word_find_ci(message, b"does not have a valid license")
                        || word_find_ci(message, b"don't have a valid license"),
                ),
            );
            result.insert("imageCount".to_string(), Value::Bool(image_count_diagnostic(message)));
            result.insert(
                "requestBodyLimit".to_string(),
                Value::Bool(request_body_limit(message)),
            );
            result.insert(
                "codexAccountSettings".to_string(),
                Value::Bool(
                    word_find_ci(message, b"failed to load workspace requirements")
                        || word_find_ci(message, b"failed to reload workspace requirements"),
                ),
            );
            result.insert(
                "unreadableContent".to_string(),
                Value::Bool(is_unreadable_content(message)),
            );
            Ok(Value::Object(result))
        }
        "resetDelay" => {
            let message = field_str(&request, "message").unwrap_or("").as_bytes();
            let now_ms = request
                .get("nowMs")
                .and_then(Value::as_i64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let delay = match named_reset_delay(message) {
                Some(named) => named,
                None => google_reset_delay(message, now_ms)?,
            };
            let mut result = Map::new();
            if delay > 0.0 {
                result.insert(
                    "delayMs".to_string(),
                    serde_json::Number::from_f64(delay)
                        .map_or(Value::Null, Value::Number),
                );
            } else {
                result.insert("delayMs".to_string(), Value::Null);
            }
            Ok(Value::Object(result))
        }
        "echoFeed" => {
            let record = field_str(&request, "record").ok_or_else(|| "invalidRequest".to_string())?;
            let mut open = request
                .get("open")
                .and_then(Value::as_bool)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut depth = request
                .get("depth")
                .and_then(Value::as_i64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut method: Option<String> = match request.get("method") {
                Some(Value::Null) | None => None,
                Some(Value::String(text)) => Some(text.clone()),
                _ => return Err("invalidRequest".to_string()),
            };
            let mut error: Option<String> = match request.get("error") {
                Some(Value::Null) | None => None,
                Some(Value::String(text)) => Some(text.clone()),
                _ => return Err("invalidRequest".to_string()),
            };
            let bytes = record.as_bytes();
            let start = bytes.starts_with(b"Error handling request")
                && boundary_after(bytes, 22);
            let outcome = if !open && !start {
                "ignored"
            } else {
                if start {
                    open = true;
                    depth = 0;
                    method = None;
                    error = None;
                }
                if let Some((is_method, value)) = parse_field(bytes) {
                    if is_method {
                        if method.is_none() {
                            method = Some(value);
                        }
                    } else if method.is_some() {
                        error = Some(value);
                    }
                }
                depth += bracket_balance(bytes);
                if depth > 0 {
                    "pending"
                } else {
                    open = false;
                    "done"
                }
            };
            let mut result = Map::new();
            result.insert("open".to_string(), Value::Bool(open));
            result.insert("depth".to_string(), Value::Number(depth.into()));
            result.insert(
                "method".to_string(),
                method.map_or(Value::Null, Value::String),
            );
            result.insert("error".to_string(), error.map_or(Value::Null, Value::String));
            result.insert("outcome".to_string(), Value::String(outcome.to_string()));
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_provider_diagnostics_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_provider_diagnostics_next(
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
