use indexmap::IndexMap;
use regex::Regex;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

static INSTANCES: LazyLock<Mutex<HashMap<u64, RuntimeState>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, RuntimeState>>, String> {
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

struct RuntimeState {
    sets: HashMap<String, IndexMap<String, bool>>,
    maps: HashMap<String, IndexMap<String, Value>>,
    models_read_at: f64,
    error_serial: u64,
}

impl RuntimeState {
    fn new() -> Self {
        let mut sets = HashMap::new();
        for name in [
            "replacingCli",
            "restartsKeepingTurns",
            "updatesWhenIdle",
            "environmentReloadPending",
            "usageUnreported",
            "usageReadFailed",
            "relisting",
            "lateRelists",
            "reportedMcpFailures",
            "released",
            "firstSignInFailureRechecked",
            "startWaitsForUser",
            "exitRecovery",
        ] {
            sets.insert(name.to_string(), IndexMap::new());
        }
        let mut maps = HashMap::new();
        for name in [
            "restartWaitsSince",
            "environmentReloadWaitsSince",
            "lastUsed",
            "restartAttempts",
            "startFailures",
            "slowStarts",
            "activatedAt",
            "usageForgets",
            "poolInUse",
            "activations",
            "ownResetCredits",
            "lastErrors",
            "cli",
            "cliSources",
            "passedOverClis",
            "accounts",
            "lastUsage",
            "compactionModes",
            "customAgentUsage",
            "signInFiles",
        ] {
            maps.insert(name.to_string(), IndexMap::new());
        }
        Self {
            sets,
            maps,
            models_read_at: 0.0,
            error_serial: 0,
        }
    }

    fn set_has(&self, name: &str, value: &str) -> bool {
        self.sets
            .get(name)
            .is_some_and(|set| set.contains_key(value))
    }

    fn set_add(&mut self, name: &str, value: &str) {
        if let Some(set) = self.sets.get_mut(name) {
            set.insert(value.to_string(), true);
        }
    }

    fn set_delete(&mut self, name: &str, value: &str) -> bool {
        self.sets
            .get_mut(name)
            .is_some_and(|set| set.shift_remove(value).is_some())
    }

        fn set_size(&self, name: &str) -> usize {
        self.sets.get(name).map_or(0, IndexMap::len)
    }

    fn set_keys(&self, name: &str) -> Vec<String> {
        self.sets
            .get(name)
            .map(|set| set.keys().cloned().collect())
            .unwrap_or_default()
    }

    fn map_get(&self, name: &str, key: &str) -> Option<&Value> {
        self.maps.get(name)?.get(key)
    }

        fn map_put(&mut self, name: &str, key: &str, value: Value) {
        if let Some(map) = self.maps.get_mut(name) {
            map.insert(key.to_string(), value);
        }
    }

    fn map_remove(&mut self, name: &str, key: &str) {
        if let Some(map) = self.maps.get_mut(name) {
            let _ = map.shift_remove(key);
        }
    }

    fn map_has(&self, name: &str, key: &str) -> bool {
        self.maps
            .get(name)
            .is_some_and(|map| map.contains_key(key))
    }

        fn map_number(&self, name: &str, key: &str) -> Option<f64> {
        self.map_get(name, key).and_then(Value::as_f64)
    }

    fn map_put_number(&mut self, name: &str, key: &str, value: Option<f64>) {
        let stored = value
            .and_then(serde_json::Number::from_f64)
            .map_or(Value::Null, Value::Number);
        self.map_put(name, key, stored);
    }

    fn map_entries(&self, name: &str) -> Vec<(String, Value)> {
        self.maps
            .get(name)
            .map(|map| {
                map.iter()
                    .map(|(key, value)| (key.clone(), value.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }

        fn cli_field(&self, provider: &str, field: &str) -> Option<String> {
        self.map_get("cli", provider)
            .and_then(|cli| cli.get(field))
            .and_then(Value::as_str)
            .map(str::to_string)
    }

    fn account_field(&self, provider: &str, field: &str) -> Option<Value> {
        self.map_get("accounts", provider)
            .and_then(|account| account.get(field))
            .filter(|value| !value.is_null())
            .cloned()
    }
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    if op == "providerRuntime.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, RuntimeState::new());
        return value_result(json!({ "instance": instance }));
    }
    if op == "providerRuntime.drop" {
        let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }
    let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    let value = match op {
        "providerRuntime.setHas" => {
            let name = text_field(input, "name")?;
            let set = state.sets.get(name).ok_or_else(invalid)?;
            Value::Bool(set.contains_key(text_field(input, "value")?))
        }
        "providerRuntime.setAdd" => {
            let name = text_field(input, "name")?;
            let set = state.sets.get_mut(name).ok_or_else(invalid)?;
            set.insert(text_field(input, "value")?.to_string(), true);
            Value::Null
        }
        "providerRuntime.setDelete" => {
            let name = text_field(input, "name")?;
            let set = state.sets.get_mut(name).ok_or_else(invalid)?;
            Value::Bool(
                set.shift_remove(text_field(input, "value")?)
                    .is_some(),
            )
        }
        "providerRuntime.setClear" => {
            let name = text_field(input, "name")?;
            state.sets.get_mut(name).ok_or_else(invalid)?.clear();
            Value::Null
        }
        "providerRuntime.setSize" => {
            let name = text_field(input, "name")?;
            let set = state.sets.get(name).ok_or_else(invalid)?;
            Value::from(set.len())
        }
        "providerRuntime.setKeys" => {
            let name = text_field(input, "name")?;
            let set = state.sets.get(name).ok_or_else(invalid)?;
            Value::Array(set.keys().cloned().map(Value::String).collect())
        }
        "providerRuntime.mapGet" => {
            let name = text_field(input, "name")?;
            let map = state.maps.get(name).ok_or_else(invalid)?;
            map.get(text_field(input, "key")?).cloned().unwrap_or(Value::Null)
        }
        "providerRuntime.mapSet" => {
            let name = text_field(input, "name")?.to_string();
            let key = text_field(input, "key")?.to_string();
            let value = input.get("value").ok_or_else(invalid)?;
            state
                .maps
                .get_mut(&name)
                .ok_or_else(invalid)?
                .insert(key, value.clone());
            Value::Null
        }
        "providerRuntime.mapHas" => {
            let name = text_field(input, "name")?;
            let map = state.maps.get(name).ok_or_else(invalid)?;
            Value::Bool(map.contains_key(text_field(input, "key")?))
        }
        "providerRuntime.mapDelete" => {
            let name = text_field(input, "name")?;
            state
                .maps
                .get_mut(name)
                .ok_or_else(invalid)?
                .shift_remove(text_field(input, "key")?);
            Value::Null
        }
        "providerRuntime.mapEntries" => {
            let name = text_field(input, "name")?;
            let map = state.maps.get(name).ok_or_else(invalid)?;
            Value::Array(
                map.iter()
                    .map(|(key, value)| json!([key, value]))
                    .collect(),
            )
        }
        "providerRuntime.mapSize" => {
            let name = text_field(input, "name")?;
            let map = state.maps.get(name).ok_or_else(invalid)?;
            Value::from(map.len())
        }
        "providerRuntime.mapClear" => {
            let name = text_field(input, "name")?;
            state.maps.get_mut(name).ok_or_else(invalid)?.clear();
            Value::Null
        }
        _ => match extended_op(op, input, state) {
            Ok(Some(value)) => value,
            Ok(None) => return Err(invalid()),
            Err(error) => return Err(error),
        },
    };
    value_result(value)
}

fn input_bool(input: &Map<String, Value>, key: &str) -> bool {
    input.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn input_str<'a>(input: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    input.get(key).and_then(Value::as_str)
}

fn input_str_or<'a>(input: &'a Map<String, Value>, key: &str, default: &'a str) -> &'a str {
    input.get(key).and_then(Value::as_str).unwrap_or(default)
}

fn input_f64(input: &Map<String, Value>, key: &str) -> Option<f64> {
    input.get(key).and_then(Value::as_f64)
}

fn input_value<'a>(input: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    input.get(key)
}

fn input_array(input: &Map<String, Value>, key: &str) -> Vec<Value> {
    input
        .get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn input_object(input: &Map<String, Value>, key: &str) -> Map<String, Value> {
    input
        .get(key)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

fn input_string_list(input: &Map<String, Value>, key: &str) -> Vec<String> {
    input
        .get(key)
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

fn input_pairs(input: &Map<String, Value>, key: &str) -> IndexMap<String, Value> {
    let mut out = IndexMap::new();
    if let Some(items) = input.get(key).and_then(Value::as_array) {
        for item in items {
            if let Some(pair) = item.as_array()
                && let Some(name) = pair.first().and_then(Value::as_str)
                && let Some(value) = pair.get(1)
            {
                out.insert(name.to_string(), value.clone());
            }
        }
    }
    out
}

fn provider_label(provider: &str) -> String {
    openbot_provider_labels::run(json!({
        "op": "providerLabelOf",
        "provider": provider,
    }))
    .ok()
    .and_then(|value| value.get("value").and_then(Value::as_str).map(str::to_string))
    .unwrap_or_else(|| provider.to_string())
}

fn status_update_fields(
    rows: &[Value],
    provider: &str,
    patch: &Map<String, Value>,
) -> Value {
    let mut out = rows.to_vec();
    let mut entry = Map::new();
    entry.insert("id".to_string(), Value::String(provider.to_string()));
    for (key, value) in patch {
        entry.insert(key.clone(), value.clone());
    }
    let entry = Value::Object(entry);
    match out
        .iter()
        .position(|row| row.get("id").and_then(Value::as_str) == Some(provider))
    {
        Some(index) => out[index] = entry,
        None => out.push(entry),
    }
    Value::Array(out)
}

fn status_patch_plan(input: &Map<String, Value>) -> Map<String, Value> {
    let current = input_array(input, "current");
    let has_patch = input_bool(input, "hasProvidersPatch");
    let rows = input_array(input, "rows");
    let mut changed = Vec::new();
    let mut delete_ids = Vec::new();
    let mut resumed = Vec::new();
    let mut unready = false;
    if has_patch {
        for row in &rows {
            let id = row.get("id").and_then(Value::as_str).unwrap_or("");
            let state = row.get("state").and_then(Value::as_str).unwrap_or("");
            let row_off = row.get("off") == Some(&Value::Bool(true));
            let before = current.iter().find(|candidate| {
                candidate.get("id").and_then(Value::as_str) == Some(id)
            });
            let current_state = before.and_then(|candidate| candidate.get("state").and_then(Value::as_str));
            let current_off_not_true = before.is_some_and(|candidate| {
                candidate.get("off") != Some(&Value::Bool(true))
            });
            if state == "not-installed" {
                delete_ids.push(Value::String(id.to_string()));
            }
            if state == "available" && current_state != Some("available") {
                resumed.push(Value::String(id.to_string()));
            }
            if current_state == Some("available")
                && current_off_not_true
                && (state != "available" || row_off)
            {
                unready = true;
            }
            let before_state = before.and_then(|candidate| candidate.get("state").and_then(Value::as_str));
            let before_connection = before.and_then(|candidate| {
                candidate.get("connectionState").and_then(Value::as_str)
            });
            let next_connection = row.get("connectionState").and_then(Value::as_str);
            let unchanged = before.is_some_and(|_| {
                before_state == Some(state) && before_connection == next_connection
            });
            if !unchanged {
                let mut entry = Map::new();
                entry.insert("provider".to_string(), Value::String(id.to_string()));
                entry.insert(
                    "from".to_string(),
                    before_state.map_or(Value::Null, |text| Value::String(text.to_string())),
                );
                entry.insert("to".to_string(), Value::String(state.to_string()));
                entry.insert(
                    "connectionState".to_string(),
                    row.get("connectionState").cloned().unwrap_or(Value::Null),
                );
                entry.insert(
                    "version".to_string(),
                    row.get("version").cloned().unwrap_or(Value::Null),
                );
                entry.insert(
                    "message".to_string(),
                    row.get("message").cloned().unwrap_or(Value::Null),
                );
                changed.push(Value::Object(entry));
            }
        }
    }
    let mut out = Map::new();
    out.insert("changed".to_string(), Value::Array(changed));
    out.insert("deleteIds".to_string(), Value::Array(delete_ids));
    out.insert("resumed".to_string(), Value::Array(resumed));
    out.insert("unready".to_string(), Value::Bool(unready));
    out
}

fn sign_in_message(request: &Map<String, Value>) -> String {
    if let Some(custom) = input_str(request, "customText") {
        return custom.to_string();
    }
    let provider = input_str_or(request, "provider", "");
    let key = match provider {
        "pi" => "piText",
        "muse" => "museText",
        "inception" => "inceptionText",
        "deepseek" => "deepseekText",
        "openrouter" => "openrouterText",
        "hermes" => "hermesText",
        _ => "descriptorText",
    };
    input_str(request, key).unwrap_or("").to_string()
}

fn char_is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

fn char_is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn boundary_before(bytes: &[u8], pos: usize) -> bool {
    pos == 0 || !char_is_word(bytes[pos - 1])
}

fn boundary_after(bytes: &[u8], pos: usize) -> bool {
    pos >= bytes.len() || !char_is_word(bytes[pos])
}

fn starts_ci(bytes: &[u8], pos: usize, needle: &[u8]) -> bool {
    pos + needle.len() <= bytes.len()
        && bytes[pos..pos + needle.len()].eq_ignore_ascii_case(needle)
}

fn find_cs(bytes: &[u8], needle: &[u8]) -> Vec<usize> {
    let mut out = Vec::new();
    if needle.is_empty() || needle.len() > bytes.len() {
        return out;
    }
    for start in 0..=bytes.len() - needle.len() {
        if &bytes[start..start + needle.len()] == needle {
            out.push(start);
        }
    }
    out
}

fn find_ci(bytes: &[u8], needle: &[u8]) -> Vec<usize> {
    let mut out = Vec::new();
    if needle.is_empty() || needle.len() > bytes.len() {
        return out;
    }
    for start in 0..=bytes.len() - needle.len() {
        if starts_ci(bytes, start, needle) {
            out.push(start);
        }
    }
    out
}

fn bounded_literal(bytes: &[u8], needle: &[u8]) -> bool {
    find_cs(bytes, needle)
        .iter()
        .any(|start| boundary_before(bytes, *start) && boundary_after(bytes, start + needle.len()))
}

fn bun_processor(text: &str) -> bool {
    let bytes = text.as_bytes();
    let prefix = b"this cpu is missing ";
    for start in find_ci(bytes, prefix) {
        if !boundary_before(bytes, start) {
            continue;
        }
        let mut pos = start + prefix.len();
        let token_start = pos;
        while pos < bytes.len() && !char_is_space(bytes[pos]) {
            pos += 1;
        }
        if pos == token_start {
            continue;
        }
        if !starts_ci(bytes, pos, b" support") {
            continue;
        }
        pos += " support".len();
        if bytes.get(pos) == Some(&b',') {
            pos += 1;
        }
        if bytes.get(pos) != Some(&b' ') {
            continue;
        }
        pos += 1;
        let agent_word_len = if starts_ci(bytes, pos, b"which") {
            5
        } else if starts_ci(bytes, pos, b"that") {
            4
        } else {
            continue;
        };
        pos += agent_word_len;
        if !starts_ci(bytes, pos, b" bun requires") {
            continue;
        }
        let end = pos + " bun requires".len();
        if boundary_after(bytes, end) {
            return true;
        }
    }
    false
}

fn compiled_processor(text: &str) -> bool {
    let bytes = text.as_bytes();
    let prefix = b"compiled with ";
    let suffix = b" enabled, but this feature is not available";
    for start in find_ci(bytes, prefix) {
        if !boundary_before(bytes, start) {
            continue;
        }
        let mut pos = start + prefix.len();
        let token_start = pos;
        while pos < bytes.len() && !char_is_space(bytes[pos]) {
            pos += 1;
        }
        if pos == token_start {
            continue;
        }
        if starts_ci(bytes, pos, suffix) && boundary_after(bytes, pos + suffix.len()) {
            return true;
        }
    }
    false
}

fn kernel_reason(text: &str) -> Option<&'static str> {
    let bytes = text.as_bytes();
    if bounded_literal(bytes, b"page-size.cc")
        || bounded_literal(bytes, b"Compile-time page size does not match")
    {
        return Some("error.provider.largeMemoryPages");
    }
    if bounded_literal(bytes, b"AF_INET6") || bounded_literal(bytes, b"enforce_kernel_ipv6_support") {
        return Some("error.provider.ipv6Missing");
    }
    None
}

fn exact_contains(bytes: &[u8], needle: &[u8]) -> bool {
    find_cs(bytes, needle).into_iter().next().is_some()
}

fn grok_default_model_not_allowed(text: &str) -> bool {
    let bytes = text.as_bytes();
    let first = b"(your default) isn't allowed by allowed_models";
    if find_cs(bytes, first)
        .iter()
        .any(|start| boundary_after(bytes, start + first.len()))
    {
        return true;
    }
    bounded_literal(bytes, b"None of your models are allowed by allowed_models")
}

fn exit_detail_key(request: &Map<String, Value>) -> Option<&'static str> {
    let detailed = input_str_or(request, "detailedMessage", "");
    let original = input_str_or(request, "originalMessage", "");
    let zero_limit = input_bool(request, "zeroRealtimeLimit");
    let detailed_bytes = detailed.as_bytes();
    let original_bytes = original.as_bytes();
    if bounded_literal(detailed_bytes, b"Database is not empty and has no session table") {
        return Some("error.provider.opencodeDatabaseNewer");
    }
    if bounded_literal(detailed_bytes, b"timed out waiting for state db backfill") {
        return Some("error.provider.codexStateBusy");
    }
    if grok_default_model_not_allowed(detailed) {
        return Some("error.provider.grokDefaultModelNotAllowed");
    }
    if exact_contains(original_bytes, b"(signal SIGKILL)") && zero_limit {
        return Some("error.provider.realtimeLimitZero");
    }
    if bun_processor(detailed)
        || (exact_contains(original_bytes, b"(signal SIGILL)") && compiled_processor(detailed))
    {
        return Some("error.provider.cpuUnsupported");
    }
    kernel_reason(detailed)
}

fn provider_failure_fields(
    provider: &str,
    is_sign_in: bool,
    is_codex: bool,
    codex_code: Option<&str>,
    version: Option<&str>,
    message: &str,
) -> Map<String, Value> {
    let (state, out_version) = if is_sign_in {
        ("sign-in-required", version.map(str::to_string))
    } else if is_codex && codex_code == Some("timeout") {
        ("error", version.map(str::to_string))
    } else if is_codex && codex_code == Some("outdated") {
        ("outdated", version.map(str::to_string))
    } else if is_codex
        && codex_code == Some("missing")
        && provider != "codex"
        && provider != "claude"
    {
        ("not-installed", None)
    } else {
        ("error", version.map(str::to_string))
    };
    let mut fields = Map::new();
    fields.insert("state".to_string(), Value::String(state.to_string()));
    fields.insert(
        "version".to_string(),
        out_version.map_or(Value::Null, Value::String),
    );
    fields.insert("message".to_string(), Value::String(message.to_string()));
    fields
}

fn connection_failure_apply(
    state: &RuntimeState,
    input: &Map<String, Value>,
) -> Map<String, Value> {
    let provider = input_str_or(input, "provider", "");
    let raw = input_str_or(input, "rawMessage", "");
    let redacted = input_str_or(input, "redactedMessage", "");
    let is_timeout = input_bool(input, "isTimeout");
    let source_key_match = input_bool(input, "sourceKeyMatch");
    let is_sign_in = input_bool(input, "isSignIn");
    let is_codex_cli = input_bool(input, "isCodexCli");
    let codex_code = input.get("codexCode").and_then(Value::as_str);
    let cli_failed = input_bool(input, "cliFailed");
    let version_input = input.get("version").and_then(Value::as_str);
    let keeps_released = input_bool(input, "keepsReleased");
    let has_active = input_bool(input, "hasActiveClient")
        || (keeps_released && state.set_has("released", provider));
    let has_provider = input_bool(input, "hasProvider");
    let cli_version = state.cli_field(provider, "version");
    let email = state.account_field(provider, "email");
    let fallback = format!(
        "OpenBot could not connect {}. Try again.",
        provider_label(provider)
    );
    let readable = source_key_match
        || is_sign_in
        || raw.starts_with("ChatGPT connection")
        || raw.starts_with("OpenBot");
    let message = if readable {
        redacted.to_string()
    } else {
        fallback
    };
    let kind = if has_active {
        "available"
    } else if is_codex_cli || cli_failed {
        "failureStatus"
    } else {
        "signInRequired"
    };
    let plan_version = if kind == "available" {
        cli_version.as_deref().or(version_input)
    } else if kind == "signInRequired" {
        version_input
    } else {
        None
    };
    let plan_email = if kind == "available" {
        email
    } else {
        None
    };
    let mut status_fields = Map::new();
    if kind == "failureStatus" {
        status_fields = provider_failure_fields(
            provider,
            is_sign_in,
            is_codex_cli,
            codex_code,
            version_input,
            redacted,
        );
    } else if kind == "available" {
        status_fields.insert("state".to_string(), Value::String("available".to_string()));
        status_fields.insert(
            "version".to_string(),
            plan_version
                .map(|text| Value::String(text.to_string()))
                .unwrap_or(Value::Null),
        );
        status_fields.insert("message".to_string(), Value::String(message.clone()));
        status_fields.insert(
            "email".to_string(),
            plan_email.unwrap_or(Value::Null),
        );
    } else {
        status_fields.insert(
            "state".to_string(),
            Value::String("sign-in-required".to_string()),
        );
        status_fields.insert(
            "version".to_string(),
            plan_version
                .map(|text| Value::String(text.to_string()))
                .unwrap_or(Value::Null),
        );
        status_fields.insert("message".to_string(), Value::String(message.clone()));
        status_fields.insert("email".to_string(), Value::Null);
    }
    let rows = input_array(input, "rows");
    let providers = status_update_fields(&rows, provider, &status_fields);
    let mut out = Map::new();
    out.insert(
        "recordError".to_string(),
        Value::Bool(is_timeout || !readable),
    );
    out.insert("providers".to_string(), providers);
    out.insert(
        "phase".to_string(),
        Value::String(if has_provider { "ready" } else { "blocked" }.to_string()),
    );
    out.insert(
        "chat".to_string(),
        Value::String(if has_provider { "ready" } else { "unavailable" }.to_string()),
    );
    out.insert(
        "statusMessage".to_string(),
        if has_provider {
            Value::Null
        } else {
            Value::String(message)
        },
    );
    out
}

fn main_log(level: &str, message: &str, fields: Value) -> Value {
    json!({
        "level": level,
        "message": message,
        "fields": fields,
    })
}

fn stderr_log(level: &str, message: &str, fields: Value) -> Value {
    json!({
        "stderr": true,
        "level": level,
        "message": message,
        "fields": fields,
    })
}

fn js_number_text(value: f64) -> String {
    if value.fract() == 0.0 {
        format!("{}", value as i64)
    } else {
        value.to_string()
    }
}

fn user_must_fix(reason: Option<&str>, known: &[String]) -> bool {
    reason.is_some_and(|reason| known.iter().any(|text| text == reason))
}

fn count_start_failure_core(
    state: &mut RuntimeState,
    provider: &str,
    reason: Option<&str>,
    known: &[String],
    logs: &mut Vec<Value>,
) -> (bool, bool) {
    let failures = state.map_number("startFailures", provider).unwrap_or(0.0) + 1.0;
    state.map_put_number("startFailures", provider, Some(failures));
    if failures < 3.0 {
        return (false, false);
    }
    let waits = user_must_fix(reason, known);
    if waits {
        state.set_add("startWaitsForUser", provider);
    } else {
        state.set_delete("startWaitsForUser", provider);
    }
    if failures == 3.0 || waits {
        logs.push(main_log(
            "warn",
            "OpenBot stopped starting a provider by itself.",
            json!({
                "provider": provider,
                "failures": failures,
                "waitsForUser": waits,
            }),
        ));
    }
    (true, true)
}

fn start_stopped_message(
    state: &RuntimeState,
    provider: &str,
    reason: Option<&str>,
    known: &[String],
    paused_message: &str,
) -> String {
    if state.set_has("startWaitsForUser", provider)
        && user_must_fix(reason, known)
        && let Some(reason) = reason
    {
        return reason.to_string();
    }
    paused_message.to_string()
}

fn handle_exit_apply(state: &mut RuntimeState, input: &Map<String, Value>) -> Map<String, Value> {
    let provider = input_str_or(input, "provider", "");
    let error_message = input_str(input, "errorMessage").unwrap_or("");
    let redacted_message = input_str_or(input, "redactedMessage", "");
    let now = input_f64(input, "nowMs").unwrap_or(0.0);
    let clients_count = input_f64(input, "clientsCount").unwrap_or(0.0);
    let rows = input_array(input, "rows");
    let known = input_string_list(input, "knownReasons");
    let paused_message = input_str_or(input, "pausedMessage", "");
    state.set_add("exitRecovery", provider);
    let ran_for = now - state.map_number("activatedAt", provider).unwrap_or(0.0);
    let mut logs: Vec<Value> = Vec::new();
    let stable = ran_for >= 120_000.0;
    if stable {
        state.map_remove("startFailures", provider);
    }
    let mut start_stopped = false;
    let mut clear_restart_timer = false;
    if !stable {
        let (stopped, clear) =
            count_start_failure_core(state, provider, Some(error_message), &known, &mut logs);
        start_stopped = stopped;
        clear_restart_timer = clear;
    }
    let attempts = state.map_number("restartAttempts", provider).unwrap_or(0.0);
    let stopped = start_stopped || attempts >= 3.0;
    let start_message = if start_stopped {
        start_stopped_message(
            state,
            provider,
            Some(error_message),
            &known,
            paused_message,
        )
    } else {
        redacted_message.to_string()
    };
    let version = state.cli_field(provider, "version");
    let mut patch = Map::new();
    patch.insert("state".to_string(), Value::String("error".to_string()));
    patch.insert(
        "version".to_string(),
        version.map_or(Value::Null, Value::String),
    );
    patch.insert("message".to_string(), Value::String(start_message));
    let providers = status_update_fields(&rows, provider, &patch);
    let another_ready = clients_count > 0.0 || state.set_size("released") > 0;
    let label = provider_label(provider);
    let mut out = Map::new();
    out.insert("providers".to_string(), providers);
    out.insert(
        "clearRestartTimer".to_string(),
        Value::Bool(clear_restart_timer),
    );
    out.insert("logs".to_string(), Value::Array(logs));
    if stopped {
        let status_message = if another_ready {
            Value::Null
        } else if start_stopped {
            Value::String(start_stopped_message(
                state,
                provider,
                Some(error_message),
                &known,
                paused_message,
            ))
        } else {
            Value::String(format!(
                "{} stopped repeatedly. Restart OpenBot after checking the CLI.",
                label
            ))
        };
        out.insert(
            "phase".to_string(),
            Value::String(if another_ready { "ready" } else { "blocked" }.to_string()),
        );
        out.insert(
            "chat".to_string(),
            Value::String(if another_ready { "ready" } else { "unavailable" }.to_string()),
        );
        out.insert("statusMessage".to_string(), status_message);
        out.insert("delayMs".to_string(), Value::Null);
    } else {
        let next_attempts = attempts + 1.0;
        state.map_put_number("restartAttempts", provider, Some(next_attempts));
        let delay = 500.0 * 2f64.powf(attempts);
        let status_message = if another_ready {
            Value::Null
        } else {
            Value::String(format!(
                "{} stopped. Retrying ({}/3)…",
                label,
                js_number_text(next_attempts)
            ))
        };
        out.insert(
            "phase".to_string(),
            Value::String(if another_ready { "ready" } else { "restarting" }.to_string()),
        );
        out.insert(
            "chat".to_string(),
            Value::String(if another_ready { "ready" } else { "unavailable" }.to_string()),
        );
        out.insert("statusMessage".to_string(), status_message);
        out.insert("delayMs".to_string(), json!(delay));
    }
    out
}

fn fallback_to_installed_cli_apply(
    state: &mut RuntimeState,
    input: &Map<String, Value>,
) -> Map<String, Value> {
    let provider = input_str_or(input, "provider", "");
    let cli_version = input.get("cliVersion").and_then(Value::as_str);
    let cli_source = input.get("cliSource").and_then(Value::as_str);
    let fallback_has = input_bool(input, "fallbackHas");
    let provider_is_opencode = input_bool(input, "providerIsOpencode");
    let same_major = input_bool(input, "sameMajor");
    let installed = state.map_get("passedOverClis", provider).cloned();
    let installed_source = installed
        .as_ref()
        .and_then(|value| value.get("source"))
        .and_then(Value::as_str);
    let installed_version = installed
        .as_ref()
        .and_then(|value| value.get("version"))
        .and_then(Value::as_str);
    let installed_incomplete = installed
        .as_ref()
        .and_then(|value| value.get("incomplete"))
        .and_then(Value::as_bool)
        == Some(true);
    let has_both = cli_version.is_some() && installed.is_some();
    let blocked = cli_source != Some("managed")
        || installed_source != Some("system")
        || installed_incomplete
        || fallback_has;
    let mut logs = Vec::new();
    let mut out = Map::new();
    if !has_both || blocked {
        out.insert("action".to_string(), Value::String("false".to_string()));
        out.insert("logs".to_string(), Value::Array(logs));
        return out;
    }
    if provider_is_opencode && !same_major {
        logs.push(main_log(
            "warn",
            "OpenBot's OpenCode did not start, and the installed OpenCode of another major version does not run.",
            json!({
                "provider": provider,
                "version": cli_version.unwrap_or(""),
                "installedVersion": installed_version.unwrap_or(""),
            }),
        ));
        out.insert("action".to_string(), Value::String("warnOnly".to_string()));
        out.insert("logs".to_string(), Value::Array(logs));
        return out;
    }
    logs.push(main_log(
        "warn",
        "OpenBot's provider CLI did not start, so the installed CLI runs.",
        json!({
            "provider": provider,
            "version": cli_version.unwrap_or(""),
            "installedVersion": installed_version.unwrap_or(""),
        }),
    ));
    state.map_remove("startFailures", provider);
    state.map_remove("restartAttempts", provider);
    out.insert("action".to_string(), Value::String("fallback".to_string()));
    out.insert("logs".to_string(), Value::Array(logs));
    out.insert(
        "fallbackProvider".to_string(),
        Value::String(input_str_or(input, "cliProvider", provider).to_string()),
    );
    out
}

fn schedule_start_retry_apply(state: &mut RuntimeState, input: &Map<String, Value>) -> Map<String, Value> {
    let provider = input_str_or(input, "provider", "");
    let schedule = input_bool(input, "schedule");
    let attempts = state.map_number("restartAttempts", provider).unwrap_or(0.0);
    let mut out = Map::new();
    if !schedule || attempts >= 3.0 {
        out.insert("delayMs".to_string(), Value::Null);
        return out;
    }
    state.map_put_number("restartAttempts", provider, Some(attempts + 1.0));
    out.insert("delayMs".to_string(), json!(5000.0 * 2f64.powf(attempts)));
    out
}

fn show_start_stopped_apply(state: &RuntimeState, input: &Map<String, Value>) -> Map<String, Value> {
    let provider = input_str_or(input, "provider", "");
    let rows = input_array(input, "rows");
    let known = input_string_list(input, "knownReasons");
    let paused_message = input_str_or(input, "pausedMessage", "");
    let row = rows
        .iter()
        .find(|row| row.get("id").and_then(Value::as_str) == Some(provider));
    let reason = row
        .and_then(|row| row.get("message"))
        .and_then(Value::as_str);
    let message = start_stopped_message(state, provider, reason, &known, paused_message);
    let version = state.cli_field(provider, "version").or_else(|| {
        row.and_then(|row| row.get("version"))
            .and_then(Value::as_str)
            .map(str::to_string)
    });
    let mut patch = Map::new();
    patch.insert("state".to_string(), Value::String("error".to_string()));
    patch.insert(
        "version".to_string(),
        version.map_or(Value::Null, Value::String),
    );
    patch.insert("message".to_string(), Value::String(message.clone()));
    let providers = status_update_fields(&rows, provider, &patch);
    let mut out = Map::new();
    out.insert("providers".to_string(), providers);
    out.insert("message".to_string(), Value::String(message));
    out
}

fn provider_mcp_server_name(name: &str) -> String {
    name.chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
                ch
            } else {
                '_'
            }
        })
        .collect()
}

fn grok_mcp_server_name(name: &str) -> String {
    let mut joined = String::new();
    let mut previous_underscore = false;
    for ch in name.chars() {
        if ch == '_' {
            if !previous_underscore {
                joined.push('_');
            }
            previous_underscore = true;
        } else {
            joined.push(ch);
            previous_underscore = false;
        }
    }
    let trimmed = joined.trim_end_matches('_');
    if trimmed.is_empty() {
        "server".to_string()
    } else if trimmed
        .chars()
        .next()
        .is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '_')
    {
        trimmed.to_string()
    } else {
        format!("_{trimmed}")
    }
}

fn bounded_message_match(message: &str, text: &str, before_url: bool, after_dot: bool) -> bool {
    if text.is_empty() {
        return false;
    }
    let mut from = 0usize;
    while from <= message.len() {
        let Some(relative) = message[from..].find(text) else {
            break;
        };
        let start = from + relative;
        let end = start + text.len();
        let before_ok = if before_url {
            let prefix = &message[..start];
            prefix.ends_with("//") || prefix.ends_with('@')
        } else {
            message[..start]
                .chars()
                .next_back()
                .is_none_or(|ch| !(ch.is_ascii_alphanumeric() || ch == '_' || ch == '-'))
        };
        let after_ok = message[end..].chars().next().is_none_or(|ch| {
            if after_dot {
                !(ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' || ch == '.')
            } else {
                !(ch.is_ascii_alphanumeric() || ch == '_' || ch == '-')
            }
        });
        if before_ok && after_ok {
            return true;
        }
        let advance = text.chars().next().map(char::len_utf8).unwrap_or(1);
        from = start + advance;
    }
    false
}

fn mcp_config_name(row: &Value) -> &str {
    row.get("name").and_then(Value::as_str).unwrap_or("")
}

fn is_built_in_mcp_id(id: &str) -> bool {
    id == "openbot-computer-use" || id == "openbot-github"
}

fn http_url_target(url: &str) -> (String, String) {
    let Some(scheme) = url.find("://") else {
        return (String::new(), String::new());
    };
    let rest = &url[scheme + 3..];
    let end = rest
        .find(|ch: char| ch == '/' || ch == '?' || ch == '#')
        .unwrap_or(rest.len());
    let authority = &rest[..end];
    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    if host_port.is_empty() {
        return (String::new(), String::new());
    }
    let host = host_port.to_ascii_lowercase();
    let path = if end < rest.len() && rest.as_bytes()[end] == b'/' {
        let tail = &rest[end..];
        let path_end = tail
            .find(|ch: char| ch == '?' || ch == '#')
            .unwrap_or(tail.len());
        tail[..path_end].to_string()
    } else {
        "/".to_string()
    };
    (host, path)
}

fn configured_mcp_server(
    configs: &[Value],
    handed_off: &[String],
    message: &str,
) -> Option<(String, bool)> {
    let mut by_host: Vec<(usize, String)> = Vec::new();
    for (index, config) in configs.iter().enumerate() {
        let parsed = if config.get("host").is_none() || config.get("path").is_none() {
            if config.get("transport").and_then(Value::as_str) == Some("http") {
                http_url_target(config.get("url").and_then(Value::as_str).unwrap_or(""))
            } else {
                (String::new(), String::new())
            }
        } else {
            (String::new(), String::new())
        };
        let host = config
            .get("host")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or(parsed.0);
        if !host.is_empty() && bounded_message_match(message, &host, true, true) {
            let path = config
                .get("path")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or(parsed.1);
            by_host.push((index, path));
        }
    }
    by_host.sort_by(|left, right| {
        right
            .1
            .encode_utf16()
            .count()
            .cmp(&left.1.encode_utf16().count())
    });
    let by_url = by_host
        .iter()
        .find(|(_, path)| path != "/" && message.contains(path.as_str()))
        .or_else(|| by_host.first());
    if let Some((index, _)) = by_url {
        let config = &configs[*index];
        return Some((
            mcp_config_name(config).to_string(),
            config.get("id").and_then(Value::as_str).is_some_and(is_built_in_mcp_id),
        ));
    }
    let named = |name: &str| -> bool {
        let given = provider_mcp_server_name(name);
        (!name.is_empty() && bounded_message_match(message, name, false, false))
            || (given.chars().any(|ch| ch.is_ascii_alphanumeric())
                && (bounded_message_match(message, &given, false, false)
                    || bounded_message_match(message, &grok_mcp_server_name(&given), false, false)))
    };
    if let Some(config) = configs
        .iter()
        .find(|config| named(mcp_config_name(config)))
    {
        return Some((
            mcp_config_name(config).to_string(),
            config.get("id").and_then(Value::as_str).is_some_and(is_built_in_mcp_id),
        ));
    }
    handed_off
        .iter()
        .find(|name| named(name))
        .map(|name| (name.clone(), false))
}

fn classify_diagnostic(message: &str) -> Value {
    openbot_provider_diagnostics::run(json!({
        "op": "classify",
        "message": message,
    }))
    .unwrap_or_else(|_| json!({}))
}

fn classify_diagnostic2(message: &str) -> Value {
    openbot_provider_diagnostics::run(json!({
        "op": "classify2",
        "message": message,
    }))
    .unwrap_or_else(|_| json!({}))
}

fn classify_flag(classification: &Value, key: &str) -> bool {
    classification.get(key).and_then(Value::as_bool).unwrap_or(false)
}

static LOG_TIMESTAMP_PREFIX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}(?:\.[0-9]+)?(?:Z|[+-][0-9]{2}:?[0-9]{2})?\s+",
    )
    .expect("timestamp regex")
});

fn strip_log_timestamp(message: &str) -> String {
    let stripped = LOG_TIMESTAMP_PREFIX.replace(message, "");
    stripped.into_owned()
}

fn diagnostic_apply(input: &Map<String, Value>) -> Map<String, Value> {
    let provider = input_str_or(input, "provider", "");
    let redacted = input_str_or(input, "redacted", "");
    let message = input_str_or(input, "message", "");
    let during_stop = input_bool(input, "originDuringStop");
    let origin_stderr = input_bool(input, "originStderr");
    let reports_usage = input_bool(input, "reportsUsage");
    let key_only = input_bool(input, "keyOnly");
    let configs = input_array(input, "configs");
    let handed_off = input_string_list(input, "handedOff");
    let mut logs: Vec<Value> = Vec::new();
    let mut out = Map::new();
    let redacted_class = classify_diagnostic(redacted);
    let message_class = classify_diagnostic(message);
    let message_class2 = classify_diagnostic2(message);
    let mut emit: Option<String> = None;
    let mut refresh_limit = false;
    let mut mcp_report: Option<Value> = None;
    if during_stop {
        logs.push(stderr_log(
            "warn",
            "A provider wrote an error while OpenBot stopped it.",
            json!({"provider": provider, "message": message}),
        ));
    } else if classify_flag(&redacted_class, "sessionClosing") {
        logs.push(stderr_log(
            "warn",
            "A provider did not start an MCP server of a closing session.",
            json!({"provider": provider, "message": message}),
        ));
    } else if classify_flag(&message_class, "subsystem") && !classify_flag(&message_class, "toolCall") {
        let found = configured_mcp_server(&configs, &handed_off, redacted);
        let built_in = found.as_ref().is_some_and(|(_, built_in)| *built_in);
        if !built_in {
            let server = found.map(|(name, _)| name);
            logs.push(stderr_log(
                "warn",
                "A provider reported an MCP server failure.",
                json!({
                    "provider": provider,
                    "server": server.clone().map_or(Value::Null, Value::String),
                    "message": message,
                }),
            ));
            if let Some(server) = server
                && !server.is_empty()
                && provider != "codex"
            {
                mcp_report = Some(json!({"server": server, "message": redacted}));
            }
        } else if classify_flag(&message_class, "telemetry") {
            logs.push(stderr_log(
                "warn",
                "A provider reported a telemetry export failure.",
                json!({"provider": provider, "message": message}),
            ));
        } else if classify_flag(&message_class, "toolCall") {
            logs.push(stderr_log(
                "warn",
                "A provider reported a failed tool call.",
                json!({"provider": provider, "message": message}),
            ));
        } else if provider == "grok" && classify_flag(&message_class, "usageRead") {
            logs.push(stderr_log(
                "warn",
                "A provider reported a failed usage reading.",
                json!({"provider": provider, "message": message}),
            ));
        } else if classify_flag(&message_class, "acpHandler") {
            logs.push(stderr_log(
                "warn",
                "A provider logged a request that it answered with an error.",
                json!({"provider": provider, "message": message}),
            ));
        } else if classify_flag(&message_class2, "usageLimit")
            && provider != "cursor"
            && provider != "kimi"
            && reports_usage
        {
            logs.push(stderr_log(
                "warn",
                "A provider reported an exhausted usage limit.",
                json!({"provider": provider, "message": message}),
            ));
            refresh_limit = true;
        } else if provider == "codex" {
            logs.push(stderr_log(
                "warn",
                "Codex logged a diagnostic.",
                json!({"provider": provider, "message": message}),
            ));
        } else if provider == "grok" {
            logs.push(stderr_log(
                "warn",
                "Grok logged a diagnostic.",
                json!({"provider": provider, "message": message}),
            ));
        } else if provider == "hermes" {
            logs.push(stderr_log(
                "warn",
                "Hermes logged a diagnostic.",
                json!({"provider": provider, "message": message}),
            ));
        } else if provider == "acp" && origin_stderr {
            logs.push(stderr_log(
                "warn",
                "A custom agent logged a diagnostic.",
                json!({"provider": provider, "message": message}),
            ));
        } else if provider == "devin" && origin_stderr {
            logs.push(stderr_log(
                "warn",
                "Devin logged a diagnostic.",
                json!({"provider": provider, "message": message}),
            ));
        } else if provider == "mistral" {
            logs.push(stderr_log(
                "warn",
                "Mistral Vibe logged a diagnostic.",
                json!({"provider": provider, "message": message}),
            ));
        } else if classify_flag(&message_class2, "glogBelowError")
            || classify_flag(&message_class2, "rustLogBelowError")
            || classify_flag(&message_class2, "nodeWarning")
            || ((provider == "pi" || key_only) && classify_flag(&message_class2, "piWarning"))
        {
            logs.push(stderr_log(
                "info",
                "A provider logged an info or warning record.",
                json!({"provider": provider, "message": message}),
            ));
        } else if provider == "antigravity" {
            logs.push(stderr_log(
                "warn",
                "Gemini logged a diagnostic.",
                json!({"provider": provider, "message": message}),
            ));
        } else {
            emit = Some(strip_log_timestamp(message));
        }
    } else if classify_flag(&message_class, "telemetry") {
        logs.push(stderr_log(
            "warn",
            "A provider reported a telemetry export failure.",
            json!({"provider": provider, "message": message}),
        ));
    } else if classify_flag(&message_class, "toolCall") {
        logs.push(stderr_log(
            "warn",
            "A provider reported a failed tool call.",
            json!({"provider": provider, "message": message}),
        ));
    } else if provider == "grok" && classify_flag(&message_class, "usageRead") {
        logs.push(stderr_log(
            "warn",
            "A provider reported a failed usage reading.",
            json!({"provider": provider, "message": message}),
        ));
    } else if classify_flag(&message_class, "acpHandler") {
        logs.push(stderr_log(
            "warn",
            "A provider logged a request that it answered with an error.",
            json!({"provider": provider, "message": message}),
        ));
    } else if classify_flag(&message_class2, "usageLimit")
        && provider != "cursor"
        && provider != "kimi"
        && reports_usage
    {
        logs.push(stderr_log(
            "warn",
            "A provider reported an exhausted usage limit.",
            json!({"provider": provider, "message": message}),
        ));
        refresh_limit = true;
    } else if provider == "codex" {
        logs.push(stderr_log(
            "warn",
            "Codex logged a diagnostic.",
            json!({"provider": provider, "message": message}),
        ));
    } else if provider == "grok" {
        logs.push(stderr_log(
            "warn",
            "Grok logged a diagnostic.",
            json!({"provider": provider, "message": message}),
        ));
    } else if provider == "hermes" {
        logs.push(stderr_log(
            "warn",
            "Hermes logged a diagnostic.",
            json!({"provider": provider, "message": message}),
        ));
    } else if provider == "acp" && origin_stderr {
        logs.push(stderr_log(
            "warn",
            "A custom agent logged a diagnostic.",
            json!({"provider": provider, "message": message}),
        ));
    } else if provider == "devin" && origin_stderr {
        logs.push(stderr_log(
            "warn",
            "Devin logged a diagnostic.",
            json!({"provider": provider, "message": message}),
        ));
    } else if provider == "mistral" {
        logs.push(stderr_log(
            "warn",
            "Mistral Vibe logged a diagnostic.",
            json!({"provider": provider, "message": message}),
        ));
    } else if classify_flag(&message_class2, "glogBelowError")
        || classify_flag(&message_class2, "rustLogBelowError")
        || classify_flag(&message_class2, "nodeWarning")
        || ((provider == "pi" || key_only) && classify_flag(&message_class2, "piWarning"))
    {
        logs.push(stderr_log(
            "info",
            "A provider logged an info or warning record.",
            json!({"provider": provider, "message": message}),
        ));
    } else if provider == "antigravity" {
        logs.push(stderr_log(
            "warn",
            "Gemini logged a diagnostic.",
            json!({"provider": provider, "message": message}),
        ));
    } else {
        emit = Some(strip_log_timestamp(message));
    }
    out.insert("logs".to_string(), Value::Array(logs));
    out.insert(
        "emit".to_string(),
        emit.map_or(Value::Null, Value::String),
    );
    out.insert("refreshLimit".to_string(), Value::Bool(refresh_limit));
    out.insert("mcp".to_string(), mcp_report.unwrap_or(Value::Null));
    out
}

fn mcp_startup_apply(input: &Map<String, Value>) -> Map<String, Value> {
    let key = input.get("key").and_then(Value::as_str);
    let key_present = key.is_some_and(|text| !text.is_empty());
    let proceed = input_bool(input, "statusFailed") && key_present;
    let provider = input_str_or(input, "provider", "");
    let rows = input_array(input, "rows");
    let mut index: Option<usize> = None;
    if let Some(key_text) = key {
        for (position, row) in rows.iter().enumerate() {
            if key_text == format!("openbot_{}", provider_mcp_server_name(mcp_config_name(row))) {
                index = Some(position);
                break;
            }
        }
        if index.is_none() {
            for (position, row) in rows.iter().enumerate() {
                if key_text == provider_mcp_server_name(mcp_config_name(row)) {
                    index = Some(position);
                    break;
                }
            }
        }
        if index.is_none() {
            for (position, row) in rows.iter().enumerate() {
                if key_text == mcp_config_name(row) {
                    index = Some(position);
                    break;
                }
            }
        }
    }
    let config = index.and_then(|position| rows.get(position));
    let config_id = config.and_then(|row| row.get("id")).and_then(Value::as_str).unwrap_or("");
    let config_name = config.map(mcp_config_name);
    let built_in = is_built_in_mcp_id(config_id);
    let server = match config {
        Some(_) if !built_in => config_name.map(str::to_string),
        _ => None,
    };
    let github_key = if provider == "codex" {
        Some(format!(
            "openbot_{}",
            provider_mcp_server_name(config_name.unwrap_or(""))
        ))
    } else {
        config_name.map(str::to_string)
    };
    let github_key_matches = key.is_some() && github_key.as_deref() == key;
    let report_github = proceed && config_id == "openbot-github" && github_key_matches;
    let report_computer = proceed && config_id == "openbot-computer-use";
    let mut out = Map::new();
    out.insert("proceed".to_string(), Value::Bool(proceed));
    out.insert("reportGitHub".to_string(), Value::Bool(report_github));
    out.insert("reportComputer".to_string(), Value::Bool(report_computer));
    out.insert(
        "index".to_string(),
        index.map_or(Value::Null, |position| Value::from(position as u64)),
    );
    out.insert("builtIn".to_string(), Value::Bool(built_in));
    out.insert(
        "server".to_string(),
        server.map_or(Value::Null, Value::String),
    );
    out
}

fn js_truthy_value(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|number| number != 0.0 && !number.is_nan()),
        Value::String(text) => !text.is_empty(),
        _ => true,
    }
}

fn limit_has_window(limit: &Value) -> bool {
    let Some(record) = limit.as_object() else {
        return false;
    };
    ["primary", "secondary"]
        .iter()
        .any(|field| record.get(*field).is_some_and(js_truthy_value))
}

fn usage_window_resets(limit: &Value) -> Vec<f64> {
    let Some(record) = limit.as_object() else {
        return Vec::new();
    };
    let mut windows: Vec<&Value> = Vec::new();
    for field in ["primary", "secondary", "tertiary"] {
        if let Some(value) = record.get(field) {
            windows.push(value);
        }
    }
    if let Some(Value::Array(groups)) = record.get("groups") {
        for group in groups {
            if let Some(group_record) = group.as_object() {
                for field in ["primary", "secondary", "tertiary"] {
                    if let Some(value) = group_record.get(field) {
                        windows.push(value);
                    }
                }
            }
        }
    }
    windows
        .into_iter()
        .filter_map(Value::as_object)
        .filter_map(|window| window.get("resetsAt"))
        .filter_map(Value::as_f64)
        .filter(|number| number.is_finite())
        .collect()
}

fn usage_window_has_reset(limit: &Value, now_ms: f64) -> bool {
    let now_seconds = now_ms / 1000.0;
    usage_window_resets(limit)
        .iter()
        .any(|resets_at| *resets_at <= now_seconds)
}

fn usage_window_reset_since(limit: &Value, since_ms: f64, now_ms: f64) -> bool {
    let now_seconds = now_ms / 1000.0;
    let since_seconds = since_ms / 1000.0;
    usage_window_resets(limit)
        .iter()
        .any(|resets_at| *resets_at > since_seconds && *resets_at <= now_seconds)
}

fn read_failed_limit_value(provider: &str) -> Value {
    let mut limit = Map::new();
    limit.insert("id".to_string(), Value::String(provider.to_string()));
    limit.insert("primary".to_string(), Value::Null);
    limit.insert("secondary".to_string(), Value::Null);
    limit.insert("readFailed".to_string(), Value::Bool(true));
    Value::Object(limit)
}

fn kept_reading_value(
    state: &RuntimeState,
    provider: &str,
    read_at: f64,
    now_ms: f64,
) -> Option<Value> {
    if state.set_has("usageUnreported", provider) {
        return None;
    }
    let last = state
        .map_get("lastUsage", provider)
        .filter(|value| !value.is_null());
    if let Some(last) = last
        && !usage_window_reset_since(last, read_at, now_ms)
    {
        return Some(last.clone());
    }
    if state.set_has("usageReadFailed", provider) {
        return Some(read_failed_limit_value(provider));
    }
    None
}

fn keep_usage_value(state: &mut RuntimeState, provider: &str, usage: &Value) -> Option<Value> {
    let limit = usage
        .get("limits")
        .and_then(Value::as_array)
        .and_then(|limits| limits.first())
        .cloned()?;
    if !limit_has_window(&limit) {
        return None;
    }
    let mut stored = limit.as_object().cloned().unwrap_or_default();
    stored.insert("id".to_string(), Value::String(provider.to_string()));
    let stored = Value::Object(stored);
    state.set_delete("usageUnreported", provider);
    state.set_delete("usageReadFailed", provider);
    state.map_put("lastUsage", provider, stored.clone());
    Some(stored)
}

fn usage_finalize(
    state: &mut RuntimeState,
    provider: &str,
    usage: &Value,
    now_ms: f64,
    fallback: bool,
) -> Option<Value> {
    let limit = usage
        .get("limits")
        .and_then(Value::as_array)
        .and_then(|limits| limits.first());
    if fallback
        && let Some(last) = state
            .map_get("lastUsage", provider)
            .filter(|value| !value.is_null())
            .cloned()
        && !limit.is_some_and(limit_has_window)
        && !usage_window_has_reset(&last, now_ms)
    {
        return Some(last);
    }
    if !limit.is_some_and(limit_has_window) {
        state.set_add("usageUnreported", provider);
        state.set_delete("usageReadFailed", provider);
        return None;
    }
    keep_usage_value(state, provider, usage)
}

fn usage_start_paused(state: &RuntimeState, provider: &str, clients_has: bool) -> bool {
    state.map_number("startFailures", provider).unwrap_or(0.0) >= 3.0 && !clients_has
}

fn usage_read_plan(state: &RuntimeState, input: &Map<String, Value>) -> Map<String, Value> {
    let provider = input_str_or(input, "provider", "");
    let clients_has = input_bool(input, "clientsHas");
    let accounts_present = input_bool(input, "accountsPresent");
    let is_key_account = input_bool(input, "isKeyAccount");
    let usage_leaves_session = input_bool(input, "usageLeavesSession");
    let read_idle_usage = input_bool(input, "readIdleUsage");
    let reports_usage = input_bool(input, "reportsUsage");
    let now_ms = input_f64(input, "nowMs").unwrap_or(0.0);
    let mut out = Map::new();
    if provider == "opencode" {
        out.insert("action".to_string(), Value::String("readOpencode".to_string()));
        return out;
    }
    if provider == "cursor" {
        out.insert("action".to_string(), Value::String("readCursor".to_string()));
        return out;
    }
    if provider == "kimi" {
        if state.map_has("cli", provider) {
            out.insert("action".to_string(), Value::String("readKimi".to_string()));
        } else {
            out.insert("action".to_string(), Value::String("null".to_string()));
        }
        return out;
    }
    if !reports_usage {
        out.insert("action".to_string(), Value::String("null".to_string()));
        return out;
    }
    let codex_type = if provider == "codex" {
        state
            .account_field(provider, "type")
            .and_then(|value| value.as_str().map(str::to_string))
    } else {
        None
    };
    if codex_type.as_deref() == Some("apiKey")
        || codex_type.as_deref() == Some("codex-model-provider")
    {
        out.insert("action".to_string(), Value::String("null".to_string()));
        return out;
    }
    let released = state.set_has("released", provider) && !clients_has;
    let cli_present = state
        .map_get("cli", provider)
        .is_some_and(|value| !value.is_null());
    let use_released_cli = released
        && !state.set_has("usageUnreported", provider)
        && reports_usage
        && accounts_present
        && !is_key_account
        && !usage_leaves_session
        && cli_present
        && codex_type.as_deref() != Some("apiKey")
        && codex_type.as_deref() != Some("codex-model-provider");
    let kept = if released {
        state
            .map_get("lastUsage", provider)
            .filter(|value| !value.is_null())
            .cloned()
    } else {
        None
    };
    let has_reset = kept
        .as_ref()
        .is_some_and(|limit| usage_window_has_reset(limit, now_ms));
    let idle_read = kept.is_some()
        && has_reset
        && accounts_present
        && !is_key_account
        && usage_leaves_session
        && read_idle_usage
        && cli_present;
    if use_released_cli {
        out.insert("action".to_string(), Value::String("readReleased".to_string()));
        out.insert(
            "cli".to_string(),
            state.map_get("cli", provider).cloned().unwrap_or(Value::Null),
        );
        return out;
    }
    if idle_read {
        out.insert("action".to_string(), Value::String("readIdle".to_string()));
        return out;
    }
    if let Some(kept) = kept
        && !has_reset
    {
        out.insert("action".to_string(), Value::String("kept".to_string()));
        out.insert("limit".to_string(), kept);
        return out;
    }
    if released && state.set_has("usageUnreported", provider) {
        out.insert("action".to_string(), Value::String("null".to_string()));
        return out;
    }
    if released && accounts_present && !is_key_account && usage_leaves_session {
        out.insert("action".to_string(), Value::String("null".to_string()));
        return out;
    }
    if usage_start_paused(state, provider, clients_has) {
        out.insert("action".to_string(), Value::String("keptReading".to_string()));
        return out;
    }
    out.insert(
        "action".to_string(),
        Value::String(
            if clients_has {
                "refresh"
            } else {
                "ensure"
            }
            .to_string(),
        ),
    );
    out
}

fn provider_picker_order(provider: &str) -> Option<i32> {
    match provider {
        "claude" => Some(0),
        "codex" => Some(1),
        "grok" => Some(2),
        "opencode" => Some(3),
        "antigravity" => Some(4),
        "cursor" => Some(5),
        "cline" => Some(6),
        "kimi" => Some(7),
        "acp" => Some(7),
        "devin" => Some(8),
        "copilot" => Some(9),
        "mistral" => Some(10),
        "pi" => Some(11),
        "muse" => Some(12),
        "inception" => Some(13),
        "deepseek" => Some(14),
        "openrouter" => Some(15),
        "hermes" => Some(16),
        _ => None,
    }
}

fn sort_by_picker_order(providers: &mut [String]) {
    providers.sort_by(|left, right| {
        let left_order = provider_picker_order(left).unwrap_or(i32::MAX);
        let right_order = provider_picker_order(right).unwrap_or(i32::MAX);
        left_order.cmp(&right_order)
    });
}

fn usage_providers_plan(input: &Map<String, Value>) -> Map<String, Value> {
    let rows = input_array(input, "rows");
    let only = input.get("only").and_then(Value::as_str);
    let supported = input_string_list(input, "supported");
    let mut reconnecting: Vec<String> = Vec::new();
    let mut available: Vec<String> = Vec::new();
    let mut status_ids: Vec<String> = Vec::new();
    for row in &rows {
        let Some(id) = row.get("id").and_then(Value::as_str) else {
            continue;
        };
        if provider_picker_order(id).is_none() {
            continue;
        }
        if row.get("off") == Some(&Value::Bool(true)) {
            continue;
        }
        let connecting = row.get("connectionState").and_then(Value::as_str) == Some("connecting");
        let sign_in_pending = row.get("signInPending") == Some(&Value::Bool(true));
        if connecting && sign_in_pending {
            continue;
        }
        status_ids.push(id.to_string());
        if connecting {
            reconnecting.push(id.to_string());
        }
        if row.get("state").and_then(Value::as_str) == Some("available") {
            available.push(id.to_string());
        }
    }
    let mut providers: Vec<String> = status_ids
        .into_iter()
        .filter(|provider| {
            (only.is_none() || only == Some(provider.as_str()))
                && (available.iter().any(|known| known == provider)
                    || supported.iter().any(|known| known == provider))
        })
        .collect();
    sort_by_picker_order(&mut providers);
    json!({
        "providers": providers,
        "reconnecting": reconnecting,
        "available": available,
    })
    .as_object()
    .cloned()
    .unwrap_or_default()
}

fn account_usage_providers_plan(input: &Map<String, Value>) -> Map<String, Value> {
    let rows = input_array(input, "rows");
    let mut providers: Vec<String> = rows
        .iter()
        .filter(|row| row.get("off") != Some(&Value::Bool(true)))
        .filter(|row| row.get("connectionState").and_then(Value::as_str) != Some("connecting"))
        .filter_map(|row| row.get("id").and_then(Value::as_str))
        .filter(|id| provider_picker_order(id).is_some())
        .map(str::to_string)
        .collect();
    sort_by_picker_order(&mut providers);
    let mut out = Map::new();
    out.insert(
        "providers".to_string(),
        Value::Array(providers.into_iter().map(Value::String).collect()),
    );
    out
}

fn custom_usage_kept(state: &RuntimeState, agents: &[Value]) -> Vec<Value> {
    let mut out = Vec::new();
    for agent in agents {
        let Some(id) = agent.get("id").and_then(Value::as_str) else {
            continue;
        };
        let Some(text) = state
            .map_get("customAgentUsage", id)
            .and_then(|entry| entry.get("text"))
            .filter(|text| !text.is_null())
        else {
            continue;
        };
        let mut entry = Map::new();
        entry.insert("id".to_string(), Value::String(id.to_string()));
        entry.insert("text".to_string(), text.clone());
        out.push(Value::Object(entry));
    }
    out
}

fn custom_usage_plan(state: &mut RuntimeState, input: &Map<String, Value>) -> Map<String, Value> {
    let agents = input_array(input, "agents");
    let off_acp = input_bool(input, "offAcp");
    let clients_has_acp = input_bool(input, "clientsHasAcp");
    let now_ms = input_f64(input, "nowMs").unwrap_or(0.0);
    let active_ids: Vec<&str> = agents
        .iter()
        .filter_map(|agent| agent.get("id").and_then(Value::as_str))
        .collect();
    let stale: Vec<String> = state
        .map_entries("customAgentUsage")
        .into_iter()
        .filter(|(id, _)| !active_ids.iter().any(|known| *known == id.as_str()))
        .map(|(id, _)| id)
        .collect();
    for id in stale {
        state.map_remove("customAgentUsage", &id);
    }
    let kept = custom_usage_kept(state, &agents);
    let mut out = Map::new();
    out.insert("kept".to_string(), Value::Array(kept.clone()));
    if agents.is_empty() || off_acp {
        out.insert("read".to_string(), Value::Bool(false));
        out.insert("ensure".to_string(), Value::Bool(false));
        return out;
    }
    let read_within = |state: &RuntimeState, window_ms: f64| -> bool {
        agents.iter().all(|agent| {
            let Some(id) = agent.get("id").and_then(Value::as_str) else {
                return true;
            };
            let prompt = agent.get("prompt").and_then(Value::as_str);
            let Some(entry) = state.map_get("customAgentUsage", id) else {
                return false;
            };
            let entry_prompt = entry.get("prompt").and_then(Value::as_str);
            let read_at = entry.get("readAt").and_then(Value::as_f64);
            entry_prompt == prompt
                && read_at.is_some_and(|read_at| now_ms - read_at < window_ms)
        })
    };
    if read_within(state, 60_000.0)
        || (state.set_has("released", "acp") && read_within(state, 3_600_000.0))
        || usage_start_paused(state, "acp", clients_has_acp)
    {
        out.insert("read".to_string(), Value::Bool(false));
        out.insert("ensure".to_string(), Value::Bool(false));
        return out;
    }
    out.insert("read".to_string(), Value::Bool(true));
    out.insert(
        "ensure".to_string(),
        Value::Bool(!clients_has_acp),
    );
    out
}

fn model_refresh_begin(state: &mut RuntimeState, input: &Map<String, Value>) -> Value {
    let now = input_f64(input, "nowMs").unwrap_or(0.0);
    state.models_read_at = now;
    json!({"serial": state.error_serial as f64})
}

fn model_refresh_fresh_apply(state: &mut RuntimeState, input: &Map<String, Value>) -> Value {
    let serial_start = input_f64(input, "serialAtStart").unwrap_or(0.0);
    let providers = input_string_list(input, "providers");
    let mut changed = false;
    for provider in providers {
        let serial = state
            .map_get("lastErrors", &provider)
            .and_then(|error| error.get("serial"))
            .and_then(Value::as_f64);
        if serial.is_some_and(|serial| serial <= serial_start) {
            state.map_remove("lastErrors", &provider);
            changed = true;
        }
    }
    json!({"changed": changed})
}

fn model_timed_out_apply(state: &mut RuntimeState, input: &Map<String, Value>) -> Value {
    let providers = input_string_list(input, "providers");
    let mut held = Vec::new();
    let mut start = Vec::new();
    for provider in &providers {
        if state.set_has("relisting", provider) {
            held.push(Value::String(provider.clone()));
        }
    }
    for provider in &providers {
        if state.set_has("relisting", provider) {
            continue;
        }
        state.set_add("relisting", provider);
        start.push(Value::String(provider.clone()));
    }
    json!({"held": held, "start": start})
}

fn model_relist_finish_apply(state: &mut RuntimeState, input: &Map<String, Value>) -> Value {
    let provider = input_str_or(input, "provider", "");
    let serial_start = input_f64(input, "serialAtStart").unwrap_or(0.0);
    let serial = state
        .map_get("lastErrors", provider)
        .and_then(|error| error.get("serial"))
        .and_then(Value::as_f64);
    if serial.is_some_and(|serial| serial <= serial_start) {
        state.map_remove("lastErrors", provider);
    }
    Value::Null
}

fn reread_models_plan(state: &mut RuntimeState, input: &Map<String, Value>) -> Value {
    let now = input_f64(input, "nowMs").unwrap_or(0.0);
    let min_interval = input_f64(input, "minIntervalMs").unwrap_or(0.0);
    if now - state.models_read_at < min_interval {
        return json!({"providers": [], "serial": 0.0});
    }
    state.models_read_at = now;
    let providers = input_string_list(input, "providers");
    let off = input_string_list(input, "off");
    let relistable = input_string_list(input, "relistable");
    let selected: Vec<String> = providers
        .into_iter()
        .filter(|provider| {
            relistable.iter().any(|known| known == provider)
                && !off.iter().any(|known| known == provider)
                && !state.set_has("relisting", provider)
        })
        .collect();
    if selected.is_empty() {
        return json!({"providers": [], "serial": 0.0});
    }
    let serial = state.error_serial as f64;
    for provider in &selected {
        state.set_add("relisting", provider);
    }
    json!({"providers": selected, "serial": serial})
}

fn reread_provider_apply(state: &mut RuntimeState, input: &Map<String, Value>) -> Value {
    let provider = input_str_or(input, "provider", "");
    let serial_start = input_f64(input, "serialAtStart").unwrap_or(0.0);
    let serial = state
        .map_get("lastErrors", provider)
        .and_then(|error| error.get("serial"))
        .and_then(Value::as_f64);
    if serial.is_some_and(|serial| serial <= serial_start) {
        state.map_remove("lastErrors", provider);
        json!({"changed": true})
    } else {
        json!({"changed": false})
    }
}

fn relist_late_apply(state: &mut RuntimeState, input: &Map<String, Value>) -> Value {
    let provider = input_str_or(input, "provider", "");
    if !input_bool(input, "clientMatches") {
        return Value::String("ignore".to_string());
    }
    if state.set_has("relisting", provider) {
        state.set_add("lateRelists", provider);
        return Value::String("defer".to_string());
    }
    state.set_add("relisting", provider);
    Value::String("start".to_string())
}

fn release_relisting_apply(state: &mut RuntimeState, input: &Map<String, Value>) -> Value {
    let provider = input_str_or(input, "provider", "");
    state.set_delete("relisting", provider);
    let late = state.set_delete("lateRelists", provider);
    json!({"late": late})
}

fn pushed_usage_window(value: Option<&Value>) -> Value {
    let Some(used) = value
        .and_then(Value::as_object)
        .and_then(|record| record.get("usedPercent"))
        .and_then(Value::as_f64)
        .filter(|number| number.is_finite())
    else {
        return Value::Null;
    };
    let record = value.and_then(Value::as_object);
    let mut window = Map::new();
    window.insert(
        "usedPercent".to_string(),
        Value::Number(
            serde_json::Number::from_f64(used.clamp(0.0, 100.0)).unwrap_or_else(|| 0.into()),
        ),
    );
    let duration = record
        .and_then(|record| record.get("windowDurationMins"))
        .and_then(Value::as_f64)
        .filter(|number| number.is_finite());
    window.insert(
        "windowDurationMins".to_string(),
        duration
            .and_then(serde_json::Number::from_f64)
            .map_or(Value::Null, Value::Number),
    );
    let resets = record
        .and_then(|record| record.get("resetsAt"))
        .and_then(Value::as_f64)
        .filter(|number| number.is_finite());
    window.insert(
        "resetsAt".to_string(),
        resets
            .and_then(serde_json::Number::from_f64)
            .map_or(Value::Null, Value::Number),
    );
    Value::Object(window)
}

fn pushed_usage_limit(provider: &str, decoded: &Value) -> Option<Value> {
    let record = decoded.as_object()?;
    if let Some(limit_id) = record.get("limitId").and_then(Value::as_str)
        && limit_id != provider
    {
        return None;
    }
    let primary = pushed_usage_window(record.get("primary"));
    let secondary = pushed_usage_window(record.get("secondary"));
    if primary.is_null() && secondary.is_null() {
        return None;
    }
    let mut limit = Map::new();
    let id = record
        .get("limitId")
        .and_then(Value::as_str)
        .unwrap_or("codex");
    limit.insert("id".to_string(), Value::String(id.to_string()));
    limit.insert("primary".to_string(), primary);
    limit.insert("secondary".to_string(), secondary);
    if let Some(credits) = record.get("credits").and_then(Value::as_object) {
        let available = credits.get("available") == Some(&Value::Bool(true));
        limit.insert("creditsAvailable".to_string(), Value::Bool(available));
    }
    Some(Value::Object(limit))
}

fn apply_pushed_usage(state: &mut RuntimeState, input: &Map<String, Value>) -> Value {
    let provider = input_str_or(input, "provider", "");
    let client_matches = input_bool(input, "clientMatches");
    let codex_route_false = input_bool(input, "codexRouteFalse");
    let decoded = input.get("rateLimits").cloned().unwrap_or(Value::Null);
    let pushed = if !client_matches || codex_route_false || decoded.is_null() {
        None
    } else {
        pushed_usage_limit(provider, &decoded)
    };
    let Some(pushed) = pushed else {
        return json!({"proceed": false});
    };
    let mut limit = state
        .map_get("lastUsage", provider)
        .filter(|value| !value.is_null())
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let kept_primary = limit.get("primary").cloned().unwrap_or(Value::Null);
    let kept_secondary = limit.get("secondary").cloned().unwrap_or(Value::Null);
    limit.insert("id".to_string(), Value::String(provider.to_string()));
    let pushed_object = pushed.as_object().cloned().unwrap_or_default();
    let primary = pushed_object
        .get("primary")
        .filter(|value| !value.is_null())
        .cloned()
        .unwrap_or(kept_primary);
    limit.insert("primary".to_string(), primary);
    let secondary = pushed_object
        .get("secondary")
        .filter(|value| !value.is_null())
        .cloned()
        .unwrap_or(kept_secondary);
    limit.insert("secondary".to_string(), secondary);
    if let Some(credits) = pushed_object.get("creditsAvailable")
        && !credits.is_null()
    {
        limit.insert("creditsAvailable".to_string(), credits.clone());
    }
    let limit = Value::Object(limit);
    let unreported = state.set_keys("usageUnreported");
    let clients = input_string_list(input, "clients");
    let released = state.set_keys("released");
    let last_usage = state.map_entries("lastUsage");
    let failed = state.set_keys("usageReadFailed");
    let shown = |item: &str| {
        !unreported.iter().any(|known| known == item)
            && (clients.iter().any(|known| known == item)
                || released.iter().any(|known| known == item))
    };
    let mut limits: Vec<Value> = Vec::new();
    for (item, value) in &last_usage {
        if shown(item) {
            limits.push(value.clone());
        }
    }
    for item in &failed {
        if !last_usage.iter().any(|(key, _)| key == item) && shown(item) {
            limits.push(read_failed_limit_value(item));
        }
    }
    state.set_delete("usageUnreported", provider);
    state.set_delete("usageReadFailed", provider);
    state.map_put("lastUsage", provider, limit.clone());
    json!({"proceed": true, "limit": limit, "limits": limits})
}

fn codex_route_failed_apply(state: &mut RuntimeState, input: &Map<String, Value>) -> Value {
    let provider = input_str_or(input, "provider", "");
    if input_bool(input, "clientMatches") {
        state.map_remove("lastUsage", provider);
        state.map_remove("ownResetCredits", provider);
        state.set_add("usageUnreported", provider);
    }
    Value::Null
}

fn own_reset_credits_apply(state: &mut RuntimeState, input: &Map<String, Value>) -> Value {
    if input_bool(input, "clientMatches") {
        let provider = input_str_or(input, "provider", "");
        let value = input.get("available").cloned().unwrap_or(Value::Null);
        state.map_put("ownResetCredits", provider, value);
    }
    Value::Null
}

fn usage_refresh_apply(state: &mut RuntimeState, input: &Map<String, Value>) -> Value {
    let provider = input_str_or(input, "provider", "");
    if input_bool(input, "clientMatches") && input_bool(input, "isDefaultModel") {
        let usage = input.get("usage").cloned().unwrap_or(Value::Null);
        let _ = keep_usage_value(state, provider, &usage);
        json!({"gateSucceeded": true})
    } else {
        json!({"gateSucceeded": false})
    }
}

fn follow_signed_in_begin(state: &RuntimeState, input: &Map<String, Value>) -> Value {
    let provider = input_str_or(input, "provider", "");
    let signed_in = input_str_or(input, "signedInEmail", "");
    if !input_bool(input, "clientMatches") {
        return json!({"proceed": false, "email": ""});
    }
    let saved = match state.map_get("accounts", provider).filter(|value| !value.is_null()) {
        Some(saved) => saved,
        None => return json!({"proceed": false, "email": ""}),
    };
    let email = signed_in.to_lowercase();
    let saved_email = saved
        .get("email")
        .and_then(Value::as_str)
        .map(str::to_lowercase);
    if saved_email.as_deref() == Some(email.as_str()) {
        return json!({"proceed": false, "email": email});
    }
    let checked = input.get("checkedEmail").and_then(Value::as_str);
    if checked == Some(email.as_str()) {
        return json!({"proceed": false, "email": email});
    }
    json!({"proceed": true, "email": email})
}

fn adopt_account_check(state: &RuntimeState, input: &Map<String, Value>) -> Value {
    let provider = input_str_or(input, "provider", "");
    if !input_bool(input, "isCurrent") {
        return Value::Bool(false);
    }
    let Some(current) = state.map_get("accounts", provider).filter(|value| !value.is_null()) else {
        return Value::Bool(false);
    };
    let next = input.get("account").cloned().unwrap_or(Value::Null);
    if !current.is_object() || !next.is_object() {
        return Value::Bool(false);
    }
    let changed = ["type", "email", "organization", "planType"].iter().any(|key| {
        current.get(*key) != next.get(*key)
    });
    Value::Bool(changed)
}

fn forget_usage_apply(state: &mut RuntimeState, input: &Map<String, Value>) -> Value {
    let provider = input_str_or(input, "provider", "");
    state.map_remove("lastUsage", provider);
    state.set_delete("usageReadFailed", provider);
    let forgets = state.map_number("usageForgets", provider).unwrap_or(0.0) + 1.0;
    state.map_put_number("usageForgets", provider, Some(forgets));
    state.map_remove("ownResetCredits", provider);
    Value::Null
}

fn account_changed(previous: &Value, next: &Value) -> bool {
    ["type", "email", "organization", "planType"]
        .iter()
        .any(|key| previous.get(*key) != next.get(*key))
}

fn activation_apply(state: &mut RuntimeState, input: &Map<String, Value>) -> Map<String, Value> {
    let provider = input_str_or(input, "provider", "");
    let client_changed = input_bool(input, "clientChanged");
    let compaction_mode = input.get("compactionMode").cloned().unwrap_or(Value::Null);
    let cli = input.get("cli").cloned().unwrap_or(Value::Null);
    let account = input.get("account").cloned().unwrap_or(Value::Null);
    let now = input_f64(input, "nowMs").unwrap_or(0.0);
    let previous_cli = state
        .map_get("cli", provider)
        .filter(|value| !value.is_null())
        .cloned();
    let previous_account = state
        .map_get("accounts", provider)
        .filter(|value| !value.is_null())
        .cloned();
    let previous_activated_at = state.map_number("activatedAt", provider);
    let was_released = state.set_delete("released", provider);
    if !was_released && client_changed {
        let next = state.map_number("activations", provider).unwrap_or(0.0) + 1.0;
        state.map_put_number("activations", provider, Some(next));
    }
    state.map_put("compactionModes", provider, compaction_mode);
    if client_changed {
        state.map_put_number("activatedAt", provider, Some(now));
    }
    state.map_put("cli", provider, cli);
    let forget_usage = previous_account
        .as_ref()
        .is_some_and(|previous| account_changed(previous, &account));
    state.map_put("accounts", provider, account);
    let mut out = Map::new();
    out.insert(
        "previousCli".to_string(),
        previous_cli.unwrap_or(Value::Null),
    );
    out.insert(
        "previousAccount".to_string(),
        previous_account.unwrap_or(Value::Null),
    );
    out.insert(
        "previousActivatedAt".to_string(),
        previous_activated_at
            .and_then(serde_json::Number::from_f64)
            .map_or(Value::Null, Value::Number),
    );
    out.insert("forgetUsage".to_string(), Value::Bool(forget_usage));
    out
}

fn activation_restore_apply(state: &mut RuntimeState, input: &Map<String, Value>) {
    let provider = input_str_or(input, "provider", "");
    let previous_cli = input.get("previousCli").cloned().unwrap_or(Value::Null);
    if previous_cli.is_null() {
        state.map_remove("cli", provider);
    } else {
        state.map_put("cli", provider, previous_cli);
    }
    let previous_account = input.get("previousAccount").cloned().unwrap_or(Value::Null);
    if previous_account.is_null() {
        state.map_remove("accounts", provider);
    } else {
        state.map_put("accounts", provider, previous_account);
    }
    if let Some(at) = input.get("previousActivatedAt").and_then(Value::as_f64) {
        state.map_put_number("activatedAt", provider, Some(at));
    } else {
        state.map_remove("activatedAt", provider);
    }
}

fn activation_ready_apply(state: &RuntimeState, input: &Map<String, Value>) -> Value {
    let provider = input_str_or(input, "provider", "");
    let cli = input.get("cli").cloned().unwrap_or(Value::Null);
    let account = input.get("account").cloned().unwrap_or(Value::Null);
    let rows = input_array(input, "rows");
    let clients = input_string_list(input, "clientsProviders");
    let preferred = input_str_or(input, "preferredProvider", "");
    let primary = if clients
        .iter()
        .any(|known| known.as_str() == preferred)
    {
        preferred.to_string()
    } else if clients.iter().any(|known| known == "codex") {
        "codex".to_string()
    } else {
        provider.to_string()
    };
    let cli_version = state.cli_field(&primary, "version");
    let primary_account = state
        .map_get("accounts", &primary)
        .filter(|value| !value.is_null())
        .cloned()
        .unwrap_or(Value::Null);
    let mut patch = Map::new();
    patch.insert("state".to_string(), Value::String("available".to_string()));
    patch.insert(
        "version".to_string(),
        cli.get("version").cloned().filter(|value| !value.is_null()).unwrap_or(Value::Null),
    );
    patch.insert("message".to_string(), Value::Null);
    patch.insert(
        "email".to_string(),
        account.get("email").cloned().filter(|value| !value.is_null()).unwrap_or(Value::Null),
    );
    let providers = status_update_fields(&rows, provider, &patch);
    let mut out = Map::new();
    out.insert("primaryProvider".to_string(), Value::String(primary));
    out.insert("primaryAccount".to_string(), primary_account);
    out.insert(
        "cliVersion".to_string(),
        cli_version.map_or(Value::Null, Value::String),
    );
    out.insert("providers".to_string(), providers);
    Value::Object(out)
}

fn refresh_account_ready_apply(state: &mut RuntimeState, input: &Map<String, Value>) -> Value {
    let provider = input_str_or(input, "provider", "");
    let account = input.get("account").cloned().unwrap_or(Value::Null);
    let rows = input_array(input, "rows");
    state.map_put("accounts", provider, account.clone());
    let mut patch = Map::new();
    patch.insert("state".to_string(), Value::String("available".to_string()));
    patch.insert(
        "version".to_string(),
        state.cli_field(provider, "version").map_or(Value::Null, Value::String),
    );
    patch.insert("message".to_string(), Value::Null);
    patch.insert(
        "email".to_string(),
        account.get("email").cloned().filter(|value| !value.is_null()).unwrap_or(Value::Null),
    );
    patch.insert("checkError".to_string(), Value::Null);
    let providers = status_update_fields(&rows, provider, &patch);
    json!({"providers": providers})
}

fn refresh_account_signed_out_status_apply(input: &Map<String, Value>) -> Value {
    let provider = input_str_or(input, "provider", "");
    let rows = input_array(input, "rows");
    let mut patch = Map::new();
    patch.insert(
        "state".to_string(),
        Value::String("sign-in-required".to_string()),
    );
    patch.insert(
        "version".to_string(),
        input.get("version").cloned().unwrap_or(Value::Null),
    );
    patch.insert(
        "message".to_string(),
        input.get("message").cloned().unwrap_or(Value::Null),
    );
    patch.insert("email".to_string(), Value::Null);
    patch.insert("checkError".to_string(), Value::Null);
    let providers = status_update_fields(&rows, provider, &patch);
    json!({"providers": providers})
}

fn refresh_account_failure_apply(state: &RuntimeState, input: &Map<String, Value>) -> Value {
    let provider = input_str_or(input, "provider", "");
    let rows = input_array(input, "rows");
    let label = provider_label(provider);
    let email = state
        .map_get("accounts", provider)
        .and_then(|account| account.get("email"))
        .filter(|value| !value.is_null())
        .cloned()
        .unwrap_or(Value::Null);
    let mut patch = Map::new();
    patch.insert("state".to_string(), Value::String("available".to_string()));
    patch.insert(
        "version".to_string(),
        state.cli_field(provider, "version").map_or(Value::Null, Value::String),
    );
    patch.insert("message".to_string(), Value::Null);
    patch.insert("email".to_string(), email);
    patch.insert(
        "checkError".to_string(),
        Value::String(format!(
            "Could not verify {}. Keeping the existing connection.",
            label
        )),
    );
    let providers = status_update_fields(&rows, provider, &patch);
    json!({"providers": providers})
}

fn refresh_checking_apply(state: &RuntimeState, input: &Map<String, Value>) -> Value {
    let providers_input = input_string_list(input, "providers");
    let mut rows = input_array(input, "rows");
    for provider in providers_input {
        let mut patch = Map::new();
        patch.insert("state".to_string(), Value::String("checking".to_string()));
        patch.insert(
            "version".to_string(),
            state.cli_field(&provider, "version").map_or(Value::Null, Value::String),
        );
        patch.insert("message".to_string(), Value::Null);
        patch.insert(
            "email".to_string(),
            state
                .map_get("accounts", &provider)
                .and_then(|account| account.get("email"))
                .filter(|value| !value.is_null())
                .cloned()
                .unwrap_or(Value::Null),
        );
        patch.insert("checkError".to_string(), Value::Null);
        rows = status_update_fields(&rows, &provider, &patch)
            .as_array()
            .cloned()
            .unwrap_or_default();
    }
    json!({"providers": rows})
}

fn refresh_providers_select(state: &RuntimeState, input: &Map<String, Value>) -> Value {
    let providers_input = input_string_list(input, "providers");
    let off = input_string_list(input, "off");
    let clients = input_string_list(input, "clients");
    let automatic = input_bool(input, "automatic");
    let selected: Vec<Value> = providers_input
        .into_iter()
        .filter(|provider| !off.iter().any(|known| known == provider))
        .filter(|provider| {
            if !automatic {
                return true;
            }
            let paused = state.map_number("startFailures", provider).unwrap_or(0.0) >= 3.0
                && !clients.iter().any(|known| known == provider);
            !paused
        })
        .map(Value::String)
        .collect();
    Value::Array(selected)
}

fn set_connection_state_apply(state: &RuntimeState, input: &Map<String, Value>) -> Value {
    let provider = input_str_or(input, "provider", "");
    let rows = input_array(input, "rows");
    let clients_has = input_bool(input, "clientsHas");
    let connection_state = input_str_or(input, "connectionState", "connecting");
    let sign_in_pending = input_bool(input, "signInPending");
    let current = rows
        .iter()
        .find(|row| row.get("id").and_then(Value::as_str) == Some(provider));
    let current_state = current.and_then(|row| row.get("state")).and_then(Value::as_str);
    let state_value = if clients_has {
        "available".to_string()
    } else {
        current_state.unwrap_or("checking").to_string()
    };
    let version = state
        .cli_field(provider, "version")
        .map(Value::String)
        .or_else(|| {
            current
                .and_then(|row| row.get("version"))
                .cloned()
                .filter(|value| !value.is_null())
        })
        .unwrap_or(Value::Null);
    let email = state
        .map_get("accounts", provider)
        .and_then(|account| account.get("email"))
        .filter(|value| !value.is_null())
        .cloned()
        .or_else(|| {
            current
                .and_then(|row| row.get("email"))
                .cloned()
                .filter(|value| !value.is_null())
        })
        .unwrap_or(Value::Null);
    let mut patch = Map::new();
    patch.insert("state".to_string(), Value::String(state_value));
    patch.insert("version".to_string(), version);
    patch.insert("message".to_string(), Value::Null);
    patch.insert("email".to_string(), email);
    patch.insert(
        "connectionState".to_string(),
        Value::String(connection_state.to_string()),
    );
    patch.insert("signInPending".to_string(), Value::Bool(sign_in_pending));
    let providers = status_update_fields(&rows, provider, &patch);
    json!({"providers": providers})
}

fn clear_connection_state_apply(state: &RuntimeState, input: &Map<String, Value>) -> Value {
    let provider = input_str_or(input, "provider", "");
    let rows = input_array(input, "rows");
    let clients_has = input_bool(input, "clientsHas");
    let sign_in_required_message = input.get("signInRequiredMessage").cloned().unwrap_or(Value::Null);
    let current = rows
        .iter()
        .find(|row| row.get("id").and_then(Value::as_str) == Some(provider));
    let Some(current) = current else {
        return Value::Null;
    };
    let has_connection_state = current
        .get("connectionState")
        .is_some_and(js_truthy_value);
    if !has_connection_state {
        return Value::Null;
    }
    let current_state = current.get("state").cloned().unwrap_or(Value::Null);
    let signed_out = !clients_has && current_state.as_str() == Some("sign-in-required");
    let version = state
        .cli_field(provider, "version")
        .map(Value::String)
        .or_else(|| {
            current
                .get("version")
                .cloned()
                .filter(|value| !value.is_null())
        })
        .unwrap_or(Value::Null);
    let email = state
        .map_get("accounts", provider)
        .and_then(|account| account.get("email"))
        .filter(|value| !value.is_null())
        .cloned()
        .or_else(|| {
            current
                .get("email")
                .cloned()
                .filter(|value| !value.is_null())
        })
        .unwrap_or(Value::Null);
    let mut patch = Map::new();
    patch.insert(
        "state".to_string(),
        if clients_has {
            Value::String("available".to_string())
        } else {
            current_state
        },
    );
    patch.insert("version".to_string(), version);
    patch.insert(
        "message".to_string(),
        if signed_out {
            sign_in_required_message
        } else {
            Value::Null
        },
    );
    patch.insert("email".to_string(), email);
    let providers = status_update_fields(&rows, provider, &patch);
    json!({"providers": providers})
}

fn confined_key_apply(state: &RuntimeState, input: &Map<String, Value>) -> Value {
    let provider = input_str_or(input, "provider", "");
    let cli = state.map_get("cli", provider).filter(|value| !value.is_null());
    let executable = cli
        .and_then(|value| value.get("executable"))
        .cloned()
        .unwrap_or(Value::Null);
    let version = cli
        .and_then(|value| value.get("version"))
        .cloned()
        .unwrap_or(Value::Null);
    let activations = state.map_number("activations", provider).unwrap_or(0.0);
    let activation_value = if activations.fract() == 0.0 {
        Value::from(activations as i64)
    } else {
        serde_json::Number::from_f64(activations)
            .map_or(Value::Null, Value::Number)
    };
    let writable_roots = input
        .get("writableRoots")
        .cloned()
        .unwrap_or(Value::Null);
    let excluded_folders = input
        .get("excludedFolders")
        .cloned()
        .unwrap_or(Value::Null);
    let account_id = input
        .get("accountId")
        .cloned()
        .unwrap_or(Value::Null);
    let values = Value::Array(vec![
        executable,
        version,
        activation_value,
        writable_roots,
        excluded_folders,
        account_id,
    ]);
    Value::String(serde_json::to_string(&values).unwrap_or_default())
}

fn set_pool_in_use_apply(state: &mut RuntimeState, input: &Map<String, Value>) -> Value {
    let provider = input_str_or(input, "provider", "");
    let account_id = input.get("accountId").cloned().unwrap_or(Value::Null);
    let current = state
        .map_get("poolInUse", provider)
        .filter(|value| !value.is_null())
        .cloned()
        .unwrap_or(Value::Null);
    if current == account_id {
        return Value::Bool(false);
    }
    state.map_put("poolInUse", provider, account_id);
    Value::Bool(true)
}

fn account_kind_apply(state: &RuntimeState, input: &Map<String, Value>) -> Value {
    let provider = input_str_or(input, "provider", "");
    let account = match state.map_get("accounts", provider).filter(|value| !value.is_null()) {
        Some(account) => account,
        None => return Value::Null,
    };
    let kind = match account.get("type").and_then(Value::as_str) {
        Some(kind) => kind,
        None => return Value::Null,
    };
    let mut out = Map::new();
    out.insert("type".to_string(), Value::String(kind.to_string()));
    out.insert(
        "planType".to_string(),
        account
            .get("planType")
            .filter(|value| !value.is_null())
            .cloned()
            .unwrap_or(Value::Null),
    );
    Value::Object(out)
}

fn own_sign_in_uses_key_apply(state: &RuntimeState, input: &Map<String, Value>) -> Value {
    let provider = input_str_or(input, "provider", "");
    let is_key = state
        .map_get("accounts", provider)
        .and_then(|account| account.get("type"))
        .and_then(Value::as_str)
        == Some("claude-api-key");
    Value::Bool(is_key)
}

fn connect_filter_apply(state: &RuntimeState, input: &Map<String, Value>) -> Value {
    let requested = input_string_list(input, "requested");
    let off = input_string_list(input, "off");
    let clients = input_string_list(input, "clients");
    let filtered: Vec<String> = requested
        .into_iter()
        .filter(|provider| !off.iter().any(|known| known == provider))
        .collect();
    let stopped: Vec<String> = filtered
        .iter()
        .filter(|provider| {
            !clients.iter().any(|known| known == *provider)
                && state.map_number("startFailures", provider.as_str()).unwrap_or(0.0) >= 3.0
                && state.set_has("startWaitsForUser", provider.as_str())
        })
        .cloned()
        .collect();
    let remaining: Vec<String> = filtered
        .into_iter()
        .filter(|provider| !stopped.iter().any(|known| known == provider))
        .collect();
    json!({"stopped": stopped, "requested": remaining})
}

fn connect_prepare_apply(state: &RuntimeState, input: &Map<String, Value>) -> Value {
    let requested = input_string_list(input, "requested");
    let preserve_check_errors = input_bool(input, "preserveCheckErrors");
    let rows = input_array(input, "rows");
    let clients = input_string_list(input, "clients");
    let phase = input_str_or(input, "phase", "starting");
    let capabilities = input_object(input, "capabilities");
    let mut provider_rows = rows.clone();
    let mut previous = Map::new();
    for provider in &requested {
        let current = rows
            .iter()
            .find(|row| row.get("id").and_then(Value::as_str) == Some(provider));
        let previous_version = state.cli_field(provider, "version").or_else(|| {
            current
                .and_then(|row| row.get("version"))
                .and_then(Value::as_str)
                .map(str::to_string)
        });
        previous.insert(
            provider.clone(),
            previous_version
                .clone()
                .map_or(Value::Null, Value::String),
        );
        let has = clients.iter().any(|known| known == provider)
            || state.set_has("released", provider);
        let email = state
            .account_field(provider, "email")
            .unwrap_or(Value::Null);
        let check_error = if preserve_check_errors {
            current
                .and_then(|row| row.get("checkError"))
                .cloned()
                .unwrap_or(Value::Null)
        } else {
            Value::Null
        };
        let mut patch = Map::new();
        patch.insert(
            "state".to_string(),
            Value::String(if has { "available" } else { "checking" }.to_string()),
        );
        patch.insert(
            "version".to_string(),
            previous_version
                .map_or(Value::Null, Value::String),
        );
        patch.insert("message".to_string(), Value::Null);
        patch.insert("email".to_string(), email);
        patch.insert("checkError".to_string(), check_error);
        provider_rows = status_update_fields(&provider_rows, provider, &patch)
            .as_array()
            .cloned()
            .unwrap_or_default();
    }
    let had_clients = !clients.is_empty() || state.set_size("released") > 0;
    let mut status = Map::new();
    if had_clients {
        status.insert("providers".to_string(), Value::Array(provider_rows));
    } else {
        let mut merged_capabilities = capabilities;
        merged_capabilities.insert(
            "chat".to_string(),
            Value::String("unavailable".to_string()),
        );
        status.insert("phase".to_string(), Value::String(phase.to_string()));
        status.insert("auth".to_string(), json!({"kind": "unknown"}));
        status.insert("providers".to_string(), Value::Array(provider_rows));
        status.insert(
            "capabilities".to_string(),
            Value::Object(merged_capabilities),
        );
        status.insert(
            "message".to_string(),
            Value::String(
                if phase == "starting" {
                    "Starting local agent CLI…"
                } else {
                    "Restarting local agent CLI…"
                }
                .to_string(),
            ),
        );
    }
    json!({
        "previousVersions": Value::Object(previous),
        "status": Value::Object(status),
    })
}

fn connect_account_ready_apply(state: &mut RuntimeState, input: &Map<String, Value>) -> Value {
    let provider = input_str_or(input, "provider", "");
    let cli = input.get("cli").cloned().unwrap_or(Value::Null);
    let account = input.get("account").cloned().unwrap_or(Value::Null);
    let compaction_mode = input.get("compactionMode").cloned().unwrap_or(Value::Null);
    let now = input_f64(input, "nowMs").unwrap_or(0.0);
    let rows = input_array(input, "rows");
    if !state.set_has("released", provider) {
        let next = state.map_number("activations", provider).unwrap_or(0.0) + 1.0;
        state.map_put_number("activations", provider, Some(next));
    }
    state.map_put("cli", provider, cli.clone());
    state.set_delete("firstSignInFailureRechecked", provider);
    state.map_put("compactionModes", provider, compaction_mode);
    state.map_put_number("activatedAt", provider, Some(now));
    state.map_put("accounts", provider, account.clone());
    let mut patch = Map::new();
    patch.insert("state".to_string(), Value::String("available".to_string()));
    patch.insert(
        "version".to_string(),
        cli.get("version").cloned().unwrap_or(Value::Null),
    );
    patch.insert("message".to_string(), Value::Null);
    patch.insert(
        "email".to_string(),
        account
            .get("email")
            .cloned()
            .filter(|value| !value.is_null())
            .unwrap_or(Value::Null),
    );
    let providers = status_update_fields(&rows, provider, &patch);
    json!({"providers": providers})
}

fn connect_no_account_apply(state: &mut RuntimeState, input: &Map<String, Value>) -> Value {
    let provider = input_str_or(input, "provider", "");
    let rows = input_array(input, "rows");
    state.map_remove("startFailures", provider);
    let mut patch = Map::new();
    patch.insert(
        "state".to_string(),
        Value::String("sign-in-required".to_string()),
    );
    patch.insert(
        "version".to_string(),
        input.get("version").cloned().unwrap_or(Value::Null),
    );
    patch.insert(
        "message".to_string(),
        input.get("message").cloned().unwrap_or(Value::Null),
    );
    patch.insert("email".to_string(), Value::Null);
    let providers = status_update_fields(&rows, provider, &patch);
    json!({"providers": providers})
}

fn sign_in_recheck_woke_apply(state: &mut RuntimeState, input: &Map<String, Value>) -> Value {
    let provider = input_str_or(input, "provider", "");
    if state.set_has("released", provider) {
        return Value::Bool(true);
    }
    if !input_bool(input, "rechecksFirstSignInFailure") {
        return Value::Bool(false);
    }
    if state.set_has("firstSignInFailureRechecked", provider) {
        return Value::Bool(false);
    }
    state.set_add("firstSignInFailureRechecked", provider);
    Value::Bool(true)
}

fn connect_finalize_apply(state: &mut RuntimeState, input: &Map<String, Value>) -> Value {
    let requested = input_string_list(input, "requested");
    let activated = input_string_list(input, "activated");
    let clients = input_string_list(input, "clients");
    let failures = input_string_list(input, "failures");
    let others_follow = input_bool(input, "othersFollow");
    let notify_ready = input_bool(input, "notifyReady");
    let rows = input_array(input, "rows");
    let capabilities = input_object(input, "capabilities");
    let preferred = input_str_or(input, "preferredProvider", "");
    for provider in &requested {
        state.set_delete("released", provider);
    }
    let released_count = state.set_size("released");
    let mut out = Map::new();
    if clients.is_empty() && (released_count > 0 || others_follow) {
        out.insert("kind".to_string(), Value::String("status".to_string()));
        out.insert(
            "status".to_string(),
            json!({"providers": rows}),
        );
        return Value::Object(out);
    }
    if clients.is_empty() {
        let mut merged = capabilities;
        merged.insert(
            "chat".to_string(),
            Value::String("unavailable".to_string()),
        );
        out.insert("kind".to_string(), Value::String("status".to_string()));
        out.insert(
            "status".to_string(),
            json!({
                "phase": "blocked",
                "cliVersion": Value::Null,
                "auth": {"kind": "unknown"},
                "providers": rows,
                "capabilities": Value::Object(merged),
                "message": failures.join(" "),
            }),
        );
        return Value::Object(out);
    }
    let primary = if clients
        .iter()
        .any(|known| known.as_str() == preferred)
    {
        preferred.to_string()
    } else if clients.iter().any(|known| known == "codex") {
        "codex".to_string()
    } else {
        clients.first().cloned().unwrap_or_default()
    };
    for provider in &activated {
        state.map_remove("restartAttempts", provider);
        if notify_ready {
            state.set_delete("exitRecovery", provider);
        }
    }
    let primary_account = state
        .map_get("accounts", &primary)
        .filter(|value| !value.is_null())
        .cloned()
        .unwrap_or(Value::Null);
    let cli_version = state
        .cli_field(&primary, "version")
        .map_or(Value::Null, Value::String);
    let mut merged = capabilities;
    merged.insert("chat".to_string(), Value::String("ready".to_string()));
    merged.insert("browser".to_string(), Value::String("ready".to_string()));
    out.insert("kind".to_string(), Value::String("ready".to_string()));
    out.insert("primaryProvider".to_string(), Value::String(primary));
    out.insert("primaryAccount".to_string(), primary_account);
    out.insert("cliVersion".to_string(), cli_version);
    out.insert("providers".to_string(), Value::Array(rows));
    out.insert("capabilities".to_string(), Value::Object(merged));
    Value::Object(out)
}

fn start_plan_apply(state: &mut RuntimeState, input: &Map<String, Value>) -> Value {
    let drivers = input_array(input, "drivers");
    let off = input_string_list(input, "off");
    let preferred = input_str_or(input, "preferredProvider", "");
    let providers: Vec<String> = drivers
        .iter()
        .filter_map(|driver| driver.get("id").and_then(Value::as_str).map(str::to_string))
        .collect();
    let can_start: Vec<String> = providers
        .iter()
        .filter(|provider| {
            !off.iter().any(|known| known == *provider)
                && !(state.map_number("startFailures", provider.as_str()).unwrap_or(0.0) >= 3.0
                    && state.set_has("startWaitsForUser", provider.as_str()))
        })
        .cloned()
        .collect();
    let first = if can_start
        .iter()
        .any(|known| known.as_str() == preferred)
    {
        Some(preferred.to_string())
    } else {
        can_start.first().cloned()
    };
    let starts_pi = |provider: &str| {
        drivers.iter().any(|driver| {
            driver.get("id").and_then(Value::as_str) == Some(provider)
                && driver.get("startsPi") == Some(&Value::Bool(true))
        })
    };
    let mut others: Vec<String> = providers
        .iter()
        .filter(|provider| first.as_deref() != Some(provider.as_str()))
        .cloned()
        .collect();
    others.sort_by_key(|provider| starts_pi(provider));
    let others_follow = others
        .iter()
        .any(|provider| can_start.iter().any(|known| known == provider));
    json!({
        "providers": providers,
        "first": first.map_or(Value::Null, Value::String),
        "others": others,
        "othersFollow": others_follow,
    })
}

fn connect_timeout_apply(state: &mut RuntimeState, input: &Map<String, Value>) -> Value {
    let provider = input_str_or(input, "provider", "");
    let stage = input_str_or(input, "stage", "");
    let long = input_f64(input, "longStartTimeoutMs").unwrap_or(180_000.0);
    let start_timeout = input.get("startTimeoutMs").and_then(Value::as_f64);
    let known = input_string_list(input, "knownReasons");
    let paused_message = input_str_or(input, "pausedMessage", "");
    let disposed = input_bool(input, "disposed");
    let has_restart_timer = input_bool(input, "hasRestartTimer");
    let rows = input_array(input, "rows");
    let cli_version = input.get("cliVersion").and_then(Value::as_str);
    let previous_version = input.get("previousVersion").and_then(Value::as_str);
    if stage == "initialize" {
        let previous = state.map_number("slowStarts", provider).unwrap_or(0.0);
        let next = long
            .max(previous)
            .max(2.0 * start_timeout.unwrap_or(0.0))
            .min(4.0 * long);
        state.map_put_number("slowStarts", provider, Some(next));
    }
    let mut logs = Vec::new();
    let (stopped, clear_timer) =
        count_start_failure_core(state, provider, None, &known, &mut logs);
    if stopped {
        let stop_plan = show_start_stopped_apply(state, input);
        let mut out = stop_plan;
        out.insert("delayMs".to_string(), Value::Null);
        out.insert("clearRestartTimer".to_string(), Value::Bool(clear_timer));
        out.insert("logs".to_string(), Value::Array(logs));
        return Value::Object(out);
    }
    let retry_input = json!({
        "provider": provider,
        "schedule": !disposed,
    });
    let retry = match retry_input.as_object() {
        Some(record) => schedule_start_retry_apply(state, record),
        None => Map::new(),
    };
    let delay = retry.get("delayMs").and_then(Value::as_f64);
    let scheduled = delay.is_some();
    let retry_waits = has_restart_timer || scheduled;
    let message = if scheduled {
        input_str(input, "timedOutMessage").unwrap_or("")
    } else {
        input_str(input, "refreshedMessage").unwrap_or("")
    };
    let version = cli_version
        .or(previous_version)
        .map_or(Value::Null, |text| Value::String(text.to_string()));
    let mut patch = Map::new();
    patch.insert("state".to_string(), Value::String("error".to_string()));
    patch.insert("version".to_string(), version);
    patch.insert("message".to_string(), Value::String(message.to_string()));
    if retry_waits {
        patch.insert(
            "connectionState".to_string(),
            Value::String("connecting".to_string()),
        );
        patch.insert("signInPending".to_string(), Value::Bool(false));
    }
    let providers = status_update_fields(&rows, provider, &patch);
    json!({
        "providers": providers,
        "message": message,
        "delayMs": delay.map_or(Value::Null, |delay| {
            serde_json::Number::from_f64(delay)
                .map_or(Value::Null, Value::Number)
        }),
        "clearRestartTimer": false,
        "logs": logs,
    })
}

fn reload_cli_reset_apply(state: &mut RuntimeState, input: &Map<String, Value>) {
    let provider = input_str_or(input, "provider", "");
    state.map_remove("cli", provider);
    state.map_remove("startFailures", provider);
    state.map_remove("slowStarts", provider);
    state.map_remove("restartAttempts", provider);
}

fn reload_cli_post_start_apply(state: &mut RuntimeState, input: &Map<String, Value>) -> Value {
    let provider = input_str_or(input, "provider", "");
    let first_install = input_bool(input, "firstInstall");
    let rows = input_array(input, "rows");
    let cli_version = input_str_or(input, "cliVersion", "");
    let learned_wait_ms = input.get("learnedWaitMs").and_then(Value::as_f64);
    let timed_out = state.map_has("slowStarts", provider);
    if !timed_out
        && let Some(learned) = learned_wait_ms
    {
        state.map_put_number("slowStarts", provider, Some(learned));
    }
    if first_install && timed_out {
        return json!({"action": "return", "message": Value::Null});
    }
    let row = rows
        .iter()
        .find(|row| row.get("id").and_then(Value::as_str) == Some(provider));
    let message = row
        .and_then(|row| row.get("message"))
        .and_then(Value::as_str);
    let version = row
        .and_then(|row| row.get("version"))
        .and_then(Value::as_str);
    let state_name = row
        .and_then(|row| row.get("state"))
        .and_then(Value::as_str);
    if message == Some(input_str_or(input, "codexBusyMessage", ""))
        || message == Some(input_str_or(input, "realtimeLimitMessage", ""))
    {
        return json!({"action": "return", "message": Value::Null});
    }
    if (message == Some(input_str_or(input, "opencodeInternalMessage", ""))
        || message == Some(input_str_or(input, "opencodeStillStartingMessage", "")))
        && input_bool(input, "hasRestartTimer")
    {
        return json!({"action": "return", "message": Value::Null});
    }
    let acceptable_state = state_name == Some("available") || state_name == Some("sign-in-required");
    if version != Some(cli_version) || !acceptable_state {
        return json!({
            "action": "fail",
            "message": message.map_or(Value::Null, |text| Value::String(text.to_string())),
        });
    }
    json!({"action": "return", "message": Value::Null})
}

fn status_rows_apply(state: &RuntimeState, input: &Map<String, Value>) -> Value {
    let rows = input_array(input, "rows");
    let off = input_string_list(input, "off");
    let restarting = input_string_list(input, "restarting");
    let antigravity_key = input_bool(input, "antigravityKey");
    let muse_key = input_bool(input, "museKey");
    let muse_message = input_str_or(input, "museUnverifiedMessage", "");
    let extras = input_object(input, "extras");
    let model_sources = input_pairs(input, "modelSources");
    let mut out_rows: Vec<Value> = Vec::new();
    for row in &rows {
        let id = row.get("id").and_then(Value::as_str).unwrap_or("");
        if off.iter().any(|known| known == id) {
            let mut off_row = Map::new();
            off_row.insert("id".to_string(), Value::String(id.to_string()));
            off_row.insert("state".to_string(), Value::String("not-started".to_string()));
            off_row.insert("version".to_string(), Value::Null);
            off_row.insert("message".to_string(), Value::Null);
            off_row.insert("off".to_string(), Value::Bool(true));
            out_rows.push(Value::Object(off_row));
            continue;
        }
        let cli = state.map_get("cli", id);
        let cli_source = state.map_get("cliSources", id);
        let resolved = cli.or(cli_source);
        let source = resolved
            .and_then(|value| value.get("source"))
            .or_else(|| {
                cli_source.and_then(|value| value.get("source"))
            });
        let source_text = source.and_then(Value::as_str);
        let row_state = row.get("state").and_then(Value::as_str).unwrap_or("");
        let account_type = state
            .map_get("accounts", id)
            .and_then(|account| account.get("type"))
            .and_then(Value::as_str);
        let codex_type = state
            .map_get("accounts", "codex")
            .and_then(|account| account.get("type"))
            .and_then(Value::as_str);
        let source_present = source_text.is_some();
        let source_is_system = source_text == Some("system");
        let resolved_incomplete = resolved
            .and_then(|value| value.get("incomplete"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let passed = state.map_get("passedOverClis", id);
        let passed_present = passed.is_some();
        let passed_source = passed
            .and_then(|value| value.get("source"))
            .and_then(Value::as_str);
        let last_error = state.map_get("lastErrors", id);
        let last_error_present = last_error.is_some();
        let model_source = model_sources.get(id);
        let model_source_present = model_source.is_some();
        let unverified = id == "muse"
            && row_state == "available"
            && account_type == Some("muse-unverified");
        let cli_incomplete = source_is_system && resolved_incomplete;
        let include_other =
            passed_present && source_present && passed_source != source_text;
        let api_key_in_use = (id == "antigravity" && antigravity_key)
            || (id == "codex" && codex_type == Some("apiKey"))
            || (id == "muse" && muse_key);
        let mut map = row.as_object().cloned().unwrap_or_default();
        if unverified {
            map.insert(
                "state".to_string(),
                Value::String("sign-in-required".to_string()),
            );
            map.insert(
                "message".to_string(),
                Value::String(muse_message.to_string()),
            );
        }
        if let Some(text) = source_text
            && !text.is_empty()
        {
            map.insert("cliSource".to_string(), Value::String(text.to_string()));
        }
        if cli_incomplete {
            map.insert("cliIncomplete".to_string(), Value::Bool(true));
        }
        if include_other
            && let Some(value) = passed.and_then(|p| p.get("version"))
        {
            map.insert("otherCliVersion".to_string(), value.clone());
        }
        if last_error_present
            && let Some(error) = last_error
        {
            if let Some(value) = error.get("message") {
                map.insert("lastError".to_string(), value.clone());
            }
            if let Some(value) = error.get("at") {
                map.insert("lastErrorAt".to_string(), value.clone());
            }
        }
        if api_key_in_use {
            map.insert("apiKeyInUse".to_string(), Value::Bool(true));
        }
        if model_source_present
            && let Some(text) = model_source.and_then(Value::as_str)
            && !text.is_empty()
        {
            map.insert("modelSource".to_string(), Value::String(text.to_string()));
        }
        if let Some(extra) = extras.get(id) {
            if let Some(value) = extra.get("accounts")
                && !value.is_null()
            {
                map.insert("accounts".to_string(), value.clone());
            }
            if let Some(value) = extra.get("pool")
                && !value.is_null()
            {
                map.insert("accountPool".to_string(), value.clone());
            }
            if let Some(value) = extra.get("liveVoiceAccount")
                && !value.is_null()
            {
                map.insert("liveVoiceAccount".to_string(), value.clone());
            }
            if let Some(value) = extra.get("endpointsPending")
                && !value.is_null()
            {
                map.insert("endpointsPending".to_string(), value.clone());
            }
        }
        if restarting.iter().any(|known| known == id) {
            map.insert("restartPending".to_string(), Value::Bool(true));
        }
        out_rows.push(Value::Object(map));
    }
    Value::Array(out_rows)
}

fn mcp_server_failure_register(state: &mut RuntimeState, input: &Map<String, Value>) -> Value {
    let provider = input_str_or(input, "provider", "");
    let server = input_str_or(input, "server", "");
    let message = input_str_or(input, "message", "");
    let sign_in = match input.get("signIn").and_then(Value::as_bool) {
        Some(flag) => flag,
        None => {
            let class = classify_diagnostic(message);
            classify_flag(&class, "signIn")
        }
    };
    let kind = if sign_in {
        "sign_in".to_string()
    } else {
        let class = classify_diagnostic(message);
        class
            .get("kind")
            .and_then(Value::as_str)
            .unwrap_or("failed")
            .to_string()
    };
    let key = format!("{}\u{0}{}\u{0}{}", provider, server, kind);
    if state.set_has("reportedMcpFailures", &key) {
        return json!({"report": false, "kind": kind});
    }
    state.set_add("reportedMcpFailures", &key);
    json!({"report": true, "kind": kind})
}

fn connect_failure_status_apply(state: &RuntimeState, input: &Map<String, Value>) -> Value {
    let provider = input_str_or(input, "provider", "");
    let is_sign_in = input_bool(input, "isSignIn");
    let is_codex_cli = input_bool(input, "isCodexCli");
    let codex_code = input.get("codexCode").and_then(Value::as_str);
    let version_input = input.get("version").and_then(Value::as_str);
    let failure_message = input_str_or(input, "failureMessage", "");
    let rows = input_array(input, "rows");
    let failure = provider_failure_fields(
        provider,
        is_sign_in,
        is_codex_cli,
        codex_code,
        version_input,
        failure_message,
    );
    let providers = status_update_fields(&rows, provider, &failure);
    let failure_value = Value::Object(failure);
    json!({
        "providers": providers,
        "failure": failure_value,
    })
}

fn reload_config_start_apply(state: &mut RuntimeState, input: &Map<String, Value>) -> Value {
    let harness = input_str_or(input, "harness", "");
    state.set_delete("environmentReloadPending", harness);
    state.map_remove("environmentReloadWaitsSince", harness);
    if !input_bool(input, "clientsHas") {
        if state.set_has("released", harness) {
            return Value::String("ensure".to_string());
        }
        if input_bool(input, "waitsForEndpoint") {
            return Value::String("start".to_string());
        }
        return Value::String("none".to_string());
    }
    Value::String("check".to_string())
}

fn reload_config_failure_apply(state: &mut RuntimeState, input: &Map<String, Value>) -> Value {
    let harness = input_str_or(input, "harness", "");
    if input_bool(input, "busy") {
        state.set_add("environmentReloadPending", harness);
        return json!({"status": "skipped-busy", "wake": false});
    }
    let wake = !input_bool(input, "clientsHas") && state.set_has("released", harness);
    json!({"status": "restarted", "wake": wake})
}

fn reload_env_begin_apply(state: &mut RuntimeState, input: &Map<String, Value>) -> Value {
    let provider = input_str_or(input, "provider", "");
    let waiting_since = input_f64(input, "waitingSince").unwrap_or(0.0);
    state.set_delete("environmentReloadPending", provider);
    state.map_remove("environmentReloadWaitsSince", provider);
    if !input_bool(input, "clientsHas") {
        return Value::Bool(false);
    }
    if input_bool(input, "busy") || input_bool(input, "holdsWork") {
        state.set_add("environmentReloadPending", provider);
        state.map_put_number("environmentReloadWaitsSince", provider, Some(waiting_since));
        return Value::Bool(false);
    }
    Value::Bool(true)
}

fn reload_env_failure_apply(state: &mut RuntimeState, input: &Map<String, Value>) -> Value {
    let provider = input_str_or(input, "provider", "");
    if input_bool(input, "busy") {
        state.set_add("environmentReloadPending", provider);
        return json!({"status": "wait", "wake": false});
    }
    let wake = input_bool(input, "endpointHarness")
        && !input_bool(input, "clientsHas")
        && state.set_has("released", provider);
    json!({"status": "restarted", "wake": wake})
}

fn side_client_plan_apply(state: &RuntimeState, input: &Map<String, Value>) -> Value {
    let provider = input_str_or(input, "provider", "");
    let cli_present = state.map_has("cli", provider);
    let code = if provider == "acp" && input_bool(input, "removingCustomRuntime") {
        "removeBusy"
    } else if !cli_present || !input_bool(input, "clientsHas") {
        "connectFirst"
    } else if input_bool(input, "accountPresent") && !input_bool(input, "accountsSupported") {
        "unsupported"
    } else if input_bool(input, "hasFactory") {
        "factory"
    } else if input_bool(input, "purposeMedia") && input_bool(input, "driverHasMedia") {
        "media"
    } else if input_bool(input, "driverHasProfile") {
        "profile"
    } else {
        "client"
    };
    Value::String(code.to_string())
}

fn cli_update_acquire_apply(state: &mut RuntimeState, input: &Map<String, Value>) {
    let provider = input_str_or(input, "provider", "");
    state.set_delete("updatesWhenIdle", provider);
    state.set_add("replacingCli", provider);
}

fn cli_update_cleanup_apply(state: &mut RuntimeState, input: &Map<String, Value>) {
    let provider = input_str_or(input, "provider", "");
    state.set_delete("environmentReloadPending", provider);
    state.map_remove("environmentReloadWaitsSince", provider);
}

fn cli_update_targets_apply(input: &Map<String, Value>) -> Value {
    let provider = input_str_or(input, "provider", "");
    let drivers = input_array(input, "drivers");
    let off = input_string_list(input, "off");
    let mut out = Vec::new();
    for driver in drivers {
        let id = driver.get("id").and_then(Value::as_str).unwrap_or("");
        let cli_provider = driver
            .get("cliProvider")
            .and_then(Value::as_str)
            .unwrap_or(id);
        if cli_provider != provider || off.iter().any(|known| known == id) {
            continue;
        }
        out.push(Value::String(id.to_string()));
    }
    Value::Array(out)
}

fn mcp_fixed_failure_register(state: &mut RuntimeState, input: &Map<String, Value>) -> Value {
    let provider = input_str_or(input, "provider", "");
    let server_id = input_str_or(input, "serverId", "");
    let key = format!("{}\0{}", provider, server_id);
    if state.set_has("reportedMcpFailures", &key) {
        return Value::Bool(false);
    }
    state.set_add("reportedMcpFailures", &key);
    Value::Bool(true)
}

fn extended_op(
    op: &str,
    input: &Map<String, Value>,
    state: &mut RuntimeState,
) -> Result<Option<Value>, String> {
    let mut normalized = input.clone();
    for (short, long) in [("O", "account"), ("J", "accountId"), ("i", "accountPresent"), ("q", "accountsPresent"), ("j", "accountsSupported"), ("c", "antigravityKey"), ("z", "available"), ("F", "busy"), ("aB", "capabilities"), ("a9", "checkedEmail"), ("aD", "cli"), ("a0", "cliSource"), ("at", "cliVersion"), ("T", "clientChanged"), ("K", "clientMatches"), ("M", "clients"), ("aW", "clientsCount"), ("h", "clientsHas"), ("B", "clientsHasAcp"), ("Y", "clientsProviders"), ("au", "codexBusyMessage"), ("an", "codexCode"), ("L", "codexRouteFalse"), ("U", "compactionMode"), ("aS", "configs"), ("bb", "current"), ("Z", "customText"), ("ad", "deepseekText"), ("ag", "descriptorText"), ("Q", "detailedMessage"), ("aG", "disposed"), ("m", "driverHasMedia"), ("n", "driverHasProfile"), ("C", "drivers"), ("aV", "errorMessage"), ("I", "excludedFolders"), ("aK", "failureMessage"), ("aL", "failures"), ("w", "fallback"), ("a1", "fallbackHas"), ("aT", "handedOff"), ("ap", "hasActiveClient"), ("k", "hasFactory"), ("aq", "hasProvider"), ("bc", "hasProvidersPatch"), ("ay", "hasRestartTimer"), ("af", "hermesText"), ("G", "holdsWork"), ("ac", "inceptionText"), ("am", "isCodexCli"), ("ba", "isCurrent"), ("a8", "isDefaultModel"), ("r", "isKeyAccount"), ("al", "isSignIn"), ("aj", "isTimeout"), ("aR", "keyOnly"), ("aF", "knownReasons"), ("ar", "learnedWaitMs"), ("as", "longStartTimeoutMs"), ("P", "message"), ("a6", "minIntervalMs"), ("d", "museKey"), ("ab", "museText"), ("e", "museUnverifiedMessage"), ("aN", "notifyReady"), ("v", "nowMs"), ("b", "off"), ("A", "offAcp"), ("o", "only"), ("aw", "opencodeInternalMessage"), ("ax", "opencodeStillStartingMessage"), ("ae", "openrouterText"), ("aP", "originDuringStop"), ("aQ", "originStderr"), ("R", "originalMessage"), ("aM", "othersFollow"), ("aX", "pausedMessage"), ("aa", "piText"), ("D", "preferredProvider"), ("aA", "preserveCheckErrors"), ("W", "previousAccount"), ("X", "previousActivatedAt"), ("V", "previousCli"), ("aH", "previousVersion"), ("aO", "provider"), ("a2", "providerIsOpencode"), ("N", "providers"), ("l", "purposeMedia"), ("y", "readAt"), ("t", "readIdleUsage"), ("av", "realtimeLimitMessage"), ("aZ", "reason"), ("aC", "rechecksFirstSignInFailure"), ("ai", "redactedMessage"), ("aJ", "refreshedMessage"), ("x", "refused"), ("a5", "relistable"), ("g", "removingCustomRuntime"), ("u", "reportsUsage"), ("az", "requested"), ("f", "restarting"), ("a", "rows"), ("a3", "sameMajor"), ("a4", "serialAtStart"), ("a7", "signIn"), ("ah", "signInRequiredMessage"), ("ak", "sourceKeyMatch"), ("aE", "startTimeoutMs"), ("aU", "statusFailed"), ("p", "supported"), ("aY", "timedOutAfterMs"), ("aI", "timedOutMessage"), ("s", "usageLeavesSession"), ("ao", "version"), ("E", "waitsForEndpoint"), ("H", "writableRoots"), ("S", "zeroRealtimeLimit")] {
        if let Some(value) = normalized.remove(short) {
            normalized.insert(long.to_string(), value);
        }
    }
    extended_op_inner(op, &normalized, state)
}

fn extended_op_inner(
    op: &str,
    input: &Map<String, Value>,
    state: &mut RuntimeState,
) -> Result<Option<Value>, String> {
    let value = match op {
        "providerRuntime.setStatusApply" => {
            let plan = status_patch_plan(input);
            if let Some(ids) = plan.get("deleteIds").and_then(Value::as_array) {
                for id in ids {
                    if let Some(text) = id.as_str() {
                        state.map_remove("lastErrors", text);
                    }
                }
            }
            Value::Object(plan)
        }
        "providerRuntime.signInMessage" => Value::String(sign_in_message(input)),
        "providerRuntime.exitDetailKey" => exit_detail_key(input)
            .map(|key| Value::String(key.to_string()))
            .unwrap_or(Value::Null),
        "providerRuntime.connectionFailureApply" => {
            Value::Object(connection_failure_apply(state, input))
        }
        "providerRuntime.countStartFailureApply" => {
            let provider = input_str(input, "provider").ok_or_else(invalid)?;
            let reason = input.get("reason").and_then(Value::as_str);
            let known = input_string_list(input, "knownReasons");
            let mut logs = Vec::new();
            let (stopped, clear_timer) =
                count_start_failure_core(state, provider, reason, &known, &mut logs);
            json!({
                "stopped": stopped,
                "clearRestartTimer": clear_timer,
                "logs": logs,
            })
        }
        "providerRuntime.startStoppedMessage" => {
            let provider = input_str(input, "provider").ok_or_else(invalid)?;
            let reason = input.get("reason").and_then(Value::as_str);
            let known = input_string_list(input, "knownReasons");
            let paused = input_str_or(input, "pausedMessage", "");
            Value::String(start_stopped_message(state, provider, reason, &known, paused))
        }
        "providerRuntime.handleExitApply" => Value::Object(handle_exit_apply(state, input)),
        "providerRuntime.showStartStoppedApply" => {
            Value::Object(show_start_stopped_apply(state, input))
        }
        "providerRuntime.fallbackToInstalledCliApply" => {
            Value::Object(fallback_to_installed_cli_apply(state, input))
        }
        "providerRuntime.scheduleStartRetryApply" => {
            Value::Object(schedule_start_retry_apply(state, input))
        }
        "providerRuntime.slowStartUpdate" => {
            let provider = input_str(input, "provider").ok_or_else(invalid)?;
            let long = input_f64(input, "longStartTimeoutMs").ok_or_else(invalid)?;
            let timed_out = input.get("timedOutAfterMs").and_then(Value::as_f64);
            let previous = state.map_number("slowStarts", provider).unwrap_or(0.0);
            let next = long
                .max(previous)
                .max(2.0 * timed_out.unwrap_or(0.0))
                .min(4.0 * long);
            state.map_put_number("slowStarts", provider, Some(next));
            json!({ "timeoutMs": next })
        }
        "providerRuntime.diagnosticApply" => Value::Object(diagnostic_apply(input)),
        "providerRuntime.mcpStartupApply" => Value::Object(mcp_startup_apply(input)),
        "providerRuntime.usageProviders" => Value::Object(usage_providers_plan(input)),
        "providerRuntime.accountUsageProviders" => {
            Value::Object(account_usage_providers_plan(input))
        }
        "providerRuntime.usageKept" => {
            let provider = input_str(input, "provider").ok_or_else(invalid)?;
            let read_at = input_f64(input, "readAt").unwrap_or(0.0);
            let now_ms = input_f64(input, "nowMs").unwrap_or(0.0);
            kept_reading_value(state, provider, read_at, now_ms).unwrap_or(Value::Null)
        }
        "providerRuntime.usageStale" => {
            let provider = input_str(input, "provider").ok_or_else(invalid)?;
            let read_at = input_f64(input, "readAt").unwrap_or(0.0);
            let now_ms = input_f64(input, "nowMs").unwrap_or(0.0);
            let stale = state
                .map_get("lastUsage", provider)
                .filter(|value| !value.is_null())
                .is_some_and(|last| usage_window_reset_since(last, read_at, now_ms));
            Value::Bool(stale)
        }
        "providerRuntime.usageReconnecting" => {
            let provider = input_str(input, "provider").ok_or_else(invalid)?;
            let available = input_bool(input, "available");
            let read_at = input_f64(input, "readAt").unwrap_or(0.0);
            let now_ms = input_f64(input, "nowMs").unwrap_or(0.0);
            let kept = if available {
                kept_reading_value(state, provider, read_at, now_ms)
            } else {
                None
            };
            kept.filter(|limit| !usage_window_has_reset(limit, now_ms))
                .unwrap_or(Value::Null)
        }
        "providerRuntime.usageReadPlan" => Value::Object(usage_read_plan(state, input)),
        "providerRuntime.usageFinalize" => {
            let provider = input_str(input, "provider").ok_or_else(invalid)?;
            let usage = input_value(input, "usage").cloned().unwrap_or(Value::Null);
            let now_ms = input_f64(input, "nowMs").unwrap_or(0.0);
            let fallback = input_bool(input, "fallback");
            usage_finalize(state, provider, &usage, now_ms, fallback).unwrap_or(Value::Null)
        }
        "providerRuntime.usageKeep" => {
            let provider = input_str(input, "provider").ok_or_else(invalid)?;
            let usage = input_value(input, "usage").cloned().unwrap_or(Value::Null);
            keep_usage_value(state, provider, &usage).unwrap_or(Value::Null)
        }
        "providerRuntime.usageNoteReadFailure" => {
            let provider = input_str(input, "provider").ok_or_else(invalid)?;
            let forgets = input_f64(input, "forgets").unwrap_or(0.0);
            let refused = input_bool(input, "refused");
            let read_at = input_f64(input, "readAt").unwrap_or(0.0);
            let now_ms = input_f64(input, "nowMs").unwrap_or(0.0);
            let current = state.map_number("usageForgets", provider).unwrap_or(0.0);
            if current == forgets {
                if refused {
                    state.set_delete("usageReadFailed", provider);
                } else {
                    state.set_add("usageReadFailed", provider);
                }
            }
            kept_reading_value(state, provider, read_at, now_ms).unwrap_or(Value::Null)
        }
        "providerRuntime.releasedUsageCli" => {
            let provider = input_str(input, "provider").ok_or_else(invalid)?;
            let reports_usage = input_bool(input, "reportsUsage");
            let accounts_present = input_bool(input, "accountsPresent");
            let is_key_account = input_bool(input, "isKeyAccount");
            let usage_leaves_session = input_bool(input, "usageLeavesSession");
            let clients_has = input_bool(input, "clientsHas");
            let codex_type = if provider == "codex" {
                state
                    .account_field(provider, "type")
                    .and_then(|value| value.as_str().map(str::to_string))
            } else {
                None
            };
            let cli = state
                .map_get("cli", provider)
                .filter(|value| !value.is_null())
                .cloned();
            let use_cli = state.set_has("released", provider)
                && !clients_has
                && !state.set_has("usageUnreported", provider)
                && reports_usage
                && codex_type.as_deref() != Some("apiKey")
                && codex_type.as_deref() != Some("codex-model-provider")
                && accounts_present
                && !is_key_account
                && !usage_leaves_session;
            if use_cli {
                cli.unwrap_or(Value::Null)
            } else {
                Value::Null
            }
        }
        "providerRuntime.customUsagePlan" => Value::Object(custom_usage_plan(state, input)),
        "providerRuntime.customUsageKept" => {
            let agents = input_array(input, "agents");
            Value::Array(custom_usage_kept(state, &agents))
        }
        "providerRuntime.modelRefreshBegin" => model_refresh_begin(state, input),
        "providerRuntime.errorSerialGet" => json!(state.error_serial as f64),
        "providerRuntime.modelRefreshFreshApply" => {
            model_refresh_fresh_apply(state, input)
        }
        "providerRuntime.modelTimedOutApply" => model_timed_out_apply(state, input),
        "providerRuntime.modelRelistFinishApply" => {
            model_relist_finish_apply(state, input)
        }
        "providerRuntime.rereadModelsPlan" => reread_models_plan(state, input),
        "providerRuntime.rereadProviderApply" => reread_provider_apply(state, input),
        "providerRuntime.relistLateApply" => relist_late_apply(state, input),
        "providerRuntime.releaseRelistingApply" => {
            release_relisting_apply(state, input)
        }
        "providerRuntime.applyPushedUsage" => apply_pushed_usage(state, input),
        "providerRuntime.codexRouteFailedApply" => {
            codex_route_failed_apply(state, input)
        }
        "providerRuntime.ownResetCreditsApply" => own_reset_credits_apply(state, input),
        "providerRuntime.usageRefreshApply" => usage_refresh_apply(state, input),
        "providerRuntime.followSignedInBegin" => follow_signed_in_begin(state, input),
        "providerRuntime.adoptAccountCheck" => adopt_account_check(state, input),
        "providerRuntime.forgetUsageApply" => forget_usage_apply(state, input),
        "providerRuntime.activationApply" => Value::Object(activation_apply(state, input)),
        "providerRuntime.activationRestoreApply" => {
            activation_restore_apply(state, input);
            Value::Null
        }
        "providerRuntime.activationReadyApply" => activation_ready_apply(state, input),
        "providerRuntime.refreshAccountReadyApply" => {
            refresh_account_ready_apply(state, input)
        }
        "providerRuntime.refreshAccountSignedOutStatusApply" => {
            refresh_account_signed_out_status_apply(input)
        }
        "providerRuntime.refreshAccountFailureApply" => {
            refresh_account_failure_apply(state, input)
        }
        "providerRuntime.refreshCheckingApply" => refresh_checking_apply(state, input),
        "providerRuntime.refreshProvidersSelect" => refresh_providers_select(state, input),
        "providerRuntime.setConnectionStateApply" => {
            set_connection_state_apply(state, input)
        }
        "providerRuntime.clearConnectionStateApply" => {
            clear_connection_state_apply(state, input)
        }
        "providerRuntime.confinedKey" => confined_key_apply(state, input),
        "providerRuntime.setPoolInUseApply" => set_pool_in_use_apply(state, input),
        "providerRuntime.accountKind" => account_kind_apply(state, input),
        "providerRuntime.ownSignInUsesKey" => own_sign_in_uses_key_apply(state, input),
        "providerRuntime.connectFilterApply" => connect_filter_apply(state, input),
        "providerRuntime.connectPrepareApply" => connect_prepare_apply(state, input),
        "providerRuntime.connectAccountReadyApply" => {
            connect_account_ready_apply(state, input)
        }
        "providerRuntime.connectNoAccountApply" => {
            connect_no_account_apply(state, input)
        }
        "providerRuntime.signInRecheckWoke" => {
            sign_in_recheck_woke_apply(state, input)
        }
        "providerRuntime.connectFinalizeApply" => {
            connect_finalize_apply(state, input)
        }
        "providerRuntime.startPlan" => start_plan_apply(state, input),
        "providerRuntime.connectTimeoutApply" => connect_timeout_apply(state, input),
        "providerRuntime.reloadCliReset" => {
            reload_cli_reset_apply(state, input);
            Value::Null
        }
        "providerRuntime.reloadCliPostStartApply" => {
            reload_cli_post_start_apply(state, input)
        }
        "providerRuntime.statusRows" => status_rows_apply(state, input),
        "providerRuntime.mcpFixedFailureRegister" => mcp_fixed_failure_register(state, input),
        "providerRuntime.mcpServerFailureRegister" => {
            mcp_server_failure_register(state, input)
        }
        "providerRuntime.connectFailureStatusApply" => {
            connect_failure_status_apply(state, input)
        }
        "providerRuntime.reloadConfigStartApply" => reload_config_start_apply(state, input),
        "providerRuntime.reloadConfigFailureApply" => {
            reload_config_failure_apply(state, input)
        }
        "providerRuntime.reloadEnvBeginApply" => reload_env_begin_apply(state, input),
        "providerRuntime.reloadEnvFailureApply" => {
            reload_env_failure_apply(state, input)
        }
        "providerRuntime.sideClientPlanApply" => side_client_plan_apply(state, input),
        "providerRuntime.cliUpdateAcquireApply" => {
            cli_update_acquire_apply(state, input);
            Value::Null
        }
        "providerRuntime.cliUpdateCleanupApply" => {
            cli_update_cleanup_apply(state, input);
            Value::Null
        }
        "providerRuntime.cliUpdateTargetsApply" => cli_update_targets_apply(input),
        "providerRuntime.recordProviderError" => {
            let provider = input_str(input, "provider").ok_or_else(invalid)?;
            let message = input_str(input, "message").ok_or_else(invalid)?;
            let now = input_f64(input, "nowMs").ok_or_else(invalid)?;
            state.error_serial += 1;
            let serial = state.error_serial;
            state.map_put(
                "lastErrors",
                provider,
                json!({
                    "message": message,
                    "at": now,
                    "serial": serial as f64,
                }),
            );
            json!({ "serial": serial as f64 })
        }
        _ => return Ok(None),
    };
    Ok(Some(value))
}
