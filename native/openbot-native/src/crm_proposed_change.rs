use serde_json::{Map, Value};
use std::ffi::CStr;
use std::ffi::c_char;

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn text_opt<'a>(input: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    input.get(key).and_then(Value::as_str)
}

fn flag(input: &Map<String, Value>, key: &str) -> bool {
    input.get(key).and_then(Value::as_bool) == Some(true)
}

fn record_of<'a>(parent: &'a Map<String, Value>, key: &str) -> Result<&'a Map<String, Value>, String> {
    parent
        .get(key)
        .and_then(Value::as_object)
        .ok_or_else(invalid)
}

fn text_of<'a>(parent: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    parent
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(invalid)
}

fn set_field(record: &mut Map<String, Value>, key: &str, value: Value) {
    record.insert(key.to_string(), value);
}

fn without_amount(record: &Map<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    for (key, value) in record {
        if key != "amount" {
            out.insert(key.clone(), value.clone());
        }
    }
    out
}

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

fn customer_fields(raw: &Map<String, Value>, status_id: Option<&str>) -> Map<String, Value> {
    let mut out = Map::new();
    for field in TEXT_FIELDS {
        if let Some(value) = raw.get(field) {
            set_field(&mut out, field, value.clone());
        }
    }
    if let Some(status) = status_id {
        set_field(&mut out, "statusId", Value::String(status.to_string()));
    }
    if let Some(value) = raw.get("ownerAgentId") {
        set_field(&mut out, "ownerAgentId", value.clone());
    }
    if let Some(value) = raw.get("method") {
        set_field(&mut out, "method", value.clone());
    }
    if let Some(currency) = raw.get("currency").and_then(Value::as_str) {
        set_field(&mut out, "currency", Value::String(currency.to_uppercase()));
    }
    out
}

fn status_id_of(resolved: &Map<String, Value>) -> Option<&str> {
    resolved.get("statusId").and_then(Value::as_str)
}

fn customer_id_out(resolved: &Map<String, Value>) -> Value {
    resolved.get("customerIdOut").cloned().unwrap_or(Value::Null)
}

fn number_field(resolved: &Map<String, Value>, key: &str) -> Result<Value, String> {
    resolved.get(key).cloned().ok_or_else(invalid)
}

fn proposed_change(change: &Map<String, Value>, resolved: &Map<String, Value>) -> Result<Value, String> {
    let kind = text_of(change, "kind")?;
    let mut change_out = Map::new();
    set_field(&mut change_out, "kind", Value::String(kind.to_string()));
    match kind {
        "customer-create" => {
            let customer = record_of(change, "customer")?;
            let mut fields = customer_fields(customer, status_id_of(resolved));
            set_field(&mut fields, "name", customer.get("name").cloned().unwrap_or(Value::Null));
            set_field(
                &mut fields,
                "currency",
                resolved.get("currencyUpper").cloned().unwrap_or(Value::Null),
            );
            if let Some(tag_ids) = resolved.get("tagIds")
                && !tag_ids.is_null()
            {
                set_field(&mut fields, "tagIds", tag_ids.clone());
            }
            set_field(&mut change_out, "customer", Value::Object(fields));
        }
        "customer-update" => {
            set_field(
                &mut change_out,
                "customerId",
                Value::String(text_of(change, "customerId")?.to_string()),
            );
            let raw_patch = record_of(change, "patch")?;
            let patch = customer_fields(raw_patch, status_id_of(resolved));
            set_field(&mut change_out, "patch", Value::Object(patch));
        }
        "customer-tags" => {
            set_field(
                &mut change_out,
                "customerId",
                Value::String(text_of(change, "customerId")?.to_string()),
            );
            set_field(
                &mut change_out,
                "tagIds",
                resolved.get("tagIds").cloned().unwrap_or(Value::Array(Vec::new())),
            );
        }
        "plan-create" => {
            let plan = record_of(change, "plan")?;
            let mut out = without_amount(plan);
            set_field(&mut out, "amountMinor", number_field(resolved, "amountMinor")?);
            set_field(&mut change_out, "plan", Value::Object(out));
        }
        "plan-update" => {
            set_field(
                &mut change_out,
                "planId",
                resolved.get("planId").cloned().unwrap_or(Value::Null),
            );
            let patch = record_of(change, "patch")?;
            let mut out = without_amount(patch);
            if resolved.get("hasAmount").and_then(Value::as_bool) == Some(true) {
                set_field(&mut out, "amountMinor", number_field(resolved, "patchAmountMinor")?);
            }
            set_field(&mut change_out, "patch", Value::Object(out));
        }
        "plan-end" => {
            set_field(
                &mut change_out,
                "planId",
                Value::String(text_of(change, "planId")?.to_string()),
            );
            set_field(
                &mut change_out,
                "endsOn",
                change.get("endsOn").cloned().unwrap_or(Value::Null),
            );
        }
        "payment-create" => {
            let payment = record_of(change, "payment")?;
            let mut out = without_amount(payment);
            set_field(&mut out, "amountMinor", number_field(resolved, "amountMinor")?);
            set_field(&mut change_out, "payment", Value::Object(out));
        }
        "payment-update" => {
            set_field(
                &mut change_out,
                "paymentId",
                resolved.get("paymentId").cloned().unwrap_or(Value::Null),
            );
            let patch = record_of(change, "patch")?;
            let mut out = without_amount(patch);
            if resolved.get("hasAmount").and_then(Value::as_bool) == Some(true) {
                set_field(&mut out, "amountMinor", number_field(resolved, "patchAmountMinor")?);
            }
            set_field(&mut change_out, "patch", Value::Object(out));
        }
        "payment-paid" => {
            set_field(
                &mut change_out,
                "paymentIds",
                resolved.get("paymentIds").cloned().unwrap_or(Value::Array(Vec::new())),
            );
            set_field(
                &mut change_out,
                "paidAt",
                change.get("paidAt").cloned().unwrap_or(Value::Null),
            );
        }
        "payment-split" => {
            set_field(
                &mut change_out,
                "paymentId",
                resolved.get("paymentId").cloned().unwrap_or(Value::Null),
            );
            let parts = change
                .get("parts")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let amounts = resolved
                .get("partsAmountMinor")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let mut out_parts: Vec<Value> = Vec::new();
            for (part, amount) in parts.iter().zip(amounts.iter()) {
                let part_record = part.as_object().ok_or_else(invalid)?;
                let mut built = Map::new();
                set_field(&mut built, "amountMinor", amount.clone());
                set_field(&mut built, "dueOn", part_record.get("dueOn").cloned().unwrap_or(Value::Null));
                out_parts.push(Value::Object(built));
            }
            set_field(&mut change_out, "parts", Value::Array(out_parts));
        }
        _ => return Err(invalid()),
    }
    let mut result = Map::new();
    set_field(&mut result, "change", Value::Object(change_out));
    set_field(&mut result, "customerId", customer_id_out(resolved));
    Ok(Value::Object(result))
}

fn escape_like(value: &str) -> String {
    let mut out = String::new();
    for character in value.chars() {
        if character == '\\' || character == '%' || character == '_' {
            out.push('\\');
        }
        out.push(character);
    }
    out
}

fn customer_number(query: &str) -> Option<i64> {
    let lowered_all = query.to_lowercase();
    if let Some(rest) = lowered_all.strip_prefix("customer") {
        let after = rest.trim_start();
        return parse_number_tail(after);
    }
    parse_number_tail(query)
}

fn parse_number_tail(text: &str) -> Option<i64> {
    let digits = text.strip_prefix('#').unwrap_or(text);
    if digits.is_empty() || digits.len() > 15 {
        return None;
    }
    if !digits.chars().all(|character| character.is_ascii_digit()) {
        return None;
    }
    let mut value: i64 = 0;
    for character in digits.chars() {
        let digit = character.to_digit(10)? as i64;
        value = value.checked_mul(10)?.checked_add(digit)?;
    }
    Some(value)
}

fn find_where(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    let refuse = if flag(input, "hiddenStatus") && flag(input, "hasStatus") {
        Some("status")
    } else if flag(input, "hiddenTags") && flag(input, "hasTag") {
        Some("tags")
    } else if flag(input, "hiddenDates")
        && matches!(text_opt(input, "payment"), Some("late") | Some("paid-up"))
    {
        Some("dates")
    } else {
        None
    };
    if let Some(part) = refuse {
        out.insert("refusePart".to_string(), Value::String(part.to_string()));
        out.insert("where".to_string(), Value::Array(Vec::new()));
        out.insert("parameters".to_string(), Value::Array(Vec::new()));
        out.insert("badCursor".to_string(), Value::Bool(false));
        return Ok(Value::Object(out));
    }
    let mut parameters: Vec<Value> = Vec::new();
    let mut where_parts: Vec<String> = Vec::new();
    let mut next_param = 2usize;
    let push_param = |parameters: &mut Vec<Value>, value: Value, next_param: &mut usize| -> String {
        parameters.push(value);
        let placeholder = format!("?{next_param}");
        *next_param += 1;
        placeholder
    };
    if let Some(query) = text_opt(input, "query")
        && !query.trim().is_empty() {
            let mut matches: Vec<String> = Vec::new();
            let visible = input
                .get("visibleFields")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if !visible.is_empty() {
                let visible_json = serde_json::to_string(&Value::Array(visible)).map_err(|_| invalid())?;
                let normalized = text_opt(input, "normalizedQuery").unwrap_or("");
                let pattern = format!("%{}%", escape_like(normalized));
                let visible_param = push_param(&mut parameters, Value::String(visible_json), &mut next_param);
                let pattern_param = push_param(&mut parameters, Value::String(pattern), &mut next_param);
                matches.push(format!(
                    "EXISTS (SELECT 1 FROM json_each(c.search_text) AS j\n          WHERE j.key IN (SELECT value FROM json_each({visible_param}))\n          AND j.value LIKE {pattern_param} ESCAPE '\\')"
                ));
            }
            if let Some(number) = customer_number(query) {
                let number_param = push_param(&mut parameters, Value::from(number), &mut next_param);
                matches.push(format!("c.number = {number_param}"));
            }
            if matches.is_empty() {
                where_parts.push("0".to_string());
            } else {
                where_parts.push(format!("({})", matches.join(" OR ")));
            }
        }
    if let Some(status_id) = text_opt(input, "statusId") {
        let status_param = push_param(&mut parameters, Value::String(status_id.to_string()), &mut next_param);
        where_parts.push(format!("c.status_id = {status_param}"));
    }
    if let Some(tag_id) = text_opt(input, "tagId") {
        let tag_param = push_param(&mut parameters, Value::String(tag_id.to_string()), &mut next_param);
        where_parts.push(format!(
            "EXISTS (SELECT 1 FROM crm_customer_tags AS ct WHERE ct.customer_id = c.customer_id AND ct.tag_id = {tag_param})"
        ));
    }
    match text_opt(input, "payment") {
        Some("late") => where_parts.push(
            "EXISTS (SELECT 1 FROM crm_payments AS p WHERE p.customer_id = c.customer_id AND p.paid_at IS NULL AND p.due_on < ?1)"
                .to_string(),
        ),
        Some("paid-up") => where_parts.push(
            "NOT EXISTS (SELECT 1 FROM crm_payments AS p WHERE p.customer_id = c.customer_id AND p.paid_at IS NULL AND p.due_on < ?1)"
                .to_string(),
        ),
        Some("open") => where_parts.push(
            "EXISTS (SELECT 1 FROM crm_payments AS p WHERE p.customer_id = c.customer_id AND p.paid_at IS NULL)"
                .to_string(),
        ),
        _ => {}
    }
    let mut bad_cursor = false;
    if let Some(cursor_text) = text_opt(input, "cursor") {
        match cursor_text.parse::<i64>() {
            Ok(after) if after >= 0 => {
                let cursor_param = push_param(&mut parameters, Value::from(after), &mut next_param);
                where_parts.push(format!("c.number > {cursor_param}"));
            }
            _ => bad_cursor = true,
        }
    }
    out.insert("refusePart".to_string(), Value::Null);
    out.insert(
        "where".to_string(),
        Value::Array(where_parts.into_iter().map(Value::String).collect()),
    );
    out.insert("parameters".to_string(), Value::Array(parameters));
    out.insert("badCursor".to_string(), Value::Bool(bad_cursor));
    Ok(Value::Object(out))
}

fn customer_text(input: &Map<String, Value>) -> Result<Value, String> {
    let values = input
        .get("values")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let hidden_fields: Vec<String> = input
        .get("hiddenFields")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(str::to_string).collect())
        .unwrap_or_default();
    let marker = text_opt(input, "hiddenMarker").unwrap_or("");
    let mut out = Map::new();
    for field in TEXT_FIELDS {
        if field == "name" {
            continue;
        }
        if hidden_fields.iter().any(|hidden| hidden == field) {
            out.insert(field.to_string(), Value::String(marker.to_string()));
        } else if let Some(value) = values.get(field) {
            out.insert(field.to_string(), value.clone());
        }
    }
    Ok(Value::Object(out))
}

fn customer_plans(input: &Map<String, Value>) -> Result<Value, String> {
    let plans = input
        .get("plans")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let amounts = input
        .get("amounts")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let show_amounts = flag(input, "amountsVisible");
    let show_dates = flag(input, "datesVisible");
    let mut out: Vec<Value> = Vec::new();
    for (index, plan) in plans.iter().enumerate() {
        let Some(record) = plan.as_object() else {
            return Err(invalid());
        };
        let mut entry = Map::new();
        for key in ["id", "name", "every", "source"] {
            entry.insert(key.to_string(), record.get(key).cloned().unwrap_or(Value::Null));
        }
        let amount = if show_amounts {
            amounts.get(index).cloned().unwrap_or(Value::Null)
        } else {
            Value::Null
        };
        entry.insert("amount".to_string(), amount);
        entry.insert(
            "startsOn".to_string(),
            if show_dates {
                record.get("startsOn").cloned().unwrap_or(Value::Null)
            } else {
                Value::Null
            },
        );
        entry.insert(
            "endsOn".to_string(),
            if show_dates {
                record.get("endsOn").cloned().unwrap_or(Value::Null)
            } else {
                Value::Null
            },
        );
        out.push(Value::Object(entry));
    }
    Ok(Value::Array(out))
}

fn payments_where(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = Map::new();
    let state = text_opt(input, "state").unwrap_or("");
    let dates_visible = flag(input, "datesVisible");
    if state == "late" && !dates_visible {
        out.insert("refuseDates".to_string(), Value::Bool(true));
        out.insert("where".to_string(), Value::Array(Vec::new()));
        out.insert("parameters".to_string(), Value::Array(Vec::new()));
        out.insert("badCursor".to_string(), Value::Bool(false));
        return Ok(Value::Object(out));
    }
    let mut where_parts: Vec<String> = vec!["p.paid_at IS NULL".to_string()];
    let mut parameters: Vec<Value> = Vec::new();
    if state == "late" {
        where_parts.push("p.due_on < ?".to_string());
        parameters.push(Value::String(text_opt(input, "today").unwrap_or("").to_string()));
    }
    if let Some(customer_id) = text_opt(input, "customerId") {
        where_parts.push("p.customer_id = ?".to_string());
        parameters.push(Value::String(customer_id.to_string()));
    }
    let mut bad_cursor = false;
    if flag(input, "cursorBad") {
        bad_cursor = true;
    } else if dates_visible {
        if let Some(due_on) = text_opt(input, "cursorDueOn") {
            where_parts.push("(p.due_on, p.number) > (?, ?)".to_string());
            parameters.push(Value::String(due_on.to_string()));
            parameters.push(Value::from(input.get("cursorNumber").and_then(Value::as_i64).unwrap_or(0)));
        }
    } else if let Some(number) = input.get("cursorNumber").and_then(Value::as_i64) {
        where_parts.push("p.number > ?".to_string());
        parameters.push(Value::from(number));
    }
    out.insert("refuseDates".to_string(), Value::Bool(false));
    out.insert(
        "where".to_string(),
        Value::Array(where_parts.into_iter().map(Value::String).collect()),
    );
    out.insert("parameters".to_string(), Value::Array(parameters));
    out.insert("badCursor".to_string(), Value::Bool(bad_cursor));
    Ok(Value::Object(out))
}

fn compact_record(record: &Map<String, Value>) -> Map<String, Value> {
    let mut out = Map::new();
    for (key, value) in record {
        let skip = value.is_null()
            || matches!(value, Value::String(text) if text.is_empty())
            || matches!(value, Value::Array(items) if items.is_empty());
        if !skip {
            out.insert(key.clone(), value.clone());
        }
    }
    out
}

fn customer_view(input: &Map<String, Value>) -> Result<Value, String> {
    let mut out = compact_record(
        input
            .get("summary")
            .and_then(Value::as_object)
            .ok_or_else(invalid)?,
    );
    if let Some(text) = input.get("text").and_then(Value::as_object) {
        for (key, value) in compact_record(text) {
            out.insert(key, value);
        }
    }
    for key in [
        "owner",
        "method",
        "currency",
        "paid",
        "lastPaidAt",
        "plans",
        "openPayments",
        "recentPaid",
        "activity",
        "hiddenFields",
    ] {
        out.insert(key.to_string(), input.get(key).cloned().unwrap_or(Value::Null));
    }
    if let Some(Value::Array(plans)) = out.get_mut("plans") {
        for plan in plans {
            if let Value::Object(record) = plan {
                *record = compact_record(record);
            }
        }
    }
    Ok(Value::Object(compact_record(&out)))
}

fn summary_record(input: &Map<String, Value>) -> Result<Value, String> {
    let mut raw = Map::new();
    raw.insert("id".to_string(), input.get("id").cloned().unwrap_or(Value::Null));
    raw.insert("number".to_string(), input.get("number").cloned().unwrap_or(Value::Null));
    raw.insert("name".to_string(), input.get("name").cloned().unwrap_or(Value::Null));
    raw.insert(
        "status".to_string(),
        if flag(input, "statusVisible") {
            input.get("statusName").cloned().unwrap_or(Value::Null)
        } else {
            Value::Null
        },
    );
    raw.insert(
        "tags".to_string(),
        if flag(input, "tagsVisible") {
            input.get("tagLabels").cloned().unwrap_or(Value::Null)
        } else {
            Value::Null
        },
    );
    raw.insert("open".to_string(), input.get("openFormatted").cloned().unwrap_or(Value::Null));
    raw.insert("late".to_string(), input.get("lateFormatted").cloned().unwrap_or(Value::Null));
    raw.insert(
        "nextDueOn".to_string(),
        if flag(input, "datesVisible") {
            input.get("nextDueOn").cloned().unwrap_or(Value::Null)
        } else {
            Value::Null
        },
    );
    Ok(Value::Object(compact_record(&raw)))
}

fn payment_view(input: &Map<String, Value>) -> Result<Value, String> {
    let mut raw = Map::new();
    raw.insert("id".to_string(), input.get("id").cloned().unwrap_or(Value::Null));
    raw.insert("number".to_string(), input.get("number").cloned().unwrap_or(Value::Null));
    let mut customer = Map::new();
    customer.insert("id".to_string(), input.get("customerId").cloned().unwrap_or(Value::Null));
    customer.insert("name".to_string(), input.get("customerName").cloned().unwrap_or(Value::Null));
    raw.insert("customer".to_string(), Value::Object(customer));
    raw.insert("label".to_string(), input.get("label").cloned().unwrap_or(Value::Null));
    raw.insert("amount".to_string(), input.get("amount").cloned().unwrap_or(Value::Null));
    raw.insert("dueOn".to_string(), input.get("dueOn").cloned().unwrap_or(Value::Null));
    raw.insert("paidAt".to_string(), input.get("paidAt").cloned().unwrap_or(Value::Null));
    raw.insert("planId".to_string(), input.get("planId").cloned().unwrap_or(Value::Null));
    raw.insert("method".to_string(), input.get("method").cloned().unwrap_or(Value::Null));
    raw.insert("source".to_string(), input.get("source").cloned().unwrap_or(Value::Null));
    Ok(Value::Object(compact_record(&raw)))
}

fn customer_name(input: &Map<String, Value>) -> Result<Value, String> {
    if flag(input, "hidden") {
        let number = input.get("number").and_then(Value::as_i64).unwrap_or(0);
        return Ok(Value::String(format!("Customer {number}")));
    }
    Ok(Value::String(text_opt(input, "name").unwrap_or("").to_string()))
}

fn status_name(input: &Map<String, Value>) -> Result<Value, String> {
    let status_id = text_opt(input, "statusId").unwrap_or("");
    let statuses = input
        .get("statuses")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for status in &statuses {
        if let Some(record) = status.as_object()
            && record.get("id").and_then(Value::as_str) == Some(status_id)
                && let Some(label) = record.get("label").and_then(Value::as_str) {
                    return Ok(Value::String(label.to_string()));
                }
    }
    Ok(Value::String(status_id.to_string()))
}

fn resolve_by_label(input: &Map<String, Value>) -> Result<Value, String> {
    let value = text_opt(input, "value").unwrap_or("");
    let lower = text_opt(input, "lower").unwrap_or("");
    let check_id_lower = flag(input, "checkIdLower");
    let items = input
        .get("items")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for item in &items {
        let Some(record) = item.as_object() else {
            continue;
        };
        let id = record.get("id").and_then(Value::as_str).unwrap_or("");
        let label = record.get("label").and_then(Value::as_str).unwrap_or("");
        if id == value || label.to_lowercase() == lower || (check_id_lower && id == lower) {
            return Ok(Value::String(id.to_string()));
        }
    }
    Ok(Value::Null)
}

fn tag_labels(input: &Map<String, Value>) -> Result<Value, String> {
    let tag_ids = input
        .get("tagIds")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let tags = input
        .get("tags")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut out: Vec<Value> = Vec::new();
    for tag_id in &tag_ids {
        let Some(wanted) = tag_id.as_str() else {
            return Err(invalid());
        };
        for tag in &tags {
            if let Some(record) = tag.as_object()
                && record.get("id").and_then(Value::as_str) == Some(wanted) {
                    if let Some(label) = record.get("label").and_then(Value::as_str) {
                        out.push(Value::String(label.to_string()));
                    }
                    break;
                }
        }
    }
    Ok(Value::Array(out))
}

fn allow_decision(input: &Map<String, Value>) -> Result<Value, String> {
    Ok(Value::Bool(flag(input, "hasAccess")))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "crmResolveByLabelAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(resolve_by_label(input)?)
        }
        "crmTagLabelsAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(tag_labels(input)?)
        }
"crmAllowAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(allow_decision(input)?)
        }
        "crmNameAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(customer_name(input)?)
        }
        "crmStatusNameAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(status_name(input)?)
        }
        "crmSummaryAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(summary_record(input)?)
        }
        "crmPaymentViewAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(payment_view(input)?)
        }
        "crmCustomerViewAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(customer_view(input)?)
        }
        "crmPaymentsWhereAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(payments_where(input)?)
        }
        "crmCustomerTextAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(customer_text(input)?)
        }
        "crmCustomerPlansAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(customer_plans(input)?)
        }
        "crmFindWhereAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            value_result(find_where(input)?)
        }
        "crmProposedChangeAll" => {
            let input = request
                .get("input")
                .and_then(Value::as_object)
                .ok_or_else(invalid)?;
            let change = record_of(input, "change")?;
            let resolved = record_of(input, "resolved")?;
            value_result(proposed_change(change, resolved)?)
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_crm_proposed_change_v1(request: *const c_char) -> *mut c_char {
    if request.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|_| "invalidRequest".to_string())?;
        let value: Value =
            serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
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
    std::ffi::CString::new(answer)
        .map(std::ffi::CString::into_raw)
        .unwrap_or_else(|_| std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::run;
    use serde_json::json;

    #[test]
    fn rejects_unknown_op() {
        assert!(run(json!({ "op": "__unknown__" })).is_err());
    }
}
