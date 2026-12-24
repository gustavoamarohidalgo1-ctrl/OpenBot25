use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::CStr;
use std::os::raw::{c_char, c_int};

#[derive(Clone)]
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
        if seen.contains(&next) {
            continue;
        }
        seen.insert(next.clone());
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

fn as_str(value: &Value) -> Option<&str> {
    value.as_str()
}

fn field_str<'a>(value: &'a Value, key: &str) -> Result<&'a str, String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| "invalidRequest".to_string())
}

fn parse_links(request: &Value) -> Result<Vec<Link>, String> {
    let values = request
        .get("links")
        .and_then(Value::as_array)
        .ok_or_else(|| "invalidRequest".to_string())?;
    let mut links = Vec::new();
    for value in values {
        links.push(Link {
            from: field_str(value, "fromAgentId")?.to_string(),
            to: field_str(value, "toAgentId")?.to_string(),
        });
    }
    Ok(links)
}

fn run(request: Value) -> Result<Value, String> {
    let op = as_str(request.get("op").unwrap_or(&Value::Null)).unwrap_or("").to_string();
    let owner = field_str(&request, "ownerAgentId")?.to_string();
    let links = parse_links(&request)?;
    let mut result = Map::new();
    match op.as_str() {
        "depths" => {
            let pairs: Vec<Value> = depths(&owner, &links)
                .into_iter()
                .map(|(id, value)| Value::Array(vec![Value::String(id), Value::Number(value.into())]))
                .collect();
            result.insert("depths".to_string(), Value::Array(pairs));
        }
        "connectProblem" => {
            let from = field_str(&request, "fromAgentId")?;
            let to = field_str(&request, "toAgentId")?;
            let problem = connect_problem(&owner, &links, from, to);
            result.insert(
                "problem".to_string(),
                problem.map_or(Value::Null, |code| Value::String(code.to_string())),
            );
        }
        _ => return Err("invalidRequest".to_string()),
    }
    Ok(Value::Object(result))
}

#[unsafe(no_mangle)]
pub extern "C" fn openbot_routine_flow_graph_abi_version() -> u32 {
    1
}

#[unsafe(no_mangle)]
#[expect(clippy::missing_safety_doc, reason = "The safety contract is in native/README.md")]
pub unsafe extern "C" fn openbot_routine_flow_graph_next(request: *const c_char, out: *mut c_char, out_len: usize) -> c_int {
    if request.is_null() || out.is_null() || out_len == 0 {
        return -1;
    }
    let caught = std::panic::catch_unwind(|| -> Result<String, String> {
        let text = unsafe { CStr::from_ptr(request) }.to_str().map_err(|_| "invalidRequest".to_string())?;
        let value: Value = serde_json::from_str(text).map_err(|_| "invalidRequest".to_string())?;
        match run(value) {
            Ok(result) => Ok(serde_json::json!({ "ok": true, "result": result }).to_string()),
            Err(code) => Ok(serde_json::json!({ "ok": false, "code": code }).to_string()),
        }
    });
    let answer = match caught {
        Ok(Ok(text)) => text,
        Ok(Err(code)) => serde_json::json!({ "ok": false, "code": code }).to_string(),
        Err(_) => serde_json::json!({ "ok": false, "code": "internal".to_string() }).to_string(),
    };
    let bytes = answer.as_bytes();
    if bytes.len() + 1 > out_len {
        return 2;
    }
    let target = unsafe { std::slice::from_raw_parts_mut(out as *mut u8, out_len) };
    target[..bytes.len()].copy_from_slice(bytes);
    target[bytes.len()] = 0;
    0
}
