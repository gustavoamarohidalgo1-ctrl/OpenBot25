use indexmap::{IndexMap, IndexSet};
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

static INSTANCES: LazyLock<Mutex<HashMap<u64, ClaudeState>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, ClaudeState>>, String> {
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

fn optional_text<'a>(input: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    input.get(key).and_then(Value::as_str)
}

fn parse_steps(value: &Value) -> Result<IndexMap<String, Value>, String> {
    let pairs = value.as_array().ok_or_else(invalid)?;
    let mut steps = IndexMap::new();
    for pair in pairs {
        let pair = pair.as_array().ok_or_else(invalid)?;
        if pair.len() < 2 {
            return Err(invalid());
        }
        let id = pair[0].as_str().ok_or_else(invalid)?.to_string();
        steps.insert(id, pair[1].clone());
    }
    Ok(steps)
}

fn parse_creates(value: &Value) -> Result<IndexSet<String>, String> {
    let values = value.as_array().ok_or_else(invalid)?;
    values
        .iter()
        .map(|value| value.as_str().map(str::to_string).ok_or_else(invalid))
        .collect()
}

fn steps_value(steps: &IndexMap<String, Value>) -> Value {
    Value::Array(
        steps
            .iter()
            .map(|(id, step)| json!([id, step]))
            .collect(),
    )
}

fn creates_value(creates: &IndexSet<String>) -> Value {
    Value::Array(creates.iter().cloned().map(Value::String).collect())
}

fn task_id_from(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'#' {
            let start = index + 1;
            let mut end = start;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
            if end > start {
                return Some(text[start..end].to_string());
            }
        }
        index += 1;
    }
    None
}

struct ClaudeState {
    steps: IndexMap<String, Value>,
    creates: IndexSet<String>,
}

impl ClaudeState {
    fn new() -> Self {
        Self {
            steps: IndexMap::new(),
            creates: IndexSet::new(),
        }
    }

    fn start_turn(&mut self) {
        self.steps
            .retain(|_, step| step.get("status").and_then(Value::as_str) != Some("completed"));
    }

    fn fold_call(&mut self, value: &Value) -> Result<Value, String> {
        let input = object(value)?;
        let call = input.get("call").and_then(Value::as_object).ok_or_else(invalid)?;
        let call_id = text_field(call, "id")?;
        let call_name = text_field(call, "name")?;
        let call_input = call.get("input").cloned().unwrap_or(Value::Null);
        let result = openbot_plan_updates::run(json!({
            "op": "foldClaudePlan",
            "steps": steps_value(&self.steps),
            "creates": creates_value(&self.creates),
            "callId": call_id,
            "callName": call_name,
            "input": call_input,
        }))?;
        let encoded = result.get("value").and_then(Value::as_str).ok_or_else(invalid)?;
        let decoded: Value = serde_json::from_str(encoded).map_err(|_| invalid())?;
        let kind = decoded.get("kind").and_then(Value::as_str).ok_or_else(invalid)?;
        match kind {
            "null" => Ok(Value::Null),
            "untracked" => Ok(Value::String("untracked".to_string())),
            "steps" => {
                self.steps = parse_steps(decoded.get("steps").ok_or_else(invalid)?)?;
                self.creates = parse_creates(decoded.get("creates").ok_or_else(invalid)?)?;
                Ok(Value::Array(self.steps.values().cloned().collect()))
            }
            _ => Err(invalid()),
        }
    }

    fn fold_result(&mut self, value: &Value) -> Result<Value, String> {
        let input = object(value)?;
        let tool_use_id = text_field(input, "toolUseId")?;
        let result = input.get("result").cloned().unwrap_or(Value::Null);
        let text = optional_text(input, "text").unwrap_or("");
        let task_id = result
            .get("task")
            .and_then(Value::as_object)
            .and_then(|task| task.get("id"))
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| task_id_from(text));
        let creates_has = self.creates.contains(tool_use_id);
        let steps_has = self.steps.contains_key(tool_use_id);
        let native = openbot_plan_updates::run(json!({
            "op": "foldClaudePlanResult",
            "createsHas": creates_has,
            "taskId": task_id,
            "toolUseId": tool_use_id,
            "stepsHas": steps_has,
            "steps": steps_value(&self.steps),
        }))?;
        let result = native.get("value").cloned().unwrap_or(Value::Null);
        if result == Value::String("noop".to_string()) {
            if creates_has {
                self.creates.shift_remove(tool_use_id);
            }
            return Ok(Value::Null);
        }
        if result.is_array() {
            self.creates.shift_remove(tool_use_id);
            self.steps = parse_steps(&result)?;
            return Ok(Value::Null);
        }
        if !self.creates.shift_remove(tool_use_id) {
            return Ok(Value::Null);
        }
        let Some(task_id) = task_id else {
            return Ok(Value::Null);
        };
        if task_id == tool_use_id || !self.steps.contains_key(tool_use_id) {
            return Ok(Value::Null);
        }
        let previous = std::mem::take(&mut self.steps);
        for (id, step) in previous {
            let id = if id == tool_use_id { task_id.clone() } else { id };
            self.steps.insert(id, step);
        }
        Ok(Value::Null)
    }

    fn steps(&self) -> Value {
        Value::Array(self.steps.values().cloned().collect())
    }
}

fn plan_from_notification(request: &Value) -> Result<Value, String> {
    let params = request.get("params").cloned().unwrap_or(Value::Null);
    let value = openbot_plan_updates::run(json!({
        "op": "planFromNotification",
        "params": params,
    }))?;
    if value.get("kind").and_then(Value::as_str) == Some("null") {
        return value_result(Value::Null);
    }
    value_result(json!({
        "explanation": value.get("explanation").cloned().unwrap_or(Value::Null),
        "steps": value.get("steps").cloned().unwrap_or(Value::Array(Vec::new())),
    }))
}

fn acp_plan_steps(request: &Value) -> Result<Value, String> {
    let entries = request.get("entries").cloned().unwrap_or(Value::Null);
    let value = openbot_plan_updates::run(json!({
        "op": "acpPlanSteps",
        "entries": entries,
    }))?;
    value_result(value.get("steps").cloned().unwrap_or(Value::Array(Vec::new())))
}

fn acp_tool_plan_steps(request: &Value) -> Result<Value, String> {
    let raw_output = request.get("rawOutput").cloned().unwrap_or(Value::Null);
    let value = openbot_plan_updates::run(json!({
        "op": "acpToolPlanSteps",
        "rawOutput": raw_output,
    }))?;
    if value.get("kind").and_then(Value::as_str) == Some("null") {
        return value_result(Value::Null);
    }
    value_result(value.get("steps").cloned().unwrap_or(Value::Array(Vec::new())))
}

fn call(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
    let method = text_field(input, "method")?;
    let payload = input.get("input").cloned().unwrap_or(Value::Null);
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    let value = match method {
        "startTurn" => {
            state.start_turn();
            Value::Null
        }
        "foldCall" => state.fold_call(&payload)?,
        "foldResult" => state.fold_result(&payload)?,
        "steps" => state.steps(),
        _ => return Err(invalid()),
    };
    value_result(value)
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    match op {
        "planUpdates.create" => {
            let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
            instances()?.insert(instance, ClaudeState::new());
            value_result(json!({ "instance": instance }))
        }
        "planUpdates.call" => call(&request),
        "planUpdates.drop" => {
            let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
            instances()?.remove(&instance);
            value_result(Value::Null)
        }
        "planUpdates.planFromNotification" => plan_from_notification(&request),
        "planUpdates.acpPlanSteps" => acp_plan_steps(&request),
        "planUpdates.acpToolPlanSteps" => acp_tool_plan_steps(&request),
        _ => Err(invalid()),
    }
}
