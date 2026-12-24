use openbot_sql::{error_parts, sql_value};
use rusqlite::{params_from_iter, Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::collections::HashSet;

const AGENT_PROVIDERS: [&str; 18] = [
    "codex",
    "claude",
    "grok",
    "opencode",
    "antigravity",
    "cursor",
    "cline",
    "pi",
    "muse",
    "inception",
    "deepseek",
    "openrouter",
    "hermes",
    "acp",
    "kimi",
    "devin",
    "copilot",
    "mistral",
];

fn uuid_string() -> String {
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("OS CSPRNG unavailable");
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!(
        "{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719468;
    let era = (if z >= 0 { z } else { z - 146096 }) / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

fn now_iso() -> String {
    let millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0);
    let seconds = millis.div_euclid(1000);
    let milliseconds = millis.rem_euclid(1000);
    let days = seconds.div_euclid(86400);
    let seconds_of_day = seconds.rem_euclid(86400);
    let hour = seconds_of_day / 3600;
    let minute = (seconds_of_day % 3600) / 60;
    let second = seconds_of_day % 60;
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{milliseconds:03}Z")
}

fn resolved_agent_id(record: &Map<String, Value>) -> Option<String> {
    let value = match record.get("agentId") {
        Some(Value::Null) | None => record.get("botId"),
        Some(other) => Some(other),
    };
    match value {
        Some(Value::String(text)) if !text.is_empty() => Some(text.clone()),
        _ => None,
    }
}

fn non_empty_string(record: &Map<String, Value>, field: &str) -> bool {
    matches!(record.get(field), Some(Value::String(text)) if !text.is_empty())
}

fn plain_string(record: &Map<String, Value>, field: &str) -> bool {
    matches!(record.get(field), Some(Value::String(_)))
}

fn string_in(record: &Map<String, Value>, field: &str, allowed: &[&str]) -> bool {
    match record.get(field) {
        Some(Value::String(text)) => allowed.contains(&text.as_str()),
        _ => false,
    }
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn is_identifier(value: &Value) -> bool {
    matches!(value, Value::String(text) if !text.is_empty() && utf16_len(text) <= 128)
}

fn valid_hostname(value: &str) -> bool {
    let len = utf16_len(value);
    if len == 0 || len > 253 || value.to_lowercase() != value || !value.ends_with(".openbot.site") || value.contains('%') {
        return false;
    }
    value.split('.').all(|label| {
        !label.is_empty()
            && label
                .chars()
                .all(|c| c > ' ' && !matches!(c, '#' | '/' | ':' | '<' | '>' | '?' | '@' | '[' | '\\' | ']' | '^' | '|'))
    })
}

fn valid_event_url(value: &str, hostname: Option<&str>) -> bool {
    if utf16_len(value) > 8192 {
        return false;
    }
    let Some(hostname) = hostname else {
        return false;
    };
    if !valid_hostname(hostname) {
        return false;
    }
    let Some((scheme, rest)) = value.split_once("://") else {
        return false;
    };
    let scheme = scheme.to_lowercase();
    if scheme != "https" && scheme != "http" {
        return false;
    }
    let auth_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..auth_end];
    let tail = &rest[auth_end..];
    if !(tail.is_empty() || tail == "/") {
        return false;
    }
    let hostport = match authority.rfind('@') {
        Some(at) => {
            let userinfo = &authority[..at];
            if !(userinfo.is_empty() || userinfo == ":") {
                return false;
            }
            &authority[at + 1..]
        }
        None => authority,
    };
    let (host, port_raw) = match hostport.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (hostport, None),
    };
    let port: Option<u32> = match port_raw {
        None | Some("") => None,
        Some(text) => {
            if !text.chars().all(|c| c.is_ascii_digit()) {
                return false;
            }
            let Ok(parsed) = text.parse::<u32>() else {
                return false;
            };
            if (scheme == "https" && parsed == 443) || (scheme == "http" && parsed == 80) {
                None
            } else {
                Some(parsed)
            }
        }
    };
    let host_lower = host.to_lowercase();
    if scheme == "https" {
        return port.is_none() && host_lower == hostname;
    }
    let Some(port) = port else {
        return false;
    };
    let label = &hostname[..hostname.len() - ".openbot.site".len()];
    (1024..=65535).contains(&port) && host_lower == format!("{label}.openbot.localhost")
}

fn validated_details(record: &Map<String, Value>) -> Option<Value> {
    let site_id = record.get("siteId")?;
    if !site_id.is_null() && !is_identifier(site_id) {
        return None;
    }
    let title = record.get("title")?.as_str()?;
    if utf16_len(title) > 120 || title.trim().is_empty() {
        return None;
    }
    let hostname = record.get("hostname")?;
    let hostname_text: Option<String> = match hostname {
        Value::Null => None,
        Value::String(text) if valid_hostname(text) => Some(text.clone()),
        _ => return None,
    };
    let url = record.get("url")?;
    match url {
        Value::Null => {}
        Value::String(text) if valid_event_url(text, hostname_text.as_deref()) => {}
        _ => return None,
    }
    if hostname_text.is_none() && !url.is_null() {
        return None;
    }
    let mut details = Map::new();
    details.insert("siteId".to_string(), site_id.clone());
    details.insert("title".to_string(), Value::String(title.to_string()));
    details.insert("hostname".to_string(), hostname.clone());
    details.insert("url".to_string(), url.clone());
    Some(Value::Object(details))
}

fn details_match_event(action: &str, status: &str, details: &Value) -> bool {
    let is_null = |key: &str| details.get(key).is_none_or(Value::is_null);
    if action == "publish" && status != "succeeded" {
        is_null("siteId") && is_null("hostname") && is_null("url")
    } else {
        !is_null("siteId")
    }
}

fn pending_terminal_event(value: Option<&Value>) -> String {
    let Some(value) = value.and_then(Value::as_object) else {
        return "null".to_string();
    };
    let Some(agent_id) = resolved_agent_id(value) else {
        return "null".to_string();
    };
    let fields_ok = non_empty_string(value, "threadId")
        && non_empty_string(value, "turnId")
        && plain_string(value, "operationId")
        && string_in(value, "action", &["publish", "replace", "delete"])
        && string_in(value, "status", &["succeeded", "failed", "interrupted", "cancelled"])
        && matches!(value.get("details"), Some(Value::Object(_)))
        && plain_string(value, "markerCommandId")
        && plain_string(value, "createdAt");
    if !fields_ok {
        return "null".to_string();
    }
    let Some(operation_id) = value.get("operationId").and_then(Value::as_str) else {
        return "null".to_string();
    };
    let Some(status) = value.get("status").and_then(Value::as_str) else {
        return "null".to_string();
    };
    let Some(action) = value.get("action").and_then(Value::as_str) else {
        return "null".to_string();
    };
    let Some(marker) = value.get("markerCommandId").and_then(Value::as_str) else {
        return "null".to_string();
    };
    if marker != format!("hosted-site-event:{agent_id}:{operation_id}:{status}") {
        return "null".to_string();
    }
    let Some(details_record) = value.get("details").and_then(Value::as_object) else {
        return "null".to_string();
    };
    let Some(details) = validated_details(details_record) else {
        return "null".to_string();
    };
    if !details_match_event(action, status, &details) {
        return "null".to_string();
    }
    let mut out = Map::new();
    out.insert("agentId".to_string(), Value::String(agent_id));
    out.insert(
        "threadId".to_string(),
        value.get("threadId").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "turnId".to_string(),
        value.get("turnId").cloned().unwrap_or(Value::Null),
    );
    out.insert("operationId".to_string(), Value::String(operation_id.to_string()));
    out.insert("action".to_string(), Value::String(action.to_string()));
    out.insert("status".to_string(), Value::String(status.to_string()));
    out.insert("details".to_string(), details);
    out.insert("markerCommandId".to_string(), Value::String(marker.to_string()));
    out.insert(
        "createdAt".to_string(),
        value.get("createdAt").cloned().unwrap_or(Value::Null),
    );
    Value::Object(out).to_string()
}

fn active_conversation_event(value: Option<&Value>) -> String {
    let Some(value) = value.and_then(Value::as_object) else {
        return "null".to_string();
    };
    let Some(agent_id) = resolved_agent_id(value) else {
        return "null".to_string();
    };
    if !non_empty_string(value, "threadId")
        || !non_empty_string(value, "turnId")
        || !plain_string(value, "createdAt")
    {
        return "null".to_string();
    }
    let Some(event) = value.get("event").and_then(Value::as_object) else {
        return "null".to_string();
    };
    if !string_in(event, "action", &["publish", "replace", "delete"])
        || !matches!(event.get("status"), Some(Value::String(text)) if text == "running")
        || !plain_string(event, "operationId")
    {
        return "null".to_string();
    }
    let Some(operation_id) = event.get("operationId").and_then(Value::as_str) else {
        return "null".to_string();
    };
    let Some(action) = event.get("action").and_then(Value::as_str) else {
        return "null".to_string();
    };
    if !is_identifier(&Value::String(operation_id.to_string())) || operation_id.contains(':') {
        return "null".to_string();
    }
    let Some(details) = validated_details(event) else {
        return "null".to_string();
    };
    if !details_match_event(action, "running", &details) {
        return "null".to_string();
    }
    let mut event_out = details.as_object().cloned().unwrap_or_default();
    event_out.insert("action".to_string(), Value::String(action.to_string()));
    event_out.insert("status".to_string(), Value::String("running".to_string()));
    event_out.insert("operationId".to_string(), Value::String(operation_id.to_string()));
    let mut out = Map::new();
    out.insert("agentId".to_string(), Value::String(agent_id));
    out.insert(
        "threadId".to_string(),
        value.get("threadId").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "turnId".to_string(),
        value.get("turnId").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "createdAt".to_string(),
        value.get("createdAt").cloned().unwrap_or(Value::Null),
    );
    out.insert("event".to_string(), Value::Object(event_out));
    Value::Object(out).to_string()
}

#[derive(Deserialize)]
struct EventSpec {
    #[serde(rename = "eventId")]
    event_id: String,
    #[serde(rename = "aggregateType")]
    aggregate_type: String,
    #[serde(rename = "aggregateId")]
    aggregate_id: String,
    #[serde(rename = "eventType")]
    event_type: String,
    #[serde(default, rename = "occurredAt")]
    occurred_at: Option<String>,
    payload: Value,
}

#[derive(Deserialize)]
pub struct Request {
    #[serde(rename = "databasePath")]
    pub database_path: String,
    operation: String,
    #[serde(default, rename = "commandId")]
    command_id: Option<String>,
    #[serde(default, rename = "eventId")]
    event_id: Option<String>,
    #[serde(default)]
    now: Option<String>,
    #[serde(default)]
    session: Option<Value>,
    #[serde(default)]
    summary: Option<Value>,
    #[serde(default, rename = "threadId")]
    thread_id: Option<String>,
    #[serde(default, rename = "sessionId")]
    session_id: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default)]
    effort: Option<String>,
    #[serde(default, rename = "knownProviders")]
    known_providers: Option<Vec<String>>,
    #[serde(default, rename = "aggregateType")]
    aggregate_type: Option<String>,
    #[serde(default, rename = "aggregateId")]
    aggregate_id: Option<String>,
    #[serde(default, rename = "eventType")]
    event_type: Option<String>,
    #[serde(default, rename = "occurredAt")]
    occurred_at: Option<String>,
    #[serde(default)]
    payload: Option<Value>,
    #[serde(default, rename = "hostedKind")]
    hosted_kind: Option<String>,
    #[serde(default, rename = "commandKind")]
    command_kind: Option<String>,
    #[serde(default, rename = "agentId")]
    agent_id: Option<String>,
    #[serde(default, rename = "operationId")]
    operation_id: Option<String>,
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    event: Option<Value>,
}

fn required_string(value: &Option<String>, name: &str) -> Result<String, String> {
    value.clone().ok_or_else(|| format!("Missing {name}."))
}

fn text_field(object: &Value, key: &str) -> Result<String, String> {
    object
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| format!("Invalid {key}."))
}

fn nullable_text_field(object: &Value, key: &str) -> Result<Option<String>, String> {
    match object.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_str()
            .map(str::to_string)
            .map(Some)
            .ok_or_else(|| format!("Invalid {key}.")),
    }
}

fn generated_event_id(request: &Request) -> String {
    request.event_id.clone().unwrap_or_else(uuid_string)
}

fn generated_now(request: &Request) -> String {
    request.now.clone().unwrap_or_else(now_iso)
}

fn projected_session(session: &Value) -> Result<Value, String> {
    let text = |key: &str| session.get(key).and_then(Value::as_str);
    let provider = text("provider").filter(|value| AGENT_PROVIDERS.contains(value));
    let state = text("state").filter(|value| matches!(*value, "active" | "inactive" | "failed"));
    let resume = match session.get("resumeCursor") {
        Some(Value::Null) => Value::Null,
        Some(Value::String(text)) => Value::String(text.clone()),
        _ => return Err("The provider sessions process wrote an invalid session.".to_string()),
    };
    let invalid_session = || "The provider sessions process wrote an invalid session.".to_string();
    let mut out = Map::new();
    for key in [
        "id",
        "threadId",
        "provider",
        "externalSessionId",
        "model",
        "effort",
        "state",
        "createdAt",
        "updatedAt",
    ] {
        let value = match key {
            "provider" => provider.ok_or_else(invalid_session)?,
            "state" => state.ok_or_else(invalid_session)?,
            _ => text(key).ok_or_else(invalid_session)?,
        };
        out.insert(key.to_string(), Value::String(value.to_string()));
    }
    out.insert("resumeCursor".to_string(), resume);
    Ok(Value::Object(out))
}

fn projected_summary(summary: &Value) -> Result<Value, String> {
    let invalid_summary = || "The provider sessions process wrote an invalid summary.".to_string();
    let text = |key: &str| summary.get(key).and_then(Value::as_str);
    let through = match summary.get("throughMessageId") {
        Some(Value::Null) => Value::Null,
        Some(Value::String(text)) => Value::String(text.clone()),
        _ => return Err(invalid_summary()),
    };
    let estimated = match summary.get("estimatedTokens") {
        Some(Value::Number(number)) => number.clone(),
        _ => return Err(invalid_summary()),
    };
    let mut out = Map::new();
    out.insert(
        "id".to_string(),
        Value::String(text("id").ok_or_else(invalid_summary)?.to_string()),
    );
    out.insert(
        "threadId".to_string(),
        Value::String(text("threadId").ok_or_else(invalid_summary)?.to_string()),
    );
    out.insert("throughMessageId".to_string(), through);
    out.insert(
        "text".to_string(),
        Value::String(text("text").ok_or_else(invalid_summary)?.to_string()),
    );
    out.insert("estimatedTokens".to_string(), Value::Number(estimated));
    out.insert(
        "createdAt".to_string(),
        Value::String(text("createdAt").ok_or_else(invalid_summary)?.to_string()),
    );
    Ok(Value::Object(out))
}

fn receipt_result(connection: &Connection, command_id: &str) -> Result<Option<Value>, String> {
    let row = connection
        .query_row(
            "SELECT result_json FROM orchestration_command_receipts WHERE command_id = ?",
            [command_id],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(|error| error_parts(&error).0)?;
    row.map(|text| serde_json::from_str(&text).map_err(|error| error.to_string()))
        .transpose()
}

fn append_events(
    connection: &Connection,
    command_id: &str,
    events: &[EventSpec],
    now: &str,
) -> Result<Vec<i64>, String> {
    let mut sequences = Vec::with_capacity(events.len());
    for event in events {
        let occurred_at = event.occurred_at.clone().unwrap_or_else(|| now.to_string());
        let payload_json = serde_json::to_string(&event.payload).map_err(|error| error.to_string())?;
        connection
            .execute(
                "INSERT INTO orchestration_events (event_id, command_id, aggregate_type, aggregate_id, event_type, occurred_at, payload_json) VALUES (?, ?, ?, ?, ?, ?, ?)",
                params_from_iter([
                    sql_value(&Value::String(event.event_id.clone())),
                    sql_value(&Value::String(command_id.to_string())),
                    sql_value(&Value::String(event.aggregate_type.clone())),
                    sql_value(&Value::String(event.aggregate_id.clone())),
                    sql_value(&Value::String(event.event_type.clone())),
                    sql_value(&Value::String(occurred_at)),
                    sql_value(&Value::String(payload_json)),
                ]),
            )
            .map_err(|error| error_parts(&error).0)?;
        sequences.push(connection.last_insert_rowid());
    }
    Ok(sequences)
}

fn insert_receipt(
    connection: &Connection,
    command_id: &str,
    now: &str,
    sequences: &[i64],
    result: &Value,
) -> Result<(), String> {
    if sequences.is_empty() {
        return Ok(());
    }
    let result_json = serde_json::to_string(result).map_err(|error| error.to_string())?;
    connection
        .execute(
            "INSERT INTO orchestration_command_receipts (command_id, accepted_at, first_sequence, last_sequence, result_json) VALUES (?, ?, ?, ?, ?)",
            params_from_iter([
                sql_value(&Value::String(command_id.to_string())),
                sql_value(&Value::String(now.to_string())),
                sql_value(&Value::from(sequences[0])),
                sql_value(&Value::from(*sequences.last().expect("non-empty sequences"))),
                sql_value(&Value::String(result_json)),
            ]),
        )
        .map_err(|error| error_parts(&error).0)?;
    Ok(())
}

fn dispatch<F>(
    connection: &mut Connection,
    command_id: &str,
    events: &[EventSpec],
    now: &str,
    projector: F,
) -> Result<Value, String>
where
    F: FnOnce(&Transaction, &[i64]) -> Result<Value, String>,
{
    if let Some(cached) = receipt_result(connection, command_id)? {
        return Ok(cached);
    }
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| error_parts(&error).0)?;
    let sequences = append_events(&transaction, command_id, events, now)?;
    let result = projector(&transaction, &sequences)?;
    insert_receipt(&transaction, command_id, now, &sequences, &result)?;
    transaction.commit().map_err(|error| error_parts(&error).0)?;
    Ok(result)
}

fn event_spec(
    request: &Request,
    event_id: String,
    aggregate_type: &str,
    aggregate_id: &str,
    event_type: &str,
    payload: Value,
) -> Result<EventSpec, String> {
    Ok(EventSpec {
        event_id,
        aggregate_type: aggregate_type.to_string(),
        aggregate_id: aggregate_id.to_string(),
        event_type: event_type.to_string(),
        occurred_at: request.occurred_at.clone(),
        payload,
    })
}

fn bind_session(connection: &mut Connection, request: &Request) -> Result<Value, String> {
    let now = generated_now(request);
    let command_id = required_string(&request.command_id, "commandId")?;
    let session = request.session.clone().ok_or("Missing session.")?;
    let thread_id = text_field(&session, "threadId")?;
    let event_id = generated_event_id(request);
    let events = vec![event_spec(
        request,
        event_id,
        "thread",
        &thread_id,
        "provider-session.bound",
        session.clone(),
    )?];
    dispatch(connection, &command_id, &events, &now, |transaction, sequences| {
        transaction
            .execute(
                "UPDATE projection_provider_sessions SET state = 'inactive', updated_at = ? WHERE thread_id = ? AND state = 'active'",
                params_from_iter([
                    sql_value(&Value::String(now.clone())),
                    sql_value(&Value::String(thread_id.clone())),
                ]),
            )
            .map_err(|error| error_parts(&error).0)?;
        let resume_cursor = nullable_text_field(&session, "resumeCursor")?;
        let values = vec![
            sql_value(&Value::String(text_field(&session, "id")?)),
            sql_value(&Value::String(thread_id.clone())),
            sql_value(&Value::String(text_field(&session, "provider")?)),
            sql_value(&Value::String(text_field(&session, "externalSessionId")?)),
            sql_value(&Value::String(text_field(&session, "model")?)),
            sql_value(&Value::String(text_field(&session, "effort")?)),
            sql_value(&Value::String(text_field(&session, "state")?)),
            sql_value(&Value::String(text_field(&session, "createdAt")?)),
            sql_value(&Value::String(text_field(&session, "updatedAt")?)),
            sql_value(&resume_cursor.map_or(Value::Null, Value::String)),
            sql_value(&Value::from(sequences.first().copied().unwrap_or(0))),
        ];
        let projected = projected_session(&session)?;
        transaction
            .execute(
                "INSERT INTO projection_provider_sessions (id, thread_id, provider, external_session_id, model, effort, state, created_at, updated_at, resume_cursor, last_event_sequence) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                params_from_iter(values),
            )
            .map_err(|error| error_parts(&error).0)?;
        Ok(projected)
    })
}

fn deactivate_sessions(connection: &mut Connection, request: &Request) -> Result<Value, String> {
    let now = generated_now(request);
    let thread_id = required_string(&request.thread_id, "threadId")?;
    let command_id = match &request.command_id {
        Some(value) => value.clone(),
        None => format!("provider-session:deactivate:{thread_id}:{}", uuid_string()),
    };
    if let Some(cached) = receipt_result(connection, &command_id)? {
        return Ok(cached);
    }
    let event_id = generated_event_id(request);
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| error_parts(&error).0)?;
    let known_list: Vec<String> = match &request.known_providers {
        Some(list) => list.clone(),
        None => AGENT_PROVIDERS.iter().map(|value| value.to_string()).collect(),
    };
    let known: HashSet<&str> = known_list.iter().map(String::as_str).collect();
    let mut statement = transaction
        .prepare(
            "SELECT id, provider FROM projection_provider_sessions WHERE thread_id = ? AND state = 'active' ORDER BY created_at, last_event_sequence",
        )
        .map_err(|error| error_parts(&error).0)?;
    let rows = statement
        .query_map([&thread_id], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|error| error_parts(&error).0)?;
    let mut session_ids = Vec::new();
    for row in rows {
        let (id, provider) = row.map_err(|error| error_parts(&error).0)?;
        if known.contains(provider.as_str()) {
            session_ids.push(id);
        }
    }
    drop(statement);
    if session_ids.is_empty() {
        drop(transaction);
        let mut result = Map::new();
        result.insert("sessionIds".to_string(), Value::Array(vec![]));
        return Ok(Value::Object(result));
    }
    let ids_value = Value::Array(
        session_ids
            .iter()
            .map(|id| Value::String(id.clone()))
            .collect::<Vec<_>>(),
    );
    let mut payload = Map::new();
    payload.insert("sessionIds".to_string(), ids_value);
    let events = vec![event_spec(
        request,
        event_id,
        "thread",
        &thread_id,
        "provider-session.deactivated",
        Value::Object(payload),
    )?];
    let sequences = append_events(&transaction, &command_id, &events, &now)?;
    transaction
        .execute(
            "UPDATE projection_provider_sessions SET state = 'inactive', updated_at = ?, last_event_sequence = ? WHERE thread_id = ? AND state = 'active'",
            params_from_iter([
                sql_value(&Value::String(now.clone())),
                sql_value(&Value::from(sequences.first().copied().unwrap_or(0))),
                sql_value(&Value::String(thread_id.clone())),
            ]),
        )
        .map_err(|error| error_parts(&error).0)?;
    let result = Value::Null;
    insert_receipt(&transaction, &command_id, &now, &sequences, &result)?;
    transaction.commit().map_err(|error| error_parts(&error).0)?;
    let mut out = Map::new();
    out.insert(
        "sessionIds".to_string(),
        Value::Array(
            session_ids
                .into_iter()
                .map(Value::String)
                .collect::<Vec<_>>(),
        ),
    );
    Ok(Value::Object(out))
}

fn update_session_config(connection: &mut Connection, request: &Request) -> Result<Value, String> {
    let now = generated_now(request);
    let command_id = required_string(&request.command_id, "commandId")?;
    let session_id = required_string(&request.session_id, "sessionId")?;
    let thread_id = required_string(&request.thread_id, "threadId")?;
    let model = required_string(&request.model, "model")?;
    let effort = required_string(&request.effort, "effort")?;
    let event_id = generated_event_id(request);
    let events = vec![event_spec(
        request,
        event_id,
        "thread",
        &thread_id,
        "provider-session.config-updated",
        serde_json::json!({"sessionId": session_id, "model": model, "effort": effort}),
    )?];
    dispatch(connection, &command_id, &events, &now, |transaction, sequences| {
        transaction
            .execute(
                "UPDATE projection_provider_sessions SET model = ?, effort = ?, updated_at = ?, last_event_sequence = ? WHERE id = ?",
                params_from_iter([
                    sql_value(&Value::String(model.clone())),
                    sql_value(&Value::String(effort.clone())),
                    sql_value(&Value::String(now.clone())),
                    sql_value(&Value::from(sequences.first().copied().unwrap_or(0))),
                    sql_value(&Value::String(session_id.clone())),
                ]),
            )
            .map_err(|error| error_parts(&error).0)?;
        Ok(Value::Null)
    })
}

fn save_summary(connection: &mut Connection, request: &Request) -> Result<Value, String> {
    let now = generated_now(request);
    let command_id = required_string(&request.command_id, "commandId")?;
    let summary = request.summary.clone().ok_or("Missing summary.")?;
    let thread_id = text_field(&summary, "threadId")?;
    let event_id = generated_event_id(request);
    let events = vec![event_spec(
        request,
        event_id,
        "thread",
        &thread_id,
        "thread.summary-created",
        summary.clone(),
    )?];
    dispatch(connection, &command_id, &events, &now, |transaction, sequences| {
        let through = nullable_text_field(&summary, "throughMessageId")?;
        let tokens = summary
            .get("estimatedTokens")
            .and_then(Value::as_i64)
            .ok_or("Invalid estimatedTokens.")?;
        let values = vec![
            sql_value(&Value::String(text_field(&summary, "id")?)),
            sql_value(&Value::String(thread_id.clone())),
            sql_value(&through.map_or(Value::Null, Value::String)),
            sql_value(&Value::String(text_field(&summary, "text")?)),
            sql_value(&Value::from(tokens)),
            sql_value(&Value::String(text_field(&summary, "createdAt")?)),
            sql_value(&Value::from(sequences.first().copied().unwrap_or(0))),
        ];
        let projected = projected_summary(&summary)?;
        transaction
            .execute(
                "INSERT INTO projection_thread_summaries (summary_id, thread_id, through_message_id, summary_text, estimated_tokens, created_at, last_event_sequence) VALUES (?, ?, ?, ?, ?, ?, ?)",
                params_from_iter(values),
            )
            .map_err(|error| error_parts(&error).0)?;
        Ok(projected)
    })
}

fn record_hosted_event(connection: &mut Connection, request: &Request) -> Result<Value, String> {
    if let Some(kind) = request.hosted_kind.as_deref() {
        let event = request.event.clone().ok_or("Missing payload.")?;
        let occurred_at = event
            .get("createdAt")
            .and_then(Value::as_str)
            .map(str::to_string);
        let (command_id, aggregate_type, aggregate_id, event_type) = match kind {
            "pending" => {
                if pending_terminal_event(Some(&event)) == "null" {
                    return Err("The pending hosted site terminal event is invalid.".to_string());
                }
                let agent_id = event
                    .get("agentId")
                    .and_then(Value::as_str)
                    .ok_or("Invalid agentId.")?;
                let operation_id = event
                    .get("operationId")
                    .and_then(Value::as_str)
                    .ok_or("Invalid operationId.")?;
                let status = event
                    .get("status")
                    .and_then(Value::as_str)
                    .ok_or("Invalid status.")?;
                (
                    format!("hosted-site-terminal-pending:{agent_id}:{operation_id}:{status}"),
                    "hosted-site-terminal",
                    agent_id.to_string(),
                    "hosted-site.terminal-pending",
                )
            }
            "active" => {
                if active_conversation_event(Some(&event)) == "null" {
                    return Err("The active hosted site event is invalid.".to_string());
                }
                let agent_id = event
                    .get("agentId")
                    .and_then(Value::as_str)
                    .ok_or("Invalid agentId.")?;
                let operation_id = event
                    .get("event")
                    .and_then(|value| value.get("operationId"))
                    .and_then(Value::as_str)
                    .ok_or("Invalid operationId.")?;
                (
                    format!("hosted-site-active:{agent_id}:{operation_id}"),
                    "hosted-site-operation",
                    agent_id.to_string(),
                    "hosted-site.active",
                )
            }
            _ => return Err("Unknown hosted event kind.".to_string()),
        };
        let now = generated_now(request);
        let event_id = generated_event_id(request);
        let mut spec = event_spec(
            request,
            event_id,
            aggregate_type,
            &aggregate_id,
            event_type,
            event,
        )?;
        spec.occurred_at = occurred_at;
        let events = vec![spec];
        return dispatch(connection, &command_id, &events, &now, |_, _| Ok(Value::Null));
    }
    let now = generated_now(request);
    let command_id = required_string(&request.command_id, "commandId")?;
    let aggregate_type = required_string(&request.aggregate_type, "aggregateType")?;
    let aggregate_id = required_string(&request.aggregate_id, "aggregateId")?;
    let event_type = required_string(&request.event_type, "eventType")?;
    let payload = request.payload.clone().ok_or("Missing payload.")?;
    let event_id = generated_event_id(request);
    let events = vec![event_spec(
        request,
        event_id,
        &aggregate_type,
        &aggregate_id,
        &event_type,
        payload,
    )?];
    dispatch(connection, &command_id, &events, &now, |_, _| Ok(Value::Null))
}

fn delete_events(connection: &mut Connection, request: &Request) -> Result<Value, String> {
    let command_id = match &request.command_id {
        Some(value) => value.clone(),
        None => match request.command_kind.as_deref() {
            Some("pendingHostedSiteTerminal") => format!(
                "hosted-site-terminal-pending:{}:{}:{}",
                request.agent_id.as_deref().ok_or("Missing agentId.")?,
                request.operation_id.as_deref().ok_or("Missing operationId.")?,
                request.status.as_deref().ok_or("Missing status.")?
            ),
            Some("activeHostedSiteConversation") => format!(
                "hosted-site-active:{}:{}",
                request.agent_id.as_deref().ok_or("Missing agentId.")?,
                request.operation_id.as_deref().ok_or("Missing operationId.")?
            ),
            _ => return Err("Missing commandId.".to_string()),
        },
    };
    let transaction = connection
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .map_err(|error| error_parts(&error).0)?;
    transaction
        .execute(
            "DELETE FROM orchestration_events WHERE command_id = ?",
            [&command_id],
        )
        .map_err(|error| error_parts(&error).0)?;
    transaction
        .execute(
            "DELETE FROM orchestration_command_receipts WHERE command_id = ?",
            [&command_id],
        )
        .map_err(|error| error_parts(&error).0)?;
    transaction.commit().map_err(|error| error_parts(&error).0)?;
    Ok(Value::Null)
}

pub fn run(connection: &mut Connection, request: &Request) -> Result<Value, String> {
    match request.operation.as_str() {
        "bindProviderSession" => bind_session(connection, request),
        "deactivateProviderSessions" => deactivate_sessions(connection, request),
        "updateProviderSessionConfig" => update_session_config(connection, request),
        "saveThreadSummary" => save_summary(connection, request),
        "recordHostedSiteEvent" => record_hosted_event(connection, request),
        "deleteEventsAndReceipt" => delete_events(connection, request),
        _ => Err("Unknown provider sessions operation.".to_string()),
    }
}
