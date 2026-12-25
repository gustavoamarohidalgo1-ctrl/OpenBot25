use super::Mailbox;
use super::facts::Facts;
use super::records::{
    filled_text, has_turn, is_answer, is_false, is_from_agent, is_null, is_open, is_present, is_queued, is_started,
    is_truthy, optional_text, sender_agent_id, status, text, texts,
};
use super::rows::{Row, Rows};
use super::work::Work;
use crate::args::Args;
use crate::conversation::writer::messages::unavailable;
use crate::failure::{Failure, Outcome};
use serde_json::{Value, json};
use std::collections::HashSet;

const RUNS_OF_ONE_ID: u32 = 16;

pub fn previous_turns(delivery: &Value) -> impl Iterator<Item = &str> {
    delivery.get("resumeAfterUsageLimit").into_iter().flat_map(|resume| texts(resume, "previousTurnIds"))
}

fn continued_turns(delivery: &Value) -> impl Iterator<Item = &str> {
    delivery.get("planContinuation").into_iter().flat_map(|plan| texts(plan, "turnIds"))
}

pub fn has_worked_in_turn(delivery: &Value, turn_id: &str) -> bool {
    has_turn(delivery, turn_id)
        || previous_turns(delivery).any(|previous| previous == turn_id)
        || continued_turns(delivery).any(|continued| continued == turn_id)
}

fn messages_from_turn<'a>(rows: &'a Rows, agent_id: &'a str, turn_id: &'a str) -> impl Iterator<Item = &'a Row> {
    rows.messages_from(agent_id).filter(move |message| rows.source_turn(text(message, "id")) == Some(turn_id))
}

pub fn has_message_from_turn_to(
    rows: &Rows,
    (agent_id, turn_id): (&str, &str),
    recipient_agent_id: &str,
    turn_request_ids: &HashSet<&str>,
    counts: impl Fn(&Value) -> bool,
) -> bool {
    messages_from_turn(rows, agent_id, turn_id).any(|message| {
        counts(message)
            && !optional_text(message, "replyToMessageId").is_some_and(|id| turn_request_ids.contains(id))
            && rows.is_sent_to(text(message, "id"), recipient_agent_id)
    })
}

fn is_reply_or_request(message: &Value) -> bool {
    !is_null(message, "replyToMessageId") || !is_false(message, "expectsReply")
}

fn has_message_of_kind(rows: &Rows, args: &Args, counts: impl Fn(&Value) -> bool) -> Outcome {
    let turn = (args.text(1)?, args.text(2)?);
    let turn_request_ids = args.texts(4)?.into_iter().collect();
    Ok(json!(has_message_from_turn_to(rows, turn, args.text(3)?, &turn_request_ids, counts)))
}

fn has_reply_from_turn(rows: &Rows, agent_id: &str, turn_id: &str, request_id: &str, recipient_agent_id: &str) -> bool {
    rows.replies_to(request_id).any(|message| {
        is_from_agent(message, agent_id)
            && rows.source_turn(text(message, "id")) == Some(turn_id)
            && rows.is_sent_to(text(message, "id"), recipient_agent_id)
    })
}

fn sent_from_turn(rows: &Rows, agent_id: &str, turn_id: &str) -> Value {
    let summary = |message: &Row| {
        let deliveries = rows.deliveries_of_message(text(message, "id"));
        let recipients: Vec<_> = deliveries.map(|delivery| delivery.get("recipientAgentId")).collect();
        json!({ "recipientAgentIds": recipients, "text": message.get("text") })
    };
    messages_from_turn(rows, agent_id, turn_id).map(summary).collect()
}

fn has_request_from_turn(rows: &Rows, agent_id: &str, turn_id: &str) -> bool {
    messages_from_turn(rows, agent_id, turn_id).any(|message| !is_false(message, "expectsReply"))
}

fn joins_running_turn(rows: &Rows, delivery_id: &str) -> Outcome<bool> {
    let Some(delivery) = rows.delivery(delivery_id).filter(|delivery| is_queued(delivery)) else {
        return Ok(false);
    };
    let message = rows.required_message_of(delivery)?;
    if is_truthy(message, "channelId") || is_truthy(message, "messaging") {
        return Ok(false);
    }
    if !is_null(message, "replyToMessageId") && !is_false(message, "expectsReply") {
        return Ok(false);
    }
    let request_id = optional_text(message, "replyToMessageId").filter(|_| is_answer(message));
    Ok(request_id.is_none_or(|request_id| rows.deliveries_of_message(request_id).count() < 2))
}

fn origins_of_run(run_id: &str) -> Outcome<Vec<String>> {
    let Some(at) = run_id.len().checked_sub(8) else {
        return Ok(Vec::new());
    };
    let (head, tail) = run_id.split_at_checked(at).ok_or_else(unavailable)?;
    if !tail.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Ok(Vec::new());
    }
    let runs = |last: u32| (1..=RUNS_OF_ONE_ID).map(|run| format!("{head}{:08x}", last ^ run)).collect();
    Ok(u32::from_str_radix(tail, 16).map(runs).unwrap_or_default())
}

fn is_provider_message(delivery: &Value, message_id: &str) -> bool {
    text(delivery, "id") == message_id
        || (delivery.get("resumeAfterUsageLimit").is_some()
            && (has_turn(delivery, message_id) || previous_turns(delivery).any(|previous| previous == message_id)))
        || continued_turns(delivery).any(|continued| continued == message_id)
}

fn delivery_for_provider_message(rows: &Rows, agent_id: &str, message_id: &str) -> Outcome {
    if let Some(delivery) = rows.deliveries_for(agent_id).find(|delivery| is_provider_message(delivery, message_id)) {
        return rows.context(delivery);
    }
    let origins = origins_of_run(message_id)?;
    rows.optional_context(origins.iter().find_map(|delivery_id| rows.delivery_to(agent_id, delivery_id)))
}

fn delivery_for_message<'a>(rows: &'a Rows, message_id: &'a str, agent_id: &str) -> Option<&'a Row> {
    rows.deliveries_of_message(message_id).find(|delivery| text(delivery, "recipientAgentId") == agent_id)
}

fn is_steered_into_other_work(rows: &Rows, delivery_id: &str) -> bool {
    rows.delivery(delivery_id)
        .is_some_and(|delivery| is_present(delivery, "steeredAt") && delivery.get("turnId") != delivery.get("id"))
}

fn serves_external_chat(rows: &Rows, agent_id: &str, turn_id: &str) -> bool {
    let mut seen = HashSet::from([(agent_id, turn_id)]);
    let mut open: Vec<&Row> = rows.deliveries_of_turn(agent_id, turn_id).filter(|row| is_started(row)).collect();
    while let Some(delivery) = open.pop() {
        let Some(message) = rows.message_of(delivery) else {
            continue;
        };
        if is_present(message, "messaging") || is_present(message, "messagingReturn") {
            return true;
        }
        let source_turn = rows.source_turn(text(message, "id"));
        let Some(source) = sender_agent_id(message).zip(source_turn).filter(|source| seen.insert(*source)) else {
            continue;
        };
        open.extend(rows.deliveries_for(source.0).filter(|delivery| has_worked_in_turn(delivery, source.1)));
    }
    false
}

fn contexts_of_turn(rows: &Rows, args: &Args, is_wanted: impl Fn(&Value) -> bool) -> Outcome {
    rows.contexts(rows.deliveries_of_turn(args.text(1)?, args.text(2)?).filter(|delivery| is_wanted(delivery)))
}

fn deliveries_to<'a>(rows: &'a Rows, message: &'a Value, agent_id: &str) -> Vec<&'a Row> {
    let deliveries = rows.deliveries_of_message(text(message, "id"));
    deliveries.filter(|delivery| text(delivery, "recipientAgentId") == agent_id).collect()
}

fn answers_to<'a>(rows: &'a Rows, sent: &'a Value, agent_id: &str) -> Vec<&'a Row> {
    let teammate_id = text(sent, "recipientAgentId");
    let turn_id = filled_text(sent, "turnId");
    let answers = rows.replies_to(text(sent, "messageId"));
    let mut found: Vec<&Row> =
        answers.filter(|answer| is_answer(answer) && is_from_agent(answer, teammate_id)).collect();
    for turn_id in turn_id.into_iter().chain(previous_turns(sent).filter(|_| turn_id.is_some())) {
        let messages = messages_from_turn(rows, teammate_id, turn_id);
        for update in messages.filter(|message| is_false(message, "expectsReply")) {
            let is_new = !found.iter().any(|known| text(known, "id") == text(update, "id"));
            if is_new && !deliveries_to(rows, update, agent_id).is_empty() {
                found.push(update);
            }
        }
    }
    found
}

struct RoutineRun<'a> {
    rows: &'a Rows,
    agent_id: &'a str,
    turns: HashSet<&'a str>,
    read: Vec<(&'a str, &'a str)>,
    waiting: bool,
}

impl<'a> RoutineRun<'a> {
    fn read_answer(&mut self, delivery: &'a Value) {
        if is_open(delivery) {
            self.waiting = true;
        }
        let Some(turn_id) = filled_text(delivery, "turnId") else {
            return;
        };
        if status(delivery) != "completed" || self.turns.contains(turn_id) || delivery.get("steeredAt").is_some() {
            return;
        }
        self.turns.insert(turn_id);
        self.turns.extend(previous_turns(delivery));
        self.read.push((turn_id, text(delivery, "createdAt")));
    }

    fn follow(&mut self, sent: &'a Value) {
        let answers = answers_to(self.rows, sent, self.agent_id);
        if answers.is_empty() && (is_open(sent) || status(sent) == "completed") {
            self.waiting = true;
        }
        for answer in answers {
            for delivery in deliveries_to(self.rows, answer, self.agent_id) {
                self.read_answer(delivery);
            }
        }
    }

    fn follow_requests(&mut self) {
        let (rows, agent_id) = (self.rows, self.agent_id);
        let mut requests: Vec<&Row> =
            rows.messages_from(agent_id).filter(|message| !is_false(message, "expectsReply")).collect();
        loop {
            let count = requests.len();
            requests.retain(|request| {
                let turn_id = rows.source_turn(text(request, "id")).unwrap_or("");
                if !self.turns.contains(turn_id) {
                    return true;
                }
                for delivery in rows
                    .deliveries_of_message(text(request, "id"))
                    .filter(|row| text(row, "recipientAgentId") != agent_id)
                {
                    self.follow(delivery);
                }
                false
            });
            if requests.len() == count {
                return;
            }
        }
    }
}

fn routine_run_turns(rows: &Rows, delivery_id: &str) -> Value {
    let start = rows.delivery(delivery_id);
    let Some((start, start_turn)) = start.and_then(|start| Some((start, filled_text(start, "turnId")?))) else {
        return Value::Null;
    };
    let mut run = RoutineRun {
        rows,
        agent_id: text(start, "recipientAgentId"),
        turns: previous_turns(start).chain([start_turn]).collect(),
        read: Vec::new(),
        waiting: false,
    };
    run.follow_requests();
    run.read.sort_by(|left, right| right.1.cmp(left.1));
    let turn_ids: Vec<&str> = run.read.iter().map(|(turn_id, _)| *turn_id).chain([start_turn]).collect();
    json!({ "turnIds": turn_ids, "waiting": run.waiting })
}

fn starting_deliveries<'a>(work: &Work<'a>, args: &'a Args) -> Outcome<impl Iterator<Item = &'a Row>> {
    let lane = args.value(3).get("taskId").map(Value::as_str);
    let is_starting = |delivery: &Value| status(delivery) == "starting" && !is_present(delivery, "turnId");
    Ok(work
        .rows
        .open_deliveries_for(args.text(2)?)
        .filter(move |delivery| is_starting(delivery) && lane.is_none_or(|lane| work.is_in_lane(delivery, lane))))
}

pub fn run(mailbox: &mut Mailbox, name: &str, args: &Args) -> Outcome {
    let rows = &mailbox.rows;
    match name {
        "joinsRunningTurn" => joins_running_turn(rows, args.text(1)?).map(Value::from),
        "getDelivery" => rows.optional_context(rows.delivery(args.text(1)?)),
        "deliveryForProviderMessage" => delivery_for_provider_message(rows, args.text(1)?, args.text(2)?),
        "deliveryForMessage" => rows.optional_context(delivery_for_message(rows, args.text(1)?, args.text(2)?)),
        "steeredIntoOtherWork" => Ok(json!(is_steered_into_other_work(rows, args.text(1)?))),
        "findDeliveryByTurn" => {
            let turn_id = args.text(1)?;
            rows.optional_context(rows.deliveries_in_turn(turn_id).next())
        }
        "turnServesExternalChat" => Ok(json!(serves_external_chat(rows, args.text(1)?, args.text(2)?))),
        "findDeliveriesByTurn" => contexts_of_turn(rows, args, is_started),
        "failedDeliveriesOfTurn" => contexts_of_turn(rows, args, |delivery| status(delivery) == "failed"),
        "completedDeliveriesOfTurn" => contexts_of_turn(rows, args, |delivery| status(delivery) == "completed"),
        "hasAgentMessageFromTurnTo" => has_message_of_kind(rows, args, |_| true),
        "hasAgentReplyOrRequestFromTurnTo" => has_message_of_kind(rows, args, is_reply_or_request),
        "hasReplyFromTurn" => {
            let (request_id, recipient_agent_id) = (args.text(3)?, args.text(4)?);
            Ok(json!(has_reply_from_turn(rows, args.text(1)?, args.text(2)?, request_id, recipient_agent_id)))
        }
        "sentFromTurn" => Ok(sent_from_turn(rows, args.text(1)?, args.text(2)?)),
        "hasRequestFromTurn" => Ok(json!(has_request_from_turn(rows, args.text(1)?, args.text(2)?))),
        "routineRunTurns" => Ok(routine_run_turns(rows, args.text(1)?)),
        _ => Err(Failure::unknown(name)),
    }
}

pub fn run_with_facts(mailbox: &mut Mailbox, name: &str, args: &Args, facts: &Facts) -> Outcome {
    let work = mailbox.work(facts);
    let mut deliveries = starting_deliveries(&work, args)?;
    match name {
        "startingDeliveryForAgent" => work.rows.optional_context(deliveries.next()),
        "startingDeliveriesForAgent" => work.rows.contexts(deliveries),
        _ => Err(Failure::unknown(name)),
    }
}
