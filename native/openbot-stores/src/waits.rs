use crate::args::{Args, reply};
use crate::catalog::{mutation, placeholders, query};
use crate::clock;
use crate::failure::{Failure, Outcome};
use crate::limits;
use rusqlite::{Connection, OptionalExtension, Params, Row, params, params_from_iter};
use serde::{Deserialize, Serialize};
use serde_json::json;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct AgentWait {
    id: String,
    agent_id: String,
    request_message_id: String,
    request_text: String,
    note: String,
    routine_id: Option<String>,
    created_at: String,
    woken_at: Option<String>,
    wake_delivery_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OpenWait {
    agent_id: String,
    request_message_id: String,
    request_text: String,
    note: String,
    routine_id: Option<String>,
}

fn wait(row: &Row<'_>) -> rusqlite::Result<AgentWait> {
    Ok(AgentWait {
        id: row.get("wait_id")?,
        agent_id: row.get("agent_id")?,
        request_message_id: row.get("request_delivery_id")?,
        request_text: row.get("request_text")?,
        note: row.get("note")?,
        routine_id: row.get("routine_id")?,
        created_at: row.get("created_at")?,
        woken_at: row.get("woken_at")?,
        wake_delivery_id: row.get("wake_delivery_id")?,
    })
}

fn waits(db: &Connection, name: &str, params: impl Params) -> Outcome<Vec<AgentWait>> {
    let mut statement = db.prepare_cached(&query(name, &[]))?;
    let rows = statement.query_map(params, wait)?.collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

fn get(db: &Connection, agent_id: &str, wait_id: &str) -> Outcome<Option<AgentWait>> {
    Ok(db.prepare_cached(&query("agentWaitStore.get", &[]))?.query_row([agent_id, wait_id], wait).optional()?)
}

fn open(db: &Connection, input: &OpenWait) -> Outcome<AgentWait> {
    let id = clock::uuid();
    let added = db.prepare_cached(&mutation("agentWaitStore.insertAgentWaits", &[]))?.execute(params![
        id,
        input.agent_id,
        input.request_message_id,
        input.request_text,
        input.note,
        input.routine_id,
        clock::now_iso(),
        input.agent_id,
        limits::AGENT_WAITS,
    ])?;
    if added == 0 {
        let params = json!({ "count": limits::AGENT_WAITS });
        return Err(Failure::text_with("error.backend.agentWaitLimit", params).because("agentWaitLimit"));
    }
    get(db, &input.agent_id, &id)?.ok_or_else(|| Failure::message("The new wait is missing."))
}

fn count_by_agent(db: &Connection) -> Outcome<Vec<(String, i64)>> {
    let mut statement = db.prepare_cached(&query("agentWaitStore.countByAgent", &[]))?;
    let rows = statement
        .query_map([], |row| Ok((row.get("agent_id")?, row.get("waits")?)))?
        .collect::<rusqlite::Result<_>>()?;
    Ok(rows)
}

fn mark_woken(db: &Connection, agent_id: &str, wait_ids: &[&str], delivery_id: &str) -> Outcome<()> {
    if wait_ids.is_empty() {
        return Ok(());
    }
    let now = clock::now_iso();
    let values = [now.as_str(), delivery_id, agent_id].into_iter().chain(wait_ids.iter().copied());
    db.prepare(&mutation("agentWaitStore.updateAgentWaits", &[&placeholders(wait_ids.len())]))?
        .execute(params_from_iter(values))?;
    Ok(())
}

pub fn run(db: &mut Connection, name: &str, args: &Args) -> Outcome {
    match name {
        "list" => reply(waits(db, "agentWaitStore.list", [args.text(0)?])?),
        "get" => reply(get(db, args.text(0)?, args.text(1)?)?),
        "open" => reply(open(db, &args.parse(0)?)?),
        "count" => reply(
            db.prepare_cached(&query("agentWaitStore.count", &[]))?
                .query_row([args.text(0)?], |row| row.get::<_, i64>("waits"))?,
        ),
        "countByAgent" => reply(count_by_agent(db)?),
        "delete" => reply(
            db.prepare_cached(&mutation("agentWaitStore.deleteAgentWaits", &[]))?
                .execute([args.text(0)?, args.text(1)?])?
                > 0,
        ),
        "forRoutineRun" => reply(waits(db, "agentWaitStore.forRoutineRun", [args.text(0)?, args.text(1)?])?),
        "markWoken" => reply(mark_woken(db, args.text(0)?, &args.texts(1)?, args.text(2)?)?),
        "wokenBy" => reply(waits(db, "agentWaitStore.wokenBy", [args.text(0)?])?),
        _ => Err(Failure::unknown(name)),
    }
}
