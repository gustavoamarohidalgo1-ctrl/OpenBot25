use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

const BACKOFF_START_MS: f64 = 2_000.0;
const BACKOFF_MAX_MS: f64 = 30_000.0;
const BACKOFF_FACTOR: f64 = 1.8;
const BACKOFF_JITTER: f64 = 0.25;
const FAILING_AFTER_ATTEMPTS: i64 = 12;
const STABLE_MS: f64 = 60_000.0;
const WATCHDOG_SILENCE_MS: f64 = 90_000.0;
const STALL_MS: f64 = 300_000.0;
const STALL_LIMIT: usize = 3;
const STALL_WINDOW_MS: f64 = 3_600_000.0;
const SEND_ATTEMPTS: i64 = 3;
const ECHO_TTL_MS: f64 = 1_200_000.0;
const ECHO_LIMIT: usize = 5_000;
const CHAT_MEMORY_LIMIT: usize = 1_000;
const NO_LID_TTL_MS: f64 = 600_000.0;







fn invalid() -> String {
    "invalidRequest".to_string()
}

fn nullable_int_field(parent: &Value, name: &str) -> Result<Option<i64>, String> {
    match parent.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(number)) => Ok(Some(number.as_i64().ok_or_else(invalid)?)),
        Some(_) => Err(invalid()),
    }
}

fn bool_field(parent: &Value, name: &str) -> Result<bool, String> {
    match parent.get(name) {
        Some(Value::Bool(value)) => Ok(*value),
        _ => Err(invalid()),
    }
}

fn finite_field(parent: &Value, name: &str) -> Result<f64, String> {
    match parent.get(name) {
        Some(Value::Number(number)) => {
            let value = number.as_f64().ok_or_else(invalid)?;
            if value.is_finite() {
                Ok(value)
            } else {
                Err(invalid())
            }
        }
        _ => Err(invalid()),
    }
}

fn text_field<'a>(parent: &'a Value, name: &str) -> Result<&'a str, String> {
    match parent.get(name) {
        Some(Value::String(value)) => Ok(value),
        _ => Err(invalid()),
    }
}

fn nullable_finite_field(parent: &Value, name: &str) -> Result<Option<f64>, String> {
    match parent.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(number)) => {
            let value = number.as_f64().ok_or_else(invalid)?;
            if value.is_finite() {
                Ok(Some(value))
            } else {
                Err(invalid())
            }
        }
        Some(_) => Err(invalid()),
    }
}

fn nullable_text_field<'a>(parent: &'a Value, name: &str) -> Result<Option<&'a str>, String> {
    match parent.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(value)) => Ok(Some(value)),
        Some(_) => Err(invalid()),
    }
}

fn finite_value(value: f64) -> Result<Value, String> {
    if !value.is_finite() {
        return Err(invalid());
    }
    serde_json::Number::from_f64(value)
        .map(Value::Number)
        .ok_or_else(invalid)
}

fn close_decision_for(
    code: Option<i64>,
    pairing: bool,
    restarted_once: bool,
    code_shown: bool,
) -> &'static str {
    if matches!(code, Some(401 | 403 | 411)) {
        "fatal"
    } else if code == Some(440) {
        "replaced"
    } else if code == Some(515) {
        "restart"
    } else if pairing && !code_shown {
        "unreachable"
    } else if pairing && code == Some(408) {
        if restarted_once {
            "timeout"
        } else {
            "restart"
        }
    } else {
        "retry"
    }
}

fn close_decision(request: &Value) -> Result<Value, String> {
    let code = nullable_int_field(request, "code")?;
    let pairing = bool_field(request, "pairing")?;
    let restarted_once = bool_field(request, "restartedOnce")?;
    let code_shown = bool_field(request, "codeShown")?;
    let decision = close_decision_for(code, pairing, restarted_once, code_shown);
    let mut result = Map::new();
    result.insert("decision".to_string(), Value::String(decision.to_string()));
    Ok(Value::Object(result))
}

fn backoff_value(attempt: f64, random: f64) -> Result<f64, String> {
    if !attempt.is_finite() || !random.is_finite() {
        return Err(invalid());
    }
    let grown = BACKOFF_START_MS * BACKOFF_FACTOR.powf(attempt);
    let base = BACKOFF_MAX_MS.min(grown);
    let delay = (base * (1.0 - BACKOFF_JITTER + 2.0 * BACKOFF_JITTER * random)).round();
    if !delay.is_finite() {
        return Err(invalid());
    }
    Ok(delay)
}

fn backoff_delay(request: &Value) -> Result<Value, String> {
    let attempt = finite_field(request, "attempt")?;
    let random = finite_field(request, "random")?;
    let delay = backoff_value(attempt, random)?;
    let number = serde_json::Number::from_f64(delay).ok_or_else(invalid)?;
    let mut result = Map::new();
    result.insert("delay".to_string(), Value::Number(number));
    Ok(Value::Object(result))
}

fn ws_on_key(key: &Value, jid: &str, address: &str) -> Value {
    match key.as_object() {
        Some(entry) if entry.get("remoteJid").and_then(Value::as_str) == Some(jid) => {
            let mut out = entry.clone();
            out.insert("remoteJid".to_string(), Value::String(address.to_string()));
            Value::Object(out)
        }
        _ => key.clone(),
    }
}

fn ws_op_on_address(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let jid = text_of("jid");
    let address = text_of("address");
    let content = record.get("content").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut out = content.clone();
    if !flag("sameAddress") {
        if flag("hasEdit") && flag("editTruthy") {
            if let Some(entry) = content.get("edit") {
                out.insert("edit".to_string(), ws_on_key(entry, &jid, &address));
            }
        } else if flag("hasDelete") {
            if let Some(entry) = content.get("delete") {
                out.insert("delete".to_string(), ws_on_key(entry, &jid, &address));
            }
        } else if flag("hasReact") && flag("reactKeyPresent") {
            if let Some(react) = content.get("react").and_then(Value::as_object) {
                let mut react_out = react.clone();
                if let Some(key) = react.get("key") {
                    react_out.insert("key".to_string(), ws_on_key(key, &jid, &address));
                }
                out.insert("react".to_string(), Value::Object(react_out));
            }
        }
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn ws_op_remember(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let key = record.get("key").and_then(Value::as_str).unwrap_or("").to_string();
    let value = record.get("value").cloned().unwrap_or(Value::Null);
    let mut entries: Vec<Value> = record
        .get("entries")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_array().cloned())
                .filter(|pair| pair.len() == 2)
                .map(Value::Array)
                .collect()
        })
        .unwrap_or_default();
    entries.retain(|pair| pair[0].as_str() != Some(key.as_str()));
    entries.push(Value::Array(vec![Value::String(key), value]));
    let limit = record.get("limit").and_then(Value::as_i64).unwrap_or(0).max(0) as usize;
    if entries.len() > limit {
        entries.remove(0);
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Array(entries));
    Ok(Value::Object(result))
}

fn ws_op_status_code(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let mut result = Map::new();
    let value = if flag("hasOutput") && flag("outputIsObject") && flag("hasStatus") {
        record.get("statusNumber").and_then(Value::as_f64).map(Value::from)
    } else {
        None
    };
    result.insert("value".to_string(), value.unwrap_or(Value::Null));
    Ok(Value::Object(result))
}

fn ws_op_parse_version(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let null_result = || {
        let mut result = Map::new();
        result.insert("value".to_string(), Value::String("null".to_string()));
        Ok(Value::Object(result))
    };
    let Some(text) = record.get("text").and_then(Value::as_str) else {
        return null_result();
    };
    if text.is_empty() {
        return null_result();
    }
    let Ok(parsed) = serde_json::from_str::<Value>(text) else {
        return null_result();
    };
    let Some(items) = parsed.as_array() else {
        return null_result();
    };
    let mut parts: Vec<Value> = Vec::new();
    for index in 0..3 {
        match items.get(index) {
            Some(entry) if entry.as_f64().map_or(false, |number| number.is_finite() && number.fract() == 0.0) => {
                parts.push(entry.clone());
            }
            _ => return null_result(),
        }
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(Value::Array(parts).to_string()));
    Ok(Value::Object(result))
}

fn ws_op_update_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let mut out = Map::new();
    if !flag("socketSame") {
        out.insert("handleQr".to_string(), Value::Bool(false));
        out.insert("openBranch".to_string(), Value::Bool(false));
        out.insert("closeBranch".to_string(), Value::Bool(false));
        out.insert("ignoreSocket".to_string(), Value::Bool(true));
        out.insert("resetAttempt".to_string(), Value::Bool(false));
    } else {
        out.insert("handleQr".to_string(), Value::Bool(flag("hasQr")));
        out.insert("openBranch".to_string(), Value::Bool(flag("connectionOpen")));
        out.insert("closeBranch".to_string(), Value::Bool(flag("connectionClose")));
        out.insert("ignoreSocket".to_string(), Value::Bool(false));
        out.insert(
            "resetAttempt".to_string(),
            Value::Bool(flag("connectionClose") && flag("stableReset")),
        );
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn ws_op_queue_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let code = if flag("pendingPresent") && flag("textOnly") {
        "merge"
    } else if flag("pendingPresent") {
        "flushHand"
    } else if !flag("textOnly") {
        "handOnly"
    } else {
        "createPending"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn ws_op_transport_state(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let mut out = Map::new();
    out.insert(
        "forward".to_string(),
        Value::Bool(flag("mappedPresent") && flag("sinkPresent")),
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn ws_op_transport_initial(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let open = record.get("sessionOpen") == Some(&Value::Bool(true));
    let mut out = Map::new();
    out.insert(
        "initial".to_string(),
        Value::String(if open { "connected" } else { "connecting" }.to_string()),
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn ws_op_transport_upsert(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let code = if flag("fresh") {
        "fresh"
    } else if flag("isAppend") {
        "append"
    } else {
        "skip"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn ws_op_write_limit(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let received = record.get("receivedTotal").and_then(Value::as_f64).unwrap_or(0.0);
    let max_bytes = record.get("maxBytes").and_then(Value::as_f64).unwrap_or(0.0);
    let mut out = Map::new();
    out.insert(
        "exceeds".to_string(),
        Value::Bool(received > max_bytes),
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn ws_op_runtime_open_guard(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let present = record.get("currentPresent") == Some(&Value::Bool(true));
    let mut out = Map::new();
    out.insert(
        "code".to_string(),
        Value::String(if present { "reuse" } else { "create" }.to_string()),
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn ws_op_flush_guard(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let deliver = flag("pendingFound") && flag("sinkPresent");
    let mut out = Map::new();
    out.insert("deliver".to_string(), Value::Bool(deliver));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn ws_op_pair_guard(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let created = record.get("requestCreated") == Some(&Value::Bool(true));
    let mut out = Map::new();
    out.insert(
        "code".to_string(),
        Value::String(if created { "proceed" } else { "ignore" }.to_string()),
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

struct SessionEngine {
    started: bool,
    pairing: bool,
    state: &'static str,
    browser_name: &'static str,
    attempt: i64,
    restarted_once: bool,
    code_shown: bool,
    opened_at: f64,
    socket_opened_at: f64,
    history_sent: bool,
    history_sent_at_open: bool,
    stalls: Vec<f64>,
    echoes: Vec<(String, f64)>,
    post_chats: Vec<(String, String)>,
    no_lid: Vec<(String, f64)>,
}

impl SessionEngine {
    fn new(pairing: bool) -> Self {
        Self {
            started: false,
            pairing,
            state: "stopped",
            browser_name: "OpenBot",
            attempt: 0,
            restarted_once: false,
            code_shown: false,
            opened_at: 0.0,
            socket_opened_at: 0.0,
            history_sent: false,
            history_sent_at_open: false,
            stalls: Vec::new(),
            echoes: Vec::new(),
            post_chats: Vec::new(),
            no_lid: Vec::new(),
        }
    }

    fn remember_echo(&mut self, message_id: String, now: f64) {
        if let Some((_, at)) = self.echoes.iter_mut().find(|(id, _)| id == &message_id) {
            *at = now;
        } else {
            self.echoes.push((message_id, now));
        }
        while self.echoes.len() > ECHO_LIMIT {
            self.echoes.remove(0);
        }
        while self
            .echoes
            .first()
            .is_some_and(|(_, at)| now - at >= ECHO_TTL_MS)
        {
            self.echoes.remove(0);
        }
    }

    fn echo_valid(&self, message_id: &str, now: f64) -> bool {
        self.echoes
            .iter()
            .find(|(id, _)| id == message_id)
            .is_some_and(|(_, at)| now - at < ECHO_TTL_MS)
    }

    fn post_chat(&self, message_id: &str) -> Option<String> {
        self.post_chats
            .iter()
            .find(|(id, _)| id == message_id)
            .map(|(_, address)| address.clone())
    }

    fn no_lid_recent(&self, jid: &str, now: f64) -> bool {
        self.no_lid
            .iter()
            .find(|(id, _)| id == jid)
            .is_some_and(|(_, at)| now - at < NO_LID_TTL_MS)
    }
}

fn remember_pair<T>(entries: &mut Vec<(String, T)>, key: String, value: T, limit: usize) {
    entries.retain(|(entry_key, _)| entry_key != &key);
    entries.push((key, value));
    if entries.len() > limit {
        entries.remove(0);
    }
}

fn session_registry() -> &'static Mutex<HashMap<u64, SessionEngine>> {
    static SESSIONS: OnceLock<Mutex<HashMap<u64, SessionEngine>>> = OnceLock::new();
    SESSIONS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn with_session<F>(request: &Value, action: F) -> Result<Value, String>
where
    F: FnOnce(&mut SessionEngine) -> Result<Value, String>,
{
    let handle = request
        .get("handle")
        .and_then(Value::as_u64)
        .ok_or_else(invalid)?;
    let mut sessions = session_registry().lock().map_err(|_| invalid())?;
    let engine = sessions.get_mut(&handle).ok_or_else(invalid)?;
    action(engine)
}

fn ws_op_session_create(request: &Value) -> Result<Value, String> {
    let pairing = match request.get("pairing") {
        None => false,
        Some(Value::Bool(value)) => *value,
        Some(_) => return Err(invalid()),
    };
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let handle = NEXT.fetch_add(1, Ordering::Relaxed);
    let mut sessions = session_registry().lock().map_err(|_| invalid())?;
    sessions.insert(handle, SessionEngine::new(pairing));
    Ok(json!({ "handle": handle }))
}

fn ws_op_session_start(request: &Value) -> Result<Value, String> {
    let linked = bool_field(request, "linked")?;
    let code_link = bool_field(request, "codeLink")?;
    with_session(request, |engine| {
        if engine.started {
            return Ok(json!({
                "connect": false,
                "state": engine.state,
                "browserName": engine.browser_name
            }));
        }
        engine.started = true;
        engine.history_sent = linked;
        engine.browser_name = if code_link { "Chrome" } else { "OpenBot" };
        engine.attempt = 0;
        engine.stalls.clear();
        engine.state = "connecting";
        Ok(json!({
            "connect": true,
            "state": engine.state,
            "browserName": engine.browser_name
        }))
    })
}

fn ws_op_session_reconnect(request: &Value) -> Result<Value, String> {
    with_session(request, |engine| {
        if !engine.started || engine.state == "logged_out" || engine.state == "replaced" {
            return Ok(json!({ "accepted": false, "state": engine.state }));
        }
        if engine.state == "failing" {
            engine.stalls.clear();
        }
        engine.attempt = 0;
        engine.socket_opened_at = 0.0;
        engine.state = "reconnecting";
        Ok(json!({ "accepted": true, "state": engine.state }))
    })
}

fn ws_op_session_stop(request: &Value) -> Result<Value, String> {
    with_session(request, |engine| {
        engine.started = false;
        engine.socket_opened_at = 0.0;
        engine.state = "stopped";
        Ok(json!({ "state": engine.state }))
    })
}

fn ws_op_session_finish_pairing(request: &Value) -> Result<Value, String> {
    with_session(request, |engine| {
        engine.pairing = false;
        Ok(json!({}))
    })
}

fn status_code_from_error(error: &Value) -> Option<i64> {
    let output = match error {
        Value::Object(object) => object.get("output")?,
        _ => return None,
    };
    let status = match output {
        Value::Object(object) => object.get("statusCode")?,
        _ => return None,
    };
    let value = status.as_f64()?;
    if value.is_finite() && value.fract() == 0.0 {
        status.as_i64()
    } else {
        None
    }
}

fn ws_op_session_update(request: &Value) -> Result<Value, String> {
    let socket_same = bool_field(request, "socketSame")?;
    let has_qr = bool_field(request, "hasQr")?;
    let connection_open = bool_field(request, "connectionOpen")?;
    let connection_close = bool_field(request, "connectionClose")?;
    let linked = bool_field(request, "linked")?;
    let now = finite_field(request, "now")?;
    let code = match request.get("error") {
        None | Some(Value::Null) => None,
        Some(error) => status_code_from_error(error),
    };
    let random = finite_field(request, "random")?;
    with_session(request, |engine| {
        let mut ignore = false;
        let mut handle_qr = false;
        let mut open = false;
        let mut close = false;
        let mut action = "none";
        let mut decision = "";
        let mut delay = 0.0;
        let mut opened_at = engine.opened_at;
        let mut history_sent_at_open = engine.history_sent_at_open;
        if socket_same {
            if has_qr {
                engine.code_shown = true;
                handle_qr = true;
            }
            if connection_open {
                engine.opened_at = now;
                engine.socket_opened_at = now;
                engine.history_sent_at_open = engine.history_sent;
                if linked {
                    engine.history_sent = true;
                }
                engine.state = "open";
                open = true;
                action = "open";
                opened_at = engine.opened_at;
                history_sent_at_open = engine.history_sent_at_open;
            } else if connection_close {
                let stable_reset =
                    engine.socket_opened_at != 0.0 && now - engine.socket_opened_at >= STABLE_MS;
                if stable_reset {
                    engine.attempt = 0;
                }
                engine.socket_opened_at = 0.0;
                let decision_value = close_decision_for(
                    code,
                    engine.pairing && !linked,
                    engine.restarted_once,
                    engine.code_shown,
                );
                decision = decision_value;
                close = true;
                if engine.started {
                    match decision_value {
                        "fatal" => {
                            engine.started = false;
                            engine.state = "logged_out";
                            action = "state";
                        }
                        "replaced" => {
                            engine.started = false;
                            engine.state = "replaced";
                            action = "state";
                        }
                        "timeout" => {
                            engine.started = false;
                            engine.state = "stopped";
                            action = "state";
                        }
                        "unreachable" => {
                            engine.started = false;
                            engine.state = "unreachable";
                            action = "state";
                        }
                        "restart" => {
                            engine.restarted_once = true;
                            engine.state = "reconnecting";
                            action = "connect";
                        }
                        _ => {
                            delay = backoff_value(engine.attempt as f64, random)?;
                            engine.attempt += 1;
                            engine.state = if engine.attempt >= FAILING_AFTER_ATTEMPTS {
                                "failing"
                            } else {
                                "reconnecting"
                            };
                            action = "retry";
                        }
                    }
                }
            }
        } else {
            ignore = true;
        }
        Ok(json!({
            "ignore": ignore,
            "handleQr": handle_qr,
            "open": open,
            "close": close,
            "action": action,
            "decision": decision,
            "code": code.map_or(Value::Null, Value::from),
            "state": engine.state,
            "openedAt": finite_value(opened_at)?,
            "historySentAtOpen": history_sent_at_open,
            "delay": finite_value(delay)?,
            "started": engine.started
        }))
    })
}

fn ws_op_session_watchdog(request: &Value) -> Result<Value, String> {
    let now = finite_field(request, "now")?;
    let last_frame_at = finite_field(request, "lastFrameAt")?;
    let oldest_at = nullable_finite_field(request, "oldestAt")?;
    with_session(request, |engine| {
        if engine.state != "open" {
            return Ok(json!({ "action": "none", "state": engine.state }));
        }
        if now - last_frame_at >= WATCHDOG_SILENCE_MS {
            return Ok(json!({ "action": "silent", "state": engine.state }));
        }
        if engine.history_sent_at_open
            && let Some(oldest) = oldest_at
            && now - oldest >= STALL_MS
        {
            engine.stalls.retain(|at| now - at < STALL_WINDOW_MS);
            engine.stalls.push(now);
            let stop = engine.stalls.len() >= STALL_LIMIT;
            if stop {
                engine.socket_opened_at = 0.0;
                engine.state = "failing";
            }
            return Ok(json!({
                "action": if stop { "stop" } else { "reconnect" },
                "state": engine.state
            }));
        }
        Ok(json!({ "action": "none", "state": engine.state }))
    })
}

fn ws_op_session_send_content(request: &Value) -> Result<Value, String> {
    let jid = text_field(request, "jid")?;
    let address = text_field(request, "address")?;
    let content = request.get("content").cloned().unwrap_or(Value::Null);
    let object = content.as_object().ok_or_else(invalid)?;
    let flags = json!({
        "sameAddress": jid == address,
        "hasEdit": object.contains_key("edit"),
        "editTruthy": object.get("edit").is_some_and(js_truthy),
        "hasDelete": object.contains_key("delete"),
        "hasReact": object.contains_key("react"),
        "reactKeyPresent": object
            .get("react")
            .and_then(Value::as_object)
            .and_then(|value| value.get("key"))
            .is_some_and(js_truthy),
        "jid": jid,
        "address": address,
        "content": content
    });
    let transformed = ws_op_on_address(&flags)?;
    let transformed_content = transformed
        .get("value")
        .cloned()
        .unwrap_or(Value::Null);
    let key = match request.get("quotedKey") {
        None | Some(Value::Null) => Value::Null,
        Some(key) => ws_on_key(key, jid, address),
    };
    let mut value = Map::new();
    value.insert("content".to_string(), transformed_content);
    value.insert("key".to_string(), key);
    Ok(json!({ "value": Value::Object(value) }))
}

fn ws_op_session_remember_echo(request: &Value) -> Result<Value, String> {
    let message_id = text_field(request, "messageId")?.to_string();
    let now = finite_field(request, "now")?;
    with_session(request, |engine| {
        engine.remember_echo(message_id, now);
        Ok(json!({}))
    })
}

fn ws_op_session_is_own_post(request: &Value) -> Result<Value, String> {
    let message_id = text_field(request, "messageId")?;
    let now = finite_field(request, "now")?;
    let has_outbound = bool_field(request, "hasOutbound")?;
    let post_own = bool_field(request, "postOwn")?;
    with_session(request, |engine| {
        let value = engine.echo_valid(message_id, now) || has_outbound || post_own;
        Ok(json!({ "value": value }))
    })
}

fn ws_op_session_post_chat(request: &Value) -> Result<Value, String> {
    let content = request
        .get("content")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let key = match content.get("edit") {
        Some(value) if js_truthy(value) => Some(value),
        _ => {
            if content.contains_key("delete") {
                content.get("delete")
            } else {
                None
            }
        }
    };
    let message_id = key
        .and_then(|value| value.get("id"))
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty());
    with_session(request, |engine| {
        let value = message_id
            .and_then(|id| engine.post_chat(id))
            .map_or(Value::Null, Value::String);
        Ok(json!({ "value": value }))
    })
}

fn js_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|value| value != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

fn ws_op_session_address_lookup(request: &Value) -> Result<Value, String> {
    let jid = text_field(request, "jid")?;
    let is_pn = bool_field(request, "isPn")?;
    let self_same = bool_field(request, "selfSame")?;
    let now = finite_field(request, "now")?;
    with_session(request, |engine| {
        let lookup = is_pn && !self_same && !engine.no_lid_recent(jid, now);
        Ok(json!({ "value": lookup }))
    })
}

fn jid_normalized_user(jid: &str) -> String {
    let Some(separator) = jid.find('@') else {
        return String::new();
    };
    let server = &jid[separator + 1..];
    let user_combined = &jid[..separator];
    let user_agent = user_combined.split(':').next().unwrap_or("");
    let user = user_agent.split('_').next().unwrap_or("");
    let server = if server == "c.us" {
        "s.whatsapp.net"
    } else {
        server
    };
    format!("{user}@{server}")
}

fn ws_op_session_address_result(request: &Value) -> Result<Value, String> {
    let jid = text_field(request, "jid")?;
    let now = finite_field(request, "now")?;
    let lid = nullable_text_field(request, "lid")?;
    let timed_out = bool_field(request, "timedOut")?;
    with_session(request, |engine| {
        if timed_out {
            return Ok(json!({ "address": jid, "warn": true }));
        }
        if let Some(found) = lid
            && !found.is_empty()
            && found.ends_with("@lid")
        {
            return Ok(json!({
                "address": jid_normalized_user(found),
                "warn": false
            }));
        }
        remember_pair(&mut engine.no_lid, jid.to_string(), now, CHAT_MEMORY_LIMIT);
        Ok(json!({ "address": jid, "warn": false }))
    })
}

fn ws_op_session_send_outcome(request: &Value) -> Result<Value, String> {
    let (kind, error) = match request.get("result") {
        Some(Value::String(result)) if result == "timeout" => ("timeout", None),
        Some(Value::String(result)) if result == "closed" => ("closed", None),
        Some(Value::Object(result)) => match result.get("error") {
            Some(Value::String(error)) if !error.is_empty() => ("refused", Some(error.as_str())),
            Some(Value::Null) | None => ("ok", None),
            Some(Value::String(_)) => ("ok", None),
            Some(_) => return Err(invalid()),
        },
        _ => return Err(invalid()),
    };
    let attempt = request
        .get("attempt")
        .and_then(Value::as_i64)
        .ok_or_else(invalid)?;
    let needs_confirmation = bool_field(request, "needsConfirmation")?;
    let socket_same = bool_field(request, "socketSame")?;
    let acks_size = request
        .get("acksSize")
        .and_then(Value::as_u64)
        .ok_or_else(invalid)?;
    let message_id = text_field(request, "messageId")?.to_string();
    let address = text_field(request, "address")?.to_string();
    let is_pn = bool_field(request, "isPn")?;
    with_session(request, |engine| {
        let (action, reconnect, persist) = match kind {
            "timeout" => (
                if needs_confirmation {
                    "unconfirmed"
                } else {
                    "sent"
                },
                socket_same && acks_size == 1,
                true,
            ),
            "closed" => {
                if engine.started {
                    if attempt >= SEND_ATTEMPTS {
                        ("not_confirmed", false, false)
                    } else {
                        ("retry", false, false)
                    }
                } else {
                    ("sent", false, true)
                }
            }
            "refused" => {
                if error.is_none() {
                    return Err(invalid());
                }
                if attempt > 1 {
                    ("not_confirmed", false, false)
                } else {
                    ("refused", false, false)
                }
            }
            "ok" => ("sent", false, true),
            _ => return Err(invalid()),
        };
        if persist && is_pn {
            remember_pair(
                &mut engine.post_chats,
                message_id,
                address,
                CHAT_MEMORY_LIMIT,
            );
        }
        let error_value = error.map_or(Value::Null, |value| Value::String(value.to_string()));
        Ok(json!({
            "action": action,
            "reconnect": reconnect,
            "persist": persist,
            "error": error_value
        }))
    })
}

fn ws_op_socket_config() -> Result<Value, String> {
    Ok(json!({
        "keepAliveIntervalMs": 25_000,
        "connectTimeoutMs": 60_000,
        "defaultQueryTimeoutMs": 60_000,
        "syncFullHistory": false,
        "markOnlineOnConnect": false,
        "emitOwnEvents": false,
        "fireInitQueries": true,
        "generateHighQualityLinkPreview": false
    }))
}

fn ws_op_history_sync_kept(request: &Value) -> Result<Value, String> {
    let sync_type = nullable_int_field(request, "syncType")?;
    let value = matches!(sync_type, Some(0 | 4 | 5));
    Ok(json!({ "value": value }))
}

fn redact_digit_runs(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::new();
    let mut index = 0;
    while index < chars.len() {
        if chars[index].is_ascii_digit() {
            let start = index;
            while index < chars.len() && chars[index].is_ascii_digit() {
                index += 1;
            }
            if index - start >= 5 {
                out.push('…');
            } else {
                for character in &chars[start..index] {
                    out.push(*character);
                }
            }
        } else {
            out.push(chars[index]);
            index += 1;
        }
    }
    out
}

fn ws_op_fixed_text(request: &Value) -> Result<Value, String> {
    let text = text_field(request, "text")?;
    let reason = nullable_text_field(request, "reason")?;
    let combined = match reason {
        Some(value) if !value.is_empty() => format!("{text}: {value}"),
        _ => text.to_string(),
    };
    let redacted = redact_digit_runs(&combined);
    let units: Vec<u16> = redacted.encode_utf16().take(200).collect();
    let value = String::from_utf16_lossy(&units);
    Ok(json!({ "value": value }))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "sessionCreate" => ws_op_session_create(&request),
        "sessionStart" => ws_op_session_start(&request),
        "sessionReconnect" => ws_op_session_reconnect(&request),
        "sessionStop" => ws_op_session_stop(&request),
        "sessionFinishPairing" => ws_op_session_finish_pairing(&request),
        "sessionUpdate" => ws_op_session_update(&request),
        "sessionWatchdog" => ws_op_session_watchdog(&request),
        "sessionSendContent" => ws_op_session_send_content(&request),
        "sessionRememberEcho" => ws_op_session_remember_echo(&request),
        "sessionIsOwnPost" => ws_op_session_is_own_post(&request),
        "sessionPostChat" => ws_op_session_post_chat(&request),
        "sessionAddressLookup" => ws_op_session_address_lookup(&request),
        "sessionAddressResult" => ws_op_session_address_result(&request),
        "sessionSendOutcome" => ws_op_session_send_outcome(&request),
        "socketConfig" => ws_op_socket_config(),
        "historySyncKept" => ws_op_history_sync_kept(&request),
        "fixedText" => ws_op_fixed_text(&request),
        "flushGuard" => ws_op_flush_guard(&request),
        "pairGuard" => ws_op_pair_guard(&request),
        "runtimeOpenGuard" => ws_op_runtime_open_guard(&request),
        "writeLimitDecision" => ws_op_write_limit(&request),
        "transportStateDecision" => ws_op_transport_state(&request),
        "transportInitialState" => ws_op_transport_initial(&request),
        "transportUpsertDecision" => ws_op_transport_upsert(&request),
        "whatsappQueueDecision" => ws_op_queue_decision(&request),
        "updateDecision" => ws_op_update_decision(&request),
        "parseVersion" => ws_op_parse_version(&request),
        "remember" => ws_op_remember(&request),
        "statusCode" => ws_op_status_code(&request),
        "onAddress" => ws_op_on_address(&request),
        "senderPolicy" => {
            let senders = request
                .get("senders")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut names: Vec<Value> = Vec::new();
            let mut groups: Vec<Value> = Vec::new();
            let mut read_only: Vec<Value> = Vec::new();
            let mut every_message: Vec<Value> = Vec::new();
            for sender in senders {
                let id = sender.get("id").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
                let kind = sender.get("kind").and_then(Value::as_str).unwrap_or("");
                let is_read_only = sender.get("readOnly").and_then(Value::as_bool).unwrap_or(false);
                if kind == "contact" {
                    let raw_name = sender.get("name").and_then(Value::as_str).unwrap_or("");
                    let trimmed = raw_name.trim_matches(|ch: char| ch.is_whitespace());
                    let saved = if !trimmed.is_empty() && trimmed.chars().all(|ch| ch.is_ascii_digit()) {
                        ""
                    } else {
                        trimmed
                    };
                    names.push(Value::Array(vec![
                        Value::String(id.to_string()),
                        Value::String(saved.to_string()),
                    ]));
                }
                if kind == "group" {
                    groups.push(Value::String(id.to_string()));
                    if sender.get("everyMessage").and_then(Value::as_bool) == Some(true) && !is_read_only {
                        every_message.push(Value::String(id.to_string()));
                    }
                }
                if is_read_only {
                    read_only.push(Value::String(id.to_string()));
                }
            }
            let mut result = Map::new();
            result.insert("names".to_string(), Value::Array(names));
            result.insert("groups".to_string(), Value::Array(groups));
            result.insert("readOnly".to_string(), Value::Array(read_only));
            result.insert("everyMessage".to_string(), Value::Array(every_message));
            Ok(Value::Object(result))
        }
        "groupList" => {
            let groups = request
                .get("groups")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let name_limit = request
                .get("nameLimit")
                .and_then(Value::as_u64)
                .ok_or_else(|| "invalidRequest".to_string())? as usize;
            let entries: Vec<Value> = groups
                .iter()
                .map(|group| {
                    let id = group.get("id").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
                    let subject = group.get("subject").and_then(Value::as_str).map(|text| text.trim()).filter(|text| !text.is_empty());
                    let name = subject.unwrap_or(id);
                    let mut units: Vec<u16> = name.encode_utf16().take(name_limit).collect();
                    if matches!(units.last(), Some(0xd800..=0xdbff)) {
                        units.pop();
                    }
                    let sliced: Result<String, _> = std::char::decode_utf16(units.iter().copied()).collect();
                    let sliced = sliced.map_err(|_| "invalidRequest".to_string())?;
                    let mut entry = Map::new();
                    entry.insert("id".to_string(), Value::String(id.to_string()));
                    entry.insert("name".to_string(), Value::String(sliced));
                    Ok(Value::Object(entry))
                })
                .collect::<Result<Vec<_>, String>>()?;
            let mut result = Map::new();
            result.insert("groups".to_string(), Value::Array(entries));
            Ok(Value::Object(result))
        }
        "closeDecision" => close_decision(&request),
        "backoffDelay" => backoff_delay(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_whatsapp_session_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_whatsapp_session_next(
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
