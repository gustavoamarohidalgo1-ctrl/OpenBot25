use crate::js_text::{input_fields, list_field, optional_text, reply, text_field};
use serde_json::{Map, Value, json};
use std::collections::HashSet;

type Fields = Map<String, Value>;

const ACTIVE_ASSIGNMENT_STATES: [&str; 3] = ["starting", "running", "queued"];
const FINISHED_TASK_STATES: [&str; 2] = ["completed", "cancelled"];
const STOPPED_TASK_STATES: [&str; 2] = ["paused", "failed"];

fn row(value: &Value) -> Result<&Fields, String> {
    value
        .as_object()
        .ok_or_else(|| "invalidField:row".to_string())
}

fn rows<'a>(input: &'a Fields, key: &str) -> Result<Vec<&'a Fields>, String> {
    list_field(input, key)?.iter().map(row).collect()
}

fn text_list<'a>(input: &'a Fields, key: &str) -> Result<Vec<&'a str>, String> {
    list_field(input, key)?
        .iter()
        .map(|item| item.as_str().ok_or_else(|| format!("invalidField:{key}")))
        .collect()
}

fn filled_text<'a>(input: &'a Fields, key: &str) -> Result<Option<&'a str>, String> {
    Ok(optional_text(input, key)?.filter(|text| !text.is_empty()))
}

fn is_active_assignment(assignment: &Fields) -> Result<bool, String> {
    Ok(ACTIVE_ASSIGNMENT_STATES.contains(&text_field(assignment, "state")?))
}

fn is_finished_task(task: &Fields) -> Result<bool, String> {
    Ok(FINISHED_TASK_STATES.contains(&text_field(task, "state")?))
}

fn unfinished_family(tasks: &[&Fields], root_id: &str) -> Result<Vec<usize>, String> {
    let mut family = HashSet::from([root_id]);
    loop {
        let known = family.len();
        for task in tasks {
            if let Some(parent) = optional_text(task, "parentTaskId")?
                && family.contains(parent)
            {
                family.insert(text_field(task, "id")?);
            }
        }
        if family.len() == known {
            break;
        }
    }
    let mut positions = Vec::new();
    for (position, task) in tasks.iter().enumerate() {
        if family.contains(text_field(task, "id")?) && !is_finished_task(task)? {
            positions.push(position);
        }
    }
    Ok(positions)
}

fn task_command(input: &Fields) -> Result<Value, String> {
    let tasks = rows(input, "tasks")?;
    let task_id = text_field(input, "taskId")?;
    let refused = |reason: &str| Ok(json!({ "refusal": reason }));
    let Some(position) = tasks
        .iter()
        .position(|task| task.get("id").and_then(Value::as_str) == Some(task_id))
    else {
        return refused("notFound");
    };
    let task = tasks[position];
    if is_finished_task(task)? {
        return refused("complete");
    }
    match text_field(input, "type")? {
        "cancel" => {
            if !STOPPED_TASK_STATES.contains(&text_field(task, "state")?) {
                return refused("notStopped");
            }
            let family = unfinished_family(&tasks, text_field(task, "rootTaskId")?)?;
            Ok(json!({ "refusal": null, "action": "cancel", "family": family }))
        }
        "reassign" => match filled_text(input, "recipientAgentId")? {
            None => refused("selectAgent"),
            Some(_) => Ok(json!({ "refusal": null, "action": "reassign" })),
        },
        _ => Ok(json!({ "refusal": null, "action": "transition" })),
    }
}

fn active_assignments(input: &Fields) -> Result<Value, String> {
    let agent_id = optional_text(input, "agentId")?;
    let mut positions = Vec::new();
    for (position, assignment) in rows(input, "assignments")?.into_iter().enumerate() {
        let of_agent = agent_id.is_none() || optional_text(assignment, "agentId")? == agent_id;
        if of_agent && is_active_assignment(assignment)? {
            positions.push(position);
        }
    }
    Ok(json!(positions))
}

fn unconfirmed_starts(input: &Fields) -> Result<Value, String> {
    let task_ids: HashSet<&str> = text_list(input, "taskIds")?.into_iter().collect();
    let mut delivery_ids = Vec::new();
    for assignment in rows(input, "assignments")? {
        let Some(delivery_id) = filled_text(assignment, "deliveryId")? else {
            continue;
        };
        if filled_text(assignment, "turnId")?.is_none()
            && is_active_assignment(assignment)?
            && task_ids.contains(text_field(assignment, "taskId")?)
        {
            delivery_ids.push(delivery_id);
        }
    }
    Ok(json!(delivery_ids))
}

fn run_status_of_delivery(status: &str, error: Option<&str>) -> Result<&'static str, String> {
    Ok(match status {
        "queued" | "starting" => "queued",
        "running" => "running",
        "completed" if error.is_none() => "succeeded",
        "completed" | "failed" => "failed",
        "interrupted" => "interrupted",
        "cancelled" => "cancelled",
        _ => return Err("invalidField:deliveryStatus".to_string()),
    })
}

fn failed_run_reason<'a>(
    delivery_error: Option<&'a str>,
    run_status: &str,
    run_error: Option<&'a str>,
    no_reason: &'a str,
) -> Option<&'a str> {
    match delivery_error.filter(|error| !error.trim().is_empty()) {
        Some(error) => Some(error),
        None if run_status == "failed" => run_error,
        None => Some(no_reason),
    }
}

fn routine_delivery(input: &Fields) -> Result<Value, String> {
    let run_status = text_field(input, "runStatus")?;
    let run_error = optional_text(input, "runError")?;
    let delivery_status = text_field(input, "deliveryStatus")?;
    let delivery_error = optional_text(input, "deliveryError")?;
    let unchanged = Ok(json!({ "action": "none" }));
    if run_status == "cancelled" {
        return unchanged;
    }
    let status = run_status_of_delivery(delivery_status, delivery_error)?;
    if run_status == "needs-attention" && matches!(delivery_status, "starting" | "running") {
        return unchanged;
    }
    let error = if status == "failed" {
        failed_run_reason(
            delivery_error,
            run_status,
            run_error,
            text_field(input, "noReason")?,
        )
    } else {
        delivery_error
    };
    if run_status == status && run_error == error {
        return unchanged;
    }
    let action = if status == "queued" {
        "requeue"
    } else {
        "record"
    };
    Ok(json!({ "action": action, "status": status, "error": error }))
}

fn open_tasks(input: &Fields) -> Result<Value, String> {
    let open: Vec<bool> = rows(input, "tasks")?
        .into_iter()
        .map(|task| task.get("closedAt") == Some(&Value::Null))
        .collect();
    Ok(json!(open))
}

fn inherited_model(input: &Fields) -> Result<Value, String> {
    let provider = text_field(input, "provider")?;
    let model_id = optional_text(input, "model")?;
    let mut provider_listed = false;
    for (position, model) in rows(input, "listed")?.into_iter().enumerate() {
        if text_field(model, "provider")? != provider {
            continue;
        }
        provider_listed = true;
        if model_id.is_some() && optional_text(model, "id")? == model_id {
            return Ok(json!({ "refused": false, "position": position }));
        }
    }
    let refused = provider == "acp" || !provider_listed;
    Ok(json!({ "refused": refused, "position": null }))
}

pub fn run(request: Value) -> Result<Value, String> {
    let input = input_fields(&request)?;
    let value = match request.get("op").and_then(Value::as_str).unwrap_or("") {
        "coordinationRules.taskCommand" => task_command(input)?,
        "coordinationRules.activeAssignments" => active_assignments(input)?,
        "coordinationRules.unconfirmedStarts" => unconfirmed_starts(input)?,
        "coordinationRules.routineDelivery" => routine_delivery(input)?,
        "coordinationRules.openTasks" => open_tasks(input)?,
        "coordinationRules.inheritedModel" => inherited_model(input)?,
        _ => return Err("unknownOperation".to_string()),
    };
    Ok(reply(value))
}
