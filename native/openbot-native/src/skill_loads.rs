use crate::utf16_text::utf16_len;
use serde_json::{Map, Value};
use std::collections::BTreeSet;
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

const READ_WORDS: [&str; 12] = [
    "cat",
    "sed",
    "head",
    "tail",
    "nl",
    "bat",
    "less",
    "more",
    "awk",
    "type",
    "Get-Content",
    "gc",
];

fn is_space(ch: char) -> bool {
    matches!(ch, ' ' | '\t' | '\n' | '\x0b' | '\x0c' | '\r')
}

fn excluded(ch: char) -> bool {
    is_space(ch) || matches!(ch, '"' | '\'' | '`' | ';' | '|' | '&' | '<' | '>' | '(' | ')')
}

fn boundary_before(chars: &[char], position: usize) -> bool {
    if position == 0 {
        return true;
    }
    let previous = chars[position - 1];
    is_space(previous) || matches!(previous, ';' | '&' | '|' | '(' | '\'' | '"')
}

fn split_commands(line: &str) -> Vec<String> {
    let chars: Vec<char> = line.chars().collect();
    let mut segments = Vec::new();
    let mut current = String::new();
    let mut index = 0usize;
    while index < chars.len() {
        let ch = chars[index];
        if (ch == '&' || ch == '|') && index + 1 < chars.len() && chars[index + 1] == ch {
            segments.push(std::mem::take(&mut current));
            index += 2;
            continue;
        }
        if ch == ';' || ch == '|' || ch == '\n' {
            segments.push(std::mem::take(&mut current));
            index += 1;
            continue;
        }
        current.push(ch);
        index += 1;
    }
    segments.push(current);
    segments
}

fn read_command_test(command: &str) -> bool {
    let chars: Vec<char> = command.chars().collect();
    for position in 0..chars.len() {
        if !boundary_before(&chars, position) {
            continue;
        }
        let rest: String = chars[position..].iter().collect();
        for word in READ_WORDS {
            if let Some(after) = rest.strip_prefix(word)
                && after.chars().next().is_some_and(is_space)
            {
                return true;
            }
        }
    }
    false
}

fn sed_in_place_test(command: &str) -> bool {
    let chars: Vec<char> = command.chars().collect();
    for position in 0..chars.len() {
        if !boundary_before(&chars, position) {
            continue;
        }
        let rest: String = chars[position..].iter().collect();
        let Some(after_sed) = rest.strip_prefix("sed") else {
            continue;
        };
        let mut after_chars = after_sed.chars();
        match after_chars.next() {
            Some(ch) if is_space(ch) => {}
            _ => continue,
        }
        let tail_chars: Vec<char> = after_chars.collect();
        for dash_index in 0..tail_chars.len() {
            if tail_chars[dash_index] != '-' {
                continue;
            }
            if dash_index > 0 && !is_space(tail_chars[dash_index - 1]) {
                continue;
            }
            let after_dash: String = tail_chars[dash_index + 1..].iter().collect();
            if after_dash.starts_with("-in-place") {
                return true;
            }
            let letter_run: String = after_dash
                .chars()
                .take_while(|ch| ch.is_ascii_alphabetic())
                .collect();
            if letter_run.contains('i') {
                return true;
            }
        }
    }
    false
}

fn shown_file_commands(line: &str) -> Vec<String> {
    split_commands(line)
        .into_iter()
        .filter(|command| read_command_test(command) && !sed_in_place_test(command))
        .map(|command| match command.find('>') {
            Some(at) => command[..at].to_string(),
            None => command,
        })
        .collect()
}

fn skill_name_valid(skill: &str) -> bool {
    let mut chars = skill.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphanumeric() => {}
        _ => return false,
    }
    utf16_len(skill) <= 128 && chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
}

fn plugin_skill_name_valid(skill: &str) -> bool {
    let count = utf16_len(skill);
    if count == 0 || count > 128 {
        return false;
    }
    let Some((left, right)) = skill.split_once(':') else {
        return false;
    };
    let part_valid = |part: &str| {
        let mut chars = part.chars();
        matches!(chars.next(), Some(first) if first.is_ascii_alphanumeric())
            && chars.all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '_' | '-'))
    };
    part_valid(left) && part_valid(right)
}

fn skill_path_name(path: &str) -> Option<String> {
    let segments: Vec<&str> = path.split(['/', '\\']).collect();
    if segments.len() < 3 || *segments.last()? != "SKILL.md" {
        return None;
    }
    let name = segments[segments.len() - 2];
    let marker = segments[segments.len() - 3];
    if marker == "skills" && !name.is_empty() {
        Some(name.to_string())
    } else {
        None
    }
}

fn skill_file_matches(command: &str) -> Vec<(String, String)> {
    let chars: Vec<char> = command.chars().collect();
    let mut results = Vec::new();
    let mut position = 0usize;
    while position < chars.len() {
        let boundary = position == 0 || {
            let previous = chars[position - 1];
            is_space(previous) || matches!(previous, '"' | '\'' | '`' | ';' | '|' | '&' | '<' | '>' | '(' | ')' | '=')
        };
        if !boundary {
            position += 1;
            continue;
        }
        let mut matched: Option<(String, String, usize)> = None;
        let mut segment_start = position;
        loop {
            let rest: String = chars[segment_start..].iter().collect();
            if rest.starts_with("skills/") || rest.starts_with("skills\\") {
                let name_start = segment_start + 7;
                let mut name_end = name_start;
                while name_end < chars.len()
                    && !excluded(chars[name_end])
                    && chars[name_end] != '/'
                    && chars[name_end] != '\\'
                {
                    name_end += 1;
                }
                if name_end > name_start
                    && name_end < chars.len()
                    && (chars[name_end] == '/' || chars[name_end] == '\\')
                {
                    let tail: String = chars[name_end + 1..].iter().collect();
                    if tail.starts_with("SKILL.md") {
                        let end = name_end + 1 + "SKILL.md".len();
                        let follow_ok = chars
                            .get(end)
                            .is_none_or(|next| !(next.is_ascii_alphanumeric() || *next == '_' || *next == '.'));
                        if follow_ok {
                            let name: String = chars[name_start..name_end].iter().collect();
                            let full: String = chars[position..end].iter().collect();
                            matched = Some((name, full, end));
                            break;
                        }
                    }
                }
            }
            let mut next = segment_start;
            while next < chars.len() && !excluded(chars[next]) && chars[next] != '/' && chars[next] != '\\' {
                next += 1;
            }
            if next >= chars.len() || excluded(chars[next]) {
                break;
            }
            segment_start = next + 1;
            if segment_start >= chars.len() {
                break;
            }
        }
        match matched {
            Some((name, full, end)) => {
                results.push((name, full));
                position = end;
            }
            None => position += 1,
        }
    }
    results
}

fn get_string(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::to_string)
}

fn add_load(
    loads: &mut Vec<(String, Option<String>)>,
    seen: &mut BTreeSet<String>,
    skill: &str,
    path: Option<String>,
) {
    if skill_name_valid(skill) && seen.insert(skill.to_string()) {
        loads.push((skill.to_string(), path));
    }
}

fn skill_loads(item: &Value, file_paths: &[Value]) -> Vec<(String, Option<String>)> {
    if item.as_object().is_none() {
        return Vec::new();
    }
    let status = get_string(item, "status");
    if status.as_deref() == Some("failed") || status.as_deref() == Some("declined") {
        return Vec::new();
    }
    let item_type = get_string(item, "type").unwrap_or_default();
    let name = if item_type == "toolCall" {
        get_string(item, "name")
    } else {
        None
    };
    if name.as_deref() == Some("Skill") {
        let mut skill = get_string(item, "skill").unwrap_or_default();
        for prefix in ["openbot:", "agents:"] {
            if let Some(stripped) = skill.strip_prefix(prefix) {
                skill = stripped.to_string();
                break;
            }
        }
        return if skill_name_valid(&skill) || plugin_skill_name_valid(&skill) {
            vec![(skill, None)]
        } else {
            Vec::new()
        };
    }
    let mut loads: Vec<(String, Option<String>)> = Vec::new();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    if item_type == "commandExecution" || name.as_deref() == Some("Bash") {
        for command in shown_file_commands(&get_string(item, "command").unwrap_or_default()) {
            for (skill, full) in skill_file_matches(&command) {
                add_load(&mut loads, &mut seen, &skill, Some(full));
            }
        }
    } else if name.as_deref() == Some("Read")
        || (item_type == "toolCall" && get_string(item, "toolKind").as_deref() == Some("read"))
    {
        let mut paths: Vec<Value> = file_paths.to_vec();
        if let Some(arguments) = item.get("arguments").and_then(Value::as_object) {
            for value in arguments.values() {
                paths.push(value.clone());
            }
        }
        for path_value in &paths {
            let Some(path) = path_value.as_str() else {
                continue;
            };
            if let Some(skill) = skill_path_name(path) {
                add_load(&mut loads, &mut seen, &skill, Some(path.to_string()));
            }
        }
    }
    loads
}

fn text_field<'a>(record: &'a Map<String, Value>, key: &str) -> &'a str {
    record.get(key).and_then(Value::as_str).unwrap_or("")
}

fn join_path(parts: &[&str]) -> String {
    let mut out = String::new();
    for (index, part) in parts.iter().enumerate() {
        if index == 0 {
            out.push_str(part.trim_end_matches('/'));
        } else {
            if !out.ends_with('/') && !out.is_empty() {
                out.push('/');
            }
            out.push_str(part.trim_matches('/'));
        }
    }
    out
}

fn skill_file_candidates(record: &Map<String, Value>) -> String {
    let load = record
        .get("load")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let skill = text_field(&load, "skill");
    if let Some(path) = load.get("joinedPath").and_then(Value::as_str) {
        if record.get("joinedIsAbsolute") == Some(&Value::Bool(true)) {
            return Value::Array(vec![Value::String(path.to_string())]).to_string();
        }
        let base = match record.get("base") {
            Some(Value::String(text)) if !text.is_empty() => text.as_str(),
            _ => return "[]".to_string(),
        };
        return Value::Array(vec![Value::String(join_path(&[base, path]))]).to_string();
    }
    if skill.contains(':') {
        return "[]".to_string();
    }
    let mut candidates: Vec<Value> = Vec::new();
    let workspace = text_field(record, "workspace");
    let folders: Vec<&str> = match record.get("folders") {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    };
    if !workspace.is_empty() {
        for folder in folders {
            candidates.push(Value::String(join_path(&[workspace, folder, skill, "SKILL.md"])));
        }
    }
    candidates.push(Value::String(join_path(&[
        text_field(record, "homeSkillRoot"),
        skill,
        "SKILL.md",
    ])));
    candidates.push(Value::String(join_path(&[
        text_field(record, "homedir"),
        ".claude",
        "skills",
        skill,
        "SKILL.md",
    ])));
    Value::Array(candidates).to_string()
}

fn dispatch(request: &Value) -> Option<Value> {
    let record = request.as_object()?;
    let op = record.get("op").and_then(Value::as_str)?;
    let mut result = Map::new();
    match op {
        "skillLoads" => {
            let item = record.get("item").unwrap_or(&Value::Null);
            let file_paths = record
                .get("filePaths")
                .and_then(Value::as_array)
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            let entries: Vec<Value> = skill_loads(item, file_paths)
                .into_iter()
                .map(|(skill, path)| {
                    let mut entry = Map::new();
                    entry.insert("skill".to_string(), Value::String(skill));
                    entry.insert("path".to_string(), path.map_or(Value::Null, Value::String));
                    Value::Object(entry)
                })
                .collect();
            result.insert("loads".to_string(), Value::Array(entries));
        }
        "shownFileCommands" => {
            let line = text_field(record, "line");
            let commands = shown_file_commands(line)
                .into_iter()
                .map(Value::String)
                .collect();
            result.insert("commands".to_string(), Value::Array(commands));
        }
        "skillFileCandidates" => {
            result.insert("value".to_string(), Value::String(skill_file_candidates(record)));
        }
        _ => return None,
    }
    Some(Value::Object(result))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_skill_loads_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| {
        let text = unsafe { CStr::from_ptr(input) }.to_str().ok()?;
        let request: Value = serde_json::from_str(text).ok()?;
        let response = dispatch(&request)?;
        CString::new(response.to_string()).ok().map(CString::into_raw)
    });
    caught.ok().flatten().unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shown_file_commands_skips_sed_in_place_and_handles_utf8() {
        let cmds = shown_file_commands("cat café/skills/demo/SKILL.md && sed -i 's/a/b/' x && head -n 5 notes.md > out");
        assert_eq!(cmds, vec!["cat café/skills/demo/SKILL.md ", " head -n 5 notes.md "]);
    }

    #[test]
    fn skill_loads_extracts_bash_read_and_skill_tool_calls() {
        let bash = dispatch(&serde_json::json!({
            "op": "skillLoads",
            "item": {
                "type": "commandExecution",
                "command": "cat /tmp/café/skills/my-skill/SKILL.md"
            },
            "filePaths": []
        }))
        .unwrap();
        assert_eq!(
            bash["loads"],
            serde_json::json!([{ "skill": "my-skill", "path": "/tmp/café/skills/my-skill/SKILL.md" }])
        );

        let tool = dispatch(&serde_json::json!({
            "op": "skillLoads",
            "item": { "type": "toolCall", "name": "Skill", "skill": "openbot:ship" },
            "filePaths": []
        }))
        .unwrap();
        assert_eq!(tool["loads"], serde_json::json!([{ "skill": "ship", "path": null }]));
    }

    #[test]
    fn skill_file_candidates_builds_workspace_and_home_paths() {
        let resp = dispatch(&serde_json::json!({
            "op": "skillFileCandidates",
            "load": { "skill": "triage" },
            "joinedIsAbsolute": false,
            "base": "",
            "workspace": "/work/ñ",
            "folders": [".agents/skills"],
            "homeSkillRoot": "/home/.openbot/skills",
            "homedir": "/home"
        }))
        .unwrap();
        let parsed: Vec<String> = serde_json::from_str(resp["value"].as_str().unwrap()).unwrap();
        assert_eq!(
            parsed,
            vec![
                "/work/ñ/.agents/skills/triage/SKILL.md",
                "/home/.openbot/skills/triage/SKILL.md",
                "/home/.claude/skills/triage/SKILL.md",
            ]
        );
    }
}
