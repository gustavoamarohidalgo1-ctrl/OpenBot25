use super::cells::{Cells, all, change, has_row, one};
use super::schedules::instant;
use super::{needed, now_text, object, unavailable};
use crate::args::{Args, reply};
use crate::catalog::{mutation, query};
use crate::clock;
use crate::failure::{Failure, Outcome};
use crate::orchestration::transaction;
use rusqlite::{Connection, params};
use serde::Serialize;
use serde_json::{Map, Value};

const EXPIRY_MS: i64 = 24 * 60 * 60 * 1000;
const DELIVERY_LIST: i64 = 50;
const PLATFORMS: &[&str] = &["slack", "discord", "telegram", "whatsapp", "whatsapp-agent"];
const STATUSES: &[&str] = &["pending", "sending", "sent", "failed", "uncertain"];
const REASONS: &[&str] = &["expired", "connection-gone", "refused", "send-failed", "restart", "stopped"];

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Destination {
    connection_id: String,
    platform: &'static str,
    connection_name: String,
    place_id: String,
    place_name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Delivery {
    run_id: String,
    status: &'static str,
    reason: Option<&'static str>,
    attempts: Value,
    destination: Destination,
    updated_at: String,
    sent_at: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PendingRun {
    run_id: String,
    routine_id: String,
    agent_id: String,
    routine_name: String,
    delivery_id: Option<String>,
    ended_at: String,
    destination: Destination,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Outgoing {
    run_id: String,
    agent_id: String,
    destination: Destination,
    text: String,
    attempts: Value,
    expires_at: String,
}

fn destination_of(row: &Cells<'_, '_>) -> Outcome<Destination> {
    Ok(Destination {
        connection_id: row.text("connection_id")?,
        platform: row.known_or("platform", PLATFORMS, "slack")?,
        connection_name: row.text("connection_name")?,
        place_id: row.text("place_id")?,
        place_name: row.text("place_name")?,
    })
}

fn delivery_of(row: &Cells<'_, '_>) -> Outcome<Delivery> {
    let reason = row.optional_text("reason")?;
    Ok(Delivery {
        run_id: row.text("run_id")?,
        status: row.known_or("status", STATUSES, "failed")?,
        reason: reason.and_then(|reason| REASONS.iter().copied().find(|known| *known == reason)),
        attempts: row.number_value("attempts")?,
        destination: destination_of(row)?,
        updated_at: row.text("updated_at")?,
        sent_at: row.optional_text("sent_at")?,
    })
}

fn pending_run_of(row: &Cells<'_, '_>) -> Outcome<PendingRun> {
    Ok(PendingRun {
        run_id: row.text("run_id")?,
        routine_id: row.text("routine_id")?,
        agent_id: row.text("agent_id")?,
        routine_name: row.text("routine_name")?,
        delivery_id: row.optional_text("delivery_id")?,
        ended_at: row.text("run_updated_at")?,
        destination: destination_of(row)?,
    })
}

fn outgoing_of(row: &Cells<'_, '_>) -> Outcome<Outgoing> {
    Ok(Outgoing {
        run_id: row.text("run_id")?,
        agent_id: row.text("agent_id")?,
        destination: destination_of(row)?,
        text: row.text("text")?,
        attempts: row.number_value("attempts")?,
        expires_at: row.text("expires_at")?,
    })
}

fn expiry(db: &Connection, now: &str) -> Outcome<String> {
    Ok(clock::iso_from_millis(instant(db, now)? + EXPIRY_MS))
}

fn destination(db: &Connection, routine_id: &str) -> Outcome<Option<Destination>> {
    one(db, &query("routineResultStore.destination", &[]), [routine_id], destination_of)
}

fn set_destination(db: &Connection, routine_id: &str, chosen: &Value, now: &str) -> Outcome<Option<Destination>> {
    if chosen.is_null() {
        return transaction(db, |db| {
            change(db, &mutation("routineResultStore.deleteRoutineResultDestinations", &[]), [routine_id])?;
            change(db, &mutation("routineResultStore.updateRoutineResultDeliveries", &[]), [now, routine_id])?;
            Ok(None)
        });
    }
    let chosen = object(chosen)?;
    change(
        db,
        &mutation("routineResultStore.upsertRoutineResultDestinations", &[]),
        params![
            routine_id,
            needed(chosen, "connectionId")?,
            needed(chosen, "platform")?,
            needed(chosen, "connectionName")?,
            needed(chosen, "placeId")?,
            needed(chosen, "placeName")?,
            now
        ],
    )?;
    destination(db, routine_id)
}

fn runs_without_delivery(db: &Connection, since: &str) -> Outcome<Vec<PendingRun>> {
    if !has_row(db, &query("routineResultStore.runsWithoutDelivery", &[]), [])? {
        return Ok(Vec::new());
    }
    let sql = query("routineResultStore.runsWithoutDeliveryProjectionRoutineRuns", &[]);
    all(db, &sql, [since], pending_run_of)
}

fn create_delivery(db: &Connection, run: &Map<String, Value>, text: Option<&str>, now: &str) -> Outcome<()> {
    let destination = object(run.get("destination").ok_or_else(unavailable)?)?;
    let expires_at = match text {
        Some(_) => Some(expiry(db, now)?),
        None => None,
    };
    change(
        db,
        &mutation("routineResultStore.insertRoutineResultDeliveries", &[]),
        params![
            needed(run, "runId")?,
            needed(run, "routineId")?,
            needed(run, "agentId")?,
            needed(destination, "connectionId")?,
            needed(destination, "platform")?,
            needed(destination, "connectionName")?,
            needed(destination, "placeId")?,
            needed(destination, "placeName")?,
            text,
            if text.is_some() { "pending" } else { "quiet" },
            text.map(|_| now),
            expires_at,
            now,
            now
        ],
    )?;
    Ok(())
}

fn owner(db: &Connection, name: &str, id: &str) -> Outcome<Option<String>> {
    one(db, &query(name, &[]), [id], |row| row.text("agent_id"))
}

fn interrupt_sending(db: &Connection, now: &str) -> Outcome<Vec<String>> {
    let agents = all(db, &query("routineResultStore.interruptSending", &[]), [], |row| row.text("agent_id"))?;
    change(db, &mutation("routineResultStore.updateRoutineResultDeliveriesForInterruptSending", &[]), [now])?;
    Ok(agents)
}

fn change_delivery(db: &Connection, name: &str, args: &Args) -> Outcome {
    let run_id = args.text(1)?;
    match name {
        "claim" => {
            let sql = mutation("routineResultStore.updateRoutineResultDeliveriesForClaim", &[]);
            reply(change(db, &sql, [&now_text(args, 2)?, run_id])? > 0)
        }
        "markSent" => {
            let now = now_text(args, 2)?;
            let sql = mutation("routineResultStore.updateRoutineResultDeliveriesForMarkSent", &[]);
            change(db, &sql, [&now, &now, run_id])?;
            Ok(Value::Null)
        }
        "retryAt" => {
            let sql = mutation("routineResultStore.updateRoutineResultDeliveriesForRetryAt", &[]);
            change(db, &sql, [args.text(2)?, &now_text(args, 3)?, run_id])?;
            Ok(Value::Null)
        }
        "end" => {
            let sql = mutation("routineResultStore.updateRoutineResultDeliveriesForEnd", &[]);
            change(db, &sql, params![args.text(2)?, args.optional_text(3)?, now_text(args, 4)?, run_id])?;
            Ok(Value::Null)
        }
        "resend" => {
            let now = now_text(args, 2)?;
            let sql = mutation("routineResultStore.updateRoutineResultDeliveriesForResend", &[]);
            reply(change(db, &sql, [&now, &expiry(db, &now)?, &now, run_id])? > 0)
        }
        _ => Err(Failure::unknown(name)),
    }
}

pub fn run(db: &Connection, name: &str, args: &Args) -> Outcome {
    match name {
        "routineOwner" => reply(owner(db, "routineResultStore.routineOwner", args.text(1)?)?),
        "deliveryOwner" => reply(owner(db, "routineResultStore.deliveryOwner", args.text(1)?)?),
        "destination" => reply(destination(db, args.text(1)?)?),
        "setDestination" => reply(set_destination(db, args.text(1)?, args.value(2), &now_text(args, 3)?)?),
        "runsWithoutDelivery" => reply(runs_without_delivery(db, args.text(1)?)?),
        "createDelivery" => {
            let now = now_text(args, 3)?;
            reply(create_delivery(db, object(args.value(1))?, args.optional_text(2)?, &now)?)
        }
        "due" => reply(all(db, &query("routineResultStore.due", &[]), [args.text(1)?], outgoing_of)?),
        "nextAttemptAt" => {
            let sql = query("routineResultStore.nextAttemptAt", &[]);
            reply(one(db, &sql, [], |row| row.optional_text("next"))?.flatten())
        }
        "interruptSending" => reply(interrupt_sending(db, &now_text(args, 1)?)?),
        "deliveries" => {
            let sql = query("routineResultStore.deliveries", &[]);
            reply(all(db, &sql, params![args.text(1)?, DELIVERY_LIST], delivery_of)?)
        }
        _ => change_delivery(db, name, args),
    }
}
