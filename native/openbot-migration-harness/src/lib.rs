use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};







fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}


fn mh_constraint<'a>(entries: &'a mut Vec<(String, Map<String, Value>)>, name: &str) -> &'a mut Map<String, Value> {
    if let Some(position) = entries.iter().position(|(known, _)| known == name) {
        &mut entries[position].1
    } else {
        entries.push((name.to_string(), Map::new()));
        let last = entries.len() - 1;
        &mut entries[last].1
    }
}

fn mh_regex(pattern: &str) -> Result<fancy_regex::Regex, String> {
    fancy_regex::Regex::new(&format!("(?i){pattern}")).map_err(|_| "invalidRequest".to_string())
}

fn mh_parse_literals(list: &str) -> Vec<Value> {
    let chars: Vec<char> = list.chars().collect();
    let mut values: Vec<Value> = Vec::new();
    let mut index = 0usize;
    while index < chars.len() {
        let ch = chars[index];
        if ch == '\'' {
            let mut text = String::new();
            index += 1;
            while index < chars.len() {
                if chars[index] == '\'' {
                    if index + 1 < chars.len() && chars[index + 1] == '\'' {
                        text.push('\'');
                        index += 2;
                    } else {
                        index += 1;
                        break;
                    }
                } else {
                    text.push(chars[index]);
                    index += 1;
                }
            }
            values.push(Value::String(text));
        } else if ch == '-' || ch.is_ascii_digit() {
            let start = index;
            if ch == '-' {
                index += 1;
            }
            while index < chars.len() && chars[index].is_ascii_digit() {
                index += 1;
            }
            let token: String = chars[start..index].iter().collect();
            values.push(token.parse::<i64>().map_or(Value::Null, Value::from));
        } else {
            index += 1;
        }
    }
    values
}

fn mh_column_constraints(sql: &str) -> Result<Value, String> {
    let identifier = r#"["`\[]?(\w+)["`\]]?"#;
    let literal = r#"(?:'(?:[^']|'')*'|-?\d+)"#;
    let mut entries: Vec<(String, Map<String, Value>)> = Vec::new();
    let enum_pattern = mh_regex(&format!(
        r"(?<!NOT\s){identifier}\s+IN\s*\(\s*({literal}(?:\s*,\s*{literal})*)\s*\)"
    ))?;
    for matched in enum_pattern.captures_iter(sql) {
        let found = matched.map_err(|_| "invalidRequest".to_string())?;
        let name = found.get(1).map(|group| group.as_str().to_string()).unwrap_or_default();
        let list = found.get(2).map(|group| group.as_str().to_string()).unwrap_or_default();
        let values: Vec<Value> = mh_parse_literals(&list);
        let entry = mh_constraint(&mut entries, &name);
        entry.entry("enumValues".to_string()).or_insert_with(|| Value::Array(values));
    }
    let exact_pattern = mh_regex(&format!(r"length\(\s*{identifier}\s*\)\s*=\s*(\d+)"))?;
    for matched in exact_pattern.captures_iter(sql) {
        let found = matched.map_err(|_| "invalidRequest".to_string())?;
        let name = found.get(1).map(|group| group.as_str().to_string()).unwrap_or_default();
        let length: i64 = found.get(2).map(|group| group.as_str()).and_then(|text| text.parse().ok()).unwrap_or(0);
        mh_constraint(&mut entries, &name).insert("exactLength".to_string(), Value::from(length));
    }
    let max_patterns = [
        format!(r"length\(\s*{identifier}\s*\)\s*BETWEEN\s*\d+\s*AND\s*(\d+)"),
        format!(r"length\(\s*{identifier}\s*\)\s*<=\s*(\d+)"),
    ];
    for pattern_text in &max_patterns {
        let pattern = mh_regex(pattern_text)?;
        for matched in pattern.captures_iter(sql) {
            let found = matched.map_err(|_| "invalidRequest".to_string())?;
            let name = found.get(1).map(|group| group.as_str().to_string()).unwrap_or_default();
            let length: i64 = found.get(2).map(|group| group.as_str()).and_then(|text| text.parse().ok()).unwrap_or(0);
            mh_constraint(&mut entries, &name).insert("maxLength".to_string(), Value::from(length));
        }
    }
    let json_pattern = mh_regex(&format!(r"json_valid\(\s*{identifier}\s*\)"))?;
    for matched in json_pattern.captures_iter(sql) {
        let found = matched.map_err(|_| "invalidRequest".to_string())?;
        let name = found.get(1).map(|group| group.as_str().to_string()).unwrap_or_default();
        mh_constraint(&mut entries, &name).insert("json".to_string(), Value::Bool(true));
    }
    let mut out = Map::new();
    for (name, constraint) in entries {
        out.insert(name, Value::Object(constraint));
    }
    Ok(Value::Object(out))
}


fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn mh_js_slice_range(len: usize, start: f64, end: Option<f64>) -> (usize, usize) {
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

fn mh_apply_changes(base: &[Value], changes: &[Value]) -> Vec<Value> {
    let mut out: Vec<Value> = Vec::new();
    for change in changes {
        if let Some(pair) = change.as_array() {
            if pair.len() == 2 {
                let start = pair[0].as_f64().unwrap_or(0.0);
                let end = pair[1].as_f64();
                let (from, to) = mh_js_slice_range(base.len(), start, end);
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

fn mh_op_released_cases(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let statements = record.get("statements").and_then(Value::as_object).cloned().unwrap_or_default();
    let releases = record.get("releases").and_then(Value::as_array).cloned().unwrap_or_default();
    let empty_pair: Vec<Value> = Vec::new();
    let mut previous: [(Vec<Value>, Vec<Value>); 2] = [
        (Vec::new(), Vec::new()),
        (Vec::new(), Vec::new()),
    ];
    let mut cases: Vec<Value> = Vec::new();
    for release in &releases {
        let tag = release.get("tag").and_then(Value::as_str).unwrap_or("");
        let read_kind = |kind_index: usize, changes: Option<&Value>, previous: &[(Vec<Value>, Vec<Value>); 2]| -> (Vec<Value>, Vec<Value>) {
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
                mh_apply_changes(&previous[kind_index].0, &migrations),
                mh_apply_changes(&previous[kind_index].1, &objects),
            )
        };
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
                    None => return string_result(format!("missing:{}", hash)),
                }
            }
            let mut case = Map::new();
            case.insert("name".to_string(), Value::String(format!("{} {} (schema {})", tag, kind, last)));
            case.insert("migrations".to_string(), Value::Array(schema.0.clone()));
            case.insert("statements".to_string(), Value::Array(sqls));
            cases.push(Value::Object(case));
        }
        let _ = &empty_pair;
    }
    string_result(Value::Array(cases).to_string())
}

fn mh_cell_text(value: &Value) -> Value {
    if let Some(record) = value.as_object() {
        if let Some(hex) = record.get("__blob").and_then(Value::as_str) {
            if record.len() == 1 {
                return Value::String(format!("blob:{}", hex));
            }
        }
    }
    value.clone()
}

fn mh_sorted_row_strings(cells_rows: &[Value]) -> Vec<String> {
    let mut rendered: Vec<String> = cells_rows
        .iter()
        .map(|row| {
            let cells = row
                .as_array()
                .map(|items| items.iter().map(mh_cell_text).collect::<Vec<Value>>())
                .unwrap_or_default();
            Value::Array(cells).to_string()
        })
        .collect();
    rendered.sort_by_key(|text| text.encode_utf16().collect::<Vec<u16>>());
    rendered
}

fn mh_op_sort_rows(request: &Value) -> Result<Value, String> {
    let rows = request.get("cells").and_then(Value::as_array).cloned().unwrap_or_default();
    let sorted = mh_sorted_row_strings(&rows);
    string_result(Value::Array(sorted.into_iter().map(Value::String).collect()).to_string())
}

fn mh_op_sorted_row_sets(request: &Value) -> Result<Value, String> {
    let entries = request.get("entries").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut out = Map::new();
    for entry in &entries {
        if entry.get("checked") != Some(&Value::Bool(true)) {
            continue;
        }
        let table = entry.get("table").and_then(Value::as_str).unwrap_or("").to_string();
        let values = match entry.get("cells") {
            Some(Value::Array(rows)) => mh_sorted_row_strings(rows)
                .into_iter()
                .map(Value::String)
                .collect::<Vec<Value>>(),
            _ => vec![Value::String("<table is missing>".to_string())],
        };
        out.insert(table, Value::Array(values));
    }
    string_result(Value::Object(out).to_string())
}

fn mh_op_closing_quote(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let sql = record.get("sql").and_then(Value::as_str).unwrap_or("");
    let start = record.get("start").and_then(Value::as_i64).unwrap_or(0).max(0) as usize;
    let closing = record.get("closing").and_then(Value::as_str).unwrap_or("");
    let chars: Vec<char> = sql.chars().collect();
    let mut unit_starts: Vec<usize> = Vec::with_capacity(chars.len() + 1);
    let mut units = 0usize;
    for character in &chars {
        unit_starts.push(units);
        units += character.len_utf16();
    }
    unit_starts.push(units);
    let closing_char = closing.chars().next();
    let find_at = |unit_index: usize| -> Option<usize> {
        unit_starts.iter().position(|value| *value == unit_index)
    };
    let mut index = start + 1;
    let total = units;
    let result_units = loop {
        if index >= total {
            break total;
        }
        let Some(at) = find_at(index) else {
            break total;
        };
        if Some(chars[at]) == closing_char {
            let next_matches = chars.get(at + 1).copied() == closing_char && closing_char.is_some();
            if !next_matches {
                break index + 1;
            }
            index += 2;
            continue;
        }
        index += 1;
    };
    let mut out = Map::new();
    out.insert("value".to_string(), Value::from(result_units as i64));
    Ok(Value::Object(out))
}

fn mh_op_quote_identifier(request: &Value) -> Result<Value, String> {
    let identifier = request.get("identifier").and_then(Value::as_str).unwrap_or("");
    string_result(format!("\"{}\"", identifier.replace('"', "\"\"")))
}

fn mh_op_foreign_key_order(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let tables = record
        .get("tables")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect::<Vec<String>>())
        .unwrap_or_default();
    let parents = record.get("parents").and_then(Value::as_object).cloned().unwrap_or_default();
    fn visit(
        table: &str,
        tables: &[String],
        parents: &Map<String, Value>,
        ordered: &mut Vec<String>,
        visiting: &mut Vec<String>,
    ) {
        if ordered.iter().any(|known| known == table) || visiting.iter().any(|known| known == table) {
            return;
        }
        visiting.push(table.to_string());
        if let Some(list) = parents.get(table).and_then(Value::as_array) {
            for parent in list.iter().filter_map(Value::as_str) {
                if parent != table && tables.iter().any(|known| known == parent) {
                    visit(parent, tables, parents, ordered, visiting);
                }
            }
        }
        visiting.retain(|known| known != table);
        ordered.push(table.to_string());
    }
    let mut ordered: Vec<String> = Vec::new();
    let mut visiting: Vec<String> = Vec::new();
    for table in &tables {
        visit(table, &tables, &parents, &mut ordered, &mut visiting);
    }
    string_result(Value::Array(ordered.into_iter().map(Value::String).collect()).to_string())
}

fn mh_op_health_problems(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut problems: Vec<String> = Vec::new();
    if let Some(items) = record.get("integrity").and_then(Value::as_array) {
        for item in items.iter().filter_map(Value::as_str) {
            if item != "ok" {
                problems.push(item.to_string());
            }
        }
    }
    if let Some(items) = record.get("foreignKeys").and_then(Value::as_array) {
        for item in items {
            let table = item.get("table").and_then(Value::as_str).unwrap_or("");
            let rowid = match item.get("rowid") {
                Some(Value::String(text)) => text.clone(),
                _ => "null".to_string(),
            };
            let parent = item.get("parent").and_then(Value::as_str).unwrap_or("");
            problems.push(format!("foreign key: {} row {} -> {}", table, rowid, parent));
        }
    }
    if let Some(items) = record.get("fts").and_then(Value::as_array) {
        for item in items {
            if let Some(error) = item.get("error").and_then(Value::as_str) {
                let name = item.get("name").and_then(Value::as_str).unwrap_or("");
                problems.push(format!("{}: {}", name, error));
            }
        }
    }
    string_result(Value::Array(problems.into_iter().map(Value::String).collect()).to_string())
}

fn mh_op_declarations(request: &Value) -> Result<Value, String> {
    let rows = request.get("rows").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut out: Vec<Value> = Vec::new();
    for row in &rows {
        let Some(entry) = row.as_object() else {
            continue;
        };
        let mut declaration = Map::new();
        declaration.insert(
            "type".to_string(),
            entry.get("type").cloned().unwrap_or(Value::Null),
        );
        declaration.insert(
            "name".to_string(),
            entry.get("name").cloned().unwrap_or(Value::Null),
        );
        declaration.insert(
            "table".to_string(),
            entry.get("tbl_name").cloned().unwrap_or(Value::Null),
        );
        declaration.insert(
            "sql".to_string(),
            entry.get("sqlTokens").cloned().unwrap_or(Value::Null),
        );
        out.push(Value::Object(declaration));
    }
    string_result(Value::Array(out).to_string())
}

fn mh_op_read_table_names(request: &Value) -> Result<Value, String> {
    let rows = request.get("rows").and_then(Value::as_array).cloned().unwrap_or_default();
    let names: Vec<Value> = rows
        .iter()
        .filter_map(|row| row.get("name").and_then(Value::as_str).map(|name| Value::String(name.to_string())))
        .collect();
    string_result(Value::Array(names).to_string())
}

fn mh_op_delete_orphan_receipts(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let opt_text = |entry: &Value, key: &str| entry.get(key).and_then(Value::as_str).map(|text| text.to_string());
    let commands: Vec<Option<String>> = record
        .get("eventCommandIds")
        .and_then(Value::as_array)
        .map(|items| items.iter().map(|item| item.as_str().map(|text| text.to_string())).collect())
        .unwrap_or_default();
    let mut out: Vec<Value> = Vec::new();
    if let Some(receipts) = record.get("receipts").and_then(Value::as_array) {
        for receipt in receipts {
            let command_id = receipt.get("commandId").and_then(Value::as_str).map(|text| text.to_string());
            let _ = opt_text(receipt, "unused");
            if commands.iter().any(|known| known == &command_id) {
                out.push(receipt.get("row").cloned().unwrap_or(Value::Null));
            }
        }
    }
    string_result(Value::Array(out).to_string())
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {

        "deleteOrphanReceipts" => mh_op_delete_orphan_receipts(&request),
        "readTableNames" => mh_op_read_table_names(&request),
        "declarations" => mh_op_declarations(&request),
        "sortRows" => mh_op_sort_rows(&request),
        "sortedRowSets" => mh_op_sorted_row_sets(&request),
        "closingQuote" => mh_op_closing_quote(&request),
        "quoteIdentifier" => mh_op_quote_identifier(&request),
        "foreignKeyOrder" => mh_op_foreign_key_order(&request),
        "releasedCases" => mh_op_released_cases(&request),
        "healthProblems" => mh_op_health_problems(&request),
        "seedPlan" => {
            let attempts = request.get("attempts").and_then(Value::as_array).cloned().unwrap_or_default();
            let specials = request.get("specials").and_then(Value::as_array).cloned().unwrap_or_default();
            let columns = request.get("columns").and_then(Value::as_array).cloned().unwrap_or_default();
            let column_names: Vec<String> = columns
                .iter()
                .filter_map(|column| column.as_object())
                .map(|record| record.get("name").and_then(Value::as_str).unwrap_or("").to_string())
                .collect();
            let mut plan: Vec<Value> = Vec::new();
            for attempt_value in &attempts {
                let Some(attempt) = attempt_value.as_object() else {
                    continue;
                };
                let row_index = attempt.get("row").and_then(Value::as_i64).unwrap_or(0).max(0) as usize;
                let mut values_map = attempt.get("values").and_then(Value::as_object).cloned().unwrap_or_default();
                let special = specials.get(row_index).and_then(Value::as_object).cloned().unwrap_or_default();
                for column in &column_names {
                    if let Some(special_value) = special.get(column) {
                        if matches!(special_value, Value::String(_) | Value::Number(_) | Value::Null) {
                            values_map.insert(column.clone(), special_value.clone());
                        }
                    }
                }
                let ordered: Vec<Value> = column_names
                    .iter()
                    .map(|column| values_map.get(column).cloned().unwrap_or(Value::Null))
                    .collect();
                plan.push(serde_json::json!({ "row": row_index, "values": ordered }));
            }
            let rendered = Value::Array(plan);
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(rendered.to_string()));
            Ok(Value::Object(out))
        }
        "fillForeignKey" => {
            let from_columns: Vec<String> = request
                .get("from")
                .and_then(Value::as_array)
                .map(|items| items.iter().filter_map(|item| item.as_str().map(|text| text.to_string())).collect())
                .unwrap_or_default();
            let parent_columns: Vec<String> = request
                .get("parentColumns")
                .and_then(Value::as_array)
                .map(|items| items.iter().filter_map(|item| item.as_str().map(|text| text.to_string())).collect())
                .unwrap_or_default();
            let values = request.get("values").and_then(Value::as_object).cloned().unwrap_or_default();
            let mut assignments: Vec<Value> = Vec::new();
            if request.get("selfParent").and_then(Value::as_bool) == Some(true) {
                let columns = request.get("columns").and_then(Value::as_array).cloned().unwrap_or_default();
                let nullable = from_columns.iter().all(|column| {
                    columns
                        .iter()
                        .filter_map(Value::as_object)
                        .find(|info| info.get("name").and_then(Value::as_str) == Some(column.as_str()))
                        .and_then(|info| info.get("notNull"))
                        .and_then(Value::as_bool)
                        != Some(true)
                });
                for (index, column) in from_columns.iter().enumerate() {
                    let value = if nullable {
                        Value::Null
                    } else {
                        let key = parent_columns.get(index).cloned().unwrap_or_default();
                        values.get(&key).cloned().unwrap_or(Value::Null)
                    };
                    assignments.push(serde_json::json!([column, value]));
                }
            } else {
                let parents = request.get("parents").and_then(Value::as_array).cloned().unwrap_or_default();
                let filled: Vec<String> = request
                    .get("filled")
                    .and_then(Value::as_array)
                    .map(|items| items.iter().filter_map(|item| item.as_str().map(|text| text.to_string())).collect())
                    .unwrap_or_default();
                let value_of = |record: &Map<String, Value>, key: &str| -> Value {
                    record.get(key).cloned().unwrap_or(Value::Null)
                };
                let matching: Vec<Value> = parents
                    .iter()
                    .filter(|candidate| {
                        candidate.as_object().is_some_and(|record| {
                            from_columns.iter().enumerate().all(|(index, column)| {
                                if filled.contains(column) {
                                    let key = parent_columns.get(index).cloned().unwrap_or_default();
                                    value_of(record, &key) == value_of(&values, column)
                                } else {
                                    true
                                }
                            })
                        })
                    })
                    .cloned()
                    .collect();
                let row_index = request.get("row").and_then(Value::as_i64).unwrap_or(0);
                let divisor = (matching.len() as i64).max(1);
                let parent = matching.get(row_index.rem_euclid(divisor) as usize);
                for (index, column) in from_columns.iter().enumerate() {
                    let key = parent_columns.get(index).cloned().unwrap_or_default();
                    let candidate = parent
                        .and_then(Value::as_object)
                        .and_then(|record| record.get(&key))
                        .cloned()
                        .unwrap_or(Value::Null);
                    let assigned = match candidate {
                        Value::String(_) | Value::Number(_) => candidate,
                        _ => Value::Null,
                    };
                    assignments.push(serde_json::json!([column, assigned]));
                }
            }
            let rendered = serde_json::json!({ "assignments": assignments });
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(rendered.to_string()));
            Ok(Value::Object(out))
        }
        "genericValue" => {
            let name = field_str(&request, "name").unwrap_or("").to_string();
            let type_text = field_str(&request, "type").unwrap_or("").to_string();
            let row = request.get("row").and_then(Value::as_i64).unwrap_or(0);
            let enum_shift = request.get("enumShift").and_then(Value::as_i64).unwrap_or(0);
            let constraint = request.get("constraint").and_then(Value::as_object).cloned();
            let finish = |descriptor: Value| -> Result<Value, String> {
                let mut out = Map::new();
                out.insert("value".to_string(), Value::String(descriptor.to_string()));
                Ok(Value::Object(out))
            };
            if let Some(values) = constraint
                .as_ref()
                .and_then(|record| record.get("enumValues"))
                .and_then(Value::as_array)
            {
                if !values.is_empty() {
                    let index = (row + enum_shift).rem_euclid(values.len() as i64) as usize;
                    let picked = values.get(index).cloned().unwrap_or(Value::Null);
                    return finish(serde_json::json!({ "kind": "value", "value": picked }));
                }
            }
            if type_text.contains("INT") {
                return finish(serde_json::json!({ "kind": "value", "value": row + 1 }));
            }
            if type_text.contains("REAL") || type_text.contains("FLOA") || type_text.contains("DOUB") {
                return finish(serde_json::json!({ "kind": "value", "value": row as f64 + 0.5 }));
            }
            if type_text.contains("BLOB") {
                return finish(serde_json::json!({ "kind": "blob", "bytes": [row as u8, 255, 0] }));
            }
            let is_json = constraint
                .as_ref()
                .and_then(|record| record.get("json"))
                .and_then(Value::as_bool)
                == Some(true)
                || name.ends_with("_json");
            if is_json {
                let payload = serde_json::json!({
                    "seed": format!("{name}-{row}"),
                    "text": "\u{754c} \"quoted\" \\ end",
                    "nested": { "row": row },
                });
                return finish(serde_json::json!({ "kind": "value", "value": payload.to_string() }));
            }
            if name.ends_with("_on") {
                return finish(serde_json::json!({ "kind": "value", "value": format!("2026-0{}-15", row + 1) }));
            }
            if name == "currency" {
                let currencies = ["EUR", "USD", "PLN"];
                let picked = currencies[row.rem_euclid(3) as usize];
                return finish(serde_json::json!({ "kind": "value", "value": picked }));
            }
            let suffix_words = ["at", "until", "for"];
            if suffix_words.iter().any(|word| name == *word || name.ends_with(&format!("_{word}"))) {
                return finish(serde_json::json!({
                    "kind": "value",
                    "value": format!("2026-0{}-15T08:0{}:00.000Z", row + 1, row),
                }));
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
            let utf16_len = |text: &str| -> usize { text.chars().map(|ch| ch.len_utf16()).sum() };
            let utf16_slice = |text: &str, end: usize| -> String {
                let units: Vec<u16> = text.encode_utf16().take(end).collect();
                String::from_utf16_lossy(&units)
            };
            let utf16_slice_from = |text: &str, start: usize| -> String {
                let units: Vec<u16> = text.encode_utf16().collect();
                let from = start.min(units.len());
                String::from_utf16_lossy(&units[from..])
            };
            let exact_length = constraint
                .as_ref()
                .and_then(|record| record.get("exactLength"))
                .and_then(Value::as_i64);
            if let Some(length) = exact_length {
                let target = length.max(0) as usize;
                let suffix = format!("-{row}");
                let head_len = target.saturating_sub(utf16_len(&suffix));
                let fitted = format!("{}{}", utf16_slice(&name, head_len), suffix);
                let fitted = utf16_slice_from(&fitted, fitted.encode_utf16().count().saturating_sub(target));
                let padded = if utf16_len(&fitted) < target {
                    format!("{}{}", "x".repeat(target - utf16_len(&fitted)), fitted)
                } else {
                    fitted
                };
                return finish(serde_json::json!({ "kind": "value", "value": padded }));
            }
            if let Some(max_length) = constraint
                .as_ref()
                .and_then(|record| record.get("maxLength"))
                .and_then(Value::as_i64)
            {
                if utf16_len(&base) as i64 > max_length {
                    let target = max_length.max(0) as usize;
                    let suffix = format!("-{row}");
                    let head_len = target.saturating_sub(utf16_len(&suffix));
                    let fitted = format!("{}{}", utf16_slice(&name, head_len), suffix);
                    let fitted = utf16_slice_from(&fitted, fitted.encode_utf16().count().saturating_sub(target));
                    return finish(serde_json::json!({ "kind": "value", "value": fitted }));
                }
            }
            finish(serde_json::json!({ "kind": "value", "value": base }))
        }
        "tableShapes" => {
            let tables = request.get("tables").and_then(Value::as_array).cloned().unwrap_or_default();
            let mut shapes = Map::new();
            for table_value in &tables {
                let Some(table) = table_value.as_object() else {
                    continue;
                };
                let name = table.get("name").and_then(Value::as_str).unwrap_or("").to_string();
                let columns: Vec<Value> = table
                    .get("columns")
                    .and_then(Value::as_array)
                    .map(|rows| {
                        rows.iter()
                            .filter_map(Value::as_object)
                            .map(|row| {
                                serde_json::json!({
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
                                                serde_json::json!({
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
                                serde_json::json!({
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
                                serde_json::json!({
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
                    name,
                    serde_json::json!({
                        "columns": columns,
                        "indexes": indexes,
                        "foreignKeys": foreign_keys,
                    }),
                );
            }
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(Value::Object(shapes).to_string()));
            Ok(Value::Object(out))
        }
        "columnConstraints" => {
            let sql = field_str(&request, "sql").ok_or_else(|| "invalidRequest".to_string())?.to_string();
            let constraints = mh_column_constraints(&sql)?;
            let mut out = Map::new();
            out.insert("value".to_string(), Value::String(constraints.to_string()));
            Ok(Value::Object(out))
        }

        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_migration_harness_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_migration_harness_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
