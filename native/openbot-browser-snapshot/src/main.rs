use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::io::{self, Read, Write};

const TEXT_CONTEXT_WORDS: usize = 6;
const MAX_TEXT_EDITS: i64 = 600;

#[derive(Deserialize)]
struct Request {
    #[serde(default)]
    op: Option<String>,
    #[serde(default)]
    items: Option<Vec<Value>>,
    #[serde(default)]
    snapshot: Value,
    #[serde(default)]
    previous: Option<Delivered>,
    #[serde(default)]
    reader: Option<Reader>,
    #[serde(rename = "referenceFloor", default)]
    reference_floor: Option<i64>,
    #[serde(default)]
    current: HashMap<String, bool>,
    #[serde(default)]
    args: Option<Value>,
    #[serde(default)]
    frames: Option<Vec<Vec<Value>>>,
    #[serde(rename = "sessionId", default)]
    session_id: Option<String>,
    #[serde(rename = "targetId", default)]
    target_id: Option<String>,
    #[serde(default)]
    target: Option<Value>,
    #[serde(rename = "allowNonActionableRole", default)]
    allow_non_actionable_role: Option<bool>,
    #[serde(default)]
    limit: Option<i64>,
    #[serde(rename = "actionableRoles", default)]
    actionable_roles: Option<Vec<String>>,
    #[serde(default)]
    environment: Option<Value>,
    #[serde(default)]
    bounds: Option<Value>,
    #[serde(rename = "browserDimension", default)]
    browser_dimension: Option<i64>,
    #[serde(default)]
    file: Option<Value>,
    #[serde(default)]
    version: Option<i64>,
    #[serde(rename = "identifierLimit", default)]
    identifier_limit: Option<i64>,
    #[serde(rename = "browserUrlLimit", default)]
    browser_url_limit: Option<i64>,
    #[serde(default)]
    texts: Option<Vec<String>>,
    #[serde(default)]
    numbers: Option<Vec<String>>,
    #[serde(rename = "documentValues", default)]
    document_values: Option<Vec<Value>>,
    #[serde(default)]
    field: Option<String>,
    #[serde(default)]
    description: Option<Value>,
    #[serde(default)]
    card: Option<Value>,
    #[serde(default)]
    agents: Option<Vec<Value>>,
    #[serde(rename = "previousRevision", default)]
    previous_revision: Option<i64>,
    #[serde(default)]
    revision: Option<i64>,
    #[serde(default)]
    value: Option<Value>,
    #[serde(default)]
    limits: Option<Value>,
    #[serde(default)]
    shortcut: Option<String>,
    #[serde(default)]
    platform: Option<String>,
    #[serde(rename = "addedDiagnostics", default)]
    added_diagnostics: Option<i64>,
    #[serde(rename = "deliveredDiagnostics", default)]
    delivered_diagnostics: Option<i64>,
    #[serde(rename = "addedActions", default)]
    added_actions: Option<i64>,
    #[serde(rename = "deliveredActions", default)]
    delivered_actions: Option<i64>,
    #[serde(rename = "statusDiagnostics", default)]
    status_diagnostics: Option<i64>,
    #[serde(default)]
    text: Option<String>,
    #[serde(default)]
    url: Option<String>,
    #[serde(default)]
    title: Option<String>,
    #[serde(default)]
    detected: Option<Value>,
    #[serde(rename = "clearedVendor", default)]
    cleared_vendor: Option<String>,
    #[serde(rename = "waitedMs", default)]
    waited_ms: Option<Value>,
    #[serde(default)]
    checking: Option<bool>,
    #[serde(rename = "clickOnce", default)]
    click_once: Option<Value>,
    #[serde(rename = "afterTakeover", default)]
    after_takeover: Option<bool>,
    #[serde(rename = "challengeBox", default)]
    challenge_box: Option<Value>,
    #[serde(rename = "challengeViewport", default)]
    challenge_viewport: Option<Value>,
}

#[derive(Deserialize, Serialize, Clone)]
struct Reader {
    #[serde(rename = "threadId")]
    thread_id: String,
    #[serde(rename = "turnId")]
    turn_id: String,
    full: bool,
}

#[derive(Deserialize, Serialize, Clone)]
struct DeliveredElement {
    #[serde(rename = "ref")]
    ref_: String,
    body: String,
}

#[derive(Deserialize, Serialize, Clone)]
struct Delivered {
    #[serde(rename = "threadId")]
    thread_id: String,
    #[serde(rename = "turnId")]
    turn_id: String,
    revision: i64,
    url: String,
    elements: Vec<(String, DeliveredElement)>,
    text: String,
}

#[derive(Serialize)]
struct Output {
    payload: Value,
    delivered: Delivered,
}

#[derive(Serialize, Clone)]
struct TextChange {
    before: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    removed: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    added: Option<String>,
}

#[derive(Serialize, Default)]
struct SnapshotDiff {
    since: i64,
    unchanged: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    added: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    changed: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    removed: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    #[serde(rename = "textChanges")]
    text_changes: Vec<TextChange>,
}

#[derive(Clone, PartialEq)]
enum WordEdit {
    Same(String),
    Removed(String),
    Added(String),
}

fn fail() -> ! {
    eprintln!("openbot-browser-snapshot: invalid request");
    std::process::exit(1);
}

fn stringify(value: &Value) -> String {
    serde_json::to_string(value).unwrap_or_else(|_| "null".to_string())
}

fn utf16_length(text: &str) -> usize {
    text.chars().map(|c| c.len_utf16()).sum()
}

fn json_length(value: &Value) -> usize {
    utf16_length(&stringify(value))
}

fn field<'a>(value: &'a Value, name: &str) -> Option<&'a Value> {
    value.as_object().and_then(|object| object.get(name))
}

fn text_field(value: &Value, name: &str) -> String {
    field(value, name)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn role_tags(role: &str) -> &'static [&'static str] {
    match role {
        "button" => &["button"],
        "link" => &["a"],
        "textbox" => &["input", "textarea"],
        "searchbox" | "combobox" | "checkbox" | "radio" | "slider" | "spinbutton" => &["input"],
        "option" => &["option"],
        "img" => &["img"],
        _ => &[],
    }
}

fn element_body(element: &Value) -> String {
    let mut tokens: Vec<String> = Vec::new();
    let role = field(element, "role").and_then(Value::as_str).unwrap_or("");
    if !role.is_empty() {
        tokens.push(role.to_string());
    }
    tokens.push(
        field(element, "name")
            .map(stringify)
            .unwrap_or_else(|| "null".to_string()),
    );
    let tag = field(element, "tag").and_then(Value::as_str).unwrap_or("");
    if role.is_empty() || !role_tags(role).contains(&tag) {
        tokens.push(format!("<{tag}>"));
    }
    match field(element, "value") {
        None | Some(Value::Null) => {}
        Some(value) => tokens.push(format!("value={}", stringify(value))),
    }
    let description = text_field(element, "description");
    if !description.is_empty() {
        tokens.push(format!(
            "description={}",
            stringify(&Value::String(description))
        ));
    }
    if let Some(states) = field(element, "states").and_then(Value::as_array) {
        for state in states {
            if let Some(state) = state.as_str() {
                tokens.push(state.to_string());
            }
        }
    }
    if let Some(bounds) = field(element, "bounds")
        && !bounds.is_null()
    {
        tokens.push(format!(
            "bounds={},{},{},{}",
            number_text(field(bounds, "x")),
            number_text(field(bounds, "y")),
            number_text(field(bounds, "width")),
            number_text(field(bounds, "height"))
        ));
    }
    if let Some(frame) = field(element, "frame")
        && !frame.is_null()
    {
        tokens.push(format!("frame={}", text_field(frame, "id")));
        tokens.push(format!(
            "frameUrl={}",
            stringify(&Value::String(text_field(frame, "url")))
        ));
    }
    tokens.join(" ")
}

fn number_text(value: Option<&Value>) -> String {
    value.map(stringify).unwrap_or_else(|| "undefined".to_string())
}

fn element_line(element: &Value) -> String {
    format!("{} {}", text_field(element, "ref"), element_body(element))
}

fn element_key(reference: &str) -> String {
    match reference.find(':') {
        Some(index) => reference[index + 1..].to_string(),
        None => reference.to_string(),
    }
}

fn line_body(line: &str, reference: &str) -> String {
    let skip = reference.chars().count() + 1;
    line.chars().skip(skip).collect()
}

fn elements_of(snapshot: &Value) -> Vec<Value> {
    field(snapshot, "elements")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

fn full_payload(snapshot: &Value, lines: &[String]) -> Value {
    let mut payload = snapshot.clone();
    if let Some(object) = payload.as_object_mut() {
        let values: Vec<Value> = lines.iter().map(|line| Value::String(line.clone())).collect();
        object.insert("elements".to_string(), Value::Array(values));
    }
    payload
}

fn delivered_state(
    snapshot: &Value,
    reader: &Reader,
    lines: &[String],
    known_refs: Option<&HashMap<String, String>>,
) -> Delivered {
    let elements = elements_of(snapshot);
    let mut delivered_elements: Vec<(String, DeliveredElement)> = Vec::new();
    for (index, element) in elements.iter().enumerate() {
        let reference = text_field(element, "ref");
        let key = element_key(&reference);
        let line = lines.get(index).map(String::as_str).unwrap_or("");
        let resolved = known_refs
            .and_then(|known| known.get(&key))
            .cloned()
            .unwrap_or(reference.clone());
        delivered_elements.push((
            key,
            DeliveredElement {
                ref_: resolved,
                body: line_body(line, &reference),
            },
        ));
    }
    Delivered {
        thread_id: reader.thread_id.clone(),
        turn_id: reader.turn_id.clone(),
        revision: field(snapshot, "revision").and_then(Value::as_i64).unwrap_or(0),
        url: text_field(snapshot, "url"),
        elements: delivered_elements,
        text: text_field(snapshot, "text"),
    }
}

fn base_for(
    snapshot: &Value,
    previous: &Option<Delivered>,
    reader: &Reader,
    reference_floor: Option<i64>,
) -> Option<Delivered> {
    if reader.full {
        return None;
    }
    let base = previous.as_ref()?;
    let floor = reference_floor?;
    if base.thread_id != reader.thread_id || base.turn_id != reader.turn_id {
        return None;
    }
    let revision = field(snapshot, "revision").and_then(Value::as_i64).unwrap_or(0);
    if base.revision < floor || base.revision >= revision {
        return None;
    }
    if base.url == text_field(snapshot, "url") {
        Some(base.clone())
    } else {
        None
    }
}

fn deliver(request: &Request, reader: &Reader) -> Output {
    let snapshot = &request.snapshot;
    let elements = elements_of(snapshot);
    let lines: Vec<String> = elements.iter().map(element_line).collect();
    let full = full_payload(snapshot, &lines);
    let Some(base) = base_for(snapshot, &request.previous, reader, request.reference_floor)
    else {
        return Output {
            payload: full,
            delivered: delivered_state(snapshot, reader, &lines, None),
        };
    };
    let base_by_key: HashMap<&str, &DeliveredElement> = base
        .elements
        .iter()
        .map(|(key, element)| (key.as_str(), element))
        .collect();
    let mut added: Vec<String> = Vec::new();
    let mut changed: Vec<String> = Vec::new();
    let mut known_refs: HashMap<String, String> = HashMap::new();
    let mut present: HashSet<String> = HashSet::new();
    for (index, element) in elements.iter().enumerate() {
        let reference = text_field(element, "ref");
        let key = element_key(&reference);
        let line = lines.get(index).cloned().unwrap_or_default();
        present.insert(key.clone());
        match base_by_key.get(key.as_str()) {
            None => added.push(line),
            Some(known) => {
                let current = request.current.get(&known.ref_).copied().unwrap_or(true);
                if known.body != line_body(&line, &reference) || !current {
                    changed.push(line);
                } else {
                    known_refs.insert(key, known.ref_.clone());
                }
            }
        }
    }
    let removed: Vec<String> = base
        .elements
        .iter()
        .filter(|(key, _)| !present.contains(key))
        .map(|(_, element)| element.ref_.clone())
        .collect();
    let text = text_field(snapshot, "text");
    let changes = if text == base.text {
        Some(Vec::new())
    } else {
        text_edits(&base.text, &text)
    };
    let full_text = match &changes {
        None => true,
        Some(list) => {
            !list.is_empty()
                && json_length(&serde_json::to_value(list).unwrap_or(Value::Null)) >= utf16_length(&text)
        }
    };
    let mut diff = SnapshotDiff {
        since: base.revision,
        unchanged: known_refs.len(),
        ..SnapshotDiff::default()
    };
    diff.added = added;
    diff.changed = changed;
    diff.removed = removed;
    if !full_text
        && let Some(list) = &changes
        && !list.is_empty()
    {
        diff.text_changes = list.clone();
    }
    let mut payload_object: Map<String, Value> = snapshot
        .as_object()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|(key, _)| key != "elements" && key != "text")
        .collect();
    if full_text {
        payload_object.insert("text".to_string(), Value::String(text.clone()));
    }
    payload_object.insert(
        "diff".to_string(),
        serde_json::to_value(&diff).unwrap_or(Value::Null),
    );
    let payload = Value::Object(payload_object);
    if json_length(&payload) >= json_length(&full) {
        return Output {
            payload: full,
            delivered: delivered_state(snapshot, reader, &lines, None),
        };
    }
    Output {
        delivered: delivered_state(snapshot, reader, &lines, Some(&known_refs)),
        payload,
    }
}

fn text_edits(before: &str, after: &str) -> Option<Vec<TextChange>> {
    let before_words: Vec<String> = if before.is_empty() {
        Vec::new()
    } else {
        before.split(' ').map(ToString::to_string).collect()
    };
    let after_words: Vec<String> = if after.is_empty() {
        Vec::new()
    } else {
        after.split(' ').map(ToString::to_string).collect()
    };
    let edits = word_edits(&before_words, &after_words, MAX_TEXT_EDITS)?;
    let mut changes: Vec<TextChange> = Vec::new();
    let mut index = 0usize;
    while index < edits.len() {
        if matches!(edits.get(index), Some(WordEdit::Same(_))) {
            index += 1;
            continue;
        }
        let mut context: Vec<String> = Vec::new();
        let mut back = index;
        while back > 0 && context.len() < TEXT_CONTEXT_WORDS {
            back -= 1;
            match edits.get(back) {
                Some(WordEdit::Same(word)) => context.insert(0, word.clone()),
                _ => break,
            }
        }
        let mut removed: Vec<String> = Vec::new();
        let mut added: Vec<String> = Vec::new();
        'inner: while index < edits.len() {
            match edits.get(index) {
                Some(WordEdit::Removed(word)) => removed.push(word.clone()),
                Some(WordEdit::Added(word)) => added.push(word.clone()),
                Some(WordEdit::Same(_)) => {
                    let mut run = 0usize;
                    while matches!(edits.get(index + run), Some(WordEdit::Same(_))) {
                        run += 1;
                    }
                    if run >= TEXT_CONTEXT_WORDS || index + run >= edits.len() {
                        break 'inner;
                    }
                    for offset in 0..run {
                        let word = match edits.get(index + offset) {
                            Some(WordEdit::Same(word)) => word.clone(),
                            _ => String::new(),
                        };
                        removed.push(word.clone());
                        added.push(word);
                    }
                    index += run;
                    continue 'inner;
                }
                None => break 'inner,
            }
            index += 1;
        }
        changes.push(TextChange {
            before: context.join(" "),
            removed: if removed.is_empty() {
                None
            } else {
                Some(removed.join(" "))
            },
            added: if added.is_empty() {
                None
            } else {
                Some(added.join(" "))
            },
        });
    }
    Some(changes)
}

fn frontier_at(frontier: &[i64], index: i64) -> i64 {
    if index < 0 || index as usize >= frontier.len() {
        0
    } else {
        frontier[index as usize]
    }
}

fn word_edits(before: &[String], after: &[String], limit: i64) -> Option<Vec<WordEdit>> {
    let max = (before.len() as i64 + after.len() as i64).min(limit);
    let offset = max + 1;
    let size = (2 * max + 3) as usize;
    let mut frontier: Vec<i64> = vec![0; size];
    let mut trace: Vec<Vec<i64>> = Vec::new();
    let mut distance: i64 = 0;
    while distance <= max {
        trace.push(frontier.clone());
        let mut diagonal = -distance;
        while diagonal <= distance {
            let down = diagonal == -distance
                || (diagonal != distance
                    && frontier_at(&frontier, offset + diagonal - 1)
                        < frontier_at(&frontier, offset + diagonal + 1));
            let mut x = if down {
                frontier_at(&frontier, offset + diagonal + 1)
            } else {
                frontier_at(&frontier, offset + diagonal - 1) + 1
            };
            let mut y = x - diagonal;
            while x < before.len() as i64
                && y < after.len() as i64
                && x >= 0
                && y >= 0
                && before[x as usize] == after[y as usize]
            {
                x += 1;
                y += 1;
            }
            let slot = offset + diagonal;
            if slot >= 0 && (slot as usize) < frontier.len() {
                frontier[slot as usize] = x;
            }
            if x >= before.len() as i64 && y >= after.len() as i64 {
                return Some(edit_path(&trace, offset, before, after));
            }
            diagonal += 2;
        }
        distance += 1;
    }
    None
}

fn edit_path(
    trace: &[Vec<i64>],
    offset: i64,
    before: &[String],
    after: &[String],
) -> Vec<WordEdit> {
    let mut edits: Vec<WordEdit> = Vec::new();
    let mut x = before.len() as i64;
    let mut y = after.len() as i64;
    let mut distance = trace.len() as i64 - 1;
    while distance >= 0 {
        let Some(frontier) = trace.get(distance as usize) else {
            break;
        };
        let diagonal = x - y;
        let down = diagonal == -distance
            || (diagonal != distance
                && frontier_at(frontier, offset + diagonal - 1)
                    < frontier_at(frontier, offset + diagonal + 1));
        let previous_diagonal = if down {
            diagonal + 1
        } else {
            diagonal - 1
        };
        let previous_x = frontier_at(frontier, offset + previous_diagonal);
        let previous_y = previous_x - previous_diagonal;
        while x > previous_x && y > previous_y {
            x -= 1;
            y -= 1;
            edits.push(WordEdit::Same(
                before.get(x as usize).cloned().unwrap_or_default(),
            ));
        }
        if distance > 0 {
            if x == previous_x {
                edits.push(WordEdit::Added(
                    after.get(previous_y as usize).cloned().unwrap_or_default(),
                ));
            } else {
                edits.push(WordEdit::Removed(
                    before.get(previous_x as usize).cloned().unwrap_or_default(),
                ));
            }
        }
        x = previous_x;
        y = previous_y;
        distance -= 1;
    }
    edits.reverse();
    edits
}

const MAX_SERIALIZED_SNAPSHOT_BYTES: usize = 128 * 1024;

fn slice_utf16(text: &str, units: usize) -> String {
    let mut used = 0usize;
    let mut out = String::new();
    for character in text.chars() {
        let width = character.len_utf16();
        if used + width > units {
            break;
        }
        out.push(character);
        used += width;
    }
    out
}

fn bound_snapshot(snapshot: Value) -> Result<Value, String> {
    let mut object = match snapshot {
        Value::Object(object) => object,
        other => return Ok(other),
    };
    loop {
        let bytes = stringify(&Value::Object(object.clone())).len();
        if bytes <= MAX_SERIALIZED_SNAPSHOT_BYTES {
            break;
        }
        let text_length = object
            .get("text")
            .and_then(Value::as_str)
            .map(utf16_length)
            .unwrap_or(0);
        if text_length > 0 {
            object.insert("truncated".to_string(), Value::Bool(true));
            let excess = bytes - MAX_SERIALIZED_SNAPSHOT_BYTES;
            let new_length = text_length.saturating_sub(excess.max(1));
            let text = object
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            object.insert("text".to_string(), Value::String(slice_utf16(&text, new_length)));
        } else if object
            .get("elements")
            .and_then(Value::as_array)
            .is_some_and(|elements| !elements.is_empty())
        {
            if let Some(elements) = object.get_mut("elements").and_then(Value::as_array_mut) {
                elements.pop();
            }
            object.insert("truncated".to_string(), Value::Bool(true));
        } else if object
            .get("diagnostics")
            .and_then(Value::as_array)
            .is_some_and(|entries| !entries.is_empty())
        {
            if let Some(entries) = object.get_mut("diagnostics").and_then(Value::as_array_mut) {
                entries.remove(0);
            }
        } else if object
            .get("actions")
            .and_then(Value::as_array)
            .is_some_and(|entries| !entries.is_empty())
        {
            if let Some(entries) = object.get_mut("actions").and_then(Value::as_array_mut) {
                entries.remove(0);
            }
        } else {
            return Err("Browser snapshot exceeds its serialized size limit.".to_string());
        }
    }
    Ok(Value::Object(object))
}

fn string_value_field(value: &Value, name: &str) -> String {
    field(value, name).and_then(Value::as_str).unwrap_or_default().to_string()
}

fn ax_value(value: Option<&Value>) -> String {
    match value.and_then(|record| field(record, "value")) {
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::Bool(flag)) => flag.to_string(),
        _ => String::new(),
    }
}

fn node_attributes(value: Option<&Value>) -> HashMap<String, String> {
    let strings: Vec<String> = match value {
        Some(Value::Array(entries)) => entries
            .iter()
            .filter_map(|entry| entry.as_str().map(ToString::to_string))
            .collect(),
        _ => Vec::new(),
    };
    let mut result = HashMap::new();
    let mut index = 0;
    while index + 1 < strings.len() {
        result.insert(strings[index].to_lowercase(), strings[index + 1].clone());
        index += 2;
    }
    result
}

fn utf16_slice(text: &str, limit: usize) -> String {
    let mut units = 0usize;
    let mut output = String::new();
    for character in text.chars() {
        let width = character.len_utf16();
        if units + width > limit {
            break;
        }
        units += width;
        output.push(character);
    }
    output
}

fn fallback_role(node: &Value) -> String {
    let local = string_value_field(node, "localName");
    let tag_source = if local.is_empty() {
        string_value_field(node, "nodeName")
    } else {
        local
    };
    let tag = tag_source.to_lowercase();
    let attributes = node_attributes(field(node, "attributes"));
    let role_attribute = attributes.get("role").cloned().unwrap_or_default();
    let role = role_attribute.split_whitespace().next().unwrap_or("").to_lowercase();
    if !role.is_empty() && role != "none" && role != "presentation" {
        return role;
    }
    if tag == "button" || tag == "summary" {
        return "button".to_string();
    }
    if tag == "a" {
        return "link".to_string();
    }
    if tag == "select" {
        return if attributes.contains_key("multiple") {
            "listbox".to_string()
        } else {
            "combobox".to_string()
        };
    }
    if tag == "textarea" || attributes.contains_key("contenteditable") {
        return "textbox".to_string();
    }
    if tag != "input" {
        return String::new();
    }
    match attributes.get("type").map(String::as_str) {
        Some("checkbox") => "checkbox".to_string(),
        Some("radio") => "radio".to_string(),
        Some("range") => "slider".to_string(),
        Some("number") => "spinbutton".to_string(),
        Some("button") | Some("submit") | Some("reset") | Some("image") => "button".to_string(),
        _ => "textbox".to_string(),
    }
}

fn control_identity(node: &Value, ax: Option<&Value>, visible_text: &str) -> (String, String) {
    if let Some(ax_node) = ax.filter(|candidate| field(candidate, "ignored") != Some(&Value::Bool(true))) {
        let mut role = ax_value(field(ax_node, "role")).to_lowercase();
        if role.is_empty() {
            role = fallback_role(node);
        }
        return (role, utf16_slice(&ax_value(field(ax_node, "name")), 500));
    }
    let attributes = node_attributes(field(node, "attributes"));
    let role = fallback_role(node);
    let value = if string_value_field(node, "localName") == "input" && role == "button" {
        attributes
            .get("value")
            .filter(|text| !text.is_empty())
            .or_else(|| attributes.get("alt"))
            .cloned()
            .unwrap_or_default()
    } else {
        String::new()
    };
    let name = [
        attributes.get("aria-label").cloned().unwrap_or_default(),
        visible_text.to_string(),
        value,
        attributes.get("placeholder").cloned().unwrap_or_default(),
        attributes.get("title").cloned().unwrap_or_default(),
    ]
    .into_iter()
    .find(|part| !part.is_empty())
    .unwrap_or_default();
    (role, utf16_slice(&name, 500))
}

fn ax_identity(node: &Value, ax: Option<&Value>) -> (String, String) {
    let role = ax
        .map(|candidate| ax_value(field(candidate, "role")).to_lowercase())
        .filter(|text| !text.is_empty())
        .unwrap_or_else(|| fallback_role(node));
    let name = ax
        .map(|candidate| utf16_slice(&ax_value(field(candidate, "name")), 500))
        .unwrap_or_default();
    (role, name)
}

#[derive(Serialize)]
struct IdentityOut {
    role: String,
    name: String,
}

#[derive(Serialize)]
struct IdentitiesOut {
    identities: Vec<IdentityOut>,
}

#[derive(Serialize)]
struct RolesOut {
    roles: Vec<String>,
}

fn item_node(item: &Value) -> &Value {
    field(item, "node").unwrap_or(&Value::Null)
}

fn item_ax(item: &Value) -> Option<&Value> {
    match field(item, "ax") {
        Some(Value::Null) | None => None,
        Some(value) => Some(value),
    }
}

fn opt_num(value: &Value, name: &str) -> Option<f64> {
    field(value, name).and_then(Value::as_f64)
}

fn resolve_environment(request: &Request) -> Result<Value, String> {
    let args = request.args.clone().unwrap_or(Value::Null);
    let current = request.environment.clone().unwrap_or(Value::Null);
    let bounds = request.bounds.clone().unwrap_or(Value::Null);
    let browser_dimension = request.browser_dimension.unwrap_or(16_384);
    let preset = field(&args, "preset").and_then(Value::as_str).map(ToString::to_string);
    let preset_size: Option<(f64, f64, f64)> = match preset.as_deref() {
        Some("desktop") => Some((1440.0, 900.0, 1.0)),
        Some("tablet") => Some((820.0, 1180.0, 2.0)),
        Some("mobile") => Some((390.0, 844.0, 3.0)),
        _ => None,
    };
    let explicit_scale = opt_num(&args, "deviceScaleFactor");
    let current_viewport = field(&current, "viewport").cloned().unwrap_or(Value::Null);
    let current_mode = field(&current_viewport, "mode").and_then(Value::as_str).unwrap_or("").to_string();
    let scale_converts_fill = explicit_scale.is_some()
        && (preset.as_deref() == Some("fill") || (preset.is_none() && current_mode == "fill"));
    let requested_width = opt_num(&args, "width")
        .or_else(|| preset_size.map(|size| size.0))
        .unwrap_or_else(|| {
            if preset.as_deref() == Some("fill") || scale_converts_fill {
                opt_num(&bounds, "width").unwrap_or(0.0)
            } else {
                opt_num(&current_viewport, "width").unwrap_or(0.0)
            }
        });
    let requested_height = opt_num(&args, "height")
        .or_else(|| preset_size.map(|size| size.1))
        .unwrap_or_else(|| {
            if preset.as_deref() == Some("fill") || scale_converts_fill {
                opt_num(&bounds, "height").unwrap_or(0.0)
            } else {
                opt_num(&current_viewport, "height").unwrap_or(0.0)
            }
        });
    let width = requested_width.round() as i64;
    let height = requested_height.round() as i64;
    let mode = if preset.as_deref() == Some("fill") && explicit_scale.is_none() {
        "fill"
    } else if preset.is_some()
        || field(&args, "width").is_some_and(|value| !value.is_null())
        || field(&args, "height").is_some_and(|value| !value.is_null())
        || explicit_scale.is_some()
    {
        "custom"
    } else {
        match current_mode.as_str() {
            "fill" => "fill",
            _ => "custom",
        }
    };
    let minimum_width = if mode == "fill" { 1 } else { 320 };
    let minimum_height = if mode == "fill" { 1 } else { 240 };
    if width < minimum_width || width > browser_dimension || height < minimum_height || height > browser_dimension {
        return Err("Viewport dimensions are outside the supported range.".to_string());
    }
    let scale = if mode == "fill" {
        1.0
    } else {
        explicit_scale
            .or_else(|| preset_size.map(|size| size.2))
            .unwrap_or_else(|| opt_num(&current_viewport, "deviceScaleFactor").unwrap_or(1.0))
    };
    if scale < 0.5 || scale > 4.0 {
        return Err("deviceScaleFactor must be between 0.5 and 4.".to_string());
    }
    if width as f64 * height as f64 * scale * scale > 8_388_608.0 {
        return Err("The physical viewport must not exceed 8,388,608 pixels.".to_string());
    }
    let current_preset = field(&current_viewport, "preset")
        .filter(|value| !value.is_null())
        .and_then(Value::as_str)
        .map(ToString::to_string);
    let resolved_preset: Option<String> = match preset.as_deref() {
        Some("desktop" | "tablet" | "mobile") => preset.clone(),
        Some("custom" | "fill") => None,
        _ => current_preset,
    };
    let color_scheme = field(&args, "colorScheme")
        .and_then(Value::as_str)
        .map(ToString::to_string)
        .unwrap_or_else(|| text_field(&current, "colorScheme"));
    let reduced_motion = field(&args, "reducedMotion")
        .and_then(Value::as_bool)
        .unwrap_or_else(|| field(&current, "reducedMotion").and_then(Value::as_bool).unwrap_or(false));
    Ok(serde_json::json!({
        "viewport": {
            "mode": mode,
            "width": width,
            "height": height,
            "deviceScaleFactor": scale,
            "preset": resolved_preset,
        },
        "colorScheme": color_scheme,
        "reducedMotion": reduced_motion,
    }))
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(|character: char| character.is_whitespace() || character == '\u{FEFF}')
}

fn text_matches(actual: &str, expected: &str, exact: bool) -> bool {
    let left = js_trim(actual).to_lowercase();
    let right = js_trim(expected).to_lowercase();
    if exact {
        left == right
    } else {
        left.contains(&right)
    }
}

fn id_number(value: f64) -> Value {
    if value.fract() == 0.0 && value.abs() <= 9_007_199_254_740_992.0 {
        Value::Number(serde_json::Number::from(value as i64))
    } else {
        serde_json::Number::from_f64(value).map(Value::Number).unwrap_or(Value::Null)
    }
}

fn semantic_ax_matches(request: &Request) -> Vec<Value> {
    let actionable: std::collections::HashSet<String> = request
        .actionable_roles
        .clone()
        .unwrap_or_default()
        .into_iter()
        .collect();
    let allow_non_actionable = request.allow_non_actionable_role.unwrap_or(false);
    let limit = request.limit.unwrap_or(5);
    let target = request.target.clone().unwrap_or(Value::Null);
    let target_kind = field(&target, "kind").and_then(Value::as_str).unwrap_or("");
    let target_role = field(&target, "role").and_then(Value::as_str).unwrap_or("").to_lowercase();
    let target_name = field(&target, "name")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty());
    let target_text = field(&target, "text").and_then(Value::as_str).unwrap_or("");
    let exact = field(&target, "exact").and_then(Value::as_bool).unwrap_or(false);
    let mut seen: HashSet<u64> = HashSet::new();
    let mut matches: Vec<Value> = Vec::new();
    'frames: for frame in request.frames.clone().unwrap_or_default() {
        for node in &frame {
            if field(node, "ignored") == Some(&Value::Bool(true)) {
                continue;
            }
            let Some(backend_node_id) = field(node, "backendDOMNodeId")
                .and_then(Value::as_f64)
                .filter(|value| value.is_finite() && *value != 0.0)
            else {
                continue;
            };
            let role = ax_value(field(node, "role")).to_lowercase();
            if !seen.insert(backend_node_id.to_bits()) {
                continue;
            }
            let name = utf16_slice(&ax_value(field(node, "name")), 500);
            let description = utf16_slice(&ax_value(field(node, "description")), 500);
            let matched = if target_kind == "role" {
                (allow_non_actionable || actionable.contains(&role))
                    && role == target_role
                    && target_name.is_none_or(|expected| text_matches(&name, expected, exact))
            } else if target_kind == "text" {
                actionable.contains(&role)
                    && [name.clone(), description].iter().any(|value| text_matches(value, target_text, exact))
            } else {
                false
            };
            if !matched {
                continue;
            }
            let mut object = Map::new();
            object.insert("backendNodeId".to_string(), id_number(backend_node_id));
            if let Some(session_id) = &request.session_id {
                object.insert("sessionId".to_string(), Value::String(session_id.clone()));
            }
            if let Some(target_id) = &request.target_id {
                object.insert("targetId".to_string(), Value::String(target_id.clone()));
            }
            object.insert("role".to_string(), Value::String(role));
            object.insert("name".to_string(), Value::String(name));
            matches.push(Value::Object(object));
            if (matches.len() as i64) >= limit {
                break 'frames;
            }
        }
    }
    matches
}

fn is_hex32(value: &str) -> bool {
    value.len() == 32
        && value
            .chars()
            .all(|character| character.is_ascii_digit() || ('a'..='f').contains(&character))
}

fn is_persistable_url(value: &str) -> bool {
    let cleaned: String = value.chars().filter(|character| !matches!(character, '\t' | '\n' | '\r')).collect();
    let trimmed = cleaned.trim_matches(|character: char| character <= ' ');
    let Some(colon) = trimmed.find(':') else {
        return false;
    };
    let scheme = &trimmed[..colon];
    if scheme.is_empty()
        || !scheme.chars().next().is_some_and(|character| character.is_ascii_alphabetic())
        || !scheme
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '+' | '-' | '.'))
    {
        return false;
    }
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return false;
    }
    let rest = &trimmed[colon + 1..];
    let authority = rest.strip_prefix("//").unwrap_or(rest);
    let host_end = authority.find(['/', '?', '#']).unwrap_or(authority.len());
    let host = &authority[..host_end];
    let hostport = host.rsplit('@').next().unwrap_or(host);
    !hostport.is_empty()
}

fn default_environment() -> Value {
    serde_json::json!({
        "viewport": { "mode": "fill", "width": 1200, "height": 800, "deviceScaleFactor": 1, "preset": null },
        "colorScheme": "system",
        "reducedMotion": false,
    })
}

fn validated_environment(value: Option<&Value>, browser_dimension: i64) -> Option<Value> {
    let environment = value?;
    let viewport = field(environment, "viewport")?;
    let mode = field(viewport, "mode").and_then(Value::as_str)?;
    if mode != "fill" && mode != "custom" {
        return None;
    }
    let minimum_width = if mode == "fill" { 1.0 } else { 320.0 };
    let minimum_height = if mode == "fill" { 1.0 } else { 240.0 };
    let width = field(viewport, "width").and_then(Value::as_f64)?;
    if width < minimum_width || width > browser_dimension as f64 {
        return None;
    }
    let height = field(viewport, "height").and_then(Value::as_f64)?;
    if height < minimum_height || height > browser_dimension as f64 {
        return None;
    }
    let scale = field(viewport, "deviceScaleFactor").and_then(Value::as_f64)?;
    if scale < 0.5 || scale > 4.0 || width * height * scale * scale > 8_388_608.0 {
        return None;
    }
    let preset = field(viewport, "preset")?;
    if !preset.is_null()
        && !matches!(
            preset.as_str(),
            Some("desktop") | Some("tablet") | Some("mobile")
        )
    {
        return None;
    }
    let color_scheme = field(environment, "colorScheme").and_then(Value::as_str)?;
    if color_scheme != "light" && color_scheme != "dark" && color_scheme != "system" {
        return None;
    }
    let reduced_motion = field(environment, "reducedMotion").and_then(Value::as_bool)?;
    Some(serde_json::json!({
        "viewport": {
            "mode": mode,
            "width": field(viewport, "width").cloned().unwrap_or(Value::Null),
            "height": field(viewport, "height").cloned().unwrap_or(Value::Null),
            "deviceScaleFactor": field(viewport, "deviceScaleFactor").cloned().unwrap_or(Value::Null),
            "preset": preset.clone(),
        },
        "colorScheme": color_scheme,
        "reducedMotion": reduced_motion,
    }))
}

fn stored_shared_thread_ids(value: Option<&Value>, identifier_limit: i64) -> Vec<String> {
    let Some(entries) = value.and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut ids: Vec<String> = Vec::new();
    for entry in entries {
        if let Some(id) = entry.as_str()
            && !id.is_empty()
            && (id.len() as i64) <= identifier_limit
            && !ids.iter().any(|seen| seen == id)
        {
            ids.push(id.to_string());
        }
    }
    ids.truncate(64);
    ids
}

fn stored_browser_tab(value: &Value, identifier_limit: i64, browser_url_limit: i64, browser_dimension: i64) -> Option<Value> {
    let object = value.as_object()?;
    let id = object.get("id").and_then(Value::as_str)?;
    if id.is_empty() || (id.len() as i64) > identifier_limit {
        return None;
    }
    let url = object.get("url").and_then(Value::as_str)?;
    if (url.len() as i64) > browser_url_limit || !is_persistable_url(url) {
        return None;
    }
    let owner_thread = object.get("ownerThreadId")?;
    match owner_thread {
        Value::Null => {}
        Value::String(thread) => {
            if (thread.len() as i64) > identifier_limit {
                return None;
            }
        }
        _ => return None,
    }
    let owner_agent = match object.get("ownerAgentId") {
        None => object.get("ownerBotId").cloned().unwrap_or(Value::Null),
        Some(agent) => agent.clone(),
    };
    match &owner_agent {
        Value::Null => {}
        Value::String(agent) => {
            if (agent.len() as i64) > identifier_limit {
                return None;
            }
        }
        _ => return None,
    }
    let agent_session = match object.get("agentSession") {
        None => None,
        Some(Value::String(session)) if is_hex32(session) => Some(session.clone()),
        Some(_) => return None,
    };
    let profile = match object.get("profile") {
        None => None,
        Some(Value::String(profile)) if is_hex32(profile) => Some(profile.clone()),
        Some(_) => return None,
    };
    let environment = validated_environment(object.get("environment"), browser_dimension);
    let shared_ids = stored_shared_thread_ids(object.get("sharedThreadIds"), identifier_limit);
    let mut tab = Map::new();
    tab.insert("id".to_string(), Value::String(id.to_string()));
    tab.insert("url".to_string(), Value::String(url.to_string()));
    tab.insert("ownerThreadId".to_string(), owner_thread.clone());
    tab.insert("ownerAgentId".to_string(), owner_agent);
    if let Some(environment) = environment {
        tab.insert("environment".to_string(), environment);
    }
    if let Some(session) = agent_session {
        tab.insert("agentSession".to_string(), Value::String(session));
    }
    if let Some(profile) = profile {
        tab.insert("profile".to_string(), Value::String(profile));
    }
    if !shared_ids.is_empty() {
        let values: Vec<Value> = shared_ids.into_iter().map(Value::String).collect();
        tab.insert("sharedThreadIds".to_string(), Value::Array(values));
    }
    Some(Value::Object(tab))
}

fn stored_browser_state(request: &Request) -> Value {
    let identifier_limit = request.identifier_limit.unwrap_or(128);
    let browser_url_limit = request.browser_url_limit.unwrap_or(8_192);
    let browser_dimension = request.browser_dimension.unwrap_or(16_384);
    let version = request.version.unwrap_or(2);
    let file = request.file.clone().unwrap_or(Value::Null);
    let mut tabs: Vec<Value> = Vec::new();
    if let Some(entries) = field(&file, "tabs").and_then(Value::as_array) {
        for entry in entries {
            let Some(mut tab) = stored_browser_tab(entry, identifier_limit, browser_url_limit, browser_dimension) else {
                continue;
            };
            let environment = if version == 2 {
                field(&tab, "environment").cloned()
            } else {
                None
            }
            .unwrap_or_else(default_environment);
            if let Some(object) = tab.as_object_mut() {
                object.insert("environment".to_string(), environment);
            }
            tabs.push(tab);
        }
    }
    let mut seen: Vec<String> = Vec::new();
    tabs.retain(|tab| {
        let id = text_field(tab, "id");
        if seen.contains(&id) {
            false
        } else {
            seen.push(id);
            true
        }
    });
    let active_tab_id = match field(&file, "activeTabId") {
        Some(Value::String(id)) => Value::String(id.clone()),
        _ => Value::Null,
    };
    serde_json::json!({
        "version": 2,
        "activeTabId": active_tab_id,
        "tabs": tabs,
    })
}

#[derive(Clone, Copy)]
enum DocumentKind {
    Digits,
    Word,
    Plain,
}

fn is_regex_space(character: char) -> bool {
    matches!(
        character,
        '\u{0009}'..='\u{000d}'
            | '\u{0020}'
            | '\u{00a0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200a}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202f}'
            | '\u{205f}'
            | '\u{3000}'
            | '\u{feff}'
    )
}

fn replace_card_number(text: &str, digits: &str) -> String {
    let hay: Vec<char> = text.chars().collect();
    let needle: Vec<char> = digits.chars().collect();
    if needle.is_empty() {
        return text.to_string();
    }
    let replacement = format!("•••• {}", digits.chars().skip(digits.chars().count() - 4).collect::<String>());
    let mut result = String::new();
    let mut index = 0usize;
    while index < hay.len() {
        let mut matched = index == 0 || !hay[index - 1].is_ascii_digit();
        let mut position = index;
        if matched {
            for (offset, digit) in needle.iter().enumerate() {
                if offset > 0 {
                    while position < hay.len() && (is_regex_space(hay[position]) || matches!(hay[position], '.' | '-')) {
                        position += 1;
                    }
                }
                if position < hay.len() && hay[position] == *digit {
                    position += 1;
                } else {
                    matched = false;
                    break;
                }
            }
        }
        if matched && (position >= hay.len() || !hay[position].is_ascii_digit()) {
            result.push_str(&replacement);
            index = position;
        } else {
            result.push(hay[index]);
            index += 1;
        }
    }
    result
}

fn is_word_character(character: char) -> bool {
    character.is_alphabetic() || character.is_numeric()
}

fn replace_document_value(text: &str, value: &str, kind: DocumentKind) -> String {
    let hay: Vec<char> = text.chars().collect();
    let needle: Vec<char> = value.chars().collect();
    if needle.is_empty() || needle.len() > hay.len() {
        return text.to_string();
    }
    let mut result = String::new();
    let mut index = 0usize;
    while index < hay.len() {
        let boundary_before = match kind {
            DocumentKind::Digits => index == 0 || !hay[index - 1].is_ascii_digit(),
            DocumentKind::Word => index == 0 || !is_word_character(hay[index - 1]),
            DocumentKind::Plain => true,
        };
        let end = index + needle.len();
        let boundary_after = match kind {
            DocumentKind::Digits => end >= hay.len() || !hay[end].is_ascii_digit(),
            DocumentKind::Word => end >= hay.len() || !is_word_character(hay[end]),
            DocumentKind::Plain => true,
        };
        if end <= hay.len() && boundary_before && boundary_after && hay[index..end] == needle[..] {
            result.push_str("•••");
            index = end;
        } else {
            result.push(hay[index]);
            index += 1;
        }
    }
    result
}

fn scrub_text(text: &str, numbers: &[String], document_values: &[(String, DocumentKind)]) -> String {
    let mut result = text.to_string();
    for digits in numbers {
        result = replace_card_number(&result, digits);
    }
    for (value, kind) in document_values {
        result = replace_document_value(&result, value, *kind);
    }
    result
}

fn document_values_of(request: &Request) -> Vec<(String, DocumentKind)> {
    let mut values = Vec::new();
    if let Some(entries) = &request.document_values {
        for entry in entries {
            let value = text_field(entry, "value");
            if value.is_empty() {
                continue;
            }
            let kind = match field(entry, "kind").and_then(Value::as_str) {
                Some("digits") => DocumentKind::Digits,
                Some("word") => DocumentKind::Word,
                _ => DocumentKind::Plain,
            };
            values.push((value, kind));
        }
    }
    values
}

fn scrub_value(value: &mut Value, numbers: &[String], document_values: &[(String, DocumentKind)]) {
    match value {
        Value::String(text) => {
            *text = scrub_text(text, numbers, document_values);
        }
        Value::Array(entries) => {
            for entry in entries {
                scrub_value(entry, numbers, document_values);
            }
        }
        Value::Object(entries) => {
            for entry in entries.values_mut() {
                scrub_value(entry, numbers, document_values);
            }
        }
        _ => {}
    }
}

fn js_number_text(value: f64) -> String {
    if value == value.trunc() && value.abs() < 9_007_199_254_740_992.0 {
        (value as i64).to_string()
    } else {
        serde_json::to_string(&serde_json::json!(value)).unwrap_or_default()
    }
}

fn trim_js_whitespace(text: &str) -> &str {
    text.trim_matches(|character: char| is_regex_space(character))
}

fn parse_card_description(value: &Value) -> Option<Value> {
    let connected = field(value, "connected").and_then(Value::as_bool)?;
    let secure = field(value, "secure").and_then(Value::as_bool)?;
    let origin = field(value, "origin").and_then(Value::as_str)?;
    let tag = field(value, "tag").and_then(Value::as_str)?;
    let field_type = field(value, "type").and_then(Value::as_str)?;
    let multiple = field(value, "multiple").and_then(Value::as_bool)?;
    let disabled = field(value, "disabled").and_then(Value::as_bool)?;
    let max_length = field(value, "maxLength").and_then(Value::as_f64)?;
    let placeholder = field(value, "placeholder").and_then(Value::as_str)?;
    let sends_get = field(value, "sendsGet").and_then(Value::as_bool)?;
    let network = field(value, "network").and_then(Value::as_bool)?;
    Some(serde_json::json!({
        "connected": connected,
        "secure": secure,
        "origin": origin,
        "tag": tag,
        "type": field_type,
        "multiple": multiple,
        "disabled": disabled,
        "maxLength": max_length,
        "placeholder": placeholder,
        "sendsGet": sends_get,
        "network": network,
    }))
}

fn card_field_accepts(field_name: &str, description: &Value) -> bool {
    let tag = text_field(description, "tag");
    let multiple = field(description, "multiple").and_then(Value::as_bool).unwrap_or(false);
    if tag == "select" {
        return !multiple && matches!(field_name, "expMonth" | "expYear");
    }
    tag == "input"
        && matches!(
            text_field(description, "type").as_str(),
            "" | "text" | "tel" | "number" | "password" | "search"
        )
}

fn scan_separator(chars: &[char], start: usize) -> (usize, String) {
    let mut position = start;
    while position < chars.len() && is_regex_space(chars[position]) {
        position += 1;
    }
    if position < chars.len() && matches!(chars[position], '/' | '-' | '.') {
        position += 1;
        while position < chars.len() && is_regex_space(chars[position]) {
            position += 1;
        }
    }
    (position, chars[start..position].iter().collect())
}

fn expiry_text(month: &str, year: &str, description: &Value) -> String {
    let short = if year.chars().count() >= 2 {
        year.chars().skip(year.chars().count() - 2).collect::<String>()
    } else {
        year.to_string()
    };
    let placeholder = trim_js_whitespace(&text_field(description, "placeholder")).to_string();
    let max_length = field(description, "maxLength").and_then(Value::as_f64).unwrap_or(0.0);
    let chars: Vec<char> = placeholder.chars().collect();
    if chars.len() >= 2 && chars[0].eq_ignore_ascii_case(&'m') && chars[1].eq_ignore_ascii_case(&'m') {
        let (after_separator, separator) = scan_separator(&chars, 2);
        let letter = chars.get(after_separator).copied();
        let mut run = 0usize;
        if let Some(letter) = letter {
            if !letter.is_ascii_alphabetic() {
                let _ = run;
            } else {
                let mut position = after_separator;
                while position < chars.len() && chars[position].eq_ignore_ascii_case(&letter) {
                    position += 1;
                    run += 1;
                }
                if position == chars.len() && (run == 2 || run == 4) {
                    return format!("{month}{separator}{}", if run == 4 { year } else { short.as_str() });
                }
            }
        }
    }
    if chars.len() >= 4 && chars[..2].iter().all(|character| character.is_ascii_digit()) {
        let (after_separator, separator) = scan_separator(&chars, 2);
        let digits = |from: usize, to: usize| -> bool {
            (from..to).all(|index| chars[index].is_ascii_digit())
        };
        if after_separator + 2 <= chars.len() && digits(after_separator, after_separator + 2) {
            let end = after_separator + 2;
            if end == chars.len() {
                return format!("{month}{separator}{short}");
            }
            if end + 2 == chars.len() && digits(end, end + 2) {
                return format!("{month}{separator}{year}");
            }
        }
    }
    match max_length as i64 {
        4 => format!("{month}{short}"),
        6 => format!("{month}{year}"),
        7 => format!("{month}/{year}"),
        _ => format!("{month}/{short}"),
    }
}

fn card_field_text(field_name: &str, card: &Value, description: &Value) -> Option<String> {
    let month_number = opt_num(card, "expMonth").unwrap_or(0.0);
    let month_text = js_number_text(month_number);
    let month = if month_text.chars().count() < 2 {
        format!("0{month_text}")
    } else {
        month_text
    };
    let year_number = opt_num(card, "expYear").unwrap_or(0.0);
    let year = js_number_text(year_number);
    let from_text = |text: String| if text.is_empty() { None } else { Some(text) };
    match field_name {
        "number" => {
            let digits: String = text_field(card, "number").chars().filter(|character| character.is_ascii_digit()).collect();
            from_text(digits)
        }
        "securityCode" => from_text(text_field(card, "securityCode")),
        "nameOnCard" => from_text(trim_js_whitespace(&text_field(card, "nameOnCard")).to_string()),
        "expMonth" => Some(month),
        "expYear" => {
            let placeholder = text_field(description, "placeholder");
            let max_length = field(description, "maxLength").and_then(Value::as_f64).unwrap_or(0.0);
            let trimmed = trim_js_whitespace(&placeholder);
            let lowered = trimmed.to_lowercase();
            let two_digits = lowered.chars().count() == 2 && lowered.chars().all(|character| character.is_ascii_digit());
            if max_length == 2.0 || matches!(lowered.as_str(), "yy" | "aa" | "jj") || two_digits {
                Some(if year.chars().count() >= 2 {
                    year.chars().skip(year.chars().count() - 2).collect()
                } else {
                    year.clone()
                })
            } else {
                Some(year)
            }
        }
        "expiry" => Some(expiry_text(&month, &year, description)),
        _ => None,
    }
}

fn card_field_fill(request: &Request) -> Value {
    let card = request.card.clone().unwrap_or(Value::Null);
    let field_name = request.field.clone().unwrap_or_default();
    let description = request.description.clone().map(|value| parse_card_description(&value)).unwrap_or(None);
    let (description_json, accepts, text) = match &description {
        None => (Value::Null, false, None),
        Some(description) => {
            let accepts = card_field_accepts(&field_name, description);
            let text = card_field_text(&field_name, &card, description);
            (description.clone(), accepts, text)
        }
    };
    serde_json::json!({
        "description": description_json,
        "accepts": accepts,
        "text": text,
    })
}

fn is_uuid_v4(value: &str) -> bool {
    let chars: Vec<char> = value.chars().collect();
    if chars.len() != 36 {
        return false;
    }
    let hex = |character: char| character.is_ascii_hexdigit();
    for index in [0..8, 9..13, 14..18, 19..23, 24..36] {
        if !chars[index].iter().all(|character| hex(*character)) {
            return false;
        }
    }
    chars[8] == '-' && chars[13] == '-' && chars[14] == '4' && chars[18] == '-' && "89abAB".contains(chars[19])
}

fn is_generated_agent_id(value: &str) -> bool {
    let rest = value
        .strip_prefix("agent-")
        .or_else(|| value.strip_prefix("bot-"));
    rest.is_some_and(is_uuid_v4)
}

fn legacy_agent_id(agent_id: &str) -> String {
    if agent_id.starts_with("agent-") && is_generated_agent_id(agent_id) {
        format!("bot-{}", &agent_id["agent-".len()..])
    } else {
        agent_id.to_string()
    }
}

fn legacy_thread_id(agent_id: &str, thread_id: &str) -> String {
    thread_id.replacen(agent_id, &legacy_agent_id(agent_id), 1)
}

fn reown_stored_tabs(request: &Request) -> Value {
    let tabs = request.items.clone().unwrap_or_default();
    let agents = request.agents.clone().unwrap_or_default();
    let owner_of = |tab: &Value| -> Option<Value> {
        let tab_agent = field(tab, "ownerAgentId").and_then(Value::as_str).map(ToString::to_string);
        let tab_thread = field(tab, "ownerThreadId").and_then(Value::as_str).map(ToString::to_string);
        for claim in 0..4 {
            for agent in &agents {
                let matched = match claim {
                    0 => tab_agent.is_some() && text_field(agent, "id") == tab_agent.clone().unwrap_or_default(),
                    1 => tab_thread.is_some() && text_field(agent, "threadId") == tab_thread.clone().unwrap_or_default(),
                    2 => {
                        tab_agent.is_some()
                            && legacy_agent_id(&text_field(agent, "id")) == tab_agent.clone().unwrap_or_default()
                    }
                    _ => {
                        tab_thread.is_some()
                            && legacy_thread_id(&text_field(agent, "id"), &text_field(agent, "threadId"))
                                == tab_thread.clone().unwrap_or_default()
                    }
                };
                if matched {
                    return Some(agent.clone());
                }
            }
        }
        None
    };
    let tabs: Vec<Value> = tabs
        .iter()
        .map(|tab| {
            let tab_agent = field(tab, "ownerAgentId").and_then(Value::as_str).map(ToString::to_string);
            let tab_thread = field(tab, "ownerThreadId").and_then(Value::as_str).map(ToString::to_string);
            if tab_agent.is_none() && tab_thread.is_none() {
                return tab.clone();
            }
            let Some(owner) = owner_of(tab) else {
                return tab.clone();
            };
            let new_thread: Option<String> = match (&tab_thread, field(&owner, "threadId").and_then(Value::as_str)) {
                (Some(_), Some(owner_thread)) => Some(owner_thread.to_string()),
                _ => tab_thread.clone(),
            };
            let new_agent: Option<String> = tab_agent.as_ref().map(|_| text_field(&owner, "id"));
            if new_thread == tab_thread && new_agent == tab_agent {
                return tab.clone();
            }
            let mut reowned = tab.clone();
            if let Some(object) = reowned.as_object_mut() {
                object.insert(
                    "ownerThreadId".to_string(),
                    new_thread.map(Value::String).unwrap_or(Value::Null),
                );
                object.insert(
                    "ownerAgentId".to_string(),
                    new_agent.map(Value::String).unwrap_or(Value::Null),
                );
            }
            reowned
        })
        .collect();
    serde_json::json!({ "tabs": tabs })
}

fn unchanged_since(request: &Request) -> Value {
    let revision = request.revision.unwrap_or(0);
    let previous_revision = request.previous_revision;
    let previous: Vec<Value> = request.agents.clone().unwrap_or_default();
    let records = request.items.clone().unwrap_or_default();
    let values: Vec<Value> = records
        .iter()
        .map(|record| {
            let Some(previous_revision) = previous_revision else {
                return serde_json::json!(revision);
            };
            let reference = text_field(record, "ref");
            let suffix: String = match reference.find(':') {
                Some(index) => reference[index..].to_string(),
                None => reference.chars().last().map(|character| character.to_string()).unwrap_or_default(),
            };
            let key = format!("{previous_revision}{suffix}");
            let entry = previous.iter().find(|entry| text_field(entry, "key") == key);
            let Some(entry) = entry else {
                return serde_json::json!(revision);
            };
            let previous_element = field(entry, "element").cloned().unwrap_or(Value::Null);
            let current_element = field(record, "element").cloned().unwrap_or(Value::Null);
            if element_body(&previous_element) != element_body(&current_element) {
                return serde_json::json!(revision);
            }
            match field(entry, "unchangedSince").and_then(Value::as_i64) {
                Some(since) => serde_json::json!(since),
                None => serde_json::json!(previous_revision),
            }
        })
        .collect();
    serde_json::json!({ "values": values })
}

fn valid_picker_id(value: &str) -> bool {
    !value.is_empty()
        && value.chars().count() <= 64
        && value
            .chars()
            .all(|character| character.is_ascii_lowercase() || character.is_ascii_digit() || character == '-')
}

fn decode_picker_events(request: &Request) -> Value {
    let limits = request.limits.clone().unwrap_or(Value::Null);
    let limit = |name: &str| field(&limits, name).and_then(Value::as_i64).unwrap_or(0).max(0) as usize;
    let bounded = |value: Option<&Value>, limit: usize| -> String {
        match value.and_then(Value::as_str) {
            Some(text) => slice_utf16(text, limit),
            None => String::new(),
        }
    };
    let Some(entries) = request.value.as_ref().and_then(Value::as_array) else {
        return serde_json::json!({ "events": null });
    };
    let mut events: Vec<Value> = Vec::new();
    for entry in entries.iter().take(100) {
        let Some(entry) = entry.as_object() else {
            continue;
        };
        let kind = entry.get("kind").and_then(Value::as_str).unwrap_or("");
        if kind == "stop" {
            events.push(serde_json::json!({ "kind": "stop" }));
            continue;
        }
        if kind == "remove" {
            if let Some(id) = entry.get("id").and_then(Value::as_str)
                && valid_picker_id(id)
            {
                events.push(serde_json::json!({ "kind": "remove", "id": id }));
            }
            continue;
        }
        if kind != "save" {
            continue;
        }
        let Some(note) = entry.get("note").and_then(Value::as_object) else {
            continue;
        };
        let Some(id) = note.get("id").and_then(Value::as_str) else {
            continue;
        };
        if !valid_picker_id(id) {
            continue;
        }
        let Some(text) = note.get("text").and_then(Value::as_str) else {
            continue;
        };
        let trimmed = trim_js_whitespace(text);
        if trimmed.is_empty() {
            continue;
        }
        let Some(selector) = note.get("selector").and_then(Value::as_str) else {
            continue;
        };
        events.push(serde_json::json!({
            "kind": "save",
            "note": {
                "id": id,
                "text": slice_utf16(trimmed, limit("text")),
                "label": bounded(note.get("label"), limit("label")),
                "selector": slice_utf16(selector, limit("selector")),
                "html": bounded(note.get("html"), limit("html")),
                "elementText": bounded(note.get("elementText"), limit("elementText")),
                "source": bounded(note.get("source"), limit("source")),
            },
        }));
    }
    serde_json::json!({ "events": events })
}

fn normalize_modifier_name(value: &str) -> Option<&'static str> {
    match value.to_lowercase().as_str() {
        "cmd" | "command" | "meta" => Some("Meta"),
        "ctrl" | "control" => Some("Control"),
        "alt" | "option" => Some("Alt"),
        "shift" => Some("Shift"),
        _ => None,
    }
}

fn key_alias(lower: &str) -> Option<(String, String, Option<i64>, Option<String>)> {
    let entry = |key: &str, code: &str, key_code: i64, text: Option<&str>| {
        Some((
            key.to_string(),
            code.to_string(),
            Some(key_code),
            text.map(ToString::to_string),
        ))
    };
    match lower {
        "enter" => entry("Enter", "Enter", 13, Some("\r")),
        "tab" => entry("Tab", "Tab", 9, None),
        "escape" | "esc" => entry("Escape", "Escape", 27, None),
        "backspace" => entry("Backspace", "Backspace", 8, None),
        "delete" => entry("Delete", "Delete", 46, None),
        "space" => entry(" ", "Space", 32, Some(" ")),
        "arrowup" => entry("ArrowUp", "ArrowUp", 38, None),
        "arrowdown" => entry("ArrowDown", "ArrowDown", 40, None),
        "arrowleft" => entry("ArrowLeft", "ArrowLeft", 37, None),
        "arrowright" => entry("ArrowRight", "ArrowRight", 39, None),
        "home" => entry("Home", "Home", 36, None),
        "end" => entry("End", "End", 35, None),
        "pageup" => entry("PageUp", "PageUp", 33, None),
        "pagedown" => entry("PageDown", "PageDown", 34, None),
        "insert" => entry("Insert", "Insert", 45, None),
        "capslock" => entry("CapsLock", "CapsLock", 20, None),
        "numlock" => entry("NumLock", "NumLock", 144, None),
        "scrolllock" => entry("ScrollLock", "ScrollLock", 145, None),
        "printscreen" => entry("PrintScreen", "PrintScreen", 44, None),
        "pause" => entry("Pause", "Pause", 19, None),
        "shift" => entry("Shift", "ShiftLeft", 16, None),
        "control" => entry("Control", "ControlLeft", 17, None),
        "alt" => entry("Alt", "AltLeft", 18, None),
        "meta" => entry("Meta", "MetaLeft", 91, None),
        _ => {
            let number: i64 = lower.strip_prefix('f')?.parse().ok()?;
            if !(1..=24).contains(&number) || lower != format!("f{number}") {
                return None;
            }
            entry(&format!("F{number}"), &format!("F{number}"), 111 + number, None)
        }
    }
}

fn mac_native_virtual_key_code(key: &str, platform: &str) -> Option<i64> {
    if platform != "darwin" {
        return None;
    }
    match key {
        "ArrowUp" => Some(126),
        "ArrowDown" => Some(125),
        "Home" => Some(115),
        _ => None,
    }
}

fn us_key_code(character: char) -> Option<i64> {
    let symbol = match character {
        ' ' => Some(32),
        '`' | '~' => Some(192),
        '-' | '_' => Some(189),
        '=' | '+' => Some(187),
        '[' | '{' => Some(219),
        ']' | '}' => Some(221),
        '\\' | '|' => Some(220),
        ';' | ':' => Some(186),
        '\'' | '"' => Some(222),
        ',' | '<' => Some(188),
        '.' | '>' => Some(190),
        '/' | '?' => Some(191),
        '1' | '!' => Some(49),
        '2' | '@' => Some(50),
        '3' | '#' => Some(51),
        '4' | '$' => Some(52),
        '5' | '%' => Some(53),
        '6' | '^' => Some(54),
        '7' | '&' => Some(55),
        '8' | '*' => Some(56),
        '9' | '(' => Some(57),
        '0' | ')' => Some(48),
        _ => None,
    };
    if symbol.is_some() {
        return symbol;
    }
    if character.is_ascii_alphabetic() {
        return Some(character.to_ascii_uppercase() as i64);
    }
    None
}

fn normalize_key(key: &str, platform: &str) -> Result<Map<String, Value>, String> {
    let mut result = Map::new();
    if let Some((alias_key, code, key_code, text)) = key_alias(&key.to_lowercase()) {
        if let Some(text) = text {
            result.insert("text".to_string(), Value::String(text));
        }
        result.insert("key".to_string(), Value::String(alias_key.clone()));
        result.insert("code".to_string(), Value::String(code));
        if let Some(key_code) = key_code {
            result.insert("windowsVirtualKeyCode".to_string(), serde_json::json!(key_code));
        }
        if let Some(native) = mac_native_virtual_key_code(&alias_key, platform) {
            result.insert("nativeVirtualKeyCode".to_string(), serde_json::json!(native));
        }
        return Ok(result);
    }
    let valid_characters = key
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || "_-.,/;='[]`".contains(character));
    if key.encode_utf16().count() == 0 || key.encode_utf16().count() > 20 || !valid_characters {
        return Err(format!("Unsupported browser key: {key}"));
    }
    let single = key.encode_utf16().count() == 1;
    let upper = if single { key.to_uppercase() } else { key.to_string() };
    let code = if single && key.chars().next().is_some_and(|character| character.is_ascii_alphabetic()) {
        format!("Key{upper}")
    } else {
        upper
    };
    result.insert("key".to_string(), Value::String(key.to_string()));
    result.insert("code".to_string(), Value::String(code));
    if key.chars().count() == 1
        && let Some(character) = key.chars().next()
        && let Some(key_code) = us_key_code(character)
    {
        result.insert("windowsVirtualKeyCode".to_string(), serde_json::json!(key_code));
    }
    Ok(result)
}

fn shortcut_plan(request: &Request) -> Result<Value, String> {
    let shortcut = request.shortcut.clone().unwrap_or_default();
    let platform = request.platform.clone().unwrap_or_default();
    let mut parts: Vec<String> = shortcut
        .split('+')
        .map(trim_js_whitespace)
        .filter(|part| !part.is_empty())
        .map(ToString::to_string)
        .collect();
    if parts.is_empty() || parts.len() > 5 {
        return Err("Invalid browser shortcut.".to_string());
    }
    let Some(key) = parts.pop() else {
        return Err("Invalid browser shortcut.".to_string());
    };
    let mut modifier_names: Vec<Value> = Vec::new();
    for part in &parts {
        match normalize_modifier_name(part) {
            Some(modifier) => modifier_names.push(Value::String(modifier.to_string())),
            None => return Err(format!("Invalid browser shortcut: {shortcut}")),
        }
    }
    let normalized_full = normalize_key(&key, &platform)?;
    let key_text = normalized_full.get("text").and_then(Value::as_str).map(ToString::to_string);
    let mut normalized: Map<String, Value> = normalized_full
        .iter()
        .filter(|(name, _)| name.as_str() != "text")
        .map(|(name, value)| (name.clone(), value.clone()))
        .collect();
    let mut modifiers: i64 = 0;
    for name in &modifier_names {
        match name.as_str().unwrap_or("") {
            "Alt" => modifiers |= 1,
            "Control" => modifiers |= 2,
            "Meta" => modifiers |= 4,
            "Shift" => modifiers |= 8,
            _ => {}
        }
    }
    let shift_only = modifiers == 8;
    let single_unit = key.encode_utf16().count() == 1;
    let character = match &key_text {
        Some(text) => Some(text.clone()),
        None => {
            if !single_unit {
                None
            } else if shift_only {
                let character = key.chars().next().unwrap_or('\0');
                if character.is_ascii_alphabetic() {
                    Some(character.to_ascii_uppercase().to_string())
                } else {
                    None
                }
            } else {
                Some(key.clone())
            }
        }
    };
    if shift_only
        && key_text.is_none()
        && let Some(character) = &character
    {
        normalized.insert("key".to_string(), Value::String(character.clone()));
    }
    Ok(serde_json::json!({
        "modifierNames": modifier_names,
        "keyInfo": Value::Object(normalized),
        "modifiers": modifiers,
        "character": character,
    }))
}

fn newest_entries(entries: &[Value], undelivered: i64, limit: usize) -> Vec<Value> {
    if undelivered <= 0 {
        return Vec::new();
    }
    let count = (undelivered as usize).min(limit).min(entries.len());
    entries[entries.len() - count..].to_vec()
}

fn diagnostics_snapshot(request: &Request) -> Value {
    let diagnostics = request.items.clone().unwrap_or_default();
    let actions = request.agents.clone().unwrap_or_default();
    let added_diagnostics = request.added_diagnostics.unwrap_or(0);
    let delivered_diagnostics = request.delivered_diagnostics.unwrap_or(0);
    let added_actions = request.added_actions.unwrap_or(0);
    let delivered_actions = request.delivered_actions.unwrap_or(0);
    let filtered_diagnostics: Vec<Value> = newest_entries(&diagnostics, added_diagnostics - delivered_diagnostics, 100)
        .into_iter()
        .filter(|entry| !(text_field(entry, "kind") == "network" && text_field(entry, "level") == "info"))
        .collect();
    let diagnostic_skip = filtered_diagnostics.len().saturating_sub(20);
    let diagnostic_views: Vec<Value> = filtered_diagnostics.into_iter().skip(diagnostic_skip).collect();
    let filtered_actions: Vec<Value> = newest_entries(&actions, added_actions - delivered_actions, 100)
        .into_iter()
        .filter(|entry| {
            text_field(entry, "outcome") != "success"
                || field(entry, "detail").and_then(Value::as_str).is_some_and(|detail| !detail.is_empty())
        })
        .collect();
    let action_skip = filtered_actions.len().saturating_sub(10);
    let action_views: Vec<Value> = filtered_actions.into_iter().skip(action_skip).collect();
    serde_json::json!({
        "diagnostics": diagnostic_views,
        "actions": action_views,
        "cursor": {
            "diagnostics": added_diagnostics,
            "actions": added_actions,
        },
    })
}

fn diagnostics_status_errors(request: &Request) -> Value {
    let diagnostics = request.items.clone().unwrap_or_default();
    let added = request.added_diagnostics.unwrap_or(0);
    let delivered = request.delivered_diagnostics.unwrap_or(0);
    let status = request.status_diagnostics.unwrap_or(0);
    let undelivered = added - delivered.max(status);
    let filtered: Vec<Value> = newest_entries(&diagnostics, undelivered, 100)
        .into_iter()
        .filter(|entry| text_field(entry, "level") == "error")
        .collect();
    let skip = filtered.len().saturating_sub(5);
    let errors: Vec<Value> = filtered.into_iter().skip(skip).collect();
    serde_json::json!({
        "errors": errors,
        "statusDiagnostics": added,
    })
}

fn us_key_full(character: char) -> Option<(String, i64, bool)> {
    let named = |code: &str, key_code: i64, shift: bool| Some((code.to_string(), key_code, shift));
    match character {
        ' ' => named("Space", 32, false),
        '`' => named("Backquote", 192, false),
        '~' => named("Backquote", 192, true),
        '-' => named("Minus", 189, false),
        '_' => named("Minus", 189, true),
        '=' => named("Equal", 187, false),
        '+' => named("Equal", 187, true),
        '[' => named("BracketLeft", 219, false),
        '{' => named("BracketLeft", 219, true),
        ']' => named("BracketRight", 221, false),
        '}' => named("BracketRight", 221, true),
        '\\' => named("Backslash", 220, false),
        '|' => named("Backslash", 220, true),
        ';' => named("Semicolon", 186, false),
        ':' => named("Semicolon", 186, true),
        '\'' => named("Quote", 222, false),
        '"' => named("Quote", 222, true),
        ',' => named("Comma", 188, false),
        '<' => named("Comma", 188, true),
        '.' => named("Period", 190, false),
        '>' => named("Period", 190, true),
        '/' => named("Slash", 191, false),
        '?' => named("Slash", 191, true),
        '1' => named("Digit1", 49, false),
        '!' => named("Digit1", 49, true),
        '2' => named("Digit2", 50, false),
        '@' => named("Digit2", 50, true),
        '3' => named("Digit3", 51, false),
        '#' => named("Digit3", 51, true),
        '4' => named("Digit4", 52, false),
        '$' => named("Digit4", 52, true),
        '5' => named("Digit5", 53, false),
        '%' => named("Digit5", 53, true),
        '6' => named("Digit6", 54, false),
        '^' => named("Digit6", 54, true),
        '7' => named("Digit7", 55, false),
        '&' => named("Digit7", 55, true),
        '8' => named("Digit8", 56, false),
        '*' => named("Digit8", 56, true),
        '9' => named("Digit9", 57, false),
        '(' => named("Digit9", 57, true),
        '0' => named("Digit0", 48, false),
        ')' => named("Digit0", 48, true),
        _ if character.is_ascii_alphabetic() => {
            let upper = character.to_ascii_uppercase();
            Some((format!("Key{upper}"), upper as i64, character.is_ascii_uppercase()))
        }
        _ => None,
    }
}

fn is_us_key_char(character: char) -> bool {
    us_key_full(character).is_some()
}

fn keyed_text_runs(request: &Request) -> Value {
    let text = request.text.clone().unwrap_or_default();
    let mut runs: Vec<Value> = Vec::new();
    let mut pending = String::new();
    for (index, character) in text.chars().enumerate() {
        if !is_us_key_char(character) {
            pending.push(character);
            continue;
        }
        if !pending.is_empty() {
            runs.push(serde_json::json!({ "type": "insert", "text": pending }));
            pending = String::new();
        }
        match us_key_full(character) {
            Some((code, key_code, shift)) => {
                runs.push(serde_json::json!({
                    "type": "key",
                    "char": character.to_string(),
                    "index": index,
                    "code": code,
                    "windowsVirtualKeyCode": key_code,
                    "modifiers": if shift { 8 } else { 0 },
                }));
            }
            None => {
                runs.push(serde_json::json!({ "type": "key", "char": character.to_string(), "index": index, "code": "Unidentified" }));
            }
        }
    }
    if !pending.is_empty() {
        runs.push(serde_json::json!({ "type": "insert", "text": pending }));
    }
    serde_json::json!({ "runs": runs })
}

fn pointer_path(request: &Request) -> Value {
    let args = request.args.clone().unwrap_or(Value::Null);
    let to = field(&args, "to").cloned().unwrap_or(Value::Null);
    let to_x = opt_num(&to, "x").unwrap_or(0.0);
    let to_y = opt_num(&to, "y").unwrap_or(0.0);
    let from = field(&args, "from").cloned().unwrap_or(Value::Null);
    let mut dx = if from.is_null() { 0.0 } else { opt_num(&from, "x").unwrap_or(0.0) - to_x };
    let mut dy = if from.is_null() { 0.0 } else { opt_num(&from, "y").unwrap_or(0.0) - to_y };
    let distance = dx.hypot(dy);
    let angle = opt_num(&args, "angle").unwrap_or(0.0);
    let length = opt_num(&args, "length").unwrap_or(0.0);
    if distance < 2.0 {
        dx = angle.cos() * length;
        dy = angle.sin() * length;
    } else if distance > 160.0 {
        dx *= 160.0 / distance;
        dy *= 160.0 / distance;
    }
    let bend = opt_num(&args, "bend").unwrap_or(0.0);
    let mut points: Vec<Value> = Vec::new();
    for step in 0..3 {
        let rest = 1.0 - step as f64 / 3.0;
        let along = rest * rest;
        let curve = (std::f64::consts::PI * rest).sin() * bend;
        let x = ((to_x + dx * along - dy * curve) * 100.0).round() / 100.0;
        let y = ((to_y + dy * along + dx * curve) * 100.0).round() / 100.0;
        points.push(serde_json::json!({ "x": x.max(0.0), "y": y.max(0.0) }));
    }
    points.push(to);
    serde_json::json!({ "points": points })
}

fn tab_sessions(request: &Request) -> Value {
    let tabs = request.items.clone().unwrap_or_default();
    let sessions: Vec<Value> = tabs
        .iter()
        .map(|tab| {
            if let Some(profile) = field(tab, "profile").and_then(Value::as_str) {
                serde_json::json!({ "kind": "profile", "profileId": profile })
            } else if let Some(key) = field(tab, "agentSession").and_then(Value::as_str) {
                serde_json::json!({ "kind": "agent", "key": key })
            } else {
                Value::Null
            }
        })
        .collect();
    serde_json::json!({ "sessions": sessions })
}

fn step_text(text: &str, limit: usize) -> String {
    let mut collapsed = String::new();
    let mut in_space = false;
    for character in text.chars() {
        if is_regex_space(character) {
            if !in_space {
                collapsed.push(' ');
                in_space = true;
            }
        } else {
            collapsed.push(character);
            in_space = false;
        }
    }
    let line = collapsed.trim_matches(' ');
    if utf16_length(line) > limit {
        format!("{}…", slice_utf16(line, limit.saturating_sub(1)))
    } else {
        line.to_string()
    }
}

fn is_code_segment(segment: &str) -> bool {
    if utf16_length(segment) >= 32 {
        return true;
    }
    if !segment.chars().any(|character| character.is_ascii_digit()) {
        return false;
    }
    if utf16_length(segment) >= 8
        && segment
            .chars()
            .all(|character| character.is_ascii_hexdigit() || character == '-')
    {
        return true;
    }
    utf16_length(segment) >= 16
        && segment.chars().any(|character| character.is_ascii_alphabetic())
        && !segment.contains('-')
        && !segment.contains('.')
}

fn step_place(url: &str) -> Option<Value> {
    let colon = url.find(':')?;
    let scheme = &url[..colon];
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let rest = url[colon + 1..].strip_prefix("//")?;
    let authority_end = rest
        .find(['/', '?', '#'])
        .unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let hostport = authority.rsplit('@').next().unwrap_or(authority);
    let hostname = if hostport.starts_with('[') {
        let end = hostport.find(']')?;
        &hostport[..=end]
    } else {
        match hostport.rfind(':') {
            Some(index) => &hostport[..index],
            None => hostport,
        }
    };
    if hostname.is_empty() {
        return None;
    }
    let path = if authority_end < rest.len() && rest.as_bytes()[authority_end] == b'/' {
        let tail = &rest[authority_end..];
        let end = tail.find(['?', '#']).unwrap_or(tail.len());
        &tail[..end]
    } else {
        "/"
    };
    let mapped_path: Vec<String> = path
        .split('/')
        .map(|segment| if is_code_segment(segment) { ":id".to_string() } else { segment.to_string() })
        .collect();
    Some(serde_json::json!({
        "host": step_text(&hostname.to_lowercase(), 120),
        "path": step_text(&mapped_path.join("/"), 120),
    }))
}

fn step_place_operation(request: &Request) -> Value {
    let url = request.url.clone().unwrap_or_default();
    let title = request.title.clone().unwrap_or_default();
    serde_json::json!({
        "place": step_place(&url),
        "title": step_text(&title, 80),
    })
}

fn text_key_params(request: &Request) -> Value {
    let chars = request.items.clone().unwrap_or_default();
    let params: Vec<Value> = chars
        .iter()
        .map(|entry| {
            let character = entry.as_str().unwrap_or("");
            let single = character.chars().count() == 1;
            let found = if single {
                character.chars().next().and_then(us_key_full)
            } else {
                None
            };
            match found {
                Some((code, key_code, shift)) => serde_json::json!({
                    "code": code,
                    "windowsVirtualKeyCode": key_code,
                    "modifiers": if shift { 8 } else { 0 },
                }),
                None => serde_json::json!({ "code": "Unidentified" }),
            }
        })
        .collect();
    serde_json::json!({ "params": params })
}

fn number_or_zero(value: Option<f64>) -> f64 {
    value.filter(|number| number.is_finite()).unwrap_or(0.0)
}

fn widget_checkbox(box_value: &Value, viewport: Option<&Value>) -> Option<Value> {
    let width = number_or_zero(viewport.and_then(|view| opt_num(view, "width")));
    let height = number_or_zero(viewport.and_then(|view| opt_num(view, "height")));
    let box_width = number_or_zero(opt_num(box_value, "width"));
    let box_height = number_or_zero(opt_num(box_value, "height"));
    let left = number_or_zero(opt_num(box_value, "left"));
    let top = number_or_zero(opt_num(box_value, "top"));
    if box_width < 200.0 || box_width > 420.0 || box_height < 50.0 || box_height > 100.0 {
        return None;
    }
    if left < 0.0 || top < 0.0 || left + box_width > width || top + box_height > height {
        return None;
    }
    Some(serde_json::json!({
        "x": id_number((left + 28.0).round()),
        "y": id_number((top + box_height / 2.0).round()),
    }))
}

fn describe_challenge(request: &Request) -> Option<Value> {
    let waited_ms = request.waited_ms.clone().unwrap_or_else(|| Value::from(0));
    let detected = request.detected.as_ref().filter(|value| !value.is_null());
    let kind = detected
        .and_then(|value| field(value, "kind"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let vendor = detected
        .and_then(|value| field(value, "vendor"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let checking = request.checking.unwrap_or(false);
    let after_takeover = request.after_takeover.unwrap_or(false);
    let click_once = match request.click_once.as_ref().filter(|value| !value.is_null()) {
        Some(value) => Some(value.clone()),
        None => request
            .challenge_box
            .as_ref()
            .and_then(|box_value| widget_checkbox(box_value, request.challenge_viewport.as_ref())),
    };
    let click_point = click_once.map(|value| {
        (
            field(&value, "x").cloned().unwrap_or(Value::Null),
            field(&value, "y").cloned().unwrap_or(Value::Null),
        )
    });
    let cleared_vendor = request.cleared_vendor.as_ref().filter(|value| !value.is_empty());
    if kind == "block" {
        return Some(serde_json::json!({
            "vendor": vendor,
            "status": "blocked",
            "waitedMs": waited_ms,
            "next": "The site's bot protection refuses this browser. Do not reload or retry; report it to the user.",
        }));
    }
    if kind == "non-interactive" && checking {
        return Some(serde_json::json!({
            "vendor": vendor,
            "status": "checking",
            "waitedMs": waited_ms,
            "next": "The security check is still running. Do not reload or click it; call snapshot, which waits for it.",
        }));
    }
    if detected.is_some() && after_takeover {
        return Some(serde_json::json!({
            "vendor": vendor,
            "status": "blocked",
            "waitedMs": waited_ms,
            "next": "The user took over this tab, and the security check is still here: the site refuses this browser, often because of its network address. Do not reload, retry, or call request_takeover for it again unless the user asks. In one plain sentence, tell the user that the site blocks this browser.",
        }));
    }
    if detected.is_some()
        && let Some((x, y)) = click_point
    {
        return Some(serde_json::json!({
            "vendor": vendor,
            "status": "click-once",
            "waitedMs": waited_ms,
            "target": { "kind": "point", "x": x, "y": y },
            "next": "This check can pass with one click on its checkbox. Call click with target, then call snapshot, which waits for the check. Click it only once, and do not reload or solve a puzzle. If the check stays, call request_takeover so the user solves it; in a routine run, report it.",
        }));
    }
    if detected.is_some() {
        return Some(serde_json::json!({
            "vendor": vendor,
            "status": "needs-user",
            "waitedMs": waited_ms,
            "next": "A person must pass this security check. Do not reload, click, or try to solve it. Call request_takeover so the user solves it; in a routine run, report it.",
        }));
    }
    if let Some(cleared) = cleared_vendor {
        return Some(serde_json::json!({
            "vendor": cleared,
            "status": "cleared",
            "waitedMs": waited_ms,
            "next": "The security check passed while OpenBot waited. Continue with this snapshot.",
        }));
    }
    None
}

fn main() {
    let mut input = String::new();
    if io::stdin().read_to_string(&mut input).is_err() {
        fail();
    }
    let request: Request = match serde_json::from_str(&input) {
        Ok(request) => request,
        Err(_) => fail(),
    };
    let text = match request.op.as_deref() {
        Some("bound") => match bound_snapshot(request.snapshot.clone()) {
            Ok(snapshot) => match serde_json::to_string(&serde_json::json!({ "snapshot": snapshot })) {
                Ok(text) => text,
                Err(_) => fail(),
            },
            Err(message) => match serde_json::to_string(&serde_json::json!({ "error": message })) {
                Ok(text) => text,
                Err(_) => fail(),
            },
        },
        Some("controlIdentity") | Some("axIdentity") => {
            let identities: Vec<IdentityOut> = request
                .items
                .clone()
                .unwrap_or_default()
                .iter()
                .map(|item| {
                    let (role, name) = if request.op.as_deref() == Some("controlIdentity") {
                        control_identity(item_node(item), item_ax(item), &string_value_field(item, "visibleText"))
                    } else {
                        ax_identity(item_node(item), item_ax(item))
                    };
                    IdentityOut { role, name }
                })
                .collect();
            match serde_json::to_string(&IdentitiesOut { identities }) {
                Ok(text) => text,
                Err(_) => fail(),
            }
        }
        Some("fallbackRole") => {
            let roles: Vec<String> = request
                .items
                .clone()
                .unwrap_or_default()
                .iter()
                .map(fallback_role)
                .collect();
            match serde_json::to_string(&RolesOut { roles }) {
                Ok(text) => text,
                Err(_) => fail(),
            }
        }
        Some("resolveEnvironment") => match resolve_environment(&request) {
            Ok(environment) => match serde_json::to_string(&serde_json::json!({ "environment": environment })) {
                Ok(text) => text,
                Err(_) => fail(),
            },
            Err(message) => match serde_json::to_string(&serde_json::json!({ "error": message })) {
                Ok(text) => text,
                Err(_) => fail(),
            },
        },
        Some("semanticAxMatches") => {
            match serde_json::to_string(&serde_json::json!({ "matches": semantic_ax_matches(&request) })) {
                Ok(text) => text,
                Err(_) => fail(),
            }
        }
        Some("storedBrowserState") => match serde_json::to_string(&serde_json::json!({ "state": stored_browser_state(&request) })) {
            Ok(text) => text,
            Err(_) => fail(),
        },
        Some("cardScrubText") => {
            let numbers = request.numbers.clone().unwrap_or_default();
            let documents = document_values_of(&request);
            let texts: Vec<String> = request
                .texts
                .clone()
                .unwrap_or_default()
                .iter()
                .map(|text| scrub_text(text, &numbers, &documents))
                .collect();
            match serde_json::to_string(&serde_json::json!({ "texts": texts })) {
                Ok(text) => text,
                Err(_) => fail(),
            }
        }
        Some("cardScrubSnapshot") => {
            let numbers = request.numbers.clone().unwrap_or_default();
            let documents = document_values_of(&request);
            let mut snapshot = request.snapshot.clone();
            scrub_value(&mut snapshot, &numbers, &documents);
            match serde_json::to_string(&serde_json::json!({ "snapshot": snapshot })) {
                Ok(text) => text,
                Err(_) => fail(),
            }
        }
        Some("cardFieldFill") => match serde_json::to_string(&card_field_fill(&request)) {
            Ok(text) => text,
            Err(_) => fail(),
        },
        Some("reownStoredTabs") => match serde_json::to_string(&reown_stored_tabs(&request)) {
            Ok(text) => text,
            Err(_) => fail(),
        },
        Some("unchangedSince") => match serde_json::to_string(&unchanged_since(&request)) {
            Ok(text) => text,
            Err(_) => fail(),
        },
        Some("decodePickerEvents") => match serde_json::to_string(&decode_picker_events(&request)) {
            Ok(text) => text,
            Err(_) => fail(),
        },
        Some("shortcutPlan") => match shortcut_plan(&request) {
            Ok(plan) => match serde_json::to_string(&serde_json::json!({ "plan": plan })) {
                Ok(text) => text,
                Err(_) => fail(),
            },
            Err(message) => match serde_json::to_string(&serde_json::json!({ "error": message })) {
                Ok(text) => text,
                Err(_) => fail(),
            },
        },
        Some("diagnosticsSnapshot") => match serde_json::to_string(&diagnostics_snapshot(&request)) {
            Ok(text) => text,
            Err(_) => fail(),
        },
        Some("diagnosticsStatusErrors") => match serde_json::to_string(&diagnostics_status_errors(&request)) {
            Ok(text) => text,
            Err(_) => fail(),
        },
        Some("keyedTextRuns") => match serde_json::to_string(&keyed_text_runs(&request)) {
            Ok(text) => text,
            Err(_) => fail(),
        },
        Some("pointerPath") => match serde_json::to_string(&pointer_path(&request)) {
            Ok(text) => text,
            Err(_) => fail(),
        },
        Some("tabSessions") => match serde_json::to_string(&tab_sessions(&request)) {
            Ok(text) => text,
            Err(_) => fail(),
        },
        Some("stepPlace") => match serde_json::to_string(&step_place_operation(&request)) {
            Ok(text) => text,
            Err(_) => fail(),
        },
        Some("textKeyParams") => match serde_json::to_string(&text_key_params(&request)) {
            Ok(text) => text,
            Err(_) => fail(),
        },
        Some("describeChallenge") => {
            match serde_json::to_string(&serde_json::json!({ "challenge": describe_challenge(&request) })) {
                Ok(text) => text,
                Err(_) => fail(),
            }
        }
        _ => {
            let Some(reader) = &request.reader else {
                fail();
            };
            match serde_json::to_string(&deliver(&request, reader)) {
                Ok(text) => text,
                Err(_) => fail(),
            }
        }
    };
    let mut stdout = io::stdout().lock();
    if writeln!(stdout, "{text}").is_err() {
        fail();
    }
}
