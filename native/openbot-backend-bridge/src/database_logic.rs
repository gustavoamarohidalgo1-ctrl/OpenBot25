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

fn required_text(row: &Map<String, Value>, key: &str) -> Result<String, String> {
    row.get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(invalid)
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

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    let payload = op.strip_prefix("databaseLogic.").ok_or_else(invalid)?;
    let value = match payload {
        "migrationExpectedRowsUpgrade" => op_migration_expected_rows_upgrade(input)?,
        "migrationSeedSpecials" => op_migration_seed_specials(input)?,
        "migrationSortedRows" => op_migration_sorted_rows(input)?,
        "migrationHealthProblems" => op_migration_health_problems(input)?,
        "migrationReleasedCases" => op_migration_released_cases(input)?,
        "migrationTableShapes" => op_migration_table_shapes(input)?,
        "migrationForeignKeyOrder" => op_migration_foreign_key_order(input)?,
        "migrationDeclarations" => op_migration_declarations(input)?,
        "migrationSeedPlan" => op_migration_seed_plan(input)?,
        "attachmentDecisionError" => op_attachment_decision_error(input)?,
        _ => return Err(invalid()),
    };
    value_result(value)
}
