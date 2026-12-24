use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn ms_value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn ms_op_summary_state(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let credentials = record
        .get("credentialsStatus")
        .and_then(Value::as_str)
        .unwrap_or("");
    let code = if !flag("enabled") {
        "paused"
    } else if credentials == "unreadable" || flag("requiredMissing") {
        "secretUnavailable"
    } else {
        "fallback"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    ms_value_result(Value::Object(out))
}

fn ms_op_delegated_status(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let count = record.get("requestCount").and_then(Value::as_f64).unwrap_or(0.0);
    let kind = if count == 0.0 {
        "none"
    } else if !flag("agentFound") {
        if flag("anyBehindOtherWork") {
            "behind"
        } else {
            "delegated"
        }
    } else if flag("firstBehindOtherWork") {
        "busy"
    } else {
        "toAgent"
    };
    let mut out = Map::new();
    out.insert("kind".to_string(), Value::String(kind.to_string()));
    out.insert(
        "agentName".to_string(),
        record
            .get("agentName")
            .and_then(Value::as_str)
            .map(|text| Value::String(text.to_string()))
            .unwrap_or(Value::Null),
    );
    ms_value_result(Value::Object(out))
}

fn ms_op_require_connection_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let platform = record
        .get("platform")
        .and_then(Value::as_str)
        .unwrap_or("");
    let code = if flag("recordFound") {
        "found"
    } else {
        match platform {
            "discord" => "discord",
            "telegram" => "telegram",
            "whatsapp" | "whatsapp-agent" => "whatsapp",
            _ => "generic",
        }
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    ms_value_result(Value::Object(out))
}


fn ms_op_messaging_catalog_parameters(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let fields = record.get("fields").and_then(Value::as_object).cloned().unwrap_or_default();
    let values = record.get("values").and_then(Value::as_object).cloned().unwrap_or_default();
    let constants = record.get("constants").and_then(Value::as_object).cloned().unwrap_or_default();
    let phase = record.get("phase").and_then(Value::as_str).unwrap_or("");
    let mut params = Map::new();
    if !phase.is_empty() {
        params.insert("phase".to_string(), Value::String(phase.to_string()));
    }
    for (name, source) in &fields {
        let is_constant = source.as_str() == Some("constant");
        let value: Option<Value> = if is_constant { constants.get(name).cloned() } else { values.get(name).cloned() };
        if let Some(list) = source.as_array() {
            let Some(Value::Array(rows)) = value.clone() else {
                return Err("invalidRequest".to_string());
            };
            let numeric = list.first().and_then(Value::as_str) == Some("0");
            let mut mapped = Vec::new();
            for row in &rows {
                if numeric {
                    let Some(cells) = row.as_array() else {
                        return Err("invalidRequest".to_string());
                    };
                    mapped.push(Value::Array(
                        list.iter()
                            .map(|key| {
                                let index = key.as_str().and_then(|k| k.parse::<usize>().ok()).unwrap_or(usize::MAX);
                                cells.get(index).cloned().unwrap_or(Value::Null)
                            })
                            .collect(),
                    ));
                } else {
                    let Some(row_record) = row.as_object() else {
                        return Err("invalidRequest".to_string());
                    };
                    let mut picked = Map::new();
                    for key in list {
                        if let Some(key_text) = key.as_str()
                            && let Some(cell) = row_record.get(key_text)
                        {
                            picked.insert(key_text.to_string(), cell.clone());
                        }
                    }
                    mapped.push(Value::Object(picked));
                }
            }
            params.insert(name.clone(), Value::Array(mapped));
        } else if source.as_str() == Some("copy") {
            if let Some(Value::Array(items)) = value.clone() {
                params.insert(name.clone(), Value::Array(items));
            } else if let Some(v) = value {
                params.insert(name.clone(), v);
            }
        } else if source.as_str() == Some("nullable") {
            params.insert(name.clone(), value.unwrap_or(Value::Null));
        } else if let Some(v) = value {
            params.insert(name.clone(), v);
        }
    }
    ms_value_result(Value::Object(params))
}


fn ms_is_space(ch: char) -> bool {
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

fn ms_utf16_units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn ms_utf16_slice(text: &str, start: usize, end: usize) -> String {
    let units = ms_utf16_units(text);
    let start = start.min(units.len());
    let end = end.min(units.len());
    if start >= end {
        return String::new();
    }
    String::from_utf16_lossy(&units[start..end])
}

fn ms_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn ms_bool(value: &Value, key: &str) -> bool {
    value.get(key) == Some(&Value::Bool(true))
}

fn ms_num(value: &Value, key: &str) -> f64 {
    value.get(key).and_then(Value::as_f64).unwrap_or(0.0)
}

fn ms_obj<'a>(value: &'a Value, key: &str) -> Option<&'a Map<String, Value>> {
    value.get(key).and_then(Value::as_object)
}

fn ms_arr<'a>(value: &'a Value, key: &str) -> &'a [Value] {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn ms_truthy(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(flag)) => *flag,
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Number(number)) => number.as_f64().is_some_and(|value| value != 0.0),
        _ => true,
    }
}

fn ms_str_list(value: &Value, key: &str) -> Vec<String> {
    ms_arr(value, key)
        .iter()
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect()
}

fn ms_direct_ping(direct: Option<&Value>, posted: &str, channel: &str) -> Option<Value> {
    let record = direct?.as_object()?;
    let user_id = record.get("userId")?.as_str()?;
    let thread_key = record.get("threadKey")?.as_str()?;
    let mut ping = Map::new();
    ping.insert("userIds".to_string(), Value::Array(vec![Value::String(user_id.to_string())]));
    ping.insert("text".to_string(), Value::String(posted.to_string()));
    ping.insert(
        "platformChannelId".to_string(),
        Value::String(channel.to_string()),
    );
    ping.insert("threadKey".to_string(), Value::String(thread_key.to_string()));
    Some(Value::Object(ping))
}

fn ms_add_direct_ping(target: &mut Map<String, Value>, direct: Option<&Value>, posted: &str, channel: &str) {
    if let Some(ping) = ms_direct_ping(direct, posted, channel) {
        target.insert("ping".to_string(), ping);
    }
}

fn ms_state_known(state: &str) -> bool {
    matches!(
        state,
        "connecting"
            | "connected"
            | "reconnecting"
            | "paused"
            | "invalid_token"
            | "missing_scope"
            | "rate_limited"
            | "secret_storage_unavailable"
            | "error"
            | "relay_unavailable"
            | "removed"
            | "not_linked"
    )
}

fn ms_op_connection_summary(request: &Value) -> Result<Value, String> {
    let record = ms_obj(request, "record").cloned().unwrap_or_default();
    let credentials = ms_str(request, "credentialsStatus").unwrap_or("");
    let values = request.get("values").and_then(Value::as_object);
    let required = ms_str(request, "required");
    let required_missing = values.is_some_and(|map| {
        required.is_some_and(|key| !ms_truthy(map.get(key)))
    });
    let enabled = record.get("enabled") == Some(&Value::Bool(true));
    let live_state = ms_str(request, "liveState");
    let stored = record
        .get("lastErrorCode")
        .and_then(Value::as_str)
        .filter(|value| ms_state_known(value));
    let state = if !enabled {
        "paused"
    } else if credentials == "unreadable" || required_missing {
        "secret_storage_unavailable"
    } else {
        live_state.or(stored).unwrap_or("connecting")
    };
    let retry_at = if state == "rate_limited" {
        request.get("retryAt").cloned().unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    let missing_scopes = request
        .get("missingScopes")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    let mut out = Map::new();
    out.insert(
        "workspaceId".to_string(),
        record.get("workspaceId").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "platform".to_string(),
        record.get("platform").cloned().unwrap_or(Value::Null),
    );
    out.insert("enabled".to_string(), Value::Bool(enabled));
    out.insert("state".to_string(), Value::String(state.to_string()));
    out.insert(
        "workspaceName".to_string(),
        record.get("workspaceName").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "botUserId".to_string(),
        record.get("botUserId").cloned().unwrap_or(Value::Null),
    );
    out.insert("missingScopes".to_string(), missing_scopes);
    out.insert("retryAt".to_string(), retry_at);
    out.insert("credentials".to_string(), Value::String(credentials.to_string()));
    out.insert(
        "orchestratorAgentId".to_string(),
        record
            .get("orchestratorAgentId")
            .cloned()
            .unwrap_or(Value::Null),
    );
    Ok(Value::Object(out))
}

fn ms_op_connection_stop_reason(request: &Value) -> Result<Value, String> {
    let enabled = ms_bool(request, "enabled");
    let state = ms_str(request, "state").unwrap_or("");
    let live_identity = ms_bool(request, "liveIdentity");
    let credentials = ms_str(request, "credentialsStatus").unwrap_or("");
    let migrated_to = request.get("migratedTo").and_then(Value::as_str);
    let relinked_enabled = ms_bool(request, "relinkedEnabled");
    let relinked_id = request.get("relinkedConnectionId").cloned().unwrap_or(Value::Null);
    let kind = if !enabled {
        "none"
    } else if state == "invalid_token" {
        "access"
    } else if live_identity {
        "none"
    } else if credentials != "saved" || state == "secret_storage_unavailable" {
        "keys"
    } else if state != "removed" {
        "none"
    } else if !migrated_to.is_some_and(|value| !value.is_empty()) {
        "removed"
    } else {
        "moved"
    };
    let mut out = Map::new();
    out.insert("kind".to_string(), Value::String(kind.to_string()));
    if kind == "moved" {
        let relinked_as = if relinked_enabled {
            relinked_id
        } else {
            Value::Null
        };
        out.insert("relinkedAs".to_string(), relinked_as);
    }
    Ok(Value::Object(out))
}

fn ms_report_match(text: &str) -> bool {
    let chars: Vec<char> = text.chars().collect();
    let mut index = 0;
    while index < chars.len() && ms_is_space(chars[index]) {
        index += 1;
    }
    while index < chars.len() && matches!(chars[index], '*' | '_') {
        index += 1;
    }
    let keyword = ['s', 't', 'a', 't', 'u', 's'];
    for expected in keyword {
        if index >= chars.len() || !chars[index].eq_ignore_ascii_case(&expected) {
            return false;
        }
        index += 1;
    }
    if index < chars.len() && chars[index] == ':' {
        index += 1;
    }
    while index < chars.len() && matches!(chars[index], '*' | '_') {
        index += 1;
    }
    if index < chars.len() && chars[index] == ':' {
        index += 1;
    }
    while index < chars.len() && ms_is_space(chars[index]) {
        index += 1;
    }
    let words = ["done", "partial", "blocked"];
    let mut matched = false;
    for word in words {
        let units: Vec<char> = word.chars().collect();
        if index + units.len() <= chars.len()
            && units
                .iter()
                .enumerate()
                .all(|(offset, expected)| chars[index + offset].eq_ignore_ascii_case(expected))
        {
            index += units.len();
            matched = true;
            break;
        }
    }
    if !matched {
        return false;
    }
    if index >= chars.len() {
        return true;
    }
    let next = chars[index];
    !(next.is_ascii_alphanumeric() || next == '_')
}

fn ms_op_final_post(request: &Value) -> Result<Value, String> {
    let activity = request.get("activity").and_then(Value::as_object);
    let kind = activity
        .and_then(|record| record.get("type"))
        .and_then(Value::as_str)
        .or_else(|| ms_str(request, "type"))
        .unwrap_or("");
    let status = activity
        .and_then(|record| record.get("status"))
        .and_then(Value::as_str)
        .or_else(|| ms_str(request, "status"))
        .unwrap_or("");
    let follow_up = activity
        .and_then(|record| record.get("followUp"))
        .and_then(Value::as_bool)
        .unwrap_or_else(|| ms_bool(request, "followUp"));
    let teammate_request = activity
        .and_then(|record| record.get("teammateRequest"))
        .and_then(Value::as_bool)
        .unwrap_or_else(|| ms_bool(request, "teammateRequest"));
    let answer = ms_str(request, "answer").unwrap_or("");
    let has_answer = if let Some(record) = activity {
        record
            .get("answer")
            .and_then(Value::as_str)
            .is_some_and(|text| !text.is_empty())
    } else {
        ms_bool(request, "hasAnswer")
    };
    let reason = activity
        .and_then(|record| record.get("reason"))
        .and_then(Value::as_str)
        .or_else(|| ms_str(request, "reason"));
    let quiet = ms_bool(request, "quiet");
    let answer_only = ms_bool(request, "answerOnly");
    let sends_files = ms_bool(request, "sendsFiles");
    let files_count = if let Some(record) = activity {
        record
            .get("files")
            .and_then(Value::as_array)
            .map_or(0.0, |items| items.len() as f64)
    } else {
        ms_num(request, "filesCount")
    };
    let quiet_answer = ms_bool(request, "quietAnswer");
    let delegated = request.get("delegatedText").and_then(Value::as_str);
    let stopped_text = ms_str(request, "stoppedText").unwrap_or("");
    let failed_text = ms_str(request, "failedText").unwrap_or("");
    let no_answer_text = ms_str(request, "noAnswerText").unwrap_or("");
    let reacts = kind == "cancelled" || !follow_up;
    let teammate_result = has_answer && teammate_request && ms_report_match(answer);
    let mut out = Map::new();
    if kind == "cancelled" || status == "interrupted" {
        out.insert("answer".to_string(), Value::Bool(false));
        out.insert(
            "text".to_string(),
            Value::String(if quiet || answer_only {
                String::new()
            } else {
                stopped_text.to_string()
            }),
        );
        out.insert(
            "reaction".to_string(),
            if reacts {
                Value::String("stopped".to_string())
            } else {
                Value::Null
            },
        );
        return Ok(Value::Object(out));
    }
    if status == "failed" {
        out.insert("answer".to_string(), Value::Bool(false));
        out.insert(
            "text".to_string(),
            Value::String(if quiet {
                String::new()
            } else {
                reason.unwrap_or(failed_text).to_string()
            }),
        );
        out.insert(
            "reaction".to_string(),
            if reacts {
                Value::String("failed".to_string())
            } else {
                Value::Null
            },
        );
        return Ok(Value::Object(out));
    }
    let reaction = if reacts {
        Value::String("done".to_string())
    } else {
        Value::Null
    };
    let outcome = if has_answer && (quiet_answer || teammate_result) {
        "none"
    } else if has_answer {
        "answer"
    } else if answer_only || teammate_request {
        "none"
    } else {
        "checkDelegated"
    };
    if outcome == "none" {
        out.insert("answer".to_string(), Value::Bool(false));
        out.insert("text".to_string(), Value::String(String::new()));
        out.insert("reaction".to_string(), reaction);
        return Ok(Value::Object(out));
    }
    if outcome == "answer" {
        out.insert("answer".to_string(), Value::Bool(true));
        out.insert("text".to_string(), Value::String(answer.to_string()));
        out.insert("reaction".to_string(), reaction);
        return Ok(Value::Object(out));
    }
    let delegated_text = if follow_up { None } else { delegated };
    if let Some(text) = delegated_text {
        out.insert("answer".to_string(), Value::Bool(false));
        out.insert("text".to_string(), Value::String(text.to_string()));
        out.insert("reaction".to_string(), reaction);
        return Ok(Value::Object(out));
    }
    if sends_files && files_count > 0.0 {
        out.insert("answer".to_string(), Value::Bool(false));
        out.insert("text".to_string(), Value::String(String::new()));
        out.insert("reaction".to_string(), reaction);
        return Ok(Value::Object(out));
    }
    out.insert("answer".to_string(), Value::Bool(false));
    out.insert("text".to_string(), Value::String(no_answer_text.to_string()));
    out.insert("reaction".to_string(), reaction);
    Ok(Value::Object(out))
}

fn ms_op_receive_gate(request: &Value) -> Result<Value, String> {
    let platform = ms_str(request, "platform").unwrap_or("");
    let is_direct = ms_bool(request, "isDirect");
    let requires_link = ms_bool(request, "requiresLink");
    let has_existing = ms_bool(request, "hasExisting");
    let author_id = ms_str(request, "authorId").unwrap_or("");
    let bot_user_id = ms_str(request, "botUserId").unwrap_or("");
    let allowed_roles: Vec<String> = ms_arr(request, "allowedRoles")
        .iter()
        .filter_map(|role| role.get("id").and_then(Value::as_str).map(str::to_string))
        .collect();
    let author_roles = ms_str_list(request, "authorRoleIds");
    let allowed = if allowed_roles.is_empty() {
        true
    } else {
        allowed_roles.iter().any(|role| author_roles.iter().any(|id| id == role))
    };
    let need_pings = (platform == "slack" && !is_direct && (requires_link || !has_existing))
        || (platform == "whatsapp" && is_direct && !has_existing && author_id != bot_user_id);
    let mut out = Map::new();
    out.insert("allowed".to_string(), Value::Bool(allowed));
    out.insert("needPings".to_string(), Value::Bool(need_pings));
    Ok(Value::Object(out))
}

fn ms_agent_name(agents: &[Value], id: &str) -> Option<String> {
    agents.iter().find_map(|agent| {
        if agent.get("id").and_then(Value::as_str) == Some(id) {
            agent.get("name").and_then(Value::as_str).map(str::to_string)
        } else {
            None
        }
    })
}

fn ms_cancel_text(text: &str) -> bool {
    text.eq_ignore_ascii_case("cancel") || text.eq_ignore_ascii_case("stop")
}

fn ms_op_receive_route(request: &Value) -> Result<Value, String> {
    let platform = ms_str(request, "platform").unwrap_or("");
    let requires_link = ms_bool(request, "requiresLink");
    let has_existing = ms_bool(request, "hasExisting");
    let pings_count = ms_num(request, "pingsCount");
    let ping = request.get("ping").filter(|value| !value.is_null());
    let author_id = ms_str(request, "authorId").unwrap_or("");
    let bot_user_id = ms_str(request, "botUserId").unwrap_or("");
    let mentioned = ms_bool(request, "mentioned");
    let every_message = ms_bool(request, "everyMessageGroup");
    let text = ms_str(request, "text").unwrap_or("");
    let files_count = ms_num(request, "filesCount");
    let connection_id = ms_str(request, "connectionId").unwrap_or("");
    let dedup = ms_str(request, "dedupKey").unwrap_or("");
    let existing_agent = request.get("existingAgentId").and_then(Value::as_str);
    let orchestrator = request.get("orchestratorId").and_then(Value::as_str);
    let agents = ms_arr(request, "agents");
    let ping_agent = ping.and_then(|value| ms_str(value, "agentId"));
    let poster = if platform == "whatsapp"
        && ping_agent.is_some()
        && ms_agent_name(agents, ping_agent.unwrap_or("")).is_some()
    {
        ping_agent
    } else {
        None
    };
    let skip = requires_link
        && if pings_count > 0.0 {
            ping.is_none()
        } else {
            !has_existing
        };
    let chatter = !mentioned && every_message;
    let cancel_candidate = has_existing && !chatter && ms_cancel_text(text) && files_count == 0.0;
    let agent_id = existing_agent
        .or(orchestrator)
        .or(poster)
        .map(str::to_string);
    let no_agent_key = if agent_id.is_some()
        || (platform == "whatsapp" && author_id != bot_user_id)
    {
        None
    } else {
        Some(match platform {
            "discord" => "status.messaging.discordNoAgent",
            "telegram" => "status.messaging.telegramNoAgent",
            "whatsapp" => "status.messaging.whatsappNoAgent",
            _ => "status.messaging.noAgent",
        })
    };
    let ping_author = if has_existing {
        None
    } else {
        ping_agent.map(|agent_id| {
            if orchestrator.is_none() || orchestrator == Some(agent_id) {
                "OpenBot, a post of yours".to_string()
            } else if let Some(name) = ms_agent_name(agents, agent_id) {
                format!("OpenBot, a post by your teammate {name}")
            } else {
                "OpenBot".to_string()
            }
        })
    };
    let mut out = Map::new();
    out.insert("skip".to_string(), Value::Bool(skip));
    out.insert(
        "dedupKey".to_string(),
        Value::String(format!("{connection_id}:{dedup}")),
    );
    out.insert("cancelCandidate".to_string(), Value::Bool(cancel_candidate));
    out.insert(
        "agentId".to_string(),
        agent_id.map_or(Value::Null, Value::String),
    );
    out.insert(
        "noAgentKey".to_string(),
        no_agent_key.map_or(Value::Null, |value| Value::String(value.to_string())),
    );
    out.insert(
        "pingAuthor".to_string(),
        ping_author.map_or(Value::Null, Value::String),
    );
    Ok(Value::Object(out))
}

fn ms_op_receive_payload(request: &Value) -> Result<Value, String> {
    let connection_id = ms_str(request, "connectionId").unwrap_or("");
    let agent_id = ms_str(request, "agentId").unwrap_or("");
    let platform_channel_id = ms_str(request, "platformChannelId").unwrap_or("");
    let thread_key = ms_str(request, "threadKey").unwrap_or("");
    let is_direct = ms_bool(request, "isDirect");
    let author_id = ms_str(request, "authorId").unwrap_or("");
    let author_name = ms_str(request, "authorName").unwrap_or("");
    let platform_message_id = ms_str(request, "platformMessageId").unwrap_or("");
    let mentioned = ms_bool(request, "mentioned");
    let dedup = ms_str(request, "dedupKey").unwrap_or("");
    let named = ms_str(request, "named").unwrap_or("");
    let place = ms_str(request, "place").unwrap_or("null");
    let paths = request.get("paths").cloned().unwrap_or_else(|| Value::Array(Vec::new()));
    let reply_to = request.get("replyTo").filter(|value| !value.is_null()).cloned();
    let mut given = Vec::new();
    let mut not_given = Vec::new();
    for entry in ms_arr(request, "earlier") {
        if let Some(label) = ms_str(entry, "label") {
            if ms_bool(entry, "skipped") {
                not_given.push(label.to_string());
            } else {
                given.push(label.to_string());
            }
        }
    }
    let mut missing = Vec::new();
    for file in ms_arr(request, "files") {
        if let Some(reason) = ms_str(file, "reason")
            && !reason.is_empty()
        {
            let name = ms_str(file, "name").unwrap_or("");
            missing.push(format!("{name} ({reason})"));
        }
    }
    let mut notes = Vec::new();
    if !given.is_empty() {
        notes.push(format!(
            "(Files of earlier messages, given with this one: {})",
            given.join(", ")
        ));
    }
    if !not_given.is_empty() {
        notes.push(format!(
            "(Files of earlier messages that were not given: {})",
            not_given.join(", ")
        ));
    }
    if !missing.is_empty() {
        notes.push(format!("(Files that did not arrive: {})", missing.join(", ")));
    }
    let text = if notes.is_empty() {
        named.to_string()
    } else {
        format!("{named}\n\n{}", notes.join("\n"))
    };
    let title = if is_direct {
        author_name.to_string()
    } else {
        let prefix = ms_utf16_slice(named, 0, 80);
        let chosen = if prefix.is_empty() { author_name } else { prefix.as_str() };
        format!("{place} · {chosen}")
    };
    let mut origin = Map::new();
    origin.insert("authorId".to_string(), Value::String(author_id.to_string()));
    origin.insert("authorName".to_string(), Value::String(author_name.to_string()));
    origin.insert(
        "platformMessageId".to_string(),
        Value::String(platform_message_id.to_string()),
    );
    if mentioned {
        origin.insert("mentioned".to_string(), Value::Bool(true));
    }
    if let Some(reply) = reply_to {
        origin.insert("replyTo".to_string(), reply);
    }
    let mut out = Map::new();
    out.insert("connectionId".to_string(), Value::String(connection_id.to_string()));
    out.insert("agentId".to_string(), Value::String(agent_id.to_string()));
    out.insert(
        "platformChannelId".to_string(),
        Value::String(platform_channel_id.to_string()),
    );
    out.insert("threadKey".to_string(), Value::String(thread_key.to_string()));
    out.insert("isDirect".to_string(), Value::Bool(is_direct));
    out.insert("title".to_string(), Value::String(title));
    out.insert("text".to_string(), Value::String(text));
    out.insert("sourcePaths".to_string(), paths);
    out.insert("origin".to_string(), Value::Object(origin));
    out.insert(
        "idempotencyKey".to_string(),
        Value::String(format!("messaging:{connection_id}:{dedup}")),
    );
    Ok(Value::Object(out))
}

fn ms_op_outbound_precheck(request: &Value) -> Result<Value, String> {
    let platform = ms_str(request, "platform").unwrap_or("");
    let mapped_channel = ms_str(request, "mappedChannelId").unwrap_or("");
    let embeds_count = ms_num(request, "embedsCount");
    let has_post_embeds = ms_bool(request, "hasPostEmbeds");
    if embeds_count > 0.0 && !has_post_embeds {
        let mut out = Map::new();
        out.insert(
            "error".to_string(),
            Value::String("Only a Discord post can have embeds. Post the text alone.".to_string()),
        );
        out.insert("failure".to_string(), Value::String("refused".to_string()));
        return Ok(Value::Object(out));
    }
    let identity = ms_obj(request, "identity").cloned().unwrap_or_default();
    let workspace_id = identity
        .get("workspaceId")
        .and_then(Value::as_str)
        .unwrap_or("");
    if platform == "telegram" && mapped_channel != workspace_id {
        let mut out = Map::new();
        out.insert(
            "error".to_string(),
            Value::String(
                "A Telegram connection posts only in its own chat. Use the connection of that chat."
                    .to_string(),
            ),
        );
        out.insert("failure".to_string(), Value::String("refused".to_string()));
        return Ok(Value::Object(out));
    }
    let mut target = ms_obj(request, "named").cloned().unwrap_or_default();
    target.insert(
        "platformChannelId".to_string(),
        Value::String(mapped_channel.to_string()),
    );
    let guild_id = if platform == "discord" {
        Value::String(workspace_id.to_string())
    } else {
        Value::Null
    };
    let mut out = Map::new();
    out.insert("target".to_string(), Value::Object(target));
    out.insert("guildId".to_string(), guild_id);
    Ok(Value::Object(out))
}

fn ms_op_outbound_upload_done(request: &Value) -> Result<Value, String> {
    let file_names = ms_str_list(request, "fileNames");
    let skipped = ms_str_list(request, "skipped");
    let first_id = request
        .get("firstId")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    let direct = request.get("direct").filter(|value| !value.is_null());
    let channel = ms_str(request, "targetChannelId").unwrap_or("");
    let sent: Vec<String> = file_names
        .into_iter()
        .filter(|name| !skipped.iter().any(|item| item == name))
        .collect();
    let mut out = Map::new();
    if sent.is_empty() {
        let mut result = Map::new();
        result.insert(
            "error".to_string(),
            Value::String(
                "No file was sent: a file can be empty, too large for the platform or not readable, or its send failed on the way. A file can be in the place already. Do not post it again only because of this error."
                    .to_string(),
            ),
        );
        result.insert("failure".to_string(), Value::String("unknown".to_string()));
        out.insert("result".to_string(), Value::Object(result));
        out.insert("rememberId".to_string(), Value::Null);
        out.insert("rememberText".to_string(), Value::Null);
        return Ok(Value::Object(out));
    }
    let remember = format!("Files: {}", sent.join(", "));
    let mut result = Map::new();
    result.insert("posted".to_string(), Value::Bool(true));
    if let Some(id) = &first_id {
        result.insert("messageId".to_string(), Value::String(id.clone()));
    }
    if !skipped.is_empty() {
        result.insert(
            "skippedFiles".to_string(),
            Value::Array(skipped.into_iter().map(Value::String).collect()),
        );
    }
    ms_add_direct_ping(&mut result, direct, &remember, channel);
    out.insert("result".to_string(), Value::Object(result));
    out.insert(
        "rememberId".to_string(),
        first_id.map_or(Value::Null, Value::String),
    );
    out.insert("rememberText".to_string(), Value::String(remember));
    Ok(Value::Object(out))
}

fn ms_op_outbound_caption(request: &Value) -> Result<Value, String> {
    let mode = ms_str(request, "mode").unwrap_or("");
    let text = ms_str(request, "text").unwrap_or("");
    let single_name = ms_str(request, "singleName").unwrap_or("");
    let guild_id = request.get("guildId").and_then(Value::as_str);
    let channel = ms_str(request, "targetChannelId").unwrap_or("");
    let direct = request.get("direct").filter(|value| !value.is_null());
    let refusal = ms_str(request, "refusalText").unwrap_or("");
    let body = format!("{text}\nFiles: {single_name}");
    let mut out = Map::new();
    let mut result = Map::new();
    if mode == "success" {
        let success_id = ms_str(request, "successId").unwrap_or("");
        result.insert("posted".to_string(), Value::Bool(true));
        result.insert("messageId".to_string(), Value::String(success_id.to_string()));
        if let Some(guild) = guild_id {
            result.insert(
                "url".to_string(),
                Value::String(format!(
                    "https://discord.com/channels/{guild}/{channel}/{success_id}"
                )),
            );
        }
        ms_add_direct_ping(&mut result, direct, &body, channel);
        out.insert(
            "rememberId".to_string(),
            Value::String(success_id.to_string()),
        );
    } else {
        let unconfirmed = ms_str(request, "unconfirmedMessageId").unwrap_or("");
        result.insert("error".to_string(), Value::String(refusal.to_string()));
        result.insert("failure".to_string(), Value::String("unknown".to_string()));
        ms_add_direct_ping(&mut result, direct, &body, channel);
        out.insert(
            "rememberId".to_string(),
            Value::String(unconfirmed.to_string()),
        );
    }
    out.insert("rememberText".to_string(), Value::String(body));
    out.insert("result".to_string(), Value::Object(result));
    Ok(Value::Object(out))
}

fn ms_op_outbound_posted(request: &Value) -> Result<Value, String> {
    let text = ms_str(request, "text").unwrap_or("");
    let message_id = ms_str(request, "messageId").unwrap_or("");
    let guild_id = request.get("guildId").and_then(Value::as_str);
    let channel = ms_str(request, "targetChannelId").unwrap_or("");
    let pinged = ms_str_list(request, "pinged");
    let direct = request.get("direct").filter(|value| !value.is_null());
    let mut out = Map::new();
    out.insert("posted".to_string(), Value::Bool(true));
    out.insert("messageId".to_string(), Value::String(message_id.to_string()));
    if let Some(guild) = guild_id {
        out.insert(
            "url".to_string(),
            Value::String(format!(
                "https://discord.com/channels/{guild}/{channel}/{message_id}"
            )),
        );
    }
    if !pinged.is_empty() {
        let mut ping = Map::new();
        ping.insert(
            "userIds".to_string(),
            Value::Array(pinged.into_iter().map(Value::String).collect()),
        );
        ping.insert("text".to_string(), Value::String(text.to_string()));
        out.insert("ping".to_string(), Value::Object(ping));
    } else {
        ms_add_direct_ping(&mut out, direct, text, channel);
    }
    Ok(Value::Object(out))
}

fn ms_op_outbound_post_failure(request: &Value) -> Result<Value, String> {
    let refusal = ms_str(request, "refusalText").unwrap_or("");
    let mut message = format!(
        "{refusal} A long text goes in more than one post, so a part of it can be posted already. Do not post it again only because of this error."
    );
    if let Some(note) = ms_str(request, "filesNote") {
        message.push_str(note);
    }
    let mut out = Map::new();
    out.insert("error".to_string(), Value::String(message));
    out.insert("failure".to_string(), Value::String("unknown".to_string()));
    if let Some(text) = ms_str(request, "text") {
        let direct = request.get("direct").filter(|value| !value.is_null());
        let channel = ms_str(request, "targetChannelId").unwrap_or("");
        ms_add_direct_ping(&mut out, direct, text, channel);
    }
    Ok(Value::Object(out))
}

fn ms_op_outbound_finish(request: &Value) -> Result<Value, String> {
    let posted = ms_obj(request, "posted").cloned().unwrap_or_default();
    let file_names = ms_str_list(request, "fileNames");
    let skipped = ms_str_list(request, "skipped");
    let reason = request.get("reason").and_then(Value::as_str);
    let text = ms_str(request, "text").unwrap_or("");
    let sent: Vec<String> = file_names
        .into_iter()
        .filter(|name| !skipped.iter().any(|item| item == name))
        .collect();
    let remember = if sent.is_empty() {
        text.to_string()
    } else {
        format!("{text}\nFiles: {}", sent.join(", "))
    };
    let remember_id = posted.get("messageId").cloned().unwrap_or(Value::Null);
    let mut result = posted;
    if !skipped.is_empty() {
        result.insert(
            "skippedFiles".to_string(),
            Value::Array(skipped.iter().cloned().map(Value::String).collect()),
        );
        if let Some(reason_text) = reason.filter(|value| !value.is_empty()) {
            let mut reasons = Map::new();
            for name in &skipped {
                reasons.insert(name.clone(), Value::String(reason_text.to_string()));
            }
            result.insert("skippedReasons".to_string(), Value::Object(reasons));
        }
    }
    let mut out = Map::new();
    out.insert("result".to_string(), Value::Object(result));
    out.insert("rememberId".to_string(), remember_id);
    out.insert("rememberText".to_string(), Value::String(remember));
    Ok(Value::Object(out))
}

fn ms_op_refusal_no_account(request: &Value) -> Result<Value, String> {
    let missing = ms_str(request, "notFoundText").unwrap_or("");
    let text = format!(
        "OpenBot sent nothing: WhatsApp has no account for the number of this contact. Tell the user to open Marketplace, then Apps, then WhatsApp, and to check the number of this contact. {missing} When the number is not correct, the user must remove the contact and add it again."
    );
    let mut out = Map::new();
    out.insert("text".to_string(), Value::String(text));
    Ok(Value::Object(out))
}

fn ms_op_places_note(request: &Value) -> Result<Value, String> {
    let platform = ms_str(request, "platform").unwrap_or("");
    let note = match platform {
        "whatsapp" => Value::String(
            "This list has only the WhatsApp chats that the user allowed, not all chats of this number. For a chat that is not in it, tell the user to open Marketplace, then Apps, then WhatsApp, and to use Add contact or Add group for this number. A place with readOnly is read only: read its history, but OpenBot cannot post in it."
                .to_string(),
        ),
        "telegram" => request
            .get("telegramNote")
            .cloned()
            .unwrap_or(Value::String(String::new())),
        _ => Value::Null,
    };
    let mut out = Map::new();
    out.insert("note".to_string(), note);
    Ok(Value::Object(out))
}

fn ms_op_receive_workflow(request: &Value) -> Result<Value, String> {
    let platform = ms_str(request, "platform").unwrap_or("");
    let is_direct = ms_bool(request, "isDirect");
    let has_existing = ms_bool(request, "hasExisting");
    let has_ping = ms_bool(request, "hasPing");
    let connection_id = ms_str(request, "connectionId").unwrap_or("");
    let workspace_name = ms_str(request, "workspaceName").unwrap_or("");
    let channel_id = ms_str(request, "platformChannelId").unwrap_or("");
    let thread_key = ms_str(request, "threadKey").unwrap_or("");
    let message_id = ms_str(request, "messageId").unwrap_or("");
    let author_id = ms_str(request, "authorId").unwrap_or("");
    let author_name = ms_str(request, "authorName").unwrap_or("");
    let text = ms_str(request, "text").unwrap_or("");
    let place = ms_str(request, "place").unwrap_or("");
    let received_at = ms_str(request, "receivedAt").unwrap_or("");
    let files = request
        .get("files")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    let role_ids = request
        .get("authorRoleIds")
        .cloned()
        .unwrap_or_else(|| Value::Array(Vec::new()));
    let mut out = Map::new();
    if platform == "discord" && !is_direct && !has_existing {
        let mut payload = Map::new();
        payload.insert("connectionId".to_string(), Value::String(connection_id.to_string()));
        payload.insert("serverName".to_string(), Value::String(workspace_name.to_string()));
        payload.insert("channelId".to_string(), Value::String(channel_id.to_string()));
        payload.insert("channelName".to_string(), Value::String(place.to_string()));
        payload.insert("messageId".to_string(), Value::String(message_id.to_string()));
        payload.insert("authorId".to_string(), Value::String(author_id.to_string()));
        payload.insert("authorName".to_string(), Value::String(author_name.to_string()));
        payload.insert("authorRoleIds".to_string(), role_ids);
        payload.insert("text".to_string(), Value::String(text.to_string()));
        payload.insert("files".to_string(), files);
        payload.insert("receivedAt".to_string(), Value::String(received_at.to_string()));
        out.insert("kind".to_string(), Value::String("discord".to_string()));
        out.insert("payload".to_string(), Value::Object(payload));
        return Ok(Value::Object(out));
    }
    if platform == "telegram" && !is_direct && !has_existing {
        let mut payload = Map::new();
        payload.insert("connectionId".to_string(), Value::String(connection_id.to_string()));
        payload.insert("chatName".to_string(), Value::String(workspace_name.to_string()));
        payload.insert("chatId".to_string(), Value::String(channel_id.to_string()));
        payload.insert("threadKey".to_string(), Value::String(thread_key.to_string()));
        payload.insert("messageId".to_string(), Value::String(message_id.to_string()));
        payload.insert("authorId".to_string(), Value::String(author_id.to_string()));
        payload.insert("authorName".to_string(), Value::String(author_name.to_string()));
        payload.insert("text".to_string(), Value::String(text.to_string()));
        payload.insert("receivedAt".to_string(), Value::String(received_at.to_string()));
        out.insert("kind".to_string(), Value::String("telegram".to_string()));
        out.insert("payload".to_string(), Value::Object(payload));
        return Ok(Value::Object(out));
    }
    if platform == "slack" && !is_direct && !has_existing && !has_ping {
        let mut payload = Map::new();
        payload.insert("connectionId".to_string(), Value::String(connection_id.to_string()));
        payload.insert("workspaceName".to_string(), Value::String(workspace_name.to_string()));
        payload.insert("channelId".to_string(), Value::String(channel_id.to_string()));
        payload.insert("channelName".to_string(), Value::String(place.to_string()));
        payload.insert("messageId".to_string(), Value::String(message_id.to_string()));
        payload.insert("threadId".to_string(), Value::String(thread_key.to_string()));
        payload.insert("authorId".to_string(), Value::String(author_id.to_string()));
        payload.insert("authorName".to_string(), Value::String(author_name.to_string()));
        payload.insert("text".to_string(), Value::String(text.to_string()));
        payload.insert("files".to_string(), files);
        payload.insert("receivedAt".to_string(), Value::String(received_at.to_string()));
        out.insert("kind".to_string(), Value::String("slack".to_string()));
        out.insert("payload".to_string(), Value::Object(payload));
        return Ok(Value::Object(out));
    }
    out.insert("kind".to_string(), Value::String("none".to_string()));
    Ok(Value::Object(out))
}

fn ms_file_item(file: &Value) -> Option<(String, Value)> {
    let name = file.get("name").and_then(Value::as_str)?;
    Some((name.to_string(), file.clone()))
}

fn ms_op_receive_file_selection(request: &Value) -> Result<Value, String> {
    let own_files = ms_num(request, "ownFilesCount");
    let quote_delivered = ms_bool(request, "quoteDelivered");
    let quote = request.get("quote").filter(|value| !value.is_null());
    let mut files = Vec::new();
    if let Some(quote) = quote
        && let Some(message_id) = quote.get("messageId").and_then(Value::as_str)
        && !message_id.is_empty()
        && !quote_delivered
    {
        let author = quote.get("authorName").and_then(Value::as_str).unwrap_or("");
        for file in quote.get("files").and_then(Value::as_array).into_iter().flatten() {
            if let Some((name, original)) = ms_file_item(file) {
                let mut item = Map::new();
                item.insert("file".to_string(), original);
                item.insert("label".to_string(), Value::String(format!("{author}: {name}")));
                files.push(Value::Object(item));
            }
        }
    }
    let has_own_files = own_files > 0.0 || !files.is_empty();
    if !has_own_files {
        for entry in ms_arr(request, "earlier").iter().rev() {
            if ms_bool(entry, "delivered") {
                continue;
            }
            let author = entry.get("authorName").and_then(Value::as_str).unwrap_or("");
            for file in entry.get("files").and_then(Value::as_array).into_iter().flatten() {
                if let Some((name, original)) = ms_file_item(file) {
                    let mut item = Map::new();
                    item.insert("file".to_string(), original);
                    item.insert("label".to_string(), Value::String(format!("{author}: {name}")));
                    files.push(Value::Object(item));
                }
            }
        }
    }
    let mut out = Map::new();
    out.insert("files".to_string(), Value::Array(files));
    Ok(Value::Object(out))
}

fn ms_strip_mentions(text: &str) -> String {
    text.chars()
        .filter(|ch| !matches!(ch, '\u{E000}' | '\u{E001}'))
        .collect()
}

fn ms_op_approval_pending(request: &Value) -> Result<Value, String> {
    let title = ms_str(request, "title").unwrap_or("");
    let kind = ms_str(request, "kind").unwrap_or("");
    let detail = ms_strip_mentions(ms_str(request, "detail").unwrap_or(""));
    let detail = ms_utf16_slice(&detail, 0, 2500);
    let detail = if detail.is_empty() {
        String::new()
    } else {
        format!("```\n{detail}\n```")
    };
    let mut parts = vec![title.to_string(), format!("**{kind}**")];
    if !detail.is_empty() {
        parts.push(detail);
    }
    let mut out = Map::new();
    out.insert(
        "requestId".to_string(),
        request.get("requestId").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "connectionId".to_string(),
        Value::String(ms_str(request, "connectionId").unwrap_or("").to_string()),
    );
    out.insert(
        "target".to_string(),
        request.get("target").cloned().unwrap_or(Value::Null),
    );
    out.insert("messageId".to_string(), Value::Null);
    out.insert(
        "allowedUserId".to_string(),
        request
            .get("allowedUserId")
            .cloned()
            .unwrap_or(Value::Null),
    );
    out.insert("text".to_string(), Value::String(parts.join("\n")));
    out.insert("answered".to_string(), Value::Bool(false));
    out.insert(
        "accept".to_string(),
        Value::String(ms_str(request, "accept").unwrap_or("").to_string()),
    );
    out.insert(
        "decline".to_string(),
        Value::String(ms_str(request, "decline").unwrap_or("").to_string()),
    );
    out.insert("posting".to_string(), Value::Bool(false));
    Ok(Value::Object(out))
}

fn ms_op_progress_body(request: &Value) -> Result<Value, String> {
    let raw = ms_strip_mentions(ms_str(request, "text").unwrap_or(""));
    let units = ms_utf16_units(&raw);
    let text = if units.len() > 1000 {
        let mut truncated = ms_utf16_slice(&raw, 0, 999);
        truncated.push('…');
        truncated
    } else {
        raw
    };
    let mut button = Map::new();
    button.insert("action".to_string(), Value::String("stop".to_string()));
    button.insert(
        "label".to_string(),
        Value::String(ms_str(request, "label").unwrap_or("").to_string()),
    );
    button.insert(
        "token".to_string(),
        Value::String(ms_str(request, "token").unwrap_or("").to_string()),
    );
    let mut out = Map::new();
    out.insert("text".to_string(), Value::String(text));
    out.insert(
        "buttons".to_string(),
        Value::Array(vec![Value::Object(button)]),
    );
    Ok(Value::Object(out))
}

fn ms_op_started_body(request: &Value) -> Result<Value, String> {
    let mut button = Map::new();
    button.insert("action".to_string(), Value::String("stop".to_string()));
    button.insert(
        "label".to_string(),
        Value::String(ms_str(request, "stopLabel").unwrap_or("").to_string()),
    );
    button.insert(
        "token".to_string(),
        Value::String(ms_str(request, "token").unwrap_or("").to_string()),
    );
    let mut out = Map::new();
    out.insert(
        "text".to_string(),
        Value::String(ms_str(request, "workingLabel").unwrap_or("").to_string()),
    );
    out.insert(
        "buttons".to_string(),
        Value::Array(vec![Value::Object(button)]),
    );
    Ok(Value::Object(out))
}

fn ms_op_complete_connection(request: &Value) -> Result<Value, String> {
    let platform = ms_str(request, "platform").unwrap_or("");
    let opened = ms_obj(request, "opened").cloned().unwrap_or_default();
    let orchestrator = request
        .get("orchestratorAgentId")
        .cloned()
        .unwrap_or(Value::Null);
    let mut credentials = Map::new();
    let mut update = Map::new();
    update.insert("enabled".to_string(), Value::Bool(true));
    if platform == "slack" {
        credentials.insert(
            "botToken".to_string(),
            opened.get("botToken").cloned().unwrap_or(Value::Null),
        );
        credentials.insert(
            "botUserId".to_string(),
            opened.get("botUserId").cloned().unwrap_or(Value::Null),
        );
        credentials.insert(
            "appId".to_string(),
            opened.get("appId").cloned().unwrap_or(Value::Null),
        );
        credentials.insert(
            "workspaceId".to_string(),
            opened.get("workspaceId").cloned().unwrap_or(Value::Null),
        );
        update.insert(
            "workspaceName".to_string(),
            opened.get("workspaceName").cloned().unwrap_or(Value::Null),
        );
        update.insert(
            "botUserId".to_string(),
            opened.get("botUserId").cloned().unwrap_or(Value::Null),
        );
        update.insert(
            "appId".to_string(),
            opened.get("appId").cloned().unwrap_or(Value::Null),
        );
    } else {
        credentials.insert(
            "guildId".to_string(),
            opened.get("guildId").cloned().unwrap_or(Value::Null),
        );
        credentials.insert(
            "guildName".to_string(),
            opened.get("guildName").cloned().unwrap_or(Value::Null),
        );
        credentials.insert(
            "appId".to_string(),
            opened.get("appId").cloned().unwrap_or(Value::Null),
        );
        update.insert(
            "workspaceName".to_string(),
            opened.get("guildName").cloned().unwrap_or(Value::Null),
        );
        update.insert(
            "appId".to_string(),
            opened.get("appId").cloned().unwrap_or(Value::Null),
        );
    }
    update.insert("lastErrorCode".to_string(), Value::Null);
    update.insert("orchestratorAgentId".to_string(), orchestrator);
    let mut out = Map::new();
    out.insert("credentials".to_string(), Value::Object(credentials));
    out.insert("update".to_string(), Value::Object(update));
    Ok(Value::Object(out))
}

fn ms_op_link_telegram(request: &Value) -> Result<Value, String> {
    let bot_id = ms_str(request, "botId").unwrap_or("");
    let chat_id = ms_str(request, "chatId").unwrap_or("");
    let title = ms_str(request, "title").unwrap_or("");
    let me = request.get("me").and_then(Value::as_object);
    let bot_username = me
        .and_then(|record| record.get("username"))
        .and_then(Value::as_str)
        .filter(|name| !name.is_empty())
        .unwrap_or("");
    let mut credentials = Map::new();
    credentials.insert("botId".to_string(), Value::String(bot_id.to_string()));
    credentials.insert("chatId".to_string(), Value::String(chat_id.to_string()));
    credentials.insert("chatTitle".to_string(), Value::String(title.to_string()));
    if !bot_username.is_empty() {
        credentials.insert(
            "botUsername".to_string(),
            Value::String(bot_username.to_string()),
        );
    }
    let mut update = Map::new();
    update.insert("enabled".to_string(), Value::Bool(true));
    update.insert("workspaceName".to_string(), Value::String(title.to_string()));
    update.insert("botUserId".to_string(), Value::String(bot_id.to_string()));
    update.insert("appId".to_string(), Value::String(bot_id.to_string()));
    update.insert("lastErrorCode".to_string(), Value::Null);
    update.insert(
        "orchestratorAgentId".to_string(),
        request
            .get("orchestratorAgentId")
            .cloned()
            .unwrap_or(Value::Null),
    );
    let mut out = Map::new();
    out.insert("botUsername".to_string(), Value::String(bot_username.to_string()));
    out.insert("credentials".to_string(), Value::Object(credentials));
    out.insert("update".to_string(), Value::Object(update));
    Ok(Value::Object(out))
}

fn ms_offset_string(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        Value::Bool(flag) => flag.to_string(),
        Value::Null => "null".to_string(),
        other => other.to_string(),
    }
}

fn ms_op_whatsapp_agent_link(request: &Value) -> Result<Value, String> {
    let name = ms_str(request, "name").unwrap_or("");
    let token = ms_str(request, "token").unwrap_or("");
    let workspace_id = ms_str(request, "workspaceId").unwrap_or("");
    let agent_id = ms_str(request, "agentId").unwrap_or("");
    let earlier = request.get("earlier").and_then(Value::as_object);
    let same_key = earlier
        .and_then(|values| values.get("whatsappAgentToken"))
        .and_then(Value::as_str)
        == Some(token);
    let next_offset = request.get("nextOffset").filter(|value| !value.is_null());
    let offset = if let Some(value) = next_offset {
        Some(value.clone())
    } else if same_key {
        earlier.and_then(|values| values.get("whatsappAgentOffset")).cloned()
    } else {
        None
    };
    let mut credentials = Map::new();
    credentials.insert(
        "whatsappAgentToken".to_string(),
        Value::String(token.to_string()),
    );
    credentials.insert(
        "whatsappAgentWorkspaceId".to_string(),
        Value::String(workspace_id.to_string()),
    );
    credentials.insert("chatTitle".to_string(), Value::String(name.to_string()));
    if let Some(value) = offset {
        credentials.insert(
            "whatsappAgentOffset".to_string(),
            Value::String(ms_offset_string(&value)),
        );
    }
    if let Some(owner) = earlier
        .and_then(|values| values.get("whatsappAgentOwnerId"))
        .filter(|value| ms_truthy(Some(value)))
    {
        credentials.insert("whatsappAgentOwnerId".to_string(), owner.clone());
    }
    let mut update = Map::new();
    update.insert("workspaceName".to_string(), Value::String(name.to_string()));
    update.insert("enabled".to_string(), Value::Bool(true));
    update.insert("lastErrorCode".to_string(), Value::Null);
    update.insert(
        "orchestratorAgentId".to_string(),
        Value::String(agent_id.to_string()),
    );
    let mut out = Map::new();
    out.insert("credentials".to_string(), Value::Object(credentials));
    out.insert("update".to_string(), Value::Object(update));
    Ok(Value::Object(out))
}

fn ms_op_whatsapp_agent_save(request: &Value) -> Result<Value, String> {
    let values = request.get("values").and_then(Value::as_object);
    let patch = request.get("patch").and_then(Value::as_object);
    let token_present = values
        .and_then(|record| record.get("whatsappAgentToken"))
        .is_some_and(|value| ms_truthy(Some(value)));
    let mut out = Map::new();
    if !token_present {
        out.insert("save".to_string(), Value::Bool(false));
        out.insert("values".to_string(), Value::Null);
        return Ok(Value::Object(out));
    }
    let mut next = values.cloned().unwrap_or_default();
    if let Some(patch) = patch {
        if let Some(offset) = patch.get("offset") {
            next.insert(
                "whatsappAgentOffset".to_string(),
                Value::String(ms_offset_string(offset)),
            );
        }
        if let Some(owner) = patch.get("ownerId").filter(|value| ms_truthy(Some(value))) {
            next.insert("whatsappAgentOwnerId".to_string(), owner.clone());
        }
    }
    out.insert("save".to_string(), Value::Bool(true));
    out.insert("values".to_string(), Value::Object(next));
    Ok(Value::Object(out))
}

fn ms_op_whatsapp_agent_target(request: &Value) -> Result<Value, String> {
    let token = ms_str(request, "token").unwrap_or("");
    let replace = request.get("replaceWorkspaceId").and_then(Value::as_str);
    let records = ms_arr(request, "records");
    let same_key = records
        .iter()
        .find(|record| record.get("token").and_then(Value::as_str) == Some(token))
        .and_then(|record| record.get("workspaceId").and_then(Value::as_str));
    let replaced = replace.and_then(|workspace| {
        records
            .iter()
            .find(|record| record.get("workspaceId").and_then(Value::as_str) == Some(workspace))
            .and_then(|record| record.get("workspaceId").and_then(Value::as_str))
    });
    let fallback = ms_str(request, "fallbackWorkspaceId").unwrap_or("");
    let workspace_id = same_key.or(replaced).unwrap_or(fallback);
    let mut out = Map::new();
    out.insert(
        "workspaceId".to_string(),
        Value::String(workspace_id.to_string()),
    );
    Ok(Value::Object(out))
}

fn ms_op_refusal_snapshot(request: &Value) -> Result<Value, String> {
    let missing = ms_str(request, "notFoundText").unwrap_or("");
    let no_account = format!(
        "OpenBot sent nothing: WhatsApp has no account for the number of this contact. Tell the user to open Marketplace, then Apps, then WhatsApp, and to check the number of this contact. {missing} When the number is not correct, the user must remove the contact and add it again."
    );
    let mut out = Map::new();
    out.insert(
        "whatsappRefusedCode".to_string(),
        request.get("whatsappRefusedCode").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "isError".to_string(),
        Value::Bool(ms_bool(request, "isError")),
    );
    out.insert(
        "message".to_string(),
        request.get("message").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "discordCode".to_string(),
        request.get("discordCode").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "telegramCode".to_string(),
        request.get("telegramCode").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "telegramMessage".to_string(),
        request.get("telegramMessage").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "apiCode".to_string(),
        request.get("apiCode").cloned().unwrap_or(Value::Null),
    );
    out.insert("noAccountText".to_string(), Value::String(no_account));
    Ok(Value::Object(out))
}

fn ms_op_telegram_not_ready_snapshot(request: &Value) -> Result<Value, String> {
    let mut out = Map::new();
    out.insert(
        "state".to_string(),
        request.get("state").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "failure".to_string(),
        request.get("failure").cloned().unwrap_or(Value::Null),
    );
    for key in [
        "relayUnavailableText",
        "serviceUnavailableText",
        "relayCertificateText",
        "relayUnreachableText",
    ] {
        out.insert(
            key.to_string(),
            Value::String(ms_str(request, key).unwrap_or("").to_string()),
        );
    }
    Ok(Value::Object(out))
}

fn ms_op_too_large_snapshot(request: &Value) -> Result<Value, String> {
    let mut out = Map::new();
    out.insert(
        "isError".to_string(),
        Value::Bool(ms_bool(request, "isError")),
    );
    out.insert(
        "code".to_string(),
        request.get("code").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "message".to_string(),
        Value::String(ms_str(request, "message").unwrap_or("").to_string()),
    );
    Ok(Value::Object(out))
}


fn ms_days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let adjusted = if month <= 2 { year - 1 } else { year };
    let era = if adjusted >= 0 { adjusted } else { adjusted - 399 } / 400;
    let year_of_era = adjusted - era * 400;
    let month_prime = (month + 9) % 12;
    let day_of_year = (153 * month_prime + 2) / 5 + day - 1;
    let day_of_era = year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year;
    era * 146_097 + day_of_era - 719_468
}

fn ms_parse_iso_seconds(text: &str) -> Option<f64> {
    let bytes = text.as_bytes();
    if bytes.len() < 20 {
        return None;
    }
    let digits = |start: usize, len: usize| -> Option<i64> {
        let part = text.get(start..start + len)?;
        if !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        part.parse::<i64>().ok()
    };
    if bytes[4] != b'-'
        || bytes[7] != b'-'
        || bytes[10] != b'T'
        || bytes[13] != b':'
        || bytes[16] != b':'
    {
        return None;
    }
    let year = digits(0, 4)?;
    let month = digits(5, 2)?;
    let day = digits(8, 2)?;
    let hour = digits(11, 2)?;
    let minute = digits(14, 2)?;
    let second = digits(17, 2)?;
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 24
        || minute > 59
        || second > 59
    {
        return None;
    }
    let mut index = 19;
    let mut millis: i64 = 0;
    if bytes.get(index) == Some(&b'.') {
        index += 1;
        let start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if index == start {
            return None;
        }
        let fraction = &text[start..(start + 3).min(index)];
        let mut padded = fraction.to_string();
        while padded.len() < 3 {
            padded.push('0');
        }
        millis = padded.parse::<i64>().ok()?;
    }
    let offset_seconds: i64 = match bytes.get(index) {
        Some(b'Z') => {
            index += 1;
            0
        }
        Some(b'+') | Some(b'-') => {
            let sign: i64 = if bytes[index] == b'-' { -1 } else { 1 };
            index += 1;
            let tz_hour = digits(index, 2)?;
            index += 2;
            let tz_minute = if bytes.get(index) == Some(&b':') {
                index += 1;
                digits(index, 2)?
            } else {
                digits(index, 2)?
            };
            index += 2;
            if tz_hour > 23 || tz_minute > 59 {
                return None;
            }
            sign * (tz_hour * 3_600 + tz_minute * 60)
        }
        _ => return None,
    };
    if index != bytes.len() {
        return None;
    }
    if hour == 24 && (minute != 0 || second != 0 || millis != 0) {
        return None;
    }
    let days = ms_days_from_civil(year, month, 1) + (day - 1);
    let seconds = days * 86_400 + hour * 3_600 + minute * 60 + second - offset_seconds;
    Some((seconds * 1_000 + millis) as f64 / 1_000.0)
}

fn ms_matches_history_filter(entry: &Map<String, Value>, filter: &Map<String, Value>) -> Result<bool, String> {
    let sent_at = entry
        .get("sentAt")
        .and_then(Value::as_str)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let author_name = entry
        .get("authorName")
        .and_then(Value::as_str)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let text = entry
        .get("text")
        .and_then(Value::as_str)
        .ok_or_else(|| "invalidRequest".to_string())?;
    if let Some(before) = filter
        .get("before")
        .and_then(Value::as_str)
        .filter(|item| !item.is_empty())
    {
        let sent = ms_parse_iso_seconds(sent_at).ok_or_else(|| "invalidRequest".to_string())?;
        let limit = ms_parse_iso_seconds(before).ok_or_else(|| "invalidRequest".to_string())?;
        if sent >= limit {
            return Ok(false);
        }
    }
    let haystack = format!("{author_name}\n{text}").to_lowercase();
    let query = filter.get("query").and_then(Value::as_str).unwrap_or("");
    for word in query.split_whitespace().take(8) {
        if !haystack.contains(&word.to_lowercase()) {
            return Ok(false);
        }
    }
    Ok(true)
}

fn ms_op_filter_recent(request: &Value) -> Result<Value, String> {
    let filter = ms_obj(request, "filter").cloned().unwrap_or_default();
    let limit = ms_num(request, "limit");
    let mut messages = Vec::new();
    for item in ms_arr(request, "messages") {
        let record = item.as_object().ok_or_else(|| "invalidRequest".to_string())?;
        if ms_matches_history_filter(record, &filter)? {
            messages.push(item.clone());
        }
    }
    let note = ms_str(request, "note").unwrap_or("");
    let searched = format!(
        "query and before searched only the newest {} messages.",
        limit as i64
    );
    let composed = if note.is_empty() {
        searched
    } else {
        format!("{note} {searched}")
    };
    let mut out = Map::new();
    out.insert("messages".to_string(), Value::Array(messages));
    out.insert("note".to_string(), Value::String(composed));
    Ok(Value::Object(out))
}

fn ms_op_deliver_final_error(request: &Value) -> Result<Value, String> {
    let refused = ms_bool(request, "refused");
    let partly_sent = ms_bool(request, "partlySent");
    let final_answer = ms_bool(request, "finalAnswer");
    let replaces_answer = ms_bool(request, "replacesAnswer");
    let quiet = ms_bool(request, "quiet");
    let failure_count = ms_num(request, "failureCount");
    let failed_text = ms_str(request, "failedText").unwrap_or("");
    let mut out = Map::new();
    if refused {
        let note = final_answer || replaces_answer;
        out.insert("action".to_string(), Value::String("forget".to_string()));
        out.insert("noteUndelivered".to_string(), Value::Bool(note));
        out.insert(
            "notePartly".to_string(),
            Value::Bool(final_answer && partly_sent),
        );
        out.insert("failures".to_string(), Value::Number(serde_json::Number::from(0)));
        out.insert("failedFinal".to_string(), Value::Null);
        return Ok(Value::Object(out));
    }
    if quiet && partly_sent {
        out.insert("action".to_string(), Value::String("forget".to_string()));
        out.insert("noteUndelivered".to_string(), Value::Bool(false));
        out.insert("notePartly".to_string(), Value::Bool(false));
        out.insert("failures".to_string(), Value::Number(serde_json::Number::from(0)));
        out.insert("failedFinal".to_string(), Value::Null);
        return Ok(Value::Object(out));
    }
    let failures = failure_count + 1.0;
    let failed_final = if final_answer {
        let mut final_map = Map::new();
        final_map.insert("answer".to_string(), Value::Bool(false));
        final_map.insert(
            "text".to_string(),
            Value::String(if quiet { String::new() } else { failed_text.to_string() }),
        );
        final_map.insert("reaction".to_string(), Value::Null);
        final_map.insert("replacesAnswer".to_string(), Value::Bool(true));
        Value::Object(final_map)
    } else {
        Value::Null
    };
    let action = if failures < 5.0 {
        "settle"
    } else {
        "forgetCurrent"
    };
    out.insert("action".to_string(), Value::String(action.to_string()));
    out.insert("noteUndelivered".to_string(), Value::Bool(false));
    out.insert("notePartly".to_string(), Value::Bool(false));
    let failures_value = serde_json::Number::from_f64(failures)
        .map(Value::Number)
        .unwrap_or(Value::Null);
    out.insert("failures".to_string(), failures_value);
    out.insert("failedFinal".to_string(), failed_final);
    Ok(Value::Object(out))
}


fn ms_op_outbound_send(request: &Value) -> Result<Value, String> {
    let platform = ms_str(request, "platform").unwrap_or("");
    let identity = request.get("identity").and_then(Value::as_object);
    let record_platform = ms_str(request, "recordPlatform").unwrap_or("");
    let has_add_emoji = ms_bool(request, "hasAddEmoji");
    let mut out = Map::new();
    let Some(identity) = identity.filter(|_| record_platform == platform && has_add_emoji) else {
        out.insert("failure".to_string(), Value::String("not-running".to_string()));
        return Ok(Value::Object(out));
    };
    let send = request.get("send").and_then(Value::as_object).cloned().unwrap_or_default();
    let action = send.get("action").and_then(Value::as_str).unwrap_or("");
    let workspace_id = identity
        .get("workspaceId")
        .and_then(Value::as_str)
        .unwrap_or("");
    let channel_id = if platform == "telegram" {
        workspace_id.to_string()
    } else {
        send.get("channelId")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    if action == "react" {
        let mut target = Map::new();
        target.insert(
            "platformChannelId".to_string(),
            Value::String(channel_id),
        );
        target.insert("replyThreadId".to_string(), Value::Null);
        out.insert("react".to_string(), Value::Bool(true));
        out.insert("target".to_string(), Value::Object(target));
        return Ok(Value::Object(out));
    }
    let reply_thread_id = match platform {
        "discord" => {
            if action == "reply" {
                send.get("messageId").cloned().unwrap_or(Value::Null)
            } else {
                Value::Null
            }
        }
        "telegram" => {
            if action == "reply" {
                let thread_key = send.get("threadKey").and_then(Value::as_str).unwrap_or("");
                let message_id = send.get("messageId").and_then(Value::as_str).unwrap_or("");
                Value::String(format!("{thread_key}:{message_id}"))
            } else {
                Value::Null
            }
        }
        _ => {
            if action == "reply" {
                send.get("threadId").cloned().unwrap_or(Value::Null)
            } else {
                Value::Null
            }
        }
    };
    let mut target = Map::new();
    target.insert(
        "platformChannelId".to_string(),
        Value::String(channel_id),
    );
    target.insert("replyThreadId".to_string(), reply_thread_id);
    out.insert("react".to_string(), Value::Bool(false));
    out.insert("target".to_string(), Value::Object(target));
    Ok(Value::Object(out))
}

fn ms_op_action_decision(request: &Value) -> Result<Value, String> {
    let action_type = ms_str(request, "type").unwrap_or("");
    let connection_id = ms_str(request, "connectionId").unwrap_or("");
    let actor_id = ms_str(request, "actorId").unwrap_or("");
    let stop = request.get("stop").and_then(Value::as_object);
    let pending = request.get("pending").and_then(Value::as_object);
    let mut out = Map::new();
    if action_type == "stop" {
        let Some(stop) = stop.filter(|item| {
            item.get("connectionId").and_then(Value::as_str) == Some(connection_id)
        }) else {
            out.insert("action".to_string(), Value::String("none".to_string()));
            return Ok(Value::Object(out));
        };
        let author = stop
            .get("authorId")
            .and_then(Value::as_str)
            .unwrap_or("");
        if actor_id != author {
            out.insert("action".to_string(), Value::String("stopOther".to_string()));
            out.insert("userId".to_string(), Value::String(author.to_string()));
            return Ok(Value::Object(out));
        }
        out.insert("action".to_string(), Value::String("stopThread".to_string()));
        out.insert(
            "linkId".to_string(),
            stop.get("linkId").cloned().unwrap_or(Value::Null),
        );
        out.insert("authorId".to_string(), Value::String(author.to_string()));
        return Ok(Value::Object(out));
    }
    let Some(pending) = pending.filter(|item| {
        item.get("connectionId").and_then(Value::as_str) == Some(connection_id)
    }) else {
        out.insert("action".to_string(), Value::String("inactive".to_string()));
        return Ok(Value::Object(out));
    };
    let allowed = pending
        .get("allowedUserId")
        .and_then(Value::as_str)
        .filter(|value| !value.is_empty());
    if allowed != Some(actor_id) {
        out.insert("action".to_string(), Value::String("approvalOther".to_string()));
        out.insert(
            "userId".to_string(),
            allowed
                .map(|value| Value::String(value.to_string()))
                .unwrap_or(Value::Null),
        );
        return Ok(Value::Object(out));
    }
    out.insert("action".to_string(), Value::String("respond".to_string()));
    Ok(Value::Object(out))
}


fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("");
    match op {
        "requireConnectionDecision" => ms_op_require_connection_decision(&request),
        "delegatedStatus" => ms_op_delegated_status(&request),
        "summaryState" => ms_op_summary_state(&request),
        "messagingCatalogParameters" => ms_op_messaging_catalog_parameters(&request),
        "connectionSummary" => ms_op_connection_summary(&request),
        "connectionStopReason" => ms_op_connection_stop_reason(&request),
        "finalPost" => ms_op_final_post(&request),
        "receiveGate" => ms_op_receive_gate(&request),
        "receiveRoute" => ms_op_receive_route(&request),
        "receivePayload" => ms_op_receive_payload(&request),
        "outboundPrecheck" => ms_op_outbound_precheck(&request),
        "outboundUploadDone" => ms_op_outbound_upload_done(&request),
        "outboundCaption" => ms_op_outbound_caption(&request),
        "outboundPosted" => ms_op_outbound_posted(&request),
        "outboundPostFailure" => ms_op_outbound_post_failure(&request),
        "outboundFinish" => ms_op_outbound_finish(&request),
        "refusalNoAccount" => ms_op_refusal_no_account(&request),
        "placesNote" => ms_op_places_note(&request),
        "receiveWorkflow" => ms_op_receive_workflow(&request),
        "receiveFileSelection" => ms_op_receive_file_selection(&request),
        "approvalPending" => ms_op_approval_pending(&request),
        "progressBody" => ms_op_progress_body(&request),
        "startedBody" => ms_op_started_body(&request),
        "completeConnection" => ms_op_complete_connection(&request),
        "linkTelegram" => ms_op_link_telegram(&request),
        "whatsAppAgentLink" => ms_op_whatsapp_agent_link(&request),
        "whatsAppAgentSave" => ms_op_whatsapp_agent_save(&request),
        "whatsAppAgentTarget" => ms_op_whatsapp_agent_target(&request),
        "refusalSnapshot" => ms_op_refusal_snapshot(&request),
        "telegramNotReadySnapshot" => ms_op_telegram_not_ready_snapshot(&request),
        "tooLargeSnapshot" => ms_op_too_large_snapshot(&request),
        "filterRecent" => ms_op_filter_recent(&request),
        "deliverFinalError" => ms_op_deliver_final_error(&request),
        "outboundSend" => ms_op_outbound_send(&request),
        "actionDecision" => ms_op_action_decision(&request),
        _ => Err("invalidRequest".to_string()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_messaging_service_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_messaging_service_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
