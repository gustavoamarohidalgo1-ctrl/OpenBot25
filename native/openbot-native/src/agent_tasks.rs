use serde_json::{Map, Value, json};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn is_js_space(ch: char) -> bool {
    matches!(
        ch,
        '\t' | '\n'
            | '\u{000B}'
            | '\u{000C}'
            | '\r'
            | ' '
            | '\u{00A0}'
            | '\u{1680}'
            | '\u{2000}'..='\u{200A}'
            | '\u{2028}'
            | '\u{2029}'
            | '\u{202F}'
            | '\u{205F}'
            | '\u{3000}'
            | '\u{FEFF}'
    )
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

fn utf16_len(text: &str) -> usize {
    text.encode_utf16().count()
}

fn slice_utf16(text: &str, limit: usize) -> Result<String, String> {
    let units: Vec<u16> = text.encode_utf16().take(limit).collect();
    let decoded: Result<String, _> = std::char::decode_utf16(units.iter().copied()).collect();
    decoded.map_err(|_| invalid())
}

fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn field_bool(value: &Value, key: &str) -> Option<bool> {
    value.get(key).and_then(Value::as_bool)
}

fn field_num(value: &Value, key: &str) -> Option<f64> {
    value.get(key).and_then(Value::as_f64)
}

fn string_result(value: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(value));
    Ok(Value::Object(result))
}

fn nullable_string_result(value: Option<String>) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value.map_or(Value::Null, Value::String));
    Ok(Value::Object(result))
}

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn tool_result(payload: Map<String, Value>) -> Result<Value, String> {
    let text = serde_json::to_string(&Value::Object(payload)).map_err(|_| invalid())?;
    let mut item = Map::new();
    item.insert("type".to_string(), Value::String("inputText".to_string()));
    item.insert("text".to_string(), Value::String(text));
    let mut result = Map::new();
    result.insert("success".to_string(), Value::Bool(true));
    result.insert("contentItems".to_string(), Value::Array(vec![Value::Object(item)]));
    Ok(Value::Object(result))
}

fn run_pages(request: &Value) -> Result<Value, String> {
    let messages = request
        .get("messages")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut start = 0usize;
    for (index, message) in messages.iter().enumerate() {
        if matches!(field_str(message, "author"), Some("user") | Some("agent")) {
            start = index + 1;
        }
    }
    let mut order: Vec<String> = Vec::new();
    let mut chosen: Vec<usize> = Vec::new();
    for (index, message) in messages.iter().enumerate().skip(start) {
        if !field_bool(message, "isVisual").unwrap_or(false) {
            continue;
        }
        let text = field_str(message, "text").ok_or_else(invalid)?;
        match order.iter().position(|seen| seen == text) {
            Some(position) => chosen[position] = index,
            None => {
                order.push(text.to_string());
                chosen.push(index);
            }
        }
    }
    let mut result = Map::new();
    result.insert(
        "indices".to_string(),
        Value::Array(chosen.into_iter().map(|index| Value::from(index as u64)).collect()),
    );
    Ok(Value::Object(result))
}

fn branch_files(request: &Value) -> Result<Value, String> {
    let messages = request
        .get("messages")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut out = Vec::new();
    for message in messages {
        if let Some(Value::Array(attachments)) = message.get("attachments") {
            out.extend(attachments.iter().cloned());
        }
        if field_bool(message, "hasVoice").unwrap_or(false)
            && let Some(voice) = message.get("voice")
        {
            out.push(voice.clone());
        }
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Array(out));
    Ok(Value::Object(result))
}

fn branch_title(request: &Value) -> Result<Value, String> {
    let source_title = field_str(request, "sourceTitle").ok_or_else(invalid)?;
    let titles = request
        .get("titles")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let limit = field_num(request, "titleLimit").ok_or_else(invalid)?;
    let room = limit - 6.0;
    let room_usize = if room > 0.0 { room as usize } else { 0 };
    let root = if (utf16_len(source_title) as f64) > room {
        format!("{}\u{2026}", slice_utf16(source_title, room_usize.saturating_sub(1))?)
    } else {
        source_title.to_string()
    };
    let prefix = format!("{root} #");
    let mut last: i64 = 1;
    for title in titles.iter().filter_map(Value::as_str) {
        let Some(number) = title.strip_prefix(&prefix) else {
            continue;
        };
        if !number.is_empty()
            && number.len() <= 4
            && number.bytes().all(|byte| byte.is_ascii_digit())
            && let Ok(parsed) = number.parse::<i64>()
        {
            last = last.max(parsed);
        }
    }
    string_result(format!("{prefix}{}", last + 1))
}

fn started_result(request: &Value) -> Result<Value, String> {
    let task_id = field_str(request, "taskId").ok_or_else(invalid)?;
    let title = field_str(request, "title").ok_or_else(invalid)?;
    let waiting = request
        .get("waiting")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let note = "The task runs in its own conversation beside this chat, and the user can follow it in its tab. When its turn ends, OpenBot sends its final answer to your main chat as a task report. Start the other independent tasks now, do the quick parts yourself, tell the user in one sentence what runs, and end your turn. Do not wait for the task or read it to check progress.";
    let note = if waiting.is_empty() {
        note.to_string()
    } else {
        let names: Vec<String> = waiting
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_string)
            .collect();
        format!(
            "{note} {} still wait for the result of their request: OpenBot sends them your answer to the task report as your reply. Do not send them a status or a result now.",
            names.join(", ")
        )
    };
    let mut payload = Map::new();
    payload.insert("taskId".to_string(), Value::String(task_id.to_string()));
    payload.insert("title".to_string(), Value::String(title.to_string()));
    payload.insert("note".to_string(), Value::String(note));
    tool_result(payload)
}

fn messaged_result(request: &Value) -> Result<Value, String> {
    let task_id = field_str(request, "taskId").ok_or_else(invalid)?;
    let title = field_str(request, "title").ok_or_else(invalid)?;
    let running = field_bool(request, "running").unwrap_or(false);
    let mut payload = Map::new();
    payload.insert("taskId".to_string(), Value::String(task_id.to_string()));
    payload.insert("title".to_string(), Value::String(title.to_string()));
    payload.insert(
        "state".to_string(),
        Value::String(
            if running {
                "queued after the current turn of the task"
            } else {
                "sent"
            }
            .to_string(),
        ),
    );
    payload.insert(
        "note".to_string(),
        Value::String(
            "The task answers in its own conversation, and OpenBot sends that answer to your main chat as a task report. Continue with other work or end your turn."
                .to_string(),
        ),
    );
    tool_result(payload)
}

fn cut_answer(answer: &str, limit: usize, cut_mark: &str) -> Result<String, String> {
    if utf16_len(answer) <= limit {
        Ok(answer.to_string())
    } else {
        Ok(format!("{}\n{cut_mark}", slice_utf16(answer, limit)?))
    }
}

fn task_report(request: &Value) -> Result<Value, String> {
    let title = field_str(request, "title").ok_or_else(invalid)?;
    let status = field_str(request, "status").unwrap_or("");
    let answer_limit = field_num(request, "answerLimit").ok_or_else(invalid)? as usize;
    let error_limit = field_num(request, "errorLimit").ok_or_else(invalid)? as usize;
    let cut_mark = field_str(request, "cutMark").ok_or_else(invalid)?;
    let trimmed = field_str(request, "answer").map(js_trim);
    if let Some(trimmed) = trimmed
        && !trimmed.is_empty()
    {
        return string_result(cut_answer(trimmed, answer_limit, cut_mark)?);
    }
    let error = field_str(request, "error");
    if status == "failed"
        && let Some(error) = error.filter(|text| !text.is_empty())
    {
        return string_result(slice_utf16(error, error_limit)?);
    }
    string_result(title.to_string())
}

fn public_hold(request: &Value) -> Result<Value, String> {
    let reason = field_str(request, "reason");
    let value = match reason {
        None | Some("providers-not-ready" | "provider-start") => None,
        Some("task-limit") => Some("task-limit"),
        Some("agent-client-changing" | "provider-cli-replaced" | "endpoint-reload") => Some("agent-restarting"),
        Some("usage-limit") => Some("usage-limit"),
        Some("machine") => Some("server-busy"),
        Some("one-turn") => Some("one-turn"),
        Some("sign-in") => Some("sign-in"),
        Some(_) => Some("agent-busy"),
    };
    nullable_string_result(value.map(str::to_string))
}

fn rows<'a>(value: &'a Value, field: &str) -> Result<&'a [Value], String> {
    value.get(field).and_then(Value::as_array).map(Vec::as_slice).ok_or_else(invalid)
}

fn count(request: &Value, key: &str) -> Result<usize, String> {
    request.get(key).and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok()).ok_or_else(invalid)
}

fn started(origin: Option<&str>, routine_absent: bool, branch_absent: bool) -> bool {
    origin == Some("agent") && routine_absent && branch_absent
}

fn admission(request: &Value) -> Result<Value, String> {
    let open = rows(request, "open")?;
    let limit = count(request, "limit")?;
    let unfinished_limit = count(request, "unfinishedLimit")?;
    let open_count = count(request, "openCount")?;
    let starting = field_bool(request, "starting").ok_or_else(invalid)?;
    let running = field_bool(request, "running").ok_or_else(invalid)?;
    let reopening = field_bool(request, "reopening").ok_or_else(invalid)?;
    let decision = |action: &str, archive: Vec<&str>| json!({"value":{"action":action, "archive":archive}});
    let mut unfinished = 0;
    let mut idle = Vec::new();
    for row in open {
        if !row["routineId"].is_null() {
            continue;
        }
        if !field_bool(row, "finished").ok_or_else(invalid)? {
            unfinished += 1;
        } else if starting && started(field_str(row, "origin"), true, row["branch"].is_null())
            && field_bool(row, "held") == Some(false)
            && field_bool(row, "userWritten") == Some(false) {
            idle.push((field_str(row,"updatedAt").ok_or_else(invalid)?, field_str(row,"taskId").ok_or_else(invalid)?));
        }
    }
    if !running && unfinished >= unfinished_limit {
        return Ok(decision("unfinished", Vec::new()));
    }
    if !starting {
        let action = if reopening && open_count >= limit {
            "full"
        } else if reopening {
            "reopen"
        } else {
            "message"
        };
        return Ok(decision(action, Vec::new()));
    }
    let places = (open.len() + 2).saturating_sub(limit);
    idle.sort_by_key(|(updated,_)| *updated);
    let archive: Vec<_> = idle.into_iter().take(places).map(|(_,id)| id).collect();
    if open.len() - archive.len() >= limit {
        return Ok(decision("full", Vec::new()));
    }
    Ok(decision("start", archive))
}

fn public_tasks(request: &Value) -> Result<Value, String> {
    let preview = count(request, "preview")?;
    let mut replies: std::collections::HashMap<&str, Vec<Value>> = std::collections::HashMap::new();
    for reply in rows(request, "awaited")? {
        if let Some(task_id) = field_str(reply, "taskId") {
            replies.entry(task_id).or_default().push(json!({
                "messageId":reply["messageId"],"recipientAgentId":reply["recipientAgentId"],"status":reply["status"],
            }));
        }
    }
    let tasks = rows(request, "tasks")?;
    let mut items = Vec::with_capacity(tasks.len());
    for row in tasks {
        let task = &row["task"];
        let id = field_str(task, "taskId").ok_or_else(invalid)?;
        let closed = !task["closedAt"].is_null();
        let turn = if closed {None} else {field_str(row, "activeTurnId")};
        let mut queued = Vec::new();
        if !closed {
            for message in rows(row, "queued")? {
                let text = field_str(message, "text").ok_or_else(invalid)?;
                queued.push(json!({
                    "deliveryId":message["deliveryId"],"createdAt":message["createdAt"],
                    "text":slice_utf16(text,preview)?,
                }));
            }
        }
        let state = if closed {
            "closed"
        } else if turn.is_some() || field_bool(row, "active") == Some(true) {
            "running"
        } else if queued.is_empty() {
            "idle"
        } else {
            "queued"
        };
        let awaited = if closed { Vec::new() } else { replies.remove(id).unwrap_or_default() };
        let error = if field_str(task, "outcome") == Some("failed") {field_str(task, "error")} else {None};
        items.push(json!({
            "id":id, "agentId":task["agentId"], "threadId":task["threadId"], "origin":task["origin"],
            "title":task["title"],"state":state,"outcome":task["outcome"],"hold":null,"activeTurnId":turn,
            "progress":null,"error":error,"queuedMessages":queued,"awaitedReplies":awaited,
            "createdAt":task["createdAt"],"updatedAt":task["updatedAt"],"closedAt":task["closedAt"],
            "branch":row["branch"],"routineId":task["routineId"],
        }));
    }
    let mut result = Map::new();
    result.insert("value".into(), Value::Array(items));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "admission" => admission(&request),
        "publicTasks" => public_tasks(&request),
        "runPages" => run_pages(&request),
        "branchFiles" => branch_files(&request),
        "branchTitle" => branch_title(&request),
        "startedResult" => started_result(&request),
        "messagedResult" => messaged_result(&request),
        "isStartedTask" => bool_result(started(
            field_str(&request,"origin"),
            field_bool(&request,"routineIdIsNull").unwrap_or(false),
            field_bool(&request,"branchIsNull").unwrap_or(false),
        )),
        "taskReportText" => task_report(&request),
        "firstLine" => {
            let text = field_str(&request, "text").ok_or_else(invalid)?;
            let line = text
                .split('\n')
                .map(js_trim)
                .find(|part| !part.is_empty())
                .unwrap_or("");
            string_result(line.to_string())
        }
        "publicHold" => public_hold(&request),
        "previewText" => {
            let text = field_str(&request, "text").ok_or_else(invalid)?;
            let limit = field_num(&request, "limit").ok_or_else(invalid)?;
            if !limit.is_finite() || limit < 0.0 {
                return Err(invalid());
            }
            string_result(slice_utf16(text, limit as usize)?)
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_agent_tasks_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| {
        let text = unsafe { CStr::from_ptr(input) }.to_str().ok()?;
        let request: Value = serde_json::from_str(text).ok()?;
        let response = match run(request) {
            Ok(result) => serde_json::json!({ "ok": true, "result": result }).to_string(),
            Err(code) => serde_json::json!({ "ok": false, "code": code }).to_string(),
        };
        CString::new(response).ok().map(CString::into_raw)
    });
    caught.ok().flatten().unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::run;
    use serde_json::json;

    #[test]
    fn handles_agent_tasks_first_line_and_branch_title() {
        let line = run(json!({ "op": "firstLine", "text": "  Hola café\nSegunda línea" })).expect("firstLine");
        assert_eq!(line["value"], "Hola café");

        let title = run(json!({
            "op": "branchTitle",
            "sourceTitle": "Diseño",
            "titles": ["Diseño", "Diseño #2"],
            "titleLimit": 80
        }))
        .expect("branchTitle");
        assert_eq!(title["value"], "Diseño #3");
    }
}
