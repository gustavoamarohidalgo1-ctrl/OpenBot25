use indexmap::IndexMap;
use serde_json::{Map, Value, json};
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, MutexGuard};

static INSTANCES: LazyLock<Mutex<HashMap<u64, TasksState>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_INSTANCE: AtomicU64 = AtomicU64::new(1);

fn instances() -> Result<MutexGuard<'static, HashMap<u64, TasksState>>, String> {
    INSTANCES.lock().map_err(|_| "internal".to_string())
}

fn invalid() -> String {
    "invalidRequest".to_string()
}

fn value_result(value: Value) -> Result<Value, String> {
    let mut result = Map::new();
    result.insert("value".to_string(), value);
    Ok(Value::Object(result))
}

fn object(value: &Value) -> Result<&Map<String, Value>, String> {
    value.as_object().ok_or_else(invalid)
}

fn text_field<'a>(input: &'a Map<String, Value>, key: &str) -> Result<&'a str, String> {
    input.get(key).and_then(Value::as_str).ok_or_else(invalid)
}

struct TasksState {
    progress: IndexMap<String, String>,
    stopped_turns: IndexMap<String, String>,
    user_stops: IndexMap<String, String>,
    pending_reports: IndexMap<String, i64>,
}

impl TasksState {
    fn new() -> Self {
        Self {
            progress: IndexMap::new(),
            stopped_turns: IndexMap::new(),
            user_stops: IndexMap::new(),
            pending_reports: IndexMap::new(),
        }
    }
}

fn started_task(task: &Value) -> bool {
    task["origin"] == "agent" && task["routineId"].is_null() && task["branch"].is_null()
}

fn turn_completed(state: &mut TasksState, input: &Map<String, Value>) -> Result<Value, String> {
    let task = input.get("task").ok_or_else(invalid)?;
    let id = text_field(object(task)?, "taskId")?;
    let turn = text_field(input, "turnId")?;
    let flag = |key: &str| input.get(key).and_then(Value::as_bool).unwrap_or(false);
    let announced = !flag("quiet") && !flag("continues");
    let stopped = state.stopped_turns.get(id).map(String::as_str) == Some(turn);
    let reports = announced && started_task(task) && task["closedAt"].is_null()
        && (!flag("user") || flag("held"))
        && !flag("waiting")
        && (!stopped || state.user_stops.get(id).map(String::as_str) == Some(turn));
    let outcome = match text_field(input, "status")? {
        "completed" => "completed",
        "failed" => "failed",
        _ => "interrupted",
    };
    state.progress.shift_remove(id);
    Ok(json!({"announced":announced,"reports":reports,"outcome":outcome}))
}

fn report_state(state: &TasksState, input: &Map<String, Value>) -> Result<Value, String> {
    let task = input.get("task").ok_or_else(invalid)?;
    if !started_task(task) {
        return Ok(Value::Null);
    }
    let id = text_field(object(task)?, "taskId")?;
    let limit = input.get("limit").and_then(Value::as_u64).ok_or_else(invalid)? as usize;
    let running: Vec<_> = input.get("open").and_then(Value::as_array).ok_or_else(invalid)?
        .iter()
        .filter(|other| other["taskId"] != id && started_task(other) && other["finished"].as_bool() == Some(false))
        .take(limit)
        .map(|other| json!({"taskId":other["taskId"],"title":other["title"]}))
        .collect();
    let outcome = if task["outcome"] == "interrupted" && state.user_stops.contains_key(id) {
        Value::from("stopped")
    } else {
        task["outcome"].clone()
    };
    Ok(json!({"taskId":id,"title":task["title"],"outcome":outcome,"closed":!task["closedAt"].is_null(),"stillRunning":running}))
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = object(&request)?;
    let op = text_field(input, "op")?;
    if op == "agentTasks.create" {
        let instance = NEXT_INSTANCE.fetch_add(1, Ordering::Relaxed);
        instances()?.insert(instance, TasksState::new());
        return value_result(json!({ "instance": instance }));
    }
    if op == "agentTasks.drop" {
        let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
        instances()?.remove(&instance);
        return value_result(Value::Null);
    }
    let instance = input.get("instance").and_then(Value::as_u64).ok_or_else(invalid)?;
    let mut guard = instances()?;
    let state = guard.get_mut(&instance).ok_or_else(invalid)?;
    let value = match op {
        "agentTasks.turnCompleted" => turn_completed(state, input)?,
        "agentTasks.reportState" => report_state(state, input)?,
        "agentTasks.progressSet" => {
            state.progress.insert(
                text_field(input, "taskId")?.to_string(),
                text_field(input, "detail")?.to_string(),
            );
            Value::Null
        }
        "agentTasks.progressDelete" => {
            state.progress.shift_remove(text_field(input, "taskId")?);
            Value::Null
        }
        "agentTasks.progressGet" => state
            .progress
            .get(text_field(input, "taskId")?)
            .map_or(Value::Null, |detail| Value::String(detail.clone())),
        "agentTasks.turnStarted" => {
            let task_id = text_field(input, "taskId")?;
            let turn_id = text_field(input, "turnId")?;
            state.progress.shift_remove(task_id);
            if state.user_stops.get(task_id).map(String::as_str) != Some(turn_id) {
                state.user_stops.shift_remove(task_id);
            }
            Value::Null
        }
        "agentTasks.markStopped" => {
            let task_id = text_field(input, "taskId")?.to_string();
            let turn_id = text_field(input, "turnId")?.to_string();
            let by_user = input.get("byUser").and_then(Value::as_bool).ok_or_else(invalid)?;
            state.stopped_turns.insert(task_id.clone(), turn_id.clone());
            if by_user {
                state.user_stops.insert(task_id, turn_id);
            } else {
                state.user_stops.shift_remove(&task_id);
            }
            Value::Null
        }
        "agentTasks.stoppedTurnGet" => state
            .stopped_turns
            .get(text_field(input, "taskId")?)
            .map_or(Value::Null, |turn_id| Value::String(turn_id.clone())),
        "agentTasks.userStopHas" => Value::Bool(
            state.user_stops.contains_key(text_field(input, "taskId")?),
        ),
        "agentTasks.userStopMatches" => {
            let task_id = text_field(input, "taskId")?;
            let turn_id = text_field(input, "turnId")?;
            Value::Bool(state.user_stops.get(task_id).map(String::as_str) == Some(turn_id))
        }
        "agentTasks.forgetTask" => {
            let task_id = text_field(input, "taskId")?;
            state.progress.shift_remove(task_id);
            state.stopped_turns.shift_remove(task_id);
            state.user_stops.shift_remove(task_id);
            Value::Null
        }
        "agentTasks.reportingHas" => Value::Bool(
            state.pending_reports.contains_key(text_field(input, "taskId")?),
        ),
        "agentTasks.pendingReportBegin" => {
            let task_id = text_field(input, "taskId")?.to_string();
            let count = state.pending_reports.get(&task_id).copied().unwrap_or(0) + 1;
            state.pending_reports.insert(task_id, count);
            Value::Null
        }
        "agentTasks.pendingReportEnd" => {
            let task_id = text_field(input, "taskId")?;
            let left = state.pending_reports.get(task_id).copied().unwrap_or(1) - 1;
            if left > 0 {
                state.pending_reports.insert(task_id.to_string(), left);
            } else {
                state.pending_reports.shift_remove(task_id);
            }
            Value::Null
        }
        "agentTasks.pendingReportCount" => state
            .pending_reports
            .get(text_field(input, "taskId")?)
            .map_or(Value::Null, |count| Value::from(*count)),
        _ => return Err(invalid()),
    };
    value_result(value)
}
