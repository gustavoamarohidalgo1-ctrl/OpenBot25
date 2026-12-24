use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}


fn st_text(record: &Map<String, Value>, key: &str) -> String {
    record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn st_opt_text(record: &Map<String, Value>, key: &str) -> Option<String> {
    record.get(key).and_then(Value::as_str).map(|text| text.to_string())
}

fn st_number(record: &Map<String, Value>, key: &str, fallback: f64) -> f64 {
    record.get(key).and_then(Value::as_f64).unwrap_or(fallback)
}

fn st_js_round(value: f64) -> f64 {
    (value + 0.5).floor()
}

fn st_minor(amount: f64, currency: &str, limit: f64, hundredths_only: &[String]) -> f64 {
    let value = if hundredths_only.iter().any(|known| known == currency) {
        st_js_round(amount / 100.0)
    } else {
        amount
    };
    st_js_round(value).clamp(0.0, limit)
}

fn st_every(interval: &str, count: f64) -> Option<&'static str> {
    let months = if interval == "year" {
        count * 12.0
    } else if interval == "month" {
        count
    } else {
        0.0
    };
    match months as i64 {
        1 if months == 1.0 => Some("month"),
        3 if months == 3.0 => Some("quarter"),
        12 if months == 12.0 => Some("year"),
        _ => None,
    }
}

fn st_source_customer(customer: &Map<String, Value>, currency: Option<&str>, fallback: &str) -> Value {
    let currency_value = match customer.get("currency").and_then(Value::as_str) {
        Some(text) => text.to_uppercase(),
        None => currency.map(|text| text.to_string()).unwrap_or_else(|| fallback.to_string()),
    };
    serde_json::json!({
        "ref": format!("stripe:{}", st_text(customer, "id")),
        "externalId": st_text(customer, "id"),
        "name": st_opt_text(customer, "name").unwrap_or_default(),
        "email": st_opt_text(customer, "email").unwrap_or_default(),
        "phone": st_opt_text(customer, "phone").unwrap_or_default(),
        "currency": currency_value,
    })
}

fn st_string_list(request: &Value, key: &str) -> Vec<String> {
    request
        .get(key)
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(|item| item.as_str().map(|text| text.to_string())).collect())
        .unwrap_or_default()
}


fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {

        "stripePlan" => {
            let subscription = request
                .get("subscription")
                .and_then(Value::as_object)
                .cloned()
                .ok_or_else(|| "invalidRequest".to_string())?;
            let customer = request
                .get("customer")
                .and_then(Value::as_object)
                .cloned()
                .ok_or_else(|| "invalidRequest".to_string())?;
            let currency = field_str(&request, "currency").unwrap_or("").to_string();
            let fallback = field_str(&request, "fallbackCurrency").unwrap_or("").to_string();
            let limit = request.get("amountMinorLimit").and_then(Value::as_f64).unwrap_or(0.0);
            let hundredths = st_string_list(&request, "hundredthsOnly");
            let names = st_string_list(&request, "names");
            let items: Vec<Value> = subscription
                .get("items")
                .and_then(|items| items.get("data"))
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let mut amount = 0.0f64;
            for item_value in &items {
                let Some(item) = item_value.as_object() else {
                    continue;
                };
                let Some(price) = item.get("price").and_then(Value::as_object) else {
                    continue;
                };
                let metered = price
                    .get("recurring")
                    .and_then(Value::as_object)
                    .and_then(|recurring| recurring.get("usage_type"))
                    .and_then(Value::as_str)
                    == Some("metered");
                if !metered {
                    amount += st_number(price, "unit_amount", 0.0) * st_number(item, "quantity", 1.0);
                }
            }
            let first_recurring: Option<Map<String, Value>> = items
                .first()
                .and_then(Value::as_object)
                .and_then(|item| item.get("price"))
                .and_then(Value::as_object)
                .and_then(|price| price.get("recurring"))
                .and_then(Value::as_object)
                .cloned();
            let every_value: Value = match &first_recurring {
                Some(recurring) => st_every(&st_text(recurring, "interval"), st_number(recurring, "interval_count", 0.0))
                    .map_or(Value::Null, |text| Value::String(text.to_string())),
                None => Value::Null,
            };
            let joined = names.join(" + ");
            let display_name = if joined.is_empty() {
                st_text(&subscription, "id")
            } else {
                joined
            };
            let rendered = serde_json::json!({
                "ref": format!("stripe:{}", st_text(&subscription, "id")),
                "customer": st_source_customer(&customer, Some(&currency), &fallback),
                "name": display_name,
                "amountMinor": st_minor(amount, &currency, limit, &hundredths),
                "currency": currency,
                "every": every_value,
                "startsOn": field_str(&request, "startsOn").unwrap_or(""),
                "endsOn": request.get("endsOn").cloned().unwrap_or(Value::Null),
            });
            string_result(rendered.to_string())
        }
        "stripeKeyMode" => {
            let key = field_str(&request, "key").ok_or_else(|| "invalidRequest".to_string())?;
            let mode = if key.starts_with("sk_") {
                "secret"
            } else {
                let rest = key
                    .strip_prefix("rk_live_")
                    .map(|rest| ("live", rest))
                    .or_else(|| key.strip_prefix("rk_test_").map(|rest| ("test", rest)));
                match rest {
                    Some((mode, suffix))
                        if !suffix.is_empty() && suffix.chars().all(|ch| ch.is_ascii_alphanumeric()) =>
                    {
                        mode
                    }
                    _ => "invalid",
                }
            };
            return string_result(mode.to_string());
        }
        "stripeCustomer" => {
            let customer = request
                .get("customer")
                .and_then(Value::as_object)
                .cloned()
                .ok_or_else(|| "invalidRequest".to_string())?;
            let currency = request.get("currency").and_then(Value::as_str);
            let fallback = field_str(&request, "fallbackCurrency").unwrap_or("");
            let rendered = st_source_customer(&customer, currency, fallback);
            let mut result = Map::new();
            result.insert("value".to_string(), rendered);
            return Ok(Value::Object(result));
        }
        "stripePayment" => {
            let invoice = request
                .get("invoice")
                .and_then(Value::as_object)
                .cloned()
                .ok_or_else(|| "invalidRequest".to_string())?;
            let customer = request
                .get("customer")
                .and_then(Value::as_object)
                .cloned()
                .ok_or_else(|| "invalidRequest".to_string())?;
            let fallback = field_str(&request, "fallbackCurrency").unwrap_or("").to_string();
            let limit = request.get("amountMinorLimit").and_then(Value::as_f64).unwrap_or(0.0);
            let hundredths = st_string_list(&request, "hundredthsOnly");
            let status = st_text(&invoice, "status");
            if status != "open" && status != "paid" && status != "uncollectible" && status != "void" {
                return string_result("null".to_string());
            }
            let amount_due = st_number(&invoice, "amount_due", 0.0);
            let amount_paid = st_number(&invoice, "amount_paid", 0.0);
            if amount_due == 0.0 && amount_paid == 0.0 {
                return string_result("null".to_string());
            }
            let currency = st_text(&invoice, "currency").to_uppercase();
            let paid = status == "paid";
            let subscription_id: Option<String> = invoice
                .get("parent")
                .and_then(Value::as_object)
                .and_then(|parent| parent.get("subscription_details"))
                .and_then(Value::as_object)
                .and_then(|details| details.get("subscription"))
                .and_then(|subscription| match subscription {
                    Value::String(text) => Some(text.clone()),
                    other => other.as_object().and_then(|record| record.get("id")).and_then(Value::as_str).map(|text| text.to_string()),
                });
            let label = match invoice.get("number").and_then(Value::as_str) {
                Some(text) if !text.is_empty() => text.to_string(),
                _ => st_text(&invoice, "id"),
            };
            let rendered = serde_json::json!({
                "ref": format!("stripe:{}", st_text(&invoice, "id")),
                "customer": st_source_customer(&customer, Some(&currency), &fallback),
                "planRef": subscription_id.map(|id| format!("stripe:{id}")),
                "label": label,
                "amountMinor": st_minor(if paid { amount_paid } else { amount_due }, &currency, limit, &hundredths),
                "currency": currency,
                "dueOn": field_str(&request, "dueOn").unwrap_or(""),
                "paidAt": request.get("paidAt").cloned().unwrap_or(Value::Null),
                "removed": status == "void",
            });
            string_result(rendered.to_string())
        }

        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_crm_stripe_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_crm_stripe_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
