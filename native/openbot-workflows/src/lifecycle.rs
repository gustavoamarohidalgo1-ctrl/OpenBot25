use crate::support::{count, flag, invalid, object, opt_text, text, trim_js};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

fn output_error_key_for(reason: Option<&str>) -> &'static str {
    match reason {
        Some("not-running") => "error.workflow.outputNotRunning",
        Some("gone") => "error.workflow.outputConnectionOff",
        Some("refused") => "error.workflow.outputRefused",
        _ => "error.workflow.outputUncertain",
    }
}

pub fn delivery_plan(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    if !flag(object, "hasDeliveryId") {
        return Ok(json!({"kind": "none"}));
    }
    if !flag(object, "hasAgentId") {
        return Ok(json!({
            "kind": "settle",
            "status": "failed",
            "errorKey": "error.workflow.agentMissing",
            "attachTurn": false,
        }));
    }
    if !flag(object, "deliveryPresent") {
        return Ok(json!({
            "kind": "settle",
            "status": "failed",
            "errorKey": "error.workflow.agentStepEnded",
            "attachTurn": false,
        }));
    }
    let attach_turn = flag(object, "turnIdPresent");
    let status = opt_text(object, "deliveryStatus").unwrap_or("");
    let error = opt_text(object, "deliveryError");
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
            let fields_count = count(object, "fieldsCount")?;
            if fields_count > 0 && flag(object, "hasToolAnswer") {
                return Ok(json!({
                    "kind": "settle",
                    "status": "done",
                    "output": object.get("toolAnswer").cloned().unwrap_or(Value::Null),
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
            "error": object.get("deliveryError").cloned().unwrap_or(Value::Null),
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

pub fn answer_resolve_plan(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    if flag(object, "outputEmpty") && flag(object, "quietHasOutput") {
        return Ok(json!({
            "kind": "settle",
            "status": "done",
            "output": object.get("quietOutput").cloned().unwrap_or(Value::Null),
        }));
    }
    if flag(object, "readHasOutput") {
        return Ok(json!({
            "kind": "settle",
            "status": "done",
            "output": object.get("readOutput").cloned().unwrap_or(Value::Null),
        }));
    }
    Ok(json!({"kind": "invalid"}))
}

pub fn answer_fix_plan(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    match text(object, "fix")? {
        "sent" => Ok(json!({"kind": "changed"})),
        "failed" => Ok(json!({
            "kind": "settle",
            "status": "failed",
            "errorKey": "error.workflow.handoffFailed",
        })),
        _ => Ok(json!({"kind": "answerInvalid"})),
    }
}

pub fn send_output_plan(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let connection_id = text(object, "connectionId")?;
    let place_id = text(object, "placeId")?;
    if connection_id.is_empty() || place_id.is_empty() {
        return Ok(json!({
            "kind": "settle",
            "status": "failed",
            "errorKey": "error.workflow.outputPlaceMissing",
        }));
    }
    if trim_js(text(object, "input")?).is_empty() {
        return Ok(json!({"kind": "settle", "status": "done", "output": ""}));
    }
    if !flag(object, "connectionOn") {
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

pub fn channel_note_plan(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let channel_id = text(object, "channelId")?;
    if channel_id.is_empty() {
        return Ok(json!({
            "kind": "settle",
            "status": "failed",
            "errorKey": "error.workflow.outputChannelMissing",
        }));
    }
    if trim_js(text(object, "input")?).is_empty() {
        return Ok(json!({"kind": "settle", "status": "done", "output": ""}));
    }
    if !flag(object, "hasChannelPost") {
        return Ok(json!({
            "kind": "settle",
            "status": "failed",
            "errorKey": "error.workflow.outputChannelFailed",
        }));
    }
    Ok(json!({"kind": "post", "channelId": channel_id}))
}

pub fn channel_post_outcome(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    match text(object, "posted")? {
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

pub fn resume_output_plan(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    if !flag(object, "outputPresent") {
        return Ok(json!({
            "kind": "settle",
            "status": "failed",
            "errorKey": "error.workflow.interrupted",
        }));
    }
    let status = opt_text(object, "status").unwrap_or("");
    match status {
        "pending" => Ok(json!({"kind": "startPost"})),
        "sent" => Ok(json!({
            "kind": "settle",
            "status": "done",
            "output": text(object, "input")?,
        })),
        "failed" => Ok(json!({
            "kind": "settle",
            "status": "failed",
            "errorKey": output_error_key_for(opt_text(object, "reason")),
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

pub fn send_chat_plan(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    if flag(object, "hasError") {
        return Ok(json!({
            "kind": "settle",
            "status": "failed",
            "error": text(object, "error")?,
        }));
    }
    let action = text(object, "action")?;
    let message = text(object, "text")?;
    if action != "react" && trim_js(message).is_empty() {
        return Ok(json!({"kind": "settle", "status": "done", "output": ""}));
    }
    if !flag(object, "connectionOn") {
        return Ok(json!({
            "kind": "settle",
            "status": "failed",
            "errorKey": "error.workflow.outputConnectionOff",
        }));
    }
    let body = if action == "react" {
        text(object, "emoji")?
    } else {
        message
    };
    Ok(json!({"kind": "post", "text": body}))
}

pub fn post_result_plan(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    if flag(object, "posted") {
        return Ok(json!({
            "posted": true,
            "outputStatus": "sent",
            "reason": null,
            "status": "done",
        }));
    }
    let failure = opt_text(object, "failure");
    let output_status = if failure == Some("unknown") {
        "uncertain"
    } else {
        "failed"
    };
    Ok(json!({
        "posted": false,
        "outputStatus": output_status,
        "reason": object.get("failure").cloned().unwrap_or(Value::Null),
        "status": "failed",
        "errorKey": output_error_key_for(failure),
    }))
}

pub fn execute_plan(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let kind = text(object, "kind")?;
    let target = opt_text(object, "target").unwrap_or("");
    let action = match kind {
        "trigger" => json!({"action": "triggerDone"}),
        "prompt" => json!({"action": "promptDone"}),
        "agent" => json!({"action": "sendAgent"}),
        "condition" => {
            if flag(object, "checkPresent") {
                if flag(object, "checkValid") {
                    let branch = if flag(object, "checkPasses") {
                        "yes"
                    } else {
                        "no"
                    };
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

pub fn trigger_output_plan(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    if let Some(payload) = opt_text(object, "payload")
        && !payload.is_empty()
    {
        return Ok(json!({"kind": "payload", "text": payload}));
    }
    if !flag(object, "runPresent")
        || opt_text(object, "triggerField").unwrap_or("") != "schedule"
    {
        return Ok(json!({"kind": "empty"}));
    }
    Ok(json!({"kind": "schedule"}))
}

pub fn agent_run_context(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let step_id = text(object, "stepId")?;
    let run_id = opt_text(object, "runId").unwrap_or(step_id);
    let step_created_at = text(object, "stepCreatedAt")?;
    let scheduled_for = if flag(object, "runPresent") {
        opt_text(object, "runScheduledFor")
            .or_else(|| opt_text(object, "runStartedAt"))
            .unwrap_or(step_created_at)
    } else {
        step_created_at
    };
    Ok(json!({
        "id": run_id,
        "routineId": text(object, "workflowId")?,
        "routineName": text(object, "title")?,
        "scheduledFor": scheduled_for,
    }))
}

pub fn github_action_key(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let step_id = text(object, "stepId")?;
    let Some(run_id) = opt_text(object, "runId").filter(|value| !value.is_empty()) else {
        return Ok(Value::String(format!("step:{step_id}")));
    };
    let node_id = text(object, "nodeId")?;
    let run_steps = object
        .get("runSteps")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut pass = 0usize;
    for step in run_steps {
        let Some(step) = step.as_object() else {
            continue;
        };
        if opt_text(step, "nodeId") == Some(node_id)
            && opt_text(step, "status") == Some("done")
            && opt_text(step, "id") != Some(step_id)
        {
            pass += 1;
        }
    }
    Ok(Value::String(format!("{run_id}:{node_id}:{pass}")))
}

pub fn github_send_decision(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    if flag(object, "recordPresent") {
        let status = opt_text(object, "recordStatus").unwrap_or("");
        if status == "done" {
            return Ok(Value::String("replay".to_string()));
        }
        if status == "sending"
            && opt_text(object, "recordStepId") == opt_text(object, "stepId")
            && !flag(object, "repeatable")
        {
            return Ok(Value::String("uncertain".to_string()));
        }
    }
    Ok(Value::String("start".to_string()))
}

pub fn run_end_plan(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let status = text(object, "status")?;
    if matches!(status, "running" | "approval" | "stopping") {
        return Ok(json!({
            "stop": true,
            "rearm": false,
            "sweep": false,
            "runEnded": false,
        }));
    }
    let source = text(object, "source")?;
    Ok(json!({
        "stop": false,
        "rearm": true,
        "sweep": source == "github" || flag(object, "hasGithubItem"),
        "runEnded": true,
    }))
}

pub fn stop_now_skip(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let skip = flag(object, "paid")
        || (!flag(object, "working") && flag(object, "resumesPaid"));
    Ok(json!(skip))
}

pub fn sweep_step_plan(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    if text(object, "status")? != "running" {
        return Ok(Value::String("skip".to_string()));
    }
    if opt_text(object, "runId").is_some_and(|value| !value.is_empty())
        && flag(object, "runUnreadable")
    {
        return Ok(Value::String("skip".to_string()));
    }
    let kind = text(object, "kind")?;
    if kind == "agent" {
        let action = if flag(object, "hasDeliveryId") {
            "settleDelivery"
        } else {
            "sendAgent"
        };
        return Ok(Value::String(action.to_string()));
    }
    if matches!(kind, "llm" | "condition" | "image" | "output") {
        if flag(object, "working") {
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

pub fn start_run_plan(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let nodes = object
        .get("nodes")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let from_provided = flag(object, "fromProvided");
    let mut from_id: Option<String> = None;
    if from_provided {
        let wanted = opt_text(object, "fromId").ok_or_else(invalid)?;
        let mut found = false;
        for node in nodes {
            let Some(node) = node.as_object() else {
                continue;
            };
            if opt_text(node, "id") == Some(wanted) {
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
        if opt_text(node, "kind") == Some("trigger") {
            trigger_ids.push(text(node, "id")?.to_string());
        }
        Ok(())
    };
    if let Some(from_id) = &from_id {
        if let Some(node) = nodes.iter().find(|node| {
            node.get("id").and_then(Value::as_str) == Some(from_id.as_str())
        }) {
            collect(node)?;
        }
    } else {
        for node in nodes {
            collect(node)?;
        }
    }
    let run_input_value = object.get("runInput").cloned().unwrap_or(Value::Null);
    let run_input = opt_text(object, "runInput");
    let given = run_input
        .filter(|value| !trim_js(value).is_empty())
        .map(Value::from)
        .unwrap_or(Value::Null);
    let request_id = text(object, "requestId")?;
    Ok(json!({
        "kind": "run",
        "fromId": from_id,
        "triggerIds": trigger_ids,
        "given": given,
        "idempotencyKey": format!("manual:{request_id}"),
        "payload": run_input_value,
    }))
}

pub fn begin_start_plan(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    if flag(object, "needsNewerApp") {
        return Ok(json!({
            "kind": "refuse",
            "code": "refused",
            "errorKey": "error.workflow.newerSteps",
        }));
    }
    let (trigger_node_id, from_node_id) = if flag(object, "fromPresent") {
        let from_id = opt_text(object, "fromId").unwrap_or("");
        if opt_text(object, "fromKind") == Some("trigger") {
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

pub fn begin_scope_check(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    if flag(object, "unsupported") {
        return Ok(json!({
            "kind": "refuse",
            "code": "refused",
            "errorKey": "error.workflow.nodeUnsupported",
        }));
    }
    Ok(json!({"kind": "proceed"}))
}

pub fn reused_step_plans(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let workflow_id = text(object, "workflowId")?;
    let run_id = text(object, "runId")?;
    let reused = object
        .get("reused")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut plans: Vec<Value> = Vec::new();
    for entry in reused {
        let Some(entry) = entry.as_object() else {
            continue;
        };
        let node_id = text(entry, "nodeId")?;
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

pub fn retry_step_plan(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    if !flag(object, "failedPresent") {
        return Ok(json!({
            "kind": "refuse",
            "code": "missing",
            "errorKey": "error.workflow.stepMissing",
        }));
    }
    let status = opt_text(object, "failedStatus").unwrap_or("");
    if status != "failed" && status != "stopped" {
        return Ok(json!({
            "kind": "refuse",
            "code": "refused",
            "errorKey": "error.workflow.notRetryable",
        }));
    }
    let run_present = flag(object, "runPresent");
    let current_present = flag(object, "currentNodePresent");
    let ran_present = flag(object, "ranNodePresent");
    if run_present && current_present && !flag(object, "runOpen") && !flag(object, "alike") {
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

pub fn latest_step_selection(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let steps = object
        .get("steps")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut order: Vec<String> = Vec::new();
    let mut best: HashMap<String, (u64, String, String)> = HashMap::new();
    for step in steps {
        let Some(step) = step.as_object() else {
            continue;
        };
        let node_id = text(step, "nodeId")?.to_string();
        let step_id = text(step, "id")?.to_string();
        let attempt = step.get("attempt").and_then(Value::as_u64).unwrap_or(0);
        let status = opt_text(step, "status").unwrap_or("").to_string();
        if let Some(current) = best.get_mut(&node_id) {
            if attempt >= current.0 {
                *current = (attempt, step_id, status);
            }
        } else {
            order.push(node_id.clone());
            best.insert(node_id, (attempt, step_id, status));
        }
    }
    let filter = opt_text(object, "statusFilter");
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

pub fn decide_plan(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    if flag(object, "approved") {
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

pub fn step_create_meta(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let failed_present = flag(object, "failedPresent");
    let run_id = if failed_present {
        object.get("failedRunId").cloned().unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    let kind = if failed_present {
        match opt_text(object, "failedKind") {
            Some(kind) => Value::String(kind.to_string()),
            None => Value::String(text(object, "nodeKind")?.to_string()),
        }
    } else {
        Value::String(text(object, "nodeKind")?.to_string())
    };
    Ok(json!({"runId": run_id, "kind": kind}))
}

pub fn start_step_input_plan(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    Ok(json!(flag(object, "inputsNull") && flag(object, "failedPresent")))
}

pub fn step_execute_plan(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let execute = text(object, "status")? == "running"
        && !flag(object, "hasDeliveryId")
        && !flag(object, "working");
    Ok(json!(execute))
}

pub fn tool_answer_precheck(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let found_count = count(object, "foundCount")?;
    let kind = if found_count == 0 {
        "none"
    } else if found_count > 1 {
        "several"
    } else if count(object, "fieldsCount")? == 0 {
        "free"
    } else {
        "read"
    };
    Ok(Value::String(kind.to_string()))
}

pub fn tool_answer_after_read(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let kind = if count(object, "problemCount")? > 0 {
        "problems"
    } else if flag(object, "kept") {
        "saved"
    } else {
        "none"
    };
    Ok(Value::String(kind.to_string()))
}

pub fn workflow_scope(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let workflow_id = text(object, "workflowId")?;
    let mut agent_ids: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    if let Some(graph) = object.get("graph").and_then(Value::as_object) {
        if let Some(nodes) = graph.get("nodes").and_then(Value::as_array) {
            for node in nodes {
                let Some(node) = node.as_object() else {
                    continue;
                };
                if opt_text(node, "kind") != Some("agent") {
                    continue;
                }
                let Some(fields) = node.get("fields").and_then(Value::as_object) else {
                    continue;
                };
                if let Some(agent_id) = opt_text(fields, "agentId").filter(|value| !value.is_empty())
                    && seen.insert(agent_id.to_string())
                {
                    agent_ids.push(agent_id.to_string());
                }
            }
        }
    }
    if let Some(step_agent) = opt_text(object, "stepAgentId").filter(|value| !value.is_empty())
        && seen.insert(step_agent.to_string())
    {
        agent_ids.push(step_agent.to_string());
    }
    Ok(json!({"workflowId": workflow_id, "agentIds": agent_ids}))
}
