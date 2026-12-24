use super::Fields;
use crate::js_text::{flag_field, list_field, optional_text, text_field};
use serde_json::Value;

pub fn thread_arguments(input: &Fields) -> Result<Value, String> {
    let mut arguments: Vec<Value> = Vec::new();
    let mut add = |values: &[&str]| arguments.extend(values.iter().copied().map(Value::from));
    if let Some(path) = optional_text(input, "sessionFile")? {
        add(&["--session", path]);
    }
    if let Some(path) = optional_text(input, "keyExtensionPath")? {
        add(&["--extension", path]);
    }
    if flag_field(input, "profileGeneration")? {
        add(&["--no-tools"]);
        if !flag_field(input, "withExtensions")? {
            add(&["--no-extensions"]);
        }
        add(&["--no-mcp"]);
    } else {
        add(&["--extension", text_field(input, "extensionPath")?]);
        for argument in list_field(input, "windowsArguments")? {
            add(&[argument.as_str().ok_or("invalidField:windowsArguments")?]);
        }
    }
    if let Some(path) = optional_text(input, "instructionsPath")? {
        add(&["--append-system-prompt", path]);
    }
    Ok(Value::Array(arguments))
}
