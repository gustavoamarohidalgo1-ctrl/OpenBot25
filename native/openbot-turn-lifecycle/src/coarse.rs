use serde_json::{Map, Value};

fn flag(request: &Value, key: &str) -> bool {
    request.get(key) == Some(&Value::Bool(true))
}

fn text(request: &Value, key: &str) -> Option<String> {
    request.get(key).and_then(Value::as_str).map(str::to_string)
}

fn truthy(value: &Option<String>) -> bool {
    value.as_deref().is_some_and(|item| !item.is_empty())
}

fn blank() -> Map<String, Value> {
    let mut out = Map::new();
    out.insert("action".to_string(), Value::String(String::new()));
    out.insert("log".to_string(), Value::String(String::new()));
    for key in [
        "accountSettingsLog",
        "setTurnError",
        "addFreshSession",
        "safetyBlocked",
        "setLimitedBackup",
        "setLimitedPlan",
        "usageMarkFailed",
        "usageFailover",
        "usageEmitError",
        "poolMarkFailed",
    ] {
        out.insert(key.to_string(), Value::Bool(false));
    }
    out.insert("retryAttempts".to_string(), Value::Null);
    out.insert("openBotStop".to_string(), Value::Null);
    out.insert("limitedPlanValue".to_string(), Value::Null);
    out.insert("usageTaskId".to_string(), Value::Null);
    out
}

fn finish(mut out: Map<String, Value>, action: &str) -> Result<Value, String> {
    out.insert("action".to_string(), Value::String(action.to_string()));
    Ok(Value::Object(out))
}

pub(super) fn error_notification(request: &Value) -> Result<Value, String> {
    let method = text(request, "method").unwrap_or_default();
    let provider = text(request, "provider").unwrap_or_default();
    let cause = text(request, "causeCode").unwrap_or_default();
    let error_info = text(request, "errorInfo");
    let agent = text(request, "agentId");
    let agent_truthy = truthy(&agent);
    let thread = text(request, "threadId");
    let thread_truthy = truthy(&thread);
    let turn = text(request, "errorTurnId");
    let turn_present = turn.is_some();
    let turn_truthy = truthy(&turn);
    let running = flag(request, "runningHasTurn");
    let limited_has = flag(request, "limitedHas");
    let error_empty = method == "error" && cause == "empty_answer";
    let mut out = blank();
    if method == "warning" && flag(request, "nonActionableWarning") {
        return finish(out, "ignoredWarning");
    }
    if flag(request, "willRetry") {
        return finish(out, "willRetry");
    }
    if error_empty && agent_truthy && thread_truthy && turn_truthy && flag(request, "quietNoUpdate") {
        out.insert(
            "log".to_string(),
            Value::String("A quiet turn ended with no answer after its no-update call.".to_string()),
        );
        return finish(out, "quietEmpty");
    }
    if error_empty && agent_truthy && turn_truthy && flag(request, "answeredOrUnasked") {
        out.insert(
            "log".to_string(),
            Value::String("A turn that answered its teammate requests ended with no text.".to_string()),
        );
        return finish(out, "quietEmpty");
    }
    if error_empty && agent_truthy && turn_truthy && flag(request, "silentTaskReport") {
        out.insert(
            "log".to_string(),
            Value::String("A turn for a task report ended quietly.".to_string()),
        );
        return finish(out, "quietEmpty");
    }
    out.insert(
        "accountSettingsLog".to_string(),
        Value::Bool(flag(request, "accountSettingsFailure")),
    );
    if method == "error" && turn_truthy && running {
        out.insert("setTurnError".to_string(), Value::Bool(true));
        if let Some(attempts) = request.get("retryAttempts").and_then(Value::as_f64)
            && attempts > 0.0
        {
            out.insert("retryAttempts".to_string(), Value::from(attempts.round() as i64));
        }
        if cause == "stalled" || flag(request, "stoppedByOpenbot") {
            out.insert(
                "openBotStop".to_string(),
                Value::String(if cause == "turn_limit" { "toolLoop" } else { "stalled" }.to_string()),
            );
        }
        out.insert(
            "addFreshSession".to_string(),
            Value::Bool(flag(request, "freshSession")),
        );
        if flag(request, "contextOverflow") && !flag(request, "compactionTurnForError") {
            return finish(out, "contextFull");
        }
        if flag(request, "refusedSession") {
            return finish(out, "return");
        }
        let safety = (provider == "codex"
            && matches!(error_info.as_deref(), Some("cyberPolicy") | Some("misalignmentPolicyViolation")))
            || (provider == "claude" && flag(request, "contentBlocked"));
        if safety {
            out.insert("safetyBlocked".to_string(), Value::Bool(true));
            return finish(out, "return");
        }
    }
    let backup_ready = request.get("backupReadyAt").and_then(Value::as_f64);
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
    let limited_now = limited_has || set_limited_backup;
    let plan_limit = flag(request, "planLimitDiagnostic")
        || (error_info.as_deref() == Some("usageLimitExceeded") && !flag(request, "balanceDiagnostic"));
    let excluded_provider = matches!(
        provider.as_str(),
        "antigravity" | "cursor" | "opencode" | "kimi"
    );
    let usage_condition = error_info.as_deref() == Some("usageLimitExceeded")
        || (flag(request, "usageLimitDiagnostic")
            && ((!excluded_provider && flag(request, "reportsUsage"))
                || flag(request, "planLimitDiagnostic")))
        || (turn_present && limited_now);
    if usage_condition {
        let set_limited_plan =
            plan_limit && method == "error" && turn_truthy && running;
        let limited_after_plan = limited_now || set_limited_plan;
        out.insert(
            "setLimitedPlan".to_string(),
            Value::Bool(set_limited_plan),
        );
        if set_limited_plan {
            let named_reset = request
                .get("resetDelayMs")
                .and_then(Value::as_f64)
                .map(|delay| {
                    let now = request.get("now").and_then(Value::as_f64).unwrap_or(0.0);
                    ((now + delay + 60_000.0) / 1_000.0).ceil() as i64
                });
            let existing = request
                .get("limitedExisting")
                .filter(|value| value.is_number())
                .cloned();
            if let Some(value) = existing {
                out.insert("limitedPlanValue".to_string(), value);
            } else if let Some(value) = named_reset {
                out.insert("limitedPlanValue".to_string(), Value::from(value));
            }
        }
        let mark_failed = method == "error"
            && provider == "codex"
            && error_info.as_deref() == Some("usageLimitExceeded")
            && !plan_limit
            && flag(request, "workspaceCredits")
            && agent_truthy
            && turn_present
            && running
            && flag(request, "poolMovesOffAccount");
        out.insert(
            "usageMarkFailed".to_string(),
            Value::Bool(mark_failed),
        );
        let failover = method == "error"
            && agent_truthy
            && turn_present
            && running
            && !limited_after_plan
            && flag(request, "mayHoldError");
        out.insert("usageFailover".to_string(), Value::Bool(failover));
        let held = plan_limit || (turn_present && limited_after_plan);
        let task_id = request
            .get("taskId")
            .and_then(Value::as_str)
            .map(str::to_string);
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
        out.insert(
            "usageEmitError".to_string(),
            Value::Bool(emit_error),
        );
        return finish(out, "usage");
    }
    if method == "error"
        && agent_truthy
        && thread_truthy
        && turn_present
        && running
        && flag(request, "observedCompactionMatches")
        && matches!(cause.as_str(), "network" | "timeout")
        && !(flag(request, "runningActedFalse") && flag(request, "mayFailOver"))
    {
        return finish(out, "compactionFailed");
    }
    if method == "error"
        && agent_truthy
        && turn_present
        && running
        && ((provider == "claude" && cause == "provider_exited") || flag(request, "answerCutOff"))
    {
        return finish(out, "answerCutOff");
    }
    let pool_mark = method == "error"
        && agent_truthy
        && turn_present
        && running
        && flag(request, "poolPassOver")
        && !flag(request, "refusedGemini")
        && ((cause == "authentication" && flag(request, "mayFailOver"))
            || flag(request, "poolHasOtherAccount"));
    out.insert("poolMarkFailed".to_string(), Value::Bool(pool_mark));
    let failover = method == "error"
        && agent_truthy
        && turn_present
        && running
        && flag(request, "failoverCause")
        && ((cause == "empty_answer" && !flag(request, "compactionTurnForError"))
            || flag(request, "refusedGemini")
            || flag(request, "mayHoldError"));
    if failover {
        return finish(out, "failover");
    }
    if method == "warning" && flag(request, "warningNoText") {
        return finish(out, "warningNoText");
    }
    finish(out, "final")
}

pub(super) fn finish_check_outcome(request: &Value) -> Result<Value, String> {
    let mut out = Map::new();
    if !flag(request, "resultPresent") || !flag(request, "mayContinue") {
        out.insert("action".to_string(), Value::String("null".to_string()));
        out.insert("logRoutineOnly".to_string(), Value::Bool(false));
        out.insert("gap".to_string(), Value::Null);
        return Ok(Value::Object(out));
    }
    let gap = request.get("gapText").and_then(Value::as_str);
    let suppress = gap.is_some() && flag(request, "userTurn") && flag(request, "gapIsRoutineOnlyTool");
    out.insert(
        "action".to_string(),
        Value::String(if suppress { "null" } else { "gap" }.to_string()),
    );
    out.insert("logRoutineOnly".to_string(), Value::Bool(suppress));
    out.insert(
        "gap".to_string(),
        gap.map(|text| Value::String(text.to_string())).unwrap_or(Value::Null),
    );
    Ok(Value::Object(out))
}

pub(super) fn no_answer_replays(request: &Value) -> Result<Value, String> {
    let all = request
        .get("items")
        .and_then(Value::as_array)
        .is_some_and(|items| {
            items.iter().all(|item| {
                flag(item, "restartedResult")
                    && flag(item, "hasRestartedTurnId")
                    && flag(item, "answeredRequestIdNotNull")
            })
        });
    let mut out = Map::new();
    out.insert("all".to_string(), Value::Bool(all));
    Ok(Value::Object(out))
}
