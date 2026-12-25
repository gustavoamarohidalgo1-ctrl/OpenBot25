use super::Mailbox;
use super::facts::Facts;
use super::records::{
    AUTO_RESULT, FAILED_REQUEST, compare_queue, filled_text, has_turn, held_task_of, is_answer, is_false,
    is_from_agent, is_null, is_open, is_present, is_queued, is_started, is_teammate_reply, is_truthy, list,
    optional_text, sender_agent_id, sender_kind, status, text, texts, waits_plan,
};
use super::rows::{Row, Rows};
use super::turns::{has_message_from_turn_to, has_worked_in_turn, previous_turns};
use super::work::Work;
use crate::args::Args;
use crate::failure::{Failure, Outcome};
use indexmap::{IndexMap, IndexSet};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::HashSet;

const ERROR_LIMIT: usize = 2_000;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct MessagingReturn<'a> {
    agent_id: &'a str,
    lane: String,
    started: bool,
    behind_other_work: bool,
}

#[derive(Clone, Copy)]
enum FailedOutcome {
    Failed,
    Steered,
    Stopped,
}

fn truthy<'a>(record: &'a Value, key: &str) -> Option<&'a Value> {
    record.get(key).filter(|_| is_truthy(record, key))
}

fn field(record: Option<&Row>, key: &str) -> Value {
    record.and_then(|record| record.get(key)).cloned().unwrap_or(Value::Null)
}

fn array_field(record: Option<&Row>, key: &str) -> Value {
    record.into_iter().flat_map(|record| list(record, key)).cloned().collect()
}

fn message_of_delivery<'a>(rows: &'a Rows, delivery_id: &str) -> Option<&'a Row> {
    rows.delivery(delivery_id).and_then(|delivery| rows.message_of(delivery))
}

fn messaging_origin<'a>(rows: &'a Rows, delivery_id: &str) -> Option<&'a Value> {
    message_of_delivery(rows, delivery_id).and_then(|message| truthy(message, "messaging"))
}

fn returns_to_same_chat(left: &Value, right: &Value) -> bool {
    optional_text(left, "linkId") == optional_text(right, "linkId")
        && text(left, "platformMessageId") == text(right, "platformMessageId")
}

pub fn answer_return<'a>(rows: &'a Rows, request_ids: &[&str], recipients: &[&str]) -> Option<&'a Value> {
    let [recipient] = recipients else {
        return None;
    };
    let origin = |request_id: &&str| {
        let request = rows.message(request_id).filter(|request| is_from_agent(request, recipient))?;
        request.get("messagingReturn").filter(|origin| !origin.is_null())
    };
    let origins: Vec<&Value> = request_ids.iter().map(origin).collect::<Option<_>>()?;
    let first = origins.first().copied().filter(|origin| optional_text(origin, "linkId").is_some())?;
    origins.iter().all(|origin| returns_to_same_chat(origin, first)).then_some(first)
}

fn answer_task_id<'a>(
    rows: &'a Rows,
    sender_agent_id: &str,
    request_id: Option<&str>,
    recipients: &[&str],
) -> Option<&'a str> {
    let [recipient] = recipients else {
        return None;
    };
    let request = rows.message(request_id?).filter(|request| is_from_agent(request, recipient))?;
    filled_text(request, "senderTaskId").filter(|_| rows.is_sent_to(text(request, "id"), sender_agent_id))
}

fn side_thread_waits_for(rows: &Rows, agent_id: &str, message_id: &str) -> bool {
    let Some(message) = rows.message(message_id) else {
        return false;
    };
    let Some((task_id, asker_id)) = filled_text(message, "senderTaskId").zip(sender_agent_id(message)) else {
        return false;
    };
    rows.messages_from_task(task_id).any(|request| {
        let request_id = text(request, "id");
        is_from_agent(request, asker_id)
            && !is_false(request, "expectsReply")
            && rows.is_sent_to(request_id, agent_id)
            && !rows.has_answer_from(agent_id, request_id)
    })
}

fn has_link(record: &Value, key: &str, link_id: &str) -> bool {
    record.get(key).is_some_and(|origin| optional_text(origin, "linkId") == Some(link_id))
}

fn unresolved_messaging_deliveries(rows: &Rows, link_id: &str) -> Outcome {
    let is_linked = |delivery: &&Row| rows.message_of(delivery).is_some_and(|row| has_link(row, "messaging", link_id));
    let mut deliveries: Vec<&Row> = rows.open_deliveries().filter(is_linked).collect();
    deliveries.sort_by(|left, right| compare_queue(left, right));
    rows.contexts(deliveries)
}

fn deliveries_to_return<'a>(rows: &'a Rows, link_id: &str, platform_message_id: &Value) -> Vec<&'a Row> {
    let on_link = |delivery: &&Row| {
        rows.message_of(delivery).is_some_and(|message| has_link(message, "messagingReturn", link_id))
    };
    let for_message = |delivery: &&Row| {
        let origin = rows.message_of(delivery).and_then(|message| message.get("messagingReturn"));
        origin.and_then(|origin| origin.get("platformMessageId")) == Some(platform_message_id)
    };
    let on_link: Vec<&Row> = rows.open_deliveries().filter(on_link).collect();
    let for_message: Vec<&Row> = on_link.iter().copied().filter(for_message).collect();
    if for_message.is_empty() { on_link } else { for_message }
}

fn first_queued_in_lane<'a>(work: &'a Work, agent_id: &'a str, lane: Option<&str>) -> Outcome<Option<&'a Row>> {
    for delivery in work.rows.queued_for(agent_id) {
        if !waits_plan(delivery) && work.is_in_lane(delivery, lane) && !work.is_held_reply(delivery)? {
            return Ok(Some(delivery));
        }
    }
    Ok(None)
}

fn is_behind_other_work(work: &Work, delivery: &Value, lane: Option<&str>, linked: &HashSet<&str>) -> Outcome<bool> {
    let agent_id = text(delivery, "recipientAgentId");
    let mut open = work.rows.open_deliveries_for(agent_id);
    let is_lane_active = open.any(|other| is_started(other) && work.is_in_lane(other, lane));
    let first = first_queued_in_lane(work, agent_id, lane)?;
    Ok(is_lane_active || first.is_some_and(|first| !linked.contains(text(first, "id"))))
}

fn pending_messaging_returns(work: &Work, link_id: &str, platform_message_id: &Value) -> Outcome {
    let deliveries = deliveries_to_return(work.rows, link_id, platform_message_id);
    let linked: HashSet<&str> = deliveries.iter().map(|delivery| text(delivery, "id")).collect();
    let mut returns: IndexMap<&str, MessagingReturn> = IndexMap::new();
    for delivery in deliveries {
        let agent_id = text(delivery, "recipientAgentId");
        let lane = work.lane(delivery);
        let started = !is_queued(delivery);
        let behind_other_work = !started && is_behind_other_work(work, delivery, lane.as_deref(), &linked)?;
        if started || !returns.contains_key(agent_id) {
            let lane = lane.unwrap_or_default();
            returns.insert(agent_id, MessagingReturn { agent_id, lane, started, behind_other_work });
        }
    }
    Ok(json!(returns.values().collect::<Vec<_>>()))
}

fn waits_for_teammate<'a>(work: &Work<'a>, agent_id: &str, delivery: &'a Value) -> bool {
    let teammate_id = text(delivery, "recipientAgentId");
    let is_completed = status(delivery) == "completed";
    teammate_id != agent_id
        && (is_completed || is_open(delivery))
        && (!is_completed || work.is_held_by_task(teammate_id, text(delivery, "messageId"), &HashSet::new()))
}

fn requests_from_task<'a>(
    rows: &'a Rows,
    agent_id: &'a str,
    task_id: Option<&'a str>,
) -> impl Iterator<Item = &'a Row> {
    rows.messages_from(agent_id)
        .filter(move |request| !is_false(request, "expectsReply") && optional_text(request, "senderTaskId") == task_id)
}

fn awaits_teammate(work: &Work, agent_id: &str, task_id: Option<&str>, turn_ids: Option<&HashSet<&str>>) -> bool {
    let is_from_turns = |request: &&Row| {
        let turn_id = work.rows.source_turn(text(request, "id")).unwrap_or("");
        turn_ids.is_none_or(|turn_ids| turn_ids.contains(turn_id))
    };
    requests_from_task(work.rows, agent_id, task_id)
        .filter(is_from_turns)
        .flat_map(|request| work.rows.deliveries_of_message(text(request, "id")))
        .any(|delivery| waits_for_teammate(work, agent_id, delivery))
}

fn teammate_still_works(work: &Work, agent_id: &str, task_id: Option<&str>) -> bool {
    let requests = requests_from_task(work.rows, agent_id, task_id);
    requests.flat_map(|request| work.rows.deliveries_of_message(text(request, "id"))).any(|delivery| {
        !is_queued(delivery)
            && waits_for_teammate(work, agent_id, delivery)
            && !work.rows.has_reply_from(text(delivery, "recipientAgentId"), text(delivery, "messageId"))
    })
}

fn task_requester_ids<'a>(rows: &'a Rows, task_id: &'a str) -> IndexSet<&'a str> {
    rows.messages_of_task(task_id)
        .filter(|message| sender_kind(message) == "agent")
        .flat_map(|message| texts(message, "requesterIds"))
        .collect()
}

fn is_open_teammate_request(rows: &Rows, agent_id: &str, request: &Value) -> bool {
    sender_kind(request) == "agent"
        && !is_from_agent(request, agent_id)
        && !is_truthy(request, "channelId")
        && !is_present(request, "replyToMessageId")
        && !is_false(request, "expectsReply")
        && !rows.has_reply_from(agent_id, text(request, "id"))
}

fn open_teammate_request_ids(rows: &Rows, agent_id: &str, turn_id: &str) -> Outcome {
    let mut ids = Vec::new();
    for delivery in rows.deliveries_of_turn(agent_id, turn_id).filter(|delivery| is_started(delivery)) {
        let request = rows.required_message_of(delivery)?;
        if is_open_teammate_request(rows, agent_id, request) {
            ids.push(text(request, "id"));
        }
    }
    Ok(json!(ids))
}

fn requests_held_by_task<'a>(rows: &'a Rows, agent_id: &'a str, task_id: &str) -> IndexSet<&'a str> {
    rows.messages_from(agent_id)
        .filter(|message| held_task_of(message) == task_id)
        .flat_map(|message| texts(message, "heldRequestIds"))
        .collect()
}

fn open_requests_held_by_task<'a>(rows: &'a Rows, agent_id: &'a str, task_id: &str) -> IndexSet<&'a str> {
    let mut ids = requests_held_by_task(rows, agent_id, task_id);
    ids.retain(|request_id| !rows.has_reply_from(agent_id, request_id));
    ids
}

fn is_report_on(message: &Value, task_id: &str, request_id: &str) -> bool {
    optional_text(message, "senderTaskId") == Some(task_id)
        && texts(message, "heldRequestIds").any(|held| held == request_id)
}

fn is_answered_in_report_turn(rows: &Rows, agent_id: &str, task_id: &str, request_id: &str) -> bool {
    let requester = rows.message(request_id).and_then(|request| sender_agent_id(request));
    let Some(requester_id) = requester.filter(|requester_id| !requester_id.is_empty()) else {
        return false;
    };
    let is_report = |delivery: &&Row| {
        status(delivery) == "completed"
            && rows.message_of(delivery).is_some_and(|message| is_report_on(message, task_id, request_id))
    };
    rows.deliveries_for(agent_id).filter(is_report).filter_map(|report| optional_text(report, "turnId")).any(
        |turn_id| {
            let in_turn = rows.deliveries_of_turn(agent_id, turn_id);
            let turn_request_ids = in_turn.map(|delivery| text(delivery, "messageId")).collect();
            has_message_from_turn_to(rows, (agent_id, turn_id), requester_id, &turn_request_ids, |_| true)
        },
    )
}

fn requests_left_by_task<'a>(work: &Work<'a>, agent_id: &'a str, task_id: &str) -> Vec<&'a str> {
    if work.has_own_work(agent_id, task_id) {
        return Vec::new();
    }
    let this_task = HashSet::from([task_id]);
    let is_left = |request_id: &&str| {
        !work.is_held_by_task(agent_id, request_id, &this_task)
            && !is_answered_in_report_turn(work.rows, agent_id, task_id, request_id)
    };
    open_requests_held_by_task(work.rows, agent_id, task_id).into_iter().filter(is_left).collect()
}

fn unanswered_recipients<'a>(rows: &'a Rows, request_id: &'a str) -> Vec<&'a str> {
    rows.deliveries_of_message(request_id)
        .filter(|delivery| matches!(status(delivery), "failed" | "interrupted" | "cancelled"))
        .map(|delivery| text(delivery, "recipientAgentId"))
        .filter(|recipient| !rows.has_answer_from(recipient, request_id))
        .collect()
}

fn still_working_recipients<'a>(work: &Work<'a>, agent_id: &str, request_id: &'a str) -> Vec<&'a str> {
    if work.rows.own_request(agent_id, request_id).is_none() {
        return Vec::new();
    }
    work.rows
        .deliveries_of_message(request_id)
        .filter(|delivery| work.still_works_on(delivery, request_id))
        .map(|delivery| text(delivery, "recipientAgentId"))
        .filter(|recipient| !work.rows.has_answer_from(recipient, request_id))
        .collect()
}

fn messaging_request_origin<'a>(rows: &'a Rows, agent_id: &'a str, turn_id: &'a str) -> Option<&'a Value> {
    rows.deliveries_of_turn(agent_id, turn_id)
        .filter(|delivery| is_started(delivery) && !is_present(delivery, "steeredAt"))
        .find_map(|delivery| truthy(rows.message_of(delivery)?, "messagingReturn"))
}

fn chain_origin_agent_id<'a>(rows: &'a Rows, message_id: &str) -> Option<&'a str> {
    let mut seen = HashSet::new();
    let mut message = rows.message(message_id)?;
    while seen.insert(text(message, "id")) {
        match optional_text(message, "replyToMessageId").and_then(|parent_id| rows.message(parent_id)) {
            Some(parent) => message = parent,
            None => return sender_agent_id(message),
        }
    }
    None
}

fn reply_reference_message_id<'a>(rows: &'a Rows, id: &'a str) -> Option<&'a str> {
    if rows.message(id).is_some() {
        return Some(id);
    }
    rows.delivery(id).and_then(|delivery| optional_text(delivery, "messageId"))
}

fn answered_request<'a>(rows: &'a Rows, agent_id: &str, answer: &Value) -> Option<&'a Row> {
    let request_id = optional_text(answer, "replyToMessageId").filter(|_| is_answer(answer))?;
    rows.own_request(agent_id, request_id)
}

fn user_request_of_reply<'a>(rows: &'a Rows, agent_id: &'a str, message_id: &str) -> Option<&'a Row> {
    let mut seen = HashSet::new();
    let mut reply = rows.message(message_id)?;
    while seen.insert(text(reply, "id")) {
        let request = answered_request(rows, agent_id, reply)?;
        let turn_id = rows.source_turn(text(request, "id"))?;
        let started: Vec<(&Row, &Row)> = rows
            .deliveries_for(agent_id)
            .filter(|delivery| has_worked_in_turn(delivery, turn_id))
            .filter_map(|delivery| Some((delivery, rows.message_of(delivery)?)))
            .collect();
        if let Some((delivery, message)) = started.iter().find(|(_, message)| sender_kind(message) == "user") {
            return (!is_truthy(message, "channelId")).then_some(*delivery);
        }
        let mut messages = started.into_iter().map(|(_, message)| message);
        reply = messages.find(|message| answered_request(rows, agent_id, message).is_some())?;
    }
    None
}

fn follows_up_own_answer(rows: &Rows, delivery: &Value) -> bool {
    let answer = filled_text(delivery, "replyToMessageId").and_then(|message_id| rows.message(message_id));
    sender_kind(delivery) == "agent"
        && is_false(delivery, "expectsReply")
        && answer.is_some_and(|answer| {
            is_answer(answer) && sender_agent_id(answer) == Some(text(delivery, "recipientAgentId"))
        })
}

fn routine_delivery_of_request<'a>(rows: &'a Rows, agent_id: &'a str, request_id: &str) -> Option<&'a Row> {
    let request = rows.message(request_id).filter(|request| is_from_agent(request, agent_id))?;
    let turn_id = rows.source_turn(text(request, "id")).filter(|turn_id| !turn_id.is_empty())?;
    rows.deliveries_for(agent_id).find(|delivery| {
        (has_turn(delivery, turn_id) || previous_turns(delivery).any(|previous| previous == turn_id))
            && rows.message_of(delivery).is_some_and(|message| sender_kind(message) == "routine")
    })
}

fn own_request_of_result(rows: &Rows, delivery: &Value) -> Option<Value> {
    let agent_id = text(delivery, "recipientAgentId");
    if sender_kind(delivery) != "agent"
        || sender_agent_id(delivery).unwrap_or("") == agent_id
        || !is_false(delivery, "expectsReply")
    {
        return None;
    }
    let request = rows.own_request(agent_id, filled_text(delivery, "replyToMessageId")?)?;
    let request_id = text(request, "id");
    if is_truthy(request, "channelId") {
        return None;
    }
    let turn_id = rows.source_turn(request_id).filter(|turn_id| !turn_id.is_empty())?;
    let is_from_routine = routine_delivery_of_request(rows, agent_id, request_id).is_some();
    (!is_from_routine).then(|| json!({ "createdAt": request.get("createdAt"), "turnId": turn_id }))
}

fn is_direct_request(rows: &Rows, message: &Value, sender_id: &str, recipient_id: &str) -> bool {
    is_from_agent(message, sender_id)
        && !is_false(message, "expectsReply")
        && !is_truthy(message, "channelId")
        && rows.is_sent_to(text(message, "id"), recipient_id)
}

fn is_first_request_since_asked(rows: &Rows, agent_id: &str, teammate_id: &str, message_id: &str) -> bool {
    let asked = rows.messages().rposition(|message| is_direct_request(rows, message, agent_id, teammate_id));
    let Some(asked) = asked else {
        return false;
    };
    let mut later = rows.messages().skip(asked + 1);
    later
        .find(|message| is_null(message, "replyToMessageId") && is_direct_request(rows, message, teammate_id, agent_id))
        .is_some_and(|message| text(message, "id") == message_id)
}

fn has_own_reply_from(rows: &Rows, delivery_id: &str) -> bool {
    let Some(delivery) = rows.delivery(delivery_id) else {
        return false;
    };
    let Some(turn_id) = filled_text(delivery, "turnId") else {
        return false;
    };
    let (agent_id, request_id) = (text(delivery, "recipientAgentId"), text(delivery, "messageId"));
    let turn_ids: HashSet<&str> = previous_turns(delivery).chain([turn_id]).collect();
    let is_from_these_turns = |key: &str| {
        !key.starts_with(AUTO_RESULT)
            && !key.starts_with(FAILED_REQUEST)
            && turn_ids.contains(key.rsplit(':').nth(1).unwrap_or(""))
    };
    rows.replies_to(request_id)
        .filter(|message| is_from_agent(message, agent_id))
        .any(|message| rows.keys_of(text(message, "id")).any(is_from_these_turns))
}

fn answers_handled_request(rows: &Rows, delivery_id: &str) -> bool {
    let Some(delivery) = rows.delivery(delivery_id) else {
        return false;
    };
    let Some(reply) = rows.message_of(delivery).filter(|reply| is_teammate_reply(reply)) else {
        return false;
    };
    let is_failure = |message_id: &str| rows.keys_of(message_id).any(|key| key.starts_with(FAILED_REQUEST));
    let is_same_answer = |answer: &Value| {
        is_answer(answer)
            && !is_failure(text(answer, "id"))
            && sender_agent_id(answer).unwrap_or("") == sender_agent_id(reply).unwrap_or("")
            && answer.get("replyToMessageId") == reply.get("replyToMessageId")
    };
    rows.deliveries_for(text(delivery, "recipientAgentId"))
        .take_while(|earlier| text(earlier, "id") != delivery_id)
        .filter(|earlier| status(earlier) == "completed")
        .filter(|earlier| optional_text(earlier, "turnId").is_some_and(|turn_id| !has_turn(delivery, turn_id)))
        .any(|earlier| rows.message_of(earlier).is_some_and(|answer| is_same_answer(answer)))
}

fn has_sent_result_for(rows: &Rows, delivery_id: &str) -> bool {
    let Some(delivery) = rows.delivery(delivery_id) else {
        return false;
    };
    let message_id = text(delivery, "messageId");
    filled_text(delivery, "turnId").is_some_and(|turn_id| {
        let mut turn_ids = previous_turns(delivery).chain([turn_id]);
        turn_ids.any(|turn_id| rows.key(&format!("{AUTO_RESULT}{turn_id}:{message_id}")).is_some())
    })
}

fn failed_outcome(delivery: &Value, recovered: bool) -> Option<FailedOutcome> {
    let is_steered =
        delivery.get("steeredAt").is_some() && optional_text(delivery, "turnId") != optional_text(delivery, "id");
    match status(delivery) {
        "failed" => Some(FailedOutcome::Failed),
        "interrupted" if is_steered => Some(FailedOutcome::Steered),
        "interrupted" if recovered => Some(FailedOutcome::Stopped),
        _ => None,
    }
}

fn first_utf16_units(text: &str, count: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().take(count).collect();
    String::from_utf16_lossy(&units)
}

fn failed_result_line(delivery: &Value, outcome: FailedOutcome) -> String {
    match outcome {
        FailedOutcome::Failed => {
            let reason = match delivery.get("error") {
                None | Some(Value::Null) => "The provider gave no reason.",
                Some(error) => error.as_str().unwrap_or(""),
            };
            let reason = first_utf16_units(reason, ERROR_LIMIT);
            format!(
                "Result: OpenBot note, not written by this teammate: the request failed before the teammate answered. {reason}"
            )
        }
        FailedOutcome::Steered => "Result: OpenBot note, not written by this teammate: the request went into a running turn of the teammate, and that turn ended before the teammate answered.".to_string(),
        FailedOutcome::Stopped => "Result: OpenBot note, not written by this teammate: the teammate's turn stopped when OpenBot or its provider restarted, before the teammate answered. Part of the work can be done.".to_string(),
    }
}

fn failed_unblock_line(outcome: FailedOutcome, is_temporary: bool) -> &'static str {
    match outcome {
        FailedOutcome::Failed if is_temporary => {
            "Unblock: The failure can be temporary. Send the request again one time if you still need the result. If it fails again, tell the user."
        }
        FailedOutcome::Failed => "Unblock: The user must fix the cause, then ask for the request again.",
        FailedOutcome::Steered => "Unblock: Send the request again if you still need the result.",
        FailedOutcome::Stopped => {
            "Unblock: Check what the teammate already did, then send the request again if you still need the result."
        }
    }
}

fn needs_failed_answer(rows: &Rows, request: &Value, requester_id: &str, teammate_id: &str) -> bool {
    let request_id = text(request, "id");
    let origin = chain_origin_agent_id(rows, request_id).filter(|origin| !origin.is_empty());
    !is_truthy(request, "channelId")
        && !requester_id.is_empty()
        && requester_id != teammate_id
        && origin.is_some_and(|origin| origin != teammate_id)
        && !is_false(request, "expectsReply")
        && !rows.has_reply_from(teammate_id, request_id)
}

fn failed_request_plan(rows: &Rows, delivery_id: &str, recovered: bool, is_temporary: bool) -> Option<Value> {
    let delivery = rows.delivery(delivery_id)?;
    let outcome = failed_outcome(delivery, recovered)?;
    let request = rows.message_of(delivery)?;
    let requester_id = sender_agent_id(request)?;
    let teammate_id = text(delivery, "recipientAgentId");
    if !needs_failed_answer(rows, request, requester_id, teammate_id) {
        return None;
    }
    let result = failed_result_line(delivery, outcome);
    let unblock = failed_unblock_line(outcome, is_temporary);
    let mut input = Map::new();
    let mut set = |key: &str, value: Value| input.insert(key.to_string(), value);
    set("sender", json!({ "kind": "agent", "agentId": teammate_id }));
    if let Some(requester_ids) = truthy(request, "requesterIds") {
        set("requesterIds", requester_ids.clone());
    }
    set("recipientAgentIds", json!([requester_id]));
    set("text", json!(format!("Status: blocked\n{result}\nEvidence: none\n{unblock}")));
    set("replyToMessageId", json!(text(request, "id")));
    set("expectsReply", json!(false));
    set("idempotencyKey", json!(format!("{FAILED_REQUEST}{delivery_id}")));
    let answer_task_id = truthy(request, "senderTaskId");
    Some(json!({ "requesterId": requester_id, "answerTaskId": answer_task_id, "input": input }))
}

pub fn outgoing_request_status<'s>(
    work: &Work,
    delivery: &Value,
    delivery_status: &'s str,
    expects_reply: bool,
) -> &'s str {
    let is_held = || {
        let (agent_id, request_id) = (text(delivery, "recipientAgentId"), text(delivery, "messageId"));
        work.is_held_by_task(agent_id, request_id, &HashSet::new())
    };
    let is_answered = || {
        let stored = work.rows.delivery(text(delivery, "id"));
        stored.is_some_and(|stored| work.has_answered_request(stored))
    };
    match delivery_status {
        "completed" if expects_reply && is_held() => "running",
        "starting" | "running" if expects_reply && is_answered() => "completed",
        _ => delivery_status,
    }
}

pub fn run(mailbox: &mut Mailbox, name: &str, args: &Args) -> Outcome {
    let rows = &mailbox.rows;
    match name {
        "messagingOrigin" => Ok(json!(messaging_origin(rows, args.text(1)?))),
        "answerReturn" => Ok(json!(answer_return(rows, &args.texts(1)?, &args.texts(2)?))),
        "answerTaskId" => Ok(json!(answer_task_id(rows, args.text(1)?, args.optional_text(2)?, &args.texts(3)?))),
        "sideThreadWaitsFor" => Ok(json!(side_thread_waits_for(rows, args.text(1)?, args.text(2)?))),
        "unresolvedMessagingDeliveries" => unresolved_messaging_deliveries(rows, args.text(1)?),
        "taskIdForDelivery" => {
            let message = message_of_delivery(rows, args.text(1)?);
            Ok(json!(message.and_then(|message| optional_text(message, "taskId"))))
        }
        "taskRequesterIds" => Ok(json!(task_requester_ids(rows, args.text(1)?))),
        "openTeammateRequestIds" => open_teammate_request_ids(rows, args.text(1)?, args.text(2)?),
        "requestsHeldByTask" => Ok(json!(requests_held_by_task(rows, args.text(1)?, args.text(2)?))),
        "openRequestsHeldByTask" => Ok(json!(open_requests_held_by_task(rows, args.text(1)?, args.text(2)?))),
        "heldRequestIdsOf" => Ok(array_field(rows.message(args.text(1)?), "heldRequestIds")),
        "requestSenderAgentId" => {
            let request = rows.message(args.text(1)?);
            Ok(json!(request.and_then(|request| sender_agent_id(request))))
        }
        "unansweredRecipients" => Ok(json!(unanswered_recipients(rows, args.text(1)?))),
        "answersMessagingRequest" => Ok(json!(messaging_request_origin(rows, args.text(1)?, args.text(2)?).is_some())),
        "messagingRequestOrigin" => Ok(json!(messaging_request_origin(rows, args.text(1)?, args.text(2)?))),
        "chainOriginAgentId" => Ok(json!(chain_origin_agent_id(rows, args.text(1)?))),
        "replyReferenceMessageId" => Ok(json!(reply_reference_message_id(rows, args.text(1)?))),
        "answersRequestOf" => {
            let (agent_id, reply) = (args.text(1)?, rows.message(args.text(2)?));
            Ok(json!(reply.is_some_and(|reply| answered_request(rows, agent_id, reply).is_some())))
        }
        "userRequestOfReply" => rows.optional_context(user_request_of_reply(rows, args.text(1)?, args.text(2)?)),
        "followsUpOwnAnswer" => Ok(json!(follows_up_own_answer(rows, args.value(1)))),
        "ownRequestOfResult" => Ok(json!(own_request_of_result(rows, args.value(1)))),
        "expectsReply" => {
            let message = rows.message(args.text(1)?);
            Ok(json!(message.is_none_or(|message| !is_false(message, "expectsReply"))))
        }
        "senderMember" => Ok(field(rows.message(args.text(1)?), "senderMember")),
        "requesterIds" => Ok(array_field(rows.message(args.text(1)?), "requesterIds")),
        "hasReplyFrom" => Ok(json!(rows.has_reply_from(args.text(1)?, args.text(2)?))),
        "isFirstRequestSinceAsked" => {
            Ok(json!(is_first_request_since_asked(rows, args.text(1)?, args.text(2)?, args.text(3)?)))
        }
        "hasOwnReplyFrom" => Ok(json!(has_own_reply_from(rows, args.text(1)?))),
        "answersHandledRequest" => Ok(json!(answers_handled_request(rows, args.text(1)?))),
        "hasSentResultFor" => Ok(json!(has_sent_result_for(rows, args.text(1)?))),
        "planFailedRequest" => Ok(json!(failed_request_plan(rows, args.text(1)?, args.flag(2)?, args.flag(3)?))),
        "routineDeliveryOfRequest" => {
            rows.optional_context(routine_delivery_of_request(rows, args.text(1)?, args.text(2)?))
        }
        _ => Err(Failure::unknown(name)),
    }
}

pub fn run_with_facts(mailbox: &mut Mailbox, name: &str, args: &Args, facts: &Facts) -> Outcome {
    let work = mailbox.work(facts);
    match name {
        "pendingMessagingReturns" => pending_messaging_returns(&work, args.text(2)?, args.value(3)),
        "awaitedThreadRequests" => Ok(json!(work.awaited_requests())),
        "awaitsTeammate" => {
            let turn_ids: Option<HashSet<&str>> =
                if args.is_missing(4) { None } else { Some(args.texts(4)?.into_iter().collect()) };
            Ok(json!(awaits_teammate(&work, args.text(2)?, args.optional_text(3)?, turn_ids.as_ref())))
        }
        "teammateStillWorks" => Ok(json!(teammate_still_works(&work, args.text(2)?, args.optional_text(3)?))),
        "requestsLeftByTask" => Ok(json!(requests_left_by_task(&work, args.text(2)?, args.text(3)?))),
        "heldByTask" => {
            let except_task_ids = args.texts(4)?.into_iter().collect();
            Ok(json!(work.is_held_by_task(args.text(2)?, args.text(3)?, &except_task_ids)))
        }
        "taskStillWorks" => Ok(json!(work.task_still_works(args.text(2)?, args.text(3)?))),
        "taskAwaitsTeammate" => Ok(json!(work.task_awaits_teammate(args.text(2)?, args.text(3)?))),
        "stillWorkingRecipients" => Ok(json!(still_working_recipients(&work, args.text(2)?, args.text(3)?))),
        "outgoingRequestStatus" => {
            let delivery = args.value(2);
            Ok(json!(outgoing_request_status(&work, delivery, status(delivery), args.flag(3)?)))
        }
        _ => Err(Failure::unknown(name)),
    }
}
