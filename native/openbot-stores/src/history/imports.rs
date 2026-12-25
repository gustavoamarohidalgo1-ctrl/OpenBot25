use super::{UNAVAILABLE, current_messages, read};
use crate::args::{Args, reply};
use crate::catalog::{mutation, placeholders, query};
use crate::clock;
use crate::conversation::writer::history as provider;
use crate::failure::{Failure, Outcome};
use crate::js_text::utf16_len;
use crate::lone_surrogates::stored_json;
use crate::orchestration::transaction;
use openbot_provider_history_store::staging::encode_js_json;
use rusqlite::{Connection, OptionalExtension, Row, params, params_from_iter};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

const COMPACTED: &str = "substr(item_json, 1, 8) = '\"sha256:'";
const MAX_RUNS: u32 = 16;
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Session {
    session_id: String,
    thread_id: String,
    provider: String,
    external_session_id: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Import {
    session_id: String,
    thread_id: String,
    provider: String,
    external_session_id: String,
    cursor: Value,
    state: String,
    created_at: String,
    updated_at: String,
}

fn unknown_session(session_id: &str) -> Failure {
    Failure::Message(format!("Unknown provider history session: {session_id}"))
}

fn read_import(db: &Connection, session_id: &str) -> Outcome<Option<Import>> {
    let found = db
        .prepare_cached(&query("providerHistoryStore.readImport", &[]))?
        .query_row([session_id], |row| {
            let cursor: Option<String> = row.get("cursor_json")?;
            let import = Import {
                session_id: row.get("session_id")?,
                thread_id: row.get("thread_id")?,
                provider: row.get("provider")?,
                external_session_id: row.get("external_session_id")?,
                cursor: Value::Null,
                state: row.get("state")?,
                created_at: row.get("created_at")?,
                updated_at: row.get("updated_at")?,
            };
            Ok((import, cursor))
        })
        .optional()?;
    let Some((mut import, cursor)) = found else {
        return Ok(None);
    };
    if let Some(cursor) = cursor {
        import.cursor = stored_json(&cursor).map_err(|_| Failure::message(UNAVAILABLE))?;
    }
    Ok(Some(import))
}

fn known_import(db: &Connection, session_id: &str) -> Outcome<Import> {
    read_import(db, session_id)?.ok_or_else(|| unknown_session(session_id))
}

fn ensure(db: &Connection, session: &Session) -> Outcome<Import> {
    let now = clock::now_iso();
    transaction(db, |db| {
        db.prepare_cached(&mutation("providerHistoryStore.upsertProviderHistoryImports", &[]))?.execute(params![
            session.session_id,
            session.thread_id,
            session.provider,
            session.external_session_id,
            now,
            now
        ])?;
        known_import(db, &session.session_id)
    })
}

fn stage(db: &Connection, input: &str, cursor: Option<&Value>) -> Outcome {
    let input = provider::Stage::parse(input)?;
    let now = clock::now_iso();
    transaction(db, |db| {
        let staged = provider::stage(db, &input, cursor, &now)?;
        let mut state = reply(known_import(db, &input.session_id)?)?;
        if let (Value::Object(state), Value::Object(staged)) = (&mut state, staged) {
            state.extend(staged);
        }
        Ok(state)
    })
}

fn mark_state(db: &Connection, session_id: &str, state: &str, cursor: Option<&Value>) -> Outcome {
    transaction(db, |db| {
        let previous = known_import(db, session_id)?.cursor;
        let cursor = cursor.or(Some(&previous).filter(|cursor| !cursor.is_null()));
        db.prepare_cached(&mutation("providerHistoryStore.updateProviderHistoryImportsForMarkImportState", &[]))?
            .execute(params![cursor.map(encode_js_json).transpose()?, state, clock::now_iso(), session_id])?;
        Ok(Value::Null)
    })
}

fn mark_items_through(db: &Connection, session_id: &str, turn_id: &str, through: f64) -> Outcome {
    if through.fract() != 0.0 || !(0.0..=MAX_SAFE_INTEGER).contains(&through) {
        return Err(Failure::message("Invalid provider history item progress."));
    }
    transaction(db, |db| {
        db.prepare_cached(&mutation("providerHistoryStore.updateProviderHistoryStaging", &[]))?
            .execute(params![session_id, turn_id, through])?;
        Ok(Value::Null)
    })
}

fn mark_turn(db: &Connection, session_id: &str, turn_id: &str) -> Outcome {
    transaction(db, |db| {
        db.prepare_cached(&mutation("providerHistoryStore.updateProviderHistoryTurnsForMarkTurnImported", &[]))?
            .execute(params![clock::now_iso(), session_id, turn_id])?;
        db.prepare_cached(&mutation("providerHistoryStore.updateProviderHistoryStagingForMarkTurnImported", &[]))?
            .execute([session_id, turn_id])?;
        Ok(Value::Null)
    })
}

fn drop_compacted(db: &Connection, session_id: &str, turn_id: &str) -> Outcome {
    db.prepare_cached(&mutation("providerHistoryStore.deleteProviderHistoryStaging", &[COMPACTED]))?
        .execute([session_id, turn_id])?;
    Ok(Value::Null)
}

fn find_session(db: &Connection, provider: &str, external_session_id: &str) -> Outcome<Option<(String, String)>> {
    Ok(db
        .prepare_cached(&query("providerHistoryPersistence.historySessions", &[]))?
        .query_row([provider, external_session_id], |row| Ok((row.get("session_id")?, row.get("state")?)))
        .optional()?)
}

fn append_session(db: &Connection, provider: &str, external_session_id: &str) -> Outcome {
    if let Some((session_id, _)) = find_session(db, provider, external_session_id)? {
        return Ok(json!(session_id));
    }
    let stored = db
        .prepare_cached(&query("providerHistoryPersistence.storedSession", &[]))?
        .query_row([provider, external_session_id], |row| {
            Ok(Session {
                session_id: row.get("id")?,
                thread_id: row.get("thread_id")?,
                provider: provider.to_string(),
                external_session_id: external_session_id.to_string(),
            })
        })
        .optional()?;
    let session = stored.ok_or_else(|| {
        Failure::Message(format!("Unknown provider session for ACP history append: {external_session_id}"))
    })?;
    Ok(json!(ensure(db, &session)?.session_id))
}

fn resume_key(db: &Connection, session_id: &str, state: &str, created_at: &str) -> Outcome {
    let is_read = state == "complete"
        && !db.prepare_cached(&query("providerHistoryImport.importResumeKey", &[]))?.exists([session_id])?;
    Ok(if is_read { json!(format!("{session_id}:{created_at}")) } else { Value::Null })
}

fn texts(db: &Connection, sql: &str, values: &[&str]) -> Outcome<Vec<String>> {
    let mut statement = db.prepare_cached(sql)?;
    let rows = statement.query_map(params_from_iter(values.iter()), |row: &Row<'_>| row.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn run_origins(message_id: &str) -> Vec<String> {
    let (Some(head), Some(tail)) = message_id
        .len()
        .checked_sub(8)
        .map_or((None, None), |start| (message_id.get(..start), message_id.get(start..)))
    else {
        return Vec::new();
    };
    if !tail.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Vec::new();
    }
    let number = u32::from_str_radix(tail, 16).unwrap_or(0);
    (1..=MAX_RUNS).map(|run| format!("{head}{:08x}", number ^ run)).collect()
}

fn prompt_turn(db: &Connection, thread_id: &str, message_id: &str) -> Outcome<Option<String>> {
    let stored = texts(db, &query("providerHistoryImport.storedPromptTurnId", &[]), &[thread_id, message_id])?;
    if let Some(turn_id) = stored.into_iter().next() {
        return Ok(Some(turn_id));
    }
    let origins = run_origins(message_id);
    if origins.is_empty() {
        return Ok(None);
    }
    let sql = query("providerHistoryImport.storedRunOriginTurnId", &[&placeholders(origins.len())]);
    let values: Vec<&str> = std::iter::once(thread_id).chain(origins.iter().map(String::as_str)).collect();
    let mut turns = texts(db, &sql, &values)?;
    Ok(if turns.len() == 1 { turns.pop() } else { None })
}

fn live_turn(db: &Connection, provider: &str, thread_id: &str, turn_id: &str, live: Option<&str>) -> Outcome {
    if let Some(live) = live {
        return Ok(json!(live));
    }
    let stored = if provider == "claude" { prompt_turn(db, thread_id, turn_id)? } else { None };
    Ok(json!(stored.as_deref().unwrap_or(turn_id)))
}

fn has_stored_report(db: &Connection, thread_id: &str, turn_ids: &[&str]) -> Outcome {
    let mut statement = db.prepare_cached(&query("providerHistoryImport.storedTurnReport", &[]))?;
    for turn_id in turn_ids {
        if statement.exists([thread_id, turn_id])? {
            return Ok(json!(true));
        }
    }
    Ok(json!(false))
}

fn stored_turn_messages(db: &Connection, thread_id: &str, turn_id: &str, imported: &[&str]) -> Outcome {
    let narration = format!("{turn_id}:narration:");
    let narrated: Option<String> = db
        .prepare_cached(&query("providerHistoryImport.turnNarrationId", &[]))?
        .query_row(params![thread_id, turn_id, utf16_len(&narration), narration], |row| row.get("message_id"))
        .optional()?;
    let mut ids = vec![format!("{turn_id}:assistant"), format!("{turn_id}:reasoning")];
    for id in narrated.into_iter().chain(imported.iter().filter(|id| !id.is_empty()).map(|id| id.to_string())) {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    let sql = query("providerHistoryImport.storedTurnMessages", &[&placeholders(ids.len())]);
    let values: Vec<&str> = std::iter::once(thread_id).chain(ids.iter().map(String::as_str)).collect();
    let stored = texts(db, &sql, &values)?.iter().filter_map(|text| stored_json(text).ok()).collect();
    let mut messages: Map<String, Value> = Map::new();
    for message in current_messages(db, stored)? {
        if let Some(id) = message.get("id").and_then(Value::as_str) {
            messages.insert(id.to_string(), message);
        }
    }
    Ok(messages.into_iter().map(|(_, message)| message).collect())
}

pub fn run(db: &mut Connection, name: &str, args: &Args) -> Outcome {
    match name {
        "ensure" => reply(ensure(db, &args.parse(0)?)?),
        "read" => reply(read_import(db, args.text(0)?)?),
        "stage" => stage(db, args.text(0)?, args.is_given(1).then(|| args.value(1))),
        "markState" => mark_state(db, args.text(0)?, args.text(1)?, args.is_given(2).then(|| args.value(2))),
        "stagedTurns" => {
            let page = if args.is_missing(1) { read::TurnPage::default() } else { args.parse(1)? };
            Ok(read::turns(db, args.text(0)?, &page)?)
        }
        "stagedItems" => Ok(read::items(db, &args.parse(0)?)?),
        "markItemsThrough" => {
            mark_items_through(db, args.text(0)?, args.text(1)?, args.value(2).as_f64().unwrap_or(-1.0))
        }
        "markTurn" => mark_turn(db, args.text(0)?, args.text(1)?),
        "compactTurn" => transaction(db, |db| {
            provider::compact_turn(db, args.text(0)?, args.text(1)?)?;
            Ok(Value::Null)
        }),
        "compact" => transaction(db, |db| Ok(provider::compact_batch(db, args.integer(0)?)?)),
        "dropCompacted" => transaction(db, |db| drop_compacted(db, args.text(0)?, args.text(1)?)),
        "session" => Ok(find_session(db, args.text(0)?, args.text(1)?)?
            .map_or(Value::Null, |(session_id, state)| json!({ "sessionId": session_id, "state": state }))),
        "appendSession" => append_session(db, args.text(0)?, args.text(1)?),
        "resumeKey" => resume_key(db, args.text(0)?, args.text(1)?, args.text(2)?),
        "liveTurn" => live_turn(db, args.text(0)?, args.text(1)?, args.text(2)?, args.optional_text(3)?),
        "hasStoredReport" => has_stored_report(db, args.text(0)?, &args.texts(1)?),
        "storedTurnMessages" => stored_turn_messages(db, args.text(0)?, args.text(1)?, &args.texts(2)?),
        _ => Err(Failure::unknown(name)),
    }
}
