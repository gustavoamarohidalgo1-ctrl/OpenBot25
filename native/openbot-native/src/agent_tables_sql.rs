use serde_json::{Map, Value};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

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
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_agent_tables_sql_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| {
        let text = unsafe { CStr::from_ptr(input) }.to_str().ok()?;
        let request: Value = serde_json::from_str(text).ok()?;
        let response = match run(request) {
            Ok(result) => serde_json::json!({ "ok": true, "result": result }).to_string(),
            Err(code) => serde_json::json!({ "ok": false, "code": code }).to_string(),
        };
        CString::new(response).ok().map(CString::into_raw)
    });
    caught.ok().flatten().unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::run;
    use serde_json::json;

    #[test]
    fn evaluates_agent_tables_sql_provision() {
        let res = run(json!({
            "op": "agentTableWantedAll",
            "input": { "name": "clientes_café" }
        }))
        .expect("wanted");
        assert!(res.get("value").is_some());
    }
}
