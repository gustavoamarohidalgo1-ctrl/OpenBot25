use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

const OTHER_KINDS: [&str; 15] = [
    "embedding",
    "tts",
    "whisper",
    "transcribe",
    "audio",
    "realtime",
    "image",
    "dall-e",
    "moderation",
    "search",
    "instruct",
    "davinci",
    "babbage",
    "sora",
    "chat-latest",
];

fn is_agent_family(id: &str) -> bool {
    id.starts_with("gpt-")
        || id.starts_with("codex-")
        || (id.len() >= 2 && id.starts_with('o') && id.as_bytes()[1].is_ascii_digit())
}

fn is_dated_snapshot(id: &str) -> bool {
    let bytes = id.as_bytes();
    let ends_with_year = bytes.len() >= 5
        && bytes[bytes.len() - 5] == b'-'
        && bytes[bytes.len() - 4..].iter().all(|byte| byte.is_ascii_digit());
    let ends_with_full_date = bytes.len() >= 11
        && bytes[bytes.len() - 11] == b'-'
        && bytes[bytes.len() - 10..bytes.len() - 6]
            .iter()
            .all(|byte| byte.is_ascii_digit())
        && bytes[bytes.len() - 6] == b'-'
        && bytes[bytes.len() - 5..bytes.len() - 3]
            .iter()
            .all(|byte| byte.is_ascii_digit())
        && bytes[bytes.len() - 3] == b'-'
        && bytes[bytes.len() - 2..]
            .iter()
            .all(|byte| byte.is_ascii_digit());
    ends_with_year || ends_with_full_date
}

fn is_retired_family(id: &str) -> bool {
    ["gpt-3.5", "gpt-4.5", "gpt-4"].iter().any(|prefix| {
        id.starts_with(prefix)
            && (id.len() == prefix.len() || id.as_bytes().get(prefix.len()) == Some(&b'-'))
    })
}

fn codex_api_model_ids(request: &Value) -> Result<Value, String> {
    let limit_raw = match request.get("limit") {
        Some(Value::Number(number)) => number.as_u64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    let limit = usize::try_from(limit_raw).map_err(|_| invalid())?;
    let raw_ids = match request.get("ids") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut seen: Vec<String> = Vec::new();
    let mut models: Vec<Value> = Vec::new();
    for item in raw_ids {
        let Value::Object(record) = item else { return Err(invalid()) };
        let id = match record.get("id") {
            Some(Value::String(text)) => text.clone(),
            _ => return Err(invalid()),
        };
        let valid = match record.get("valid") {
            Some(Value::Bool(flag)) => *flag,
            _ => return Err(invalid()),
        };
        if !valid
            || !is_agent_family(&id)
            || OTHER_KINDS.iter().any(|kind| id.contains(kind))
            || is_dated_snapshot(&id)
            || is_retired_family(&id)
        {
            continue;
        }
        if seen.contains(&id) {
            continue;
        }
        seen.push(id.clone());
        let name = match id.strip_prefix("gpt-") {
            Some(rest) => format!("GPT-{rest}"),
            None => id.clone(),
        };
        let mut model = Map::new();
        model.insert("id".to_string(), Value::String(id.clone()));
        model.insert("name".to_string(), Value::String(name));
        model.insert(
            "reasoning".to_string(),
            Value::Bool(!id.starts_with("gpt-4")),
        );
        models.push(Value::Object(model));
    }
    models.truncate(limit);
    let mut result = Map::new();
    result.insert("models".to_string(), Value::Array(models));
    Ok(Value::Object(result))
}

fn saved_key_in(request: &Value) -> Result<Value, String> {
    let text = match request.get("text") {
        Some(Value::String(text)) => text.clone(),
        _ => return Err(invalid()),
    };
    let key: Option<String> = match serde_json::from_str::<Value>(&text) {
        Ok(Value::Object(record)) => match record.get("OPENAI_API_KEY") {
            Some(Value::String(value)) => {
                let trimmed = value.trim();
                if trimmed.is_empty() {
                    None
                } else {
                    Option::Some(trimmed.to_string())
                }
            }
            _ => None,
        },
        _ => None,
    };
    let mut result = Map::new();
    result.insert(
        "key".to_string(),
        key.map(Value::String).unwrap_or(Value::Null),
    );
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "codexApiModelIds" => codex_api_model_ids(&request),
        "savedKeyIn" => saved_key_in(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_codex_api_models_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_codex_api_models_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
