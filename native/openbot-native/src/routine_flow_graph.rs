use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::{CStr, CString};
use std::os::raw::c_char;

struct Link {
    from: String,
    to: String,
}

fn depths(owner: &str, links: &[Link]) -> Vec<(String, i64)> {
    let mut depth: HashMap<String, i64> = HashMap::new();
    let mut order: Vec<String> = vec![owner.to_string()];
    depth.insert(owner.to_string(), 0);
    let mut bfs: VecDeque<String> = VecDeque::new();
    bfs.push_back(owner.to_string());
    while let Some(next) = bfs.pop_front() {
        let current = depth.get(&next).copied().unwrap_or(0);
        for link in links {
            if link.from != next || depth.contains_key(&link.to) {
                continue;
            }
            depth.insert(link.to.clone(), current + 1);
            order.push(link.to.clone());
            bfs.push_back(link.to.clone());
        }
    }
    let mut indegree: HashMap<String, usize> = order.iter().map(|id| (id.clone(), 0usize)).collect();
    for link in links {
        if depth.contains_key(&link.from) && let Some(count) = indegree.get_mut(&link.to) {
            *count += 1;
        }
    }
    let mut ready: VecDeque<String> = order
        .iter()
        .filter(|id| indegree.get(*id).copied().unwrap_or(0) == 0)
        .cloned()
        .collect();
    while let Some(next) = ready.pop_front() {
        let current = depth.get(&next).copied().unwrap_or(0);
        for link in links {
            if link.from != next || !depth.contains_key(&link.to) {
                continue;
            }
            if let Some(target_depth) = depth.get_mut(&link.to)
                && current + 1 > *target_depth
            {
                *target_depth = current + 1;
            }
            if let Some(count) = indegree.get_mut(&link.to) {
                *count -= 1;
                if *count == 0 {
                    ready.push_back(link.to.clone());
                }
            }
        }
    }
    order
        .into_iter()
        .map(|id| {
            let value = depth.get(&id).copied().unwrap_or(0);
            (id, value)
        })
        .collect()
}

fn reaches(links: &[Link], start: &str, target: &str) -> bool {
    let mut seen: HashSet<String> = HashSet::new();
    let mut queue: VecDeque<String> = VecDeque::new();
    queue.push_back(start.to_string());
    while let Some(next) = queue.pop_front() {
        if next == target {
            return true;
        }
        if !seen.insert(next.clone()) {
            continue;
        }
        for link in links {
            if link.from == next {
                queue.push_back(link.to.clone());
            }
        }
    }
    false
}

fn connect_problem(owner: &str, links: &[Link], from: &str, to: &str) -> Option<&'static str> {
    if from == to {
        return Some("same-agent");
    }
    if to == owner {
        return Some("into-owner");
    }
    if !depths(owner, links).iter().any(|(id, _)| id == from) {
        return Some("not-on-path");
    }
    if links.iter().any(|link| link.from == from && link.to == to) {
        return Some("duplicate");
    }
    if reaches(links, to, from) {
        Some("cycle")
    } else {
        None
    }
}

fn parse_links(request: &Value) -> Option<Vec<Link>> {
    let values = request.get("links")?.as_array()?;
    let mut links = Vec::with_capacity(values.len());
    for value in values {
        links.push(Link {
            from: value.get("fromAgentId")?.as_str()?.to_string(),
            to: value.get("toAgentId")?.as_str()?.to_string(),
        });
    }
    Some(links)
}

const SWEEP_WINDOW_MS: i64 = 7 * 24 * 60 * 60 * 1000;
const FULL_SWEEP_INTERVAL_MS: i64 = 30 * 60 * 1000;
const SWEEP_OVERLAP_MS: i64 = 10 * 60 * 1000;

fn number_value(value: &Value) -> Option<i64> {
    value.as_i64().or_else(|| value.as_f64().map(|number| number as i64))
}

fn sweep_window(request: &Value) -> Option<Value> {
    let at = number_value(request.get("at")?)?;
    let mut result = Map::new();
    match request.get("swept") {
        None | Some(Value::Null) => {
            result.insert("since".to_string(), Value::Number((at - SWEEP_WINDOW_MS).into()));
            result.insert("fullAt".to_string(), Value::Number(at.into()));
        }
        Some(Value::Object(swept)) => {
            let swept_at = number_value(swept.get("at")?)?;
            let full_at = number_value(swept.get("fullAt")?)?;
            if at < swept_at || at - full_at >= FULL_SWEEP_INTERVAL_MS {
                result.insert("since".to_string(), Value::Number((at - SWEEP_WINDOW_MS).into()));
                result.insert("fullAt".to_string(), Value::Number(at.into()));
            } else {
                result.insert("since".to_string(), Value::Number((swept_at - SWEEP_OVERLAP_MS).into()));
                result.insert("fullAt".to_string(), Value::Number(full_at.into()));
            }
        }
        _ => return None,
    }
    Some(Value::Object(result))
}

fn handoff_text(request: &Value) -> Option<Value> {
    let routine_name = request.get("routineName")?.as_str()?;
    let inputs = request.get("inputs")?.as_array()?;
    let mut parts = Vec::with_capacity(inputs.len());
    let mut instructions: Vec<String> = Vec::new();
    for input in inputs {
        let from = input.get("from")?.as_str()?;
        let answer = input.get("answer")?.as_str()?;
        let answer = if answer.is_empty() { "(no answer text)" } else { answer };
        parts.push(format!("{from} answered:\n\n{answer}"));
        let trimmed = input.get("instruction")?.as_str()?.trim();
        if !trimmed.is_empty() && !instructions.iter().any(|existing| existing == trimmed) {
            instructions.push(trimmed.to_string());
        }
    }
    let task = if instructions.is_empty() {
        "Do your part of the routine with this.".to_string()
    } else {
        instructions.join("\n\n")
    };
    let text = format!(
        "The routine \"{routine_name}\" continues with you.\n\n{}\n\n{task}",
        parts.join("\n\n---\n\n")
    );
    let mut result = Map::new();
    result.insert("text".to_string(), Value::String(text));
    Some(Value::Object(result))
}

fn flow_routine(request: &Value) -> Option<Value> {
    let record = request.get("record")?.as_object()?;
    let owner_id = record.get("ownerId")?.as_str()?.to_string();
    let trigger = record.get("trigger")?.as_object()?;
    let kind = trigger.get("kind")?.as_str()?;
    let mut output = record.clone();
    output.remove("ownerId");
    output.remove("trigger");
    output.insert("agentId".to_string(), Value::String(owner_id));
    let next_trigger = if kind == "schedule" {
        let mut next = Map::new();
        next.insert("kind".to_string(), Value::String("schedule".to_string()));
        next.insert("schedule".to_string(), trigger.get("schedule")?.clone());
        Value::Object(next)
    } else {
        let mut next = Map::new();
        next.insert("kind".to_string(), Value::String("webhook".to_string()));
        next.insert("url".to_string(), trigger.get("url")?.clone());
        next.insert("eventType".to_string(), trigger.get("eventType")?.clone());
        next.insert("filters".to_string(), trigger.get("filters")?.clone());
        Value::Object(next)
    };
    output.insert("trigger".to_string(), next_trigger);
    let mut result = Map::new();
    result.insert("routine".to_string(), Value::Object(output));
    Some(Value::Object(result))
}

fn stranded_links(request: &Value) -> Option<Value> {
    let owner = request.get("ownerAgentId")?.as_str()?;
    let links = parse_links(request)?;
    let reached: HashSet<String> = depths(owner, &links).into_iter().map(|(id, _)| id).collect();
    let indices: Vec<Value> = links
        .iter()
        .enumerate()
        .filter(|(_, link)| !reached.contains(&link.from))
        .map(|(index, _)| Value::Number((index as u64).into()))
        .collect();
    let mut result = Map::new();
    result.insert("indices".to_string(), Value::Array(indices));
    Some(Value::Object(result))
}

fn dispatch(request: &Value) -> Option<Value> {
    let op = request.get("op")?.as_str()?;
    match op {
        "sweepWindow" => return sweep_window(request),
        "handoffText" => return handoff_text(request),
        "flowRoutine" => return flow_routine(request),
        _ => {}
    }
    if op == "strandedLinks" {
        return stranded_links(request);
    }
    let owner = request.get("ownerAgentId")?.as_str()?;
    let links = parse_links(request)?;
    let mut result = Map::new();
    match op {
        "depths" => {
            let pairs: Vec<Value> = depths(owner, &links)
                .into_iter()
                .map(|(id, value)| Value::Array(vec![Value::String(id), Value::Number(value.into())]))
                .collect();
            result.insert("depths".to_string(), Value::Array(pairs));
        }
        "connectProblem" => {
            let from = request.get("fromAgentId")?.as_str()?;
            let to = request.get("toAgentId")?.as_str()?;
            let problem = connect_problem(owner, &links, from, to);
            result.insert(
                "problem".to_string(),
                problem.map_or(Value::Null, |code| Value::String(code.to_string())),
            );
        }
        _ => return None,
    }
    Some(Value::Object(result))
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn openbot_native_routine_flow_graph_v1(input: *const c_char) -> *mut c_char {
    if input.is_null() {
        return std::ptr::null_mut();
    }
    let caught = std::panic::catch_unwind(|| {
        let text = unsafe { CStr::from_ptr(input) }.to_str().ok()?;
        let request: Value = serde_json::from_str(text).ok()?;
        let response = dispatch(&request)?;
        CString::new(response.to_string()).ok().map(CString::into_raw)
    });
    caught.ok().flatten().unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn depths_and_connect_problems_with_utf8_ids() {
        let links = vec![
            Link {
                from: "líder".to_string(),
                to: "revisor".to_string(),
            },
            Link {
                from: "revisor".to_string(),
                to: "publicador".to_string(),
            },
            Link {
                from: "líder".to_string(),
                to: "publicador".to_string(),
            },
        ];
        let computed = depths("líder", &links);
        assert_eq!(
            computed,
            vec![
                ("líder".to_string(), 0),
                ("revisor".to_string(), 1),
                ("publicador".to_string(), 2),
            ]
        );
        assert_eq!(connect_problem("líder", &links, "revisor", "revisor"), Some("same-agent"));
        assert_eq!(connect_problem("líder", &links, "revisor", "líder"), Some("into-owner"));
        assert_eq!(connect_problem("líder", &links, "ajeno", "revisor"), Some("not-on-path"));
        assert_eq!(connect_problem("líder", &links, "líder", "revisor"), Some("duplicate"));
        assert_eq!(connect_problem("líder", &links, "publicador", "revisor"), Some("cycle"));
        assert_eq!(connect_problem("líder", &links, "publicador", "nuevo"), None);
    }

    #[test]
    fn sweep_window_and_handoff_text() {
        let at = 1_000_000_000_i64;
        let window = sweep_window(&serde_json::json!({"op": "sweepWindow", "swept": null, "at": at})).unwrap();
        assert_eq!(window["since"], Value::Number((at - SWEEP_WINDOW_MS).into()));
        assert_eq!(window["fullAt"], Value::Number(at.into()));

        let swept = serde_json::json!({"at": at - 1_000, "fullAt": at - 60_000});
        let window = sweep_window(&serde_json::json!({"op": "sweepWindow", "swept": swept, "at": at})).unwrap();
        assert_eq!(window["since"], Value::Number((at - 1_000 - SWEEP_OVERLAP_MS).into()));
        assert_eq!(window["fullAt"], Value::Number((at - 60_000).into()));

        let old = serde_json::json!({"at": at - 1_000, "fullAt": at - FULL_SWEEP_INTERVAL_MS});
        let window = sweep_window(&serde_json::json!({"op": "sweepWindow", "swept": old, "at": at})).unwrap();
        assert_eq!(window["since"], Value::Number((at - SWEEP_WINDOW_MS).into()));
        assert_eq!(window["fullAt"], Value::Number(at.into()));

        let routine = flow_routine(&serde_json::json!({
            "op": "flowRoutine",
            "record": {
                "id": "r1",
                "ownerId": "a1",
                "name": "Daily",
                "trigger": {"kind": "schedule", "schedule": {"kind": "daily", "time": "09:00"}}
            }
        }))
        .unwrap();
        assert_eq!(routine["routine"]["agentId"], Value::String("a1".to_string()));
        assert_eq!(
            routine["routine"]["trigger"],
            serde_json::json!({"kind": "schedule", "schedule": {"kind": "daily", "time": "09:00"}})
        );
        assert!(routine["routine"].get("ownerId").is_none());

        let links = serde_json::json!({"links": [
            {"fromAgentId": "owner", "toAgentId": "a"},
            {"fromAgentId": "ghost", "toAgentId": "b"}
        ]});
        let stranded = stranded_links(&serde_json::json!({"ownerAgentId": "owner", "links": links["links"]})).unwrap();
        assert_eq!(stranded["indices"], serde_json::json!([1]));

        let text = handoff_text(&serde_json::json!({
            "op": "handoffText",
            "routineName": "Daily",
            "inputs": [
                {"from": "Ana", "answer": "Listo\n", "instruction": " Revisa "},
                {"from": "Luz", "answer": "", "instruction": "Revisa"}
            ]
        }))
        .unwrap();
        assert_eq!(
            text["text"],
            Value::String(
                "The routine \"Daily\" continues with you.\n\nAna answered:\n\nListo\n\n\n---\n\nLuz answered:\n\n(no answer text)\n\nRevisa".to_string()
            )
        );
    }
}
