use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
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

fn js_scalar_string(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(flag) => flag.to_string(),
        Value::Null => "null".to_string(),
        _ => String::new(),
    }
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
        } else if let Some(owner) = pair[1].as_str() {
            match owner.len() {
                0 => {}
                _ => {
                    out.insert(name.to_string(), Value::String(owner.to_string()));
                }
            }
        }
    }
    Some(out)
}

fn find_table_index(wanted: &str, names: &[String]) -> Option<usize> {
    names.iter().position(|name| name.to_ascii_lowercase() == wanted)
}

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn text_of<'a>(input: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    input.get(key).and_then(Value::as_str)
}

fn flag(input: &Map<String, Value>, key: &str) -> bool {
    input.get(key).and_then(Value::as_bool) == Some(true)
}

fn text_field<'a>(request: &'a Value, key: &str) -> Result<&'a str, String> {
    request
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(invalid)
}

fn string_list(request: &Value, key: &str) -> Result<Vec<String>, String> {
    let items = request
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut out: Vec<String> = Vec::new();
    for item in items {
        let Some(text) = item.as_str() else {
            return Err(invalid());
        };
        out.push(text.to_string());
    }
    Ok(out)
}

fn failure_message(key: &str, request: &Value) -> Result<Value, String> {
    match key {
        "noTable" => {
            let name = text_field(request, "name")?;
            Ok(Value::String(format!("There is no table called {name}.")))
        }
        "tooManyTables" => {
            let limit = request.get("limit").and_then(Value::as_i64).ok_or_else(invalid)?;
            Ok(Value::String(format!(
                "There are already {limit} tables. Add columns or rows to a table that exists, or remove one you created."
            )))
        }
        "ownedByOther" => {
            let table = text_field(request, "name")?;
            Ok(Value::String(format!(
                "{table} was created by another agent. Ask that agent to remove it, or the user can remove it in agent settings."
            )))
        }
        _ => Err(invalid()),
    }
}

fn failure_text(key: &str, request: &Value) -> Result<String, String> {
    match failure_message(key, request)? {
        Value::String(text) => Ok(text),
        _ => Err(invalid()),
    }
}

fn send_statement(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    out.insert("kind".to_string(), Value::String("statement".to_string()));
    out.insert(
        "databasePath".to_string(),
        Value::String(text_of(input, "databasePath").ok_or_else(invalid)?.to_string()),
    );
    out.insert(
        "mode".to_string(),
        Value::String(text_of(input, "mode").ok_or_else(invalid)?.to_string()),
    );
    out.insert(
        "provision".to_string(),
        Value::Bool(flag(input, "provision")),
    );
    out.insert(
        "protectedTables".to_string(),
        input.get("protectedTables").cloned().unwrap_or(Value::Array(Vec::new())),
    );
    out.insert(
        "sql".to_string(),
        Value::String(text_of(input, "sql").ok_or_else(invalid)?.to_string()),
    );
    out.insert(
        "parameters".to_string(),
        input.get("parameters").cloned().unwrap_or(Value::Array(Vec::new())),
    );
    out.insert("limits".to_string(), input.get("limits").cloned().unwrap_or(Value::Null));
    Ok(Value::Object(out))
}

fn wanted_name(input: &Map<String, Value>) -> Result<Value, String> {
    let name = text_of(input, "name").ok_or_else(invalid)?;
    let trimmed = name.trim();
    let mut lower = String::new();
    for character in trimmed.chars() {
        lower.extend(character.to_lowercase());
    }
    Ok(Value::String(lower))
}

fn provision_paths(input: &Map<String, Value>) -> Result<Value, String> {
    let shared_root = text_of(input, "sharedRoot").ok_or_else(invalid)?;
    let directory = text_of(input, "directory").ok_or_else(invalid)?;
    let file_name = text_of(input, "fileName").ok_or_else(invalid)?;
    let directory_path = std::path::Path::new(shared_root).join(directory);
    let file_path = directory_path.join(file_name);
    let mut out = Map::new();
    out.insert(
        "directoryPath".to_string(),
        Value::String(directory_path.to_string_lossy().to_string()),
    );
    out.insert(
        "filePath".to_string(),
        Value::String(file_path.to_string_lossy().to_string()),
    );
    Ok(Value::Object(out))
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
    out.insert("protectedTables".to_string(), Value::Array(protected_tables));
    out.insert("sql".to_string(), Value::String(sql));
    out.insert("parameters".to_string(), Value::Array(parameters));
    out.insert(
        "limits".to_string(),
        state.get("limits").cloned().unwrap_or(Value::Null),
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
        .get("outcome")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let ok = outcome.get("ok").and_then(Value::as_bool).ok_or_else(invalid)?;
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
        let mut request = Map::new();
        request.insert("name".to_string(), Value::String(name));
        let message = failure_text("noTable", &Value::Object(request))?;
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
        let mut request = Map::new();
        request.insert("name".to_string(), Value::String(table_name.clone()));
        let message = failure_text("ownedByOther", &Value::Object(request))?;
        return done_step(state, failure_result(&message));
    }
    state.insert("tableName".to_string(), Value::String(table_name.clone()));
    state.insert("stage".to_string(), Value::String("remove_drop".to_string()));
    let sql = metadata_sql(&state, "dropTable", &table_name, &[])?;
    let request = write_request(&state, true, Vec::new(), sql, Vec::new())?;
    request_step(state, request)
}

fn advance_list_schema(mut state: Map<String, Value>, outcome: FlowOutcome) -> Result<Value, String> {
    if !outcome.ok {
        return done_step(state, failure_result(&outcome.message));
    }
    let rows = rows_from_value(&outcome.value)?;
    if rows.is_empty() {
        return finish_list(state, Vec::new());
    }
    state.insert("schemaRows".to_string(), Value::Array(rows));
    state.insert("stage".to_string(), Value::String("list_owners".to_string()));
    let sql = metadata_sql(&state, "owners", "", &[])?;
    let request = read_request(&state, sql, Vec::new())?;
    request_step(state, request)
}

fn advance_list_owners(mut state: Map<String, Value>, outcome: FlowOutcome) -> Result<Value, String> {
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
    state.insert("stage".to_string(), Value::String("list_counts".to_string()));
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
    let sql = text_of(input, "sql").ok_or_else(invalid)?.to_string();
    let parameters = match input.get("parameters") {
        Some(Value::Array(items)) => items.clone(),
        None | Some(Value::Null) => Vec::new(),
        _ => return Err(invalid()),
    };
    let change = text_of(input, "change").unwrap_or("").to_string();
    let agent_id = text_of(input, "agentId").ok_or_else(invalid)?.to_string();
    state.insert("agentId".to_string(), Value::String(agent_id));
    state.insert("sql".to_string(), Value::String(sql.clone()));
    state.insert("parameters".to_string(), Value::Array(parameters.clone()));
    state.insert(
        "now".to_string(),
        Value::String(text_of(input, "now").unwrap_or("").to_string()),
    );
    state.insert(
        "tableLimit".to_string(),
        input.get("tableLimit").cloned().unwrap_or(Value::from(64)),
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
            let mut request = Map::new();
            request.insert("name".to_string(), Value::String(String::new()));
            request.insert("limit".to_string(), Value::from(limit));
            let message = failure_text("tooManyTables", &Value::Object(request))?;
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
        Value::String(text_of(input, "databasePath").ok_or_else(invalid)?.to_string()),
    );
    state.insert(
        "metadataTable".to_string(),
        Value::String(
            text_of(input, "metadataTable")
                .unwrap_or("openbot_metadata")
                .to_string(),
        ),
    );
    state.insert(
        "limits".to_string(),
        input.get("limits").cloned().unwrap_or(Value::Null),
    );
    Ok(state)
}

fn flow_start(input: &Map<String, Value>) -> Result<Value, String> {
    let flow = text_of(input, "flow").ok_or_else(invalid)?.to_string();
    let state = base_state(input, &flow)?;
    match flow.as_str() {
        "list" | "listShared" => {
            let mut state = state;
            state.insert("stage".to_string(), Value::String("list_schema".to_string()));
            let sql = metadata_sql(&state, "schemaList", "", &[])?;
            let request = read_request(&state, sql, Vec::new())?;
            request_step(state, request)
        }
        "execute" => execute_start(state, input),
        "query" => {
            let mut state = state;
            let sql = text_of(input, "sql").ok_or_else(invalid)?.to_string();
            let parameters = match input.get("parameters") {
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
            let name = text_of(input, "name").ok_or_else(invalid)?.to_string();
            state.insert("name".to_string(), Value::String(name));
            state.insert("wanted".to_string(), wanted_name(input)?);
            match text_of(input, "agentId") {
                Some(agent_id) => {
                    state.insert("agentId".to_string(), Value::String(agent_id.to_string()));
                }
                None => {
                    state.insert("agentId".to_string(), Value::Null);
                }
            }
            state.insert("stage".to_string(), Value::String("list_schema".to_string()));
            let sql = metadata_sql(&state, "schemaList", "", &[])?;
            let request = read_request(&state, sql, Vec::new())?;
            request_step(state, request)
        }
        _ => Err(invalid()),
    }
}

fn flow_next(input: &Map<String, Value>) -> Result<Value, String> {
    let state_text = text_of(input, "state").ok_or_else(invalid)?;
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

fn flow_input(request: &Value) -> Result<Value, String> {
    let raw = request.get("input").ok_or_else(invalid)?;
    if let Some(text) = raw.as_str() {
        serde_json::from_str(text).map_err(|_| invalid())
    } else {
        Ok(raw.clone())
    }
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "agentTableStatementAll" => {
            let key = text_field(&request, "key")?;
            let metadata_table = text_field(&request, "metadataTable")?.to_string();
            let name = text_field(&request, "name")?.to_string();
            let names = string_list(&request, "names")?;
            let stored = match statement_for(key, &metadata_table, &name, &names) {
                Some(sql) => Value::String(sql),
                None => Value::Null,
            };
            value_result(stored)
        }
        "agentTableQuoteAll" => {
            let name = text_field(&request, "name")?;
            value_result(Value::String(quote_name(name)))
        }
        "agentTableRowMapAll" => {
            let rows = request
                .get("rows")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let want_number = request.get("wantNumber").and_then(Value::as_bool) == Some(true);
            let map = row_map(rows, want_number).ok_or_else(invalid)?;
            value_result(Value::Object(map))
        }
        "agentTableFailureAll" => {
            let key = text_field(&request, "key")?.to_string();
            value_result(failure_message(&key, &request)?)
        }
        "agentTableSendAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(send_statement(input)?)
        }
        "agentTableProvisionAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(provision_paths(input)?)
        }
        "agentTableWantedAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(wanted_name(input)?)
        }
        "agentTableFindAll" => {
            let wanted = text_field(&request, "wanted")?.to_string();
            let names = string_list(&request, "names")?;
            let found = match find_table_index(&wanted, &names) {
                Some(index) => Value::from(index),
                None => Value::Null,
            };
            value_result(found)
        }
        "agentTableSharedAll" => {
            let summaries = request
                .get("summaries")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let shared = shared_tables(summaries).ok_or_else(invalid)?;
            value_result(Value::Array(shared))
        }
        "agentTableSummariesAll" => {
            let rows = request
                .get("rows")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let owners = request
                .get("owners")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            let counts = request
                .get("counts")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            let summaries = table_summaries(rows, owners, counts).ok_or_else(invalid)?;
            value_result(Value::Array(summaries))
        }
        "agentTableFlowStart" => {
            let input = flow_input(&request)?;
            let input = input.as_object().ok_or_else(invalid)?;
            value_result(flow_start(input)?)
        }
        "agentTableFlowNext" => {
            let input = flow_input(&request)?;
            let input = input.as_object().ok_or_else(invalid)?;
            value_result(flow_next(input)?)
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_agent_tables_sql_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_agent_tables_sql_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
