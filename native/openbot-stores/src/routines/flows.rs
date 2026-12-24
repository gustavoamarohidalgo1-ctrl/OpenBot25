use super::cells::{Cells, all, change, one};
use super::runs::{RUN_SOURCES, RUN_STATUSES};
use super::{needed, now_text, object, text_of};
use crate::args::{Args, reply};
use crate::catalog::{mutation, placeholders, query};
use crate::clock;
use crate::failure::{Failure, Outcome};
use crate::js_text::js_trim;
use crate::limits;
use crate::orchestration::transaction;
use rusqlite::{Connection, params, params_from_iter};
use serde::Serialize;
use serde_json::{Map, Value, json};
use std::collections::{HashSet, VecDeque};

const REASON: &str = "routineFlow";
const TERMINAL_STATUSES: [&str; 4] = ["succeeded", "failed", "interrupted", "cancelled"];
const STEP_STATUSES: &[&str] = &["running", "succeeded", "failed", "skipped", "cancelled"];

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Link {
    id: String,
    routine_id: String,
    from_agent_id: String,
    to_agent_id: String,
    instruction: String,
    created_at: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Step {
    id: String,
    run_id: String,
    agent_id: String,
    delivery_id: Option<String>,
    input: String,
    output: Option<String>,
    status: &'static str,
    error: Option<String>,
    created_at: String,
    updated_at: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FlowRun {
    id: String,
    routine_id: String,
    agent_id: String,
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<&'static str>,
    routine_name: String,
    scheduled_for: String,
    instruction: String,
    delivery_id: Option<String>,
    status: &'static str,
    error: Option<String>,
    created_at: String,
}

fn failure(key: &str) -> Failure {
    Failure::text(key).because(REASON)
}

fn link_gone() -> Failure {
    failure("error.backend.routineFlowLinkGone")
}

fn link_of(row: &Cells<'_, '_>) -> Outcome<Link> {
    Ok(Link {
        id: row.text("link_id")?,
        routine_id: row.text("routine_id")?,
        from_agent_id: row.text("from_agent_id")?,
        to_agent_id: row.text("to_agent_id")?,
        instruction: row.text("instruction")?,
        created_at: row.text("created_at")?,
    })
}

fn step_of(row: &Cells<'_, '_>) -> Outcome<Step> {
    Ok(Step {
        id: row.text("step_id")?,
        run_id: row.text("run_id")?,
        agent_id: row.text("agent_id")?,
        delivery_id: row.optional_text("delivery_id")?,
        input: row.text("input")?,
        output: row.optional_text("output")?,
        status: row.known_or("status", STEP_STATUSES, "failed")?,
        error: row.optional_text("error")?,
        created_at: row.text("created_at")?,
        updated_at: row.text("updated_at")?,
    })
}

fn run_of(row: &Cells<'_, '_>) -> Outcome<FlowRun> {
    let source = row.optional_text("run_source")?;
    Ok(FlowRun {
        id: row.text("run_id")?,
        routine_id: row.text("routine_id")?,
        agent_id: row.text("agent_id")?,
        kind: row.known_or("run_kind", &["scheduled"], "manual")?,
        source: source.and_then(|source| RUN_SOURCES.iter().copied().find(|known| *known == source)),
        routine_name: row.text("routine_name")?,
        scheduled_for: row.text("scheduled_for")?,
        instruction: row.text("instruction")?,
        delivery_id: row.optional_text("delivery_id")?,
        status: row.known_or("status", RUN_STATUSES, "failed")?,
        error: row.optional_text("error")?,
        created_at: row.text("created_at")?,
    })
}

fn reached<'l>(links: &'l [Link], start: &'l str) -> HashSet<&'l str> {
    let mut seen = HashSet::new();
    let mut queue = VecDeque::from([start]);
    while let Some(agent) = queue.pop_front() {
        if seen.insert(agent) {
            queue.extend(links.iter().filter(|link| link.from_agent_id == agent).map(|link| link.to_agent_id.as_str()));
        }
    }
    seen
}

fn connect_problem(owner: &str, links: &[Link], from: &str, to: &str) -> Option<&'static str> {
    if from == to {
        Some("error.backend.routineFlowSameAgent")
    } else if to == owner {
        Some("error.backend.routineFlowIntoOwner")
    } else if !reached(links, owner).contains(from) {
        Some("error.backend.routineFlowNotOnPath")
    } else if links.iter().any(|link| link.from_agent_id == from && link.to_agent_id == to) {
        Some("error.backend.routineFlowDuplicate")
    } else if reached(links, to).contains(from) {
        Some("error.backend.routineFlowCycle")
    } else {
        None
    }
}

fn links_for(db: &Connection, routine_ids: &[&str]) -> Outcome<Vec<Link>> {
    if routine_ids.is_empty() {
        return Ok(Vec::new());
    }
    let sql = query("routineFlowStore.linksForRoutines", &[&placeholders(routine_ids.len())]);
    all(db, &sql, params_from_iter(routine_ids), link_of)
}

fn link(db: &Connection, link_id: &str) -> Outcome<Option<Link>> {
    one(db, &query("routineFlowStore.link", &[]), [link_id], link_of)
}

fn update_instruction(db: &Connection, link_id: &str, instruction: &str) -> Outcome<Link> {
    change(db, &mutation("routineFlowStore.updateRoutineFlowLinks", &[]), [js_trim(instruction), link_id])?;
    link(db, link_id)?.ok_or_else(link_gone)
}

fn create_link(db: &Connection, owner: &str, input: &Map<String, Value>, now: String) -> Outcome<Link> {
    let routine_id = needed(input, "routineId")?;
    let (from, to) = (needed(input, "fromAgentId")?, needed(input, "toAgentId")?);
    transaction(db, |db| {
        let links = links_for(db, &[routine_id])?;
        if links.len() >= limits::ROUTINE_FLOW_LINKS {
            let params = json!({ "limit": limits::ROUTINE_FLOW_LINKS });
            return Err(Failure::text_with("error.backend.routineFlowLinkLimit", params).because(REASON));
        }
        if let Some(problem) = connect_problem(owner, &links, from, to) {
            return Err(failure(problem));
        }
        let link = Link {
            id: clock::uuid(),
            routine_id: routine_id.to_string(),
            from_agent_id: from.to_string(),
            to_agent_id: to.to_string(),
            instruction: js_trim(text_of(input, "instruction").unwrap_or("")).to_string(),
            created_at: now,
        };
        change(
            db,
            &mutation("routineFlowStore.insertRoutineFlowLinks", &[]),
            [&link.id, &link.routine_id, &link.from_agent_id, &link.to_agent_id, &link.instruction, &link.created_at],
        )?;
        Ok(link)
    })
}

fn delete_link(db: &Connection, link_id: &str) -> Outcome<Vec<Link>> {
    transaction(db, |db| {
        let link = link(db, link_id)?.ok_or_else(link_gone)?;
        let mut remaining = links_for(db, &[&link.routine_id])?;
        remaining.retain(|candidate| candidate.id != link.id);
        let mut removed = Vec::new();
        if let Some(owner) = routine_owner(db, &link.routine_id)? {
            let kept: HashSet<String> = reached(&remaining, &owner).into_iter().map(str::to_string).collect();
            removed = remaining.into_iter().filter(|link| !kept.contains(&link.from_agent_id)).collect();
        }
        removed.insert(0, link);
        let sql = mutation("routineFlowStore.deleteRoutineFlowLinks", &[]);
        for gone in &removed {
            change(db, &sql, [&gone.id])?;
        }
        Ok(removed)
    })
}

fn routine_owner(db: &Connection, routine_id: &str) -> Outcome<Option<String>> {
    one(db, &query("routineFlowStore.routineOwner", &[]), [routine_id], |row| row.text("agent_id"))
}

fn positions(db: &Connection, canvas: &str) -> Outcome<Vec<Value>> {
    all(db, &query("routineFlowStore.positions", &[]), [canvas], |row| {
        Ok(json!({ "nodeKey": row.text("node_key")?, "x": row.number_value("x")?, "y": row.number_value("y")? }))
    })
}

fn add_step(db: &Connection, input: &Map<String, Value>, now: &str) -> Outcome<Option<Step>> {
    let step_id = clock::uuid();
    let run_id = needed(input, "runId")?;
    let changes = change(
        db,
        &mutation("routineFlowStore.insertRoutineFlowSteps", &[]),
        params![
            step_id,
            run_id,
            needed(input, "agentId")?,
            needed(input, "input")?,
            text_of(input, "output"),
            needed(input, "status")?,
            text_of(input, "error"),
            now,
            now
        ],
    )?;
    if changes == 0 {
        return Ok(None);
    }
    Ok(steps(db, run_id)?.into_iter().find(|step| step.id == step_id))
}

fn steps(db: &Connection, run_id: &str) -> Outcome<Vec<Step>> {
    all(db, &query("routineFlowStore.steps", &[]), [run_id], step_of)
}

fn settle_step(db: &Connection, args: &Args) -> Outcome<bool> {
    let now = now_text(args, 5)?;
    let values = params![args.text(2)?, args.optional_text(3)?, args.optional_text(4)?, now, args.text(1)?];
    Ok(change(db, &mutation("routineFlowStore.updateRoutineFlowStepsForSettleStep", &[]), values)? > 0)
}

fn ended_runs(db: &Connection, since: &str) -> Outcome<Vec<FlowRun>> {
    let sql = query("routineFlowStore.endedRunsWithoutOwnerStep", &[&placeholders(TERMINAL_STATUSES.len())]);
    all(db, &sql, params_from_iter(TERMINAL_STATUSES.into_iter().chain([since])), run_of)
}

pub fn run(db: &Connection, name: &str, args: &Args) -> Outcome {
    match name {
        "linksForRoutines" => reply(links_for(db, &args.texts(1)?)?),
        "link" => reply(link(db, args.text(1)?)?),
        "updateLinkInstruction" => reply(update_instruction(db, args.text(1)?, args.text(2)?)?),
        "routineOwner" => reply(routine_owner(db, args.text(1)?)?),
        "routineIdsTouching" => {
            let agent_id = args.text(1)?;
            let sql = query("routineFlowStore.routineIdsTouching", &[]);
            reply(all(db, &sql, [agent_id, agent_id], |row| row.text("routine_id"))?)
        }
        "createLink" => reply(create_link(db, args.text(1)?, object(args.value(2))?, now_text(args, 3)?)?),
        "deleteLink" => reply(delete_link(db, args.text(1)?)?),
        "positions" => reply(positions(db, args.text(1)?)?),
        "savePosition" => {
            let values = params![args.text(1)?, args.text(2)?, args.number(3)?, args.number(4)?, now_text(args, 5)?];
            change(db, &mutation("routineFlowStore.upsertRoutineFlowPositions", &[]), values)?;
            Ok(Value::Null)
        }
        "removePosition" => {
            let values = [args.text(1)?, args.text(2)?];
            change(db, &mutation("routineFlowStore.deleteRoutineFlowPositions", &[]), values)?;
            Ok(Value::Null)
        }
        _ => run_steps(db, name, args),
    }
}

fn run_steps(db: &Connection, name: &str, args: &Args) -> Outcome {
    match name {
        "steps" => reply(steps(db, args.text(1)?)?),
        "stepForDelivery" => reply(one(db, &query("routineFlowStore.stepForDelivery", &[]), [args.text(1)?], step_of)?),
        "runningSteps" => reply(all(db, &query("routineFlowStore.runningSteps", &[]), [], step_of)?),
        "addStep" => reply(add_step(db, object(args.value(1))?, &now_text(args, 2)?)?),
        "attachDelivery" => {
            let values = params![args.text(2)?, now_text(args, 3)?, args.text(1)?];
            change(db, &mutation("routineFlowStore.updateRoutineFlowSteps", &[]), values)?;
            Ok(Value::Null)
        }
        "settleStep" => reply(settle_step(db, args)?),
        "runIdsWithPendingHandoff" => {
            let sql = query("routineFlowStore.runIdsWithPendingHandoff", &[]);
            reply(all(db, &sql, [args.text(1)?], |row| row.text("run_id"))?)
        }
        "endedRunsWithoutOwnerStep" => reply(ended_runs(db, args.text(1)?)?),
        "run" => reply(one(db, &query("routineFlowStore.run", &[]), [args.text(1)?], run_of)?),
        _ => Err(Failure::unknown(name)),
    }
}
