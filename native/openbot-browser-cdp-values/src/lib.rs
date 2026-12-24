use serde_json::{Map, Number, Value, json};
use std::collections::VecDeque;
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_opt_str(value: &Value, key: &str) -> Option<Option<String>> {
    match value.get(key) {
        Some(Value::Null) | None => Some(None),
        Some(Value::String(text)) => Some(Some(text.clone())),
        _ => None,
    }
}

fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

fn js_trim(text: &str) -> &str {
    let bytes = text.as_bytes();
    let mut start = 0;
    let mut end = bytes.len();
    while start < end && is_space(bytes[start]) {
        start += 1;
    }
    while end > start && is_space(bytes[end - 1]) {
        end -= 1;
    }
    &text[start..end]
}

fn record_get<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    match value {
        Value::Object(map) => map.get(key),
        _ => None,
    }
}

fn string_value(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        _ => String::new(),
    }
}

fn frame_id_of(tree: &Value) -> String {
    string_value(record_get(tree, "frame").and_then(|frame| record_get(frame, "id")))
}

fn frame_ids(root: &Value) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    let mut pending: VecDeque<Option<&Value>> = VecDeque::new();
    pending.push_back(match record_get(root, "frameTree") {
        Some(value @ Value::Object(_)) => Some(value),
        _ => None,
    });
    while let Some(tree) = pending.pop_front() {
        let Some(tree) = tree else {
            continue;
        };
        let id = frame_id_of(tree);
        if !id.is_empty() {
            ids.push(id);
        }
        if let Some(Value::Array(children)) = record_get(tree, "childFrames") {
            for child in children {
                pending.push_back(match child {
                    Value::Object(_) => Some(child),
                    _ => None,
                });
            }
        }
    }
    ids
}

fn js_number_string(number: &Number) -> Result<String, String> {
    if let Some(value) = number.as_u64() {
        if value > 9_007_199_254_740_991 {
            return Err("invalidRequest".to_string());
        }
        return Ok(value.to_string());
    }
    if let Some(value) = number.as_i64() {
        let magnitude = value.checked_abs().ok_or_else(|| "invalidRequest".to_string())?;
        if magnitude > 9_007_199_254_740_991 {
            return Err("invalidRequest".to_string());
        }
        return Ok(value.to_string());
    }
    let value = number.as_f64().ok_or_else(|| "invalidRequest".to_string())?;
    if !value.is_finite() {
        return Err("invalidRequest".to_string());
    }
    if value == 0.0 {
        return Ok("0".to_string());
    }
    if value.fract() == 0.0 && value.abs() < 1e21 {
        return Ok(format!("{value:.0}"));
    }
    let text = Number::from_f64(value)
        .ok_or_else(|| "invalidRequest".to_string())?
        .to_string();
    if let Some((mantissa, exponent)) = text.split_once('e') {
        let exponent: i64 = exponent.parse().map_err(|_| "invalidRequest".to_string())?;
        let sign = if exponent >= 0 { "+" } else { "" };
        Ok(format!("{mantissa}e{sign}{exponent}"))
    } else {
        Ok(text)
    }
}

fn bv_op_read_viewport(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let rounded_or = |key: &str, fallback_key: &str| -> i64 {
        let raw = record.get(key).and_then(Value::as_f64).unwrap_or(0.0);
        let chosen = if raw != 0.0 {
            raw
        } else {
            record.get(fallback_key).and_then(Value::as_f64).unwrap_or(0.0)
        };
        (chosen + 0.5).floor() as i64
    };
    let mut out = Map::new();
    out.insert("width".to_string(), Value::from(rounded_or("clientWidth", "fallbackWidth")));
    out.insert("height".to_string(), Value::from(rounded_or("clientHeight", "fallbackHeight")));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn bv_op_unique_points(request: &Value) -> Result<Value, String> {
    let points = request.get("points").and_then(Value::as_array).cloned().unwrap_or_default();
    let js_round = |value: f64| -> i64 { (value + 0.5).floor() as i64 };
    let mut seen: Vec<String> = Vec::new();
    let mut out: Vec<Value> = Vec::new();
    for point in &points {
        let x = point.get("x").and_then(Value::as_f64).unwrap_or(0.0);
        let y = point.get("y").and_then(Value::as_f64).unwrap_or(0.0);
        let key = format!("{}:{}", js_round(x), js_round(y));
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        out.push(point.clone());
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Array(out));
    Ok(Value::Object(result))
}

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn bv_error(message: &str) -> Value {
    json!({ "ok": false, "error": message })
}

fn bv_number(value: f64) -> Value {
    if !value.is_finite() {
        return Value::Null;
    }
    if value.fract() == 0.0 && value.abs() < 9_007_199_254_740_992.0 {
        return Value::from(value as i64);
    }
    Number::from_f64(value).map_or(Value::Null, Value::Number)
}

fn bv_f64_text(value: f64) -> String {
    if !value.is_finite() {
        return if value.is_nan() {
            "NaN".to_string()
        } else if value > 0.0 {
            "Infinity".to_string()
        } else {
            "-Infinity".to_string()
        };
    }
    if value == 0.0 {
        return "0".to_string();
    }
    if value.fract() == 0.0 && value.abs() < 1e21 {
        return format!("{value:.0}");
    }
    format!("{value}")
}

fn bv_num_text(value: &Value) -> String {
    if let Some(number) = value.as_number() {
        if let Ok(text) = js_number_string(number) {
            return text;
        }
        if let Some(raw) = number.as_f64() {
            return bv_f64_text(raw);
        }
    }
    "0".to_string()
}

fn bv_json_text(text: &str) -> String {
    serde_json::to_string(text).unwrap_or_else(|_| "\"\"".to_string())
}

fn bv_utf16_prefix(text: &str, limit: usize) -> String {
    let units = text.encode_utf16().take(limit).collect::<Vec<u16>>();
    String::from_utf16_lossy(&units)
}

fn bv_numbers(record: &Map<String, Value>, key: &str) -> Vec<Value> {
    record
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter(|item| item.is_number())
                .cloned()
                .collect::<Vec<Value>>()
        })
        .unwrap_or_default()
}

fn bv_finite_array(value: Option<&Value>) -> Vec<f64> {
    match value {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_f64)
            .filter(|number| number.is_finite())
            .collect(),
        _ => Vec::new(),
    }
}

fn bv_viewport(metrics: &Value) -> (f64, f64, f64, f64) {
    let viewport = metrics.get("cssLayoutViewport");
    let read = |key: &str| -> f64 {
        viewport
            .and_then(|value| value.get(key))
            .and_then(Value::as_f64)
            .filter(|number| number.is_finite())
            .unwrap_or(0.0)
    };
    (read("clientWidth"), read("clientHeight"), read("pageX"), read("pageY"))
}

fn bv_op_select_plan(request: &Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(invalid)?;
    let plan = record.get("plan").and_then(Value::as_object);
    let Some(plan) = plan else {
        return Ok(bv_error("Select target returned an invalid option plan."));
    };
    let Some(multiple) = plan.get("multiple").and_then(Value::as_bool) else {
        return Ok(bv_error("Select target returned an invalid option plan."));
    };
    let mut desired = bv_numbers(plan, "desiredIndices");
    if multiple {
        desired.sort_by(|left, right| {
            left.as_f64()
                .partial_cmp(&right.as_f64())
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    }
    let enabled = bv_numbers(plan, "enabledIndices");
    let enabled_values = enabled
        .iter()
        .map(|value| value.as_f64().unwrap_or(0.0))
        .collect::<Vec<f64>>();
    let Some(first) = desired.first().cloned() else {
        return Ok(bv_error("Select target returned an invalid option plan."));
    };
    if desired
        .iter()
        .any(|index| !enabled_values.contains(&index.as_f64().unwrap_or(0.0)))
    {
        return Ok(bv_error("Select target returned an invalid option plan."));
    }
    let platform = record.get("platform").and_then(Value::as_str).unwrap_or("");
    let additive_mask = if platform == "darwin" { 4 } else { 2 };
    let desired_label = plan.get("desiredLabel").and_then(Value::as_str).unwrap_or("");
    Ok(json!({
        "ok": true,
        "multiple": multiple,
        "desiredIndices": desired,
        "firstDesiredIndex": first,
        "desiredLabel": desired_label,
        "additiveMask": additive_mask,
    }))
}

fn bv_op_select_keyboard(request: &Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(invalid)?;
    let Some(plan) = record.get("plan").and_then(Value::as_object) else {
        return Ok(bv_error("Select target returned an invalid keyboard navigation plan."));
    };
    let desired = bv_numbers(plan, "desiredIndices");
    let first = desired.first().cloned().unwrap_or(Value::from(0));
    let first_value = first.as_f64().unwrap_or(0.0);
    let enabled = bv_numbers(plan, "enabledIndices");
    let enabled_values = enabled
        .iter()
        .map(|value| value.as_f64().unwrap_or(0.0))
        .collect::<Vec<f64>>();
    let cycle = bv_numbers(plan, "typeaheadCycleIndices");
    let label = plan.get("desiredLabel").and_then(Value::as_str);
    let selected = plan
        .get("selectedIndex")
        .filter(|value| value.is_number())
        .cloned();
    let (Some(label_text), Some(selected_value)) = (label, selected) else {
        return Ok(bv_error("Select target returned an invalid keyboard navigation plan."));
    };
    let selected_value = selected_value.as_f64().unwrap_or(0.0);
    let selected_index = bv_number(selected_value);
    let rank = enabled_values
        .iter()
        .position(|value| *value == first_value)
        .map_or(-1, |index| index as i64);
    let needs_keyboard = first_value != selected_value;
    let use_typeahead = needs_keyboard && !cycle.is_empty();
    let mut initial = Value::Null;
    if use_typeahead {
        if !cycle.iter().any(|value| value.as_f64() == Some(first_value)) {
            return Ok(bv_error("Select target returned an invalid typeahead navigation plan."));
        }
        let Some(character) = label_text.chars().next() else {
            return Ok(bv_error("Select target returned an empty typeahead key."));
        };
        initial = Value::String(character.to_string());
    }
    let labels = plan
        .get("labels")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter(|item| item.is_string())
                .cloned()
                .collect::<Vec<Value>>()
        })
        .unwrap_or_default();
    let mut center_x = Value::from(0);
    let mut center_y = Value::from(0);
    if let Some(center) = plan.get("center").and_then(Value::as_object) {
        center_x = bv_number(center.get("x").and_then(Value::as_f64).unwrap_or(0.0));
        center_y = bv_number(center.get("y").and_then(Value::as_f64).unwrap_or(0.0));
    }
    Ok(json!({
        "ok": true,
        "firstDesiredIndex": first,
        "selectedIndex": selected_index,
        "desiredLabel": label_text,
        "targetRank": rank,
        "cycleIndices": cycle,
        "useTypeahead": use_typeahead,
        "initial": initial,
        "labels": labels,
        "centerX": center_x,
        "centerY": center_y,
        "needsKeyboard": needs_keyboard,
    }))
}

fn bv_op_select_result(request: &Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(invalid)?;
    let desired = bv_numbers(record, "desiredIndices");
    let selected = record
        .get("selected")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter(|item| item.is_number())
                .cloned()
                .collect::<Vec<Value>>()
        })
        .unwrap_or_default();
    let multiple = record.get("multiple").and_then(Value::as_bool).unwrap_or(false);
    let desired_label = record.get("desiredLabel").and_then(Value::as_str).unwrap_or("");
    let same = desired.len() == selected.len()
        && desired
            .iter()
            .zip(selected.iter())
            .all(|(left, right)| left.as_f64() == right.as_f64());
    if same {
        return Ok(json!({ "value": null }));
    }
    let desired_text = desired
        .iter()
        .map(bv_num_text)
        .collect::<Vec<String>>()
        .join(",");
    let selected_text = selected
        .iter()
        .map(bv_num_text)
        .collect::<Vec<String>>()
        .join(",");
    let unreachable = if !multiple && desired_label.is_empty() {
        " An option with no label can only be reached by keyboard where a closed select honours arrow keys, which macOS does not."
    } else {
        ""
    };
    Ok(json!({
        "value": format!(
            "Native select interaction did not produce the requested selection (expected {desired_text}, got {selected_text}).{unreachable}"
        ),
    }))
}

fn bv_candidate_key(candidate: &Value) -> String {
    let target = candidate
        .get("targetId")
        .and_then(Value::as_str)
        .unwrap_or("main");
    let backend = candidate
        .get("backendNodeId")
        .map(bv_num_text)
        .unwrap_or_else(|| "0".to_string());
    format!("{target}:{backend}")
}

fn bv_op_ambiguous_message(request: &Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(invalid)?;
    let summary = record.get("summary").and_then(Value::as_str).unwrap_or("");
    let candidates = record
        .get("candidates")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut texts: Vec<(String, String, String, String)> = Vec::new();
    if let Some(entries) = record.get("texts").and_then(Value::as_array) {
        for entry in entries {
            let Some(pair) = entry.as_array() else {
                continue;
            };
            let Some(key) = pair.first().and_then(Value::as_str) else {
                continue;
            };
            let Some(value) = pair.get(1).and_then(Value::as_object) else {
                continue;
            };
            let read = |name: &str| {
                value
                    .get(name)
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string()
            };
            texts.push((key.to_string(), read("tag"), read("text"), read("item")));
        }
    }
    let text_for = |key: &str| {
        texts
            .iter()
            .find(|entry| entry.0 == key)
            .map(|entry| (&entry.1, &entry.2, &entry.3))
    };
    let labels = candidates
        .iter()
        .map(|candidate| {
            let name = candidate
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or("");
            let label = bv_utf16_prefix(name, 120);
            if !label.is_empty() {
                return label;
            }
            let key = bv_candidate_key(candidate);
            text_for(&key).map_or_else(String::new, |text| text.1.clone())
        })
        .collect::<Vec<String>>();
    let revision = record.get("revision").filter(|value| value.is_number());
    let refs = record
        .get("refs")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect::<Vec<String>>()
        })
        .unwrap_or_default();
    let positions = record.get("positions").and_then(Value::as_array);
    let ref_hint = record.get("refHint").and_then(Value::as_bool).unwrap_or(true);
    let mut missing_ref = false;
    let mut lines: Vec<String> = Vec::with_capacity(candidates.len());
    for (index, candidate) in candidates.iter().enumerate() {
        let key = bv_candidate_key(candidate);
        let text = text_for(&key);
        let label = labels.get(index).map_or("", String::as_str);
        let reference = revision.map(|value| format!("{}:{key}", bv_num_text(value)));
        let position = positions
            .and_then(|items| items.get(index))
            .filter(|value| value.is_number())
            .and_then(Value::as_f64);
        let number = position.unwrap_or(index as f64) + 1.0;
        let mut tokens = vec![format!("{}.", bv_f64_text(number))];
        if let Some(reference) = &reference {
            if refs.contains(reference) {
                tokens.push(format!("ref={reference}"));
            } else {
                missing_ref = true;
            }
        } else {
            missing_ref = true;
        }
        let role = candidate
            .get("role")
            .and_then(Value::as_str)
            .unwrap_or("");
        if !role.is_empty() {
            tokens.push(role.to_string());
        } else if let Some(text) = text
            && !text.0.is_empty()
        {
            tokens.push(format!("<{}>", text.0));
        }
        tokens.push(bv_json_text(label));
        let shared = label.is_empty() || labels.iter().filter(|other| *other == label).count() > 1;
        if shared
            && let Some(text) = text
            && !text.2.is_empty()
            && text.2 != label
        {
            tokens.push(format!("in {}", bv_json_text(text.2)));
        }
        lines.push(tokens.join(" "));
    }
    let mut tail = if ref_hint {
        "Act on the ref of the intended item, add nth (0 for candidate 1) to the target, or use a target that matches only that item."
            .to_string()
    } else {
        "Add nth (0 for candidate 1) to the target, or use a target that matches only that item."
            .to_string()
    };
    if missing_ref && ref_hint {
        tail.push_str(" Take a fresh snapshot to get a ref for a candidate that has none.");
    }
    tail.push_str(" If the task does not say which item, ask the user.");
    let mut message = format!("{summary}. No input was sent. Candidates:");
    for line in lines {
        message.push('\n');
        message.push_str(&line);
    }
    message.push('\n');
    message.push_str(&tail);
    Ok(json!({ "value": message }))
}

fn bv_op_element_points(request: &Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(invalid)?;
    let model = record.get("model").unwrap_or(&Value::Null);
    let quad = bv_finite_array(model.get("content"));
    if quad.len() < 8 {
        return Ok(bv_error("Element has no visible clickable bounds."));
    }
    let metrics = record.get("metrics").unwrap_or(&Value::Null);
    let (viewport_width, viewport_height, page_x, page_y) = bv_viewport(metrics);
    let corners = &quad[..8];
    let xs = corners.iter().step_by(2).copied().collect::<Vec<f64>>();
    let ys = corners
        .iter()
        .skip(1)
        .step_by(2)
        .copied()
        .collect::<Vec<f64>>();
    let left = 0.0_f64.max(xs.iter().copied().fold(f64::INFINITY, f64::min));
    let right = (viewport_width - 1.0).min(xs.iter().copied().fold(f64::NEG_INFINITY, f64::max));
    let top = 0.0_f64.max(ys.iter().copied().fold(f64::INFINITY, f64::min));
    let bottom = (viewport_height - 1.0).min(ys.iter().copied().fold(f64::NEG_INFINITY, f64::max));
    if viewport_width <= 0.0 || viewport_height <= 0.0 || right < left || bottom < top {
        return Ok(bv_error("Element has no visible clickable bounds."));
    }
    let inset_x = 4.0_f64.min(0.0_f64.max((right - left) / 4.0));
    let inset_y = 4.0_f64.min(0.0_f64.max((bottom - top) / 4.0));
    let center = ((left + right) / 2.0, (top + bottom) / 2.0);
    let hit_test = record.get("hitTest").and_then(Value::as_bool).unwrap_or(false);
    if !hit_test {
        return Ok(json!({
            "ok": true,
            "center": { "x": bv_number(center.0), "y": bv_number(center.1) },
            "points": [],
        }));
    }
    let raw_points = [
        center,
        (left + inset_x, top + inset_y),
        (right - inset_x, top + inset_y),
        (left + inset_x, bottom - inset_y),
        (right - inset_x, bottom - inset_y),
    ];
    let js_round = |value: f64| -> i64 { (value + 0.5).floor() as i64 };
    let mut seen: Vec<String> = Vec::new();
    let mut points: Vec<Value> = Vec::new();
    for (x, y) in raw_points {
        let key = format!("{}:{}", js_round(x), js_round(y));
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        points.push(json!({
            "x": bv_number(x),
            "y": bv_number(y),
            "hitX": bv_number(js_round(x + page_x) as f64),
            "hitY": bv_number(js_round(y + page_y) as f64),
        }));
    }
    Ok(json!({
        "ok": true,
        "center": { "x": bv_number(center.0), "y": bv_number(center.1) },
        "points": points,
    }))
}

fn bv_op_element_clip(request: &Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(invalid)?;
    let model = record.get("model").unwrap_or(&Value::Null);
    let mut corners = bv_finite_array(model.get("border"));
    corners.truncate(8);
    if corners.len() < 8 {
        return Ok(bv_error("Element has no visible bounds."));
    }
    let metrics = record.get("metrics").unwrap_or(&Value::Null);
    let (viewport_width, viewport_height, _, _) = bv_viewport(metrics);
    let xs = corners.iter().step_by(2).copied().collect::<Vec<f64>>();
    let ys = corners
        .iter()
        .skip(1)
        .step_by(2)
        .copied()
        .collect::<Vec<f64>>();
    let margin = 8.0;
    let left = 0.0_f64.max(xs.iter().copied().fold(f64::INFINITY, f64::min) - margin);
    let top = 0.0_f64.max(ys.iter().copied().fold(f64::INFINITY, f64::min) - margin);
    let right = viewport_width.min(xs.iter().copied().fold(f64::NEG_INFINITY, f64::max) + margin);
    let bottom = viewport_height.min(ys.iter().copied().fold(f64::NEG_INFINITY, f64::max) + margin);
    if right - left < 1.0 || bottom - top < 1.0 {
        return Ok(bv_error("Element has no visible bounds."));
    }
    let zoom = record.get("zoom").and_then(Value::as_f64).unwrap_or(1.0);
    Ok(json!({
        "ok": true,
        "x": bv_number((left * zoom).floor()),
        "y": bv_number((top * zoom).floor()),
        "width": bv_number(((right - left) * zoom).ceil()),
        "height": bv_number(((bottom - top) * zoom).ceil()),
    }))
}

fn bv_op_environment_steps(request: &Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(invalid)?;
    let environment = record.get("environment").filter(|value| !value.is_null());
    let mut steps: Vec<Value> = Vec::new();
    if let Some(environment) = environment {
        let viewport = environment.get("viewport");
        let mode = viewport
            .and_then(|value| value.get("mode"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if mode == "fill" {
            steps.push(json!({
                "method": "Emulation.clearDeviceMetricsOverride",
                "params": {},
            }));
        } else {
            let width = viewport
                .and_then(|value| value.get("width"))
                .cloned()
                .unwrap_or(Value::from(0));
            let height = viewport
                .and_then(|value| value.get("height"))
                .cloned()
                .unwrap_or(Value::from(0));
            let scale = viewport
                .and_then(|value| value.get("deviceScaleFactor"))
                .cloned()
                .unwrap_or(Value::from(0));
            steps.push(json!({
                "method": "Emulation.setDeviceMetricsOverride",
                "params": {
                    "width": width,
                    "height": height,
                    "deviceScaleFactor": scale,
                    "mobile": false,
                    "screenWidth": width,
                    "screenHeight": height,
                },
            }));
        }
        let mut features: Vec<Value> = Vec::new();
        let color = environment
            .get("colorScheme")
            .and_then(Value::as_str)
            .unwrap_or("system");
        if color != "system" {
            features.push(json!({ "name": "prefers-color-scheme", "value": color }));
        }
        if environment.get("reducedMotion").and_then(Value::as_bool) == Some(true) {
            features.push(json!({ "name": "prefers-reduced-motion", "value": "reduce" }));
        }
        steps.push(json!({
            "method": "Emulation.setEmulatedMedia",
            "params": { "features": features },
        }));
    } else {
        steps.push(json!({
            "method": "Emulation.clearDeviceMetricsOverride",
            "params": {},
        }));
        steps.push(json!({
            "method": "Emulation.setEmulatedMedia",
            "params": { "features": [] },
        }));
    }
    Ok(json!({ "steps": steps }))
}

fn bv_op_applied_environment(request: &Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(invalid)?;
    let environment = record.get("environment").filter(|value| !value.is_null());
    let viewport = record.get("viewport").filter(|value| value.is_object());
    let Some(viewport) = viewport else {
        return Ok(json!({ "value": environment.cloned().unwrap_or(Value::Null) }));
    };
    if environment
        .and_then(|value| value.get("viewport"))
        .and_then(|value| value.get("mode"))
        .and_then(Value::as_str)
        == Some("custom")
    {
        return Ok(json!({ "value": environment.cloned().unwrap_or(Value::Null) }));
    }
    let color = environment
        .and_then(|value| value.get("colorScheme"))
        .and_then(Value::as_str)
        .unwrap_or("system");
    let reduced = environment
        .and_then(|value| value.get("reducedMotion"))
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let width = viewport.get("width").cloned().unwrap_or(Value::from(0));
    let height = viewport.get("height").cloned().unwrap_or(Value::from(0));
    Ok(json!({
        "value": {
            "colorScheme": color,
            "reducedMotion": reduced,
            "viewport": {
                "mode": "custom",
                "width": width,
                "height": height,
                "deviceScaleFactor": 0,
                "preset": null,
            },
        },
    }))
}

fn bv_op_snapshot_recommendation(request: &Value) -> Result<Value, String> {
    let record = request.as_object().ok_or_else(invalid)?;
    let elements_length = record.get("elementsLength").and_then(Value::as_f64).unwrap_or(0.0);
    let text = record.get("text").and_then(Value::as_str).unwrap_or("");
    let has_root = record.get("hasRoot").and_then(Value::as_bool).unwrap_or(false);
    let loading = record.get("loading").and_then(Value::as_bool).unwrap_or(false);
    let url = record.get("url").and_then(Value::as_str).unwrap_or("");
    let has_visual_surface = record
        .get("hasVisualSurface")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let has_frame = record.get("hasFrame").and_then(Value::as_bool).unwrap_or(false);
    let empty_page = elements_length == 0.0
        && text.is_empty()
        && has_root
        && !loading
        && (url.starts_with("http:") || url.starts_with("https:"));
    let low_coverage = (elements_length < 3.0 && text.encode_utf16().count() > 200) || empty_page;
    let recommend = has_visual_surface || has_frame || low_coverage;
    let reason = if has_visual_surface {
        "canvas-or-video"
    } else if has_frame {
        "iframe"
    } else {
        "low-semantic-coverage"
    };
    Ok(json!({ "recommendImage": recommend, "imageReason": reason }))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "uniquePoints" => bv_op_unique_points(&request),
        "readViewport" => bv_op_read_viewport(&request),
        "selectPlan" => bv_op_select_plan(&request),
        "selectKeyboard" => bv_op_select_keyboard(&request),
        "selectResult" => bv_op_select_result(&request),
        "ambiguousMessage" => bv_op_ambiguous_message(&request),
        "elementPoints" => bv_op_element_points(&request),
        "elementClip" => bv_op_element_clip(&request),
        "environmentSteps" => bv_op_environment_steps(&request),
        "appliedEnvironment" => bv_op_applied_environment(&request),
        "snapshotRecommendation" => bv_op_snapshot_recommendation(&request),
        "frameIds" => {
            let value = request.get("value").ok_or_else(|| "invalidRequest".to_string())?;
            let ids = frame_ids(value);
            let mut result = Map::new();
            result.insert(
                "ids".to_string(),
                Value::Array(ids.into_iter().map(Value::String).collect()),
            );
            Ok(Value::Object(result))
        }
        "frameRootId" => {
            let value = request.get("value").ok_or_else(|| "invalidRequest".to_string())?;
            let id = match record_get(value, "frameTree") {
                Some(tree) => frame_id_of(tree),
                None => String::new(),
            };
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(id));
            Ok(Value::Object(result))
        }
        "exceptionDescription" => {
            let value = request.get("value").ok_or_else(|| "invalidRequest".to_string())?;
            let from_exception = string_value(
                record_get(value, "exception").and_then(|exception| record_get(exception, "description")),
            );
            let text = if from_exception.is_empty() {
                string_value(record_get(value, "text"))
            } else {
                from_exception
            };
            let description = if text.is_empty() {
                "Unknown page error".to_string()
            } else {
                text
            };
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(description));
            Ok(Value::Object(result))
        }
        "textMatches" => {
            let actual = field_str(&request, "actual").ok_or_else(|| "invalidRequest".to_string())?;
            let expected = field_str(&request, "expected").ok_or_else(|| "invalidRequest".to_string())?;
            let exact = request
                .get("exact")
                .and_then(Value::as_bool)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let left = js_trim(actual).to_ascii_lowercase();
            let right = js_trim(expected).to_ascii_lowercase();
            let result = if exact { left == right } else { left.contains(&right) };
            let mut out = Map::new();
            out.insert("result".to_string(), Value::Bool(result));
            Ok(Value::Object(out))
        }
        "axValue" => {
            let value = request.get("value").ok_or_else(|| "invalidRequest".to_string())?;
            let text = match record_get(value, "value") {
                Some(Value::String(text)) => text.clone(),
                Some(Value::Bool(flag)) => {
                    if *flag {
                        "true".to_string()
                    } else {
                        "false".to_string()
                    }
                }
                Some(Value::Number(number)) => js_number_string(number)?,
                _ => String::new(),
            };
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(text));
            Ok(Value::Object(result))
        }
        "stringValue" => {
            let value = request.get("value").ok_or_else(|| "invalidRequest".to_string())?;
            let text = string_value(Some(value));
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(text));
            Ok(Value::Object(result))
        }
        "numberValue" => {
            let value = request.get("value").ok_or_else(|| "invalidRequest".to_string())?;
            let number = value.as_f64().filter(|candidate| candidate.is_finite()).unwrap_or(0.0);
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Number::from_f64(number)
                    .map_or(Value::Null, Value::Number),
            );
            Ok(Value::Object(result))
        }
        "clamp" => {
            let value = request
                .get("value")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let minimum = request
                .get("minimum")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let maximum = request
                .get("maximum")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let raised = if value < minimum { minimum } else { value };
            let clamped = if raised > maximum { maximum } else { raised };
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Number::from_f64(clamped).map_or(Value::Null, Value::Number),
            );
            Ok(Value::Object(result))
        }
        "isFiniteNumber" => {
            let finite = request
                .get("value")
                .and_then(Value::as_f64)
                .map(|text| text.is_finite())
                .unwrap_or(false);
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(finite));
            Ok(Value::Object(result))
        }
        "messageIncludes" => {
            let message = field_opt_str(&request, "message").ok_or_else(|| "invalidRequest".to_string())?;
            let needle = field_str(&request, "needle").ok_or_else(|| "invalidRequest".to_string())?;
            let result = message.as_ref().is_some_and(|text| text.contains(needle));
            let mut out = Map::new();
            out.insert("result".to_string(), Value::Bool(result));
            Ok(Value::Object(out))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_browser_cdp_values_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_browser_cdp_values_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }.to_str().map_err(|_| "invalidRequest".to_string())?;
        let value: Value = serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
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
