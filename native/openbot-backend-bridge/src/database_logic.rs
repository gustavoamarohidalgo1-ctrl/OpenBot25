use crate::js_text::stored_json;
use indexmap::IndexMap;
use serde_json::{Map, Value, json};

const CONVERSATION_MAILBOX_RECONCILED: &str = "conversation.mailbox-reconciled";

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    Ok(json!({ "value": value }))
}

fn object<'a>(value: &'a Value) -> Result<&'a Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
}

fn text_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    input.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn array_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a Vec<Value>, String> {
    input.get(key).and_then(Value::as_array).ok_or_else(invalid)
}

fn string_array_field(input: &Map<String, Value>, key: &str) -> Result<Vec<String>, String> {
    let items = array_field(input, key)?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        out.push(item.as_str().ok_or_else(invalid)?.to_string());
    }
    Ok(out)
}

fn opt_text<'a>(input: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    input.get(key).and_then(Value::as_str)
}

fn clone_or_null(input: &Map<String, Value>, key: &str) -> Value {
    input.get(key).cloned().unwrap_or(Value::Null)
}

fn number_value(value: &Value) -> Option<f64> {
    match value {
        Value::Null => Some(0.0),
        Value::Bool(flag) => Some(if *flag { 1.0 } else { 0.0 }),
        Value::Number(number) => number.as_f64(),
        Value::String(text) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                Some(0.0)
            } else {
                Some(trimmed.parse::<f64>().unwrap_or(f64::NAN))
            }
        }
        _ => None,
    }
}

fn js_number(value: Option<&Value>) -> f64 {
    match value {
        None => f64::NAN,
        Some(Value::Array(_)) | Some(Value::Object(_)) => f64::NAN,
        Some(item) => number_value(item).unwrap_or(f64::NAN),
    }
}

fn js_string(value: Option<&Value>) -> String {
    match value {
        None => "undefined".to_string(),
        Some(Value::Null) => "null".to_string(),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| {
                if item.is_null() {
                    String::new()
                } else {
                    js_string(Some(item))
                }
            })
            .collect::<Vec<String>>()
            .join(","),
        Some(Value::Object(_)) => "[object Object]".to_string(),
    }
}

fn same_value_zero(left: Option<&Value>, right: Option<&Value>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(Value::Null), Some(Value::Null)) => true,
        (Some(Value::String(a)), Some(Value::String(b))) => a == b,
        (Some(Value::Bool(a)), Some(Value::Bool(b))) => a == b,
        (Some(Value::Number(a)), Some(Value::Number(b))) => {
            let x = a.as_f64().unwrap_or(f64::NAN);
            let y = b.as_f64().unwrap_or(f64::NAN);
            x == y || (x.is_nan() && y.is_nan())
        }
        _ => false,
    }
}

fn strict_equal(left: Option<&Value>, right: Option<&Value>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(Value::Null), Some(Value::Null)) => true,
        (Some(Value::String(a)), Some(Value::String(b))) => a == b,
        (Some(Value::Bool(a)), Some(Value::Bool(b))) => a == b,
        (Some(Value::Number(a)), Some(Value::Number(b))) => {
            let x = a.as_f64().unwrap_or(f64::NAN);
            let y = b.as_f64().unwrap_or(f64::NAN);
            x == y
        }
        _ => false,
    }
}

fn js_or_null(value: Option<&Value>) -> Value {
    match value {
        None | Some(Value::Null) => Value::Null,
        Some(item) => item.clone(),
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
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let mut message = data.to_vec();
    let bit_length = (data.len() as u64).wrapping_mul(8);
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_length.to_be_bytes());
    for chunk in message.chunks_exact(64) {
        let mut schedule = [0u32; 64];
        for index in 0..16 {
            let offset = index * 4;
            schedule[index] = u32::from_be_bytes([
                chunk[offset],
                chunk[offset + 1],
                chunk[offset + 2],
                chunk[offset + 3],
            ]);
        }
        for index in 16..64 {
            let s0 = schedule[index - 15].rotate_right(7)
                ^ schedule[index - 15].rotate_right(18)
                ^ (schedule[index - 15] >> 3);
            let s1 = schedule[index - 2].rotate_right(17)
                ^ schedule[index - 2].rotate_right(19)
                ^ (schedule[index - 2] >> 10);
            schedule[index] = schedule[index - 16]
                .wrapping_add(s0)
                .wrapping_add(schedule[index - 7])
                .wrapping_add(s1);
        }
        let mut a = state[0];
        let mut b = state[1];
        let mut c = state[2];
        let mut d = state[3];
        let mut e = state[4];
        let mut f = state[5];
        let mut g = state[6];
        let mut h = state[7];
        for index in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(SHA256_K[index])
                .wrapping_add(schedule[index]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);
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
    let mut hex = String::with_capacity(64);
    for word in state {
        hex.push_str(&format!("{word:08x}"));
    }
    hex
}

struct TableData {
    columns: Vec<String>,
    rows: Vec<Map<String, Value>>,
}

struct Tables {
    entries: IndexMap<String, TableData>,
}

impl Tables {
    fn get(&self, name: &str) -> Option<&TableData> {
        self.entries.get(name)
    }

    fn get_mut(&mut self, name: &str) -> Option<&mut TableData> {
        self.entries.get_mut(name)
    }

    fn has(&self, name: &str) -> bool {
        self.entries.contains_key(name)
    }
}

fn parse_tables(input: &Map<String, Value>) -> Result<Tables, String> {
    let items = array_field(input, "tables")?;
    let mut entries: IndexMap<String, TableData> = IndexMap::new();
    for item in items {
        let pair = item.as_array().ok_or_else(invalid)?;
        if pair.len() != 2 {
            return Err(invalid());
        }
        let name = pair[0].as_str().ok_or_else(invalid)?.to_string();
        let data = object(&pair[1])?;
        let columns = string_array_field(data, "columns")?;
        let raw_rows = array_field(data, "rows")?;
        let mut rows = Vec::with_capacity(raw_rows.len());
        for raw_row in raw_rows {
            let row = object(raw_row)?;
            rows.push(row.clone());
        }
        entries.insert(name, TableData { columns, rows });
    }
    Ok(Tables { entries })
}

fn migration_unchecked() -> Vec<String> {
    [
        "orchestration_events",
        "orchestration_command_receipts",
        "projection_thread_activities",
        "projection_provider_sessions",
        "projection_thread_read_baselines",
        "projection_direct_reads",
    ]
    .iter()
    .map(|name| name.to_string())
    .collect()
}

fn migration_delete_orphan_receipts(tables: &mut Tables) {
    let Some(receipts) = tables.get("orchestration_command_receipts") else {
        return;
    };
    let receipt_rows = receipts.rows.clone();
    let commands: Vec<Value> = tables
        .get("orchestration_events")
        .map(|events| {
            events
                .rows
                .iter()
                .map(|row| clone_or_null(row, "command_id"))
                .collect()
        })
        .unwrap_or_default();
    let rows = receipt_rows
        .into_iter()
        .filter(|row| {
            let command_id = row.get("command_id").cloned().unwrap_or(Value::Null);
            command_id.is_string() && commands.contains(&command_id)
        })
        .collect();
    if let Some(table) = tables.get_mut("orchestration_command_receipts") {
        table.rows = rows;
    }
}

fn apply_migration_step(
    tables: &mut Tables,
    version: i64,
    applied_at: &str,
    unchecked: &mut Vec<String>,
) {
    match version {
        8 => {
            for name in migration_unchecked() {
                if !unchecked.contains(&name) {
                    unchecked.push(name);
                }
            }
            let transform = match tables.get("projection_reactions") {
                Some(table) => !table.columns.iter().any(|column| column == "actor_kind"),
                None => false,
            };
            if transform {
                if let Some(table) = tables.get_mut("projection_reactions") {
                    let mut columns = table.columns.clone();
                    columns.push("actor_kind".to_string());
                    columns.push("actor_bot_id".to_string());
                    let rows = table
                        .rows
                        .iter()
                        .map(|row| {
                            let mut next = row.clone();
                            next.insert(
                                "actor_kind".to_string(),
                                Value::String("user".to_string()),
                            );
                            next.insert("actor_bot_id".to_string(), Value::String(String::new()));
                            next
                        })
                        .collect();
                    table.columns = columns;
                    table.rows = rows;
                }
            }
        }
        9 | 10 | 11 | 14 => {
            if let Some(table) = tables.get_mut("projection_provider_sessions") {
                for row in &mut table.rows {
                    if row.get("state").and_then(Value::as_str) == Some("active") {
                        row.insert("state".to_string(), Value::String("inactive".to_string()));
                        row.insert(
                            "updated_at".to_string(),
                            Value::String(applied_at.to_string()),
                        );
                    }
                }
            }
        }
        12 => {
            let apply = match tables.get("projection_reactions") {
                Some(table) => table.columns.iter().any(|column| column == "actor_bot_id"),
                None => false,
            };
            if apply {
                if let Some(table) = tables.get_mut("projection_reactions") {
                    let columns = table
                        .columns
                        .iter()
                        .map(|column| {
                            if column == "actor_bot_id" {
                                "actor_agent_id".to_string()
                            } else {
                                column.clone()
                            }
                        })
                        .collect();
                    let rows = table
                        .rows
                        .iter()
                        .map(|row| {
                            let actor_bot_id = row.get("actor_bot_id").cloned();
                            let mut next = row.clone();
                            next.shift_remove("actor_bot_id");
                            let kind = match row.get("actor_kind") {
                                Some(Value::String(text)) if text == "bot" => {
                                    Value::String("agent".to_string())
                                }
                                other => js_or_null(other),
                            };
                            next.insert("actor_kind".to_string(), kind);
                            next.insert(
                                "actor_agent_id".to_string(),
                                js_or_null(actor_bot_id.as_ref()),
                            );
                            next
                        })
                        .collect();
                    table.columns = columns;
                    table.rows = rows;
                }
            }
        }
        13 => {}
        21 => {
            if let Some(table) = tables.get_mut("projection_mcp_servers") {
                let mut used: Vec<String> = table
                    .rows
                    .iter()
                    .map(|row| js_string(row.get("name")).to_lowercase())
                    .collect();
                for row in &mut table.rows {
                    if js_string(row.get("name")).to_lowercase() != "computer_use" {
                        continue;
                    }
                    let mut candidate = "computer_use_saved".to_string();
                    let mut suffix = 2;
                    while used.iter().any(|entry| entry == &candidate) {
                        candidate = format!("computer_use_saved_{suffix}");
                        suffix += 1;
                    }
                    used.push(candidate.clone());
                    row.insert("name".to_string(), Value::String(candidate));
                }
            }
        }
        39 => {
            let event_rows = match tables.get("orchestration_events") {
                Some(events) => Some(events.rows.clone()),
                None => None,
            };
            if let Some(event_rows) = event_rows {
                let mut marked: Vec<Value> = Vec::new();
                for row in &event_rows {
                    if row.get("aggregate_type").and_then(Value::as_str) != Some("thread") {
                        continue;
                    }
                    if row.get("event_type").and_then(Value::as_str)
                        != Some(CONVERSATION_MAILBOX_RECONCILED)
                    {
                        continue;
                    }
                    let sequence = js_number(row.get("sequence"));
                    let aggregate_id = row.get("aggregate_id");
                    let mut candidates: Vec<&Map<String, Value>> = event_rows
                        .iter()
                        .filter(|candidate| {
                            candidate.get("aggregate_type").and_then(Value::as_str)
                                == Some("thread")
                                && strict_equal(candidate.get("aggregate_id"), aggregate_id)
                                && js_number(candidate.get("sequence")) > sequence
                        })
                        .collect();
                    candidates.sort_by(|left, right| {
                        let a = js_number(left.get("sequence"));
                        let b = js_number(right.get("sequence"));
                        a.partial_cmp(&b).unwrap_or(std::cmp::Ordering::Equal)
                    });
                    if let Some(next) = candidates.first() {
                        if strict_equal(next.get("event_type"), row.get("event_type"))
                            && strict_equal(next.get("payload_json"), row.get("payload_json"))
                        {
                            marked.push(row.get("sequence").cloned().unwrap_or(Value::Null));
                        }
                    }
                }
                if let Some(table) = tables.get_mut("orchestration_events") {
                    table.rows.retain(|row| {
                        !marked
                            .iter()
                            .any(|seq| same_value_zero(row.get("sequence"), Some(seq)))
                    });
                }
                if let Some(activities) = tables.get_mut("projection_thread_activities") {
                    activities.rows.retain(|row| {
                        let is_reconciled = row.get("activity_type").and_then(Value::as_str)
                            == Some(CONVERSATION_MAILBOX_RECONCILED);
                        if !is_reconciled {
                            return true;
                        }
                        !marked
                            .iter()
                            .any(|seq| same_value_zero(row.get("last_event_sequence"), Some(seq)))
                    });
                }
                migration_delete_orphan_receipts(tables);
            }
        }
        47 => {
            let task_rows = tables
                .entries
                .shift_remove("projection_agent_tasks")
                .map(|table| table.rows)
                .unwrap_or_default();
            let thread_ids: Vec<Value> = tables
                .get("projection_threads")
                .map(|table| {
                    table
                        .rows
                        .iter()
                        .filter_map(|row| row.get("thread_id").cloned())
                        .collect()
                })
                .unwrap_or_default();
            let columns: Vec<String> = [
                "thread_id",
                "agent_id",
                "legacy_task_id",
                "origin",
                "title",
                "title_source",
                "outcome",
                "error",
                "created_at",
                "updated_at",
                "archived_at",
                "last_event_sequence",
            ]
            .iter()
            .map(|name| name.to_string())
            .collect();
            let rows = task_rows
                .iter()
                .filter(|row| {
                    let thread_id = row.get("thread_id");
                    thread_ids
                        .iter()
                        .any(|known| strict_equal(Some(known), thread_id))
                })
                .map(|row| {
                    let mut out = Map::new();
                    out.insert("thread_id".to_string(), js_or_null(row.get("thread_id")));
                    out.insert("agent_id".to_string(), js_or_null(row.get("agent_id")));
                    out.insert("legacy_task_id".to_string(), js_or_null(row.get("task_id")));
                    out.insert("origin".to_string(), js_or_null(row.get("origin")));
                    out.insert("title".to_string(), js_or_null(row.get("title")));
                    let title_source = if row.get("origin").and_then(Value::as_str) == Some("agent")
                    {
                        "agent"
                    } else {
                        "auto"
                    };
                    out.insert(
                        "title_source".to_string(),
                        Value::String(title_source.to_string()),
                    );
                    out.insert("outcome".to_string(), js_or_null(row.get("outcome")));
                    out.insert("error".to_string(), js_or_null(row.get("error")));
                    out.insert("created_at".to_string(), js_or_null(row.get("created_at")));
                    out.insert("updated_at".to_string(), js_or_null(row.get("updated_at")));
                    out.insert("archived_at".to_string(), js_or_null(row.get("closed_at")));
                    out.insert(
                        "last_event_sequence".to_string(),
                        js_or_null(row.get("last_event_sequence")),
                    );
                    out
                })
                .collect();
            tables.entries.insert(
                "projection_agent_threads".to_string(),
                TableData { columns, rows },
            );
        }
        72 => {
            let mailbox_row = tables.get("projection_queue_state").and_then(|table| {
                table.rows.iter().position(|row| {
                    row.get("agent_id").and_then(Value::as_str) == Some("__mailbox__")
                })
            });
            let Some(row_index) = mailbox_row else {
                return;
            };
            let metadata = tables
                .get("projection_queue_state")
                .and_then(|table| table.rows.get(row_index))
                .and_then(|row| row.get("metadata_json"))
                .and_then(Value::as_str)
                .map(str::to_string);
            let Some(metadata) = metadata else {
                return;
            };
            let Ok(parsed) = serde_json::from_str::<Value>(&metadata) else {
                return;
            };
            let Some(parsed_obj) = parsed.as_object() else {
                return;
            };
            let Some(idempotency) = parsed_obj.get("idempotency").and_then(Value::as_object) else {
                return;
            };
            let rows: Vec<Map<String, Value>> = idempotency
                .iter()
                .filter_map(|(key, value)| {
                    let message_id = value.as_str()?;
                    let mut entry = Map::new();
                    entry.insert("idempotency_key".to_string(), Value::String(key.clone()));
                    entry.insert(
                        "message_id".to_string(),
                        Value::String(message_id.to_string()),
                    );
                    Some(entry)
                })
                .collect();
            tables.entries.insert(
                "projection_mailbox_idempotency".to_string(),
                TableData {
                    columns: vec!["idempotency_key".to_string(), "message_id".to_string()],
                    rows,
                },
            );
            let mut remaining = parsed_obj.clone();
            remaining.shift_remove("idempotency");
            if let Some(table) = tables.get_mut("projection_queue_state") {
                if let Some(row) = table.rows.get_mut(row_index) {
                    row.insert(
                        "metadata_json".to_string(),
                        Value::String(Value::Object(remaining).to_string()),
                    );
                }
            }
        }
        _ => {}
    }
}

fn op_migration_expected_rows_upgrade(input: &Map<String, Value>) -> Result<Value, String> {
    let mut tables = parse_tables(input)?;
    let from = input
        .get("from")
        .and_then(Value::as_f64)
        .ok_or_else(invalid)?;
    let to = input
        .get("to")
        .and_then(Value::as_f64)
        .ok_or_else(invalid)?;
    let applied_at = text_field(input, "appliedAt")?.to_string();
    let original_names: Vec<String> = tables.entries.keys().cloned().collect();
    let bot_agents = tables
        .get("projection_agents")
        .map(|table| {
            table
                .rows
                .iter()
                .any(|row| js_string(row.get("agent_id")).starts_with("bot-"))
        })
        .unwrap_or(false);
    if bot_agents && from < 13.0 && to >= 13.0 {
        let mut out = Map::new();
        out.insert(
            "error".to_string(),
            Value::String(
                "The harness does not model migration 13 for `bot-` agent ids.".to_string(),
            ),
        );
        return Ok(Value::Object(out));
    }
    let mut unchecked: Vec<String> = Vec::new();
    let start = from.max(7.0).floor() as i64 + 1;
    let start = start.max(8);
    let end = to.floor() as i64;
    for version in start..=end {
        apply_migration_step(&mut tables, version, &applied_at, &mut unchecked);
    }
    let table_values: Vec<Value> = tables
        .entries
        .iter()
        .map(|(name, table)| {
            let mut data = Map::new();
            data.insert(
                "columns".to_string(),
                Value::Array(table.columns.iter().cloned().map(Value::String).collect()),
            );
            data.insert(
                "rows".to_string(),
                Value::Array(table.rows.iter().cloned().map(Value::Object).collect()),
            );
            Value::Array(vec![Value::String(name.clone()), Value::Object(data)])
        })
        .collect();
    let dropped: Vec<Value> = original_names
        .iter()
        .filter(|name| !tables.has(name))
        .cloned()
        .map(Value::String)
        .collect();
    let mut out = Map::new();
    out.insert("tables".to_string(), Value::Array(table_values));
    out.insert(
        "unchecked".to_string(),
        Value::Array(unchecked.into_iter().map(Value::String).collect()),
    );
    out.insert("dropped".to_string(), Value::Array(dropped));
    Ok(Value::Object(out))
}

fn op_migration_seed_specials(input: &Map<String, Value>) -> Result<Value, String> {
    let table = text_field(input, "t")?;
    let change_payload = {
        let mut payload = Map::new();
        let mut message = Map::new();
        message.insert("id".to_string(), Value::String("message_id-0".to_string()));
        message.insert(
            "text".to_string(),
            Value::String("界 \"quoted\" \\ end".to_string()),
        );
        payload.insert(
            "changedMessages".to_string(),
            Value::Array(vec![Value::Object(message)]),
        );
        Value::Object(payload).to_string()
    };
    let snapshot_payload = {
        let mut snapshot = Map::new();
        snapshot.insert("messages".to_string(), Value::Array(Vec::new()));
        let mut payload = Map::new();
        payload.insert("snapshot".to_string(), Value::Object(snapshot));
        Value::Object(payload).to_string()
    };
    let mut rows: Vec<Value> = Vec::new();
    match table {
        "orchestration_events" => {
            for index in 0..4 {
                let mut row = Map::new();
                row.insert(
                    "aggregate_type".to_string(),
                    Value::String("thread".to_string()),
                );
                row.insert(
                    "aggregate_id".to_string(),
                    Value::String("thread_id-0".to_string()),
                );
                match index {
                    0 | 1 => {
                        row.insert(
                            "event_type".to_string(),
                            Value::String(CONVERSATION_MAILBOX_RECONCILED.to_string()),
                        );
                        row.insert(
                            "payload_json".to_string(),
                            Value::String(change_payload.clone()),
                        );
                    }
                    2 => {
                        row.insert(
                            "event_type".to_string(),
                            Value::String("conversation.snapshot-updated".to_string()),
                        );
                        row.insert(
                            "payload_json".to_string(),
                            Value::String(snapshot_payload.clone()),
                        );
                    }
                    _ => {
                        row.insert(
                            "aggregate_type".to_string(),
                            Value::String("mailbox".to_string()),
                        );
                        row.insert(
                            "aggregate_id".to_string(),
                            Value::String("mailbox".to_string()),
                        );
                        row.insert(
                            "event_type".to_string(),
                            Value::String("mailbox.updated".to_string()),
                        );
                    }
                }
                rows.push(Value::Object(row));
            }
        }
        "orchestration_command_receipts" => {
            for index in 0..4 {
                let mut row = Map::new();
                row.insert("first_sequence".to_string(), json!(index + 1));
                row.insert("last_sequence".to_string(), json!(index + 1));
                rows.push(Value::Object(row));
            }
        }
        "projection_thread_activities" => {
            let mut row = Map::new();
            row.insert(
                "activity_type".to_string(),
                Value::String(CONVERSATION_MAILBOX_RECONCILED.to_string()),
            );
            row.insert("last_event_sequence".to_string(), json!(1));
            rows.push(Value::Object(row));
            rows.push(Value::Object(Map::new()));
        }
        "projection_provider_sessions" => {
            let mut row = Map::new();
            row.insert("state".to_string(), Value::String("active".to_string()));
            rows.push(Value::Object(row));
            rows.push(Value::Object(Map::new()));
        }
        "projection_mcp_servers" => {
            let mut row = Map::new();
            row.insert(
                "name".to_string(),
                Value::String("Computer_Use".to_string()),
            );
            rows.push(Value::Object(row));
            rows.push(Value::Object(Map::new()));
        }
        "browser_proxies" => {
            let mut first = Map::new();
            first.insert("kind".to_string(), Value::String("address".to_string()));
            first.insert("scheme".to_string(), Value::String("socks5".to_string()));
            first.insert(
                "host".to_string(),
                Value::String("proxy.example".to_string()),
            );
            first.insert("port".to_string(), json!(1080));
            first.insert("member_id".to_string(), Value::Null);
            rows.push(Value::Object(first));
            let mut second = Map::new();
            second.insert("kind".to_string(), Value::String("computer".to_string()));
            second.insert("scheme".to_string(), Value::Null);
            second.insert("host".to_string(), Value::Null);
            second.insert("port".to_string(), Value::Null);
            second.insert("username".to_string(), Value::Null);
            second.insert("password".to_string(), Value::Null);
            rows.push(Value::Object(second));
        }
        "workflow_nodes" => {
            for _ in 0..2 {
                let mut row = Map::new();
                row.insert(
                    "workflow_id".to_string(),
                    Value::String("workflow_id-0".to_string()),
                );
                rows.push(Value::Object(row));
            }
        }
        "crm_sources" => {
            rows.push(Value::Object(Map::new()));
        }
        "thread_message_search_state" => {
            let mut row = Map::new();
            row.insert("id".to_string(), json!(1));
            rows.push(Value::Object(row));
        }
        "projection_queue_state" => {
            let mut idempotency = Map::new();
            idempotency.insert(
                "key-0".to_string(),
                Value::String("message_id-0".to_string()),
            );
            idempotency.insert(
                "key-orphan".to_string(),
                Value::String("message-missing".to_string()),
            );
            let mut metadata = Map::new();
            metadata.insert("idempotency".to_string(), Value::Object(idempotency));
            metadata.insert("extra".to_string(), Value::String("kept".to_string()));
            let mut row = Map::new();
            row.insert(
                "agent_id".to_string(),
                Value::String("__mailbox__".to_string()),
            );
            row.insert("paused".to_string(), json!(0));
            row.insert(
                "metadata_json".to_string(),
                Value::String(Value::Object(metadata).to_string()),
            );
            rows.push(Value::Object(row));
            rows.push(Value::Object(Map::new()));
        }
        _ => {
            rows.push(Value::Object(Map::new()));
            rows.push(Value::Object(Map::new()));
        }
    }
    Ok(Value::Array(rows))
}

fn op_mailbox_changes_wire(input: &Map<String, Value>) -> Result<Value, String> {
    let changes = input
        .get("changes")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let mut out = Map::new();
    for key in [
        "messageIds",
        "deliveryIds",
        "draftIds",
        "generatedAttachmentIds",
        "reactionKeys",
        "idempotencyUpserts",
        "idempotencyDeletes",
    ] {
        out.insert(
            key.to_string(),
            changes
                .get(key)
                .cloned()
                .unwrap_or_else(|| Value::Array(Vec::new())),
        );
    }
    out.insert(
        "messageLookup".to_string(),
        clone_or_null(input, "messageLookup"),
    );
    out.insert(
        "deliveryLookup".to_string(),
        clone_or_null(input, "deliveryLookup"),
    );
    Ok(Value::Object(out))
}

fn required_text(row: &Map<String, Value>, key: &str) -> Result<String, String> {
    row.get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(invalid)
}

fn parse_json_text(row: &Map<String, Value>, key: &str) -> Result<Value, String> {
    stored_json(&required_text(row, key)?).map_err(|_| invalid())
}

fn op_mailbox_state(input: &Map<String, Value>) -> Result<Value, String> {
    let idempotency_rows = array_field(input, "idempotency")?;
    let mut idempotency = Map::new();
    for row in idempotency_rows {
        let row = object(row)?;
        idempotency.insert(
            required_text(row, "idempotency_key")?,
            Value::String(required_text(row, "message_id")?),
        );
    }
    let mut messages = Vec::new();
    for row in array_field(input, "messages")? {
        messages.push(parse_json_text(object(row)?, "message_json")?);
    }
    let mut deliveries = Vec::new();
    for row in array_field(input, "deliveries")? {
        deliveries.push(parse_json_text(object(row)?, "delivery_json")?);
    }
    let mut drafts = Vec::new();
    for row in array_field(input, "drafts")? {
        drafts.push(parse_json_text(object(row)?, "metadata_json")?);
    }
    let mut generated_attachments = Vec::new();
    for row in array_field(input, "generated")? {
        generated_attachments.push(parse_json_text(object(row)?, "metadata_json")?);
    }
    let mut paused_agent_ids = Vec::new();
    for row in array_field(input, "paused")? {
        paused_agent_ids.push(Value::String(required_text(object(row)?, "agent_id")?));
    }
    let mut reactions = Vec::new();
    for row in array_field(input, "reactions")? {
        let row = object(row)?;
        let mut reaction = Map::new();
        reaction.insert(
            "agentId".to_string(),
            Value::String(required_text(row, "agent_id")?),
        );
        reaction.insert(
            "messageId".to_string(),
            Value::String(required_text(row, "message_id")?),
        );
        reaction.insert(
            "emoji".to_string(),
            Value::String(required_text(row, "emoji")?),
        );
        let actor = if row.get("actor_kind").and_then(Value::as_str) == Some("agent") {
            let mut actor = Map::new();
            actor.insert("kind".to_string(), Value::String("agent".to_string()));
            actor.insert(
                "agentId".to_string(),
                Value::String(required_text(row, "actor_agent_id")?),
            );
            Value::Object(actor)
        } else {
            let mut actor = Map::new();
            actor.insert("kind".to_string(), Value::String("user".to_string()));
            Value::Object(actor)
        };
        reaction.insert("actor".to_string(), actor);
        reaction.insert(
            "updatedAt".to_string(),
            Value::String(required_text(row, "updated_at")?),
        );
        reactions.push(Value::Object(reaction));
    }
    let mut out = Map::new();
    out.insert("version".to_string(), json!(3));
    out.insert("messages".to_string(), Value::Array(messages));
    out.insert("deliveries".to_string(), Value::Array(deliveries));
    out.insert("drafts".to_string(), Value::Array(drafts));
    out.insert(
        "generatedAttachments".to_string(),
        Value::Array(generated_attachments),
    );
    out.insert("pausedAgentIds".to_string(), Value::Array(paused_agent_ids));
    out.insert("idempotency".to_string(), Value::Object(idempotency));
    out.insert("reactions".to_string(), Value::Array(reactions));
    Ok(Value::Object(out))
}

fn op_mailbox_statements(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = input
        .get("raw")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let parsed: Value = serde_json::from_str(raw).map_err(|_| invalid())?;
    let parsed = parsed.as_object().ok_or_else(invalid)?;
    for key in [
        "olderEventsDelete",
        "messageUpsert",
        "messageDelete",
        "messageJson",
        "deliveryUpsert",
        "deliveryDelete",
        "queueUpsert",
        "queueStateDelete",
        "reactionUpsert",
        "reactionDelete",
        "attachmentUpsert",
        "attachmentDelete",
        "idempotencyUpsert",
        "idempotencyDelete",
        "outboxInsert",
    ] {
        if parsed.get(key).and_then(Value::as_str).is_none() {
            return Err(invalid());
        }
    }
    Ok(Value::Object(parsed.clone()))
}

fn js_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::Number(number)) => number
            .as_f64()
            .map(|x| x != 0.0 && !x.is_nan())
            .unwrap_or(false),
        Some(Value::String(text)) => !text.is_empty(),
        Some(_) => true,
    }
}

fn candidate_rows(state: &Value, keys: Option<&Value>, id_field: &str) -> Vec<Value> {
    let Some(rows) = state.as_array() else {
        return Vec::new();
    };
    let Some(keys_value) = keys else {
        return rows.clone();
    };
    let Some(key_array) = keys_value.as_array() else {
        return rows.clone();
    };
    if key_array.is_empty() {
        return Vec::new();
    }
    let key_set: Vec<String> = key_array
        .iter()
        .filter_map(|item| item.as_str().map(str::to_string))
        .collect();
    rows.iter()
        .filter(|row| {
            let id = row.get(id_field);
            key_set.iter().any(|key| key == &js_string(id))
        })
        .cloned()
        .collect()
}

fn op_mailbox_projection_request(input: &Map<String, Value>) -> Result<Value, String> {
    let sequence = input.get("sequence").cloned().ok_or_else(invalid)?;
    let messages = array_field(input, "messages")?;
    let deliveries = array_field(input, "deliveries")?;
    let state = object(input.get("state").ok_or_else(invalid)?)?;
    let changes_present = js_truthy(input.get("changes"));
    let changes = input.get("changes").and_then(Value::as_object);
    let mut message_values = Vec::with_capacity(messages.len());
    for message in messages {
        let message = object(message)?;
        let mut item = Map::new();
        item.insert("id".to_string(), clone_or_null(message, "id"));
        item.insert("createdAt".to_string(), clone_or_null(message, "createdAt"));
        item.insert(
            "attachments".to_string(),
            clone_or_null(message, "attachments"),
        );
        message_values.push(Value::Object(item));
    }
    let delivery_ids: Vec<Value> = deliveries
        .iter()
        .map(|row| Value::String(js_string(row.get("id"))))
        .collect();
    let reactions = if changes_present {
        let reaction_keys = changes
            .and_then(|value| value.get("reactionKeys"))
            .and_then(Value::as_array);
        if reaction_keys.map(|keys| keys.is_empty()).unwrap_or(false) {
            Vec::new()
        } else {
            state
                .get("reactions")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
        }
    } else {
        state
            .get("reactions")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    let draft_keys = changes.and_then(|value| value.get("draftIds"));
    let generated_keys = changes.and_then(|value| value.get("generatedAttachmentIds"));
    let drafts = candidate_rows(
        state.get("drafts").unwrap_or(&Value::Null),
        draft_keys,
        "id",
    );
    let generated = candidate_rows(
        state.get("generatedAttachments").unwrap_or(&Value::Null),
        generated_keys,
        "id",
    );
    let idempotency = if changes_present {
        changes
            .and_then(|value| value.get("idempotencyUpserts"))
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new()))
    } else {
        let mut entries = Vec::new();
        if let Some(map) = state.get("idempotency").and_then(Value::as_object) {
            for (key, value) in map {
                entries.push(Value::Array(vec![
                    Value::String(key.clone()),
                    value.clone(),
                ]));
            }
        }
        Value::Array(entries)
    };
    let mut request = Map::new();
    request.insert(
        "op".to_string(),
        Value::String("mailboxProjection".to_string()),
    );
    request.insert("sequence".to_string(), sequence);
    request.insert("messages".to_string(), Value::Array(message_values));
    request.insert("deliveries".to_string(), Value::Array(delivery_ids));
    request.insert("reactions".to_string(), Value::Array(reactions));
    request.insert("drafts".to_string(), Value::Array(drafts));
    request.insert("generated".to_string(), Value::Array(generated));
    request.insert(
        "generatedAt".to_string(),
        clone_or_null(input, "generatedAt"),
    );
    request.insert(
        "paused".to_string(),
        state
            .get("pausedAgentIds")
            .cloned()
            .unwrap_or_else(|| Value::Array(Vec::new())),
    );
    request.insert("idempotency".to_string(), idempotency);
    if changes_present {
        let mut payload = Map::new();
        payload.insert(
            "messages".to_string(),
            input
                .get("attached")
                .cloned()
                .unwrap_or_else(|| Value::Array(Vec::new())),
        );
        let changes = changes.ok_or_else(invalid)?;
        for (target, source) in [
            ("deliveries", "deliveryIds"),
            ("drafts", "draftIds"),
            ("generated", "generatedAttachmentIds"),
            ("reactions", "reactionKeys"),
            ("idempotency", "idempotencyDeletes"),
        ] {
            payload.insert(
                target.to_string(),
                changes
                    .get(source)
                    .cloned()
                    .unwrap_or_else(|| Value::Array(Vec::new())),
            );
        }
        request.insert("changes".to_string(), Value::Object(payload));
    } else {
        request.insert(
            "stored".to_string(),
            input.get("stored").cloned().unwrap_or(Value::Null),
        );
    }
    Ok(Value::Object(request))
}

fn op_provider_history_cursor_json(input: &Map<String, Value>) -> Result<Value, String> {
    let has_cursor = input.get("hasCursor") == Some(&Value::Bool(true));
    if has_cursor {
        let cursor = input.get("cursor").cloned().unwrap_or(Value::Null);
        return Ok(Value::String(cursor.to_string()));
    }
    if input.get("previous").map_or(true, Value::is_null) {
        return Ok(Value::Null);
    }
    let previous = input.get("previous").cloned().unwrap_or(Value::Null);
    Ok(Value::String(previous.to_string()))
}

fn op_provider_history_compacted_item_json(input: &Map<String, Value>) -> Result<Value, String> {
    let item = text_field(input, "itemJson")?;
    Ok(Value::String(format!(
        "\"sha256:{}\"",
        sha256_hex(item.as_bytes())
    )))
}

fn op_provider_history_import_row(input: &Map<String, Value>) -> Result<Value, String> {
    let state = text_field(input, "state")?;
    if !matches!(state, "pending" | "active" | "complete" | "failed") {
        let mut out = Map::new();
        out.insert(
            "error".to_string(),
            Value::String(format!("Invalid provider history import state: {state}")),
        );
        return Ok(Value::Object(out));
    }
    let base = input
        .get("base")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let created = input
        .get("created")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let cursor = match input.get("cursorJson") {
        None | Some(Value::Null) => Value::Null,
        Some(Value::String(text)) => serde_json::from_str::<Value>(text).map_err(|_| invalid())?,
        Some(other) => other.clone(),
    };
    let mut out = Map::new();
    for (key, value) in base {
        out.insert(key, value);
    }
    out.insert("cursor".to_string(), cursor);
    out.insert("state".to_string(), Value::String(state.to_string()));
    for (key, value) in created {
        out.insert(key, value);
    }
    Ok(Value::Object(out))
}

fn op_conversation_append_meta(input: &Map<String, Value>) -> Result<Value, String> {
    let existing = opt_text(input, "commandId").map(str::to_string);
    let event_type = opt_text(input, "eventType").unwrap_or("");
    let id = text_field(input, "id")?;
    let command_id = existing.unwrap_or_else(|| format!("conversation:{event_type}:{id}"));
    let mut out = Map::new();
    out.insert("commandId".to_string(), Value::String(command_id));
    out.insert(
        "now".to_string(),
        Value::String(text_field(input, "now")?.to_string()),
    );
    Ok(Value::Object(out))
}

fn op_conversation_persist_changes_meta(input: &Map<String, Value>) -> Result<Value, String> {
    let has_command_id =
        input.contains_key("commandId") && !input.get("commandId").is_some_and(Value::is_null);
    let generated = !input.contains_key("commandId");
    let event_type = opt_text(input, "eventType").unwrap_or("");
    let id = text_field(input, "id")?;
    let command_id = match opt_text(input, "commandId") {
        Some(text) => text.to_string(),
        None => format!("conversation:{event_type}:{id}"),
    };
    let _ = has_command_id;
    let mut out = Map::new();
    out.insert("commandId".to_string(), Value::String(command_id));
    out.insert("commandIdGenerated".to_string(), Value::Bool(generated));
    out.insert(
        "now".to_string(),
        Value::String(text_field(input, "now")?.to_string()),
    );
    Ok(Value::Object(out))
}

fn op_conversation_delete_thread_prepared(input: &Map<String, Value>) -> Result<Value, String> {
    let id = text_field(input, "id")?;
    let mut out = Map::new();
    out.insert("agentId".to_string(), clone_or_null(input, "agentId"));
    out.insert("threadId".to_string(), clone_or_null(input, "threadId"));
    out.insert(
        "commandId".to_string(),
        Value::String(format!("conversation:conversation.history-deleted:{id}")),
    );
    out.insert(
        "now".to_string(),
        Value::String(text_field(input, "now")?.to_string()),
    );
    Ok(Value::Object(out))
}

fn op_conversation_upsert_provider_meta(input: &Map<String, Value>) -> Result<Value, String> {
    let event_type = opt_text(input, "eventType")
        .map(str::to_string)
        .unwrap_or_else(|| "provider-history.message-imported".to_string());
    let id = text_field(input, "id")?;
    let command_id = match opt_text(input, "commandId") {
        Some(text) => text.to_string(),
        None => format!("conversation:{event_type}:{id}"),
    };
    let mut out = Map::new();
    out.insert("eventType".to_string(), Value::String(event_type));
    out.insert("commandId".to_string(), Value::String(command_id));
    out.insert(
        "hasActiveTurnId".to_string(),
        Value::Bool(input.get("hasActiveTurnId") == Some(&Value::Bool(true))),
    );
    out.insert(
        "now".to_string(),
        Value::String(text_field(input, "now")?.to_string()),
    );
    Ok(Value::Object(out))
}

fn js_number_text(value: f64) -> String {
    if value.fract() == 0.0 && value.abs() < 9.0e15 {
        format!("{}", value as i64)
    } else {
        let text = format!("{value}");
        if text == "-0" { "0".to_string() } else { text }
    }
}

fn op_provider_history_staging_keys(input: &Map<String, Value>) -> Result<Value, String> {
    let fragment = input
        .get("fragment")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let max_index = input
        .get("maxIndex")
        .and_then(Value::as_f64)
        .unwrap_or(-1.0);
    let offset = match fragment.get("itemOffset").and_then(Value::as_f64) {
        Some(value) => value,
        None => max_index + 1.0,
    };
    let items = fragment
        .get("items")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut keys = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let item = item.as_object().ok_or_else(invalid)?;
        let key = match item.get("id").and_then(Value::as_str) {
            Some(id) => id.to_string(),
            None => {
                let kind = item
                    .get("kind")
                    .and_then(Value::as_str)
                    .ok_or_else(invalid)?;
                format!("{kind}:{}", js_number_text(offset + index as f64))
            }
        };
        keys.push(Value::String(key));
    }
    Ok(Value::Array(keys))
}

fn blob_hex(unsigned: &[Value]) -> Option<String> {
    let mut out = String::with_capacity(unsigned.len() * 2);
    for item in unsigned {
        let byte = item.as_u64()?;
        if byte > 255 {
            return None;
        }
        const HEX: &[u8; 16] = b"0123456789abcdef";
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 15) as usize] as char);
    }
    Some(out)
}

fn sorted_cell(value: &Value) -> Value {
    if let Some(record) = value.as_object() {
        if record.len() == 1 {
            if let Some(hex) = record.get("__blob").and_then(Value::as_str) {
                return Value::String(format!("blob:{hex}"));
            }
            if let Some(bytes) = record.get("__blob").and_then(Value::as_array) {
                if let Some(hex) = blob_hex(bytes) {
                    return Value::String(format!("blob:{hex}"));
                }
            }
        }
    }
    value.clone()
}

fn op_migration_sorted_rows(input: &Map<String, Value>) -> Result<Value, String> {
    let tables = array_field(input, "tables")?;
    let unchecked = string_array_field(input, "unchecked").unwrap_or_default();
    let mut out = Map::new();
    for entry in tables {
        let pair = entry.as_array().ok_or_else(invalid)?;
        if pair.len() != 3 {
            return Err(invalid());
        }
        let table = pair[0].as_str().ok_or_else(invalid)?;
        if unchecked.iter().any(|name| name == table) {
            continue;
        }
        let columns = pair[1].as_array().ok_or_else(invalid)?;
        let rows = match pair[2].as_array() {
            Some(rows) => rows,
            None => {
                out.insert(
                    table.to_string(),
                    Value::Array(vec![Value::String("<table is missing>".to_string())]),
                );
                continue;
            }
        };
        let mut rendered: Vec<String> = Vec::with_capacity(rows.len());
        for row in rows {
            let record = row.as_object().ok_or_else(invalid)?;
            let mut cells = Vec::with_capacity(columns.len());
            for column in columns {
                let name = column.as_str().ok_or_else(invalid)?;
                let value = record
                    .get(name)
                    .filter(|value| !value.is_null())
                    .cloned()
                    .unwrap_or(Value::Null);
                cells.push(sorted_cell(&value));
            }
            rendered.push(Value::Array(cells).to_string());
        }
        rendered.sort_by_key(|text| text.encode_utf16().collect::<Vec<u16>>());
        out.insert(
            table.to_string(),
            Value::Array(rendered.into_iter().map(Value::String).collect()),
        );
    }
    Ok(Value::Object(out))
}

fn op_migration_health_problems(input: &Map<String, Value>) -> Result<Value, String> {
    let mut problems: Vec<String> = Vec::new();
    for row in array_field(input, "integrity")? {
        let row = object(row)?;
        if let Some(text) = row.get("integrity_check").and_then(Value::as_str) {
            if text != "ok" {
                problems.push(text.to_string());
            }
        }
    }
    for row in array_field(input, "foreignKeys")? {
        let row = object(row)?;
        let table = row.get("table").and_then(Value::as_str).unwrap_or("");
        let rowid = match row.get("rowid") {
            Some(Value::String(text)) => text.clone(),
            Some(Value::Number(number)) => number.to_string(),
            _ => "null".to_string(),
        };
        let parent = row.get("parent").and_then(Value::as_str).unwrap_or("");
        problems.push(format!("foreign key: {table} row {rowid} -> {parent}"));
    }
    for item in array_field(input, "fts")? {
        let item = object(item)?;
        if let Some(error) = item.get("error").and_then(Value::as_str) {
            let name = item.get("name").and_then(Value::as_str).unwrap_or("");
            problems.push(format!("{name}: {error}"));
        }
    }
    Ok(Value::Array(
        problems.into_iter().map(Value::String).collect(),
    ))
}

fn op_attachment_decision_error(input: &Map<String, Value>) -> Result<Value, String> {
    let decision = input
        .get("d")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    if let Some(key) = decision.get("k").and_then(Value::as_str) {
        let value = decision.get("v").cloned().unwrap_or(Value::Null);
        let rendered = match value {
            Value::String(text) => text,
            Value::Number(number) => number.to_string(),
            Value::Bool(flag) => flag.to_string(),
            Value::Null => "null".to_string(),
            _ => "[object Object]".to_string(),
        };
        let message = match key {
            "error.backend.attachBetween" => format!("Attach between 1 and {rendered} files."),
            "error.backend.attachmentNotFile" => format!("Attachment is not a file: {rendered}"),
            "error.attachment.emptyFile" => format!(
                "{rendered} is empty or OpenBot cannot read it. Save the file again, then attach it again."
            ),
            "error.attachment.namedFileTooLarge" => {
                format!("{rendered} is larger than the 100 MB limit.")
            }
            "error.attachment.totalTooLarge" => {
                "Attachments exceed the 250 MB total limit.".to_string()
            }
            "error.backend.attachmentNotRegularFile" => {
                format!("Only regular files can be attached: {rendered}")
            }
            "error.backend.generatedImageTooLarge" => {
                "Generated image exceeds the 100 MB limit.".to_string()
            }
            "error.backend.generatedVideoTooLarge" => {
                "Generated video exceeds the 100 MB limit.".to_string()
            }
            "error.backend.attachmentCopyFailed" => {
                format!("OpenBot could not copy {rendered}.")
            }
            other => other.to_string(),
        };
        return Ok(Value::String(message));
    }
    match decision.get("t").and_then(Value::as_str) {
        Some(text) => Ok(Value::String(text.to_string())),
        None => Ok(Value::Null),
    }
}

struct SeedColumn {
    name: String,
    type_upper: String,
    not_null: bool,
}

struct SeedForeignKey {
    parent: String,
    from: Vec<String>,
    to: Vec<Option<String>>,
}

struct SeedParent {
    rows: Vec<Value>,
    info: Vec<Map<String, Value>>,
}

fn seed_utf16_len(text: &str) -> usize {
    text.chars().map(char::len_utf16).sum()
}

fn seed_utf16_slice(text: &str, end: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().take(end).collect();
    String::from_utf16_lossy(&units)
}

fn seed_utf16_slice_from(text: &str, start: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().collect();
    let from = start.min(units.len());
    String::from_utf16_lossy(&units[from..])
}

fn seed_generic_value(
    name: &str,
    type_upper: &str,
    row: i64,
    enum_shift: i64,
    constraint: Option<&Map<String, Value>>,
) -> Value {
    if let Some(values) = constraint
        .and_then(|record| record.get("enumValues"))
        .and_then(Value::as_array)
    {
        if !values.is_empty() {
            let index = (row + enum_shift).rem_euclid(values.len() as i64) as usize;
            return values.get(index).cloned().unwrap_or(Value::Null);
        }
    }
    if type_upper.contains("INT") {
        return Value::from(row + 1);
    }
    if type_upper.contains("REAL") || type_upper.contains("FLOA") || type_upper.contains("DOUB") {
        return Value::from(row as f64 + 0.5);
    }
    if type_upper.contains("BLOB") {
        return json!({ "__blob": [row as u8, 255, 0] });
    }
    let is_json = constraint
        .and_then(|record| record.get("json"))
        .and_then(Value::as_bool)
        == Some(true)
        || name.ends_with("_json");
    if is_json {
        let payload = json!({
            "seed": format!("{name}-{row}"),
            "text": "\u{754c} \"quoted\" \\ end",
            "nested": { "row": row },
        });
        return Value::String(payload.to_string());
    }
    if name.ends_with("_on") {
        return Value::String(format!("2026-0{}-15", row + 1));
    }
    if name == "currency" {
        let currencies = ["EUR", "USD", "PLN"];
        let picked = currencies[row.rem_euclid(3) as usize];
        return Value::String(picked.to_string());
    }
    let suffix_words = ["at", "until", "for"];
    if suffix_words
        .iter()
        .any(|word| name == *word || name.ends_with(&format!("_{word}")))
    {
        return Value::String(format!("2026-0{}-15T08:0{}:00.000Z", row + 1, row));
    }
    let readable_words = [
        "text",
        "title",
        "body",
        "content",
        "summary",
        "description",
        "notes",
        "prompt",
    ];
    let readable = readable_words
        .iter()
        .any(|word| name == *word || name.ends_with(&format!("_{word}")));
    let base = if readable {
        format!("{name}-{row} \u{754c} \"quoted\" 'single'")
    } else {
        format!("{name}-{row}")
    };
    if let Some(length) = constraint
        .and_then(|record| record.get("exactLength"))
        .and_then(Value::as_i64)
    {
        let target = length.max(0) as usize;
        let suffix = format!("-{row}");
        let head_len = target.saturating_sub(seed_utf16_len(&suffix));
        let fitted = format!("{}{}", seed_utf16_slice(name, head_len), suffix);
        let fitted = seed_utf16_slice_from(&fitted, seed_utf16_len(&fitted).saturating_sub(target));
        let padded = if seed_utf16_len(&fitted) < target {
            format!("{}{}", "x".repeat(target - seed_utf16_len(&fitted)), fitted)
        } else {
            fitted
        };
        return Value::String(padded);
    }
    if let Some(max_length) = constraint
        .and_then(|record| record.get("maxLength"))
        .and_then(Value::as_i64)
    {
        if seed_utf16_len(&base) as i64 > max_length {
            let target = max_length.max(0) as usize;
            let suffix = format!("-{row}");
            let head_len = target.saturating_sub(seed_utf16_len(&suffix));
            let fitted = format!("{}{}", seed_utf16_slice(name, head_len), suffix);
            let fitted =
                seed_utf16_slice_from(&fitted, seed_utf16_len(&fitted).saturating_sub(target));
            return Value::String(fitted);
        }
    }
    Value::String(base)
}

fn seed_parent_pk_columns(parent: &SeedParent) -> Vec<String> {
    let mut entries: Vec<(i64, String)> = parent
        .info
        .iter()
        .filter_map(|row| {
            let pk = row.get("pk").and_then(Value::as_f64).unwrap_or(0.0) as i64;
            if pk <= 0 {
                return None;
            }
            let name = row.get("name").and_then(Value::as_str)?.to_string();
            Some((pk, name))
        })
        .collect();
    entries.sort_by_key(|(pk, _)| *pk);
    entries.into_iter().map(|(_, name)| name).collect()
}

fn seed_fill_foreign_key(
    table: &str,
    fk: &SeedForeignKey,
    values: &mut Map<String, Value>,
    columns: &[SeedColumn],
    filled: &std::collections::HashSet<String>,
    parents: &std::collections::HashMap<String, SeedParent>,
    row_index: i64,
) {
    if fk
        .from
        .iter()
        .any(|column| matches!(values.get(column), Some(Value::Null)))
    {
        return;
    }
    let null_target = fk.to.iter().any(Option::is_none);
    let parent_columns: Vec<String> = if null_target {
        parents
            .get(&fk.parent)
            .map(seed_parent_pk_columns)
            .unwrap_or_default()
    } else {
        fk.to.iter().filter_map(|item| item.clone()).collect()
    };
    let self_parent = fk.parent == table;
    if self_parent {
        let nullable = fk.from.iter().all(|column| {
            columns
                .iter()
                .find(|info| info.name.as_str() == column.as_str())
                .map(|info| !info.not_null)
                .unwrap_or(true)
        });
        for (index, column) in fk.from.iter().enumerate() {
            let value = if nullable {
                Value::Null
            } else {
                parent_columns
                    .get(index)
                    .and_then(|key| values.get(key))
                    .cloned()
                    .unwrap_or(Value::Null)
            };
            values.insert(column.clone(), value);
        }
        return;
    }
    let Some(parent) = parents.get(&fk.parent) else {
        for column in &fk.from {
            values.insert(column.clone(), Value::Null);
        }
        return;
    };
    let matching: Vec<&Value> = parent
        .rows
        .iter()
        .filter(|candidate| {
            candidate.as_object().is_some_and(|record| {
                fk.from.iter().enumerate().all(|(index, column)| {
                    if !filled.contains(column) {
                        return true;
                    }
                    let key = parent_columns.get(index).cloned().unwrap_or_default();
                    record.get(&key).cloned().unwrap_or(Value::Null)
                        == values.get(column).cloned().unwrap_or(Value::Null)
                })
            })
        })
        .collect();
    let divisor = (matching.len() as i64).max(1);
    let parent = matching.get(row_index.rem_euclid(divisor) as usize);
    for (index, column) in fk.from.iter().enumerate() {
        let key = parent_columns.get(index).cloned().unwrap_or_default();
        let candidate = parent
            .and_then(|value| value.as_object())
            .and_then(|record| record.get(&key))
            .cloned()
            .unwrap_or(Value::Null);
        let assigned = match candidate {
            Value::String(_) | Value::Number(_) => candidate,
            _ => Value::Null,
        };
        values.insert(column.clone(), assigned);
    }
}

fn op_migration_seed_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let table = text_field(input, "table")?;
    let raw_columns = array_field(input, "columns")?;
    let mut columns: Vec<SeedColumn> = Vec::new();
    for row in raw_columns {
        let row = object(row)?;
        let hidden = row.get("hidden").and_then(Value::as_f64).unwrap_or(0.0);
        if hidden != 0.0 {
            continue;
        }
        let name = required_text(row, "name")?;
        let type_upper = required_text(row, "type")?.to_uppercase();
        let not_null_value = row.get("notnull").and_then(Value::as_f64) == Some(1.0);
        let pk = row.get("pk").and_then(Value::as_f64).unwrap_or(0.0);
        columns.push(SeedColumn {
            name,
            type_upper,
            not_null: not_null_value || pk > 0.0,
        });
    }
    let constraints: Map<String, Value> = match input.get("constraints").and_then(Value::as_str) {
        Some(raw) => serde_json::from_str::<Value>(raw)
            .ok()
            .and_then(|value| value.as_object().cloned())
            .unwrap_or_default(),
        None => Map::new(),
    };
    let mut foreign_keys: Vec<SeedForeignKey> = Vec::new();
    let mut foreign_key_ids: Vec<f64> = Vec::new();
    if let Some(raw_fks) = input.get("foreignKeys").and_then(Value::as_array) {
        for row in raw_fks {
            let row = row.as_object().ok_or_else(invalid)?;
            let id = row.get("id").and_then(Value::as_f64).ok_or_else(invalid)?;
            let position = foreign_key_ids.iter().position(|known| *known == id);
            let index = match position {
                Some(index) => index,
                None => {
                    foreign_key_ids.push(id);
                    foreign_keys.push(SeedForeignKey {
                        parent: String::new(),
                        from: Vec::new(),
                        to: Vec::new(),
                    });
                    foreign_keys.len() - 1
                }
            };
            let group = &mut foreign_keys[index];
            if group.parent.is_empty() {
                group.parent = required_text(row, "table")?;
            }
            group.from.push(required_text(row, "from")?);
            let to = match row.get("to") {
                Some(Value::String(text)) => Some(text.clone()),
                Some(Value::Number(number)) => Some(number.to_string()),
                None | Some(Value::Null) => None,
                _ => None,
            };
            group.to.push(to);
        }
    }
    let mut parents: std::collections::HashMap<String, SeedParent> =
        std::collections::HashMap::new();
    if let Some(raw_parents) = input.get("parents").and_then(Value::as_object) {
        for (name, data) in raw_parents {
            let data = data.as_object().ok_or_else(invalid)?;
            let rows = data
                .get("rows")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let info = data
                .get("info")
                .and_then(Value::as_array)
                .map(|rows| {
                    rows.iter()
                        .filter_map(Value::as_object)
                        .cloned()
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            parents.insert(name.clone(), SeedParent { rows, info });
        }
    }
    let specials = input
        .get("specials")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let count = specials.len();
    let mut plans: Vec<(usize, Map<String, Value>)> = Vec::new();
    for row_index in 0..count {
        for variant in ["first row", "never", "always"] {
            for shift in 0..4i64 {
                let mut values: Map<String, Value> = Map::new();
                for column in &columns {
                    let null_allowed = !column.not_null
                        && (variant == "always" || (variant == "first row" && row_index == 0));
                    let value = if null_allowed {
                        Value::Null
                    } else {
                        let constraint = constraints.get(&column.name).and_then(Value::as_object);
                        seed_generic_value(
                            &column.name,
                            &column.type_upper,
                            row_index as i64,
                            shift,
                            constraint,
                        )
                    };
                    values.insert(column.name.clone(), value);
                }
                let mut filled: std::collections::HashSet<String> =
                    std::collections::HashSet::new();
                let mut parent_counts: std::collections::HashMap<String, i64> =
                    std::collections::HashMap::new();
                for fk in &foreign_keys {
                    let counter = parent_counts.entry(fk.parent.clone()).or_insert(0);
                    let row_value = row_index as i64 + *counter;
                    seed_fill_foreign_key(
                        table,
                        fk,
                        &mut values,
                        &columns,
                        &filled,
                        &parents,
                        row_value,
                    );
                    *counter += 1;
                    for column in &fk.from {
                        filled.insert(column.clone());
                    }
                }
                plans.push((row_index, values));
            }
        }
    }
    let specials_override: Vec<Map<String, Value>> = specials
        .iter()
        .map(|value| value.as_object().cloned().unwrap_or_default())
        .collect();
    let mut rows: Vec<Value> = Vec::new();
    for (row_index, values) in plans {
        let special = specials_override.get(row_index);
        let mut ordered: Vec<Value> = Vec::with_capacity(columns.len());
        for column in &columns {
            let special_value = special.and_then(|map| map.get(&column.name));
            let value = match special_value {
                Some(Value::String(_)) | Some(Value::Number(_)) | Some(Value::Null) => {
                    special_value.cloned().unwrap_or(Value::Null)
                }
                _ => values.get(&column.name).cloned().unwrap_or(Value::Null),
            };
            ordered.push(value);
        }
        rows.push(json!({ "row": row_index, "values": ordered }));
    }
    let mut out = Map::new();
    out.insert(
        "columns".to_string(),
        Value::Array(
            columns
                .into_iter()
                .map(|column| Value::String(column.name))
                .collect(),
        ),
    );
    out.insert("count".to_string(), json!(count));
    out.insert("rows".to_string(), Value::Array(rows));
    Ok(Value::Object(out))
}

fn migration_js_slice_range(len: usize, start: f64, end: Option<f64>) -> (usize, usize) {
    let convert = |value: f64| -> usize {
        if value.is_nan() || value == 0.0 {
            0
        } else if value < 0.0 {
            ((len as f64) + value.trunc()).max(0.0) as usize
        } else {
            (value.trunc() as usize).min(len)
        }
    };
    let from = convert(start);
    let to = match end {
        Some(value) => convert(value),
        None => len,
    };
    (from.min(len), to.min(len))
}

fn migration_apply_changes(base: &[Value], changes: &[Value]) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for change in changes {
        if let Some(pair) = change.as_array() {
            if pair.len() == 2 {
                let start = pair[0].as_f64().unwrap_or(0.0);
                let end = pair[1].as_f64();
                let (from, to) = migration_js_slice_range(base.len(), start, end);
                if from < to {
                    out.extend(base[from..to].iter().cloned());
                }
                continue;
            }
        }
        out.push(change.clone());
    }
    out
}

fn op_migration_released_cases(input: &Map<String, Value>) -> Result<Value, String> {
    let data = input
        .get("data")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let statements = data
        .get("statements")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let releases = data
        .get("releases")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut previous: [(Vec<Value>, Vec<Value>); 2] =
        [(Vec::new(), Vec::new()), (Vec::new(), Vec::new())];
    let mut cases: Vec<Value> = Vec::new();
    let read_kind = |kind_index: usize,
                     changes: Option<&Value>,
                     previous: &[(Vec<Value>, Vec<Value>); 2]|
     -> (Vec<Value>, Vec<Value>) {
        let changes = changes.and_then(Value::as_object);
        let migrations = changes
            .and_then(|entry| entry.get("migrations"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let objects = changes
            .and_then(|entry| entry.get("objects"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        (
            migration_apply_changes(&previous[kind_index].0, &migrations),
            migration_apply_changes(&previous[kind_index].1, &objects),
        )
    };
    for release in &releases {
        let tag = release.get("tag").and_then(Value::as_str).unwrap_or("");
        let new_install = read_kind(0, release.get("newInstall"), &previous);
        let upgraded_value = release.get("upgraded").filter(|value| !value.is_null());
        let upgraded = upgraded_value.map(|value| read_kind(1, Some(value), &previous));
        previous = [
            (new_install.0.clone(), new_install.1.clone()),
            match &upgraded {
                Some(pair) => (pair.0.clone(), pair.1.clone()),
                None => (new_install.0.clone(), new_install.1.clone()),
            },
        ];
        let mut kinds: Vec<(&str, &(Vec<Value>, Vec<Value>))> = vec![("new install", &new_install)];
        if let Some(pair) = &upgraded {
            kinds.push(("upgraded through every release", pair));
        }
        for (kind, schema) in kinds {
            let last = schema
                .0
                .last()
                .map(|value| value.to_string())
                .unwrap_or_else(|| "undefined".to_string());
            let mut sqls: Vec<Value> = Vec::new();
            for object in &schema.1 {
                let hash = object.as_str().unwrap_or("");
                match statements.get(hash) {
                    Some(sql) => sqls.push(sql.clone()),
                    None => {
                        let mut out = Map::new();
                        out.insert("error".to_string(), Value::String(hash.to_string()));
                        return Ok(Value::Object(out));
                    }
                }
            }
            let mut case = Map::new();
            case.insert(
                "name".to_string(),
                Value::String(format!("{tag} {kind} (schema {last})")),
            );
            case.insert("migrations".to_string(), Value::Array(schema.0.clone()));
            case.insert("statements".to_string(), Value::Array(sqls));
            cases.push(Value::Object(case));
        }
    }
    let mut out = Map::new();
    out.insert("cases".to_string(), Value::Array(cases));
    Ok(Value::Object(out))
}

fn op_mailbox_projection_steps(input: &Map<String, Value>) -> Result<Value, String> {
    let steps = input
        .get("steps")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut out: Vec<Value> = Vec::with_capacity(steps.len());
    for step in steps {
        let parts = step.as_array().ok_or_else(invalid)?;
        let Some(first) = parts.first() else {
            return Err(invalid());
        };
        let name = first.as_str().ok_or_else(invalid)?;
        if name == "messageUpsert" || name == "deliveryUpsert" {
            let Some(index) = parts.get(1).and_then(Value::as_f64) else {
                return Err(invalid());
            };
            if index < 0.0 || index.fract() != 0.0 {
                return Err(invalid());
            }
            out.push(
                json!({ "k": if name == "messageUpsert" { 0 } else { 1 }, "i": index as i64 }),
            );
            continue;
        }
        if !matches!(
            name,
            "messageDelete"
                | "deliveryDelete"
                | "queueUpsert"
                | "queueStateDelete"
                | "reactionUpsert"
                | "reactionDelete"
                | "attachmentUpsert"
                | "attachmentDelete"
                | "idempotencyUpsert"
                | "idempotencyDelete"
        ) {
            return Err(invalid());
        }
        let mut args: Vec<Value> = Vec::new();
        for arg in parts.iter().skip(1) {
            if !(arg.is_string() || arg.is_number()) {
                return Err(invalid());
            }
            args.push(arg.clone());
        }
        out.push(json!({ "k": 2, "n": name, "a": args }));
    }
    Ok(Value::Array(out))
}

fn op_migration_table_shapes(input: &Map<String, Value>) -> Result<Value, String> {
    let tables = array_field(input, "tables")?;
    let mut shapes = Map::new();
    for table_value in tables {
        let table = object(table_value)?;
        let name = table.get("name").and_then(Value::as_str).unwrap_or("");
        let columns: Vec<Value> = table
            .get("columns")
            .and_then(Value::as_array)
            .map(|rows| {
                rows.iter()
                    .filter_map(Value::as_object)
                    .map(|row| {
                        json!({
                            "name": row.get("name").cloned().unwrap_or(Value::Null),
                            "type": row.get("type").cloned().unwrap_or(Value::Null),
                            "notNull": row.get("notnull").cloned().unwrap_or(Value::Null),
                            "default": match row.get("dflt_value") {
                                Some(Value::String(text)) => Value::String(text.clone()),
                                _ => Value::Null,
                            },
                            "primaryKey": row.get("pk").cloned().unwrap_or(Value::Null),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut indexes: Vec<Value> = table
            .get("indexes")
            .and_then(Value::as_array)
            .map(|rows| {
                rows.iter()
                    .filter_map(Value::as_object)
                    .map(|row| {
                        let xinfo: Vec<Value> = row
                            .get("xinfo")
                            .and_then(Value::as_array)
                            .map(|columns_rows| {
                                columns_rows
                                    .iter()
                                    .filter_map(Value::as_object)
                                    .map(|column| {
                                        json!({
                                            "name": match column.get("name") {
                                                Some(Value::String(text)) => Value::String(text.clone()),
                                                _ => Value::Null,
                                            },
                                            "descending": column.get("desc").cloned().unwrap_or(Value::Null),
                                            "key": column.get("key").cloned().unwrap_or(Value::Null),
                                        })
                                    })
                                    .collect()
                            })
                            .unwrap_or_default();
                        json!({
                            "name": row.get("name").cloned().unwrap_or(Value::Null),
                            "unique": row.get("unique").cloned().unwrap_or(Value::Null),
                            "origin": row.get("origin").cloned().unwrap_or(Value::Null),
                            "partial": row.get("partial").cloned().unwrap_or(Value::Null),
                            "columns": xinfo,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        indexes.sort_by(|left, right| {
            let left_name = left.get("name").and_then(Value::as_str).unwrap_or("");
            let right_name = right.get("name").and_then(Value::as_str).unwrap_or("");
            left_name.cmp(right_name)
        });
        let foreign_keys: Vec<Value> = table
            .get("foreignKeys")
            .and_then(Value::as_array)
            .map(|rows| {
                rows.iter()
                    .filter_map(Value::as_object)
                    .map(|row| {
                        json!({
                            "table": row.get("table").cloned().unwrap_or(Value::Null),
                            "from": match row.get("from") {
                                Some(Value::String(text)) => Value::String(text.clone()),
                                _ => Value::Null,
                            },
                            "to": match row.get("to") {
                                Some(Value::String(text)) => Value::String(text.clone()),
                                _ => Value::Null,
                            },
                            "onUpdate": row.get("on_update").cloned().unwrap_or(Value::Null),
                            "onDelete": row.get("on_delete").cloned().unwrap_or(Value::Null),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        shapes.insert(
            name.to_string(),
            json!({
                "columns": columns,
                "indexes": indexes,
                "foreignKeys": foreign_keys,
            }),
        );
    }
    Ok(Value::Object(shapes))
}

fn op_migration_foreign_key_order(input: &Map<String, Value>) -> Result<Value, String> {
    let tables: Vec<String> = array_field(input, "tables")?
        .iter()
        .filter_map(|item| item.as_str().map(str::to_string))
        .collect();
    let parents = input.get("parents").and_then(Value::as_object);
    let mut ordered: Vec<String> = Vec::new();
    let mut visiting: Vec<String> = Vec::new();
    fn visit(
        table: &str,
        tables: &[String],
        parents: Option<&Map<String, Value>>,
        ordered: &mut Vec<String>,
        visiting: &mut Vec<String>,
    ) {
        if ordered.iter().any(|known| known == table) || visiting.iter().any(|known| known == table)
        {
            return;
        }
        visiting.push(table.to_string());
        if let Some(list) = parents
            .and_then(|map| map.get(table))
            .and_then(Value::as_array)
        {
            for parent in list.iter().filter_map(Value::as_str) {
                if parent != table && tables.iter().any(|known| known == parent) {
                    visit(parent, tables, parents, ordered, visiting);
                }
            }
        }
        visiting.retain(|known| known != table);
        ordered.push(table.to_string());
    }
    for table in &tables {
        visit(table, &tables, parents, &mut ordered, &mut visiting);
    }
    Ok(Value::Array(
        ordered.into_iter().map(Value::String).collect(),
    ))
}

fn op_migration_declarations(input: &Map<String, Value>) -> Result<Value, String> {
    let rows = array_field(input, "rows")?;
    let tokens = array_field(input, "tokens")?;
    let mut out: Vec<Value> = Vec::with_capacity(rows.len());
    for (index, row) in rows.iter().enumerate() {
        let row = object(row)?;
        let mut declaration = Map::new();
        declaration.insert(
            "type".to_string(),
            row.get("type").cloned().unwrap_or(Value::Null),
        );
        declaration.insert(
            "name".to_string(),
            row.get("name").cloned().unwrap_or(Value::Null),
        );
        declaration.insert(
            "table".to_string(),
            row.get("tbl_name").cloned().unwrap_or(Value::Null),
        );
        declaration.insert(
            "sql".to_string(),
            tokens.get(index).cloned().unwrap_or(Value::Null),
        );
        out.push(Value::Object(declaration));
    }
    Ok(Value::Array(out))
}

fn op_conversation_upsert_provider_prepared(input: &Map<String, Value>) -> Result<Value, String> {
    let source = input
        .get("input")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let id = text_field(input, "id")?;
    let now = text_field(input, "now")?;
    let event_type = source
        .get("eventType")
        .and_then(Value::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| "provider-history.message-imported".to_string());
    let command_id = match source.get("commandId").and_then(Value::as_str) {
        Some(text) => text.to_string(),
        None => format!("conversation:{event_type}:{id}"),
    };
    let mut prepared = Map::new();
    prepared.insert(
        "agentId".to_string(),
        source.get("agentId").cloned().unwrap_or(Value::Null),
    );
    prepared.insert(
        "threadId".to_string(),
        source.get("threadId").cloned().unwrap_or(Value::Null),
    );
    prepared.insert(
        "activeTurnId".to_string(),
        match source.get("activeTurnId") {
            None | Some(Value::Null) => Value::Null,
            Some(value) => value.clone(),
        },
    );
    prepared.insert(
        "hasActiveTurnId".to_string(),
        Value::Bool(source.contains_key("activeTurnId")),
    );
    prepared.insert(
        "message".to_string(),
        source.get("message").cloned().unwrap_or(Value::Null),
    );
    prepared.insert("eventType".to_string(), Value::String(event_type));
    if let Some(detail) = source.get("detail") {
        prepared.insert("detail".to_string(), detail.clone());
    }
    prepared.insert("commandId".to_string(), Value::String(command_id.clone()));
    prepared.insert("now".to_string(), Value::String(now.to_string()));
    let mut fallback: Map<String, Value> = source.clone();
    fallback.insert("commandId".to_string(), Value::String(command_id));
    let mut out = Map::new();
    out.insert("prepared".to_string(), Value::Object(prepared));
    out.insert("fallback".to_string(), Value::Object(fallback));
    Ok(Value::Object(out))
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    let payload = op.strip_prefix("databaseLogic.").ok_or_else(invalid)?;
    let value = match payload {
        "migrationExpectedRowsUpgrade" => op_migration_expected_rows_upgrade(input)?,
        "migrationSeedSpecials" => op_migration_seed_specials(input)?,
        "mailboxChangesWire" => op_mailbox_changes_wire(input)?,
        "mailboxState" => op_mailbox_state(input)?,
        "mailboxStatements" => op_mailbox_statements(input)?,
        "mailboxProjectionRequest" => op_mailbox_projection_request(input)?,
        "providerHistoryCursorJson" => op_provider_history_cursor_json(input)?,
        "providerHistoryCompactedItemJson" => op_provider_history_compacted_item_json(input)?,
        "providerHistoryImportRow" => op_provider_history_import_row(input)?,
        "providerHistoryStagingKeys" => op_provider_history_staging_keys(input)?,
        "migrationSortedRows" => op_migration_sorted_rows(input)?,
        "migrationHealthProblems" => op_migration_health_problems(input)?,
        "migrationReleasedCases" => op_migration_released_cases(input)?,
        "migrationTableShapes" => op_migration_table_shapes(input)?,
        "migrationForeignKeyOrder" => op_migration_foreign_key_order(input)?,
        "migrationDeclarations" => op_migration_declarations(input)?,
        "mailboxProjectionSteps" => op_mailbox_projection_steps(input)?,
        "migrationSeedPlan" => op_migration_seed_plan(input)?,
        "attachmentDecisionError" => op_attachment_decision_error(input)?,
        "conversationAppendMeta" => op_conversation_append_meta(input)?,
        "conversationPersistChangesMeta" => op_conversation_persist_changes_meta(input)?,
        "conversationDeleteThreadPrepared" => op_conversation_delete_thread_prepared(input)?,
        "conversationUpsertProviderMeta" => op_conversation_upsert_provider_meta(input)?,
        "conversationUpsertProviderPrepared" => op_conversation_upsert_provider_prepared(input)?,
        _ => return Err(invalid()),
    };
    value_result(value)
}
