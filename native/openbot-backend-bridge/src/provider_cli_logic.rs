use regex::Regex;
use serde_json::{Map, Value, json};
use std::sync::LazyLock;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    Ok(json!({ "value": value }))
}

fn object(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
}

fn text_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    input.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn opt_text<'a>(input: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    input.get(key).and_then(Value::as_str)
}

fn flag(input: &Map<String, Value>, key: &str) -> bool {
    input.get(key) == Some(&Value::Bool(true))
}

fn string_list(input: &Map<String, Value>, key: &str) -> Vec<String> {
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

fn string_map(value: Option<&Value>) -> Map<String, Value> {
    value
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

fn merge_env(first: Option<&Value>, second: Option<&Value>) -> Value {
    let mut out = string_map(first);
    for (key, value) in string_map(second) {
        out.insert(key, value);
    }
    Value::Object(out)
}

fn join_path(base: &str, tail: &str) -> String {
    if base.is_empty() {
        return tail.to_string();
    }
    if base.ends_with('/') {
        format!("{}{}", base, tail)
    } else {
        format!("{}/{}", base, tail)
    }
}

fn cli_command(argv: Value, env: Value, timeout_ms: i64) -> Value {
    json!({
        "argv": argv,
        "env": env,
        "timeoutMs": timeout_ms,
    })
}

fn list_arg(names: &[&str]) -> Value {
    json!({ "kind": "providerList", "names": names })
}

fn env_map(entries: Value) -> Value {
    json!({ "kind": "map", "values": entries })
}

fn env_cli_source() -> Value {
    json!({
        "kind": "cliSource",
        "managed": { "DISABLE_AUTOUPDATER": "1" },
        "system": {},
    })
}

fn provider_envs(platform: &str) -> Value {
    let kimi_env = json!({ "KIMI_CLI_NO_AUTO_UPDATE": "1" });
    let mut kimi_code_env = Map::new();
    kimi_code_env.insert(
        "KIMI_CLI_NO_AUTO_UPDATE".to_string(),
        Value::String("1".to_string()),
    );
    if platform != "win32" {
        kimi_code_env.insert("BROWSER".to_string(), Value::String("true".to_string()));
    }
    json!({
        "antigravity": {
            "WSL_DISTRO_NAME": "OpenBot",
            "AGY_CLI_DISABLE_AUTO_UPDATE": "true",
        },
        "antigravityLink": {
            "WSL_DISTRO_NAME": "OpenBot",
            "AGY_CLI_DISABLE_AUTO_UPDATE": "true",
            "SSH_CONNECTION": "127.0.0.1 0 127.0.0.1 0",
        },
        "cline": {
            "CLINE_SESSION_BACKEND_MODE": "local",
            "CLINE_NO_AUTO_UPDATE": "1",
        },
        "copilot": { "COPILOT_AUTO_UPDATE": "false" },
        "kimi": kimi_env,
        "kimiCodeLogin": Value::Object(kimi_code_env),
        "mistral": {
            "VIBE_ENABLE_TELEMETRY": "false",
            "VIBE_EXPERIMENTAL_ENABLE_MODEL_CATALOG": "true",
        },
    })
}

fn provider_commands() -> Value {
    json!({
        "claudeSignIn": {
            "argv": list_arg(&["claudeLogin"]),
            "env": env_cli_source(),
            "timeoutMs": 600_000,
            "pageByOpenBotOn": ["win32", "darwin"],
            "failureText": true,
        },
        "claudeCodeSignIn": {
            "argv": list_arg(&["claudeLogin"]),
            "env": env_cli_source(),
            "timeoutMs": 600_000,
        },
        "claudeSignOut": {
            "argv": list_arg(&["authLogout"]),
            "env": env_cli_source(),
            "timeoutMs": 30_000,
        },
        "grokSignIn": {
            "argv": list_arg(&["grokLogin"]),
            "env": env_map(json!({ "GROK_OAUTH2_REFERRER": "openbot" })),
            "timeoutMs": 600_000,
        },
        "grokCodeSignIn": {
            "argv": list_arg(&["grokLogin", "deviceAuth"]),
            "env": env_map(json!({ "GROK_OAUTH2_REFERRER": "openbot" })),
            "timeoutMs": 600_000,
        },
        "grokSignOut": cli_command(list_arg(&["grokLogout"]), env_map(json!({})), 30_000),
        "museSignOut": cli_command(
            list_arg(&["logout"]),
            env_map(json!({ "MUSE_NO_AUTO_UPDATE": "1" })),
            30_000
        ),
        "codexSignIn": cli_command(list_arg(&["login"]), env_map(json!({})), 600_000),
        "codexCodeSignIn": cli_command(
            list_arg(&["login", "deviceAuth"]),
            env_map(json!({})),
            600_000
        ),
        "codexSignOut": cli_command(list_arg(&["logout"]), env_map(json!({})), 30_000),
        "codexKeySignIn": cli_command(
            list_arg(&["codexKeyLogin"]),
            env_map(json!({})),
            60_000
        ),
        "cursorCodeSignIn": cli_command(
            list_arg(&["login"]),
            env_map(json!({ "NO_OPEN_BROWSER": "1" })),
            600_000
        ),
        "cursorSignOut": cli_command(list_arg(&["logout"]), env_map(json!({})), 30_000),
        "clineCodeSignIn": cli_command(
            list_arg(&["clineLogin"]),
            env_map(json!({
                "CLINE_SESSION_BACKEND_MODE": "local",
                "CLINE_NO_AUTO_UPDATE": "1",
            })),
            600_000
        ),
        "copilotSignIn": cli_command(
            list_arg(&["login"]),
            env_map(json!({ "COPILOT_AUTO_UPDATE": "false" })),
            600_000
        ),
        "copilotCodeSignIn": {
            "argv": list_arg(&["login", "deviceCode"]),
            "env": env_map(json!({ "COPILOT_AUTO_UPDATE": "false" })),
            "timeoutMs": 600_000,
            "closeInput": true,
        },
        "copilotSignOut": {
            "argv": { "kind": "acp", "provider": "copilot" },
            "env": env_map(json!({ "COPILOT_AUTO_UPDATE": "false" })),
            "timeoutMs": 30_000,
            "acpLogout": true,
        },
        "hermesSignIn": cli_command(
            list_arg(&["hermesLogin"]),
            env_map(json!({})),
            600_000
        ),
        "hermesCodeSignIn": {
            "argv": list_arg(&["hermesLogin", "noBrowser"]),
            "env": env_map(json!({})),
            "timeoutMs": 600_000,
            "closeInput": true,
        },
        "kimiSignOut": cli_command(
            list_arg(&["logout"]),
            env_map(json!({ "KIMI_CLI_NO_AUTO_UPDATE": "1" })),
            30_000
        ),
        "devinSignOut": cli_command(list_arg(&["authLogout"]), env_map(json!({})), 30_000),
        "mistralSignOut": {
            "argv": { "kind": "acp", "provider": "mistral" },
            "env": env_map(json!({
                "VIBE_ENABLE_TELEMETRY": "false",
                "VIBE_EXPERIMENTAL_ENABLE_MODEL_CATALOG": "true",
            })),
            "timeoutMs": 30_000,
            "acpLogout": "_auth/signOut",
        },
        "antigravityCodeSignIn": { "special": "antigravityCodeSignIn" },
        "antigravityAccountCodeSignIn": { "special": "antigravityAccountCodeSignIn" },
        "antigravitySignOut": { "special": "antigravitySignOut" },
        "kimiSignInFalse": { "special": "kimiSignInFalse" },
        "kimiSignInTrue": { "special": "kimiSignInTrue" },
    })
}

fn set_acp_argv_provider(descriptor: Option<&mut Value>, id: &str) {
    if let Some(record) = descriptor.and_then(Value::as_object_mut)
        && let Some(argv) = record.get_mut("argv").and_then(Value::as_object_mut)
        && argv.get("kind").and_then(Value::as_str) == Some("acp")
    {
        argv.insert("provider".to_string(), Value::String(id.to_string()));
    }
}

fn acp_driver_spec(id: &str, fields: Value) -> Value {
    let mut out = fields.as_object().cloned().unwrap_or_default();
    out.insert("id".to_string(), Value::String(id.to_string()));
    if let Some(acp) = out.get_mut("acp").and_then(Value::as_object_mut) {
        acp.insert("launch".to_string(), Value::String(id.to_string()));
    }
    set_acp_argv_provider(out.get_mut("signIn"), id);
    set_acp_argv_provider(out.get_mut("codeSignIn"), id);
    if let Some(accounts) = out.get_mut("accounts").and_then(Value::as_object_mut) {
        set_acp_argv_provider(accounts.get_mut("signIn"), id);
    }
    if !out.contains_key("validateAccount") {
        out.insert(
            "validateAccount".to_string(),
            Value::String("none".to_string()),
        );
    }
    if !out.contains_key("authState") {
        out.insert("authState".to_string(), json!({ "kind": id }));
    }
    Value::Object(out)
}

fn action_driver_spec(id: &str, fields: Value) -> Value {
    let mut out = fields.as_object().cloned().unwrap_or_default();
    out.insert("id".to_string(), Value::String(id.to_string()));
    Value::Object(out)
}

fn provider_driver_specs(request: &Map<String, Value>) -> Value {
    let key_only = string_list(request, "keyOnlyProviders");
    let cursor_min = opt_text(request, "cursorKeyAccountsMinVersion").unwrap_or("2026.10.01");
    let codex_login_file = opt_text(request, "codexLoginFile").unwrap_or("auth.json");
    let platform = opt_text(request, "platform").unwrap_or("");
    let mut drivers: Vec<Value> = Vec::new();
    drivers.push(action_driver_spec(
        "pi",
        json!({
            "piProvider": "pi",
            "signIn": { "kind": "terminal", "timeoutMs": 600_000 },
            "signInFiles": { "kind": "join", "dir": "pi", "names": ["auth.json", "models.json"] },
            "catalog": { "features": "pi" },
            "resolveCli": "pi",
            "authState": { "kind": "pi" },
            "validateAccount": "none",
        }),
    ));
    for id in key_only {
        drivers.push(action_driver_spec(
            &id,
            json!({
                "piProvider": id,
                "cliProvider": "pi",
                "signIn": { "kind": "external" },
                "resolveCli": "pi",
                "authState": { "kind": id },
                "validateAccount": "none",
            }),
        ));
    }
    drivers.push(action_driver_spec(
        "muse",
        json!({
            "signIn": { "kind": "muse-device", "timeoutMs": 600_000 },
            "codeSignIn": { "kind": "muse-device", "timeoutMs": 600_000 },
            "signOut": "museSignOut",
            "resolveCli": "muse",
            "authState": { "kind": "muse" },
            "validateAccount": "none",
        }),
    ));
    drivers.push(action_driver_spec(
        "codex",
        json!({
            "signIn": { "kind": "browser" },
            "codeSignIn": { "kind": "codex-device" },
            "accounts": {
                "homeVariable": "CODEX_HOME",
                "signIn": { "kind": "cli-command", "command": "codexSignIn" },
                "codeSignIn": { "flow": "device", "command": "codexCodeSignIn" },
                "signOut": "codexSignOut",
                "keySignIn": {
                    "command": "codexKeySignIn",
                    "accountType": "apiKey",
                    "loginFile": codex_login_file,
                    "hook": "codex",
                },
            },
            "signInFiles": { "kind": "join", "dir": "codex", "names": [codex_login_file] },
            "catalog": {
                "features": "codex",
                "modelFields": "serviceTier",
                "source": "codex",
                "keyModels": "codex",
            },
            "resolveCli": "codex",
            "authState": { "kind": "chatgpt" },
            "validateAccount": "codex",
        }),
    ));
    drivers.push(action_driver_spec(
        "claude",
        json!({
            "signIn": { "kind": "cli-command", "command": "claudeSignIn" },
            "codeSignIn": { "kind": "cli", "flow": "paste", "command": "claudeCodeSignIn" },
            "accounts": {
                "homeVariable": "CLAUDE_CONFIG_DIR",
                "signIn": { "kind": "cli-command", "command": "claudeSignIn" },
                "codeSignIn": { "flow": "paste", "command": "claudeCodeSignIn" },
                "signOut": "claudeSignOut",
                "keyAccount": { "variable": "ANTHROPIC_API_KEY", "hook": "anthropic" },
            },
            "catalog": { "modelName": "claude", "modelFields": "serviceTier" },
            "resolveCli": "claude",
            "authState": { "kind": "claude" },
            "validateAccount": "none",
        }),
    ));
    drivers.push(action_driver_spec(
        "grok",
        json!({
            "signIn": { "kind": "cli-command", "command": "grokSignIn" },
            "codeSignIn": { "kind": "cli", "flow": "device", "command": "grokCodeSignIn" },
            "accounts": {
                "homeVariable": "GROK_HOME",
                "signIn": { "kind": "cli-command", "command": "grokSignIn" },
                "codeSignIn": { "flow": "device", "command": "grokCodeSignIn" },
            },
            "signInFiles": { "kind": "grok" },
            "signOut": "grokSignOut",
            "catalog": { "features": "grok" },
            "resolveCli": "grok",
            "authState": { "kind": "grok" },
            "validateAccount": "none",
        }),
    ));
    drivers.push(acp_driver_spec(
        "opencode",
        json!({
            "signIn": { "kind": "external" },
            "catalog": {
                "features": "opencode",
                "modelFields": "steering",
                "fallback": "openCode",
            },
            "resolveCli": "opencode",
            "acp": {
                "flavor": "OPENCODE_ACP_FLAVOR",
                "options": "opencode",
                "messageHook": "opencode",
            },
        }),
    ));
    drivers.push(acp_driver_spec(
        "antigravity",
        json!({
            "signIn": { "kind": "acp-authenticate", "special": "antigravityAuth" },
            "rechecksFirstSignInFailure": true,
            "codeSignIn": { "kind": "cli", "flow": "paste", "command": "antigravityCodeSignIn" },
            "accounts": {
                "homeVariable": "GEMINI_HOME",
                "signIn": { "kind": "acp-authenticate", "special": "antigravityAuth" },
                "codeSignIn": { "flow": "paste", "command": "antigravityAccountCodeSignIn" },
                "keyAccount": { "variable": "GEMINI_API_KEY", "hook": "gemini" },
                "supports": "antigravity",
                "usageLeavesSession": true,
                "readIdleUsage": "antigravity",
                "readOwnEmail": "antigravity",
            },
            "signOut": "antigravitySignOut",
            "catalog": { "features": "antigravity" },
            "resolveCli": "antigravity",
            "acp": {
                "flavor": "ANTIGRAVITY_ACP_FLAVOR",
                "env": "antigravity",
                "flags": "antigravity",
                "options": "antigravity",
                "message": "error.provider.antigravitySignIn",
            },
        }),
    ));
    drivers.push(acp_driver_spec(
        "cursor",
        json!({
            "signIn": {
                "kind": "acp-authenticate",
                "methodId": "cursor_login",
                "argv": { "kind": "acp" },
                "timeoutMs": 600_000,
            },
            "codeSignIn": { "kind": "cli", "flow": "link", "command": "cursorCodeSignIn" },
            "signOut": "cursorSignOut",
            "accounts": {
                "keyEnvironment": {
                    "CURSOR_API_KEY": "{key}",
                    "CURSOR_AUTH_TOKEN": "",
                    "AGENT_CLI_CREDENTIAL_STORE": "memory",
                },
                "checkKey": "cursor",
                "supports": "cursorMinVersion",
                "minVersion": cursor_min,
            },
            "resolveCli": "cursor",
            "acp": {
                "flavor": "CURSOR_ACP_FLAVOR",
                "options": "cursor",
                "message": "error.provider.cursorSignIn",
            },
        }),
    ));
    drivers.push(acp_driver_spec(
        "cline",
        json!({
            "signIn": {
                "kind": "acp-authenticate",
                "methodId": "cline",
                "argv": { "kind": "acp" },
                "env": {
                    "CLINE_SESSION_BACKEND_MODE": "local",
                    "CLINE_NO_AUTO_UPDATE": "1",
                },
                "timeoutMs": 600_000,
            },
            "codeSignIn": { "kind": "cli", "flow": "device", "command": "clineCodeSignIn" },
            "resolveCli": "cline",
            "acp": {
                "flavor": "CLINE_ACP_FLAVOR",
                "env": "cline",
                "options": "cline",
                "message": "error.provider.clineSignIn",
            },
        }),
    ));
    drivers.push(acp_driver_spec(
        "kimi",
        json!({
            "signIn": { "kind": "cli-command", "command": "kimiSignInFalse" },
            "codeSignIn": { "kind": "cli", "flow": "device", "command": "kimiSignInTrue" },
            "signOut": "kimiSignOut",
            "catalog": { "features": "kimi" },
            "resolveCli": "kimi",
            "acp": {
                "flavor": "KIMI_ACP_FLAVOR",
                "env": "kimi",
                "options": "kimi",
                "message": "error.provider.kimiSignIn",
            },
        }),
    ));
    drivers.push(acp_driver_spec(
        "devin",
        json!({
            "signIn": {
                "kind": "acp-authenticate",
                "methodId": "devin-browser",
                "argv": { "kind": "acp" },
                "timeoutMs": 600_000,
            },
            "signInFiles": { "kind": "join", "dir": "devin", "names": ["credentials.toml"] },
            "signOut": "devinSignOut",
            "resolveCli": "devin",
            "acp": {
                "flavor": "DEVIN_ACP_FLAVOR",
                "statePaths": "devin",
                "message": "error.provider.devinSignIn",
            },
        }),
    ));
    drivers.push(acp_driver_spec(
        "copilot",
        json!({
            "signIn": { "kind": "cli-command", "command": "copilotSignIn" },
            "codeSignIn": { "kind": "cli", "flow": "device", "command": "copilotCodeSignIn" },
            "signOut": "copilotSignOut",
            "signInFiles": { "kind": "join", "dir": "copilot", "names": ["config.json"] },
            "catalog": { "features": "copilot" },
            "resolveCli": "copilot",
            "acp": {
                "flavor": "COPILOT_ACP_FLAVOR",
                "env": "copilot",
                "statePaths": "copilot",
                "options": "copilot",
                "message": "error.provider.copilotSignIn",
            },
        }),
    ));
    drivers.push(acp_driver_spec(
        "mistral",
        json!({
            "signIn": {
                "kind": "acp-authenticate",
                "methodId": "browser-auth",
                "argv": { "kind": "acp" },
                "env": {
                    "VIBE_ENABLE_TELEMETRY": "false",
                    "VIBE_EXPERIMENTAL_ENABLE_MODEL_CATALOG": "true",
                },
                "timeoutMs": 600_000,
            },
            "codeSignIn": {
                "kind": "acp-delegated",
                "methodId": "browser-auth-delegated",
                "argv": { "kind": "acp" },
                "env": {
                    "VIBE_ENABLE_TELEMETRY": "false",
                    "VIBE_EXPERIMENTAL_ENABLE_MODEL_CATALOG": "true",
                },
                "timeoutMs": 600_000,
            },
            "signOut": "mistralSignOut",
            "signInFiles": {
                "kind": "join",
                "dir": "mistral",
                "names": [".env", "config.toml"],
            },
            "catalog": { "features": "mistral" },
            "resolveCli": "mistral",
            "acp": {
                "flavor": "MISTRAL_ACP_FLAVOR",
                "env": "mistral",
                "statePaths": "mistral",
                "message": "error.provider.mistralSignIn",
            },
        }),
    ));
    drivers.push(acp_driver_spec(
        "hermes",
        json!({
            "signIn": { "kind": "cli-command", "command": "hermesSignIn" },
            "codeSignIn": { "kind": "cli", "flow": "device", "command": "hermesCodeSignIn" },
            "signInFiles": {
                "kind": "join",
                "dir": "hermes",
                "names": ["auth.json", ".env", "config.yaml"],
            },
            "resolveCli": "hermes",
            "acp": {
                "flavor": "HERMES_ACP_FLAVOR",
                "options": "hermes",
                "message": "error.provider.hermesSignIn",
            },
        }),
    ));
    drivers.push(action_driver_spec(
        "acp",
        json!({
            "signIn": { "kind": "external" },
            "catalog": { "features": "acp", "modelFields": "steering" },
            "resolveCli": "acp",
            "authState": { "kind": "acp" },
            "validateAccount": "none",
        }),
    ));
    json!({
        "env": provider_envs(platform),
        "commands": provider_commands(),
        "drivers": drivers,
    })
}

fn claude_sign_in_failure(input: &Map<String, Value>) -> Result<Value, String> {
    let output = opt_text(input, "output").unwrap_or("");
    let failure_text = opt_text(input, "failureText").unwrap_or("");
    let lower = output.to_ascii_lowercase().replace('ſ', "s");
    let found = lower.match_indices("couldn").any(|(index, prefix)| {
        let mut rest = lower[index + prefix.len()..].chars();
        matches!(rest.next(), Some(ch) if !matches!(ch, '\n' | '\r' | '\u{2028}' | '\u{2029}'))
            && rest.as_str().starts_with("t save your login")
    });
    value_result(if found {
        Value::String(failure_text.to_string())
    } else {
        Value::Null
    })
}

fn is_key_account_support(input: &Map<String, Value>) -> Result<Value, String> {
    let has_key = flag(input, "hasKey")
        || input
            .get("support")
            .is_some_and(|support| !support.is_null() && support.get("keyEnvironment").is_some());
    value_result(Value::Bool(has_key))
}

fn opencode_env(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    if opt_text(input, "source") == Some("managed") {
        out.insert(
            "OPENCODE_DISABLE_AUTOUPDATE".to_string(),
            Value::String("1".to_string()),
        );
    }
    value_result(Value::Object(out))
}

fn join_path_op(input: &Map<String, Value>) -> Result<Value, String> {
    let base = opt_text(input, "base").unwrap_or("");
    let tail = opt_text(input, "tail").unwrap_or("");
    value_result(Value::String(join_path(base, tail)))
}

fn key_environment(input: &Map<String, Value>) -> Result<Value, String> {
    let template = string_map(input.get("template"));
    let key = opt_text(input, "key").unwrap_or("");
    let mut out = Map::new();
    for (name, value) in template {
        let text = match value {
            Value::String(text) => Value::String(text.replace("{key}", key)),
            other => other,
        };
        out.insert(name, text);
    }
    value_result(Value::Object(out))
}

fn antigravity_uses_saved_key(input: &Map<String, Value>) -> Result<Value, String> {
    let has_api_key = flag(input, "hasApiKey");
    let has_account_environment = flag(input, "hasAccountEnvironment");
    value_result(Value::Bool(has_api_key && !has_account_environment))
}

fn settings_unreadable(input: &Map<String, Value>) -> Result<Value, String> {
    let read_ok = flag(input, "readOk");
    let missing = flag(input, "missing");
    value_result(Value::Bool(!read_ok && !missing))
}

fn antigravity_temp(input: &Map<String, Value>) -> Result<Value, String> {
    let Some(directory) = opt_text(input, "providerTempDirectory") else {
        return value_result(Value::Null);
    };
    let root = join_path(directory, "antigravity");
    value_result(json!({
        "root": root,
        "availableDiskBytes": input.get("availableDiskBytes").cloned().unwrap_or(Value::Null),
    }))
}

fn saved_key_allowed(input: &Map<String, Value>) -> Result<Value, String> {
    let account_present = flag(input, "accountPresent");
    let has_gateway = flag(input, "hasGateway");
    let has_gemini_key = flag(input, "hasGeminiKey");
    value_result(Value::Bool(
        !account_present && !has_gateway && !has_gemini_key,
    ))
}

fn require_hermes_provider(input: &Map<String, Value>) -> Result<Value, String> {
    let setup = opt_text(input, "setupMethod").unwrap_or("hermes-setup");
    let methods = string_list(input, "methodIds");
    value_result(Value::Bool(
        !methods.is_empty() && methods.iter().all(|method| method == setup),
    ))
}

fn kimi_login_env(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = string_map(input.get("base"));
    if flag(input, "isPython")
        && let Some(python) = input.get("pythonEnv").and_then(Value::as_object)
    {
        for (key, value) in python {
            out.insert(key.clone(), value.clone());
        }
    }
    value_result(Value::Object(out))
}

fn kimi_process_env(input: &Map<String, Value>) -> Result<Value, String> {
    let agent_env = input.get("agentEnvironment");
    let merged = if flag(input, "isPython") {
        merge_env(input.get("savedRegionEnv"), agent_env)
    } else {
        merge_env(None, agent_env)
    };
    value_result(merged)
}

fn codex_variable_overrides(input: &Map<String, Value>) -> Result<Value, String> {
    let raw_value = opt_text(input, "openaiBaseUrl")
        .map(str::to_string)
        .or_else(|| {
            input
                .get("variables")
                .and_then(Value::as_object)
                .and_then(|variables| variables.get("OPENAI_BASE_URL"))
                .and_then(Value::as_str)
                .map(str::to_string)
        })
        .unwrap_or_default();
    let provider_name = opt_text(input, "providerName").unwrap_or("");
    let raw = raw_value.trim().trim_end_matches('/').to_string();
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
                    && !raw.chars().any(char::is_whitespace)
            }
            None => false,
        }
    };
    if !valid {
        return value_result(Value::Array(Vec::new()));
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
    let has_api_key = flag(input, "hasOpenAiApiKey")
        || input
            .get("variables")
            .and_then(Value::as_object)
            .is_some_and(|variables| variables.contains_key("OPENAI_API_KEY"));
    if has_api_key {
        out.push(Value::String(format!(
            "model_providers.{}.env_key=OPENAI_API_KEY",
            provider_name
        )));
    }
    value_result(Value::Array(out))
}

fn account_environment_merge(input: &Map<String, Value>) -> Result<Value, String> {
    value_result(merge_env(input.get("agentEnv"), input.get("accountEnv")))
}

fn claude_agent_environment(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    if flag(input, "ttlOneHour") {
        out.insert(
            "ENABLE_PROMPT_CACHING_1H".to_string(),
            Value::String("1".to_string()),
        );
    }
    if let Some(compact) = opt_text(input, "compactWindow") {
        out.insert(
            "CLAUDE_CODE_AUTO_COMPACT_WINDOW".to_string(),
            Value::String(compact.to_string()),
        );
    }
    for group in ["baseEnv", "providerVars"] {
        if let Some(entries) = input.get(group).and_then(Value::as_object) {
            for (key, value) in entries {
                out.insert(key.clone(), value.clone());
            }
        }
    }
    if let Some(own_key) = opt_text(input, "ownKey")
        && !own_key.is_empty()
    {
        out.insert(
            "ANTHROPIC_API_KEY".to_string(),
            Value::String(own_key.to_string()),
        );
    }
    value_result(Value::Object(out))
}

fn claude_provider_variables(input: &Map<String, Value>) -> Result<Value, String> {
    let variables = string_map(input.get("variables"));
    if !flag(input, "accountUsesKey") {
        return value_result(Value::Object(variables));
    }
    let mut out = Map::new();
    for (key, value) in &variables {
        if key != "ANTHROPIC_AUTH_TOKEN" {
            out.insert(key.clone(), value.clone());
        }
    }
    value_result(Value::Object(out))
}

fn claude_fallback_api_key(input: &Map<String, Value>) -> Result<Value, String> {
    if flag(input, "hasAccountEnvironment") {
        return value_result(Value::Bool(false));
    }
    let variables = string_map(input.get("variables"));
    if variables.contains_key("ANTHROPIC_API_KEY") || variables.contains_key("ANTHROPIC_AUTH_TOKEN")
    {
        return value_result(Value::Bool(false));
    }
    value_result(Value::Bool(flag(input, "hasApiKey")))
}

fn claude_setup_directory(input: &Map<String, Value>) -> Result<Value, String> {
    if flag(input, "hasConfigDir") {
        return value_result(Value::Null);
    }
    value_result(match opt_text(input, "directory") {
        Some(directory) => Value::String(directory.to_string()),
        None => Value::String(String::new()),
    })
}

fn steering_fields(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    let steers = input
        .get("model")
        .and_then(Value::as_object)
        .and_then(|model| model.get("steersTurns"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    if steers {
        out.insert("steersTurns".to_string(), Value::Bool(true));
    }
    value_result(Value::Object(out))
}

fn pi_cache_environment(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    if flag(input, "ttlIs1h") {
        out.insert(
            "PI_CACHE_RETENTION".to_string(),
            Value::String("long".to_string()),
        );
    }
    value_result(Value::Object(out))
}

fn is_local_model_server(input: &Map<String, Value>) -> Result<Value, String> {
    let host = opt_text(input, "host").unwrap_or("");
    let result = if host.is_empty() {
        false
    } else if flag(input, "isIp") {
        !flag(input, "isPublic")
    } else {
        host == "localhost"
            || !host.contains('.')
            || [".local", ".lan", ".internal", ".home.arpa"]
                .iter()
                .any(|suffix| host.ends_with(suffix))
    };
    value_result(Value::Bool(result))
}

fn opencode_local_model_fallback(input: &Map<String, Value>) -> Result<Value, String> {
    static PATTERN: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(?:lmstudio|ollama)/").unwrap());
    let model_id = opt_text(input, "modelId").unwrap_or("");
    value_result(Value::Bool(PATTERN.is_match(model_id)))
}

fn opencode_saved_key(input: &Map<String, Value>) -> Result<Value, String> {
    let has_key = flag(input, "hasApiKey");
    let model_id = opt_text(input, "modelId").unwrap_or("").to_lowercase();
    value_result(Value::Bool(has_key && model_id.starts_with("opencode-go/")))
}

fn custom_agent_env(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    if let Some(launch_path) = opt_text(input, "launchPath")
        && !launch_path.is_empty()
    {
        out.insert("PATH".to_string(), Value::String(launch_path.to_string()));
    }
    if let Some(entries) = input.get("configEnv").and_then(Value::as_array) {
        for entry in entries {
            if let (Some(name), Some(value)) = (
                entry.get("name").and_then(Value::as_str),
                entry.get("value").and_then(Value::as_str),
            ) {
                out.insert(name.to_string(), Value::String(value.to_string()));
            }
        }
    }
    value_result(Value::Object(out))
}

fn custom_agent_extra_env(input: &Map<String, Value>) -> Result<Value, String> {
    let env = string_map(input.get("env"));
    let inherited = string_map(input.get("inherited"));
    let mut out = Map::new();
    for (name, value) in inherited {
        let keep_config = name.starts_with("GIT_CONFIG_");
        let allowed = keep_config
            || (!env.contains_key(&name)
                && !(name == "SSL_CERT_FILE" && env.contains_key("SSL_CERT_DIR")));
        if allowed {
            out.insert(name, value);
        }
    }
    value_result(Value::Object(out))
}

fn codex_login_type_valid(input: &Map<String, Value>) -> Result<Value, String> {
    let login_type = opt_text(input, "type").unwrap_or("");
    value_result(Value::Bool(
        login_type == "chatgpt" || login_type == "apiKey",
    ))
}

fn auth_state(input: &Map<String, Value>) -> Result<Value, String> {
    let provider = opt_text(input, "provider").unwrap_or("");
    let email = input.get("email").cloned().unwrap_or(Value::Null);
    if provider == "muse" {
        if opt_text(input, "accountType") == Some("muse") {
            return value_result(json!({ "kind": "muse", "email": email }));
        }
        return value_result(json!({ "kind": "unknown" }));
    }
    if provider == "acp" {
        return value_result(json!({ "kind": "acp", "email": Value::Null }));
    }
    let kind = match provider {
        "codex" => "chatgpt",
        other => other,
    };
    value_result(json!({ "kind": kind, "email": email }))
}

fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Number(number)) => number.as_f64().is_some_and(|value| value != 0.0),
        Some(_) => true,
    }
}

fn account_state_of(input: &Map<String, Value>) -> Result<Value, String> {
    let state = opt_text(input, "value").ok_or_else(invalid)?;
    if matches!(
        state,
        "connected" | "connecting" | "checking" | "signed-out" | "error"
    ) {
        value_result(Value::String(state.to_string()))
    } else {
        Err(invalid())
    }
}

fn own_api_key_notice(input: &Map<String, Value>) -> Result<Value, String> {
    let account_type = opt_text(input, "accountType").unwrap_or("");
    let expected = opt_text(input, "expectedType").unwrap_or("");
    value_result(Value::Bool(
        !account_type.is_empty() && account_type == expected,
    ))
}

fn set_removing(input: &Map<String, Value>) -> Result<Value, String> {
    let has_key = flag(input, "hasKey");
    let removing = flag(input, "removing");
    let action = if has_key == removing {
        "noop"
    } else if removing {
        "add"
    } else {
        "delete"
    };
    value_result(Value::String(action.to_string()))
}

fn pool_decision(input: &Map<String, Value>) -> Result<Value, String> {
    if flag(input, "support") && flag(input, "pools") {
        value_result(input.get("storePool").cloned().unwrap_or(Value::Null))
    } else {
        value_result(Value::Null)
    }
}

fn live_voice_account(input: &Map<String, Value>) -> Result<Value, String> {
    let account_id = opt_text(input, "accountId").unwrap_or("");
    if !flag(input, "supportCodex") || account_id.is_empty() {
        return value_result(Value::Null);
    }
    if flag(input, "isDefault") || flag(input, "storedExists") {
        value_result(Value::String(account_id.to_string()))
    } else {
        value_result(Value::Null)
    }
}

fn account_rows(input: &Map<String, Value>) -> Result<Value, String> {
    let default_uses_api_key = flag(input, "usesApiKey");
    let removes_message = opt_text(input, "removes").unwrap_or("").to_string();
    let mut rows = Vec::new();
    let mut default_row = Map::new();
    default_row.insert("id".to_string(), Value::String("default".to_string()));
    default_row.insert(
        "label".to_string(),
        input.get("label").cloned().unwrap_or(Value::Null),
    );
    default_row.insert(
        "email".to_string(),
        input.get("email").cloned().unwrap_or(Value::Null),
    );
    default_row.insert("state".to_string(), Value::String("connected".to_string()));
    default_row.insert(
        "message".to_string(),
        input.get("message").cloned().unwrap_or(Value::Null),
    );
    if default_uses_api_key {
        default_row.insert("usesApiKey".to_string(), Value::Bool(true));
    }
    rows.push(Value::Object(default_row));
    if let Some(accounts) = input.get("accounts").and_then(Value::as_array) {
        for account in accounts {
            let item = account.as_object().cloned().unwrap_or_default();
            let key_account = flag(&item, "key");
            if key_account && default_uses_api_key {
                continue;
            }
            let state = item.get("state").and_then(Value::as_object);
            let mut row = Map::new();
            row.insert(
                "id".to_string(),
                item.get("id").cloned().unwrap_or(Value::Null),
            );
            row.insert(
                "label".to_string(),
                item.get("label").cloned().unwrap_or(Value::Null),
            );
            row.insert(
                "email".to_string(),
                state
                    .and_then(|entry| entry.get("email"))
                    .cloned()
                    .unwrap_or(Value::Null),
            );
            row.insert(
                "state".to_string(),
                Value::String(
                    state
                        .and_then(|entry| entry.get("state"))
                        .and_then(Value::as_str)
                        .unwrap_or("checking")
                        .to_string(),
                ),
            );
            let message = if flag(&item, "removing") {
                Value::String(removes_message.clone())
            } else {
                state
                    .and_then(|entry| entry.get("message"))
                    .cloned()
                    .unwrap_or(Value::Null)
            };
            row.insert("message".to_string(), message);
            if flag(&item, "usesKey") {
                row.insert("usesApiKey".to_string(), Value::Bool(true));
            }
            if let Some(models) = item.get("models")
                && !models.is_null()
            {
                row.insert("models".to_string(), models.clone());
            }
            rows.push(Value::Object(row));
        }
    }
    value_result(Value::Array(rows))
}

fn account_environment(input: &Map<String, Value>) -> Result<Value, String> {
    let home_variable = opt_text(input, "homeVar").ok_or_else(invalid)?;
    let home = opt_text(input, "home").unwrap_or("");
    let mut out = Map::new();
    out.insert(home_variable.to_string(), Value::String(home.to_string()));
    if let Some(key) = opt_text(input, "key")
        && !key.is_empty()
    {
        out.insert(
            "ANTHROPIC_API_KEY".to_string(),
            Value::String(key.to_string()),
        );
    }
    if let (Some(own_key), Some(variable)) =
        (opt_text(input, "ownKey"), opt_text(input, "ownKeyVar"))
        && !own_key.is_empty()
        && !variable.is_empty()
    {
        out.insert(variable.to_string(), Value::String(own_key.to_string()));
    }
    value_result(Value::Object(out))
}

fn account_usage_resets(input: &Map<String, Value>) -> Result<Value, String> {
    let provider = opt_text(input, "provider").unwrap_or("");
    let mut rows = Vec::new();
    if let Some(accounts) = input.get("accounts").and_then(Value::as_array) {
        for account in accounts {
            let Some(entry) = account.as_object() else {
                continue;
            };
            if opt_text(entry, "state") != Some("connected") {
                continue;
            }
            let Some(credits) = entry.get("credits").filter(|value| value.is_number()) else {
                continue;
            };
            let mut row = Map::new();
            row.insert("provider".to_string(), Value::String(provider.to_string()));
            row.insert(
                "accountId".to_string(),
                entry.get("id").cloned().unwrap_or(Value::Null),
            );
            row.insert("available".to_string(), credits.clone());
            rows.push(Value::Object(row));
        }
    }
    value_result(Value::Array(rows))
}

fn account_store_reading(input: &Map<String, Value>) -> Result<Value, String> {
    let first = input
        .get("usage")
        .and_then(Value::as_object)
        .and_then(|usage| usage.get("limits"))
        .and_then(Value::as_array)
        .and_then(|limits| limits.first())
        .and_then(Value::as_object);
    let Some(first) = first else {
        return value_result(Value::Null);
    };
    if !truthy(first.get("primary")) && !truthy(first.get("secondary")) {
        return value_result(Value::Null);
    }
    let account = input.get("account").and_then(Value::as_object);
    let mut limit = first.clone();
    limit.insert(
        "id".to_string(),
        account
            .and_then(|entry| entry.get("provider"))
            .cloned()
            .unwrap_or(Value::Null),
    );
    limit.insert(
        "accountId".to_string(),
        account
            .and_then(|entry| entry.get("id"))
            .cloned()
            .unwrap_or(Value::Null),
    );
    value_result(Value::Object(limit))
}

fn lower_optional_text(value: Option<&Value>) -> Option<String> {
    value.and_then(Value::as_str).map(str::to_lowercase)
}

fn same_login(login: &Map<String, Value>, other: Option<&Value>) -> bool {
    let other_object = other.and_then(Value::as_object);
    if lower_optional_text(other_object.and_then(|entry| entry.get("email")))
        != lower_optional_text(login.get("email"))
    {
        return false;
    }
    let other_organization = other_object
        .and_then(|entry| entry.get("organization"))
        .cloned();
    let login_organization = login.get("organization").cloned();
    other_organization == login_organization
}

fn account_login_taken(input: &Map<String, Value>) -> Result<Value, String> {
    let login = input
        .get("login")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if same_login(&login, input.get("own")) {
        return value_result(Value::Bool(true));
    }
    let account_id = opt_text(input, "accountId").unwrap_or("");
    let taken = input
        .get("accounts")
        .and_then(Value::as_array)
        .is_some_and(|accounts| {
            accounts.iter().any(|account| {
                let entry = account.as_object();
                let id = entry
                    .and_then(|object| object.get("id"))
                    .and_then(Value::as_str)
                    .unwrap_or("");
                id != account_id && same_login(&login, entry.and_then(|object| object.get("state")))
            })
        });
    value_result(Value::Bool(taken))
}

fn account_set_state_patch(input: &Map<String, Value>) -> Result<Value, String> {
    let current = input
        .get("current")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let current_state = current
        .get("state")
        .and_then(Value::as_str)
        .map(str::to_string);
    let patch = input.get("patch").and_then(Value::as_object);
    let patch_state;
    let email;
    let organization;
    let message;
    let patch_uses_api_key;
    if let Some(patch) = patch {
        patch_state = patch
            .get("state")
            .and_then(Value::as_str)
            .map(str::to_string);
        let pick = |key: &str| match patch.get(key) {
            Some(value) => value.clone(),
            None => current.get(key).cloned().unwrap_or(Value::Null),
        };
        email = pick("email");
        organization = pick("organization");
        message = pick("message");
        patch_uses_api_key = match patch.get("usesApiKey") {
            Some(Value::Bool(flag)) => Some(*flag),
            _ => None,
        };
    } else {
        let pick_text = |patch_key: &str, present_key: &str, current_key: &str| -> Value {
            if flag(input, present_key) {
                return input.get(patch_key).cloned().unwrap_or(Value::Null);
            }
            current.get(current_key).cloned().unwrap_or(Value::Null)
        };
        patch_state = input
            .get("patchState")
            .and_then(Value::as_str)
            .map(str::to_string);
        email = pick_text("patchEmail", "patchEmailPresent", "email");
        organization = pick_text(
            "patchOrganization",
            "patchOrganizationPresent",
            "organization",
        );
        message = pick_text("patchMessage", "patchMessagePresent", "message");
        patch_uses_api_key = match input.get("patchUsesApiKey") {
            Some(Value::Bool(flag)) => Some(*flag),
            _ => None,
        };
    }
    let state = match &patch_state {
        Some(text) if !text.is_empty() => text.clone(),
        _ => current_state
            .clone()
            .unwrap_or_else(|| "checking".to_string()),
    };
    let uses_api_key = match patch_uses_api_key {
        Some(flag) => flag,
        None => current.get("usesApiKey") == Some(&Value::Bool(true)),
    };
    let now_ms = input.get("nowMs").and_then(Value::as_i64).unwrap_or(0);
    let checked_at = if patch_state.as_deref() == Some("connected")
        || patch_state.as_deref() == Some("signed-out")
    {
        now_ms
    } else {
        current
            .get("checkedAt")
            .and_then(Value::as_i64)
            .unwrap_or(0)
    };
    let changed = match &patch_state {
        Some(text) if !text.is_empty() => current_state.as_deref() != Some(text.as_str()),
        _ => false,
    };
    value_result(json!({
        "state": state,
        "email": email,
        "organization": organization,
        "message": message,
        "usesApiKey": uses_api_key,
        "checkedAt": checked_at,
        "changed": changed,
        "fromState": current_state,
    }))
}

fn account_code_start(input: &Map<String, Value>) -> Result<Value, String> {
    let mut start = Map::new();
    match input
        .get("printed")
        .filter(|value| !value.is_null())
        .and_then(Value::as_object)
    {
        None => {
            start.insert("kind".to_string(), Value::String("connected".to_string()));
        }
        Some(printed) => {
            let flow = opt_text(printed, "flow").unwrap_or("");
            if flow != "device" {
                start.insert("kind".to_string(), Value::String(flow.to_string()));
                start.insert(
                    "verificationUrl".to_string(),
                    printed
                        .get("verificationUrl")
                        .cloned()
                        .unwrap_or(Value::Null),
                );
                start.insert(
                    "expiresAt".to_string(),
                    input.get("expiresAt").cloned().unwrap_or(Value::Null),
                );
            } else {
                start.insert("kind".to_string(), Value::String("code".to_string()));
                start.insert(
                    "userCode".to_string(),
                    printed.get("userCode").cloned().unwrap_or(Value::Null),
                );
                start.insert(
                    "verificationUrl".to_string(),
                    printed
                        .get("verificationUrl")
                        .cloned()
                        .unwrap_or(Value::Null),
                );
                if let Some(complete) = opt_text(printed, "verificationUrlComplete")
                    && !complete.is_empty()
                {
                    start.insert(
                        "verificationUrlComplete".to_string(),
                        Value::String(complete.to_string()),
                    );
                }
                start.insert(
                    "expiresAt".to_string(),
                    input.get("expiresAt").cloned().unwrap_or(Value::Null),
                );
            }
        }
    }
    value_result(json!({
        "accountId": input.get("accountId").cloned().unwrap_or(Value::Null),
        "start": start,
    }))
}

fn account_code_sign_in_status(input: &Map<String, Value>) -> Result<Value, String> {
    let host_ended = opt_text(input, "hostEnded").unwrap_or("").to_string();
    let make_result = |error: Value| -> Value { json!({ "result": { "error": error } }) };
    let value = if flag(input, "signIns") {
        if flag(input, "code") {
            json!({ "result": null })
        } else {
            make_result(Value::String(host_ended))
        }
    } else {
        let ended = input
            .get("ended")
            .filter(|value| !value.is_null())
            .and_then(Value::as_object);
        let ended_error = ended.and_then(|entry| entry.get("error"));
        let ended_error_value = ended_error.cloned().unwrap_or(Value::Null);
        let accepted = ended.is_some()
            && (ended_error.is_none() || !ended_error_value.is_null() || flag(input, "account"));
        if accepted {
            make_result(ended_error_value)
        } else {
            make_result(Value::String(host_ended))
        }
    };
    value_result(value)
}

fn default_usage_model(input: &Map<String, Value>) -> Result<Value, String> {
    let provider = opt_text(input, "provider").ok_or_else(invalid)?;
    let default_model = opt_text(input, "defaultModel");
    if provider == "codex" {
        return value_result(Value::Null);
    }
    value_result(match default_model {
        Some(text) if !text.is_empty() => Value::String(text.to_string()),
        _ => Value::Null,
    })
}

fn removal_key(input: &Map<String, Value>) -> Result<Value, String> {
    let provider = opt_text(input, "provider").ok_or_else(invalid)?;
    let account_id = opt_text(input, "accountId").ok_or_else(invalid)?;
    value_result(Value::String(format!("{}\n{}", provider, account_id)))
}

fn plan_accounts(input: &Map<String, Value>) -> Result<Value, String> {
    let mut ids = Vec::new();
    if let Some(accounts) = input.get("accounts").and_then(Value::as_array) {
        for account in accounts {
            let Some(entry) = account.as_object() else {
                continue;
            };
            if flag(entry, "usesKey") {
                continue;
            }
            if opt_text(entry, "state") == Some("connected")
                && let Some(id) = opt_text(entry, "id")
            {
                ids.push(Value::String(id.to_string()));
            }
        }
    }
    value_result(Value::Array(ids))
}

fn set_pool_left_out(input: &Map<String, Value>) -> Result<Value, String> {
    let known: Vec<String> = string_list(input, "known");
    let left_out: Vec<Value> = string_list(input, "leftOut")
        .into_iter()
        .filter(|id| known.contains(id))
        .map(Value::String)
        .collect();
    value_result(Value::Array(left_out))
}

fn connect_precheck(input: &Map<String, Value>) -> Result<Value, String> {
    let error = if !flag(input, "supported") {
        Some("error.provider.accountsUnsupported")
    } else if flag(input, "keySupport") {
        Some("error.provider.accountNeedsKey")
    } else if !flag(input, "hasCli") {
        Some("error.provider.accountNeedsConnection")
    } else if flag(input, "code") && !flag(input, "hasCodeSignIn") {
        Some("error.provider.noCodeSignIn")
    } else if flag(input, "code")
        && flag(input, "codeFlowPaste")
        && !flag(input, "codePiped")
        && !flag(input, "pasteSupported")
    {
        Some("error.provider.codeLoginUnsupported")
    } else {
        None
    };
    value_result(match error {
        Some(text) => Value::String(text.to_string()),
        None => Value::Null,
    })
}

fn connect_key_precheck(input: &Map<String, Value>) -> Result<Value, String> {
    let error =
        if !flag(input, "keySupport") && !flag(input, "keySignIn") && !flag(input, "keyAccount") {
            Some("error.provider.accountsUnsupported")
        } else if !flag(input, "hasCli") {
            Some("error.provider.accountNeedsConnection")
        } else {
            None
        };
    value_result(match error {
        Some(text) => Value::String(text.to_string()),
        None => Value::Null,
    })
}

fn rename_precheck(input: &Map<String, Value>) -> Result<Value, String> {
    let error = if !flag(input, "supported") {
        Some("error.provider.accountsUnsupported")
    } else if !flag(input, "isDefault") && !flag(input, "accountExists") {
        Some("error.provider.accountNotFound")
    } else {
        None
    };
    value_result(match error {
        Some(text) => Value::String(text.to_string()),
        None => Value::Null,
    })
}

fn set_pool_precheck(input: &Map<String, Value>) -> Result<Value, String> {
    let error = if flag(input, "acp") || !flag(input, "supported") {
        Some("error.provider.accountsUnsupported")
    } else if flag(input, "enabled") && !flag(input, "pools") {
        Some("error.provider.accountPoolUnsupported")
    } else {
        None
    };
    value_result(match error {
        Some(text) => Value::String(text.to_string()),
        None => Value::Null,
    })
}

fn live_voice_precheck(input: &Map<String, Value>) -> Result<Value, String> {
    let error = if !flag(input, "supported") {
        Some("error.provider.accountsUnsupported")
    } else if !flag(input, "isNull") && !flag(input, "isDefault") && !flag(input, "storedExists") {
        Some("error.provider.accountNotFound")
    } else if flag(input, "storedUsesKey") {
        Some("error.provider.accountUsesKey")
    } else {
        None
    };
    value_result(match error {
        Some(text) => Value::String(text.to_string()),
        None => Value::Null,
    })
}

fn remove_precheck(input: &Map<String, Value>) -> Result<Value, String> {
    let error = if flag(input, "isDefault") {
        Some("error.provider.accountDefault")
    } else if !flag(input, "accountExists") {
        Some("error.provider.accountNotFound")
    } else {
        None
    };
    value_result(match error {
        Some(text) => Value::String(text.to_string()),
        None => Value::Null,
    })
}

fn reset_usage_precheck(input: &Map<String, Value>) -> Result<Value, String> {
    let allowed = flag(input, "accountExists") && flag(input, "connected") && flag(input, "hasCli");
    value_result(Value::Bool(allowed))
}

fn mcp_challenge_header(input: &Map<String, Value>) -> Result<Value, String> {
    let header = opt_text(input, "header").unwrap_or("");
    let status = input.get("status").and_then(Value::as_i64).unwrap_or(0);
    let lower = header.to_lowercase();
    let bearer_re = Regex::new(r"(?:^|,)\s*bearer\b").unwrap();
    let metadata_re = Regex::new(r"\bresource_metadata\s*=").unwrap();
    let bearer = bearer_re.is_match(&lower);
    let resource_metadata = metadata_re.is_match(&lower);
    let mut scope: Option<String> = None;
    let mut insufficient_scope = false;
    if status == 403 && bearer {
        let chars: Vec<char> = header.chars().collect();
        let is_space = |ch: char| matches!(ch, ' ' | '\t' | '\n' | '\u{000B}' | '\u{000C}' | '\r');
        let is_word = |ch: char| ch.is_ascii_alphanumeric() || ch == '_';
        let lower_chars: Vec<char> = chars
            .iter()
            .map(|ch| ch.to_lowercase().next().unwrap_or(*ch))
            .collect();
        let mut has_scope_error = false;
        let mut from = 0usize;
        while from + 5 <= lower_chars.len() {
            if lower_chars[from..from + 5]
                .iter()
                .copied()
                .eq("error".chars())
            {
                let boundary_before = from == 0 || !is_word(chars[from - 1]);
                let mut index = from + 5;
                while index < chars.len() && is_space(chars[index]) {
                    index += 1;
                }
                if boundary_before && chars.get(index) == Some(&'=') {
                    index += 1;
                    while index < chars.len() && is_space(chars[index]) {
                        index += 1;
                    }
                    if chars.get(index) == Some(&'"') {
                        index += 1;
                    }
                    let literal: Vec<char> = "insufficient_scope".chars().collect();
                    if index + literal.len() <= lower_chars.len()
                        && lower_chars[index..index + literal.len()] == literal
                        && (index + literal.len() >= chars.len()
                            || !is_word(chars[index + literal.len()]))
                    {
                        has_scope_error = true;
                        break;
                    }
                }
            }
            from += 1;
        }
        if has_scope_error {
            insufficient_scope = true;
            let mut from = 0usize;
            while from + 5 <= lower_chars.len() {
                if lower_chars[from..from + 5]
                    .iter()
                    .copied()
                    .eq("scope".chars())
                {
                    let boundary_before =
                        from == 0 || is_space(chars[from - 1]) || chars[from - 1] == ',';
                    if boundary_before {
                        let mut index = from + 5;
                        while index < chars.len() && is_space(chars[index]) {
                            index += 1;
                        }
                        if chars.get(index) == Some(&'=') {
                            index += 1;
                            while index < chars.len() && is_space(chars[index]) {
                                index += 1;
                            }
                            if chars.get(index) == Some(&'"') {
                                let start = index + 1;
                                let mut end = start;
                                while end < chars.len() && chars[end] != '"' && end - start < 512 {
                                    end += 1;
                                }
                                if chars.get(end) == Some(&'"') {
                                    scope = Some(chars[start..end].iter().collect());
                                    break;
                                }
                            } else {
                                let start = index;
                                let mut end = start;
                                while end < chars.len()
                                    && !is_space(chars[end])
                                    && chars[end] != ','
                                    && chars[end] != '"'
                                {
                                    end += 1;
                                }
                                let length = end - start;
                                if (1..=512).contains(&length)
                                    && (end >= chars.len()
                                        || is_space(chars[end])
                                        || chars[end] == ',')
                                {
                                    scope = Some(chars[start..end].iter().collect());
                                    break;
                                }
                            }
                        }
                    }
                }
                from += 1;
            }
            scope = scope
                .map(|text| text.trim().to_string())
                .filter(|text| !text.is_empty());
        }
    }
    value_result(json!({
        "bearer": bearer,
        "insufficientScope": insufficient_scope,
        "scope": scope,
        "resourceMetadata": resource_metadata,
    }))
}

fn mcp_connection_failure_text(input: &Map<String, Value>) -> Result<Value, String> {
    let chain = input
        .get("chain")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for entry in &chain {
        let Some(record) = entry.as_object() else {
            continue;
        };
        let code = opt_text(record, "code").unwrap_or("");
        if flag(record, "loopbackRefused") {
            return value_result(Value::String(format!(
                "LOCALOFF:{}",
                opt_text(record, "origin").unwrap_or("")
            )));
        }
        if code == "EACCES" || code == "EPERM" {
            return value_result(Value::String("__BLOCKED__".to_string()));
        }
        if !code.is_empty() && flag(record, "untrusted") {
            return value_result(Value::String("__CERT__".to_string()));
        }
        if flag(record, "protocolMismatch") {
            return value_result(Value::String("__INCOMPATIBLE__".to_string()));
        }
    }
    value_result(Value::Null)
}

fn mcp_error_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let flag = |key: &str| flag(input, key);
    let text_of = |key: &str| opt_text(input, key).unwrap_or("").to_string();
    if flag("isTimeout") {
        return value_result(json!({
            "key": "timeout",
            "seconds": input.get("timeoutSeconds").and_then(Value::as_i64).unwrap_or(0),
        }));
    }
    if flag("isUnauthorized") {
        return value_result(json!({ "key": "signIn" }));
    }
    if flag("isExit") && flag("downloadFailed") {
        return value_result(json!({ "key": "downloadFailed" }));
    }
    if flag("isExit") {
        return value_result(json!({
            "key": "exitedWithOutput",
            "detail": text_of("exitOutput"),
        }));
    }
    let transport = text_of("transport");
    if transport == "stdio" && flag("connectionClosed") {
        return value_result(json!({ "key": "exited" }));
    }
    if transport == "http"
        && let Some(described) = opt_text(input, "described")
    {
        return value_result(json!({ "key": "described", "text": described }));
    }
    if flag("githubUnreachable") {
        return value_result(json!({ "key": "github" }));
    }
    if let Some(status) = input.get("httpStatus").and_then(Value::as_i64) {
        return value_result(json!({ "key": "httpStatus", "status": status }));
    }
    if transport == "http" && flag("isNetworkFailure") {
        return value_result(json!({ "key": "networkUnreachable" }));
    }
    if transport == "http" && flag("isInitializeUnreadable") {
        return value_result(json!({
            "key": if flag("hasCredential") { "keyNotAccepted" } else { "incompatible" },
        }));
    }
    let message = text_of("message");
    if message.contains("ENOENT") {
        return value_result(json!({
            "key": "commandNotFound",
            "command": text_of("command"),
        }));
    }
    value_result(json!({
        "key": "fallback",
        "text": text_of("redactedMessage"),
    }))
}

fn resolver_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let mode = input.get("mode").and_then(Value::as_i64).unwrap_or(0);
    let configured = opt_text(input, "configuredPath")
        .map(str::to_string)
        .filter(|value| !value.is_empty());
    let system_candidates = input.get("systemCandidates").and_then(Value::as_array);
    let bundled_executable = opt_text(input, "bundledExecutable")
        .map(str::to_string)
        .filter(|value| !value.is_empty());
    if mode == 3 {
        let mut override_list: Vec<String> = match system_candidates {
            Some(items) => items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect(),
            None => configured.clone().into_iter().collect(),
        };
        let override_count = override_list.len();
        let candidates: Vec<Value> = if override_count > 0 {
            override_list
                .drain(..)
                .map(|executable| json!({ "executable": executable, "source": "system" }))
                .collect()
        } else if let Some(executable) = bundled_executable {
            vec![json!({ "executable": executable, "source": "managed" })]
        } else {
            Vec::new()
        };
        return value_result(json!({
            "k": "d",
            "c": candidates,
            "n": override_count,
        }));
    }
    let bundled = if mode == 0 {
        if flag(input, "bundledProvided") {
            input
                .get("bundledExecutable")
                .cloned()
                .unwrap_or(Value::Null)
        } else {
            input.get("bundledComputed").cloned().unwrap_or(Value::Null)
        }
    } else if mode == 2 {
        Value::Null
    } else {
        input
            .get("bundledExecutable")
            .cloned()
            .unwrap_or(Value::Null)
    };
    let configured_for_codex =
        if opt_text(input, "provider") == Some("codex") && system_candidates.is_none() {
            configured.map_or(Value::Null, Value::String)
        } else {
            Value::Null
        };
    value_result(json!({
        "k": "c",
        "b": bundled,
        "p": configured_for_codex,
    }))
}

fn mcp_http_status_message(input: &Map<String, Value>) -> Result<Value, String> {
    let status = input.get("status").and_then(Value::as_i64).unwrap_or(0);
    if status == 401 || status == 403 {
        return value_result(Value::String(
            opt_text(input, "credentialsText").unwrap_or("").to_string(),
        ));
    }
    if status == 404 || status == 410 {
        return value_result(Value::String(
            opt_text(input, "urlText").unwrap_or("").to_string(),
        ));
    }
    if status >= 500 && opt_text(input, "host").is_some_and(|host| !host.is_empty()) {
        return value_result(Value::String(
            opt_text(input, "temporaryText").unwrap_or("").to_string(),
        ));
    }
    value_result(Value::String(format!("The server answered {}.", status)))
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let raw_op = text_field(input, "op")?;
    let op = raw_op.strip_prefix("providerCliLogic.").unwrap_or(raw_op);
    match op {
        "driverSpecs" => value_result(provider_driver_specs(input)),
        "claudeSignInFailure" => claude_sign_in_failure(input),
        "isKeyAccountSupport" => is_key_account_support(input),
        "opencodeEnv" => opencode_env(input),
        "joinPath" => join_path_op(input),
        "keyEnvironment" => key_environment(input),
        "antigravityUsesSavedKey" => antigravity_uses_saved_key(input),
        "settingsUnreadable" => settings_unreadable(input),
        "antigravityTemp" => antigravity_temp(input),
        "savedKeyAllowed" => saved_key_allowed(input),
        "requireHermesProvider" => require_hermes_provider(input),
        "kimiLoginEnv" => kimi_login_env(input),
        "kimiProcessEnv" => kimi_process_env(input),
        "codexVariableOverrides" => codex_variable_overrides(input),
        "accountEnvironmentMerge" => account_environment_merge(input),
        "claudeAgentEnvironment" => claude_agent_environment(input),
        "claudeProviderVariables" => claude_provider_variables(input),
        "claudeFallbackApiKey" => claude_fallback_api_key(input),
        "claudeSetupDirectory" => claude_setup_directory(input),
        "steeringFields" => steering_fields(input),
        "piCacheEnvironment" => pi_cache_environment(input),
        "isLocalModelServer" => is_local_model_server(input),
        "opencodeLocalModelFallback" => opencode_local_model_fallback(input),
        "opencodeSavedKey" => opencode_saved_key(input),
        "customAgentEnv" => custom_agent_env(input),
        "customAgentExtraEnv" => custom_agent_extra_env(input),
        "codexLoginTypeValid" => codex_login_type_valid(input),
        "authState" => auth_state(input),
        "accountStateOf" => account_state_of(input),
        "ownApiKeyNotice" => own_api_key_notice(input),
        "setRemoving" => set_removing(input),
        "poolDecision" => pool_decision(input),
        "liveVoiceAccount" => live_voice_account(input),
        "accountRows" => account_rows(input),
        "accountEnvironment" => account_environment(input),
        "accountUsageResets" => account_usage_resets(input),
        "accountStoreReading" => account_store_reading(input),
        "accountLoginTaken" => account_login_taken(input),
        "accountSetStatePatch" => account_set_state_patch(input),
        "accountCodeStart" => account_code_start(input),
        "accountCodeSignInStatus" => account_code_sign_in_status(input),
        "defaultUsageModel" => default_usage_model(input),
        "removalKey" => removal_key(input),
        "planAccounts" => plan_accounts(input),
        "setPoolLeftOut" => set_pool_left_out(input),
        "connectPrecheck" => connect_precheck(input),
        "connectKeyPrecheck" => connect_key_precheck(input),
        "renamePrecheck" => rename_precheck(input),
        "setPoolPrecheck" => set_pool_precheck(input),
        "liveVoicePrecheck" => live_voice_precheck(input),
        "removePrecheck" => remove_precheck(input),
        "resetUsagePrecheck" => reset_usage_precheck(input),
        "mcpChallengeHeader" => mcp_challenge_header(input),
        "mcpConnectionFailureText" => mcp_connection_failure_text(input),
        "mcpErrorPlan" => mcp_error_plan(input),
        "mcpHttpStatusMessage" => mcp_http_status_message(input),
        "resolverPlan" => resolver_plan(input),
        _ => Err(invalid()),
    }
}
