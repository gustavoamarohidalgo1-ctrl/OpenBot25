use regex::Regex;
use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};
use std::sync::OnceLock;







fn service_failure_pattern() -> &'static Regex {
    static VALUE: OnceLock<Regex> = OnceLock::new();
    VALUE.get_or_init(|| Regex::new(r"\bOpenCode service failure\b").expect("service failure pattern"))
}

fn reasoning_effort_pattern() -> &'static Regex {
    static VALUE: OnceLock<Regex> = OnceLock::new();
    VALUE.get_or_init(|| Regex::new(r"(?i)\breasoning[_ .]?effort\b").expect("reasoning effort pattern"))
}

fn reasoning_refusal_pattern() -> &'static Regex {
    static VALUE: OnceLock<Regex> = OnceLock::new();
    VALUE.get_or_init(|| {
        Regex::new(r"(?i)\b(?:does not support|doesn't support|not supported|unsupported|unrecognized|unknown|unexpected|invalid|not allowed|not permitted|must be|should be|expected)\b")
            .expect("reasoning refusal pattern")
    })
}

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn op_bool(record: &Map<String, Value>, name: &str) -> bool {
    record.get(name).and_then(Value::as_bool) == Some(true)
}

fn op_string(record: &Map<String, Value>, name: &str) -> String {
    record.get(name).and_then(Value::as_str).unwrap_or("").to_string()
}

fn op_opt_string(record: &Map<String, Value>, name: &str) -> Option<String> {
    record.get(name).and_then(Value::as_str).map(|text| text.to_string())
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn cached_match(cell: &'static OnceLock<Regex>, pattern: &str, text: &str) -> bool {
    cell.get_or_init(|| Regex::new(pattern).expect("pattern")).is_match(text)
}

fn js_text(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::Number(number)) => number.to_string(),
        Some(_) => "[object Object]".to_string(),
    }
}

const TIMEOUT_RETRY_PATTERN: &str = r"(?i)\btimed out\b";
const TEXT_TOOL_CALL_PATTERN: &str = r"(?:^|\n)[ \t]*(?:<(?:[\w.-]+:|[|｜]DSML[|｜])?(?:function_calls?|tool_calls?|invoke|execute)\b[^>]*>[\s\S]*</(?:[\w.-]+:|[|｜]DSML[|｜])?(?:function_calls?|tool_calls?|invoke|execute)>|<｜tool▁calls▁begin｜>[\s\S]*<｜tool▁calls▁end｜>|\[Assistant tool call\]:[ \t]*[\w.-]+\([\s\S]*\))\s*$";
const OUT_OF_MEMORY_PATTERN: &str = r"(?i)\bout of memory\b|\binsufficient memory\b|\bmemory limit exceeded\b";
const CERTIFICATE_PATTERN: &str =
    r"(?i)\bcertificate\b|_CERT\b|\bCERT_|SELF_SIGNED|UNABLE_TO_VERIFY_LEAF_SIGNATURE";
const NOT_FOUND_PATTERN: &str = r"\bENOTFOUND\b";
const REFUSED_PATTERN: &str = r"\bECONNREFUSED\b|\bConnectionRefused\b|\bECONNRESET\b|\bsocket hang up\b";
const REQUEST_FAILURE_PATTERNS: [(&str, &str); 6] = [
    (
        "error.provider.opencodeBilling",
        r"(?i)\bno payment method\b|\binsufficient (?:account )?(?:funds|balance)\b|\bpayment required\b",
    ),
    (
        "error.provider.opencodeRateLimited",
        r"(?i)\brate[ _-]?limit|\btoo many requests\b",
    ),
    (
        "error.provider.opencodeInvalidUpload",
        r"(?i)\binvalid upload request\b",
    ),
    (
        "error.provider.opencodeModelUnavailable",
        r"(?i)\bmodel[_ ]not[_ ]found\b|\bmodel_not_supported\b|不支持模型",
    ),
    (
        "error.provider.opencodeProviderFailed",
        r"(?i)\binternal server error\b|\bservice unavailable\b|\bendpoint is unavailable\b|\bbad gateway\b|\bgateway time-?out\b|\boverloaded\b|\bupstream request failed\b",
    ),
    (
        "error.provider.opencodeNetwork",
        r"(?i)\b(?:cannot|unable to|could not) connect\b|\bfetch failed\b|\bfailed to fetch\b|\bgetaddrinfo\b|\b(?:ENOTFOUND|EAI_AGAIN|ECONNREFUSED|ECONNRESET|ETIMEDOUT)\b|\bsocket hang up\b",
    ),
];
static TIMEOUT_RETRY_RE: OnceLock<Regex> = OnceLock::new();
static TEXT_TOOL_CALL_RE: OnceLock<Regex> = OnceLock::new();
static OUT_OF_MEMORY_RE: OnceLock<Regex> = OnceLock::new();
static CERTIFICATE_RE: OnceLock<Regex> = OnceLock::new();
static NOT_FOUND_RE: OnceLock<Regex> = OnceLock::new();
static REFUSED_RE: OnceLock<Regex> = OnceLock::new();
static REQUEST_FAILURE_RES: [OnceLock<Regex>; 6] = [const { OnceLock::new() }; 6];

fn connection_failure_kind(message: &str) -> &'static str {
    if cached_match(&CERTIFICATE_RE, CERTIFICATE_PATTERN, message) {
        "certificate"
    } else if cached_match(&NOT_FOUND_RE, NOT_FOUND_PATTERN, message) {
        "notFound"
    } else if cached_match(&REFUSED_RE, REFUSED_PATTERN, message) {
        "refused"
    } else {
        "unknown"
    }
}

fn request_failure_key(reason: &str) -> Option<&'static str> {
    for (index, (key, pattern)) in REQUEST_FAILURE_PATTERNS.iter().enumerate() {
        if cached_match(&REQUEST_FAILURE_RES[index], pattern, reason) {
            return Some(*key);
        }
    }
    None
}

fn timeout_retry(update: &Value) -> bool {
    let Some(record) = update.as_object() else { return false };
    if record.get("sessionUpdate").and_then(Value::as_str) != Some("session_info_update") {
        return false;
    }
    let Some(meta) = record.get("_meta").and_then(Value::as_object) else { return false };
    let Some(retry) = meta.get("opencode/retry") else { return false };
    if retry.is_null() {
        return true;
    }
    let Some(retry_record) = retry.as_object() else { return false };
    let Some(error) = retry_record.get("error").and_then(Value::as_object) else { return false };
    let message = js_text(error.get("message"));
    cached_match(&TIMEOUT_RETRY_RE, TIMEOUT_RETRY_PATTERN, &message)
}

fn finished_compaction(update: &Value) -> Option<String> {
    let record = update.as_object()?;
    if record.get("sessionUpdate").and_then(Value::as_str) != Some("session_info_update") {
        return None;
    }
    let meta = record.get("_meta").and_then(Value::as_object)?;
    let compaction = meta.get("opencode/compaction").and_then(Value::as_object)?;
    if compaction.get("status").and_then(Value::as_str) != Some("completed") {
        return None;
    }
    let message_id = compaction.get("messageId").and_then(Value::as_str)?;
    if message_id.is_empty() {
        return None;
    }
    Some(message_id.to_string())
}

fn retry_update_from_value(update: &Value) -> Option<Value> {
    let record = update.as_object()?;
    if record.get("sessionUpdate").and_then(Value::as_str) != Some("session_info_update") {
        return None;
    }
    let meta = record.get("_meta").and_then(Value::as_object)?;
    let retry = meta.get("opencode/retry").and_then(Value::as_object)?;
    let error = retry.get("error").and_then(Value::as_object)?;
    let attempt_raw = retry.get("attempt").and_then(Value::as_f64)?;
    let error_type = error.get("type").and_then(Value::as_str).unwrap_or("");
    let unreachable = match error_type {
        "provider.internal" | "provider.timeout" => false,
        "provider.transport" => true,
        _ => return None,
    };
    let message = js_text(error.get("message"));
    let attempt = (attempt_raw - 1.0).max(1.0);
    let mut out = Map::new();
    out.insert("attempt".to_string(), Value::from(attempt));
    if unreachable {
        out.insert("cause".to_string(), Value::String("unreachable".to_string()));
        out.insert(
            "connection".to_string(),
            Value::String(connection_failure_kind(&message).to_string()),
        );
    } else if cached_match(&OUT_OF_MEMORY_RE, OUT_OF_MEMORY_PATTERN, &message) {
        out.insert("cause".to_string(), Value::String("outOfMemory".to_string()));
    } else {
        out.insert("cause".to_string(), Value::String("serverError".to_string()));
    }
    Some(Value::Object(out))
}

fn code_op(code: &str) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("code".to_string(), Value::String(code.to_string()));
    Ok(Value::Object(result))
}


fn present_op(record: &Map<String, Value>) -> Result<Value, String> {
    let code = op_string(record, "code");
    let detail = op_string(record, "detail");
    let _ = &detail;
    let reason = op_string(record, "reason");
    let out = |pairs: &[(&str, Value)]| -> Result<Value, String> {
        let mut result = Map::new();
        for (key, value) in pairs {
            result.insert(key.to_string(), value.clone());
        }
        Ok(Value::Object(result))
    };
    let text = |key: &str| -> Result<Value, String> {
        out(&[("kind", Value::String("text".to_string())), ("key", Value::String(key.to_string()))])
    };
    let text_detail = |key: &str| -> Result<Value, String> {
        out(&[
            ("kind", Value::String("text".to_string())),
            ("key", Value::String(key.to_string())),
            ("withDetail", Value::Bool(true)),
        ])
    };
    match code.as_str() {
        "safety" => out(&[
            ("kind", Value::String("text".to_string())),
            ("key", Value::String("error.provider.opencodeSafetyBlocked".to_string())),
            ("logLevel", Value::String("warn".to_string())),
            ("logMessage", Value::String("A model provider's safety rules refused an OpenCode turn.".to_string())),
            ("logDetail", Value::Bool(true)),
        ]),
        "detail" => out(&[("kind", Value::String("detail".to_string()))]),
        "freeLimit" => text("error.provider.opencodeFreeLimit"),
        "keyExpired" => text("error.provider.opencodeKeyExpired"),
        "usageLimit" | "bodyLimit" | "imageDiagnostic" => out(&[("kind", Value::String("redacted".to_string()))]),
        "unreadable" => out(&[
            ("kind", Value::String("redacted".to_string())),
            ("logLevel", Value::String("info".to_string())),
            ("logMessage", Value::String(format!("OpenCode model refused the chat content: {reason}"))),
        ]),
        "invalidOutput" => text_detail("error.provider.opencodeIncompleteReply"),
        "outputLimitEndpoint" => text("error.provider.opencodeOutputLimitEndpoint"),
        "outputLimit" => text("error.provider.opencodeOutputLimit"),
        "reasoningOverlap" => out(&[
            ("kind", Value::String("text".to_string())),
            ("key", Value::String("error.provider.opencodeReasoningOverlap".to_string())),
            ("logLevel", Value::String("info".to_string())),
            ("logMessage", Value::String(format!("OpenCode could not read the model's reasoning stream: {reason}"))),
        ]),
        "outOfMemory" => out(&[
            ("kind", Value::String("text".to_string())),
            ("key", Value::String("error.provider.opencodeOutOfMemory".to_string())),
            ("logLevel", Value::String("warn".to_string())),
            ("logMessage", Value::String("A model server ran out of memory for an OpenCode request.".to_string())),
            ("logReason", Value::Bool(true)),
        ]),
        "contextTooSmall" => out(&[
            ("kind", Value::String("text".to_string())),
            ("key", Value::String("error.provider.opencodeContextTooSmall".to_string())),
            ("logLevel", Value::String("info".to_string())),
            ("logMessage", Value::String(format!("OpenCode request does not fit the model's context window: {reason}"))),
        ]),
        "modelNotServed" => out(&[
            ("kind", Value::String("text".to_string())),
            ("key", Value::String("error.provider.opencodeModelNotServed".to_string())),
            ("logLevel", Value::String("info".to_string())),
            ("logMessage", Value::String(format!("The model provider does not serve this model to the account: {reason}"))),
        ]),
        "providerFailedKey" | "providerFailedDetail" => text_detail("error.provider.opencodeProviderFailed"),
        "endpointConnection" => out(&[("kind", Value::String("endpointConnection".to_string()))]),
        "matched" => match op_opt_string(record, "matchedKey") {
            Some(key) => text_detail(&key),
            None => out(&[("kind", Value::String("detail".to_string()))]),
        },
        "modelUnavailableKey" => text_detail("error.provider.opencodeModelUnavailable"),
        _ => out(&[("kind", Value::String("none".to_string()))]),
    }
}

fn request_failure_op(record: &Map<String, Value>) -> Result<Value, String> {
    if op_bool(record, "safetyRefusal") {
        return code_op("safety");
    }
    if !op_bool(record, "isRequestCode") {
        return code_op("detail");
    }
    let error_name = op_opt_string(record, "errorName");
    if error_name.as_deref() == Some("provider.free-limit") {
        return code_op("freeLimit");
    }
    let detail = op_string(record, "detail");
    let expired = regex::Regex::new(r"(?iu)\bapi key has expired\b[\s\S]*\bopencode console\b")
        .map(|re| re.is_match(&detail))
        .unwrap_or(false);
    if expired {
        return code_op("keyExpired");
    }
    if op_bool(record, "usageLimit") {
        return code_op("usageLimit");
    }
    if op_bool(record, "imageDiagnostic") {
        return code_op("imageDiagnostic");
    }
    if op_bool(record, "unreadable") {
        return code_op("unreadable");
    }
    if error_name.as_deref() == Some("provider.invalid-output") {
        return code_op("invalidOutput");
    }
    if error_name.as_deref() == Some("output-limit") {
        return code_op(if op_bool(record, "hasEndpointHost") { "outputLimitEndpoint" } else { "outputLimit" });
    }
    if op_bool(record, "reasoningOverlap") {
        return code_op("reasoningOverlap");
    }
    if op_bool(record, "outOfMemory") {
        return code_op("outOfMemory");
    }
    if op_bool(record, "contextTooSmall") {
        return code_op("contextTooSmall");
    }
    if op_bool(record, "bodyLimit") {
        return code_op("bodyLimit");
    }
    if op_bool(record, "nvidiaNotServed") {
        return code_op("modelNotServed");
    }
    if op_bool(record, "nvidiaDegraded") {
        return code_op("providerFailedDetail");
    }
    let matched_key = op_opt_string(record, "matchedKey");
    let connection = op_string(record, "connection");
    if op_bool(record, "hasEndpointHost")
        && (matched_key.as_deref() == Some("error.provider.opencodeNetwork")
            || (error_name.as_deref() == Some("provider.transport") && connection != "unknown"))
    {
        return code_op("endpointConnection");
    }
    if matched_key.is_some() {
        return code_op("matched");
    }
    if matches!(error_name.as_deref(), Some("provider.internal") | Some("provider.unknown")) {
        return code_op("providerFailedKey");
    }
    if error_name.as_deref() == Some("provider.no-route") {
        return code_op("modelUnavailableKey");
    }
    code_op("detail")
}

fn failure_cause_op(record: &Map<String, Value>) -> Result<Value, String> {
    if !op_bool(record, "isRequestError") {
        return code_op("");
    }
    if op_bool(record, "keylessRefusal") {
        return code_op("authentication");
    }
    if op_bool(record, "safetyRefusal") {
        return code_op("content_blocked");
    }
    if op_bool(record, "nvidiaNotServed") {
        return code_op("model_not_found");
    }
    if op_bool(record, "nvidiaDegraded") {
        return code_op("provider_unavailable");
    }
    if op_bool(record, "tablePresent") {
        return code_op(&op_string(record, "tableCause"));
    }
    code_op("")
}

fn ao_op_attempt_retry(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let matched = record.get("sessionUpdate").and_then(Value::as_str) == Some("session_info_update")
        && flag("hasMeta")
        && flag("retryIsRecord")
        && flag("attemptIsNumber");
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(matched));
    Ok(Value::Object(result))
}

fn ao_op_retry_update(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let null_result = || {
        let mut result = Map::new();
        result.insert("value".to_string(), Value::Null);
        Ok(Value::Object(result))
    };
    if record.get("sessionUpdate").and_then(Value::as_str) != Some("session_info_update")
        || !flag("hasMeta")
        || !flag("retryIsRecord")
        || !flag("errorIsRecord")
        || record.get("attempt").and_then(Value::as_f64).is_none()
        || !flag("typeFound")
    {
        return null_result();
    }
    let attempt_raw = record.get("attempt").and_then(Value::as_f64).unwrap_or(0.0);
    let attempt = (attempt_raw - 1.0).max(1.0);
    let mut out = Map::new();
    out.insert("attempt".to_string(), Value::from(attempt));
    if flag("unreachable") {
        out.insert("cause".to_string(), Value::String("unreachable".to_string()));
        out.insert("connection".to_string(), Value::String(text_of("connection")));
    } else if flag("outOfMemory") {
        out.insert("cause".to_string(), Value::String("outOfMemory".to_string()));
    } else {
        out.insert("cause".to_string(), Value::String("serverError".to_string()));
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

const NVIDIA_MODEL_NOT_SERVED_PATTERN: &str = r"\bFunction '[^']*': Not found for account\b";
const NVIDIA_MODEL_DEGRADED_PATTERN: &str = r"(?i)\bDEGRADED function cannot be invoked\b";
const NVIDIA_SAFETY_SCREENING_PATTERN: &str = r"(?i)\binput rejected by content safety screening\b";
const CREDENTIALS_REJECTED_PATTERN: &str =
    r"(?i)invalid api key|api key not valid|unauthori[sz]ed|token refresh failed|authentication failed";
const CREDENTIALS_PREFIX_PATTERN: &str = r"^RequestError:\s*Internal error:\s*";
const REASONING_OVERLAP_PATTERN: &str = r"\breasoning start before end\b";
const KEY_EXPIRED_PATTERN: &str = r"(?iu)\bapi key has expired\b[\s\S]*\bopencode console\b";
const FREE_MODEL_SUFFIX_PATTERN: &str = r"(?i)\bfree$";
static NVIDIA_NOT_SERVED_RE: OnceLock<Regex> = OnceLock::new();
static NVIDIA_DEGRADED_RE: OnceLock<Regex> = OnceLock::new();
static NVIDIA_SAFETY_RE: OnceLock<Regex> = OnceLock::new();
static CREDENTIALS_REJECTED_RE: OnceLock<Regex> = OnceLock::new();
static CREDENTIALS_PREFIX_RE: OnceLock<Regex> = OnceLock::new();
static REASONING_OVERLAP_RE: OnceLock<Regex> = OnceLock::new();
static KEY_EXPIRED_RE: OnceLock<Regex> = OnceLock::new();
static FREE_MODEL_SUFFIX_RE: OnceLock<Regex> = OnceLock::new();

fn nullable_string_result(value: Option<String>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        value.map_or(Value::Null, Value::String),
    );
    Ok(Value::Object(result))
}

fn nullable_bool_result(value: Option<bool>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        value.map_or(Value::Null, Value::Bool),
    );
    Ok(Value::Object(result))
}

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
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
    log: Value,
) -> Value {
    let mut out = Map::new();
    out.insert(
        "key".to_string(),
        key.map_or(Value::Null, |value| Value::String(value.to_string())),
    );
    out.insert("params".to_string(), Value::Object(params));
    out.insert("text".to_string(), text.map_or(Value::Null, Value::String));
    out.insert("log".to_string(), log);
    Value::Object(out)
}

fn key_plan(key: &str, params: Map<String, Value>) -> Value {
    plan_value(Some(key), params, None, Value::Null)
}

fn raw_plan(text: String) -> Value {
    plan_value(None, Map::new(), Some(text), Value::Null)
}

fn nullable_plan_result(plan: Option<Value>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), plan.unwrap_or(Value::Null));
    Ok(Value::Object(result))
}

fn detail_param(detail: &str) -> Map<String, Value> {
    let mut params = Map::new();
    params.insert("detail".to_string(), Value::String(detail.to_string()));
    params
}

fn optional_field_str<'a>(record: &'a Map<String, Value>, name: &str) -> Option<&'a str> {
    record.get(name).and_then(Value::as_str)
}

fn attempt_retry_raw(update: &Value) -> bool {
    let Some(record) = update.as_object() else {
        return false;
    };
    if optional_field_str(record, "sessionUpdate") != Some("session_info_update") {
        return false;
    }
    let Some(meta) = record.get("_meta").and_then(Value::as_object) else {
        return false;
    };
    let Some(retry) = meta.get("opencode/retry").and_then(Value::as_object) else {
        return false;
    };
    retry.get("attempt").and_then(Value::as_f64).is_some()
}

fn session_not_found_op(request: &Value) -> Result<Value, String> {
    let code = request.get("code").and_then(Value::as_f64);
    let message = field_str(request, "message").unwrap_or("");
    let session_id = field_str(request, "sessionId").ok_or_else(invalid)?;
    if code != Some(-32602.0) {
        return nullable_bool_result(None);
    }
    let data = request.get("data").and_then(Value::as_object);
    let same_session = data
        .and_then(|record| record.get("sessionId"))
        .and_then(Value::as_str)
        == Some(session_id);
    let not_found = message == format!("Invalid params: session not found: {session_id}");
    let cwd_match = data
        .and_then(|record| record.get("cwd"))
        .and_then(Value::as_str)
        .is_some_and(|cwd| {
            message == format!("Invalid params: session {session_id} does not belong to cwd: {cwd}")
        });
    nullable_bool_result(Some(same_session && (not_found || cwd_match)))
}

fn restore_failure_op(record: &Map<String, Value>) -> Result<Value, String> {
    let is_request = op_bool(record, "isRequestError");
    let code = record.get("code").and_then(Value::as_f64);
    let message = op_string(record, "message");
    let error_name = record.get("errorName").and_then(Value::as_str);
    let method = op_string(record, "method");
    let internal = is_request && code == Some(-32603.0);
    let starting = internal && error_name == Some("ServiceUnavailableError");
    let service = internal && service_failure_pattern().is_match(&message);
    let outcome = if method == "resume" && starting {
        Some("wait-for-start".to_string())
    } else if service {
        Some("list-sessions".to_string())
    } else {
        None
    };
    nullable_string_result(outcome)
}

fn credentials_rejected_plan(record: &Map<String, Value>) -> Result<Value, String> {
    let detail = op_string(record, "detail");
    if !cached_match(&CREDENTIALS_REJECTED_RE, CREDENTIALS_REJECTED_PATTERN, &detail) {
        return nullable_plan_result(None);
    }
    let prefix = CREDENTIALS_PREFIX_RE.get_or_init(|| Regex::new(CREDENTIALS_PREFIX_PATTERN).expect("pattern"));
    let stripped = prefix.replace(&detail, "");
    let shown = shown_failure_detail(&stripped);
    nullable_plan_result(Some(key_plan(
        "error.provider.opencodeCredentialsRejected",
        detail_param(&shown),
    )))
}

fn free_opencode_model(model: &str) -> bool {
    if !model.to_lowercase().starts_with("opencode/") {
        return false;
    }
    let trimmed = model.trim();
    trimmed.to_lowercase() == "opencode/big-pickle"
        || cached_match(&FREE_MODEL_SUFFIX_RE, FREE_MODEL_SUFFIX_PATTERN, trimmed)
}

fn keyless_endpoint_refusal(record: &Map<String, Value>) -> bool {
    let Some(endpoint) = record.get("endpoint").and_then(Value::as_object) else {
        return false;
    };
    if endpoint.get("hasCredentials").and_then(Value::as_bool) == Some(true) {
        return false;
    }
    let is_request = op_bool(record, "isRequestError");
    let code = record.get("code").and_then(Value::as_f64);
    if !is_request || code != Some(-32603.0) {
        return false;
    }
    let Some(data) = record.get("data").and_then(Value::as_object) else {
        return false;
    };
    let error_name = data.get("errorName").and_then(Value::as_str);
    error_name == Some("provider.auth")
        || (error_name == Some("provider.quota")
            && data.get("status").and_then(Value::as_f64) == Some(402.0))
}

fn provider_plan(key: &str, provider: &str) -> Value {
    let mut params = Map::new();
    params.insert("provider".to_string(), Value::String(provider.to_string()));
    key_plan(key, params)
}

fn auth_required_plan(record: &Map<String, Value>) -> Result<Value, String> {
    if !op_bool(record, "isRequestError") {
        return nullable_plan_result(None);
    }
    let code = record.get("code").and_then(Value::as_f64);
    let keyless = keyless_endpoint_refusal(record);
    if code != Some(-32000.0) && !keyless {
        return nullable_plan_result(None);
    }
    if let Some(endpoint) = record.get("endpoint").and_then(Value::as_object) {
        let endpoint_name = endpoint.get("name").and_then(Value::as_str).unwrap_or("");
        let has_credentials = endpoint.get("hasCredentials").and_then(Value::as_bool) == Some(true);
        let key = if has_credentials {
            "error.provider.customEndpointAccessRefused"
        } else {
            "error.provider.customEndpointKeyMissing"
        };
        return nullable_plan_result(Some(provider_plan(key, endpoint_name)));
    }
    let model = record.get("model").and_then(Value::as_str);
    if model.is_some_and(free_opencode_model) {
        return nullable_plan_result(Some(provider_plan("error.provider.opencodeFreeModelRefused", "")));
    }
    let refusal_status = record.get("refusalStatus").and_then(Value::as_f64);
    if op_bool(record, "savedKey") {
        if refusal_status == Some(403.0) {
            return nullable_plan_result(Some(provider_plan("error.provider.opencodeGoRequestRefused", "")));
        }
        let shadowed = op_bool(record, "savedKeyShadowed");
        let key = if shadowed {
            "error.provider.opencodeOwnGoKeyRefused"
        } else {
            "error.provider.opencodeKeyRefused"
        };
        return nullable_plan_result(Some(provider_plan(key, "")));
    }
    let provider = op_string(record, "provider");
    if provider.is_empty() {
        return nullable_plan_result(Some(provider_plan("error.provider.opencodeAuthRequiredUnknown", "")));
    }
    if provider.to_lowercase() == "opencode-go" || !op_bool(record, "providerKeyStored") {
        return nullable_plan_result(Some(provider_plan("error.provider.opencodeAuthRequired", &provider)));
    }
    if refusal_status == Some(401.0) {
        return nullable_plan_result(Some(provider_plan("error.provider.opencodeProviderKeyRefused", &provider)));
    }
    nullable_plan_result(Some(provider_plan("error.provider.opencodeProviderRefused", &provider)))
}

fn failure_cause_table(error_name: &str) -> Option<&'static str> {
    match error_name {
        "provider.auth" => Some("authentication"),
        "provider.rate-limit" => Some("rate_limit"),
        "provider.free-limit"
        | "provider.go-limit"
        | "provider.chatgpt-limit"
        | "provider.quota"
        | "provider.budget-limit"
        | "provider.model-budget-limit" => Some("usage_limit"),
        "provider.transport" => Some("network"),
        "provider.timeout" => Some("timeout"),
        "provider.internal" | "ServiceUnavailableError" => Some("provider_unavailable"),
        "provider.invalid-output" | "output-limit" | "SseError" => Some("provider_internal_error"),
        "provider.invalid-request" | "provider.unsupported-operation" => Some("invalid_request"),
        "provider.no-route" => Some("model_not_found"),
        "permission.rejected" => Some("permission"),
        _ => None,
    }
}

fn failure_cause_result(record: &Map<String, Value>) -> Result<Value, String> {
    if !op_bool(record, "isRequestError") {
        return nullable_string_result(None);
    }
    let code = record.get("code").and_then(Value::as_f64);
    let message = op_string(record, "message");
    let data = record.get("data").and_then(Value::as_object);
    let error_name = data
        .and_then(|value| value.get("errorName"))
        .and_then(Value::as_str);
    let keyless = keyless_endpoint_refusal(record);
    if keyless {
        return nullable_string_result(Some("authentication".to_string()));
    }
    let safety = (op_bool(record, "isRefusal")
        || (code == Some(-32603.0)
            && cached_match(&NVIDIA_SAFETY_RE, NVIDIA_SAFETY_SCREENING_PATTERN, &message)))
        && op_bool(record, "isRequestError");
    if safety {
        return nullable_string_result(Some("content_blocked".to_string()));
    }
    if cached_match(&NVIDIA_NOT_SERVED_RE, NVIDIA_MODEL_NOT_SERVED_PATTERN, &message) {
        return nullable_string_result(Some("model_not_found".to_string()));
    }
    if cached_match(&NVIDIA_DEGRADED_RE, NVIDIA_MODEL_DEGRADED_PATTERN, &message) {
        return nullable_string_result(Some("provider_unavailable".to_string()));
    }
    let cause = error_name.and_then(failure_cause_table).map(str::to_string);
    nullable_string_result(cause)
}

fn plan_log(warn: bool, message: String, detail: bool, reason: bool) -> Value {
    let mut entry = Map::new();
    entry.insert("warn".to_string(), Value::Bool(warn));
    entry.insert("message".to_string(), Value::String(message));
    entry.insert("detail".to_string(), Value::Bool(detail));
    entry.insert("reason".to_string(), Value::Bool(reason));
    Value::Object(entry)
}

fn endpoint_params(name: &str, host: &str, detail: &str) -> Map<String, Value> {
    let mut params = Map::new();
    params.insert("provider".to_string(), Value::String(name.to_string()));
    params.insert("host".to_string(), Value::String(host.to_string()));
    params.insert("detail".to_string(), Value::String(detail.to_string()));
    params
}

fn request_failure_plan(record: &Map<String, Value>) -> Result<Value, String> {
    let is_request = op_bool(record, "isRequestError");
    let code = record.get("code").and_then(Value::as_f64);
    let message = op_string(record, "message");
    let is_request_code = is_request && code == Some(-32603.0);
    let data = record.get("data").and_then(Value::as_object);
    let error_name = if is_request_code {
        data.and_then(|value| value.get("errorName"))
            .and_then(Value::as_str)
            .map(str::to_string)
    } else {
        None
    };
    let detail = op_string(record, "detail");
    let reason = op_string(record, "reason");
    let redacted_reason = op_string(record, "redactedReason");
    let endpoint = record.get("endpoint").and_then(Value::as_object);
    let endpoint_name = endpoint
        .and_then(|value| value.get("name"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let endpoint_host = endpoint
        .and_then(|value| value.get("host"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let has_endpoint_host = !endpoint_host.is_empty();
    let safety_refusal = op_bool(record, "isRefusal")
        || (is_request_code
            && cached_match(&NVIDIA_SAFETY_RE, NVIDIA_SAFETY_SCREENING_PATTERN, &message));
    let matched_key = if is_request_code {
        request_failure_key(&reason)
    } else {
        None
    };
    let connection = if is_request_code {
        connection_failure_kind(&reason)
    } else {
        "unknown"
    };
    let usage_limit = op_bool(record, "usageLimit");
    let image_diagnostic = op_bool(record, "imageDiagnostic");
    let unreadable = op_bool(record, "unreadable");
    let context_too_small = op_bool(record, "contextTooSmall");
    let body_limit = op_bool(record, "bodyLimit");
    let reasoning_overlap = is_request_code
        && cached_match(&REASONING_OVERLAP_RE, REASONING_OVERLAP_PATTERN, &reason);
    let out_of_memory = is_request_code && cached_match(&OUT_OF_MEMORY_RE, OUT_OF_MEMORY_PATTERN, &reason);
    let nvidia_not_served = is_request_code
        && cached_match(&NVIDIA_NOT_SERVED_RE, NVIDIA_MODEL_NOT_SERVED_PATTERN, &reason);
    let nvidia_degraded = is_request_code
        && cached_match(&NVIDIA_DEGRADED_RE, NVIDIA_MODEL_DEGRADED_PATTERN, &reason);
    let shown_detail = shown_failure_detail(&redacted_reason);
    let detail_plan = |key: &str| key_plan(key, detail_param(&shown_detail));
    let mut log = Value::Null;
    let plan = if safety_refusal {
        log = plan_log(
            true,
            "A model provider's safety rules refused an OpenCode turn.".to_string(),
            true,
            false,
        );
        key_plan("error.provider.opencodeSafetyBlocked", Map::new())
    } else if !is_request_code {
        raw_plan(detail.clone())
    } else if error_name.as_deref() == Some("provider.free-limit") {
        key_plan("error.provider.opencodeFreeLimit", Map::new())
    } else if cached_match(&KEY_EXPIRED_RE, KEY_EXPIRED_PATTERN, &detail) {
        key_plan("error.provider.opencodeKeyExpired", Map::new())
    } else if usage_limit || image_diagnostic {
        raw_plan(redacted_reason.clone())
    } else if unreadable {
        log = plan_log(
            false,
            format!("OpenCode model refused the chat content: {reason}"),
            false,
            false,
        );
        raw_plan(redacted_reason.clone())
    } else if error_name.as_deref() == Some("provider.invalid-output") {
        detail_plan("error.provider.opencodeIncompleteReply")
    } else if error_name.as_deref() == Some("output-limit") {
        let key = if has_endpoint_host {
            "error.provider.opencodeOutputLimitEndpoint"
        } else {
            "error.provider.opencodeOutputLimit"
        };
        key_plan(key, Map::new())
    } else if reasoning_overlap {
        log = plan_log(
            false,
            format!("OpenCode could not read the model's reasoning stream: {reason}"),
            false,
            false,
        );
        key_plan("error.provider.opencodeReasoningOverlap", Map::new())
    } else if out_of_memory {
        log = plan_log(
            true,
            "A model server ran out of memory for an OpenCode request.".to_string(),
            false,
            true,
        );
        key_plan("error.provider.opencodeOutOfMemory", Map::new())
    } else if context_too_small {
        log = plan_log(
            false,
            format!("OpenCode request does not fit the model's context window: {reason}"),
            false,
            false,
        );
        key_plan("error.provider.opencodeContextTooSmall", Map::new())
    } else if body_limit {
        raw_plan(redacted_reason.clone())
    } else if nvidia_not_served {
        log = plan_log(
            false,
            format!("The model provider does not serve this model to the account: {reason}"),
            false,
            false,
        );
        key_plan("error.provider.opencodeModelNotServed", Map::new())
    } else if nvidia_degraded {
        detail_plan("error.provider.opencodeProviderFailed")
    } else if has_endpoint_host
        && (matched_key == Some("error.provider.opencodeNetwork")
            || (error_name.as_deref() == Some("provider.transport") && connection != "unknown"))
    {
        let key = match connection {
            "notFound" => "error.provider.customEndpointNotFound",
            "refused" => "error.provider.customEndpointRefused",
            "certificate" => "error.provider.customEndpointCertificate",
            _ => "error.provider.customEndpointUnreachable",
        };
        key_plan(key, endpoint_params(endpoint_name, endpoint_host, &shown_detail))
    } else if let Some(key) = matched_key {
        detail_plan(key)
    } else if matches!(
        error_name.as_deref(),
        Some("provider.internal") | Some("provider.unknown")
    ) {
        detail_plan("error.provider.opencodeProviderFailed")
    } else if error_name.as_deref() == Some("provider.no-route") {
        detail_plan("error.provider.opencodeModelUnavailable")
    } else {
        raw_plan(detail)
    };
    let (key, params, text) = match plan {
        Value::Object(record) => (
            record.get("key").cloned().unwrap_or(Value::Null),
            record.get("params").cloned().unwrap_or_else(|| Value::Object(Map::new())),
            record.get("text").cloned().unwrap_or(Value::Null),
        ),
        _ => (Value::Null, Value::Object(Map::new()), Value::Null),
    };
    let mut result = Map::new();
    result.insert("key".to_string(), key);
    result.insert("params".to_string(), params);
    result.insert("text".to_string(), text);
    result.insert("log".to_string(), log);
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(|| "invalidRequest".to_string())?;
    let op = record.get("op").and_then(Value::as_str).unwrap_or("");
    if op == "timeoutRetry" {
        let matched = record.get("update").is_some_and(timeout_retry);
        return value_result(Value::Bool(matched));
    }
    if op == "finishedCompaction" {
        let message_id = record.get("update").and_then(finished_compaction);
        return value_result(message_id.map_or(Value::Null, Value::String));
    }
    if op == "textToolCallFailure" {
        let answer = record.get("answer").and_then(Value::as_str).unwrap_or("");
        return value_result(Value::Bool(cached_match(
            &TEXT_TOOL_CALL_RE,
            TEXT_TOOL_CALL_PATTERN,
            answer,
        )));
    }
    if op == "connectionFailure" {
        let message = record.get("message").and_then(Value::as_str).unwrap_or("");
        return value_result(Value::String(connection_failure_kind(message).to_string()));
    }
    if op == "requestFailureKey" {
        let reason = record.get("reason").and_then(Value::as_str).unwrap_or("");
        return value_result(request_failure_key(reason).map_or(Value::Null, |key| Value::String(key.to_string())));
    }
    if op == "retryUpdate" {
        let value = record.get("update").and_then(retry_update_from_value);
        return value_result(value.unwrap_or(Value::Null));
    }
    if op == "openCodeRetryUpdate" {
        return ao_op_retry_update(&request);
    }
    if op == "isOpenCodeAttemptRetry" {
        return ao_op_attempt_retry(&request);
    }
    if record.get("op").and_then(Value::as_str) == Some("authRequired") {
        let finish = |descriptor: Value| -> Result<Value, String> {
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(descriptor.to_string()));
            Ok(Value::Object(out))
        };
        let descriptor_key = |name: &str, provider: Option<String>| -> Value {
            match provider {
                Some(text) => serde_json::json!({ "key": name, "provider": text }),
                None => serde_json::json!({ "key": name }),
            }
        };
        if record.get("isRequestError").and_then(Value::as_bool) != Some(true) {
            return Ok(serde_json::json!({ "value": null }));
        }
        let code = record.get("code").and_then(Value::as_i64);
        if code != Some(-32000) && record.get("keylessRefusal").and_then(Value::as_bool) != Some(true) {
            return Ok(serde_json::json!({ "value": null }));
        }
        if let Some(endpoint) = record.get("endpoint").and_then(Value::as_object) {
            let endpoint_name = endpoint.get("name").and_then(Value::as_str).unwrap_or("").to_string();
            let has_credentials = endpoint.get("hasCredentials").and_then(Value::as_bool) == Some(true);
            return finish(descriptor_key(
                if has_credentials { "endpointRefused" } else { "endpointMissing" },
                Some(endpoint_name),
            ));
        }
        let model = record.get("model").and_then(Value::as_str).map(|text| text.to_string());
        if model.as_deref().is_some_and(|text| text.to_lowercase().starts_with("opencode/"))
            && record.get("freeModel").and_then(Value::as_bool) == Some(true)
        {
            return finish(descriptor_key("freeModelRefused", None));
        }
        if record.get("savedKey").and_then(Value::as_bool) == Some(true) {
            if record.get("refusalStatus").and_then(Value::as_i64) == Some(403) {
                return finish(descriptor_key("goRequestRefused", None));
            }
            let shadowed = record.get("savedKeyShadowed").and_then(Value::as_bool) == Some(true);
            return finish(descriptor_key(
                if shadowed { "ownGoKeyRefused" } else { "keyRefused" },
                None,
            ));
        }
        let provider = record.get("provider").and_then(Value::as_str).unwrap_or("").to_string();
        if provider.is_empty() {
            return finish(descriptor_key("authRequiredUnknown", None));
        }
        if provider.to_lowercase() == "opencode-go"
            || record.get("providerKeyStored").and_then(Value::as_bool) != Some(true)
        {
            return finish(descriptor_key("authRequired", Some(provider)));
        }
        if record.get("refusalStatus").and_then(Value::as_i64) == Some(401) {
            return finish(descriptor_key("providerKeyRefused", Some(provider)));
        }
        return finish(descriptor_key("providerRefused", Some(provider)));
    }
    if record.get("op").and_then(Value::as_str) == Some("failurePresent") {
        return value_result(present_op(&record.clone())?);
    }
    if record.get("op").and_then(Value::as_str) == Some("requestFailure") {
        return request_failure_op(&record.clone());
    }
    if record.get("op").and_then(Value::as_str) == Some("failureCause") {
        return failure_cause_op(&record.clone());
    }
    if record.get("op").and_then(Value::as_str) == Some("attemptRetry") {
        let matched = record.get("update").is_some_and(attempt_retry_raw);
        return bool_result(matched);
    }
    if record.get("op").and_then(Value::as_str) == Some("sessionNotFound") {
        return session_not_found_op(&request);
    }
    if record.get("op").and_then(Value::as_str) == Some("restoreFailure") {
        return restore_failure_op(&record.clone());
    }
    let op_name = record.get("op").and_then(Value::as_str);
    if op_name == Some("credentialsRejectedPlan") {
        return credentials_rejected_plan(&record.clone());
    }
    if op_name == Some("authRequiredPlan") {
        return auth_required_plan(&record.clone());
    }
    if op_name == Some("failureCauseResult") {
        return failure_cause_result(&record.clone());
    }
    if op_name == Some("requestFailurePlan") {
        return request_failure_plan(&record.clone());
    }
    if record.get("op").and_then(Value::as_str) != Some("errorFlags") {
        return Err("invalidRequest".to_string());
    }
    let is_request = match record.get("isRequestError") {
        Some(Value::Bool(value)) => *value,
        _ => return Err("invalidRequest".to_string()),
    };
    let code = match record.get("code") {
        Some(Value::Number(value)) => value.as_i64(),
        Some(Value::Null) | None => None,
        Some(_) => return Err("invalidRequest".to_string()),
    };
    let message = match record.get("message") {
        Some(Value::String(value)) => value.as_str(),
        Some(Value::Null) | None => "",
        Some(_) => return Err("invalidRequest".to_string()),
    };
    let error_name = match record.get("errorName") {
        Some(Value::String(value)) => Some(value.as_str()),
        Some(Value::Null) | None => None,
        Some(_) => return Err("invalidRequest".to_string()),
    };
    let internal_code = is_request && code == Some(-32603);
    let reasoning = internal_code
        && reasoning_effort_pattern().is_match(message)
        && reasoning_refusal_pattern().is_match(message);
    let mut flags = Map::new();
    flags.insert(
        "starting".to_string(),
        Value::Bool(internal_code && error_name == Some("ServiceUnavailableError")),
    );
    flags.insert(
        "internalFailure".to_string(),
        Value::Bool(internal_code && message == "Internal error: Internal service failure"),
    );
    flags.insert(
        "serviceFailure".to_string(),
        Value::Bool(internal_code && service_failure_pattern().is_match(message)),
    );
    flags.insert(
        "eventTooLarge".to_string(),
        Value::Bool(internal_code && error_name == Some("SseError")),
    );
    flags.insert(
        "serverLost".to_string(),
        Value::Bool(internal_code && error_name == Some("ServerUnavailable")),
    );
    flags.insert("reasoningEffortRefusal".to_string(), Value::Bool(reasoning));
    Ok(Value::Object(flags))
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_acp_flavor_opencode_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_acp_flavor_opencode_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
