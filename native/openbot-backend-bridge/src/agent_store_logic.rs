use serde_json::{Map, Value, json};
use std::path::Path;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    Ok(json!({ "value": value }))
}

fn object_of(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
}

fn text_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    input.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn string_field(input: &Map<String, Value>, key: &str) -> Result<String, String> {
    Ok(text_field(input, key)?.to_string())
}

fn opt_text<'a>(input: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    input.get(key).and_then(Value::as_str)
}

fn flag(input: &Map<String, Value>, key: &str) -> bool {
    input.get(key).and_then(Value::as_bool) == Some(true)
}

fn optional_string_list(input: &Map<String, Value>, key: &str) -> Vec<String> {
    input
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn quote_name(name: &str) -> String {
    if name.is_empty() {
        return String::new();
    }
    if !name.contains('"') {
        return name.to_string();
    }
    name.replace('"', "\"\"")
}

fn hidden_tables(metadata_table: &str) -> String {
    format!("name NOT LIKE 'sqlite~_%' ESCAPE '~' AND name <> '{metadata_table}'")
}

fn statement_for(key: &str, metadata_table: &str, name: &str, names: &[String]) -> Option<String> {
    let hidden = hidden_tables(metadata_table);
    match key {
        "schemaList" => Some(format!(
            "SELECT name, sql FROM sqlite_master WHERE type = 'table' AND {hidden} ORDER BY name"
        )),
        "tableNames" => Some(format!(
            "SELECT name FROM sqlite_master WHERE type = 'table' AND {hidden}"
        )),
        "owners" => Some(format!(
            "SELECT table_name, owner_agent_id FROM {metadata_table}"
        )),
        "metadataCreate" => Some(format!(
            "CREATE TABLE IF NOT EXISTS {metadata_table} (table_name TEXT PRIMARY KEY, owner_agent_id TEXT NOT NULL, created_at TEXT NOT NULL)"
        )),
        "forgetRemoved" => Some(format!(
            "DELETE FROM {metadata_table} WHERE table_name NOT IN (SELECT name FROM sqlite_master WHERE type = 'table')"
        )),
        "claimNew" => Some(format!(
            "INSERT OR IGNORE INTO {metadata_table} (table_name, owner_agent_id, created_at) SELECT name, ?, ? FROM sqlite_master WHERE type = 'table' AND {hidden} AND name NOT IN (SELECT value FROM json_each(?))"
        )),
        "dropTable" => Some(format!("DROP TABLE \"{}\"", quote_name(name))),
        "rowCounts" => {
            let parts: Vec<String> = names
                .iter()
                .map(|table_name| {
                    format!(
                        "SELECT ? AS name, COUNT(*) AS row_count FROM \"{}\"",
                        quote_name(table_name)
                    )
                })
                .collect();
            Some(parts.join(" UNION ALL "))
        }
        _ => None,
    }
}

fn table_statement_op(input: &Map<String, Value>) -> Result<Value, String> {
    let key = text_field(input, "k")?;
    let name = opt_text(input, "n").unwrap_or("");
    let names = optional_string_list(input, "ns");
    Ok(Value::String(
        statement_for(key, "openbot_metadata", name, &names).unwrap_or_default(),
    ))
}

fn js_scalar_string(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(flag) => flag.to_string(),
        Value::Null => "null".to_string(),
        _ => String::new(),
    }
}

fn table_row_map_op(input: &Map<String, Value>) -> Result<Value, String> {
    let rows = input
        .get("r")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let want_number = flag(input, "w");
    let mut out = Map::new();
    for row in rows {
        let pair = row.as_array().ok_or_else(invalid)?;
        if pair.len() < 2 {
            return Err(invalid());
        }
        let Some(name) = pair[0].as_str() else {
            continue;
        };
        if want_number {
            if let Some(number) = pair[1].as_i64() {
                out.insert(name.to_string(), Value::from(number));
            }
        } else if let Some(owner) = pair[1].as_str()
            && !owner.is_empty()
        {
            out.insert(name.to_string(), Value::String(owner.to_string()));
        }
    }
    Ok(Value::Object(out))
}

fn table_failure_message(key: &str, name: &str, limit: Option<i64>) -> Result<String, String> {
    match key {
        "noTable" => Ok(format!("There is no table called {name}.")),
        "tooManyTables" => {
            let limit = limit.ok_or_else(invalid)?;
            Ok(format!(
                "There are already {limit} tables. Add columns or rows to a table that exists, or remove one you created."
            ))
        }
        "ownedByOther" => Ok(format!(
            "{name} was created by another agent. Ask that agent to remove it, or the user can remove it in agent settings."
        )),
        _ => Err(invalid()),
    }
}

fn table_failure_op(input: &Map<String, Value>) -> Result<Value, String> {
    let key = text_field(input, "k")?;
    let name = opt_text(input, "n").unwrap_or("");
    let limit = input.get("l").and_then(Value::as_i64);
    Ok(Value::String(table_failure_message(key, name, limit)?))
}

fn table_provision_op(input: &Map<String, Value>) -> Result<Value, String> {
    let shared_root = text_field(input, "r")?;
    let directory_path = Path::new(shared_root).join("Data");
    let file_path = directory_path.join("agent-data.db");
    Ok(json!({
        "d": directory_path.to_string_lossy().to_string(),
        "f": file_path.to_string_lossy().to_string(),
    }))
}

fn agent_database_limits() -> Value {
    let mut limits = Map::new();
    limits.insert("maxSqlLength".to_string(), Value::from(20_000));
    limits.insert("maxParameters".to_string(), Value::from(100));
    limits.insert("maxParameterBytes".to_string(), Value::from(1_000_000));
    limits.insert("maxRows".to_string(), Value::from(500));
    limits.insert("maxResultBytes".to_string(), Value::from(256_000));
    limits.insert("maxCellChars".to_string(), Value::from(2_000));
    limits.insert("maxPageCount".to_string(), Value::from(65_536));
    limits.insert("statementDeadlineMs".to_string(), Value::from(5_000));
    limits.insert("hostStartDeadlineMs".to_string(), Value::from(15_000));
    limits.insert("hostStartRetryDelayMs".to_string(), Value::from(30_000));
    limits.insert("maxHostStartRetryDelayMs".to_string(), Value::from(300_000));
    limits.insert("queueWaitMs".to_string(), Value::from(20_000));
    limits.insert("busyTimeoutMs".to_string(), Value::from(2_000));
    Value::Object(limits)
}

fn table_send_statement_op(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    out.insert("kind".to_string(), Value::String("statement".to_string()));
    out.insert(
        "databasePath".to_string(),
        Value::String(string_field(input, "db")?),
    );
    out.insert("mode".to_string(), Value::String(string_field(input, "m")?));
    out.insert("provision".to_string(), Value::Bool(flag(input, "p")));
    out.insert(
        "protectedTables".to_string(),
        input.get("t").cloned().unwrap_or(Value::Array(Vec::new())),
    );
    out.insert("sql".to_string(), Value::String(string_field(input, "q")?));
    out.insert(
        "parameters".to_string(),
        input.get("r").cloned().unwrap_or(Value::Array(Vec::new())),
    );
    out.insert("limits".to_string(), agent_database_limits());
    Ok(Value::Object(out))
}

fn table_summaries(
    rows: &[Value],
    owners: &Map<String, Value>,
    counts: &Map<String, Value>,
) -> Option<Vec<Value>> {
    let mut out: Vec<Value> = Vec::new();
    for row in rows {
        let pair = row.as_array()?;
        if pair.len() < 2 {
            return None;
        }
        let name = js_scalar_string(&pair[0]);
        let sql = if pair[1].is_null() {
            String::new()
        } else {
            js_scalar_string(&pair[1])
        };
        let owner = owners
            .get(&name)
            .and_then(Value::as_str)
            .map(|text| Value::String(text.to_string()))
            .unwrap_or(Value::Null);
        let count = counts.get(&name).cloned().unwrap_or(Value::Null);
        let mut summary = Map::new();
        summary.insert("name".to_string(), Value::String(name));
        summary.insert("ownerAgentId".to_string(), owner);
        summary.insert("rowCount".to_string(), count);
        summary.insert("sql".to_string(), Value::String(sql));
        out.push(Value::Object(summary));
    }
    Some(out)
}

fn shared_tables(summaries: &[Value]) -> Option<Vec<Value>> {
    let mut out: Vec<Value> = Vec::new();
    for summary in summaries {
        let record = summary.as_object()?;
        let name = record.get("name").and_then(Value::as_str)?;
        let mut shared = Map::new();
        shared.insert("name".to_string(), Value::String(name.to_string()));
        shared.insert(
            "ownerAgentId".to_string(),
            record.get("ownerAgentId").cloned().unwrap_or(Value::Null),
        );
        shared.insert(
            "rowCount".to_string(),
            record.get("rowCount").cloned().unwrap_or(Value::Null),
        );
        out.push(Value::Object(shared));
    }
    Some(out)
}

fn row_map(rows: &[Value], want_number: bool) -> Option<Map<String, Value>> {
    let mut out = Map::new();
    for row in rows {
        let pair = row.as_array()?;
        if pair.len() < 2 {
            return None;
        }
        let Some(name) = pair[0].as_str() else {
            continue;
        };
        if want_number {
            if let Some(number) = pair[1].as_i64() {
                out.insert(name.to_string(), Value::from(number));
            }
        } else if let Some(owner) = pair[1].as_str()
            && !owner.is_empty()
        {
            out.insert(name.to_string(), Value::String(owner.to_string()));
        }
    }
    Some(out)
}

fn column_strings(rows: &[Value], column: usize) -> Option<Vec<Value>> {
    let mut out = Vec::new();
    for row in rows {
        let cells = row.as_array()?;
        let text = match cells.get(column) {
            Some(value) => js_scalar_string(value),
            None => "undefined".to_string(),
        };
        out.push(Value::String(text));
    }
    Some(out)
}

fn state_string<'a>(state: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    state.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn encode_state(state: &Map<String, Value>) -> Result<String, String> {
    let value = Value::Object(state.clone());
    let text = serde_json::to_string(&value).map_err(|_| invalid())?;
    let mut out = String::with_capacity(text.len());
    for unit in text.encode_utf16() {
        if unit < 0x80 {
            if let Some(character) = char::from_u32(u32::from(unit)) {
                out.push(character);
            }
        } else {
            out.push_str(&format!("\\u{unit:04x}"));
        }
    }
    Ok(out)
}

fn step_value(
    state: Map<String, Value>,
    request: Option<Value>,
    result: Option<Value>,
) -> Result<Value, String> {
    let mut out = Map::new();
    out.insert("state".to_string(), Value::String(encode_state(&state)?));
    out.insert("request".to_string(), request.unwrap_or(Value::Null));
    out.insert("result".to_string(), result.unwrap_or(Value::Null));
    Ok(Value::Object(out))
}

fn request_step(state: Map<String, Value>, request: Value) -> Result<Value, String> {
    step_value(state, Some(request), None)
}

fn done_step(state: Map<String, Value>, result: Value) -> Result<Value, String> {
    step_value(state, None, Some(result))
}

fn ok_result(value: Value) -> Value {
    let mut out = Map::new();
    out.insert("ok".to_string(), Value::Bool(true));
    out.insert("value".to_string(), value);
    Value::Object(out)
}

fn failure_result(message: &str) -> Value {
    let mut out = Map::new();
    out.insert("ok".to_string(), Value::Bool(false));
    out.insert("message".to_string(), Value::String(message.to_string()));
    Value::Object(out)
}

fn flow_request(
    state: &Map<String, Value>,
    mode: &str,
    provision: bool,
    protected_tables: Vec<Value>,
    sql: String,
    parameters: Vec<Value>,
) -> Result<Value, String> {
    let mut out = Map::new();
    out.insert("kind".to_string(), Value::String("statement".to_string()));
    out.insert(
        "databasePath".to_string(),
        Value::String(state_string(state, "databasePath")?.to_string()),
    );
    out.insert("mode".to_string(), Value::String(mode.to_string()));
    out.insert("provision".to_string(), Value::Bool(provision));
    out.insert(
        "protectedTables".to_string(),
        Value::Array(protected_tables),
    );
    out.insert("sql".to_string(), Value::String(sql));
    out.insert("parameters".to_string(), Value::Array(parameters));
    out.insert(
        "limits".to_string(),
        state
            .get("limits")
            .cloned()
            .unwrap_or_else(agent_database_limits),
    );
    Ok(Value::Object(out))
}

fn read_request(
    state: &Map<String, Value>,
    sql: String,
    parameters: Vec<Value>,
) -> Result<Value, String> {
    flow_request(state, "read", false, Vec::new(), sql, parameters)
}

fn write_request(
    state: &Map<String, Value>,
    provision: bool,
    protected_tables: Vec<Value>,
    sql: String,
    parameters: Vec<Value>,
) -> Result<Value, String> {
    flow_request(state, "write", provision, protected_tables, sql, parameters)
}

fn metadata_sql(
    state: &Map<String, Value>,
    key: &str,
    name: &str,
    names: &[String],
) -> Result<String, String> {
    let metadata = state_string(state, "metadataTable")?;
    statement_for(key, metadata, name, names).ok_or_else(invalid)
}

struct FlowOutcome {
    ok: bool,
    value: Value,
    message: String,
}

fn flow_outcome(input: &Map<String, Value>) -> Result<FlowOutcome, String> {
    let outcome = input
        .get("o")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let ok = outcome
        .get("ok")
        .and_then(Value::as_bool)
        .ok_or_else(invalid)?;
    let value = outcome.get("value").cloned().unwrap_or(Value::Null);
    let message = outcome
        .get("message")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    Ok(FlowOutcome { ok, value, message })
}

fn rows_from_value(value: &Value) -> Result<Vec<Value>, String> {
    let record = value.as_object().ok_or_else(invalid)?;
    record
        .get("rows")
        .and_then(Value::as_array)
        .cloned()
        .ok_or_else(invalid)
}

fn write_result(value: &Value) -> Result<Value, String> {
    let record = value.as_object().ok_or_else(invalid)?;
    let mut out = Map::new();
    out.insert(
        "changes".to_string(),
        record.get("changes").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "lastInsertRowid".to_string(),
        record
            .get("lastInsertRowid")
            .cloned()
            .unwrap_or(Value::Null),
    );
    Ok(Value::Object(out))
}

fn finish_list(mut state: Map<String, Value>, summaries: Vec<Value>) -> Result<Value, String> {
    let flow = state_string(&state, "flow")?.to_string();
    if flow == "list" {
        return done_step(state, ok_result(Value::Array(summaries)));
    }
    if flow == "listShared" {
        let shared = shared_tables(&summaries).ok_or_else(invalid)?;
        return done_step(state, ok_result(Value::Array(shared)));
    }
    if flow != "remove" {
        return Err(invalid());
    }
    let wanted = state_string(&state, "wanted")?.to_string();
    let found = summaries.iter().find(|summary| {
        summary
            .get("name")
            .and_then(Value::as_str)
            .is_some_and(|name| name.to_lowercase() == wanted)
    });
    let Some(summary) = found.cloned() else {
        let name = state_string(&state, "name")?.to_string();
        let message = table_failure_message("noTable", &name, None)?;
        return done_step(state, failure_result(&message));
    };
    let table_name = summary
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?
        .to_string();
    let owner = summary.get("ownerAgentId").cloned().unwrap_or(Value::Null);
    if let Some(agent_id) = state.get("agentId").and_then(Value::as_str)
        && let Some(owner_id) = owner.as_str()
        && owner_id != agent_id
    {
        let message = table_failure_message("ownedByOther", &table_name, None)?;
        return done_step(state, failure_result(&message));
    }
    state.insert("tableName".to_string(), Value::String(table_name.clone()));
    state.insert(
        "stage".to_string(),
        Value::String("remove_drop".to_string()),
    );
    let sql = metadata_sql(&state, "dropTable", &table_name, &[])?;
    let request = write_request(&state, true, Vec::new(), sql, Vec::new())?;
    request_step(state, request)
}

fn advance_list_schema(
    mut state: Map<String, Value>,
    outcome: FlowOutcome,
) -> Result<Value, String> {
    if !outcome.ok {
        return done_step(state, failure_result(&outcome.message));
    }
    let rows = rows_from_value(&outcome.value)?;
    if rows.is_empty() {
        return finish_list(state, Vec::new());
    }
    state.insert("schemaRows".to_string(), Value::Array(rows));
    state.insert(
        "stage".to_string(),
        Value::String("list_owners".to_string()),
    );
    let sql = metadata_sql(&state, "owners", "", &[])?;
    let request = read_request(&state, sql, Vec::new())?;
    request_step(state, request)
}

fn advance_list_owners(
    mut state: Map<String, Value>,
    outcome: FlowOutcome,
) -> Result<Value, String> {
    let owner_rows = if outcome.ok {
        rows_from_value(&outcome.value)?
    } else {
        Vec::new()
    };
    let schema_rows = state
        .get("schemaRows")
        .and_then(Value::as_array)
        .cloned()
        .ok_or_else(invalid)?;
    let names = column_strings(&schema_rows, 0).ok_or_else(invalid)?;
    let mut string_names = Vec::new();
    let mut parameter_values = Vec::new();
    for name in names {
        let Some(text) = name.as_str() else {
            return Err(invalid());
        };
        string_names.push(text.to_string());
        parameter_values.push(Value::String(text.to_string()));
    }
    let sql = metadata_sql(&state, "rowCounts", "", &string_names)?;
    state.insert("ownerRows".to_string(), Value::Array(owner_rows));
    state.insert(
        "stage".to_string(),
        Value::String("list_counts".to_string()),
    );
    let request = read_request(&state, sql, parameter_values)?;
    request_step(state, request)
}

fn advance_list_counts(state: Map<String, Value>, outcome: FlowOutcome) -> Result<Value, String> {
    let count_rows = if outcome.ok {
        rows_from_value(&outcome.value)?
    } else {
        Vec::new()
    };
    let schema_rows = state
        .get("schemaRows")
        .and_then(Value::as_array)
        .cloned()
        .ok_or_else(invalid)?;
    let owner_rows = state
        .get("ownerRows")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let owners = row_map(&owner_rows, false).ok_or_else(invalid)?;
    let counts = row_map(&count_rows, true).ok_or_else(invalid)?;
    let summaries = table_summaries(&schema_rows, &owners, &counts).ok_or_else(invalid)?;
    finish_list(state, summaries)
}

fn execute_start(
    mut state: Map<String, Value>,
    input: &Map<String, Value>,
) -> Result<Value, String> {
    let sql = opt_text(input, "q").ok_or_else(invalid)?.to_string();
    let parameters = match input.get("p") {
        Some(Value::Array(items)) => items.clone(),
        None | Some(Value::Null) => Vec::new(),
        _ => return Err(invalid()),
    };
    let change = opt_text(input, "change").unwrap_or("").to_string();
    let agent_id = opt_text(input, "a").ok_or_else(invalid)?.to_string();
    state.insert("agentId".to_string(), Value::String(agent_id));
    state.insert("sql".to_string(), Value::String(sql.clone()));
    state.insert("parameters".to_string(), Value::Array(parameters.clone()));
    state.insert(
        "now".to_string(),
        Value::String(opt_text(input, "now").unwrap_or("").to_string()),
    );
    state.insert(
        "tableLimit".to_string(),
        input.get("t").cloned().unwrap_or(Value::from(64)),
    );
    if change.is_empty() || change == "none" {
        state.insert(
            "stage".to_string(),
            Value::String("execute_write_simple".to_string()),
        );
        let request = write_request(&state, false, Vec::new(), sql, parameters)?;
        request_step(state, request)
    } else if change == "create" || change == "drop" || change == "alter" {
        state.insert("change".to_string(), Value::String(change));
        state.insert(
            "stage".to_string(),
            Value::String("execute_table_names".to_string()),
        );
        let table_sql = metadata_sql(&state, "tableNames", "", &[])?;
        let request = read_request(&state, table_sql, Vec::new())?;
        request_step(state, request)
    } else {
        Err(invalid())
    }
}

fn advance_execute_write_simple(
    state: Map<String, Value>,
    outcome: FlowOutcome,
) -> Result<Value, String> {
    if !outcome.ok {
        return done_step(state, failure_result(&outcome.message));
    }
    done_step(state, ok_result(write_result(&outcome.value)?))
}

fn advance_query_read(state: Map<String, Value>, outcome: FlowOutcome) -> Result<Value, String> {
    if !outcome.ok {
        return done_step(state, failure_result(&outcome.message));
    }
    let record = outcome.value.as_object().ok_or_else(invalid)?;
    let mut value = Map::new();
    value.insert(
        "columns".to_string(),
        record.get("columns").cloned().ok_or_else(invalid)?,
    );
    value.insert(
        "rows".to_string(),
        record.get("rows").cloned().ok_or_else(invalid)?,
    );
    value.insert(
        "truncated".to_string(),
        record.get("truncated").cloned().ok_or_else(invalid)?,
    );
    done_step(state, ok_result(Value::Object(value)))
}

fn advance_execute_table_names(
    mut state: Map<String, Value>,
    outcome: FlowOutcome,
) -> Result<Value, String> {
    if !outcome.ok {
        return done_step(state, failure_result(&outcome.message));
    }
    let rows = rows_from_value(&outcome.value)?;
    let existing = column_strings(&rows, 0).ok_or_else(invalid)?;
    let change = state_string(&state, "change")?.to_string();
    if change == "create" {
        let limit = state
            .get("tableLimit")
            .and_then(Value::as_u64)
            .unwrap_or(64);
        if existing.len() as u64 >= limit {
            let message = table_failure_message("tooManyTables", "", Some(limit as i64))?;
            return done_step(state, failure_result(&message));
        }
    }
    state.insert("existing".to_string(), Value::Array(existing));
    state.insert(
        "stage".to_string(),
        Value::String("execute_owners".to_string()),
    );
    let sql = metadata_sql(&state, "owners", "", &[])?;
    let request = read_request(&state, sql, Vec::new())?;
    request_step(state, request)
}

fn advance_execute_owners(
    mut state: Map<String, Value>,
    outcome: FlowOutcome,
) -> Result<Value, String> {
    let owner_rows = if outcome.ok {
        rows_from_value(&outcome.value)?
    } else {
        Vec::new()
    };
    let owners = row_map(&owner_rows, false).ok_or_else(invalid)?;
    let agent_id = state_string(&state, "agentId")?.to_string();
    let mut protected = Vec::new();
    for (table, owner) in &owners {
        if owner.as_str() != Some(agent_id.as_str()) {
            protected.push(Value::String(table.clone()));
        }
    }
    let sql = state_string(&state, "sql")?.to_string();
    let parameters = state
        .get("parameters")
        .and_then(Value::as_array)
        .cloned()
        .ok_or_else(invalid)?;
    state.insert(
        "stage".to_string(),
        Value::String("execute_write".to_string()),
    );
    let request = write_request(&state, false, protected, sql, parameters)?;
    request_step(state, request)
}

fn advance_execute_write(
    mut state: Map<String, Value>,
    outcome: FlowOutcome,
) -> Result<Value, String> {
    if !outcome.ok {
        return done_step(state, failure_result(&outcome.message));
    }
    state.insert("writeResult".to_string(), write_result(&outcome.value)?);
    state.insert(
        "stage".to_string(),
        Value::String("execute_forget".to_string()),
    );
    let sql = metadata_sql(&state, "forgetRemoved", "", &[])?;
    let request = write_request(&state, true, Vec::new(), sql, Vec::new())?;
    request_step(state, request)
}

fn advance_execute_forget(
    mut state: Map<String, Value>,
    _outcome: FlowOutcome,
) -> Result<Value, String> {
    let agent_id = state_string(&state, "agentId")?.to_string();
    let now = state_string(&state, "now")?.to_string();
    let existing = state
        .get("existing")
        .and_then(Value::as_array)
        .cloned()
        .ok_or_else(invalid)?;
    let serialized = serde_json::to_string(&Value::Array(existing)).map_err(|_| invalid())?;
    let sql = metadata_sql(&state, "claimNew", "", &[])?;
    state.insert(
        "stage".to_string(),
        Value::String("execute_claim".to_string()),
    );
    let parameters = vec![
        Value::String(agent_id),
        Value::String(now),
        Value::String(serialized),
    ];
    let request = write_request(&state, true, Vec::new(), sql, parameters)?;
    request_step(state, request)
}

fn advance_execute_claim(
    state: Map<String, Value>,
    _outcome: FlowOutcome,
) -> Result<Value, String> {
    let result = state.get("writeResult").cloned().ok_or_else(invalid)?;
    done_step(state, ok_result(result))
}

fn advance_remove_drop(
    mut state: Map<String, Value>,
    outcome: FlowOutcome,
) -> Result<Value, String> {
    if !outcome.ok {
        return done_step(state, failure_result(&outcome.message));
    }
    state.insert(
        "stage".to_string(),
        Value::String("remove_forget".to_string()),
    );
    let sql = metadata_sql(&state, "forgetRemoved", "", &[])?;
    let request = write_request(&state, true, Vec::new(), sql, Vec::new())?;
    request_step(state, request)
}

fn advance_remove_forget(
    state: Map<String, Value>,
    _outcome: FlowOutcome,
) -> Result<Value, String> {
    let table_name = state_string(&state, "tableName")?.to_string();
    done_step(state, ok_result(Value::String(table_name)))
}

fn base_state(input: &Map<String, Value>, flow: &str) -> Result<Map<String, Value>, String> {
    let mut state = Map::new();
    state.insert("flow".to_string(), Value::String(flow.to_string()));
    state.insert(
        "databasePath".to_string(),
        Value::String(text_field(input, "db")?.to_string()),
    );
    state.insert(
        "metadataTable".to_string(),
        Value::String("openbot_metadata".to_string()),
    );
    state.insert("limits".to_string(), agent_database_limits());
    Ok(state)
}

fn table_flow_start_op(input: &Map<String, Value>) -> Result<Value, String> {
    let flow = text_field(input, "f")?.to_string();
    let state = base_state(input, &flow)?;
    match flow.as_str() {
        "list" | "listShared" => {
            let mut state = state;
            state.insert(
                "stage".to_string(),
                Value::String("list_schema".to_string()),
            );
            let sql = metadata_sql(&state, "schemaList", "", &[])?;
            let request = read_request(&state, sql, Vec::new())?;
            request_step(state, request)
        }
        "execute" => execute_start(state, input),
        "query" => {
            let mut state = state;
            let sql = text_field(input, "q")?.to_string();
            let parameters = match input.get("p") {
                Some(Value::Array(items)) => items.clone(),
                None | Some(Value::Null) => Vec::new(),
                _ => return Err(invalid()),
            };
            state.insert("stage".to_string(), Value::String("query_read".to_string()));
            let request = read_request(&state, sql, parameters)?;
            request_step(state, request)
        }
        "remove" => {
            let mut state = state;
            let name = text_field(input, "n")?.to_string();
            state.insert("name".to_string(), Value::String(name.clone()));
            let wanted = {
                let trimmed = name.trim();
                let mut lower = String::new();
                for character in trimmed.chars() {
                    lower.extend(character.to_lowercase());
                }
                Value::String(lower)
            };
            state.insert("wanted".to_string(), wanted);
            match opt_text(input, "a") {
                Some(agent_id) => {
                    state.insert("agentId".to_string(), Value::String(agent_id.to_string()));
                }
                None => {
                    state.insert("agentId".to_string(), Value::Null);
                }
            }
            state.insert(
                "stage".to_string(),
                Value::String("list_schema".to_string()),
            );
            let sql = metadata_sql(&state, "schemaList", "", &[])?;
            let request = read_request(&state, sql, Vec::new())?;
            request_step(state, request)
        }
        _ => Err(invalid()),
    }
}

fn table_flow_next_op(input: &Map<String, Value>) -> Result<Value, String> {
    let state_text = text_field(input, "s")?;
    let parsed: Value = serde_json::from_str(state_text).map_err(|_| invalid())?;
    let state = parsed.as_object().cloned().ok_or_else(invalid)?;
    let outcome = flow_outcome(input)?;
    let flow = state_string(&state, "flow")?.to_string();
    let stage = state_string(&state, "stage")?.to_string();
    match (flow.as_str(), stage.as_str()) {
        ("list" | "listShared" | "remove", "list_schema") => advance_list_schema(state, outcome),
        ("list" | "listShared" | "remove", "list_owners") => advance_list_owners(state, outcome),
        ("list" | "listShared" | "remove", "list_counts") => advance_list_counts(state, outcome),
        ("execute", "execute_write_simple") => advance_execute_write_simple(state, outcome),
        ("execute", "execute_table_names") => advance_execute_table_names(state, outcome),
        ("execute", "execute_owners") => advance_execute_owners(state, outcome),
        ("execute", "execute_write") => advance_execute_write(state, outcome),
        ("execute", "execute_forget") => advance_execute_forget(state, outcome),
        ("execute", "execute_claim") => advance_execute_claim(state, outcome),
        ("query", "query_read") => advance_query_read(state, outcome),
        ("remove", "remove_drop") => advance_remove_drop(state, outcome),
        ("remove", "remove_forget") => advance_remove_forget(state, outcome),
        _ => Err(invalid()),
    }
}

fn sqlite_constant(constants: Option<&Map<String, Value>>, key: &str) -> i64 {
    let full = match key {
        "attach" => "SQLITE_ATTACH",
        "detach" => "SQLITE_DETACH",
        "pragma" => "SQLITE_PRAGMA",
        "createVtable" => "SQLITE_CREATE_VTABLE",
        "function" => "SQLITE_FUNCTION",
        "insert" => "SQLITE_INSERT",
        "update" => "SQLITE_UPDATE",
        "delete" => "SQLITE_DELETE",
        "dropTable" => "SQLITE_DROP_TABLE",
        "dropVtable" => "SQLITE_DROP_VTABLE",
        "alterTable" => "SQLITE_ALTER_TABLE",
        "createTrigger" => "SQLITE_CREATE_TRIGGER",
        "dropTrigger" => "SQLITE_DROP_TRIGGER",
        "dropTempTrigger" => "SQLITE_DROP_TEMP_TRIGGER",
        "createTempTrigger" => "SQLITE_CREATE_TEMP_TRIGGER",
        "deny" => "SQLITE_DENY",
        "ok" => "SQLITE_OK",
        _ => "",
    };
    let value = constants.and_then(|map| map.get(full).or_else(|| map.get(key)));
    value
        .and_then(|entry| {
            entry
                .as_i64()
                .or_else(|| entry.as_f64().map(|number| number as i64))
        })
        .unwrap_or(0)
}

fn authorize_op(input: &Map<String, Value>) -> Result<Value, String> {
    let codes = input.get("k").and_then(Value::as_object);
    let code_of = |key: &str| sqlite_constant(codes, key);
    let action = input
        .get("a")
        .and_then(Value::as_i64)
        .or_else(|| {
            input
                .get("a")
                .and_then(Value::as_f64)
                .map(|value| value as i64)
        })
        .unwrap_or(-1);
    let first = opt_text(input, "b");
    let second = opt_text(input, "c");
    let trigger_or_view = opt_text(input, "d");
    let provisioning = flag(input, "p");
    let metadata_table = opt_text(input, "m").unwrap_or("");
    let module_pragmas = optional_string_list(input, "mp");
    let allowed_vtables = optional_string_list(input, "av");
    let denied_functions = optional_string_list(input, "df");
    let protected_tables = optional_string_list(input, "pt");
    let owned_by_another = |table: Option<&str>| -> i64 {
        if provisioning {
            return code_of("ok");
        }
        let Some(table_name) = table else {
            return code_of("ok");
        };
        let lowered = table_name.to_lowercase();
        if lowered.eq_ignore_ascii_case(metadata_table) || protected_tables.contains(&lowered) {
            code_of("deny")
        } else {
            code_of("ok")
        }
    };
    let result_code = if action == code_of("attach")
        || action == code_of("detach")
        || action == code_of("createTempTrigger")
    {
        code_of("deny")
    } else if action == code_of("pragma") {
        match (second, first) {
            (None, Some(first_text)) if module_pragmas.contains(&first_text.to_lowercase()) => {
                code_of("ok")
            }
            _ => code_of("deny"),
        }
    } else if action == code_of("createVtable") {
        match second {
            Some(second_text) if allowed_vtables.contains(&second_text.to_lowercase()) => {
                code_of("ok")
            }
            _ => code_of("deny"),
        }
    } else if action == code_of("function") {
        match second {
            Some(second_text) if denied_functions.contains(&second_text.to_lowercase()) => {
                code_of("deny")
            }
            _ => code_of("ok"),
        }
    } else if action == code_of("insert")
        || action == code_of("update")
        || action == code_of("delete")
    {
        if first.is_some_and(|name| name.eq_ignore_ascii_case(metadata_table))
            && !(provisioning && trigger_or_view.is_none())
        {
            code_of("deny")
        } else {
            code_of("ok")
        }
    } else if action == code_of("dropTable") || action == code_of("dropVtable") {
        owned_by_another(first)
    } else if action == code_of("alterTable")
        || action == code_of("createTrigger")
        || action == code_of("dropTrigger")
        || action == code_of("dropTempTrigger")
    {
        owned_by_another(second)
    } else {
        code_of("ok")
    };
    Ok(Value::from(result_code))
}

fn schema_version_decision_op(input: &Map<String, Value>) -> Result<Value, String> {
    let version = input.get("v").and_then(Value::as_i64).unwrap_or(0);
    let schema_version = input.get("s").and_then(Value::as_i64).unwrap_or(0);
    let mode = opt_text(input, "m").unwrap_or("");
    let decision = if version > schema_version {
        "newer"
    } else if mode == "write" && version < schema_version {
        "set"
    } else {
        "none"
    };
    Ok(Value::String(decision.to_string()))
}

fn evict_oldest_op(input: &Map<String, Value>) -> Result<Value, String> {
    let max_open = input.get("n").and_then(Value::as_i64).unwrap_or(0);
    let entries = input
        .get("e")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut entries: Vec<(String, f64)> = entries
        .iter()
        .filter_map(|item| {
            let pair = item.as_array()?;
            Some((
                pair.first()?.as_str()?.to_string(),
                pair.get(1)?.as_f64().unwrap_or(f64::INFINITY),
            ))
        })
        .collect();
    let mut closed: Vec<Value> = Vec::new();
    while (entries.len() as i64) >= max_open && !entries.is_empty() {
        let mut oldest: Option<usize> = None;
        let mut oldest_at = f64::INFINITY;
        for (index, (_, at)) in entries.iter().enumerate() {
            if *at < oldest_at {
                oldest_at = *at;
                oldest = Some(index);
            }
        }
        let Some(index) = oldest else {
            break;
        };
        let (key, _) = entries.remove(index);
        closed.push(Value::String(key));
    }
    Ok(Value::Array(closed))
}

fn close_path_keys_op(input: &Map<String, Value>) -> Result<Value, String> {
    let path = opt_text(input, "p").unwrap_or("");
    Ok(json!([format!("read:{path}"), format!("write:{path}")]))
}

fn cell_value_op(input: &Map<String, Value>) -> Result<Value, String> {
    let kind = opt_text(input, "k").unwrap_or("");
    let max_chars = input.get("x").and_then(Value::as_i64).unwrap_or(0);
    let result = match kind {
        "null" => Value::Null,
        "bytes" => json!({
            "blobBytes": input.get("bl").and_then(Value::as_i64).unwrap_or(0)
        }),
        "bigint" => {
            let text = opt_text(input, "bi").unwrap_or("");
            match text.parse::<i64>() {
                Ok(number) if number.abs() <= 9_007_199_254_740_991 => Value::from(number),
                _ => Value::String(text.to_string()),
            }
        }
        "number" => input.get("nv").cloned().unwrap_or(Value::Null),
        _ => {
            let text = opt_text(input, "tx").unwrap_or("");
            let chars: Vec<char> = text.chars().collect();
            if (chars.len() as i64) > max_chars {
                let head: String = chars.iter().take(max_chars.max(0) as usize).collect();
                Value::String(format!("{head}\u{2026}"))
            } else {
                Value::String(text.to_string())
            }
        }
    };
    Ok(result)
}

fn write_result_op(input: &Map<String, Value>) -> Result<Value, String> {
    let changes = input.get("c").and_then(Value::as_f64).unwrap_or(0.0);
    let rowid = if let Some(Value::String(text)) = input.get("rb") {
        match text.parse::<i64>() {
            Ok(number) if number.abs() <= 9_007_199_254_740_991 => Value::from(number),
            _ => Value::Null,
        }
    } else {
        input.get("rn").cloned().unwrap_or(Value::Null)
    };
    Ok(json!({
        "columns": [],
        "rows": [],
        "truncated": false,
        "changes": changes,
        "lastInsertRowid": rowid,
    }))
}

fn path_basename(path: &str) -> String {
    if path.is_empty() {
        return String::new();
    }
    Path::new(path)
        .file_name()
        .map(|name| name.to_string_lossy().to_string())
        .unwrap_or_default()
}

fn replace_all_text(text: &str, search: &str, replacement: &str) -> String {
    if search.is_empty() {
        return text.to_string();
    }
    text.replace(search, replacement)
}

fn redact_failure_op(input: &Map<String, Value>) -> Result<Value, String> {
    let failure = input
        .get("f")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let database_path = opt_text(input, "p").unwrap_or("");
    let mut out = failure.clone();
    if let Some(Value::String(message)) = failure.get("message") {
        out.insert(
            "message".to_string(),
            Value::String(replace_all_text(
                message,
                database_path,
                &path_basename(database_path),
            )),
        );
    }
    Ok(Value::Object(out))
}

fn database_failure_op(input: &Map<String, Value>) -> Result<Value, String> {
    let code = input.get("c").and_then(Value::as_i64).or_else(|| {
        input
            .get("c")
            .and_then(Value::as_f64)
            .map(|value| value as i64)
    });
    let message = opt_text(input, "m").unwrap_or("");
    let mode = opt_text(input, "o").unwrap_or("");
    let database_path = opt_text(input, "p").unwrap_or("");
    let redacted = replace_all_text(message, database_path, &path_basename(database_path));
    let full = 13i64;
    let busy = 5i64;
    let readonly = 8i64;
    let (kind, text) = if code == Some(full) {
        (
            "size-limit",
            "The shared database reached its 256 MB limit. Delete rows or tables that are no longer needed.",
        )
    } else if mode == "write" && code.is_some_and(|value| (value & 0xff) == readonly) {
        (
            "sqlite",
            "Nothing was saved, because OpenBot does not have permission to change the shared tables file or its Data folder. The user account that runs OpenBot needs permission to change that folder and the files in it.",
        )
    } else if code == Some(busy) {
        (
            "busy",
            "The shared database was busy with another statement. Try the call again.",
        )
    } else if message.to_lowercase().contains("not authorized") {
        (
            "not-authorized",
            "SQLite refused part of this statement. ATTACH, DETACH, PRAGMA, VACUUM, extensions, and TEMP triggers are not available, and a table another agent created cannot be dropped, altered, or given a trigger.",
        )
    } else {
        ("sqlite", redacted.as_str())
    };
    let mut out = Map::new();
    out.insert("kind".to_string(), Value::String(kind.to_string()));
    out.insert("message".to_string(), Value::String(text.to_string()));
    if let Some(code_value) = code {
        out.insert("sqliteCode".to_string(), Value::from(code_value));
    }
    Ok(Value::Object(out))
}

fn reopen_chmod_list_op(input: &Map<String, Value>) -> Result<Value, String> {
    let entries = input
        .get("e")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut targets: Vec<Value> = Vec::new();
    for entry in entries {
        let record = entry.as_object().ok_or_else(invalid)?;
        if flag(record, "o") {
            continue;
        }
        let Some(mode) = record.get("m").and_then(Value::as_i64) else {
            continue;
        };
        let bits = record.get("b").and_then(Value::as_i64).unwrap_or(0);
        let path = record.get("p").and_then(Value::as_str).unwrap_or("");
        targets.push(json!([path, mode | bits]));
    }
    Ok(Value::Array(targets))
}

fn host_message_op(input: &Map<String, Value>) -> Result<Value, String> {
    let kind = input.get("k").and_then(Value::as_i64).unwrap_or(0);
    let text = match kind {
        0 => format!(
            "{} does not exist yet. Write something to it first.",
            opt_text(input, "b").unwrap_or("")
        ),
        1 => format!(
            "A newer version of OpenBot made the shared tables file (schema {}; this version reads {}). Nothing was read or changed. Install the newer version of OpenBot to use the shared tables.",
            input.get("d").and_then(Value::as_i64).unwrap_or(0),
            input.get("m").and_then(Value::as_i64).unwrap_or(0)
        ),
        _ => "Shared data is unavailable in this build.".to_string(),
    };
    Ok(Value::String(text))
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object_of(&request)?;
    let op = text_field(input, "op")?;
    let value = match op {
        "agentStoreLogic.hostMessage" => host_message_op(input)?,
        "agentStoreLogic.tableStatement" => table_statement_op(input)?,
        "agentStoreLogic.tableRowMap" => table_row_map_op(input)?,
        "agentStoreLogic.tableFailure" => table_failure_op(input)?,
        "agentStoreLogic.tableProvision" => table_provision_op(input)?,
        "agentStoreLogic.tss" => table_send_statement_op(input)?,
        "agentStoreLogic.tfs" => table_flow_start_op(input)?,
        "agentStoreLogic.tfn" => table_flow_next_op(input)?,
        "agentStoreLogic.authorize" => authorize_op(input)?,
        "agentStoreLogic.sv" => schema_version_decision_op(input)?,
        "agentStoreLogic.evictOldest" => evict_oldest_op(input)?,
        "agentStoreLogic.cpk" => close_path_keys_op(input)?,
        "agentStoreLogic.cellValue" => cell_value_op(input)?,
        "agentStoreLogic.writeResult" => write_result_op(input)?,
        "agentStoreLogic.rf" => redact_failure_op(input)?,
        "agentStoreLogic.df" => database_failure_op(input)?,
        "agentStoreLogic.rcl" => reopen_chmod_list_op(input)?,
        _ => return Err(invalid()),
    };
    value_result(value)
}
