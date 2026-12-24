use crate::args::{Args, reply};
use crate::catalog::query;
use crate::failure::{Failure, Outcome};
use rusqlite::{Connection, Row, params, params_from_iter};
use serde_json::{Value, json};

fn threads(db: &Connection, agent_id: Option<&str>) -> Outcome<Vec<Value>> {
    let filter = if agent_id.is_some() { "AND agent_id = ?" } else { "" };
    let mut statement = db.prepare_cached(&query("storageUsageQueries.storageThreads", &[filter]))?;
    let threads = statement
        .query_map(params_from_iter(agent_id), |row| {
            Ok(json!({
                "threadId": row.get::<_, String>("thread_id")?,
                "agentId": row.get::<_, String>("agent_id")?,
                "title": row.get::<_, String>("title")?,
            }))
        })?
        .collect::<rusqlite::Result<_>>()?;
    Ok(threads)
}

fn thread_size(db: &Connection, thread_id: &str) -> Outcome {
    Ok(db.prepare_cached(&query("storageUsageQueries.storageThreadSize", &[]))?.query_row([thread_id], |row| {
        Ok(json!({ "messageCount": row.get::<_, i64>("message_count")?, "bytes": row.get::<_, i64>("bytes")? }))
    })?)
}

fn sized_threads(db: &Connection, agent_id: Option<&str>) -> Outcome {
    let threads = threads(db, agent_id)?;
    let sizes: Vec<Value> = threads
        .iter()
        .filter_map(|thread| thread["threadId"].as_str())
        .map(|id| Ok(json!([id, thread_size(db, id)?])))
        .collect::<Outcome<_>>()?;
    Ok(json!({ "threads": threads, "sizes": sizes }))
}

fn placement(row_id: &str, row: &Row<'_>) -> Outcome<Option<Value>> {
    let owner_id: String = row.get("owner_id")?;
    let Some((thread_id, message_id)) = owner_id.split_once(':') else { return Ok(None) };
    let attachment_id = row_id.strip_prefix(&owner_id).and_then(|rest| rest.strip_prefix(':')).unwrap_or_default();
    if thread_id.is_empty() || message_id.is_empty() || attachment_id.is_empty() {
        return Ok(None);
    }
    Ok(Some(json!({
        "attachmentId": attachment_id,
        "threadId": thread_id,
        "messageId": message_id,
        "createdAt": row.get::<_, String>("created_at")?,
    })))
}

fn placement_page(db: &Connection, after_id: &str, limit: i64) -> Outcome {
    let mut statement = db.prepare_cached(&query("storageUsageQueries.storagePlacementPage", &[]))?;
    let mut rows = statement.query(params![after_id, limit])?;
    let (mut placements, mut count, mut last_id) = (Vec::new(), 0, None);
    while let Some(row) = rows.next()? {
        let row_id: String = row.get("attachment_id")?;
        placements.extend(placement(&row_id, row)?);
        (count, last_id) = (count + 1, Some(row_id));
    }
    Ok(json!({ "placements": placements, "nextId": last_id.filter(|_| count >= limit) }))
}

pub fn run(db: &Connection, name: &str, args: &Args) -> Outcome {
    match name {
        "threads" => reply(threads(db, args.optional_text(0)?)?),
        "threadSize" => thread_size(db, args.text(0)?),
        "sizedThreads" => sized_threads(db, args.optional_text(0)?),
        "placementPage" => placement_page(db, args.text(0)?, args.integer(1)?),
        _ => Err(Failure::unknown(name)),
    }
}
