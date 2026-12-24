use crate::args::{Args, reply};
use crate::catalog::{mutation, placeholders, query};
use crate::clock::now_iso;
use crate::failure::{Failure, Outcome};
use crate::js_json::parse;
use crate::orchestration::{Event, delete_aggregate_history, delete_receipts_of, dispatch, supersede_aggregate_events};
use rusqlite::{Connection, OptionalExtension, params_from_iter};
use serde_json::{Value, json};

const ROUTINES_PER_DELETE: usize = 500;
const WEBHOOKS: &str = "projection_routine_webhooks";
const AGGREGATE_TYPES: &str = "WITH RECURSIVE types(t) AS (
    SELECT MIN(aggregate_type) FROM orchestration_events
    UNION ALL
    SELECT (SELECT MIN(aggregate_type) FROM orchestration_events WHERE aggregate_type > t) FROM types WHERE t IS NOT NULL
  )
  SELECT t FROM types WHERE t IS NOT NULL";
const USAGE_TABLES: [&str; 4] =
    ["agent_usage_records", "agent_usage_checkpoints", "agent_usage_activity", "agent_usage_skill_loads"];

fn list_agents(db: &Connection) -> Outcome<Vec<Value>> {
    texts(db, &query("agentRoster.listAgents", &[]), &[])?.iter().map(|json| Ok(parse(json)?)).collect()
}

fn unclaimed_threads(db: &Connection) -> Outcome<Vec<Value>> {
    let rows = db
        .prepare_cached(&query("agentRoster.unclaimedThreads", &[]))?
        .query_map((), |row| {
            Ok(json!({ "threadId": row.get::<_, String>("thread_id")?, "agentId": row.get::<_, String>("agent_id")? }))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

fn latest_roster_agents(db: &Connection) -> Outcome {
    let payload: Option<String> = db
        .prepare_cached(&query("agentRoster.latestRosterAgents", &[]))?
        .query_row((), |row| row.get("payload_json"))
        .optional()?;
    let Some(payload) = payload else {
        return Ok(json!([]));
    };
    let agents = parse::<Value>(&payload)?.get_mut("agents").map(Value::take);
    Ok(agents.filter(Value::is_array).unwrap_or_else(|| json!([])))
}

fn texts(db: &Connection, sql: &str, values: &[&str]) -> Outcome<Vec<String>> {
    let rows = db
        .prepare_cached(sql)?
        .query_map(params_from_iter(values), |row| row.get(0))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

fn hard_delete_agent(db: &Connection, command: &str, agent: &str, thread: Option<&str>, agents: &Value) -> Outcome<()> {
    let event = Event {
        aggregate_type: "agents",
        aggregate_id: "agents",
        event_type: "agents.rebased-after-delete".to_string(),
        occurred_at: None,
        payload: json!({ "agents": agents }),
    };
    dispatch(db, command, &[event], |db, sequences| {
        let run = |name: &str, fragments: &[&str], values: &[&str]| -> Outcome<()> {
            db.prepare(&mutation(name, fragments))?.execute(params_from_iter(values))?;
            Ok(())
        };
        for table in USAGE_TABLES {
            run("agentRoster.deleteUsageRows", &[table], &[agent])?;
        }
        run("agentRoster.deleteOrchestrationCommandReceipts", &[], &[agent])?;
        run("agentRoster.deleteOrchestrationEvents", &[], &[agent])?;
        let memories = texts(db, &query("agentRoster.hardDeleteAgent", &[]), &[agent])?;
        let routines = texts(db, &query("agentRoster.hardDeleteAgentProjectionAgentRoutines", &[]), &[agent])?;
        let routines: Vec<&str> = routines.iter().map(String::as_str).collect();
        let memories: Vec<&str> = memories.iter().map(String::as_str).collect();
        delete_aggregate_history(db, "agent-memory", &memories)?;
        for ids in routines.chunks(ROUTINES_PER_DELETE) {
            let marks = placeholders(ids.len());
            run("agentRoster.deleteOrchestrationCommandReceiptsForHardDeleteAgent", &[&marks], ids)?;
            run("agentRoster.deleteOrchestrationEventsForHardDeleteAgent", &[&marks], ids)?;
        }
        run("agentRoster.deleteHostedSiteReceipts", &[], &[agent])?;
        run("agentRoster.deleteHostedSiteEvents", &[], &[agent])?;
        let thread = thread.filter(|thread| !thread.is_empty());
        let owners: Vec<&str> = std::iter::once(agent).chain(thread).collect();
        for aggregate_type in texts(db, AGGREGATE_TYPES, &[])? {
            delete_aggregate_history(db, &aggregate_type, &owners)?;
        }
        if let Some(thread) = thread {
            let range = [format!("{thread}:"), format!("{thread};")];
            let sql = mutation("agentRoster.deleteThreadReadEvents", &[]);
            delete_receipts_of(db, &texts(db, &sql, &[&range[0], &range[1]])?)?;
        }
        supersede_aggregate_events(db, "agents", "agents", sequences.first().copied().unwrap_or(0))?;
        run("agentRoster.deleteAgentsForHardDeleteAgent", &[], &[agent])?;
        run("agentRoster.deleteAgentMemories", &[], &[agent])?;
        let now = now_iso();
        for routine in &routines {
            run("webhookRouteStore.insertWebhookRouteRevocations", &[WEBHOOKS], &[&now, routine])?;
            db.prepare_cached(&format!("DELETE FROM {WEBHOOKS} WHERE routine_id = ?"))?.execute([routine])?;
        }
        for routine in &routines {
            run("webhookRouteStore.deleteWebhookReceiptsForRevokeRoutineWebhooks", &[], &["agent", routine])?;
        }
        run("agentRoster.deleteAgentRoutines", &[], &[agent])?;
        run("agentRoster.deleteRoutineFlowLinks", &[], &[agent, agent])?;
        run("agentRoster.deleteRoutineFlowPositions", &[], &[agent, &format!("agent:{agent}")])?;
        for name in [
            "deleteRoutineFlowSteps",
            "updateWorkflows",
            "updateWorkflowNodes",
            "updateWorkflowSteps",
            "deleteAgentWaits",
            "deleteReactions",
            "deleteDeliveries",
            "deleteQueueState",
        ] {
            run(&format!("agentRoster.{name}"), &[], &[agent])?;
        }
        if let Some(thread) = thread {
            run("channelStore.deleteThreads", &[], &[thread])?;
        }
        Ok(Value::Null)
    })?;
    Ok(())
}

pub fn run(db: &Connection, name: &str, args: &Args) -> Outcome {
    match name {
        "listAgents" => reply(list_agents(db)?),
        "unclaimedThreads" => reply(unclaimed_threads(db)?),
        "latestRosterAgents" => latest_roster_agents(db),
        "hardDeleteAgent" => {
            reply(hard_delete_agent(db, args.text(0)?, args.text(1)?, args.optional_text(2)?, args.value(3))?)
        }
        _ => Err(Failure::unknown(name)),
    }
}
