use serde_json::{Map, Value};
use std::ffi::CStr;
use std::ffi::c_char;

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn sbpl_string(value: &str) -> String {
    serde_json::to_string(&Value::String(value.to_string())).unwrap_or_else(|_| "\"\"".to_string())
}

fn regex_text(value: &str) -> String {
    let mut out = String::new();
    for character in value.chars() {
        if matches!(
            character,
            '.' | '*' | '+' | '?' | '^' | '$' | '{' | '}' | '(' | ')' | '|' | '[' | ']' | '\\'
        ) {
            out.push('\\');
        }
        out.push(character);
    }
    out
}

fn literal_list(paths: &[String]) -> String {
    paths
        .iter()
        .map(|path| format!("(literal {})", sbpl_string(path)))
        .collect::<Vec<String>>()
        .join(" ")
}

fn profile_text(input: &Map<String, Value>) -> Result<Value, String> {
    let collect = |key: &str| -> Result<Vec<String>, String> {
        let items = input
            .get(key)
            .and_then(Value::as_array)
            .ok_or_else(|| "invalidRequest".to_string())?;
        let mut out: Vec<String> = Vec::new();
        for item in items {
            let Some(text) = item.as_str() else {
                return Err("invalidRequest".to_string());
            };
            out.push(text.to_string());
        }
        Ok(out)
    };
    let writable = collect("writableReal")?;
    let holders = collect("holders")?;
    let files = collect("files")?;
    let locks = collect("locks")?;
    let lock_folders = collect("lockFoldersReal")?;
    let denied_paths = collect("deniedReal")?;
    let denied_folders = collect("deniedFolders")?;
    let names = input.get("names").and_then(Value::as_str).unwrap_or("");
    let allowed = writable
        .iter()
        .map(|path| format!("(subpath {})", sbpl_string(path)))
        .collect::<Vec<String>>()
        .join(" ");
    let holder_text = literal_list(&holders);
    let file_text = literal_list(&files);
    let lock_text = literal_list(&locks);
    let mut lock_file_rules: Vec<String> = Vec::new();
    for folder in &lock_folders {
        lock_file_rules.push(format!(
            "(regex {})",
            sbpl_string(&format!(
                "^{}/(.+/)?\\.(-|[A-Za-z0-9_])+\\.lock$",
                regex_text(folder)
            ))
        ));
        lock_file_rules.push(format!(
            "(regex {})",
            sbpl_string(&format!("^{}/(.+/)?\\.leases(/[^/]+)?$", regex_text(folder)))
        ));
    }
    let lock_file_text = lock_file_rules.join(" ");
    let mut denied: Vec<String> = Vec::new();
    for path in &denied_paths {
        denied.push(format!(
            "(literal {}) (subpath {})",
            sbpl_string(path),
            sbpl_string(path)
        ));
    }
    if !names.is_empty() {
        for folder in &denied_folders {
            denied.push(format!(
                "(regex {})",
                sbpl_string(&format!("^{}/(.+/)?({names})(/|$)", regex_text(folder)))
            ));
        }
    }
    let denied_text = denied.join(" ");
    let mut lines: Vec<String> = vec![
        "(version 1)".to_string(),
        "(allow default)".to_string(),
        "(deny file-write*)".to_string(),
        format!("(allow file-write* {allowed})"),
    ];
    if !files.is_empty() {
        lines.push(format!("(allow file-write-data {file_text})"));
    }
    if !locks.is_empty() {
        lines.push(format!("(allow file-write* {lock_text})"));
        lines.push(format!(
            "(deny file-write-create (require-all (require-any {lock_text}) (require-not (vnode-type DIRECTORY))))"
        ));
    }
    lines.push(
        "(allow file-write* (literal \"/dev/null\") (literal \"/dev/zero\") (literal \"/dev/tty\") (literal \"/dev/ptmx\") (literal \"/dev/dtracehelper\") (regex #\"^/dev/ttys[0-9]+$\") (regex #\"^/dev/fd/\"))"
            .to_string(),
    );
    if !denied.is_empty() {
        lines.push(format!("(deny file-write* {denied_text})"));
    }
    if !lock_file_rules.is_empty() {
        lines.push(format!("(allow file-write* {lock_file_text})"));
    }
    if !holders.is_empty() {
        lines.push(format!("(deny file-write-unlink file-write-create {holder_text})"));
    }
    lines.push(String::new());
    Ok(Value::String(lines.join("\n")))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "seatbeltProfileAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(profile_text(input)?)
        }
        "seatbeltProfile" => {
            let get_list = |key: &str| -> Vec<Value> {
                request
                    .get(key)
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default()
            };
            let mut mapped = Map::new();
            mapped.insert("writableReal".to_string(), Value::Array(get_list("writableReal")));
            mapped.insert("holders".to_string(), Value::Array(get_list("holders")));
            mapped.insert("files".to_string(), Value::Array(get_list("files")));
            mapped.insert("locks".to_string(), Value::Array(get_list("locks")));
            mapped.insert("lockFoldersReal".to_string(), Value::Array(get_list("lockFiles")));
            mapped.insert("deniedReal".to_string(), Value::Array(get_list("protectedReal")));
            mapped.insert(
                "deniedFolders".to_string(),
                Value::Array(get_list("projectFoldersReal")),
            );
            mapped.insert(
                "names".to_string(),
                request.get("names").cloned().unwrap_or(Value::Null),
            );
            value_result(profile_text(&mapped)?)
        }
        "antigravityStatePaths" => {
            let gemini_home = request
                .get("geminiHome")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(antigravity_paths(gemini_home))
        }
        "cursorStatePaths" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(cursor_paths(input)?)
        }
        "clineStatePaths" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(cline_paths(input)?)
        }
        "hermesStatePaths" => {
            let root = request
                .get("root")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let install_states = request
                .get("installStates")
                .and_then(Value::as_str)
                .unwrap_or("");
            value_result(hermes_paths(root, install_states))
        }
        "mistralStatePaths" => {
            let vibe_home = request
                .get("vibeHome")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut keychain: Vec<String> = Vec::new();
            for item in request
                .get("keychainFiles")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?
            {
                let Some(text) = item.as_str() else {
                    return Err("invalidRequest".to_string());
                };
                keychain.push(text.to_string());
            }
            value_result(mistral_paths(vibe_home, &keychain))
        }
        "copilotStatePaths" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(copilot_paths(input)?)
        }
        "confineTarget" => {
            let can_confine = request.get("canConfine").and_then(Value::as_bool).unwrap_or(false);
            let sandbox_exists = request.get("sandboxExists").and_then(Value::as_bool).unwrap_or(false);
            let sandbox_exec = request
                .get("sandboxExec")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let profile = request
                .get("profile")
                .and_then(Value::as_str)
                .unwrap_or("");
            let target = request
                .get("target")
                .and_then(Value::as_object)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(confine_target(can_confine, sandbox_exists, sandbox_exec, profile, target)?)
        }
        _ => Err("invalidRequest".to_string()),
    }
}

fn path_join(base: &str, part: &str) -> String {
    std::path::Path::new(base)
        .join(part)
        .to_string_lossy()
        .into_owned()
}

fn unique_paths(paths: Vec<String>) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    for path in paths {
        if !seen.contains(&path) {
            seen.push(path.clone());
            out.push(Value::String(path));
        }
    }
    out
}

fn string_list_field(record: &Map<String, Value>, key: &str) -> Result<Vec<String>, String> {
    let items = record
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut out: Vec<String> = Vec::new();
    for item in items {
        let Some(text) = item.as_str() else {
            return Err("invalidRequest".to_string());
        };
        out.push(text.to_string());
    }
    Ok(out)
}

fn field_str<'a>(record: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    record
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| "invalidRequest".to_string())
}

fn antigravity_paths(gemini_home: &str) -> Value {
    let acp = path_join(gemini_home, "antigravity-acp");
    let mut out = Map::new();
    out.insert(
        "writable".to_string(),
        Value::Array(vec![
            Value::String(acp.clone()),
            Value::String(path_join(gemini_home, "artifacts")),
            Value::String(path_join(&path_join(gemini_home, "config"), "projects")),
        ]),
    );
    out.insert(
        "protected".to_string(),
        Value::Array(vec![
            Value::String(path_join(&acp, "settings.json")),
            Value::String(path_join(&acp, "trusted_workspaces.json")),
        ]),
    );
    Value::Object(out)
}

fn cursor_paths(input: &Map<String, Value>) -> Result<Value, String> {
    let user_config = field_str(input, "userConfig")?;
    let data_home = field_str(input, "dataHome")?;
    let fixed_home = field_str(input, "fixedHome")?;
    let confined_config = field_str(input, "confinedConfig")?;
    let confined_cache = field_str(input, "confinedCache")?;
    let keychain_files = string_list_field(input, "keychainFiles")?;
    let settings = [
        "cli-config.json",
        "permissions.json",
        "acp-config.json",
        "mcp.json",
        "hooks.json",
        "sandbox.json",
        "argv.json",
        "extensions",
        "plugins",
        "skills",
        "skills-cursor",
        "agents",
        "commands",
        "rules",
    ];
    let mut protected_paths: Vec<String> = Vec::new();
    for root in [user_config, data_home, fixed_home] {
        for name in settings {
            protected_paths.push(path_join(root, name));
        }
    }
    let mut folders_map = Map::new();
    folders_map.insert(
        "folders".to_string(),
        Value::Array(unique_paths(vec![
            path_join(data_home, "projects"),
            path_join(fixed_home, "projects"),
        ])),
    );
    folders_map.insert(
        "names".to_string(),
        Value::Array(vec![
            Value::String(".workspace-trusted".to_string()),
            Value::String("mcp-approvals.json".to_string()),
        ]),
    );
    let mut out = Map::new();
    out.insert(
        "writable".to_string(),
        Value::Array(unique_paths(vec![
            confined_config.to_string(),
            data_home.to_string(),
            fixed_home.to_string(),
            confined_cache.to_string(),
        ])),
    );
    out.insert(
        "writableContents".to_string(),
        Value::Array(keychain_files.into_iter().map(Value::String).collect::<Vec<Value>>()),
    );
    out.insert("protected".to_string(), Value::Array(unique_paths(protected_paths)));
    out.insert("protectedInProjects".to_string(), Value::Object(folders_map));
    Ok(Value::Object(out))
}

fn cline_paths(input: &Map<String, Value>) -> Result<Value, String> {
    let data = field_str(input, "data")?;
    let db = field_str(input, "db")?;
    let connectors = field_str(input, "connectors")?;
    let databases = string_list_field(input, "databases")?;
    let session_dir = field_str(input, "sessionDir")?;
    let global_settings = field_str(input, "globalSettings")?;
    let mcp_settings = field_str(input, "mcpSettings")?;
    let connector_settings = field_str(input, "connectorSettings")?;
    let _ = db;
    let mut protected_paths: Vec<String> = vec![
        global_settings.to_string(),
        mcp_settings.to_string(),
        connectors.to_string(),
        connector_settings.to_string(),
    ];
    for file in &databases {
        protected_paths.push(file.clone());
        protected_paths.push(format!("{file}-wal"));
        protected_paths.push(format!("{file}-shm"));
        protected_paths.push(format!("{file}-journal"));
    }
    let _ = data;
    let mut out = Map::new();
    out.insert(
        "writable".to_string(),
        Value::Array(unique_paths(vec![
            data.to_string(),
            db.to_string(),
            session_dir.to_string(),
        ])),
    );
    out.insert("protected".to_string(), Value::Array(unique_paths(protected_paths)));
    Ok(Value::Object(out))
}

fn hermes_paths(root: &str, install_states: &str) -> Value {
    let protected_names = [
        "hermes-agent",
        "hermes-setup",
        "config.yaml",
        ".env",
        "SOUL.md",
        "skills",
        "skill-bundles",
        "hooks",
        "cron",
        "scripts",
        "plugins",
        "desktop-plugins",
        "relay-plugins.toml",
        "profiles",
        "active_profile",
        "pairing",
        "platforms",
        "installs",
        "bootstrap-cache",
        "tools",
    ];
    let mut out = Map::new();
    out.insert(
        "writable".to_string(),
        Value::Array(vec![Value::String(root.to_string())]),
    );
    out.insert(
        "protected".to_string(),
        Value::Array(
            protected_names
                .iter()
                .map(|name| Value::String(path_join(root, name)))
                .collect::<Vec<Value>>(),
        ),
    );
    out.insert(
        "lockFilesIn".to_string(),
        Value::Array(vec![Value::String(install_states.to_string())]),
    );
    Value::Object(out)
}

fn mistral_paths(vibe_home: &str, keychain_files: &[String]) -> Value {
    let protected_names = [
        "config.toml",
        ".env",
        "trusted_folders.toml",
        "hooks.toml",
        "AGENTS.md",
        "tools",
        "skills",
        "skills.toml",
        "skills-registry-cache",
        "agents",
        "prompts",
        "plugins",
        "projects.toml",
        "local_projects.toml",
        "managed_config_cache.json",
        "model_catalog_cache.json",
        "connector_bootstrap_cache.json",
    ];
    let mut out = Map::new();
    out.insert(
        "writable".to_string(),
        Value::Array(vec![Value::String(vibe_home.to_string())]),
    );
    out.insert(
        "writableContents".to_string(),
        Value::Array(
            keychain_files
                .iter()
                .map(|path| Value::String(path.clone()))
                .collect::<Vec<Value>>(),
        ),
    );
    out.insert(
        "protected".to_string(),
        Value::Array(
            protected_names
                .iter()
                .map(|name| Value::String(path_join(vibe_home, name)))
                .collect::<Vec<Value>>(),
        ),
    );
    Value::Object(out)
}

fn copilot_paths(input: &Map<String, Value>) -> Result<Value, String> {
    let copilot_home = field_str(input, "copilotHome")?;
    let confined_cache = field_str(input, "confinedCache")?;
    let keychain_files = string_list_field(input, "keychainFiles")?;
    let protected_names = [
        "config.json",
        "config",
        "settings.json",
        "mcp-config.json",
        "lsp-config.json",
        "permissions-config.json",
        "mcp-oauth-config",
        "mcp-oauth-config.json",
        "copilot-instructions.md",
        "instructions",
        "hooks",
        "skills",
        "agents",
        "plugins",
        "installed-plugins",
        "extensions",
        "pkg",
    ];
    let mut out = Map::new();
    out.insert(
        "writable".to_string(),
        Value::Array(vec![
            Value::String(copilot_home.to_string()),
            Value::String(confined_cache.to_string()),
        ]),
    );
    out.insert(
        "writableContents".to_string(),
        Value::Array(keychain_files.into_iter().map(Value::String).collect::<Vec<Value>>()),
    );
    out.insert(
        "protected".to_string(),
        Value::Array(
            protected_names
                .iter()
                .map(|name| Value::String(path_join(copilot_home, name)))
                .collect::<Vec<Value>>(),
        ),
    );
    Ok(Value::Object(out))
}

fn confine_target(
    can_confine: bool,
    sandbox_exists: bool,
    sandbox_exec: &str,
    profile: &str,
    target: &Map<String, Value>,
) -> Result<Value, String> {
    if !can_confine {
        let mut out = Map::new();
        out.insert("error".to_string(), Value::String("macOnly".to_string()));
        return Ok(Value::Object(out));
    }
    if !sandbox_exists {
        let mut out = Map::new();
        out.insert("error".to_string(), Value::String("unavailable".to_string()));
        return Ok(Value::Object(out));
    }
    let command = target
        .get("command")
        .and_then(Value::as_str)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let args = target
        .get("args")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut full_args: Vec<Value> = vec![
        Value::String("-p".to_string()),
        Value::String(profile.to_string()),
        Value::String(command.to_string()),
    ];
    full_args.extend(args.iter().cloned());
    let mut out = Map::new();
    out.insert("command".to_string(), Value::String(sandbox_exec.to_string()));
    out.insert("args".to_string(), Value::Array(full_args));
    out.insert("windowsVerbatimArguments".to_string(), Value::Bool(false));
    Ok(Value::Object(out))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_seatbelt_profile_v1(request: *const c_char) -> *mut c_char {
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
    fn antigravity_state_paths_handles_utf8() {
        let res = run(json!({
            "op": "antigravityStatePaths",
            "geminiHome": "/Users/gustavo/.gemini-ñ"
        }))
        .unwrap();
        assert!(res["value"].is_array() || res["value"].is_object());
    }
}
