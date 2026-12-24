use super::{Encoding, request};
use serde_json::value::RawValue;
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

fn encoding(mode: &str) -> Option<Encoding> {
    match mode {
        "ascii" => Some(Encoding::Ascii),
        "ascii_slack" => Some(Encoding::Slack),
        "ascii_telegram" => Some(Encoding::Telegram),
        "utf8_growing" => Some(Encoding::Utf8),
        _ => None,
    }
}

fn number(raw: &str) -> bool {
    matches!(raw.as_bytes().first().copied(), Some(b'-' | b'0'..=b'9'))
}

pub(super) fn plain_field(kind: &str, raw: &str) -> bool {
    match kind {
        "text" => raw.starts_with('"'),
        "array" => raw.starts_with('['),
        "boolean" => matches!(raw, "true" | "false"),
        "number" => number(raw),
        "finite" => raw.parse::<f64>().is_ok_and(f64::is_finite),
        "integer" => raw.parse::<f64>().is_ok_and(|n| n.fract() == 0.0),
        "nullableText" => raw == "null" || raw.starts_with('"'),
        "nullableNumber" => raw == "null" || number(raw),
        "strings" => serde_json::from_str::<Vec<&RawValue>>(raw)
            .is_ok_and(|entries| entries.iter().all(|item| item.get().starts_with('"'))),
        _ => false,
    }
}

fn project(kind: &str, value: &RawValue) -> Option<CString> {
    let raw = value.get();
    let valid = match kind {
        "textOrArray" => raw.starts_with(['"', '[']),
        "textOrRecord" => raw.starts_with(['"', '{']),
        "action" | "kind" => {
            let nested: HashMap<String, &RawValue> = serde_json::from_str(raw).ok()?;
            return project("text", nested.get(kind)?);
        }
        "textFlag" => {
            let flag: String = serde_json::from_str(raw).ok()?;
            return matches!(flag.as_str(), "true" | "false").then(|| CString::new(flag).ok())?;
        }
        "textOrNull" => {
            if serde_json::from_str::<String>(raw).ok()? == "null" {
                return CString::new("null").ok();
            }
            true
        }
        "record" => raw.starts_with('{'),
        "nullableRecord" => raw == "null" || raw.starts_with('{'),
        "numbers" | "records" | "filteredStrings" | "filteredRecords" | "filteredNumbers" => {
            let mut entries: Vec<&RawValue> = serde_json::from_str(raw).ok()?;
            let accepts = |entry: &&RawValue| match kind {
                "filteredStrings" => entry.get().starts_with('"'),
                "numbers" | "filteredNumbers" => number(entry.get()),
                _ => entry.get().starts_with('{'),
            };
            if kind.starts_with("filtered") {
                entries.retain(accepts);
                return CString::new(serde_json::to_vec(&entries).ok()?).ok();
            }
            entries.iter().all(accepts)
        }
        _ => plain_field(kind, raw),
    };
    if !valid {
        return None;
    }
    CString::new(raw).ok()
}

pub(super) fn with_result(
    id: u32,
    mode: &str,
    input: &CStr,
    select: impl FnOnce(&RawValue) -> Option<CString>,
) -> Option<CString> {
    let response = request(id, input, encoding(mode)?)?;
    let envelope: HashMap<String, &RawValue> = serde_json::from_slice(response.as_bytes()).ok()?;
    if envelope.get("ok")?.get() != "true" {
        return None;
    }
    select(envelope.get("result")?)
}

pub(super) fn selected(
    id: u32,
    mode: &str,
    field: &str,
    kind: &str,
    input: &CStr,
) -> Option<CString> {
    with_result(id, mode, input, |raw| {
        if kind == "envelope" {
            return project("record", raw);
        }
        let result: HashMap<String, &RawValue> = serde_json::from_str(raw.get()).ok()?;
        project(kind, result.get(field)?)
    })
}

pub(super) fn project_shape(
    raw: &RawValue,
    field: &str,
    fields: &serde_json::Map<String, serde_json::Value>,
    nullable: bool,
) -> Option<CString> {
    let result: HashMap<String, &RawValue> = serde_json::from_str(raw.get()).ok()?;
    let record = if field.is_empty() {
        result
    } else {
        let nested = result.get(field)?.get();
        if nullable && nested == "null" {
            return CString::new("null").ok();
        }
        serde_json::from_str(nested).ok()?
    };
    let mut output = vec![b'{'];
    for (name, kind) in fields {
        let value = record.get(name)?.get();
        if !plain_field(kind.as_str()?, value) {
            return None;
        }
        if output.len() > 1 {
            output.push(b',');
        }
        serde_json::to_writer(&mut output, name).ok()?;
        output.push(b':');
        output.extend_from_slice(value.as_bytes());
    }
    output.push(b'}');
    CString::new(output).ok()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_shape_v1(
    id: u32,
    mode: *const c_char,
    field: *const c_char,
    schema: *const c_char,
    nullable: u8,
    input: *const c_char,
) -> *mut c_char {
    if nullable > 1 || [mode, field, schema, input].contains(&ptr::null()) {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let [mode, field, schema] =
            [mode, field, schema].map(|p| unsafe { CStr::from_ptr(p) }.to_str().ok());
        let fields = serde_json::from_str(schema?).ok()?;
        with_result(id, mode?, unsafe { CStr::from_ptr(input) }, |raw| {
            project_shape(raw, field?, &fields, nullable == 1)
        })
    })
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_value_v1(
    id: u32,
    mode: *const c_char,
    field: *const c_char,
    kind: *const c_char,
    input: *const c_char,
) -> *mut c_char {
    if [mode, field, kind, input].contains(&ptr::null()) {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let [mode, field, kind] =
            [mode, field, kind].map(|p| unsafe { CStr::from_ptr(p) }.to_str().ok());
        selected(id, mode?, field?, kind?, unsafe { CStr::from_ptr(input) })
    })
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}
