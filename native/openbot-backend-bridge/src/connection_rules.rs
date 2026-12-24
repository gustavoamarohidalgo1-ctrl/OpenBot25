#[path = "connection_rules/browser_shortcut.rs"]
mod browser_shortcut;
#[path = "connection_rules/kimi_sign_in.rs"]
mod kimi_sign_in;
#[path = "connection_rules/mcp_probe.rs"]
mod mcp_probe;
#[path = "connection_rules/provider_folders.rs"]
mod provider_folders;

use crate::js_text::{input_fields, reply};
use serde_json::Value;

pub fn run(request: Value) -> Result<Value, String> {
    let input = input_fields(&request)?;
    let answer = match request.get("op").and_then(Value::as_str).unwrap_or("") {
        "connectionRules.clineStateFolders" => provider_folders::cline_state_folders(input),
        "connectionRules.providerHome" => provider_folders::provider_home(input),
        "connectionRules.refusalLookup" => mcp_probe::refusal_lookup(input),
        "connectionRules.failedProbeStep" => mcp_probe::failed_probe_step(input),
        "connectionRules.signInMetadataVerdict" => mcp_probe::sign_in_metadata_verdict(input),
        "connectionRules.kimiSignInSource" => kimi_sign_in::sign_in_source(input),
        "connectionRules.shortcutEvents" => browser_shortcut::shortcut_events(input),
        _ => Err("unknownOperation".to_string()),
    }?;
    Ok(reply(answer))
}
