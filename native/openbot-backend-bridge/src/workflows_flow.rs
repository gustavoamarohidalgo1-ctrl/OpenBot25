use indexmap::IndexMap;
use regex::Regex;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

static INSTANCES: LazyLock<Mutex<HashMap<u64, FlowState>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, FlowState>>, String> {
    INSTANCES.lock().map_err(|_| "internal".to_string())
}

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn object(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
}

fn text_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    input.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

fn optional_text<'a>(input: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    input.get(key).and_then(Value::as_str)
}

fn flag(input: &Map<String, Value>, key: &str) -> bool {
    input.get(key).and_then(Value::as_bool).unwrap_or(false)
}

fn required_flag(input: &Map<String, Value>, key: &str) -> Result<bool, String> {
    input.get(key).and_then(Value::as_bool).ok_or_else(invalid)
}

fn count(input: &Map<String, Value>, key: &str) -> Result<usize, String> {
    input
        .get(key)
        .and_then(Value::as_u64)
        .map(|value| value as usize)
        .ok_or_else(invalid)
}

fn u64_field(input: &Map<String, Value>, key: &str) -> Result<u64, String> {
    input.get(key).and_then(Value::as_u64).ok_or_else(invalid)
}

fn instance_field(input: &Map<String, Value>) -> Result<u64, String> {
    input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)
}

fn trim_js(text: &str) -> &str {
    text.trim_matches(|character: char| character.is_whitespace() || character == '\u{feff}')
}

fn string_list(input: &Map<String, Value>, key: &str) -> Result<Vec<String>, String> {
    let values = input.get(key).and_then(Value::as_array).ok_or_else(invalid)?;
    values
        .iter()
        .map(|value| value.as_str().map(str::to_string).ok_or_else(invalid))
        .collect()
}

fn array_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a Vec<Value>, String> {
    input.get(key).and_then(Value::as_array).ok_or_else(invalid)
}

struct FlowState {
    queued: Vec<String>,
    paid: HashSet<String>,
    sessions: IndexMap<u64, Value>,
    next_session: u64,
}

impl FlowState {
    fn new() -> Self {
        Self {
            queued: Vec::new(),
            paid: HashSet::new(),
            sessions: IndexMap::new(),
            next_session: 1,
        }
    }

    fn insert_session(&mut self, session: Value) -> u64 {
        let id = self.next_session;
        self.next_session += 1;
        self.sessions.insert(id, session);
        id
    }

    fn drop_session(&mut self, id: u64) -> Option<Value> {
        self.sessions.shift_remove(&id)
    }

    fn queue_shown(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let step_id = text_field(input, "stepId")?;
        let kind = text_field(input, "kind")?;
        let status = text_field(input, "status")?;
        let has_delivery = flag(input, "hasDelivery");
        let delivery_status = optional_text(input, "deliveryStatus");
        let waiting = kind == "agent"
            && status == "running"
            && has_delivery
            && delivery_status == Some("queued");
        if waiting && !self.queued.iter().any(|entry| entry == step_id) {
            self.queued.push(step_id.to_string());
        }
        Ok(Value::Bool(waiting))
    }

    fn queue_settle(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let step_id = text_field(input, "stepId")?;
        let before = self.queued.len();
        self.queued.retain(|entry| entry != step_id);
        Ok(Value::Bool(self.queued.len() != before))
    }

    fn queue_delivery(&mut self, input: &Map<String, Value>) -> Result<Value, String> {
        let step_id = text_field(input, "stepId")?.to_string();
        let status = text_field(input, "status")?;
        let queued = status == "queued";
        let present = self.queued.iter().any(|entry| entry == &step_id);
        let changed = queued != present;
        if changed {
            if queued {
                self.queued.push(step_id);
            } else {
                self.queued.retain(|entry| entry != &step_id);
            }
        }
        Ok(Value::Bool(changed))
    }

    fn queue_ids(&self) -> Value {
        Value::Array(self.queued.iter().cloned().map(Value::String).collect())
    }
}

fn output_error_key_for(reason: Option<&str>) -> &'static str {
    match reason {
        Some("not-running") => "error.workflow.outputNotRunning",
        Some("gone") => "error.workflow.outputConnectionOff",
        Some("refused") => "error.workflow.outputRefused",
        _ => "error.workflow.outputUncertain",
    }
}

fn idempotency_key(input: &Map<String, Value>) -> Result<Value, String> {
    let kind = text_field(input, "kind")?;
    let key = match kind {
        "manual" => format!("manual:{}", text_field(input, "requestId")?),
        "retry" => format!("retry:{}", text_field(input, "requestId")?),
        "schedule" => format!(
            "workflow:{}:{}",
            text_field(input, "nodeId")?,
            text_field(input, "scheduledFor")?
        ),
        "webhook" => format!(
            "webhook:{}:{}",
            text_field(input, "nodeId")?,
            text_field(input, "deliveryId")?
        ),
        "github" => format!(
            "github:{}:{}",
            text_field(input, "nodeId")?,
            text_field(input, "deliveryId")?
        ),
        "discord" => format!(
            "discord:{}:{}",
            text_field(input, "nodeId")?,
            text_field(input, "messageId")?
        ),
        "telegram" => format!(
            "telegram:{}:{}:{}",
            text_field(input, "nodeId")?,
            text_field(input, "connectionId")?,
            text_field(input, "messageId")?
        ),
        "slack" => format!(
            "slack:{}:{}:{}",
            text_field(input, "nodeId")?,
            text_field(input, "channelId")?,
            text_field(input, "messageId")?
        ),
        "workflowStep" => {
            let suffix = if flag(input, "answer") { ":answer" } else { "" };
            format!("workflow-step:{}{suffix}", text_field(input, "stepId")?)
        }
        "last" => format!("last:{}", text_field(input, "requestId")?),
        "step" => format!("step:{}", text_field(input, "stepId")?),
        "reused" => format!(
            "{}:{}:reused",
            text_field(input, "runId")?,
            text_field(input, "nodeId")?
        ),
        "actionKey" => {
            let pass = input.get("pass").and_then(Value::as_u64).ok_or_else(invalid)?;
            format!("{}:{}:{pass}", text_field(input, "runId")?, text_field(input, "nodeId")?)
        }
        _ => return Err(invalid()),
    };
    Ok(Value::String(key))
}

fn agent_task_text(input: &Map<String, Value>) -> Result<Value, String> {
    let task = text_field(input, "task")?;
    if !flag(input, "hasFields") {
        return Ok(Value::String(task.to_string()));
    }
    let answer_ask = text_field(input, "answerAsk")?;
    let trimmed = trim_js(task);
    let head = if trimmed.is_empty() {
        "Do this step of the workflow with the input below."
    } else {
        trimmed
    };
    Ok(Value::String(format!("{head}\n\n{answer_ask}")))
}

fn model_prompt_with_ask(input: &Map<String, Value>) -> Result<Value, String> {
    let prompt = text_field(input, "prompt")?;
    if !flag(input, "hasFields") {
        return Ok(Value::String(prompt.to_string()));
    }
    let answer_ask = text_field(input, "answerAsk")?;
    Ok(Value::String(format!("{prompt}\n\n{answer_ask}")))
}

fn answer_retry_prompt(input: &Map<String, Value>) -> Result<Value, String> {
    let prompt = text_field(input, "prompt")?;
    let answer = text_field(input, "answer")?;
    let fix_ask = text_field(input, "fixAsk")?;
    Ok(Value::String(format!(
        "{prompt}\n\n--- your answer ---\n{answer}\n\n{fix_ask}"
    )))
}

fn generation_outcome_plan(input: &Map<String, Value>) -> Result<Value, String> {
    if flag(input, "failed") {
        return Ok(json!({
            "kind": "failedText",
            "message": text_field(input, "errorMessage")?,
        }));
    }
    if flag(input, "hasFields") {
        return Ok(json!({"kind": "readAnswer"}));
    }
    if flag(input, "condition") {
        return Ok(json!({"kind": "condition"}));
    }
    Ok(json!({"kind": "doneSuccess"}))
}

fn generation_answer_stage(input: &Map<String, Value>) -> Result<Value, String> {
    if flag(input, "firstHasOutput") {
        return Ok(json!({
            "kind": "done",
            "output": input.get("firstOutput").cloned().unwrap_or(Value::Null),
        }));
    }
    Ok(json!({"kind": "retry"}))
}

fn generation_final_plan(input: &Map<String, Value>) -> Result<Value, String> {
    if flag(input, "failed") {
        return Ok(json!({
            "kind": "failedText",
            "message": text_field(input, "errorMessage")?,
        }));
    }
    if flag(input, "hasOutput") {
        return Ok(json!({
            "kind": "done",
            "output": input.get("output").cloned().unwrap_or(Value::Null),
        }));
    }
    Ok(json!({"kind": "answerInvalid"}))
}

fn condition_outcome(input: &Map<String, Value>) -> Result<Value, String> {
    match optional_text(input, "branch") {
        Some(branch) if !branch.is_empty() => Ok(json!({
            "kind": "settle",
            "status": "done",
            "output": text_field(input, "input")?,
            "branch": branch,
        })),
        _ => Ok(json!({
            "kind": "settle",
            "status": "failed",
            "errorKey": "error.workflow.conditionUnclear",
        })),
    }
}

fn output_error_key(input: &Map<String, Value>) -> Result<Value, String> {
    let key = output_error_key_for(optional_text(input, "reason"));
    Ok(Value::String(key.to_string()))
}

fn media_is_empty(prompt: &str, input: &str, image_count: usize) -> bool {
    trim_js(prompt).is_empty() && trim_js(input).is_empty() && image_count == 0
}

fn media_empty(input: &Map<String, Value>) -> Result<Value, String> {
    let prompt = text_field(input, "prompt")?;
    let input_text = text_field(input, "input")?;
    let image_count = count(input, "imageCount")?;
    Ok(json!(media_is_empty(prompt, input_text, image_count)))
}

fn media_request_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let prompt = text_field(input, "prompt")?;
    let input_text = text_field(input, "input")?;
    let image_count = count(input, "imageCount")?;
    let has_generate_media = flag(input, "hasGenerateMedia");
    let has_model = flag(input, "hasModel");
    let provider = optional_text(input, "provider");
    let resumed = flag(input, "resumed");
    let openbot = provider == Some("openbot");
    if resumed && !openbot {
        return Ok(json!({
            "kind": "settle",
            "status": "failed",
            "errorKey": "error.workflow.interrupted",
        }));
    }
    if media_is_empty(prompt, input_text, image_count) {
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

fn media_paths_supported(input: &Map<String, Value>) -> Result<Value, String> {
    let paths = array_field(input, "paths")?;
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

fn resumes_paid_media(input: &Map<String, Value>) -> Result<Value, String> {
    let kind = text_field(input, "kind")?;
    let status = text_field(input, "status")?;
    let node_present = flag(input, "nodePresent");
    let model = optional_text(input, "model");
    let resume = kind == "image"
        && status == "running"
        && node_present
        && model.is_some_and(|value| value.starts_with("openbot-"));
    Ok(json!(resume))
}

fn answer_gap_key(input: &Map<String, Value>) -> Result<Value, String> {
    let key = if flag(input, "setup") {
        "error.workflow.answerSetup"
    } else {
        "error.workflow.answerSourceEnded"
    };
    Ok(Value::String(key.to_string()))
}

fn is_no_update_answer(text: &str) -> bool {
    let answer = trim_js(text);
    answer == "[[no-update]]" || answer.eq_ignore_ascii_case("[silent]")
}

fn delivery_plan(input: &Map<String, Value>) -> Result<Value, String> {
    if !flag(input, "hasDeliveryId") {
        return Ok(json!({"kind": "none"}));
    }
    if !flag(input, "hasAgentId") {
        return Ok(json!({
            "kind": "settle",
            "status": "failed",
            "errorKey": "error.workflow.agentMissing",
            "attachTurn": false,
        }));
    }
    if !flag(input, "deliveryPresent") {
        return Ok(json!({
            "kind": "settle",
            "status": "failed",
            "errorKey": "error.workflow.agentStepEnded",
            "attachTurn": false,
        }));
    }
    let attach_turn = flag(input, "turnIdPresent");
    let status = optional_text(input, "deliveryStatus").unwrap_or("");
    let error = optional_text(input, "deliveryError");
    match status {
        "completed" => {
            if let Some(message) = error
                && !message.is_empty()
            {
                return Ok(json!({
                    "kind": "settle",
                    "status": "failed",
                    "error": message,
                    "attachTurn": attach_turn,
                }));
            }
            let fields_count = count(input, "fieldsCount")?;
            if fields_count > 0 && flag(input, "hasToolAnswer") {
                return Ok(json!({
                    "kind": "settle",
                    "status": "done",
                    "output": input.get("toolAnswer").cloned().unwrap_or(Value::Null),
                    "attachTurn": attach_turn,
                }));
            }
            if fields_count == 0 {
                return Ok(json!({"kind": "freeCompleted", "attachTurn": attach_turn}));
            }
            Ok(json!({"kind": "fieldsCompleted", "attachTurn": attach_turn}))
        }
        "cancelled" => Ok(json!({
            "kind": "settle",
            "status": "stopped",
            "error": input.get("deliveryError").cloned().unwrap_or(Value::Null),
            "attachTurn": attach_turn,
        })),
        "failed" | "interrupted" => {
            if let Some(message) = error {
                Ok(json!({
                    "kind": "settle",
                    "status": "failed",
                    "error": message,
                    "attachTurn": attach_turn,
                }))
            } else {
                Ok(json!({
                    "kind": "settle",
                    "status": "failed",
                    "errorKey": "error.workflow.agentStepStopped",
                    "attachTurn": attach_turn,
                }))
            }
        }
        _ => Ok(json!({
            "kind": "queue",
            "queued": status == "queued",
            "attachTurn": attach_turn,
        })),
    }
}

fn answer_resolve_plan(input: &Map<String, Value>) -> Result<Value, String> {
    if flag(input, "outputEmpty") && flag(input, "quietHasOutput") {
        return Ok(json!({
            "kind": "settle",
            "status": "done",
            "output": input.get("quietOutput").cloned().unwrap_or(Value::Null),
        }));
    }
    if flag(input, "readHasOutput") {
        return Ok(json!({
            "kind": "settle",
            "status": "done",
            "output": input.get("readOutput").cloned().unwrap_or(Value::Null),
        }));
    }
    Ok(json!({"kind": "invalid"}))
}

fn answer_fix_plan(input: &Map<String, Value>) -> Result<Value, String> {
    match text_field(input, "fix")? {
        "sent" => Ok(json!({"kind": "changed"})),
        "failed" => Ok(json!({
            "kind": "settle",
            "status": "failed",
            "errorKey": "error.workflow.handoffFailed",
        })),
        _ => Ok(json!({"kind": "answerInvalid"})),
    }
}

fn send_output_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let connection_id = text_field(input, "connectionId")?;
    let place_id = text_field(input, "placeId")?;
    if connection_id.is_empty() || place_id.is_empty() {
        return Ok(json!({
            "kind": "settle",
            "status": "failed",
            "errorKey": "error.workflow.outputPlaceMissing",
        }));
    }
    if trim_js(text_field(input, "input")?).is_empty() {
        return Ok(json!({"kind": "settle", "status": "done", "output": ""}));
    }
    if !flag(input, "connectionOn") {
        return Ok(json!({
            "kind": "settle",
            "status": "failed",
            "errorKey": "error.workflow.outputConnectionOff",
        }));
    }
    Ok(json!({
        "kind": "post",
        "connectionId": connection_id,
        "placeId": place_id,
    }))
}

fn channel_note_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let channel_id = text_field(input, "channelId")?;
    if channel_id.is_empty() {
        return Ok(json!({
            "kind": "settle",
            "status": "failed",
            "errorKey": "error.workflow.outputChannelMissing",
        }));
    }
    if trim_js(text_field(input, "input")?).is_empty() {
        return Ok(json!({"kind": "settle", "status": "done", "output": ""}));
    }
    if !flag(input, "hasChannelPost") {
        return Ok(json!({
            "kind": "settle",
            "status": "failed",
            "errorKey": "error.workflow.outputChannelFailed",
        }));
    }
    Ok(json!({"kind": "post", "channelId": channel_id}))
}

fn channel_post_outcome(input: &Map<String, Value>) -> Result<Value, String> {
    match text_field(input, "posted")? {
        "posted" => Ok(json!({"kind": "settle", "status": "done"})),
        posted => {
            let key = match posted {
                "archived" => "error.backend.channelArchived",
                "missing" => "error.backend.channelNotFound",
                _ => "error.workflow.outputChannelFailed",
            };
            Ok(json!({
                "kind": "settle",
                "status": "failed",
                "errorKey": key,
            }))
        }
    }
}

fn resume_output_plan(input: &Map<String, Value>) -> Result<Value, String> {
    if !flag(input, "outputPresent") {
        return Ok(json!({
            "kind": "settle",
            "status": "failed",
            "errorKey": "error.workflow.interrupted",
        }));
    }
    let status = optional_text(input, "status").unwrap_or("");
    match status {
        "pending" => Ok(json!({"kind": "startPost"})),
        "sent" => Ok(json!({
            "kind": "settle",
            "status": "done",
            "output": text_field(input, "input")?,
        })),
        "failed" => Ok(json!({
            "kind": "settle",
            "status": "failed",
            "errorKey": output_error_key_for(optional_text(input, "reason")),
        })),
        "sending" => Ok(json!({
            "kind": "markUncertain",
            "reason": "restart",
            "endStatus": "failed",
            "errorKey": output_error_key_for(Some("uncertain")),
        })),
        "uncertain" => Ok(json!({
            "kind": "settle",
            "status": "failed",
            "errorKey": output_error_key_for(Some("uncertain")),
        })),
        _ => Ok(json!({
            "kind": "settle",
            "status": "failed",
            "errorKey": output_error_key_for(Some("uncertain")),
        })),
    }
}

fn send_chat_plan(input: &Map<String, Value>) -> Result<Value, String> {
    if flag(input, "hasError") {
        return Ok(json!({
            "kind": "settle",
            "status": "failed",
            "error": text_field(input, "error")?,
        }));
    }
    let action = text_field(input, "action")?;
    let message = text_field(input, "text")?;
    if action != "react" && trim_js(message).is_empty() {
        return Ok(json!({"kind": "settle", "status": "done", "output": ""}));
    }
    if !flag(input, "connectionOn") {
        return Ok(json!({
            "kind": "settle",
            "status": "failed",
            "errorKey": "error.workflow.outputConnectionOff",
        }));
    }
    let body = if action == "react" {
        text_field(input, "emoji")?
    } else {
        message
    };
    Ok(json!({"kind": "post", "text": body}))
}

fn post_result_plan(input: &Map<String, Value>) -> Result<Value, String> {
    if flag(input, "posted") {
        return Ok(json!({
            "posted": true,
            "outputStatus": "sent",
            "reason": null,
            "status": "done",
        }));
    }
    let failure = optional_text(input, "failure");
    let output_status = if failure == Some("unknown") {
        "uncertain"
    } else {
        "failed"
    };
    Ok(json!({
        "posted": false,
        "outputStatus": output_status,
        "reason": input.get("failure").cloned().unwrap_or(Value::Null),
        "status": "failed",
        "errorKey": output_error_key_for(failure),
    }))
}

fn execute_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let kind = text_field(input, "kind")?;
    let target = optional_text(input, "target").unwrap_or("");
    let action = match kind {
        "trigger" => json!({"action": "triggerDone"}),
        "prompt" => json!({"action": "promptDone"}),
        "agent" => json!({"action": "sendAgent"}),
        "condition" => {
            if flag(input, "checkPresent") {
                if flag(input, "checkValid") {
                    let branch = if flag(input, "checkPasses") { "yes" } else { "no" };
                    json!({"action": "conditionCheck", "branch": branch})
                } else {
                    json!({"action": "checkFailed"})
                }
            } else {
                json!({"action": "startGeneration"})
            }
        }
        "llm" => json!({"action": "startGeneration"}),
        "image" => json!({"action": "startMedia"}),
        "asset" => json!({"action": "assetDone"}),
        "approval" => json!({"action": "awaitApproval"}),
        "output" => json!({
            "action": match target {
                "channel" => "sendOutput",
                "chat-channel" => "sendChannelNote",
                "github" => "sendGitHub",
                "discord" => "sendDiscord",
                "telegram" => "sendTelegram",
                "slack" => "sendSlack",
                _ => "outputNotice",
            }
        }),
        _ => json!({"action": "nodeUnsupported"}),
    };
    Ok(action)
}

fn trigger_output_plan(input: &Map<String, Value>) -> Result<Value, String> {
    if let Some(payload) = optional_text(input, "payload")
        && !payload.is_empty()
    {
        return Ok(json!({"kind": "payload", "text": payload}));
    }
    if !flag(input, "runPresent") || optional_text(input, "triggerField").unwrap_or("") != "schedule" {
        return Ok(json!({"kind": "empty"}));
    }
    Ok(json!({"kind": "schedule"}))
}

fn agent_run_context(input: &Map<String, Value>) -> Result<Value, String> {
    let step_id = text_field(input, "stepId")?;
    let run_id = optional_text(input, "runId").unwrap_or(step_id);
    let step_created_at = text_field(input, "stepCreatedAt")?;
    let scheduled_for = if flag(input, "runPresent") {
        optional_text(input, "runScheduledFor")
            .or_else(|| optional_text(input, "runStartedAt"))
            .unwrap_or(step_created_at)
    } else {
        step_created_at
    };
    Ok(json!({
        "id": run_id,
        "routineId": text_field(input, "workflowId")?,
        "routineName": text_field(input, "title")?,
        "scheduledFor": scheduled_for,
    }))
}

fn github_action_key(input: &Map<String, Value>) -> Result<Value, String> {
    let step_id = text_field(input, "stepId")?;
    let Some(run_id) = optional_text(input, "runId").filter(|value| !value.is_empty()) else {
        return Ok(Value::String(format!("step:{step_id}")));
    };
    let node_id = text_field(input, "nodeId")?;
    let run_steps = array_field(input, "runSteps")?;
    let mut pass = 0usize;
    for step in run_steps {
        let Some(step) = step.as_object() else {
            continue;
        };
        if optional_text(step, "nodeId") == Some(node_id)
            && optional_text(step, "status") == Some("done")
            && optional_text(step, "id") != Some(step_id)
        {
            pass += 1;
        }
    }
    Ok(Value::String(format!("{run_id}:{node_id}:{pass}")))
}

fn github_send_decision(input: &Map<String, Value>) -> Result<Value, String> {
    if flag(input, "recordPresent") {
        let status = optional_text(input, "recordStatus").unwrap_or("");
        if status == "done" {
            return Ok(Value::String("replay".to_string()));
        }
        if status == "sending"
            && optional_text(input, "recordStepId") == optional_text(input, "stepId")
            && !flag(input, "repeatable")
        {
            return Ok(Value::String("uncertain".to_string()));
        }
    }
    Ok(Value::String("start".to_string()))
}

fn run_end_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let status = text_field(input, "status")?;
    if matches!(status, "running" | "approval" | "stopping") {
        return Ok(json!({
            "stop": true,
            "rearm": false,
            "sweep": false,
            "runEnded": false,
        }));
    }
    let source = text_field(input, "source")?;
    Ok(json!({
        "stop": false,
        "rearm": true,
        "sweep": source == "github" || flag(input, "hasGithubItem"),
        "runEnded": true,
    }))
}

fn stop_now_skip(input: &Map<String, Value>) -> Result<Value, String> {
    let skip = flag(input, "paid") || (!flag(input, "working") && flag(input, "resumesPaid"));
    Ok(json!(skip))
}

fn sweep_step_plan(input: &Map<String, Value>) -> Result<Value, String> {
    if text_field(input, "status")? != "running" {
        return Ok(Value::String("skip".to_string()));
    }
    if optional_text(input, "runId").is_some_and(|value| !value.is_empty()) && flag(input, "runUnreadable") {
        return Ok(Value::String("skip".to_string()));
    }
    let kind = text_field(input, "kind")?;
    if kind == "agent" {
        let action = if flag(input, "hasDeliveryId") {
            "settleDelivery"
        } else {
            "sendAgent"
        };
        return Ok(Value::String(action.to_string()));
    }
    if matches!(kind, "llm" | "condition" | "image" | "output") {
        if flag(input, "working") {
            return Ok(Value::String("skip".to_string()));
        }
        let action = match kind {
            "image" => "resumeImage",
            "output" => "resumeOutput",
            _ => "failInterrupted",
        };
        return Ok(Value::String(action.to_string()));
    }
    Ok(Value::String("resolveNode".to_string()))
}

fn start_run_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let nodes = array_field(input, "nodes")?;
    let from_provided = flag(input, "fromProvided");
    let mut from_id: Option<String> = None;
    if from_provided {
        let wanted = optional_text(input, "fromId").ok_or_else(invalid)?;
        let mut found = false;
        for node in nodes {
            let Some(node) = node.as_object() else {
                continue;
            };
            if optional_text(node, "id") == Some(wanted) {
                found = true;
                break;
            }
        }
        if !found {
            return Ok(json!({"kind": "missingNode"}));
        }
        from_id = Some(wanted.to_string());
    }
    let mut trigger_ids: Vec<String> = Vec::new();
    let mut collect = |node: &Value| -> Result<(), String> {
        let Some(node) = node.as_object() else {
            return Err(invalid());
        };
        if optional_text(node, "kind") == Some("trigger") {
            trigger_ids.push(text_field(node, "id")?.to_string());
        }
        Ok(())
    };
    if let Some(from_id) = &from_id {
        if let Some(node) = nodes
            .iter()
            .find(|node| node.get("id").and_then(Value::as_str) == Some(from_id.as_str()))
        {
            collect(node)?;
        }
    } else {
        for node in nodes {
            collect(node)?;
        }
    }
    let run_input_value = input.get("runInput").cloned().unwrap_or(Value::Null);
    let run_input = optional_text(input, "runInput");
    let given = run_input
        .filter(|value| !trim_js(value).is_empty())
        .map(Value::from)
        .unwrap_or(Value::Null);
    let request_id = text_field(input, "requestId")?;
    Ok(json!({
        "kind": "run",
        "fromId": from_id,
        "triggerIds": trigger_ids,
        "given": given,
        "idempotencyKey": format!("manual:{request_id}"),
        "payload": run_input_value,
    }))
}

fn begin_start_plan(input: &Map<String, Value>) -> Result<Value, String> {
    if flag(input, "needsNewerApp") {
        return Ok(json!({
            "kind": "refuse",
            "code": "refused",
            "errorKey": "error.workflow.newerSteps",
        }));
    }
    let (trigger_node_id, from_node_id) = if flag(input, "fromPresent") {
        let from_id = optional_text(input, "fromId").unwrap_or("");
        if optional_text(input, "fromKind") == Some("trigger") {
            (Value::String(from_id.to_string()), Value::Null)
        } else {
            (Value::Null, Value::String(from_id.to_string()))
        }
    } else {
        (Value::Null, Value::Null)
    };
    Ok(json!({
        "kind": "run",
        "start": {
            "triggerNodeId": trigger_node_id,
            "fromNodeId": from_node_id,
        },
    }))
}

fn begin_scope_check(input: &Map<String, Value>) -> Result<Value, String> {
    if flag(input, "unsupported") {
        return Ok(json!({
            "kind": "refuse",
            "code": "refused",
            "errorKey": "error.workflow.nodeUnsupported",
        }));
    }
    Ok(json!({"kind": "proceed"}))
}

fn reused_step_plans(input: &Map<String, Value>) -> Result<Value, String> {
    let workflow_id = text_field(input, "workflowId")?;
    let run_id = text_field(input, "runId")?;
    let reused = array_field(input, "reused")?;
    let mut plans: Vec<Value> = Vec::new();
    for entry in reused {
        let Some(entry) = entry.as_object() else {
            continue;
        };
        let node_id = text_field(entry, "nodeId")?;
        let Some(earlier) = entry.get("earlier").and_then(Value::as_object) else {
            continue;
        };
        plans.push(json!({
            "workflowId": workflow_id,
            "runId": run_id,
            "nodeId": node_id,
            "kind": earlier.get("kind").cloned().unwrap_or(Value::Null),
            "requestId": format!("{run_id}:{node_id}:reused"),
            "agentId": earlier.get("agentId").cloned().unwrap_or(Value::Null),
            "status": "done",
            "input": earlier.get("input").cloned().unwrap_or(Value::Null),
            "settings": earlier.get("settings").cloned().unwrap_or(Value::Null),
            "sources": earlier.get("sources").cloned().unwrap_or(Value::Null),
            "output": earlier.get("output").cloned().unwrap_or(Value::Null),
            "branch": earlier.get("branch").cloned().unwrap_or(Value::Null),
        }));
    }
    Ok(Value::Array(plans))
}

fn retry_step_plan(input: &Map<String, Value>) -> Result<Value, String> {
    if !flag(input, "failedPresent") {
        return Ok(json!({
            "kind": "refuse",
            "code": "missing",
            "errorKey": "error.workflow.stepMissing",
        }));
    }
    let status = optional_text(input, "failedStatus").unwrap_or("");
    if status != "failed" && status != "stopped" {
        return Ok(json!({
            "kind": "refuse",
            "code": "refused",
            "errorKey": "error.workflow.notRetryable",
        }));
    }
    let run_present = flag(input, "runPresent");
    let current_present = flag(input, "currentNodePresent");
    let ran_present = flag(input, "ranNodePresent");
    if run_present && current_present && !flag(input, "runOpen") && !flag(input, "alike") {
        return Ok(json!({"kind": "newRun"}));
    }
    if !current_present && !ran_present {
        return Ok(json!({
            "kind": "refuse",
            "code": "missing",
            "errorKey": "error.workflow.nodeMissing",
        }));
    }
    Ok(json!({
        "kind": "retryHere",
        "useCurrentNode": current_present,
        "reopen": run_present,
    }))
}

fn latest_step_selection(input: &Map<String, Value>) -> Result<Value, String> {
    let steps = array_field(input, "steps")?;
    let mut order: Vec<String> = Vec::new();
    let mut best: HashMap<String, (u64, String, String)> = HashMap::new();
    for step in steps {
        let Some(step) = step.as_object() else {
            continue;
        };
        let node_id = text_field(step, "nodeId")?.to_string();
        let step_id = text_field(step, "id")?.to_string();
        let attempt = step.get("attempt").and_then(Value::as_u64).unwrap_or(0);
        let status = optional_text(step, "status").unwrap_or("").to_string();
        if let Some(current) = best.get_mut(&node_id) {
            if attempt >= current.0 {
                *current = (attempt, step_id, status);
            }
        } else {
            order.push(node_id.clone());
            best.insert(node_id, (attempt, step_id, status));
        }
    }
    let filter = optional_text(input, "statusFilter");
    let mut ids: Vec<String> = Vec::new();
    for node_id in order {
        if let Some((_, step_id, status)) = best.remove(&node_id)
            && !filter.is_some_and(|wanted| status != wanted)
        {
            ids.push(step_id);
        }
    }
    Ok(json!(ids))
}

fn latest_steps_pairs(input: &Map<String, Value>) -> Result<Value, String> {
    let steps = array_field(input, "steps")?;
    let filter = optional_text(input, "statusFilter");
    let mut order: Vec<String> = Vec::new();
    let mut best: HashMap<String, (u64, String, String, String)> = HashMap::new();
    for step in steps {
        let Some(step) = step.as_object() else {
            continue;
        };
        let node_id = text_field(step, "nodeId")?.to_string();
        let step_id = text_field(step, "id")?.to_string();
        let attempt = step.get("attempt").and_then(Value::as_u64).unwrap_or(0);
        let status = optional_text(step, "status").unwrap_or("").to_string();
        if let Some(current) = best.get_mut(&node_id) {
            if attempt >= current.0 {
                *current = (attempt, step_id, status, node_id.clone());
            }
        } else {
            order.push(node_id.clone());
            best.insert(node_id.clone(), (attempt, step_id, status, node_id));
        }
    }
    let mut rows: Vec<Value> = Vec::new();
    for node_id in order {
        if let Some((_, step_id, status, _)) = best.remove(&node_id)
            && !filter.is_some_and(|wanted| status != wanted)
        {
            rows.push(json!([node_id, step_id]));
        }
    }
    Ok(Value::Array(rows))
}

fn decide_plan(input: &Map<String, Value>) -> Result<Value, String> {
    if flag(input, "approved") {
        return Ok(json!({
            "end": {"status": "done", "useInput": true},
            "action": "advance",
        }));
    }
    Ok(json!({
        "end": {"status": "stopped"},
        "action": "stop",
    }))
}

fn step_create_meta(input: &Map<String, Value>) -> Result<Value, String> {
    let failed_present = flag(input, "failedPresent");
    let run_id = if failed_present {
        input.get("failedRunId").cloned().unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    let kind = if failed_present {
        match optional_text(input, "failedKind") {
            Some(kind) => Value::String(kind.to_string()),
            None => Value::String(text_field(input, "nodeKind")?.to_string()),
        }
    } else {
        Value::String(text_field(input, "nodeKind")?.to_string())
    };
    Ok(json!({"runId": run_id, "kind": kind}))
}

fn start_step_input_plan(input: &Map<String, Value>) -> Result<Value, String> {
    Ok(json!(flag(input, "inputsNull") && flag(input, "failedPresent")))
}

fn step_execute_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let execute = text_field(input, "status")? == "running"
        && !flag(input, "hasDeliveryId")
        && !flag(input, "working");
    Ok(json!(execute))
}

fn tool_answer_precheck(input: &Map<String, Value>) -> Result<Value, String> {
    let found_count = count(input, "foundCount")?;
    let kind = if found_count == 0 {
        "none"
    } else if found_count > 1 {
        "several"
    } else if count(input, "fieldsCount")? == 0 {
        "free"
    } else {
        "read"
    };
    Ok(Value::String(kind.to_string()))
}

fn tool_answer_after_read(input: &Map<String, Value>) -> Result<Value, String> {
    let kind = if count(input, "problemCount")? > 0 {
        "problems"
    } else if flag(input, "kept") {
        "saved"
    } else {
        "none"
    };
    Ok(Value::String(kind.to_string()))
}

fn workflow_scope(input: &Map<String, Value>) -> Result<Value, String> {
    let workflow_id = text_field(input, "workflowId")?;
    let mut agent_ids: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    if let Some(graph) = input.get("graph").and_then(Value::as_object)
        && let Some(nodes) = graph.get("nodes").and_then(Value::as_array)
    {
        for node in nodes {
            let Some(node) = node.as_object() else {
                continue;
            };
            if optional_text(node, "kind") != Some("agent") {
                continue;
            }
            let Some(fields) = node.get("fields").and_then(Value::as_object) else {
                continue;
            };
            if let Some(agent_id) = optional_text(fields, "agentId").filter(|value| !value.is_empty())
                && seen.insert(agent_id.to_string())
            {
                agent_ids.push(agent_id.to_string());
            }
        }
    }
    if let Some(step_agent) = optional_text(input, "stepAgentId").filter(|value| !value.is_empty())
        && seen.insert(step_agent.to_string())
    {
        agent_ids.push(step_agent.to_string());
    }
    Ok(json!({"workflowId": workflow_id, "agentIds": agent_ids}))
}

fn webhook_precheck(input: &Map<String, Value>) -> Result<Value, String> {
    let valid = flag(input, "detailPresent")
        && flag(input, "triggerPresent")
        && optional_text(input, "triggerKind") == Some("trigger")
        && optional_text(input, "triggerField") == Some("webhook");
    if !valid {
        return Ok(json!({"kind": "gone"}));
    }
    if flag(input, "duplicate") {
        return Ok(json!({"kind": "duplicate"}));
    }
    Ok(json!({"kind": "proceed"}))
}

fn webhook_paused_plan(input: &Map<String, Value>) -> Result<Value, String> {
    if flag(input, "paused") {
        return Ok(json!({"kind": "ignored", "reason": "refused"}));
    }
    Ok(json!({"kind": "proceed"}))
}

fn webhook_answer_plan(input: &Map<String, Value>) -> Result<Value, String> {
    if count(input, "problemCount")? > 0 {
        return Ok(json!({"kind": "badAnswer"}));
    }
    Ok(json!({"kind": "proceed"}))
}

fn webhook_gate(input: &Map<String, Value>) -> Result<Value, String> {
    if count(input, "payloadLength")? > count(input, "limit")? {
        return Ok(json!({"kind": "tooLarge"}));
    }
    if flag(input, "openRun") {
        return Ok(json!({"kind": "busy"}));
    }
    Ok(json!({"kind": "proceed"}))
}

fn webhook_start_plan(input: &Map<String, Value>) -> Result<Value, String> {
    match text_field(input, "outcome")? {
        "failureNonStore" => Ok(json!({"kind": "propagate"})),
        "failureStore" => Ok(json!({"kind": "ignored", "reason": "refused"})),
        "successNotCreated" => Ok(json!({"kind": "duplicate"})),
        "successCreated" => Ok(json!({"kind": "started"})),
        _ => Err(invalid()),
    }
}

fn start_scheduled_precheck(input: &Map<String, Value>) -> Result<Value, String> {
    let valid = flag(input, "detailPresent")
        && flag(input, "triggerPresent")
        && optional_text(input, "triggerKind") == Some("trigger")
        && optional_text(input, "triggerField") == Some("schedule");
    if !valid || flag(input, "paused") {
        return Ok(json!({"kind": "stop"}));
    }
    if flag(input, "occurrencePresent") && !flag(input, "triggerMatches") {
        return Ok(json!({"kind": "stop"}));
    }
    if flag(input, "openRun") {
        return Ok(json!({"kind": "stop"}));
    }
    let node_id = text_field(input, "nodeId")?;
    let scheduled_for = text_field(input, "scheduledFor")?;
    Ok(json!({
        "kind": "proceed",
        "idempotencyKey": format!("workflow:{node_id}:{scheduled_for}"),
    }))
}

fn mention_trigger_selection(input: &Map<String, Value>) -> Result<Value, String> {
    let workflows = array_field(input, "workflows")?;
    let mut selected: Vec<Value> = Vec::new();
    for workflow in workflows {
        let Some(workflow) = workflow.as_object() else {
            continue;
        };
        if flag(workflow, "paused") || flag(workflow, "needsNewerApp") {
            continue;
        }
        let workflow_id = text_field(workflow, "workflowId")?;
        let nodes = array_field(workflow, "nodes")?;
        for node in nodes {
            let Some(node) = node.as_object() else {
                continue;
            };
            if flag(node, "matches") {
                selected.push(json!({
                    "workflowId": workflow_id,
                    "nodeId": text_field(node, "id")?,
                }));
            }
        }
    }
    Ok(Value::Array(selected))
}

fn mention_open_plan(input: &Map<String, Value>) -> Result<Value, String> {
    if flag(input, "sameMessage") {
        return Ok(json!({"kind": "started"}));
    }
    if count(input, "openCount")? > 0 {
        return Ok(json!({"kind": "skip"}));
    }
    Ok(json!({"kind": "start"}))
}

fn mention_result(input: &Map<String, Value>) -> Result<Value, String> {
    Ok(Value::String(
        (if flag(input, "started") { "started" } else { "skipped" }).to_string(),
    ))
}

fn graph_events() -> &'static [&'static str] {
    &[
        "issue.opened",
        "issue.closed",
        "issue.labeled",
        "pr.opened",
        "pr.updated",
        "pr.reviewRequested",
        "pr.reviewSubmitted",
        "pr.checksFailed",
        "pr.merged",
        "comment",
        "mention",
        "assigned",
    ]
}

fn github_trigger_selection(input: &Map<String, Value>) -> Result<Value, String> {
    let workflows = array_field(input, "workflows")?;
    let mut selected: Vec<Value> = Vec::new();
    for workflow in workflows {
        let Some(workflow) = workflow.as_object() else {
            continue;
        };
        if flag(workflow, "paused") || flag(workflow, "needsNewerApp") {
            continue;
        }
        let workflow_id = text_field(workflow, "workflowId")?;
        let nodes = array_field(workflow, "nodes")?;
        for node in nodes {
            let Some(node) = node.as_object() else {
                continue;
            };
            let event = optional_text(node, "event").unwrap_or("");
            if !graph_events().contains(&event) {
                continue;
            }
            let repositories = string_list(node, "repositories")?;
            if repositories.is_empty() {
                continue;
            }
            selected.push(json!({
                "workflowId": workflow_id,
                "nodeId": text_field(node, "id")?,
                "event": event,
                "repositories": repositories,
            }));
        }
    }
    Ok(Value::Array(selected))
}

fn github_watched_repositories(input: &Map<String, Value>) -> Result<Value, String> {
    let triggers = array_field(input, "triggers")?;
    let mut seen: HashSet<String> = HashSet::new();
    let mut repositories: Vec<String> = Vec::new();
    for trigger in triggers {
        let Some(trigger) = trigger.as_object() else {
            continue;
        };
        for repository in string_list(trigger, "repositories")? {
            if seen.insert(repository.clone()) {
                repositories.push(repository);
            }
        }
    }
    Ok(json!(repositories))
}

fn github_chain_too_long(input: &Map<String, Value>) -> Result<Value, String> {
    let chain = count(input, "count")?;
    Ok(json!(chain >= 3))
}

fn github_start_waiting_policy(input: &Map<String, Value>) -> Result<Value, String> {
    let action = if flag(input, "runOpen") {
        "continue"
    } else if !flag(input, "detailPresent") || !flag(input, "triggerFound") || flag(input, "paused") {
        "refused"
    } else if flag(input, "causedByBot") && flag(input, "chainTooLong") {
        "chain"
    } else {
        "start"
    };
    Ok(Value::String(action.to_string()))
}

fn github_receive_policy(input: &Map<String, Value>) -> Result<Value, String> {
    if flag(input, "hasDelivery") {
        return Ok(json!({"kind": "continue"}));
    }
    if flag(input, "filterRefuses") {
        return Ok(json!({"kind": "skip", "reason": "filter"}));
    }
    let caused_by_bot = flag(input, "causedByBot");
    if caused_by_bot && flag(input, "selfCaused") {
        return Ok(json!({"kind": "skip", "reason": "self"}));
    }
    if caused_by_bot && flag(input, "chainTooLong") {
        return Ok(json!({"kind": "skip", "reason": "chain"}));
    }
    if flag(input, "itemBusy") {
        return Ok(json!({"kind": "waiting"}));
    }
    if !flag(input, "detailPresent") {
        return Ok(json!({"kind": "skip", "reason": "refused"}));
    }
    Ok(json!({"kind": "start"}))
}

fn github_offline_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let triggers = array_field(input, "triggers")?;
    let mut deliveries: Vec<Value> = Vec::new();
    let mut workflow_ids: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for trigger in triggers {
        let Some(trigger) = trigger.as_object() else {
            continue;
        };
        let workflow_id = text_field(trigger, "workflowId")?;
        deliveries.push(json!({
            "workflowId": workflow_id,
            "nodeId": text_field(trigger, "nodeId")?,
            "event": text_field(trigger, "event")?,
        }));
        if seen.insert(workflow_id.to_string()) {
            workflow_ids.push(workflow_id.to_string());
        }
    }
    Ok(json!({
        "deliveries": deliveries,
        "workflowIds": workflow_ids,
    }))
}

fn github_last_event_eligibility(input: &Map<String, Value>) -> Result<Value, String> {
    let eligible = flag(input, "triggerPresent")
        && count(input, "repositoriesCount")? > 0
        && optional_text(input, "event").is_some_and(|event| graph_events().contains(&event));
    Ok(json!(eligible))
}

fn github_repository_matches(input: &Map<String, Value>) -> Result<Value, String> {
    let repository = text_field(input, "repository")?.to_lowercase();
    let matches = string_list(input, "repositories")?
        .iter()
        .any(|name| name.to_lowercase() == repository);
    Ok(json!(matches))
}

fn github_first_matching_fact(input: &Map<String, Value>) -> Result<Value, String> {
    let candidates = array_field(input, "candidates")?;
    for (index, candidate) in candidates.iter().enumerate() {
        let Some(candidate) = candidate.as_object() else {
            continue;
        };
        if flag(candidate, "present") && flag(candidate, "matches") && !flag(candidate, "filterRefuses") {
            return Ok(json!(index));
        }
    }
    Ok(Value::Null)
}

fn github_choice_merge(input: &Map<String, Value>) -> Result<Value, String> {
    let choose_labels = flag(input, "chooseLabels");
    let choose_person = flag(input, "choosePerson");
    let labels = string_list(input, "labels")?;
    let people = string_list(input, "people")?;
    if (choose_labels || choose_person) && !flag(input, "chosenPresent") {
        return Ok(json!({
            "kind": "fail",
            "errorKey": "error.workflow.githubChoseNothing",
        }));
    }
    let chosen_labels = string_list(input, "chosenLabels")?;
    let chosen_people = string_list(input, "chosenPeople")?;
    Ok(json!({
        "kind": "ok",
        "labels": if choose_labels { chosen_labels } else { labels },
        "people": if choose_person { chosen_people } else { people },
    }))
}

fn github_start_failure(input: &Map<String, Value>) -> Result<Value, String> {
    let code = text_field(input, "code")?;
    if code == "unreachable" && !flag(input, "repeatable") {
        return Ok(json!({
            "kind": "key",
            "errorKey": "error.workflow.githubUncertain",
        }));
    }
    Ok(json!({
        "kind": "message",
        "message": text_field(input, "message")?,
    }))
}

const WORKFLOW_ANSWER_MAX_FIELDS: usize = 20;
const ANSWER_FIELD_NAME: &str =
    r"^(?:[A-Za-z][A-Za-z0-9_]{0,39}|_(?:[A-Za-z0-9][A-Za-z0-9_]{0,38})?)$";
const ANSWER_TEMPLATE: &str = r"\{\{\s*([A-Za-z_][A-Za-z0-9_]{0,39})\s*\}\}";
const DECIMAL_RE: &str = r"^[+-]?(?:\d+(?:\.\d*)?|\.\d+)(?:[eE][+-]?\d+)?$";

fn answer_field_regex() -> &'static Regex {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(ANSWER_FIELD_NAME).expect("answer field"));
    &RE
}

fn answer_template_regex() -> &'static Regex {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(ANSWER_TEMPLATE).expect("answer template"));
    &RE
}

fn decimal_regex() -> &'static Regex {
    static RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(DECIMAL_RE).expect("decimal"));
    &RE
}

#[derive(Clone)]
struct AnswerField {
    name: String,
    field_type: String,
    labels: Vec<String>,
    optional: bool,
}

impl AnswerField {
    fn to_value(&self) -> Value {
        json!({
            "name": self.name,
            "type": self.field_type,
            "labels": self.labels,
            "optional": self.optional,
        })
    }
}

fn answer_type(text: &str) -> Option<(String, Vec<String>)> {
    let raw_word = text.to_lowercase();
    let word = raw_word.split_whitespace().collect::<Vec<_>>().join(" ");
    let type_word = if word.is_empty() { "text".to_string() } else { word.clone() };
    let known = match type_word.as_str() {
        "text" | "string" => Some("text"),
        "number" | "float" => Some("number"),
        "integer" | "int" => Some("integer"),
        "yes/no" | "yesno" | "boolean" | "bool" => Some("yes/no"),
        "list" | "list of text" | "text[]" | "string[]" | "array" => Some("list"),
        _ => None,
    };
    if let Some(field_type) = known {
        return Some((field_type.to_string(), Vec::new()));
    }
    let listed = if word.starts_with("one of ") {
        text.trim().chars().skip("one of ".len()).collect::<String>()
    } else {
        text.to_string()
    };
    let separator = if listed.contains('|') {
        Some('|')
    } else if word.starts_with("one of ") {
        Some(',')
    } else {
        None
    };
    let separator = separator?;
    let mut labels: Vec<String> = Vec::new();
    for raw in listed.split(separator) {
        let mut label = raw.trim();
        if label.starts_with('"') || label.starts_with('\'') {
            label = &label[1..];
        }
        if label.ends_with('"') || label.ends_with('\'') {
            if !label.is_empty() {
                label = &label[..label.len() - 1];
            }
        }
        if !label.is_empty() && !labels.iter().any(|entry| entry == label) {
            labels.push(label.to_string());
        }
    }
    Some(("choice".to_string(), labels))
}

fn parse_workflow_answer_spec(text: &str) -> (Vec<AnswerField>, Vec<Value>) {
    let mut fields: Vec<AnswerField> = Vec::new();
    let mut problems: Vec<Value> = Vec::new();
    let lines: Vec<&str> = text
        .split(['\n', ';'])
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect();
    for line in lines {
        let colon = line.find(':');
        let raw_name = match colon {
            Some(index) => line[..index].trim(),
            None => line.trim(),
        };
        let optional = raw_name.ends_with('?');
        let name = if optional {
            raw_name[..raw_name.len() - 1].trim()
        } else {
            raw_name
        };
        if !answer_field_regex().is_match(name) {
            problems.push(json!({"code": "name", "line": line}));
            continue;
        }
        if fields.iter().any(|field| field.name == name) {
            problems.push(json!({"code": "duplicate", "name": name}));
            continue;
        }
        let type_text = match colon {
            Some(index) => line[index + 1..].trim(),
            None => "text",
        };
        let Some((field_type, labels)) = answer_type(type_text) else {
            problems.push(json!({"code": "type", "name": name, "type": type_text}));
            continue;
        };
        if field_type == "choice" && labels.len() < 2 {
            problems.push(json!({"code": "labels", "name": name}));
            continue;
        }
        fields.push(AnswerField {
            name: name.to_string(),
            field_type,
            labels,
            optional,
        });
    }
    if fields.len() > WORKFLOW_ANSWER_MAX_FIELDS {
        problems.push(json!({"code": "many"}));
        fields.truncate(WORKFLOW_ANSWER_MAX_FIELDS);
    }
    (fields, problems)
}

fn node_answer_fields(node: &Map<String, Value>) -> Vec<AnswerField> {
    let kind = optional_text(node, "kind").unwrap_or("");
    let fields = match node.get("fields").and_then(Value::as_object) {
        Some(fields) => fields,
        None => return Vec::new(),
    };
    let gives = match kind {
        "agent" | "llm" => true,
        "trigger" => optional_text(fields, "trigger") == Some("webhook"),
        _ => false,
    };
    if !gives {
        return Vec::new();
    }
    let spec = optional_text(fields, "answer").unwrap_or("");
    if trim_js(spec).is_empty() {
        return Vec::new();
    }
    parse_workflow_answer_spec(spec).0
}

fn answer_fields_value(fields: &[AnswerField]) -> Value {
    Value::Array(fields.iter().map(AnswerField::to_value).collect())
}

fn answer_fields_op(input: &Map<String, Value>) -> Result<Value, String> {
    let node = input.get("node").and_then(Value::as_object).ok_or_else(invalid)?;
    Ok(answer_fields_value(&node_answer_fields(node)))
}

fn type_hint(field: &AnswerField) -> String {
    match field.field_type.as_str() {
        "choice" => {
            let labels = field
                .labels
                .iter()
                .map(|label| serde_json::to_string(label).unwrap_or_default())
                .collect::<Vec<_>>()
                .join(", ");
            format!("one of {labels}")
        }
        "yes/no" => "true or false".to_string(),
        "list" => "list of text".to_string(),
        other => other.to_string(),
    }
}

fn workflow_answer_instruction(fields: &[AnswerField]) -> String {
    fields
        .iter()
        .map(|field| {
            format!(
                "- {}: {}{}",
                field.name,
                type_hint(field),
                if field.optional { ", optional" } else { "" }
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn answer_instruction_op(input: &Map<String, Value>) -> Result<Value, String> {
    let fields = parse_answer_fields(input.get("fields").ok_or_else(invalid)?)?;
    Ok(Value::String(workflow_answer_instruction(&fields)))
}

fn parse_answer_fields(value: &Value) -> Result<Vec<AnswerField>, String> {
    let items = value.as_array().ok_or_else(invalid)?;
    let mut fields: Vec<AnswerField> = Vec::new();
    for item in items {
        let record = item.as_object().ok_or_else(invalid)?;
        let labels = match record.get("labels") {
            Some(Value::Array(values)) => values
                .iter()
                .map(|value| value.as_str().map(str::to_string).ok_or_else(invalid))
                .collect::<Result<Vec<_>, _>>()?,
            _ => return Err(invalid()),
        };
        fields.push(AnswerField {
            name: text_field(record, "name")?.to_string(),
            field_type: text_field(record, "type")?.to_string(),
            labels,
            optional: required_flag(record, "optional")?,
        });
    }
    Ok(fields)
}

fn extra_key_problems(fields: &[AnswerField], record: &Map<String, Value>, extra_keys: &str) -> Vec<Value> {
    if extra_keys == "ignore" {
        return Vec::new();
    }
    let names: HashSet<&str> = fields.iter().map(|field| field.name.as_str()).collect();
    let folded: HashSet<String> = fields.iter().map(|field| field.name.to_lowercase()).collect();
    record
        .keys()
        .filter(|key| !names.contains(key.as_str()) && (extra_keys == "refuse" || folded.contains(&key.to_lowercase())))
        .map(|key| json!({"name": key, "problem": "unknown"}))
        .collect()
}

fn js_value_text(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => {
            if let Some(integer) = number.as_i64() {
                integer.to_string()
            } else if let Some(unsigned) = number.as_u64() {
                unsigned.to_string()
            } else {
                number.as_f64().map(|value| value.to_string()).unwrap_or_default()
            }
        }
        Value::String(text) => text.clone(),
        other => other.to_string(),
    }
}

fn answer_value(field: &AnswerField, raw: &Value) -> Result<Value, String> {
    match field.field_type.as_str() {
        "text" => match raw {
            Value::String(text) => Ok(Value::String(trim_js(text).to_string())),
            Value::Number(_) | Value::Bool(_) => Ok(Value::String(js_value_text(raw))),
            _ => Err("type".to_string()),
        },
        "number" | "integer" => {
            let number = match raw {
                Value::Number(number) => number.as_f64().unwrap_or(f64::NAN),
                Value::String(text) => {
                    let trimmed = trim_js(text);
                    if decimal_regex().is_match(trimmed) {
                        trimmed.parse::<f64>().unwrap_or(f64::NAN)
                    } else {
                        f64::NAN
                    }
                }
                _ => f64::NAN,
            };
            let fits = if field.field_type == "integer" {
                number.is_finite() && number.fract() == 0.0 && number.abs() <= 9_007_199_254_740_991.0
            } else {
                number.is_finite()
            };
            if !fits {
                return Err("type".to_string());
            }
            if field.field_type == "integer" {
                Ok(json!(number as i64))
            } else if number.fract() == 0.0 && number.abs() <= 9_007_199_254_740_991.0 {
                Ok(json!(number as i64))
            } else {
                Ok(json!(number))
            }
        }
        "yes/no" => match raw {
            Value::Bool(flag) => Ok(Value::Bool(*flag)),
            Value::String(text) => match trim_js(text).to_lowercase().as_str() {
                "true" | "yes" => Ok(Value::Bool(true)),
                "false" | "no" => Ok(Value::Bool(false)),
                _ => Err("type".to_string()),
            },
            _ => Err("type".to_string()),
        },
        "list" => {
            let items = raw.as_array().ok_or_else(|| "type".to_string())?;
            let mut texts: Vec<Value> = Vec::new();
            for item in items {
                match item {
                    Value::String(text) => {
                        let trimmed = trim_js(text);
                        if !trimmed.is_empty() {
                            texts.push(Value::String(trimmed.to_string()));
                        }
                    }
                    Value::Number(_) => {
                        let text = js_value_text(item);
                        if !text.is_empty() {
                            texts.push(Value::String(text));
                        }
                    }
                    _ => return Err("type".to_string()),
                }
            }
            Ok(Value::Array(texts))
        }
        "choice" => {
            let text = raw.as_str().ok_or_else(|| "type".to_string())?;
            let word = trim_js(text).to_lowercase();
            field
                .labels
                .iter()
                .find(|label| label.to_lowercase() == word)
                .map(|label| Value::String(label.clone()))
                .ok_or_else(|| "label".to_string())
        }
        _ => Err("type".to_string()),
    }
}

fn is_blank(value: &Value) -> bool {
    match value {
        Value::String(text) => text.is_empty(),
        Value::Array(items) => items.is_empty(),
        _ => false,
    }
}

fn check_workflow_answer(
    fields: &[AnswerField],
    value: &Value,
    extra_keys: &str,
    empty_list: &str,
) -> (Map<String, Value>, Vec<Value>) {
    let empty = Map::new();
    let record = value.as_object().unwrap_or(&empty);
    let mut entries: Vec<(String, Value)> = Vec::new();
    let mut problems = extra_key_problems(fields, record, extra_keys);
    for field in fields {
        let raw = record.get(&field.name);
        let absent = raw.is_none_or(Value::is_null);
        let empty_string = raw.is_some_and(|value| value == &Value::String(String::new()));
        let present_raw = raw.cloned().unwrap_or(Value::Null);
        let checked = if absent || empty_string {
            None
        } else {
            Some(answer_value(field, &present_raw))
        };
        match checked {
            Some(Err(problem)) => problems.push(json!({"name": field.name, "problem": problem})),
            Some(Ok(value)) if !is_blank(&value) => entries.push((field.name.clone(), value)),
            Some(Ok(value)) => {
                if field.optional {
                    continue;
                }
                let is_empty_list = present_raw.as_array().is_some_and(Vec::is_empty);
                if empty_list == "given" && is_empty_list {
                    entries.push((field.name.clone(), value));
                } else {
                    problems.push(json!({
                        "name": field.name,
                        "problem": if absent { "missing" } else { "empty" },
                    }));
                }
            }
            None => {
                if field.optional {
                    continue;
                }
                let is_empty_list = present_raw.as_array().is_some_and(Vec::is_empty);
                if empty_list == "given" && is_empty_list {
                    entries.push((field.name.clone(), Value::Array(Vec::new())));
                } else {
                    problems.push(json!({
                        "name": field.name,
                        "problem": if absent { "missing" } else { "empty" },
                    }));
                }
            }
        }
    }
    let mut answer = Map::new();
    for (name, value) in entries {
        answer.insert(name, value);
    }
    (answer, problems)
}

fn answer_problem_text(problem: &Value) -> String {
    let name = problem.get("name").and_then(Value::as_str).unwrap_or("");
    match problem.get("problem").and_then(Value::as_str).unwrap_or("") {
        "missing" => format!("{name} is missing"),
        "empty" => format!("{name} is empty"),
        "label" => format!("{name} is not one of the labels"),
        "unknown" => format!("{name} is not one of the fields (names are case-sensitive)"),
        "json" => "the reply has no JSON object".to_string(),
        "type" => format!("{name} has the wrong type"),
        _ => String::new(),
    }
}

fn workflow_answer_fix_text(problems: &[Value]) -> String {
    problems.iter().map(answer_problem_text).collect::<Vec<_>>().join("; ")
}

fn answer_fix_text_op(input: &Map<String, Value>) -> Result<Value, String> {
    let problems = array_field(input, "problems")?;
    Ok(Value::String(workflow_answer_fix_text(problems)))
}

fn problem_names(problems: &[Value]) -> String {
    problems
        .iter()
        .filter_map(|problem| problem.get("name").and_then(Value::as_str))
        .collect::<Vec<_>>()
        .join(", ")
}

fn answer_problem_names_op(input: &Map<String, Value>) -> Result<Value, String> {
    let names = string_list(input, "names")?;
    Ok(Value::String(names.join(", ")))
}

fn last_json_object(text: &str) -> Option<Map<String, Value>> {
    let characters: Vec<char> = text.chars().collect();
    let mut found: Option<Map<String, Value>> = None;
    let mut start_index = characters.iter().position(|character| *character == '{');
    while let Some(start) = start_index {
        let end = balanced_end(&characters, start);
        match end {
            None => {
                start_index = characters
                    .iter()
                    .enumerate()
                    .skip(start + 1)
                    .find(|(_, character)| **character == '{')
                    .map(|(index, _)| index);
            }
            Some(end) => {
                let candidate: String = characters[start..=end].iter().collect();
                match serde_json::from_str::<Value>(&candidate) {
                    Ok(Value::Object(record)) => {
                        found = Some(record);
                        start_index = characters
                            .iter()
                            .enumerate()
                            .skip(end + 1)
                            .find(|(_, character)| **character == '{')
                            .map(|(index, _)| index);
                    }
                    _ => {
                        start_index = characters
                            .iter()
                            .enumerate()
                            .skip(start + 1)
                            .find(|(_, character)| **character == '{')
                            .map(|(index, _)| index);
                    }
                }
            }
        }
    }
    found
}

fn balanced_end(characters: &[char], start: usize) -> Option<usize> {
    let mut depth = 0i64;
    let mut in_string = false;
    let mut escaped = false;
    for (index, character) in characters.iter().enumerate().skip(start) {
        if in_string {
            if escaped {
                escaped = false;
            } else if *character == '\\' {
                escaped = true;
            } else if *character == '"' {
                in_string = false;
            }
        } else if *character == '"' {
            in_string = true;
        } else if *character == '{' {
            depth += 1;
        } else if *character == '}' {
            depth -= 1;
            if depth == 0 {
                return Some(index);
            }
        }
    }
    None
}

fn unwrapped_answer(fields: &[AnswerField], record: Map<String, Value>) -> Map<String, Value> {
    if record.len() == 1
        && let Some(Value::Object(wrapped)) = record.get("answer")
        && !fields.iter().any(|field| field.name == "answer")
    {
        return wrapped.clone();
    }
    record
}

fn read_answer(fields: &[AnswerField], text: &str) -> Value {
    let Some(record) = last_json_object(text) else {
        return json!({"problems": [{
            "name": fields.iter().map(|field| field.name.as_str()).collect::<Vec<_>>().join(", "),
            "problem": "json",
        }]});
    };
    read_given_answer(fields, &Value::Object(unwrapped_answer(fields, record)))
}

fn read_given_answer(fields: &[AnswerField], value: &Value) -> Value {
    let (answer, problems) = check_workflow_answer(fields, value, "refuse", "given");
    if !problems.is_empty() {
        return json!({"problems": problems});
    }
    let raw = serde_json::to_string(&Value::Object(answer)).unwrap_or_else(|_| "{}".to_string());
    json!({"output": raw})
}

fn read_answer_op(input: &Map<String, Value>) -> Result<Value, String> {
    let fields = parse_answer_fields(input.get("fields").ok_or_else(invalid)?)?;
    let text = text_field(input, "text")?;
    Ok(read_answer(&fields, text))
}

fn read_given_answer_op(input: &Map<String, Value>) -> Result<Value, String> {
    let fields = parse_answer_fields(input.get("fields").ok_or_else(invalid)?)?;
    let value = input.get("value").cloned().unwrap_or(Value::Null);
    Ok(read_given_answer(&fields, &value))
}

fn answer_value_text(value: Option<&Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::Bool(flag)) => if *flag { "yes" } else { "no" }.to_string(),
        Some(Value::Array(items)) => items
            .iter()
            .map(|item| item.as_str().unwrap_or("").to_string())
            .collect::<Vec<_>>()
            .join(", "),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Number(number)) => js_value_text(&Value::Number(number.clone())),
        Some(other) => js_value_text(other),
    }
}

fn answer_lines(answer: &Map<String, Value>) -> String {
    answer
        .iter()
        .map(|(name, value)| format!("{name}: {}", answer_value_text(Some(value))))
        .collect::<Vec<_>>()
        .join("\n")
}

fn merge_answer_maps(first: &Map<String, Value>, second: &Map<String, Value>) -> Map<String, Value> {
    let mut merged = first.clone();
    for (key, value) in second {
        merged.insert(key.clone(), value.clone());
    }
    merged
}

fn merge_answers_op(input: &Map<String, Value>) -> Result<Value, String> {
    let answers = array_field(input, "answers")?;
    let mut merged = Map::new();
    for answer in answers {
        if let Some(record) = answer.as_object() {
            merged = merge_answer_maps(&merged, record);
        }
    }
    Ok(json!({
        "answer": Value::Object(merged.clone()),
        "lines": answer_lines(&merged),
    }))
}

fn fill_template(text: &str, values: &HashMap<String, String>) -> String {
    if !text.contains("{{") {
        return text.to_string();
    }
    answer_template_regex()
        .replace_all(text, |captures: &regex::Captures| {
            let name = captures.get(1).map(|value| value.as_str()).unwrap_or("");
            values.get(name).cloned().unwrap_or_else(|| captures[0].to_string())
        })
        .to_string()
}

fn template_values_from(input: &Map<String, Value>) -> Result<HashMap<String, String>, String> {
    let entries = input.get("values").and_then(Value::as_array).ok_or_else(invalid)?;
    let mut values = HashMap::new();
    for entry in entries {
        let pair = entry.as_array().ok_or_else(invalid)?;
        if pair.len() < 2 {
            return Err(invalid());
        }
        let key = pair[0].as_str().ok_or_else(invalid)?;
        let value = pair[1].as_str().ok_or_else(invalid)?;
        values.insert(key.to_string(), value.to_string());
    }
    Ok(values)
}

fn template_fill_op(input: &Map<String, Value>) -> Result<Value, String> {
    let values = template_values_from(input)?;
    Ok(Value::String(fill_template(text_field(input, "text")?, &values)))
}

fn template_names_op(input: &Map<String, Value>) -> Result<Value, String> {
    let text = text_field(input, "text")?;
    let mut names: Vec<String> = Vec::new();
    for captures in answer_template_regex().captures_iter(text) {
        if let Some(name) = captures.get(1) {
            let name = name.as_str().to_string();
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    Ok(json!(names))
}

fn answer_schema_op(input: &Map<String, Value>) -> Result<Value, String> {
    let fields = parse_answer_fields(input.get("fields").ok_or_else(invalid)?)?;
    let mut properties = Map::new();
    let mut required: Vec<Value> = Vec::new();
    for field in &fields {
        let mut schema = Map::new();
        match field.field_type.as_str() {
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
                schema.insert("items".to_string(), json!({"type": "string"}));
            }
            "choice" => {
                schema.insert("type".to_string(), Value::String("string".to_string()));
                schema.insert("enum".to_string(), json!(field.labels));
            }
            _ => return Err(invalid()),
        }
        properties.insert(field.name.clone(), Value::Object(schema));
        if !field.optional {
            required.push(Value::String(field.name.clone()));
        }
    }
    Ok(json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false,
    }))
}

#[derive(Clone)]
struct GNode {
    id: String,
    kind: String,
    at: Option<(f64, f64)>,
    fields: Map<String, Value>,
}

#[derive(Clone)]
struct GEdge {
    id: String,
    from: String,
    to: String,
    edge_type: String,
    branch: Option<String>,
}

fn parse_graph(graph: &Value) -> Result<(Vec<GNode>, Vec<GEdge>), String> {
    let object = graph.as_object().ok_or_else(invalid)?;
    let nodes_value = array_field(object, "nodes")?;
    let edges_value = array_field(object, "edges")?;
    let mut nodes: Vec<GNode> = Vec::new();
    for node in nodes_value {
        let record = node.as_object().ok_or_else(invalid)?;
        let at = record.get("at").and_then(Value::as_object).and_then(|point| {
            Some((
                point.get("x").and_then(Value::as_f64)?,
                point.get("y").and_then(Value::as_f64)?,
            ))
        });
        let fields = record
            .get("fields")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        nodes.push(GNode {
            id: text_field(record, "id")?.to_string(),
            kind: text_field(record, "kind")?.to_string(),
            at,
            fields,
        });
    }
    let mut edges: Vec<GEdge> = Vec::new();
    for edge in edges_value {
        let record = edge.as_object().ok_or_else(invalid)?;
        edges.push(GEdge {
            id: text_field(record, "id")?.to_string(),
            from: text_field(record, "from")?.to_string(),
            to: text_field(record, "to")?.to_string(),
            edge_type: text_field(record, "type")?.to_string(),
            branch: optional_text(record, "branch").map(str::to_string),
        });
    }
    Ok((nodes, edges))
}

fn is_step_kind(kind: &str) -> bool {
    !matches!(kind, "text" | "note" | "shape")
}

fn graph_edges_by(edges: &[GEdge], to_end: bool) -> HashMap<String, Vec<GEdge>> {
    let mut map: HashMap<String, Vec<GEdge>> = HashMap::new();
    for edge in edges {
        let key = if to_end { &edge.to } else { &edge.from };
        map.entry(key.clone()).or_default().push(edge.clone());
    }
    map
}

fn graph_reached_by(origin: &str, edges: &HashMap<String, Vec<GEdge>>, to_end: bool) -> Vec<String> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut order: Vec<String> = Vec::new();
    let mut pending: Vec<String> = vec![origin.to_string()];
    seen.insert(origin.to_string());
    order.push(origin.to_string());
    while let Some(id) = pending.pop() {
        if let Some(list) = edges.get(&id) {
            for edge in list {
                let next_id = if to_end { &edge.to } else { &edge.from };
                if seen.contains(next_id) {
                    continue;
                }
                seen.insert(next_id.clone());
                order.push(next_id.clone());
                pending.push(next_id.clone());
            }
        }
    }
    order
}

fn graph_walk_order(nodes: &[GNode], edges: &[GEdge]) -> (HashMap<String, usize>, bool) {
    let next = graph_edges_by(edges, false);
    let entered: HashSet<String> = edges.iter().map(|edge| edge.to.clone()).collect();
    let mut starts: Vec<String> = nodes
        .iter()
        .filter(|node| !entered.contains(&node.id))
        .map(|node| node.id.clone())
        .collect();
    starts.extend(
        nodes
            .iter()
            .filter(|node| entered.contains(&node.id))
            .map(|node| node.id.clone()),
    );
    let mut order: HashMap<String, usize> = HashMap::new();
    let mut open: HashSet<String> = HashSet::new();
    let mut cyclic = false;
    for start in starts {
        if order.contains_key(&start) {
            continue;
        }
        order.insert(start.clone(), order.len());
        open.insert(start.clone());
        let mut stack: Vec<(String, usize)> = vec![(start, 0)];
        while !stack.is_empty() {
            let top_index = stack.len() - 1;
            let (top_id, top_edge_index) = stack[top_index].clone();
            let edge = next.get(&top_id).and_then(|list| list.get(top_edge_index)).cloned();
            match edge {
                None => {
                    stack.pop();
                    open.remove(&top_id);
                }
                Some(edge) => {
                    stack[top_index].1 += 1;
                    if open.contains(&edge.to) {
                        cyclic = true;
                    } else if !order.contains_key(&edge.to) {
                        order.insert(edge.to.clone(), order.len());
                        open.insert(edge.to.clone());
                        stack.push((edge.to.clone(), 0));
                    }
                }
            }
        }
    }
    (order, cyclic)
}

fn graph_top_left(ids: &[String], place: &HashMap<String, Option<(f64, f64)>>) -> Vec<String> {
    let placed: Vec<String> = ids
        .iter()
        .filter(|id| matches!(place.get(*id), Some(Some(_))))
        .cloned()
        .collect();
    if placed.len() < ids.len() {
        return ids.to_vec();
    }
    let min_x = placed
        .iter()
        .filter_map(|id| place.get(id).and_then(|point| point.map(|point| point.0)))
        .fold(f64::INFINITY, f64::min);
    let left: Vec<String> = placed
        .into_iter()
        .filter(|id| place.get(id).and_then(|point| point.map(|point| point.0)) == Some(min_x))
        .collect();
    let min_y = left
        .iter()
        .filter_map(|id| place.get(id).and_then(|point| point.map(|point| point.1)))
        .fold(f64::INFINITY, f64::min);
    left.into_iter()
        .filter(|id| place.get(id).and_then(|point| point.map(|point| point.1)) == Some(min_y))
        .collect()
}

fn graph_first_reached(ids: &[String], order: &HashMap<String, usize>) -> String {
    let mut best = ids[0].clone();
    for id in &ids[1..] {
        let candidate = order.get(id).copied().unwrap_or(usize::MAX);
        let current = order.get(&best).copied().unwrap_or(usize::MAX);
        if candidate < current {
            best = id.clone();
        }
    }
    best
}

fn graph_loop_groups(group: &[String], inside: &[GEdge]) -> Vec<Vec<String>> {
    let next = graph_edges_by(inside, false);
    let back = graph_edges_by(inside, true);
    let mut placed: HashSet<String> = HashSet::new();
    let mut loops: Vec<Vec<String>> = Vec::new();
    for id in group {
        if placed.contains(id) {
            continue;
        }
        let behind: HashSet<String> = graph_reached_by(id, &back, false).into_iter().collect();
        let forward = graph_reached_by(id, &next, true);
        let loop_set: Vec<String> = forward
            .into_iter()
            .filter(|each| behind.contains(each))
            .collect();
        for each in &loop_set {
            placed.insert(each.clone());
        }
        if loop_set.len() > 1 {
            loops.push(loop_set);
        }
    }
    loops
}

fn workflow_loop_edge_ids(nodes: &[GNode], edges: &[GEdge]) -> HashSet<String> {
    let (order, cyclic) = graph_walk_order(nodes, edges);
    let mut loops: HashSet<String> = edges
        .iter()
        .filter(|edge| edge.from == edge.to)
        .map(|edge| edge.id.clone())
        .collect();
    if !cyclic {
        return loops;
    }
    let place: HashMap<String, Option<(f64, f64)>> =
        nodes.iter().map(|node| (node.id.clone(), node.at)).collect();
    let into = graph_edges_by(edges, true);
    let mut pending: Vec<Vec<String>> = vec![nodes.iter().map(|node| node.id.clone()).collect()];
    while let Some(group) = pending.pop() {
        let group_set: HashSet<String> = group.iter().cloned().collect();
        let inside: Vec<GEdge> = edges
            .iter()
            .filter(|edge| {
                group_set.contains(&edge.from)
                    && group_set.contains(&edge.to)
                    && !loops.contains(&edge.id)
            })
            .cloned()
            .collect();
        for loop_set in graph_loop_groups(&group, &inside) {
            let loop_members: HashSet<String> = loop_set.iter().cloned().collect();
            let entries: Vec<String> = loop_set
                .iter()
                .filter(|id| {
                    into.get(*id).is_some_and(|list| {
                        list.iter().any(|edge| !loop_members.contains(&edge.from))
                    })
                })
                .cloned()
                .collect();
            let start = if !entries.is_empty() {
                let top = graph_top_left(&entries, &place);
                graph_first_reached(&top, &order)
            } else {
                graph_first_reached(&loop_set, &order)
            };
            for edge in &inside {
                if edge.to == start && loop_members.contains(&edge.from) {
                    loops.insert(edge.id.clone());
                }
            }
            pending.push(loop_set);
        }
    }
    loops
}

fn graph_loop_edges_op(input: &Map<String, Value>) -> Result<Value, String> {
    let graph = input.get("graph").ok_or_else(invalid)?;
    let (nodes, edges) = parse_graph(graph)?;
    let mut loops: Vec<String> = workflow_loop_edge_ids(&nodes, &edges).into_iter().collect();
    loops.sort();
    Ok(json!(loops))
}

fn port_supports(kind: &str, edge_type: &str, outgoing: bool) -> bool {
    let all = ["text", "image", "file"];
    let (inputs, outputs): (&[&str], &[&str]) = match kind {
        "trigger" | "prompt" => (&[], &["text"]),
        "asset" => (&[], &all),
        "llm" | "agent" => (&all, &["text"]),
        "image" => (&["text", "image", "file"], &["image", "file"]),
        "condition" | "approval" => (&["text"], &["text"]),
        "output" => (&all, &[]),
        _ => (&[], &[]),
    };
    if outgoing {
        outputs.contains(&edge_type)
    } else {
        inputs.contains(&edge_type)
    }
}

fn graph_problem_op(input: &Map<String, Value>) -> Result<Value, String> {
    let graph = input.get("graph").ok_or_else(invalid)?;
    let (nodes, edges) = parse_graph(graph)?;
    let node_map: HashMap<&str, &GNode> = nodes.iter().map(|node| (node.id.as_str(), node)).collect();
    let mut seen: HashSet<String> = HashSet::new();
    for edge in &edges {
        let (Some(from), Some(to)) = (node_map.get(edge.from.as_str()), node_map.get(edge.to.as_str())) else {
            return Ok(json!({"problem": "port", "edgeId": edge.id}));
        };
        let problem = if !is_step_kind(&from.kind) || !is_step_kind(&to.kind) {
            Some("annotation")
        } else if !port_supports(&from.kind, &edge.edge_type, true)
            || !port_supports(&to.kind, &edge.edge_type, false)
        {
            Some("port")
        } else if from.kind == "condition" {
            if edge.branch.is_none() {
                Some("condition-branch")
            } else {
                None
            }
        } else if edge.branch.is_some() {
            Some("branch")
        } else {
            None
        };
        if let Some(problem) = problem {
            return Ok(json!({"problem": problem, "edgeId": edge.id}));
        }
        let key = format!(
            "{}\u{0}{}\u{0}{}\u{0}{}",
            edge.from,
            edge.to,
            edge.edge_type,
            edge.branch.as_deref().unwrap_or("")
        );
        if !seen.insert(key) {
            return Ok(json!({"problem": "duplicate", "edgeId": edge.id}));
        }
    }
    Ok(Value::Null)
}

fn graph_order(nodes: &[GNode], forward: &[GEdge], scope: &HashSet<String>) -> Vec<String> {
    let edges: Vec<&GEdge> = forward
        .iter()
        .filter(|edge| scope.contains(&edge.from) && scope.contains(&edge.to))
        .collect();
    let mut remaining: HashMap<String, i64> = scope.iter().map(|id| (id.clone(), 0)).collect();
    for edge in &edges {
        *remaining.entry(edge.to.clone()).or_insert(0) += 1;
    }
    let owned: Vec<GEdge> = edges.into_iter().cloned().collect();
    let next: HashMap<String, Vec<GEdge>> = graph_edges_by(&owned, false);
    let mut ready: VecDeque<String> = nodes
        .iter()
        .filter(|node| remaining.get(&node.id) == Some(&0))
        .map(|node| node.id.clone())
        .collect();
    let mut order: Vec<String> = Vec::new();
    while let Some(id) = ready.pop_front() {
        order.push(id.clone());
        if let Some(list) = next.get(&id) {
            for edge in list {
                let left = remaining.get(&edge.to).copied().unwrap_or(1) - 1;
                remaining.insert(edge.to.clone(), left);
                if left == 0 {
                    ready.push_back(edge.to.clone());
                }
            }
        }
    }
    order
}

fn graph_reach(origin: &str, next: &HashMap<String, Vec<GEdge>>) -> Vec<String> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut order: Vec<String> = Vec::new();
    let mut pending: Vec<String> = vec![origin.to_string()];
    seen.insert(origin.to_string());
    order.push(origin.to_string());
    while let Some(id) = pending.pop() {
        if let Some(edges) = next.get(&id) {
            for edge in edges {
                if seen.contains(&edge.to) {
                    continue;
                }
                seen.insert(edge.to.clone());
                order.push(edge.to.clone());
                pending.push(edge.to.clone());
            }
        }
    }
    order
}

fn scope_with_loops(
    nodes: &[GNode],
    edges: &[GEdge],
    trigger_node_id: Option<&str>,
    from_node_id: Option<&str>,
    answered: &HashSet<String>,
    loops: &HashSet<String>,
) -> (Vec<String>, Vec<String>) {
    let steps: Vec<&GNode> = nodes.iter().filter(|node| is_step_kind(&node.kind)).collect();
    let step_map: HashMap<&str, &GNode> = steps.iter().map(|node| (node.id.as_str(), *node)).collect();
    let origin = trigger_node_id.or(from_node_id);
    let Some(origin_id) = origin else {
        return (
            steps.iter().map(|node| node.id.clone()).collect(),
            Vec::new(),
        );
    };
    if !step_map.contains_key(origin_id) {
        return (
            steps.iter().map(|node| node.id.clone()).collect(),
            Vec::new(),
        );
    }
    let forward: Vec<GEdge> = edges
        .iter()
        .filter(|edge| !loops.contains(&edge.id))
        .cloned()
        .collect();
    let ahead: HashSet<String> = graph_reach(origin_id, &graph_edges_by(&forward, false))
        .into_iter()
        .collect();
    let after = graph_reach(origin_id, &graph_edges_by(edges, false));
    let before = graph_edges_by(edges, true);
    let mut nodes_set: HashSet<String> = after.iter().cloned().collect();
    let mut nodes_order: Vec<String> = after.clone();
    let mut reused_set: HashSet<String> = HashSet::new();
    if from_node_id.is_some() {
        for id in &after {
            if !ahead.contains(id) && answered.contains(id) {
                reused_set.insert(id.clone());
            }
        }
    }
    let mut pending: Vec<String> = after
        .into_iter()
        .filter(|id| !reused_set.contains(id))
        .collect();
    while let Some(id) = pending.pop() {
        if let Some(edges) = before.get(&id) {
            for edge in edges {
                let Some(source) = step_map.get(edge.from.as_str()) else {
                    continue;
                };
                if nodes_set.contains(&source.id) {
                    continue;
                }
                if trigger_node_id.is_some() && source.kind == "trigger" {
                    continue;
                }
                nodes_set.insert(source.id.clone());
                nodes_order.push(source.id.clone());
                if from_node_id.is_some() && answered.contains(&source.id) {
                    reused_set.insert(source.id.clone());
                    continue;
                }
                pending.push(source.id.clone());
            }
        }
    }
    let reused = graph_order(nodes, &forward, &reused_set);
    (nodes_order, reused)
}

fn graph_scope_op(input: &Map<String, Value>) -> Result<Value, String> {
    let graph = input.get("graph").ok_or_else(invalid)?;
    let (nodes, edges) = parse_graph(graph)?;
    let loops = workflow_loop_edge_ids(&nodes, &edges);
    let answered: HashSet<String> = input
        .get("answered")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let trigger = optional_text(input, "triggerNodeId");
    let from = optional_text(input, "fromNodeId");
    let (scope, reused) = scope_with_loops(&nodes, &edges, trigger, from, &answered, &loops);
    Ok(json!({"nodes": scope, "reused": reused}))
}

fn run_status_for(stopping: bool, steps: &[Value]) -> &'static str {
    let has = |status: &str| {
        steps.iter().any(|step| {
            step.get("status").and_then(Value::as_str) == Some(status)
        })
    };
    if stopping {
        if has("running") || has("approval") {
            "stopping"
        } else {
            "stopped"
        }
    } else if has("running") {
        "running"
    } else if has("approval") {
        "approval"
    } else if has("failed") {
        "failed"
    } else if has("stopped") {
        "stopped"
    } else {
        "done"
    }
}

fn run_summary_op(input: &Map<String, Value>) -> Result<Value, String> {
    let steps = array_field(input, "steps")?;
    let stopping = flag(input, "stopping");
    let status = run_status_for(stopping, steps);
    let mut counts: Map<String, Value> = Map::new();
    for step_status in ["running", "approval", "done", "failed", "stopped", "skipped"] {
        let total = steps
            .iter()
            .filter(|step| step.get("status").and_then(Value::as_str) == Some(step_status))
            .count();
        counts.insert(step_status.to_string(), json!(total));
    }
    let step_kinds: Vec<Value> = steps
        .iter()
        .filter(|step| step.get("status").and_then(Value::as_str) != Some("skipped"))
        .filter_map(|step| step.get("kind").cloned())
        .collect();
    Ok(json!({"status": status, "counts": counts, "stepKinds": step_kinds}))
}

fn member_sees_op(input: &Map<String, Value>) -> Result<Value, String> {
    let admin = required_flag(input, "admin")?;
    let entries = array_field(input, "entries")?;
    for entry in entries {
        let record = entry.as_object().ok_or_else(invalid)?;
        let level_none = required_flag(record, "levelNone")?;
        let known = required_flag(record, "known")?;
        if level_none || !(admin || known) {
            return Ok(Value::Bool(false));
        }
    }
    Ok(Value::Bool(true))
}

fn member_can_use_op(input: &Map<String, Value>) -> Result<Value, String> {
    let required = input
        .get("requiredRank")
        .and_then(Value::as_i64)
        .ok_or_else(invalid)?;
    let entries = array_field(input, "entries")?;
    for entry in entries {
        let record = entry.as_object().ok_or_else(invalid)?;
        let rank = record.get("rank").and_then(Value::as_i64).ok_or_else(invalid)?;
        if rank < required {
            return Ok(Value::Bool(false));
        }
    }
    Ok(Value::Bool(true))
}

fn workflow_changed_op(input: &Map<String, Value>) -> Result<Value, String> {
    let before = array_field(input, "before")?;
    let after = array_field(input, "after")?;
    let mut pairs: Vec<(String, String)> = Vec::new();
    for item in before {
        let record = item.as_object().ok_or_else(invalid)?;
        pairs.push((text_field(record, "key")?.to_string(), text_field(record, "value")?.to_string()));
    }
    for item in after {
        let record = item.as_object().ok_or_else(invalid)?;
        let key = text_field(record, "key")?;
        let value = text_field(record, "value")?;
        let differs = pairs
            .iter()
            .find(|(entry, _)| entry == key)
            .is_none_or(|(_, before_value)| before_value != value);
        if differs {
            return Ok(Value::Bool(true));
        }
    }
    Ok(Value::Bool(false))
}

fn graph_agent_ids_op(input: &Map<String, Value>) -> Result<Value, String> {
    let graph = input.get("graph").ok_or_else(invalid)?;
    let (nodes, _) = parse_graph(graph)?;
    let mut seen: HashSet<String> = HashSet::new();
    let mut ids: Vec<String> = Vec::new();
    for node in &nodes {
        if node.kind != "agent" {
            continue;
        }
        if let Some(agent_id) = optional_text(&node.fields, "agentId").filter(|value| !value.is_empty())
            && seen.insert(agent_id.to_string())
        {
            ids.push(agent_id.to_string());
        }
    }
    Ok(json!(ids))
}

fn action_value(q: u64, kind: &str, fields: Map<String, Value>) -> Value {
    let mut action = Map::new();
    action.insert("k".to_string(), Value::String(kind.to_string()));
    action.insert("q".to_string(), json!(q));
    for (key, value) in fields {
        action.insert(key, value);
    }
    Value::Object(action)
}

fn end_value(result: Value) -> Value {
    json!({"k": "end", "r": result})
}

fn terminal_step(state: &mut FlowState, q: u64, ctx: &Map<String, Value>, result: Value) -> Value {
    state.drop_session(q);
    if let Some(value) = ctx.get("result") {
        end_value(value.clone())
    } else {
        end_value(result)
    }
}

fn delivery_start(state: &mut FlowState, input: &Map<String, Value>) -> Result<Value, String> {
    let plan = delivery_plan(input)?;
    let kind = plan.get("kind").and_then(Value::as_str).unwrap_or("");
    if kind == "none" {
        return Ok(end_value(json!(false)));
    }
    let mut ctx = Map::new();
    match kind {
        "queue" => {
            ctx.insert("terminal".to_string(), Value::Bool(true));
            let q = state.insert_session(Value::Object(ctx));
            let mut fields = Map::new();
            fields.insert(
                "s".to_string(),
                plan.get("status").cloned().unwrap_or(Value::String(
                    optional_text(input, "deliveryStatus").unwrap_or("").to_string(),
                )),
            );
            return Ok(action_value(q, "queue", fields));
        }
        "freeCompleted" | "fieldsCompleted" => {
            ctx.insert(
                "stage".to_string(),
                Value::String(if kind == "freeCompleted" { "free" } else { "fields" }.to_string()),
            );
            ctx.insert("terminal".to_string(), Value::Bool(false));
            ctx.insert(
                "hasFields".to_string(),
                Value::Bool(kind == "fieldsCompleted"),
            );
            let q = state.insert_session(Value::Object(ctx));
            return Ok(action_value(q, "turn", Map::new()));
        }
        _ => {
            let status = plan.get("status").and_then(Value::as_str).unwrap_or("failed");
            if status == "done" {
                ctx.insert("terminal".to_string(), Value::Bool(true));
                let q = state.insert_session(Value::Object(ctx));
                let mut fields = Map::new();
                fields.insert(
                    "o".to_string(),
                    plan.get("output").cloned().unwrap_or(Value::String(String::new())),
                );
                return Ok(action_value(q, "sd", fields));
            }
            ctx.insert("terminal".to_string(), Value::Bool(true));
            let q = state.insert_session(Value::Object(ctx));
            let mut fields = Map::new();
            if let Some(error) = plan.get("error") {
                fields.insert("s".to_string(), Value::String(status.to_string()));
                fields.insert("e".to_string(), error.clone());
                fields.insert("h".to_string(), Value::Bool(true));
                return Ok(action_value(q, "se", fields));
            }
            fields.insert(
                "x".to_string(),
                Value::String(
                    plan.get("errorKey")
                        .and_then(Value::as_str)
                        .unwrap_or("error.workflow.handoffFailed")
                        .to_string(),
                ),
            );
            fields.insert("s".to_string(), Value::String(status.to_string()));
            return Ok(action_value(q, "sk", fields));
        }
    }
}

fn delivery_step(state: &mut FlowState, input: &Map<String, Value>) -> Result<Value, String> {
    let q = u64_field(input, "q")?;
    let result = input.get("r").cloned().unwrap_or(Value::Null);
    let mut ctx = state
        .sessions
        .get(&q)
        .and_then(Value::as_object)
        .cloned()
        .ok_or_else(invalid)?;
    if flag(&ctx, "terminal") {
        return Ok(terminal_step(state, q, &ctx, result));
    }
    let stage = ctx.get("stage").and_then(Value::as_str).unwrap_or("").to_string();
    match stage.as_str() {
        "free" => {
            let answer = result.as_str();
            let output = match answer {
                Some(text) if !is_no_update_answer(text) => text.to_string(),
                _ => String::new(),
            };
            ctx.insert("terminal".to_string(), Value::Bool(true));
            state.sessions.insert(q, Value::Object(ctx));
            let mut fields = Map::new();
            fields.insert("o".to_string(), Value::String(output));
            Ok(action_value(q, "sd", fields))
        }
        "fields" | "read" => {
            if stage == "fields" {
                let answer = result.as_str();
                let output = match answer {
                    Some(text) if !is_no_update_answer(text) => text.to_string(),
                    _ => String::new(),
                };
                ctx.insert("output".to_string(), Value::String(output.clone()));
                ctx.insert("stage".to_string(), Value::String("read".to_string()));
                state.sessions.insert(q, Value::Object(ctx));
                let mut fields = Map::new();
                fields.insert("o".to_string(), Value::String(output));
                return Ok(action_value(q, "fields", fields));
            }
            let record = result.as_object().cloned().unwrap_or_default();
            let quiet = record.get("q").filter(|value| !value.is_null()).and_then(Value::as_str);
            let read = record.get("r").filter(|value| !value.is_null()).and_then(Value::as_str);
            let output_empty = ctx.get("output").and_then(Value::as_str) == Some("");
            if output_empty && let Some(value) = quiet {
                ctx.insert("terminal".to_string(), Value::Bool(true));
                state.sessions.insert(q, Value::Object(ctx));
                let mut fields = Map::new();
                fields.insert("o".to_string(), Value::String(value.to_string()));
                return Ok(action_value(q, "sd", fields));
            }
            if let Some(value) = read {
                ctx.insert("terminal".to_string(), Value::Bool(true));
                state.sessions.insert(q, Value::Object(ctx));
                let mut fields = Map::new();
                fields.insert("o".to_string(), Value::String(value.to_string()));
                return Ok(action_value(q, "sd", fields));
            }
            let problems = record
                .get("p")
                .cloned()
                .unwrap_or(Value::Array(Vec::new()));
            ctx.insert("problems".to_string(), problems.clone());
            ctx.insert("stage".to_string(), Value::String("fix".to_string()));
            state.sessions.insert(q, Value::Object(ctx));
            let mut fields = Map::new();
            fields.insert("p".to_string(), problems);
            Ok(action_value(q, "askFix", fields))
        }
        "fix" => {
            let fix = result.as_str().unwrap_or("repeated");
            ctx.insert("terminal".to_string(), Value::Bool(true));
            state.sessions.insert(q, Value::Object(ctx.clone()));
            match fix {
                "sent" => Ok(action_value(q, "changed", Map::new())),
                "failed" => {
                    let mut fields = Map::new();
                    fields.insert(
                        "x".to_string(),
                        Value::String("error.workflow.handoffFailed".to_string()),
                    );
                    fields.insert("s".to_string(), Value::String("failed".to_string()));
                    Ok(action_value(q, "sk", fields))
                }
                _ => {
                    let names = ctx
                        .get("problems")
                        .and_then(Value::as_array)
                        .map(|items| problem_names(items))
                        .unwrap_or_default();
                    let mut fields = Map::new();
                    fields.insert(
                        "x".to_string(),
                        Value::String("error.workflow.answerInvalid".to_string()),
                    );
                    fields.insert("s".to_string(), Value::String("failed".to_string()));
                    fields.insert("f".to_string(), json!({"fields": names}));
                    Ok(action_value(q, "sk", fields))
                }
            }
        }
        _ => Err(invalid()),
    }
}

fn generation_start(state: &mut FlowState, input: &Map<String, Value>) -> Result<Value, String> {
    let mut ctx = Map::new();
    for key in ["condition", "hasFields", "input", "prompt"] {
        ctx.insert(key.to_string(), input.get(key).cloned().unwrap_or(Value::Null));
    }
    ctx.insert("stage".to_string(), Value::String("call".to_string()));
    ctx.insert("terminal".to_string(), Value::Bool(false));
    let q = state.insert_session(Value::Object(ctx));
    let mut fields = Map::new();
    fields.insert(
        "p".to_string(),
        input.get("prompt").cloned().unwrap_or(Value::String(String::new())),
    );
    Ok(action_value(q, "call", fields))
}

fn generation_step(state: &mut FlowState, input: &Map<String, Value>) -> Result<Value, String> {
    let q = u64_field(input, "q")?;
    let result = input.get("r").cloned().unwrap_or(Value::Null);
    let mut ctx = state
        .sessions
        .get(&q)
        .and_then(Value::as_object)
        .cloned()
        .ok_or_else(invalid)?;
    if flag(&ctx, "terminal") {
        return Ok(terminal_step(state, q, &ctx, result));
    }
    let stage = ctx.get("stage").and_then(Value::as_str).unwrap_or("").to_string();
    let record = result.as_object().cloned().unwrap_or_default();
    match stage.as_str() {
        "call" => {
            if !flag(&record, "ok") {
                ctx.insert("terminal".to_string(), Value::Bool(true));
                state.sessions.insert(q, Value::Object(ctx));
                let mut fields = Map::new();
                fields.insert(
                    "e".to_string(),
                    record.get("e").cloned().unwrap_or(Value::String(String::new())),
                );
                return Ok(action_value(q, "sf", fields));
            }
            let text = record.get("t").and_then(Value::as_str).unwrap_or("").to_string();
            ctx.insert("answer".to_string(), Value::String(text.clone()));
            if flag(&ctx, "hasFields") {
                ctx.insert("stage".to_string(), Value::String("read".to_string()));
                state.sessions.insert(q, Value::Object(ctx));
                let mut fields = Map::new();
                fields.insert("t".to_string(), Value::String(text));
                return Ok(action_value(q, "read", fields));
            }
            if flag(&ctx, "condition") {
                state.sessions.insert(q, Value::Object(ctx));
                let mut fields = Map::new();
                fields.insert("t".to_string(), Value::String(text));
                return Ok(action_value(q, "condition", fields));
            }
            ctx.insert("terminal".to_string(), Value::Bool(true));
            state.sessions.insert(q, Value::Object(ctx));
            let mut fields = Map::new();
            fields.insert("o".to_string(), Value::String(text));
            Ok(action_value(q, "sd", fields))
        }
        "read" => {
            let read_record = record.clone();
            let has_output = read_record
                .get("o")
                .filter(|value| !value.is_null())
                .and_then(Value::as_str)
                .is_some();
            if has_output {
                let output = read_record
                    .get("o")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                ctx.insert("terminal".to_string(), Value::Bool(true));
                state.sessions.insert(q, Value::Object(ctx));
                let mut fields = Map::new();
                fields.insert("o".to_string(), Value::String(output));
                return Ok(action_value(q, "sd", fields));
            }
            let problems = read_record
                .get("p")
                .cloned()
                .unwrap_or(Value::Array(Vec::new()));
            ctx.insert("problems".to_string(), problems.clone());
            ctx.insert("stage".to_string(), Value::String("ask".to_string()));
            state.sessions.insert(q, Value::Object(ctx));
            let mut fields = Map::new();
            fields.insert("p".to_string(), problems);
            Ok(action_value(q, "ask", fields))
        }
        "ask" => {
            let fix_ask = result.as_str().unwrap_or("").to_string();
            let prompt = ctx.get("prompt").and_then(Value::as_str).unwrap_or("").to_string();
            let answer = ctx.get("answer").and_then(Value::as_str).unwrap_or("").to_string();
            let retry_prompt = format!("{prompt}\n\n--- your answer ---\n{answer}\n\n{fix_ask}");
            ctx.insert("stage".to_string(), Value::String("retry".to_string()));
            state.sessions.insert(q, Value::Object(ctx));
            let mut fields = Map::new();
            fields.insert("p".to_string(), Value::String(retry_prompt));
            Ok(action_value(q, "callRead", fields))
        }
        "retry" => {
            if !flag(&record, "ok") {
                ctx.insert("terminal".to_string(), Value::Bool(true));
                state.sessions.insert(q, Value::Object(ctx));
                let mut fields = Map::new();
                fields.insert(
                    "e".to_string(),
                    record.get("e").cloned().unwrap_or(Value::String(String::new())),
                );
                return Ok(action_value(q, "sf", fields));
            }
            let read_record = record.get("r").and_then(Value::as_object).cloned().unwrap_or_default();
            if let Some(output) = read_record.get("o").and_then(Value::as_str) {
                ctx.insert("terminal".to_string(), Value::Bool(true));
                state.sessions.insert(q, Value::Object(ctx));
                let mut fields = Map::new();
                fields.insert("o".to_string(), Value::String(output.to_string()));
                return Ok(action_value(q, "sd", fields));
            }
            let names = read_record
                .get("p")
                .and_then(Value::as_array)
                .map(|items| problem_names(items))
                .unwrap_or_default();
            ctx.insert("terminal".to_string(), Value::Bool(true));
            state.sessions.insert(q, Value::Object(ctx));
            let mut fields = Map::new();
            fields.insert(
                "x".to_string(),
                Value::String("error.workflow.answerInvalid".to_string()),
            );
            fields.insert("s".to_string(), Value::String("failed".to_string()));
            fields.insert("f".to_string(), json!({"fields": names}));
            Ok(action_value(q, "sk", fields))
        }
        "condition" => {
            let branch = result.as_str().filter(|value| !value.is_empty());
            ctx.insert("terminal".to_string(), Value::Bool(true));
            state.sessions.insert(q, Value::Object(ctx.clone()));
            let mut fields = Map::new();
            if let Some(branch) = branch {
                fields.insert(
                    "o".to_string(),
                    ctx.get("input").cloned().unwrap_or(Value::String(String::new())),
                );
                fields.insert("b".to_string(), Value::String(branch.to_string()));
                Ok(action_value(q, "sd", fields))
            } else {
                fields.insert(
                    "x".to_string(),
                    Value::String("error.workflow.conditionUnclear".to_string()),
                );
                fields.insert("s".to_string(), Value::String("failed".to_string()));
                Ok(action_value(q, "sk", fields))
            }
        }
        _ => Err(invalid()),
    }
}


fn flow_call(q: u64, op: &str, fields: Value) -> Value {
    let mut action = fields.as_object().cloned().unwrap_or_default();
    action.insert("o".to_string(), Value::String(op.to_string()));
    action.insert("q".to_string(), json!(q));
    Value::Object(action)
}

fn flow_end(result: Value) -> Value {
    json!({"o": "end", "r": result})
}

fn new_flow_session(state: &mut FlowState, ctx: Map<String, Value>) -> u64 {
    let q = state.next_session;
    state.next_session += 1;
    state.sessions.insert(q, Value::Object(ctx));
    q
}

fn flow_step_state(state: &mut FlowState, q: u64, result: Value) -> Result<Value, String> {
    let mut ctx = state
        .sessions
        .get(&q)
        .and_then(Value::as_object)
        .cloned()
        .ok_or_else(invalid)?;
    let kind = ctx
        .get("_kind")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let action = match kind.as_str() {
        "webhook" => webhook_flow_step(&mut ctx, q, result)?,
        "ghEvent" => github_event_flow_step(&mut ctx, q, result)?,
        "ghLastFind" => gh_last_find_step(&mut ctx, q, result)?,
        "ghLastBegin" => gh_last_begin_step(&mut ctx, q, result)?,
        "generation" => generation_flow_step(&mut ctx, q, result)?,
        "delivery" => delivery_flow_step(&mut ctx, q, result)?,
        "media" => media_flow_step(&mut ctx, q, result)?,
        "githubChange" => github_change_flow_step(&mut ctx, q, result)?,
        "execute" => execute_flow_step(&mut ctx, q, result)?,
        "mention" => mention_flow_step(&mut ctx, q, result)?,
        "sweepOnce" => sweep_flow_step(&mut ctx, q, result)?,
        "retry" => retry_flow_step(&mut ctx, q, result)?,
        "startRun" => start_run_flow_step(&mut ctx, q, result)?,
        "startWaiting" => start_waiting_flow_step(&mut ctx, q, result)?,
        "startScheduled" => start_scheduled_flow_step(&mut ctx, q, result)?,
        "decide" => decide_flow_step(&mut ctx, q, result)?,
        "simple" => simple_flow_step(&mut ctx, q, result)?,
        _ => return Err(invalid()),
    };
    if action.get("o").and_then(Value::as_str) == Some("end") {
        state.drop_session(q);
    } else {
        state.sessions.insert(q, Value::Object(ctx));
    }
    Ok(action)
}


fn gh_last_find_start(state: &mut FlowState, input: &Map<String, Value>) -> Result<Value, String> {
    let detail = input.get("detail").cloned().unwrap_or(Value::Null);
    let node_id = text_field(input, "nodeId")?.to_string();
    let trigger = detail
        .get("graph")
        .and_then(|graph| graph.get("nodes"))
        .and_then(Value::as_array)
        .and_then(|nodes| {
            nodes
                .iter()
                .find(|node| node.get("id").and_then(Value::as_str) == Some(node_id.as_str()))
                .cloned()
        })
        .unwrap_or(Value::Null);
    if !trigger.is_object() {
        return Ok(flow_call(
            0,
            "X",
            json!({"c": "missing", "x": "error.workflow.nodeMissing"}),
        ));
    }
    let mut ctx: Map<String, Value> = input.clone();
    ctx.insert("_kind".to_string(), Value::String("ghLastFind".to_string()));
    ctx.insert("trigger".to_string(), trigger.clone());
    ctx.insert("stage".to_string(), Value::String("repos".to_string()));
    ctx.insert("repositories".to_string(), Value::Array(Vec::new()));
    ctx.insert("index".to_string(), json!(0));
    ctx.insert("failure".to_string(), Value::Null);
    let q = new_flow_session(state, ctx);
    Ok(flow_call(
        q,
        "C",
        json!({"t": "a", "m": "githubTriggerRepositoriesNative", "l": [trigger]}),
    ))
}

fn gh_last_find_step(ctx: &mut Map<String, Value>, q: u64, result: Value) -> Result<Value, String> {
    let stage = ctx
        .get("stage")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match stage.as_str() {
        "repos" => {
            let trigger = ctx.get("trigger").cloned().unwrap_or(Value::Null);
            let repositories: Vec<Value> = result
                .as_array()
                .cloned()
                .unwrap_or_default();
            let event = trigger
                .get("fields")
                .and_then(|fields| fields.get("event"))
                .and_then(Value::as_str)
                .map(str::to_string);
            let trigger_present = trigger.is_object();
            let valid_event = event
                .as_deref()
                .is_some_and(|event| graph_events().contains(&event));
            if !trigger_present || !valid_event || repositories.is_empty() {
                return Ok(flow_call(
                    q,
                    "X",
                    json!({"c": "missing", "x": "error.workflow.nodeMissing"}),
                ));
            }
            ctx.insert("repositories".to_string(), Value::Array(repositories.clone()));
            ctx.insert(
                "eventValue".to_string(),
                Value::String(event.unwrap_or_default()),
            );
            ctx.insert("index".to_string(), json!(0));
            ctx.insert("stage".to_string(), Value::String("events".to_string()));
            let first = repositories.first().cloned().unwrap_or(Value::Null);
            let trigger_id = trigger.get("id").cloned().unwrap_or(Value::Null);
            let bot = ctx.get("bot").cloned().unwrap_or(Value::Null);
            let event_value = ctx.get("eventValue").cloned().unwrap_or(Value::Null);
            Ok(flow_call(
                q,
                "ge",
                json!({"s": first, "t": event_value, "d": {"trigger": trigger, "triggerId": trigger_id, "bot": bot}}),
            ))
        }
        "events" => {
            if let Some(failure) = result.get("e").and_then(Value::as_str) {
                ctx.insert("failure".to_string(), Value::String(failure.to_string()));
            }
            if let Some(fact) = result.get("f").filter(|value| value.is_object()) {
                let trigger_id = ctx
                    .get("trigger")
                    .and_then(|trigger| trigger.get("id"))
                    .cloned()
                    .unwrap_or(Value::Null);
                return Ok(flow_end(json!({
                    "t": trigger_id,
                    "e": ctx.get("eventValue").cloned().unwrap_or(Value::Null),
                    "f": fact,
                })));
            }
            let repositories = ctx
                .get("repositories")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let index = ctx.get("index").and_then(Value::as_u64).unwrap_or(0) as usize + 1;
            if index >= repositories.len() {
                let failure = ctx.get("failure").cloned().unwrap_or(Value::Null);
                let mut fields = Map::new();
                fields.insert("c".to_string(), Value::String("refused".to_string()));
                if let Some(message) = failure.as_str() {
                    fields.insert("m".to_string(), Value::String(message.to_string()));
                } else {
                    fields.insert(
                        "x".to_string(),
                        Value::String("error.workflow.githubNoEvent".to_string()),
                    );
                }
                return Ok(flow_call(q, "X", Value::Object(fields)));
            }
            ctx.insert("index".to_string(), json!(index));
            ctx.insert("stage".to_string(), Value::String("events".to_string()));
            let repository = repositories[index].clone();
            let trigger = ctx.get("trigger").cloned().unwrap_or(Value::Null);
            let trigger_id = trigger.get("id").cloned().unwrap_or(Value::Null);
            let bot = ctx.get("bot").cloned().unwrap_or(Value::Null);
            let event_value = ctx.get("eventValue").cloned().unwrap_or(Value::Null);
            Ok(flow_call(
                q,
                "ge",
                json!({"s": repository, "t": event_value, "d": {"trigger": trigger, "triggerId": trigger_id, "bot": bot}}),
            ))
        }
        _ => Err(invalid()),
    }
}

fn gh_last_begin_start(state: &mut FlowState, input: &Map<String, Value>) -> Result<Value, String> {
    let mut ctx: Map<String, Value> = input.clone();
    ctx.insert("_kind".to_string(), Value::String("ghLastBegin".to_string()));
    ctx.insert("stage".to_string(), Value::String("detail".to_string()));
    let workflow_id = input.get("workflowId").cloned().unwrap_or(Value::Null);
    let q = new_flow_session(state, ctx);
    Ok(flow_call(
        q,
        "A",
        json!({"t": "h", "m": "do", "l": [workflow_id]}),
    ))
}

fn gh_last_begin_step(ctx: &mut Map<String, Value>, q: u64, result: Value) -> Result<Value, String> {
    let stage = ctx
        .get("stage")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match stage.as_str() {
        "detail" => {
            let trigger_id = ctx.get("triggerId").and_then(Value::as_str).unwrap_or("");
            let node = result
                .get("graph")
                .and_then(|graph| graph.get("nodes"))
                .and_then(Value::as_array)
                .and_then(|nodes| {
                    nodes
                        .iter()
                        .find(|node| node.get("id").and_then(Value::as_str) == Some(trigger_id))
                        .cloned()
                });
            let Some(node) = node else {
                return Ok(flow_call(
                    q,
                    "X",
                    json!({"c": "missing", "x": "error.workflow.nodeMissing"}),
                ));
            };
            ctx.insert("detail".to_string(), result);
            ctx.insert("node".to_string(), node.clone());
            ctx.insert("stage".to_string(), Value::String("repos".to_string()));
            Ok(flow_call(
                q,
                "C",
                json!({"t": "a", "m": "githubTriggerRepositoriesNative", "l": [node]}),
            ))
        }
        "repos" => {
            let fact_repository = ctx
                .get("fact")
                .and_then(|fact| fact.get("repository"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_lowercase();
            let matches = result.as_array().is_some_and(|repositories| {
                repositories.iter().any(|repository| {
                    repository
                        .as_str()
                        .is_some_and(|value| value.to_lowercase() == fact_repository)
                })
            });
            if !matches {
                return Ok(flow_call(
                    q,
                    "X",
                    json!({"c": "missing", "x": "error.workflow.nodeMissing"}),
                ));
            }
            ctx.insert("stage".to_string(), Value::String("time".to_string()));
            Ok(flow_call(q, "T", json!({})))
        }
        "time" => {
            ctx.insert("now".to_string(), result.clone());
            let request_id = ctx.get("requestId").and_then(Value::as_str).unwrap_or("");
            let node_id = ctx
                .get("node")
                .and_then(|node| node.get("id"))
                .cloned()
                .unwrap_or(Value::Null);
            let event_value = ctx.get("eventValue").cloned().unwrap_or(Value::Null);
            let fact = ctx.get("fact").cloned().unwrap_or(Value::Null);
            let delivery_id = format!("last:{request_id}");
            ctx.insert("stage".to_string(), Value::String("payload".to_string()));
            Ok(flow_call(
                q,
                "C",
                json!({"t": "a", "m": "workflowGitHubPayloadNative", "l": [node_id, delivery_id, event_value, fact, result]}),
            ))
        }
        "payload" => {
            ctx.insert("payload".to_string(), result.clone());
            let detail = ctx.get("detail").cloned().unwrap_or(Value::Null);
            let node = ctx.get("node").cloned().unwrap_or(Value::Null);
            let request_id = ctx.get("requestId").cloned().unwrap_or(Value::Null);
            let fact = ctx.get("fact").cloned().unwrap_or(Value::Null);
            ctx.insert("stage".to_string(), Value::String("begin".to_string()));
            Ok(flow_call(
                q,
                "bm",
                json!({"d": {
                    "detail": detail,
                    "node": node,
                    "requestId": request_id,
                    "payload": result,
                    "fact": fact,
                }}),
            ))
        }
        "begin" => Ok(flow_end(result)),
        _ => Err(invalid()),
    }
}


fn flow_settle(step: &Value, status: &str, output: Option<&str>, branch: Option<&str>, error_key: Option<&str>, params: Option<Value>, error: Option<&str>) -> Value {
    let mut fields = Map::new();
    fields.insert(
        "i".to_string(),
        step.get("id").cloned().unwrap_or(Value::Null),
    );
    fields.insert(
        "w".to_string(),
        step.get("workflowId").cloned().unwrap_or(Value::Null),
    );
    fields.insert("s".to_string(), Value::String(status.to_string()));
    if let Some(output) = output {
        fields.insert("v".to_string(), Value::String(output.to_string()));
    }
    if let Some(branch) = branch {
        fields.insert("b".to_string(), Value::String(branch.to_string()));
    }
    if let Some(error_key) = error_key {
        fields.insert("x".to_string(), Value::String(error_key.to_string()));
    }
    if let Some(params) = params {
        fields.insert("f".to_string(), params);
    }
    if let Some(error) = error {
        fields.insert("e".to_string(), Value::String(error.to_string()));
    }
    flow_call(0, "S", Value::Object(fields))
}

fn settle_action(q: u64, _step: &Value, action: Value) -> Value {
    let mut map = action.as_object().cloned().unwrap_or_default();
    map.insert("q".to_string(), json!(q));
    Value::Object(map)
}

fn field_text_value(node: &Value, name: &str) -> String {
    node.get("fields")
        .and_then(Value::as_object)
        .and_then(|fields| optional_text(fields, name))
        .unwrap_or("")
        .to_string()
}

fn generation_flow_start(state: &mut FlowState, input: &Map<String, Value>) -> Result<Value, String> {
    let step = input.get("step").cloned().unwrap_or(Value::Null);
    let node = input.get("node").cloned().unwrap_or(Value::Null);
    let condition = node.get("kind").and_then(Value::as_str) == Some("condition");
    let mut ctx: Map<String, Value> = input.clone();
    ctx.insert("_kind".to_string(), Value::String("generation".to_string()));
    ctx.insert("step".to_string(), step.clone());
    ctx.insert("node".to_string(), node.clone());
    ctx.insert("condition".to_string(), Value::Bool(condition));
    if condition {
        ctx.insert("fields".to_string(), Value::Array(Vec::new()));
        ctx.insert("stage".to_string(), Value::String("promptCond".to_string()));
        let rule = field_text_value(&node, "rule");
        let input_text = step.get("input").and_then(Value::as_str).unwrap_or("").to_string();
        let q = new_flow_session(state, ctx);
        return Ok(flow_call(q, "E", json!({"t": "w", "m": "walk", "l": ["conditionPrompt", {"rule": rule, "input": input_text}]})));
    }
    ctx.insert("stage".to_string(), Value::String("images".to_string()));
    let q = new_flow_session(state, ctx);
    Ok(flow_call(
        q,
        "mi",
        json!({"d": {"step": step, "run": input.get("run").cloned().unwrap_or(Value::Null)}}),
    ))
}

fn generation_flow_step(ctx: &mut Map<String, Value>, q: u64, result: Value) -> Result<Value, String> {
    let stage = ctx
        .get("stage")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let step = ctx.get("step").cloned().unwrap_or(Value::Null);
    let node = ctx.get("node").cloned().unwrap_or(Value::Null);
    match stage.as_str() {
        "images" => {
            if result.get("ok").and_then(Value::as_bool) != Some(true) {
                let error = result.get("e").and_then(Value::as_str).unwrap_or("").to_string();
                ctx.insert("stage".to_string(), Value::String("sweep".to_string()));
                return Ok(settle_action(q, &step, flow_settle(&step, "failed", None, None, None, None, Some(&error))));
            }
            let paths = result.get("p").and_then(Value::as_array).cloned().unwrap_or_default();
            ctx.insert("images".to_string(), Value::Array(paths));
            let condition = flag(ctx, "condition");
            if condition {
                ctx.insert("fields".to_string(), Value::Array(Vec::new()));
                ctx.insert("stage".to_string(), Value::String("promptCond".to_string()));
                let rule = field_text_value(&node, "rule");
                let input_text = step.get("input").and_then(Value::as_str).unwrap_or("").to_string();
                return Ok(flow_call(q, "E", json!({"t": "w", "m": "walk", "l": ["conditionPrompt", {"rule": rule, "input": input_text}]})));
            }
            ctx.insert("stage".to_string(), Value::String("fields".to_string()));
            Ok(flow_call(q, "C", json!({"t": "i", "m": "workflowAnswerFieldsOf", "l": [node]})))
        }
        "fields" => {
            ctx.insert("fields".to_string(), result.clone());
            if result.as_array().is_none_or(Vec::is_empty) {
                ctx.insert("fields".to_string(), Value::Array(Vec::new()));
            }
            ctx.insert("stage".to_string(), Value::String("values".to_string()));
            let run = ctx.get("run").cloned().unwrap_or(Value::Null);
            Ok(flow_call(q, "C", json!({"t": "h", "m": "tv", "l": [step, run, "model"]})))
        }
        "values" => {
            let entries = result.as_array().cloned().unwrap_or_default();
            let mut values: HashMap<String, String> = HashMap::new();
            for entry in entries {
                if let Some(pair) = entry.as_array()
                    && pair.len() >= 2
                    && let (Some(key), Some(value)) = (pair[0].as_str(), pair[1].as_str())
                {
                    values.insert(key.to_string(), value.to_string());
                }
            }
            let system = fill_template(&field_text_value(&node, "system"), &values);
            let prompt = fill_template(&field_text_value(&node, "prompt"), &values);
            let input_text = step.get("input").and_then(Value::as_str).unwrap_or("").to_string();
            ctx.insert("stage".to_string(), Value::String("promptModel".to_string()));
            Ok(flow_call(q, "E", json!({"t": "w", "m": "walk", "l": ["modelStepPrompt", {"system": system, "prompt": prompt, "input": input_text}]})))
        }
        "promptCond" | "promptModel" => {
            let prompt = result.as_str().unwrap_or("").to_string();
            ctx.insert("prompt".to_string(), Value::String(prompt));
            let fields = ctx.get("fields").cloned().unwrap_or(Value::Array(Vec::new()));
            let has_fields = fields.as_array().is_some_and(|items| !items.is_empty());
            if has_fields {
                ctx.insert("stage".to_string(), Value::String("answerAsk".to_string()));
                return Ok(flow_call(q, "C", json!({"t": "q", "m": "modelAnswerAsk", "l": [fields]})));
            }
            let provider = node
                .get("fields")
                .and_then(Value::as_object)
                .and_then(|fields| fields.get("provider"))
                .cloned()
                .unwrap_or(Value::Null);
            ctx.insert("stage".to_string(), Value::String("provider".to_string()));
            Ok(flow_call(q, "C", json!({"t": "h", "m": "ap", "l": [provider]})))
        }
        "answerAsk" => {
            ctx.insert("answerAsk".to_string(), result.clone());
            let fields = ctx.get("fields").cloned().unwrap_or(Value::Array(Vec::new()));
            ctx.insert("stage".to_string(), Value::String("schema".to_string()));
            Ok(flow_call(q, "C", json!({"t": "q", "m": "workflowAnswerJsonSchema", "l": [fields]})))
        }
        "schema" => {
            ctx.insert("schema".to_string(), result.clone());
            let provider = node
                .get("fields")
                .and_then(Value::as_object)
                .and_then(|fields| fields.get("provider"))
                .cloned()
                .unwrap_or(Value::Null);
            ctx.insert("stage".to_string(), Value::String("provider".to_string()));
            Ok(flow_call(q, "C", json!({"t": "h", "m": "ap", "l": [provider]})))
        }
        "provider" => {
            ctx.insert("providerValid".to_string(), Value::Bool(result.as_bool() == Some(true)));
            let effort = node
                .get("fields")
                .and_then(Value::as_object)
                .and_then(|fields| fields.get("effort"))
                .cloned()
                .unwrap_or(Value::Null);
            ctx.insert("stage".to_string(), Value::String("effort".to_string()));
            Ok(flow_call(q, "C", json!({"t": "i", "m": "isReasoningEffort", "l": [effort]})))
        }
        "effort" => {
            ctx.insert("effortValid".to_string(), Value::Bool(result.as_bool() == Some(true)));
            generation_build_request(ctx, q)
        }
        "choose" => {
            if result.get("ok").and_then(Value::as_bool) != Some(true) {
                let error = result.get("e").and_then(Value::as_str).unwrap_or("").to_string();
                ctx.insert("stage".to_string(), Value::String("sweep".to_string()));
                return Ok(settle_action(q, &step, flow_settle(&step, "failed", None, None, None, None, Some(&error))));
            }
            ctx.insert("ready".to_string(), result.clone());
            let prompt = ctx
                .get("requestPrompt")
                .cloned()
                .unwrap_or(Value::String(String::new()));
            let mut request = result
                .get("q")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            request.insert("prompt".to_string(), prompt);
            ctx.insert("stage".to_string(), Value::String("firstResult".to_string()));
            Ok(flow_call(q, "R", json!({"t": "d", "m": "generateText", "l": [Value::Object(request)], "z": "g"})))
        }
        "firstResult" => generation_after_call(ctx, q, result, false),
        "firstRead" => {
            if let Some(output) = result.get("output").and_then(Value::as_str).map(str::to_string) {
                ctx.insert("stage".to_string(), Value::String("sweep".to_string()));
                return Ok(settle_action(q, &step, flow_settle(&step, "done", Some(&output), None, None, None, None)));
            }
            let problems = result.get("problems").cloned().unwrap_or(Value::Array(Vec::new()));
            ctx.insert("problems".to_string(), problems.clone());
            let fields = ctx.get("fields").cloned().unwrap_or(Value::Array(Vec::new()));
            ctx.insert("stage".to_string(), Value::String("fixAsk".to_string()));
            Ok(flow_call(q, "C", json!({"t": "q", "m": "answerFixAsk", "l": [fields, problems]})))
        }
        "fixAsk" => {
            let fix_ask = result.as_str().unwrap_or("");
            let prompt = ctx.get("requestPrompt").and_then(Value::as_str).unwrap_or("");
            let answer = ctx.get("answer").and_then(Value::as_str).unwrap_or("");
            let retry_prompt = format!("{prompt}\n\n--- your answer ---\n{answer}\n\n{fix_ask}");
            let ready = ctx.get("ready").cloned().unwrap_or(Value::Null);
            let mut request = ready
                .get("q")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            request.insert("prompt".to_string(), Value::String(retry_prompt));
            ctx.insert("stage".to_string(), Value::String("retryResult".to_string()));
            Ok(flow_call(q, "R", json!({"t": "d", "m": "generateText", "l": [Value::Object(request)], "z": "g"})))
        }
        "retryResult" => generation_after_call(ctx, q, result, true),
        "retryRead" => {
            if let Some(output) = result.get("output").and_then(Value::as_str).map(str::to_string) {
                ctx.insert("stage".to_string(), Value::String("sweep".to_string()));
                return Ok(settle_action(q, &step, flow_settle(&step, "done", Some(&output), None, None, None, None)));
            }
            let problems = result
                .get("problems")
                .and_then(Value::as_array)
                .map(|items| problem_names(items))
                .unwrap_or_default();
            ctx.insert("stage".to_string(), Value::String("sweep".to_string()));
            Ok(settle_action(
                q,
                &step,
                flow_settle(&step, "failed", None, None, Some("error.workflow.answerInvalid"), Some(json!({"fields": problems})), None),
            ))
        }
        "branch" => {
            let branch = result.as_str().filter(|value| !value.is_empty()).map(str::to_string);
            ctx.insert("stage".to_string(), Value::String("sweep".to_string()));
            if let Some(branch) = branch {
                let input_text = step.get("input").and_then(Value::as_str).unwrap_or("").to_string();
                Ok(settle_action(q, &step, flow_settle(&step, "done", Some(&input_text), Some(&branch), None, None, None)))
            } else {
                Ok(settle_action(
                    q,
                    &step,
                    flow_settle(&step, "failed", None, None, Some("error.workflow.conditionUnclear"), None, None),
                ))
            }
        }
        "sweep" => {
            ctx.insert("stage".to_string(), Value::String("finish".to_string()));
            Ok(flow_call(q, "K", json!({})))
        }
        "finish" => Ok(flow_end(Value::Null)),
        _ => Err(invalid()),
    }
}

fn generation_build_request(ctx: &mut Map<String, Value>, q: u64) -> Result<Value, String> {
    let node = ctx.get("node").cloned().unwrap_or(Value::Null);
    let fields = ctx.get("fields").cloned().unwrap_or(Value::Array(Vec::new()));
    let fields_array = fields.as_array().cloned().unwrap_or_default();
    let has_fields = !fields_array.is_empty();
    let prompt = ctx.get("prompt").and_then(Value::as_str).unwrap_or("").to_string();
    let answer_ask = if has_fields {
        ctx.get("answerAsk").and_then(Value::as_str).unwrap_or("")
    } else {
        ""
    };
    let prompt_with_ask = if has_fields {
        format!("{prompt}\n\n{answer_ask}")
    } else {
        prompt.clone()
    };
    let node_fields = node.get("fields").and_then(Value::as_object);
    let provider = if flag(ctx, "providerValid") {
        node_fields.and_then(|fields| fields.get("provider")).cloned().unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    let model = field_text_value(&node, "model");
    let model = if model.is_empty() { Value::Null } else { Value::String(model) };
    let effort = if flag(ctx, "effortValid") {
        node_fields.and_then(|fields| fields.get("effort")).cloned().unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    let mut request = Map::new();
    request.insert("provider".to_string(), provider);
    request.insert("model".to_string(), model);
    request.insert("effort".to_string(), effort);
    request.insert("prompt".to_string(), Value::String(prompt_with_ask.clone()));
    request.insert("images".to_string(), ctx.get("images").cloned().unwrap_or(Value::Array(Vec::new())));
    if has_fields {
        request.insert(
            "outputSchema".to_string(),
            ctx.get("schema").cloned().unwrap_or(Value::Null),
        );
    }
    let request_value = Value::Object(request);
    let step_id = ctx
        .get("step")
        .and_then(|step| step.get("id"))
        .cloned()
        .unwrap_or(Value::Null);
    ctx.insert("requestPrompt".to_string(), Value::String(prompt_with_ask));
    ctx.insert("request".to_string(), request_value.clone());
    ctx.insert("stage".to_string(), Value::String("choose".to_string()));
    Ok(flow_call(q, "gc", json!({"d": {"stepId": step_id, "request": request_value}})))
}

fn generation_after_call(ctx: &mut Map<String, Value>, q: u64, result: Value, retry: bool) -> Result<Value, String> {
    let step = ctx.get("step").cloned().unwrap_or(Value::Null);
    if result.get("ok").and_then(Value::as_bool) != Some(true) {
        let error = result.get("e").and_then(Value::as_str).unwrap_or("");
        ctx.insert("stage".to_string(), Value::String("sweep".to_string()));
        return Ok(settle_action(q, &step, flow_settle(&step, "failed", None, None, None, None, Some(error))));
    }
    let answer = result.get("v").and_then(Value::as_str).unwrap_or("").to_string();
    ctx.insert("answer".to_string(), Value::String(answer.clone()));
    let has_fields = ctx
        .get("fields")
        .and_then(Value::as_array)
        .is_some_and(|items| !items.is_empty());
    if has_fields {
        let fields = ctx.get("fields").cloned().unwrap_or(Value::Array(Vec::new()));
        ctx.insert("stage".to_string(), Value::String(if retry { "retryRead" } else { "firstRead" }.to_string()));
        return Ok(flow_call(q, "C", json!({"t": "q", "m": "readAnswer", "l": [fields, answer]})));
    }
    if flag(ctx, "condition") {
        ctx.insert("stage".to_string(), Value::String("branch".to_string()));
        return Ok(flow_call(q, "E", json!({"t": "w", "m": "walk", "l": ["conditionAnswer", {"text": answer}]})));
    }
    ctx.insert("stage".to_string(), Value::String("sweep".to_string()));
    Ok(settle_action(q, &step, flow_settle(&step, "done", Some(&answer), None, None, None, None)))
}


fn delivery_flow_start(state: &mut FlowState, input: &Map<String, Value>) -> Result<Value, String> {
    let step = input.get("step").cloned().unwrap_or(Value::Null);
    let delivery = input.get("delivery").cloned().unwrap_or(Value::Null);
    let mut ctx: Map<String, Value> = input.clone();
    ctx.insert("_kind".to_string(), Value::String("delivery".to_string()));
    ctx.insert("step".to_string(), step.clone());
    ctx.insert("delivery".to_string(), delivery.clone());
    ctx.insert("fields".to_string(), Value::Array(Vec::new()));
    ctx.insert("toolAnswer".to_string(), Value::Null);
    let turn_id = delivery.get("turnId").and_then(Value::as_str).filter(|value| !value.is_empty());
    let q: u64;
    if let Some(turn_id) = turn_id {
        ctx.insert("turnId".to_string(), Value::String(turn_id.to_string()));
        ctx.insert("stage".to_string(), Value::String("attachTurn".to_string()));
        let step_id = step.get("id").cloned().unwrap_or(Value::Null);
        q = new_flow_session(state, ctx);
        Ok(flow_call(q, "C", json!({"t": "r", "m": "attachTurn", "l": [step_id, turn_id, "#n"]})))
    } else {
        ctx.insert("turnId".to_string(), Value::Null);
        ctx.insert("stage".to_string(), Value::String("fields".to_string()));
        let settings = step.get("settings").cloned().unwrap_or(Value::Null);
        q = new_flow_session(state, ctx);
        Ok(flow_call(q, "C", json!({"t": "q", "m": "answerFields", "l": [settings]})))
    }
}

fn delivery_flow_plan_input(ctx: &Map<String, Value>) -> Map<String, Value> {
    let delivery = ctx.get("delivery").cloned().unwrap_or(Value::Null);
    let fields = ctx
        .get("fields")
        .and_then(Value::as_array)
        .map_or(0, Vec::len);
    let tool_answer = ctx.get("toolAnswer").cloned().unwrap_or(Value::Null);
    let mut input = Map::new();
    input.insert("hasDeliveryId".to_string(), Value::Bool(true));
    input.insert("hasAgentId".to_string(), Value::Bool(true));
    input.insert("deliveryPresent".to_string(), Value::Bool(true));
    input.insert(
        "deliveryStatus".to_string(),
        delivery.get("status").cloned().unwrap_or(Value::Null),
    );
    input.insert(
        "deliveryError".to_string(),
        delivery.get("error").cloned().unwrap_or(Value::Null),
    );
    input.insert(
        "turnIdPresent".to_string(),
        Value::Bool(ctx.get("turnId").is_some_and(|value| value.as_str().is_some_and(|text| !text.is_empty()))),
    );
    input.insert("fieldsCount".to_string(), json!(fields));
    input.insert("hasToolAnswer".to_string(), Value::Bool(!tool_answer.is_null()));
    input.insert("toolAnswer".to_string(), tool_answer);
    input
}

fn delivery_flow_go_plan(ctx: &mut Map<String, Value>, q: u64) -> Result<Value, String> {
    let plan_input = delivery_flow_plan_input(ctx);
    let plan = delivery_plan(&plan_input)?;
    let step = ctx.get("step").cloned().unwrap_or(Value::Null);
    let kind = plan.get("kind").and_then(Value::as_str).unwrap_or("");
    match kind {
        "queue" => {
            let delivery = ctx.get("delivery").cloned().unwrap_or(Value::Null);
            let status = delivery.get("status").cloned().unwrap_or(Value::Null);
            ctx.insert("stage".to_string(), Value::String("afterQueue".to_string()));
            Ok(flow_call(
                q,
                "Q",
                json!({
                    "i": step.get("id").cloned().unwrap_or(Value::Null),
                    "w": step.get("workflowId").cloned().unwrap_or(Value::Null),
                    "s": status,
                }),
            ))
        }
        "freeCompleted" | "fieldsCompleted" => {
            let fields = ctx.get("fields").cloned().unwrap_or(Value::Array(Vec::new()));
            let fields_empty = fields.as_array().is_none_or(Vec::is_empty);
            if fields_empty {
                ctx.insert("fields".to_string(), Value::Array(Vec::new()));
            }
            ctx.insert(
                "mode".to_string(),
                Value::String(if kind == "freeCompleted" { "free" } else { "fields" }.to_string()),
            );
            let turn_id = ctx.get("turnId").and_then(Value::as_str).filter(|value| !value.is_empty()).map(str::to_string);
            if let Some(turn_id) = turn_id {
                let agent_id = step.get("agentId").cloned().unwrap_or(Value::Null);
                ctx.insert("stage".to_string(), Value::String("turn".to_string()));
                Ok(flow_call(
                    q,
                    "C",
                    json!({"t": "d", "m": "turnAnswer", "l": [agent_id, turn_id]}),
                ))
            } else {
                delivery_after_turn(ctx, q, Value::Null)
            }
        }
        _ => {
            let status = plan.get("status").and_then(Value::as_str).unwrap_or("failed");
            if status == "done" {
                let output = plan.get("output").and_then(Value::as_str).unwrap_or("").to_string();
                ctx.insert("stage".to_string(), Value::String("settleResult".to_string()));
                Ok(flow_call(q, "S", settle_fields(&step, "done", Some(&output), None, None, None, None)))
            } else if let Some(error) = plan.get("error") {
                let error_text = error.as_str();
                let status_value = if status == "stopped" { "stopped" } else { "failed" };
                ctx.insert("stage".to_string(), Value::String("settleResult".to_string()));
                Ok(flow_call(q, "S", settle_fields(&step, status_value, None, None, None, None, error_text)))
            } else {
                let key = plan
                    .get("errorKey")
                    .and_then(Value::as_str)
                    .unwrap_or("error.workflow.handoffFailed");
                ctx.insert("stage".to_string(), Value::String("settleResult".to_string()));
                Ok(flow_call(q, "S", settle_fields(&step, "failed", None, None, Some(key), None, None)))
            }
        }
    }
}

fn settle_fields(
    step: &Value,
    status: &str,
    output: Option<&str>,
    branch: Option<&str>,
    error_key: Option<&str>,
    params: Option<Value>,
    error: Option<&str>,
) -> Value {
    let mut fields = Map::new();
    fields.insert("i".to_string(), step.get("id").cloned().unwrap_or(Value::Null));
    fields.insert("w".to_string(), step.get("workflowId").cloned().unwrap_or(Value::Null));
    fields.insert("s".to_string(), Value::String(status.to_string()));
    if let Some(output) = output {
        fields.insert("v".to_string(), Value::String(output.to_string()));
    }
    if let Some(branch) = branch {
        fields.insert("b".to_string(), Value::String(branch.to_string()));
    }
    if let Some(error_key) = error_key {
        fields.insert("x".to_string(), Value::String(error_key.to_string()));
    }
    if let Some(params) = params {
        fields.insert("f".to_string(), params);
    }
    if let Some(error) = error {
        fields.insert("e".to_string(), Value::String(error.to_string()));
    }
    Value::Object(fields)
}

fn delivery_after_turn(ctx: &mut Map<String, Value>, q: u64, answer: Value) -> Result<Value, String> {
    let output = match answer.as_str() {
        Some(text) if !is_no_update_answer(text) => text.to_string(),
        _ => String::new(),
    };
    ctx.insert("output".to_string(), Value::String(output.clone()));
    let mode = ctx
        .get("mode")
        .and_then(Value::as_str)
        .unwrap_or("free")
        .to_string();
    let step = ctx.get("step").cloned().unwrap_or(Value::Null);
    if mode == "free" {
        ctx.insert("stage".to_string(), Value::String("settleResult".to_string()));
        return Ok(flow_call(q, "S", settle_fields(&step, "done", Some(&output), None, None, None, None)));
    }
    let fields = ctx.get("fields").cloned().unwrap_or(Value::Array(Vec::new()));
    if output.is_empty() {
        ctx.insert("stage".to_string(), Value::String("quiet".to_string()));
        Ok(flow_call(q, "C", json!({"t": "q", "m": "readGivenAnswer", "l": [fields, {}]})))
    } else {
        ctx.insert("stage".to_string(), Value::String("read".to_string()));
        Ok(flow_call(q, "C", json!({"t": "q", "m": "readAnswer", "l": [fields, output]})))
    }
}

fn delivery_flow_step(ctx: &mut Map<String, Value>, q: u64, result: Value) -> Result<Value, String> {
    let stage = ctx
        .get("stage")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let step = ctx.get("step").cloned().unwrap_or(Value::Null);
    match stage.as_str() {
        "attachTurn" => {
            let settings = step.get("settings").cloned().unwrap_or(Value::Null);
            ctx.insert("stage".to_string(), Value::String("fields".to_string()));
            Ok(flow_call(q, "C", json!({"t": "q", "m": "answerFields", "l": [settings]})))
        }
        "fields" => {
            ctx.insert("fields".to_string(), result.clone());
            let empty = result.as_array().is_none_or(Vec::is_empty);
            if empty {
                ctx.insert("toolAnswer".to_string(), Value::Null);
                return delivery_flow_go_plan(ctx, q);
            }
            ctx.insert("stage".to_string(), Value::String("stepOutput".to_string()));
            let step_id = step.get("id").cloned().unwrap_or(Value::Null);
            Ok(flow_call(q, "C", json!({"t": "r", "m": "step", "l": [step_id]})))
        }
        "stepOutput" => {
            let output = result
                .get("output")
                .filter(|value| value.is_string())
                .cloned()
                .unwrap_or(Value::Null);
            ctx.insert("toolAnswer".to_string(), output);
            delivery_flow_go_plan(ctx, q)
        }
        "turn" => delivery_after_turn(ctx, q, result),
        "quiet" => {
            let quiet = result.get("output").and_then(Value::as_str).map(str::to_string);
            ctx.insert("quietHas".to_string(), Value::Bool(quiet.is_some()));
            ctx.insert(
                "quietOutput".to_string(),
                quiet.map_or(Value::Null, Value::String),
            );
            let fields = ctx.get("fields").cloned().unwrap_or(Value::Array(Vec::new()));
            let output = ctx.get("output").cloned().unwrap_or(Value::String(String::new()));
            ctx.insert("stage".to_string(), Value::String("read".to_string()));
            Ok(flow_call(q, "C", json!({"t": "q", "m": "readAnswer", "l": [fields, output]})))
        }
        "read" => {
            let output_empty = ctx.get("output").and_then(Value::as_str) == Some("");
            if output_empty && flag(ctx, "quietHas") {
                let quiet = ctx
                    .get("quietOutput")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                ctx.insert("stage".to_string(), Value::String("settleResult".to_string()));
                return Ok(flow_call(q, "S", settle_fields(&step, "done", Some(&quiet), None, None, None, None)));
            }
            if let Some(output) = result.get("output").and_then(Value::as_str) {
                ctx.insert("stage".to_string(), Value::String("settleResult".to_string()));
                return Ok(flow_call(q, "S", settle_fields(&step, "done", Some(output), None, None, None, None)));
            }
            let problems = result
                .get("problems")
                .cloned()
                .unwrap_or(Value::Array(Vec::new()));
            ctx.insert("problems".to_string(), problems.clone());
            let fields = ctx.get("fields").cloned().unwrap_or(Value::Array(Vec::new()));
            ctx.insert("stage".to_string(), Value::String("fixAsk".to_string()));
            Ok(flow_call(q, "C", json!({"t": "q", "m": "answerFixAsk", "l": [fields, problems]})))
        }
        "fixAsk" => {
            let text = result.as_str().unwrap_or("").to_string();
            let agent_id = step.get("agentId").cloned().unwrap_or(Value::Null);
            let delivery_id = step.get("deliveryId").cloned().unwrap_or(Value::Null);
            ctx.insert("stage".to_string(), Value::String("fixResult".to_string()));
            Ok(flow_call(
                q,
                "E",
                json!({"t": "h", "m": "af", "l": [step, agent_id, delivery_id, text]}),
            ))
        }
        "fixResult" => {
            let fix = result.as_str().unwrap_or("repeated");
            if fix == "sent" {
                ctx.insert("stage".to_string(), Value::String("afterChanged".to_string()));
                let workflow_id = step.get("workflowId").cloned().unwrap_or(Value::Null);
                return Ok(flow_call(q, "H", json!({"w": workflow_id})));
            }
            ctx.insert("stage".to_string(), Value::String("settleResult".to_string()));
            if fix == "failed" {
                Ok(flow_call(
                    q,
                    "S",
                    settle_fields(&step, "failed", None, None, Some("error.workflow.handoffFailed"), None, None),
                ))
            } else {
                let names = ctx
                    .get("problems")
                    .and_then(Value::as_array)
                    .map(|items| problem_names(items))
                    .unwrap_or_default();
                Ok(flow_call(
                    q,
                    "S",
                    settle_fields(&step, "failed", None, None, Some("error.workflow.answerInvalid"), Some(json!({"fields": names})), None),
                ))
            }
        }
        "afterChanged" | "afterQueue" => Ok(flow_end(json!(false))),
        "settleResult" => Ok(flow_end(json!(result.as_bool().unwrap_or(false)))),
        _ => Err(invalid()),
    }
}


fn media_flow_start(state: &mut FlowState, input: &Map<String, Value>) -> Result<Value, String> {
    let step = input.get("step").cloned().unwrap_or(Value::Null);
    let node = input.get("node").cloned().unwrap_or(Value::Null);
    let run = input.get("run").cloned().unwrap_or(Value::Null);
    let mut ctx: Map<String, Value> = input.clone();
    ctx.insert("_kind".to_string(), Value::String("media".to_string()));
    ctx.insert("step".to_string(), step);
    ctx.insert("node".to_string(), node.clone());
    ctx.insert("run".to_string(), run);
    ctx.insert("resumed".to_string(), Value::Bool(flag(input, "resumed")));
    ctx.insert("hasGenerateMedia".to_string(), Value::Bool(flag(input, "hasGenerateMedia")));
    ctx.insert("stage".to_string(), Value::String("kind".to_string()));
    ctx.insert("earlier".to_string(), Value::Array(Vec::new()));
    let fields = node.get("fields").cloned().unwrap_or(Value::Null);
    let q = new_flow_session(state, ctx);
    Ok(flow_call(q, "C", json!({"t": "i", "m": "workflowMediaKind", "l": [fields]})))
}

fn media_flow_step(ctx: &mut Map<String, Value>, q: u64, result: Value) -> Result<Value, String> {
    let stage = ctx
        .get("stage")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let step = ctx.get("step").cloned().unwrap_or(Value::Null);
    let node = ctx.get("node").cloned().unwrap_or(Value::Null);
    match stage.as_str() {
        "kind" => {
            let kind = result.as_str().unwrap_or("image").to_string();
            ctx.insert("kind".to_string(), Value::String(kind.clone()));
            ctx.insert("stage".to_string(), Value::String("images".to_string()));
            Ok(flow_call(
                q,
                "mim",
                json!({"s": kind, "d": {"step": step, "node": node, "run": ctx.get("run").cloned().unwrap_or(Value::Null)}}),
            ))
        }
        "images" => {
            ctx.insert("images".to_string(), result.clone());
            let images_len = result.as_array().map_or(0, Vec::len);
            let prompt = field_text_value(&node, "prompt");
            let input_text = step.get("input").and_then(Value::as_str).unwrap_or("");
            let empty = media_is_empty(&prompt, input_text, images_len);
            ctx.insert("empty".to_string(), Value::Bool(empty));
            let model_value = node
                .get("fields")
                .and_then(Value::as_object)
                .and_then(|fields| fields.get("model"))
                .cloned()
                .unwrap_or(Value::Null);
            let model_string = if !empty {
                model_value.as_str().map(str::to_string)
            } else {
                None
            };
            if let Some(service_model) = model_string {
                ctx.insert("stage".to_string(), Value::String("service".to_string()));
                Ok(flow_call(q, "C", json!({"t": "i", "m": "workflowCatalogSource", "l": [service_model]})))
            } else {
                ctx.insert("stage".to_string(), Value::String("noCatalog".to_string()));
                Ok(flow_call(q, "C", json!({"t": "i", "m": "workflowMediaModel", "l": [node.get("fields").cloned().unwrap_or(Value::Null), []]})))
            }
        }
        "service" => {
            let service = result.as_str().map(str::to_string);
            if let Some(service) = service {
                ctx.insert("service".to_string(), Value::String(service.clone()));
                ctx.insert("stage".to_string(), Value::String("catalog".to_string()));
                Ok(flow_call(q, "E", json!({"t": "h", "m": "mc", "l": [service]})))
            } else {
                ctx.insert("stage".to_string(), Value::String("noCatalog".to_string()));
                Ok(flow_call(q, "C", json!({"t": "i", "m": "workflowMediaModel", "l": [node.get("fields").cloned().unwrap_or(Value::Null), []]})))
            }
        }
        "catalog" => {
            ctx.insert("catalog".to_string(), result.clone());
            ctx.insert("stage".to_string(), Value::String("live".to_string()));
            Ok(flow_call(q, "C", json!({"t": "h", "m": "ml", "l": [result]})))
        }
        "live" => {
            let live = if result.is_array() { result } else { Value::Array(Vec::new()) };
            ctx.insert("stage".to_string(), Value::String("model".to_string()));
            Ok(flow_call(q, "C", json!({"t": "i", "m": "workflowMediaModel", "l": [node.get("fields").cloned().unwrap_or(Value::Null), live]})))
        }
        "noCatalog" | "model" => {
            let model = if result.is_object() { result.clone() } else { Value::Null };
            ctx.insert("model".to_string(), model.clone());
            let prompt = field_text_value(&node, "prompt");
            let input_text = step.get("input").and_then(Value::as_str).unwrap_or("").to_string();
            let images = ctx.get("images").cloned().unwrap_or(Value::Array(Vec::new()));
            let image_count = images.as_array().map_or(0, Vec::len);
            let provider = model
                .get("provider")
                .and_then(Value::as_str)
                .map(str::to_string);
            let mut plan_input = Map::new();
            plan_input.insert("prompt".to_string(), Value::String(prompt));
            plan_input.insert("input".to_string(), Value::String(input_text));
            plan_input.insert("imageCount".to_string(), json!(image_count));
            plan_input.insert(
                "hasGenerateMedia".to_string(),
                Value::Bool(flag(ctx, "hasGenerateMedia")),
            );
            plan_input.insert("hasModel".to_string(), Value::Bool(!model.is_null()));
            plan_input.insert(
                "provider".to_string(),
                provider.map_or(Value::Null, Value::String),
            );
            plan_input.insert("resumed".to_string(), Value::Bool(flag(ctx, "resumed")));
            let plan = media_request_plan(&plan_input)?;
            let kind = plan.get("kind").and_then(Value::as_str).unwrap_or("");
            if kind != "generate" {
                let key = plan
                    .get("errorKey")
                    .and_then(Value::as_str)
                    .unwrap_or("error.workflow.interrupted");
                ctx.insert("stage".to_string(), Value::String("sweep".to_string()));
                return Ok(flow_call(q, "S", settle_fields(&step, "failed", None, None, Some(key), None, None)));
            }
            if model.is_null() || !flag(ctx, "hasGenerateMedia") {
                ctx.insert("stage".to_string(), Value::String("finish".to_string()));
                return Ok(flow_call(q, "K", json!({})));
            }
            ctx.insert("plan".to_string(), plan);
            let kind = ctx.get("kind").cloned().unwrap_or(Value::Null);
            let fields = node.get("fields").cloned().unwrap_or(Value::Null);
            ctx.insert("stage".to_string(), Value::String("specs".to_string()));
            Ok(flow_call(q, "C", json!({"t": "i", "m": "workflowMediaSpecs", "l": [fields, kind, model]})))
        }
        "specs" => {
            ctx.insert("specs".to_string(), result.clone());
            let kind = ctx.get("kind").cloned().unwrap_or(Value::Null);
            let model = ctx.get("model").cloned().unwrap_or(Value::Null);
            ctx.insert("stage".to_string(), Value::String("used".to_string()));
            Ok(flow_call(q, "E", json!({"t": "w", "m": "walk", "l": ["usedMediaSettings", {"kind": kind, "model": model, "specs": result}]})))
        }
        "used" => {
            let used = if result.is_null() { None } else { Some(result.clone()) };
            if let Some(used) = used {
                ctx.insert("stage".to_string(), Value::String("recorded".to_string()));
                let step_id = step.get("id").cloned().unwrap_or(Value::Null);
                return Ok(flow_call(q, "C", json!({"t": "r", "m": "recordUsedSettings", "l": [step_id, used]})));
            }
            media_flow_recorded(ctx, q)
        }
        "recorded" => media_flow_recorded(ctx, q),
        "recordStep" => {
            let recorded = if result.is_object() { result } else { step.clone() };
            ctx.insert("recorded".to_string(), recorded.clone());
            let provider = ctx
                .get("model")
                .and_then(|model| model.get("provider"))
                .and_then(Value::as_str)
                .unwrap_or("");
            if provider == "openbot" {
                ctx.insert("stage".to_string(), Value::String("attempts".to_string()));
                Ok(flow_call(q, "C", json!({"t": "r", "m": "earlierAttempts", "l": [recorded, 3]})))
            } else {
                ctx.insert("earlier".to_string(), Value::Array(Vec::new()));
                media_flow_request_details(ctx, q)
            }
        }
        "attempts" => {
            let recorded = ctx.get("recorded").cloned().unwrap_or(step);
            ctx.insert("stage".to_string(), Value::String("earlier".to_string()));
            Ok(flow_call(q, "C", json!({"t": "h", "m": "ej", "l": [recorded, result]})))
        }
        "earlier" => {
            ctx.insert("earlier".to_string(), result);
            media_flow_request_details(ctx, q)
        }
        "account" => {
            ctx.insert("account".to_string(), result);
            let fields = node.get("fields").cloned().unwrap_or(Value::Null);
            let kind = ctx.get("kind").cloned().unwrap_or(Value::Null);
            let input_text = step.get("input").cloned().unwrap_or(Value::Null);
            let specs = ctx.get("specs").cloned().unwrap_or(Value::Null);
            let provider = ctx
                .get("model")
                .and_then(|model| model.get("provider"))
                .cloned()
                .unwrap_or(Value::Null);
            ctx.insert("stage".to_string(), Value::String("requestPrompt".to_string()));
            Ok(flow_call(q, "E", json!({"t": "w", "m": "walk", "l": ["mediaStepPrompt", {"fields": fields, "kind": kind, "input": input_text, "specs": specs, "provider": provider}]})))
        }
        "requestPrompt" => {
            ctx.insert("requestPrompt".to_string(), result);
            let fields = node.get("fields").cloned().unwrap_or(Value::Null);
            let kind = ctx.get("kind").cloned().unwrap_or(Value::Null);
            let model = ctx.get("model").cloned().unwrap_or(Value::Null);
            ctx.insert("stage".to_string(), Value::String("requestVoice".to_string()));
            Ok(flow_call(q, "E", json!({"t": "w", "m": "mediaVoiceNative", "l": [fields, kind, model]})))
        }
        "requestVoice" => {
            ctx.insert("requestVoice".to_string(), result);
            let plan = ctx.get("plan").cloned().unwrap_or(Value::Null);
            let model = ctx.get("model").cloned().unwrap_or(Value::Null);
            let provider = model.get("provider").cloned().unwrap_or(Value::Null);
            let provider_model = model
                .get("providerModel")
                .filter(|value| !value.is_null())
                .cloned()
                .unwrap_or_else(|| model.get("id").cloned().unwrap_or(Value::Null));
            let specs = ctx.get("specs").cloned().unwrap_or(Value::Null);
            let request = json!({
                "jobId": step.get("id").cloned().unwrap_or(Value::Null),
                "earlierJobIds": ctx.get("earlier").cloned().unwrap_or(Value::Array(Vec::new())),
                "kind": ctx.get("kind").cloned().unwrap_or(Value::Null),
                "provider": provider,
                "model": provider_model,
                "catalogId": model.get("id").cloned().unwrap_or(Value::Null),
                "account": ctx.get("account").cloned().unwrap_or(Value::Null),
                "specs": specs,
                "prompt": ctx.get("requestPrompt").cloned().unwrap_or(Value::Null),
                "images": ctx.get("images").cloned().unwrap_or(Value::Array(Vec::new())),
                "voice": ctx.get("requestVoice").cloned().unwrap_or(Value::Null),
            });
            let gate = plan.get("gate").and_then(Value::as_str).unwrap_or("subscription");
            let track_paid = plan.get("trackPaid").and_then(Value::as_bool) == Some(true);
            let mut fields = Map::new();
            fields.insert("t".to_string(), Value::String("d".to_string()));
            fields.insert("m".to_string(), Value::String("generateMedia".to_string()));
            fields.insert("l".to_string(), json!([request]));
            fields.insert("z".to_string(), Value::String(if gate == "credits" { "c" } else { "s" }.to_string()));
            if track_paid {
                fields.insert("i".to_string(), step.get("id").cloned().unwrap_or(Value::Null));
            }
            let mut data = Map::new();
            data.insert(
                "size".to_string(),
                ctx.get("specs")
                    .and_then(|specs| specs.get("size"))
                    .cloned()
                    .unwrap_or(Value::Null),
            );
            fields.insert("d".to_string(), Value::Object(data));
            ctx.insert("stage".to_string(), Value::String("result".to_string()));
            Ok(flow_call(q, "R", Value::Object(fields)))
        }
        "result" => {
            if result.get("ok").and_then(Value::as_bool) == Some(true) {
                let output = result.get("v").and_then(Value::as_str).unwrap_or("").to_string();
                ctx.insert("stage".to_string(), Value::String("sweep".to_string()));
                Ok(flow_call(q, "S", settle_fields(&step, "done", Some(&output), None, None, None, None)))
            } else {
                let error = result.get("e").and_then(Value::as_str).unwrap_or("").to_string();
                ctx.insert("stage".to_string(), Value::String("sweep".to_string()));
                Ok(flow_call(q, "S", settle_fields(&step, "failed", None, None, None, None, Some(&error))))
            }
        }
        "sweep" | "finish" => {
            if stage == "sweep" {
                ctx.insert("stage".to_string(), Value::String("finish".to_string()));
                Ok(flow_call(q, "K", json!({})))
            } else {
                Ok(flow_end(Value::Null))
            }
        }
        _ => Err(invalid()),
    }
}

fn media_flow_recorded(ctx: &mut Map<String, Value>, q: u64) -> Result<Value, String> {
    let step = ctx.get("step").cloned().unwrap_or(Value::Null);
    let step_id = step.get("id").cloned().unwrap_or(Value::Null);
    ctx.insert("stage".to_string(), Value::String("recordStep".to_string()));
    Ok(flow_call(q, "C", json!({"t": "r", "m": "step", "l": [step_id]})))
}

fn media_flow_request_details(ctx: &mut Map<String, Value>, q: u64) -> Result<Value, String> {
    let node = ctx.get("node").cloned().unwrap_or(Value::Null);
    let fields = node.get("fields").cloned().unwrap_or(Value::Null);
    ctx.insert("stage".to_string(), Value::String("account".to_string()));
    Ok(flow_call(q, "E", json!({"t": "w", "m": "walk", "l": ["mediaAccount", {"fields": fields, "defaultAccountId": "default"}]})))
}


fn github_change_flow_start(state: &mut FlowState, input: &Map<String, Value>) -> Result<Value, String> {
    let step = input.get("step").cloned().unwrap_or(Value::Null);
    let plan = input.get("plan").cloned().unwrap_or(Value::Null);
    let mut ctx: Map<String, Value> = input.clone();
    ctx.insert("_kind".to_string(), Value::String("githubChange".to_string()));
    ctx.insert("step".to_string(), step.clone());
    ctx.insert("plan".to_string(), plan.clone());
    ctx.insert(
        "change".to_string(),
        plan.get("change").cloned().unwrap_or(Value::Null),
    );
    ctx.insert("stage".to_string(), Value::String("key".to_string()));
    let q = new_flow_session(state, ctx);
    Ok(flow_call(q, "C", json!({"t": "h", "m": "gak", "l": [step]})))
}

fn github_change_fail(
    ctx: &mut Map<String, Value>,
    q: u64,
    error_key: Option<&str>,
    error: Option<&str>,
    params: Option<Value>,
) -> Value {
    let step = ctx.get("step").cloned().unwrap_or(Value::Null);
    let mut pending = Map::new();
    if let Some(key) = error_key {
        pending.insert("x".to_string(), Value::String(key.to_string()));
    }
    if let Some(error) = error {
        pending.insert("e".to_string(), Value::String(error.to_string()));
    }
    if let Some(params) = params {
        pending.insert("f".to_string(), params);
    }
    ctx.insert("pendingFail".to_string(), Value::Object(pending));
    ctx.insert("stage".to_string(), Value::String("logFail".to_string()));
    flow_call(
        q,
        "W",
        json!({
            "m": "A workflow GitHub output failed.",
            "d": {"stepId": step.get("id").cloned().unwrap_or(Value::Null)},
        }),
    )
}

fn github_change_flow_step(ctx: &mut Map<String, Value>, q: u64, result: Value) -> Result<Value, String> {
    let stage = ctx
        .get("stage")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let step = ctx.get("step").cloned().unwrap_or(Value::Null);
    let plan = ctx.get("plan").cloned().unwrap_or(Value::Null);
    match stage.as_str() {
        "key" => {
            ctx.insert("key".to_string(), result.clone());
            let action = plan
                .get("change")
                .and_then(|change| change.get("action"))
                .cloned()
                .unwrap_or(Value::Null);
            ctx.insert("stage".to_string(), Value::String("repeatable".to_string()));
            Ok(flow_call(q, "C", json!({"t": "h", "m": "ir", "l": [action]})))
        }
        "repeatable" => {
            ctx.insert("repeatable".to_string(), Value::Bool(result.as_bool() == Some(true)));
            let choose = plan.get("choose").cloned().unwrap_or(Value::Null);
            let choose_labels = choose.get("labels").and_then(Value::as_bool) == Some(true);
            let choose_person = choose.get("person").and_then(Value::as_bool) == Some(true);
            if choose_labels || choose_person {
                let repository = ctx
                    .get("change")
                    .and_then(|change| change.get("repository"))
                    .cloned()
                    .unwrap_or(Value::Null);
                ctx.insert("stage".to_string(), Value::String("options".to_string()));
                Ok(flow_call(q, "R", json!({"t": "p", "m": "options", "l": [repository]})))
            } else {
                github_change_attach(ctx, q)
            }
        }
        "options" => {
            if result.get("ok").and_then(Value::as_bool) != Some(true) {
                let error = result.get("e").and_then(Value::as_str).unwrap_or("");
                return Ok(github_change_fail(ctx, q, None, Some(error), None));
            }
            let options = result.get("v").cloned().unwrap_or(Value::Null);
            ctx.insert("options".to_string(), options.clone());
            let input_text = step.get("input").cloned().unwrap_or(Value::Null);
            let choose = plan
                .get("choose")
                .cloned()
                .unwrap_or(Value::Null);
            ctx.insert("stage".to_string(), Value::String("prompt".to_string()));
            Ok(flow_call(q, "C", json!({"t": "y", "m": "githubChoicePrompt", "l": [input_text, options, choose]})))
        }
        "prompt" => {
            let request = json!({
                "provider": null,
                "model": null,
                "effort": null,
                "prompt": result,
                "images": [],
            });
            ctx.insert("stage".to_string(), Value::String("answer".to_string()));
            Ok(flow_call(q, "R", json!({"t": "d", "m": "generateText", "l": [request], "z": "g"})))
        }
        "answer" => {
            if result.get("ok").and_then(Value::as_bool) != Some(true) {
                let error = result.get("e").and_then(Value::as_str).unwrap_or("");
                return Ok(github_change_fail(ctx, q, None, Some(error), None));
            }
            let answer = result.get("v").cloned().unwrap_or(Value::Null);
            let options = ctx.get("options").cloned().unwrap_or(Value::Null);
            let choose = plan.get("choose").cloned().unwrap_or(Value::Null);
            ctx.insert("stage".to_string(), Value::String("chosen".to_string()));
            Ok(flow_call(q, "C", json!({"t": "y", "m": "githubChoices", "l": [answer, options, choose]})))
        }
        "chosen" => {
            let change = ctx.get("change").cloned().unwrap_or(Value::Null);
            let choose = plan.get("choose").cloned().unwrap_or(Value::Null);
            let chosen = if result.is_object() { result.clone() } else { Value::Null };
            let string_array = |value: Option<&Value>| -> Vec<Value> {
                value
                    .and_then(Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(Value::as_str)
                            .map(|item| Value::String(item.to_string()))
                            .collect()
                    })
                    .unwrap_or_default()
            };
            let labels = string_array(change.get("labels"));
            let people = string_array(change.get("people"));
            let chosen_labels = string_array(chosen.get("labels"));
            let chosen_people = string_array(chosen.get("people"));
            let mut merge_input = Map::new();
            merge_input.insert(
                "chooseLabels".to_string(),
                Value::Bool(choose.get("labels").and_then(Value::as_bool) == Some(true)),
            );
            merge_input.insert(
                "choosePerson".to_string(),
                Value::Bool(choose.get("person").and_then(Value::as_bool) == Some(true)),
            );
            merge_input.insert(
                "chosenPresent".to_string(),
                Value::Bool(result.is_object()),
            );
            merge_input.insert("labels".to_string(), Value::Array(labels));
            merge_input.insert("people".to_string(), Value::Array(people));
            merge_input.insert("chosenLabels".to_string(), Value::Array(chosen_labels));
            merge_input.insert("chosenPeople".to_string(), Value::Array(chosen_people));
            let merged = github_choice_merge(&merge_input)?;
            if merged.get("kind").and_then(Value::as_str) == Some("fail") {
                let key = merged
                    .get("errorKey")
                    .and_then(Value::as_str)
                    .unwrap_or("error.workflow.githubChoseNothing");
                return Ok(github_change_fail(ctx, q, Some(key), None, None));
            }
            let mut next_change = change.as_object().cloned().unwrap_or_default();
            if let Some(labels) = merged.get("labels") {
                next_change.insert("labels".to_string(), labels.clone());
            }
            if let Some(people) = merged.get("people") {
                next_change.insert("people".to_string(), people.clone());
            }
            ctx.insert("change".to_string(), Value::Object(next_change));
            github_change_attach(ctx, q)
        }
        "attach" => {
            if result.get("ok").and_then(Value::as_bool) != Some(true) {
                let error = result.get("e").and_then(Value::as_str).unwrap_or("");
                return Ok(github_change_fail(ctx, q, None, Some(error), None));
            }
            let change = result.get("v").cloned().unwrap_or(Value::Null);
            ctx.insert("change".to_string(), change.clone());
            ctx.insert("stage".to_string(), Value::String("actionKeys".to_string()));
            Ok(flow_call(q, "C", json!({"t": "y", "m": "githubChangeKeys", "l": [change]})))
        }
        "actionKeys" => {
            let change = ctx.get("change").cloned().unwrap_or(Value::Null);
            let key = ctx.get("key").cloned().unwrap_or(Value::Null);
            let start = json!({
                "actionKey": key,
                "workflowId": step.get("workflowId").cloned().unwrap_or(Value::Null),
                "runId": step.get("runId").cloned().unwrap_or(Value::Null),
                "stepId": step.get("id").cloned().unwrap_or(Value::Null),
                "repository": change.get("repository").cloned().unwrap_or(Value::Null),
                "number": change.get("number").cloned().unwrap_or(Value::Null),
                "action": change.get("action").cloned().unwrap_or(Value::Null),
                "objectKeys": result,
            });
            ctx.insert("stage".to_string(), Value::String("started".to_string()));
            Ok(flow_call(q, "C", json!({"t": "g", "m": "startAction", "l": [start, "#n"]})))
        }
        "started" => {
            let change = ctx.get("change").cloned().unwrap_or(Value::Null);
            ctx.insert("stage".to_string(), Value::String("changed".to_string()));
            Ok(flow_call(q, "R", json!({"t": "p", "m": "change", "l": [change]})))
        }
        "changed" => {
            if result.get("ok").and_then(Value::as_bool) != Some(true) {
                let key = ctx.get("key").cloned().unwrap_or(Value::Null);
                ctx.insert(
                    "changeFailure".to_string(),
                    result.clone(),
                );
                ctx.insert("stage".to_string(), Value::String("dropped".to_string()));
                return Ok(flow_call(q, "C", json!({"t": "g", "m": "dropAction", "l": [key]})));
            }
            let value = result.get("v").cloned().unwrap_or(Value::Null);
            ctx.insert("changeResult".to_string(), value.clone());
            let change = ctx.get("change").cloned().unwrap_or(Value::Null);
            ctx.insert("stage".to_string(), Value::String("resultKeys".to_string()));
            Ok(flow_call(q, "C", json!({"t": "y", "m": "githubResultKeys", "l": [change, value]})))
        }
        "dropped" => {
            let failure = ctx.get("changeFailure").cloned().unwrap_or(Value::Null);
            let object = failure.get("d").and_then(Value::as_object);
            let code = object
                .and_then(|value| value.get("code"))
                .and_then(Value::as_str)
                .unwrap_or("");
            let message = object
                .and_then(|value| value.get("message"))
                .and_then(Value::as_str)
                .map(str::to_string)
                .or_else(|| failure.get("e").and_then(Value::as_str).map(str::to_string))
                .unwrap_or_default();
            let repeatable = flag(ctx, "repeatable");
            if code == "unreachable" && !repeatable {
                return Ok(github_change_fail(
                    ctx,
                    q,
                    Some("error.workflow.githubUncertain"),
                    None,
                    None,
                ));
            }
            Ok(github_change_fail(ctx, q, None, Some(&message), None))
        }
        "resultKeys" => {
            let change_result = ctx.get("changeResult").cloned().unwrap_or(Value::Null);
            let created = change_result.get("created").cloned().unwrap_or(Value::Null);
            let number = if created.get("kind").and_then(Value::as_str) == Some("issue") {
                created.get("number").cloned().unwrap_or(Value::Null)
            } else {
                Value::Null
            };
            let key = ctx.get("key").cloned().unwrap_or(Value::Null);
            ctx.insert("stage".to_string(), Value::String("finished".to_string()));
            Ok(flow_call(q, "C", json!({"t": "g", "m": "finishAction", "l": [key, number, result, "#n"]})))
        }
        "finished" => {
            let change = ctx.get("change").cloned().unwrap_or(Value::Null);
            let change_result = ctx.get("changeResult").cloned().unwrap_or(Value::Null);
            ctx.insert("stage".to_string(), Value::String("outputText".to_string()));
            Ok(flow_call(q, "C", json!({"t": "y", "m": "githubOutputText", "l": [change, change_result]})))
        }
        "outputText" => {
            let output = result.as_str().unwrap_or("").to_string();
            ctx.insert("stage".to_string(), Value::String("settleDone".to_string()));
            Ok(flow_call(q, "S", settle_fields(&step, "done", Some(&output), None, None, None, None)))
        }
        "settleDone" => {
            ctx.insert("stage".to_string(), Value::String("sweep".to_string()));
            Ok(flow_call(q, "K", json!({})))
        }
        "logFail" => {
            let pending = ctx.get("pendingFail").cloned().unwrap_or(Value::Null);
            let key = pending.get("x").and_then(Value::as_str);
            let error = pending.get("e").and_then(Value::as_str);
            let params = pending.get("f").cloned();
            ctx.insert("stage".to_string(), Value::String("afterLogFail".to_string()));
            Ok(flow_call(q, "S", settle_fields(&step, "failed", None, None, key, params, error)))
        }
        "afterLogFail" => {
            ctx.insert("stage".to_string(), Value::String("sweep".to_string()));
            Ok(flow_call(q, "K", json!({})))
        }
        "sweep" => Ok(flow_end(Value::Null)),
        _ => Err(invalid()),
    }
}

fn github_change_attach(ctx: &mut Map<String, Value>, q: u64) -> Result<Value, String> {
    let change = ctx.get("change").cloned().unwrap_or(Value::Null);
    ctx.insert("stage".to_string(), Value::String("attach".to_string()));
    Ok(flow_call(q, "R", json!({"t": "p", "m": "attachFiles", "l": [change]})))
}


fn execute_settle(ctx: &mut Map<String, Value>, _q: u64, action: Value, stage: &str) -> Value {
    ctx.insert("stage".to_string(), Value::String(stage.to_string()));
    action
}

fn execute_plan_action(
    ctx: &mut Map<String, Value>,
    q: u64,
    plan: &Value,
) -> Result<Value, String> {
    let step = ctx.get("step").cloned().unwrap_or(Value::Null);
    let node = ctx.get("node").cloned().unwrap_or(Value::Null);
    let run = ctx.get("run").cloned().unwrap_or(Value::Null);
    let action = plan.get("action").and_then(Value::as_str).unwrap_or("");
    match action {
        "triggerDone" => {
            ctx.insert("stage".to_string(), Value::String("triggerOutput".to_string()));
            Ok(flow_call(q, "C", json!({"t": "h", "m": "to", "l": [node, run]})))
        }
        "promptDone" => {
            let output = field_text_value(&node, "text");
            let settle = flow_call(q, "S", settle_fields(&step, "done", Some(&output), None, None, None, None));
            Ok(execute_settle(ctx, q, settle, "settleEnd"))
        }
        "sendAgent" => {
            ctx.insert("stage".to_string(), Value::String("afterAction".to_string()));
            Ok(flow_call(q, "E", json!({"t": "h", "m": "sa", "l": [step]})))
        }
        "conditionCheck" => {
            let branch = plan.get("branch").and_then(Value::as_str).unwrap_or("no").to_string();
            let output = step.get("input").and_then(Value::as_str).unwrap_or("").to_string();
            let settle = flow_call(q, "S", settle_fields(&step, "done", Some(&output), Some(&branch), None, None, None));
            Ok(execute_settle(ctx, q, settle, "settleEnd"))
        }
        "checkFailed" => {
            let settle = flow_call(q, "S", settle_fields(&step, "failed", None, None, Some("error.workflow.checkInvalid"), None, None));
            Ok(execute_settle(ctx, q, settle, "settleEnd"))
        }
        "startGeneration" => {
            ctx.insert("stage".to_string(), Value::String("afterAction".to_string()));
            Ok(flow_call(q, "E", json!({"t": "h", "m": "sg", "l": [step, node, run]})))
        }
        "startMedia" => {
            ctx.insert("stage".to_string(), Value::String("afterAction".to_string()));
            Ok(flow_call(q, "E", json!({"t": "h", "m": "sm", "l": [step, node, run]})))
        }
        "assetDone" => {
            let output = field_text_value(&node, "fileId");
            let settle = flow_call(q, "S", settle_fields(&step, "done", Some(&output), None, None, None, None));
            Ok(execute_settle(ctx, q, settle, "settleEnd"))
        }
        "awaitApproval" => {
            ctx.insert("stage".to_string(), Value::String("awaitApproval".to_string()));
            Ok(flow_call(q, "C", json!({"t": "r", "m": "awaitApproval", "l": [step.get("id").cloned().unwrap_or(Value::Null), "#n"]})))
        }
        "sendOutput" => {
            ctx.insert("stage".to_string(), Value::String("afterAction".to_string()));
            Ok(flow_call(q, "E", json!({"t": "h", "m": "so", "l": [step, node]})))
        }
        "sendChannelNote" => {
            ctx.insert("stage".to_string(), Value::String("afterAction".to_string()));
            Ok(flow_call(q, "E", json!({"t": "h", "m": "sc", "l": [step, node]})))
        }
        "sendGitHub" => {
            ctx.insert("stage".to_string(), Value::String("afterAction".to_string()));
            Ok(flow_call(q, "E", json!({"t": "h", "m": "sgh", "l": [step, node, run]})))
        }
        "sendDiscord" => {
            ctx.insert("stage".to_string(), Value::String("afterAction".to_string()));
            Ok(flow_call(q, "E", json!({"t": "h", "m": "sdd", "l": [step, node, run]})))
        }
        "sendTelegram" => {
            ctx.insert("stage".to_string(), Value::String("afterAction".to_string()));
            Ok(flow_call(q, "E", json!({"t": "h", "m": "stg", "l": [step, node, run]})))
        }
        "sendSlack" => {
            ctx.insert("stage".to_string(), Value::String("afterAction".to_string()));
            Ok(flow_call(q, "E", json!({"t": "h", "m": "ssl", "l": [step, node, run]})))
        }
        "outputNotice" => {
            ctx.insert("stage".to_string(), Value::String("noticeValues".to_string()));
            Ok(flow_call(q, "C", json!({"t": "h", "m": "tv", "l": [step, run, "person"]})))
        }
        _ => {
            let settle = flow_call(q, "S", settle_fields(&step, "failed", None, None, Some("error.workflow.nodeUnsupported"), None, None));
            Ok(execute_settle(ctx, q, settle, "settleEnd"))
        }
    }
}

fn execute_plan_for(ctx: &Map<String, Value>, check_present: bool, check_valid: bool, check_passes: bool) -> Result<Value, String> {
    let node = ctx.get("node").cloned().unwrap_or(Value::Null);
    let kind = node.get("kind").and_then(Value::as_str).unwrap_or("");
    let mut input = Map::new();
    input.insert("kind".to_string(), Value::String(kind.to_string()));
    input.insert("target".to_string(), Value::String(field_text_value(&node, "target")));
    input.insert("checkPresent".to_string(), Value::Bool(check_present));
    input.insert("checkValid".to_string(), Value::Bool(check_valid));
    input.insert("checkPasses".to_string(), Value::Bool(check_passes));
    execute_plan(&input)
}

fn execute_flow_start(state: &mut FlowState, input: &Map<String, Value>) -> Result<Value, String> {
    let mut ctx: Map<String, Value> = input.clone();
    ctx.insert("_kind".to_string(), Value::String("execute".to_string()));
    ctx.insert("stage".to_string(), Value::String("unsupported".to_string()));
    let node = input.get("node").cloned().unwrap_or(Value::Null);
    let q = new_flow_session(state, ctx);
    Ok(flow_call(q, "E", json!({"t": "w", "m": "walk", "l": ["unsupportedNode", {"node": node}]})))
}

fn execute_flow_step(ctx: &mut Map<String, Value>, q: u64, result: Value) -> Result<Value, String> {
    let stage = ctx
        .get("stage")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let step = ctx.get("step").cloned().unwrap_or(Value::Null);
    let node = ctx.get("node").cloned().unwrap_or(Value::Null);
    let run = ctx.get("run").cloned().unwrap_or(Value::Null);
    match stage.as_str() {
        "unsupported" => {
            if result.as_bool() == Some(true) {
                let settle = flow_call(q, "S", settle_fields(&step, "failed", None, None, Some("error.workflow.nodeUnsupported"), None, None));
                return Ok(execute_settle(ctx, q, settle, "settleEnd"));
            }
            ctx.insert("stage".to_string(), Value::String("gap".to_string()));
            Ok(flow_call(q, "E", json!({"t": "h", "m": "ag", "l": [step, node, run]})))
        }
        "gap" => {
            if let Some(gap) = result.as_str() {
                let settle = flow_call(q, "S", settle_fields(&step, "failed", None, None, None, None, Some(gap)));
                return Ok(execute_settle(ctx, q, settle, "settleEnd"));
            }
            let check_text = field_text_value(&node, "check");
            let check_present = node.get("kind").and_then(Value::as_str) == Some("condition")
                && !trim_js(&check_text).is_empty();
            if check_present {
                ctx.insert("stage".to_string(), Value::String("parsed".to_string()));
                return Ok(flow_call(q, "C", json!({"t": "i", "m": "parseWorkflowCheck", "l": [check_text]})));
            }
            let plan = execute_plan_for(ctx, false, false, false)?;
            execute_plan_action(ctx, q, &plan)
        }
        "parsed" => {
            if !result.is_array() {
                let plan = execute_plan_for(ctx, true, false, false)?;
                return execute_plan_action(ctx, q, &plan);
            }
            ctx.insert("check".to_string(), result);
            ctx.insert("stage".to_string(), Value::String("answerObj".to_string()));
            Ok(flow_call(q, "C", json!({"t": "h", "m": "ao", "l": [step, run]})))
        }
        "answerObj" => {
            let check = ctx.get("check").cloned().unwrap_or(Value::Null);
            ctx.insert("stage".to_string(), Value::String("passes".to_string()));
            Ok(flow_call(q, "C", json!({"t": "i", "m": "workflowCheckPasses", "l": [check, result]})))
        }
        "passes" => {
            let plan = execute_plan_for(ctx, true, true, result.as_bool() == Some(true))?;
            execute_plan_action(ctx, q, &plan)
        }
        "triggerOutput" => {
            let output = result.as_str().unwrap_or("").to_string();
            let settle = flow_call(q, "S", settle_fields(&step, "done", Some(&output), None, None, None, None));
            Ok(execute_settle(ctx, q, settle, "settleEnd"))
        }
        "awaitApproval" => {
            if result.as_bool() != Some(true) {
                return Ok(flow_end(Value::Null));
            }
            ctx.insert("stage".to_string(), Value::String("afterApprovalChanged".to_string()));
            let workflow_id = step.get("workflowId").cloned().unwrap_or(Value::Null);
            Ok(flow_call(q, "H", json!({"w": workflow_id})))
        }
        "afterApprovalChanged" => {
            let workflow_id = step.get("workflowId").cloned().unwrap_or(Value::Null);
            ctx.insert("stage".to_string(), Value::String("approvalTitle".to_string()));
            Ok(flow_call(q, "C", json!({"t": "h", "m": "ti", "l": [workflow_id]})))
        }
        "approvalTitle" => {
            ctx.insert("workflowTitle".to_string(), result.clone());
            ctx.insert("stage".to_string(), Value::String("approvalValues".to_string()));
            Ok(flow_call(q, "C", json!({"t": "h", "m": "tv", "l": [step, run, "person"]})))
        }
        "approvalValues" => {
            let entries = result.as_array().cloned().unwrap_or_default();
            let mut values: HashMap<String, String> = HashMap::new();
            for entry in entries {
                if let Some(pair) = entry.as_array()
                    && pair.len() >= 2
                    && let (Some(key), Some(value)) = (pair[0].as_str(), pair[1].as_str())
                {
                    values.insert(key.to_string(), value.to_string());
                }
            }
            let question = fill_template(&field_text_value(&node, "question"), &values);
            let mut payload = Map::new();
            payload.insert("kind".to_string(), Value::String("approval".to_string()));
            payload.insert("workflowId".to_string(), step.get("workflowId").cloned().unwrap_or(Value::Null));
            payload.insert("workflowTitle".to_string(), ctx.get("workflowTitle").cloned().unwrap_or(Value::Null));
            payload.insert("text".to_string(), Value::String(question));
            ctx.insert("stage".to_string(), Value::String("afterAction".to_string()));
            Ok(flow_call(q, "C", json!({"t": "d", "m": "notify", "l": [Value::Object(payload)]})))
        }
        "noticeValues" => {
            let entries = result.as_array().cloned().unwrap_or_default();
            let mut values: HashMap<String, String> = HashMap::new();
            for entry in entries {
                if let Some(pair) = entry.as_array()
                    && pair.len() >= 2
                    && let (Some(key), Some(value)) = (pair[0].as_str(), pair[1].as_str())
                {
                    values.insert(key.to_string(), value.to_string());
                }
            }
            let filled = fill_template(&field_text_value(&node, "title"), &values);
            let trimmed = trim_js(&filled).to_string();
            if !trimmed.is_empty() {
                let mut payload = Map::new();
                payload.insert("kind".to_string(), Value::String("output".to_string()));
                payload.insert("workflowId".to_string(), step.get("workflowId").cloned().unwrap_or(Value::Null));
                payload.insert("workflowTitle".to_string(), Value::String(trimmed));
                payload.insert("text".to_string(), step.get("input").cloned().unwrap_or(Value::Null));
                ctx.insert("stage".to_string(), Value::String("noticeNotify".to_string()));
                return Ok(flow_call(q, "C", json!({"t": "d", "m": "notify", "l": [Value::Object(payload)]})));
            }
            let workflow_id = step.get("workflowId").cloned().unwrap_or(Value::Null);
            ctx.insert("stage".to_string(), Value::String("noticeTitle".to_string()));
            Ok(flow_call(q, "C", json!({"t": "h", "m": "ti", "l": [workflow_id]})))
        }
        "noticeTitle" => {
            let mut payload = Map::new();
            payload.insert("kind".to_string(), Value::String("output".to_string()));
            payload.insert("workflowId".to_string(), step.get("workflowId").cloned().unwrap_or(Value::Null));
            payload.insert("workflowTitle".to_string(), result);
            payload.insert("text".to_string(), step.get("input").cloned().unwrap_or(Value::Null));
            ctx.insert("stage".to_string(), Value::String("noticeNotify".to_string()));
            Ok(flow_call(q, "C", json!({"t": "d", "m": "notify", "l": [Value::Object(payload)]})))
        }
        "noticeNotify" => {
            let input = step.get("input").and_then(Value::as_str).unwrap_or("").to_string();
            let settle = flow_call(q, "S", settle_fields(&step, "done", Some(&input), None, None, None, None));
            Ok(execute_settle(ctx, q, settle, "settleEnd"))
        }
        "settleEnd" | "afterAction" => Ok(flow_end(Value::Null)),
        _ => Err(invalid()),
    }
}



fn mention_match_action(q: u64, kind: &str, node: &Value, mention: &Value) -> Value {
    match kind {
        "discord" => flow_call(q, "C", json!({"t": "x", "m": "discordTriggerMatches", "l": [node, mention]})),
        "telegram" => flow_call(q, "C", json!({"t": "u", "m": "telegramTriggerMatches", "l": [node, mention]})),
        _ => flow_call(q, "C", json!({"t": "z", "m": "slackTriggerMatches", "l": [node, mention]})),
    }
}

fn mention_payload_action(q: u64, kind: &str, node: &Value, mention: &Value) -> Value {
    let node_id = node.get("id").cloned().unwrap_or(Value::Null);
    match kind {
        "discord" => flow_call(q, "C", json!({"t": "x", "m": "workflowDiscordPayload", "l": [node_id, mention]})),
        "telegram" => flow_call(q, "C", json!({"t": "u", "m": "workflowTelegramPayload", "l": [node_id, mention]})),
        _ => flow_call(q, "C", json!({"t": "z", "m": "workflowSlackPayload", "l": [node_id, mention]})),
    }
}

fn mention_message_action(q: u64, kind: &str, payload: &Value) -> Value {
    match kind {
        "discord" => flow_call(q, "C", json!({"t": "x", "m": "discordTriggerMessage", "l": [payload]})),
        "telegram" => flow_call(q, "C", json!({"t": "u", "m": "telegramTriggerMessage", "l": [payload]})),
        _ => flow_call(q, "C", json!({"t": "z", "m": "slackTriggerMessage", "l": [payload]})),
    }
}

fn mention_open_next(ctx: &mut Map<String, Value>, q: u64) -> Result<Value, String> {
    let list = ctx
        .get("openRunList")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let workflow_id = ctx.get("currentWorkflowId").cloned().unwrap_or(Value::Null);
    let kind = ctx.get("kind").and_then(Value::as_str).unwrap_or("").to_string();
    let mut index = ctx.get("openRunIndex").and_then(Value::as_u64).unwrap_or(0) as usize;
    while index < list.len() {
        let run = &list[index];
        if run.get("workflowId") != Some(&workflow_id) {
            index += 1;
            continue;
        }
        let count = ctx.get("openCount").and_then(Value::as_u64).unwrap_or(0) + 1;
        ctx.insert("openCount".to_string(), json!(count));
        if run.get("source").and_then(Value::as_str) == Some(kind.as_str()) {
            let payload = run.get("payload").cloned().unwrap_or(Value::Null);
            ctx.insert("openRunIndex".to_string(), json!(index));
            ctx.insert("stage".to_string(), Value::String("openMessage".to_string()));
            return Ok(mention_message_action(q, &kind, &payload));
        }
        index += 1;
    }
    let same = flag(ctx, "sameMessage");
    if same {
        ctx.insert("started".to_string(), Value::Bool(true));
        let selection_index = ctx.get("index").and_then(Value::as_u64).unwrap_or(0) + 1;
        ctx.insert("index".to_string(), json!(selection_index));
        return mention_advance_selection(ctx, q);
    }
    if ctx.get("openCount").and_then(Value::as_u64).unwrap_or(0) > 0 {
        let selection_index = ctx.get("index").and_then(Value::as_u64).unwrap_or(0) + 1;
        ctx.insert("index".to_string(), json!(selection_index));
        return mention_advance_selection(ctx, q);
    }
    let detail_workflow = workflow_id;
    ctx.insert("stage".to_string(), Value::String("detail".to_string()));
    Ok(flow_call(q, "A", json!({"t": "s", "m": "detail", "l": [detail_workflow]})))
}

fn mention_flow_start(state: &mut FlowState, input: &Map<String, Value>) -> Result<Value, String> {
    let mut ctx: Map<String, Value> = input.clone();
    ctx.insert("_kind".to_string(), Value::String("mention".to_string()));
    ctx.insert("stage".to_string(), Value::String("listed".to_string()));
    ctx.insert("selection".to_string(), Value::Array(Vec::new()));
    ctx.insert("started".to_string(), Value::Bool(false));
    let q = new_flow_session(state, ctx);
    Ok(flow_call(q, "A", json!({"t": "s", "m": "listWithGraphs", "l": []})))
}

fn mention_advance_selection(ctx: &mut Map<String, Value>, q: u64) -> Result<Value, String> {
    let selection = ctx
        .get("selection")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let index = ctx.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
    if index >= selection.len() {
        let started = flag(ctx, "started");
        return Ok(flow_end(Value::String(
            if started { "started" } else { "skipped" }.to_string(),
        )));
    }
    let entry = selection[index].clone();
    let workflow_id = entry.get("workflowId").cloned().unwrap_or(Value::Null);
    let node = entry.get("node").cloned().unwrap_or(Value::Null);
    ctx.insert("currentWorkflowId".to_string(), workflow_id.clone());
    ctx.insert("currentNode".to_string(), node.clone());
    ctx.insert("stage".to_string(), Value::String("openRuns".to_string()));
    ctx.insert("openRunIndex".to_string(), json!(0));
    ctx.insert("openCount".to_string(), json!(0));
    ctx.insert("sameMessage".to_string(), Value::Bool(false));
    Ok(flow_call(q, "C", json!({"t": "h", "m": "orn", "l": []})))
}

fn mention_find_next(ctx: &mut Map<String, Value>, q: u64) -> Result<Value, String> {
    let listed = ctx
        .get("listed")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let kind = ctx.get("kind").and_then(Value::as_str).unwrap_or("").to_string();
    let mention = ctx.get("mention").cloned().unwrap_or(Value::Null);
    loop {
        let wf_index = ctx.get("wfIndex").and_then(Value::as_u64).unwrap_or(0) as usize;
        if wf_index >= listed.len() {
            let selection = ctx
                .get("selection")
                .and_then(Value::as_array)
                .map_or(0, Vec::len);
            if selection == 0 {
                return Ok(flow_end(Value::String("none".to_string())));
            }
            ctx.insert("index".to_string(), json!(0));
            return mention_advance_selection(ctx, q);
        }
        let workflow = &listed[wf_index];
        let paused = workflow
            .get("summary")
            .is_some_and(|summary| summary.as_object().is_some_and(|summary| flag(summary, "paused")));
        let newer = workflow
            .get("needsNewerApp")
            .and_then(Value::as_bool)
            == Some(true);
        if paused || newer {
            ctx.insert("wfIndex".to_string(), json!(wf_index + 1));
            ctx.insert("nodeIndex".to_string(), json!(0));
            continue;
        }
        let nodes = workflow
            .get("graph")
            .and_then(|graph| graph.get("nodes"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let node_index = ctx.get("nodeIndex").and_then(Value::as_u64).unwrap_or(0) as usize;
        if node_index >= nodes.len() {
            ctx.insert("wfIndex".to_string(), json!(wf_index + 1));
            ctx.insert("nodeIndex".to_string(), json!(0));
            continue;
        }
        let node = nodes[node_index].clone();
        let workflow_id = workflow
            .get("summary")
            .and_then(|summary| summary.get("id"))
            .cloned()
            .unwrap_or(Value::Null);
        let node_id = node.get("id").cloned().unwrap_or(Value::Null);
        ctx.insert("currentWorkflowId".to_string(), workflow_id.clone());
        ctx.insert("currentNode".to_string(), node.clone());
        ctx.insert("currentNodeId".to_string(), node_id);
        ctx.insert(
            "nodeIndex".to_string(),
            json!(node_index + 1),
        );
        ctx.insert("stage".to_string(), Value::String("match".to_string()));
        return Ok(mention_match_action(q, &kind, &node, &mention));
    }
}

fn mention_flow_step(ctx: &mut Map<String, Value>, q: u64, result: Value) -> Result<Value, String> {
    let stage = ctx
        .get("stage")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match stage.as_str() {
        "listed" => {
            let listed = result.as_array().cloned().unwrap_or_default();
            ctx.insert("listed".to_string(), Value::Array(listed));
            ctx.insert("wfIndex".to_string(), json!(0));
            ctx.insert("nodeIndex".to_string(), json!(0));
            mention_find_next(ctx, q)
        }
        "match" => {
            if result.as_bool() == Some(true) {
                let mut selection = ctx
                    .get("selection")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                selection.push(json!({
                    "workflowId": ctx.get("currentWorkflowId").cloned().unwrap_or(Value::Null),
                    "nodeId": ctx.get("currentNodeId").cloned().unwrap_or(Value::Null),
                    "node": ctx.get("currentNode").cloned().unwrap_or(Value::Null),
                }));
                ctx.insert("selection".to_string(), Value::Array(selection));
            }
            mention_find_next(ctx, q)
        }
        "openRuns" => {
            let list = result.as_array().cloned().unwrap_or_default();
            ctx.insert("openRunList".to_string(), Value::Array(list));
            ctx.insert("openRunIndex".to_string(), json!(0));
            ctx.insert("openCount".to_string(), json!(0));
            ctx.insert("sameMessage".to_string(), Value::Bool(false));
            mention_open_next(ctx, q)
        }
        "openMessage" => {
            let mention = ctx.get("mention").cloned().unwrap_or(Value::Null);
            let m = mention.as_object();
            let kind = ctx.get("kind").and_then(Value::as_str).unwrap_or("").to_string();
            let same = if let Some(message) = result.as_object() {
                match kind.as_str() {
                    "discord" => message.get("messageId") == m.and_then(|value| value.get("messageId")),
                    "telegram" => message.get("connectionId") == m.and_then(|value| value.get("connectionId")) && message.get("messageId") == m.and_then(|value| value.get("messageId")),
                    _ => message.get("channelId") == m.and_then(|value| value.get("channelId")) && message.get("messageId") == m.and_then(|value| value.get("messageId")),
                }
            } else {
                false
            };
            if same {
                ctx.insert("started".to_string(), Value::Bool(true));
                let selection_index = ctx.get("index").and_then(Value::as_u64).unwrap_or(0) + 1;
                ctx.insert("index".to_string(), json!(selection_index));
                return mention_advance_selection(ctx, q);
            }
            let index = ctx.get("openRunIndex").and_then(Value::as_u64).unwrap_or(0) + 1;
            ctx.insert("openRunIndex".to_string(), json!(index));
            mention_open_next(ctx, q)
        }
        "detail" => {
            if !result.is_object() {
                let index = ctx.get("index").and_then(Value::as_u64).unwrap_or(0) + 1;
                ctx.insert("index".to_string(), json!(index));
                return mention_advance_selection(ctx, q);
            }
            ctx.insert("currentDetail".to_string(), result.clone());
            let kind = ctx.get("kind").and_then(Value::as_str).unwrap_or("").to_string();
            let node = ctx.get("currentNode").cloned().unwrap_or(Value::Null);
            let mention = ctx.get("mention").cloned().unwrap_or(Value::Null);
            ctx.insert("stage".to_string(), Value::String("payload".to_string()));
            Ok(mention_payload_action(q, &kind, &node, &mention))
        }
        "payload" => {
            let payload = result.as_str().unwrap_or("").to_string();
            let kind = ctx.get("kind").and_then(Value::as_str).unwrap_or("").to_string();
            let mention = ctx.get("mention").cloned().unwrap_or(Value::Null);
            let node = ctx.get("currentNode").cloned().unwrap_or(Value::Null);
            let node_id = node.get("id").and_then(Value::as_str).unwrap_or("");
            let key = match kind.as_str() {
                "discord" => format!(
                    "discord:{node_id}:{}",
                    mention.get("messageId").and_then(Value::as_str).unwrap_or("")
                ),
                "telegram" => format!(
                    "telegram:{node_id}:{}:{}",
                    mention.get("connectionId").and_then(Value::as_str).unwrap_or(""),
                    mention.get("messageId").and_then(Value::as_str).unwrap_or("")
                ),
                _ => format!(
                    "slack:{node_id}:{}:{}",
                    mention.get("channelId").and_then(Value::as_str).unwrap_or(""),
                    mention.get("messageId").and_then(Value::as_str).unwrap_or("")
                ),
            };
            let origin = json!({
                "source": kind,
                "idempotencyKey": key,
                "payload": payload,
                "scheduledFor": null,
            });
            let detail = ctx.get("currentDetail").cloned().unwrap_or(Value::Null);
            let started = flag(ctx, "started");
            let failure = ctx.get("failure").cloned().unwrap_or(Value::Null);
            ctx.insert("stage".to_string(), Value::String("begin".to_string()));
            Ok(flow_call(
                q,
                "mn",
                json!({
                    "m": failure,
                    "d": {"detail": detail, "node": node, "origin": origin, "started": started},
                }),
            ))
        }
        "begin" => {
            if result.get("ok").and_then(Value::as_bool) == Some(true) {
                ctx.insert("started".to_string(), Value::Bool(true));
            }
            let index = ctx.get("index").and_then(Value::as_u64).unwrap_or(0) + 1;
            ctx.insert("index".to_string(), json!(index));
            mention_advance_selection(ctx, q)
        }
        _ => Err(invalid()),
    }
}


fn is_open_step_value(step: &Value) -> bool {
    matches!(
        step.get("status").and_then(Value::as_str),
        Some("running" | "approval")
    )
}

fn sweep_flow_start(state: &mut FlowState, input: &Map<String, Value>) -> Result<Value, String> {
    let mut ctx: Map<String, Value> = input.clone();
    ctx.insert("_kind".to_string(), Value::String("sweepOnce".to_string()));
    ctx.insert("stage".to_string(), Value::String("queueIds".to_string()));
    ctx.insert("runIds".to_string(), Value::Array(Vec::new()));
    let q = new_flow_session(state, ctx);
    Ok(flow_call(q, "C", json!({"t": "h", "m": "qd", "l": []})))
}

fn sweep_add_ended(ctx: &mut Map<String, Value>, ended: bool) {
    if !ended {
        return;
    }
    let Some(step) = ctx.get("curStep").cloned() else { return };
    let Some(run_id) = step.get("runId").and_then(Value::as_str) else { return };
    if run_id.is_empty() {
        return;
    }
    let mut run_ids = ctx
        .get("runIds")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if !run_ids.iter().any(|id| id.as_str() == Some(run_id)) {
        run_ids.push(Value::String(run_id.to_string()));
        ctx.insert("runIds".to_string(), Value::Array(run_ids));
    }
}

fn sweep_next_open_step(ctx: &mut Map<String, Value>, q: u64) -> Result<Value, String> {
    let list = ctx
        .get("openStepList")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let index = ctx.get("openIndex").and_then(Value::as_u64).unwrap_or(0) as usize;
    if index >= list.len() {
        ctx.insert("stage".to_string(), Value::String("advance".to_string()));
        ctx.insert("advanceIndex".to_string(), json!(0));
        return sweep_advance_next(ctx, q);
    }
    let step = list[index].clone();
    ctx.insert("curStep".to_string(), step.clone());
    ctx.insert("stage".to_string(), Value::String("working".to_string()));
    let step_id = step.get("id").cloned().unwrap_or(Value::Null);
    Ok(flow_call(q, "C", json!({"t": "h", "m": "wh", "l": [step_id]})))
}

fn sweep_advance_next(ctx: &mut Map<String, Value>, q: u64) -> Result<Value, String> {
    let run_ids = ctx
        .get("runIds")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let index = ctx.get("advanceIndex").and_then(Value::as_u64).unwrap_or(0) as usize;
    if index >= run_ids.len() {
        ctx.insert("stage".to_string(), Value::String("waiting".to_string()));
        return Ok(flow_call(q, "C", json!({"t": "g", "m": "waitingWorkflows", "l": []})));
    }
    ctx.insert("stage".to_string(), Value::String("advanceDone".to_string()));
    Ok(flow_call(q, "E", json!({"t": "h", "m": "adv", "l": [run_ids[index]]})))
}

fn sweep_resolve_node(ctx: &mut Map<String, Value>, q: u64, run: Value) -> Result<Value, String> {
    let step = ctx.get("curStep").cloned().unwrap_or(Value::Null);
    let graph = run
        .get("graph")
        .filter(|value| value.is_object())
        .cloned()
        .or_else(|| ctx.get("resolveGraph").filter(|value| value.is_object()).cloned());
    if let Some(graph) = graph {
        let step_node_id = step.get("nodeId").cloned().unwrap_or(Value::Null);
        let node = graph
            .get("nodes")
            .and_then(Value::as_array)
            .and_then(|nodes| {
                nodes
                    .iter()
                    .find(|node| node.get("id") == Some(&step_node_id))
                    .cloned()
            });
        if let Some(node) = node {
            ctx.insert("stage".to_string(), Value::String("resolveExecuted".to_string()));
            return Ok(flow_call(q, "E", json!({"t": "h", "m": "ex", "l": [step, node, run]})));
        }
        ctx.insert("stage".to_string(), Value::String("resolveStepStatus".to_string()));
        return Ok(flow_call(
            q,
            "S",
            settle_fields(&step, "failed", None, None, Some("error.workflow.nodeMissing"), None, None),
        ));
    }
    if flag(ctx, "resolveDetailTried") {
        ctx.insert("stage".to_string(), Value::String("resolveStepStatus".to_string()));
        return Ok(flow_call(
            q,
            "S",
            settle_fields(&step, "failed", None, None, Some("error.workflow.nodeMissing"), None, None),
        ));
    }
    ctx.insert("resolveDetailTried".to_string(), Value::Bool(true));
    ctx.insert("resolveRun".to_string(), run);
    let workflow_id = step.get("workflowId").cloned().unwrap_or(Value::Null);
    ctx.insert("stage".to_string(), Value::String("resolveDetail".to_string()));
    Ok(flow_call(q, "C", json!({"t": "s", "m": "detail", "l": [workflow_id]})))
}

fn sweep_flow_step(ctx: &mut Map<String, Value>, q: u64, result: Value) -> Result<Value, String> {
    let stage = ctx
        .get("stage")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let step = ctx.get("curStep").cloned().unwrap_or(Value::Null);
    match stage.as_str() {
        "queueIds" => {
            let list = result.as_array().cloned().unwrap_or_default();
            ctx.insert("queueList".to_string(), Value::Array(list));
            ctx.insert("queueIndex".to_string(), json!(0));
            ctx.insert("stage".to_string(), Value::String("queueNext".to_string()));
            sweep_queue_next(ctx, q)
        }
        "queueNext" => sweep_queue_next(ctx, q),
        "queueStep" => {
            let running = result.get("status").and_then(Value::as_str) == Some("running");
            if running {
                let index = ctx.get("queueIndex").and_then(Value::as_u64).unwrap_or(0) + 1;
                ctx.insert("queueIndex".to_string(), json!(index));
                return sweep_queue_next(ctx, q);
            }
            ctx.insert("stage".to_string(), Value::String("queueSettle".to_string()));
            let id = ctx.get("curId").cloned().unwrap_or(Value::Null);
            Ok(flow_call(q, "C", json!({"t": "h", "m": "qs", "l": [id]})))
        }
        "queueSettle" => {
            let index = ctx.get("queueIndex").and_then(Value::as_u64).unwrap_or(0) + 1;
            ctx.insert("queueIndex".to_string(), json!(index));
            ctx.insert("stage".to_string(), Value::String("queueNext".to_string()));
            sweep_queue_next(ctx, q)
        }
        "openRuns" => {
            let list = result.as_array().cloned().unwrap_or_default();
            ctx.insert("runList".to_string(), Value::Array(list));
            ctx.insert("runIndex".to_string(), json!(0));
            ctx.insert("stage".to_string(), Value::String("openRunNext".to_string()));
            sweep_open_run_next(ctx, q)
        }
        "openRunNext" => sweep_open_run_next(ctx, q),
        "stoppingSteps" => {
            let list = result.as_array().cloned().unwrap_or_default();
            ctx.insert("stopStepList".to_string(), Value::Array(list));
            ctx.insert("stopStepIndex".to_string(), json!(0));
            ctx.insert("stage".to_string(), Value::String("stopNext".to_string()));
            sweep_stop_next(ctx, q)
        }
        "stopNext" => sweep_stop_next(ctx, q),
        "stopStepDone" => {
            let index = ctx.get("stopStepIndex").and_then(Value::as_u64).unwrap_or(0) + 1;
            ctx.insert("stopStepIndex".to_string(), json!(index));
            ctx.insert("stage".to_string(), Value::String("stopNext".to_string()));
            sweep_stop_next(ctx, q)
        }
        "unreadable" => {
            let list = result.as_array().cloned().unwrap_or_default();
            ctx.insert("unreadableList".to_string(), Value::Array(list));
            ctx.insert("stage".to_string(), Value::String("openSteps".to_string()));
            Ok(flow_call(q, "C", json!({"t": "r", "m": "openSteps", "l": []})))
        }
        "openSteps" => {
            let list = result.as_array().cloned().unwrap_or_default();
            ctx.insert("openStepList".to_string(), Value::Array(list));
            ctx.insert("openIndex".to_string(), json!(0));
            ctx.insert("stage".to_string(), Value::String("openStepNext".to_string()));
            sweep_next_open_step(ctx, q)
        }
        "openStepNext" => sweep_next_open_step(ctx, q),
        "working" => {
            let working = result.as_bool() == Some(true);
            let unreadable = ctx
                .get("unreadableList")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let run_id = step.get("runId").cloned().unwrap_or(Value::Null);
            let run_unreadable = run_id
                .as_str()
                .is_some_and(|id| unreadable.iter().any(|entry| entry.as_str() == Some(id)));
            let has_delivery_id = step
                .get("deliveryId")
                .is_some_and(|value| !value.is_null());
            let mut input = Map::new();
            input.insert(
                "status".to_string(),
                step.get("status").cloned().unwrap_or(Value::Null),
            );
            input.insert("runId".to_string(), run_id);
            input.insert("runUnreadable".to_string(), Value::Bool(run_unreadable));
            input.insert(
                "kind".to_string(),
                step.get("kind").cloned().unwrap_or(Value::Null),
            );
            input.insert("hasDeliveryId".to_string(), Value::Bool(has_delivery_id));
            input.insert("working".to_string(), Value::Bool(working));
            let action = sweep_step_plan(&input)?;
            let action_name = action.as_str().unwrap_or("skip");
            match action_name {
                "skip" => {
                    let index = ctx.get("openIndex").and_then(Value::as_u64).unwrap_or(0) + 1;
                    ctx.insert("openIndex".to_string(), json!(index));
                    ctx.insert("stage".to_string(), Value::String("openStepNext".to_string()));
                    sweep_next_open_step(ctx, q)
                }
                "sendAgent" => {
                    ctx.insert("stage".to_string(), Value::String("sendAgentStatus".to_string()));
                    Ok(flow_call(q, "E", json!({"t": "h", "m": "sa", "l": [step]})))
                }
                "settleDelivery" => {
                    ctx.insert("stage".to_string(), Value::String("endedResult".to_string()));
                    Ok(flow_call(q, "E", json!({"t": "h", "m": "sdl", "l": [step]})))
                }
                "resumeImage" => {
                    ctx.insert("stage".to_string(), Value::String("resumeImageCheck".to_string()));
                    Ok(flow_call(q, "C", json!({"t": "h", "m": "rpm", "l": [step]})))
                }
                "resumeOutput" => {
                    ctx.insert("stage".to_string(), Value::String("endedResult".to_string()));
                    Ok(flow_call(q, "E", json!({"t": "h", "m": "ron", "l": [step]})))
                }
                "failInterrupted" => {
                    ctx.insert("stage".to_string(), Value::String("endedResult".to_string()));
                    Ok(flow_call(q, "S", settle_fields(&step, "failed", None, None, Some("error.workflow.interrupted"), None, None)))
                }
                _ => {
                    let run_id = step.get("runId").and_then(Value::as_str).filter(|value| !value.is_empty()).map(str::to_string);
                    if let Some(run_id) = run_id {
                        ctx.insert("stage".to_string(), Value::String("resolveRun".to_string()));
                        Ok(flow_call(q, "C", json!({"t": "r", "m": "run", "l": [run_id]})))
                    } else {
                        sweep_resolve_node(ctx, q, Value::Null)
                    }
                }
            }
        }
        "sendAgentStatus" => {
            ctx.insert("stage".to_string(), Value::String("sendAgentEnded".to_string()));
            let step_id = step.get("id").cloned().unwrap_or(Value::Null);
            Ok(flow_call(q, "C", json!({"t": "r", "m": "step", "l": [step_id]})))
        }
        "sendAgentEnded" => {
            let ended = result.get("status").and_then(Value::as_str) != Some("running");
            sweep_add_ended(ctx, ended);
            let index = ctx.get("openIndex").and_then(Value::as_u64).unwrap_or(0) + 1;
            ctx.insert("openIndex".to_string(), json!(index));
            ctx.insert("stage".to_string(), Value::String("openStepNext".to_string()));
            sweep_next_open_step(ctx, q)
        }
        "endedResult" => {
            let ended = result.as_bool() == Some(true);
            sweep_add_ended(ctx, ended);
            let index = ctx.get("openIndex").and_then(Value::as_u64).unwrap_or(0) + 1;
            ctx.insert("openIndex".to_string(), json!(index));
            ctx.insert("stage".to_string(), Value::String("openStepNext".to_string()));
            sweep_next_open_step(ctx, q)
        }
        "resumeImageCheck" => {
            if result.is_object() {
                ctx.insert("stage".to_string(), Value::String("resumeImageStarted".to_string()));
                let node = result.get("node").cloned().unwrap_or(Value::Null);
                let run = result.get("run").cloned().unwrap_or(Value::Null);
                Ok(flow_call(q, "E", json!({"t": "h", "m": "sm", "l": [step, node, run, true]})))
            } else {
                ctx.insert("stage".to_string(), Value::String("endedResult".to_string()));
                Ok(flow_call(q, "S", settle_fields(&step, "failed", None, None, Some("error.workflow.interrupted"), None, None)))
            }
        }
        "resumeImageStarted" => {
            let index = ctx.get("openIndex").and_then(Value::as_u64).unwrap_or(0) + 1;
            ctx.insert("openIndex".to_string(), json!(index));
            ctx.insert("stage".to_string(), Value::String("openStepNext".to_string()));
            sweep_next_open_step(ctx, q)
        }
        "resolveRun" => sweep_resolve_node(ctx, q, result),
        "resolveDetail" => {
            let run = ctx.get("resolveRun").cloned().unwrap_or(Value::Null);
            if let Some(graph) = result.get("graph").filter(|value| value.is_object()).cloned() {
                ctx.insert("resolveGraph".to_string(), graph);
            }
            sweep_resolve_node(ctx, q, run)
        }
        "resolveExecuted" | "resolveStepStatus" => {
            ctx.insert("stage".to_string(), Value::String("resolveEnded".to_string()));
            let step_id = step.get("id").cloned().unwrap_or(Value::Null);
            Ok(flow_call(q, "C", json!({"t": "r", "m": "step", "l": [step_id]})))
        }
        "resolveEnded" => {
            let ended = result.get("status").and_then(Value::as_str) != Some("running");
            sweep_add_ended(ctx, ended);
            let index = ctx.get("openIndex").and_then(Value::as_u64).unwrap_or(0) + 1;
            ctx.insert("openIndex".to_string(), json!(index));
            ctx.insert("stage".to_string(), Value::String("openStepNext".to_string()));
            sweep_next_open_step(ctx, q)
        }
        "advance" => sweep_advance_next(ctx, q),
        "advanceDone" => {
            let index = ctx.get("advanceIndex").and_then(Value::as_u64).unwrap_or(0) + 1;
            ctx.insert("advanceIndex".to_string(), json!(index));
            ctx.insert("stage".to_string(), Value::String("advance".to_string()));
            sweep_advance_next(ctx, q)
        }
        "waiting" => {
            let list = result.as_array().cloned().unwrap_or_default();
            ctx.insert("waitingList".to_string(), Value::Array(list));
            ctx.insert("waitingIndex".to_string(), json!(0));
            ctx.insert("stage".to_string(), Value::String("waitingNext".to_string()));
            sweep_waiting_next(ctx, q)
        }
        "waitingNext" => sweep_waiting_next(ctx, q),
        "waitingDone" => {
            let index = ctx.get("waitingIndex").and_then(Value::as_u64).unwrap_or(0) + 1;
            ctx.insert("waitingIndex".to_string(), json!(index));
            ctx.insert("stage".to_string(), Value::String("waitingNext".to_string()));
            sweep_waiting_next(ctx, q)
        }
        _ => Err(invalid()),
    }
}

fn sweep_queue_next(ctx: &mut Map<String, Value>, q: u64) -> Result<Value, String> {
    let list = ctx
        .get("queueList")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let index = ctx.get("queueIndex").and_then(Value::as_u64).unwrap_or(0) as usize;
    if index >= list.len() {
        ctx.insert("stage".to_string(), Value::String("openRuns".to_string()));
        return Ok(flow_call(q, "C", json!({"t": "h", "m": "orn", "l": []})));
    }
    let id = list[index].clone();
    ctx.insert("curId".to_string(), id.clone());
    ctx.insert("stage".to_string(), Value::String("queueStep".to_string()));
    Ok(flow_call(q, "C", json!({"t": "r", "m": "step", "l": [id]})))
}

fn sweep_open_run_next(ctx: &mut Map<String, Value>, q: u64) -> Result<Value, String> {
    let list = ctx
        .get("runList")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let index = ctx.get("runIndex").and_then(Value::as_u64).unwrap_or(0) as usize;
    if index >= list.len() {
        ctx.insert("stage".to_string(), Value::String("unreadable".to_string()));
        return Ok(flow_call(q, "C", json!({"t": "h", "m": "ur", "l": []})));
    }
    let run = list[index].clone();
    if let Some(id) = run.get("id").cloned() {
        let mut run_ids = ctx
            .get("runIds")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if !run_ids.iter().any(|entry| entry == &id) {
            run_ids.push(id.clone());
            ctx.insert("runIds".to_string(), Value::Array(run_ids));
        }
    }
    if run.get("status").and_then(Value::as_str) == Some("stopping") {
        let run_id = run.get("id").cloned().unwrap_or(Value::Null);
        ctx.insert("stage".to_string(), Value::String("stoppingSteps".to_string()));
        return Ok(flow_call(q, "C", json!({"t": "r", "m": "steps", "l": [run_id]})));
    }
    ctx.insert("runIndex".to_string(), json!(index + 1));
    sweep_open_run_next(ctx, q)
}

fn sweep_stop_next(ctx: &mut Map<String, Value>, q: u64) -> Result<Value, String> {
    let list = ctx
        .get("stopStepList")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let index = ctx.get("stopStepIndex").and_then(Value::as_u64).unwrap_or(0) as usize;
    if index >= list.len() {
        let run_index = ctx.get("runIndex").and_then(Value::as_u64).unwrap_or(0) + 1;
        ctx.insert("runIndex".to_string(), json!(run_index));
        ctx.insert("stage".to_string(), Value::String("openRunNext".to_string()));
        return sweep_open_run_next(ctx, q);
    }
    let step = list[index].clone();
    if is_open_step_value(&step) {
        ctx.insert("stage".to_string(), Value::String("stopStepDone".to_string()));
        return Ok(flow_call(q, "E", json!({"t": "h", "m": "sto", "l": [step]})));
    }
    ctx.insert("stopStepIndex".to_string(), json!(index + 1));
    sweep_stop_next(ctx, q)
}

fn sweep_waiting_next(ctx: &mut Map<String, Value>, q: u64) -> Result<Value, String> {
    let list = ctx
        .get("waitingList")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let index = ctx.get("waitingIndex").and_then(Value::as_u64).unwrap_or(0) as usize;
    if index >= list.len() {
        return Ok(flow_end(Value::Null));
    }
    ctx.insert("stage".to_string(), Value::String("waitingDone".to_string()));
    Ok(flow_call(q, "E", json!({"t": "h", "m": "sw", "l": [list[index]]})))
}


fn retry_flow_start(state: &mut FlowState, input: &Map<String, Value>) -> Result<Value, String> {
    let mut ctx: Map<String, Value> = input.clone();
    ctx.insert("_kind".to_string(), Value::String("retry".to_string()));
    ctx.insert("stage".to_string(), Value::String("step".to_string()));
    let step_id = input
        .get("input")
        .and_then(|value| value.get("stepId"))
        .cloned()
        .unwrap_or(Value::Null);
    let q = new_flow_session(state, ctx);
    Ok(flow_call(q, "C", json!({"t": "r", "m": "step", "l": [step_id]})))
}

fn retry_call_start_step(
    ctx: &mut Map<String, Value>,
    q: u64,
    detail: Value,
    failed: Value,
    run: Value,
    node: Value,
) -> Result<Value, String> {
    let current = detail.get("graph").cloned().unwrap_or(Value::Null);
    let graph = run
        .get("graph")
        .filter(|value| value.is_object())
        .cloned()
        .unwrap_or(current);
    let request_id = ctx
        .get("input")
        .and_then(|input| input.get("requestId"))
        .cloned()
        .unwrap_or(Value::Null);
    let workflow_id = failed.get("workflowId").cloned().unwrap_or(Value::Null);
    ctx.insert("stage".to_string(), Value::String("started".to_string()));
    Ok(flow_call(
        q,
        "E",
        json!({"t": "h", "m": "ss", "l": [workflow_id, request_id, node, graph, run, failed]}),
    ))
}

fn retry_flow_step(ctx: &mut Map<String, Value>, q: u64, result: Value) -> Result<Value, String> {
    let stage = ctx
        .get("stage")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match stage.as_str() {
        "step" => {
            if !result.is_object() {
                return Ok(flow_call(q, "X", json!({"c": "missing", "x": "error.workflow.stepMissing"})));
            }
            let status = result.get("status").and_then(Value::as_str).unwrap_or("");
            if status != "failed" && status != "stopped" {
                return Ok(flow_call(q, "X", json!({"c": "refused", "x": "error.workflow.notRetryable"})));
            }
            ctx.insert("failed".to_string(), result.clone());
            let run_id = result
                .get("runId")
                .and_then(Value::as_str)
                .filter(|value| !value.is_empty())
                .map(str::to_string);
            if let Some(run_id) = run_id {
                ctx.insert("stage".to_string(), Value::String("run".to_string()));
                Ok(flow_call(q, "C", json!({"t": "r", "m": "run", "l": [run_id]})))
            } else {
                ctx.insert("run".to_string(), Value::Null);
                let workflow_id = result.get("workflowId").cloned().unwrap_or(Value::Null);
                ctx.insert("stage".to_string(), Value::String("detail".to_string()));
                Ok(flow_call(q, "A", json!({"t": "h", "m": "do", "l": [workflow_id]})))
            }
        }
        "run" => {
            let run = if result.is_object() { result.clone() } else { Value::Null };
            ctx.insert("run".to_string(), run.clone());
            let failed = ctx.get("failed").cloned().unwrap_or(Value::Null);
            let workflow_id = failed.get("workflowId").cloned().unwrap_or(Value::Null);
            ctx.insert("stage".to_string(), Value::String("detail".to_string()));
            Ok(flow_call(q, "A", json!({"t": "h", "m": "do", "l": [workflow_id]})))
        }
        "detail" => {
            ctx.insert("detail".to_string(), result.clone());
            let failed = ctx.get("failed").cloned().unwrap_or(Value::Null);
            let run = ctx.get("run").cloned().unwrap_or(Value::Null);
            let current = result.get("graph").cloned().unwrap_or(Value::Null);
            let node_id = failed.get("nodeId").cloned().unwrap_or(Value::Null);
            let failed_kind = failed.get("kind").cloned().unwrap_or(Value::Null);
            let ran_node = run
                .get("graph")
                .and_then(|graph| graph.get("nodes"))
                .and_then(Value::as_array)
                .and_then(|nodes| nodes.iter().find(|node| node.get("id") == Some(&node_id)).cloned())
                .unwrap_or(Value::Null);
            let current_node = current
                .get("nodes")
                .and_then(Value::as_array)
                .and_then(|nodes| {
                    nodes
                        .iter()
                        .find(|node| node.get("id") == Some(&node_id) && node.get("kind") == Some(&failed_kind))
                        .cloned()
                })
                .unwrap_or(Value::Null);
            ctx.insert("ranNode".to_string(), ran_node.clone());
            ctx.insert("currentNode".to_string(), current_node.clone());
            let run_open = matches!(
                run.get("status").and_then(Value::as_str),
                Some("running" | "approval" | "stopping")
            );
            ctx.insert("runOpen".to_string(), Value::Bool(run_open));
            let alike_needed = !run.is_null() && !current_node.is_null() && !run_open;
            if alike_needed {
                let left = run.get("graph").cloned().unwrap_or(Value::Null);
                ctx.insert("stage".to_string(), Value::String("alike".to_string()));
                Ok(flow_call(q, "E", json!({"t": "w", "m": "walk", "l": ["walksAlike", {"left": left, "right": current, "fromNodeId": node_id, "answerField": "answer"}]})))
            } else {
                retry_decide(ctx, q, true)
            }
        }
        "alike" => retry_decide(ctx, q, result.as_bool() == Some(true)),
        "withSpec" => {
            ctx.insert("node".to_string(), result.clone());
            retry_open(ctx, q)
        }
        "reopen" => {
            let run = ctx.get("run").cloned().unwrap_or(Value::Null);
            if result.as_bool() == Some(true) {
                let workflow_id = run.get("workflowId").cloned().unwrap_or(Value::Null);
                ctx.insert("stage".to_string(), Value::String("afterReopen".to_string()));
                return Ok(flow_call(q, "H", json!({"w": workflow_id})));
            }
            retry_call_start_step(
                ctx,
                q,
                ctx.get("detail").cloned().unwrap_or(Value::Null),
                ctx.get("failed").cloned().unwrap_or(Value::Null),
                run,
                ctx.get("node").cloned().unwrap_or(Value::Null),
            )
        }
        "afterReopen" => {
            let run = ctx.get("run").cloned().unwrap_or(Value::Null);
            retry_call_start_step(
                ctx,
                q,
                ctx.get("detail").cloned().unwrap_or(Value::Null),
                ctx.get("failed").cloned().unwrap_or(Value::Null),
                run,
                ctx.get("node").cloned().unwrap_or(Value::Null),
            )
        }
        "started" => Ok(flow_end(result)),
        _ => Err(invalid()),
    }
}

fn retry_decide(ctx: &mut Map<String, Value>, q: u64, alike: bool) -> Result<Value, String> {
    let failed = ctx.get("failed").cloned().unwrap_or(Value::Null);
    let run = ctx.get("run").cloned().unwrap_or(Value::Null);
    let current_node = ctx.get("currentNode").cloned().unwrap_or(Value::Null);
    let ran_node = ctx.get("ranNode").cloned().unwrap_or(Value::Null);
    let mut input = Map::new();
    input.insert("failedPresent".to_string(), Value::Bool(true));
    input.insert(
        "failedStatus".to_string(),
        failed.get("status").cloned().unwrap_or(Value::Null),
    );
    input.insert("runPresent".to_string(), Value::Bool(!run.is_null()));
    input.insert("runOpen".to_string(), Value::Bool(flag(ctx, "runOpen")));
    input.insert(
        "currentNodePresent".to_string(),
        Value::Bool(!current_node.is_null()),
    );
    input.insert(
        "ranNodePresent".to_string(),
        Value::Bool(!ran_node.is_null()),
    );
    input.insert("alike".to_string(), Value::Bool(alike));
    let plan = retry_step_plan(&input)?;
    let kind = plan.get("kind").and_then(Value::as_str).unwrap_or("");
    if kind == "refuse" {
        let code = plan
            .get("code")
            .and_then(Value::as_str)
            .unwrap_or("missing");
        let key = plan
            .get("errorKey")
            .and_then(Value::as_str)
            .unwrap_or("error.workflow.nodeMissing");
        return Ok(flow_call(q, "X", json!({"c": code, "x": key})));
    }
    if kind == "newRun" && !current_node.is_null() && !run.is_null() {
        ctx.insert("stage".to_string(), Value::String("started".to_string()));
        let detail = ctx.get("detail").cloned().unwrap_or(Value::Null);
        let request_id = ctx
            .get("input")
            .and_then(|input| input.get("requestId"))
            .cloned()
            .unwrap_or(Value::Null);
        return Ok(flow_call(q, "E", json!({"t": "h", "m": "rin", "l": [detail, current_node, run, request_id]})));
    }
    let use_current = plan.get("useCurrentNode").and_then(Value::as_bool) == Some(true);
    if use_current && !current_node.is_null() {
        ctx.insert("stage".to_string(), Value::String("withSpec".to_string()));
        let ran_arg = if ran_node.is_null() { Value::String("#u".to_string()) } else { ran_node };
        return Ok(flow_call(q, "C", json!({"t": "q", "m": "withRunAnswerSpec", "l": [current_node, ran_arg]})));
    }
    if ran_node.is_null() {
        return Ok(flow_call(q, "X", json!({"c": "missing", "x": "error.workflow.nodeMissing"})));
    }
    ctx.insert("node".to_string(), ran_node);
    retry_open(ctx, q)
}

fn retry_open(ctx: &mut Map<String, Value>, q: u64) -> Result<Value, String> {
    let run = ctx.get("run").cloned().unwrap_or(Value::Null);
    if !run.is_null() {
        let run_id = run.get("id").cloned().unwrap_or(Value::Null);
        ctx.insert("stage".to_string(), Value::String("reopen".to_string()));
        return Ok(flow_call(q, "C", json!({"t": "r", "m": "reopenRun", "l": [run_id, "#n"]})));
    }
    retry_call_start_step(
        ctx,
        q,
        ctx.get("detail").cloned().unwrap_or(Value::Null),
        ctx.get("failed").cloned().unwrap_or(Value::Null),
        run,
        ctx.get("node").cloned().unwrap_or(Value::Null),
    )
}


fn start_run_flow_start(state: &mut FlowState, input: &Map<String, Value>) -> Result<Value, String> {
    let mut ctx: Map<String, Value> = input.clone();
    ctx.insert("_kind".to_string(), Value::String("startRun".to_string()));
    ctx.insert("stage".to_string(), Value::String("detail".to_string()));
    ctx.insert("problems".to_string(), Value::Array(Vec::new()));
    let workflow_id = input
        .get("input")
        .and_then(|value| value.get("workflowId"))
        .cloned()
        .unwrap_or(Value::Null);
    let q = new_flow_session(state, ctx);
    Ok(flow_call(q, "A", json!({"t": "h", "m": "do", "l": [workflow_id]})))
}

fn start_run_proceed(ctx: &mut Map<String, Value>, q: u64) -> Result<Value, String> {
    let detail = ctx.get("detail").cloned().unwrap_or(Value::Null);
    let from = ctx.get("from").cloned().unwrap_or(Value::Null);
    if !ctx.contains_key("origin") {
        let plan = ctx.get("plan").cloned().unwrap_or(Value::Null);
        let request_id = ctx
            .get("input")
            .and_then(|input| input.get("requestId"))
            .cloned()
            .unwrap_or(Value::Null);
        let request_text = request_id.as_str().unwrap_or("");
        let key = plan
            .get("idempotencyKey")
            .and_then(Value::as_str)
            .map(str::to_string)
            .unwrap_or_else(|| format!("manual:{request_text}"));
        let payload = plan.get("payload").cloned().unwrap_or(Value::Null);
        let origin = json!({
            "source": "manual",
            "scheduledFor": null,
            "idempotencyKey": key,
            "payload": payload,
        });
        ctx.insert("origin".to_string(), origin);
    }
    let origin = ctx.get("origin").cloned().unwrap_or(Value::Null);
    ctx.insert("stage".to_string(), Value::String("begun".to_string()));
    let from_arg = if from.is_null() { Value::Null } else { from };
    Ok(flow_call(q, "E", json!({"t": "h", "m": "bg", "l": [detail, from_arg, origin]})))
}

fn start_run_flow_step(ctx: &mut Map<String, Value>, q: u64, result: Value) -> Result<Value, String> {
    let stage = ctx
        .get("stage")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match stage.as_str() {
        "detail" => {
            ctx.insert("detail".to_string(), result.clone());
            let input = ctx.get("input").cloned().unwrap_or(Value::Null);
            let workflow_id = input.get("workflowId").cloned().unwrap_or(Value::Null);
            let from_node = input.get("fromNodeId").cloned().unwrap_or(Value::Null);
            let from_provided = is_truthy(&from_node);
            let nodes: Vec<Value> = result
                .get("graph")
                .and_then(|graph| graph.get("nodes"))
                .and_then(Value::as_array)
                .map(|nodes| {
                    nodes
                        .iter()
                        .map(|node| {
                            json!({
                                "id": node.get("id").cloned().unwrap_or(Value::Null),
                                "kind": node.get("kind").cloned().unwrap_or(Value::Null),
                            })
                        })
                        .collect()
                })
                .unwrap_or_default();
            let mut plan_input = Map::new();
            plan_input.insert("fromProvided".to_string(), Value::Bool(from_provided));
            plan_input.insert("fromId".to_string(), from_node);
            plan_input.insert("nodes".to_string(), Value::Array(nodes));
            plan_input.insert(
                "requestId".to_string(),
                input.get("requestId").cloned().unwrap_or(Value::Null),
            );
            plan_input.insert(
                "runInput".to_string(),
                ctx.get("runInput").cloned().unwrap_or(Value::Null),
            );
            let plan = start_run_plan(&plan_input)?;
            if plan.get("kind").and_then(Value::as_str) == Some("missingNode") {
                return Ok(flow_call(q, "X", json!({"c": "missing", "x": "error.workflow.nodeMissing"})));
            }
            ctx.insert("plan".to_string(), plan.clone());
            ctx.insert("workflowId".to_string(), workflow_id);
            let from_id = plan.get("fromId").cloned().unwrap_or(Value::Null);
            let from = if is_truthy(&from_id) {
                result
                    .get("graph")
                    .and_then(|graph| graph.get("nodes"))
                    .and_then(Value::as_array)
                    .and_then(|nodes| nodes.iter().find(|node| node.get("id") == Some(&from_id)).cloned())
                    .unwrap_or(Value::Null)
            } else {
                Value::Null
            };
            ctx.insert("from".to_string(), from);
            let trigger_ids = plan
                .get("triggerIds")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let mut triggers: Vec<Value> = Vec::new();
            for id in trigger_ids {
                if let Some(node) = result
                    .get("graph")
                    .and_then(|graph| graph.get("nodes"))
                    .and_then(Value::as_array)
                    .and_then(|nodes| nodes.iter().find(|node| node.get("id") == Some(&id)).cloned())
                {
                    triggers.push(node);
                }
            }
            ctx.insert("triggers".to_string(), Value::Array(triggers.clone()));
            let given = plan.get("given").cloned().unwrap_or(Value::Null);
            if given.is_null() {
                return start_run_proceed(ctx, q);
            }
            let first_trigger = triggers.iter().enumerate().find_map(|(index, node)| {
                (node.get("kind").and_then(Value::as_str) == Some("trigger"))
                    .then(|| (index, node.clone()))
            });
            let Some((first_index, first_node)) = first_trigger else {
                return start_run_proceed(ctx, q);
            };
            ctx.insert("given".to_string(), given.clone());
            ctx.insert("triggerIndex".to_string(), json!(first_index));
            ctx.insert("stage".to_string(), Value::String("problems".to_string()));
            Ok(flow_call(q, "C", json!({"t": "q", "m": "runInputProblems", "l": [first_node, given]})))
        }
        "problems" => {
            let triggers = ctx
                .get("triggers")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            let trigger_index = ctx.get("triggerIndex").and_then(Value::as_u64).unwrap_or(0) as usize;
            let mut problems = ctx
                .get("problems")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if let Some(items) = result.as_array() {
                problems.extend(items.iter().cloned());
            }
            ctx.insert("problems".to_string(), Value::Array(problems));
            let next_trigger = triggers.iter().enumerate().skip(trigger_index + 1).find_map(|(index, node)| {
                (node.get("kind").and_then(Value::as_str) == Some("trigger"))
                    .then(|| (index, node.clone()))
            });
            if let Some((next_index, next_node)) = next_trigger {
                ctx.insert("triggerIndex".to_string(), json!(next_index));
                let given = ctx.get("given").cloned().unwrap_or(Value::Null);
                ctx.insert("stage".to_string(), Value::String("problems".to_string()));
                return Ok(flow_call(q, "C", json!({"t": "q", "m": "runInputProblems", "l": [next_node, given]})));
            }
            let problems = ctx
                .get("problems")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if !problems.is_empty() {
                let names = problem_names(&problems);
                return Ok(flow_call(
                    q,
                    "X",
                    json!({"c": "refused", "x": "error.workflow.runInputInvalid", "f": {"fields": names}}),
                ));
            }
            start_run_proceed(ctx, q)
        }
        "begun" => {
            let run = result.get("run").cloned().unwrap_or(Value::Null);
            ctx.insert("stage".to_string(), Value::String("runDetail".to_string()));
            Ok(flow_call(q, "C", json!({"t": "h", "m": "rd", "l": [run]})))
        }
        "runDetail" => Ok(flow_end(result)),
        _ => Err(invalid()),
    }
}


fn start_waiting_flow_start(state: &mut FlowState, input: &Map<String, Value>) -> Result<Value, String> {
    let mut ctx: Map<String, Value> = input.clone();
    ctx.insert("_kind".to_string(), Value::String("startWaiting".to_string()));
    ctx.insert("stage".to_string(), Value::String("detail".to_string()));
    let workflow_id = input.get("workflowId").cloned().unwrap_or(Value::Null);
    let q = new_flow_session(state, ctx);
    Ok(flow_call(q, "C", json!({"t": "s", "m": "detail", "l": [workflow_id]})))
}

fn start_waiting_next(ctx: &mut Map<String, Value>, q: u64) -> Result<Value, String> {
    let list = ctx
        .get("waitingList")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let index = ctx.get("waitingIndex").and_then(Value::as_u64).unwrap_or(0) as usize;
    if index >= list.len() {
        return Ok(flow_end(Value::Null));
    }
    let delivery = list[index].clone();
    ctx.insert("delivery".to_string(), delivery.clone());
    let item = delivery.get("item").cloned().unwrap_or(Value::Null);
    let workflow_id = ctx.get("workflowId").cloned().unwrap_or(Value::Null);
    ctx.insert("stage".to_string(), Value::String("runOpen".to_string()));
    Ok(flow_call(q, "C", json!({"t": "g", "m": "runOpen", "l": [workflow_id, item]})))
}

fn start_waiting_policy(ctx: &mut Map<String, Value>, q: u64, chain: bool) -> Result<Value, String> {
    let detail = ctx.get("detail").cloned().unwrap_or(Value::Null);
    let delivery = ctx.get("delivery").cloned().unwrap_or(Value::Null);
    let paused = detail
        .get("summary")
        .is_some_and(|summary| summary.as_object().is_some_and(|summary| flag(summary, "paused")));
    let mut input = Map::new();
    input.insert("runOpen".to_string(), Value::Bool(flag(ctx, "runOpen")));
    input.insert("detailPresent".to_string(), Value::Bool(detail.is_object()));
    input.insert(
        "triggerFound".to_string(),
        Value::Bool(!ctx.get("trigger").is_some_and(Value::is_null)),
    );
    input.insert("paused".to_string(), Value::Bool(paused));
    input.insert(
        "causedByBot".to_string(),
        Value::Bool(is_truthy(delivery.get("causedByBot").unwrap_or(&Value::Null))),
    );
    input.insert("chainTooLong".to_string(), Value::Bool(chain));
    let action = github_start_waiting_policy(&input)?;
    let action = action.as_str().unwrap_or("refused");
    if action == "continue" {
        let index = ctx.get("waitingIndex").and_then(Value::as_u64).unwrap_or(0) + 1;
        ctx.insert("waitingIndex".to_string(), json!(index));
        ctx.insert("stage".to_string(), Value::String("next".to_string()));
        return start_waiting_next(ctx, q);
    }
    if action == "refused" || action == "chain" {
        let reason = if action == "chain" { "chain" } else { "refused" };
        ctx.insert("stage".to_string(), Value::String("endWaitingChanged".to_string()));
        return Ok(flow_call(
            q,
            "C",
            json!({"t": "g", "m": "endWaiting", "l": [delivery, {"reason": reason}]}),
        ));
    }
    let detail_value = ctx.get("detail").cloned().unwrap_or(Value::Null);
    let trigger = ctx.get("trigger").cloned().unwrap_or(Value::Null);
    if detail_value.is_object() && !trigger.is_null() {
        ctx.insert("stage".to_string(), Value::String("beginDone".to_string()));
        return Ok(flow_call(
            q,
            "E",
            json!({"t": "h", "m": "bw", "l": [detail_value, trigger, delivery]}),
        ));
    }
    ctx.insert("stage".to_string(), Value::String("endWaitingChanged".to_string()));
    Ok(flow_call(
        q,
        "C",
        json!({"t": "g", "m": "endWaiting", "l": [delivery, {"reason": "refused"}]}),
    ))
}

fn start_waiting_flow_step(ctx: &mut Map<String, Value>, q: u64, result: Value) -> Result<Value, String> {
    let stage = ctx
        .get("stage")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match stage.as_str() {
        "detail" => {
            ctx.insert("detail".to_string(), result.clone());
            let workflow_id = ctx.get("workflowId").cloned().unwrap_or(Value::Null);
            ctx.insert("stage".to_string(), Value::String("waiting".to_string()));
            Ok(flow_call(q, "C", json!({"t": "g", "m": "waiting", "l": [workflow_id]})))
        }
        "waiting" => {
            let list = result.as_array().cloned().unwrap_or_default();
            ctx.insert("waitingList".to_string(), Value::Array(list));
            ctx.insert("waitingIndex".to_string(), json!(0));
            ctx.insert("stage".to_string(), Value::String("next".to_string()));
            start_waiting_next(ctx, q)
        }
        "next" => start_waiting_next(ctx, q),
        "runOpen" => {
            ctx.insert("runOpen".to_string(), Value::Bool(result.as_bool() == Some(true)));
            let detail = ctx.get("detail").cloned().unwrap_or(Value::Null);
            let delivery = ctx.get("delivery").cloned().unwrap_or(Value::Null);
            let node_id = delivery.get("nodeId").cloned().unwrap_or(Value::Null);
            let candidates: Vec<Value> = if detail.is_object() {
                detail
                    .get("graph")
                    .and_then(|graph| graph.get("nodes"))
                    .and_then(Value::as_array)
                    .map(|nodes| {
                        nodes
                            .iter()
                            .filter(|node| node.get("id") == Some(&node_id))
                            .cloned()
                            .collect()
                    })
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            ctx.insert("nodeCandidates".to_string(), Value::Array(candidates));
            ctx.insert("nodeIndex".to_string(), json!(0));
            ctx.insert("trigger".to_string(), Value::Null);
            ctx.insert("stage".to_string(), Value::String("triggerRepos".to_string()));
            let candidate = ctx
                .get("nodeCandidates")
                .and_then(Value::as_array)
                .and_then(|items| items.first().cloned())
                .unwrap_or(Value::Null);
            if candidate.is_null() {
                ctx.insert("trigger".to_string(), Value::Null);
                return start_waiting_policy(ctx, q, false);
            }
            Ok(flow_call(q, "C", json!({"t": "a", "m": "githubTriggerRepositoriesNative", "l": [candidate]})))
        }
        "triggerRepos" => {
            let delivery = ctx.get("delivery").cloned().unwrap_or(Value::Null);
            let repository = delivery
                .get("item")
                .and_then(|item| item.get("repository"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_lowercase();
            let matches = result.as_array().is_some_and(|repos| {
                repos
                    .iter()
                    .any(|repo| repo.as_str().is_some_and(|value| value.to_lowercase() == repository))
            });
            if matches {
                let candidate = ctx
                    .get("nodeCandidates")
                    .and_then(Value::as_array)
                    .and_then(|items| {
                        let index = ctx.get("nodeIndex").and_then(Value::as_u64).unwrap_or(0) as usize;
                        items.get(index).cloned()
                    })
                    .unwrap_or(Value::Null);
                ctx.insert("trigger".to_string(), candidate);
                let run_open = flag(ctx, "runOpen");
                let paused = ctx
                    .get("detail")
                    .and_then(|detail| detail.get("summary"))
                    .is_some_and(|summary| summary.as_object().is_some_and(|summary| flag(summary, "paused")));
                let caused_by_bot = is_truthy(delivery.get("causedByBot").unwrap_or(&Value::Null));
                let detail_present = ctx.get("detail").is_some_and(Value::is_object);
                if !run_open && detail_present && !paused && caused_by_bot {
                    let item = delivery.get("item").cloned().unwrap_or(Value::Null);
                    ctx.insert("stage".to_string(), Value::String("chain".to_string()));
                    return Ok(flow_call(q, "ct", json!({"d": item})));
                }
                return start_waiting_policy(ctx, q, false);
            }
            let next = ctx.get("nodeIndex").and_then(Value::as_u64).unwrap_or(0) + 1;
            let candidates = ctx
                .get("nodeCandidates")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if (next as usize) >= candidates.len() {
                ctx.insert("trigger".to_string(), Value::Null);
                return start_waiting_policy(ctx, q, false);
            }
            ctx.insert("nodeIndex".to_string(), json!(next));
            ctx.insert("stage".to_string(), Value::String("triggerRepos".to_string()));
            Ok(flow_call(q, "C", json!({"t": "a", "m": "githubTriggerRepositoriesNative", "l": [candidates[next as usize].clone()]})))
        }
        "chain" => {
            let chain = result.as_bool() == Some(true);
            start_waiting_policy(ctx, q, chain)
        }
        "beginDone" => {
            if result.as_bool() != Some(true) {
                let delivery = ctx.get("delivery").cloned().unwrap_or(Value::Null);
                ctx.insert("stage".to_string(), Value::String("endWaitingChanged".to_string()));
                return Ok(flow_call(
                    q,
                    "C",
                    json!({"t": "g", "m": "endWaiting", "l": [delivery, {"reason": "refused"}]}),
                ));
            }
            let workflow_id = ctx.get("workflowId").cloned().unwrap_or(Value::Null);
            ctx.insert("stage".to_string(), Value::String("afterChanged".to_string()));
            Ok(flow_call(q, "H", json!({"w": workflow_id})))
        }
        "endWaitingChanged" => {
            let workflow_id = ctx.get("workflowId").cloned().unwrap_or(Value::Null);
            ctx.insert("stage".to_string(), Value::String("afterChanged".to_string()));
            Ok(flow_call(q, "H", json!({"w": workflow_id})))
        }
        "afterChanged" => {
            let index = ctx.get("waitingIndex").and_then(Value::as_u64).unwrap_or(0) + 1;
            ctx.insert("waitingIndex".to_string(), json!(index));
            ctx.insert("stage".to_string(), Value::String("next".to_string()));
            start_waiting_next(ctx, q)
        }
        _ => Err(invalid()),
    }
}


fn start_scheduled_flow_start(state: &mut FlowState, input: &Map<String, Value>) -> Result<Value, String> {
    let mut ctx: Map<String, Value> = input.clone();
    ctx.insert("_kind".to_string(), Value::String("startScheduled".to_string()));
    ctx.insert("stage".to_string(), Value::String("detail".to_string()));
    let workflow_id = input.get("workflowId").cloned().unwrap_or(Value::Null);
    let q = new_flow_session(state, ctx);
    Ok(flow_call(q, "A", json!({"t": "s", "m": "detail", "l": [workflow_id]})))
}

fn start_scheduled_flow_step(ctx: &mut Map<String, Value>, q: u64, result: Value) -> Result<Value, String> {
    let stage = ctx
        .get("stage")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match stage.as_str() {
        "detail" => {
            let detail = result.clone();
            let node_id = ctx.get("nodeId").cloned().unwrap_or(Value::Null);
            let trigger = detail
                .get("graph")
                .and_then(|graph| graph.get("nodes"))
                .and_then(Value::as_array)
                .and_then(|nodes| nodes.iter().find(|node| node.get("id") == Some(&node_id)).cloned())
                .unwrap_or(Value::Null);
            let detail_present = detail.is_object();
            let trigger_present = !trigger.is_null();
            let trigger_kind = trigger.get("kind").and_then(Value::as_str);
            let trigger_field = trigger
                .get("fields")
                .and_then(|fields| fields.get("trigger"))
                .and_then(Value::as_str);
            let paused = detail
                .get("summary")
                .is_some_and(|summary| summary.as_object().is_some_and(|summary| flag(summary, "paused")));
            let occurrence_present = flag(ctx, "occurrencePresent");
            let due_at = ctx.get("dueAt").cloned().unwrap_or(Value::Null);
            let trigger_matches = if occurrence_present {
                detail
                    .get("triggers")
                    .and_then(Value::as_array)
                    .is_some_and(|triggers| {
                        triggers.iter().any(|entry| {
                            entry.get("nodeId") == Some(&node_id) && entry.get("nextDueAt") == Some(&due_at)
                        })
                    })
            } else {
                true
            };
            let mut input = Map::new();
            input.insert("detailPresent".to_string(), Value::Bool(detail_present));
            input.insert("triggerPresent".to_string(), Value::Bool(trigger_present));
            input.insert(
                "triggerKind".to_string(),
                trigger_kind.map_or(Value::Null, |value| Value::String(value.to_string())),
            );
            input.insert(
                "triggerField".to_string(),
                trigger_field.map_or(Value::Null, |value| Value::String(value.to_string())),
            );
            input.insert("paused".to_string(), Value::Bool(paused));
            input.insert("occurrencePresent".to_string(), Value::Bool(occurrence_present));
            input.insert("triggerMatches".to_string(), Value::Bool(trigger_matches));
            input.insert("openRun".to_string(), Value::Bool(false));
            input.insert("nodeId".to_string(), node_id);
            input.insert(
                "scheduledFor".to_string(),
                ctx.get("scheduledFor").cloned().unwrap_or(Value::Null),
            );
            let base = start_scheduled_precheck(&input)?;
            if base.get("kind").and_then(Value::as_str) != Some("proceed") || !detail_present || !trigger_present {
                return Ok(flow_end(Value::Null));
            }
            ctx.insert("detail".to_string(), detail);
            ctx.insert("trigger".to_string(), trigger);
            ctx.insert("base".to_string(), base);
            let workflow_id = ctx.get("workflowId").cloned().unwrap_or(Value::Null);
            ctx.insert("stage".to_string(), Value::String("openRun".to_string()));
            Ok(flow_call(q, "A", json!({"t": "h", "m": "ho", "l": [workflow_id]})))
        }
        "openRun" => {
            if result.as_bool() == Some(true) {
                return Ok(flow_end(Value::Null));
            }
            let node_id = ctx.get("nodeId").and_then(Value::as_str).unwrap_or("").to_string();
            let scheduled_for = ctx.get("scheduledFor").and_then(Value::as_str).unwrap_or("").to_string();
            let base = ctx.get("base").cloned().unwrap_or(Value::Null);
            let key = base
                .get("idempotencyKey")
                .and_then(Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| format!("workflow:{node_id}:{scheduled_for}"));
            let origin = json!({
                "source": "schedule",
                "scheduledFor": scheduled_for,
                "idempotencyKey": key,
                "payload": null,
            });
            let detail = ctx.get("detail").cloned().unwrap_or(Value::Null);
            let trigger = ctx.get("trigger").cloned().unwrap_or(Value::Null);
            ctx.insert("stage".to_string(), Value::String("begun".to_string()));
            Ok(flow_call(q, "bs", json!({"d": {"detail": detail, "trigger": trigger, "origin": origin}})))
        }
        "begun" => Ok(flow_end(Value::Null)),
        _ => Err(invalid()),
    }
}

fn decide_flow_start(state: &mut FlowState, input: &Map<String, Value>) -> Result<Value, String> {
    let mut ctx: Map<String, Value> = input.clone();
    ctx.insert("_kind".to_string(), Value::String("decide".to_string()));
    ctx.insert("stage".to_string(), Value::String("step".to_string()));
    let step_id = input
        .get("input")
        .and_then(|value| value.get("stepId"))
        .cloned()
        .unwrap_or(Value::Null);
    let q = new_flow_session(state, ctx);
    Ok(flow_call(q, "C", json!({"t": "r", "m": "step", "l": [step_id]})))
}

fn decide_flow_step(ctx: &mut Map<String, Value>, q: u64, result: Value) -> Result<Value, String> {
    let stage = ctx
        .get("stage")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let step = ctx.get("step").cloned().unwrap_or(Value::Null);
    match stage.as_str() {
        "step" => {
            if !result.is_object() {
                return Ok(flow_call(q, "X", json!({"c": "missing", "x": "error.workflow.stepMissing"})));
            }
            if result.get("status").and_then(Value::as_str) != Some("approval") {
                return Ok(flow_call(q, "X", json!({"c": "refused", "x": "error.workflow.noDecision"})));
            }
            ctx.insert("step".to_string(), result.clone());
            let approved = ctx
                .get("input")
                .and_then(|input| input.get("approved"))
                .and_then(Value::as_bool)
                == Some(true);
            let action = if approved {
                let output = result.get("input").and_then(Value::as_str).unwrap_or("").to_string();
                settle_fields(&result, "done", Some(&output), None, None, None, None)
            } else {
                settle_fields(&result, "stopped", None, None, None, None, None)
            };
            ctx.insert("stage".to_string(), Value::String("afterSettle".to_string()));
            Ok(flow_call(q, "S", action))
        }
        "afterSettle" => {
            let run_id = step.get("runId").cloned().unwrap_or(Value::Null);
            if !is_truthy(&run_id) {
                return Ok(flow_end(Value::Null));
            }
            ctx.insert("stage".to_string(), Value::String("run".to_string()));
            Ok(flow_call(q, "C", json!({"t": "r", "m": "run", "l": [run_id]})))
        }
        "run" => {
            if !result.is_object() {
                return Ok(flow_end(Value::Null));
            }
            let approved = ctx
                .get("input")
                .and_then(|input| input.get("approved"))
                .and_then(Value::as_bool)
                == Some(true);
            ctx.insert("stage".to_string(), Value::String("done".to_string()));
            if approved {
                let run_id = result.get("id").cloned().unwrap_or(Value::Null);
                Ok(flow_call(q, "E", json!({"t": "h", "m": "adv", "l": [run_id]})))
            } else {
                Ok(flow_call(q, "E", json!({"t": "h", "m": "srn", "l": [result]})))
            }
        }
        "done" => Ok(flow_end(Value::Null)),
        _ => Err(invalid()),
    }
}

fn webhook_flow_start(state: &mut FlowState, input: &Map<String, Value>) -> Result<Value, String> {
    let detail = input.get("detail").cloned().unwrap_or(Value::Null);
    let trigger = input.get("trigger").cloned().unwrap_or(Value::Null);
    let trigger_record = trigger.as_object();
    let detail_record = detail.as_object();
    let valid = detail_record.is_some()
        && trigger_record.is_some()
        && optional_text(trigger_record.unwrap(), "kind") == Some("trigger")
        && trigger_record
            .unwrap()
            .get("fields")
            .and_then(Value::as_object)
            .and_then(|fields| optional_text(fields, "trigger"))
            == Some("webhook");
    if !valid {
        return Ok(flow_end(json!({"kind": "gone"})));
    }
    let mut ctx: Map<String, Value> = input.clone();
    ctx.insert("_kind".to_string(), Value::String("webhook".to_string()));
    ctx.insert("stage".to_string(), Value::String("hasReceipt".to_string()));
    let receipt = ctx.get("receipt").cloned().unwrap_or(Value::Null);
    let q = new_flow_session(state, ctx);
    Ok(flow_call(q, "rh", json!({"d": receipt})))
}

fn webhook_flow_receipt(ctx: &Map<String, Value>, status: &str, reason: Option<&str>, run_id: Option<&str>) -> Value {
    let mut receipt = ctx
        .get("receipt")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    receipt.insert("status".to_string(), Value::String(status.to_string()));
    receipt.insert(
        "reason".to_string(),
        reason.map_or(Value::Null, |value| Value::String(value.to_string())),
    );
    receipt.insert(
        "runId".to_string(),
        run_id.map_or(Value::Null, |value| Value::String(value.to_string())),
    );
    Value::Object(receipt)
}

fn webhook_flow_step(ctx: &mut Map<String, Value>, q: u64, result: Value) -> Result<Value, String> {
    let stage = ctx
        .get("stage")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match stage.as_str() {
        "hasReceipt" => {
            if result.as_bool() == Some(true) {
                return Ok(flow_end(json!({"kind": "duplicate"})));
            }
            let paused = ctx
                .get("detail")
                .and_then(Value::as_object)
                .and_then(|detail| detail.get("summary"))
                .and_then(Value::as_object)
                .is_some_and(|summary| flag(summary, "paused"));
            if paused {
                ctx.insert("stage".to_string(), Value::String("afterReceipt".to_string()));
                ctx.insert(
                    "final".to_string(),
                    json!({"kind": "ignored", "reason": "refused"}),
                );
                let receipt = webhook_flow_receipt(ctx, "ignored", Some("refused"), None);
                return Ok(flow_call(q, "ra", json!({"d": receipt})));
            }
            ctx.insert("stage".to_string(), Value::String("afterAnswer".to_string()));
            let trigger = ctx.get("trigger").cloned().unwrap_or(Value::Null);
            let event = ctx.get("event").cloned().unwrap_or(Value::Null);
            let payload = json!({
                "trigger": trigger,
                "event": event,
                "nodeId": ctx.get("nodeId").cloned().unwrap_or(Value::Null),
                "workflowId": ctx.get("workflowId").cloned().unwrap_or(Value::Null),
            });
            Ok(flow_call(q, "wa", json!({"d": payload})))
        }
        "afterAnswer" => {
            if let Some(problems) = result.get("z").and_then(Value::as_array) {
                let names = problem_names(problems);
                ctx.insert("stage".to_string(), Value::String("afterLog".to_string()));
                ctx.insert("final".to_string(), json!({"kind": "bad-answer"}));
                return Ok(flow_call(
                    q,
                    "W",
                    json!({
                        "m": "A workflow webhook request did not match the trigger's answer fields.",
                        "d": {
                            "workflowId": ctx.get("workflowId").cloned().unwrap_or(Value::Null),
                            "nodeId": ctx.get("nodeId").cloned().unwrap_or(Value::Null),
                            "fields": names,
                        },
                    }),
                ));
            }
            let Some(payload) = result.get("p").and_then(Value::as_str) else {
                ctx.insert("stage".to_string(), Value::String("afterLog".to_string()));
                ctx.insert("final".to_string(), json!({"kind": "bad-answer"}));
                return Ok(flow_call(q, "W", json!({
                    "m": "A workflow webhook request did not match the trigger's answer fields.",
                    "d": {
                        "workflowId": ctx.get("workflowId").cloned().unwrap_or(Value::Null),
                        "nodeId": ctx.get("nodeId").cloned().unwrap_or(Value::Null),
                        "fields": "",
                    },
                })));
            };
            let limit = input_count(ctx, "limit")?;
            if payload.encode_utf16().count() > limit {
                return Ok(flow_end(json!({"kind": "too-large"})));
            }
            ctx.insert("payload".to_string(), Value::String(payload.to_string()));
            ctx.insert("stage".to_string(), Value::String("afterOpen".to_string()));
            let workflow_id = ctx.get("workflowId").cloned().unwrap_or(Value::Null);
            Ok(flow_call(q, "or", json!({"s": workflow_id})))
        }
        "afterOpen" => {
            if result.as_bool() == Some(true) {
                ctx.insert("stage".to_string(), Value::String("afterReceipt".to_string()));
                ctx.insert(
                    "final".to_string(),
                    json!({"kind": "ignored", "reason": "busy"}),
                );
                let receipt = webhook_flow_receipt(ctx, "ignored", Some("busy"), None);
                return Ok(flow_call(q, "ra", json!({"d": receipt})));
            }
            let delivery_id = ctx
                .get("receipt")
                .and_then(Value::as_object)
                .and_then(|receipt| optional_text(receipt, "deliveryId"))
                .unwrap_or("");
            let node_id = ctx.get("nodeId").and_then(Value::as_str).unwrap_or("");
            let key = format!("webhook:{node_id}:{delivery_id}");
            ctx.insert("stage".to_string(), Value::String("afterBegin".to_string()));
            let detail = ctx.get("detail").cloned().unwrap_or(Value::Null);
            let trigger = ctx.get("trigger").cloned().unwrap_or(Value::Null);
            let receipt = ctx.get("receipt").cloned().unwrap_or(Value::Null);
            let payload = ctx.get("payload").cloned().unwrap_or(Value::Null);
            Ok(flow_call(
                q,
                "bw",
                json!({"d": {
                    "detail": detail,
                    "trigger": trigger,
                    "receipt": receipt,
                    "key": key,
                    "payload": payload,
                }}),
            ))
        }
        "afterBegin" => {
            if result.get("i").and_then(Value::as_bool) == Some(true) {
                return Ok(flow_end(json!({"kind": "ignored", "reason": "refused"})));
            }
            if result.get("c").and_then(Value::as_bool) == Some(true) {
                return Ok(flow_end(json!({
                    "kind": "started",
                    "run": result.get("r").cloned().unwrap_or(Value::Null),
                })));
            }
            Ok(flow_end(json!({"kind": "duplicate"})))
        }
        "afterLog" | "afterReceipt" => Ok(flow_end(
            ctx.get("final").cloned().unwrap_or(Value::Null),
        )),
        _ => Err(invalid()),
    }
}

fn input_count(input: &Map<String, Value>, key: &str) -> Result<usize, String> {
    input
        .get(key)
        .and_then(Value::as_u64)
        .map(|value| value as usize)
        .ok_or_else(invalid)
}

fn github_event_flow_start(state: &mut FlowState, input: &Map<String, Value>) -> Result<Value, String> {
    let mut ctx: Map<String, Value> = input.clone();
    ctx.insert("_kind".to_string(), Value::String("ghEvent".to_string()));
    ctx.insert("index".to_string(), json!(0));
    ctx.insert("stage".to_string(), Value::String("loop".to_string()));
    let q = new_flow_session(state, ctx);
    github_event_next(state, q, json!({"loop": true}))
}

fn github_event_next(state: &mut FlowState, q: u64, _result: Value) -> Result<Value, String> {
    let mut ctx = state
        .sessions
        .get(&q)
        .and_then(Value::as_object)
        .cloned()
        .ok_or_else(invalid)?;
    let triggers = ctx
        .get("triggers")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let index = ctx.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
    if index >= triggers.len() {
        state.drop_session(q);
        return Ok(flow_end(json!({"kind": "saved"})));
    }
    let trigger = triggers[index].clone();
    let workflow_id = trigger
        .get("workflowId")
        .cloned()
        .unwrap_or(Value::String(String::new()));
    let node = trigger.get("node").cloned().unwrap_or(Value::Null);
    let event = trigger.get("event").cloned().unwrap_or(Value::Null);
    let node_id = node
        .get("id")
        .cloned()
        .unwrap_or(Value::String(String::new()));
    let delivery_id = input_text_of(&ctx, "deliveryId");
    ctx.insert("currentWorkflowId".to_string(), workflow_id.clone());
    ctx.insert("currentNode".to_string(), node.clone());
    ctx.insert("currentEvent".to_string(), event.clone());
    ctx.insert("currentNodeId".to_string(), node_id.clone());
    ctx.insert("stage".to_string(), Value::String("hasDelivery".to_string()));
    let args = json!([workflow_id, node_id, delivery_id]);
    let action = flow_call(q, "A", json!({"t": "g", "m": "hasDelivery", "l": args}));
    state.sessions.insert(q, Value::Object(ctx));
    Ok(action)
}

fn input_text_of(ctx: &Map<String, Value>, key: &str) -> Value {
    ctx.get(key).cloned().unwrap_or(Value::String(String::new()))
}

fn github_event_flow_step(ctx: &mut Map<String, Value>, q: u64, result: Value) -> Result<Value, String> {
    let stage = ctx
        .get("stage")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let facts = ctx.get("facts").cloned().unwrap_or(Value::Null);
    if stage == "hasDelivery" {
        if result.as_bool() == Some(true) {
            return github_event_skip_current(ctx, q);
        }
        ctx.insert("stage".to_string(), Value::String("afterChanged".to_string()));
        let workflow_id = ctx.get("currentWorkflowId").cloned().unwrap_or(Value::Null);
        return Ok(flow_call(q, "H", json!({"w": workflow_id})));
    }
    if stage == "afterChanged" {
        let workflow_id = ctx.get("currentWorkflowId").cloned().unwrap_or(Value::Null);
        let node = ctx.get("currentNode").cloned().unwrap_or(Value::Null);
        ctx.insert("stage".to_string(), Value::String("afterFilter".to_string()));
        return Ok(flow_call(
            q,
            "C",
            json!({"t": "a", "m": "githubFilterRefusesNative", "l": [node, facts]}),
        ));
    }
    if stage == "afterFilter" {
        let filter_refuses = result.as_bool() == Some(true);
        ctx.insert("filterRefuses".to_string(), Value::Bool(filter_refuses));
        let caused_by_bot = facts
            .get("causedByBot")
            .is_some_and(is_truthy);
        ctx.insert("causedByBot".to_string(), Value::Bool(caused_by_bot));
        if !filter_refuses && caused_by_bot {
            let workflow_id = ctx.get("currentWorkflowId").cloned().unwrap_or(Value::Null);
            let item = facts.get("item").cloned().unwrap_or(Value::Null);
            let object_key = facts.get("objectKey").cloned().unwrap_or(Value::Null);
            let ms = ctx
                .get("receivedAtMs")
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
                - (60.0 * 60.0 * 1000.0);
            let date = format!("#d:{}", ms as i64);
            ctx.insert("stage".to_string(), Value::String("afterSelf".to_string()));
            return Ok(flow_call(
                q,
                "C",
                json!({"t": "g", "m": "selfCaused", "l": [workflow_id, item, object_key, date]}),
            ));
        }
        return github_event_after_self(ctx, q, false);
    }
    if stage == "afterSelf" {
        let self_caused = result.as_bool() == Some(true);
        ctx.insert("selfCaused".to_string(), Value::Bool(self_caused));
        return github_event_after_self(ctx, q, self_caused);
    }
    if stage == "afterChain" {
        let chain = result.as_bool() == Some(true);
        ctx.insert("chain".to_string(), Value::Bool(chain));
        let filter_refuses = flag(ctx, "filterRefuses");
        let self_caused = flag(ctx, "selfCaused");
        if !filter_refuses && !self_caused && !chain {
            let workflow_id = ctx.get("currentWorkflowId").cloned().unwrap_or(Value::Null);
            let item = facts.get("item").cloned().unwrap_or(Value::Null);
            ctx.insert("stage".to_string(), Value::String("afterBusy".to_string()));
            return Ok(flow_call(
                q,
                "C",
                json!({"t": "g", "m": "itemBusy", "l": [workflow_id, item]}),
            ));
        }
        return github_event_policy(ctx, q, false);
    }
    if stage == "afterBusy" {
        let item_busy = result.as_bool() == Some(true);
        ctx.insert("itemBusy".to_string(), Value::Bool(item_busy));
        return github_event_policy(ctx, q, item_busy);
    }
    if stage == "detail" {
        let present = result.is_object();
        ctx.insert("currentDetail".to_string(), result.clone());
        ctx.insert("detailPresent".to_string(), Value::Bool(present));
        if !present {
            return github_event_skip_reason(ctx, q, "refused");
        }
        return github_event_waiting_or_start(ctx, q);
    }
    if stage == "afterWaitingAdd" {
        return github_event_advance(ctx, q);
    }
    if stage == "afterSkipAdd" {
        return github_event_advance(ctx, q);
    }
    if stage == "afterPayload" {
        let payload = result.as_str().unwrap_or("").to_string();
        ctx.insert("payload".to_string(), Value::String(payload.clone()));
        let workflow_id = ctx.get("currentWorkflowId").cloned().unwrap_or(Value::Null);
        let node = ctx.get("currentNode").cloned().unwrap_or(Value::Null);
        let node_id = ctx.get("currentNodeId").cloned().unwrap_or(Value::Null);
        let delivery_id = input_text_of(ctx, "deliveryId");
        let event = ctx.get("currentEvent").cloned().unwrap_or(Value::Null);
        let received_at = input_text_of(ctx, "receivedAt");
        let caused_by_bot = flag(ctx, "causedByBot");
        let p = ctx.get("policy").and_then(Value::as_str).unwrap_or("");
        let mut delivery = base_delivery(ctx, &workflow_id, &node_id, &event, &received_at, caused_by_bot);
        if p == "waiting" {
            if let Some(record) = delivery.as_object_mut() {
                record.insert("outcome".to_string(), Value::String("waiting".to_string()));
                record.insert("reason".to_string(), Value::Null);
                record.insert("payload".to_string(), Value::String(payload));
            }
            ctx.insert("stage".to_string(), Value::String("afterWaitingAdd".to_string()));
            return Ok(flow_call(q, "A", json!({"t": "g", "m": "addDelivery", "l": [delivery]})));
        }
        if p == "start" {
            let detail = ctx.get("currentDetail").cloned().unwrap_or(Value::Null);
            let action = flow_call(
                q,
                "bgh",
                json!({"d": {
                    "detail": detail,
                    "node": node,
                    "delivery": delivery,
                    "payload": payload,
                    "causedByBot": caused_by_bot,
                    "deliveryId": delivery_id,
                    "workflowId": workflow_id,
                }}),
            );
            ctx.insert("stage".to_string(), Value::String("afterBegin".to_string()));
            return Ok(action);
        }
        return github_event_skip_reason(ctx, q, "refused");
    }
    if stage == "afterBegin" {
        if result.as_bool() == Some(true) {
            return github_event_advance(ctx, q);
        }
        return github_event_skip_reason(ctx, q, "refused");
    }
    Err(invalid())
}

fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|value| value != 0.0),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

fn github_event_after_self(ctx: &mut Map<String, Value>, q: u64, self_caused: bool) -> Result<Value, String> {
    if !flag(ctx, "filterRefuses") && !self_caused {
        let item = ctx
            .get("facts")
            .and_then(|facts| facts.get("item"))
            .cloned()
            .unwrap_or(Value::Null);
        if flag(ctx, "causedByBot") {
            ctx.insert("stage".to_string(), Value::String("afterChain".to_string()));
            return Ok(flow_call(q, "ct", json!({"d": item})));
        }
        let workflow_id = ctx.get("currentWorkflowId").cloned().unwrap_or(Value::Null);
        ctx.insert("stage".to_string(), Value::String("afterBusy".to_string()));
        return Ok(flow_call(
            q,
            "C",
            json!({"t": "g", "m": "itemBusy", "l": [workflow_id, item]}),
        ));
    }
    github_event_policy(ctx, q, false)
}

fn github_event_policy(ctx: &mut Map<String, Value>, q: u64, item_busy: bool) -> Result<Value, String> {
    let filter_refuses = flag(ctx, "filterRefuses");
    let caused_by_bot = flag(ctx, "causedByBot");
    let self_caused = flag(ctx, "selfCaused");
    let chain = flag(ctx, "chain");
    if filter_refuses {
        ctx.insert("policy".to_string(), Value::String("skip".to_string()));
        return github_event_skip_reason(ctx, q, "filter");
    }
    if caused_by_bot && self_caused {
        ctx.insert("policy".to_string(), Value::String("skip".to_string()));
        return github_event_skip_reason(ctx, q, "self");
    }
    if caused_by_bot && chain {
        ctx.insert("policy".to_string(), Value::String("skip".to_string()));
        return github_event_skip_reason(ctx, q, "chain");
    }
    if item_busy {
        ctx.insert("policy".to_string(), Value::String("waiting".to_string()));
        return github_event_build_payload(ctx, q);
    }
    ctx.insert("stage".to_string(), Value::String("detail".to_string()));
    let workflow_id = ctx.get("currentWorkflowId").cloned().unwrap_or(Value::Null);
    Ok(flow_call(q, "A", json!({"t": "s", "m": "detail", "l": [workflow_id]})))
}

fn github_event_skip_reason(ctx: &mut Map<String, Value>, q: u64, reason: &str) -> Result<Value, String> {
    ctx.insert("policy".to_string(), Value::String("skip".to_string()));
    let workflow_id = ctx.get("currentWorkflowId").cloned().unwrap_or(Value::Null);
    let node_id = ctx.get("currentNodeId").cloned().unwrap_or(Value::Null);
    let event = ctx.get("currentEvent").cloned().unwrap_or(Value::Null);
    let received_at = input_text_of(ctx, "receivedAt");
    let caused_by_bot = flag(ctx, "causedByBot");
    let mut delivery = base_delivery(ctx, &workflow_id, &node_id, &event, &received_at, caused_by_bot);
    if let Some(record) = delivery.as_object_mut() {
        record.insert("outcome".to_string(), Value::String("skipped".to_string()));
        record.insert("reason".to_string(), Value::String(reason.to_string()));
    }
    ctx.insert("stage".to_string(), Value::String("afterSkipAdd".to_string()));
    Ok(flow_call(q, "A", json!({"t": "g", "m": "addDelivery", "l": [delivery]})))
}

fn base_delivery(
    ctx: &Map<String, Value>,
    workflow_id: &Value,
    node_id: &Value,
    event: &Value,
    received_at: &Value,
    caused_by_bot: bool,
) -> Value {
    let facts = ctx.get("facts").cloned().unwrap_or(Value::Null);
    json!({
        "workflowId": workflow_id,
        "nodeId": node_id,
        "deliveryId": ctx.get("deliveryId").cloned().unwrap_or(Value::Null),
        "event": event,
        "item": facts.get("item").cloned().unwrap_or(Value::Null),
        "receivedAt": received_at,
        "causedByBot": caused_by_bot,
        "runId": null,
        "payload": null,
    })
}

fn github_event_waiting_or_start(ctx: &mut Map<String, Value>, q: u64) -> Result<Value, String> {
    ctx.insert("policy".to_string(), Value::String("start".to_string()));
    github_event_build_payload(ctx, q)
}

fn github_event_build_payload(ctx: &mut Map<String, Value>, q: u64) -> Result<Value, String> {
    let node_id = ctx.get("currentNodeId").cloned().unwrap_or(Value::Null);
    let delivery_id = input_text_of(ctx, "deliveryId");
    let event = ctx.get("currentEvent").cloned().unwrap_or(Value::Null);
    let facts = ctx.get("facts").cloned().unwrap_or(Value::Null);
    let received_at = input_text_of(ctx, "receivedAt");
    ctx.insert("stage".to_string(), Value::String("afterPayload".to_string()));
    Ok(flow_call(
        q,
        "C",
        json!({"t": "a", "m": "workflowGitHubPayloadNative", "l": [node_id, delivery_id, event, facts, received_at]}),
    ))
}

fn github_event_skip_current(ctx: &mut Map<String, Value>, q: u64) -> Result<Value, String> {
    github_event_advance(ctx, q)
}

fn github_event_advance(ctx: &mut Map<String, Value>, q: u64) -> Result<Value, String> {
    let index = ctx.get("index").and_then(Value::as_u64).unwrap_or(0) + 1;
    ctx.insert("index".to_string(), json!(index));
    ctx.insert("stage".to_string(), Value::String("loop".to_string()));
    let triggers = ctx
        .get("triggers")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let index_usize = index as usize;
    if index_usize >= triggers.len() {
        return Ok(flow_end(json!({"kind": "saved"})));
    }
    let trigger = triggers[index_usize].clone();
    let workflow_id = trigger.get("workflowId").cloned().unwrap_or(Value::Null);
    let node = trigger.get("node").cloned().unwrap_or(Value::Null);
    let event = trigger.get("event").cloned().unwrap_or(Value::Null);
    let node_id = node.get("id").cloned().unwrap_or(Value::Null);
    ctx.insert("currentWorkflowId".to_string(), workflow_id.clone());
    ctx.insert("currentNode".to_string(), node.clone());
    ctx.insert("currentEvent".to_string(), event.clone());
    ctx.insert("currentNodeId".to_string(), node_id.clone());
    ctx.insert("stage".to_string(), Value::String("hasDelivery".to_string()));
    let delivery_id = input_text_of(ctx, "deliveryId");
    Ok(flow_call(
        q,
        "A",
        json!({"t": "g", "m": "hasDelivery", "l": [workflow_id, node_id, delivery_id]}),
    ))
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let raw_op = text_field(input, "op")?;
    let op = raw_op.strip_prefix("workflowsFlow.").unwrap_or(raw_op);
    if op == "createState" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, FlowState::new());
        return value_result(json!(instance));
    }
    if op == "dropState" {
        let instance = instance_field(input)?;
        let removed = instances()?.remove(&instance).is_some();
        return value_result(json!(removed));
    }
    let state_op = matches!(
        op,
        "queueShown"
            | "queueSettle"
            | "queueDelivery"
            | "queueIds"
            | "paidAdd"
            | "paidDelete"
            | "paidHas"
            | "deliveryStart"
            | "deliveryStep"
            | "generationStart"
            | "generationStep"
            | "flowStart"
            | "flowStep"
    );
    if state_op {
        let instance = instance_field(input)?;
        let mut guard = instances()?;
        let state = guard.get_mut(&instance).ok_or_else(invalid)?;
        let value = match op {
            "queueShown" => state.queue_shown(input)?,
            "queueSettle" => state.queue_settle(input)?,
            "queueDelivery" => state.queue_delivery(input)?,
            "queueIds" => state.queue_ids(),
            "paidAdd" => {
                let step_id = text_field(input, "stepId")?.to_string();
                json!(state.paid.insert(step_id))
            }
            "paidDelete" => {
                let step_id = text_field(input, "stepId")?;
                json!(state.paid.remove(step_id))
            }
            "paidHas" => {
                let step_id = text_field(input, "stepId")?;
                json!(state.paid.contains(step_id))
            }
            "deliveryStart" => delivery_start(state, input)?,
            "deliveryStep" => delivery_step(state, input)?,
            "generationStart" => generation_start(state, input)?,
            "generationStep" => generation_step(state, input)?,
            "flowStart" => {
                let kind = text_field(input, "kind")?;
                let input = object(input.get("args").ok_or_else(invalid)?)?;
                match kind {
                    "webhook" => webhook_flow_start(state, input)?,
                    "ghEvent" => github_event_flow_start(state, input)?,
                    "ghLastFind" => gh_last_find_start(state, input)?,
                    "ghLastBegin" => gh_last_begin_start(state, input)?,
                    "generation" => generation_flow_start(state, input)?,
                    "delivery" => delivery_flow_start(state, input)?,
                    "media" => media_flow_start(state, input)?,
                    "githubChange" => github_change_flow_start(state, input)?,
                    "execute" => execute_flow_start(state, input)?,
                    "mention" => mention_flow_start(state, input)?,
                    "sweepOnce" => sweep_flow_start(state, input)?,
                    "retry" => retry_flow_start(state, input)?,
                    "startRun" => start_run_flow_start(state, input)?,
                    "startWaiting" => start_waiting_flow_start(state, input)?,
                    "startScheduled" => start_scheduled_flow_start(state, input)?,
                    "decide" => decide_flow_start(state, input)?,
                    "simple" => simple_flow_start(state, input)?,
                    _ => return Err(invalid()),
                }
            }
            "flowStep" => {
                let q = u64_field(input, "q")?;
                let result = input.get("r").cloned().unwrap_or(Value::Null);
                flow_step_state(state, q, result)?
            }
            _ => return Err(invalid()),
        };
        return value_result(value);
    }
    let value = match op {
        "idempotencyKey" => idempotency_key(input)?,
        "agentTaskText" => agent_task_text(input)?,
        "modelPromptWithAsk" => model_prompt_with_ask(input)?,
        "answerRetryPrompt" => answer_retry_prompt(input)?,
        "generationOutcomePlan" => generation_outcome_plan(input)?,
        "generationAnswerStage" => generation_answer_stage(input)?,
        "generationFinalPlan" => generation_final_plan(input)?,
        "conditionOutcome" => condition_outcome(input)?,
        "outputErrorKey" => output_error_key(input)?,
        "mediaEmpty" => media_empty(input)?,
        "mediaRequestPlan" => media_request_plan(input)?,
        "mediaPathsSupported" => media_paths_supported(input)?,
        "resumesPaidMedia" => resumes_paid_media(input)?,
        "answerGapKey" => answer_gap_key(input)?,
        "deliveryPlan" => delivery_plan(input)?,
        "answerResolvePlan" => answer_resolve_plan(input)?,
        "answerFixPlan" => answer_fix_plan(input)?,
        "sendOutputPlan" => send_output_plan(input)?,
        "channelNotePlan" => channel_note_plan(input)?,
        "channelPostOutcome" => channel_post_outcome(input)?,
        "resumeOutputPlan" => resume_output_plan(input)?,
        "sendChatPlan" => send_chat_plan(input)?,
        "postResultPlan" => post_result_plan(input)?,
        "executePlan" => execute_plan(input)?,
        "triggerOutputPlan" => trigger_output_plan(input)?,
        "agentRunContext" => agent_run_context(input)?,
        "githubActionKey" => github_action_key(input)?,
        "githubSendDecision" => github_send_decision(input)?,
        "runEndPlan" => run_end_plan(input)?,
        "stopNowSkip" => stop_now_skip(input)?,
        "sweepStepPlan" => sweep_step_plan(input)?,
        "startRunPlan" => start_run_plan(input)?,
        "beginStartPlan" => begin_start_plan(input)?,
        "beginScopeCheck" => begin_scope_check(input)?,
        "reusedStepPlans" => reused_step_plans(input)?,
        "retryStepPlan" => retry_step_plan(input)?,
        "latestStepSelection" => latest_step_selection(input)?,
        "latestSteps" => latest_steps_pairs(input)?,
        "decidePlan" => decide_plan(input)?,
        "stepCreateMeta" => step_create_meta(input)?,
        "startStepInputPlan" => start_step_input_plan(input)?,
        "stepExecutePlan" => step_execute_plan(input)?,
        "toolAnswerPrecheck" => tool_answer_precheck(input)?,
        "toolAnswerAfterRead" => tool_answer_after_read(input)?,
        "workflowScope" => workflow_scope(input)?,
        "webhookPrecheck" => webhook_precheck(input)?,
        "webhookPausedPlan" => webhook_paused_plan(input)?,
        "webhookAnswerPlan" => webhook_answer_plan(input)?,
        "webhookGate" => webhook_gate(input)?,
        "webhookStartPlan" => webhook_start_plan(input)?,
        "startScheduledPrecheck" => start_scheduled_precheck(input)?,
        "mentionTriggerSelection" => mention_trigger_selection(input)?,
        "mentionOpenPlan" => mention_open_plan(input)?,
        "mentionResult" => mention_result(input)?,
        "githubTriggerSelection" => github_trigger_selection(input)?,
        "githubWatchedRepositories" => github_watched_repositories(input)?,
        "githubChainTooLong" => github_chain_too_long(input)?,
        "githubStartWaitingPolicy" => github_start_waiting_policy(input)?,
        "githubReceivePolicy" => github_receive_policy(input)?,
        "githubOfflinePlan" => github_offline_plan(input)?,
        "githubLastEventEligibility" => github_last_event_eligibility(input)?,
        "githubRepositoryMatches" => github_repository_matches(input)?,
        "githubFirstMatchingFact" => github_first_matching_fact(input)?,
        "githubChoiceMerge" => github_choice_merge(input)?,
        "githubStartFailure" => github_start_failure(input)?,
        "answerFields" => answer_fields_op(input)?,
        "answerInstruction" => answer_instruction_op(input)?,
        "answerFixText" => answer_fix_text_op(input)?,
        "answerProblemNames" => answer_problem_names_op(input)?,
        "answerRead" => read_answer_op(input)?,
        "answerReadGiven" => read_given_answer_op(input)?,
        "answerMerge" => merge_answers_op(input)?,
        "answerSchema" => answer_schema_op(input)?,
        "templateFill" => template_fill_op(input)?,
        "templateNames" => template_names_op(input)?,
        "graphLoopEdges" => graph_loop_edges_op(input)?,
        "graphProblem" => graph_problem_op(input)?,
        "graphScope" => graph_scope_op(input)?,
        "graphAgentIds" => graph_agent_ids_op(input)?,
        "runSummary" => run_summary_op(input)?,
        "memberSees" => member_sees_op(input)?,
        "memberCanUse" => member_can_use_op(input)?,
        "workflowChanged" => workflow_changed_op(input)?,
        _ => return Err(invalid()),
    };
    value_result(value)
}

fn simple_flow_start(state: &mut FlowState, input: &Map<String, Value>) -> Result<Value, String> {
    let op = text_field(input, "op")?.to_string();
    let mut ctx: Map<String, Value> = input.clone();
    ctx.insert("_kind".to_string(), Value::String("simple".to_string()));
    let arg = |key: &str| input.get(key).cloned().unwrap_or(Value::Null);
    let nested = || input.get("input").cloned().unwrap_or(Value::Null);
    match op.as_str() {
        "list" | "listWithGraphs" | "get" | "stepSettings" | "keepPicture" | "versionGraph" => {
            ctx.insert("stage".to_string(), Value::String("start".to_string()));
            let q = new_flow_session(state, ctx);
            Ok(match op.as_str() {
                "list" => flow_call(q, "A", json!({"t": "s", "m": "list", "l": []})),
                "listWithGraphs" => flow_call(q, "A", json!({"t": "s", "m": "listWithGraphs", "l": []})),
                "get" => flow_call(q, "A", json!({"t": "h", "m": "do", "l": [arg("workflowId")]})),
                "stepSettings" => flow_call(q, "A", json!({"t": "r", "m": "step", "l": [arg("stepId")]})),
                "versionGraph" => {
                    let value = nested();
                    flow_call(q, "A", json!({"t": "s", "m": "versionGraph", "l": [value.get("workflowId").cloned().unwrap_or(Value::Null), value.get("versionId").cloned().unwrap_or(Value::Null)]}))
                }
                _ => {
                    if !flag(input, "hasKeep") {
                        flow_call(q, "X", json!({"c": "refused", "x": "error.workflow.nodeUnsupported"}))
                    } else {
                        flow_call(q, "E", json!({"t": "h", "m": "kp", "l": [arg("draftId")]}))
                    }
                },
            })
        }
        "create" | "createCopy" => {
            let value = nested();
            let graph = value.get("graph").filter(|entry| is_truthy(entry)).cloned();
            if let Some(graph) = graph {
                ctx.insert("stage".to_string(), Value::String("graph".to_string()));
                let q = new_flow_session(state, ctx);
                return Ok(flow_call(q, "A", json!({"t": "h", "m": "pg", "l": [graph]})));
            }
            ctx.insert("stage".to_string(), Value::String("created".to_string()));
            let q = new_flow_session(state, ctx);
            let mut args = vec![value, Value::String("#n".to_string())];
            if op == "createCopy" {
                args.push(Value::String("saved".to_string()));
            }
            Ok(flow_call(q, "A", json!({"t": "s", "m": "create", "l": args})))
        }
        "rename" | "setPaused" => {
            let value = nested();
            ctx.insert("stage".to_string(), Value::String("first".to_string()));
            let q = new_flow_session(state, ctx);
            if op == "rename" {
                Ok(flow_call(q, "A", json!({"t": "s", "m": "rename", "l": [value.get("workflowId").cloned().unwrap_or(Value::Null), value.get("title").cloned().unwrap_or(Value::Null), "#n"]})))
            } else {
                Ok(flow_call(q, "A", json!({"t": "s", "m": "setPaused", "l": [value.get("workflowId").cloned().unwrap_or(Value::Null), value.get("paused").cloned().unwrap_or(Value::Null), "#n"]})))
            }
        }
        "saveGraph" => {
            let value = nested();
            ctx.insert("nested".to_string(), value.clone());
            ctx.insert("stage".to_string(), Value::String("prepared".to_string()));
            let graph = value.get("graph").cloned().unwrap_or(Value::Null);
            let q = new_flow_session(state, ctx);
            Ok(flow_call(q, "A", json!({"t": "h", "m": "pg", "l": [graph]})))
        }
        "versions" => {
            ctx.insert("stage".to_string(), Value::String("detail".to_string()));
            let q = new_flow_session(state, ctx);
            Ok(flow_call(q, "A", json!({"t": "h", "m": "do", "l": [arg("workflowId")]})))
        }
        "restoreVersion" => {
            let value = nested();
            ctx.insert("stage".to_string(), Value::String("restored".to_string()));
            let q = new_flow_session(state, ctx);
            Ok(flow_call(q, "A", json!({"t": "s", "m": "restoreVersion", "l": [value.get("workflowId").cloned().unwrap_or(Value::Null), value.get("versionId").cloned().unwrap_or(Value::Null), "#n"]})))
        }
        "run" => {
            ctx.insert("stage".to_string(), Value::String("run".to_string()));
            let q = new_flow_session(state, ctx);
            Ok(flow_call(q, "C", json!({"t": "r", "m": "run", "l": [arg("runId")]})))
        }
        "notice" => {
            ctx.insert("stage".to_string(), Value::String("notice".to_string()));
            let q = new_flow_session(state, ctx);
            Ok(flow_call(q, "C", json!({"t": "h", "m": "wn", "l": [arg("event")]})))
        }
        "runStep" => {
            let value = nested();
            ctx.insert("nested".to_string(), value.clone());
            ctx.insert("stage".to_string(), Value::String("detail".to_string()));
            let workflow_id = value.get("workflowId").cloned().unwrap_or(Value::Null);
            let q = new_flow_session(state, ctx);
            Ok(flow_call(q, "A", json!({"t": "h", "m": "do", "l": [workflow_id]})))
        }
        "stopStep" => {
            ctx.insert("stage".to_string(), Value::String("step".to_string()));
            let q = new_flow_session(state, ctx);
            Ok(flow_call(q, "C", json!({"t": "r", "m": "step", "l": [arg("stepId")]})))
        }
        "stopRunNow" => {
            let run = arg("run");
            ctx.insert("run".to_string(), run.clone());
            ctx.insert("stage".to_string(), Value::String("set".to_string()));
            let q = new_flow_session(state, ctx);
            Ok(flow_call(q, "C", json!({"t": "r", "m": "setRunStatus", "l": [run.get("id").cloned().unwrap_or(Value::Null), "stopping", Value::Null, "#n"]})))
        }
        "stopRun" => {
            ctx.insert("stage".to_string(), Value::String("run".to_string()));
            let q = new_flow_session(state, ctx);
            Ok(flow_call(q, "C", json!({"t": "r", "m": "run", "l": [arg("runId")]})))
        }
        "remove" => {
            ctx.insert("stage".to_string(), Value::String("open".to_string()));
            let q = new_flow_session(state, ctx);
            Ok(flow_call(q, "C", json!({"t": "r", "m": "openSteps", "l": []})))
        }
        "workflowOf" => {
            let ref_value = arg("ref");
            ctx.insert("ref".to_string(), ref_value.clone());
            let has_step = ref_value.as_object().is_some_and(|object| object.contains_key("stepId"));
            if has_step {
                ctx.insert("stage".to_string(), Value::String("step".to_string()));
                let q = new_flow_session(state, ctx);
                Ok(flow_call(q, "A", json!({"t": "r", "m": "step", "l": [ref_value.get("stepId").cloned().unwrap_or(Value::Null)]})))
            } else {
                let run_id = ref_value.get("runId").cloned().unwrap_or(Value::Null);
                if is_truthy(&run_id) {
                    ctx.insert("step".to_string(), Value::Null);
                    ctx.insert("stage".to_string(), Value::String("run".to_string()));
                    let q = new_flow_session(state, ctx);
                    Ok(flow_call(q, "A", json!({"t": "r", "m": "run", "l": [run_id]})))
                } else {
                    Ok(flow_end(Value::Null))
                }
            }
        }
        _ => Err(invalid()),
    }
}

fn simple_flow_step(ctx: &mut Map<String, Value>, q: u64, result: Value) -> Result<Value, String> {
    let op = ctx.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    let stage = ctx
        .get("stage")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    match op.as_str() {
        "list" | "listWithGraphs" | "get" | "stepSettings" | "keepPicture" | "versionGraph" => {
            if op == "keepPicture" {
                if let Some(value) = result.as_str() {
                    if value == "missing" {
                        return Ok(flow_call(q, "X", json!({"c": "missing", "x": "error.workflow.pictureMissing"})));
                    }
                    if value == "type" {
                        return Ok(flow_call(q, "X", json!({"c": "refused", "x": "error.workflow.assetType"})));
                    }
                }
                return Ok(flow_end(result));
            }
            if op == "versionGraph" {
                if result.is_null() {
                    return Ok(flow_call(q, "X", json!({"c": "missing", "x": "error.workflow.versionMissing"})));
                }
                return Ok(flow_end(result));
            }
            if op == "stepSettings" {
                if !result.is_object() {
                    return Ok(flow_call(q, "X", json!({"c": "missing", "x": "error.workflow.stepMissing"})));
                }
                let mut out = Map::new();
                out.insert("settings".to_string(), result.get("settings").cloned().unwrap_or(Value::Null));
                let sources = match result.get("sources") {
                    Some(Value::Array(items)) => Value::Array(items.clone()),
                    _ => Value::Null,
                };
                out.insert("sources".to_string(), sources);
                return Ok(flow_end(Value::Object(out)));
            }
            Ok(flow_end(result))
        }
        "create" | "createCopy" => {
            let saved = op == "createCopy";
            if stage == "graph" {
                let mut next = ctx
                    .get("input")
                    .and_then(Value::as_object)
                    .cloned()
                    .unwrap_or_default();
                next.insert("graph".to_string(), result);
                let mut args = vec![Value::Object(next), Value::String("#n".to_string())];
                if saved {
                    args.push(Value::String("saved".to_string()));
                }
                ctx.insert("stage".to_string(), Value::String("created".to_string()));
                return Ok(flow_call(q, "A", json!({"t": "s", "m": "create", "l": args})));
            }
            if stage == "created" {
                ctx.insert("detail".to_string(), result.clone());
                let workflow_id = result
                    .get("summary")
                    .and_then(|summary| summary.get("id"))
                    .cloned()
                    .unwrap_or(Value::Null);
                let agent_id = ctx
                    .get("agentId")
                    .filter(|value| value.is_string())
                    .cloned();
                let mut fields = Map::new();
                fields.insert("w".to_string(), workflow_id);
                if let Some(agent_id) = agent_id {
                    fields.insert("a".to_string(), agent_id);
                }
                ctx.insert("stage".to_string(), Value::String("changed".to_string()));
                return Ok(flow_call(q, "H", Value::Object(fields)));
            }
            if stage == "changed" {
                ctx.insert("stage".to_string(), Value::String("rearm".to_string()));
                return Ok(flow_call(q, "C", json!({"t": "h", "m": "rm", "l": []})));
            }
            if stage == "rearm" {
                ctx.insert("stage".to_string(), Value::String("watch".to_string()));
                return Ok(flow_call(q, "C", json!({"t": "h", "m": "wt", "l": []})));
            }
            Ok(flow_end(ctx.get("detail").cloned().unwrap_or(Value::Null)))
        }
        "rename" | "setPaused" => {
            if stage == "first" {
                ctx.insert("summary".to_string(), result.clone());
                let id = result.get("id").cloned().unwrap_or(Value::Null);
                ctx.insert("stage".to_string(), Value::String("changed".to_string()));
                return Ok(flow_call(q, "H", json!({"w": id})));
            }
            if op == "setPaused" {
                if stage == "changed" {
                    ctx.insert("stage".to_string(), Value::String("rearm".to_string()));
                    return Ok(flow_call(q, "C", json!({"t": "h", "m": "rm", "l": []})));
                }
                if stage == "rearm" {
                    ctx.insert("stage".to_string(), Value::String("watch".to_string()));
                    return Ok(flow_call(q, "C", json!({"t": "h", "m": "wt", "l": []})));
                }
            }
            Ok(flow_end(ctx.get("summary").cloned().unwrap_or(Value::Null)))
        }
        "saveGraph" => {
            if stage == "prepared" {
                let nested = ctx.get("nested").cloned().unwrap_or(Value::Null);
                ctx.insert("stage".to_string(), Value::String("saved".to_string()));
                return Ok(flow_call(q, "A", json!({"t": "s", "m": "saveGraph", "l": [nested.get("workflowId").cloned().unwrap_or(Value::Null), nested.get("baseRevision").cloned().unwrap_or(Value::Null), result, "#n"]})));
            }
            if stage == "saved" {
                ctx.insert("saveResult".to_string(), result.clone());
                if result.get("ok").and_then(Value::as_bool) != Some(true) {
                    return Ok(flow_end(result));
                }
                let nested = ctx.get("nested").cloned().unwrap_or(Value::Null);
                let workflow_id = nested.get("workflowId").cloned().unwrap_or(Value::Null);
                let agent_id = ctx
                    .get("agentId")
                    .filter(|value| value.is_string())
                    .cloned();
                let mut fields = Map::new();
                fields.insert("w".to_string(), workflow_id);
                if let Some(agent_id) = agent_id {
                    fields.insert("a".to_string(), agent_id);
                }
                ctx.insert("stage".to_string(), Value::String("changed".to_string()));
                return Ok(flow_call(q, "H", Value::Object(fields)));
            }
            if stage == "changed" {
                ctx.insert("stage".to_string(), Value::String("rearm".to_string()));
                return Ok(flow_call(q, "C", json!({"t": "h", "m": "rm", "l": []})));
            }
            if stage == "rearm" {
                ctx.insert("stage".to_string(), Value::String("watch".to_string()));
                return Ok(flow_call(q, "C", json!({"t": "h", "m": "wt", "l": []})));
            }
            Ok(flow_end(ctx.get("saveResult").cloned().unwrap_or(Value::Null)))
        }
        "versions" => {
            if stage == "detail" {
                let workflow_id = ctx.get("workflowId").cloned().unwrap_or(Value::Null);
                ctx.insert("stage".to_string(), Value::String("versions".to_string()));
                return Ok(flow_call(q, "A", json!({"t": "s", "m": "versions", "l": [workflow_id]})));
            }
            Ok(flow_end(result))
        }
        "restoreVersion" => {
            if stage == "restored" {
                ctx.insert("detail".to_string(), result.clone());
                let workflow_id = ctx
                    .get("input")
                    .and_then(|input| input.get("workflowId"))
                    .cloned()
                    .unwrap_or(Value::Null);
                ctx.insert("stage".to_string(), Value::String("changed".to_string()));
                return Ok(flow_call(q, "H", json!({"w": workflow_id})));
            }
            if stage == "changed" {
                ctx.insert("stage".to_string(), Value::String("rearm".to_string()));
                return Ok(flow_call(q, "C", json!({"t": "h", "m": "rm", "l": []})));
            }
            if stage == "rearm" {
                ctx.insert("stage".to_string(), Value::String("watch".to_string()));
                return Ok(flow_call(q, "C", json!({"t": "h", "m": "wt", "l": []})));
            }
            Ok(flow_end(ctx.get("detail").cloned().unwrap_or(Value::Null)))
        }
        "run" => {
            if stage == "run" {
                if !result.is_object() {
                    return Ok(flow_call(q, "X", json!({"c": "missing", "x": "error.workflow.runMissing"})));
                }
                ctx.insert("stage".to_string(), Value::String("detail".to_string()));
                return Ok(flow_call(q, "A", json!({"t": "h", "m": "rd", "l": [result]})));
            }
            Ok(flow_end(result))
        }
        "notice" => {
            if result.as_bool() == Some(true) {
                ctx.insert("stage".to_string(), Value::String("sweep".to_string()));
                return Ok(flow_call(q, "K", json!({})));
            }
            Ok(flow_end(Value::Null))
        }
        "runStep" => simple_run_step(ctx, q, result),
        "stopStep" => simple_stop_step(ctx, q, result),
        "stopRunNow" => simple_stop_run_now(ctx, q, result),
        "stopRun" => simple_stop_run(ctx, q, result),
        "remove" => simple_remove(ctx, q, result),
        "workflowOf" => simple_workflow_of(ctx, q, result),
        _ => Ok(flow_end(result)),
    }
}

fn simple_run_step(ctx: &mut Map<String, Value>, q: u64, result: Value) -> Result<Value, String> {
    let stage = ctx.get("stage").and_then(Value::as_str).unwrap_or("").to_string();
    if stage == "detail" {
        if result.get("needsNewerApp").and_then(Value::as_bool) == Some(true) {
            return Ok(flow_call(q, "X", json!({"c": "refused", "x": "error.workflow.newerSteps"})));
        }
        let nested = ctx.get("nested").cloned().unwrap_or(Value::Null);
        let node_id = nested.get("nodeId").cloned().unwrap_or(Value::Null);
        let node = result
            .get("graph")
            .and_then(|graph| graph.get("nodes"))
            .and_then(Value::as_array)
            .and_then(|nodes| nodes.iter().find(|node| node.get("id") == Some(&node_id)).cloned());
        let Some(node) = node else {
            return Ok(flow_call(q, "X", json!({"c": "missing", "x": "error.workflow.nodeMissing"})));
        };
        ctx.insert("detail".to_string(), result);
        ctx.insert("node".to_string(), node.clone());
        ctx.insert("stage".to_string(), Value::String("unsupported".to_string()));
        return Ok(flow_call(q, "E", json!({"t": "w", "m": "walk", "l": ["unsupportedNode", {"node": node}]})));
    }
    if stage == "unsupported" {
        if result.as_bool() == Some(true) {
            return Ok(flow_call(q, "X", json!({"c": "refused", "x": "error.workflow.nodeUnsupported"})));
        }
        let node = ctx.get("node").cloned().unwrap_or(Value::Null);
        if node.get("kind").and_then(Value::as_str) == Some("approval") {
            return Ok(flow_call(q, "X", json!({"c": "refused", "x": "error.workflow.approvalAlone"})));
        }
        let nested = ctx.get("nested").cloned().unwrap_or(Value::Null);
        let detail = ctx.get("detail").cloned().unwrap_or(Value::Null);
        let graph = detail.get("graph").cloned().unwrap_or(Value::Null);
        ctx.insert("stage".to_string(), Value::String("done".to_string()));
        return Ok(flow_call(q, "E", json!({"t": "h", "m": "ss", "l": [nested.get("workflowId").cloned().unwrap_or(Value::Null), nested.get("requestId").cloned().unwrap_or(Value::Null), node, graph, Value::Null, Value::Null]})));
    }
    Ok(flow_end(result))
}

fn simple_stop_step(ctx: &mut Map<String, Value>, q: u64, result: Value) -> Result<Value, String> {
    let stage = ctx.get("stage").and_then(Value::as_str).unwrap_or("").to_string();
    if stage == "step" {
        if !result.is_object() {
            return Ok(flow_call(q, "X", json!({"c": "missing", "x": "error.workflow.stepMissing"})));
        }
        if !is_open_step_value(&result) {
            return Ok(flow_end(Value::Null));
        }
        ctx.insert("step".to_string(), result.clone());
        ctx.insert("stage".to_string(), Value::String("stopped".to_string()));
        return Ok(flow_call(q, "E", json!({"t": "h", "m": "sto", "l": [result]})));
    }
    if stage == "stopped" {
        let step = ctx.get("step").cloned().unwrap_or(Value::Null);
        let run_id = step.get("runId").cloned().unwrap_or(Value::Null);
        if is_truthy(&run_id) {
            ctx.insert("stage".to_string(), Value::String("advancing".to_string()));
            return Ok(flow_call(q, "E", json!({"t": "h", "m": "adv", "l": [run_id]})));
        }
    }
    Ok(flow_end(Value::Null))
}

fn simple_stop_run_now(ctx: &mut Map<String, Value>, q: u64, result: Value) -> Result<Value, String> {
    let stage = ctx.get("stage").and_then(Value::as_str).unwrap_or("").to_string();
    let run = ctx.get("run").cloned().unwrap_or(Value::Null);
    if stage == "set" {
        if result.as_bool() != Some(true) {
            return Ok(flow_end(Value::Null));
        }
        let workflow_id = run.get("workflowId").cloned().unwrap_or(Value::Null);
        ctx.insert("stage".to_string(), Value::String("changed".to_string()));
        return Ok(flow_call(q, "H", json!({"w": workflow_id})));
    }
    if stage == "changed" {
        let run_id = run.get("id").cloned().unwrap_or(Value::Null);
        ctx.insert("stage".to_string(), Value::String("steps".to_string()));
        return Ok(flow_call(q, "C", json!({"t": "r", "m": "steps", "l": [run_id]})));
    }
    if stage == "steps" {
        let list = result.as_array().cloned().unwrap_or_default();
        ctx.insert("stepList".to_string(), Value::Array(list));
        ctx.insert("stepIndex".to_string(), json!(0));
        ctx.insert("stage".to_string(), Value::String("stopNext".to_string()));
        return simple_stop_run_next(ctx, q);
    }
    if stage == "stopNext" {
        return simple_stop_run_next(ctx, q);
    }
    if stage == "stopped" {
        let index = ctx.get("stepIndex").and_then(Value::as_u64).unwrap_or(0) + 1;
        ctx.insert("stepIndex".to_string(), json!(index));
        ctx.insert("stage".to_string(), Value::String("stopNext".to_string()));
        return simple_stop_run_next(ctx, q);
    }
    if stage == "advance" || stage == "done" {
        return Ok(flow_end(Value::Null));
    }
    let run_id = run.get("id").cloned().unwrap_or(Value::Null);
    ctx.insert("stage".to_string(), Value::String("advance".to_string()));
    Ok(flow_call(q, "E", json!({"t": "h", "m": "adv", "l": [run_id]})))
}

fn simple_stop_run_next(ctx: &mut Map<String, Value>, q: u64) -> Result<Value, String> {
    let list = ctx
        .get("stepList")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let index = ctx.get("stepIndex").and_then(Value::as_u64).unwrap_or(0) as usize;
    if index >= list.len() {
        let run = ctx.get("run").cloned().unwrap_or(Value::Null);
        let run_id = run.get("id").cloned().unwrap_or(Value::Null);
        ctx.insert("stage".to_string(), Value::String("advance".to_string()));
        return Ok(flow_call(q, "E", json!({"t": "h", "m": "adv", "l": [run_id]})));
    }
    let step = list[index].clone();
    if is_open_step_value(&step) {
        ctx.insert("stage".to_string(), Value::String("stopped".to_string()));
        return Ok(flow_call(q, "E", json!({"t": "h", "m": "sto", "l": [step]})));
    }
    ctx.insert("stepIndex".to_string(), json!(index + 1));
    simple_stop_run_next(ctx, q)
}

fn simple_stop_run(ctx: &mut Map<String, Value>, q: u64, result: Value) -> Result<Value, String> {
    let stage = ctx.get("stage").and_then(Value::as_str).unwrap_or("").to_string();
    if stage == "run" {
        if !result.is_object() {
            return Ok(flow_call(q, "X", json!({"c": "missing", "x": "error.workflow.runMissing"})));
        }
        ctx.insert("stage".to_string(), Value::String("done".to_string()));
        return Ok(flow_call(q, "E", json!({"t": "h", "m": "srn", "l": [result]})));
    }
    Ok(flow_end(Value::Null))
}

fn simple_remove(ctx: &mut Map<String, Value>, q: u64, result: Value) -> Result<Value, String> {
    let stage = ctx.get("stage").and_then(Value::as_str).unwrap_or("").to_string();
    let workflow_id = ctx.get("workflowId").cloned().unwrap_or(Value::Null);
    if stage == "open" {
        let list = result.as_array().cloned().unwrap_or_default();
        ctx.insert("stepList".to_string(), Value::Array(list));
        ctx.insert("stepIndex".to_string(), json!(0));
        ctx.insert("stage".to_string(), Value::String("stopNext".to_string()));
        return simple_remove_next(ctx, q);
    }
    if stage == "stopNext" {
        return simple_remove_next(ctx, q);
    }
    if stage == "stopped" {
        let index = ctx.get("stepIndex").and_then(Value::as_u64).unwrap_or(0) + 1;
        ctx.insert("stepIndex".to_string(), json!(index));
        ctx.insert("stage".to_string(), Value::String("stopNext".to_string()));
        return simple_remove_next(ctx, q);
    }
    if stage == "remove" {
        if result.as_bool() != Some(true) {
            return Ok(flow_end(Value::Null));
        }
        ctx.insert("stage".to_string(), Value::String("changed".to_string()));
        return Ok(flow_call(q, "H", json!({"w": workflow_id})));
    }
    if stage == "changed" {
        ctx.insert("stage".to_string(), Value::String("rearm".to_string()));
        return Ok(flow_call(q, "C", json!({"t": "h", "m": "rm", "l": []})));
    }
    if stage == "rearm" {
        ctx.insert("stage".to_string(), Value::String("watch".to_string()));
        return Ok(flow_call(q, "C", json!({"t": "h", "m": "wt", "l": []})));
    }
    Ok(flow_end(Value::Null))
}

fn simple_remove_next(ctx: &mut Map<String, Value>, q: u64) -> Result<Value, String> {
    let list = ctx
        .get("stepList")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let index = ctx.get("stepIndex").and_then(Value::as_u64).unwrap_or(0) as usize;
    let workflow_id = ctx.get("workflowId").cloned().unwrap_or(Value::Null);
    let mut cursor = index;
    while cursor < list.len() {
        if list[cursor].get("workflowId") == Some(&workflow_id) {
            ctx.insert("stepIndex".to_string(), json!(cursor));
            ctx.insert("stage".to_string(), Value::String("stopped".to_string()));
            return Ok(flow_call(q, "E", json!({"t": "h", "m": "sto", "l": [list[cursor].clone()]})));
        }
        cursor += 1;
    }
    ctx.insert("stage".to_string(), Value::String("remove".to_string()));
    Ok(flow_call(q, "A", json!({"t": "s", "m": "remove", "l": [workflow_id, "#n"]})))
}


fn simple_workflow_of(ctx: &mut Map<String, Value>, q: u64, result: Value) -> Result<Value, String> {
    let stage = ctx.get("stage").and_then(Value::as_str).unwrap_or("").to_string();
    if stage == "step" {
        let step = if result.is_object() { result } else { Value::Null };
        ctx.insert("step".to_string(), step.clone());
        let ref_value = ctx.get("ref").cloned().unwrap_or(Value::Null);
        let run_id = if ref_value.as_object().is_some_and(|object| object.contains_key("runId")) {
            ref_value.get("runId").cloned().unwrap_or(Value::Null)
        } else {
            step.get("runId").cloned().unwrap_or(Value::Null)
        };
        if is_truthy(&run_id) {
            ctx.insert("stage".to_string(), Value::String("run".to_string()));
            return Ok(flow_call(q, "A", json!({"t": "r", "m": "run", "l": [run_id]})));
        }
        ctx.insert("run".to_string(), Value::Null);
        return simple_scope_end(ctx, q);
    }
    ctx.insert("run".to_string(), if result.is_object() { result } else { Value::Null });
    simple_scope_end(ctx, q)
}

fn simple_scope_end(ctx: &mut Map<String, Value>, _q: u64) -> Result<Value, String> {
    let step = ctx.get("step").cloned().unwrap_or(Value::Null);
    let run = ctx.get("run").cloned().unwrap_or(Value::Null);
    let workflow_id = step
        .get("workflowId")
        .filter(|value| !value.is_null())
        .cloned()
        .or_else(|| run.get("workflowId").cloned())
        .unwrap_or(Value::Null);
    if !is_truthy(&workflow_id) {
        return Ok(flow_end(Value::Null));
    }
    let mut input = Map::new();
    input.insert("workflowId".to_string(), workflow_id);
    input.insert("graph".to_string(), run.get("graph").cloned().unwrap_or(Value::Null));
    input.insert("stepAgentId".to_string(), step.get("agentId").cloned().unwrap_or(Value::Null));
    let scope = workflow_scope(&input)?;
    Ok(flow_end(scope))
}
