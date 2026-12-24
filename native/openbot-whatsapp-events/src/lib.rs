use serde_json::{Map, Value};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

const APPEND_GRACE_MS: f64 = 60_000.0;
const HELD_MAX_AGE_MS: f64 = 20.0 * 60_000.0;

fn invalid() -> String {
    "invalidRequest".to_string()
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

fn finite_field(parent: &Value, name: &str) -> Result<f64, String> {
    match parent.get(name) {
        Some(Value::Number(number)) => {
            let value = number.as_f64().ok_or_else(invalid)?;
            if value.is_finite() {
                Ok(value)
            } else {
                Err(invalid())
            }
        }
        _ => Err(invalid()),
    }
}

fn fresh_upsert(request: &Value) -> Result<Value, String> {
    let event_type = string_field(request, "type")?;
    let sent_ms = finite_field(request, "sentMs")?;
    let opened_at = finite_field(request, "openedAt")?;
    let synced = bool_field(request, "synced")?;
    let now = finite_field(request, "now")?;
    let fresh = if event_type == "notify" {
        true
    } else if event_type != "append" {
        false
    } else {
        sent_ms >= opened_at - APPEND_GRACE_MS
            || (synced && sent_ms >= now - HELD_MAX_AGE_MS)
    };
    let mut result = Map::new();
    result.insert("fresh".to_string(), Value::Bool(fresh));
    Ok(Value::Object(result))
}

fn user_jid(request: &Value) -> Result<Value, String> {
    let number = string_field(request, "number")?;
    let mut result = Map::new();
    result.insert(
        "jid".to_string(),
        Value::String(format!("{number}@s.whatsapp.net")),
    );
    Ok(Value::Object(result))
}

fn is_me(request: &Value) -> Result<Value, String> {
    let user = nullable_string_field(request, "user")?;
    let number = string_field(request, "number")?;
    let lid = nullable_string_field(request, "lid")?;
    let mine = match user {
        None => false,
        Some(user_text) => {
            user_text == number
                || lid
                    .as_deref()
                    .is_some_and(|lid_text| format!("{user_text}@lid") == lid_text)
        }
    };
    let mut result = Map::new();
    result.insert("mine".to_string(), Value::Bool(mine));
    Ok(Value::Object(result))
}

fn wa_string_result(text: String) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(text));
    Ok(Value::Object(result))
}

fn wa_text(record: &Map<String, Value>, key: &str) -> String {
    record.get(key).and_then(Value::as_str).unwrap_or("").to_string()
}

fn wa_child<'a>(record: &'a Map<String, Value>, key: &str) -> Option<&'a Map<String, Value>> {
    record.get(key).and_then(Value::as_object)
}

fn wa_first_copy_levels(request: &Value) -> Result<Value, String> {
    let second_uploads: Vec<i64> = match request.get("secondUploads") {
        Some(Value::Array(items)) => items.iter().filter_map(Value::as_i64).collect(),
        _ => Vec::new(),
    };
    let start = request.get("message").cloned().unwrap_or(Value::Null);
    let mut levels: Vec<Value> = Vec::new();
    let mut current: Option<Value> = if start.is_null() { None } else { Some(start) };
    let mut depth = 0;
    while let Some(message) = &current {
        if depth >= 4 {
            break;
        }
        let Some(record) = message.as_object() else {
            break;
        };
        let association = wa_child(record, "messageContextInfo")
            .and_then(|info| wa_child(info, "messageAssociation"));
        let association_type = association.and_then(|entry| entry.get("associationType")).cloned();
        let second_upload = association_type
            .as_ref()
            .and_then(Value::as_i64)
            .map_or(false, |kind| second_uploads.contains(&kind));
        let parent_id = association
            .and_then(|entry| wa_child(entry, "parentMessageKey"))
            .and_then(|key| key.get("id"))
            .and_then(Value::as_str)
            .map(|text| Value::String(text.to_string()))
            .unwrap_or(Value::Null);
        let mut level = Map::new();
        level.insert("secondUpload".to_string(), Value::Bool(second_upload));
        level.insert("parentId".to_string(), parent_id);
        levels.push(Value::Object(level));
        let next = wa_child(record, "ephemeralMessage")
            .and_then(|entry| entry.get("message"))
            .cloned()
            .or_else(|| {
                wa_child(record, "associatedChildMessage")
                    .and_then(|entry| entry.get("message"))
                    .cloned()
            });
        current = next.filter(|value| !value.is_null());
        depth += 1;
    }
    wa_string_result(Value::Array(levels).to_string())
}

fn wa_op_context_flags(request: &Value) -> Result<Value, String> {
    let content = request.get("content").and_then(Value::as_object).cloned().unwrap_or_default();
    let has_context = |key: &str| -> bool {
        wa_child(&content, key).and_then(|entry| entry.get("contextInfo")).map_or(false, |value| !value.is_null())
    };
    let mut out = Map::new();
    out.insert("extendedText".to_string(), Value::Bool(has_context("extendedTextMessage")));
    out.insert("image".to_string(), Value::Bool(has_context("imageMessage")));
    out.insert("video".to_string(), Value::Bool(has_context("videoMessage")));
    out.insert("document".to_string(), Value::Bool(has_context("documentMessage")));
    out.insert("audio".to_string(), Value::Bool(has_context("audioMessage")));
    out.insert("contact".to_string(), Value::Bool(has_context("contactMessage")));
    out.insert("contactsArray".to_string(), Value::Bool(has_context("contactsArrayMessage")));
    wa_string_result(Value::Object(out).to_string())
}

fn wa_op_context_info_of_kind(request: &Value) -> Result<Value, String> {
    let content = request.get("content").and_then(Value::as_object).cloned().unwrap_or_default();
    let kind = request.get("kind").and_then(Value::as_str).unwrap_or("");
    let field = match kind {
        "extendedText" => Some("extendedTextMessage"),
        "image" => Some("imageMessage"),
        "video" => Some("videoMessage"),
        "document" => Some("documentMessage"),
        "audio" => Some("audioMessage"),
        "contact" => Some("contactMessage"),
        "contactsArray" => Some("contactsArrayMessage"),
        _ => None,
    };
    let Some(field) = field else {
        return wa_string_result("null".to_string());
    };
    let found = wa_child(&content, field).and_then(|entry| entry.get("contextInfo")).filter(|value| !value.is_null());
    match found {
        Some(value) => wa_string_result(value.to_string()),
        None => wa_string_result("null".to_string()),
    }
}

fn wa_op_message_text_fields(request: &Value) -> Result<Value, String> {
    let content = request.get("content").and_then(Value::as_object).cloned().unwrap_or_default();
    let text_of = |parent: &str, key: &str| -> Value {
        wa_child(&content, parent)
            .and_then(|entry| entry.get(key))
            .filter(|value| !value.is_null())
            .cloned()
            .unwrap_or(Value::Null)
    };
    let mut out = Map::new();
    out.insert(
        "conversation".to_string(),
        content.get("conversation").filter(|value| !value.is_null()).cloned().unwrap_or(Value::Null),
    );
    out.insert("extendedText".to_string(), text_of("extendedTextMessage", "text"));
    out.insert("imageCaption".to_string(), text_of("imageMessage", "caption"));
    out.insert("videoCaption".to_string(), text_of("videoMessage", "caption"));
    out.insert("documentCaption".to_string(), text_of("documentMessage", "caption"));
    out.insert(
        "contactsText".to_string(),
        Value::String(request.get("contacts").and_then(Value::as_str).unwrap_or("").to_string()),
    );
    wa_string_result(Value::Object(out).to_string())
}

fn wa_op_contact_inputs(request: &Value) -> Result<Value, String> {
    let content = request.get("content").and_then(Value::as_object).cloned().unwrap_or_default();
    let contacts: Vec<Value> = if let Some(contact) = wa_child(&content, "contactMessage") {
        vec![Value::Object(contact.clone())]
    } else {
        wa_child(&content, "contactsArrayMessage")
            .and_then(|entry| entry.get("contacts"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    let mapped: Vec<Value> = contacts
        .iter()
        .map(|contact| {
            let Some(record) = contact.as_object() else {
                return Value::Null;
            };
            let mut out = Map::new();
            out.insert(
                "displayName".to_string(),
                record.get("displayName").filter(|value| !value.is_null()).cloned().unwrap_or(Value::Null),
            );
            out.insert(
                "vcard".to_string(),
                record.get("vcard").filter(|value| !value.is_null()).cloned().unwrap_or(Value::Null),
            );
            Value::Object(out)
        })
        .collect();
    wa_string_result(Value::Array(mapped).to_string())
}

fn wa_op_user_of(request: &Value) -> Result<Value, String> {
    let jid = request.get("jid").and_then(Value::as_str).unwrap_or("");
    if jid.is_empty() {
        return wa_string_result("null".to_string());
    }
    let user = match jid.split_once('@') {
        Some((before, _)) => before.split(':').next().unwrap_or(""),
        None => jid.split(':').next().unwrap_or(""),
    };
    if user.is_empty() {
        wa_string_result("null".to_string())
    } else {
        wa_string_result(user.to_string())
    }
}

fn wa_op_sent_at(request: &Value) -> Result<Value, String> {
    let seconds = request.get("seconds").and_then(Value::as_f64).unwrap_or(0.0);
    let ms = seconds * 1000.0;
    if ms.fract() == 0.0 && ms.abs() < 9.0e15 {
        wa_string_result((ms as i64).to_string())
    } else {
        wa_string_result(
            serde_json::Number::from_f64(ms).map_or_else(|| "0".to_string(), |number| number.to_string()),
        )
    }
}

fn wa_format_iso(ms: i64) -> String {
    let total_seconds = ms.div_euclid(1000);
    let millis = ms.rem_euclid(1000);
    let days = total_seconds.div_euclid(86_400);
    let day_seconds = total_seconds.rem_euclid(86_400);
    let hour = day_seconds / 3600;
    let minute = (day_seconds % 3600) / 60;
    let second = day_seconds % 60;
    let (year, month, day) = {
        let z = days + 719_468;
        let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
        let day_of_era = z - era * 146_097;
        let year_of_era = (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let year = year_of_era + era * 400;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let month_prime = (5 * day_of_year + 2) / 153;
        let day = day_of_year - (153 * month_prime + 2) / 5 + 1;
        let month = if month_prime < 10 { month_prime + 3 } else { month_prime - 9 };
        (if month <= 2 { year + 1 } else { year }, month, day)
    };
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        year, month, day, hour, minute, second, millis
    )
}

fn wa_op_iso_time(request: &Value) -> Result<Value, String> {
    let ms = request.get("ms").and_then(Value::as_i64).unwrap_or(0);
    wa_string_result(wa_format_iso(ms))
}

fn we_op_apply_change(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let flag = |key: &str| record.get(key) == Some(&Value::Bool(true));
    let code = if !flag("hasMessageId") {
        "none"
    } else if flag("isRevoke") {
        "forget"
    } else if record.get("text").and_then(Value::as_str).map_or(false, |text| !text.is_empty()) {
        "edit"
    } else {
        "none"
    };
    let mut result = Map::new();
    result.insert("value".to_string(), Value::String(code.to_string()));
    Ok(Value::Object(result))
}


fn wa_op_inbound_all(request: &Value) -> Result<Value, String> {
    let record = request.as_object().cloned().unwrap_or_default();
    let text = |key: &str| wa_text(&record, key);
    let opt = |key: &str| record.get(key).and_then(Value::as_str).map(|s| s.to_string());
    let flag = |key: &str| record.get(key).and_then(Value::as_bool) == Some(true);
    let chat_jid = text("chatJid");
    let id = text("id");
    let author_id = text("authorId");
    let is_group = flag("isGroup");
    let name = text("name");
    let decision_type = text("decisionType");
    let age_ms = record.get("ageMs").and_then(Value::as_f64).unwrap_or(0.0);
    let history_only = decision_type == "save" || flag("historyOnlyFlag") || age_ms > 86_400_000.0;
    let mut mutations: Vec<Value> = Vec::new();
    let make_result = |event: Value, mutations: Vec<Value>| -> Result<Value, String> {
        let mut out = Map::new();
        out.insert("event".to_string(), event);
        out.insert("mutations".to_string(), Value::Array(mutations));
        wa_string_result(Value::Object(out).to_string())
    };
    if decision_type == "pair" {
        let event = match opt("authorNumber") {
            Some(number) if !history_only => serde_json::json!({"type": "pairing", "chatJid": chat_jid, "senderId": number, "name": name}),
            _ => Value::Null,
        };
        return make_result(event, mutations);
    }
    mutations.push(serde_json::json!({"kind": "rememberName", "userId": author_id, "name": if flag("fromMe") { Value::Null } else { opt("pushName").map(Value::String).unwrap_or(Value::Null) }}));
    if flag("isSelfChat") && flag("otherOpenBotPost") {
        let event = if history_only {
            Value::Null
        } else {
            serde_json::json!({"type": "otherOpenBot", "chatJid": chat_jid})
        };
        return make_result(event, mutations);
    }
    let files: Vec<Value> = record.get("files").and_then(Value::as_array).cloned().unwrap_or_default();
    mutations.push(serde_json::json!({"kind": "rememberKey", "id": id, "facts": {"fromMe": flag("fromMe"), "participant": opt("participant"), "text": text("text")}}));
    if let Some(first) = files.first() {
        let fid = first.get("id").and_then(Value::as_str).unwrap_or("").to_string();
        mutations.push(serde_json::json!({"kind": "rememberMedia", "fileId": fid, "message": record.get("message").cloned().unwrap_or(Value::Null)}));
    }
    let quoted_thread = opt("quotedThread");
    let every_message = flag("everyMessage");
    let thread_key = if !is_group {
        "dm".to_string()
    } else if let Some(qt) = quoted_thread.clone() {
        qt
    } else if every_message {
        "dm".to_string()
    } else {
        id.clone()
    };
    let target = serde_json::json!({
        "platformChannelId": chat_jid,
        "replyThreadId": if is_group {
            Value::String(format!("{thread_key}:{id}"))
        } else if flag("isSelfChat") {
            Value::String(format!("dm:{id}"))
        } else {
            Value::Null
        }
    });
    let trimmed = text("text").trim().to_lowercase();
    let approve = matches!(trimmed.as_str(), "1" | "approve" | "yes");
    let decline = matches!(trimmed.as_str(), "2" | "deny" | "no");
    if !history_only && (approve || decline) && files.is_empty() {
        let menus = record.get("menus").and_then(Value::as_array).cloned().unwrap_or_default();
        let mut hit: Option<(String, Value)> = None;
        if let Some(qid) = opt("quotedId") {
            for entry in &menus {
                if let Some(pair) = entry.as_array() {
                    if pair.first().and_then(Value::as_str) == Some(qid.as_str()) {
                        hit = Some((qid.clone(), pair.get(1).cloned().unwrap_or(Value::Null)));
                        break;
                    }
                }
            }
        }
        let hit = hit.or_else(|| {
            if every_message {
                return None;
            }
            let mut found: Option<(String, Value)> = None;
            for entry in &menus {
                if let Some(pair) = entry.as_array() {
                    let mid = pair.first().and_then(Value::as_str).unwrap_or("").to_string();
                    let menu = pair.get(1).cloned().unwrap_or(Value::Null);
                    if menu.get("chatJid").and_then(Value::as_str) == Some(chat_jid.as_str())
                        && menu.get("threadKey").and_then(Value::as_str) == Some(thread_key.as_str())
                    {
                        found = Some((mid, menu));
                    }
                }
            }
            found
        });
        if let Some((mid, menu)) = hit {
            let want = if approve { "accept" } else { "decline" };
            let button = menu
                .get("buttons")
                .and_then(Value::as_array)
                .and_then(|buttons| buttons.iter().find(|b| b.get("action").and_then(Value::as_str) == Some(want)).cloned());
            if let Some(button) = button {
                let event = serde_json::json!({
                    "type": "action",
                    "action": {
                        "type": "approval",
                        "decision": if approve { "accept" } else { "decline" },
                        "token": button.get("token").cloned().unwrap_or(Value::Null),
                        "actorId": author_id,
                        "target": target,
                        "platformMessageId": mid
                    }
                });
                return make_result(event, mutations);
            }
        }
    }
    let mentions_of_me: Vec<String> = record
        .get("mentionsOfMe")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
        .unwrap_or_default();
    let names_me = !mentions_of_me.is_empty();
    let replies_to_post = flag("repliesToPost");
    let addressed = !is_group || names_me || (every_message && !flag("otherOpenBotPost"));
    let remembered_text = if !text("text").is_empty() {
        text("text")
    } else {
        files
            .iter()
            .filter_map(|f| f.get("name").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join(", ")
    };
    let mut remembered = serde_json::json!({
        "id": id,
        "chatJid": chat_jid,
        "threadKey": thread_key,
        "authorId": author_id,
        "authorName": name,
        "text": remembered_text,
        "sentAt": text("sentAtIso")
    });
    if !files.is_empty() {
        remembered.as_object_mut().unwrap().insert("files".to_string(), Value::Array(files.clone()));
    }
    if history_only || (is_group && !addressed && quoted_thread.is_none()) {
        mutations.push(serde_json::json!({"kind": "rememberMessage", "message": remembered}));
        return make_result(Value::Null, mutations);
    }
    let mentioned: Vec<String> = record
        .get("mentioned")
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(|v| v.as_str().map(|s| s.to_string())).collect())
        .unwrap_or_default();
    let mentioned_user_ids: Vec<Value> = mentioned
        .iter()
        .filter(|jid| !mentions_of_me.contains(jid))
        .flat_map(|jid| {
            let user = jid.split('@').next().unwrap_or("").split(':').next().unwrap_or("");
            if user.is_empty() {
                Vec::new()
            } else {
                vec![Value::String(user.to_string())]
            }
        })
        .collect();
    let mut inbound = serde_json::json!({
        "dedupKey": format!("{chat_jid}:{id}"),
        "platformChannelId": chat_jid,
        "threadKey": thread_key,
        "target": target,
        "platformMessageId": id,
        "isDirect": !is_group,
        "requiresLink": is_group && !names_me && !replies_to_post && !every_message,
        "authorId": author_id,
        "text": text("mentionedText"),
        "mentionedUserIds": mentioned_user_ids,
        "files": files
    });
    if every_message && (names_me || replies_to_post) {
        inbound.as_object_mut().unwrap().insert("mentioned".to_string(), Value::Bool(true));
    }
    if let Some(reply_to) = record.get("replyTo") {
        if !reply_to.is_null() {
            inbound.as_object_mut().unwrap().insert("replyTo".to_string(), reply_to.clone());
        }
    }
    mutations.push(serde_json::json!({"kind": "rememberMessage", "message": remembered}));
    make_result(
        serde_json::json!({"type": "message", "message": inbound, "chatJid": chat_jid, "isGroup": is_group}),
        mutations,
    )
}

fn run(request: Value) -> Result<Value, String> {
    let serialized = serde_json::to_string(&request).map_err(|_| invalid())?;
    if !serialized.is_ascii() {
        return Err(invalid());
    }
    let op = request.get("op").and_then(Value::as_str).unwrap_or("").to_string();
    match op.as_str() {
        "whatsAppInboundAll" => wa_op_inbound_all(&request),
        "applyChange" => we_op_apply_change(&request),
        "firstCopyLevels" => wa_first_copy_levels(&request),
        "contextFlags" => wa_op_context_flags(&request),
        "contextInfoOfKind" => wa_op_context_info_of_kind(&request),
        "messageTextFields" => wa_op_message_text_fields(&request),
        "contactInputs" => wa_op_contact_inputs(&request),
        "userOf" => wa_op_user_of(&request),
        "sentAt" => wa_op_sent_at(&request),
        "isoTime" => wa_op_iso_time(&request),
        "freshUpsert" => fresh_upsert(&request),
        "userJid" => user_jid(&request),
        "isMe" => is_me(&request),
        _ => Err(invalid()),
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_whatsapp_events_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_whatsapp_events_next(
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
