use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const MAKERS: [(&str, &str); 18] = [
    ("nano-banana", "Google"),
    ("veo-", "Google"),
    ("gemini-", "Google"),
    ("gpt-image", "OpenAI"),
    ("seedream", "ByteDance"),
    ("seedance", "ByteDance"),
    ("flux-", "Black Forest Labs"),
    ("kling-", "Kuaishou"),
    ("wan-", "Alibaba"),
    ("happy-horse", "Alibaba"),
    ("minimax-", "MiniMax"),
    ("grok-", "xAI"),
    ("midjourney", "Midjourney"),
    ("ideogram", "Ideogram"),
    ("krea", "Krea"),
    ("heygen", "HeyGen"),
    ("pika", "Pika"),
    ("veed", "VEED"),
];
const UNSET_REFERENCES: f64 = 4.0;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn text_of(value: Option<&Value>) -> String {
    match value {
        Some(Value::String(text)) => text.clone(),
        _ => String::new(),
    }
}

fn strings_of(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|item| item.as_str().map(ToString::to_string))
            .collect(),
        _ => Vec::new(),
    }
}

fn numbers_of(value: Option<&Value>) -> Vec<f64> {
    match value {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(Value::as_f64)
            .filter(|number| number.fract() == 0.0 && *number > 0.0)
            .collect(),
        _ => Vec::new(),
    }
}

fn count_of(value: Option<&Value>) -> f64 {
    match value.and_then(Value::as_f64) {
        Some(number) if number.fract() == 0.0 && number > 0.0 => number,
        _ => 0.0,
    }
}

fn maker(id: &str) -> String {
    MAKERS
        .iter()
        .find(|(prefix, _)| id.starts_with(prefix))
        .map(|(_, name)| (*name).to_string())
        .unwrap_or_else(|| "Sunra".to_string())
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 120
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'.' | b'-'))
}

fn canvas_aspects(value: Option<&Value>, aspects: &[String]) -> Vec<String> {
    let listed = strings_of(value);
    aspects
        .iter()
        .filter(|aspect| listed.contains(aspect))
        .cloned()
        .collect()
}

fn catalog_durations(all: &[f64], max: usize) -> Vec<f64> {
    let mut sorted: Vec<f64> = Vec::new();
    for value in all {
        if !sorted.contains(value) {
            sorted.push(*value);
        }
    }
    sorted.sort_by(|left, right| left.partial_cmp(right).unwrap_or(std::cmp::Ordering::Equal));
    if sorted.len() <= max {
        return sorted;
    }
    let step = (sorted.len() - 1) as f64 / (max - 1) as f64;
    let mut kept: Vec<usize> = Vec::new();
    for place in 0..max {
        let index = (place as f64 * step + 0.5).floor() as usize;
        if !kept.contains(&index) {
            kept.push(index);
        }
    }
    sorted
        .iter()
        .enumerate()
        .filter(|(index, _)| kept.contains(index))
        .map(|(_, value)| *value)
        .collect()
}

fn number_array(values: &[f64]) -> Value {
    Value::Array(
        values
            .iter()
            .filter_map(|value| serde_json::Number::from_f64(*value).map(Value::Number))
            .collect(),
    )
}

fn string_array(values: &[String]) -> Value {
    Value::Array(values.iter().cloned().map(Value::String).collect())
}

fn bool_value(flag: bool) -> Value {
    Value::Bool(flag)
}

fn sunra_catalog_entry(item: &Map<String, Value>, aspects: &[String], max: usize) -> Value {
    let id = text_of(item.get("model_id"));
    let kind = match item.get("type").and_then(Value::as_str) {
        Some("image") => Some("image"),
        Some("video") => Some("video"),
        _ => None,
    };
    let Some(kind) = kind else {
        return Value::Null;
    };
    if !valid_id(&id) {
        return Value::Null;
    }
    let aspects = canvas_aspects(item.get("supported_aspect_ratios"), aspects);
    if aspects.is_empty() {
        return Value::Null;
    }
    let mut capabilities: Vec<String> = Vec::new();
    for capability in strings_of(item.get("capabilities")) {
        if !capabilities.contains(&capability) {
            capabilities.push(capability);
        }
    }
    let edits_video = capabilities
        .iter()
        .any(|capability| capability.starts_with("video-to-video"));
    if kind == "video" && edits_video && !capabilities.contains(&"image-to-video".to_string()) {
        return Value::Null;
    }
    let durations = if kind == "video" {
        catalog_durations(&numbers_of(item.get("supported_durations")), max)
    } else {
        Vec::new()
    };
    if kind == "video" && durations.is_empty() {
        return Value::Null;
    }
    let listed: Vec<String> = strings_of(item.get("supported_resolutions"))
        .into_iter()
        .filter(|value| value.len() <= 16)
        .collect();
    let fallback = text_of(item.get("default_resolution"));
    let mut resolutions: Vec<String> = Vec::new();
    if listed.contains(&fallback) {
        resolutions.push(fallback.clone());
        for value in &listed {
            if *value != fallback {
                resolutions.push(value.clone());
            }
        }
    } else {
        resolutions = listed;
    }
    let transparent = kind == "image" && capabilities.contains(&"transparent-background".to_string());
    let takes_references = if kind == "image" {
        capabilities.contains(&"image-editing".to_string())
    } else {
        capabilities.contains(&"reference-images".to_string())
    };
    let name_text = text_of(item.get("name"));
    let trimmed = name_text.trim_matches([' ', '\t', '\n', '\r', '\u{000b}', '\u{000c}']);
    let sliced: String = trimmed.chars().take(160).collect();
    let name = if sliced.is_empty() { id.clone() } else { sliced };
    let references = if !takes_references {
        0.0
    } else if item.get("max_ref_images").is_some_and(Value::is_number) {
        count_of(item.get("max_ref_images"))
    } else {
        UNSET_REFERENCES
    };
    let mut model = Map::new();
    model.insert("id".to_string(), Value::String(format!("sunra-{id}")));
    model.insert("provider".to_string(), Value::String("sunra".to_string()));
    model.insert("providerModel".to_string(), Value::String(id.clone()));
    model.insert("name".to_string(), Value::String(name));
    model.insert("maker".to_string(), Value::String(maker(&id)));
    model.insert("kinds".to_string(), string_array(&[kind.to_string()]));
    model.insert("aspects".to_string(), string_array(&aspects));
    model.insert("durations".to_string(), number_array(&durations));
    model.insert(
        "resolutions".to_string(),
        string_array(&resolutions.iter().take(16).cloned().collect::<Vec<String>>()),
    );
    model.insert("transparent".to_string(), bool_value(transparent));
    let mut plan = Map::new();
    plan.insert(
        "references".to_string(),
        serde_json::Number::from_f64(references).map_or(Value::Null, Value::Number),
    );
    plan.insert(
        "start".to_string(),
        bool_value(kind == "video" && capabilities.contains(&"image-to-video".to_string())),
    );
    plan.insert(
        "end".to_string(),
        bool_value(kind == "video" && capabilities.contains(&"end-frame".to_string())),
    );
    plan.insert("transparent".to_string(), bool_value(transparent));
    let mut entry = Map::new();
    entry.insert("model".to_string(), Value::Object(model));
    entry.insert("plan".to_string(), Value::Object(plan));
    Value::Object(entry)
}

fn entry_op(request: &Value) -> Result<Value, String> {
    let item = match request.get("item") {
        Some(Value::Object(record)) => record,
        _ => return Err(invalid()),
    };
    let aspects = match request.get("aspects") {
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| item.as_str().map(ToString::to_string).ok_or_else(invalid))
            .collect::<Result<Vec<String>, String>>()?,
        _ => return Err(invalid()),
    };
    let max_number = match request.get("durationsMax") {
        Some(Value::Number(number)) => number.as_i64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    if max_number < 2 {
        return Err(invalid());
    }
    let entry = sunra_catalog_entry(item, &aspects, max_number as usize);
    let mut result = Map::new();
    result.insert("entry".to_string(), entry);
    Ok(Value::Object(result))
}

fn fixed_plan_op(request: &Value) -> Result<Value, String> {
    let kind = match request.get("kind") {
        Some(Value::String(text)) => text.clone(),
        _ => return Err(invalid()),
    };
    let video = kind == "video";
    let mut plan = Map::new();
    plan.insert(
        "references".to_string(),
        serde_json::json!(16),
    );
    plan.insert("start".to_string(), bool_value(video));
    plan.insert("end".to_string(), bool_value(video));
    plan.insert("transparent".to_string(), bool_value(false));
    let mut result = Map::new();
    result.insert("plan".to_string(), Value::Object(plan));
    Ok(Value::Object(result))
}

fn model_list_op(request: &Value) -> Result<Value, String> {
    let value = request.get("value").cloned().ok_or_else(invalid)?;
    let listed = match &value {
        Value::Array(items) => items.iter().all(|item| item.is_object()),
        _ => false,
    };
    let mut result = Map::new();
    result.insert("listed".to_string(), bool_value(listed));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "sunraCatalogEntry" => entry_op(&request),
        "sunraFixedPlan" => fixed_plan_op(&request),
        "isSunraModelList" => model_list_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_sunra_catalog_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_sunra_catalog_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
