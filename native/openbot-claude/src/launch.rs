use crate::cli_flow;
use crate::logic::{pure, unavailable};
use crate::process::Launch;
use crate::wire::{Failure, flag, record, strings, text};
use serde_json::{Map, Value, json};
use std::path::Path;

const AGENT_SDK_VERSION: &str = "0.3.309";
const PLATFORM: &str = if cfg!(windows) { "win32" } else { "other" };

pub struct SdkServers {
    pub names: Vec<&'static str>,
}

fn setting_argument(options: &Map<String, Value>) -> Option<String> {
    let settings = options.get("settings");
    let sandbox = options.get("sandbox").filter(|value| !value.is_null());
    match (settings, sandbox) {
        (Some(Value::String(file)), _) => Some(file.clone()),
        (Some(Value::Object(values)), Some(sandbox)) => {
            let mut merged = values.clone();
            merged.insert("sandbox".to_string(), sandbox.clone());
            Some(Value::Object(merged).to_string())
        }
        (Some(Value::Object(values)), None) => Some(Value::Object(values.clone()).to_string()),
        (_, Some(sandbox)) => Some(json!({ "sandbox": sandbox }).to_string()),
        _ => None,
    }
}

fn arguments(
    options: &Map<String, Value>,
    servers: &Map<String, Value>,
    sdk: &SdkServers,
) -> Vec<String> {
    let option = |name: &str| options.get(name).and_then(Value::as_str);
    let set = |name: &str| options.get(name) == Some(&Value::Bool(true));
    let mut args: Vec<String> = [
        "--output-format",
        "stream-json",
        "--verbose",
        "--input-format",
        "stream-json",
    ]
    .map(str::to_string)
    .to_vec();
    let mut pair = |name: &str, value: &str| args.push(format!("--{name}={value}"));
    for (field, name) in [("effort", "effort"), ("model", "model")] {
        if let Some(value) = option(field) {
            pair(name, value);
        }
    }
    if let Some(schema) = options
        .get("outputFormat")
        .and_then(|format| format.get("schema"))
    {
        pair("json-schema", &schema.to_string());
    }
    if let Some(prompt) = option("systemPrompt") {
        pair("system-prompt", prompt);
    }
    if set("canUseTool") {
        pair("permission-prompt-tool", "stdio");
    }
    for (field, name) in [
        ("resume", "resume"),
        ("sessionId", "session-id"),
        ("resumeSessionAt", "resume-session-at"),
        ("resumeDropsTurn", "resume-drops-turn"),
        ("permissionMode", "permission-mode"),
    ] {
        if let Some(value) = option(field) {
            pair(name, value);
        }
    }
    let disallowed = strings(options.get("disallowedTools"));
    if !disallowed.is_empty() {
        pair("disallowedTools", &disallowed.join(","));
    }
    if let Some(tools) = options.get("tools") {
        pair("tools", &strings(Some(tools)).join(","));
    }
    pair(
        "setting-sources",
        &strings(options.get("settingSources")).join(","),
    );
    if let Some(settings) = setting_argument(options) {
        pair("settings", &settings);
    }
    if let Some(managed) = options.get("managedSettings") {
        pair("managed-settings", &managed.to_string());
    }
    for directory in strings(options.get("additionalDirectories")) {
        pair("add-dir", &directory);
    }
    for plugin in options
        .get("plugins")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if let Some(path) = text(plugin, "path") {
            pair("plugin-dir", path);
        }
    }
    let mut configured = servers.clone();
    for name in &sdk.names {
        configured.insert((*name).to_string(), json!({ "type": "sdk", "name": name }));
    }
    if !configured.is_empty() {
        pair(
            "mcp-config",
            &json!({ "mcpServers": configured }).to_string(),
        );
    }
    for (name, value) in record(options.get("extraArgs")) {
        if let Some(value) = value.as_str() {
            pair(&name, value);
        }
    }
    for (field, name) in [
        ("strictMcpConfig", "--strict-mcp-config"),
        ("includePartialMessages", "--include-partial-messages"),
    ] {
        if set(field) {
            args.push(name.to_string());
        }
    }
    if options.get("persistSession") == Some(&Value::Bool(false)) {
        args.push("--no-session-persistence".to_string());
    }
    args
}

fn environment(options: &Map<String, Value>) -> Vec<(String, String)> {
    let mut environment = record(options.get("env"));
    environment.shift_remove("NODE_OPTIONS");
    environment
        .entry("CLAUDE_CODE_ENTRYPOINT")
        .or_insert_with(|| json!("sdk-ts"));
    environment.insert(
        "CLAUDE_AGENT_SDK_VERSION".to_string(),
        json!(AGENT_SDK_VERSION),
    );
    environment
        .into_iter()
        .filter_map(|(name, value)| Some((name, value.as_str()?.to_string())))
        .collect()
}

pub fn spawn_target(
    executable: &str,
    args: &[String],
    environment: &[(String, String)],
) -> Result<(String, Vec<String>, bool), Failure> {
    let comspec = environment
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("comspec"))
        .map(|(_, value)| value.as_str());
    let reply = cli_flow::run(json!({
        "op": "cliFlow.spawnTarget",
        "executable": executable,
        "argv": args,
        "platform": PLATFORM,
        "comspec": comspec,
    }))
    .map_err(|_| unavailable())?;
    let target = &reply["value"];
    Ok((
        text(target, "command").ok_or_else(unavailable)?.to_string(),
        strings(target.get("args")),
        flag(target, "windowsVerbatimArguments"),
    ))
}

fn npm_target(executable: &str) -> Option<String> {
    let (_, _, verbatim) = spawn_target(executable, &[], &[]).ok()?;
    if !verbatim {
        return None;
    }
    let wrapper = std::fs::read_to_string(executable).ok()?;
    let target = pure("npmWrapperTarget", json!({ "text": wrapper })).ok()?;
    let target = target
        .as_str()?
        .trim_start_matches("%dp0%\\")
        .trim_start_matches("%DP0%\\");
    let path = Path::new(executable).parent()?.join(target);
    path.exists().then(|| path.to_string_lossy().into_owned())
}

pub fn launch(
    executable: &str,
    options: &Map<String, Value>,
    servers: &Map<String, Value>,
    sdk: &SdkServers,
) -> Result<Launch, Failure> {
    let args = arguments(options, servers, sdk);
    let env = environment(options);
    let program = npm_target(executable).unwrap_or_else(|| executable.to_string());
    let is_script = [".js", ".mjs", ".cjs", ".ts", ".tsx", ".jsx"]
        .iter()
        .any(|extension| program.ends_with(extension));
    let (command, args, verbatim) = if is_script {
        let mut script = vec![program];
        script.extend(args);
        ("node".to_string(), script, false)
    } else {
        spawn_target(&program, &args, &env)?
    };
    Ok(Launch {
        command,
        args,
        verbatim,
        cwd: options
            .get("cwd")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        env,
    })
}

pub fn initialize(options: &Map<String, Value>, hooks: Option<&Value>, sdk: &SdkServers) -> Value {
    let mut request = Map::new();
    request.insert("subtype".to_string(), json!("initialize"));
    if let Some(hooks) = hooks.filter(|value| value.is_object()) {
        request.insert("hooks".to_string(), hooks.clone());
    }
    if !sdk.names.is_empty() {
        request.insert("sdkMcpServers".to_string(), json!(sdk.names));
    }
    if let Some(schema) = options
        .get("outputFormat")
        .and_then(|format| format.get("schema"))
    {
        request.insert("jsonSchema".to_string(), schema.clone());
    }
    if let Some(append) = options
        .get("systemPrompt")
        .and_then(|prompt| prompt.get("append"))
    {
        request.insert("appendSystemPrompt".to_string(), append.clone());
    }
    if let Some(title) = options.get("title") {
        request.insert("title".to_string(), title.clone());
    }
    Value::Object(request)
}
