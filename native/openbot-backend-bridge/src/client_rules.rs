#[path = "client_rules/muse.rs"]
mod muse;
#[path = "client_rules/pi.rs"]
mod pi;

use crate::js_text::{input_fields, reply};
use serde_json::{Map, Value};

type Fields = Map<String, Value>;

pub fn run(request: Value) -> Result<Value, String> {
    let input = input_fields(&request)?;
    let value = match request.get("op").and_then(Value::as_str).unwrap_or("") {
        "clientRules.museFailureKey" => muse::failure_key(input)?,
        "clientRules.museHoldback" => muse::holdback(input)?,
        "clientRules.museItem" => muse::thread_item(input)?,
        "clientRules.museRedactionValues" => muse::redaction_values(input)?,
        "clientRules.museTurnFailure" => muse::turn_failure(input)?,
        "clientRules.piThreadArguments" => pi::thread_arguments(input)?,
        _ => return Err("unknownOperation".to_string()),
    };
    Ok(reply(value))
}
