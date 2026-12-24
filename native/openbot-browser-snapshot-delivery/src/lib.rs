use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};







fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn string_field(parent: &Value, name: &str) -> Result<String, String> {
    match parent.get(name) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn nullable_string_field(parent: &Value, name: &str) -> Result<Option<String>, String> {
    match parent.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(invalid()),
    }
}

fn finite_field(parent: &Value, name: &str) -> Result<f64, String> {
    match parent.get(name) {
        Some(Value::Number(number)) => {
            let value = number.as_f64().ok_or_else(invalid)?;
            if value.is_finite() {
                Ok(value)
            } else {
                Err(invalid())
            }
        }
        _ => Err(invalid()),
    }
}

fn json_string(text: &str) -> Result<String, String> {
    serde_json::to_string(&Value::String(text.to_string())).map_err(|_| invalid())
}

fn js_number(value: f64) -> String {
    match value.abs() {
        0.0 => "0".to_string(),
        size if size >= 1e21 => format!("{value:e}").replace('e', "e+"),
        size if size < 1e-6 => format!("{value:e}"),
        _ => format!("{value}"),
    }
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

struct ElementInput {
    reference: String,
    role: Option<String>,
    name: String,
    description: String,
    tag: String,
    value: Option<String>,
    states: Vec<String>,
    bounds: Option<(f64, f64, f64, f64)>,
    frame: Option<(String, String)>,
}

fn parse_element(raw: &Value) -> Result<ElementInput, String> {
    let reference = string_field(raw, "ref")?;
    let role = nullable_string_field(raw, "role")?;
    let name = string_field(raw, "name")?;
    let description = string_field(raw, "description")?;
    let tag = string_field(raw, "tag")?;
    let value = nullable_string_field(raw, "value")?;
    let mut states: Vec<String> = Vec::new();
    match raw.get("states") {
        Some(Value::Array(items)) => {
            for item in items {
                match item {
                    Value::String(text) => states.push(text.clone()),
                    _ => return Err(invalid()),
                }
            }
        }
        _ => return Err(invalid()),
    }
    let bounds = match raw.get("bounds") {
        None | Some(Value::Null) => None,
        Some(object) => Some((
            finite_field(object, "x")?,
            finite_field(object, "y")?,
            finite_field(object, "width")?,
            finite_field(object, "height")?,
        )),
    };
    let frame = match raw.get("frame") {
        None | Some(Value::Null) => None,
        Some(object) => Some((string_field(object, "id")?, string_field(object, "url")?)),
    };
    Ok(ElementInput {
        reference,
        role,
        name,
        description,
        tag,
        value,
        states,
        bounds,
        frame,
    })
}

fn element_body(element: &ElementInput) -> Result<String, String> {
    let mut tokens: Vec<String> = Vec::new();
    let role_text = element.role.as_deref().unwrap_or("");
    if !role_text.is_empty() {
        tokens.push(role_text.to_string());
    }
    tokens.push(json_string(&element.name)?);
    let tag_matches = !role_text.is_empty() && role_tags(role_text).contains(&element.tag.as_str());
    if !tag_matches {
        tokens.push(format!("<{}>", element.tag));
    }
    if let Some(value) = element.value.as_deref() {
        tokens.push(format!("value={}", json_string(value)?));
    }
    if !element.description.is_empty() {
        tokens.push(format!(
            "description={}",
            json_string(&element.description)?
        ));
    }
    for state in &element.states {
        tokens.push(state.clone());
    }
    if let Some((x, y, width, height)) = element.bounds {
        tokens.push(format!(
            "bounds={},{},{},{}",
            js_number(x),
            js_number(y),
            js_number(width),
            js_number(height)
        ));
    }
    if let Some((id, url)) = &element.frame {
        tokens.push(format!("frame={id}"));
        tokens.push(format!("frameUrl={}", json_string(url)?));
    }
    Ok(tokens.join(" "))
}

fn element_body_op(request: &Value) -> Result<Value, String> {
    let raw = request.get("element").ok_or_else(invalid)?;
    let element = parse_element(raw)?;
    let mut result = Map::new();
    result.insert("body".to_string(), Value::String(element_body(&element)?));
    Ok(Value::Object(result))
}

fn element_lines_op(request: &Value) -> Result<Value, String> {
    let raw = match request.get("elements") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut lines: Vec<Value> = Vec::with_capacity(raw.len());
    for item in raw {
        let element = parse_element(item)?;
        lines.push(Value::String(format!(
            "{} {}",
            element.reference,
            element_body(&element)?
        )));
    }
    let mut result = Map::new();
    result.insert("lines".to_string(), Value::Array(lines));
    Ok(Value::Object(result))
}

fn string_vec(request: &Value, key: &str) -> Result<Vec<String>, String> {
    let items = request.get(key).and_then(Value::as_array).ok_or_else(invalid)?;
    items
        .iter()
        .map(|item| item.as_str().map(str::to_string).ok_or_else(invalid))
        .collect()
}

fn edit_path(
    trace: &[Vec<i32>],
    offset: usize,
    before: &[String],
    after: &[String],
) -> Vec<(&'static str, String)> {
    let mut edits: Vec<(&'static str, String)> = Vec::new();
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
                && (frontier.get((offset as i64 + diagonal - 1) as usize).copied().unwrap_or(0)
                    < frontier.get((offset as i64 + diagonal + 1) as usize).copied().unwrap_or(0)));
        let previous_diagonal = if down { diagonal + 1 } else { diagonal - 1 };
        let previous_x = frontier
            .get((offset as i64 + previous_diagonal) as usize)
            .copied()
            .unwrap_or(0) as i64;
        let previous_y = previous_x - previous_diagonal;
        while x > previous_x && y > previous_y {
            x -= 1;
            y -= 1;
            edits.push(("same", before.get(x as usize).cloned().unwrap_or_default()));
        }
        if distance > 0 {
            if x == previous_x {
                edits.push(("added", after.get(previous_y as usize).cloned().unwrap_or_default()));
            } else {
                edits.push(("removed", before.get(previous_x as usize).cloned().unwrap_or_default()));
            }
        }
        x = previous_x;
        y = previous_y;
        distance -= 1;
    }
    edits.reverse();
    edits
}

fn word_edits(before: &[String], after: &[String], limit: i64) -> Option<Vec<(&'static str, String)>> {
    let max = (before.len() as i64 + after.len() as i64).min(limit);
    if max < 0 {
        return None;
    }
    let offset = (max + 1) as usize;
    let mut frontier = vec![0i32; (2 * max + 3) as usize];
    let mut trace: Vec<Vec<i32>> = Vec::new();
    let mut distance = 0i64;
    while distance <= max {
        trace.push(frontier.clone());
        let mut diagonal = -distance;
        while diagonal <= distance {
            let down = diagonal == -distance
                || (diagonal != distance
                    && (frontier.get((offset as i64 + diagonal - 1) as usize).copied().unwrap_or(0)
                        < frontier.get((offset as i64 + diagonal + 1) as usize).copied().unwrap_or(0)));
            let mut x = if down {
                frontier.get((offset as i64 + diagonal + 1) as usize).copied().unwrap_or(0) as i64
            } else {
                frontier.get((offset as i64 + diagonal - 1) as usize).copied().unwrap_or(0) as i64 + 1
            };
            let mut y = x - diagonal;
            while (x as usize) < before.len()
                && (y as usize) < after.len()
                && before[x as usize] == after[y as usize]
            {
                x += 1;
                y += 1;
            }
            if let Some(slot) = frontier.get_mut((offset as i64 + diagonal) as usize) {
                *slot = x as i32;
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

type TextChanges = Vec<(String, Option<String>, Option<String>)>;

fn text_edits(
    before_words: &[String],
    after_words: &[String],
    context_words: usize,
    max_edits: i64,
) -> Option<TextChanges> {
    let edits = word_edits(before_words, after_words, max_edits)?;
    let mut changes: Vec<(String, Option<String>, Option<String>)> = Vec::new();
    let mut index = 0usize;
    while index < edits.len() {
        if edits[index].0 == "same" {
            index += 1;
            continue;
        }
        let mut context: Vec<String> = Vec::new();
        if index > 0 {
            let mut back = index;
            while back > 0 && context.len() < context_words {
                back -= 1;
                let edit = &edits[back];
                if edit.0 != "same" {
                    break;
                }
                context.insert(0, edit.1.clone());
            }
        }
        let mut removed: Vec<String> = Vec::new();
        let mut added: Vec<String> = Vec::new();
        while index < edits.len() {
            let (kind, word) = &edits[index];
            if *kind == "removed" {
                removed.push(word.clone());
            } else if *kind == "added" {
                added.push(word.clone());
            } else {
                let mut run = 0usize;
                while edits.get(index + run).is_some_and(|edit| edit.0 == "same") {
                    run += 1;
                }
                if run >= context_words || index + run >= edits.len() {
                    break;
                }
                for offset in 0..run {
                    let word = edits[index + offset].1.clone();
                    removed.push(word.clone());
                    added.push(word);
                }
                index += run;
                continue;
            }
            index += 1;
        }
        changes.push((
            context.join(" "),
            if removed.is_empty() {
                None
            } else {
                Some(removed.join(" "))
            },
            if added.is_empty() {
                None
            } else {
                Some(added.join(" "))
            },
        ));
    }
    Some(changes)
}

fn bs_op_delivered_state(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text_of = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let mut pairs: Vec<Value> = Vec::new();
    if let Some(items) = record.get("elements").and_then(Value::as_array) {
        for item in items {
            if let Some(triple) = item.as_array() {
                if triple.len() == 3 {
                    let key = triple[0].as_str().unwrap_or("").to_string();
                    let mut body = Map::new();
                    body.insert(
                        "ref".to_string(),
                        Value::String(triple[1].as_str().unwrap_or("").to_string()),
                    );
                    body.insert(
                        "body".to_string(),
                        Value::String(triple[2].as_str().unwrap_or("").to_string()),
                    );
                    pairs.push(Value::Array(vec![Value::String(key), Value::Object(body)]));
                }
            }
        }
    }
    let mut out = Map::new();
    out.insert("threadId".to_string(), Value::String(text_of("threadId")));
    out.insert("turnId".to_string(), Value::String(text_of("turnId")));
    out.insert(
        "revision".to_string(),
        record.get("revision").and_then(Value::as_i64).map(Value::from).unwrap_or(Value::Null),
    );
    out.insert("url".to_string(), Value::String(text_of("url")));
    out.insert("elements".to_string(), Value::Array(pairs));
    out.insert("text".to_string(), Value::String(text_of("text")));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "deliveredState" => bs_op_delivered_state(&request),
        "editPath" => {
            let trace: Vec<Vec<i64>> = request
                .get("trace")
                .and_then(Value::as_array)
                .map(|rows| {
                    rows.iter()
                        .map(|row| {
                            row.as_array()
                                .map(|items| items.iter().map(|item| item.as_i64().unwrap_or(0)).collect())
                                .unwrap_or_default()
                        })
                        .collect()
                })
                .unwrap_or_default();
            let offset = request.get("offset").and_then(Value::as_i64).unwrap_or(0);
            let before: Vec<String> = request
                .get("before")
                .and_then(Value::as_array)
                .map(|items| items.iter().filter_map(|item| item.as_str().map(|text| text.to_string())).collect())
                .unwrap_or_default();
            let after: Vec<String> = request
                .get("after")
                .and_then(Value::as_array)
                .map(|items| items.iter().filter_map(|item| item.as_str().map(|text| text.to_string())).collect())
                .unwrap_or_default();
            let frontier_at = |frontier: &[i64], index: i64| -> i64 {
                if index < 0 {
                    0
                } else {
                    frontier.get(index as usize).copied().unwrap_or(0)
                }
            };
            let mut edits: Vec<Value> = Vec::new();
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
                let previous_diagonal = if down { diagonal + 1 } else { diagonal - 1 };
                let previous_x = frontier_at(frontier, offset + previous_diagonal);
                let previous_y = previous_x - previous_diagonal;
                while x > previous_x && y > previous_y {
                    x -= 1;
                    y -= 1;
                    edits.push(serde_json::json!({
                        "kind": "same",
                        "word": before.get(x as usize).cloned().unwrap_or_default(),
                    }));
                }
                if distance > 0 {
                    if x == previous_x {
                        edits.push(serde_json::json!({
                            "kind": "added",
                            "word": after.get(previous_y as usize).cloned().unwrap_or_default(),
                        }));
                    } else {
                        edits.push(serde_json::json!({
                            "kind": "removed",
                            "word": before.get(previous_x as usize).cloned().unwrap_or_default(),
                        }));
                    }
                }
                x = previous_x;
                y = previous_y;
                distance -= 1;
            }
            edits.reverse();
            let rendered = Value::Array(edits);
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(rendered.to_string()));
            Ok(Value::Object(out))
        }
        "deliver" => {
            let elements = request.get("elements").and_then(Value::as_array).cloned().unwrap_or_default();
            let element_keys: Vec<String> = request
                .get("elementKeys")
                .and_then(Value::as_array)
                .map(|items| items.iter().filter_map(|item| item.as_str().map(|text| text.to_string())).collect())
                .unwrap_or_default();
            let bodies: Vec<String> = request
                .get("bodies")
                .and_then(Value::as_array)
                .map(|items| items.iter().filter_map(|item| item.as_str().map(|text| text.to_string())).collect())
                .unwrap_or_default();
            let lines: Vec<String> = request
                .get("lines")
                .and_then(Value::as_array)
                .map(|items| items.iter().filter_map(|item| item.as_str().map(|text| text.to_string())).collect())
                .unwrap_or_default();
            let current_flags: Vec<bool> = request
                .get("currentFlags")
                .and_then(Value::as_array)
                .map(|items| items.iter().map(|item| item.as_bool() == Some(true)).collect())
                .unwrap_or_default();
            let base_elements: Vec<Value> = request
                .get("baseElements")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let base_text = request.get("baseText").and_then(Value::as_str).unwrap_or("").to_string();
            let text_changes: Option<Value> = match request.get("textChanges") {
                Some(Value::Array(items)) => Some(Value::Array(items.clone())),
                _ => None,
            };
            let text_changes_length = request.get("textChangesLength").and_then(Value::as_i64).unwrap_or(0);
            let snapshot_text = request.get("snapshotText").and_then(Value::as_str).unwrap_or("").to_string();
            let mut added: Vec<String> = Vec::new();
            let mut changed: Vec<String> = Vec::new();
            let mut known_refs: Vec<Value> = Vec::new();
            let mut present: Vec<String> = Vec::new();
            let mut unchanged = 0i64;
            for (index, _) in elements.iter().enumerate() {
                let key = element_keys.get(index).cloned().unwrap_or_default();
                present.push(key.clone());
                let line = lines.get(index).cloned().unwrap_or_default();
                let body = bodies.get(index).cloned().unwrap_or_default();
                let base_entry = base_elements.iter().find(|entry| {
                    entry.as_object().is_some_and(|record| {
                        record.get("key").and_then(Value::as_str) == Some(key.as_str())
                    })
                });
                match base_entry {
                    None => added.push(line),
                    Some(entry) => {
                        let entry_record = entry.as_object().cloned().unwrap_or_default();
                        let known_body = entry_record.get("body").and_then(Value::as_str).unwrap_or("");
                        let known_ref = entry_record.get("ref").cloned().unwrap_or(Value::Null);
                        let is_current = current_flags.get(index).copied().unwrap_or(false);
                        if known_body != body || !is_current {
                            changed.push(line);
                        } else {
                            unchanged += 1;
                            known_refs.push(serde_json::json!([key, known_ref]));
                        }
                    }
                }
            }
            let mut removed: Vec<Value> = Vec::new();
            for entry in &base_elements {
                let Some(record) = entry.as_object() else {
                    continue;
                };
                let key = record.get("key").and_then(Value::as_str).unwrap_or("");
                if !present.iter().any(|known| known == key) {
                    removed.push(record.get("ref").cloned().unwrap_or(Value::Null));
                }
            }
            let text_changes_empty = text_changes.as_ref().is_some_and(|value| value.as_array().is_some_and(|items| items.is_empty()));
            let full_text = text_changes.is_none()
                || (!text_changes_empty && text_changes_length >= snapshot_text.chars().map(|ch| ch.len_utf16()).sum::<usize>() as i64);
            let mut diff = Map::new();
            diff.insert(
                "since".to_string(),
                request.get("baseRevision").cloned().unwrap_or(Value::Null),
            );
            diff.insert("unchanged".to_string(), Value::from(unchanged));
            if !added.is_empty() {
                diff.insert("added".to_string(), Value::Array(added.into_iter().map(Value::String).collect()));
            }
            if !changed.is_empty() {
                diff.insert("changed".to_string(), Value::Array(changed.into_iter().map(Value::String).collect()));
            }
            if !removed.is_empty() {
                diff.insert("removed".to_string(), Value::Array(removed));
            }
            if !full_text {
                if let Some(changes) = &text_changes {
                    if changes.as_array().is_some_and(|items| !items.is_empty()) {
                        diff.insert("textChanges".to_string(), changes.clone());
                    }
                }
            }
            let mut payload = request.get("snapshotRest").and_then(Value::as_object).cloned().unwrap_or_default();
            if full_text {
                payload.insert("text".to_string(), Value::String(snapshot_text));
            }
            payload.insert("diff".to_string(), Value::Object(diff));
            let rendered = serde_json::json!({
                "payload": Value::Object(payload),
                "knownRefs": known_refs,
            });
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(rendered.to_string()));
            Ok(Value::Object(out))
        }
        "wordEdits" => {
            let before = string_vec(&request, "before")?;
            let after = string_vec(&request, "after")?;
            let limit = request.get("limit").and_then(Value::as_i64).ok_or_else(invalid)?;
            match word_edits(&before, &after, limit) {
                Some(edits) => {
                    let mut result = Map::new();
                    result.insert(
                        "edits".to_string(),
                        Value::Array(
                            edits
                                .into_iter()
                                .map(|(kind, word)| {
                                    let mut edit = Map::new();
                                    edit.insert("kind".to_string(), Value::String(kind.to_string()));
                                    edit.insert("word".to_string(), Value::String(word));
                                    Value::Object(edit)
                                })
                                .collect(),
                        ),
                    );
                    Ok(Value::Object(result))
                }
                None => {
                    let mut result = Map::new();
                    result.insert("edits".to_string(), Value::Null);
                    Ok(Value::Object(result))
                }
            }
        }
        "textEdits" => {
            let before = field_str(&request, "before").unwrap_or("");
            let after = field_str(&request, "after").unwrap_or("");
            let context_words = request
                .get("contextWords")
                .and_then(Value::as_u64)
                .ok_or_else(invalid)? as usize;
            let max_edits = request.get("maxEdits").and_then(Value::as_i64).ok_or_else(invalid)?;
            let before_words: Vec<String> = if before.is_empty() {
                Vec::new()
            } else {
                before.split(' ').map(str::to_string).collect()
            };
            let after_words: Vec<String> = if after.is_empty() {
                Vec::new()
            } else {
                after.split(' ').map(str::to_string).collect()
            };
            match text_edits(&before_words, &after_words, context_words, max_edits) {
                Some(changes) => {
                    let mut result = Map::new();
                    result.insert(
                        "changes".to_string(),
                        Value::Array(
                            changes
                                .into_iter()
                                .map(|(before_text, removed, added)| {
                                    let mut change = Map::new();
                                    change.insert("before".to_string(), Value::String(before_text));
                                    if let Some(removed) = removed {
                                        change.insert("removed".to_string(), Value::String(removed));
                                    }
                                    if let Some(added) = added {
                                        change.insert("added".to_string(), Value::String(added));
                                    }
                                    Value::Object(change)
                                })
                                .collect(),
                        ),
                    );
                    Ok(Value::Object(result))
                }
                None => {
                    let mut result = Map::new();
                    result.insert("changes".to_string(), Value::Null);
                    Ok(Value::Object(result))
                }
            }
        }
        "elementKey" => {
            let reference = field_str(&request, "ref").ok_or_else(invalid)?;
            let key = match reference.find(':') {
                Some(index) => &reference[index + 1..],
                None => reference,
            };
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(key.to_string()));
            Ok(Value::Object(result))
        }
        "lineBody" => {
            let line = field_str(&request, "line").ok_or_else(invalid)?;
            let skip = request.get("skipUnits").and_then(Value::as_u64).ok_or_else(invalid)? as usize;
            let units: Vec<u16> = line.encode_utf16().skip(skip).collect();
            let body: Result<String, _> = std::char::decode_utf16(units.iter().copied()).collect();
            let body = body.map_err(|_| invalid())?;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(body));
            Ok(Value::Object(result))
        }
        "baseUsable" => {
            let reader_full = request.get("readerFull").and_then(Value::as_bool).unwrap_or(false);
            let has_base = request.get("hasBase").and_then(Value::as_bool).unwrap_or(false);
            let floor = request.get("referenceFloor").and_then(Value::as_i64);
            let usable = !reader_full
                && has_base
                && floor.is_some()
                && field_str(&request, "baseThreadId") == field_str(&request, "readerThreadId")
                && field_str(&request, "baseTurnId") == field_str(&request, "readerTurnId")
                && request
                    .get("baseRevision")
                    .and_then(Value::as_i64)
                    .is_some_and(|revision| {
                        revision >= floor.unwrap_or(i64::MIN)
                            && revision
                                < request
                                    .get("snapshotRevision")
                                    .and_then(Value::as_i64)
                                    .unwrap_or(i64::MIN)
                    })
                && field_str(&request, "baseUrl") == field_str(&request, "snapshotUrl");
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(usable));
            Ok(Value::Object(result))
        }
        "elementBody" => element_body_op(&request),
        "elementLines" => element_lines_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_browser_snapshot_delivery_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_browser_snapshot_delivery_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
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
