use serde_json::{Map, Value, json};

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
    input.get(key).and_then(Value::as_bool) == Some(true)
}

fn number(input: &Map<String, Value>, key: &str) -> Option<f64> {
    input.get(key).and_then(Value::as_f64)
}

fn json_flag(value: Option<&Value>, key: &str) -> bool {
    value
        .and_then(Value::as_object)
        .and_then(|record| record.get(key))
        .and_then(Value::as_bool)
        == Some(true)
}

fn json_string(value: Option<&Value>, key: &str) -> Option<String> {
    value
        .and_then(Value::as_object)
        .and_then(|record| record.get(key))
        .and_then(Value::as_str)
        .map(str::to_string)
}

fn state_call(instance: u64, op: &str, mut fields: Map<String, Value>) -> Result<Value, String> {
    fields.insert(
        "op".to_string(),
        Value::String(format!("turnLifecycleState.{op}")),
    );
    fields.insert("instance".to_string(), Value::from(instance));
    let result = crate::turn_lifecycle_state::run(Value::Object(fields))?;
    Ok(result.get("value").cloned().unwrap_or(Value::Null))
}

fn flow_call(instance: u64, op: &str, mut fields: Map<String, Value>) -> Result<Value, String> {
    fields.insert(
        "op".to_string(),
        Value::String(format!("turnLifecycleFlow.{op}")),
    );
    fields.insert("instance".to_string(), Value::from(instance));
    let result = crate::turn_lifecycle_flow::run(Value::Object(fields))?;
    Ok(result.get("value").cloned().unwrap_or(Value::Null))
}

fn state_u64(input: &Map<String, Value>, key: &str) -> Result<u64, String> {
    input.get(key).and_then(Value::as_u64).ok_or_else(invalid)
}

fn state_get(instance: u64, bucket: &str, key: &str) -> Result<Value, String> {
    let mut fields = Map::new();
    fields.insert("bucket".to_string(), Value::String(bucket.to_string()));
    fields.insert("key".to_string(), Value::String(key.to_string()));
    state_call(instance, "mapGet", fields)
}

fn state_has(instance: u64, bucket: &str, key: &str) -> Result<bool, String> {
    let mut fields = Map::new();
    fields.insert("bucket".to_string(), Value::String(bucket.to_string()));
    fields.insert("key".to_string(), Value::String(key.to_string()));
    Ok(state_call(instance, "mapHas", fields)?.as_bool() == Some(true))
}

fn state_set(instance: u64, bucket: &str, key: &str, value: Value) -> Result<(), String> {
    let mut fields = Map::new();
    fields.insert("bucket".to_string(), Value::String(bucket.to_string()));
    fields.insert("key".to_string(), Value::String(key.to_string()));
    fields.insert("value".to_string(), value);
    state_call(instance, "mapSet", fields)?;
    Ok(())
}

fn state_delete(instance: u64, bucket: &str, key: &str) -> Result<(), String> {
    let mut fields = Map::new();
    fields.insert("bucket".to_string(), Value::String(bucket.to_string()));
    fields.insert("key".to_string(), Value::String(key.to_string()));
    state_call(instance, "mapDelete", fields)?;
    Ok(())
}

fn set_has(instance: u64, bucket: &str, key: &str) -> Result<bool, String> {
    let mut fields = Map::new();
    fields.insert("bucket".to_string(), Value::String(bucket.to_string()));
    fields.insert("key".to_string(), Value::String(key.to_string()));
    Ok(state_call(instance, "setHas", fields)?.as_bool() == Some(true))
}

fn set_add(instance: u64, bucket: &str, key: &str) -> Result<(), String> {
    let mut fields = Map::new();
    fields.insert("bucket".to_string(), Value::String(bucket.to_string()));
    fields.insert("key".to_string(), Value::String(key.to_string()));
    state_call(instance, "setAdd", fields)?;
    Ok(())
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn contains_phrase_ci(text: &str, phrase: &str) -> bool {
    let haystack: Vec<char> = text.to_lowercase().chars().collect();
    let needle: Vec<char> = phrase.to_lowercase().chars().collect();
    if needle.is_empty() || needle.len() > haystack.len() {
        return false;
    }
    for start in 0..=(haystack.len() - needle.len()) {
        if haystack[start..start + needle.len()] != needle[..] {
            continue;
        }
        let left_ok = start == 0 || !is_word_char(haystack[start - 1]);
        let end = start + needle.len();
        let right_ok = end == haystack.len() || !is_word_char(haystack[end]);
        if left_ok && right_ok {
            return true;
        }
    }
    false
}

fn provider_diagnostics_classify2(message: &str) -> Result<Value, String> {
    let result = crate::provider_diagnostics::run(json!({
        "op": "providerDiagnostics.classify2",
        "message": message,
    }))?;
    Ok(result.get("value").cloned().unwrap_or(Value::Null))
}

fn provider_reset_delay(message: &str, now: f64) -> Result<Value, String> {
    let result = crate::provider_diagnostics::run(json!({
        "op": "providerDiagnostics.resetDelay",
        "message": message,
        "nowMs": now.trunc() as i64,
    }))?;
    Ok(result.get("value").cloned().unwrap_or(Value::Null))
}

fn provider_gemini_license_refused(message: &str, license_text: &str) -> Result<bool, String> {
    let result = crate::provider_diagnostics::run(json!({
        "op": "providerDiagnostics.geminiLicenseRefused",
        "message": message,
        "licenseText": license_text,
    }))?;
    Ok(result.get("value").and_then(Value::as_bool) == Some(true))
}

fn codex_flags(
    message: &str,
    provider: Option<&str>,
    error_info: Option<&str>,
) -> Result<Value, String> {
    let result = crate::thread_items::run(json!({
        "op": "threadItems.codexFlags",
        "shape": {
            "isAppServer": false,
            "code": null,
            "message": message,
            "dataType": null,
            "provider": provider,
            "errorInfo": error_info,
        },
    }))?;
    Ok(result.get("value").cloned().unwrap_or(Value::Null))
}

fn memory_drain_gate(input: &Map<String, Value>) -> Result<Value, String> {
    let level = text_field(input, "level")?;
    Ok(Value::Bool(level == "ok"))
}

fn memory_told_decision(input: &Map<String, Value>) -> Result<Value, String> {
    let already_told = input
        .get("alreadyTold")
        .and_then(Value::as_bool)
        .ok_or_else(invalid)?;
    Ok(Value::Bool(!already_told))
}

fn optional_finite(input: &Map<String, Value>, key: &str) -> Result<Option<f64>, String> {
    match input.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_f64()
            .filter(|number| number.is_finite())
            .map(Some)
            .ok_or_else(invalid),
    }
}

fn memory_turn_limit(input: &Map<String, Value>) -> Result<Value, String> {
    let chosen_kind = text_field(input, "chosenKind")?;
    if chosen_kind != "unlimited" && chosen_kind != "number" && chosen_kind != "none" {
        return Err(invalid());
    }
    let chosen_value = optional_finite(input, "chosenValue")?;
    let memory_limit = optional_finite(input, "memoryLimit")?;
    let limit = if chosen_kind == "unlimited" {
        None
    } else {
        chosen_value.or(memory_limit)
    };
    Ok(limit.map(Value::from).unwrap_or(Value::Null))
}

fn non_negative_integer(input: &Map<String, Value>, key: &str) -> Result<f64, String> {
    let value = number(input, key).ok_or_else(invalid)?;
    if !value.is_finite() || value.fract() != 0.0 || value < 0.0 {
        return Err(invalid());
    }
    Ok(value)
}

fn memory_sampled_plan(input: &Map<String, Value>) -> Result<Value, String> {
    let level = text_field(input, "level")?;
    let critical_released = input
        .get("criticalReleased")
        .and_then(Value::as_bool)
        .ok_or_else(invalid)?;
    let releasing = input
        .get("releasing")
        .and_then(Value::as_bool)
        .ok_or_else(invalid)?;
    let told_count = non_negative_integer(input, "toldCount")?;
    let critical = level == "critical" && !critical_released;
    let release_quiet = !releasing && level != "ok";
    let release_idle = release_quiet && (critical || told_count > 0.0);
    Ok(json!({
        "critical": critical,
        "releaseQuiet": release_quiet,
        "releaseIdle": release_idle,
        "resetReleaseFailed": level == "ok",
        "clearTold": level == "ok" && told_count > 0.0,
    }))
}

fn memory_notice_suppressed(input: &Map<String, Value>) -> Result<Value, String> {
    let release_failed = input
        .get("releaseFailed")
        .and_then(Value::as_bool)
        .ok_or_else(invalid)?;
    let critical = input
        .get("critical")
        .and_then(Value::as_bool)
        .ok_or_else(invalid)?;
    Ok(Value::Bool(release_failed && !critical))
}

fn error_notification(input: &Map<String, Value>) -> Result<Value, String> {
    let state = state_u64(input, "state")?;
    let method = optional_text(input, "method").unwrap_or("");
    let provider = optional_text(input, "provider").unwrap_or("");
    let cause = optional_text(input, "causeCode").unwrap_or("");
    let params = input.get("params");
    let error_value = params.and_then(|value| value.get("error"));
    let message = json_string(params, "message")
        .or_else(|| json_string(error_value, "message"))
        .unwrap_or_default();
    let error_info = json_string(error_value, "codexErrorInfo");
    let error_turn = json_string(params, "turnId");
    let turn_present = error_turn.is_some();
    let turn_truthy = error_turn.as_deref().is_some_and(|value| !value.is_empty());
    let id = error_turn.clone().unwrap_or_default();
    let agent = optional_text(input, "agentId");
    let agent_truthy = agent.is_some_and(|value| !value.is_empty());
    let thread = optional_text(input, "threadId");
    let thread_truthy = thread.is_some_and(|value| !value.is_empty());
    let running = flag(input, "runningHas");
    let limited_has = if error_turn.is_some() {
        state_has(state, "limitedTurns", &id)?
    } else {
        false
    };
    let now = number(input, "now").unwrap_or(0.0);
    let diagnostics = provider_diagnostics_classify2(&message)?;
    let diag = |key: &str| diagnostics.get(key).and_then(Value::as_bool) == Some(true);
    let error_empty = method == "error" && cause == "empty_answer";
    let account_settings_failure =
        method == "error" && provider == "codex" && diag("codexAccountSettings");
    let answer_cut_off = flag(input, "answerCutOff");
    let usage_limit_diagnostic = diag("usageLimit");
    let plan_limit_diagnostic = diag("planLimit");
    let balance_diagnostic = diag("balance");
    let workspace_credits = diag("workspaceCredits");
    let plan_limit_candidate = plan_limit_diagnostic
        || (error_info.as_deref() == Some("usageLimitExceeded") && !balance_diagnostic);
    let warning_flags = if method == "warning" {
        codex_flags(&message, Some(""), Some(""))?
    } else {
        Value::Null
    };
    let non_actionable_warning = method == "warning"
        && (warning_flags.get("warning").and_then(Value::as_bool) == Some(true)
            || (provider == "codex"
                && warning_flags
                    .get("liveSearchFallback")
                    .and_then(Value::as_bool)
                    == Some(true)));
    let context_overflow = method == "error"
        && error_turn.as_deref().is_some_and(|value| !value.is_empty())
        && running
        && codex_flags(&message, Some(provider), error_info.as_deref())?
            .get("contextOverflow")
            .and_then(Value::as_bool)
            == Some(true);
    let refused_session = flag(input, "refusedSession");
    let refused_gemini = provider == "antigravity"
        && contains_phrase_ci(&message, "request had invalid authentication credentials");
    let gemini_license = if provider == "antigravity" {
        let license_text = optional_text(input, "licenseText").unwrap_or("");
        provider_gemini_license_refused(&message, license_text)?
    } else {
        false
    };
    let reset_delay = if plan_limit_candidate
        && method == "error"
        && error_turn.as_deref().is_some_and(|value| !value.is_empty())
        && running
    {
        if flag(input, "reportsUsage") && provider != "antigravity" {
            None
        } else {
            Some(provider_reset_delay(&message, now)?)
        }
    } else {
        None
    };
    let shown_message = if account_settings_failure {
        optional_text(input, "accountSettingsText")
            .unwrap_or("")
            .to_string()
    } else {
        message.clone()
    };
    let mut out = Map::new();
    out.insert("action".to_string(), Value::String(String::new()));
    out.insert("log".to_string(), Value::Null);
    out.insert("accountSettingsLog".to_string(), Value::Bool(false));
    out.insert("setTurnError".to_string(), Value::Bool(false));
    out.insert("addFreshSession".to_string(), Value::Bool(false));
    out.insert("safetyBlocked".to_string(), Value::Bool(false));
    out.insert("setLimitedBackup".to_string(), Value::Bool(false));
    out.insert("setLimitedPlan".to_string(), Value::Bool(false));
    out.insert("usageMarkFailed".to_string(), Value::Bool(false));
    out.insert("usageFailover".to_string(), Value::Bool(false));
    out.insert("usageEmitError".to_string(), Value::Bool(false));
    out.insert("poolMarkFailed".to_string(), Value::Bool(false));
    out.insert("retryAttempts".to_string(), Value::Null);
    out.insert("openBotStop".to_string(), Value::Null);
    out.insert("limitedPlanValue".to_string(), Value::Null);
    out.insert("usageTaskId".to_string(), Value::Null);
    out.insert(
        "accountSettingsFailure".to_string(),
        Value::Bool(account_settings_failure),
    );
    out.insert("capacityMessage".to_string(), Value::Null);
    let finish = |out: &mut Map<String, Value>, action: &str| -> Value {
        out.insert("action".to_string(), Value::String(action.to_string()));
        Value::Object(out.clone())
    };
    if non_actionable_warning {
        return Ok(finish(&mut out, "ignoredWarning"));
    }
    if json_flag(params, "willRetry") {
        let details = json_string(error_value, "additionalDetails");
        let at_capacity = error_info.as_deref() == Some("serverOverloaded")
            || details
                .as_deref()
                .is_some_and(|value| contains_phrase_ci(value, "model is at capacity"));
        if at_capacity {
            out.insert(
                "capacityMessage".to_string(),
                Value::String(details.unwrap_or_else(|| message.clone())),
            );
        }
        return Ok(finish(&mut out, "willRetry"));
    }
    if error_empty && agent_truthy && thread_truthy && turn_truthy && flag(input, "quietNoUpdate") {
        out.insert(
            "log".to_string(),
            Value::String(
                "A quiet turn ended with no answer after its no-update call.".to_string(),
            ),
        );
        set_add(state, "quietEmptyAnswers", &id)?;
        return Ok(finish(&mut out, "quietEmpty"));
    }
    if error_empty && agent_truthy && turn_truthy && flag(input, "answeredOrUnasked") {
        out.insert(
            "log".to_string(),
            Value::String(
                "A turn that answered its teammate requests ended with no text.".to_string(),
            ),
        );
        set_add(state, "quietEmptyAnswers", &id)?;
        return Ok(finish(&mut out, "quietEmpty"));
    }
    if error_empty && agent_truthy && turn_truthy && flag(input, "silentTaskReport") {
        out.insert(
            "log".to_string(),
            Value::String("A turn for a task report ended quietly.".to_string()),
        );
        set_add(state, "quietEmptyAnswers", &id)?;
        return Ok(finish(&mut out, "quietEmpty"));
    }
    out.insert(
        "accountSettingsLog".to_string(),
        Value::Bool(account_settings_failure),
    );
    if method == "error" && turn_truthy && running {
        out.insert("setTurnError".to_string(), Value::Bool(true));
        if let Some(value) = params
            .and_then(Value::as_object)
            .and_then(|record| record.get("retryAttempts"))
            .and_then(Value::as_f64)
            && value > 0.0
        {
            out.insert(
                "retryAttempts".to_string(),
                Value::from(value.round() as i64),
            );
        }
        if cause == "stalled" || json_string(params, "stoppedBy").as_deref() == Some("openbot") {
            out.insert(
                "openBotStop".to_string(),
                Value::String(
                    if cause == "turn_limit" {
                        "toolLoop"
                    } else {
                        "stalled"
                    }
                    .to_string(),
                ),
            );
        }
        let add_fresh = json_flag(params, "freshSession");
        out.insert("addFreshSession".to_string(), Value::Bool(add_fresh));
        let context_full = context_overflow && !flag(input, "compactionTurn");
        let return_early = refused_session;
        let safety = !return_early
            && ((provider == "codex"
                && matches!(
                    error_info.as_deref(),
                    Some("cyberPolicy") | Some("misalignmentPolicyViolation")
                ))
                || (provider == "claude" && json_flag(params, "contentBlocked")));
        state_set(
            state,
            "turnErrors",
            &id,
            Value::String(shown_message.clone()),
        )?;
        state_set(state, "turnCauses", &id, Value::String(cause.to_string()))?;
        if let Some(stop) = out
            .get("openBotStop")
            .and_then(Value::as_str)
            .map(str::to_string)
        {
            state_set(state, "openBotStops", &id, Value::String(stop))?;
        }
        if add_fresh {
            set_add(state, "freshSessionTurns", &id)?;
        }
        if context_full {
            set_add(state, "contextFullTurns", &id)?;
            return Ok(finish(&mut out, "contextFull"));
        }
        if return_early {
            return Ok(finish(&mut out, "return"));
        }
        if safety {
            out.insert("safetyBlocked".to_string(), Value::Bool(true));
            state_set(
                state,
                "safetyBlockedTurns",
                &id,
                Value::String(provider.to_string()),
            )?;
            return Ok(finish(&mut out, "return"));
        }
    }
    let backup_ready = number(input, "backupReadyAt");
    let set_limited_backup = method == "error"
        && cause == "rate_limit"
        && agent_truthy
        && turn_present
        && running
        && !limited_has
        && backup_ready.is_some();
    out.insert(
        "setLimitedBackup".to_string(),
        Value::Bool(set_limited_backup),
    );
    if set_limited_backup {
        state_set(
            state,
            "limitedTurns",
            &id,
            backup_ready.map(Value::from).unwrap_or(Value::Null),
        )?;
    }
    let limited_now = limited_has || set_limited_backup;
    let excluding_provider = matches!(provider, "antigravity" | "cursor" | "opencode" | "kimi");
    let usage_condition = error_info.as_deref() == Some("usageLimitExceeded")
        || (usage_limit_diagnostic
            && ((!excluding_provider && flag(input, "reportsUsage")) || plan_limit_diagnostic))
        || (turn_present && limited_now);
    if usage_condition {
        let set_limited_plan = plan_limit_candidate && method == "error" && turn_truthy && running;
        let limited_after_plan = limited_now || set_limited_plan;
        out.insert("setLimitedPlan".to_string(), Value::Bool(set_limited_plan));
        if set_limited_plan {
            let named_reset = reset_delay.and_then(|value| {
                value
                    .as_f64()
                    .map(|delay| ((now + delay + 60_000.0) / 1_000.0).ceil() as i64)
            });
            let existing = state_get(state, "limitedTurns", &id)?;
            let plan_value = if existing.is_number() {
                existing
            } else {
                named_reset
                    .map(|value| Value::from(value))
                    .unwrap_or(Value::Null)
            };
            out.insert("limitedPlanValue".to_string(), plan_value.clone());
            state_set(state, "limitedTurns", &id, plan_value)?;
        }
        let mark_failed = method == "error"
            && provider == "codex"
            && error_info.as_deref() == Some("usageLimitExceeded")
            && !plan_limit_candidate
            && workspace_credits
            && agent_truthy
            && turn_present
            && running
            && flag(input, "poolMovesOffAccount");
        out.insert("usageMarkFailed".to_string(), Value::Bool(mark_failed));
        let failover = method == "error"
            && agent_truthy
            && turn_present
            && running
            && !limited_after_plan
            && flag(input, "mayHoldError");
        out.insert("usageFailover".to_string(), Value::Bool(failover));
        let held = plan_limit_candidate || (turn_present && limited_after_plan);
        let task_id = optional_text(input, "taskId").map(str::to_string);
        let usage_task_id = if held { None } else { task_id };
        out.insert(
            "usageTaskId".to_string(),
            usage_task_id
                .clone()
                .map(Value::String)
                .unwrap_or(Value::Null),
        );
        let emit_error = usage_task_id.is_none()
            && !held
            && method == "error"
            && agent_truthy
            && turn_present
            && running;
        out.insert("usageEmitError".to_string(), Value::Bool(emit_error));
        return Ok(finish(&mut out, "usage"));
    }
    let error_turn_id = error_turn.as_deref().unwrap_or("");
    let observed_matches = match thread {
        Some(thread_id) if !error_turn_id.is_empty() => {
            state_get(state, "observedCompactions", thread_id)?
                == Value::String(error_turn_id.to_string())
        }
        _ => false,
    };
    if method == "error"
        && agent_truthy
        && thread_truthy
        && turn_present
        && running
        && observed_matches
        && matches!(cause, "network" | "timeout")
        && !(flag(input, "runningActedFalse") && flag(input, "mayFailOver"))
    {
        return Ok(finish(&mut out, "compactionFailed"));
    }
    if method == "error"
        && agent_truthy
        && turn_present
        && running
        && ((provider == "claude" && cause == "provider_exited") || answer_cut_off)
    {
        return Ok(finish(&mut out, "answerCutOff"));
    }
    let pool_mark = method == "error"
        && agent_truthy
        && turn_present
        && running
        && matches!(
            cause,
            "usage_limit" | "provider_unavailable" | "authentication" | "model_not_found"
        )
        && !refused_gemini
        && ((cause == "authentication" && flag(input, "mayFailOver"))
            || flag(input, "poolHasOtherAccount"));
    out.insert("poolMarkFailed".to_string(), Value::Bool(pool_mark));
    let failover = method == "error"
        && agent_truthy
        && turn_present
        && running
        && matches!(
            cause,
            "billing"
                | "usage_limit"
                | "provider_unavailable"
                | "rate_limit"
                | "authentication"
                | "network"
                | "timeout"
                | "empty_answer"
                | "model_not_found"
                | "invalid_request"
                | "provider_internal_error"
        )
        && ((cause == "empty_answer" && !flag(input, "compactionTurn"))
            || refused_gemini
            || gemini_license
            || flag(input, "mayHoldError"));
    if failover {
        return Ok(finish(&mut out, "failover"));
    }
    if method == "warning" && flag(input, "warningNoText") {
        return Ok(finish(&mut out, "warningNoText"));
    }
    let _ = agent;
    Ok(finish(&mut out, "final"))
}

fn js_trim(value: &str) -> &str {
    value.trim_matches(|ch: char| ch.is_whitespace() || ch == '\u{feff}')
}

fn has_text_value(value: Option<&str>) -> bool {
    value.is_some_and(|text| !js_trim(text).is_empty())
}

fn field_string<'a>(value: Option<&'a Value>, key: &str) -> Option<&'a str> {
    value
        .and_then(Value::as_object)
        .and_then(|record| record.get(key))
        .and_then(Value::as_str)
}

fn message_field_string(message: Option<&Value>, key: &str) -> String {
    field_string(message, key).unwrap_or("").to_string()
}

fn optional_message_field(message: Option<&Value>, key: &str) -> Value {
    field_string(message, key)
        .map(|text| Value::String(text.to_string()))
        .unwrap_or(Value::Null)
}

fn message_has_key(message: Option<&Value>, key: &str) -> bool {
    message
        .and_then(Value::as_object)
        .is_some_and(|record| record.contains_key(key))
}

fn message_truthy_key(message: Option<&Value>, key: &str) -> bool {
    message
        .and_then(Value::as_object)
        .and_then(|record| record.get(key))
        .is_some_and(|value| !value.is_null())
}

fn message_has_attachments(message: Option<&Value>) -> bool {
    message
        .and_then(Value::as_object)
        .and_then(|record| record.get("attachments"))
        .and_then(Value::as_array)
        .is_some_and(|items| !items.is_empty())
}

fn turn_message_fields_op(input: &Map<String, Value>) -> Result<Value, String> {
    let message = input.get("message").filter(|value| value.is_object());
    Ok(json!({
        "author": message_field_string(message, "author"),
        "turnId": optional_message_field(message, "turnId"),
        "itemType": optional_message_field(message, "itemType"),
        "text": message_field_string(message, "text"),
        "status": optional_message_field(message, "status"),
        "hasAttachments": message_has_attachments(message),
        "hasImage": message_truthy_key(message, "imageGeneration"),
        "hasVideo": message_truthy_key(message, "videoGeneration"),
        "hasQuestionPrompt": message_has_key(message, "questionPrompt"),
        "hasUiBlock": message_has_key(message, "uiBlock"),
        "hasLetterNumber": false,
        "isFiller": false,
    }))
}

fn is_empty_attempt_fields(
    author: &str,
    turn_id: Option<&str>,
    item_type: Option<&str>,
    text: &str,
    has_attachments: bool,
    has_image: bool,
    has_video: bool,
    turn: &str,
    effective_type: Option<&str>,
) -> bool {
    author == "assistant"
        && turn_id == Some(turn)
        && matches!(effective_type, Some("agentMessage") | Some("commentary"))
        && js_trim(text).is_empty()
        && !has_attachments
        && !has_image
        && !has_video
}

fn drop_empty_attempts_op(input: &Map<String, Value>) -> Result<Value, String> {
    let messages = input
        .get("messages")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let turn = optional_text(input, "turnId").unwrap_or("");
    let mut dropped: Vec<Value> = Vec::new();
    for (index, message) in messages.iter().enumerate() {
        let item_type = field_string(Some(message), "itemType");
        let effective = if item_type == Some("final_answer") {
            Some("agentMessage")
        } else {
            item_type
        };
        if is_empty_attempt_fields(
            field_string(Some(message), "author").unwrap_or(""),
            field_string(Some(message), "turnId"),
            item_type,
            field_string(Some(message), "text").unwrap_or(""),
            message_has_attachments(Some(message)),
            message_truthy_key(Some(message), "imageGeneration"),
            message_truthy_key(Some(message), "videoGeneration"),
            turn,
            effective,
        ) {
            dropped.push(Value::from(index));
        }
    }
    Ok(Value::Array(dropped))
}

fn is_empty_attempt_text_op(input: &Map<String, Value>) -> Result<Value, String> {
    let message = input.get("message").filter(|value| value.is_object());
    let turn = optional_text(input, "turnId").unwrap_or("");
    let item_type = field_string(message, "itemType");
    let empty = message.is_some_and(|message| {
        is_empty_attempt_fields(
            field_string(Some(message), "author").unwrap_or(""),
            field_string(Some(message), "turnId"),
            item_type,
            field_string(Some(message), "text").unwrap_or(""),
            message_has_attachments(Some(message)),
            message_truthy_key(Some(message), "imageGeneration"),
            message_truthy_key(Some(message), "videoGeneration"),
            turn,
            item_type,
        )
    });
    Ok(Value::Bool(empty))
}

fn is_repeated_work_op(input: &Map<String, Value>) -> Result<Value, String> {
    let item = input.get("item");
    let kind = field_string(item, "type");
    if matches!(
        kind,
        Some("userMessage") | Some("reasoning") | Some("contextCompaction")
    ) {
        return Ok(Value::Bool(false));
    }
    if kind != Some("agentMessage") {
        return Ok(Value::Bool(true));
    }
    if item
        .and_then(Value::as_object)
        .and_then(|record| record.get("failureReport"))
        .and_then(Value::as_bool)
        == Some(true)
    {
        return Ok(Value::Bool(false));
    }
    let phase = field_string(item, "phase");
    let text = field_string(item, "text");
    Ok(Value::Bool(
        phase != Some("commentary") && has_text_value(text),
    ))
}

fn teammate_reply_op(input: &Map<String, Value>) -> Result<Value, String> {
    let kind = optional_text(input, "senderKind");
    let reply_to = optional_text(input, "replyToMessageId");
    Ok(Value::Bool(
        kind == Some("agent") && reply_to.is_some_and(|value| !value.is_empty()),
    ))
}

fn turn_failure_notice_op(input: &Map<String, Value>) -> Result<Value, String> {
    let turn_id = optional_text(input, "turnId").unwrap_or("");
    let text = optional_text(input, "text").unwrap_or("");
    Ok(json!({
        "id": format!("{turn_id}:turn-failure"),
        "author": "system",
        "source": "system",
        "status": "completed",
        "createdAt": optional_text(input, "createdAt").unwrap_or(""),
        "itemType": optional_text(input, "itemType").unwrap_or(""),
        "text": text,
    }))
}

fn command_line_op(input: &Map<String, Value>) -> Result<Value, String> {
    let value = optional_text(input, "command")
        .or_else(|| optional_text(input, "argumentsCommand"))
        .unwrap_or("");
    Ok(Value::String(value.to_string()))
}

fn is_reply_answer_op(input: &Map<String, Value>) -> Result<Value, String> {
    let message = input.get("message").filter(|value| value.is_object());
    let answer = field_string(message, "author") == Some("assistant")
        && field_string(message, "itemType") == Some("final_answer")
        && field_string(message, "status") == Some("completed")
        && !js_trim(field_string(message, "text").unwrap_or("")).is_empty();
    Ok(Value::Bool(answer))
}

fn has_text_op(input: &Map<String, Value>) -> Result<Value, String> {
    Ok(Value::Bool(has_text_value(optional_text(input, "text"))))
}

fn shows_output_op(input: &Map<String, Value>) -> Result<Value, String> {
    let message = input.get("message").filter(|value| value.is_object());
    let shows = field_string(message, "author") != Some("user")
        && field_string(message, "itemType") != Some("commentary")
        && (!js_trim(field_string(message, "text").unwrap_or("")).is_empty()
            || message_has_attachments(message)
            || message_truthy_key(message, "imageGeneration")
            || message_truthy_key(message, "videoGeneration")
            || message_has_key(message, "questionPrompt")
            || message_has_key(message, "uiBlock"));
    Ok(Value::Bool(shows))
}

fn subagent_states_op(input: &Map<String, Value>) -> Result<Value, String> {
    let subagents = input
        .get("subagents")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let states: Vec<String> = subagents
        .iter()
        .map(|subagent| {
            format!(
                "{}:{}",
                field_string(Some(subagent), "id").unwrap_or(""),
                field_string(Some(subagent), "status").unwrap_or("")
            )
        })
        .collect();
    Ok(Value::String(states.join("\n")))
}

fn started_task_reports_op(input: &Map<String, Value>) -> Result<Value, String> {
    let params = input.get("params");
    let listed = params
        .and_then(Value::as_object)
        .and_then(|record| record.get("taskReports"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut order: Vec<String> = Vec::new();
    let mut grouped: Vec<(String, Vec<Value>)> = Vec::new();
    for entry in listed {
        let origin = field_string(Some(&entry), "origin");
        let text = field_string(Some(&entry), "text");
        if let (Some(origin), Some(text)) = (origin, text) {
            if let Some(slot) = grouped
                .iter_mut()
                .find(|(known, _)| known.as_str() == origin)
            {
                slot.1.push(Value::String(text.to_string()));
            } else {
                order.push(origin.to_string());
                grouped.push((origin.to_string(), vec![Value::String(text.to_string())]));
            }
        }
    }
    let pairs: Vec<Value> = order
        .into_iter()
        .map(|origin| {
            let texts = grouped
                .iter()
                .find(|(known, _)| known == &origin)
                .map(|(_, texts)| texts.clone())
                .unwrap_or_default();
            Value::Array(vec![Value::String(origin), Value::Array(texts)])
        })
        .collect();
    Ok(Value::Array(pairs))
}

fn is_streaming_delta_op(input: &Map<String, Value>) -> Result<Value, String> {
    let method = optional_text(input, "method").unwrap_or("");
    Ok(Value::Bool(matches!(
        method,
        "item/reasoning/summaryTextDelta"
            | "item/reasoning/textDelta"
            | "item/reasoning/summaryPartAdded"
            | "item/agentMessage/delta"
    )))
}

fn is_refused_gemini_token_op(input: &Map<String, Value>) -> Result<Value, String> {
    let provider = optional_text(input, "provider");
    let message = optional_text(input, "message").unwrap_or("");
    Ok(Value::Bool(
        provider == Some("antigravity")
            && contains_phrase_ci(message, "request had invalid authentication credentials"),
    ))
}

fn failed_turn_images_op(input: &Map<String, Value>) -> Result<Value, String> {
    let deliveries = input
        .get("deliveries")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut paths: Vec<Value> = Vec::new();
    for context in deliveries {
        let delivery = context.get("delivery");
        let sender_kind = delivery
            .and_then(|value| value.get("sender"))
            .and_then(|value| value.get("kind"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if sender_kind != "user" {
            continue;
        }
        let attachments = context
            .get("managedAttachments")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for attachment in attachments {
            if field_string(Some(&attachment), "kind") == Some("image")
                && let Some(path) = field_string(Some(&attachment), "path")
            {
                paths.push(Value::String(path.to_string()));
            }
        }
    }
    Ok(Value::Array(paths))
}

fn safety_block_text_op(input: &Map<String, Value>) -> Result<Value, String> {
    let texts = input.get("texts").and_then(Value::as_object);
    let pick = |key: &str| {
        texts
            .and_then(|record| record.get(key))
            .and_then(Value::as_str)
            .unwrap_or("")
    };
    let dropped = flag(input, "dropped");
    let text = if optional_text(input, "providerId") == Some("claude") {
        if dropped {
            pick("claudeDropped")
        } else {
            pick("claudeKept")
        }
    } else if dropped {
        pick("codexDropped")
    } else {
        pick("codexKept")
    };
    Ok(Value::String(text.to_string()))
}

fn drop_skipped_welcome_op(input: &Map<String, Value>) -> Result<Value, String> {
    let state = state_u64(input, "state")?;
    let flow = state_u64(input, "flow")?;
    let turn_id = optional_text(input, "turnId").unwrap_or("");
    let has_skipped = set_has(state, "skippedWelcomes", turn_id)?;
    let messages = input
        .get("messages")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut mapped: Vec<Value> = Vec::with_capacity(messages.len());
    for message in &messages {
        let id = field_string(Some(message), "id").unwrap_or("");
        let item_turn = if id.is_empty() {
            Value::Null
        } else {
            let value = state_get(state, "itemTurns", id)?;
            if value.is_string() {
                value
            } else {
                Value::Null
            }
        };
        mapped.push(json!({
            "id": id,
            "author": field_string(Some(message), "author").unwrap_or(""),
            "turnId": field_string(Some(message), "turnId"),
            "itemTurnId": item_turn,
        }));
    }
    let mut fields = Map::new();
    fields.insert("hasSkipped".to_string(), Value::Bool(has_skipped));
    fields.insert("turnId".to_string(), Value::String(turn_id.to_string()));
    fields.insert("messages".to_string(), Value::Array(mapped));
    let result = flow_call(flow, "dsw", fields)?;
    Ok(result
        .get("removedIds")
        .cloned()
        .unwrap_or(Value::Array(Vec::new())))
}

fn teammate_works_in_background_op(input: &Map<String, Value>) -> Result<Value, String> {
    let state = state_u64(input, "state")?;
    let agent_id = optional_text(input, "agentId").unwrap_or("");
    let task_id = optional_text(input, "taskId");
    let waiting = input
        .get("waiting")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut works = false;
    for entry in waiting {
        let work_agent = field_string(Some(&entry), "agentId").unwrap_or("");
        let public_thread = field_string(Some(&entry), "publicThreadId").unwrap_or("");
        let key = format!("{work_agent}\u{0000}{public_thread}");
        let last = state_get(state, "lastResults", &key)?;
        if !json_flag(Some(&last), "interim") {
            continue;
        }
        let requests = last
            .get("requests")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for request in requests {
            let delivery_sender = request
                .get("delivery")
                .and_then(|value| value.get("sender"));
            let sender_kind = delivery_sender
                .and_then(|value| value.get("kind"))
                .and_then(Value::as_str);
            let sender_agent = delivery_sender
                .and_then(|value| value.get("agentId"))
                .and_then(Value::as_str);
            let sender_is_agent = sender_kind == Some("agent");
            let sender_matches = sender_is_agent && sender_agent == Some(agent_id);
            let sender_task_matches =
                request.get("senderTaskId").and_then(Value::as_str) == task_id;
            if sender_is_agent && sender_matches && sender_task_matches {
                works = true;
            }
        }
    }
    Ok(Value::Bool(works))
}

fn is_narration_item_id(id: &str, provider: &str) -> bool {
    let ends_digits = |rest: &str| !rest.is_empty() && rest.chars().all(|ch| ch.is_ascii_digit());
    if let Some(index) = id.rfind(":narration:") {
        if ends_digits(&id[index + ":narration:".len()..]) {
            return true;
        }
    }
    if let Some(index) = id.rfind(":assistant") {
        let rest = &id[index + ":assistant".len()..];
        if rest.is_empty() || rest.strip_prefix(':').is_some_and(ends_digits) {
            return true;
        }
    }
    if let Some(index) = id.rfind(":text:") {
        if ends_digits(&id[index + ":text:".len()..]) {
            return true;
        }
    }
    provider == "codex"
        && id.starts_with("msg_")
        && id.len() > 4
        && id[4..]
            .chars()
            .all(|ch| ch.is_ascii_hexdigit() && !ch.is_ascii_uppercase())
}

fn notification_item_op(input: &Map<String, Value>) -> Result<Value, String> {
    let state = state_u64(input, "state")?;
    let method = optional_text(input, "method").unwrap_or("");
    let provider = optional_text(input, "provider").unwrap_or("");
    let params = input.get("params").cloned().unwrap_or(Value::Null);
    let turn_id = optional_text(input, "turnId").unwrap_or("");
    let thread_id = optional_text(input, "threadId").unwrap_or("");
    let item = input.get("item").cloned().unwrap_or(Value::Null);
    let item_type = field_string(Some(&item), "type");
    let phase = field_string(Some(&item), "phase");
    let item_id = field_string(Some(&item), "id").map(str::to_string);
    let item_id_value = item_id.clone().map(Value::String).unwrap_or(Value::Null);
    if let Some(id) = item_id.as_deref().filter(|value| !value.is_empty()) {
        state_set(state, "itemTurns", id, Value::String(turn_id.to_string()))?;
    }
    let running_present = input.get("running").is_some_and(|value| value.is_object());
    let running = input.get("running");
    let completed = method == "item/completed";
    let writes = item_type == Some("fileChange")
        || (item_type == Some("toolCall")
            && matches!(
                field_string(Some(&item), "toolKind"),
                Some("edit" | "delete" | "move")
            ));
    let runs = item_type == Some("commandExecution")
        || (item_type == Some("toolCall")
            && field_string(Some(&item), "toolKind") == Some("execute"));
    let written: Vec<Value> = if writes {
        params
            .get("filePaths")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter(|value| value.is_string())
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let arguments = item.get("arguments");
    let command_line = field_string(Some(&item), "command")
        .or_else(|| field_string(arguments, "command"))
        .unwrap_or("")
        .to_string();
    let carries_handoff = item
        .get("content")
        .and_then(Value::as_array)
        .is_some_and(|parts| {
            parts.iter().any(|part| {
                field_string(Some(part), "text")
                    .is_some_and(|text| text.starts_with("Continue this OpenBot conversation."))
            })
        });
    let carried_history = running_present && item_type == Some("userMessage") && carries_handoff;
    let text = field_string(Some(&item), "text");
    let empty_answer =
        item_type == Some("agentMessage") && phase != Some("commentary") && !has_text_value(text);
    let failure_report = item.get("failureReport").and_then(Value::as_bool) == Some(true);
    let acted = if matches!(
        item_type,
        Some("userMessage" | "reasoning" | "contextCompaction")
    ) {
        false
    } else if item_type != Some("agentMessage") {
        true
    } else if failure_report {
        false
    } else {
        phase != Some("commentary") && has_text_value(text)
    };
    let mark_produced = item_type != Some("userMessage") && (!completed || !empty_answer);
    let narration = running
        .and_then(|value| value.get("narration"))
        .and_then(Value::as_str);
    let narration_step_known = running
        .and_then(|value| value.get("narrationStepKnown"))
        .and_then(Value::as_bool)
        == Some(true);
    let narration_open_tools = running
        .and_then(|value| value.get("narrationOpenTools"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let step_check = narration.is_some_and(|value| !value.is_empty())
        && running_present
        && !narration_step_known
        && !(item_id.as_deref().is_some_and(|id| {
            narration_open_tools
                .iter()
                .any(|entry| entry.as_str() == Some(id))
        }));
    let narration_branch =
        running_present && item_type == Some("agentMessage") && phase == Some("commentary");
    let set_narration = narration_branch
        && completed
        && item_id
            .as_deref()
            .is_some_and(|id| is_narration_item_id(id, provider))
        && text.is_some_and(|value| !js_trim(value).is_empty());
    let compaction = item_type == Some("contextCompaction");
    let compaction_turn = flag(input, "compactionTurn");
    let open_client_matches = flag(input, "openClientMatches");
    let context_events = flag(input, "contextCompactionEvents");
    let set_compacted = compaction && running_present;
    let compaction_mismatch = compaction && !open_client_matches;
    let mut check_deadline = false;
    let mut observe_status = Value::Null;
    let mut compaction_mark = false;
    if compaction && open_client_matches {
        if method == "item/started" {
            state_set(
                state,
                "observedCompactions",
                thread_id,
                Value::String(turn_id.to_string()),
            )?;
        } else {
            state_delete(state, "observedCompactions", thread_id)?;
        }
        check_deadline =
            method == "item/started" && context_events && running_present && !compaction_turn;
        if !compaction_turn {
            observe_status =
                Value::String(if completed { "completed" } else { "running" }.to_string());
        }
        compaction_mark = completed;
    }
    Ok(json!({
        "itemId": item_id_value,
        "failureReport": failure_report,
        "written": written,
        "runs": runs,
        "commandLine": command_line,
        "carriedHistory": carried_history,
        "emptyAnswer": empty_answer,
        "acted": acted,
        "markProduced": mark_produced,
        "stepCheck": step_check,
        "narrationBranch": narration_branch,
        "setNarration": set_narration,
        "compaction": compaction,
        "setCompacted": set_compacted,
        "compactionMismatch": compaction_mismatch,
        "compactionCheckDeadline": check_deadline,
        "compactionClearDeadline": compaction && open_client_matches && !check_deadline,
        "observeStatus": observe_status,
        "compactionMark": compaction_mark,
        "collab": item_type == Some("collabAgentToolCall"),
        "subAgentActivity": item_type == Some("subAgentActivity"),
    }))
}

fn state_take(instance: u64, bucket: &str, key: &str) -> Result<(bool, Value), String> {
    let mut fields = Map::new();
    fields.insert("bucket".to_string(), Value::String(bucket.to_string()));
    fields.insert("key".to_string(), Value::String(key.to_string()));
    let value = state_call(instance, "mapTake", fields)?;
    let found = value.get("found").and_then(Value::as_bool) == Some(true);
    Ok((found, value.get("value").cloned().unwrap_or(Value::Null)))
}

fn state_set_delete(instance: u64, bucket: &str, key: &str) -> Result<bool, String> {
    let mut fields = Map::new();
    fields.insert("bucket".to_string(), Value::String(bucket.to_string()));
    fields.insert("key".to_string(), Value::String(key.to_string()));
    Ok(state_call(instance, "setDelete", fields)?.as_bool() == Some(true))
}

fn state_nested_set_take_outer(instance: u64, bucket: &str, outer: &str) -> Result<Value, String> {
    let mut fields = Map::new();
    fields.insert("bucket".to_string(), Value::String(bucket.to_string()));
    fields.insert("outer".to_string(), Value::String(outer.to_string()));
    state_call(instance, "nestedSetTakeOuter", fields)
}

fn number_or_null_value(value: Option<f64>) -> Value {
    value.map(Value::from).unwrap_or(Value::Null)
}

fn completion_enter_op(input: &Map<String, Value>) -> Result<Value, String> {
    let state = state_u64(input, "state")?;
    let flow = state_u64(input, "flow")?;
    let agent_id = optional_text(input, "agentId").unwrap_or("");
    let turn_id = optional_text(input, "turnId").unwrap_or("");
    let status = optional_text(input, "status").unwrap_or("");
    let now = number(input, "now").unwrap_or(0.0);
    let running = input.get("running").filter(|value| value.is_object());
    let running_present = running.is_some();
    set_add(state, "completingTurns", turn_id)?;
    let no_update_steps = state_nested_set_take_outer(state, "noUpdateSteps", turn_id)?;
    let no_update_called = state_set_delete(state, "noUpdateTurns", turn_id)?;
    let task_started = state_set_delete(state, "taskStartTurns", turn_id)?;
    let (plan_mark_found, plan_mark) = state_take(state, "turnPlanMarks", turn_id)?;
    let quiet_channel_run = set_has(state, "quietChannelTurns", turn_id)?;
    state_set_delete(state, "quietEmptyAnswers", turn_id)?;
    let (reported_failure_found, reported_failure_value) =
        state_take(state, "reportedFailures", turn_id)?;
    let reported_failure = if reported_failure_found {
        reported_failure_value
    } else {
        Value::Null
    };
    let image = input.get("image").cloned().unwrap_or(Value::Null);
    let image_model = field_string(Some(&image), "model").map(str::to_string);
    let public_thread = field_string(Some(&image), "publicThreadId").unwrap_or("");
    let execution_thread = json_flag(Some(&image), "executionThread");
    let routine_session = json_flag(Some(&image), "routineSession");
    let model_value = image_model
        .clone()
        .map(Value::String)
        .unwrap_or(Value::Null);
    let mut image_fields = Map::new();
    image_fields.insert("agentId".to_string(), Value::String(agent_id.to_string()));
    image_fields.insert("turnId".to_string(), Value::String(turn_id.to_string()));
    image_fields.insert("model".to_string(), model_value);
    image_fields.insert(
        "publicThreadId".to_string(),
        Value::String(public_thread.to_string()),
    );
    image_fields.insert("executionThread".to_string(), Value::Bool(execution_thread));
    image_fields.insert("routineSession".to_string(), Value::Bool(routine_session));
    let chat_raw = flow_call(flow, "imageLimitChat", image_fields)?;
    let image_limit_chat = if chat_raw.is_object() && field_string(Some(&chat_raw), "key").is_some()
    {
        let key = field_string(Some(&chat_raw), "key")
            .unwrap_or("")
            .to_string();
        let model = field_string(Some(&chat_raw), "model").map(str::to_string);
        json!({ "key": key, "model": model })
    } else {
        Value::Null
    };
    let mut image_limit_repeated = false;
    if image_limit_chat.is_object() {
        let key = field_string(Some(&image_limit_chat), "key").unwrap_or("");
        let mut state_fields = Map::new();
        state_fields.insert("key".to_string(), Value::String(key.to_string()));
        let stored = flow_call(flow, "imageLimitGet", state_fields)?;
        let stored_model = field_string(Some(&stored), "model").map(str::to_string);
        let chat_model = field_string(Some(&image_limit_chat), "model").map(str::to_string);
        image_limit_repeated = json_flag(Some(&stored), "present") && stored_model == chat_model;
    }
    let context_full = state_set_delete(state, "contextFullTurns", turn_id)?
        && running_present
        && status == "failed";
    let (reported_error_found, reported_error_value) = state_take(state, "turnErrors", turn_id)?;
    let reported_error = if reported_error_found {
        reported_error_value
    } else {
        Value::Null
    };
    let (failure_cause_found, failure_cause_value) = state_take(state, "turnCauses", turn_id)?;
    let failure_cause = if failure_cause_found {
        failure_cause_value
    } else {
        Value::Null
    };
    let needs_fresh_session = state_set_delete(state, "freshSessionTurns", turn_id)?;
    let (blocked_found, blocked_value) = state_take(state, "safetyBlockedTurns", turn_id)?;
    let blocked_provider = if blocked_found {
        blocked_value
    } else {
        Value::Null
    };
    let (limited_found, limited_value) = state_take(state, "limitedTurns", turn_id)?;
    let resets_at = if limited_found {
        limited_value
    } else {
        Value::Null
    };
    let (failover_found, failover_value) = state_take(state, "failoverTurns", turn_id)?;
    let failover = if failover_found && !failover_value.is_null() {
        failover_value
    } else {
        Value::Null
    };
    let (compaction_found, compaction_value) = state_take(state, "compactionFailures", turn_id)?;
    let compaction_failure = if compaction_found && !compaction_value.is_null() {
        compaction_value
    } else {
        Value::Null
    };
    let timing = if running_present {
        let started_at = running
            .and_then(|value| value.get("startedAt"))
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        let sent_at = running
            .and_then(|value| value.get("sentAt"))
            .and_then(Value::as_f64);
        let first_output_at = running
            .and_then(|value| value.get("firstOutputAt"))
            .and_then(Value::as_f64);
        let wait_ms = sent_at.map(|sent| (started_at - sent).max(0.0));
        let first_output_ms = first_output_at.map(|first| first - started_at);
        let duration_ms = now - started_at;
        json!({
            "waitMs": number_or_null_value(wait_ms),
            "firstOutputMs": number_or_null_value(first_output_ms),
            "durationMs": number_or_null_value(Some(duration_ms)),
        })
    } else {
        Value::Null
    };
    Ok(json!({
        "noUpdateSteps": no_update_steps,
        "noUpdateCalled": no_update_called,
        "taskStarted": task_started,
        "planMark": if plan_mark_found && !plan_mark.is_null() { plan_mark } else { Value::Null },
        "quietChannelRun": quiet_channel_run,
        "reportedFailure": reported_failure,
        "reportedError": reported_error,
        "failureCause": failure_cause,
        "needsFreshSession": needs_fresh_session,
        "imageLimitChat": image_limit_chat,
        "imageLimitRepeated": image_limit_repeated,
        "contextFull": context_full,
        "blockedProvider": blocked_provider,
        "limitedFound": limited_found,
        "resetsAt": resets_at,
        "failover": failover,
        "compactionFailure": compaction_failure,
        "timing": timing,
    }))
}

fn redaction_marker(text: &str) -> Value {
    json!({ "@r": text })
}

fn finish_check_serialize_op(input: &Map<String, Value>) -> Result<Value, String> {
    let turn_id = optional_text(input, "t").unwrap_or("");
    let origin = input.get("o").filter(|value| value.is_object());
    let deliveries = input
        .get("d")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let messages = input
        .get("m")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let steps = input
        .get("s")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let outcomes = input
        .get("oc")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let plan = input.get("p").cloned().unwrap_or(Value::Null);
    let answer = optional_text(input, "a").unwrap_or("");
    let earlier_gaps = input.get("g").cloned().unwrap_or(Value::Null);
    let continuations = number(input, "c").unwrap_or(0.0);
    let awaits = flag(input, "aw");
    let routine_ids = input.get("r").cloned().unwrap_or(Value::Array(Vec::new()));
    let completed_forms = input
        .get("cf")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let context_limit = number(input, "l").unwrap_or(6.0);
    let delivery_text = |context: &Value| -> Option<String> {
        let text = context
            .get("delivery")
            .and_then(|delivery| delivery.get("text"))
            .and_then(Value::as_str)
            .unwrap_or("");
        if text.trim().is_empty() {
            None
        } else {
            Some(text.to_string())
        }
    };
    let origin_texts: Vec<Value> = origin
        .and_then(delivery_text)
        .map(|text| vec![redaction_marker(&text)])
        .unwrap_or_default();
    let delivery_texts: Vec<Value> = deliveries
        .iter()
        .filter_map(delivery_text)
        .map(|text| redaction_marker(&text))
        .collect();
    let linked = !origin_texts.is_empty();
    let request_from_user = if linked {
        origin
            .and_then(|value| value.get("delivery"))
            .and_then(|delivery| delivery.get("sender"))
            .and_then(|sender| sender.get("kind"))
            .and_then(Value::as_str)
            == Some("user")
    } else {
        deliveries.iter().all(|context| {
            context
                .get("delivery")
                .and_then(|delivery| delivery.get("sender"))
                .and_then(|sender| sender.get("kind"))
                .and_then(Value::as_str)
                == Some("user")
        })
    };
    let mut earlier_turn_ids: Vec<String> = Vec::new();
    for context in &deliveries {
        let ids = context
            .get("planContinuation")
            .and_then(|value| value.get("turnIds"))
            .and_then(Value::as_array);
        if let Some(ids) = ids {
            for id in ids {
                if let Some(value) = id.as_str()
                    && value != turn_id
                    && !earlier_turn_ids.iter().any(|known| known == value)
                {
                    earlier_turn_ids.push(value.to_string());
                }
            }
        }
    }
    let texts: Vec<Value> = messages
        .iter()
        .map(|message| {
            let text = field_string(Some(message), "text").unwrap_or("");
            redaction_marker(text)
        })
        .collect();
    let completed: Vec<Value> = messages
        .iter()
        .enumerate()
        .map(|(index, _)| {
            completed_forms
                .get(index)
                .and_then(Value::as_str)
                .map(redaction_marker)
                .unwrap_or(Value::Null)
        })
        .collect();
    let delivery_ids: Vec<Value> = deliveries
        .iter()
        .filter_map(|context| {
            context
                .get("delivery")
                .and_then(|delivery| delivery.get("id"))
                .and_then(Value::as_str)
                .map(|id| Value::String(id.to_string()))
        })
        .collect();
    let plan_turn_ids: Vec<Value> = deliveries
        .iter()
        .flat_map(|context| {
            context
                .get("planContinuation")
                .and_then(|value| value.get("turnIds"))
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default()
        })
        .filter_map(|value| value.as_str().map(|id| Value::String(id.to_string())))
        .collect();
    let serialized_steps: Vec<Value> = steps
        .iter()
        .map(|step| {
            let mut out = step.as_object().cloned().unwrap_or_default();
            for key in ["text", "command", "error"] {
                if let Some(value) = out.get(key).and_then(Value::as_str).map(str::to_string) {
                    out.insert(key.to_string(), redaction_marker(&value));
                }
            }
            let step_id = field_string(Some(step), "id").unwrap_or("");
            let outcome = outcomes
                .iter()
                .find(|entry| field_string(Some(*entry), "id") == Some(step_id));
            if let Some(tool) = outcome
                .and_then(|entry| field_string(Some(entry), "tool"))
                .filter(|value| !value.is_empty())
            {
                out.insert("tool".to_string(), Value::String(tool.to_string()));
            }
            if let Some(result) = outcome
                .and_then(|entry| field_string(Some(entry), "result"))
                .filter(|value| !value.is_empty())
            {
                out.insert("result".to_string(), redaction_marker(result));
            }
            Value::Object(out)
        })
        .collect();
    let serialized_plan = if plan.is_object() {
        let mut out = plan.as_object().cloned().unwrap_or_default();
        if let Some(plan_steps) = out.get("steps").and_then(Value::as_array).cloned() {
            let mapped: Vec<Value> = plan_steps
                .iter()
                .map(|step| {
                    let mut item = step.as_object().cloned().unwrap_or_default();
                    if let Some(text) = item.get("text").and_then(Value::as_str).map(str::to_string)
                    {
                        item.insert("text".to_string(), redaction_marker(&text));
                    }
                    Value::Object(item)
                })
                .collect();
            out.insert("steps".to_string(), Value::Array(mapped));
        }
        Value::Object(out)
    } else {
        Value::Null
    };
    Ok(json!({
        "turnId": turn_id,
        "originDeliveryId": origin
            .and_then(|value| value.get("delivery"))
            .and_then(|delivery| delivery.get("id"))
            .and_then(Value::as_str)
            .map(Value::from)
            .unwrap_or(Value::Null),
        "originTexts": origin_texts,
        "deliveryTexts": delivery_texts,
        "requestFromUser": request_from_user,
        "rawMessages": messages,
        "texts": texts,
        "routineDeliveryIds": routine_ids,
        "completedForms": completed,
        "earlierTurnIds": earlier_turn_ids.iter().cloned().map(Value::String).collect::<Vec<_>>(),
        "deliveryIds": delivery_ids,
        "planContinuationTurnIds": plan_turn_ids,
        "steps": serialized_steps,
        "plan": serialized_plan,
        "answer": redaction_marker(answer),
        "earlierGaps": earlier_gaps,
        "continuations": Value::from(continuations),
        "awaitsTeammate": awaits,
        "contextLimit": Value::from(context_limit),
    }))
}

fn finish_chat_lines(messages: &[Value], context_limit: usize) -> Vec<Value> {
    let kept: Vec<&Value> = messages
        .iter()
        .filter(|message| json_flag(Some(*message), "keep"))
        .collect();
    let skip = kept.len().saturating_sub(context_limit);
    kept.iter()
        .skip(skip)
        .map(|message| {
            json!({
                "author": message.get("author").cloned().unwrap_or(Value::String("user".to_string())),
                "text": message.get("text").cloned().unwrap_or(Value::Null),
            })
        })
        .collect()
}

fn finish_synthesize_input(
    input: &Map<String, Value>,
) -> Result<Option<Map<String, Value>>, String> {
    if input.contains_key("messages") {
        return Ok(None);
    }
    let raw_messages = input
        .get("rawMessages")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let texts: Vec<String> = input
        .get("texts")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let completed_forms = input
        .get("completedForms")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let routine_ids: std::collections::HashSet<String> = input
        .get("routineDeliveryIds")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    let mut out = input.clone();
    let mut lines: Vec<Value> = Vec::new();
    for (index, message) in raw_messages.iter().enumerate() {
        let Some(record) = message.as_object() else {
            return Err(invalid());
        };
        let delivery_id = record
            .get("delivery")
            .and_then(|delivery| delivery.get("id"))
            .and_then(Value::as_str)
            .map(str::to_string);
        let author_raw = record.get("author").and_then(Value::as_str).unwrap_or("");
        let author = if delivery_id
            .as_ref()
            .is_some_and(|id| routine_ids.contains(id))
        {
            "routine run"
        } else {
            author_raw
        };
        let raw_text = record.get("text").and_then(Value::as_str).unwrap_or("");
        let item_type = record.get("itemType").and_then(Value::as_str).unwrap_or("");
        let keep = !raw_text.trim().is_empty()
            && (author_raw == "user" || (author_raw == "assistant" && item_type != "commentary"));
        let mut line = Map::new();
        line.insert("author".to_string(), Value::String(author.to_string()));
        line.insert("keep".to_string(), Value::Bool(keep));
        line.insert(
            "text".to_string(),
            Value::String(texts.get(index).cloned().unwrap_or_default()),
        );
        line.insert(
            "deliveryId".to_string(),
            delivery_id.map_or(Value::Null, Value::String),
        );
        line.insert(
            "turnId".to_string(),
            record.get("turnId").cloned().unwrap_or(Value::Null),
        );
        line.insert(
            "completedForm".to_string(),
            completed_forms.get(index).cloned().unwrap_or(Value::Null),
        );
        lines.push(Value::Object(line));
    }
    out.insert("messages".to_string(), Value::Array(lines));
    let mut candidates: Vec<Value> = Vec::new();
    if let Some(ids) = input.get("earlierTurnIds").and_then(Value::as_array) {
        for id_value in ids {
            let Some(id) = id_value.as_str() else {
                continue;
            };
            let found = raw_messages.iter().enumerate().rev().find(|(_, message)| {
                message.get("turnId").and_then(Value::as_str) == Some(id)
                    && message.get("author").and_then(Value::as_str) == Some("assistant")
                    && !matches!(
                        message.get("itemType").and_then(Value::as_str),
                        Some(
                            "commentary"
                                | "question_prompt"
                                | "plan"
                                | "subagents"
                                | "routine_quiet_answer"
                        )
                    )
                    && !message
                        .get("text")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .trim()
                        .is_empty()
            });
            if let Some((index, _)) = found {
                candidates.push(json!({
                    "turnId": id,
                    "index": index,
                    "text": texts.get(index).cloned().unwrap_or_default(),
                }));
            }
        }
    }
    out.insert("earlierCandidates".to_string(), Value::Array(candidates));
    Ok(Some(out))
}

fn finish_check_input_impl(input: &Map<String, Value>) -> Result<Value, String> {
    let synthesized = finish_synthesize_input(input)?;
    let input = synthesized.as_ref().unwrap_or(input);
    let texts_of = |key: &str| -> Vec<String> {
        input
            .get(key)
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default()
    };
    let origin_texts = texts_of("originTexts");
    let delivery_texts = texts_of("deliveryTexts");
    let linked = !origin_texts.is_empty();
    let request: Vec<String> = if linked {
        origin_texts.clone()
    } else {
        delivery_texts.clone()
    };
    let mut out = Map::new();
    if request.is_empty() {
        out.insert("skip".to_string(), Value::Bool(true));
        return Ok(Value::Object(out));
    }
    let messages = input
        .get("messages")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let delivery_ids: Vec<String> = texts_of("deliveryIds");
    let index_of = |ids: &[String]| -> i64 {
        for (index, message) in messages.iter().enumerate() {
            if let Some(record) = message.as_object()
                && let Some(delivery_id) = record.get("deliveryId").and_then(Value::as_str)
                && ids.iter().any(|id| id == delivery_id)
            {
                return index as i64;
            }
        }
        -1
    };
    let reply_index = index_of(&delivery_ids);
    let origin_id = optional_text(input, "originDeliveryId").map(str::to_string);
    let request_index = if linked {
        origin_id
            .as_ref()
            .map(|origin| index_of(std::slice::from_ref(origin)))
            .unwrap_or(reply_index)
    } else {
        reply_index
    };
    let context_limit = input
        .get("contextLimit")
        .and_then(Value::as_i64)
        .unwrap_or(6)
        .max(0) as usize;
    let slice_of = |from: i64, to: Option<i64>| -> Vec<Value> {
        let start = if from < 0 { 0 } else { from as usize };
        let end = match to {
            Some(value) if value >= 0 => (value as usize).min(messages.len()),
            _ => messages.len(),
        };
        if start >= end {
            Vec::new()
        } else {
            messages[start..end].to_vec()
        }
    };
    let context_source = if request_index < 0 {
        Vec::new()
    } else {
        slice_of(0, Some(request_index))
    };
    let context = finish_chat_lines(&context_source, context_limit);
    let later = if linked {
        let later_end = if reply_index < 0 {
            None
        } else {
            Some(reply_index)
        };
        finish_chat_lines(&slice_of(request_index + 1, later_end), context_limit)
    } else {
        Vec::new()
    };
    let turn_id = optional_text(input, "turnId").unwrap_or("");
    let mut earlier_turn_ids: Vec<String> = Vec::new();
    for id in texts_of("planContinuationTurnIds") {
        if id != turn_id && !earlier_turn_ids.contains(&id) {
            earlier_turn_ids.push(id);
        }
    }
    let candidates = input
        .get("earlierCandidates")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut earlier_pairs: Vec<(i64, String)> = Vec::new();
    for candidate in candidates {
        let Some(record) = candidate.as_object() else {
            continue;
        };
        let candidate_turn = record.get("turnId").and_then(Value::as_str).unwrap_or("");
        let candidate_text = record.get("text").and_then(Value::as_str).unwrap_or("");
        let candidate_index = record.get("index").and_then(Value::as_i64).unwrap_or(0);
        if earlier_turn_ids.iter().any(|id| id == candidate_turn)
            && !candidate_text.trim().is_empty()
        {
            earlier_pairs.push((candidate_index, candidate_text.to_string()));
        }
    }
    earlier_pairs.sort_by_key(|(index, _)| *index);
    let earlier_answers: Vec<Value> = earlier_pairs
        .into_iter()
        .map(|(_, text)| Value::String(text))
        .collect();
    let mut request_turn_ids = earlier_turn_ids.clone();
    request_turn_ids.push(turn_id.to_string());
    let mut completed_forms: Vec<Value> = Vec::new();
    for message in &messages {
        let Some(record) = message.as_object() else {
            continue;
        };
        let message_turn = record.get("turnId").and_then(Value::as_str).unwrap_or("");
        if request_turn_ids.iter().any(|id| id == message_turn)
            && let Some(form) = record.get("completedForm")
            && !form.is_null()
        {
            completed_forms.push(form.clone());
        }
    }
    out.insert("skip".to_string(), Value::Bool(false));
    out.insert(
        "request".to_string(),
        Value::Array(request.into_iter().map(Value::String).collect()),
    );
    if flag(input, "requestFromUser") {
        out.insert("requestFromUser".to_string(), Value::Bool(true));
    }
    if linked && !delivery_texts.is_empty() {
        out.insert(
            "replies".to_string(),
            Value::Array(delivery_texts.into_iter().map(Value::String).collect()),
        );
    }
    if !later.is_empty() {
        out.insert("later".to_string(), Value::Array(later));
    }
    out.insert("context".to_string(), Value::Array(context));
    out.insert(
        "steps".to_string(),
        input.get("steps").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "plan".to_string(),
        input.get("plan").cloned().unwrap_or(Value::Null),
    );
    out.insert(
        "answer".to_string(),
        Value::String(optional_text(input, "answer").unwrap_or("").to_string()),
    );
    if !earlier_answers.is_empty() {
        out.insert("earlierAnswers".to_string(), Value::Array(earlier_answers));
    }
    let earlier_gaps = texts_of("earlierGaps");
    if !earlier_gaps.is_empty() {
        out.insert(
            "earlierGaps".to_string(),
            Value::Array(earlier_gaps.into_iter().map(Value::String).collect()),
        );
    }
    if !completed_forms.is_empty() {
        out.insert("completedForms".to_string(), Value::Array(completed_forms));
    }
    out.insert(
        "continuations".to_string(),
        Value::from(
            input
                .get("continuations")
                .and_then(Value::as_i64)
                .unwrap_or(0),
        ),
    );
    if flag(input, "awaitsTeammate") {
        out.insert("awaitsTeammate".to_string(), Value::Bool(true));
    }
    Ok(Value::Object(out))
}

fn finish_check_build_op(input: &Map<String, Value>) -> Result<Value, String> {
    let serialized = input
        .get("s")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let built = finish_check_input_impl(serialized)?;
    if built.get("skip").and_then(Value::as_bool) == Some(true) {
        Ok(Value::Null)
    } else {
        Ok(built)
    }
}

fn task_report_pairs(params: Option<&Value>) -> Vec<Value> {
    let listed = params
        .and_then(Value::as_object)
        .and_then(|record| record.get("taskReports"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut order: Vec<String> = Vec::new();
    let mut grouped: Vec<(String, Vec<Value>)> = Vec::new();
    for entry in listed {
        let origin = field_string(Some(&entry), "origin");
        let text = field_string(Some(&entry), "text");
        if let (Some(origin), Some(text)) = (origin, text) {
            if let Some(slot) = grouped.iter_mut().find(|(known, _)| known == origin) {
                slot.1.push(Value::String(text.to_string()));
            } else {
                order.push(origin.to_string());
                grouped.push((origin.to_string(), vec![Value::String(text.to_string())]));
            }
        }
    }
    order
        .into_iter()
        .map(|origin| {
            let texts = grouped
                .iter()
                .find(|(known, _)| known == &origin)
                .map(|(_, texts)| texts.clone())
                .unwrap_or_default();
            Value::Array(vec![Value::String(origin), Value::Array(texts)])
        })
        .collect()
}

fn notification_turn_started_op(input: &Map<String, Value>) -> Result<Value, String> {
    let flow = state_u64(input, "flow")?;
    let provider = optional_text(input, "provider").unwrap_or("");
    let params = input.get("params");
    let thread = optional_text(input, "threadId");
    let agent = optional_text(input, "agentId");
    let thread_present = thread.is_some_and(|value| !value.is_empty());
    let agent_present = agent.is_some_and(|value| !value.is_empty());
    let child_mode = thread_present && !agent_present && provider == "codex";
    if child_mode {
        let child_id = params
            .and_then(|value| value.get("turn"))
            .and_then(|turn| turn.get("id"))
            .and_then(Value::as_str)
            .map(Value::from)
            .unwrap_or(Value::Null);
        return Ok(json!({
            "cm": true,
            "cid": child_id,
            "turnId": Value::Null,
            "unprompted": false,
            "continues": [],
            "reports": [],
        }));
    }
    let turn_id = params
        .and_then(|value| value.get("turn"))
        .and_then(|turn| turn.get("id"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let unprompted = json_flag(params, "unprompted");
    let continues: Vec<Value> = if unprompted {
        params
            .and_then(|value| value.get("continues"))
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter(|value| value.is_string())
                    .cloned()
                    .collect()
            })
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let reports = if unprompted {
        task_report_pairs(params)
    } else {
        Vec::new()
    };
    if unprompted && let Some(id) = turn_id.as_deref() {
        let mut fields = Map::new();
        fields.insert("turnId".to_string(), Value::String(id.to_string()));
        fields.insert("origins".to_string(), Value::Array(continues.clone()));
        flow_call(flow, "sor", fields)?;
    }
    Ok(json!({
        "cm": false,
        "cid": Value::Null,
        "turnId": turn_id.map(Value::from).unwrap_or(Value::Null),
        "unprompted": unprompted,
        "continues": continues,
        "reports": reports,
    }))
}

fn notification_turn_completed_op(input: &Map<String, Value>) -> Result<Value, String> {
    let state = state_u64(input, "state")?;
    let flow = state_u64(input, "flow")?;
    let thread_id = optional_text(input, "threadId").unwrap_or("");
    let turn_id = optional_text(input, "turnId").unwrap_or("");
    let reported = optional_text(input, "reported").unwrap_or("completed");
    let no_answer = flag(input, "noAnswer");
    let turn_stopped = flag(input, "turnStopped");
    let quiet_empty = set_has(state, "quietEmptyAnswers", turn_id)?;
    let quiet_stop = set_has(state, "quietStops", turn_id)?;
    let turn_error = state_has(state, "turnErrors", turn_id)?;
    let stalled = state_get(state, "compactionFailures", turn_id)?
        .get("stalled")
        .and_then(Value::as_bool)
        == Some(true);
    let moves_backup = state_get(state, "failoverTurns", turn_id)?
        .get("movesToBackup")
        .and_then(Value::as_bool)
        == Some(true);
    let mut fields = Map::new();
    fields.insert("reported".to_string(), Value::String(reported.to_string()));
    fields.insert("noAnswer".to_string(), Value::Bool(no_answer));
    fields.insert("qe".to_string(), Value::Bool(quiet_empty));
    fields.insert("qs".to_string(), Value::Bool(quiet_stop));
    fields.insert("te".to_string(), Value::Bool(turn_error));
    fields.insert("st".to_string(), Value::Bool(stalled));
    fields.insert("mv".to_string(), Value::Bool(moves_backup));
    fields.insert("ts".to_string(), Value::Bool(turn_stopped));
    let status_plan = flow_call(flow, "tcs", fields)?;
    let status = status_plan
        .get("status")
        .and_then(Value::as_str)
        .unwrap_or(reported)
        .to_string();
    let mut attention_fields = Map::new();
    attention_fields.insert("status".to_string(), Value::String(status.clone()));
    attention_fields.insert("reported".to_string(), Value::String(reported.to_string()));
    attention_fields.insert("noAnswer".to_string(), Value::Bool(no_answer));
    attention_fields.insert("turnError".to_string(), Value::Bool(turn_error));
    let attention = flow_call(flow, "atp", attention_fields)?;
    let observed_matches =
        state_get(state, "observedCompactions", thread_id)? == Value::String(turn_id.to_string());
    if observed_matches {
        state_delete(state, "observedCompactions", thread_id)?;
    }
    Ok(json!({
        "status": status,
        "fs": json_flag(Some(&attention), "failureSignal"),
        "cc": json_flag(Some(&attention), "clearCompleted"),
        "completed": json_flag(Some(&attention), "completed"),
        "observed": observed_matches,
    }))
}

fn notification_turn_continues_op(input: &Map<String, Value>) -> Result<Value, String> {
    let flow = state_u64(input, "flow")?;
    let turn_id = optional_text(input, "turnId").unwrap_or("");
    let params = input.get("params");
    let existing = input
        .get("existing")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let current_reports = input
        .get("reports")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let origin = params
        .and_then(|value| value.get("continues"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let report = params
        .and_then(|value| value.get("report"))
        .and_then(Value::as_str)
        .map(str::to_string);
    let continues: Vec<Value> = if origin.is_some() && !existing.is_empty() {
        let mut items = existing.clone();
        if let Some(value) = origin.as_ref() {
            items.push(Value::String(value.clone()));
        }
        items
    } else {
        Vec::new()
    };
    let mut reports: Vec<Value> = current_reports;
    if let (Some(origin_value), Some(report_value)) = (origin.as_ref(), report.as_ref())
        && !continues.is_empty()
    {
        let mut found = false;
        for entry in &mut reports {
            if let Some(pair) = entry.as_array_mut()
                && pair.first().and_then(Value::as_str) == Some(origin_value.as_str())
            {
                if let Some(texts) = pair.get_mut(1).and_then(Value::as_array_mut) {
                    texts.push(Value::String(report_value.clone()));
                } else {
                    pair.push(Value::Array(vec![Value::String(report_value.clone())]));
                }
                found = true;
                break;
            }
        }
        if !found {
            reports.push(Value::Array(vec![
                Value::String(origin_value.clone()),
                Value::Array(vec![Value::String(report_value.clone())]),
            ]));
        }
    }
    if continues.is_empty() {
        reports.clear();
    }
    if let Some(origin_value) = origin.as_ref() {
        let mut sog = Map::new();
        sog.insert("turnId".to_string(), Value::String(turn_id.to_string()));
        let previous = flow_call(flow, "sog", sog)?;
        let mut origins: Vec<Value> = previous
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|id| Value::String(id.to_string()))
                    .collect()
            })
            .unwrap_or_default();
        origins.push(Value::String(origin_value.clone()));
        let mut sor = Map::new();
        sor.insert("turnId".to_string(), Value::String(turn_id.to_string()));
        sor.insert("origins".to_string(), Value::Array(origins));
        flow_call(flow, "sor", sor)?;
    }
    Ok(json!({
        "c": continues,
        "r": reports,
    }))
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    let value = match op {
        "turnLogic.memoryDrainGate" => memory_drain_gate(input)?,
        "turnLogic.memoryToldDecision" => memory_told_decision(input)?,
        "turnLogic.memoryTurnLimit" => memory_turn_limit(input)?,
        "turnLogic.memorySampledPlan" => memory_sampled_plan(input)?,
        "turnLogic.memoryNoticeSuppressed" => memory_notice_suppressed(input)?,
        "turnLogic.notificationError" => error_notification(input)?,
        "turnLogic.notificationItem" => notification_item_op(input)?,
        "turnLogic.completionEnter" => completion_enter_op(input)?,
        "turnLogic.finishCheckSerialize" => finish_check_serialize_op(input)?,
        "turnLogic.finishCheckBuild" => finish_check_build_op(input)?,
        "turnLogic.turnStarted" => notification_turn_started_op(input)?,
        "turnLogic.turnCompleted" => notification_turn_completed_op(input)?,
        "turnLogic.turnContinues" => notification_turn_continues_op(input)?,
        "turnLogic.turnMessageFields" => turn_message_fields_op(input)?,
        "turnLogic.dropEmptyAttempts" => drop_empty_attempts_op(input)?,
        "turnLogic.isEmptyAttemptText" => is_empty_attempt_text_op(input)?,
        "turnLogic.isRepeatedWork" => is_repeated_work_op(input)?,
        "turnLogic.teammateReply" => teammate_reply_op(input)?,
        "turnLogic.turnFailureNotice" => turn_failure_notice_op(input)?,
        "turnLogic.commandLine" => command_line_op(input)?,
        "turnLogic.isReplyAnswer" => is_reply_answer_op(input)?,
        "turnLogic.hasText" => has_text_op(input)?,
        "turnLogic.showsOutput" => shows_output_op(input)?,
        "turnLogic.subagentStates" => subagent_states_op(input)?,
        "turnLogic.startedTaskReports" => started_task_reports_op(input)?,
        "turnLogic.isStreamingDelta" => is_streaming_delta_op(input)?,
        "turnLogic.isRefusedGeminiToken" => is_refused_gemini_token_op(input)?,
        "turnLogic.failedTurnImages" => failed_turn_images_op(input)?,
        "turnLogic.safetyBlockText" => safety_block_text_op(input)?,
        "turnLogic.dropSkippedWelcome" => drop_skipped_welcome_op(input)?,
        "turnLogic.teammateWorksInBackground" => teammate_works_in_background_op(input)?,
        _ => return Err(invalid()),
    };
    value_result(value)
}
