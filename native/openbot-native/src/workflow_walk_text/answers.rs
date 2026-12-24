use super::{field_str, invalid, js_trim, string_result};
use serde_json::{Map, Value, value::RawValue};
use std::collections::HashMap;

fn answer_text(value: &RawValue, kind: &str, reader: &str) -> Result<String, String> {
    let raw = value.get();
    if (reader == "model" && matches!(kind, "list" | "text"))
        || matches!(kind, "integer" | "number")
    {
        return Ok(raw.to_string());
    }
    match kind {
        "yes/no" => match raw {
            "true" => Ok("yes".to_string()),
            "false" => Ok("no".to_string()),
            _ => Err(invalid()),
        },
        "list" => {
            let values: Vec<String> = serde_json::from_str(raw).map_err(|_| invalid())?;
            Ok(values.join(if reader == "lines" { "\n" } else { ", " }))
        }
        _ => serde_json::from_str(raw).map_err(|_| invalid()),
    }
}

fn fields(candidate: &Value) -> Result<&[Value], String> {
    candidate
        .get("fields")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(invalid)
}

pub(super) fn project(request: &Value) -> Result<Value, String> {
    let reader = field_str(request, "reader").ok_or_else(invalid)?;
    let sources = request
        .get("sources")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut ordered = Vec::new();
    let mut projected = Map::new();
    let mut replacements = HashMap::new();
    let template = matches!(reader, "model" | "person" | "lines");
    for source in sources {
        if template {
            for field in fields(source)? {
                let name = field_str(field, "name").ok_or_else(invalid)?;
                projected
                    .entry(name)
                    .or_insert_with(|| Value::String(String::new()));
            }
        }
        if let Some(answer) = field_str(source, "answer") {
            ordered.push((source, answer));
        }
    }
    if reader != "inputs" {
        ordered
            .sort_by_key(|(source, _)| source.get("sequence").and_then(Value::as_i64).unwrap_or(0));
    }
    for (source, encoded) in ordered {
        let answer: HashMap<String, &RawValue> =
            serde_json::from_str(encoded).map_err(|_| invalid())?;
        let mut lines = Vec::new();
        for field in fields(source)? {
            let name = field_str(field, "name").ok_or_else(invalid)?;
            let Some(value) = answer.get(name) else {
                continue;
            };
            if reader == "merge" {
                projected.insert(name.to_string(), Value::String(value.get().to_string()));
                continue;
            }
            let kind = field_str(field, "type").ok_or_else(invalid)?;
            let text = answer_text(value, kind, reader)?;
            if template {
                projected.insert(name.to_string(), Value::String(text));
            } else {
                lines.push(format!("{name}: {text}"));
            }
        }
        if reader == "inputs" {
            let key = js_trim(field_str(source, "output").ok_or_else(invalid)?);
            replacements.entry(key).or_insert_with(|| lines.join("\n"));
        }
    }
    match reader {
        "merge" => {
            let mut entries = Vec::with_capacity(projected.len());
            for (name, value) in projected {
                let key = serde_json::to_string(&name).map_err(|_| invalid())?;
                let raw = value.as_str().ok_or_else(invalid)?;
                entries.push(format!("{key}:{raw}"));
            }
            string_result(&format!("{{{}}}", entries.join(",")))
        }
        "inputs" => {
            let inputs = request
                .get("inputs")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let mut results = Vec::with_capacity(inputs.len());
            for item in inputs {
                let text = item.as_str().ok_or_else(invalid)?;
                results.push(replacements.get(text.trim()).map_or(text, String::as_str));
            }
            string_result(&serde_json::to_string(&results).map_err(|_| invalid())?)
        }
        _ if template => {
            let values: Vec<_> = projected.into_iter().collect();
            string_result(&serde_json::to_string(&values).map_err(|_| invalid())?)
        }
        _ => Err(invalid()),
    }
}
