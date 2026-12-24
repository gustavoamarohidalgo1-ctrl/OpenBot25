use serde_json::{Value, json};

pub const AGENT_WAITS: i64 = 20;
pub const AGENT_MEMORIES: i64 = 256;
pub const CHANNEL_MEMORIES: i64 = 32;
pub const MESSAGING_MEMORIES: i64 = 32;
pub const MEMORY_TEXT: usize = 500;
pub const MEMORY_CONTEXT_BYTES: usize = 8192;

pub fn all() -> Value {
    json!({
        "agentWaits": AGENT_WAITS,
        "agentMemories": AGENT_MEMORIES,
        "channelMemories": CHANNEL_MEMORIES,
        "messagingMemories": MESSAGING_MEMORIES,
        "memoryText": MEMORY_TEXT,
        "memoryContextBytes": MEMORY_CONTEXT_BYTES,
    })
}
