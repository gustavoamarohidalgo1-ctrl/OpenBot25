use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_bool(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn string_array(value: &Value, key: &str) -> Result<Vec<String>, String> {
    let items = value.get(key).and_then(Value::as_array).ok_or_else(invalid)?;
    items
        .iter()
        .map(|item| item.as_str().map(str::to_string).ok_or_else(invalid))
        .collect()
}

fn string_result(value: &str) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value.to_string()));
    Ok(Value::Object(result))
}

fn nullable_result(value: Option<String>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        value.map_or(Value::Null, Value::String),
    );
    Ok(Value::Object(result))
}

fn lowered_contains(text: &str, needle: &str) -> bool {
    text.to_lowercase().contains(&needle.to_lowercase())
}

fn requires_plan(text: &str) -> bool {
    let lowered = text.to_lowercase();
    let mut search_from = 0usize;
    while let Some(found) = lowered[search_from..].find("require") {
        let after = search_from + found + "require".len();
        let rest = &lowered[after..];
        let rest = rest.strip_prefix('s').unwrap_or(rest);
        if let Some(rest) = rest.strip_prefix(' ') {
            let chars: Vec<char> = rest.chars().collect();
            for count in 0..=24usize {
                if count > chars.len() {
                    break;
                }
                let window: String = chars.iter().skip(count).take(4).collect();
                if window == "plan"
                    && chars.iter().take(count).all(|ch| ch.is_alphanumeric() || *ch == '_' || *ch == ' ' || *ch == '-')
                {
                    return true;
                }
            }
        }
        search_from = after;
    }
    false
}

fn media_entry(value: &str, role: &str) -> Value {
    let mut entry = Map::new();
    entry.insert("value".to_string(), Value::String(value.to_string()));
    entry.insert("role".to_string(), Value::String(role.to_string()));
    Value::Object(entry)
}

fn request_pictures(request: &Value) -> Result<Vec<Value>, String> {
    let start = field_bool(request, "start");
    let end = field_bool(request, "end");
    let end_needs_start = field_bool(request, "endNeedsStart");
    let exclusive = field_bool(request, "exclusive");
    let reference_role = field_str(request, "referenceRole").map(str::to_string);
    let references_limit = request.get("references").and_then(Value::as_i64).ok_or_else(invalid)?;
    let total = request.get("total").and_then(Value::as_i64);
    let mut as_frames: Vec<String> = if (start || end) && reference_role.is_none() {
        string_array(request, "referenceList")?
    } else {
        Vec::new()
    };
    let firsts = string_array(request, "firsts")?;
    let lasts = string_array(request, "lasts")?;
    let references_list = string_array(request, "referenceList")?;
    let first = if start {
        if let Some(value) = firsts.first() {
            Some(value.clone())
        } else if !as_frames.is_empty() {
            Some(as_frames.remove(0))
        } else {
            None
        }
    } else {
        None
    };
    let last_frame = if end {
        if let Some(value) = lasts.first() {
            Some(value.clone())
        } else if !as_frames.is_empty() {
            Some(as_frames.remove(0))
        } else {
            None
        }
    } else {
        None
    };
    let last = if end_needs_start && first.is_none() {
        None
    } else {
        last_frame
    };
    let mut frames: Vec<Value> = Vec::new();
    if let Some(value) = &first {
        frames.push(media_entry(value, "start_image"));
    }
    if let Some(value) = &last {
        frames.push(media_entry(value, "end_image"));
    }
    let Some(role) = &reference_role else {
        return Ok(frames);
    };
    if exclusive && !frames.is_empty() {
        return Ok(frames);
    }
    let room_total = total.unwrap_or(i64::MAX);
    let room = (references_limit).min(room_total - frames.len() as i64).max(0);
    for value in references_list.iter().take(room as usize) {
        frames.push(media_entry(value, role));
    }
    Ok(frames)
}


fn request_choices_build(request: &Value) -> Result<Value, String> {
    let options_sent = request
        .get("optionsSent")
        .and_then(Value::as_object)
        .cloned()
        .ok_or_else(invalid)?;
    let mut out = options_sent;
    let aspect = request.get("aspect").cloned().unwrap_or(Value::Null);
    out.insert("aspect_ratio".to_string(), aspect);
    let text_of = |key: &str| request.get(key).and_then(Value::as_str).map(str::to_string);
    if let Some(resolution) = text_of("specsResolution") {
        let param = text_of("resolutionParam").unwrap_or_else(|| "resolution".to_string());
        let value = text_of("resolutionValue").unwrap_or_else(|| resolution.to_lowercase());
        out.insert(param, Value::String(value));
    }
    let kind = field_str(request, "kind").unwrap_or("");
    if kind == "video" {
        out.insert(
            "duration".to_string(),
            request.get("duration").cloned().unwrap_or(Value::Null),
        );
    }
    let transparent = request.get("transparent").and_then(Value::as_bool) == Some(true);
    let has_background = request.get("hasBackground").and_then(Value::as_bool) == Some(true);
    if kind == "image" && has_background {
        let param = text_of("backgroundParam").unwrap_or_default();
        if param == "remove_bg" {
            if transparent {
                out.insert("remove_bg".to_string(), Value::Bool(true));
            }
        } else if transparent {
            out.insert("background".to_string(), Value::String("transparent".to_string()));
        } else if request.get("backgroundOpaque").and_then(Value::as_bool) == Some(true) {
            out.insert("background".to_string(), Value::String("opaque".to_string()));
        }
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(Value::Object(out).to_string()));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "failureKind" => {
            let intent = field_str(&request, "intent");
            let reason = field_str(&request, "reason");
            let reason_lower = reason.unwrap_or("").to_lowercase();
            let has_upgrade_url = field_bool(&request, "hasUpgradeUrl");
            let recovery_tool = field_str(&request, "recoveryTool");
            let kind = if matches!(intent, Some("topup") | Some("auto_refill"))
                || lowered_contains(&reason_lower, "insufficient")
                || lowered_contains(&reason_lower, "not enough credits")
                || lowered_contains(&reason_lower, "out of credits")
            {
                "credits"
            } else if matches!(intent, Some("upgrade") | Some("trial"))
                || lowered_contains(&reason_lower, "subscription")
                || lowered_contains(&reason_lower, "upgrade")
                || requires_plan(&reason_lower)
                || lowered_contains(&reason_lower, "plan or higher")
            {
                "plan"
            } else if has_upgrade_url || recovery_tool == Some("show_plans_and_credits") {
                "credits"
            } else if reason.is_some() {
                "failed"
            } else {
                "generic"
            };
            string_result(kind)
        }
        "mediaTypeKind" => {
            let mime = field_str(&request, "mimeType").unwrap_or("");
            string_result(if mime.starts_with("video/") {
                "video"
            } else if mime.starts_with("audio/") {
                "audio"
            } else {
                "image"
            })
        }
        "firstRecordIndex" => {
            let flags = request.get("flags").and_then(Value::as_array).ok_or_else(invalid)?;
            let found = flags.iter().position(|item| item.as_bool() == Some(true));
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                found.map_or(Value::Null, |index| Value::from(index as u64)),
            );
            Ok(Value::Object(result))
        }
        "chosenMode" => {
            let value = field_str(&request, "value").map(str::to_string);
            let modes_present = field_bool(&request, "modesPresent");
            let keys = string_array(&request, "modeKeys")?;
            let picked = match &value {
                Some(value) if modes_present && keys.contains(value) => Some(value.clone()),
                _ => None,
            };
            nullable_result(picked)
        }
        "requestPictures" => {
            let frames = request_pictures(&request)?;
            let mut result = Map::new();
            result.insert("medias".to_string(), Value::Array(frames));
            Ok(Value::Object(result))
        }
        "requestMedias" => {
            let inputs = request.get("inputs").and_then(Value::as_array);
            let takes = |name: &str| -> bool {
                match inputs {
                    None => true,
                    Some(list) => list.iter().any(|item| item.as_str() == Some(name)),
                }
            };
            let mut nested = request.clone();
            let set_list = |request: &mut Value, key: &str, values: Vec<String>| {
                request
                    .as_object_mut()
                    .expect("object request")
                    .insert(key.to_string(), Value::Array(values.into_iter().map(Value::String).collect()));
            };
            let firsts = if takes("frames") { string_array(&request, "firsts")? } else { Vec::new() };
            let lasts = if takes("frames") { string_array(&request, "lasts")? } else { Vec::new() };
            let references_list = if takes("references") {
                string_array(&request, "referenceList")?
            } else {
                Vec::new()
            };
            set_list(&mut nested, "firsts", firsts);
            set_list(&mut nested, "lasts", lasts);
            set_list(&mut nested, "referenceList", references_list);
            let mut medias = request_pictures(&nested)?;
            for (input, list_key, plan_key) in [("videos", "videoClips", "videosPlan"), ("audios", "audioClips", "audiosPlan")] {
                if !takes(input) {
                    continue;
                }
                let Some(plan) = request.get(plan_key).filter(|item| !item.is_null()) else {
                    continue;
                };
                let max = plan.get("max").and_then(Value::as_u64).ok_or_else(invalid)? as usize;
                let role = plan.get("role").and_then(Value::as_str).ok_or_else(invalid)?;
                for value in string_array(&request, list_key)?.into_iter().take(max) {
                    medias.push(media_entry(&value, role));
                }
            }
            let mut result = Map::new();
            result.insert("medias".to_string(), Value::Array(medias));
            Ok(Value::Object(result))
        }
        "requestMode" => {
            let mode_present = field_bool(&request, "modePresent");
            if !mode_present {
                return nullable_result(None);
            }
            let text = field_str(&request, "modeText").ok_or_else(invalid)?;
            let roles = string_array(&request, "roles")?;
            let frames_mode = field_str(&request, "modeFrames").map(str::to_string);
            let references_mode = field_str(&request, "modeReferences").map(str::to_string);
            let picked = if roles.iter().any(|role| role == "start_image" || role == "end_image") {
                frames_mode.unwrap_or_else(|| text.to_string())
            } else if !roles.is_empty() {
                references_mode.unwrap_or_else(|| text.to_string())
            } else {
                text.to_string()
            };
            nullable_result(Some(picked))
        }
        "requestOptions" => {
            let options = request.get("options").and_then(Value::as_array).ok_or_else(invalid)?;
            let defaults = request.get("defaults").and_then(Value::as_array).ok_or_else(invalid)?;
            let plan_options = request.get("planOptions").and_then(Value::as_object);
            let mut sent = Map::new();
            let mut chosen_names: Vec<String> = Vec::new();
            let mut ordered: Vec<(String, String)> = Vec::new();
            for entry in options {
                let name = entry.get("name").and_then(Value::as_str).ok_or_else(invalid)?;
                let value = entry.get("value").and_then(Value::as_str).ok_or_else(invalid)?;
                chosen_names.push(name.to_string());
                ordered.push((name.to_string(), value.to_string()));
            }
            for entry in defaults {
                let name = entry.get("name").and_then(Value::as_str).ok_or_else(invalid)?;
                if chosen_names.contains(&name.to_string()) {
                    continue;
                }
                let value = entry.get("value").and_then(Value::as_str).ok_or_else(invalid)?;
                ordered.push((name.to_string(), value.to_string()));
            }
            for (name, value) in ordered {
                let param = plan_options
                    .and_then(|options| options.get(&name))
                    .and_then(|values| values.as_object())
                    .and_then(|values| values.get(&value))
                    .filter(|param| matches!(param, Value::String(_) | Value::Bool(_)));
                if let Some(param) = param {
                    sent.insert(name, param.clone());
                }
            }
            let mut result = Map::new();
            result.insert("sent".to_string(), Value::Object(sent));
            Ok(Value::Object(result))
        }
        "requestChoicesBuild" => request_choices_build(&request),
        "requestChoices" => {
            let options_sent = request
                .get("optionsSent")
                .and_then(Value::as_object)
                .cloned()
                .ok_or_else(invalid)?;
            let mut out = options_sent;
            let aspect = request.get("aspect").cloned().ok_or_else(invalid)?;
            out.insert("aspect_ratio".to_string(), aspect);
            if let Some(entry) = request.get("resolutionEntry").filter(|item| !item.is_null()) {
                let entry = entry.as_object().ok_or_else(invalid)?;
                for (key, value) in entry {
                    out.insert(key.clone(), value.clone());
                }
            }
            let kind = field_str(&request, "kind").unwrap_or("");
            if kind == "video" {
                out.insert("duration".to_string(), request.get("duration").cloned().ok_or_else(invalid)?);
            }
            if let Some(entry) = request.get("backgroundEntry").filter(|item| !item.is_null()) {
                let entry = entry.as_object().ok_or_else(invalid)?;
                for (key, value) in entry {
                    out.insert(key.clone(), value.clone());
                }
            }
            let mut result = Map::new();
            result.insert("choices".to_string(), Value::Object(out));
            Ok(Value::Object(result))
        }
        "pollDelaySeconds" => {
            let kind = field_str(&request, "kind").unwrap_or("");
            let default_seconds = if kind == "video" { 6.0 } else { 3.0 };
            let seconds = request.get("seconds").and_then(Value::as_f64).filter(|value| value.is_finite());
            let value = seconds.map_or(default_seconds, |value| value.clamp(1.0, 15.0));
            let mut result = Map::new();
            result.insert("value".to_string(), serde_json::json!(value));
            Ok(Value::Object(result))
        }
        "settledKind" => {
            let status = field_str(&request, "status").unwrap_or("").to_lowercase();
            let kind = if status == "completed" {
                "completed"
            } else if matches!(status.as_str(), "nsfw" | "ip_detected") {
                "blocked"
            } else if matches!(status.as_str(), "canceled" | "failed") {
                "terminal"
            } else {
                "pending"
            };
            string_result(kind)
        }
        "catalogNext" => {
            let has_more = field_bool(&request, "hasMore");
            let token = if has_more {
                field_str(&request, "token").map(str::to_string)
            } else {
                None
            };
            nullable_result(token)
        }
        "priceCredits" => {
            let credits = request.get("credits").and_then(Value::as_f64);
            let valid = credits.is_some_and(|value| value.is_finite() && value >= 0.0);
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                if valid {
                    serde_json::json!(credits.unwrap_or(0.0))
                } else {
                    Value::Null
                },
            );
            Ok(Value::Object(result))
        }
        "isMediaHost" => {
            let is_https = field_bool(&request, "isHttps");
            let hostname = field_str(&request, "hostname").unwrap_or("");
            let allowed = request
                .get("allowedHosts")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let trusted = is_https
                && (allowed.iter().any(|item| item.as_str() == Some(hostname))
                    || hostname == "higgsfield.ai"
                    || hostname.ends_with(".higgsfield.ai"));
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(trusted));
            Ok(Value::Object(result))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_higgsfield_media_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_higgsfield_media_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
        Err(_) => serde_json::json!({ "ok": false, "code": "internal".to_string() }).to_string(),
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
