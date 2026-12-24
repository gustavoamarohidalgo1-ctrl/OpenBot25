use serde_json::{Map, Number, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const SHA256_K: [u32; 64] = [
    0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
    0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
    0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
    0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
    0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
    0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
    0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
    0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
];

fn sha256_hex(data: &[u8]) -> String {
    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = data.to_vec();
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());
    for block in padded.as_chunks::<64>().0 {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h) =
            (state[0], state[1], state[2], state[3], state[4], state[5], state[6], state[7]);
        for i in 0..64 {
            let big_s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(big_s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[i])
                .wrapping_add(w[i]);
            let big_s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = big_s0.wrapping_add(maj);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }
    let mut out = String::with_capacity(64);
    for value in state {
        out.push_str(&format!("{value:08x}"));
    }
    out
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn record_get<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    match value {
        Value::Object(map) => map.get(key),
        _ => None,
    }
}

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn default_environment() -> Value {
    let mut viewport = Map::new();
    viewport.insert("mode".to_string(), Value::String("fill".to_string()));
    viewport.insert("width".to_string(), Value::Number(Number::from(1200)));
    viewport.insert("height".to_string(), Value::Number(Number::from(800)));
    viewport.insert("deviceScaleFactor".to_string(), Value::Number(Number::from(1)));
    viewport.insert("preset".to_string(), Value::Null);
    let mut env = Map::new();
    env.insert("viewport".to_string(), Value::Object(viewport));
    env.insert(
        "colorScheme".to_string(),
        Value::String("system".to_string()),
    );
    env.insert("reducedMotion".to_string(), Value::Bool(false));
    Value::Object(env)
}

fn environment_value(value: &Value, dimension_limit: f64) -> Option<Value> {
    let viewport = record_get(value, "viewport")?;
    let mode = field_str(viewport, "mode")?;
    if mode != "fill" && mode != "custom" {
        return None;
    }
    let minimum_width = if mode == "fill" { 1.0 } else { 320.0 };
    let minimum_height = if mode == "fill" { 1.0 } else { 240.0 };
    let width = record_get(viewport, "width").and_then(Value::as_f64)?;
    if width < minimum_width || width > dimension_limit {
        return None;
    }
    let height = record_get(viewport, "height").and_then(Value::as_f64)?;
    if height < minimum_height || height > dimension_limit {
        return None;
    }
    let scale = record_get(viewport, "deviceScaleFactor").and_then(Value::as_f64)?;
    if scale < 0.5 || scale > 4.0 {
        return None;
    }
    if !matches!(
        (width * height * scale * scale).partial_cmp(&8_388_608.0),
        Some(std::cmp::Ordering::Less | std::cmp::Ordering::Equal)
    ) {
        return None;
    }
    let preset = record_get(viewport, "preset")?;
    let preset_ok = matches!(preset, Value::Null)
        || matches!(preset, Value::String(text) if matches!(text.as_str(), "desktop" | "tablet" | "mobile"));
    if !preset_ok {
        return None;
    }
    let color_scheme = field_str(value, "colorScheme")?;
    if !matches!(color_scheme, "light" | "dark" | "system") {
        return None;
    }
    let reduced_motion = record_get(value, "reducedMotion").and_then(Value::as_bool)?;
    let mut viewport_out = Map::new();
    viewport_out.insert("mode".to_string(), Value::String(mode.to_string()));
    viewport_out.insert(
        "width".to_string(),
        record_get(viewport, "width").cloned()?,
    );
    viewport_out.insert(
        "height".to_string(),
        record_get(viewport, "height").cloned()?,
    );
    viewport_out.insert(
        "deviceScaleFactor".to_string(),
        record_get(viewport, "deviceScaleFactor").cloned()?,
    );
    viewport_out.insert("preset".to_string(), preset.clone());
    let mut env = Map::new();
    env.insert("viewport".to_string(), Value::Object(viewport_out));
    env.insert(
        "colorScheme".to_string(),
        Value::String(color_scheme.to_string()),
    );
    env.insert("reducedMotion".to_string(), Value::Bool(reduced_motion));
    Some(Value::Object(env))
}

fn shared_thread_ids(value: Option<&Value>, limit: f64) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    if let Some(Value::Array(items)) = value {
        for item in items {
            let Value::String(text) = item else {
                continue;
            };
            let length = text.chars().count() as f64;
            if length == 0.0 || length > limit || ids.contains(text) {
                continue;
            }
            ids.push(text.clone());
        }
    }
    ids.truncate(64);
    ids
}

fn is_uuid_v4(text: &str) -> bool {
    let bytes = text.as_bytes();
    if bytes.len() != 36 {
        return false;
    }
    for (index, byte) in bytes.iter().enumerate() {
        match index {
            8 | 13 | 18 | 23 => {
                if *byte != b'-' {
                    return false;
                }
            }
            14 => {
                if *byte != b'4' {
                    return false;
                }
            }
            19 => {
                if !matches!(byte, b'8' | b'9' | b'a' | b'b' | b'A' | b'B') {
                    return false;
                }
            }
            _ => {
                if !byte.is_ascii_hexdigit() {
                    return false;
                }
            }
        }
    }
    true
}

fn legacy_agent_id(agent_id: &str) -> String {
    match agent_id.strip_prefix("agent-") {
        Some(rest) if is_uuid_v4(rest) => format!("bot-{rest}"),
        _ => agent_id.to_string(),
    }
}

fn is_agent_session_key(value: &str) -> bool {
    value.len() == 32
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn stored_tab(
    value: &Value,
    persistable: bool,
    profile_valid: bool,
    identifier_limit: f64,
    browser_url_limit: f64,
    dimension_limit: f64,
) -> Option<Value> {
    let record = match value {
        Value::Object(map) => map,
        _ => return None,
    };
    let id = record.get("id").and_then(Value::as_str)?;
    if id.is_empty() || id.chars().count() as f64 > identifier_limit {
        return None;
    }
    let url = record.get("url").and_then(Value::as_str)?;
    if url.chars().count() as f64 > browser_url_limit {
        return None;
    }
    let owner_thread: Option<String> = match record.get("ownerThreadId") {
        Some(Value::Null) => None,
        Some(Value::String(text)) if (text.chars().count() as f64) <= identifier_limit => Some(text.clone()),
        _ => return None,
    };
    let owner_agent_raw: Value = match record.get("ownerAgentId") {
        Some(existing) => existing.clone(),
        None => record.get("ownerBotId").cloned().unwrap_or(Value::Null),
    };
    let owner_agent: Option<String> = match &owner_agent_raw {
        Value::Null => None,
        Value::String(text) if (text.chars().count() as f64) <= identifier_limit => Some(text.clone()),
        _ => return None,
    };
    if !persistable {
        return None;
    }
    let agent_session: Option<String> = match record.get("agentSession") {
        None => None,
        Some(Value::String(text)) if is_agent_session_key(text) => Some(text.clone()),
        Some(_) => return None,
    };
    let profile: Option<String> = match record.get("profile") {
        None => None,
        Some(Value::String(text)) if profile_valid => Some(text.clone()),
        Some(_) => return None,
    };
    let environment = record
        .get("environment")
        .and_then(|candidate| environment_value(candidate, dimension_limit));
    let shared = shared_thread_ids(record.get("sharedThreadIds"), identifier_limit);
    let mut tab = Map::new();
    tab.insert("id".to_string(), Value::String(id.to_string()));
    tab.insert("url".to_string(), Value::String(url.to_string()));
    tab.insert(
        "ownerThreadId".to_string(),
        owner_thread.map_or(Value::Null, Value::String),
    );
    tab.insert(
        "ownerAgentId".to_string(),
        owner_agent.map_or(Value::Null, Value::String),
    );
    if let Some(environment) = environment {
        tab.insert("environment".to_string(), environment);
    }
    if let Some(agent_session) = agent_session {
        tab.insert("agentSession".to_string(), Value::String(agent_session));
    }
    if let Some(profile) = profile {
        tab.insert("profile".to_string(), Value::String(profile));
    }
    if !shared.is_empty() {
        tab.insert(
            "sharedThreadIds".to_string(),
            Value::Array(shared.into_iter().map(Value::String).collect()),
        );
    }
    Some(Value::Object(tab))
}

fn bs_op_preset_dimensions(request: &Value) -> Result<Value, String> {
    let preset = request.get("preset").and_then(Value::as_str).unwrap_or("");
    let dims = match preset {
        "desktop" => Some((1440, 900, 1)),
        "tablet" => Some((820, 1180, 2)),
        "mobile" => Some((390, 844, 3)),
        _ => None,
    };
    let value = match dims {
        Some((width, height, scale)) => {
            let mut out = Map::new();
            out.insert("width".to_string(), Value::from(width));
            out.insert("height".to_string(), Value::from(height));
            out.insert("scale".to_string(), Value::from(scale));
            Value::Object(out)
        }
        None => Value::Null,
    };
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "presetDimensions" => bs_op_preset_dimensions(&request),
        "partition" => {
            let kind = field_str(&request, "kind").ok_or_else(|| "invalidRequest".to_string())?;
            let key = field_str(&request, "key").ok_or_else(|| "invalidRequest".to_string())?;
            if kind == "agent" {
                string_result(format!("openbot-browser-agent-{key}"))
            } else {
                string_result(format!("openbot-browser-profile-{key}"))
            }
        }
        "sessionKey" => {
            let agent_id = field_str(&request, "agentId").ok_or_else(|| "invalidRequest".to_string())?;
            string_result(sha256_hex(agent_id.as_bytes())[..32].to_string())
        }
        "tabSession" => {
            let agent_session = match request.get("agentSession") {
                Some(Value::String(text)) => Some(text.clone()),
                _ => None,
            };
            let profile = match request.get("profile") {
                Some(Value::String(text)) => Some(text.clone()),
                _ => None,
            };
            let value = if let Some(profile_id) = profile {
                let mut session = Map::new();
                session.insert("kind".to_string(), Value::String("profile".to_string()));
                session.insert("profileId".to_string(), Value::String(profile_id));
                Value::Object(session)
            } else if let Some(key) = agent_session {
                let mut session = Map::new();
                session.insert("kind".to_string(), Value::String("agent".to_string()));
                session.insert("key".to_string(), Value::String(key));
                Value::Object(session)
            } else {
                Value::Null
            };
            let mut result = Map::new();
            result.insert("value".to_string(), value);
            Ok(Value::Object(result))
        }
        "sessionFields" => {
            let session = request.get("session").ok_or_else(|| "invalidRequest".to_string())?;
            let mut fields = Map::new();
            if let Value::Object(map) = session {
                let kind = map.get("kind").and_then(Value::as_str).unwrap_or("");
                if kind == "agent" {
                    let key = map
                        .get("key")
                        .and_then(Value::as_str)
                        .ok_or_else(|| "invalidRequest".to_string())?;
                    fields.insert("agentSession".to_string(), Value::String(key.to_string()));
                } else {
                    let profile_id = map
                        .get("profileId")
                        .and_then(Value::as_str)
                        .ok_or_else(|| "invalidRequest".to_string())?;
                    let key = sha256_hex(format!("browser-profile:{profile_id}").as_bytes())[..32].to_string();
                    fields.insert("agentSession".to_string(), Value::String(key));
                    fields.insert("profile".to_string(), Value::String(profile_id.to_string()));
                }
            }
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Object(fields));
            Ok(Value::Object(result))
        }
        "defaultEnvironment" => {
            let mut result = Map::new();
            result.insert("value".to_string(), default_environment());
            Ok(Value::Object(result))
        }
        "environment" => {
            let limit = request
                .get("dimensionLimit")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let raw = request.get("value").cloned().unwrap_or(Value::Null);
            let value = environment_value(&raw, limit);
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                value.unwrap_or(Value::Null),
            );
            Ok(Value::Object(result))
        }
        "sharedThreadIds" => {
            let limit = request
                .get("limit")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let ids = shared_thread_ids(request.get("value"), limit);
            let mut result = Map::new();
            result.insert(
                "ids".to_string(),
                Value::Array(ids.into_iter().map(Value::String).collect()),
            );
            Ok(Value::Object(result))
        }
        "storedTab" => {
            let persistable = request
                .get("persistable")
                .and_then(Value::as_bool)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let profile_valid = request
                .get("profileValid")
                .and_then(Value::as_bool)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let identifier_limit = request
                .get("identifierLimit")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let browser_url_limit = request
                .get("browserUrlLimit")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let dimension_limit = request
                .get("dimensionLimit")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let raw = request.get("value").cloned().unwrap_or(Value::Null);
            let value = stored_tab(
                &raw,
                persistable,
                profile_valid,
                identifier_limit,
                browser_url_limit,
                dimension_limit,
            );
            let mut result = Map::new();
            result.insert("value".to_string(), value.unwrap_or(Value::Null));
            Ok(Value::Object(result))
        }
        "tabOwner" => {
            let tab = request.get("tab").ok_or_else(|| "invalidRequest".to_string())?;
            let owner_agent: Option<String> = match record_get(tab, "ownerAgentId") {
                Some(Value::String(text)) => Some(text.clone()),
                _ => None,
            };
            let owner_thread: Option<String> = match record_get(tab, "ownerThreadId") {
                Some(Value::String(text)) => Some(text.clone()),
                _ => None,
            };
            let agents_raw = request
                .get("agents")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut agents: Vec<(String, Option<String>)> = Vec::new();
            for agent in agents_raw {
                let Value::Object(_) = agent else {
                    return Err("invalidRequest".to_string());
                };
                let Some(id) = record_get(agent, "id").and_then(Value::as_str) else {
                    return Err("invalidRequest".to_string());
                };
                let thread = match record_get(agent, "threadId") {
                    Some(Value::String(text)) => Some(text.clone()),
                    Some(Value::Null) | None => None,
                    Some(_) => return Err("invalidRequest".to_string()),
                };
                agents.push((id.to_string(), thread));
            }
            let legacy_thread = |agent: &(String, Option<String>)| -> Option<String> {
                agent
                    .1
                    .as_ref()
                    .map(|thread| thread.replacen(agent.0.as_str(), &legacy_agent_id(&agent.0), 1))
            };
            let found = agents
                .iter()
                .find(|agent| owner_agent.is_some() && owner_agent.as_deref() == Some(agent.0.as_str()))
                .or_else(|| {
                    agents
                        .iter()
                        .find(|agent| owner_thread.is_some() && agent.1.as_deref() == owner_thread.as_deref())
                })
                .or_else(|| {
                    agents.iter().find(|agent| {
                        owner_agent.is_some()
                            && legacy_agent_id(&agent.0) == owner_agent.clone().unwrap_or_default()
                    })
                })
                .or_else(|| {
                    agents.iter().find(|agent| {
                        owner_thread.is_some() && legacy_thread(agent).as_deref() == owner_thread.as_deref()
                    })
                });
            let value = match found {
                Some((id, thread)) => {
                    let mut owner = Map::new();
                    owner.insert("id".to_string(), Value::String(id.clone()));
                    owner.insert(
                        "threadId".to_string(),
                        thread.clone().map_or(Value::Null, Value::String),
                    );
                    Value::Object(owner)
                }
                None => Value::Null,
            };
            let mut result = Map::new();
            result.insert("value".to_string(), value);
            Ok(Value::Object(result))
        }
        "stateFromFile" => {
            let version = request
                .get("version")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let active_tab_id = match request.get("activeTabId") {
                Some(Value::String(text)) => Some(text.clone()),
                _ => None,
            };
            let tabs_raw = request
                .get("tabs")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut seen: Vec<String> = Vec::new();
            let mut tabs: Vec<Value> = Vec::new();
            for raw_tab in tabs_raw {
                let Value::Object(record) = raw_tab else {
                    return Err("invalidRequest".to_string());
                };
                let Some(id) = record.get("id").and_then(Value::as_str) else {
                    return Err("invalidRequest".to_string());
                };
                if seen.iter().any(|seen_id| seen_id == id) {
                    continue;
                }
                seen.push(id.to_string());
                let persistent_url = record
                    .get("persistentUrl")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "invalidRequest".to_string())?;
                let mut tab = Map::new();
                for (key, value) in record {
                    if key != "persistentUrl" {
                        tab.insert(key.clone(), value.clone());
                    }
                }
                tab.insert("url".to_string(), Value::String(persistent_url.to_string()));
                let environment = if version == 2.0 {
                    match record.get("environment") {
                        Some(env @ Value::Object(_)) => env.clone(),
                        _ => default_environment(),
                    }
                } else {
                    default_environment()
                };
                tab.insert("environment".to_string(), environment);
                tabs.push(Value::Object(tab));
            }
            let mut state = Map::new();
            state.insert("version".to_string(), Value::Number(serde_json::Number::from(2)));
            state.insert(
                "activeTabId".to_string(),
                active_tab_id.map_or(Value::Null, Value::String),
            );
            state.insert("tabs".to_string(), Value::Array(tabs));
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Object(state));
            Ok(Value::Object(result))
        }
        "resolveEnvironment" => {
            let limit = request
                .get("dimensionLimit")
                .and_then(Value::as_f64)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let value = request.get("value").ok_or_else(|| "invalidRequest".to_string())?;
            let current = request.get("current").ok_or_else(|| "invalidRequest".to_string())?;
            let bounds = request.get("bounds").ok_or_else(|| "invalidRequest".to_string())?;
            let preset = match value.get("preset") {
                Some(Value::String(text)) => Some(text.as_str()),
                _ => None,
            };
            let preset_size: Option<(f64, f64, f64)> = match preset {
                Some("desktop") => Some((1440.0, 900.0, 1.0)),
                Some("tablet") => Some((820.0, 1180.0, 2.0)),
                Some("mobile") => Some((390.0, 844.0, 3.0)),
                _ => None,
            };
            let explicit_scale = matches!(value.get("deviceScaleFactor"), Some(Value::Number(_)));
            let current_viewport = record_get(current, "viewport").ok_or_else(|| "invalidRequest".to_string())?;
            let current_mode = field_str(current_viewport, "mode").ok_or_else(|| "invalidRequest".to_string())?;
            let scale_converts_fill = explicit_scale
                && (preset == Some("fill") || (preset.is_none() && current_mode == "fill"));
            let opt_number = |source: &Value, key: &str| -> Option<f64> {
                source.get(key).and_then(Value::as_f64)
            };
            let current_width = opt_number(current_viewport, "width").ok_or_else(|| "invalidRequest".to_string())?;
            let current_height = opt_number(current_viewport, "height").ok_or_else(|| "invalidRequest".to_string())?;
            let bounds_width = opt_number(bounds, "width").ok_or_else(|| "invalidRequest".to_string())?;
            let bounds_height = opt_number(bounds, "height").ok_or_else(|| "invalidRequest".to_string())?;
            let fill_or_scale = preset == Some("fill") || scale_converts_fill;
            let requested_width = opt_number(value, "width")
                .or_else(|| preset_size.map(|size| size.0))
                .unwrap_or(if fill_or_scale { bounds_width } else { current_width });
            let requested_height = opt_number(value, "height")
                .or_else(|| preset_size.map(|size| size.1))
                .unwrap_or(if fill_or_scale { bounds_height } else { current_height });
            let width = (requested_width + 0.5).floor();
            let height = (requested_height + 0.5).floor();
            let has_width = matches!(value.get("width"), Some(Value::Number(_)));
            let has_height = matches!(value.get("height"), Some(Value::Number(_)));
            let mode: &str = if preset == Some("fill") && !explicit_scale {
                "fill"
            } else if preset.is_some() || has_width || has_height || explicit_scale {
                "custom"
            } else {
                current_mode
            };
            let minimum_width = if mode == "fill" { 1.0 } else { 320.0 };
            let minimum_height = if mode == "fill" { 1.0 } else { 240.0 };
            let error: Option<&str> = if width < minimum_width
                || width > limit
                || height < minimum_height
                || height > limit
            {
                Some("range")
            } else {
                None
            };
            let scale = if mode == "fill" {
                1.0
            } else {
                opt_number(value, "deviceScaleFactor")
                    .or_else(|| preset_size.map(|size| size.2))
                    .unwrap_or(opt_number(current_viewport, "deviceScaleFactor").ok_or_else(|| "invalidRequest".to_string())?)
            };
            let error = error.or_else(|| {
                if scale < 0.5 || scale > 4.0 {
                    Some("scale")
                } else if !matches!(
                    (width * height * scale * scale).partial_cmp(&8_388_608.0),
                    Some(std::cmp::Ordering::Less | std::cmp::Ordering::Equal)
                ) {
                    Some("safe")
                } else {
                    None
                }
            });
            let mut result = Map::new();
            result.insert(
                "error".to_string(),
                error.map_or(Value::Null, |code| Value::String(code.to_string())),
            );
            if error.is_none() {
                let resolved_preset: Value = match preset {
                    Some("desktop") => Value::String("desktop".to_string()),
                    Some("tablet") => Value::String("tablet".to_string()),
                    Some("mobile") => Value::String("mobile".to_string()),
                    Some("custom") | Some("fill") => Value::Null,
                    _ => record_get(current_viewport, "preset").cloned().unwrap_or(Value::Null),
                };
                let color_scheme = match value.get("colorScheme") {
                    Some(Value::String(text)) => Value::String(text.clone()),
                    _ => record_get(current, "colorScheme").cloned().unwrap_or(Value::Null),
                };
                let reduced_motion = match value.get("reducedMotion") {
                    Some(Value::Bool(flag)) => Value::Bool(*flag),
                    _ => record_get(current, "reducedMotion").cloned().unwrap_or(Value::Null),
                };
                let width_number =
                    Number::from_f64(width).ok_or_else(|| "invalidRequest".to_string())?;
                let height_number =
                    Number::from_f64(height).ok_or_else(|| "invalidRequest".to_string())?;
                let scale_number =
                    Number::from_f64(scale).ok_or_else(|| "invalidRequest".to_string())?;
                let mut viewport_out = Map::new();
                viewport_out.insert("mode".to_string(), Value::String(mode.to_string()));
                viewport_out.insert("width".to_string(), Value::Number(width_number));
                viewport_out.insert("height".to_string(), Value::Number(height_number));
                viewport_out.insert("deviceScaleFactor".to_string(), Value::Number(scale_number));
                viewport_out.insert("preset".to_string(), resolved_preset);
                let mut env = Map::new();
                env.insert("viewport".to_string(), Value::Object(viewport_out));
                env.insert("colorScheme".to_string(), color_scheme);
                env.insert("reducedMotion".to_string(), reduced_motion);
                result.insert("environment".to_string(), Value::Object(env));
            }
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_browser_state_shapes_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_browser_state_shapes_next(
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
