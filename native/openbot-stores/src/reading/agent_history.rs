use crate::args::{Args, given};
use crate::catalog::query;
use crate::failure::{Failure, Outcome};
use crate::reading::json::{Json, array, json, object};
use crate::reading::message::decode_message;
use crate::reading::message_rules::is_turn_trace;
use crate::reading::order::{KEYS, KEYS_DESC, source};
use rusqlite::types::Value as SqlValue;
use rusqlite::{Connection, OptionalExtension, params, params_from_iter};
use serde::Deserialize;
use serde_json::Value;

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Selection {
    #[serde(deserialize_with = "given")]
    before: Option<Option<String>>,
    #[serde(deserialize_with = "given")]
    message_id: Option<Option<String>>,
    author: Option<String>,
    outgoing: bool,
    notices: bool,
    across_resets: bool,
    active_user_messages: bool,
    limit: f64,
}

struct Search<'a> {
    db: &'a Connection,
    thread_id: &'a str,
    across_resets: bool,
    allowed: String,
}

impl Search<'_> {
    fn values(&self, more: impl IntoIterator<Item = SqlValue>) -> Vec<SqlValue> {
        let thread_id = || SqlValue::Text(self.thread_id.to_string());
        let reset = SqlValue::Text("context-reset".to_string());
        [thread_id(), thread_id(), reset, SqlValue::Integer(i64::from(self.across_resets))]
            .into_iter()
            .chain(more)
            .collect()
    }

    fn message_id(&self, name: &str, fragments: &[&str], id: Option<&str>) -> Outcome<Option<String>> {
        let sql = query(name, &[&[self.allowed.as_str()], fragments].concat());
        let values = self.values(id.map(|id| SqlValue::Text(id.to_string())));
        Ok(self.db.prepare_cached(&sql)?.query_row(params_from_iter(values), |row| row.get("message_id")).optional()?)
    }

    fn anchor(&self, id: &str) -> Outcome<String> {
        if let Some(found) = self.message_id("agentHistoryQueries.anchor", &[], Some(id))? {
            return Ok(found);
        }
        self.message_id("agentHistoryQueries.exchange", &[KEYS_DESC], Some(id))?
            .ok_or_else(|| Failure::refusal("historyReferenceUnavailable", Value::Null))
    }

    fn messages(&self, selection: &Selection, anchor: Option<String>) -> Outcome<String> {
        let sql = query(
            "agentHistoryQueries.rows",
            &[
                &self.allowed,
                KEYS,
                "agent-exchange",
                "no-answer-notice",
                "turn-failure-notice",
                "agent_welcome",
                "channel_resume",
                KEYS_DESC,
            ],
        );
        let text = |value: Option<&String>| value.map_or(SqlValue::Null, |text| SqlValue::Text(text.clone()));
        let flag = |value: bool| SqlValue::Integer(i64::from(value));
        let author = text(selection.author.as_ref());
        let message_id = text(anchor.as_ref().filter(|_| selection.message_id.is_some()));
        let before = text(anchor.as_ref().filter(|_| selection.before.is_some()));
        let values = self.values([
            SqlValue::Text(self.thread_id.to_string()),
            flag(selection.outgoing),
            flag(selection.notices),
            flag(selection.active_user_messages),
            author.clone(),
            author,
            message_id.clone(),
            message_id,
            before.clone(),
            before,
            SqlValue::Real(selection.limit),
        ]);
        let mut statement = self.db.prepare_cached(&sql)?;
        let mut rows = statement.query(params_from_iter(values))?;
        let mut found = Vec::new();
        while let Some(row) = rows.next()? {
            found.push(object([
                ("message", decode_message(self.db, row.get("message_json")?)?),
                ("providerSessionId", json(&row.get::<_, Option<String>>("provider_session_id")?)?),
                ("beforeReset", json(&(row.get::<_, i64>("before_reset")? == 1))?),
            ])?);
        }
        Ok(array(&found))
    }
}

fn read(db: &Connection, agent_id: &str, thread_id: &str, selection: &Selection) -> Outcome<String> {
    if !db.prepare_cached(&query("agentHistoryQueries.owner", &[]))?.exists([thread_id, agent_id])? {
        return Err(Failure::message("History is unavailable in this conversation."));
    }
    let allowed = query("agentHistoryQueries.allowed", &[&source(), KEYS_DESC, KEYS]);
    let search = Search { db, thread_id, across_resets: selection.across_resets, allowed };
    let reset = search.message_id("agentHistoryQueries.boundary", &[], None)?;
    let wanted = selection.message_id.clone().flatten().or_else(|| selection.before.clone().flatten());
    let anchor = wanted.filter(|id| !id.is_empty()).map(|id| search.anchor(&id)).transpose()?;
    object([("resetMessageId", json(&reset)?), ("messages", search.messages(selection, anchor)?)])
}

fn turn_trace(db: &Connection, thread_id: &str, turn_id: &str) -> Outcome<String> {
    let sql = query("agentHistoryQueries.turnTrace", &[]);
    let text: Option<String> =
        db.prepare_cached(&sql)?.query_row(params![thread_id, turn_id], |row| row.get("trace")).optional()?;
    Ok(text.filter(|trace| is_turn_trace(Json::of(trace))).unwrap_or_else(|| "null".to_string()))
}

pub fn run(db: &Connection, name: &str, args: &Args) -> Outcome<String> {
    match name {
        "read" => read(db, args.text(0)?, args.text(1)?, &args.parse(2)?),
        "turnTrace" => turn_trace(db, args.text(0)?, args.text(1)?),
        _ => Err(Failure::unknown(name)),
    }
}
