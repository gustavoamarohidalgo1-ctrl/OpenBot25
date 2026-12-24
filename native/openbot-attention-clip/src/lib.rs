use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn is_js_space(ch: char) -> bool {
    ch == '\u{feff}' || (ch != '\u{85}' && ch.is_whitespace())
}

fn js_trim(text: &str) -> &str {
    text.trim_matches(is_js_space)
}

fn clip_text_op(request: &Value) -> Result<Value, String> {
    let text = match request.get("text") {
        Some(Value::String(text)) => text.clone(),
        _ => return Err(invalid()),
    };
    let limit = match request.get("limit") {
        Some(Value::Number(number)) => number.as_i64().ok_or_else(invalid)?,
        _ => return Err(invalid()),
    };
    if limit < 0 {
        return Err(invalid());
    }
    let mut result = Map::new();
    result.insert("text".to_string(), Value::String(clip_value(&text, limit)));
    Ok(Value::Object(result))
}

fn clip_value(text: &str, limit: i64) -> String {
    let trimmed = js_trim(text);
    let trimmed_len: i64 = trimmed.chars().map(|ch| ch.len_utf16() as i64).sum();
    if trimmed_len <= limit {
        return trimmed.to_string();
    }
    let mut kept = String::new();
    let mut kept_len: i64 = 0;
    for character in trimmed.chars() {
        let char_len = character.len_utf16() as i64;
        if kept_len + char_len > limit - 1 {
            break;
        }
        kept.push(character);
        kept_len += char_len;
    }
    kept.push('\u{2026}');
    kept
}

fn build_queue_op(request: &Value) -> Result<Value, String> {
    let agents = request.get("agents").and_then(Value::as_array).cloned().unwrap_or_default();
    let prompts = request.get("prompts").and_then(Value::as_array).cloned().unwrap_or_default();
    let approvals = request.get("approvals").and_then(Value::as_array).cloned().unwrap_or_default();
    let takeovers = request.get("takeovers").and_then(Value::as_array).cloned().unwrap_or_default();
    let title_limit = request.get("titleLimit").and_then(Value::as_i64).unwrap_or(0);
    let summary_limit = request.get("summaryLimit").and_then(Value::as_i64).unwrap_or(0);
    let item_limit = request.get("itemLimit").and_then(Value::as_i64).unwrap_or(0);
    let text_of = |record: &Map<String, Value>, key: &str| -> String {
        record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
    };
    let context_of = |agent_id: &str| -> Option<&Value> {
        agents.iter().find(|agent| agent.get("id").and_then(Value::as_str) == Some(agent_id))
    };
    let wait_item = |wait: &Value, kind: &str, prefix: &str, title: &str, summary: &str| -> Value {
        let agent_id = wait.get("agentId").and_then(Value::as_str).unwrap_or("");
        let thread_id = wait.get("threadId").and_then(Value::as_str).unwrap_or("");
        let context = context_of(agent_id);
        let main_thread = context.and_then(|record| record.get("mainThreadId")).and_then(Value::as_str);
        let task = if Some(thread_id) == main_thread {
            None
        } else {
            context
                .and_then(|record| record.get("tasks").and_then(Value::as_array))
                .and_then(|tasks| tasks.iter().find(|task| task.get("threadId").and_then(Value::as_str) == Some(thread_id)))
        };
        let request_id = match wait.get("requestId") {
            Some(Value::String(text)) => text.clone(),
            Some(Value::Number(number)) => number.to_string(),
            _ => String::new(),
        };
        serde_json::json!({
            "id": format!("{prefix}:{agent_id}:{request_id}"),
            "kind": kind,
            "agentId": agent_id,
            "taskId": task.and_then(|found| found.get("id")).cloned().unwrap_or(Value::Null),
            "messageId": Value::Null,
            "title": clip_value(title, title_limit),
            "summary": clip_value(summary, summary_limit),
            "pictures": [],
            "updatedAt": task.and_then(|found| found.get("updatedAt")).cloned().unwrap_or(Value::Null),
        })
    };
    let mut waits: Vec<Value> = Vec::new();
    for prompt in &prompts {
        let Some(record) = prompt.as_object() else {
            continue;
        };
        let agent_id = text_of(record, "agentId");
        if context_of(&agent_id).is_none() {
            continue;
        }
        let (title, summary) = given_text(record).unwrap_or_else(|| prompt_text(record));
        waits.push(wait_item(prompt, "question", "prompt", &title, &summary));
    }
    for approval in &approvals {
        let Some(record) = approval.as_object() else {
            continue;
        };
        let agent_id = text_of(record, "agentId");
        if context_of(&agent_id).is_none() {
            continue;
        }
        let (title, summary) = given_text(record).unwrap_or_else(|| approval_text(record));
        waits.push(wait_item(approval, "approval", "approval", &title, &summary));
    }
    for takeover in &takeovers {
        let Some(record) = takeover.as_object() else {
            continue;
        };
        let agent_id = text_of(record, "agentId");
        if context_of(&agent_id).is_none() {
            continue;
        }
        waits.push(wait_item(takeover, "takeover", "takeover", "", ""));
    }
    let waiting_threads: Vec<String> = prompts
        .iter()
        .chain(approvals.iter())
        .chain(takeovers.iter())
        .filter_map(|pending| pending.as_object())
        .map(|record| format!("{}:{}", text_of(record, "agentId"), text_of(record, "threadId")))
        .collect();
    let mut candidates: Vec<Value> = Vec::new();
    for agent in &agents {
        let Some(tasks) = agent.get("tasks").and_then(Value::as_array) else {
            continue;
        };
        for task in tasks {
            let Some(record) = task.as_object() else {
                continue;
            };
            let finished = record.get("_finished").and_then(Value::as_bool).unwrap_or_else(|| {
                text_of(record, "state") == "idle" && record.get("outcome").is_some_and(|outcome| !outcome.is_null())
            });
            if !finished {
                continue;
            }
            let key = format!("{}:{}", text_of(record, "agentId"), text_of(record, "threadId"));
            if waiting_threads.iter().any(|known| known == &key) {
                continue;
            }
            candidates.push(task.clone());
        }
    }
    candidates.sort_by(|left, right| {
        right
            .get("updatedAt")
            .and_then(Value::as_str)
            .unwrap_or("")
            .cmp(left.get("updatedAt").and_then(Value::as_str).unwrap_or(""))
    });
    let mut threads: Vec<Value> = Vec::new();
    for task in &candidates {
        if waits.len() as i64 + threads.len() as i64 >= item_limit {
            break;
        }
        let Some(record) = task.as_object() else {
            continue;
        };
        if record.get("_unread").and_then(Value::as_bool) != Some(true) {
            continue;
        }
        let failed = record.get("outcome").and_then(Value::as_str) == Some("failed");
        let error_text = match record.get("_errorText").and_then(Value::as_str) {
            Some(text) => text.to_string(),
            None => clip_value(record.get("error").and_then(Value::as_str).unwrap_or(""), summary_limit),
        };
        let reply_text = clip_value(record.get("_replyText").and_then(Value::as_str).unwrap_or(""), summary_limit);
        let summary = if failed && !error_text.is_empty() {
            error_text.to_string()
        } else if !reply_text.is_empty() {
            reply_text.to_string()
        } else {
            clip_value(record.get("progress").and_then(Value::as_str).unwrap_or(""), summary_limit)
        };
        threads.push(serde_json::json!({
            "id": format!("thread:{}", text_of(record, "id")),
            "kind": if failed { "failed" } else { "reply" },
            "agentId": record.get("agentId").cloned().unwrap_or(Value::Null),
            "taskId": record.get("id").cloned().unwrap_or(Value::Null),
            "messageId": record.get("_replyId").cloned().unwrap_or(Value::Null),
            "title": clip_value(&text_of(record, "title"), title_limit),
            "summary": summary,
            "pictures": record.get("_pictures").cloned().unwrap_or(Value::Array(Vec::new())),
            "updatedAt": record.get("updatedAt").cloned().unwrap_or(Value::Null),
        }));
    }
    waits.sort_by(|left, right| {
        right
            .get("updatedAt")
            .and_then(Value::as_str)
            .unwrap_or("")
            .cmp(left.get("updatedAt").and_then(Value::as_str).unwrap_or(""))
    });
    let mut combined = waits;
    combined.extend(threads);
    combined.truncate(item_limit.max(0) as usize);
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(Value::Array(combined).to_string()));
    Ok(Value::Object(result))
}

fn qa_string_result(text: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn qa_text(record: &Map<String, Value>, key: &str) -> String {
    record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn qa_picture_value(attachment: &Map<String, Value>) -> Value {
    let mut out = Map::new();
    out.insert("id".to_string(), attachment.get("id").cloned().unwrap_or(Value::Null));
    out.insert("name".to_string(), attachment.get("name").cloned().unwrap_or(Value::Null));
    out.insert("size".to_string(), attachment.get("size").cloned().unwrap_or(Value::Null));
    out.insert("mimeType".to_string(), attachment.get("mimeType").cloned().unwrap_or(Value::Null));
    out.insert(
        "width".to_string(),
        attachment.get("width").filter(|value| !value.is_null()).cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "height".to_string(),
        attachment.get("height").filter(|value| !value.is_null()).cloned().unwrap_or(Value::Null),
    );
    Value::Object(out)
}

fn qa_op_picture(request: &Value) -> Result<Value, String> {
    let attachment = request.get("attachment").and_then(Value::as_object).cloned().ok_or_else(invalid)?;
    qa_string_result(qa_picture_value(&attachment).to_string())
}

fn qa_op_reply_pictures(request: &Value) -> Result<Value, String> {
    let limit = request.get("limit").and_then(Value::as_i64).unwrap_or(0);
    let mut seen: Vec<String> = Vec::new();
    let mut pictures: Vec<Value> = Vec::new();
    for key in ["own", "generated"] {
        if let Some(Value::Array(items)) = request.get(key) {
            for item in items {
                let Some(record) = item.as_object() else {
                    continue;
                };
                let id = qa_text(record, "id");
                if qa_text(record, "kind") != "image" || seen.contains(&id) {
                    continue;
                }
                seen.push(id);
                pictures.push(qa_picture_value(record));
                if pictures.len() as i64 >= limit {
                    break;
                }
            }
        }
        if pictures.len() as i64 >= limit {
            break;
        }
    }
    qa_string_result(Value::Array(pictures).to_string())
}

fn given_text(record: &Map<String, Value>) -> Option<(String, String)> {
    record.contains_key("_title").then(|| (qa_text(record, "_title"), qa_text(record, "_summary")))
}

fn prompt_text(prompt: &Map<String, Value>) -> (String, String) {
    let first = prompt
        .get("questions")
        .and_then(Value::as_array)
        .and_then(|items| items.first())
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let header = js_trim(&qa_text(&first, "header")).to_string();
    let question = qa_text(&first, "question");
    if header.is_empty() {
        (question, qa_text(&first, "detail"))
    } else {
        (header, question)
    }
}

fn approval_text(approval: &Map<String, Value>) -> (String, String) {
    let command = js_trim(&qa_text(approval, "command")).to_string();
    let reason = js_trim(&qa_text(approval, "reason")).to_string();
    let folder = qa_text(approval, "cwd");
    if command.is_empty() {
        (reason, folder)
    } else if reason.is_empty() {
        (command, folder)
    } else {
        (command, reason)
    }
}

fn title_and_summary((title, summary): (String, String)) -> Result<Value, String> {
    qa_string_result(serde_json::json!({ "title": title, "summary": summary }).to_string())
}

fn qa_op_prompt_text(request: &Value) -> Result<Value, String> {
    let prompt = request.get("prompt").and_then(Value::as_object).cloned().unwrap_or_default();
    title_and_summary(prompt_text(&prompt))
}

fn qa_op_approval_text(request: &Value) -> Result<Value, String> {
    let approval = request.get("approval").and_then(Value::as_object).cloned().unwrap_or_default();
    title_and_summary(approval_text(&approval))
}

fn qa_op_thread_item(request: &Value) -> Result<Value, String> {
    let task = request.get("task").and_then(Value::as_object).cloned().unwrap_or_default();
    let failed = qa_text(&task, "outcome") == "failed";
    let reply = request.get("reply").and_then(Value::as_object).cloned();
    let error_text = request.get("errorText").and_then(Value::as_str).unwrap_or("");
    let reply_text = request.get("replyText").and_then(Value::as_str).unwrap_or("");
    let summary = if failed && !error_text.is_empty() {
        error_text.to_string()
    } else if !reply_text.is_empty() {
        reply_text.to_string()
    } else {
        request.get("progressText").and_then(Value::as_str).unwrap_or("").to_string()
    };
    let mut out = Map::new();
    out.insert("id".to_string(), Value::String(format!("thread:{}", qa_text(&task, "id"))));
    out.insert(
        "kind".to_string(),
        Value::String(if failed { "failed".to_string() } else { "reply".to_string() }),
    );
    out.insert("agentId".to_string(), Value::String(qa_text(&task, "agentId")));
    out.insert("taskId".to_string(), Value::String(qa_text(&task, "id")));
    out.insert(
        "messageId".to_string(),
        reply
            .as_ref()
            .and_then(|record| record.get("id").and_then(Value::as_str).map(|text| text.to_string()))
            .map_or(Value::Null, Value::String),
    );
    out.insert(
        "title".to_string(),
        Value::String(request.get("titleText").and_then(Value::as_str).unwrap_or("").to_string()),
    );
    out.insert("summary".to_string(), Value::String(summary));
    out.insert(
        "pictures".to_string(),
        request.get("pictures").cloned().unwrap_or(Value::Array(Vec::new())),
    );
    out.insert("updatedAt".to_string(), task.get("updatedAt").cloned().unwrap_or(Value::Null));
    qa_string_result(Value::Object(out).to_string())
}

fn qa_op_wait_item(request: &Value) -> Result<Value, String> {
    let wait = request.get("wait").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut out = Map::new();
    out.insert("id".to_string(), Value::String(qa_text(&wait, "id")));
    out.insert("kind".to_string(), wait.get("kind").cloned().unwrap_or(Value::Null));
    out.insert("agentId".to_string(), Value::String(qa_text(&wait, "agentId")));
    out.insert(
        "taskId".to_string(),
        request.get("taskId").and_then(Value::as_str).map_or(Value::Null, |text| Value::String(text.to_string())),
    );
    out.insert("messageId".to_string(), Value::Null);
    out.insert(
        "title".to_string(),
        Value::String(request.get("titleText").and_then(Value::as_str).unwrap_or("").to_string()),
    );
    out.insert(
        "summary".to_string(),
        Value::String(request.get("summaryText").and_then(Value::as_str).unwrap_or("").to_string()),
    );
    out.insert("pictures".to_string(), Value::Array(Vec::new()));
    out.insert(
        "updatedAt".to_string(),
        request.get("updatedAt").filter(|value| !value.is_null()).cloned().unwrap_or(Value::Null),
    );
    qa_string_result(Value::Object(out).to_string())
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "picture" => qa_op_picture(&request),
        "replyPictures" => qa_op_reply_pictures(&request),
        "promptText" => qa_op_prompt_text(&request),
        "approvalText" => qa_op_approval_text(&request),
        "threadItem" => qa_op_thread_item(&request),
        "waitItem" => qa_op_wait_item(&request),
        "clipText" => clip_text_op(&request),
        "buildQueue" => build_queue_op(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_attention_clip_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_attention_clip_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
