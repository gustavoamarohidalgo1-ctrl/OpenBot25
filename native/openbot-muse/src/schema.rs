use crate::failure::Failure;
use serde_json::{Map, Value, json};

const LARGEST_INTEGER: f64 = 9_007_199_254_740_991.0;
const DEFAULT_EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
const PROVIDER: &str = "meta";

type Fields = Map<String, Value>;

pub fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key)?.as_str()
}

pub fn integer(value: &Value) -> Option<i64> {
    value
        .as_f64()
        .filter(|number| number.fract() == 0.0 && number.abs() <= LARGEST_INTEGER)
        .map(|number| number as i64)
}

fn optional(fields: &Fields, key: &str, accepts: impl Fn(&Value) -> bool) -> bool {
    fields.get(key).is_none_or(accepts)
}

fn filled(value: &Value) -> bool {
    value.as_str().is_some_and(|text| !text.is_empty())
}

fn texts(value: &Value) -> bool {
    value
        .as_array()
        .is_some_and(|items| items.iter().all(Value::is_string))
}

fn whole(value: &Value) -> bool {
    integer(value).is_some()
}

fn item_valid(item: &Value) -> bool {
    let Some(fields) = item.as_object() else {
        return false;
    };
    fields.get("itemId").is_some_and(filled)
        && fields.get("kind").is_some_and(filled)
        && fields.get("revision").is_some_and(whole)
        && fields.get("status").is_some_and(Value::is_string)
        && optional(fields, "turnId", |id| id.is_null() || id.is_string())
        && optional(fields, "summary", texts)
        && optional(fields, "exitCode", whole)
        && [
            "text",
            "tool",
            "args",
            "visibleOutput",
            "commandText",
            "failureReason",
            "outcome",
        ]
        .iter()
        .all(|key| optional(fields, key, Value::is_string))
}

pub struct Item<'a> {
    pub value: &'a Value,
    pub id: &'a str,
    pub kind: &'a str,
    pub status: &'a str,
    pub revision: i64,
}

impl<'a> Item<'a> {
    pub fn decode(value: &'a Value) -> Result<Self, Failure> {
        if !item_valid(value) {
            return Err(Failure::invalid_protocol());
        }
        Ok(Item {
            value,
            id: text(value, "itemId").unwrap_or_default(),
            kind: text(value, "kind").unwrap_or_default(),
            status: text(value, "status").unwrap_or_default(),
            revision: value.get("revision").and_then(integer).unwrap_or(0),
        })
    }

    pub fn in_event(params: &'a Value) -> Result<Self, Failure> {
        Item::decode(params.get("item").unwrap_or(&Value::Null))
    }

    pub fn turn_id(&self) -> Option<&'a str> {
        text(self.value, "turnId").filter(|id| !id.is_empty())
    }

    pub fn running(&self) -> bool {
        self.status == "inProgress"
    }

    pub fn shown(&self) -> Value {
        let mut texts = Fields::new();
        texts.insert(
            "tool".to_string(),
            Value::from(text(self.value, "tool").unwrap_or(self.kind)),
        );
        for (key, field) in [
            ("text", "text"),
            ("args", "args"),
            ("output", "visibleOutput"),
            ("commandText", "commandText"),
            ("failureReason", "failureReason"),
        ] {
            if let Some(content) = text(self.value, field) {
                texts.insert(key.to_string(), Value::from(content));
            }
        }
        let summary = self.value.get("summary").and_then(Value::as_array);
        for (index, part) in summary.into_iter().flatten().enumerate() {
            texts.insert(format!("summary.{index}"), part.clone());
        }
        json!({
            "id": self.id,
            "kind": self.kind,
            "status": self.status,
            "exitCode": self.value.get("exitCode"),
            "texts": texts,
        })
    }
}

pub fn session_history<'a>(
    value: &'a Value,
    session_id: &str,
    other_session: &'static str,
) -> Result<Option<&'a Value>, Failure> {
    let id = value
        .get("session")
        .and_then(|session| text(session, "sessionId"))
        .filter(|id| !id.is_empty())
        .ok_or_else(Failure::invalid_protocol)?;
    let history = value.get("history");
    if !history.is_none_or(history_valid) {
        return Err(Failure::invalid_protocol());
    }
    if id != session_id {
        return Err(Failure::known(other_session));
    }
    Ok(history)
}

fn items_valid(items: &Value) -> bool {
    items
        .as_array()
        .is_some_and(|items| items.iter().all(item_valid))
}

fn snapshot_items(snapshot: &Value) -> Option<&Value> {
    snapshot.get("state")?.get("items")
}

fn history_valid(history: &Value) -> bool {
    text(history, "mode").is_some()
        && history
            .get("items")
            .is_some_and(|items| items.is_null() || items_valid(items))
        && history.get("snapshot").is_some_and(|snapshot| {
            snapshot.is_null()
                || (snapshot.get("schemaVersion").is_some_and(whole)
                    && snapshot_items(snapshot).is_some_and(items_valid))
        })
}

pub fn ready_items(history: &Value) -> Option<&Vec<Value>> {
    let items = history.get("items").and_then(Value::as_array);
    let snapshot = history.get("snapshot").filter(|snapshot| {
        text(history, "mode") == Some("snapshot")
            && snapshot.get("schemaVersion").and_then(integer) == Some(1)
    });
    items.or_else(|| snapshot_items(snapshot?)?.as_array())
}

pub struct Event<'a> {
    pub method: &'a str,
    pub params: &'a Value,
}

pub struct Page<'a> {
    pub events: Vec<Event<'a>>,
    pub next_cursor: Option<&'a str>,
}

impl<'a> Page<'a> {
    pub fn decode(value: &'a Value) -> Result<Self, Failure> {
        Page::read(value).ok_or_else(Failure::invalid_protocol)
    }

    fn read(value: &'a Value) -> Option<Self> {
        let next_cursor = value.get("nextCursor")?;
        if !next_cursor.is_null() && !next_cursor.is_string() {
            return None;
        }
        let mut events = Vec::new();
        for event in value.get("events")?.as_array()? {
            events.push(Event {
                method: text(event, "method")?,
                params: event.get("params").filter(|params| params.is_object())?,
            });
        }
        Some(Page {
            events,
            next_cursor: next_cursor.as_str().filter(|cursor| !cursor.is_empty()),
        })
    }
}

pub struct Terminal {
    pub turn_id: String,
    pub failed: bool,
    pub status: &'static str,
    pub message: Option<String>,
    pub unexplained: bool,
}

impl Terminal {
    pub fn decode(params: &Value) -> Result<Self, Failure> {
        Terminal::read(params).ok_or_else(Failure::invalid_protocol)
    }

    fn read(params: &Value) -> Option<Self> {
        let terminal = text(params, "terminal")?;
        let reason = optional_text(params, "reason")?;
        let error = match params.get("error") {
            None => None,
            Some(error) => Some(text(error, "message")?),
        };
        Some(Terminal {
            turn_id: text(params, "turnId")?.to_owned(),
            failed: terminal == "failed",
            status: match terminal {
                "completed" => "completed",
                "cancelled" => "interrupted",
                _ => "failed",
            },
            message: error.or(reason).map(str::to_owned),
            unexplained: error.is_none() && reason.is_none_or(str::is_empty),
        })
    }
}

fn optional_text<'a>(value: &'a Value, key: &str) -> Option<Option<&'a str>> {
    match value.get(key) {
        None => Some(None),
        Some(field) => field.as_str().map(Some),
    }
}

pub fn usage(params: &Value) -> Result<Value, Failure> {
    let counts = params.get("cumulative").unwrap_or(&Value::Null);
    let required = |key: &str| counts.get(key).filter(|count| count.is_number());
    let cached = |key: &str| match counts.get(key) {
        None => Some(Value::from(0)),
        Some(count) => count.is_number().then(|| count.clone()),
    };
    let decode = || {
        required("totalTokens")?;
        Some(json!({
            "turnId": text(params, "turnId")?,
            "usage": {
                "inputTokens": required("promptTokens")?,
                "outputTokens": required("outputTokens")?,
                "cachedReadTokens": cached("cacheReadTokens")?,
                "cachedWriteTokens": cached("cacheWriteTokens")?,
            },
        }))
    };
    decode().ok_or_else(Failure::invalid_protocol)
}

pub fn models(catalog: &Value) -> Result<Value, Failure> {
    let rows = model_rows(catalog).ok_or_else(Failure::invalid_protocol)?;
    if text(catalog, "providerId") != Some(PROVIDER) {
        return Err(Failure::known("museUnexpectedProvider"));
    }
    Ok(json!({ "data": rows.into_iter().flatten().collect::<Vec<Value>>() }))
}

fn model_rows(catalog: &Value) -> Option<Vec<Option<Value>>> {
    text(catalog, "providerId")?;
    catalog
        .get("models")?
        .as_array()?
        .iter()
        .map(model_row)
        .collect()
}

fn model_row(row: &Value) -> Option<Option<Value>> {
    let provider = text(row, "providerId")?;
    let efforts = match row.get("variants") {
        None => DEFAULT_EFFORTS.map(Value::from).to_vec(),
        Some(Value::String(unknown)) if unknown == "unknown" => {
            DEFAULT_EFFORTS.map(Value::from).to_vec()
        }
        Some(variants) if texts(variants) => variants.as_array()?.clone(),
        Some(_) => return None,
    };
    let shown = json!({
        "model": text(row, "modelId")?,
        "displayName": text(row, "displayLabel")?,
        "defaultReasoningEffort": optional_text(row, "defaultReasoningEffort")?.unwrap_or("high"),
        "supportedReasoningEfforts": efforts
            .into_iter()
            .map(|effort| json!({ "reasoningEffort": effort }))
            .collect::<Vec<Value>>(),
    });
    Some((provider == PROVIDER).then_some(shown))
}
