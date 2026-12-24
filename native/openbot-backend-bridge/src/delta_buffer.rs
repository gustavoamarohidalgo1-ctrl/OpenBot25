use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

static INSTANCES: LazyLock<Mutex<HashMap<u64, BufferState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, BufferState>>, String> {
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

fn key_of(message: &Map<String, Value>) -> Result<String, String> {
    let external = text_field(message, "externalThreadId")?;
    let turn = text_field(message, "turnId")?;
    let message_id = text_field(message, "messageId")?;
    Ok(format!("{external}:{turn}:{message_id}"))
}

fn is_storage_failure(code: Option<&str>, errcode: Option<i64>) -> bool {
    let Some(errcode) = errcode else {
        return false;
    };
    code == Some("ERR_SQLITE_ERROR") && [5, 6, 10, 13, 14].contains(&(errcode & 0xff))
}

struct BufferState {
    messages: IndexMap<String, Value>,
    save_failing: bool,
}

impl BufferState {
    fn new() -> Self {
        Self {
            messages: IndexMap::new(),
            save_failing: false,
        }
    }

    fn buffer(&mut self, delta: &Value) -> Result<Value, String> {
        let delta_record = object(delta)?;
        let key = key_of(delta_record)?;
        let text = text_field(delta_record, "text")?.to_string();
        let bytes = text.len() as i64;
        let mut message = self.messages.get(&key).cloned().unwrap_or_else(|| {
            let mut initial = delta_record.clone();
            initial.insert("text".to_string(), Value::String(String::new()));
            initial.insert("bytes".to_string(), Value::from(0));
            initial.insert("unsavedBytes".to_string(), Value::from(0));
            initial.insert("unsent".to_string(), Value::Bool(true));
            Value::Object(initial)
        });
        let message_record = object(&message)?.clone();
        let previous_text = message_record
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or("");
        let previous_bytes = message_record
            .get("bytes")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let previous_unsaved = message_record
            .get("unsavedBytes")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        message.as_object_mut().ok_or_else(invalid)?.insert(
            "text".to_string(),
            Value::String(format!("{previous_text}{text}")),
        );
        message
            .as_object_mut()
            .ok_or_else(invalid)?
            .insert("bytes".to_string(), Value::from(previous_bytes + bytes));
        message.as_object_mut().ok_or_else(invalid)?.insert(
            "unsavedBytes".to_string(),
            Value::from(previous_unsaved + bytes),
        );
        message
            .as_object_mut()
            .ok_or_else(invalid)?
            .insert("unsent".to_string(), Value::Bool(true));
        let send_now = !self.save_failing && previous_bytes + bytes >= 8 * 1024;
        self.messages.insert(key.clone(), message.clone());
        Ok(json!({ "key": key, "message": message, "sendNow": send_now }))
    }

    fn capture(&mut self, key: &str) -> Value {
        self.messages.shift_remove(key).map_or(
            Value::Null,
            |message| json!({ "key": key, "message": message }),
        )
    }

    fn take_all(&mut self) -> Value {
        let messages: Vec<Value> = self
            .messages
            .drain(..)
            .map(|(key, message)| json!({ "key": key, "message": message }))
            .collect();
        Value::Array(messages)
    }

    fn keys_for(&self, field: &str, wanted: &str) -> Value {
        Value::Array(
            self.messages
                .iter()
                .filter(|(_, message)| message.get(field).and_then(Value::as_str) == Some(wanted))
                .map(|(key, _)| Value::String(key.clone()))
                .collect(),
        )
    }

    fn unsent(&self) -> Value {
        Value::Array(
            self.messages
                .iter()
                .filter(|(_, message)| message.get("unsent").and_then(Value::as_bool) == Some(true))
                .map(|(key, message)| json!({ "key": key, "message": message }))
                .collect(),
        )
    }

    fn keep(&mut self, key: &str, message: &Value) -> Result<(), String> {
        let mut restored = object(message)?.clone();
        if let Some(newer) = self.messages.get(key) {
            let newer = object(newer)?;
            let text = format!(
                "{}{}",
                text_field(&restored, "text")?,
                text_field(newer, "text")?
            );
            for field in ["bytes", "unsavedBytes"] {
                let first = restored
                    .get(field)
                    .and_then(Value::as_u64)
                    .ok_or_else(invalid)?;
                let next = newer
                    .get(field)
                    .and_then(Value::as_u64)
                    .ok_or_else(invalid)?;
                restored.insert(
                    field.to_string(),
                    Value::from(first.checked_add(next).ok_or_else(invalid)?),
                );
            }
            restored.insert("text".to_string(), Value::String(text));
            if newer.get("unsent").and_then(Value::as_bool) == Some(true) {
                restored.insert("unsent".to_string(), Value::Bool(true));
            }
        }
        self.messages
            .insert(key.to_string(), Value::Object(restored));
        Ok(())
    }

    fn mark_live(&mut self, key: &str) {
        if let Some(message) = self.messages.get_mut(key).and_then(Value::as_object_mut) {
            message.insert("text".to_string(), Value::String(String::new()));
            message.insert("bytes".to_string(), Value::from(0));
            message.insert("unsent".to_string(), Value::Bool(false));
        }
    }
}

fn instance(input: &Map<String, Value>) -> Result<u64, String> {
    input
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(invalid)
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    if op == "deltaBuffer.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, BufferState::new());
        return value_result(json!({ "instance": instance }));
    }
    if op == "deltaBuffer.drop" {
        let instance = instance(input)?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }
    if op == "deltaBuffer.storageFailure" {
        let code = input.get("code").and_then(Value::as_str);
        let errcode = input.get("errcode").and_then(Value::as_i64);
        return value_result(Value::Bool(is_storage_failure(code, errcode)));
    }
    if op == "deltaBuffer.storageFailureDecision" {
        return openbot_delta_buffer::run(Value::Object(input.clone()));
    }
    let instance = instance(input)?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    let value = match op {
        "deltaBuffer.buffer" => state.buffer(input.get("delta").ok_or_else(invalid)?)?,
        "deltaBuffer.capture" => state.capture(text_field(input, "key")?),
        "deltaBuffer.takeAll" => state.take_all(),
        "deltaBuffer.turnKeys" => state.keys_for("turnId", text_field(input, "turnId")?),
        "deltaBuffer.agentKeys" => state.keys_for("agentId", text_field(input, "agentId")?),
        "deltaBuffer.unsent" => state.unsent(),
        "deltaBuffer.keep" => {
            state.keep(
                text_field(input, "key")?,
                input.get("message").ok_or_else(invalid)?,
            )?;
            Value::Null
        }
        "deltaBuffer.markLive" => {
            state.mark_live(text_field(input, "key")?);
            Value::Null
        }
        "deltaBuffer.count" => Value::from(state.messages.len()),
        "deltaBuffer.setSaveFailing" => {
            state.save_failing = input.get("value").and_then(Value::as_bool).unwrap_or(false);
            Value::Null
        }
        "deltaBuffer.saveFailing" => Value::Bool(state.save_failing),
        "deltaBuffer.clear" => {
            state.messages.clear();
            Value::Null
        }
        _ => return Err(invalid()),
    };
    value_result(value)
}
