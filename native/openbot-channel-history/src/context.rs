use super::{ch_render_one, hh_utf16_len, invalid, newest_start};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

fn rows<'a>(request: &'a Value, key: &str) -> Result<&'a [Value], String> {
    request
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .ok_or_else(invalid)
}

fn ids<'a>(request: &'a Value, key: &str) -> Result<HashSet<&'a str>, String> {
    rows(request, key)?
        .iter()
        .map(|id| id.as_str().ok_or_else(invalid))
        .collect()
}

pub(super) fn summary_batch(request: &Value) -> Result<Value, String> {
    let recent = rows(request, "recent")?;
    let limit = request["limit"].as_f64().ok_or_else(invalid)?;
    let budget = request["budget"].as_f64().ok_or_else(invalid)?;
    let lengths: Vec<_> = recent
        .iter()
        .map(|row| hh_utf16_len(&ch_render_one(row)))
        .collect();
    let mut remaining = lengths.iter().sum::<usize>() + recent.len().saturating_sub(1);
    let needed = recent.len() > 1 && remaining as f64 > limit;
    let mut count = 0;
    let mut oversized = false;
    if needed {
        let mut size = 0;
        for (index, &length) in lengths.iter().take(recent.len() - 1).enumerate() {
            if remaining as f64 <= limit / 2.0 || recent[index]["message"]["status"] == "streaming"
            {
                break;
            }
            if (size + length) as f64 > budget / 2.0 {
                oversized = count == 0;
                break;
            }
            count += 1;
            size += length;
            remaining -= length + 1;
        }
        if oversized {
            count = 1;
        }
    }
    Ok(json!({ "needed": needed, "count": count, "oversized": oversized }))
}

pub(super) fn task_group(request: &Value) -> Result<Value, String> {
    let task = &request["task"];
    let source_ids = ids(task, "sourceMessageIds")?;
    let dependency_ids = ids(task, "dependencies")?;
    let mut siblings = Vec::new();
    let mut dependencies = Vec::new();
    for (index, other) in rows(request, "tasks")?.iter().enumerate() {
        let id = other["id"].as_str().ok_or_else(invalid)?;
        if dependency_ids.contains(id) {
            dependencies.push(index);
        }
        if task["parentTaskId"].is_null()
            && task["id"] != id
            && other["parentTaskId"].is_null()
            && rows(other, "sourceMessageIds")?
                .iter()
                .filter_map(Value::as_str)
                .any(|id| source_ids.contains(id))
        {
            siblings.push(index);
        }
    }
    Ok(json!({ "siblings": siblings, "dependencies": dependencies }))
}

pub(super) fn window(request: &Value) -> Result<Value, String> {
    let recent = rows(request, "recent")?;
    let tasks = rows(request, "tasks")?;
    let siblings = ids(request, "siblings")?;
    let sources = ids(request, "sources")?;
    let origin = request["originSequence"].as_i64().ok_or_else(invalid)?;
    let hidden = |row: &Value| {
        row["author"]["kind"] == "agent"
            && row["taskId"]
                .as_str()
                .is_some_and(|id| siblings.contains(id))
            && row["sequence"]
                .as_i64()
                .is_some_and(|sequence| sequence > origin)
    };
    let roots: HashMap<_, _> = tasks
        .iter()
        .filter_map(|task| Some((task["id"].as_str()?, task["rootTaskId"].as_str()?)))
        .collect();
    let mut recent_roots = HashSet::new();
    let mut visible = Vec::new();
    let mut first_hidden = None;
    let mut first_streaming = None;
    for (index, row) in recent.iter().enumerate() {
        let sequence = row["sequence"].as_i64().ok_or_else(invalid)?;
        if row["message"]["status"] == "streaming" {
            first_streaming.get_or_insert(sequence);
        }
        if hidden(row) {
            first_hidden.get_or_insert(sequence);
            continue;
        }
        visible.push(index);
        if let Some(id) = row["taskId"].as_str().filter(|id| !id.is_empty()) {
            recent_roots.insert(roots.get(id).copied().unwrap_or(id));
        }
    }
    let mut through = if let Some(sequence) = first_streaming {
        sequence - 1
    } else {
        recent
            .last()
            .map(|row| &row["sequence"])
            .unwrap_or(&request["previousSequence"])
            .as_i64()
            .ok_or_else(invalid)?
    };
    if let Some(sequence) = first_hidden {
        through = through.min(sequence - 1);
    }
    let stopped: Vec<_> = tasks
        .iter()
        .enumerate()
        .filter(|(_, task)| {
            matches!(task["state"].as_str(), Some("paused" | "cancelled"))
                && task["rootTaskId"]
                    .as_str()
                    .is_some_and(|id| recent_roots.contains(id))
        })
        .map(|(index, _)| index)
        .collect();
    let references: Vec<_> = rows(request, "sourceMessages")?
        .iter()
        .enumerate()
        .filter(|(_, row)| {
            row["id"].as_str().is_some_and(|id| sources.contains(id)) && !hidden(row)
        })
        .map(|(index, _)| index)
        .collect();
    Ok(
        json!({ "throughSequence": through, "visible": visible, "references": references, "stopped": stopped }),
    )
}

pub(super) fn transcript(request: &Value) -> Result<Value, String> {
    let recent = rows(request, "recent")?;
    let limit = request["limit"].as_i64().ok_or_else(invalid)?;
    let seen = request["seen"].as_i64();
    let agent = request["agentId"].as_str().ok_or_else(invalid)?;
    let unread: Vec<_> = recent
        .iter()
        .enumerate()
        .filter(|(_, row)| {
            seen.is_none_or(|seen| {
                row["sequence"]
                    .as_i64()
                    .is_some_and(|sequence| sequence > seen)
                    && !(row["author"]["kind"] == "agent" && row["author"]["id"] == agent)
            })
        })
        .map(|(index, _)| index)
        .collect();
    let start = newest_start(unread.iter().map(|&index| &recent[index]), limit);
    let (omitted, kept) = unread.split_at(start);
    let shown: HashSet<_> = kept
        .iter()
        .filter_map(|&index| recent[index]["id"].as_str())
        .collect();
    let referenced: Vec<_> = rows(request, "references")?
        .iter()
        .enumerate()
        .filter(|(_, row)| row["id"].as_str().is_some_and(|id| !shown.contains(id)))
        .map(|(index, _)| index)
        .collect();
    Ok(json!({ "kept": kept, "omitted": omitted, "referenced": referenced }))
}
