use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn get_bool(request: &Value, key: &str) -> bool {
    request.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn get_str<'a>(request: &'a Value, key: &str) -> Option<&'a str> {
    request.get(key).and_then(Value::as_str)
}

const ACTIVE: [&str; 3] = ["queued", "starting", "running"];

struct Descriptor {
    created_at: String,
    is_mailbox: bool,
    has_active: bool,
}

fn descriptors(request: &Value, key: &str) -> Result<Vec<Descriptor>, String> {
    let items = request.get(key).and_then(Value::as_array).ok_or_else(invalid)?;
    items
        .iter()
        .map(|item| {
            Ok(Descriptor {
                created_at: item.get("createdAt").and_then(Value::as_str).unwrap_or("").to_string(),
                is_mailbox: item.get("isMailbox").and_then(Value::as_bool).unwrap_or(false),
                has_active: item.get("hasActive").and_then(Value::as_bool).unwrap_or(false),
            })
        })
        .collect()
}

fn mailbox_fallback_json(older: &[Value], recent: &[Value], active: &[Value], limit: i64) -> String {
    let descriptor = |value: &Value, key: &str| -> String {
        value.get(key).and_then(Value::as_str).unwrap_or("").to_string()
    };
    let flag = |value: &Value, key: &str| value.get(key).and_then(Value::as_bool) == Some(true);
    let queued: Vec<usize> = older
        .iter()
        .enumerate()
        .filter(|(_, message)| flag(message, "hasActive"))
        .map(|(index, _)| index)
        .collect();
    let mut oldest: Option<String> = None;
    for message in recent.iter().chain(active.iter()).chain(queued.iter().filter_map(|index| older.get(*index))) {
        let created = descriptor(message, "createdAt");
        if oldest.is_none() || created.as_str() < oldest.as_deref().unwrap_or("") {
            oldest = Some(created);
        }
    }
    let Some(from) = oldest else {
        return serde_json::json!({ "dropOlder": true, "keptIndexes": [] }).to_string();
    };
    let completed_left_start = recent
        .iter()
        .chain(active.iter())
        .filter(|message| flag(message, "isMailbox") && !flag(message, "hasActive"))
        .count() as i64;
    let mut completed_left = limit - completed_left_start;
    let mut sent: Vec<usize> = older
        .iter()
        .enumerate()
        .filter(|(index, message)| {
            !queued.contains(index)
                && flag(message, "isMailbox")
                && descriptor(message, "createdAt").as_str() >= from.as_str()
        })
        .map(|(index, _)| index)
        .collect();
    sent.sort_by(|left, right| {
        descriptor(&older[*right], "createdAt").cmp(&descriptor(&older[*left], "createdAt"))
    });
    let mut kept: Vec<usize> = queued.clone();
    for index in sent {
        if completed_left <= 0 {
            break;
        }
        kept.push(index);
        completed_left -= 1;
    }
    kept.sort_unstable();
    serde_json::json!({ "dropOlder": false, "keptIndexes": kept }).to_string()
}

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn cr_op_evict_pick(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut index: i32 = -1;
    if let Some(candidates) = record.get("candidates").and_then(Value::as_array) {
        let flag_of = |item: &Value, key: &str| item.get(key) == Some(&Value::Bool(true));
        for (position, candidate) in candidates.iter().enumerate() {
            let eligible = flag_of(candidate, "currentSame")
                && !flag_of(candidate, "untrimmable")
                && !flag_of(candidate, "allActive")
                && !flag_of(candidate, "hasDeliveryWithoutTurn")
                && flag_of(candidate, "committed");
            if eligible {
                index = position as i32;
                break;
            }
        }
    }
    let mut out = Map::new();
    out.insert("index".to_string(), Value::from(index));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn cr_op_evict_idle_statuses(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut actions: Vec<Value> = Vec::new();
    if let Some(entries) = record.get("entries").and_then(Value::as_array) {
        let flag_of = |item: &Value, key: &str| item.get(key) == Some(&Value::Bool(true));
        for entry in entries {
            let action = if flag_of(entry, "recent") {
                "recent"
            } else if !flag_of(entry, "threadIdPresent")
                || flag_of(entry, "activeTurnPresent")
                || flag_of(entry, "hasActiveDelivery")
                || (flag_of(entry, "cachedPresent") && !flag_of(entry, "signatureMatches"))
            {
                "skip"
            } else {
                "evict"
            };
            actions.push(Value::String(action.to_string()));
        }
    }
    let mut out = Map::new();
    out.insert("actions".to_string(), Value::Array(actions));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn cr_op_ensure_snapshot_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let code = if flag("executionPresent") && !flag("executionAgentMatches") {
        "executionMismatch"
    } else if flag("executionPresent") {
        "execution"
    } else if flag("cachedMatches") {
        "cached"
    } else {
        "load"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn cr_op_forget_agent_plan(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let agent_id = record
        .get("agentId")
        .and_then(Value::as_str)
        .unwrap_or("");
    let mut execution_ids: Vec<Value> = Vec::new();
    if let Some(entries) = record.get("executionEntries").and_then(Value::as_array) {
        for entry in entries {
            if entry.get("snapshotAgentId").and_then(Value::as_str) == Some(agent_id) {
                execution_ids.push(Value::String(
                    entry
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                ));
            }
        }
    }
    let mut routine_ids: Vec<Value> = Vec::new();
    if let Some(sessions) = record.get("routineSessions").and_then(Value::as_array) {
        for session in sessions {
            if session.get("owner").and_then(Value::as_str) == Some(agent_id) {
                routine_ids.push(Value::String(
                    session
                        .get("externalThreadId")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string(),
                ));
            }
        }
    }
    let mut out = Map::new();
    out.insert("executionIds".to_string(), Value::Array(execution_ids));
    out.insert("routineIds".to_string(), Value::Array(routine_ids));
    out.insert(
        "threadId".to_string(),
        record
            .get("threadId")
            .and_then(Value::as_str)
            .map(|text| Value::String(text.to_string()))
            .unwrap_or(Value::Null),
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn cr_op_set_snapshot_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let code = if flag("forgottenThread") {
        "forgotten"
    } else if flag("currentActiveMatches") {
        "sameActiveTurn"
    } else {
        "proceed"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn cr_op_snapshot_choice(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let code = if flag("livePresent") {
        "live"
    } else if !flag("evictedPresent") {
        "none"
    } else if flag("retainedPresent") {
        "evictedRetained"
    } else {
        "evictedFresh"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn cr_op_trim_cache_guard(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let removed_size = record.get("removedSize").and_then(Value::as_f64).unwrap_or(0.0);
    let mut out = Map::new();
    out.insert(
        "hasRemoved".to_string(),
        Value::Bool(removed_size > 0.0),
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn flag(record: &Map<String, Value>, key: &str) -> bool {
    record.get(key).and_then(Value::as_bool) == Some(true)
}

fn text_of<'a>(record: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    record.get(key).and_then(Value::as_str)
}

fn snapshot_candidates(input: &Map<String, Value>) -> Result<Vec<Map<String, Value>>, String> {
    let candidates = input
        .get("candidates")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut out: Vec<Map<String, Value>> = Vec::new();
    for candidate in candidates {
        out.push(candidate.as_object().cloned().ok_or_else(invalid)?);
    }
    Ok(out)
}

fn snapshot_select(input: &Map<String, Value>) -> Result<Value, String> {
    let candidates = snapshot_candidates(input)?;
    let agent_id = text_of(input, "agentId").unwrap_or("");
    let matches_agent = |record: &Map<String, Value>| text_of(record, "agentId") == Some(agent_id);
    let has_turn = |record: &Map<String, Value>| {
        matches!(record.get("activeTurnId"), Some(Value::String(text)) if !text.is_empty())
    };
    match input.get("mode").and_then(Value::as_str) {
        Some("working") => {
            for (index, record) in candidates.iter().enumerate() {
                if matches_agent(record)
                    && has_turn(record)
                    && !flag(record, "isTaskThread")
                    && !flag(record, "hasChannel")
                {
                    return Ok(Value::from(index));
                }
            }
            Ok(Value::Null)
        }
        Some("anyWorking") => {
            for (index, record) in candidates.iter().enumerate() {
                if matches_agent(record) && has_turn(record) {
                    return Ok(Value::from(index));
                }
            }
            Ok(Value::Null)
        }
        Some("taskList") => {
            let out: Vec<Value> = candidates
                .iter()
                .filter(|record| matches_agent(record) && has_turn(record) && flag(record, "isTaskThread"))
                .cloned()
                .map(Value::Object)
                .collect();
            Ok(Value::Array(out))
        }
        Some("channelList") => {
            let out: Vec<Value> = candidates
                .iter()
                .filter(|record| matches_agent(record) && has_turn(record) && flag(record, "hasChannel"))
                .cloned()
                .map(Value::Object)
                .collect();
            Ok(Value::Array(out))
        }
        Some("withTurn") => {
            let turn_id = text_of(input, "turnId").unwrap_or("");
            for (index, record) in candidates.iter().enumerate() {
                if matches_agent(record) && text_of(record, "activeTurnId") == Some(turn_id) {
                    return Ok(Value::from(index));
                }
            }
            Ok(Value::Null)
        }
        _ => Err(invalid()),
    }
}

fn emit_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    let action = if !flag(input, "hasThread") {
        "none"
    } else if flag(input, "unchanged") && !flag(input, "turnEnd") {
        "retain"
    } else if flag(input, "hasCached")
        && flag(input, "replacedPresent")
        && input.get("changedCount").and_then(Value::as_i64).unwrap_or(0) == 1
        && flag(input, "changedOnlyReplaced")
        && flag(input, "cachedHasReplaced")
        && input.get("removedCount").and_then(Value::as_i64).unwrap_or(0) == 0
        && flag(input, "cachedActiveSame")
    {
        "streaming"
    } else if !flag(input, "hasCached")
        || input.get("changedCount").and_then(Value::as_i64).unwrap_or(0) > 0
        || input.get("removedCount").and_then(Value::as_i64).unwrap_or(0) > 0
        || !flag(input, "cachedActiveSame")
        || flag(input, "turnEnd")
    {
        "persist"
    } else {
        "countUnstored"
    };
    out.insert("action".to_string(), Value::String(action.to_string()));
    Ok(Value::Object(out))
}

fn changed_diff(input: &Map<String, Value>) -> Result<Value, String> {
    let mode = text_of(input, "mode").unwrap_or("");
    let mut out = Map::new();
    if mode == "removed" {
        let cached_ids = input
            .get("cachedIds")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let current_ids: Vec<String> = input
            .get("currentIds")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default();
        let omitted: Vec<String> = input
            .get("omittedIds")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default();
        let removed: Vec<Value> = cached_ids
            .iter()
            .filter_map(Value::as_str)
            .filter(|id| !current_ids.iter().any(|current| current == id) && !omitted.iter().any(|seen| seen == id))
            .map(|id| Value::String(id.to_string()))
            .collect();
        out.insert("removedIds".to_string(), Value::Array(removed));
        return Ok(Value::Object(out));
    }
    let signatures = input
        .get("cachedSignatures")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let messages = input
        .get("messages")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let untracked_changed: Vec<String> = input
        .get("untrackedChangedIds")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    let mut changed_ids: Vec<Value> = Vec::new();
    for message in &messages {
        let Some(record) = message.as_object() else {
            continue;
        };
        let Some(id) = record.get("id").and_then(Value::as_str) else {
            continue;
        };
        let changed = match signatures.get(id) {
            Some(cached) => cached != record.get("signature").unwrap_or(&Value::Null),
            None => untracked_changed.iter().any(|seen| seen == id),
        };
        if changed {
            changed_ids.push(Value::String(id.to_string()));
        }
    }
    out.insert("changedIds".to_string(), Value::Array(changed_ids));
    Ok(Value::Object(out))
}

fn published_window(input: &Map<String, Value>) -> Result<Value, String> {
    let outside: Vec<String> = input
        .get("outsideIds")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    let messages = input
        .get("messages")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut kept_ids: Vec<Value> = Vec::new();
    for message in &messages {
        let Some(record) = message.as_object() else {
            continue;
        };
        let Some(id) = record.get("id").and_then(Value::as_str) else {
            continue;
        };
        let is_outside = outside.iter().any(|seen| seen == id);
        let is_active = flag(record, "isActive");
        if !is_outside || is_active {
            kept_ids.push(Value::String(id.to_string()));
        }
    }
    let mut out = Map::new();
    out.insert("keptIds".to_string(), Value::Array(kept_ids));
    Ok(Value::Object(out))
}

fn window_source_use(input: &Map<String, Value>) -> Result<Value, String> {
    let use_cached = flag(input, "hasCached")
        && flag(input, "threadMatches")
        && !flag(input, "anyOmitted");
    Ok(Value::Bool(use_cached))
}

fn public_thread(input: &Map<String, Value>) -> Result<Value, String> {
    if let Some(mapped) = text_of(input, "mappedId")
        && !mapped.is_empty() {
            return Ok(Value::String(mapped.to_string()));
        }
    let fallback = text_of(input, "fallback").unwrap_or("");
    if flag(input, "hasExecution") {
        return Ok(Value::String(fallback.to_string()));
    }
    match text_of(input, "storeThreadId") {
        Some(thread_id) => Ok(Value::String(thread_id.to_string())),
        None => Ok(Value::String(fallback.to_string())),
    }
}

fn retain_choice(input: &Map<String, Value>) -> Result<Value, String> {
    let use_execution = text_of(input, "threadId").is_some() && flag(input, "hasExecution");
    Ok(Value::String(if use_execution { "execution" } else { "keep" }.to_string()))
}

fn history_scope(input: &Map<String, Value>) -> Result<Value, String> {
    let present = flag(input, "agentIdPresent") && flag(input, "threadIdPresent") && flag(input, "clientMatches");
    let mut out = Map::new();
    out.insert("present".to_string(), Value::Bool(present));
    if present {
        out.insert(
            "agentId".to_string(),
            Value::String(text_of(input, "agentId").unwrap_or("").to_string()),
        );
        out.insert(
            "threadId".to_string(),
            Value::String(text_of(input, "threadId").unwrap_or("").to_string()),
        );
    }
    Ok(Value::Object(out))
}

fn publish_choice(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    if flag(input, "hasThread") && flag(input, "forgottenThread") {
        out.insert("action".to_string(), Value::String("skip".to_string()));
        return Ok(Value::Object(out));
    }
    out.insert("action".to_string(), Value::String("publish".to_string()));
    out.insert(
        "recomputeSignature".to_string(),
        Value::Bool(flag(input, "dropDeletedChanged") || !flag(input, "signatureProvided")),
    );
    Ok(Value::Object(out))
}

fn has_published(input: &Map<String, Value>) -> Result<Value, String> {
    Ok(Value::Bool(flag(input, "hasSignature")))
}

fn register_guard(input: &Map<String, Value>) -> Result<Value, String> {
    let proceed = !flag(input, "forgotten") && !flag(input, "ownsThread");
    Ok(Value::Bool(proceed))
}

fn cached_snapshot_choice(input: &Map<String, Value>) -> Result<Value, String> {
    let kind = if flag(input, "agentMatches") {
        "cached"
    } else if flag(input, "hasThread") && flag(input, "executionMatches") {
        "execution"
    } else {
        "none"
    };
    Ok(Value::String(kind.to_string()))
}

fn loaded_snapshot_present(input: &Map<String, Value>) -> Result<Value, String> {
    Ok(Value::Bool(flag(input, "present")))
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

fn sha256(data: &[u8]) -> [u8; 32] {
    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let bit_length = (data.len() as u64).wrapping_mul(8);
    let mut padded: Vec<u8> = Vec::with_capacity(data.len() + 72);
    padded.extend_from_slice(data);
    padded.push(0x80);
    while padded.len() % 64 != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_length.to_be_bytes());
    for chunk in padded.as_chunks::<64>().0 {
        let mut words: [u32; 64] = [0; 64];
        for index in 0..16 {
            words[index] = u32::from_be_bytes([
                chunk[index * 4],
                chunk[index * 4 + 1],
                chunk[index * 4 + 2],
                chunk[index * 4 + 3],
            ]);
        }
        for index in 16..64 {
            let s0 = words[index - 15].rotate_right(7) ^ words[index - 15].rotate_right(18) ^ (words[index - 15] >> 3);
            let s1 = words[index - 2].rotate_right(17) ^ words[index - 2].rotate_right(19) ^ (words[index - 2] >> 10);
            words[index] = words[index - 16]
                .wrapping_add(s0)
                .wrapping_add(words[index - 7])
                .wrapping_add(s1);
        }
        let (mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h) =
            (state[0], state[1], state[2], state[3], state[4], state[5], state[6], state[7]);
        for index in 0..64 {
            let sum1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let choice = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(sum1)
                .wrapping_add(choice)
                .wrapping_add(SHA256_K[index])
                .wrapping_add(words[index]);
            let sum0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let majority = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = sum0.wrapping_add(majority);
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
    let mut digest = [0u8; 32];
    for (index, word) in state.iter().enumerate() {
        digest[index * 4..index * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    digest
}

fn hex_of(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn base64_of(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut output = String::new();
    for chunk in bytes.chunks(3) {
        let first = chunk[0] as u32;
        let second = *chunk.get(1).unwrap_or(&0) as u32;
        let third = *chunk.get(2).unwrap_or(&0) as u32;
        let combined = (first << 16) | (second << 8) | third;
        output.push(ALPHABET[((combined >> 18) & 63) as usize] as char);
        output.push(ALPHABET[((combined >> 12) & 63) as usize] as char);
        output.push(if chunk.len() > 1 { ALPHABET[((combined >> 6) & 63) as usize] as char } else { '=' });
        output.push(if chunk.len() > 2 { ALPHABET[(combined & 63) as usize] as char } else { '=' });
    }
    output
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn msg_json(message: &Value) -> String {
    serde_json::to_string(message).unwrap_or_default()
}

fn msg_hash(message: &Value) -> String {
    hex_of(&sha256(msg_json(message).as_bytes()))
}

fn msg_bytes(message: &Value) -> i64 {
    msg_json(message).len() as i64 + 1
}

fn without_queue_positions(message: &Value) -> Value {
    let Some(record) = message.as_object() else {
        return message.clone();
    };
    let has =(|key: &str| record.contains_key(key) && !record.get(key).map_or(true, Value::is_null));
    let has_delivery = has("delivery");
    let has_exchange = has("exchange");
    if !has_delivery && !has_exchange {
        return message.clone();
    }
    let mut out = record.clone();
    if has_delivery {
        if let Some(delivery) = out.get("delivery").and_then(Value::as_object).cloned() {
            let mut next = delivery;
            next.insert("position".to_string(), Value::Null);
            out.insert("delivery".to_string(), Value::Object(next));
        }
    }
    if has_exchange {
        if let Some(exchange) = out.get("exchange").and_then(Value::as_object).cloned() {
            let mut next = exchange.clone();
            if let Some(Value::Array(items)) = exchange.get("deliveries").cloned() {
                let cleared: Vec<Value> = items
                    .iter()
                    .map(|item| match item.as_object() {
                        Some(rec) => {
                            let mut entry = rec.clone();
                            entry.insert("position".to_string(), Value::Null);
                            Value::Object(entry)
                        }
                        None => item.clone(),
                    })
                    .collect();
                next.insert("deliveries".to_string(), Value::Array(cleared));
            }
            out.insert("exchange".to_string(), Value::Object(next));
        }
    }
    Value::Object(out)
}

fn msg_signature(message: &Value) -> String {
    hex_of(&sha256(msg_json(&without_queue_positions(message)).as_bytes()))
}

fn snapshot_bytes(snapshot: &Value, messages: &[Value]) -> i64 {
    let mut base = snapshot.as_object().cloned().unwrap_or_default();
    base.insert("messages".to_string(), Value::Array(vec![]));
    let mut total = serde_json::to_string(&Value::Object(base))
        .map(|text| text.len() as i64)
        .unwrap_or(0);
    for message in messages {
        total += msg_bytes(message);
    }
    if !messages.is_empty() {
        total -= 1;
    }
    total
}

fn content_signature(snapshot: &Value, messages: &[Value]) -> String {
    let header = Value::Array(vec![
        snapshot.get("agentId").cloned().unwrap_or(Value::Null),
        snapshot.get("threadId").cloned().unwrap_or(Value::Null),
        snapshot.get("activeTurnId").cloned().unwrap_or(Value::Null),
        Value::from(messages.len() as u64),
    ])
    .to_string();
    let mut data = header.into_bytes();
    for message in messages {
        data.extend_from_slice(msg_hash(message).as_bytes());
    }
    base64_of(&sha256(&data))
}

#[derive(Clone)]
struct MailboxDescriptor {
    created_at: String,
    is_mailbox: bool,
    has_active: bool,
}

fn mailbox_descriptor(message: &Value) -> MailboxDescriptor {
    let record = message.as_object();
    let get = |key: &str| record.and_then(|entry| entry.get(key));
    let is_mailbox = record.is_some_and(|entry| entry.contains_key("delivery") || entry.contains_key("exchange"));
    let delivery_status = get("delivery")
        .and_then(Value::as_object)
        .and_then(|entry| entry.get("status"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let has_active = match &delivery_status {
        Some(status) => ACTIVE.contains(&status.as_str()),
        None => {
            let direction = get("exchange")
                .and_then(Value::as_object)
                .and_then(|entry| entry.get("direction"))
                .and_then(Value::as_str);
            let statuses: Vec<&str> = get("exchange")
                .and_then(Value::as_object)
                .and_then(|entry| entry.get("deliveries"))
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(|item| {
                            item.as_object()
                                .and_then(|entry| entry.get("status"))
                                .and_then(Value::as_str)
                        })
                        .collect()
                })
                .unwrap_or_default();
            direction == Some("outgoing") && statuses.iter().any(|status| ACTIVE.contains(status))
        }
    };
    MailboxDescriptor {
        created_at: get("createdAt").and_then(Value::as_str).unwrap_or("").to_string(),
        is_mailbox,
        has_active,
    }
}

fn mailbox_kept_indices(
    older: &[MailboxDescriptor],
    recent: &[MailboxDescriptor],
    active: &[MailboxDescriptor],
    limit: i64,
) -> (Vec<usize>, bool) {
    if older.is_empty() {
        return (vec![], false);
    }
    let queued: Vec<usize> = older
        .iter()
        .enumerate()
        .filter(|(_, entry)| entry.has_active)
        .map(|(index, _)| index)
        .collect();
    let mut oldest: Option<&str> = None;
    for entry in recent.iter().chain(active.iter()).chain(queued.iter().map(|index| &older[*index])) {
        if oldest.is_none_or(|current| entry.created_at.as_str() < current) {
            oldest = Some(entry.created_at.as_str());
        }
    }
    let Some(from) = oldest else {
        return (vec![], true);
    };
    let used = recent
        .iter()
        .chain(active.iter())
        .filter(|entry| entry.is_mailbox && !entry.has_active)
        .count() as i64;
    let mut left = limit - used;
    let mut sent: Vec<usize> = older
        .iter()
        .enumerate()
        .filter(|(index, entry)| !queued.contains(index) && entry.is_mailbox && entry.created_at.as_str() >= from)
        .map(|(index, _)| index)
        .collect();
    sent.sort_by(|a, b| older[*b].created_at.cmp(&older[*a].created_at));
    let mut kept: Vec<usize> = queued;
    for index in sent {
        if left <= 0 {
            break;
        }
        kept.push(index);
        left -= 1;
    }
    kept.sort_unstable();
    (kept, false)
}

fn with_mailbox_indices(
    completed: &[Value],
    recent_len: usize,
    active: &[Value],
    limit: i64,
) -> Vec<usize> {
    let split = completed.len() - recent_len;
    if split == 0 {
        return (0..completed.len()).collect();
    }
    let older: Vec<MailboxDescriptor> = completed[..split].iter().map(mailbox_descriptor).collect();
    let recent: Vec<MailboxDescriptor> = completed[split..].iter().map(mailbox_descriptor).collect();
    let active_desc: Vec<MailboxDescriptor> = active.iter().map(mailbox_descriptor).collect();
    let (kept, drop_older) = mailbox_kept_indices(&older, &recent, &active_desc, limit);
    if drop_older {
        return (split..completed.len()).collect();
    }
    let mut out = kept;
    out.extend(split..completed.len());
    out
}

fn oldest_to_remove_indices(
    completed: &[Value],
    active: &[Value],
    excess: i64,
    limit: i64,
) -> Vec<usize> {
    let mut removed: Vec<usize> = Vec::new();
    for count in 1..=completed.len() {
        let kept = with_mailbox_indices(completed, completed.len() - count, active, limit);
        removed = (0..count).filter(|index| !kept.contains(index)).collect();
        let total: i64 = removed.iter().map(|index| msg_bytes(&completed[*index])).sum();
        if total >= excess {
            break;
        }
    }
    removed
}

fn bounded_snapshot_all(request: &Value) -> Result<Value, String> {
    let snapshot = request
        .get("snapshot")
        .cloned()
        .ok_or_else(|| "invalidRequest".to_string())?;
    let messages: Vec<Value> = snapshot
        .get("messages")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let message_limit = request
        .get("messageLimit")
        .and_then(Value::as_i64)
        .unwrap_or(0)
        .max(0) as usize;
    let cache_limit = request.get("cacheBytesLimit").and_then(Value::as_i64).unwrap_or(0);
    let mailbox_limit = request.get("mailboxLimit").and_then(Value::as_i64).unwrap_or(0);
    let outside: Vec<String> = request
        .get("outsideWindowIds")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    let active_turn = snapshot
        .get("activeTurnId")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(str::to_string);
    let field_text = |message: &Value, key: &str| {
        message.get(key).and_then(Value::as_str).unwrap_or("").to_string()
    };
    let is_active: Vec<bool> = messages
        .iter()
        .map(|message| {
            active_turn.as_ref().is_some_and(|turn| {
                field_text(message, "turnId") == *turn || field_text(message, "status") == "streaming"
            })
        })
        .collect();
    let active_idx: Vec<usize> = (0..messages.len()).filter(|index| is_active[*index]).collect();
    let all_completed_idx: Vec<usize> = (0..messages.len()).filter(|index| !is_active[*index]).collect();
    let inside_idx: Vec<usize> = if outside.is_empty() {
        all_completed_idx.clone()
    } else {
        all_completed_idx
            .iter()
            .copied()
            .filter(|index| !outside.contains(&field_text(&messages[*index], "id")))
            .collect()
    };
    let identity_with_all = outside.is_empty() || inside_idx.len() < message_limit;
    let candidates_idx: Vec<usize> = if inside_idx.len() >= message_limit {
        inside_idx.clone()
    } else {
        all_completed_idx.clone()
    };
    let recent_idx: Vec<usize> = candidates_idx
        .iter()
        .skip(candidates_idx.len().saturating_sub(message_limit))
        .copied()
        .collect();
    let completed_input_idx: Vec<usize> = if identity_with_all {
        all_completed_idx.clone()
    } else {
        let recent_set: std::collections::HashSet<usize> = recent_idx.iter().copied().collect();
        let mut combined: Vec<usize> = all_completed_idx
            .iter()
            .copied()
            .filter(|index| !recent_set.contains(index))
            .collect();
        combined.extend(recent_idx.iter().copied());
        combined
    };
    let completed_values: Vec<Value> = completed_input_idx.iter().map(|index| messages[*index].clone()).collect();
    let active_values: Vec<Value> = active_idx.iter().map(|index| messages[*index].clone()).collect();
    let kept_positions = with_mailbox_indices(&completed_values, recent_idx.len(), &active_values, mailbox_limit);
    let mut completed_idx: Vec<usize> = kept_positions.iter().map(|pos| completed_input_idx[*pos]).collect();
    let mut completed_msgs: Vec<Value> = completed_idx.iter().map(|index| messages[*index].clone()).collect();
    let mut completed_bytes = snapshot_bytes(&snapshot, &completed_msgs);
    if completed_bytes > cache_limit {
        let removed_positions =
            oldest_to_remove_indices(&completed_msgs, &active_values, completed_bytes - cache_limit, mailbox_limit);
        let removed_set: std::collections::HashSet<usize> = removed_positions.iter().copied().collect();
        let kept: Vec<usize> = completed_idx
            .iter()
            .enumerate()
            .filter(|(pos, _)| !removed_set.contains(pos))
            .map(|(_, index)| *index)
            .collect();
        completed_idx = kept;
        completed_msgs = completed_idx.iter().map(|index| messages[*index].clone()).collect();
        completed_bytes = snapshot_bytes(&snapshot, &completed_msgs);
    }
    let retained_all = completed_idx.len() == all_completed_idx.len()
        && completed_idx.len() + active_idx.len() == messages.len();
    let retained_set: std::collections::HashSet<usize> =
        completed_idx.iter().chain(active_idx.iter()).copied().collect();
    let bounded_messages: Vec<Value> = if retained_all {
        messages.clone()
    } else {
        messages
            .iter()
            .enumerate()
            .filter(|(index, _)| retained_set.contains(index))
            .map(|(_, message)| message.clone())
            .collect()
    };
    let bounded_snapshot = if retained_all {
        snapshot.clone()
    } else {
        let mut bounded = snapshot.as_object().cloned().unwrap_or_default();
        bounded.insert("messages".to_string(), Value::Array(bounded_messages.clone()));
        Value::Object(bounded)
    };
    let signature_final = match request.get("signature").and_then(Value::as_str) {
        Some(text) if retained_all => text.to_string(),
        _ => content_signature(&bounded_snapshot, &bounded_messages),
    };
    let text_size: u64 = bounded_messages.len() as u64
        + bounded_messages
            .iter()
            .map(|message| field_text(message, "text").encode_utf16().count() as u64)
            .sum::<u64>();
    let message_signatures: Vec<Value> = bounded_messages
        .iter()
        .map(|message| {
            Value::Array(vec![
                message.get("id").cloned().unwrap_or(Value::Null),
                Value::String(msg_signature(message)),
            ])
        })
        .collect();
    let omitted_ids: Vec<Value> = messages
        .iter()
        .enumerate()
        .filter(|(index, _)| !retained_set.contains(index))
        .map(|(_, message)| message.get("id").cloned().unwrap_or(Value::Null))
        .collect();
    let recent_set: std::collections::HashSet<usize> = recent_idx.iter().copied().collect();
    let outside_ids: Vec<Value> = completed_idx
        .iter()
        .filter(|index| !recent_set.contains(index))
        .map(|index| messages[*index].get("id").cloned().unwrap_or(Value::Null))
        .collect();
    let mut result = Map::new();
    result.insert("snapshot".to_string(), bounded_snapshot);
    result.insert("bytes".to_string(), Value::from(completed_bytes));
    result.insert("signature".to_string(), Value::String(signature_final));
    result.insert("textSize".to_string(), Value::from(text_size));
    result.insert("messageSignatures".to_string(), Value::Array(message_signatures));
    result.insert("omittedIds".to_string(), Value::Array(omitted_ids));
    result.insert("outsideWindowIds".to_string(), Value::Array(outside_ids));
    string_result(Value::Object(result).to_string())
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "trimCacheGuard" => cr_op_trim_cache_guard(&request),
        "snapshotChoice" => cr_op_snapshot_choice(&request),
        "setSnapshotDecision" => cr_op_set_snapshot_decision(&request),
        "forgetAgentPlan" => cr_op_forget_agent_plan(&request),
        "ensureSnapshotDecision" => cr_op_ensure_snapshot_decision(&request),
        "evictIdleStatuses" => cr_op_evict_idle_statuses(&request),
        "evictPick" => cr_op_evict_pick(&request),
        "isMailboxMessage" => bool_result(get_bool(&request, "hasDelivery") || get_bool(&request, "hasExchange")),
        "hasActiveDelivery" => {
            if let Some(status) = get_str(&request, "deliveryStatus") {
                return bool_result(ACTIVE.contains(&status));
            }
            let statuses = request.get("statuses").and_then(Value::as_array).ok_or_else(invalid)?;
            bool_result(
                get_str(&request, "direction") == Some("outgoing")
                    && statuses
                        .iter()
                        .any(|status| status.as_str().is_some_and(|entry| ACTIVE.contains(&entry))),
            )
        }
        "isActiveMessage" => {
            let active_turn = get_str(&request, "activeTurnId");
            bool_result(
                active_turn.is_some()
                    && (get_str(&request, "turnId") == active_turn
                        || get_str(&request, "status") == Some("streaming")),
            )
        }
        "textSize" => {
            let count = request.get("count").and_then(Value::as_u64).ok_or_else(invalid)?;
            let lengths = request.get("textLengths").and_then(Value::as_array).ok_or_else(invalid)?;
            let total: u64 = lengths.iter().filter_map(Value::as_u64).sum();
            let mut result = Map::new();
            result.insert("value".to_string(), Value::from(count + total));
            Ok(Value::Object(result))
        }
        "mailboxKept" => {
            let older = descriptors(&request, "older")?;
            let recent = descriptors(&request, "recent")?;
            let active = descriptors(&request, "active")?;
            let limit = request.get("limit").and_then(Value::as_i64).ok_or_else(invalid)?;
            if older.is_empty() {
                let mut result = Map::new();
                result.insert("kept".to_string(), Value::Array(vec![]));
                result.insert("dropOlder".to_string(), Value::Bool(false));
                return Ok(Value::Object(result));
            }
            let queued: Vec<usize> = older
                .iter()
                .enumerate()
                .filter(|(_, entry)| entry.has_active)
                .map(|(index, _)| index)
                .collect();
            let mut oldest: Option<&str> = None;
            for entry in recent.iter().chain(active.iter()).chain(queued.iter().map(|index| &older[*index])) {
                if oldest.is_none_or(|current| entry.created_at.as_str() < current) {
                    oldest = Some(entry.created_at.as_str());
                }
            }
            let Some(from) = oldest else {
                let mut result = Map::new();
                result.insert("kept".to_string(), Value::Array(vec![]));
                result.insert("dropOlder".to_string(), Value::Bool(true));
                return Ok(Value::Object(result));
            };
            let used = recent
                .iter()
                .chain(active.iter())
                .filter(|entry| entry.is_mailbox && !entry.has_active)
                .count() as i64;
            let mut left = limit - used;
            let mut sent: Vec<usize> = older
                .iter()
                .enumerate()
                .filter(|(index, entry)| {
                    !queued.contains(index) && entry.is_mailbox && entry.created_at.as_str() >= from
                })
                .map(|(index, _)| index)
                .collect();
            sent.sort_by(|a, b| older[*b].created_at.cmp(&older[*a].created_at));
            let mut kept: Vec<usize> = queued;
            for index in sent {
                if left <= 0 {
                    break;
                }
                kept.push(index);
                left -= 1;
            }
            kept.sort_unstable();
            let mut result = Map::new();
            result.insert(
                "kept".to_string(),
                Value::Array(kept.iter().map(|index| Value::from(*index as u64)).collect()),
            );
            result.insert("dropOlder".to_string(), Value::Bool(false));
            Ok(Value::Object(result))
        }
        "messageBytes" => {
            let json = get_str(&request, "json").ok_or_else(invalid)?;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::from(json.len() as u64 + 1));
            Ok(Value::Object(result))
        }
        "snapshotBytes" => {
            let base_json = get_str(&request, "baseJson").ok_or_else(invalid)?;
            let message_jsons = request.get("messageJsons").and_then(Value::as_array).ok_or_else(invalid)?;
            let mut total = base_json.len() as i64;
            for entry in message_jsons {
                total += entry.as_str().map(|text| text.len() as i64 + 1).unwrap_or(0);
            }
            if !message_jsons.is_empty() {
                total -= 1;
            }
            let mut result = Map::new();
            result.insert("value".to_string(), Value::from(total));
            Ok(Value::Object(result))
        }
        "mailboxFallback" => {
            let older = request.get("older").and_then(Value::as_array).cloned().ok_or_else(invalid)?;
            let recent = request.get("recent").and_then(Value::as_array).cloned().unwrap_or_default();
            let active = request.get("active").and_then(Value::as_array).cloned().unwrap_or_default();
            let limit = request.get("limit").and_then(Value::as_i64).ok_or_else(invalid)?;
            string_result(mailbox_fallback_json(&older, &recent, &active, limit))
        }
        "conversationEmitPlanAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(emit_plan(input)?)
        }
        "conversationChangedDiffAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(changed_diff(input)?)
        }
        "conversationPublishChoiceAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(publish_choice(input)?)
        }
        "conversationRetainChoiceAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(retain_choice(input)?)
        }
"conversationRegisterGuardAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(register_guard(input)?)
        }
"conversationCachedChoiceAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(cached_snapshot_choice(input)?)
        }
"conversationLoadedAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(loaded_snapshot_present(input)?)
        }
        "conversationHasPublishedAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(has_published(input)?)
        }
        "conversationHistoryScopeAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(history_scope(input)?)
        }
        "conversationWindowSourceAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(window_source_use(input)?)
        }
        "conversationPublicThreadAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(public_thread(input)?)
        }
        "conversationPublishedWindowAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(published_window(input)?)
        }
        "snapshotSelectAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(snapshot_select(input)?)
        }
        "withMailboxIndices" => {
            let completed = request.get("completed").and_then(Value::as_array).ok_or_else(invalid)?;
            let recent_len = request.get("recentLen").and_then(Value::as_u64).ok_or_else(invalid)? as usize;
            let active = request.get("active").and_then(Value::as_array).cloned().unwrap_or_default();
            let limit = request.get("limit").and_then(Value::as_i64).ok_or_else(invalid)?;
            let kept = with_mailbox_indices(completed, recent_len, &active, limit);
            let mut result = Map::new();
            result.insert(
                "value".to_string(),
                Value::Array(kept.iter().map(|index| Value::from(*index as i64)).collect()),
            );
            Ok(Value::Object(result))
        }
        "mailboxKeptAll" => {
            let older = request.get("older").and_then(Value::as_array).cloned().ok_or_else(invalid)?;
            let recent = request.get("recent").and_then(Value::as_array).cloned().unwrap_or_default();
            let active = request.get("active").and_then(Value::as_array).cloned().unwrap_or_default();
            let limit = request.get("limit").and_then(Value::as_i64).ok_or_else(invalid)?;
            let parsed: Value = serde_json::from_str(&mailbox_fallback_json(&older, &recent, &active, limit))
                .map_err(|_| "invalidRequest".to_string())?;
            let record = parsed.as_object().ok_or_else(|| "invalidRequest".to_string())?.clone();
            let drop_older = record.get("dropOlder").and_then(Value::as_bool).unwrap_or(false);
            let kept_indexes = record
                .get("keptIndexes")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let mut out = Map::new();
            out.insert("dropOlder".to_string(), Value::Bool(drop_older));
            out.insert("keptIndexes".to_string(), Value::Array(kept_indexes));
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Object(out));
            Ok(Value::Object(result))
        }
        "oldestMessagesToRemove" => {
            let ids = request.get("messageIds").and_then(Value::as_array).ok_or_else(invalid)?;
            let bytes_list = request.get("bytesList").and_then(Value::as_array).ok_or_else(invalid)?;
            let kept_by_count = request.get("keptByCount").and_then(Value::as_array).ok_or_else(invalid)?;
            let excess = request.get("excessBytes").and_then(Value::as_f64).ok_or_else(invalid)?;
            let mut removed: Vec<Value> = Vec::new();
            for count in 1..=ids.len() {
                let kept_ids: Vec<String> = kept_by_count
                    .get(count - 1)
                    .and_then(Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(|entry| entry.as_str().map(|text| text.to_string()))
                            .collect()
                    })
                    .unwrap_or_default();
                removed = ids[..count]
                    .iter()
                    .filter(|id| !kept_ids.iter().any(|known| Some(known.as_str()) == id.as_str()))
                    .cloned()
                    .collect();
                let mut total: i64 = 0;
                for (position, id) in ids.iter().enumerate().take(count) {
                    if removed.iter().any(|known| known == id) {
                        total += bytes_list.get(position).and_then(Value::as_i64).unwrap_or(0);
                    }
                }
                if total as f64 >= excess {
                    break;
                }
            }
            string_result(Value::Array(removed).to_string())
        }
        "boundedSnapshotAll" => bounded_snapshot_all(&request),
        "boundedSnapshot" => {
            let snapshot = request.get("snapshot").and_then(Value::as_object).cloned().ok_or_else(invalid)?;
            let retained_all = request.get("retainedAll").and_then(Value::as_bool) == Some(true);
            let bounded_messages = request.get("boundedMessages").cloned().unwrap_or(Value::Array(Vec::new()));
            let mut bounded = snapshot.clone();
            if !retained_all {
                bounded.insert("messages".to_string(), bounded_messages);
            }
            let mut result = serde_json::Map::new();
            result.insert("snapshot".to_string(), Value::Object(bounded));
            result.insert("bytes".to_string(), request.get("bytes").cloned().unwrap_or(Value::Null));
            result.insert("signature".to_string(), request.get("signature").cloned().unwrap_or(Value::Null));
            result.insert("textSize".to_string(), request.get("textSize").cloned().unwrap_or(Value::Null));
            result.insert("messageSignatures".to_string(), request.get("messageSignatures").cloned().unwrap_or(Value::Null));
            result.insert("omittedIds".to_string(), request.get("omittedIds").cloned().unwrap_or(Value::Null));
            result.insert("outsideWindowIds".to_string(), request.get("outsideWindowIds").cloned().unwrap_or(Value::Null));
            string_result(Value::Object(result).to_string())
        }
        "pageSnapshot" => {
            let page = request.get("page").and_then(Value::as_object).cloned().ok_or_else(invalid)?;
            let mut result_map = serde_json::Map::new();
            for key in ["agentId", "threadId", "activeTurnId", "revision", "messages"] {
                result_map.insert(key.to_string(), page.get(key).cloned().unwrap_or(Value::Null));
            }
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(Value::Object(result_map).to_string()));
            Ok(Value::Object(result))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_conversation_runtime_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_conversation_runtime_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
