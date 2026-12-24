use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_opt_str<'a>(value: &'a Value, key: &str) -> Option<Option<&'a str>> {
    match value.get(key) {
        Some(Value::Null) => Some(None),
        Some(other) => other.as_str().map(Some),
        None => None,
    }
}


fn join_path(base: &str, suffix: &str) -> String {
    if base.is_empty() {
        suffix.to_string()
    } else if base.ends_with('/') {
        format!("{base}{suffix}")
    } else {
        format!("{base}/{suffix}")
    }
}

fn env_or_join(env_value: Option<&str>, home: &str, suffix: &str) -> String {
    if let Some(value) = env_value {
        let trimmed = value.trim();
        if !trimmed.is_empty() {
            return trimmed.to_string();
        }
    }
    join_path(home, suffix)
}

fn data_dir(env_value: Option<&str>, home: &str, leaf: &str) -> String {
    let base = env_or_join(env_value, home, ".local/share");
    join_path(&base, leaf)
}


fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn hd_join(base: &str, suffix: &str) -> String {
    join_path(base, suffix)
}

fn hd_join3(first: &str, second: &str, third: &str) -> String {
    join_path(&join_path(first, second), third)
}

fn hd_unique(values: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for value in values {
        if !out.contains(&value) {
            out.push(value);
        }
    }
    out
}

fn hd_paths_result(writable: Vec<String>, protected: Vec<String>) -> Result<Value, String> {
    let mut out = Map::new();
    out.insert(
        "writable".to_string(),
        Value::Array(writable.into_iter().map(Value::String).collect()),
    );
    out.insert(
        "protected".to_string(),
        Value::Array(protected.into_iter().map(Value::String).collect()),
    );
    string_result(Value::Object(out).to_string())
}

fn hd_required(request: &Value, key: &str) -> Result<String, String> {
    field_str(request, key)
        .map(|text| text.to_string())
        .ok_or_else(|| "invalidRequest".to_string())
}

fn hd_optional_trimmed(request: &Value, key: &str) -> Option<String> {
    match request.get(key) {
        Some(Value::String(text)) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        _ => None,
    }
}

fn hd_op_grok_sign_in_file(request: &Value) -> Result<Value, String> {
    let grok_home = hd_required(request, "grokHome")?;
    string_result(hd_join(&grok_home, "auth.json"))
}

fn hd_op_grok_state_paths(request: &Value) -> Result<Value, String> {
    let grok_home = hd_required(request, "grokHome")?;
    let names = [
        "config.toml",
        "managed_config.toml",
        "sandbox.toml",
        "trusted_folders.toml",
        "hooks",
        "hooks-paths",
        "installed-plugins",
        "marketplace-cache",
        "skills",
        "commands",
        "agents",
        "bin",
        "bundled",
    ];
    let protected = names.iter().map(|name| hd_join(&grok_home, name)).collect();
    hd_paths_result(vec![grok_home], protected)
}

fn hd_op_opencode_state_paths(request: &Value) -> Result<Value, String> {
    let data_dir = hd_required(request, "dataDir")?;
    let home = hd_required(request, "home")?;
    let confined_cache = hd_required(request, "confinedCache")?;
    let state_base = match hd_optional_trimmed(request, "xdgStateHome") {
        Some(value) => value,
        None => hd_join(&home, ".local/state"),
    };
    hd_paths_result(
        vec![data_dir, hd_join(&state_base, "opencode"), confined_cache],
        Vec::new(),
    )
}

fn hd_op_cursor_confined_config(request: &Value) -> Result<Value, String> {
    let home = hd_required(request, "home")?;
    string_result(hd_join3(&home, ".cursor", "openbot-confined"))
}

fn hd_op_cursor_confined_env(request: &Value) -> Result<Value, String> {
    let home = hd_required(request, "home")?;
    let cache = hd_required(request, "cache")?;
    let mut out = Map::new();
    out.insert(
        "CURSOR_CONFIG_DIR".to_string(),
        Value::String(hd_join3(&home, ".cursor", "openbot-confined")),
    );
    out.insert("NODE_COMPILE_CACHE".to_string(), Value::String(cache));
    string_result(Value::Object(out).to_string())
}

fn hd_op_kimi_state_paths(request: &Value) -> Result<Value, String> {
    let kimi_home = hd_required(request, "kimiHome")?;
    let home = hd_required(request, "home")?;
    let names = ["config.toml", "config.json", "mcp.json", "plugins", "skills", "bin"];
    let protected = names.iter().map(|name| hd_join(&kimi_home, name)).collect();
    hd_paths_result(
        hd_unique(vec![kimi_home, hd_join3(&home, ".kimi", "plans")]),
        protected,
    )
}

fn hd_op_kimi_code_state_paths(request: &Value) -> Result<Value, String> {
    let kimi_home = hd_required(request, "kimiCodeHome")?;
    let names = [
        "config.toml",
        "mcp.json",
        "AGENTS.md",
        "agents",
        "plugins",
        "skills",
        "bin",
        "tui.toml",
        "themes",
    ];
    let protected = names.iter().map(|name| hd_join(&kimi_home, name)).collect();
    hd_paths_result(vec![kimi_home], protected)
}

fn hd_op_devin_state_paths(request: &Value) -> Result<Value, String> {
    let data = hd_required(request, "data")?;
    let home = hd_required(request, "home")?;
    let cache_base = match hd_optional_trimmed(request, "xdgCacheHome") {
        Some(value) => value,
        None => hd_join(&home, ".cache"),
    };
    hd_paths_result(
        vec![
            hd_join(&data, "cli"),
            hd_join(&data, "mcp"),
            hd_join(&cache_base, "devin"),
            hd_join3(&home, ".devin", "plans"),
        ],
        vec![hd_join3(&data, "cli", "plugins")],
    )
}

fn hd_op_pi_state_paths(request: &Value) -> Result<Value, String> {
    let agent_directory = hd_required(request, "agentDirectory")?;
    let names = ["auth.json", "settings.json", "trust.json", "models-store.json"];
    let lock_folders: Vec<String> = names
        .iter()
        .map(|name| hd_join(&agent_directory, &format!("{}.lock", name)))
        .collect();
    let mut out = Map::new();
    out.insert(
        "writable".to_string(),
        Value::Array(vec![Value::String(hd_join(&agent_directory, "sessions"))]),
    );
    out.insert("protected".to_string(), Value::Array(Vec::new()));
    out.insert(
        "lockFolders".to_string(),
        Value::Array(lock_folders.into_iter().map(Value::String).collect()),
    );
    string_result(Value::Object(out).to_string())
}

fn hd_op_muse_state_paths(request: &Value) -> Result<Value, String> {
    let home = hd_required(request, "home")?;
    let data_base = match hd_optional_trimmed(request, "xdgDataHome") {
        Some(value) => value,
        None => hd_join(&home, ".local/share"),
    };
    let root = hd_join(&data_base, "muse");
    let mut writable = vec![hd_join(&root, "sessions"), hd_join(&root, "logs")];
    for suffix in ["", "-wal", "-shm", "-journal"] {
        writable.push(hd_join(&root, &format!("session-index.db{}", suffix)));
    }
    hd_paths_result(writable, Vec::new())
}

fn hd_valid_profile_name(name: &str) -> bool {
    if name.is_empty() || name == "default" || name.chars().count() > 64 {
        return false;
    }
    let mut chars = name.chars();
    match chars.next() {
        Some(first) if first.is_ascii_lowercase() || first.is_ascii_digit() => {}
        _ => return false,
    }
    chars.all(|character| character.is_ascii_lowercase() || character.is_ascii_digit() || character == '_' || character == '-')
}

fn hd_op_hermes_home(request: &Value) -> Result<Value, String> {
    let configured = hd_required(request, "configuredHome")?;
    let is_profile = request.get("isProfile") == Some(&Value::Bool(true));
    if is_profile {
        return string_result(configured);
    }
    let exists = request.get("profileExists") == Some(&Value::Bool(true));
    if let Some(name) = request.get("activeName").and_then(Value::as_str) {
        if exists && hd_valid_profile_name(name) {
            return string_result(hd_join3(&configured, "profiles", name));
        }
    }
    string_result(configured)
}

fn hd_dirname(path: &str) -> String {
    let trimmed = path.trim_end_matches(['/', '\\']);
    match trimmed.rfind(['/', '\\']) {
        Some(pos) => {
            if pos == 0 {
                trimmed[..=0].to_string()
            } else {
                trimmed[..pos].to_string()
            }
        }
        None => ".".to_string(),
    }
}

fn hd_op_hermes_install_states(request: &Value) -> Result<Value, String> {
    let configured = hd_required(request, "configuredHome")?;
    let is_profile = request.get("isProfile") == Some(&Value::Bool(true));
    let base = if is_profile {
        hd_dirname(&hd_dirname(&configured))
    } else {
        configured
    };
    string_result(hd_join(&base, "installs"))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "grokSignInFile" => hd_op_grok_sign_in_file(&request),
        "grokStatePaths" => hd_op_grok_state_paths(&request),
        "opencodeStatePaths" => hd_op_opencode_state_paths(&request),
        "cursorConfinedConfig" => hd_op_cursor_confined_config(&request),
        "cursorConfinedEnv" => hd_op_cursor_confined_env(&request),
        "kimiStatePaths" => hd_op_kimi_state_paths(&request),
        "kimiCodeStatePaths" => hd_op_kimi_code_state_paths(&request),
        "devinStatePaths" => hd_op_devin_state_paths(&request),
        "piStatePaths" => hd_op_pi_state_paths(&request),
        "museStatePaths" => hd_op_muse_state_paths(&request),
        "hermesHome" => hd_op_hermes_home(&request),
        "hermesInstallStates" => hd_op_hermes_install_states(&request),
        "codexHome" => {
            let env_value = field_opt_str(&request, "envValue").ok_or_else(|| "invalidRequest".to_string())?;
            let home = field_str(&request, "home").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(env_or_join(env_value, home, ".codex"))
        }
        "copilotHome" => {
            let env_value = field_opt_str(&request, "envValue").ok_or_else(|| "invalidRequest".to_string())?;
            let home = field_str(&request, "home").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(env_or_join(env_value, home, ".copilot"))
        }
        "cursorHome" => {
            let env_value = field_opt_str(&request, "envValue").ok_or_else(|| "invalidRequest".to_string())?;
            let home = field_str(&request, "home").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(env_or_join(env_value, home, ".cursor"))
        }
        "mistralHome" => {
            let env_value = field_opt_str(&request, "envValue").ok_or_else(|| "invalidRequest".to_string())?;
            let home = field_str(&request, "home").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(env_or_join(env_value, home, ".vibe"))
        }
        "piAgentDir" => {
            let env_value = field_opt_str(&request, "envValue").ok_or_else(|| "invalidRequest".to_string())?;
            let home = field_str(&request, "home").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(env_or_join(env_value, home, ".pi/agent"))
        }
        "devinDataDir" => {
            let env_value = field_opt_str(&request, "envValue").ok_or_else(|| "invalidRequest".to_string())?;
            let home = field_str(&request, "home").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(data_dir(env_value, home, "devin"))
        }
        "opencodeDataDir" => {
            let env_value = field_opt_str(&request, "envValue").ok_or_else(|| "invalidRequest".to_string())?;
            let home = field_str(&request, "home").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(data_dir(env_value, home, "opencode"))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_home_directories_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_home_directories_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
