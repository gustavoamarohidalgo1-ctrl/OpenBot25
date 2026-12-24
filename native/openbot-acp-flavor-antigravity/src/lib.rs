use fancy_regex::{Captures, Regex};
use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};
use std::sync::OnceLock;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn re(lock: &'static OnceLock<Regex>, pattern: &str) -> &'static Regex {
    lock.get_or_init(|| Regex::new(pattern).expect("valid pattern"))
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

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_bool(value: &Value, key: &str) -> Option<bool> {
    value.get(key).and_then(Value::as_bool)
}

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn nullable_string_result(value: Option<String>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value.map_or(Value::Null, Value::String));
    Ok(Value::Object(result))
}

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn object_or_null_result(value: Option<Map<String, Value>>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value.map_or(Value::Null, Value::Object));
    Ok(Value::Object(result))
}

fn trim_trailing_punct(text: &str) -> &str {
    text.trim_end_matches(['.', ',', ';', ':'])
}

fn account_link(text: &str) -> Option<String> {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = re(
        &PATTERN,
        r#"https://accounts\.google\.com/(?:v[0-9]+/)?signin/[^\s<>"'`)\]}\\]*auth_success_gemini[^\s<>"'`)\]}\\]*"#,
    );
    let found = pattern.find(text).ok()??;
    Some(trim_trailing_punct(found.as_str()).to_string())
}

fn unescape_nested_json(log: &str) -> String {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = re(&PATTERN, r#"\\+(u0026|u003[dD]|/|")"#);
    pattern
        .replace_all(log, |found: &Captures| match &found[1] {
            "u0026" => "&",
            "/" => "/",
            "\"" => "\"",
            _ => "=",
        })
        .into_owned()
}

fn verification_link(text: &str) -> Option<String> {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = re(
        &PATTERN,
        r#"https://accounts\.google\.com/(?:v[0-9]+/)?signin/continue\?[^\s<>"'`)\]}\\]*"#,
    );
    let found = pattern.find(text).ok()??;
    Some(trim_trailing_punct(found.as_str()).to_string())
}

fn verification_required(text: &str) -> bool {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = re(
        &PATTERN,
        r"(^\s*(?:\u{26A0}\u{FE0F}?\s*)?Verification Required\b)|(?:Verification required\. Please complete verification in your browser\b)|(?:Please verify your account in your browser to continue\b)|(?:Verify your account to continue\.)|\bVALIDATION_REQUIRED\b",
    );
    pattern.is_match(text).unwrap_or(false)
}

fn unreadable_history(text: &str) -> bool {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = re(&PATTERN, r"\bcontains invalid UTF-8\b|\bdoes not match to a display_name\b");
    pattern.is_match(text).unwrap_or(false)
}

fn connection_lost_answer(text: &str) -> bool {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = re(&PATTERN, r"^\s*Agent connection was lost and could not be re-established: ");
    pattern.is_match(text).unwrap_or(false)
}

fn api_error_message(text: &str) -> Option<String> {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = re(&PATTERN, r"\bError [0-9]{3}, Message: (.+?), Status: ");
    let captures = pattern.captures(text).ok()??;
    captures.get(1).map(|group| group.as_str().to_string())
}

fn executor_error(text: &str) -> bool {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = re(&PATTERN, r"\bagent executor error: [^\n]+");
    pattern.is_match(text).unwrap_or(false)
}

fn terminated_answer(text: &str) -> bool {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = re(&PATTERN, r"^\s*(?:\u{26A0} )?Agent execution terminated due to error\.?\s*$");
    pattern.is_match(text).unwrap_or(false)
}

const REQUEST_PATTERNS: &[(&str, &str)] = &[
    (
        "error.provider.antigravityLocationUnsupported",
        r"(?i)\bUser location is not supported\b",
    ),
    (
        "error.provider.antigravityLicenseRefused",
        r"(?i)\b(?:do(?:es)? not|don't) have a valid license\b",
    ),
    (
        "error.provider.antigravityModelAtCapacity",
        r"\bMODEL_CAPACITY_EX(?:HAUSTED|CEEDED)\b|\b[Nn]o capacity available for model\b",
    ),
    (
        "error.provider.antigravityQuotaLocked",
        r"(?i)\b(?:individual|third-party) quota reached\b[\s\S]{0,200}?\bresets? in [0-9]",
    ),
    ("error.provider.antigravityQuotaReached", r"(?i)\bquota\b.{0,40}\breached\b"),
    ("error.provider.antigravityRateLimited", r"\bRESOURCE_EXHAUSTED\b"),
    (
        "error.provider.antigravityRateLimited",
        r"(?i)\b(?:status|code|HTTP(?:/[0-9.]+)?)\W{0,4}429\b|\bresource has been exhausted\b|\brate[ _-]?limit|\btoo many requests\b|\bquota\b.{0,40}\b(?:exceeded|exhausted)\b",
    ),
    (
        "error.provider.antigravityModelUnavailable",
        r"(?i)\bmodel\b.{0,60}\b(?:not found|not supported|does not exist|is unavailable|retired|is no longer (?:available|supported))\b|\bunknown model\b|\bmodels/\S+ is not found\b|\b(?:status|code|HTTP(?:/[0-9.]+)?)\W{0,4}410\b",
    ),
    (
        "error.provider.antigravityServiceFailure",
        r"\b(?:UNAVAILABLE|DEADLINE_EXCEEDED)\b",
    ),
    (
        "error.provider.antigravityServiceFailure",
        r"(?i)\b(?:status|code|HTTP(?:/[0-9.]+)?)\W{0,4}50[0-4]\b|\bservice unavailable\b|\boverloaded\b|\bdeadline exceeded\b|\binternal server error\b",
    ),
    (
        "error.provider.antigravitySignInRefused",
        r"(?i)\bRequest had invalid authentication credentials\b",
    ),
    (
        "error.provider.antigravityToolFormatRefused",
        r"\bGenerateContentRequest\.tools\[[0-9]+\]\.function_declarations\[[0-9]+\]\.parameters\b|`[^`]+` functionDeclaration\b",
    ),
    (
        "error.provider.antigravityRequestRejected",
        r"(?i)\bRequest contains an invalid argument\b",
    ),
    (
        "error.provider.antigravityNetwork",
        r"\bconnection reset by peer\b|\bunexpected EOF\b|\bforcibly closed by the remote host\b",
    ),
];

fn request_key(text: &str) -> Option<&'static str> {
    for (key, pattern) in REQUEST_PATTERNS {
        if let Ok(regex) = Regex::new(pattern)
            && regex.is_match(text).unwrap_or(false)
        {
            return Some(key);
        }
    }
    None
}

fn strip_warning_prefix(text: &str) -> &str {
    text.strip_prefix("\n\u{26A0} ").unwrap_or(text)
}

fn consume_js_space(text: &str) -> &str {
    text.trim_start_matches(is_js_space)
}

fn strip_internal_prefix(text: &str) -> &str {
    if let Some(rest) = text.strip_prefix("RequestError:") {
        let rest = consume_js_space(rest);
        if let Some(inner) = rest.strip_prefix("Internal error:") {
            return consume_js_space(inner);
        }
    }
    if let Some(inner) = text.strip_prefix("Internal error:") {
        return consume_js_space(inner);
    }
    text
}

fn mcp_load_failure(text: &str) -> Option<(String, String)> {
    static PATTERN_ONE: OnceLock<Regex> = OnceLock::new();
    static PATTERN_TWO: OnceLock<Regex> = OnceLock::new();
    static FIX_PATTERN: OnceLock<Regex> = OnceLock::new();
    let normalize = |reason: &str| -> String {
        let mut out = String::new();
        let mut in_space = false;
        for ch in reason.chars() {
            if is_js_space(ch) {
                if !in_space {
                    out.push(' ');
                    in_space = true;
                }
            } else {
                out.push(ch);
                in_space = false;
            }
        }
        js_trim(&out).to_string()
    };
    let one = re(
        &PATTERN_ONE,
        r"^\s*(?:\u{26A0} )?The MCP server '([A-Za-z0-9_-]+)' failed to initialize(?:: ([\s\S]*?))?\.? Fix the MCP server\b",
    );
    if let Ok(Some(captures)) = one.captures(text)
        && let Some(name) = captures.get(1)
        && !name.as_str().is_empty()
    {
        let reason_group = captures.get(2).map(|group| group.as_str().to_string());
        let reason = match reason_group {
            Some(reason) if !reason.is_empty() || captures.get(2).is_some() => reason,
            _ => {
                let whole = captures.get(0).map_or("", |group| group.as_str());
                let fix = re(&FIX_PATTERN, r"(?s)\s*Fix the MCP server\b.*$");
                match fix.find(whole) {
                    Ok(Some(found)) => whole[..found.start()].to_string(),
                    _ => whole.to_string(),
                }
            }
        };
        return Some((name.as_str().to_string(), normalize(&reason)));
    }
    let two = re(&PATTERN_TWO, r"\bMCP load failed for ([A-Za-z0-9_-]+): ([\s\S]*)$");
    if let Ok(Some(captures)) = two.captures(text)
        && let Some(name) = captures.get(1)
        && !name.as_str().is_empty()
    {
        let reason = captures.get(2).map_or("", |group| group.as_str());
        return Some((name.as_str().to_string(), normalize(reason)));
    }
    None
}

enum AnswerBranch {
    Verification,
    KeyRefused,
    ConnectionLost,
    Unreadable,
    Key(&'static str),
    TurnStopped,
    Plain,
}

fn answer_branch(text: &str) -> AnswerBranch {
    if account_link(text).is_some() || verification_required(text) {
        return AnswerBranch::Verification;
    }
    static API_KEY: OnceLock<Regex> = OnceLock::new();
    if re(&API_KEY, r"\bAPI key not valid\b|\bAPI_KEY_INVALID\b")
        .is_match(text)
        .unwrap_or(false)
    {
        return AnswerBranch::KeyRefused;
    }
    if connection_lost_answer(text) {
        return AnswerBranch::ConnectionLost;
    }
    if unreadable_history(text) {
        return AnswerBranch::Unreadable;
    }
    if let Some(key) = request_key(text) {
        return AnswerBranch::Key(key);
    }
    if executor_error(text) || terminated_answer(text) {
        return AnswerBranch::TurnStopped;
    }
    AnswerBranch::Plain
}

fn answer_failure(request: &Value) -> Result<Value, String> {
    let answer = field_str(request, "answer").ok_or_else(invalid)?;
    let text = strip_warning_prefix(answer);
    let texts = request.get("texts").ok_or_else(invalid)?;
    let text_of = |key: &str| -> Result<String, String> {
        field_str(texts, key).map(str::to_string).ok_or_else(invalid)
    };
    let mut out = Map::new();
    match answer_branch(text) {
        AnswerBranch::Verification => {
            out.insert("message".to_string(), Value::String(text_of("verificationRequired")?));
            out.insert("key".to_string(), Value::Null);
        }
        AnswerBranch::KeyRefused => {
            out.insert("message".to_string(), Value::String(text_of("keyRefused")?));
            out.insert("key".to_string(), Value::Null);
        }
        AnswerBranch::ConnectionLost => {
            out.insert("message".to_string(), Value::String(text_of("connectionLost")?));
            out.insert("key".to_string(), Value::Null);
        }
        AnswerBranch::Unreadable => {
            let message = api_error_message(text).unwrap_or_else(|| text.to_string());
            out.insert("message".to_string(), Value::String(message));
            out.insert("key".to_string(), Value::Null);
        }
        AnswerBranch::Key(key) => {
            let key_texts = request
                .get("keyTexts")
                .and_then(|value| value.get(key))
                .ok_or_else(invalid)?;
            let message = if key == "error.provider.antigravityNetwork" {
                field_str(key_texts, "network").ok_or_else(invalid)?
            } else if key == "error.provider.antigravityToolFormatRefused" {
                field_str(key_texts, "plain").ok_or_else(invalid)?
            } else if executor_error(text) {
                field_str(key_texts, "detailApi").ok_or_else(invalid)?
            } else {
                field_str(key_texts, "detail").ok_or_else(invalid)?
            };
            out.insert("message".to_string(), Value::String(message.to_string()));
            out.insert("key".to_string(), Value::String(key.to_string()));
        }
        AnswerBranch::TurnStopped => {
            out.insert("message".to_string(), Value::String(text_of("turnStopped")?));
            out.insert("key".to_string(), Value::Null);
        }
        AnswerBranch::Plain => {
            let fallback = field_str(request, "fallbackDetail").ok_or_else(invalid)?;
            out.insert("message".to_string(), Value::String(fallback.to_string()));
            out.insert("key".to_string(), Value::Null);
        }
    }
    Ok(Value::Object(out))
}

fn failure_cause_for_key(key: &str) -> Option<&'static str> {
    match key {
        "error.provider.antigravityQuotaLocked" | "error.provider.antigravityQuotaReached" => Some("usage_limit"),
        "error.provider.antigravityLicenseRefused" => Some("billing"),
        "error.provider.antigravityRateLimited" => Some("rate_limit"),
        "error.provider.antigravityModelUnavailable" => Some("model_not_found"),
        "error.provider.antigravityNetwork" => Some("network"),
        _ => None,
    }
}

fn node_join(parts: &[&str], windows: bool) -> String {
    let separator = if windows { '\\' } else { '/' };
    let mut segments: Vec<&str> = Vec::new();
    let mut absolute = false;
    for (index, part) in parts.iter().enumerate() {
        if part.is_empty() {
            continue;
        }
        let mut rest = *part;
        if index == 0 && (rest.starts_with('/') || (windows && rest.starts_with('\\'))) {
            absolute = true;
        }
        loop {
            if windows {
                rest = rest.strip_prefix('/').or_else(|| rest.strip_prefix('\\')).unwrap_or(rest);
            } else {
                rest = rest.strip_prefix('/').unwrap_or(rest);
            }
            if !(rest.starts_with('/') || (windows && rest.starts_with('\\'))) {
                break;
            }
        }
        for segment in rest.split(['/', '\\']) {
            if segment.is_empty() || segment == "." {
                continue;
            }
            if segment == ".." {
                if segments.last().is_some_and(|last| *last != "..") {
                    segments.pop();
                } else if !absolute {
                    segments.push(segment);
                }
            } else {
                segments.push(segment);
            }
        }
    }
    let joined = segments.join(&separator.to_string());
    if absolute {
        format!("{separator}{joined}")
    } else {
        joined
    }
}

fn flag_value<'a>(argv: &'a [Value], flag: &str) -> Option<&'a str> {
    argv.iter()
        .filter_map(Value::as_str)
        .find(|arg| arg.starts_with(flag))
        .map(|arg| &arg[flag.len()..])
}

fn has_no_item_type(value: Option<&Value>) -> bool {
    match value {
        None => true,
        Some(Value::Bool(_)) => true,
        Some(Value::Array(_)) => true,
        Some(Value::Object(record)) => !record.contains_key("type"),
        Some(_) => false,
    }
}

fn is_array_type(record: &Map<String, Value>) -> bool {
    match record.get("type") {
        Some(Value::String(text)) => text == "array",
        Some(Value::Array(items)) => items.iter().any(|item| item.as_str() == Some("array")),
        _ => false,
    }
}

fn is_untyped_array(value: &Value) -> bool {
    match value.as_object() {
        Some(record) => is_array_type(record) && has_no_item_type(record.get("items")),
        None => false,
    }
}

fn union_branches(record: &Map<String, Value>) -> Vec<&Value> {
    let mut out = Vec::new();
    for key in ["anyOf", "oneOf"] {
        if let Some(Value::Array(items)) = record.get(key) {
            out.extend(items.iter());
        }
    }
    out
}

struct FieldStep {
    key: String,
    index: Option<String>,
}

fn parse_field_path(path: &str) -> Vec<FieldStep> {
    let bytes: Vec<char> = path.chars().collect();
    let mut steps = Vec::new();
    let mut position = 0usize;
    while position < bytes.len() {
        if bytes[position] != '.' {
            position += 1;
            continue;
        }
        let start = position + 1;
        let mut end = start;
        while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == '_') {
            end += 1;
        }
        if end == start {
            position += 1;
            continue;
        }
        let raw_key: String = bytes[start..end].iter().collect();
        let mut key = String::new();
        let key_chars: Vec<char> = raw_key.chars().collect();
        let mut index_at = 0usize;
        while index_at < key_chars.len() {
            if key_chars[index_at] == '_' && index_at + 1 < key_chars.len() && key_chars[index_at + 1].is_ascii_lowercase() {
                key.push(key_chars[index_at + 1].to_ascii_uppercase());
                index_at += 2;
            } else {
                key.push(key_chars[index_at]);
                index_at += 1;
            }
        }
        let mut consumed = end;
        let mut index = None;
        if bytes.get(consumed) == Some(&'[') {
            let mut close = consumed + 1;
            while close < bytes.len() && bytes[close] != ']' {
                close += 1;
            }
            if close < bytes.len() {
                let inner: String = bytes[consumed + 1..close].iter().collect();
                index = Some(inner);
                consumed = close + 1;
            }
        }
        steps.push(FieldStep { key, index });
        position = consumed;
    }
    steps
}

fn field_type(reason: &str) -> Option<String> {
    let rest = reason.strip_prefix("field predicate failed: $type == Type.")?;
    if rest.is_empty() || !rest.chars().all(|ch| ch.is_ascii_alphanumeric() || ch == '_') {
        return None;
    }
    Some(rest.to_lowercase())
}

fn has_refused_field(parameters: &Value, path: &str, reason: &str) -> bool {
    let mut steps = parse_field_path(path);
    let Some(last) = steps.pop() else {
        return false;
    };
    let missing = reason == "missing field";
    let type_name = field_type(reason);
    let mut node: Option<&Value> = Some(parameters);
    let walk: Vec<&FieldStep> = if missing || type_name.is_some() {
        steps.iter().collect()
    } else {
        steps.iter().chain(std::iter::once(&last)).collect()
    };
    for step in walk {
        let Some(record) = node.and_then(Value::as_object) else {
            return false;
        };
        let value = record.get(&step.key);
        node = match &step.index {
            None => value,
            Some(index) => match value {
                Some(Value::Array(items)) => {
                    if !index.is_empty() && index.chars().all(|ch| ch.is_ascii_digit()) {
                        index.parse::<usize>().ok().and_then(|position| items.get(position))
                    } else {
                        None
                    }
                }
                Some(Value::Object(inner)) => inner.get(index),
                _ => None,
            },
        };
    }
    if missing {
        if last.index.is_some() {
            return false;
        }
        let Some(record) = node.and_then(Value::as_object) else {
            return false;
        };
        let value = record.get(&last.key);
        if last.key != "items" {
            return value.is_none();
        }
        if !has_no_item_type(value) {
            return false;
        }
        return is_array_type(record) || union_branches(record).iter().any(|branch| is_untyped_array(branch));
    }
    if let Some(type_name) = type_name {
        if last.index.is_some() {
            return false;
        }
        let Some(record) = node.and_then(Value::as_object) else {
            return false;
        };
        if !record.contains_key(&last.key) {
            return false;
        }
        let node_type = record.get("type");
        let mismatch = node_type != Some(&Value::String(type_name.clone()));
        let in_array = matches!(node_type, Some(Value::Array(items)) if items.iter().any(|item| item.as_str() == Some(type_name.as_str())));
        return mismatch && !in_array;
    }
    if last.key == "enum" && matches!(node, Some(Value::Number(_)) | Some(Value::Bool(_))) {
        return true;
    }
    node == Some(&Value::String(String::new())) || matches!(node, Some(Value::Array(items)) if items.is_empty())
}

fn named_refused_tools(text: &str) -> Vec<String> {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = re(
        &PATTERN,
        r#"\bbuilding toolbox: tool "(mcp_[^"]+)" advertises an invalid parameter schema\b|\bUnable to submit request because `(mcp_[^`]+)` functionDeclaration\b"#,
    );
    let mut out = Vec::new();
    for found in pattern.find_iter(text) {
        let Ok(found) = found else {
            continue;
        };
        let range = found.range();
        if let Ok(Some(captures)) = pattern.captures(&text[range]) {
            let name = captures
                .get(1)
                .map_or("", |group| group.as_str())
                .to_string();
            let second = captures
                .get(2)
                .map_or("", |group| group.as_str())
                .to_string();
            out.push(if name.is_empty() { second } else { name });
        }
    }
    out
}

fn last_prompt_segment(logs: &[Value], session_id: &str) -> Option<String> {
    let prompt = format!("Sending user message to conversation {session_id}");
    for log in logs.iter().filter_map(Value::as_str) {
        let Some(at) = log.rfind(&prompt) else {
            continue;
        };
        let after = at + prompt.len();
        let end = log[after..]
            .find("Sending user message to conversation ")
            .map_or(log.len(), |offset| after + offset);
        return Some(log[at..end].to_string());
    }
    None
}

fn last_match_trim(log: Option<&str>, pattern_text: &str) -> Option<String> {
    let log = log?;
    let pattern = Regex::new(pattern_text).ok()?;
    let mut last: Option<String> = None;
    for found in pattern.find_iter(log) {
        let Ok(found) = found else {
            continue;
        };
        last = Some(js_trim(found.as_str()).to_string());
    }
    last
}

fn shown_failure_detail(text: &str) -> String {
    let characters: Vec<char> = text.chars().collect();
    if characters.len() > 200 {
        let mut clipped: String = characters[..199].iter().collect();
        clipped.push('\u{2026}');
        clipped
    } else {
        text.to_string()
    }
}

fn plan_value(
    key: Option<&str>,
    params: Map<String, Value>,
    text: Option<String>,
    log: Option<String>,
) -> Value {
    let mut out = Map::new();
    out.insert(
        "key".to_string(),
        key.map_or(Value::Null, |value| Value::String(value.to_string())),
    );
    out.insert("params".to_string(), Value::Object(params));
    out.insert("text".to_string(), text.map_or(Value::Null, Value::String));
    out.insert("log".to_string(), log.map_or(Value::Null, Value::String));
    Value::Object(out)
}

fn key_plan(key: &str, param: Option<(&str, String)>) -> Value {
    let mut params = Map::new();
    if let Some((name, value)) = param {
        params.insert(name.to_string(), Value::String(value));
    }
    plan_value(Some(key), params, None, None)
}

fn text_plan(text: String) -> Value {
    plan_value(None, Map::new(), Some(text), None)
}

fn nullable_plan_result(plan: Option<Value>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), plan.unwrap_or(Value::Null));
    Ok(Value::Object(result))
}

fn google_reset_fields(text: &str) -> Vec<String> {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = re(
        &PATTERN,
        r"\bquotaResetDelay:((?:[0-9]+(?:\.[0-9]+)?[hms])+)(?![A-Za-z0-9_.])|\bretryDelay:((?:[0-9]+(?:\.[0-9]+)?[hms])+)(?![A-Za-z0-9_.])|\bquotaResetTimeStamp:([0-9]{4}-[0-9][0-9]-[0-9][0-9]T[^\s\]]+)",
    );
    pattern
        .find_iter(text)
        .flatten()
        .map(|found| found.as_str().to_string())
        .collect()
}

fn network_cause(text: &str) -> String {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = re(
        &PATTERN,
        r"\bconnection reset by peer\b|\bunexpected EOF\b|\bforcibly closed by the remote host\b",
    );
    pattern
        .find(text)
        .ok()
        .flatten()
        .map(|found| found.as_str().to_string())
        .unwrap_or_default()
}

fn with_google_resets(detail: &str, source: &str) -> String {
    let resets: Vec<String> = google_reset_fields(source)
        .into_iter()
        .filter(|field| !detail.contains(field.as_str()))
        .collect();
    if resets.is_empty() {
        detail.to_string()
    } else {
        format!("{detail}\n{}", resets.join(" "))
    }
}

fn request_failure_plan(key: &str, text: &str, log: Option<String>) -> Value {
    let plan = if key == "error.provider.antigravityNetwork" {
        key_plan(key, Some(("cause", network_cause(text))))
    } else if key == "error.provider.antigravityToolFormatRefused" {
        key_plan(key, None)
    } else {
        let detail = with_google_resets(&shown_failure_detail(text), text);
        key_plan(key, Some(("detail", detail)))
    };
    match (plan, log) {
        (Value::Object(mut record), Some(line)) => {
            record.insert("log".to_string(), Value::String(line));
            Value::Object(record)
        }
        (plan, _) => plan,
    }
}

fn turn_failure_message(request: &Value) -> Result<Value, String> {
    let detail = field_str(request, "detail").ok_or_else(invalid)?;
    let is_request = field_bool(request, "isRequestError").unwrap_or(false);
    let plan = if !is_request {
        text_plan(detail.to_string())
    } else {
        let reason = strip_internal_prefix(detail);
        if verification_required(reason) {
            key_plan("error.provider.geminiVerificationRequired", None)
        } else if unreadable_history(reason) || request_key(reason).is_none() {
            text_plan(detail.to_string())
        } else {
            let key = request_key(reason).unwrap_or_default();
            let log = (key == "error.provider.antigravityToolFormatRefused")
                .then(|| format!("Gemini turn failed: {reason}"));
            request_failure_plan(key, reason, log)
        }
    };
    Ok(plan)
}

fn answer_failure_message(request: &Value) -> Result<Value, String> {
    let answer = field_str(request, "answer").ok_or_else(invalid)?;
    let text = strip_warning_prefix(answer);
    let plan = match answer_branch(text) {
        AnswerBranch::Verification => key_plan("error.provider.geminiVerificationRequired", None),
        AnswerBranch::KeyRefused => key_plan("error.provider.geminiKeyRefused", None),
        AnswerBranch::ConnectionLost => {
            key_plan("error.provider.antigravityConnectionLost", None)
        }
        AnswerBranch::Unreadable => text_plan(api_error_message(text).unwrap_or_else(|| text.to_string())),
        AnswerBranch::Key(key) => {
            if key == "error.provider.antigravityNetwork"
                || key == "error.provider.antigravityToolFormatRefused"
            {
                request_failure_plan(key, text, None)
            } else {
                let detail = if executor_error(text) {
                    let api_message = api_error_message(text).unwrap_or_else(|| text.to_string());
                    shown_failure_detail(&api_message)
                } else {
                    shown_failure_detail(text)
                };
                let detail = with_google_resets(&detail, text);
                key_plan(key, Some(("detail", detail)))
            }
        }
        AnswerBranch::TurnStopped => key_plan("error.provider.antigravityTurnStopped", None),
        AnswerBranch::Plain => text_plan(shown_failure_detail(text)),
    };
    Ok(plan)
}

fn saved_key_limit(text: &str, error_state: &str) -> Option<(&'static str, String)> {
    if error_state == "other" {
        return None;
    }
    let reason = strip_internal_prefix(strip_warning_prefix(text));
    if account_link(&reason).is_some()
        || connection_lost_answer(&reason)
        || unreadable_history(&reason)
    {
        return None;
    }
    if request_key(&reason) != Some("error.provider.antigravityRateLimited") {
        return None;
    }
    static ZERO_LIMIT: OnceLock<Regex> = OnceLock::new();
    let pattern = re(&ZERO_LIMIT, r"\blimit:\s*0(?![0-9]|\.[0-9])");
    let kind = if pattern.is_match(&reason).unwrap_or(false) {
        "zero"
    } else {
        "limited"
    };
    Some((kind, reason.to_string()))
}

fn saved_key_limit_plan(request: &Value) -> Result<Value, String> {
    let text = field_str(request, "text").ok_or_else(invalid)?;
    let error_state = field_str(request, "errorState").unwrap_or("");
    let Some((kind, reason)) = saved_key_limit(text, error_state) else {
        return nullable_plan_result(None);
    };
    let key = if kind == "zero" {
        "error.provider.geminiKeyQuotaZero"
    } else {
        "error.provider.geminiKeyRateLimited"
    };
    let detail = shown_failure_detail(&reason);
    nullable_plan_result(Some(key_plan(key, Some(("detail", detail)))))
}

fn quota_detail(text: &str) -> Option<(bool, String)> {
    static CHUNK: OnceLock<Regex> = OnceLock::new();
    static TIMED: OnceLock<Regex> = OnceLock::new();
    let pattern = re(&CHUNK, r"^\s*(?:\u{26A0} )?Usage Limit Reached\n\n([\s\S]*)$");
    let detail = match pattern.captures(text) {
        Ok(Some(captures)) => captures
            .get(1)
            .map(|group| js_trim(group.as_str()).to_string()),
        _ => None,
    }?;
    let timed = re(
        &TIMED,
        r"(?i)\b(?:individual|third-party) quota reached\b[\s\S]{0,200}?\bresets? in [0-9]",
    )
    .is_match(&detail)
    .unwrap_or(false);
    Some((timed, detail))
}

fn quota_plan(request: &Value) -> Result<Value, String> {
    let text = field_str(request, "text").ok_or_else(invalid)?;
    let Some((timed, detail)) = quota_detail(text) else {
        return nullable_plan_result(None);
    };
    let key = if timed {
        "error.provider.antigravityQuotaLocked"
    } else {
        "error.provider.antigravityQuotaReached"
    };
    let shown = shown_failure_detail(&detail);
    nullable_plan_result(Some(key_plan(key, Some(("detail", shown)))))
}

fn refused_field_log_groups(log: &str) -> Result<Vec<(String, Vec<Value>)>, String> {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    let pattern = re(
        &PATTERN,
        r"\bGenerateContentRequest\.tools\[(\d+\]\.function_declarations\[\d+)\]\.parameters((?:\.[A-Za-z0-9_]+(?:\[[^\]]*\])?)*): (missing field|cannot be empty|field predicate failed: \$type == Type\.[A-Za-z0-9_]+)",
    );
    let mut groups: Vec<(String, Vec<Value>)> = Vec::new();
    for capture in pattern.captures_iter(log) {
        let Ok(capture) = capture else {
            continue;
        };
        let place = capture.get(1).map_or("", |m| m.as_str()).to_string();
        let path = capture.get(2).map_or("", |m| m.as_str()).to_string();
        let reason = capture.get(3).map_or("", |m| m.as_str()).to_string();
        let mut field = Map::new();
        field.insert("path".to_string(), Value::String(path));
        field.insert("reason".to_string(), Value::String(reason));
        match groups.iter_mut().find(|(name, _)| *name == place) {
            Some((_, fields)) => fields.push(Value::Object(field)),
            None => groups.push((place, vec![Value::Object(field)])),
        }
    }
    Ok(groups)
}

fn refused_tools(request: &Value) -> Result<Value, String> {
    let log = field_str(request, "log").ok_or_else(invalid)?;
    let entries = request
        .get("entries")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let groups = refused_field_log_groups(log)?;
    let mut tools: Vec<Value> = Vec::new();
    if !groups.is_empty() {
        for entry in entries {
            let server = field_str(entry, "server").ok_or_else(invalid)?;
            let file = field_str(entry, "file").ok_or_else(invalid)?;
            let schema = entry.get("schema").unwrap_or(&Value::Null);
            let parameters = schema
                .as_object()
                .and_then(|record| record.get("parameters"))
                .cloned()
                .unwrap_or(Value::Null);
            let fails = groups.iter().any(|(_, fields)| {
                fields.iter().all(|field| {
                    let path = field_str(field, "path").unwrap_or("");
                    let reason = field_str(field, "reason").unwrap_or("");
                    has_refused_field(&parameters, path, reason)
                })
            });
            if fails {
                let schema_name = schema
                    .as_object()
                    .and_then(|record| record.get("name"))
                    .and_then(Value::as_str);
                let stem = file.strip_suffix(".json").unwrap_or(file);
                let name = schema_name.unwrap_or(stem);
                tools.push(Value::String(format!("mcp_{server}_{name}")));
            }
        }
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Array(tools));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "accountLink" => {
            let text = field_str(&request, "text").ok_or_else(invalid)?;
            nullable_string_result(account_link(text))
        }
        "mcpLoadFailure" => {
            let text = field_str(&request, "text").ok_or_else(invalid)?;
            match mcp_load_failure(text) {
                Some((name, reason)) => {
                    let mut entry = Map::new();
                    entry.insert("name".to_string(), Value::String(name));
                    entry.insert("reason".to_string(), Value::String(reason));
                    object_or_null_result(Some(entry))
                }
                None => object_or_null_result(None),
            }
        }
        "answerFailure" => answer_failure(&request),
        "answerFailureMessage" => answer_failure_message(&request),
        "turnFailureMessage" => turn_failure_message(&request),
        "savedKeyLimitPlan" => saved_key_limit_plan(&request),
        "quotaPlan" => quota_plan(&request),
        "refusedTools" => refused_tools(&request),
        "turnFailureCause" => {
            let answer = field_str(&request, "answer").ok_or_else(invalid)?;
            let text = strip_warning_prefix(answer);
            let result = if mcp_load_failure(text).is_some() {
                None
            } else {
                match answer_branch(text) {
                    AnswerBranch::Key(key) => failure_cause_for_key(key).map(str::to_string),
                    _ => {
                        static NOT_FOUND: OnceLock<Regex> = OnceLock::new();
                        let pattern = re(
                            &NOT_FOUND,
                            r"\bError 404, Message: .+?, Status: (?:NOT_FOUND|404\b)|\bNOT_FOUND \(code 404\)",
                        );
                        if field_bool(&request, "reachedModel").unwrap_or(false)
                            && pattern.is_match(answer).unwrap_or(false)
                        {
                            Some("provider_unavailable".to_string())
                        } else {
                            None
                        }
                    }
                }
            };
            nullable_string_result(result)
        }
        "modelRefused" => {
            let code = request.get("code").and_then(Value::as_f64);
            let message = field_str(&request, "message").unwrap_or("");
            static PATTERN: OnceLock<Regex> = OnceLock::new();
            let pattern = re(&PATTERN, r"^Unknown model ID: \S+$");
            bool_result(
                code == Some(-32602.0) && pattern.is_match(js_trim(message)).unwrap_or(false),
            )
        }
        "savedKeyLimit" => {
            let text = field_str(&request, "text").ok_or_else(invalid)?;
            let error_state = field_str(&request, "errorState").unwrap_or("");
            if error_state == "other" {
                return object_or_null_result(None);
            }
            let reason = strip_internal_prefix(strip_warning_prefix(text));
            if account_link(reason).is_some() || connection_lost_answer(reason) || unreadable_history(reason) {
                return object_or_null_result(None);
            }
            if request_key(reason) != Some("error.provider.antigravityRateLimited") {
                return object_or_null_result(None);
            }
            static ZERO_LIMIT: OnceLock<Regex> = OnceLock::new();
            let pattern = re(&ZERO_LIMIT, r"\blimit:\s*0(?![0-9]|\.[0-9])");
            let kind = if pattern.is_match(reason).unwrap_or(false) {
                "zero"
            } else {
                "limited"
            };
            let mut entry = Map::new();
            entry.insert("kind".to_string(), Value::String(kind.to_string()));
            entry.insert("reason".to_string(), Value::String(reason.to_string()));
            object_or_null_result(Some(entry))
        }
        "requestFailure" => {
            let detail = field_str(&request, "detail").ok_or_else(invalid)?;
            if !field_bool(&request, "isRequestError").unwrap_or(false) {
                let mut entry = Map::new();
                entry.insert("kind".to_string(), Value::String("detail".to_string()));
                entry.insert("reason".to_string(), Value::String(detail.to_string()));
                entry.insert("key".to_string(), Value::Null);
                return Ok(Value::Object(entry));
            }
            let reason = strip_internal_prefix(detail);
            let mut entry = Map::new();
            if verification_required(reason) {
                entry.insert("kind".to_string(), Value::String("verification".to_string()));
                entry.insert("reason".to_string(), Value::String(reason.to_string()));
                entry.insert("key".to_string(), Value::Null);
            } else if unreadable_history(reason) || request_key(reason).is_none() {
                entry.insert("kind".to_string(), Value::String("detail".to_string()));
                entry.insert("reason".to_string(), Value::String(detail.to_string()));
                entry.insert("key".to_string(), Value::Null);
            } else {
                entry.insert("kind".to_string(), Value::String("failure".to_string()));
                entry.insert("reason".to_string(), Value::String(reason.to_string()));
                entry.insert(
                    "key".to_string(),
                    Value::String(request_key(reason).unwrap_or_default().to_string()),
                );
            }
            Ok(Value::Object(entry))
        }
        "requestFailureText" => {
            let key = field_str(&request, "key").ok_or_else(invalid)?;
            let value = if key == "error.provider.antigravityNetwork" {
                field_str(&request, "networkText").ok_or_else(invalid)?
            } else if key == "error.provider.antigravityToolFormatRefused" {
                field_str(&request, "plainText").ok_or_else(invalid)?
            } else {
                field_str(&request, "detailText").ok_or_else(invalid)?
            };
            string_result(value.to_string())
        }
        "geminiHome" => {
            let env_value = field_str(&request, "envValue");
            let homedir = field_str(&request, "homedir").ok_or_else(invalid)?;
            let windows = field_bool(&request, "windows").unwrap_or(false);
            let trimmed = env_value.map(js_trim).unwrap_or("");
            if trimmed.is_empty() {
                string_result(node_join(&[homedir, ".gemini"], windows))
            } else {
                string_result(trimmed.to_string())
            }
        }
        "flagValue" => {
            let argv = request
                .get("argv")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let flag = field_str(&request, "flag").ok_or_else(invalid)?;
            nullable_string_result(flag_value(argv, flag).map(str::to_string))
        }
        "sessionFiles" => {
            let argv = request
                .get("argv")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let session_id = field_str(&request, "sessionId").unwrap_or("");
            static SESSION_ID: OnceLock<Regex> = OnceLock::new();
            let valid = re(
                &SESSION_ID,
                r"(?i)^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$",
            )
            .is_match(session_id)
            .unwrap_or(false);
            let home = flag_value(argv, "--gemini-dir=");
            let app_data = flag_value(argv, "--app-data-dir=");
            let mut files = Vec::new();
            if let (Some(home), Some(app_data)) = (home, app_data)
                && valid
            {
                let windows = field_bool(&request, "windows").unwrap_or(false);
                let root = node_join(&[home, app_data], windows);
                for suffix in [".db", ".db-shm", ".db-wal", ".meta"] {
                    files.push(Value::String(node_join(
                        &[&root, "conversations", &format!("{session_id}{suffix}")],
                        windows,
                    )));
                }
                files.push(Value::String(node_join(&[&root, "brain", session_id], windows)));
                files.push(Value::String(node_join(
                    &[&root, "annotations", &format!("{session_id}.pbtxt")],
                    windows,
                )));
            }
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Array(files));
            Ok(Value::Object(result))
        }
        "namedRefusedTools" => {
            let text = field_str(&request, "text").ok_or_else(invalid)?;
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Value::Array(
                    named_refused_tools(text)
                        .into_iter()
                        .map(Value::String)
                        .collect::<Vec<Value>>(),
                ),
            );
            Ok(Value::Object(result))
        }
        "terminatedAnswer" => {
            let text = field_str(&request, "text").ok_or_else(invalid)?;
            bool_result(terminated_answer(text))
        }
        "lastPromptSegment" => {
            let logs = request
                .get("logs")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let session_id = field_str(&request, "sessionId").ok_or_else(invalid)?;
            nullable_string_result(last_prompt_segment(logs, session_id))
        }
        "lastMatchTrim" => {
            let log = field_str(&request, "log");
            let kind = field_str(&request, "kind").unwrap_or("");
            let pattern = match kind {
                "executor" => r"\bagent executor error: [^\n]+",
                "silent" => r"\bagent executor error: [^\n]+|\bError [0-9]{3}, Message: [^\n]+",
                _ => return Err(invalid()),
            };
            nullable_string_result(last_match_trim(log, pattern))
        }
        "logAccountLink" => {
            let logs = request
                .get("logs")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            static PATTERN: OnceLock<Regex> = OnceLock::new();
            let pattern = re(
                &PATTERN,
                r#"https://accounts\.google\.com/(?:v[0-9]+/)?signin/(?:continue\?|[^\s<>"'`)\]}\\]*auth_success_gemini)[^\s<>"'`)\]}\\]*"#,
            );
            let mut found_link: Option<String> = None;
            for log in logs.iter().filter_map(Value::as_str) {
                if !log.contains("VALIDATION_REQUIRED") {
                    continue;
                }
                let replaced = unescape_nested_json(log);
                let mut last: Option<String> = None;
                for found in pattern.find_iter(&replaced).flatten() {
                    last = Some(trim_trailing_punct(found.as_str()).to_string());
                }
                if last.is_some() {
                    found_link = last;
                    break;
                }
            }
            nullable_string_result(found_link)
        }
        "verificationLink" => {
            let text = field_str(&request, "text").ok_or_else(invalid)?;
            nullable_string_result(verification_link(text))
        }
        "ownNames" => {
            let values = request
                .get("values")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let mut names = Vec::new();
            for value in values {
                if let Some(servers) = value
                    .as_object()
                    .and_then(|record| record.get("mcpServers"))
                    .and_then(Value::as_object)
                {
                    names.extend(servers.keys().cloned());
                }
            }
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Value::Array(names.into_iter().map(Value::String).collect::<Vec<Value>>()),
            );
            Ok(Value::Object(result))
        }
        "hasRefusedField" => {
            let parameters = request.get("parameters").cloned().unwrap_or(Value::Null);
            let path = field_str(&request, "path").ok_or_else(invalid)?;
            let reason = field_str(&request, "reason").ok_or_else(invalid)?;
            bool_result(has_refused_field(&parameters, path, reason))
        }
        "sessionNotFound" => {
            let code = request.get("code").and_then(Value::as_f64);
            let message = field_str(&request, "message").unwrap_or("");
            let session_id = field_str(&request, "sessionId").unwrap_or("");
            let data = request.get("data").and_then(Value::as_object);
            let result = if (code == Some(-32603.0)
                && message.starts_with(&format!("Failed to read session {session_id};")))
                || (code == Some(-32602.0) && message == format!("Session not found: {session_id}"))
            {
                true
            } else {
                match data {
                    None => false,
                    Some(record) => {
                        if code == Some(-32603.0) {
                            field_str(&Value::Object(record.clone()), "details")
                                == Some(format!("Session not found: {session_id}").as_str())
                        } else {
                            code == Some(-32002.0)
                                && (record.get("sessionId").and_then(Value::as_str) == Some(session_id)
                                    || record.get("uri").and_then(Value::as_str)
                                        == Some(format!("session {session_id}").as_str()))
                        }
                    }
                }
            };
            bool_result(result)
        }
        "refusalCause" => nullable_string_result(
            field_bool(&request, "isRefusal")
                .unwrap_or(false)
                .then(|| "usage_limit".to_string()),
        ),
        "quota" => {
            let text = field_str(&request, "text").ok_or_else(invalid)?;
            static CHUNK: OnceLock<Regex> = OnceLock::new();
            static TIMED: OnceLock<Regex> = OnceLock::new();
            let pattern = re(&CHUNK, r"^\s*(?:\u{26A0} )?Usage Limit Reached\n\n([\s\S]*)$");
            let detail = match pattern.captures(text) {
                Ok(Some(captures)) => captures
                    .get(1)
                    .map(|group| js_trim(group.as_str()).to_string()),
                _ => None,
            };
            match detail {
                None => object_or_null_result(None),
                Some(detail) => {
                    let timed = re(
                        &TIMED,
                        r"(?i)\b(?:individual|third-party) quota reached\b[\s\S]{0,200}?\bresets? in [0-9]",
                    )
                    .is_match(&detail)
                    .unwrap_or(false);
                    let mut entry = Map::new();
                    entry.insert(
                        "kind".to_string(),
                        Value::String(if timed { "locked".to_string() } else { "reached".to_string() }),
                    );
                    entry.insert("detail".to_string(), Value::String(detail));
                    object_or_null_result(Some(entry))
                }
            }
        }
        "failedSession" => {
            let line = field_str(&request, "line").ok_or_else(invalid)?;
            static PATTERN: OnceLock<Regex> = OnceLock::new();
            let pattern = re(
                &PATTERN,
                r"\bAntigravity SDK error processing prompt for session (\S+)",
            );
            let found = match pattern.captures(line) {
                Ok(Some(captures)) => captures.get(1).map(|group| group.as_str().to_string()),
                _ => None,
            };
            nullable_string_result(found)
        }
        "retryNotice" => {
            let text = field_str(&request, "text").ok_or_else(invalid)?;
            static PATTERN: OnceLock<Regex> = OnceLock::new();
            let pattern = re(&PATTERN, r"^\n?\u{26A0} API error \(attempt ([0-9]+)\): ");
            let found = match pattern.captures(text) {
                Ok(Some(captures)) => captures
                    .get(1)
                    .and_then(|group| group.as_str().parse::<f64>().ok()),
                _ => None,
            };
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                found
                    .and_then(serde_json::Number::from_f64)
                    .map_or(Value::Null, Value::Number),
            );
            Ok(Value::Object(result))
        }
        "refusedFieldLog" => {
            let log = field_str(&request, "log").ok_or_else(invalid)?;
            let groups = refused_field_log_groups(log)?;
            let groups_value: Vec<Value> = groups
                .into_iter()
                .map(|(place, fields)| Value::Array(vec![Value::String(place), Value::Array(fields)]))
                .collect();
            let mut result = Map::new();
            result.insert("groups".to_string(), Value::Array(groups_value));
            Ok(Value::Object(result))
        }
        "sortFolderNames" => {
            let names = request
                .get("names")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let mut sorted: Vec<String> = names
                .iter()
                .map(|item| item.as_str().map(str::to_string).ok_or_else(invalid))
                .collect::<Result<Vec<_>, String>>()?;
            sorted.sort_by(|left, right| {
                left.encode_utf16()
                    .collect::<Vec<u16>>()
                    .cmp(&right.encode_utf16().collect::<Vec<u16>>())
            });
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Value::Array(sorted.into_iter().map(Value::String).collect()),
            );
            Ok(Value::Object(result))
        }
        "refusedToolName" => {
            let server = field_str(&request, "server").ok_or_else(invalid)?;
            let file = field_str(&request, "file").ok_or_else(invalid)?;
            let schema_name = request.get("schemaName").and_then(Value::as_str);
            let stem = file.strip_suffix(".json").unwrap_or(file);
            let name = schema_name.unwrap_or(stem);
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(format!("mcp_{server}_{name}")));
            Ok(Value::Object(result))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_acp_flavor_antigravity_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_acp_flavor_antigravity_next(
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
