use crate::js_text::{list_field, number_field, number_value, optional_text, record_field};
use serde_json::{Map, Value, json};

const SHIFT_MASK: i64 = 8;

struct Modifier<'a> {
    name: &'a str,
    key_code: i64,
    mask: i64,
}

fn modifier(value: &Value) -> Result<Modifier<'_>, String> {
    let name = value.as_str().unwrap_or("");
    let (key_code, mask) = match name {
        "Alt" => (18, 1),
        "Control" => (17, 2),
        "Meta" => (91, 4),
        "Shift" => (16, SHIFT_MASK),
        _ => return Err("invalidField:modifierNames".to_string()),
    };
    Ok(Modifier {
        name,
        key_code,
        mask,
    })
}

fn modifier_event(kind: &str, modifier: &Modifier, modifiers: i64) -> Value {
    json!({
        "type": kind,
        "key": modifier.name,
        "code": format!("{}Left", modifier.name),
        "windowsVirtualKeyCode": modifier.key_code,
        "modifiers": modifiers,
    })
}

fn key_event(kind: &str, key_info: &Map<String, Value>, modifiers: f64) -> Map<String, Value> {
    let mut event = Map::new();
    event.insert("type".to_string(), Value::from(kind));
    event.extend(key_info.clone());
    event.insert("modifiers".to_string(), number_value(modifiers));
    event
}

fn step(event: Value, change: &str, release: Value) -> Value {
    json!({ "event": event, "change": change, "release": release })
}

pub fn shortcut_events(input: &Map<String, Value>) -> Result<Value, String> {
    let key_info = record_field(input, "keyInfo")?;
    let modifiers = number_field(input, "modifiers")?;
    let mut steps = Vec::new();
    let mut held = 0;
    for value in list_field(input, "modifierNames")? {
        let modifier = modifier(value)?;
        held |= modifier.mask;
        steps.push(step(
            modifier_event("rawKeyDown", &modifier, held),
            "press",
            modifier_event("keyUp", &modifier, 0),
        ));
    }
    let key_up = Value::Object(key_event("keyUp", key_info, modifiers));
    steps.push(step(
        Value::Object(key_event("rawKeyDown", key_info, modifiers)),
        "press",
        key_up.clone(),
    ));
    let types_text = modifiers == 0.0 || modifiers == SHIFT_MASK as f64;
    if let Some(character) = optional_text(input, "character")?.filter(|_| types_text) {
        let mut event = key_event("char", key_info, modifiers);
        event.insert("text".to_string(), Value::from(character));
        steps.push(step(Value::Object(event), "none", Value::Null));
    }
    steps.push(step(key_up, "release", Value::Null));
    Ok(Value::Array(steps))
}
