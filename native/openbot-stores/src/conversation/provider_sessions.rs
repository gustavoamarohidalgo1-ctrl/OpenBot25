use super::writer::sessions::{ProviderSession, list};
use crate::args::{Args, reply};
use crate::catalog::query;
use crate::failure::{Failure, Outcome};
use rusqlite::{Connection, OptionalExtension};

fn active(db: &Connection, thread: &str, provider: &str) -> Outcome<Option<ProviderSession>> {
    db.prepare_cached(&query("providerSessions.activeProviderSession", &[]))?
        .query_row([thread, provider], ProviderSession::from_row)
        .optional()?
        .map(ProviderSession::checked)
        .transpose()
}

fn texts(db: &Connection, name: &str, params: impl rusqlite::Params) -> Outcome<Vec<String>> {
    Ok(db.prepare_cached(&query(name, &[]))?.query_map(params, |row| row.get(0))?.collect::<rusqlite::Result<_>>()?)
}

pub fn run(db: &Connection, name: &str, args: &Args) -> Outcome {
    match name {
        "activeProviderSession" => reply(active(db, args.text(0)?, args.text(1)?)?),
        "listProviderSessions" => reply(list(db, args.text(0)?, &args.texts(1)?)?),
        "listProviderSessionIds" => {
            let external = args.optional_text(0)?;
            reply(texts(db, "providerSessions.listProviderSessionIds", [external, external])?)
        }
        "listExternalSessionIds" => reply(texts(db, "providerSessions.listExternalSessionIds", ())?),
        "activeProviderSessionThreads" => {
            reply(texts(db, "providerSessions.activeProviderSessionThreads", [args.text(0)?])?)
        }
        _ => Err(Failure::unknown(name)),
    }
}
