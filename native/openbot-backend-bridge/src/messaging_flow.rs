use indexmap::{IndexMap, IndexSet};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

static INSTANCES: LazyLock<Mutex<HashMap<u64, FlowState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, FlowState>>, String> {
    INSTANCES.lock().map_err(|_| "internal".to_string())
}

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

fn string_field<'a>(input: &'a Map<String, Value>, key: &str) -> &'a str {
    input.get(key).and_then(Value::as_str).unwrap_or("")
}

fn optional_string<'a>(input: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    input.get(key).and_then(Value::as_str)
}

fn bool_field(input: &Map<String, Value>, key: &str) -> bool {
    input.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn number_field(input: &Map<String, Value>, key: &str) -> f64 {
    input.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

fn object_field<'a>(input: &'a Map<String, Value>, key: &str) -> Option<&'a Map<String, Value>> {
    input.get(key).and_then(Value::as_object)
}

fn array_field<'a>(input: &'a Map<String, Value>, key: &str) -> &'a [Value] {
    input
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn string_list(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn field_string_list(input: &Map<String, Value>, key: &str) -> Vec<String> {
    string_list(input.get(key))
}

fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Number(number)) => number.as_f64().is_some_and(|number| number != 0.0),
        _ => true,
    }
}

fn is_js_space(ch: char) -> bool {
    matches!(
        ch,
        '\t' | '\n' | '\u{000B}' | '\u{000C}' | '\r' | ' ' | '\u{00A0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200A}'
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

fn utf16_units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn utf16_slice(text: &str, start: usize, end: usize) -> String {
    let units = utf16_units(text);
    let start = start.min(units.len());
    let end = end.min(units.len());
    if start >= end {
        return String::new();
    }
    String::from_utf16_lossy(&units[start..end])
}

fn utf16_take(text: &str, limit: usize) -> String {
    utf16_slice(text, 0, limit)
}

fn strip_mentions(text: &str) -> String {
    text.chars()
        .filter(|ch| !matches!(ch, '\u{E000}' | '\u{E001}'))
        .collect()
}

fn normalize_name(text: &str) -> String {
    let mut collapsed = String::new();
    let mut in_space = false;
    for ch in text.chars() {
        if is_js_space(ch) {
            if !in_space {
                collapsed.push(' ');
                in_space = true;
            }
        } else {
            collapsed.push(ch);
            in_space = false;
        }
    }
    js_trim(&collapsed).to_string()
}

fn with_mention_names(text: &str, names: &[(String, String)]) -> String {
    let lookup = |id: &str| -> Option<&str> {
        names
            .iter()
            .find(|(key, _)| key == id)
            .map(|(_, name)| name.as_str())
    };
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut index = 0usize;
    while index < chars.len() {
        if chars[index] == '@' {
            let mut end = index + 1;
            while end < chars.len() && chars[end].is_ascii_alphanumeric() {
                end += 1;
            }
            if end > index + 1 {
                let id: String = chars[index + 1..end].iter().collect();
                match lookup(&id) {
                    Some(name) if !name.is_empty() => {
                        out.push('@');
                        out.push_str(name);
                    }
                    _ => {
                        out.push('@');
                        out.push_str(&id);
                    }
                }
                index = end;
                continue;
            }
        }
        out.push(chars[index]);
        index += 1;
    }
    out
}

fn parse_mention_names(value: Option<&Value>) -> Vec<(String, String)> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let pair = item.as_array()?;
                    if pair.len() == 2 {
                        Some((pair[0].as_str()?.to_string(), pair[1].as_str()?.to_string()))
                    } else {
                        None
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

struct FlowState {
    recent: IndexMap<String, ()>,
    targets: IndexMap<String, Value>,
    approvals: IndexMap<String, Value>,
    approval_tokens: HashMap<String, String>,
    final_failures: HashMap<String, f64>,
    deadlines: HashMap<String, f64>,
    connections: IndexMap<String, Value>,
    connection_platforms: IndexMap<String, IndexSet<String>>,
    connection_workspaces: IndexMap<String, String>,
    place_targets: IndexMap<String, Value>,
    restart_marks: IndexMap<String, i64>,
    status_return_marks: IndexMap<String, u64>,
}

impl FlowState {
    fn new() -> Self {
        Self {
            recent: IndexMap::new(),
            targets: IndexMap::new(),
            approvals: IndexMap::new(),
            approval_tokens: HashMap::new(),
            final_failures: HashMap::new(),
            deadlines: HashMap::new(),
            connections: IndexMap::new(),
            connection_platforms: IndexMap::new(),
            connection_workspaces: IndexMap::new(),
            place_targets: IndexMap::new(),
            restart_marks: IndexMap::new(),
            status_return_marks: IndexMap::new(),
        }
    }

    fn record_recent(&mut self, key: &str) -> bool {
        if self.recent.contains_key(key) {
            return false;
        }
        self.recent.insert(key.to_string(), ());
        if self.recent.len() > 2000 {
            if let Some(oldest) = self.recent.keys().next().cloned() {
                self.recent.shift_remove(&oldest);
            }
        }
        true
    }

    fn sync_connection_index(&mut self, records: &[Value]) {
        self.connections.clear();
        self.connection_platforms.clear();
        self.connection_workspaces.clear();
        for record in records {
            let Some(map) = record.as_object() else {
                continue;
            };
            let Some(id) = map.get("connectionId").and_then(Value::as_str) else {
                continue;
            };
            let platform = map.get("platform").and_then(Value::as_str).unwrap_or("");
            let workspace = map.get("workspaceId").and_then(Value::as_str).unwrap_or("");
            self.connections.insert(id.to_string(), record.clone());
            self.connection_platforms
                .entry(platform.to_string())
                .or_default()
                .insert(id.to_string());
            self.connection_workspaces
                .insert(format!("{platform}\u{0}{workspace}"), id.to_string());
        }
    }

    fn cached_target(&mut self, key: &str) -> Option<Value> {
        self.targets.get(key).cloned()
    }

    fn link_target(&mut self, platform_channel_id: &str, thread_key: Option<&str>) -> Value {
        let cache_key = match thread_key {
            Some(thread) => format!("{platform_channel_id}\u{0}s:{thread}"),
            None => format!("{platform_channel_id}\u{0}n"),
        };
        if let Some(target) = self.place_targets.get(&cache_key) {
            return target.clone();
        }
        let mut target = Map::new();
        target.insert(
            "platformChannelId".to_string(),
            Value::String(platform_channel_id.to_string()),
        );
        target.insert(
            "replyThreadId".to_string(),
            thread_key.map_or(Value::Null, |thread| Value::String(thread.to_string())),
        );
        let value = Value::Object(target);
        self.place_targets.insert(cache_key, value.clone());
        value
    }

    fn approval_by_token(&self, token: &str) -> Option<Value> {
        let accept = self.approval_tokens.get(token)?;
        self.approvals.get(accept).cloned()
    }

    fn approval_for_token_key(&self, token: &str) -> Option<String> {
        self.approval_tokens.get(token).cloned()
    }

    fn update_approval_record(
        &mut self,
        accept: &str,
        update: impl FnOnce(&mut Map<String, Value>),
    ) -> Option<Value> {
        let record = self.approvals.get_mut(accept)?;
        if let Some(map) = record.as_object_mut() {
            update(map);
        }
        Some(record.clone())
    }

    fn remove_approval_accept(&mut self, accept: &str) -> Option<Value> {
        let removed = self.approvals.shift_remove(accept);
        self.approval_tokens.retain(|_, value| value != accept);
        removed
    }

    fn remove_approval_token(&mut self, token: &str) -> Option<Value> {
        let accept = self.approval_tokens.remove(token)?;
        let removed = self.approvals.shift_remove(&accept);
        self.approval_tokens.retain(|_, value| value != &accept);
        removed
    }
}

fn require_instance(input: &Map<String, Value>) -> Result<u64, String> {
    input
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(invalid)
}

fn ok_bool(value: bool) -> Result<Value, String> {
    value_result(Value::Bool(value))
}

fn ok_null() -> Result<Value, String> {
    value_result(Value::Null)
}

fn ok_number(value: f64) -> Result<Value, String> {
    let number = serde_json::Number::from_f64(value)
        .map(Value::Number)
        .unwrap_or(Value::Null);
    value_result(number)
}

fn ok_string(value: String) -> Result<Value, String> {
    value_result(Value::String(value))
}

fn op_require_connection_decision(input: &Map<String, Value>) -> Result<Value, String> {
    let record_found = bool_field(input, "recordFound");
    let platform = string_field(input, "platform");
    let code = if record_found {
        "found"
    } else {
        match platform {
            "discord" => "discord",
            "telegram" => "telegram",
            "whatsapp" | "whatsapp-agent" => "whatsapp",
            _ => "generic",
        }
    };
    ok_string(code.to_string())
}

fn op_delegated_status(input: &Map<String, Value>) -> Result<Value, String> {
    let count = number_field(input, "requestCount");
    let agent_found = bool_field(input, "agentFound");
    let any_behind = bool_field(input, "anyBehindOtherWork");
    let first_behind = bool_field(input, "firstBehindOtherWork");
    let agent_name = input.get("agentName").cloned().unwrap_or(Value::Null);
    let kind = if count == 0.0 {
        "none"
    } else if !agent_found {
        if any_behind { "behind" } else { "delegated" }
    } else if first_behind {
        "busy"
    } else {
        "toAgent"
    };
    let (code, text_key, agent_label) = match kind {
        "none" => (0, None, Value::Null),
        "behind" => (
            1,
            Some("status.messaging.delegatedBehindOtherWork"),
            Value::Null,
        ),
        "delegated" => (1, Some("status.messaging.delegated"), Value::Null),
        "busy" if agent_name.is_string() => {
            (2, Some("status.messaging.delegatedToBusy"), agent_name)
        }
        "toAgent" if agent_name.is_string() => {
            (2, Some("status.messaging.delegatedTo"), agent_name)
        }
        _ => (3, None, Value::Null),
    };
    value_result(json!([code, text_key, agent_label]))
}

fn op_connection_summary(input: &Map<String, Value>) -> Result<Value, String> {
    let record = object_field(input, "record").cloned().unwrap_or_default();
    let credentials = string_field(input, "credentialsStatus");
    let values = input.get("values").and_then(Value::as_object);
    let required = optional_string(input, "required");
    let required_missing =
        values.is_some_and(|map| required.is_some_and(|key| !truthy(map.get(key))));
    let enabled = record.get("enabled") == Some(&Value::Bool(true));
    let live_state = optional_string(input, "liveState");
    let stored = record
        .get("lastErrorCode")
        .and_then(Value::as_str)
        .filter(|value| {
            matches!(
                *value,
                "connecting"
                    | "connected"
                    | "reconnecting"
                    | "paused"
                    | "invalid_token"
                    | "missing_scope"
                    | "rate_limited"
                    | "secret_storage_unavailable"
                    | "error"
                    | "relay_unavailable"
                    | "removed"
                    | "not_linked"
            )
        });
    let state = if !enabled {
        "paused"
    } else if credentials == "unreadable" || required_missing {
        "secret_storage_unavailable"
    } else {
        live_state.or(stored).unwrap_or("connecting")
    };
    let retry_at = if state == "rate_limited" {
        input.get("retryAt").cloned().unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    let missing_scopes = input
        .get("missingScopes")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    let mut out = Map::new();
    out.insert(
        "workspaceId".to_string(),
        record.get("workspaceId").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "platform".to_string(),
        record.get("platform").cloned().unwrap_or(Value::Null),
    );
    out.insert("enabled".to_string(), Value::Bool(enabled));
    out.insert("state".to_string(), Value::String(state.to_string()));
    out.insert(
        "workspaceName".to_string(),
        record.get("workspaceName").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "botUserId".to_string(),
        record.get("botUserId").cloned().unwrap_or(Value::Null),
    );
    out.insert("missingScopes".to_string(), missing_scopes);
    out.insert("retryAt".to_string(), retry_at);
    out.insert(
        "credentials".to_string(),
        Value::String(credentials.to_string()),
    );
    out.insert(
        "orchestratorAgentId".to_string(),
        record
            .get("orchestratorAgentId")
            .cloned()
            .unwrap_or(Value::Null),
    );
    value_result(Value::Object(out))
}

fn op_connection_stop_reason(input: &Map<String, Value>) -> Result<Value, String> {
    let enabled = bool_field(input, "enabled");
    let state = string_field(input, "state");
    let live_identity = bool_field(input, "liveIdentity");
    let credentials = string_field(input, "credentialsStatus");
    let migrated_to = optional_string(input, "migratedTo");
    let relinked_enabled = bool_field(input, "relinkedEnabled");
    let relinked_id = input
        .get("relinkedConnectionId")
        .cloned()
        .unwrap_or(Value::Null);
    let kind = if !enabled {
        "none"
    } else if state == "invalid_token" {
        "access"
    } else if live_identity {
        "none"
    } else if credentials != "saved" || state == "secret_storage_unavailable" {
        "keys"
    } else if state != "removed" {
        "none"
    } else if !migrated_to.is_some_and(|value| !value.is_empty()) {
        "removed"
    } else {
        "moved"
    };
    let mut out = Map::new();
    out.insert("kind".to_string(), Value::String(kind.to_string()));
    if kind == "moved" {
        out.insert(
            "relinkedAs".to_string(),
            if relinked_enabled {
                relinked_id
            } else {
                Value::Null
            },
        );
    }
    value_result(Value::Object(out))
}

fn op_state_flags(input: &Map<String, Value>) -> Result<Value, String> {
    let state = string_field(input, "state");
    let fatal = matches!(state, "invalid_token" | "removed");
    let live = matches!(
        state,
        "connecting" | "connected" | "reconnecting" | "rate_limited"
    );
    let starting = matches!(state, "connecting" | "reconnecting" | "rate_limited");
    value_result(json!({ "fatal": fatal, "live": live, "starting": starting }))
}

fn op_has_live_state(input: &Map<String, Value>) -> Result<Value, String> {
    let states = field_string_list(input, "states");
    let live = states.iter().any(|state| {
        matches!(
            state.as_str(),
            "connecting" | "connected" | "reconnecting" | "rate_limited"
        )
    });
    ok_bool(live)
}

fn op_fatal_state(input: &Map<String, Value>) -> Result<Value, String> {
    let state = string_field(input, "state");
    ok_bool(matches!(state, "invalid_token" | "removed"))
}

fn op_retry_delay(input: &Map<String, Value>) -> Result<Value, String> {
    let kind = string_field(input, "kind");
    let delay = match kind {
        "identify" => 30_000.0,
        "settle" => 60_000.0,
        "queuedTransport" => 60_000.0,
        "telegramReady" => 15_000.0,
        "receiveName" => 5_000.0,
        "receiveContext" => 5_000.0,
        "nameLookup" => 1_500.0,
        _ => 0.0,
    };
    ok_number(delay)
}

fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let adjusted = if month <= 2 { year - 1 } else { year };
    let era = if adjusted >= 0 {
        adjusted
    } else {
        adjusted - 399
    } / 400;
    let year_of_era = adjusted - era * 400;
    let month_prime = (month + 9) % 12;
    let day_of_year = (153 * month_prime + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn parse_iso_millis(text: &str) -> Option<f64> {
    let bytes = text.as_bytes();
    if bytes.len() < 20 {
        return None;
    }
    let digits = |start: usize, len: usize| -> Option<i64> {
        let part = text.get(start..start + len)?;
        if !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        part.parse::<i64>().ok()
    };
    if bytes[4] != b'-'
        || bytes[7] != b'-'
        || bytes[10] != b'T'
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return None;
    }
    let year = digits(0, 4)?;
    let month = digits(5, 2)?;
    let day = digits(8, 2)?;
    let hour = digits(11, 2)?;
    let minute = digits(14, 2)?;
    let second = digits(17, 2)?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 24
        || minute > 59
        || second > 59
    {
        return None;
    }
    let mut index = 19;
    let mut millis: i64 = 0;
    if bytes.get(index) == Some(&b'.') {
        index += 1;
        let start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if index == start {
            return None;
        }
        let fraction = &text[start..(start + 3).min(index)];
        let mut padded = fraction.to_string();
        while padded.len() < 3 {
            padded.push('0');
        }
        millis = padded.parse::<i64>().ok()?;
    }
    let offset_seconds: i64 = match bytes.get(index) {
        Some(b'Z') => {
            index += 1;
            0
        }
        Some(b'+') | Some(b'-') => {
            let sign: i64 = if bytes[index] == b'-' { -1 } else { 1 };
            index += 1;
            let tz_hour = digits(index, 2)?;
            index += 2;
            let tz_minute = if bytes.get(index) == Some(&b':') {
                index += 1;
                digits(index, 2)?
            } else {
                digits(index, 2)?
            };
            index += 2;
            if tz_hour > 23 || tz_minute > 59 {
                return None;
            }
            sign * (tz_hour * 3_600 + tz_minute * 60)
        }
        _ => return None,
    };
    if index != bytes.len() {
        return None;
    }
    if hour == 24 && (minute != 0 || second != 0 || millis != 0) {
        return None;
    }
    let days = days_from_civil(year, month, 1) + (day - 1);
    let seconds = days * 86_400 + hour * 3_600 + minute * 60 + second - offset_seconds;
    Some(((seconds * 1_000 + millis) as f64))
}

fn op_rate_limit_delay(input: &Map<String, Value>) -> Result<Value, String> {
    let retry_at = string_field(input, "retryAt");
    let now = number_field(input, "now");
    let delay = parse_iso_millis(retry_at)
        .map(|until| (until - now).max(0.0))
        .unwrap_or(0.0);
    ok_number(delay)
}

fn op_slice_text(input: &Map<String, Value>) -> Result<Value, String> {
    let text = string_field(input, "text");
    let max = number_field(input, "max");
    let max = if max.is_finite() && max > 0.0 {
        max as usize
    } else {
        0
    };
    ok_string(utf16_take(text, max))
}

fn op_agent_name(input: &Map<String, Value>) -> Result<Value, String> {
    let text = js_trim(string_field(input, "text"));
    let max = number_field(input, "max");
    let max = if max.is_finite() && max > 0.0 {
        max as usize
    } else {
        0
    };
    let sliced = utf16_take(text, max);
    if sliced.is_empty() {
        ok_string(string_field(input, "fallback").to_string())
    } else {
        ok_string(sliced)
    }
}

fn op_normalize_name(input: &Map<String, Value>) -> Result<Value, String> {
    ok_string(normalize_name(string_field(input, "text")))
}

fn op_strip_mentions(input: &Map<String, Value>) -> Result<Value, String> {
    ok_string(strip_mentions(string_field(input, "text")))
}

fn op_approval_labels(input: &Map<String, Value>) -> Result<Value, String> {
    let kind = string_field(input, "kind");
    let kind_key = match kind {
        "command" => "status.messaging.approvalCommand",
        "file-change" => "status.messaging.approvalFileChange",
        _ => "status.messaging.approvalPermissions",
    };
    let teammate = optional_string(input, "teammateName")
        .map(strip_mentions)
        .filter(|name| !name.is_empty());
    let (title_key, agent) = if teammate.is_some() {
        ("status.messaging.approvalTitleTeammate", teammate)
    } else {
        ("status.messaging.approvalTitle", None)
    };
    value_result(json!([kind_key, title_key, agent]))
}

fn op_recent_direct(input: &Map<String, Value>) -> Result<Value, String> {
    let searches_history = bool_field(input, "searchesHistory");
    let has_query = bool_field(input, "hasQuery");
    let has_before = bool_field(input, "hasBefore");
    ok_bool(searches_history || (!has_query && !has_before))
}

fn op_link_agent_name(input: &Map<String, Value>) -> Result<Value, String> {
    op_agent_name(input)
}

fn report_match(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let mut index = 0;
    while index < chars.len() && is_js_space(chars[index]) {
        index += 1;
    }
    while index < chars.len() && matches!(chars[index], '*' | '_') {
        index += 1;
    }
    let keyword = ['s', 't', 'a', 't', 'u', 's'];
    for expected in keyword {
        if index >= chars.len() || !chars[index].eq_ignore_ascii_case(&expected) {
            return false;
        }
        index += 1;
    }
    if index < chars.len() && chars[index] == ':' {
        index += 1;
    }
    while index < chars.len() && matches!(chars[index], '*' | '_') {
        index += 1;
    }
    if index < chars.len() && chars[index] == ':' {
        index += 1;
    }
    while index < chars.len() && is_js_space(chars[index]) {
        index += 1;
    }
    let words = ["done", "partial", "blocked"];
    let mut matched = false;
    for word in words {
        let units: Vec<char> = word.chars().collect();
        if index + units.len() <= chars.len()
            && units
                .iter()
                .enumerate()
                .all(|(offset, expected)| chars[index + offset].eq_ignore_ascii_case(expected))
        {
            index += units.len();
            matched = true;
            break;
        }
    }
    if !matched {
        return false;
    }
    if index >= chars.len() {
        return true;
    }
    let next = chars[index];
    !(next.is_ascii_alphanumeric() || next == '_')
}

fn op_final_post(input: &Map<String, Value>) -> Result<Value, String> {
    let activity = input.get("activity").and_then(Value::as_object);
    let kind = activity
        .and_then(|record| record.get("type"))
        .and_then(Value::as_str)
        .or_else(|| optional_string(input, "type"))
        .unwrap_or("");
    let status = activity
        .and_then(|record| record.get("status"))
        .and_then(Value::as_str)
        .or_else(|| optional_string(input, "status"))
        .unwrap_or("");
    let follow_up = activity
        .and_then(|record| record.get("followUp"))
        .and_then(Value::as_bool)
        .unwrap_or_else(|| bool_field(input, "followUp"));
    let teammate_request = activity
        .and_then(|record| record.get("teammateRequest"))
        .and_then(Value::as_bool)
        .unwrap_or_else(|| bool_field(input, "teammateRequest"));
    let answer = string_field(input, "answer");
    let has_answer = if let Some(record) = activity {
        record
            .get("answer")
            .and_then(Value::as_str)
            .is_some_and(|text| !text.is_empty())
    } else {
        bool_field(input, "hasAnswer")
    };
    let reason = activity
        .and_then(|record| record.get("reason"))
        .and_then(Value::as_str)
        .or_else(|| optional_string(input, "reason"));
    let quiet = bool_field(input, "quiet");
    let answer_only = bool_field(input, "answerOnly");
    let sends_files = bool_field(input, "sendsFiles");
    let files_count = if let Some(record) = activity {
        record
            .get("files")
            .and_then(Value::as_array)
            .map_or(0.0, |items| items.len() as f64)
    } else {
        number_field(input, "filesCount")
    };
    let quiet_answer = bool_field(input, "quietAnswer");
    let delegated = optional_string(input, "delegatedText");
    let stopped_text = string_field(input, "stoppedText");
    let failed_text = string_field(input, "failedText");
    let no_answer_text = string_field(input, "noAnswerText");
    let reacts = kind == "cancelled" || !follow_up;
    let teammate_result = has_answer && teammate_request && report_match(answer);
    let mut out = Map::new();
    if kind == "cancelled" || status == "interrupted" {
        out.insert("answer".to_string(), Value::Bool(false));
        out.insert(
            "text".to_string(),
            Value::String(if quiet || answer_only {
                String::new()
            } else {
                stopped_text.to_string()
            }),
        );
        out.insert(
            "reaction".to_string(),
            if reacts {
                Value::String("stopped".to_string())
            } else {
                Value::Null
            },
        );
        return value_result(Value::Object(out));
    }
    if status == "failed" {
        out.insert("answer".to_string(), Value::Bool(false));
        out.insert(
            "text".to_string(),
            Value::String(if quiet {
                String::new()
            } else {
                reason.unwrap_or(failed_text).to_string()
            }),
        );
        out.insert(
            "reaction".to_string(),
            if reacts {
                Value::String("failed".to_string())
            } else {
                Value::Null
            },
        );
        return value_result(Value::Object(out));
    }
    let reaction = if reacts {
        Value::String("done".to_string())
    } else {
        Value::Null
    };
    let outcome = if has_answer && (quiet_answer || teammate_result) {
        "none"
    } else if has_answer {
        "answer"
    } else if answer_only || teammate_request {
        "none"
    } else {
        "checkDelegated"
    };
    if outcome == "none" {
        out.insert("answer".to_string(), Value::Bool(false));
        out.insert("text".to_string(), Value::String(String::new()));
        out.insert("reaction".to_string(), reaction);
        return value_result(Value::Object(out));
    }
    if outcome == "answer" {
        out.insert("answer".to_string(), Value::Bool(true));
        out.insert("text".to_string(), Value::String(answer.to_string()));
        out.insert("reaction".to_string(), reaction);
        return value_result(Value::Object(out));
    }
    let delegated_text = if follow_up { None } else { delegated };
    if let Some(text) = delegated_text {
        out.insert("answer".to_string(), Value::Bool(false));
        out.insert("text".to_string(), Value::String(text.to_string()));
        out.insert("reaction".to_string(), reaction);
        return value_result(Value::Object(out));
    }
    if sends_files && files_count > 0.0 {
        out.insert("answer".to_string(), Value::Bool(false));
        out.insert("text".to_string(), Value::String(String::new()));
        out.insert("reaction".to_string(), reaction);
        return value_result(Value::Object(out));
    }
    out.insert("answer".to_string(), Value::Bool(false));
    out.insert(
        "text".to_string(),
        Value::String(no_answer_text.to_string()),
    );
    out.insert("reaction".to_string(), reaction);
    value_result(Value::Object(out))
}

fn op_receive_gate(input: &Map<String, Value>) -> Result<Value, String> {
    let platform = string_field(input, "platform");
    let is_direct = bool_field(input, "isDirect");
    let requires_link = bool_field(input, "requiresLink");
    let has_existing = bool_field(input, "hasExisting");
    let author_id = string_field(input, "authorId");
    let bot_user_id = string_field(input, "botUserId");
    let allowed_roles: Vec<String> = array_field(input, "allowedRoles")
        .iter()
        .filter_map(|role| role.get("id").and_then(Value::as_str).map(str::to_string))
        .collect();
    let author_roles = field_string_list(input, "authorRoleIds");
    let allowed = if allowed_roles.is_empty() {
        true
    } else {
        allowed_roles
            .iter()
            .any(|role| author_roles.iter().any(|id| id == role))
    };
    let need_pings = (platform == "slack" && !is_direct && (requires_link || !has_existing))
        || (platform == "whatsapp" && is_direct && !has_existing && author_id != bot_user_id);
    value_result(json!([allowed, need_pings]))
}

fn agent_name(agents: &[Value], id: &str) -> Option<String> {
    agents.iter().find_map(|agent| {
        if agent.get("id").and_then(Value::as_str) == Some(id) {
            agent
                .get("name")
                .and_then(Value::as_str)
                .map(str::to_string)
        } else {
            None
        }
    })
}

fn cancel_text(text: &str) -> bool {
    text.eq_ignore_ascii_case("cancel") || text.eq_ignore_ascii_case("stop")
}

fn op_receive_route(state: &mut FlowState, input: &Map<String, Value>) -> Result<Value, String> {
    let platform = string_field(input, "platform");
    let requires_link = bool_field(input, "requiresLink");
    let has_existing = bool_field(input, "hasExisting");
    let pings_count = number_field(input, "pingsCount");
    let ping = input.get("ping").filter(|value| !value.is_null());
    let author_id = string_field(input, "authorId");
    let bot_user_id = string_field(input, "botUserId");
    let mentioned = bool_field(input, "mentioned");
    let every_message = bool_field(input, "everyMessageGroup");
    let text = string_field(input, "text");
    let files_count = number_field(input, "filesCount");
    let connection_id = string_field(input, "connectionId");
    let dedup = string_field(input, "dedupKey");
    let existing_agent = optional_string(input, "existingAgentId");
    let orchestrator = optional_string(input, "orchestratorId");
    let agents = array_field(input, "agents");
    let ping_agent = ping.and_then(|value| value.get("agentId").and_then(Value::as_str));
    let poster = if platform == "whatsapp"
        && ping_agent.is_some()
        && agent_name(agents, ping_agent.unwrap_or("")).is_some()
    {
        ping_agent
    } else {
        None
    };
    let skip = requires_link
        && if pings_count > 0.0 {
            ping.is_none()
        } else {
            !has_existing
        };
    let chatter = !mentioned && every_message;
    let cancel_candidate = has_existing && !chatter && cancel_text(text) && files_count == 0.0;
    let agent_id = existing_agent
        .or(orchestrator)
        .or(poster)
        .map(str::to_string);
    let no_agent_key = if agent_id.is_some() || (platform == "whatsapp" && author_id != bot_user_id)
    {
        None
    } else {
        Some(match platform {
            "discord" => "status.messaging.discordNoAgent",
            "telegram" => "status.messaging.telegramNoAgent",
            "whatsapp" => "status.messaging.whatsappNoAgent",
            _ => "status.messaging.noAgent",
        })
    };
    let ping_author = if has_existing {
        None
    } else {
        ping_agent.map(|agent_id| {
            if orchestrator.is_none() || orchestrator == Some(agent_id) {
                "OpenBot, a post of yours".to_string()
            } else if let Some(name) = agent_name(agents, agent_id) {
                format!("OpenBot, a post by your teammate {name}")
            } else {
                "OpenBot".to_string()
            }
        })
    };
    let dedup_key = format!("{connection_id}:{dedup}");
    let duplicate = state.recent.contains_key(&dedup_key);
    let effective_skip = skip || duplicate;
    if !effective_skip {
        state.record_recent(&dedup_key);
    }
    value_result(json!([
        effective_skip,
        cancel_candidate,
        agent_id,
        no_agent_key,
        ping_author
    ]))
}

fn build_workflow(input: &Map<String, Value>, named: &str) -> Value {
    let platform = string_field(input, "platform");
    let is_direct = bool_field(input, "isDirect");
    let has_existing = bool_field(input, "hasExisting");
    let has_ping = bool_field(input, "hasPing");
    let connection_id = string_field(input, "connectionId");
    let workspace_name = string_field(input, "workspaceName");
    let channel_id = string_field(input, "platformChannelId");
    let thread_key = string_field(input, "threadKey");
    let message_id = string_field(input, "messageId");
    let author_id = string_field(input, "authorId");
    let author_name = string_field(input, "authorName");
    let place = match input.get("place") {
        Some(Value::String(text)) => text.as_str(),
        _ => channel_id,
    };
    let received_at = string_field(input, "receivedAt");
    let files = input
        .get("files")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    let role_ids = input
        .get("authorRoleIds")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    if platform == "discord" && !is_direct && !has_existing {
        let mut payload = Map::new();
        payload.insert(
            "connectionId".to_string(),
            Value::String(connection_id.to_string()),
        );
        payload.insert(
            "serverName".to_string(),
            Value::String(workspace_name.to_string()),
        );
        payload.insert(
            "channelId".to_string(),
            Value::String(channel_id.to_string()),
        );
        payload.insert("channelName".to_string(), Value::String(place.to_string()));
        payload.insert(
            "messageId".to_string(),
            Value::String(message_id.to_string()),
        );
        payload.insert("authorId".to_string(), Value::String(author_id.to_string()));
        payload.insert(
            "authorName".to_string(),
            Value::String(author_name.to_string()),
        );
        payload.insert("authorRoleIds".to_string(), role_ids);
        payload.insert("text".to_string(), Value::String(named.to_string()));
        payload.insert("files".to_string(), files);
        payload.insert(
            "receivedAt".to_string(),
            Value::String(received_at.to_string()),
        );
        return json!({"k": 0, "p": Value::Object(payload)});
    }
    if platform == "telegram" && !is_direct && !has_existing {
        let mut payload = Map::new();
        payload.insert(
            "connectionId".to_string(),
            Value::String(connection_id.to_string()),
        );
        payload.insert(
            "chatName".to_string(),
            Value::String(workspace_name.to_string()),
        );
        payload.insert("chatId".to_string(), Value::String(channel_id.to_string()));
        payload.insert(
            "threadKey".to_string(),
            Value::String(thread_key.to_string()),
        );
        payload.insert(
            "messageId".to_string(),
            Value::String(message_id.to_string()),
        );
        payload.insert("authorId".to_string(), Value::String(author_id.to_string()));
        payload.insert(
            "authorName".to_string(),
            Value::String(author_name.to_string()),
        );
        payload.insert("text".to_string(), Value::String(named.to_string()));
        payload.insert(
            "receivedAt".to_string(),
            Value::String(received_at.to_string()),
        );
        return json!({"k": 1, "p": Value::Object(payload)});
    }
    if platform == "slack" && !is_direct && !has_existing && !has_ping {
        let mut payload = Map::new();
        payload.insert(
            "connectionId".to_string(),
            Value::String(connection_id.to_string()),
        );
        payload.insert(
            "workspaceName".to_string(),
            Value::String(workspace_name.to_string()),
        );
        payload.insert(
            "channelId".to_string(),
            Value::String(channel_id.to_string()),
        );
        payload.insert("channelName".to_string(), Value::String(place.to_string()));
        payload.insert(
            "messageId".to_string(),
            Value::String(message_id.to_string()),
        );
        payload.insert(
            "threadId".to_string(),
            Value::String(thread_key.to_string()),
        );
        payload.insert("authorId".to_string(), Value::String(author_id.to_string()));
        payload.insert(
            "authorName".to_string(),
            Value::String(author_name.to_string()),
        );
        payload.insert("text".to_string(), Value::String(named.to_string()));
        payload.insert("files".to_string(), files);
        payload.insert(
            "receivedAt".to_string(),
            Value::String(received_at.to_string()),
        );
        return json!({"k": 2, "p": Value::Object(payload)});
    }
    json!({"k": 3})
}

fn op_receive_prepare(input: &Map<String, Value>) -> Result<Value, String> {
    let text = string_field(input, "text");
    let names = parse_mention_names(input.get("mentionedNames"));
    let named = with_mention_names(text, &names);
    let has_existing = bool_field(input, "hasExisting");
    let quote = input.get("quote").and_then(Value::as_object);
    let ping = input.get("ping").and_then(Value::as_object);
    let reply_to = if let Some(quote) = quote {
        let mut reply = Map::new();
        reply.insert(
            "authorName".to_string(),
            quote.get("authorName").cloned().unwrap_or(Value::Null),
        );
        let quote_text = quote.get("text").and_then(Value::as_str).unwrap_or("");
        reply.insert(
            "text".to_string(),
            Value::String(with_mention_names(quote_text, &names)),
        );
        reply.insert(
            "sentAt".to_string(),
            quote.get("sentAt").cloned().unwrap_or(Value::Null),
        );
        Value::Object(reply)
    } else if !has_existing && ping.is_some() {
        let Some(ping) = ping else {
            return Err(invalid());
        };
        let mut reply = Map::new();
        reply.insert(
            "authorName".to_string(),
            Value::String(string_field(input, "pingAuthor").to_string()),
        );
        reply.insert(
            "text".to_string(),
            ping.get("text").cloned().unwrap_or(Value::Null),
        );
        reply.insert(
            "sentAt".to_string(),
            ping.get("createdAt").cloned().unwrap_or(Value::Null),
        );
        Value::Object(reply)
    } else {
        Value::Null
    };
    let workflow = build_workflow(input, &named);
    value_result(json!([named, reply_to, workflow]))
}

fn file_item(file: &Value) -> Option<(String, Value)> {
    let name = file.get("name").and_then(Value::as_str)?;
    Some((name.to_string(), file.clone()))
}

fn op_receive_file_selection(input: &Map<String, Value>) -> Result<Value, String> {
    let own_files = number_field(input, "ownFilesCount");
    let quote_delivered = bool_field(input, "quoteDelivered");
    let quote = input.get("quote").filter(|value| !value.is_null());
    let mut files = Vec::new();
    if let Some(quote) = quote {
        if let Some(message_id) = quote.get("messageId").and_then(Value::as_str) {
            if !message_id.is_empty() && !quote_delivered {
                let author = quote
                    .get("authorName")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                for file in quote
                    .get("files")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    if let Some((name, original)) = file_item(file) {
                        let mut item = Map::new();
                        item.insert("file".to_string(), original);
                        item.insert(
                            "label".to_string(),
                            Value::String(format!("{author}: {name}")),
                        );
                        files.push(Value::Object(item));
                    }
                }
            }
        }
    }
    let has_own_files = own_files > 0.0 || !files.is_empty();
    if !has_own_files {
        for entry in array_field(input, "earlier").iter().rev() {
            if bool_field(&entry.as_object().cloned().unwrap_or_default(), "delivered") {
                continue;
            }
            let author = entry
                .get("authorName")
                .and_then(Value::as_str)
                .unwrap_or("");
            for file in entry
                .get("files")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                if let Some((name, original)) = file_item(file) {
                    let mut item = Map::new();
                    item.insert("file".to_string(), original);
                    item.insert(
                        "label".to_string(),
                        Value::String(format!("{author}: {name}")),
                    );
                    files.push(Value::Object(item));
                }
            }
        }
    }
    value_result(Value::Array(files))
}

fn op_receive_payload(input: &Map<String, Value>) -> Result<Value, String> {
    let connection_id = string_field(input, "connectionId");
    let agent_id = string_field(input, "agentId");
    let platform_channel_id = string_field(input, "platformChannelId");
    let thread_key = string_field(input, "threadKey");
    let is_direct = bool_field(input, "isDirect");
    let author_id = string_field(input, "authorId");
    let author_name = string_field(input, "authorName");
    let platform_message_id = string_field(input, "platformMessageId");
    let mentioned = bool_field(input, "mentioned");
    let dedup = string_field(input, "dedupKey");
    let named = string_field(input, "named");
    let place = string_field(input, "place");
    let paths = input
        .get("paths")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    let reply_to = input
        .get("replyTo")
        .filter(|value| !value.is_null())
        .cloned();
    let mut given = Vec::new();
    let mut not_given = Vec::new();
    for entry in array_field(input, "earlier") {
        if let Some(label) = entry.get("label").and_then(Value::as_str) {
            if entry.get("skipped") == Some(&Value::Bool(true)) {
                not_given.push(label.to_string());
            } else {
                given.push(label.to_string());
            }
        }
    }
    let mut missing = Vec::new();
    for file in array_field(input, "files") {
        if let Some(reason) = file.get("reason").and_then(Value::as_str) {
            if !reason.is_empty() {
                let name = file.get("name").and_then(Value::as_str).unwrap_or("");
                missing.push(format!("{name} ({reason})"));
            }
        }
    }
    let mut notes = Vec::new();
    if !given.is_empty() {
        notes.push(format!(
            "(Files of earlier messages, given with this one: {})",
            given.join(", ")
        ));
    }
    if !not_given.is_empty() {
        notes.push(format!(
            "(Files of earlier messages that were not given: {})",
            not_given.join(", ")
        ));
    }
    if !missing.is_empty() {
        notes.push(format!(
            "(Files that did not arrive: {})",
            missing.join(", ")
        ));
    }
    let text = if notes.is_empty() {
        named.to_string()
    } else {
        format!("{named}\n\n{}", notes.join("\n"))
    };
    let title = if is_direct {
        author_name.to_string()
    } else {
        let prefix = utf16_take(named, 80);
        let chosen = if prefix.is_empty() {
            author_name
        } else {
            prefix.as_str()
        };
        format!("{place} · {chosen}")
    };
    let mut origin = Map::new();
    origin.insert("authorId".to_string(), Value::String(author_id.to_string()));
    origin.insert(
        "authorName".to_string(),
        Value::String(author_name.to_string()),
    );
    origin.insert(
        "platformMessageId".to_string(),
        Value::String(platform_message_id.to_string()),
    );
    if mentioned {
        origin.insert("mentioned".to_string(), Value::Bool(true));
    }
    if let Some(reply) = reply_to {
        origin.insert("replyTo".to_string(), reply);
    }
    let mut out = Map::new();
    out.insert(
        "connectionId".to_string(),
        Value::String(connection_id.to_string()),
    );
    out.insert("agentId".to_string(), Value::String(agent_id.to_string()));
    out.insert(
        "platformChannelId".to_string(),
        Value::String(platform_channel_id.to_string()),
    );
    out.insert(
        "threadKey".to_string(),
        Value::String(thread_key.to_string()),
    );
    out.insert("isDirect".to_string(), Value::Bool(is_direct));
    out.insert("title".to_string(), Value::String(title));
    out.insert("text".to_string(), Value::String(text));
    out.insert("sourcePaths".to_string(), paths);
    out.insert("origin".to_string(), Value::Object(origin));
    out.insert(
        "idempotencyKey".to_string(),
        Value::String(format!("messaging:{connection_id}:{dedup}")),
    );
    value_result(Value::Object(out))
}

fn direct_ping(direct: Option<&Value>, posted: &str, channel: &str) -> Option<Value> {
    let record = direct?.as_object()?;
    let user_id = record.get("userId")?.as_str()?;
    let thread_key = record.get("threadKey")?.as_str()?;
    let mut ping = Map::new();
    ping.insert(
        "userIds".to_string(),
        Value::Array(vec![Value::String(user_id.to_string())]),
    );
    ping.insert("text".to_string(), Value::String(posted.to_string()));
    ping.insert(
        "platformChannelId".to_string(),
        Value::String(channel.to_string()),
    );
    ping.insert(
        "threadKey".to_string(),
        Value::String(thread_key.to_string()),
    );
    Some(Value::Object(ping))
}

fn add_direct_ping(
    target: &mut Map<String, Value>,
    direct: Option<&Value>,
    posted: &str,
    channel: &str,
) {
    if let Some(ping) = direct_ping(direct, posted, channel) {
        target.insert("ping".to_string(), ping);
    }
}

fn op_outbound_precheck(input: &Map<String, Value>) -> Result<Value, String> {
    let platform = string_field(input, "platform");
    let mapped_channel = string_field(input, "mappedChannelId");
    let embeds_count = number_field(input, "embedsCount");
    let has_post_embeds = bool_field(input, "hasPostEmbeds");
    if embeds_count > 0.0 && !has_post_embeds {
        return value_result(json!({
            "error": "Only a Discord post can have embeds. Post the text alone.",
            "failure": "refused"
        }));
    }
    let identity = object_field(input, "identity").cloned().unwrap_or_default();
    let workspace_id = identity
        .get("workspaceId")
        .and_then(Value::as_str)
        .unwrap_or("");
    if platform == "telegram" && mapped_channel != workspace_id {
        return value_result(json!({
            "error": "A Telegram connection posts only in its own chat. Use the connection of that chat.",
            "failure": "refused"
        }));
    }
    let mut target = object_field(input, "named").cloned().unwrap_or_default();
    target.insert(
        "platformChannelId".to_string(),
        Value::String(mapped_channel.to_string()),
    );
    let guild_id = if platform == "discord" {
        Value::String(workspace_id.to_string())
    } else {
        Value::Null
    };
    value_result(json!([Value::Object(target), guild_id]))
}

fn op_outbound_upload_done(input: &Map<String, Value>) -> Result<Value, String> {
    let file_names = field_string_list(input, "fileNames");
    let skipped = field_string_list(input, "skipped");
    let first_id = input
        .get("firstId")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let direct = input.get("direct").filter(|value| !value.is_null());
    let channel = string_field(input, "targetChannelId");
    let sent: Vec<String> = file_names
        .into_iter()
        .filter(|name| !skipped.iter().any(|item| item == name))
        .collect();
    if sent.is_empty() {
        let mut result = Map::new();
        result.insert(
            "error".to_string(),
            Value::String(
                "No file was sent: a file can be empty, too large for the platform or not readable, or its send failed on the way. A file can be in the place already. Do not post it again only because of this error."
                    .to_string(),
            ),
        );
        result.insert("failure".to_string(), Value::String("unknown".to_string()));
        return value_result(json!([Value::Object(result), Value::Null, Value::Null]));
    }
    let remember = format!("Files: {}", sent.join(", "));
    let mut result = Map::new();
    result.insert("posted".to_string(), Value::Bool(true));
    if let Some(id) = &first_id {
        result.insert("messageId".to_string(), Value::String(id.clone()));
    }
    if !skipped.is_empty() {
        result.insert(
            "skippedFiles".to_string(),
            Value::Array(skipped.into_iter().map(Value::String).collect()),
        );
    }
    add_direct_ping(&mut result, direct, &remember, channel);
    value_result(json!([
        Value::Object(result),
        first_id.map_or(Value::Null, Value::String),
        Value::String(remember)
    ]))
}

fn op_outbound_caption(input: &Map<String, Value>) -> Result<Value, String> {
    let mode = string_field(input, "mode");
    let text = string_field(input, "text");
    let single_name = string_field(input, "singleName");
    let guild_id = input.get("guildId").and_then(Value::as_str);
    let channel = string_field(input, "targetChannelId");
    let direct = input.get("direct").filter(|value| !value.is_null());
    let refusal = string_field(input, "refusalText");
    let body = format!("{text}\nFiles: {single_name}");
    let mut result = Map::new();
    let remember_id = if mode == "success" {
        let success_id = string_field(input, "successId");
        result.insert("posted".to_string(), Value::Bool(true));
        result.insert(
            "messageId".to_string(),
            Value::String(success_id.to_string()),
        );
        if let Some(guild) = guild_id {
            result.insert(
                "url".to_string(),
                Value::String(format!(
                    "https://discord.com/channels/{guild}/{channel}/{success_id}"
                )),
            );
        }
        add_direct_ping(&mut result, direct, &body, channel);
        success_id.to_string()
    } else {
        let unconfirmed = string_field(input, "unconfirmedMessageId");
        result.insert("error".to_string(), Value::String(refusal.to_string()));
        result.insert("failure".to_string(), Value::String("unknown".to_string()));
        add_direct_ping(&mut result, direct, &body, channel);
        unconfirmed.to_string()
    };
    value_result(json!([remember_id, body, Value::Object(result)]))
}

fn op_outbound_posted(input: &Map<String, Value>) -> Result<Value, String> {
    let text = string_field(input, "text");
    let message_id = string_field(input, "messageId");
    let guild_id = input.get("guildId").and_then(Value::as_str);
    let channel = string_field(input, "targetChannelId");
    let pinged = field_string_list(input, "pinged");
    let direct = input.get("direct").filter(|value| !value.is_null());
    let mut out = Map::new();
    out.insert("posted".to_string(), Value::Bool(true));
    out.insert(
        "messageId".to_string(),
        Value::String(message_id.to_string()),
    );
    if let Some(guild) = guild_id {
        out.insert(
            "url".to_string(),
            Value::String(format!(
                "https://discord.com/channels/{guild}/{channel}/{message_id}"
            )),
        );
    }
    if !pinged.is_empty() {
        let mut ping = Map::new();
        ping.insert(
            "userIds".to_string(),
            Value::Array(pinged.into_iter().map(Value::String).collect()),
        );
        ping.insert("text".to_string(), Value::String(text.to_string()));
        out.insert("ping".to_string(), Value::Object(ping));
    } else {
        add_direct_ping(&mut out, direct, text, channel);
    }
    value_result(Value::Object(out))
}

fn op_outbound_post_failure(input: &Map<String, Value>) -> Result<Value, String> {
    let refusal = string_field(input, "refusalText");
    let mut message = format!(
        "{refusal} A long text goes in more than one post, so a part of it can be posted already. Do not post it again only because of this error."
    );
    if let Some(note) = optional_string(input, "filesNote") {
        message.push_str(note);
    }
    let mut out = Map::new();
    out.insert("error".to_string(), Value::String(message));
    out.insert("failure".to_string(), Value::String("unknown".to_string()));
    if let Some(text) = optional_string(input, "text") {
        let direct = input.get("direct").filter(|value| !value.is_null());
        let channel = string_field(input, "targetChannelId");
        add_direct_ping(&mut out, direct, text, channel);
    }
    value_result(Value::Object(out))
}

fn op_outbound_finish(input: &Map<String, Value>) -> Result<Value, String> {
    let posted = object_field(input, "posted").cloned().unwrap_or_default();
    let file_names = field_string_list(input, "fileNames");
    let skipped = field_string_list(input, "skipped");
    let reason = input.get("reason").and_then(Value::as_str);
    let text = string_field(input, "text");
    let sent: Vec<String> = file_names
        .into_iter()
        .filter(|name| !skipped.iter().any(|item| item == name))
        .collect();
    let remember = if sent.is_empty() {
        text.to_string()
    } else {
        format!("{text}\nFiles: {}", sent.join(", "))
    };
    let remember_id = posted.get("messageId").cloned().unwrap_or(Value::Null);
    let mut result = posted;
    if !skipped.is_empty() {
        result.insert(
            "skippedFiles".to_string(),
            Value::Array(skipped.iter().cloned().map(Value::String).collect()),
        );
        if let Some(reason_text) = reason.filter(|value| !value.is_empty()) {
            let mut reasons = Map::new();
            for name in &skipped {
                reasons.insert(name.clone(), Value::String(reason_text.to_string()));
            }
            result.insert("skippedReasons".to_string(), Value::Object(reasons));
        }
    }
    value_result(json!([remember_id, remember, Value::Object(result)]))
}

fn op_outbound_send(input: &Map<String, Value>) -> Result<Value, String> {
    let platform = string_field(input, "platform");
    let identity = input.get("identity").and_then(Value::as_object);
    let record_platform = string_field(input, "recordPlatform");
    let has_add_emoji = bool_field(input, "hasAddEmoji");
    let mut out = Map::new();
    let Some(identity) = identity.filter(|_| record_platform == platform && has_add_emoji) else {
        out.insert(
            "failure".to_string(),
            Value::String("not-running".to_string()),
        );
        return value_result(Value::Object(out));
    };
    let send = object_field(input, "send").cloned().unwrap_or_default();
    let action = send.get("action").and_then(Value::as_str).unwrap_or("");
    let workspace_id = identity
        .get("workspaceId")
        .and_then(Value::as_str)
        .unwrap_or("");
    let channel_id = if platform == "telegram" {
        workspace_id.to_string()
    } else {
        send.get("channelId")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    if action == "react" {
        let mut target = Map::new();
        target.insert("platformChannelId".to_string(), Value::String(channel_id));
        target.insert("replyThreadId".to_string(), Value::Null);
        out.insert("react".to_string(), Value::Bool(true));
        out.insert("target".to_string(), Value::Object(target));
        return value_result(Value::Object(out));
    }
    let reply_thread_id = match platform {
        "discord" => {
            if action == "reply" {
                send.get("messageId").cloned().unwrap_or(Value::Null)
            } else {
                Value::Null
            }
        }
        "telegram" => {
            if action == "reply" {
                let thread_key = send.get("threadKey").and_then(Value::as_str).unwrap_or("");
                let message_id = send.get("messageId").and_then(Value::as_str).unwrap_or("");
                Value::String(format!("{thread_key}:{message_id}"))
            } else {
                Value::Null
            }
        }
        _ => {
            if action == "reply" {
                send.get("threadId").cloned().unwrap_or(Value::Null)
            } else {
                Value::Null
            }
        }
    };
    let mut target = Map::new();
    target.insert("platformChannelId".to_string(), Value::String(channel_id));
    target.insert("replyThreadId".to_string(), reply_thread_id);
    out.insert("react".to_string(), Value::Bool(false));
    out.insert("target".to_string(), Value::Object(target));
    value_result(Value::Object(out))
}

fn op_places_note(input: &Map<String, Value>) -> Result<Value, String> {
    let platform = string_field(input, "platform");
    let note = match platform {
        "whatsapp" => Value::String(
            "This list has only the WhatsApp chats that the user allowed, not all chats of this number. For a chat that is not in it, tell the user to open Marketplace, then Apps, then WhatsApp, and to use Add contact or Add group for this number. A place with readOnly is read only: read its history, but OpenBot cannot post in it."
                .to_string(),
        ),
        "telegram" => input
            .get("telegramNote")
            .cloned()
            .unwrap_or(Value::String(String::new())),
        _ => Value::Null,
    };
    value_result(note)
}

fn op_progress_body(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = strip_mentions(string_field(input, "text"));
    let units = utf16_units(&raw);
    let text = if units.len() > 1000 {
        let mut truncated = utf16_slice(&raw, 0, 999);
        truncated.push('…');
        truncated
    } else {
        raw
    };
    let mut button = Map::new();
    button.insert("action".to_string(), Value::String("stop".to_string()));
    button.insert(
        "label".to_string(),
        Value::String(string_field(input, "label").to_string()),
    );
    button.insert(
        "token".to_string(),
        Value::String(string_field(input, "token").to_string()),
    );
    value_result(json!({
        "text": text,
        "buttons": [Value::Object(button)]
    }))
}

fn op_started_body(input: &Map<String, Value>) -> Result<Value, String> {
    let mut button = Map::new();
    button.insert("action".to_string(), Value::String("stop".to_string()));
    button.insert(
        "label".to_string(),
        Value::String(string_field(input, "stopLabel").to_string()),
    );
    button.insert(
        "token".to_string(),
        Value::String(string_field(input, "token").to_string()),
    );
    value_result(json!({
        "text": string_field(input, "workingLabel"),
        "buttons": [Value::Object(button)]
    }))
}

fn op_complete_connection(input: &Map<String, Value>) -> Result<Value, String> {
    let platform = string_field(input, "platform");
    let opened = object_field(input, "opened").cloned().unwrap_or_default();
    let orchestrator = input
        .get("orchestratorAgentId")
        .cloned()
        .unwrap_or(Value::Null);
    let mut credentials = Map::new();
    let mut update = Map::new();
    update.insert("enabled".to_string(), Value::Bool(true));
    if platform == "slack" {
        credentials.insert(
            "botToken".to_string(),
            opened.get("botToken").cloned().unwrap_or(Value::Null),
        );
        credentials.insert(
            "botUserId".to_string(),
            opened.get("botUserId").cloned().unwrap_or(Value::Null),
        );
        credentials.insert(
            "appId".to_string(),
            opened.get("appId").cloned().unwrap_or(Value::Null),
        );
        credentials.insert(
            "workspaceId".to_string(),
            opened.get("workspaceId").cloned().unwrap_or(Value::Null),
        );
        update.insert(
            "workspaceName".to_string(),
            opened.get("workspaceName").cloned().unwrap_or(Value::Null),
        );
        update.insert(
            "botUserId".to_string(),
            opened.get("botUserId").cloned().unwrap_or(Value::Null),
        );
        update.insert(
            "appId".to_string(),
            opened.get("appId").cloned().unwrap_or(Value::Null),
        );
    } else {
        credentials.insert(
            "guildId".to_string(),
            opened.get("guildId").cloned().unwrap_or(Value::Null),
        );
        credentials.insert(
            "guildName".to_string(),
            opened.get("guildName").cloned().unwrap_or(Value::Null),
        );
        credentials.insert(
            "appId".to_string(),
            opened.get("appId").cloned().unwrap_or(Value::Null),
        );
        update.insert(
            "workspaceName".to_string(),
            opened.get("guildName").cloned().unwrap_or(Value::Null),
        );
        update.insert(
            "appId".to_string(),
            opened.get("appId").cloned().unwrap_or(Value::Null),
        );
    }
    update.insert("lastErrorCode".to_string(), Value::Null);
    update.insert("orchestratorAgentId".to_string(), orchestrator);
    value_result(json!({
        "c": Value::Object(credentials),
        "u": Value::Object(update)
    }))
}

fn op_link_telegram(input: &Map<String, Value>) -> Result<Value, String> {
    let bot_id = string_field(input, "botId");
    let chat_id = string_field(input, "chatId");
    let title = string_field(input, "title");
    let me = input.get("me").and_then(Value::as_object);
    let bot_username = me
        .and_then(|record| record.get("username"))
        .and_then(Value::as_str)
        .filter(|name| !name.is_empty())
        .unwrap_or("");
    let mut credentials = Map::new();
    credentials.insert("botId".to_string(), Value::String(bot_id.to_string()));
    credentials.insert("chatId".to_string(), Value::String(chat_id.to_string()));
    credentials.insert("chatTitle".to_string(), Value::String(title.to_string()));
    if !bot_username.is_empty() {
        credentials.insert(
            "botUsername".to_string(),
            Value::String(bot_username.to_string()),
        );
    }
    let mut update = Map::new();
    update.insert("enabled".to_string(), Value::Bool(true));
    update.insert(
        "workspaceName".to_string(),
        Value::String(title.to_string()),
    );
    update.insert("botUserId".to_string(), Value::String(bot_id.to_string()));
    update.insert("appId".to_string(), Value::String(bot_id.to_string()));
    update.insert("lastErrorCode".to_string(), Value::Null);
    update.insert(
        "orchestratorAgentId".to_string(),
        input
            .get("orchestratorAgentId")
            .cloned()
            .unwrap_or(Value::Null),
    );
    value_result(json!({
        "b": bot_username,
        "c": Value::Object(credentials),
        "u": Value::Object(update)
    }))
}

fn offset_string(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(flag) => flag.to_string(),
        Value::Null => "null".to_string(),
        other => other.to_string(),
    }
}

fn op_whatsapp_agent_link(input: &Map<String, Value>) -> Result<Value, String> {
    let name = string_field(input, "name");
    let token = string_field(input, "token");
    let workspace_id = string_field(input, "workspaceId");
    let agent_id = string_field(input, "agentId");
    let earlier = input.get("earlier").and_then(Value::as_object);
    let same_key = earlier
        .and_then(|values| values.get("whatsappAgentToken"))
        .and_then(Value::as_str)
        == Some(token);
    let next_offset = input.get("nextOffset").filter(|value| !value.is_null());
    let offset = if let Some(value) = next_offset {
        Some(value.clone())
    } else if same_key {
        earlier
            .and_then(|values| values.get("whatsappAgentOffset"))
            .cloned()
    } else {
        None
    };
    let mut credentials = Map::new();
    credentials.insert(
        "whatsappAgentToken".to_string(),
        Value::String(token.to_string()),
    );
    credentials.insert(
        "whatsappAgentWorkspaceId".to_string(),
        Value::String(workspace_id.to_string()),
    );
    credentials.insert("chatTitle".to_string(), Value::String(name.to_string()));
    if let Some(value) = offset {
        credentials.insert(
            "whatsappAgentOffset".to_string(),
            Value::String(offset_string(&value)),
        );
    }
    if let Some(owner) = earlier
        .and_then(|values| values.get("whatsappAgentOwnerId"))
        .filter(|value| truthy(Some(value)))
    {
        credentials.insert("whatsappAgentOwnerId".to_string(), owner.clone());
    }
    let mut update = Map::new();
    update.insert("workspaceName".to_string(), Value::String(name.to_string()));
    update.insert("enabled".to_string(), Value::Bool(true));
    update.insert("lastErrorCode".to_string(), Value::Null);
    update.insert(
        "orchestratorAgentId".to_string(),
        Value::String(agent_id.to_string()),
    );
    value_result(json!({
        "c": Value::Object(credentials),
        "u": Value::Object(update)
    }))
}

fn op_whatsapp_agent_save(input: &Map<String, Value>) -> Result<Value, String> {
    let values = input.get("values").and_then(Value::as_object);
    let patch = input.get("patch").and_then(Value::as_object);
    let token_present = values
        .and_then(|record| record.get("whatsappAgentToken"))
        .is_some_and(|value| truthy(Some(value)));
    if !token_present {
        return value_result(json!([false, Value::Null]));
    }
    let mut next = values.cloned().unwrap_or_default();
    if let Some(patch) = patch {
        if let Some(offset) = patch.get("offset") {
            next.insert(
                "whatsappAgentOffset".to_string(),
                Value::String(offset_string(offset)),
            );
        }
        if let Some(owner) = patch.get("ownerId").filter(|value| truthy(Some(value))) {
            next.insert("whatsappAgentOwnerId".to_string(), owner.clone());
        }
    }
    value_result(json!([true, Value::Object(next)]))
}

fn op_whatsapp_agent_target(input: &Map<String, Value>) -> Result<Value, String> {
    let token = string_field(input, "token");
    let replace = input.get("replaceWorkspaceId").and_then(Value::as_str);
    let records = array_field(input, "records");
    let same_key = records
        .iter()
        .find(|record| record.get("token").and_then(Value::as_str) == Some(token))
        .and_then(|record| record.get("workspaceId").and_then(Value::as_str));
    let replaced = replace.and_then(|workspace| {
        records
            .iter()
            .find(|record| record.get("workspaceId").and_then(Value::as_str) == Some(workspace))
            .and_then(|record| record.get("workspaceId").and_then(Value::as_str))
    });
    let fallback = string_field(input, "fallbackWorkspaceId");
    let workspace_id = same_key.or(replaced).unwrap_or(fallback);
    ok_string(workspace_id.to_string())
}

fn op_refusal_snapshot(input: &Map<String, Value>) -> Result<Value, String> {
    let missing = string_field(input, "notFoundText");
    let no_account = format!(
        "OpenBot sent nothing: WhatsApp has no account for the number of this contact. Tell the user to open Marketplace, then Apps, then WhatsApp, and to check the number of this contact. {missing} When the number is not correct, the user must remove the contact and add it again."
    );
    let mut out = Map::new();
    out.insert(
        "whatsappRefusedCode".to_string(),
        input
            .get("whatsappRefusedCode")
            .cloned()
            .unwrap_or(Value::Null),
    );
    out.insert(
        "isError".to_string(),
        Value::Bool(bool_field(input, "isError")),
    );
    out.insert(
        "message".to_string(),
        input.get("message").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "discordCode".to_string(),
        input.get("discordCode").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "telegramCode".to_string(),
        input.get("telegramCode").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "telegramMessage".to_string(),
        input.get("telegramMessage").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "apiCode".to_string(),
        input.get("apiCode").cloned().unwrap_or(Value::Null),
    );
    out.insert("noAccountText".to_string(), Value::String(no_account));
    value_result(Value::Object(out))
}

fn op_telegram_not_ready_snapshot(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    out.insert(
        "state".to_string(),
        input.get("state").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "failure".to_string(),
        input.get("failure").cloned().unwrap_or(Value::Null),
    );
    for key in [
        "relayUnavailableText",
        "serviceUnavailableText",
        "relayCertificateText",
        "relayUnreachableText",
    ] {
        out.insert(
            key.to_string(),
            Value::String(string_field(input, key).to_string()),
        );
    }
    value_result(Value::Object(out))
}

fn op_too_large_snapshot(input: &Map<String, Value>) -> Result<Value, String> {
    value_result(json!({
        "isError": bool_field(input, "isError"),
        "code": input.get("code").cloned().unwrap_or(Value::Null),
        "message": string_field(input, "message")
    }))
}

fn matches_history_filter(
    entry: &Map<String, Value>,
    filter: &Map<String, Value>,
) -> Result<bool, String> {
    let sent_at = entry
        .get("sentAt")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let author_name = entry
        .get("authorName")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let text = entry
        .get("text")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    if let Some(before) = filter
        .get("before")
        .and_then(Value::as_str)
        .filter(|item| !item.is_empty())
    {
        let sent = parse_iso_millis(sent_at).ok_or_else(invalid)?;
        let limit = parse_iso_millis(before).ok_or_else(invalid)?;
        if sent >= limit {
            return Ok(false);
        }
    }
    let haystack = format!("{author_name}\n{text}").to_lowercase();
    let query = filter.get("query").and_then(Value::as_str).unwrap_or("");
    for word in query.split_whitespace().take(8) {
        if !haystack.contains(&word.to_lowercase()) {
            return Ok(false);
        }
    }
    Ok(true)
}

fn op_filter_recent(input: &Map<String, Value>) -> Result<Value, String> {
    let filter = object_field(input, "filter").cloned().unwrap_or_default();
    let limit = number_field(input, "limit");
    let mut messages = Vec::new();
    for item in array_field(input, "messages") {
        let record = item.as_object().ok_or_else(invalid)?;
        if matches_history_filter(record, &filter)? {
            messages.push(item.clone());
        }
    }
    let note = string_field(input, "note");
    let searched = format!(
        "query and before searched only the newest {} messages.",
        limit as i64
    );
    let composed = if note.is_empty() {
        searched
    } else {
        format!("{note} {searched}")
    };
    value_result(json!({ "messages": messages, "note": composed }))
}

fn op_download_decision(input: &Map<String, Value>) -> Result<Value, String> {
    let paths = number_field(input, "paths");
    let total = number_field(input, "total");
    let size = number_field(input, "size");
    let max_files = number_field(input, "maxFiles");
    let file_bytes = number_field(input, "fileBytes");
    let total_bytes = number_field(input, "totalBytes");
    if paths >= max_files {
        return ok_string(format!("more than {} files", max_files as i64));
    }
    if size > file_bytes || total + size > total_bytes {
        return ok_string("too large".to_string());
    }
    let max_bytes = file_bytes.min(total_bytes - total);
    ok_number(max_bytes)
}

fn op_files_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let names = field_string_list(input, "names");
    let skipped = field_string_list(input, "skipped");
    let sent: Vec<String> = names
        .into_iter()
        .filter(|name| !skipped.iter().any(|item| item == name))
        .collect();
    let remember_text = if sent.is_empty() {
        Value::Null
    } else {
        Value::String(format!("Files: {}", sent.join(", ")))
    };
    value_result(json!([sent, remember_text, skipped.join(", ")]))
}

fn op_link_target(state: &mut FlowState, input: &Map<String, Value>) -> Result<Value, String> {
    let channel = string_field(input, "platformChannelId");
    let thread = input.get("threadKey").and_then(Value::as_str);
    value_result(state.link_target(channel, thread))
}

fn op_target_store(state: &mut FlowState, input: &Map<String, Value>) -> Result<Value, String> {
    let key = text_field(input, "key")?;
    let target = input.get("target").cloned().unwrap_or(Value::Null);
    state.targets.insert(key.to_string(), target);
    ok_null()
}

fn op_target_delete(state: &mut FlowState, input: &Map<String, Value>) -> Result<Value, String> {
    let key = text_field(input, "key")?;
    state.targets.shift_remove(key);
    ok_null()
}

fn op_target_has(state: &FlowState, input: &Map<String, Value>) -> Result<Value, String> {
    let key = text_field(input, "key")?;
    ok_bool(state.targets.contains_key(key))
}

fn op_activity_target(state: &mut FlowState, input: &Map<String, Value>) -> Result<Value, String> {
    let key = string_field(input, "key");
    if let Some(target) = state.cached_target(key) {
        return value_result(target);
    }
    let link = input.get("link").and_then(Value::as_object);
    let channel = link
        .and_then(|record| record.get("platformChannelId"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let thread = link
        .and_then(|record| record.get("threadKey"))
        .and_then(Value::as_str);
    value_result(state.link_target(channel, thread))
}

fn op_transport_plan(state: &mut FlowState, input: &Map<String, Value>) -> Result<Value, String> {
    let connection_id = string_field(input, "connectionId");
    let enabled = bool_field(input, "enabled");
    let live_exists = bool_field(input, "liveExists");
    let live_state = optional_string(input, "liveState");
    let connections_started = bool_field(input, "connectionsStarted");
    let queued = bool_field(input, "queued");
    let has_deliver = bool_field(input, "hasDeliver");
    let now = number_field(input, "now");
    let starting = if live_exists {
        matches!(
            live_state,
            Some("connecting" | "reconnecting" | "rate_limited")
        )
    } else {
        !connections_started
    };
    if has_deliver || !queued || !enabled || !starting {
        return value_result(Value::Null);
    }
    let deadline = state
        .deadlines
        .get(connection_id)
        .copied()
        .unwrap_or(now + 60_000.0);
    state.deadlines.insert(connection_id.to_string(), deadline);
    let timeout_ms = (deadline - now).max(0.0);
    ok_number(timeout_ms)
}

fn op_transport_deadline_delete(
    state: &mut FlowState,
    input: &Map<String, Value>,
) -> Result<Value, String> {
    let connection_id = text_field(input, "connectionId")?;
    state.deadlines.remove(connection_id);
    ok_null()
}

fn op_transport_deadlines_clear(state: &mut FlowState) -> Result<Value, String> {
    state.deadlines.clear();
    ok_null()
}

fn op_deliver_final_error(
    state: &mut FlowState,
    input: &Map<String, Value>,
) -> Result<Value, String> {
    let key = text_field(input, "key")?.to_string();
    let refused = bool_field(input, "refused");
    let partly_sent = bool_field(input, "partlySent");
    let final_answer = bool_field(input, "finalAnswer");
    let replaces_answer = bool_field(input, "replacesAnswer");
    let quiet = bool_field(input, "quiet");
    let failed_text = string_field(input, "failedText");
    if refused {
        state.final_failures.remove(&key);
        let note = final_answer || replaces_answer;
        return value_result(json!([
            "forget",
            note,
            final_answer && partly_sent,
            0,
            Value::Null
        ]));
    }
    if quiet && partly_sent {
        state.final_failures.remove(&key);
        return value_result(json!(["forget", false, false, 0, Value::Null]));
    }
    let failures = state.final_failures.get(&key).copied().unwrap_or(0.0) + 1.0;
    let failed_final = if final_answer {
        let mut final_map = Map::new();
        final_map.insert("answer".to_string(), Value::Bool(false));
        final_map.insert(
            "text".to_string(),
            Value::String(if quiet {
                String::new()
            } else {
                failed_text.to_string()
            }),
        );
        final_map.insert("reaction".to_string(), Value::Null);
        final_map.insert("replacesAnswer".to_string(), Value::Bool(true));
        Value::Object(final_map)
    } else {
        Value::Null
    };
    let action = if failures < 5.0 {
        "settle"
    } else {
        "forgetCurrent"
    };
    if action == "settle" {
        state.final_failures.insert(key, failures);
    } else {
        state.final_failures.remove(&key);
    }
    let failures_value = serde_json::Number::from_f64(failures)
        .map(Value::Number)
        .unwrap_or(Value::Null);
    value_result(json!([action, false, false, failures_value, failed_final]))
}

fn op_final_placeholder(state: &FlowState, input: &Map<String, Value>) -> Result<Value, String> {
    let key = text_field(input, "key")?;
    let message_id = input.get("messageId").cloned().unwrap_or(Value::Null);
    let failures = state.final_failures.get(key).copied().unwrap_or(0.0);
    if failures + 1.0 >= 5.0 {
        value_result(Value::Null)
    } else {
        value_result(message_id)
    }
}

fn op_final_forget(state: &mut FlowState, input: &Map<String, Value>) -> Result<Value, String> {
    let key = text_field(input, "key")?;
    state.final_failures.remove(key);
    ok_null()
}

fn op_approval_pending(state: &mut FlowState, input: &Map<String, Value>) -> Result<Value, String> {
    let request_id = input.get("requestId").cloned().unwrap_or(Value::Null);
    let connection_id = string_field(input, "connectionId");
    let key = optional_string(input, "key");
    let post_target = input
        .get("postTarget")
        .filter(|value| !value.is_null())
        .cloned();
    let link = input.get("link").and_then(Value::as_object);
    let channel = link
        .and_then(|record| record.get("platformChannelId"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let thread = link
        .and_then(|record| record.get("threadKey"))
        .and_then(Value::as_str);
    let cached_target = key.and_then(|cached_key| state.targets.get(cached_key).cloned());
    let target = if let Some(target) = cached_target {
        target
    } else if key.is_some() && post_target.is_some() {
        post_target.unwrap_or(Value::Null)
    } else {
        state.link_target(channel, thread)
    };
    let title = string_field(input, "title");
    let kind = string_field(input, "kind");
    let raw_detail = strip_mentions(string_field(input, "detail"));
    let detail = utf16_take(&raw_detail, 2500);
    let detail = if detail.is_empty() {
        String::new()
    } else {
        format!("```\n{detail}\n```")
    };
    let mut parts = vec![title.to_string(), format!("**{kind}**")];
    if !detail.is_empty() {
        parts.push(detail);
    }
    let accept = string_field(input, "accept");
    let decline = string_field(input, "decline");
    let mut pending = Map::new();
    pending.insert("requestId".to_string(), request_id);
    pending.insert(
        "connectionId".to_string(),
        Value::String(connection_id.to_string()),
    );
    pending.insert("target".to_string(), target);
    pending.insert("messageId".to_string(), Value::Null);
    pending.insert(
        "allowedUserId".to_string(),
        input.get("allowedUserId").cloned().unwrap_or(Value::Null),
    );
    pending.insert("text".to_string(), Value::String(parts.join("\n")));
    pending.insert("answered".to_string(), Value::Bool(false));
    pending.insert("accept".to_string(), Value::String(accept.to_string()));
    pending.insert("decline".to_string(), Value::String(decline.to_string()));
    pending.insert("posting".to_string(), Value::Bool(false));
    let pending_value = Value::Object(pending);
    state
        .approval_tokens
        .insert(accept.to_string(), accept.to_string());
    state
        .approval_tokens
        .insert(decline.to_string(), accept.to_string());
    state
        .approvals
        .insert(accept.to_string(), pending_value.clone());
    value_result(pending_value)
}

fn op_approval_posting_start(
    state: &mut FlowState,
    input: &Map<String, Value>,
) -> Result<Value, String> {
    let accept = text_field(input, "accept")?;
    state.update_approval_record(accept, |record| {
        record.insert("posting".to_string(), Value::Bool(true));
    });
    ok_null()
}

fn op_approval_posted(state: &mut FlowState, input: &Map<String, Value>) -> Result<Value, String> {
    let accept = text_field(input, "accept")?;
    let message_id = input.get("messageId").cloned().unwrap_or(Value::Null);
    state.update_approval_record(accept, |record| {
        record.insert("messageId".to_string(), message_id);
        record.insert("posting".to_string(), Value::Bool(false));
    });
    ok_null()
}

fn op_approval_posting_end(
    state: &mut FlowState,
    input: &Map<String, Value>,
) -> Result<Value, String> {
    let accept = text_field(input, "accept")?;
    state.update_approval_record(accept, |record| {
        record.insert("posting".to_string(), Value::Bool(false));
    });
    ok_null()
}

fn op_approval_resolved(
    state: &mut FlowState,
    input: &Map<String, Value>,
) -> Result<Value, String> {
    let request_id = input.get("requestId").cloned().unwrap_or(Value::Null);
    let accepts: Vec<String> = state
        .approvals
        .iter()
        .filter(|(_, record)| record.get("requestId") == Some(&request_id))
        .map(|(accept, _)| accept.clone())
        .collect();
    let pending = accepts
        .first()
        .and_then(|accept| state.approvals.get(accept).cloned())
        .unwrap_or(Value::Null);
    for accept in accepts {
        state.remove_approval_accept(&accept);
    }
    value_result(pending)
}

fn op_approval_unposted(state: &FlowState, input: &Map<String, Value>) -> Result<Value, String> {
    let connection_id = string_field(input, "connectionId");
    let mut out = Vec::new();
    for record in state.approvals.values() {
        if record.get("connectionId").and_then(Value::as_str) != Some(connection_id) {
            continue;
        }
        if record.get("messageId") != Some(&Value::Null) {
            continue;
        }
        if record.get("answered") == Some(&Value::Bool(true)) {
            continue;
        }
        if record.get("posting") == Some(&Value::Bool(true)) {
            continue;
        }
        out.push(record.clone());
    }
    value_result(Value::Array(out))
}

fn op_approval_answer_start(
    state: &mut FlowState,
    input: &Map<String, Value>,
) -> Result<Value, String> {
    let token = text_field(input, "token")?;
    let Some(accept) = state.approval_for_token_key(token) else {
        return value_result(Value::Null);
    };
    let pending = state
        .update_approval_record(&accept, |record| {
            record.insert("answered".to_string(), Value::Bool(true));
        })
        .unwrap_or(Value::Null);
    value_result(pending)
}

fn op_approval_answer_finish(
    state: &mut FlowState,
    input: &Map<String, Value>,
) -> Result<Value, String> {
    let token = text_field(input, "token")?;
    let pending = state.remove_approval_token(token).unwrap_or(Value::Null);
    value_result(pending)
}

fn op_action_decision(state: &FlowState, input: &Map<String, Value>) -> Result<Value, String> {
    let action_type = string_field(input, "type");
    let connection_id = string_field(input, "connectionId");
    let actor_id = string_field(input, "actorId");
    let stop = input.get("stop").and_then(Value::as_object);
    if action_type == "stop" {
        let Some(stop) = stop
            .filter(|item| item.get("connectionId").and_then(Value::as_str) == Some(connection_id))
        else {
            return value_result(json!([
                0,
                Value::Null,
                Value::Null,
                Value::Null,
                Value::Null
            ]));
        };
        let author = stop.get("authorId").and_then(Value::as_str).unwrap_or("");
        if actor_id != author {
            return value_result(json!([1, Value::Null, Value::Null, author, Value::Null]));
        }
        return value_result(json!([
            2,
            stop.get("linkId").cloned().unwrap_or(Value::Null),
            author,
            Value::Null,
            Value::Null
        ]));
    }
    let pending = if action_type == "approval" {
        optional_string(input, "token").and_then(|token| state.approval_by_token(token))
    } else {
        None
    };
    let Some(pending) = pending
        .filter(|item| item.get("connectionId").and_then(Value::as_str) == Some(connection_id))
    else {
        return value_result(json!([
            3,
            Value::Null,
            Value::Null,
            Value::Null,
            Value::Null
        ]));
    };
    let allowed = pending
        .get("allowedUserId")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty());
    if allowed != Some(actor_id) {
        return value_result(json!([4, Value::Null, Value::Null, allowed, Value::Null]));
    }
    value_result(json!([5, Value::Null, Value::Null, Value::Null, pending]))
}

fn valid_orchestrator(record: &Value, agents: &IndexSet<String>) -> Option<String> {
    let id = record.get("orchestratorAgentId").and_then(Value::as_str)?;
    if id.is_empty() || !agents.contains(id) {
        None
    } else {
        Some(id.to_string())
    }
}

fn op_connection_cache_sync(
    state: &mut FlowState,
    input: &Map<String, Value>,
) -> Result<Value, String> {
    let records = array_field(input, "records");
    state.sync_connection_index(records);
    ok_null()
}

fn op_platform_orchestrator(
    state: &mut FlowState,
    input: &Map<String, Value>,
) -> Result<Value, String> {
    let records = array_field(input, "records").to_vec();
    let agents: IndexSet<String> = field_string_list(input, "agentIds").into_iter().collect();
    let platform = string_field(input, "platform");
    state.sync_connection_index(&records);
    for record in &records {
        if record.get("platform").and_then(Value::as_str) != Some(platform) {
            continue;
        }
        if let Some(id) = valid_orchestrator(record, &agents) {
            return value_result(Value::String(id));
        }
    }
    value_result(Value::Null)
}

fn op_share_orchestrator(
    state: &mut FlowState,
    input: &Map<String, Value>,
) -> Result<Value, String> {
    let records = array_field(input, "records").to_vec();
    let agents: IndexSet<String> = field_string_list(input, "agentIds").into_iter().collect();
    let platform = string_field(input, "platform");
    state.sync_connection_index(&records);
    let mut ids = Vec::new();
    for record in &records {
        if record.get("platform").and_then(Value::as_str) != Some(platform) {
            continue;
        }
        if valid_orchestrator(record, &agents).is_some() {
            continue;
        }
        if let Some(id) = record.get("connectionId").and_then(Value::as_str) {
            ids.push(Value::String(id.to_string()));
        }
    }
    value_result(Value::Array(ids))
}

fn op_assign_shared_orchestrator(
    state: &mut FlowState,
    input: &Map<String, Value>,
) -> Result<Value, String> {
    let records = array_field(input, "records").to_vec();
    let platform = string_field(input, "platform");
    let agent_id = string_field(input, "agentId");
    state.sync_connection_index(&records);
    let mut ids = Vec::new();
    for record in &records {
        if record.get("platform").and_then(Value::as_str) != Some(platform) {
            continue;
        }
        if record.get("orchestratorAgentId").and_then(Value::as_str) == Some(agent_id) {
            continue;
        }
        if let Some(id) = record.get("connectionId").and_then(Value::as_str) {
            ids.push(Value::String(id.to_string()));
        }
    }
    value_result(Value::Array(ids))
}

fn canonical_op(op: &str) -> &str {
    match op {
        "messagingFlow.A" => "messagingFlow.receiveRoute",
        "messagingFlow.B" => "messagingFlow.receivePrepare",
        "messagingFlow.C" => "messagingFlow.receiveFileSelection",
        "messagingFlow.D" => "messagingFlow.receivePayload",
        "messagingFlow.E" => "messagingFlow.targetStore",
        "messagingFlow.F" => "messagingFlow.targetHas",
        "messagingFlow.G" => "messagingFlow.delegatedStatus",
        "messagingFlow.H" => "messagingFlow.downloadDecision",
        "messagingFlow.I" => "messagingFlow.placesNote",
        "messagingFlow.J" => "messagingFlow.outboundPrecheck",
        "messagingFlow.K" => "messagingFlow.outboundUploadDone",
        "messagingFlow.L" => "messagingFlow.outboundCaption",
        "messagingFlow.M" => "messagingFlow.outboundPosted",
        "messagingFlow.N" => "messagingFlow.outboundPostFailure",
        "messagingFlow.O" => "messagingFlow.outboundFinish",
        "messagingFlow.P" => "messagingFlow.outboundSend",
        "messagingFlow.Q" => "messagingFlow.finalPost",
        "messagingFlow.R" => "messagingFlow.activityTarget",
        "messagingFlow.S" => "messagingFlow.progressBody",
        "messagingFlow.T" => "messagingFlow.startedBody",
        "messagingFlow.U" => "messagingFlow.targetDelete",
        "messagingFlow.V" => "messagingFlow.filesPlan",
        "messagingFlow.W" => "messagingFlow.finalPlaceholder",
        "messagingFlow.X" => "messagingFlow.deliverFinalError",
        "messagingFlow.Y" => "messagingFlow.finalForget",
        "messagingFlow.Z" => "messagingFlow.approvalUnposted",
        "messagingFlow.a" => "messagingFlow.tooLargeSnapshot",
        "messagingFlow.aa" => "messagingFlow.approvalLabels",
        "messagingFlow.ab" => "messagingFlow.approvalPending",
        "messagingFlow.ac" => "messagingFlow.approvalPostingStart",
        "messagingFlow.ad" => "messagingFlow.approvalPosted",
        "messagingFlow.ae" => "messagingFlow.approvalPostingEnd",
        "messagingFlow.af" => "messagingFlow.approvalResolved",
        "messagingFlow.ag" => "messagingFlow.actionDecision",
        "messagingFlow.ah" => "messagingFlow.approvalAnswerStart",
        "messagingFlow.ai" => "messagingFlow.approvalAnswerFinish",
        "messagingFlow.aj" => "messagingFlow.requireConnectionDecision",
        "messagingFlow.b" => "messagingFlow.telegramNotReadySnapshot",
        "messagingFlow.c" => "messagingFlow.refusalSnapshot",
        "messagingFlow.d" => "messagingFlow.linkTarget",
        "messagingFlow.e" => "messagingFlow.recentDirect",
        "messagingFlow.f" => "messagingFlow.filterRecent",
        "messagingFlow.g" => "messagingFlow.transportDeadlinesClear",
        "messagingFlow.h" => "messagingFlow.hasLiveState",
        "messagingFlow.i" => "messagingFlow.linkAgentName",
        "messagingFlow.j" => "messagingFlow.whatsAppAgentLink",
        "messagingFlow.k" => "messagingFlow.whatsAppAgentSave",
        "messagingFlow.l" => "messagingFlow.whatsAppAgentTarget",
        "messagingFlow.m" => "messagingFlow.completeConnection",
        "messagingFlow.n" => "messagingFlow.transportPlan",
        "messagingFlow.o" => "messagingFlow.linkTelegram",
        "messagingFlow.p" => "messagingFlow.platformOrchestrator",
        "messagingFlow.q" => "messagingFlow.shareOrchestrator",
        "messagingFlow.r" => "messagingFlow.assignSharedOrchestrator",
        "messagingFlow.s" => "messagingFlow.rateLimitDelay",
        "messagingFlow.t" => "messagingFlow.retryDelay",
        "messagingFlow.u" => "messagingFlow.transportDeadlineDelete",
        "messagingFlow.v" => "messagingFlow.sliceText",
        "messagingFlow.w" => "messagingFlow.fatalState",
        "messagingFlow.x" => "messagingFlow.connectionStopReason",
        "messagingFlow.y" => "messagingFlow.connectionSummary",
        "messagingFlow.z" => "messagingFlow.receiveGate",
        _ => op,
    }
}

fn canonical_key(key: &str) -> Option<&'static str> {
    match key {
        "A" => Some("values"),
        "B" => Some("opened"),
        "C" => Some("enabled"),
        "D" => Some("liveState"),
        "E" => Some("now"),
        "F" => Some("title"),
        "G" => Some("agentIds"),
        "H" => Some("retryAt"),
        "I" => Some("credentialsStatus"),
        "J" => Some("requiresLink"),
        "K" => Some("botUserId"),
        "L" => Some("authorRoleIds"),
        "M" => Some("ping"),
        "N" => Some("mentioned"),
        "O" => Some("dedupKey"),
        "P" => Some("authorName"),
        "Q" => Some("files"),
        "R" => Some("place"),
        "S" => Some("quote"),
        "T" => Some("named"),
        "U" => Some("paths"),
        "V" => Some("identity"),
        "W" => Some("fileNames"),
        "X" => Some("mode"),
        "Y" => Some("singleName"),
        "Z" => Some("quiet"),
        "a" => Some("platform"),
        "aA" => Some("workspaceId"),
        "aB" => Some("nextOffset"),
        "aC" => Some("patch"),
        "aD" => Some("replaceWorkspaceId"),
        "aE" => Some("fallbackWorkspaceId"),
        "aF" => Some("liveExists"),
        "aG" => Some("connectionsStarted"),
        "aH" => Some("queued"),
        "aI" => Some("hasDeliver"),
        "aJ" => Some("botId"),
        "aK" => Some("chatId"),
        "aL" => Some("me"),
        "aM" => Some("liveIdentity"),
        "aN" => Some("migratedTo"),
        "aO" => Some("relinkedEnabled"),
        "aP" => Some("relinkedConnectionId"),
        "aQ" => Some("record"),
        "aR" => Some("required"),
        "aS" => Some("missingScopes"),
        "aT" => Some("allowedRoles"),
        "aU" => Some("pingsCount"),
        "aV" => Some("everyMessageGroup"),
        "aW" => Some("filesCount"),
        "aX" => Some("existingAgentId"),
        "aY" => Some("orchestratorId"),
        "aZ" => Some("agents"),
        "aa" => Some("failedText"),
        "ab" => Some("link"),
        "ac" => Some("requestId"),
        "ad" => Some("code"),
        "ae" => Some("failure"),
        "af" => Some("relayUnavailableText"),
        "ag" => Some("serviceUnavailableText"),
        "ah" => Some("relayCertificateText"),
        "ai" => Some("relayUnreachableText"),
        "aj" => Some("whatsappRefusedCode"),
        "ak" => Some("discordCode"),
        "al" => Some("telegramCode"),
        "am" => Some("telegramMessage"),
        "an" => Some("apiCode"),
        "ao" => Some("notFoundText"),
        "ap" => Some("searchesHistory"),
        "aq" => Some("hasQuery"),
        "ar" => Some("hasBefore"),
        "at" => Some("messages"),
        "au" => Some("note"),
        "av" => Some("limit"),
        "aw" => Some("filter"),
        "ax" => Some("states"),
        "ay" => Some("fallback"),
        "az" => Some("name"),
        "b" => Some("text"),
        "bA" => Some("unconfirmedMessageId"),
        "bB" => Some("successId"),
        "bC" => Some("pinged"),
        "bD" => Some("filesNote"),
        "bE" => Some("posted"),
        "bF" => Some("reason"),
        "bG" => Some("recordPlatform"),
        "bH" => Some("hasAddEmoji"),
        "bI" => Some("send"),
        "bJ" => Some("activity"),
        "bK" => Some("answerOnly"),
        "bL" => Some("sendsFiles"),
        "bM" => Some("quietAnswer"),
        "bN" => Some("answer"),
        "bO" => Some("delegatedText"),
        "bP" => Some("stoppedText"),
        "bQ" => Some("noAnswerText"),
        "bR" => Some("label"),
        "bS" => Some("workingLabel"),
        "bT" => Some("stopLabel"),
        "bU" => Some("names"),
        "bV" => Some("refused"),
        "bW" => Some("partlySent"),
        "bX" => Some("finalAnswer"),
        "bY" => Some("replacesAnswer"),
        "bZ" => Some("teammateName"),
        "ba" => Some("hasPing"),
        "bb" => Some("workspaceName"),
        "bc" => Some("receivedAt"),
        "bd" => Some("mentionedNames"),
        "be" => Some("pingAuthor"),
        "bf" => Some("existing"),
        "bg" => Some("quoteDelivered"),
        "bh" => Some("ownFilesCount"),
        "bi" => Some("platformMessageId"),
        "bj" => Some("replyTo"),
        "bk" => Some("target"),
        "bl" => Some("requestCount"),
        "bm" => Some("firstBehindOtherWork"),
        "bn" => Some("anyBehindOtherWork"),
        "bo" => Some("agentFound"),
        "bp" => Some("agentName"),
        "bq" => Some("total"),
        "br" => Some("size"),
        "bs" => Some("maxFiles"),
        "bt" => Some("fileBytes"),
        "bu" => Some("totalBytes"),
        "bv" => Some("telegramNote"),
        "bw" => Some("mappedChannelId"),
        "bx" => Some("embedsCount"),
        "by" => Some("hasPostEmbeds"),
        "bz" => Some("firstId"),
        "c" => Some("connectionId"),
        "ca" => Some("postTarget"),
        "cb" => Some("allowedUserId"),
        "cc" => Some("decline"),
        "cd" => Some("detail"),
        "ce" => Some("type"),
        "cf" => Some("actorId"),
        "cg" => Some("stop"),
        "ch" => Some("recordFound"),
        "d" => Some("key"),
        "e" => Some("token"),
        "f" => Some("direct"),
        "g" => Some("targetChannelId"),
        "h" => Some("agentId"),
        "i" => Some("records"),
        "j" => Some("isDirect"),
        "k" => Some("authorId"),
        "l" => Some("messageId"),
        "m" => Some("accept"),
        "n" => Some("state"),
        "o" => Some("platformChannelId"),
        "p" => Some("threadKey"),
        "q" => Some("earlier"),
        "r" => Some("orchestratorAgentId"),
        "s" => Some("kind"),
        "t" => Some("hasExisting"),
        "u" => Some("skipped"),
        "v" => Some("guildId"),
        "w" => Some("refusalText"),
        "x" => Some("isError"),
        "y" => Some("message"),
        "z" => Some("max"),
        _ => None,
    }
}

fn expand_request_keys(value: &mut Value) {
    let Value::Object(map) = value else {
        return;
    };
    let keys: Vec<String> = map.keys().cloned().collect();
    for key in keys {
        if let Some(canonical) = canonical_key(&key) {
            if canonical != key {
                if let Some(item) = map.shift_remove(&key) {
                    map.insert(canonical.to_string(), item);
                }
            }
        }
    }
}

pub fn run(mut request: Value) -> Result<Value, String> {
    expand_request_keys(&mut request);
    let input = object(&request)?;
    let op = canonical_op(text_field(input, "op")?);
    if op == "messagingFlow.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, FlowState::new());
        return value_result(json!({ "instance": instance }));
    }
    if op == "messagingFlow.drop" {
        let instance = require_instance(input)?;
        instances()?.remove(&instance);
        return ok_null();
    }
    let instance = require_instance(input)?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    match op {
        "messagingFlow.requireConnectionDecision" => op_require_connection_decision(input),
        "messagingFlow.delegatedStatus" => op_delegated_status(input),
        "messagingFlow.connectionSummary" => op_connection_summary(input),
        "messagingFlow.connectionStopReason" => op_connection_stop_reason(input),
        "messagingFlow.stateFlags" => op_state_flags(input),
        "messagingFlow.hasLiveState" => op_has_live_state(input),
        "messagingFlow.fatalState" => op_fatal_state(input),
        "messagingFlow.retryDelay" => op_retry_delay(input),
        "messagingFlow.rateLimitDelay" => op_rate_limit_delay(input),
        "messagingFlow.sliceText" => op_slice_text(input),
        "messagingFlow.agentName" | "messagingFlow.linkAgentName" => op_link_agent_name(input),
        "messagingFlow.normalizeName" => op_normalize_name(input),
        "messagingFlow.stripMentions" => op_strip_mentions(input),
        "messagingFlow.approvalLabels" => op_approval_labels(input),
        "messagingFlow.recentDirect" => op_recent_direct(input),
        "messagingFlow.finalPost" => op_final_post(input),
        "messagingFlow.receiveGate" => op_receive_gate(input),
        "messagingFlow.receiveRoute" => op_receive_route(state, input),
        "messagingFlow.receivePrepare" => op_receive_prepare(input),
        "messagingFlow.receiveFileSelection" => op_receive_file_selection(input),
        "messagingFlow.receivePayload" => op_receive_payload(input),
        "messagingFlow.outboundPrecheck" => op_outbound_precheck(input),
        "messagingFlow.outboundUploadDone" => op_outbound_upload_done(input),
        "messagingFlow.outboundCaption" => op_outbound_caption(input),
        "messagingFlow.outboundPosted" => op_outbound_posted(input),
        "messagingFlow.outboundPostFailure" => op_outbound_post_failure(input),
        "messagingFlow.outboundFinish" => op_outbound_finish(input),
        "messagingFlow.outboundSend" => op_outbound_send(input),
        "messagingFlow.placesNote" => op_places_note(input),
        "messagingFlow.progressBody" => op_progress_body(input),
        "messagingFlow.startedBody" => op_started_body(input),
        "messagingFlow.completeConnection" => op_complete_connection(input),
        "messagingFlow.linkTelegram" => op_link_telegram(input),
        "messagingFlow.whatsAppAgentLink" => op_whatsapp_agent_link(input),
        "messagingFlow.whatsAppAgentSave" => op_whatsapp_agent_save(input),
        "messagingFlow.whatsAppAgentTarget" => op_whatsapp_agent_target(input),
        "messagingFlow.refusalSnapshot" => op_refusal_snapshot(input),
        "messagingFlow.telegramNotReadySnapshot" => op_telegram_not_ready_snapshot(input),
        "messagingFlow.tooLargeSnapshot" => op_too_large_snapshot(input),
        "messagingFlow.filterRecent" => op_filter_recent(input),
        "messagingFlow.downloadDecision" => op_download_decision(input),
        "messagingFlow.filesPlan" => op_files_plan(input),
        "messagingFlow.linkTarget" => op_link_target(state, input),
        "messagingFlow.targetStore" => op_target_store(state, input),
        "messagingFlow.targetDelete" => op_target_delete(state, input),
        "messagingFlow.targetHas" => op_target_has(state, input),
        "messagingFlow.activityTarget" => op_activity_target(state, input),
        "messagingFlow.transportPlan" => op_transport_plan(state, input),
        "messagingFlow.transportDeadlineDelete" => op_transport_deadline_delete(state, input),
        "messagingFlow.transportDeadlinesClear" => op_transport_deadlines_clear(state),
        "messagingFlow.deliverFinalError" => op_deliver_final_error(state, input),
        "messagingFlow.finalPlaceholder" => op_final_placeholder(state, input),
        "messagingFlow.finalForget" => op_final_forget(state, input),
        "messagingFlow.approvalPending" => op_approval_pending(state, input),
        "messagingFlow.approvalPostingStart" => op_approval_posting_start(state, input),
        "messagingFlow.approvalPosted" => op_approval_posted(state, input),
        "messagingFlow.approvalPostingEnd" => op_approval_posting_end(state, input),
        "messagingFlow.approvalResolved" => op_approval_resolved(state, input),
        "messagingFlow.approvalUnposted" => op_approval_unposted(state, input),
        "messagingFlow.approvalAnswerStart" => op_approval_answer_start(state, input),
        "messagingFlow.approvalAnswerFinish" => op_approval_answer_finish(state, input),
        "messagingFlow.actionDecision" => op_action_decision(state, input),
        "messagingFlow.connectionCacheSync" => op_connection_cache_sync(state, input),
        "messagingFlow.platformOrchestrator" => op_platform_orchestrator(state, input),
        "messagingFlow.shareOrchestrator" => op_share_orchestrator(state, input),
        "messagingFlow.assignSharedOrchestrator" => op_assign_shared_orchestrator(state, input),
        _ => Err(invalid()),
    }
}
