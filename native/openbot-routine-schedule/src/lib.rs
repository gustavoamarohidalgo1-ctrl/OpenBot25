pub mod schedule;

use schedule::{
    NextSpec, Occurrences, Problem, Zone, lenient_spec, next_valid, number_field, once_instant, parse_zone,
    validated_spec,
};
use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn as_str(value: &Value) -> Option<&str> {
    value.as_str()
}

fn code(problem: Problem) -> String {
    format!("{problem:?}")
}

fn run_simple_ops(request: &Value) -> Result<Option<Value>, String> {
    let op = as_str(request.get("op").unwrap_or(&Value::Null)).unwrap_or("");
    let mut result = Map::new();
    match op {
        "prepareSchedules" => {
            let graph = request.get("graph").and_then(Value::as_object).cloned().unwrap_or_default();
            let mut out = graph.clone();
            if request.get("anySchedule") == Some(&Value::Bool(true)) {
                let prepared = request.get("prepared").and_then(Value::as_array).cloned().unwrap_or_default();
                if let Some(nodes) = out.get_mut("nodes").and_then(Value::as_array_mut) {
                    for entry in &prepared {
                        let index = entry.get("index").and_then(Value::as_i64).unwrap_or(-1);
                        if index < 0 {
                            continue;
                        }
                        if let Some(node) = nodes.get_mut(index as usize).and_then(Value::as_object_mut) {
                            node.insert(
                                "schedule".to_string(),
                                entry.get("schedule").cloned().unwrap_or(Value::Null),
                            );
                        }
                    }
                }
            }
            result.insert("value".to_string(), Value::String(Value::Object(out).to_string()));
        }
        "queuedRunReason" => {
            let hold = as_str(request.get("hold").unwrap_or(&Value::Null)).unwrap_or("");
            let known = request
                .get("knownReasons")
                .and_then(Value::as_array)
                .ok_or_else(|| "invalidRequest".to_string())?;
            let found = known.iter().find_map(|entry| {
                let pair = entry.as_array()?;
                if pair.len() == 2 && pair[0].as_str() == Some(hold) {
                    pair[1].as_str().map(str::to_string)
                } else {
                    None
                }
            });
            result.insert(
                "value".to_string(),
                Value::String(found.unwrap_or_else(|| format!("Waiting in the agent's queue ({hold})."))),
            );
        }
        "waitWakeKey" => {
            let run_delivery_id = as_str(request.get("runDeliveryId").unwrap_or(&Value::Null))
                .ok_or_else(|| "invalidRequest".to_string())?;
            let task_id = as_str(request.get("taskId").unwrap_or(&Value::Null)).unwrap_or("chat");
            result.insert(
                "value".to_string(),
                Value::String(format!("routine-wait:{run_delivery_id}:{task_id}")),
            );
        }
        "skippedRuns" => {
            let scheduled_for = as_str(request.get("scheduledFor").unwrap_or(&Value::Null))
                .ok_or_else(|| "invalidRequest".to_string())?;
            let until = as_str(request.get("until").unwrap_or(&Value::Null)).map(str::to_string);
            let count = request.get("count").and_then(Value::as_u64).ok_or_else(|| "invalidRequest".to_string())?;
            let limit = request.get("limit").and_then(Value::as_u64).ok_or_else(|| "invalidRequest".to_string())?;
            let mut skipped = Map::new();
            skipped.insert("scheduledFor".to_string(), Value::String(scheduled_for.to_string()));
            if let Some(until) = until {
                skipped.insert("until".to_string(), Value::String(until));
            }
            if count > limit {
                skipped.insert("moreThan".to_string(), Value::from(limit));
            } else {
                skipped.insert("count".to_string(), Value::from(count));
            }
            result.insert("skipped".to_string(), Value::Object(skipped));
        }
        "checkingKey" => {
            let agent_id = as_str(request.get("agentId").unwrap_or(&Value::Null))
                .ok_or_else(|| "invalidRequest".to_string())?;
            let routine_id = as_str(request.get("routineId").unwrap_or(&Value::Null))
                .ok_or_else(|| "invalidRequest".to_string())?;
            result.insert(
                "value".to_string(),
                Value::String(format!("{agent_id}\u{0}{routine_id}")),
            );
        }
        _ => return Ok(None),
    }
    Ok(Some(Value::Object(result)))
}

fn rs_op_retries_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let eligible = flag("runFound")
        && flag("runScheduled")
        && !flag("runHasSource")
        && flag("runStatusEligible")
        && flag("routineFound")
        && flag("missedRunOnce")
        && flag("triggerIsSchedule")
        && flag("triggerIdMatches")
        && !flag("routineUpdatedAfterRun");
    let retries = if !eligible {
        false
    } else if flag("triggerOnce") {
        true
    } else {
        flag("routineActive") && flag("nextRunInFuture") && !flag("hasLaterScheduled")
    };
    let mut out = Map::new();
    out.insert("retries".to_string(), Value::Bool(retries));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn rs_op_mutation_route(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let use_direct = record.get("recordConversationEventFalse") == Some(&Value::Bool(true));
    let mut out = Map::new();
    out.insert("useDirect".to_string(), Value::Bool(use_direct));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn rs_op_transition_retry_decision(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let text = |key: &str| record.get(key).and_then(Value::as_str).unwrap_or("");
    let current_status = text("currentStatus");
    let target = text("targetStatus");
    let proceed = flag("deliveryIdPresent")
        && flag("currentFound")
        && current_status != target
        && ((target == "running" && current_status == "needs-attention")
            || (target == "needs-attention" && current_status == "running"));
    let mut out = Map::new();
    out.insert("proceed".to_string(), Value::Bool(proceed));
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Object(out));
    Ok(Value::Object(result))
}

fn upcoming_occurrences(
    schedule: &Value,
    zone: &Zone,
    from_ms: i64,
    window_ms: i64,
    limit: usize,
) -> Result<Vec<i64>, Problem> {
    let end_ms = from_ms.saturating_add(window_ms);
    let mut occurrences: Vec<i64> = Vec::new();
    let spec = lenient_spec(schedule)?;
    if let NextSpec::Once { date, time } = &spec {
        let at = once_instant(date, time, zone)?;
        if at > from_ms && at < end_ms {
            occurrences.push(at);
        }
        return Ok(occurrences);
    }
    let mut after = from_ms;
    while occurrences.len() < limit {
        let next = next_valid(&spec, zone, after)?;
        if next >= end_ms {
            break;
        }
        occurrences.push(next);
        after = next.saturating_add(1);
    }
    Ok(occurrences)
}

fn run(request: Value) -> Result<Value, String> {
    if let Some(simple) = run_simple_ops(&request)? {
        return Ok(simple);
    }
    let op = as_str(request.get("op").unwrap_or(&Value::Null)).unwrap_or("").to_string();
    match op.as_str() {
        "transitionRetryDecision" => return rs_op_transition_retry_decision(&request),
        "routineMutationRoute" => return rs_op_mutation_route(&request),
        "retriesAfterRestart" => return rs_op_retries_decision(&request),
        _ => {}
    }
    let schedule = request.get("schedule").cloned().ok_or_else(|| "invalidRequest".to_string())?;
    let zone = parse_zone(&request).ok_or_else(|| "invalidRequest".to_string())?;
    let number = |key: &str| number_field(&request, key).ok_or_else(|| "invalidRequest".to_string());
    let mut result = Map::new();
    match op.as_str() {
        "nextValid" => {
            let after_ms = number("afterMs")?;
            let spec = lenient_spec(&schedule).map_err(code)?;
            result.insert("nextMs".to_string(), Value::Number(next_valid(&spec, &zone, after_ms).map_err(code)?.into()));
        }
        "collapse" => {
            let spec = validated_spec(&schedule, &zone).map_err(code)?;
            let found = Occurrences::find(&spec, &zone, number("fromMs")?, number("nowMs")?, 2).map_err(code)?;
            result.insert("scheduledForMs".to_string(), found.last.into());
            result.insert("nextMs".to_string(), found.next.into());
        }
        "upcomingOccurrences" => {
            let from_ms = number("fromMs")?;
            let window_ms = request
                .get("windowMs")
                .and_then(Value::as_f64)
                .map(|value| value as i64)
                .unwrap_or(7 * 24 * 60 * 60 * 1000);
            let limit = request
                .get("limit")
                .and_then(Value::as_u64)
                .unwrap_or(400)
                .min(10_000) as usize;
            let occurrences = upcoming_occurrences(&schedule, &zone, from_ms, window_ms, limit).map_err(code)?;
            result.insert(
                "occurrences".to_string(),
                Value::Array(
                    occurrences
                        .into_iter()
                        .map(|value| Value::Number(value.into()))
                        .collect(),
                ),
            );
        }
        _ => return Err("invalidRequest".to_string()),
    }
    Ok(Value::Object(result))
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_routine_schedule_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_routine_schedule_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
