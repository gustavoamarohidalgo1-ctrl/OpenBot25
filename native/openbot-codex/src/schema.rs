use serde_json::{Map, Value};

const TURN_CONTEXT_FIELDS: [&str; 4] = [
    "memoryContext",
    "sectionTeammates",
    "savedLogins",
    "turnStyleReminder",
];

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct TurnKey {
    pub thread: String,
    pub turn: String,
}

impl TurnKey {
    pub fn new(thread: &str, turn: &str) -> Self {
        TurnKey {
            thread: thread.to_owned(),
            turn: turn.to_owned(),
        }
    }

    pub fn of(params: &Value) -> Option<Self> {
        let turn = text(params, "turnId").or_else(|| nested_text(params, "turn", "id"))?;
        Some(TurnKey::new(text(params, "threadId")?, turn))
    }
}

pub fn text<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key)?.as_str()
}

pub fn nested_text<'a>(value: &'a Value, record: &str, key: &str) -> Option<&'a str> {
    text(value.get(record)?, key)
}

pub fn input_text(content: Option<&Value>) -> String {
    let parts = content.and_then(Value::as_array).into_iter().flatten();
    let texts: Vec<&str> = parts
        .filter(|part| text(part, "type") == Some("text"))
        .filter_map(|part| text(part, "text"))
        .collect();
    texts.join("\n")
}

pub fn js_trim(text: &str) -> &str {
    text.trim_matches(|character: char| {
        character == '\u{feff}' || (character != '\u{85}' && character.is_whitespace())
    })
}

pub fn wire_params(method: &str, params: Option<Value>) -> Option<Value> {
    if !matches!(method, "thread/start" | "thread/resume") {
        return params;
    }
    let mut fields = match params {
        Some(Value::Object(fields)) => fields,
        _ => Map::new(),
    };
    fields.retain(|key, _| !TURN_CONTEXT_FIELDS.contains(&key.as_str()));
    if method == "thread/resume" {
        fields.insert("excludeTurns".to_owned(), Value::Bool(true));
    }
    Some(Value::Object(fields))
}

pub fn is_rpc_message(message: &Value) -> bool {
    match message.get("method") {
        Some(method) => method.is_string(),
        None => {
            is_request_id(message.get("id"))
                && (message.get("result").is_some() || message.get("error").is_some())
        }
    }
}

pub fn is_request_id(id: Option<&Value>) -> bool {
    id.is_some_and(|id| id.is_string() || id.is_number())
}
