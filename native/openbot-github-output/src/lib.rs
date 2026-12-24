use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn required_string(request: &Value, field: &str) -> Result<String, String> {
    match request.get(field) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn map_string(record: &Map<String, Value>, field: &str) -> Result<String, String> {
    match record.get(field) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn string_list(request: &Value, field: &str) -> Result<Vec<String>, String> {
    match request.get(field) {
        Some(Value::Array(items)) => {
            let mut values: Vec<String> = Vec::new();
            for item in items {
                match item {
                    Value::String(text) => values.push(text.clone()),
                    _ => return Err(invalid()),
                }
            }
            Ok(values)
        }
        _ => Err(invalid()),
    }
}

fn optional_string(request: &Value, field: &str) -> Result<Option<String>, String> {
    match request.get(field) {
        Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        _ => Err(invalid()),
    }
}

fn required_count(request: &Value, field: &str) -> Result<i64, String> {
    let value = match request.get(field) {
        Some(Value::Number(number)) => number.as_i64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    if value < 0 {
        return Err(invalid());
    }
    Ok(value)
}

fn is_ws(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

fn trim_ascii(text: &str) -> &str {
    text.trim_matches([' ', '\t', '\n', '\r', '\u{000b}', '\u{000c}'])
}

fn input_name_match(text: &str, start: usize) -> Option<usize> {
    let bytes = text.as_bytes();
    if !text[start..].starts_with("Input ") {
        return None;
    }
    let mut index = start + 6;
    let digits_start = index;
    while index < bytes.len() && bytes[index].is_ascii_digit() {
        index += 1;
    }
    if index == digits_start || bytes.get(index) != Some(&b':') {
        return None;
    }
    index += 1;
    if bytes.get(index) == Some(&b'\n') && bytes.get(index + 1) == Some(&b'\n') {
        Some(index + 2)
    } else {
        None
    }
}

fn strip_empty_input_names(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut result = String::new();
    let mut last = 0usize;
    let mut index = 0usize;
    while index < bytes.len() {
        let at_boundary = index == 0 || bytes[index - 1] == b'\n';
        if at_boundary && text[index..].starts_with("Input ") {
            let mut cursor = index + 6;
            let digits_start = cursor;
            while cursor < bytes.len() && bytes[cursor].is_ascii_digit() {
                cursor += 1;
            }
            if cursor > digits_start && bytes.get(cursor) == Some(&b':') {
                let mut after = cursor + 1;
                while after < bytes.len() && is_ws(bytes[after]) {
                    after += 1;
                }
                let lookahead_ok = after == bytes.len()
                    || {
                        let rest = &text[after..];
                        rest.starts_with("Input ")
                            && {
                                let mut scan = after + 6;
                                let scan_start = scan;
                                while scan < bytes.len() && bytes[scan].is_ascii_digit() {
                                    scan += 1;
                                }
                                scan > scan_start
                                    && bytes.get(scan) == Some(&b':')
                                    && bytes.get(scan + 1) == Some(&b'\n')
                            }
                    };
                if lookahead_ok {
                    result.push_str(&text[last..index]);
                    index = after;
                    last = after;
                    continue;
                }
            }
        }
        index += 1;
    }
    result.push_str(&text[last..]);
    result
}

fn without_events(input: &str, start_marker: &str, frame_end: &str) -> String {
    let mut text = input.to_string();
    while let Some(start) = text.find(start_marker) {
        match text[start..].find(frame_end) {
            Some(offset) => {
                let end = start + offset;
                let tail = text[end + frame_end.len()..].to_string();
                text = format!("{}{tail}", &text[..start]);
            }
            None => {
                text = text[..start].to_string();
            }
        }
    }
    if text == input {
        return text;
    }
    let stripped = strip_empty_input_names(&text);
    let mut names: Vec<String> = Vec::new();
    let bytes = stripped.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        if (index == 0 || bytes[index - 1] == b'\n')
            && let Some(end) = input_name_match(&stripped, index)
        {
            names.push(stripped[index..end].to_string());
            index = end;
            continue;
        }
        index += 1;
    }
    let rest = stripped.trim_start_matches([' ', '\t', '\n', '\r', '\u{000b}', '\u{000c}']);
    if names.len() == 1 {
        let name = &names[0];
        if let Some(tail) = rest.strip_prefix(name.as_str()) {
            return tail.to_string();
        }
    }
    stripped
}

fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn digit_run(bytes: &[u8], start: usize) -> usize {
    let mut index = start;
    while index < bytes.len() && bytes[index].is_ascii_digit() {
        index += 1;
    }
    index
}

fn bounded_number(bytes: &[u8], run_start: usize, run_end: usize) -> Option<i64> {
    let length = run_end - run_start;
    if length == 0 || length > 9 {
        return None;
    }
    if run_end < bytes.len() && is_word_byte(bytes[run_end]) {
        return None;
    }
    let text = std::str::from_utf8(&bytes[run_start..run_end]).ok()?;
    text.parse::<i64>().ok()
}

fn item_number_in(input: &str) -> Option<i64> {
    let bytes = input.as_bytes();
    let mut index = 0usize;
    while index < bytes.len() {
        let prefix_len = if input[index..].starts_with("/issues/") {
            Some("/issues/".len())
        } else if input[index..].starts_with("/pull/") {
            Some("/pull/".len())
        } else {
            None
        };
        if let Some(prefix_len) = prefix_len {
            let digits_start = index + prefix_len;
            let digits_end = digit_run(bytes, digits_start);
            if let Some(number) = bounded_number(bytes, digits_start, digits_end) {
                return Some(number);
            }
        }
        index += 1;
    }
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b'#' {
            let digits_start = index + 1;
            let digits_end = digit_run(bytes, digits_start);
            if let Some(number) = bounded_number(bytes, digits_start, digits_end) {
                return Some(number);
            }
        }
        index += 1;
    }
    let trimmed = trim_ascii(input);
    if !trimmed.is_empty()
        && trimmed.len() <= 9
        && trimmed.bytes().all(|byte| byte.is_ascii_digit())
    {
        return trimmed.parse::<i64>().ok();
    }
    None
}

fn error_decision(kind: &str) -> Value {
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String("error".to_string()));
    result.insert("error".to_string(), Value::String(kind.to_string()));
    Value::Object(result)
}

struct RunItem {
    repository: String,
    number: i64,
    pull_request: bool,
}

fn output_plan_op(request: &Value) -> Result<Value, String> {
    let action_value = request.get("actionValue").cloned().ok_or_else(invalid)?;
    let actions = string_list(request, "actions")?;
    let repository_text = required_string(request, "repositoryText")?;
    let repository_valid = match request.get("repositoryValid") {
        Some(Value::Bool(flag)) => *flag,
        _ => return Err(invalid()),
    };
    let trigger_repositories = string_list(request, "triggerRepositories")?;
    let run_item: Option<RunItem> = match request.get("runItem") {
        Some(Value::Null) => None,
        Some(Value::Object(record)) => Some(RunItem {
            repository: map_string(record, "repository")?,
            number: match record.get("number") {
                Some(Value::Number(number)) => number.as_i64().ok_or_else(invalid)?,
                _ => return Err(invalid()),
            },
            pull_request: match record.get("pullRequest") {
                Some(Value::Bool(flag)) => *flag,
                _ => return Err(invalid()),
            },
        }),
        _ => return Err(invalid()),
    };
    let item_text = required_string(request, "itemText")?;
    let input = required_string(request, "input")?;
    let labels_from_text = required_string(request, "labelsFromText")?;
    let person_field_text = required_string(request, "personFieldText")?;
    let reason_value = request.get("reasonValue").cloned().ok_or_else(invalid)?;
    let close_reasons = string_list(request, "closeReasons")?;
    let pr_actions = string_list(request, "prActions")?;
    let body_limit = required_count(request, "bodyLimit")?;
    let title_limit = required_count(request, "titleLimit")?;
    let files = request.get("files").cloned().ok_or_else(invalid)?;
    if !files.is_null() && !files.is_object() {
        return Err(invalid());
    }
    let start_marker = required_string(request, "start")?;
    let end_marker = required_string(request, "end")?;
    let fills_provided = match request.get("fillsProvided") {
        Some(Value::Bool(flag)) => *flag,
        _ => return Err(invalid()),
    };
    let labels_list = string_list(request, "labelsList")?;
    let person_fill = optional_string(request, "personFill")?;
    let title_fill = optional_string(request, "titleFill")?;
    let Some(action) = (match &action_value {
        Value::String(text) if actions.contains(text) => Some(text.clone()),
        _ => None,
    }) else {
        return Ok(error_decision("actionMissing"));
    };
    let repository: Option<String> = if !repository_text.is_empty() && repository_text != "trigger" {
        if repository_valid {
            Some(repository_text.clone())
        } else {
            None
        }
    } else {
        let event_repository = run_item
            .as_ref()
            .map(|item| item.repository.to_ascii_lowercase());
        trigger_repositories
            .iter()
            .find(|name| {
                event_repository.is_some()
                    && name.to_ascii_lowercase() == *event_repository.as_ref().unwrap()
            })
            .cloned()
            .or_else(|| trigger_repositories.first().cloned())
    };
    let Some(repository) = repository else {
        return Ok(error_decision("repositoryMissing"));
    };
    let mut number: Option<i64> = None;
    if action != "issue.create" {
        let item: Option<(i64, Option<bool>)> = if item_text == "input" {
            item_number_in(&input)
                .filter(|value| *value > 0)
                .map(|value| (value, None))
        } else {
            match &run_item {
                Some(item)
                    if item.repository.eq_ignore_ascii_case(&repository) =>
                {
                    Some((item.number, Some(item.pull_request)))
                }
                _ => None,
            }
        };
        let Some((item_number, pull_request)) = item else {
            return Ok(error_decision("itemMissing"));
        };
        if pull_request == Some(false) && pr_actions.contains(&action) {
            return Ok(error_decision("pullRequestOnly"));
        }
        number = Some(item_number);
    }
    let frame_end = format!("\n{end_marker}");
    let stripped = without_events(&input, &start_marker, &frame_end);
    let only_event = stripped != input && trim_ascii(&stripped).is_empty();
    let body: String = trim_ascii(&stripped).chars().take(body_limit as usize).collect();
    let text_missing_kind = if only_event { "eventText" } else { "textMissing" };
    let choose_labels = labels_from_text == "agent";
    let choose_person = person_field_text == "agent";
    if !fills_provided {
        let mut fills: Vec<String> = Vec::new();
        if !choose_labels {
            fills.push("labels".to_string());
        }
        if !choose_person {
            fills.push("person".to_string());
        }
        if action == "issue.create" {
            fills.push("title".to_string());
        }
        let mut result = Map::new();
        result.insert("kind".to_string(), Value::String("needsFill".to_string()));
        result.insert(
            "fills".to_string(),
            Value::Array(fills.into_iter().map(Value::String).collect()),
        );
        return Ok(Value::Object(result));
    }
    let labels: Vec<String> = if choose_labels { Vec::new() } else { labels_list };
    let person: String = if choose_person {
        "agent".to_string()
    } else {
        match &person_fill {
            Some(text) => trim_ascii(text).to_string(),
            None => return Err(invalid()),
        }
    };
    let reason: String = match &reason_value {
        Value::String(text) if close_reasons.contains(text) => text.clone(),
        _ => "completed".to_string(),
    };
    let mut change = Map::new();
    change.insert("action".to_string(), Value::String(action.clone()));
    change.insert("repository".to_string(), Value::String(repository));
    change.insert(
        "number".to_string(),
        number.map_or(Value::Null, |value| Value::Number(value.into())),
    );
    change.insert("body".to_string(), Value::String(body.clone()));
    change.insert("title".to_string(), Value::String(String::new()));
    change.insert(
        "labels".to_string(),
        Value::Array(labels.iter().cloned().map(Value::String).collect()),
    );
    let people: Vec<String> = if choose_person || person.is_empty() {
        Vec::new()
    } else {
        vec![person.clone()]
    };
    change.insert(
        "people".to_string(),
        Value::Array(people.into_iter().map(Value::String).collect()),
    );
    change.insert("reason".to_string(), Value::String(reason));
    change.insert("files".to_string(), Value::Null);
    let mut choose_labels_out = false;
    let mut choose_person_out = false;
    match action.as_str() {
        "comment" => {
            if only_event {
                return Ok(error_decision(text_missing_kind));
            }
            if body.is_empty() {
                let mut result = Map::new();
                result.insert("kind".to_string(), Value::String("quiet".to_string()));
                return Ok(Value::Object(result));
            }
            change.insert("files".to_string(), files);
        }
        "review.changes" => {
            if body.is_empty() {
                return Ok(error_decision(text_missing_kind));
            }
        }
        "label.add" | "label.remove" => {
            if !choose_labels && labels.is_empty() {
                return Ok(error_decision("choiceMissing"));
            }
            choose_labels_out = choose_labels;
        }
        "assign" | "review.request" => {
            if !choose_person && person.is_empty() {
                return Ok(error_decision("choiceMissing"));
            }
            choose_person_out = choose_person;
        }
        "issue.create" => {
            let Some(title_fill) = &title_fill else {
                return Err(invalid());
            };
            let filled = trim_ascii(title_fill);
            let first_line = body.split('\n').next().unwrap_or("");
            let candidate = if !filled.is_empty() { filled } else { first_line };
            let title: String = trim_ascii(candidate).chars().take(title_limit as usize).collect();
            if title.is_empty() {
                return Ok(error_decision(text_missing_kind));
            }
            change.insert("title".to_string(), Value::String(title));
            change.insert("files".to_string(), files);
            choose_labels_out = choose_labels;
        }
        _ => {}
    }
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String("change".to_string()));
    result.insert("change".to_string(), Value::Object(change));
    let mut choose = Map::new();
    choose.insert("labels".to_string(), Value::Bool(choose_labels_out));
    choose.insert("person".to_string(), Value::Bool(choose_person_out));
    result.insert("choose".to_string(), Value::Object(choose));
    Ok(Value::Object(result))
}

fn output_input_op(request: &Value) -> Result<Value, String> {
    let inputs = string_list(request, "inputs")?;
    let message = optional_string(request, "message")?;
    let start_marker = required_string(request, "start")?;
    let step_limit = required_count(request, "stepLimit")? as usize;
    let events: Vec<String> = inputs
        .iter()
        .map(|input| trim_ascii(input).to_string())
        .filter(|input| input.starts_with(&start_marker))
        .collect();
    let text: String = match message {
        Some(message) => message,
        None => {
            let parts: Vec<String> = inputs
                .iter()
                .filter(|input| !trim_ascii(input).starts_with(&start_marker))
                .map(|input| trim_ascii(input).to_string())
                .filter(|part| !part.is_empty())
                .collect();
            let joined = if parts.len() <= 1 {
                parts.first().cloned().unwrap_or_default()
            } else {
                parts
                    .iter()
                    .enumerate()
                    .map(|(index, part)| format!("Input {}:\n\n{part}", index + 1))
                    .collect::<Vec<String>>()
                    .join("\n\n")
            };
            joined.chars().take(step_limit).collect()
        }
    };
    let mut combined: Vec<String> = Vec::new();
    if !text.is_empty() {
        combined.push(text);
    }
    for event in events {
        if !event.is_empty() {
            combined.push(event);
        }
    }
    let result_text: String = combined.join("\n\n").chars().take(step_limit).collect();
    let mut result = Map::new();
    result.insert("text".to_string(), Value::String(result_text));
    Ok(Value::Object(result))
}

fn choice_prompt_op(request: &Value) -> Result<Value, String> {
    let input = required_string(request, "input")?;
    let label_names = string_list(request, "labelNames")?;
    let people = string_list(request, "people")?;
    let choose_labels = match request.get("chooseLabels") {
        Some(Value::Bool(flag)) => *flag,
        _ => return Err(invalid()),
    };
    let choose_person = match request.get("choosePerson") {
        Some(Value::Bool(flag)) => *flag,
        _ => return Err(invalid()),
    };
    let mut lines: Vec<String> = vec![
        "Choose for the text below. Answer with one JSON object and nothing else.".to_string(),
    ];
    if choose_labels {
        lines.push(
            "Put the labels that fit the text in \"labels\", as a list. Use only labels from the list."
                .to_string(),
        );
    }
    if choose_person {
        lines.push(
            "Put the one person who fits the text best in \"person\". Use only a login from the list."
                .to_string(),
        );
    }
    lines.push("Give an empty list or \"\" when nothing fits.".to_string());
    if choose_labels {
        let list: Vec<String> = label_names.iter().map(|name| format!("- {name}")).collect();
        lines.push(format!("Labels:\n{}", list.join("\n")));
    }
    if choose_person {
        let list: Vec<String> = people.iter().map(|login| format!("- {login}")).collect();
        lines.push(format!("People:\n{}", list.join("\n")));
    }
    lines.push(format!("Text:\n<<<\n{input}\n>>>"));
    let text = lines.into_iter().filter(|line| !line.is_empty()).collect::<Vec<String>>().join("\n\n");
    let mut result = Map::new();
    result.insert("text".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn known_value(values: &[String], value: Option<&Value>) -> Option<String> {
    let Value::String(text) = value? else {
        return None;
    };
    let needle = trim_ascii(text).to_ascii_lowercase();
    values
        .iter()
        .find(|candidate| candidate.to_ascii_lowercase() == needle)
        .cloned()
}

fn choices_op(request: &Value) -> Result<Value, String> {
    let parsed = match request.get("parsed") {
        Some(Value::Object(record)) => record.clone(),
        _ => return Err(invalid()),
    };
    let label_names = string_list(request, "labelNames")?;
    let people = string_list(request, "people")?;
    let choose_labels = match request.get("chooseLabels") {
        Some(Value::Bool(flag)) => *flag,
        _ => return Err(invalid()),
    };
    let choose_person = match request.get("choosePerson") {
        Some(Value::Bool(flag)) => *flag,
        _ => return Err(invalid()),
    };
    let labels: Vec<String> = if choose_labels {
        let mut result: Vec<String> = Vec::new();
        if let Some(Value::Array(items)) = parsed.get("labels") {
            for item in items {
                if let Some(known) = known_value(&label_names, Some(item))
                    && !result.contains(&known)
                {
                    result.push(known);
                }
            }
        }
        result
    } else {
        Vec::new()
    };
    let person: Option<String> = if choose_person {
        known_value(&people, parsed.get("person"))
    } else {
        None
    };
    if (choose_labels && labels.is_empty()) || (choose_person && person.is_none()) {
        let mut result = Map::new();
        result.insert("result".to_string(), Value::Null);
        return Ok(Value::Object(result));
    }
    let mut choices = Map::new();
    choices.insert(
        "labels".to_string(),
        Value::Array(labels.into_iter().map(Value::String).collect()),
    );
    choices.insert(
        "people".to_string(),
        Value::Array(
            person
                .map(|login| vec![Value::String(login)])
                .unwrap_or_default(),
        ),
    );
    let mut result = Map::new();
    result.insert("result".to_string(), Value::Object(choices));
    Ok(Value::Object(result))
}

fn change_keys_for(action: &str, labels: &[String], people: &[String]) -> Vec<String> {
    match action {
        "label.add" | "label.remove" => labels
            .iter()
            .map(|name| format!("label:{}", name.to_ascii_lowercase()))
            .collect(),
        "assign" => people
            .iter()
            .map(|login| format!("assignee:{}", login.to_ascii_lowercase()))
            .collect(),
        "review.request" => people
            .iter()
            .map(|login| format!("reviewer:{}", login.to_ascii_lowercase()))
            .collect(),
        "close" | "reopen" => vec![action.to_string()],
        _ => Vec::new(),
    }
}

fn change_keys_op(request: &Value) -> Result<Value, String> {
    let action = required_string(request, "action")?;
    let labels = string_list(request, "labels")?;
    let people = string_list(request, "people")?;
    let keys = change_keys_for(&action, &labels, &people);
    let mut result = Map::new();
    result.insert(
        "keys".to_string(),
        Value::Array(keys.into_iter().map(Value::String).collect()),
    );
    Ok(Value::Object(result))
}

fn result_keys_op(request: &Value) -> Result<Value, String> {
    let action = required_string(request, "action")?;
    let labels = string_list(request, "labels")?;
    let people = string_list(request, "people")?;
    let created = match request.get("created") {
        Some(Value::Null) => None,
        Some(Value::Object(record)) => Some(record.clone()),
        _ => return Err(invalid()),
    };
    let mut keys: Vec<String> = Vec::new();
    if let Some(created) = &created {
        let kind = map_string(created, "kind")?;
        if kind == "issue" {
            let number = match created.get("number") {
                Some(Value::Number(value)) => value.as_i64().ok_or_else(invalid)?,
                _ => return Err(invalid()),
            };
            keys.push(format!("issue:{number}"));
        } else {
            let id = match created.get("id") {
                Some(Value::Number(value)) => value.as_i64().ok_or_else(invalid)?,
                _ => return Err(invalid()),
            };
            keys.push(format!("{kind}:{id}"));
        }
    }
    keys.extend(change_keys_for(&action, &labels, &people));
    let mut result = Map::new();
    result.insert(
        "keys".to_string(),
        Value::Array(keys.into_iter().map(Value::String).collect()),
    );
    Ok(Value::Object(result))
}

fn output_text_op(request: &Value) -> Result<Value, String> {
    let repository = required_string(request, "repository")?;
    let change_number = match request.get("changeNumber") {
        Some(Value::Null) => None,
        Some(Value::Number(number)) => Some(number.as_i64().ok_or_else(invalid)?),
        _ => return Err(invalid()),
    };
    let result_url = optional_string(request, "resultUrl")?;
    let created_kind = optional_string(request, "createdKind")?;
    let created_number = match request.get("createdNumber") {
        Some(Value::Null) => None,
        Some(Value::Number(number)) => Some(number.as_i64().ok_or_else(invalid)?),
        _ => return Err(invalid()),
    };
    let text = if let Some(url) = &result_url {
        if !url.is_empty() {
            url.clone()
        } else if created_kind.as_deref() == Some("issue") {
            match created_number {
                Some(number) => format!("{repository}#{number}"),
                None => repository,
            }
        } else {
            match change_number {
                Some(number) => format!("{repository}#{number}"),
                None => repository,
            }
        }
    } else if created_kind.as_deref() == Some("issue") {
        match created_number {
            Some(number) => format!("{repository}#{number}"),
            None => repository,
        }
    } else {
        match change_number {
            Some(number) => format!("{repository}#{number}"),
            None => repository,
        }
    };
    let mut result = Map::new();
    result.insert("text".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn go_value_result(text: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn go_text(request: &Value, key: &str) -> String {
    request.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn go_string_list(request: &Value, key: &str) -> Vec<String> {
    request
        .get(key)
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect())
        .unwrap_or_default()
}

fn go_input_name_at(chars: &[char], start: usize) -> Option<usize> {
    if !chars[start..].starts_with(&['I', 'n', 'p', 'u', 't', ' ']) {
        return None;
    }
    let mut pos = start + 6;
    let digits_start = pos;
    while pos < chars.len() && chars[pos].is_ascii_digit() {
        pos += 1;
    }
    if pos == digits_start || pos >= chars.len() || chars[pos] != ':' {
        return None;
    }
    Some(pos + 1)
}

fn go_without_events(request: &Value) -> Result<Value, String> {
    let input = go_text(request, "input");
    let frame_start = go_text(request, "frameStart");
    let frame_end = go_text(request, "frameEnd");
    let mut text = input.clone();
    let mut removed_any = false;
    loop {
        let Some(start) = text.find(&frame_start) else {
            break;
        };
        removed_any = true;
        let tail = format!("\n{}", frame_end);
        match text[start..].find(&tail) {
            Some(offset) => {
                let end = start + offset;
                let mut next = String::with_capacity(text.len());
                next.push_str(&text[..start]);
                next.push_str(&text[end + tail.len()..]);
                text = next;
            }
            None => {
                text.truncate(start);
            }
        }
    }
    if !removed_any {
        return go_value_result(text);
    }
    let mut chars: Vec<char> = text.chars().collect();
    let mut cleaned: Vec<char> = Vec::with_capacity(chars.len());
    let mut index = 0usize;
    loop {
        if index >= chars.len() {
            break;
        }
        let at_boundary = index == 0 || chars[index - 1] == '\n';
        if at_boundary {
            if let Some(after_colon) = go_input_name_at(&chars, index) {
                let mut pos = after_colon;
                while pos < chars.len() && chars[pos].is_whitespace() {
                    pos += 1;
                }
                let ahead_ok = pos >= chars.len()
                    || go_input_name_at(&chars, pos)
                        .map(|colon_end| {
                            colon_end + 1 <= chars.len()
                                && chars.get(colon_end) == Some(&'\n')
                        })
                        .unwrap_or(false);
                if ahead_ok {
                    chars.drain(index..pos);
                    continue;
                }
            }
        }
        cleaned.push(chars[index]);
        index += 1;
    }
    let cleaned_text: String = cleaned.into_iter().collect();
    let mut names: Vec<String> = Vec::new();
    let all_chars: Vec<char> = cleaned_text.chars().collect();
    let mut scan = 0usize;
    while scan < all_chars.len() {
        if scan == 0 || all_chars[scan - 1] == '\n' {
            if let Some(after_colon) = go_input_name_at(&all_chars, scan) {
                if all_chars.get(after_colon) == Some(&'\n') && all_chars.get(after_colon + 1) == Some(&'\n') {
                    names.push(all_chars[scan..after_colon + 2].iter().collect());
                    scan = after_colon + 2;
                    continue;
                }
            }
        }
        scan += 1;
    }
    let rest = cleaned_text.trim_start();
    if names.len() == 1 {
        let name = &names[0];
        if let Some(stripped) = rest.strip_prefix(name.as_str()) {
            return go_value_result(stripped.to_string());
        }
    }
    go_value_result(cleaned_text)
}

fn go_op_output_repository(request: &Value) -> Result<Value, String> {
    let field = request.get("field").and_then(Value::as_str);
    if let Some(repository) = field {
        if !repository.is_empty() && repository != "trigger" {
            if request.get("fieldValid") == Some(&Value::Bool(true)) {
                return go_value_result(repository.to_string());
            }
            return go_value_result("null".to_string());
        }
    }
    let repositories = go_string_list(request, "repositories");
    let event_repository = request.get("eventRepository").and_then(Value::as_str);
    if let Some(event) = event_repository {
        let lowered = event.to_lowercase();
        for name in &repositories {
            if name.to_lowercase() == lowered {
                return go_value_result(name.clone());
            }
        }
    }
    match repositories.first() {
        Some(name) => go_value_result(name.clone()),
        None => go_value_result("null".to_string()),
    }
}

fn go_op_output_item(request: &Value) -> Result<Value, String> {
    let item_field = request.get("itemField").and_then(Value::as_str).unwrap_or("");
    if item_field == "input" {
        return match request.get("inputNumber").and_then(Value::as_i64) {
            Some(number) => {
                let mut out = Map::new();
                out.insert("number".to_string(), Value::from(number));
                out.insert("pullRequest".to_string(), Value::Null);
                go_value_result(Value::Object(out).to_string())
            }
            None => go_value_result("null".to_string()),
        };
    }
    let Some(run_item) = request.get("runItem").filter(|value| !value.is_null()) else {
        return go_value_result("null".to_string());
    };
    let repository = go_text(request, "repository");
    let run_repository = run_item.get("repository").and_then(Value::as_str).unwrap_or("");
    if run_repository.to_lowercase() != repository.to_lowercase() {
        return go_value_result("null".to_string());
    }
    let mut out = Map::new();
    out.insert(
        "number".to_string(),
        run_item.get("number").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "pullRequest".to_string(),
        run_item.get("pullRequest").cloned().unwrap_or(Value::Null),
    );
    go_value_result(Value::Object(out).to_string())
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "withoutEvents" => go_without_events(&request),
        "outputRepository" => go_op_output_repository(&request),
        "outputItem" => go_op_output_item(&request),
        "outputPlan" => output_plan_op(&request),
        "outputInput" => output_input_op(&request),
        "choicePrompt" => choice_prompt_op(&request),
        "choices" => choices_op(&request),
        "changeKeys" => change_keys_op(&request),
        "resultKeys" => result_keys_op(&request),
        "outputText" => output_text_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_github_output_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_github_output_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }.to_str().map_err(|_| invalid())?;
        let value: Value = serde_json::from_str(text).map_err(|_| invalid())?;
        match run(value) {
            Ok(result) => Ok(serde_json::json!({ "ok": true, "result": result }).to_string()),
            Err(code) => Ok(serde_json::json!({ "ok": false, "code": code }).to_string()),
        }
    });
    let answer = match caught {
        Ok(Ok(text)) => text,
        Ok(Err(code)) => serde_json::json!({ "ok": false, "code": code }).to_string(),
        Err(_) => serde_json::json!({ "ok": false, "code": "internal" }).to_string(),
    };
    let bytes = answer.as_bytes();
    if bytes.len() + 1 > out_len {
        return 2;
    }
    let target = unsafe { std::slice::from_raw_parts_mut(out as *mut u8, out_len) };
    target[..bytes.len()].copy_from_slice(bytes);
    target[bytes.len()] = 0;
    0
}
