use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_bool(value: &Value, key: &str) -> Option<bool> {
    value.get(key).and_then(Value::as_bool)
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

fn js_trim(bytes: &[u8]) -> &[u8] {
    let mut start = 0;
    let mut end = bytes.len();
    while start < end && is_space(bytes[start]) {
        start += 1;
    }
    while end > start && is_space(bytes[end - 1]) {
        end -= 1;
    }
    &bytes[start..end]
}

fn join_normalized(root: &str, name: &str, separator: &str) -> String {
    let windows = separator == "\\";
    let split_kind = |text: &str| -> Vec<String> {
        if windows {
            text.split(['/', '\\']).map(str::to_string).collect()
        } else {
            text.split('/').map(str::to_string).collect()
        }
    };
    let is_absolute = root.starts_with(separator) || (windows && root.starts_with('/'));
    let unc = windows
        && root.chars().take(2).filter(|ch| *ch == '/' || *ch == '\\').count() == 2
        && root.len() >= 2;
    let mut segments = split_kind(root);
    segments.extend(split_kind(name));
    let mut out: Vec<String> = Vec::new();
    let mut reserved = 0usize;
    let mut skip = 0usize;
    if unc {
        let mut taken = 0;
        for segment in &segments {
            if taken == 2 {
                break;
            }
            if !segment.is_empty() {
                out.push(segment.clone());
                taken += 1;
                skip += 1;
            }
        }
        reserved = out.len();
    } else if windows && let Some(first) = segments.first() {
        let first_bytes = first.as_bytes();
        if first_bytes.len() == 2 && first_bytes[0].is_ascii_alphabetic() && first_bytes[1] == b':' {
            out.push(first.clone());
            reserved = 1;
            skip = 1;
        }
    }
    for segment in segments.iter().skip(skip) {
        if segment.is_empty() || segment == "." {
            continue;
        }
        if segment == ".." {
            if out.len() > reserved && out.last().is_some_and(|last| last != "..") {
                out.pop();
            } else if !is_absolute {
                out.push(segment.clone());
            }
            continue;
        }
        out.push(segment.clone());
    }
    let joined = out.join(separator);
    if unc {
        format!("{separator}{separator}{joined}")
    } else if is_absolute {
        format!("{separator}{joined}")
    } else {
        joined
    }
}

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn is_windows_runnable(path: &str, extensions: &[String]) -> bool {
    let last_dot = path.rfind('.');
    let last_sep = path.rfind(['\\', '/']).map_or(-1i64, |index| index as i64);
    match last_dot {
        Some(dot) if (dot as i64) > last_sep => {
            let suffix = path[dot..].to_ascii_lowercase();
            extensions.iter().any(|extension| extension == &suffix)
        }
        _ => false,
    }
}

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

fn str_array<'a>(value: &'a Value, key: &str) -> Option<Vec<&'a str>> {
    let items = value.get(key)?.as_array()?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        out.push(item.as_str()?);
    }
    Some(out)
}

fn pair_list(value: &Value, key: &str) -> Option<Vec<(String, String)>> {
    let items = value.get(key)?.as_array()?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let name = item.get("name").and_then(Value::as_str)?;
        let text = item.get("value").and_then(Value::as_str)?;
        out.push((name.to_string(), text.to_string()));
    }
    Some(out)
}

fn windows_extensions(pathext: Option<&str>) -> Vec<String> {
    let raw = match pathext {
        Some(value) if !js_trim(value.as_bytes()).is_empty() => value,
        _ => ".COM;.EXE;.BAT;.CMD",
    };
    raw.split(';')
        .map(|entry| String::from_utf8_lossy(js_trim(entry.as_bytes())).to_ascii_lowercase())
        .filter(|entry| !entry.is_empty())
        .collect()
}

fn windows_path_entries(value: &str) -> Vec<String> {
    let bytes = value.as_bytes();
    let mut out: Vec<String> = Vec::new();
    let mut index = 0usize;
    while index < bytes.len() {
        if bytes[index] == b';' {
            index += 1;
            continue;
        }
        let match_start = index;
        let mut segments = 0usize;
        while index < bytes.len() {
            if bytes[index] == b'"' {
                match bytes[index + 1..].iter().position(|byte| *byte == b'"') {
                    Some(close_offset) => {
                        index += close_offset + 2;
                        segments += 1;
                    }
                    None => break,
                }
            } else if bytes[index] != b';' {
                while index < bytes.len() && bytes[index] != b';' && bytes[index] != b'"' {
                    index += 1;
                }
                segments += 1;
            } else {
                break;
            }
        }
        if segments > 0 {
            let raw = &value[match_start..index];
            let cleaned: String = raw.chars().filter(|ch| *ch != '"').collect();
            out.push(String::from_utf8_lossy(js_trim(cleaned.as_bytes())).into_owned());
        } else {
            index = match_start + 1;
        }
    }
    out
}

fn table_str(record: &Map<String, Value>, key: &str) -> Result<String, String> {
    record
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| "invalidRequest".to_string())
}

fn server_config(server: &Value) -> Result<&Map<String, Value>, String> {
    server
        .get("config")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())
}

fn config_pairs(config: &Map<String, Value>, key: &str) -> Result<Vec<(String, String)>, String> {
    let Some(value) = config.get(key) else {
        return Ok(Vec::new());
    };
    let Value::Array(items) = value else {
        return Err("invalidRequest".to_string());
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let pair_key = item
            .get("key")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?;
        let pair_value = item
            .get("value")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?;
        out.push((pair_key.to_string(), pair_value.to_string()));
    }
    Ok(out)
}

fn launch_environment(
    config: &Map<String, Value>,
    env_map: &Map<String, Value>,
    path: Option<&str>,
) -> Result<Value, String> {
    let mut env = Map::new();
    if let Some(value) = config.get("envPassthrough") {
        let Value::Array(names) = value else {
            return Err("invalidRequest".to_string());
        };
        for item in names {
            let name = item.as_str().ok_or_else(|| "invalidRequest".to_string())?;
            if let Some(Value::String(value)) = env_map.get(name) {
                env.insert(name.to_string(), Value::String(value.clone()));
            }
        }
    }
    for (key, value) in config_pairs(config, "env")? {
        env.insert(key, Value::String(value));
    }
    if let Some(path) = path
        && !path.is_empty()
    {
        env.insert("PATH".to_string(), Value::String(path.to_string()));
    }
    Ok(Value::Object(env))
}

fn handoff_headers(
    proxied: bool,
    authorization: Option<&str>,
    config: &Map<String, Value>,
) -> Result<Value, String> {
    let mut headers = Map::new();
    if proxied {
        if let Some(auth) = authorization {
            headers.insert(
                "Authorization".to_string(),
                Value::String(format!("Bearer {auth}")),
            );
        }
    } else {
        for (key, value) in config_pairs(config, "headers")? {
            headers.insert(key, Value::String(value));
        }
        let named = headers
            .keys()
            .any(|key| key.eq_ignore_ascii_case("authorization"));
        if let Some(auth) = authorization
            && !named
        {
            headers.insert(
                "Authorization".to_string(),
                Value::String(format!("Bearer {auth}")),
            );
        }
    }
    Ok(Value::Object(headers))
}

fn server_launch_environment(
    server: &Value,
    config: &Map<String, Value>,
    env_map: &Map<String, Value>,
) -> Result<Value, String> {
    let path = field_opt_str(server, "path").ok_or_else(|| "invalidRequest".to_string())?;
    launch_environment(config, env_map, path.as_deref())
}

fn server_handoff_headers(server: &Value, config: &Map<String, Value>) -> Result<Value, String> {
    let proxied = server
        .get("proxied")
        .and_then(Value::as_bool)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let authorization = field_opt_str(server, "authorization").ok_or_else(|| "invalidRequest".to_string())?;
    handoff_headers(proxied, authorization.as_deref(), config)
}

fn pairs_from_map(value: &Value) -> Value {
    let mut out = Vec::new();
    if let Some(map) = value.as_object() {
        for (name, entry) in map {
            let mut pair = Map::new();
            pair.insert("name".to_string(), Value::String(name.clone()));
            pair.insert("value".to_string(), entry.clone());
            out.push(Value::Object(pair));
        }
    }
    Value::Array(out)
}

fn provider_name_value(name: &str) -> String {
    name.chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
                ch
            } else {
                '_'
            }
        })
        .collect()
}

fn reserved_server_name(name: &str) -> bool {
    let lowered = name.trim().to_lowercase();
    lowered == "openbot" || lowered == "openbot_browser"
}

fn codex_key_value(
    base_name: &str,
    computer_use: bool,
    own: &Map<String, Value>,
    transport: &str,
) -> String {
    if computer_use {
        return base_name.to_string();
    }
    let renamed = format!("openbot_{base_name}");
    let renamed_taken = own.contains_key(&renamed) || reserved_server_name(&renamed);
    let own_has_base = own.contains_key(base_name);
    let own_base_transport = own.get(base_name).and_then(Value::as_str);
    if renamed_taken && (!own_has_base || own_base_transport == Some(transport)) {
        base_name.to_string()
    } else {
        renamed
    }
}

fn claude_handoff_op(request: &Value) -> Result<Value, String> {
    let servers = request
        .get("servers")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let env_map = request
        .get("env")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let user_agent = field_opt_str(request, "userAgent").ok_or_else(|| "invalidRequest".to_string())?;
    let mut entries: Vec<Value> = Vec::with_capacity(servers.len());
    for server in servers {
        let config = server_config(server)?;
        let config_name = table_str(config, "name")?;
        let transport = table_str(config, "transport")?;
        if let Some(Value::String(error)) = server.get("error") {
            let reason = field_str(server, "reason").ok_or_else(|| "invalidRequest".to_string())?;
            let mut entry = Map::new();
            entry.insert("isError".to_string(), Value::Bool(true));
            entry.insert("dropName".to_string(), Value::String(config_name.clone()));
            entry.insert("dropReason".to_string(), Value::String(reason.to_string()));
            entry.insert("dropDetail".to_string(), Value::String(error.clone()));
            entry.insert("configName".to_string(), Value::String(config_name));
            entry.insert("transport".to_string(), Value::String(transport));
            entries.push(Value::Object(entry));
            continue;
        }
        let mut entry = Map::new();
        entry.insert("isError".to_string(), Value::Bool(false));
        entry.insert("configName".to_string(), Value::String(config_name));
        entry.insert("transport".to_string(), Value::String(transport));
        entry.insert(
            "command".to_string(),
            Value::String(field_str(server, "command").ok_or_else(|| "invalidRequest".to_string())?.to_string()),
        );
        entry.insert(
            "args".to_string(),
            server.get("args").cloned().ok_or_else(|| "invalidRequest".to_string())?,
        );
        entry.insert(
            "launchEnv".to_string(),
            server_launch_environment(server, config, env_map)?,
        );
        entry.insert(
            "workingDirectory".to_string(),
            Value::String(
                field_str(server, "workingDirectory")
                    .ok_or_else(|| "invalidRequest".to_string())?
                    .to_string(),
            ),
        );
        entry.insert(
            "url".to_string(),
            Value::String(field_str(server, "url").ok_or_else(|| "invalidRequest".to_string())?.to_string()),
        );
        entry.insert(
            "handoffHeaders".to_string(),
            server_handoff_headers(server, config)?,
        );
        entries.push(Value::Object(entry));
    }
    let mut inner = Map::new();
    inner.insert("op".to_string(), Value::String("claudeServers".to_string()));
    inner.insert("servers".to_string(), Value::Array(entries));
    inner.insert(
        "userAgent".to_string(),
        user_agent.map_or(Value::Null, Value::String),
    );
    run(Value::Object(inner))
}

fn codex_handoff_op(request: &Value) -> Result<Value, String> {
    let servers = request
        .get("servers")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let own = request
        .get("own")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let env_map = request
        .get("env")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let conflict_detail = field_str(request, "nameConflictDetail").ok_or_else(|| "invalidRequest".to_string())?;
    let mut entries: Vec<Value> = Vec::with_capacity(servers.len());
    for server in servers {
        let config = server_config(server)?;
        let config_name = table_str(config, "name")?;
        let transport = table_str(config, "transport")?;
        if let Some(Value::String(error)) = server.get("error") {
            let reason = field_str(server, "reason").ok_or_else(|| "invalidRequest".to_string())?;
            let mut entry = Map::new();
            entry.insert("isError".to_string(), Value::Bool(true));
            entry.insert("dropName".to_string(), Value::String(config_name.clone()));
            entry.insert("dropReason".to_string(), Value::String(reason.to_string()));
            entry.insert("dropDetail".to_string(), Value::String(error.clone()));
            entry.insert("configName".to_string(), Value::String(config_name));
            entry.insert("transport".to_string(), Value::String(transport));
            entries.push(Value::Object(entry));
            continue;
        }
        let base_name = provider_name_value(&config_name);
        let computer_use = config.get("id").and_then(Value::as_str) == Some("openbot-computer-use");
        let computed_name = codex_key_value(&base_name, computer_use, own, &transport);
        let mut entry = Map::new();
        entry.insert("isError".to_string(), Value::Bool(false));
        entry.insert("configName".to_string(), Value::String(config_name));
        entry.insert("transport".to_string(), Value::String(transport));
        entry.insert("computedName".to_string(), Value::String(computed_name.clone()));
        entry.insert("baseName".to_string(), Value::String(base_name));
        entry.insert(
            "reservedName".to_string(),
            Value::Bool(reserved_server_name(&computed_name)),
        );
        entry.insert(
            "command".to_string(),
            Value::String(field_str(server, "command").ok_or_else(|| "invalidRequest".to_string())?.to_string()),
        );
        entry.insert(
            "args".to_string(),
            server.get("args").cloned().ok_or_else(|| "invalidRequest".to_string())?,
        );
        entry.insert(
            "launchEnv".to_string(),
            server_launch_environment(server, config, env_map)?,
        );
        entry.insert(
            "workingDirectory".to_string(),
            Value::String(
                field_str(server, "workingDirectory")
                    .ok_or_else(|| "invalidRequest".to_string())?
                    .to_string(),
            ),
        );
        entry.insert(
            "url".to_string(),
            Value::String(field_str(server, "url").ok_or_else(|| "invalidRequest".to_string())?.to_string()),
        );
        entry.insert(
            "handoffHeaders".to_string(),
            server_handoff_headers(server, config)?,
        );
        entries.push(Value::Object(entry));
    }
    let mut inner = Map::new();
    inner.insert("op".to_string(), Value::String("codexServers".to_string()));
    inner.insert("servers".to_string(), Value::Array(entries));
    inner.insert(
        "ownKeys".to_string(),
        Value::Array(own.keys().cloned().map(Value::String).collect()),
    );
    inner.insert(
        "nameConflictDetail".to_string(),
        Value::String(conflict_detail.to_string()),
    );
    run(Value::Object(inner))
}

fn acp_handoff_op(request: &Value) -> Result<Value, String> {
    let servers = request
        .get("servers")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let computed_names = str_array(request, "computedNames").ok_or_else(|| "invalidRequest".to_string())?;
    if computed_names.len() != servers.len() {
        return Err("invalidRequest".to_string());
    }
    let env_map = request
        .get("env")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let relays_stdio = field_bool(request, "relaysStdio").ok_or_else(|| "invalidRequest".to_string())?;
    let limit = match request.get("limit") {
        Some(Value::Null) | None => Value::Null,
        Some(Value::Number(number)) if number.as_u64().is_some() => Value::Number(number.clone()),
        _ => return Err("invalidRequest".to_string()),
    };
    let limit_detail = field_str(request, "limitDetail").ok_or_else(|| "invalidRequest".to_string())?;
    let conflict_detail = field_str(request, "nameConflictDetail").ok_or_else(|| "invalidRequest".to_string())?;
    let working_detail = field_str(request, "workingDirectoryDetail").ok_or_else(|| "invalidRequest".to_string())?;
    let mut entries: Vec<Value> = Vec::with_capacity(servers.len());
    let mut configured_names: Vec<Value> = Vec::with_capacity(servers.len());
    for (index, server) in servers.iter().enumerate() {
        let config = server_config(server)?;
        let config_name = table_str(config, "name")?;
        configured_names.push(Value::String(config_name.clone()));
        let transport = table_str(config, "transport")?;
        if let Some(Value::String(error)) = server.get("error") {
            let reason = field_str(server, "reason").ok_or_else(|| "invalidRequest".to_string())?;
            let mut entry = Map::new();
            entry.insert("isError".to_string(), Value::Bool(true));
            entry.insert("dropName".to_string(), Value::String(config_name.clone()));
            entry.insert("dropReason".to_string(), Value::String(reason.to_string()));
            entry.insert("dropDetail".to_string(), Value::String(error.clone()));
            entry.insert("configName".to_string(), Value::String(config_name));
            entry.insert("transport".to_string(), Value::String(transport));
            entries.push(Value::Object(entry));
            continue;
        }
        let computed_name = computed_names
            .get(index)
            .copied()
            .ok_or_else(|| "invalidRequest".to_string())?;
        let launch_env = server_launch_environment(server, config, env_map)?;
        let handoff = server_handoff_headers(server, config)?;
        let mut entry = Map::new();
        entry.insert("isError".to_string(), Value::Bool(false));
        entry.insert("configName".to_string(), Value::String(config_name));
        entry.insert("transport".to_string(), Value::String(transport));
        entry.insert("computedName".to_string(), Value::String(computed_name.to_string()));
        entry.insert(
            "reservedName".to_string(),
            Value::Bool(reserved_server_name(computed_name)),
        );
        entry.insert(
            "command".to_string(),
            Value::String(field_str(server, "command").ok_or_else(|| "invalidRequest".to_string())?.to_string()),
        );
        entry.insert(
            "args".to_string(),
            server.get("args").cloned().ok_or_else(|| "invalidRequest".to_string())?,
        );
        entry.insert("launchEnvPairs".to_string(), pairs_from_map(&launch_env));
        entry.insert(
            "configWorkingDirectory".to_string(),
            Value::String(table_str(config, "workingDirectory")?),
        );
        entry.insert(
            "url".to_string(),
            Value::String(field_str(server, "url").ok_or_else(|| "invalidRequest".to_string())?.to_string()),
        );
        entry.insert("handoffHeaderPairs".to_string(), pairs_from_map(&handoff));
        entries.push(Value::Object(entry));
    }
    let mut inner = Map::new();
    inner.insert("op".to_string(), Value::String("acpServers".to_string()));
    inner.insert("servers".to_string(), Value::Array(entries));
    inner.insert("configuredNames".to_string(), Value::Array(configured_names));
    inner.insert("relaysStdio".to_string(), Value::Bool(relays_stdio));
    inner.insert("limit".to_string(), limit);
    inner.insert("limitDetail".to_string(), Value::String(limit_detail.to_string()));
    inner.insert(
        "nameConflictDetail".to_string(),
        Value::String(conflict_detail.to_string()),
    );
    inner.insert(
        "workingDirectoryDetail".to_string(),
        Value::String(working_detail.to_string()),
    );
    run(Value::Object(inner))
}

fn codex_config_edits_op(request: &Value) -> Result<Value, String> {
    let saved = match request.get("saved") {
        Some(Value::Object(map)) => Some(map.clone()),
        Some(Value::Null) | None => None,
        _ => return Err("invalidRequest".to_string()),
    };
    let own = request
        .get("own")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let servers = request
        .get("servers")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let placeholder_command = field_str(request, "placeholderCommand").ok_or_else(|| "invalidRequest".to_string())?;
    let placeholder_url = field_str(request, "placeholderUrl").ok_or_else(|| "invalidRequest".to_string())?;
    let computer_use = field_str(request, "computerUseName").ok_or_else(|| "invalidRequest".to_string())?;
    let mut removed: Vec<String> = Vec::new();
    let mut moves: Vec<(String, String)> = Vec::new();
    if let Some(saved_map) = &saved {
        for (name, entry) in saved_map {
            let Some(record) = entry.as_object() else {
                continue;
            };
            let placeholder = record.get("enabled") == Some(&Value::Bool(false))
                && (record.get("url").and_then(Value::as_str) == Some(placeholder_url)
                    || record.get("command").and_then(Value::as_str) == Some(placeholder_command));
            if !placeholder || name.starts_with("openbot_") || name == computer_use {
                continue;
            }
            let renamed = format!("openbot_{name}");
            let reserved = reserved_server_name(&renamed);
            let taken = own.contains_key(&renamed);
            if taken || reserved {
                continue;
            }
            removed.push(name.clone());
            if !saved_map.contains_key(&renamed) {
                moves.push((name.clone(), renamed));
            }
        }
    }
    let mut edits: Map<String, Value> = Map::new();
    for name in &removed {
        edits.insert(name.clone(), Value::Null);
    }
    for (from, to) in &moves {
        let value = saved
            .as_ref()
            .and_then(|map| map.get(from))
            .filter(|value| value.is_object())
            .cloned()
            .unwrap_or(Value::Null);
        edits.insert(to.clone(), value);
    }
    let mut current: Map<String, Value> = Map::new();
    if let Some(saved_map) = &saved {
        for (name, value) in saved_map {
            if !removed.contains(name) {
                current.insert(name.clone(), value.clone());
            }
        }
        for (from, to) in &moves {
            let value = saved_map.get(from).cloned().unwrap_or(Value::Null);
            current.insert(to.clone(), value);
        }
    }
    for (name, server) in servers {
        let has_command = server.get("command").is_some();
        let existing = current.get(name).and_then(Value::as_object);
        let has_own = current.contains_key(name);
        let changed_transport = existing.is_some_and(|item| {
            item.get("enabled") == Some(&Value::Bool(false))
                && if has_command {
                    item.get("url").and_then(Value::as_str) == Some(placeholder_url)
                } else {
                    item.get("command").and_then(Value::as_str) == Some(placeholder_command)
                }
        });
        if has_own && !changed_transport {
            continue;
        }
        let mut value = Map::new();
        if let Some(item) = existing {
            for (key, field_value) in item {
                if key != "command" && key != "url" {
                    value.insert(key.clone(), field_value.clone());
                }
            }
        }
        if has_command {
            value.insert(
                "command".to_string(),
                Value::String(placeholder_command.to_string()),
            );
        } else {
            value.insert("url".to_string(), Value::String(placeholder_url.to_string()));
        }
        value.insert("enabled".to_string(), Value::Bool(false));
        edits.insert(name.clone(), Value::Object(value));
    }
    let mut list: Vec<Value> = Vec::with_capacity(edits.len());
    for (name, value) in edits {
        let mut edit = Map::new();
        edit.insert("keyPath".to_string(), Value::String(format!("mcp_servers.{name}")));
        edit.insert("value".to_string(), value);
        edit.insert("mergeStrategy".to_string(), Value::String("replace".to_string()));
        list.push(Value::Object(edit));
    }
    let mut result = Map::new();
    result.insert("edits".to_string(), Value::Array(list));
    Ok(Value::Object(result))
}

fn registration_value(request: &Value) -> Result<Value, String> {
    let has_command = request.get("hasCommand").and_then(Value::as_bool).unwrap_or(false);
    let placeholder_command = request
        .get("placeholderCommand")
        .and_then(Value::as_str)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let placeholder_url = request
        .get("placeholderUrl")
        .and_then(Value::as_str)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let has_own = request.get("hasOwn").and_then(Value::as_bool).unwrap_or(false);
    let existing = match request.get("existing") {
        Some(Value::Object(item)) => Some(item.clone()),
        _ => None,
    };
    let changed_transport = existing.as_ref().is_some_and(|item| {
        item.get("enabled") == Some(&Value::Bool(false))
            && if has_command {
                item.get("url").and_then(Value::as_str) == Some(placeholder_url)
            } else {
                item.get("command").and_then(Value::as_str) == Some(placeholder_command)
            }
    });
    let mut result = Map::new();
    if has_own && !changed_transport {
        result.insert("skip".to_string(), Value::Bool(true));
        result.insert("value".to_string(), Value::Null);
        return Ok(Value::Object(result));
    }
    let mut value = Map::new();
    if let Some(item) = &existing {
        for (key, field_value) in item {
            if key != "command" && key != "url" {
                value.insert(key.clone(), field_value.clone());
            }
        }
    }
    if has_command {
        value.insert("command".to_string(), Value::String(placeholder_command.to_string()));
    } else {
        value.insert("url".to_string(), Value::String(placeholder_url.to_string()));
    }
    value.insert("enabled".to_string(), Value::Bool(false));
    result.insert("skip".to_string(), Value::Bool(false));
    result.insert("value".to_string(), Value::Object(value));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "codexConfigEdits" => codex_config_edits_op(&request),
        "claudeHandoff" => claude_handoff_op(&request),
        "codexHandoff" => codex_handoff_op(&request),
        "acpHandoff" => acp_handoff_op(&request),
        "agentServers" => {
            let computer_use = field_bool(&request, "computerUse").ok_or_else(|| "invalidRequest".to_string())?;
            let computer_use_id =
                field_str(&request, "computerUseId").ok_or_else(|| "invalidRequest".to_string())?;
            let configs = request
                .get("configs")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut kept: Vec<Value> = Vec::new();
            for config in configs {
                let id = config
                    .get("id")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "invalidRequest".to_string())?;
                if computer_use || id != computer_use_id {
                    kept.push(config.clone());
                }
            }
            let mut result = Map::new();
            result.insert("configs".to_string(), Value::Array(kept));
            Ok(Value::Object(result))
        }
        "paramsFromInput" => {
            let record = request.get("params").and_then(Value::as_object);
            let computer_use = record.is_none_or(|map| map.get("computerUse") != Some(&Value::Bool(false)));
            let agent_id = record
                .and_then(|map| map.get("openbotAgentId"))
                .and_then(Value::as_str)
                .map_or(Value::Null, |text| Value::String(text.to_string()));
            let mut result = Map::new();
            result.insert("computerUse".to_string(), Value::Bool(computer_use));
            result.insert("agentId".to_string(), agent_id);
            Ok(Value::Object(result))
        }
        "environmentForConfig" => {
            let names = request
                .get("envPassthrough")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let values = request
                .get("envValues")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            if names.len() != values.len() {
                return Err("invalidRequest".to_string());
            }
            let mut env = Map::new();
            for (name, value) in names.iter().zip(values) {
                let name = name.as_str().ok_or_else(|| "invalidRequest".to_string())?;
                match value {
                    Value::String(text) => {
                        env.insert(name.to_string(), Value::String(text.clone()));
                    }
                    Value::Null => {}
                    _ => return Err("invalidRequest".to_string()),
                }
            }
            let pairs = request
                .get("env")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            for pair in pairs {
                let key = pair.get("key").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
                let value = pair.get("value").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
                env.insert(key.to_string(), Value::String(value.to_string()));
            }
            if let Some(path) = field_opt_str(&request, "pathOverride").ok_or_else(|| "invalidRequest".to_string())? {
                env.insert("PATH".to_string(), Value::String(path));
            }
            let mut result = Map::new();
            result.insert("env".to_string(), Value::Object(env));
            Ok(Value::Object(result))
        }
        "params" => {
            let is_record = field_bool(&request, "isRecord").ok_or_else(|| "invalidRequest".to_string())?;
            let has_computer_use =
                field_bool(&request, "hasComputerUse").ok_or_else(|| "invalidRequest".to_string())?;
            let computer_use_is_false =
                field_bool(&request, "computerUseIsFalse").ok_or_else(|| "invalidRequest".to_string())?;
            let agent_id = field_opt_str(&request, "agentId").ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert(
                "computerUse".to_string(),
                Value::Bool(!is_record || !has_computer_use || !computer_use_is_false),
            );
            result.insert(
                "agentId".to_string(),
                if is_record {
                    agent_id.map_or(Value::Null, Value::String)
                } else {
                    Value::Null
                },
            );
            Ok(Value::Object(result))
        }
        "pickWindows" => {
            let stdout = field_str(&request, "stdout").ok_or_else(|| "invalidRequest".to_string())?;
            let extensions_raw = request
                .get("extensions")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut extensions: Vec<String> = Vec::new();
            for entry in extensions_raw {
                extensions.push(
                    entry
                        .as_str()
                        .ok_or_else(|| "invalidRequest".to_string())?
                        .to_string(),
                );
            }
            let mut lines: Vec<String> = Vec::new();
            for segment in stdout.split('\n') {
                let trimmed = js_trim(segment.strip_suffix('\r').unwrap_or(segment).as_bytes());
                if !trimmed.is_empty() {
                    lines.push(String::from_utf8_lossy(trimmed).into_owned());
                }
            }
            let picked = lines
                .iter()
                .find(|line| is_windows_runnable(line, &extensions))
                .or_else(|| lines.first());
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                picked.map_or(Value::Null, |line| Value::String(line.clone())),
            );
            Ok(Value::Object(result))
        }
        "environment" => {
            let passthrough = request
                .get("passthrough")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let pairs = request
                .get("pairs")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let path_override =
                field_opt_str(&request, "pathOverride").ok_or_else(|| "invalidRequest".to_string())?;
            let mut env = Map::new();
            for entry in passthrough {
                let name = entry.get("name").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
                let value = match entry.get("value") {
                    Some(Value::String(text)) => Some(text.clone()),
                    Some(Value::Null) | None => None,
                    _ => return Err("invalidRequest".to_string()),
                };
                if let Some(value) = value {
                    env.insert(name.to_string(), Value::String(value));
                }
            }
            for pair in pairs {
                let key = pair.get("key").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
                let value = pair.get("value").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
                env.insert(key.to_string(), Value::String(value.to_string()));
            }
            if let Some(path) = path_override {
                env.insert("PATH".to_string(), Value::String(path));
            }
            let mut result = Map::new();
            result.insert("env".to_string(), Value::Object(env));
            Ok(Value::Object(result))
        }
        "grokName" => {
            let name = field_str(&request, "name").ok_or_else(|| "invalidRequest".to_string())?;
            let mut joined = String::new();
            let mut previous_underscore = false;
            for ch in name.chars() {
                if ch == '_' {
                    if !previous_underscore {
                        joined.push('_');
                    }
                    previous_underscore = true;
                } else {
                    joined.push(ch);
                    previous_underscore = false;
                }
            }
            let trimmed = joined.trim_end_matches('_');
            let value = if trimmed.is_empty() {
                "server".to_string()
            } else if trimmed.chars().next().is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '_') {
                trimmed.to_string()
            } else {
                format!("_{trimmed}")
            };
            string_result(value)
        }
        "providerName" => {
            let name = field_str(&request, "name").ok_or_else(|| "invalidRequest".to_string())?;
            let value: String = name
                .chars()
                .map(|ch| {
                    if ch.is_ascii_alphanumeric() || ch == '_' || ch == '-' {
                        ch
                    } else {
                        '_'
                    }
                })
                .collect();
            string_result(value)
        }
        "acpName" => {
            let is_computer_use =
                field_bool(&request, "isComputerUse").ok_or_else(|| "invalidRequest".to_string())?;
            let formed_base = field_str(&request, "formedBase").ok_or_else(|| "invalidRequest".to_string())?;
            let formed_renamed =
                field_str(&request, "formedRenamed").ok_or_else(|| "invalidRequest".to_string())?;
            let renamed_reserved =
                field_bool(&request, "renamedReserved").ok_or_else(|| "invalidRequest".to_string())?;
            let own = request
                .get("own")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let own_contains = |needle: &str| {
                own.iter().any(|entry| entry.as_str() == Some(needle))
            };
            let value = if is_computer_use || !own_contains(formed_base) || own_contains(formed_renamed) || renamed_reserved {
                formed_base.to_string()
            } else {
                formed_renamed.to_string()
            };
            string_result(value)
        }
        "codexKey" => {
            let base_name = field_str(&request, "baseName").ok_or_else(|| "invalidRequest".to_string())?;
            let is_computer_use =
                field_bool(&request, "isComputerUse").ok_or_else(|| "invalidRequest".to_string())?;
            let renamed = field_str(&request, "renamed").ok_or_else(|| "invalidRequest".to_string())?;
            let own_keys = request
                .get("ownKeys")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let own_base_transport =
                field_opt_str(&request, "ownBaseTransport").ok_or_else(|| "invalidRequest".to_string())?;
            let renamed_reserved =
                field_bool(&request, "renamedReserved").ok_or_else(|| "invalidRequest".to_string())?;
            let transport = field_str(&request, "transport").ok_or_else(|| "invalidRequest".to_string())?;
            if is_computer_use {
                return string_result(base_name.to_string());
            }
            let renamed_taken = own_keys
                .iter()
                .any(|entry| entry.as_str() == Some(renamed))
                || renamed_reserved;
            let own_has_base = own_keys
                .iter()
                .any(|entry| entry.as_str() == Some(base_name));
            let value = if renamed_taken
                && (!own_has_base || own_base_transport.as_deref() == Some(transport))
            {
                base_name.to_string()
            } else {
                renamed.to_string()
            };
            string_result(value)
        }
        "codexKeyTaken" => {
            let key = field_str(&request, "key").ok_or_else(|| "invalidRequest".to_string())?;
            let record_has_key =
                field_bool(&request, "recordHasKey").ok_or_else(|| "invalidRequest".to_string())?;
            let base_name = field_str(&request, "baseName").ok_or_else(|| "invalidRequest".to_string())?;
            let own_has_key = field_bool(&request, "ownHasKey").ok_or_else(|| "invalidRequest".to_string())?;
            let reserved = field_bool(&request, "reserved").ok_or_else(|| "invalidRequest".to_string())?;
            let taken = record_has_key || (key != base_name && (own_has_key || reserved));
            let mut result = Map::new();
            result.insert("taken".to_string(), Value::Bool(taken));
            Ok(Value::Object(result))
        }
        "codexThreadServers" => {
            let disabled = request
                .get("disabled")
                .and_then(Value::as_object)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let servers = request
                .get("servers")
                .and_then(Value::as_object)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut record = disabled.clone();
            for (name, server) in servers {
                record.insert(name.clone(), server.clone());
            }
            for (name, server) in servers {
                let mut merged = match disabled.get(name) {
                    Some(Value::Object(entry)) => entry.clone(),
                    _ => Map::new(),
                };
                if let Value::Object(server_record) = server {
                    for (key, value) in server_record {
                        merged.insert(key.clone(), value.clone());
                    }
                }
                merged.insert("enabled".to_string(), Value::Bool(true));
                record.insert(name.clone(), Value::Object(merged));
            }
            let mut result = Map::new();
            result.insert("record".to_string(), Value::Object(record));
            Ok(Value::Object(result))
        }
        "expandHome" => {
            let value = field_str(&request, "value").ok_or_else(|| "invalidRequest".to_string())?;
            let home = field_str(&request, "home").ok_or_else(|| "invalidRequest".to_string())?;
            let windows = field_bool(&request, "windows").ok_or_else(|| "invalidRequest".to_string())?;
            let trimmed = js_trim(value.as_bytes());
            let trimmed_text = String::from_utf8_lossy(trimmed).into_owned();
            let home_relative = if windows {
                trimmed_text.starts_with("~/") || trimmed_text.starts_with("~\\")
            } else {
                trimmed_text.starts_with("~/")
            };
            if trimmed_text != "~" && !home_relative {
                return string_result(trimmed_text);
            }
            let rest = if trimmed_text.len() >= 2 {
                &trimmed_text[2..]
            } else {
                ""
            };
            let separator = if windows { "\\" } else { "/" };
            let joined = if rest.is_empty() {
                home.to_string()
            } else {
                join_normalized(home, rest, separator)
            };
            string_result(joined)
        }
        "claudeServers" => {
            let servers = request
                .get("servers")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let user_agent = field_opt_str(&request, "userAgent").ok_or_else(|| "invalidRequest".to_string())?;
            let mut record = Map::new();
            let mut dropped: Vec<Value> = Vec::new();
            for server in servers {
                if server.get("isError") == Some(&Value::Bool(true)) {
                    let mut drop = Map::new();
                    drop.insert(
                        "name".to_string(),
                        Value::String(field_str(server, "dropName").ok_or_else(|| "invalidRequest".to_string())?.to_string()),
                    );
                    drop.insert(
                        "reason".to_string(),
                        Value::String(field_str(server, "dropReason").ok_or_else(|| "invalidRequest".to_string())?.to_string()),
                    );
                    drop.insert(
                        "detail".to_string(),
                        Value::String(field_str(server, "dropDetail").ok_or_else(|| "invalidRequest".to_string())?.to_string()),
                    );
                    dropped.push(Value::Object(drop));
                    continue;
                }
                let config_name = field_str(server, "configName").ok_or_else(|| "invalidRequest".to_string())?;
                let transport = field_str(server, "transport").ok_or_else(|| "invalidRequest".to_string())?;
                let entry = if transport == "stdio" {
                    let mut item = Map::new();
                    item.insert("type".to_string(), Value::String("stdio".to_string()));
                    item.insert(
                        "command".to_string(),
                        Value::String(field_str(server, "command").ok_or_else(|| "invalidRequest".to_string())?.to_string()),
                    );
                    item.insert(
                        "args".to_string(),
                        Value::Array(
                            str_array(server, "args")
                                .ok_or_else(|| "invalidRequest".to_string())?
                                .into_iter()
                                .map(|arg| Value::String(arg.to_string()))
                                .collect(),
                        ),
                    );
                    item.insert(
                        "env".to_string(),
                        server.get("launchEnv").cloned().ok_or_else(|| "invalidRequest".to_string())?,
                    );
                    let working_directory =
                        field_str(server, "workingDirectory").ok_or_else(|| "invalidRequest".to_string())?;
                    if !working_directory.is_empty() {
                        item.insert("cwd".to_string(), Value::String(working_directory.to_string()));
                    }
                    Value::Object(item)
                } else {
                    let mut headers = server
                        .get("handoffHeaders")
                        .and_then(Value::as_object)
                        .cloned()
                        .ok_or_else(|| "invalidRequest".to_string())?;
                    if let Some(agent) = &user_agent
                        && !headers.keys().any(|key| key.eq_ignore_ascii_case("user-agent")) {
                            headers.insert("User-Agent".to_string(), Value::String(agent.clone()));
                        }
                    let mut item = Map::new();
                    item.insert("type".to_string(), Value::String("http".to_string()));
                    item.insert(
                        "url".to_string(),
                        Value::String(field_str(server, "url").ok_or_else(|| "invalidRequest".to_string())?.to_string()),
                    );
                    item.insert("headers".to_string(), Value::Object(headers));
                    Value::Object(item)
                };
                record.insert(config_name.to_string(), entry);
            }
            let mut result = Map::new();
            result.insert("servers".to_string(), Value::Object(record));
            result.insert("dropped".to_string(), Value::Array(dropped));
            Ok(Value::Object(result))
        }
        "acpServers" => {
            let servers = request
                .get("servers")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let configured_names =
                str_array(&request, "configuredNames").ok_or_else(|| "invalidRequest".to_string())?;
            let relays_stdio = field_bool(&request, "relaysStdio").ok_or_else(|| "invalidRequest".to_string())?;
            let limit: Option<u64> = match request.get("limit") {
                Some(Value::Null) | None => None,
                Some(Value::Number(number)) => number.as_u64(),
                _ => return Err("invalidRequest".to_string()),
            };
            let limit_detail = field_str(&request, "limitDetail").ok_or_else(|| "invalidRequest".to_string())?;
            let conflict_detail =
                field_str(&request, "nameConflictDetail").ok_or_else(|| "invalidRequest".to_string())?;
            let working_detail =
                field_str(&request, "workingDirectoryDetail").ok_or_else(|| "invalidRequest".to_string())?;
            let mut entries: Vec<Value> = Vec::new();
            let mut dropped: Vec<Value> = Vec::new();
            for server in servers {
                let config_name = field_str(server, "configName").ok_or_else(|| "invalidRequest".to_string())?;
                if server.get("isError") == Some(&Value::Bool(true)) {
                    let mut drop = Map::new();
                    drop.insert(
                        "name".to_string(),
                        Value::String(field_str(server, "dropName").ok_or_else(|| "invalidRequest".to_string())?.to_string()),
                    );
                    drop.insert(
                        "reason".to_string(),
                        Value::String(field_str(server, "dropReason").ok_or_else(|| "invalidRequest".to_string())?.to_string()),
                    );
                    drop.insert(
                        "detail".to_string(),
                        Value::String(field_str(server, "dropDetail").ok_or_else(|| "invalidRequest".to_string())?.to_string()),
                    );
                    dropped.push(Value::Object(drop));
                    continue;
                }
                if limit.is_some_and(|cap| entries.len() as u64 >= cap) {
                    let mut drop = Map::new();
                    drop.insert("name".to_string(), Value::String(config_name.to_string()));
                    drop.insert("reason".to_string(), Value::String("provider_limit".to_string()));
                    drop.insert("detail".to_string(), Value::String(limit_detail.to_string()));
                    dropped.push(Value::Object(drop));
                    continue;
                }
                let name = field_str(server, "computedName").ok_or_else(|| "invalidRequest".to_string())?;
                let reserved_name =
                    field_bool(server, "reservedName").ok_or_else(|| "invalidRequest".to_string())?;
                let name_taken = entries
                    .iter()
                    .any(|entry| entry.get("name").and_then(Value::as_str) == Some(name));
                let configured_match = name != config_name
                    && (configured_names.iter().any(|configured| configured == &name) || reserved_name);
                if name_taken || configured_match {
                    let mut drop = Map::new();
                    drop.insert("name".to_string(), Value::String(config_name.to_string()));
                    drop.insert("reason".to_string(), Value::String("name_conflict".to_string()));
                    drop.insert("detail".to_string(), Value::String(conflict_detail.to_string()));
                    dropped.push(Value::Object(drop));
                    continue;
                }
                let transport = field_str(server, "transport").ok_or_else(|| "invalidRequest".to_string())?;
                if transport == "stdio" {
                    let working_directory =
                        field_str(server, "configWorkingDirectory").ok_or_else(|| "invalidRequest".to_string())?;
                    if !working_directory.is_empty() && !relays_stdio {
                        let mut drop = Map::new();
                        drop.insert("name".to_string(), Value::String(config_name.to_string()));
                        drop.insert(
                            "reason".to_string(),
                            Value::String("working_directory_unsupported".to_string()),
                        );
                        drop.insert("detail".to_string(), Value::String(working_detail.to_string()));
                        dropped.push(Value::Object(drop));
                        continue;
                    }
                    let mut item = Map::new();
                    item.insert("name".to_string(), Value::String(name.to_string()));
                    item.insert(
                        "command".to_string(),
                        Value::String(field_str(server, "command").ok_or_else(|| "invalidRequest".to_string())?.to_string()),
                    );
                    item.insert(
                        "args".to_string(),
                        Value::Array(
                            str_array(server, "args")
                                .ok_or_else(|| "invalidRequest".to_string())?
                                .into_iter()
                                .map(|arg| Value::String(arg.to_string()))
                                .collect(),
                        ),
                    );
                    let env_pairs = pair_list(server, "launchEnvPairs").ok_or_else(|| "invalidRequest".to_string())?;
                    item.insert(
                        "env".to_string(),
                        Value::Array(
                            env_pairs
                                .into_iter()
                                .map(|(pair_name, pair_value)| {
                                    let mut pair = Map::new();
                                    pair.insert("name".to_string(), Value::String(pair_name));
                                    pair.insert("value".to_string(), Value::String(pair_value));
                                    Value::Object(pair)
                                })
                                .collect(),
                        ),
                    );
                    if !working_directory.is_empty() {
                        item.insert("cwd".to_string(), Value::String(working_directory.to_string()));
                    }
                    entries.push(Value::Object(item));
                } else {
                    let header_pairs =
                        pair_list(server, "handoffHeaderPairs").ok_or_else(|| "invalidRequest".to_string())?;
                    let mut item = Map::new();
                    item.insert("type".to_string(), Value::String("http".to_string()));
                    item.insert("name".to_string(), Value::String(name.to_string()));
                    item.insert(
                        "url".to_string(),
                        Value::String(field_str(server, "url").ok_or_else(|| "invalidRequest".to_string())?.to_string()),
                    );
                    item.insert(
                        "headers".to_string(),
                        Value::Array(
                            header_pairs
                                .into_iter()
                                .map(|(pair_name, pair_value)| {
                                    let mut pair = Map::new();
                                    pair.insert("name".to_string(), Value::String(pair_name));
                                    pair.insert("value".to_string(), Value::String(pair_value));
                                    Value::Object(pair)
                                })
                                .collect(),
                        ),
                    );
                    entries.push(Value::Object(item));
                }
            }
            let mut result = Map::new();
            result.insert("servers".to_string(), Value::Array(entries));
            result.insert("dropped".to_string(), Value::Array(dropped));
            Ok(Value::Object(result))
        }
        "codexTransports" => {
            let configured = match request.get("configured") {
                Some(Value::Object(record)) => record.clone(),
                Some(Value::Null) | None => Map::new(),
                _ => return Err("invalidRequest".to_string()),
            };
            let placeholder_command =
                field_str(&request, "placeholderCommand").ok_or_else(|| "invalidRequest".to_string())?;
            let placeholder_url = field_str(&request, "placeholderUrl").ok_or_else(|| "invalidRequest".to_string())?;
            let mut transports = Map::new();
            for (name, entry) in &configured {
                let Some(entry_record) = entry.as_object() else {
                    continue;
                };
                if let Some(command) = entry_record.get("command").and_then(Value::as_str)
                    && command != placeholder_command {
                        transports.insert(name.clone(), Value::String("stdio".to_string()));
                        continue;
                    }
                if let Some(url) = entry_record.get("url").and_then(Value::as_str)
                    && url != placeholder_url {
                        transports.insert(name.clone(), Value::String("http".to_string()));
                    }
            }
            let mut result = Map::new();
            result.insert("transports".to_string(), Value::Object(transports));
            Ok(Value::Object(result))
        }
        "plainKeyPlaceholders" => {
            let entries = request
                .get("entries")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let own_keys = request
                .get("ownKeys")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let computer_use = request
                .get("computerUseName")
                .and_then(Value::as_str)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut pairs: Vec<Value> = Vec::new();
            for entry in entries {
                let name = entry.get("name").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
                let placeholder = entry.get("placeholder").and_then(Value::as_bool).unwrap_or(false);
                if !placeholder || name.starts_with("openbot_") || name == computer_use {
                    continue;
                }
                let renamed = format!("openbot_{name}");
                let reserved = entry.get("reserved").and_then(Value::as_bool).unwrap_or(false);
                let taken = own_keys.iter().any(|key| key.as_str() == Some(renamed.as_str()));
                if taken || reserved {
                    continue;
                }
                pairs.push(Value::Array(vec![
                    Value::String(name.to_string()),
                    Value::String(renamed),
                ]));
            }
            let mut result = Map::new();
            result.insert("pairs".to_string(), Value::Array(pairs));
            Ok(Value::Object(result))
        }
        "userLayerIndex" => {
            let layers = request
                .get("layers")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut found: Option<usize> = None;
            for (index, layer) in layers.iter().enumerate() {
                let is_record = layer.get("isRecord").and_then(Value::as_bool).unwrap_or(false);
                let kind = layer.get("type").and_then(Value::as_str);
                let has_profile = layer.get("hasProfile").and_then(Value::as_bool).unwrap_or(false);
                if is_record && kind == Some("user") && !has_profile {
                    found = Some(index);
                    break;
                }
            }
            let mut result = Map::new();
            result.insert(
                "index".to_string(),
                found.map_or(Value::Null, |index| Value::from(index as u64)),
            );
            Ok(Value::Object(result))
        }
        "registrationValueFromFields" => {
            let result = registration_value(&request)?;
            let skip = result.get("skip") == Some(&Value::Bool(true));
            let mut out = Map::new();
            out.insert(
                "value".to_string(),
                if skip {
                    Value::Null
                } else {
                    result.get("value").cloned().unwrap_or(Value::Null)
                },
            );
            Ok(Value::Object(out))
        }
        "registrationValue" => registration_value(&request),
        "codexDisabledList" => {
            let configured = match request.get("configured") {
                Some(Value::Object(record)) => record.clone(),
                Some(Value::Null) | None => Map::new(),
                _ => return Err("invalidRequest".to_string()),
            };
            let mut disabled = Map::new();
            for (name, entry) in &configured {
                let mut item = Map::new();
                item.insert("enabled".to_string(), Value::Bool(false));
                if let Some(tools) = entry.get("tools").filter(|tools| tools.is_object()) {
                    item.insert("tools".to_string(), tools.clone());
                }
                disabled.insert(name.clone(), Value::Object(item));
            }
            let mut result = Map::new();
            result.insert("disabled".to_string(), Value::Object(disabled));
            Ok(Value::Object(result))
        }
        "filterConfigs" => {
            let mode = field_str(&request, "mode").ok_or_else(|| "invalidRequest".to_string())?;
            let computer_use_id =
                field_str(&request, "computerUseId").ok_or_else(|| "invalidRequest".to_string())?;
            let entries = request
                .get("entries")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut kept: Vec<Value> = Vec::new();
            for entry in entries {
                let enabled = field_bool(entry, "enabled").ok_or_else(|| "invalidRequest".to_string())?;
                let config = entry.get("config").cloned().ok_or_else(|| "invalidRequest".to_string())?;
                let keep = match mode {
                    "deferred" => {
                        let id = config
                            .get("id")
                            .and_then(Value::as_str)
                            .ok_or_else(|| "invalidRequest".to_string())?;
                        enabled && id != computer_use_id
                    }
                    "opencode" => {
                        let reserved = field_bool(entry, "reserved").ok_or_else(|| "invalidRequest".to_string())?;
                        enabled && !reserved
                    }
                    _ => return Err("invalidRequest".to_string()),
                };
                if keep {
                    if config.get("id").and_then(Value::as_str).is_none() {
                        return Err("invalidRequest".to_string());
                    }
                    kept.push(config);
                }
            }
            let mut result = Map::new();
            result.insert("configs".to_string(), Value::Array(kept));
            Ok(Value::Object(result))
        }
        "directNamespaces" => {
            let has = field_bool(&request, "has").ok_or_else(|| "invalidRequest".to_string())?;
            let name = field_str(&request, "name").ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert(
                "namespaces".to_string(),
                Value::Array(if has {
                    vec![Value::String(format!("mcp__{name}"))]
                } else {
                    Vec::new()
                }),
            );
            Ok(Value::Object(result))
        }
        "handoffHeaders" => {
            let proxied = field_bool(&request, "proxied").ok_or_else(|| "invalidRequest".to_string())?;
            let authorization =
                field_opt_str(&request, "authorization").ok_or_else(|| "invalidRequest".to_string())?;
            let pairs_raw = request
                .get("pairs")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut headers = Map::new();
            if proxied {
                if let Some(auth) = authorization {
                    headers.insert("Authorization".to_string(), Value::String(format!("Bearer {auth}")));
                }
            } else {
                for pair in pairs_raw {
                    let key = pair.get("key").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
                    let value = pair.get("value").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
                    headers.insert(key.to_string(), Value::String(value.to_string()));
                }
                let named = headers.keys().any(|key| key.eq_ignore_ascii_case("authorization"));
                if let Some(auth) = authorization
                    && !named {
                        headers.insert("Authorization".to_string(), Value::String(format!("Bearer {auth}")));
                    }
            }
            let mut result = Map::new();
            result.insert("headers".to_string(), Value::Object(headers));
            Ok(Value::Object(result))
        }
        "fingerprint" => {
            let entries = request
                .get("entries")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let mut values: Vec<String> = Vec::new();
            for entry in entries {
                let enabled = field_bool(entry, "enabled").ok_or_else(|| "invalidRequest".to_string())?;
                let reserved = field_bool(entry, "reserved").ok_or_else(|| "invalidRequest".to_string())?;
                if !enabled || reserved {
                    continue;
                }
                let secret_pairs: Vec<String> = match entry.get("secretPairs") {
                    Some(Value::Array(items)) => {
                        let mut pairs = Vec::new();
                        for item in items {
                            let key = item.get("key").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
                            let value = item.get("value").and_then(Value::as_str).ok_or_else(|| "invalidRequest".to_string())?;
                            pairs.push(format!("{key}={value}"));
                        }
                        pairs
                    }
                    _ => return Err("invalidRequest".to_string()),
                };
                let digest = sha256_hex(secret_pairs.join("\u{0}").as_bytes());
                let get = |key: &str| field_str(entry, key).ok_or_else(|| "invalidRequest".to_string());
                let joined = [
                    get("name")?.to_string(),
                    get("transport")?.to_string(),
                    get("command")?.to_string(),
                    str_array(entry, "args").ok_or_else(|| "invalidRequest".to_string())?.join("\u{0}"),
                    str_array(entry, "envPassthrough")
                        .ok_or_else(|| "invalidRequest".to_string())?
                        .join("\u{0}"),
                    str_array(entry, "envKeys").ok_or_else(|| "invalidRequest".to_string())?.join("\u{0}"),
                    get("workingDirectory")?.to_string(),
                    get("url")?.to_string(),
                    str_array(entry, "headerKeys").ok_or_else(|| "invalidRequest".to_string())?.join("\u{0}"),
                    digest,
                ]
                .join("\u{1}");
                values.push(joined);
            }
            values.sort();
            let mut result = Map::new();
            result.insert(
                "values".to_string(),
                Value::Array(values.into_iter().map(Value::String).collect()),
            );
            Ok(Value::Object(result))
        }
        "codexServers" => {
            let servers = request
                .get("servers")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let own_keys = str_array(&request, "ownKeys").ok_or_else(|| "invalidRequest".to_string())?;
            let conflict_detail =
                field_str(&request, "nameConflictDetail").ok_or_else(|| "invalidRequest".to_string())?;
            let mut record = Map::new();
            let mut dropped: Vec<Value> = Vec::new();
            for server in servers {
                let config_name = field_str(server, "configName").ok_or_else(|| "invalidRequest".to_string())?;
                if server.get("isError") == Some(&Value::Bool(true)) {
                    let mut drop = Map::new();
                    drop.insert(
                        "name".to_string(),
                        Value::String(field_str(server, "dropName").ok_or_else(|| "invalidRequest".to_string())?.to_string()),
                    );
                    drop.insert(
                        "reason".to_string(),
                        Value::String(field_str(server, "dropReason").ok_or_else(|| "invalidRequest".to_string())?.to_string()),
                    );
                    drop.insert(
                        "detail".to_string(),
                        Value::String(field_str(server, "dropDetail").ok_or_else(|| "invalidRequest".to_string())?.to_string()),
                    );
                    dropped.push(Value::Object(drop));
                    continue;
                }
                let name = field_str(server, "computedName").ok_or_else(|| "invalidRequest".to_string())?;
                let base_name = field_str(server, "baseName").ok_or_else(|| "invalidRequest".to_string())?;
                let reserved_name =
                    field_bool(server, "reservedName").ok_or_else(|| "invalidRequest".to_string())?;
                let taken = record.contains_key(name)
                    || (name != base_name
                        && (own_keys.iter().any(|own| own == &name) || reserved_name));
                if taken {
                    let mut drop = Map::new();
                    drop.insert("name".to_string(), Value::String(config_name.to_string()));
                    drop.insert("reason".to_string(), Value::String("name_conflict".to_string()));
                    drop.insert("detail".to_string(), Value::String(conflict_detail.to_string()));
                    dropped.push(Value::Object(drop));
                    continue;
                }
                let transport = field_str(server, "transport").ok_or_else(|| "invalidRequest".to_string())?;
                let entry = if transport == "stdio" {
                    let mut item = Map::new();
                    item.insert(
                        "command".to_string(),
                        Value::String(field_str(server, "command").ok_or_else(|| "invalidRequest".to_string())?.to_string()),
                    );
                    item.insert(
                        "args".to_string(),
                        Value::Array(
                            str_array(server, "args")
                                .ok_or_else(|| "invalidRequest".to_string())?
                                .into_iter()
                                .map(|arg| Value::String(arg.to_string()))
                                .collect(),
                        ),
                    );
                    item.insert(
                        "env".to_string(),
                        server.get("launchEnv").cloned().ok_or_else(|| "invalidRequest".to_string())?,
                    );
                    let working_directory =
                        field_str(server, "workingDirectory").ok_or_else(|| "invalidRequest".to_string())?;
                    if !working_directory.is_empty() {
                        item.insert("cwd".to_string(), Value::String(working_directory.to_string()));
                    }
                    Value::Object(item)
                } else {
                    let mut item = Map::new();
                    item.insert(
                        "url".to_string(),
                        Value::String(field_str(server, "url").ok_or_else(|| "invalidRequest".to_string())?.to_string()),
                    );
                    item.insert(
                        "http_headers".to_string(),
                        server.get("handoffHeaders").cloned().ok_or_else(|| "invalidRequest".to_string())?,
                    );
                    Value::Object(item)
                };
                record.insert(name.to_string(), entry);
            }
            let mut result = Map::new();
            result.insert("servers".to_string(), Value::Object(record));
            result.insert("dropped".to_string(), Value::Array(dropped));
            Ok(Value::Object(result))
        }
        "appendRuntimes" => {
            let path = field_opt_str(&request, "path").ok_or_else(|| "invalidRequest".to_string())?;
            let env_path = field_str(&request, "envPath").ok_or_else(|| "invalidRequest".to_string())?;
            let delimiter = field_str(&request, "delimiter").ok_or_else(|| "invalidRequest".to_string())?;
            if delimiter.chars().count() != 1 {
                return Err("invalidRequest".to_string());
            }
            let bin_directories =
                str_array(&request, "binDirectories").ok_or_else(|| "invalidRequest".to_string())?;
            if bin_directories.is_empty() {
                let mut result = Map::new();
                result.insert("value".to_string(), path.map_or(Value::Null, Value::String));
                return Ok(Value::Object(result));
            }
            let base = path.as_deref().unwrap_or(env_path);
            let delim = delimiter.chars().next().unwrap_or(':');
            let mut entries: Vec<String> = base
                .split(delim)
                .filter(|entry| !entry.is_empty())
                .map(str::to_string)
                .collect();
            for directory in bin_directories {
                if !entries.iter().any(|entry| entry == directory) {
                    entries.push(directory.to_string());
                }
            }
            string_result(entries.join(delimiter))
        }
        "windowsPathEntries" => {
            let value = field_str(&request, "value").ok_or_else(|| "invalidRequest".to_string())?;
            let entries = windows_path_entries(value);
            let mut result = Map::new();
            result.insert(
                "entries".to_string(),
                Value::Array(entries.into_iter().map(Value::String).collect()),
            );
            Ok(Value::Object(result))
        }
        "windowsCommandNames" => {
            let command = field_str(&request, "command").ok_or_else(|| "invalidRequest".to_string())?;
            let pathext = field_opt_str(&request, "pathext").ok_or_else(|| "invalidRequest".to_string())?;
            let extensions = windows_extensions(pathext.as_deref());
            let names = if is_windows_runnable(command, &extensions) {
                vec![command.to_string()]
            } else {
                let mut out: Vec<String> = extensions.iter().map(|ext| format!("{command}{ext}")).collect();
                out.push(command.to_string());
                out
            };
            let mut result = Map::new();
            result.insert(
                "names".to_string(),
                Value::Array(names.into_iter().map(Value::String).collect()),
            );
            Ok(Value::Object(result))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_mcp_shapes_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_mcp_shapes_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
