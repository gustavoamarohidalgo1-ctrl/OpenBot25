use crate::args::{Args, reply};
use crate::catalog::{mutation, query};
use crate::failure::{Failure, Outcome};
use crate::js_json::well_formed;
use rusqlite::Connection;
use serde_json::{Value, json};

const MAX_ERROR_LENGTH: usize = 2_000;

fn kept_error(text: &str) -> String {
    let units: Vec<u16> = well_formed(text.to_string()).encode_utf16().collect();
    String::from_utf16_lossy(&units[..units.len().min(MAX_ERROR_LENGTH)])
}

fn pending_file_deletions(db: &Connection) -> Outcome<Vec<Value>> {
    let mut statement = db.prepare_cached(&query("mailboxProjection.pendingFileDeletions", &[]))?;
    let deletions = statement.query_map((), |row| {
        Ok(json!({ "id": row.get::<_, String>("id")?, "path": row.get::<_, String>("path")? }))
    })?;
    Ok(deletions.collect::<rusqlite::Result<_>>()?)
}

pub fn run(db: &Connection, name: &str, args: &Args) -> Outcome {
    match name {
        "pendingFileDeletions" => reply(pending_file_deletions(db)?),
        "completeFileDeletion" => {
            let sql = mutation("mailboxProjection.deleteFileDeletionOutbox", &[]);
            db.prepare_cached(&sql)?.execute([args.text(0)?])?;
            Ok(Value::Null)
        }
        "failFileDeletion" => {
            let error = kept_error(args.text(1)?);
            let sql = mutation("mailboxProjection.updateFileDeletionOutbox", &[]);
            db.prepare_cached(&sql)?.execute([error.as_str(), args.text(0)?])?;
            Ok(Value::Null)
        }
        _ => Err(Failure::unknown(name)),
    }
}
