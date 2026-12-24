use indexmap::{IndexMap, IndexSet};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

static INSTANCES: LazyLock<Mutex<HashMap<u64, ChangesState>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, ChangesState>>, String> {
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

fn optional_text(input: &Map<String, Value>, key: &str) -> Result<Option<String>, String> {
    match input.get(key) {
        Some(Value::Null) | None => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        _ => Err(invalid()),
    }
}

struct BaselineState {
    text: Option<String>,
    turns: IndexSet<String>,
    saves: i64,
    before_writes: Vec<String>,
    agent_texts: IndexSet<String>,
}

impl BaselineState {
    fn new(turn_id: &str) -> Self {
        let mut turns = IndexSet::new();
        turns.insert(turn_id.to_string());
        Self {
            text: None,
            turns,
            saves: 0,
            before_writes: Vec::new(),
            agent_texts: IndexSet::new(),
        }
    }

    fn snapshot(&self) -> Value {
        json!({
            "text": self.text,
            "turns": self.turns.iter().cloned().collect::<Vec<_>>(),
            "saves": self.saves,
            "beforeWrites": self.before_writes,
            "agentTexts": self.agent_texts.iter().cloned().collect::<Vec<_>>(),
        })
    }
}

struct ChangesState {
    agents: IndexMap<String, BaselineState>,
    saving: IndexMap<String, String>,
}

impl ChangesState {
    fn new() -> Self {
        Self {
            agents: IndexMap::new(),
            saving: IndexMap::new(),
        }
    }
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    if op == "instructionsChanges.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, ChangesState::new());
        return value_result(json!({ "instance": instance }));
    }
    if op == "instructionsChanges.drop" {
        let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }
    let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    let value = match op {
        "instructionsChanges.startTurnBegin" => {
            let agent_id = text_field(input, "agentId")?.to_string();
            let turn_id = text_field(input, "turnId")?;
            if let Some(baseline) = state.agents.get_mut(&agent_id) {
                baseline.turns.insert(turn_id.to_string());
                Value::Bool(false)
            } else {
                state
                    .agents
                    .insert(agent_id, BaselineState::new(turn_id));
                Value::Bool(true)
            }
        }
        "instructionsChanges.setBaselineTextIfNull" => {
            let agent_id = text_field(input, "agentId")?;
            let text = optional_text(input, "text")?;
            if let Some(baseline) = state.agents.get_mut(agent_id)
                && baseline.text.is_none()
            {
                baseline.text = text;
            }
            Value::Null
        }
        "instructionsChanges.hasBaseline" => Value::Bool(
            state.agents.contains_key(text_field(input, "agentId")?),
        ),
        "instructionsChanges.pushBeforeWrite" => {
            let agent_id = text_field(input, "agentId")?;
            let text = text_field(input, "text")?.to_string();
            if let Some(baseline) = state.agents.get_mut(agent_id) {
                baseline.before_writes.push(text);
            }
            Value::Null
        }
        "instructionsChanges.addAgentText" => {
            let agent_id = text_field(input, "agentId")?;
            let text = text_field(input, "text")?.to_string();
            if let Some(baseline) = state.agents.get_mut(agent_id) {
                baseline.agent_texts.insert(text);
            }
            Value::Null
        }
        "instructionsChanges.finishTurnPrepare" => {
            let agent_id = text_field(input, "agentId")?;
            let turn_id = text_field(input, "turnId")?;
            state
                .agents
                .get(agent_id)
                .filter(|baseline| baseline.turns.contains(turn_id))
                .map_or(Value::Null, |baseline| Value::from(baseline.saves))
        }
        "instructionsChanges.finishTurnCommit" => {
            let agent_id = text_field(input, "agentId")?;
            let turn_id = text_field(input, "turnId")?;
            let saves = input.get("saves").and_then(Value::as_i64).ok_or_else(invalid)?;
            let after = optional_text(input, "after")?;
            let Some(mut baseline) = state.agents.shift_remove(agent_id) else {
                return value_result(Value::Null);
            };
            baseline.turns.shift_remove(turn_id);
            let keep = !baseline.turns.is_empty();
            let outside_edit = baseline
                .before_writes
                .iter()
                .rev()
                .find(|text| !baseline.agent_texts.contains(*text))
                .cloned();
            baseline.before_writes.clear();
            baseline.agent_texts.clear();
            let result = if baseline.saves != saves {
                Value::Null
            } else if let Some(after_text) = after {
                if Some(after_text.as_str()) == state.saving.get(agent_id).map(String::as_str) {
                    baseline.text = Some(after_text);
                    Value::Null
                } else {
                    let before = outside_edit.or(baseline.text.clone());
                    let change = if before.is_none() || before.as_deref() == Some(after_text.as_str()) {
                        Value::Null
                    } else {
                        json!({ "before": before.unwrap_or_default(), "after": after_text })
                    };
                    baseline.text = Some(after_text);
                    change
                }
            } else {
                Value::Null
            };
            if keep {
                state.agents.insert(agent_id.to_string(), baseline);
            }
            result
        }
        "instructionsChanges.dropTurn" => {
            let agent_id = text_field(input, "agentId")?;
            let turn_id = text_field(input, "turnId")?;
            let remove_agent = if let Some(baseline) = state.agents.get_mut(agent_id) {
                baseline.turns.shift_remove(turn_id);
                baseline.turns.is_empty()
            } else {
                false
            };
            if remove_agent {
                state.agents.shift_remove(agent_id);
            }
            Value::Null
        }
        "instructionsChanges.savingSet" => {
            state.saving.insert(
                text_field(input, "agentId")?.to_string(),
                text_field(input, "text")?.to_string(),
            );
            Value::Null
        }
        "instructionsChanges.savingClear" => {
            state.saving.shift_remove(text_field(input, "agentId")?);
            Value::Null
        }
        "instructionsChanges.savingComplete" => {
            let agent_id = text_field(input, "agentId")?;
            let text = text_field(input, "text")?.to_string();
            let written = input.get("written").and_then(Value::as_bool).ok_or_else(invalid)?;
            state.saving.shift_remove(agent_id);
            if written
                && let Some(baseline) = state.agents.get_mut(agent_id)
            {
                baseline.text = Some(text);
                baseline.before_writes.clear();
                baseline.saves += 1;
            }
            Value::Null
        }
        "instructionsChanges.snapshot" => state
            .agents
            .get(text_field(input, "agentId")?)
            .map_or(Value::Null, BaselineState::snapshot),
        "instructionsChanges.savingGet" => state
            .saving
            .get(text_field(input, "agentId")?)
            .map_or(Value::Null, |text| Value::String(text.clone())),
        _ => return Err(invalid()),
    };
    value_result(value)
}
