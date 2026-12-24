#[path = "browser_rules/tab_decisions.rs"]
mod tab_decisions;
#[path = "browser_rules/tool_tabs.rs"]
mod tool_tabs;

use crate::js_text::{input_fields, reply};
use serde_json::Value;

pub fn run(request: Value) -> Result<Value, String> {
    let input = input_fields(&request)?;
    let value = match request.get("op").and_then(Value::as_str).unwrap_or("") {
        "browserRules.toolTabs" => tool_tabs::tool_tabs(input)?,
        "browserRules.nextActiveTab" => tab_decisions::next_active_tab(input)?,
        "browserRules.currentImage" => tab_decisions::current_image(input)?,
        "browserRules.scriptEnd" => tab_decisions::script_end(input)?,
        _ => return Err("unknownOperation".to_string()),
    };
    Ok(reply(value))
}
