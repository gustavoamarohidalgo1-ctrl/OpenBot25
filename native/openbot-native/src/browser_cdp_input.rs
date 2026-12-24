use serde_json::{Map, Value};
use std::ffi::CStr;
use std::ffi::c_char;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn string_result(text: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn ci_text(record: &Map<String, Value>, key: &str) -> String {
    record
        .get(key)
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string()
}

fn ci_normalize_modifier(value: &str) -> Option<&'static str> {
    match value.to_lowercase().as_str() {
        "cmd" | "command" | "meta" => Some("Meta"),
        "ctrl" | "control" => Some("Control"),
        "alt" | "option" => Some("Alt"),
        "shift" => Some("Shift"),
        _ => None,
    }
}

fn ci_op_normalize_modifier(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    match ci_normalize_modifier(&ci_text(&record, "value")) {
        Some(text) => string_result(text.to_string()),
        None => string_result("null".to_string()),
    }
}

fn ci_op_modifier_mask(request: &Value) -> Result<Value, String> {
    let mut result: i64 = 0;
    if let Some(Value::Array(items)) = request.get("values") {
        for item in items {
            let Some(value) = item.as_str() else {
                continue;
            };
            let normalized = ci_normalize_modifier(value).unwrap_or("");
            let effective = if normalized.is_empty() {
                value
            } else {
                normalized
            };
            match effective {
                "Alt" => result |= 1,
                "Control" => result |= 2,
                "Meta" => result |= 4,
                "Shift" => result |= 8,
                _ => {}
            }
        }
    }
    string_result(result.to_string())
}

fn ci_op_shifted_letter(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let key = ci_text(&record, "key");
    let chars: Vec<char> = key.chars().collect();
    if chars.len() == 1 && chars[0].is_ascii_alphabetic() {
        string_result(chars[0].to_uppercase().collect())
    } else {
        string_result("null".to_string())
    }
}

fn ci_mac_code(key: &str, platform: &str) -> Option<i64> {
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

fn ci_op_mac_native_virtual_key_code(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    match ci_mac_code(&ci_text(&record, "key"), &ci_text(&record, "platform")) {
        Some(code) => string_result(code.to_string()),
        None => string_result("null".to_string()),
    }
}

fn layout() -> Result<&'static Value, String> {
    static TABLE: std::sync::OnceLock<Option<Value>> = std::sync::OnceLock::new();
    TABLE
        .get_or_init(|| serde_json::from_str(include_str!("../../openbot-browser-cdp-input/layout.json")).ok())
        .as_ref()
        .ok_or_else(invalid)
}

type KeyAlias<'a> = (&'a str, Option<i64>, Option<&'a str>);

fn alias<'a>(
    request: &'a Value,
    name: &str,
    embedded: bool,
) -> Result<Option<KeyAlias<'a>>, String> {
    let lowered = name.to_lowercase();
    if embedded {
        return Ok(layout()?["aliases"].get(&lowered).map(|entry| {
            (
                entry["key"].as_str().unwrap_or_default(),
                entry["keyCode"].as_i64(),
                entry["text"].as_str(),
            )
        }));
    }
    Ok(request
        .get("aliases")
        .and_then(|table| table.get(&lowered))
        .and_then(Value::as_array)
        .map(|items| {
            (
                items.first().and_then(Value::as_str).unwrap_or_default(),
                items.get(2).and_then(Value::as_i64),
                items.get(3).and_then(Value::as_str),
            )
        }))
}

fn ci_op_modifier_key_code(request: &Value, embedded: bool) -> Result<Value, String> {
    let modifier = request["modifier"].as_str().unwrap_or_default();
    let code = alias(request, modifier, embedded)?.and_then(|(_, code, _)| code);
    string_result(Value::from(code).to_string())
}

fn ci_op_named_key(request: &Value, embedded: bool) -> Result<Value, String> {
    let key = request["key"].as_str().unwrap_or_default();
    let platform = request["platform"].as_str().unwrap_or_default();
    let mut out = Map::new();
    if let Some((name, code, text)) =
        alias(request, key, embedded)?.filter(|(name, _, _)| *name == key)
    {
        if let Some(code) = code {
            out.insert("windowsVirtualKeyCode".to_string(), Value::from(code));
        }
        if let Some(code) = ci_mac_code(name, platform) {
            out.insert("nativeVirtualKeyCode".to_string(), Value::from(code));
        }
        if let Some(text) = text {
            out.insert("text".to_string(), Value::from(text));
        }
    }
    string_result(Value::Object(out).to_string())
}

fn us_key<'a>(
    request: &'a Value,
    character: &str,
    embedded: bool,
) -> Result<Option<&'a Value>, String> {
    if embedded {
        return Ok(layout()?["keys"].get(character));
    }
    Ok(request["usKeys"].as_array().and_then(|items| {
        items
            .iter()
            .filter(|item| item.is_object())
            .find(|entry| entry["char"].as_str().unwrap_or_default() == character)
    }))
}

fn physical_code(request: &Value, code: &str, embedded: bool) -> Result<Option<i64>, String> {
    if embedded {
        static PHYSICAL: std::sync::OnceLock<Map<String, Value>> = std::sync::OnceLock::new();
        let data = layout()?;
        let codes = PHYSICAL.get_or_init(|| {
            let mut codes = data["numpad"].as_object().cloned().unwrap_or_default();
            for key in data["keys"].as_object().into_iter().flat_map(Map::values) {
                if let Some(name) = key["code"].as_str() {
                    codes.insert(name.to_owned(), key["keyCode"].clone());
                }
            }
            codes
        });
        return Ok(codes.get(code).and_then(Value::as_i64));
    }
    Ok(request["physicalCodes"].as_array().and_then(|items| {
        items
            .iter()
            .filter(|item| item.is_object())
            .find(|entry| entry["code"].as_str().unwrap_or_default() == code)
            .and_then(|entry| entry["keyCode"].as_i64())
    }))
}

fn ci_op_printable_key_code(request: &Value, embedded: bool) -> Result<Value, String> {
    let key = request["key"].as_str().unwrap_or_default();
    let code_name = request["code"].as_str().unwrap_or_default();
    let mut chars = key.chars();
    let Some(character) = chars.next().filter(|_| chars.next().is_none()) else {
        return string_result("null".to_string());
    };
    let entry = us_key(request, key, embedded)?;
    let code = entry.and_then(|item| item["keyCode"].as_i64());
    let result = if character.is_ascii_alphabetic() {
        code
    } else {
        physical_code(request, code_name, embedded)?.or_else(|| {
            code.filter(|_| entry.and_then(|item| item["shift"].as_bool()) == Some(false))
        })
    };
    string_result(Value::from(result).to_string())
}

fn ci_op_text_key_params(request: &Value, embedded: bool) -> Result<Value, String> {
    let character = request["character"].as_str().unwrap_or_default();
    let shift_modifier = request["shiftModifier"].as_i64().unwrap_or(8);
    let mut out = Map::new();
    match us_key(request, character, embedded)? {
        Some(entry) => {
            out.insert(
                "code".to_string(),
                Value::from(entry["code"].as_str().unwrap_or_default()),
            );
            if let Some(code) = entry.get("keyCode").cloned() {
                out.insert("windowsVirtualKeyCode".to_string(), code);
            }
            let modifiers = if entry["shift"] == Value::Bool(true) {
                shift_modifier
            } else {
                0
            };
            out.insert("modifiers".to_string(), Value::from(modifiers));
        }
        None => {
            out.insert(
                "code".to_string(),
                Value::String("Unidentified".to_string()),
            );
        }
    }
    string_result(Value::Object(out).to_string())
}

fn ci_op_pointer_path(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let point = |value: Option<&Value>| -> (f64, f64) {
        let object = value.and_then(Value::as_object);
        let x = object
            .and_then(|entry| entry.get("x"))
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let y = object
            .and_then(|entry| entry.get("y"))
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        (x, y)
    };
    let (to_x, to_y) = point(record.get("to"));
    let (from_x, from_y) = point(record.get("from"));
    let has_from = record.get("from").is_some_and(|value| !value.is_null());
    let mut dx = if has_from { from_x - to_x } else { 0.0 };
    let mut dy = if has_from { from_y - to_y } else { 0.0 };
    let angle = record.get("angle").and_then(Value::as_f64).unwrap_or(0.0);
    let length = record.get("length").and_then(Value::as_f64).unwrap_or(0.0);
    let bend = record.get("bend").and_then(Value::as_f64).unwrap_or(0.0);
    let max_path = record
        .get("maxPath")
        .and_then(Value::as_f64)
        .unwrap_or(160.0);
    let steps = record
        .get("steps")
        .and_then(Value::as_i64)
        .unwrap_or(3)
        .max(0);
    let distance = dx.hypot(dy);
    if distance < 2.0 {
        dx = angle.cos() * length;
        dy = angle.sin() * length;
    } else if distance > max_path {
        dx *= max_path / distance;
        dy *= max_path / distance;
    }
    let js_round = |value: f64| -> f64 { (value + 0.5).floor() };
    let mut points: Vec<Value> = Vec::new();
    let mut step: i64 = 0;
    while step < steps {
        let rest = 1.0 - step as f64 / steps as f64;
        let along = rest * rest;
        let curve = (std::f64::consts::PI * rest).sin() * bend;
        let x = (js_round((to_x + dx * along - dy * curve) * 100.0) / 100.0).max(0.0);
        let y = (js_round((to_y + dy * along + dx * curve) * 100.0) / 100.0).max(0.0);
        points.push(serde_json::json!({ "x": x, "y": y }));
        step += 1;
    }
    points.push(serde_json::json!({ "x": to_x, "y": to_y }));
    string_result(Value::Array(points).to_string())
}

fn ci_op_keyed_text_runs(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text = record.get("text").and_then(Value::as_str).unwrap_or("");
    let shift_modifier = record
        .get("shiftModifier")
        .and_then(Value::as_i64)
        .unwrap_or(8);
    let keys = &layout()?["keys"];
    let mut runs: Vec<Value> = Vec::new();
    let mut pending = String::new();
    for (index, character) in text.chars().enumerate() {
        let mut bytes = [0; 4];
        let encoded: &str = character.encode_utf8(&mut bytes);
        let Some(entry) = keys.get(encoded) else {
            pending.push(character);
            continue;
        };
        if !pending.is_empty() {
            runs.push(serde_json::json!({ "type": "insert", "text": pending }));
            pending = String::new();
        }
        runs.push(serde_json::json!({
            "type": "key",
            "char": character.to_string(),
            "index": index as i64,
            "code": entry["code"],
            "windowsVirtualKeyCode": entry["keyCode"],
            "modifiers": if entry["shift"] == Value::Bool(true) { shift_modifier } else { 0 },
        }));
    }
    if !pending.is_empty() {
        runs.push(serde_json::json!({ "type": "insert", "text": pending }));
    }
    string_result(Value::Array(runs).to_string())
}

fn ci_op_shortcut_plan(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let shortcut = record.get("shortcut").and_then(Value::as_str).unwrap_or("");
    let parts = record
        .get("parts")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(|text| text.to_string())
                .collect::<Vec<String>>()
        })
        .unwrap_or_default();
    if parts.is_empty() || parts.len() > 5 {
        return string_result("error:Invalid browser shortcut.".to_string());
    }
    let modifier_results = record
        .get("modifierResults")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut modifier_names: Vec<String> = Vec::new();
    for result in &modifier_results {
        match result.as_str() {
            Some(text) => modifier_names.push(text.to_string()),
            None => {
                return string_result(format!("error:Invalid browser shortcut: {}", shortcut));
            }
        }
    }
    let key = parts.last().cloned().unwrap_or_default();
    let key_text = record
        .get("keyText")
        .and_then(Value::as_str)
        .map(|text| text.to_string());
    let modifiers = record.get("modifiers").and_then(Value::as_i64).unwrap_or(0);
    let shift_modifier = record
        .get("shiftModifier")
        .and_then(Value::as_i64)
        .unwrap_or(8);
    let shift_only = modifiers == shift_modifier;
    let key_is_single = record.get("keyIsSingle") == Some(&Value::Bool(true));
    let character = match &key_text {
        Some(text) => Some(text.clone()),
        None => {
            if !key_is_single {
                None
            } else if shift_only {
                record
                    .get("shiftedLetter")
                    .and_then(Value::as_str)
                    .map(|text| text.to_string())
            } else {
                Some(key.clone())
            }
        }
    };
    let mut key_info = record
        .get("keyInfo")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if shift_only
        && key_text.is_none()
        && let Some(character_text) = &character
    {
        key_info.insert("key".to_string(), Value::String(character_text.clone()));
    }
    let mut out = Map::new();
    out.insert(
        "modifierNames".to_string(),
        Value::Array(modifier_names.into_iter().map(Value::String).collect()),
    );
    out.insert("keyInfo".to_string(), Value::Object(key_info));
    out.insert("modifiers".to_string(), Value::from(modifiers));
    out.insert(
        "character".to_string(),
        character.map(Value::String).unwrap_or(Value::Null),
    );
    string_result(Value::Object(out).to_string())
}

fn ci_shortcut_letter(key: &str, code: &str) -> String {
    if key.len() == 1 && key.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
        return key.to_lowercase();
    }
    if code.len() == 4 && code.starts_with("Key") && code[3..].chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
        return code[3..].to_lowercase();
    }
    String::new()
}

fn ci_button_mask_value(button: &str) -> i64 {
    if button == "left" {
        1
    } else if button == "right" {
        2
    } else {
        4
    }
}

fn ci_printable_key_code_value(key: &str, code_name: &str) -> Result<Option<i64>, String> {
    let mut chars = key.chars();
    let Some(character) = chars.next().filter(|_| chars.next().is_none()) else {
        return Ok(None);
    };
    let empty = Value::Null;
    let entry = us_key(&empty, key, true)?;
    let code = entry.and_then(|item| item["keyCode"].as_i64());
    let result = if character.is_ascii_alphabetic() {
        code
    } else {
        physical_code(&empty, code_name, true)?.or_else(|| {
            code.filter(|_| entry.and_then(|item| item["shift"].as_bool()) == Some(false))
        })
    };
    Ok(result)
}

fn ci_key_event(record: &Map<String, Value>) -> Result<Value, String> {
    let key = record.get("key").and_then(Value::as_str).unwrap_or("");
    let code = record.get("code").and_then(Value::as_str).unwrap_or("");
    let action = record.get("action").and_then(Value::as_str).unwrap_or("");
    let modifiers_raw = record.get("modifiers").cloned().unwrap_or(Value::from(0));
    let modifiers_value = record.get("modifiers").and_then(Value::as_f64).unwrap_or(0.0);
    let modifiers = if modifiers_value.is_finite() {
        (modifiers_value.trunc() as i64) as i32
    } else {
        0
    };
    let mut out = Map::new();
    if action == "char" {
        let text = record.get("text").and_then(Value::as_str).unwrap_or("");
        out.insert("type".to_string(), Value::String("char".to_string()));
        out.insert("modifiers".to_string(), modifiers_raw);
        out.insert("key".to_string(), Value::String(key.to_string()));
        out.insert("code".to_string(), Value::String(code.to_string()));
        out.insert("text".to_string(), Value::String(text.to_string()));
        return Ok(Value::Object(out));
    }
    let platform = record.get("platform").and_then(Value::as_str).unwrap_or("");
    let empty = Value::Null;
    let matched = alias(&empty, key, true)?.filter(|(name, _, _)| *name == key);
    let (key_code, native_code, alias_text) = match matched {
        Some((name, key_code, text)) => (key_code, ci_mac_code(name, platform), text.map(str::to_string)),
        None => (None, None, None),
    };
    let unmodified = (modifiers & !8) == 0;
    let character = if action == "down" && unmodified {
        alias_text
    } else {
        None
    };
    let printable_code = if (unmodified || action == "up") && key_code.is_none() {
        ci_printable_key_code_value(key, code)?
    } else {
        None
    };
    let select_all =
        action == "down" && ci_shortcut_letter(key, code) == "a" && (modifiers & 6) != 0 && (modifiers & !6) == 0;
    let event_type = if action == "up" {
        "keyUp"
    } else if character.is_none() {
        "rawKeyDown"
    } else {
        "keyDown"
    };
    out.insert("type".to_string(), Value::String(event_type.to_string()));
    out.insert("modifiers".to_string(), modifiers_raw);
    out.insert("key".to_string(), Value::String(key.to_string()));
    out.insert("code".to_string(), Value::String(code.to_string()));
    if let Some(key_code) = key_code {
        out.insert("windowsVirtualKeyCode".to_string(), Value::from(key_code));
    }
    if let Some(native_code) = native_code {
        out.insert("nativeVirtualKeyCode".to_string(), Value::from(native_code));
    }
    if let Some(printable_code) = printable_code {
        out.insert("windowsVirtualKeyCode".to_string(), Value::from(printable_code));
    }
    if let Some(character) = character {
        out.insert("text".to_string(), Value::String(character.clone()));
        out.insert("unmodifiedText".to_string(), Value::String(character));
    }
    if select_all {
        out.insert("commands".to_string(), Value::Array(vec![Value::String("selectAll".to_string())]));
    }
    Ok(Value::Object(out))
}

fn ci_mouse_event(record: &Map<String, Value>) -> Result<Value, String> {
    let action = record.get("action").and_then(Value::as_str).unwrap_or("");
    let x = record.get("x").cloned().unwrap_or(Value::from(0));
    let y = record.get("y").cloned().unwrap_or(Value::from(0));
    let button = record.get("button").and_then(Value::as_str).unwrap_or("");
    let held = record.get("held").and_then(Value::as_str);
    let click_count = record.get("clickCount").cloned().unwrap_or(Value::from(0));
    let modifiers = record.get("modifiers").cloned().unwrap_or(Value::from(0));
    let event_type = if action == "move" {
        "mouseMoved"
    } else if action == "down" {
        "mousePressed"
    } else {
        "mouseReleased"
    };
    let out_button = if action == "move" {
        held.unwrap_or("none")
    } else {
        button
    };
    let buttons = if action == "down" {
        ci_button_mask_value(button)
    } else if action == "move" && held.is_some() {
        ci_button_mask_value(held.unwrap_or(""))
    } else {
        0
    };
    let out_click = if action == "move" {
        Value::from(0)
    } else {
        click_count
    };
    let mut out = Map::new();
    out.insert("type".to_string(), Value::String(event_type.to_string()));
    out.insert("x".to_string(), x);
    out.insert("y".to_string(), y);
    out.insert("button".to_string(), Value::String(out_button.to_string()));
    out.insert("buttons".to_string(), Value::from(buttons));
    out.insert("clickCount".to_string(), out_click);
    out.insert("modifiers".to_string(), modifiers);
    Ok(Value::Object(out))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request
        .get("op")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match op.as_str() {
        "viewportEvent" => {
            let record = request.as_object().ok_or_else(invalid)?;
            match record.get("kind").and_then(Value::as_str).unwrap_or("") {
                "key" => ci_key_event(record),
                "mouse" => ci_mouse_event(record),
                _ => Err(invalid()),
            }
        }
        "shortcutPlan" => ci_op_shortcut_plan(&request),
        "pointerPath" => ci_op_pointer_path(&request),
        "keyedTextRuns" => ci_op_keyed_text_runs(&request),
        "normalizeModifier" => ci_op_normalize_modifier(&request),
        "modifierMask" => ci_op_modifier_mask(&request),
        "shiftedLetter" => ci_op_shifted_letter(&request),
        "macNativeVirtualKeyCode" => ci_op_mac_native_virtual_key_code(&request),
        "modifierKeyCode" => ci_op_modifier_key_code(&request, false),
        "layoutModifierKeyCode" => ci_op_modifier_key_code(&request, true),
        "namedKey" => ci_op_named_key(&request, false),
        "layoutNamedKey" => ci_op_named_key(&request, true),
        "printableKeyCode" => ci_op_printable_key_code(&request, false),
        "layoutPrintableKeyCode" => ci_op_printable_key_code(&request, true),
        "textKeyParams" => ci_op_text_key_params(&request, false),
        "layoutTextKeyParams" => ci_op_text_key_params(&request, true),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_browser_cdp_input_v1(request: *const c_char) -> *mut c_char {
    if request.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|_| "invalidRequest".to_string())?;
        let value: Value =
            serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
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
    std::ffi::CString::new(answer)
        .map(std::ffi::CString::into_raw)
        .unwrap_or_else(|_| std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::run;
    use serde_json::json;

    #[test]
    fn layout_named_key_works() {
        let res = run(json!({ "op": "layoutNamedKey", "key": "Enter", "platform": "darwin" })).unwrap();
        assert!(res["value"].is_string());
    }
}
