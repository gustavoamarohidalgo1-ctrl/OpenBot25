use serde_json::{Map, Value};
use std::collections::HashMap;
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};

static INSTANCES: LazyLock<Mutex<HashMap<u64, HashMap<String, Trace>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

#[derive(Clone)]
struct Step {
    id: String,
    kind: String,
    text: Option<String>,
    command: Option<String>,
    recipient_agent_ids: Option<Vec<String>>,
    started_at: String,
    ended_at: Option<String>,
    failed: bool,
    error: Option<String>,
}

impl Step {
    fn to_value(&self) -> Value {
        let mut out = Map::new();
        out.insert("id".to_string(), Value::String(self.id.clone()));
        out.insert("kind".to_string(), Value::String(self.kind.clone()));
        out.insert("startedAt".to_string(), Value::String(self.started_at.clone()));
        out.insert(
            "endedAt".to_string(),
            self.ended_at.clone().map_or(Value::Null, Value::String),
        );
        if let Some(text) = &self.text {
            out.insert("text".to_string(), Value::String(text.clone()));
        }
        if let Some(command) = &self.command {
            out.insert("command".to_string(), Value::String(command.clone()));
        }
        if let Some(ids) = &self.recipient_agent_ids {
            out.insert(
                "recipientAgentIds".to_string(),
                Value::Array(ids.iter().cloned().map(Value::String).collect()),
            );
        }
        if self.failed {
            out.insert("failed".to_string(), Value::Bool(true));
        }
        if let Some(error) = &self.error {
            out.insert("error".to_string(), Value::String(error.clone()));
        }
        Value::Object(out)
    }
}

#[derive(Clone, Default)]
struct Outcome {
    tool: Option<String>,
    result: Option<String>,
    evidence: Option<String>,
}

impl Outcome {
    fn to_value(&self) -> Value {
        let mut out = Map::new();
        out.insert(
            "tool".to_string(),
            self.tool.clone().map_or(Value::Null, Value::String),
        );
        out.insert(
            "result".to_string(),
            self.result.clone().map_or(Value::Null, Value::String),
        );
        out.insert(
            "evidence".to_string(),
            self.evidence.clone().map_or(Value::Null, Value::String),
        );
        Value::Object(out)
    }
}

#[derive(Clone)]
struct Trace {
    started_at: String,
    steps: Vec<(String, Step)>,
    outcomes: Vec<(String, Outcome)>,
}

fn empty_result() -> Value {
    Value::Object(Map::new())
}

fn instance_of(request: &Value) -> Result<u64, String> {
    request
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(invalid)
}

fn with_instance<F>(request: &Value, work: F) -> Result<Value, String>
where
    F: FnOnce(&mut HashMap<String, Trace>) -> Result<Value, String>,
{
    let instance = instance_of(request)?;
    let mut guard = INSTANCES.lock().map_err(|_| invalid())?;
    let turns = guard.get_mut(&instance).ok_or_else(invalid)?;
    work(turns)
}

fn event_string(event: &Map<String, Value>, key: &str) -> Result<Option<String>, String> {
    match event.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(invalid()),
    }
}

fn truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Number(number)) => number.as_f64().is_some_and(|value| value != 0.0),
        Some(Value::Array(_)) | Some(Value::Object(_)) => true,
    }
}

fn cut_units(text: &str, limit: usize) -> &str {
    let mut units = 0;
    for (index, character) in text.char_indices() {
        units += character.len_utf16();
        if units > limit {
            return &text[..index];
        }
    }
    text
}

fn is_js_space(character: char) -> bool {
    matches!(
        character,
        '\u{9}'..='\u{d}'
            | ' '
            | '\u{a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
            | '\u{feff}'
    )
}

fn op_create() -> Result<Value, String> {
    let id = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
    let mut guard = INSTANCES.lock().map_err(|_| invalid())?;
    guard.insert(id, HashMap::new());
    let mut result = Map::new();
    result.insert("instance".to_string(), Value::Number(id.into()));
    Ok(Value::Object(result))
}

fn op_drop_instance(request: &Value) -> Result<Value, String> {
    let instance = instance_of(request)?;
    let mut guard = INSTANCES.lock().map_err(|_| invalid())?;
    guard.remove(&instance);
    Ok(empty_result())
}

fn op_begin(request: &Value) -> Result<Value, String> {
    let turn_id = required_string(request, "turnId")?;
    let started_at = required_string(request, "startedAt")?;
    with_instance(request, |turns| {
        turns.insert(
            turn_id,
            Trace {
                started_at,
                steps: Vec::new(),
                outcomes: Vec::new(),
            },
        );
        Ok(empty_result())
    })
}

fn op_observe(request: &Value) -> Result<Value, String> {
    let turn_id = required_string(request, "turnId")?;
    let item_id = required_string(request, "itemId")?;
    let kind = required_string(request, "kind")?;
    let now = required_string(request, "now")?;
    let identifier_limit = request
        .get("identifierLimit")
        .and_then(Value::as_u64)
        .ok_or_else(invalid)? as usize;
    let step_limit = request
        .get("stepLimit")
        .and_then(Value::as_u64)
        .ok_or_else(invalid)? as usize;
    let text_limit = request
        .get("textLimit")
        .and_then(Value::as_u64)
        .ok_or_else(invalid)? as usize;
    let event = request
        .get("event")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let completed = event.get("completed") == Some(&Value::Bool(true));
    let failed = event.get("failed") == Some(&Value::Bool(true));
    with_instance(request, |turns| {
        let Some(trace) = turns.get_mut(&turn_id) else {
            return Ok(empty_result());
        };
        if item_id.is_empty() || item_id.encode_utf16().count() > identifier_limit {
            return Ok(empty_result());
        }
        let existing = trace.steps.iter().position(|(id, _)| id == &item_id);
        if existing.is_none() {
            if trace.steps.len() >= step_limit {
                return Ok(empty_result());
            }
            trace.steps.push((
                item_id.clone(),
                Step {
                    id: item_id.clone(),
                    kind: kind.clone(),
                    text: None,
                    command: None,
                    recipient_agent_ids: None,
                    started_at: now.clone(),
                    ended_at: None,
                    failed: false,
                    error: None,
                },
            ));
        }
        let index = existing.unwrap_or(trace.steps.len() - 1);
        let is_tool = {
            let step = &mut trace.steps[index].1;
            if step.kind != "tool" {
                step.kind = kind.clone();
            }
            if kind == "tool" && step.text.is_none() {
                if let Some(text) = event_string(event, "text")? {
                    if !text.is_empty() {
                        step.text = Some(cut_units(&text, text_limit).to_string());
                    }
                }
            }
            if kind == "tool" && step.command.is_none() {
                if let Some(command) = event_string(event, "command")? {
                    if !command.is_empty() {
                        step.command = Some(cut_units(&command, text_limit).to_string());
                    }
                }
            }
            if kind == "tool" && step.recipient_agent_ids.is_none() {
                match event.get("recipientAgentIds") {
                    None | Some(Value::Null) => {}
                    Some(Value::Array(items)) => {
                        if !items.is_empty() {
                            let mut ids = Vec::with_capacity(items.len());
                            for item in items {
                                ids.push(item.as_str().ok_or_else(invalid)?.to_string());
                            }
                            step.recipient_agent_ids = Some(ids);
                        }
                    }
                    Some(_) => return Err(invalid()),
                }
            }
            if kind == "tool" && step.error.is_none() {
                if let Some(error) = event_string(event, "error")? {
                    if !error.is_empty() {
                        step.error = Some(error);
                    }
                }
            }
            if completed && step.ended_at.is_none() {
                step.ended_at = Some(now.clone());
            }
            if completed && failed {
                step.failed = true;
            }
            step.kind == "tool"
        };
        let has_detail = truthy(event.get("tool"))
            || truthy(event.get("result"))
            || truthy(event.get("evidence"));
        if is_tool && has_detail {
            let event_tool = event_string(event, "tool")?;
            let event_result = event_string(event, "result")?;
            let event_evidence = event_string(event, "evidence")?;
            if let Some((_, outcome)) = trace.outcomes.iter_mut().find(|(id, _)| id == &item_id) {
                outcome.tool = outcome.tool.take().or(event_tool);
                outcome.result = event_result.or_else(|| outcome.result.take());
                outcome.evidence = event_evidence.or_else(|| outcome.evidence.take());
            } else {
                trace.outcomes.push((
                    item_id.clone(),
                    Outcome {
                        tool: event_tool,
                        result: event_result,
                        evidence: event_evidence,
                    },
                ));
            }
        }
        Ok(empty_result())
    })
}

fn op_outcomes(request: &Value) -> Result<Value, String> {
    let turn_id = required_string(request, "turnId")?;
    with_instance(request, |turns| {
        let entries: Vec<Value> = match turns.get(&turn_id) {
            Some(trace) => trace
                .outcomes
                .iter()
                .map(|(id, outcome)| {
                    Value::Array(vec![Value::String(id.clone()), outcome.to_value()])
                })
                .collect(),
            None => Vec::new(),
        };
        let mut result = Map::new();
        result.insert("entries".to_string(), Value::Array(entries));
        Ok(Value::Object(result))
    })
}

fn op_take(request: &Value) -> Result<Value, String> {
    let turn_id = required_string(request, "turnId")?;
    let ended_at = required_string(request, "endedAt")?;
    with_instance(request, |turns| {
        let mut result = Map::new();
        match turns.get(&turn_id) {
            None => {
                result.insert("trace".to_string(), Value::Null);
            }
            Some(trace) => {
                let mut trace_value = Map::new();
                trace_value.insert("startedAt".to_string(), Value::String(trace.started_at.clone()));
                trace_value.insert("endedAt".to_string(), Value::String(ended_at));
                trace_value.insert(
                    "steps".to_string(),
                    Value::Array(trace.steps.iter().map(|(_, step)| step.to_value()).collect()),
                );
                result.insert("trace".to_string(), Value::Object(trace_value));
            }
        }
        Ok(Value::Object(result))
    })
}

fn op_drop_turn(request: &Value) -> Result<Value, String> {
    let turn_id = required_string(request, "turnId")?;
    with_instance(request, |turns| {
        turns.remove(&turn_id);
        Ok(empty_result())
    })
}

fn op_clear(request: &Value) -> Result<Value, String> {
    with_instance(request, |turns| {
        turns.clear();
        Ok(empty_result())
    })
}

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn required_string(request: &Value, field: &str) -> Result<String, String> {
    match request.get(field) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn optional_string(record: &Map<String, Value>, field: &str) -> Result<Option<String>, String> {
    match record.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(invalid()),
    }
}

fn trace_message(request: &Value) -> Result<Value, String> {
    let turn_id = required_string(request, "turnId")?;
    let commentary_type = required_string(request, "commentaryType")?;
    let excluded: Vec<String> = match request.get("excludedItemTypes") {
        Some(Value::Array(items)) => {
            let mut values = Vec::with_capacity(items.len());
            for item in items {
                match item.as_str() {
                    Some(text) => values.push(text.to_string()),
                    None => return Err(invalid()),
                }
            }
            values
        }
        _ => return Err(invalid()),
    };
    let raw_messages = match request.get("messages") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut thinking: Option<usize> = None;
    let mut found: Option<usize> = None;
    for index in (0..raw_messages.len()).rev() {
        let Value::Object(record) = &raw_messages[index] else { continue };
        let author = optional_string(record, "author")?;
        if author.as_deref() != Option::Some("assistant") {
            continue;
        }
        if optional_string(record, "turnId")?.as_deref() != Option::Some(turn_id.as_str()) {
            continue;
        }
        let item_type = optional_string(record, "itemType")?;
        if item_type.as_deref() == Option::Some(commentary_type.as_str()) {
            if thinking.is_none() {
                thinking = Option::Some(index);
            }
            continue;
        }
        if matches!(&item_type, Some(value) if excluded.iter().any(|entry| entry == value)) {
            continue;
        }
        let text = optional_string(record, "text")?.unwrap_or_default();
        if !text.chars().all(is_js_space) {
            found = Option::Some(index);
            break;
        }
    }
    let mut result = Map::new();
    match found.or(thinking) {
        Some(index) => {
            result.insert(
                "kind".to_string(),
                Value::String(if found.is_some() { "found" } else { "thinking" }.to_string()),
            );
            result.insert("index".to_string(), Value::Number(index.into()));
        }
        None => {
            result.insert("kind".to_string(), Value::String("none".to_string()));
        }
    }
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "traceMessage" => trace_message(&request),
        "create" => op_create(),
        "dropInstance" => op_drop_instance(&request),
        "begin" => op_begin(&request),
        "observe" => op_observe(&request),
        "toolOutcomes" => op_outcomes(&request),
        "take" => op_take(&request),
        "drop" => op_drop_turn(&request),
        "clear" => op_clear(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_turn_traces_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_turn_traces_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }.to_str().map_err(|_| invalid())?;
        let value: Value = serde_json::from_str(text).map_err(|_| invalid())?;
        match run(value) {
            Ok(result) => Ok(serde_json::json!({ "ok": true, "result": result }).to_string()),
            Err(code) => Ok(serde_json::json!({ "ok": false, "code": code }).to_string()),
        }
    });
    let answer = match caught {
        Ok(Ok(text)) => text,
        Ok(Err(code)) => serde_json::json!({ "ok": false, "code": code }).to_string(),
        Err(_) => serde_json::json!({ "ok": false, "code": "internal" }).to_string(),
    };
    let bytes = answer.as_bytes();
    if bytes.len() + 1 > out_len {
        return 2;
    }
    let target = unsafe { std::slice::from_raw_parts_mut(out as *mut u8, out_len) };
    target[..bytes.len()].copy_from_slice(bytes);
    target[bytes.len()] = 0;
    0
}
