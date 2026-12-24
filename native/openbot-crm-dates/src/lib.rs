use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const TEXT_FIELDS: [&str; 10] = [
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

const TEXT_COLUMNS: [(&str, &str); 10] = [
    ("name", "name"),
    ("contactName", "contact_name"),
    ("contactEmail", "contact_email"),
    ("phone", "phone"),
    ("billingEmail", "billing_email"),
    ("domain", "domain"),
    ("taxId", "tax_id"),
    ("address", "address"),
    ("stripeCustomerId", "stripe_customer_id"),
    ("notes", "notes"),
];

const TONES: [&str; 6] = [
    "info-light",
    "secondary",
    "outline",
    "warning-light",
    "success-light",
    "primary-light",
];

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn string_field(parent: &Value, name: &str) -> Result<String, String> {
    match parent.get(name) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn integer_field(parent: &Value, name: &str) -> Result<i64, String> {
    match parent.get(name) {
        Some(Value::Number(number)) => {
            let value = number.as_f64().ok_or_else(invalid)?;
            if !value.is_finite() || value.fract() != 0.0 {
                return Err(invalid());
            }
            Ok(value as i64)
        }
        _ => Err(invalid()),
    }
}

fn object(entries: Vec<(&str, Value)>) -> Value {
    let mut map = Map::new();
    for (key, value) in entries {
        map.insert(key.to_string(), value);
    }
    Value::Object(map)
}

fn str_value(text: &str) -> Value {
    Value::String(text.to_string())
}

fn text_result(text: String) -> Value {
    object(vec![("text", Value::String(text))])
}

fn value_result(value: Value) -> Value {
    object(vec![("value", value)])
}

fn required_object_field<'a>(parent: &'a Value, name: &str) -> Result<&'a Map<String, Value>, String> {
    match parent.get(name) {
        Some(Value::Object(map)) => Ok(map),
        _ => Err(invalid()),
    }
}

fn required_string<'a>(object: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    match object.get(key) {
        Some(Value::String(text)) => Ok(text),
        _ => Err(invalid()),
    }
}

fn field_value(object: &Map<String, Value>, key: &str) -> Value {
    object.get(key).cloned().unwrap_or(Value::Null)
}

fn string_array(object: &Map<String, Value>, key: &str) -> Result<Vec<String>, String> {
    match object.get(key) {
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| match item {
                Value::String(text) => Ok(text.clone()),
                _ => Err(invalid()),
            })
            .collect(),
        _ => Err(invalid()),
    }
}

fn safe_integer(value: &Value) -> Option<i64> {
    let Value::Number(number) = value else {
        return None;
    };
    if let Some(int) = number.as_i64() {
        return (-9_007_199_254_740_991..=9_007_199_254_740_991)
            .contains(&int)
            .then_some(int);
    }
    if let Some(uint) = number.as_u64() {
        return (uint <= 9_007_199_254_740_991).then_some(uint as i64);
    }
    let float = number.as_f64()?;
    (float.is_finite() && float.fract() == 0.0 && float.abs() <= 9_007_199_254_740_991.0)
        .then_some(float as i64)
}

fn number_value(object: &Map<String, Value>, key: &str) -> Result<i64, String> {
    safe_integer(object.get(key).ok_or_else(invalid)?).ok_or_else(invalid)
}

fn same_value(left: &Value, right: &Value) -> bool {
    match (left, right) {
        (Value::Number(a), Value::Number(b)) => {
            if let (Some(x), Some(y)) = (a.as_i64(), b.as_i64()) {
                x == y
            } else {
                a.as_f64() == b.as_f64()
            }
        }
        _ => left == right,
    }
}

fn local_date(request: &Value) -> Result<Value, String> {
    let year = integer_field(request, "year")?;
    let month = integer_field(request, "month")?;
    let day = integer_field(request, "day")?;
    let text = format!("{year}-{month:02}-{day:02}");
    let mut result = Map::new();
    result.insert("text".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn is_leap(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn last_day(year: i64, month: i64) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            if is_leap(year) {
                29
            } else {
                28
            }
        }
        _ => 0,
    }
}

fn parse_int(text: &str) -> Option<i64> {
    if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse::<i64>().ok()
}

fn add_months_text(date: &str, months: i64) -> Option<String> {
    let parts: Vec<&str> = date.split('-').collect();
    if parts.len() != 3 {
        return None;
    }
    let year_part = parse_int(parts[0])?;
    let month_part = parse_int(parts[1])?;
    let day_part = parse_int(parts[2])?;
    let total = year_part * 12 + month_part - 1 + months;
    let year = total.div_euclid(12);
    let month = total.rem_euclid(12) + 1;
    if year > 9999 {
        return None;
    }
    let last = last_day(year, month);
    if last == 0 {
        return None;
    }
    let day = day_part.min(last);
    Some(format!("{year:04}-{month:02}-{day:02}"))
}

fn add_months(request: &Value) -> Result<Value, String> {
    let date = string_field(request, "date")?;
    let months = integer_field(request, "months")?;
    let result_text = add_months_text(&date, months);
    let mut result = Map::new();
    result.insert(
        "text".to_string(),
        result_text.map(Value::String).unwrap_or(Value::Null),
    );
    Ok(Value::Object(result))
}

fn encode_cursor(request: &Value) -> Result<Value, String> {
    let key = match request.get("key") {
        Some(value @ Value::Array(items)) if items.len() == 2 => value.clone(),
        _ => return Err(invalid()),
    };
    match &key[0] {
        Value::String(_) => {}
        _ => return Err(invalid()),
    }
    match &key[1] {
        Value::String(_) | Value::Number(_) => {}
        _ => return Err(invalid()),
    }
    let text = serde_json::to_string(&key).map_err(|_| invalid())?;
    let mut result = Map::new();
    result.insert("json".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn crm_op_customer_text(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let fields = record.get("fields").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut out = Map::new();
    for (out_key, in_key) in [
        ("name", "name"),
        ("contactName", "contact_name"),
        ("contactEmail", "contact_email"),
        ("phone", "phone"),
        ("billingEmail", "billing_email"),
        ("domain", "domain"),
        ("taxId", "tax_id"),
        ("address", "address"),
        ("stripeCustomerId", "stripe_customer_id"),
        ("notes", "notes"),
    ] {
        out.insert(
            out_key.to_string(),
            fields.get(in_key).cloned().unwrap_or(Value::Null),
        );
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn crm_decode_base64url(text: &str) -> Option<Vec<u8>> {
    let trimmed = text.trim_end_matches('=');
    let mut values: Vec<u32> = Vec::new();
    for character in trimmed.chars() {
        let value = match character {
            'A'..='Z' => character as u32 - 'A' as u32,
            'a'..='z' => character as u32 - 'a' as u32 + 26,
            '0'..='9' => character as u32 - '0' as u32 + 52,
            '-' | '+' => 62,
            '_' | '/' => 63,
            _ => return None,
        };
        values.push(value);
    }
    if values.len() % 4 == 1 {
        return None;
    }
    let mut out: Vec<u8> = Vec::new();
    for chunk in values.chunks(4) {
        let mut accumulator: u32 = 0;
        for (index, value) in chunk.iter().enumerate() {
            accumulator |= value << (18 - 6 * index);
        }
        match chunk.len() {
            4 => {
                out.push((accumulator >> 16) as u8);
                out.push((accumulator >> 8) as u8);
                out.push(accumulator as u8);
            }
            3 => {
                out.push((accumulator >> 16) as u8);
                out.push((accumulator >> 8) as u8);
            }
            2 => {
                out.push((accumulator >> 16) as u8);
            }
            _ => {}
        }
    }
    Some(out)
}

fn cursor_pair(cursor: &str) -> Option<(String, Value)> {
    let bytes = crm_decode_base64url(cursor)?;
    let text = String::from_utf8_lossy(&bytes).to_string();
    let parsed = serde_json::from_str::<Value>(&text).ok()?;
    let items = parsed.as_array()?;
    if items.len() != 2 {
        return None;
    }
    let key = match &items[0] {
        Value::String(text) => text.clone(),
        _ => return None,
    };
    Some((key, items[1].clone()))
}

fn crm_op_cursor_key(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let cursor = record.get("cursor").and_then(Value::as_str).unwrap_or("");
    let Some((key, second)) = cursor_pair(cursor) else {
        let mut result = Map::new();
        result.insert(
            "value".to_string(),
            Value::String("error:error.crm.badCursor".to_string()),
        );
        return Ok(Value::Object(result));
    };
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        Value::Array(vec![Value::String(key), second]),
    );
    Ok(Value::Object(result))
}

fn crm_op_decode_details(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let Some(value) = record.get("value").and_then(Value::as_object) else {
        let mut result = Map::new();
        result.insert("value".to_string(), Value::Object(Map::new()));
        return Ok(Value::Object(result));
    };
    let mut out = Map::new();
    for (key, entry) in value.iter() {
        match entry {
            Value::Null | Value::String(_) | Value::Number(_) => {
                out.insert(key.clone(), entry.clone());
            }
            _ => {}
        }
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn crm_op_json_array(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text = record.get("text").and_then(Value::as_str).unwrap_or("");
    let key = record.get("key").and_then(Value::as_str).unwrap_or("");
    let mut result = Map::new();
    match serde_json::from_str::<Value>(text) {
        Ok(Value::Array(items)) => {
            result.insert("value".to_string(), Value::Array(items));
        }
        Ok(_) => {
            result.insert(
                "value".to_string(),
                Value::String(format!("error:Invalid SQLite column {key}.")),
            );
        }
        Err(error) => {
            result.insert("value".to_string(), Value::String(format!("error:parse:{error}")));
        }
    }
    Ok(Value::Object(result))
}

fn crm_op_known_error_key(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let key = record.get("key").and_then(Value::as_str).unwrap_or("");
    let known = ["error.crm.badCursor", "error.crm.builtinStatus", "error.crm.currencyInUse", "error.crm.customerMissing", "error.crm.invalidChange", "error.crm.paymentMissing", "error.crm.paymentPaid", "error.crm.planEndsBeforeStart", "error.crm.planMissing", "error.crm.proposalMissing", "error.crm.sourceMissing", "error.crm.sourceOwned", "error.crm.splitTotal", "error.crm.statusExists", "error.crm.statusMissing", "error.crm.tagExists", "error.crm.tagMissing", "error.crm.tooManyPlans", "error.crm.tooManyProposals", "error.crm.tooManyStatuses", "error.crm.tooManyTags"];
    let matched = known.contains(&key);
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(matched));
    Ok(Value::Object(result))
}

fn crm_op_source_owns(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let matched = match record.get("kind").and_then(Value::as_str) {
        Some("plan-update") | Some("plan-end") => flag("planSourcePresent"),
        Some("payment-update") | Some("payment-split") => flag("paymentSourcePresent"),
        Some("payment-paid") => flag("anyPaymentSourcePresent"),
        Some("customer-update") => flag("linkedChange"),
        _ => false,
    };
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(matched));
    Ok(Value::Object(result))
}

fn source_kind_column(alias: &str) -> String {
    format!("(SELECT s.kind FROM crm_sources AS s WHERE s.source_id = {alias}.source_id)")
}

fn customer_columns() -> String {
    format!(
        "c.*,\n  (SELECT json_group_array(tag_id) FROM (SELECT ct.tag_id FROM crm_customer_tags AS ct\n    JOIN crm_tags AS t ON t.tag_id = ct.tag_id WHERE ct.customer_id = c.customer_id ORDER BY t.label, t.tag_id)) AS tag_ids,\n  (SELECT json_group_array(json_object('plan_id', plan_id, 'customer_id', customer_id, 'name', name,\n    'amount_minor', amount_minor, 'every', every, 'starts_on', starts_on, 'ends_on', ends_on, 'source_kind', source_kind))\n    FROM (SELECT p.*, {} AS source_kind FROM crm_plans AS p WHERE p.customer_id = c.customer_id\n      ORDER BY p.starts_on, p.created_at, p.plan_id)) AS plans,\n  {} AS source_kind,\n  (SELECT coalesce(sum(amount_minor), 0) FROM crm_payments\n    WHERE customer_id = c.customer_id AND paid_at IS NOT NULL) AS paid_minor,\n  (SELECT coalesce(sum(amount_minor), 0) FROM crm_payments\n    WHERE customer_id = c.customer_id AND paid_at IS NULL) AS open_minor,\n  (SELECT coalesce(sum(amount_minor), 0) FROM crm_payments\n    WHERE customer_id = c.customer_id AND paid_at IS NULL AND due_on < ?1) AS late_minor,\n  (SELECT min(due_on) FROM crm_payments WHERE customer_id = c.customer_id AND paid_at IS NULL) AS next_due_on,\n  (SELECT max(paid_at) FROM crm_payments WHERE customer_id = c.customer_id AND paid_at IS NOT NULL) AS last_paid_at",
        source_kind_column("p"),
        source_kind_column("c")
    )
}

fn payment_select() -> String {
    format!(
        "SELECT p.*, c.currency, c.number AS customer_number, c.name AS customer_name,\n  {} AS source_kind FROM crm_payments AS p JOIN crm_customers AS c ON c.customer_id = p.customer_id",
        source_kind_column("p")
    )
}

fn count_sql(name: &str) -> Option<&'static str> {
    match name {
        "plansByCustomer" => Some("SELECT count(*) AS count FROM crm_plans WHERE customer_id = ?"),
        "paymentsByCustomer" => Some("SELECT count(*) AS count FROM crm_payments WHERE customer_id = ?"),
        "openPlanPayments" => Some("SELECT count(*) AS count FROM crm_payments WHERE plan_id = ? AND paid_at IS NULL"),
        "tags" => Some("SELECT count(*) AS count FROM crm_tags"),
        "statuses" => Some("SELECT count(*) AS count FROM crm_statuses"),
        _ => None,
    }
}

fn action(kind: &str, entries: Vec<(&str, Value)>) -> Value {
    let mut map = Map::new();
    map.insert("kind".to_string(), Value::String(kind.to_string()));
    for (key, value) in entries {
        map.insert(key.to_string(), value);
    }
    Value::Object(map)
}

fn variable(name: &str) -> Value {
    object(vec![("$var", str_value(name))])
}

fn mutation_action(
    name: &str,
    fragments: Vec<String>,
    args: Vec<Value>,
    changes_into: Option<&str>,
) -> Value {
    let mut entries = vec![
        ("name", str_value(name)),
        (
            "fragments",
            Value::Array(fragments.into_iter().map(Value::String).collect()),
        ),
        ("args", Value::Array(args)),
    ];
    if let Some(into) = changes_into {
        entries.push(("changesInto", str_value(into)));
    }
    action("mutation", entries)
}

fn exec_mutation_action(name: &str) -> Value {
    action("execMutation", vec![("name", str_value(name))])
}

fn allocate_id_action(name: &str) -> Value {
    action("allocateId", vec![("into", str_value(name))])
}

fn next_number_action(name: &str, into: &str) -> Value {
    action(
        "nextNumber",
        vec![("name", str_value(name)), ("into", str_value(into))],
    )
}

fn insert_payment_action(payment: Value, append: Option<&str>) -> Value {
    let mut entries = vec![("payment", payment)];
    if let Some(target) = append {
        entries.push(("appendNumberTo", str_value(target)));
    }
    action("insertPayment", entries)
}

fn record_action(customer_id: Value, event: &str, event_details: Value) -> Value {
    action(
        "record",
        vec![
            ("customerId", customer_id),
            ("event", str_value(event)),
            ("details", event_details),
        ],
    )
}

fn log_action(customer_id: Value, event: &str, event_details: Value) -> Value {
    action(
        "log",
        vec![
            ("customerId", customer_id),
            ("event", str_value(event)),
            ("details", event_details),
        ],
    )
}

fn details(entries: Vec<(&str, Value)>) -> Value {
    object(entries)
}

fn plan_actions(actions: Vec<Value>, result: Value, vars: Option<Value>) -> Value {
    let mut map = Map::new();
    map.insert("actions".to_string(), Value::Array(actions));
    map.insert("result".to_string(), result);
    if let Some(values) = vars {
        map.insert("vars".to_string(), values);
    }
    Value::Object(map)
}

fn plan_error(key: &str) -> Value {
    let mut map = Map::new();
    map.insert("error".to_string(), Value::String(key.to_string()));
    map.insert("actions".to_string(), Value::Array(vec![]));
    Value::Object(map)
}

fn linked_change(customer: &Map<String, Value>, patch: &Map<String, Value>) -> Result<bool, String> {
    let source_present = match customer.get("sourceId") {
        None | Some(Value::Null) => false,
        Some(Value::String(_)) => true,
        _ => return Err(invalid()),
    };
    if !source_present {
        return Ok(false);
    }
    let Some(stripe) = patch.get("stripeCustomerId") else {
        return Ok(false);
    };
    let current = field_value(customer, "stripeCustomerId");
    Ok(!same_value(stripe, &current))
}

fn crm_op_linked_change(request: &Value) -> Result<Value, String> {
    let customer = required_object_field(request, "customer")?;
    let patch = required_object_field(request, "patch")?;
    let matched = linked_change(customer, patch)?;
    Ok(value_result(Value::Bool(matched)))
}

fn customer_create_text(input: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let mut text = Map::new();
    for field in TEXT_FIELDS {
        let value = match input.get(field) {
            Some(Value::String(text)) => text.clone(),
            None if field == "name" => return Err(invalid()),
            None => String::new(),
            _ => return Err(invalid()),
        };
        text.insert(field.to_string(), Value::String(value));
    }
    Ok(text)
}

fn customer_record_text(customer: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let mut text = Map::new();
    for field in TEXT_FIELDS {
        text.insert(
            field.to_string(),
            Value::String(required_string(customer, field)?.to_string()),
        );
    }
    Ok(text)
}

fn crm_op_customer_create_plan(request: &Value) -> Result<Value, String> {
    let raw = request.as_object().ok_or_else(invalid)?;
    let at = required_string(raw, "at")?.to_string();
    let input = required_object_field(request, "input")?;
    let text = customer_create_text(input)?;
    let status_id = match input.get("statusId") {
        None | Some(Value::Null) => "lead".to_string(),
        Some(Value::String(value)) => value.clone(),
        _ => return Err(invalid()),
    };
    let owner_agent = match input.get("ownerAgentId") {
        None | Some(Value::Null) => Value::Null,
        Some(value @ Value::String(_)) => value.clone(),
        _ => return Err(invalid()),
    };
    let method = match input.get("method") {
        None | Some(Value::Null) => Value::Null,
        Some(value @ Value::String(_)) => value.clone(),
        _ => return Err(invalid()),
    };
    let currency = required_string(input, "currency")?.to_string();
    let tag_ids = match input.get("tagIds") {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) => items.clone(),
        _ => return Err(invalid()),
    };
    for tag in &tag_ids {
        if !tag.is_string() {
            return Err(invalid());
        }
    }
    let text_field = |field: &str| {
        text.get(field)
            .cloned()
            .unwrap_or_else(|| Value::String(String::new()))
    };
    let args = vec![
        variable("customerId"),
        variable("number"),
        text_field("name"),
        Value::String(status_id),
        owner_agent,
        method,
        Value::String(currency),
        text_field("contactName"),
        text_field("contactEmail"),
        text_field("phone"),
        text_field("billingEmail"),
        text_field("domain"),
        text_field("taxId"),
        text_field("address"),
        text_field("stripeCustomerId"),
        text_field("notes"),
        object(vec![("$searchText", Value::Object(text.clone()))]),
        Value::String(at.clone()),
        Value::String(at),
    ];
    let mut actions = vec![
        allocate_id_action("customerId"),
        next_number_action("customer", "number"),
        mutation_action("crmStore.insertCrmCustomers", vec![], args, None),
    ];
    for tag in tag_ids {
        actions.push(mutation_action(
            "crmStore.insertCrmCustomerTags",
            vec![],
            vec![variable("customerId"), tag],
            None,
        ));
    }
    actions.push(log_action(
        variable("customerId"),
        "customer-created",
        details(vec![("number", variable("number"))]),
    ));
    Ok(value_result(plan_actions(
        actions,
        variable("customerId"),
        None,
    )))
}

fn crm_op_customer_update_plan(request: &Value) -> Result<Value, String> {
    let raw = request.as_object().ok_or_else(invalid)?;
    let customer = required_object_field(request, "customer")?;
    let patch = required_object_field(request, "patch")?;
    if linked_change(customer, patch)? {
        return Ok(value_result(plan_error("error.crm.sourceOwned")));
    }
    let customer_id = required_string(customer, "id")?.to_string();
    let mut text = customer_record_text(customer)?;
    let mut sets: Vec<String> = Vec::new();
    let mut values: Vec<Value> = Vec::new();
    let mut actions: Vec<Value> = Vec::new();
    let mut text_changed = false;
    for (field, column) in TEXT_COLUMNS {
        let Some(value) = patch.get(field) else {
            continue;
        };
        let Value::String(new_value) = value else {
            return Err(invalid());
        };
        let old_value = required_string(customer, field)?;
        if new_value == old_value {
            continue;
        }
        sets.push(format!("{column} = ?"));
        values.push(Value::String(new_value.clone()));
        text.insert(field.to_string(), Value::String(new_value.clone()));
        text_changed = true;
        actions.push(record_action(
            Value::String(customer_id.clone()),
            "field-changed",
            details(vec![
                ("field", str_value(field)),
                ("from", str_value(old_value)),
                ("to", Value::String(new_value.clone())),
            ]),
        ));
    }
    if text_changed {
        sets.push("search_text = ?".to_string());
        values.push(object(vec![("$searchText", Value::Object(text.clone()))]));
    }
    if let Some(value) = patch.get("statusId") {
        let Value::String(target) = value else {
            return Err(invalid());
        };
        let current = required_string(customer, "statusId")?;
        if target != current {
            let from = required_object_field(request, "statusFrom")?;
            let to = required_object_field(request, "statusTo")?;
            let from_id = required_string(from, "id")?.to_string();
            let to_id = required_string(to, "id")?.to_string();
            sets.push("status_id = ?".to_string());
            values.push(Value::String(to_id.clone()));
            actions.push(record_action(
                Value::String(customer_id.clone()),
                "status-changed",
                details(vec![
                    ("from", Value::String(from_id)),
                    ("to", Value::String(to_id)),
                    ("fromLabel", field_value(from, "label")),
                    ("toLabel", field_value(to, "label")),
                ]),
            ));
        }
    }
    if let Some(to) = patch.get("ownerAgentId") {
        let from = field_value(customer, "ownerAgentId");
        if !same_value(to, &from) {
            sets.push("owner_agent_id = ?".to_string());
            values.push(to.clone());
            actions.push(record_action(
                Value::String(customer_id.clone()),
                "field-changed",
                details(vec![
                    ("field", str_value("ownerAgentId")),
                    ("from", from),
                    ("to", to.clone()),
                ]),
            ));
        }
    }
    if let Some(to) = patch.get("method") {
        let from = field_value(customer, "method");
        if !same_value(to, &from) {
            sets.push("method = ?".to_string());
            values.push(to.clone());
            actions.push(record_action(
                Value::String(customer_id.clone()),
                "field-changed",
                details(vec![
                    ("field", str_value("method")),
                    ("from", from),
                    ("to", to.clone()),
                ]),
            ));
        }
    }
    if let Some(value) = patch.get("currency") {
        let Value::String(to) = value else {
            return Err(invalid());
        };
        let from = required_string(customer, "currency")?;
        if to != from {
            let used = raw.get("currencyUsed").and_then(Value::as_i64).unwrap_or(0);
            if used > 0 {
                return Ok(value_result(plan_error("error.crm.currencyInUse")));
            }
            sets.push("currency = ?".to_string());
            values.push(Value::String(to.clone()));
            actions.push(record_action(
                Value::String(customer_id.clone()),
                "field-changed",
                details(vec![
                    ("field", str_value("currency")),
                    ("from", str_value(from)),
                    ("to", Value::String(to.clone())),
                ]),
            ));
        }
    }
    if !sets.is_empty() {
        values.push(Value::String(customer_id));
        actions.push(mutation_action(
            "crmStore.updateCrmCustomersForUpdateCustomer",
            vec![sets.join(", ")],
            values,
            None,
        ));
    }
    Ok(value_result(plan_actions(actions, Value::Null, None)))
}

fn crm_op_customer_tags_plan(request: &Value) -> Result<Value, String> {
    let raw = request.as_object().ok_or_else(invalid)?;
    let customer_id = required_string(raw, "customerId")?.to_string();
    let tag_ids = string_array(raw, "tagIds")?;
    let current = string_array(raw, "current")?;
    let labels = match raw.get("labels") {
        Some(Value::Object(map)) => map,
        _ => return Err(invalid()),
    };
    let added: Vec<String> = tag_ids
        .iter()
        .filter(|tag_id| !current.contains(tag_id))
        .cloned()
        .collect();
    let removed: Vec<String> = current
        .iter()
        .filter(|tag_id| !tag_ids.contains(tag_id))
        .cloned()
        .collect();
    let mut actions = Vec::new();
    if !added.is_empty() || !removed.is_empty() {
        let joined = |ids: &[String]| -> Result<Value, String> {
            if ids.is_empty() {
                return Ok(Value::Null);
            }
            let mut parts = Vec::new();
            for tag_id in ids {
                match labels.get(tag_id) {
                    Some(Value::String(label)) => parts.push(label.clone()),
                    _ => return Err(invalid()),
                }
            }
            Ok(Value::String(parts.join(", ")))
        };
        let added_label = joined(&added)?;
        let removed_label = joined(&removed)?;
        for tag_id in &removed {
            actions.push(mutation_action(
                "crmStore.deleteCrmCustomerTags",
                vec![],
                vec![
                    Value::String(customer_id.clone()),
                    Value::String(tag_id.clone()),
                ],
                None,
            ));
        }
        for tag_id in &added {
            actions.push(mutation_action(
                "crmStore.insertCrmCustomerTags",
                vec![],
                vec![
                    Value::String(customer_id.clone()),
                    Value::String(tag_id.clone()),
                ],
                None,
            ));
        }
        actions.push(record_action(
            Value::String(customer_id),
            "tags-changed",
            details(vec![
                ("added", added_label),
                ("removed", removed_label),
            ]),
        ));
    }
    Ok(value_result(plan_actions(actions, Value::Null, None)))
}

fn crm_op_customer_delete_plan(request: &Value) -> Result<Value, String> {
    let customer = required_object_field(request, "customer")?;
    let mut actions = Vec::new();
    if let Some(Value::String(source_ref)) = customer.get("sourceRef") {
        actions.push(mutation_action(
            "crmStore.insertCrmSourceIgnored",
            vec![],
            vec![Value::String(source_ref.clone())],
            None,
        ));
    }
    actions.push(mutation_action(
        "crmStore.deleteCrmCustomers",
        vec![],
        vec![Value::String(required_string(customer, "id")?.to_string())],
        None,
    ));
    Ok(value_result(plan_actions(actions, Value::Null, None)))
}

fn crm_op_plan_create_plan(request: &Value) -> Result<Value, String> {
    let raw = request.as_object().ok_or_else(invalid)?;
    let at = required_string(raw, "at")?.to_string();
    let input = required_object_field(request, "input")?;
    let customer = required_object_field(request, "customer")?;
    let plan_count = number_value(raw, "planCount")?;
    if plan_count >= 50 {
        return Ok(value_result(plan_error("error.crm.tooManyPlans")));
    }
    let customer_id = required_string(customer, "id")?.to_string();
    let currency = required_string(customer, "currency")?.to_string();
    let method = field_value(customer, "method");
    let name = required_string(input, "name")?.to_string();
    let amount = input.get("amountMinor").cloned().ok_or_else(invalid)?;
    let every = required_string(input, "every")?.to_string();
    let starts_on = required_string(input, "startsOn")?.to_string();
    let actions = vec![
        allocate_id_action("planId"),
        mutation_action(
            "crmStore.insertCrmPlans",
            vec![],
            vec![
                variable("planId"),
                Value::String(customer_id.clone()),
                Value::String(name.clone()),
                amount.clone(),
                Value::String(every.clone()),
                Value::String(starts_on.clone()),
                Value::String(at.clone()),
                Value::String(at.clone()),
            ],
            None,
        ),
        allocate_id_action("paymentId"),
        next_number_action("payment", "number"),
        mutation_action(
            "crmStore.insertCrmPayments",
            vec![],
            vec![
                variable("paymentId"),
                variable("number"),
                Value::String(customer_id.clone()),
                variable("planId"),
                Value::String(name.clone()),
                amount.clone(),
                Value::String(starts_on.clone()),
                Value::Null,
                method,
                Value::Null,
                Value::Null,
                Value::String(at.clone()),
                Value::String(at),
            ],
            None,
        ),
        record_action(
            Value::String(customer_id),
            "plan-created",
            details(vec![
                ("plan", Value::String(name)),
                ("amountMinor", amount),
                ("currency", Value::String(currency)),
                ("every", Value::String(every)),
                ("startsOn", Value::String(starts_on)),
                ("payment", variable("number")),
            ]),
        ),
    ];
    let result = variable("planId");
    Ok(value_result(plan_actions(actions, result, None)))
}

fn crm_op_plan_update_plan(request: &Value) -> Result<Value, String> {
    let raw = request.as_object().ok_or_else(invalid)?;
    let at = required_string(raw, "at")?.to_string();
    let plan = required_object_field(request, "plan")?;
    let customer = required_object_field(request, "customer")?;
    let patch = required_object_field(request, "patch")?;
    if !matches!(field_value(plan, "source"), Value::Null) {
        return Ok(value_result(plan_error("error.crm.sourceOwned")));
    }
    let plan_id = required_string(plan, "id")?.to_string();
    let plan_name = required_string(plan, "name")?.to_string();
    let plan_every = required_string(plan, "every")?.to_string();
    let customer_id = required_string(plan, "customerId")?.to_string();
    let currency = required_string(customer, "currency")?.to_string();
    let mut actions = Vec::new();
    if let Some(value) = patch.get("name") {
        let Value::String(name) = value else {
            return Err(invalid());
        };
        if name != &plan_name {
            actions.push(mutation_action(
                "crmStore.updateCrmPlans",
                vec![],
                vec![
                    Value::String(name.clone()),
                    Value::String(at.clone()),
                    Value::String(plan_id.clone()),
                ],
                None,
            ));
            actions.push(record_action(
                Value::String(customer_id.clone()),
                "plan-changed",
                details(vec![
                    ("plan", Value::String(plan_name.clone())),
                    ("field", str_value("name")),
                    ("from", Value::String(plan_name.clone())),
                    ("to", Value::String(name.clone())),
                    ("currency", Value::String(currency.clone())),
                ]),
            ));
        }
    }
    if let Some(value) = patch.get("amountMinor") {
        let old_amount = field_value(plan, "amountMinor");
        if !same_value(value, &old_amount) {
            actions.push(mutation_action(
                "crmStore.updateCrmPlansForUpdatePlan",
                vec![],
                vec![
                    value.clone(),
                    Value::String(at.clone()),
                    Value::String(plan_id.clone()),
                ],
                None,
            ));
            actions.push(mutation_action(
                "crmStore.updateCrmPayments",
                vec![],
                vec![
                    value.clone(),
                    Value::String(at.clone()),
                    Value::String(plan_id.clone()),
                    old_amount.clone(),
                ],
                None,
            ));
            actions.push(record_action(
                Value::String(customer_id.clone()),
                "plan-changed",
                details(vec![
                    ("plan", Value::String(plan_name.clone())),
                    ("field", str_value("amountMinor")),
                    ("from", old_amount),
                    ("to", value.clone()),
                    ("currency", Value::String(currency.clone())),
                ]),
            ));
        }
    }
    if let Some(value) = patch.get("every") {
        let Value::String(every) = value else {
            return Err(invalid());
        };
        if every != &plan_every {
            actions.push(mutation_action(
                "crmStore.updatePlanInterval",
                vec![],
                vec![
                    Value::String(every.clone()),
                    Value::String(at.clone()),
                    Value::String(plan_id.clone()),
                ],
                None,
            ));
            actions.push(record_action(
                Value::String(customer_id),
                "plan-changed",
                details(vec![
                    ("plan", Value::String(plan_name)),
                    ("field", str_value("every")),
                    ("from", Value::String(plan_every)),
                    ("to", Value::String(every.clone())),
                    ("currency", Value::String(currency)),
                ]),
            ));
        }
    }
    Ok(value_result(plan_actions(actions, Value::Null, None)))
}

fn crm_op_plan_end_plan(request: &Value) -> Result<Value, String> {
    let raw = request.as_object().ok_or_else(invalid)?;
    let at = required_string(raw, "at")?.to_string();
    let plan = required_object_field(request, "plan")?;
    let ends_on = required_string(raw, "endsOn")?.to_string();
    if !matches!(field_value(plan, "source"), Value::Null) {
        return Ok(value_result(plan_error("error.crm.sourceOwned")));
    }
    let starts_on = required_string(plan, "startsOn")?;
    if ends_on.as_str() < starts_on {
        return Ok(value_result(plan_error("error.crm.planEndsBeforeStart")));
    }
    let plan_id = required_string(plan, "id")?.to_string();
    if field_value(plan, "endsOn") == Value::String(ends_on.clone()) {
        return Ok(value_result(plan_actions(vec![], Value::Null, None)));
    }
    let plan_name = required_string(plan, "name")?.to_string();
    let customer_id = required_string(plan, "customerId")?.to_string();
    let actions = vec![
        mutation_action(
            "crmStore.updateCrmPlansForEndPlan",
            vec![],
            vec![
                Value::String(ends_on.clone()),
                Value::String(at),
                Value::String(plan_id.clone()),
            ],
            None,
        ),
        mutation_action(
            "crmStore.deleteCrmPayments",
            vec!["AND due_on > ?".to_string()],
            vec![
                Value::String(plan_id),
                Value::String(ends_on.clone()),
            ],
            Some("removedPayments"),
        ),
        record_action(
            Value::String(customer_id),
            "plan-ended",
            details(vec![
                ("plan", Value::String(plan_name)),
                ("endsOn", Value::String(ends_on)),
                ("removedPayments", variable("removedPayments")),
            ]),
        ),
    ];
    Ok(value_result(plan_actions(actions, Value::Null, None)))
}

fn crm_op_plan_delete_plan(request: &Value) -> Result<Value, String> {
    let plan = required_object_field(request, "plan")?;
    if !matches!(field_value(plan, "source"), Value::Null) {
        return Ok(value_result(plan_error("error.crm.sourceOwned")));
    }
    let plan_id = required_string(plan, "id")?.to_string();
    let plan_name = required_string(plan, "name")?.to_string();
    let customer_id = required_string(plan, "customerId")?.to_string();
    let actions = vec![
        mutation_action(
            "crmStore.deleteCrmPayments",
            vec![String::new()],
            vec![Value::String(plan_id.clone())],
            Some("removedPayments"),
        ),
        mutation_action(
            "crmStore.deleteCrmPlans",
            vec![],
            vec![Value::String(plan_id)],
            None,
        ),
        record_action(
            Value::String(customer_id),
            "plan-deleted",
            details(vec![
                ("plan", Value::String(plan_name)),
                ("removedPayments", variable("removedPayments")),
            ]),
        ),
    ];
    Ok(value_result(plan_actions(actions, Value::Null, None)))
}

fn crm_op_payment_create_plan(request: &Value) -> Result<Value, String> {
    let raw = request.as_object().ok_or_else(invalid)?;
    let at = required_string(raw, "at")?.to_string();
    let payment = required_object_field(request, "payment")?;
    let customer = required_object_field(request, "customer")?;
    let paid_at = raw.get("paidAt").cloned().unwrap_or(Value::Null);
    match &paid_at {
        Value::Null | Value::String(_) => {}
        _ => return Err(invalid()),
    }
    let customer_id = required_string(customer, "id")?.to_string();
    let currency = required_string(customer, "currency")?.to_string();
    let label = required_string(payment, "label")?.to_string();
    let amount = payment.get("amountMinor").cloned().ok_or_else(invalid)?;
    let due_on = required_string(payment, "dueOn")?.to_string();
    let method = match payment.get("method") {
        None => field_value(customer, "method"),
        Some(value) if value.is_null() || value.is_string() => value.clone(),
        _ => return Err(invalid()),
    };
    let actions = vec![
        allocate_id_action("paymentId"),
        next_number_action("payment", "number"),
        mutation_action(
            "crmStore.insertCrmPayments",
            vec![],
            vec![
                variable("paymentId"),
                variable("number"),
                Value::String(customer_id.clone()),
                Value::Null,
                Value::String(label.clone()),
                amount.clone(),
                Value::String(due_on.clone()),
                paid_at.clone(),
                method,
                Value::Null,
                Value::Null,
                Value::String(at.clone()),
                Value::String(at),
            ],
            None,
        ),
        record_action(
            Value::String(customer_id),
            "payment-created",
            details(vec![
                ("number", variable("number")),
                ("label", Value::String(label)),
                ("amountMinor", amount),
                ("currency", Value::String(currency)),
                ("dueOn", Value::String(due_on)),
                ("paidAt", paid_at),
            ]),
        ),
    ];
    let result = variable("paymentId");
    Ok(value_result(plan_actions(actions, result, None)))
}

fn crm_op_payment_update_plan(request: &Value) -> Result<Value, String> {
    let raw = request.as_object().ok_or_else(invalid)?;
    let at = required_string(raw, "at")?.to_string();
    let payment = required_object_field(request, "payment")?;
    let patch = required_object_field(request, "patch")?;
    if !matches!(field_value(payment, "source"), Value::Null) {
        return Ok(value_result(plan_error("error.crm.sourceOwned")));
    }
    let payment_id = required_string(payment, "id")?.to_string();
    let customer_id = required_string(payment, "customerId")?.to_string();
    let currency = required_string(payment, "currency")?.to_string();
    let number = field_value(payment, "number");
    let mut actions = Vec::new();
    let fields = [
        ("label", "label"),
        ("amountMinor", "amount_minor"),
        ("dueOn", "due_on"),
        ("method", "method"),
    ];
    for (field, column) in fields {
        let Some(to) = patch.get(field) else {
            continue;
        };
        let from = field_value(payment, field);
        if same_value(to, &from) {
            continue;
        }
        actions.push(mutation_action(
            "crmStore.updateCrmPaymentsForUpdatePayment",
            vec![column.to_string()],
            vec![
                to.clone(),
                Value::String(at.clone()),
                Value::String(payment_id.clone()),
            ],
            None,
        ));
        actions.push(record_action(
            Value::String(customer_id.clone()),
            "payment-changed",
            details(vec![
                ("number", number.clone()),
                ("field", str_value(field)),
                ("from", from),
                ("to", to.clone()),
                ("currency", Value::String(currency.clone())),
            ]),
        ));
    }
    Ok(value_result(plan_actions(actions, Value::Null, None)))
}

fn crm_op_payment_mark_paid_plan(request: &Value) -> Result<Value, String> {
    let raw = request.as_object().ok_or_else(invalid)?;
    let at = required_string(raw, "at")?.to_string();
    let payment = required_object_field(request, "payment")?;
    if !matches!(field_value(payment, "source"), Value::Null) {
        return Ok(value_result(plan_error("error.crm.sourceOwned")));
    }
    let payment_id = required_string(payment, "id")?.to_string();
    let customer_id = required_string(payment, "customerId")?.to_string();
    let number = field_value(payment, "number");
    let paid_at = raw.get("paidAt").cloned().unwrap_or(Value::Null);
    let mut actions = Vec::new();
    match paid_at {
        Value::Null => {
            if matches!(field_value(payment, "paidAt"), Value::Null) {
                return Ok(value_result(plan_actions(actions, Value::Null, None)));
            }
            actions.push(mutation_action(
                "crmStore.updateCrmPaymentsForMarkPaid",
                vec![],
                vec![
                    Value::Null,
                    Value::String(at),
                    Value::String(payment_id),
                ],
                None,
            ));
            actions.push(record_action(
                Value::String(customer_id),
                "payment-unpaid",
                details(vec![
                    ("number", number),
                    ("label", field_value(payment, "label")),
                ]),
            ));
        }
        Value::String(at_paid) => {
            let current_paid = field_value(payment, "paidAt");
            if !matches!(current_paid, Value::Null) {
                if current_paid == Value::String(at_paid.clone()) {
                    return Ok(value_result(plan_actions(actions, Value::Null, None)));
                }
                actions.push(mutation_action(
                    "crmStore.updateCrmPaymentsForMarkPaid",
                    vec![],
                    vec![
                        Value::String(at_paid.clone()),
                        Value::String(at),
                        Value::String(payment_id),
                    ],
                    None,
                ));
                actions.push(record_action(
                    Value::String(customer_id),
                    "payment-changed",
                    details(vec![
                        ("number", number),
                        ("field", str_value("paidAt")),
                        ("from", current_paid),
                        ("to", Value::String(at_paid)),
                    ]),
                ));
            } else {
                actions.push(mutation_action(
                    "crmStore.updateCrmPaymentsForMarkPaid",
                    vec![],
                    vec![
                        Value::String(at_paid.clone()),
                        Value::String(at),
                        Value::String(payment_id),
                    ],
                    None,
                ));
                actions.push(record_action(
                    Value::String(customer_id),
                    "payment-paid",
                    details(vec![
                        ("number", number),
                        ("label", field_value(payment, "label")),
                        ("amountMinor", field_value(payment, "amountMinor")),
                        ("currency", field_value(payment, "currency")),
                        ("paidAt", Value::String(at_paid)),
                    ]),
                ));
                if let Some(Value::String(plan_id)) = payment.get("planId") {
                    actions.push(action(
                        "nextPlanPayment",
                        vec![
                            ("planId", Value::String(plan_id.clone())),
                            ("paidMethod", field_value(payment, "method")),
                        ],
                    ));
                }
            }
        }
        _ => return Err(invalid()),
    }
    Ok(value_result(plan_actions(actions, Value::Null, None)))
}

fn crm_op_payment_split_plan(request: &Value) -> Result<Value, String> {
    let raw = request.as_object().ok_or_else(invalid)?;
    let at = required_string(raw, "at")?.to_string();
    let payment = required_object_field(request, "payment")?;
    let parts = match raw.get("parts") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    if !matches!(field_value(payment, "source"), Value::Null) {
        return Ok(value_result(plan_error("error.crm.sourceOwned")));
    }
    if !matches!(field_value(payment, "paidAt"), Value::Null) {
        return Ok(value_result(plan_error("error.crm.paymentPaid")));
    }
    let payment_amount = number_value(payment, "amountMinor")?;
    let mut total = 0i64;
    for part in parts {
        let item = part.as_object().ok_or_else(invalid)?;
        total += number_value(item, "amountMinor")?;
    }
    if total != payment_amount {
        return Ok(value_result(plan_error("error.crm.splitTotal")));
    }
    let Some(first) = parts.first().and_then(Value::as_object) else {
        return Ok(value_result(plan_error("error.crm.invalidChange")));
    };
    let first_amount = first.get("amountMinor").cloned().ok_or_else(invalid)?;
    let first_due = first.get("dueOn").cloned().ok_or_else(invalid)?;
    let payment_id = required_string(payment, "id")?.to_string();
    let customer_id = required_string(payment, "customerId")?.to_string();
    let currency = required_string(payment, "currency")?.to_string();
    let number = field_value(payment, "number");
    let mut actions = vec![mutation_action(
        "crmStore.updateCrmPaymentsForSplit",
        vec![],
        vec![
            first_amount,
            first_due,
            Value::String(at.clone()),
            Value::String(payment_id),
        ],
        None,
    )];
    for part in &parts[1..] {
        let item = part.as_object().ok_or_else(invalid)?;
        let amount = item.get("amountMinor").cloned().ok_or_else(invalid)?;
        let due_on = item.get("dueOn").cloned().ok_or_else(invalid)?;
        let inserted = object(vec![
            ("customerId", field_value(payment, "customerId")),
            ("planId", field_value(payment, "planId")),
            ("label", field_value(payment, "label")),
            ("amountMinor", amount),
            ("dueOn", due_on),
            ("paidAt", Value::Null),
            ("method", field_value(payment, "method")),
        ]);
        actions.push(insert_payment_action(inserted, Some("numbers")));
    }
    actions.push(record_action(
        Value::String(customer_id),
        "payment-split",
        details(vec![
            ("number", number.clone()),
            ("parts", Value::from(parts.len() as i64)),
            (
                "numbers",
                object(vec![(
                    "$join",
                    object(vec![
                        ("list", str_value("numbers")),
                        ("separator", str_value(", ")),
                    ]),
                )]),
            ),
            ("amountMinor", field_value(payment, "amountMinor")),
            ("currency", Value::String(currency)),
        ]),
    ));
    let vars = object(vec![("numbers", Value::Array(vec![number]))]);
    Ok(value_result(plan_actions(actions, Value::Null, Some(vars))))
}

fn crm_op_payment_delete_plan(request: &Value) -> Result<Value, String> {
    let payment = required_object_field(request, "payment")?;
    if !matches!(field_value(payment, "source"), Value::Null) {
        return Ok(value_result(plan_error("error.crm.sourceOwned")));
    }
    let actions = vec![
        mutation_action(
            "crmSourceStore.deleteCrmPayments",
            vec![],
            vec![Value::String(required_string(payment, "id")?.to_string())],
            None,
        ),
        record_action(
            Value::String(required_string(payment, "customerId")?.to_string()),
            "payment-deleted",
            details(vec![
                ("number", field_value(payment, "number")),
                ("label", field_value(payment, "label")),
                ("amountMinor", field_value(payment, "amountMinor")),
                ("currency", field_value(payment, "currency")),
                ("paidAt", field_value(payment, "paidAt")),
            ]),
        ),
    ];
    Ok(value_result(plan_actions(actions, Value::Null, None)))
}

fn crm_op_tag_create_plan(request: &Value) -> Result<Value, String> {
    let raw = request.as_object().ok_or_else(invalid)?;
    let at = required_string(raw, "at")?.to_string();
    let label = required_string(raw, "label")?.to_string();
    let count = number_value(raw, "count")?;
    if count >= 500 {
        return Ok(value_result(plan_error("error.crm.tooManyTags")));
    }
    let actions = vec![
        allocate_id_action("tagId"),
        mutation_action(
            "crmStore.insertCrmTags",
            vec![],
            vec![
                variable("tagId"),
                Value::String(label),
                Value::String(at),
            ],
            None,
        ),
    ];
    let result = variable("tagId");
    Ok(value_result(plan_actions(actions, result, None)))
}

fn crm_op_tag_delete_plan(request: &Value) -> Result<Value, String> {
    let tag = required_object_field(request, "tag")?;
    let raw = request.as_object().ok_or_else(invalid)?;
    let customers = string_array(raw, "customers")?;
    let label = required_string(tag, "label")?.to_string();
    let mut actions = Vec::new();
    for customer_id in &customers {
        actions.push(record_action(
            Value::String(customer_id.clone()),
            "tags-changed",
            details(vec![("added", Value::Null), ("removed", Value::String(label.clone()))]),
        ));
    }
    actions.push(mutation_action(
        "crmStore.deleteCrmTags",
        vec![],
        vec![Value::String(required_string(tag, "id")?.to_string())],
        None,
    ));
    Ok(value_result(plan_actions(actions, Value::Null, None)))
}

fn crm_op_status_create_plan(request: &Value) -> Result<Value, String> {
    let raw = request.as_object().ok_or_else(invalid)?;
    let at = required_string(raw, "at")?.to_string();
    let label = required_string(raw, "label")?.to_string();
    let count = number_value(raw, "count")?;
    if count >= 50 {
        return Ok(value_result(plan_error("error.crm.tooManyStatuses")));
    }
    let index = count % TONES.len() as i64;
    let tone = usize::try_from(index)
        .ok()
        .and_then(|value| TONES.get(value).copied())
        .unwrap_or("secondary");
    let actions = vec![
        allocate_id_action("statusId"),
        mutation_action(
            "crmStore.insertCrmStatuses",
            vec![],
            vec![
                variable("statusId"),
                Value::String(label),
                Value::String(tone.to_string()),
                Value::String(at),
            ],
            None,
        ),
    ];
    let result = variable("statusId");
    Ok(value_result(plan_actions(actions, result, None)))
}

fn crm_op_status_delete_plan(request: &Value) -> Result<Value, String> {
    let raw = request.as_object().ok_or_else(invalid)?;
    let from = required_object_field(request, "from")?;
    let to = required_object_field(request, "to")?;
    let customers = string_array(raw, "customers")?;
    let from_id = required_string(from, "id")?.to_string();
    let to_id = required_string(to, "id")?.to_string();
    let from_label = field_value(from, "label");
    let to_label = field_value(to, "label");
    let mut actions = vec![mutation_action(
        "crmStore.updateCrmCustomersForDeleteStatus",
        vec![],
        vec![
            Value::String(to_id.clone()),
            Value::String(from_id.clone()),
        ],
        None,
    )];
    for customer_id in customers {
        actions.push(record_action(
            Value::String(customer_id),
            "status-changed",
            details(vec![
                ("from", Value::String(from_id.clone())),
                ("to", Value::String(to_id.clone())),
                ("fromLabel", from_label.clone()),
                ("toLabel", to_label.clone()),
            ]),
        ));
    }
    actions.push(mutation_action(
        "crmStore.deleteCrmStatuses",
        vec![],
        vec![Value::String(from_id)],
        None,
    ));
    Ok(value_result(plan_actions(actions, Value::Null, None)))
}

fn crm_op_private_fields_plan(request: &Value) -> Result<Value, String> {
    let raw = request.as_object().ok_or_else(invalid)?;
    let fields = string_array(raw, "fields")?;
    let mut actions = vec![exec_mutation_action("crmStore.deleteCrmPrivateFields")];
    for field in fields {
        actions.push(mutation_action(
            "crmStore.insertCrmPrivateFields",
            vec![],
            vec![Value::String(field)],
            None,
        ));
    }
    Ok(value_result(plan_actions(actions, Value::Null, None)))
}

fn crm_op_agent_access_plan(request: &Value) -> Result<Value, String> {
    let raw = request.as_object().ok_or_else(invalid)?;
    let at = required_string(raw, "at")?.to_string();
    let agent_ids = match raw.get("agentIds") {
        Some(Value::Array(items)) => items.clone(),
        _ => return Err(invalid()),
    };
    for agent_id in &agent_ids {
        if !agent_id.is_string() {
            return Err(invalid());
        }
    }
    let kept = serde_json::to_string(&Value::Array(agent_ids.clone())).map_err(|_| invalid())?;
    let mut actions = vec![mutation_action(
        "crmStore.deleteCrmAgentAccess",
        vec![],
        vec![Value::String(kept)],
        None,
    )];
    for agent_id in agent_ids {
        actions.push(mutation_action(
            "crmStore.insertCrmAgentAccess",
            vec![],
            vec![agent_id, Value::String(at.clone())],
            None,
        ));
    }
    Ok(value_result(plan_actions(actions, Value::Null, None)))
}

fn crm_op_payments_page(request: &Value) -> Result<Value, String> {
    let raw = request.as_object().ok_or_else(invalid)?;
    let state = match raw.get("state") {
        Some(Value::String(text)) => text.as_str(),
        _ => return Err(invalid()),
    };
    let open = state == "open";
    let mut where_parts = vec![if open {
        "p.paid_at IS NULL".to_string()
    } else {
        "p.paid_at IS NOT NULL".to_string()
    }];
    let mut parameters: Vec<Value> = Vec::new();
    if let Some(value) = raw.get("customerId") {
        match value {
            Value::Null => {}
            Value::String(text) => {
                where_parts.push("p.customer_id = ?".to_string());
                parameters.push(Value::String(text.clone()));
            }
            _ => return Err(invalid()),
        }
    }
    if let Some(value) = raw.get("after") {
        match value {
            Value::Null => {}
            Value::String(cursor) => {
                let Some((key, second)) = cursor_pair(cursor) else {
                    return Ok(value_result(object(vec![(
                        "error",
                        str_value("error.crm.badCursor"),
                    )])));
                };
                let Some(number) = safe_integer(&second) else {
                    return Ok(value_result(object(vec![(
                        "error",
                        str_value("error.crm.badCursor"),
                    )])));
                };
                where_parts.push(if open {
                    "(p.due_on, p.number) > (?, ?)".to_string()
                } else {
                    "(p.paid_at, p.number) < (?, ?)".to_string()
                });
                parameters.push(Value::String(key));
                parameters.push(Value::Number(number.into()));
            }
            _ => return Err(invalid()),
        }
    }
    let order = if open {
        "p.due_on, p.number"
    } else {
        "p.paid_at DESC, p.number DESC"
    };
    Ok(value_result(object(vec![
        ("open", Value::Bool(open)),
        ("where", Value::String(where_parts.join(" AND "))),
        ("order", Value::String(order.to_string())),
        ("parameters", Value::Array(parameters)),
    ])))
}

fn crm_op_activity_page(request: &Value) -> Result<Value, String> {
    let raw = request.as_object().ok_or_else(invalid)?;
    let customer_id = required_string(raw, "customerId")?.to_string();
    let mut parameters = vec![Value::String(customer_id)];
    let mut where_text = String::new();
    if let Some(value) = raw.get("after") {
        match value {
            Value::Null => {}
            Value::String(cursor) => {
                let Some((created_at, second)) = cursor_pair(cursor) else {
                    return Ok(value_result(object(vec![(
                        "error",
                        str_value("error.crm.badCursor"),
                    )])));
                };
                let Value::String(activity_id) = second else {
                    return Ok(value_result(object(vec![(
                        "error",
                        str_value("error.crm.badCursor"),
                    )])));
                };
                where_text = "AND (created_at, activity_id) < (?, ?)".to_string();
                parameters.push(Value::String(created_at));
                parameters.push(Value::String(activity_id));
            }
            _ => return Err(invalid()),
        }
    }
    Ok(value_result(object(vec![
        ("where", Value::String(where_text)),
        ("parameters", Value::Array(parameters)),
        ("pageSize", Value::from(100)),
        ("limit", Value::from(101)),
    ])))
}

fn crm_op_number_cursor(request: &Value) -> Result<Value, String> {
    let raw = request.as_object().ok_or_else(invalid)?;
    let cursor = match raw.get("cursor") {
        Some(Value::String(text)) => text.as_str(),
        _ => "",
    };
    let Some((key, second)) = cursor_pair(cursor) else {
        return Ok(value_result(object(vec![(
            "error",
            str_value("error.crm.badCursor"),
        )])));
    };
    let Some(number) = safe_integer(&second) else {
        return Ok(value_result(object(vec![(
            "error",
            str_value("error.crm.badCursor"),
        )])));
    };
    Ok(value_result(object(vec![
        ("key", Value::String(key)),
        ("number", Value::Number(number.into())),
    ])))
}

fn crm_op_proposal_refusal(request: &Value) -> Result<Value, String> {
    let raw = request.as_object().ok_or_else(invalid)?;
    let agent_pending = number_value(raw, "agentPending")?;
    let total_pending = number_value(raw, "totalPending")?;
    let error = if agent_pending >= 50 || total_pending >= 500 {
        Value::String("error.crm.tooManyProposals".to_string())
    } else {
        Value::Null
    };
    Ok(value_result(object(vec![("error", error)])))
}

fn crm_op_next_plan_due_on(request: &Value) -> Result<Value, String> {
    let raw = request.as_object().ok_or_else(invalid)?;
    let every = required_string(raw, "every")?;
    let starts_on = required_string(raw, "startsOn")?;
    let ends_on = match raw.get("endsOn") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.as_str()),
        _ => return Err(invalid()),
    };
    let last_due_on = match raw.get("lastDueOn") {
        None | Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.as_str()),
        _ => return Err(invalid()),
    };
    let months: i64 = match every {
        "month" => 1,
        "quarter" => 3,
        "year" => 12,
        "once" => {
            return Ok(value_result(Value::Null));
        }
        _ => return Err(invalid()),
    };
    let mut step = 1i64;
    let mut due_on: Option<String> = loop {
        let Some(next) = add_months_text(starts_on, months.saturating_mul(step)) else {
            break None;
        };
        if last_due_on.is_none_or(|last| next.as_str() > last) {
            break Some(next);
        }
        step += 1;
    };
    if let (Some(next), Some(end)) = (due_on.as_deref(), ends_on)
        && next > end
    {
        due_on = None;
    }
    let value = due_on.map(Value::String).unwrap_or(Value::Null);
    Ok(value_result(value))
}

fn crm_op_next_plan_payment_plan(request: &Value) -> Result<Value, String> {
    let raw = request.as_object().ok_or_else(invalid)?;
    let at = required_string(raw, "at")?.to_string();
    let plan = required_object_field(request, "plan")?;
    let customer = required_object_field(request, "customer")?;
    let due_on = required_string(raw, "dueOn")?.to_string();
    let method = match raw.get("paidMethod") {
        None | Some(Value::Null) => field_value(customer, "method"),
        Some(value @ Value::String(_)) => value.clone(),
        _ => return Err(invalid()),
    };
    let customer_id = required_string(customer, "id")?.to_string();
    let currency = required_string(customer, "currency")?.to_string();
    let plan_id = required_string(plan, "id")?.to_string();
    let plan_name = required_string(plan, "name")?.to_string();
    let amount = field_value(plan, "amountMinor");
    let actions = vec![
        allocate_id_action("paymentId"),
        next_number_action("payment", "number"),
        mutation_action(
            "crmStore.insertCrmPayments",
            vec![],
            vec![
                variable("paymentId"),
                variable("number"),
                Value::String(customer_id.clone()),
                Value::String(plan_id),
                Value::String(plan_name.clone()),
                amount.clone(),
                Value::String(due_on.clone()),
                Value::Null,
                method,
                Value::Null,
                Value::Null,
                Value::String(at.clone()),
                Value::String(at),
            ],
            None,
        ),
        record_action(
            Value::String(customer_id),
            "payment-created",
            details(vec![
                ("number", variable("number")),
                ("label", Value::String(plan_name.clone())),
                ("amountMinor", amount),
                ("currency", Value::String(currency)),
                ("dueOn", Value::String(due_on)),
                ("paidAt", Value::Null),
                ("plan", Value::String(plan_name)),
            ]),
        ),
    ];
    Ok(value_result(plan_actions(actions, Value::Null, None)))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request
        .get("op")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match op.as_str() {
        "sourceOwns" => crm_op_source_owns(&request),
        "knownErrorKey" => crm_op_known_error_key(&request),
        "jsonArray" => crm_op_json_array(&request),
        "cursorKey" => crm_op_cursor_key(&request),
        "decodeDetails" => crm_op_decode_details(&request),
        "customerText" => crm_op_customer_text(&request),
        "localDate" => local_date(&request),
        "addMonths" => add_months(&request),
        "encodeCursor" => encode_cursor(&request),
        "customerColumns" => Ok(text_result(customer_columns())),
        "paymentSelect" => Ok(text_result(payment_select())),
        "planSourceKind" => {
            let raw = request.as_object().ok_or_else(invalid)?;
            let alias = required_string(raw, "alias")?;
            Ok(text_result(source_kind_column(alias)))
        }
        "countSql" => {
            let raw = request.as_object().ok_or_else(invalid)?;
            let name = required_string(raw, "name")?;
            let text = count_sql(name).ok_or_else(invalid)?;
            Ok(text_result(text.to_string()))
        }
        "linkedChange" => crm_op_linked_change(&request),
        "customerCreatePlan" => crm_op_customer_create_plan(&request),
        "customerUpdatePlan" => crm_op_customer_update_plan(&request),
        "customerTagsPlan" => crm_op_customer_tags_plan(&request),
        "customerDeletePlan" => crm_op_customer_delete_plan(&request),
        "planCreatePlan" => crm_op_plan_create_plan(&request),
        "planUpdatePlan" => crm_op_plan_update_plan(&request),
        "planEndPlan" => crm_op_plan_end_plan(&request),
        "planDeletePlan" => crm_op_plan_delete_plan(&request),
        "paymentCreatePlan" => crm_op_payment_create_plan(&request),
        "paymentUpdatePlan" => crm_op_payment_update_plan(&request),
        "paymentMarkPaidPlan" => crm_op_payment_mark_paid_plan(&request),
        "paymentSplitPlan" => crm_op_payment_split_plan(&request),
        "paymentDeletePlan" => crm_op_payment_delete_plan(&request),
        "tagCreatePlan" => crm_op_tag_create_plan(&request),
        "tagDeletePlan" => crm_op_tag_delete_plan(&request),
        "statusCreatePlan" => crm_op_status_create_plan(&request),
        "statusDeletePlan" => crm_op_status_delete_plan(&request),
        "privateFieldsPlan" => crm_op_private_fields_plan(&request),
        "agentAccessPlan" => crm_op_agent_access_plan(&request),
        "numberCursor" => crm_op_number_cursor(&request),
        "paymentsPage" => crm_op_payments_page(&request),
        "activityPage" => crm_op_activity_page(&request),
        "proposalRefusal" => crm_op_proposal_refusal(&request),
        "nextPlanDueOn" => crm_op_next_plan_due_on(&request),
        "nextPlanPaymentPlan" => crm_op_next_plan_payment_plan(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_crm_dates_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_crm_dates_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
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
