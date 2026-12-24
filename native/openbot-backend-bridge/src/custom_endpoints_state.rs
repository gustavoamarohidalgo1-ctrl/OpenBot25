use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

struct PendingMove {
    endpoint_id: String,
    harness: String,
}

struct CustomEndpointsState {
    pending_opencode: HashMap<String, u64>,
    pending_pi: HashMap<String, u64>,
    pending_moves: HashMap<String, PendingMove>,
    unlisted_once: HashMap<String, String>,
    next_revision: u64,
    committed_revision: u64,
}

impl CustomEndpointsState {
    fn new() -> Self {
        Self {
            pending_opencode: HashMap::new(),
            pending_pi: HashMap::new(),
            pending_moves: HashMap::new(),
            unlisted_once: HashMap::new(),
            next_revision: 0,
            committed_revision: 0,
        }
    }

    fn pending_map(&self, harness: &str) -> Option<&HashMap<String, u64>> {
        match harness {
            "opencode" => Some(&self.pending_opencode),
            "pi" => Some(&self.pending_pi),
            _ => None,
        }
    }

    fn pending_map_mut(&mut self, harness: &str) -> Option<&mut HashMap<String, u64>> {
        match harness {
            "opencode" => Some(&mut self.pending_opencode),
            "pi" => Some(&mut self.pending_pi),
            _ => None,
        }
    }

    fn pending_revision(&self, model_id: &str, provider: &str) -> Option<u64> {
        let map = self.pending_map(provider)?;
        let endpoint = endpoint_of_model(model_id)?;
        map.get(endpoint).copied()
    }
}

static INSTANCES: LazyLock<Mutex<HashMap<u64, CustomEndpointsState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, CustomEndpointsState>>, String> {
    INSTANCES.lock().map_err(|_| "internal".to_string())
}

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    Ok(json!({ "value": value }))
}

fn text_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    input.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn opt_str<'a>(input: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    input.get(key).and_then(Value::as_str)
}

fn string_array(input: &Map<String, Value>, key: &str) -> Result<Vec<String>, String> {
    let items = input
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        out.push(item.as_str().ok_or_else(invalid)?.to_string());
    }
    Ok(out)
}

fn endpoint_of_model(model: &str) -> Option<&str> {
    match model.find('/') {
        Some(separator) if separator > 0 => Some(&model[..separator]),
        _ => None,
    }
}

fn is_custom_agent_default_model(model: &str, default_model: &str) -> bool {
    let rest = match model.find('/') {
        Some(separator) => &model[separator + 1..],
        None => model,
    };
    rest == default_model
}

fn saves_model(saved: &[String], id: &str, efforts: &[String]) -> bool {
    if saved.iter().any(|candidate| candidate == id) {
        return true;
    }
    match id.rfind('/') {
        Some(separator) if separator > 0 => {
            efforts.iter().any(|effort| effort == &id[separator + 1..])
                && saved.iter().any(|candidate| candidate == &id[..separator])
        }
        _ => false,
    }
}

fn effort_in_model_id(model_id: &str, efforts: &[String]) -> Option<String> {
    let lowered = model_id.to_lowercase();
    lowered
        .split(['-', '_'])
        .rev()
        .find(|part| efforts.iter().any(|effort| effort == part))
        .map(str::to_string)
}

fn effort_variant(input: &Map<String, Value>) -> Result<Value, String> {
    let models = input
        .get("models")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let model_id = text_field(input, "modelId")?;
    for (index, model) in models.iter().enumerate() {
        let Some(record) = model.as_object() else {
            continue;
        };
        if record.get("reasoningEffortConfigurable") == Some(&Value::Bool(false)) {
            continue;
        }
        let Some(id) = record.get("id").and_then(Value::as_str) else {
            continue;
        };
        let prefix = format!("{id}-");
        let Some(suffix) = model_id.strip_prefix(&prefix) else {
            continue;
        };
        let found = record
            .get("supportedReasoningEfforts")
            .and_then(Value::as_array)
            .and_then(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .find(|candidate| *candidate == suffix)
            });
        if let Some(effort) = found {
            return Ok(json!({ "index": index, "effort": effort }));
        }
    }
    Ok(Value::Null)
}

fn filter_available(state: &CustomEndpointsState, input: &Map<String, Value>) -> Result<Value, String> {
    let options = input
        .get("options")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let endpoints_list = input
        .get("endpoints")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let in_use_list = string_array(input, "inUse")?;
    let in_use: HashSet<String> = in_use_list.into_iter().collect();
    let efforts = string_array(input, "efforts")?;
    let mut endpoints: HashMap<String, (String, Vec<String>)> = HashMap::new();
    for entry in endpoints_list {
        let obj = entry.as_object().ok_or_else(invalid)?;
        let id = text_field(obj, "id")?.to_string();
        let harness = text_field(obj, "harness")?.to_string();
        let models = string_array(obj, "savedModels")?;
        endpoints.insert(id, (harness, models));
    }
    let has_pending = !state.pending_opencode.is_empty() || !state.pending_pi.is_empty();
    if endpoints.is_empty() && !has_pending {
        return Ok(json!({
            "unchanged": true,
            "indices": []
        }));
    }
    let mut indices = Vec::with_capacity(options.len());
    for (index, option) in options.iter().enumerate() {
        let obj = option.as_object().ok_or_else(invalid)?;
        let id = text_field(obj, "id")?;
        let provider = text_field(obj, "provider")?;
        let mut added = false;
        if let Some(endpoint_id) = endpoint_of_model(id)
            && matches!(provider, "opencode" | "pi")
            && let Some((harness, saved_models)) = endpoints.get(endpoint_id)
            && harness == provider
            && !saves_model(saved_models, id, &efforts)
        {
            let key = format!("{provider}\u{0}{id}");
            if !in_use.contains(&key) {
                added = true;
            }
        }
        if !added && state.pending_revision(id, provider).is_none() {
            indices.push(Value::from(index));
        }
    }
    Ok(json!({
        "unchanged": false,
        "indices": indices
    }))
}

fn begin_change(state: &mut CustomEndpointsState, input: &Map<String, Value>) -> Result<Value, String> {
    let endpoint_id = text_field(input, "endpointId")?.to_string();
    let harness = text_field(input, "harness")?;
    let current_harness = opt_str(input, "currentHarness").unwrap_or(harness);
    if !matches!(harness, "opencode" | "pi") || !matches!(current_harness, "opencode" | "pi") {
        return Err(invalid());
    }
    state.next_revision += 1;
    let revision = state.next_revision;
    let prev_opencode = state.pending_opencode.get(&endpoint_id).copied();
    let prev_pi = state.pending_pi.get(&endpoint_id).copied();
    for target in [harness, current_harness] {
        if let Some(map) = state.pending_map_mut(target) {
            map.insert(endpoint_id.clone(), revision);
        }
    }
    Ok(json!({
        "revision": revision,
        "previous": {
            "opencode": prev_opencode,
            "pi": prev_pi
        }
    }))
}

fn rollback_change(state: &mut CustomEndpointsState, input: &Map<String, Value>) -> Result<Value, String> {
    let endpoint_id = text_field(input, "endpointId")?;
    let previous = input
        .get("previous")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    for (harness, map) in [
        ("opencode", &mut state.pending_opencode),
        ("pi", &mut state.pending_pi),
    ] {
        match previous.get(harness).and_then(Value::as_u64) {
            Some(revision) => {
                map.insert(endpoint_id.to_string(), revision);
            }
            None => {
                map.remove(endpoint_id);
            }
        }
    }
    Ok(Value::Null)
}

fn unlisted_twice(state: &mut CustomEndpointsState, input: &Map<String, Value>) -> Result<Value, String> {
    let entries = input
        .get("entries")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut ready = Vec::new();
    for entry in entries {
        let obj = entry.as_object().ok_or_else(invalid)?;
        let agent_id = text_field(obj, "agentId")?;
        match opt_str(obj, "unlistedModel") {
            None => {
                state.unlisted_once.remove(agent_id);
            }
            Some(model) => {
                if state.unlisted_once.get(agent_id).map(String::as_str) == Some(model) {
                    ready.push(Value::String(agent_id.to_string()));
                } else {
                    state
                        .unlisted_once
                        .insert(agent_id.to_string(), model.to_string());
                }
            }
        }
    }
    Ok(Value::Array(ready))
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = request.as_object().ok_or_else(invalid)?;
    let op = text_field(input, "op")?;
    match op {
        "customEndpointsState.create" => {
            let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
            instances()?.insert(instance, CustomEndpointsState::new());
            return value_result(json!({ "instance": instance }));
        }
        "customEndpointsState.drop" => {
            let instance = input
                .get("instance")
                .and_then(Value::as_u64)
                .ok_or_else(invalid)?;
            instances()?.remove(&instance);
            return value_result(Value::Null);
        }
        "customEndpointsState.endpointOfModel" => {
            let model = text_field(input, "model")?;
            return value_result(
                endpoint_of_model(model).map_or(Value::Null, |value| Value::String(value.to_string())),
            );
        }
        "customEndpointsState.isCustomAgentDefaultModel" => {
            let model = text_field(input, "model")?;
            let default_model = text_field(input, "defaultModel")?;
            return value_result(Value::Bool(is_custom_agent_default_model(
                model,
                default_model,
            )));
        }
        "customEndpointsState.sameCustomAgent" => {
            let first = opt_str(input, "firstId");
            let second = opt_str(input, "secondId");
            return value_result(Value::Bool(first.is_some() && first == second));
        }
        "customEndpointsState.savesModel" => {
            let saved = string_array(input, "saved")?;
            let id = text_field(input, "id")?;
            let efforts = string_array(input, "efforts")?;
            return value_result(Value::Bool(saves_model(&saved, id, &efforts)));
        }
        "customEndpointsState.effortInModelId" => {
            let model_id = text_field(input, "modelId")?;
            let efforts = string_array(input, "efforts")?;
            return value_result(
                effort_in_model_id(model_id, &efforts)
                    .map_or(Value::Null, Value::String),
            );
        }
        "customEndpointsState.effortVariant" => {
            return value_result(effort_variant(input)?);
        }
        _ => {}
    }
    let instance = input
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(invalid)?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    let value = match op {
        "customEndpointsState.filterAvailable" => filter_available(state, input)?,
        "customEndpointsState.serves" => {
            let model_id = text_field(input, "modelId")?;
            let provider = text_field(input, "provider")?;
            Value::Bool(state.pending_revision(model_id, provider).is_none())
        }
        "customEndpointsState.servesClient" => {
            let model_id = text_field(input, "modelId")?;
            let provider = text_field(input, "provider")?;
            match state.pending_revision(model_id, provider) {
                None => Value::Bool(true),
                Some(pending_rev) => {
                    let endpoint_harness = opt_str(input, "endpointHarness");
                    if endpoint_harness != Some(provider) {
                        Value::Bool(false)
                    } else {
                        let client_rev = input
                            .get("clientRevision")
                            .and_then(Value::as_u64)
                            .unwrap_or(state.committed_revision);
                        Value::Bool(client_rev >= pending_rev)
                    }
                }
            }
        }
        "customEndpointsState.hasPending" => {
            let harness = text_field(input, "harness")?;
            let endpoint_harnesses = input
                .get("endpointHarnesses")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let found = endpoint_harnesses.iter().any(|entry| {
                let Some(pair) = entry.as_array() else {
                    return false;
                };
                pair.len() == 2 && pair[1].as_str() == Some(harness)
            });
            Value::Bool(found)
        }
        "customEndpointsState.pendingKeys" => {
            let harness = text_field(input, "harness")?;
            let map = state.pending_map(harness).ok_or_else(invalid)?;
            Value::Array(map.keys().cloned().map(Value::String).collect())
        }
        "customEndpointsState.waits" => {
            let harness = text_field(input, "harness")?;
            let endpoint_id = text_field(input, "endpointId")?;
            let map = state.pending_map(harness).ok_or_else(invalid)?;
            Value::Bool(map.contains_key(endpoint_id))
        }
        "customEndpointsState.committedRevision" => Value::from(state.committed_revision),
        "customEndpointsState.beginChange" => begin_change(state, input)?,
        "customEndpointsState.rollbackChange" => rollback_change(state, input)?,
        "customEndpointsState.commitChange" => {
            let revision = input
                .get("revision")
                .and_then(Value::as_u64)
                .ok_or_else(invalid)?;
            state.committed_revision = revision;
            Value::Null
        }
        "customEndpointsState.clearReleased" => {
            let harness = text_field(input, "harness")?;
            let revision = input
                .get("revision")
                .and_then(Value::as_u64)
                .ok_or_else(invalid)?;
            let map = state.pending_map_mut(harness).ok_or_else(invalid)?;
            let before = map.len();
            map.retain(|_, value| *value > revision);
            Value::Bool(map.len() < before)
        }
        "customEndpointsState.recordPendingMoves" => {
            let endpoint_id = text_field(input, "endpointId")?.to_string();
            let harness = text_field(input, "harness")?.to_string();
            let agent_ids = string_array(input, "agentIds")?;
            for agent_id in agent_ids {
                state.pending_moves.insert(
                    agent_id,
                    PendingMove {
                        endpoint_id: endpoint_id.clone(),
                        harness: harness.clone(),
                    },
                );
            }
            Value::Null
        }
        "customEndpointsState.deletePendingMove" => {
            let agent_id = text_field(input, "agentId")?;
            state.pending_moves.remove(agent_id);
            Value::Null
        }
        "customEndpointsState.peekPendingMove" => {
            let agent_id = text_field(input, "agentId")?;
            state
                .pending_moves
                .get(agent_id)
                .map_or(Value::Null, |entry| {
                    json!({
                        "endpointId": entry.endpoint_id,
                        "harness": entry.harness
                    })
                })
        }
        "customEndpointsState.unlistedTwice" => unlisted_twice(state, input)?,
        _ => return Err(invalid()),
    };
    value_result(value)
}
