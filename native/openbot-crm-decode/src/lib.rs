use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

const METHODS: [&str; 5] = ["stripe", "transfer", "crypto", "paypal", "cash"];
const EVERY: [&str; 4] = ["month", "quarter", "year", "once"];
const SOURCE_KINDS: [&str; 1] = ["stripe"];
const ACTOR_KINDS: [&str; 3] = ["person", "agent", "source"];
const SOURCE_STATES: [&str; 3] = ["syncing", "ok", "error"];
const SOURCE_ERRORS: [&str; 5] = ["invalid-key", "permission", "rate-limited", "network", "stripe"];
const TONES: [&str; 6] = ["info-light", "secondary", "outline", "warning-light", "success-light", "primary-light"];

fn row_of(request: &Value) -> Result<Map<String, Value>, String> {
    request.get("row").and_then(Value::as_object).cloned().ok_or_else(invalid)
}

fn req_str(row: &Map<String, Value>, key: &str) -> Result<String, String> {
    match row.get(key) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn req_num(row: &Map<String, Value>, key: &str) -> Result<Value, String> {
    match row.get(key) {
        Some(value @ Value::Number(_)) => Ok(value.clone()),
        _ => Err(invalid()),
    }
}

fn opt_str(row: &Map<String, Value>, key: &str) -> Result<Value, String> {
    match row.get(key) {
        Some(Value::Null) => Ok(Value::Null),
        Some(Value::String(text)) => Ok(Value::String(text.clone())),
        _ => Err(invalid()),
    }
}

fn checked(row: &Map<String, Value>, key: &str, allowed: &[&str]) -> Result<String, String> {
    match row.get(key) {
        Some(Value::String(text)) if allowed.contains(&text.as_str()) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn checked_or_null(row: &Map<String, Value>, key: &str, allowed: &[&str]) -> Result<Value, String> {
    match row.get(key) {
        Some(Value::Null) => Ok(Value::Null),
        _ => Ok(Value::String(checked(row, key, allowed)?)),
    }
}

fn source_kind(row: &Map<String, Value>) -> Result<Value, String> {
    match row.get("source_kind") {
        None | Some(Value::Null) => Ok(Value::Null),
        _ => Ok(Value::String(checked(row, "source_kind", &SOURCE_KINDS)?)),
    }
}

fn decode_details(text: &str) -> Map<String, Value> {
    let mut details = Map::new();
    let Ok(value) = serde_json::from_str::<Value>(text) else {
        return details;
    };
    let Some(record) = value.as_object() else {
        return details;
    };
    for (key, item) in record {
        if matches!(item, Value::Null | Value::String(_) | Value::Number(_)) {
            details.insert(key.clone(), item.clone());
        }
    }
    details
}

fn skip_count(details: &Map<String, Value>, key: &str) -> Value {
    match details.get(key) {
        Some(Value::Number(number)) => {
            if let Some(int) = number.as_i64() {
                Value::from(if int >= 0 { int } else { 0 })
            } else if let Some(float) = number.as_f64() {
                if float >= 0.0 && float.fract() == 0.0 {
                    Value::from(float as i64)
                } else {
                    Value::from(0)
                }
            } else {
                Value::from(0)
            }
        }
        _ => Value::from(0),
    }
}

fn customer_record(row: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let mut out = Map::new();
    out.insert("name".to_string(), Value::String(req_str(row, "name")?));
    out.insert("contactName".to_string(), Value::String(req_str(row, "contact_name")?));
    out.insert("contactEmail".to_string(), Value::String(req_str(row, "contact_email")?));
    out.insert("phone".to_string(), Value::String(req_str(row, "phone")?));
    out.insert("billingEmail".to_string(), Value::String(req_str(row, "billing_email")?));
    out.insert("domain".to_string(), Value::String(req_str(row, "domain")?));
    out.insert("taxId".to_string(), Value::String(req_str(row, "tax_id")?));
    out.insert("address".to_string(), Value::String(req_str(row, "address")?));
    out.insert("stripeCustomerId".to_string(), Value::String(req_str(row, "stripe_customer_id")?));
    out.insert("notes".to_string(), Value::String(req_str(row, "notes")?));
    out.insert("id".to_string(), Value::String(req_str(row, "customer_id")?));
    out.insert("number".to_string(), req_num(row, "number")?);
    out.insert("statusId".to_string(), Value::String(req_str(row, "status_id")?));
    out.insert("ownerAgentId".to_string(), opt_str(row, "owner_agent_id")?);
    out.insert("method".to_string(), checked_or_null(row, "method", &METHODS)?);
    out.insert("currency".to_string(), Value::String(req_str(row, "currency")?));
    out.insert("createdAt".to_string(), Value::String(req_str(row, "created_at")?));
    out.insert("updatedAt".to_string(), Value::String(req_str(row, "updated_at")?));
    out.insert("revision".to_string(), req_num(row, "revision")?);
    out.insert("sourceId".to_string(), opt_str(row, "source_id")?);
    out.insert("sourceRef".to_string(), opt_str(row, "source_ref")?);
    Ok(out)
}

fn plan(row: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let mut out = Map::new();
    out.insert("id".to_string(), Value::String(req_str(row, "plan_id")?));
    out.insert("customerId".to_string(), Value::String(req_str(row, "customer_id")?));
    out.insert("name".to_string(), Value::String(req_str(row, "name")?));
    out.insert("amountMinor".to_string(), req_num(row, "amount_minor")?);
    out.insert("every".to_string(), Value::String(checked(row, "every", &EVERY)?));
    out.insert("startsOn".to_string(), Value::String(req_str(row, "starts_on")?));
    out.insert("endsOn".to_string(), opt_str(row, "ends_on")?);
    out.insert("source".to_string(), source_kind(row)?);
    Ok(out)
}

fn payment(row: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let mut out = Map::new();
    out.insert("id".to_string(), Value::String(req_str(row, "payment_id")?));
    out.insert("number".to_string(), req_num(row, "number")?);
    out.insert("customerId".to_string(), Value::String(req_str(row, "customer_id")?));
    out.insert("planId".to_string(), opt_str(row, "plan_id")?);
    out.insert("label".to_string(), Value::String(req_str(row, "label")?));
    out.insert("amountMinor".to_string(), req_num(row, "amount_minor")?);
    out.insert("currency".to_string(), Value::String(req_str(row, "currency")?));
    out.insert("dueOn".to_string(), Value::String(req_str(row, "due_on")?));
    out.insert("paidAt".to_string(), opt_str(row, "paid_at")?);
    out.insert("method".to_string(), checked_or_null(row, "method", &METHODS)?);
    out.insert("source".to_string(), source_kind(row)?);
    out.insert("customerNumber".to_string(), req_num(row, "customer_number")?);
    out.insert("customerName".to_string(), Value::String(req_str(row, "customer_name")?));
    Ok(out)
}

fn public_payment(request: &Value) -> Result<Value, String> {
    let record = request.get("row").and_then(Value::as_object).cloned().ok_or_else(invalid)?;
    let mut out = Map::new();
    for key in ["id", "number", "customerId", "planId", "label", "amountMinor", "currency", "dueOn", "paidAt", "method", "source"] {
        out.insert(key.to_string(), record.get(key).cloned().unwrap_or(Value::Null));
    }
    Ok(Value::Object(out))
}

fn activity(row: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let mut out = Map::new();
    out.insert("id".to_string(), Value::String(req_str(row, "activity_id")?));
    out.insert("customerId".to_string(), Value::String(req_str(row, "customer_id")?));
    let mut actor = Map::new();
    actor.insert("kind".to_string(), Value::String(checked(row, "actor_kind", &ACTOR_KINDS)?));
    actor.insert("id".to_string(), opt_str(row, "actor_id")?);
    actor.insert("name".to_string(), opt_str(row, "actor_name")?);
    out.insert("actor".to_string(), Value::Object(actor));
    out.insert("kind".to_string(), Value::String(req_str(row, "kind")?));
    out.insert("details".to_string(), Value::Object(decode_details(&req_str(row, "details_json")?)));
    out.insert("proposedBy".to_string(), opt_str(row, "proposed_by")?);
    out.insert("createdAt".to_string(), Value::String(req_str(row, "created_at")?));
    Ok(out)
}

fn source(row: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let skipped = decode_details(&req_str(row, "skipped_json")?);
    let mut out = Map::new();
    out.insert("id".to_string(), Value::String(req_str(row, "source_id")?));
    out.insert("kind".to_string(), Value::String(checked(row, "kind", &SOURCE_KINDS)?));
    let test_mode = req_num(row, "test_mode")?;
    out.insert("testMode".to_string(), Value::Bool(test_mode.as_i64() == Some(1) || test_mode.as_f64() == Some(1.0)));
    out.insert("accountLabel".to_string(), Value::String(req_str(row, "account_label")?));
    out.insert("keyHint".to_string(), Value::String(req_str(row, "key_hint")?));
    out.insert("state".to_string(), Value::String(checked(row, "state", &SOURCE_STATES)?));
    out.insert("errorCode".to_string(), checked_or_null(row, "error_code", &SOURCE_ERRORS)?);
    out.insert("syncedAt".to_string(), opt_str(row, "synced_at")?);
    out.insert("connectedAt".to_string(), Value::String(req_str(row, "connected_at")?));
    let mut skipped_out = Map::new();
    skipped_out.insert("currency".to_string(), skip_count(&skipped, "currency"));
    skipped_out.insert("interval".to_string(), skip_count(&skipped, "interval"));
    skipped_out.insert("limit".to_string(), skip_count(&skipped, "limit"));
    out.insert("skipped".to_string(), Value::Object(skipped_out));
    Ok(out)
}

fn status(row: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let mut out = Map::new();
    out.insert("id".to_string(), Value::String(req_str(row, "status_id")?));
    out.insert("label".to_string(), opt_str(row, "label")?);
    out.insert("tone".to_string(), Value::String(checked(row, "tone", &TONES)?));
    out.insert("position".to_string(), req_num(row, "position")?);
    Ok(out)
}

fn tag(row: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let mut out = Map::new();
    out.insert("id".to_string(), Value::String(req_str(row, "tag_id")?));
    out.insert("label".to_string(), Value::String(req_str(row, "label")?));
    Ok(out)
}

fn json_array(row: &Map<String, Value>, key: &str) -> Result<Vec<Value>, String> {
    let text = req_str(row, key)?;
    let value: Value = serde_json::from_str(&text).map_err(|_| invalid())?;
    match value {
        Value::Array(items) => Ok(items),
        _ => Err(invalid()),
    }
}

fn customer(row: &Map<String, Value>) -> Result<Map<String, Value>, String> {
    let mut out = customer_record(row)?;
    let tag_ids: Vec<Value> = json_array(row, "tag_ids")?
        .into_iter()
        .filter(|item| matches!(item, Value::String(_)))
        .collect();
    out.insert("tagIds".to_string(), Value::Array(tag_ids));
    let mut plans = Vec::new();
    for item in json_array(row, "plans")? {
        let record = item.as_object().ok_or_else(invalid)?;
        plans.push(Value::Object(plan(record)?));
    }
    out.insert("plans".to_string(), Value::Array(plans));
    out.insert("paidMinor".to_string(), req_num(row, "paid_minor")?);
    out.insert("openMinor".to_string(), req_num(row, "open_minor")?);
    out.insert("lateMinor".to_string(), req_num(row, "late_minor")?);
    out.insert("nextDueOn".to_string(), opt_str(row, "next_due_on")?);
    out.insert("lastPaidAt".to_string(), Value::Null);
    let last_paid = opt_str(row, "last_paid_at")?;
    out.insert("lastPaidAt".to_string(), last_paid);
    out.insert("source".to_string(), source_kind(row)?);
    Ok(out)
}

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "decodeCustomerRecord" => string_result(Value::Object(customer_record(&row_of(&request)?)?).to_string()),
        "decodePlan" => string_result(Value::Object(plan(&row_of(&request)?)?).to_string()),
        "decodePayment" => string_result(Value::Object(payment(&row_of(&request)?)?).to_string()),
        "publicPayment" => string_result(public_payment(&request)?.to_string()),
        "decodeActivity" => string_result(Value::Object(activity(&row_of(&request)?)?).to_string()),
        "decodeSource" => string_result(Value::Object(source(&row_of(&request)?)?).to_string()),
        "decodeStatus" => string_result(Value::Object(status(&row_of(&request)?)?).to_string()),
        "decodeTag" => string_result(Value::Object(tag(&row_of(&request)?)?).to_string()),
        "decodeCustomer" => string_result(Value::Object(customer(&row_of(&request)?)?).to_string()),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_crm_decode_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_crm_decode_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return 3;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let request_text = unsafe { CStr::from_ptr(request) }.to_string_lossy();
        match serde_json::from_str::<Value>(request_text.trim_end_matches('\n')) {
            Ok(value) => match run(value) {
                Ok(result) => Ok(serde_json::json!({ "ok": true, "result": result }).to_string()),
                Err(code) => Ok(serde_json::json!({ "ok": false, "code": code }).to_string()),
            },
            Err(_) => Ok(serde_json::json!({ "ok": false, "code": invalid() }).to_string()),
        }
    });
    let text = match caught {
        Ok(Ok(text)) => text,
        Ok(Err(code)) => serde_json::json!({ "ok": false, "code": code }).to_string(),
        Err(_) => serde_json::json!({ "ok": false, "code": "internal" }).to_string(),
    };
    let bytes = text.as_bytes();
    if bytes.len() + 1 > out_len {
        return 2;
    }
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), out as *mut u8, bytes.len());
        out.add(bytes.len()).write(0);
    }
    0
}
