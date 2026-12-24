use serde_json::{Map, Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

fn context_memory_object(value: &Value) -> Option<Value> {
    let id = value.get("id")?.as_str()?;
    let text = value.get("text")?.as_str()?;
    let origin = value.get("origin")?.as_str()?;
    let mut entry = Map::new();
    entry.insert("id".to_string(), Value::String(id.to_string()));
    entry.insert("text".to_string(), Value::String(text.to_string()));
    entry.insert("origin".to_string(), Value::String(origin.to_string()));
    if let Some(site) = value.get("site").and_then(Value::as_str)
        && !site.is_empty()
    {
        entry.insert("site".to_string(), Value::String(site.to_string()));
    }
    Some(Value::Object(entry))
}

fn essential_memory_bytes(memories: &[Value]) -> Option<usize> {
    let body = serde_json::to_string(memories).ok()?;
    let wrapped = format!("<agent_memories count=\"{}\">\n{body}\n</agent_memories>", memories.len());
    Some(wrapped.len())
}

fn plan_selection(request: &Value) -> Option<Value> {
    let budget = request.get("budgetBytes")?.as_u64()? as usize;
    let items = request.get("entries")?.as_array()?;
    let mut selected: Vec<Value> = Vec::new();
    let mut parsed: Vec<(String, Value, bool)> = Vec::with_capacity(items.len());
    for item in items {
        let user_controlled = item.get("userControlled")?.as_bool()?;
        let essential = item.get("essential")?.as_bool()?;
        let memory = context_memory_object(item)?;
        let id = memory.get("id")?.as_str()?.to_string();
        if user_controlled && essential {
            selected.push(memory.clone());
        }
        parsed.push((id, memory, user_controlled));
    }
    let mut updates: Vec<Value> = Vec::new();
    for (id, memory, user_controlled) in parsed {
        if user_controlled {
            continue;
        }
        selected.push(memory);
        let fits = essential_memory_bytes(&selected).is_some_and(|bytes| bytes <= budget);
        if !fits {
            selected.pop();
        }
        updates.push(json!({
            "id": id,
            "inclusion": if fits { "essential" } else { "searchable" }
        }));
    }
    Some(json!({ "updates": updates }))
}

fn essential_bytes_op(request: &Value) -> Option<Value> {
    let items = request.get("memories")?.as_array()?;
    let mut memories: Vec<Value> = Vec::with_capacity(items.len());
    for item in items {
        memories.push(context_memory_object(item)?);
    }
    Some(json!({ "bytes": essential_memory_bytes(&memories)? }))
}

fn handle(request: &Value) -> Option<Value> {
    match request.get("op").and_then(Value::as_str)? {
        "planSelection" => plan_selection(request),
        "essentialBytes" => essential_bytes_op(request),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_agent_memory_selection_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return ptr::null_mut();
    }
    catch_unwind(|| {
        let raw = unsafe { CStr::from_ptr(input) }.to_bytes();
        let request: Value = serde_json::from_slice(raw).ok()?;
        let response = handle(&request)?;
        CString::new(serde_json::to_vec(&response).ok()?).ok()
    })
    .ok()
    .flatten()
    .map_or(ptr::null_mut(), CString::into_raw)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_utf8_memories_within_exact_budget() {
        let first = json!({
            "id": "m1",
            "text": "café 日本語 🌊",
            "origin": "manual",
            "userControlled": true,
            "essential": true
        });
        let second = json!({
            "id": "m2",
            "text": "nota automática",
            "origin": "automatic",
            "userControlled": false,
            "essential": false
        });
        let selected_first = vec![context_memory_object(&first).unwrap()];
        let selected_both = vec![
            context_memory_object(&first).unwrap(),
            context_memory_object(&second).unwrap(),
        ];
        let exact = essential_memory_bytes(&selected_both).unwrap();
        let fits = plan_selection(&json!({
            "op": "planSelection",
            "budgetBytes": exact,
            "entries": [first, second]
        }))
        .unwrap();
        assert_eq!(fits["updates"], json!([{ "id": "m2", "inclusion": "essential" }]));
        let tight = plan_selection(&json!({
            "op": "planSelection",
            "budgetBytes": exact - 1,
            "entries": [first, second]
        }))
        .unwrap();
        assert_eq!(tight["updates"], json!([{ "id": "m2", "inclusion": "searchable" }]));
        assert!(essential_memory_bytes(&selected_first).unwrap() < exact);
    }
}
