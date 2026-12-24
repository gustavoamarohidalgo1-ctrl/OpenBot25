use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn is_js_space(ch: char) -> bool {
    ch == '\u{feff}' || (ch.is_whitespace() && ch != '\u{85}')
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn required_string(request: &Value, field: &str) -> Result<String, String> {
    match request.get(field) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn required_bool(request: &Value, field: &str) -> Result<bool, String> {
    match request.get(field) {
        Some(Value::Bool(flag)) => Ok(*flag),
        _ => Err(invalid()),
    }
}

fn string_list(request: &Value, field: &str) -> Result<Vec<String>, String> {
    match request.get(field) {
        Some(Value::Array(items)) => {
            let mut values: Vec<String> = Vec::new();
            for item in items {
                match item {
                    Value::String(text) => values.push(text.clone()),
                    _ => return Err(invalid()),
                }
            }
            Ok(values)
        }
        _ => Err(invalid()),
    }
}

struct AnswerField {
    name: String,
    kind: String,
    labels: Vec<String>,
    optional: bool,
}

fn fields_of(request: &Value) -> Result<Vec<AnswerField>, String> {
    let items = match request.get("fields") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut fields: Vec<AnswerField> = Vec::new();
    for item in items {
        let Value::Object(record) = item else {
            return Err(invalid());
        };
        let name = match record.get("name") {
            Some(Value::String(text)) => text.clone(),
            _ => return Err(invalid()),
        };
        let kind = match record.get("type") {
            Some(Value::String(text)) => text.clone(),
            _ => return Err(invalid()),
        };
        let labels = string_list(&Value::Object(record.clone()), "labels")?;
        let optional = match record.get("optional") {
            Some(Value::Bool(flag)) => *flag,
            _ => return Err(invalid()),
        };
        fields.push(AnswerField {
            name,
            kind,
            labels,
            optional,
        });
    }
    Ok(fields)
}

fn value_schema(field: &AnswerField) -> Result<Value, String> {
    let mut schema = Map::new();
    match field.kind.as_str() {
        "text" => {
            schema.insert("type".to_string(), Value::String("string".to_string()));
        }
        "number" => {
            schema.insert("type".to_string(), Value::String("number".to_string()));
        }
        "integer" => {
            schema.insert(
                "type".to_string(),
                Value::String("integer".to_string()),
            );
        }
        "yes/no" => {
            schema.insert(
                "type".to_string(),
                Value::String("boolean".to_string()),
            );
        }
        "list" => {
            schema.insert("type".to_string(), Value::String("array".to_string()));
            let mut items = Map::new();
            items.insert("type".to_string(), Value::String("string".to_string()));
            schema.insert("items".to_string(), Value::Object(items));
        }
        "choice" => {
            schema.insert("type".to_string(), Value::String("string".to_string()));
            schema.insert(
                "enum".to_string(),
                Value::Array(field.labels.iter().cloned().map(Value::String).collect()),
            );
        }
        _ => return Err(invalid()),
    }
    Ok(Value::Object(schema))
}

fn answer_schema_op(request: &Value) -> Result<Value, String> {
    let fields = fields_of(request)?;
    let mut properties = Map::new();
    let mut required: Vec<Value> = Vec::new();
    for field in &fields {
        properties.insert(field.name.clone(), value_schema(field)?);
        if !field.optional {
            required.push(Value::String(field.name.clone()));
        }
    }
    let mut result = Map::new();
    result.insert("type".to_string(), Value::String("object".to_string()));
    result.insert("properties".to_string(), Value::Object(properties));
    result.insert("required".to_string(), Value::Array(required));
    result.insert("additionalProperties".to_string(), Value::Bool(false));
    let mut wrapper = Map::new();
    wrapper.insert("schema".to_string(), Value::Object(result));
    Ok(Value::Object(wrapper))
}

fn text_result(text: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("text".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn model_ask_op(request: &Value) -> Result<Value, String> {
    let instruction = required_string(request, "instruction")?;
    text_result(format!(
        "Answer with only one JSON object, with no other text, with these fields:\n{instruction}"
    ))
}

fn agent_ask_op(request: &Value) -> Result<Value, String> {
    let instruction = required_string(request, "instruction")?;
    let tool = required_string(request, "tool")?;
    text_result(format!(
        "Give your answer with the openbot.{tool} tool, as {{\"answer\":{{…}}}}, with these fields:\n{instruction}\nWhen it is not in your tool list, run it with openbot.tool_call. It checks the fields at once; when it tells you a problem, correct the answer and call it again. When you cannot call it, end your reply with the same JSON object."
    ))
}

fn tool_fix_ask_op(request: &Value) -> Result<Value, String> {
    let instruction = required_string(request, "instruction")?;
    let fix_text = required_string(request, "fixText")?;
    let tool = required_string(request, "tool")?;
    text_result(format!(
        "The answer did not fit: {fix_text}. Call {tool} again with the corrected answer, with these fields:\n{instruction}"
    ))
}

fn fix_ask_op(request: &Value) -> Result<Value, String> {
    let instruction = required_string(request, "instruction")?;
    let fix_text = required_string(request, "fixText")?;
    text_result(format!(
        "Your answer did not fit: {fix_text}. Send only the corrected JSON object with these fields:\n{instruction}"
    ))
}

fn problem_names_op(request: &Value) -> Result<Value, String> {
    let names = string_list(request, "names")?;
    text_result(names.join(", "))
}

fn has_typed_op(request: &Value) -> Result<Value, String> {
    let flags = match request.get("builtIns") {
        Some(Value::Array(items)) => items.clone(),
        _ => return Err(invalid()),
    };
    let mut has_typed = false;
    for item in &flags {
        match item {
            Value::Bool(flag) => {
                if !flag {
                    has_typed = true;
                }
            }
            _ => return Err(invalid()),
        }
    }
    let mut result = Map::new();
    result.insert("hasTyped".to_string(), Value::Bool(has_typed));
    Ok(Value::Object(result))
}

fn with_run_spec_op(request: &Value) -> Result<Value, String> {
    let node_kind = required_string(request, "nodeKind")?;
    let run_kind = match request.get("runKind") {
        Some(Value::Null) => None,
        Some(Value::String(text)) => Some(text.clone()),
        _ => return Err(invalid()),
    };
    let answer_field = required_string(request, "answerField")?;
    let spec_present = required_bool(request, "specPresent")?;
    let spec = match request.get("spec") {
        Some(Value::Null) => None,
        Some(value @ (Value::String(_) | Value::Number(_) | Value::Bool(_))) => Some(value.clone()),
        _ => return Err(invalid()),
    };
    let same_kind = run_kind.as_deref() == Some(node_kind.as_str());
    if !same_kind {
        let mut result = Map::new();
        result.insert("kind".to_string(), Value::String("node".to_string()));
        return Ok(Value::Object(result));
    }
    let fields = match request.get("fields") {
        Some(Value::Object(record)) => record.clone(),
        _ => return Err(invalid()),
    };
    let mut next_fields = Map::new();
    for (key, value) in &fields {
        if key != &answer_field {
            next_fields.insert(key.clone(), value.clone());
        }
    }
    if spec_present {
        let Some(spec_value) = spec else {
            return Err(invalid());
        };
        next_fields.insert(answer_field, spec_value);
    }
    let mut result = Map::new();
    result.insert("kind".to_string(), Value::String("fields".to_string()));
    result.insert("fields".to_string(), Value::Object(next_fields));
    Ok(Value::Object(result))
}

fn string_result(text: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn wa_answer_value_schema(request: &Value) -> Result<Value, String> {
    let field = request.get("field").and_then(Value::as_object).cloned().unwrap_or_default();
    let field_type = field.get("type").and_then(Value::as_str).unwrap_or("");
    let mut out = Map::new();
    match field_type {
        "text" => {
            out.insert("type".to_string(), Value::String("string".to_string()));
        }
        "number" => {
            out.insert("type".to_string(), Value::String("number".to_string()));
        }
        "integer" => {
            out.insert("type".to_string(), Value::String("integer".to_string()));
        }
        "yes/no" => {
            out.insert("type".to_string(), Value::String("boolean".to_string()));
        }
        "list" => {
            out.insert("type".to_string(), Value::String("array".to_string()));
            let mut items = Map::new();
            items.insert("type".to_string(), Value::String("string".to_string()));
            out.insert("items".to_string(), Value::Object(items));
        }
        "choice" => {
            out.insert("type".to_string(), Value::String("string".to_string()));
            let labels: Vec<Value> = match field.get("labels") {
                Some(Value::Array(items)) => items.clone(),
                _ => Vec::new(),
            };
            out.insert("enum".to_string(), Value::Array(labels));
        }
        _ => {}
    }
    string_result(Value::Object(out).to_string())
}

fn wa_unwrapped_answer(request: &Value) -> Result<Value, String> {
    let record = request.get("record").and_then(Value::as_object).cloned().unwrap_or_default();
    let fields: Vec<String> = match request.get("fieldNames") {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect(),
        _ => Vec::new(),
    };
    if record.len() == 1 {
        if let Some(wrapped) = record.get("answer").filter(|value| value.is_object()) {
            if !fields.contains(&"answer".to_string()) {
                return string_result(wrapped.to_string());
            }
        }
    }
    string_result(Value::Object(record).to_string())
}

fn wa_op_reader_text(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let reader = record.get("reader").and_then(Value::as_str).unwrap_or("");
    let text = if reader == "model" {
        record.get("modelText").and_then(Value::as_str).unwrap_or("").to_string()
    } else if reader == "lines" {
        match record.get("linesText").and_then(Value::as_str) {
            Some(lines) => lines.to_string(),
            None => record.get("valueText").and_then(Value::as_str).unwrap_or("").to_string(),
        }
    } else {
        record.get("valueText").and_then(Value::as_str).unwrap_or("").to_string()
    };
    string_result(text)
}

fn wa_op_given_answers(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let candidates = record.get("candidates").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut kept: Vec<(i64, Value)> = Vec::new();
    for candidate in &candidates {
        let status = candidate.get("status").and_then(Value::as_str).unwrap_or("");
        let output = candidate.get("output").and_then(Value::as_str).unwrap_or("");
        if status != "done" || output.is_empty() {
            continue;
        }
        let sequence = candidate.get("sequence").and_then(Value::as_i64).unwrap_or(0);
        let mut item = Map::new();
        item.insert(
            "source".to_string(),
            candidate.get("source").cloned().unwrap_or(Value::Null),
        );
        item.insert(
            "answer".to_string(),
            candidate.get("answer").cloned().unwrap_or(Value::Null),
        );
        kept.push((sequence, Value::Object(item)));
    }
    kept.sort_by_key(|(sequence, _)| *sequence);
    let rendered: Vec<Value> = kept.into_iter().map(|(_, item)| item).collect();
    string_result(Value::Array(rendered).to_string())
}

fn wa_op_template_values(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut order: Vec<String> = Vec::new();
    let mut values: Vec<(String, String)> = Vec::new();
    let set_value = |order: &mut Vec<String>, values: &mut Vec<(String, String)>, name: &str, text: &str| {
        if let Some(slot) = values.iter_mut().find(|(existing, _)| existing == name) {
            slot.1 = text.to_string();
        } else {
            order.push(name.to_string());
            values.push((name.to_string(), text.to_string()));
        }
    };
    if let Some(names) = record.get("initialNames").and_then(Value::as_array) {
        for name in names.iter().filter_map(Value::as_str) {
            set_value(&mut order, &mut values, name, "");
        }
    }
    if let Some(entries) = record.get("entries").and_then(Value::as_array) {
        for entry in entries {
            if entry.get("present") != Some(&Value::Bool(true)) {
                continue;
            }
            let name = entry.get("name").and_then(Value::as_str).unwrap_or("");
            let text = entry.get("text").and_then(Value::as_str).unwrap_or("");
            set_value(&mut order, &mut values, name, text);
        }
    }
    let rendered: Vec<Value> = order
        .iter()
        .map(|name| {
            let text = values
                .iter()
                .find(|(existing, _)| existing == name)
                .map(|(_, text)| text.clone())
                .unwrap_or_default();
            Value::Array(vec![Value::String(name.clone()), Value::String(text)])
        })
        .collect();
    string_result(Value::Array(rendered).to_string())
}

fn wa_op_readable_answer_inputs(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let entries = record.get("entries").and_then(Value::as_array).cloned().unwrap_or_default();
    let inputs = record
        .get("inputs")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect::<Vec<String>>())
        .unwrap_or_default();
    if entries.is_empty() {
        return string_result(Value::Array(
            inputs.into_iter().map(Value::String).collect(),
        )
        .to_string());
    }
    let mapped: Vec<Value> = inputs
        .iter()
        .map(|input| {
            let key = js_trim(input);
            let lines = entries.iter().find_map(|entry| {
                if entry.get("key").and_then(Value::as_str) == Some(key) {
                    entry.get("lines").and_then(Value::as_str)
                } else {
                    None
                }
            });
            Value::String(lines.unwrap_or(input.as_str()).to_string())
        })
        .collect();
    string_result(Value::Array(mapped).to_string())
}

fn wa_op_webhook_answer_event(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    if record.get("fieldsEmpty") == Some(&Value::Bool(true)) {
        let mut out = Map::new();
        out.insert(
            "event".to_string(),
            record.get("event").cloned().unwrap_or(Value::Null),
        );
        return string_result(Value::Object(out).to_string());
    }
    let problems = record.get("problems").and_then(Value::as_array).cloned().unwrap_or_default();
    if !problems.is_empty() {
        let mut out = Map::new();
        out.insert("problems".to_string(), Value::Array(problems));
        return string_result(Value::Object(out).to_string());
    }
    let answer = record.get("answer").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut data = Map::new();
    for (name, value) in answer.iter() {
        let copied = match value {
            Value::Array(items) => Value::Array(items.clone()),
            other => other.clone(),
        };
        data.insert(name.clone(), copied);
    }
    let mut event = record.get("event").and_then(Value::as_object).cloned().unwrap_or_default();
    event.insert("data".to_string(), Value::Object(data));
    let mut out = Map::new();
    out.insert("event".to_string(), Value::Object(event));
    string_result(Value::Object(out).to_string())
}

fn wa_op_run_input_problems(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    if record.get("fieldsEmpty") == Some(&Value::Bool(true)) {
        return string_result("[]".to_string());
    }
    if record.get("recordPresent") != Some(&Value::Bool(true)) {
        let joined = record.get("fieldsJoined").and_then(Value::as_str).unwrap_or("");
        let mut problem = Map::new();
        problem.insert("name".to_string(), Value::String(joined.to_string()));
        problem.insert("problem".to_string(), Value::String("json".to_string()));
        return string_result(Value::Array(vec![Value::Object(problem)]).to_string());
    }
    let problems = record.get("problems").cloned().unwrap_or(Value::Array(Vec::new()));
    string_result(problems.to_string())
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "runInputProblems" => wa_op_run_input_problems(&request),
        "givenAnswers" => wa_op_given_answers(&request),
        "templateValues" => wa_op_template_values(&request),
        "readableAnswerInputs" => wa_op_readable_answer_inputs(&request),
        "webhookAnswerEvent" => wa_op_webhook_answer_event(&request),
        "answerValueSchema" => wa_answer_value_schema(&request),
        "unwrappedAnswer" => wa_unwrapped_answer(&request),
        "readerText" => wa_op_reader_text(&request),
        "answerSchema" => answer_schema_op(&request),
        "stepAnswerGap" => {
            let finish = |descriptor: Value| -> Result<Value, String> {
                let mut out = Map::new();
                out.insert("value".to_string(), Value::String(descriptor.to_string()));
                Ok(Value::Object(out))
            };
            if request.get("problemsCount").and_then(Value::as_i64).unwrap_or(0) > 0 {
                let names: Vec<String> = request
                    .get("problemNames")
                    .and_then(Value::as_array)
                    .map(|items| items.iter().filter_map(|item| item.as_str().map(|text| text.to_string())).collect())
                    .unwrap_or_default();
                let mut deduped: Vec<String> = Vec::new();
                for name in names {
                    if !deduped.contains(&name) {
                        deduped.push(name);
                    }
                }
                return finish(serde_json::json!({ "kind": "setup", "names": deduped.join(", ") }));
            }
            let used: Vec<String> = request
                .get("used")
                .and_then(Value::as_array)
                .map(|items| items.iter().filter_map(|item| item.as_str().map(|text| text.to_string())).collect())
                .unwrap_or_default();
            if used.is_empty() {
                return finish(Value::Null);
            }
            let sources = request.get("sources").and_then(Value::as_array).cloned().unwrap_or_default();
            let ended_flags: Vec<bool> = request
                .get("endedFlags")
                .and_then(Value::as_array)
                .map(|items| items.iter().map(|item| item.as_bool() == Some(true)).collect())
                .unwrap_or_default();
            let mut lost: Vec<String> = Vec::new();
            for name in &used {
                let mut giving: Vec<(usize, bool)> = Vec::new();
                for (source_index, source_value) in sources.iter().enumerate() {
                    let Some(source) = source_value.as_object() else {
                        continue;
                    };
                    if let Some(fields) = source.get("fields").and_then(Value::as_array) {
                        if let Some(field) = fields.iter().find_map(Value::as_object) {
                            let _ = field;
                        }
                        for field_value in fields {
                            if let Some(field) = field_value.as_object() {
                                if field.get("name").and_then(Value::as_str) == Some(name.as_str()) {
                                    let optional = field.get("optional").and_then(Value::as_bool) == Some(true);
                                    giving.push((source_index, optional));
                                }
                            }
                        }
                    }
                }
                if !giving.is_empty()
                    && giving.iter().any(|(_, optional)| !optional)
                    && giving
                        .iter()
                        .all(|(source_index, _)| ended_flags.get(*source_index).copied().unwrap_or(false))
                {
                    lost.push(name.clone());
                }
            }
            if lost.is_empty() {
                finish(Value::Null)
            } else {
                finish(serde_json::json!({ "kind": "source", "names": lost.join(", ") }))
            }
        }
        "modelAsk" => model_ask_op(&request),
        "agentAsk" => agent_ask_op(&request),
        "toolFixAsk" => tool_fix_ask_op(&request),
        "fixAsk" => fix_ask_op(&request),
        "problemNames" => problem_names_op(&request),
        "hasTyped" => has_typed_op(&request),
        "withRunSpec" => with_run_spec_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_workflow_answers_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_workflow_answers_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }.to_str().map_err(|_| invalid())?;
        let value: Value = serde_json::from_str(text).map_err(|_| invalid())?;
        match run(value) {
            Ok(result) => Ok(serde_json::json!({ "ok": true, "result": result }).to_string()),
            Err(code) => Ok(serde_json::json!({ "ok": false, "code": code }).to_string()),
        }
    });
    let answer = match caught {
        Ok(Ok(text)) => text,
        Ok(Err(code)) => serde_json::json!({ "ok": false, "code": code }).to_string(),
        Err(_) => serde_json::json!({ "ok": false, "code": "internal" }).to_string(),
    };
    let bytes = answer.as_bytes();
    if bytes.len() + 1 > out_len {
        return 2;
    }
    let target = unsafe { std::slice::from_raw_parts_mut(out as *mut u8, out_len) };
    target[..bytes.len()].copy_from_slice(bytes);
    target[bytes.len()] = 0;
    0
}
