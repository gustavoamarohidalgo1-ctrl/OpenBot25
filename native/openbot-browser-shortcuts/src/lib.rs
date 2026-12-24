use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_bool(value: &Value, key: &str) -> Option<bool> {
    value.get(key).and_then(Value::as_bool)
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

struct ShortcutInput<'a> {
    kind: &'a str,
    raw_key: &'a str,
    key: String,
    key_down: bool,
    control: bool,
    meta: bool,
    alt: bool,
    shift: bool,
}

fn parse_shortcut(request: &Value) -> Option<ShortcutInput<'_>> {
    let input = request.get("input")?;
    Some(ShortcutInput {
        kind: field_str(request, "kind")?,
        raw_key: field_str(input, "key")?,
        key: field_str(input, "key")?.to_ascii_lowercase(),
        key_down: field_str(input, "type")? == "keyDown",
        control: field_bool(input, "control")?,
        meta: field_bool(input, "meta")?,
        alt: field_bool(input, "alt")?,
        shift: field_bool(input, "shift")?,
    })
}

fn shortcut_result(input: &ShortcutInput, mac: bool) -> bool {
    let key = input.key.as_str();
    match input.kind {
        "collapse" => {
            input.key_down
                && input.raw_key == "Escape"
                && !input.control
                && !input.meta
                && !input.alt
                && !input.shift
        }
        "closeTab" => {
            input.key_down && key == "w" && (input.control || input.meta) && !input.alt && !input.shift
        }
        "globalSearch" => {
            input.key_down && key == "k" && (input.control || input.meta) && !input.alt && !input.shift
        }
        "selectAll" => {
            input.key_down && key == "a" && (input.control || input.meta) && !input.alt && !input.shift
        }
        "devTools" => {
            if !input.key_down {
                return false;
            }
            if key == "f12" {
                return !input.control && !input.meta && !input.alt && !input.shift;
            }
            key == "i" && (input.control || input.meta) && input.alt != input.shift
        }
        "view" => {
            if !input.key_down {
                return false;
            }
            if input.control && !input.meta && !input.alt && key == "tab" {
                return true;
            }
            if input.control
                && input.shift
                && !input.meta
                && !input.alt
                && (key == "pageup" || key == "pagedown")
            {
                return true;
            }
            let modifier = if mac {
                input.meta && !input.control
            } else {
                input.control && !input.meta
            };
            if !modifier {
                return false;
            }
            if input.alt {
                return mac && !input.shift && (key == "arrowleft" || key == "arrowright");
            }
            if key == "t" {
                return true;
            }
            !input.shift
                && (matches!(key, "w" | "l" | "r" | "[" | "]")
                    || (key.len() == 1 && matches!(key.as_bytes().first(), Some(byte) if byte.is_ascii_digit() && *byte != b'0')))
        }
        _ => false,
    }
}

fn kind_item(kind: &str) -> Value {
    let mut item = Map::new();
    item.insert("kind".to_string(), Value::String(kind.to_string()));
    Value::Object(item)
}

fn edit_item(action: &str, enabled: bool) -> Value {
    let mut item = Map::new();
    item.insert("kind".to_string(), Value::String("edit".to_string()));
    item.insert("action".to_string(), Value::String(action.to_string()));
    item.insert("enabled".to_string(), Value::Bool(enabled));
    Value::Object(item)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "shortcut" => {
            let mac = field_bool(&request, "mac").ok_or_else(|| "invalidRequest".to_string())?;
            let Some(input) = parse_shortcut(&request) else {
                return Err("invalidRequest".to_string());
            };
            if !matches!(input.kind, "collapse" | "closeTab" | "globalSearch" | "view" | "selectAll" | "devTools") {
                return Err("invalidRequest".to_string());
            }
            let mut result = Map::new();
            result.insert("result".to_string(), Value::Bool(shortcut_result(&input, mac)));
            Ok(Value::Object(result))
        }
        "chatMenu" => {
            let params = request.get("params").ok_or_else(|| "invalidRequest".to_string())?;
            let selection_text = field_str(params, "selectionText").ok_or_else(|| "invalidRequest".to_string())?;
            let is_editable = field_bool(params, "isEditable").ok_or_else(|| "invalidRequest".to_string())?;
            let link_url = field_str(params, "linkURL").ok_or_else(|| "invalidRequest".to_string())?;
            let media_type = field_str(params, "mediaType").ok_or_else(|| "invalidRequest".to_string())?;
            let has_image = field_bool(params, "hasImageContents").ok_or_else(|| "invalidRequest".to_string())?;
            let misspelled = field_str(params, "misspelledWord").ok_or_else(|| "invalidRequest".to_string())?;
            let suggestions_raw = params
                .get("dictionarySuggestions")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut suggestions: Vec<&str> = Vec::new();
            for item in suggestions_raw {
                suggestions.push(item.as_str().ok_or_else(|| "invalidRequest".to_string())?);
            }
            let flags = params.get("editFlags").ok_or_else(|| "invalidRequest".to_string())?;
            let can_undo = field_bool(flags, "canUndo").ok_or_else(|| "invalidRequest".to_string())?;
            let can_redo = field_bool(flags, "canRedo").ok_or_else(|| "invalidRequest".to_string())?;
            let can_cut = field_bool(flags, "canCut").ok_or_else(|| "invalidRequest".to_string())?;
            let can_copy = field_bool(flags, "canCopy").ok_or_else(|| "invalidRequest".to_string())?;
            let can_paste = field_bool(flags, "canPaste").ok_or_else(|| "invalidRequest".to_string())?;
            let can_delete = field_bool(flags, "canDelete").ok_or_else(|| "invalidRequest".to_string())?;
            let can_select_all = field_bool(flags, "canSelectAll").ok_or_else(|| "invalidRequest".to_string())?;
            let paste_match =
                field_bool(params, "pasteAndMatchStyle").ok_or_else(|| "invalidRequest".to_string())?;
            let mut items: Vec<Value> = Vec::new();
            let separate = |items: &mut Vec<Value>| {
                if !items.is_empty() {
                    items.push(kind_item("separator"));
                }
            };
            if !link_url.is_empty() {
                items.push(kind_item("copy-link"));
            }
            if media_type == "image" && has_image {
                items.push(kind_item("copy-image"));
            }
            if is_editable {
                if !misspelled.is_empty() && !suggestions.is_empty() {
                    separate(&mut items);
                    for suggestion in suggestions {
                        let mut item = Map::new();
                        item.insert("kind".to_string(), Value::String("spelling".to_string()));
                        item.insert("suggestion".to_string(), Value::String(suggestion.to_string()));
                        items.push(Value::Object(item));
                    }
                }
                separate(&mut items);
                items.push(edit_item("undo", can_undo));
                items.push(edit_item("redo", can_redo));
                separate(&mut items);
                items.push(edit_item("cut", can_cut));
                items.push(edit_item("copy", can_copy));
                items.push(edit_item("paste", can_paste));
                if paste_match {
                    items.push(edit_item("pasteAndMatchStyle", can_paste));
                }
                items.push(edit_item("delete", can_delete));
                separate(&mut items);
                items.push(edit_item("selectAll", can_select_all));
            } else if !js_trim(selection_text).is_empty() {
                separate(&mut items);
                items.push(edit_item("copy", true));
                items.push(edit_item("selectAll", true));
            }
            let mut result = Map::new();
            result.insert("items".to_string(), Value::Array(items));
            Ok(Value::Object(result))
        }
        "browserMenu" => {
            let params = request.get("params").ok_or_else(|| "invalidRequest".to_string())?;
            let selection_text = field_str(params, "selectionText").ok_or_else(|| "invalidRequest".to_string())?;
            let is_editable = field_bool(params, "isEditable").ok_or_else(|| "invalidRequest".to_string())?;
            let link_url = field_str(params, "linkURL").ok_or_else(|| "invalidRequest".to_string())?;
            let src_url = field_str(params, "srcURL").ok_or_else(|| "invalidRequest".to_string())?;
            let media_type = field_str(params, "mediaType").ok_or_else(|| "invalidRequest".to_string())?;
            let mut items: Vec<Value> = Vec::new();
            if !link_url.is_empty() {
                items.push(Value::String("copy-link".to_string()));
            }
            if !src_url.is_empty() && media_type == "image" {
                items.push(Value::String("copy-image-address".to_string()));
            }
            let has_selection = !js_trim(selection_text).is_empty();
            if has_selection || is_editable {
                if !items.is_empty() {
                    items.push(Value::String("separator".to_string()));
                }
                if has_selection && is_editable {
                    items.push(Value::String("cut".to_string()));
                }
                if has_selection {
                    items.push(Value::String("copy".to_string()));
                }
                if is_editable {
                    items.push(Value::String("paste".to_string()));
                }
                items.push(Value::String("select-all".to_string()));
            }
            let mut result = Map::new();
            result.insert("items".to_string(), Value::Array(items));
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_browser_shortcuts_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_browser_shortcuts_next(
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
