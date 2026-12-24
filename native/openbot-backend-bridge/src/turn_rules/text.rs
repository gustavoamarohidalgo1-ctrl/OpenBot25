use crate::js_text::{is_js_space, list_field, text_field, utf16_slice};
use serde_json::{Map, Value, json};

const SENT_TEXT_LIMIT: usize = 500;
const NOTE_LINE_LIMIT: usize = 160;
const SAVED_STEPS_HEADING: &str = "Full tool results are unavailable. Verify the saved work.";
const SENT_HEADING: &str =
    "Messages that this turn already sent with openbot.send_message. Do not send them again:";

type Fields = Map<String, Value>;

fn record(value: &Value) -> Result<&Fields, String> {
    value.as_object().ok_or_else(|| "invalidRecord".to_string())
}

fn sent_line(value: &Value) -> Result<String, String> {
    let message = record(value)?;
    let recipients = list_field(message, "recipients")?
        .iter()
        .map(|recipient| {
            let recipient = record(recipient)?;
            Ok(format!(
                "{} ({})",
                text_field(recipient, "name")?,
                text_field(recipient, "id")?
            ))
        })
        .collect::<Result<Vec<_>, String>>()?
        .join(", ");
    let text = utf16_slice(text_field(message, "text")?, 0, SENT_TEXT_LIMIT);
    Ok(format!("- To {recipients}: {text}"))
}

pub fn recovered_work(input: &Fields) -> Result<Value, String> {
    let steps = text_field(input, "steps")?;
    let saved_steps = text_field(input, "savedSteps")?;
    let sent = list_field(input, "sent")?
        .iter()
        .map(sent_line)
        .collect::<Result<Vec<_>, _>>()?;
    let mut parts = Vec::new();
    if !steps.is_empty() {
        parts.push(steps.to_string());
    } else if !saved_steps.is_empty() {
        parts.push(format!("{SAVED_STEPS_HEADING}\n{saved_steps}"));
    }
    if !sent.is_empty() {
        parts.push(format!("{SENT_HEADING}\n{}", sent.join("\n")));
    }
    Ok(Value::String(parts.join("\n\n")))
}

fn note_line(text: &str) -> String {
    let single_line = text
        .split(is_js_space)
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    utf16_slice(&single_line, 0, NOTE_LINE_LIMIT)
}

fn cleaned(input: &Fields, key: &str) -> Result<Vec<String>, String> {
    list_field(input, key)?
        .iter()
        .map(|item| {
            item.as_str()
                .map(note_line)
                .ok_or_else(|| format!("invalidField:{key}"))
        })
        .collect()
}

pub fn note_lines(input: &Fields) -> Result<Value, String> {
    Ok(json!({
        "steps": cleaned(input, "steps")?,
        "files": cleaned(input, "files")?,
        "subagents": cleaned(input, "subagents")?,
    }))
}
