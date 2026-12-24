use serde_json::{Map, Value, json};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut out = Map::new();
    out.insert("value".to_string(), value);
    Ok(Value::Object(out))
}

fn object_of(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
}

fn text_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    input.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn encode_component(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for &byte in value.as_bytes() {
        let keep = byte.is_ascii_alphanumeric()
            || matches!(
                byte,
                b'-' | b'_' | b'.' | b'!' | b'~' | b'*' | b'\'' | b'(' | b')'
            );
        if keep {
            out.push(byte as char);
        } else {
            out.push('%');
            push_hex_upper(byte, &mut out);
        }
    }
    out
}

fn encode_form(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for &byte in value.as_bytes() {
        let keep = byte.is_ascii_alphanumeric() || matches!(byte, b'*' | b'-' | b'.' | b'_');
        if keep {
            out.push(byte as char);
        } else if byte == b' ' {
            out.push('+');
        } else {
            out.push('%');
            push_hex_upper(byte, &mut out);
        }
    }
    out
}

fn push_hex_upper(byte: u8, out: &mut String) {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    out.push(HEX[(byte >> 4) as usize] as char);
    out.push(HEX[(byte & 0x0f) as usize] as char);
}

fn op_telegram_link_url(input: &Map<String, Value>) -> Result<Value, String> {
    let bot_username = text_field(input, "botUsername")?;
    let code = text_field(input, "code")?;
    let place = text_field(input, "place")?;
    let parameter = if place == "group" {
        "startgroup"
    } else {
        "start"
    };
    Ok(Value::String(format!(
        "https://t.me/{}?{}={}",
        encode_component(bot_username),
        parameter,
        encode_form(code)
    )))
}

fn op_is_namespace(input: &Map<String, Value>) -> Result<Value, String> {
    let Some(object) = input.get("value").and_then(Value::as_object) else {
        return Ok(Value::Bool(false));
    };
    if object.get("type").and_then(Value::as_str) != Some("namespace") {
        return Ok(Value::Bool(false));
    }
    if !object.get("name").is_some_and(Value::is_string) {
        return Ok(Value::Bool(false));
    }
    let Some(tools) = object.get("tools").and_then(Value::as_array) else {
        return Ok(Value::Bool(false));
    };
    let valid = tools.iter().all(|tool| {
        tool.as_object().is_some_and(|record| {
            record.get("type").and_then(Value::as_str) == Some("function")
                && record.get("name").is_some_and(Value::is_string)
                && record.get("inputSchema").is_some_and(Value::is_object)
        })
    });
    Ok(Value::Bool(valid))
}

fn op_has_tool_result_shape(input: &Map<String, Value>) -> Result<Value, String> {
    let valid = input.get("value").and_then(Value::as_object).is_some_and(|object| {
        object.get("success").is_some_and(Value::is_boolean)
            && object.get("contentItems").is_some_and(Value::is_array)
    });
    Ok(Value::Bool(valid))
}

fn op_update_agents_summary(input: &Map<String, Value>) -> Result<Value, String> {
    let results = input
        .get("results")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let updated = results
        .iter()
        .filter(|entry| entry.get("ok").and_then(Value::as_bool) == Some(true))
        .count();
    Ok(json!({
        "updated": updated,
        "failed": results.len().saturating_sub(updated),
        "results": results,
    }))
}

fn op_update_agents_validate(input: &Map<String, Value>) -> Result<Value, String> {
    let has_any = [
        "provider",
        "model",
        "reasoningEffort",
        "access",
        "computerUse",
        "notifications",
    ]
    .iter()
    .any(|key| input.get(*key).is_some_and(|value| !value.is_null()));
    if !has_any {
        return Ok(json!({ "ok": false, "error": "At least one setting is required." }));
    }
    let caller_id = text_field(input, "callerId")?;
    let agents = input
        .get("agents")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let exists = agents
        .iter()
        .any(|agent| agent.get("id").and_then(Value::as_str) == Some(caller_id));
    if !exists {
        return Ok(json!({ "ok": false, "error": "The calling agent no longer exists." }));
    }
    let needs_model_check = input
        .get("provider")
        .is_some_and(|value| !value.is_null())
        || input.get("model").is_some_and(|value| !value.is_null());
    Ok(json!({ "ok": true, "needsModelCheck": needs_model_check }))
}

fn op_routine_flow_canvas_payload(input: &Map<String, Value>) -> Result<Value, String> {
    let canvas = input
        .get("canvas")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let routines = canvas
        .get("routines")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?
        .iter()
        .filter_map(|entry| entry.get("routine").and_then(Value::as_object))
        .map(|routine| {
            json!({
                "routineId": routine.get("id").cloned().unwrap_or(Value::Null),
                "name": routine.get("name").cloned().unwrap_or(Value::Null),
                "agentId": routine.get("agentId").cloned().unwrap_or(Value::Null),
                "active": routine.get("active").cloned().unwrap_or(Value::Null),
            })
        })
        .collect::<Vec<_>>();
    let links = canvas
        .get("links")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?
        .iter()
        .filter_map(Value::as_object)
        .map(|link| {
            json!({
                "linkId": link.get("id").cloned().unwrap_or(Value::Null),
                "routineId": link.get("routineId").cloned().unwrap_or(Value::Null),
                "fromAgentId": link.get("fromAgentId").cloned().unwrap_or(Value::Null),
                "toAgentId": link.get("toAgentId").cloned().unwrap_or(Value::Null),
                "instruction": link.get("instruction").cloned().unwrap_or(Value::Null),
            })
        })
        .collect::<Vec<_>>();
    Ok(json!({ "routines": routines, "links": links }))
}

fn op_routine_flow_unknown_agent(input: &Map<String, Value>) -> Result<Value, String> {
    let ids = input
        .get("ids")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let known = input
        .get("agentIds")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    for id in ids {
        let Some(id_text) = id.as_str() else {
            continue;
        };
        if !known.iter().any(|entry| entry.as_str() == Some(id_text)) {
            return Ok(json!({ "error": format!("Unknown agent: {id_text}.") }));
        }
    }
    Ok(Value::Null)
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object_of(&request)?;
    let op = text_field(input, "op")?;
    let suffix = op.strip_prefix("backendLogic.").ok_or_else(invalid)?;
    let value = match suffix {
        "telegramLinkUrl" => op_telegram_link_url(input)?,
        "isNamespace" => op_is_namespace(input)?,
        "hasToolResultShape" => op_has_tool_result_shape(input)?,
        "updateAgentsValidate" => op_update_agents_validate(input)?,
        "updateAgentsSummary" => op_update_agents_summary(input)?,
        "routineFlowCanvasPayload" => op_routine_flow_canvas_payload(input)?,
        "routineFlowUnknownAgent" => op_routine_flow_unknown_agent(input)?,
        _ => return Err(invalid()),
    };
    value_result(value)
}
