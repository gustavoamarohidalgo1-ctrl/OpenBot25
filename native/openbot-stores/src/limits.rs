use serde_json::{Value, json};

pub const AGENT_NAME: usize = 80;
pub const AGENT_TITLE: usize = 120;
pub const AGENT_DESCRIPTION: usize = 2000;
pub const AGENT_TASKS: i64 = 50;
pub const HOST_AGENTS: usize = 500;
pub const AGENT_WAITS: i64 = 20;
pub const AGENT_MEMORIES: i64 = 256;
pub const CHANNEL_MEMORIES: i64 = 32;
pub const MESSAGING_MEMORIES: i64 = 32;
pub const MEMORY_TEXT: usize = 500;
pub const MEMORY_CONTEXT_BYTES: usize = 8192;
pub const AGENT_ROUTINES: i64 = 64;
pub const ROUTINE_NAME: usize = 80;
pub const ROUTINE_INSTRUCTION: usize = 100_000;
pub const ROUTINE_RUNS_PAGE: f64 = 100.0;
pub const ROUTINE_FLOW_LINKS: usize = 50;
pub const MESSAGE_TEXT: usize = 100_000;

pub fn all() -> Value {
    json!({
        "agentName": AGENT_NAME,
        "agentTitle": AGENT_TITLE,
        "agentDescription": AGENT_DESCRIPTION,
        "hostAgents": HOST_AGENTS,
        "agentTasks": AGENT_TASKS,
        "agentWaits": AGENT_WAITS,
        "agentMemories": AGENT_MEMORIES,
        "channelMemories": CHANNEL_MEMORIES,
        "messagingMemories": MESSAGING_MEMORIES,
        "memoryText": MEMORY_TEXT,
        "memoryContextBytes": MEMORY_CONTEXT_BYTES,
        "agentRoutines": AGENT_ROUTINES,
        "routineName": ROUTINE_NAME,
        "routineInstruction": ROUTINE_INSTRUCTION,
        "routineRunsPage": ROUTINE_RUNS_PAGE,
        "routineFlowLinks": ROUTINE_FLOW_LINKS,
        "messageText": MESSAGE_TEXT,
    })
}
