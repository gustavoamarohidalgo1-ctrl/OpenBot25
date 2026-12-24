use crate::args::{Args, reply};
use crate::catalog::query;
use crate::conversation::{active_hosted_event, pending_hosted_event, session};
use crate::failure::{Failure, Outcome};
use rusqlite::Connection;
use serde_json::Value;

fn events(db: &Connection, name: &str, checked: fn(&Value) -> Outcome) -> Outcome {
    let mut statement = db.prepare_cached(&query(&format!("hostedSiteEventLog.{name}"), &[]))?;
    let payloads: Vec<String> =
        statement.query_map([], |row| row.get("payload_json"))?.collect::<rusqlite::Result<_>>()?;
    let events: Vec<Value> =
        payloads.iter().map(|text| checked(&serde_json::from_str(text)?)).collect::<Outcome<_>>()?;
    reply(events.into_iter().filter(|event| !event.is_null()).collect::<Vec<_>>())
}

pub fn run(db: &mut Connection, name: &str, args: &Args) -> Outcome {
    match name {
        "pendingHostedSiteTerminalEvents" => events(db, name, pending_hosted_event),
        "activeHostedSiteConversationEvents" => events(db, name, active_hosted_event),
        "change" => session(db, args.text(0)?, args.value(1)),
        _ => Err(Failure::unknown(name)),
    }
}
