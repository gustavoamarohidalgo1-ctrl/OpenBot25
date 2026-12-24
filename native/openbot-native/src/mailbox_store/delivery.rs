use super::invalid;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase")]
enum Action<'a> {
    Start,
    Run { turn_id: &'a str },
    Terminal { status: &'a str },
    Steer { turn_id: &'a str },
    RestoreSteer { turn_id: &'a str },
    MoveSteer { agent_id: &'a str },
    Fallback { value: &'a str },
    Restore,
    Retry,
    Refused { finished: bool },
    Restart { routine_retry: bool },
    Plan { turn_id: &'a str },
    Recover,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Source<'a> {
    sender: &'a str,
    reply: bool,
    expects_reply: Option<bool>,
    channel: bool,
    restarted: bool,
}

impl Source<'_> {
    fn permits_retry(&self, routine: bool) -> bool {
        !self.restarted && if routine {
            self.sender == "routine"
        } else {
            self.sender == "agent" && self.reply && self.expects_reply == Some(false) && !self.channel
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Request<'a> {
    #[serde(borrow)]
    action: Action<'a>,
    id: &'a str,
    status: &'a str,
    recipient: &'a str,
    turn_id: Option<&'a str>,
    steered: bool,
    now: Option<&'a str>,
    answered: bool,
    source: Option<Source<'a>>,
    #[serde(borrow)]
    plan_turns: Option<Vec<&'a str>>,
    #[serde(borrow)]
    previous_turns: Option<Vec<&'a str>>,
}

fn append_turn<'a>(turns: Vec<&'a str>, added: &'a str) -> Vec<&'a str> {
    let mut seen = HashSet::new();
    turns.into_iter().chain([added]).filter(|turn| seen.insert(*turn)).collect()
}

pub(super) fn transition(value: &Value) -> Result<Value, String> {
    let row = Request::deserialize(value).map_err(|_| invalid())?;
    let working = matches!(row.status, "starting" | "running");
    let can_steer = !matches!(row.status, "queued" | "cancelled");
    let queued = || json!({"status":"queued", "turnId":null, "error":null});
    let mut result = json!({});
    let patch = match row.action {
        Action::Start if row.status == "queued" => json!({"status":"starting","error":null}),
        Action::Run { turn_id } if working => {
            let mut patch = json!({"status":"running","turnId":turn_id,"error":null});
            if let Some(turns) = row.previous_turns {
                result["previousTurns"] = json!(append_turn(turns, turn_id));
            }
            if let Some(turns) = row.plan_turns {
                patch["planContinuation"] = json!({"turnIds":append_turn(turns, turn_id)});
            }
            patch
        }
        Action::Terminal { status } if working => {
            if !matches!(status, "completed" | "interrupted" | "failed") {
                return Err(invalid());
            }
            let answered = status != "completed" && row.answered;
            result["reportError"] = json!(!answered);
            json!({"status": if answered { "completed" } else { status }, "error":null})
        }
        Action::Steer { turn_id } if row.status == "queued" => {
            let now = row.now.ok_or_else(invalid)?;
            json!({"status":"starting","turnId":turn_id,"steeredAt":now,"error":null})
        }
        Action::RestoreSteer { turn_id } if (working || (row.steered && row.status == "completed"))
            && row.turn_id == Some(turn_id) => queued(),
        Action::MoveSteer { agent_id } if can_steer && row.recipient == agent_id && row.steered
            && row.turn_id.is_some_and(|turn| turn != row.id) => json!({"turnId": row.id}),
        Action::Fallback { value } if row.status == "queued" => json!({"steerFallback":value}),
        Action::Restore if row.status == "starting" => queued(),
        Action::Retry if row.status == "failed" => queued(),
        Action::Refused { finished } if (finished && row.status == "completed") || (!finished && working) => queued(),
        Action::Restart { routine_retry } if working && row.source.is_some_and(|source| source.permits_retry(routine_retry)) => {
            result["rememberTurn"] = json!(row.status == "running" && row.turn_id.is_some_and(|turn| !turn.is_empty()));
            queued()
        }
        Action::Plan { turn_id } if working => {
            let mut patch = queued();
            patch["planContinuation"] = json!({"turnIds":append_turn(row.plan_turns.unwrap_or_default(), turn_id),"queued":true});
            patch
        }
        Action::Recover if working => {
            result["reportError"] = json!(true);
            json!({"status":"interrupted","error":null})
        }
        _ => Value::Null,
    };
    result["patch"] = patch;
    Ok(result)
}
