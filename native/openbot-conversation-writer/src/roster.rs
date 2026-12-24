use super::messages::{json_text, optional_text, raw_json, required, unavailable};
use super::projection::{ensure_agent_thread, write_agent_thread};
use crate::catalog::{mutation, query};
use crate::failure::Outcome;
use crate::js_json::{JsonText, columns};
use crate::orchestration::{Event, delete_receipts_of, dispatch};
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

const SUPERSEDED_ROSTER_EVENTS: &str = "aggregate_type = 'agents' AND aggregate_id = 'agents' AND sequence < ?
      AND event_type <> 'agent.model-changed'";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplaceAgentsInput {
    command_id: String,
    agents: Vec<Value>,
    event_type: String,
    model_change: Option<Value>,
}

pub fn replace_agents(db: &Connection, input: &ReplaceAgentsInput) -> Outcome<()> {
    let agents = &input.agents;
    let mut payload = json!({ "agents": agents });
    if let Some(change) = &input.model_change {
        payload["modelChange"] = change.clone();
    }
    let event = Event {
        aggregate_type: "agents",
        aggregate_id: "agents",
        event_type: input.event_type.clone(),
        occurred_at: None,
        payload: raw_json(&payload)?,
    };
    dispatch(db, &input.command_id, &[event], |db, sequences| {
        let sequence = sequences.first().copied().unwrap_or(0);
        let ids: HashSet<&str> = agents.iter().map(|agent| required(agent, "id")).collect::<Outcome<_>>()?;
        if ids.len() == agents.len() {
            write_changed_agents(db, agents, &ids, sequence)?;
        } else {
            db.execute_batch(&mutation("agentRoster.deleteAgents", &[]))?;
            for (order, agent) in (0..).zip(agents) {
                insert_agent(db, agent, order, &json_text(agent)?, sequence)?;
                ensure_agent_thread(db, agent, sequence)?;
            }
        }
        prune_roster_events(db, sequence)?;
        Ok(Value::Null)
    })?;
    Ok(())
}

fn insert_agent(db: &Connection, agent: &Value, order: i64, json: &JsonText, sequence: i64) -> Outcome<()> {
    db.prepare_cached(&mutation("agentRoster.insertAgents", &[]))?.execute(columns![
        required(agent, "id")?,
        thread_of(agent)?,
        required(agent, "model")?,
        optional_text(agent, "updatedAt")?,
        order,
        json,
        sequence,
    ])?;
    Ok(())
}

fn thread_of(agent: &Value) -> Outcome<Option<&str>> {
    agent.get("threadId").ok_or_else(unavailable)?;
    optional_text(agent, "threadId")
}

fn write_changed_agents(db: &Connection, agents: &[Value], ids: &HashSet<&str>, sequence: i64) -> Outcome<()> {
    let stored: Vec<(String, i64, String)> = db
        .prepare_cached(&query("agentRoster.writeChangedAgents", &[]))?
        .query_map((), |row| Ok((row.get("agent_id")?, row.get("sort_order")?, row.get("agent_json")?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (id, ..) in stored.iter().filter(|(id, ..)| !ids.contains(id.as_str())) {
        db.prepare_cached(&mutation("agentRoster.deleteAgentsForHardDeleteAgent", &[]))?.execute([id])?;
    }
    let stored: HashMap<&str, (i64, &str)> =
        stored.iter().map(|(id, order, json)| (id.as_str(), (*order, json.as_str()))).collect();
    for (order, agent) in (0..).zip(agents) {
        let id = required(agent, "id")?;
        let json = json_text(agent)?;
        match stored.get(id) {
            Some(row) if *row == (order, json.as_str()) => {
                write_agent_thread(db, agent, sequence, "agentRoster.upsertThreadsForClaimThreadProjection")?;
                continue;
            }
            Some(_) => {
                db.prepare_cached(&mutation("agentRoster.updateAgents", &[]))?.execute(columns![
                    thread_of(agent)?,
                    required(agent, "model")?,
                    optional_text(agent, "updatedAt")?,
                    order,
                    json,
                    sequence,
                    id,
                ])?;
            }
            None => insert_agent(db, agent, order, &json, sequence)?,
        }
        ensure_agent_thread(db, agent, sequence)?;
    }
    Ok(())
}

fn prune_roster_events(db: &Connection, sequence: i64) -> Outcome<()> {
    let sql = format!("SELECT command_id FROM orchestration_events WHERE {SUPERSEDED_ROSTER_EVENTS}");
    let commands: Vec<String> = db
        .prepare_cached(&sql)?
        .query_map([sequence], |row| row.get("command_id"))?
        .collect::<rusqlite::Result<_>>()?;
    if commands.is_empty() {
        return Ok(());
    }
    let sql = mutation("agentRoster.deleteOrchestrationEventsForPruneRosterEvents", &[SUPERSEDED_ROSTER_EVENTS]);
    db.prepare_cached(&sql)?.execute([sequence])?;
    delete_receipts_of(db, &commands)
}
