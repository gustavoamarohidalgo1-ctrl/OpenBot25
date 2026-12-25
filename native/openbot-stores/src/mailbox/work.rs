use super::facts::Facts;
use super::records::{
    MESSAGING_LANE, channel_lane, filled_text, held_task_of, is_answer, is_false, is_from_agent, is_open, is_present,
    optional_text, sender_agent_id, sender_kind, status, text,
};
use super::rows::Rows;
use crate::failure::Outcome;
use indexmap::IndexSet;
use serde::Serialize;
use serde_json::Value;
use std::cell::OnceCell;
use std::collections::HashSet;

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AwaitedRequest<'a> {
    pub delivery_id: &'a str,
    pub sender_agent_id: Option<&'a str>,
    pub task_id: &'a str,
    pub message_id: &'a str,
    pub recipient_agent_id: &'a str,
    pub status: &'a str,
}

pub struct Work<'a> {
    pub rows: &'a Rows,
    pub facts: &'a Facts,
    awaited: OnceCell<Vec<AwaitedRequest<'a>>>,
}

impl<'a> Work<'a> {
    pub fn new(rows: &'a Rows, facts: &'a Facts) -> Work<'a> {
        Work { rows, facts, awaited: OnceCell::new() }
    }

    pub fn message_lane(&self, message: &Value, agent_id: &str) -> Option<String> {
        if let Some(task_id) = filled_text(message, "taskId") {
            return Some(task_id.to_string());
        }
        if let Some(channel_id) = filled_text(message, "channelId") {
            return Some(channel_lane(channel_id));
        }
        let messaging = message.get("messaging").filter(|messaging| !messaging.is_null())?;
        let link = optional_text(messaging, "linkId");
        link.is_none_or(|link| self.facts.in_messaging_lane(agent_id, link)).then(|| MESSAGING_LANE.to_string())
    }

    pub fn lane(&self, delivery: &Value) -> Option<String> {
        let message = self.rows.message_of(delivery)?;
        self.message_lane(message, text(delivery, "recipientAgentId"))
    }

    pub fn is_in_lane(&self, delivery: &Value, lane: Option<&str>) -> bool {
        self.lane(delivery).as_deref() == lane
    }

    fn holding_tasks(&self, agent_id: &str, request_id: &str) -> IndexSet<&'a str> {
        let messages = self.rows.messages_holding(request_id).filter(|message| is_from_agent(message, agent_id));
        messages.map(|message| held_task_of(message)).collect()
    }

    pub fn has_own_work(&self, agent_id: &str, task_id: &str) -> bool {
        self.rows.open_deliveries_for(agent_id).filter_map(|delivery| self.rows.message_of(delivery)).any(|message| {
            optional_text(message, "taskId") == Some(task_id)
                || (optional_text(message, "senderTaskId") == Some(task_id) && is_from_agent(message, agent_id))
        })
    }

    fn is_held_by_own_work(&self, agent_id: &str, request_id: &str) -> bool {
        let tasks = self.holding_tasks(agent_id, request_id);
        tasks
            .into_iter()
            .any(|task_id| self.has_own_work(agent_id, task_id) || self.facts.runs_in_provider(agent_id, task_id))
    }

    fn awaited_request(&self, delivery: &'a Value) -> Option<AwaitedRequest<'a>> {
        let is_completed = status(delivery) == "completed";
        if !is_completed && !is_open(delivery) {
            return None;
        }
        let message_id = text(delivery, "messageId");
        let message = self.rows.message(message_id)?;
        let task_id = filled_text(message, "senderTaskId")?;
        if sender_kind(message) != "agent" || is_false(message, "expectsReply") {
            return None;
        }
        let recipient_agent_id = text(delivery, "recipientAgentId");
        if self.rows.has_answer_from(recipient_agent_id, message_id) {
            return None;
        }
        if is_completed && !self.is_held_by_own_work(recipient_agent_id, message_id) {
            return None;
        }
        Some(AwaitedRequest {
            delivery_id: text(delivery, "id"),
            sender_agent_id: sender_agent_id(message),
            task_id,
            message_id,
            recipient_agent_id,
            status: if is_completed { "running" } else { status(delivery) },
        })
    }

    pub fn awaited_requests(&self) -> &[AwaitedRequest<'a>] {
        self.awaited.get_or_init(|| {
            let held = self.rows.held_request_ids().flat_map(|request_id| self.rows.deliveries_of_message(request_id));
            let deliveries = self.rows.deliveries_in_order(self.rows.open_deliveries().chain(held));
            deliveries.into_iter().filter_map(|delivery| self.awaited_request(delivery)).collect()
        })
    }

    pub fn task_awaits_teammate(&self, agent_id: &str, task_id: &str) -> bool {
        self.awaited_requests()
            .iter()
            .any(|request| request.task_id == task_id && request.sender_agent_id == Some(agent_id))
    }

    pub fn task_still_works(&self, agent_id: &str, task_id: &str) -> bool {
        self.has_own_work(agent_id, task_id)
            || self.facts.runs_in_provider(agent_id, task_id)
            || self.task_awaits_teammate(agent_id, task_id)
    }

    pub fn is_held_by_task(&self, agent_id: &str, request_id: &str, except_task_ids: &HashSet<&str>) -> bool {
        let mut tasks = self.holding_tasks(agent_id, request_id);
        tasks.retain(|task_id| !except_task_ids.contains(task_id));
        !tasks.is_empty()
            && !self.rows.has_reply_from(agent_id, request_id)
            && tasks.into_iter().any(|task_id| self.task_still_works(agent_id, task_id))
    }

    pub fn still_works_on(&self, delivery: &Value, request_id: &str) -> bool {
        is_open(delivery)
            || (status(delivery) == "completed"
                && self.is_held_by_task(text(delivery, "recipientAgentId"), request_id, &HashSet::new()))
    }

    fn has_later_turn(&self, held: &Value, request: &Value) -> bool {
        let lane = self.lane(held);
        let request_created = text(request, "createdAt");
        self.rows.deliveries_for(text(held, "recipientAgentId")).any(|other| {
            is_present(other, "turnId")
                && other.get("steeredAt").is_none()
                && !is_open(other)
                && text(other, "createdAt") > request_created
                && self.lane(other) == lane
        })
    }

    pub fn is_held_reply(&self, delivery: &Value) -> Outcome<bool> {
        let reply = self.rows.required_message_of(delivery)?;
        if !is_answer(reply) {
            return Ok(false);
        }
        let agent_id = text(delivery, "recipientAgentId");
        let Some(request) = self.rows.own_request(agent_id, text(reply, "replyToMessageId")) else {
            return Ok(false);
        };
        let answered_by = sender_agent_id(reply).unwrap_or("");
        let request_id = text(request, "id");
        Ok(self.rows.deliveries_of_message(request_id).any(|other| {
            text(other, "recipientAgentId") != answered_by
                && self.still_works_on(other, request_id)
                && !self.has_later_turn(delivery, request)
        }))
    }

    pub fn has_answered_request(&self, delivery: &Value) -> bool {
        self.rows.message_of(delivery).is_some_and(|request| {
            sender_kind(request) == "agent"
                && filled_text(request, "channelId").is_none()
                && self.rows.has_answer_from(text(delivery, "recipientAgentId"), text(request, "id"))
        })
    }
}
