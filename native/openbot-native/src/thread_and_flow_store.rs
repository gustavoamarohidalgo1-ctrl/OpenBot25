use serde_json::{Map, Value};
use std::collections::HashMap;
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

fn copy_branch_messages(request: &Map<String, Value>) -> Result<Vec<Value>, String> {
    let messages = request
        .get("messages")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let files = request
        .get("files")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let new_ids = request
        .get("newIds")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    if new_ids.len() != messages.len() {
        return Err("invalidRequest".to_string());
    }
    let mut file_map: HashMap<String, Value> = HashMap::new();
    for entry in files {
        let pair = entry
            .as_array()
            .ok_or_else(|| "invalidRequest".to_string())?;
        if pair.len() != 2 {
            return Err("invalidRequest".to_string());
        }
        let key = pair[0]
            .as_str()
            .ok_or_else(|| "invalidRequest".to_string())?;
        file_map.insert(key.to_string(), pair[1].clone());
    }
    let mut id_map: HashMap<String, String> = HashMap::new();
    for (message, new_id) in messages.iter().zip(new_ids.iter()) {
        let record = message
            .as_object()
            .ok_or_else(|| "invalidRequest".to_string())?;
        let id = record
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?;
        let replacement = new_id
            .as_str()
            .ok_or_else(|| "invalidRequest".to_string())?;
        id_map.insert(id.to_string(), replacement.to_string());
    }
    let replace_file = |attachment: &Value| -> Result<Value, String> {
        let record = attachment
            .as_object()
            .ok_or_else(|| "invalidRequest".to_string())?;
        let id = record
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?;
        Ok(file_map
            .get(id)
            .cloned()
            .unwrap_or_else(|| attachment.clone()))
    };
    let mut out: Vec<Value> = Vec::with_capacity(messages.len());
    for message in messages {
        let record = message
            .as_object()
            .ok_or_else(|| "invalidRequest".to_string())?;
        let id = record
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| "invalidRequest".to_string())?;
        let mut copy = Map::new();
        for (key, value) in record {
            if !matches!(
                key.as_str(),
                "delivery" | "reaction" | "reactions" | "replyToMessageId"
            ) {
                copy.insert(key.clone(), value.clone());
            }
        }
        copy.insert(
            "id".to_string(),
            Value::String(id_map.get(id).cloned().unwrap_or_else(|| id.to_string())),
        );
        if let Some(reply_to) = record
            .get("replyToMessageId")
            .and_then(Value::as_str)
            .filter(|item| !item.is_empty())
            && let Some(mapped) = id_map.get(reply_to)
        {
            copy.insert("replyToMessageId".to_string(), Value::String(mapped.clone()));
        }
        if let Some(Value::Array(attachments)) = record.get("attachments") {
            let mut mapped = Vec::with_capacity(attachments.len());
            for attachment in attachments {
                mapped.push(replace_file(attachment)?);
            }
            copy.insert("attachments".to_string(), Value::Array(mapped));
        }
        if let Some(voice) = record.get("voiceRecording").filter(|value| !value.is_null()) {
            copy.insert("voiceRecording".to_string(), replace_file(voice)?);
        }
        out.push(Value::Object(copy));
    }
    Ok(out)
}

fn required_string(row: &Map<String, Value>, key: &str) -> Result<String, String> {
    match row.get(key) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err("invalidRequest".to_string()),
    }
}

fn optional_string(row: &Map<String, Value>, key: &str) -> Result<Value, String> {
    match row.get(key) {
        Some(Value::String(text)) => Ok(Value::String(text.clone())),
        Some(Value::Null) => Ok(Value::Null),
        _ => Err("invalidRequest".to_string()),
    }
}

fn string_list(record: &Map<String, Value>, key: &str) -> Result<Vec<String>, String> {
    let items = record
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match item {
            Value::String(text) => out.push(text.clone()),
            _ => return Err("invalidRequest".to_string()),
        }
    }
    Ok(out)
}

fn thread_delete_guard(record: &Map<String, Value>) -> Value {
    let found = record.get("found") == Some(&Value::Bool(true));
    let count = record.get("count").and_then(Value::as_f64).unwrap_or(0.0);
    let proceed = if record.get("mode").and_then(Value::as_str) == Some("count") {
        count > 0.0
    } else {
        found
    };
    let mut inner = Map::new();
    inner.insert("proceed".to_string(), Value::Bool(proceed));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(inner));
    Value::Object(result)
}

fn decode_thread(record: &Map<String, Value>) -> Result<Value, String> {
    let row = row_of(record)?;
    let origins = string_list(record, "origins")?;
    let title_sources = string_list(record, "titleSources")?;
    let outcomes = string_list(record, "outcomes")?;
    let origin = required_string(row, "origin")?;
    let title_source = required_string(row, "title_source")?;
    let outcome = optional_string(row, "outcome")?;
    let source_thread = optional_string(row, "branch_source_thread_id")?;
    let source_message = optional_string(row, "branch_source_message_id")?;
    let through_message = optional_string(row, "branch_through_message_id")?;
    let branch_columns = [&source_thread, &source_message, &through_message]
        .iter()
        .filter(|value| !value.is_null())
        .count();
    if branch_columns != 0 && branch_columns != 3 {
        return Err("invalidRequest".to_string());
    }
    if !origins.contains(&origin) || !title_sources.contains(&title_source) {
        return Err("invalidRequest".to_string());
    }
    if let Value::String(text) = &outcome
        && !outcomes.contains(text)
    {
        return Err("invalidRequest".to_string());
    }
    let branch = if branch_columns == 3 {
        let mut inner = Map::new();
        inner.insert("sourceThreadId".to_string(), source_thread);
        inner.insert("sourceMessageId".to_string(), source_message);
        inner.insert("throughMessageId".to_string(), through_message);
        Value::Object(inner)
    } else {
        Value::Null
    };
    let mut thread = Map::new();
    thread.insert(
        "taskId".to_string(),
        Value::String(required_string(row, "task_id")?),
    );
    thread.insert(
        "agentId".to_string(),
        Value::String(required_string(row, "agent_id")?),
    );
    thread.insert(
        "threadId".to_string(),
        Value::String(required_string(row, "thread_id")?),
    );
    thread.insert("origin".to_string(), Value::String(origin));
    thread.insert(
        "title".to_string(),
        Value::String(required_string(row, "title")?),
    );
    thread.insert("titleSource".to_string(), Value::String(title_source));
    thread.insert("outcome".to_string(), outcome);
    thread.insert("error".to_string(), optional_string(row, "error")?);
    thread.insert(
        "createdAt".to_string(),
        Value::String(required_string(row, "created_at")?),
    );
    thread.insert(
        "updatedAt".to_string(),
        Value::String(required_string(row, "updated_at")?),
    );
    thread.insert("closedAt".to_string(), optional_string(row, "archived_at")?);
    thread.insert("branch".to_string(), branch);
    thread.insert("routineId".to_string(), optional_string(row, "routine_id")?);
    let mut out = Map::new();
    out.insert("thread".to_string(), Value::Object(thread));
    Ok(Value::Object(out))
}

fn js_string(value: Option<&Value>) -> String {
    match value {
        None => "undefined".to_string(),
        Some(Value::Null) => "null".to_string(),
        Some(Value::Bool(flag)) => flag.to_string(),
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| match item {
                Value::Null => String::new(),
                other => js_string(Some(other)),
            })
            .collect::<Vec<String>>()
            .join(","),
        Some(Value::Object(_)) => "[object Object]".to_string(),
    }
}

fn nullable_string(value: Option<&Value>) -> Value {
    match value {
        None | Some(Value::Null) => Value::Null,
        Some(other) => Value::String(js_string(Some(other))),
    }
}

fn js_number(value: Option<&Value>) -> Result<f64, String> {
    match value {
        None => Err("invalidRequest".to_string()),
        Some(Value::Null) => Ok(0.0),
        Some(Value::Bool(flag)) => Ok(if *flag { 1.0 } else { 0.0 }),
        Some(Value::Number(number)) => {
            let parsed = number.as_f64().ok_or_else(|| "invalidRequest".to_string())?;
            if parsed.is_finite() {
                Ok(parsed)
            } else {
                Err("invalidRequest".to_string())
            }
        }
        Some(Value::String(text)) => {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                return Ok(0.0);
            }
            let parsed: f64 = trimmed.parse().map_err(|_| "invalidRequest".to_string())?;
            if parsed.is_finite() {
                Ok(parsed)
            } else {
                Err("invalidRequest".to_string())
            }
        }
        Some(Value::Array(_) | Value::Object(_)) => Err("invalidRequest".to_string()),
    }
}

fn number_value(value: Option<&Value>) -> Result<Value, String> {
    let number = js_number(value)?;
    if number.fract() == 0.0 && number.abs() <= 9_007_199_254_740_992.0 {
        return Ok(Value::Number(serde_json::Number::from(number as i64)));
    }
    serde_json::Number::from_f64(number)
        .map(Value::Number)
        .ok_or_else(|| "invalidRequest".to_string())
}

fn row_of(record: &Map<String, Value>) -> Result<&Map<String, Value>, String> {
    record
        .get("row")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())
}

fn field_string(
    out: &mut Map<String, Value>,
    row: &Map<String, Value>,
    out_key: &str,
    row_key: &str,
) {
    out.insert(
        out_key.to_string(),
        Value::String(js_string(row.get(row_key))),
    );
}

fn decode_link(row: &Map<String, Value>) -> Value {
    let mut out = Map::new();
    field_string(&mut out, row, "id", "link_id");
    field_string(&mut out, row, "routineId", "routine_id");
    field_string(&mut out, row, "fromAgentId", "from_agent_id");
    field_string(&mut out, row, "toAgentId", "to_agent_id");
    field_string(&mut out, row, "instruction", "instruction");
    field_string(&mut out, row, "createdAt", "created_at");
    Value::Object(out)
}

fn decode_step(row: &Map<String, Value>, statuses: &[String]) -> Value {
    let status = match row.get("status") {
        Some(Value::String(text)) if statuses.iter().any(|known| known == text) => text.clone(),
        _ => "failed".to_string(),
    };
    let mut out = Map::new();
    field_string(&mut out, row, "id", "step_id");
    field_string(&mut out, row, "runId", "run_id");
    field_string(&mut out, row, "agentId", "agent_id");
    out.insert(
        "deliveryId".to_string(),
        nullable_string(row.get("delivery_id")),
    );
    field_string(&mut out, row, "input", "input");
    out.insert("output".to_string(), nullable_string(row.get("output")));
    out.insert("status".to_string(), Value::String(status));
    out.insert("error".to_string(), nullable_string(row.get("error")));
    field_string(&mut out, row, "createdAt", "created_at");
    field_string(&mut out, row, "updatedAt", "updated_at");
    Value::Object(out)
}

fn decode_run(row: &Map<String, Value>, sources: &[String], statuses: &[String]) -> Value {
    let kind = match row.get("run_kind") {
        Some(Value::String(text)) if text == "scheduled" => "scheduled",
        _ => "manual",
    };
    let status = match row.get("status") {
        Some(Value::String(text)) if statuses.iter().any(|known| known == text) => text.clone(),
        _ => "failed".to_string(),
    };
    let mut out = Map::new();
    field_string(&mut out, row, "id", "run_id");
    field_string(&mut out, row, "routineId", "routine_id");
    field_string(&mut out, row, "agentId", "agent_id");
    out.insert("kind".to_string(), Value::String(kind.to_string()));
    if let Some(Value::String(text)) = row.get("run_source")
        && sources.iter().any(|known| known == text)
    {
        out.insert("source".to_string(), Value::String(text.clone()));
    }
    field_string(&mut out, row, "routineName", "routine_name");
    field_string(&mut out, row, "scheduledFor", "scheduled_for");
    field_string(&mut out, row, "instruction", "instruction");
    out.insert(
        "deliveryId".to_string(),
        nullable_string(row.get("delivery_id")),
    );
    out.insert("status".to_string(), Value::String(status));
    out.insert("error".to_string(), nullable_string(row.get("error")));
    field_string(&mut out, row, "createdAt", "created_at");
    Value::Object(out)
}

fn connect_problem(record: &Map<String, Value>) -> Value {
    let owner = record
        .get("ownerAgentId")
        .and_then(Value::as_str)
        .unwrap_or("");
    let from = record
        .get("fromAgentId")
        .and_then(Value::as_str)
        .unwrap_or("");
    let to = record
        .get("toAgentId")
        .and_then(Value::as_str)
        .unwrap_or("");
    let links = record
        .get("links")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let problem: Option<&str> = if from == to {
        Some("same-agent")
    } else if to == owner {
        Some("into-owner")
    } else if record.get("fromPresent") != Some(&Value::Bool(true)) {
        Some("not-on-path")
    } else if links.iter().any(|link| {
        link.get("fromAgentId").and_then(Value::as_str) == Some(from)
            && link.get("toAgentId").and_then(Value::as_str) == Some(to)
    }) {
        Some("duplicate")
    } else {
        let mut seen: Vec<String> = Vec::new();
        let mut queue: Vec<String> = vec![to.to_string()];
        let mut head = 0usize;
        let mut found = false;
        while head < queue.len() {
            let next = queue[head].clone();
            head += 1;
            if next == from {
                found = true;
                break;
            }
            if seen.contains(&next) {
                continue;
            }
            seen.push(next.clone());
            for link in links {
                if link.get("fromAgentId").and_then(Value::as_str) == Some(next.as_str())
                    && let Some(target) = link.get("toAgentId").and_then(Value::as_str)
                {
                    queue.push(target.to_string());
                }
            }
        }
        if found { Some("cycle") } else { None }
    };
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        problem
            .map(|text| Value::String(text.to_string()))
            .unwrap_or(Value::Null),
    );
    Value::Object(result)
}

fn flow_depths(record: &Map<String, Value>) -> Value {
    let owner = record
        .get("ownerAgentId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let links = record
        .get("links")
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[]);
    let mut depths: Vec<(String, i64)> = vec![(owner.clone(), 0)];
    let mut queue: Vec<String> = vec![owner];
    let mut head = 0usize;
    while head < queue.len() {
        let next = queue[head].clone();
        head += 1;
        let current = depths
            .iter()
            .find(|(id, _)| *id == next)
            .map(|(_, depth)| *depth)
            .unwrap_or(0);
        for link in links {
            if link.get("fromAgentId").and_then(Value::as_str) != Some(next.as_str()) {
                continue;
            }
            let Some(to) = link.get("toAgentId").and_then(Value::as_str) else {
                continue;
            };
            let existing = depths
                .iter()
                .find(|(id, _)| id == to)
                .map(|(_, depth)| *depth)
                .unwrap_or(-1);
            if existing > current {
                continue;
            }
            if let Some(slot) = depths.iter_mut().find(|(id, _)| id == to) {
                slot.1 = current + 1;
            } else {
                depths.push((to.to_string(), current + 1));
            }
            queue.push(to.to_string());
        }
    }
    let rendered: Vec<Value> = depths
        .into_iter()
        .map(|(id, depth)| Value::Array(vec![Value::String(id), Value::from(depth)]))
        .collect();
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        Value::String(Value::Array(rendered).to_string()),
    );
    Value::Object(result)
}

fn run_request(request: Value) -> Result<Value, String> {
    let record = request
        .as_object()
        .ok_or_else(|| "invalidRequest".to_string())?;
    match record.get("op").and_then(Value::as_str) {
        Some("copyBranchMessages") => {
            let mut result = Map::new();
            result.insert(
                "messages".to_string(),
                Value::Array(copy_branch_messages(record)?),
            );
            Ok(Value::Object(result))
        }
        Some("threadDeleteGuard") => Ok(thread_delete_guard(record)),
        Some("thread") => decode_thread(record),
        Some("routineFlowConnectProblem") => Ok(connect_problem(record)),
        Some("routineFlowDepths") => Ok(flow_depths(record)),
        Some("link") => {
            let row = row_of(record)?;
            let mut out = Map::new();
            out.insert("link".to_string(), decode_link(row));
            Ok(Value::Object(out))
        }
        Some("step") => {
            let row = row_of(record)?;
            let statuses = string_list(record, "statuses")?;
            let mut out = Map::new();
            out.insert("step".to_string(), decode_step(row, &statuses));
            Ok(Value::Object(out))
        }
        Some("run") => {
            let row = row_of(record)?;
            let sources = string_list(record, "sources")?;
            let statuses = string_list(record, "statuses")?;
            let mut out = Map::new();
            out.insert("run".to_string(), decode_run(row, &sources, &statuses));
            Ok(Value::Object(out))
        }
        Some("position") => {
            let row = row_of(record)?;
            let mut out = Map::new();
            out.insert(
                "nodeKey".to_string(),
                Value::String(js_string(row.get("node_key"))),
            );
            out.insert("x".to_string(), number_value(row.get("x"))?);
            out.insert("y".to_string(), number_value(row.get("y"))?);
            Ok(Value::Object(out))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_thread_and_flow_store_v1(
    input: *const c_char,
) -> *mut c_char {
    if input.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| {
        let text = unsafe { CStr::from_ptr(input) }.to_str().ok()?;
        let request: Value = serde_json::from_str(text).ok()?;
        let response = match run_request(request) {
            Ok(result) => serde_json::json!({ "ok": true, "result": result }).to_string(),
            Err(code) => serde_json::json!({ "ok": false, "code": code }).to_string(),
        };
        CString::new(response).ok().map(CString::into_raw)
    });
    caught.ok().flatten().unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::run_request;
    use serde_json::json;

    #[test]
    fn copies_branch_messages_and_remaps_ids_and_files() {
        let result = run_request(json!({
            "op": "copyBranchMessages",
            "messages": [
                {
                    "id": "m1",
                    "text": "hola 🚀",
                    "delivery": "sent",
                    "reaction": "👍",
                    "attachments": [{ "id": "f1", "name": "a.png" }]
                },
                {
                    "id": "m2",
                    "replyToMessageId": "m1",
                    "voiceRecording": { "id": "f2", "name": "v.ogg" }
                }
            ],
            "files": [
                ["f1", { "id": "f1-new", "name": "a-copy.png" }],
                ["f2", { "id": "f2-new", "name": "v-copy.ogg" }]
            ],
            "newIds": ["m1-new", "m2-new"]
        }))
        .expect("copyBranchMessages");
        let messages = result["messages"].as_array().expect("messages");
        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0]["id"], "m1-new");
        assert!(messages[0].get("delivery").is_none());
        assert!(messages[0].get("reaction").is_none());
        assert_eq!(messages[0]["attachments"][0]["id"], "f1-new");
        assert_eq!(messages[1]["id"], "m2-new");
        assert_eq!(messages[1]["replyToMessageId"], "m1-new");
        assert_eq!(messages[1]["voiceRecording"]["id"], "f2-new");
    }

    #[test]
    fn decodes_agent_thread_and_delete_guard() {
        let guard_found = run_request(json!({
            "op": "threadDeleteGuard",
            "mode": "found",
            "found": true,
            "count": 0
        }))
        .expect("guard found");
        assert_eq!(guard_found["value"]["proceed"], true);

        let guard_count = run_request(json!({
            "op": "threadDeleteGuard",
            "mode": "count",
            "found": false,
            "count": 0
        }))
        .expect("guard count");
        assert_eq!(guard_count["value"]["proceed"], false);

        let thread = run_request(json!({
            "op": "thread",
            "origins": ["user", "agent"],
            "titleSources": ["auto", "agent", "user"],
            "outcomes": ["completed", "failed"],
            "row": {
                "task_id": "t1",
                "agent_id": "a1",
                "thread_id": "th1",
                "origin": "user",
                "title": "Diseño ✨",
                "title_source": "user",
                "outcome": "completed",
                "error": null,
                "created_at": "2026-01-01T00:00:00Z",
                "updated_at": "2026-01-01T00:01:00Z",
                "archived_at": null,
                "branch_source_thread_id": "th0",
                "branch_source_message_id": "m0",
                "branch_through_message_id": "m9",
                "routine_id": null
            }
        }))
        .expect("thread");
        assert_eq!(thread["thread"]["title"], "Diseño ✨");
        assert_eq!(thread["thread"]["branch"]["sourceThreadId"], "th0");
    }

    #[test]
    fn decodes_routine_flow_rows_and_graph() {
        let link = run_request(json!({
            "op": "link",
            "row": {
                "link_id": "l1",
                "routine_id": "r1",
                "from_agent_id": "a1",
                "to_agent_id": "a2",
                "instruction": "Revisar café",
                "created_at": "2026-01-01T00:00:00Z"
            }
        }))
        .expect("link");
        assert_eq!(link["link"]["instruction"], "Revisar café");

        let pos = run_request(json!({
            "op": "position",
            "row": { "node_key": "agent:a1", "x": 120.0, "y": "45.5" }
        }))
        .expect("position");
        assert_eq!(pos["nodeKey"], "agent:a1");
        assert_eq!(pos["x"], 120);
        assert_eq!(pos["y"], 45.5);

        let step = run_request(json!({
            "op": "step",
            "statuses": ["pending", "completed", "failed"],
            "row": {
                "step_id": "s1",
                "run_id": "run1",
                "agent_id": "a1",
                "delivery_id": null,
                "input": "in",
                "output": "out",
                "status": "unknown",
                "error": null,
                "created_at": "t1",
                "updated_at": "t2"
            }
        }))
        .expect("step");
        assert_eq!(step["step"]["status"], "failed");

        let run = run_request(json!({
            "op": "run",
            "sources": ["manual", "webhook"],
            "statuses": ["running", "completed", "failed"],
            "row": {
                "run_id": "run1",
                "routine_id": "r1",
                "agent_id": "a1",
                "run_kind": "scheduled",
                "run_source": "webhook",
                "routine_name": "Diaria",
                "scheduled_for": "2026-01-01",
                "instruction": "go",
                "delivery_id": null,
                "status": "completed",
                "error": null,
                "created_at": "t1"
            }
        }))
        .expect("run");
        assert_eq!(run["run"]["kind"], "scheduled");
        assert_eq!(run["run"]["source"], "webhook");

        let depths = run_request(json!({
            "op": "routineFlowDepths",
            "ownerAgentId": "a1",
            "links": [
                { "fromAgentId": "a1", "toAgentId": "a2" },
                { "fromAgentId": "a2", "toAgentId": "a3" }
            ]
        }))
        .expect("depths");
        assert_eq!(depths["value"], r#"[["a1",0],["a2",1],["a3",2]]"#);

        let cycle = run_request(json!({
            "op": "routineFlowConnectProblem",
            "ownerAgentId": "a1",
            "fromAgentId": "a3",
            "toAgentId": "a2",
            "fromPresent": true,
            "links": [
                { "fromAgentId": "a1", "toAgentId": "a2" },
                { "fromAgentId": "a2", "toAgentId": "a3" }
            ]
        }))
        .expect("cycle");
        assert_eq!(cycle["value"], "cycle");
    }
}
