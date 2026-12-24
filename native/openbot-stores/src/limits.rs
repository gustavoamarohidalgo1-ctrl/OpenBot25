use serde_json::{Value, json};

pub const AGENT_WAITS: i64 = 20;

pub fn all() -> Value {
    json!({ "agentWaits": AGENT_WAITS })
}
