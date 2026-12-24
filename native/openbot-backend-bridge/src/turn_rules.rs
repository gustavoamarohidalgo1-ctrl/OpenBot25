#[path = "turn_rules/outcome.rs"]
mod outcome;
#[path = "turn_rules/text.rs"]
mod text;

use crate::js_text::{input_fields, reply};
use serde_json::Value;

pub fn run(request: Value) -> Result<Value, String> {
    let input = input_fields(&request)?;
    let value = match request.get("op").and_then(Value::as_str).unwrap_or("") {
        "turnRules.recoveredWork" => text::recovered_work(input)?,
        "turnRules.noteLines" => text::note_lines(input)?,
        "turnRules.deliveryOutcome" => outcome::delivery_outcome(input)?,
        "turnRules.endNotice" => outcome::end_notice(input)?,
        "turnRules.restartNote" => outcome::restart_note(input)?,
        _ => return Err("unknownOperation".to_string()),
    };
    Ok(reply(value))
}
