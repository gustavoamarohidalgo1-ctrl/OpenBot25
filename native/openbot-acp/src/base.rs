use serde_json::{Map, Value, json};
use std::cell::{Cell, RefCell};
use std::future::Future;
use std::rc::Rc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::Notify;

pub type Rec = Map<String, Value>;

const ENVELOPE_DEPTH: usize = 4;
pub const FRAME_REFUSED: &str = "Native operation is unavailable.";

pub fn now_ms() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as f64)
        .unwrap_or(0.0)
}

pub fn uuid() -> String {
    let mut bytes = [0u8; 16];
    if getrandom::getrandom(&mut bytes).is_err() {
        std::process::abort();
    }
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

pub fn text_of<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

pub fn owned_text(value: &Value, key: &str) -> Option<String> {
    text_of(value, key).map(str::to_owned)
}

pub fn flag_of(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool) == Some(true)
}

pub fn number_of(value: &Value, key: &str) -> Option<f64> {
    value.get(key).and_then(Value::as_f64)
}

pub fn array_of(value: &Value, key: &str) -> Vec<Value> {
    value
        .get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

pub fn strings_of(value: &Value, key: &str) -> Vec<String> {
    array_of(value, key)
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

pub fn record_of(value: &Value, key: &str) -> Option<Rec> {
    value.get(key).and_then(Value::as_object).cloned()
}

pub fn record(value: Value) -> Rec {
    match value {
        Value::Object(fields) => fields,
        _ => Rec::new(),
    }
}

pub fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

pub fn utf16_from(text: &str, start: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().skip(start).collect();
    String::from_utf16_lossy(&units)
}

pub fn utf16_until(text: &str, end: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().take(end).collect();
    String::from_utf16_lossy(&units)
}

pub fn js_trim(text: &str) -> &str {
    text.trim_matches(|ch: char| ch == '\u{feff}' || (ch != '\u{0085}' && ch.is_whitespace()))
}

pub fn js_trim_start(text: &str) -> &str {
    text.trim_start_matches(|ch: char| ch == '\u{feff}' || (ch != '\u{0085}' && ch.is_whitespace()))
}

pub fn js_round(value: f64) -> i64 {
    (value + 0.5).floor() as i64
}

pub fn js_number_text(value: &Value) -> String {
    match value.as_f64() {
        Some(number) if number.fract() == 0.0 && number.abs() < 1e15 => {
            format!("{}", number as i64)
        }
        _ => value.to_string(),
    }
}

pub fn merged(base: Value, extra: Value) -> Value {
    let mut fields = record(base);
    fields.extend(record(extra));
    Value::Object(fields)
}

#[derive(Default)]
pub struct Bag(RefCell<Rec>);

impl Bag {
    pub fn new(value: Value) -> Self {
        Bag(RefCell::new(record(value)))
    }
    pub fn get(&self, key: &str) -> Value {
        self.0.borrow().get(key).cloned().unwrap_or(Value::Null)
    }
    pub fn text(&self, key: &str) -> Option<String> {
        self.0
            .borrow()
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_owned)
    }
    pub fn string(&self, key: &str) -> String {
        self.text(key).unwrap_or_default()
    }
    pub fn flag(&self, key: &str) -> bool {
        self.0.borrow().get(key).and_then(Value::as_bool) == Some(true)
    }
    pub fn number(&self, key: &str) -> f64 {
        self.0
            .borrow()
            .get(key)
            .and_then(Value::as_f64)
            .unwrap_or(0.0)
    }
    pub fn is_null(&self, key: &str) -> bool {
        self.0.borrow().get(key).is_none_or(Value::is_null)
    }
    pub fn set(&self, key: &str, value: impl Into<Value>) {
        self.0.borrow_mut().insert(key.to_owned(), value.into());
    }
    pub fn count(&self, key: &str) -> usize {
        self.with(key, |value| match value {
            Value::Array(items) => items.len(),
            Value::Object(fields) => fields.len(),
            Value::String(text) => utf16_len(text),
            _ => 0,
        })
    }
    pub fn with<T>(&self, key: &str, read: impl FnOnce(&Value) -> T) -> T {
        read(self.0.borrow().get(key).unwrap_or(&Value::Null))
    }
    pub fn edit<T>(&self, key: &str, change: impl FnOnce(&mut Value) -> T) -> T {
        change(
            self.0
                .borrow_mut()
                .entry(key.to_owned())
                .or_insert(Value::Null),
        )
    }
    pub fn push(&self, key: &str, value: Value) {
        self.edit(key, |held| match held {
            Value::Array(items) => items.push(value),
            other => *other = Value::Array(vec![value]),
        });
    }
    pub fn entry(&self, key: &str, name: &str) -> Value {
        self.with(key, |held| held.get(name).cloned().unwrap_or(Value::Null))
    }
    pub fn has_entry(&self, key: &str, name: &str) -> bool {
        self.with(key, |held| held.get(name).is_some())
    }
    pub fn put_entry(&self, key: &str, name: &str, value: Value) {
        self.edit(key, |held| {
            if !held.is_object() {
                *held = Value::Object(Rec::new());
            }
            if let Some(fields) = held.as_object_mut() {
                fields.insert(name.to_owned(), value);
            }
        });
    }
    pub fn drop_entry(&self, key: &str, name: &str) -> Option<Value> {
        self.edit(key, |held| {
            held.as_object_mut()
                .and_then(|fields| fields.shift_remove(name))
        })
    }
    pub fn all(&self) -> Value {
        Value::Object(self.0.borrow().clone())
    }
    pub fn pick(&self, keys: &[&str]) -> Value {
        let held = self.0.borrow();
        Value::Object(
            keys.iter()
                .map(|key| {
                    (
                        (*key).to_owned(),
                        held.get(*key).cloned().unwrap_or(Value::Null),
                    )
                })
                .collect(),
        )
    }
    pub fn merge(&self, value: Value) {
        self.0.borrow_mut().extend(record(value));
    }
}

#[derive(Clone, Default)]
pub struct Signal(Rc<SignalState>);

#[derive(Default)]
struct SignalState {
    fired: Cell<bool>,
    reason: RefCell<Option<String>>,
    notify: Notify,
}

impl Signal {
    pub fn fire(&self) {
        self.fire_with(None);
    }
    pub fn fire_with(&self, reason: Option<&str>) {
        if self.0.fired.replace(true) {
            return;
        }
        *self.0.reason.borrow_mut() = reason.map(str::to_owned);
        self.0.notify.notify_waiters();
    }
    pub fn fired(&self) -> bool {
        self.0.fired.get()
    }
    pub fn reason(&self) -> Option<String> {
        self.0.reason.borrow().clone()
    }
    pub async fn wait(&self) {
        loop {
            let notified = self.0.notify.notified();
            if self.fired() {
                return;
            }
            notified.await;
        }
    }
    pub fn same(&self, other: &Signal) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

pub struct Settled<T>(Rc<SettledState<T>>);

struct SettledState<T> {
    value: RefCell<Option<T>>,
    signal: Signal,
}

impl<T> Clone for Settled<T> {
    fn clone(&self) -> Self {
        Settled(self.0.clone())
    }
}

impl<T: Clone> Settled<T> {
    pub fn new() -> Self {
        Settled(Rc::new(SettledState {
            value: RefCell::new(None),
            signal: Signal::default(),
        }))
    }
    pub fn done(&self, value: T) {
        if self.0.signal.fired() {
            return;
        }
        *self.0.value.borrow_mut() = Some(value);
        self.0.signal.fire();
    }
    pub fn peek(&self) -> Option<T> {
        self.0.value.borrow().clone()
    }
    pub async fn wait(&self) -> T {
        loop {
            self.0.signal.wait().await;
            if let Some(value) = self.peek() {
                return value;
            }
        }
    }
    pub fn same(&self, other: &Settled<T>) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

pub async fn sleep_ms(duration: f64) {
    tokio::time::sleep(Duration::from_secs_f64((duration / 1000.0).clamp(0.0, 1e9))).await;
}

pub async fn within<T>(duration: f64, work: impl Future<Output = T>) -> Option<T> {
    tokio::time::timeout(
        Duration::from_secs_f64((duration / 1000.0).clamp(0.0, 1e9)),
        work,
    )
    .await
    .ok()
}

pub async fn each<F: Future>(work: Vec<F>) -> Vec<F::Output> {
    let mut pinned: Vec<_> = work
        .into_iter()
        .map(|item| (Box::pin(item), None))
        .collect();
    std::future::poll_fn(move |context| {
        let mut ready = true;
        for (item, output) in pinned.iter_mut() {
            if output.is_none() {
                match item.as_mut().poll(context) {
                    std::task::Poll::Ready(value) => *output = Some(value),
                    std::task::Poll::Pending => ready = false,
                }
            }
        }
        if ready {
            std::task::Poll::Ready(
                pinned
                    .iter_mut()
                    .filter_map(|(_, output)| output.take())
                    .collect(),
            )
        } else {
            std::task::Poll::Pending
        }
    })
    .await
}

#[derive(Clone, Debug, PartialEq)]
pub struct Fault {
    pub kind: &'static str,
    pub message: String,
    pub code: Option<i64>,
    pub data: Option<Value>,
    pub held: Option<u64>,
    pub extra: Value,
}

pub type Outcome<T> = Result<T, Fault>;

impl Fault {
    pub fn new(kind: &'static str, message: impl Into<String>) -> Self {
        Fault {
            kind,
            message: message.into(),
            code: None,
            data: None,
            held: None,
            extra: Value::Null,
        }
    }
    pub fn text(message: impl Into<String>) -> Self {
        Fault::new("error", message)
    }
    pub fn timeout(message: impl Into<String>) -> Self {
        Fault::new("timeout", message)
    }
    pub fn rpc(code: i64, message: impl Into<String>, data: Option<Value>) -> Self {
        Fault {
            code: Some(code),
            data,
            ..Fault::new("rpc", message)
        }
    }
    pub fn with(mut self, extra: Value) -> Self {
        self.extra = extra;
        self
    }
    pub fn shown(&self) -> String {
        let name = match self.kind {
            "text" => return self.message.clone(),
            "rpc" => "RequestError",
            "missingSession" => "MissingAcpSessionError",
            "processExit" => "AgentProcessExitError",
            "modelNotOffered" => "ProviderModelNotOfferedError",
            "modelsNotLoaded" => "SessionModelsNotLoadedError",
            _ => "Error",
        };
        if self.message.is_empty() {
            name.to_owned()
        } else {
            format!("{name}: {}", self.message)
        }
    }
    pub fn is(&self, kind: &str) -> bool {
        self.kind == kind
    }
    pub fn is_rpc(&self) -> bool {
        self.kind == "rpc"
    }
    pub fn wire(&self) -> Value {
        json!({
            "kind": self.kind,
            "message": self.message,
            "code": self.code,
            "data": { "data": self.data, "hasData": self.data.is_some(), "held": self.held, "extra": self.extra },
        })
    }
}

pub fn read_json(line: &[u8]) -> Option<Value> {
    if let Ok(value) = serde_json::from_slice(line) {
        return Some(value);
    }
    serde_json::from_str(&paired_escapes(&String::from_utf8_lossy(line))).ok()
}

pub fn read_envelope(line: &[u8]) -> Option<Value> {
    let mut kept = Vec::new();
    let (mut depth, mut quoted, mut escaped) = (0usize, false, false);
    for byte in line {
        let opens = !quoted && matches!(byte, b'{' | b'[');
        depth += usize::from(opens);
        if opens && depth == ENVELOPE_DEPTH + 1 {
            kept.extend_from_slice(b"null");
        }
        if depth <= ENVELOPE_DEPTH {
            kept.push(*byte);
        }
        if !quoted && matches!(byte, b'}' | b']') {
            depth = depth.saturating_sub(1);
        }
        quoted ^= *byte == b'"' && !escaped;
        escaped = quoted && *byte == b'\\' && !escaped;
    }
    read_json(&kept).filter(Value::is_object)
}

fn paired_escapes(text: &str) -> String {
    let unit = |at: usize| {
        let digits = text
            .get(at + 2..at + 6)
            .filter(|_| text[at..].starts_with("\\u"))?;
        u16::from_str_radix(digits, 16).ok()
    };
    let mut out = String::with_capacity(text.len());
    let (mut kept, mut at) = (0, 0);
    while let Some(found) = text[at..].find('\\') {
        let start = at + found;
        let high = unit(start).filter(|unit| (0xd800..0xe000).contains(unit));
        let Some(first) = high else {
            at = start + 1 + text[start + 1..].chars().next().map_or(0, char::len_utf8);
            continue;
        };
        if first < 0xdc00
            && text.is_char_boundary(start + 6)
            && unit(start + 6).is_some_and(|unit| (0xdc00..0xe000).contains(&unit))
        {
            at = start + 12;
            continue;
        }
        out.push_str(&text[kept..start]);
        out.push('\u{fffd}');
        kept = start + 6;
        at = kept;
    }
    out.push_str(&text[kept..]);
    out
}
