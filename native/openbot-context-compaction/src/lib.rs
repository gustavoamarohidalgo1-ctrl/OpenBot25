use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};


fn invalid() -> String {
    "invalidRequest".to_string()
}


fn field_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}


fn number_result(value: f64) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), serde_json::json!(value));
    Ok(Value::Object(result))
}


fn bool_result(value: bool) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}


fn cc_op_update_budget(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let number_of = |key: &str| record.get(key).and_then(Value::as_f64).unwrap_or(0.0);
    let used = number_of("usedTokens");
    let context_window = number_of("contextWindow");
    let compaction_window = number_of("compactionWindow");
    let mut budget = record
        .get("existing")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if budget.is_empty() {
        budget.insert("pending".to_string(), Value::Bool(false));
        budget.insert("phase".to_string(), Value::String("idle".to_string()));
        budget.insert("compactionTurnId".to_string(), Value::Null);
        budget.insert("lastCompactedTokens".to_string(), Value::Null);
        budget.insert("ineffectiveCompactions".to_string(), Value::from(0));
        budget.insert("failedCompactions".to_string(), Value::from(0));
        budget.insert("awaitingUsage".to_string(), Value::Bool(false));
        budget.insert("compactionResultTokens".to_string(), Value::Null);
        budget.insert("repeatedCompactions".to_string(), Value::from(0));
    }
    budget.insert("usedTokens".to_string(), Value::from(used));
    budget.insert("contextWindow".to_string(), Value::from(context_window));
    budget.insert("compactionWindow".to_string(), Value::from(compaction_window));
    let after_compaction = flag("afterCompaction");
    budget.insert("awaitingUsage".to_string(), Value::Bool(false));
    if after_compaction {
        budget.insert("compactionResultTokens".to_string(), Value::from(used));
    }
    let ratio = used / compaction_window;
    let pressured = ratio >= number_of("threshold");
    if !pressured {
        budget.insert("pending".to_string(), Value::Bool(false));
        budget.insert("lastCompactedTokens".to_string(), Value::Null);
        budget.insert("failedCompactions".to_string(), Value::from(0));
        if ratio < number_of("ineffectiveShare") {
            budget.insert("ineffectiveCompactions".to_string(), Value::from(0));
        }
    } else if budget.get("phase").and_then(Value::as_str) != Some("idle") {
        // keep phase-gated state unchanged
    } else if flag("stoppedFlag") {
        budget.insert("pending".to_string(), Value::Bool(false));
    } else if budget.get("lastCompactedTokens").and_then(Value::as_f64).map_or(false, |last| {
        used < last + number_of("minimumGrowthValue")
    }) {
        // not enough growth yet
    } else {
        budget.insert("pending".to_string(), Value::Bool(true));
    }
    let mut out = Map::new();
    out.insert("budget".to_string(), Value::Object(budget));
    out.insert("afterCompaction".to_string(), Value::Bool(after_compaction));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}


fn cc_op_check_compaction(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let number = |key: &str| record.get(key).and_then(Value::as_f64).unwrap_or(0.0);
    let used = number("usedTokens");
    let window = number("compactionWindow");
    let share = used / window;
    let ineffective_share = number("ineffectiveShare");
    let ineffective_limit = number("ineffectiveLimit");
    let current_count = number("ineffectiveCompactions");
    let (code, percent) = if share < ineffective_share {
        ("resetIneffective", share * 100.0)
    } else if current_count + 1.0 == ineffective_limit {
        ("incrementEmit", (share * 100.0).round())
    } else {
        ("incrementWarn", (share * 100.0).round())
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    out.insert(
        "percent".to_string(),
        if percent.is_finite() {
            Value::from(percent)
        } else {
            Value::Null
        },
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}


fn cc_op_expect_input_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let number = |key: &str| record.get(key).and_then(Value::as_f64).unwrap_or(0.0);
    let estimated = number("usedTokens")
        + (number("characters") / number("charactersPerToken")).ceil();
    let blocked = !flag("budgetFound")
        || flag("pending")
        || !flag("phaseIdle")
        || number("compactionWindow") <= 1.0
        || flag("stoppedFlag")
        || flag("lastCompactedBlocks");
    let code = if blocked {
        "returnEarly"
    } else if estimated / number("compactionWindow") < number("threshold") {
        "returnEarly"
    } else {
        "proceed"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    out.insert(
        "estimated".to_string(),
        if estimated.is_finite() {
            Value::from(estimated)
        } else {
            Value::Null
        },
    );
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}


fn cc_op_thread_snapshot_filter(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag_of = |item: &Value, key: &str| item.get(key) == Some(&Value::Bool(true));
    let display_empty = record.get("displayEmpty") == Some(&Value::Bool(true));
    let mut include: Vec<Value> = Vec::new();
    let mut handoff: Vec<Value> = Vec::new();
    if let Some(entries) = record.get("entries").and_then(Value::as_array) {
        for entry in entries {
            let offers = flag_of(entry, "offersCompaction");
            let included = flag_of(entry, "agentFound")
                && !(display_empty && !offers)
                && flag_of(entry, "displayFound");
            include.push(Value::Bool(included));
            handoff.push(Value::Bool(flag_of(entry, "handoffUsage")));
        }
    }
    let mut out = Map::new();
    out.insert("include".to_string(), Value::Array(include));
    out.insert("handoffUsage".to_string(), Value::Array(handoff));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}


fn cc_op_dispose_timer(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let present = record.get("timerPresent") == Some(&Value::Bool(true));
    let mut out = Map::new();
    out.insert("clearTimer".to_string(), Value::Bool(present));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}


fn cc_op_provider_retried_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let budget_phase = record
        .get("budgetPhase")
        .and_then(Value::as_str)
        .unwrap_or("");
    let already = budget_phase != "running"
        || !flag("holdAgentMatches")
        || !flag("holdClientPresent")
        || flag("alreadyRetried");
    let code = if !flag("isCompactionTurn") {
        "notCompactionTurn"
    } else if already {
        "alreadyRetrying"
    } else {
        "proceed"
    };
    let mut out = Map::new();
    out.insert("code".to_string(), Value::String(code.to_string()));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}


fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "providerRetriedDecision" => cc_op_provider_retried_decision(&request),
        "expectInputDecision" => cc_op_expect_input_decision(&request),
        "threadSnapshotFilter" => cc_op_thread_snapshot_filter(&request),
        "disposeTimer" => cc_op_dispose_timer(&request),
        "checkCompaction" => cc_op_check_compaction(&request),
        "updateBudget" => cc_op_update_budget(&request),
        "minimumGrowth" => {
            let context_window = request
                .get("contextWindow")
                .and_then(Value::as_f64)
                .ok_or_else(invalid)?;
            number_result((context_window * 0.05).floor().max(1024.0))
        }
        "compactionWindowFor" => {
            let context_window = request
                .get("contextWindow")
                .and_then(Value::as_f64)
                .ok_or_else(invalid)?;
            let threshold = request.get("threshold").and_then(Value::as_f64).ok_or_else(invalid)?;
            let size = request.get("size").and_then(Value::as_f64);
            let value = match size {
                None => context_window,
                Some(size) => (size / threshold).ceil().min(context_window),
            };
            number_result(value)
        }
        "stoppedKind" => {
            let ineffective = request.get("ineffective").and_then(Value::as_f64).ok_or_else(invalid)?;
            let failed = request.get("failed").and_then(Value::as_f64).ok_or_else(invalid)?;
            let ineffective_limit = request
                .get("ineffectiveLimit")
                .and_then(Value::as_f64)
                .ok_or_else(invalid)?;
            let failed_limit = request
                .get("failedLimit")
                .and_then(Value::as_f64)
                .ok_or_else(invalid)?;
            bool_result(ineffective >= ineffective_limit || failed >= failed_limit)
        }
        "unknownBudget" => {
            let mut budget = Map::new();
            budget.insert("usedTokens".to_string(), Value::from(0));
            budget.insert("contextWindow".to_string(), Value::from(1));
            budget.insert("compactionWindow".to_string(), Value::from(1));
            budget.insert("pending".to_string(), Value::Bool(false));
            budget.insert("phase".to_string(), Value::String("idle".to_string()));
            budget.insert("compactionTurnId".to_string(), Value::Null);
            budget.insert("lastCompactedTokens".to_string(), Value::Null);
            budget.insert("ineffectiveCompactions".to_string(), Value::from(0));
            budget.insert("failedCompactions".to_string(), Value::from(0));
            budget.insert("awaitingUsage".to_string(), Value::Bool(false));
            budget.insert("compactionResultTokens".to_string(), Value::Null);
            budget.insert("repeatedCompactions".to_string(), Value::from(0));
            let mut result = Map::new();
            result.insert("budget".to_string(), Value::Object(budget));
            Ok(Value::Object(result))
        }
        "compactsOnRequestMode" => {
            let mode = field_str(&request, "mode").unwrap_or("");
            bool_result(matches!(mode, "events" | "request" | "handoff"))
        }
        "compactsInSessionMode" => {
            let mode = field_str(&request, "mode").unwrap_or("");
            let on_demand = request.get("compactsOnDemand").and_then(Value::as_bool).unwrap_or(false);
            bool_result(
                mode == "events"
                    || mode == "request"
                    || (mode == "native" && on_demand),
            )
        }
        "compactsWhenAskedMode" => {
            let mode = field_str(&request, "mode").unwrap_or("");
            let on_demand = request.get("compactsOnDemand").and_then(Value::as_bool).unwrap_or(false);
            let has_reason = request.get("hasReason").and_then(Value::as_bool).unwrap_or(false);
            bool_result(
                matches!(mode, "events" | "request" | "handoff") || (has_reason && on_demand),
            )
        }
        "autoCompactShare" => {
            let threshold = request.get("threshold").and_then(Value::as_f64).ok_or_else(invalid)?;
            let context_window = request
                .get("contextWindow")
                .and_then(Value::as_f64)
                .ok_or_else(invalid)?;
            let size = request.get("size").and_then(Value::as_f64);
            let value = match size {
                None if context_window <= 0.0 => threshold,
                Some(size) if context_window > 0.0 => (size / context_window).min(threshold),
                _ => threshold,
            };
            number_result(value)
        }
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_context_compaction_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_context_compaction_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
