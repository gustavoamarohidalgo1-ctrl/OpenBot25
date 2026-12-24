#[path = "messaging_rules/agent_chat.rs"]
mod agent_chat;
#[path = "messaging_rules/links.rs"]
mod links;
#[path = "messaging_rules/request_layout.rs"]
mod request_layout;
#[path = "messaging_rules/storage.rs"]
mod storage;

use crate::js_text::{input_fields, reply};
use serde_json::Value;

pub fn run(request: Value) -> Result<Value, String> {
    let input = input_fields(&request)?;
    let value = match request.get("op").and_then(Value::as_str).unwrap_or("") {
        "messagingRules.requestLayout" => request_layout::request_layout(input)?,
        "messagingRules.agentStatusText" => agent_chat::status_text(input)?,
        "messagingRules.agentInbound" => agent_chat::inbound(input)?,
        "messagingRules.agentPollFailure" => agent_chat::poll_failure(input)?,
        "messagingRules.agentApiFailure" => agent_chat::api_failure(input)?,
        "messagingRules.linkStep" => links::link_step(input)?,
        "messagingRules.pairingCode" => links::pairing_code(input)?,
        "messagingRules.ingressConnection" => links::ingress_connection(input)?,
        "messagingRules.reconnectRoute" => links::reconnect_route(input)?,
        "messagingRules.directMessageProblem" => storage::direct_message_problem(input)?,
        "messagingRules.directPageInfo" => storage::direct_page_info(input)?,
        "messagingRules.historyQuery" => storage::history_query(input)?,
        "messagingRules.trimCount" => storage::trim_count(input)?,
        "messagingRules.savedFiles" => storage::saved_files(input)?,
        _ => return Err("unknownOperation".to_string()),
    };
    Ok(reply(value))
}
