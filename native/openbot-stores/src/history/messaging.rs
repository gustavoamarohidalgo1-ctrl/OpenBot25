#[path = "../../../openbot-messaging-history-store/src/filter.rs"]
mod filter;

use super::UNAVAILABLE;
use crate::args::{Args, reply};
use crate::catalog::{mutation, query};
use crate::failure::{Failure, Outcome};
use crate::js_text::number_value;
use crate::orchestration::transaction;
use openbot_provider_history_store::staging::encode_js_json;
use rusqlite::{Connection, OptionalExtension, Params, Row, params, params_from_iter};
use serde::{Deserialize, Serialize, Serializer};
use serde_json::{Value, json};

const BETWEEN_LIMIT: i64 = 200;
const MAX_SAFE_INTEGER: i64 = 9_007_199_254_740_991;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct NewEntry {
    id: String,
    author_name: String,
    text: String,
    sent_at: String,
    files_json: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct File {
    id: String,
    name: String,
    mime_type: String,
    #[serde(serialize_with = "js_number")]
    size: f64,
    url: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    path: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    id: String,
    author_name: String,
    text: String,
    sent_at: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    files: Vec<File>,
    #[serde(skip_serializing_if = "Option::is_none")]
    thread_key: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    author_id: Option<String>,
}

fn js_number<S: Serializer>(size: &f64, serializer: S) -> Result<S::Ok, S::Error> {
    number_value(*size).serialize(serializer)
}

fn encode_files(files: &[File]) -> Outcome<String> {
    Ok(encode_js_json(&serde_json::to_value(files)?)?)
}

fn decode_files(text: &str) -> Vec<File> {
    let Ok(Value::Array(items)) = serde_json::from_str(text) else {
        return Vec::new();
    };
    let decoded = items.into_iter().filter_map(|mut item| {
        if item.get("path").is_some_and(|path| !path.is_string()) {
            item.as_object_mut()?.remove("path");
        }
        serde_json::from_value(item).ok()
    });
    decoded.collect()
}

fn read_entry(row: &Row<'_>) -> rusqlite::Result<Entry> {
    let files: String = row.get("files_json")?;
    Ok(Entry {
        id: row.get("message_id")?,
        author_name: row.get("author_name")?,
        text: row.get("text")?,
        sent_at: row.get("sent_at")?,
        files: decode_files(&files),
        thread_key: None,
        author_id: None,
    })
}

fn save(db: &Connection, args: &Args) -> Outcome {
    let entry: NewEntry = args.parse(4)?;
    let saved = db.prepare_cached(&mutation("messagingHistoryStore.insertMessagingHistory", &[]))?.execute(params![
        args.text(0)?,
        args.text(1)?,
        entry.id,
        args.text(2)?,
        args.text(3)?,
        entry.author_name,
        entry.text,
        entry.sent_at,
        entry.files_json,
        args.text(5)?
    ])?;
    Ok(json!(saved > 0))
}

fn between(db: &Connection, args: &Args) -> Outcome {
    let (connection, channel, thread) = (args.text(0)?, args.text(1)?, args.text(2)?);
    let position = |message: Option<&str>| -> Outcome<Option<i64>> {
        let Some(message) = message else {
            return Ok(None);
        };
        Ok(db
            .prepare_cached(&query("messagingHistoryStore.between", &[]))?
            .query_row([connection, channel, message, thread], |row| row.get("seq"))
            .optional()?)
    };
    let after = position(args.optional_text(3)?)?.unwrap_or(0);
    let before = position(Some(args.text(4)?))?.unwrap_or(MAX_SAFE_INTEGER);
    let mut entries: Vec<Entry> = db
        .prepare_cached(&query("messagingHistoryStore.betweenProjectionMessagingHistory", &[]))?
        .query_map(params![connection, channel, thread, after, before, BETWEEN_LIMIT], read_entry)?
        .collect::<rusqlite::Result<_>>()?;
    entries.reverse();
    reply(entries)
}

fn latest(db: &Connection, args: &Args) -> Outcome {
    let mut entries: Vec<Entry> = db
        .prepare_cached(&query("messagingHistoryStore.latest", &[]))?
        .query_map(params![args.text(0)?, args.text(1)?, args.number(2)?], |row| {
            Ok(Entry { thread_key: Some(row.get("thread_key")?), ..read_entry(row)? })
        })?
        .collect::<rusqlite::Result<_>>()?;
    entries.reverse();
    reply(entries)
}

fn recent(db: &Connection, args: &Args) -> Outcome {
    let limit = if args.is_missing(3) { f64::INFINITY } else { args.number(3)? };
    let filter = args.value(4);
    let before = filter.get("before").and_then(Value::as_str).filter(|before| !before.is_empty());
    let mut conditions = vec!["connection_id = ?", "platform_channel_id = ?"];
    let mut values = vec![args.text(0)?, args.text(1)?];
    for (condition, value) in [("thread_key = ?", args.optional_text(2)?), ("sent_at < ?", before)] {
        if let Some(value) = value {
            conditions.push(condition);
            values.push(value);
        }
    }
    let filter = json!({ "before": before, "query": filter.get("query") });
    let mut statement =
        db.prepare_cached(&query("messagingHistoryStore.recent", &[&conditions.join(" AND ")]))?;
    let rows = statement
        .query_map(params_from_iter(values), |row| {
            Ok(Entry { author_id: Some(row.get("author_id")?), ..read_entry(row)? })
        })?;
    let mut entries: Vec<Entry> = Vec::new();
    for entry in rows {
        let entry = entry?;
        if entries.len() as f64 >= limit && entries.last().is_some_and(|last| last.sent_at != entry.sent_at) {
            break;
        }
        let fields = json!({ "sentAt": entry.sent_at, "authorName": entry.author_name, "text": entry.text });
        let matched = match (fields.as_object(), filter.as_object()) {
            (Some(fields), Some(filter)) => filter::matches_history_filter(fields, filter),
            _ => Ok(false),
        };
        if matched.map_err(|_| Failure::message(UNAVAILABLE))? {
            entries.push(entry);
        }
    }
    entries.reverse();
    reply(entries)
}

fn stored_files(db: &Connection, args: &Args) -> Outcome<Option<Vec<File>>> {
    let text: Option<String> = db
        .prepare_cached(&query("messagingHistoryStore.files", &[]))?
        .query_row([args.text(0)?, args.text(1)?, args.text(2)?], |row| row.get("files_json"))
        .optional()?;
    Ok(text.as_deref().map(decode_files))
}

fn save_file_path(db: &Connection, args: &Args) -> Outcome {
    let (id, path, size) = (args.text(3)?, args.text(4)?, args.number(5)?);
    let mut files = stored_files(db, args)?.unwrap_or_default();
    let mut found = false;
    for file in files.iter_mut().filter(|file| file.id == id) {
        file.path = Some(path.to_string());
        file.size = size;
        found = true;
    }
    if !found {
        return Ok(json!(false));
    }
    let saved = db
        .prepare_cached(&mutation("messagingHistoryStore.updateMessagingHistory", &[]))?
        .execute([&encode_files(&files)?, args.text(0)?, args.text(1)?, args.text(2)?])?;
    Ok(json!(saved > 0))
}

fn saved_file(db: &Connection, args: &Args) -> Outcome {
    let id = args.text(3)?;
    let files = stored_files(db, args)?.unwrap_or_default();
    Ok(json!(files.into_iter().find(|file| file.id == id).and_then(|file| file.path)))
}

fn paths(files: Vec<File>) -> impl Iterator<Item = String> {
    files.into_iter().filter_map(|file| file.path).filter(|path| !path.is_empty())
}

fn delete(db: &Connection, name: &str, values: impl Params) -> Outcome {
    let removed: Vec<String> = db
        .prepare_cached(&mutation(name, &[]))?
        .query_map(values, |row| row.get("files_json"))?
        .collect::<rusqlite::Result<_>>()?;
    reply(removed.iter().flat_map(|text| paths(decode_files(text))).collect::<Vec<_>>())
}

fn trim_files(db: &Connection, connection: &str, limit: f64) -> Outcome {
    transaction(db, |db| {
        let rows: Vec<(i64, String)> = db
            .prepare_cached(&query("messagingHistoryStore.trimFiles", &[]))?
            .query_map([connection], |row| Ok((row.get("seq")?, row.get("files_json")?)))?
            .collect::<rusqlite::Result<_>>()?;
        let rows: Vec<(i64, Vec<File>, f64)> = rows
            .into_iter()
            .map(|(seq, text)| {
                let files = decode_files(&text);
                let saved = files.iter().filter(|file| file.path.as_deref().is_some_and(|path| !path.is_empty()));
                let size = saved.map(|file| file.size).sum();
                (seq, files, size)
            })
            .collect();
        let mut total: f64 = rows.iter().map(|(_, _, size)| size).sum();
        let mut update =
            db.prepare_cached(&mutation("messagingHistoryStore.updateMessagingHistoryForTrimFiles", &[]))?;
        let mut removed = Vec::new();
        for (seq, files, size) in rows {
            if total <= limit {
                break;
            }
            total -= size;
            let bare: Vec<File> = files.iter().cloned().map(|file| File { path: None, ..file }).collect();
            update.execute(params![encode_files(&bare)?, seq])?;
            removed.extend(paths(files));
        }
        reply(removed)
    })
}

pub fn run(db: &mut Connection, name: &str, args: &Args) -> Outcome {
    match name {
        "save" => save(db, args),
        "between" => between(db, args),
        "latest" => latest(db, args),
        "recent" => recent(db, args),
        "saveFilePath" => save_file_path(db, args),
        "savedFile" => saved_file(db, args),
        "prune" => delete(db, "messagingHistoryStore.deleteMessagingHistory", [args.text(0)?]),
        "forgetMessage" => delete(
            db,
            "messagingHistoryStore.deleteMessagingHistoryForForgetMessage",
            [args.text(0)?, args.text(1)?, args.text(2)?, args.text(3)?],
        ),
        "editMessage" => {
            db.prepare_cached(&mutation("messagingHistoryStore.updateMessagingHistoryForEditMessage", &[]))?
                .execute([args.text(4)?, args.text(0)?, args.text(1)?, args.text(2)?, args.text(3)?])?;
            Ok(Value::Null)
        }
        "trimFiles" => trim_files(db, args.text(0)?, args.number(1)?),
        "forget" => delete(db, "messagingHistoryStore.deleteMessagingHistoryForForget", [args.text(0)?]),
        _ => Err(Failure::unknown(name)),
    }
}
