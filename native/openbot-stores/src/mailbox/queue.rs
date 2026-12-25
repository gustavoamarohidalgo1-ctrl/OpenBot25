use super::Mailbox;
use super::facts::Facts;
use super::lanes::is_lane_active;
use super::records::{
    RESTARTED_RESULT, compare_queue, filled_text, has_place_in_queue, is_answer, is_chat_message_from_person, is_false,
    is_from_agent, is_null, is_open, is_present, is_queued, is_started, is_true, is_truthy, list, optional_text,
    sender_agent_id, sender_kind, status, text, waits_plan,
};
use super::rows::{Row, Rows};
use super::shapes::public_delivery;
use super::work::Work;
use crate::args::{Args, reply};
use crate::failure::{Failure, Outcome};
use indexmap::IndexSet;
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};

type MissingRow = (String, String);

struct RuntimeLimits {
    attention: usize,
    working: usize,
    text: usize,
}

fn is_welcome(message: &Value) -> bool {
    is_true(message, "welcome")
}

fn is_execution(message: &Value) -> bool {
    ["channelId", "messaging", "taskId", "welcome"].iter().any(|key| is_truthy(message, key))
}

fn missing_row(delivery: &Value) -> MissingRow {
    (text(delivery, "id").to_string(), text(delivery, "messageId").to_string())
}

fn ids<'a>(deliveries: impl IntoIterator<Item = &'a Row>) -> Value {
    deliveries.into_iter().map(|delivery| text(delivery, "id")).collect()
}

fn recipients<'a>(deliveries: impl Iterator<Item = &'a Row>) -> Outcome {
    reply(deliveries.map(|delivery| text(delivery, "recipientAgentId")).collect::<IndexSet<_>>())
}

fn snapshot<'a>(
    rows: &Rows,
    agent_id: &str,
    deliveries: impl Iterator<Item = &'a Row>,
    missing: &mut Vec<MissingRow>,
) -> Value {
    let mut deliveries: Vec<&Row> = deliveries.collect();
    deliveries.sort_by(|left, right| compare_queue(left, right));
    let mut place = 0;
    let mut has_welcome = false;
    let mut listed = Vec::new();
    for delivery in deliveries {
        place += usize::from(has_place_in_queue(delivery));
        match rows.message_of(delivery) {
            None => missing.push(missing_row(delivery)),
            Some(message) if is_execution(message) => has_welcome |= is_open(delivery) && is_welcome(message),
            Some(message) => listed.push(public_delivery(delivery, message, Some(place))),
        }
    }
    let mut snapshot = Map::from_iter([("agentId".to_string(), json!(agent_id))]);
    if has_welcome {
        snapshot.insert("welcome".to_string(), json!(true));
    }
    snapshot.insert("deliveries".to_string(), Value::Array(listed));
    Value::Object(snapshot)
}

fn active_snapshots(
    rows: &Rows,
    agent_ids: Vec<&str>,
    failed_turns: &HashMap<String, String>,
    missing: &mut Vec<MissingRow>,
) -> Value {
    let agent_ids: IndexSet<&str> = agent_ids.into_iter().collect();
    let snapshots = agent_ids.into_iter().map(|agent_id| {
        let failures = failures_of(rows, agent_id, failed_turns);
        let active = rows.deliveries_in_order(rows.open_deliveries_for(agent_id).chain(failures));
        snapshot(rows, agent_id, active.into_iter(), missing)
    });
    snapshots.collect()
}

fn failures_of<'a>(
    rows: &'a Rows,
    agent_id: &'a str,
    failed_turns: &'a HashMap<String, String>,
) -> impl Iterator<Item = &'a Row> {
    let turn = failed_turns.get(agent_id).into_iter();
    turn.flat_map(|turn_id| rows.deliveries_of_turn(agent_id, turn_id)).filter(|delivery| status(delivery) == "failed")
}

fn task_routine_deliveries(rows: &Rows, agent_id: &str) -> Value {
    let places = rows.queued_for(agent_id).into_iter().filter(|delivery| has_place_in_queue(delivery));
    let places: HashMap<&str, usize> =
        places.enumerate().map(|(index, delivery)| (text(delivery, "id"), index + 1)).collect();
    let public = |delivery: &Row| {
        let message = rows.message_of(delivery)?;
        let is_task_run = filled_text(message, "taskId").is_some() && sender_kind(message) == "routine";
        is_task_run.then(|| public_delivery(delivery, message, places.get(text(delivery, "id")).copied()))
    };
    rows.deliveries_for(agent_id).filter_map(public).collect()
}

fn open_welcome_delivery<'a>(rows: &'a Rows, agent_id: &'a str) -> Option<&'a Row> {
    rows.open_deliveries_for(agent_id).find(|delivery| rows.message_of(delivery).is_some_and(|row| is_welcome(row)))
}

fn message_of_delivery<'a>(rows: &'a Rows, delivery_id: &str) -> Option<&'a Row> {
    rows.delivery(delivery_id).and_then(|delivery| rows.message_of(delivery))
}

fn clipped(text: &str, limit: usize) -> String {
    let units: Vec<u16> = text.encode_utf16().take(limit).collect();
    String::from_utf16_lossy(&units)
}

fn runtime_item(delivery: &Value, message: &Value, text_limit: usize) -> Value {
    json!({
        "id": text(delivery, "id"),
        "agentId": text(delivery, "recipientAgentId"),
        "turnId": delivery.get("turnId"),
        "status": status(delivery),
        "text": clipped(text(message, "text"), text_limit),
        "error": optional_text(delivery, "error").map(|error| clipped(error, text_limit)),
    })
}

fn first_of_each_agent<'a>(
    rows: &Rows,
    deliveries: impl Iterator<Item = &'a Row>,
    limit: usize,
    text_limit: usize,
    missing: &mut Vec<MissingRow>,
) -> Vec<Value> {
    let mut agents = HashSet::new();
    let mut items = Vec::new();
    for delivery in deliveries {
        let Some(message) = rows.message_of(delivery) else {
            missing.push(missing_row(delivery));
            continue;
        };
        if !is_welcome(message) && agents.insert(text(delivery, "recipientAgentId")) && items.len() < limit {
            items.push(runtime_item(delivery, message, text_limit));
        }
    }
    items
}

fn runtime_work(
    rows: &Rows,
    agent_ids: Vec<&str>,
    failed_turns: &HashMap<String, String>,
    limits: &RuntimeLimits,
    missing: &mut Vec<MissingRow>,
) -> Vec<Value> {
    let agent_ids: IndexSet<&str> = agent_ids.into_iter().collect();
    let open = agent_ids.iter().flat_map(|agent_id| rows.open_deliveries_for(agent_id));
    let started = open.filter(|delivery| is_started(delivery));
    let working = first_of_each_agent(rows, started, limits.working, limits.text, missing);
    let failures = agent_ids.iter().flat_map(|agent_id| failures_of(rows, agent_id, failed_turns));
    let mut items = first_of_each_agent(
        rows,
        rows.deliveries_in_order(failures).into_iter(),
        limits.attention,
        limits.text,
        missing,
    );
    items.extend(working);
    items
}

fn sender_agent_ids(rows: &Rows, agent_id: &str, missing: &mut Vec<MissingRow>) -> Outcome {
    let mut agents = IndexSet::new();
    for delivery in rows.deliveries_for(agent_id) {
        match rows.message_of(delivery) {
            Some(message) => agents.extend(sender_agent_id(message)),
            None => missing.push(missing_row(delivery)),
        }
    }
    reply(agents)
}

fn next_queued(mailbox: &Mailbox, work: &Work, agent_id: &str, lane: Option<&str>, held_after: f64) -> Outcome {
    if is_lane_active(work, agent_id, lane) {
        return Ok(Value::Null);
    }
    for candidate in work.rows.queued_for(agent_id) {
        if !work.is_in_lane(candidate, lane) || work.is_held_reply(candidate)? {
            continue;
        }
        return work.rows.optional_context(mailbox.may_start(candidate, held_after).then_some(candidate));
    }
    Ok(Value::Null)
}

fn replies_to_start_with(mailbox: &Mailbox, work: &Work, next: &Row, held_after: f64) -> Outcome<Vec<Row>> {
    let rows = work.rows;
    let answer = rows.required_message_of(next)?;
    let Some(request_id) = filled_text(answer, "replyToMessageId").filter(|_| is_answer(answer)) else {
        return Ok(Vec::new());
    };
    let lane = work.lane(next);
    let mut selected = Vec::new();
    for candidate in rows.queued_for(text(next, "recipientAgentId")) {
        if text(candidate, "id") == text(next, "id")
            || !mailbox.may_start(candidate, held_after)
            || work.lane(candidate) != lane
        {
            continue;
        }
        let reply = rows.required_message_of(candidate)?;
        if is_answer(reply) && optional_text(reply, "replyToMessageId") == Some(request_id) {
            selected.push(candidate.clone());
        }
    }
    Ok(selected)
}

fn queued_after(work: &Work, next: &Row) -> Outcome<Vec<Row>> {
    let lane = work.lane(next);
    let mut queued = Vec::new();
    for candidate in work.rows.queued_for(text(next, "recipientAgentId")) {
        if work.lane(candidate) == lane && !work.is_held_reply(candidate)? {
            queued.push(candidate.clone());
        }
    }
    let after = queued.iter().position(|candidate| text(candidate, "id") == text(next, "id")).map(|index| index + 1);
    Ok(queued.split_off(after.unwrap_or(queued.len())))
}

fn resumed_turn(delivery: &Value) -> Option<&Value> {
    delivery.get("resumeAfterUsageLimit")?.get("turnId")
}

fn run_to_start_with(
    mailbox: &Mailbox,
    work: &Work,
    next: &Row,
    held_after: f64,
    belongs: impl Fn(&Value, &Value) -> bool,
) -> Outcome<Vec<Row>> {
    let first = work.rows.required_message_of(next)?;
    let mut run = Vec::new();
    if !belongs(next, first) {
        return Ok(run);
    }
    for candidate in queued_after(work, next)? {
        let message = work.rows.required_message_of(&candidate)?;
        if !mailbox.may_start(&candidate, held_after)
            || resumed_turn(&candidate) != resumed_turn(next)
            || !belongs(&candidate, message)
        {
            break;
        }
        run.push(candidate);
    }
    Ok(run)
}

fn member_id(message: &Value) -> Option<&Value> {
    message.get("senderMember")?.get("id")
}

fn user_messages_to_start_with(mailbox: &Mailbox, work: &Work, next: &Row, held_after: f64) -> Outcome<Vec<Row>> {
    let member = work.rows.message_of(next).and_then(|message| member_id(message));
    run_to_start_with(mailbox, work, next, held_after, |_, message| {
        is_chat_message_from_person(message) && member_id(message) == member
    })
}

fn is_plain_own_task_report(rows: &Rows, delivery: &Value, message: &Value) -> bool {
    is_present(message, "senderTaskId")
        && is_from_agent(message, text(delivery, "recipientAgentId"))
        && !is_present(message, "channelId")
        && !is_present(message, "messaging")
        && is_false(message, "expectsReply")
        && is_null(message, "replyToMessageId")
        && list(message, "heldRequestIds").next().is_none()
        && list(message, "requesterIds").next().is_none()
        && delivery.get("planContinuation").is_none()
        && rows.key(&format!("{RESTARTED_RESULT}{}", text(delivery, "id"))).is_none()
}

fn own_task_reports_to_start_with(mailbox: &Mailbox, work: &Work, next: &Row, held_after: f64) -> Outcome<Vec<Row>> {
    run_to_start_with(mailbox, work, next, held_after, |delivery, message| {
        is_plain_own_task_report(work.rows, delivery, message)
    })
}

fn plan_continuations_to_start_with(work: &Work, next: &Row) -> Vec<Row> {
    if !waits_plan(next) {
        return Vec::new();
    }
    let lane = work.lane(next);
    let queued = work.rows.queued_for(text(next, "recipientAgentId")).into_iter();
    let others = queued.filter(|candidate| {
        text(candidate, "id") != text(next, "id") && waits_plan(candidate) && work.lane(candidate) == lane
    });
    others.cloned().collect()
}

fn agents_with_edit_holds(mailbox: &Mailbox, held_after: f64) -> Outcome {
    let is_held = |delivery: &&Row| is_queued(delivery) && mailbox.is_held_by_edit(delivery, held_after);
    recipients(mailbox.rows.open_deliveries().filter(is_held))
}

fn limit(args: &Args, index: usize) -> Outcome<usize> {
    Ok(usize::try_from(args.integer(index)?).unwrap_or(0))
}

fn failed_turns(args: &Args, index: usize) -> Outcome<HashMap<String, String>> {
    let pairs: Vec<(String, String)> = args.parse(index)?;
    Ok(pairs.into_iter().collect())
}

fn list_runtime_work(mailbox: &mut Mailbox, args: &Args) -> Outcome {
    let limits = RuntimeLimits { attention: limit(args, 3)?, working: limit(args, 4)?, text: limit(args, 5)? };
    with_missing_rows(mailbox, "items", |rows, missing| {
        Ok(json!(runtime_work(rows, args.texts(1)?, &failed_turns(args, 2)?, &limits, missing)))
    })
    .map(|mut answer| {
        answer["error"] = Value::Null;
        answer
    })
}

fn with_missing_rows(
    mailbox: &mut Mailbox,
    name: &str,
    ask: impl FnOnce(&Rows, &mut Vec<MissingRow>) -> Outcome,
) -> Outcome {
    let mut missing = Vec::new();
    let answer = ask(&mailbox.rows, &mut missing)?;
    let missing = mailbox.new_missing_rows(missing.iter().map(|(delivery, message)| (&**delivery, &**message)));
    Ok(json!({ name: answer, "missing": missing }))
}

pub fn run(mailbox: &mut Mailbox, name: &str, args: &Args) -> Outcome {
    match name {
        "listQueue" => {
            return with_missing_rows(mailbox, "snapshot", |rows, missing| {
                let agent_id = args.text(1)?;
                Ok(snapshot(rows, agent_id, rows.deliveries_for(agent_id), missing))
            });
        }
        "listActiveQueues" => {
            return with_missing_rows(mailbox, "snapshots", |rows, missing| {
                Ok(active_snapshots(rows, args.texts(1)?, &failed_turns(args, 2)?, missing))
            });
        }
        "senderAgentIdsForRecipient" => {
            return with_missing_rows(mailbox, "agents", |rows, missing| {
                sender_agent_ids(rows, args.text(1)?, missing)
            });
        }
        "listRuntimeWork" => return list_runtime_work(mailbox, args),
        "agentsWithEditHolds" => return agents_with_edit_holds(mailbox, args.number(1)?),
        _ => {}
    }
    let rows = &mailbox.rows;
    match name {
        "queuedExecutionDeliveryIds" => {
            let is_run = |delivery: &&Row| {
                has_place_in_queue(delivery) && rows.message_of(delivery).is_some_and(|message| is_execution(message))
            };
            Ok(ids(rows.queued_for(args.text(1)?).into_iter().filter(is_run)))
        }
        "taskRoutineDeliveries" => Ok(task_routine_deliveries(rows, args.text(1)?)),
        "openWelcomeDelivery" => Ok(json!(open_welcome_delivery(rows, args.text(1)?).map(|delivery| &**delivery))),
        "isWelcomeDelivery" => {
            Ok(json!(message_of_delivery(rows, args.text(1)?).is_some_and(|message| is_welcome(message))))
        }
        "isAgentSetupDelivery" => {
            Ok(json!(message_of_delivery(rows, args.text(1)?).is_some_and(|message| is_true(message, "agentSetup"))))
        }
        "queuedDeliveryIds" => Ok(ids(rows.queued_for(args.text(1)?))),
        "queuedPositions" => reply(rows.queued_positions().into_iter().collect::<Vec<_>>()),
        "hasUnfinishedDelivery" => Ok(json!(rows.open_deliveries_for(args.text(1)?).next().is_some())),
        "hasQueuedDelivery" => Ok(json!(rows.open_deliveries_for(args.text(1)?).any(|delivery| is_queued(delivery)))),
        "hasStartedDelivery" => Ok(json!(rows.open_deliveries_for(args.text(1)?).any(|delivery| is_started(delivery)))),
        "unresolvedAgentIds" => recipients(rows.open_deliveries().filter(|delivery| is_started(delivery))),
        "unresolvedDeliveries" => rows.contexts(rows.open_deliveries().filter(|delivery| is_started(delivery))),
        _ => Err(Failure::unknown(name)),
    }
}

pub fn run_with_facts(mailbox: &mut Mailbox, name: &str, args: &Args, facts: &Facts) -> Outcome {
    let mailbox = &*mailbox;
    let work = mailbox.work(facts);
    if name == "nextQueued" {
        return next_queued(mailbox, &work, args.text(2)?, args.optional_text(3)?, args.number(4)?);
    }
    let Some(next) = work.rows.delivery(args.text(2)?) else {
        return Ok(json!([]));
    };
    let selected = match name {
        "repliesToStartWith" => replies_to_start_with(mailbox, &work, next, args.number(3)?)?,
        "userMessagesToStartWith" => user_messages_to_start_with(mailbox, &work, next, args.number(3)?)?,
        "ownTaskReportsToStartWith" => own_task_reports_to_start_with(mailbox, &work, next, args.number(3)?)?,
        "planContinuationsToStartWith" => plan_continuations_to_start_with(&work, next),
        _ => return Err(Failure::unknown(name)),
    };
    work.rows.contexts(&selected)
}
