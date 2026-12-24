use super::projection::{plain_field, with_result};
use serde_json::{Value, value::RawValue};
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;
use std::sync::OnceLock;

fn protocol() -> Option<&'static Value> {
    static INSTANCE: OnceLock<Option<Value>> = OnceLock::new();
    INSTANCE
        .get_or_init(|| serde_json::from_str(include_str!("../../protocol.json")).ok())
        .as_ref()
}

fn response(name: &str) -> Option<&'static Value> {
    protocol()?.get("responses")?.get(name)
}

pub(super) fn matches_schema(schema: &Value, value: &RawValue) -> bool {
    project(schema, value, &mut Vec::new(), 96).is_some()
}

fn leaf(kind: &str, raw: &str) -> bool {
    match kind {
        "input" => true,
        "record" => raw.starts_with('{'),
        "true" | "false" | "null" => raw == kind,
        "nonnegative" => raw
            .parse::<f64>()
            .is_ok_and(|n| n >= 0.0 && n.fract() == 0.0),
        _ => plain_field(kind, raw),
    }
}

fn omitted(schema: &Value) -> bool {
    schema.get("optional").is_some()
        || schema.get("undefined").is_some()
        || schema
            .get("union")
            .and_then(Value::as_object)
            .is_some_and(|items| items.values().any(omitted))
}

fn project(schema: &Value, value: &RawValue, out: &mut Vec<u8>, depth: u8) -> Option<()> {
    let remaining = depth.checked_sub(1)?;
    let definition = schema.as_object()?;
    if definition.len() != 1 {
        return None;
    }
    let (kind, argument) = definition.iter().next()?;
    let raw = value.get();
    match kind.as_str() {
        "nullable" if raw == "null" => {}
        "nullable" | "readonly" | "optional" => return project(argument, value, out, remaining),
        "choice" => {
            let key: String = serde_json::from_str(raw).ok()?;
            argument.get(key)?;
        }
        "constant" => {
            let expected = argument.as_object()?.keys().next()?.parse::<f64>().ok()?;
            if raw.parse::<f64>().ok()? != expected {
                return None;
            }
        }
        "parameter" => {
            let parameter = argument.as_object()?.values().next()?;
            if let Some(name) = parameter.get("record").and_then(Value::as_str) {
                let record = protocol()?.get("records")?.get(name)?;
                return project(record, value, out, remaining);
            }
            parameter.get("external")?.as_str()?;
        }
        "named" => {
            let name = argument.as_object()?.keys().next()?;
            let record = protocol()?.get("records")?.get(name)?;
            return project(record, value, out, remaining);
        }
        "union" => {
            let checkpoint = out.len();
            for candidate in argument.as_object()?.values() {
                if project(candidate, value, out, remaining).is_some() {
                    return Some(());
                }
                out.truncate(checkpoint);
            }
            return None;
        }
        "list" | "readonlyList" | "tuple" | "readonlyTuple" => {
            let values: Vec<&RawValue> = serde_json::from_str(raw).ok()?;
            let tuple = matches!(kind.as_str(), "tuple" | "readonlyTuple");
            if tuple && values.len() != argument.as_object()?.len() {
                return None;
            }
            out.push(b'[');
            for (index, item) in values.into_iter().enumerate() {
                if index > 0 {
                    out.push(b',')
                }
                let child = if tuple {
                    argument.get(index.to_string())?
                } else {
                    argument
                };
                project(child, item, out, remaining)?;
            }
            out.push(b']');
            return Some(());
        }
        "dictionary" => {
            let fields: HashMap<String, &RawValue> = serde_json::from_str(raw).ok()?;
            let checkpoint = out.len();
            for item in fields.values() {
                project(argument, item, out, remaining)?;
                out.truncate(checkpoint);
            }
        }
        "shape" | "readonlyShape" | "retain" => {
            let fields: HashMap<String, &RawValue> = serde_json::from_str(raw).ok()?;
            let checkpoint = out.len();
            out.push(b'{');
            for (name, child) in argument.as_object()? {
                let Some(item) = fields.get(name) else {
                    if omitted(child) {
                        continue;
                    }
                    return None;
                };
                if out.len() > checkpoint + 1 {
                    out.push(b',')
                }
                serde_json::to_writer(&mut *out, name).ok()?;
                out.push(b':');
                project(child, item, out, remaining)?;
            }
            if kind != "retain" {
                out.push(b'}');
                return Some(());
            }
            out.truncate(checkpoint)
        }
        _ if leaf(kind, raw) => {}
        _ => return None,
    }
    out.extend_from_slice(raw.as_bytes());
    Some(())
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_matches_record_v1(
    name: *const c_char,
    input: *const c_char,
) -> u8 {
    if name.is_null() || input.is_null() {
        return 0;
    }
    let valid = catch_unwind(|| {
        let name = unsafe { CStr::from_ptr(name) }.to_str().ok()?;
        let schema = protocol()?.get("records")?.get(name)?;
        let input = unsafe { CStr::from_ptr(input) }.to_bytes();
        let value: &RawValue = serde_json::from_slice(input).ok()?;
        project(schema, value, &mut Vec::new(), 96)
    });
    u8::from(matches!(valid, Ok(Some(()))))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_decode_v1(
    id: u32,
    mode: *const c_char,
    name: *const c_char,
    input: *const c_char,
) -> *mut c_char {
    if [mode, name, input].contains(&ptr::null()) {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let mode = unsafe { CStr::from_ptr(mode) }.to_str().ok()?;
        let name = unsafe { CStr::from_ptr(name) }.to_str().ok()?;
        decode(id, mode, name, unsafe { CStr::from_ptr(input) })
    })
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}

pub(super) fn decode(id: u32, mode: &str, name: &str, input: &CStr) -> Option<CString> {
    let rule = response(name)?;
    with_result(id, mode, input, |result| project_reply(rule, result))
}

fn project_reply(rule: &Value, result: &RawValue) -> Option<CString> {
    if !result.get().starts_with('{') {
        return None;
    }
    let field = rule.get("field")?.as_str()?;
    let schema = rule.get("schema")?;
    let mut out = Vec::new();
    if field.is_empty() {
        project(schema, result, &mut out, 96)?;
    } else {
        let fields: HashMap<String, &RawValue> = serde_json::from_str(result.get()).ok()?;
        project(schema, fields.get(field)?, &mut out, 96)?;
    }
    CString::new(out).ok()
}

fn named_input(
    input: *const c_char,
    run: impl FnOnce(&'static Value, &str) -> Option<CString>,
) -> *mut c_char {
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(std::panic::AssertUnwindSafe(|| {
        let input = unsafe { CStr::from_ptr(input) }.to_str().ok()?;
        let (name, raw) = input.split_once('\n')?;
        run(response(name)?, raw)
    }))
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_process_reply_v1(input: *const c_char) -> *mut c_char {
    named_input(input, |rule, raw| {
        project_reply(rule, serde_json::from_str(raw).ok()?)
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_project_v1(input: *const c_char) -> *mut c_char {
    named_input(input, |rule, raw| {
        let mut out = Vec::new();
        project(rule.get("schema")?, serde_json::from_str(raw).ok()?, &mut out, 96)?;
        CString::new(out).ok()
    })
}
