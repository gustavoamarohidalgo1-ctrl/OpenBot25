use indexmap::{IndexMap, IndexSet};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

struct ToolRouterState {
    tool_failures: IndexMap<String, Vec<Value>>,
    feedback_searched: IndexSet<String>,
    routine_run_turns: IndexMap<String, Value>,
    browser_schemas_given: HashSet<String>,
}

impl ToolRouterState {
    fn new() -> Self {
        Self {
            tool_failures: IndexMap::new(),
            feedback_searched: IndexSet::new(),
            routine_run_turns: IndexMap::new(),
            browser_schemas_given: HashSet::new(),
        }
    }
}

static INSTANCES: LazyLock<Mutex<HashMap<u64, ToolRouterState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, ToolRouterState>>, String> {
    INSTANCES.lock().map_err(|_| "internal".to_string())
}

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn object(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
}

fn text_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    input.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn u64_field(input: &Map<String, Value>, key: &str) -> Result<u64, String> {
    input.get(key).and_then(Value::as_u64).ok_or_else(invalid)
}

fn usize_field(input: &Map<String, Value>, key: &str) -> Result<usize, String> {
    Ok(u64_field(input, key)? as usize)
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    if op == "toolRouterState.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, ToolRouterState::new());
        return value_result(json!({ "instance": instance }));
    }
    if op == "toolRouterState.drop" {
        let instance = u64_field(input, "instance")?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }

    let instance = u64_field(input, "instance")?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;

    let value = match op {
        "toolRouterState.failureRecord" => {
            let thread_id = text_field(input, "threadId")?.to_string();
            let tool = text_field(input, "tool")?;
            let text = text_field(input, "text")?;
            let at = input.get("at").and_then(Value::as_f64).ok_or_else(invalid)?;
            let max_per_thread = usize_field(input, "maxPerThread")?;
            let max_threads = usize_field(input, "maxThreads")?;
            if !text.trim().is_empty() {
                let mut entries = state.tool_failures.shift_remove(&thread_id).unwrap_or_default();
                entries.push(json!({ "at": at, "text": format!("openbot.{tool}: {text}") }));
                if entries.len() > max_per_thread {
                    let drop_count = entries.len() - max_per_thread;
                    entries.drain(0..drop_count);
                }
                state.tool_failures.insert(thread_id, entries);
                while state.tool_failures.len() > max_threads {
                    state.tool_failures.shift_remove_index(0);
                }
            }
            Value::Null
        }
        "toolRouterState.failuresSince" => {
            let thread_id = text_field(input, "threadId")?;
            let since = input.get("since").and_then(Value::as_f64).ok_or_else(invalid)?;
            let matched: Vec<Value> = state
                .tool_failures
                .get(thread_id)
                .map(|entries| {
                    entries
                        .iter()
                        .filter(|entry| entry.get("at").and_then(Value::as_f64).is_some_and(|at| at >= since))
                        .cloned()
                        .collect()
                })
                .unwrap_or_default();
            Value::Array(matched)
        }
        "toolRouterState.feedbackSearchedHas" => {
            let key = text_field(input, "key")?;
            Value::Bool(state.feedback_searched.contains(key))
        }
        "toolRouterState.feedbackSearchedAdd" => {
            let key = text_field(input, "key")?.to_string();
            let max_keys = usize_field(input, "maxKeys")?;
            state.feedback_searched.insert(key);
            while state.feedback_searched.len() > max_keys {
                state.feedback_searched.shift_remove_index(0);
            }
            Value::Null
        }
        "toolRouterState.routineRunGet" => {
            let turn_id = text_field(input, "turnId")?;
            state.routine_run_turns.get(turn_id).cloned().unwrap_or(Value::Null)
        }
        "toolRouterState.routineRunHas" => {
            let turn_id = text_field(input, "turnId")?;
            Value::Bool(state.routine_run_turns.contains_key(turn_id))
        }
        "toolRouterState.routineRunSet" => {
            let turn_id = text_field(input, "turnId")?.to_string();
            let run_state = input.get("state").cloned().ok_or_else(invalid)?;
            let max_turns = usize_field(input, "maxTurns")?;
            state.routine_run_turns.shift_remove(&turn_id);
            state.routine_run_turns.insert(turn_id, run_state);
            while state.routine_run_turns.len() > max_turns {
                state.routine_run_turns.shift_remove_index(0);
            }
            Value::Null
        }
        "toolRouterState.browserSchemasHas" => {
            let thread_id = text_field(input, "threadId")?;
            Value::Bool(state.browser_schemas_given.contains(thread_id))
        }
        "toolRouterState.browserSchemasAdd" => {
            let thread_id = text_field(input, "threadId")?.to_string();
            Value::Bool(state.browser_schemas_given.insert(thread_id))
        }
        _ => return Err(invalid()),
    };

    value_result(value)
}
