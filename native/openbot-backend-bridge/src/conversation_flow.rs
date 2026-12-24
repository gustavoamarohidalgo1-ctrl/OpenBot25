use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

const ACTIVE: [&str; 3] = ["queued", "starting", "running"];

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn object(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
}

fn text_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    input.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn flag(record: &Map<String, Value>, key: &str) -> bool {
    record.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn text_of<'a>(record: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    record.get(key).and_then(Value::as_str)
}

fn string_vec(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(|item| item.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

fn string_set(value: Option<&Value>) -> HashSet<String> {
    string_vec(value).into_iter().collect()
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
            let s0 = words[index - 15].rotate_right(7)
                ^ words[index - 15].rotate_right(18)
                ^ (words[index - 15] >> 3);
            let s1 = words[index - 2].rotate_right(17)
                ^ words[index - 2].rotate_right(19)
                ^ (words[index - 2] >> 10);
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
        output.push(if chunk.len() > 1 {
            ALPHABET[((combined >> 6) & 63) as usize] as char
        } else {
            '='
        });
        output.push(if chunk.len() > 2 {
            ALPHABET[(combined & 63) as usize] as char
        } else {
            '='
        });
    }
    output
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
    let has = |key: &str| record.contains_key(key) && !record.get(key).map_or(true, Value::is_null);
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

fn snapshot_signature(snapshot: &Value) -> String {
    let messages = snapshot
        .get("messages")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    content_signature(snapshot, &messages)
}

fn message_is_active(message: &Value, active_turn: Option<&str>) -> bool {
    let Some(active) = active_turn else {
        return false;
    };
    let turn = message.get("turnId").and_then(Value::as_str);
    let status = message.get("status").and_then(Value::as_str);
    turn == Some(active) || status == Some("streaming")
}

fn message_has_active_delivery(message: &Value) -> bool {
    let delivery_status = message
        .get("delivery")
        .and_then(Value::as_object)
        .and_then(|delivery| delivery.get("status"))
        .and_then(Value::as_str);
    if let Some(status) = delivery_status {
        return ACTIVE.contains(&status);
    }
    let exchange = message.get("exchange").and_then(Value::as_object);
    let direction = exchange
        .and_then(|entry| entry.get("direction"))
        .and_then(Value::as_str);
    let statuses = exchange
        .and_then(|entry| entry.get("deliveries"))
        .and_then(Value::as_array);
    direction == Some("outgoing")
        && statuses
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item.get("status").and_then(Value::as_str))
                    .any(|status| ACTIVE.contains(&status))
            })
            .unwrap_or(false)
}

fn message_text_size(messages: &[Value]) -> u64 {
    messages.len() as u64
        + messages
            .iter()
            .map(|message| {
                message
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .encode_utf16()
                    .count() as u64
            })
            .sum::<u64>()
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
    (kept, false)
}

fn with_mailbox_indices(completed: &[Value], recent_len: usize, active: &[Value], limit: i64) -> Vec<usize> {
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

fn oldest_to_remove_indices(completed: &[Value], active: &[Value], excess: i64, limit: i64) -> Vec<usize> {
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

fn bounded_snapshot_result(request: &Value) -> Result<Map<String, Value>, String> {
    let input = object(request)?;
    let snapshot = input.get("snapshot").cloned().ok_or_else(invalid)?;
    let messages: Vec<Value> = snapshot.get("messages").and_then(Value::as_array).cloned().unwrap_or_default();
    let message_limit = input.get("messageLimit").and_then(Value::as_i64).unwrap_or(0).max(0) as usize;
    let cache_limit = input.get("cacheBytesLimit").and_then(Value::as_i64).unwrap_or(0);
    let mailbox_limit = input.get("mailboxLimit").and_then(Value::as_i64).unwrap_or(0);
    let outside: Vec<String> = string_vec(input.get("outsideWindowIds"));
    let active_turn = snapshot
        .get("activeTurnId")
        .and_then(Value::as_str)
        .filter(|text| !text.is_empty())
        .map(str::to_string);
    let field_text = |message: &Value, key: &str| message.get(key).and_then(Value::as_str).unwrap_or("").to_string();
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
        let recent_set: HashSet<usize> = recent_idx.iter().copied().collect();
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
        let removed_set: HashSet<usize> = removed_positions.iter().copied().collect();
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
    let retained_set: HashSet<usize> = completed_idx.iter().chain(active_idx.iter()).copied().collect();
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
    let signature_final = match input.get("signature").and_then(Value::as_str) {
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
    let recent_set: HashSet<usize> = recent_idx.iter().copied().collect();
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
    Ok(result)
}

fn snapshot_candidates(input: &Map<String, Value>) -> Result<Vec<Map<String, Value>>, String> {
    let candidates = input.get("candidates").and_then(Value::as_array).ok_or_else(invalid)?;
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

fn emit_plan_action(input: &Map<String, Value>) -> &'static str {
    if !flag(input, "hasThread") {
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
    }
}

fn changed_diff_decision(input: &Map<String, Value>) -> Value {
    let Some(mode) = text_of(input, "mode") else {
        return Value::Null;
    };
    if mode == "removed" {
        let Some(cached_ids) = input.get("cachedIds").and_then(Value::as_array) else {
            return Value::Null;
        };
        let current_ids: HashSet<&str> = input
            .get("currentIds")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let omitted: HashSet<&str> = input
            .get("omittedIds")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let removed: Vec<Value> = cached_ids
            .iter()
            .filter_map(Value::as_str)
            .filter(|id| !current_ids.contains(id) && !omitted.contains(id))
            .map(|id| Value::String(id.to_string()))
            .collect();
        return json!({ "mode": "removed", "removedIds": removed });
    }
    if mode == "changed" {
        let Some(messages) = input.get("messages").and_then(Value::as_array) else {
            return Value::Null;
        };
        let signatures = input.get("cachedSignatures").and_then(Value::as_object);
        let untracked_changed: HashSet<&str> = input
            .get("untrackedChangedIds")
            .and_then(Value::as_array)
            .map(|items| items.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        let mut changed_ids: Vec<Value> = Vec::new();
        for message in messages {
            let Some(record) = message.as_object() else {
                continue;
            };
            let Some(id) = text_of(record, "id") else {
                continue;
            };
            let changed = match signatures.and_then(|map| map.get(id)) {
                Some(cached) => cached != record.get("signature").unwrap_or(&Value::Null),
                None => untracked_changed.contains(id),
            };
            if changed {
                changed_ids.push(Value::String(id.to_string()));
            }
        }
        return json!({ "mode": "changed", "changedIds": changed_ids });
    }
    Value::Null
}

fn retain_choice_decision(input: &Map<String, Value>) -> String {
    let use_execution = text_of(input, "threadId").is_some() && flag(input, "hasExecution");
    if use_execution {
        "execution".to_string()
    } else {
        "keep".to_string()
    }
}

fn history_scope_decision(input: &Map<String, Value>) -> Value {
    let present = flag(input, "agentIdPresent") && flag(input, "threadIdPresent") && flag(input, "clientMatches");
    if !present {
        return Value::Null;
    }
    json!({
        "agentId": text_of(input, "agentId").unwrap_or(""),
        "threadId": text_of(input, "threadId").unwrap_or(""),
    })
}

fn register_guard_decision(input: &Map<String, Value>) -> bool {
    !flag(input, "forgotten") && !flag(input, "ownsThread")
}

fn window_source_decision(input: &Map<String, Value>) -> bool {
    flag(input, "hasCached") && flag(input, "threadMatches") && !flag(input, "anyOmitted")
}

fn publish_choice_action(input: &Map<String, Value>) -> &'static str {
    if flag(input, "hasThread") && flag(input, "forgottenThread") {
        "skip"
    } else {
        "publish"
    }
}

fn page_snapshot(input: &Map<String, Value>) -> Result<Value, String> {
    let page = input.get("page").and_then(Value::as_object).ok_or_else(invalid)?;
    let mut result = Map::new();
    for key in ["agentId", "threadId", "activeTurnId", "revision", "messages"] {
        result.insert(key.to_string(), page.get(key).cloned().unwrap_or(Value::Null));
    }
    Ok(Value::Object(result))
}

struct UnstoredSend {
    since: i64,
    sends: i64,
}

struct CachedEntry {
    bytes: i64,
    used_at: i64,
    signature: String,
    text_size: u64,
    active_turn_id: Value,
    message_signatures: IndexMap<String, String>,
    omitted: HashSet<String>,
    outside: Vec<String>,
    snapshot_thread_id: Option<String>,
}

impl CachedEntry {
    fn matches(&self, snapshot: &Value, messages: &[Value]) -> bool {
        self.text_size == message_text_size(messages) && self.signature == content_signature(snapshot, messages)
    }
}

#[derive(Default)]
struct RuntimeState {
    signatures: HashMap<String, String>,
    deleted: HashMap<String, HashSet<String>>,
    unstored: HashMap<String, UnstoredSend>,
    thread_to_agent: IndexMap<String, String>,
    public_threads: HashMap<String, String>,
    forgotten_threads: HashSet<String>,
    task_threads: HashSet<String>,
    channel_threads: HashMap<String, String>,
    routine_sessions: IndexMap<String, String>,
    snapshot_used_at: HashMap<String, i64>,
    cache_entries: IndexMap<String, CachedEntry>,
    cache_bytes: i64,
}

impl RuntimeState {
    fn remove_cache_entry(&mut self, key: &str) {
        if let Some(entry) = self.cache_entries.shift_remove(key) {
            self.cache_bytes -= entry.bytes;
        }
    }

    fn touch_cache(&mut self, agent_id: &str, now: i64) {
        if let Some(entry) = self.cache_entries.get_mut(&format!("a:{agent_id}")) {
            entry.used_at = now;
        }
    }
}

static RUNTIMES: LazyLock<Mutex<HashMap<u64, RuntimeState>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_RUNTIME: AtomicU64 = AtomicU64::new(1);

fn runtime_lock() -> Result<MutexGuard<'static, HashMap<u64, RuntimeState>>, String> {
    RUNTIMES.lock().map_err(|_| invalid())
}

fn touch_snapshot(state: &mut RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let agent_id = text_field(input, "agentId")?.to_string();
    let now = input.get("now").and_then(Value::as_i64).ok_or_else(invalid)?;
    if flag(input, "read") {
        state.touch_cache(&agent_id, now);
    }
    state.snapshot_used_at.insert(agent_id, now);
    Ok(Value::Null)
}

fn set_snapshot_decision(state: &RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let thread_id = text_of(input, "threadId");
    let forgotten = thread_id.is_some_and(|id| state.forgotten_threads.contains(id));
    let code = if forgotten {
        "forgotten"
    } else if flag(input, "currentActiveMatches") {
        "sameActiveTurn"
    } else {
        "proceed"
    };
    Ok(Value::String(code.to_string()))
}

fn cache_store(state: &mut RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let key = text_field(input, "key")?.to_string();
    let bounded = bounded_snapshot_result(&Value::Object(input.clone()))?;
    let snapshot = bounded.get("snapshot").cloned().ok_or_else(invalid)?;
    let bytes = bounded.get("bytes").and_then(Value::as_i64).ok_or_else(invalid)?;
    let text_size = bounded.get("textSize").and_then(Value::as_u64).ok_or_else(invalid)?;
    let signature = bounded
        .get("signature")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?
        .to_string();
    let mut message_signatures = IndexMap::new();
    if let Some(Value::Array(items)) = bounded.get("messageSignatures") {
        for item in items {
            if let Some(pair) = item.as_array()
                && pair.len() == 2
                && let (Some(id), Some(sig)) = (pair[0].as_str(), pair[1].as_str())
            {
                message_signatures.insert(id.to_string(), sig.to_string());
            }
        }
    }
    let omitted = string_set(bounded.get("omittedIds"));
    let outside = string_vec(bounded.get("outsideWindowIds"));
    let snapshot_thread_id = snapshot.get("threadId").and_then(Value::as_str).map(str::to_string);
    let active_turn_id = snapshot.get("activeTurnId").cloned().unwrap_or(Value::Null);
    let entry = CachedEntry {
        bytes,
        used_at: input.get("usedAt").and_then(Value::as_i64).unwrap_or_default(),
        signature,
        text_size,
        active_turn_id,
        message_signatures,
        omitted,
        outside,
        snapshot_thread_id,
    };
    if let Some(previous) = state.cache_entries.insert(key, entry) {
        state.cache_bytes -= previous.bytes;
    }
    state.cache_bytes += bytes;
    Ok(snapshot)
}

fn cache_drop(state: &mut RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let key = text_field(input, "key")?;
    state.remove_cache_entry(key);
    Ok(Value::Null)
}

fn eviction_order(state: &mut RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let limit = input.get("totalBytesLimit").and_then(Value::as_i64).ok_or_else(invalid)?;
    if let Some(agent_id) = text_of(input, "readAgentId") {
        let now = input.get("now").and_then(Value::as_i64).ok_or_else(invalid)?;
        state.touch_cache(agent_id, now);
    }
    if state.cache_bytes <= limit {
        return Ok(Value::Array(vec![]));
    }
    let mut entries: Vec<_> = state.cache_entries.iter().collect();
    entries.sort_by_key(|(key, entry)| (entry.used_at, key.starts_with("e:")));
    let keys: Vec<Value> = entries.into_iter().map(|(key, _)| Value::String(key.clone())).collect();
    Ok(Value::Array(keys))
}

fn trim_cache(state: &mut RuntimeState, input: &Map<String, Value>) -> Result<Vec<usize>, String> {
    let key = text_field(input, "key")?.to_string();
    let snapshot = input.get("snapshot").ok_or_else(invalid)?;
    let total_limit = input.get("totalBytesLimit").and_then(Value::as_i64).ok_or_else(invalid)?;
    let mailbox_limit = input.get("mailboxLimit").and_then(Value::as_i64).ok_or_else(invalid)?;
    let messages = snapshot.get("messages").and_then(Value::as_array).cloned().unwrap_or_default();
    let active_turn = snapshot.get("activeTurnId").and_then(Value::as_str);
    let mut completed = Vec::new();
    let mut completed_original = Vec::new();
    let mut active = Vec::new();
    for (index, message) in messages.iter().enumerate() {
        if message_is_active(message, active_turn) {
            active.push(message.clone());
        } else {
            completed.push(message.clone());
            completed_original.push(index);
        }
    }
    let excess = state.cache_bytes - total_limit;
    let removed_completed = oldest_to_remove_indices(&completed, &active, excess, mailbox_limit);
    if removed_completed.is_empty() {
        return Ok(Vec::new());
    }
    let mut removed_original: Vec<usize> = removed_completed
        .iter()
        .map(|index| completed_original[*index])
        .collect();
    removed_original.sort_unstable();
    let removed_set: HashSet<usize> = removed_original.iter().copied().collect();
    let kept_messages: Vec<Value> = messages
        .iter()
        .enumerate()
        .filter(|(index, _)| !removed_set.contains(index))
        .map(|(_, message)| message.clone())
        .collect();
    let completed_kept: Vec<Value> = kept_messages
        .iter()
        .filter(|message| !message_is_active(message, active_turn))
        .cloned()
        .collect();
    let new_bytes = snapshot_bytes(snapshot, &completed_kept);
    let new_signature = content_signature(snapshot, &kept_messages);
    let new_text_size = message_text_size(&kept_messages);
    let new_active_turn = snapshot.get("activeTurnId").cloned().unwrap_or(Value::Null);
    let new_thread_id = snapshot.get("threadId").and_then(Value::as_str).map(str::to_string);
    let removed_ids: Vec<String> = removed_completed
        .iter()
        .filter_map(|index| completed[*index].get("id").and_then(Value::as_str).map(str::to_string))
        .collect();
    let old_bytes = {
        let entry = state.cache_entries.get_mut(&key).ok_or_else(invalid)?;
        for id in &removed_ids {
            entry.omitted.insert(id.clone());
            entry.message_signatures.shift_remove(id);
        }
        let old_bytes = entry.bytes;
        entry.bytes = new_bytes;
        entry.signature = new_signature;
        entry.text_size = new_text_size;
        entry.active_turn_id = new_active_turn;
        entry.snapshot_thread_id = new_thread_id;
        old_bytes
    };
    state.cache_bytes += new_bytes - old_bytes;
    Ok(removed_original)
}

fn evict_cache_entry(state: &mut RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let limit = input.get("totalBytesLimit").and_then(Value::as_i64).ok_or_else(invalid)?;
    let key = text_field(input, "key")?;
    let snapshot = input.get("snapshot").ok_or_else(invalid)?;
    let messages = snapshot.get("messages").and_then(Value::as_array).ok_or_else(invalid)?;
    let active_turn = snapshot.get("activeTurnId").and_then(Value::as_str);
    let has_turn = active_turn.is_some_and(|id| !id.is_empty());
    let entry = state.cache_entries.get(key).ok_or_else(invalid)?;
    if state.cache_bytes <= limit
        || messages.iter().all(|message| message_is_active(message, active_turn))
        || (!has_turn && messages.iter().any(message_has_active_delivery))
        || !entry.matches(snapshot, messages)
    {
        return Ok(json!({ "action": "keep", "overBudget": state.cache_bytes > limit }));
    }
    if has_turn {
        let removed = trim_cache(state, input)?;
        return Ok(json!({
            "action": if removed.is_empty() { "keep" } else { "trim" },
            "removedIndices": removed,
            "overBudget": state.cache_bytes > limit,
        }));
    }
    let outside = !entry.outside.is_empty();
    if let Some(agent_id) = key.strip_prefix("a:") {
        state.snapshot_used_at.remove(agent_id);
    }
    state.remove_cache_entry(key);
    Ok(json!({
        "action": "drop",
        "hasOutside": outside,
        "overBudget": state.cache_bytes > limit,
    }))
}

fn evict_entry(state: &mut RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let key = text_field(input, "key")?.to_string();
    let limit = input.get("totalBytesLimit").and_then(Value::as_i64).ok_or_else(invalid)?;
    let mailbox_limit = input.get("mailboxLimit").and_then(Value::as_i64).ok_or_else(invalid)?;
    let mut snapshot = input.get("snapshot").cloned().ok_or_else(invalid)?;
    let mut trims: Vec<Value> = Vec::new();
    let mut dropped = false;
    let mut has_outside = false;
    let mut stop = false;
    loop {
        let mut request = Map::new();
        request.insert("key".to_string(), Value::String(key.clone()));
        request.insert("snapshot".to_string(), snapshot.clone());
        request.insert("totalBytesLimit".to_string(), Value::from(limit));
        request.insert("mailboxLimit".to_string(), Value::from(mailbox_limit));
        let result = evict_cache_entry(state, &request)?;
        let record = result.as_object().ok_or_else(invalid)?;
        let action = record.get("action").and_then(Value::as_str).unwrap_or("");
        let over_budget = record.get("overBudget").and_then(Value::as_bool).unwrap_or(false);
        if action == "trim" {
            let removed = record.get("removedIndices").and_then(Value::as_array).cloned().unwrap_or_default();
            let mut removed_set: HashSet<usize> = HashSet::new();
            for item in &removed {
                if let Some(index) = item.as_u64() {
                    removed_set.insert(index as usize);
                }
            }
            if let Some(messages) = snapshot.get_mut("messages").and_then(|value| value.as_array_mut()) {
                let mut kept: Vec<Value> = Vec::with_capacity(messages.len());
                for (index, message) in messages.iter().enumerate() {
                    if !removed_set.contains(&index) {
                        kept.push(message.clone());
                    }
                }
                *messages = kept;
            }
            trims.push(Value::Array(removed));
            if over_budget {
                continue;
            }
            stop = true;
            break;
        }
        if action == "drop" {
            dropped = true;
            has_outside = record.get("hasOutside").and_then(Value::as_bool).unwrap_or(false);
        }
        if !over_budget {
            stop = true;
        }
        break;
    }
    Ok(json!({ "r": trims, "d": dropped, "h": has_outside, "s": stop }))
}

fn evict_idle(state: &mut RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let now = input.get("now").and_then(Value::as_i64).ok_or_else(invalid)?;
    let idle_ms = input.get("idleMs").and_then(Value::as_i64).ok_or_else(invalid)?;
    let entries = input.get("entries").and_then(Value::as_array).ok_or_else(invalid)?;
    let mut evictions = Vec::new();
    for entry in entries {
        let agent_id = text_field(entry.as_object().ok_or_else(invalid)?, "agentId")?.to_string();
        let snapshot = entry.get("snapshot").ok_or_else(invalid)?;
        let cached_key = entry.get("cachedKey").and_then(Value::as_str);
        let recent = state.snapshot_used_at.get(&agent_id).copied().unwrap_or(0) > now - idle_ms;
        if recent {
            continue;
        }
        let thread_present = snapshot
            .get("threadId")
            .and_then(Value::as_str)
            .is_some_and(|value| !value.is_empty());
        let active_turn_present = snapshot
            .get("activeTurnId")
            .and_then(Value::as_str)
            .is_some_and(|value| !value.is_empty());
        let has_active_delivery = snapshot
            .get("messages")
            .and_then(Value::as_array)
            .is_some_and(|messages| messages.iter().any(message_has_active_delivery));
        let cached_present = cached_key.and_then(|key| state.cache_entries.get(key)).is_some();
        let signature_matches = match cached_key.and_then(|key| state.cache_entries.get(key)) {
            Some(cached) => cached.signature == snapshot_signature(snapshot),
            None => true,
        };
        let outside = cached_key
            .and_then(|key| state.cache_entries.get(key))
            .is_some_and(|cached| !cached.outside.is_empty());
        let skip = !thread_present || active_turn_present || has_active_delivery || (cached_present && !signature_matches);
        if skip {
            state.snapshot_used_at.insert(agent_id, now);
            continue;
        }
        state.snapshot_used_at.remove(&agent_id);
        if let Some(key) = cached_key {
            state.remove_cache_entry(key);
        }
        evictions.push(json!({ "a": agent_id, "o": outside }));
    }
    Ok(Value::Array(evictions))
}

fn channel_for_thread(state: &RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let thread_id = text_of(input, "threadId");
    let channel = thread_id.and_then(|id| state.channel_threads.get(id).cloned());
    Ok(channel.map(Value::String).unwrap_or(Value::Null))
}

fn is_task_thread(state: &RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let thread_id = text_of(input, "threadId");
    Ok(Value::Bool(thread_id.is_some_and(|id| state.task_threads.contains(id))))
}

fn public_thread_for(state: &RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let thread_id = text_field(input, "threadId")?;
    Ok(state
        .public_threads
        .get(thread_id)
        .map(|id| Value::String(id.clone()))
        .unwrap_or(Value::Null))
}

fn public_thread_state(state: &RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let fallback = text_field(input, "fallback")?;
    if let Some(mapped) = state.public_threads.get(fallback)
        && !mapped.is_empty()
    {
        return Ok(Value::String(mapped.clone()));
    }
    if flag(input, "hasExecution") {
        return Ok(Value::String(fallback.to_string()));
    }
    match input.get("storeThreadId").and_then(Value::as_str) {
        Some(thread_id) => Ok(Value::String(thread_id.to_string())),
        None => Ok(Value::String(fallback.to_string())),
    }
}

fn signature_has(state: &RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let key = text_field(input, "key")?;
    Ok(Value::Bool(state.signatures.contains_key(key)))
}

fn emit_diff_fields(
    state: &RuntimeState,
    key: &str,
    snapshot: &Value,
    replaced_message_id: Option<&str>,
) -> Result<Map<String, Value>, String> {
    let entry = state.cache_entries.get(key).ok_or_else(invalid)?;
    let messages = snapshot.get("messages").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut changed_ids = Vec::new();
    let mut untracked_ids = Vec::new();
    let mut current_ids: HashSet<String> = HashSet::new();
    for message in &messages {
        let Some(id) = message.get("id").and_then(Value::as_str) else {
            continue;
        };
        current_ids.insert(id.to_string());
        match entry.message_signatures.get(id) {
            Some(previous) => {
                if previous.as_str() != msg_signature(message) {
                    changed_ids.push(Value::String(id.to_string()));
                }
            }
            None => untracked_ids.push(Value::String(id.to_string())),
        }
    }
    let removed_ids: Vec<Value> = entry
        .message_signatures
        .keys()
        .filter(|id| !current_ids.contains(*id) && !entry.omitted.contains(*id))
        .map(|id| Value::String(id.clone()))
        .collect();
    let cached_has_replaced = replaced_message_id.is_some_and(|id| entry.message_signatures.contains_key(id));
    let cached_active_same =
        entry.active_turn_id == snapshot.get("activeTurnId").cloned().unwrap_or(Value::Null);
    let mut out = Map::new();
    out.insert("i".to_string(), Value::Array(changed_ids));
    out.insert("n".to_string(), Value::Array(untracked_ids));
    out.insert("r".to_string(), Value::Array(removed_ids));
    out.insert("h".to_string(), Value::Bool(cached_has_replaced));
    out.insert("a".to_string(), Value::Bool(cached_active_same));
    Ok(out)
}

fn emit_flow(state: &RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let snapshot = input.get("snapshot").ok_or_else(invalid)?;
    let signature = text_field(input, "signature")?;
    let key = snapshot
        .get("threadId")
        .and_then(Value::as_str)
        .map(str::to_string)
        .or_else(|| snapshot.get("agentId").and_then(Value::as_str).map(str::to_string))
        .ok_or_else(invalid)?;
    let unchanged = state.signatures.get(&key).is_some_and(|value| value == signature);
    if unchanged && !flag(input, "turnEnd") {
        return Ok(json!({ "u": true, "c": false }));
    }
    let Some(cached_key) = text_of(input, "cachedKey") else {
        return Ok(json!({ "u": unchanged, "c": false }));
    };
    let mut diff = emit_diff_fields(state, cached_key, snapshot, text_of(input, "replacedMessageId"))?;
    diff.insert("u".to_string(), Value::Bool(unchanged));
    diff.insert("c".to_string(), Value::Bool(true));
    Ok(Value::Object(diff))
}

fn signature_set(state: &mut RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let key = text_field(input, "key")?.to_string();
    let signature = text_field(input, "signature")?.to_string();
    state.signatures.insert(key, signature);
    Ok(Value::Null)
}

fn publish_flow(state: &mut RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let snapshot = input.get("snapshot").ok_or_else(invalid)?;
    let thread_id = snapshot.get("threadId").and_then(Value::as_str);
    let has_thread = thread_id.is_some();
    let forgotten = thread_id.is_some_and(|id| state.forgotten_threads.contains(id));
    if has_thread && forgotten {
        return Ok(json!({ "s": true }));
    }
    let dropped = flag(input, "dropped");
    let provided = input.get("signature").and_then(Value::as_str);
    let value = if dropped || provided.is_none() {
        snapshot_signature(snapshot)
    } else {
        provided.unwrap_or_default().to_string()
    };
    let key = thread_id
        .map(str::to_string)
        .or_else(|| snapshot.get("agentId").and_then(Value::as_str).map(str::to_string))
        .ok_or_else(invalid)?;
    state.signatures.insert(key, value.clone());
    Ok(json!({ "s": false, "g": value }))
}

fn remember_signature(state: &mut RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let snapshot = input.get("snapshot").ok_or_else(invalid)?;
    let thread_id = snapshot.get("threadId").and_then(Value::as_str);
    if thread_id.is_some_and(|id| !id.is_empty() && state.forgotten_threads.contains(id)) {
        return Ok(Value::Null);
    }
    let key = thread_id
        .map(str::to_string)
        .or_else(|| snapshot.get("agentId").and_then(Value::as_str).map(str::to_string))
        .ok_or_else(invalid)?;
    state.signatures.insert(key, snapshot_signature(snapshot));
    Ok(Value::Null)
}

fn unstored_send(state: &mut RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let thread_id = text_field(input, "threadId")?.to_string();
    let now = input.get("now").and_then(Value::as_i64).ok_or_else(invalid)?;
    let entry = state
        .unstored
        .entry(thread_id)
        .or_insert(UnstoredSend { since: now, sends: 0 });
    if entry.sends == 0 || now - entry.since >= 60_000 {
        entry.since = now;
        entry.sends = 1;
        return Ok(json!({ "w": false, "s": 1 }));
    }
    entry.sends += 1;
    Ok(json!({ "w": entry.sends == 10, "s": entry.sends }))
}

fn window_source_entry<'a>(state: &'a RuntimeState, agent_id: &str, snapshot: &Value) -> Option<&'a CachedEntry> {
    let entry = state.cache_entries.get(&format!("a:{agent_id}"))?;
    let snapshot_thread = snapshot.get("threadId").and_then(Value::as_str);
    if snapshot_thread != entry.snapshot_thread_id.as_deref() {
        return None;
    }
    let any_omitted = snapshot
        .get("messages")
        .and_then(Value::as_array)
        .map(|items| {
            items.iter().any(|message| {
                message
                    .get("id")
                    .and_then(Value::as_str)
                    .is_some_and(|id| entry.omitted.contains(id))
            })
        })
        .unwrap_or(false);
    if any_omitted { None } else { Some(entry) }
}

fn window_source_state(state: &RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let agent_id = text_field(input, "agentId")?;
    let snapshot = input.get("snapshot").ok_or_else(invalid)?;
    match window_source_entry(state, agent_id, snapshot) {
        Some(entry) => Ok(Value::Array(entry.outside.iter().cloned().map(Value::String).collect())),
        None => Ok(Value::Null),
    }
}

fn published_window_state(state: &RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let agent_id = text_field(input, "agentId")?;
    let snapshot = input.get("snapshot").ok_or_else(invalid)?;
    let windowed_key = input.get("windowedKey").and_then(Value::as_str);
    let outside: Vec<String> = match windowed_key {
        Some(key) => state
            .cache_entries
            .get(key)
            .map(|entry| entry.outside.clone())
            .unwrap_or_default(),
        None => window_source_entry(state, agent_id, snapshot)
            .map(|entry| entry.outside.clone())
            .unwrap_or_default(),
    };
    let messages = snapshot.get("messages").and_then(Value::as_array).cloned().unwrap_or_default();
    if outside.is_empty() {
        return Ok(json!({ "c": false, "k": [] }));
    }
    let outside_set: HashSet<&str> = outside.iter().map(String::as_str).collect();
    let active_turn = snapshot.get("activeTurnId").and_then(Value::as_str);
    let mut kept_ids = Vec::new();
    for message in &messages {
        let Some(id) = message.get("id").and_then(Value::as_str) else {
            continue;
        };
        if !outside_set.contains(id) || message_is_active(message, active_turn) {
            kept_ids.push(Value::String(id.to_string()));
        }
    }
    let changed = kept_ids.len() != messages.len();
    Ok(json!({ "c": changed, "k": kept_ids }))
}

fn agent_for_thread(state: &RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let external = text_field(input, "externalThreadId")?;
    Ok(state
        .thread_to_agent
        .get(external)
        .map(|id| Value::String(id.clone()))
        .unwrap_or(Value::Null))
}

fn history_scope_state(state: &RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let external = text_field(input, "externalThreadId")?;
    let agent_id = state.thread_to_agent.get(external).cloned();
    let thread_id = state.public_threads.get(external).cloned();
    if agent_id.is_some() && thread_id.is_some() && flag(input, "clientMatches") {
        return Ok(json!({
            "agentId": agent_id.unwrap_or_default(),
            "threadId": thread_id.unwrap_or_default(),
        }));
    }
    Ok(Value::Null)
}

fn thread_bind(state: &mut RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let external = text_field(input, "externalThreadId")?.to_string();
    let agent_id = text_field(input, "agentId")?.to_string();
    if let Some(public_thread) = input.get("publicThreadId").and_then(Value::as_str)
        && !public_thread.is_empty()
    {
        state.public_threads.insert(external.clone(), public_thread.to_string());
    }
    state.thread_to_agent.insert(external, agent_id);
    Ok(Value::Null)
}

fn thread_unbind(state: &mut RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let external = text_field(input, "externalThreadId")?;
    state.thread_to_agent.shift_remove(external);
    state.public_threads.remove(external);
    Ok(Value::Null)
}

fn agent_threads(state: &RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let agent_id = text_field(input, "agentId")?;
    let ids: Vec<Value> = state
        .thread_to_agent
        .iter()
        .filter(|(_, owner)| owner.as_str() == agent_id)
        .map(|(external, _)| Value::String(external.clone()))
        .collect();
    Ok(Value::Array(ids))
}

fn routine_register(state: &mut RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let agent_id = text_field(input, "agentId")?.to_string();
    let external = text_field(input, "externalThreadId")?.to_string();
    state.routine_sessions.insert(external, agent_id);
    Ok(Value::Null)
}

fn routine_forget(state: &mut RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let external = text_field(input, "externalThreadId")?;
    state.routine_sessions.shift_remove(external);
    Ok(Value::Null)
}

fn routine_session(state: &RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let agent_id = text_field(input, "agentId")?;
    let public_thread_id = text_field(input, "publicThreadId")?;
    let newest = state
        .routine_sessions
        .iter()
        .filter(|(external, owner)| {
            owner.as_str() == agent_id
                && state.public_threads.get(*external).map(String::as_str) == Some(public_thread_id)
        })
        .map(|(external, _)| external.clone())
        .next_back();
    Ok(newest.map(Value::String).unwrap_or(Value::Null))
}

fn routine_has_agent(state: &RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let agent_id = text_field(input, "agentId")?;
    Ok(Value::Bool(
        state.routine_sessions.values().any(|owner| owner.as_str() == agent_id),
    ))
}

fn routine_is_session(state: &RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let external = text_field(input, "externalThreadId")?;
    Ok(Value::Bool(state.routine_sessions.contains_key(external)))
}

fn forget_execution_thread(state: &mut RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let thread_id = text_field(input, "threadId")?.to_string();
    state.forgotten_threads.insert(thread_id.clone());
    state.task_threads.remove(&thread_id);
    state.channel_threads.remove(&thread_id);
    state.signatures.remove(&thread_id);
    state.unstored.remove(&thread_id);
    state.deleted.remove(&thread_id);
    Ok(Value::Null)
}

fn deleted_filter(state: &mut RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let thread_id = text_field(input, "threadId")?.to_string();
    if !state.deleted.contains_key(&thread_id) {
        if let Some(stored) = input.get("storedIds").and_then(Value::as_array) {
            let set: HashSet<String> = stored
                .iter()
                .filter_map(|item| item.as_str().map(str::to_string))
                .collect();
            state.deleted.insert(thread_id.clone(), set);
        } else {
            return Ok(json!({ "i": false, "r": [] }));
        }
    }
    let ids = input.get("messageIds").and_then(Value::as_array).ok_or_else(invalid)?;
    let deleted = state.deleted.get(&thread_id).ok_or_else(invalid)?;
    let removed: Vec<Value> = ids
        .iter()
        .enumerate()
        .filter(|(_, id)| id.as_str().is_some_and(|value| deleted.contains(value)))
        .map(|(index, _)| Value::from(index as u64))
        .collect();
    Ok(json!({ "i": true, "r": removed }))
}

fn deleted_add(state: &mut RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let thread_id = text_field(input, "threadId")?;
    let message_id = text_field(input, "messageId")?;
    if let Some(set) = state.deleted.get_mut(thread_id) {
        set.insert(message_id.to_string());
        Ok(Value::Bool(true))
    } else {
        Ok(Value::Bool(false))
    }
}

fn deleted_init(state: &mut RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let thread_id = text_field(input, "threadId")?.to_string();
    let ids = string_vec(input.get("ids"));
    state.deleted.entry(thread_id).or_insert_with(|| ids.into_iter().collect());
    Ok(Value::Null)
}

fn deleted_forget(state: &mut RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let thread_id = text_field(input, "threadId")?;
    state.deleted.remove(thread_id);
    Ok(Value::Null)
}

fn forget_agent(state: &mut RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let agent_id = text_field(input, "agentId")?.to_string();
    let mut execution_ids = Vec::new();
    if let Some(entries) = input.get("executionEntries").and_then(Value::as_array) {
        for entry in entries {
            if entry.get("snapshotAgentId").and_then(Value::as_str) == Some(agent_id.as_str())
                && let Some(id) = entry.get("id").and_then(Value::as_str)
            {
                execution_ids.push(id.to_string());
            }
        }
    }
    state.routine_sessions.retain(|_, owner| owner.as_str() != agent_id.as_str());
    for id in &execution_ids {
        state.task_threads.remove(id);
        state.channel_threads.remove(id);
        state.signatures.remove(id);
        state.unstored.remove(id);
        state.deleted.remove(id);
        state.remove_cache_entry(&format!("e:{id}"));
    }
    if let Some(thread) = input.get("threadId").and_then(Value::as_str) {
        state.signatures.remove(thread);
        state.unstored.remove(thread);
        state.deleted.remove(thread);
    }
    state.snapshot_used_at.remove(&agent_id);
    state.remove_cache_entry(&format!("a:{agent_id}"));
    state.signatures.remove(&agent_id);
    Ok(Value::Array(execution_ids.into_iter().map(Value::String).collect()))
}

fn snapshot_used_delete(state: &mut RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let agent_id = text_field(input, "agentId")?;
    state.snapshot_used_at.remove(agent_id);
    Ok(Value::Null)
}

fn thread_is_forgotten(state: &RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let thread_id = text_of(input, "threadId");
    Ok(Value::Bool(thread_id.is_some_and(|id| state.forgotten_threads.contains(id))))
}

fn register_thread(state: &mut RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let kind = text_field(input, "kind")?;
    let thread_id = text_field(input, "threadId")?.to_string();
    let owns_thread = flag(input, "ownsThread");
    if state.forgotten_threads.contains(&thread_id) || owns_thread {
        return Ok(Value::Bool(false));
    }
    match kind {
        "channel" => {
            let channel_id = text_field(input, "channelId")?;
            state.channel_threads.insert(thread_id, channel_id.to_string());
        }
        "task" => {
            state.task_threads.insert(thread_id);
        }
        "execution" => {}
        _ => return Err(invalid()),
    }
    Ok(Value::Bool(true))
}

fn select_snapshots(state: &RuntimeState, input: &Map<String, Value>) -> Result<Value, String> {
    let mode = text_field(input, "mode")?;
    let agent_id = text_field(input, "agentId")?;
    let entries = input.get("entries").and_then(Value::as_array).ok_or_else(invalid)?;
    let mut candidates = Vec::with_capacity(entries.len());
    for entry in entries {
        let Some(pair) = entry.as_array() else {
            return Err(invalid());
        };
        let id = pair.first().and_then(Value::as_str).ok_or_else(invalid)?;
        let snapshot = pair.get(1).ok_or_else(invalid)?;
        let mut candidate = snapshot.as_object().cloned().unwrap_or_default();
        let thread_id = snapshot.get("threadId").and_then(Value::as_str).map(str::to_string);
        let is_task = thread_id.as_deref().is_some_and(|id| state.task_threads.contains(id));
        let has_channel = thread_id
            .as_deref()
            .is_some_and(|id| state.channel_threads.contains_key(id));
        candidate.insert("agentId".to_string(), Value::String(id.to_string()));
        candidate.insert("isTaskThread".to_string(), Value::Bool(is_task));
        candidate.insert("hasChannel".to_string(), Value::Bool(has_channel));
        candidates.push(Value::Object(candidate));
    }
    let mut select_input = Map::new();
    select_input.insert("mode".to_string(), Value::String(mode.to_string()));
    select_input.insert("agentId".to_string(), Value::String(agent_id.to_string()));
    if let Some(turn_id) = input.get("turnId").and_then(Value::as_str) {
        select_input.insert("turnId".to_string(), Value::String(turn_id.to_string()));
    }
    select_input.insert("candidates".to_string(), Value::Array(candidates));
    snapshot_select(&select_input)
}

fn content_signature_op(input: &Map<String, Value>) -> Result<Value, String> {
    let snapshot = input.get("snapshot").ok_or_else(invalid)?;
    Ok(Value::String(snapshot_signature(snapshot)))
}

fn bound_snapshot_op(input: &Map<String, Value>) -> Result<Value, String> {
    let bounded = bounded_snapshot_result(&Value::Object(input.clone()))?;
    bounded.get("snapshot").cloned().ok_or_else(invalid)
}

fn run_pure(short: &str, input: &Map<String, Value>) -> Option<Result<Value, String>> {
    match short {
        "pageSnapshot" => Some(page_snapshot(input)),
        "retainChoice" => Some(Ok(Value::String(retain_choice_decision(input)))),
        "historyScopeDecision" => Some(Ok(history_scope_decision(input))),
        "registerGuard" => Some(Ok(Value::Bool(register_guard_decision(input)))),
        "windowSourceDecision" => Some(Ok(Value::Bool(window_source_decision(input)))),
        "snapshotSelect" => Some(snapshot_select(input)),
        "changedDiff" => Some(Ok(changed_diff_decision(input))),
        "contentSignature" => Some(content_signature_op(input)),
        "emitPlan" => Some(Ok(Value::String(emit_plan_action(input).to_string()))),
        "publishDecision" => Some(Ok(Value::String(publish_choice_action(input).to_string()))),
        "boundSnapshot" => Some(bound_snapshot_op(input)),
        _ => None,
    }
}

fn normalize_input(input: &mut Map<String, Value>) {
    const ALIASES: [(&str, &str); 47] = [
        ("a", "agentId"),
        ("s", "snapshot"),
        ("t", "threadId"),
        ("x", "externalThreadId"),
        ("m", "messageId"),
        ("g", "signature"),
        ("k", "key"),
        ("n", "now"),
        ("r", "read"),
        ("mi", "messageIds"),
        ("si", "storedIds"),
        ("en", "entries"),
        ("is", "ids"),
        ("md", "mode"),
        ("ti", "turnId"),
        ("kd", "kind"),
        ("ci", "channelId"),
        ("ow", "ownsThread"),
        ("fb", "fallback"),
        ("he", "hasExecution"),
        ("st", "storeThreadId"),
        ("cm", "clientMatches"),
        ("pi", "publicThreadId"),
        ("am", "currentActiveMatches"),
        ("oi", "outsideWindowIds"),
        ("ml", "messageLimit"),
        ("cl", "cacheBytesLimit"),
        ("bl", "mailboxLimit"),
        ("ua", "usedAt"),
        ("tl", "totalBytesLimit"),
        ("ra", "readAgentId"),
        ("im", "idleMs"),
        ("ck", "cachedKey"),
        ("ri", "replacedMessageId"),
        ("dr", "dropped"),
        ("wk", "windowedKey"),
        ("ht", "hasThread"),
        ("uc", "unchanged"),
        ("te", "turnEnd"),
        ("hc", "hasCached"),
        ("rp", "replacedPresent"),
        ("cc", "changedCount"),
        ("cr", "changedOnlyReplaced"),
        ("hr", "cachedHasReplaced"),
        ("rc", "removedCount"),
        ("as", "cachedActiveSame"),
        ("ee", "executionEntries"),
    ];
    for (short, long) in ALIASES {
        if let Some(value) = input.remove(short) {
            input.insert(long.to_string(), value);
        }
    }
}

pub fn run(request: Value) -> Result<Value, String> {
    let mut input = object(&request)?.clone();
    normalize_input(&mut input);
    let op = text_field(&input, "op")?;
    let short = op.strip_prefix("conversationFlow.").unwrap_or(op);
    if short == "create" {
        let instance = NEXT_RUNTIME.fetch_add(1, Ordering::Relaxed);
        runtime_lock()?.insert(instance, RuntimeState::default());
        return value_result(json!({ "instance": instance }));
    }
    if let Some(result) = run_pure(short, &input) {
        return result.and_then(value_result);
    }
    let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
    let mut guard = runtime_lock()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    let value = match short {
        "touchSnapshot" => touch_snapshot(state, &input)?,
        "setSnapshotDecision" => set_snapshot_decision(state, &input)?,
        "cacheStore" => cache_store(state, &input)?,
        "cacheDrop" => cache_drop(state, &input)?,
        "evictionOrder" => eviction_order(state, &input)?,
        "evictEntry" => evict_entry(state, &input)?,
        "evictCacheEntry" => evict_cache_entry(state, &input)?,
        "evictIdle" => evict_idle(state, &input)?,
        "channelForThread" => channel_for_thread(state, &input)?,
        "isTaskThread" => is_task_thread(state, &input)?,
        "publicThreadFor" => public_thread_for(state, &input)?,
        "publicThread" => public_thread_state(state, &input)?,
        "signatureHas" => signature_has(state, &input)?,
        "emitFlow" => emit_flow(state, &input)?,
        "publishFlow" => publish_flow(state, &input)?,
        "signatureSet" => signature_set(state, &input)?,
        "rememberSignature" => remember_signature(state, &input)?,
        "unstoredSend" => unstored_send(state, &input)?,
        "windowSource" => window_source_state(state, &input)?,
        "publishedWindow" => published_window_state(state, &input)?,
        "agentForThread" => agent_for_thread(state, &input)?,
        "historyScope" => history_scope_state(state, &input)?,
        "threadBind" => thread_bind(state, &input)?,
        "threadUnbind" => thread_unbind(state, &input)?,
        "agentThreads" => agent_threads(state, &input)?,
        "routineRegister" => routine_register(state, &input)?,
        "routineForget" => routine_forget(state, &input)?,
        "routineSession" => routine_session(state, &input)?,
        "routineHasAgent" => routine_has_agent(state, &input)?,
        "routineIsSession" => routine_is_session(state, &input)?,
        "forgetExecutionThread" => forget_execution_thread(state, &input)?,
        "deletedFilter" => deleted_filter(state, &input)?,
        "deletedAdd" => deleted_add(state, &input)?,
        "deletedInit" => deleted_init(state, &input)?,
        "deletedForget" => deleted_forget(state, &input)?,
        "forgetAgent" => forget_agent(state, &input)?,
        "snapshotUsedDelete" => snapshot_used_delete(state, &input)?,
        "isForgotten" => thread_is_forgotten(state, &input)?,
        "registerThread" => register_thread(state, &input)?,
        "selectSnapshots" => select_snapshots(state, &input)?,
        _ => return Err(invalid()),
    };
    value_result(value)
}
