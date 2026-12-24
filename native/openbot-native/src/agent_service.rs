use serde_json::{Map, Value};
use std::ffi::CStr;
use std::ffi::c_char;







fn as_value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn as_op_without_runtime_fields(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let update = record.get("update").and_then(Value::as_object).cloned().unwrap_or_default();
    let keys = record
        .get("runtimeKeys")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect::<Vec<String>>())
        .unwrap_or_default();
    let mut out = Map::new();
    for (key, entry) in update.iter() {
        if key == "agentId" || !keys.iter().any(|known| known == key) {
            out.insert(key.clone(), entry.clone());
        }
    }
    as_value_result(Value::Object(out))
}

fn as_op_model_choice(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut out = Map::new();
    out.insert("provider".to_string(), record.get("provider").cloned().unwrap_or(Value::Null));
    out.insert("model".to_string(), record.get("model").cloned().unwrap_or(Value::Null));
    if let Some(account) = record.get("providerAccountId").filter(|value| !value.is_null()) {
        out.insert("providerAccountId".to_string(), account.clone());
    }
    as_value_result(Value::Object(out))
}

fn as_op_backup_effort(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let pick = |key: &str| record.get(key).and_then(Value::as_str).map(|text| text.to_string());
    let chosen = pick("choiceEffort").or_else(|| pick("returnEffort")).or_else(|| pick("agentEffort"));
    as_value_result(Value::String(chosen.unwrap_or_default()))
}

fn as_op_usage_limit_of(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut out = Map::new();
    out.insert("provider".to_string(), record.get("provider").cloned().unwrap_or(Value::Null));
    out.insert("accountId".to_string(), record.get("accountId").cloned().unwrap_or(Value::Null));
    out.insert("model".to_string(), record.get("model").cloned().unwrap_or(Value::Null));
    as_value_result(Value::Object(out))
}

fn as_op_stop_key(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let agent_id = record.get("agentId").and_then(Value::as_str).unwrap_or("");
    match record.get("taskId").and_then(Value::as_str) {
        Some(task_id) => as_value_result(Value::String(format!("{}\u{0000}{}", agent_id, task_id))),
        None => as_value_result(Value::String(agent_id.to_string())),
    }
}

fn requires_confinement(choice: &Value) -> bool {
    choice.get("enforcement").and_then(Value::as_str) == Some("confined-process")
}

fn as_op_workspace_only_unavailable(request: &Value) -> Result<Value, String> {
    as_value_result(Value::Bool(requires_confinement(request) && request.get("canConfine") != Some(&Value::Bool(true))))
}

fn as_op_section_teammates(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let skip_name = record.get("skipSectionName").and_then(Value::as_str).unwrap_or("");
    let agent_id = record.get("agentId").and_then(Value::as_str).unwrap_or("");
    let max_teammates = record.get("maxTeammates").and_then(Value::as_i64).unwrap_or(0);
    let null_result = || {
        let mut result = Map::new();
        result.insert("value".to_string(), Value::Null);
        Ok(Value::Object(result))
    };
    let Some(layout) = record.get("layout").filter(|value| !value.is_null()).and_then(Value::as_object) else {
        return null_result();
    };
    let assignments = layout.get("agentAssignments").and_then(Value::as_object).cloned().unwrap_or_default();
    let Some(section_id) = assignments.get(agent_id).and_then(Value::as_str) else {
        return null_result();
    };
    let sections = layout.get("sections").and_then(Value::as_array).cloned().unwrap_or_default();
    let Some(section) = sections
        .iter()
        .find(|entry| entry.get("id").and_then(Value::as_str) == Some(section_id))
    else {
        return null_result();
    };
    let section_name = section.get("name").and_then(Value::as_str).unwrap_or("");
    if section_name == skip_name {
        return null_result();
    }
    let order: Vec<String> = layout
        .get("agentOrder")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_str).map(|text| text.to_string()).collect())
        .unwrap_or_default();
    let rank = |id: &str| -> i64 {
        match order.iter().position(|known| known == id) {
            Some(index) => index as i64,
            None => i64::MAX,
        }
    };
    let agents = record.get("agents").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut members: Vec<Value> = agents
        .iter()
        .filter_map(|agent| agent.as_object())
        .filter(|agent| {
            let id = agent.get("id").and_then(Value::as_str).unwrap_or("");
            id != agent_id
                && assignments.get(id).and_then(Value::as_str) == Some(section_id)
        })
        .map(|agent| Value::Object(agent.clone()))
        .collect();
    members.sort_by_key(|agent| rank(agent.get("id").and_then(Value::as_str).unwrap_or("")));
    let rendered: Vec<Value> = members
        .into_iter()
        .take(max_teammates.max(0) as usize)
        .map(|agent| {
            let mut out = Map::new();
            out.insert("id".to_string(), agent.get("id").cloned().unwrap_or(Value::Null));
            out.insert("name".to_string(), agent.get("name").cloned().unwrap_or(Value::Null));
            out.insert("title".to_string(), agent.get("title").cloned().unwrap_or(Value::Null));
            Value::Object(out)
        })
        .collect();
    if rendered.is_empty() {
        return null_result();
    }
    let mut out = Map::new();
    out.insert("name".to_string(), Value::String(section_name.to_string()));
    out.insert("members".to_string(), Value::Array(rendered));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn as_op_sidebar_chat_ids(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut seen: Vec<String> = Vec::new();
    let mut out: Vec<Value> = Vec::new();
    for key in ["channelIds", "agentIds"] {
        if let Some(items) = record.get(key).and_then(Value::as_array) {
            for item in items.iter().filter_map(Value::as_str) {
                if !seen.iter().any(|known| known == item) {
                    seen.push(item.to_string());
                    out.push(Value::String(item.to_string()));
                }
            }
        }
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Array(out));
    Ok(Value::Object(result))
}

fn as_op_read_task_page(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let agent_id = record.get("agentId").cloned().unwrap_or(Value::Null);
    let thread_id = record.get("threadId").cloned().unwrap_or(Value::Null);
    let make = |active_turn: Value, revision: Value, messages: Value, has_older: bool| -> Result<Value, String> {
        let mut conversation = Map::new();
        conversation.insert("agentId".to_string(), agent_id.clone());
        conversation.insert("threadId".to_string(), thread_id.clone());
        conversation.insert("activeTurnId".to_string(), active_turn);
        conversation.insert("revision".to_string(), revision);
        conversation.insert("messages".to_string(), messages);
        let mut out = Map::new();
        out.insert("conversation".to_string(), Value::Object(conversation));
        out.insert("hasOlder".to_string(), Value::Bool(has_older));
        let mut result = Map::new();
        result.insert("value".to_string(), Value::Object(out));
        Ok(Value::Object(result))
    };
    if flag("limitZero") {
        return make(Value::Null, Value::from(0), Value::Array(Vec::new()), flag("countHasOlder"));
    }
    if !flag("hasCursor") {
        return make(Value::Null, Value::from(0), Value::Array(Vec::new()), false);
    }
    let page = record.get("page").and_then(Value::as_object).cloned().unwrap_or_default();
    make(
        page.get("activeTurnId").cloned().unwrap_or(Value::Null),
        page.get("revision").cloned().unwrap_or(Value::Null),
        page.get("messages").cloned().unwrap_or(Value::Null),
        page.get("pageInfo").and_then(|info| info.get("hasOlder")) == Some(&Value::Bool(true)),
    )
}

fn as_op_read_task_around(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let page = record.get("page").and_then(Value::as_object).cloned().unwrap_or_default();
    let mut conversation = Map::new();
    conversation.insert("agentId".to_string(), record.get("agentId").cloned().unwrap_or(Value::Null));
    conversation.insert("threadId".to_string(), record.get("threadId").cloned().unwrap_or(Value::Null));
    conversation.insert(
        "activeTurnId".to_string(),
        page.get("activeTurnId").cloned().unwrap_or(Value::Null),
    );
    conversation.insert("revision".to_string(), page.get("revision").cloned().unwrap_or(Value::Null));
    conversation.insert("messages".to_string(), page.get("messages").cloned().unwrap_or(Value::Null));
    let mut out = Map::new();
    out.insert("conversation".to_string(), Value::Object(conversation));
    out.insert(
        "hasOlder".to_string(),
        Value::Bool(
            page.get("pageInfo").and_then(|info| info.get("hasOlder")) == Some(&Value::Bool(true)),
        ),
    );
    out.insert(
        "hasNewer".to_string(),
        Value::Bool(record.get("hasNewer") == Some(&Value::Bool(true))),
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn as_op_codex_command_certificates(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let mut out = Map::new();
    let has_file = record.get("hasCertFile") == Some(&Value::Bool(true));
    let has_dir = record.get("hasCertDir") == Some(&Value::Bool(true));
    if !has_file && !has_dir {
        out.insert(
            "SSL_CERT_FILE".to_string(),
            Value::String(record.get("file").and_then(Value::as_str).unwrap_or("").to_string()),
        );
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn as_op_unlisted_endpoints(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let harness = record.get("harness").and_then(Value::as_str).unwrap_or("").to_string();
    let endpoints = record.get("endpoints").and_then(Value::as_array).cloned().unwrap_or_default();
    let catalog = record.get("catalog").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut out: Vec<Value> = Vec::new();
    for endpoint in &endpoints {
        let endpoint_harness = endpoint
            .get("harness")
            .and_then(Value::as_str)
            .map(|text| text.to_string())
            .unwrap_or_else(|| record.get("defaultHarness").and_then(Value::as_str).unwrap_or("").to_string());
        if endpoint_harness != harness {
            continue;
        }
        if endpoint.get("modelsLen").and_then(Value::as_i64).unwrap_or(0) <= 0 {
            continue;
        }
        let id = endpoint.get("id").and_then(Value::as_str).unwrap_or("");
        let prefix = format!("{id}/");
        let listed = catalog.iter().any(|option| {
            option.get("provider").and_then(Value::as_str) == Some(harness.as_str())
                && option.get("id").and_then(Value::as_str).is_some_and(|candidate| candidate.starts_with(prefix.as_str()))
        });
        if !listed {
            out.push(Value::String(id.to_string()));
        }
    }
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Array(out));
    Ok(Value::Object(result))
}

fn asvc_op_live_voice_reply(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text = |key: &str| {
        record
            .get(key)
            .and_then(Value::as_str)
            .map(|value| value.to_string())
    };
    let status = text("status").unwrap_or_default();
    let (code, message): (&str, Option<String>) = if record.get("deliveryFound") != Some(&Value::Bool(true)) {
        ("removed", None)
    } else {
        match status.as_str() {
            "queued" | "starting" | "running" => ("pending", None),
            "cancelled" => ("cancelled", None),
            "interrupted" => ("interrupted", None),
            "failed" => (
                "failed",
                Some(
                    text("errorText")
                        .unwrap_or_else(|| "The agent could not finish the request.".to_string()),
                ),
            ),
            "completed" => (
                "completed",
                Some(
                    text("answerText")
                        .unwrap_or_else(|| "The agent finished and gave no answer.".to_string()),
                ),
            ),
            _ => ("other", None),
        }
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    out.insert(
        "text".to_string(),
        message.map(Value::String).unwrap_or(Value::Null),
    );
    out.insert(
        "turnId".to_string(),
        text("turnId").map(Value::String).unwrap_or(Value::Null),
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn retry_key<'a>(choice: &'a Value, default_account: &'a str) -> (&'a str, &'a str, &'a str) {
    (
        choice.get("provider").and_then(Value::as_str).unwrap_or_default(),
        choice.get("model").and_then(Value::as_str).unwrap_or_default(),
        choice.get("providerAccountId").and_then(Value::as_str).unwrap_or(default_account),
    )
}

fn asvc_op_retry_models_select(request: &Value, direct: bool) -> Result<Value, String> {
    let flag = |key: &str| request.get(key) == Some(&Value::Bool(true));
    let limit = request.get("limit").and_then(Value::as_f64).unwrap_or(0.0);
    let default_account = request.get("defaultAccountId").and_then(Value::as_str).unwrap_or_default();
    let mut selected = Vec::new();
    let mut seen = std::collections::HashSet::new();
    if direct {
        let current = request.get("current").ok_or_else(|| "invalidRequest".to_string())?;
        seen.insert(retry_key(current,default_account));
    }
    if let Some(choices) = request.get("choices").and_then(Value::as_array) {
        for (index, choice) in choices.iter().enumerate() {
            if (selected.len() as f64) >= limit {
                break;
            }
            if choice.get("usageReady") != Some(&Value::Bool(true))
                || (!direct && choice.get("sameAsCurrent") == Some(&Value::Bool(true))) {
                continue;
            }
            let unavailable = if direct {
                requires_confinement(choice) && !flag("canConfine")
            } else {
                choice.get("workspaceOnlyUnavailable") == Some(&Value::Bool(true))
            };
            if flag("workspaceEnforced") && unavailable {
                continue;
            }
            if seen.insert(retry_key(choice, default_account)) {
                selected.push(Value::from(index));
            }
        }
    }
    if direct {
        as_value_result(Value::Array(selected))
    } else {
        as_value_result(serde_json::json!({"indices":selected}))
    }
}

fn asvc_op_may_compact(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let mode = record
        .get("compactionMode")
        .and_then(Value::as_str)
        .unwrap_or("");
    let blocked = flag("usageBlocked")
        || flag("hasUnfinished")
        || flag("heldThreadsPresent")
        || flag("loadedActiveTurn")
        || flag("workingActiveTurn")
        || flag("readActiveTurn")
        || flag("mainContextBusy")
        || flag("taskBusy");
    let may_compact = flag("agentFound")
        && mode != "handoff"
        && !flag("openOnOtherClient")
        && flag("sessionMatches")
        && (flag("isMain") || flag("isTask") || flag("isChannel"))
        && !blocked;
    let mut out = Map::new();
    out.insert("mayCompact".to_string(), Value::Bool(may_compact));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn asvc_op_deletion_target_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let code = if !flag("agentFound") {
        "noAgent"
    } else if flag("taskIdPresent") && !flag("taskOwned") {
        "taskNotOwned"
    } else if !flag("taskIdPresent") && !flag("agentThreadPresent") {
        "noAgentThread"
    } else if !flag("snapshotThreadPresent") {
        "noSnapshotThread"
    } else if !flag("messageFound") {
        "noMessage"
    } else {
        "proceed"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn asvc_op_tag_thread_state(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let text = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("");
    let task_state = text("taskState");
    let task_outcome = record
        .get("taskOutcome")
        .and_then(Value::as_str)
        .unwrap_or("");
    let code = if !flag("taskOwned") {
        "notOwned"
    } else if task_state == "running" {
        "running"
    } else if task_state == "queued" {
        "queued"
    } else if task_outcome == "failed" {
        "failed"
    } else if record.get("taskOutcome").is_none_or(Value::is_null) {
        "idle"
    } else if task_outcome == "completed" {
        "done"
    } else {
        "stopped"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    out.insert(
        "shareTab".to_string(),
        Value::Bool(flag("threadIdPresent")),
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn asvc_op_report_failure_cause(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let use_context = record.get("contextCauseCode").and_then(Value::as_str).is_some();
    let mut out = Map::new();
    out.insert("useContext".to_string(), Value::Bool(use_context));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "liveVoiceReply" => asvc_op_live_voice_reply(&request),
        "tagThreadState" => asvc_op_tag_thread_state(&request),
        "reportFailureCause" => asvc_op_report_failure_cause(&request),
        "deletionTargetDecision" => asvc_op_deletion_target_decision(&request),
        "mayCompactBeforeExpiry" => asvc_op_may_compact(&request),
        "retryModelsSelect" => asvc_op_retry_models_select(&request, false),
        "retryModels" => asvc_op_retry_models_select(&request, true),
        "logUnlistedEndpoints" => as_op_unlisted_endpoints(&request),
        "codexCommandCertificates" => as_op_codex_command_certificates(&request),
        "sectionTeammates" => as_op_section_teammates(&request),
        "sidebarChatIds" => as_op_sidebar_chat_ids(&request),
        "readTaskPage" => as_op_read_task_page(&request),
        "readTaskAround" => as_op_read_task_around(&request),
        "withoutRuntimeFields" => as_op_without_runtime_fields(&request),
        "modelChoice" => as_op_model_choice(&request),
        "backupEffort" => as_op_backup_effort(&request),
        "usageLimitOf" => as_op_usage_limit_of(&request),
        "stopKey" => as_op_stop_key(&request),
        "workspaceOnlyUnavailable" => as_op_workspace_only_unavailable(&request),
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_agent_service_v1(request: *const c_char) -> *mut c_char {
    if request.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|_| "invalidRequest".to_string())?;
        let value: Value =
            serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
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
    std::ffi::CString::new(answer)
        .map(std::ffi::CString::into_raw)
        .unwrap_or_else(|_| std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::run;
    use serde_json::json;

    #[test]
    fn rejects_unknown_op() {
        assert!(run(json!({ "op": "__unknown__" })).is_err());
    }
}
