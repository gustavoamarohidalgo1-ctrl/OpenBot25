use super::projection::{plain_field, project_shape, selected, with_result};
use super::protocol::matches_schema;
use serde_json::{Value, value::RawValue};
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;
use std::sync::OnceLock;

enum Input {
    Arguments,
    Picked,
    Record,
}

struct Operation {
    op: String,
    unicode_op: Option<String>,
    input: Input,
    keys: Vec<String>,
    nulls: Vec<String>,
    posix: bool,
    kind: String,
    field: String,
    shape: Option<serde_json::Map<String, Value>>,
    rules: Vec<(usize, Value)>,
}

fn names(value: Option<&Value>) -> Option<Vec<String>> {
    match value {
        Some(value) => serde_json::from_value(value.clone()).ok(),
        None => Some(Vec::new()),
    }
}

impl Operation {
    fn parse(spec: &Value) -> Option<Self> {
        let (input, keys) = if let Some(args) = spec.get("args") {
            let args = args.as_object()?;
            let keys = (0..args.len())
                .map(|index| {
                    let name = args.get(&index.to_string())?.get("name")?;
                    Some(name.as_str()?.to_owned())
                })
                .collect::<Option<Vec<_>>>()?;
            (Input::Arguments, keys)
        } else if spec.get("pick").is_some() {
            (Input::Picked, names(spec.get("pick"))?)
        } else {
            (Input::Record, Vec::new())
        };
        let result = spec.get("result")?.as_object()?;
        if result.len() != 1 {
            return None;
        }
        let (kind, field) = result.iter().next()?;
        let shape = match spec.get("shape") {
            Some(fields) => Some(
                fields
                    .as_object()?
                    .iter()
                    .map(|(key, definition)| {
                        let kind = definition.as_object()?.keys().next()?;
                        Some((key.clone(), Value::String(kind.clone())))
                    })
                    .collect::<Option<_>>()?,
            ),
            None => None,
        };
        let mut rules = Vec::new();
        for group in ["preflight", "guards"] {
            let Some(entries) = spec.get(group) else {
                continue;
            };
            for (index, rule) in entries.as_object()? {
                rules.push((index.parse().ok()?, rule.clone()));
            }
        }
        Some(Self {
            op: serde_json::to_string(spec.get("op")?.as_str()?).ok()?,
            unicode_op: spec
                .get("unicodeOp")
                .map(serde_json::to_string)
                .transpose()
                .ok()?,
            input,
            keys,
            nulls: names(spec.get("nulls"))?,
            posix: spec.get("posix").and_then(Value::as_bool) == Some(true),
            kind: kind.clone(),
            field: match kind.as_str() {
                "reply" => field.as_object()?.keys().next()?.clone(),
                _ => field.as_str()?.to_owned(),
            },
            shape,
            rules,
        })
    }
}

type Catalog = HashMap<String, HashMap<String, Operation>>;

fn catalog() -> Option<&'static Catalog> {
    static CATALOG: OnceLock<Option<Catalog>> = OnceLock::new();
    CATALOG
        .get_or_init(|| {
            let source: Value = serde_json::from_str(include_str!("../../operations.json")).ok()?;
            source
                .as_object()?
                .iter()
                .map(|(group, entries)| {
                    let operations = entries
                        .as_object()?
                        .iter()
                        .map(|(name, spec)| Some((name.clone(), Operation::parse(spec)?)))
                        .collect::<Option<_>>()?;
                    Some((group.clone(), operations))
                })
                .collect()
        })
        .as_ref()
}

fn accepts(value: Option<&RawValue>, rule: &Value) -> bool {
    let Some(name) = rule.as_str() else {
        return value.is_some_and(|value| matches_schema(rule, value));
    };
    let Some(value) = value else {
        return matches!(name, "isOptionalScalar" | "optionalNullableString" | "finiteNumbers");
    };
    let raw = value.get();
    match name {
        "finiteNumbers" | "isPlainJsonValue" | "isJsonValue" => true,
        "string" => raw.starts_with('"'),
        "nullableString" | "optionalNullableString" => raw == "null" || raw.starts_with('"'),
        "isDynamicRecord" => raw.starts_with('{'),
        "isOptionalScalar" => !raw.starts_with(['{', '[']),
        "isFinite" => plain_field("finite", raw),
        "isInteger" => plain_field("integer", raw),
        "stringArray" => plain_field("strings", raw),
        "nonnegative" => raw
            .parse::<f64>()
            .is_ok_and(|n| n >= 0.0 && n.fract() == 0.0),
        _ => plain_field(name, raw),
    }
}

enum Arguments<'a> {
    Ordered(Vec<&'a RawValue>),
    Sparse(HashMap<&'a str, &'a RawValue>),
}

impl<'a> Arguments<'a> {
    fn parse(payload: &'a str) -> Option<Self> {
        if payload.starts_with('[') {
            return serde_json::from_str(payload).ok().map(Self::Ordered);
        }
        serde_json::from_str(payload).ok().map(Self::Sparse)
    }

    fn get(&self, index: usize) -> Option<&'a RawValue> {
        match self {
            Self::Ordered(values) => values.get(index).copied(),
            Self::Sparse(values) => values.get(index.to_string().as_str()).copied(),
        }
    }
}

fn append(input: &mut String, key: &str, value: Option<&RawValue>, nulls: &[String]) -> Option<()> {
    let value = match value {
        Some(value) => value.get(),
        None if nulls.iter().any(|name| name == key) => "null",
        None => return Some(()),
    };
    input.push(',');
    input.push_str(&serde_json::to_string(key).ok()?);
    input.push(':');
    input.push_str(value);
    Some(())
}

fn build(operation: &Operation, payload: &str) -> Option<CString> {
    if operation.posix && cfg!(windows) {
        return None;
    }
    let args = Arguments::parse(payload)?;
    if !operation
        .rules
        .iter()
        .all(|(index, rule)| accepts(args.get(*index), rule))
    {
        return None;
    }
    let first = args.get(0).map(RawValue::get);
    let mut input = String::with_capacity(payload.len().checked_add(64)?);
    input.push_str("{\"op\":");
    input.push_str(match (&operation.unicode_op, &operation.input, first) {
        (Some(alternate), Input::Arguments, Some(raw))
            if raw.starts_with('"') && !serde_json::from_str::<String>(raw).ok()?.is_ascii() =>
        {
            alternate
        }
        _ => &operation.op,
    });
    let record = first.filter(|raw| raw.starts_with('{'));
    match operation.input {
        Input::Arguments => {
            for (index, key) in operation.keys.iter().enumerate() {
                append(&mut input, key, args.get(index), &operation.nulls)?;
            }
        }
        Input::Picked => {
            let fields: HashMap<String, &RawValue> = match record {
                Some(raw) => serde_json::from_str(raw).ok()?,
                None => HashMap::new(),
            };
            for key in &operation.keys {
                append(&mut input, key, fields.get(key).copied(), &operation.nulls)?;
            }
        }
        Input::Record => {
            let body = record.map_or("", |raw| raw[1..raw.len() - 1].trim());
            if !body.is_empty() {
                input.push(',');
                input.push_str(body);
            }
        }
    }
    input.push('}');
    CString::new(input).ok()
}

fn execute(
    id: u32,
    mode: &str,
    operation: &Operation,
    payload: &str,
    container: Option<&str>,
) -> Option<CString> {
    let input = build(operation, payload)?;
    if let Some(container) = container {
        if !matches!(
            operation.kind.as_str(),
            "text" | "nullableText" | "textOrNull"
        ) {
            return None;
        }
        return with_result(id, mode, &input, |raw| {
            nested_document(raw, operation, container)
        });
    }
    if operation.kind == "reply" {
        return super::protocol::decode(id, mode, &operation.field, &input);
    }
    if let Some(schema) = &operation.shape {
        return with_result(id, mode, &input, |raw| {
            project_shape(
                raw,
                &operation.field,
                schema,
                operation.kind == "nullableRecord",
            )
        });
    }
    selected(id, mode, &operation.field, &operation.kind, &input)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_call_v1(
    id: u32,
    mode: *const c_char,
    group: *const c_char,
    name: *const c_char,
    payload: *const c_char,
    container: *const c_char,
) -> *mut c_char {
    if [mode, group, name, payload].contains(&ptr::null()) {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let [mode, group, name, payload] =
            [mode, group, name, payload].map(|p| unsafe { CStr::from_ptr(p) }.to_str().ok());
        let container = if container.is_null() {
            None
        } else {
            Some(unsafe { CStr::from_ptr(container) }.to_str().ok()?)
        };
        let operation = catalog()?.get(group?)?.get(name?)?;
        execute(id, mode?, operation, payload?, container)
    })
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}

fn nested_document(raw: &RawValue, operation: &Operation, container: &str) -> Option<CString> {
    if !matches!(container, "array" | "object" | "json" | "emptyAsNull") {
        return None;
    }
    let result: HashMap<String, &RawValue> = serde_json::from_str(raw.get()).ok()?;
    let field = result.get(&operation.field)?.get();
    if field == "null" && operation.kind == "nullableText" {
        return CString::new("null").ok();
    }
    let encoded = serde_json::from_str::<String>(field).ok()?;
    if (encoded == "null" && operation.kind == "textOrNull")
        || (encoded.is_empty() && container == "emptyAsNull")
    {
        return CString::new("null").ok();
    }
    checked_document(&encoded, container)
}

fn checked_document(encoded: &str, container: &str) -> Option<CString> {
    let document: &RawValue = serde_json::from_str(encoded).ok()?;
    let value = document.get();
    match container {
        "array" if value.starts_with('[') => {}
        "object" if value.starts_with('{') => {}
        "json" | "emptyAsNull" => {}
        _ => return None,
    }
    CString::new(value).ok()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_read_document_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let input = unsafe { CStr::from_ptr(input) }.to_str().ok()?;
        let (container, text) = input.split_once('\n')?;
        checked_document(text, container)
    })
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}
