use super::records::optional_text;
use crate::js_text::js_trim;
use regex::{Captures, Regex};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::LazyLock;

static FILE_MENTION: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"@\[([^\]\r\n]+)\]\(attachment:([^)\r\n]+)\)").ok());

fn new_mention(name: &str, id: &str, file: &Value) -> String {
    let name = Some(js_trim(name)).filter(|name| !name.is_empty()).unwrap_or("file");
    let new_name = optional_text(file, "name").unwrap_or(name);
    let new_id = optional_text(file, "id").unwrap_or(js_trim(id));
    format!("@[{new_name}](attachment:{new_id})")
}

pub fn with_new_files(text: &str, files_by_draft: &HashMap<&str, &Value>) -> String {
    let Some(mention) = FILE_MENTION.as_ref() else {
        return text.to_string();
    };
    let replaced = mention.replace_all(text, |found: &Captures| {
        let (name, id) = (&found[1], &found[2]);
        match files_by_draft.get(id).filter(|file| file.is_object()) {
            Some(file) => new_mention(name, id, file),
            None => name.to_string(),
        }
    });
    replaced.into_owned()
}
