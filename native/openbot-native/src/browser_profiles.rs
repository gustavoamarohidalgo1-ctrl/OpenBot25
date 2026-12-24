use serde_json::{Map, Value};
use std::ffi::CStr;
use std::ffi::c_char;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn bad_column(column: &str) -> Value {
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String("badColumn".to_string()));
    result.insert(
        "column".to_string(),
        Value::String(column.to_string()),
    );
    Value::Object(result)
}

fn record_result(record: Map<String, Value>) -> Value {
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String("record".to_string()));
    result.insert("record".to_string(), Value::Object(record));
    Value::Object(result)
}

fn row_of(request: &Value) -> Result<&Map<String, Value>, String> {
    match request.get("row") {
        Some(Value::Object(record)) => Ok(record),
        _ => Err(invalid()),
    }
}

fn number_field<'a>(row: &'a Map<String, Value>, field: &str) -> Option<&'a Value> {
    match row.get(field) {
        Some(value @ Value::Number(_)) => Some(value),
        _ => None,
    }
}

fn f64_of(value: &Value) -> Option<f64> {
    value.as_f64()
}

fn string_field(row: &Map<String, Value>, field: &str) -> Option<String> {
    match row.get(field) {
        Some(Value::String(text)) => Some(text.clone()),
        _ => None,
    }
}

fn profile_record_op(request: &Value) -> Result<Value, String> {
    let row = row_of(request)?;
    let valid_hues = match request.get("validHues") {
        Some(Value::Array(items)) => items.clone(),
        _ => return Err(invalid()),
    };
    let Some(hue_value) = number_field(row, "hue") else {
        return Ok(bad_column("hue"));
    };
    let hue_number = f64_of(hue_value).ok_or_else(invalid)?;
    let hue_valid = valid_hues.iter().any(|item| {
        matches!(item, Value::Number(_)) && item.as_f64() == Some(hue_number)
    });
    if !hue_valid {
        let mut result = Map::new();
        result.insert("kind".to_string(), Value::String("badHue".to_string()));
        return Ok(Value::Object(result));
    }
    let Some(id) = string_field(row, "profile_id") else {
        return Ok(bad_column("profile_id"));
    };
    let Some(name) = string_field(row, "name") else {
        return Ok(bad_column("name"));
    };
    let mut record = Map::new();
    record.insert("id".to_string(), Value::String(id));
    record.insert("name".to_string(), Value::String(name));
    record.insert("hue".to_string(), hue_value.clone());
    Ok(record_result(record))
}

fn proxy_record_op(request: &Value) -> Result<Value, String> {
    let row = row_of(request)?;
    let schemes = match request.get("schemes") {
        Some(Value::Array(items)) => items.clone(),
        _ => return Err(invalid()),
    };
    let Some(kind) = string_field(row, "kind") else {
        return Ok(bad_column("kind"));
    };
    if kind != "address" && kind != "computer" {
        return Ok(bad_column("kind"));
    }
    let Some(id) = string_field(row, "proxy_id") else {
        return Ok(bad_column("proxy_id"));
    };
    if kind == "computer" {
        let Some(member_id) = string_field(row, "member_id") else {
            return Ok(bad_column("member_id"));
        };
        let mut record = Map::new();
        record.insert("kind".to_string(), Value::String("computer".to_string()));
        record.insert("id".to_string(), Value::String(id));
        record.insert("memberId".to_string(), Value::String(member_id));
        return Ok(record_result(record));
    }
    let Some(scheme) = string_field(row, "scheme") else {
        return Ok(bad_column("scheme"));
    };
    let scheme_valid = schemes
        .iter()
        .any(|item| matches!(item, Value::String(text) if *text == scheme));
    if !scheme_valid {
        return Ok(bad_column("scheme"));
    }
    let Some(host) = string_field(row, "host") else {
        return Ok(bad_column("host"));
    };
    let Some(port_value) = number_field(row, "port") else {
        return Ok(bad_column("port"));
    };
    let username: Option<String> = match row.get("username") {
        Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        _ => return Ok(bad_column("username")),
    };
    let Some(has_password_value) = number_field(row, "has_password") else {
        return Ok(bad_column("has_password"));
    };
    let has_password = has_password_value.as_f64() == Some(1.0);
    let mut record = Map::new();
    record.insert("kind".to_string(), Value::String("address".to_string()));
    record.insert("id".to_string(), Value::String(id));
    record.insert("scheme".to_string(), Value::String(scheme));
    record.insert("host".to_string(), Value::String(host));
    record.insert("port".to_string(), port_value.clone());
    record.insert(
        "username".to_string(),
        username.map_or(Value::Null, Value::String),
    );
    record.insert("hasPassword".to_string(), Value::Bool(has_password));
    Ok(record_result(record))
}

fn scalar_subset(row: &Map<String, Value>, fields: &[&str]) -> Result<(), String> {
    for field in fields {
        let Some(value) = row.get(*field) else {
            continue;
        };
        let ok = match value {
            Value::Null | Value::String(_) | Value::Bool(_) => true,
            Value::Number(number) => number.as_f64().is_some_and(f64::is_finite),
            _ => false,
        };
        if !ok {
            return Err(invalid());
        }
    }
    Ok(())
}

fn shape_row(row: &Map<String, Value>, fields: &[&str]) -> Value {
    let mut shaped = Map::new();
    for field in fields {
        shaped.insert(
            (*field).to_string(),
            row.get(*field).cloned().unwrap_or(Value::Null),
        );
    }
    Value::Object(shaped)
}

fn bp_op_approval_reason(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let texts = record.get("texts").and_then(Value::as_object).cloned().unwrap_or_default();
    let pick = |key: &str| texts.get(key).and_then(Value::as_str).unwrap_or("").to_string();
    let text = match record.get("kind").and_then(Value::as_str).unwrap_or("") {
        "shared" => pick("shared"),
        "own" => pick("own"),
        "named" => pick("named"),
        "new" => pick("new"),
        _ => String::new(),
    };
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request
        .get("op")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match op.as_str() {
        "approvalReason" => bp_op_approval_reason(&request),
        "sameNameAccentText" => {
            let left = request.get("left").and_then(Value::as_str).ok_or_else(invalid)?;
            let right = request.get("right").and_then(Value::as_str).ok_or_else(invalid)?;
            let strip = |text: &str| -> String {
                text.chars()
                    .filter(|ch| !(0x0300..=0x036F).contains(&(*ch as u32)))
                    .collect()
            };
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(strip(left) == strip(right)));
            Ok(Value::Object(result))
        }
        "sameNameAccent" => {
            let units_of = |key: &str| -> Result<Vec<u16>, String> {
                let values = request
                    .get(key)
                    .and_then(Value::as_array)
                    .ok_or_else(|| "invalidRequest".to_string())?;
                values
                    .iter()
                    .map(|value| {
                        value
                            .as_u64()
                            .and_then(|unit| u16::try_from(unit).ok())
                            .ok_or_else(|| "invalidRequest".to_string())
                    })
                    .collect()
            };
            let strip = |units: Vec<u16>| -> Result<Vec<u16>, String> {
                let text: String = std::char::decode_utf16(units.iter().copied())
                    .collect::<Result<_, _>>()
                    .map_err(|_| "invalidRequest".to_string())?;
                Ok(text
                    .encode_utf16()
                    .filter(|unit| !(0x0300..=0x036F).contains(unit))
                    .collect())
            };
            let left = strip(units_of("leftUnits")?)?;
            let right = strip(units_of("rightUnits")?)?;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(left == right));
            Ok(Value::Object(result))
        }
        "namedTargetPick" => {
            let matches = request
                .get("matches")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let found = matches.iter().position(|item| item.as_bool() == Some(true));
            let mut result = Map::new();
            result.insert(
                "index".to_string(),
                found.map_or(Value::Null, |index| Value::from(index as u64)),
            );
            Ok(Value::Object(result))
        }
        "profileLimitReached" => {
            let is_new = request.get("isNew").and_then(Value::as_bool).unwrap_or(false);
            let count = request.get("count").and_then(Value::as_u64).ok_or_else(|| "invalidRequest".to_string())?;
            let limit = request.get("limit").and_then(Value::as_u64).ok_or_else(|| "invalidRequest".to_string())?;
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(is_new && count >= limit));
            Ok(Value::Object(result))
        }
        "nameMismatchGuard" => {
            let is_named = request.get("isNamed").and_then(Value::as_bool).unwrap_or(false);
            let has_name = request.get("hasName").and_then(Value::as_bool).unwrap_or(false);
            let mut result = Map::new();
            result.insert("value".to_string(), Value::Bool(is_named != has_name));
            Ok(Value::Object(result))
        }
        "profileRecord" => {
            let row = row_of(&request)?.clone();
            scalar_subset(&row, &["profile_id", "name", "hue"])?;
            let shaped = shape_row(&row, &["profile_id", "name", "hue"]);
            let mut inner = Map::new();
            inner.insert("row".to_string(), shaped);
            if let Some(hues) = request.get("validHues") {
                inner.insert("validHues".to_string(), hues.clone());
            }
            profile_record_op(&Value::Object(inner))
        }
        "proxyRecord" => {
            let row = row_of(&request)?.clone();
            scalar_subset(
                &row,
                &[
                    "proxy_id",
                    "kind",
                    "scheme",
                    "host",
                    "port",
                    "username",
                    "has_password",
                    "member_id",
                ],
            )?;
            let shaped = shape_row(
                &row,
                &[
                    "proxy_id",
                    "kind",
                    "scheme",
                    "host",
                    "port",
                    "username",
                    "has_password",
                    "member_id",
                ],
            );
            let mut inner = Map::new();
            inner.insert("row".to_string(), shaped);
            if let Some(schemes) = request.get("schemes") {
                inner.insert("schemes".to_string(), schemes.clone());
            }
            proxy_record_op(&Value::Object(inner))
        }
        "browserProfileView" => {
            let own = match request.get("ownBrowserSession") {
                Some(Value::Bool(value)) => *value,
                Some(Value::Null) | None => false,
                Some(_) => return Err(invalid()),
            };
            let profile_id = match request.get("browserProfileId") {
                Some(Value::String(value)) => Some(value.clone()),
                Some(Value::Null) | None => None,
                Some(_) => return Err(invalid()),
            };
            let profiles = request.get("profiles").and_then(Value::as_array).ok_or_else(invalid)?;
            let mut view = Map::new();
            match profile_id {
                Some(id) => {
                    let found = profiles.iter().find(|entry| {
                        entry.as_object().and_then(|record| record.get("id")).and_then(Value::as_str) == Some(id.as_str())
                    });
                    match found {
                        Some(entry) => {
                            let name = entry
                                .as_object()
                                .and_then(|record| record.get("name"))
                                .and_then(Value::as_str)
                                .ok_or_else(invalid)?;
                            view.insert("kind".to_string(), Value::String("named".to_string()));
                            view.insert("name".to_string(), Value::String(name.to_string()));
                        }
                        None => {
                            view.insert("kind".to_string(), Value::String("deleted".to_string()));
                        }
                    }
                }
                None if own => {
                    view.insert("kind".to_string(), Value::String("own".to_string()));
                }
                None => {
                    view.insert("kind".to_string(), Value::String("shared".to_string()));
                }
            }
            Ok(Value::Object(view))
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_browser_profiles_v1(request: *const c_char) -> *mut c_char {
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
    fn rejects_unknown_op_with_utf8() {
        assert!(run(json!({ "op": "__desconocido_ñ__" })).is_err());
    }
}
