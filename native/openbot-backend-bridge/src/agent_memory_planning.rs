use indexmap::IndexMap;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

const NEW_MEMORY_ID: &str = "00000000-0000-0000-0000-000000000000";

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str, String> {
    value.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn rows<'a>(value: &'a Value, key: &str) -> Result<&'a [Value], String> {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(invalid)
}

struct Context<'a> {
    all: IndexMap<&'a str, &'a Value>,
    essential: IndexMap<&'a str, &'a Value>,
    selections: HashMap<&'a str, &'a Value>,
}

fn context(input: &Value) -> Result<Context<'_>, String> {
    let mut selections = HashMap::new();
    for selection in rows(input, "selections")? {
        selections
            .entry(text(selection, "memoryId")?)
            .or_insert(selection);
    }
    let entries = |key: &str| {
        rows(input, key)?
            .iter()
            .map(|entry| {
                let key = entry.get(0).and_then(Value::as_str).ok_or_else(invalid)?;
                let memory = entry.get(1).ok_or_else(invalid)?;
                Ok((key, memory))
            })
            .collect::<Result<IndexMap<_, _>, String>>()
    };
    Ok(Context {
        all: entries("all")?,
        essential: entries("essential")?,
        selections,
    })
}

fn context_entry(memory: &Value) -> Result<Value, String> {
    let mut entry = json!({
        "id": text(memory, "id")?,
        "text": text(memory, "text")?,
        "origin": text(memory, "origin")?
    });
    if let Some(site) = memory
        .get("site")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        entry["site"] = json!(site);
    }
    Ok(entry)
}

fn selection<'a>(input: &'a Value, mut context: Context<'a>) -> Result<Value, String> {
    let mut seen = HashSet::new();
    for change in rows(input, "changes")? {
        let id = text(change, "memoryId")?;
        let expected = change["expectedRevision"].as_u64().ok_or_else(invalid)?;
        let Some(selection) = context.selections.get(id) else {
            return Ok(json!("conflict"));
        };
        let Some(memory) = change.get("memory").filter(|value| value.is_object()) else {
            return Ok(json!("conflict"));
        };
        if selection["revision"].as_u64() != Some(expected) || !seen.insert(id) {
            return Ok(json!("conflict"));
        }
        if selection["userControlled"].as_bool().ok_or_else(invalid)? {
            return Ok(json!("userControlled"));
        }
        let key = text(memory, "id")?;
        match text(change, "inclusion")? {
            "essential" => {
                let planned = context.all.get(key).copied().unwrap_or(memory);
                context.essential.insert(key, planned);
            }
            "searchable" | "automatic" => {
                context.essential.shift_remove(key);
            }
            _ => return Err(invalid()),
        }
    }
    let entries = context
        .essential
        .into_values()
        .map(context_entry)
        .collect::<Result<Vec<_>, _>>()?;
    let body = serde_json::to_string(&entries).map_err(|_| invalid())?;
    let bytes = format!(
        "<agent_memories count=\"{}\">\n{body}\n</agent_memories>",
        entries.len()
    )
    .len();
    let budget = input["budget"].as_u64().ok_or_else(invalid)?;
    Ok(json!(if bytes as u64 > budget {
        "budget"
    } else {
        "save"
    }))
}

fn remember(input: &Value, context: Context<'_>) -> Result<Value, String> {
    let requested_id = input["memoryId"].as_str();
    let current = &input["current"];
    let current_id = current["id"].as_str();
    let content = text(input, "text")?;
    let duplicate = context.all.iter().find_map(|(&key, &entry)| {
        (Some(key) != requested_id && entry["text"].as_str() == Some(content))
            .then_some((key, entry))
    });
    let duplicate_key = duplicate.map(|(key, _)| key);
    let duplicate_id = duplicate.map(|(_, entry)| text(entry, "id")).transpose()?;
    let source = current_id.and_then(|id| context.selections.get(id).copied());
    let target = duplicate_id.and_then(|id| context.selections.get(id).copied());
    let selection = target.or(source);
    let selected = duplicate_key
        .or(current_id)
        .is_some_and(|key| context.essential.contains_key(key));
    let essential = match input["inclusion"].as_str() {
        Some(inclusion) => inclusion == "essential",
        None => match selection {
            Some(row) if row["userControlled"] == true => row["inclusion"] == "essential",
            _ => selected,
        },
    };
    let preview = if essential {
        let mut others = Vec::new();
        for (key, memory) in context.essential {
            if Some(key) != current_id
                && Some(key) != duplicate_key
                && text(memory, "text")? != content
            {
                others.push(context_entry(memory)?);
            }
        }
        let origin = duplicate
            .map(|(_, entry)| text(entry, "origin"))
            .transpose()?
            .unwrap_or("automatic");
        let site = input["site"].as_str().or_else(|| current["site"].as_str());
        others.push(context_entry(&json!({
            "id": duplicate_id.or(current_id).unwrap_or(NEW_MEMORY_ID),
            "text": content,
            "origin": origin,
            "site": site
        }))?);
        Some(others)
    } else {
        None
    };
    Ok(json!({
        "duplicateId": duplicate_id,
        "sourceSelection": source,
        "duplicateSelection": target,
        "selectedInEssentials": selected,
        "preview": preview
    }))
}

pub fn run(request: Value) -> Result<Value, String> {
    let context = context(&request)?;
    let value = match text(&request, "op")? {
        "agentMemoryPlanning.selection" => selection(&request, context)?,
        "agentMemoryPlanning.remember" => remember(&request, context)?,
        _ => return Err(invalid()),
    };
    Ok(json!({ "value": value }))
}
