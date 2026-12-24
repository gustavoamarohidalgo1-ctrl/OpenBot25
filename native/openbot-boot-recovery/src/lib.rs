use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn br_op_chain_entries(request: &Value) -> Result<Value, String> {
    let entries = request.get("entries").and_then(Value::as_array).cloned().unwrap_or_default();
    let rendered: Vec<Value> = entries
        .iter()
        .map(|entry| {
            let mut out = Map::new();
            out.insert(
                "lineTooLong".to_string(),
                Value::Bool(entry.get("lineTooLong") == Some(&Value::Bool(true))),
            );
            out.insert(
                "codexMissing".to_string(),
                Value::Bool(entry.get("codexMissing") == Some(&Value::Bool(true))),
            );
            out.insert(
                "missingPi".to_string(),
                Value::Bool(entry.get("missingPi") == Some(&Value::Bool(true))),
            );
            Value::Object(out)
        })
        .collect();
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Array(rendered));
    Ok(Value::Object(result))
}

fn br_op_thread_context_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let kind = record.get("kind").and_then(Value::as_str).unwrap_or("");
    let skip = !flag("agentFound") || flag("sameThread");
    let action = if skip {
        "skip"
    } else if kind == "execution" {
        if flag("hasChannel") {
            "registerChannel"
        } else {
            "registerExecution"
        }
    } else {
        "registerTask"
    };
    let mut out = Map::new();
    out.insert("action".to_string(), Value::String(action.to_string()));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn br_op_refresh_publish_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let publish = !flag("livePresent") || flag("signatureChanged");
    let mut out = Map::new();
    out.insert("publish".to_string(), Value::Bool(publish));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn js_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(flag) => *flag,
        Value::Number(number) => number.as_f64().is_some_and(|value| value != 0.0 && !value.is_nan()),
        Value::String(text) => !text.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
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

fn br_op_threads_plan(request: &Value) -> Result<Value, String> {
    let agents = request.get("agents").and_then(Value::as_array).ok_or_else(invalid)?;
    let execution = request.get("executionThreads").and_then(Value::as_array);
    let task = request.get("taskThreads").and_then(Value::as_array);
    let mut entries = agents.clone();
    let mut actions: Vec<Value> = Vec::new();
    let contexts = [("execution", execution), ("task", task)];
    for (kind, list) in contexts {
        let Some(contexts) = list else {
            continue;
        };
        for context in contexts {
            let Some(record) = context.as_object() else {
                return Err(invalid());
            };
            let id = record.get("id");
            let thread_id = record.get("threadId");
            let found = agents
                .iter()
                .find(|agent| agent.get("id") == id)
                .and_then(Value::as_object);
            let agent = agents
                .iter()
                .find(|agent| agent.get("id") == id && agent.is_object())
                .cloned();
            let same_thread = found.is_some_and(|item| item.get("threadId") == thread_id);
            let has_channel = kind == "execution" && record.get("channelId").is_some_and(js_truthy);
            let action = if found.is_none() || same_thread {
                "skip"
            } else if kind == "execution" {
                if has_channel {
                    "registerChannel"
                } else {
                    "registerExecution"
                }
            } else {
                "registerTask"
            };
            if action == "skip" {
                continue;
            }
            let mut action_record = Map::new();
            action_record.insert("action".to_string(), Value::String(action.to_string()));
            action_record.insert("id".to_string(), id.cloned().unwrap_or(Value::Null));
            action_record.insert("threadId".to_string(), thread_id.cloned().unwrap_or(Value::Null));
            action_record.insert("channelId".to_string(), record.get("channelId").cloned().unwrap_or(Value::Null));
            actions.push(Value::Object(action_record));
            if let Some(mut agent_map) = agent.and_then(|value| value.as_object().cloned()) {
                agent_map.insert("threadId".to_string(), thread_id.cloned().unwrap_or(Value::Null));
                entries.push(Value::Object(agent_map));
            }
        }
    }
    let mut result = Map::new();
    result.insert("entries".to_string(), Value::Array(entries));
    result.insert("actions".to_string(), Value::Array(actions));
    Ok(Value::Object(result))
}

fn br_op_recover_messages(request: &Value) -> Result<Value, String> {
    let messages = request.get("messages").and_then(Value::as_array).ok_or_else(invalid)?;
    let turn_id = request.get("turnId");
    let turn_active = turn_id.is_some_and(js_truthy);
    let uncertain_detail = request
        .get("uncertainDetail")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let mut changed_messages: Vec<Value> = Vec::with_capacity(messages.len());
    let mut payment_lost_flags: Vec<Value> = Vec::with_capacity(messages.len());
    let mut mark_interrupted_flags: Vec<Value> = Vec::with_capacity(messages.len());
    let mut included_flags: Vec<Value> = Vec::with_capacity(messages.len());
    for message in messages {
        let mut changed = message.clone();
        let mut payment_lost = false;
        let mut mark_interrupted = false;
        if let Some(object) = changed.as_object_mut() {
            let resolution_null = object
                .get("questionPrompt")
                .and_then(Value::as_object)
                .is_some_and(|prompt| matches!(prompt.get("resolution"), Some(Value::Null)));
            if resolution_null {
                if let Some(Value::Object(prompt)) = object.get_mut("questionPrompt") {
                    let mut resolution = Map::new();
                    resolution.insert("status".to_string(), Value::String("expired".to_string()));
                    prompt.insert("resolution".to_string(), Value::Object(resolution));
                }
                let pending = object
                    .get("uiBlock")
                    .and_then(Value::as_object)
                    .and_then(|block| block.get("state"))
                    .and_then(Value::as_object)
                    .and_then(|state| state.get("status"))
                    .and_then(Value::as_str)
                    == Some("pending");
                if pending
                    && let Some(Value::Object(block)) = object.get_mut("uiBlock")
                {
                    let mut state = Map::new();
                    state.insert("status".to_string(), Value::String("expired".to_string()));
                    block.insert("state".to_string(), Value::Object(state));
                }
            }
            let sending = object
                .get("nearPayment")
                .and_then(Value::as_object)
                .and_then(|payment| payment.get("state"))
                .and_then(Value::as_str)
                == Some("sending");
            if sending {
                payment_lost = true;
                if let Some(Value::Object(payment)) = object.get_mut("nearPayment") {
                    payment.insert("state".to_string(), Value::String("uncertain".to_string()));
                    payment.insert(
                        "detail".to_string(),
                        Value::String(uncertain_detail.clone()),
                    );
                }
            }
            if turn_active
                && object.get("turnId") == turn_id
                && object.get("status").and_then(Value::as_str) == Some("streaming")
            {
                object.insert("status".to_string(), Value::String("interrupted".to_string()));
                mark_interrupted = true;
            }
            let resolution_expired = object
                .get("questionPrompt")
                .and_then(|prompt| prompt.get("resolution"))
                .and_then(|resolution| resolution.get("status"))
                .and_then(Value::as_str)
                == Some("expired");
            let status_interrupted = object.get("status").and_then(Value::as_str) == Some("interrupted");
            included_flags.push(Value::Bool(payment_lost || resolution_expired || status_interrupted));
        } else {
            included_flags.push(Value::Bool(false));
        }
        payment_lost_flags.push(Value::Bool(payment_lost));
        mark_interrupted_flags.push(Value::Bool(mark_interrupted));
        changed_messages.push(changed);
    }
    let mut result = Map::new();
    result.insert("messages".to_string(), Value::Array(changed_messages));
    result.insert("paymentLost".to_string(), Value::Array(payment_lost_flags));
    result.insert("markInterrupted".to_string(), Value::Array(mark_interrupted_flags));
    result.insert("included".to_string(), Value::Array(included_flags));
    Ok(Value::Object(result))
}

fn br_op_reconcile_cut(request: &Value) -> Result<Value, String> {
    let terminal = request
        .get("recovered")
        .and_then(|recovered| recovered.get("terminal"))
        .and_then(Value::as_str)
        .unwrap_or("");
    let target = request.get("target");
    let streaming = target
        .and_then(|target| target.get("streaming"))
        .and_then(Value::as_array);
    let cut = terminal == "interrupted"
        && streaming.is_some_and(|messages| {
            messages.iter().any(|message| {
                message.get("author").and_then(Value::as_str) == Some("assistant")
                    && message
                        .get("text")
                        .and_then(Value::as_str)
                        .is_some_and(|text| text.chars().any(|ch| !is_js_space(ch)))
            })
        });
    let target_object = target.and_then(Value::as_object);
    let same_thread = target_object.is_some_and(|target| {
        let agent_thread = target
            .get("agent")
            .and_then(Value::as_object)
            .and_then(|agent| agent.get("threadId"));
        target.get("threadId") == agent_thread
    });
    let has_turn = target_object
        .and_then(|target| target.get("turnId"))
        .is_some_and(js_truthy);
    let stopped_candidate = !cut && terminal == "interrupted" && has_turn && same_thread;
    let mut result = Map::new();
    result.insert("cut".to_string(), Value::Bool(cut));
    result.insert("stoppedCandidate".to_string(), Value::Bool(stopped_candidate));
    Ok(Value::Object(result))
}

fn br_op_delivery_ids(request: &Value) -> Result<Value, String> {
    let delivery_id = request
        .get("deliveryId")
        .and_then(Value::as_str)
        .ok_or_else(invalid)?;
    let ended = request.get("ended").and_then(Value::as_bool).unwrap_or(false);
    let target_turn = request.get("targetTurnId");
    let mut ids: Vec<String> = vec![delivery_id.to_string()];
    let push = |ids: &mut Vec<String>, id: &str| {
        if !ids.iter().any(|seen| seen == id) {
            ids.push(id.to_string());
        }
    };
    if ended && target_turn.is_some_and(js_truthy) {
        if let Some(list) = request.get("turnDeliveryIds").and_then(Value::as_array) {
            for item in list {
                if let Some(id) = item.as_str() {
                    push(&mut ids, id);
                }
            }
        }
        if let Some(batch) = request.get("batch").and_then(Value::as_array) {
            for entry in batch {
                let status = entry.get("status").and_then(Value::as_str);
                if (status == Some("starting") || status == Some("running"))
                    && let Some(id) = entry.get("id").and_then(Value::as_str)
                {
                    push(&mut ids, id);
                }
            }
        }
    }
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        Value::Array(ids.into_iter().map(Value::String).collect()),
    );
    Ok(Value::Object(result))
}

fn br_op_reconcile_terminal(request: &Value) -> Result<Value, String> {
    let recovered = request.get("recovered").and_then(Value::as_object);
    let cut = request.get("cut").and_then(Value::as_bool).unwrap_or(false);
    let has_continuation = request
        .get("hasContinuation")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let stopped = request.get("stopped").and_then(Value::as_bool).unwrap_or(false);
    let mut result = Map::new();
    if cut && !has_continuation {
        result.insert("terminal".to_string(), Value::String("failed".to_string()));
        result.insert("reasonKind".to_string(), Value::String("answerCutOff".to_string()));
        result.insert("reason".to_string(), Value::Null);
    } else if stopped {
        result.insert("terminal".to_string(), Value::String("failed".to_string()));
        result.insert("reasonKind".to_string(), Value::String("stopped".to_string()));
        result.insert("reason".to_string(), Value::Null);
    } else {
        result.insert(
            "terminal".to_string(),
            recovered
                .and_then(|item| item.get("terminal"))
                .cloned()
                .unwrap_or(Value::String("interrupted".to_string())),
        );
        result.insert("reasonKind".to_string(), Value::String("recovered".to_string()));
        result.insert(
            "reason".to_string(),
            recovered
                .and_then(|item| item.get("reason"))
                .cloned()
                .unwrap_or(Value::Null),
        );
    }
    Ok(Value::Object(result))
}

fn br_op_reconcile_messages(request: &Value) -> Result<Value, String> {
    let streaming = request.get("streaming").and_then(Value::as_array).ok_or_else(invalid)?;
    let terminal = request.get("terminal").and_then(Value::as_str).ok_or_else(invalid)?;
    let streaming_count = streaming.len();
    let mut changed_messages: Vec<Value> = Vec::with_capacity(streaming.len() + 1);
    for message in streaming {
        let mut changed = message.clone();
        if let Some(object) = changed.as_object_mut() {
            object.insert("status".to_string(), Value::String(terminal.to_string()));
        }
        changed_messages.push(changed);
    }
    let continuation_line = match request.get("continuation").and_then(Value::as_object) {
        Some(continuation) => {
            let mut line = Map::new();
            line.insert(
                "id".to_string(),
                continuation.get("id").cloned().unwrap_or(Value::Null),
            );
            line.insert("author".to_string(), Value::String("system".to_string()));
            line.insert("source".to_string(), Value::String("system".to_string()));
            line.insert("status".to_string(), Value::String("completed".to_string()));
            line.insert(
                "createdAt".to_string(),
                continuation.get("createdAt").cloned().unwrap_or(Value::Null),
            );
            line.insert(
                "itemType".to_string(),
                continuation.get("itemType").cloned().unwrap_or(Value::Null),
            );
            line.insert(
                "text".to_string(),
                continuation.get("text").cloned().unwrap_or(Value::Null),
            );
            let value = Value::Object(line);
            changed_messages.push(value.clone());
            value
        }
        None => Value::Null,
    };
    let mut result = Map::new();
    result.insert("changedMessages".to_string(), Value::Array(changed_messages));
    result.insert("continuationLine".to_string(), continuation_line);
    result.insert("streamingCount".to_string(), Value::from(streaming_count as u64));
    Ok(Value::Object(result))
}

fn br_op_backfill_wait_plan(request: &Value) -> Result<Value, String> {
    let failed = request.get("failed").and_then(Value::as_bool).unwrap_or(false);
    let ready = request.get("ready").and_then(Value::as_bool).unwrap_or(false);
    let retry_ms = request.get("retryMs").and_then(Value::as_f64).unwrap_or(1_000.0);
    let elapsed_ms = request.get("elapsedMs").and_then(Value::as_f64).unwrap_or(0.0);
    let (wait_ms, next_retry_ms) = if failed {
        (retry_ms, (retry_ms * 2.0).min(300_000.0))
    } else if !ready {
        (elapsed_ms.ceil().max(25.0), 1_000.0)
    } else {
        (0.0, 1_000.0)
    };
    let mut result = Map::new();
    result.insert("waitMs".to_string(), Value::from(wait_ms));
    result.insert("nextRetryMs".to_string(), Value::from(next_retry_ms));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "refreshPublishDecision" => br_op_refresh_publish_decision(&request),
        "threadContextDecision" => br_op_thread_context_decision(&request),
        "threadsPlan" => br_op_threads_plan(&request),
        "recoverMessages" => br_op_recover_messages(&request),
        "reconcileCut" => br_op_reconcile_cut(&request),
        "deliveryIds" => br_op_delivery_ids(&request),
        "reconcileTerminal" => br_op_reconcile_terminal(&request),
        "reconcileMessages" => br_op_reconcile_messages(&request),
        "backfillWaitPlan" => br_op_backfill_wait_plan(&request),
        "chainEntries" => br_op_chain_entries(&request),
        "chainHasUnreadable" => {
            let entries = request.get("entries").and_then(Value::as_array).ok_or_else(invalid)?;
            let value = entries.iter().any(|entry| {
                entry.get("lineTooLong").and_then(Value::as_bool) == Some(true)
                    || entry.get("codexMissing").and_then(Value::as_bool) == Some(true)
                    || entry.get("missingPi").and_then(Value::as_bool) == Some(true)
            });
            bool_result(value)
        }
        "chainHasMissing" => {
            let entries = request.get("entries").and_then(Value::as_array).ok_or_else(invalid)?;
            let value = entries.iter().any(|entry| {
                entry.get("codexMissing").and_then(Value::as_bool) == Some(true)
                    || entry.get("missingPi").and_then(Value::as_bool) == Some(true)
            });
            bool_result(value)
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_boot_recovery_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_boot_recovery_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
        Err(_) => serde_json::json!({ "ok": false, "code": "internal".to_string() }).to_string(),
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
