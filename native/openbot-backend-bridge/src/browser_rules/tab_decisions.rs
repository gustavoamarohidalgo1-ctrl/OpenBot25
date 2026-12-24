use crate::js_text::{
    flag_field, list_field, number_field, optional_text, record_field, text_field,
};
use serde_json::{Map, Value, json};

const CURRENT_IMAGE_MS: f64 = 15_000.0;

pub fn next_active_tab(input: &Map<String, Value>) -> Result<Value, String> {
    let closed = text_field(input, "closedTabId")?;
    let opener = optional_text(input, "openerTabId")?;
    let open = list_field(input, "openTabIds")?;
    let order = list_field(input, "tabIds")?;
    let is_open = |id: &Value| open.contains(id);
    if let Some(opener) = opener.filter(|id| !id.is_empty()) {
        let opener = Value::from(opener);
        if is_open(&opener) {
            return Ok(opener);
        }
    }
    let at = order
        .iter()
        .position(|id| id.as_str() == Some(closed))
        .ok_or_else(|| "invalidField:closedTabId".to_string())?;
    let next = order[at + 1..].iter().find(|id| is_open(id));
    let previous = || order[..at].iter().rev().find(|id| is_open(id));
    Ok(next.or_else(previous).cloned().unwrap_or(Value::Null))
}

pub fn current_image(input: &Map<String, Value>) -> Result<Value, String> {
    let loading = flag_field(input, "loading")?;
    let same_url = flag_field(input, "sameUrl")?;
    if input.get("image").is_none_or(Value::is_null) {
        return Ok(Value::Bool(false));
    }
    let image = record_field(input, "image")?;
    let last_operation = number_field(input, "operations")? - 1.0;
    let age = number_field(input, "now")? - number_field(image, "taken")?;
    let current = number_field(image, "operation")? == last_operation && age < CURRENT_IMAGE_MS;
    Ok(Value::Bool(current && !loading && same_url))
}

pub fn script_end(input: &Map<String, Value>) -> Result<Value, String> {
    let status = text_field(input, "status")?;
    let crash_kept = status == "page_crashed" && !flag_field(input, "restorePending")?;
    let take_snapshot = flag_field(input, "finalSnapshot")?
        && !crash_kept
        && !matches!(status, "user_control" | "tab_closed" | "dialog");
    Ok(json!({ "crashKept": crash_kept, "takeSnapshot": take_snapshot }))
}
