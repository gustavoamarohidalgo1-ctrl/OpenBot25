use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};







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

fn as_op_workspace_only_unavailable(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let confined = record.get("enforcement").and_then(Value::as_str) == Some("confined-process");
    let can = record.get("canConfine") == Some(&Value::Bool(true));
    as_value_result(Value::Bool(confined && !can))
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
                && option.get("id").and_then(Value::as_str).map_or(false, |candidate| candidate.starts_with(prefix.as_str()))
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

fn asvc_op_retry_models_select(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let limit = record.get("limit").and_then(Value::as_f64).unwrap_or(0.0);
    let default_account = record
        .get("defaultAccountId")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let key_of = |provider: &str, model: &str, account: Option<&str>| -> String {
        format!(
            "{provider}\u{0}{model}\u{0}{}",
            account.unwrap_or(default_account.as_str())
        )
    };
    let mut selected: Vec<Value> = Vec::new();
    let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
    if let Some(choices) = record.get("choices").and_then(Value::as_array) {
        for (index, choice) in choices.iter().enumerate() {
            if (selected.len() as f64) >= limit {
                break;
            }
            if choice.get("sameAsCurrent") == Some(&Value::Bool(true)) {
                continue;
            }
            let provider = choice
                .get("provider")
                .and_then(Value::as_str)
                .unwrap_or("");
            let model = choice
                .get("model")
                .and_then(Value::as_str)
                .unwrap_or("");
            let account = choice.get("providerAccountId").and_then(Value::as_str);
            let key = key_of(provider, model, account);
            if seen.contains(&key) {
                continue;
            }
            if choice.get("usageReady") != Some(&Value::Bool(true)) {
                continue;
            }
            if flag("workspaceEnforced")
                && choice.get("workspaceOnlyUnavailable") == Some(&Value::Bool(true))
            {
                continue;
            }
            seen.insert(key);
            selected.push(Value::from(index));
        }
    }
    let mut out = Map::new();
    out.insert("indices".to_string(), Value::Array(selected));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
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

fn js_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number
            .as_f64()
            .is_some_and(|number| number != 0.0 && !number.is_nan()),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

fn object_flag(input: &Map<String, Value>, key: &str) -> bool {
    input.get(key).is_some_and(js_truthy)
}

fn is_custom_agent_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    if bytes.is_empty() || bytes.len() > 40 {
        return false;
    }
    if !(bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit()) {
        return false;
    }
    if !bytes[1..]
        .iter()
        .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || *byte == b'-')
    {
        return false;
    }
    !matches!(
        id,
        "codex" | "claude" | "grok" | "opencode" | "antigravity" | "acp" | "custom"
    )
}

fn custom_agent_id_of_model(model: &str) -> Option<&str> {
    let slash = model.find('/')?;
    if slash == 0 {
        return None;
    }
    let id = &model[..slash];
    is_custom_agent_id(id).then_some(id)
}

fn choice_account(choice: &Map<String, Value>) -> &str {
    choice
        .get("providerAccountId")
        .and_then(Value::as_str)
        .unwrap_or("default")
}

fn same_model_choice(left: &Map<String, Value>, right: &Map<String, Value>) -> bool {
    left.get("provider").and_then(Value::as_str)
        == right.get("provider").and_then(Value::as_str)
        && left.get("model").and_then(Value::as_str)
            == right.get("model").and_then(Value::as_str)
        && choice_account(left) == choice_account(right)
}

fn model_choice_of_agent(agent: &Map<String, Value>) -> Map<String, Value> {
    let mut choice = Map::new();
    choice.insert(
        "provider".to_string(),
        agent.get("provider").cloned().unwrap_or(Value::Null),
    );
    choice.insert(
        "model".to_string(),
        agent.get("model").cloned().unwrap_or(Value::Null),
    );
    if let Some(account) = agent.get("providerAccountId").filter(|value| !value.is_null()) {
        choice.insert("providerAccountId".to_string(), account.clone());
    }
    choice
}

fn js_json_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{000c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            value if (value as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", value as u32)),
            value => out.push(value),
        }
    }
    out.push('"');
    out
}

fn js_json_value(value: &Value) -> String {
    match value {
        Value::Null => "null".to_string(),
        Value::Bool(flag) => flag.to_string(),
        Value::Number(number) => number.to_string(),
        Value::String(text) => js_json_string(text),
        _ => "null".to_string(),
    }
}

fn sender_id(sender: Option<&Value>) -> Value {
    sender
        .and_then(Value::as_object)
        .and_then(|object| object.get("id"))
        .filter(|value| !value.is_null())
        .cloned()
        .unwrap_or(Value::Null)
}

fn sha256_hex(input: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_length = (input.len() as u64).wrapping_mul(8);
    let mut data = input.to_vec();
    data.push(0x80);
    while data.len() % 64 != 56 {
        data.push(0);
    }
    data.extend_from_slice(&bit_length.to_be_bytes());
    for chunk in data.chunks(64) {
        let mut words = [0u32; 64];
        for index in 0..16 {
            words[index] = u32::from_be_bytes([
                chunk[index * 4],
                chunk[index * 4 + 1],
                chunk[index * 4 + 2],
                chunk[index * 4 + 3],
            ]);
        }
        for index in 16..64 {
            let first = words[index - 15].rotate_right(7)
                ^ words[index - 15].rotate_right(18)
                ^ (words[index - 15] >> 3);
            let second = words[index - 2].rotate_right(17)
                ^ words[index - 2].rotate_right(19)
                ^ (words[index - 2] >> 10);
            words[index] = words[index - 16]
                .wrapping_add(first)
                .wrapping_add(words[index - 7])
                .wrapping_add(second);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = state;
        for index in 0..64 {
            let sigma_one =
                e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let choose = (e & f) ^ ((!e) & g);
            let temp_one = h
                .wrapping_add(sigma_one)
                .wrapping_add(choose)
                .wrapping_add(K[index])
                .wrapping_add(words[index]);
            let sigma_zero =
                a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let majority = (a & b) ^ (a & c) ^ (b & c);
            let temp_two = sigma_zero.wrapping_add(majority);
            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp_one);
            d = c;
            c = b;
            b = a;
            a = temp_one.wrapping_add(temp_two);
        }
        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    }
    state
        .iter()
        .map(|word| format!("{:08x}", word))
        .collect::<Vec<String>>()
        .concat()
}

fn asvc_op_key(request: &Value, prefix: &str, fields: &[&str]) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let sender = sender_id(record.get("sender"));
    let mut parts = vec![js_json_value(&sender)];
    for field in fields {
        let text = record.get(*field).and_then(Value::as_str).unwrap_or("");
        parts.push(js_json_string(text));
    }
    let payload = format!("[{}]", parts.join(","));
    as_value_result(Value::String(format!(
        "{}{}",
        prefix,
        sha256_hex(payload.as_bytes())
    )))
}

fn asvc_op_enqueued_sender(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let Some(sender) = record.get("sender").filter(|value| !value.is_null()) else {
        let mut out = Map::new();
        let mut kind = Map::new();
        kind.insert("kind".to_string(), Value::String("user".to_string()));
        out.insert("sender".to_string(), Value::Object(kind));
        return as_value_result(Value::Object(out));
    };
    let Some(sender_object) = sender.as_object() else {
        return Err("invalidRequest".to_string());
    };
    let mut out = Map::new();
    if !sender_object.contains_key("agentId") {
        let mut kind = Map::new();
        kind.insert("kind".to_string(), Value::String("user".to_string()));
        out.insert("sender".to_string(), Value::Object(kind));
        out.insert("senderMember".to_string(), sender.clone());
        return as_value_result(Value::Object(out));
    }
    let agent_id = sender_object
        .get("agentId")
        .and_then(Value::as_str)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut kind = Map::new();
    kind.insert("kind".to_string(), Value::String("agent".to_string()));
    kind.insert("agentId".to_string(), Value::String(agent_id.to_string()));
    out.insert("sender".to_string(), Value::Object(kind));
    if let Some(requester_ids) = sender_object.get("requesterIds") {
        out.insert("requesterIds".to_string(), requester_ids.clone());
    }
    for key in ["messagingReturn", "senderTaskId"] {
        if let Some(value) = sender_object.get(key).filter(|value| js_truthy(value)) {
            out.insert(key.to_string(), value.clone());
        }
    }
    as_value_result(Value::Object(out))
}

fn asvc_op_live_voice_reply_result(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text = |key: &str| {
        record
            .get(key)
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    let turn_id = text("turnId").filter(|value| !value.is_empty());
    let mut out = Map::new();
    if record.get("deliveryFound") != Some(&Value::Bool(true)) {
        out.insert("success".to_string(), Value::Bool(false));
        out.insert(
            "text".to_string(),
            Value::String("The user removed the request.".to_string()),
        );
        return as_value_result(Value::Object(out));
    }
    match text("status").unwrap_or_default().as_str() {
        "queued" | "starting" | "running" => as_value_result(Value::Null),
        "cancelled" => {
            out.insert("success".to_string(), Value::Bool(false));
            out.insert(
                "text".to_string(),
                Value::String("The user cancelled the request.".to_string()),
            );
            as_value_result(Value::Object(out))
        }
        "interrupted" => {
            out.insert("success".to_string(), Value::Bool(false));
            out.insert(
                "text".to_string(),
                Value::String("The user stopped the agent before it finished.".to_string()),
            );
            as_value_result(Value::Object(out))
        }
        "failed" => {
            out.insert("success".to_string(), Value::Bool(false));
            out.insert(
                "text".to_string(),
                Value::String(text("errorText").unwrap_or_else(|| {
                    "The agent could not finish the request.".to_string()
                })),
            );
            as_value_result(Value::Object(out))
        }
        "completed" => {
            out.insert("success".to_string(), Value::Bool(true));
            out.insert(
                "text".to_string(),
                Value::String(text("answerText").unwrap_or_else(|| {
                    "The agent finished and gave no answer.".to_string()
                })),
            );
            if let Some(turn_id) = turn_id {
                out.insert("turnId".to_string(), Value::String(turn_id));
            }
            as_value_result(Value::Object(out))
        }
        _ => Err("invalidRequest".to_string()),
    }
}

fn asvc_op_usage_limit_return_chosen(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let return_to = record
        .get("returnTo")
        .and_then(Value::as_object)
        .cloned()
        .ok_or_else(|| "invalidRequest".to_string())?;
    let current_effort = record.get("currentEffort").and_then(Value::as_str);
    let effort = record.get("effort").and_then(Value::as_str);
    let fast_mode = record.get("fastMode").cloned().unwrap_or(Value::Null);
    let ultrafast = record.get("ultrafast").cloned().unwrap_or(Value::Null);
    let supported = record.get("supportedEfforts").and_then(Value::as_array);
    let mut with_effort: Option<Map<String, Value>> = None;
    if let Some(effort) = effort
        && Some(effort) != current_effort
    {
        let allowed = match supported {
            Some(list) => list.iter().any(|value| value.as_str() == Some(effort)),
            None => true,
        };
        if allowed {
            let mut choice = return_to.clone();
            choice.insert(
                "reasoningEffort".to_string(),
                Value::String(effort.to_string()),
            );
            with_effort = Some(choice);
        }
    }
    if fast_mode.is_null() {
        return as_value_result(with_effort.map(Value::Object).unwrap_or(Value::Null));
    }
    let fast_truthy = js_truthy(&fast_mode);
    let mut choice = with_effort.unwrap_or(return_to);
    choice.remove("fastMode");
    choice.remove("ultrafast");
    if fast_truthy {
        choice.insert("fastMode".to_string(), Value::Bool(true));
        if js_truthy(&ultrafast) {
            choice.insert("ultrafast".to_string(), Value::Bool(true));
        }
    }
    as_value_result(Value::Object(choice))
}

fn asvc_op_update_agent_flags(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let input = record
        .get("input")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let previous = record.get("previous").and_then(Value::as_object);
    let requested_model = record.get("requestedModel").and_then(Value::as_object);
    let requested_provider = record.get("requestedProvider").and_then(Value::as_str);
    let requested_account = record.get("requestedAccount").and_then(Value::as_str);
    let previous_account = record.get("previousAccount").and_then(Value::as_str);
    let previous_provider = previous
        .and_then(|agent| agent.get("provider"))
        .and_then(Value::as_str);
    let previous_model = previous
        .and_then(|agent| agent.get("model"))
        .and_then(Value::as_str);
    let next_model = requested_model
        .and_then(|model| model.get("id"))
        .and_then(Value::as_str)
        .or(previous_model);
    let account_changed = previous.is_some() && requested_account != previous_account;
    let custom_changed = previous.is_some()
        && requested_provider == Some("acp")
        && previous_provider == Some("acp")
        && next_model.is_some_and(|model| {
            custom_agent_id_of_model(model)
                != custom_agent_id_of_model(previous_model.unwrap_or(""))
        });
    let handover_needed = previous.is_some()
        && requested_provider.is_some()
        && (requested_provider != previous_provider || account_changed || custom_changed);
    let runtime_fields = ["provider", "model", "reasoningEffort", "providerAccountId"]
        .iter()
        .any(|key| input.contains_key(*key));
    let queue_while_busy = record.get("queueWhileBusy") == Some(&Value::Bool(true));
    let queueable =
        queue_while_busy && previous.is_some() && !object_flag(&input, "leaveUsageLimit");
    let runtime_only = input.keys().all(|key| {
        matches!(
            key.as_str(),
            "agentId"
                | "provider"
                | "model"
                | "reasoningEffort"
                | "providerAccountId"
                | "leaveUsageLimit"
        )
    });
    let provider_bound = input.keys().any(|key| {
        matches!(key.as_str(), "access" | "fastMode" | "ultrafast")
    });
    let move_value = record.get("move").cloned().unwrap_or(Value::Null);
    let move_is_null = move_value.is_null();
    let initiating_present = record
        .get("initiatingAgentId")
        .is_some_and(|value| !value.is_null());
    let pooled_next = record.get("pooledNext") == Some(&Value::Bool(true));
    let pool_account_present = record.get("poolAccountPresent") == Some(&Value::Bool(true));
    let mut pin = Map::new();
    let mut pinned_defined = false;
    let mut pinned_account: Option<String> = None;
    if pool_account_present && move_is_null {
        pinned_defined = true;
    } else if move_is_null && !object_flag(&input, "leaveUsageLimit") {
        if !initiating_present {
            if input.contains_key("provider")
                || input.contains_key("model")
                || input.contains_key("providerAccountId")
            {
                pinned_defined = true;
            }
        } else if input.contains_key("providerAccountId") {
            let next_exists = previous.is_some() && requested_provider.is_some();
            if !next_exists || !pooled_next {
                pinned_defined = true;
            } else if let Some(account) = requested_account.filter(|id| !id.is_empty()) {
                pinned_defined = true;
                pinned_account = Some(account.to_string());
            } else if input.get("providerAccountId").and_then(Value::as_str) == Some("default") {
                pinned_defined = true;
                pinned_account = Some("default".to_string());
            } else {
                pinned_defined = true;
            }
        }
    }
    if pinned_defined {
        pin.insert(
            "pinnedAccountId".to_string(),
            pinned_account.map_or(Value::Null, Value::String),
        );
    }
    let mut out = Map::new();
    out.insert("handoverNeeded".to_string(), Value::Bool(handover_needed));
    out.insert("runtimeFields".to_string(), Value::Bool(runtime_fields));
    out.insert("queueable".to_string(), Value::Bool(queueable));
    out.insert("runtimeOnly".to_string(), Value::Bool(runtime_only));
    out.insert("providerBound".to_string(), Value::Bool(provider_bound));
    out.insert("pin".to_string(), Value::Object(pin));
    as_value_result(Value::Object(out))
}

fn asvc_op_update_agent_outcome(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let input = record
        .get("input")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let previous = record.get("previous").and_then(Value::as_object);
    let requested_model = record.get("requestedModel").and_then(Value::as_object);
    let requested_provider = record.get("requestedProvider").and_then(Value::as_str);
    let requested_account = record.get("requestedAccount").and_then(Value::as_str);
    let previous_account = record.get("previousAccount").and_then(Value::as_str);
    let move_text = record.get("move").and_then(Value::as_str);
    let failing_over = move_text == Some("provider-error");
    let returning = move_text == Some("return");
    let was_held = record.get("wasHeld") == Some(&Value::Bool(true));
    let spent = record.get("spent") == Some(&Value::Bool(true));
    let unlicensed_flag = record.get("unlicensed") == Some(&Value::Bool(true));
    let limit_failure = record.get("limitFailure") == Some(&Value::Bool(true));
    let queue_while_busy = record.get("queueWhileBusy") == Some(&Value::Bool(true));
    let previous_choice = previous.map(model_choice_of_agent);
    let next_choice = match (previous, requested_provider) {
        (Some(agent), Some(provider)) => {
            let model = requested_model
                .and_then(|choice| choice.get("id"))
                .and_then(Value::as_str)
                .or_else(|| agent.get("model").and_then(Value::as_str))
                .unwrap_or("");
            let mut choice = Map::new();
            choice.insert(
                "provider".to_string(),
                Value::String(provider.to_string()),
            );
            choice.insert("model".to_string(), Value::String(model.to_string()));
            if let Some(account) = requested_account.filter(|id| !id.is_empty()) {
                choice.insert(
                    "providerAccountId".to_string(),
                    Value::String(account.to_string()),
                );
            }
            Some(choice)
        }
        _ => None,
    };
    let moved = match (&previous_choice, &next_choice) {
        (Some(left), Some(right)) => !same_model_choice(left, right),
        _ => false,
    };
    let leaving =
        moved && object_flag(&input, "leaveUsageLimit") && (was_held || failing_over);
    let spent_balance = failing_over && previous_choice.is_some() && spent;
    let unlicensed = failing_over && previous_choice.is_some() && unlicensed_flag;
    let provider_error_switch = failing_over
        && (spent_balance
            || unlicensed
            || !(previous_choice.is_some() && limit_failure));
    let previous_usage_return = previous.and_then(|agent| agent.get("usageLimitReturn"));
    let return_to: Option<Value> = if leaving
        && let (Some(agent), Some(previous_choice)) = (previous, &previous_choice)
    {
        if let Some(existing) = previous_usage_return.filter(|value| !value.is_null()) {
            Some(existing.clone())
        } else if spent_balance || unlicensed {
            Some(Value::Null)
        } else {
            let mut choice = previous_choice.clone();
            if let Some(effort) = agent.get("reasoningEffort") {
                choice.insert("reasoningEffort".to_string(), effort.clone());
            }
            if provider_error_switch {
                choice.insert(
                    "cause".to_string(),
                    Value::String("provider-error".to_string()),
                );
            }
            if object_flag(agent, "fastMode") {
                choice.insert("fastMode".to_string(), Value::Bool(true));
                if object_flag(agent, "ultrafast") {
                    choice.insert("ultrafast".to_string(), Value::Bool(true));
                }
            }
            Some(Value::Object(choice))
        }
    } else if move_text == Some("pool") {
        previous.and_then(|agent| agent.get("usageLimitReturn").cloned())
    } else {
        None
    };
    let same_return_next = match (&return_to, &next_choice) {
        (Some(Value::Object(left)), Some(right)) => same_model_choice(left, right),
        _ => false,
    };
    let chosen_return = record
        .get("chosenReturn")
        .filter(|value| !value.is_null())
        .cloned();
    let usage_limit_return: Option<Value> = if returning || same_return_next {
        Some(Value::Null)
    } else if return_to.is_some() || moved || object_flag(&input, "leaveUsageLimit") {
        return_to.clone()
    } else {
        chosen_return
    };
    let account_changed = previous.is_some() && requested_account != previous_account;
    let previous_provider = previous
        .and_then(|agent| agent.get("provider"))
        .and_then(Value::as_str);
    let previous_model = previous
        .and_then(|agent| agent.get("model"))
        .and_then(Value::as_str);
    let next_model = requested_model
        .and_then(|model| model.get("id"))
        .and_then(Value::as_str)
        .or(previous_model);
    let custom_changed = previous.is_some()
        && requested_provider == Some("acp")
        && previous_provider == Some("acp")
        && next_model.is_some_and(|model| {
            custom_agent_id_of_model(model)
                != custom_agent_id_of_model(previous_model.unwrap_or(""))
        });
    let handover_needed = previous.is_some()
        && requested_provider.is_some()
        && (requested_provider != previous_provider || account_changed || custom_changed);
    let runtime_fields = ["provider", "model", "reasoningEffort", "providerAccountId"]
        .iter()
        .any(|key| input.contains_key(*key));
    let mut update = input.clone();
    if record
        .get("requestedModel")
        .is_some_and(|value| !value.is_null())
        && !object_flag(&input, "provider")
        && let Some(provider) = requested_model.and_then(|model| model.get("provider"))
    {
        update.insert("provider".to_string(), provider.clone());
    }
    if previous.is_some()
        && (account_changed || input.contains_key("providerAccountId"))
    {
        update.insert(
            "providerAccountId".to_string(),
            record.get("requestedAccount").cloned().unwrap_or(Value::Null),
        );
    }
    if let Some(usage_limit_return) = usage_limit_return {
        update.insert("usageLimitReturn".to_string(), usage_limit_return);
    }
    if runtime_fields && (queue_while_busy || handover_needed) {
        update.insert("pendingRuntime".to_string(), Value::Null);
    }
    if let Some(pin) = record.get("pin").and_then(Value::as_object) {
        for (key, value) in pin {
            update.insert(key.clone(), value.clone());
        }
    }
    let mut out = Map::new();
    if let Some(previous_choice) = previous_choice {
        out.insert(
            "previousChoice".to_string(),
            Value::Object(previous_choice),
        );
    }
    out.insert("moved".to_string(), Value::Bool(moved));
    out.insert("leaving".to_string(), Value::Bool(leaving));
    out.insert("spentBalance".to_string(), Value::Bool(spent_balance));
    out.insert("unlicensed".to_string(), Value::Bool(unlicensed));
    out.insert(
        "providerErrorSwitch".to_string(),
        Value::Bool(provider_error_switch),
    );
    out.insert("storeUpdate".to_string(), Value::Object(update));
    as_value_result(Value::Object(out))
}

fn asvc_op_retry_choices(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let current = record
        .get("current")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let current_provider = current.get("provider").and_then(Value::as_str);
    let current_account = current
        .get("providerAccountId")
        .and_then(Value::as_str)
        .filter(|account| !account.is_empty());
    let mut choices: Vec<Value> = Vec::new();
    if let Some(order) = record.get("backupOrder").and_then(Value::as_array) {
        for item in order {
            if let Some(choice) = item.as_object() {
                let provider = choice
                    .get("provider")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let model = choice.get("model").and_then(Value::as_str).unwrap_or("");
                let mut out = Map::new();
                out.insert("provider".to_string(), Value::String(provider.to_string()));
                out.insert("model".to_string(), Value::String(model.to_string()));
                if let Some(account) = choice
                    .get("providerAccountId")
                    .and_then(Value::as_str)
                    .filter(|account| !account.is_empty())
                {
                    out.insert(
                        "providerAccountId".to_string(),
                        Value::String(account.to_string()),
                    );
                }
                choices.push(Value::Object(out));
            }
        }
    }
    if let Some(models) = record.get("agentModels").and_then(Value::as_array) {
        for option in models {
            if option.get("provider").and_then(Value::as_str) != current_provider {
                continue;
            }
            if option.get("listing").and_then(Value::as_str) == Some("older") {
                continue;
            }
            let model = option.get("id").and_then(Value::as_str).unwrap_or("");
            let mut out = Map::new();
            out.insert(
                "provider".to_string(),
                Value::String(current_provider.unwrap_or("").to_string()),
            );
            out.insert("model".to_string(), Value::String(model.to_string()));
            if let Some(account) = current_account {
                out.insert(
                    "providerAccountId".to_string(),
                    Value::String(account.to_string()),
                );
            }
            choices.push(Value::Object(out));
        }
    }
    as_value_result(Value::Array(choices))
}

fn asvc_op_retry_select(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let default_account = record
        .get("defaultAccountId")
        .and_then(Value::as_str)
        .unwrap_or("");
    let current = record
        .get("current")
        .and_then(Value::as_object)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let limit = record.get("limit").and_then(Value::as_f64).unwrap_or(0.0);
    let key_of = |choice: &Map<String, Value>| -> (String, String, String) {
        (
            choice
                .get("provider")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            choice
                .get("model")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            choice
                .get("providerAccountId")
                .and_then(Value::as_str)
                .unwrap_or(default_account)
                .to_string(),
        )
    };
    let mut seen = std::collections::HashSet::new();
    seen.insert(key_of(current));
    let mut selected: Vec<Value> = Vec::new();
    if let Some(choices) = record.get("choices").and_then(Value::as_array) {
        for choice in choices {
            if (selected.len() as f64) >= limit {
                break;
            }
            let Some(entry) = choice.as_object() else {
                continue;
            };
            if choice.get("usageReady") != Some(&Value::Bool(true)) {
                continue;
            }
            let unavailable = choice.get("enforcement").and_then(Value::as_str)
                == Some("confined-process")
                && !flag("canConfine");
            if flag("workspaceEnforced") && unavailable {
                continue;
            }
            if seen.insert(key_of(entry)) {
                let mut out = Map::new();
                out.insert(
                    "provider".to_string(),
                    entry.get("provider").cloned().unwrap_or(Value::Null),
                );
                out.insert(
                    "model".to_string(),
                    entry.get("model").cloned().unwrap_or(Value::Null),
                );
                if let Some(account) = entry
                    .get("providerAccountId")
                    .and_then(Value::as_str)
                    .filter(|account| !account.is_empty())
                {
                    out.insert(
                        "providerAccountId".to_string(),
                        Value::String(account.to_string()),
                    );
                }
                selected.push(Value::Object(out));
            }
        }
    }
    as_value_result(Value::Array(selected))
}

fn asvc_op_thread_tag_reference(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let task_owned = record.get("owned") == Some(&Value::Bool(true));
    if !task_owned {
        let mut out = Map::new();
        out.insert(
            "code".to_string(),
            Value::String("notOwned".to_string()),
        );
        return as_value_result(Value::Object(out));
    }
    let task_state = record.get("state").and_then(Value::as_str).unwrap_or("");
    let task_outcome = record.get("outcome").and_then(Value::as_str);
    let code = if task_state == "running" {
        "running"
    } else if task_state == "queued" {
        "queued"
    } else if task_outcome == Some("failed") {
        "failed"
    } else if record.get("outcome").is_none_or(Value::is_null) {
        "idle"
    } else if task_outcome == Some("completed") {
        "done"
    } else {
        "stopped"
    };
    let (state, detail_kind) = match code {
        "running" => ("working", Some("progress")),
        "queued" => ("queued", None),
        "failed" => ("failed", Some("error")),
        "idle" => ("idle", None),
        "done" => ("done", Some("answer")),
        _ => ("stopped", Some("answer")),
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    out.insert("state".to_string(), Value::String(state.to_string()));
    out.insert(
        "detailKind".to_string(),
        detail_kind.map_or(Value::Null, |kind| Value::String(kind.to_string())),
    );
    as_value_result(Value::Object(out))
}


fn asvc_op_model_switch_marker(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let agent = record
        .get("agent")
        .and_then(Value::as_object)
        .cloned()
        .ok_or_else(|| "invalidRequest".to_string())?;
    let left = record.get("left").and_then(Value::as_object);
    let reason = record.get("reason").and_then(Value::as_str).unwrap_or("");
    let held = record.get("held").and_then(Value::as_str);
    let joined_provider = agent.get("provider").and_then(Value::as_str).unwrap_or("");
    let joined_model = agent.get("model").and_then(Value::as_str).unwrap_or("");
    let joined_account = agent.get("providerAccountId").and_then(Value::as_str);
    let joined_models = record
        .get("joinedModels")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let left_models = record
        .get("leftModels")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_else(|| joined_models.clone());
    let accounts = record
        .get("accounts")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let joined_label = record
        .get("joinedLabel")
        .and_then(Value::as_str)
        .unwrap_or("");
    let left_label = record
        .get("leftLabel")
        .and_then(Value::as_str)
        .unwrap_or("");
    let left_provider = left
        .and_then(|choice| choice.get("provider"))
        .and_then(Value::as_str);
    let left_model = left
        .and_then(|choice| choice.get("model"))
        .and_then(Value::as_str);
    let left_account = left
        .and_then(|choice| choice.get("providerAccountId"))
        .and_then(Value::as_str);
    let account_only = left.is_some()
        && left_provider == Some(joined_provider)
        && left_model == Some(joined_model);
    let provider_changed = left.is_some() && left_provider != Some(joined_provider);
    let model_name = |provider: &str, model: &str, models: &[Value]| -> String {
        models
            .iter()
            .find_map(|option| {
                let matches = option.get("provider").and_then(Value::as_str) == Some(provider)
                    && option.get("id").and_then(Value::as_str) == Some(model);
                if matches {
                    option
                        .get("name")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                } else {
                    None
                }
            })
            .unwrap_or_else(|| model.to_string())
    };
    let joined_model_name = model_name(joined_provider, joined_model, &joined_models);
    let left_model_name = match (left_provider, left_model) {
        (Some(provider), Some(model)) => model_name(provider, model, &left_models),
        _ => joined_model_name.clone(),
    };
    let account_name = |id: &str, email: bool| -> Option<String> {
        let account = accounts.iter().find(|account| {
            account.get("id").and_then(Value::as_str) == Some(id)
        })?;
        if let Some(label) = account
            .get("label")
            .and_then(Value::as_str)
            .filter(|label| !label.is_empty())
        {
            return Some(label.to_string());
        }
        if email {
            return account
                .get("email")
                .and_then(Value::as_str)
                .filter(|email| !email.is_empty())
                .map(str::to_string);
        }
        None
    };
    let name_of = |model_name: &str, account: Option<&str>, label: &str, email: bool| -> String {
        if provider_changed {
            return format!("{label} · {model_name}");
        }
        if !account_only {
            return model_name.to_string();
        }
        let id = account.unwrap_or("default");
        match account_name(id, email) {
            Some(account) => format!("{account} · {model_name}"),
            None => model_name.to_string(),
        }
    };
    let name_joined = |email: bool| -> String {
        name_of(&joined_model_name, joined_account, joined_label, email)
    };
    let name_left = |email: bool| -> String {
        name_of(&left_model_name, left_account, left_label, email)
    };
    let key = if held == Some("spent") && left.is_some() {
        "spent"
    } else if held == Some("unlicensed") && left.is_some() {
        "unlicensed"
    } else if reason == "model-removed" {
        "removed"
    } else {
        match reason {
            "usage-limit" | "usage-limit-ended" | "provider-error" | "provider-error-ended" => reason,
            _ => return Err("invalidRequest".to_string()),
        }
    };
    let mut out = Map::new();
    out.insert("key".to_string(), Value::String(key.to_string()));
    out.insert("modelEmail".to_string(), Value::String(name_joined(true)));
    out.insert("modelPlain".to_string(), Value::String(name_joined(false)));
    if left.is_some() && matches!(key, "spent" | "unlicensed" | "removed") {
        out.insert("previousEmail".to_string(), Value::String(name_left(true)));
        out.insert("previousPlain".to_string(), Value::String(name_left(false)));
    } else if key == "removed" {
        out.insert("previousEmail".to_string(), Value::String(name_joined(true)));
        out.insert("previousPlain".to_string(), Value::String(name_joined(false)));
    }
    as_value_result(Value::Object(out))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "modelSwitchMarker" => asvc_op_model_switch_marker(&request),
        "threadTagReference" => asvc_op_thread_tag_reference(&request),
        "retryChoices" => asvc_op_retry_choices(&request),
        "retrySelect" => asvc_op_retry_select(&request),
        "enqueuedSender" => asvc_op_enqueued_sender(&request),
        "userSendKey" => asvc_op_key(&request, "user-send:", &["agentId", "clientMessageId"]),
        "agentCreateKey" => asvc_op_key(&request, "agent-create:", &["operationId"]),
        "liveVoiceReplyResult" => asvc_op_live_voice_reply_result(&request),
        "usageLimitReturnChosen" => asvc_op_usage_limit_return_chosen(&request),
        "updateAgentFlags" => asvc_op_update_agent_flags(&request),
        "updateAgentOutcome" => asvc_op_update_agent_outcome(&request),
        "liveVoiceReply" => asvc_op_live_voice_reply(&request),
        "tagThreadState" => asvc_op_tag_thread_state(&request),
        "reportFailureCause" => asvc_op_report_failure_cause(&request),
        "deletionTargetDecision" => asvc_op_deletion_target_decision(&request),
        "mayCompactBeforeExpiry" => asvc_op_may_compact(&request),
        "retryModelsSelect" => asvc_op_retry_models_select(&request),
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
pub extern "C" fn openbot_agent_service_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_agent_service_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }.to_str().map_err(|_| "invalidRequest".to_string())?;
        let value: Value = serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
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
