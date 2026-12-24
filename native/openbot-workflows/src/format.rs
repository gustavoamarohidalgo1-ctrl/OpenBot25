use crate::support::{count, flag, invalid, object, opt_text, text, trim_js};
use serde_json::{Value, json};

pub fn idempotency_key(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let kind = text(object, "kind")?;
    let key = match kind {
        "manual" => format!("manual:{}", text(object, "requestId")?),
        "retry" => format!("retry:{}", text(object, "requestId")?),
        "schedule" => format!(
            "workflow:{}:{}",
            text(object, "nodeId")?,
            text(object, "scheduledFor")?
        ),
        "webhook" => format!(
            "webhook:{}:{}",
            text(object, "nodeId")?,
            text(object, "deliveryId")?
        ),
        "github" => format!(
            "github:{}:{}",
            text(object, "nodeId")?,
            text(object, "deliveryId")?
        ),
        "discord" => format!(
            "discord:{}:{}",
            text(object, "nodeId")?,
            text(object, "messageId")?
        ),
        "telegram" => format!(
            "telegram:{}:{}:{}",
            text(object, "nodeId")?,
            text(object, "connectionId")?,
            text(object, "messageId")?
        ),
        "slack" => format!(
            "slack:{}:{}:{}",
            text(object, "nodeId")?,
            text(object, "channelId")?,
            text(object, "messageId")?
        ),
        "workflowStep" => {
            let suffix = if flag(object, "answer") { ":answer" } else { "" };
            format!("workflow-step:{}{suffix}", text(object, "stepId")?)
        }
        "last" => format!("last:{}", text(object, "requestId")?),
        "step" => format!("step:{}", text(object, "stepId")?),
        "reused" => format!(
            "{}:{}:reused",
            text(object, "runId")?,
            text(object, "nodeId")?
        ),
        "actionKey" => {
            let pass = object.get("pass").and_then(Value::as_u64).ok_or_else(invalid)?;
            format!("{}:{}:{pass}", text(object, "runId")?, text(object, "nodeId")?)
        }
        _ => return Err(invalid()),
    };
    Ok(Value::String(key))
}

pub fn agent_task_text(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let task = text(object, "task")?;
    if !flag(object, "hasFields") {
        return Ok(Value::String(task.to_string()));
    }
    let answer_ask = text(object, "answerAsk")?;
    let trimmed = trim_js(task);
    let head = if trimmed.is_empty() {
        "Do this step of the workflow with the input below."
    } else {
        trimmed
    };
    Ok(Value::String(format!("{head}\n\n{answer_ask}")))
}

pub fn model_prompt_with_ask(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let prompt = text(object, "prompt")?;
    if !flag(object, "hasFields") {
        return Ok(Value::String(prompt.to_string()));
    }
    let answer_ask = text(object, "answerAsk")?;
    Ok(Value::String(format!("{prompt}\n\n{answer_ask}")))
}

pub fn answer_retry_prompt(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let prompt = text(object, "prompt")?;
    let answer = text(object, "answer")?;
    let fix_ask = text(object, "fixAsk")?;
    Ok(Value::String(format!(
        "{prompt}\n\n--- your answer ---\n{answer}\n\n{fix_ask}"
    )))
}

pub fn generation_outcome_plan(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    if flag(object, "failed") {
        return Ok(json!({
            "kind": "failedText",
            "message": text(object, "errorMessage")?,
        }));
    }
    if flag(object, "hasFields") {
        return Ok(json!({"kind": "readAnswer"}));
    }
    if flag(object, "condition") {
        return Ok(json!({"kind": "condition"}));
    }
    Ok(json!({"kind": "doneSuccess"}))
}

pub fn generation_answer_stage(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    if flag(object, "firstHasOutput") {
        return Ok(json!({
            "kind": "done",
            "output": object.get("firstOutput").cloned().unwrap_or(Value::Null),
        }));
    }
    Ok(json!({"kind": "retry"}))
}

pub fn generation_final_plan(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    if flag(object, "failed") {
        return Ok(json!({
            "kind": "failedText",
            "message": text(object, "errorMessage")?,
        }));
    }
    if flag(object, "hasOutput") {
        return Ok(json!({
            "kind": "done",
            "output": object.get("output").cloned().unwrap_or(Value::Null),
        }));
    }
    Ok(json!({"kind": "answerInvalid"}))
}

pub fn condition_outcome(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    match opt_text(object, "branch") {
        Some(branch) if !branch.is_empty() => Ok(json!({
            "kind": "settle",
            "status": "done",
            "output": text(object, "input")?,
            "branch": branch,
        })),
        _ => Ok(json!({
            "kind": "settle",
            "status": "failed",
            "errorKey": "error.workflow.conditionUnclear",
        })),
    }
}

pub fn output_error_key(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let key = match opt_text(object, "reason") {
        Some("not-running") => "error.workflow.outputNotRunning",
        Some("gone") => "error.workflow.outputConnectionOff",
        Some("refused") => "error.workflow.outputRefused",
        _ => "error.workflow.outputUncertain",
    };
    Ok(Value::String(key.to_string()))
}

fn media_is_empty(prompt: &str, input: &str, image_count: usize) -> bool {
    trim_js(prompt).is_empty() && trim_js(input).is_empty() && image_count == 0
}

pub fn media_empty(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let prompt = text(object, "prompt")?;
    let input = text(object, "input")?;
    let image_count = count(object, "imageCount")?;
    Ok(json!(media_is_empty(prompt, input, image_count)))
}

pub fn media_request_plan(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let prompt = text(object, "prompt")?;
    let input = text(object, "input")?;
    let image_count = count(object, "imageCount")?;
    let has_generate_media = flag(object, "hasGenerateMedia");
    let has_model = flag(object, "hasModel");
    let provider = opt_text(object, "provider");
    let resumed = flag(object, "resumed");
    let openbot = provider == Some("openbot");
    if resumed && !openbot {
        return Ok(json!({
            "kind": "settle",
            "status": "failed",
            "errorKey": "error.workflow.interrupted",
        }));
    }
    if media_is_empty(prompt, input, image_count) {
        return Ok(json!({
            "kind": "settle",
            "status": "failed",
            "errorKey": "error.workflow.mediaEmptyRequest",
        }));
    }
    if !has_generate_media {
        return Ok(json!({
            "kind": "settle",
            "status": "failed",
            "errorKey": "error.workflow.nodeUnsupported",
        }));
    }
    if !has_model {
        return Ok(json!({
            "kind": "settle",
            "status": "failed",
            "errorKey": "error.workflow.modelUnavailable",
        }));
    }
    let credits = matches!(provider, Some("sunra" | "higgsfield" | "openbot"));
    Ok(json!({
        "kind": "generate",
        "gate": if credits { "credits" } else { "subscription" },
        "trackPaid": openbot,
        "requestDetails": true,
        "openbot": openbot,
    }))
}

pub fn media_paths_supported(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let paths = object
        .get("paths")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let supported = paths.iter().all(|path| {
        let Some(path) = path.as_str() else {
            return false;
        };
        matches!(
            attachment_extension(path).as_deref(),
            Some("png" | "jpg" | "jpeg" | "gif" | "webp")
        )
    });
    Ok(json!(supported))
}

fn attachment_extension(name: &str) -> Option<String> {
    let basename = name
        .rsplit(|character| character == '/' || character == '\\')
        .next()
        .unwrap_or("")
        .trim()
        .to_lowercase();
    let dot = basename.rfind('.')?;
    if dot < basename.len() - 1 {
        Some(basename[dot + 1..].to_string())
    } else {
        None
    }
}

pub fn resumes_paid_media(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let kind = text(object, "kind")?;
    let status = text(object, "status")?;
    let node_present = flag(object, "nodePresent");
    let model = opt_text(object, "model");
    let resume = kind == "image"
        && status == "running"
        && node_present
        && model.is_some_and(|value| value.starts_with("openbot-"));
    Ok(json!(resume))
}

pub fn answer_gap_key(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let key = if flag(object, "setup") {
        "error.workflow.answerSetup"
    } else {
        "error.workflow.answerSourceEnded"
    };
    Ok(Value::String(key.to_string()))
}
