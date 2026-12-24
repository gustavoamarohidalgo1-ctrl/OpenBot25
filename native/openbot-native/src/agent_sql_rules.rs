use serde_json::{Map, Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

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
    (from..bytes.len()).find(|&index| bytes[index] == needle)
}

fn find_pair(bytes: &[u8], first: u8, second: u8, from: usize) -> Option<usize> {
    (from + 1..bytes.len()).find(|&index| bytes[index - 1] == first && bytes[index] == second)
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

fn failure(message: impl Into<String>) -> Value {
    json!({ "ok": false, "message": message.into() })
}

fn success_value(value: Value) -> Value {
    json!({ "ok": true, "value": value })
}

fn check_sql(sql: &str, mode: &str, max_sql_length: usize) -> Value {
    if sql
        .trim_matches([' ', '\t', '\n', '\r', '\u{000b}', '\u{000c}'])
        .is_empty()
    {
        return failure("Send a SQL statement.");
    }
    if sql.encode_utf16().count() > max_sql_length {
        return failure(format!("A statement may be at most {max_sql_length} characters."));
    }
    let scanned = scan_statement(sql);
    if scanned.unterminated {
        return failure("This statement has an unterminated string, identifier, or comment.");
    }
    if scanned.has_trailing {
        return failure("Send one SQL statement per call. Everything after the first statement would be ignored.");
    }
    let Some(first) = scanned.words.first() else {
        return failure("Send a SQL statement.");
    };
    if let Some(message) = refusal(first) {
        return failure(message);
    }
    let effective = if first == "with" {
        scanned.words.iter().skip(1).find(|word| is_with_target(word)).cloned()
    } else {
        Some(first.clone())
    };
    let Some(effective) = effective else {
        return failure("A WITH clause must end in SELECT, INSERT, UPDATE, or DELETE.");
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
        return failure("Use query_data to read rows. execute_data changes data.");
    }
    failure(format!("{upper} is not available."))
}

fn match_placeholders(sql: &str, parameters: Vec<Value>) -> Value {
    let scanned = scan_statement(sql);
    let expected = if scanned.unterminated || scanned.has_trailing {
        None
    } else {
        scanned.placeholders
    };
    if expected.is_none() || expected == Some(parameters.len()) {
        return success_value(Value::Array(parameters));
    }
    let count = expected.unwrap_or(0);
    let placeholders = if count == 1 {
        "1 ? placeholder".to_string()
    } else {
        format!("{count} ? placeholders")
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
        return failure("params must be an array of values, one for each ? placeholder in order.");
    };
    if items.len() > max_parameters {
        return failure(format!("A statement may take at most {max_parameters} parameters."));
    }
    let mut parameters: Vec<Value> = Vec::with_capacity(items.len());
    let mut bytes = 0usize;
    for entry in items {
        match entry {
            Value::Null => parameters.push(Value::Null),
            Value::Bool(flag) => parameters.push(Value::Number(if *flag { 1.into() } else { 0.into() })),
            Value::Number(number) => {
                if !number.as_f64().is_some_and(f64::is_finite) {
                    return failure("A number parameter must be finite.");
                }
                parameters.push(entry.clone());
            }
            Value::String(text) => {
                bytes += text.len();
                parameters.push(entry.clone());
            }
            _ => return failure("Parameters must be text, numbers, booleans, or null."),
        }
    }
    if bytes > max_bytes {
        return failure("The parameters together are too large. Write fewer rows per call.");
    }
    match_placeholders(sql, parameters)
}

fn run_cell_value(request: &Value) -> Option<Value> {
    let kind = request.get("kind").and_then(Value::as_str).unwrap_or("");
    let max_chars = request.get("maxCellChars").and_then(Value::as_i64).unwrap_or(0);
    let result = match kind {
        "null" => Value::Null,
        "bytes" => json!({
            "blobBytes": request.get("byteLength").and_then(Value::as_i64).unwrap_or(0)
        }),
        "bigint" => {
            let text = request.get("bigintText").and_then(Value::as_str).unwrap_or("");
            match text.parse::<i64>() {
                Ok(number) if number.abs() <= 9_007_199_254_740_991 => Value::from(number),
                _ => Value::String(text.to_string()),
            }
        }
        "number" => request.get("numberValue").cloned().unwrap_or(Value::Null),
        _ => {
            let text = request.get("text").and_then(Value::as_str).unwrap_or("");
            let chars: Vec<char> = text.chars().collect();
            if (chars.len() as i64) > max_chars {
                let head: String = chars.iter().take(max_chars.max(0) as usize).collect();
                Value::String(format!("{head}\u{2026}"))
            } else {
                Value::String(text.to_string())
            }
        }
    };
    Some(json!({ "value": result.to_string() }))
}

fn run_evict_oldest(request: &Value) -> Option<Value> {
    let max_open = request.get("maxOpen").and_then(Value::as_i64).unwrap_or(0);
    let mut entries: Vec<(String, f64)> = request
        .get("entries")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let pair = item.as_array()?;
                    Some((
                        pair.first()?.as_str()?.to_string(),
                        pair.get(1)?.as_f64().unwrap_or(f64::INFINITY),
                    ))
                })
                .collect()
        })
        .unwrap_or_default();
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
    Some(json!({ "value": Value::Array(closed).to_string() }))
}

fn run_authorize(request: &Value) -> Option<Value> {
    let codes = request.get("constants").and_then(Value::as_object);
    let code_of = |key: &str| codes.and_then(|c| c.get(key)).and_then(Value::as_i64).unwrap_or(0);
    let action = request.get("action").and_then(Value::as_i64).unwrap_or(-1);
    let first = request.get("first").and_then(Value::as_str);
    let second = request.get("second").and_then(Value::as_str);
    let trigger_or_view = request.get("triggerOrView").and_then(Value::as_str);
    let provisioning = request.get("provisioning").and_then(Value::as_bool) == Some(true);
    let metadata_table = request.get("metadataTable").and_then(Value::as_str).unwrap_or("");
    let string_set = |key: &str| -> Vec<String> {
        request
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
    };
    let module_pragmas = string_set("modulePragmas");
    let allowed_vtables = string_set("allowedVtables");
    let denied_functions = string_set("deniedFunctions");
    let protected_tables = string_set("protectedTables");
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
            (None, Some(first_text)) if module_pragmas.contains(&first_text.to_lowercase()) => code_of("ok"),
            _ => code_of("deny"),
        }
    } else if action == code_of("createVtable") {
        match second {
            Some(second_text) if allowed_vtables.contains(&second_text.to_lowercase()) => code_of("ok"),
            _ => code_of("deny"),
        }
    } else if action == code_of("function") {
        match second {
            Some(second_text) if denied_functions.contains(&second_text.to_lowercase()) => code_of("deny"),
            _ => code_of("ok"),
        }
    } else if action == code_of("insert") || action == code_of("update") || action == code_of("delete") {
        if first.is_some_and(|name| name.eq_ignore_ascii_case(metadata_table)) && !(provisioning && trigger_or_view.is_none()) {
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
    Some(json!({ "value": result_code }))
}

fn run_database_failure(request: &Value) -> Option<Value> {
    let code = request.get("code").and_then(Value::as_i64);
    let message = request.get("message").and_then(Value::as_str).unwrap_or("");
    let mode = request.get("mode").and_then(Value::as_str).unwrap_or("");
    let redacted = request.get("redactedMessage").and_then(Value::as_str).unwrap_or("");
    let full = request.get("fullCode").and_then(Value::as_i64).unwrap_or(13);
    let busy = request.get("busyCode").and_then(Value::as_i64).unwrap_or(5);
    let readonly = request.get("readonlyCode").and_then(Value::as_i64).unwrap_or(8);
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
        ("sqlite", redacted)
    };
    let mut out = Map::new();
    out.insert("kind".to_string(), Value::String(kind.to_string()));
    out.insert("message".to_string(), Value::String(text.to_string()));
    if let Some(code_value) = code {
        out.insert("sqliteCode".to_string(), Value::from(code_value));
    }
    Some(json!({ "value": Value::Object(out).to_string() }))
}

fn handle(request: &Value) -> Option<Value> {
    match request.get("op")?.as_str()? {
        "checkSql" => {
            let sql = request.get("sql")?.as_str()?;
            let mode = request.get("mode")?.as_str()?;
            let max_sql_length = usize::try_from(request.get("maxSqlLength")?.as_i64()?).ok()?;
            Some(check_sql(sql, mode, max_sql_length))
        }
        "schemaChange" => {
            let sql = request.get("sql")?.as_str()?;
            let scanned = scan_statement(sql);
            let change = match scanned.words.first().map(String::as_str) {
                Some(word @ ("create" | "drop" | "alter")) => Some(word),
                _ => None,
            };
            Some(json!({ "change": change }))
        }
        "checkParameters" => {
            let value = request.get("value")?;
            let sql = request.get("sql")?.as_str()?;
            let max_parameters = usize::try_from(request.get("maxParameters")?.as_i64()?).ok()?;
            let max_bytes = usize::try_from(request.get("maxParameterBytes")?.as_i64()?).ok()?;
            Some(check_parameters(value, sql, max_parameters, max_bytes))
        }
        "databaseFailure" => run_database_failure(request),
        "authorize" => run_authorize(request),
        "cellValue" => run_cell_value(request),
        "evictOldest" => run_evict_oldest(request),
        "schemaVersionDecision" => {
            let version = request.get("version").and_then(Value::as_i64).unwrap_or(0);
            let schema_version = request.get("schemaVersion").and_then(Value::as_i64).unwrap_or(0);
            let mode = request.get("mode").and_then(Value::as_str).unwrap_or("");
            let decision = if version > schema_version {
                "newer"
            } else if mode == "write" && version < schema_version {
                "set"
            } else {
                "none"
            };
            Some(json!({ "value": decision }))
        }
        "reopenChmodList" => {
            let entries = request.get("entries").and_then(Value::as_array)?;
            let mut targets: Vec<Value> = Vec::new();
            for entry in entries {
                if entry.get("accessOk") == Some(&Value::Bool(true)) {
                    continue;
                }
                let Some(mode) = entry.get("mode").and_then(Value::as_i64) else {
                    continue;
                };
                let bits = entry.get("ownerBits").and_then(Value::as_i64).unwrap_or(0);
                let path = entry.get("path").and_then(Value::as_str).unwrap_or("");
                targets.push(json!([path, mode | bits]));
            }
            Some(json!({ "value": Value::Array(targets).to_string() }))
        }
        "closePathKeys" => {
            let path = request.get("databasePath").and_then(Value::as_str).unwrap_or("");
            Some(json!({ "value": [format!("read:{path}"), format!("write:{path}")] }))
        }
        "matchPlaceholders" => {
            let expected_null = request.get("expectedNull") == Some(&Value::Bool(true));
            let expected = request.get("expected").and_then(Value::as_i64);
            let param_count = request.get("paramCount").and_then(Value::as_i64);
            if expected_null || expected == param_count {
                return Some(json!({ "value": { "ok": true } }));
            }
            let exp = expected.unwrap_or(0);
            let cnt = param_count.unwrap_or(0);
            let placeholders = if exp == 1 {
                "1 ? placeholder".to_string()
            } else {
                format!("{exp} ? placeholders")
            };
            let values = if cnt == 1 {
                "1 value".to_string()
            } else {
                format!("{cnt} values")
            };
            Some(json!({
                "value": {
                    "ok": false,
                    "message": format!("This statement has {placeholders}, but params has {values}. Give one value for each ? in order.")
                }
            }))
        }
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_agent_sql_rules_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let raw = unsafe { CStr::from_ptr(input) }.to_bytes();
        let request: Value = serde_json::from_slice(raw).ok()?;
        let response = handle(&request)?;
        CString::new(serde_json::to_vec(&response).ok()?).ok()
    })
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_utf8_sql_statements_and_blocks_disallowed_ops() {
        let ok = handle(&json!({
            "op": "checkSql",
            "sql": "SELECT 'café' FROM items WHERE name = ?",
            "mode": "read",
            "maxSqlLength": 1000
        }))
        .unwrap();
        assert_eq!(ok["ok"], true);

        let refused = handle(&json!({
            "op": "checkSql",
            "sql": "PRAGMA table_info(items)",
            "mode": "read",
            "maxSqlLength": 1000
        }))
        .unwrap();
        assert_eq!(refused["ok"], false);
    }

    #[test]
    fn validates_utf8_parameters_and_placeholder_counts() {
        let ok = handle(&json!({
            "op": "checkParameters",
            "sql": "INSERT INTO t (a, b) VALUES (?, ?)",
            "value": ["café ñ", true],
            "maxParameters": 10,
            "maxParameterBytes": 1000
        }))
        .unwrap();
        assert_eq!(ok, json!({ "ok": true, "value": ["café ñ", 1] }));

        let mismatch = handle(&json!({
            "op": "checkParameters",
            "sql": "SELECT ? FROM t",
            "value": [1, 2],
            "maxParameters": 10,
            "maxParameterBytes": 1000
        }))
        .unwrap();
        assert_eq!(mismatch["ok"], false);
    }

    #[test]
    fn formats_cell_values_eviction_and_authorizer() {
        let cell = handle(&json!({
            "op": "cellValue",
            "kind": "string",
            "byteLength": 0,
            "bigintText": "",
            "numberValue": null,
            "text": "hola mundo bonito",
            "maxCellChars": 4
        }))
        .unwrap();
        assert_eq!(cell["value"], "\"hola\u{2026}\"");

        let auth = handle(&json!({
            "op": "authorize",
            "action": 24,
            "first": "other_table",
            "second": null,
            "triggerOrView": null,
            "provisioning": false,
            "protectedTables": ["other_table"],
            "metadataTable": "_meta",
            "modulePragmas": [],
            "allowedVtables": [],
            "deniedFunctions": [],
            "constants": { "ok": 0, "deny": 1, "dropTable": 24 }
        }))
        .unwrap();
        assert_eq!(auth["value"], 1);
    }
}
