use super::Mailbox;
use super::edits::{EditEnd, end_edit};
use super::facts::Facts;
use super::persist::Write;
use super::records::{
    RESTARTED_RESULT, RESTARTED_TURN, filled_text, has_turn, is_answer, is_queued, is_started, is_truthy,
    optional_text, remove_field, sender_kind, set_field, status, text, texts, waits_plan,
};
use super::rows::Rows;
use super::work::Work;
use crate::args::{Args, reply};
use crate::clock::now_iso;
use crate::conversation::writer::messages::unavailable;
use crate::failure::{Failure, Outcome};
use indexmap::IndexSet;
use rusqlite::Connection;
use serde_json::{Value, json};
use std::collections::HashMap;

type Fields = Vec<(&'static str, Option<Value>)>;

#[derive(Clone, Copy)]
enum Action<'a> {
    Start,
    Run { turn_id: &'a str },
    Finish { status: &'a str, error: Option<&'a str> },
    Steer { turn_id: &'a str },
    RestoreSteer { turn_id: &'a str },
    MoveSteer { agent_id: &'a str },
    Fallback { value: &'a str },
    Restore,
    Retry,
    Refused { continuation: Option<&'a Value>, finished: bool },
    Restart { routine_retry: bool },
    Plan { turn_id: &'a str },
}

impl Action<'_> {
    fn accepts_missing_row(&self) -> bool {
        matches!(self, Action::RestoreSteer { .. } | Action::MoveSteer { .. } | Action::Restart { .. })
    }
}

fn queued_again() -> Fields {
    vec![
        ("status", Some(json!("queued"))),
        ("turnId", Some(Value::Null)),
        ("error", Some(Value::Null)),
        ("steeredAt", None),
    ]
}

fn with_turn<'a>(turns: impl Iterator<Item = &'a str>, added: &'a str) -> Value {
    json!(turns.chain([added]).collect::<IndexSet<_>>())
}

fn plan_turns(delivery: &Value) -> Option<impl Iterator<Item = &str>> {
    delivery.get("planContinuation").filter(|plan| !plan.is_null()).map(|plan| texts(plan, "turnIds"))
}

fn running(delivery: &Value, turn_id: &str) -> Fields {
    let mut fields =
        vec![("status", Some(json!("running"))), ("turnId", Some(json!(turn_id))), ("error", Some(Value::Null))];
    if let Some(turns) = plan_turns(delivery) {
        fields.push(("planContinuation", Some(json!({ "turnIds": with_turn(turns, turn_id) }))));
    }
    if let Some(resume) = delivery.get("resumeAfterUsageLimit").filter(|resume| resume["previousTurnIds"].is_array()) {
        let mut resume = resume.clone();
        let turns = with_turn(texts(&delivery["resumeAfterUsageLimit"], "previousTurnIds"), turn_id);
        set_field(&mut resume, "previousTurnIds", turns);
        fields.push(("resumeAfterUsageLimit", Some(resume)));
    }
    fields
}

fn finished(rows: &Rows, delivery: &Value, status: &str, error: Option<&str>) -> Outcome<Fields> {
    if !matches!(status, "completed" | "interrupted" | "failed") {
        return Err(unavailable());
    }
    let is_answered = status != "completed" && Work::new(rows, &Facts::default()).has_answered_request(delivery);
    let (status, error) = if is_answered { ("completed", None) } else { (status, error) };
    Ok(vec![("status", Some(json!(status))), ("error", Some(json!(error)))])
}

fn steering(turn_id: &str) -> Fields {
    vec![
        ("steerFallback", None),
        ("status", Some(json!("starting"))),
        ("turnId", Some(json!(turn_id))),
        ("steeredAt", Some(json!(now_iso()))),
        ("error", Some(Value::Null)),
    ]
}

fn refused(continuation: Option<&Value>) -> Fields {
    let mut fields = queued_again();
    if let Some(continuation) = continuation {
        fields.push(("resumeAfterUsageLimit", Some(continuation.clone())));
    }
    fields
}

fn waiting_for_plan(delivery: &Value, turn_id: &str) -> Fields {
    let turns = with_turn(plan_turns(delivery).into_iter().flatten(), turn_id);
    let mut fields = queued_again();
    fields.push(("planContinuation", Some(json!({ "turnIds": turns, "queued": true }))));
    fields
}

fn restarted_result_key(delivery: &Value) -> String {
    format!("{RESTARTED_RESULT}{}", text(delivery, "id"))
}

fn may_restart(rows: &Rows, delivery: &Value, routine_retry: bool) -> bool {
    rows.key(&restarted_result_key(delivery)).is_none()
        && rows.message_of(delivery).is_some_and(|message| {
            if routine_retry {
                sender_kind(message) == "routine"
            } else {
                is_answer(message) && !is_truthy(message, "channelId")
            }
        })
}

fn is_steered_elsewhere(delivery: &Value) -> bool {
    delivery.get("steeredAt").is_some()
        && !matches!(status(delivery), "queued" | "cancelled")
        && optional_text(delivery, "turnId").is_some_and(|turn_id| turn_id != text(delivery, "id"))
}

fn may_leave_steer(delivery: &Value, turn_id: &str) -> bool {
    let was_steered = delivery.get("steeredAt").is_some() && status(delivery) == "completed";
    (is_started(delivery) || was_steered) && has_turn(delivery, turn_id)
}

fn new_fields(rows: &Rows, delivery: &Value, action: Action) -> Outcome<Option<Fields>> {
    let is_queued = is_queued(delivery);
    let works = is_started(delivery);
    let fields = match action {
        Action::Start if is_queued => {
            vec![("status", Some(json!("starting"))), ("error", Some(Value::Null))]
        }
        Action::Run { turn_id } if works => running(delivery, turn_id),
        Action::Finish { status, error } if works => finished(rows, delivery, status, error)?,
        Action::Steer { turn_id } if is_queued => steering(turn_id),
        Action::RestoreSteer { turn_id } if may_leave_steer(delivery, turn_id) => queued_again(),
        Action::MoveSteer { agent_id }
            if text(delivery, "recipientAgentId") == agent_id && is_steered_elsewhere(delivery) =>
        {
            vec![("turnId", Some(json!(text(delivery, "id"))))]
        }
        Action::Fallback { value } if is_queued => vec![("steerFallback", Some(json!(value)))],
        Action::Restore if status(delivery) == "starting" => queued_again(),
        Action::Retry if status(delivery) == "failed" => queued_again(),
        Action::Refused { continuation, finished: true } if status(delivery) == "completed" => refused(continuation),
        Action::Refused { continuation, finished: false } if works => refused(continuation),
        Action::Restart { routine_retry } if works && may_restart(rows, delivery, routine_retry) => queued_again(),
        Action::Plan { turn_id } if works => waiting_for_plan(delivery, turn_id),
        _ => return Ok(None),
    };
    Ok(Some(fields))
}

fn new_keys(delivery: &Value, action: Action) -> Vec<String> {
    let Action::Restart { .. } = action else {
        return Vec::new();
    };
    let turn_id = filled_text(delivery, "turnId").filter(|_| status(delivery) == "running");
    let turn_key = turn_id.map(|turn_id| format!("{RESTARTED_TURN}{}:{turn_id}", text(delivery, "id")));
    [Some(restarted_result_key(delivery)), turn_key].into_iter().flatten().collect()
}

fn with_fields(delivery: &Value, fields: Fields) -> Value {
    let mut changed = delivery.clone();
    for (key, value) in fields {
        match value {
            Some(value) => set_field(&mut changed, key, value),
            None => {
                remove_field(&mut changed, key);
            }
        }
    }
    changed
}

fn without_fallback(mailbox: &mut Mailbox, mut delivery: Value) -> Value {
    if remove_field(&mut delivery, "steerFallback").is_some() {
        mailbox.rows.put_delivery(delivery.clone());
    }
    delivery
}

fn change(mailbox: &mut Mailbox, db: &Connection, delivery_id: &str, action: Action) -> Outcome<bool> {
    if action.accepts_missing_row() && mailbox.rows.delivery(delivery_id).is_none() {
        return Ok(false);
    }
    let mut delivery = (**mailbox.rows.required_delivery(delivery_id)?).clone();
    let Some(fields) = new_fields(&mailbox.rows, &delivery, action)? else {
        return Ok(false);
    };
    if matches!(action, Action::Start) {
        delivery = without_fallback(mailbox, delivery);
    }
    let keys = new_keys(&delivery, action);
    for key in &keys {
        mailbox.remember_key(key, text(&delivery, "messageId"));
    }
    let before = mailbox.change_delivery(with_fields(&delivery, fields));
    let written = mailbox.persist(db, Write::new("delivery.updated"));
    if written.is_err() {
        mailbox.undo_deliveries_and_changes([before]);
        for key in &keys {
            mailbox.forget_key(key);
        }
    }
    written.map(|()| true)
}

fn require_no_edit(mailbox: &Mailbox, delivery_id: &str) -> Outcome<()> {
    mailbox.require_no_update(delivery_id)?;
    if mailbox.rows.delivery(delivery_id).is_some_and(|delivery| is_truthy(delivery, "editId")) {
        return Err(Failure::text("error.backend.messageBeingEdited"));
    }
    Ok(())
}

fn end_old_edit(mailbox: &mut Mailbox, db: &Connection, delivery_id: &str, held_after: f64) -> Outcome<()> {
    let edited = mailbox.rows.delivery(delivery_id).filter(|delivery| {
        is_queued(delivery) && is_truthy(delivery, "editId") && !mailbox.is_held_by_edit(delivery, held_after)
    });
    match edited.cloned() {
        Some(delivery) => end_edit(mailbox, db, &delivery, EditEnd::KeepsQueued),
        None => Ok(()),
    }
}

fn mark_starting(mailbox: &mut Mailbox, db: &Connection, delivery_id: &str, held_after: f64) -> Outcome<bool> {
    end_old_edit(mailbox, db, delivery_id, held_after)?;
    require_no_edit(mailbox, delivery_id)?;
    change(mailbox, db, delivery_id, Action::Start)
}

fn mark_steering(mailbox: &mut Mailbox, db: &Connection, delivery_id: &str, turn_id: &str) -> Outcome<bool> {
    require_no_edit(mailbox, delivery_id)?;
    change(mailbox, db, delivery_id, Action::Steer { turn_id })
}

fn needs_recap_mark(delivery: &Value, sent_work_steps: &HashMap<String, String>) -> bool {
    delivery.get("resumeAfterUsageLimit").is_some_and(|resume| {
        let sent = sent_work_steps.get(text(resume, "turnId")).map(String::as_str);
        resume.is_object() && !is_truthy(resume, "recapSent") && sent == optional_text(resume, "workSteps")
    })
}

fn with_recap_mark(delivery: &Value) -> Value {
    let mut delivery = delivery.clone();
    if let Some(resume) = delivery.get_mut("resumeAfterUsageLimit") {
        set_field(resume, "recapSent", json!(true));
    }
    delivery
}

fn mark_recaps_sent(mailbox: &mut Mailbox, db: &Connection, args: &Args, facts: &Facts) -> Outcome {
    let (agent_id, lane) = (args.text(2)?, args.optional_text(4)?);
    let sent_work_steps = args.parse::<Vec<(String, String)>>(3)?.into_iter().collect();
    let work = mailbox.work(facts);
    let marked: Vec<Value> = mailbox
        .rows
        .queued_for(agent_id)
        .into_iter()
        .filter(|delivery| needs_recap_mark(delivery, &sent_work_steps) && work.is_in_lane(delivery, lane))
        .map(|delivery| with_recap_mark(delivery))
        .collect();
    if marked.is_empty() || !facts.are_complete() {
        return Ok(Value::Null);
    }
    for delivery in marked {
        mailbox.change_delivery(delivery);
    }
    mailbox.persist(db, Write::new("delivery.updated"))?;
    Ok(Value::Null)
}

fn with_settled_plan(delivery: &Value) -> Value {
    let turns: Vec<&str> = plan_turns(delivery).into_iter().flatten().collect();
    let fields = vec![
        ("status", Some(json!("completed"))),
        ("turnId", Some(json!(turns.last()))),
        ("error", Some(Value::Null)),
        ("planContinuation", Some(json!({ "turnIds": turns }))),
    ];
    with_fields(delivery, fields)
}

fn settle_plans(mailbox: &mut Mailbox, db: &Connection, args: &Args, facts: &Facts) -> Outcome {
    let agent_id = args.text(2)?;
    let lane = args.value(3).get("taskId").map(Value::as_str);
    let work = mailbox.work(facts);
    let settled: Vec<Value> = mailbox
        .rows
        .open_deliveries_for(agent_id)
        .filter(|delivery| waits_plan(delivery) && lane.is_none_or(|lane| work.is_in_lane(delivery, lane)))
        .map(|delivery| with_settled_plan(delivery))
        .collect();
    if !facts.are_complete() {
        return Ok(Value::Null);
    }
    let answer = reply(settled.iter().map(|delivery| text(delivery, "id")).collect::<Vec<_>>())?;
    if settled.is_empty() {
        return Ok(answer);
    }
    let before: Vec<_> = settled.into_iter().map(|delivery| mailbox.change_delivery(delivery)).collect();
    let written = mailbox.persist(db, Write::new("delivery.updated"));
    if written.is_err() {
        mailbox.undo_deliveries_and_changes(before);
    }
    written.map(|()| answer)
}

pub fn write(mailbox: &mut Mailbox, db: &Connection, name: &str, args: &Args) -> Outcome {
    let action = match name {
        "markStarting" => {
            return mark_starting(mailbox, db, args.text(1)?, args.number(2)?).map(|_| Value::Null);
        }
        "markSteering" => return mark_steering(mailbox, db, args.text(1)?, args.text(2)?).map(|_| Value::Null),
        "moveSteerToTurn" => {
            return change(mailbox, db, args.text(2)?, Action::MoveSteer { agent_id: args.text(1)? }).map(Value::Bool);
        }
        "requeueAfterRestart" => {
            return change(mailbox, db, args.text(1)?, Action::Restart { routine_retry: args.flag(2)? })
                .map(Value::Bool);
        }
        "markRunning" => Action::Run { turn_id: args.text(2)? },
        "markTerminal" => Action::Finish { status: args.text(2)?, error: args.optional_text(3)? },
        "restoreUnsteered" => Action::RestoreSteer { turn_id: args.text(2)? },
        "markSteerFallback" => Action::Fallback { value: args.text(2)? },
        "restoreQueued" => Action::Restore,
        "requeueFailed" => Action::Retry,
        "requeueRefused" => {
            let continuation = Some(args.value(2)).filter(|continuation| continuation.is_object());
            Action::Refused { continuation, finished: args.flag(3)? }
        }
        "requeueForPlan" => Action::Plan { turn_id: args.text(2)? },
        _ => return Err(Failure::unknown(name)),
    };
    change(mailbox, db, args.text(1)?, action).map(|_| Value::Null)
}

pub fn write_with_facts(mailbox: &mut Mailbox, db: &Connection, name: &str, args: &Args, facts: &Facts) -> Outcome {
    match name {
        "markContinuationRecapsSent" => mark_recaps_sent(mailbox, db, args, facts),
        "settlePlanContinuations" => settle_plans(mailbox, db, args, facts),
        _ => Err(Failure::unknown(name)),
    }
}
