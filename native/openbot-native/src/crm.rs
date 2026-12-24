use serde_json::{Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

fn activity_projection(input: &Value) -> Option<Value> {
    let kind = input.get("kind")?.as_str()?;
    let field = match input.get("field")? {
        Value::Null => "",
        value => value.as_str()?,
    };
    let hidden = input.get("hidden")?.as_array()?;
    let text_fields = input.get("textFields")?.as_array()?;
    if !hidden.iter().chain(text_fields).all(Value::is_string) {
        return None;
    }
    let private = |part: &str| hidden.iter().any(|entry| entry == part);
    let hidden_kind = match kind {
        "status-changed" => private("status"),
        "tags-changed" => private("tags"),
        _ => kind.starts_with("plan-") && private("plans"),
    };
    let hidden_field = match field {
        "ownerAgentId" => private("owner"),
        "method" => private("method"),
        "amountMinor" => private("amounts"),
        "dueOn" | "paidAt" => private("dates"),
        _ => false,
    };
    let skip = hidden_kind || hidden_field;
    let mut drop_keys = Vec::new();
    if private("amounts") {
        drop_keys.extend(["amountMinor", "amount"]);
    }
    if private("dates") {
        drop_keys.extend(["dueOn", "paidAt", "startsOn", "endsOn"]);
    }
    if private("plans") {
        drop_keys.extend(["plan", "label"]);
    }
    if kind == "customer-linked" && private("stripeCustomerId") {
        drop_keys.push("id");
    }
    let amount_keys: &[&str] = if skip || private("amounts") {
        &[]
    } else if field == "amountMinor" {
        &["amountMinor", "from", "to"]
    } else {
        &["amountMinor"]
    };
    Some(json!({
        "skip": skip,
        "hideFromTo": private(field) && text_fields.iter().any(|entry| entry == field),
        "drop": drop_keys,
        "amountKeys": amount_keys,
    }))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_crm_activity_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let input = unsafe { CStr::from_ptr(input) }.to_bytes();
        let request: Value = serde_json::from_slice(input).ok()?;
        let projection = activity_projection(&request)?;
        CString::new(serde_json::to_vec(&projection).ok()?).ok()
    })
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}
