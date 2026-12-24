use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

const OAUTH_KEYS: [&str; 7] = [
    "code",
    "state",
    "access_token",
    "id_token",
    "refresh_token",
    "oauth_token",
    "oauth_verifier",
];

fn pair_list(value: &Value) -> Result<Vec<(String, String)>, String> {
    let Some(items) = value.as_array() else {
        return Err("invalidRequest".to_string());
    };
    let mut pairs: Vec<(String, String)> = Vec::new();
    for item in items {
        let Some(pair) = item.as_array() else {
            return Err("invalidRequest".to_string());
        };
        if pair.len() != 2 {
            return Err("invalidRequest".to_string());
        }
        let Some(key) = pair[0].as_str() else {
            return Err("invalidRequest".to_string());
        };
        let Some(text) = pair[1].as_str() else {
            return Err("invalidRequest".to_string());
        };
        pairs.push((key.to_string(), text.to_string()));
    }
    Ok(pairs)
}

fn pairs_value(pairs: &[(String, String)]) -> Value {
    Value::Array(
        pairs
            .iter()
            .map(|(key, text)| Value::Array(vec![Value::String(key.clone()), Value::String(text.clone())]))
            .collect(),
    )
}

fn is_x_landing(hostname: &str, pathname: &str) -> bool {
    (hostname == "x.com" || hostname == "www.x.com") && pathname == "/i/jf/onboarding/web"
}

fn popup_scrub(search: &[(String, String)], fragment: &[(String, String)]) -> Value {
    let kept_search: Vec<(String, String)> = search
        .iter()
        .filter(|(key, _)| !OAUTH_KEYS.contains(&key.as_str()))
        .cloned()
        .collect();
    let kept_fragment: Vec<(String, String)> = fragment
        .iter()
        .filter(|(key, _)| !OAUTH_KEYS.contains(&key.as_str()))
        .cloned()
        .collect();
    let mut out = Map::new();
    out.insert("search".to_string(), pairs_value(&kept_search));
    out.insert("fragment".to_string(), pairs_value(&kept_fragment));
    out.insert(
        "changed".to_string(),
        Value::Bool(kept_fragment.len() != fragment.len()),
    );
    Value::Object(out)
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "isXOnboardingLanding" => {
            let hostname = field_str(&request, "hostname").ok_or_else(|| "invalidRequest".to_string())?;
            let pathname = field_str(&request, "pathname").ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(is_x_landing(hostname, pathname))
        }
        "popupScrub" => {
            let search = pair_list(request.get("search").ok_or_else(|| "invalidRequest".to_string())?)?;
            let fragment = pair_list(request.get("fragment").ok_or_else(|| "invalidRequest".to_string())?)?;
            let mut result = Map::new();
            result.insert("value".to_string(), popup_scrub(&search, &fragment));
            Ok(Value::Object(result))
        }
        "isPersistableDecision" => {
            let protocol = request.get("protocol").and_then(Value::as_str);
            bool_result(protocol == Some("http:") || protocol == Some("https:"))
        }
        "isXHost" => {
            let hostname = field_str(&request, "hostname").ok_or_else(|| "invalidRequest".to_string())?;
            bool_result(is_x_host(hostname))
        }
        "sharedThreadIdsFilter" => {
            let values = request.get("values").ok_or_else(|| "invalidRequest".to_string())?;
            let limit = request
                .get("limit")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let max_count = request
                .get("maxCount")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            value_result(shared_thread_ids(values, limit, max_count))
        }
        "tabOwnerFind" => {
            let owner_agent_id = request.get("ownerAgentId").and_then(Value::as_str);
            let owner_thread_id = request.get("ownerThreadId").and_then(Value::as_str);
            let agents = request
                .get("agents")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let found = tab_owner_find(owner_agent_id, owner_thread_id, agents)?;
            let mut result = Map::new();
            let stored = match found {
                Some(index) => Value::from(index as i64),
                None => Value::Null,
            };
            result.insert("value".to_string(), stored);
            Ok(Value::Object(result))
        }
        "popupScrubAll" => {
            let search = request
                .get("search")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let fragment = request
                .get("fragment")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let scrubbed = popup_scrub_all(search, fragment)?;
            let mut result = Map::new();
            result.insert("value".to_string(), scrubbed);
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

fn popup_scrub_all(search: &[Value], fragment: &[Value]) -> Result<Value, String> {
    let blocked = [
        "code",
        "state",
        "access_token",
        "id_token",
        "refresh_token",
        "oauth_token",
        "oauth_verifier",
    ];
    let keep_pairs = |pairs: &[Value]| -> Result<Vec<Value>, String> {
        let mut kept: Vec<Value> = Vec::new();
        for pair in pairs {
            let Some(items) = pair.as_array() else {
                return Err("invalidRequest".to_string());
            };
            if items.len() != 2 {
                return Err("invalidRequest".to_string());
            }
            let Some(key) = items[0].as_str() else {
                return Err("invalidRequest".to_string());
            };
            let Some(text) = items[1].as_str() else {
                return Err("invalidRequest".to_string());
            };
            if blocked.iter().any(|blocked_key| blocked_key == &key) {
                continue;
            }
            kept.push(Value::Array(vec![
                Value::String(key.to_string()),
                Value::String(text.to_string()),
            ]));
        }
        Ok(kept)
    };
    let kept_search = keep_pairs(search)?;
    let kept_fragment = keep_pairs(fragment)?;
    let changed = kept_fragment.len() != fragment.len();
    let mut out = Map::new();
    out.insert("search".to_string(), Value::Array(kept_search));
    out.insert("fragment".to_string(), Value::Array(kept_fragment));
    out.insert("changed".to_string(), Value::Bool(changed));
    Ok(Value::Object(out))
}

fn tab_owner_find(
    owner_agent_id: Option<&str>,
    owner_thread_id: Option<&str>,
    agents: &[Value],
) -> Result<Option<usize>, String> {
    let mut projected: Vec<(String, Option<String>, String, Option<String>)> = Vec::new();
    for agent in agents {
        let Some(record) = agent.as_object() else {
            return Err("invalidRequest".to_string());
        };
        let id = record
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?
            .to_string();
        let thread_id = record
            .get("threadId")
            .and_then(Value::as_str)
            .map(|text| text.to_string());
        let legacy_id = record
            .get("legacyId")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?
            .to_string();
        let legacy_thread = record
            .get("legacyThreadId")
            .and_then(Value::as_str)
            .map(|text| text.to_string());
        projected.push((id, thread_id, legacy_id, legacy_thread));
    }
    type ProjectedAgent = (String, Option<String>, String, Option<String>);
    let claim_matches = |claim: usize, agent: &ProjectedAgent| -> bool {
        let (id, thread_id, legacy_id, legacy_thread) = agent;
        match claim {
            0 => Some(id.as_str()) == owner_agent_id,
            1 => owner_thread_id.is_some() && thread_id.as_deref() == owner_thread_id,
            2 => owner_agent_id.is_some() && Some(legacy_id.as_str()) == owner_agent_id,
            _ => owner_thread_id.is_some() && legacy_thread.as_deref() == owner_thread_id,
        }
    };
    for claim in 0usize..4 {
        if let Some(position) = projected.iter().position(|agent| claim_matches(claim, agent)) {
            return Ok(Some(position));
        }
    }
    Ok(None)
}

fn is_x_host(hostname: &str) -> bool {
    hostname == "x.com" || hostname == "www.x.com"
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn shared_thread_ids(values: &Value, limit: f64, max_count: f64) -> Value {
    let identifier_max = limit.max(0.0) as usize;
    let capacity = max_count.max(0.0) as usize;
    let mut out: Vec<Value> = Vec::new();
    let Some(items) = values.as_array() else {
        return Value::Array(out);
    };
    let mut seen: Vec<String> = Vec::new();
    for item in items {
        let Some(text) = item.as_str() else {
            continue;
        };
        let length = text.chars().count();
        if length == 0 || length > identifier_max {
            continue;
        }
        if seen.iter().any(|entry| entry == text) {
            continue;
        }
        seen.push(text.to_string());
        if seen.len() > capacity {
            break;
        }
        out.push(Value::String(text.to_string()));
        if out.len() >= capacity {
            break;
        }
    }
    Value::Array(out)
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_browser_state_url_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_browser_state_url_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
