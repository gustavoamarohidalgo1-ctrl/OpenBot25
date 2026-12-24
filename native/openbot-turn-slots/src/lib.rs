use serde_json::{Value, json};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

fn invalid() -> String {
    "invalidRequest".to_string()
}

#[derive(Eq, Ord, PartialEq, PartialOrd)]
struct Priority<'a> {
    from_agent: bool,
    created_at: &'a str,
    lane: &'a str,
}

fn priority<'a>(lane: &'a str, head: &'a Value) -> Option<Priority<'a>> {
    Some(Priority {
        from_agent: !head.get("person")?.as_bool()?,
        created_at: head.get("createdAt")?.as_str()?,
        lane,
    })
}

fn may_start(request: &Value) -> Option<Value> {
    let free = request.get("free")?.as_i64()?;
    let own = priority(request.get("lane")?.as_str()?, request.get("head")?)?;
    let mut ahead = 0;
    for entry in request.get("others")?.as_array()? {
        let lane = entry.get("lane")?.as_str()?;
        let head = entry.get("head")?;
        if !head.is_null() && priority(lane, head)? < own {
            ahead += 1;
        }
    }
    Some(json!({ "mayStart": ahead < free }))
}

fn minimum_slots(request: &Value) -> Option<Value> {
    let running = request.get("running")?.as_u64()?;
    let waiting = request.get("waiting")?.as_array()?;
    let mut ordered = Vec::with_capacity(waiting.len());
    for (index, entry) in waiting.iter().enumerate() {
        let key = priority(entry.get("lane")?.as_str()?, entry.get("head")?)?;
        ordered.push((key, index));
    }
    ordered.sort_unstable();
    let mut limits = vec![0; waiting.len()];
    let mut required = running;
    for (position, (key, index)) in ordered.iter().enumerate() {
        if position == 0 || ordered[position - 1].0 != *key {
            required = running.checked_add(position as u64 + 1)?;
        }
        limits[*index] = required;
    }
    Some(json!(limits))
}

pub fn decide(request: &Value) -> Option<Value> {
    match request.get("op")?.as_str()? {
        "mayStart" => may_start(request),
        "minimumSlots" => minimum_slots(request),
        "startsBefore" => {
            let side = |person: &str, created_at: &str, lane: &str| Priority {
                from_agent: request[person] != true,
                created_at: request[created_at].as_str().unwrap_or_default(),
                lane: request[lane].as_str().unwrap_or_default(),
            };
            let left = side("leftPerson", "leftCreatedAt", "leftLane");
            let right = side("rightPerson", "rightCreatedAt", "rightLane");
            Some(json!({ "value": left < right }))
        }
        _ => None,
    }
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    decide(&request).ok_or_else(invalid)
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_turn_slots_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(
    clippy::missing_safety_doc,
    reason = "The safety contract is in native/README.md"
)]
pub unsafe extern "C" fn openbot_turn_slots_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }
            .to_str()
            .map_err(|_| invalid())?;
        let value: Value = serde_json::from_str(text).map_err(|_| invalid())?;
        match run(value) {
            Ok(result) => Ok(serde_json::json!({ "ok": true, "result": result }).to_string()),
            Err(code) => Ok(serde_json::json!({ "code": code, "ok": false }).to_string()),
        }
    });
    let answer = match caught {
        Ok(Ok(text)) => text,
        Ok(Err(code)) => serde_json::json!({ "code": code, "ok": false }).to_string(),
        Err(_) => serde_json::json!({ "code": "internal", "ok": false }).to_string(),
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
