use serde_json::{Map, Value, json};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    Ok(json!({ "value": value }))
}

fn object(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
}

fn object_field<'a>(
    input: &'a Map<String, Value>,
    key: &str,
) -> Result<&'a Map<String, Value>, String> {
    input
        .get(key)
        .and_then(Value::as_object)
        .ok_or_else(invalid)
}

fn array_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a Vec<Value>, String> {
    input.get(key).and_then(Value::as_array).ok_or_else(invalid)
}

fn text_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    input.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn bool_field(input: &Map<String, Value>, key: &str) -> Result<bool, String> {
    input.get(key).and_then(Value::as_bool).ok_or_else(invalid)
}

fn flag(input: &Map<String, Value>, key: &str) -> bool {
    input.get(key) == Some(&Value::Bool(true))
}

fn clone_or_null(value: Option<&Value>) -> Value {
    value.cloned().unwrap_or(Value::Null)
}

fn value_of(response: Value) -> Result<Value, String> {
    response.get("value").cloned().ok_or_else(invalid)
}

fn delegate(
    run: fn(Value) -> Result<Value, String>,
    prefix: &str,
    suffix: &str,
    fields: &Map<String, Value>,
) -> Result<Value, String> {
    let mut request = fields.clone();
    request.insert(
        "op".to_string(),
        Value::String(format!("{prefix}.{suffix}")),
    );
    value_of(run(Value::Object(request))?)
}

fn orchestration(suffix: &str, fields: &Map<String, Value>) -> Result<Value, String> {
    delegate(
        crate::orchestration_flow::run,
        "orchestrationFlow",
        suffix,
        fields,
    )
}

fn string_list_value(value: &Value) -> Result<Vec<Value>, String> {
    let items = value.as_array().ok_or_else(invalid)?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        out.push(Value::String(
            item.as_str().ok_or_else(invalid)?.to_string(),
        ));
    }
    Ok(out)
}

fn slice_utf16(text: &str, limit: usize) -> Result<String, String> {
    let mut units: Vec<u16> = text.encode_utf16().take(limit).collect();
    if matches!(units.last(), Some(0xd800..=0xdbff)) {
        units.pop();
    }
    std::char::decode_utf16(units.iter().copied())
        .collect::<Result<String, _>>()
        .map_err(|_| invalid())
}

fn b64url_encode(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::new();
    for chunk in data.chunks(3) {
        let first = u32::from(chunk[0]);
        let second = u32::from(*chunk.get(1).unwrap_or(&0));
        let third = u32::from(*chunk.get(2).unwrap_or(&0));
        let combined = (first << 16) | (second << 8) | third;
        out.push(ALPHABET[(combined >> 18) as usize & 63] as char);
        out.push(ALPHABET[(combined >> 12) as usize & 63] as char);
        if chunk.len() > 1 {
            out.push(ALPHABET[(combined >> 6) as usize & 63] as char);
        }
        if chunk.len() > 2 {
            out.push(ALPHABET[combined as usize & 63] as char);
        }
    }
    out
}

fn op_media_catalog_distinct_entries(input: &Map<String, Value>) -> Result<Value, String> {
    let entries = array_field(input, "e")?;
    let mut parsed = Vec::with_capacity(entries.len());
    for entry in entries {
        let model = object_field(object(entry)?, "model")?;
        let name = text_field(model, "name")?;
        let provider_model = match model.get("providerModel") {
            Some(Value::String(text)) => text.clone(),
            None | Some(Value::Null) => "undefined".to_string(),
            Some(_) => return Err(invalid()),
        };
        parsed.push((name.to_string(), provider_model));
    }
    let mut out = Vec::with_capacity(entries.len());
    for (index, entry) in entries.iter().enumerate() {
        let (name, provider_model) = &parsed[index];
        let count = parsed.iter().filter(|(other, _)| other == name).count();
        let resolved = if count > 1 {
            slice_utf16(&format!("{name} · {provider_model}"), 160)?
        } else {
            name.clone()
        };
        let mut copy = entry.clone();
        if let Value::Object(map) = &mut copy
            && let Some(Value::Object(model)) = map.get_mut("model")
        {
            model.insert("name".to_string(), Value::String(resolved));
        }
        out.push(copy);
    }
    Ok(Value::Array(out))
}

fn media_specs(model: &Map<String, Value>, request: &Map<String, Value>) -> Result<Value, String> {
    let kind = text_field(request, "k")?;
    let request_aspect = text_field(request, "a")?;
    let video_aspects = ["1:1", "4:3", "16:9", "9:16"];
    let image_aspects = ["1:1", "4:3", "16:9", "9:16", "4:5", "5:4"];
    let default_aspects: Vec<Value> = if kind == "video" {
        video_aspects
            .iter()
            .map(|value| Value::String((*value).to_string()))
            .collect()
    } else {
        image_aspects
            .iter()
            .map(|value| Value::String((*value).to_string()))
            .collect()
    };
    let aspects = model
        .get("aspects")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or(default_aspects);
    let aspect = aspects
        .iter()
        .find(|value| value.as_str() == Some(request_aspect))
        .cloned()
        .or_else(|| aspects.first().cloned())
        .unwrap_or_else(|| Value::String("1:1".to_string()));
    let default_durations = vec![json!(6), json!(10)];
    let durations = model
        .get("durations")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or(default_durations);
    let asked = match request.get("d").and_then(Value::as_f64) {
        Some(value) => value,
        None => model
            .get("defaultDuration")
            .and_then(Value::as_f64)
            .unwrap_or(6.0),
    };
    let mut duration = durations.first().cloned().unwrap_or_else(|| json!(6));
    let mut best_distance = (duration.as_f64().unwrap_or(6.0) - asked).abs();
    for value in durations.iter().skip(1) {
        let distance = (value.as_f64().unwrap_or(6.0) - asked).abs();
        if distance < best_distance {
            duration = value.clone();
            best_distance = distance;
        }
    }
    let default_resolutions: Vec<Value> = if kind == "video" {
        vec![
            Value::String("480p".to_string()),
            Value::String("720p".to_string()),
        ]
    } else {
        Vec::new()
    };
    let resolutions = model
        .get("resolutions")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or(default_resolutions);
    let preferred = request
        .get("r")
        .and_then(Value::as_str)
        .unwrap_or("720p")
        .to_lowercase();
    let resolution = resolutions
        .iter()
        .find(|value| {
            value
                .as_str()
                .is_some_and(|text| text.to_lowercase() == preferred)
        })
        .cloned()
        .or_else(|| resolutions.first().cloned())
        .unwrap_or(Value::Null);
    let transparent = kind == "image"
        && model.get("transparent") == Some(&Value::Bool(true))
        && flag(request, "t");
    let mut options_out = Vec::new();
    if let Some(options) = model.get("options").and_then(Value::as_array)
        && !options.is_empty()
        && let Some(chosen_items) = request.get("o").and_then(Value::as_array)
        && !chosen_items.is_empty()
    {
        let mut chosen = Map::new();
        for item in chosen_items {
            if let Some(record) = item.as_object()
                && let Some(name) = record.get("name").and_then(Value::as_str)
            {
                chosen.insert(
                    name.to_string(),
                    record.get("value").cloned().unwrap_or(Value::Null),
                );
            }
        }
        for option in options {
            let Some(record) = option.as_object() else {
                continue;
            };
            let Some(name) = record.get("name").and_then(Value::as_str) else {
                continue;
            };
            let Some(value) = chosen.get(name).and_then(Value::as_str) else {
                continue;
            };
            let allowed = record
                .get("values")
                .and_then(Value::as_array)
                .is_some_and(|values| values.iter().any(|item| item.as_str() == Some(value)));
            if allowed {
                options_out.push(json!({ "name": name, "value": value }));
            }
        }
    }
    Ok(json!({
        "aspect": aspect,
        "duration": duration,
        "resolution": resolution,
        "transparent": transparent,
        "size": Value::Null,
        "options": options_out,
    }))
}

fn op_media_catalog_price_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let url = text_field(input, "u")?;
    let model = object_field(input, "m")?;
    let request = object_field(input, "r")?;
    let specs = media_specs(model, request)?;
    let specs_object = object(&specs)?;
    let model_id = text_field(model, "id")?;
    let provider_model = match model.get("providerModel") {
        Some(Value::String(text)) => text.clone(),
        _ => model_id.to_string(),
    };
    let kind = text_field(request, "k")?;
    let key = serde_json::to_string(&json!([
        url,
        model_id,
        kind,
        specs_object.get("aspect").cloned().unwrap_or(Value::Null),
        specs_object.get("duration").cloned().unwrap_or(Value::Null),
        specs_object
            .get("resolution")
            .cloned()
            .unwrap_or(Value::Null),
        specs_object
            .get("transparent")
            .cloned()
            .unwrap_or(Value::Null),
        specs_object.get("options").cloned().unwrap_or(Value::Null),
    ]))
    .map_err(|_| invalid())?;
    Ok(json!({
        "m": provider_model,
        "s": specs,
        "k": key,
    }))
}

fn op_conversation_marker_filter(input: &Map<String, Value>) -> Result<Value, String> {
    let mut parts =
        vec!["AND COALESCE(item_type, '') NOT IN ('agent_welcome', 'channel_resume')".to_string()];
    if flag(input, "a") {
        parts.push(
            "AND COALESCE(item_type, '') NOT LIKE 'skill-event:%' AND COALESCE(item_type, '') NOT LIKE 'routine-event:%' AND COALESCE(item_type, '') NOT LIKE 'marketplace-suggestion:%'"
                .to_string(),
        );
    }
    if flag(input, "b") {
        parts.push("AND COALESCE(item_type, '') NOT LIKE 'routine-run-event:%'".to_string());
    }
    if flag(input, "c") {
        parts.push("AND COALESCE(item_type, '') NOT LIKE 'hosted-site-event:%'".to_string());
    }
    if flag(input, "d") {
        parts.push("AND COALESCE(item_type, '') != 'routine_quiet_answer'".to_string());
    }
    if flag(input, "e") {
        parts.push("AND COALESCE(item_type, '') NOT LIKE 'setting-link:%'".to_string());
    }
    Ok(Value::String(parts.join("\n")))
}

fn op_conversation_running_turns(input: &Map<String, Value>) -> Result<Value, String> {
    let rows = array_field(input, "r")?;
    let mut groups: Vec<(String, Vec<Value>)> = Vec::new();
    for row in rows {
        let Some(record) = row.as_object() else {
            return Ok(Value::Null);
        };
        let Some(thread_id) = record.get("thread_id").and_then(Value::as_str) else {
            return Ok(Value::Null);
        };
        let Some(turn_id) = record.get("turn_id").and_then(Value::as_str) else {
            return Ok(Value::Null);
        };
        if let Some((_, turns)) = groups.iter_mut().find(|(id, _)| id == thread_id) {
            turns.push(Value::String(turn_id.to_string()));
        } else {
            groups.push((
                thread_id.to_string(),
                vec![Value::String(turn_id.to_string())],
            ));
        }
    }
    Ok(Value::Array(
        groups
            .into_iter()
            .map(|(thread_id, turns)| json!([thread_id, turns]))
            .collect(),
    ))
}

fn op_conversation_page_cursor(input: &Map<String, Value>) -> Result<Value, String> {
    let cursor = object_field(input, "c")?;
    if cursor.get("version").and_then(Value::as_f64) == Some(2.0) {
        return Ok(Value::Object(cursor.clone()));
    }
    let row = input.get("r").and_then(Value::as_object);
    let message_id = text_field(cursor, "messageId")?;
    let created_at = text_field(cursor, "createdAt")?;
    let ordinal = cursor.get("ordinal").cloned().ok_or_else(invalid)?;
    let string_column = |key: &str| -> Result<String, String> {
        let Some(row) = row else {
            return Ok(String::new());
        };
        match row.get(key) {
            Some(Value::String(text)) => Ok(text.clone()),
            _ => Err(key.to_string()),
        }
    };
    let number_column = |key: &str| -> Result<Value, String> {
        let Some(row) = row else {
            return Ok(Value::Null);
        };
        match row.get(key) {
            Some(value) if value.is_number() => Ok(value.clone()),
            _ => Err(key.to_string()),
        }
    };
    if let Some(row) = row {
        for (key, is_text) in [
            ("group_start", true),
            ("group_first", false),
            ("group_id", true),
            ("turn_rank", false),
        ] {
            let valid = if is_text {
                row.get(key).is_some_and(Value::is_string)
            } else {
                row.get(key).is_some_and(Value::is_number)
            };
            if !valid {
                return Ok(json!({ "e": format!("Invalid SQLite column {key}.") }));
            }
        }
    }
    let group_start = match row {
        Some(_) => string_column("group_start")?,
        None => created_at.to_string(),
    };
    let group_first = match row {
        Some(_) => number_column("group_first")?,
        None => ordinal.clone(),
    };
    let group_id = match row {
        Some(_) => string_column("group_id")?,
        None => format!("message:{message_id}"),
    };
    let turn_rank = match row {
        Some(_) => number_column("turn_rank")?,
        None => json!(0),
    };
    let mut out = cursor.clone();
    out.insert("version".to_string(), json!(2));
    out.insert("groupStart".to_string(), Value::String(group_start));
    out.insert("groupFirst".to_string(), group_first);
    out.insert("groupId".to_string(), Value::String(group_id));
    out.insert("turnRank".to_string(), turn_rank);
    Ok(Value::Object(out))
}

fn op_conversation_rows_before(input: &Map<String, Value>) -> Result<Value, String> {
    let row_found = flag(input, "f");
    let count = if row_found {
        input
            .get("c")
            .and_then(Value::as_f64)
            .map(Value::from)
            .unwrap_or_else(|| Value::from(0))
    } else {
        Value::from(0)
    };
    let oldest_at = if row_found {
        input
            .get("o")
            .and_then(Value::as_str)
            .map(|text| Value::String(text.to_string()))
            .unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    Ok(json!({ "count": count, "oldestAt": oldest_at }))
}

fn op_conversation_reply_ids(input: &Map<String, Value>) -> Result<Value, String> {
    let messages = array_field(input, "m")?;
    let mut known = std::collections::HashSet::new();
    for message in messages {
        let id = message
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(invalid)?;
        known.insert(id.to_string());
    }
    let mut missing = Vec::new();
    for message in messages {
        match message.get("replyToMessageId") {
            None | Some(Value::Null) => {}
            Some(Value::String(id)) => {
                if !id.is_empty() && known.insert(id.clone()) {
                    missing.push(Value::String(id.clone()));
                }
            }
            Some(_) => return Err(invalid()),
        }
    }
    Ok(Value::Array(missing))
}

fn cursor_from_row(row: &Map<String, Value>) -> Result<Value, String> {
    let text = |key: &str| -> Result<String, String> {
        row.get(key)
            .and_then(Value::as_str)
            .map(str::to_string)
            .ok_or_else(invalid)
    };
    let integer = |key: &str| -> Result<Value, String> {
        match row.get(key) {
            Some(value) if value.is_number() => Ok(value.clone()),
            _ => Err(invalid()),
        }
    };
    Ok(json!({
        "version": 2,
        "groupStart": text("group_start")?,
        "groupFirst": integer("group_first")?,
        "groupId": text("group_id")?,
        "turnRank": integer("turn_rank")?,
        "createdAt": text("created_at")?,
        "ordinal": integer("ordinal")?,
        "messageId": text("message_id")?,
    }))
}

fn op_conversation_page_result(input: &Map<String, Value>) -> Result<Value, String> {
    let agent_id = text_field(input, "a")?;
    let thread_id = input.get("t").and_then(Value::as_str);
    let thread = input.get("h").and_then(Value::as_object);
    let messages = input
        .get("m")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    let references = input
        .get("r")
        .cloned()
        .unwrap_or_else(|| Value::Object(Map::new()));
    let older = object_field(input, "o")?;
    let older_count = older.get("count").and_then(Value::as_f64).unwrap_or(0.0);
    let older_at = older.get("oldestAt").and_then(Value::as_str);
    let has_older = older_count > 0.0;
    let first_row = input.get("f").and_then(Value::as_object);
    let older_cursor = if has_older && let Some(row) = first_row {
        let cursor = cursor_from_row(row)?;
        let json = serde_json::to_string(&cursor).map_err(|_| invalid())?;
        Value::String(b64url_encode(json.as_bytes()))
    } else {
        Value::Null
    };
    let mut page_info = Map::new();
    page_info.insert("hasOlder".to_string(), Value::Bool(has_older));
    page_info.insert("olderCursor".to_string(), older_cursor);
    if has_older {
        page_info.insert(
            "olderCount".to_string(),
            older
                .get("count")
                .cloned()
                .unwrap_or_else(|| Value::from(0)),
        );
    }
    if let Some(oldest) = older_at
        && !oldest.is_empty()
    {
        page_info.insert("oldestAt".to_string(), Value::String(oldest.to_string()));
    }
    let active_turn_id = thread
        .and_then(|value| value.get("active_turn_id"))
        .cloned()
        .unwrap_or(Value::Null);
    let revision = thread
        .and_then(|value| value.get("last_event_sequence"))
        .filter(|value| !value.is_null())
        .cloned()
        .unwrap_or_else(|| Value::from(0));
    let mut out = Map::new();
    out.insert("agentId".to_string(), Value::String(agent_id.to_string()));
    out.insert(
        "threadId".to_string(),
        thread_id.map_or(Value::Null, |value| Value::String(value.to_string())),
    );
    out.insert("activeTurnId".to_string(), active_turn_id);
    out.insert("revision".to_string(), revision);
    out.insert("messages".to_string(), messages);
    out.insert("references".to_string(), references);
    out.insert("pageInfo".to_string(), Value::Object(page_info));
    Ok(Value::Object(out))
}

fn op_agent_task_flags(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = orchestration("taskFlags", input)?;
    let read = |key: &str| Value::Bool(raw.get(key) == Some(&Value::Bool(true)));
    Ok(json!({
        "o": read("open"),
        "m": read("sameAgent"),
        "s": read("side"),
        "p": read("person"),
        "a": read("started"),
        "g": read("startedAgent"),
        "b": read("branch"),
        "r": read("routine"),
    }))
}

fn agent_enqueue_input(raw: &Value) -> Result<Value, String> {
    let record = object(raw)?;
    let sender = record
        .get("sender")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    if sender.get("kind").and_then(Value::as_str) != Some("agent") {
        return Err(invalid());
    }
    let agent_id = sender
        .get("agentId")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let text = record
        .get("text")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let idempotency_key = record
        .get("idempotencyKey")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let recipient_ids = string_list_value(record.get("recipientAgentIds").ok_or_else(invalid)?)?;
    let mut out = Map::new();
    out.insert(
        "sender".to_string(),
        json!({ "kind": "agent", "agentId": agent_id }),
    );
    out.insert("recipientAgentIds".to_string(), Value::Array(recipient_ids));
    out.insert("text".to_string(), Value::String(text.to_string()));
    out.insert("replyToMessageId".to_string(), Value::Null);
    out.insert(
        "idempotencyKey".to_string(),
        Value::String(idempotency_key.to_string()),
    );
    if let Some(value) = record.get("requesterIds") {
        out.insert(
            "requesterIds".to_string(),
            Value::Array(string_list_value(value)?),
        );
    }
    if let Some(task_id) = record.get("taskId").and_then(Value::as_str) {
        out.insert("taskId".to_string(), Value::String(task_id.to_string()));
    }
    if let Some(task_id) = record.get("senderTaskId").and_then(Value::as_str) {
        out.insert(
            "senderTaskId".to_string(),
            Value::String(task_id.to_string()),
        );
    }
    if let Some(value) = record.get("heldRequestIds") {
        out.insert(
            "heldRequestIds".to_string(),
            Value::Array(string_list_value(value)?),
        );
    }
    if let Some(expects) = record.get("expectsReply").and_then(Value::as_bool) {
        out.insert("expectsReply".to_string(), Value::Bool(expects));
    }
    Ok(Value::Object(out))
}

fn op_agent_dispatch_enqueue(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = orchestration("dispatchEnqueue", input)?;
    agent_enqueue_input(&raw)
}

fn op_agent_report_enqueue(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = orchestration("reportEnqueue", input)?;
    agent_enqueue_input(&raw)
}

fn decode_tool_response(value: Value) -> Result<Value, String> {
    let record = value.as_object().ok_or_else(invalid)?;
    let success = record
        .get("success")
        .and_then(Value::as_bool)
        .ok_or_else(invalid)?;
    let items = record
        .get("contentItems")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut content_items = Vec::with_capacity(items.len());
    for item in items {
        let entry = item.as_object().ok_or_else(invalid)?;
        if entry.get("type").and_then(Value::as_str) != Some("inputText") {
            return Err(invalid());
        }
        let text = entry
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(invalid)?;
        content_items.push(json!({ "type": "inputText", "text": text }));
    }
    Ok(json!({ "success": success, "contentItems": content_items }))
}

fn op_agent_started_task_result(input: &Map<String, Value>) -> Result<Value, String> {
    decode_tool_response(orchestration("startedTaskResult", input)?)
}

fn op_agent_messaged_task_result(input: &Map<String, Value>) -> Result<Value, String> {
    decode_tool_response(orchestration("messagedTaskResult", input)?)
}

fn op_agent_task_report_text(input: &Map<String, Value>) -> Result<Value, String> {
    let value = orchestration("taskReportText", input)?;
    match value {
        Value::String(_) => Ok(value),
        _ => Err(invalid()),
    }
}

fn op_agent_public_hold(input: &Map<String, Value>) -> Result<Value, String> {
    let value = orchestration("publicHold", input)?;
    match &value {
        Value::Null => Ok(Value::Null),
        Value::String(text)
            if matches!(
                text.as_str(),
                "task-limit"
                    | "agent-restarting"
                    | "usage-limit"
                    | "server-busy"
                    | "one-turn"
                    | "sign-in"
                    | "agent-busy"
            ) =>
        {
            Ok(value)
        }
        _ => Err(invalid()),
    }
}

fn op_agent_task_pages(input: &Map<String, Value>) -> Result<Value, String> {
    let value = orchestration("taskPages", input)?;
    let items = value.as_array().ok_or_else(invalid)?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let record = item.as_object().ok_or_else(invalid)?;
        let id = record
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(invalid)?;
        let attachment_id = record
            .get("attachmentId")
            .and_then(Value::as_str)
            .ok_or_else(invalid)?;
        let text = record
            .get("text")
            .and_then(Value::as_str)
            .ok_or_else(invalid)?;
        let mut candidate = Map::new();
        candidate.insert("i".to_string(), Value::String(id.to_string()));
        candidate.insert("a".to_string(), Value::String(attachment_id.to_string()));
        candidate.insert("t".to_string(), Value::String(text.to_string()));
        if let Some(item_type) = record.get("itemType").and_then(Value::as_str) {
            candidate.insert("m".to_string(), Value::String(item_type.to_string()));
        }
        out.push(Value::Object(candidate));
    }
    Ok(Value::Array(out))
}

fn op_agent_branch_files(input: &Map<String, Value>) -> Result<Value, String> {
    let value = orchestration("branchFiles", input)?;
    if !value.is_array() {
        return Err(invalid());
    }
    Ok(value)
}

fn op_agent_normalize_title(input: &Map<String, Value>) -> Result<Value, String> {
    let value = orchestration("normalizeTitle", input)?;
    match value {
        Value::String(_) => Ok(value),
        _ => Err(invalid()),
    }
}

fn op_agent_branch_title(input: &Map<String, Value>) -> Result<Value, String> {
    let value = orchestration("branchTitle", input)?;
    match value {
        Value::String(_) => Ok(value),
        _ => Err(invalid()),
    }
}

fn op_agent_branch_source(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = orchestration("branchSource", input)?;
    let record = object(&raw)?;
    if record.get("error") == Some(&Value::Bool(true)) {
        return Ok(json!({ "o": false }));
    }
    let Some(thread_id) = record.get("threadId").and_then(Value::as_str) else {
        return Ok(json!({ "o": false }));
    };
    let title = record
        .get("title")
        .and_then(Value::as_str)
        .map(|text| Value::String(text.to_string()))
        .unwrap_or(Value::Null);
    Ok(json!({
        "o": true,
        "i": thread_id,
        "t": title,
        "r": record.get("running") == Some(&Value::Bool(true)),
    }))
}

fn op_agent_routine_thread(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = orchestration("routineThread", input)?;
    let record = object(&raw)?;
    let action = record
        .get("action")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let title = record.get("title").and_then(Value::as_str).unwrap_or("");
    Ok(json!({
        "a": action,
        "o": record.get("reopen") == Some(&Value::Bool(true)),
        "r": record.get("retitle") == Some(&Value::Bool(true)),
        "t": title,
    }))
}

fn op_agent_admission(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = orchestration("admission", input)?;
    let record = object(&raw)?;
    let action = record
        .get("action")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let archive = record
        .get("archive")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter(|item| item.is_number())
                .cloned()
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    Ok(json!({ "a": action, "r": archive }))
}

fn messaging_flow(suffix: &str, fields: &Map<String, Value>) -> Result<Value, String> {
    delegate(
        crate::messaging_threads_flow::run,
        "messagingThreadsFlow",
        suffix,
        fields,
    )
}

fn messaging_oauth(suffix: &str, fields: &Map<String, Value>) -> Result<Value, String> {
    delegate(
        crate::messaging_oauth_logic::run,
        "messagingOauthLogic",
        suffix,
        fields,
    )
}

fn oauth_value(suffix: &str, value: Value, extra: Option<(&str, Value)>) -> Result<Value, String> {
    let mut fields = Map::new();
    fields.insert("value".to_string(), value);
    if let Some((key, item)) = extra {
        fields.insert(key.to_string(), item);
    }
    messaging_oauth(suffix, &fields)
}

fn string_array_filtered(value: Option<&Value>) -> Vec<Value> {
    value
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(|text| Value::String(text.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

fn op_messaging_link_input(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = messaging_flow("rl", input)?;
    oauth_value("asLinkInput", raw, None)
}

fn op_messaging_enqueue_input(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = messaging_flow("re", input)?;
    oauth_value("asEnqueueInput", raw, None)
}

fn op_messaging_remember_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = messaging_flow("rm", input)?;
    let record = object(&raw)?;
    let error = clone_or_null(record.get("e"));
    let value = record.get("i").cloned().ok_or_else(invalid)?;
    let saved = oauth_value("asMemorySaveInput", value, None)?;
    Ok(json!({ "e": error, "i": saved }))
}

fn op_messaging_prompt_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = messaging_flow("p1", input)?;
    let record = object(&raw)?;
    let value = record.get("i").cloned().ok_or_else(invalid)?;
    let memories = input
        .get("m")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    let prompt = oauth_value("asPromptInput", value, Some(("fallbackMemories", memories)))?;
    let memory_key = record
        .get("m")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let delta_session = record
        .get("d")
        .and_then(Value::as_str)
        .map(|text| Value::String(text.to_string()))
        .unwrap_or(Value::Null);
    Ok(json!({
        "p": prompt,
        "m": memory_key,
        "d": delta_session,
    }))
}

fn op_messaging_prepared_delta(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = messaging_flow("pd", input)?;
    oauth_value("asDelta", raw, None)
}

fn op_messaging_progress_activity(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = messaging_flow("pg", input)?;
    oauth_value("asMessagingActivity", raw, Some(("files", Value::Null)))
}

fn op_messaging_started_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = messaging_flow("ts", input)?;
    let record = object(&raw)?;
    let value = clone_or_null(record.get("a"));
    let activity = oauth_value("asMessagingActivity", value, Some(("files", Value::Null)))?;
    Ok(json!({
        "a": activity,
        "s": record.get("s") == Some(&Value::Bool(true)),
    }))
}

fn op_messaging_turn_completed_begin(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = messaging_flow("tb", input)?;
    let record = object(&raw)?;
    let origin_value = clone_or_null(record.get("o"));
    let origin = oauth_value("asMessagingOrigin", origin_value, None)?;
    Ok(json!({
        "s": raw,
        "d": string_array_filtered(record.get("d")),
        "o": origin,
        "f": record.get("f") == Some(&Value::Bool(true)),
        "m": record.get("m") == Some(&Value::Bool(true)),
    }))
}

fn op_messaging_turn_completed_finish(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = messaging_flow("tf", input)?;
    let record = object(&raw)?;
    let error = match record.get("e") {
        Some(Value::String(text)) => Value::String(text.clone()),
        _ => Value::Null,
    };
    Ok(json!({
        "d": record.get("q") == Some(&Value::Bool(true)),
        "e": error,
    }))
}

fn op_messaging_finished_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = messaging_flow("fp", input)?;
    let record = object(&raw)?;
    let activity = clone_or_null(record.get("a"));
    let attachments = string_array_filtered(record.get("i"));
    Ok(json!({
        "a": activity,
        "i": attachments,
    }))
}

fn op_messaging_activity_with_files(input: &Map<String, Value>) -> Result<Value, String> {
    let value = clone_or_null(input.get("v"));
    let files = input.get("f").cloned().unwrap_or(Value::Null);
    oauth_value("asMessagingActivity", value, Some(("files", files)))
}

fn op_messaging_activity(input: &Map<String, Value>) -> Result<Value, String> {
    let value = clone_or_null(input.get("v"));
    oauth_value("asMessagingActivity", value, Some(("files", Value::Null)))
}

fn op_messaging_delivery_settled(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = messaging_flow("da", input)?;
    oauth_value("asMessagingActivity", raw, Some(("files", Value::Null)))
}

fn op_messaging_outbound_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = messaging_flow("oa", input)?;
    let record = object(&raw)?;
    let ping = oauth_value("asPingInput", clone_or_null(record.get("p")), None)?;
    let error = match record.get("e") {
        Some(Value::String(text)) => Value::String(text.clone()),
        _ => Value::Null,
    };
    Ok(json!({
        "e": error,
        "p": ping,
        "r": clone_or_null(record.get("r")),
    }))
}

fn op_messaging_deliver_result(input: &Map<String, Value>) -> Result<Value, String> {
    let mut fields = Map::new();
    fields.insert("answer".to_string(), clone_or_null(input.get("a")));
    let raw = messaging_flow("dr", &fields)?;
    oauth_value("asDeliverResult", raw, None)
}

fn op_messaging_destination_options(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = messaging_flow("do", input)?;
    oauth_value("asRoutineOptions", raw, None)
}

fn op_messaging_teammate_requests(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = messaging_flow("tr", input)?;
    oauth_value("asTeammateRequests", raw, None)
}

fn op_messaging_undelivered_message(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = messaging_flow("um", input)?;
    oauth_value("asUndeliveredMessage", raw, None)
}

fn op_messaging_prompt_fallback(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = messaging_flow("pf", input)?;
    oauth_value("asPromptContext", raw, None)
}

fn op_messaging_ping_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = messaging_flow("pp", input)?;
    oauth_value("asPingInput", raw, None)
}

fn op_messaging_stop_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = messaging_flow("st", input)?;
    let record = object(&raw)?;
    let mut actions = Vec::new();
    if let Some(items) = record.get("a").and_then(Value::as_array) {
        for item in items {
            let Some(row) = item.as_object() else {
                continue;
            };
            let Some(kind) = row.get("k").and_then(Value::as_str) else {
                continue;
            };
            if !matches!(kind, "c" | "i" | "d") {
                continue;
            }
            let Some(id) = row.get("i").and_then(Value::as_str) else {
                continue;
            };
            let mut action = Map::new();
            action.insert("k".to_string(), Value::String(kind.to_string()));
            action.insert("i".to_string(), Value::String(id.to_string()));
            if kind == "c" {
                let activity = oauth_value(
                    "asMessagingActivity",
                    clone_or_null(row.get("a")),
                    Some(("files", Value::Null)),
                )?;
                action.insert("a".to_string(), activity);
            }
            actions.push(Value::Object(action));
        }
    }
    Ok(json!({
        "a": actions,
        "s": record.get("s") == Some(&Value::Bool(true)),
    }))
}

fn op_messaging_history_result(input: &Map<String, Value>) -> Result<Value, String> {
    let mut fields = Map::new();
    fields.insert("history".to_string(), clone_or_null(input.get("h")));
    fields.insert("scope".to_string(), clone_or_null(input.get("s")));
    messaging_oauth("historyResult", &fields)
}

fn string_array_required(value: Option<&Value>) -> Result<Vec<Value>, String> {
    let items = value.and_then(Value::as_array).ok_or_else(invalid)?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        out.push(Value::String(
            item.as_str().ok_or_else(invalid)?.to_string(),
        ));
    }
    Ok(out)
}

fn decode_terminal(value: Option<&Value>) -> &'static str {
    match value.and_then(Value::as_str) {
        Some("completed") => "completed",
        Some("failed") => "failed",
        _ => "interrupted",
    }
}

fn op_boot_threads_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = orchestration("threadsPlan", input)?;
    let record = object(&raw)?;
    let actions = record
        .get("a")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let action = item.as_object()?;
                    let id = action.get("i").and_then(Value::as_str)?;
                    let thread_id = action.get("t").and_then(Value::as_str)?;
                    match action.get("a").and_then(Value::as_str)? {
                        "c" => {
                            let channel = action.get("c").and_then(Value::as_str)?;
                            Some(json!({"a": "c", "i": id, "t": thread_id, "c": channel}))
                        }
                        "e" => Some(json!({"a": "e", "i": id, "t": thread_id})),
                        "t" => Some(json!({"a": "t", "i": id, "t": thread_id})),
                        _ => None,
                    }
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    Ok(json!({
        "a": actions,
        "e": clone_or_null(record.get("e")),
    }))
}

fn op_boot_orphan_provider(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = orchestration("orphanProvider", input)?;
    Ok(Value::Array(string_array_required(Some(&raw))?))
}

fn op_boot_orphan_agent(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = orchestration("orphanAgent", input)?;
    Ok(Value::Array(string_array_required(Some(&raw))?))
}

fn op_boot_recovered_outcome(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = orchestration("recoveredOutcome", input)?;
    let record = object(&raw)?;
    let terminal = decode_terminal(record.get("terminal"));
    let reason = record
        .get("reason")
        .and_then(Value::as_str)
        .map(|text| Value::String(text.to_string()))
        .unwrap_or(Value::Null);
    let mark_running = record
        .get("markRunning")
        .and_then(Value::as_str)
        .map(|text| Value::String(text.to_string()))
        .unwrap_or(Value::Null);
    Ok(json!({
        "t": terminal,
        "r": reason,
        "m": mark_running,
    }))
}

fn op_boot_target_pick(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = orchestration("targetPick", input)?;
    let record = object(&raw)?;
    let index = match record.get("index") {
        Some(value) if value.as_f64().is_some_and(|number| number >= 0.0) => value.clone(),
        _ => Value::Null,
    };
    let thread_id = record
        .get("threadId")
        .and_then(Value::as_str)
        .map(|text| Value::String(text.to_string()))
        .unwrap_or(Value::Null);
    Ok(json!({ "i": index, "t": thread_id }))
}

fn op_boot_reconcile_prepare(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = orchestration("reconcilePrepare", input)?;
    let record = object(&raw)?;
    let entries = record
        .get("entries")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut candidates = Vec::new();
    if let Some(items) = record.get("candidates").and_then(Value::as_array) {
        for item in items {
            let Some(candidate) = item.as_object() else {
                continue;
            };
            let Some(index) = candidate.get("index").filter(|value| value.is_number()) else {
                continue;
            };
            let batch_ids = match candidate.get("batchIds") {
                Some(value) if value.is_array() => {
                    Value::Array(string_array_required(Some(value))?)
                }
                _ => Value::Null,
            };
            candidates.push(json!({ "i": index, "b": batch_ids }));
        }
    }
    Ok(json!({ "e": entries, "c": candidates }))
}

fn op_boot_reconcile_deliveries(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = orchestration("reconcileDeliveries", input)?;
    let record = object(&raw)?;
    let delivery_ids = string_array_required(record.get("deliveryIds"))?;
    Ok(json!({
        "o": record.get("ownChat") == Some(&Value::Bool(true)),
        "d": delivery_ids,
    }))
}

fn op_boot_reconcile_terminal(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = orchestration("reconcileTerminal", input)?;
    let record = object(&raw)?;
    let reason_kind = record
        .get("reasonKind")
        .and_then(Value::as_str)
        .map(|text| Value::String(text.to_string()))
        .unwrap_or(Value::Null);
    let reason = record
        .get("reason")
        .and_then(Value::as_str)
        .map(|text| Value::String(text.to_string()))
        .unwrap_or(Value::Null);
    Ok(json!({
        "t": decode_terminal(record.get("terminal")),
        "k": reason_kind,
        "r": reason,
    }))
}

fn op_boot_requeue_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = orchestration("requeuePlan", input)?;
    let mut actions = Vec::new();
    if let Some(items) = raw.as_array() {
        for item in items {
            let Some(action) = item.as_object() else {
                continue;
            };
            let Some(id) = action.get("id").and_then(Value::as_str) else {
                continue;
            };
            let Some(kind) = action.get("kind").and_then(Value::as_str) else {
                continue;
            };
            actions.push(json!({
                "i": id,
                "k": kind,
                "r": action.get("routine") == Some(&Value::Bool(true)),
            }));
        }
    }
    Ok(Value::Array(actions))
}

fn op_boot_reconcile_messages(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = orchestration("reconcileMessages", input)?;
    let record = object(&raw)?;
    let changed = record
        .get("changedMessages")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    if !changed.is_array() {
        return Err(invalid());
    }
    let streaming_count = record
        .get("streamingCount")
        .filter(|value| value.is_number())
        .cloned()
        .unwrap_or_else(|| Value::from(0));
    let continuation_line = match record.get("continuationLine") {
        None | Some(Value::Null) => Value::Null,
        Some(value) => value.clone(),
    };
    Ok(json!({
        "m": changed,
        "c": streaming_count,
        "l": continuation_line,
    }))
}

fn op_boot_merge_messages(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = orchestration("mergeMessages", input)?;
    if !raw.is_array() {
        return Err(invalid());
    }
    Ok(raw)
}

fn boolean_array_required(value: Option<&Value>) -> Result<Vec<Value>, String> {
    let items = value.and_then(Value::as_array).ok_or_else(invalid)?;
    Ok(items
        .iter()
        .map(|item| Value::Bool(item == &Value::Bool(true)))
        .collect())
}

fn op_boot_recover_turn(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = orchestration("recoverTurn", input)?;
    let record = object(&raw)?;
    let messages = record.get("messages").cloned().ok_or_else(invalid)?;
    if !messages.is_array() {
        return Err(invalid());
    }
    Ok(json!({
        "m": messages,
        "p": boolean_array_required(record.get("paymentLost"))?,
        "i": boolean_array_required(record.get("markInterrupted"))?,
        "n": boolean_array_required(record.get("included"))?,
        "s": record.get("stale") == Some(&Value::Bool(true)),
    }))
}

fn op_boot_backfill_sessions(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = orchestration("backfillSessions", input)?;
    let mut picks = Vec::new();
    if let Some(items) = raw.as_array() {
        for item in items {
            let Some(record) = item.as_object() else {
                continue;
            };
            let Some(index) = record.get("index").filter(|value| value.is_number()) else {
                continue;
            };
            let Some(history_key) = record.get("historyKey").and_then(Value::as_str) else {
                continue;
            };
            picks.push(json!({
                "i": index,
                "k": history_key,
                "a": record.get("active") == Some(&Value::Bool(true)),
            }));
        }
    }
    Ok(Value::Array(picks))
}

fn op_boot_backfill_failure(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = orchestration("backfillFailure", input)?;
    let record = object(&raw)?;
    Ok(json!({
        "a": record.get("addUnreadable") == Some(&Value::Bool(true)),
        "w": record.get("warnTimeout") == Some(&Value::Bool(true)),
        "e": record.get("emitPending") == Some(&Value::Bool(true)),
    }))
}

fn op_boot_search_wait(input: &Map<String, Value>) -> Result<Value, String> {
    let raw = orchestration("searchWait", input)?;
    let record = object(&raw)?;
    let next_retry = record
        .get("nextRetryMs")
        .filter(|value| value.is_number())
        .cloned()
        .unwrap_or_else(|| Value::from(1000));
    let wait = record
        .get("waitMs")
        .filter(|value| value.is_number())
        .cloned()
        .unwrap_or_else(|| Value::from(25));
    Ok(json!({
        "n": next_retry,
        "w": wait,
        "d": record.get("done") == Some(&Value::Bool(true)),
    }))
}

const CRM_TEXT_FIELDS: [&str; 10] = [
    "name",
    "contactName",
    "contactEmail",
    "phone",
    "billingEmail",
    "domain",
    "taxId",
    "address",
    "stripeCustomerId",
    "notes",
];

fn collect_crm_search_strings(value: &Value, out: &mut Vec<String>) {
    match value {
        Value::Array(items) => {
            for item in items {
                collect_crm_search_strings(item, out);
            }
        }
        Value::Object(map) => {
            if let Some(Value::Object(text)) = map.get("$searchText") {
                for field in CRM_TEXT_FIELDS {
                    if let Some(Value::String(text)) = text.get(field)
                        && !out.iter().any(|seen| seen == text)
                    {
                        out.push(text.clone());
                    }
                }
                return;
            }
            for item in map.values() {
                collect_crm_search_strings(item, out);
            }
        }
        _ => {}
    }
}

fn op_crm_plan_search_strings(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Vec::new();
    if let Some(actions) = input.get("a") {
        collect_crm_search_strings(actions, &mut out);
    }
    if let Some(vars) = input.get("v") {
        collect_crm_search_strings(vars, &mut out);
    }
    if let Some(result) = input.get("r") {
        collect_crm_search_strings(result, &mut out);
    }
    Ok(Value::Array(out.into_iter().map(Value::String).collect()))
}

fn crm_search_text(text: &Map<String, Value>, normalized: &Map<String, Value>) -> Value {
    let mut out = Map::new();
    for field in CRM_TEXT_FIELDS {
        let raw = text.get(field).and_then(Value::as_str).unwrap_or("");
        let value = if raw.is_empty() {
            String::new()
        } else {
            normalized
                .get(raw)
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| raw.to_string())
        };
        out.insert(field.to_string(), Value::String(value));
    }
    Value::String(serde_json::to_string(&Value::Object(out)).unwrap_or_default())
}

fn resolve_crm_plan_value(
    value: &Value,
    vars: &Map<String, Value>,
    normalized: &Map<String, Value>,
) -> Result<Value, String> {
    match value {
        Value::Array(items) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                out.push(resolve_crm_plan_value(item, vars, normalized)?);
            }
            Ok(Value::Array(out))
        }
        Value::Object(map) => {
            if let Some(Value::String(name)) = map.get("$var") {
                return Ok(vars.get(name).cloned().unwrap_or(Value::Null));
            }
            if let Some(Value::Object(text)) = map.get("$searchText") {
                return Ok(crm_search_text(text, normalized));
            }
            if let Some(Value::Object(join)) = map.get("$join") {
                let Some(Value::Array(list)) = join
                    .get("list")
                    .and_then(Value::as_str)
                    .and_then(|name| vars.get(name))
                else {
                    return Ok(Value::String(String::new()));
                };
                let separator = join
                    .get("separator")
                    .and_then(Value::as_str)
                    .unwrap_or(", ");
                let parts = list
                    .iter()
                    .map(|item| match item {
                        Value::Null => String::new(),
                        Value::String(text) => text.clone(),
                        Value::Bool(flag) => if *flag { "true" } else { "false" }.to_string(),
                        Value::Number(number) => number.to_string(),
                        _ => "[object Object]".to_string(),
                    })
                    .collect::<Vec<_>>();
                return Ok(Value::String(parts.join(separator)));
            }
            let mut out = Map::new();
            for (key, item) in map {
                out.insert(key.clone(), resolve_crm_plan_value(item, vars, normalized)?);
            }
            Ok(Value::Object(out))
        }
        _ => Ok(value.clone()),
    }
}

fn op_crm_resolve_plan_value(input: &Map<String, Value>) -> Result<Value, String> {
    let value = input.get("v").ok_or_else(invalid)?;
    let vars = input
        .get("s")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let normalized = input
        .get("t")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    resolve_crm_plan_value(value, &vars, &normalized)
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    let suffix = op.strip_prefix("backendMediumLogic.").ok_or_else(invalid)?;
    let value = match suffix {
        "mediaCatalogDistinctEntries" => op_media_catalog_distinct_entries(input)?,
        "mediaCatalogPricePlan" => op_media_catalog_price_plan(input)?,
        "conversationMarkerFilter" => op_conversation_marker_filter(input)?,
        "conversationRunningTurns" => op_conversation_running_turns(input)?,
        "conversationPageCursor" => op_conversation_page_cursor(input)?,
        "conversationRowsBefore" => op_conversation_rows_before(input)?,
        "conversationPageResult" => op_conversation_page_result(input)?,
        "conversationReplyIds" => op_conversation_reply_ids(input)?,
        "agentTaskFlags" => op_agent_task_flags(input)?,
        "agentDispatchEnqueue" => op_agent_dispatch_enqueue(input)?,
        "agentReportEnqueue" => op_agent_report_enqueue(input)?,
        "agentStartedTaskResult" => op_agent_started_task_result(input)?,
        "agentMessagedTaskResult" => op_agent_messaged_task_result(input)?,
        "agentTaskReportText" => op_agent_task_report_text(input)?,
        "agentPublicHold" => op_agent_public_hold(input)?,
        "agentTaskPages" => op_agent_task_pages(input)?,
        "agentBranchFiles" => op_agent_branch_files(input)?,
        "agentNormalizeTitle" => op_agent_normalize_title(input)?,
        "agentBranchTitle" => op_agent_branch_title(input)?,
        "agentBranchSource" => op_agent_branch_source(input)?,
        "agentRoutineThread" => op_agent_routine_thread(input)?,
        "agentAdmission" => op_agent_admission(input)?,
        "messagingLinkInput" => op_messaging_link_input(input)?,
        "messagingEnqueueInput" => op_messaging_enqueue_input(input)?,
        "messagingRememberPlan" => op_messaging_remember_plan(input)?,
        "messagingPromptPlan" => op_messaging_prompt_plan(input)?,
        "messagingPreparedDelta" => op_messaging_prepared_delta(input)?,
        "messagingProgressActivity" => op_messaging_progress_activity(input)?,
        "messagingStartedPlan" => op_messaging_started_plan(input)?,
        "messagingTurnCompletedBegin" => op_messaging_turn_completed_begin(input)?,
        "messagingTurnCompletedFinish" => op_messaging_turn_completed_finish(input)?,
        "messagingFinishedPlan" => op_messaging_finished_plan(input)?,
        "messagingActivityWithFiles" => op_messaging_activity_with_files(input)?,
        "messagingActivity" => op_messaging_activity(input)?,
        "messagingDeliverySettled" => op_messaging_delivery_settled(input)?,
        "messagingOutboundPlan" => op_messaging_outbound_plan(input)?,
        "messagingDeliverResult" => op_messaging_deliver_result(input)?,
        "messagingDestinationOptions" => op_messaging_destination_options(input)?,
        "messagingTeammateRequests" => op_messaging_teammate_requests(input)?,
        "messagingUndeliveredMessage" => op_messaging_undelivered_message(input)?,
        "messagingPromptFallback" => op_messaging_prompt_fallback(input)?,
        "messagingPingPlan" => op_messaging_ping_plan(input)?,
        "messagingHistoryResult" => op_messaging_history_result(input)?,
        "messagingStopPlan" => op_messaging_stop_plan(input)?,
        "crmPlanSearchStrings" => op_crm_plan_search_strings(input)?,
        "crmResolvePlanValue" => op_crm_resolve_plan_value(input)?,
        "bootThreadsPlan" => op_boot_threads_plan(input)?,
        "bootOrphanProvider" => op_boot_orphan_provider(input)?,
        "bootOrphanAgent" => op_boot_orphan_agent(input)?,
        "bootRecoveredOutcome" => op_boot_recovered_outcome(input)?,
        "bootTargetPick" => op_boot_target_pick(input)?,
        "bootReconcilePrepare" => op_boot_reconcile_prepare(input)?,
        "bootReconcileDeliveries" => op_boot_reconcile_deliveries(input)?,
        "bootReconcileTerminal" => op_boot_reconcile_terminal(input)?,
        "bootRequeuePlan" => op_boot_requeue_plan(input)?,
        "bootReconcileMessages" => op_boot_reconcile_messages(input)?,
        "bootMergeMessages" => op_boot_merge_messages(input)?,
        "bootRecoverTurn" => op_boot_recover_turn(input)?,
        "bootBackfillSessions" => op_boot_backfill_sessions(input)?,
        "bootBackfillFailure" => op_boot_backfill_failure(input)?,
        "bootSearchWait" => op_boot_search_wait(input)?,
        _ => return Err(invalid()),
    };
    value_result(value)
}
