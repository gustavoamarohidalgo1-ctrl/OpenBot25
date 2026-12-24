use crate::catalog::{mutation, query};
use crate::clock::{now_iso, uuid};
use crate::failure::{Failure, Outcome};
use crate::js_json::columns;
use crate::orchestration::{Event, dispatch};
use rusqlite::{Connection, Row};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderSession {
    pub id: String,
    pub thread_id: String,
    pub provider: String,
    pub external_session_id: String,
    pub model: String,
    pub effort: String,
    pub state: String,
    pub created_at: String,
    pub updated_at: String,
    pub resume_cursor: Option<String>,
}

impl ProviderSession {
    pub fn from_row(row: &Row) -> rusqlite::Result<ProviderSession> {
        Ok(ProviderSession {
            id: row.get("id")?,
            thread_id: row.get("thread_id")?,
            provider: row.get("provider")?,
            external_session_id: row.get("external_session_id")?,
            model: row.get("model")?,
            effort: row.get("effort")?,
            state: row.get("state")?,
            created_at: row.get("created_at")?,
            updated_at: row.get("updated_at")?,
            resume_cursor: row.get("resume_cursor")?,
        })
    }

    pub fn has_known_state(&self) -> bool {
        matches!(self.state.as_str(), "active" | "inactive" | "failed")
    }

    pub fn checked(self) -> Outcome<ProviderSession> {
        if self.has_known_state() { Ok(self) } else { Err(Failure::message("Native operation is unavailable.")) }
    }

    pub fn insert(&self, db: &Connection, name: &str, sequence: i64) -> Outcome<()> {
        db.prepare_cached(&mutation(name, &[]))?.execute(columns![
            self.id,
            self.thread_id,
            self.provider,
            self.external_session_id,
            self.model,
            self.effort,
            self.state,
            self.created_at,
            self.updated_at,
            self.resume_cursor,
            sequence,
        ])?;
        Ok(())
    }
}

#[derive(Serialize)]
pub struct Listed {
    pub sessions: Vec<ProviderSession>,
    unknown: Vec<String>,
}

pub fn list(db: &Connection, thread: &str, providers: &[impl AsRef<str>]) -> Outcome<Listed> {
    let mut listed = Listed { sessions: Vec::new(), unknown: Vec::new() };
    let mut statement = db.prepare_cached(&query("providerSessions.listProviderSessions", &[]))?;
    for session in statement.query_map([thread], ProviderSession::from_row)? {
        let session = session?;
        if providers.iter().any(|provider| provider.as_ref() == session.provider) {
            listed.sessions.push(session.checked()?);
        } else {
            listed.unknown.push(session.id);
        }
    }
    Ok(listed)
}

fn thread_event<'a>(thread: &'a str, event_type: &str, payload: Value) -> Event<'a> {
    Event {
        aggregate_type: "thread",
        aggregate_id: thread,
        event_type: event_type.to_string(),
        occurred_at: None,
        payload,
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BindInput {
    thread_id: String,
    provider: String,
    external_session_id: String,
    model: String,
    effort: String,
    resume_cursor: Option<String>,
}

pub fn bind(db: &Connection, input: BindInput) -> Outcome<ProviderSession> {
    let now = now_iso();
    let command = format!("provider-session:bind:{}:{}:{}", input.thread_id, input.provider, input.external_session_id);
    let session = ProviderSession {
        id: uuid(),
        resume_cursor: Some(input.resume_cursor.unwrap_or_else(|| input.external_session_id.clone())),
        thread_id: input.thread_id,
        provider: input.provider,
        external_session_id: input.external_session_id,
        model: input.model,
        effort: input.effort,
        state: "active".to_string(),
        created_at: now.clone(),
        updated_at: now.clone(),
    };
    let thread = session.thread_id.as_str();
    let event = thread_event(thread, "provider-session.bound", serde_json::to_value(&session)?);
    dispatch(db, &command, &[event], |db, sequences| {
        db.prepare_cached(&mutation("providerSessions.updateProviderSessions", &[]))?.execute(columns![now, thread])?;
        session.insert(db, "providerSessions.insertProviderSessions", first(sequences))?;
        Ok(session.clone())
    })
}

fn first(sequences: &[i64]) -> i64 {
    sequences.first().copied().unwrap_or(0)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeactivateInput {
    thread_id: String,
    providers: Vec<String>,
}

pub fn deactivate(db: &Connection, input: &DeactivateInput) -> Outcome<()> {
    let thread = input.thread_id.as_str();
    let sessions = list(db, thread, &input.providers)?.sessions;
    let ids: Vec<String> =
        sessions.into_iter().filter(|session| session.state == "active").map(|session| session.id).collect();
    if ids.is_empty() {
        return Ok(());
    }
    let event = thread_event(thread, "provider-session.deactivated", json!({ "sessionIds": ids }));
    let command = format!("provider-session:deactivate:{thread}:{}", uuid());
    dispatch(db, &command, &[event], |db, sequences| {
        let sql = mutation("providerSessions.updateProviderSessionsForDeactivateProviderSessions", &[]);
        db.prepare_cached(&sql)?.execute(columns![now_iso(), first(sequences), thread])?;
        Ok(Value::Null)
    })?;
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigInput {
    session_id: String,
    thread_id: String,
    model: String,
    effort: String,
    command_id: String,
}

pub fn configure(db: &Connection, input: &ConfigInput) -> Outcome<()> {
    let ConfigInput { session_id: session, thread_id: thread, model, effort, command_id: command } = input;
    let payload = json!({ "sessionId": session, "model": model, "effort": effort });
    dispatch(db, command, &[thread_event(thread, "provider-session.config-updated", payload)], |db, sequences| {
        let sql = mutation("providerSessions.updateProviderSessionsForUpdateProviderSessionConfig", &[]);
        db.prepare_cached(&sql)?.execute(columns![model, effort, now_iso(), first(sequences), session])?;
        Ok(Value::Null)
    })?;
    Ok(())
}
