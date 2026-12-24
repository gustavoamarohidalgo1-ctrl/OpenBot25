use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

static INSTANCES: LazyLock<Mutex<HashMap<u64, TurnState>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, TurnState>>, String> {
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

fn bool_field(input: &Map<String, Value>, key: &str) -> Result<bool, String> {
    input.get(key).and_then(Value::as_bool).ok_or_else(invalid)
}

fn read_memory(params: &Value) -> Result<Option<Value>, String> {
    let value = openbot_turn_context::run(json!({
        "op": "readMemoryContext",
        "params": params,
    }))?;
    if value.get("kind").and_then(Value::as_str) == Some("null") {
        return Ok(None);
    }
    Ok(Some(json!({
        "memories": value.get("memories").cloned().unwrap_or(Value::Array(Vec::new())),
        "storedCount": value.get("storedCount").cloned().unwrap_or(Value::Null),
        "limit": value.get("limit").cloned().unwrap_or(Value::Null),
    })))
}

fn read_section(value: &Value) -> Result<Option<Value>, String> {
    let result = openbot_turn_context::run(json!({
        "op": "readSectionTeammates",
        "value": value,
    }))?;
    if result.get("kind").and_then(Value::as_str) == Some("null") {
        return Ok(None);
    }
    Ok(Some(json!({
        "name": result.get("name").cloned().unwrap_or(Value::Null),
        "members": result.get("members").cloned().unwrap_or(Value::Array(Vec::new())),
    })))
}

fn read_file(value: &Value, file_names: &Value) -> Result<Option<Value>, String> {
    let result = openbot_turn_context::run(json!({
        "op": "readInstructionsFile",
        "value": value,
        "fileNames": file_names,
    }))?;
    if result.get("kind").and_then(Value::as_str) == Some("null") {
        return Ok(None);
    }
    Ok(Some(json!({
        "fileName": result.get("fileName").cloned().unwrap_or(Value::Null),
        "text": result.get("text").cloned().unwrap_or(Value::Null),
        "truncated": result.get("truncated").cloned().unwrap_or(Value::Bool(false)),
    })))
}

fn carries(params: &Value) -> Result<bool, String> {
    let result = openbot_turn_context::run(json!({
        "op": "carriesTurnContext",
        "params": params,
    }))?;
    result.get("carries").and_then(Value::as_bool).ok_or_else(invalid)
}

fn instruction_update(op: &str, fields: Value) -> Result<Value, String> {
    let mut request = fields.as_object().cloned().ok_or_else(invalid)?;
    request.insert("op".to_string(), Value::String(op.to_string()));
    let result = openbot_instruction_updates::run(Value::Object(request))?;
    Ok(result.get("value").cloned().unwrap_or(Value::Null))
}

fn same_file(left: &Value, right: &Value) -> bool {
    left.get("fileName") == right.get("fileName")
        && left.get("text") == right.get("text")
        && left.get("truncated") == right.get("truncated")
}

#[derive(Clone)]
struct FilePair {
    raw: Value,
    redacted: Value,
}

#[derive(Clone)]
struct MemoryEntry {
    current: Value,
    delivered: Value,
}

#[derive(Clone)]
struct TeammatesEntry {
    current: Value,
    delivered: Option<Value>,
}

#[derive(Clone)]
struct FileEntry {
    current: FilePair,
    delivered: Option<FilePair>,
}

#[derive(Clone)]
struct LoginsEntry {
    current: bool,
    delivered: Option<bool>,
}

#[derive(Clone)]
struct ContextEntry {
    current: String,
    delivered: Option<String>,
}

#[derive(Default)]
struct ThreadState {
    memory: Option<MemoryEntry>,
    teammates: Option<TeammatesEntry>,
    file: Option<FileEntry>,
    logins: Option<LoginsEntry>,
    context: Option<ContextEntry>,
    style_reminder: bool,
    memory_off: bool,
    stop_note: Option<String>,
    compacted: bool,
    reminded: bool,
}

struct TurnState {
    threads: HashMap<String, ThreadState>,
}

impl TurnState {
    fn new() -> Self {
        Self {
            threads: HashMap::new(),
        }
    }

    fn set(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        let params = input.get("params").cloned().unwrap_or(Value::Null);
        let resume = bool_field(input, "resume")?;
        let record = params.as_object();
        let memory_current = read_memory(&params)?;
        let previous = self.threads.get(thread_id);
        let memory_off_add = memory_current.is_none()
            && (previous.is_some_and(|thread| {
                thread
                    .memory
                    .as_ref()
                    .is_some_and(|memory| !memory.delivered.is_null())
            }) || (resume && carries(&params)?));
        let saved_logins = record
            .and_then(|record| record.get("savedLogins"))
            .and_then(Value::as_bool);
        let agent_context = record
            .and_then(|record| record.get("agentContext"))
            .and_then(Value::as_str)
            .map(str::to_string);
        let instructions_file_present = record.is_some_and(|record| record.contains_key("instructionsFile"));
        let teammates_present = record.is_some_and(|record| record.contains_key("sectionTeammates"));
        let decision_value = openbot_turn_context::run(json!({
            "op": "setTurnContext",
            "styleReminderTrue": record.is_some_and(|record| record.get("turnStyleReminder") == Some(&Value::Bool(true))),
            "hasMemory": memory_current.is_some(),
            "memoryOffAdd": memory_off_add,
            "savedLoginsPresent": saved_logins.is_some(),
            "agentContext": agent_context,
            "instructionsFilePresent": instructions_file_present,
            "teammatesPresent": teammates_present,
            "resume": resume,
        }))?;
        let decision = decision_value.get("value").and_then(Value::as_object).ok_or_else(invalid)?;
        let thread = self.threads.entry(thread_id.to_string()).or_default();
        thread.style_reminder = decision.get("styleAction").and_then(Value::as_str) == Some("add");
        if decision.get("memoryAction").and_then(Value::as_str) == Some("upsert")
            && let Some(memory_current) = memory_current
        {
            if let Some(memory) = thread.memory.as_mut() {
                memory.current = memory_current;
            } else {
                thread.memory = Some(MemoryEntry {
                    current: memory_current,
                    delivered: Value::Null,
                });
            }
            thread.memory_off = false;
        } else {
            if decision.get("memoryOffAdd").and_then(Value::as_bool) == Some(true) {
                thread.memory_off = true;
            }
            thread.memory = None;
        }
        if decision.get("savedLoginsAction").and_then(Value::as_str) == Some("upsert")
            && let Some(saved_logins) = saved_logins
        {
            if let Some(logins) = thread.logins.as_mut() {
                logins.current = saved_logins;
            } else {
                let delivered = if decision.get("savedLoginsDelivered").and_then(Value::as_str) == Some("undefined") {
                    None
                } else {
                    Some(false)
                };
                thread.logins = Some(LoginsEntry {
                    current: saved_logins,
                    delivered,
                });
            }
        }
        if decision.get("agentContextAction").and_then(Value::as_str) == Some("upsert")
            && let Some(agent_context) = agent_context
        {
            if let Some(context) = thread.context.as_mut() {
                context.current = agent_context;
            } else {
                thread.context = Some(ContextEntry {
                    current: agent_context,
                    delivered: None,
                });
            }
        }
        if decision.get("instructionsAction").and_then(Value::as_str) == Some("upsert")
            && let Some(record) = record
        {
            let file_names = input.get("instructionFileNames").cloned().unwrap_or(Value::Array(Vec::new()));
            let raw = read_file(record.get("instructionsFile").unwrap_or(&Value::Null), &file_names)?;
            let redacted = input
                .get("redactedInstructions")
                .cloned()
                .unwrap_or(Value::Null);
            let current = FilePair {
                raw: raw.unwrap_or(Value::Null),
                redacted,
            };
            let delivered = if decision.get("instructionsDelivered").and_then(Value::as_str) == Some("undefined") {
                None
            } else {
                Some(FilePair {
                    raw: Value::Null,
                    redacted: Value::Null,
                })
            };
            if let Some(file) = thread.file.as_mut() {
                file.current = current;
            } else {
                thread.file = Some(FileEntry { current, delivered });
            }
        }
        if decision.get("teammatesAction").and_then(Value::as_str) == Some("upsert")
            && let Some(record) = record
        {
            let current = read_section(record.get("sectionTeammates").unwrap_or(&Value::Null))?
                .unwrap_or(Value::Null);
            let delivered = if decision.get("teammatesDelivered").and_then(Value::as_str) == Some("undefined") {
                None
            } else {
                Some(Value::Null)
            };
            if let Some(teammates) = thread.teammates.as_mut() {
                teammates.current = current;
            } else {
                thread.teammates = Some(TeammatesEntry { current, delivered });
            }
        }
        Ok(Value::Null)
    }

    fn note_stop(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        let params = input.get("params").cloned().unwrap_or(Value::Null);
        if let Some(note) = params.get("openBotStopNote").and_then(Value::as_str) {
            self.threads.entry(thread_id.to_string()).or_default().stop_note = Some(note.to_string());
        }
        Ok(Value::Null)
    }

    fn take(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        let command = bool_field(input, "command")?;
        let mut thread = self.threads.remove(thread_id).unwrap_or_default();
        let stop_note = if command {
            None
        } else {
            thread.stop_note.clone()
        };
        let stop_note_update = if command {
            Value::Null
        } else {
            stop_note
                .as_ref()
                .map_or(Value::Null, |note| Value::String(note.clone()))
        };
        let context_update = if command {
            Value::Null
        } else if let Some(context) = thread.context.as_ref() {
            instruction_update(
                "agentContextUpdate",
                json!({
                    "delivered": context.delivered,
                    "current": context.current,
                }),
            )?
        } else {
            Value::Null
        };
        let memory_update = if command {
            Value::Null
        } else if let Some(memory) = thread.memory.as_ref() {
            instruction_update(
                "memoryContextUpdate",
                json!({
                    "delivered": memory.delivered,
                    "current": memory.current,
                }),
            )?
        } else {
            Value::Null
        };
        let teammates_update = if command {
            Value::Null
        } else if let Some(teammates) = thread.teammates.as_ref() {
            instruction_update(
                "sectionTeammatesUpdate",
                json!({
                    "deliveredPresent": teammates.delivered.is_some(),
                    "delivered": teammates.delivered.clone().unwrap_or(Value::Null),
                    "current": teammates.current,
                }),
            )?
        } else {
            Value::Null
        };
        let instructions_update = if command {
            Value::Null
        } else if let Some(file) = thread.file.as_ref() {
            let same = file
                .delivered
                .as_ref()
                .is_some_and(|delivered| same_file(&delivered.raw, &file.current.raw));
            instruction_update(
                "instructionsFileUpdate",
                json!({
                    "same": same,
                    "current": file.current.redacted,
                }),
            )?
        } else {
            Value::Null
        };
        let logins_update = if command {
            Value::Null
        } else if let Some(logins) = thread.logins.as_ref() {
            instruction_update(
                "savedLoginsUpdate",
                json!({
                    "delivered": logins.delivered,
                    "current": logins.current,
                    "brands": optional_text(input, "savedLoginsBrands").unwrap_or(""),
                    "routineRule": optional_text(input, "savedLoginsRule").unwrap_or(""),
                }),
            )?
        } else {
            Value::Null
        };
        let decision_value = openbot_turn_context::run(json!({
            "op": "takeTurnContext",
            "command": command,
            "stopNotePresent": stop_note.is_some(),
            "hasMemory": thread.memory.is_some(),
            "hasTeammates": thread.teammates.is_some(),
            "hasFile": thread.file.is_some(),
            "hasLogins": thread.logins.is_some(),
            "hasContext": thread.context.is_some(),
            "memoryOff": thread.memory_off,
            "styleReminder": thread.style_reminder,
            "compacted": thread.compacted,
            "stopNoteUpdate": stop_note_update,
            "contextUpdate": context_update,
            "memoryUpdate": memory_update,
            "teammatesUpdate": teammates_update,
            "instructionsUpdate": instructions_update,
            "loginsUpdate": logins_update,
            "memoryOffUpdate": input.get("memoryOffUpdate").cloned().unwrap_or(Value::Null),
            "naturalReminder": input.get("naturalReminder").cloned().unwrap_or(Value::Null),
            "compactionReminder": input.get("compactionReminder").cloned().unwrap_or(Value::Null),
        }))?;
        let decision = decision_value.get("value").and_then(Value::as_object).ok_or_else(invalid)?;
        if decision.get("consumeStopNote").and_then(Value::as_bool) == Some(true) {
            thread.stop_note = None;
        }
        if let Some(memory) = thread.memory.as_mut() {
            if decision.get("memoryMode").and_then(Value::as_str) == Some("null") {
                memory.delivered = Value::Null;
            } else if decision.get("memoryMode").and_then(Value::as_str) == Some("current") {
                memory.delivered = memory.current.clone();
            }
        }
        if let Some(teammates) = thread.teammates.as_mut() {
            if decision.get("teammatesMode").and_then(Value::as_str) == Some("undefined") {
                teammates.delivered = None;
            } else if decision.get("teammatesMode").and_then(Value::as_str) == Some("current") {
                teammates.delivered = Some(teammates.current.clone());
            }
        }
        if let Some(file) = thread.file.as_mut() {
            if decision.get("fileMode").and_then(Value::as_str) == Some("undefined") {
                file.delivered = None;
            } else if decision.get("fileMode").and_then(Value::as_str) == Some("current") {
                file.delivered = Some(file.current.clone());
            }
        }
        if let Some(logins) = thread.logins.as_mut() {
            if decision.get("loginsMode").and_then(Value::as_str) == Some("undefined") {
                logins.delivered = None;
            } else if decision.get("loginsMode").and_then(Value::as_str) == Some("current") {
                logins.delivered = Some(logins.current);
            }
        }
        if let Some(context) = thread.context.as_mut() {
            if decision.get("contextMode").and_then(Value::as_str) == Some("undefined") {
                context.delivered = None;
            } else if decision.get("contextMode").and_then(Value::as_str) == Some("current") {
                context.delivered = Some(context.current.clone());
            }
        }
        if decision.get("clearMemoryOff").and_then(Value::as_bool) == Some(true) {
            thread.memory_off = false;
        }
        if decision.get("compactedOutcome").and_then(Value::as_str) == Some("reminded") {
            thread.compacted = false;
            thread.reminded = true;
        } else if decision.get("compactedOutcome").and_then(Value::as_str) == Some("clearReminded") {
            thread.compacted = false;
            thread.reminded = false;
        }
        let blocks = decision
            .get("blocks")
            .and_then(Value::as_array)
            .map(|items| {
                Value::Array(
                    items
                        .iter()
                        .filter(|item| item.as_str().is_some())
                        .cloned()
                        .collect(),
                )
            })
            .unwrap_or(Value::Array(Vec::new()));
        self.threads.insert(thread_id.to_string(), thread);
        Ok(blocks)
    }

    fn resend(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        let thread = self.threads.entry(thread_id.to_string()).or_default();
        if let Some(memory) = thread.memory.as_mut() {
            memory.delivered = Value::Null;
        }
        if let Some(teammates) = thread.teammates.as_mut() {
            teammates.delivered = None;
        }
        if let Some(file) = thread.file.as_mut() {
            file.delivered = None;
        }
        if let Some(logins) = thread.logins.as_mut() {
            logins.delivered = None;
        }
        if let Some(context) = thread.context.as_mut() {
            context.delivered = None;
        }
        if thread.reminded {
            thread.reminded = false;
            thread.compacted = true;
        }
        Ok(Value::Null)
    }

    fn note_compaction(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        self.resend(input)?;
        let thread_id = text_field(input, "threadId")?;
        if let Some(thread) = self.threads.get_mut(thread_id) {
            thread.compacted = true;
        }
        Ok(Value::Null)
    }

    fn forget(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let thread_id = text_field(input, "threadId")?;
        self.threads.remove(thread_id);
        Ok(Value::Null)
    }
}

fn call(request: &Value) -> Result<Value, String> {
    let input = object(request)?;
    let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
    let method = text_field(input, "method")?;
    let payload = input.get("input").cloned().unwrap_or(Value::Null);
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    let value = match method {
        "set" => state.set(object(&payload)?)?,
        "noteStop" => state.note_stop(object(&payload)?)?,
        "take" => state.take(object(&payload)?)?,
        "resend" => state.resend(object(&payload)?)?,
        "noteCompaction" => state.note_compaction(object(&payload)?)?,
        "forget" => state.forget(object(&payload)?)?,
        _ => return Err(invalid()),
    };
    value_result(value)
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    match op {
        "turnContext.create" => {
            let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
            instances()?.insert(instance, TurnState::new());
            value_result(json!({ "instance": instance }))
        }
        "turnContext.call" => call(&request),
        "turnContext.drop" => {
            let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
            instances()?.remove(&instance);
            value_result(Value::Null)
        }
        "turnContext.carries" => {
            let params = input.get("params").cloned().unwrap_or(Value::Null);
            value_result(Value::Bool(carries(&params)?))
        }
        "turnContext.readMemory" => {
            let params = input.get("params").cloned().unwrap_or(Value::Null);
            value_result(read_memory(&params)?.unwrap_or(Value::Null))
        }
        "turnContext.readTeammates" => {
            let value = input.get("value").cloned().unwrap_or(Value::Null);
            value_result(read_section(&value)?.unwrap_or(Value::Null))
        }
        "turnContext.readInstructions" => {
            let value = input.get("value").cloned().unwrap_or(Value::Null);
            let file_names = input.get("fileNames").cloned().unwrap_or(Value::Array(Vec::new()));
            value_result(read_file(&value, &file_names)?.unwrap_or(Value::Null))
        }
        _ => Err(invalid()),
    }
}
