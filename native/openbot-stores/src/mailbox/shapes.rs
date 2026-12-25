use super::media::{attachment_summaries, managed_attachments};
use super::records::{
    RESTARTED_RESULT, RESTARTED_TURN, compare_queue, has_place_in_queue, is_false, is_queued, is_truthy, text,
    waits_plan,
};
use super::rows::{Row, Rows};
use crate::failure::Outcome;
use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::cmp::Ordering;
use std::collections::HashMap;

const PRIVATE_FIELDS: [&str; 6] =
    ["editId", "finishedEditOutcomes", "steeredAt", "steerFallback", "resumeAfterUsageLimit", "planContinuation"];

pub type Positions<'a> = IndexMap<&'a str, usize>;

fn copy(record: &Value, key: &str) -> Value {
    record.get(key).cloned().unwrap_or(Value::Null)
}

fn last_plan_turn(delivery: &Value) -> Value {
    let turns = delivery.get("planContinuation").and_then(|plan| plan.get("turnIds")).and_then(Value::as_array);
    turns.and_then(|turns| turns.last()).cloned().unwrap_or(Value::Null)
}

pub fn public_delivery(delivery: &Value, message: &Value, position: Option<usize>) -> Value {
    let mut public = delivery.as_object().cloned().unwrap_or_default();
    for key in PRIVATE_FIELDS {
        public.remove(key);
    }
    let mut set = |key: &str, value: Value| public.insert(key.to_string(), value);
    if waits_plan(delivery) {
        set("status", json!("running"));
        set("turnId", last_plan_turn(delivery));
    }
    if is_queued(delivery) && is_truthy(delivery, "steerFallback") {
        set("steerFallback", copy(delivery, "steerFallback"));
    }
    set("sender", copy(message, "sender"));
    set("text", copy(message, "text"));
    set("attachments", attachment_summaries(message));
    set("replyToMessageId", copy(message, "replyToMessageId"));
    if is_false(message, "expectsReply") {
        set("expectsReply", json!(false));
    }
    set("position", json!(position.filter(|_| has_place_in_queue(delivery))));
    set("editing", json!(is_truthy(delivery, "editId")));
    Value::Object(public)
}

impl Rows {
    pub fn queued_positions(&self) -> Positions<'_> {
        let mut queued: Vec<&Row> = self.open_deliveries().filter(|delivery| has_place_in_queue(delivery)).collect();
        queued.sort_by(|left, right| compare_queue(left, right));
        let mut counts: HashMap<&str, usize> = HashMap::new();
        let mut positions = Positions::new();
        for delivery in queued {
            let count = counts.entry(text(delivery, "recipientAgentId")).or_default();
            *count += 1;
            positions.insert(text(delivery, "id"), *count);
        }
        positions
    }

    fn queued_position(&self, delivery: &Value) -> Option<usize> {
        let is_before = |other: &&Row| has_place_in_queue(other) && compare_queue(other, delivery) == Ordering::Less;
        let agent_id = text(delivery, "recipientAgentId");
        has_place_in_queue(delivery).then(|| self.open_deliveries_for(agent_id).filter(is_before).count() + 1)
    }

    fn positions_for(&self, deliveries: &[&Row]) -> Positions<'_> {
        if deliveries.iter().any(|delivery| is_queued(delivery)) { self.queued_positions() } else { Positions::new() }
    }

    fn restarted_turn(&self, delivery_id: &str) -> Option<&str> {
        let prefix = format!("{RESTARTED_TURN}{delivery_id}:");
        self.keys().find_map(|(key, _)| key.strip_prefix(&prefix)).filter(|turn| !turn.is_empty())
    }

    pub fn is_restarted_result(&self, delivery: &Value) -> bool {
        self.key(&format!("{RESTARTED_RESULT}{}", text(delivery, "id"))).is_some()
            && !is_truthy(delivery, "resumeAfterUsageLimit")
            && !is_truthy(delivery, "planContinuation")
    }

    fn context_at(&self, delivery: &Value, position: Option<usize>) -> Outcome {
        let message = self.required_message_of(delivery)?;
        let mut context = Map::new();
        let mut set = |key: &str, value: Value| context.insert(key.to_string(), value);
        set("delivery", public_delivery(delivery, message, position));
        for key in ["resumeAfterUsageLimit", "planContinuation"] {
            if let Some(value) = delivery.get(key) {
                set(key, value.clone());
            }
        }
        for key in ["channelId", "senderTaskId"].into_iter().filter(|key| is_truthy(message, key)) {
            set(key, copy(message, key));
        }
        if self.is_restarted_result(delivery) {
            set("restartedResult", json!(true));
            if let Some(turn_id) = self.restarted_turn(text(delivery, "id")) {
                set("restartedTurnId", json!(turn_id));
            }
        }
        set("managedAttachments", managed_attachments(message));
        Ok(Value::Object(context))
    }

    pub fn context(&self, delivery: &Value) -> Outcome {
        self.context_at(delivery, self.queued_position(delivery))
    }

    pub fn optional_context(&self, delivery: Option<&Row>) -> Outcome {
        delivery.map_or(Ok(Value::Null), |delivery| self.context(delivery))
    }

    pub fn contexts<'a>(&'a self, deliveries: impl IntoIterator<Item = &'a Row>) -> Outcome {
        let deliveries: Vec<&Row> = deliveries.into_iter().collect();
        let positions = self.positions_for(&deliveries);
        let context = |delivery: &&Row| self.context_at(delivery, positions.get(text(delivery, "id")).copied());
        deliveries.iter().map(context).collect()
    }

    pub fn receipt(&self, message_id: &str) -> Outcome {
        let deliveries: Vec<&Row> = self.deliveries_of_message(message_id).collect();
        let positions = self.positions_for(&deliveries);
        let mut items = Vec::with_capacity(deliveries.len());
        for delivery in deliveries {
            let message = self.required_message(message_id)?;
            let public = public_delivery(delivery, message, positions.get(text(delivery, "id")).copied());
            items.push(json!({
                "id": copy(&public, "id"),
                "recipientAgentId": copy(&public, "recipientAgentId"),
                "status": copy(&public, "status"),
                "position": copy(&public, "position"),
            }));
        }
        Ok(json!({ "messageId": message_id, "deliveries": items }))
    }
}
