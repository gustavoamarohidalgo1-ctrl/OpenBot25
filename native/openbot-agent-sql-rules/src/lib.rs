use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const SEMI: usize = 0;
const START: usize = 1;
const OTHER: usize = 2;
const EXPLAIN: usize = 3;
const CREATE: usize = 4;
const TEMP: usize = 5;
const TRIGGER: usize = 6;
const END: usize = 7;

const TRANSITIONS: [[usize; 8]; 8] = [
    [1, 0, 2, 3, 4, 2, 2, 2],
    [1, 1, 2, 3, 4, 2, 2, 2],
    [1, 2, 2, 2, 2, 2, 2, 2],
    [1, 3, 3, 2, 4, 2, 2, 2],
    [1, 4, 2, 2, 2, 4, 5, 2],
    [6, 5, 5, 5, 5, 5, 5, 5],
    [6, 6, 5, 5, 5, 5, 5, 7],
    [1, 7, 5, 5, 5, 5, 5, 5],
];






fn invalid() -> String {
    "invalidRequest".to_string()
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

struct Scanned {
    words: Vec<String>,
    has_trailing: bool,
    unterminated: bool,
    placeholders: Option<usize>,
}

fn keyword_token(word: &str) -> usize {
    match word {
        "explain" => EXPLAIN,
        "create" => CREATE,
        "temp" | "temporary" => TEMP,
        "trigger" => TRIGGER,
        "end" => END,
        _ => OTHER,
    }
}

fn is_ws(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

fn find_byte(bytes: &[u8], needle: u8, from: usize) -> Option<usize> {
    (from..bytes.len()).find(|index| bytes[*index] == needle)
}

fn find_pair(bytes: &[u8], first: u8, second: u8, from: usize) -> Option<usize> {
    (from + 1..bytes.len()).find(|index| bytes[*index - 1] == first && bytes[*index] == second)
}

fn scan_statement(sql: &str) -> Scanned {
    let bytes = sql.as_bytes();
    let mut words: Vec<String> = Vec::new();
    let mut depth = 0usize;
    let mut index = 0usize;
    let mut state = 0usize;
    let mut ended = false;
    let mut has_trailing = false;
    let mut placeholders: Option<usize> = Some(0);
    macro_rules! see {
        ($token:expr) => {{
            let token = $token;
            if ended && token != SEMI {
                has_trailing = true;
            }
            state = TRANSITIONS[state][token];
            if state == START {
                ended = true;
            }
        }};
    }
    while index < bytes.len() {
        let character = bytes[index];
        if character == b'?' {
            if placeholders.is_some() {
                let next_is_digit = bytes.get(index + 1).is_some_and(u8::is_ascii_digit);
                placeholders = if next_is_digit {
                    None
                } else {
                    placeholders.map(|count| count + 1)
                };
            }
            see!(OTHER);
            index += 1;
            continue;
        }
        if matches!(character, b':' | b'@' | b'$') {
            placeholders = None;
        }
        if character == b'-' && bytes.get(index + 1) == Some(&b'-') {
            index = find_byte(bytes, b'\n', index).map_or(bytes.len(), |newline| newline + 1);
            continue;
        }
        if character == b'/' && bytes.get(index + 1) == Some(&b'*') {
            let Some(end) = find_pair(bytes, b'*', b'/', index + 2) else {
                return Scanned {
                    words,
                    has_trailing,
                    unterminated: true,
                    placeholders: None,
                };
            };
            index = end + 1;
            continue;
        }
        if matches!(character, b'x' | b'X') && bytes.get(index + 1) == Some(&b'\'') {
            let Some(end) = find_byte(bytes, b'\'', index + 2) else {
                return Scanned {
                    words,
                    has_trailing,
                    unterminated: true,
                    placeholders: None,
                };
            };
            see!(OTHER);
            index = end + 1;
            continue;
        }
        if matches!(character, b'\'' | b'"' | b'`') {
            index += 1;
            loop {
                let Some(end) = find_byte(bytes, character, index) else {
                    return Scanned {
                        words,
                        has_trailing,
                        unterminated: true,
                        placeholders: None,
                    };
                };
                if bytes.get(end + 1) == Some(&character) {
                    index = end + 2;
                    continue;
                }
                index = end + 1;
                break;
            }
            see!(OTHER);
            continue;
        }
        if character == b'[' {
            let Some(end) = find_byte(bytes, b']', index + 1) else {
                return Scanned {
                    words,
                    has_trailing,
                    unterminated: true,
                    placeholders: None,
                };
            };
            see!(OTHER);
            index = end + 1;
            continue;
        }
        if character == b'(' {
            see!(OTHER);
            depth += 1;
            index += 1;
            continue;
        }
        if character == b')' {
            see!(OTHER);
            depth = depth.saturating_sub(1);
            index += 1;
            continue;
        }
        if character == b';' {
            see!(SEMI);
            index += 1;
            continue;
        }
        if character.is_ascii_alphabetic() || character == b'_' {
            let mut end = index;
            while end < bytes.len()
                && (bytes[end].is_ascii_alphanumeric() || matches!(bytes[end], b'_' | b'$'))
            {
                end += 1;
            }
            let word = sql[index..end].to_ascii_lowercase();
            let token = keyword_token(&word);
            see!(token);
            if depth == 0 {
                words.push(word);
            }
            index = end;
            continue;
        }
        if !is_ws(character) {
            see!(OTHER);
        }
        index += 1;
    }
    Scanned {
        words,
        has_trailing,
        unterminated: false,
        placeholders,
    }
}

fn refusal(word: &str) -> Option<&'static str> {
    match word {
        "attach" => Some("ATTACH is not available. Every table is already in the one shared database."),
        "detach" => Some("DETACH is not available."),
        "vacuum" => Some("VACUUM is not available."),
        "pragma" => Some("PRAGMA is not available. Use list_tables to read the schema of a table."),
        "analyze" => Some("ANALYZE is not available."),
        "reindex" => Some("REINDEX is not available."),
        "begin" | "commit" | "end" | "rollback" | "savepoint" | "release" => {
            Some("Each call runs one statement in its own transaction.")
        }
        _ => None,
    }
}

fn is_read(word: &str) -> bool {
    matches!(word, "select" | "values" | "explain")
}

fn is_write(word: &str) -> bool {
    matches!(
        word,
        "insert" | "replace" | "update" | "delete" | "create" | "alter" | "drop"
    )
}

fn is_with_target(word: &str) -> bool {
    matches!(word, "select" | "values" | "insert" | "replace" | "update" | "delete")
}

fn failure(message: String) -> Value {
    let mut result = Map::new();
    result.insert("ok".to_string(), Value::Bool(false));
    result.insert("message".to_string(), Value::String(message));
    Value::Object(result)
}

fn success_value(value: Value) -> Value {
    let mut result = Map::new();
    result.insert("ok".to_string(), Value::Bool(true));
    result.insert("value".to_string(), value);
    Value::Object(result)
}

fn check_sql(sql: &str, mode: &str, max_sql_length: usize) -> Value {
    let trimmed_len = sql
        .trim_matches([' ', '\t', '\n', '\r', '\u{000b}', '\u{000c}'])
        .len();
    if trimmed_len == 0 {
        return failure("Send a SQL statement.".to_string());
    }
    if sql.len() > max_sql_length {
        return failure(format!("A statement may be at most {max_sql_length} characters."));
    }
    let scanned = scan_statement(sql);
    if scanned.unterminated {
        return failure("This statement has an unterminated string, identifier, or comment.".to_string());
    }
    if scanned.has_trailing {
        return failure(
            "Send one SQL statement per call. Everything after the first statement would be ignored."
                .to_string(),
        );
    }
    let Some(first) = scanned.words.first() else {
        return failure("Send a SQL statement.".to_string());
    };
    if let Some(message) = refusal(first) {
        return failure(message.to_string());
    }
    let effective: Option<String> = if first == "with" {
        scanned
            .words
            .iter()
            .skip(1)
            .find(|word| is_with_target(word))
            .cloned()
    } else {
        Some(first.clone())
    };
    let Some(effective) = effective else {
        return failure("A WITH clause must end in SELECT, INSERT, UPDATE, or DELETE.".to_string());
    };
    let upper = effective.to_ascii_uppercase();
    if mode == "read" {
        if is_read(&effective) {
            return success_value(Value::String(sql.to_string()));
        }
        if is_write(&effective) {
            return failure(format!("Use execute_data for {upper}. query_data only reads."));
        }
        return failure(format!("{upper} is not available. query_data runs SELECT."));
    }
    if is_write(&effective) {
        return success_value(Value::String(sql.to_string()));
    }
    if is_read(&effective) {
        return failure("Use query_data to read rows. execute_data changes data.".to_string());
    }
    failure(format!("{upper} is not available."))
}

fn schema_change(sql: &str) -> Option<String> {
    match scan_statement(sql).words.first().map(String::as_str) {
        Some(word @ ("create" | "drop" | "alter")) => Some(word.to_string()),
        _ => None,
    }
}

fn match_placeholders(sql: &str, parameters: Vec<Value>) -> Value {
    let scanned = scan_statement(sql);
    let expected: Option<usize> = if scanned.unterminated || scanned.has_trailing {
        None
    } else {
        scanned.placeholders
    };
    if expected.is_none() || expected == Some(parameters.len()) {
        return success_value(Value::Array(parameters));
    }
    let expected = expected.unwrap();
    let placeholders = if expected == 1 {
        "1 ? placeholder".to_string()
    } else {
        format!("{expected} ? placeholders")
    };
    let values = if parameters.len() == 1 {
        "1 value".to_string()
    } else {
        format!("{} values", parameters.len())
    };
    failure(format!(
        "This statement has {placeholders}, but params has {values}. Give one value for each ? in order."
    ))
}

fn check_parameters(value: &Value, sql: &str, max_parameters: usize, max_bytes: usize) -> Value {
    if value.is_null() {
        return match_placeholders(sql, Vec::new());
    }
    let Value::Array(items) = value else {
        return failure(
            "params must be an array of values, one for each ? placeholder in order.".to_string(),
        );
    };
    if items.len() > max_parameters {
        return failure(format!(
            "A statement may take at most {max_parameters} parameters."
        ));
    }
    let mut parameters: Vec<Value> = Vec::new();
    let mut bytes = 0usize;
    for entry in items {
        match entry {
            Value::Null => parameters.push(Value::Null),
            Value::Bool(flag) => parameters.push(Value::Number(if *flag { 1.into() } else { 0.into() })),
            Value::Number(number) => {
                let Some(number_value) = number.as_f64() else {
                    return failure("A number parameter must be finite.".to_string());
                };
                if !number_value.is_finite() {
                    return failure("A number parameter must be finite.".to_string());
                }
                parameters.push(entry.clone());
            }
            Value::String(text) => {
                bytes += text.len();
                parameters.push(entry.clone());
            }
            _ => return failure("Parameters must be text, numbers, booleans, or null.".to_string()),
        }
    }
    if bytes > max_bytes {
        return failure("The parameters together are too large. Write fewer rows per call.".to_string());
    }
    match_placeholders(sql, parameters)
}

fn required_string(request: &Value, field: &str) -> Result<String, String> {
    match request.get(field) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn required_limit(request: &Value, field: &str) -> Result<usize, String> {
    let limit = match request.get(field) {
        Some(Value::Number(number)) => number.as_i64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    if limit < 0 {
        return Err(invalid());
    }
    Ok(limit as usize)
}

fn check_sql_op(request: &Value) -> Result<Value, String> {
    let sql = required_string(request, "sql")?;
    let mode = required_string(request, "mode")?;
    let max_sql_length = required_limit(request, "maxSqlLength")?;
    Ok(check_sql(&sql, &mode, max_sql_length))
}

fn schema_change_op(request: &Value) -> Result<Value, String> {
    let sql = required_string(request, "sql")?;
    let mut result = Map::new();
    let change = schema_change(&sql).map_or(Value::Null, Value::String);
    result.insert("change".to_string(), change);
    Ok(Value::Object(result))
}

fn check_parameters_op(request: &Value) -> Result<Value, String> {
    let value = request.get("value").cloned().ok_or_else(invalid)?;
    let sql = required_string(request, "sql")?;
    let max_parameters = required_limit(request, "maxParameters")?;
    let max_bytes = required_limit(request, "maxParameterBytes")?;
    Ok(check_parameters(&value, &sql, max_parameters, max_bytes))
}

fn scan_statement_op(request: &Value) -> Result<Value, String> {
    let sql = request.get("sql").and_then(Value::as_str).ok_or_else(invalid)?;
    let scanned = scan_statement(sql);
    let rendered = serde_json::json!({
        "words": scanned.words,
        "hasTrailingStatement": scanned.has_trailing,
        "unterminated": scanned.unterminated,
        "placeholders": scanned.placeholders,
    });
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(rendered.to_string()));
    Ok(Value::Object(result))
}

fn ag_string_result(text: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn ag_op_cell_value(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let kind = record.get("kind").and_then(Value::as_str).unwrap_or("");
    let max_chars = record.get("maxCellChars").and_then(Value::as_i64).unwrap_or(0);
    let result = match kind {
        "null" => Value::Null,
        "bytes" => {
            let mut entry = Map::new();
            entry.insert(
                "blobBytes".to_string(),
                Value::from(record.get("byteLength").and_then(Value::as_i64).unwrap_or(0)),
            );
            Value::Object(entry)
        }
        "bigint" => {
            let text = record.get("bigintText").and_then(Value::as_str).unwrap_or("");
            match text.parse::<i64>() {
                Ok(number) if number.abs() <= 9_007_199_254_740_991 => Value::from(number),
                _ => Value::String(text.to_string()),
            }
        }
        "number" => record.get("numberValue").cloned().unwrap_or(Value::Null),
        _ => {
            let text = record.get("text").and_then(Value::as_str).unwrap_or("");
            let chars: Vec<char> = text.chars().collect();
            if (chars.len() as i64) > max_chars {
                let head: String = chars.iter().take(max_chars.max(0) as usize).collect();
                Value::String(format!("{}\u{2026}", head))
            } else {
                Value::String(text.to_string())
            }
        }
    };
    ag_string_result(result.to_string())
}

fn ag_op_evict_oldest(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let max_open = record.get("maxOpen").and_then(Value::as_i64).unwrap_or(0);
    let mut entries: Vec<(String, f64)> = match record.get("entries") {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|item| {
                let pair = item.as_array()?;
                Some((
                    pair.first()?.as_str()?.to_string(),
                    pair.get(1)?.as_f64().unwrap_or(f64::INFINITY),
                ))
            })
            .collect(),
        _ => Vec::new(),
    };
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
    ag_string_result(Value::Array(closed).to_string())
}

fn ag_op_schema_version_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let version = record.get("version").and_then(Value::as_i64).unwrap_or(0);
    let schema_version = record.get("schemaVersion").and_then(Value::as_i64).unwrap_or(0);
    let mode = record.get("mode").and_then(Value::as_str).unwrap_or("");
    let text = if version > schema_version {
        "newer"
    } else if mode == "write" && version < schema_version {
        "set"
    } else {
        "none"
    };
    ag_string_result(text.to_string())
}

fn ag_op_reopen_chmod_list(request: &Value) -> Result<Value, String> {
    let entries = request.get("entries").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut targets: Vec<Value> = Vec::new();
    for entry in &entries {
        if entry.get("accessOk") == Some(&Value::Bool(true)) {
            continue;
        }
        let Some(mode) = entry.get("mode").and_then(Value::as_i64) else {
            continue;
        };
        let bits = entry.get("ownerBits").and_then(Value::as_i64).unwrap_or(0);
        let path = entry.get("path").and_then(Value::as_str).unwrap_or("");
        targets.push(Value::Array(vec![
            Value::String(path.to_string()),
            Value::from(mode | bits),
        ]));
    }
    ag_string_result(Value::Array(targets).to_string())
}

fn sr_op_close_keys(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let path = record.get("databasePath").and_then(Value::as_str).unwrap_or("");
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        Value::Array(vec![
            Value::String(format!("read:{path}")),
            Value::String(format!("write:{path}")),
        ]),
    );
    Ok(Value::Object(result))
}

fn sr_op_match_placeholders(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let mut result = Map::new();
    if flag("expectedNull") || record.get("expected").and_then(Value::as_i64) == record.get("paramCount").and_then(Value::as_i64) {
        let mut ok = Map::new();
        ok.insert("ok".to_string(), Value::Bool(true));
        result.insert("value".to_string(), Value::Object(ok));
        return Ok(Value::Object(result));
    }
    let expected = record.get("expected").and_then(Value::as_i64).unwrap_or(0);
    let count = record.get("paramCount").and_then(Value::as_i64).unwrap_or(0);
    let placeholders = if expected == 1 {
        "1 ? placeholder".to_string()
    } else {
        format!("{expected} ? placeholders")
    };
    let values = if count == 1 {
        "1 value".to_string()
    } else {
        format!("{count} values")
    };
    let mut failure = Map::new();
    failure.insert("ok".to_string(), Value::Bool(false));
    failure.insert(
        "message".to_string(),
        Value::String(format!(
            "This statement has {placeholders}, but params has {values}. Give one value for each ? in order."
        )),
    );
    result.insert("value".to_string(), Value::Object(failure));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "matchPlaceholders" => sr_op_match_placeholders(&request),
        "closePathKeys" => sr_op_close_keys(&request),
        "schemaVersionDecision" => ag_op_schema_version_decision(&request),
        "reopenChmodList" => ag_op_reopen_chmod_list(&request),
        "cellValue" => ag_op_cell_value(&request),
        "evictOldest" => ag_op_evict_oldest(&request),
        "checkSql" => check_sql_op(&request),
        "schemaChange" => schema_change_op(&request),
        "checkParameters" => check_parameters_op(&request),
        "scanStatement" => scan_statement_op(&request),
        "authorize" => {
            let codes = request.get("constants").and_then(Value::as_object).cloned().unwrap_or_default();
            let code_of = |key: &str| -> i64 { codes.get(key).and_then(Value::as_i64).unwrap_or(0) };
            let action = request.get("action").and_then(Value::as_i64).unwrap_or(-1);
            let first = field_str(&request, "first").map(|text| text.to_string());
            let second = field_str(&request, "second").map(|text| text.to_string());
            let trigger_or_view = field_str(&request, "triggerOrView").map(|text| text.to_string());
            let provisioning = request.get("provisioning").and_then(Value::as_bool) == Some(true);
            let metadata_table = field_str(&request, "metadataTable").unwrap_or("").to_string();
            let string_set = |key: &str| -> Vec<String> {
                request
                    .get(key)
                    .and_then(Value::as_array)
                    .map(|items| items.iter().filter_map(|item| item.as_str().map(|text| text.to_string())).collect())
                    .unwrap_or_default()
            };
            let module_pragmas = string_set("modulePragmas");
            let allowed_vtables = string_set("allowedVtables");
            let denied_functions = string_set("deniedFunctions");
            let protected_tables = string_set("protectedTables");
            let owned_by_another = |table: &Option<String>| -> i64 {
                if provisioning {
                    return code_of("ok");
                }
                let Some(table_name) = table else {
                    return code_of("ok");
                };
                let lowered = table_name.to_lowercase();
                if lowered.eq_ignore_ascii_case(&metadata_table) || protected_tables.contains(&lowered) {
                    code_of("deny")
                } else {
                    code_of("ok")
                }
            };
            let result_code: i64 = if action == code_of("attach") || action == code_of("detach") {
                code_of("deny")
            } else if action == code_of("pragma") {
                match (&second, &first) {
                    (None, Some(first_text))
                        if module_pragmas.contains(&first_text.to_lowercase()) =>
                    {
                        code_of("ok")
                    }
                    _ => code_of("deny"),
                }
            } else if action == code_of("createVtable") {
                match &second {
                    Some(second_text) if allowed_vtables.contains(&second_text.to_lowercase()) => code_of("ok"),
                    _ => code_of("deny"),
                }
            } else if action == code_of("function") {
                match &second {
                    Some(second_text) if denied_functions.contains(&second_text.to_lowercase()) => code_of("deny"),
                    _ => code_of("ok"),
                }
            } else if action == code_of("insert") || action == code_of("update") || action == code_of("delete") {
                if first.as_deref().is_some_and(|name| name.eq_ignore_ascii_case(&metadata_table))
                    && !(provisioning && trigger_or_view.is_none())
                {
                    code_of("deny")
                } else {
                    code_of("ok")
                }
            } else if action == code_of("dropTable") || action == code_of("dropVtable") {
                owned_by_another(&first)
            } else if action == code_of("alterTable") {
                owned_by_another(&second)
            } else if action == code_of("createTrigger")
                || action == code_of("dropTrigger")
                || action == code_of("dropTempTrigger")
            {
                owned_by_another(&second)
            } else if action == code_of("createTempTrigger") {
                code_of("deny")
            } else {
                code_of("ok")
            };
            let mut out = Map::new();
            out.insert("value".to_string(), Value::from(result_code));
            Ok(Value::Object(out))
        }
        "databaseFailure" => {
            let code = request.get("code").and_then(Value::as_i64);
            let message = field_str(&request, "message").unwrap_or("").to_string();
            let mode = field_str(&request, "mode").unwrap_or("").to_string();
            let redacted = field_str(&request, "redactedMessage").unwrap_or("").to_string();
            let full = request.get("fullCode").and_then(Value::as_i64).unwrap_or(13);
            let busy = request.get("busyCode").and_then(Value::as_i64).unwrap_or(5);
            let readonly = request.get("readonlyCode").and_then(Value::as_i64).unwrap_or(8);
            let with_code = |mut failure: Map<String, Value>| -> Value {
                if let Some(code_value) = code {
                    failure.insert("sqliteCode".to_string(), Value::from(code_value));
                }
                Value::Object(failure)
            };
            let rendered = if code == Some(full) {
                with_code(serde_json::json!({ "kind": "size-limit", "message": "The shared database reached its 256 MB limit. Delete rows or tables that are no longer needed." }).as_object().cloned().unwrap_or_default())
            } else if mode == "write" && code.is_some_and(|value| (value & 0xff) == readonly) {
                with_code(serde_json::json!({ "kind": "sqlite", "message": "Nothing was saved, because OpenBot does not have permission to change the shared tables file or its Data folder. The user account that runs OpenBot needs permission to change that folder and the files in it." }).as_object().cloned().unwrap_or_default())
            } else if code == Some(busy) {
                with_code(serde_json::json!({ "kind": "busy", "message": "The shared database was busy with another statement. Try the call again." }).as_object().cloned().unwrap_or_default())
            } else if message.to_lowercase().contains("not authorized") {
                with_code(serde_json::json!({ "kind": "not-authorized", "message": "SQLite refused part of this statement. ATTACH, DETACH, PRAGMA, VACUUM, extensions, and TEMP triggers are not available, and a table another agent created cannot be dropped, altered, or given a trigger." }).as_object().cloned().unwrap_or_default())
            } else {
                with_code(serde_json::json!({ "kind": "sqlite", "message": redacted }).as_object().cloned().unwrap_or_default())
            };
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(rendered.to_string()));
            Ok(Value::Object(out))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_agent_sql_rules_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_agent_sql_rules_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
