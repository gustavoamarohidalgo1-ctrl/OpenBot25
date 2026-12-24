use crate::dispatch::browser::Script;
use ring::digest::{SHA256, digest};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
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

fn running_turns(rows: &[Value]) -> Option<Vec<u8>> {
    let mut indexes = HashMap::new();
    let mut pairs: Vec<(&str, Vec<&str>)> = Vec::new();
    for row in rows {
        let thread = row.get("thread_id")?.as_str()?;
        let turn = row.get("turn_id")?.as_str()?;
        let index = indexes.entry(thread).or_insert_with(|| {
            pairs.push((thread, Vec::new()));
            pairs.len() - 1
        });
        pairs[*index].1.push(turn);
    }
    serde_json::to_vec(&pairs).ok()
}

fn reply_ids(rows: &[Value]) -> Option<Vec<u8>> {
    let mut known = HashSet::new();
    for row in rows {
        known.insert(row.get(0)?.as_str()?);
    }
    let mut missing = Vec::new();
    for row in rows {
        let id = row.get(1)?;
        if !id.is_null() {
            let id = id.as_str()?;
            if !id.is_empty() && known.insert(id) {
                missing.push(id);
            }
        }
    }
    serde_json::to_vec(&missing).ok()
}

fn usage_slots(rows: &[Value]) -> Option<Vec<u8>> {
    let (step, times) = rows.split_first()?;
    let step = step.as_i64()?;
    if step <= 0 {
        return None;
    }
    let mut first = HashMap::new();
    let mut indexes = Vec::with_capacity(times.len());
    for (index, time) in times.iter().enumerate() {
        let slot = time.as_i64()?.div_euclid(step);
        indexes.push(*first.entry(slot).or_insert(index));
    }
    serde_json::to_vec(&indexes).ok()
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
pub unsafe extern "C" fn openbot_native_read_rows_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let bytes = unsafe { CStr::from_ptr(input) }.to_bytes();
        let (operation, rows): (String, Vec<Value>) = serde_json::from_slice(bytes).ok()?;
        let result = match operation.as_str() {
            "runningTurns" => running_turns(&rows)?,
            "replyIds" => reply_ids(&rows)?,
            "usageSlots" => usage_slots(&rows)?,
            _ => return None,
        };
        CString::new(result).ok()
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
