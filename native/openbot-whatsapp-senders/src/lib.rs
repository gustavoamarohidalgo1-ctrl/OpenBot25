use serde_json::{Map, Value};
use std::collections::HashMap;
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex};

static PAIRING_INSTANCES: LazyLock<Mutex<HashMap<u64, HashMap<String, Vec<PairingRequest>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_PAIRING_INSTANCE: AtomicU64 = AtomicU64::new(1);

struct PairingRequest {
    code: String,
    sender_id: String,
    name: String,
    expires_at: String,
    expires_at_ms: i64,
}

impl PairingRequest {
    fn to_value(&self) -> Value {
        serde_json::json!({
            "code": self.code,
            "senderId": self.sender_id,
            "name": self.name,
            "expiresAt": self.expires_at,
        })
    }
}

fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted - era * 146_097;
    let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let year = year_of_era + era * 400;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_prime = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
    let month = if month_prime < 10 { month_prime + 3 } else { month_prime - 9 };
    (if month <= 2 { year + 1 } else { year }, month, day)
}

fn format_epoch_ms(value: i64) -> Option<String> {
    let days = value.div_euclid(86_400_000);
    let within = value.rem_euclid(86_400_000);
    let (year, month, day) = civil_from_days(days);
    if !(0..=9999).contains(&year) {
        return None;
    }
    let hour = within / 3_600_000;
    let minute = (within % 3_600_000) / 60_000;
    let second = (within % 60_000) / 1_000;
    let millis = within % 1_000;
    Some(format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}.{millis:03}Z"
    ))
}

fn pairing_instance(request: &Value) -> Result<u64, String> {
    request
        .get("instance")
        .and_then(Value::as_u64)
        .ok_or_else(invalid)
}

fn purge_requests<'a>(
    workspaces: &'a mut HashMap<String, Vec<PairingRequest>>,
    workspace_id: &str,
    now_ms: Option<f64>,
) -> &'a mut Vec<PairingRequest> {
    let requests = workspaces.entry(workspace_id.to_string()).or_default();
    match now_ms {
        Some(now) if now.is_finite() => requests.retain(|request| request.expires_at_ms as f64 > now),
        _ => requests.clear(),
    }
    requests
}

fn pairing_op_create() -> Result<Value, String> {
    let id = NEXT_PAIRING_INSTANCE.fetch_add(1, Ordering::Relaxed);
    let mut guard = PAIRING_INSTANCES.lock().map_err(|_| invalid())?;
    guard.insert(id, HashMap::new());
    let mut result = Map::new();
    result.insert("instance".to_string(), Value::Number(id.into()));
    Ok(Value::Object(result))
}

fn pairing_op_drop(request: &Value) -> Result<Value, String> {
    let instance = pairing_instance(request)?;
    let mut guard = PAIRING_INSTANCES.lock().map_err(|_| invalid())?;
    guard.remove(&instance);
    Ok(Value::Object(Map::new()))
}

fn pairing_op_list(request: &Value) -> Result<Value, String> {
    let instance = pairing_instance(request)?;
    let workspace_id = string_field(request, "workspaceId")?;
    let now_ms = request.get("nowMs").and_then(Value::as_f64);
    let mut guard = PAIRING_INSTANCES.lock().map_err(|_| invalid())?;
    let workspaces = guard.get_mut(&instance).ok_or_else(invalid)?;
    let requests = purge_requests(workspaces, &workspace_id, now_ms);
    let mut result = Map::new();
    result.insert(
        "requests".to_string(),
        Value::Array(requests.iter().map(PairingRequest::to_value).collect()),
    );
    Ok(Value::Object(result))
}

fn pairing_op_request(request: &Value) -> Result<Value, String> {
    let instance = pairing_instance(request)?;
    let workspace_id = string_field(request, "workspaceId")?;
    let sender_id = string_field(request, "senderId")?;
    let name = string_field(request, "name")?;
    let code = string_field(request, "code")?;
    let now_ms = request.get("nowMs").and_then(Value::as_f64).ok_or_else(invalid)?;
    if !now_ms.is_finite() {
        return Err(invalid());
    }
    let ttl_ms = request.get("ttlMs").and_then(Value::as_f64).ok_or_else(invalid)?;
    let limit = request.get("limit").and_then(Value::as_u64).ok_or_else(invalid)? as usize;
    let name_limit = request
        .get("nameLimit")
        .and_then(Value::as_u64)
        .ok_or_else(invalid)? as usize;
    let mut guard = PAIRING_INSTANCES.lock().map_err(|_| invalid())?;
    let workspaces = guard.get_mut(&instance).ok_or_else(invalid)?;
    let live = purge_requests(workspaces, &workspace_id, Some(now_ms));
    if let Some(existing) = live.iter().find(|request| request.sender_id == sender_id) {
        let mut result = Map::new();
        result.insert("code".to_string(), Value::String(existing.code.clone()));
        result.insert("created".to_string(), Value::Bool(false));
        return Ok(Value::Object(result));
    }
    if live.len() >= limit {
        let mut result = Map::new();
        result.insert("code".to_string(), Value::Null);
        result.insert("created".to_string(), Value::Bool(false));
        return Ok(Value::Object(result));
    }
    let sliced = cut_utf16(&name, name_limit);
    let normalized = if sliced.is_empty() { sender_id.clone() } else { sliced.to_string() };
    let expires_ms = (now_ms + ttl_ms) as i64;
    let expires_at = format_epoch_ms(expires_ms).ok_or_else(invalid)?;
    live.push(PairingRequest {
        code: code.clone(),
        sender_id,
        name: normalized,
        expires_at,
        expires_at_ms: expires_ms,
    });
    let mut result = Map::new();
    result.insert("code".to_string(), Value::String(code));
    result.insert("created".to_string(), Value::Bool(true));
    Ok(Value::Object(result))
}

fn pairing_op_take(request: &Value) -> Result<Value, String> {
    let instance = pairing_instance(request)?;
    let workspace_id = string_field(request, "workspaceId")?;
    let code = string_field(request, "code")?;
    let now_ms = request.get("nowMs").and_then(Value::as_f64);
    let mut guard = PAIRING_INSTANCES.lock().map_err(|_| invalid())?;
    let workspaces = guard.get_mut(&instance).ok_or_else(invalid)?;
    let live = purge_requests(workspaces, &workspace_id, now_ms);
    let mut result = Map::new();
    if let Some(index) = live.iter().position(|request| request.code == code) {
        let found = live.remove(index);
        result.insert("request".to_string(), found.to_value());
    } else {
        result.insert("request".to_string(), Value::Null);
    }
    Ok(Value::Object(result))
}

fn pairing_op_clear(request: &Value) -> Result<Value, String> {
    let instance = pairing_instance(request)?;
    let workspace_id = string_field(request, "workspaceId")?;
    let mut guard = PAIRING_INSTANCES.lock().map_err(|_| invalid())?;
    let workspaces = guard.get_mut(&instance).ok_or_else(invalid)?;
    workspaces.remove(&workspace_id);
    Ok(Value::Object(Map::new()))
}

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn cut_utf16(text: &str, limit: usize) -> &str {
    let mut units = 0;
    for (index, ch) in text.char_indices() {
        units += ch.len_utf16();
        if units > limit {
            return &text[..index];
        }
    }
    text
}

fn string_field(parent: &Value, name: &str) -> Result<String, String> {
    match parent.get(name) {
        Some(Value::String(text)) => Ok(text.clone()),
        _ => Err(invalid()),
    }
}

fn nullable_string_field(parent: &Value, name: &str) -> Result<Option<String>, String> {
    match parent.get(name) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(invalid()),
    }
}

fn bool_field(parent: &Value, name: &str) -> Result<bool, String> {
    match parent.get(name) {
        Some(Value::Bool(value)) => Ok(*value),
        _ => Err(invalid()),
    }
}

fn string_list_field(parent: &Value, name: &str) -> Result<Vec<String>, String> {
    let raw = match parent.get(name) {
        Some(Value::Array(items)) => items,
        _ => return Err(invalid()),
    };
    let mut out = Vec::with_capacity(raw.len());
    for item in raw {
        match item {
            Value::String(text) => out.push(text.clone()),
            _ => return Err(invalid()),
        }
    }
    Ok(out)
}

fn is_digit(ch: char) -> bool {
    ch.is_ascii_digit()
}

fn brazil_form(number: &str) -> Option<String> {
    let chars: Vec<char> = number.chars().collect();
    if !chars.iter().all(|ch| is_digit(*ch)) {
        return None;
    }
    if chars.len() != 12 && chars.len() != 13 {
        return None;
    }
    if chars[0] != '5' || chars[1] != '5' {
        return None;
    }
    let area_first = chars[2];
    let area_second = chars[3];
    if !('1'..='9').contains(&area_first) || !('1'..='9').contains(&area_second) {
        return None;
    }
    let (nine, local_start) = if chars.len() == 13 {
        if chars[4] != '9' {
            return None;
        }
        (true, 5usize)
    } else {
        (false, 4usize)
    };
    let local: Vec<char> = chars[local_start..].to_vec();
    if local.len() != 8 || !('6'..='9').contains(&local[0]) {
        return None;
    }
    let area: String = chars[2..4].iter().collect();
    let local_text: String = local.iter().collect();
    if nine {
        Some(format!("55{area}{local_text}"))
    } else {
        Some(format!("55{area}9{local_text}"))
    }
}

fn mexico_form(number: &str) -> Option<String> {
    let chars: Vec<char> = number.chars().collect();
    if !chars.iter().all(|ch| is_digit(*ch)) {
        return None;
    }
    if chars.len() != 12 && chars.len() != 13 {
        return None;
    }
    if chars[0] != '5' || chars[1] != '2' {
        return None;
    }
    let (one, local_start) = if chars.len() == 13 {
        if chars[2] != '1' {
            return None;
        }
        (true, 3usize)
    } else {
        (false, 2usize)
    };
    let local: Vec<char> = chars[local_start..].to_vec();
    if local.len() != 10 || !('2'..='9').contains(&local[0]) {
        return None;
    }
    let local_text: String = local.iter().collect();
    if one {
        Some(format!("52{local_text}"))
    } else {
        Some(format!("521{local_text}"))
    }
}

fn number_forms(number: &str) -> Vec<String> {
    if let Some(alternate) = brazil_form(number) {
        return vec![number.to_string(), alternate];
    }
    if let Some(alternate) = mexico_form(number) {
        return vec![number.to_string(), alternate];
    }
    vec![number.to_string()]
}

fn any_form_in(number: &str, list: &[String]) -> bool {
    number_forms(number).iter().any(|form| list.contains(form))
}

fn sender_decision(request: &Value) -> Result<Value, String> {
    let own_number = bool_field(request, "ownNumber")?;
    let contacts = string_list_field(request, "contacts")?;
    let groups = string_list_field(request, "groups")?;
    let read_only = string_list_field(request, "readOnly")?;
    let is_group = bool_field(request, "isGroup")?;
    let chat_jid = string_field(request, "chatJid")?;
    let author_number = nullable_string_field(request, "authorNumber")?;
    let contact_number = nullable_string_field(request, "contactNumber")?;
    let is_self_chat = bool_field(request, "isSelfChat")?;
    let from_me = bool_field(request, "fromMe")?;

    let decision = if is_self_chat {
        "allow"
    } else {
        let allowed_group = is_group && groups.contains(&chat_jid);
        let allowed_contact = !is_group
            && contact_number
                .as_deref()
                .is_some_and(|number| any_form_in(number, &contacts));
        if from_me {
            if allowed_group || allowed_contact {
                "save"
            } else {
                "ignore"
            }
        } else if is_group {
            if !allowed_group {
                "ignore"
            } else if read_only.contains(&chat_jid) {
                "save"
            } else {
                "allow"
            }
        } else if let Some(author) = author_number.as_deref().filter(|value| !value.is_empty()) {
            if any_form_in(author, &contacts) {
                if any_form_in(author, &read_only) {
                    "save"
                } else {
                    "allow"
                }
            } else if own_number {
                "ignore"
            } else {
                "pair"
            }
        } else if own_number || author_number.as_deref().is_none_or(|value| value.is_empty()) {
            "ignore"
        } else {
            "pair"
        }
    };

    let mut result = Map::new();
    result.insert("type".to_string(), Value::String(decision.to_string()));
    Ok(Value::Object(result))
}

fn answers_every_message(request: &Value) -> Result<Value, String> {
    let every_message = string_list_field(request, "everyMessage")?;
    let read_only = string_list_field(request, "readOnly")?;
    let group_jid = string_field(request, "groupJid")?;
    let value = every_message.contains(&group_jid) && !read_only.contains(&group_jid);
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn is_read_only_chat(request: &Value) -> Result<Value, String> {
    let read_only = string_list_field(request, "readOnly")?;
    let chat_jid = string_field(request, "chatJid")?;
    let mut parts = chat_jid.split('@');
    let user = parts.next().unwrap_or("");
    let domain = parts.next();
    let value = if domain == Some("g.us") {
        read_only.contains(&chat_jid)
    } else {
        let contact = user.split(':').next().unwrap_or("");
        any_form_in(contact, &read_only)
    };
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn number_forms_op(request: &Value) -> Result<Value, String> {
    let number = string_field(request, "number")?;
    let forms: Vec<Value> = number_forms(&number).into_iter().map(Value::String).collect();
    let mut result = Map::new();
    result.insert("forms".to_string(), Value::Array(forms));
    Ok(Value::Object(result))
}

fn allows_contact(request: &Value) -> Result<Value, String> {
    let contacts = string_list_field(request, "contacts")?;
    let number = string_field(request, "number")?;
    let value = any_form_in(&number, &contacts);
    let mut result = Map::new();
    result.insert("value".to_string(), Value::Bool(value));
    Ok(Value::Object(result))
}

fn run(request: Value) -> Result<Value, String> {
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "pairingCreate" => return pairing_op_create(),
        "pairingDrop" => return pairing_op_drop(&request),
        "pairingList" => return pairing_op_list(&request),
        "pairingRequest" => return pairing_op_request(&request),
        "pairingTake" => return pairing_op_take(&request),
        "pairingClear" => return pairing_op_clear(&request),
        "liveRequestIndices" => {
            let entries = request
                .get("expiresAtMs")
                .and_then(Value::as_array)
                .ok_or_else(invalid)?;
            let now = request.get("now").and_then(Value::as_f64).ok_or_else(invalid)?;
            let indices: Vec<Value> = entries
                .iter()
                .enumerate()
                .filter(|(_, value)| value.as_f64().is_some_and(|expires| expires > now))
                .map(|(index, _)| Value::from(index as u64))
                .collect();
            let mut result = Map::new();
            result.insert("indices".to_string(), Value::Array(indices));
            Ok(Value::Object(result))
        }
        "pairingDecision" => {
            let existing_code = request.get("existingCode").and_then(Value::as_str);
            let live_count = request.get("liveCount").and_then(Value::as_u64).ok_or_else(invalid)?;
            let limit = request.get("limit").and_then(Value::as_u64).ok_or_else(invalid)?;
            let decision = if existing_code.is_some() {
                "existing"
            } else if live_count >= limit {
                "full"
            } else {
                "create"
            };
            let mut result = Map::new();
            result.insert("decision".to_string(), Value::String(decision.to_string()));
            Ok(Value::Object(result))
        }
        "pairingName" => {
            let name = request.get("name").and_then(Value::as_str).ok_or_else(invalid)?;
            let sender_id = request
                .get("senderId")
                .and_then(Value::as_str)
                .ok_or_else(invalid)?;
            let limit = request.get("limit").and_then(Value::as_u64).ok_or_else(invalid)? as usize;
            let sliced = cut_utf16(name, limit);
            let value = if sliced.is_empty() { sender_id } else { sliced }.to_string();
            let mut result = Map::new();
            result.insert("value".to_string(), Value::String(value));
            Ok(Value::Object(result))
        }
        "takeRequestIndex" => {
            let codes = request.get("codes").and_then(Value::as_array).ok_or_else(invalid)?;
            let code = request.get("code").and_then(Value::as_str).ok_or_else(invalid)?;
            let found = codes.iter().position(|item| item.as_str() == Some(code));
            let mut result = Map::new();
            result.insert(
                "index".to_string(),
                found.map_or(Value::Null, |index| Value::from(index as u64)),
            );
            Ok(Value::Object(result))
        }
        "senderDecision" => sender_decision(&request),
        "answersEveryMessage" => answers_every_message(&request),
        "isReadOnlyChat" => is_read_only_chat(&request),
        "numberForms" => number_forms_op(&request),
        "allowsContact" => allows_contact(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_whatsapp_senders_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_whatsapp_senders_next(
    request: *const c_char,
    out: *mut c_char,
    out_len: usize,
) -> c_int {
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
