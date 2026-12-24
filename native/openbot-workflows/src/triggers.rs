use crate::support::{count, flag, invalid, object, opt_text, text};
use serde_json::{Value, json};
use std::collections::HashSet;

const GRAPH_EVENTS: [&str; 12] = [
    "issue.opened",
    "issue.closed",
    "issue.labeled",
    "pr.opened",
    "pr.updated",
    "pr.reviewRequested",
    "pr.reviewSubmitted",
    "pr.checksFailed",
    "pr.merged",
    "comment",
    "mention",
    "assigned",
];

fn string_array(object: &serde_json::Map<String, Value>, key: &str) -> Result<Vec<String>, String> {
    let values = object
        .get(key)
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    values
        .iter()
        .map(|value| value.as_str().map(str::to_string).ok_or_else(invalid))
        .collect()
}

pub fn webhook_precheck(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let valid = flag(object, "detailPresent")
        && flag(object, "triggerPresent")
        && opt_text(object, "triggerKind") == Some("trigger")
        && opt_text(object, "triggerField") == Some("webhook");
    if !valid {
        return Ok(json!({"kind": "gone"}));
    }
    if flag(object, "duplicate") {
        return Ok(json!({"kind": "duplicate"}));
    }
    Ok(json!({"kind": "proceed"}))
}

pub fn webhook_paused_plan(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    if flag(object, "paused") {
        return Ok(json!({"kind": "ignored", "reason": "refused"}));
    }
    Ok(json!({"kind": "proceed"}))
}

pub fn webhook_answer_plan(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    if count(object, "problemCount")? > 0 {
        return Ok(json!({"kind": "badAnswer"}));
    }
    Ok(json!({"kind": "proceed"}))
}

pub fn webhook_gate(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    if count(object, "payloadLength")? > count(object, "limit")? {
        return Ok(json!({"kind": "tooLarge"}));
    }
    if flag(object, "openRun") {
        return Ok(json!({"kind": "busy"}));
    }
    Ok(json!({"kind": "proceed"}))
}

pub fn webhook_start_plan(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    match text(object, "outcome")? {
        "failureNonStore" => Ok(json!({"kind": "propagate"})),
        "failureStore" => Ok(json!({"kind": "ignored", "reason": "refused"})),
        "successNotCreated" => Ok(json!({"kind": "duplicate"})),
        "successCreated" => Ok(json!({"kind": "started"})),
        _ => Err(invalid()),
    }
}

pub fn start_scheduled_precheck(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let valid = flag(object, "detailPresent")
        && flag(object, "triggerPresent")
        && opt_text(object, "triggerKind") == Some("trigger")
        && opt_text(object, "triggerField") == Some("schedule");
    if !valid || flag(object, "paused") {
        return Ok(json!({"kind": "stop"}));
    }
    if flag(object, "occurrencePresent") && !flag(object, "triggerMatches") {
        return Ok(json!({"kind": "stop"}));
    }
    if flag(object, "openRun") {
        return Ok(json!({"kind": "stop"}));
    }
    let node_id = text(object, "nodeId")?;
    let scheduled_for = text(object, "scheduledFor")?;
    Ok(json!({
        "kind": "proceed",
        "idempotencyKey": format!("workflow:{node_id}:{scheduled_for}"),
    }))
}

pub fn mention_trigger_selection(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let workflows = object
        .get("workflows")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut selected: Vec<Value> = Vec::new();
    for workflow in workflows {
        let Some(workflow) = workflow.as_object() else {
            continue;
        };
        if flag(workflow, "paused") || flag(workflow, "needsNewerApp") {
            continue;
        }
        let workflow_id = text(workflow, "workflowId")?;
        let nodes = workflow
            .get("nodes")
            .and_then(Value::as_array)
            .ok_or_else(invalid)?;
        for node in nodes {
            let Some(node) = node.as_object() else {
                continue;
            };
            if flag(node, "matches") {
                selected.push(json!({
                    "workflowId": workflow_id,
                    "nodeId": text(node, "id")?,
                }));
            }
        }
    }
    Ok(Value::Array(selected))
}

pub fn mention_open_plan(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    if flag(object, "sameMessage") {
        return Ok(json!({"kind": "started"}));
    }
    if count(object, "openCount")? > 0 {
        return Ok(json!({"kind": "skip"}));
    }
    Ok(json!({"kind": "start"}))
}

pub fn mention_result(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let result = if flag(object, "started") {
        "started"
    } else {
        "skipped"
    };
    Ok(Value::String(result.to_string()))
}

pub fn github_trigger_selection(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let workflows = object
        .get("workflows")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut selected: Vec<Value> = Vec::new();
    for workflow in workflows {
        let Some(workflow) = workflow.as_object() else {
            continue;
        };
        if flag(workflow, "paused") || flag(workflow, "needsNewerApp") {
            continue;
        }
        let workflow_id = text(workflow, "workflowId")?;
        let nodes = workflow
            .get("nodes")
            .and_then(Value::as_array)
            .ok_or_else(invalid)?;
        for node in nodes {
            let Some(node) = node.as_object() else {
                continue;
            };
            let event = opt_text(node, "event").unwrap_or("");
            if !GRAPH_EVENTS.contains(&event) {
                continue;
            }
            let repositories = string_array(node, "repositories")?;
            if repositories.is_empty() {
                continue;
            }
            selected.push(json!({
                "workflowId": workflow_id,
                "nodeId": text(node, "id")?,
                "event": event,
                "repositories": repositories,
            }));
        }
    }
    Ok(Value::Array(selected))
}

pub fn github_watched_repositories(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let triggers = object
        .get("triggers")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut seen: HashSet<String> = HashSet::new();
    let mut repositories: Vec<String> = Vec::new();
    for trigger in triggers {
        let Some(trigger) = trigger.as_object() else {
            continue;
        };
        for repository in string_array(trigger, "repositories")? {
            if seen.insert(repository.clone()) {
                repositories.push(repository);
            }
        }
    }
    Ok(json!(repositories))
}

pub fn github_chain_too_long(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let count = object
        .get("count")
        .and_then(Value::as_u64)
        .ok_or_else(invalid)?;
    Ok(json!(count >= 3))
}

pub fn github_start_waiting_policy(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let action = if flag(object, "runOpen") {
        "continue"
    } else if !flag(object, "detailPresent") || !flag(object, "triggerFound") || flag(object, "paused") {
        "refused"
    } else if flag(object, "causedByBot") && flag(object, "chainTooLong") {
        "chain"
    } else {
        "start"
    };
    Ok(Value::String(action.to_string()))
}

pub fn github_receive_policy(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    if flag(object, "hasDelivery") {
        return Ok(json!({"kind": "continue"}));
    }
    if flag(object, "filterRefuses") {
        return Ok(json!({"kind": "skip", "reason": "filter"}));
    }
    let caused_by_bot = flag(object, "causedByBot");
    if caused_by_bot && flag(object, "selfCaused") {
        return Ok(json!({"kind": "skip", "reason": "self"}));
    }
    if caused_by_bot && flag(object, "chainTooLong") {
        return Ok(json!({"kind": "skip", "reason": "chain"}));
    }
    if flag(object, "itemBusy") {
        return Ok(json!({"kind": "waiting"}));
    }
    if !flag(object, "detailPresent") {
        return Ok(json!({"kind": "skip", "reason": "refused"}));
    }
    Ok(json!({"kind": "start"}))
}

pub fn github_offline_plan(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let triggers = object
        .get("triggers")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    let mut deliveries: Vec<Value> = Vec::new();
    let mut workflow_ids: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();
    for trigger in triggers {
        let Some(trigger) = trigger.as_object() else {
            continue;
        };
        let workflow_id = text(trigger, "workflowId")?;
        deliveries.push(json!({
            "workflowId": workflow_id,
            "nodeId": text(trigger, "nodeId")?,
            "event": text(trigger, "event")?,
        }));
        if seen.insert(workflow_id.to_string()) {
            workflow_ids.push(workflow_id.to_string());
        }
    }
    Ok(json!({
        "deliveries": deliveries,
        "workflowIds": workflow_ids,
    }))
}

pub fn github_last_event_eligibility(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let eligible = flag(object, "triggerPresent")
        && count(object, "repositoriesCount")? > 0
        && opt_text(object, "event").is_some_and(|event| GRAPH_EVENTS.contains(&event));
    Ok(json!(eligible))
}

pub fn github_repository_matches(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let repository = text(object, "repository")?.to_lowercase();
    let matches = string_array(object, "repositories")?
        .iter()
        .any(|name| name.to_lowercase() == repository);
    Ok(json!(matches))
}

pub fn github_first_matching_fact(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let candidates = object
        .get("candidates")
        .and_then(Value::as_array)
        .ok_or_else(invalid)?;
    for (index, candidate) in candidates.iter().enumerate() {
        let Some(candidate) = candidate.as_object() else {
            continue;
        };
        if flag(candidate, "present")
            && flag(candidate, "matches")
            && !flag(candidate, "filterRefuses")
        {
            return Ok(json!(index));
        }
    }
    Ok(Value::Null)
}

pub fn github_choice_merge(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let choose_labels = flag(object, "chooseLabels");
    let choose_person = flag(object, "choosePerson");
    let labels = string_array(object, "labels")?;
    let people = string_array(object, "people")?;
    if (choose_labels || choose_person) && !flag(object, "chosenPresent") {
        return Ok(json!({
            "kind": "fail",
            "errorKey": "error.workflow.githubChoseNothing",
        }));
    }
    let chosen_labels = string_array(object, "chosenLabels")?;
    let chosen_people = string_array(object, "chosenPeople")?;
    Ok(json!({
        "kind": "ok",
        "labels": if choose_labels { chosen_labels } else { labels },
        "people": if choose_person { chosen_people } else { people },
    }))
}

pub fn github_start_failure(request: &Value) -> Result<Value, String> {
    let object = object(request)?;
    let code = text(object, "code")?;
    if code == "unreachable" && !flag(object, "repeatable") {
        return Ok(json!({
            "kind": "key",
            "errorKey": "error.workflow.githubUncertain",
        }));
    }
    Ok(json!({
        "kind": "message",
        "message": text(object, "message")?,
    }))
}
