use crate::clock::millis_from_iso;
use crate::js_json::array_index;
use crate::js_text::js_truthy;
use serde_json::{Map, Value};
use std::cmp::Ordering;

pub const MESSAGING_LANE: &str = "\u{1}messaging";
pub const AUTO_RESULT: &str = "auto-result:";
pub const FAILED_REQUEST: &str = "failed-request:";
pub const RESTARTED_RESULT: &str = "restarted-result:";
pub const RESTARTED_TURN: &str = "restarted-turn:";

const DAY: i64 = 86_400_000;

pub fn channel_lane(channel_id: &str) -> String {
    format!("\u{1}channel:{channel_id}")
}

pub fn optional_text<'a>(record: &'a Value, key: &str) -> Option<&'a str> {
    record.get(key).and_then(Value::as_str)
}

pub fn text<'a>(record: &'a Value, key: &str) -> &'a str {
    optional_text(record, key).unwrap_or("")
}

pub fn filled_text<'a>(record: &'a Value, key: &str) -> Option<&'a str> {
    optional_text(record, key).filter(|text| !text.is_empty())
}

pub fn texts<'a>(record: &'a Value, key: &str) -> impl Iterator<Item = &'a str> {
    list(record, key).filter_map(Value::as_str)
}

pub fn list<'a>(record: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    record.get(key).and_then(Value::as_array).into_iter().flatten()
}

pub fn is_present(record: &Value, key: &str) -> bool {
    record.get(key).is_some_and(|value| !value.is_null())
}

pub fn is_truthy(record: &Value, key: &str) -> bool {
    js_truthy(record.get(key))
}

pub fn is_true(record: &Value, key: &str) -> bool {
    record.get(key) == Some(&Value::Bool(true))
}

pub fn is_false(record: &Value, key: &str) -> bool {
    record.get(key) == Some(&Value::Bool(false))
}

pub fn is_null(record: &Value, key: &str) -> bool {
    record.get(key) == Some(&Value::Null)
}

pub fn sender_kind(message: &Value) -> &str {
    message.get("sender").map_or("", |sender| text(sender, "kind"))
}

pub fn sender_agent_id(message: &Value) -> Option<&str> {
    let sender = message.get("sender").filter(|sender| text(sender, "kind") == "agent")?;
    optional_text(sender, "agentId")
}

pub fn is_from_agent(message: &Value, agent_id: &str) -> bool {
    sender_agent_id(message) == Some(agent_id)
}

pub fn is_teammate_reply(message: &Value) -> bool {
    sender_kind(message) == "agent" && !is_null(message, "replyToMessageId")
}

pub fn is_answer(message: &Value) -> bool {
    is_teammate_reply(message) && is_false(message, "expectsReply")
}

pub fn is_chat_message_from_person(message: &Value) -> bool {
    sender_kind(message) == "user"
        && !is_true(message, "welcome")
        && ["channelId", "messaging", "messagingReturn"].iter().all(|key| message.get(key).is_none())
}

pub fn status(delivery: &Value) -> &str {
    text(delivery, "status")
}

pub fn is_queued(delivery: &Value) -> bool {
    status(delivery) == "queued"
}

pub fn is_started(delivery: &Value) -> bool {
    matches!(status(delivery), "starting" | "running")
}

pub fn is_open(delivery: &Value) -> bool {
    is_queued(delivery) || is_started(delivery)
}

pub fn waits_plan(delivery: &Value) -> bool {
    is_queued(delivery) && delivery.get("planContinuation").is_some_and(|plan| is_true(plan, "queued"))
}

pub fn has_place_in_queue(delivery: &Value) -> bool {
    is_queued(delivery) && !waits_plan(delivery)
}

pub fn queue_order(delivery: &Value) -> Option<f64> {
    delivery.get("queueOrder").and_then(Value::as_f64)
}

pub fn compare_queue(left: &Value, right: &Value) -> Ordering {
    let order = |delivery: &Value| queue_order(delivery).unwrap_or(0.0);
    order(left)
        .partial_cmp(&order(right))
        .unwrap_or(Ordering::Equal)
        .then_with(|| text(left, "createdAt").cmp(text(right, "createdAt")))
        .then_with(|| text(left, "id").cmp(text(right, "id")))
}

pub fn has_turn(delivery: &Value, turn_id: &str) -> bool {
    optional_text(delivery, "turnId") == Some(turn_id)
}

pub fn held_task_of(message: &Value) -> &str {
    optional_text(message, "taskId").or_else(|| optional_text(message, "senderTaskId")).unwrap_or("")
}

pub fn files_of(message: &Value) -> impl Iterator<Item = &Value> {
    let voice = message.get("voiceRecording").filter(|voice| js_truthy(Some(voice)));
    list(message, "attachments").chain(voice)
}

pub fn reaction_actors_equal(left: &Value, right: &Value) -> bool {
    let kind = text(left, "kind");
    kind == text(right, "kind")
        && (kind == "user" || (kind == "agent" && text(left, "agentId") == text(right, "agentId")))
}

pub fn source_turn_of_key(key: &str) -> Option<&str> {
    let mut parts = key.rsplit(':').skip(1);
    let turn = parts.next()?;
    parts.next().map(|_| turn)
}

pub fn insert_in_js_order(record: &mut Map<String, Value>, key: &str, value: Value) {
    let place = array_index(key).filter(|_| !record.contains_key(key));
    match place {
        Some(index) => {
            let before = record.keys().filter_map(|key| array_index(key)).filter(|known| *known < index).count();
            record.shift_insert(before, key.to_string(), value);
        }
        None => {
            record.insert(key.to_string(), value);
        }
    }
}

pub fn remove_field(record: &mut Value, key: &str) -> Option<Value> {
    record.as_object_mut()?.shift_remove(key)
}

pub fn with_field_last(row: &Value, key: &str) -> Value {
    let mut row = row.clone();
    if let Some(value) = remove_field(&mut row, key) {
        set_field(&mut row, key, value);
    }
    row
}

pub fn set_field(record: &mut Value, key: &str, value: Value) {
    if let Some(record) = record.as_object_mut() {
        record.insert(key.to_string(), value);
    }
}

fn digits(text: &str, start: usize, count: usize) -> Option<i64> {
    let part = text.get(start..start + count)?;
    part.bytes().all(|byte| byte.is_ascii_digit()).then(|| part.parse().ok())?
}

fn fraction(text: &str) -> Option<(i64, &str)> {
    let Some(rest) = text.strip_prefix('.') else {
        return Some((0, text));
    };
    let end = rest.find(|character: char| !character.is_ascii_digit())?;
    let (digits, rest) = rest.split_at(end);
    let millis = format!("{:0<3}", &digits[..digits.len().min(3)]).parse().ok()?;
    (!digits.is_empty()).then_some((millis, rest))
}

fn zone_offset(zone: &str) -> Option<i64> {
    let sign = match zone.as_bytes().first()? {
        b'Z' => return Some(0),
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let minutes_at = if zone.as_bytes().get(3) == Some(&b':') { 4 } else { 3 };
    let minutes = digits(zone, 1, 2)? * 60 + digits(zone, minutes_at, 2).unwrap_or(0);
    Some(sign * minutes * 60_000)
}

pub fn date_millis(text: &str) -> Option<i64> {
    if let Some(millis) = millis_from_iso(text) {
        return Some(millis);
    }
    let day = millis_from_iso(&format!("{}T00:00:00.000Z", text.get(..10)?))?;
    let marks = [(10, 'T'), (13, ':'), (16, ':')];
    if marks.iter().any(|(at, mark)| !text.get(*at..).is_some_and(|rest| rest.starts_with(*mark))) {
        return None;
    }
    let (hour, minute, second) = (digits(text, 11, 2)?, digits(text, 14, 2)?, digits(text, 17, 2)?);
    let (millis, zone) = fraction(text.get(19..)?)?;
    let time = (hour * 60 + minute) * 60_000 + second * 1_000 + millis;
    (hour < 24 && minute < 60 && second < 60 && time < DAY).then_some(())?;
    Some(day + time - zone_offset(zone)?)
}
