use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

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

fn bool_field(parent: &Value, name: &str) -> Result<bool, String> {
    match parent.get(name) {
        Some(Value::Bool(value)) => Ok(*value),
        _ => Err(invalid()),
    }
}

fn int_field(parent: &Value, name: &str) -> Result<i64, String> {
    match parent.get(name) {
        Some(Value::Number(number)) => number.as_i64().ok_or_else(invalid),
        _ => Err(invalid()),
    }
}

fn trim_js_ascii(text: &str) -> &str {
    text.trim_matches(|ch: char| matches!(ch, ' ' | '\t' | '\n' | '\u{b}' | '\u{c}' | '\r'))
}

fn display_name(request: &Value) -> Result<Value, String> {
    let name = string_field(request, "name")?;
    let limit = int_field(request, "limit")?;
    if limit < 0 {
        return Err(invalid());
    }
    let sliced: String = name.chars().take(limit as usize).collect();
    let mut result = Map::new();
    result.insert("name".to_string(), Value::String(sliced));
    Ok(Value::Object(result))
}

fn thinking_order(request: &Value) -> Result<Value, String> {
    let raw = match request.get("ids") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut ids: Vec<String> = Vec::with_capacity(raw.len());
    for item in raw {
        match item {
            Value::String(text) => ids.push(text.clone()),
            _ => return Err(invalid()),
        }
    }
    let mut placed: Vec<String> = Vec::new();
    let mut out: Vec<Value> = Vec::new();
    for id in &ids {
        if placed.contains(id) {
            continue;
        }
        let thinking_id = format!("{id},thinking");
        if ids.contains(&thinking_id) && !placed.contains(&thinking_id) {
            out.push(Value::String(thinking_id.clone()));
            placed.push(thinking_id);
        }
        out.push(Value::String(id.clone()));
        placed.push(id.clone());
    }
    let mut result = Map::new();
    result.insert("ids".to_string(), Value::Array(out));
    Ok(Value::Object(result))
}

fn model_rank(request: &Value) -> Result<Value, String> {
    let is_free = bool_field(request, "isFree")?;
    let place = int_field(request, "place")?;
    let recommended = int_field(request, "recommended")?;
    let id = string_field(request, "id")?;
    if recommended < 0 {
        return Err(invalid());
    }
    let rank = if is_free {
        if place >= 0 {
            place
        } else {
            recommended
        }
    } else if id.starts_with("opencode/") || id.starts_with("opencode-go/") {
        recommended + 1
    } else {
        recommended + 2
    };
    let mut result = Map::new();
    result.insert("rank".to_string(), Value::from(rank));
    Ok(Value::Object(result))
}

fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

fn model_version(name: &str) -> Option<Vec<f64>> {
    let bytes = name.as_bytes();
    let mut start = 0usize;
    while start < bytes.len() {
        if !bytes[start].is_ascii_digit() {
            start += 1;
            continue;
        }
        let prev_blocked = start > 0 && (bytes[start - 1].is_ascii_digit() || bytes[start - 1] == b'.');
        if prev_blocked {
            start += 1;
            continue;
        }
        let mut end = start;
        while end < bytes.len() && bytes[end].is_ascii_digit() {
            end += 1;
        }
        while end + 1 < bytes.len() && bytes[end] == b'.' && bytes[end + 1].is_ascii_digit() {
            end += 1;
            while end < bytes.len() && bytes[end].is_ascii_digit() {
                end += 1;
            }
        }
        let blocked = if end < bytes.len() {
            let next = bytes[end];
            if next.is_ascii_digit() || next == b'.' {
                true
            } else if matches!(next.to_ascii_lowercase(), b'b' | b'k' | b'm' | b't') {
                end + 1 >= bytes.len() || !is_word_byte(bytes[end + 1])
            } else {
                false
            }
        } else {
            false
        };
        if blocked {
            start += 1;
            continue;
        }
        let token = &name[start..end];
        let mut parts: Vec<f64> = Vec::new();
        for piece in token.split('.') {
            match piece.parse::<f64>() {
                Ok(value) => parts.push(value),
                Err(_) => return None,
            }
        }
        return Some(parts);
    }
    None
}

fn compare_versions(left_name: &str, right_name: &str) -> f64 {
    let left = model_version(left_name);
    let right = model_version(right_name);
    match (left, right) {
        (None, None) => 0.0,
        (None, Some(_)) => 1.0,
        (Some(_), None) => -1.0,
        (Some(a), Some(b)) => {
            let span = a.len().max(b.len());
            for index in 0..span {
                let av = a.get(index).copied().unwrap_or(0.0);
                let bv = b.get(index).copied().unwrap_or(0.0);
                let difference = bv - av;
                if difference != 0.0 {
                    return difference;
                }
            }
            0.0
        }
    }
}

fn compare_versions_op(request: &Value) -> Result<Value, String> {
    let left_name = string_field(request, "leftName")?;
    let right_name = string_field(request, "rightName")?;
    let compared = compare_versions(&left_name, &right_name);
    if !compared.is_finite() {
        return Err(invalid());
    }
    let number = if compared == 0.0 {
        serde_json::Number::from(0)
    } else {
        serde_json::Number::from_f64(compared).ok_or_else(invalid)?
    };
    let mut result = Map::new();
    result.insert("compared".to_string(), Value::Number(number));
    Ok(Value::Object(result))
}

fn variant_parts() -> [&'static str; 9] {
    [
        "minimal", "low", "medium", "high", "xhigh", "max", "thinking", "latest", "preview",
    ]
}

fn split_model_parts(base: &str) -> Vec<String> {
    base.split(['-', '_', '/'])
        .map(|part| part.to_string())
        .collect()
}

fn is_version_like(part: &str) -> bool {
    let bytes = part.as_bytes();
    let mut index = 0usize;
    if index < bytes.len() && bytes[index] == b'v' {
        index += 1;
    }
    if index >= bytes.len() || !bytes[index].is_ascii_digit() {
        return false;
    }
    index += 1;
    while index < bytes.len() {
        if !bytes[index].is_ascii_digit() && bytes[index] != b'.' {
            return false;
        }
        index += 1;
    }
    true
}

fn model_family(id: &str) -> Option<String> {
    let lowered = trim_js_ascii(id).to_lowercase();
    let (base, window) = if lowered.ends_with(']') {
        match lowered.rfind('[') {
            Some(open) => {
                let suffix = &lowered[open..];
                let inner = &suffix[1..suffix.len() - 1];
                if !inner.contains(']') {
                    (&lowered[..open], suffix)
                } else {
                    (lowered.as_str(), "")
                }
            }
            None => (lowered.as_str(), ""),
        }
    } else {
        (lowered.as_str(), "")
    };
    let variants = variant_parts();
    let parts: Vec<String> = split_model_parts(base)
        .into_iter()
        .filter(|part| {
            part.bytes().any(|byte| byte.is_ascii_lowercase())
                && !variants.contains(&part.as_str())
                && !is_version_like(part)
        })
        .collect();
    if parts.is_empty() {
        None
    } else {
        Some(format!("{}{window}", parts.join("-")))
    }
}

fn model_variant(id: &str) -> String {
    let variants = variant_parts();
    let mut parts: Vec<String> = split_model_parts(&id.to_lowercase())
        .into_iter()
        .filter(|part| variants.contains(&part.as_str()))
        .collect();
    parts.sort();
    parts.join("-")
}

struct ModelEntry {
    index: usize,
    id: String,
    version_name: String,
}

fn newest_of_family(request: &Value) -> Result<Value, String> {
    let raw = match request.get("models") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let model_id = string_field(request, "modelId")?;
    let family = match model_family(&model_id) {
        Some(value) => value,
        None => {
            let mut result = Map::new();
            result.insert("index".to_string(), Value::from(-1i64));
            return Ok(Value::Object(result));
        }
    };
    let variant = model_variant(&model_id);
    let mut candidates: Vec<ModelEntry> = Vec::new();
    for (index, item) in raw.iter().enumerate() {
        let id = string_field(item, "id")?;
        let name = string_field(item, "name")?;
        if model_family(&id).as_deref() == Some(family.as_str()) {
            let after_slash = match name.rfind('/') {
                Some(position) => name[position + 1..].to_string(),
                None => name.clone(),
            };
            candidates.push(ModelEntry {
                index,
                id,
                version_name: after_slash,
            });
        }
    }
    candidates.sort_by(|left, right| {
        let compared = compare_versions(&left.version_name, &right.version_name);
        let ordering = compared.partial_cmp(&0.0).unwrap_or(std::cmp::Ordering::Equal);
        if ordering != std::cmp::Ordering::Equal {
            return ordering;
        }
        let left_diff = (model_variant(&left.id) != variant) as i64;
        let right_diff = (model_variant(&right.id) != variant) as i64;
        left_diff.cmp(&right_diff)
    });
    let found = candidates.first().map_or(-1i64, |entry| entry.index as i64);
    let mut result = Map::new();
    result.insert("index".to_string(), Value::from(found));
    Ok(Value::Object(result))
}

fn claude_name(request: &Value) -> Result<Value, String> {
    let id = string_field(request, "id")?;
    let lowered = trim_js_ascii(&id).to_lowercase();
    let (base, variant): (&str, Option<String>) = if lowered.ends_with(']') {
        match lowered.rfind('[') {
            Some(open) => {
                let suffix = &lowered[open..];
                let inner = &suffix[1..suffix.len() - 1];
                let inner_ok = !inner.is_empty()
                    && inner
                        .bytes()
                        .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit());
                if inner_ok {
                    (&lowered[..open], Some(inner.to_string()))
                } else {
                    (lowered.as_str(), None)
                }
            }
            None => (lowered.as_str(), None),
        }
    } else {
        (lowered.as_str(), None)
    };
    let name_value: Option<String> = if base.is_empty()
        || !base
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
        || lowered.contains('[') && variant.is_none()
    {
        None
    } else {
        let mut parts: Vec<&str> = base.split('-').collect();
        if parts.first().copied() != Some("claude") {
            None
        } else {
            parts.remove(0);
            let family = parts.first().copied().unwrap_or("");
            let family_ok = !family.is_empty()
                && family.bytes().all(|byte| byte.is_ascii_lowercase());
            if !family_ok {
                None
            } else {
                let rest: Vec<&str> = parts[1..].to_vec();
                let version: Vec<&str> = rest
                    .iter()
                    .copied()
                    .filter(|part| !(part.len() == 8 && part.bytes().all(|byte| byte.is_ascii_digit())))
                    .collect();
                let version_ok = !version.is_empty()
                    && version
                        .iter()
                        .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()));
                if !version_ok {
                    None
                } else {
                    let mut family_name = family.to_string();
                    let first = family_name.remove(0).to_ascii_uppercase();
                    let built = format!("Claude {first}{family_name} {}", version.join("."));
                    Some(match variant {
                        Some(text) => format!("{built} ({} context)", text.to_uppercase()),
                        None => built,
                    })
                }
            }
        }
    };
    let mut result = Map::new();
    result.insert(
        "name".to_string(),
        name_value.map(Value::String).unwrap_or(Value::Null),
    );
    Ok(Value::Object(result))
}

fn service_tiers(request: &Value) -> Result<Value, String> {
    let named_fast = nullable_string_field(request, "namedFast")?;
    let has_fast = bool_field(request, "hasFast")?;
    let named_ultrafast = nullable_string_field(request, "namedUltrafast")?;
    let limit = int_field(request, "limit")?;
    if limit < 0 {
        return Err(invalid());
    }
    let fast = match named_fast {
        Some(value) => Some(value),
        None if has_fast => Some("fast".to_string()),
        None => None,
    };
    let usable = |tier: &Option<String>| -> bool {
        tier.as_ref().is_some_and(|value| (value.chars().count() as i64) <= limit)
    };
    let (fast_out, ultra_out) = if !usable(&fast) {
        (None, None)
    } else if usable(&named_ultrafast) {
        (fast.clone(), named_ultrafast.clone())
    } else {
        (fast.clone(), None)
    };
    let mut result = Map::new();
    result.insert(
        "fast".to_string(),
        fast_out.map(Value::String).unwrap_or(Value::Null),
    );
    result.insert(
        "ultrafast".to_string(),
        ultra_out.map(Value::String).unwrap_or(Value::Null),
    );
    Ok(Value::Object(result))
}

fn mt_op_model_variant(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let id = record.get("id").and_then(Value::as_str).unwrap_or("");
    let parts_set: Vec<String> = record
        .get("parts")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect())
        .unwrap_or_default();
    let mut kept: Vec<String> = id
        .to_lowercase()
        .split(|character: char| character == '-' || character == '_' || character == '/')
        .filter(|part| parts_set.iter().any(|known| known == part))
        .map(|part| part.to_string())
        .collect();
    kept.sort();
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(kept.join("-")));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "modelVariant" => mt_op_model_variant(&request),
        "displayName" => display_name(&request),
        "thinkingOrder" => thinking_order(&request),
        "modelRank" => model_rank(&request),
        "compareVersions" => compare_versions_op(&request),
        "newestOfFamily" => newest_of_family(&request),
        "claudeName" => claude_name(&request),
        "serviceTiers" => service_tiers(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_provider_models_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_provider_models_next(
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
