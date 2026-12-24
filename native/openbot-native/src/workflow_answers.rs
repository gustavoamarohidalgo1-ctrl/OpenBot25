use serde_json::{Map, Value, json};
use std::ffi::{CStr, CString, c_char};
use std::panic::catch_unwind;
use std::ptr;

fn value_schema(kind: &str, labels: &[Value]) -> Option<Value> {
    let mut schema = Map::new();
    match kind {
        "text" => {
            schema.insert("type".to_string(), Value::String("string".to_string()));
        }
        "number" => {
            schema.insert("type".to_string(), Value::String("number".to_string()));
        }
        "integer" => {
            schema.insert("type".to_string(), Value::String("integer".to_string()));
        }
        "yes/no" => {
            schema.insert("type".to_string(), Value::String("boolean".to_string()));
        }
        "list" => {
            schema.insert("type".to_string(), Value::String("array".to_string()));
            schema.insert("items".to_string(), json!({ "type": "string" }));
        }
        "choice" => {
            let mut enum_values = Vec::with_capacity(labels.len());
            for label in labels {
                enum_values.push(Value::String(label.as_str()?.to_string()));
            }
            schema.insert("type".to_string(), Value::String("string".to_string()));
            schema.insert("enum".to_string(), Value::Array(enum_values));
        }
        _ => return None,
    }
    Some(Value::Object(schema))
}

fn run_answer_schema(request: &Value) -> Option<Value> {
    let fields = request.get("fields")?.as_array()?;
    let mut properties = Map::new();
    let mut required = Vec::new();
    for item in fields {
        let record = item.as_object()?;
        let name = record.get("name")?.as_str()?;
        let kind = record.get("type")?.as_str()?;
        let labels = record.get("labels")?.as_array()?;
        let optional = record.get("optional")?.as_bool()?;
        properties.insert(name.to_string(), value_schema(kind, labels)?);
        if !optional {
            required.push(Value::String(name.to_string()));
        }
    }
    Some(json!({
        "schema": {
            "type": "object",
            "properties": Value::Object(properties),
            "required": Value::Array(required),
            "additionalProperties": false
        }
    }))
}

fn run_with_run_spec(request: &Value) -> Option<Value> {
    let node_kind = request.get("nodeKind")?.as_str()?;
    let run_kind = match request.get("runKind")? {
        Value::Null => None,
        Value::String(text) => Some(text.as_str()),
        _ => return None,
    };
    let answer_field = request.get("answerField")?.as_str()?;
    let spec_present = request.get("specPresent")?.as_bool()?;
    let spec = match request.get("spec")? {
        Value::Null => None,
        value @ (Value::String(_) | Value::Number(_) | Value::Bool(_)) => Some(value.clone()),
        _ => return None,
    };
    if run_kind != Some(node_kind) {
        return Some(json!({ "kind": "node" }));
    }
    let fields = request.get("fields")?.as_object()?;
    let mut next_fields = Map::new();
    for (key, value) in fields {
        if key != answer_field {
            next_fields.insert(key.clone(), value.clone());
        }
    }
    if spec_present {
        next_fields.insert(answer_field.to_string(), spec?);
    }
    Some(json!({ "kind": "fields", "fields": Value::Object(next_fields) }))
}

fn handle(request: &Value) -> Option<Value> {
    match request.get("op")?.as_str()? {
        "answerSchema" => run_answer_schema(request),
        "modelAsk" => {
            let instruction = request.get("instruction")?.as_str()?;
            Some(json!({
                "text": format!(
                    "Answer with only one JSON object, with no other text, with these fields:\n{instruction}"
                )
            }))
        }
        "agentAsk" => {
            let instruction = request.get("instruction")?.as_str()?;
            let tool = request.get("tool")?.as_str()?;
            Some(json!({
                "text": format!(
                    "Give your answer with the openbot.{tool} tool, as {{\"answer\":{{…}}}}, with these fields:\n{instruction}\nWhen it is not in your tool list, run it with openbot.tool_call. It checks the fields at once; when it tells you a problem, correct the answer and call it again. When you cannot call it, end your reply with the same JSON object."
                )
            }))
        }
        "toolFixAsk" => {
            let instruction = request.get("instruction")?.as_str()?;
            let fix_text = request.get("fixText")?.as_str()?;
            let tool = request.get("tool")?.as_str()?;
            Some(json!({
                "text": format!(
                    "The answer did not fit: {fix_text}. Call {tool} again with the corrected answer, with these fields:\n{instruction}"
                )
            }))
        }
        "withRunSpec" => run_with_run_spec(request),
        _ => None,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_workflow_answers_v1(input: *const c_char) -> *mut c_char {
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
    fn builds_strict_json_schema_for_workflow_answer_fields() {
        let response = handle(&json!({
            "op": "answerSchema",
            "fields": [
                { "name": "summary", "type": "text", "labels": [], "optional": false },
                { "name": "priority", "type": "choice", "labels": ["low", "high"], "optional": true }
            ]
        }))
        .unwrap();
        assert_eq!(response["schema"]["required"], json!(["summary"]));
        assert_eq!(response["schema"]["additionalProperties"], false);
        assert_eq!(response["schema"]["properties"]["priority"]["enum"], json!(["low", "high"]));
    }

    #[test]
    fn formats_model_agent_and_fix_prompts() {
        let model = handle(&json!({ "op": "modelAsk", "instruction": "title: text" })).unwrap();
        assert!(model["text"].as_str().unwrap().contains("Answer with only one JSON object"));
        let fix = handle(&json!({
            "op": "toolFixAsk",
            "instruction": "count: integer",
            "fixText": "missing count",
            "tool": "workflow_answer"
        }))
        .unwrap();
        assert!(fix["text"].as_str().unwrap().contains("Call workflow_answer again"));
    }

    #[test]
    fn updates_or_removes_answer_spec_on_matching_run_node() {
        let updated = handle(&json!({
            "op": "withRunSpec",
            "nodeKind": "agent",
            "runKind": "agent",
            "answerField": "answer",
            "specPresent": true,
            "spec": "status: yes/no",
            "fields": { "prompt": "hi", "answer": "old" }
        }))
        .unwrap();
        assert_eq!(updated["kind"], "fields");
        assert_eq!(updated["fields"]["answer"], "status: yes/no");
        assert_eq!(updated["fields"]["prompt"], "hi");
    }
}
