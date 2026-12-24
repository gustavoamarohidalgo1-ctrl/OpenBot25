use crate::dispatch::browser::Script;
use ring::digest::{SHA256, digest};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;
use std::sync::OnceLock;

struct Queries {
    digest: String,
    plans: HashMap<String, Script>,
}

fn ordered_plans(source: &Value, plans: &mut HashMap<String, Script>) -> Option<()> {
    let base = "conversationQueries.orderedThreadMessages";
    let cte = plans.get(base)?.render(&[])?.into_string().ok()?;
    let columns: Vec<String> = serde_json::from_value(source[base]["columns"].clone()).ok()?;
    let keys = columns.join(", ");
    let desc = columns
        .iter()
        .map(|name| format!("{name} DESC"))
        .collect::<Vec<_>>()
        .join(", ");
    for (name, plan) in source.as_object()? {
        let Some(order) = plan.get("order") else {
            continue;
        };
        let values = order
            .as_array()?
            .iter()
            .map(|slot| match slot.as_str()? {
                "source" => Some(cte.clone()),
                "keys" => Some(keys.clone()),
                "desc" => Some(desc.clone()),
                "filter" => Some("@{0}".to_owned()),
                _ => None,
            })
            .collect::<Option<Vec<_>>>()?;
        let sql = plans.get(name)?.render(&values)?.into_string().ok()?;
        let prepared = Script::parse(&json!({"lines": [sql], "arguments": {"0": true}}))?;
        plans.insert(format!("ordered:{name}"), prepared);
    }
    Some(())
}

impl Queries {
    fn parse(text: &str, mutations: bool) -> Option<Self> {
        let source: Value = serde_json::from_str(text).ok()?;
        let bytes = serde_json::to_vec(&source).ok()?;
        let digest = digest(&SHA256, &bytes)
            .as_ref()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let mut plans = HashMap::new();
        for (name, spec) in source.as_object()? {
            if mutations {
                let kind = spec.get("kind")?.as_str()?;
                let lines = spec.get("lines")?.as_array()?;
                let verb = lines
                    .iter()
                    .find_map(|line| line.as_str()?.split_whitespace().next())?;
                if !matches!(kind, "INSERT" | "DELETE" | "UPDATE" | "REPLACE") || kind != verb {
                    return None;
                }
            }
            plans.insert(name.clone(), Script::parse(spec)?);
        }
        if !mutations {
            ordered_plans(&source, &mut plans)?;
        }
        Some(Self { digest, plans })
    }
}

fn queries() -> Option<&'static Queries> {
    static QUERIES: OnceLock<Option<Queries>> = OnceLock::new();
    QUERIES
        .get_or_init(|| Queries::parse(include_str!("../queries.json"), false))
        .as_ref()
}

fn mutations() -> Option<&'static Queries> {
    static MUTATIONS: OnceLock<Option<Queries>> = OnceLock::new();
    MUTATIONS
        .get_or_init(|| Queries::parse(include_str!("../mutations.json"), true))
        .as_ref()
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_writer_fields_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let bytes = unsafe { CStr::from_ptr(input) }.to_bytes();
        let schema: Value = serde_json::from_slice(bytes).ok()?;
        let fields = schema.get("readonlyShape")?.as_object()?;
        let mut plan = Vec::with_capacity(fields.len());
        for (name, field) in fields {
            let rule = match field.as_object()?.get("optional") {
                None => "required",
                Some(kind) if kind.get("readonlyList").is_some() => "emptyList",
                Some(kind) if kind.get("boolean") == Some(&Value::Bool(true)) => "false",
                Some(_) => "null",
            };
            plan.push((name, rule));
        }
        CString::new(serde_json::to_vec(&plan).ok()?).ok()
    })
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_read_query_v1(input: *const c_char) -> *mut c_char {
    unsafe { assemble(input, queries) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_mutation_v1(input: *const c_char) -> *mut c_char {
    unsafe { assemble(input, mutations) }
}

unsafe fn assemble(input: *const c_char, catalog: fn() -> Option<&'static Queries>) -> *mut c_char {
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let bytes = unsafe { CStr::from_ptr(input) }.to_bytes();
        let (digest, name, fragments): (String, String, Vec<String>) =
            serde_json::from_slice(bytes).ok()?;
        let queries = catalog()?;
        if queries.digest != digest {
            return None;
        }
        queries.plans.get(&name)?.render(&fragments)
    })
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}
