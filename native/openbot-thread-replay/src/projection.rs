use super::{field_str, invalid};
use serde_json::{Value, json};
use std::collections::HashMap;

struct Session<'a> {
    id: &'a str,
    source: usize,
    sequence: i64,
    state: &'a str,
    model: &'a str,
    effort: &'a str,
}

#[derive(Default)]
struct Projection<'a> {
    sessions: Vec<Session<'a>>,
    positions: HashMap<&'a str, usize>,
    current: Option<usize>,
    turn_sessions: HashMap<&'a str, Option<&'a str>>,
}

fn items<'a>(value: &'a Value, key: &str) -> Result<&'a [Value], String> {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(invalid)
}

fn sequence(event: &Value) -> Result<i64, String> {
    event
        .get("sequence")
        .and_then(Value::as_i64)
        .ok_or_else(invalid)
}

impl<'a> Projection<'a> {
    fn apply(&mut self, event: &'a Value) -> Result<(), String> {
        match field_str(event, "kind") {
            Some("bind") => {
                let id = field_str(event, "id").ok_or_else(invalid)?;
                let session = Session {
                    id,
                    source: event
                        .get("source")
                        .and_then(Value::as_u64)
                        .and_then(|n| usize::try_from(n).ok())
                        .ok_or_else(invalid)?,
                    sequence: sequence(event)?,
                    state: field_str(event, "state").ok_or_else(invalid)?,
                    model: field_str(event, "model").ok_or_else(invalid)?,
                    effort: field_str(event, "effort").ok_or_else(invalid)?,
                };
                if let Some(index) = self.current {
                    self.sessions[index].state = "inactive";
                }
                let index = *self.positions.entry(id).or_insert(self.sessions.len());
                if index == self.sessions.len() {
                    self.sessions.push(session);
                } else {
                    self.sessions[index] = session;
                }
                self.current = Some(index);
            }
            Some("deactivate") => {
                for id in items(event, "ids")?.iter().filter_map(Value::as_str) {
                    if let Some(&index) = self.positions.get(id) {
                        self.sessions[index].state = "inactive";
                    }
                }
            }
            Some("configure") => {
                if let Some(&index) = field_str(event, "id").and_then(|id| self.positions.get(id)) {
                    let session = &mut self.sessions[index];
                    session.model = field_str(event, "model").unwrap_or(session.model);
                    session.effort = field_str(event, "effort").unwrap_or(session.effort);
                    session.sequence = sequence(event)?;
                }
            }
            Some("snapshot") => {
                for pair in items(event, "bindings")? {
                    let id = pair.get(0).and_then(Value::as_str).ok_or_else(invalid)?;
                    let session = match pair.get(1) {
                        Some(Value::Null) => None,
                        Some(Value::String(value)) => Some(value.as_str()),
                        _ => return Err(invalid()),
                    };
                    self.turn_sessions.insert(id, session);
                }
                if let Some(id) = field_str(event, "activeTurnId").filter(|s| !s.is_empty()) {
                    let active = self
                        .current
                        .map(|index| &self.sessions[index])
                        .filter(|session| session.state == "active");
                    self.turn_sessions
                        .entry(id)
                        .or_insert(active.map(|session| session.id));
                }
            }
            _ => return Err(invalid()),
        }
        Ok(())
    }
}

struct Turn<'a> {
    id: &'a str,
    first: usize,
    last: usize,
    status: &'static str,
}

fn turns<'a>(messages: &'a [Value], active: Option<&str>) -> Vec<Turn<'a>> {
    let mut turns = Vec::new();
    let mut positions = HashMap::new();
    for (index, message) in messages.iter().enumerate() {
        let Some(id) = field_str(message, "turnId").filter(|s| !s.is_empty()) else {
            continue;
        };
        let position = *positions.entry(id).or_insert_with(|| {
            turns.push(Turn {
                id,
                first: index,
                last: index,
                status: if active == Some(id) {
                    "running"
                } else {
                    "completed"
                },
            });
            turns.len() - 1
        });
        let turn = &mut turns[position];
        turn.last = index;
        turn.status = match (turn.status, field_str(message, "status")) {
            ("running", _) => "running",
            (_, Some("failed")) => "failed",
            ("completed", Some("interrupted")) => "interrupted",
            (previous, _) => previous,
        };
    }
    turns
}

pub(super) fn plan_snapshot(request: &Value) -> Result<Value, String> {
    let latest = request
        .get("latest")
        .and_then(Value::as_object)
        .ok_or_else(invalid)?;
    let messages = latest
        .get("messages")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let active = latest.get("activeTurnId").cloned().unwrap_or(Value::Null);
    let mut synthetic = serde_json::Map::new();
    synthetic.insert(
        "events".to_string(),
        Value::Array(items(request, "events")?.to_vec()),
    );
    synthetic.insert("messages".to_string(), Value::Array(messages.to_vec()));
    synthetic.insert("activeTurnId".to_string(), active);
    plan(&Value::Object(synthetic))
}

pub(super) fn plan(request: &Value) -> Result<Value, String> {
    let mut projection = Projection::default();
    for event in items(request, "events")? {
        projection.apply(event)?;
    }
    let sessions = projection
        .sessions
        .iter()
        .map(|session| {
            json!({
                "source": session.source,
                "sequence": session.sequence,
                "state": session.state,
                "model": session.model,
                "effort": session.effort
            })
        })
        .collect();
    let grouped = turns(
        items(request, "messages")?,
        field_str(request, "activeTurnId"),
    );
    let turns = grouped
        .iter()
        .map(|turn| {
            json!({
                "first": turn.first,
                "last": turn.last,
                "status": turn.status,
                "providerSessionId": projection.turn_sessions.get(turn.id).copied().flatten()
            })
        })
        .collect();
    let mut result = serde_json::Map::new();
    result.insert("sessions".into(), Value::Array(sessions));
    result.insert("turns".into(), Value::Array(turns));
    Ok(Value::Object(result))
}
