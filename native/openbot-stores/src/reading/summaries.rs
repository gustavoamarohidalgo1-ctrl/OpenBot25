use crate::args::{Args, reply};
use crate::catalog::query;
use crate::clock;
use crate::conversation::session;
use crate::failure::{Failure, Outcome};
use crate::js_text::number_value;
use crate::reading::unavailable;
use rusqlite::{Connection, OptionalExtension};
use serde_json::json;

fn prepare(args: &Args) -> Outcome {
    let estimated_tokens = args.value(3).as_f64().ok_or_else(unavailable)?;
    let id = clock::uuid();
    Ok(json!({
        "commandId": format!("thread-summary:{id}"),
        "eventId": clock::uuid(),
        "summary": {
            "id": id,
            "threadId": args.text(0)?,
            "throughMessageId": args.optional_text(1)?,
            "text": args.text(2)?,
            "estimatedTokens": number_value(estimated_tokens),
            "createdAt": clock::now_iso(),
        },
    }))
}

fn latest(db: &Connection, thread_id: &str) -> Outcome {
    let summary = db
        .prepare_cached(&query("threadSummaries.latestThreadSummary", &[]))?
        .query_row([thread_id], |row| {
            Ok(json!({
                "id": row.get::<_, String>("summary_id")?,
                "threadId": row.get::<_, String>("thread_id")?,
                "throughMessageId": row.get::<_, Option<String>>("through_message_id")?,
                "text": row.get::<_, String>("summary_text")?,
                "estimatedTokens": row.get::<_, f64>("estimated_tokens")?,
                "createdAt": row.get::<_, String>("created_at")?,
            }))
        })
        .optional()?;
    reply(summary)
}

pub fn run(db: &mut Connection, name: &str, args: &Args) -> Outcome {
    match name {
        "prepare" => prepare(args),
        "save" => session(db, "saveThreadSummary", args.value(0)),
        "latest" => latest(db, args.text(0)?),
        _ => Err(Failure::unknown(name)),
    }
}
