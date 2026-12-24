use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn string_result(text: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn bool_result(value: bool) -> Result<Value, String> {
    string_result(if value {
        "true".to_string()
    } else {
        "false".to_string()
    })
}

fn pd_text(record: &Map<String, Value>, key: &str) -> String {
    record
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn pd_record(request: &Value) -> Map<String, Value> {
    request.as_object().cloned().unwrap_or_default()
}

fn pd_op_is_key_account_support(request: &Value) -> Result<Value, String> {
    let support = request.get("support").cloned().unwrap_or(Value::Null);
    bool_result(support.get("keyEnvironment").is_some())
}

fn pd_op_claude_sign_in_failure(request: &Value) -> Result<Value, String> {
    let output = pd_text(&pd_record(request), "output");
    let lower = output.to_ascii_lowercase().replace('ſ', "s");
    let found = lower.match_indices("couldn").any(|(index, prefix)| {
        let mut rest = lower[index + prefix.len()..].chars();
        matches!(rest.next(), Some(ch) if !matches!(ch, '\n' | '\r' | '\u{2028}' | '\u{2029}'))
            && rest.as_str().starts_with("t save your login")
    });
    if found {
        string_result(pd_text(&pd_record(request), "failureText"))
    } else {
        string_result("null".to_string())
    }
}

fn pd_op_opencode_env(request: &Value) -> Result<Value, String> {
    let record = pd_record(request);
    let mut out = Map::new();
    if pd_text(&record, "source") == "managed" {
        out.insert(
            "OPENCODE_DISABLE_AUTOUPDATE".to_string(),
            Value::String("1".to_string()),
        );
    }
    string_result(Value::Object(out).to_string())
}

fn pd_join(base: &str, tail: &str) -> String {
    if base.is_empty() {
        return tail.to_string();
    }
    if base.ends_with('/') {
        format!("{}{}", base, tail)
    } else {
        format!("{}/{}", base, tail)
    }
}

fn pd_op_antigravity_app_data_dir(request: &Value) -> Result<Value, String> {
    let record = pd_record(request);
    string_result(pd_join(&pd_text(&record, "geminiHome"), "antigravity-acp"))
}

fn pd_op_antigravity_temp(request: &Value) -> Result<Value, String> {
    let record = pd_record(request);
    match record.get("providerTempDirectory").and_then(Value::as_str) {
        None => string_result("null".to_string()),
        Some(dir) => {
            let mut out = Map::new();
            out.insert(
                "root".to_string(),
                Value::String(pd_join(dir, "antigravity")),
            );
            out.insert(
                "availableDiskBytes".to_string(),
                record
                    .get("availableDiskBytes")
                    .cloned()
                    .unwrap_or(Value::Null),
            );
            string_result(Value::Object(out).to_string())
        }
    }
}

fn pd_op_kimi_login_env(request: &Value) -> Result<Value, String> {
    let record = pd_record(request);
    let mut out = record
        .get("base")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if record.get("isPython") == Some(&Value::Bool(true))
        && let Some(python) = record.get("pythonEnv").and_then(Value::as_object)
    {
        for (key, value) in python {
            out.insert(key.clone(), value.clone());
        }
    }
    string_result(Value::Object(out).to_string())
}

fn pd_op_codex_variable_overrides(request: &Value) -> Result<Value, String> {
    let record = pd_record(request);
    let variables = record
        .get("variables")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let provider_name = pd_text(&record, "providerName");
    let raw = variables
        .get("OPENAI_BASE_URL")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .trim_end_matches('/')
        .to_string();
    let valid = {
        let after_scheme = raw
            .strip_prefix("https://")
            .or_else(|| raw.strip_prefix("http://"));
        match after_scheme {
            Some(rest) => {
                !rest.is_empty()
                    && rest
                        .chars()
                        .next()
                        .is_some_and(|ch| ch != '/' && !ch.is_whitespace())
                    && !raw.chars().any(|ch| ch.is_whitespace())
            }
            None => false,
        }
    };
    if !valid {
        return string_result("[]".to_string());
    }
    let mut out: Vec<Value> = vec![
        Value::String(format!("model_provider={}", provider_name)),
        Value::String(format!("model_providers.{}.name=OpenBot", provider_name)),
        Value::String(format!(
            "model_providers.{}.base_url={}",
            provider_name, raw
        )),
        Value::String(format!(
            "model_providers.{}.wire_api=responses",
            provider_name
        )),
    ];
    if variables.contains_key("OPENAI_API_KEY") {
        out.push(Value::String(format!(
            "model_providers.{}.env_key=OPENAI_API_KEY",
            provider_name
        )));
    }
    string_result(Value::Array(out).to_string())
}

fn pd_op_claude_provider_variables(request: &Value) -> Result<Value, String> {
    let record = pd_record(request);
    let variables = record
        .get("variables")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if record.get("accountUsesKey") != Some(&Value::Bool(true)) {
        return string_result(Value::Object(variables).to_string());
    }
    let mut out = Map::new();
    for (key, value) in &variables {
        if key != "ANTHROPIC_AUTH_TOKEN" {
            out.insert(key.clone(), value.clone());
        }
    }
    string_result(Value::Object(out).to_string())
}

fn pd_op_claude_fallback_api_key(request: &Value) -> Result<Value, String> {
    let record = pd_record(request);
    if record.get("hasAccountEnvironment") == Some(&Value::Bool(true)) {
        return string_result("__undefined__".to_string());
    }
    let variables = record
        .get("variables")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if variables.contains_key("ANTHROPIC_API_KEY") || variables.contains_key("ANTHROPIC_AUTH_TOKEN")
    {
        return string_result("null".to_string());
    }
    match record.get("apiKey").and_then(Value::as_str) {
        Some(key) => string_result(key.to_string()),
        None => string_result("null".to_string()),
    }
}

fn pd_op_steering_fields(request: &Value) -> Result<Value, String> {
    let model = request
        .get("model")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut out = Map::new();
    if model.get("steersTurns") == Some(&Value::Bool(true)) {
        out.insert("steersTurns".to_string(), Value::Bool(true));
    }
    string_result(Value::Object(out).to_string())
}

fn pd_op_pi_cache_environment(request: &Value) -> Result<Value, String> {
    let record = pd_record(request);
    let mut out = Map::new();
    if record.get("ttlIs1h") == Some(&Value::Bool(true)) {
        out.insert(
            "PI_CACHE_RETENTION".to_string(),
            Value::String("long".to_string()),
        );
    }
    string_result(Value::Object(out).to_string())
}

fn pd_op_is_local_model_server(request: &Value) -> Result<Value, String> {
    let record = pd_record(request);
    let host = pd_text(&record, "host");
    let result = if host.is_empty() {
        false
    } else if record.get("isIp") == Some(&Value::Bool(true)) {
        record.get("isPublic") != Some(&Value::Bool(true))
    } else {
        host == "localhost"
            || !host.contains('.')
            || [".local", ".lan", ".internal", ".home.arpa"]
                .iter()
                .any(|suffix| host.ends_with(suffix))
    };
    string_result(if result {
        "true".to_string()
    } else {
        "false".to_string()
    })
}

fn pd_op_token_file(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let dir = record
        .get("appDataDir")
        .and_then(Value::as_str)
        .unwrap_or("");
    let file = record
        .get("tokenFile")
        .and_then(Value::as_str)
        .unwrap_or("");
    string_result(pd_join(dir, file))
}

fn pd_op_uses_saved_key(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    bool_result(flag("hasApiKey") && !flag("hasAccountEnvironment"))
}

fn pd_op_settings_unreadable(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let unreadable = record.get("readOk") != Some(&Value::Bool(true))
        && record.get("missing") != Some(&Value::Bool(true));
    bool_result(unreadable)
}

fn pd_op_require_hermes_provider(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let setup = record
        .get("setupMethod")
        .and_then(Value::as_str)
        .unwrap_or("");
    let methods = record
        .get("methodIds")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(|text| text.to_string())
                .collect::<Vec<String>>()
        })
        .unwrap_or_default();
    bool_result(!methods.is_empty() && methods.iter().all(|method| method == setup))
}

fn pd_merged_env(first: &Value, second: &Value) -> Value {
    let mut out = Map::new();
    if let Some(record) = first.as_object() {
        for (key, entry) in record.iter() {
            out.insert(key.clone(), entry.clone());
        }
    }
    if let Some(record) = second.as_object() {
        for (key, entry) in record.iter() {
            out.insert(key.clone(), entry.clone());
        }
    }
    Value::Object(out)
}

fn pd_op_kimi_process_env(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let agent_env = record
        .get("agentEnvironment")
        .cloned()
        .unwrap_or(Value::Null);
    let merged = if record.get("isPython") == Some(&Value::Bool(true)) {
        let saved = record.get("savedRegionEnv").cloned().unwrap_or(Value::Null);
        pd_merged_env(&saved, &agent_env)
    } else {
        pd_merged_env(&Value::Null, &agent_env)
    };
    string_result(merged.to_string())
}

fn pd_op_account_environment_merge(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let merged = pd_merged_env(
        &record.get("agentEnv").cloned().unwrap_or(Value::Null),
        &record.get("accountEnv").cloned().unwrap_or(Value::Null),
    );
    string_result(merged.to_string())
}

fn pd_op_claude_setup_directory(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    if record.get("hasConfigDir") == Some(&Value::Bool(true)) {
        return string_result("null".to_string());
    }
    string_result(
        record
            .get("directory")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string(),
    )
}

fn pd_op_require_driver(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    bool_result(record.get("found") == Some(&Value::Bool(true)))
}

fn pd_op_account_state_paths(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let state = record.get("state").cloned().unwrap_or(Value::Null);
    let mut out = Map::new();
    out.insert("state".to_string(), state.clone());
    let folders: Vec<Value> = if record.get("hasAccountEnvironment") == Some(&Value::Bool(true)) {
        state
            .get("writable")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    out.insert("mkdirFolders".to_string(), Value::Array(folders));
    string_result(Value::Object(out).to_string())
}

fn pd_op_claude_agent_environment(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let mut out = Map::new();
    if flag("ttlOneHour") {
        out.insert(
            "ENABLE_PROMPT_CACHING_1H".to_string(),
            Value::String("1".to_string()),
        );
    }
    if let Some(compact) = record.get("compactWindow").and_then(Value::as_str) {
        out.insert(
            "CLAUDE_CODE_AUTO_COMPACT_WINDOW".to_string(),
            Value::String(compact.to_string()),
        );
    }
    for group in ["baseEnv", "providerVars"] {
        if let Some(entries) = record.get(group).and_then(Value::as_object) {
            for (key, value) in entries.iter() {
                out.insert(key.clone(), value.clone());
            }
        }
    }
    if let Some(own_key) = record.get("ownKey").and_then(Value::as_str)
        && !own_key.is_empty()
    {
        out.insert(
            "ANTHROPIC_API_KEY".to_string(),
            Value::String(own_key.to_string()),
        );
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request
        .get("op")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match op.as_str() {
        "claudeAgentEnvironment" => pd_op_claude_agent_environment(&request),
        "tokenFile" => pd_op_token_file(&request),
        "usesSavedKey" => pd_op_uses_saved_key(&request),
        "settingsUnreadable" => pd_op_settings_unreadable(&request),
        "requireHermesProvider" => pd_op_require_hermes_provider(&request),
        "kimiProcessEnv" => pd_op_kimi_process_env(&request),
        "accountEnvironmentMerge" => pd_op_account_environment_merge(&request),
        "claudeSetupDirectory" => pd_op_claude_setup_directory(&request),
        "requireDriver" => pd_op_require_driver(&request),
        "accountStatePaths" => pd_op_account_state_paths(&request),
        "isKeyAccountSupport" => pd_op_is_key_account_support(&request),
        "claudeSignInFailure" | "claudeSignInFailureUnicode" => {
            pd_op_claude_sign_in_failure(&request)
        }
        "opencodeEnv" => pd_op_opencode_env(&request),
        "antigravityAppDataDir" => pd_op_antigravity_app_data_dir(&request),
        "antigravityTemp" => pd_op_antigravity_temp(&request),
        "kimiLoginEnv" => pd_op_kimi_login_env(&request),
        "codexVariableOverrides" => pd_op_codex_variable_overrides(&request),
        "claudeProviderVariables" => pd_op_claude_provider_variables(&request),
        "claudeFallbackApiKey" => pd_op_claude_fallback_api_key(&request),
        "steeringFields" => pd_op_steering_fields(&request),
        "piCacheEnvironment" => pd_op_pi_cache_environment(&request),
        "isLocalModelServer" => pd_op_is_local_model_server(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_provider_drivers_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
unsafe extern "C" fn openbot_provider_drivers_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return 3;
    }
    let request_text = unsafe { CStr::from_ptr(request) }.to_string_lossy();
    let response: Result<String, String> =
        match serde_json::from_str::<Value>(request_text.trim_end_matches('\n')) {
            Ok(value) => match run(value) {
                Ok(result) => Ok(serde_json::json!({ "ok": true, "result": result }).to_string()),
                Err(code) => Ok(serde_json::json!({ "ok": false, "code": code }).to_string()),
            },
            Err(_) => Ok(serde_json::json!({ "ok": false, "code": invalid() }).to_string()),
        };
    let text = match response {
        Ok(text) => text,
        Err(code) => serde_json::json!({ "ok": false, "code": code }).to_string(),
    };
    let bytes = text.as_bytes();
    if bytes.len() + 1 > out_len {
        return 2;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), out as *mut u8, bytes.len());
        out.add(bytes.len()).write(0);
    }
    0
}
