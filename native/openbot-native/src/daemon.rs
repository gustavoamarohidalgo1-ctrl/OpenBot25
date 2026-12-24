use ring::digest::{SHA256, digest};
use serde_json::Value;
use serde_json::value::RawValue;
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;
use std::sync::OnceLock;

type Fields<'a> = HashMap<String, &'a RawValue>;

fn number(value: &RawValue) -> bool {
    matches!(value.get().as_bytes().first(), Some(b'-' | b'0'..=b'9'))
}

struct FrameCatalog {
    checksum: String,
    rules: Value,
}

impl FrameCatalog {
    fn load() -> Option<Self> {
        let rules: Value = serde_json::from_str(include_str!("../daemon-events.json")).ok()?;
        let hash = digest(&SHA256, &serde_json::to_vec(&rules).ok()?);
        let checksum = hash.as_ref().iter().map(|b| format!("{b:02x}")).collect();
        Some(Self { checksum, rules })
    }
}

fn string_value<'a>(value: Option<&&'a RawValue>) -> Option<&'a str> {
    value
        .copied()
        .map(RawValue::get)
        .filter(|v| v.starts_with('"'))
}

fn flag(fields: &Fields, key: &str) -> bool {
    fields.get(key).is_some_and(|v| v.get() == "true")
}

enum FieldError {
    Invalid,
    Unreadable,
}

fn project_fields(schema: &Value, fields: &Fields) -> Result<String, FieldError> {
    use FieldError::{Invalid, Unreadable};
    let mut output = String::from("{");
    for (key, rule) in schema.as_object().ok_or(Unreadable)? {
        let current = fields.get(key);
        let raw = current.map(|v| v.get());
        let text = string_value(current);
        let numeric = current.filter(|v| number(v)).map(|v| v.get());
        let object = raw.filter(|v| v.starts_with('{'));
        let derived;
        let kind = rule
            .as_object()
            .and_then(|rule| rule.keys().next())
            .ok_or(Unreadable)?;
        let selected = match kind.as_str() {
            "text" => text.ok_or(Invalid)?,
            "number" => numeric.ok_or(Invalid)?,
            "record" => object.ok_or(Invalid)?,
            "id" => text.or(numeric).ok_or(Invalid)?,
            "flag" => {
                if flag(fields, key) {
                    "true"
                } else {
                    "false"
                }
            }
            "nullableText" => text.unwrap_or("null"),
            "nullableNumber" => numeric.unwrap_or("null"),
            "zero" => numeric.unwrap_or("0"),
            "recordOrEmpty" => object.unwrap_or("{}"),
            "defaultText" => {
                derived = rule.get("defaultText").ok_or(Unreadable)?.to_string();
                text.unwrap_or(&derived)
            }
            "input" => match raw {
                Some(v) => v,
                None => continue,
            },
            "optionalText" => match text {
                Some(v) => v,
                None => continue,
            },
            "optionalNumber" => match numeric {
                Some(v) => v,
                None => continue,
            },
            "alias" => match string_value(
                fields.get(
                    rule.get("alias")
                        .and_then(Value::as_str)
                        .ok_or(Unreadable)?,
                ),
            )
            .or(text)
            {
                Some(v) => v,
                None => continue,
            },
            "diagnostic" => text
                .or_else(|| string_value(fields.get("message")))
                .ok_or(Invalid)?,
            "plain" => {
                if flag(fields, "invalid") || flag(fields, "spawn") {
                    "true"
                } else {
                    "false"
                }
            }
            _ => return Err(Unreadable),
        };
        if output.len() > 1 {
            output.push(',');
        }
        output.push('"');
        output.push_str(key);
        output.push_str("\":");
        output.push_str(selected);
    }
    output.push('}');
    Ok(output)
}

fn catalog() -> Option<&'static FrameCatalog> {
    static CATALOG: OnceLock<Option<FrameCatalog>> = OnceLock::new();
    CATALOG.get_or_init(FrameCatalog::load).as_ref()
}

fn daemon_line(input: &str) -> Option<String> {
    decode_frame(catalog()?, input, true)
}

fn daemon_frame(input: &str) -> Option<String> {
    let catalog = catalog()?;
    let (checksum, input) = input.split_once('\n')?;
    if checksum != catalog.checksum {
        return None;
    }
    decode_frame(catalog, input, false)
}

fn decode_frame(catalog: &FrameCatalog, input: &str, legacy: bool) -> Option<String> {
    let (profile, line) = input.split_once('\n')?;
    let fields: Fields = serde_json::from_str(line).ok()?;
    if let Some(event) =
        string_value(fields.get("event")).filter(|_| legacy || profile != "instructions")
    {
        let name: String = serde_json::from_str(event).ok()?;
        let Some(schema) = catalog
            .rules
            .get("events")?
            .get(profile)
            .and_then(|events| events.get(&name))
        else {
            return Some("{}".to_owned());
        };
        let optional =
            schema.as_object()?.is_empty() || (profile == "acpState" && name == "protocolError");
        let params: Fields = if legacy && optional {
            HashMap::new()
        } else {
            match fields.get("params").filter(|v| v.get().starts_with('{')) {
                Some(value) => serde_json::from_str(value.get()).ok()?,
                None if optional => HashMap::new(),
                None => return Some("{}".to_owned()),
            }
        };
        let body = match project_fields(schema, &params) {
            Ok(body) => body,
            Err(FieldError::Invalid) => return Some("{}".to_owned()),
            Err(FieldError::Unreadable) => return None,
        };
        let body = if legacy {
            fields.get("params").copied().map_or("null", RawValue::get)
        } else {
            &body
        };
        return Some(format!(r#"{{"event":{event},"params":{body}}}"#));
    }
    let Some(id) = fields.get("id").filter(|v| number(v)) else {
        return Some("{}".to_owned());
    };
    if let Some(error) = fields.get("error").filter(|v| v.get().starts_with('{')) {
        let Some(rule) = catalog
            .rules
            .get("errors")?
            .get(profile)
            .filter(|_| !legacy)
        else {
            return Some(format!(r#"{{"id":{id},"error":{error}}}"#));
        };
        let params: Fields = serde_json::from_str(error.get()).ok()?;
        return match project_fields(rule.get("fields")?, &params) {
            Ok(body) => Some(format!(r#"{{"id":{id},"error":{body}}}"#)),
            Err(FieldError::Unreadable) => None,
            Err(FieldError::Invalid) => {
                let failure = rule.get("fallback")?;
                Some(format!(r#"{{"id":{id},"failure":{failure}}}"#))
            }
        };
    }
    if let Some(result) = fields.get("result") {
        return Some(format!(r#"{{"id":{id},"result":{result}}}"#));
    }
    if !legacy && profile == "instructions" {
        return Some(format!(r#"{{"id":{id},"result":null}}"#));
    }
    Some(format!(r#"{{"id":{id}}}"#))
}

fn quoted_text(value: &RawValue) -> Option<String> {
    serde_json::from_str(value.get()).ok()
}

fn pi_error_text(input: &str) -> Option<String> {
    if serde_json::from_str::<&RawValue>(input).is_err() {
        return Some(input.to_owned());
    }
    let fields: Fields = serde_json::from_str(input).unwrap_or_default();
    let error = fields.get("error").copied();
    let nested = error
        .and_then(|error| serde_json::from_str::<Fields>(error.get()).ok())
        .and_then(|nested| nested.get("message").copied());
    let named = [
        error,
        nested,
        fields.get("message").copied(),
        fields.get("detail").copied(),
    ];
    Some(
        named
            .into_iter()
            .flatten()
            .find_map(quoted_text)
            .unwrap_or_default()
            .replace('\0', ""),
    )
}

unsafe fn filter_line(input: *const c_char, filter: fn(&str) -> Option<String>) -> *mut c_char {
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let line = unsafe { CStr::from_ptr(input) }.to_str().ok()?;
        CString::new(filter(line)?).ok()
    })
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_daemon_frame_v1(input: *const c_char) -> *mut c_char {
    unsafe { filter_line(input, daemon_frame) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_daemon_line_v1(input: *const c_char) -> *mut c_char {
    unsafe { filter_line(input, daemon_line) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_pi_error_text_v1(input: *const c_char) -> *mut c_char {
    unsafe { filter_line(input, pi_error_text) }
}
