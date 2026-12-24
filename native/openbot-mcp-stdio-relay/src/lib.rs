use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char};
use std::sync::{Mutex, OnceLock};

const MAX_BUFFER_SIZE: usize = 10 * 1024 * 1024;
const PROBE_TIMEOUT_MS: u64 = 60_000;
const OUTPUT_DRAIN_MS: u64 = 1_000;
const STOP_GRACE_MS: u64 = 2_000;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn bool_field(value: &Value, key: &str) -> Result<bool, String> {
    value.get(key).and_then(Value::as_bool).ok_or_else(invalid)
}

fn u64_field(value: &Value, key: &str) -> Result<u64, String> {
    value.get(key).and_then(Value::as_u64).ok_or_else(invalid)
}

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn actions_result(actions: Vec<Value>) -> Result<Value, String> {
    Ok(json!({ "actions": actions }))
}

fn is_integer_number(value: &Value) -> bool {
    match value {
        Value::Number(number) => {
            number.as_i64().is_some()
                || number.as_u64().is_some()
                || number.as_f64().map(|value| value.is_finite() && value.fract() == 0.0).unwrap_or(false)
        }
        _ => false,
    }
}

fn is_request_id(value: &Value) -> bool {
    value.is_string() || is_integer_number(value)
}

fn has_only_keys(map: &Map<String, Value>, allowed: &[&str]) -> bool {
    map.keys().all(|key| allowed.contains(&key.as_str()))
}

fn meta_ok(meta: &Value) -> bool {
    let Some(map) = meta.as_object() else {
        return false;
    };
    if let Some(token) = map.get("progressToken") {
        if !token.is_string() && !is_integer_number(token) {
            return false;
        }
    }
    if let Some(task) = map.get("io.modelcontextprotocol/related-task") {
        let Some(task) = task.as_object() else {
            return false;
        };
        if !task.get("taskId").map(Value::is_string).unwrap_or(false) {
            return false;
        }
    }
    true
}

fn params_ok(params: &Value) -> bool {
    let Some(map) = params.as_object() else {
        return false;
    };
    match map.get("_meta") {
        Some(meta) => meta_ok(meta),
        None => true,
    }
}

fn result_ok(result: &Value) -> bool {
    let Some(map) = result.as_object() else {
        return false;
    };
    match map.get("_meta") {
        Some(meta) => meta_ok(meta),
        None => true,
    }
}

fn valid_request(value: &Value) -> bool {
    let Some(map) = value.as_object() else {
        return false;
    };
    if !has_only_keys(map, &["jsonrpc", "id", "method", "params"]) {
        return false;
    }
    if field_str(value, "jsonrpc") != Some("2.0") {
        return false;
    }
    if !map.get("id").map(is_request_id).unwrap_or(false) {
        return false;
    }
    if !map.get("method").map(Value::is_string).unwrap_or(false) {
        return false;
    }
    match map.get("params") {
        Some(params) => params_ok(params),
        None => true,
    }
}

fn valid_notification(value: &Value) -> bool {
    let Some(map) = value.as_object() else {
        return false;
    };
    if !has_only_keys(map, &["jsonrpc", "method", "params"]) {
        return false;
    }
    if field_str(value, "jsonrpc") != Some("2.0") {
        return false;
    }
    if !map.get("method").map(Value::is_string).unwrap_or(false) {
        return false;
    }
    match map.get("params") {
        Some(params) => params_ok(params),
        None => true,
    }
}

fn valid_result_response(value: &Value) -> bool {
    let Some(map) = value.as_object() else {
        return false;
    };
    if !has_only_keys(map, &["jsonrpc", "id", "result"]) {
        return false;
    }
    if field_str(value, "jsonrpc") != Some("2.0") {
        return false;
    }
    if !map.get("id").map(is_request_id).unwrap_or(false) {
        return false;
    }
    map.get("result").map(result_ok).unwrap_or(false)
}

fn valid_error_response(value: &Value) -> bool {
    let Some(map) = value.as_object() else {
        return false;
    };
    if !has_only_keys(map, &["jsonrpc", "id", "error"]) {
        return false;
    }
    if field_str(value, "jsonrpc") != Some("2.0") {
        return false;
    }
    if let Some(id) = map.get("id") {
        if !is_request_id(id) {
            return false;
        }
    }
    let Some(error) = map.get("error").and_then(Value::as_object) else {
        return false;
    };
    if !error.get("code").map(is_integer_number).unwrap_or(false) {
        return false;
    }
    error.get("message").map(Value::is_string).unwrap_or(false)
}

fn is_result_response(value: &Value) -> bool {
    valid_result_response(value)
}

fn is_error_response(value: &Value) -> bool {
    valid_error_response(value)
}

fn response_id(value: &Value) -> Option<&Value> {
    if is_result_response(value) || is_error_response(value) {
        value.get("id").filter(|id| !id.is_null())
    } else {
        None
    }
}

fn normalize_message(value: Value) -> Option<Value> {
    if valid_request(&value) || valid_notification(&value) || valid_result_response(&value) {
        return Some(value);
    }
    if valid_error_response(&value) {
        let mut map = value.as_object().cloned()?;
        let mut error = Map::new();
        if let Some(inner) = map.get("error").and_then(Value::as_object) {
            if let Some(code) = inner.get("code") {
                error.insert("code".to_string(), code.clone());
            }
            if let Some(message) = inner.get("message") {
                error.insert("message".to_string(), message.clone());
            }
            if let Some(data) = inner.get("data") {
                error.insert("data".to_string(), data.clone());
            }
        }
        map.insert("error".to_string(), Value::Object(error));
        return Some(Value::Object(map));
    }
    None
}

fn parse_message_line(line: &str) -> Option<Value> {
    let value: Value = serde_json::from_str(line).ok()?;
    normalize_message(value)
}

fn serialize_frame(message: &Value) -> String {
    let mut frame = serde_json::to_string(message).unwrap_or_default();
    frame.push('\n');
    frame
}

fn client_identity(params: Option<&Value>) -> String {
    let protocol_version = params.and_then(|value| value.get("protocolVersion")).cloned().unwrap_or(Value::Null);
    let capabilities = params.and_then(|value| value.get("capabilities")).cloned().unwrap_or(Value::Null);
    serde_json::to_string(&Value::Array(vec![protocol_version, capabilities])).unwrap_or_else(|_| "[]".to_string())
}

fn with_id(answer: &Value, id: &Value) -> Value {
    let mut map = answer.as_object().cloned().unwrap_or_default();
    map.insert("id".to_string(), id.clone());
    Value::Object(map)
}

fn latin1_bytes(text: &str) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(text.len());
    for character in text.chars() {
        let code = character as u32;
        if code > 255 {
            return Err(invalid());
        }
        out.push(code as u8);
    }
    Ok(out)
}

struct Handshake {
    request: Value,
    reply: Value,
    client: String,
    answer: Option<Value>,
}

struct Output {
    transport: Option<u64>,
    pending: Vec<Value>,
    own: Vec<Value>,
    handshake: Option<Handshake>,
    kept: bool,
    start_settled: bool,
}

struct Entry {
    running: bool,
    initialized: bool,
    output: Output,
    buffer: Vec<u8>,
    timer_armed: bool,
}

struct Transport {
    entry: Option<u64>,
    abandoned: bool,
}

impl Transport {
    fn new() -> Self {
        Self { entry: None, abandoned: false }
    }
}

impl Default for Transport {
    fn default() -> Self {
        Self::new()
    }
}

struct Relay {
    closing: bool,
    starting: Option<u64>,
    next_entry: u64,
    next_transport: u64,
    entries: HashMap<u64, Entry>,
    transports: HashMap<u64, Transport>,
    sessions: HashMap<String, u64>,
}

impl Relay {
    fn new() -> Self {
        Self {
            closing: false,
            starting: None,
            next_entry: 1,
            next_transport: 1,
            entries: HashMap::new(),
            transports: HashMap::new(),
            sessions: HashMap::new(),
        }
    }

    fn create_entry(&mut self, transport: u64) -> u64 {
        let id = self.next_entry;
        self.next_entry += 1;
        self.entries.insert(
            id,
            Entry {
                running: true,
                initialized: false,
                output: Output {
                    transport: Some(transport),
                    pending: Vec::new(),
                    own: Vec::new(),
                    handshake: None,
                    kept: false,
                    start_settled: false,
                },
                buffer: Vec::new(),
                timer_armed: false,
            },
        );
        if let Some(state) = self.transports.get_mut(&transport) {
            state.entry = Some(id);
        }
        id
    }

    fn report_failed_start(&mut self, entry_id: u64, actions: &mut Vec<Value>) {
        let Some(entry) = self.entries.get_mut(&entry_id) else {
            return;
        };
        let answer_is_result = entry
            .output
            .handshake
            .as_ref()
            .and_then(|handshake| handshake.answer.as_ref())
            .map(is_result_response)
            .unwrap_or(false);
        if !entry.output.kept || entry.output.start_settled || answer_is_result {
            return;
        }
        entry.output.start_settled = true;
        actions.push(json!({ "kind": "abandon" }));
    }

    fn keep_starting(&mut self, entry_id: u64, actions: &mut Vec<Value>) -> bool {
        if self.starting.is_some() {
            return false;
        }
        let Some(entry) = self.entries.get_mut(&entry_id) else {
            return false;
        };
        if !entry.running || entry.output.handshake.is_none() {
            return false;
        }
        entry.output.transport = None;
        entry.output.pending.clear();
        entry.output.kept = true;
        let arm = !entry.timer_armed;
        if arm {
            entry.timer_armed = true;
        }
        self.starting = Some(entry_id);
        if arm {
            actions.push(json!({ "kind": "armStartTimer", "entry": entry_id, "ms": PROBE_TIMEOUT_MS }));
        }
        true
    }

    fn adopt_starting(&mut self, transport: u64, request_id: &Value, params: Option<&Value>, actions: &mut Vec<Value>) -> bool {
        let Some(entry_id) = self.starting else {
            return false;
        };
        let matches = self
            .entries
            .get(&entry_id)
            .and_then(|entry| entry.output.handshake.as_ref())
            .map(|handshake| handshake.client == client_identity(params))
            .unwrap_or(false);
        if !matches {
            return false;
        }
        self.starting = None;
        let answer = self
            .entries
            .get(&entry_id)
            .and_then(|entry| entry.output.handshake.as_ref())
            .and_then(|handshake| handshake.answer.clone());
        if let Some(answer) = answer {
            if is_error_response(&answer) {
                actions.push(json!({ "kind": "stop", "entry": entry_id }));
                return false;
            }
        }
        if let Some(entry) = self.entries.get_mut(&entry_id) {
            entry.output.transport = Some(transport);
            let has_answer = entry.output.handshake.as_ref().map(|handshake| handshake.answer.is_some()).unwrap_or(false);
            if let Some(handshake) = entry.output.handshake.as_mut() {
                handshake.reply = request_id.clone();
            }
            if !has_answer {
                entry.output.pending.push(request_id.clone());
            }
        }
        if let Some(state) = self.transports.get_mut(&transport) {
            state.entry = Some(entry_id);
        }
        let forward = self
            .entries
            .get(&entry_id)
            .and_then(|entry| entry.output.handshake.as_ref())
            .and_then(|handshake| handshake.answer.as_ref().map(|answer| with_id(answer, request_id)));
        if let Some(message) = forward {
            actions.push(json!({ "kind": "send", "transport": transport, "message": message }));
        }
        true
    }

    fn end_entry(&mut self, entry_id: u64, stopped_text: &str, actions: &mut Vec<Value>) {
        self.report_failed_start(entry_id, actions);
        let Some(entry) = self.entries.get_mut(&entry_id) else {
            return;
        };
        let own = std::mem::take(&mut entry.output.own);
        if !own.is_empty() {
            actions.push(json!({ "kind": "ownStopped", "ids": own }));
        }
        let transport = entry.output.transport;
        let pending = std::mem::take(&mut entry.output.pending);
        let Some(transport) = transport else {
            return;
        };
        let messages: Vec<Value> = pending
            .iter()
            .map(|id| json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32603, "message": stopped_text } }))
            .collect();
        actions.push(json!({ "kind": "sendClose", "transport": transport, "messages": messages }));
    }

    fn process_stdout(&mut self, entry_id: u64, message: Value, actions: &mut Vec<Value>) {
        if is_result_response(&message) || is_error_response(&message) {
            if let Some(id) = response_id(&message).cloned() {
                let own_position = self
                    .entries
                    .get(&entry_id)
                    .and_then(|entry| entry.output.own.iter().position(|own| own == &id));
                if let Some(position) = own_position {
                    let own_id = self
                        .entries
                        .get_mut(&entry_id)
                        .and_then(|entry| entry.output.own.get(position).cloned());
                    if let Some(own_id) = own_id {
                        if let Some(entry) = self.entries.get_mut(&entry_id) {
                            entry.output.own.remove(position);
                        }
                        actions.push(json!({ "kind": "ownAnswer", "id": own_id, "answer": message }));
                        return;
                    }
                }
                if let Some(entry) = self.entries.get_mut(&entry_id) {
                    entry.output.pending.retain(|pending| pending != &id);
                }
                let handshake_match = self
                    .entries
                    .get(&entry_id)
                    .and_then(|entry| entry.output.handshake.as_ref())
                    .map(|handshake| handshake.answer.is_none() && handshake.request == id)
                    .unwrap_or(false);
                if handshake_match {
                    let reply = self
                        .entries
                        .get_mut(&entry_id)
                        .and_then(|entry| entry.output.handshake.as_mut())
                        .map(|handshake| {
                            handshake.answer = Some(message.clone());
                            handshake.reply.clone()
                        });
                    if let Some(reply) = reply {
                        if is_error_response(&message) {
                            self.report_failed_start(entry_id, actions);
                        }
                        let transport = self.entries.get_mut(&entry_id).map(|entry| {
                            entry.output.pending.retain(|pending| pending != &reply);
                            entry.output.transport
                        });
                        if let Some(Some(transport)) = transport {
                            let forwarded = with_id(&message, &reply);
                            actions.push(json!({ "kind": "send", "transport": transport, "message": forwarded }));
                        }
                        return;
                    }
                }
            }
        }
        let transport = self.entries.get(&entry_id).and_then(|entry| entry.output.transport);
        if let Some(transport) = transport {
            actions.push(json!({ "kind": "send", "transport": transport, "message": message }));
        }
    }

    fn stdio_feed(&mut self, entry_id: u64, chunk: Vec<u8>, stopped_text: &str, actions: &mut Vec<Value>) {
        let Some(entry) = self.entries.get_mut(&entry_id) else {
            return;
        };
        if entry.buffer.len() + chunk.len() > MAX_BUFFER_SIZE {
            entry.buffer.clear();
            self.end_entry(entry_id, stopped_text, actions);
            return;
        }
        entry.buffer.extend_from_slice(&chunk);
        let mut lines = Vec::new();
        loop {
            let Some(index) = entry.buffer.iter().position(|byte| *byte == b'\n') else {
                break;
            };
            let mut line: Vec<u8> = entry.buffer.drain(..=index).collect();
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            lines.push(String::from_utf8_lossy(&line).into_owned());
        }
        for line in lines {
            if let Some(message) = parse_message_line(&line) {
                self.process_stdout(entry_id, message, actions);
            }
        }
    }

    fn message(&mut self, transport: u64, message: Value, actions: &mut Vec<Value>) {
        let request = if valid_request(&message) {
            let id = message.get("id").cloned().unwrap_or(Value::Null);
            let method = field_str(&message, "method").unwrap_or("").to_string();
            let params = message.get("params").cloned();
            Some((id, method, params))
        } else {
            None
        };
        let notification = if request.is_none() && valid_notification(&message) {
            Some(field_str(&message, "method").unwrap_or("").to_string())
        } else {
            None
        };
        let initialize = request.as_ref().filter(|(_, method, _)| method == "initialize").cloned();
        let mut live = self.transports.get(&transport).and_then(|state| state.entry);
        if live.is_none() {
            if let Some((id, _, params)) = initialize.as_ref() {
                if self.adopt_starting(transport, id, params.as_ref(), actions) {
                    return;
                }
            }
        }
        let entry_id = match live.take() {
            Some(entry_id) => entry_id,
            None => {
                let entry_id = self.create_entry(transport);
                actions.push(json!({ "kind": "launch", "entry": entry_id }));
                entry_id
            }
        };
        if let Some(entry) = self.entries.get_mut(&entry_id) {
            if let Some((id, _, _)) = request.as_ref() {
                if !entry.output.pending.contains(id) {
                    entry.output.pending.push(id.clone());
                }
                if let Some((_, _, params)) = initialize.as_ref() {
                    if entry.output.handshake.is_none() {
                        entry.output.handshake = Some(Handshake {
                            request: id.clone(),
                            reply: id.clone(),
                            client: client_identity(params.as_ref()),
                            answer: None,
                        });
                    }
                }
            }
            if let Some(notification) = notification.as_deref() {
                if notification == "notifications/initialized" {
                    entry.initialized = true;
                }
            }
        }
        actions.push(json!({ "kind": "write", "entry": entry_id, "frame": serialize_frame(&message) }));
    }

    fn session_init(&mut self, transport: u64, session_id: &str) {
        self.sessions.insert(session_id.to_string(), transport);
    }

    fn http_request(&mut self, authorized: bool, session_id: Option<&str>) -> Result<Value, String> {
        if !authorized {
            return Ok(json!({ "kind": "unauthorized" }));
        }
        if let Some(session_id) = session_id {
            if let Some(transport) = self.sessions.get(session_id) {
                return Ok(json!({ "kind": "transport", "transport": transport, "isNew": false }));
            }
            let body = serde_json::to_string(&json!({
                "jsonrpc": "2.0",
                "id": null,
                "error": { "code": -32001, "message": "Session not found" }
            }))
            .map_err(|_| invalid())?;
            return Ok(json!({ "kind": "notFound", "body": body }));
        }
        let id = self.next_transport;
        self.next_transport += 1;
        self.transports.insert(id, Transport::new());
        Ok(json!({ "kind": "transport", "transport": id, "isNew": true }))
    }

    fn transport_close(&mut self, transport: u64, session_id: Option<&str>, actions: &mut Vec<Value>) {
        let state = self.transports.remove(&transport);
        if let Some(session_id) = session_id {
            self.sessions.remove(session_id);
        }
        let Some(state) = state else {
            return;
        };
        let Some(entry_id) = state.entry else {
            return;
        };
        let matches = self
            .entries
            .get(&entry_id)
            .map(|entry| entry.output.transport == Some(transport))
            .unwrap_or(false);
        if !matches {
            return;
        }
        if state.abandoned {
            if self.keep_starting(entry_id, actions) {
                return;
            }
            if let Some(entry) = self.entries.get_mut(&entry_id) {
                entry.output.kept = true;
            }
            self.report_failed_start(entry_id, actions);
        }
        if let Some(entry) = self.entries.get_mut(&entry_id) {
            entry.output.start_settled = true;
        }
        actions.push(json!({ "kind": "stop", "entry": entry_id }));
    }

    fn response_close(&mut self, transport: u64, writable_finished: bool, actions: &mut Vec<Value>) {
        if writable_finished || self.closing {
            return;
        }
        if let Some(state) = self.transports.get_mut(&transport) {
            state.abandoned = true;
        }
        actions.push(json!({ "kind": "closeTransport", "transport": transport }));
    }

    fn tool_call(&mut self, id: &str, name: &str, args: Value, writable: &[u64]) -> Result<Value, String> {
        if self.closing {
            return Ok(json!({ "ok": false }));
        }
        let mut target = None;
        for entry_id in writable {
            if let Some(entry) = self.entries.get(entry_id) {
                if entry.running && entry.initialized {
                    target = Some(*entry_id);
                }
            }
        }
        let Some(entry_id) = target else {
            return Ok(json!({ "ok": false }));
        };
        let Some(entry) = self.entries.get_mut(&entry_id) else {
            return Ok(json!({ "ok": false }));
        };
        entry.output.own.push(Value::String(id.to_string()));
        let message = json!({
            "jsonrpc": "2.0",
            "id": id,
            "method": "tools/call",
            "params": { "name": name, "arguments": args }
        });
        Ok(json!({ "ok": true, "entry": entry_id, "frame": serialize_frame(&message) }))
    }

    fn tool_abort(&mut self, id: &str) -> Result<Value, String> {
        let target = Value::String(id.to_string());
        let mut found = None;
        for (entry_id, entry) in self.entries.iter_mut() {
            if let Some(position) = entry.output.own.iter().position(|own| own == &target) {
                entry.output.own.remove(position);
                found = Some(*entry_id);
                break;
            }
        }
        let Some(entry_id) = found else {
            return Ok(json!({ "ok": false }));
        };
        let message = json!({
            "jsonrpc": "2.0",
            "method": "notifications/cancelled",
            "params": { "requestId": id }
        });
        Ok(json!({ "ok": true, "entry": entry_id, "frame": serialize_frame(&message) }))
    }

    fn start_timer_fired(&mut self, entry_id: u64) -> Result<Value, String> {
        let mut actions = Vec::new();
        if self.closing {
            return actions_result(actions);
        }
        let answered = self
            .entries
            .get(&entry_id)
            .and_then(|entry| entry.output.handshake.as_ref())
            .map(|handshake| handshake.answer.is_some())
            .unwrap_or(false);
        if answered {
            return actions_result(actions);
        }
        if self.starting == Some(entry_id) {
            self.starting = None;
        }
        self.report_failed_start(entry_id, &mut actions);
        actions.push(json!({ "kind": "stop", "entry": entry_id }));
        actions_result(actions)
    }

    fn entry_exit(&mut self, entry_id: u64) {
        if let Some(entry) = self.entries.get_mut(&entry_id) {
            entry.running = false;
        }
        if self.starting == Some(entry_id) {
            self.starting = None;
        }
    }

    fn close(&mut self) -> Value {
        self.closing = true;
        for entry in self.entries.values_mut() {
            if entry.running {
                entry.output.start_settled = true;
            }
        }
        let mut running: Vec<u64> = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.running)
            .map(|(id, _)| *id)
            .collect();
        running.sort_unstable();
        json!({ "running": running })
    }
}

impl Default for Relay {
    fn default() -> Self {
        Self::new()
    }
}

struct Store {
    next_instance: u64,
    relays: HashMap<u64, Relay>,
}

static STORE: OnceLock<Mutex<Store>> = OnceLock::new();

fn store() -> &'static Mutex<Store> {
    STORE.get_or_init(|| Mutex::new(Store { next_instance: 1, relays: HashMap::new() }))
}

fn relay_operation(request: &Value, operation: impl FnOnce(&mut Relay) -> Result<Value, String>) -> Result<Value, String> {
    let instance = u64_field(request, "instance")?;
    let mut state = store().lock().unwrap_or_else(|error| error.into_inner());
    let relay = state.relays.get_mut(&instance).ok_or_else(invalid)?;
    operation(relay)
}

fn entries_field(request: &Value, key: &str) -> Result<Vec<u64>, String> {
    let values = request.get(key).and_then(Value::as_array).ok_or_else(invalid)?;
    let mut out = Vec::with_capacity(values.len());
    for value in values {
        out.push(value.as_u64().ok_or_else(invalid)?);
    }
    Ok(out)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "relayOutcome" => {
            let kind = field_str(&request, "kind").ok_or_else(invalid)?;
            let mut out = Map::new();
            match kind {
                "stopped" | "error" => {
                    let error_text = field_str(&request, "errorText").ok_or_else(invalid)?;
                    out.insert("error".to_string(), Value::String(error_text.to_string()));
                }
                "result" => {
                    let result = request.get("result").cloned().ok_or_else(invalid)?;
                    out.insert("result".to_string(), result);
                }
                _ => return Err(invalid()),
            }
            Ok(Value::Object(out))
        }
        "handshakeClient" => {
            let protocol_version = request.get("protocolVersion").cloned().unwrap_or(Value::Null);
            let capabilities = request.get("capabilities").cloned().unwrap_or(Value::Null);
            let text = serde_json::to_string(&Value::Array(vec![protocol_version, capabilities]))
                .map_err(|_| invalid())?;
            string_result(text)
        }
        "relayCreate" => {
            let mut state = store().lock().unwrap_or_else(|error| error.into_inner());
            let instance = state.next_instance;
            state.next_instance += 1;
            state.relays.insert(instance, Relay::new());
            Ok(json!({ "instance": instance }))
        }
        "relayDispose" => {
            let instance = u64_field(&request, "instance")?;
            let mut state = store().lock().unwrap_or_else(|error| error.into_inner());
            state.relays.remove(&instance);
            Ok(json!({}))
        }
        "httpRequest" => {
            let authorized = bool_field(&request, "authorized")?;
            let session_id = match request.get("sessionId") {
                Some(Value::String(session)) => Some(session.clone()),
                Some(Value::Null) | None => None,
                _ => return Err(invalid()),
            };
            relay_operation(&request, |relay| relay.http_request(authorized, session_id.as_deref()))
        }
        "sessionInit" => {
            let transport = u64_field(&request, "transport")?;
            let session_id = field_str(&request, "sessionId").ok_or_else(invalid)?;
            relay_operation(&request, |relay| {
                relay.session_init(transport, session_id);
                Ok(json!({}))
            })
        }
        "transportClose" => {
            let transport = u64_field(&request, "transport")?;
            let session_id = match request.get("sessionId") {
                Some(Value::String(session)) => Some(session.clone()),
                Some(Value::Null) | None => None,
                _ => return Err(invalid()),
            };
            relay_operation(&request, |relay| {
                let mut actions = Vec::new();
                relay.transport_close(transport, session_id.as_deref(), &mut actions);
                actions_result(actions)
            })
        }
        "responseClose" => {
            let transport = u64_field(&request, "transport")?;
            let writable_finished = bool_field(&request, "writableFinished")?;
            relay_operation(&request, |relay| {
                let mut actions = Vec::new();
                relay.response_close(transport, writable_finished, &mut actions);
                actions_result(actions)
            })
        }
        "message" => {
            let transport = u64_field(&request, "transport")?;
            let message = request.get("message").cloned().ok_or_else(invalid)?;
            relay_operation(&request, |relay| {
                let mut actions = Vec::new();
                relay.message(transport, message, &mut actions);
                actions_result(actions)
            })
        }
        "stdioData" => {
            let entry = u64_field(&request, "entry")?;
            let chunk = field_str(&request, "chunk").ok_or_else(invalid)?;
            let stopped_text = field_str(&request, "stoppedText").ok_or_else(invalid)?.to_string();
            let bytes = latin1_bytes(chunk)?;
            relay_operation(&request, |relay| {
                let mut actions = Vec::new();
                relay.stdio_feed(entry, bytes, &stopped_text, &mut actions);
                actions_result(actions)
            })
        }
        "toolCall" => {
            let id = field_str(&request, "id").ok_or_else(invalid)?.to_string();
            let name = field_str(&request, "name").ok_or_else(invalid)?.to_string();
            let args = request.get("args").cloned().unwrap_or_else(|| json!({}));
            let writable = entries_field(&request, "writable")?;
            relay_operation(&request, |relay| relay.tool_call(&id, &name, args, &writable))
        }
        "toolAbort" => {
            let id = field_str(&request, "id").ok_or_else(invalid)?.to_string();
            relay_operation(&request, |relay| relay.tool_abort(&id))
        }
        "entryEnd" => {
            let entry = u64_field(&request, "entry")?;
            let stopped_text = field_str(&request, "stoppedText").ok_or_else(invalid)?.to_string();
            relay_operation(&request, |relay| {
                let mut actions = Vec::new();
                relay.end_entry(entry, &stopped_text, &mut actions);
                actions_result(actions)
            })
        }
        "entryExit" => {
            let entry = u64_field(&request, "entry")?;
            relay_operation(&request, |relay| {
                relay.entry_exit(entry);
                Ok(json!({}))
            })
        }
        "startTimerFired" => {
            let entry = u64_field(&request, "entry")?;
            relay_operation(&request, |relay| relay.start_timer_fired(entry))
        }
        "relayClose" => relay_operation(&request, |relay| Ok(relay.close())),
        "exitDrain" => {
            let has_stdout = bool_field(&request, "hasStdout")?;
            let readable_ended = bool_field(&request, "readableEnded")?;
            let destroyed = bool_field(&request, "destroyed")?;
            let action = if !has_stdout || readable_ended || destroyed { "end" } else { "drain" };
            Ok(json!({ "action": action, "drainMs": OUTPUT_DRAIN_MS }))
        }
        "stopPlan" => {
            let exited = bool_field(&request, "exited")?;
            let win32 = bool_field(&request, "win32")?;
            let has_pid = bool_field(&request, "hasPid")?;
            let action = if exited {
                "skip"
            } else if win32 {
                if has_pid { "win32Tree" } else { "win32Kill" }
            } else {
                "posix"
            };
            Ok(json!({ "action": action, "graceMs": STOP_GRACE_MS }))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_mcp_stdio_relay_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_mcp_stdio_relay_text(request: *const c_char) -> *mut c_char {
    if request.is_null() {
        return std::ptr::null_mut();
    }
    let answer = std::panic::catch_unwind(|| {
        serde_json::from_slice(unsafe { CStr::from_ptr(request) }.to_bytes()).map_err(|_| invalid()).and_then(run)
    })
    .unwrap_or_else(|_| Err("internal".to_string()));
    let text = match answer {
        Ok(result) => format!("{{\"ok\":true,\"result\":{result}}}"),
        Err(code) => json!({ "ok": false, "code": code }).to_string(),
    };
    CString::new(text).map_or(std::ptr::null_mut(), CString::into_raw)
}
