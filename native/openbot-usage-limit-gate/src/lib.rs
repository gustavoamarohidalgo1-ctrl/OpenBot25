use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const USAGE_LIMIT_RECHECK_MS: f64 = 15.0 * 60_000.0;
const RESET_GRACE_MS: f64 = 30_000.0;
const PROVIDER_FAILURE_HOLD_MS: f64 = 10.0 * 60_000.0;
const REFUSED_CREDENTIAL_HOLD_MAX_MS: f64 = 60.0 * 60_000.0;
const MAX_TIMER_MS: f64 = 2_147_483_647.0;

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn ug_value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn number_value(value: f64) -> Result<Value, String> {
    serde_json::Number::from_f64(value)
        .map(Value::Number)
        .ok_or_else(invalid)
}

fn required_object(request: &Value) -> Result<&Map<String, Value>, String> {
    request.as_object().ok_or_else(invalid)
}

fn required_string(record: &Map<String, Value>, field: &str) -> Result<String, String> {
    record
        .get(field)
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(invalid)
}

fn nullable_string(record: &Map<String, Value>, field: &str) -> Result<Option<String>, String> {
    match record.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        _ => Err(invalid()),
    }
}

fn required_number(record: &Map<String, Value>, field: &str) -> Result<f64, String> {
    record
        .get(field)
        .and_then(Value::as_f64)
        .filter(|value| value.is_finite())
        .ok_or_else(invalid)
}

fn nullable_number(record: &Map<String, Value>, field: &str) -> Result<Option<f64>, String> {
    match record.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => value
            .as_f64()
            .filter(|number| number.is_finite())
            .map(Some)
            .ok_or_else(invalid),
    }
}

fn required_bool(record: &Map<String, Value>, field: &str) -> Result<bool, String> {
    match record.get(field) {
        Some(Value::Bool(flag)) => Ok(*flag),
        _ => Err(invalid()),
    }
}

fn ug_op_limit_key(request: &Value) -> Result<Value, String> {
    let record = required_object(request)?;
    let provider = required_string(record, "provider")?;
    let account = nullable_string(record, "accountId")?.unwrap_or_default();
    let model = required_string(record, "model")?;
    ug_value_result(Value::String(limit_key(&provider, Some(&account), &model)))
}

pub fn limit_key(provider: &str, account: Option<&str>, model: &str) -> String {
    let account = account.unwrap_or_default();
    format!("{provider}\0{account}\0{model}")
}

pub fn future_reset(value: Option<f64>, now: f64) -> Option<f64> {
    value.filter(|reset| reset * 1_000.0 > now)
}

fn ug_op_future_reset(request: &Value) -> Result<Value, String> {
    let record = required_object(request)?;
    let value = nullable_number(record, "value")?;
    let now = required_number(record, "nowMs")?;
    ug_value_result(Value::from(future_reset(value, now)))
}

fn ug_op_reset_elapsed(request: &Value) -> Result<Value, String> {
    let record = required_object(request)?;
    let resets_at = nullable_number(record, "resetsAt")?;
    let now = required_number(record, "nowMs")?;
    let elapsed = matches!(resets_at, Some(reset) if reset * 1_000.0 + RESET_GRACE_MS <= now);
    ug_value_result(Value::Bool(elapsed))
}

fn ug_op_refused_hold(request: &Value) -> Result<Value, String> {
    let record = required_object(request)?;
    let now = required_number(record, "nowMs")?;
    let held = required_bool(record, "held")?;
    let last = match record.get("last") {
        None | Some(Value::Null) => None,
        Some(Value::Object(object)) => {
            let count = required_number(object, "count")?;
            let ends_at = required_number(object, "endsAt")?;
            Some((count, ends_at))
        }
        _ => return Err(invalid()),
    };
    let (count, ends_at, hold) = refused_hold(now, last, held);
    let mut out = Map::new();
    out.insert("count".to_string(), number_value(count)?);
    out.insert("endsAt".to_string(), number_value(ends_at)?);
    out.insert("hold".to_string(), number_value(hold)?);
    ug_value_result(Value::Object(out))
}

pub fn refused_hold(now: f64, last: Option<(f64, f64)>, held: bool) -> (f64, f64, f64) {
    let count = match last {
        None => 1.0,
        Some((_, ends_at)) if ends_at + REFUSED_CREDENTIAL_HOLD_MAX_MS < now => 1.0,
        Some((count, _)) if held => count,
        Some((count, _)) => count + 1.0,
    };
    let scaled = PROVIDER_FAILURE_HOLD_MS * 2_f64.powf(count - 1.0);
    let hold = scaled.min(REFUSED_CREDENTIAL_HOLD_MAX_MS);
    let ends_at = match last {
        Some((_, previous)) => previous.max(now + hold),
        None => 0.0_f64.max(now + hold),
    };
    (count, ends_at, hold)
}

pub fn failure_end(now: f64, previous: f64, reset_delay: Option<f64>, refused_hold: Option<f64>, permanent: bool) -> f64 {
    if permanent {
        return f64::INFINITY;
    }
    let base_hold = refused_hold.unwrap_or(PROVIDER_FAILURE_HOLD_MS);
    let hold = base_hold.max(reset_delay.unwrap_or(0.0) + RESET_GRACE_MS);
    previous.max(now + hold)
}

pub fn failure_delay(ends_at: f64, now: f64) -> f64 {
    (ends_at - now).min(MAX_TIMER_MS)
}

fn ug_op_failure_window(request: &Value) -> Result<Value, String> {
    let record = required_object(request)?;
    let now = required_number(record, "nowMs")?;
    let previous_ends_at = nullable_number(record, "previousEndsAt")?;
    let previous_infinite = required_bool(record, "previousInfinite")?;
    let reset_delay = nullable_number(record, "resetDelayMs")?;
    let refused_hold = nullable_number(record, "refusedHoldMs")?;
    let not_offered = required_bool(record, "notOffered")?;
    let unlicensed = required_bool(record, "unlicensed")?;
    let infinite = not_offered || unlicensed || previous_infinite;
    let mut out = Map::new();
    out.insert("infinite".to_string(), Value::Bool(infinite));
    if infinite {
        out.insert("endsAt".to_string(), Value::Null);
    } else {
        let ends_at = failure_end(now, previous_ends_at.unwrap_or(0.0), reset_delay, refused_hold, false);
        out.insert("endsAt".to_string(), number_value(ends_at)?);
    }
    ug_value_result(Value::Object(out))
}

fn ug_op_failure_delay(request: &Value) -> Result<Value, String> {
    let record = required_object(request)?;
    let now = required_number(record, "nowMs")?;
    let infinite = required_bool(record, "infinite")?;
    let delay = if infinite {
        MAX_TIMER_MS
    } else {
        let ends_at = nullable_number(record, "endsAt")?.ok_or_else(invalid)?;
        failure_delay(ends_at, now)
    };
    ug_value_result(number_value(delay)?)
}

fn ug_op_limit_delay(request: &Value) -> Result<Value, String> {
    let record = required_object(request)?;
    let now = required_number(record, "nowMs")?;
    let resets_at = nullable_number(record, "resetsAt")?;
    let read_blind = required_bool(record, "readBlind")?;
    let until_reset = match resets_at {
        Some(reset) => reset * 1_000.0 - now + RESET_GRACE_MS,
        None => USAGE_LIMIT_RECHECK_MS,
    };
    let delay = if read_blind {
        until_reset
    } else {
        until_reset.min(USAGE_LIMIT_RECHECK_MS)
    };
    ug_value_result(number_value(delay.clamp(0.0, MAX_TIMER_MS))?)
}

fn ug_op_return_delay(request: &Value) -> Result<Value, String> {
    let record = required_object(request)?;
    let now = required_number(record, "nowMs")?;
    let resets_at = required_number(record, "resetsAt")?;
    let until_reset = resets_at * 1_000.0 - now + RESET_GRACE_MS;
    ug_value_result(number_value(until_reset.clamp(0.0, USAGE_LIMIT_RECHECK_MS))?)
}

pub fn backup_wait_end(now: f64, deadlines: impl Iterator<Item = f64>) -> Option<f64> {
    let earliest = deadlines.filter(|end| *end > now).reduce(f64::min)?;
    Some(((now + PROVIDER_FAILURE_HOLD_MS).min(earliest) / 1_000.0).ceil())
}

pub fn backup_deadline(reached: Option<Option<f64>>, failure: Option<f64>, refusal: Option<f64>) -> f64 {
    let reset = reached.map_or(0.0, |at| at.unwrap_or(f64::INFINITY) * 1_000.0);
    failure.unwrap_or(0.0).max(refusal.unwrap_or(0.0)).max(reset)
}

fn ug_op_backup_wait_end(request: &Value) -> Result<Value, String> {
    let record = required_object(request)?;
    let now = required_number(record, "nowMs")?;
    let backups = record
        .get("backups")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut ends = Vec::new();
    for backup in backups {
        let item = backup.as_object().ok_or_else(invalid)?;
        if !required_bool(item, "found")? {
            continue;
        }
        let reached_present = required_bool(item, "reachedPresent")?;
        let reached_resets_at = nullable_number(item, "reachedResetsAt")?;
        let failure_infinite = required_bool(item, "failureInfinite")?;
        let failure_ends_at = nullable_number(item, "failureEndsAt")?;
        let refusal_ends_at = nullable_number(item, "refusalEndsAt")?;
        let reached = reached_present.then_some(reached_resets_at);
        let failure = if failure_infinite { Some(f64::INFINITY) } else { failure_ends_at };
        ends.push(backup_deadline(reached, failure, refusal_ends_at));
    }
    ug_value_result(Value::from(backup_wait_end(now, ends.into_iter())))
}

fn ug_op_spent_window_reset(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let now = record.get("nowSeconds").and_then(Value::as_f64).unwrap_or(0.0);
    let mut latest: Option<f64> = None;
    if let Some(windows) = record.get("windows").and_then(Value::as_array) {
        for window in windows {
            let used = window.get("usedPercent").and_then(Value::as_f64).unwrap_or(0.0);
            let Some(resets_at) = window.get("resetsAt").and_then(Value::as_f64) else {
                continue;
            };
            if used < 100.0 || resets_at <= now {
                continue;
            }
            latest = Some(match latest {
                None => resets_at,
                Some(best) => best.max(resets_at),
            });
        }
    }
    ug_value_result(latest.map(Value::from).unwrap_or(Value::Null))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "spentWindowReset" => ug_op_spent_window_reset(&request),
        "limitKey" => ug_op_limit_key(&request),
        "futureReset" => ug_op_future_reset(&request),
        "resetElapsed" => ug_op_reset_elapsed(&request),
        "refusedHold" => ug_op_refused_hold(&request),
        "failureWindow" => ug_op_failure_window(&request),
        "failureDelay" => ug_op_failure_delay(&request),
        "limitDelay" => ug_op_limit_delay(&request),
        "returnDelay" => ug_op_return_delay(&request),
        "backupWaitEnd" => ug_op_backup_wait_end(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_usage_limit_gate_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_usage_limit_gate_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
