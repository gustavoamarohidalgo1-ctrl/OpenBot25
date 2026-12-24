use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::{mpsc, oneshot};

static OUTPUT: OnceLock<mpsc::UnboundedSender<String>> = OnceLock::new();
static NEXT_CALLBACK: AtomicU64 = AtomicU64::new(1);
static CALLBACKS: LazyLock<Mutex<HashMap<String, oneshot::Sender<Result<Value, Failure>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

#[derive(Clone, Debug)]
pub struct Failure {
    pub kind: &'static str,
    pub message: Value,
    pub process_exited: bool,
}

impl Failure {
    pub fn text(kind: &'static str, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: Value::String(message.into()),
            process_exited: false,
        }
    }

    pub fn plain(message: impl Into<String>) -> Self {
        Self::text("failed", message)
    }

    pub fn localized(kind: &'static str, key: &str, params: Value) -> Self {
        Self {
            kind,
            message: localized(key, params),
            process_exited: false,
        }
    }

    pub fn thread(kind: &'static str, thread_id: &str) -> Self {
        Self::text(kind, thread_id)
    }

    pub fn of_kind(mut self, kind: &'static str) -> Self {
        self.kind = kind;
        self
    }

    pub fn message_text(&self) -> String {
        self.message.as_str().unwrap_or_default().to_string()
    }

    fn wire(&self) -> Value {
        json!({ "kind": self.kind, "message": self.message })
    }
}

pub fn localized(key: &str, params: Value) -> Value {
    json!({ "key": key, "params": params })
}

pub fn connect(output: mpsc::UnboundedSender<String>) {
    let _ = OUTPUT.set(output);
}

pub fn line_text(value: &Value) -> String {
    value
        .to_string()
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029")
}

fn send(value: &Value) {
    if let Some(output) = OUTPUT.get() {
        let _ = output.send(line_text(value));
    }
}

pub fn reply(id: Option<u64>, outcome: Result<Value, Failure>) {
    let Some(id) = id else { return };
    send(&match outcome {
        Ok(result) => json!({ "id": id, "result": { "value": result } }),
        Err(failure) => json!({ "id": id, "result": { "failure": failure.wire() } }),
    });
}

pub fn notify(method: &str, params: Value) {
    send(&json!({ "event": "notification", "params": { "method": method, "params": params } }));
}

pub fn log(level: &str, message: &str, fields: Value) {
    notify(
        "openbot/claude/log",
        json!({ "level": level, "message": message, "fields": fields }),
    );
}

pub fn warn(message: &str, fields: Value) {
    log("warn", message, fields);
}

pub fn exit(error: &Failure) {
    send(&json!({
        "event": "threadExit",
        "params": { "threadId": "", "error": error.wire() },
    }));
}

pub struct Callback {
    id: String,
    answer: oneshot::Receiver<Result<Value, Failure>>,
}

impl Callback {
    pub fn open(thread_id: &str, request: Value) -> Self {
        let id = NEXT_CALLBACK.fetch_add(1, Ordering::Relaxed).to_string();
        let (sender, answer) = oneshot::channel();
        if let Ok(mut callbacks) = CALLBACKS.lock() {
            callbacks.insert(id.clone(), sender);
        }
        send(&json!({
            "event": "callback",
            "params": { "callbackId": id, "threadId": thread_id, "request": request },
        }));
        Self { id, answer }
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub async fn answer(self) -> Result<Value, Failure> {
        self.answer
            .await
            .unwrap_or_else(|_| Err(Failure::plain("Claude session stopped.")))
    }
}

pub async fn ask(thread_id: &str, request: Value) -> Result<Value, Failure> {
    Callback::open(thread_id, request).answer().await
}

pub fn cancel(callback_id: &str) {
    notify(
        "openbot/claude/cancel",
        json!({ "callbackId": callback_id }),
    );
}

pub fn settle(params: &Value, failed: bool) {
    let Some(id) = params.get("callbackId").and_then(Value::as_str) else {
        return;
    };
    let Some(sender) = CALLBACKS
        .lock()
        .ok()
        .and_then(|mut callbacks| callbacks.remove(id))
    else {
        return;
    };
    let outcome = if failed {
        Err(Failure::plain(
            params
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("callback failed"),
        ))
    } else {
        Ok(params.get("result").cloned().unwrap_or(Value::Null))
    };
    let _ = sender.send(outcome);
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX)
        })
}

pub fn iso_now() -> String {
    let now = now_ms();
    let days = now.div_euclid(86_400_000);
    let millis = now.rem_euclid(86_400_000);
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        millis / 3_600_000,
        millis / 60_000 % 60,
        millis / 1_000 % 60,
        millis % 1_000
    )
}

fn random_bytes() -> [u8; 16] {
    let mut bytes = [0u8; 16];
    #[cfg(unix)]
    {
        use std::io::Read;
        if let Ok(mut source) = std::fs::File::open("/dev/urandom")
            && source.read_exact(&mut bytes).is_ok()
        {
            return bytes;
        }
    }
    use std::hash::{BuildHasher, Hasher};
    for chunk in bytes.chunks_mut(8) {
        let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
        hasher.write_u64(NEXT_CALLBACK.fetch_add(1, Ordering::Relaxed));
        chunk.copy_from_slice(&hasher.finish().to_le_bytes());
    }
    bytes
}

pub fn random_uuid() -> String {
    let mut bytes = random_bytes();
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..]
    )
}

pub fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

pub fn flag(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool) == Some(true)
}

pub fn strings(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

pub fn record(value: Option<&Value>) -> Map<String, Value> {
    value
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

pub fn required<'a>(params: &'a Value, key: &str) -> Result<&'a str, Failure> {
    text(params, key)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| Failure::plain(format!("{key} is required.")))
}
