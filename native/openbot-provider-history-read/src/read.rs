use openbot_provider_history_store::{bounded_limit, page};
use openbot_sql::query_json;
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurnCursor {
    started_at: Option<f64>,
    turn_id: String,
}

#[derive(Default, Deserialize)]
pub struct TurnPage {
    after: Option<TurnCursor>,
    limit: Option<f64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemPage {
    session_id: String,
    turn_id: String,
    after_index: Option<f64>,
    pending_only: Option<bool>,
    limit: Option<f64>,
}

fn unavailable(_: String) -> String {
    "Native operation is unavailable.".to_string()
}

pub fn turns(connection: &Connection, session_id: &str, request: &TurnPage) -> Result<Value, String> {
    let mut parameters = vec![json!(session_id)];
    let predicate = match &request.after {
        None => "",
        Some(TurnCursor { started_at: None, turn_id }) => {
            parameters.push(json!(turn_id));
            " AND turn_started_at IS NULL AND turn_id < ?"
        }
        Some(TurnCursor { started_at, turn_id }) => {
            parameters.extend([json!(started_at), json!(started_at), json!(turn_id)]);
            " AND (turn_started_at IS NULL OR turn_started_at < ? OR (turn_started_at = ? AND turn_id < ?))"
        }
    };
    let limit = bounded_limit(request.limit);
    parameters.push(json!(limit as i64));
    let sql = format!(
        "SELECT session_id, turn_id, turn_status, turn_started_at, complete, imported, updated_at FROM provider_history_turns WHERE session_id = ?{predicate} ORDER BY CASE WHEN turn_started_at IS NULL THEN 1 ELSE 0 END, turn_started_at DESC, turn_id DESC LIMIT ?"
    );
    page::turns(&query_json(connection, &sql, &parameters)?, Some(limit)).map_err(unavailable)
}

pub fn items(connection: &Connection, request: &ItemPage) -> Result<Value, String> {
    let pending = if request.pending_only == Some(true) { " AND imported = 0" } else { "" };
    let sql = format!(
        "SELECT session_id, turn_id, item_key, item_index, item_json, imported, updated_at FROM provider_history_staging WHERE session_id = ? AND turn_id = ? AND item_index > ?{pending} ORDER BY turn_id, item_index, item_key LIMIT ?"
    );
    let parameters = [
        json!(request.session_id),
        json!(request.turn_id),
        json!(request.after_index.unwrap_or(-1.0)),
        json!(bounded_limit(request.limit) as i64),
    ];
    let mut page = page::items(&query_json(connection, &sql, &parameters)?).map_err(unavailable)?;
    Ok(page["items"].take())
}
