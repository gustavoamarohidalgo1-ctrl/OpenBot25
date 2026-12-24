use crate::base::{js_trim, js_trim_start};

const TAGS: [(&str, &str); 2] = [("<think>", "</think>"), ("<thinking>", "</thinking>")];

pub fn split_leading_thought(text: &str) -> Option<(String, String)> {
    let lead = js_trim_start(text);
    let (open, close) = TAGS.iter().find(|(open, _)| lead.starts_with(open))?;
    let (thought, answer) = lead[open.len()..].split_once(close)?;
    Some((
        js_trim(thought).to_owned(),
        js_trim_start(answer).to_owned(),
    ))
}
