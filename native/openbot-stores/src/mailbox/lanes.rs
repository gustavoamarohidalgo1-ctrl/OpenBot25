use super::Mailbox;
use super::facts::Facts;
use super::records::{
    MESSAGING_LANE, channel_lane, filled_text, has_place_in_queue, is_from_agent, is_queued, is_started, optional_text,
    sender_kind, status, text,
};
use super::rows::{Row, Rows};
use super::shapes::public_delivery;
use super::work::Work;
use crate::args::{Args, reply};
use crate::failure::{Failure, Outcome};
use indexmap::{IndexMap, IndexSet};
use serde_json::{Value, json};

#[derive(Default)]
struct TaskWork {
    is_active: bool,
    messages: Vec<Value>,
    queue: Vec<Value>,
}

struct OutsideTasks<'a> {
    channels: bool,
    messaging: bool,
    except_queued: Vec<&'a str>,
}

fn is_channel_lane(lane: &str) -> bool {
    lane.starts_with(&channel_lane(""))
}

fn lanes_with_work(work: &Work, agent_id: &str, queued_only: bool, fits: impl Fn(&str) -> bool) -> Outcome {
    let deliveries: Vec<&Row> =
        if queued_only { work.rows.queued_for(agent_id) } else { work.rows.open_deliveries_for(agent_id).collect() };
    let lanes = deliveries.into_iter().filter_map(|delivery| work.lane(delivery)).filter(|lane| fits(lane));
    reply(lanes.collect::<IndexSet<_>>())
}

pub fn is_lane_active(work: &Work, agent_id: &str, lane: Option<&str>) -> bool {
    work.rows.open_deliveries_for(agent_id).any(|delivery| is_started(delivery) && work.is_in_lane(delivery, lane))
}

fn running_turn_ids(work: &Work, agent_id: &str, lane: Option<&str>) -> Outcome {
    let running = work
        .rows
        .open_deliveries_for(agent_id)
        .filter(|delivery| status(delivery) == "running" && work.is_in_lane(delivery, lane));
    reply(running.filter_map(|delivery| optional_text(delivery, "turnId")).collect::<IndexSet<_>>())
}

fn queued_ids(work: &Work, agent_id: &str, lane: Option<&str>) -> Value {
    let queued = work.rows.queued_for(agent_id).into_iter();
    let in_lane = queued.filter(|delivery| has_place_in_queue(delivery) && work.is_in_lane(delivery, lane));
    in_lane.map(|delivery| text(delivery, "id")).collect()
}

impl OutsideTasks<'_> {
    fn includes(&self, work: &Work, delivery: &Value) -> bool {
        if is_queued(delivery) && self.except_queued.contains(&text(delivery, "id")) {
            return false;
        }
        work.lane(delivery)
            .is_none_or(|lane| (self.messaging && lane == MESSAGING_LANE) || (self.channels && is_channel_lane(&lane)))
    }
}

fn queued_task_ids(rows: &Rows, agent_id: &str) -> Outcome {
    let queued = rows.queued_for(agent_id).into_iter();
    let tasks = queued.filter_map(|delivery| filled_text(rows.message_of(delivery)?, "taskId"));
    reply(tasks.collect::<IndexSet<_>>())
}

fn queued_message(delivery: &Value, message: &Value) -> Value {
    json!({
        "deliveryId": text(delivery, "id"),
        "text": text(message, "text"),
        "createdAt": text(message, "createdAt"),
    })
}

fn queued_task_messages(rows: &Rows, agent_id: &str, task_id: &str, teammate_answers: bool) -> Outcome {
    let mut messages = Vec::new();
    for delivery in rows.queued_for(agent_id).into_iter().filter(|delivery| has_place_in_queue(delivery)) {
        let message = rows.required_message_of(delivery)?;
        let is_from_teammate = sender_kind(message) == "agent" && !is_from_agent(message, agent_id);
        if optional_text(message, "taskId") == Some(task_id) && (teammate_answers || !is_from_teammate) {
            messages.push(queued_message(delivery, message));
        }
    }
    Ok(Value::Array(messages))
}

fn task_work(rows: &Rows, agent_id: &str) -> Value {
    let mut works: IndexMap<&str, TaskWork> = IndexMap::new();
    for delivery in rows.open_deliveries_for(agent_id).filter(|delivery| is_started(delivery)) {
        if let Some(task_id) = rows.message_of(delivery).and_then(|message| filled_text(message, "taskId")) {
            works.entry(task_id).or_default().is_active = true;
        }
    }
    for delivery in rows.queued_for(agent_id).into_iter().filter(|delivery| has_place_in_queue(delivery)) {
        let Some(message) = rows.message_of(delivery) else {
            continue;
        };
        if let Some(task_id) = optional_text(message, "taskId") {
            let work = works.entry(task_id).or_default();
            work.messages.push(queued_message(delivery, message));
            work.queue.push(public_delivery(delivery, message, Some(work.messages.len())));
        }
    }
    let views = works.into_iter().map(|(task_id, work)| {
        json!({
            "taskId": task_id,
            "active": work.is_active,
            "queuedMessages": work.messages,
            "queue": work.queue,
        })
    });
    views.collect()
}

fn has_open_task_message(rows: &Rows, agent_id: &str, task_id: &str, fits: impl Fn(&Value) -> bool) -> bool {
    rows.open_deliveries_for(agent_id)
        .filter_map(|delivery| rows.message_of(delivery))
        .any(|message| optional_text(message, "taskId") == Some(task_id) && fits(message))
}

fn unfinished_task_deliveries(rows: &Rows) -> Value {
    let unfinished = rows.open_deliveries().filter_map(|delivery| {
        let task_id = filled_text(rows.message_of(delivery)?, "taskId")?;
        Some(json!({
            "agentId": text(delivery, "recipientAgentId"),
            "deliveryId": text(delivery, "id"),
            "taskId": task_id,
            "queued": is_queued(delivery),
        }))
    });
    unfinished.collect()
}

fn is_not_off(args: &Args, index: usize) -> bool {
    args.value(index) != &Value::Bool(false)
}

pub fn run(mailbox: &mut Mailbox, name: &str, args: &Args) -> Outcome {
    let rows = &mailbox.rows;
    if name == "unfinishedTaskDeliveries" {
        return Ok(unfinished_task_deliveries(rows));
    }
    let agent_id = args.text(1)?;
    match name {
        "queuedTaskIds" => queued_task_ids(rows, agent_id),
        "queuedTaskMessages" => queued_task_messages(rows, agent_id, args.text(2)?, is_not_off(args, 3)),
        "taskWork" => Ok(task_work(rows, agent_id)),
        "taskBusy" => Ok(json!(has_open_task_message(rows, agent_id, args.text(2)?, |_| true))),
        "taskAwaitsAgent" => {
            let is_from_an_agent = |message: &Value| sender_kind(message) == "agent";
            Ok(json!(has_open_task_message(rows, agent_id, args.text(2)?, is_from_an_agent)))
        }
        _ => Err(Failure::unknown(name)),
    }
}

pub fn run_with_facts(mailbox: &mut Mailbox, name: &str, args: &Args, facts: &Facts) -> Outcome {
    let work = mailbox.work(facts);
    let id = args.text(2)?;
    match name {
        "laneIdForDelivery" => Ok(json!(work.rows.delivery(id).and_then(|delivery| work.lane(delivery)))),
        "channelLanes" => lanes_with_work(&work, id, args.flag(3)?, is_channel_lane),
        "sideLanes" => {
            lanes_with_work(&work, id, args.flag(3)?, |lane| lane == MESSAGING_LANE || is_channel_lane(lane))
        }
        "laneActive" => Ok(json!(is_lane_active(&work, id, args.optional_text(3)?))),
        "laneRunningTurnIds" => running_turn_ids(&work, id, args.optional_text(3)?),
        "laneQueuedIds" => Ok(queued_ids(&work, id, args.optional_text(3)?)),
        "hasUnfinishedDeliveryOutsideTasks" => {
            let outside =
                OutsideTasks { channels: args.flag(3)?, except_queued: args.texts(4)?, messaging: is_not_off(args, 5) };
            Ok(json!(work.rows.open_deliveries_for(id).any(|delivery| outside.includes(&work, delivery))))
        }
        _ => Err(Failure::unknown(name)),
    }
}
