use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

#[derive(Clone)]
struct Window {
    used_percent: f64,
    duration_mins: Option<f64>,
    resets_at: Option<f64>,
}

#[derive(Clone)]
struct Candidate {
    account_id: String,
    windows: Vec<Window>,
}

fn parse_window(value: &Value) -> Result<Option<Window>, String> {
    match value {
        Value::Null => Ok(None),
        Value::Object(record) => {
            let used_percent = match record.get("usedPercent") {
                Some(Value::Number(number)) => number.as_f64().ok_or_else(invalid)?,
                _ => return Err(invalid()),
            };
            let duration_mins = match record.get("windowDurationMins") {
                None | Some(Value::Null) => None,
                Some(Value::Number(number)) => Option::Some(number.as_f64().ok_or_else(invalid)?),
                Some(_) => return Err(invalid()),
            };
            let resets_at = match record.get("resetsAt") {
                None | Some(Value::Null) => None,
                Some(Value::Number(number)) => Option::Some(number.as_f64().ok_or_else(invalid)?),
                Some(_) => return Err(invalid()),
            };
            Ok(Option::Some(Window {
                used_percent,
                duration_mins,
                resets_at,
            }))
        }
        _ => Err(invalid()),
    }
}

fn parse_candidates(request: &Value) -> Result<Vec<Candidate>, String> {
    let raw = match request.get("candidates") {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut candidates = Vec::with_capacity(raw.len());
    for item in raw {
        let Value::Object(record) = item else { return Err(invalid()) };
        let account_id = match record.get("accountId") {
            Some(Value::String(text)) => text.clone(),
            _ => return Err(invalid()),
        };
        let mut windows = Vec::new();
        for field in ["primary", "secondary"] {
            let value = record.get(field).cloned().unwrap_or(Value::Null);
            if let Some(window) = parse_window(&value)? {
                windows.push(window);
            }
        }
        candidates.push(Candidate { account_id, windows });
    }
    Ok(candidates)
}

fn required_f64(request: &Value, field: &str) -> Result<f64, String> {
    match request.get(field) {
        Some(Value::Number(number)) => number.as_f64().ok_or_else(invalid),
        _ => Err(invalid()),
    }
}

fn required_bool(request: &Value, field: &str) -> Result<bool, String> {
    match request.get(field) {
        Some(Value::Bool(flag)) => Ok(*flag),
        _ => Err(invalid()),
    }
}

fn optional_string(request: &Value, field: &str) -> Result<Option<String>, String> {
    match request.get(field) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(invalid()),
    }
}

fn buffer_percent(window: &Window) -> f64 {
    match window.duration_mins {
        None => 10.0,
        Some(minutes) if minutes <= 1440.0 => 15.0,
        Some(_) => 5.0,
    }
}

fn used_now(window: &Window, now_seconds: f64) -> f64 {
    match window.resets_at {
        Some(resets_at) if resets_at <= now_seconds => 0.0,
        _ => window.used_percent,
    }
}

fn usable(candidate: &Candidate, now_seconds: f64) -> bool {
    candidate
        .windows
        .iter()
        .all(|window| used_now(window, now_seconds) < 100.0 - buffer_percent(window))
}

fn longest_reset(candidate: &Candidate, now_seconds: f64) -> Option<f64> {
    let mut longest: Option<&Window> = None;
    for window in &candidate.windows {
        let Some(resets_at) = window.resets_at else { continue };
        if resets_at <= now_seconds {
            continue;
        }
        let replace = match longest {
            None => true,
            Some(current) => {
                window.duration_mins.unwrap_or(0.0) > current.duration_mins.unwrap_or(0.0)
            }
        };
        if replace {
            longest = Option::Some(window);
        }
    }
    longest.and_then(|window| window.resets_at)
}

fn most_used(candidate: &Candidate, now_seconds: f64) -> f64 {
    candidate
        .windows
        .iter()
        .map(|window| used_now(window, now_seconds))
        .fold(0.0f64, f64::max)
}

fn least_used<'a>(candidates: &'a [Candidate], current: Option<&str>, now_seconds: f64) -> &'a Candidate {
    candidates
        .iter()
        .reduce(|best, candidate| {
            let candidate_used = most_used(candidate, now_seconds);
            let best_used = most_used(best, now_seconds);
            if candidate_used < best_used
                || (candidate_used == best_used && Some(candidate.account_id.as_str()) == current)
            {
                candidate
            } else {
                best
            }
        })
        .unwrap_or_else(|| unreachable!())
}

fn account_result(account_id: Option<String>) -> Value {
    let mut result = Map::new();
    result.insert(
        "accountId".to_string(),
        account_id.map(Value::String).unwrap_or(Value::Null),
    );
    Value::Object(result)
}

fn pick_pool_account(request: &Value) -> Result<Value, String> {
    let candidates = parse_candidates(request)?;
    let current = optional_string(request, "current")?;
    let now_seconds = required_f64(request, "nowSeconds")?;
    let open_only = required_bool(request, "openOnly")?;
    if candidates.is_empty() {
        return Ok(account_result(None));
    }
    let open: Vec<&Candidate> = candidates
        .iter()
        .filter(|candidate| usable(candidate, now_seconds))
        .collect();
    if open.is_empty() {
        if open_only {
            return Ok(account_result(None));
        }
        let picked = least_used(&candidates, current.as_deref(), now_seconds);
        return Ok(account_result(Option::Some(picked.account_id.clone())));
    }
    let rank = |candidate: &Candidate| longest_reset(candidate, now_seconds).unwrap_or(f64::INFINITY);
    let best = open.iter().reduce(|best, candidate| {
        let difference = rank(candidate) - rank(best);
        if rank(candidate) == rank(best) || difference.abs() < 600.0 {
            if Some(candidate.account_id.as_str()) == current.as_deref() {
                candidate
            } else {
                best
            }
        } else if difference < 0.0 {
            candidate
        } else {
            best
        }
    });
    Ok(account_result(best.map(|candidate| candidate.account_id.clone())))
}

fn room_left(candidate: &Candidate, now_seconds: f64) -> Option<f64> {
    if candidate.windows.is_empty() {
        return None;
    }
    candidate
        .windows
        .iter()
        .map(|window| 100.0 - buffer_percent(window) - used_now(window, now_seconds))
        .fold(f64::INFINITY, f64::min)
        .into()
}

fn pick_spread_pool_account(request: &Value) -> Result<Value, String> {
    let candidates = parse_candidates(request)?;
    let current = optional_string(request, "current")?;
    let now_seconds = required_f64(request, "nowSeconds")?;
    let open_only = required_bool(request, "openOnly")?;
    let agents_on: Vec<f64> = match request.get("agentsOn") {
        Some(Value::Array(items)) => {
            let mut values = Vec::with_capacity(items.len());
            for item in items {
                match item.as_f64() {
                    Some(value) => values.push(value),
                    None => return Err(invalid()),
                }
            }
            values
        }
        _ => return Err(invalid()),
    };
    if agents_on.len() != candidates.len() {
        return Err(invalid());
    }
    if candidates.is_empty() {
        return Ok(account_result(None));
    }
    let open_indices: Vec<usize> = candidates
        .iter()
        .enumerate()
        .filter(|(_, candidate)| usable(candidate, now_seconds))
        .map(|(index, _)| index)
        .collect();
    if open_indices.is_empty() {
        if open_only {
            return Ok(account_result(None));
        }
        let picked = least_used(&candidates, current.as_deref(), now_seconds);
        return Ok(account_result(Option::Some(picked.account_id.clone())));
    }
    let rooms: Vec<Option<f64>> = open_indices
        .iter()
        .map(|index| room_left(&candidates[*index], now_seconds))
        .collect();
    let read_rooms: Vec<f64> = rooms.iter().filter_map(|room| *room).collect();
    let unread_room = if read_rooms.is_empty() {
        50.0
    } else {
        read_rooms.iter().sum::<f64>() / read_rooms.len() as f64
    };
    let share = |position: usize| -> f64 {
        let index = open_indices[position];
        rooms[position].unwrap_or(unread_room) / (agents_on[index] + 1.0)
    };
    let mut best_position = 0usize;
    for position in 1..open_indices.len() {
        if share(position) > share(best_position) {
            best_position = position;
        }
    }
    if let Some(current_id) = current.as_deref()
        && let Some(stay_position) = open_indices
            .iter()
            .position(|index| candidates[*index].account_id == current_id)
        && share(best_position) <= share(stay_position) * 1.25
    {
        let stay = &candidates[open_indices[stay_position]];
        return Ok(account_result(Option::Some(stay.account_id.clone())));
    }
    let best = &candidates[open_indices[best_position]];
    Ok(account_result(Option::Some(best.account_id.clone())))
}

fn ap_op_longest_reset(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let now = record.get("nowSeconds").and_then(Value::as_f64).unwrap_or(0.0);
    let windows = record.get("windows").and_then(Value::as_array).cloned().unwrap_or_default();
    let mut longest: Option<(f64, f64)> = None;
    for window in &windows {
        let Some(resets_at) = window.get("resetsAt").and_then(Value::as_f64) else {
            continue;
        };
        if resets_at <= now {
            continue;
        }
        let duration = window.get("windowDurationMins").and_then(Value::as_f64).unwrap_or(0.0);
        match longest {
            None => longest = Some((resets_at, duration)),
            Some((_, best_duration)) if duration > best_duration => longest = Some((resets_at, duration)),
            _ => {}
        }
    }
    let mut result = Map::new();
    result.insert(
        "value".to_string(),
        longest.map(|(resets_at, _)| Value::from(resets_at)).unwrap_or(Value::Null),
    );
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "longestReset" => ap_op_longest_reset(&request),
        "pickPoolAccount" => pick_pool_account(&request),
        "pickSpreadPoolAccount" => pick_spread_pool_account(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_account_pool_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_account_pool_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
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
